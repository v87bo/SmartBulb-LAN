use super::*;

// =========================================================================
// ADVANCED / BLE / WI-FI PROVISIONING SUBWINDOW
// =========================================================================

pub(super) static G_ADV_MAC: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ADV_UUID: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ADV_SSID: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ADV_PWD: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ADV_TOK: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn adv_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_mono = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;

            let cfg = UI.with(|c| c.borrow().as_ref().map(|st| st.cfg.clone()).unwrap_or_default());

            // STEP 1 (Top, primary): Wi-Fi 2.4 GHz + 1-Click Bluetooth Pairing (No Phone!)
            let h_ssid = create_child(hwnd, "EDIT", &cfg.wifi_ssid, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(138), s(56), s(166), s(24), ID_ADV_SSID, f_mono);
            let h_pwd = create_child(hwnd, "EDIT", &cfg.wifi_password, WS_BORDER | ES_PASSWORD | ES_AUTOHSCROLL | WS_TABSTOP, s(382), s(56), s(158), s(24), ID_ADV_PWD, f_mono);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(90), s(520), s(36), ID_ADV_BTN_PROV_BLE, f_bold);

            // STEP 2 (Bottom, optional): AP Hotspot (no Bluetooth) & BLE Diagnostics
            let h_mac = create_child(hwnd, "EDIT", &cfg.ble_mac, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(138), s(170), s(158), s(24), ID_ADV_MAC, f_mono);
            let h_uuid = create_child(hwnd, "EDIT", &cfg.uuid, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(352), s(170), s(188), s(24), ID_ADV_UUID, f_mono);
            let h_tok = create_child(hwnd, "EDIT", &cfg.wifi_token, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(138), s(202), s(236), s(24), ID_ADV_TOK, f_mono);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(382), s(200), s(158), s(28), ID_ADV_BTN_GEN_TOK, f_bold);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(238), s(166), s(32), ID_ADV_BTN_SCAN_BLE, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(194), s(238), s(166), s(32), ID_ADV_BTN_PROBE_BLE, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(368), s(238), s(172), s(32), ID_ADV_BTN_PROV_AP, f_bold);

            G_ADV_MAC.store(h_mac as usize, Ordering::Release);
            G_ADV_UUID.store(h_uuid as usize, Ordering::Release);
            G_ADV_SSID.store(h_ssid as usize, Ordering::Release);
            G_ADV_PWD.store(h_pwd as usize, Ordering::Release);
            G_ADV_TOK.store(h_tok as usize, Ordering::Release);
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
                RECT { left: s(12), top: s(8), right: cr.right - s(12), bottom: s(134) },
                col_card(),
                col_border(),
                s(10),
            );
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
            draw_text(hdc, "1. PAIR BULB TO TUYA DEVELOPER ACCOUNT (NO PHONE!)", RECT { left: s(20), top: s(12), right: cr.right - s(20), bottom: s(32) }, col_green(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Reset bulb (off/on 3x-6x until blinking fast), enter 2.4 GHz Wi-Fi below & click Pair:", RECT { left: s(20), top: s(33), right: cr.right - s(20), bottom: s(53) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            draw_text(hdc, "Wi-Fi 2.4G Name:", RECT { left: s(20), top: s(56), right: s(132), bottom: s(80) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "Password:", RECT { left: s(310), top: s(56), right: s(378), bottom: s(80) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            draw_round_box(
                hdc,
                RECT { left: s(12), top: s(140), right: cr.right - s(12), bottom: s(276) },
                col_card(),
                col_border(),
                s(10),
            );
            draw_text(hdc, "2. OPTIONAL: AP HOTSPOT (NO BLUETOOTH) & BLE DIAGNOSTICS", RECT { left: s(20), top: s(143), right: cr.right - s(20), bottom: s(163) }, col_amber(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "BLE MAC (auto):", RECT { left: s(20), top: s(170), right: s(132), bottom: s(194) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "UUID:", RECT { left: s(304), top: s(170), right: s(348), bottom: s(194) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(hdc, "AP Token (auto):", RECT { left: s(20), top: s(202), right: s(132), bottom: s(226) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            draw_text(
                hdc,
                "Destination: phone-free pairing (BLE / AP) binds directly to your Tuya Developer (BYOK) project.\r\nWant the bulb in the Smart Life app / Cloud QR too? Pair once in Smart Life on your phone, then import via [Cloud / QR Setup].\r\nAP mode (no Bluetooth): [Gen AP Token] while online -> connect Wi-Fi to 'SmartLife-XXXX' (slow blink) -> [Send Wi-Fi (AP)].",
                RECT { left: s(20), top: s(280), right: cr.right - s(20), bottom: cr.bottom - s(10) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_WORDBREAK,
            );

            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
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
            if code == EN_KILLFOCUS
                && matches!(id, ID_ADV_MAC | ID_ADV_UUID | ID_ADV_SSID | ID_ADV_PWD | ID_ADV_TOK)
            {
                autosave_adv_fields(true);
                return 0;
            }
            if code == BN_CLICKED {
                autosave_adv_fields(false);
                match id {
                    ID_ADV_BTN_SCAN_BLE => {
                        spawn_worker("Scan Bluetooth LE (5s)", || {
                            let mut out = WorkOutcome::log_only(Vec::new());
                            match ble::scan_ble_devices(5) {
                                Ok(devs) => {
                                    let mut seen_map = HashMap::new();
                                    out.logs.push(format!("BLE scan done: {} device(s) found.", devs.len()));
                                    for d in &devs {
                                        let norm = normalize_mac(&d.mac);
                                        if !norm.is_empty() {
                                            seen_map
                                                .entry(norm)
                                                .and_modify(|prev: &mut i16| {
                                                    if d.rssi > *prev {
                                                        *prev = d.rssi;
                                                    }
                                                })
                                                .or_insert(d.rssi);
                                        }
                                        let tag = if d.is_tuya { " [TUYA-COMPAT]" } else { "" };
                                        let pv = d.protocol_ver.map(|v| format!("v{v}")).unwrap_or_else(|| "-".to_string());
                                        out.logs.push(format!(
                                            "  * {} | RSSI={} | Name='{}' | Proto={}{}",
                                            d.mac, d.rssi, d.name, pv, tag
                                        ));
                                    }
                                    out.ble_scan_result = Some(Ok(seen_map));
                                    if let Some(tuya) = devs.iter().find(|d| d.is_tuya) {
                                        out.set_mac = Some(tuya.mac.clone());
                                        if !tuya.decoded_uuid.is_empty() {
                                            out.set_uuid = Some(tuya.decoded_uuid.clone());
                                            out.logs.push(format!("Decoded PID='{}' | UUID='{}'", tuya.decoded_pid, tuya.decoded_uuid));
                                        }
                                        let ble_hint = tuya
                                            .protocol_ver
                                            .map(|v| format!("Tuya BLE v{v}"))
                                            .unwrap_or_else(|| "Tuya BLE".to_string());
                                        out.set_local_identity = Some((tuya.decoded_pid.clone(), ble_hint));
                                        if !is_default_bulb_name(&tuya.name) {
                                            out.detected_device_name = Some(tuya.name.clone());
                                        }
                                        out.logs.push(format!("Auto-selected BLE bulb: {}", tuya.mac));
                                    }
                                }
                                Err(e) => {
                                    out.ble_scan_result = Some(Err(e.clone()));
                                    out.logs.push(format!("BLE scan ERROR: {e}"));
                                }
                            }
                            out
                        });
                    }
                    ID_ADV_BTN_PROBE_BLE => {
                        let cfg = read_form_config();
                        spawn_worker("Deep BLE Diagnostics (Adv + DEVICE_INFO + PAIR)", move || {
                            let (dev_opt, logs) = ble::probe_ble_bulb(Some(&cfg.ble_mac));
                            let mut out = WorkOutcome::log_only(logs);
                            if let Some(d) = dev_opt {
                                out.set_mac = Some(d.mac);
                                if !d.decoded_uuid.is_empty() {
                                    out.set_uuid = Some(d.decoded_uuid);
                                }
                                let ble_hint = d
                                    .protocol_ver
                                    .map(|v| format!("Tuya BLE v{v}"))
                                    .unwrap_or_else(|| "Tuya BLE".to_string());
                                out.set_local_identity = Some((d.decoded_pid, ble_hint));
                                if !is_default_bulb_name(&d.name) {
                                    out.detected_device_name = Some(d.name);
                                }
                            }
                            out
                        });
                    }
                    ID_ADV_BTN_GEN_TOK => {
                        let cfg = read_form_config();
                        spawn_worker("Generate Phone-Free AP Pairing Token (developer.tuya.com)", move || {
                            let mut out = WorkOutcome::log_only(Vec::new());
                            if !cfg.has_cloud_credentials() {
                                out.logs.push("Configure your Access ID & Access Secret in [Cloud / QR Setup] first.".to_string());
                                return out;
                            }
                            match tuya_cloud::create_pairing_token_auto(
                                &cfg.cloud_region,
                                &cfg.cloud_access_id,
                                &cfg.cloud_access_secret,
                                &cfg.cloud_uid,
                                "AP",
                            ) {
                                Ok(pt) => {
                                    out.logs.push(format!(
                                        "Official AP Pairing Token ready (Asset={}, valid {}s).",
                                        pt.asset_id, pt.expire_secs
                                    ));
                                    out.logs.push("Now connect Windows Wi-Fi to the bulb's 'SmartLife-XXXX' hotspot (slow blink) and click [Send Wi-Fi (AP)]!".to_string());
                                    out.set_token = Some(pt.full_token.clone());
                                    out.set_token_ts = Some(
                                        std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .map(|d| d.as_secs())
                                            .unwrap_or(0),
                                    );
                                }
                                Err(e) => out.logs.push(format!("Pairing Token ERROR: {e}")),
                            }
                            out
                        });
                    }
                    ID_ADV_BTN_PROV_BLE => {
                        let cfg = read_form_config();
                        spawn_worker("Pair Bulb Directly to Account over BLE (No Phone!)", move || {
                            let mut out = WorkOutcome::log_only(Vec::new());
                            if cfg.wifi_ssid.trim().is_empty() {
                                out.logs.push("ERROR: Enter your 2.4 GHz Wi-Fi SSID first.".to_string());
                                return out;
                            }
                            let has_cloud = cfg.has_cloud_credentials();
                            if !has_cloud && cfg.wifi_token.trim().is_empty() {
                                out.logs.push("ERROR: Configure Access ID & Access Secret in [Cloud / QR Setup] first (so SmartBulb-LAN can bind the bulb directly to your developer.tuya.com account without an Android app)!".to_string());
                                return out;
                            }

                            // Step 1: Auto-detect blinking Tuya BLE bulb FIRST so we have its UUID for the BLE token!
                            let (target_mac, target_uuid) = match ble::find_tuya_ble_bulb_for_pairing(&cfg.ble_mac, 4) {
                                Ok(dev) => {
                                    out.logs.push(format!(
                                        "[1/4] Found BLE bulb {} (RSSI={}, Bound={:?}, UUID='{}').",
                                        dev.mac, dev.rssi, dev.is_bound, dev.decoded_uuid
                                    ));
                                    out.set_mac = Some(dev.mac.clone());
                                    if !dev.decoded_uuid.is_empty() {
                                        out.set_uuid = Some(dev.decoded_uuid.clone());
                                    }
                                    let u = if !dev.decoded_uuid.is_empty() {
                                        dev.decoded_uuid
                                    } else {
                                        cfg.uuid.clone()
                                    };
                                    (dev.mac, u)
                                }
                                Err(e) => {
                                    if !cfg.ble_mac.trim().is_empty() {
                                        out.logs.push(format!("[1/4] BLE scan note: {e}; trying saved MAC {}...", cfg.ble_mac));
                                        (cfg.ble_mac.clone(), cfg.uuid.clone())
                                    } else {
                                        out.logs.push(format!("[1/4] BLE scan ERROR: {e}"));
                                        return out;
                                    }
                                }
                            };

                            // Step 2: Snapshot existing (device_id, local_key) pairs & mint official phone-free BLE pairing token (with extension.uuid!)
                            let known_before: Vec<(String, String)> = if has_cloud {
                                tuya_cloud::fetch_cloud_devices(
                                    &cfg.cloud_region,
                                    &cfg.cloud_access_id,
                                    &cfg.cloud_access_secret,
                                    &cfg.cloud_uid,
                                )
                                .unwrap_or_default()
                                .into_iter()
                                .map(|d| (d.device_id.clone(), d.local_key.clone()))
                                .collect()
                            } else {
                                Vec::new()
                            };

                            let (full_token, raw_token_opt) = if has_cloud {
                                let uuid_opt = if target_uuid.trim().is_empty() { None } else { Some(target_uuid.as_str()) };
                                match tuya_cloud::create_pairing_token_auto_ext(
                                    &cfg.cloud_region,
                                    &cfg.cloud_access_id,
                                    &cfg.cloud_access_secret,
                                    &cfg.cloud_uid,
                                    "BLE",
                                    uuid_opt,
                                ) {
                                    Ok(pt) => {
                                        out.logs.push(format!(
                                            "[2/4] Official BLE Pairing Token generated (Asset={}, valid {}s).",
                                            pt.asset_id, pt.expire_secs
                                        ));
                                        out.set_token = Some(pt.full_token.clone());
                                        out.set_token_ts = Some(0);
                                        (pt.full_token.clone(), Some(pt.raw_token.clone()))
                                    }
                                    Err(e) => {
                                        out.logs.push(format!("[2/4] Tuya Cloud Token ERROR: {e}"));
                                        return out;
                                    }
                                }
                            } else {
                                out.logs.push("[2/4] Using manual Pairing Token from input box.".to_string());
                                (cfg.wifi_token.trim().to_string(), None)
                            };

                            // Step 3: Send Wi-Fi SSID + Password + Official Token in UNBOUND BLE mode
                            out.logs.push(format!("[3/4] Sending 2.4 GHz Wi-Fi '{}' + Token over BLE to {target_mac}...", cfg.wifi_ssid));
                            let (sent_ok, ble_logs) = ble::provision_wifi_over_ble(
                                &target_mac,
                                &cfg.wifi_ssid,
                                &cfg.wifi_password,
                                &full_token,
                                "", // Unbound factory-reset pairing mode!
                                &target_uuid,
                                "",
                            );
                            out.logs.extend(ble_logs);
                            if !sent_ok {
                                return out;
                            }

                            // Step 4: Poll Tuya Cloud until the bulb registers & auto-discover local LAN IP!
                            if let Some(raw_tok) = raw_token_opt {
                                out.logs.push("[4/4] Waiting for bulb to join Wi-Fi & bind to your Tuya account (up to 45s)...".to_string());
                                match tuya_cloud::wait_for_paired_bulb(
                                    &cfg.cloud_region,
                                    &cfg.cloud_access_id,
                                    &cfg.cloud_access_secret,
                                    &cfg.cloud_uid,
                                    &raw_tok,
                                    &known_before,
                                    45,
                                ) {
                                    Ok(dev) => {
                                        out.logs.push(format!(
                                            "SUCCESS! Bulb '{}' bound to your account! Device ID={} | Local Key={} chars | Online={}",
                                            dev.name,
                                            dev.device_id,
                                            dev.local_key.len(),
                                            dev.online
                                        ));
                                        let mut entry = BulbEntry {
                                            name: if dev.name.trim().is_empty() {
                                                "Smart Bulb".to_string()
                                            } else {
                                                dev.name.trim().to_string()
                                            },
                                            device_id: dev.device_id.clone(),
                                            local_key: if dev.local_key.len() == 16 {
                                                tuya_lan::close_pooled_lan_for(&dev.device_id);
                                                dev.local_key.clone()
                                            } else {
                                                out.logs.push("Note: Cloud did not return a 16-char Local Key yet; click [Fetch Devices & Keys] in 5s to populate it.".to_string());
                                                String::new()
                                            },
                                            uuid: dev.uuid.clone(),
                                            ble_mac: target_mac.clone(),
                                            cloud_sources: vec!["dev".to_string()],
                                            ..BulbEntry::default()
                                        };
                                        let mut prof = DeviceProfile::default();
                                        if !dev.product_id.trim().is_empty() {
                                            prof.product_key = dev.product_id.trim().to_string();
                                        }
                                        if !dev.product_name.trim().is_empty() {
                                            prof.product_name = dev.product_name.trim().to_string();
                                        }
                                        if !dev.model.trim().is_empty() {
                                            prof.model = dev.model.trim().to_string();
                                        }
                                        if !dev.name.trim().is_empty() {
                                            prof.detected_name = dev.name.trim().to_string();
                                        }
                                        if let Ok((dps, online)) = tuya_cloud::query_cloud_full(
                                            &cfg.cloud_region,
                                            &cfg.cloud_access_id,
                                            &cfg.cloud_access_secret,
                                            &dev.device_id,
                                            &mut prof,
                                        ) {
                                            out.logs.push(format!("Synced DeviceProfile: {}", prof.summary()));
                                            entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                                            entry.profile_device_id = dev.device_id.clone();
                                            out.set_online = Some(online);
                                            out.new_dps = Some(dps);
                                        }
                                        entry.profile = prof;
                                        // Discover local LAN IP & Port automatically via Cloud MAC / BLE MAC ARP + TCP 6668!
                                        let target = tuya_lan::CloudLanTarget {
                                            device_id: dev.device_id.clone(),
                                            local_key: dev.local_key.clone(),
                                            cloud_ip: dev.ip.clone(),
                                            wifi_mac: dev.mac.clone(),
                                            ble_mac: target_mac.clone(),
                                            hint_ip: String::new(),
                                            preferred_port: default_lan_port(),
                                        };
                                        let lan_devs = tuya_lan::discover_lan_for_cloud_bulbs(3, &[target]);
                                        if let Some(ld) = lan_devs.iter().find(|d| !d.auth_mismatch && d.device_id == dev.device_id) {
                                            entry.ip = ld.ip.clone();
                                            entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                                            if !ld.wifi_mac.is_empty() {
                                                entry.wifi_mac = ld.wifi_mac.clone();
                                            }
                                            if ld.version != "auto" {
                                                entry.protocol_version = ld.version.clone();
                                            }
                                            entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                                            out.logs.push(format!(
                                                "Auto-discovered on local LAN: {}:{} (Proto=v{} | Via={})! Saved into Bulb list & ready for offline LAN control!",
                                                ld.ip, entry.lan_port, ld.version, ld.discovery_source
                                            ));
                                        } else {
                                            out.logs.push("Bulb added to your Bulb list! Click [Scan LAN] in a few seconds to fill its local IP, or use Via=Tuya Dev immediately.".to_string());
                                        }
                                        out.upsert_bulbs.push(entry);
                                        out.select_bulb_device_id = Some(dev.device_id.clone());
                                    }
                                    Err(e) => out.logs.push(format!("[4/4] Cloud binding wait: {e}")),
                                }
                            }
                            out
                        });
                    }
                    ID_ADV_BTN_PROV_AP => {
                        let cfg = read_form_config();
                        spawn_worker("Provision Wi-Fi over AP Hotspot (v3.5 TLS-PSK TCP 6668 + UDP 6669)", move || {
                            let mut out = WorkOutcome::log_only(Vec::new());
                            if cfg.wifi_ssid.trim().is_empty() {
                                out.logs.push("ERROR: Enter your 2.4 GHz Wi-Fi SSID first.".to_string());
                                return out;
                            }
                            let has_cloud = cfg.has_cloud_credentials();
                            let mut full_token = cfg.wifi_token.trim().to_string();
                            let mut raw_token_opt: Option<String> = None;
                            let token_is_fresh = cfg.has_fresh_ap_token();

                            // Snapshot existing (device_id, local_key) pairs if PC has Internet (e.g. Ethernet + Wi-Fi)
                            let known_before: Vec<(String, String)> = if has_cloud {
                                tuya_cloud::fetch_cloud_devices(
                                    &cfg.cloud_region,
                                    &cfg.cloud_access_id,
                                    &cfg.cloud_access_secret,
                                    &cfg.cloud_uid,
                                )
                                .unwrap_or_default()
                                .into_iter()
                                .map(|d| (d.device_id.clone(), d.local_key.clone()))
                                .collect()
                            } else {
                                Vec::new()
                            };

                            if full_token.is_empty() || !token_is_fresh {
                                if has_cloud {
                                    out.logs.push("[1/3] Minting fresh official AP Pairing Token (developer.tuya.com)...".to_string());
                                    match tuya_cloud::create_pairing_token_auto(
                                        &cfg.cloud_region,
                                        &cfg.cloud_access_id,
                                        &cfg.cloud_access_secret,
                                        &cfg.cloud_uid,
                                        "AP",
                                    ) {
                                        Ok(pt) => {
                                            out.logs.push(format!(
                                                "  Fresh AP Pairing Token ready (Asset={}, valid {}s).",
                                                pt.asset_id, pt.expire_secs
                                            ));
                                            full_token = pt.full_token.clone();
                                            raw_token_opt = Some(pt.raw_token.clone());
                                            out.set_token = Some(pt.full_token.clone());
                                            out.set_token_ts = Some(0); // consumed once sent
                                        }
                                        Err(e) => {
                                            if !full_token.is_empty() {
                                                out.logs.push(format!(
                                                    "  Note: PC is offline while on hotspot ({e}); using manually entered AP Token (ensure it was generated <4 min ago!)."
                                                ));
                                                if full_token.is_ascii() && full_token.len() >= 10 {
                                                    let end = full_token.len().saturating_sub(4).max(2);
                                                    if end > 2 {
                                                        raw_token_opt = Some(full_token[2..end].to_string());
                                                    }
                                                }
                                                out.set_token_ts = Some(0);
                                            } else {
                                                out.logs.push(format!(
                                                    "ERROR: Could not auto-generate AP Token while offline ({e}). Click [Gen AP Token] while connected to Internet first, then connect Wi-Fi to 'SmartLife-XXXX' and click [Send Wi-Fi (AP)]."
                                                ));
                                                return out;
                                            }
                                        }
                                    }
                                } else if full_token.is_empty() {
                                    out.logs.push("ERROR: Generate an AP Pairing Token first (or configure Tuya Developer keys), then connect Wi-Fi to 'SmartLife-XXXX' and click [Send Wi-Fi (AP)].".to_string());
                                    return out;
                                }
                            } else {
                                out.logs.push("[1/3] Using fresh AP Pairing Token generated within the last 4 min.".to_string());
                                if full_token.is_ascii() && full_token.len() >= 10 {
                                    let end = full_token.len().saturating_sub(4).max(2);
                                    if end > 2 {
                                        raw_token_opt = Some(full_token[2..end].to_string());
                                    }
                                }
                                out.set_token_ts = Some(0);
                            }

                            out.logs.push(format!(
                                "[2/3] Sending 2.4 GHz Wi-Fi '{}' + Token to bulb AP hotspot (v3.5 TCP 6668 TLS-PSK -> UDP 6669 fallback)...",
                                cfg.wifi_ssid
                            ));
                            let (sent_ok, ap_logs) =
                                ble::provision_wifi_ap_hotspot_detailed(&cfg.wifi_ssid, &cfg.wifi_password, &full_token);
                            out.logs.extend(ap_logs);
                            if !sent_ok {
                                return out;
                            }

                            // Step 3: If PC has Internet (e.g. Ethernet + Wi-Fi or after switching back), wait for Cloud bind & auto-fill Local Key + LAN IP!
                            if has_cloud {
                                if let Some(raw_tok) = raw_token_opt {
                                    out.logs.push("[3/3] Checking Tuya Developer Cloud for bound bulb & Local Key (up to 35s; if your PC is Wi-Fi only, reconnect to your home Wi-Fi now)...".to_string());
                                    match tuya_cloud::wait_for_paired_bulb(
                                        &cfg.cloud_region,
                                        &cfg.cloud_access_id,
                                        &cfg.cloud_access_secret,
                                        &cfg.cloud_uid,
                                        &raw_tok,
                                        &known_before,
                                        35,
                                    ) {
                                        Ok(dev) => {
                                            out.logs.push(format!(
                                                "SUCCESS! Bulb '{}' bound via AP mode! Device ID={} | Local Key={} chars | Online={}",
                                                dev.name,
                                                dev.device_id,
                                                dev.local_key.len(),
                                                dev.online
                                            ));
                                            let mut entry = BulbEntry {
                                                name: if dev.name.trim().is_empty() {
                                                    "Smart Bulb".to_string()
                                                } else {
                                                    dev.name.trim().to_string()
                                                },
                                                device_id: dev.device_id.clone(),
                                                local_key: if dev.local_key.len() == 16 {
                                                    tuya_lan::close_pooled_lan_for(&dev.device_id);
                                                    dev.local_key.clone()
                                                } else {
                                                    String::new()
                                                },
                                                uuid: dev.uuid.clone(),
                                                cloud_sources: vec!["dev".to_string()],
                                                ..BulbEntry::default()
                                            };
                                            let mut prof = DeviceProfile::default();
                                            if !dev.product_id.trim().is_empty() {
                                                prof.product_key = dev.product_id.trim().to_string();
                                            }
                                            if !dev.product_name.trim().is_empty() {
                                                prof.product_name = dev.product_name.trim().to_string();
                                            }
                                            if !dev.model.trim().is_empty() {
                                                prof.model = dev.model.trim().to_string();
                                            }
                                            if !dev.name.trim().is_empty() {
                                                prof.detected_name = dev.name.trim().to_string();
                                            }
                                            if let Ok((dps, online)) = tuya_cloud::query_cloud_full(
                                                &cfg.cloud_region,
                                                &cfg.cloud_access_id,
                                                &cfg.cloud_access_secret,
                                                &dev.device_id,
                                                &mut prof,
                                            ) {
                                                out.logs.push(format!("Synced DeviceProfile: {}", prof.summary()));
                                                entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                                                entry.profile_device_id = dev.device_id.clone();
                                                out.set_online = Some(online);
                                                out.new_dps = Some(dps);
                                            }
                                            entry.profile = prof;
                                            let target = tuya_lan::CloudLanTarget {
                                                device_id: dev.device_id.clone(),
                                                local_key: dev.local_key.clone(),
                                                cloud_ip: dev.ip.clone(),
                                                wifi_mac: dev.mac.clone(),
                                                ble_mac: String::new(),
                                                hint_ip: String::new(),
                                                preferred_port: default_lan_port(),
                                            };
                                            let lan_devs = tuya_lan::discover_lan_for_cloud_bulbs(3, &[target]);
                                            if let Some(ld) = lan_devs.iter().find(|d| !d.auth_mismatch && d.device_id == dev.device_id) {
                                                entry.ip = ld.ip.clone();
                                                entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                                                if !ld.wifi_mac.is_empty() {
                                                    entry.wifi_mac = ld.wifi_mac.clone();
                                                }
                                                if ld.version != "auto" {
                                                    entry.protocol_version = ld.version.clone();
                                                }
                                                entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                                                out.logs.push(format!(
                                                    "Auto-discovered on local LAN: {}:{} (Proto=v{} | Via={})! Added to Bulb list & ready for offline LAN control!",
                                                    ld.ip, entry.lan_port, ld.version, ld.discovery_source
                                                ));
                                            }
                                            out.upsert_bulbs.push(entry);
                                            out.select_bulb_device_id = Some(dev.device_id.clone());
                                        }
                                        Err(e) => {
                                            out.logs.push(format!(
                                                "[3/3] Cloud wait note: {e}. Reconnect PC Wi-Fi to '{}' and click [Fetch Devices & Keys] in ~15s.",
                                                cfg.wifi_ssid
                                            ));
                                        }
                                    }
                                }
                            } else {
                                out.logs.push(format!(
                                    "Reconnect PC Wi-Fi to '{}' and click [Fetch Devices & Keys] in ~15s to retrieve Device ID & Local Key.",
                                    cfg.wifi_ssid
                                ));
                            }
                            out
                        });
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            autosave_adv_fields(false);
            restore_parent_focus(G_CLOUD_HWND.load(Ordering::Acquire) as HWND);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_ADV_HWND.store(0, Ordering::Release);
            G_ADV_MAC.store(0, Ordering::Release);
            G_ADV_UUID.store(0, Ordering::Release);
            G_ADV_SSID.store(0, Ordering::Release);
            G_ADV_PWD.store(0, Ordering::Release);
            G_ADV_TOK.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_adv_window(owner: HWND) {
    let existing = G_ADV_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbAdvWinClass");
    if !G_ADV_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(adv_wnd_proc),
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
            G_ADV_REG.store(true, Ordering::Release);
        }
    }
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: sc(560, p), bottom: sc(414, p) };
    let _ = AdjustWindowRectEx(&mut rc, style, 0, 0);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 2;

    let title = to_wide("Pair Bulb (Tuya Developer — No Phone) — BLE & AP");
    let real_owner = resolve_main_owner(owner);
    let hw = CreateWindowExW(0, cls_name.as_ptr(), title.as_ptr(), style, x.max(wa.left), y.max(wa.top), w, h, real_owner, ptr::null_mut(), hinst, ptr::null_mut());
    if !hw.is_null() {
        G_ADV_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
