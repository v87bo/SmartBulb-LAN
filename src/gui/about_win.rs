use super::*;

pub(super) const APP_REPO_URL: &str = "https://github.com/Jaefferson/smartbulb-lan";
pub(super) const APP_DONATE_URL: &str = "https://github.com/sponsors/Jaefferson";

pub(super) const ID_ABOUT_BTN_DONATE: u16 = 360;
pub(super) const ID_ABOUT_BTN_GITHUB: u16 = 361;
pub(super) const ID_ABOUT_BTN_CFG_DIR: u16 = 362;
pub(super) const ID_ABOUT_BTN_CREDITS: u16 = 363;

unsafe extern "system" fn about_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;

            let h_don = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(272), s(258), s(36), ID_ABOUT_BTN_DONATE, f_bold);
            let h_git = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(286), s(272), s(258), s(36), ID_ABOUT_BTN_GITHUB, f_bold);
            let h_cfg = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(20), s(316), s(258), s(34), ID_ABOUT_BTN_CFG_DIR, f_bold);
            let h_crd = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(286), s(316), s(258), s(34), ID_ABOUT_BTN_CREDITS, f_bold);

            let h_tip = create_tooltip_window(hwnd, p);
            if !h_tip.is_null() {
                add_tooltip(h_tip, hwnd, h_don, "Open GitHub Sponsors page in your browser to optionally support ongoing open-source development.");
                add_tooltip(h_tip, hwnd, h_git, "Open the SmartBulb-LAN GitHub repository (source code, releases & issue tracker).");
                add_tooltip(h_tip, hwnd, h_cfg, "Open the local folder containing smartbulb_config.json in Windows Explorer.");
                add_tooltip(h_tip, hwnd, h_crd, "Open the Quick Guide with full MIT license & open-source dependency credits.");
            }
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
            let rad = s(10);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;
            let f_mono = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;

            // Card 1: Program Identity & Details
            let card1 = RECT { left: s(16), top: s(14), right: cr.right - s(16), bottom: s(184) };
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
                "100% Free & Open-Source (MIT License) | Zero telemetry | Zero bundled keys",
                RECT { left: s(28), top: s(44), right: cr.right - s(28), bottom: s(64) },
                col_text(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                "Author & Maintainer: Jaefferson | AI-Assisted Dev: Antigravity (Google DeepMind)",
                RECT { left: s(28), top: s(70), right: cr.right - s(28), bottom: s(90) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                "Transports: Local LAN (v3.3-v3.5) | BYOK Tuya Dev (TLS 1.3/1.2) | BYOC QR | BLE",
                RECT { left: s(28), top: s(92), right: cr.right - s(28), bottom: s(112) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                "Security: Windows DPAPI secrets | OS CSPRNG | Constant-time MAC | Zeroized keys",
                RECT { left: s(28), top: s(114), right: cr.right - s(28), bottom: s(134) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            let cfg_str = if G_AUDIT_MODE.load(Ordering::Relaxed) {
                "Config: smartbulb_config.json (local portable)".to_string()
            } else {
                format!("Config: {}", config_path().display())
            };
            draw_text(
                hdc,
                &cfg_str,
                RECT { left: s(28), top: s(138), right: cr.right - s(28), bottom: s(158) },
                col_text(),
                f_mono,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let scale_str = format!("Display Scale: {}% (Per-Monitor DPI v2)  |  Copyright (c) 2026 Jaefferson", p);
            draw_text(
                hdc,
                &scale_str,
                RECT { left: s(28), top: s(159), right: cr.right - s(28), bottom: s(179) },
                col_muted(),
                f_ui,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );

            // Card 2: Optional Support / Donation
            let card2 = RECT { left: s(16), top: s(192), right: cr.right - s(16), bottom: s(262) };
            draw_round_box(hdc, card2, col_card(), col_border(), rad);
            draw_text(
                hdc,
                "SUPPORT THIS OPEN-SOURCE PROJECT (OPTIONAL)",
                RECT { left: s(28), top: s(198), right: cr.right - s(28), bottom: s(218) },
                col_amber(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                "SmartBulb-LAN is free forever under MIT. If it makes your smart lights faster & more private, feel free to star on GitHub or sponsor development:",
                RECT { left: s(28), top: s(219), right: cr.right - s(28), bottom: s(258) },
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
            if code == BN_CLICKED && !G_AUDIT_MODE.load(Ordering::Relaxed) {
                match id {
                    ID_ABOUT_BTN_DONATE => shell_open_target(hwnd, APP_DONATE_URL),
                    ID_ABOUT_BTN_GITHUB => shell_open_target(hwnd, APP_REPO_URL),
                    ID_ABOUT_BTN_CFG_DIR => {
                        let p = config_path();
                        let dir = p
                            .parent()
                            .filter(|d| !d.as_os_str().is_empty())
                            .map(|d| d.to_string_lossy().into_owned())
                            .unwrap_or_else(|| ".".to_string());
                        shell_open_target(hwnd, &dir);
                    }
                    ID_ABOUT_BTN_CREDITS => open_help_window(hwnd),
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
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: sc(564, p), bottom: sc(368, p) };
    let _ = AdjustWindowRectEx(&mut rc, style, 0, 0);
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 2;

    let title = to_wide("About SmartBulb-LAN & Support");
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
        G_ABOUT_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
