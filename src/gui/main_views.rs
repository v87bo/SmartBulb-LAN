use super::*;

pub(super) unsafe fn sync_open_subwindows_for_bulb(cfg: &AppConfig) {
    let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
    if !adv_hw.is_null() && IsWindow(adv_hw) != 0 {
        set_edit_string(G_ADV_MAC.load(Ordering::Acquire), &cfg.ble_mac);
        set_edit_string(G_ADV_UUID.load(Ordering::Acquire), &cfg.uuid);
    }
    let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
    if !qr_hw.is_null() && IsWindow(qr_hw) != 0 {
        set_edit_string(G_QR_EDIT_DEVID.load(Ordering::Acquire), &cfg.device_id);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn apply_bulb_fields_to_main_controls(
    cfg: &AppConfig,
    bulb: &BulbState,
    h_ip: usize,
    h_id: usize,
    h_lk: usize,
    h_pr: usize,
    h_br: usize,
    h_tp: usize,
    h_sbr: usize,
    h_stp: usize,
    h_scn: usize,
    h_tmr: usize,
) {
    set_edit_string(h_ip, &cfg.ip);
    set_edit_string(h_id, &cfg.device_id);
    set_edit_string(h_lk, &cfg.local_key);
    let pr_sel = match cfg.protocol_version.as_str() { "3.5" => 1, "3.4" => 2, "3.3" => 3, _ => 0 };
    SendMessageW(h_pr as HWND, CB_SETCURSEL, pr_sel, 0);
    set_edit_string(h_br, &bulb.brightness_pct.to_string());
    set_slider_pos(h_sbr, bulb.brightness_pct);
    set_edit_string(h_tp, &bulb.temp_pct.to_string());
    set_slider_pos(h_stp, bulb.temp_pct);
    if let Some(idx) = bulb.scene_index {
        SendMessageW(h_scn as HWND, CB_SETCURSEL, idx, 0);
    }
    set_edit_string(h_tmr, &bulb.countdown_sec.div_ceil(60).to_string());
    sync_open_subwindows_for_bulb(cfg);
}

pub(super) unsafe fn start_home_rename(hwnd: HWND, idx: usize) {
    let info = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.busy || st.view != MainView::Home || idx >= st.cfg.bulbs.len() {
            return None;
        }
        st.renaming_bulb_idx = Some(idx);
        let name = st.cfg.bulbs[idx].name.clone();
        Some((st.h_home_rename_edit, name))
    });
    if let Some((h_edit, name)) = info {
        set_edit_string(h_edit, &name);
        apply_view_visibility(hwnd);
        if h_edit != 0 {
            SetFocus(h_edit as HWND);
            SendMessageW(h_edit as HWND, EM_SETSEL, 0, -1);
        }
    }
}

pub(super) unsafe fn commit_home_rename(hwnd: HWND, log_if_changed: bool) {
    let info = UI.with(|cell| {
        let g = cell.borrow();
        let st = g.as_ref()?;
        let idx = st.renaming_bulb_idx?;
        Some((idx, st.h_home_rename_edit))
    });
    let Some((idx, h_edit)) = info else {
        return;
    };
    let typed = read_edit_string(h_edit as HWND);
    let log_upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        st.renaming_bulb_idx = None;
        st.last_rename_commit = Some((idx, Instant::now()));
        if typed.is_empty() || idx >= st.cfg.bulbs.len() {
            return None;
        }
        let old_name = st.cfg.bulbs[idx].name.clone();
        if old_name == typed {
            return None;
        }
        st.cfg.bulbs[idx].name = typed.clone();
        if idx == st.cfg.active_bulb_index {
            st.cfg.device_name = typed.clone();
        }
        maybe_save_config(&st.cfg);
        if log_if_changed {
            Some(st.push_log(format!("Renamed bulb '{old_name}' -> '{typed}' (auto-saved).")))
        } else {
            None
        }
    });
    if let Some((hl, txt)) = log_upd {
        sync_log_control(hl, &txt);
    }
    apply_view_visibility(hwnd);
    tray_sync_from_state(hwnd);
    sync_energy_window_targets();
    sync_cloud_tools_bulbs();
}

pub(super) unsafe fn cancel_home_rename(hwnd: HWND) {
    let changed = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.renaming_bulb_idx.take().is_some() { Some(()) } else { None }
    });
    if changed.is_some() {
        apply_view_visibility(hwnd);
    }
}

