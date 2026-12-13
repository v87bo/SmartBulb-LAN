use super::*;

// =========================================================================
// OPTIONAL BYOC QR CODE LOGIN SUBWINDOW (tuya-device-sharing-sdk)
// Zero third-party Client IDs or Schemas are bundled!
// =========================================================================

pub(super) static G_QR_EDIT_CID: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_QR_EDIT_SCH: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_QR_EDIT_UC: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_QR_CMB_APP: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_QR_EDIT_DEVID: AtomicUsize = AtomicUsize::new(0);

struct QrUiState {
    challenge: Option<QrChallenge>,
    status: String,
    is_error: bool,
    is_ok: bool,
}

static QR_UI: OnceLock<Mutex<QrUiState>> = OnceLock::new();
fn qr_ui() -> &'static Mutex<QrUiState> {
    QR_UI.get_or_init(|| {
        Mutex::new(QrUiState {
            challenge: None,
            status: "Optional BYOC QR Login: enter your own Client ID, Schema & User Code, then click [Generate QR Code].".to_string(),
            is_error: false,
            is_ok: false,
        })
    })
}

fn post_qr_ui_update(
    status: String,
    is_ok: bool,
    is_error: bool,
    challenge_opt: Option<Option<QrChallenge>>,
    expected_gen: Option<u32>,
) {
    if let Some(g) = expected_gen {
        if G_QR_GEN.load(Ordering::Acquire) != g {
            return;
        }
    }
    if let Ok(mut s) = qr_ui().lock() {
        s.status = status;
        s.is_ok = is_ok;
        s.is_error = is_error;
        if let Some(ch) = challenge_opt {
            s.challenge = ch;
        }
    }
    let hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
    if !hw.is_null() {
        unsafe {
            PostMessageW(hw, WM_APP_QR_UPDATE, 0, 0);
        }
    }
}

fn post_qr_outcome_to_main(out: WorkOutcome) {
    qr_devices_out()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push_back(out);
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() {
        unsafe {
            PostMessageW(main_hw, WM_APP_QR_DEVICES_DONE, 0, 0);
        }
    }
}

