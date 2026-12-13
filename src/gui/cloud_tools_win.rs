use super::*;
use crate::tuya_cloud_ext;
use crate::util::now_ms_u64;

// =========================================================================
// CLOUD TOOLS SUBWINDOW
//   1. Smart Life Tap-to-Run Scenes (Cloud QR)
//   2. Cloud-Lock (LAN-Only Privacy Mode) & Bidirectional Cloud Rename (Tuya Dev)
//   3. Offline State Queue via Thing Shadow Desired (Tuya Dev)
//   4. Forensic Cloud Insights: Wi-Fi RSSI, Uptime, Outages & Hidden DPs
// =========================================================================

const CT_BASE_W: i32 = 780;
const CT_BASE_H: i32 = 628;

static G_CT_BULB: AtomicUsize = AtomicUsize::new(0);
static G_CT_SCENE: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_CT_RENAME: AtomicUsize = AtomicUsize::new(0);
static G_CT_DESIRED_ACT: AtomicUsize = AtomicUsize::new(0);
static G_CT_DESIRED_TTL: AtomicUsize = AtomicUsize::new(0);
static G_CT_HOURS: AtomicUsize = AtomicUsize::new(0);
static G_CT_REPORT: AtomicUsize = AtomicUsize::new(0);
static G_CT_BUSY: AtomicBool = AtomicBool::new(false);
static G_CT_GEN: AtomicU32 = AtomicU32::new(0);

static G_CT_SCENES_CACHE: OnceLock<Mutex<Vec<tuya_sharing::QrScene>>> = OnceLock::new();
static G_CT_STATUS_TEXT: OnceLock<Mutex<String>> = OnceLock::new();
static G_CT_OUTCOME: OnceLock<Mutex<Option<CloudToolsOutcome>>> = OnceLock::new();

fn ct_scenes_cache() -> &'static Mutex<Vec<tuya_sharing::QrScene>> {
    G_CT_SCENES_CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

fn ct_status_text() -> &'static Mutex<String> {
    G_CT_STATUS_TEXT.get_or_init(|| Mutex::new("READY — SELECT A TOOL BELOW".to_string()))
}

fn ct_outcome_slot() -> &'static Mutex<Option<CloudToolsOutcome>> {
    G_CT_OUTCOME.get_or_init(|| Mutex::new(None))
}

struct CloudToolsOutcome {
    gen: u32,
    status_badge: String,
    report_text: String,
    main_log_line: String,
    loaded_scenes: Option<Vec<tuya_sharing::QrScene>>,
    refreshed_qr: Option<QrSession>,
    renamed_bulb: Option<(usize, String)>,
}

const DESIRED_ACTIONS: [&str; 9] = [
    "Turn ON",
    "Turn OFF",
    "Warm White 25% (2700K)",
    "Warm White 100% (2700K)",
    "Neutral White 100% (4500K)",
    "Cool Daylight 100% (6500K)",
    "Night Red 20%",
    "Relax Blue 40%",
    "Current Bulb RGB Color",
];

const DESIRED_TTLS: [(&str, u64); 5] = [
    ("1 hour", 3_600),
    ("6 hours", 21_600),
    ("24 hours", 86_400),
    ("3 days", 259_200),
    ("7 days", 604_800),
];

const INSIGHTS_WINDOWS: [(&str, u32); 4] = [
    ("6 hours", 6),
    ("24 hours", 24),
    ("3 days (72h)", 72),
    ("7 days (168h)", 168),
];

fn ct_fmt_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

fn ct_fmt_age(now_ms: u64, ts_ms: Option<u64>) -> String {
    match ts_ms {
        Some(ts) if now_ms >= ts => format!("{} ago", ct_fmt_duration(now_ms - ts)),
        Some(_) => "just now".to_string(),
        None => "unknown".to_string(),
    }
}

fn desired_action_dps_for_index(
    idx: usize,
    prof: &DeviceProfile,
    cur_rgb: (u8, u8, u8),
    cur_bright: u32,
) -> Map<String, Value> {
    match idx {
        0 => build_power_dps_p(true, prof),
        1 => build_power_dps_p(false, prof),
        2 => build_white_dps_p(25, 0, prof),
        3 => build_white_dps_p(100, 0, prof),
        4 => build_white_dps_p(100, 50, prof),
        5 => build_white_dps_p(100, 100, prof),
        6 => build_color_dps_p(255, 24, 0, Some(20), prof),
        7 => build_color_dps_p(0, 110, 255, Some(40), prof),
        _ => build_color_dps_p(cur_rgb.0, cur_rgb.1, cur_rgb.2, Some(cur_bright.clamp(1, 100)), prof),
    }
}

fn format_insights_for_gui(bulb_name: &str, r: &tuya_cloud_ext::BulbCloudInsights, now_ms: u64) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "=== Forensic Cloud Insights: '{}' (last {:.1}h) ===",
        bulb_name, r.window_hours
    ));
    lines.push(format!(
        "Last Shadow Change : {}",
        ct_fmt_age(now_ms, r.shadow_latest_time_ms)
    ));
    if r.wifi_health.samples > 0 {
        lines.push(format!(
            "Wi-Fi Signal (RSSI): {} | latest={} dBm | avg={:.1} dBm | min/max={}/{} dBm ({} samples)",
            r.wifi_health.quality,
            r.wifi_health.latest_rssi_dbm.unwrap_or(0),
            r.wifi_health.avg_rssi_dbm.unwrap_or(0.0),
            r.wifi_health.min_rssi_dbm.unwrap_or(0),
            r.wifi_health.max_rssi_dbm.unwrap_or(0),
            r.wifi_health.samples
        ));
    } else {
        lines.push("Wi-Fi Signal (RSSI): No RSSI telemetry logged in this window.".to_string());
    }
    lines.push(format!(
        "Power Uptime       : {} ON ({:.1}%) | {} OFF | Cycles: {} ON / {} OFF | Now={} [{}]",
        ct_fmt_duration(r.uptime.on_ms),
        r.uptime.on_pct,
        ct_fmt_duration(r.uptime.off_ms),
        r.uptime.on_cycles,
        r.uptime.off_cycles,
        match r.uptime.current_power {
            Some(true) => "ON",
            Some(false) => "OFF",
            None => "Unknown",
        },
        r.uptime.data_source
    ));
    lines.push(format!(
        "Stability & Events : {} total | online={} offline={} restarts/outages={} cloud_cmds={} dp_reports={}",
        r.stability.total_events,
        r.stability.online_events,
        r.stability.offline_events,
        r.stability.suspected_power_outages,
        r.stability.cloud_command_events,
        r.stability.dp_report_events
    ));
    if r.hidden_dps.is_empty() {
        lines.push("Hidden / Unmapped DPs: none (all observed DPs match your DeviceProfile).".to_string());
    } else {
        lines.push(format!("Hidden / Unmapped DPs Discovered ({}):", r.hidden_dps.len()));
        for h in &r.hidden_dps {
            lines.push(format!(
                "  * {} (dp={}, src={}): sample={} ({})",
                h.code,
                h.dp_id.as_deref().unwrap_or("?"),
                h.source,
                h.sample_value,
                ct_fmt_age(now_ms, h.last_seen_ms)
            ));
        }
    }
    if !r.recent_events.is_empty() {
        lines.push(format!("Recent Events (up to {}):", r.recent_events.len().min(8)));
        for ev in r.recent_events.iter().take(8) {
            let extra = if ev.code.is_empty() {
                String::new()
            } else {
                format!(" {}={}", ev.code, ev.value)
            };
            lines.push(format!(
                "  - [{}] {}{}",
                ct_fmt_age(now_ms, Some(ev.event_time_ms)),
                ev.event_label,
                extra
            ));
        }
    }
    for n in &r.notes {
        lines.push(format!("Note: {n}"));
    }
    lines.join("\r\n")
}

