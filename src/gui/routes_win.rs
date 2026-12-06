use super::*;

// =========================================================================
// GROUP CONTROL — OPTIONAL PER-BULB VIA OVERRIDE SUBWINDOW
// =========================================================================

pub(super) const ROUTES_VISIBLE_ROWS: usize = 6;
const ROUTES_ROW_TOP_BASE: i32 = 62;
const ROUTES_ROW_STRIDE_BASE: i32 = 44;
const ROUTES_ROW_HEIGHT_BASE: i32 = 40;

static G_ROUTES_SCROLL: AtomicUsize = AtomicUsize::new(0);
static G_ROUTES_CHK: [AtomicUsize; ROUTES_VISIBLE_ROWS] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static G_ROUTES_CMB: [AtomicUsize; ROUTES_VISIBLE_ROWS] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static G_ROUTES_UP: AtomicUsize = AtomicUsize::new(0);
static G_ROUTES_DN: AtomicUsize = AtomicUsize::new(0);

fn route_combo_index_for(via: &str) -> usize {
    match via.trim().to_ascii_lowercase().as_str() {
        "lan" => 0,
        "qr" => 1,
        "dev" => 2,
        "ble" => 3,
        _ => 0,
    }
}

fn route_code_for_combo_index(idx: isize) -> &'static str {
    match idx {
        1 => "qr",
        2 => "dev",
        3 => "ble",
        _ => "lan",
    }
}

fn smart_default_override_for_bulb(cfg: &AppConfig, bulb_idx: usize) -> &'static str {
    let group_via = cfg.transport.trim().to_ascii_lowercase();
    let candidates = ["lan", "qr", "dev", "ble"];
    // Prefer a supported transport that differs from the Group's current Via
    for &c in &candidates {
        if c != group_via && cfg.bulb_supports_via(bulb_idx, c) {
            return c;
        }
    }
    // Otherwise pick the first supported transport
    for &c in &candidates {
        if cfg.bulb_supports_via(bulb_idx, c) {
            return c;
        }
    }
    if group_via == "lan" { "qr" } else { "lan" }
}

pub(super) fn routes_slot_is_checked(slot: usize) -> bool {
    let scroll = G_ROUTES_SCROLL.load(Ordering::Acquire);
    UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| {
                let st = g.as_ref()?;
                let grp = st.active_group_indices()?;
                let bulb_idx = *grp.get(scroll + slot)?;
                let b = st.cfg.bulbs.get(bulb_idx)?;
                Some(!BulbEntry::normalize_via_override(&b.group_via_override).is_empty())
            })
            .unwrap_or(false)
    })
}

pub(super) unsafe fn sync_routes_window_controls(hwnd: HWND) {
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return;
    }
    let snap = UI.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let grp = st.active_group_indices().unwrap_or_default();
        let rows: Vec<(bool, usize)> = grp
            .iter()
            .map(|&idx| {
                if let Some(b) = st.cfg.bulbs.get(idx) {
                    let ov = BulbEntry::normalize_via_override(&b.group_via_override);
                    if !ov.is_empty() {
                        (true, route_combo_index_for(&ov))
                    } else {
                        let def_via = if matches!(st.cfg.transport.as_str(), "lan" | "qr" | "dev" | "ble") {
                            st.cfg.transport.as_str()
                        } else {
                            smart_default_override_for_bulb(&st.cfg, idx)
                        };
                        (false, route_combo_index_for(def_via))
                    }
                } else {
                    (false, 0)
                }
            })
            .collect();
        Some(rows)
    });
    let Some(rows) = snap else {
        return;
    };

    let total = rows.len();
    let max_scroll = total.saturating_sub(ROUTES_VISIBLE_ROWS);
    let mut scroll = G_ROUTES_SCROLL.load(Ordering::Acquire);
    if scroll > max_scroll {
        scroll = max_scroll;
        G_ROUTES_SCROLL.store(scroll, Ordering::Release);
    }

    let has_scroll = total > ROUTES_VISIBLE_ROWS;
    let h_up = G_ROUTES_UP.load(Ordering::Acquire) as HWND;
    let h_dn = G_ROUTES_DN.load(Ordering::Acquire) as HWND;
    if !h_up.is_null() {
        ShowWindow(h_up, if has_scroll { SW_SHOW } else { SW_HIDE });
        EnableWindow(h_up, if has_scroll && scroll > 0 { 1 } else { 0 });
    }
    if !h_dn.is_null() {
        ShowWindow(h_dn, if has_scroll { SW_SHOW } else { SW_HIDE });
        EnableWindow(h_dn, if has_scroll && scroll < max_scroll { 1 } else { 0 });
    }

    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let s = |v: i32| sc(v, p);
    let cmb_x = if has_scroll { s(344) } else { s(374) };
    let cmb_w = if has_scroll { s(130) } else { s(138) };

    for slot in 0..ROUTES_VISIBLE_ROWS {
        let h_chk = G_ROUTES_CHK[slot].load(Ordering::Acquire) as HWND;
        let h_cmb = G_ROUTES_CMB[slot].load(Ordering::Acquire) as HWND;
        let visible = scroll + slot < total;
        if !h_chk.is_null() {
            ShowWindow(h_chk, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                InvalidateRect(h_chk, ptr::null(), 0);
            }
        }
        if !h_cmb.is_null() {
            ShowWindow(h_cmb, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                let (checked, sel_idx) = rows[scroll + slot];
                let y0 = s(ROUTES_ROW_TOP_BASE + (slot as i32) * ROUTES_ROW_STRIDE_BASE);
                MoveWindow(h_cmb, cmb_x, y0 + s(8), cmb_w, s(140), 1);
                SendMessageW(h_cmb, CB_SETCURSEL, sel_idx, 0);
                EnableWindow(h_cmb, if checked { 1 } else { 0 });
            }
        }
    }
    InvalidateRect(hwnd, ptr::null(), 0);
}

