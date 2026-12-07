use super::*;

const HELP_TEXT: &str = "\
==============================================================================\r\n\
 SmartBulb-LAN (Rust) — LOCAL WI-FI LAN + OFFICIAL BYOK CLOUD + BLUETOOTH LE\r\n\
==============================================================================\r\n\
\r\n\
[1] QUICK START (100% LOCAL LAN — < 20 ms, ZERO CLOUD DEPENDENCY!)\r\n\
------------------------------------------------------------------------------\r\n\
  1. Pair your Tuya-compatible smart bulb once with its mobile app so it\r\n\
     joins your 2.4 GHz Wi-Fi network.\r\n\
  2. Obtain your Device ID & 16-char Local Key:\r\n\
     - Click [Cloud / QR Setup] and enter your own free Tuya Developer\r\n\
       project credentials (developer.tuya.com -> Access ID & Access Secret),\r\n\
       then click [Detect Servers] & [Fetch Devices & Keys], OR enter them manually.\r\n\
  3. Click [Scan LAN] (UDP 6666/6667/7000 + parallel TCP 6668 /24 sweep).\r\n\
  4. Leave 'Via: LAN'. All fields, dropdowns & subwindows auto-save!\r\n\
\r\n\
[2] REMOTE INTERNET CONTROL (OFFICIAL BYOK OPENAPI OR OPTIONAL BYOC QR)\r\n\
------------------------------------------------------------------------------\r\n\
  * Primary (free for everyone): open [Cloud / QR Setup] and enter your own\r\n\
    developer.tuya.com Access ID & Access Secret (BYOK).\r\n\
  * Optional BYOC QR Login: click [QR Login (Optional BYOC)] inside\r\n\
    [Cloud / QR Setup] and supply your own tuya-device-sharing-sdk Client ID,\r\n\
    Schema, User Code (and optional target Device ID).\r\n\
  * Zero hardcoded third-party credentials: all keys & tokens stay strictly\r\n\
    local inside smartbulb_config.json.\r\n\
\r\n\
[3] SEPARATE [Read State] vs [Sync Specs] & SMART CONTROLS\r\n\
------------------------------------------------------------------------------\r\n\
  * [Read State] follows [Via:] (Auto: LAN -> BLE -> Cloud QR -> Tuya Dev): reads live\r\n\
    bulb state (ON/OFF, brightness, white temp, RGB color, scene, timer).\r\n\
  * [Sync Specs] follows [Sync:] (Auto: Cloud QR -> Tuya Dev -> LAN -> BLE): synchronizes\r\n\
    your bulb's structural DeviceProfile (DP IDs v1 1..7 vs v2 20..26, min/max\r\n\
    scales, RGB/CCT/Scene/Timer capabilities) AND auto-detects the bulb's Name &\r\n\
    Model (official name/product/model from Cloud QR or Tuya Dev, plus offline\r\n\
    productKey/protocol hints from LAN & BLE — never overwriting custom names!).\r\n\
  * Cloud QR vs Tuya Dev: choose 'Cloud QR' (BYOC Smart Life / Tuya Smart session)\r\n\
    or 'Tuya Dev' (developer.tuya.com OpenAPI) independently in both [Via:] and [Sync:].\r\n\
  * Cloud Profile Lock: once synced from Tuya Cloud, your bulb's exact DP\r\n\
    schema stays locked even after [Clear Developer Keys] — LAN/BLE will NEVER\r\n\
    overwrite it unless you explicitly switch to [Sync: LAN]/[Sync: BLE] or\r\n\
    change to a different Device ID.\r\n\
  * Auto-Save, EnvelopeV1 Vault & Backups: every field, dropdown, custom color &\r\n\
    subwindow saves automatically (sealing secrets in AES-256-GCM + AAD EnvelopeV1\r\n\
    wrapped by Windows DPAPI). Use [Export Config] / [Import Config] or CLI\r\n\
    `export-config --encrypted` (PBKDF2-SHA256 600k) to migrate safely across PCs!\r\n\
  * Firmware OTA (in [Cloud / QR Setup]): inspect firmware versions\r\n\
    ([Check Firmware]) or start a confirmed OTA update ([Update Firmware]).\r\n\
  * Smart Brightness: respects current mode — adjusts RGB HSV brightness in\r\n\
    COLOR mode, scales all scene units in SCENE mode (never kicks you out to\r\n\
    static white!), and adjusts white brightness in WHITE mode.\r\n\
  * Two-Screen Multi-Bulb Dashboard & Selected Group Control:\r\n\
    - Screen 1 (My Smart Bulbs): central home for discovery & setup ([Refresh All],\r\n\
      [Scan LAN], [Cloud / QR Setup], [Pair / BLE], [+ Add Bulb], [Export/Import]).\r\n\
      Switching [Via:] automatically filters the list to bulbs controllable via that\r\n\
      transport (LAN, Cloud QR, Tuya Dev, BLE — multi-transport bulbs appear in every\r\n\
      matching Via; [Via: Auto] shows all saved bulbs). Lists bulbs with live glowing\r\n\
      ON / dim OFF icons, inline [Rename], instant [Turn ON/OFF], [ ] checkboxes for\r\n\
      Group Control / [Remove Sel], and [Controls >] (or double-click) per bulb.\r\n\
    - Screen 2 (Clean Lighting Controls — Individual or Selected Group): zero setup\r\n\
      clutter! Control Power, Smart Brightness, White Temp, RGB Color, Scenes, Timer,\r\n\
      Raw DP, [Read State], and [Sync Specs] either for 1 bulb OR simultaneously in\r\n\
      parallel for any 2+ checked bulbs ([Control Group (N) ->]). In Group Control,\r\n\
      click [Per-Bulb Via...] to optionally enable an individual Via per bulb (e.g.\r\n\
      1 bulb over LAN while the rest follow Group Cloud!). Click [<- Bulbs] anytime.\r\n\
  * System Tray Quick Control Flyout & Live Sync: clicking [X] automatically hides\r\n\
    SmartBulb-LAN to the Windows System Tray (or launch `SmartBulbLAN.exe --tray`)\r\n\
    with a live ON/OFF lightbulb icon near the clock (~1-4 MB RAM). Left-click toggles\r\n\
    the main window; right-click opens the persistent Quick Control Flyout where you\r\n\
    can check multiple bulbs without closing the popup, toggle ON/OFF, White Presets,\r\n\
    Brightness, RGB Colors, Scenes, Refresh, Open Full Window, About, or Exit.\r\n\
  * Automatic Background Live Sync (Phone App / Alexa / Wall Switch -> PC):\r\n\
    toggle [Live Sync: ON/OFF] in the bottom bar. Uses instant non-blocking LAN TCP\r\n\
    push (<50ms) with fast 350ms handoff reconnect, plus adaptive Batch Cloud sync\r\n\
    (OpenAPI v2.0 / Cloud QR batch: 2s foreground, 5s background, 25s in Tray).\r\n\
  * Energy Monitor & Bulb Info (GUI [Energy & Info] & CLI `energy` / `device-info`):\r\n\
    tracks real-time wattage (hardware `cur_power` DP when available or calibrated LED\r\n\
    model), Daily (24h) / Weekly (7d) / Monthly (30d) / Yearly (12m) charts, cost in\r\n\
    your chosen currency ($ / R$ / EUR / GBP) from your kWh tariff, 7-day Cloud history\r\n\
    backfill (`energy --sync-cloud`), and full technical diagnostics (LAN IP:Port,\r\n\
    WAN IP, Device ID, Wi-Fi/BLE MAC, RSSI, Time Zone & Firmware).\r\n\
  * Options, Multi-Language & Productivity (GUI [About / Options] & Keyboard):\r\n\
    - Live EN / PT-BR interface switching (with OS Auto-Detect; CLI `lang`).\r\n\
    - In-app shortcuts: F5 (Read/Refresh), F1 (Quick Guide), Ctrl+T (Dark/Light),\r\n\
      Ctrl+E (Energy & Info), ESC (close dialog or return Screen 2 -> Screen 1).\r\n\
    - Opt-in Global Hotkeys (default OFF): Ctrl+Alt+L (toggle), Ctrl+Alt+Up/Down.\r\n\
    - Opt-in Start with Windows (default OFF): creates a standard Startup .lnk -> --tray\r\n\
      with ZERO Windows Registry writes.\r\n\
    - 1-Click Copy Redacted Diagnostics (`diag-report`): strips all IPs, MACs, IDs,\r\n\
      Local Keys & tokens before pasting into GitHub Issues.\r\n\
  * Cloud Tools, Demo Lab & Zero-File 2FA AI / MCP Access:\r\n\
    - [Cloud Tools]: Smart Life Tap-to-Run Scenes (`qr-scenes` / `qr-scene-run`),\r\n\
      Cloud-Lock LAN-only privacy (`cloud-lock`), bidirectional Cloud Rename\r\n\
      (`bulb-rename --cloud`), Offline State Queue (`queue-state`), and Insights.\r\n\
    - Virtual Lab (`SmartBulbLAN.exe --demo`): realistic local Tuya v3.5 virtual bulbs\r\n\
      (zero hardware needed, zero disk writes to your real config).\r\n\
    - AI Access & MCP (`[AI Access (2FA)...]` in Options, or CLI `ai-auth` / `mcp`):\r\n\
      OFF by default with ZERO `.tok` files on disk and ZERO bypass for `--demo`.\r\n\
      Requires explicit human acceptance of responsibility terms, 60-bit Base32 2FA\r\n\
      code held strictly in RAM (`Zeroizing`), masked by default (`••••-••••-••••`),\r\n\
      Windows DWM anti-capture shield (`WDA_EXCLUDEFROMCAPTURE`), physical-TTY-only\r\n\
      CLI (`CONIN$` / `/dev/tty`), 5-attempt automatic lockout, and 5 granular tiers.\r\n\
  * ENTER key works in Brightness, White Temp, Timer, Raw DP, and config fields.\r\n\
  * Sliders preview live while dragging and send cleanly on mouse release.\r\n\
  * [Pair / BLE] provides BLE Scanner, Deep BLE GATT Diagnostics (0x1910),\r\n\
    and phone-free Wi-Fi Provisioning to Tuya Developer (BYOK) via BLE or AP\r\n\
    hotspot (for Smart Life / Cloud QR, pair in the phone app and import via\r\n\
    [Cloud / QR Setup]).\r\n\
\r\n\
[4] LICENSE & OPEN-SOURCE CREDITS\r\n\
------------------------------------------------------------------------------\r\n\
  * Copyright (c) 2026 Jaefferson Queiroz — Licensed under the MIT License.\r\n\
  * Repository: https://github.com/v87bo/SmartBulb-LAN\r\n\
  * Built with pure-Rust open-source crates (MIT / Apache-2.0 / BSD-3-Clause):\r\n\
    RustCrypto (aes, aes-gcm, cbc, md-5, sha2, hmac, p256, zeroize), magic-akari/ecb,\r\n\
    rust-random (getrandom, rand_core), dalek-cryptography/subtle (BSD-3-Clause),\r\n\
    Microsoft windows-rs, serde/serde_json, crc32fast, and qrcode-rust.\r\n\
  * Protocol references: TuyaOpen (tuya-ble-sdk, tuya-device-sharing-sdk),\r\n\
    TinyTuya, TuyaAPI, Home Assistant/LocalTuya, and IETF RFC 4279/5246.\r\n\
  * Full third-party copyright notices & license texts: THIRD_PARTY_NOTICES.md.\r\n";

