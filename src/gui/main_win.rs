use super::*;

// =========================================================================
// MAIN WINDOW PROCEDURE
// =========================================================================

#[inline]
fn should_destroy_on_wm_close(audit_mode: bool, hid_to_tray: bool) -> bool {
    audit_mode || !hid_to_tray
}

unsafe fn exit_main_window(hwnd: HWND) {
    autosave_adv_fields(false);
    autosave_cloud_fields(false);
    autosave_qr_fields(false);
    autosave_main_fields(false);
    DestroyWindow(hwnd);
}

pub(super) unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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

            let cfg = if G_AUDIT_MODE.load(Ordering::Relaxed) {
                audit_demo_config()
            } else if G_DEMO_MODE.load(Ordering::Relaxed) {
                crate::sim_bulb::start_global_demo_lab().unwrap_or_else(|_| audit_demo_config())
            } else {
                load_config()
            };
            set_theme_from_str(&cfg.theme);
            if !G_AUDIT_MODE.load(Ordering::Relaxed) && !G_LANG_OVERRIDE.load(Ordering::Acquire) {
                i18n::set_active_lang_from_config(&cfg.language);
            }
            crate::energy::set_energy_monitoring_enabled(cfg.energy_monitoring);

            let f_title = create_font(-s(19), FW_BOLD, "Segoe UI");
            let f_bold = create_font(-s(13), FW_BOLD, "Segoe UI");
            let f_ui = create_font(-s(13), FW_NORMAL, "Segoe UI");
            let f_mono = create_font(-s(12), FW_NORMAL, "Consolas");
            let br_input = CreateSolidBrush(col_input_bg());
            let br_card = CreateSolidBrush(col_card());

            G_BRUSH_INPUT.store(br_input as usize, Ordering::Release);
            G_BRUSH_CARD.store(br_card as usize, Ordering::Release);
            G_FONT_BOLD.store(f_bold as usize, Ordering::Release);
            G_FONT_MONO.store(f_mono as usize, Ordering::Release);
            G_FONT_UI.store(f_ui as usize, Ordering::Release);
            let mut action_btns: Vec<usize> = Vec::new();
            let mut mk_btn = |x: i32, y: i32, w: i32, h: i32, id: u16, lockable: bool| -> HWND {
                let bh = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(x), s(y), s(w), s(h), id, f_bold);
                if lockable {
                    action_btns.push(bh as usize);
                }
                bh
            };

            let h_btn_ai_revoke = mk_btn(636, 21, 70, 34, ID_BTN_AI_REVOKE, false);
            if !ai_consent::is_active() {
                ShowWindow(h_btn_ai_revoke, SW_HIDE);
            }
            let h_btn_theme = mk_btn(712, 21, 78, 34, ID_BTN_THEME, false);
            let h_btn_help = mk_btn(796, 21, 76, 34, ID_BTN_HELP, false);

            // =================================================================
            // TELA 1 (HOME DASHBOARD) CONTROLS — GLOBAL SETUP, RENAME & GROUP
            // =================================================================
            let h_home_refresh = mk_btn(26, 98, 122, 28, ID_HOME_BTN_REFRESH_ALL, true);
            let h_home_scan = mk_btn(156, 98, 108, 28, ID_HOME_BTN_SCAN_LAN, true);
            let h_home_cloud = mk_btn(272, 98, 164, 28, ID_HOME_BTN_CLOUD, false);
            let h_home_ble = mk_btn(444, 98, 116, 28, ID_HOME_BTN_BLE, false);
            let h_home_add = mk_btn(568, 98, 118, 28, ID_HOME_BTN_ADD, true);

            let h_home_scroll_up = mk_btn(840, 169, 34, 150, ID_HOME_BTN_SCROLL_UP, false);
            let h_home_scroll_dn = mk_btn(840, 331, 34, 150, ID_HOME_BTN_SCROLL_DN, false);

            let h_home_sel_all = mk_btn(26, 514, 108, 28, ID_HOME_BTN_SEL_ALL, false);
            let h_home_rem_sel = mk_btn(140, 514, 116, 28, ID_HOME_BTN_REM_SEL, false);
            let h_home_group_open = mk_btn(608, 513, 266, 30, ID_HOME_BTN_GROUP_OPEN, false);

            let h_home_rename_edit = create_child(hwnd, "EDIT", "", WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(114), s(HOME_ROW_TOP_BASE + 6), s(308), s(24), ID_HOME_RENAME_EDIT, f_ui);
            ShowWindow(h_home_rename_edit, SW_HIDE);

            let mut home_row_sel = [0usize; HOME_VISIBLE_ROWS];
            let mut home_row_ren = [0usize; HOME_VISIBLE_ROWS];
            let mut home_row_pwr = [0usize; HOME_VISIBLE_ROWS];
            let mut home_row_open = [0usize; HOME_VISIBLE_ROWS];
            for slot in 0..HOME_VISIBLE_ROWS {
                let row_top = HOME_ROW_TOP_BASE + (slot as i32) * HOME_ROW_STRIDE_BASE;
                home_row_sel[slot] = mk_btn(36, row_top + 16, 26, 26, ID_HOME_ROW_SEL_BASE + slot as u16, false) as usize;
                home_row_ren[slot] = mk_btn(520, row_top + 12, 76, 34, ID_HOME_ROW_REN_BASE + slot as u16, false) as usize;
                home_row_pwr[slot] = mk_btn(602, row_top + 12, 102, 34, ID_HOME_ROW_PWR_BASE + slot as u16, true) as usize;
                home_row_open[slot] = mk_btn(710, row_top + 12, 116, 34, ID_HOME_ROW_OPEN_BASE + slot as u16, false) as usize;
            }

            // =================================================================
            // TELA 2 (DETAIL: CLEAN LIGHTING CONTROLS — INDIVIDUAL OR GROUP)
            // =================================================================
            // Card 1 Row 1A: Back to Home + Read State + Sync Specs + Shared Via / Sync + Group Per-Bulb Via
            let h_btn_back = mk_btn(26, 103, 98, 28, ID_BTN_BACK_HOME, false);
            let h_btn_qry = mk_btn(132, 103, 100, 28, ID_BTN_QUERY, true);
            let h_btn_sync = mk_btn(240, 103, 106, 28, ID_BTN_SYNC_SPECS, true);
            let h_btn_routes = mk_btn(698, 103, 176, 28, ID_BTN_GROUP_ROUTES, false);

            let h_via = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(754), s(100), s(120), s(170), ID_COMBO_VIA, f_ui);
            let h_sync = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(540), s(105), s(100), s(170), ID_COMBO_SYNC, f_ui);
            for item in ["Auto", "LAN", "Cloud QR", "Tuya Dev", "BLE"] {
                let w = to_wide(item);
                SendMessageW(h_via, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
                SendMessageW(h_sync, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let via_sel = match cfg.transport.as_str() {
                "lan" => 1,
                "qr" => 2,
                "dev" => 3,
                "ble" => 4,
                _ => 0,
            };
            SendMessageW(h_via, CB_SETCURSEL, via_sel, 0);
            let sync_sel = match cfg.sync_transport.as_str() {
                "lan" => 1,
                "qr" => 2,
                "dev" => 3,
                "ble" => 4,
                _ => 0,
            };
            SendMessageW(h_sync, CB_SETCURSEL, sync_sel, 0);

            // Card 1 Row 1B (Individual mode only): Technical connection inputs
            let h_ip = create_child(hwnd, "EDIT", &cfg.ip, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(74), s(142), s(116), s(24), ID_EDIT_IP, f_mono);
            let h_devid = create_child(hwnd, "EDIT", &cfg.device_id, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(270), s(142), s(184), s(24), ID_EDIT_DEVID, f_mono);
            let h_localkey = create_child(hwnd, "EDIT", &cfg.local_key, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(536), s(142), s(170), s(24), ID_EDIT_LOCALKEY, f_mono);
            let h_proto = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(758), s(141), s(116), s(140), ID_COMBO_PROTO, f_ui);
            for item in ["auto", "3.5", "3.4", "3.3"] {
                let w = to_wide(item);
                SendMessageW(h_proto, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let pr_sel = match cfg.protocol_version.as_str() { "3.5" => 1, "3.4" => 2, "3.3" => 3, _ => 0 };
            SendMessageW(h_proto, CB_SETCURSEL, pr_sel, 0);

            // Card 2 (188..354): Power + Brightness + Temp
            let h_btn_on = mk_btn(26, 222, 178, 34, ID_BTN_POWER_ON, true);
            let h_btn_off = mk_btn(212, 222, 134, 34, ID_BTN_POWER_OFF, true);
            let h_btn_wh = mk_btn(354, 222, 136, 34, ID_BTN_APPLY_WHITE, true);

            let h_br_10 = mk_btn(504, 225, 64, 28, ID_BTN_BR_10, true);
            let h_br_25 = mk_btn(574, 225, 64, 28, ID_BTN_BR_25, true);
            let h_br_50 = mk_btn(644, 225, 64, 28, ID_BTN_BR_50, true);
            let h_br_75 = mk_btn(714, 225, 64, 28, ID_BTN_BR_75, true);
            let h_br_100 = mk_btn(784, 225, 90, 28, ID_BTN_BR_100, true);

            let h_slider_bright = create_child(hwnd, "msctls_trackbar32", "", TBS_HORZ | TBS_NOTICKS | WS_TABSTOP, s(112), s(268), s(684), s(28), ID_SLIDER_BRIGHT, ptr::null_mut());
            SendMessageW(h_slider_bright, TBM_SETRANGEMIN, 0, 1);
            SendMessageW(h_slider_bright, TBM_SETRANGEMAX, 0, 100);
            SendMessageW(h_slider_bright, TBM_SETPOS, 1, 100);
            let h_bright = create_child(hwnd, "EDIT", "100", WS_BORDER | ES_NUMBER | ES_CENTER | WS_TABSTOP, s(804), s(270), s(46), s(24), ID_EDIT_BRIGHT, f_mono);

            let h_tp_2700 = mk_btn(86, 310, 64, 28, ID_BTN_TEMP_2700, true);
            let h_tp_4500 = mk_btn(156, 310, 64, 28, ID_BTN_TEMP_4500, true);
            let h_tp_6500 = mk_btn(226, 310, 64, 28, ID_BTN_TEMP_6500, true);
            let h_slider_temp = create_child(hwnd, "msctls_trackbar32", "", TBS_HORZ | TBS_NOTICKS | WS_TABSTOP, s(300), s(310), s(496), s(28), ID_SLIDER_TEMP, ptr::null_mut());
            SendMessageW(h_slider_temp, TBM_SETRANGEMIN, 0, 0);
            SendMessageW(h_slider_temp, TBM_SETRANGEMAX, 0, 100);
            SendMessageW(h_slider_temp, TBM_SETPOS, 1, 50);
            let h_temp = create_child(hwnd, "EDIT", "50", WS_BORDER | ES_NUMBER | ES_CENTER | WS_TABSTOP, s(804), s(312), s(46), s(24), ID_EDIT_TEMP, f_mono);

            // Card 3 (364..544): RGB Color, Scenes, Timer & Raw DP
            let h_btn_pick = mk_btn(26, 398, 160, 32, ID_BTN_COLOR_PICK, true);
            let h_c_red = mk_btn(242, 398, 73, 32, ID_BTN_COL_RED, true);
            let h_c_org = mk_btn(321, 398, 73, 32, ID_BTN_COL_ORANGE, true);
            let h_c_yel = mk_btn(400, 398, 73, 32, ID_BTN_COL_YELLOW, true);
            let h_c_grn = mk_btn(479, 398, 73, 32, ID_BTN_COL_GREEN, true);
            let h_c_cyn = mk_btn(558, 398, 73, 32, ID_BTN_COL_CYAN, true);
            let h_c_blu = mk_btn(637, 398, 73, 32, ID_BTN_COL_BLUE, true);
            let h_c_pur = mk_btn(716, 398, 73, 32, ID_BTN_COL_PURPLE, true);
            let h_c_pnk = mk_btn(795, 398, 79, 32, ID_BTN_COL_PINK, true);

            let h_scene = create_child(hwnd, "COMBOBOX", "", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, s(68), s(448), s(230), s(220), ID_COMBO_SCENE, f_ui);
            for sc_p in SCENE_PRESETS {
                let w = to_wide(sc_p.name);
                SendMessageW(h_scene, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            SendMessageW(h_scene, CB_SETCURSEL, 0, 0);
            let h_btn_scn = mk_btn(304, 446, 106, 30, ID_BTN_APPLY_SCENE, true);

            let h_timer = create_child(hwnd, "EDIT", "30", WS_BORDER | ES_NUMBER | ES_CENTER | WS_TABSTOP, s(506), s(449), s(46), s(24), ID_EDIT_TIMER, f_mono);
            let h_btn_tmr = mk_btn(558, 446, 84, 30, ID_BTN_SET_TIMER, true);
            let h_tmr_15 = mk_btn(648, 446, 50, 30, ID_BTN_TIMER_15, true);
            let h_tmr_60 = mk_btn(704, 446, 50, 30, ID_BTN_TIMER_60, true);
            let h_tmr_0 = mk_btn(760, 446, 114, 30, ID_BTN_TIMER_0, true);

            let bright_ctrls = vec![
                h_br_10 as usize, h_br_25 as usize, h_br_50 as usize, h_br_75 as usize, h_br_100 as usize,
                h_slider_bright as usize, h_bright as usize,
            ];
            let temp_ctrls = vec![
                h_tp_2700 as usize, h_tp_4500 as usize, h_tp_6500 as usize,
                h_slider_temp as usize, h_temp as usize,
            ];
            let colour_ctrls = vec![
                h_btn_pick as usize, h_c_red as usize, h_c_org as usize, h_c_yel as usize,
                h_c_grn as usize, h_c_cyn as usize, h_c_blu as usize, h_c_pur as usize, h_c_pnk as usize,
            ];
            let scene_ctrls = vec![h_scene as usize, h_btn_scn as usize];
            let timer_ctrls = vec![
                h_timer as usize, h_btn_tmr as usize, h_tmr_15 as usize, h_tmr_60 as usize, h_tmr_0 as usize,
            ];

            let h_raw_id = create_child(hwnd, "EDIT", "20", WS_BORDER | ES_AUTOHSCROLL | ES_CENTER | WS_TABSTOP, s(108), s(498), s(46), s(24), ID_EDIT_RAW_ID, f_mono);
            let h_raw_val = create_child(hwnd, "EDIT", "true", WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, s(316), s(498), s(236), s(24), ID_EDIT_RAW_VAL, f_mono);
            let h_btn_raw = mk_btn(560, 496, 102, 28, ID_BTN_SEND_RAW, true);
            let h_btn_toggle_raw_dp = mk_btn(26, 496, 134, 28, ID_BTN_TOGGLE_RAW_DP, false);

            // Collapsible Activity Log toggle, Save Log, Live Sync, Energy & Info, and Cloud Tools (always visible on Tela 1 & 2)
            let h_btn_toggle_log = mk_btn(16, 559, 72, 22, ID_BTN_TOGGLE_LOG, false);
            let h_btn_save_log = mk_btn(92, 559, 76, 22, ID_BTN_SAVE_LOG, false);
            let h_btn_live_sync = mk_btn(172, 559, 104, 22, ID_BTN_LIVE_SYNC, false);
            let h_btn_energy_info = mk_btn(280, 559, 106, 22, ID_BTN_ENERGY_INFO, false);
            let h_btn_cloud_tools = mk_btn(390, 559, 94, 22, ID_BTN_CLOUD_TOOLS, false);
            // Global app/backup footer buttons live exclusively on Tela 1
            let h_btn_about = mk_btn(552, 559, 118, 22, ID_BTN_ABOUT, false);
            let h_btn_export = mk_btn(674, 559, 102, 22, ID_BTN_EXPORT_CFG, false);
            let h_btn_import = mk_btn(780, 559, 104, 22, ID_BTN_IMPORT_CFG, true);

            let home_ctrls = vec![
                h_home_refresh as usize,
                h_home_scan as usize,
                h_home_cloud as usize,
                h_home_ble as usize,
                h_home_add as usize,
                h_home_sel_all as usize,
                h_home_rem_sel as usize,
                h_home_group_open as usize,
                h_btn_about as usize,
                h_btn_export as usize,
                h_btn_import as usize,
            ];

            let h_log = create_child(
                hwnd,
                "EDIT",
                "",
                WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY,
                s(16),
                s(585),
                s(868),
                s(103),
                ID_EDIT_LOG,
                f_mono,
            );

            let detail_common_ctrls = vec![
                h_btn_back as usize,
                h_btn_qry as usize,
                h_btn_sync as usize,
                h_btn_on as usize,
                h_btn_off as usize,
                h_btn_wh as usize,
                h_br_10 as usize,
                h_br_25 as usize,
                h_br_50 as usize,
                h_br_75 as usize,
                h_br_100 as usize,
                h_slider_bright as usize,
                h_bright as usize,
                h_tp_2700 as usize,
                h_tp_4500 as usize,
                h_tp_6500 as usize,
                h_slider_temp as usize,
                h_temp as usize,
                h_btn_pick as usize,
                h_c_red as usize,
                h_c_org as usize,
                h_c_yel as usize,
                h_c_grn as usize,
                h_c_cyn as usize,
                h_c_blu as usize,
                h_c_pur as usize,
                h_c_pnk as usize,
                h_scene as usize,
                h_btn_scn as usize,
                h_timer as usize,
                h_btn_tmr as usize,
                h_tmr_15 as usize,
                h_tmr_60 as usize,
                h_tmr_0 as usize,
                h_btn_toggle_raw_dp as usize,
            ];
            let detail_single_only_ctrls = vec![
                h_ip as usize,
                h_devid as usize,
                h_localkey as usize,
                h_proto as usize,
            ];
            let detail_group_only_ctrls = vec![h_btn_routes as usize];

            let h_tip = create_tooltip_window(hwnd, p);
            if !h_tip.is_null() {
                add_tooltip(h_tip, hwnd, h_btn_theme, "Switch instantly between Dark UI and Light UI across all windows (auto-saved).");
                add_tooltip(h_tip, hwnd, h_btn_help, "Open Quick Guide (LAN, Cloud QR, Tuya Dev, BLE, Multi-Bulb Dashboard, System Tray, shortcuts & DPs).");
                add_tooltip(h_tip, hwnd, h_btn_energy_info, "Open Energy Monitor (Daily/Weekly/Monthly/Yearly charts + configurable currency cost — can be paused inside) & Bulb Technical Info.");
                add_tooltip(h_tip, hwnd, h_btn_cloud_tools, "Open Cloud Tools (Smart Life Tap-to-Run Scenes, Cloud-Lock LAN-only privacy freeze, bidirectional Cloud Rename, Offline State Queue & Forensic Insights).");
                add_tooltip(h_tip, hwnd, h_home_refresh, "Read live ON/OFF state, brightness & color of ALL configured bulbs in parallel. In Via: LAN, also listens for new LAN bulbs & DHCP IP updates automatically!");
                add_tooltip(h_tip, hwnd, h_home_scan, "Discover bulbs on local Wi-Fi (Cloud/BLE MAC Layer-2 ARP + UDP 6666/6667/7000 + parallel TCP 6668 port probe).");
                add_tooltip(h_tip, hwnd, h_ip, "Local LAN IP (optional :port, default 6668). Auto-discovered via [Scan LAN], [Cloud / QR Setup], or [Sync Specs]!");
                add_tooltip(h_tip, hwnd, h_home_cloud, "Configure free Tuya Developer OpenAPI keys (BYOK) or BYOC QR Login and fetch all bulbs from your account.");
                add_tooltip(h_tip, hwnd, h_home_ble, "Pair a new bulb directly to your Tuya Developer (BYOK) account via Bluetooth LE or AP hotspot (no phone!), plus BLE Scanner & Diagnostics.");
                add_tooltip(h_tip, hwnd, h_home_add, "Add a new bulb slot and open its connection screen.");
                add_tooltip(h_tip, hwnd, h_home_sel_all, "Select or deselect all bulbs.");
                add_tooltip(h_tip, hwnd, h_home_rem_sel, "Remove checked bulb(s) from your local saved list (at least 1 bulb must remain).");
                add_tooltip(h_tip, hwnd, h_home_group_open, "Open the Group Control screen to control all checked bulbs simultaneously in parallel!");
                add_tooltip(h_tip, hwnd, h_home_rename_edit, "Type the new bulb name and press ENTER (or click Save). Press ESC to cancel.");
                for slot in 0..HOME_VISIBLE_ROWS {
                    add_tooltip(h_tip, hwnd, home_row_sel[slot] as HWND, "Check to select this bulb for Group Control or removal.");
                    add_tooltip(h_tip, hwnd, home_row_ren[slot] as HWND, "Rename this bulb inline right on the dashboard (ENTER saves, ESC cancels).");
                    add_tooltip(h_tip, hwnd, home_row_pwr[slot] as HWND, "Quickly turn this bulb ON or OFF right from the dashboard.");
                    add_tooltip(h_tip, hwnd, home_row_open[slot] as HWND, "Open full individual controls (brightness, white temp, RGB color, scenes, timer & connection) for this bulb.");
                }
                add_tooltip(h_tip, hwnd, h_btn_back, "Return to the My Bulbs dashboard.");
                add_tooltip(h_tip, hwnd, h_btn_qry, "Read live state (ON/OFF, brightness, color, white temp, scene, timer) for the active bulb or selected group.");
                add_tooltip(h_tip, hwnd, h_btn_sync, "Sync structural DeviceProfile (DP IDs, min/max scales, capabilities, Name & Model) using [Sync:] transport.");
                add_tooltip(h_tip, hwnd, h_btn_routes, "Optional: enable an individual Via (LAN / Cloud QR / Tuya Dev / BLE) for specific bulbs in this group!");
                add_tooltip(h_tip, hwnd, h_btn_toggle_log, "Hide or show the bottom Activity Log panel (auto-saved). Logs keep recording even while hidden.");
                add_tooltip(h_tip, hwnd, h_btn_save_log, "Save a redacted Bug Report (.txt) with environment, last 250 logs & Flight Recorder spans (zero secrets).");
                add_tooltip(h_tip, hwnd, h_btn_live_sync, "Real-time Live Sync & SmartBulb Cloud Pulse (auto-saved).\r\n- LAN: Instant push (<50ms) over TCP 6668.\r\n- Cloud Push: Native WinHTTP WSS (Pulsar) / HTTP/2 SSE (~150ms) with automatic HTTP/2 Harmonic Burst-Decay (400ms active -> 3s/6s/30s idle).");
                add_tooltip(h_tip, hwnd, h_btn_about, "Open Options & About (EN/PT-BR language, opt-in Global Hotkeys, Start with Windows, Copy Redacted Diagnostics, 2FA AI Access, version & GitHub links).");
                add_tooltip(h_tip, hwnd, h_btn_export, "Export configuration to a portable JSON backup file (choose clean backup without secrets or full migration backup; CLI also supports PBKDF2-600k encrypted backups).");
                add_tooltip(h_tip, hwnd, h_btn_import, "Import a SmartBulb-LAN JSON configuration file (automatically re-encrypts any secrets under EnvelopeV1 AES-256-GCM + Windows DPAPI).");
                add_tooltip(h_tip, hwnd, h_via, "Control & Read State Transport (auto-saved):\r\n- Auto: LAN -> BLE -> Cloud QR -> Tuya Dev\r\n- LAN: Local Wi-Fi only (100% offline)\r\n- Cloud QR: Remote Internet via BYOC QR Session\r\n- Tuya Dev: Remote Internet via developer.tuya.com OpenAPI\r\n- BLE: Direct Bluetooth LE near the bulb");
                add_tooltip(h_tip, hwnd, h_sync, "Specs Sync Transport (auto-saved, independent of Control Via):\r\n- Auto: Cloud QR -> Tuya Dev -> LAN -> BLE\r\n- Cloud QR: Official specs via BYOC QR Session\r\n- Tuya Dev: Official specs via developer.tuya.com OpenAPI\r\n- LAN: Re-detect specs locally via LAN\r\n- BLE: Re-detect specs via Bluetooth LE");
                add_tooltip(h_tip, hwnd, h_btn_on, "Turn bulb(s) ON.");
                add_tooltip(h_tip, hwnd, h_btn_off, "Turn bulb(s) OFF.");
                add_tooltip(h_tip, hwnd, h_btn_wh, "Switch to White mode with current brightness & color temperature.");
                add_tooltip(h_tip, hwnd, h_slider_bright, "Drag to adjust brightness (1..100%) and release to send. Adapts to current mode (Color RGB, Animated Scene, or White)!");
                add_tooltip(h_tip, hwnd, h_bright, "Type brightness (1..100) and press ENTER to apply immediately!");
                add_tooltip(h_tip, hwnd, h_slider_temp, "Drag white temperature (0=2700K Warm .. 100=6500K Cool) and release to send. Automatically switches to White Mode if currently in RGB/Scene.");
                add_tooltip(h_tip, hwnd, h_temp, "Type white temperature (0..100) and press ENTER (automatically switches to White Mode).");
                add_tooltip(h_tip, hwnd, h_btn_pick, "Open Windows RGB Color Picker.");
                add_tooltip(h_tip, hwnd, h_btn_scn, "Apply selected scene scaled to current brightness.");
                add_tooltip(h_tip, hwnd, h_btn_tmr, "Set countdown timer in minutes (or press ENTER).");
                let raw_dp_tip = if i18n::active_lang() == Lang::PtBr {
                    "Modo Avançado (DP Bruto — opcional no dia a dia).\r\nEnvia um Data Point Tuya direto (bool, número, texto ou JSON) e aperte ENTER:\r\n• 20 = true/false (Ligar/Desligar)  • 22 = 10..1000 (Brilho)\r\n• 23 = 0..1000 (Temp)  • 26 = 60 (Timer seg)  • 34 = true (Não Perturbe)\r\nVeja os DPs da sua lâmpada em Energia & Info (DPs Ativos) ou aperte F1."
                } else {
                    "Advanced Mode (Raw DP — not needed for daily use).\r\nSend a direct Tuya Data Point (bool, int, text, or JSON) and press ENTER:\r\n• 20 = true/false (Power)  • 22 = 10..1000 (Bright)\r\n• 23 = 0..1000 (Temp)  • 26 = 60 (Timer sec)  • 34 = true (Do Not Disturb)\r\nCheck your bulb's IDs in Energy & Info (Active DPs) or press F1."
                };
                add_tooltip(h_tip, hwnd, h_raw_id, raw_dp_tip);
                add_tooltip(h_tip, hwnd, h_raw_val, raw_dp_tip);
                add_tooltip(h_tip, hwnd, h_btn_raw, raw_dp_tip);
                add_tooltip(h_tip, hwnd, h_btn_toggle_raw_dp, raw_dp_tip);
            }

            let any_configured = cfg.bulbs.iter().any(|b| {
                !b.device_id.trim().is_empty()
                    && (b.local_key.len() == 16
                        || cfg.has_qr_session()
                        || cfg.has_cloud_credentials()
                        || (!b.ble_mac.trim().is_empty() && b.local_key.len() >= 6))
            });
            let startup_ble_probe = cfg.transport == "ble" && cfg.bulbs.iter().any(|b| b.supports_ble());
            let startup_cmd: Option<u16> = if cfg.bulbs.len() == 1 && cfg.needs_profile_sync() && any_configured {
                Some(ID_BTN_SYNC_SPECS)
            } else if startup_ble_probe {
                None
            } else if any_configured {
                Some(ID_HOME_BTN_REFRESH_ALL)
            } else {
                None
            };
            let init_profile = cfg.profile.clone();
            let init_msg = format!(
                "Ready (v{} | Scale={}%). Bulbs: {} | Via: {} | Sync: {} | Auto-save ON.",
                env!("CARGO_PKG_VERSION"),
                p,
                cfg.bulbs.len(),
                cfg.transport.to_ascii_uppercase(),
                cfg.sync_transport.to_ascii_uppercase(),
            );

            apply_profile_control_enables(&init_profile, &bright_ctrls, &temp_ctrls, &colour_ctrls, &scene_ctrls, &timer_ctrls);
            let init_cust = parse_custom_colors_colorref(&cfg.custom_colors);

            let init_tray_target = if cfg.control_all_bulbs && cfg.bulbs.len() >= 2 {
                TrayTargetMode::AllBulbs
            } else {
                TrayTargetMode::ActiveBulb
            };
            let mut gs = GuiState {
                hwnd: hwnd as usize,
                scale_pct: p,
                view: MainView::Home,
                tray_target: init_tray_target,
                selected_bulbs: BTreeSet::new(),
                home_scroll: 0,
                renaming_bulb_idx: None,
                last_rename_commit: None,
                cfg,
                bulb: BulbState::initial(),
                bulb_states: HashMap::new(),
                ble_reachable: HashMap::new(),
                ble_power_confirmed: HashMap::new(),
                ble_probe_busy: false,
                ble_radio_err: None,
                busy: false,
                busy_text: String::new(),
                pending_external_refresh: false,
                logs: Vec::new(),
                log_entries: Vec::new(),
                cust_colors: init_cust,
                font_title: f_title as usize,
                font_bold: f_bold as usize,
                font_ui: f_ui as usize,
                font_mono: f_mono as usize,
                brush_input: br_input as usize,
                brush_card: br_card as usize,
                h_log: h_log as usize,
                h_btn_toggle_log: h_btn_toggle_log as usize,
                h_btn_live_sync: h_btn_live_sync as usize,
                h_home_rename_edit: h_home_rename_edit as usize,
                h_ip: h_ip as usize,
                h_devid: h_devid as usize,
                h_localkey: h_localkey as usize,
                h_proto: h_proto as usize,
                h_via: h_via as usize,
                h_sync: h_sync as usize,
                h_bright: h_bright as usize,
                h_temp: h_temp as usize,
                h_slider_bright: h_slider_bright as usize,
                h_slider_temp: h_slider_temp as usize,
                h_scene: h_scene as usize,
                h_timer: h_timer as usize,
                h_raw_id: h_raw_id as usize,
                h_raw_val: h_raw_val as usize,
                h_btn_raw: h_btn_raw as usize,
                h_btn_toggle_raw_dp: h_btn_toggle_raw_dp as usize,
                show_raw_dp: false,
                home_ctrls,
                home_scroll_up: h_home_scroll_up as usize,
                home_scroll_dn: h_home_scroll_dn as usize,
                home_btn_sel_all: h_home_sel_all as usize,
                home_btn_rem_sel: h_home_rem_sel as usize,
                home_btn_group_open: h_home_group_open as usize,
                home_row_sel,
                home_row_ren,
                home_row_pwr,
                home_row_open,
                detail_common_ctrls,
                detail_single_only_ctrls,
                detail_group_only_ctrls,
                action_btns,
                bright_ctrls,
                temp_ctrls,
                colour_ctrls,
                scene_ctrls,
                timer_ctrls,
            };
            if G_AUDIT_MODE.load(Ordering::Relaxed) {
                // Seed realistic ON + OFF states for the 2 demo bulbs in --ui-audit
                gs.bulb.power = true;
                gs.bulb.online = Some(true);
                gs.bulb.work_mode = "white".to_string();
                gs.bulb.brightness_pct = 85;
                gs.save_active_bulb_state();
                if let Some(b2) = gs.cfg.bulbs.get(1) {
                    let k2 = bulb_state_key(b2, 1);
                    let mut st2 = BulbState::initial();
                    st2.power = false;
                    st2.online = Some(true);
                    gs.bulb_states.insert(k2, st2);
                }
            }
            let (log_h, log_txt) = gs.push_log(init_msg);
            UI.with(|cell| {
                *cell.borrow_mut() = Some(gs);
            });
            sync_log_control(log_h, &log_txt);
            apply_view_visibility(hwnd);
            if !G_AUDIT_MODE.load(Ordering::Relaxed) {
                let init_hotkeys = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.cfg.global_hotkeys));
                let _ = sync_global_hotkeys(hwnd, init_hotkeys);
                tray_install(hwnd);
                start_live_sync_monitor(hwnd);
                // Periodic 30-minute keep-alive check so saved QR sessions automatically rotate tokens
                // before expiration (even when controlling strictly via local LAN!).
                SetTimer(hwnd, ID_TIMER_QR_KEEPALIVE, 30 * 60 * 1000, ptr::null());
                trigger_qr_keepalive_if_needed();
                if let Some(cmd) = startup_cmd {
                    PostMessageW(hwnd, WM_COMMAND, cmd as WPARAM, 0);
                } else if startup_ble_probe {
                    dispatch_passive_ble_probe(hwnd);
                }
            }
            0
        }
        WM_HOTKEY => {
            handle_wm_hotkey(hwnd, wparam as i32);
            0
        }
        WM_APP_TRAYICON => {
            handle_tray_message(hwnd, lparam);
            0
        }
        WM_APP_SHOW_MAIN => {
            tray_show_window(hwnd);
            0
        }
        WM_APP_EXTERNAL_SYNC => {
            if !G_AUDIT_MODE.load(Ordering::Relaxed) && !G_DEMO_MODE.load(Ordering::Relaxed) {
                let refresh_bulb = wparam != 0;
                let fresh = load_config();
                let sync_ui = UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let st = g.as_mut()?;
                    let net_changed = st.cfg.ip != fresh.ip
                        || st.cfg.device_id != fresh.device_id
                        || st.cfg.local_key != fresh.local_key
                        || st.cfg.protocol_version != fresh.protocol_version;
                    let cloud_changed = st.cfg.cloud_region != fresh.cloud_region
                        || st.cfg.cloud_access_id != fresh.cloud_access_id
                        || st.cfg.cloud_access_secret != fresh.cloud_access_secret;
                    let theme_changed = normalize_theme(&st.cfg.theme) != normalize_theme(&fresh.theme);
                    let lang_changed = normalize_language(&st.cfg.language) != normalize_language(&fresh.language);
                    let hotkeys_changed = st.cfg.global_hotkeys != fresh.global_hotkeys;
                    let mon_changed = st.cfg.energy_monitoring != fresh.energy_monitoring;
                    st.cfg = fresh.clone();
                    st.cust_colors = parse_custom_colors_colorref(&st.cfg.custom_colors);
                    if refresh_bulb && st.busy {
                        st.pending_external_refresh = true;
                    }
                    let (hl, txt) = st.push_log(if refresh_bulb {
                        "CLI update detected — syncing live bulb state...".to_string()
                    } else {
                        "CLI configuration update detected — reloaded settings.".to_string()
                    });
                    Some((
                        st.busy,
                        net_changed,
                        cloud_changed,
                        theme_changed,
                        lang_changed,
                        hotkeys_changed,
                        mon_changed,
                        st.h_ip,
                        st.h_devid,
                        st.h_localkey,
                        st.h_proto,
                        st.h_via,
                        st.h_sync,
                        st.effective_detail_profile(),
                        st.bright_ctrls.clone(),
                        st.temp_ctrls.clone(),
                        st.colour_ctrls.clone(),
                        st.scene_ctrls.clone(),
                        st.timer_ctrls.clone(),
                        hl,
                        txt,
                    ))
                });
                if let Some((
                    busy,
                    net_changed,
                    cloud_changed,
                    theme_changed,
                    lang_changed,
                    hotkeys_changed,
                    mon_changed,
                    h_ip,
                    h_id,
                    h_lk,
                    h_pr,
                    h_via,
                    h_sync,
                    prof,
                    br_c,
                    tp_c,
                    col_c,
                    scn_c,
                    tmr_c,
                    hl,
                    txt,
                )) = sync_ui
                {
                    if net_changed {
                        tuya_lan::close_pooled_lan();
                    }
                    if cloud_changed {
                        tuya_cloud::clear_token_cache();
                        G_CLOUD_DETECT_GEN.fetch_add(1, Ordering::AcqRel);
                        if let Ok(mut det) = detected_regions_store().lock() {
                            *det = None;
                        }
                    }
                    if mon_changed {
                        crate::energy::set_energy_monitoring_enabled(fresh.energy_monitoring);
                        let eng_hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
                        if !eng_hw.is_null() && IsWindow(eng_hw) != 0 {
                            eng_sync_monitor_controls(eng_hw);
                        }
                    }
                    if theme_changed {
                        set_theme_from_str(&fresh.theme);
                        refresh_all_windows_theme();
                    }
                    if lang_changed {
                        i18n::set_active_lang_from_config(&fresh.language);
                        refresh_all_windows_language();
                    }
                    if hotkeys_changed {
                        let _ = sync_global_hotkeys(hwnd, fresh.global_hotkeys);
                        let ahw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
                        if !ahw.is_null() && IsWindow(ahw) != 0 {
                            InvalidateRect(ahw, ptr::null(), 0);
                        }
                    }
                    set_edit_string(h_ip, &fresh.ip);
                    set_edit_string(h_id, &fresh.device_id);
                    set_edit_string(h_lk, &fresh.local_key);
                    let pr_sel = match fresh.protocol_version.as_str() { "3.5" => 1, "3.4" => 2, "3.3" => 3, _ => 0 };
                    SendMessageW(h_pr as HWND, CB_SETCURSEL, pr_sel, 0);
                    let via_sel = match fresh.transport.as_str() { "lan" => 1, "qr" => 2, "dev" => 3, "ble" => 4, _ => 0 };
                    SendMessageW(h_via as HWND, CB_SETCURSEL, via_sel, 0);
                    let sync_sel = match fresh.sync_transport.as_str() { "lan" => 1, "qr" => 2, "dev" => 3, "ble" => 4, _ => 0 };
                    SendMessageW(h_sync as HWND, CB_SETCURSEL, sync_sel, 0);

                    // Keep open subwindows synchronized with CLI edits
                    let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
                    if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
                        let cached = detected_regions_store().lock().ok().and_then(|g| g.clone());
                        populate_cloud_region_combo(
                            G_CL_REG.load(Ordering::Acquire) as HWND,
                            &fresh.cloud_region,
                            cached.as_deref(),
                        );
                        set_edit_string(G_CL_ID.load(Ordering::Acquire), &fresh.cloud_access_id);
                        set_edit_string(G_CL_SEC.load(Ordering::Acquire), &fresh.cloud_access_secret);
                        set_edit_string(G_CL_UID.load(Ordering::Acquire), &fresh.cloud_uid);
                    }
                    let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
                    if !adv_hw.is_null() && IsWindow(adv_hw) != 0 {
                        set_edit_string(G_ADV_MAC.load(Ordering::Acquire), &fresh.ble_mac);
                        set_edit_string(G_ADV_UUID.load(Ordering::Acquire), &fresh.uuid);
                        set_edit_string(G_ADV_SSID.load(Ordering::Acquire), &fresh.wifi_ssid);
                        set_edit_string(G_ADV_PWD.load(Ordering::Acquire), &fresh.wifi_password);
                        set_edit_string(G_ADV_TOK.load(Ordering::Acquire), &fresh.wifi_token);
                    }
                    let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
                    if !qr_hw.is_null() && IsWindow(qr_hw) != 0 {
                        set_edit_string(G_QR_EDIT_CID.load(Ordering::Acquire), &fresh.qr_client_id);
                        set_edit_string(G_QR_EDIT_SCH.load(Ordering::Acquire), &fresh.qr_schema);
                        set_edit_string(G_QR_EDIT_UC.load(Ordering::Acquire), &fresh.qr_user_code);
                        let qsel = if fresh.qr_app_scheme.eq_ignore_ascii_case("tuyaSmart") { 1 } else { 0 };
                        SendMessageW(G_QR_CMB_APP.load(Ordering::Acquire) as HWND, CB_SETCURSEL, qsel, 0);
                        set_edit_string(G_QR_EDIT_DEVID.load(Ordering::Acquire), &fresh.device_id);
                    }

                    if !busy {
                        apply_profile_control_enables(&prof, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
                    }
                    sync_log_control(hl, &txt);
                    clear_energy_info_cache();
                    sync_energy_window_targets();
                    sync_cloud_tools_bulbs();
                    apply_view_visibility(hwnd);
                    tray_sync_from_state(hwnd);
                    sync_live_sync_snapshot(hwnd);
                    if refresh_bulb && !busy {
                        let cmd_id = UI.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| if s.view == MainView::Home { ID_HOME_BTN_REFRESH_ALL } else { ID_BTN_QUERY })
                                .unwrap_or(ID_BTN_QUERY)
                        });
                        PostMessageW(hwnd, WM_COMMAND, cmd_id as WPARAM, 0);
                    }
                }
            }
            0
        }
        WM_APP_AGENT_CMD => {
            process_pending_agent_commands(hwnd);
            0
        }
        WM_APP_AI_REQUEST => {
            if !G_AUDIT_MODE.load(Ordering::Relaxed) {
                match ai_consent::check_request_cooldown() {
                    Ok(()) => {
                        let req_tier = ai_consent::AiTier::from_u8((wparam & 0xFF) as u8);
                        let req_ttl = lparam.max(0) as u64;
                        let sugg_tier = if req_tier == ai_consent::AiTier::Off {
                            None
                        } else {
                            Some(req_tier)
                        };
                        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                            tray_show_window(hwnd);
                        }
                        open_ai_auth_window(hwnd, sugg_tier, Some(req_ttl));
                        let upd = UI.with(|c| {
                            c.borrow_mut().as_mut().map(|s| {
                                s.push_log("[AI] Access authorization requested — waiting for user 2FA terms approval.".to_string())
                            })
                        });
                        if let Some((hl, txt)) = upd {
                            sync_log_control(hl, &txt);
                        }
                    }
                    Err(secs_left) => {
                        let upd = UI.with(|c| {
                            c.borrow_mut().as_mut().map(|s| {
                                s.push_log(format!("[AI] Access request throttled ({secs_left}s anti-spam cooldown active)."))
                            })
                        });
                        if let Some((hl, txt)) = upd {
                            sync_log_control(hl, &txt);
                        }
                    }
                }
            }
            0
        }
        WM_APP_AI_REVOKED => {
            let reason = if wparam == 2 {
                "[AI-GUARD] SAFETY KILL: runaway AI loop detected — 2FA session automatically revoked & RAM code zeroized."
            } else if wparam == 1 {
                "[AI] SECURITY LOCKOUT: 5 invalid 2FA attempts — bridge automatically closed & RAM code zeroized."
            } else {
                "[AI] Session TTL expired — bridge automatically closed & RAM code zeroized."
            };
            ai_consent::revoke_session_with_reason(hwnd, reason);
            if wparam == 2 && !G_AUDIT_MODE.load(Ordering::Relaxed) {
                let (b_title, b_body) = if i18n::active_lang() == Lang::PtBr {
                    (
                        "SmartBulb-LAN — Guarda de Segurança IA",
                        "Loop descontrolado detectado! Sessão 2FA revogada automaticamente para proteger suas lâmpadas, conta e IP.",
                    )
                } else {
                    (
                        "SmartBulb-LAN — AI Safety Kill",
                        "Runaway AI loop detected! 2FA session auto-revoked to protect your bulbs, account, and WAN IP.",
                    )
                };
                tray_show_info_balloon(hwnd, b_title, b_body);
            }
            0
        }
        WM_APP_AI_CONNECTED => {
            let client_pid = wparam as u32;
            let first_conn = lparam != 0;
            if first_conn {
                ai_auth_on_client_connected();
                let tier = ai_consent::current_tier();
                let pid_lbl = if client_pid != 0 {
                    format!("PID {client_pid}")
                } else {
                    "local".to_string()
                };
                let log_msg = format!(
                    "[AI] Client CONNECTED ({pid_lbl}, tier={}) — 2FA code auto-hidden for safety.",
                    tier.code_name()
                );
                let upd = UI.with(|c| c.borrow_mut().as_mut().map(|s| s.push_log(log_msg)));
                if let Some((hl, txt)) = upd {
                    sync_log_control(hl, &txt);
                }
                let (b_title, b_body) = if i18n::active_lang() == Lang::PtBr {
                    (
                        "SmartBulb-LAN — IA Conectada",
                        format!(
                            "Cliente autenticado ({pid_lbl} · {}). Código 2FA ocultado automaticamente. Clique em Revogar para encerrar.",
                            tier.badge_short()
                        ),
                    )
                } else {
                    (
                        "SmartBulb-LAN — AI Connected",
                        format!(
                            "Client authenticated ({pid_lbl} · {}). 2FA code auto-hidden. Click Revoke anytime to disconnect.",
                            tier.badge_short()
                        ),
                    )
                };
                tray_show_info_balloon(hwnd, b_title, &b_body);
            } else {
                refresh_ai_auth_window_state();
            }
            InvalidateRect(hwnd, ptr::null(), 0);
            let ahw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
            if !ahw.is_null() && IsWindow(ahw) != 0 {
                invalidate_with_children(ahw);
            }
            tray_sync_from_state(hwnd);
            0
        }
        WM_APP_LIVE_SYNC => {
            apply_pending_live_sync_updates(hwnd);
            0
        }
        WM_APP_BLE_PROBE_DONE => {
            apply_ble_probe_outcome(hwnd);
            0
        }
        WM_SIZE => {
            sync_live_sync_snapshot(hwnd);
            0
        }
        WM_DISPLAYCHANGE => {
            if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                clamp_window_to_monitor_work_area(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ACTIVATE => {
            sync_live_sync_snapshot(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_window(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16;
            let scrolled = UI.with(|cell| {
                let mut g = cell.borrow_mut();
                let st = g.as_mut()?;
                let vis_len = st.home_visible_indices().len();
                if st.view != MainView::Home || vis_len <= HOME_VISIBLE_ROWS {
                    return None;
                }
                let max_scroll = vis_len.saturating_sub(HOME_VISIBLE_ROWS);
                let prev = st.home_scroll;
                if delta > 0 {
                    st.home_scroll = st.home_scroll.saturating_sub(1);
                } else if delta < 0 {
                    st.home_scroll = (st.home_scroll + 1).min(max_scroll);
                }
                if st.home_scroll != prev { Some(()) } else { None }
            });
            if scrolled.is_some() {
                apply_view_visibility(hwnd);
            }
            0
        }
        WM_LBUTTONUP => {
            if is_qr_session_expired() {
                let x = (lparam as i32 & 0xFFFF) as i16 as i32;
                let y = ((lparam as i32 >> 16) & 0xFFFF) as i16 as i32;
                let p = G_SCALE_PCT.load(Ordering::Relaxed);
                let busy = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.busy));
                let hit_right = if ai_consent::banner_status().is_some() { sc(484, p) } else { sc(550, p) };
                if !busy && x >= sc(24, p) && x <= hit_right && y >= sc(40, p) && y <= sc(66, p) {
                    open_qr_window(hwnd);
                    return 0;
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam as i32 & 0xFFFF) as i16 as i32;
            let y = ((lparam as i32 >> 16) & 0xFFFF) as i16 as i32;
            let hit: Option<usize> = UI.with(|cell| {
                let g = cell.borrow();
                let st = g.as_ref()?;
                if st.busy || st.view != MainView::Home || st.renaming_bulb_idx.is_some() {
                    return None;
                }
                let p = st.scale_pct;
                if x < sc(68, p) || x > sc(515, p) {
                    return None;
                }
                let vis = st.home_visible_indices();
                for slot in 0..HOME_VISIBLE_ROWS {
                    let Some(&idx) = vis.get(st.home_scroll + slot) else {
                        break;
                    };
                    let y0 = sc(HOME_ROW_TOP_BASE + (slot as i32) * HOME_ROW_STRIDE_BASE, p);
                    let y1 = y0 + sc(HOME_ROW_HEIGHT_BASE, p);
                    if y >= y0 && y <= y1 {
                        return Some(idx);
                    }
                }
                None
            });
            if let Some(idx) = hit {
                switch_to_bulb_ui(hwnd, idx, true);
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            let ctrl = lparam as usize;
            let is_slider = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| ctrl == s.h_slider_bright || ctrl == s.h_slider_temp))
                    .unwrap_or(false)
            });
            if is_slider {
                SetBkColor(wparam as HDC, col_card());
                G_BRUSH_CARD.load(Ordering::Relaxed) as LRESULT
            } else {
                SetTextColor(wparam as HDC, col_text());
                SetBkColor(wparam as HDC, col_input_bg());
                G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
            }
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
        }
        WM_DRAWITEM => {
            if lparam != 0 {
                let dis = &*(lparam as *const DRAWITEMSTRUCT);
                draw_owner_button(dis);
            }
            1
        }
        WM_HSCROLL => {
            let scroll_code = (wparam & 0xFFFF) as u16;
            let ctrl = lparam as usize;
            let handles = UI.with(|c| {
                let g = c.borrow();
                let s = g.as_ref()?;
                Some((
                    s.busy,
                    s.bulb.brightness_pct,
                    s.bulb.temp_pct,
                    s.h_slider_bright,
                    s.h_slider_temp,
                    s.h_bright,
                    s.h_temp,
                ))
            });
            if let Some((busy, cur_br, cur_tp, h_sbr, h_stp, h_br, h_tp)) = handles {
                if busy {
                    if ctrl == h_sbr {
                        set_slider_pos(h_sbr, cur_br);
                        set_edit_string(h_br, &cur_br.to_string());
                    } else if ctrl == h_stp {
                        set_slider_pos(h_stp, cur_tp);
                        set_edit_string(h_tp, &cur_tp.to_string());
                    }
                    return 0;
                }
                if ctrl == h_sbr {
                    let pos = (SendMessageW(h_sbr as HWND, TBM_GETPOS, 0, 0) as u32).clamp(1, 100);
                    set_edit_string(h_br, &pos.to_string());
                    InvalidateRect(h_sbr as HWND, ptr::null(), 0);
                    if scroll_code == TB_ENDTRACK {
                        apply_brightness_smart(pos);
                    }
                } else if ctrl == h_stp {
                    let pos = (SendMessageW(h_stp as HWND, TBM_GETPOS, 0, 0) as u32).clamp(0, 100);
                    set_edit_string(h_tp, &pos.to_string());
                    InvalidateRect(h_stp as HWND, ptr::null(), 0);
                    // Live-update Brightness slider color & Card 2 Kelvin pill while dragging White Temp!
                    InvalidateRect(h_sbr as HWND, ptr::null(), 0);
                    InvalidateRect(hwnd, ptr::null(), 0);
                    if scroll_code == TB_ENDTRACK {
                        let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100).clamp(1, 100);
                        apply_white_mode(br, pos);
                    }
                }
            }
            0
        }
        WM_TIMER => {
            if wparam == ID_TIMER_QR_KEEPALIVE {
                trigger_qr_keepalive_if_needed();
            } else if wparam == ID_TIMER_HOTKEY_RAMP {
                handle_hotkey_ramp_tick(hwnd);
            }
            0
        }
        WM_APP_QR_KEEPALIVE => {
            if let Some(sess) = qr_keepalive_out().lock().ok().and_then(|mut s| s.take()) {
                clear_qr_session_expired();
                let log_upd = UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let st = g.as_mut()?;
                    // Only commit if user did not log out or switch accounts while keep-alive was in flight.
                    if !st.cfg.has_qr_session() || st.cfg.qr_client_id != sess.client_id {
                        return None;
                    }
                    sess.save_into_config(&mut st.cfg);
                    maybe_save_config(&st.cfg);
                    Some(st.push_log("BYOC QR session auto-refreshed (background keep-alive).".to_string()))
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
            }
            0
        }
        WM_APP_QR_EXPIRED => {
            let has_qr = UI.with(|cell| cell.borrow().as_ref().is_some_and(|st| st.cfg.has_qr_session()));
            if !has_qr {
                clear_qr_session_expired();
                return 0;
            }
            let interactive = wparam != 0;
            let first_alert = !G_QR_EXPIRED_BALLOON_SHOWN.swap(true, Ordering::AcqRel);
            if first_alert {
                let log_upd = UI.with(|cell| {
                    cell.borrow_mut().as_mut().map(|st| {
                        st.push_log("Cloud QR warning: session expired and could not auto-refresh — click the amber banner or open [Cloud / QR Setup] -> [QR Login] to reconnect.".to_string())
                    })
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                if !G_AUDIT_MODE.load(Ordering::Relaxed) && !G_DEMO_MODE.load(Ordering::Relaxed) {
                    tray_show_info_balloon(hwnd, t(TextKey::QrExpiredTitle), t(TextKey::QrExpiredBalloon));
                }
            }
            InvalidateRect(hwnd, ptr::null(), 0);
            if interactive
                && !G_AUDIT_MODE.load(Ordering::Relaxed)
                && !G_DEMO_MODE.load(Ordering::Relaxed)
                && !G_QR_EXPIRED_PROMPTED.swap(true, Ordering::AcqRel)
            {
                let w_msg = to_wide(t(TextKey::QrExpiredPrompt));
                let w_cap = to_wide(t(TextKey::QrExpiredTitle));
                let ans = MessageBoxW(
                    hwnd,
                    w_msg.as_ptr(),
                    w_cap.as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND,
                );
                if ans == IDYES {
                    open_qr_window(hwnd);
                }
            }
            0
        }
        WM_APP_OTA_CONFIRM => {
            let pending = ota_confirm_pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(ota) = pending {
                let notes = if ota.target.desc.is_empty() {
                    String::new()
                } else {
                    format!("\r\nRelease notes: {}\r\n", ota.target.desc)
                };
                let prompt = format!(
                    "A firmware update is available for this bulb:\r\n\r\nModule: {} (channel {})\r\nCurrent version: {}\r\nNew version: {}{}\r\nWARNING: Do NOT turn off power to the bulb during the firmware update! Interrupting power can damage the bulb.\r\nProceed at your own risk — SmartBulb-LAN is provided \"AS IS\" under the MIT License without warranty.\r\n\r\nStart OTA firmware update now?",
                    ota.target.type_desc,
                    ota.target.channel,
                    ota.target.current_version,
                    ota.target.target_version,
                    notes
                );
                let w_msg = to_wide(&prompt);
                let w_cap = to_wide("Confirm Bulb Firmware Update (OTA)");
                let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
                let owner = if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
                    cl_hw
                } else {
                    hwnd
                };
                let ans = MessageBoxW(
                    owner,
                    w_msg.as_ptr(),
                    w_cap.as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                );
                if ans != IDYES {
                    let log_upd = UI.with(|c| {
                        c.borrow_mut()
                            .as_mut()
                            .map(|st| st.push_log("Firmware update cancelled by user.".to_string()))
                    });
                    if let Some((hl, txt)) = log_upd {
                        sync_log_control(hl, &txt);
                    }
                } else {
                    spawn_worker("Installing confirmed OTA firmware update (Tuya OpenAPI v2.0)", move || {
                        let mut out = WorkOutcome::log_only(Vec::new());
                        if let Err(e) = tuya_cloud::start_firmware_upgrade(
                            &ota.reg,
                            &ota.acc_id,
                            &ota.acc_sec,
                            &ota.device_id,
                            ota.target.channel,
                        ) {
                            out.logs.push(format!("Start Firmware Update ERROR: {e}"));
                            return out;
                        }
                        out.logs.push(format!(
                            "OTA firmware update started on channel {} ({}: {} -> {}). Keep power ON!",
                            ota.target.channel,
                            ota.target.type_desc,
                            ota.target.current_version,
                            ota.target.target_version
                        ));
                        let mut last_pct = -1i64;
                        let mut finished = false;
                        for _ in 0..12 {
                            std::thread::sleep(std::time::Duration::from_secs(5));
                            match tuya_cloud::get_firmware_progress(
                                &ota.reg,
                                &ota.acc_id,
                                &ota.acc_sec,
                                &ota.device_id,
                                ota.target.channel,
                            ) {
                                Ok(pr) => {
                                    if pr.progress != last_pct || pr.status == 3 || pr.status == 4 || pr.status == 7 {
                                        out.logs.push(format!(
                                            "  OTA progress (ch {}): {}% [{}]",
                                            pr.channel,
                                            pr.progress,
                                            pr.status_text()
                                        ));
                                        last_pct = pr.progress;
                                    }
                                    if pr.status == 3 || pr.progress >= 100 {
                                        out.logs.push("OTA firmware update COMPLETED! The bulb may reboot briefly.".to_string());
                                        finished = true;
                                        break;
                                    }
                                    if pr.status == 4 || pr.status == 7 {
                                        out.logs.push(format!("OTA firmware update ended with status: {}.", pr.status_text()));
                                        finished = true;
                                        break;
                                    }
                                }
                                Err(e) => {
                                    out.logs.push(format!("  OTA progress poll note: {e}"));
                                }
                            }
                        }
                        if !finished {
                            out.logs.push("OTA update is still installing on the bulb. Keep power ON and click [Check Firmware] in a minute.".to_string());
                        }
                        out
                    });
                }
            }
            0
        }
        WM_APP_QR_DEVICES_DONE => {
            let items: Vec<WorkOutcome> = {
                let mut q = qr_devices_out().lock().unwrap_or_else(|e| e.into_inner());
                q.drain(..).collect()
            };
            for out in items {
                apply_work_outcome_to_ui(hwnd, out, false);
            }
            0
        }
        WM_APP_WORK_DONE => {
            let items: Vec<WorkOutcome> = {
                let mut q = worker_out().lock().unwrap_or_else(|e| e.into_inner());
                q.drain(..).collect()
            };
            let count = items.len();
            for (idx, out) in items.into_iter().enumerate() {
                apply_work_outcome_to_ui(hwnd, out, idx + 1 == count);
            }
            let trigger_deferred = UI.with(|cell| {
                let mut g = cell.borrow_mut();
                let Some(st) = g.as_mut() else { return false };
                if !st.busy && st.pending_external_refresh {
                    st.pending_external_refresh = false;
                    true
                } else {
                    false
                }
            });
            if trigger_deferred {
                PostMessageW(hwnd, WM_COMMAND, ID_BTN_QUERY as WPARAM, 0);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as WORD;
            if code == EN_KILLFOCUS && id == ID_HOME_RENAME_EDIT {
                commit_home_rename(hwnd, true);
                return 0;
            }
            if code == EN_KILLFOCUS && matches!(id, ID_EDIT_IP | ID_EDIT_DEVID | ID_EDIT_LOCALKEY) {
                autosave_main_fields(true);
                return 0;
            }
            if code == CBN_SELCHANGE && id == ID_COMBO_VIA {
                commit_home_rename(hwnd, false);
                let cfg = read_form_config();
                if cfg.transport != "lan" && cfg.transport != "auto" {
                    tuya_lan::close_pooled_lan();
                }
                let log_upd = UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let st = g.as_mut()?;
                    st.cfg.transport = cfg.transport.clone();
                    st.home_scroll = 0;
                    st.prune_selection_and_scroll();
                    maybe_save_config(&st.cfg);
                    let vis_n = st.home_visible_indices().len();
                    let tot_n = st.cfg.bulbs.len();
                    let sync_tag = st.cfg.sync_transport.to_ascii_uppercase();
                    let desc = match cfg.transport.as_str() {
                        "auto" => format!("Control & Read State Via saved as [Auto] (showing all {tot_n} bulb(s); LAN -> BLE -> Cloud QR -> Tuya Dev). Specs Sync stays [{sync_tag}]."),
                        "qr" => {
                            if cfg.has_qr_session() {
                                format!("Control & Read State Via saved as [Cloud QR] ({vis_n}/{tot_n} compatible bulb(s)). Specs Sync stays [{sync_tag}].")
                            } else {
                                format!("Control & Read State Via saved as [Cloud QR] ({vis_n}/{tot_n}): sign in via [Cloud / QR Setup] -> [QR Login]. Specs Sync stays [{sync_tag}].")
                            }
                        }
                        "dev" => {
                            if cfg.has_cloud_credentials() {
                                format!("Control & Read State Via saved as [Tuya Dev] ({vis_n}/{tot_n} compatible bulb(s)). Specs Sync stays [{sync_tag}].")
                            } else {
                                format!("Control & Read State Via saved as [Tuya Dev] ({vis_n}/{tot_n}): enter keys in [Cloud / QR Setup]. Specs Sync stays [{sync_tag}].")
                            }
                        }
                        "ble" => format!("Control & Read State Via saved as [BLE] ({vis_n}/{tot_n} compatible bulb(s)). Specs Sync stays [{sync_tag}]."),
                        _ => format!("Control & Read State Via saved as [LAN] ({vis_n}/{tot_n} compatible bulb(s); 100% offline Wi-Fi). Specs Sync stays [{sync_tag}]."),
                    };
                    Some(st.push_log(desc))
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                apply_view_visibility(hwnd);
                let rhw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
                if !rhw.is_null() && IsWindow(rhw) != 0 {
                    sync_routes_window_controls(rhw);
                }
                sync_cloud_tools_bulbs();
                sync_energy_window_targets();
                close_tray_flyout();
                tray_sync_from_state(hwnd);
                sync_live_sync_snapshot(hwnd);
                if cfg.transport == "ble" {
                    dispatch_passive_ble_probe(hwnd);
                }
                return 0;
            }
            if code == CBN_SELCHANGE && id == ID_COMBO_SYNC {
                let cfg = read_form_config();
                let log_upd = UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let st = g.as_mut()?;
                    st.cfg.sync_transport = cfg.sync_transport.clone();
                    maybe_save_config(&st.cfg);
                    let ctrl_tag = st.cfg.transport.to_ascii_uppercase();
                    let desc = match cfg.sync_transport.as_str() {
                        "auto" => format!("Specs Sync saved as [Auto] (Cloud QR -> Tuya Dev -> LAN -> BLE). Control & Read State Via stays [{ctrl_tag}]."),
                        "qr" => {
                            if cfg.has_qr_session() {
                                format!("Specs Sync saved as [Cloud QR]: [Sync Specs] uses BYOC QR Session while Via stays [{ctrl_tag}].")
                            } else {
                                format!("Specs Sync saved as [Cloud QR]: sign in via [Cloud / QR Setup] -> [QR Login]. Via stays [{ctrl_tag}].")
                            }
                        }
                        "dev" => {
                            if cfg.has_cloud_credentials() {
                                format!("Specs Sync saved as [Tuya Dev]: [Sync Specs] uses developer.tuya.com OpenAPI while Via stays [{ctrl_tag}].")
                            } else {
                                format!("Specs Sync saved as [Tuya Dev]: enter keys in [Cloud / QR Setup]. Via stays [{ctrl_tag}].")
                            }
                        }
                        "ble" => format!("Specs Sync saved as [BLE]: [Sync Specs] re-detects bulb profile via Bluetooth LE while Via stays [{ctrl_tag}]."),
                        _ => format!("Specs Sync saved as [LAN]: [Sync Specs] re-detects bulb profile offline via LAN while Via stays [{ctrl_tag}]."),
                    };
                    Some(st.push_log(desc))
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                return 0;
            }
            if code == CBN_SELCHANGE && id == ID_COMBO_PROTO {
                let cfg = read_form_config();
                tuya_lan::close_pooled_lan_for(&cfg.device_id);
                UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    if let Some(st) = g.as_mut() {
                        st.cfg.protocol_version = cfg.protocol_version.clone();
                        st.cfg.sync_active_to_bulbs();
                        maybe_save_config(&st.cfg);
                    }
                });
                return 0;
            }
            if code == BN_CLICKED {
                match id {
                    ID_BTN_HELP => open_help_window(hwnd),
                    ID_BTN_THEME => {
                        let upd = UI.with(|cell| {
                            let mut g = cell.borrow_mut();
                            let st = g.as_mut()?;
                            let next = if normalize_theme(&st.cfg.theme) == "light" {
                                "dark"
                            } else {
                                "light"
                            };
                            st.cfg.theme = next.to_string();
                            maybe_save_config(&st.cfg);
                            let msg = if next == "light" {
                                "Theme switched to Light mode across all windows (auto-saved).".to_string()
                            } else {
                                "Theme switched to Dark mode across all windows (auto-saved).".to_string()
                            };
                            Some((next, st.push_log(msg)))
                        });
                        if let Some((next, (hl, txt))) = upd {
                            set_theme_from_str(next);
                            sync_log_control(hl, &txt);
                            refresh_all_windows_theme();
                        }
                    }
                    ID_BTN_TOGGLE_LOG => {
                        UI.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() {
                                st.cfg.show_log = !st.cfg.show_log;
                                maybe_save_config(&st.cfg);
                            }
                        });
                        sync_main_window_height(hwnd);
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                    ID_BTN_TOGGLE_RAW_DP => {
                        UI.with(|cell| {
                            if let Some(st) = cell.borrow_mut().as_mut() {
                                st.show_raw_dp = !st.show_raw_dp;
                            }
                        });
                        apply_view_visibility(hwnd);
                    }
                    ID_BTN_SAVE_LOG => {
                        if !G_AUDIT_MODE.load(Ordering::Relaxed) {
                            let _ = save_redacted_bug_report(hwnd);
                        }
                    }
                    ID_BTN_ENERGY_INFO => open_energy_window(hwnd),
                    ID_BTN_CLOUD_TOOLS => open_cloud_tools_window(hwnd),
                    ID_BTN_LIVE_SYNC => {
                        let upd = UI.with(|cell| {
                            let mut g = cell.borrow_mut();
                            let st = g.as_mut()?;
                            st.cfg.live_sync = !st.cfg.live_sync;
                            maybe_save_config(&st.cfg);
                            let msg = if st.cfg.live_sync {
                                "Live Sync enabled: LAN push (<50ms) + Cloud Pulse (WinHTTP WSS/SSE Push + HTTP/2 Harmonic Burst 400ms..30s).".to_string()
                            } else {
                                "Live Sync paused: state will only refresh when you click [Read State] / [Refresh All].".to_string()
                            };
                            let (hl, txt) = st.push_log(msg);
                            Some((st.cfg.live_sync, st.h_btn_live_sync, hl, txt))
                        });
                        if let Some((on, h_btn, hl, txt)) = upd {
                            if h_btn != 0 {
                                let wlbl = to_wide(if on { t(TextKey::BtnLiveSyncOn) } else { t(TextKey::BtnLiveSyncOff) });
                                SetWindowTextW(h_btn as HWND, wlbl.as_ptr());
                                InvalidateRect(h_btn as HWND, ptr::null(), 0);
                            }
                            sync_log_control(hl, &txt);
                            sync_live_sync_snapshot(hwnd);
                            refresh_tray_flyout();
                        }
                    }
                    ID_BTN_ABOUT | ID_TRAY_ABOUT => open_about_window(hwnd),
                    ID_TRAY_TOGGLE_HOTKEYS => {
                        let upd = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            st.cfg.global_hotkeys = !st.cfg.global_hotkeys;
                            maybe_save_config(&st.cfg);
                            Some(st.cfg.global_hotkeys)
                        });
                        if let Some(now_on) = upd {
                            let _ = sync_global_hotkeys(hwnd, now_on);
                            let ahw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
                            if !ahw.is_null() && IsWindow(ahw) != 0 {
                                InvalidateRect(ahw, ptr::null(), 0);
                            }
                        }
                    }
                    ID_TRAY_COPY_DIAG => {
                        let _ = copy_redacted_diagnostics(hwnd);
                    }
                    ID_TRAY_TOGGLE_WIN => tray_toggle_window(hwnd),
                    ID_BTN_BACK_HOME => open_home_view(hwnd),
                    ID_BTN_GROUP_ROUTES => open_routes_window(hwnd),
                    ID_HOME_BTN_CLOUD => open_cloud_window(hwnd),
                    ID_HOME_BTN_BLE => open_adv_window(hwnd),
                    ID_HOME_BTN_SCAN_LAN => {
                        let _ = PostMessageW(hwnd, WM_COMMAND, ID_BTN_SCAN_LAN as WPARAM, 0);
                    }
                    ID_HOME_BTN_SCROLL_UP => {
                        let changed = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            if st.home_scroll > 0 {
                                st.home_scroll -= 1;
                                Some(())
                            } else {
                                None
                            }
                        });
                        if changed.is_some() {
                            apply_view_visibility(hwnd);
                        }
                    }
                    ID_HOME_BTN_SCROLL_DN => {
                        let changed = UI.with(|c| {
                            let mut g = c.borrow_mut();
                            let st = g.as_mut()?;
                            let max_scroll = st.home_visible_indices().len().saturating_sub(HOME_VISIBLE_ROWS);
                            if st.home_scroll < max_scroll {
                                st.home_scroll += 1;
                                Some(())
                            } else {
                                None
                            }
                        });
                        if changed.is_some() {
                            apply_view_visibility(hwnd);
                        }
                    }
                    ID_HOME_BTN_SEL_ALL => {
                        commit_home_rename(hwnd, false);
                        UI.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                if !st.busy {
                                    let vis = st.home_visible_indices();
                                    if !vis.is_empty() && vis.iter().all(|i| st.selected_bulbs.contains(i)) {
                                        st.selected_bulbs.clear();
                                    } else {
                                        st.selected_bulbs = vis.into_iter().collect();
                                    }
                                }
                            }
                        });
                        apply_view_visibility(hwnd);
                    }
                    ID_HOME_BTN_REM_SEL => {
                        commit_home_rename(hwnd, false);
                        let info = UI.with(|c| {
                            let g = c.borrow();
                            let s = g.as_ref()?;
                            let sel: Vec<usize> = s.selected_bulbs.iter().copied().filter(|&i| i < s.cfg.bulbs.len()).collect();
                            if s.busy || sel.is_empty() || s.cfg.bulbs.len() <= sel.len() {
                                return None;
                            }
                            let names: Vec<String> = sel.iter().map(|&i| s.cfg.bulbs[i].name.clone()).collect();
                            let dev_ids: Vec<String> = sel.iter().map(|&i| s.cfg.bulbs[i].device_id.clone()).collect();
                            Some((sel, names, dev_ids))
                        });
                        let Some((mut sel_indices, names, dev_ids)) = info else {
                            return 0;
                        };
                        let confirmed = if G_AUDIT_MODE.load(Ordering::Relaxed) {
                            true
                        } else {
                            let prompt = format!(
                                "Remove {} selected bulb(s) from your saved SmartBulb-LAN list?\r\n\r\n• {}\r\n\r\n(This only removes them from local config — physical bulbs stay paired to Wi-Fi/Cloud.)",
                                names.len(),
                                names.join("\r\n• ")
                            );
                            let w_msg = to_wide(&prompt);
                            let w_cap = to_wide("Remove Selected Bulbs — SmartBulb-LAN");
                            MessageBoxW(hwnd, w_msg.as_ptr(), w_cap.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
                        };
                        if !confirmed {
                            return 0;
                        }
                        for did in &dev_ids {
                            if !did.trim().is_empty() {
                                tuya_lan::close_pooled_lan_for(did);
                            }
                        }
                        sel_indices.sort_unstable_by(|a, b| b.cmp(a));
                        let snap = UI.with(|cell| {
                            let mut g = cell.borrow_mut();
                            let st = g.as_mut()?;
                            if st.busy {
                                return None;
                            }
                            let mut removed_names = Vec::new();
                            for idx in sel_indices {
                                if st.cfg.bulbs.len() <= 1 {
                                    break;
                                }
                                if let Ok(rname) = st.cfg.remove_bulb(idx) {
                                    removed_names.push(rname);
                                }
                            }
                            st.selected_bulbs.clear();
                            st.renaming_bulb_idx = None;
                            st.load_active_bulb_state();
                            st.prune_selection_and_scroll();
                            maybe_save_config(&st.cfg);
                            let log = st.push_log(format!(
                                "Removed {} bulb(s): {}. Active bulb is now '{}'.",
                                removed_names.len(),
                                removed_names.join(", "),
                                st.cfg.device_name
                            ));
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
                                log,
                            ))
                        });
                        if let Some((cfg, bulb, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr, (hl, txt))) = snap {
                            apply_bulb_fields_to_main_controls(
                                &cfg, &bulb, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr,
                            );
                            sync_log_control(hl, &txt);
                            clear_energy_info_cache();
                            sync_energy_window_targets();
                            sync_cloud_tools_bulbs();
                            let r_hw = G_ROUTES_HWND.load(Ordering::Acquire) as HWND;
                            if !r_hw.is_null() && IsWindow(r_hw) != 0 {
                                SendMessageW(r_hw, WM_CLOSE, 0, 0);
                            }
                            apply_view_visibility(hwnd);
                            tray_sync_from_state(hwnd);
                            sync_live_sync_snapshot(hwnd);
                        }
                    }
                    ID_HOME_BTN_GROUP_OPEN => {
                        let indices: Vec<usize> = UI.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| s.selected_bulbs.iter().copied().collect())
                                .unwrap_or_default()
                        });
                        if indices.len() >= 2 {
                            open_group_control_view(hwnd, indices);
                        }
                    }
                    ID_HOME_ROW_SEL_BASE..=ID_HOME_ROW_SEL_END => {
                        let slot = (id - ID_HOME_ROW_SEL_BASE) as usize;
                        UI.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                if !st.busy {
                                    let vis = st.home_visible_indices();
                                    if let Some(&idx) = vis.get(st.home_scroll + slot) {
                                        if !st.selected_bulbs.remove(&idx) {
                                            st.selected_bulbs.insert(idx);
                                        }
                                    }
                                }
                            }
                        });
                        apply_view_visibility(hwnd);
                    }
                    ID_HOME_ROW_REN_BASE..=ID_HOME_ROW_REN_END => {
                        let slot = (id - ID_HOME_ROW_REN_BASE) as usize;
                        enum RenAction {
                            Commit,
                            Start(usize),
                            SkipJustCommitted,
                        }
                        let act = UI.with(|c| {
                            let g = c.borrow();
                            let st = g.as_ref()?;
                            if st.busy {
                                return None;
                            }
                            let vis = st.home_visible_indices();
                            let idx = *vis.get(st.home_scroll + slot)?;
                            if st.renaming_bulb_idx == Some(idx) {
                                Some(RenAction::Commit)
                            } else if let Some((prev_idx, when)) = st.last_rename_commit {
                                if prev_idx == idx && when.elapsed() < Duration::from_millis(300) {
                                    Some(RenAction::SkipJustCommitted)
                                } else {
                                    Some(RenAction::Start(idx))
                                }
                            } else {
                                Some(RenAction::Start(idx))
                            }
                        });
                        match act {
                            Some(RenAction::Commit) => commit_home_rename(hwnd, true),
                            Some(RenAction::Start(idx)) => {
                                commit_home_rename(hwnd, true);
                                start_home_rename(hwnd, idx);
                            }
                            _ => {}
                        }
                    }
                    ID_HOME_ROW_PWR_BASE..=ID_HOME_ROW_PWR_END => {
                        let slot = (id - ID_HOME_ROW_PWR_BASE) as usize;
                        let target = UI.with(|c| {
                            let g = c.borrow();
                            let st = g.as_ref()?;
                            if st.busy {
                                return None;
                            }
                            let vis = st.home_visible_indices();
                            let idx = *vis.get(st.home_scroll + slot)?;
                            let b = st.cfg.bulbs.get(idx)?;
                            let want_on = !st.row_visual_status_at(idx).effective_power;
                            Some((idx, b.name.clone(), want_on))
                        });
                        if let Some((idx, name, want_on)) = target {
                            let verb = if want_on { "Turn ON" } else { "Turn OFF" };
                            dispatch_bulb_command(
                                &format!("Quick {verb}: {name}"),
                                BulbCommand::Power(want_on),
                                DispatchTarget::SingleIndex(idx),
                            );
                        }
                    }
                    ID_HOME_ROW_OPEN_BASE..=ID_HOME_ROW_OPEN_END => {
                        let slot = (id - ID_HOME_ROW_OPEN_BASE) as usize;
                        let idx_opt = UI.with(|c| {
                            let g = c.borrow();
                            let st = g.as_ref()?;
                            st.home_visible_indices().get(st.home_scroll + slot).copied()
                        });
                        if let Some(idx) = idx_opt {
                            switch_to_bulb_ui(hwnd, idx, true);
                        }
                    }
                    ID_HOME_BTN_ADD => {
                        commit_home_rename(hwnd, false);
                        autosave_main_fields(false);
                        let snap = UI.with(|cell| {
                            let mut g = cell.borrow_mut();
                            let st = g.as_mut()?;
                            if st.busy {
                                return None;
                            }
                            st.save_active_bulb_state();
                            let idx = st.cfg.add_new_bulb(None);
                            st.bulb = BulbState::initial();
                            st.view = MainView::BulbControl;
                            maybe_save_config(&st.cfg);
                            let log = st.push_log(format!(
                                "Added new bulb slot #{}: '{}'. Enter its IP/Device ID/Local Key, or go back to scan LAN / pair via BLE!",
                                idx + 1,
                                st.cfg.device_name
                            ));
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
                            ))
                        });
                        if let Some((
                            cfg, bulb, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr,
                            br_c, tp_c, col_c, scn_c, tmr_c, (hl, txt),
                        )) = snap
                        {
                            apply_bulb_fields_to_main_controls(
                                &cfg, &bulb, h_ip, h_id, h_lk, h_pr, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr,
                            );
                            apply_profile_control_enables(&cfg.profile, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
                            sync_log_control(hl, &txt);
                            sync_energy_window_targets();
                            sync_cloud_tools_bulbs();
                            apply_view_visibility(hwnd);
                            tray_sync_from_state(hwnd);
                            sync_live_sync_snapshot(hwnd);
                        }
                    }
                    ID_TRAY_POWER_ON => {
                        let target = UI.with(|c| c.borrow().as_ref().map(|s| s.effective_tray_target()).unwrap_or(DispatchTarget::CurrentView));
                        dispatch_bulb_command("Turn ON (Tray)", BulbCommand::Power(true), target);
                    }
                    ID_TRAY_POWER_OFF => {
                        let target = UI.with(|c| c.borrow().as_ref().map(|s| s.effective_tray_target()).unwrap_or(DispatchTarget::CurrentView));
                        dispatch_bulb_command("Turn OFF (Tray)", BulbCommand::Power(false), target);
                    }
                    ID_TRAY_QUERY => {
                        let cfg = read_form_config();
                        let (target, use_group_routes) = UI.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| {
                                    let t = s.effective_tray_target();
                                    let grp_rt = matches!(t, DispatchTarget::SelectedIndices(_));
                                    (t, grp_rt)
                                })
                                .unwrap_or((DispatchTarget::CurrentView, false))
                        });
                        dispatch_query_state(cfg, target, use_group_routes, false);
                    }
                    ID_TRAY_EXIT => {
                        exit_main_window(hwnd);
                    }
                    ID_BTN_AI_REVOKE => {
                        ai_consent::revoke_session_now(hwnd);
                    }
                    ID_BTN_EXPORT_CFG => handle_export_config(hwnd),
                    ID_BTN_IMPORT_CFG => handle_import_config(hwnd),
                    ID_BTN_SCAN_LAN => {
                        dispatch_scan_lan(read_form_config());
                    }
                    ID_BTN_POWER_ON => {
                        dispatch_bulb_command("Turn ON", BulbCommand::Power(true), DispatchTarget::CurrentView);
                    }
                    ID_BTN_POWER_OFF => {
                        dispatch_bulb_command("Turn OFF", BulbCommand::Power(false), DispatchTarget::CurrentView);
                    }
                    ID_BTN_QUERY | ID_HOME_BTN_REFRESH_ALL => {
                        autosave_main_fields(false);
                        let cfg = read_form_config();
                        let mode = cfg.transport.clone();
                        let mut is_group_query = false;
                        let target: DispatchTarget = if id == ID_HOME_BTN_REFRESH_ALL {
                            DispatchTarget::SelectedIndices(cfg.visible_bulb_indices_for_via(&mode))
                        } else {
                            UI.with(|c| {
                                let g = c.borrow();
                                let Some(st) = g.as_ref() else {
                                    return DispatchTarget::CurrentView;
                                };
                                if let Some(grp) = st.active_group_indices() {
                                    is_group_query = true;
                                    DispatchTarget::SelectedIndices(grp)
                                } else if st.view == MainView::Home {
                                    DispatchTarget::SelectedIndices(st.home_visible_indices())
                                } else {
                                    DispatchTarget::CurrentView
                                }
                            })
                        };
                        dispatch_query_state(cfg, target, is_group_query, id == ID_HOME_BTN_REFRESH_ALL);
                    }
                    ID_BTN_SYNC_SPECS => {
                        autosave_main_fields(false);
                        let cfg = read_form_config();
                        let group_indices = UI.with(|c| c.borrow().as_ref().and_then(|s| s.active_group_indices()));
                        dispatch_sync_specs(cfg, group_indices);
                    }
                    ID_ACT_APPLY_BRIGHT => {
                        let h_br = UI.with(|c| c.borrow().as_ref().map(|s| s.h_bright).unwrap_or(0));
                        let pct = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100);
                        apply_brightness_smart(pct);
                    }
                    ID_BTN_BR_10 | ID_BTN_BR_25 | ID_BTN_BR_50 | ID_BTN_BR_75 | ID_BTN_BR_100 => {
                        let pct = match id {
                            ID_BTN_BR_10 => 10,
                            ID_BTN_BR_25 => 25,
                            ID_BTN_BR_50 => 50,
                            ID_BTN_BR_75 => 75,
                            _ => 100,
                        };
                        apply_brightness_smart(pct);
                    }
                    ID_BTN_APPLY_WHITE => {
                        let (h_br, h_tp) = UI.with(|c| {
                            let g = c.borrow();
                            g.as_ref().map(|s| (s.h_bright, s.h_temp)).unwrap_or((0, 0))
                        });
                        let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100);
                        let tp = read_edit_string(h_tp as HWND).parse::<u32>().unwrap_or(50);
                        apply_white_mode(br, tp);
                    }
                    ID_BTN_TEMP_2700 | ID_BTN_TEMP_4500 | ID_BTN_TEMP_6500 => {
                        let tp = match id {
                            ID_BTN_TEMP_2700 => 0,
                            ID_BTN_TEMP_4500 => 50,
                            _ => 100,
                        };
                        let h_br = UI.with(|c| c.borrow().as_ref().map(|s| s.h_bright).unwrap_or(0));
                        let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100);
                        apply_white_mode(br, tp);
                    }
                    ID_BTN_COLOR_PICK => {
                        let (init_rgb, mut cust, h_br) = UI.with(|c| {
                            let g = c.borrow();
                            g.as_ref()
                                .map(|s| (s.bulb.rgb, s.cust_colors, s.h_bright))
                                .unwrap_or(((255, 0, 0), [rgb(255, 255, 255); 16], 0))
                        });
                        let mut cc = CHOOSECOLORW {
                            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as DWORD,
                            hwndOwner: hwnd,
                            hInstance: ptr::null_mut(),
                            rgbResult: rgb(init_rgb.0, init_rgb.1, init_rgb.2),
                            lpCustColors: cust.as_mut_ptr(),
                            Flags: CC_RGBINIT | CC_FULLOPEN,
                            lCustData: 0,
                            lpfnHook: ptr::null_mut(),
                            lpTemplateName: ptr::null(),
                        };
                        let orig_cust = cust;
                        let picked = ChooseColorW(&mut cc) != 0;
                        if cust != orig_cust {
                            let log_upd = UI.with(|c| {
                                let mut g = c.borrow_mut();
                                let st = g.as_mut()?;
                                st.cust_colors = cust;
                                st.cfg.custom_colors = format_custom_colors_hex(&cust);
                                if G_AUDIT_MODE.load(Ordering::Relaxed) {
                                    return None;
                                }
                                let msg = match persist_custom_colors(&st.cfg, &cust) {
                                    Ok(()) => "Saved custom colors to smartbulb_config.json.".to_string(),
                                    Err(e) => format!("ERROR saving custom colors: {e}"),
                                };
                                Some(st.push_log(msg))
                            });
                            if let Some((hl, txt)) = log_upd {
                                sync_log_control(hl, &txt);
                            }
                        }
                        if picked {
                            let (r, g, b) = colorref_to_rgb(cc.rgbResult);
                            let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100).clamp(1, 100);
                            dispatch_bulb_command(
                                &format!("RGB Color #{r:02X}{g:02X}{b:02X} (Bright {br}%)"),
                                BulbCommand::Color { r, g, b, bright_pct: Some(br) },
                                DispatchTarget::CurrentView,
                            );
                        }
                    }
                    ID_BTN_COL_RED | ID_BTN_COL_ORANGE | ID_BTN_COL_YELLOW | ID_BTN_COL_GREEN
                    | ID_BTN_COL_CYAN | ID_BTN_COL_BLUE | ID_BTN_COL_PURPLE | ID_BTN_COL_PINK => {
                        let (r, g, b) = match id {
                            ID_BTN_COL_RED => (255, 0, 0),
                            ID_BTN_COL_ORANGE => (255, 100, 0),
                            ID_BTN_COL_YELLOW => (255, 220, 0),
                            ID_BTN_COL_GREEN => (0, 255, 0),
                            ID_BTN_COL_CYAN => (0, 235, 255),
                            ID_BTN_COL_BLUE => (0, 60, 255),
                            ID_BTN_COL_PURPLE => (160, 0, 255),
                            _ => (255, 0, 150),
                        };
                        let h_br = UI.with(|c| c.borrow().as_ref().map(|s| s.h_bright).unwrap_or(0));
                        let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100).clamp(1, 100);
                        dispatch_bulb_command(
                            &format!("Color #{r:02X}{g:02X}{b:02X} (Bright {br}%)"),
                            BulbCommand::Color { r, g, b, bright_pct: Some(br) },
                            DispatchTarget::CurrentView,
                        );
                    }
                    ID_BTN_APPLY_SCENE => {
                        let (h_sc, h_br) = UI.with(|c| {
                            let g = c.borrow();
                            g.as_ref().map(|s| (s.h_scene, s.h_bright)).unwrap_or((0, 0))
                        });
                        let idx = SendMessageW(h_sc as HWND, CB_GETCURSEL, 0, 0).max(0) as usize;
                        let br = read_edit_string(h_br as HWND).parse::<u32>().unwrap_or(100).clamp(1, 100);
                        let name = SCENE_PRESETS.get(idx).map(|p| p.name).unwrap_or("Scene");
                        dispatch_bulb_command(
                            &format!("Apply Scene: {name} (Bright {br}%)"),
                            BulbCommand::Scene { idx, bright_pct: br },
                            DispatchTarget::CurrentView,
                        );
                    }
                    ID_BTN_SET_TIMER | ID_BTN_TIMER_15 | ID_BTN_TIMER_60 | ID_BTN_TIMER_0 => {
                        let snap = UI.with(|c| {
                            let g = c.borrow();
                            let s = g.as_ref()?;
                            if s.busy {
                                return None;
                            }
                            Some((s.h_timer, s.effective_detail_profile()))
                        });
                        if let Some((h_tm, prof)) = snap {
                            let raw_mins = match id {
                                ID_BTN_TIMER_15 => 15,
                                ID_BTN_TIMER_60 => 60,
                                ID_BTN_TIMER_0 => 0,
                                _ => read_edit_string(h_tm as HWND).trim().parse::<u32>().unwrap_or(0),
                            };
                            let (mins, secs) = clamp_timer_minutes(raw_mins, &prof);
                            set_edit_string(h_tm, &mins.to_string());
                            dispatch_bulb_command(
                                &format!("Timer = {mins} min ({secs} s)"),
                                BulbCommand::Timer { raw_mins },
                                DispatchTarget::CurrentView,
                            );
                        }
                    }
                    ID_BTN_SEND_RAW => {
                        let snap = UI.with(|c| {
                            let g = c.borrow();
                            let s = g.as_ref()?;
                            if s.busy {
                                return None;
                            }
                            Some((s.h_raw_id, s.h_raw_val))
                        });
                        if let Some((h_rid, h_rval)) = snap {
                            let raw_id = read_edit_string(h_rid as HWND);
                            let raw_val = read_edit_string(h_rval as HWND);
                            match validate_raw_dp_inputs(&raw_id, &raw_val) {
                                Ok((dp_id, dp_val_s)) => {
                                    let val = parse_raw_dp_value(&dp_val_s);
                                    dispatch_bulb_command(
                                        &format!("Raw DP {dp_id} = {dp_val_s}"),
                                        BulbCommand::RawDp { dp_id, val },
                                        DispatchTarget::CurrentView,
                                    );
                                }
                                Err(msg) => {
                                    let log_upd = UI.with(|c| c.borrow_mut().as_mut().map(|s| s.push_log(msg)));
                                    if let Some((hl, txt)) = log_upd {
                                        sync_log_control(hl, &txt);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            autosave_adv_fields(false);
            autosave_cloud_fields(false);
            autosave_qr_fields(false);
            autosave_main_fields(false);
            // Clicking [X] minimizes/hides cleanly to the System Tray; permanent exit is
            // triggered via Tray right-click -> "Exit SmartBulb-LAN" (ID_TRAY_EXIT) or OS shutdown.
            // Fall back to DestroyWindow in audit mode or if Explorer's tray icon could not be installed.
            let audit = G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed);
            let hid_to_tray = !audit && tray_hide_window(hwnd, true);
            if should_destroy_on_wm_close(audit, hid_to_tray) {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                exit_main_window(hwnd);
            }
            0
        }
        WM_DESTROY => {
            G_MAIN_HWND.store(0, Ordering::Release);
            unregister_global_hotkeys(hwnd);
            ai_consent::revoke_session_now(ptr::null_mut());
            crate::sim_bulb::stop_global_demo_lab();
            stop_agent_bridge();
            stop_live_sync_monitor();
            crate::energy::energy_flush_to_disk();
            tray_remove(hwnd);
            KillTimer(hwnd, ID_TIMER_QR_KEEPALIVE);
            stop_hotkey_ramp(hwnd);
            tuya_lan::close_pooled_lan();
            tuya_cloud::clear_token_cache();
            G_QR_GEN.fetch_add(1, Ordering::AcqRel);
            for atom in [&G_HELP_HWND, &G_CLOUD_HWND, &G_QR_HWND, &G_ADV_HWND, &G_ABOUT_HWND, &G_AI_AUTH_HWND, &G_ROUTES_HWND, &G_CLOUD_TOOLS_HWND, &G_ENERGY_HWND, &G_FLYOUT_HWND] {
                let h = atom.swap(0, Ordering::AcqRel) as HWND;
                if !h.is_null() && IsWindow(h) != 0 {
                    DestroyWindow(h);
                }
            }
            G_BRUSH_INPUT.store(0, Ordering::Release);
            G_BRUSH_CARD.store(0, Ordering::Release);
            G_FONT_BOLD.store(0, Ordering::Release);
            G_FONT_MONO.store(0, Ordering::Release);
            G_FONT_UI.store(0, Ordering::Release);
            let old = UI.with(|c| c.borrow_mut().take());
            if let Some(st) = old {
                if st.font_title != 0 { DeleteObject(st.font_title as HGDIOBJ); }
                if st.font_bold != 0 { DeleteObject(st.font_bold as HGDIOBJ); }
                if st.font_ui != 0 { DeleteObject(st.font_ui as HGDIOBJ); }
                if st.font_mono != 0 { DeleteObject(st.font_mono as HGDIOBJ); }
                if st.brush_input != 0 { DeleteObject(st.brush_input as HGDIOBJ); }
                if st.brush_card != 0 { DeleteObject(st.brush_card as HGDIOBJ); }
            }
            PostQuitMessage(0);
            0
        }
        _ => {
            let tb_msg = tray_taskbar_created_msg();
            if tb_msg != 0 && msg == tb_msg {
                tray_install(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(test)]
mod close_behavior_tests {
    use super::should_destroy_on_wm_close;

    #[test]
    fn test_wm_close_hides_to_tray_only_when_not_audit_and_tray_succeeded() {
        // Normal desktop with System Tray installed -> stay alive hidden in tray!
        assert!(!should_destroy_on_wm_close(false, true));
        // Explorer/System Tray unavailable -> safe fallback destroys window instead of stranding user!
        assert!(should_destroy_on_wm_close(false, false));
        // --ui-audit mode -> always destroy cleanly!
        assert!(should_destroy_on_wm_close(true, true));
        assert!(should_destroy_on_wm_close(true, false));
    }
}
