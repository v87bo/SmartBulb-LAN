use super::*;

// =========================================================================
// PERSISTENT SYSTEM TRAY QUICK CONTROL FLYOUT (Windows 11 style)
// Stays open while toggling multiple bulb checkboxes, switching ON/OFF,
// adjusting brightness, white temperature, RGB colors, or scenes!
// Dismisses cleanly on clicking outside, pressing ESC, or right-clicking tray.
// =========================================================================

pub(super) const FLY_VISIBLE_ROWS: usize = 5;
const FLY_BASE_W: i32 = 368;

pub(super) static G_FLYOUT_HWND: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_FLYOUT_REG: AtomicBool = AtomicBool::new(false);
static G_FLYOUT_SCROLL: AtomicUsize = AtomicUsize::new(0);
static G_FLYOUT_LAST_CLOSE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static G_FLYOUT_OPEN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static G_FLYOUT_RECLAIMED: AtomicBool = AtomicBool::new(false);

// Control IDs dedicated to the Tray Quick Flyout (600..660)
pub(super) const ID_FLY_BTN_READ: u16 = 601;
pub(super) const ID_FLY_BTN_SEL_ALL: u16 = 602;
pub(super) const ID_FLY_BTN_SEL_NONE: u16 = 603;
pub(super) const ID_FLY_BTN_SCROLL_UP: u16 = 604;
pub(super) const ID_FLY_BTN_SCROLL_DN: u16 = 605;
pub(super) const ID_FLY_BTN_ON: u16 = 606;
pub(super) const ID_FLY_BTN_OFF: u16 = 607;
pub(super) const ID_FLY_BTN_BR_BASE: u16 = 610; // 610..=614 (10,25,50,75,100)
pub(super) const ID_FLY_BTN_BR_END: u16 = 614;
pub(super) const ID_FLY_BTN_W_WARM50: u16 = 615;
pub(super) const ID_FLY_BTN_W_WARM100: u16 = 616;
pub(super) const ID_FLY_BTN_W_NEUTRAL: u16 = 617;
pub(super) const ID_FLY_BTN_W_COOL: u16 = 618;
pub(super) const ID_FLY_BTN_COL_BASE: u16 = 620; // 620..=627 (8 RGB swatches)
pub(super) const ID_FLY_BTN_COL_END: u16 = 627;
pub(super) const ID_FLY_BTN_SCN_BASE: u16 = 630; // 630..=633 (4 quick scenes)
pub(super) const ID_FLY_BTN_SCN_END: u16 = 633;
pub(super) const ID_FLY_BTN_OPEN_APP: u16 = 638;
pub(super) const ID_FLY_BTN_EXIT: u16 = 639;
pub(super) const ID_FLY_ROW_CHK_BASE: u16 = 640; // 640..=644
pub(super) const ID_FLY_ROW_CHK_END: u16 = 644;
pub(super) const ID_FLY_ROW_PWR_BASE: u16 = 650; // 650..=654
pub(super) const ID_FLY_ROW_PWR_END: u16 = 654;

pub(super) const FLY_QUICK_SCENES: [(usize, &str); 4] = [
    (0, "Night"),
    (1, "Read"),
    (2, "Work"),
    (4, "Soft"),
];

fn monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub(super) fn flyout_was_just_dismissed() -> bool {
    let last = G_FLYOUT_LAST_CLOSE_MS.load(Ordering::Acquire);
    last > 0 && monotonic_ms().saturating_sub(last) < 280
}

#[derive(Clone)]
struct FlyoutLayout {
    multi: bool,
    rows_shown: usize,
    has_scroll: bool,
    list_top: i32,
    row_h: i32,
    row_stride: i32,
    ctrl_y: i32,
    foot_y: i32,
    total_h: i32,
}

fn compute_flyout_layout(bulb_count: usize) -> FlyoutLayout {
    let multi = bulb_count >= 2;
    let rows_shown = bulb_count.clamp(1, FLY_VISIBLE_ROWS);
    let has_scroll = bulb_count > FLY_VISIBLE_ROWS;
    let (list_top, row_h, row_stride) = if multi {
        (74, 40, 44)
    } else {
        (48, 42, 46)
    };
    let list_bottom = list_top + (rows_shown as i32) * row_stride - (row_stride - row_h);
    let ctrl_y = list_bottom + 8;
    let foot_y = ctrl_y + 182;
    let total_h = foot_y + 38;
    FlyoutLayout {
        multi,
        rows_shown,
        has_scroll,
        list_top,
        row_h,
        row_stride,
        ctrl_y,
        foot_y,
        total_h,
    }
}

