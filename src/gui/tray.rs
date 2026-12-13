use super::*;

pub(super) const ID_TRAY_TOGGLE_WIN: u16 = 401;
pub(super) const ID_TRAY_POWER_ON: u16 = 402;
pub(super) const ID_TRAY_POWER_OFF: u16 = 403;
pub(super) const ID_TRAY_QUERY: u16 = 412;
pub(super) const ID_TRAY_ABOUT: u16 = 414;
pub(super) const ID_TRAY_TOGGLE_HOTKEYS: u16 = 415;
pub(super) const ID_TRAY_COPY_DIAG: u16 = 416;
pub(super) const ID_TRAY_EXIT: u16 = 419;

pub(super) const TRAY_BR_PRESETS: [u32; 5] = [10, 25, 50, 75, 100];
pub(super) const TRAY_RGB_PRESETS: [(&str, (u8, u8, u8)); 8] = [
    ("Red", (255, 0, 0)),
    ("Orange", (255, 100, 0)),
    ("Yellow", (255, 220, 0)),
    ("Green", (0, 255, 0)),
    ("Cyan", (0, 235, 255)),
    ("Blue", (0, 60, 255)),
    ("Purple", (160, 0, 255)),
    ("Pink", (255, 0, 150)),
];

const TRAY_ICON_UID: UINT = 3;

static G_TRAY_INSTALLED: AtomicBool = AtomicBool::new(false);
// 0 = never shown, 1 = last shown OFF, 2 = last shown ON (avoids spam while reflecting ON<->OFF transitions)
static G_TRAY_BALLOON_LAST_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static G_TRAY_ICON_ON: AtomicUsize = AtomicUsize::new(0);
static G_TRAY_ICON_OFF: AtomicUsize = AtomicUsize::new(0);
static G_BALLOON_ICON_ON: AtomicUsize = AtomicUsize::new(0);
static G_BALLOON_ICON_OFF: AtomicUsize = AtomicUsize::new(0);
static G_TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

pub(super) fn tray_taskbar_created_msg() -> UINT {
    G_TASKBAR_CREATED_MSG.load(Ordering::Relaxed)
}

