use super::*;

pub(super) unsafe fn apply_work_outcome_to_ui(hwnd: HWND, out: WorkOutcome, finish_busy: bool) {
    let updates = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if finish_busy {
            st.busy = false;
            st.busy_text.clear();
            G_LIVE_SYNC_USER_BUSY.store(false, Ordering::Release);
            live_sync_mark_user_command_done();
        }
        let still_busy = st.busy;
        let mut should_autosave = false;
        let mut refresh_active_controls = false;

        if !out.upsert_bulbs.is_empty() {
            st.save_active_bulb_state();
            for entry in &out.upsert_bulbs {
                st.cfg.upsert_bulb(entry.clone(), false);
            }
            if let Some(ref sel_id) = out.select_bulb_device_id {
                if let Some(idx) = st
                    .cfg
                    .bulbs
                    .iter()
                    .position(|b| !sel_id.trim().is_empty() && b.device_id.trim().eq_ignore_ascii_case(sel_id.trim()))
                {
                    st.cfg.select_bulb(idx);
                }
            } else {
                let idx = st.cfg.active_bulb_index;
                st.cfg.select_bulb(idx);
            }
            st.load_active_bulb_state();
            should_autosave = true;
            refresh_active_controls = true;
        }
        if let Some((ref src, ref ids)) = out.sync_cloud_source_ids {
            st.cfg.sync_cloud_source_membership(src, ids);
            should_autosave = true;
        }
        if let Some(ref src) = out.mark_active_cloud_source {
            let idx = st.cfg.active_bulb_index;
            if st.cfg.mark_bulb_cloud_source(idx, src) {
                should_autosave = true;
            }
        }

        if !out.per_bulb_updates.is_empty() {
            for u in &out.per_bulb_updates {
                if let Some(b) = st.cfg.bulbs.get_mut(u.bulb_index) {
                    if let Some(ref src) = u.mark_cloud_source {
                        let before = b.cloud_sources.len();
                        b.mark_cloud_source(src);
                        if b.cloud_sources.len() != before {
                            should_autosave = true;
                        }
                    }
                    if let Some(ref ip) = u.set_ip {
                        let (clean_ip, parsed_port) = parse_ip_and_port(ip, u.set_lan_port.unwrap_or(b.lan_port));
                        if b.ip != clean_ip {
                            b.ip = clean_ip;
                            should_autosave = true;
                        }
                        if ip.contains(':') && b.lan_port != parsed_port {
                            b.lan_port = parsed_port;
                            should_autosave = true;
                        }
                    }
                    if let Some(port) = u.set_lan_port {
                        if port > 0 && b.lan_port != port {
                            b.lan_port = port;
                            should_autosave = true;
                        }
                    }
                    if let Some(ref wmac) = u.set_wifi_mac {
                        let norm = normalize_mac(wmac);
                        if !norm.is_empty() && b.wifi_mac != norm {
                            b.wifi_mac = norm;
                            should_autosave = true;
                        }
                    }
                    if let Some(ref pr) = u.set_proto {
                        if b.protocol_version != *pr {
                            b.protocol_version = pr.clone();
                            should_autosave = true;
                        }
                    }
                    if let Some(ref prof) = u.set_profile {
                        b.profile = prof.clone();
                        b.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                        if !b.device_id.trim().is_empty() {
                            b.profile_device_id = b.device_id.trim().to_string();
                        }
                        let det = prof.detected_name.trim();
                        if !det.is_empty() && !is_default_bulb_name(det) && is_default_bulb_name(&b.name) {
                            b.name = det.to_string();
                            refresh_active_controls = true;
                        }
                        should_autosave = true;
                    }
                    let key = bulb_state_key(b, u.bulb_index);
                    let ble_mac_norm = normalize_mac(&b.ble_mac);
                    let prof_clone = b.profile.clone();
                    let bs = st.bulb_states.entry(key.clone()).or_insert_with(BulbState::initial);
                    if let Some(ref dps) = u.new_dps {
                        bs.update_from_dps_with_profile(dps, &prof_clone);
                    }
                    if let Some(on) = u.set_online {
                        bs.online = Some(on);
                        if !on && u.new_dps.is_none() {
                            bs.power = false;
                        }
                    }
                    if let Some(rgb) = u.set_rgb {
                        bs.rgb = rgb;
                        bs.work_mode = "colour".to_string();
                        bs.power = true;
                    }
                    if let Some(ref wm) = u.set_work_mode {
                        bs.work_mode = wm.clone();
                    }
                    if let Some(bp) = u.set_bright_pct {
                        bs.brightness_pct = bp.clamp(1, 100);
                    }
                    if let Some(tp) = u.set_temp_pct {
                        bs.temp_pct = tp.clamp(0, 100);
                    }
                    if let Some(pwr) = u.set_power {
                        bs.power = pwr;
                    }
                    if let Some(reach) = u.set_ble_reachable {
                        if !ble_mac_norm.is_empty() {
                            if reach {
                                let prev_rssi = st.ble_reachable.get(&ble_mac_norm).and_then(|(_, r)| *r);
                                st.ble_reachable.insert(ble_mac_norm.clone(), (true, prev_rssi));
                                st.ble_radio_err = None;
                            } else {
                                st.ble_reachable.insert(ble_mac_norm.clone(), (false, None));
                                st.ble_power_confirmed.remove(&key);
                            }
                        }
                    }
                    if let Some(bp) = u.set_ble_power {
                        st.ble_power_confirmed.insert(key.clone(), bp);
                    }
                    if u.bulb_index == st.cfg.active_bulb_index {
                        let mirrored_state = bs.clone();
                        let active_ip = b.ip.clone();
                        let active_pr = b.protocol_version.clone();
                        let active_prof = b.profile.clone();
                        st.bulb = mirrored_state;
                        if u.set_ip.is_some() || u.set_lan_port.is_some() {
                            st.cfg.ip = if b.lan_port != 0 && b.lan_port != default_lan_port() && !active_ip.is_empty() {
                                format_ip_port(&active_ip, b.lan_port)
                            } else {
                                active_ip
                            };
                            refresh_active_controls = true;
                        }
                        if u.set_proto.is_some() {
                            st.cfg.protocol_version = active_pr;
                            refresh_active_controls = true;
                        }
                        if u.set_profile.is_some() {
                            st.cfg.mark_profile_synced(active_prof);
                        }
                    }
                }
            }
        }

        if let Some(ref nm) = out.set_device_name {
            if !nm.trim().is_empty() && st.cfg.device_name != nm.trim() {
                st.cfg.rename_active_bulb(nm);
                should_autosave = true;
                refresh_active_controls = true;
            }
        }
        if let Some(ref det_nm) = out.detected_device_name {
            if st.cfg.maybe_apply_detected_name(det_nm) {
                should_autosave = true;
                refresh_active_controls = true;
            }
        }
        if let Some((ref pk, ref hint)) = out.set_local_identity {
            let before = (st.cfg.profile.product_key.clone(), st.cfg.profile.model.clone());
            st.cfg.profile.apply_local_identity(pk, hint);
            if (st.cfg.profile.product_key.clone(), st.cfg.profile.model.clone()) != before {
                should_autosave = true;
            }
        }
        if let Some(ref v) = out.set_devid {
            if out.set_profile.is_none() {
                let _ = st.cfg.apply_device_id_change(v.clone());
            } else {
                st.cfg.device_id = v.clone();
            }
            should_autosave = true;
        }
        if let Some(ref prof) = out.set_profile {
            st.cfg.mark_profile_synced(prof.clone());
            if !prof.detected_name.trim().is_empty()
                && st.cfg.maybe_apply_detected_name(&prof.detected_name)
            {
                refresh_active_controls = true;
            }
            should_autosave = true;
        }
        if let Some(ref dps) = out.new_dps {
            st.bulb.update_from_dps_with_profile(dps, &st.cfg.profile);
        }
        if let Some(on) = out.set_online {
            st.bulb.online = Some(on);
            if !on && out.new_dps.is_none() {
                st.bulb.power = false;
            }
        }
        if let Some(reach) = out.set_ble_reachable {
            let mac_norm = normalize_mac(&st.cfg.ble_mac);
            let act_key = st.active_state_key();
            if !mac_norm.is_empty() {
                if reach {
                    let prev_rssi = st.ble_reachable.get(&mac_norm).and_then(|(_, r)| *r);
                    st.ble_reachable.insert(mac_norm, (true, prev_rssi));
                    st.ble_radio_err = None;
                } else {
                    st.ble_reachable.insert(mac_norm, (false, None));
                    st.ble_power_confirmed.remove(&act_key);
                }
            }
        }
        if let Some(bp) = out.set_ble_power {
            let act_key = st.active_state_key();
            st.ble_power_confirmed.insert(act_key, bp);
        }
        if let Some(rgb) = out.set_rgb {
            st.bulb.rgb = rgb;
            st.bulb.work_mode = "colour".to_string();
            st.bulb.power = true;
        }
        if let Some(ref wm) = out.set_work_mode {
            st.bulb.work_mode = wm.clone();
        }
        if let Some(bp) = out.set_bright_pct {
            st.bulb.brightness_pct = bp.clamp(1, 100);
        }
        if let Some(tp) = out.set_temp_pct {
            st.bulb.temp_pct = tp.clamp(0, 100);
        }
        if let Some(pwr) = out.set_power {
            st.bulb.power = pwr;
        }
        if let Some(ref sess) = out.save_qr_session {
            sess.save_into_config(&mut st.cfg);
            clear_qr_session_expired();
            should_autosave = true;
        }
        if let Some(ref v) = out.set_mac {
            if st.cfg.ble_mac != *v {
                st.cfg.ble_mac = v.clone();
                should_autosave = true;
            }
        }
        if let Some(ref v) = out.set_ip {
            if st.cfg.ip != *v {
                st.cfg.ip = v.clone();
                should_autosave = true;
            }
        }
        if let Some(port) = out.set_lan_port {
            if port > 0 {
                if let Some(b) = st.cfg.bulbs.get_mut(st.cfg.active_bulb_index) {
                    if b.lan_port != port {
                        b.lan_port = port;
                        should_autosave = true;
                    }
                }
                if port != default_lan_port() && !st.cfg.ip.trim().is_empty() && !st.cfg.ip.contains(':') {
                    st.cfg.ip = format_ip_port(&st.cfg.ip, port);
                    refresh_active_controls = true;
                    should_autosave = true;
                }
            }
        }
        if let Some(ref wmac) = out.set_wifi_mac {
            let norm = normalize_mac(wmac);
            if !norm.is_empty() {
                if let Some(b) = st.cfg.bulbs.get_mut(st.cfg.active_bulb_index) {
                    if b.wifi_mac != norm {
                        b.wifi_mac = norm;
                        should_autosave = true;
                    }
                }
            }
        }
        if let Some(ref v) = out.set_localkey {
            if st.cfg.local_key != *v {
                st.cfg.local_key = v.clone();
                should_autosave = true;
            }
        }
        if let Some(ref v) = out.set_uuid {
            if st.cfg.uuid != *v {
                st.cfg.uuid = v.clone();
                should_autosave = true;
            }
        }
        if let Some(ref v) = out.set_proto {
            if st.cfg.protocol_version != *v {
                st.cfg.protocol_version = v.clone();
                should_autosave = true;
            }
        }
        if let Some(ref v) = out.set_token {
            st.cfg.wifi_token = v.clone();
            should_autosave = true;
        }
        if let Some(ts) = out.set_token_ts {
            st.cfg.wifi_token_ts = ts;
            should_autosave = true;
        }
        if let Some(ref reg) = out.set_cloud_region {
            let norm = tuya_cloud::normalize_region_or_host(reg);
            if st.cfg.cloud_region != norm {
                st.cfg.cloud_region = norm;
                should_autosave = true;
            }
        }
        st.save_active_bulb_state();
        if should_autosave {
            st.cfg.sync_active_to_bulbs();
            maybe_save_config(&st.cfg);
        }
        if let Some(ref scan_res) = out.ble_scan_result {
            let ble_bulbs: Vec<(String, String)> = st
                .cfg
                .bulbs
                .iter()
                .enumerate()
                .filter(|(_, b)| b.supports_ble())
                .map(|(i, b)| (normalize_mac(&b.ble_mac), bulb_state_key(b, i)))
                .filter(|(m, _)| !m.is_empty())
                .collect();
            match scan_res {
                Ok(seen) => {
                    st.ble_radio_err = None;
                    for (mac, key) in ble_bulbs {
                        if let Some(&rssi) = seen.get(&mac) {
                            st.ble_reachable.insert(mac, (true, Some(rssi)));
                        } else {
                            st.ble_reachable.insert(mac, (false, None));
                            st.ble_power_confirmed.remove(&key);
                        }
                    }
                }
                Err(err) => {
                    st.ble_radio_err = Some(err.clone());
                    for (mac, key) in ble_bulbs {
                        st.ble_reachable.insert(mac, (false, None));
                        st.ble_power_confirmed.remove(&key);
                    }
                }
            }
        }
        let mut last_log = None;
        for line in out.logs {
            last_log = Some(st.push_log(line));
        }
        let any_state_upd = !out.per_bulb_updates.is_empty()
            || out.new_dps.is_some()
            || out.set_bright_pct.is_some()
            || out.set_temp_pct.is_some();
        if any_state_upd {
            for (idx, b) in st.cfg.bulbs.iter().enumerate() {
                if !b.device_id.trim().is_empty() {
                    let bs = st.bulb_state_at(idx);
                    crate::cloud_push::omnipulse_record_local_cmd(
                        &b.device_id,
                        bs.power,
                        &bs.work_mode,
                        bs.brightness_pct,
                        bs.temp_pct,
                        bs.rgb,
                        bs.scene_index,
                        bs.countdown_sec,
                    );
                }
            }
        }
        st.prune_selection_and_scroll();
        Some((
            still_busy,
            refresh_active_controls,
            any_state_upd,
            st.action_btns.clone(),
            st.effective_detail_profile(),
            st.bright_ctrls.clone(),
            st.temp_ctrls.clone(),
            st.colour_ctrls.clone(),
            st.scene_ctrls.clone(),
            st.timer_ctrls.clone(),
            st.cfg.clone(),
            st.bulb.clone(),
            last_log,
            st.h_ip,
            st.h_devid,
            st.h_localkey,
            st.h_proto,
            st.h_bright,
            st.h_temp,
            st.h_slider_bright,
            st.h_slider_temp,
            st.h_scene,
            st.h_timer,
        ))
    });
    if let Some((
        still_busy,
        refresh_active_controls,
        any_state_upd,
        btns,
        eff_prof,
        bright_c,
        temp_c,
        col_c,
        scn_c,
        tmr_c,
        cfg_snap,
        bulb_snap,
        last_log,
        h_ip,
        h_id,
        h_lk,
        h_pr,
        h_br,
        h_tp,
        h_sbr,
        h_stp,
        h_scn,
        h_tmr,
    )) = updates
    {
        if refresh_active_controls {
            apply_bulb_fields_to_main_controls(
                &cfg_snap, &bulb_snap, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr,
            );
        } else {
            if let Some(ref v) = out.set_ip { set_edit_string(h_ip, v); }
            if let Some(ref v) = out.set_devid { set_edit_string(h_id, v); }
            if let Some(ref v) = out.set_localkey { set_edit_string(h_lk, v); }
            if let Some(ref v) = out.set_proto {
                let idx = match v.as_str() { "3.5" => 1, "3.4" => 2, "3.3" => 3, _ => 0 };
                SendMessageW(h_pr as HWND, CB_SETCURSEL, idx, 0);
            }
        }
        if let Some(ref det_list) = out.detected_regions {
            if let Ok(mut slot) = detected_regions_store().lock() {
                *slot = Some(det_list.clone());
            }
            let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
            if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
                populate_cloud_region_combo(
                    G_CL_REG.load(Ordering::Acquire) as HWND,
                    &cfg_snap.cloud_region,
                    Some(det_list),
                );
            }
        } else if out.set_cloud_region.is_some() {
            let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
            if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
                let cached = detected_regions_store().lock().ok().and_then(|g| g.clone());
                populate_cloud_region_combo(
                    G_CL_REG.load(Ordering::Acquire) as HWND,
                    &cfg_snap.cloud_region,
                    cached.as_deref(),
                );
            }
        }
        let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
        if !adv_hw.is_null() && IsWindow(adv_hw) != 0 {
            if let Some(ref v) = out.set_mac { set_edit_string(G_ADV_MAC.load(Ordering::Acquire), v); }
            if let Some(ref v) = out.set_uuid { set_edit_string(G_ADV_UUID.load(Ordering::Acquire), v); }
            if let Some(ref v) = out.set_token { set_edit_string(G_ADV_TOK.load(Ordering::Acquire), v); }
        }
        if any_state_upd {
            set_edit_string(h_br, &bulb_snap.brightness_pct.to_string());
            set_slider_pos(h_sbr, bulb_snap.brightness_pct);
            set_edit_string(h_tp, &bulb_snap.temp_pct.to_string());
            set_slider_pos(h_stp, bulb_snap.temp_pct);
            if let Some(idx) = bulb_snap.scene_index {
                SendMessageW(h_scn as HWND, CB_SETCURSEL, idx, 0);
            }
            let mins = bulb_snap.countdown_sec.div_ceil(60);
            set_edit_string(h_tmr, &mins.to_string());
        }
        if let Some((hl, txt)) = last_log {
            sync_log_control(hl, &txt);
        }
        if !still_busy {
            set_buttons_enabled(&btns, true);
            apply_profile_control_enables(&eff_prof, &bright_c, &temp_c, &col_c, &scn_c, &tmr_c);
        }
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        sync_live_sync_snapshot(hwnd);
        record_all_gui_bulbs_energy_sample();
        let eng_hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
        if !eng_hw.is_null() && IsWindow(eng_hw) != 0 {
            sync_energy_window_targets();
        }
        let ct_hw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
        if !ct_hw.is_null() && IsWindow(ct_hw) != 0 {
            sync_cloud_tools_bulbs();
        }
    }
}