unsafe fn ct_set_status(hwnd: HWND, text: &str, busy: bool) {
    G_CT_BUSY.store(busy, Ordering::Release);
    if let Ok(mut g) = ct_status_text().lock() {
        *g = text.to_string();
    }
    let btn_ids = [
        ID_CT_BTN_QR_SCENES,
        ID_CT_BTN_QR_RUN,
        ID_CT_BTN_LOCK_STATUS,
        ID_CT_BTN_LOCK_ON,
        ID_CT_BTN_LOCK_OFF,
        ID_CT_BTN_RENAME,
        ID_CT_BTN_DESIRED_SET,
        ID_CT_BTN_DESIRED_SHOW,
        ID_CT_BTN_PULSE_PROBE,
        ID_CT_BTN_INSIGHTS,
    ];
    for id in btn_ids {
        let ch = GetDlgItem(hwnd, id as i32);
        if !ch.is_null() {
            EnableWindow(ch, if busy { 0 } else { 1 });
        }
    }
    invalidate_with_children(hwnd);
}

unsafe fn ct_selected_bulb_index() -> usize {
    let hb = G_CT_BULB.load(Ordering::Acquire) as HWND;
    if !hb.is_null() && IsWindow(hb) != 0 {
        let sel = SendMessageW(hb, CB_GETCURSEL, 0, 0);
        if sel >= 0 {
            return sel as usize;
        }
    }
    UI.with(|c| c.borrow().as_ref().map(|s| s.cfg.active_bulb_index).unwrap_or(0))
}

unsafe fn ct_sync_rename_field_from_selected_bulb() {
    let idx = ct_selected_bulb_index();
    let name = UI.with(|c| {
        c.borrow()
            .as_ref()
            .and_then(|s| s.cfg.bulbs.get(idx).map(|b| b.name.clone()))
            .unwrap_or_default()
    });
    set_edit_string(G_CT_RENAME.load(Ordering::Acquire), &name);
}