/// Computes the target bulbs for the Flyout's bottom quick controls (Power/Bright/White/RGB/Scene/Read),
/// honoring the active `Via:` filter (`home_visible_indices`) consistently with Tela 1:
///   - 2+ checked visible bulbs -> SelectedIndices (custom group, honors Per-Bulb Via overrides!)
///   - 1 checked visible bulb   -> SingleIndex(that bulb)
///   - 0 checked visible bulbs  -> SingleIndex(active bulb if visible, else first visible bulb)
pub(super) fn flyout_effective_target() -> (DispatchTarget, String, DeviceProfile) {
    UI.with(|cell| {
        let g = cell.borrow();
        let Some(st) = g.as_ref() else {
            return (
                DispatchTarget::CurrentView,
                "Smart Bulb".to_string(),
                DeviceProfile::default(),
            );
        };
        let vis = st.home_visible_indices();
        let sel: Vec<usize> = st
            .selected_group_indices()
            .into_iter()
            .filter(|i| vis.contains(i))
            .collect();
        if vis.len() >= 2 && sel.len() >= 2 {
            let mut merged = DeviceProfile {
                has_white_bright: false,
                has_white_temp: false,
                has_colour: false,
                has_scene: false,
                has_countdown: false,
                has_dnd: false,
                ..DeviceProfile::default()
            };
            for &i in &sel {
                if let Some(b) = st.cfg.bulbs.get(i) {
                    merged.has_white_bright |= b.profile.has_white_bright;
                    merged.has_white_temp |= b.profile.has_white_temp;
                    merged.has_colour |= b.profile.has_colour;
                    merged.has_scene |= b.profile.has_scene;
                    merged.has_countdown |= b.profile.has_countdown;
                    merged.has_dnd |= b.profile.has_dnd;
                }
            }
            let lbl = if sel.len() == vis.len() {
                format!("All Bulbs ({})", sel.len())
            } else {
                format!("Group ({} selected)", sel.len())
            };
            (DispatchTarget::SelectedIndices(sel), lbl, merged)
        } else if vis.len() >= 2 && sel.len() == 1 {
            let idx = sel[0];
            let b = &st.cfg.bulbs[idx];
            (
                DispatchTarget::SingleIndex(idx),
                b.name.clone(),
                b.profile.clone(),
            )
        } else if !vis.is_empty() {
            let idx = if vis.contains(&st.cfg.active_bulb_index) {
                st.cfg.active_bulb_index
            } else {
                vis[0]
            };
            let (name, prof) = st
                .cfg
                .bulbs
                .get(idx)
                .map(|b| (b.name.clone(), b.profile.clone()))
                .unwrap_or_else(|| (st.cfg.device_name.clone(), st.cfg.profile.clone()));
            (DispatchTarget::SingleIndex(idx), name, prof)
        } else {
            let idx = st.cfg.active_bulb_index.min(st.cfg.bulbs.len().saturating_sub(1));
            (
                DispatchTarget::SingleIndex(idx),
                "None for Via".to_string(),
                DeviceProfile::default(),
            )
        }
    })
}

fn flyout_target_brightness_pct(target: &DispatchTarget) -> u32 {
    UI.with(|cell| {
        let g = cell.borrow();
        let Some(st) = g.as_ref() else {
            return 100;
        };
        let pick_idx = match target {
            DispatchTarget::SingleIndex(i) => Some(*i),
            DispatchTarget::SelectedIndices(v) => v
                .iter()
                .copied()
                .find(|&i| {
                    let bs = st.bulb_state_at(i);
                    bs.power || bs.online.is_some()
                })
                .or_else(|| v.first().copied()),
            _ => Some(st.cfg.active_bulb_index),
        };
        if let Some(idx) = pick_idx {
            let bs = st.bulb_state_at(idx);
            if bs.power || bs.online.is_some() {
                return bs.brightness_pct.clamp(1, 100);
            }
        }
        100
    })
}

pub(super) fn flyout_slot_bulb_index(slot: usize) -> Option<usize> {
    let scroll = G_FLYOUT_SCROLL.load(Ordering::Acquire);
    UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().and_then(|s| s.home_visible_indices().get(scroll + slot).copied()))
    })
}

pub(super) fn flyout_slot_is_checked(slot: usize) -> bool {
    let Some(idx) = flyout_slot_bulb_index(slot) else {
        return false;
    };
    UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.selected_bulbs.contains(&idx)))
            .unwrap_or(false)
    })
}

pub(super) fn flyout_slot_is_on(slot: usize) -> bool {
    let Some(idx) = flyout_slot_bulb_index(slot) else {
        return false;
    };
    UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.row_visual_status_at(idx).effective_power))
            .unwrap_or(false)
    })
}

pub(super) unsafe fn close_tray_flyout() {
    let hw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
    if !hw.is_null() && IsWindow(hw) != 0 {
        DestroyWindow(hw);
    }
}

pub(super) unsafe fn refresh_tray_flyout() {
    let hw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
    if hw.is_null() || IsWindow(hw) == 0 {
        return;
    }
    sync_flyout_controls(hw);
    InvalidateRect(hw, ptr::null(), 0);
}