pub(super) unsafe fn sync_main_window_height(hwnd: HWND) {
    let info = UI.with(|cell| {
        let g = cell.borrow();
        let st = g.as_ref()?;
        Some((st.scale_pct, st.cfg.show_log, st.cfg.live_sync, st.h_log, st.h_btn_toggle_log, st.h_btn_live_sync))
    });
    let Some((p, show_log, live_sync, h_log, h_btn_toggle, h_btn_live)) = info else {
        return;
    };
    if h_log != 0 {
        ShowWindow(h_log as HWND, if show_log { SW_SHOW } else { SW_HIDE });
    }
    if h_btn_toggle != 0 {
        let lbl = if show_log { t(TextKey::BtnHideLog) } else { t(TextKey::BtnShowLog) };
        let wlbl = to_wide(lbl);
        SetWindowTextW(h_btn_toggle as HWND, wlbl.as_ptr());
        InvalidateRect(h_btn_toggle as HWND, ptr::null(), 0);
    }
    if h_btn_live != 0 {
        let lbl = if live_sync { t(TextKey::BtnLiveSyncOn) } else { t(TextKey::BtnLiveSyncOff) };
        let wlbl = to_wide(lbl);
        SetWindowTextW(h_btn_live as HWND, wlbl.as_ptr());
        InvalidateRect(h_btn_live as HWND, ptr::null(), 0);
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as DWORD;
    let target_h_base = if show_log { BASE_H } else { BASE_H_COMPACT };
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: sc(BASE_W, p),
        bottom: sc(target_h_base, p),
    };
    adjust_window_rect_for_dpi(&mut rc, style, 0, get_dpi_for_window(hwnd));
    let target_w = rc.right - rc.left;
    let target_h = rc.bottom - rc.top;

    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr) != 0 {
        let cur_w = wr.right - wr.left;
        let cur_h = wr.bottom - wr.top;
        if cur_w != target_w || cur_h != target_h {
            // Multi-monitor safe: resolve the exact monitor hosting the main window and clamp all 4 edges
            let wa = monitor_work_area_for_window(hwnd);
            let (nx, ny) = clamp_rect_to_work_area(wr.left, wr.top, target_w, target_h, wa);
            MoveWindow(hwnd, nx, ny, target_w, target_h, 1);
        }
    }
}