/// Procedurally creates a crisp anti-aliased ARGB lightbulb `HICON` in memory at any pixel size
/// (zero external `.ico` files, zero disk writes, zero Registry footprint).
/// Returns `Some(owned_hicon)` on success, or `None` on GDI failure (never returns shared stock icon
/// handles so `DestroyIcon` is only ever called on icons we actually own).
/// Glowing warm gold when `lit == true`; clean silver/slate when `lit == false`.
unsafe fn create_bulb_hicon_sized(lit: bool, size_raw: i32) -> Option<HICON> {
    let size = size_raw.clamp(16, 128);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as DWORD,
            biWidth: size,
            biHeight: -size, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [0],
    };

    let mut bits_ptr: *mut c_void = ptr::null_mut();
    let hdc = GetDC(ptr::null_mut());
    let hbm_color = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, ptr::null_mut(), 0);
    if !hdc.is_null() {
        ReleaseDC(ptr::null_mut(), hdc);
    }
    if hbm_color.is_null() || bits_ptr.is_null() {
        if !hbm_color.is_null() {
            DeleteObject(hbm_color);
        }
        return None;
    }

    let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (size * size) as usize);
    let bgra = |r: u8, g: u8, b: u8, a: u8| -> u32 {
        (b as u32) | ((g as u32) << 8) | ((r as u32) << 16) | ((a as u32) << 24)
    };
    let inv_scale = 32.0 / (size as f32);

    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) * inv_scale;
            let fy = (y as f32 + 0.5) * inv_scale;
            let dx = fx - 16.0;
            let dy = fy - 12.2;
            let dist = (dx * dx + dy * dy).sqrt();

            let (mut r, mut g, mut b, mut a) = (0u8, 0u8, 0u8, 0u8);

            // Soft outer glow halo when bulb is ON
            if lit && dist > 9.0 && dist < 15.0 {
                let t = (1.0 - (dist - 9.0) / 6.0).clamp(0.0, 1.0);
                r = 250;
                g = 204;
                b = 21;
                a = (t * t * 155.0).round() as u8;
            }

            // Anti-aliased glass dome + tapered neck
            let dome_cov = ((9.7 - dist) / 0.65).clamp(0.0, 1.0);
            let neck_half_w = 5.6 - (fy - 18.0) * 0.25;
            let neck_cov = if (18.0..=23.0).contains(&fy) {
                ((neck_half_w + 0.25 - dx.abs()) / 0.5).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let glass_cov = dome_cov.max(neck_cov);

            if glass_cov > 0.0 {
                let is_border = (dome_cov > 0.0 && dist > 8.1) || (dome_cov <= 0.0 && dx.abs() > 4.4);
                let (gr, gg, gb) = if is_border {
                    if lit { (217u8, 119u8, 6u8) } else { (148u8, 163u8, 184u8) }
                } else {
                    let hx = fx - 13.0;
                    let hy = fy - 9.0;
                    let hd = (hx * hx + hy * hy).sqrt();
                    let hl = (1.0 - hd / 10.0).clamp(0.0, 1.0);
                    if lit {
                        (
                            250u8,
                            (182.0 + hl * 68.0).min(255.0) as u8,
                            (24.0 + hl * 140.0).min(255.0) as u8,
                        )
                    } else {
                        let c = (72.0 + hl * 52.0) as u8;
                        (c, c + 8, c + 20)
                    }
                };
                if glass_cov >= 0.99 || a == 0 {
                    r = gr;
                    g = gg;
                    b = gb;
                    a = (glass_cov * 255.0).round() as u8;
                } else {
                    let inv = 1.0 - glass_cov;
                    let bg_a = a as f32 / 255.0;
                    let out_a = glass_cov + bg_a * inv;
                    if out_a > 0.001 {
                        r = ((gr as f32 * glass_cov + r as f32 * bg_a * inv) / out_a).round() as u8;
                        g = ((gg as f32 * glass_cov + g as f32 * bg_a * inv) / out_a).round() as u8;
                        b = ((gb as f32 * glass_cov + b as f32 * bg_a * inv) / out_a).round() as u8;
                        a = (out_a * 255.0).round().min(255.0) as u8;
                    }
                }
            }

            // Metallic screw base + bottom contact
            if (23.0..28.0).contains(&fy) && dx.abs() <= 4.35 {
                let stripe = (fy.floor() as i32) % 2 == 0;
                (r, g, b, a) = if stripe {
                    (148, 163, 184, 255)
                } else {
                    (100, 116, 139, 255)
                };
            } else if (28.0..30.0).contains(&fy) && dx.abs() <= 2.65 {
                (r, g, b, a) = (71, 85, 105, 255);
            }

            pixels[(y * size + x) as usize] = bgra(r, g, b, a);
        }
    }

    let mask_row_bytes = (size as usize).div_ceil(16) * 2;
    let mask_bytes = vec![0u8; mask_row_bytes * (size as usize)];
    let hbm_mask = CreateBitmap(size, size, 1, 1, mask_bytes.as_ptr() as *const c_void);
    let ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = CreateIconIndirect(&ii);
    if !hbm_mask.is_null() {
        DeleteObject(hbm_mask);
    }
    DeleteObject(hbm_color);
    if hicon.is_null() {
        None
    } else {
        Some(hicon)
    }
}

