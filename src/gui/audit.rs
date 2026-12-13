use super::*;

// =========================================================================
// OPT-IN STRUCTURED UI SELF-AUDIT (`SmartBulbLAN.exe --ui-audit [out.json]`)
// Screenshot-free semantic UI tree + real GDI DT_CALCRECT overflow checks
// + interactive in-memory control tests (zero network, zero disk mutation).
// =========================================================================

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct AuditTextMetric {
    source: String,
    text: String,
    rect: [i32; 4],
    avail_w: i32,
    avail_h: i32,
    need_w: i32,
    need_h: i32,
    has_ellipsis: bool,
    multiline: bool,
    overflow_x: bool,
    overflow_y: bool,
    fg_hex: String,
    bg_hex: String,
    contrast_ratio: f64,
    low_contrast: bool,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditControl {
    id: u16,
    class: String,
    name: String,
    enabled: bool,
    rect: [i32; 4],
    nrect: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_text: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditOverlap {
    a_id: u16,
    a_class: String,
    b_id: u16,
    b_class: String,
    overlap_w: i32,
    overlap_h: i32,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditWindowReport {
    name: String,
    title: String,
    client_size: [i32; 2],
    ascii_wireframe: String,
    controls: Vec<AuditControl>,
    texts: Vec<AuditTextMetric>,
    overlaps: Vec<AuditOverlap>,
    clipped_controls: Vec<u16>,
    text_overflows: Vec<AuditTextMetric>,
    low_contrast_texts: Vec<AuditTextMetric>,
    unlabeled_buttons: Vec<u16>,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditInteraction {
    name: String,
    passed: bool,
    detail: String,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditSummary {
    windows: usize,
    total_controls: usize,
    total_texts: usize,
    overlaps: usize,
    clipped_controls: usize,
    text_overflows: usize,
    low_contrast: usize,
    unlabeled_buttons: usize,
    gdi_objects_delta: i32,
    user_objects_delta: i32,
    interactions_total: usize,
    interaction_failures: usize,
    total_issues: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
struct AuditReport {
    schema_version: u32,
    scale_pct: u32,
    summary: AuditSummary,
    windows: Vec<AuditWindowReport>,
    interactions: Vec<AuditInteraction>,
}

pub(super) fn is_sensitive_ctrl_id(id: u16) -> bool {
    matches!(
        id,
        ID_EDIT_LOCALKEY
            | ID_CLOUD_ACC_ID
            | ID_CLOUD_SECRET
            | ID_CLOUD_UID
            | ID_ADV_PWD
            | ID_ADV_TOK
            | ID_QR_CLIENT_ID
            | ID_QR_SCHEMA
            | ID_QR_USERCODE
            | ID_ENG_EDIT_INFO
    )
}

#[allow(clippy::field_reassign_with_default)]
pub(super) fn audit_demo_config() -> AppConfig {
    let mut cfg = AppConfig::default();
    cfg.device_name = "Desk Lamp".to_string();
    cfg.ip = "192.168.1.50".to_string();
    cfg.device_id = "eb00000000000000demo01".to_string();
    cfg.local_key = "0123456789abcdef".to_string();
    cfg.protocol_version = "3.5".to_string();
    cfg.transport = "lan".to_string();
    cfg.sync_transport = "auto".to_string();
    cfg.cloud_region = "us".to_string();
    cfg.cloud_access_id = "demo_access_id".to_string();
    cfg.cloud_access_secret = "demo_access_secret".to_string();
    cfg.cloud_uid = "demo_uid".to_string();
    cfg.ble_mac = "AA:BB:CC:DD:EE:FF".to_string();
    cfg.uuid = "demo_uuid_123456".to_string();
    cfg.wifi_ssid = "HomeWiFi_2.4G".to_string();
    cfg.wifi_password = "demo_wifi_password".to_string();
    cfg.wifi_token = "USdemoToken00".to_string();
    cfg.qr_client_id = "demo_client_id".to_string();
    cfg.qr_schema = "demo_schema".to_string();
    cfg.qr_user_code = "DEMO123".to_string();
    cfg.qr_app_scheme = "smartlife".to_string();
    cfg.profile.schema_source = "qr".to_string();
    cfg.profile.last_sync_source = "qr".to_string();
    cfg.profile.product_name = "Smart LED RGBCW 9W".to_string();
    cfg.profile.model = "A60-RGBCW".to_string();
    cfg.profile.product_key = "demo_pid_rgbcw".to_string();
    cfg.sync_active_to_bulbs();
    if let Some(b0) = cfg.bulbs.first_mut() {
        b0.cloud_sources = vec!["qr".to_string(), "dev".to_string()];
    }
    cfg.upsert_bulb(
        BulbEntry {
            name: "Living Room".to_string(),
            ip: "192.168.1.51".to_string(),
            device_id: "eb00000000000000demo02".to_string(),
            local_key: "fedcba9876543210".to_string(),
            protocol_version: "3.4".to_string(),
            profile: cfg.profile.clone(),
            profile_device_id: "eb00000000000000demo02".to_string(),
            cloud_sources: vec!["qr".to_string()],
            ..BulbEntry::default()
        },
        false,
    );
    cfg
}

fn wcag_relative_luminance(c: COLORREF) -> f64 {
    let (r, g, b) = colorref_to_rgb(c);
    let lin = |ch: u8| {
        let s = ch as f64 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Computes exact WCAG 2.1 contrast ratio (`1.0`..=`21.0`) between two Win32 `COLORREF` colors.
pub(super) fn wcag_contrast_ratio(fg: COLORREF, bg: COLORREF) -> f64 {
    let l1 = wcag_relative_luminance(fg);
    let l2 = wcag_relative_luminance(bg);
    let (bright, dark) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    ((bright + 0.05) / (dark + 0.05) * 100.0).round() / 100.0
}

fn format_colorref_hex(c: COLORREF) -> String {
    let (r, g, b) = colorref_to_rgb(c);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Projects all visible controls into a 2D spatial ASCII wireframe so layout structure can be
/// inspected at a glance without screenshots.
fn render_ascii_wireframe(cw: i32, ch: i32, controls: &[AuditControl]) -> String {
    const COLS: usize = 88;
    const ROWS: usize = 24;
    let mut grid = vec![vec![' '; COLS]; ROWS];
    grid[0].fill('=');
    grid[ROWS - 1].fill('=');
    for row in &mut grid {
        row[0] = '|';
        row[COLS - 1] = '|';
    }
    let w = cw.max(1) as usize;
    let h = ch.max(1) as usize;
    let map_x = |x: i32| -> usize { ((x.clamp(0, cw) as usize) * (COLS - 2)) / w + 1 };
    let map_y = |y: i32| -> usize { ((y.clamp(0, ch) as usize) * (ROWS - 2)) / h + 1 };

    for ctrl in controls {
        let c1 = map_x(ctrl.rect[0]).min(COLS - 2);
        let c2 = map_x(ctrl.rect[2]).max(c1).min(COLS - 2);
        let r1 = map_y(ctrl.rect[1]).min(ROWS - 2);
        let r2 = map_y(ctrl.rect[3]).max(r1).min(ROWS - 2);
        let mid_r = ((r1 + r2) / 2).clamp(1, ROWS - 2);
        let avail = c2.saturating_sub(c1) + 1;
        let raw_lbl = if !ctrl.name.is_empty() {
            ctrl.name.as_str()
        } else if ctrl.class.eq_ignore_ascii_case("ComboBox") {
            ctrl.selected_text.as_deref().unwrap_or("COMBO")
        } else if ctrl.class.eq_ignore_ascii_case("msctls_trackbar32") {
            "SLIDER"
        } else {
            "EDIT"
        };
        let tag = if avail >= 4 {
            let max_chars = avail.saturating_sub(2);
            let cut: String = raw_lbl.chars().take(max_chars).collect();
            format!("[{cut}]")
        } else {
            "#".to_string()
        };
        for (i, ch_val) in tag.chars().enumerate() {
            if c1 + i < COLS - 1 {
                grid[mid_r][c1 + i] = ch_val;
            }
        }
    }

    let mut out = String::with_capacity((COLS + 1) * ROWS);
    for row in grid {
        for ch_val in row {
            out.push(ch_val);
        }
        out.push('\n');
    }
    out
}

pub(super) unsafe fn audit_measure_draw_text(
    hdc: HDC,
    text: &str,
    wide: &[u16],
    r: RECT,
    flags: UINT,
    fg: COLORREF,
    bg: COLORREF,
) {
    let avail_w = (r.right - r.left).max(0);
    let avail_h = (r.bottom - r.top).max(0);
    let multiline = (flags & DT_WORDBREAK) != 0;
    let has_ellipsis = (flags & DT_END_ELLIPSIS) != 0;
    let calc_flags =
        (flags & !(DT_END_ELLIPSIS | DT_CENTER | DT_RIGHT | DT_VCENTER)) | DT_NOPREFIX | DT_CALCRECT;
    let mut calc = RECT {
        left: 0,
        top: 0,
        right: if multiline { avail_w } else { 0 },
        bottom: 0,
    };
    DrawTextW(hdc, wide.as_ptr(), -1, &mut calc, calc_flags);
    let need_w = (calc.right - calc.left).max(0);
    let need_h = (calc.bottom - calc.top).max(0);
    let ctrl_id = G_AUDIT_DRAW_CTRL_ID.load(Ordering::Relaxed);
    let (source, max_w) = if ctrl_id != 0 {
        // Owner-drawn rounded buttons have ~1px border per side.
        (format!("button:{ctrl_id}"), (avail_w - 2).max(0))
    } else {
        ("paint".to_string(), avail_w + 1)
    };
    let overflow_x = need_w > max_w;
    let overflow_y = need_h > avail_h + 2;
    let contrast_ratio = wcag_contrast_ratio(fg, bg);
    let low_contrast = contrast_ratio < 3.0;
    let preview = if text.chars().count() > 140 {
        let cut: String = text.chars().take(137).collect();
        format!("{cut}...")
    } else {
        text.to_string()
    };
    if let Ok(mut list) = audit_texts().lock() {
        list.push(AuditTextMetric {
            source,
            text: preview,
            rect: [r.left, r.top, r.right, r.bottom],
            avail_w,
            avail_h,
            need_w,
            need_h,
            has_ellipsis,
            multiline,
            overflow_x,
            overflow_y,
            fg_hex: format_colorref_hex(fg),
            bg_hex: format_colorref_hex(bg),
            contrast_ratio,
            low_contrast,
        });
    }
}

unsafe fn pump_messages() {
    let mut msg: MSG = std::mem::zeroed();
    let mut count = 0usize;
    while count < 512 && PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
        count += 1;
    }
}

unsafe fn read_window_text_raw(hwnd: HWND) -> String {
    read_edit_string_raw(hwnd)
}

unsafe fn read_window_class(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    from_wide_slice(&buf)
}

unsafe fn read_combo_items(hwnd: HWND) -> Vec<String> {
    let count = SendMessageW(hwnd, CB_GETCOUNT, 0, 0);
    if count <= 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..(count as usize) {
        let len = SendMessageW(hwnd, CB_GETLBTEXTLEN, i, 0);
        if !(0..=512).contains(&len) {
            continue;
        }
        let mut buf = vec![0u16; (len as usize) + 2];
        if SendMessageW(hwnd, CB_GETLBTEXT, i, buf.as_mut_ptr() as LPARAM) >= 0 {
            out.push(from_wide_slice(&buf));
        }
    }
    out
}

unsafe extern "system" fn audit_enum_child_proc(child: HWND, lparam: LPARAM) -> BOOL {
    let vec_ptr = lparam as *mut Vec<HWND>;
    if !vec_ptr.is_null() && IsWindowVisible(child) != 0 && GetDlgCtrlID(child) > 0 {
        (*vec_ptr).push(child);
    }
    1
}

static AUDIT_CAPTURE_DIR: OnceLock<Mutex<Option<std::path::PathBuf>>> = OnceLock::new();

fn audit_capture_dir() -> &'static Mutex<Option<std::path::PathBuf>> {
    AUDIT_CAPTURE_DIR.get_or_init(|| Mutex::new(None))
}

unsafe fn inspect_window(hwnd: HWND, win_name: &str, scale_pct: u32) -> AuditWindowReport {
    pump_messages();
    if let Ok(mut list) = audit_texts().lock() {
        list.clear();
    }
    G_AUDIT_DRAW_CTRL_ID.store(0, Ordering::Release);
    G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Release);
    G_AUDIT_COLLECT.store(true, Ordering::Release);
    RedrawWindow(
        hwnd,
        ptr::null(),
        ptr::null_mut(),
        RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
    );
    G_AUDIT_COLLECT.store(false, Ordering::Release);

    let mut texts: Vec<AuditTextMetric> = audit_texts()
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    let title = read_window_text_raw(hwnd);
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr);
    let cw = (cr.right - cr.left).max(0);
    let ch = (cr.bottom - cr.top).max(0);
    let mut origin = POINT { x: 0, y: 0 };
    ClientToScreen(hwnd, &mut origin);

    let mut child_hwnds: Vec<HWND> = Vec::new();
    EnumChildWindows(
        hwnd,
        Some(audit_enum_child_proc),
        (&mut child_hwnds as *mut Vec<HWND>) as LPARAM,
    );

    let mut controls: Vec<AuditControl> = Vec::with_capacity(child_hwnds.len());
    let mut unlabeled_buttons: Vec<u16> = Vec::new();
    let mut clipped_controls: Vec<u16> = Vec::new();

    let hdc = GetDC(hwnd);
    let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

    for child in child_hwnds {
        let id = GetDlgCtrlID(child) as u16;
        let class = read_window_class(child);
        let enabled = IsWindowEnabled(child) != 0;
        let mut wr = RECT::default();
        GetWindowRect(child, &mut wr);
        let rect = [
            wr.left - origin.x,
            wr.top - origin.y,
            wr.right - origin.x,
            wr.bottom - origin.y,
        ];
        if rect[0] < -1 || rect[1] < -1 || rect[2] > cw + 1 || rect[3] > ch + 1 {
            clipped_controls.push(id);
        }

        let mut name = String::new();
        let mut value: Option<String> = None;
        let mut items: Option<Vec<String>> = None;
        let mut selected_index: Option<i32> = None;
        let mut selected_text: Option<String> = None;

        if class.eq_ignore_ascii_case("Button") {
            name = read_window_text_raw(child);
            if name.trim().is_empty() {
                unlabeled_buttons.push(id);
            }
        } else if class.eq_ignore_ascii_case("Edit") || class.eq_ignore_ascii_case("RICHEDIT50W") {
            let raw = read_window_text_raw(child);
            let redacted = if is_sensitive_ctrl_id(id) {
                if raw.is_empty() {
                    String::new()
                } else {
                    "***".to_string()
                }
            } else if raw.chars().count() > 120 {
                let cut: String = raw.chars().take(117).collect();
                format!("{cut}...")
            } else {
                raw
            };
            value = Some(redacted);
        } else if class.eq_ignore_ascii_case("ComboBox") {
            let list = read_combo_items(child);
            let sel = SendMessageW(child, CB_GETCURSEL, 0, 0) as i32;
            if sel >= 0 {
                selected_text = list.get(sel as usize).cloned();
            }
            selected_index = Some(sel);
            // Measure every combobox item against the closed box's inner text width.
            if !hdc.is_null() && !f_ui.is_null() {
                let old_f = SelectObject(hdc, f_ui);
                let box_w = (rect[2] - rect[0]).max(0);
                let box_h = (rect[3] - rect[1]).max(0);
                let avail_w = (box_w - sc(22, scale_pct)).max(0);
                for it in &list {
                    let w = to_wide(it);
                    let mut calc = RECT::default();
                    DrawTextW(hdc, w.as_ptr(), -1, &mut calc, DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
                    let need_w = (calc.right - calc.left).max(0);
                    let need_h = (calc.bottom - calc.top).max(0);
                    let combo_cr = wcag_contrast_ratio(col_text(), col_input_bg());
                    texts.push(AuditTextMetric {
                        source: format!("combobox:{id}"),
                        text: it.clone(),
                        rect,
                        avail_w,
                        avail_h: box_h,
                        need_w,
                        need_h,
                        has_ellipsis: false,
                        multiline: false,
                        overflow_x: need_w > avail_w + 1,
                        overflow_y: need_h > box_h + 2,
                        fg_hex: format_colorref_hex(col_text()),
                        bg_hex: format_colorref_hex(col_input_bg()),
                        contrast_ratio: combo_cr,
                        low_contrast: combo_cr < 3.0,
                    });
                }
                SelectObject(hdc, old_f);
            }
            items = Some(list);
        } else if class.eq_ignore_ascii_case("msctls_trackbar32") {
            let pos = SendMessageW(child, TBM_GETPOS, 0, 0);
            value = Some(pos.to_string());
        } else {
            name = read_window_text_raw(child);
        }

        let fw = cw.max(1) as f64;
        let fh = ch.max(1) as f64;
        let rn = |v: f64| (v * 1000.0).round() / 1000.0;
        let nrect = [
            rn(rect[0] as f64 / fw),
            rn(rect[1] as f64 / fh),
            rn(rect[2] as f64 / fw),
            rn(rect[3] as f64 / fh),
        ];

        controls.push(AuditControl {
            id,
            class,
            name,
            enabled,
            rect,
            nrect,
            value,
            items,
            selected_index,
            selected_text,
        });
    }

    if !hdc.is_null() {
        ReleaseDC(hwnd, hdc);
    }

    if let Some(cap_dir) = audit_capture_dir().lock().ok().and_then(|g| g.clone()) {
        if cw > 0 && ch > 0 {
            // Give DWM ~80ms to composite freshly shown/moved child buttons before PrintWindow snapshot
            // (zero overhead during normal CI `--ui-audit` when `--capture-dir` is unset).
            thread::sleep(Duration::from_millis(80));
            pump_messages();
            let redact_rects: Vec<[i32; 4]> = controls
                .iter()
                .filter(|c| is_sensitive_ctrl_id(c.id))
                .map(|c| c.rect)
                .collect();
            if let Ok(bgra) = capture_window_bgra(hwnd, cw, ch, &redact_rects) {
                let png = encode_png_from_bgra(cw as u32, ch as u32, &bgra);
                let _ = std::fs::create_dir_all(&cap_dir);
                let _ = std::fs::write(cap_dir.join(format!("{win_name}.png")), &png);
            }
        }
    }

    // Pairwise control overlap detection (>1px overlap in both X and Y).
    let mut overlaps: Vec<AuditOverlap> = Vec::new();
    for i in 0..controls.len() {
        for j in (i + 1)..controls.len() {
            let a = &controls[i];
            let b = &controls[j];
            let ox = a.rect[2].min(b.rect[2]) - a.rect[0].max(b.rect[0]);
            let oy = a.rect[3].min(b.rect[3]) - a.rect[1].max(b.rect[1]);
            if ox > 1 && oy > 1 {
                overlaps.push(AuditOverlap {
                    a_id: a.id,
                    a_class: a.class.clone(),
                    b_id: b.id,
                    b_class: b.class.clone(),
                    overlap_w: ox,
                    overlap_h: oy,
                });
            }
        }
    }

    let text_overflows: Vec<AuditTextMetric> = texts
        .iter()
        .filter(|t| t.overflow_x || t.overflow_y)
        .cloned()
        .collect();
    let low_contrast_texts: Vec<AuditTextMetric> = texts
        .iter()
        .filter(|t| t.low_contrast)
        .cloned()
        .collect();
    let ascii_wireframe = render_ascii_wireframe(cw, ch, &controls);

    AuditWindowReport {
        name: win_name.to_string(),
        title,
        client_size: [cw, ch],
        ascii_wireframe,
        controls,
        texts,
        overlaps,
        clipped_controls,
        text_overflows,
        low_contrast_texts,
        unlabeled_buttons,
    }
}

pub(super) fn run_ui_audit(
    out_path: &std::path::Path,
    forced_scale: u32,
    capture_dir: Option<std::path::PathBuf>,
) -> i32 {
    G_AUDIT_MODE.store(true, Ordering::Release);
    if let Ok(mut g) = audit_capture_dir().lock() {
        *g = capture_dir;
    }
    i18n::set_active_lang(Lang::En);
    crate::energy::set_energy_audit_mode(true);
    let exit_code = unsafe {
        enable_best_dpi_awareness();
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
            dwICC: 0x0000_FFFF,
        };
        InitCommonControlsEx(&icc);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let (scale_pct, win_x, win_y, win_w, win_h) =
            compute_window_layout_for_scale(style, BASE_H, Some(forced_scale));
        G_SCALE_PCT.store(scale_pct, Ordering::Release);

        let hinst = GetModuleHandleW(ptr::null());
        let cls_name = to_wide("SmartBulbLanAuditWinClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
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
        if RegisterClassExW(&wc) == 0 {
            G_AUDIT_MODE.store(false, Ordering::Release);
            return 1;
        }

        let title = to_wide(&format!(
            "SmartBulb-LAN v{} — Local Wi-Fi, BYOK Cloud & BLE (Rust)",
            env!("CARGO_PKG_VERSION")
        ));
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            style,
            win_x,
            win_y,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            G_AUDIT_MODE.store(false, Ordering::Release);
            return 1;
        }
        G_MAIN_HWND.store(hwnd as usize, Ordering::Release);

        apply_window_theme_chrome(hwnd);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd);
        pump_messages();

        let mut windows: Vec<AuditWindowReport> = Vec::new();
        let mut interactions: Vec<AuditInteraction> = Vec::new();

        // 1. Inspect Main window on Tela 1 (Home Dashboard — expanded log & compact hidden-log states!)
        let home_rep = inspect_window(hwnd, "Main_Home", scale_pct);
        let expanded_h = home_rep.client_size[1];
        windows.push(home_rep);

        // Warm up cached icons/subwindow classes once, then snapshot baseline GDI & USER handle counts
        // to mathematically verify 0 kernel GDI/USER leaks across all subwindows and Dark <-> Light switches.
        let _ = ensure_tray_icons();
        let _ = get_app_icon_pair();
        let _ = ensure_richedit_loaded();
        let proc_h = GetCurrentProcess();
        let gdi_before = GetGuiResources(proc_h, GR_GDIOBJECTS) as i32;
        let user_before = GetGuiResources(proc_h, GR_USEROBJECTS) as i32;
        let mut gdi_mid = gdi_before;
        let mut user_mid = user_before;

        // Toggle Activity Log OFF -> verify compact height + hidden Edit + 0 layout issues, then restore!
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_TOGGLE_LOG as usize), 0);
        pump_messages();
        let compact_rep = inspect_window(hwnd, "Main_Home_Compact", scale_pct);
        let compact_h = compact_rep.client_size[1];
        let log_hidden_ok = UI.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|s| !s.cfg.show_log && s.h_log != 0 && IsWindowVisible(s.h_log as HWND) == 0)
        });
        windows.push(compact_rep);
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_TOGGLE_LOG as usize), 0);
        pump_messages();
        let mut rc_restored = RECT::default();
        GetClientRect(hwnd, &mut rc_restored);
        let restored_h = rc_restored.bottom - rc_restored.top;
        let log_restored_ok = UI.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|s| s.cfg.show_log && s.h_log != 0 && IsWindowVisible(s.h_log as HWND) != 0)
        });
        interactions.push(AuditInteraction {
            name: "toggle_log_panel_collapse_expand".to_string(),
            passed: log_hidden_ok && compact_h < expanded_h && log_restored_ok && restored_h == expanded_h,
            detail: format!("expanded_h={expanded_h}, compact_h={compact_h}, restored_h={restored_h}, hidden={log_hidden_ok}, restored={log_restored_ok}"),
        });

        // Toggle Live Sync OFF -> ON and verify persistence state & accessible label update cleanly
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_LIVE_SYNC as usize), 0);
        pump_messages();
        let ls_off = UI.with(|c| c.borrow().as_ref().is_some_and(|s| !s.cfg.live_sync));
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_LIVE_SYNC as usize), 0);
        pump_messages();
        let ls_on = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.live_sync));
        interactions.push(AuditInteraction {
            name: "toggle_live_sync_button".to_string(),
            passed: ls_off && ls_on,
            detail: format!("toggled_off={ls_off}, restored_on={ls_on}"),
        });

        // 1B. Navigate from Home -> Individual Bulb Control (Tela 2A) via Controls > button
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_ROW_OPEN_BASE as usize), 0);
        pump_messages();
        let entered_individual = UI.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|s| s.view == MainView::BulbControl && s.cfg.active_bulb_index == 0)
        });
        windows.push(inspect_window(hwnd, "Main_BulbControl", scale_pct));
        // Also audit the opt-in Advanced Raw DP drawer expanded (ensures zero overflow/overlap when opened), then collapse it back.
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_TOGGLE_RAW_DP as usize), 0);
        pump_messages();
        windows.push(inspect_window(hwnd, "Main_BulbControl_RawDpOpen", scale_pct));
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_TOGGLE_RAW_DP as usize), 0);
        pump_messages();

        // 2. Interactive tests on Tela 2A: Via / Sync / Proto dropdowns, sliders & capability gating
        let handles = UI.with(|c| {
            let g = c.borrow();
            let s = g.as_ref()?;
            Some((
                s.h_via,
                s.h_sync,
                s.h_proto,
                s.h_slider_bright,
                s.h_bright,
                s.h_slider_temp,
                s.h_temp,
                s.bright_ctrls.clone(),
                s.temp_ctrls.clone(),
                s.colour_ctrls.clone(),
                s.scene_ctrls.clone(),
                s.timer_ctrls.clone(),
            ))
        });

        if let Some((
            h_via,
            h_sync,
            h_proto,
            h_sbr,
            h_br,
            h_stp,
            h_tp,
            br_c,
            tp_c,
            col_c,
            scn_c,
            tmr_c,
        )) = handles
        {
            let expected_via = ["auto", "lan", "qr", "dev", "ble"];
            let mut via_ok = true;
            let mut via_detail = String::new();
            for (idx, exp) in expected_via.iter().enumerate() {
                SendMessageW(h_via as HWND, CB_SETCURSEL, idx, 0);
                SendMessageW(hwnd, WM_COMMAND, (1usize << 16) | (ID_COMBO_VIA as usize), h_via as LPARAM);
                let got = read_form_config().transport.clone();
                if got != *exp {
                    via_ok = false;
                    via_detail = format!("index {idx}: expected '{exp}', got '{got}'");
                    break;
                }
            }
            if via_ok {
                via_detail = "Cycled Auto/LAN/Cloud QR/Tuya Dev/BLE cleanly".to_string();
            }
            interactions.push(AuditInteraction {
                name: "combo_via_cycle".to_string(),
                passed: via_ok,
                detail: via_detail,
            });

            // Keep Via at "ble" (idx 4) while cycling Sync to verify full independence.
            let mut sync_ok = true;
            let mut sync_detail = String::new();
            for (idx, exp) in expected_via.iter().enumerate() {
                SendMessageW(h_sync as HWND, CB_SETCURSEL, idx, 0);
                SendMessageW(hwnd, WM_COMMAND, (1usize << 16) | (ID_COMBO_SYNC as usize), h_sync as LPARAM);
                let cfg_now = read_form_config();
                if cfg_now.sync_transport != *exp || cfg_now.transport != "ble" {
                    sync_ok = false;
                    sync_detail = format!(
                        "index {idx}: expected sync='{exp}' & via='ble', got sync='{}' & via='{}'",
                        cfg_now.sync_transport, cfg_now.transport
                    );
                    break;
                }
            }
            if sync_ok {
                sync_detail = "Cycled Sync Auto/LAN/Cloud QR/Tuya Dev/BLE independently of Via".to_string();
            }
            interactions.push(AuditInteraction {
                name: "combo_sync_cycle_independent".to_string(),
                passed: sync_ok,
                detail: sync_detail,
            });

            let expected_proto = ["auto", "3.5", "3.4", "3.3"];
            let mut proto_ok = true;
            let mut proto_detail = String::new();
            for (idx, exp) in expected_proto.iter().enumerate() {
                SendMessageW(h_proto as HWND, CB_SETCURSEL, idx, 0);
                SendMessageW(hwnd, WM_COMMAND, (1usize << 16) | (ID_COMBO_PROTO as usize), h_proto as LPARAM);
                let got = read_form_config().protocol_version.clone();
                if got != *exp {
                    proto_ok = false;
                    proto_detail = format!("index {idx}: expected '{exp}', got '{got}'");
                    break;
                }
            }
            if proto_ok {
                proto_detail = "Cycled Proto auto/3.5/3.4/3.3 cleanly".to_string();
            }
            interactions.push(AuditInteraction {
                name: "combo_proto_cycle".to_string(),
                passed: proto_ok,
                detail: proto_detail,
            });

            // Trackbar drag sync tests (TB_THUMBTRACK updates numeric edit without sending LAN/Cloud)
            SendMessageW(h_sbr as HWND, TBM_SETPOS, 1, 42);
            SendMessageW(hwnd, WM_HSCROLL, TB_THUMBTRACK as WPARAM, h_sbr as LPARAM);
            let br_txt = read_edit_string(h_br as HWND);
            interactions.push(AuditInteraction {
                name: "slider_bright_track".to_string(),
                passed: br_txt == "42",
                detail: format!("Moved Bright slider to 42 -> edit='{br_txt}'"),
            });

            SendMessageW(h_stp as HWND, TBM_SETPOS, 1, 77);
            SendMessageW(hwnd, WM_HSCROLL, TB_THUMBTRACK as WPARAM, h_stp as LPARAM);
            let tp_txt = read_edit_string(h_tp as HWND);
            interactions.push(AuditInteraction {
                name: "slider_temp_track".to_string(),
                passed: tp_txt == "77",
                detail: format!("Moved White Temp slider to 77 -> edit='{tp_txt}'"),
            });

            // Capability gating test (White-only dimmer disables RGB/CCT/Scene/Timer, then restore RGBCW)
            let white_only = DeviceProfile {
                has_white_bright: true,
                has_white_temp: false,
                has_colour: false,
                has_scene: false,
                has_countdown: false,
                ..DeviceProfile::default()
            };
            apply_profile_control_enables(&white_only, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
            let br_on = br_c.first().map(|&h| IsWindowEnabled(h as HWND) != 0).unwrap_or(false);
            let col_off = col_c.first().map(|&h| IsWindowEnabled(h as HWND) == 0).unwrap_or(false);
            let tp_off = tp_c.first().map(|&h| IsWindowEnabled(h as HWND) == 0).unwrap_or(false);
            let full_prof = DeviceProfile::default();
            apply_profile_control_enables(&full_prof, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
            let col_restored = col_c.first().map(|&h| IsWindowEnabled(h as HWND) != 0).unwrap_or(false);
            let gating_ok = br_on && col_off && tp_off && col_restored;
            interactions.push(AuditInteraction {
                name: "profile_capability_gating".to_string(),
                passed: gating_ok,
                detail: format!(
                    "white_only(bright={br_on}, color_disabled={col_off}, temp_disabled={tp_off}), restored={col_restored}"
                ),
            });

            // Return to Home, verify Via filtering (BLE=1, Tuya Dev=1, LAN=2, Auto=2), test inline Rename,
            // multi-select 2 bulbs, open Group Control (Tela 2B), and inspect Per-Bulb Via subwindow!
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_BACK_HOME as usize), 0);
            pump_messages();
            let back_home_1 = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.view == MainView::Home));

            // Currently Via is "ble" (only Desk Lamp has ble_mac -> 1 visible!)
            let ble_vis_cnt = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(0));
            // Switch Via to Tuya Dev (idx 3 -> only Desk Lamp has "dev" in cloud_sources -> 1 visible!)
            SendMessageW(h_via as HWND, CB_SETCURSEL, 3, 0);
            SendMessageW(hwnd, WM_COMMAND, (1usize << 16) | (ID_COMBO_VIA as usize), h_via as LPARAM);
            let dev_vis_cnt = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(0));
            // Switch Via to LAN (idx 1 -> both Desk Lamp and Living Room support LAN -> 2 visible!)
            SendMessageW(h_via as HWND, CB_SETCURSEL, 1, 0);
            SendMessageW(hwnd, WM_COMMAND, (1usize << 16) | (ID_COMBO_VIA as usize), h_via as LPARAM);
            let lan_vis_cnt = UI.with(|c| c.borrow().as_ref().map(|s| s.home_visible_indices().len()).unwrap_or(0));
            let via_filter_ok = ble_vis_cnt == 1 && dev_vis_cnt == 1 && lan_vis_cnt == 2;
            interactions.push(AuditInteraction {
                name: "home_via_transport_filtering".to_string(),
                passed: via_filter_ok,
                detail: format!("ble_visible={ble_vis_cnt}, dev_visible={dev_vis_cnt}, lan_visible={lan_vis_cnt}"),
            });

            // Inline rename test on Row 0: click Rename -> edit text -> commit -> verify -> restore
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_ROW_REN_BASE as usize), 0);
            pump_messages();
            let h_ren = UI.with(|c| c.borrow().as_ref().map(|s| s.h_home_rename_edit).unwrap_or(0));
            let ren_visible = h_ren != 0 && IsWindowVisible(h_ren as HWND) != 0;
            set_edit_string(h_ren, "Studio Lamp");
            commit_home_rename(hwnd, false);
            let ren_applied = read_form_config().bulbs.first().is_some_and(|b| b.name == "Studio Lamp");
            // Restore original demo name cleanly
            start_home_rename(hwnd, 0);
            set_edit_string(h_ren, "Desk Lamp");
            commit_home_rename(hwnd, false);
            let ren_restored = read_form_config().bulbs.first().is_some_and(|b| b.name == "Desk Lamp");

            // Select Bulb 1 (group button disabled until 2+, Remove Sel enabled while 1 < 2),
            // then select Bulb 2 (group button enabled, Remove Sel disabled when all selected) -> open Group Control!
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_ROW_SEL_BASE as usize), 0);
            let (grp_btn, rem_btn) = UI.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|s| (s.home_btn_group_open, s.home_btn_rem_sel))
                    .unwrap_or((0, 0))
            });
            let disabled_on_one = grp_btn != 0 && IsWindowEnabled(grp_btn as HWND) == 0;
            let rem_enabled_on_one = rem_btn != 0 && IsWindowEnabled(rem_btn as HWND) != 0;
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | ((ID_HOME_ROW_SEL_BASE + 1) as usize), 0);
            let enabled_on_two = grp_btn != 0 && IsWindowEnabled(grp_btn as HWND) != 0;
            let rem_disabled_on_all = rem_btn != 0 && IsWindowEnabled(rem_btn as HWND) == 0;
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_GROUP_OPEN as usize), 0);
            pump_messages();
            let in_group = UI.with(|c| {
                c.borrow()
                    .as_ref()
                    .is_some_and(|s| s.view == MainView::GroupControl(vec![0, 1]))
            });
            windows.push(inspect_window(hwnd, "Main_GroupControl", scale_pct));

            // Open Group Control Per-Bulb Via subwindow, toggle individual override on Bulb 0, inspect, and clear!
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_GROUP_ROUTES as usize), 0);
            pump_messages();
            let r_hw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
            let routes_opened = !r_hw.is_null() && IsWindow(r_hw) != 0;
            let mut routes_ok = false;
            let mut routes_detail = "GroupRoutes did not open".to_string();
            if routes_opened {
                SendMessageW(r_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ROUTES_CHK_BASE as usize), 0);
                pump_messages();
                let ov_on = UI.with(|c| {
                    c.borrow()
                        .as_ref()
                        .and_then(|s| s.cfg.bulbs.first())
                        .is_some_and(|b| !BulbEntry::normalize_via_override(&b.group_via_override).is_empty())
                });
                let ov_cnt = UI.with(|c| c.borrow().as_ref().map(|s| s.group_override_count()).unwrap_or(0));
                windows.push(inspect_window(r_hw, "GroupRoutes", scale_pct));
                SendMessageW(r_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ROUTES_BTN_CLEAR as usize), 0);
                pump_messages();
                let ov_cleared = UI.with(|c| c.borrow().as_ref().map(|s| s.group_override_count()).unwrap_or(99)) == 0;
                SendMessageW(r_hw, WM_CLOSE, 0, 0);
                pump_messages();
                routes_ok = ov_on && ov_cnt == 1 && ov_cleared;
                routes_detail = format!("opened={routes_opened}, toggled_on={ov_on}, count={ov_cnt}, cleared={ov_cleared}");
            }
            interactions.push(AuditInteraction {
                name: "group_per_bulb_via_override".to_string(),
                passed: routes_ok,
                detail: routes_detail,
            });

            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_BACK_HOME as usize), 0);
            pump_messages();
            let back_home_2 = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.view == MainView::Home));

            // Persistent System Tray Quick Control Flyout: individual, selected-group, and all-bulbs targeting!
            UI.with(|c| {
                if let Some(s) = c.borrow_mut().as_mut() {
                    s.selected_bulbs.clear();
                }
            });
            let fly_opened = open_tray_flyout(hwnd);
            pump_messages();
            let fly_hw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
            let mut tray_indiv_ok = false;
            let mut tray_sel_grp_ok = false;
            let mut tray_all_ok = false;
            let mut fly_ok = false;
            let mut fly_detail = "TrayFlyout did not open".to_string();
            if fly_opened && !fly_hw.is_null() && IsWindow(fly_hw) != 0 {
                // Check Bulb 0 -> flyout MUST stay open & target SingleIndex(0)
                SendMessageW(fly_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_FLY_ROW_CHK_BASE as usize), 0);
                pump_messages();
                let open_after_1 = IsWindow(fly_hw) != 0 && IsWindowVisible(fly_hw) != 0;
                let tgt_1 = flyout_effective_target().0 == DispatchTarget::SingleIndex(0);
                tray_indiv_ok = tgt_1
                    && UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.tray_target == TrayTargetMode::ActiveBulb));
                // Check Bulb 1 -> flyout MUST STILL stay open & target SelectedIndices([0, 1])!
                SendMessageW(fly_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | ((ID_FLY_ROW_CHK_BASE + 1) as usize), 0);
                pump_messages();
                let open_after_2 = IsWindow(fly_hw) != 0 && IsWindowVisible(fly_hw) != 0;
                let tgt_2 = flyout_effective_target().0 == DispatchTarget::SelectedIndices(vec![0, 1]);
                tray_sel_grp_ok = tgt_2
                    && UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.tray_target == TrayTargetMode::AllBulbs || s.tray_target == TrayTargetMode::SelectedGroup));
                // Inspect full TrayFlyout layout with 2 selected bulbs
                windows.push(inspect_window(fly_hw, "TrayFlyout", scale_pct));
                // Click All -> selects all visible bulbs and sets TrayTargetMode::AllBulbs
                SendMessageW(fly_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_FLY_BTN_SEL_ALL as usize), 0);
                pump_messages();
                tray_all_ok = UI.with(|c| {
                    c.borrow().as_ref().is_some_and(|s| {
                        s.tray_target == TrayTargetMode::AllBulbs
                            && s.effective_tray_target() == DispatchTarget::AllConfigured
                    })
                });
                // Click Clear -> stays open & clears selection back to ActiveBulb
                SendMessageW(fly_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_FLY_BTN_SEL_NONE as usize), 0);
                pump_messages();
                let open_after_clr = IsWindow(fly_hw) != 0 && IsWindowVisible(fly_hw) != 0;
                let clr_ok = UI.with(|c| {
                    c.borrow().as_ref().is_some_and(|s| {
                        s.selected_bulbs.is_empty() && s.tray_target == TrayTargetMode::ActiveBulb
                    })
                });
                close_tray_flyout();
                pump_messages();
                let fly_closed = G_FLYOUT_HWND.load(Ordering::Acquire) == 0;
                fly_ok = open_after_1 && tgt_1 && open_after_2 && tgt_2 && open_after_clr && clr_ok && fly_closed;
                fly_detail = format!(
                    "stay_open=({open_after_1},{open_after_2},{open_after_clr}), tgt=({tgt_1},{tgt_2}), clear={clr_ok}, closed={fly_closed}"
                );
            }
            interactions.push(AuditInteraction {
                name: "tray_individual_and_group_targeting".to_string(),
                passed: tray_indiv_ok && tray_sel_grp_ok && tray_all_ok,
                detail: format!("indiv={tray_indiv_ok}, selected_group={tray_sel_grp_ok}, all_bulbs={tray_all_ok}"),
            });
            interactions.push(AuditInteraction {
                name: "tray_flyout_persistent_multi_select".to_string(),
                passed: fly_ok,
                detail: fly_detail,
            });

            interactions.push(AuditInteraction {
                name: "dashboard_rename_individual_and_group_flow".to_string(),
                passed: entered_individual
                    && back_home_1
                    && ren_visible
                    && ren_applied
                    && ren_restored
                    && disabled_on_one
                    && rem_enabled_on_one
                    && enabled_on_two
                    && rem_disabled_on_all
                    && in_group
                    && back_home_2,
                detail: format!(
                    "ind={entered_individual}, back1={back_home_1}, ren=({ren_visible},{ren_applied},{ren_restored}), grp_gate=({disabled_on_one},{enabled_on_two}), rem_gate=({rem_enabled_on_one},{rem_disabled_on_all}), grp={in_group}, back2={back_home_2}"
                ),
            });
        }

        // 3. Subwindow lifecycle + full inspection: CloudSetup -> QrLogin -> PairBle -> HelpGuide -> AboutSupport
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_CLOUD as usize), 0);
        pump_messages();
        let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
        let cl_opened = !cl_hw.is_null() && IsWindow(cl_hw) != 0;
        let mut qr_ok = false;
        let mut qr_detail = "CloudSetup did not open".to_string();
        if cl_opened {
            // Test cycling all 7 official Tuya Developer regions + Endpoint Host live sync + simulated newly discovered subdomain
            let h_cl_reg = G_CL_REG.load(Ordering::Acquire) as HWND;
            let h_cl_ep = G_CL_ENDPOINT.load(Ordering::Acquire) as HWND;
            let mut reg_ok = !h_cl_reg.is_null() && !h_cl_ep.is_null();
            let mut reg_detail = String::new();
            if reg_ok {
                for (idx, info) in tuya_cloud::TUYA_REGIONS.iter().enumerate() {
                    SendMessageW(h_cl_reg, CB_SETCURSEL, idx, 0);
                    SendMessageW(cl_hw, WM_COMMAND, (1usize << 16) | (ID_CLOUD_REGION as usize), h_cl_reg as LPARAM);
                    let got = read_form_config().cloud_region.clone();
                    let ep_txt = read_edit_string(h_cl_ep);
                    if got != info.code || ep_txt != info.host {
                        reg_ok = false;
                        reg_detail = format!(
                            "index {idx}: expected '{}'/'{}', got '{got}'/'{ep_txt}'",
                            info.code, info.host
                        );
                        break;
                    }
                }
            }
            if reg_ok {
                // Simulate a brand-new discovered Tuya Data Center subdomain alongside built-in regions
                let mut sim: Vec<tuya_cloud::RegionProbeResult> = tuya_cloud::TUYA_REGIONS
                    .iter()
                    .map(|r| tuya_cloud::RegionProbeResult {
                        code: r.code.to_string(),
                        label: r.label.to_string(),
                        host: r.host.to_string(),
                        from_docs: true,
                        enabled: false,
                        device_count: None,
                        elapsed_ms: 240,
                        error_code: Some(28841107),
                        detail: "disabled".to_string(),
                    })
                    .collect();
                sim.push(tuya_cloud::RegionProbeResult {
                    code: "openapi-br.iotbing.com".to_string(),
                    label: "Brazil".to_string(),
                    host: "openapi-br.iotbing.com".to_string(),
                    from_docs: true,
                    enabled: true,
                    device_count: Some(2),
                    elapsed_ms: 95,
                    error_code: None,
                    detail: "ACTIVE (95ms, 2 device(s))".to_string(),
                });
                tuya_cloud::order_detected_regions(&mut sim);
                populate_cloud_region_combo(h_cl_reg, "openapi-br.iotbing.com", Some(&sim));
                let got_after = read_form_config().cloud_region.clone();
                let ep_after = read_edit_string(h_cl_ep);
                if got_after != "openapi-br.iotbing.com" || ep_after != "openapi-br.iotbing.com" {
                    reg_ok = false;
                    reg_detail = format!("dynamic host expected 'openapi-br.iotbing.com', got '{got_after}'/'{ep_after}'");
                } else {
                    reg_detail = "Cycled 7 regions + verified live Endpoint Host sync & newly discovered subdomain".to_string();
                }
            }
            interactions.push(AuditInteraction {
                name: "cloud_region_dropdown_and_detected_order".to_string(),
                passed: reg_ok,
                detail: reg_detail,
            });

            // Inspect CloudSetup with the realistic worst-case detected labels + live Endpoint Host field!
            windows.push(inspect_window(cl_hw, "CloudSetup", scale_pct));

            // Reset cached detection state cleanly after audit
            populate_cloud_region_combo(h_cl_reg, "us", None);
            if let Ok(mut det) = detected_regions_store().lock() {
                *det = None;
            }

            // Open QrLogin via CloudSetup's QR button
            SendMessageW(
                cl_hw,
                WM_COMMAND,
                ((BN_CLICKED as usize) << 16) | (ID_CLOUD_BTN_QR_WIN as usize),
                0,
            );
            pump_messages();
            let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
            let qr_opened = !qr_hw.is_null() && IsWindow(qr_hw) != 0;
            if qr_opened {
                windows.push(inspect_window(qr_hw, "QrLogin", scale_pct));
                SendMessageW(qr_hw, WM_CLOSE, 0, 0);
                pump_messages();
            }
            let qr_closed = G_QR_HWND.load(Ordering::Acquire) == 0;
            qr_ok = qr_opened && qr_closed;
            qr_detail = format!("opened={qr_opened}, closed_cleanly={qr_closed}");

            SendMessageW(cl_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        let cl_closed = G_CLOUD_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_cloud_setup".to_string(),
            passed: cl_opened && cl_closed,
            detail: format!("opened={cl_opened}, closed_cleanly={cl_closed}"),
        });
        interactions.push(AuditInteraction {
            name: "subwindow_qr_login".to_string(),
            passed: qr_ok,
            detail: qr_detail,
        });

        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_BLE as usize), 0);
        pump_messages();
        let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
        let adv_opened = !adv_hw.is_null() && IsWindow(adv_hw) != 0;
        if adv_opened {
            windows.push(inspect_window(adv_hw, "PairBle", scale_pct));
            SendMessageW(adv_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        let adv_closed = G_ADV_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_pair_ble".to_string(),
            passed: adv_opened && adv_closed,
            detail: format!("opened={adv_opened}, closed_cleanly={adv_closed}"),
        });

        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_HELP as usize), 0);
        pump_messages();
        let help_hw = G_HELP_HWND.load(Ordering::Acquire) as HWND;
        let help_opened = !help_hw.is_null() && IsWindow(help_hw) != 0;
        if help_opened {
            windows.push(inspect_window(help_hw, "HelpGuide", scale_pct));
            SendMessageW(help_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        let help_closed = G_HELP_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_help_guide".to_string(),
            passed: help_opened && help_closed,
            detail: format!("opened={help_opened}, closed_cleanly={help_closed}"),
        });

        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_ABOUT as usize), 0);
        pump_messages();
        let about_hw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
        let about_opened = !about_hw.is_null() && IsWindow(about_hw) != 0;
        let mut aiauth_ok = false;
        let mut aiauth_detail = "About window did not open".to_string();
        if about_opened {
            windows.push(inspect_window(about_hw, "AboutSupport", scale_pct));

            // Open AI 2FA Authorization dialog from About & Options and verify mandatory consent + mask!
            SendMessageW(about_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ABOUT_BTN_AI_AUTH as usize), 0);
            pump_messages();
            let ai_hw = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
            let ai_opened = !ai_hw.is_null() && IsWindow(ai_hw) != 0;
            if ai_opened {
                let h_act = GetDlgItem(ai_hw, ID_AIAUTH_BTN_ACTIVATE as i32);
                let act_initially_disabled = !h_act.is_null() && IsWindowEnabled(h_act) == 0;
                let initially_off = !ai_consent::is_active();
                windows.push(inspect_window(ai_hw, "AiAuth2FA_Dark", scale_pct));

                // Verify LAN-first default (Cloud opt-in starts unchecked!)
                let cloud_init_off = !ai_auth_allow_cloud_checked() && !ai_consent::allow_cloud();

                // Check terms checkbox -> Activate button becomes enabled
                SendMessageW(ai_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_AIAUTH_CHK_ACCEPT as usize), 0);
                pump_messages();
                let act_enabled_after_chk = !h_act.is_null() && IsWindowEnabled(h_act) != 0;

                // Activate -> session active in RAM, LAN-only by default & code starts MASKED (not revealed!)
                SendMessageW(ai_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_AIAUTH_BTN_ACTIVATE as usize), 0);
                pump_messages();
                let activated_masked =
                    ai_consent::is_active() && !ai_auth_code_revealed() && !ai_consent::allow_cloud();

                // Human clicks [Show Code], then an AI client authenticates -> must auto-hide code & show CONNECTED!
                SendMessageW(ai_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_AIAUTH_BTN_REVEAL as usize), 0);
                pump_messages();
                let revealed_ok = ai_auth_code_revealed();
                let owner_code = ai_consent::current_code_for_owner().unwrap_or_default();
                let verified_first = matches!(
                    ai_consent::verify_token_ct_with_pid(&owner_code, Some(4242)),
                    Ok((_, true, 1))
                );
                SendMessageW(hwnd, WM_APP_AI_CONNECTED, 4242, 1);
                pump_messages();
                let auto_hidden_on_connect =
                    verified_first && ai_consent::is_client_connected() && !ai_auth_code_revealed();
                windows.push(inspect_window(ai_hw, "AiAuth2FA_Connected", scale_pct));

                // Verify Option A permanent human-only lock on OTA/Unbind even in UNRESTRICTED
                let ota_locked = matches!(
                    ai_consent::authorize_action(
                        ai_consent::AiTier::Unrestricted,
                        "click",
                        Some(ID_CLOUD_BTN_UPDATE_FW),
                        "cloud"
                    ),
                    Err(("ERR_HUMAN_ONLY", _))
                );

                // Revoke -> session back to OFF cleanly
                SendMessageW(ai_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_AIAUTH_BTN_REVOKE as usize), 0);
                pump_messages();
                let revoked_ok =
                    !ai_consent::is_active() && !ai_consent::is_client_connected() && !ai_consent::allow_cloud();

                SendMessageW(ai_hw, WM_CLOSE, 0, 0);
                pump_messages();
                let ai_closed = G_AI_AUTH_HWND.load(Ordering::Acquire) == 0;
                aiauth_ok = ai_opened
                    && act_initially_disabled
                    && initially_off
                    && cloud_init_off
                    && act_enabled_after_chk
                    && activated_masked
                    && revealed_ok
                    && auto_hidden_on_connect
                    && ota_locked
                    && revoked_ok
                    && ai_closed;
                aiauth_detail = format!(
                    "opened={ai_opened}, init_dis={act_initially_disabled}, init_off={initially_off}, cloud_off={cloud_init_off}, en_after_chk={act_enabled_after_chk}, active_masked={activated_masked}, revealed={revealed_ok}, auto_hidden_on_connect={auto_hidden_on_connect}, ota_locked={ota_locked}, revoked={revoked_ok}, closed={ai_closed}"
                );
            }

            SendMessageW(about_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        let about_closed = G_ABOUT_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_about_support".to_string(),
            passed: about_opened && about_closed,
            detail: format!("opened={about_opened}, closed_cleanly={about_closed}"),
        });
        interactions.push(AuditInteraction {
            name: "ai_auth_2fa_consent_and_mask".to_string(),
            passed: aiauth_ok,
            detail: aiauth_detail,
        });

        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_CLOUD_TOOLS as usize), 0);
        pump_messages();
        let ct_hw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
        let ct_opened = !ct_hw.is_null() && IsWindow(ct_hw) != 0;
        let mut ct_bulb_sync_ok = false;
        if ct_opened {
            let h_ct_bulb = GetDlgItem(ct_hw, ID_CT_COMBO_BULB as i32);
            let h_ct_ren = GetDlgItem(ct_hw, ID_CT_EDIT_RENAME as i32);
            if !h_ct_bulb.is_null() && !h_ct_ren.is_null() {
                let before_name = read_edit_string(h_ct_ren);
                SendMessageW(h_ct_bulb, CB_SETCURSEL, 1, 0);
                SendMessageW(
                    ct_hw,
                    WM_COMMAND,
                    ((CBN_SELCHANGE as usize) << 16) | (ID_CT_COMBO_BULB as usize),
                    h_ct_bulb as LPARAM,
                );
                pump_messages();
                let after_name = read_edit_string(h_ct_ren);
                ct_bulb_sync_ok = !before_name.is_empty() && !after_name.is_empty() && before_name != after_name;
                // Restore index 0 before layout inspection
                SendMessageW(h_ct_bulb, CB_SETCURSEL, 0, 0);
                SendMessageW(
                    ct_hw,
                    WM_COMMAND,
                    ((CBN_SELCHANGE as usize) << 16) | (ID_CT_COMBO_BULB as usize),
                    h_ct_bulb as LPARAM,
                );
                pump_messages();
            }
            windows.push(inspect_window(ct_hw, "CloudTools", scale_pct));
            SendMessageW(ct_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        let ct_closed = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_cloud_tools".to_string(),
            passed: ct_opened && ct_bulb_sync_ok && ct_closed,
            detail: format!("opened={ct_opened}, bulb_sync={ct_bulb_sync_ok}, closed_cleanly={ct_closed}"),
        });

        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_ENERGY_INFO as usize), 0);
        pump_messages();
        let eng_hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
        let eng_opened = !eng_hw.is_null() && IsWindow(eng_hw) != 0;
        let mut eng_tabs_ok = false;
        let mut eng_mon_toggle_ok = false;
        let mut eng_mon_detail = "EnergyMonitor did not open".to_string();
        let mut theme_toggle_ok = false;
        let mut theme_detail = "Theme toggle not run".to_string();
        if eng_opened {
            let mut periods_ok = true;
            let all_tabs = [
                ID_ENG_TAB_DAILY,
                ID_ENG_TAB_WEEKLY,
                ID_ENG_TAB_MONTHLY,
                ID_ENG_TAB_YEARLY,
            ];
            for (tab_id, expected) in [
                (ID_ENG_TAB_WEEKLY, crate::energy::EnergyPeriod::Weekly),
                (ID_ENG_TAB_MONTHLY, crate::energy::EnergyPeriod::Monthly),
                (ID_ENG_TAB_YEARLY, crate::energy::EnergyPeriod::Yearly),
                (ID_ENG_TAB_DAILY, crate::energy::EnergyPeriod::Daily),
            ] {
                SendMessageW(eng_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (tab_id as usize), 0);
                let _ = RedrawWindow(
                    eng_hw,
                    ptr::null(),
                    ptr::null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                );
                pump_messages();
                if energy_active_period() != expected {
                    periods_ok = false;
                }
                // Pixel Oracle anti-regression guard for WS_CLIPCHILDREN stale tab buttons:
                // verify that when the framebuffer is composited, EXACTLY 1 period tab is active blue.
                let mut cr_eng = RECT::default();
                GetClientRect(eng_hw, &mut cr_eng);
                let ew = (cr_eng.right - cr_eng.left).max(1);
                let eh = (cr_eng.bottom - cr_eng.top).max(1);
                if let Ok(bgra) = capture_window_bgra(eng_hw, ew, eh, &[]) {
                    let mut blue_tabs = 0usize;
                    let mut active_is_blue = false;
                    let mut any_lit = false;
                    for tid in all_tabs {
                        let h_tab = GetDlgItem(eng_hw, tid as i32);
                        if h_tab.is_null() {
                            continue;
                        }
                        let mut wr = RECT::default();
                        GetWindowRect(h_tab, &mut wr);
                        let mut tl = POINT { x: wr.left, y: wr.top };
                        let mut br = POINT { x: wr.right, y: wr.bottom };
                        ScreenToClient(eng_hw, &mut tl);
                        ScreenToClient(eng_hw, &mut br);
                        let stats = pixel_oracle::analyze_control_region(
                            &bgra,
                            ew,
                            eh,
                            [tl.x, tl.y, br.x, br.y],
                            [15, 23, 42],
                        );
                        if stats.luma > 5.0 {
                            any_lit = true;
                        }
                        let is_blue = stats.mean_rgb[2] > stats.mean_rgb[0].saturating_add(40);
                        if is_blue {
                            blue_tabs += 1;
                            if tid == tab_id {
                                active_is_blue = true;
                            }
                        }
                    }
                    if any_lit && (blue_tabs != 1 || !active_is_blue) {
                        periods_ok = false;
                    }
                }
            }
            eng_tabs_ok = periods_ok;
            windows.push(inspect_window(eng_hw, "EnergyMonitor", scale_pct));

            // Test Energy Monitoring pause/disable toggle (verifies runtime flag + Cloud Sync button gating)
            let h_sync_btn = GetDlgItem(eng_hw, ID_ENG_BTN_SYNC_CLOUD as i32);
            SendMessageW(eng_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ENG_BTN_TOGGLE_MON as usize), 0);
            pump_messages();
            let off_cfg = UI.with(|c| c.borrow().as_ref().is_some_and(|s| !s.cfg.energy_monitoring));
            let off_rt = !crate::energy::is_energy_monitoring_enabled();
            let sync_disabled = !h_sync_btn.is_null() && IsWindowEnabled(h_sync_btn) == 0;
            // Re-enable monitoring and verify full restoration
            SendMessageW(eng_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ENG_BTN_TOGGLE_MON as usize), 0);
            pump_messages();
            let on_cfg = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.energy_monitoring));
            let on_rt = crate::energy::is_energy_monitoring_enabled();
            let sync_enabled = !h_sync_btn.is_null() && IsWindowEnabled(h_sync_btn) != 0;
            eng_mon_toggle_ok = off_cfg && off_rt && sync_disabled && on_cfg && on_rt && sync_enabled;
            eng_mon_detail = format!(
                "off=(cfg={off_cfg},rt={off_rt},sync_dis={sync_disabled}), on=(cfg={on_cfg},rt={on_rt},sync_en={sync_enabled})"
            );

            // Switch to Light Mode while both Main & EnergyMonitor are open and audit WCAG AA contrast + layout
            // across EVERY GUI window & view in Light Mode!
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_THEME as usize), 0);
            pump_messages();
            let light_active = is_light_theme()
                && UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.theme == "light"));
            windows.push(inspect_window(eng_hw, "EnergyMonitor_Light", scale_pct));

            SendMessageW(eng_hw, WM_CLOSE, 0, 0);
            pump_messages();
            // Snapshot steady-state GDI/USER handles AFTER all 9 subwindow classes have registered once!
            gdi_mid = GetGuiResources(proc_h, GR_GDIOBJECTS) as i32;
            user_mid = GetGuiResources(proc_h, GR_USEROBJECTS) as i32;

            windows.push(inspect_window(hwnd, "Main_Home_Light", scale_pct));

            // Audit Bulb Control (Tela 2A) in Light Mode
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_ROW_OPEN_BASE as usize), 0);
            pump_messages();
            windows.push(inspect_window(hwnd, "Main_BulbControl_Light", scale_pct));
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_BACK_HOME as usize), 0);
            pump_messages();

            // Audit Group Routes in Light Mode (select both demo bulbs -> Group Control -> Per-Bulb Via)
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_SEL_ALL as usize), 0);
            pump_messages();
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_GROUP_OPEN as usize), 0);
            pump_messages();
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_GROUP_ROUTES as usize), 0);
            pump_messages();
            let r_light_hw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
            if !r_light_hw.is_null() && IsWindow(r_light_hw) != 0 {
                windows.push(inspect_window(r_light_hw, "GroupRoutes_Light", scale_pct));
                SendMessageW(r_light_hw, WM_CLOSE, 0, 0);
                pump_messages();
            }
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_BACK_HOME as usize), 0);
            pump_messages();
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_BTN_SEL_ALL as usize), 0);
            pump_messages();

            // Audit all subwindows in Light Mode
            let light_subwindows: [(&str, u16, &AtomicUsize); 5] = [
                ("CloudSetup_Light", ID_HOME_BTN_CLOUD, &G_CLOUD_HWND),
                ("BleAdvSetup_Light", ID_HOME_BTN_BLE, &G_ADV_HWND),
                ("CloudTools_Light", ID_BTN_CLOUD_TOOLS, &G_CLOUD_TOOLS_HWND),
                ("AboutSupport_Light", ID_BTN_ABOUT, &G_ABOUT_HWND),
                ("HelpGuide_Light", ID_BTN_HELP, &G_HELP_HWND),
            ];
            for (label, btn_id, atom) in light_subwindows {
                SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (btn_id as usize), 0);
                pump_messages();
                let sub_hw = atom.load(Ordering::Acquire) as HWND;
                if !sub_hw.is_null() && IsWindow(sub_hw) != 0 {
                    windows.push(inspect_window(sub_hw, label, scale_pct));
                    if btn_id == ID_HOME_BTN_CLOUD {
                        SendMessageW(sub_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_CLOUD_BTN_QR_WIN as usize), 0);
                        pump_messages();
                        let qr_lhw = G_QR_HWND.load(Ordering::Acquire) as HWND;
                        if !qr_lhw.is_null() && IsWindow(qr_lhw) != 0 {
                            windows.push(inspect_window(qr_lhw, "QrLogin_Light", scale_pct));
                            SendMessageW(qr_lhw, WM_CLOSE, 0, 0);
                            pump_messages();
                        }
                    }
                    if btn_id == ID_BTN_ABOUT {
                        SendMessageW(sub_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ABOUT_BTN_AI_AUTH as usize), 0);
                        pump_messages();
                        let ai_lhw = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
                        if !ai_lhw.is_null() && IsWindow(ai_lhw) != 0 {
                            windows.push(inspect_window(ai_lhw, "AiAuth2FA_Light", scale_pct));
                            SendMessageW(ai_lhw, WM_CLOSE, 0, 0);
                            pump_messages();
                        }
                    }
                    SendMessageW(sub_hw, WM_CLOSE, 0, 0);
                    pump_messages();
                }
            }
            open_tray_flyout(hwnd);
            pump_messages();
            let fly_lhw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
            if !fly_lhw.is_null() && IsWindow(fly_lhw) != 0 {
                windows.push(inspect_window(fly_lhw, "TrayFlyout_Light", scale_pct));
                close_tray_flyout();
                pump_messages();
            }

            // Switch back to Dark Mode and verify restoration
            SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_THEME as usize), 0);
            pump_messages();
            let dark_restored = !is_light_theme()
                && UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.theme == "dark"));
            theme_toggle_ok = light_active && dark_restored;
            theme_detail = format!("light_active={light_active}, dark_restored={dark_restored}");
        }
        let eng_closed = G_ENERGY_HWND.load(Ordering::Acquire) == 0;
        interactions.push(AuditInteraction {
            name: "subwindow_energy_monitor".to_string(),
            passed: eng_opened && eng_tabs_ok && eng_closed,
            detail: format!("opened={eng_opened}, tabs_cycled={eng_tabs_ok}, closed_cleanly={eng_closed}"),
        });
        interactions.push(AuditInteraction {
            name: "energy_monitoring_toggle".to_string(),
            passed: eng_mon_toggle_ok,
            detail: eng_mon_detail,
        });
        interactions.push(AuditInteraction {
            name: "theme_toggle_dark_light".to_string(),
            passed: theme_toggle_ok,
            detail: theme_detail,
        });

        // Bilingual PT-BR live language switch & overflow verification pass (0 text_overflows in EN & PT-BR!)
        let mut ptbr_switched = false;
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_ABOUT as usize), 0);
        pump_messages();
        let ab_lang_hw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
        if !ab_lang_hw.is_null() && IsWindow(ab_lang_hw) != 0 {
            let h_cmb = GetDlgItem(ab_lang_hw, ID_ABOUT_COMBO_LANG as i32);
            if !h_cmb.is_null() {
                SendMessageW(h_cmb, CB_SETCURSEL, 2, 0);
                SendMessageW(
                    ab_lang_hw,
                    WM_COMMAND,
                    ((CBN_SELCHANGE as usize) << 16) | (ID_ABOUT_COMBO_LANG as usize),
                    h_cmb as LPARAM,
                );
                pump_messages();
                ptbr_switched = i18n::active_lang() == Lang::PtBr
                    && UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.language == "pt-br"));
            }
            windows.push(inspect_window(ab_lang_hw, "AboutSupport_PTBR", scale_pct));
            SendMessageW(ab_lang_hw, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_ABOUT_BTN_AI_AUTH as usize), 0);
            pump_messages();
            let ai_pt = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
            if !ai_pt.is_null() && IsWindow(ai_pt) != 0 {
                windows.push(inspect_window(ai_pt, "AiAuth2FA_PTBR", scale_pct));
                SendMessageW(ai_pt, WM_CLOSE, 0, 0);
                pump_messages();
            }
            SendMessageW(ab_lang_hw, WM_CLOSE, 0, 0);
            pump_messages();
        }
        windows.push(inspect_window(hwnd, "Main_Home_PTBR", scale_pct));
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_HOME_ROW_OPEN_BASE as usize), 0);
        pump_messages();
        windows.push(inspect_window(hwnd, "Main_BulbControl_PTBR", scale_pct));
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_BACK_HOME as usize), 0);
        pump_messages();
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_ENERGY_INFO as usize), 0);
        pump_messages();
        let eng_pt = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
        if !eng_pt.is_null() && IsWindow(eng_pt) != 0 {
            windows.push(inspect_window(eng_pt, "EnergyMonitor_PTBR", scale_pct));
            SendMessageW(eng_pt, WM_CLOSE, 0, 0);
            pump_messages();
        }
        SendMessageW(hwnd, WM_COMMAND, ((BN_CLICKED as usize) << 16) | (ID_BTN_CLOUD_TOOLS as usize), 0);
        pump_messages();
        let ct_pt = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
        if !ct_pt.is_null() && IsWindow(ct_pt) != 0 {
            windows.push(inspect_window(ct_pt, "CloudTools_PTBR", scale_pct));
            SendMessageW(ct_pt, WM_CLOSE, 0, 0);
            pump_messages();
        }
        open_tray_flyout(hwnd);
        pump_messages();
        let fly_pt = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
        if !fly_pt.is_null() && IsWindow(fly_pt) != 0 {
            windows.push(inspect_window(fly_pt, "TrayFlyout_PTBR", scale_pct));
            close_tray_flyout();
            pump_messages();
        }
        i18n::set_active_lang(Lang::En);
        UI.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.cfg.language = "en".to_string();
            }
        });
        refresh_all_windows_language();
        pump_messages();
        let ptbr_restored = i18n::active_lang() == Lang::En;
        interactions.push(AuditInteraction {
            name: "i18n_live_switch_en_ptbr".to_string(),
            passed: ptbr_switched && ptbr_restored,
            detail: format!("switched_ptbr={ptbr_switched}, restored_en={ptbr_restored}"),
        });

        pump_messages();
        let gdi_after = GetGuiResources(proc_h, GR_GDIOBJECTS) as i32;
        let user_after = GetGuiResources(proc_h, GR_USEROBJECTS) as i32;
        let gdi_delta = gdi_after - gdi_mid;
        let user_delta = user_after - user_mid;
        interactions.push(AuditInteraction {
            name: "gdi_user_handle_leak_check".to_string(),
            passed: gdi_delta <= 0 && user_delta <= 0,
            detail: format!(
                "gdi: start={gdi_before}, after_dark={gdi_mid}, after_light={gdi_after} (steady_delta={gdi_delta}); user: start={user_before}, after_dark={user_mid}, after_light={user_after} (steady_delta={user_delta})"
            ),
        });

        DestroyWindow(hwnd);
        pump_messages();

        let total_controls: usize = windows.iter().map(|w| w.controls.len()).sum();
        let total_texts: usize = windows.iter().map(|w| w.texts.len()).sum();
        let overlaps: usize = windows.iter().map(|w| w.overlaps.len()).sum();
        let clipped_controls: usize = windows.iter().map(|w| w.clipped_controls.len()).sum();
        let text_overflows: usize = windows.iter().map(|w| w.text_overflows.len()).sum();
        let low_contrast: usize = windows.iter().map(|w| w.low_contrast_texts.len()).sum();
        let unlabeled_buttons: usize = windows.iter().map(|w| w.unlabeled_buttons.len()).sum();
        let interaction_failures: usize = interactions.iter().filter(|i| !i.passed).count();
        let total_issues = overlaps
            + clipped_controls
            + text_overflows
            + low_contrast
            + unlabeled_buttons
            + interaction_failures;

        let report = AuditReport {
            schema_version: 3,
            scale_pct,
            summary: AuditSummary {
                windows: windows.len(),
                total_controls,
                total_texts,
                overlaps,
                clipped_controls,
                text_overflows,
                low_contrast,
                unlabeled_buttons,
                gdi_objects_delta: gdi_delta,
                user_objects_delta: user_delta,
                interactions_total: interactions.len(),
                interaction_failures,
                total_issues,
            },
            windows,
            interactions,
        };

        let write_ok = serde_json::to_string_pretty(&report)
            .ok()
            .and_then(|json| {
                if let Some(parent) = out_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                std::fs::write(out_path, json).ok()
            })
            .is_some();

        if write_ok && total_issues == 0 {
            0
        } else {
            1
        }
    };
    if let Ok(mut g) = audit_capture_dir().lock() {
        *g = None;
    }
    G_AUDIT_MODE.store(false, Ordering::Release);
    crate::energy::set_energy_audit_mode(false);
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ui_audit_arg_variants() {
        assert_eq!(parse_ui_audit_arg(Vec::<String>::new()), None);
        assert_eq!(
            parse_ui_audit_arg(["--other".to_string()]),
            None
        );
        assert_eq!(
            parse_ui_audit_arg(["--ui-audit".to_string()]),
            Some(std::path::PathBuf::from("smartbulb_ui_audit.json"))
        );
        assert_eq!(
            parse_ui_audit_arg(["--ui-audit".to_string(), "report.json".to_string()]),
            Some(std::path::PathBuf::from("report.json"))
        );
        assert_eq!(
            parse_ui_audit_arg(["--ui-audit=out/ui.json".to_string()]),
            Some(std::path::PathBuf::from("out/ui.json"))
        );
        assert_eq!(
            parse_ui_audit_arg(["--ui-audit=".to_string()]),
            Some(std::path::PathBuf::from("smartbulb_ui_audit.json"))
        );
    }

    #[test]
    fn sensitive_controls_redacted_list() {
        assert!(is_sensitive_ctrl_id(ID_EDIT_LOCALKEY));
        assert!(is_sensitive_ctrl_id(ID_CLOUD_ACC_ID));
        assert!(is_sensitive_ctrl_id(ID_CLOUD_SECRET));
        assert!(is_sensitive_ctrl_id(ID_ADV_PWD));
        assert!(is_sensitive_ctrl_id(ID_ADV_TOK));
        assert!(is_sensitive_ctrl_id(ID_QR_CLIENT_ID));
        assert!(is_sensitive_ctrl_id(ID_QR_SCHEMA));
        assert!(is_sensitive_ctrl_id(ID_QR_USERCODE));
        assert!(is_sensitive_ctrl_id(ID_ENG_EDIT_INFO));
        assert!(!is_sensitive_ctrl_id(ID_EDIT_IP));
        assert!(!is_sensitive_ctrl_id(ID_EDIT_DEVID));
    }

    #[test]
    fn parse_start_in_tray_and_wcag_and_wireframe() {
        assert!(!parse_start_in_tray_arg(Vec::<String>::new()));
        assert!(parse_start_in_tray_arg(["--tray".to_string()]));
        assert!(parse_start_in_tray_arg(["tray".to_string()]));

        assert_eq!(wcag_contrast_ratio(rgb(255, 255, 255), rgb(0, 0, 0)), 21.0);
        assert!(wcag_contrast_ratio(col_text(), col_card()) >= 10.0);
        assert!(wcag_contrast_ratio(rgb(120, 120, 120), rgb(100, 100, 100)) < 3.0);

        let wf = render_ascii_wireframe(
            900,
            668,
            &[AuditControl {
                id: ID_BTN_POWER_ON,
                class: "Button".to_string(),
                name: "TURN ON".to_string(),
                enabled: true,
                rect: [26, 218, 204, 252],
                nrect: [0.029, 0.326, 0.227, 0.377],
                value: None,
                items: None,
                selected_index: None,
                selected_text: None,
            }],
        );
        assert!(wf.contains("[TURN ON]"));
    }
}
