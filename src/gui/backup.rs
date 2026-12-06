use super::*;

// =========================================================================
// PORTABLE JSON CONFIGURATION EXPORT & IMPORT (Windows File Dialogs + DPAPI)
// =========================================================================

unsafe fn pick_json_file_dialog(owner: HWND, save_mode: bool) -> Option<std::path::PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    if save_mode {
        let def = to_wide("smartbulb_backup.json");
        let n = def.len().min(file_buf.len());
        file_buf[..n].copy_from_slice(&def[..n]);
    }
    let filter: Vec<u16> = "JSON Config Files (*.json)\0*.json\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = to_wide(if save_mode {
        "Export SmartBulb-LAN Configuration"
    } else {
        "Import SmartBulb-LAN Configuration"
    });
    let def_ext = to_wide("json");

    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as DWORD;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as DWORD;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = if save_mode {
        OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
    };

    let ok = if save_mode {
        GetSaveFileNameW(&mut ofn)
    } else {
        GetOpenFileNameW(&mut ofn)
    };
    if ok != 0 {
        let s = from_wide_slice(&file_buf);
        if !s.trim().is_empty() {
            return Some(std::path::PathBuf::from(s));
        }
    }
    None
}

pub(super) unsafe fn handle_export_config(hwnd: HWND) {
    autosave_main_fields(false);
    let cfg = read_form_config();
    let msg = to_wide(
        "Include sensitive account & Wi-Fi secrets (Access Secret, Wi-Fi Password, QR tokens) in plaintext for full migration to another PC?\r\n\r\n\
         • Click NO (Recommended): Private migration backup WITHOUT cloud/Wi-Fi passwords/tokens (still preserves IP, Device ID, 16-char Local Key, BLE MAC, DeviceProfile & colors — keep private, NEVER paste in public GitHub issues!).\r\n\
         • Click YES: Full portable backup WITH all plaintext secrets (keep strictly private!).\r\n\
         • Click CANCEL: Cancel export.",
    );
    let cap = to_wide("Export Configuration — SmartBulb-LAN");
    let choice = MessageBoxW(
        hwnd,
        msg.as_ptr(),
        cap.as_ptr(),
        MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND,
    );
    if choice != IDYES && choice != IDNO {
        return;
    }
    let include_secrets = choice == IDYES;
    let Some(path) = pick_json_file_dialog(hwnd, true) else {
        return;
    };
    let log_msg = match export_config_to_path(&path, &cfg, include_secrets) {
        Ok(()) => {
            if include_secrets {
                format!("Exported FULL portable config (WITH plaintext secrets — keep private!) to: {}", path.display())
            } else {
                format!("Exported portable config (without passwords/tokens) to: {}", path.display())
            }
        }
        Err(e) => {
            let em = to_wide(&format!("Could not export configuration:\r\n{e}"));
            let ec = to_wide("Export Error — SmartBulb-LAN");
            MessageBoxW(hwnd, em.as_ptr(), ec.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
            format!("Export Config ERROR: {e}")
        }
    };
    let upd = UI.with(|cell| cell.borrow_mut().as_mut().map(|st| st.push_log(log_msg)));
    if let Some((hl, txt)) = upd {
        sync_log_control(hl, &txt);
    }
}

pub(super) unsafe fn handle_import_config(hwnd: HWND) {
    let is_busy = UI.with(|cell| cell.borrow().as_ref().is_some_and(|st| st.busy));
    if is_busy {
        return;
    }
    let Some(path) = pick_json_file_dialog(hwnd, false) else {
        return;
    };
    let still_busy = UI.with(|cell| cell.borrow().as_ref().is_some_and(|st| st.busy));
    if still_busy {
        return;
    }
    let imported = match import_config_from_path(&path) {
        Ok(c) => c,
        Err(e) => {
            let em = to_wide(&format!("Could not import configuration:\r\n{e}"));
            let ec = to_wide("Import Error — SmartBulb-LAN");
            MessageBoxW(hwnd, em.as_ptr(), ec.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
            let upd = UI.with(|cell| cell.borrow_mut().as_mut().map(|st| st.push_log(format!("Import Config ERROR: {e}"))));
            if let Some((hl, txt)) = upd {
                sync_log_control(hl, &txt);
            }
            return;
        }
    };

    tuya_lan::close_pooled_lan();
    tuya_cloud::clear_token_cache();
    G_QR_GEN.fetch_add(1, Ordering::AcqRel);
    let save_note = if G_AUDIT_MODE.load(Ordering::Relaxed) {
        "applied in audit memory only".to_string()
    } else {
        match save_config(&imported) {
            Ok(()) => "saved & secrets protected with Windows DPAPI".to_string(),
            Err(e) => format!("applied in memory (save warning: {e})"),
        }
    };

    let ui_sync = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        st.cfg = imported.clone();
        st.bulb = BulbState::initial();
        st.bulb_states.clear();
        st.selected_bulbs.clear();
        st.renaming_bulb_idx = None;
        st.home_scroll = 0;
        st.view = MainView::Home;
        st.tray_target = if st.cfg.control_all_bulbs && st.cfg.bulbs.len() >= 2 {
            TrayTargetMode::AllBulbs
        } else {
            TrayTargetMode::ActiveBulb
        };
        st.cust_colors = parse_custom_colors_colorref(&st.cfg.custom_colors);
        let msg = format!(
            "Imported configuration from {} ({}, {} bulb(s)). Via: {} | Sync: {} | {}",
            path.display(),
            save_note,
            st.cfg.bulbs.len(),
            st.cfg.transport.to_ascii_uppercase(),
            st.cfg.sync_transport.to_ascii_uppercase(),
            st.cfg.profile.summary(),
        );
        let (hl, txt) = st.push_log(msg);
        Some((
            st.h_ip,
            st.h_devid,
            st.h_localkey,
            st.h_proto,
            st.h_via,
            st.h_sync,
            st.cfg.profile.clone(),
            st.bright_ctrls.clone(),
            st.temp_ctrls.clone(),
            st.colour_ctrls.clone(),
            st.scene_ctrls.clone(),
            st.timer_ctrls.clone(),
            hl,
            txt,
        ))
    });

    if let Some((h_ip, h_id, h_lk, h_pr, h_via, h_sync, prof, br_c, tp_c, col_c, scn_c, tmr_c, hl, txt)) = ui_sync {
        set_edit_string(h_ip, &imported.ip);
        set_edit_string(h_id, &imported.device_id);
        set_edit_string(h_lk, &imported.local_key);
        let pr_sel = match imported.protocol_version.as_str() { "3.5" => 1, "3.4" => 2, "3.3" => 3, _ => 0 };
        SendMessageW(h_pr as HWND, CB_SETCURSEL, pr_sel, 0);
        let via_sel = match imported.transport.as_str() { "lan" => 1, "qr" => 2, "dev" => 3, "ble" => 4, _ => 0 };
        SendMessageW(h_via as HWND, CB_SETCURSEL, via_sel, 0);
        let sync_sel = match imported.sync_transport.as_str() { "lan" => 1, "qr" => 2, "dev" => 3, "ble" => 4, _ => 0 };
        SendMessageW(h_sync as HWND, CB_SETCURSEL, sync_sel, 0);

        if let Ok(mut det) = detected_regions_store().lock() {
            *det = None;
        }
        let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
        if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
            populate_cloud_region_combo(G_CL_REG.load(Ordering::Acquire) as HWND, &imported.cloud_region, None);
            set_edit_string(G_CL_ID.load(Ordering::Acquire), &imported.cloud_access_id);
            set_edit_string(G_CL_SEC.load(Ordering::Acquire), &imported.cloud_access_secret);
            set_edit_string(G_CL_UID.load(Ordering::Acquire), &imported.cloud_uid);
        }
        let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
        if !adv_hw.is_null() && IsWindow(adv_hw) != 0 {
            set_edit_string(G_ADV_MAC.load(Ordering::Acquire), &imported.ble_mac);
            set_edit_string(G_ADV_UUID.load(Ordering::Acquire), &imported.uuid);
            set_edit_string(G_ADV_SSID.load(Ordering::Acquire), &imported.wifi_ssid);
            set_edit_string(G_ADV_PWD.load(Ordering::Acquire), &imported.wifi_password);
            set_edit_string(G_ADV_TOK.load(Ordering::Acquire), &imported.wifi_token);
        }
        let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
        if !qr_hw.is_null() && IsWindow(qr_hw) != 0 {
            set_edit_string(G_QR_EDIT_CID.load(Ordering::Acquire), &imported.qr_client_id);
            set_edit_string(G_QR_EDIT_SCH.load(Ordering::Acquire), &imported.qr_schema);
            set_edit_string(G_QR_EDIT_UC.load(Ordering::Acquire), &imported.qr_user_code);
            set_edit_string(G_QR_EDIT_DEVID.load(Ordering::Acquire), &imported.device_id);
            let sch_sel = if imported.qr_app_scheme.eq_ignore_ascii_case("tuyaSmart") { 1 } else { 0 };
            SendMessageW(G_QR_CMB_APP.load(Ordering::Acquire) as HWND, CB_SETCURSEL, sch_sel, 0);
        }

        apply_profile_control_enables(&prof, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
        crate::energy::set_energy_monitoring_enabled(imported.energy_monitoring);
        set_theme_from_str(&imported.theme);
        refresh_all_windows_theme();
        clear_energy_info_cache();
        let eng_hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
        if !eng_hw.is_null() && IsWindow(eng_hw) != 0 {
            sync_energy_window_targets();
            eng_sync_monitor_controls(eng_hw);
        }
        sync_cloud_tools_bulbs();
        let r_hw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
        if !r_hw.is_null() && IsWindow(r_hw) != 0 {
            SendMessageW(r_hw, WM_CLOSE, 0, 0);
        }
        sync_log_control(hl, &txt);
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        sync_live_sync_snapshot(hwnd);
    }
}
