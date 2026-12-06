use super::*;

// =========================================================================
// OFFICIAL BYOK TUYA IOT OPENAPI SETUP WINDOW (developer.tuya.com)
// =========================================================================

pub(super) static G_CL_REG: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CL_ENDPOINT: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CL_ID: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CL_SEC: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CL_UID: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CLOUD_DETECT_GEN: AtomicU32 = AtomicU32::new(0);
static G_CL_REG_CODES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static G_DETECTED_REGIONS: OnceLock<Mutex<Option<Vec<tuya_cloud::RegionProbeResult>>>> = OnceLock::new();

fn cloud_reg_codes() -> &'static Mutex<Vec<String>> {
    G_CL_REG_CODES.get_or_init(|| {
        Mutex::new(
            tuya_cloud::TUYA_REGIONS
                .iter()
                .map(|r| r.code.to_string())
                .collect(),
        )
    })
}

pub(super) fn detected_regions_store() -> &'static Mutex<Option<Vec<tuya_cloud::RegionProbeResult>>> {
    G_DETECTED_REGIONS.get_or_init(|| Mutex::new(None))
}

unsafe fn read_cloud_region_combo() -> String {
    let h_reg = G_CL_REG.load(Ordering::Acquire) as HWND;
    if h_reg.is_null() || IsWindow(h_reg) == 0 {
        return "us".to_string();
    }
    let sel = SendMessageW(h_reg, CB_GETCURSEL, 0, 0);
    if sel >= 0 {
        if let Ok(codes) = cloud_reg_codes().lock() {
            if let Some(code) = codes.get(sel as usize) {
                return code.clone();
            }
        }
    }
    "us".to_string()
}

pub(super) unsafe fn read_effective_cloud_region() -> String {
    let ep_hw = G_CL_ENDPOINT.load(Ordering::Acquire) as HWND;
    if !ep_hw.is_null() && IsWindow(ep_hw) != 0 {
        let ep_txt = read_edit_string(ep_hw);
        if let Some(host) = tuya_cloud::sanitize_endpoint_host(&ep_txt) {
            if tuya_cloud::is_trusted_tuya_openapi_host(&host) {
                return tuya_cloud::normalize_region_or_host(&host);
            }
        }
    }
    read_cloud_region_combo()
}

unsafe fn sync_cloud_endpoint_from_combo() {
    let code = read_cloud_region_combo();
    let host = tuya_cloud::region_host(&code);
    set_edit_string(G_CL_ENDPOINT.load(Ordering::Acquire), &host);
}

pub(super) unsafe fn apply_cloud_endpoint_edit(log_if_changed: bool) {
    let ep_hw = G_CL_ENDPOINT.load(Ordering::Acquire) as HWND;
    let reg_hw = G_CL_REG.load(Ordering::Acquire) as HWND;
    if ep_hw.is_null() || IsWindow(ep_hw) == 0 {
        return;
    }
    let raw = read_edit_string(ep_hw);
    if let Some(clean_host) = tuya_cloud::sanitize_endpoint_host(&raw) {
        if tuya_cloud::is_trusted_tuya_openapi_host(&clean_host) {
            let norm = tuya_cloud::normalize_region_or_host(&clean_host);
            set_edit_string(ep_hw as usize, &clean_host);
            let cached = detected_regions_store().lock().ok().and_then(|g| g.clone());
            populate_cloud_region_combo(reg_hw, &norm, cached.as_deref());
            autosave_cloud_fields(log_if_changed);
            return;
        }
        let log_upd = UI.with(|cell| {
            cell.borrow_mut().as_mut().map(|st| {
                st.push_log(format!(
                    "Rejected untrusted Endpoint Host '{clean_host}' (must be an official openapi*.tuya* / openapi*.iotbing.com domain)."
                ))
            })
        });
        if let Some((hl, txt)) = log_upd {
            sync_log_control(hl, &txt);
        }
    }
    // Restore valid host matching current dropdown selection
    sync_cloud_endpoint_from_combo();
}