fn deliver_qr_devices_to_main(
    mut sess: QrSession,
    target_dev_id: String,
    pref_uuid: String,
    saved_bulbs: Vec<BulbEntry>,
    expected_gen: Option<u32>,
) -> Result<usize, String> {
    if let Some(g) = expected_gen {
        if G_QR_GEN.load(Ordering::Acquire) != g {
            return Err("QR login cancelled.".to_string());
        }
    }
    let devs = tuya_sharing::fetch_qr_devices(&mut sess)?;
    if let Some(g) = expected_gen {
        if G_QR_GEN.load(Ordering::Acquire) != g {
            return Err("QR login cancelled.".to_string());
        }
    }
    let count = devs.len();
    let mut out = WorkOutcome::log_only(Vec::new());
    out.save_qr_session = Some(sess.clone());
    out.logs.push(format!("BYOC QR Session: {count} device(s) found in account:"));
    for d in &devs {
        out.logs.push(format!(
            "  * {} | DeviceID={} | LocalKey={} chars | UUID={} | Online={}",
            d.name,
            d.device_id,
            d.local_key.len(),
            d.uuid,
            d.online
        ));
    }

    let wanted = target_dev_id.trim();
    let picked = if !wanted.is_empty() {
        if let Some(found) = devs.iter().find(|d| d.device_id == wanted) {
            out.logs.push(format!("Matched requested target Device ID: {}", found.device_id));
            Some(found)
        } else {
            out.logs.push(format!(
                "Note: target Device ID '{wanted}' was not found in this QR account; selecting first available device."
            ));
            devs.first()
        }
    } else if !pref_uuid.is_empty() {
        devs.iter().find(|d| d.uuid == pref_uuid).or_else(|| devs.first())
    } else {
        devs.first()
    };

    out.sync_cloud_source_ids = Some((
        "qr".to_string(),
        devs.iter().map(|d| d.device_id.clone()).collect(),
    ));
    if let Some(picked_dev) = picked {
        let targets: Vec<tuya_lan::CloudLanTarget> = devs
            .iter()
            .filter(|d| !d.device_id.trim().is_empty())
            .map(|d| {
                let prev = saved_bulbs
                    .iter()
                    .find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                let wifi_mac = if !d.mac.trim().is_empty() {
                    d.mac.clone()
                } else {
                    prev.map(|p| p.wifi_mac.clone()).unwrap_or_default()
                };
                tuya_lan::CloudLanTarget {
                    device_id: d.device_id.clone(),
                    local_key: d.local_key.clone(),
                    cloud_ip: d.ip.clone(),
                    wifi_mac,
                    ble_mac: prev.map(|p| p.ble_mac.clone()).unwrap_or_default(),
                    hint_ip: prev.map(|p| p.ip.clone()).unwrap_or_default(),
                    preferred_port: prev.map(|p| p.lan_port).unwrap_or_else(default_lan_port),
                }
            })
            .collect();
        tuya_lan::close_pooled_lan();
        let lan_devs = if !targets.is_empty() {
            tuya_lan::discover_lan_for_cloud_bulbs(3, &targets)
        } else {
            Vec::new()
        };

        for d in &devs {
            let mut prof = DeviceProfile::default();
            if !d.product_id.is_empty() {
                prof.product_key = d.product_id.clone();
            }
            if !d.product_name.is_empty() {
                prof.product_name = d.product_name.clone();
            }
            if !d.model.is_empty() {
                prof.model = d.model.clone();
            }
            if !d.name.is_empty() {
                prof.detected_name = d.name.clone();
            }
            let qres = tuya_sharing::query_qr_cloud_full(&mut sess, &d.device_id, &mut prof);
            out.save_qr_session = Some(sess.clone());
            let mut entry = BulbEntry {
                name: if d.name.trim().is_empty() {
                    "Smart Bulb".to_string()
                } else {
                    d.name.trim().to_string()
                },
                device_id: d.device_id.clone(),
                local_key: if d.local_key.len() == 16 {
                    d.local_key.clone()
                } else {
                    String::new()
                },
                uuid: d.uuid.clone(),
                wifi_mac: normalize_mac(&d.mac),
                profile: prof.clone(),
                cloud_sources: vec!["qr".to_string()],
                ..BulbEntry::default()
            };
            if let Some(ld) = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id) {
                entry.ip = ld.ip.clone();
                entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                if !ld.wifi_mac.is_empty() {
                    entry.wifi_mac = ld.wifi_mac.clone();
                }
                if ld.version != "auto" {
                    entry.protocol_version = ld.version.clone();
                }
                entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                let mac_tag = if entry.wifi_mac.is_empty() {
                    String::new()
                } else {
                    format!(" | MAC={}", entry.wifi_mac)
                };
                out.logs.push(format!(
                    "  -> LAN resolved for '{}': {}:{} (v{}{} | Via={})",
                    entry.name, entry.ip, entry.lan_port, ld.version, mac_tag, ld.discovery_source
                ));
            } else {
                out.logs.push(format!(
                    "  -> LAN not found on current subnet for '{}' (bulb may be powered off or on a different remote Wi-Fi; Cloud QR control works remotely!).",
                    entry.name
                ));
            }
            if let Ok((dps, online)) = qres {
                entry.profile = prof.clone();
                entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                entry.profile_device_id = d.device_id.clone();
                if d.device_id == picked_dev.device_id {
                    out.set_online = Some(online);
                    out.new_dps = Some(dps);
                }
            } else if d.device_id == picked_dev.device_id {
                out.set_online = Some(d.online);
            }
            out.upsert_bulbs.push(entry);
        }
        out.select_bulb_device_id = Some(picked_dev.device_id.clone());
        out.logs.push(format!(
            "Imported/updated {} bulb(s) from QR session! Active: '{}' ({}).",
            devs.len(),
            picked_dev.name,
            picked_dev.device_id
        ));
    }

    if let Some(g) = expected_gen {
        if G_QR_GEN.load(Ordering::Acquire) != g {
            return Err("QR login cancelled.".to_string());
        }
    }
    post_qr_outcome_to_main(out);
    Ok(count)
}

