use super::*;

pub(super) const APP_REPO_URL: &str = "https://github.com/v87bo/SmartBulb-LAN";
pub(super) const APP_SPONSOR_URL: &str = "https://github.com/sponsors/v87bo";

pub(super) const ID_ABOUT_BTN_DONATE: u16 = 360;
pub(super) const ID_ABOUT_BTN_GITHUB: u16 = 361;
pub(super) const ID_ABOUT_BTN_CFG_DIR: u16 = 362;
pub(super) const ID_ABOUT_BTN_SAVE_LOG: u16 = 363;
pub(super) const ID_ABOUT_COMBO_LANG: u16 = 364;
pub(super) const ID_ABOUT_BTN_HOTKEYS: u16 = 365;
pub(super) const ID_ABOUT_BTN_STARTUP: u16 = 366;
pub(super) const ID_ABOUT_BTN_DIAG: u16 = 367;
pub(super) const ID_ABOUT_BTN_AI_AUTH: u16 = 368;

const ABOUT_BASE_W: i32 = 584;
const ABOUT_BASE_H: i32 = 492;

static G_ABOUT_LANG_COMBO: AtomicUsize = AtomicUsize::new(0);

pub(super) unsafe fn sync_about_lang_combo(hwnd: HWND) {
    let hc = G_ABOUT_LANG_COMBO.load(Ordering::Acquire) as HWND;
    if hc.is_null() || IsWindow(hc) == 0 {
        let _ = hwnd;
        return;
    }
    let cur_pref = UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|s| normalize_language(&s.cfg.language)))
            .unwrap_or("auto")
    });
    SendMessageW(hc, CB_RESETCONTENT, 0, 0);
    for item in [
        t(TextKey::AboutLangAuto),
        Lang::En.display_name(),
        Lang::PtBr.display_name(),
    ] {
        let w = to_wide(item);
        SendMessageW(hc, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    let idx = match cur_pref {
        "en" => 1,
        "pt-br" => 2,
        _ => 0,
    };
    SendMessageW(hc, CB_SETCURSEL, idx, 0);
}

unsafe extern "system" fn about_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

            // Card 2 controls: Language ComboBox + Redacted Diagnostics + Opt-in Global Hotkeys & Startup
            let h_lang = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(114),
                s(222),
                s(206),
                s(140),
                ID_ABOUT_COMBO_LANG,
                f_ui,
            );
            G_ABOUT_LANG_COMBO.store(h_lang as usize, Ordering::Release);
            sync_about_lang_combo(hwnd);

            let h_diag = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(330), s(220), s(224), s(30), ID_ABOUT_BTN_DIAG, f_bold);
            let h_hk = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(260), s(256), s(32), ID_ABOUT_BTN_HOTKEYS, f_bold);
            let h_st = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(298), s(260), s(256), s(32), ID_ABOUT_BTN_STARTUP, f_bold);
            let h_ai = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(298), s(526), s(30), ID_ABOUT_BTN_AI_AUTH, f_bold);

            // Bottom 2x2 action links
            let h_git = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(404), s(268), s(34), ID_ABOUT_BTN_GITHUB, f_bold);
            let h_rel = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(296), s(404), s(268), s(34), ID_ABOUT_BTN_DONATE, f_bold);
            let h_cfg = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(444), s(268), s(34), ID_ABOUT_BTN_CFG_DIR, f_bold);
            let h_sav = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(296), s(444), s(268), s(34), ID_ABOUT_BTN_SAVE_LOG, f_bold);

            let h_tip = create_tooltip_window(hwnd, p);
            if !h_tip.is_null() {
                add_tooltip(h_tip, hwnd, h_lang, "Switch UI language instantly (Auto detects Windows language; EN or PT-BR). Auto-saved.");
                add_tooltip(h_tip, hwnd, h_diag, "Copy Markdown diagnostics for bug reports (automatically scrubs all IPs, MACs, Device IDs, Local Keys & tokens).");
                add_tooltip(h_tip, hwnd, h_hk, "Opt-in global Windows hotkeys (default OFF): Ctrl+Alt+L toggles power; tap or hold Ctrl+Alt+Up/Down to smoothly ramp brightness even inside games.");
                add_tooltip(h_tip, hwnd, h_st, "Opt-in Start with Windows via standard Startup\\SmartBulb-LAN.lnk (--tray). Zero Windows Registry writes!");
                add_tooltip(h_tip, hwnd, h_ai, "Authorize local AI / MCP access via capture-shielded 2FA code (zero disk files, 5-attempt lockout, instant Revoke).");
                add_tooltip(h_tip, hwnd, h_git, "Open the SmartBulb-LAN GitHub repository (source code, architecture & issue tracker).");
                add_tooltip(h_tip, hwnd, h_rel, "Support SmartBulb-LAN: GitHub Sponsors (github.com/sponsors/v87bo), Ko-fi (ko-fi.com/v87bo), PayPal or Pix (v87bo@proton.me).");
                add_tooltip(h_tip, hwnd, h_cfg, "Open the local folder containing smartbulb_config.json in Windows Explorer.");
                add_tooltip(h_tip, hwnd, h_sav, "Save a complete, automatically redacted bug report (.txt) with environment, last 250 logs & Flight Recorder spans.");
            }
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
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
            let rad = s(10);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;
            let f_mono = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;

            // Card 1: Program Identity & Details (14..186)
            let card1 = RECT { left: s(16), top: s(14), right: cr.right - s(16), bottom: s(186) };
            draw_round_box(hdc, card1, col_card(), col_border(), rad);
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);

            let ver_hdr = format!(
                "SmartBulb-LAN v{}  (Windows {} - Native Rust Win32)",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::ARCH
            );
            draw_text(hdc, &ver_hdr, RECT { left: s(28), top: s(22), right: cr.right - s(28), bottom: s(44) }, col_green(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            draw_text(
                hdc,
                t(TextKey::AboutFreeBanner),
                RECT { left: s(28), top: s(44), right: cr.right - s(28), bottom: s(64) },
                col_text(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                hdc,
                t(TextKey::AboutAuthorLine),
                RECT { left: s(28), top: s(68), right: cr.right - s(28), bottom: s(88) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                hdc,
                t(TextKey::AboutTransportsLine),
                RECT { left: s(28), top: s(90), right: cr.right - s(28), bottom: s(110) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                hdc,
                t(TextKey::AboutSecurityLine),
                RECT { left: s(28), top: s(112), right: cr.right - s(28), bottom: s(132) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let cfg_str = if G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) {
                "Config: smartbulb_config.json (local portable)".to_string()
            } else {
                format!("Config: {}", config_path().display())
            };
            draw_text(
                hdc,
                &cfg_str,
                RECT { left: s(28), top: s(136), right: cr.right - s(28), bottom: s(156) },
                col_text(),
                f_mono,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let scale_str = format!(
                "{} {}%  ·  © 2026 Jaefferson Queiroz",
                t(TextKey::AboutDisplayScalePrefix),
                p
            );
            draw_text(
                hdc,
                &scale_str,
                RECT { left: s(28), top: s(158), right: cr.right - s(28), bottom: s(178) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            // Card 2: Preferences & Zero-Bloat Opt-In Tools (194..394)
            let card2 = RECT { left: s(16), top: s(194), right: cr.right - s(16), bottom: s(394) };
            draw_round_box(hdc, card2, col_card(), col_border(), rad);
            draw_text(
                hdc,
                t(TextKey::AboutCardPrefs),
                RECT { left: s(28), top: s(200), right: cr.right - s(28), bottom: s(219) },
                col_amber(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                hdc,
                t(TextKey::AboutLblLang),
                RECT { left: s(28), top: s(223), right: s(110), bottom: s(247) },
                col_text(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                t(TextKey::AboutShortcutsHint),
                RECT { left: s(28), top: s(336), right: cr.right - s(28), bottom: s(388) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_WORDBREAK,
            );

            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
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
            if code == CBN_SELCHANGE && id == ID_ABOUT_COMBO_LANG {
                let hc = G_ABOUT_LANG_COMBO.load(Ordering::Acquire) as HWND;
                let sel = SendMessageW(hc, CB_GETCURSEL, 0, 0);
                let pref = match sel {
                    1 => "en",
                    2 => "pt-br",
                    _ => "auto",
                };
                let active = i18n::set_active_lang_from_config(pref);
                let log_upd = UI.with(|c| {
                    let mut g = c.borrow_mut();
                    let st = g.as_mut()?;
                    st.cfg.language = pref.to_string();
                    maybe_save_config(&st.cfg);
                    Some(st.push_log(format!(
                        "Language switched to '{}' (active: {}, auto-saved).",
                        pref,
                        active.display_name()
                    )))
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                refresh_all_windows_language();
                return 0;
            }
            if code == BN_CLICKED {
                match id {
                    ID_ABOUT_BTN_HOTKEYS => {
                        let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                        let upd = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            st.cfg.global_hotkeys = !st.cfg.global_hotkeys;
                            let now_on = st.cfg.global_hotkeys;
                            maybe_save_config(&st.cfg);
                            Some(now_on)
                        });
                        if let Some(now_on) = upd {
                            let reg_ok = sync_global_hotkeys(main_hw, now_on);
                            let msg = if now_on {
                                if reg_ok || G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) {
                                    "Global hotkeys enabled (Ctrl+Alt+L toggle power, Ctrl+Alt+Up/Down brightness ±15%).".to_string()
                                } else {
                                    "Global hotkeys requested, but another Windows app already claimed Ctrl+Alt+L / Up / Down.".to_string()
                                }
                            } else {
                                "Global hotkeys disabled and unregistered cleanly.".to_string()
                            };
                            let log_upd = UI.with(|c| c.borrow_mut().as_mut().map(|s| s.push_log(msg)));
                            if let Some((hl, txt)) = log_upd {
                                sync_log_control(hl, &txt);
                            }
                            invalidate_with_children(hwnd);
                        }
                    }
                    ID_ABOUT_BTN_STARTUP => {
                        if !G_AUDIT_MODE.load(Ordering::Relaxed) && !G_DEMO_MODE.load(Ordering::Relaxed) {
                            let want_on = !is_start_with_windows_enabled();
                            let msg = match set_start_with_windows(want_on) {
                                Ok(true) => "Start with Windows enabled: created Startup\\SmartBulb-LAN.lnk (--tray, zero Registry writes).".to_string(),
                                Ok(false) => "Start with Windows disabled: removed Startup\\SmartBulb-LAN.lnk.".to_string(),
                                Err(e) => format!("Start with Windows error: {e}"),
                            };
                            let log_upd = UI.with(|c| c.borrow_mut().as_mut().map(|s| s.push_log(msg)));
                            if let Some((hl, txt)) = log_upd {
                                sync_log_control(hl, &txt);
                            }
                            invalidate_with_children(hwnd);
                        }
                    }
                    ID_ABOUT_BTN_DIAG => {
                        if !G_AUDIT_MODE.load(Ordering::Relaxed) {
                            let _ = copy_redacted_diagnostics(hwnd);
                        }
                    }
                    ID_ABOUT_BTN_AI_AUTH => {
                        open_ai_auth_window(hwnd, None, None);
                    }
                    ID_ABOUT_BTN_DONATE if !G_AUDIT_MODE.load(Ordering::Relaxed) => {
                        shell_open_target(hwnd, APP_SPONSOR_URL);
                    }
                    ID_ABOUT_BTN_GITHUB if !G_AUDIT_MODE.load(Ordering::Relaxed) => {
                        shell_open_target(hwnd, APP_REPO_URL);
                    }
                    ID_ABOUT_BTN_CFG_DIR if !G_AUDIT_MODE.load(Ordering::Relaxed) => {
                        let p = config_path();
                        let dir = p
                            .parent()
                            .filter(|d| !d.as_os_str().is_empty())
                            .map(|d| d.to_string_lossy().into_owned())
                            .unwrap_or_else(|| ".".to_string());
                        shell_open_target(hwnd, &dir);
                    }
                    ID_ABOUT_BTN_SAVE_LOG if !G_AUDIT_MODE.load(Ordering::Relaxed) => {
                        let _ = save_redacted_bug_report(hwnd);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_ABOUT_LANG_COMBO.store(0, Ordering::Release);
            G_ABOUT_HWND.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_about_window(owner: HWND) {
    let existing = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbAboutWinClass");
    if !G_ABOUT_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(about_wnd_proc),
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
            G_ABOUT_REG.store(true, Ordering::Release);
        }
    }
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let (x, y, w, h) = subwindow_centered_rect(real_owner, ABOUT_BASE_W, ABOUT_BASE_H, style);
    let title = to_wide(t(TextKey::AboutWinTitle));
    let hw = CreateWindowExW(
        0,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        real_owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        G_ABOUT_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