pub(super) unsafe fn populate_cloud_region_combo(
    h_reg: HWND,
    selected_region: &str,
    detected: Option<&[tuya_cloud::RegionProbeResult]>,
) {
    if h_reg.is_null() || IsWindow(h_reg) == 0 {
        return;
    }
    let target = tuya_cloud::normalize_region_or_host(selected_region);
    let target_host = tuya_cloud::region_host(&target);
    SendMessageW(h_reg, CB_RESETCONTENT, 0, 0);

    let mut codes: Vec<String> = Vec::with_capacity(tuya_cloud::TUYA_REGIONS.len() + 2);
    if let Some(results) = detected {
        for r in results {
            let lbl = to_wide(&r.dropdown_label());
            SendMessageW(h_reg, CB_ADDSTRING, 0, lbl.as_ptr() as LPARAM);
            codes.push(r.storage_value());
        }
    } else {
        for r in tuya_cloud::TUYA_REGIONS {
            let lbl = to_wide(&format!("{} - {}", r.code, r.label));
            SendMessageW(h_reg, CB_ADDSTRING, 0, lbl.as_ptr() as LPARAM);
            codes.push(r.code.to_string());
        }
    }

    let mut sel_idx = codes
        .iter()
        .position(|c| c == &target || tuya_cloud::region_host(c) == target_host);

    if sel_idx.is_none() && target.contains('.') {
        let custom_lbl = format!("Custom: {target}");
        let w = to_wide(&custom_lbl);
        SendMessageW(h_reg, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        codes.push(target.clone());
        sel_idx = Some(codes.len() - 1);
    }

    let final_idx = sel_idx.unwrap_or(0);
    let final_host = codes
        .get(final_idx)
        .map(|c| tuya_cloud::region_host(c))
        .unwrap_or(target_host);
    if let Ok(mut slot) = cloud_reg_codes().lock() {
        *slot = codes;
    }
    SendMessageW(h_reg, CB_SETCURSEL, final_idx, 0);
    set_edit_string(G_CL_ENDPOINT.load(Ordering::Acquire), &final_host);
}

unsafe extern "system" fn cloud_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_mono = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;

            let cfg = UI.with(|c| c.borrow().as_ref().map(|st| st.cfg.clone()).unwrap_or_default());
            let init_host = tuya_cloud::region_host(&cfg.cloud_region);

            let h_reg = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(156), s(57), s(224), s(200), ID_CLOUD_REGION, f_ui);
            let h_btn_detect = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(386), s(56), s(118), s(26), ID_CLOUD_BTN_DETECT_REG, f_bold);
            let h_ep = create_child(hwnd, "EDIT", &init_host, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(156), s(89), s(348), s(24), ID_CLOUD_ENDPOINT, f_mono);
            let h_id = create_child(hwnd, "EDIT", &cfg.cloud_access_id, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(156), s(121), s(348), s(24), ID_CLOUD_ACC_ID, f_mono);
            let h_sec = create_child(hwnd, "EDIT", &cfg.cloud_access_secret, WS_BORDER | ES_PASSWORD | ES_AUTOHSCROLL | WS_TABSTOP, s(156), s(153), s(348), s(24), ID_CLOUD_SECRET, f_mono);
            let h_uid = create_child(hwnd, "EDIT", &cfg.cloud_uid, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(156), s(185), s(348), s(24), ID_CLOUD_UID, f_mono);

            G_CL_REG.store(h_reg as usize, Ordering::Release);
            G_CL_ENDPOINT.store(h_ep as usize, Ordering::Release);
            G_CL_ID.store(h_id as usize, Ordering::Release);
            G_CL_SEC.store(h_sec as usize, Ordering::Release);
            G_CL_UID.store(h_uid as usize, Ordering::Release);

            let cached_det = detected_regions_store().lock().ok().and_then(|g| g.clone());
            populate_cloud_region_combo(h_reg, &cfg.cloud_region, cached_det.as_deref());

            let h_tip = create_tooltip_window(hwnd, p);
            if !h_tip.is_null() {
                add_tooltip(h_tip, hwnd, h_reg, "Select your Tuya Developer Data Center (or click [Detect Servers] to fetch live official subdomains from developer.tuya.com and highlight active server(s)).");
                add_tooltip(h_tip, hwnd, h_btn_detect, "Fetch the latest official Tuya OpenAPI subdomains from developer.tuya.com and probe all Data Centers in parallel with your project keys to detect active server(s).");
                add_tooltip(h_tip, hwnd, h_ep, "Active Tuya OpenAPI HTTPS subdomain (e.g. openapi.tuyaus.com). Auto-updates when selecting a region or clicking [Detect Servers]; you can also paste a brand-new Tuya subdomain directly!");
            }

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(224), s(238), s(36), ID_CLOUD_BTN_DEVS, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(266), s(224), s(238), s(36), ID_CLOUD_BTN_TOKEN, f_bold);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(268), s(156), s(34), ID_CLOUD_BTN_REFRESH_SPEC, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(184), s(268), s(156), s(34), ID_CLOUD_BTN_CHECK_FW, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(348), s(268), s(156), s(34), ID_CLOUD_BTN_UPDATE_FW, f_bold);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(310), s(238), s(34), ID_CLOUD_BTN_REDETECT_LOCAL, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(266), s(310), s(238), s(34), ID_CLOUD_BTN_CLEAR, f_bold);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(352), s(238), s(34), ID_CLOUD_BTN_UNBIND_DEV, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(266), s(352), s(238), s(34), ID_CLOUD_BTN_UNBIND_BLE, f_bold);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(394), s(484), s(34), ID_CLOUD_BTN_QR_WIN, f_bold);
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
                RECT { left: s(12), top: s(8), right: cr.right - s(12), bottom: s(216) },
                col_card(),
                col_border(),
                s(10),
            );
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
            draw_text(hdc, "1. TUYA DEVELOPER ACCOUNT (BYOK — developer.tuya.com)", RECT { left: s(20), top: s(12), right: cr.right - s(20), bottom: s(32) }, col_green(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Enter keys -> [Detect Servers] or pick a region -> [Fetch Devices & Keys].", RECT { left: s(20), top: s(34), right: cr.right - s(20), bottom: s(54) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            draw_text(hdc, "Region / Server:", RECT { left: s(20), top: s(58), right: s(152), bottom: s(82) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Endpoint Host:", RECT { left: s(20), top: s(89), right: s(152), bottom: s(113) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Access ID:", RECT { left: s(20), top: s(121), right: s(152), bottom: s(145) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Access Secret:", RECT { left: s(20), top: s(153), right: s(152), bottom: s(177) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "App UID (optional):", RECT { left: s(20), top: s(185), right: s(152), bottom: s(209) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);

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
            if code == 1 && id == ID_CLOUD_REGION {
                sync_cloud_endpoint_from_combo();
                autosave_cloud_fields(true);
                return 0;
            }
            if code == EN_KILLFOCUS && id == ID_CLOUD_ENDPOINT {
                apply_cloud_endpoint_edit(true);
                return 0;
            }
            if code == EN_KILLFOCUS && matches!(id, ID_CLOUD_ACC_ID | ID_CLOUD_SECRET | ID_CLOUD_UID) {
                autosave_cloud_fields(true);
                return 0;
            }
            if code == BN_CLICKED && id == ID_CLOUD_BTN_DETECT_REG {
                if UI.with(|c| c.borrow().as_ref().map(|s| s.busy).unwrap_or(false)) {
                    return 0;
                }
                autosave_cloud_fields(false);
                let acc_id = read_edit_string(G_CL_ID.load(Ordering::Acquire) as HWND);
                let acc_sec = read_edit_string_raw(G_CL_SEC.load(Ordering::Acquire) as HWND);
                let uid = read_edit_string(G_CL_UID.load(Ordering::Acquire) as HWND);
                let cur_ep = read_edit_string(G_CL_ENDPOINT.load(Ordering::Acquire) as HWND);
                let detect_gen = G_CLOUD_DETECT_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                spawn_worker("Sync Tuya Endpoints & Detect Active Project Servers", move || {
                    let mut out = WorkOutcome::log_only(Vec::new());
                    if acc_id.trim().is_empty() || acc_sec.trim().is_empty() {
                        let (eps, synced, note, _new_h) = tuya_cloud::fetch_available_endpoints_catalog();
                        out.logs.push(note);
                        out.logs.push(format!(
                            "Available Tuya Developer OpenAPI servers ({} | live_docs={synced}):",
                            eps.len()
                        ));
                        let list: Vec<tuya_cloud::RegionProbeResult> = eps
                            .into_iter()
                            .map(|ep| {
                                out.logs.push(format!(
                                    "  * {:<22} | {:<16} | https://{}",
                                    ep.code, ep.label, ep.host
                                ));
                                tuya_cloud::RegionProbeResult {
                                    code: ep.code,
                                    label: ep.label,
                                    host: ep.host,
                                    from_docs: ep.from_docs,
                                    enabled: false,
                                    device_count: None,
                                    elapsed_ms: 0,
                                    error_code: None,
                                    detail: "Available".to_string(),
                                }
                            })
                            .collect();
                        out.logs.push(
                            "Enter your Access ID & Access Secret above and click [Detect Servers] to automatically detect which Data Center(s) are active on your project."
                                .to_string(),
                        );
                        if G_CLOUD_DETECT_GEN.load(Ordering::Acquire) == detect_gen {
                            out.detected_regions = Some(list);
                        }
                        return out;
                    }
                    let extra = if cur_ep.contains('.') { Some(cur_ep.as_str()) } else { None };
                    let scan = tuya_cloud::detect_project_regions_with_discovery(
                        &acc_id, &acc_sec, &uid, extra,
                    );
                    out.logs.push(scan.docs_note.clone());
                    let active_count = scan.results.iter().filter(|r| r.enabled).count();
                    out.logs.push(format!(
                        "Tuya Developer Server Scan complete ({active_count}/{} Data Centers enabled on this project):",
                        scan.results.len()
                    ));
                    for r in &scan.results {
                        let mark = if r.enabled { "[ACTIVE]" } else { "[  --  ]" };
                        out.logs.push(format!(
                            "  {mark} {:<16} | https://{:<26} | {}",
                            r.label, r.host, r.detail
                        ));
                    }
                    if G_CLOUD_DETECT_GEN.load(Ordering::Acquire) == detect_gen {
                        if let Some(best) = tuya_cloud::recommended_region(&scan.results) {
                            let (_c, label, host) = tuya_cloud::describe_region_or_host(&best);
                            out.logs.push(format!(
                                "Auto-selected active server: {label} (https://{host}). You can also choose any other server from the dropdown or edit Endpoint Host directly!"
                            ));
                            out.set_cloud_region = Some(best);
                        } else {
                            out.logs.push(
                                "No Data Center accepted these credentials. Verify your Access ID & Access Secret at developer.tuya.com -> Cloud -> Project -> Overview."
                                    .to_string(),
                            );
                        }
                        out.detected_regions = Some(scan.results);
                    }
                    out
                });
                return 0;
            }
            if code == BN_CLICKED && id == ID_CLOUD_BTN_QR_WIN {
                autosave_cloud_fields(false);
                let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                open_qr_window(if !main_hw.is_null() { main_hw } else { hwnd });
                return 0;
            }
            if code == BN_CLICKED && id == ID_CLOUD_BTN_CLEAR {
                tuya_cloud::clear_token_cache();
                G_CLOUD_DETECT_GEN.fetch_add(1, Ordering::AcqRel);
                if let Ok(mut det) = detected_regions_store().lock() {
                    *det = None;
                }
                set_edit_string(G_CL_ID.load(Ordering::Acquire), "");
                set_edit_string(G_CL_SEC.load(Ordering::Acquire), "");
                set_edit_string(G_CL_UID.load(Ordering::Acquire), "");
                set_edit_string(G_ADV_TOK.load(Ordering::Acquire), "");
                let cur_reg = UI.with(|c| {
                    c.borrow()
                        .as_ref()
                        .map(|s| s.cfg.cloud_region.clone())
                        .unwrap_or_else(|| "us".to_string())
                });
                populate_cloud_region_combo(G_CL_REG.load(Ordering::Acquire) as HWND, &cur_reg, None);
                let upd = UI.with(|cell| {
                    cell.borrow_mut().as_mut().map(|st| {
                        st.cfg.clear_cloud_credentials();
                        maybe_save_config(&st.cfg);
                        let (hl, txt) = st.push_log(
                            "Cleared Tuya Developer credentials. Local IP, Device ID, Local Key, Cloud profile (locked) & custom colors preserved!".to_string(),
                        );
                        (st.h_via, st.h_sync, hl, txt)
                    })
                });
                if let Some((via_hw, sync_hw, hl, txt)) = upd {
                    sync_log_control(hl, &txt);
                    if via_hw != 0 && SendMessageW(via_hw as HWND, CB_GETCURSEL, 0, 0) == 3 {
                        SendMessageW(via_hw as HWND, CB_SETCURSEL, 1, 0);
                    }
                    if sync_hw != 0 && SendMessageW(sync_hw as HWND, CB_GETCURSEL, 0, 0) == 3 {
                        SendMessageW(sync_hw as HWND, CB_SETCURSEL, 1, 0);
                    }
                    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                    if !main_hw.is_null() && IsWindow(main_hw) != 0 {
                        apply_view_visibility(main_hw);
                        tray_sync_from_state(main_hw);
                        sync_live_sync_snapshot(main_hw);
                    }
                }
            } else if code == BN_CLICKED && id == ID_CLOUD_BTN_REDETECT_LOCAL {
                let cfg = read_form_config();
                spawn_worker("Explicitly re-detect DeviceProfile from live LAN / BLE DPs", move || {
                    let mut out = WorkOutcome::log_only(Vec::new());
                    let old_sum = cfg.profile.summary();
                    let can_lan = !cfg.device_id.trim().is_empty() && cfg.local_key.len() == 16;
                    let can_ble = !cfg.ble_mac.trim().is_empty() && !cfg.device_id.trim().is_empty() && cfg.local_key.len() >= 6;
                    if !can_lan && !can_ble {
                        out.logs.push("Configure Device ID + Local Key (and IP or BLE MAC) before re-detecting locally.".to_string());
                        return out;
                    }
                    let mut prof = cfg.profile.clone();
                    if can_lan {
                        match tuya_lan::pooled_query_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version) {
                            Ok(res) => {
                                prof.force_infer_from_live_dps(&res.dps, "lan");
                                let new_sum = prof.summary();
                                out.logs.push(format!(
                                    "Explicitly re-detected DeviceProfile from live LAN v{} ({} | {}ms):",
                                    res.version, res.resolved_ip, res.elapsed_ms
                                ));
                                out.logs.push(format!("  Before: {old_sum}"));
                                out.logs.push(format!("  After : {new_sum}"));
                                if res.ip_changed {
                                    out.set_ip = Some(res.resolved_ip);
                                }
                                if res.version != "auto" {
                                    out.set_proto = Some(res.version);
                                }
                                out.set_profile = Some(prof);
                                out.set_online = Some(true);
                                out.new_dps = Some(res.dps);
                                return out;
                            }
                            Err(e) => out.logs.push(format!("LAN query failed ({e}); checking BLE fallback...")),
                        }
                    }
                    if can_ble {
                        match ble::ble_query_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key) {
                            Ok((dps, hw)) => {
                                prof.force_infer_from_live_dps(&dps, "ble");
                                let new_sum = prof.summary();
                                out.logs.push(format!("Explicitly re-detected DeviceProfile from live BLE ({hw}):"));
                                out.logs.push(format!("  Before: {old_sum}"));
                                out.logs.push(format!("  After : {new_sum}"));
                                out.set_profile = Some(prof);
                                out.set_online = Some(true);
                                out.new_dps = Some(dps);
                                return out;
                            }
                            Err(e) => out.logs.push(format!("BLE query failed: {e}")),
                        }
                    }
                    out.logs.push("Could not reach bulb over LAN or BLE; existing DeviceProfile kept unchanged.".to_string());
                    out
                });
            } else if code == BN_CLICKED && id == ID_CLOUD_BTN_UNBIND_BLE {
                if UI.with(|c| c.borrow().as_ref().map(|s| s.busy).unwrap_or(false)) {
                    return 0;
                }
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
                    "Send official Bluetooth LE UNBIND command (CMD_UNBIND 0x0005 / RESET 0x0006) to this bulb?\r\n\r\nDevice ID: {}\r\nBLE MAC: {}\r\n\r\nWARNING: The bulb will be unbound and reset to pairing mode! Its current Local Key will stop working.\r\n\r\nContinue?",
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
                        }
                        Err(e) => out.logs.push(format!("BLE Unbind ERROR: {e}")),
                    }
                    out
                });
            } else if code == BN_CLICKED
                && (id == ID_CLOUD_BTN_DEVS
                    || id == ID_CLOUD_BTN_TOKEN
                    || id == ID_CLOUD_BTN_REFRESH_SPEC
                    || id == ID_CLOUD_BTN_CHECK_FW
                    || id == ID_CLOUD_BTN_UPDATE_FW
                    || id == ID_CLOUD_BTN_UNBIND_DEV)
            {
                if id != ID_CLOUD_BTN_TOKEN && UI.with(|c| c.borrow().as_ref().map(|s| s.busy).unwrap_or(false)) {
                    return 0;
                }
                let reg = read_effective_cloud_region();
                let acc_id = read_edit_string(G_CL_ID.load(Ordering::Acquire) as HWND);
                let acc_sec = read_edit_string_raw(G_CL_SEC.load(Ordering::Acquire) as HWND);
                let uid = read_edit_string(G_CL_UID.load(Ordering::Acquire) as HWND);

                UI.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.cfg.cloud_region = reg.clone();
                        st.cfg.cloud_access_id = acc_id.clone();
                        st.cfg.cloud_access_secret = acc_sec.clone();
                        st.cfg.cloud_uid = uid.clone();
                        maybe_save_config(&st.cfg);
                    }
                });

                if id == ID_CLOUD_BTN_UNBIND_DEV {
                    let cfg = read_form_config();
                    if !cfg.has_cloud_credentials() {
                        let log_upd = UI.with(|c| {
                            c.borrow_mut().as_mut().map(|st| {
                                st.push_log("Enter your Access ID & Access Secret above to unbind from Tuya Developer.".to_string())
                            })
                        });
                        if let Some((hl, txt)) = log_upd { sync_log_control(hl, &txt); }
                        return 0;
                    }
                    if cfg.device_id.trim().is_empty() {
                        let log_upd = UI.with(|c| {
                            c.borrow_mut().as_mut().map(|st| {
                                st.push_log("Device ID is empty. Enter or fetch Device ID first.".to_string())
                            })
                        });
                        if let Some((hl, txt)) = log_upd { sync_log_control(hl, &txt); }
                        return 0;
                    }
                    let prompt = format!(
                        "UNBIND (remove) this bulb from your Tuya Developer account (developer.tuya.com)?\r\n\r\nDevice ID: {}\r\n\r\nWARNING: The bulb will be removed from your cloud project and its current Local Key will stop working! You will need to pair it again to control it.\r\n\r\nContinue?",
                        cfg.device_id
                    );
                    let w_msg = to_wide(&prompt);
                    let w_cap = to_wide("Confirm Bulb Unbind — Tuya Developer");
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
                                .map(|st| st.push_log("Tuya Developer unbind cancelled by user.".to_string()))
                        });
                        if let Some((hl, txt)) = log_upd { sync_log_control(hl, &txt); }
                        return 0;
                    }
                    spawn_worker("Unbind bulb from Tuya Developer account (DELETE)", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        match tuya_cloud::unbind_cloud_device(&reg, &acc_id, &acc_sec, &cfg.device_id) {
                            Ok(msg) => {
                                tuya_lan::close_pooled_lan();
                                out.set_online = Some(false);
                                out.set_power = Some(false);
                                out.set_localkey = Some(String::new());
                                out.logs.push(msg);
                                out.logs.push("The old Local Key is now invalidated. Use [Pair / BLE] whenever you want to pair again.".to_string());
                            }
                            Err(e) => out.logs.push(format!("Tuya Developer Unbind ERROR: {e}")),
                        }
                        out
                    });
                } else if id == ID_CLOUD_BTN_REFRESH_SPEC {
                    let cfg = read_form_config();
                    spawn_worker("Check & refresh official bulb specifications from Tuya Cloud", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        if !cfg.has_cloud_credentials() {
                            out.logs.push("Enter your Access ID & Access Secret above to refresh official bulb specs from Cloud.".to_string());
                            return out;
                        }
                        if cfg.device_id.trim().is_empty() {
                            out.logs.push("Device ID is empty. Click [Fetch Devices & Keys] or enter Device ID first.".to_string());
                            return out;
                        }
                        let old_sum = cfg.profile.summary();
                        let mut prof = cfg.profile.clone();
                        match tuya_cloud::query_cloud_full(&reg, &acc_id, &acc_sec, &cfg.device_id, &mut prof) {
                            Ok((dps, online)) => {
                                let new_sum = prof.summary();
                                if old_sum == new_sum {
                                    out.logs.push(format!("Bulb specifications already up to date (Cloud locked): {new_sum}"));
                                } else {
                                    out.logs.push("Bulb specifications UPDATED from official Tuya Cloud:".to_string());
                                    out.logs.push(format!("  Before: {old_sum}"));
                                    out.logs.push(format!("  After : {new_sum}"));
                                }
                                out.set_profile = Some(prof);
                                out.set_online = Some(online);
                                out.new_dps = Some(dps);
                                // Also resolve LAN IP:Port & Wi-Fi MAC via Tuya Developer `factory-infos` + Layer-2 ARP / TCP 6668!
                                let factory_mac = tuya_cloud::fetch_cloud_factory_infos(
                                    &reg,
                                    &acc_id,
                                    &acc_sec,
                                    std::slice::from_ref(&cfg.device_id),
                                )
                                .remove(&cfg.device_id.to_ascii_lowercase())
                                .unwrap_or_default();
                                if !factory_mac.is_empty() {
                                    out.set_wifi_mac = Some(factory_mac.clone());
                                }
                                let active_entry = cfg.bulbs.get(cfg.active_bulb_index);
                                let saved_wmac = if !factory_mac.is_empty() {
                                    factory_mac
                                } else {
                                    active_entry.map(|b| b.wifi_mac.clone()).unwrap_or_default()
                                };
                                let pref_port = active_entry.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                                if cfg.ip.trim().is_empty() || !saved_wmac.is_empty() {
                                    tuya_lan::close_pooled_lan_for(&cfg.device_id);
                                    let target = tuya_lan::CloudLanTarget {
                                        device_id: cfg.device_id.clone(),
                                        local_key: cfg.local_key.clone(),
                                        cloud_ip: String::new(),
                                        wifi_mac: saved_wmac,
                                        ble_mac: cfg.ble_mac.clone(),
                                        hint_ip: cfg.ip.clone(),
                                        preferred_port: pref_port,
                                    };
                                    let lan_hits = tuya_lan::discover_lan_for_cloud_bulbs(2, &[target]);
                                    if let Some(ld) = lan_hits.iter().find(|x| !x.auth_mismatch && x.device_id == cfg.device_id) {
                                        let eff_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                                        out.set_ip = Some(if eff_port == default_lan_port() {
                                            ld.ip.clone()
                                        } else {
                                            format_ip_port(&ld.ip, eff_port)
                                        });
                                        out.set_lan_port = Some(eff_port);
                                        if !ld.wifi_mac.is_empty() {
                                            out.set_wifi_mac = Some(ld.wifi_mac.clone());
                                        }
                                        if ld.version != "auto" {
                                            out.set_proto = Some(ld.version.clone());
                                        }
                                        out.logs.push(format!(
                                            "  LAN IP:Port resolved via {} -> {}:{} (v{})",
                                            ld.discovery_source, ld.ip, eff_port, ld.version
                                        ));
                                    }
                                }
                            }
                            Err(e) => out.logs.push(format!("Refresh Bulb Specs ERROR: {e}")),
                        }
                        out
                    });
                } else if id == ID_CLOUD_BTN_CHECK_FW {
                    let cfg = read_form_config();
                    spawn_worker("Check bulb firmware version & OTA updates (Tuya OpenAPI v2.0)", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        if !cfg.has_cloud_credentials() {
                            out.logs.push("Enter your Access ID & Access Secret above to check firmware updates via Tuya Cloud.".to_string());
                            return out;
                        }
                        if cfg.device_id.trim().is_empty() {
                            out.logs.push("Device ID is empty. Click [Fetch Devices & Keys] or enter Device ID first.".to_string());
                            return out;
                        }
                        match tuya_cloud::check_firmware_updates(&reg, &acc_id, &acc_sec, &cfg.device_id) {
                            Ok(mods) => {
                                if mods.is_empty() {
                                    out.logs.push("Tuya Cloud returned 0 firmware modules for this device.".to_string());
                                } else {
                                    out.logs.push(format!("Firmware check ({} module(s)):", mods.len()));
                                    let mut any_upd = false;
                                    for m in &mods {
                                        let ver = if m.has_update() && !m.target_version.is_empty() {
                                            any_upd = true;
                                            format!("{} -> {}", m.current_version, m.target_version)
                                        } else {
                                            m.current_version.clone()
                                        };
                                        let note = if m.desc.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" | Notes: {}", m.desc)
                                        };
                                        out.logs.push(format!(
                                            "  * [ch {}] {}: v{} [{}]{}",
                                            m.channel,
                                            m.type_desc,
                                            ver,
                                            m.status_text(),
                                            note
                                        ));
                                    }
                                    if any_upd {
                                        out.logs.push("Firmware update available! Click [Update Firmware] to install (asks confirmation first).".to_string());
                                    } else {
                                        out.logs.push("Firmware is already up to date.".to_string());
                                    }
                                }
                            }
                            Err(e) => out.logs.push(format!("Check Firmware ERROR: {e}")),
                        }
                        out
                    });
                } else if id == ID_CLOUD_BTN_UPDATE_FW {
                    let cfg = read_form_config();
                    spawn_worker("Check available OTA firmware update (Tuya OpenAPI v2.0)", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        if !cfg.has_cloud_credentials() {
                            out.logs.push("Enter your Access ID & Access Secret above to update firmware via Tuya Cloud.".to_string());
                            return out;
                        }
                        if cfg.device_id.trim().is_empty() {
                            out.logs.push("Device ID is empty. Click [Fetch Devices & Keys] or enter Device ID first.".to_string());
                            return out;
                        }
                        let mods = match tuya_cloud::check_firmware_updates(&reg, &acc_id, &acc_sec, &cfg.device_id) {
                            Ok(m) => m,
                            Err(e) => {
                                out.logs.push(format!("Firmware check ERROR: {e}"));
                                return out;
                            }
                        };
                        let Some(target) = mods.into_iter().find(|m| m.has_update()) else {
                            out.logs.push("Firmware is already up to date — no OTA update available.".to_string());
                            return out;
                        };
                        out.logs.push(format!(
                            "OTA update available on channel {} ({}: {} -> {}) — awaiting user confirmation...",
                            target.channel, target.type_desc, target.current_version, target.target_version
                        ));
                        *ota_confirm_pending()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner()) = Some(PendingOtaConfirm {
                            reg,
                            acc_id,
                            acc_sec,
                            device_id: cfg.device_id.clone(),
                            target,
                        });
                        let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                        if !main_hw.is_null() {
                            unsafe {
                                PostMessageW(main_hw, WM_APP_OTA_CONFIRM, 0, 0);
                            }
                        }
                        out
                    });
                } else if id == ID_CLOUD_BTN_DEVS {
                    let (cur_dev_id, saved_bulbs) = UI.with(|c| {
                        c.borrow()
                            .as_ref()
                            .map(|s| (s.cfg.device_id.clone(), s.cfg.bulbs.clone()))
                            .unwrap_or_else(|| (String::new(), Vec::new()))
                    });
                    spawn_worker("Fetch devices, Local Keys & LAN IP:Port via BYOK Cloud OpenAPI", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        match tuya_cloud::fetch_cloud_devices(&reg, &acc_id, &acc_sec, &uid) {
                            Ok(devs) => {
                                let host = tuya_cloud::region_host(&reg);
                                out.sync_cloud_source_ids = Some((
                                    "dev".to_string(),
                                    devs.iter().map(|d| d.device_id.clone()).collect(),
                                ));
                                if devs.is_empty() {
                                    out.logs.push(format!("Connected to {host} OK, but 0 devices were found in this project/data center."));
                                    out.logs.push("Hint: In developer.tuya.com -> Cloud -> [Your Project] -> Devices -> Link App Account, scan the QR code with Smart Life/Tuya Smart, and ensure the Data Center matches your app account (e.g. 'us' Western America for Brazil/Americas).".to_string());
                                } else {
                                    out.logs.push(format!("Tuya Cloud OpenAPI ({host}): {} device(s) found:", devs.len()));
                                    for d in &devs {
                                        let m_tag = if !d.product_name.is_empty() {
                                            format!(" | Model='{}'", d.product_name)
                                        } else if !d.model.is_empty() {
                                            format!(" | Model='{}'", d.model)
                                        } else {
                                            String::new()
                                        };
                                        let mac_tag = if d.mac.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" | MAC={}", d.mac)
                                        };
                                        out.logs.push(format!(
                                            "  * {} | ID={}{}{} | UUID={} | Online={}",
                                            d.name, d.device_id, m_tag, mac_tag, d.uuid, d.online
                                        ));
                                    }
                                    // Prefer keeping current active device selected if present; otherwise select the first device.
                                    let active_dev = devs
                                        .iter()
                                        .find(|d| !cur_dev_id.trim().is_empty() && d.device_id == cur_dev_id.trim())
                                        .or_else(|| devs.first());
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
                                        let cloud_q = tuya_cloud::query_cloud_full(
                                            &reg,
                                            &acc_id,
                                            &acc_sec,
                                            &d.device_id,
                                            &mut prof,
                                        );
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
                                            cloud_sources: vec!["dev".to_string()],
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
                                                "  -> LAN not found on current subnet for '{}' (bulb may be powered off or on a different remote Wi-Fi; Tuya Dev works remotely!).",
                                                entry.name
                                            ));
                                        }
                                        if let Ok((dps, online)) = cloud_q {
                                            entry.profile = prof.clone();
                                            entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                                            entry.profile_device_id = d.device_id.clone();
                                            if active_dev.is_some_and(|a| a.device_id == d.device_id) {
                                                out.set_online = Some(online);
                                                out.new_dps = Some(dps);
                                            }
                                        }
                                        out.upsert_bulbs.push(entry);
                                    }
                                    if let Some(a) = active_dev {
                                        out.select_bulb_device_id = Some(a.device_id.clone());
                                        out.logs.push(format!(
                                            "Imported/updated {} bulb(s) into your Bulb selector! Active: '{}' ({}).",
                                            devs.len(),
                                            a.name,
                                            a.device_id
                                        ));
                                    }
                                }
                            }
                            Err(e) => out.logs.push(format!("Tuya Cloud ERROR: {e}")),
                        }
                        out
                    });
                } else {
                    // Open the 1-Click Pair New Bulb (No Phone) wizard right after saving Cloud keys!
                    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                    open_adv_window(if !main_hw.is_null() { main_hw } else { hwnd });
                }
            }
            0
        }
        WM_CLOSE => {
            autosave_cloud_fields(false);
            restore_parent_focus(G_ADV_HWND.load(Ordering::Acquire) as HWND);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_CLOUD_HWND.store(0, Ordering::Release);
            G_CL_REG.store(0, Ordering::Release);
            G_CL_ENDPOINT.store(0, Ordering::Release);
            G_CL_ID.store(0, Ordering::Release);
            G_CL_SEC.store(0, Ordering::Release);
            G_CL_UID.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_cloud_window(owner: HWND) {
    let existing = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbCloudWinClass");
    if !G_CLOUD_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(cloud_wnd_proc),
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
            G_CLOUD_REG.store(true, Ordering::Release);
        }
    }
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: sc(524, p), bottom: sc(446, p) };
    let _ = AdjustWindowRectEx(&mut rc, style, 0, 0);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 2;

    let title = to_wide("Tuya Developer (developer.tuya.com) — Keys, Specs & OTA");
    let real_owner = resolve_main_owner(owner);
    let hw = CreateWindowExW(0, cls_name.as_ptr(), title.as_ptr(), style, x.max(wa.left), y.max(wa.top), w, h, real_owner, ptr::null_mut(), hinst, ptr::null_mut());
    if !hw.is_null() {
        G_CLOUD_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