pub(super) unsafe fn ensure_tray_icons() -> (HICON, HICON) {
    let sm = GetSystemMetrics(SM_CXSMICON).clamp(16, 48);
    let mut on = G_TRAY_ICON_ON.load(Ordering::Acquire) as HICON;
    if on.is_null() {
        if let Some(created) = create_bulb_hicon_sized(true, sm) {
            on = created;
            G_TRAY_ICON_ON.store(on as usize, Ordering::Release);
        } else {
            on = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
    }
    let mut off = G_TRAY_ICON_OFF.load(Ordering::Acquire) as HICON;
    if off.is_null() {
        if let Some(created) = create_bulb_hicon_sized(false, sm) {
            off = created;
            G_TRAY_ICON_OFF.store(off as usize, Ordering::Release);
        } else {
            off = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
    }
    (on, off)
}

/// Returns crisp high-DPI procedural ON/OFF lightbulb icons (in-memory ARGB `HICON`s)
/// for direct GDI rendering inside the Tela 1 Home Dashboard rows via `DrawIconEx`.
pub(super) unsafe fn get_bulb_ui_icons() -> (HICON, HICON) {
    ensure_balloon_icons()
}

/// Returns DPI-matched (`SM_CXICON`) in-memory large balloon icons (e.g. 48x48 at 150% DPI)
/// so Windows 10/11 accepts `NIIF_USER | NIIF_LARGE_ICON` without needing Registry or disk files.
unsafe fn ensure_balloon_icons() -> (HICON, HICON) {
    let cx = GetSystemMetrics(SM_CXICON).clamp(32, 64);
    let mut on = G_BALLOON_ICON_ON.load(Ordering::Acquire) as HICON;
    if on.is_null() {
        if let Some(created) = create_bulb_hicon_sized(true, cx) {
            on = created;
            G_BALLOON_ICON_ON.store(on as usize, Ordering::Release);
        } else {
            on = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
    }
    let mut off = G_BALLOON_ICON_OFF.load(Ordering::Acquire) as HICON;
    if off.is_null() {
        if let Some(created) = create_bulb_hicon_sized(false, cx) {
            off = created;
            G_BALLOON_ICON_OFF.store(off as usize, Ordering::Release);
        } else {
            off = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
    }
    (on, off)
}

pub(super) unsafe fn get_app_icon_pair() -> (HICON, HICON) {
    let big = load_embedded_app_icon(false);
    let sm = load_embedded_app_icon(true);
    let fallback = if big.is_null() || sm.is_null() {
        ensure_tray_icons().0
    } else {
        std::ptr::null_mut()
    };
    (
        if big.is_null() { fallback } else { big },
        if sm.is_null() { fallback } else { sm },
    )
}

fn fill_wide_fixed<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (i, ch) in text.encode_utf16().take(N.saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

fn build_tray_tooltip() -> (bool, String) {
    UI.with(|cell| {
        let g = cell.borrow();
        let Some(st) = g.as_ref() else {
            return (true, "SmartBulb-LAN".to_string());
        };
        if st.busy {
            let any_on = if st.cfg.bulbs.len() >= 2 && st.tray_target != TrayTargetMode::ActiveBulb {
                st.any_bulb_power_on()
            } else {
                st.bulb.power && st.bulb.online != Some(false)
            };
            let icon_lit = any_on || st.bulb.online.is_none();
            return (icon_lit, format!("SmartBulb-LAN — Busy: {}", st.busy_text));
        }
        if st.cfg.bulbs.len() >= 2 {
            match st.tray_target {
                TrayTargetMode::AllBulbs => {
                    let on_cnt = st.bulbs_on_count();
                    let total = st.cfg.bulbs.len();
                    let icon_lit = on_cnt > 0 || st.bulb.online.is_none();
                    let tip = format!("SmartBulb-LAN — All Bulbs ({on_cnt}/{total} ON)");
                    return (icon_lit, tip);
                }
                TrayTargetMode::SelectedGroup => {
                    let sel = st.selected_group_indices();
                    if sel.len() >= 2 {
                        let on_cnt = sel
                            .iter()
                            .filter(|&&i| {
                                let bs = st.bulb_state_at(i);
                                bs.power && bs.online != Some(false)
                            })
                            .count();
                        let icon_lit = on_cnt > 0 || st.bulb.online.is_none();
                        let tip = format!("SmartBulb-LAN — Group ({on_cnt}/{} ON)", sel.len());
                        return (icon_lit, tip);
                    }
                }
                TrayTargetMode::ActiveBulb => {}
            }
        }
        let act_vis = st.row_visual_status_at(st.cfg.active_bulb_index);
        let state_txt = match act_vis.status {
            RowVisualStatus::Offline => {
                if st.cfg.transport == "ble" {
                    "BLE OFFLINE".to_string()
                } else {
                    "OFFLINE".to_string()
                }
            }
            RowVisualStatus::On => format!("ON | {} {}%", st.bulb.work_mode, st.bulb.brightness_pct),
            RowVisualStatus::BleReady => "BLE Nearby".to_string(),
            RowVisualStatus::BleScanning => "Checking BLE...".to_string(),
            RowVisualStatus::BleUnknown => "BLE Unchecked".to_string(),
            RowVisualStatus::Off => "OFF / Idle".to_string(),
        };
        // Use the lit app logo during initial startup before the first Read State returns,
        // so Windows 11's tray toast header snapshots the crisp lit app identity (never stuck OFF).
        let icon_lit = act_vis.effective_power || (st.cfg.transport != "ble" && st.bulb.online.is_none());
        let tip = if st.cfg.bulbs.len() >= 2 {
            format!("SmartBulb-LAN [{}] — {state_txt}", st.cfg.device_name)
        } else {
            format!("SmartBulb-LAN — {state_txt}")
        };
        let tip = if let Some((_tier, ai_lbl)) = ai_consent::banner_status() {
            format!("{tip} | {ai_lbl}")
        } else {
            tip
        };
        (icon_lit, tip)
    })
}

static LAST_TRAY_STATE: OnceLock<Mutex<Option<(bool, String)>>> = OnceLock::new();

fn last_tray_state() -> &'static Mutex<Option<(bool, String)>> {
    LAST_TRAY_STATE.get_or_init(|| Mutex::new(None))
}

pub(super) unsafe fn tray_install(hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) || hwnd.is_null() {
        return;
    }
    if G_TASKBAR_CREATED_MSG.load(Ordering::Relaxed) == 0 {
        let w = to_wide("TaskbarCreated");
        G_TASKBAR_CREATED_MSG.store(RegisterWindowMessageW(w.as_ptr()), Ordering::Relaxed);
    }
    let (power, tip) = build_tray_tooltip();
    let (icon_on, _icon_off) = ensure_tray_icons();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_UID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAYICON;
    // Always keep the small tray/toast-header icon as the lit gold app identity so Windows 11's
    // Notification Center cache never gets stuck showing a dim OFF bulb in the toast header.
    // Live ON/OFF state is reflected dynamically by the large 48x48 balloon icon, tooltip & Tela 1 rows.
    nid.hIcon = icon_on;
    fill_wide_fixed(&mut nid.szTip, &tip);
    if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
        G_TRAY_INSTALLED.store(true, Ordering::Release);
        if let Ok(mut last) = last_tray_state().lock() {
            *last = Some((power, tip));
        }
    }
}

pub(super) unsafe fn tray_sync_from_state(hwnd: HWND) {
    refresh_tray_flyout();
    if G_AUDIT_MODE.load(Ordering::Relaxed)
        || hwnd.is_null()
        || !G_TRAY_INSTALLED.load(Ordering::Acquire)
    {
        return;
    }
    let (power, tip) = build_tray_tooltip();
    if let Ok(last) = last_tray_state().lock() {
        if let Some((prev_pwr, ref prev_tip)) = *last {
            if prev_pwr == power && prev_tip == &tip {
                return;
            }
        }
    }
    let (icon_on, _icon_off) = ensure_tray_icons();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_UID;
    nid.uFlags = NIF_ICON | NIF_TIP;
    nid.hIcon = icon_on;
    fill_wide_fixed(&mut nid.szTip, &tip);
    if Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 {
        if let Ok(mut last) = last_tray_state().lock() {
            *last = Some((power, tip));
        }
    }
}

pub(super) unsafe fn tray_remove(hwnd: HWND) {
    close_tray_flyout();
    if let Ok(mut last) = last_tray_state().lock() {
        *last = None;
    }
    if G_TRAY_INSTALLED.swap(false, Ordering::AcqRel) && !hwnd.is_null() {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_UID;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    let on = G_TRAY_ICON_ON.swap(0, Ordering::AcqRel) as HICON;
    if !on.is_null() {
        let _ = DestroyIcon(on);
    }
    let off = G_TRAY_ICON_OFF.swap(0, Ordering::AcqRel) as HICON;
    if !off.is_null() {
        let _ = DestroyIcon(off);
    }
    let b_on = G_BALLOON_ICON_ON.swap(0, Ordering::AcqRel) as HICON;
    if !b_on.is_null() {
        let _ = DestroyIcon(b_on);
    }
    let b_off = G_BALLOON_ICON_OFF.swap(0, Ordering::AcqRel) as HICON;
    if !b_off.is_null() {
        let _ = DestroyIcon(b_off);
    }
}

fn format_tray_balloon_copy(power: bool, work_mode: &str, brightness_pct: u32) -> (String, String) {
    if power {
        let mode = if work_mode.trim().is_empty() { "white" } else { work_mode.trim() };
        (
            "SmartBulb-LAN in System Tray — Bulb ON".to_string(),
            format!(
                "Bulb is ON ({mode} {brightness_pct}%). Left-click to reopen; right-click for quick controls or Exit SmartBulb-LAN to close."
            ),
        )
    } else {
        (
            "SmartBulb-LAN in System Tray — Bulb OFF".to_string(),
            "Bulb is OFF. Left-click to reopen; right-click for quick ON/OFF, colors, scenes, or Exit SmartBulb-LAN to close.".to_string(),
        )
    }
}

fn build_tray_balloon_info() -> (bool, String, String) {
    UI.with(|cell| {
        let g = cell.borrow();
        if let Some(st) = g.as_ref() {
            let power = if st.cfg.control_all_bulbs && st.cfg.bulbs.len() >= 2 {
                st.any_bulb_power_on()
            } else {
                st.bulb.power
            };
            let (title, body) = format_tray_balloon_copy(power, &st.bulb.work_mode, st.bulb.brightness_pct);
            (power, title, body)
        } else {
            let (title, body) = format_tray_balloon_copy(false, "white", 100);
            (false, title, body)
        }
    })
}

/// Hides the main window (and open subwindows) into the Windows System Tray.
/// Returns `true` if hidden to tray, or `false` if the tray icon could not be installed
/// (so callers such as `WM_CLOSE` can fall back to closing the window instead of stranding the user).
pub(super) unsafe fn tray_hide_window(hwnd: HWND, show_hint: bool) -> bool {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || hwnd.is_null() {
        return false;
    }
    if !G_TRAY_INSTALLED.load(Ordering::Acquire) {
        tray_install(hwnd);
    }
    if !G_TRAY_INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    close_tray_flyout();
    for atom in [
        &G_HELP_HWND,
        &G_CLOUD_HWND,
        &G_QR_HWND,
        &G_ADV_HWND,
        &G_ABOUT_HWND,
        &G_AI_AUTH_HWND,
        &G_ROUTES_HWND,
        &G_CLOUD_TOOLS_HWND,
        &G_ENERGY_HWND,
    ] {
        let h = atom.load(Ordering::Acquire) as HWND;
        if !h.is_null() && IsWindow(h) != 0 {
            ShowWindow(h, SW_HIDE);
        }
    }
    ShowWindow(hwnd, SW_HIDE);
    sync_live_sync_snapshot(hwnd);
    if show_hint {
        tray_sync_from_state(hwnd);
        let (power, title, body) = build_tray_balloon_info();
        let state_tag: u8 = if power { 2 } else { 1 };
        if G_TRAY_BALLOON_LAST_STATE.swap(state_tag, Ordering::AcqRel) != state_tag {
            let (icon_on, _icon_off) = ensure_tray_icons();
            let (b_on, b_off) = ensure_balloon_icons();
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
            nid.hWnd = hwnd;
            nid.uID = TRAY_ICON_UID;
            nid.uFlags = NIF_ICON | NIF_INFO;
            // Always keep the small tray/toast-header icon lit to prevent Windows 11 from caching the gray OFF icon!
            nid.hIcon = icon_on;
            // 100% in-memory portable dynamic notification icon matching exact DPI SM_CXICON
            // (replaces Windows' generic blue (i) circle with live ON/OFF bulb, zero Registry/files).
            nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
            nid.hBalloonIcon = if power { b_on } else { b_off };
            fill_wide_fixed(&mut nid.szInfoTitle, &title);
            fill_wide_fixed(&mut nid.szInfo, &body);
            if Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
                // Fallback to clean text-only toast (no blue (i)) if Shell rejects custom balloon icon
                nid.dwInfoFlags = 0;
                nid.hBalloonIcon = ptr::null_mut();
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            // Invalidate cached tray state because NIF_ICON above may differ from online.is_none() startup state
            if let Ok(mut last) = last_tray_state().lock() {
                *last = None;
            }
        }
    }
    trim_process_working_set();
    true
}

pub(super) unsafe fn tray_show_info_balloon(hwnd: HWND, title: &str, body: &str) {
    if G_AUDIT_MODE.load(Ordering::Relaxed)
        || hwnd.is_null()
        || !G_TRAY_INSTALLED.load(Ordering::Acquire)
    {
        return;
    }
    let (icon_on, _) = ensure_tray_icons();
    let (b_on, _) = ensure_balloon_icons();
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_UID;
    nid.uFlags = NIF_ICON | NIF_INFO;
    nid.hIcon = icon_on;
    nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
    nid.hBalloonIcon = b_on;
    fill_wide_fixed(&mut nid.szInfoTitle, title);
    fill_wide_fixed(&mut nid.szInfo, body);
    if Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
        nid.dwInfoFlags = 0;
        nid.hBalloonIcon = ptr::null_mut();
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
    if let Ok(mut last) = last_tray_state().lock() {
        *last = None;
    }
}

pub(super) unsafe fn tray_show_window(hwnd: HWND) {
    close_tray_flyout();
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return;
    }
    if IsIconic(hwnd) != 0 {
        ShowWindow(hwnd, SW_RESTORE);
    } else {
        ShowWindow(hwnd, SW_SHOW);
    }
    clamp_window_to_monitor_work_area(hwnd);
    SetForegroundWindow(hwnd);
    SetActiveWindow(hwnd);
    BringWindowToTop(hwnd);
    sync_live_sync_snapshot(hwnd);
}

pub(super) unsafe fn tray_toggle_window(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
        tray_hide_window(hwnd, false);
    } else {
        tray_show_window(hwnd);
    }
}

unsafe fn append_menu_item(menu: HMENU, flags: UINT, id: u16, label: &str) {
    let w = to_wide(label);
    let _ = AppendMenuW(menu, flags, id as usize, w.as_ptr());
}

/// Minimal native Win32 fallback context menu (only used if the persistent Quick Flyout window
/// ever fails to create; keeps zero duplicated submenu logic while guaranteeing tray access).
unsafe fn show_tray_context_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let visible = IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0;
    let toggle_label = if visible {
        t(TextKey::TrayHideWindow)
    } else {
        t(TextKey::TrayShowWindow)
    };
    let (busy, hotkeys_on, status_hdr) = UI.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|s| {
                let via = s.cfg.transport.to_ascii_uppercase();
                let vis = s.row_visual_status_at(s.cfg.active_bulb_index);
                let st = if vis.effective_power {
                    format!("ON {}%", s.bulb.brightness_pct)
                } else {
                    vis.badge_text.to_string()
                };
                (
                    s.busy,
                    s.cfg.global_hotkeys,
                    format!("{} [{st}]  |  Via: {via}", s.cfg.device_name),
                )
            })
            .unwrap_or((false, false, "SmartBulb-LAN".to_string()))
    });
    let act_flags = if busy { MF_STRING | MF_GRAYED } else { MF_STRING };
    let hk_flags = if hotkeys_on { MF_STRING | MF_CHECKED } else { MF_STRING };

    append_menu_item(menu, MF_STRING, ID_TRAY_TOGGLE_WIN, toggle_label);
    append_menu_item(menu, MF_STRING | MF_GRAYED, 0, &status_hdr);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    append_menu_item(menu, act_flags, ID_TRAY_POWER_ON, t(TextKey::BtnTurnOn));
    append_menu_item(menu, act_flags, ID_TRAY_POWER_OFF, t(TextKey::BtnTurnOff));
    append_menu_item(menu, act_flags, ID_TRAY_QUERY, t(TextKey::TrayReadState));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    append_menu_item(menu, hk_flags, ID_TRAY_TOGGLE_HOTKEYS, t(TextKey::TrayToggleHotkeys));
    append_menu_item(menu, MF_STRING, ID_TRAY_COPY_DIAG, t(TextKey::TrayCopyDiag));
    append_menu_item(menu, MF_STRING, ID_TRAY_ABOUT, t(TextKey::TrayAboutOptions));
    append_menu_item(menu, MF_STRING, ID_TRAY_EXIT, t(TextKey::TrayExit));
    let _ = SetMenuDefaultItem(menu, ID_TRAY_TOGGLE_WIN as UINT, 0);

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        ptr::null(),
    );
    let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
    let _ = DestroyMenu(menu);
}