unsafe fn sync_flyout_controls(hwnd: HWND) {
    let (busy, vis_count, prof) = UI.with(|cell| {
        let g = cell.borrow();
        if let Some(st) = g.as_ref() {
            (st.busy, st.home_visible_indices().len(), flyout_effective_target_profile(st))
        } else {
            (false, 0, DeviceProfile::default())
        }
    });
    let max_scroll = vis_count.saturating_sub(FLY_VISIBLE_ROWS);
    let mut scroll = G_FLYOUT_SCROLL.load(Ordering::Acquire);
    if scroll > max_scroll {
        scroll = max_scroll;
        G_FLYOUT_SCROLL.store(scroll, Ordering::Release);
    }

    let set_en = |id: u16, en: bool| {
        let ch = GetDlgItem(hwnd, id as i32);
        if !ch.is_null() {
            EnableWindow(ch, if en { 1 } else { 0 });
            InvalidateRect(ch, ptr::null(), 0);
        }
    };

    let has_any = vis_count > 0;
    set_en(ID_FLY_BTN_READ, !busy && has_any);
    set_en(ID_FLY_BTN_SEL_ALL, !busy && vis_count >= 2);
    set_en(ID_FLY_BTN_SEL_NONE, !busy && vis_count >= 2);
    set_en(ID_FLY_BTN_SCROLL_UP, scroll > 0);
    set_en(ID_FLY_BTN_SCROLL_DN, scroll + FLY_VISIBLE_ROWS < vis_count);
    set_en(ID_FLY_BTN_ON, !busy && has_any);
    set_en(ID_FLY_BTN_OFF, !busy && has_any);

    let br_en = !busy && has_any && (prof.has_white_bright || prof.has_colour);
    for id in ID_FLY_BTN_BR_BASE..=ID_FLY_BTN_BR_END {
        set_en(id, br_en);
    }
    let tmp_en = !busy && has_any && prof.has_white_temp;
    for id in [ID_FLY_BTN_W_WARM50, ID_FLY_BTN_W_WARM100, ID_FLY_BTN_W_NEUTRAL, ID_FLY_BTN_W_COOL] {
        set_en(id, tmp_en);
    }
    let col_en = !busy && has_any && prof.has_colour;
    for id in ID_FLY_BTN_COL_BASE..=ID_FLY_BTN_COL_END {
        set_en(id, col_en);
    }
    let scn_en = !busy && has_any && prof.has_scene;
    for id in ID_FLY_BTN_SCN_BASE..=ID_FLY_BTN_SCN_END {
        set_en(id, scn_en);
    }
    for slot in 0..FLY_VISIBLE_ROWS {
        let valid = scroll + slot < vis_count;
        set_en(ID_FLY_ROW_CHK_BASE + slot as u16, !busy && valid);
        set_en(ID_FLY_ROW_PWR_BASE + slot as u16, !busy && valid);
    }
}

fn flyout_effective_target_profile(st: &GuiState) -> DeviceProfile {
    let vis = st.home_visible_indices();
    let sel: Vec<usize> = st
        .selected_group_indices()
        .into_iter()
        .filter(|i| vis.contains(i))
        .collect();
    if vis.len() >= 2 && sel.len() >= 2 {
        let mut merged = DeviceProfile {
            has_white_bright: false,
            has_white_temp: false,
            has_colour: false,
            has_scene: false,
            has_countdown: false,
            has_dnd: false,
            ..DeviceProfile::default()
        };
        for idx in sel {
            if let Some(b) = st.cfg.bulbs.get(idx) {
                merged.has_white_bright |= b.profile.has_white_bright;
                merged.has_white_temp |= b.profile.has_white_temp;
                merged.has_colour |= b.profile.has_colour;
                merged.has_scene |= b.profile.has_scene;
                merged.has_countdown |= b.profile.has_countdown;
                merged.has_dnd |= b.profile.has_dnd;
            }
        }
        merged
    } else if vis.len() >= 2 && sel.len() == 1 {
        st.cfg
            .bulbs
            .get(sel[0])
            .map(|b| b.profile.clone())
            .unwrap_or_else(|| st.cfg.profile.clone())
    } else if !vis.is_empty() {
        let idx = if vis.contains(&st.cfg.active_bulb_index) {
            st.cfg.active_bulb_index
        } else {
            vis[0]
        };
        st.cfg
            .bulbs
            .get(idx)
            .map(|b| b.profile.clone())
            .unwrap_or_else(|| st.cfg.profile.clone())
    } else {
        st.cfg.profile.clone()
    }
}