unsafe fn refresh_main_after_route_change() {
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() && IsWindow(main_hw) != 0 {
        let grp_btns: Vec<usize> = UI.with(|c| {
            c.borrow()
                .as_ref()
                .map(|s| s.detail_group_only_ctrls.clone())
                .unwrap_or_default()
        });
        for h in grp_btns {
            if h != 0 {
                InvalidateRect(h as HWND, ptr::null(), 0);
            }
        }
        InvalidateRect(main_hw, ptr::null(), 0);
    }
}

pub(super) unsafe fn close_routes_window() {
    let hw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
    if !hw.is_null() && IsWindow(hw) != 0 {
        DestroyWindow(hw);
    }
}

unsafe extern "system" fn routes_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

            G_ROUTES_SCROLL.store(0, Ordering::Release);
            for slot in 0..ROUTES_VISIBLE_ROWS {
                let y0 = ROUTES_ROW_TOP_BASE + (slot as i32) * ROUTES_ROW_STRIDE_BASE;
                let h_chk = create_child(
                    hwnd,
                    "BUTTON",
                    "",
                    BS_OWNERDRAW | WS_TABSTOP,
                    s(26),
                    s(y0 + 8),
                    s(24),
                    s(24),
                    ID_ROUTES_CHK_BASE + slot as u16,
                    f_bold,
                );
                let h_cmb = create_child(
                    hwnd,
                    "COMBOBOX",
                    "",
                    CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                    s(374),
                    s(y0 + 8),
                    s(138),
                    s(140),
                    ID_ROUTES_CMB_BASE + slot as u16,
                    f_ui,
                );
                for item in ["LAN", "Cloud QR", "Tuya Dev", "BLE"] {
                    let w = to_wide(item);
                    SendMessageW(h_cmb, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
                }
                G_ROUTES_CHK[slot].store(h_chk as usize, Ordering::Release);
                G_ROUTES_CMB[slot].store(h_cmb as usize, Ordering::Release);
            }

            let h_up = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(490), s(62), s(32), s(126), ID_ROUTES_BTN_UP, f_bold);
            let h_dn = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(490), s(196), s(32), s(126), ID_ROUTES_BTN_DN, f_bold);
            G_ROUTES_UP.store(h_up as usize, Ordering::Release);
            G_ROUTES_DN.store(h_dn as usize, Ordering::Release);

            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(18), s(342), s(178), s(30), ID_ROUTES_BTN_CLEAR, f_bold);
            let _ = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(414), s(342), s(108), s(30), ID_ROUTES_BTN_CLOSE, f_bold);

            sync_routes_window_controls(hwnd);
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

            let snap = UI.with(|c| {
                let g = c.borrow();
                let st = g.as_ref()?;
                let grp = st.active_group_indices().unwrap_or_default();
                let group_via_lbl = match st.cfg.transport.as_str() {
                    "lan" => "LAN",
                    "qr" => "Cloud QR",
                    "dev" => "Tuya Dev",
                    "ble" => "BLE",
                    _ => "Auto",
                }
                .to_string();
                let rows: Vec<(String, String, bool)> = grp
                    .iter()
                    .filter_map(|&idx| {
                        let b = st.cfg.bulbs.get(idx)?;
                        let has_ov = !BulbEntry::normalize_via_override(&b.group_via_override).is_empty();
                        let vias = st.cfg.bulb_supported_vias_label(idx);
                        Some((b.name.clone(), vias, has_ov))
                    })
                    .collect();
                Some((group_via_lbl, rows))
            });

            if let Some((group_via_lbl, rows)) = snap {
                G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
                draw_text(
                    hdc,
                    "GROUP CONTROL — OPTIONAL PER-BULB VIA OVERRIDE",
                    RECT { left: s(18), top: s(12), right: cr.right - s(18), bottom: s(32) },
                    col_blue(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                let sub = format!(
                    "Check [ ] to force an individual Via; unchecked bulbs follow Group Via ({group_via_lbl})."
                );
                draw_text(
                    hdc,
                    &sub,
                    RECT { left: s(18), top: s(34), right: cr.right - s(18), bottom: s(54) },
                    col_muted(),
                    f_ui,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                let scroll = G_ROUTES_SCROLL.load(Ordering::Acquire);
                let has_scroll = rows.len() > ROUTES_VISIBLE_ROWS;
                let row_right = if has_scroll { s(482) } else { cr.right - s(18) };
                let text_right = if has_scroll { s(336) } else { s(366) };

                for slot in 0..ROUTES_VISIBLE_ROWS {
                    let Some((name, vias, has_ov)) = rows.get(scroll + slot) else {
                        break;
                    };
                    let y0 = s(ROUTES_ROW_TOP_BASE + (slot as i32) * ROUTES_ROW_STRIDE_BASE);
                    let y1 = y0 + s(ROUTES_ROW_HEIGHT_BASE);
                    let row_bg = if *has_ov { col_row_sel_bg() } else { col_card() };
                    let row_border = if *has_ov { col_blue() } else { col_border() };
                    draw_round_box(
                        hdc,
                        RECT { left: s(18), top: y0, right: row_right, bottom: y1 },
                        row_bg,
                        row_border,
                        s(7),
                    );
                    G_AUDIT_DRAW_BG.store(row_bg, Ordering::Relaxed);
                    draw_text(
                        hdc,
                        name,
                        RECT { left: s(58), top: y0 + s(3), right: text_right, bottom: y0 + s(21) },
                        col_text(),
                        f_bold,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    let hint = if *has_ov {
                        format!("Individual Via ON  •  Supports: {vias}")
                    } else {
                        format!("Follows Group ({group_via_lbl})  •  Supports: {vias}")
                    };
                    draw_text(
                        hdc,
                        &hint,
                        RECT { left: s(58), top: y0 + s(21), right: text_right, bottom: y0 + s(37) },
                        if *has_ov { col_green() } else { col_muted() },
                        f_ui,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                }
                G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            }

            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Acquire) as LRESULT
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

            if code == 1 && (ID_ROUTES_CMB_BASE..=ID_ROUTES_CMB_END).contains(&id) {
                let slot = (id - ID_ROUTES_CMB_BASE) as usize;
                let h_cmb = G_ROUTES_CMB[slot].load(Ordering::Acquire) as HWND;
                let sel = SendMessageW(h_cmb, CB_GETCURSEL, 0, 0);
                let chosen = route_code_for_combo_index(sel);
                let scroll = G_ROUTES_SCROLL.load(Ordering::Acquire);
                let log_upd = UI.with(|c| {
                    let mut g = c.borrow_mut();
                    let st = g.as_mut()?;
                    let grp = st.active_group_indices()?;
                    let bulb_idx = *grp.get(scroll + slot)?;
                    let b = st.cfg.bulbs.get_mut(bulb_idx)?;
                    if !BulbEntry::normalize_via_override(&b.group_via_override).is_empty() {
                        b.group_via_override = chosen.to_string();
                        let bname = b.name.clone();
                        maybe_save_config(&st.cfg);
                        return Some(st.push_log(format!(
                            "Group Route for '{bname}' set to [{}].",
                            chosen.to_ascii_uppercase()
                        )));
                    }
                    None
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                sync_routes_window_controls(hwnd);
                refresh_main_after_route_change();
                return 0;
            }

            if code == BN_CLICKED {
                match id {
                    ID_ROUTES_CHK_BASE..=ID_ROUTES_CHK_END => {
                        let slot = (id - ID_ROUTES_CHK_BASE) as usize;
                        let scroll = G_ROUTES_SCROLL.load(Ordering::Acquire);
                        let log_upd = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            let grp = st.active_group_indices()?;
                            let bulb_idx = *grp.get(scroll + slot)?;
                            let currently_on = st
                                .cfg
                                .bulbs
                                .get(bulb_idx)
                                .is_some_and(|b| !BulbEntry::normalize_via_override(&b.group_via_override).is_empty());
                            let new_ov = if currently_on {
                                String::new()
                            } else {
                                smart_default_override_for_bulb(&st.cfg, bulb_idx).to_string()
                            };
                            let bname = {
                                let b = st.cfg.bulbs.get_mut(bulb_idx)?;
                                b.group_via_override = new_ov.clone();
                                b.name.clone()
                            };
                            maybe_save_config(&st.cfg);
                            let msg = if new_ov.is_empty() {
                                format!("Group Route for '{bname}': individual Via OFF (follows Group Via).")
                            } else {
                                format!(
                                    "Group Route for '{bname}': individual Via ON -> [{}].",
                                    new_ov.to_ascii_uppercase()
                                )
                            };
                            Some(st.push_log(msg))
                        });
                        if let Some((hl, txt)) = log_upd {
                            sync_log_control(hl, &txt);
                        }
                        sync_routes_window_controls(hwnd);
                        refresh_main_after_route_change();
                    }
                    ID_ROUTES_BTN_UP => {
                        let cur = G_ROUTES_SCROLL.load(Ordering::Acquire);
                        if cur > 0 {
                            G_ROUTES_SCROLL.store(cur - 1, Ordering::Release);
                            sync_routes_window_controls(hwnd);
                        }
                    }
                    ID_ROUTES_BTN_DN => {
                        let cur = G_ROUTES_SCROLL.load(Ordering::Acquire);
                        G_ROUTES_SCROLL.store(cur + 1, Ordering::Release);
                        sync_routes_window_controls(hwnd);
                    }
                    ID_ROUTES_BTN_CLEAR => {
                        let log_upd = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            let grp = st.active_group_indices()?;
                            let mut cleared = 0usize;
                            for idx in grp {
                                if let Some(b) = st.cfg.bulbs.get_mut(idx) {
                                    if !b.group_via_override.is_empty() {
                                        b.group_via_override.clear();
                                        cleared += 1;
                                    }
                                }
                            }
                            if cleared > 0 {
                                maybe_save_config(&st.cfg);
                                Some(st.push_log(format!(
                                    "Cleared {cleared} per-bulb Via override(s); all group bulbs now follow Group Via."
                                )))
                            } else {
                                None
                            }
                        });
                        if let Some((hl, txt)) = log_upd {
                            sync_log_control(hl, &txt);
                        }
                        sync_routes_window_controls(hwnd);
                        refresh_main_after_route_change();
                    }
                    ID_ROUTES_BTN_CLOSE => {
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            restore_parent_focus(G_MAIN_HWND.load(Ordering::Acquire) as HWND);
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_ROUTES_HWND.store(0, Ordering::Release);
            G_ROUTES_UP.store(0, Ordering::Release);
            G_ROUTES_DN.store(0, Ordering::Release);
            for slot in 0..ROUTES_VISIBLE_ROWS {
                G_ROUTES_CHK[slot].store(0, Ordering::Release);
                G_ROUTES_CMB[slot].store(0, Ordering::Release);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_routes_window(owner: HWND) {
    let has_group = UI.with(|c| {
        c.borrow()
            .as_ref()
            .and_then(|s| s.active_group_indices())
            .is_some()
    });
    if !has_group {
        return;
    }
    let existing = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        sync_routes_window_controls(existing);
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbRoutesWinClass");
    if !G_ROUTES_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(routes_wnd_proc),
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
            G_ROUTES_REG.store(true, Ordering::Release);
        }
    }
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: sc(540, p), bottom: sc(388, p) };
    let _ = AdjustWindowRectEx(&mut rc, style, 0, 0);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 2;

    let title = to_wide("Group Control — Per-Bulb Via Override");
    let real_owner = resolve_main_owner(owner);
    let hw = CreateWindowExW(
        0,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x.max(wa.left),
        y.max(wa.top),
        w,
        h,
        real_owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        G_ROUTES_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