unsafe extern "system" fn help_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let pad = sc(10, G_SCALE_PCT.load(Ordering::Relaxed));
            let font = G_FONT_MONO.load(Ordering::Relaxed) as HFONT;
            let h_edit = create_child(
                hwnd,
                "EDIT",
                HELP_TEXT,
                WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY,
                pad,
                pad,
                (cr.right - cr.left - pad * 2).max(100),
                (cr.bottom - cr.top - pad * 2).max(100),
                ID_HELP_EDIT,
                font,
            );
            G_HELP_EDIT.store(h_edit as usize, Ordering::Release);
            0
        }
        WM_SIZE => {
            let h_edit = G_HELP_EDIT.load(Ordering::Acquire) as HWND;
            if !h_edit.is_null() {
                let mut cr = RECT::default();
                GetClientRect(hwnd, &mut cr);
                let pad = sc(10, G_SCALE_PCT.load(Ordering::Relaxed));
                MoveWindow(h_edit, pad, pad, (cr.right - cr.left - pad * 2).max(100), (cr.bottom - cr.top - pad * 2).max(100), 1);
            }
            0
        }
        WM_ERASEBKGND => {
            let hdc = wparam as HDC;
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let br = CreateSolidBrush(col_bg());
            FillRect(hdc, &cr, br);
            DeleteObject(br);
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
        }
        WM_CLOSE => {
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_HELP_HWND.store(0, Ordering::Release);
            G_HELP_EDIT.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_help_window(owner: HWND) {
    let existing = G_HELP_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbHelpWinClass");
    if !G_HELP_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(help_wnd_proc),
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
            G_HELP_REG.store(true, Ordering::Release);
        }
    }
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    let w = sc(740, p).min(wa.right - wa.left - 32).max(500);
    let h = sc(540, p).min(wa.bottom - wa.top - 32).max(380);
    let x = wa.left + ((wa.right - wa.left) - w) / 2;
    let y = wa.top + ((wa.bottom - wa.top) - h) / 2;

    let title = to_wide("Quick Guide — SmartBulb-LAN");
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let hw = CreateWindowExW(0, cls_name.as_ptr(), title.as_ptr(), style, x.max(wa.left), y.max(wa.top), w, h, real_owner, ptr::null_mut(), hinst, ptr::null_mut());
    if !hw.is_null() {
        G_HELP_HWND.store(hw as usize, Ordering::Release);
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