pub(super) unsafe fn sync_cloud_tools_bulbs() {
    let hw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
    let hb = G_CT_BULB.load(Ordering::Acquire) as HWND;
    if hw.is_null() || IsWindow(hw) == 0 || hb.is_null() || IsWindow(hb) == 0 {
        return;
    }
    let prev_sel = SendMessageW(hb, CB_GETCURSEL, 0, 0);
    let (items, active_idx) = UI.with(|c| {
        let g = c.borrow();
        let Some(st) = g.as_ref() else {
            return (Vec::new(), 0usize);
        };
        let list: Vec<String> = st
            .cfg
            .bulbs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let src = if b.cloud_sources.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", b.cloud_sources.join("+").to_ascii_uppercase())
                };
                format!("{}. {}{}", i + 1, truncate_chars(&b.name, 28), src)
            })
            .collect();
        (list, st.cfg.active_bulb_index)
    });
    SendMessageW(hb, CB_RESETCONTENT, 0, 0);
    for label in &items {
        let w = to_wide(label);
        SendMessageW(hb, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    let target = if prev_sel >= 0 && (prev_sel as usize) < items.len() {
        prev_sel as usize
    } else {
        active_idx.min(items.len().saturating_sub(1))
    };
    if !items.is_empty() {
        SendMessageW(hb, CB_SETCURSEL, target, 0);
    }
    ct_sync_rename_field_from_selected_bulb();
}

unsafe fn ct_populate_scenes_combo(scenes: &[tuya_sharing::QrScene]) {
    let hs = G_CT_SCENE.load(Ordering::Acquire) as HWND;
    if hs.is_null() || IsWindow(hs) == 0 {
        return;
    }
    SendMessageW(hs, CB_RESETCONTENT, 0, 0);
    if scenes.is_empty() {
        let w = to_wide("(No Tap-to-Run scenes loaded)");
        SendMessageW(hs, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        SendMessageW(hs, CB_SETCURSEL, 0, 0);
        return;
    }
    for s in scenes {
        let lbl = format!(
            "{} — {} ({} act.)",
            truncate_chars(&s.name, 26),
            truncate_chars(&s.home_name, 14),
            s.action_count
        );
        let w = to_wide(&lbl);
        SendMessageW(hs, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    SendMessageW(hs, CB_SETCURSEL, 0, 0);
}

unsafe fn ct_snapshot_target() -> Option<(usize, AppConfig, BulbEntry, BulbState, Option<QrSession>)> {
    let idx = ct_selected_bulb_index();
    UI.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let bulb = st.cfg.bulbs.get(idx)?.clone();
        let bstate = st.bulb_state_at(idx);
        let qr = QrSession::from_config(&st.cfg);
        Some((idx, st.cfg.clone(), bulb, bstate, qr))
    })
}

unsafe fn ct_spawn_worker<F>(hwnd: HWND, busy_label: &str, f: F)
where
    F: FnOnce(u32) -> CloudToolsOutcome + Send + 'static,
{
    if G_CT_BUSY.load(Ordering::Acquire) {
        return;
    }
    let gen = G_CT_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    ct_set_status(hwnd, busy_label, true);
    let hwnd_raw = hwnd as usize;
    thread::spawn(move || {
        let out = f(gen);
        if let Ok(mut slot) = ct_outcome_slot().lock() {
            *slot = Some(out);
        }
        let target = hwnd_raw as HWND;
        if !target.is_null() && IsWindow(target) != 0 {
            let _ = PostMessageW(target, WM_APP_CLOUD_TOOLS_DONE, 0, 0);
        }
    });
}

unsafe fn paint_cloud_tools(hwnd: HWND) {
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

    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let s = |v: i32| sc(v, p);
    let rad = s(10);
    let f_bold = G_FONT_BOLD.load(Ordering::Acquire) as HFONT;
    let f_ui = G_FONT_UI.load(Ordering::Acquire) as HFONT;
    let busy = G_CT_BUSY.load(Ordering::Acquire);
    let status_txt = ct_status_text()
        .lock()
        .map(|g| {
            if g.as_str() == "READY — SELECT A TOOL BELOW" {
                t(TextKey::CtStatusReady).to_string()
            } else {
                g.clone()
            }
        })
        .unwrap_or_else(|_| t(TextKey::CtStatusReady).to_string());

    // Header bar
    G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
    draw_text(
        mem_dc,
        t(TextKey::CtTargetBulb),
        RECT { left: s(16), top: s(12), right: s(102), bottom: s(38) },
        col_muted(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    let pill_bg = if busy { col_amber_bg() } else { col_slate_bg() };
    let pill_fg = if busy { col_amber() } else { col_text() };
    let pill_border = if busy { col_amber_border() } else { col_slate_border() };
    let pill_r = RECT { left: s(482), top: s(12), right: cw - s(16), bottom: s(38) };
    draw_round_box(mem_dc, pill_r, pill_bg, pill_border, s(8));
    G_AUDIT_DRAW_BG.store(pill_bg, Ordering::Relaxed);
    draw_text(
        mem_dc,
        &status_txt,
        RECT { left: pill_r.left + s(8), top: pill_r.top, right: pill_r.right - s(8), bottom: pill_r.bottom },
        pill_fg,
        f_bold,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Card 1: Tap-to-Run Scenes (Cloud QR)
    draw_round_box(mem_dc, RECT { left: s(16), top: s(46), right: cw - s(16), bottom: s(124) }, col_card(), col_border(), rad);
    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
    draw_text(
        mem_dc,
        t(TextKey::CtCard1Title),
        RECT { left: s(28), top: s(49), right: cw - s(28), bottom: s(68) },
        col_blue(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard1Scene),
        RECT { left: s(158), top: s(70), right: s(206), bottom: s(98) },
        col_muted(),
        f_ui,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard1Hint),
        RECT { left: s(28), top: s(102), right: cw - s(28), bottom: s(120) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Card 2: Cloud-Lock & Bidirectional Cloud Rename (Tuya Dev)
    draw_round_box(mem_dc, RECT { left: s(16), top: s(130), right: cw - s(16), bottom: s(226) }, col_card(), col_border(), rad);
    draw_text(
        mem_dc,
        t(TextKey::CtCard2Title),
        RECT { left: s(28), top: s(133), right: cw - s(28), bottom: s(152) },
        col_blue(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard2Hint),
        RECT { left: s(500), top: s(154), right: cw - s(28), bottom: s(182) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard2NewName),
        RECT { left: s(28), top: s(190), right: s(108), bottom: s(218) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    // Card 3: Offline State Queue (Thing Shadow Desired)
    draw_round_box(mem_dc, RECT { left: s(16), top: s(232), right: cw - s(16), bottom: s(322) }, col_card(), col_border(), rad);
    draw_text(
        mem_dc,
        t(TextKey::CtCard3Title),
        RECT { left: s(28), top: s(235), right: cw - s(28), bottom: s(254) },
        col_blue(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard3State),
        RECT { left: s(28), top: s(258), right: s(72), bottom: s(286) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        "TTL:",
        RECT { left: s(346), top: s(258), right: s(380), bottom: s(286) },
        col_muted(),
        f_ui,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard3Hint),
        RECT { left: s(28), top: s(292), right: cw - s(28), bottom: s(314) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Card 4: OmniPulse v2 / Cloud Pulse Live Sync Status & Diagnostics
    draw_round_box(mem_dc, RECT { left: s(16), top: s(328), right: cw - s(16), bottom: s(388) }, col_card(), col_border(), rad);
    draw_text(
        mem_dc,
        t(TextKey::CtCard4Title),
        RECT { left: s(28), top: s(331), right: cw - s(28), bottom: s(350) },
        col_blue(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    let snap = crate::cloud_push::cloud_pulse_snapshot();
    let has_sse = UI.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|st| !st.cfg.cloud_sse_url.trim().is_empty())
    });
    let rtt_lbl = if snap.last_https_rtt_ms > 0 {
        format!("{} {}ms", snap.negotiated_http_protocol, snap.last_https_rtt_ms)
    } else {
        "RTT: -".to_string()
    };
    let sse_tag = if has_sse { " | SSE:ON" } else { "" };
    let pulse_line = format!(
        "{} | {} | CRDT anti-echo: {}{}",
        snap.mode_label, rtt_lbl, snap.crdt_stale_echoes_blocked, sse_tag
    );
    draw_text(
        mem_dc,
        &pulse_line,
        RECT { left: s(160), top: s(354), right: cw - s(28), bottom: s(382) },
        col_text(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Card 5: Forensic Cloud Insights & Live Output Panel
    draw_round_box(mem_dc, RECT { left: s(16), top: s(394), right: cw - s(16), bottom: ch - s(12) }, col_card(), col_border(), rad);
    draw_text(
        mem_dc,
        t(TextKey::CtCard5Title),
        RECT { left: s(28), top: s(397), right: cw - s(28), bottom: s(416) },
        col_green(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard5Window),
        RECT { left: s(28), top: s(420), right: s(86), bottom: s(448) },
        col_muted(),
        f_ui,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    draw_text(
        mem_dc,
        t(TextKey::CtCard5Hint),
        RECT { left: s(446), top: s(420), right: cw - s(28), bottom: s(448) },
        col_muted(),
        f_ui,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    BitBlt(hdc_win, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn cloud_tools_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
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
            let f_bold = G_FONT_BOLD.load(Ordering::Acquire) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Acquire) as HFONT;
            let f_mono = G_FONT_MONO.load(Ordering::Acquire) as HFONT;

            // Header target bulb selector
            let h_bulb = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(108),
                s(12),
                s(360),
                s(200),
                ID_CT_COMBO_BULB,
                f_ui,
            );
            G_CT_BULB.store(h_bulb as usize, Ordering::Release);

            // Card 1: Smart Life Tap-to-Run Scenes
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(70), s(122), s(28), ID_CT_BTN_QR_SCENES, f_bold);
            let h_scene = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(212),
                s(72),
                s(398),
                s(200),
                ID_CT_COMBO_SCENE,
                f_ui,
            );
            G_CT_SCENE.store(h_scene as usize, Ordering::Release);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(620), s(70), s(132), s(28), ID_CT_BTN_QR_RUN, f_bold);

            // Card 2: Cloud-Lock & Bidirectional Cloud Rename
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(154), s(122), s(28), ID_CT_BTN_LOCK_STATUS, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(158), s(154), s(188), s(28), ID_CT_BTN_LOCK_ON, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(354), s(154), s(136), s(28), ID_CT_BTN_LOCK_OFF, f_bold);
            let h_ren = create_child(
                hwnd,
                "EDIT",
                "",
                WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP,
                s(114),
                s(192),
                s(444),
                s(24),
                ID_CT_EDIT_RENAME,
                f_ui,
            );
            G_CT_RENAME.store(h_ren as usize, Ordering::Release);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(568), s(190), s(184), s(28), ID_CT_BTN_RENAME, f_bold);

            // Card 3: Offline State Queue (Thing Shadow Desired)
            let h_act = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(78),
                s(260),
                s(260),
                s(220),
                ID_CT_COMBO_DESIRED_ACT,
                f_ui,
            );
            for item in DESIRED_ACTIONS {
                let w = to_wide(item);
                SendMessageW(h_act, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            SendMessageW(h_act, CB_SETCURSEL, 2, 0); // Default: Warm White 25% (2700K)
            G_CT_DESIRED_ACT.store(h_act as usize, Ordering::Release);

            let h_ttl = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(386),
                s(260),
                s(118),
                s(160),
                ID_CT_COMBO_DESIRED_TTL,
                f_ui,
            );
            for (lbl, _) in DESIRED_TTLS {
                let w = to_wide(lbl);
                SendMessageW(h_ttl, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            SendMessageW(h_ttl, CB_SETCURSEL, 2, 0); // Default: 24 hours
            G_CT_DESIRED_TTL.store(h_ttl as usize, Ordering::Release);

            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(514), s(258), s(114), s(28), ID_CT_BTN_DESIRED_SET, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(636), s(258), s(116), s(28), ID_CT_BTN_DESIRED_SHOW, f_bold);

            // Card 4: Cloud Pulse / OmniPulse v2 Probe (advanced --sse / anchor stays cleanly in CLI)
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(354), s(122), s(28), ID_CT_BTN_PULSE_PROBE, f_bold);

            // Card 5: Forensic Insights & Live Diagnostic Output Panel
            let h_hrs = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(92),
                s(422),
                s(148),
                s(150),
                ID_CT_COMBO_HOURS,
                f_ui,
            );
            for (lbl, _) in INSIGHTS_WINDOWS {
                let w = to_wide(lbl);
                SendMessageW(h_hrs, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            SendMessageW(h_hrs, CB_SETCURSEL, 1, 0); // Default: 24 hours
            G_CT_HOURS.store(h_hrs as usize, Ordering::Release);

            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(250), s(420), s(186), s(28), ID_CT_BTN_INSIGHTS, f_bold);

            let welcome = "Ready. Choose a tool above:\r\n\
  - [Load Scenes] / [Run Scene]: Smart Life Tap-to-Run automations via Cloud QR.\r\n\
  - [Lock Cloud (LAN Only)]: Freezes remote app/Alexa while local LAN TCP 6668 stays active.\r\n\
  - [Queue State]: Queues a Thing Shadow Desired state for offline / wall-switched-off bulbs.\r\n\
  - [Probe Pulse]: Live Cloud Pulse / OmniPulse v2 diagnostics (WSS Push, HTTP RTT, CRDT, Merkle).\r\n\
  - [Run Forensic Insights]: Wi-Fi RSSI health, ON uptime, power outages & hidden DP discovery.";
            let h_rep = create_child(
                hwnd,
                "EDIT",
                welcome,
                WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY,
                s(28),
                s(454),
                s(724),
                s(152),
                ID_CT_EDIT_REPORT,
                f_mono,
            );
            G_CT_REPORT.store(h_rep as usize, Ordering::Release);

            // Populate cached QR scenes if already loaded earlier in this session
            let cached_scenes = ct_scenes_cache().lock().map(|g| g.clone()).unwrap_or_default();
            ct_populate_scenes_combo(&cached_scenes);

            G_CLOUD_TOOLS_HWND.store(hwnd as usize, Ordering::Release);
            sync_cloud_tools_bulbs();
            ct_set_status(hwnd, "READY — SELECT A TOOL BELOW", false);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_cloud_tools(hwnd);
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Acquire) as LRESULT
        }
        WM_DRAWITEM => {
            let dis = &*(lparam as *const DRAWITEMSTRUCT);
            draw_owner_button(dis);
            1
        }
        WM_APP_CLOUD_TOOLS_DONE => {
            let out_opt = ct_outcome_slot().lock().ok().and_then(|mut g| g.take());
            if let Some(out) = out_opt {
                if out.gen == G_CT_GEN.load(Ordering::Acquire) {
                    set_edit_string(G_CT_REPORT.load(Ordering::Acquire), &out.report_text);
                    if let Some(scenes) = out.loaded_scenes {
                        if let Ok(mut c) = ct_scenes_cache().lock() {
                            *c = scenes.clone();
                        }
                        ct_populate_scenes_combo(&scenes);
                    }
                    let mut need_main_repaint = false;
                    let log_upd = UI.with(|cell| {
                        let mut g = cell.borrow_mut();
                        let st = g.as_mut()?;
                        let mut changed_cfg = false;
                        if let Some(qr) = out.refreshed_qr {
                            qr.save_into_config(&mut st.cfg);
                            changed_cfg = true;
                        }
                        if let Some((idx, new_name)) = out.renamed_bulb {
                            if let Some(b) = st.cfg.bulbs.get_mut(idx) {
                                b.name = new_name.clone();
                            }
                            if idx == st.cfg.active_bulb_index {
                                st.cfg.device_name = new_name;
                            }
                            changed_cfg = true;
                            need_main_repaint = true;
                        }
                        if changed_cfg {
                            maybe_save_config(&st.cfg);
                        }
                        Some(st.push_log(out.main_log_line))
                    });
                    if let Some((hl, txt)) = log_upd {
                        sync_log_control(hl, &txt);
                    }
                    if need_main_repaint {
                        sync_cloud_tools_bulbs();
                        sync_energy_window_targets();
                        let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                        if !main_hw.is_null() && IsWindow(main_hw) != 0 {
                            apply_view_visibility(main_hw);
                            tray_sync_from_state(main_hw);
                        }
                    }
                    ct_set_status(hwnd, &out.status_badge, false);
                }
            } else {
                ct_set_status(hwnd, "READY", false);
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as u16;
            if id == ID_CT_COMBO_BULB && code == CBN_SELCHANGE {
                ct_sync_rename_field_from_selected_bulb();
                return 0;
            }
            if code != BN_CLICKED {
                return 0;
            }
            match id {
                ID_CT_BTN_QR_SCENES => {
                    let Some((_, _, _, _, qr_opt)) = ct_snapshot_target() else {
                        return 0;
                    };
                    let Some(mut sess) = qr_opt else {
                        let msg = "No Cloud QR session signed in.\r\nOpen [Cloud / QR Setup] -> [QR Login] first to load Smart Life Tap-to-Run scenes.";
                        set_edit_string(G_CT_REPORT.load(Ordering::Acquire), msg);
                        ct_set_status(hwnd, "QR LOGIN REQUIRED", false);
                        return 0;
                    };
                    ct_spawn_worker(hwnd, "LOADING QR SCENES...", move |gen| {
                        let old_at = sess.access_token.clone();
                        let old_rt = sess.refresh_token.clone();
                        match tuya_sharing::fetch_qr_scenes(&mut sess) {
                            Ok(scenes) => {
                                clear_qr_session_expired();
                                let refreshed = if sess.access_token != old_at || sess.refresh_token != old_rt {
                                    Some(sess)
                                } else {
                                    None
                                };
                                let report = if scenes.is_empty() {
                                    "Connected to Smart Life Cloud QR (200 OK), but no Tap-to-Run scenes were found in your account.\r\nCreate a Tap-to-Run scene in the Smart Life / Tuya Smart app, then click [Load Scenes] again.".to_string()
                                } else {
                                    let mut lines = vec![format!("Loaded {} Smart Life Tap-to-Run scene(s):", scenes.len())];
                                    for (i, sc_item) in scenes.iter().enumerate() {
                                        lines.push(format!(
                                            "  {}. '{}' | Home='{}' | Actions={} | Enabled={}",
                                            i + 1,
                                            sc_item.name,
                                            sc_item.home_name,
                                            sc_item.action_count,
                                            sc_item.enabled
                                        ));
                                    }
                                    lines.join("\r\n")
                                };
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: format!("LOADED {} SCENE(S)", scenes.len()),
                                    report_text: report,
                                    main_log_line: format!("Cloud Tools: loaded {} Smart Life Tap-to-Run scene(s).", scenes.len()),
                                    loaded_scenes: Some(scenes),
                                    refreshed_qr: refreshed,
                                    renamed_bulb: None,
                                }
                            }
                            Err(e) => {
                                if tuya_sharing::is_token_expired_error(&e) {
                                    mark_qr_session_expired(true);
                                }
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: "QR SCENES FAILED".to_string(),
                                    report_text: format!("Failed to load Smart Life Tap-to-Run scenes:\r\n{e}"),
                                    main_log_line: format!("Cloud Tools: Load QR Scenes failed ({e})."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                }
                            }
                        }
                    });
                }
                ID_CT_BTN_QR_RUN => {
                    let Some((_, _, _, _, qr_opt)) = ct_snapshot_target() else {
                        return 0;
                    };
                    let Some(mut sess) = qr_opt else {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "No Cloud QR session signed in. Open [Cloud / QR Setup] -> [QR Login] first.",
                        );
                        ct_set_status(hwnd, "QR LOGIN REQUIRED", false);
                        return 0;
                    };
                    let hs = G_CT_SCENE.load(Ordering::Acquire) as HWND;
                    let sel = SendMessageW(hs, CB_GETCURSEL, 0, 0);
                    let chosen = ct_scenes_cache()
                        .lock()
                        .ok()
                        .and_then(|g| if sel >= 0 { g.get(sel as usize).cloned() } else { None });
                    let Some(scene) = chosen else {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "Click [Load Scenes] first to fetch your Smart Life Tap-to-Run scenes.",
                        );
                        ct_set_status(hwnd, "LOAD SCENES FIRST", false);
                        return 0;
                    };
                    ct_spawn_worker(hwnd, "RUNNING SCENE...", move |gen| {
                        let old_at = sess.access_token.clone();
                        let old_rt = sess.refresh_token.clone();
                        match tuya_sharing::trigger_qr_scene(&mut sess, &scene.home_id, &scene.scene_id) {
                            Ok(msg) => {
                                clear_qr_session_expired();
                                let refreshed = if sess.access_token != old_at || sess.refresh_token != old_rt {
                                    Some(sess)
                                } else {
                                    None
                                };
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: "SCENE TRIGGERED".to_string(),
                                    report_text: format!(
                                        "Triggered Smart Life Tap-to-Run scene '{}' (Home: '{}')!\r\n{msg}",
                                        scene.name, scene.home_name
                                    ),
                                    main_log_line: format!("Cloud Tools: triggered Tap-to-Run scene '{}'.", scene.name),
                                    loaded_scenes: None,
                                    refreshed_qr: refreshed,
                                    renamed_bulb: None,
                                }
                            }
                            Err(e) => {
                                if tuya_sharing::is_token_expired_error(&e) {
                                    mark_qr_session_expired(true);
                                }
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: "SCENE ERROR".to_string(),
                                    report_text: format!("Failed to trigger scene '{}':\r\n{e}", scene.name),
                                    main_log_line: format!("Cloud Tools: trigger scene '{}' failed ({e}).", scene.name),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                }
                            }
                        }
                    });
                }
                ID_CT_BTN_LOCK_STATUS | ID_CT_BTN_LOCK_ON | ID_CT_BTN_LOCK_OFF => {
                    let Some((_, cfg, bulb, _, _)) = ct_snapshot_target() else {
                        return 0;
                    };
                    if !cfg.has_cloud_credentials() || bulb.device_id.trim().is_empty() {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "Cloud-Lock requires Tuya Developer BYOK credentials and a bulb Device ID linked to your developer.tuya.com project.",
                        );
                        ct_set_status(hwnd, "TUYA DEV REQUIRED", false);
                        return 0;
                    }
                    if id == ID_CT_BTN_LOCK_ON {
                        let has_lan = !bulb.ip.trim().is_empty() && bulb.local_key.len() == 16;
                        if !has_lan {
                            let title = to_wide("Cloud-Lock Safety Warning");
                            let msg = to_wide(
                                "This bulb does not have both a LAN IP and 16-char Local Key configured.\n\n\
                                 Locking Cloud without LAN ready will block mobile app / Alexa control until you click [Unlock Cloud].\n\n\
                                 Proceed with Cloud-Lock anyway?",
                            );
                            if MessageBoxW(hwnd, msg.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONWARNING) != IDYES {
                                ct_set_status(hwnd, "LOCK CANCELLED", false);
                                return 0;
                            }
                        }
                    }
                    let reg = cfg.cloud_region.clone();
                    let aid = cfg.cloud_access_id.clone();
                    let asec = cfg.cloud_access_secret.clone();
                    let dev_id = bulb.device_id.clone();
                    let bname = bulb.name.clone();
                    let busy_lbl = match id {
                        ID_CT_BTN_LOCK_ON => "LOCKING CLOUD...",
                        ID_CT_BTN_LOCK_OFF => "UNLOCKING CLOUD...",
                        _ => "CHECKING LOCK...",
                    };
                    ct_spawn_worker(hwnd, busy_lbl, move |gen| match id {
                        ID_CT_BTN_LOCK_STATUS => match tuya_cloud_ext::cloud_query_freeze_state(&reg, &aid, &asec, &dev_id) {
                            Ok(st) => {
                                let ltxt = match st.frozen {
                                    Some(true) => "LOCKED (Cloud frozen — LAN-only privacy active)",
                                    Some(false) => "UNLOCKED (Cloud remote control enabled)",
                                    None => "UNKNOWN",
                                };
                                let otxt = match st.online {
                                    Some(true) => "Online",
                                    Some(false) => "Offline",
                                    None => "Unknown",
                                };
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: match st.frozen {
                                        Some(true) => "CLOUD LOCKED (LAN)".to_string(),
                                        Some(false) => "CLOUD UNLOCKED".to_string(),
                                        None => "LOCK STATUS READ".to_string(),
                                    },
                                    report_text: format!(
                                        "Cloud-Lock status for '{bname}':\r\n  Lock State : {ltxt}\r\n  Cloud Link : {otxt}\r\n  Endpoint   : {}",
                                        st.source_endpoint
                                    ),
                                    main_log_line: format!("Cloud Tools: Cloud-Lock status for '{bname}' -> {ltxt}."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                }
                            }
                            Err(e) => CloudToolsOutcome {
                                gen,
                                status_badge: "LOCK CHECK FAILED".to_string(),
                                report_text: format!("Failed to check Cloud-Lock for '{bname}':\r\n{e}"),
                                main_log_line: format!("Cloud Tools: Cloud-Lock check failed ({e})."),
                                loaded_scenes: None,
                                refreshed_qr: None,
                                renamed_bulb: None,
                            },
                        },
                        ID_CT_BTN_LOCK_ON | ID_CT_BTN_LOCK_OFF => {
                            let lock = id == ID_CT_BTN_LOCK_ON;
                            match tuya_cloud_ext::cloud_set_freeze_state(&reg, &aid, &asec, &dev_id, lock) {
                                Ok(msg) => CloudToolsOutcome {
                                    gen,
                                    status_badge: if lock { "CLOUD LOCKED (LAN)".to_string() } else { "CLOUD UNLOCKED".to_string() },
                                    report_text: format!("{msg}\r\nTarget bulb: '{bname}'."),
                                    main_log_line: format!("Cloud Tools: {msg}"),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                },
                                Err(e) => CloudToolsOutcome {
                                    gen,
                                    status_badge: "CLOUD-LOCK FAILED".to_string(),
                                    report_text: format!("Failed to update Cloud-Lock for '{bname}':\r\n{e}"),
                                    main_log_line: format!("Cloud Tools: Cloud-Lock failed ({e})."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                },
                            }
                        }
                        _ => unreachable!(),
                    });
                }
                ID_CT_BTN_RENAME => {
                    let Some((idx, cfg, bulb, _, _)) = ct_snapshot_target() else {
                        return 0;
                    };
                    let new_name = read_edit_string(G_CT_RENAME.load(Ordering::Acquire) as HWND)
                        .trim()
                        .to_string();
                    if new_name.is_empty() {
                        set_edit_string(G_CT_REPORT.load(Ordering::Acquire), "Enter a non-empty bulb name first.");
                        ct_set_status(hwnd, "NAME REQUIRED", false);
                        return 0;
                    }
                    if !cfg.has_cloud_credentials() || bulb.device_id.trim().is_empty() {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "Cloud Rename requires Tuya Developer BYOK credentials and a Device ID linked to your developer.tuya.com project.",
                        );
                        ct_set_status(hwnd, "TUYA DEV REQUIRED", false);
                        return 0;
                    }
                    let reg = cfg.cloud_region.clone();
                    let aid = cfg.cloud_access_id.clone();
                    let asec = cfg.cloud_access_secret.clone();
                    let dev_id = bulb.device_id.clone();
                    ct_spawn_worker(hwnd, "RENAMING ON CLOUD...", move |gen| {
                        match tuya_cloud_ext::rename_cloud_device(&reg, &aid, &asec, &dev_id, &new_name) {
                            Ok(msg) => CloudToolsOutcome {
                                gen,
                                status_badge: "RENAMED LOCAL + CLOUD".to_string(),
                                report_text: format!("Renamed bulb locally & on Tuya Cloud to '{new_name}'!\r\n{msg}"),
                                main_log_line: format!("Cloud Tools: renamed bulb #{} to '{new_name}' (local + Cloud).", idx + 1),
                                loaded_scenes: None,
                                refreshed_qr: None,
                                renamed_bulb: Some((idx, new_name)),
                            },
                            Err(e) => CloudToolsOutcome {
                                gen,
                                status_badge: "CLOUD RENAME FAILED".to_string(),
                                report_text: format!("Failed to rename bulb on Tuya Cloud:\r\n{e}"),
                                main_log_line: format!("Cloud Tools: Cloud Rename failed ({e})."),
                                loaded_scenes: None,
                                refreshed_qr: None,
                                renamed_bulb: None,
                            },
                        }
                    });
                }
                ID_CT_BTN_DESIRED_SET | ID_CT_BTN_DESIRED_SHOW => {
                    let Some((_, cfg, bulb, bstate, _)) = ct_snapshot_target() else {
                        return 0;
                    };
                    if !cfg.has_cloud_credentials() || bulb.device_id.trim().is_empty() {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "Offline State Queue (Thing Shadow Desired) requires Tuya Developer BYOK credentials and a Device ID linked to your developer.tuya.com project.",
                        );
                        ct_set_status(hwnd, "TUYA DEV REQUIRED", false);
                        return 0;
                    }
                    let reg = cfg.cloud_region.clone();
                    let aid = cfg.cloud_access_id.clone();
                    let asec = cfg.cloud_access_secret.clone();
                    let dev_id = bulb.device_id.clone();
                    let bname = bulb.name.clone();
                    let prof = bulb.profile.clone();

                    if id == ID_CT_BTN_DESIRED_SHOW {
                        ct_spawn_worker(hwnd, "READING QUEUE...", move |gen| {
                            match tuya_cloud_ext::query_cloud_desired_properties(&reg, &aid, &asec, &dev_id) {
                                Ok(props) => {
                                    let now = now_ms_u64();
                                    let report = if props.is_empty() {
                                        format!("No pending offline Desired Shadow properties queued for '{bname}'.")
                                    } else {
                                        let mut lines = vec![format!("Pending Desired Shadow queue for '{bname}':")];
                                        for p in &props {
                                            lines.push(format!(
                                                "  - {} (dp={}): {} (queued {})",
                                                p.code,
                                                p.dp_id.as_deref().unwrap_or("?"),
                                                p.value,
                                                ct_fmt_age(now, p.time_ms)
                                            ));
                                        }
                                        lines.join("\r\n")
                                    };
                                    CloudToolsOutcome {
                                        gen,
                                        status_badge: format!("QUEUE: {} ITEM(S)", props.len()),
                                        report_text: report,
                                        main_log_line: format!("Cloud Tools: read {} pending Desired Shadow item(s) for '{bname}'.", props.len()),
                                        loaded_scenes: None,
                                        refreshed_qr: None,
                                        renamed_bulb: None,
                                    }
                                }
                                Err(e) => CloudToolsOutcome {
                                    gen,
                                    status_badge: "QUEUE READ FAILED".to_string(),
                                    report_text: format!("Failed to read Desired Shadow queue for '{bname}':\r\n{e}"),
                                    main_log_line: format!("Cloud Tools: read Desired Shadow failed ({e})."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                },
                            }
                        });
                    } else {
                        let act_idx = (SendMessageW(G_CT_DESIRED_ACT.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0).max(0)) as usize;
                        let ttl_idx = (SendMessageW(G_CT_DESIRED_TTL.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0).max(0)) as usize;
                        let (ttl_lbl, ttl_secs) = DESIRED_TTLS.get(ttl_idx).copied().unwrap_or(("24 hours", 86_400));
                        let act_lbl = DESIRED_ACTIONS.get(act_idx).copied().unwrap_or("State");
                        let dps = desired_action_dps_for_index(act_idx, &prof, bstate.rgb, bstate.brightness_pct);
                        ct_spawn_worker(hwnd, "QUEUING STATE...", move |gen| {
                            match tuya_cloud_ext::set_cloud_desired_properties(
                                &reg, &aid, &asec, &dev_id, &dps, &prof, ttl_secs,
                            ) {
                                Ok(res) => CloudToolsOutcome {
                                    gen,
                                    status_badge: format!("QUEUED ({ttl_lbl})"),
                                    report_text: format!(
                                        "Queued offline Desired Shadow state for '{bname}':\r\n  Preset     : {act_lbl}\r\n  Properties : {}\r\n  TTL        : {} ({}s)\r\n  Delivery   : Tuya Cloud will push this automatically when the bulb comes back online.",
                                        res.properties_json, ttl_lbl, res.duration_secs
                                    ),
                                    main_log_line: format!("Cloud Tools: queued offline Desired Shadow '{act_lbl}' ({ttl_lbl}) for '{bname}'."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                },
                                Err(e) => CloudToolsOutcome {
                                    gen,
                                    status_badge: "QUEUE FAILED".to_string(),
                                    report_text: format!("Failed to queue Desired Shadow state for '{bname}':\r\n{e}"),
                                    main_log_line: format!("Cloud Tools: queue Desired Shadow failed ({e})."),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                },
                            }
                        });
                    }
                }
                ID_CT_BTN_INSIGHTS => {
                    let Some((_, cfg, bulb, _, _)) = ct_snapshot_target() else {
                        return 0;
                    };
                    if !cfg.has_cloud_credentials() || bulb.device_id.trim().is_empty() {
                        set_edit_string(
                            G_CT_REPORT.load(Ordering::Acquire),
                            "Forensic Cloud Insights require Tuya Developer BYOK credentials and a Device ID linked to your developer.tuya.com project.",
                        );
                        ct_set_status(hwnd, "TUYA DEV REQUIRED", false);
                        return 0;
                    }
                    let h_idx = (SendMessageW(G_CT_HOURS.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0).max(0)) as usize;
                    let (win_lbl, hours) = INSIGHTS_WINDOWS.get(h_idx).copied().unwrap_or(("24 hours", 24));
                    let reg = cfg.cloud_region.clone();
                    let aid = cfg.cloud_access_id.clone();
                    let asec = cfg.cloud_access_secret.clone();
                    let dev_id = bulb.device_id.clone();
                    let bname = bulb.name.clone();
                    let prof = bulb.profile.clone();
                    ct_spawn_worker(hwnd, "RUNNING INSIGHTS...", move |gen| {
                        match tuya_cloud_ext::query_cloud_bulb_insights(&reg, &aid, &asec, &dev_id, &prof, hours) {
                            Ok(rep) => {
                                let txt = format_insights_for_gui(&bname, &rep, now_ms_u64());
                                let badge = format!(
                                    "RSSI: {} | ON {:.0}% | {} HIDDEN",
                                    rep.wifi_health.quality, rep.uptime.on_pct, rep.hidden_dps.len()
                                );
                                CloudToolsOutcome {
                                    gen,
                                    status_badge: badge,
                                    report_text: txt,
                                    main_log_line: format!(
                                        "Cloud Tools: Insights ({win_lbl}) for '{bname}' — Wi-Fi={}, ON={:.1}%, hidden_dps={}.",
                                        rep.wifi_health.quality, rep.uptime.on_pct, rep.hidden_dps.len()
                                    ),
                                    loaded_scenes: None,
                                    refreshed_qr: None,
                                    renamed_bulb: None,
                                }
                            }
                            Err(e) => CloudToolsOutcome {
                                gen,
                                status_badge: "INSIGHTS FAILED".to_string(),
                                report_text: format!("Forensic Insights failed for '{bname}':\r\n{e}"),
                                main_log_line: format!("Cloud Tools: Forensic Insights failed ({e})."),
                                loaded_scenes: None,
                                refreshed_qr: None,
                                renamed_bulb: None,
                            },
                        }
                    });
                }
                ID_CT_BTN_PULSE_PROBE => {
                    let Some((_, cfg, bulb, _, mut qr_opt)) = ct_snapshot_target() else {
                        return 0;
                    };
                    let reg = cfg.cloud_region.clone();
                    let aid = cfg.cloud_access_id.clone();
                    let asec = cfg.cloud_access_secret.clone();
                    let dev_id = bulb.device_id.clone();
                    let prof = bulb.profile.clone();
                    let sse_url = cfg.cloud_sse_url.clone();
                    let live_on = cfg.live_sync;
                    let via = cfg.transport.to_ascii_uppercase();
                    ct_spawn_worker(hwnd, "PROBING OMNIPULSE...", move |gen| {
                        let old_exp = qr_opt.as_ref().map(|q| q.expire_ms).unwrap_or(0);
                        let p = crate::cloud_push::probe_cloud_pulse(
                            &reg,
                            &aid,
                            &asec,
                            &dev_id,
                            &prof,
                            qr_opt.as_mut(),
                        );
                        let refreshed_qr = qr_opt.filter(|q| q.expire_ms != old_exp);
                        let snap = crate::cloud_push::cloud_pulse_snapshot();
                        let cold_s = p
                            .http2_cold_rtt_ms
                            .map(|v| format!("{v} ms"))
                            .unwrap_or_else(|| "-".to_string());
                        let warm_s = p
                            .http2_warm_rtt_ms
                            .map(|v| format!("{v} ms"))
                            .unwrap_or_else(|| "-".to_string());
                        let sse_lbl = if sse_url.trim().is_empty() {
                            "Not configured (optional via CLI --sse)".to_string()
                        } else {
                            sse_url
                        };
                        let report = [
                            "=== OmniPulse v2 / Cloud Pulse Live Probe ===".to_string(),
                            format!(
                                "Live Sync / Via   : {} | Via: {} | Active Mode: {}",
                                if live_on { "ON" } else { "OFF" },
                                via,
                                snap.mode_label
                            ),
                            format!("Cloud QR Push     : {}", p.qr_push_status),
                            format!("Pulsar WSS Probe  : wss://{}:{} -> {}", p.pulsar_host, p.pulsar_port, p.pulsar_ws_status),
                            format!("HTTP Proto & RTT  : {} | cold={} | warm={}", p.negotiated_http_protocol, cold_s, warm_s),
                            format!("Open SSE (:443)   : {sse_lbl}"),
                            format!(
                                "OmniPulse CRDT    : {} tracked bulb(s) | stale echoes blocked={} | push_events={} | bursts={}",
                                snap.merkle_device_count,
                                snap.crdt_stale_echoes_blocked,
                                snap.push_events_received,
                                snap.burst_excitations
                            ),
                            format!("Merkle Root (32B) : {}", snap.merkle_root_hex),
                            format!("Recommended Tier  : {}", p.recommended_active_tier),
                        ]
                        .join("\r\n");
                        let badge = if p.qr_push_available {
                            "QR PUSH LIVE (~150ms)".to_string()
                        } else if p.pulsar_ws_available {
                            format!("WSS LIVE | {} {}", p.negotiated_http_protocol, warm_s)
                        } else {
                            format!("{} {} | BURST READY", p.negotiated_http_protocol, warm_s)
                        };
                        CloudToolsOutcome {
                            gen,
                            status_badge: badge,
                            report_text: report,
                            main_log_line: format!(
                                "Cloud Pulse probe: Cloud QR Push={}, {} (warm RTT={warm_s}), Pulsar WSS={}.",
                                if p.qr_push_available { "CONNECTED (~150ms)" } else { "Fallback" },
                                p.negotiated_http_protocol,
                                if p.pulsar_ws_available { "CONNECTED" } else { "Fallback" }
                            ),
                            loaded_scenes: None,
                            refreshed_qr,
                            renamed_bulb: None,
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_CT_GEN.fetch_add(1, Ordering::AcqRel);
            G_CT_BUSY.store(false, Ordering::Release);
            G_CLOUD_TOOLS_HWND.store(0, Ordering::Release);
            G_CT_BULB.store(0, Ordering::Release);
            G_CT_SCENE.store(0, Ordering::Release);
            G_CT_RENAME.store(0, Ordering::Release);
            G_CT_DESIRED_ACT.store(0, Ordering::Release);
            G_CT_DESIRED_TTL.store(0, Ordering::Release);
            G_CT_HOURS.store(0, Ordering::Release);
            G_CT_REPORT.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_cloud_tools_window(owner: HWND) {
    let existing = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        sync_cloud_tools_bulbs();
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbCloudToolsWinClass");
    if !G_CLOUD_TOOLS_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(cloud_tools_wnd_proc),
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
            G_CLOUD_TOOLS_REG.store(true, Ordering::Release);
        }
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let (x, y, win_w, win_h) = subwindow_centered_rect(real_owner, CT_BASE_W, CT_BASE_H, style);
    let title = to_wide(t(TextKey::CtWinTitle));
    let hw = CreateWindowExW(
        0,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        win_w,
        win_h,
        real_owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}

#[cfg(test)]
mod cloud_tools_tests {
    use super::*;

    #[test]
    fn test_desired_action_presets_and_insights_formatter() {
        let prof = DeviceProfile::default();
        let off_dps = desired_action_dps_for_index(1, &prof, (255, 0, 0), 80);
        assert_eq!(off_dps.get("20"), Some(&Value::Bool(false)));

        let warm_dps = desired_action_dps_for_index(2, &prof, (0, 255, 0), 50);
        assert_eq!(warm_dps.get("20"), Some(&Value::Bool(true)));
        assert_eq!(warm_dps.get("21"), Some(&Value::String("white".to_string())));

        let cur_dps = desired_action_dps_for_index(8, &prof, (10, 200, 255), 65);
        assert_eq!(cur_dps.get("21"), Some(&Value::String("colour".to_string())));

        let rep = tuya_cloud_ext::analyze_bulb_insights(
            "dev1",
            (1_750_000_000_000, 1_750_003_600_000),
            &prof,
            &[],
            &[],
            &[],
            vec!["demo note".to_string()],
        );
        let formatted = format_insights_for_gui("Desk Lamp", &rep, 1_750_003_600_000);
        assert!(formatted.contains("Forensic Cloud Insights: 'Desk Lamp'"));
        assert!(formatted.contains("\r\n"));
        assert!(formatted.contains("demo note"));
    }
}