/// Synchronizes visibility, shared combo placement (`Via:`/`Sync:`), and enabled state
/// across Tela 1 (`MainView::Home`) and Tela 2 (`MainView::BulbControl` / `MainView::GroupControl`).
pub(super) unsafe fn apply_view_visibility(hwnd: HWND) {
    let snap = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        st.prune_selection_and_scroll();
        Some((
            st.scale_pct,
            st.view.clone(),
            st.busy,
            st.cfg.bulbs.len(),
            st.home_visible_indices(),
            st.home_scroll,
            st.selected_bulbs.len(),
            st.renaming_bulb_idx,
            st.h_home_rename_edit,
            st.h_via,
            st.h_sync,
            st.home_ctrls.clone(),
            st.home_scroll_up,
            st.home_scroll_dn,
            st.home_btn_sel_all,
            st.home_btn_rem_sel,
            st.home_btn_group_open,
            st.home_row_sel,
            st.home_row_ren,
            st.home_row_pwr,
            st.home_row_open,
            st.detail_common_ctrls.clone(),
            st.detail_single_only_ctrls.clone(),
            st.detail_group_only_ctrls.clone(),
            st.effective_detail_profile(),
            st.bright_ctrls.clone(),
            st.temp_ctrls.clone(),
            st.colour_ctrls.clone(),
            st.scene_ctrls.clone(),
            st.timer_ctrls.clone(),
            st.show_raw_dp,
            st.h_raw_id,
            st.h_raw_val,
            st.h_btn_raw,
            st.h_btn_toggle_raw_dp,
        ))
    });
    let Some((
        p,
        view,
        busy,
        bulb_count,
        visible_indices,
        scroll,
        sel_count,
        ren_idx,
        h_ren_edit,
        h_via,
        h_sync,
        home_ctrls,
        h_up,
        h_dn,
        h_sel_all,
        h_rem_sel,
        h_grp_open,
        row_sel,
        row_ren,
        row_pwr,
        row_open,
        detail_common,
        detail_single,
        detail_group,
        eff_prof,
        br_c,
        tp_c,
        col_c,
        scn_c,
        tmr_c,
        show_raw_dp,
        h_raw_id,
        h_raw_val,
        h_btn_raw,
        h_btn_toggle_raw_dp,
    )) = snap
    else {
        return;
    };

    let s = |v: i32| sc(v, p);
    let is_home = view == MainView::Home;
    let is_single = view == MainView::BulbControl;
    let is_group = matches!(view, MainView::GroupControl(_));
    let is_detail = !is_home;
    let visible_count = visible_indices.len();
    let has_scroll = is_home && visible_count > HOME_VISIBLE_ROWS;

    let set_vis = |h: usize, show: bool| {
        if h != 0 {
            ShowWindow(h as HWND, if show { SW_SHOW } else { SW_HIDE });
        }
    };

    for &h in &home_ctrls {
        set_vis(h, is_home);
    }
    set_vis(h_up, has_scroll);
    set_vis(h_dn, has_scroll);
    if has_scroll {
        EnableWindow(h_up as HWND, if scroll > 0 { 1 } else { 0 });
        EnableWindow(h_dn as HWND, if scroll + HOME_VISIBLE_ROWS < visible_count { 1 } else { 0 });
    }

    let mut ren_edit_shown = false;
    for slot in 0..HOME_VISIBLE_ROWS {
        let bulb_idx_opt = if is_home {
            visible_indices.get(scroll + slot).copied()
        } else {
            None
        };
        let visible = bulb_idx_opt.is_some();
        set_vis(row_sel[slot], visible);
        set_vis(row_ren[slot], visible);
        set_vis(row_pwr[slot], visible);
        set_vis(row_open[slot], visible);
        if let Some(idx) = bulb_idx_opt {
            EnableWindow(row_sel[slot] as HWND, if busy { 0 } else { 1 });
            EnableWindow(row_ren[slot] as HWND, if busy { 0 } else { 1 });
            EnableWindow(row_pwr[slot] as HWND, if busy { 0 } else { 1 });
            EnableWindow(row_open[slot] as HWND, if busy { 0 } else { 1 });
            InvalidateRect(row_sel[slot] as HWND, ptr::null(), 0);
            InvalidateRect(row_ren[slot] as HWND, ptr::null(), 0);
            InvalidateRect(row_pwr[slot] as HWND, ptr::null(), 0);
            InvalidateRect(row_open[slot] as HWND, ptr::null(), 0);
            if ren_idx == Some(idx) && h_ren_edit != 0 {
                let row_top = HOME_ROW_TOP_BASE + (slot as i32) * HOME_ROW_STRIDE_BASE;
                MoveWindow(h_ren_edit as HWND, s(114), s(row_top + 6), s(308), s(24), 1);
                set_vis(h_ren_edit, true);
                ren_edit_shown = true;
            }
        }
    }
    if !ren_edit_shown {
        set_vis(h_ren_edit, false);
    }

    if is_home {
        if h_sel_all != 0 {
            EnableWindow(h_sel_all as HWND, if !busy && visible_count > 0 { 1 } else { 0 });
            InvalidateRect(h_sel_all as HWND, ptr::null(), 0);
        }
        if h_rem_sel != 0 {
            let can_remove = !busy && sel_count > 0 && bulb_count > sel_count;
            EnableWindow(h_rem_sel as HWND, if can_remove { 1 } else { 0 });
            InvalidateRect(h_rem_sel as HWND, ptr::null(), 0);
        }
        if h_grp_open != 0 {
            EnableWindow(h_grp_open as HWND, if !busy && sel_count >= 2 { 1 } else { 0 });
            InvalidateRect(h_grp_open as HWND, ptr::null(), 0);
        }
    }

    for &h in &detail_common {
        set_vis(h, is_detail);
    }
    for &h in &detail_single {
        set_vis(h, is_single);
    }
    for &h in &detail_group {
        set_vis(h, is_group);
        if is_group {
            InvalidateRect(h as HWND, ptr::null(), 0);
        }
    }

    // Advanced Raw DP controls stay hidden by default until explicitly toggled open on Tela 2
    let raw_open = is_detail && show_raw_dp;
    set_vis(h_raw_id, raw_open);
    set_vis(h_raw_val, raw_open);
    set_vis(h_btn_raw, raw_open);
    if is_detail && h_btn_toggle_raw_dp != 0 {
        let lbl = to_wide(t(if show_raw_dp {
            TextKey::BtnHideRawDp
        } else {
            TextKey::BtnShowRawDp
        }));
        SetWindowTextW(h_btn_toggle_raw_dp as HWND, lbl.as_ptr());
        if show_raw_dp {
            MoveWindow(h_btn_toggle_raw_dp as HWND, s(796), s(496), s(80), s(28), 1);
        } else {
            MoveWindow(h_btn_toggle_raw_dp as HWND, s(26), s(496), s(134), s(28), 1);
        }
        InvalidateRect(h_btn_toggle_raw_dp as HWND, ptr::null(), 0);
    }

    // Reposition shared Via: combo cleanly into the active view's Card 1;
    // Sync: belongs exclusively to Tela 2 right next to [Sync Specs].
    if h_via != 0 {
        if is_home {
            MoveWindow(h_via as HWND, s(754), s(100), s(120), s(170), 1);
        } else {
            MoveWindow(h_via as HWND, s(392), s(105), s(94), s(170), 1);
        }
    }
    if h_sync != 0 {
        set_vis(h_sync, is_detail);
        if is_detail {
            MoveWindow(h_sync as HWND, s(540), s(105), s(100), s(170), 1);
        }
    }

    if is_detail && !busy {
        apply_profile_control_enables(&eff_prof, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
    }
    sync_main_window_height(hwnd);
    RedrawWindow(
        hwnd,
        ptr::null(),
        ptr::null_mut(),
        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
    );
}