unsafe extern "system" fn qr_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if allow_audit_minmaxinfo(lparam) {
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_mono = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;

            let cfg = UI.with(|c| c.borrow().as_ref().map(|st| st.cfg.clone()).unwrap_or_default());

            let h_cid = create_child(hwnd, "EDIT", &cfg.qr_client_id, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(118), s(56), s(184), s(24), ID_QR_CLIENT_ID, f_mono);
            let h_sch = create_child(hwnd, "EDIT", &cfg.qr_schema, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(370), s(56), s(132), s(24), ID_QR_SCHEMA, f_mono);
            let h_uc = create_child(hwnd, "EDIT", &cfg.qr_user_code, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(118), s(88), s(176), s(24), ID_QR_USERCODE, f_mono);
            let h_app = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(342), s(87), s(160), s(100), ID_QR_SCHEME, f_ui);
            for item in ["Smart Life", "Tuya Smart"] {
                let w = to_wide(item);
                SendMessageW(h_app, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let sel = if cfg.qr_app_scheme.eq_ignore_ascii_case("tuyaSmart") { 1 } else { 0 };
            SendMessageW(h_app, CB_SETCURSEL, sel, 0);

            let h_dev = create_child(hwnd, "EDIT", &cfg.device_id, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(118), s(120), s(384), s(24), ID_QR_TARGET_DEVID, f_mono);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(18), s(154), s(238), s(32), ID_QR_BTN_MINT, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(264), s(154), s(238), s(32), ID_QR_BTN_FETCH, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(18), s(194), s(238), s(32), ID_QR_BTN_LOGOUT, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(264), s(194), s(238), s(32), ID_QR_BTN_UNBIND_BLE, f_bold);

            G_QR_EDIT_CID.store(h_cid as usize, Ordering::Release);
            G_QR_EDIT_SCH.store(h_sch as usize, Ordering::Release);
            G_QR_EDIT_UC.store(h_uc as usize, Ordering::Release);
            G_QR_CMB_APP.store(h_app as usize, Ordering::Release);
            G_QR_EDIT_DEVID.store(h_dev as usize, Ordering::Release);

            if let Ok(mut qs) = qr_ui().lock() {
                qs.challenge = None;
                qs.is_error = false;
                if cfg.has_qr_session() {
                    qs.is_ok = true;
                    qs.status = if i18n::active_lang() == Lang::PtBr {
                        "Sessão QR salva ativa (uso por sua conta e risco — MIT). Clique em [Buscar Lâmpadas] ou gere um novo QR.".to_string()
                    } else {
                        "Saved BYOC QR session active (use at your own risk — MIT). Click [Fetch Devices] or generate a new QR.".to_string()
                    };
                } else {
                    qs.is_ok = false;
                    qs.status = if i18n::active_lang() == Lang::PtBr {
                        "Login QR independente (sem vínculo com a Tuya/Smart Life). Credenciais e uso por sua conta e risco (Licença MIT).".to_string()
                    } else {
                        "Independent BYOC QR Login (not affiliated with Tuya/Smart Life). Credentials & use at your own risk (MIT License).".to_string()
                    };
                }
            }
            0
        }
        WM_APP_QR_UPDATE => {
            InvalidateRect(hwnd, ptr::null(), 0);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let br = CreateSolidBrush(col_bg());
            FillRect(hdc, &cr, br);
            DeleteObject(br);

            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

            draw_round_box(
                hdc,
                RECT { left: s(10), top: s(8), right: cr.right - s(10), bottom: s(148) },
                col_card(),
                col_border(),
                s(10),
            );
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
            draw_text(hdc, t(TextKey::QrCardTitle), RECT { left: s(18), top: s(11), right: cr.right - s(18), bottom: s(31) }, col_green(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            draw_text(hdc, t(TextKey::QrCardHint), RECT { left: s(18), top: s(32), right: cr.right - s(18), bottom: s(52) }, col_amber(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

            draw_text(hdc, t(TextKey::QrLblClientId), RECT { left: s(18), top: s(56), right: s(114), bottom: s(80) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, t(TextKey::QrLblSchema), RECT { left: s(310), top: s(56), right: s(366), bottom: s(80) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, t(TextKey::QrLblUserCode), RECT { left: s(18), top: s(88), right: s(114), bottom: s(112) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, t(TextKey::QrLblApp), RECT { left: s(302), top: s(88), right: s(338), bottom: s(112) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, t(TextKey::QrLblDevId), RECT { left: s(18), top: s(120), right: s(114), bottom: s(144) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);

            let (ch_opt, status, is_ok, is_err) = qr_ui()
                .lock()
                .map(|g| (g.challenge.clone(), g.status.clone(), g.is_ok, g.is_error))
                .unwrap_or((None, String::new(), false, false));

            let qr_box = RECT { left: s(140), top: s(236), right: s(380), bottom: s(476) };
            if let Some(ch) = ch_opt {
                draw_round_box(hdc, qr_box, rgb(255, 255, 255), col_border(), s(8));
                let pad = s(14);
                let avail = (qr_box.right - qr_box.left - pad * 2).max(20);
                let w = ch.width.max(1) as i32;
                let cell = (avail / w).max(1);
                let total = cell * w;
                let ox = qr_box.left + ((qr_box.right - qr_box.left) - total) / 2;
                let oy = qr_box.top + ((qr_box.bottom - qr_box.top) - total) / 2;
                let black = CreateSolidBrush(rgb(0, 0, 0));
                for y in 0..ch.width {
                    for x in 0..ch.width {
                        if ch.modules[y * ch.width + x] {
                            let mr = RECT {
                                left: ox + (x as i32) * cell,
                                top: oy + (y as i32) * cell,
                                right: ox + (x as i32 + 1) * cell,
                                bottom: oy + (y as i32 + 1) * cell,
                            };
                            FillRect(hdc, &mr, black);
                        }
                    }
                }
                DeleteObject(black);
            } else {
                draw_round_box(hdc, qr_box, col_card(), col_border(), s(10));
                G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                draw_text(
                    hdc,
                    t(TextKey::QrPlaceholder),
                    RECT { left: qr_box.left + s(12), top: qr_box.top + s(48), right: qr_box.right - s(12), bottom: qr_box.bottom - s(12) },
                    col_muted(),
                    f_ui,
                    DT_CENTER | DT_WORDBREAK,
                );
                G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            }

            let st_col = if is_err { col_amber() } else if is_ok { col_green() } else { col_text() };
            draw_text(
                hdc,
                &status,
                RECT { left: s(18), top: s(484), right: cr.right - s(18), bottom: cr.bottom - s(8) },
                st_col,
                f_ui,
                DT_CENTER | DT_WORDBREAK,
            );

            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
        }
        WM_DRAWITEM => {
            if lparam != 0 {
                let dis = &*(lparam as *const DRAWITEMSTRUCT);
                draw_owner_button(dis);
            }
            1
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as WORD;
            if (code == EN_KILLFOCUS
                && matches!(id, ID_QR_CLIENT_ID | ID_QR_SCHEMA | ID_QR_USERCODE | ID_QR_TARGET_DEVID))
                || (code == 1 && id == ID_QR_SCHEME)
            {
                autosave_qr_fields(true);
                return 0;
            }
            if code == BN_CLICKED && id == ID_QR_BTN_LOGOUT {
                // Cancel any in-flight QR mint/poll thread BEFORE clearing local session!
                let logout_gen = G_QR_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                let saved_sess = UI.with(|cell| {
                    cell.borrow().as_ref().and_then(|st| QrSession::from_config(&st.cfg))
                });
                let upd = UI.with(|cell| {
                    cell.borrow_mut().as_mut().map(|st| {
                        st.cfg.clear_qr_session();
                        clear_qr_session_expired();
                        maybe_save_config(&st.cfg);
                        let (hl, txt) = st.push_log(
                            "BYOC QR session signed out locally (LAN IP, Local Key, Cloud profile & custom colors preserved!).".to_string(),
                        );
                        (st.h_via, st.h_sync, hl, txt)
                    })
                });
                if let Some((via_hw, sync_hw, hl, txt)) = upd {
                    sync_log_control(hl, &txt);
                    if via_hw != 0 && SendMessageW(via_hw as HWND, CB_GETCURSEL, 0, 0) == 2 {
                        SendMessageW(via_hw as HWND, CB_SETCURSEL, 1, 0);
                    }
                    if sync_hw != 0 && SendMessageW(sync_hw as HWND, CB_GETCURSEL, 0, 0) == 2 {
                        SendMessageW(sync_hw as HWND, CB_SETCURSEL, 1, 0);
                    }
                    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                    if !main_hw.is_null() && IsWindow(main_hw) != 0 {
                        apply_view_visibility(main_hw);
                        tray_sync_from_state(main_hw);
                        sync_live_sync_snapshot(main_hw);
                    }
                }
                if let Some(mut sess) = saved_sess {
                    post_qr_ui_update(
                        "Revoking QR session & clearing local tokens...".to_string(),
                        false,
                        false,
                        Some(None),
                        Some(logout_gen),
                    );
                    thread::spawn(move || {
                        match tuya_sharing::logout_qr_session(&mut sess) {
                            Ok(()) => post_qr_ui_update(
                                "QR session revoked on Tuya & removed from this PC (offline LAN preserved).".to_string(),
                                true,
                                false,
                                None,
                                Some(logout_gen),
                            ),
                            Err(e) => post_qr_ui_update(
                                format!("Local QR tokens cleared (remote revoke note: {e})."),
                                true,
                                false,
                                None,
                                Some(logout_gen),
                            ),
                        }
                    });
                } else {
                    post_qr_ui_update(
                        "No active QR session; local tokens are already clean.".to_string(),
                        true,
                        false,
                        Some(None),
                        Some(logout_gen),
                    );
                }
            } else if code == BN_CLICKED && id == ID_QR_BTN_UNBIND_BLE {
                if UI.with(|c| c.borrow().as_ref().map(|s| s.busy).unwrap_or(false)) {
                    return 0;
                }
                autosave_qr_fields(false);
                let cfg = read_form_config();
                if cfg.device_id.trim().is_empty() || cfg.local_key.len() < 6 {
                    let log_upd = UI.with(|c| {
                        c.borrow_mut()
                            .as_mut()
                            .map(|st| st.push_log("Device ID and Local Key are required to authenticate BLE unbind.".to_string()))
                    });
                    if let Some((hl, txt)) = log_upd {
                        sync_log_control(hl, &txt);
                    }
                    return 0;
                }
                let prompt = format!(
                    "Send official Bluetooth LE UNBIND command (CMD_UNBIND 0x0005 / RESET 0x0006) to this bulb?\r\n\r\nDevice ID: {}\r\nBLE MAC: {}\r\n\r\nWARNING: The bulb will reset to pairing mode and its current Local Key will stop working.\r\n\r\nContinue?",
                    cfg.device_id,
                    if cfg.ble_mac.trim().is_empty() { "(auto-detect)" } else { cfg.ble_mac.as_str() }
                );
                let w_msg = to_wide(&prompt);
                let w_cap = to_wide("Confirm Bulb Unbind (Bluetooth LE)");
                let ans = MessageBoxW(
                    hwnd,
                    w_msg.as_ptr(),
                    w_cap.as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                );
                if ans != IDYES {
                    let log_upd = UI.with(|c| {
                        c.borrow_mut()
                            .as_mut()
                            .map(|st| st.push_log("BLE unbind cancelled by user.".to_string()))
                    });
                    if let Some((hl, txt)) = log_upd {
                        sync_log_control(hl, &txt);
                    }
                    return 0;
                }
                spawn_worker("Unbind bulb directly over Bluetooth LE (0x0005 / 0x0006)", move || {
                    let mut out = WorkOutcome::log_only(Vec::new());
                    match ble::ble_unbind_device(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key) {
                        Ok(msg) => {
                            tuya_lan::close_pooled_lan();
                            out.set_online = Some(false);
                            out.set_power = Some(false);
                            out.set_localkey = Some(String::new());
                            out.logs.push(msg);
                            post_qr_ui_update(
                                "Bulb unbound over Bluetooth LE! Returned to pairing mode.".to_string(),
                                true,
                                false,
                                None,
                                None,
                            );
                        }
                        Err(e) => {
                            out.logs.push(format!("BLE Unbind ERROR: {e}"));
                            post_qr_ui_update(format!("BLE Unbind failed: {e}"), false, true, None, None);
                        }
                    }
                    out
                });
            } else if code == BN_CLICKED && (id == ID_QR_BTN_MINT || id == ID_QR_BTN_FETCH) {
                autosave_qr_fields(false);
                let cid = read_edit_string(G_QR_EDIT_CID.load(Ordering::Acquire) as HWND);
                let sch = read_edit_string(G_QR_EDIT_SCH.load(Ordering::Acquire) as HWND);
                let uc = read_edit_string(G_QR_EDIT_UC.load(Ordering::Acquire) as HWND);
                let sel = SendMessageW(G_QR_CMB_APP.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0);
                let scheme = if sel == 1 { "tuyaSmart" } else { "smartlife" }.to_string();
                let target_dev = read_edit_string(G_QR_EDIT_DEVID.load(Ordering::Acquire) as HWND);

                let (saved_sess, pref_uuid, saved_bulbs) = UI.with(|cell| {
                    let g = cell.borrow();
                    if let Some(st) = g.as_ref() {
                        (QrSession::from_config(&st.cfg), st.cfg.uuid.clone(), st.cfg.bulbs.clone())
                    } else {
                        (None, String::new(), Vec::new())
                    }
                });

                if id == ID_QR_BTN_FETCH {
                    let Some(sess) = saved_sess else {
                        post_qr_ui_update(
                            "No saved QR session yet. Enter Client ID, Schema & User Code and click [Generate QR Code].".to_string(),
                            false,
                            true,
                            None,
                            None,
                        );
                        return 0;
                    };
                    let fetch_gen = G_QR_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                    post_qr_ui_update(
                        "Fetching devices via saved BYOC QR session...".to_string(),
                        false,
                        false,
                        None,
                        Some(fetch_gen),
                    );
                    thread::spawn(move || {
                        match deliver_qr_devices_to_main(sess, target_dev, pref_uuid, saved_bulbs, Some(fetch_gen)) {
                            Ok(n) => post_qr_ui_update(
                                format!("Success! {n} device(s) loaded — Device ID, Local Key & LAN IP:Port updated!"),
                                true,
                                false,
                                None,
                                Some(fetch_gen),
                            ),
                            Err(e) => {
                                if tuya_sharing::is_token_expired_error(&e) {
                                    mark_qr_session_expired(false);
                                }
                                post_qr_ui_update(
                                    format!("Session expired or error: {e}. Click [Generate QR Code] to sign in again."),
                                    false,
                                    true,
                                    None,
                                    Some(fetch_gen),
                                );
                            }
                        }
                    });
                } else {
                    let my_gen = G_QR_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                    post_qr_ui_update(
                        "Requesting QR Code from apigw.iotbing.com...".to_string(),
                        false,
                        false,
                        Some(None),
                        Some(my_gen),
                    );
                    thread::spawn(move || {
                        match tuya_sharing::mint_qr_login(&cid, &sch, &uc, &scheme) {
                            Ok(ch) => {
                                if G_QR_GEN.load(Ordering::Acquire) != my_gen || G_QR_HWND.load(Ordering::Acquire) == 0 {
                                    return;
                                }
                                let token = ch.token.clone();
                                let app_label = if scheme == "tuyaSmart" { "Tuya Smart" } else { "Smart Life" };
                                post_qr_ui_update(
                                    format!("QR Code ready! Open {app_label} -> + -> Scan -> Confirm Login (waiting 150s)..."),
                                    false,
                                    false,
                                    Some(Some(ch)),
                                    Some(my_gen),
                                );
                                for step in 0..75 {
                                    thread::sleep(Duration::from_secs(2));
                                    if G_QR_GEN.load(Ordering::Acquire) != my_gen || G_QR_HWND.load(Ordering::Acquire) == 0 {
                                        return;
                                    }
                                    match tuya_sharing::poll_qr_login(&cid, &sch, &token, &uc, &scheme) {
                                        Ok(Some(sess)) => {
                                            if G_QR_GEN.load(Ordering::Acquire) != my_gen || G_QR_HWND.load(Ordering::Acquire) == 0 {
                                                return;
                                            }
                                            // Marshal session save to GUI thread (avoids racing with main-thread autosave)
                                            let mut save_only = WorkOutcome::log_only(vec![
                                                "BYOC QR Login confirmed on phone! Fetching Device ID & Local Key...".to_string(),
                                            ]);
                                            save_only.save_qr_session = Some(sess.clone());
                                            post_qr_outcome_to_main(save_only);
                                            post_qr_ui_update(
                                                "Login confirmed on phone! Fetching Device ID & Local Key...".to_string(),
                                                false,
                                                false,
                                                None,
                                                Some(my_gen),
                                            );
                                            match deliver_qr_devices_to_main(
                                                sess,
                                                target_dev.clone(),
                                                pref_uuid.clone(),
                                                saved_bulbs.clone(),
                                                Some(my_gen),
                                            ) {
                                                Ok(n) => post_qr_ui_update(
                                                    format!("DONE! {n} device(s) found — Device ID, Local Key & LAN IP:Port auto-saved!"),
                                                    true,
                                                    false,
                                                    None,
                                                    Some(my_gen),
                                                ),
                                                Err(e) => post_qr_ui_update(
                                                    format!("Login OK, but fetching devices failed: {e}"),
                                                    false,
                                                    true,
                                                    None,
                                                    Some(my_gen),
                                                ),
                                            }
                                            return;
                                        }
                                        Ok(None) => {
                                            let rem = (74 - step) * 2;
                                            if step % 5 == 4 {
                                                post_qr_ui_update(
                                                    format!("Waiting for scan & confirmation in {app_label} ({rem}s remaining)..."),
                                                    false,
                                                    false,
                                                    None,
                                                    Some(my_gen),
                                                );
                                            }
                                        }
                                        Err(e) => {
                                            post_qr_ui_update(
                                                format!("QR poll note: {e}"),
                                                false,
                                                true,
                                                None,
                                                Some(my_gen),
                                            );
                                        }
                                    }
                                }
                                post_qr_ui_update(
                                    "QR Code expired (150s). Click [Generate QR Code] again.".to_string(),
                                    false,
                                    true,
                                    Some(None),
                                    Some(my_gen),
                                );
                            }
                            Err(e) => {
                                post_qr_ui_update(
                                    format!("ERROR: {e}"),
                                    false,
                                    true,
                                    Some(None),
                                    Some(my_gen),
                                );
                            }
                        }
                    });
                }
            }
            0
        }
        WM_CLOSE => {
            autosave_qr_fields(false);
            G_QR_GEN.fetch_add(1, Ordering::AcqRel);
            restore_parent_focus(G_CLOUD_HWND.load(Ordering::Acquire) as HWND);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_QR_GEN.fetch_add(1, Ordering::AcqRel);
            G_QR_HWND.store(0, Ordering::Release);
            G_QR_EDIT_CID.store(0, Ordering::Release);
            G_QR_EDIT_SCH.store(0, Ordering::Release);
            G_QR_EDIT_UC.store(0, Ordering::Release);
            G_QR_CMB_APP.store(0, Ordering::Release);
            G_QR_EDIT_DEVID.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_qr_window(owner: HWND) {
    let existing = G_QR_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbQrWinClass");
    if !G_QR_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(qr_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: app_icon,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: app_icon_sm,
        };
        if RegisterClassExW(&wc) != 0 {
            G_QR_REG.store(true, Ordering::Release);
        }
    }
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let (x, y, w, h) = subwindow_centered_rect(real_owner, 520, 540, style);
    let title = to_wide(t(TextKey::QrWinTitle));
    let hw = CreateWindowExW(0, cls_name.as_ptr(), title.as_ptr(), style, x, y, w, h, real_owner, ptr::null_mut(), hinst, ptr::null_mut());
    if !hw.is_null() {
        G_QR_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