unsafe extern "system" fn flyout_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let vis_count = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(1));
            let lay = compute_flyout_layout(vis_count);
            G_FLYOUT_SCROLL.store(0, Ordering::Release);

            let h_tip = create_tooltip_window(hwnd, p);
            let mk = |x: i32, y: i32, w: i32, h: i32, id: u16, tip: &str| -> HWND {
                let bh = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(x), s(y), s(w), s(h), id, f_bold);
                if !h_tip.is_null() && !tip.is_empty() {
                    add_tooltip(h_tip, hwnd, bh, tip);
                }
                bh
            };

            let _ = mk(280, 11, 76, 26, ID_FLY_BTN_READ, "Read live state of the selected bulb(s).");

            if lay.multi {
                let _ = mk(224, 47, 62, 22, ID_FLY_BTN_SEL_ALL, "Check all visible bulbs for group control.");
                let _ = mk(292, 47, 64, 22, ID_FLY_BTN_SEL_NONE, "Uncheck all bulbs (control active bulb).");
                let row_right = if lay.has_scroll { 328 } else { 356 };
                for slot in 0..lay.rows_shown {
                    let ry = lay.list_top + (slot as i32) * lay.row_stride;
                    let _ = mk(
                        18,
                        ry + 9,
                        22,
                        22,
                        ID_FLY_ROW_CHK_BASE + slot as u16,
                        "Check/uncheck this bulb for group control (popup stays open!).",
                    );
                    let _ = mk(
                        row_right - 78,
                        ry + 8,
                        72,
                        24,
                        ID_FLY_ROW_PWR_BASE + slot as u16,
                        "Instantly turn ONLY this bulb ON or OFF.",
                    );
                }
                if lay.has_scroll {
                    let list_h = (lay.rows_shown as i32) * lay.row_stride - 4;
                    let half = (list_h - 4) / 2;
                    let _ = mk(332, lay.list_top, 24, half, ID_FLY_BTN_SCROLL_UP, "Scroll bulbs up.");
                    let _ = mk(332, lay.list_top + half + 4, 24, list_h - half - 4, ID_FLY_BTN_SCROLL_DN, "Scroll bulbs down.");
                }
            } else if vis_count == 1 {
                let ry = lay.list_top;
                let _ = mk(
                    276,
                    ry + 9,
                    74,
                    24,
                    ID_FLY_ROW_PWR_BASE,
                    "Quickly turn this bulb ON or OFF.",
                );
            }

            // Quick controls for selected target (individual bulb, custom subset, or all)
            let cy = lay.ctrl_y;
            let _ = mk(12, cy + 22, 168, 28, ID_FLY_BTN_ON, "Turn ON targeted bulb(s).");
            let _ = mk(188, cy + 22, 168, 28, ID_FLY_BTN_OFF, "Turn OFF targeted bulb(s).");

            for (i, pct) in TRAY_BR_PRESETS.iter().enumerate() {
                let x = 12 + (i as i32) * 70;
                let _ = mk(x, cy + 56, 64, 26, ID_FLY_BTN_BR_BASE + i as u16, &format!("Set smart brightness to {pct}%."));
            }

            let _ = mk(12, cy + 88, 82, 26, ID_FLY_BTN_W_WARM50, "Warm White 2700K at 50% brightness.");
            let _ = mk(100, cy + 88, 82, 26, ID_FLY_BTN_W_WARM100, "Warm White 2700K at 100% brightness.");
            let _ = mk(188, cy + 88, 82, 26, ID_FLY_BTN_W_NEUTRAL, "Neutral White 4500K at 100% brightness.");
            let _ = mk(276, cy + 88, 80, 26, ID_FLY_BTN_W_COOL, "Cool Daylight 6500K at 100% brightness.");

            for (i, (cname, _)) in TRAY_RGB_PRESETS.iter().enumerate() {
                let x = 12 + (i as i32) * 44;
                let w = if i == 7 { 36 } else { 38 };
                let _ = mk(x, cy + 120, w, 24, ID_FLY_BTN_COL_BASE + i as u16, &format!("Set RGB Color: {cname}"));
            }

            for (i, &(_, sname)) in FLY_QUICK_SCENES.iter().enumerate() {
                let x = 12 + (i as i32) * 88;
                let w = if i == 3 { 80 } else { 82 };
                let _ = mk(x, cy + 150, w, 24, ID_FLY_BTN_SCN_BASE + i as u16, &format!("Apply Scene: {sname}"));
            }

            let fy = lay.foot_y;
            let _ = mk(12, fy, 224, 28, ID_FLY_BTN_OPEN_APP, "Open the full SmartBulb-LAN window.");
            let _ = mk(244, fy, 112, 28, ID_FLY_BTN_EXIT, "Exit SmartBulb-LAN completely.");

            sync_flyout_controls(hwnd);
            0
        }
        WM_ACTIVATE => {
            // Auto-dismiss cleanly when the user clicks anywhere outside the flyout,
            // with a 180ms focus-reclaim grace window so opening from Windows 11's `^`
            // hidden-icons overflow popup never gets prematurely dismissed!
            if (wparam & 0xFFFF) == 0 && !G_AUDIT_MODE.load(Ordering::Relaxed) {
                let open_ms = G_FLYOUT_OPEN_MS.load(Ordering::Acquire);
                if open_ms > 0
                    && monotonic_ms().saturating_sub(open_ms) < 180
                    && !G_FLYOUT_RECLAIMED.swap(true, Ordering::AcqRel)
                {
                    SetForegroundWindow(hwnd);
                    SetActiveWindow(hwnd);
                    return 0;
                }
                G_FLYOUT_LAST_CLOSE_MS.store(monotonic_ms(), Ordering::Release);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                G_FLYOUT_LAST_CLOSE_MS.store(monotonic_ms(), Ordering::Release);
                DestroyWindow(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16;
            let vis_count = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(0));
            if vis_count > FLY_VISIBLE_ROWS {
                let max_sc = vis_count - FLY_VISIBLE_ROWS;
                let cur = G_FLYOUT_SCROLL.load(Ordering::Acquire);
                let next = if delta > 0 {
                    cur.saturating_sub(1)
                } else {
                    (cur + 1).min(max_sc)
                };
                if next != cur {
                    G_FLYOUT_SCROLL.store(next, Ordering::Release);
                    sync_flyout_controls(hwnd);
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc_win = BeginPaint(hwnd, &mut ps);
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let cw = (cr.right - cr.left).max(1);
            let ch = (cr.bottom - cr.top).max(1);

            let mem_dc = CreateCompatibleDC(hdc_win);
            let mem_bmp = CreateCompatibleBitmap(hdc_win, cw, ch);
            let old_bmp = SelectObject(mem_dc, mem_bmp);

            let bg_br = CreateSolidBrush(col_bg());
            FillRect(mem_dc, &cr, bg_br);
            DeleteObject(bg_br);

            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

            let (busy, busy_txt, via_raw, via, ble_radio_off, live_on, vis_count, sel_count, rows_snap) = UI.with(|c| {
                let g = c.borrow();
                let Some(st) = g.as_ref() else {
                    return (
                        false,
                        String::new(),
                        "auto".to_string(),
                        "AUTO".to_string(),
                        false,
                        false,
                        0,
                        0,
                        Vec::new(),
                    );
                };
                let vis = st.home_visible_indices();
                let scroll = G_FLYOUT_SCROLL.load(Ordering::Acquire);
                let mut rows = Vec::new();
                for slot in 0..FLY_VISIBLE_ROWS {
                    let Some(&idx) = vis.get(scroll + slot) else { break };
                    let Some(b) = st.cfg.bulbs.get(idx) else { break };
                    let bs = st.bulb_state_at(idx);
                    let (_, ble_rssi, _) = st.ble_status_for_bulb(idx);
                    let visual = st.row_visual_status_at(idx);
                    rows.push((
                        b.name.clone(),
                        visual,
                        ble_rssi,
                        bs.work_mode,
                        bs.brightness_pct,
                        st.selected_bulbs.contains(&idx),
                    ));
                }
                let sel_vis = st.selected_group_indices().into_iter().filter(|i| vis.contains(i)).count();
                (
                    st.busy,
                    st.busy_text.clone(),
                    st.cfg.transport.clone(),
                    st.cfg.transport.to_ascii_uppercase(),
                    st.ble_radio_err.is_some(),
                    st.cfg.live_sync,
                    vis.len(),
                    sel_vis,
                    rows,
                )
            });
            let (_, target_lbl, _) = flyout_effective_target();
            let lay = compute_flyout_layout(vis_count);

            // Outer crisp border around flyout
            let frame_r = RECT { left: 0, top: 0, right: cw, bottom: ch };
            draw_round_box(mem_dc, frame_r, col_bg(), col_flyout_border(), s(6));

            // Header text
            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            draw_text(
                mem_dc,
                "SmartBulb-LAN  Quick Tray",
                RECT { left: s(14), top: s(6), right: s(272), bottom: s(24) },
                col_text(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            let live_tag = if live_on { " • Live" } else { "" };
            let sub = if busy {
                format!("Running: {}", truncate_chars(&busy_txt, 26))
            } else {
                format!("Via: {via}{live_tag} | {}", truncate_chars(&target_lbl, 20))
            };
            draw_text(
                mem_dc,
                &sub,
                RECT { left: s(14), top: s(23), right: s(272), bottom: s(41) },
                if busy { col_amber() } else { col_muted() },
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            if lay.multi {
                let hdr = if sel_count > 0 {
                    format!("BULBS ({sel_count}/{vis_count} selected):")
                } else {
                    format!("BULBS ({vis_count}) — check 1+:")
                };
                draw_text(
                    mem_dc,
                    &hdr,
                    RECT { left: s(14), top: s(47), right: s(218), bottom: s(69) },
                    col_blue(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }

            let (icon_on, icon_off) = get_bulb_ui_icons();
            let row_right = if lay.has_scroll { s(328) } else { s(356) };
            if rows_snap.is_empty() {
                let ry = s(lay.list_top);
                let rh = s(lay.row_h);
                let rr = RECT { left: s(12), top: ry, right: row_right, bottom: ry + rh };
                draw_round_box(mem_dc, rr, col_card(), col_border(), s(6));
                G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                let empty_msg = format!("{} {via}", t(TextKey::FlyNoBulbsViaPrefix));
                draw_text(
                    mem_dc,
                    &empty_msg,
                    RECT { left: s(18), top: ry + s(2), right: row_right - s(6), bottom: ry + s(20) },
                    col_text(),
                    f_bold,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                draw_text(
                    mem_dc,
                    "Open app to switch Via to Auto",
                    RECT { left: s(18), top: ry + s(20), right: row_right - s(6), bottom: ry + rh - s(2) },
                    col_muted(),
                    f_ui,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            for (slot, (name, visual, ble_rssi, mode, br, checked)) in rows_snap.iter().enumerate() {
                let ry = s(lay.list_top + (slot as i32) * lay.row_stride);
                let rh = s(lay.row_h);
                let rr = RECT { left: s(12), top: ry, right: row_right, bottom: ry + rh };
                let eff_on = visual.effective_power;
                let row_bg = if *checked { col_row_sel_bg() } else { col_card() };
                let row_bd = if *checked {
                    col_blue()
                } else if eff_on {
                    col_row_on_border()
                } else {
                    col_border()
                };
                draw_round_box(mem_dc, rr, row_bg, row_bd, s(6));

                let (ico_x, txt_x, txt_r) = if lay.multi {
                    (s(45), s(72), row_right - s(84))
                } else {
                    (s(18), s(46), s(270))
                };
                let hicon = if eff_on { icon_on } else { icon_off };
                if !hicon.is_null() {
                    let isz = s(22);
                    let _ = DrawIconEx(mem_dc, ico_x, ry + (rh - isz) / 2, hicon, isz, isz, 0, ptr::null_mut(), DI_NORMAL);
                }

                G_AUDIT_DRAW_BG.store(row_bg, Ordering::Relaxed);
                let max_nm = if lay.has_scroll { 17 } else if lay.multi { 20 } else { 22 };
                let nm_short = truncate_chars(name, max_nm);
                draw_text(
                    mem_dc,
                    &nm_short,
                    RECT { left: txt_x, top: ry + s(2), right: txt_r, bottom: ry + s(20) },
                    col_text(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                let (st_line, st_col) = match visual.status {
                    RowVisualStatus::On => (format!("ON • {mode} {br}%"), col_green()),
                    RowVisualStatus::Offline => {
                        let lbl = if via_raw == "ble" {
                            if ble_radio_off { "Bluetooth OFF" } else { "BLE Offline" }
                        } else {
                            "Offline"
                        };
                        (lbl.to_string(), col_muted())
                    }
                    RowVisualStatus::BleReady => {
                        let lbl = ble_rssi
                            .map(|r| format!("BLE Nearby ({r} dBm)"))
                            .unwrap_or_else(|| "BLE Nearby".to_string());
                        (lbl, col_info_fg())
                    }
                    RowVisualStatus::BleScanning => ("Checking BLE...".to_string(), col_amber()),
                    RowVisualStatus::BleUnknown => ("BLE Unchecked".to_string(), col_muted()),
                    RowVisualStatus::Off => ("OFF".to_string(), col_muted()),
                };
                draw_text(
                    mem_dc,
                    &st_line,
                    RECT { left: txt_x, top: ry + s(20), right: txt_r, bottom: ry + rh - s(2) },
                    st_col,
                    f_ui,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }

            // Quick Controls section heading
            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            let ctrl_hdr = format!(
                "{} — {}",
                t(TextKey::FlyQuickControlsPrefix),
                truncate_chars(&target_lbl.to_uppercase(), 18)
            );
            draw_text(
                mem_dc,
                &ctrl_hdr,
                RECT { left: s(14), top: s(lay.ctrl_y), right: s(356), bottom: s(lay.ctrl_y + 18) },
                col_green(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            BitBlt(hdc_win, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(mem_bmp);
            DeleteDC(mem_dc);
            EndPaint(hwnd, &ps);
            0
        }
        WM_DRAWITEM => {
            if lparam != 0 {
                let dis = &*(lparam as *const DRAWITEMSTRUCT);
                draw_owner_button(dis);
            }
            1
        }
        WM_LBUTTONUP => {
            // Clicking anywhere on a bulb row's name/icon toggles its checkbox without closing!
            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let s = |v: i32| sc(v, p);
            let mx = (lparam & 0xFFFF) as u16 as i16 as i32;
            let my = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            let vis_count = UI.with(|c| c.borrow().as_ref().map(|st| st.home_visible_indices().len()).unwrap_or(0));
            let lay = compute_flyout_layout(vis_count);
            if lay.multi {
                let row_right = if lay.has_scroll { s(328) } else { s(356) };
                if mx >= s(12) && mx <= row_right {
                    for slot in 0..lay.rows_shown {
                        let ry = s(lay.list_top + (slot as i32) * lay.row_stride);
                        let rh = s(lay.row_h);
                        if my >= ry && my <= ry + rh {
                            handle_flyout_command(hwnd, ID_FLY_ROW_CHK_BASE + slot as u16);
                            break;
                        }
                    }
                }
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as WORD;
            if id == IDCANCEL as u16 {
                G_FLYOUT_LAST_CLOSE_MS.store(monotonic_ms(), Ordering::Release);
                DestroyWindow(hwnd);
                return 0;
            }
            if code == BN_CLICKED {
                handle_flyout_command(hwnd, id);
            }
            0
        }
        WM_DESTROY => {
            G_FLYOUT_HWND.store(0, Ordering::Release);
            let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
            if !main_hw.is_null() {
                sync_live_sync_snapshot(main_hw);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn handle_flyout_command(fly_hwnd: HWND, id: u16) {
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    match id {
        ID_FLY_BTN_SCROLL_UP => {
            let cur = G_FLYOUT_SCROLL.load(Ordering::Acquire);
            if cur > 0 {
                G_FLYOUT_SCROLL.store(cur - 1, Ordering::Release);
                sync_flyout_controls(fly_hwnd);
                InvalidateRect(fly_hwnd, ptr::null(), 0);
            }
        }
        ID_FLY_BTN_SCROLL_DN => {
            let vis_count = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(0));
            let cur = G_FLYOUT_SCROLL.load(Ordering::Acquire);
            if cur + FLY_VISIBLE_ROWS < vis_count {
                G_FLYOUT_SCROLL.store(cur + 1, Ordering::Release);
                sync_flyout_controls(fly_hwnd);
                InvalidateRect(fly_hwnd, ptr::null(), 0);
            }
        }
        ID_FLY_BTN_SEL_ALL => {
            UI.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.busy {
                        let vis = st.home_visible_indices();
                        let vis_len = vis.len();
                        st.selected_bulbs = vis.into_iter().collect();
                        if vis_len >= 2 {
                            st.tray_target = if vis_len == st.cfg.bulbs.len() {
                                TrayTargetMode::AllBulbs
                            } else {
                                TrayTargetMode::SelectedGroup
                            };
                        }
                    }
                }
            });
            if !main_hw.is_null() {
                apply_view_visibility(main_hw);
                tray_sync_from_state(main_hw);
            }
            refresh_tray_flyout();
        }
        ID_FLY_BTN_SEL_NONE => {
            UI.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    if !st.busy {
                        st.selected_bulbs.clear();
                        st.tray_target = TrayTargetMode::ActiveBulb;
                    }
                }
            });
            if !main_hw.is_null() {
                apply_view_visibility(main_hw);
                tray_sync_from_state(main_hw);
            }
            refresh_tray_flyout();
        }
        ID_FLY_ROW_CHK_BASE..=ID_FLY_ROW_CHK_END => {
            let slot = (id - ID_FLY_ROW_CHK_BASE) as usize;
            if let Some(idx) = flyout_slot_bulb_index(slot) {
                UI.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        if !st.busy && idx < st.cfg.bulbs.len() {
                            if !st.selected_bulbs.remove(&idx) {
                                st.selected_bulbs.insert(idx);
                            }
                            let cnt = st.selected_bulbs.len();
                            if cnt >= 2 {
                                st.tray_target = if cnt == st.cfg.bulbs.len() {
                                    TrayTargetMode::AllBulbs
                                } else {
                                    TrayTargetMode::SelectedGroup
                                };
                            } else {
                                st.tray_target = TrayTargetMode::ActiveBulb;
                            }
                        }
                    }
                });
                if !main_hw.is_null() {
                    apply_view_visibility(main_hw);
                    tray_sync_from_state(main_hw);
                }
                refresh_tray_flyout();
            }
        }
        ID_FLY_ROW_PWR_BASE..=ID_FLY_ROW_PWR_END => {
            let slot = (id - ID_FLY_ROW_PWR_BASE) as usize;
            let info = flyout_slot_bulb_index(slot).and_then(|idx| {
                UI.with(|c| {
                    let g = c.borrow();
                    let s = g.as_ref()?;
                    if s.busy { return None; }
                    let name = s.cfg.bulbs.get(idx)?.name.clone();
                    let want_on = !s.row_visual_status_at(idx).effective_power;
                    Some((idx, name, want_on))
                })
            });
            if let Some((idx, name, want_on)) = info {
                let verb = if want_on { "Turn ON" } else { "Turn OFF" };
                dispatch_bulb_command(
                    &format!("{verb} (Tray: {name})"),
                    BulbCommand::Power(want_on),
                    DispatchTarget::SingleIndex(idx),
                );
                refresh_tray_flyout();
            }
        }
        ID_FLY_BTN_ON | ID_FLY_BTN_OFF => {
            let (target, lbl, _) = flyout_effective_target();
            let on = id == ID_FLY_BTN_ON;
            let verb = if on { "Turn ON" } else { "Turn OFF" };
            dispatch_bulb_command(&format!("{verb} (Tray: {lbl})"), BulbCommand::Power(on), target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_READ => {
            let cfg = read_form_config();
            let (target, _, _) = flyout_effective_target();
            let is_grp = matches!(target, DispatchTarget::SelectedIndices(_));
            dispatch_query_state(cfg, target, is_grp, false);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_BR_BASE..=ID_FLY_BTN_BR_END => {
            let bi = (id - ID_FLY_BTN_BR_BASE) as usize;
            let pct = TRAY_BR_PRESETS[bi];
            let (target, _, _) = flyout_effective_target();
            apply_brightness_smart_for(pct, target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_W_WARM50 => {
            let (target, _, _) = flyout_effective_target();
            apply_white_mode_for(50, 0, target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_W_WARM100 => {
            let (target, _, _) = flyout_effective_target();
            apply_white_mode_for(100, 0, target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_W_NEUTRAL => {
            let (target, _, _) = flyout_effective_target();
            apply_white_mode_for(100, 50, target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_W_COOL => {
            let (target, _, _) = flyout_effective_target();
            apply_white_mode_for(100, 100, target);
            refresh_tray_flyout();
        }
        ID_FLY_BTN_COL_BASE..=ID_FLY_BTN_COL_END => {
            let ci = (id - ID_FLY_BTN_COL_BASE) as usize;
            if let Some((cname, (r, g, b))) = TRAY_RGB_PRESETS.get(ci).copied() {
                let (target, lbl, _) = flyout_effective_target();
                let br = flyout_target_brightness_pct(&target);
                dispatch_bulb_command(
                    &format!("Color {cname} (Tray: {lbl}, Bright {br}%)"),
                    BulbCommand::Color { r, g, b, bright_pct: Some(br) },
                    target,
                );
                refresh_tray_flyout();
            }
        }
        ID_FLY_BTN_SCN_BASE..=ID_FLY_BTN_SCN_END => {
            let si = (id - ID_FLY_BTN_SCN_BASE) as usize;
            if let Some(&(scene_idx, sname)) = FLY_QUICK_SCENES.get(si) {
                let (target, lbl, _) = flyout_effective_target();
                let br = flyout_target_brightness_pct(&target);
                dispatch_bulb_command(
                    &format!("Scene '{sname}' (Tray: {lbl}, Bright {br}%)"),
                    BulbCommand::Scene { idx: scene_idx, bright_pct: br },
                    target,
                );
                refresh_tray_flyout();
            }
        }
        ID_FLY_BTN_OPEN_APP => {
            DestroyWindow(fly_hwnd);
            if !main_hw.is_null() {
                tray_show_window(main_hw);
            }
        }
        ID_FLY_BTN_EXIT => {
            DestroyWindow(fly_hwnd);
            if !main_hw.is_null() {
                PostMessageW(main_hw, WM_COMMAND, ID_TRAY_EXIT as WPARAM, 0);
            }
        }
        _ => {}
    }
}

pub(super) unsafe fn open_tray_flyout(owner: HWND) -> bool {
    let existing = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        G_FLYOUT_LAST_CLOSE_MS.store(monotonic_ms(), Ordering::Release);
        DestroyWindow(existing);
        return true;
    }

    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbTrayFlyoutClass");
    if !G_FLYOUT_REG.load(Ordering::Acquire) {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(flyout_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: ptr::null_mut(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        if RegisterClassExW(&wc) != 0 {
            G_FLYOUT_REG.store(true, Ordering::Release);
        }
    }

    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let vis_count = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(1));
    let lay = compute_flyout_layout(vis_count);
    let style = WS_POPUP | WS_CLIPCHILDREN;
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let w = sc(FLY_BASE_W, p);
    let h = sc(lay.total_h, p);

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    // Multi-monitor safe: resolve the work area of the exact monitor under the cursor!
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as DWORD,
        ..Default::default()
    };
    if !hmon.is_null() && GetMonitorInfoW(hmon, &mut mi) != 0 {
        wa = mi.rcWork;
    } else {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    }

    let pad = sc(8, p);
    let (x, y) = if G_AUDIT_MODE.load(Ordering::Relaxed) {
        (wa.right - w - pad, wa.bottom - h - pad)
    } else {
        // Anchor neatly near the cursor / tray icon (supports bottom, top, left, or right taskbars on any monitor)
        let max_x = (wa.right - w - pad).max(wa.left);
        let desired_x = (pt.x - w / 2).clamp(wa.left + pad, max_x);
        let max_y = (wa.bottom - h - pad).max(wa.top);
        let desired_y = if pt.y - h - pad >= wa.top {
            (pt.y - h - pad).min(max_y)
        } else {
            (pt.y + pad).clamp(wa.top + pad, max_y)
        };
        (desired_x, desired_y)
    };

    let title = to_wide("SmartBulb-LAN Quick Tray");
    let hw = CreateWindowExW(
        ex_style,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        G_FLYOUT_HWND.store(hw as usize, Ordering::Release);
        G_FLYOUT_OPEN_MS.store(monotonic_ms(), Ordering::Release);
        G_FLYOUT_RECLAIMED.store(false, Ordering::Release);
        apply_window_theme_chrome(hw);
        let corner_pref: DWORD = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hw,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_pref as *const _ as *const _,
            std::mem::size_of::<DWORD>() as DWORD,
        );
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
        if !G_AUDIT_MODE.load(Ordering::Relaxed) {
            SetForegroundWindow(hw);
            SetActiveWindow(hw);
            sync_live_sync_snapshot(owner);
        }
        return true;
    }
    false
}

#[cfg(test)]
mod flyout_tests {
    use super::*;

    #[test]
    fn test_compute_flyout_layout_scales_cleanly_for_single_multi_and_scroll() {
        let l1 = compute_flyout_layout(1);
        assert!(!l1.multi);
        assert!(!l1.has_scroll);
        assert_eq!(l1.rows_shown, 1);
        assert!(l1.foot_y > l1.ctrl_y && l1.total_h > l1.foot_y);

        let l2 = compute_flyout_layout(2);
        assert!(l2.multi);
        assert!(!l2.has_scroll);
        assert_eq!(l2.rows_shown, 2);
        assert!(l2.total_h > l1.total_h);

        let l5 = compute_flyout_layout(5);
        assert!(l5.multi);
        assert!(!l5.has_scroll);
        assert_eq!(l5.rows_shown, 5);

        let l8 = compute_flyout_layout(8);
        assert!(l8.multi);
        assert!(l8.has_scroll);
        assert_eq!(l8.rows_shown, FLY_VISIBLE_ROWS);
        assert_eq!(l8.total_h, l5.total_h);
    }

    #[test]
    fn test_truncate_chars_fly_unicode_safe() {
        assert_eq!(truncate_chars("Abajur", 10), "Abajur");
        assert_eq!(truncate_chars("Lâmpada Quarto Principal", 12), "Lâmpada Q...");
    }
}