pub(super) unsafe fn open_home_view(hwnd: HWND) {
    autosave_main_fields(false);
    let ok = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.busy {
            return None;
        }
        st.save_active_bulb_state();
        st.view = MainView::Home;
        st.renaming_bulb_idx = None;
        st.show_raw_dp = false;
        st.cfg.control_all_bulbs = false;
        Some(())
    });
    if ok.is_some() {
        close_routes_window();
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        sync_live_sync_snapshot(hwnd);
    }
}

pub(super) unsafe fn open_group_control_view(hwnd: HWND, mut indices: Vec<usize>) {
    commit_home_rename(hwnd, false);
    autosave_main_fields(false);
    indices.sort_unstable();
    indices.dedup();
    let log_upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.busy {
            return None;
        }
        indices.retain(|&i| i < st.cfg.bulbs.len());
        if indices.len() < 2 {
            return None;
        }
        st.save_active_bulb_state();
        st.renaming_bulb_idx = None;
        st.selected_bulbs = indices.iter().copied().collect();
        st.view = MainView::GroupControl(indices.clone());
        st.cfg.control_all_bulbs = indices.len() == st.cfg.bulbs.len();
        st.tray_target = if st.cfg.control_all_bulbs {
            TrayTargetMode::AllBulbs
        } else {
            TrayTargetMode::SelectedGroup
        };
        let names: Vec<String> = indices
            .iter()
            .filter_map(|&i| st.cfg.bulbs.get(i).map(|b| b.name.clone()))
            .collect();
        Some(st.push_log(format!(
            "Opened Group Control for {} selected bulb(s): {}.",
            indices.len(),
            names.join(", ")
        )))
    });
    if let Some((hl, txt)) = log_upd {
        sync_log_control(hl, &txt);
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        sync_live_sync_snapshot(hwnd);
    }
}

pub(super) unsafe fn switch_to_bulb_ui(hwnd: HWND, idx: usize, auto_query: bool) {
    commit_home_rename(hwnd, false);
    autosave_main_fields(false);
    let snap = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.busy || idx >= st.cfg.bulbs.len() {
            return None;
        }
        st.save_active_bulb_state();
        if !st.cfg.select_bulb(idx) {
            return None;
        }
        st.cfg.control_all_bulbs = false;
        st.tray_target = TrayTargetMode::ActiveBulb;
        st.renaming_bulb_idx = None;
        st.view = MainView::BulbControl;
        st.load_active_bulb_state();
        maybe_save_config(&st.cfg);
        let msg = format!(
            "Opened controls for '{}' (IP='{}' | ID='{}').",
            st.cfg.device_name,
            if st.cfg.ip.is_empty() { "<empty>" } else { &st.cfg.ip },
            if st.cfg.device_id.is_empty() { "<empty>" } else { &st.cfg.device_id },
        );
        let log = st.push_log(msg);
        let should_query = auto_query
            && !G_AUDIT_MODE.load(Ordering::Relaxed)
            && st.bulb.online.is_none()
            && !st.cfg.device_id.trim().is_empty()
            && (st.cfg.local_key.len() == 16 || st.cfg.has_any_cloud());
        Some((
            st.cfg.clone(),
            st.bulb.clone(),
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
            st.bright_ctrls.clone(),
            st.temp_ctrls.clone(),
            st.colour_ctrls.clone(),
            st.scene_ctrls.clone(),
            st.timer_ctrls.clone(),
            log,
            should_query,
        ))
    });
    if let Some((
        cfg,
        bulb,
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
        br_c,
        tp_c,
        col_c,
        scn_c,
        tmr_c,
        (hl, txt),
        should_query,
    )) = snap
    {
        apply_bulb_fields_to_main_controls(
            &cfg, &bulb, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr,
        );
        close_routes_window();
        apply_profile_control_enables(&cfg.profile, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
        sync_log_control(hl, &txt);
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        sync_live_sync_snapshot(hwnd);
        if should_query {
            let _ = PostMessageW(hwnd, WM_COMMAND, ID_BTN_QUERY as WPARAM, 0);
        }
    }
}