static LAST_TRAY_DBLCLK: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

pub(super) unsafe fn handle_tray_message(hwnd: HWND, lparam: LPARAM) {
    let ev = (lparam & 0xFFFF) as UINT;
    if !matches!(ev, WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_CONTEXTMENU) {
        return;
    }
    // If a modal dialog (MessageBoxW / ChooseColorW / GetOpenFileNameW) currently disables the main
    // window, bring the modal popup to the foreground instead of hiding/toggling or opening a menu!
    if IsWindowEnabled(hwnd) == 0 {
        let popup = GetLastActivePopup(hwnd);
        if !popup.is_null() && IsWindow(popup) != 0 {
            SetForegroundWindow(popup);
        }
        return;
    }
    let dbl_lock = LAST_TRAY_DBLCLK.get_or_init(|| Mutex::new(None));
    match ev {
        WM_LBUTTONDBLCLK => {
            close_tray_flyout();
            if let Ok(mut ts) = dbl_lock.lock() {
                *ts = Some(Instant::now());
            }
            tray_show_window(hwnd);
        }
        WM_LBUTTONUP => {
            close_tray_flyout();
            // Suppress the trailing WM_LBUTTONUP right after WM_LBUTTONDBLCLK so double-clicking
            // never toggles Show -> Hide -> Show.
            if let Ok(ts) = dbl_lock.lock() {
                if ts.is_some_and(|t| t.elapsed() < Duration::from_millis(450)) {
                    return;
                }
            }
            tray_toggle_window(hwnd);
        }
        WM_RBUTTONUP | WM_CONTEXTMENU if !flyout_was_just_dismissed() && !open_tray_flyout(hwnd) => {
            show_tray_context_menu(hwnd);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tray_tests {
    use super::*;

    #[test]
    fn test_tray_balloon_copy_reflects_power_state_and_fits_win32_limits() {
        let (t_on, b_on) = format_tray_balloon_copy(true, "colour", 50);
        assert!(t_on.contains("Bulb ON"));
        assert!(b_on.contains("colour 50%"));
        assert!(b_on.contains("Exit SmartBulb-LAN"));
        assert!(t_on.encode_utf16().count() < 64);
        assert!(b_on.encode_utf16().count() < 256);

        let (t_off, b_off) = format_tray_balloon_copy(false, "white", 100);
        assert!(t_off.contains("Bulb OFF"));
        assert!(b_off.contains("Bulb is OFF"));
        assert!(b_off.contains("Exit SmartBulb-LAN"));
        assert!(t_off.encode_utf16().count() < 64);
        assert!(b_off.encode_utf16().count() < 256);

        let (_, b_empty) = format_tray_balloon_copy(true, "  ", 75);
        assert!(b_empty.contains("white 75%"));
    }
}
