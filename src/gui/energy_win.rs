use super::*;
use crate::energy::{self, EnergyPeriod, PowerReading};
use crate::tuya_cloud_ext::{self, DeviceFullInfo};

// =========================================================================
// ENERGY MONITOR (DAILY/WEEKLY/MONTHLY/YEARLY GDI CHART + R$) & BULB INFO
// =========================================================================

const ENG_BASE_W: i32 = 840;
const ENG_BASE_H: i32 = 672;
const ID_TIMER_ENG_TICK: usize = 42;

static G_ENG_TARGET: AtomicUsize = AtomicUsize::new(0);
static G_ENG_CURRENCY: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ENG_TARIFF: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ENG_WATTS: AtomicUsize = AtomicUsize::new(0);
pub(super) static G_ENG_STANDBY: AtomicUsize = AtomicUsize::new(0);
static G_ENG_INFO_EDIT: AtomicUsize = AtomicUsize::new(0);
static G_ENG_PERIOD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0); // 0=Daily, 1=Weekly, 2=Monthly, 3=Yearly
static G_ENG_BUSY: AtomicBool = AtomicBool::new(false);
static G_ENG_GEN: AtomicU32 = AtomicU32::new(0);

static G_ENG_INFO_CACHE: OnceLock<Mutex<HashMap<String, DeviceFullInfo>>> = OnceLock::new();
static G_ENG_OUTCOME: OnceLock<Mutex<Option<EnergyWinOutcome>>> = OnceLock::new();

const ENG_CURRENCY_OPTIONS: [&str; 4] = ["$", "R$", "€", "£"];

fn eng_info_cache() -> &'static Mutex<HashMap<String, DeviceFullInfo>> {
    G_ENG_INFO_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn clear_energy_info_cache() {
    if let Ok(mut m) = eng_info_cache().lock() {
        m.clear();
    }
}

fn eng_bulb_cache_key(b: &BulbEntry, idx: usize) -> String {
    energy::bulb_energy_key(b, idx)
}

fn eng_outcome_slot() -> &'static Mutex<Option<EnergyWinOutcome>> {
    G_ENG_OUTCOME.get_or_init(|| Mutex::new(None))
}

enum EnergyWinOutcome {
    DeviceInfoRefreshed {
        gen: u32,
        cache_key: String,
        device_id: String,
        info: Box<DeviceFullInfo>,
        refreshed_qr: Option<Box<QrSession>>,
    },
    CloudBackfillDone {
        gen: u32,
        log_line: String,
    },
}

pub(super) fn energy_active_period() -> EnergyPeriod {
    match G_ENG_PERIOD.load(Ordering::Acquire) {
        1 => EnergyPeriod::Weekly,
        2 => EnergyPeriod::Monthly,
        3 => EnergyPeriod::Yearly,
        _ => EnergyPeriod::Daily,
    }
}

fn set_energy_period(p: EnergyPeriod) {
    let code = match p {
        EnergyPeriod::Daily => 0,
        EnergyPeriod::Weekly => 1,
        EnergyPeriod::Monthly => 2,
        EnergyPeriod::Yearly => 3,
    };
    G_ENG_PERIOD.store(code, Ordering::Release);
}

fn fmt_cost(val: f64, currency: &str) -> String {
    energy::format_energy_cost(val, currency, false)
}

fn fmt_cost_small(val: f64, currency: &str) -> String {
    energy::format_energy_cost(val, currency, true)
}

fn fmt_on_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    if h > 0 {
        format!("{h}h {m:02}m ON")
    } else if m > 0 {
        format!("{m}m ON")
    } else {
        format!("{total}s ON")
    }
}

fn fmt_wh_axis(wh: f64) -> String {
    if wh >= 1000.0 {
        format!("{:.2} kWh", wh / 1000.0)
    } else if wh >= 10.0 {
        format!("{:.0} Wh", wh)
    } else {
        format!("{:.1} Wh", wh)
    }
}

fn parse_f64_flexible(raw: &str) -> Option<f64> {
    let normalized = raw.trim().replace(',', ".");
    let v = normalized.parse::<f64>().ok()?;
    if v.is_finite() { Some(v) } else { None }
}

fn format_device_info_text(
    info: &DeviceFullInfo,
    live_pwr: Option<&PowerReading>,
    active_dp_keys: &[String],
) -> String {
    let mut lines: Vec<String> = Vec::new();
    let online_lbl = match info.online {
        Some(true) => "Online",
        Some(false) => "Offline",
        None => "Not queried (click [Refresh Info & Signal])",
    };
    let rssi_lbl = match info.rssi_dbm {
        Some(dbm) => format!("{dbm} dBm ({})", info.rssi_quality),
        None => "No RSSI sample (requires Tuya Dev / click [Refresh Info & Signal])".to_string(),
    };
    let pwr_lbl = match live_pwr {
        Some(r) => format!("{:.2} W  [{} | mode={}]", r.watts, r.source_label, r.mode_label),
        None => format!("Waiting for reading (calibrated: {:.1}W / standby {:.1}W)", info.rated_watts, info.standby_watts),
    };
    let has_hw_sensor = info.hardware_power_sensor || live_pwr.is_some_and(|r| r.is_hardware_sensor);
    let sensor_lbl = if has_hw_sensor {
        "Yes (hardware cur_power DP active)"
    } else {
        "No (no hardware wattmeter — calibrated LED model)"
    };
    let dps_lbl = if active_dp_keys.is_empty() {
        "Not read yet".to_string()
    } else {
        active_dp_keys.join(", ")
    };
    let tz_cloud = if info.time_zone.is_empty() {
        "Not fetched from cloud (click [Refresh Info & Signal])".to_string()
    } else {
        info.time_zone.clone()
    };
    let sources = if info.cloud_sources.is_empty() {
        "Local Only / Not synced".to_string()
    } else {
        info.cloud_sources.join(" + ").to_ascii_uppercase()
    };

    lines.push(format!("Name / Model      : {}  |  Model: {}", info.name, if info.model.is_empty() { "-" } else { &info.model }));
    lines.push(format!("Product / Categ.  : {}  |  Key: {}  |  Cat: {}",
        if info.product_name.is_empty() { "-" } else { &info.product_name },
        if info.product_key.is_empty() { "-" } else { &info.product_key },
        if info.category.is_empty() { "-" } else { &info.category },
    ));
    lines.push(format!("Device ID / UUID  : {}  |  UUID: {}",
        if info.device_id.is_empty() { "<empty>" } else { &info.device_id },
        if info.uuid.is_empty() { "-" } else { &info.uuid },
    ));
    lines.push(format!("LAN IP : Port     : {}  |  LAN Protocol: v{}",
        if info.lan_ip_port.is_empty() { "<not discovered>" } else { &info.lan_ip_port },
        info.protocol_version,
    ));
    lines.push(format!("Wi-Fi / BLE MAC   : Wi-Fi: {}  |  BLE: {}",
        if info.wifi_mac.is_empty() { "<not discovered>" } else { &info.wifi_mac },
        if info.ble_mac.is_empty() { "-" } else { &info.ble_mac },
    ));
    lines.push(format!("Public IP (WAN)   : {}  |  Online: {}",
        if info.wan_ip.is_empty() { "-" } else { &info.wan_ip },
        online_lbl,
    ));
    lines.push(format!("Wi-Fi Signal RSSI : {rssi_lbl}"));
    lines.push(format!("Time Zone         : Bulb (Cloud): {tz_cloud}  |  Windows: {} ({})",
        info.local_time_zone, info.local_utc_offset
    ));
    lines.push(format!("Live Power        : {pwr_lbl}"));
    lines.push(format!("Wattmeter Sensor  : {sensor_lbl}"));
    lines.push(format!("Active DPs        : {dps_lbl}"));
    lines.push(format!("Firmware / Key    : Firmware: {}  |  Local Key: {}",
        if info.firmware_version.is_empty() { "-" } else { &info.firmware_version },
        if info.local_key_configured { "Configured (16 chars, DPAPI protected)" } else { "Missing" },
    ));
    lines.push(format!("Cloud / Region    : Sources: {sources}  |  Region: {} ({})", info.cloud_region, info.cloud_endpoint));
    lines.push(format!("DP Profile        : {}", info.dp_profile_summary));
    for n in &info.notes {
        lines.push(format!("Note              : {n}"));
    }
    lines.join("\r\n")
}

struct BulbSampleInput {
    key: String,
    online: Option<bool>,
    power: bool,
    work_mode: String,
    bright_pct: u32,
    rgb: (u8, u8, u8),
    scene_index: Option<usize>,
    rated_watts: f64,
    standby_watts: f64,
    hw_watts: Option<f64>,
}

/// Samples every configured bulb in `GuiState` into the portable energy runtime (called on live
/// state changes, Live Sync ticks, and the 1-second timer inside the Energy Monitor window).
pub(super) fn record_all_gui_bulbs_energy_sample() {
    if !energy::is_energy_monitoring_enabled() {
        return;
    }
    let samples: Vec<BulbSampleInput> = UI.with(|c| {
        let Ok(g) = c.try_borrow() else {
            return Vec::new();
        };
        let Some(st) = g.as_ref() else {
            return Vec::new();
        };
        if !st.cfg.energy_monitoring {
            return Vec::new();
        }
        st.cfg
            .bulbs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let bs = st.bulb_state_at(i);
                let hw_watts = energy::extract_hardware_power_watts(&bs.raw_dps);
                BulbSampleInput {
                    key: energy::bulb_energy_key(b, i),
                    online: bs.online,
                    power: bs.power,
                    work_mode: bs.work_mode,
                    bright_pct: bs.brightness_pct,
                    rgb: bs.rgb,
                    scene_index: bs.scene_index,
                    rated_watts: b.rated_watts,
                    standby_watts: b.standby_watts,
                    hw_watts,
                }
            })
            .collect()
    });
    for s in samples {
        let _ = energy::energy_record_live_sample(
            &s.key,
            s.online,
            s.power,
            &s.work_mode,
            s.bright_pct,
            s.rgb,
            s.scene_index,
            s.rated_watts,
            s.standby_watts,
            s.hw_watts,
        );
    }
}

/// Copies a UTF-16 string to the Windows clipboard cleanly (zero external crates).
pub(super) unsafe fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    const CF_UNICODETEXT: UINT = 13;
    const GMEM_MOVEABLE: UINT = 0x0002;
    #[link(name = "user32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
    extern "system" {
        fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
        fn EmptyClipboard() -> BOOL;
        fn SetClipboardData(uFormat: UINT, hMem: HANDLE) -> HANDLE;
        fn CloseClipboard() -> BOOL;
    }
    #[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
    extern "system" {
        fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> HANDLE;
        fn GlobalLock(hMem: HANDLE) -> *mut c_void;
        fn GlobalUnlock(hMem: HANDLE) -> BOOL;
        fn GlobalFree(hMem: HANDLE) -> HANDLE;
    }
    let wide = to_wide(text);
    let byte_len = wide.len().saturating_mul(2);
    if OpenClipboard(hwnd) == 0 {
        return false;
    }
    let _ = EmptyClipboard();
    let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
    if hmem.is_null() {
        let _ = CloseClipboard();
        return false;
    }
    let dst = GlobalLock(hmem) as *mut u16;
    if dst.is_null() {
        let _ = GlobalFree(hmem);
        let _ = CloseClipboard();
        return false;
    }
    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
    let _ = GlobalUnlock(hmem);
    let ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
    if !ok {
        let _ = GlobalFree(hmem);
    }
    let _ = CloseClipboard();
    ok
}

/// Returns `None` if "All Bulbs (Total)" (combo index 0) is selected, or `Some(bulb_idx)` for an individual bulb.
unsafe fn eng_selected_bulb() -> Option<usize> {
    let ht = G_ENG_TARGET.load(Ordering::Acquire) as HWND;
    if ht.is_null() || IsWindow(ht) == 0 {
        return None;
    }
    let sel = SendMessageW(ht, CB_GETCURSEL, 0, 0);
    if sel <= 0 {
        None
    } else {
        Some((sel - 1) as usize)
    }
}

unsafe fn eng_sync_calibration_and_info(hwnd: HWND) {
    let selected = eng_selected_bulb();
    let snap = UI.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let tariff = st.cfg.energy_tariff_brl;
        let currency = normalize_energy_currency(&st.cfg.energy_currency);
        match selected {
            Some(idx) => {
                let b = st.cfg.bulbs.get(idx)?.clone();
                let bs = st.bulb_state_at(idx);
                let cache_key = eng_bulb_cache_key(&b, idx);
                let cached = eng_info_cache().lock().ok().and_then(|m| m.get(&cache_key).cloned());
                let mut info = cached.unwrap_or_else(|| tuya_cloud_ext::build_local_device_info(&st.cfg, &b));
                if info.online.is_none() {
                    info.online = bs.online;
                }
                let bk = energy::bulb_energy_key(&b, idx);
                let hw_w = energy::extract_hardware_power_watts(&bs.raw_dps);
                let live_r = energy::energy_current_power(&bk).unwrap_or_else(|| {
                    energy::estimate_bulb_power_watts(
                        bs.online,
                        bs.power,
                        &bs.work_mode,
                        bs.brightness_pct,
                        bs.rgb,
                        bs.scene_index,
                        b.rated_watts,
                        b.standby_watts,
                        hw_w,
                    )
                });
                let mut dp_keys: Vec<String> = bs.raw_dps.keys().cloned().collect();
                dp_keys.sort_by(|a, b| {
                    match (a.parse::<u32>(), b.parse::<u32>()) {
                        (Ok(na), Ok(nb)) => na.cmp(&nb),
                        _ => a.cmp(b),
                    }
                });
                Some((
                    tariff,
                    currency,
                    Some((b.rated_watts, b.standby_watts)),
                    format_device_info_text(&info, Some(&live_r), &dp_keys),
                ))
            }
            None => {
                let mut lines = vec![format!(
                    "Home Summary — {} Saved Bulb(s)  |  Rate: {}/kWh  |  Windows TZ: {} ({})",
                    st.cfg.bulbs.len(),
                    fmt_cost(tariff, &currency),
                    crate::util::local_timezone_id(),
                    crate::util::local_utc_offset_label(),
                )];
                lines.push("Select an individual bulb in [Target:] above to inspect all technical fields and calibrate watts.".to_string());
                lines.push(String::new());
                for (i, b) in st.cfg.bulbs.iter().enumerate() {
                    let bs = st.bulb_state_at(i);
                    let bk = energy::bulb_energy_key(b, i);
                    let r = energy::energy_current_power(&bk).unwrap_or_else(|| {
                        energy::estimate_bulb_power_watts(
                            bs.online,
                            bs.power,
                            &bs.work_mode,
                            bs.brightness_pct,
                            bs.rgb,
                            bs.scene_index,
                            b.rated_watts,
                            b.standby_watts,
                            energy::extract_hardware_power_watts(&bs.raw_dps),
                        )
                    });
                    let ip_disp = if b.ip.is_empty() { "<no IP>" } else { b.ip.as_str() };
                    let mac_disp = if b.wifi_mac.is_empty() { "-" } else { b.wifi_mac.as_str() };
                    let rssi_disp = b.last_rssi_dbm.map(|v| format!("{v}dBm")).unwrap_or_else(|| "-".to_string());
                    lines.push(format!(
                        "{}. {} | {:.2}W ({:.0}W rated) | LAN={} | MAC={} | RSSI={} | TZ={}",
                        i + 1,
                        b.name,
                        r.watts,
                        b.rated_watts,
                        ip_disp,
                        mac_disp,
                        rssi_disp,
                        if b.cloud_time_zone.is_empty() { "-" } else { b.cloud_time_zone.as_str() },
                    ));
                }
                Some((tariff, currency, None, lines.join("\r\n")))
            }
        }
    });

    if let Some((tariff, currency, bulb_cal, info_text)) = snap {
        let hc = G_ENG_CURRENCY.load(Ordering::Acquire) as HWND;
        if !hc.is_null() && IsWindow(hc) != 0 {
            let cur_idx = ENG_CURRENCY_OPTIONS
                .iter()
                .position(|&sym| sym == currency.as_str())
                .unwrap_or(0);
            SendMessageW(hc, CB_SETCURSEL, cur_idx, 0);
        }
        set_edit_string(G_ENG_TARIFF.load(Ordering::Acquire), &format!("{tariff:.2}"));
        let hw = G_ENG_WATTS.load(Ordering::Acquire) as HWND;
        let hs = G_ENG_STANDBY.load(Ordering::Acquire) as HWND;
        if let Some((rated, standby)) = bulb_cal {
            set_edit_string(hw as usize, &format!("{rated:.1}"));
            set_edit_string(hs as usize, &format!("{standby:.1}"));
            EnableWindow(hw, 1);
            EnableWindow(hs, 1);
        } else {
            set_edit_string(hw as usize, "auto");
            set_edit_string(hs as usize, "auto");
            EnableWindow(hw, 0);
            EnableWindow(hs, 0);
        }
        set_edit_string(G_ENG_INFO_EDIT.load(Ordering::Acquire), &info_text);
    }
    InvalidateRect(hwnd, ptr::null(), 0);
}

pub(super) unsafe fn sync_energy_window_targets() {
    let hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
    let ht = G_ENG_TARGET.load(Ordering::Acquire) as HWND;
    if hw.is_null() || IsWindow(hw) == 0 || ht.is_null() || IsWindow(ht) == 0 {
        return;
    }
    let prev = SendMessageW(ht, CB_GETCURSEL, 0, 0);
    let (names, active_idx) = UI.with(|c| {
        let g = c.borrow();
        let Some(st) = g.as_ref() else {
            return (Vec::new(), 0usize);
        };
        let list: Vec<String> = st
            .cfg
            .bulbs
            .iter()
            .enumerate()
            .map(|(i, b)| format!("{}. {}", i + 1, truncate_chars(&b.name, 28)))
            .collect();
        (list, st.cfg.active_bulb_index)
    });
    SendMessageW(ht, CB_RESETCONTENT, 0, 0);
    let all_w = to_wide(t(TextKey::EngAllBulbsTotal));
    SendMessageW(ht, CB_ADDSTRING, 0, all_w.as_ptr() as LPARAM);
    for n in &names {
        let w = to_wide(n);
        SendMessageW(ht, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    let total_items = names.len() + 1;
    let sel = if prev >= 0 && (prev as usize) < total_items {
        prev as usize
    } else if !names.is_empty() {
        (active_idx + 1).min(total_items - 1)
    } else {
        0
    };
    SendMessageW(ht, CB_SETCURSEL, sel, 0);
    eng_sync_calibration_and_info(hw);
}

pub(super) unsafe fn eng_sync_monitor_controls(hwnd: HWND) {
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return;
    }
    let mon_on = UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
            .unwrap_or(true)
    });
    let busy = G_ENG_BUSY.load(Ordering::Acquire);
    let h_sync = GetDlgItem(hwnd, ID_ENG_BTN_SYNC_CLOUD as i32);
    if !h_sync.is_null() {
        EnableWindow(h_sync, if mon_on && !busy { 1 } else { 0 });
    }
    if !G_AUDIT_MODE.load(Ordering::Relaxed) {
        if mon_on {
            SetTimer(hwnd, ID_TIMER_ENG_TICK, 1000, ptr::null());
        } else {
            let _ = KillTimer(hwnd, ID_TIMER_ENG_TICK);
        }
    }
    invalidate_with_children(hwnd);
}

unsafe fn eng_set_busy(hwnd: HWND, busy: bool) {
    G_ENG_BUSY.store(busy, Ordering::Release);
    let mon_on = UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
            .unwrap_or(true)
    });
    let h_sync = GetDlgItem(hwnd, ID_ENG_BTN_SYNC_CLOUD as i32);
    if !h_sync.is_null() {
        EnableWindow(h_sync, if mon_on && !busy { 1 } else { 0 });
    }
    let h_ref = GetDlgItem(hwnd, ID_ENG_BTN_REFRESH_INFO as i32);
    if !h_ref.is_null() {
        EnableWindow(h_ref, if busy { 0 } else { 1 });
    }
    invalidate_with_children(hwnd);
}

unsafe fn paint_energy_window(hwnd: HWND) {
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
    let f_kpi = create_font(-s(17), FW_BOLD, "Segoe UI");

    let period = energy_active_period();
    let selected = eng_selected_bulb();
    let (keys, tariff, currency, live_watts, live_sub, has_hw_sensor, mon_enabled) = UI.with(|c| {
        let g = c.borrow();
        let Some(st) = g.as_ref() else {
            return (Vec::new(), 0.85, default_energy_currency(), 0.0, "No data".to_string(), false, true);
        };
        let tariff = st.cfg.energy_tariff_brl;
        let currency = normalize_energy_currency(&st.cfg.energy_currency);
        let mon_on = st.cfg.energy_monitoring;
        match selected {
            Some(idx) => {
                if let Some(b) = st.cfg.bulbs.get(idx) {
                    let bs = st.bulb_state_at(idx);
                    let bk = energy::bulb_energy_key(b, idx);
                    let r = energy::energy_current_power(&bk).unwrap_or_else(|| {
                        energy::estimate_bulb_power_watts(
                            bs.online,
                            bs.power,
                            &bs.work_mode,
                            bs.brightness_pct,
                            bs.rgb,
                            bs.scene_index,
                            b.rated_watts,
                            b.standby_watts,
                            energy::extract_hardware_power_watts(&bs.raw_dps),
                        )
                    });
                    (vec![bk], tariff, currency, r.watts, r.source_label, r.is_hardware_sensor, mon_on)
                } else {
                    (Vec::new(), tariff, currency, 0.0, "No data".to_string(), false, mon_on)
                }
            }
            None => {
                let mut ks = Vec::new();
                let mut sum_w = 0.0;
                let mut on_cnt = 0usize;
                for (i, b) in st.cfg.bulbs.iter().enumerate() {
                    let bs = st.bulb_state_at(i);
                    let bk = energy::bulb_energy_key(b, i);
                    let r = energy::energy_current_power(&bk).unwrap_or_else(|| {
                        energy::estimate_bulb_power_watts(
                            bs.online,
                            bs.power,
                            &bs.work_mode,
                            bs.brightness_pct,
                            bs.rgb,
                            bs.scene_index,
                            b.rated_watts,
                            b.standby_watts,
                            energy::extract_hardware_power_watts(&bs.raw_dps),
                        )
                    });
                    sum_w += r.watts;
                    if bs.power && bs.online != Some(false) {
                        on_cnt += 1;
                    }
                    ks.push(bk);
                }
                (
                    ks,
                    tariff,
                    currency,
                    sum_w,
                    format!("{on_cnt}/{} {}", st.cfg.bulbs.len(), t(TextKey::EngBulbsOnSuffix)),
                    false,
                    mon_on,
                )
            }
        }
    });
    let series = energy::energy_query_series(&keys, period, tariff);

    // Header label
    G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
    draw_text(
        mem_dc,
        t(TextKey::EngTarget),
        RECT { left: s(16), top: s(14), right: s(64), bottom: s(42) },
        col_muted(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );

    // =========================================================================
    // CARD 1: REAL-TIME POWER, COST & CALIBRATION (52..172)
    // =========================================================================
    draw_round_box(mem_dc, RECT { left: s(16), top: s(52), right: cw - s(16), bottom: s(172) }, col_card(), col_border(), rad);

    let kpi_col_bg = col_kpi_bg();
    let cost_per_hour = (live_watts / 1000.0) * tariff;
    let (pwr_big, pwr_sub, pwr_val_col) = if !mon_enabled {
        (t(TextKey::EngPaused).to_string(), t(TextKey::EngMonitoringDisabled).to_string(), col_muted())
    } else {
        let c = if has_hw_sensor || live_watts > 1.0 {
            col_green()
        } else if live_watts > 0.0 {
            col_amber()
        } else {
            col_muted()
        };
        let loc_sub = if i18n::active_lang() == Lang::PtBr {
            live_sub.replace("Calibrated", t(TextKey::EngCalibratedPrefix))
        } else {
            live_sub.clone()
        };
        (format!("{live_watts:.2} W"), truncate_chars(&loc_sub, 24), c)
    };
    let proj_sub = if mon_enabled {
        format!("{} {}/h", t(TextKey::EngNowPrefix), fmt_cost_small(cost_per_hour, &currency))
    } else {
        t(TextKey::EngDiskPaused).to_string()
    };
    let kpis: [(&str, String, String, COLORREF); 4] = [
        (
            t(TextKey::EngKpiLivePower),
            pwr_big,
            pwr_sub,
            pwr_val_col,
        ),
        (
            t(TextKey::EngKpiPeriodUsage),
            if series.total_wh >= 1000.0 {
                format!("{:.3} kWh", series.total_kwh)
            } else {
                format!("{:.1} Wh", series.total_wh)
            },
            fmt_on_duration(series.total_on_secs),
            col_kpi_blue(),
        ),
        (
            t(TextKey::EngKpiPeriodCost),
            fmt_cost(series.total_cost_brl, &currency),
            format!("{} {}/kWh", t(TextKey::EngLblRate), fmt_cost(tariff, &currency)),
            col_green(),
        ),
        (
            t(TextKey::EngKpiMonthlyEst),
            format!("{}{}", fmt_cost(series.projected_monthly_cost_brl, &currency), t(TextKey::EngPerMonthSuffix)),
            proj_sub,
            col_amber(),
        ),
    ];

    for (idx, (title, big, sub, accent)) in kpis.iter().enumerate() {
        let x0 = s(28 + (idx as i32) * 198);
        let x1 = x0 + s(188);
        let kr = RECT { left: x0, top: s(62), right: x1, bottom: s(126) };
        draw_round_box(mem_dc, kr, kpi_col_bg, col_border(), s(8));
        G_AUDIT_DRAW_BG.store(kpi_col_bg, Ordering::Relaxed);
        draw_text(
            mem_dc,
            title,
            RECT { left: x0 + s(10), top: s(63), right: x1 - s(8), bottom: s(82) },
            col_muted(),
            f_bold,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            mem_dc,
            big,
            RECT { left: x0 + s(10), top: s(82), right: x1 - s(8), bottom: s(106) },
            *accent,
            f_kpi,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            mem_dc,
            sub,
            RECT { left: x0 + s(10), top: s(106), right: x1 - s(8), bottom: s(125) },
            col_muted(),
            f_ui,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
    draw_text(mem_dc, t(TextKey::EngLblCurrency), RECT { left: s(26), top: s(136), right: s(88), bottom: s(162) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    draw_text(mem_dc, t(TextKey::EngLblRate), RECT { left: s(146), top: s(136), right: s(214), bottom: s(162) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    draw_text(mem_dc, t(TextKey::EngLblRatedW), RECT { left: s(276), top: s(136), right: s(344), bottom: s(162) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    draw_text(mem_dc, t(TextKey::EngLblStandby), RECT { left: s(404), top: s(136), right: s(466), bottom: s(162) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

    // =========================================================================
    // CARD 2: BAR CHART — DAILY / WEEKLY / MONTHLY / YEARLY (180..414)
    // =========================================================================
    draw_round_box(mem_dc, RECT { left: s(16), top: s(180), right: cw - s(16), bottom: s(414) }, col_card(), col_border(), rad);
    let period_lbl = match period {
        EnergyPeriod::Daily => t(TextKey::EngPeriodDailyTitle),
        EnergyPeriod::Weekly => t(TextKey::EngPeriodWeeklyTitle),
        EnergyPeriod::Monthly => t(TextKey::EngPeriodMonthlyTitle),
        EnergyPeriod::Yearly => t(TextKey::EngPeriodYearlyTitle),
    };
    let chart_title = format!("{} — {period_lbl}", t(TextKey::EngSecChartPrefix));
    draw_text(
        mem_dc,
        &chart_title,
        RECT { left: s(28), top: s(186), right: s(498), bottom: s(206) },
        col_blue(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    let busy_tag = if G_ENG_BUSY.load(Ordering::Acquire) { " [...]" } else { "" };
    let chart_sum = if !mon_enabled {
        format!(
            "{}  |  {} {:.3} kWh",
            t(TextKey::EngPausedChartPrefix),
            t(TextKey::EngHistoryPrefix),
            series.total_kwh
        )
    } else {
        format!(
            "{} {}  |  Total: {:.3} kWh ({}){}",
            t(TextKey::EngPeakPrefix),
            fmt_wh_axis(series.peak_wh),
            series.total_kwh,
            fmt_cost(series.total_cost_brl, &currency),
            busy_tag
        )
    };
    draw_text(
        mem_dc,
        &chart_sum,
        RECT { left: s(506), top: s(186), right: cw - s(28), bottom: s(206) },
        col_muted(),
        f_ui,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    // Plot area background
    let plot_l = s(86);
    let plot_r = cw - s(28);
    let plot_t = s(214);
    let plot_b = s(382);
    let plot_bg = col_plot_bg();
    draw_round_box(mem_dc, RECT { left: plot_l, top: plot_t, right: plot_r, bottom: plot_b }, plot_bg, col_border(), s(6));

    let y_max = if series.peak_wh > 0.01 {
        series.peak_wh * 1.15
    } else {
        10.0
    };

    // 4 Horizontal gridlines + Y-axis labels
    let grid_br = CreateSolidBrush(col_grid_line());
    for step in 0..=3 {
        let frac = (step as f64) / 3.0;
        let gy = plot_b - (((plot_b - plot_t - s(12)) as f64) * frac) as i32 - s(4);
        if step > 0 {
            let line_r = RECT { left: plot_l + s(2), top: gy, right: plot_r - s(2), bottom: gy + 1 };
            FillRect(mem_dc, &line_r, grid_br);
        }
        G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
        let y_lbl = fmt_wh_axis(y_max * frac);
        draw_text(
            mem_dc,
            &y_lbl,
            RECT { left: s(20), top: gy - s(10), right: plot_l - s(6), bottom: gy + s(10) },
            col_muted(),
            f_ui,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
    }
    DeleteObject(grid_br);

    // Bars & X-axis labels
    let n_bars = series.bars.len().max(1);
    let inner_l = plot_l + s(8);
    let inner_w = (plot_r - plot_l - s(16)).max(10);
    let slot_w = (inner_w as f64) / (n_bars as f64);
    let bar_gap = if n_bars >= 24 { s(3) } else { s(8) };
    let usable_h = (plot_b - plot_t - s(16)).max(10) as f64;

    let br_past = CreateSolidBrush(rgb(59, 130, 246));
    let br_cur = CreateSolidBrush(rgb(34, 197, 94));
    let br_zero = CreateSolidBrush(col_bar_zero());

    let x_step = match period {
        EnergyPeriod::Daily => 3usize,
        EnergyPeriod::Weekly => 1usize,
        EnergyPeriod::Monthly => 5usize,
        EnergyPeriod::Yearly => 1usize,
    };

    for (i, bar) in series.bars.iter().enumerate() {
        let bx0 = inner_l + (slot_w * (i as f64)).round() as i32 + bar_gap / 2;
        let bx1 = (inner_l + (slot_w * ((i + 1) as f64)).round() as i32 - bar_gap / 2).max(bx0 + 3);
        let bh = if bar.wh > 0.0001 {
            ((bar.wh / y_max).clamp(0.0, 1.0) * usable_h).round().max(3.0) as i32
        } else {
            2
        };
        let by0 = (plot_b - s(4) - bh).max(plot_t + s(4));
        let by1 = plot_b - s(4);
        let bar_r = RECT { left: bx0, top: by0, right: bx1, bottom: by1 };
        let brush = if bar.wh <= 0.0001 {
            br_zero
        } else if bar.is_current {
            br_cur
        } else {
            br_past
        };
        FillRect(mem_dc, &bar_r, brush);

        if i % x_step == 0 || i + 1 == n_bars {
            let cx = (bx0 + bx1) / 2;
            let half = if n_bars <= 12 { s(32) } else { s(22) };
            let lx0 = (cx - half).max(plot_l - s(4));
            let lx1 = (cx + half).min(plot_r + s(4));
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
            draw_text(
                mem_dc,
                &bar.label,
                RECT { left: lx0, top: plot_b + s(4), right: lx1, bottom: plot_b + s(24) },
                if bar.is_current { col_green() } else { col_muted() },
                if bar.is_current { f_bold } else { f_ui },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    DeleteObject(br_past);
    DeleteObject(br_cur);
    DeleteObject(br_zero);

    if series.total_wh <= 0.001 {
        G_AUDIT_DRAW_BG.store(plot_bg, Ordering::Relaxed);
        let empty_msg = if mon_enabled {
            t(TextKey::EngEmptyRecording)
        } else {
            t(TextKey::EngEmptyPaused)
        };
        draw_text(
            mem_dc,
            empty_msg,
            RECT { left: plot_l + s(16), top: plot_t + s(66), right: plot_r - s(16), bottom: plot_t + s(96) },
            col_muted(),
            f_ui,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    // =========================================================================
    // CARD 3: DEVICE TECHNICAL INFO (422..658)
    // =========================================================================
    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
    draw_round_box(mem_dc, RECT { left: s(16), top: s(422), right: cw - s(16), bottom: ch - s(14) }, col_card(), col_border(), rad);
    draw_text(
        mem_dc,
        t(TextKey::EngSecInfoTitle),
        RECT { left: s(28), top: s(430), right: s(494), bottom: s(454) },
        col_green(),
        f_bold,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    DeleteObject(f_kpi);
    BitBlt(hdc_win, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn energy_wnd_proc(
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

            // Header Target Combo + Monitoring Pause/Resume Toggle + 4 Period Tabs
            let h_tgt = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(68),
                s(16),
                s(186),
                s(200),
                ID_ENG_COMBO_TARGET,
                f_ui,
            );
            G_ENG_TARGET.store(h_tgt as usize, Ordering::Release);

            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(260), s(14), s(112), s(28), ID_ENG_BTN_TOGGLE_MON, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(380), s(14), s(104), s(28), ID_ENG_TAB_DAILY, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(490), s(14), s(108), s(28), ID_ENG_TAB_WEEKLY, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(604), s(14), s(108), s(28), ID_ENG_TAB_MONTHLY, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(718), s(14), s(106), s(28), ID_ENG_TAB_YEARLY, f_bold);

            // Card 1 Calibration Inputs (Currency + Rate + Rated W + Standby W) + Buttons
            let h_cur = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(90),
                s(137),
                s(52),
                s(140),
                ID_ENG_COMBO_CURRENCY,
                f_ui,
            );
            for sym in ENG_CURRENCY_OPTIONS {
                let w = to_wide(sym);
                SendMessageW(h_cur, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            G_ENG_CURRENCY.store(h_cur as usize, Ordering::Release);

            let h_tar = create_child(hwnd, "EDIT", "0.85", WS_BORDER | ES_AUTOHSCROLL | ES_CENTER | WS_TABSTOP, s(218), s(138), s(54), s(22), ID_ENG_EDIT_TARIFF, f_mono);
            let h_wat = create_child(hwnd, "EDIT", "9.0", WS_BORDER | ES_AUTOHSCROLL | ES_CENTER | WS_TABSTOP, s(348), s(138), s(50), s(22), ID_ENG_EDIT_WATTS, f_mono);
            let h_stb = create_child(hwnd, "EDIT", "0.5", WS_BORDER | ES_AUTOHSCROLL | ES_CENTER | WS_TABSTOP, s(470), s(138), s(46), s(22), ID_ENG_EDIT_STANDBY, f_mono);
            G_ENG_TARIFF.store(h_tar as usize, Ordering::Release);
            G_ENG_WATTS.store(h_wat as usize, Ordering::Release);
            G_ENG_STANDBY.store(h_stb as usize, Ordering::Release);

            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(524), s(135), s(140), s(28), ID_ENG_BTN_SAVE_CAL, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(672), s(135), s(140), s(28), ID_ENG_BTN_SYNC_CLOUD, f_bold);

            // Card 3 Device Info Header Buttons + Readonly Report Panel
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(504), s(428), s(178), s(28), ID_ENG_BTN_REFRESH_INFO, f_bold);
            create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(690), s(428), s(122), s(28), ID_ENG_BTN_COPY_INFO, f_bold);

            let h_info = create_child(
                hwnd,
                "EDIT",
                "",
                WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY,
                s(28),
                s(464),
                s(784),
                s(184),
                ID_ENG_EDIT_INFO,
                f_mono,
            );
            G_ENG_INFO_EDIT.store(h_info as usize, Ordering::Release);

            G_ENERGY_HWND.store(hwnd as usize, Ordering::Release);
            record_all_gui_bulbs_energy_sample();
            sync_energy_window_targets();
            eng_sync_monitor_controls(hwnd);
            0
        }
        WM_TIMER => {
            if wparam == ID_TIMER_ENG_TICK && energy::is_energy_monitoring_enabled() {
                record_all_gui_bulbs_energy_sample();
                InvalidateRect(hwnd, ptr::null(), 0);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_energy_window(hwnd);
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
        WM_APP_ENERGY_DONE => {
            let out_opt = eng_outcome_slot().lock().ok().and_then(|mut g| g.take());
            if let Some(out) = out_opt {
                match out {
                    EnergyWinOutcome::DeviceInfoRefreshed {
                        gen,
                        cache_key,
                        device_id,
                        info,
                        refreshed_qr,
                    } if gen == G_ENG_GEN.load(Ordering::Acquire) => {
                        let info = *info;
                        if let Ok(mut m) = eng_info_cache().lock() {
                            m.insert(cache_key, info.clone());
                        }
                        let log_upd = UI.with(|cell| {
                            let mut g = cell.borrow_mut();
                            let st = g.as_mut()?;
                            if let Some(qr) = refreshed_qr {
                                qr.save_into_config(&mut st.cfg);
                            }
                            let target_bulb = if !device_id.trim().is_empty() {
                                st.cfg.bulbs.iter_mut().find(|b| b.device_id.eq_ignore_ascii_case(device_id.trim()))
                            } else {
                                st.cfg.bulbs.get_mut(st.cfg.active_bulb_index)
                            };
                            if let Some(b) = target_bulb {
                                if !info.wifi_mac.is_empty() {
                                    b.wifi_mac = info.wifi_mac.clone();
                                }
                                if info.rssi_dbm.is_some() {
                                    b.last_rssi_dbm = info.rssi_dbm;
                                }
                                if !info.time_zone.is_empty() {
                                    b.cloud_time_zone = info.time_zone.clone();
                                }
                                if !info.wan_ip.is_empty() {
                                    b.cloud_wan_ip = info.wan_ip.clone();
                                }
                                if !info.firmware_version.is_empty() {
                                    b.firmware_version = info.firmware_version.clone();
                                }
                                if (b.rated_watts - default_rated_watts()).abs() < 0.05
                                    && (info.rated_watts - b.rated_watts).abs() >= 0.1
                                {
                                    b.rated_watts = info.rated_watts;
                                }
                            }
                            maybe_save_config(&st.cfg);
                            Some(st.push_log(format!(
                                "Energy & Info: refreshed device info for '{}' (MAC={}, RSSI={}, TZ={}).",
                                info.name,
                                if info.wifi_mac.is_empty() { "-" } else { &info.wifi_mac },
                                info.rssi_dbm.map(|v| format!("{v}dBm")).unwrap_or_else(|| "-".to_string()),
                                if info.time_zone.is_empty() { "-" } else { &info.time_zone },
                            )))
                        });
                        if let Some((hl, txt)) = log_upd {
                            sync_log_control(hl, &txt);
                        }
                        eng_sync_calibration_and_info(hwnd);
                        eng_set_busy(hwnd, false);
                    }
                    EnergyWinOutcome::CloudBackfillDone { gen, log_line }
                        if gen == G_ENG_GEN.load(Ordering::Acquire) =>
                    {
                        let log_upd = UI.with(|cell| cell.borrow_mut().as_mut().map(|st| st.push_log(log_line)));
                        if let Some((hl, txt)) = log_upd {
                            sync_log_control(hl, &txt);
                        }
                        eng_sync_calibration_and_info(hwnd);
                        eng_set_busy(hwnd, false);
                    }
                    _ => {}
                }
            }
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as u16;
            if id == ID_ENG_COMBO_TARGET && code == CBN_SELCHANGE {
                eng_sync_calibration_and_info(hwnd);
                return 0;
            }
            if id == ID_ENG_COMBO_CURRENCY && code == CBN_SELCHANGE {
                let hc = G_ENG_CURRENCY.load(Ordering::Acquire) as HWND;
                let cur_sel = SendMessageW(hc, CB_GETCURSEL, 0, 0).max(0) as usize;
                let sym = ENG_CURRENCY_OPTIONS.get(cur_sel).copied().unwrap_or("$");
                let log_upd = UI.with(|cell| {
                    let mut g = cell.borrow_mut();
                    let st = g.as_mut()?;
                    st.cfg.energy_currency = sym.to_string();
                    maybe_save_config(&st.cfg);
                    Some(st.push_log(format!("Energy & Info: display currency set to '{sym}' (auto-saved).")))
                });
                if let Some((hl, txt)) = log_upd {
                    sync_log_control(hl, &txt);
                }
                eng_sync_calibration_and_info(hwnd);
                return 0;
            }
            if code != BN_CLICKED {
                return 0;
            }
            match id {
                ID_ENG_TAB_DAILY => {
                    set_energy_period(EnergyPeriod::Daily);
                    invalidate_with_children(hwnd);
                }
                ID_ENG_TAB_WEEKLY => {
                    set_energy_period(EnergyPeriod::Weekly);
                    invalidate_with_children(hwnd);
                }
                ID_ENG_TAB_MONTHLY => {
                    set_energy_period(EnergyPeriod::Monthly);
                    invalidate_with_children(hwnd);
                }
                ID_ENG_TAB_YEARLY => {
                    set_energy_period(EnergyPeriod::Yearly);
                    invalidate_with_children(hwnd);
                }
                ID_ENG_BTN_TOGGLE_MON => {
                    let upd = UI.with(|cell| {
                        let mut g = cell.borrow_mut();
                        let st = g.as_mut()?;
                        st.cfg.energy_monitoring = !st.cfg.energy_monitoring;
                        let now_on = st.cfg.energy_monitoring;
                        maybe_save_config(&st.cfg);
                        let msg = if now_on {
                            "Energy monitoring enabled: live wattage & consumption history tracking resumed (auto-saved)."
                                .to_string()
                        } else {
                            "Energy monitoring disabled: live sampling & disk writes paused (history & Device Info preserved)."
                                .to_string()
                        };
                        Some((now_on, st.push_log(msg)))
                    });
                    if let Some((now_on, (hl, txt))) = upd {
                        energy::set_energy_monitoring_enabled(now_on);
                        if now_on {
                            record_all_gui_bulbs_energy_sample();
                        }
                        sync_log_control(hl, &txt);
                        eng_sync_monitor_controls(hwnd);
                        let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                        if !main_hw.is_null() && IsWindow(main_hw) != 0 {
                            InvalidateRect(main_hw, ptr::null(), 0);
                        }
                    }
                }
                ID_ENG_BTN_SAVE_CAL => {
                    let hc = G_ENG_CURRENCY.load(Ordering::Acquire) as HWND;
                    let cur_sel = SendMessageW(hc, CB_GETCURSEL, 0, 0).max(0) as usize;
                    let sym = ENG_CURRENCY_OPTIONS.get(cur_sel).copied().unwrap_or("$");
                    let tar_raw = read_edit_string(G_ENG_TARIFF.load(Ordering::Acquire) as HWND);
                    let wat_raw = read_edit_string(G_ENG_WATTS.load(Ordering::Acquire) as HWND);
                    let stb_raw = read_edit_string(G_ENG_STANDBY.load(Ordering::Acquire) as HWND);
                    let sel = eng_selected_bulb();
                    let log_upd = UI.with(|cell| {
                        let mut g = cell.borrow_mut();
                        let st = g.as_mut()?;
                        st.cfg.energy_currency = sym.to_string();
                        if let Some(t) = parse_f64_flexible(&tar_raw) {
                            st.cfg.energy_tariff_brl = t.clamp(0.0, 50.0);
                        }
                        if let Some(idx) = sel {
                            if let Some(b) = st.cfg.bulbs.get_mut(idx) {
                                if let Some(w) = parse_f64_flexible(&wat_raw) {
                                    b.rated_watts = w.clamp(0.5, 500.0);
                                }
                                if let Some(sb) = parse_f64_flexible(&stb_raw) {
                                    b.standby_watts = sb.clamp(0.0, b.rated_watts.min(10.0));
                                }
                            }
                        }
                        maybe_save_config(&st.cfg);
                        Some(st.push_log(format!(
                            "Energy & Info: saved rate = {}/kWh{}.",
                            fmt_cost(st.cfg.energy_tariff_brl, &st.cfg.energy_currency),
                            sel.and_then(|i| st.cfg.bulbs.get(i))
                                .map(|b| format!(" | '{}' = {:.1}W (standby {:.1}W)", b.name, b.rated_watts, b.standby_watts))
                                .unwrap_or_default()
                        )))
                    });
                    if let Some((hl, txt)) = log_upd {
                        sync_log_control(hl, &txt);
                    }
                    record_all_gui_bulbs_energy_sample();
                    eng_sync_calibration_and_info(hwnd);
                }
                ID_ENG_BTN_COPY_INFO => {
                    let txt = read_edit_string(G_ENG_INFO_EDIT.load(Ordering::Acquire) as HWND);
                    let ok = copy_text_to_clipboard(hwnd, &txt);
                    let log_upd = UI.with(|cell| {
                        cell.borrow_mut().as_mut().map(|st| {
                            st.push_log(if ok {
                                "Energy & Info: copied bulb technical info to clipboard (secrets protected).".to_string()
                            } else {
                                "Energy & Info: failed to open Windows clipboard.".to_string()
                            })
                        })
                    });
                    if let Some((hl, ltxt)) = log_upd {
                        sync_log_control(hl, &ltxt);
                    }
                }
                ID_ENG_BTN_REFRESH_INFO => {
                    if G_ENG_BUSY.load(Ordering::Acquire) {
                        return 0;
                    }
                    let idx = eng_selected_bulb().unwrap_or_else(|| {
                        UI.with(|c| c.borrow().as_ref().map(|s| s.cfg.active_bulb_index).unwrap_or(0))
                    });
                    let snap = UI.with(|c| {
                        let g = c.borrow();
                        let st = g.as_ref()?;
                        let b = st.cfg.bulbs.get(idx)?.clone();
                        let qr = QrSession::from_config(&st.cfg);
                        Some((st.cfg.clone(), b, qr))
                    });
                    let Some((cfg_snap, bulb_snap, mut qr_opt)) = snap else {
                        return 0;
                    };
                    let cache_key = eng_bulb_cache_key(&bulb_snap, idx);
                    let device_id = bulb_snap.device_id.clone();
                    let gen = G_ENG_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                    eng_set_busy(hwnd, true);
                    let hwnd_raw = hwnd as usize;
                    thread::spawn(move || {
                        let old_tokens = qr_opt
                            .as_ref()
                            .map(|q| (q.access_token.clone(), q.refresh_token.clone()));
                        let info = tuya_cloud_ext::refresh_device_full_info(
                            &cfg_snap,
                            &bulb_snap,
                            qr_opt.as_mut(),
                        );
                        let refreshed_qr = match (qr_opt, old_tokens) {
                            (Some(q), Some((oa, or))) if q.access_token != oa || q.refresh_token != or => Some(Box::new(q)),
                            _ => None,
                        };
                        if let Ok(mut slot) = eng_outcome_slot().lock() {
                            *slot = Some(EnergyWinOutcome::DeviceInfoRefreshed {
                                gen,
                                cache_key,
                                device_id,
                                info: Box::new(info),
                                refreshed_qr,
                            });
                        }
                        let target = hwnd_raw as HWND;
                        if !target.is_null() && IsWindow(target) != 0 {
                            let _ = PostMessageW(target, WM_APP_ENERGY_DONE, 0, 0);
                        }
                    });
                }
                ID_ENG_BTN_SYNC_CLOUD => {
                    if G_ENG_BUSY.load(Ordering::Acquire) {
                        return 0;
                    }
                    let sel = eng_selected_bulb();
                    let snap = UI.with(|c| {
                        let g = c.borrow();
                        let st = g.as_ref()?;
                        let targets: Vec<(usize, BulbEntry)> = match sel {
                            Some(i) => st.cfg.bulbs.get(i).cloned().map(|b| vec![(i, b)]).unwrap_or_default(),
                            None => st.cfg.bulbs.iter().cloned().enumerate().collect(),
                        };
                        Some((st.cfg.clone(), targets))
                    });
                    let Some((cfg_snap, targets)) = snap else {
                        return 0;
                    };
                    if !cfg_snap.has_cloud_credentials() {
                        let log_upd = UI.with(|cell| {
                            cell.borrow_mut().as_mut().map(|st| {
                                st.push_log("Energy & Info: [Sync Cloud 7d] requires Tuya Developer keys in [Cloud / QR Setup]. Local Live Sync continues recording automatically.".to_string())
                            })
                        });
                        if let Some((hl, txt)) = log_upd {
                            sync_log_control(hl, &txt);
                        }
                        return 0;
                    }
                    let gen = G_ENG_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
                    eng_set_busy(hwnd, true);
                    let hwnd_raw = hwnd as usize;
                    thread::spawn(move || {
                        let mut total_buckets = 0usize;
                        let mut ok_bulbs = 0usize;
                        let mut last_err = String::new();
                        for (i, b) in &targets {
                            if b.device_id.trim().is_empty() {
                                continue;
                            }
                            match tuya_cloud_ext::query_cloud_power_timeline(
                                &cfg_snap.cloud_region,
                                &cfg_snap.cloud_access_id,
                                &cfg_snap.cloud_access_secret,
                                &b.device_id,
                                &b.profile,
                                168,
                            ) {
                                Ok(tl) => {
                                    let bk = energy::bulb_energy_key(b, *i);
                                    let upd = energy::energy_merge_cloud_power_timeline(
                                        &bk,
                                        tl.window_start_ms,
                                        tl.window_end_ms,
                                        &tl.transitions,
                                        tl.current_power,
                                        b.rated_watts,
                                        b.standby_watts,
                                    );
                                    total_buckets += upd;
                                    ok_bulbs += 1;
                                }
                                Err(e) => {
                                    last_err = e;
                                }
                            }
                        }
                        let log_line = if ok_bulbs > 0 {
                            format!(
                                "Energy & Info: synced 7-day Cloud history for {ok_bulbs} bulb(s) ({total_buckets} hourly bucket(s) enriched)."
                            )
                        } else {
                            format!(
                                "Energy & Info: Cloud 7d sync returned no history ({last_err}). Local Live Sync continues tracking automatically."
                            )
                        };
                        if let Ok(mut slot) = eng_outcome_slot().lock() {
                            *slot = Some(EnergyWinOutcome::CloudBackfillDone { gen, log_line });
                        }
                        let target = hwnd_raw as HWND;
                        if !target.is_null() && IsWindow(target) != 0 {
                            let _ = PostMessageW(target, WM_APP_ENERGY_DONE, 0, 0);
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            energy::energy_flush_to_disk();
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, ID_TIMER_ENG_TICK);
            G_ENG_GEN.fetch_add(1, Ordering::AcqRel);
            G_ENG_BUSY.store(false, Ordering::Release);
            G_ENERGY_HWND.store(0, Ordering::Release);
            G_ENG_TARGET.store(0, Ordering::Release);
            G_ENG_CURRENCY.store(0, Ordering::Release);
            G_ENG_TARIFF.store(0, Ordering::Release);
            G_ENG_WATTS.store(0, Ordering::Release);
            G_ENG_STANDBY.store(0, Ordering::Release);
            G_ENG_INFO_EDIT.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub(super) unsafe fn open_energy_window(owner: HWND) {
    let existing = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        sync_energy_window_targets();
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbEnergyWinClass");
    if !G_ENERGY_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(energy_wnd_proc),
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
            G_ENERGY_REG.store(true, Ordering::Release);
        }
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let (x, y, win_w, win_h) = subwindow_centered_rect(real_owner, ENG_BASE_W, ENG_BASE_H, style);
    let title = to_wide(t(TextKey::EngWinTitle));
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
mod energy_win_tests {
    use super::*;

    #[test]
    fn test_brl_and_device_info_formatting() {
        assert_eq!(fmt_cost(0.85, "R$"), "R$ 0,85");
        assert_eq!(fmt_cost(12.345, "R$"), "R$ 12,35");
        assert_eq!(fmt_cost_small(0.0076, "R$"), "R$ 0,0076");
        assert_eq!(fmt_cost(0.85, "$"), "$0.85");
        assert_eq!(fmt_cost(0.42, "€"), "€0.42");
        assert_eq!(fmt_cost(0.35, "£"), "£0.35");
        assert_eq!(normalize_energy_currency("brl"), "R$");
        assert_eq!(normalize_energy_currency("usd"), "$");
        assert_eq!(normalize_energy_currency("eur"), "€");
        assert_eq!(normalize_energy_currency("gbp"), "£");
        assert_eq!(parse_f64_flexible("0,92"), Some(0.92));
        assert_eq!(parse_f64_flexible("12.5"), Some(12.5));

        let cfg = AppConfig::default();
        let bulb = BulbEntry {
            name: "Bedroom".to_string(),
            ip: "192.168.1.50".to_string(),
            wifi_mac: "AA:BB:CC:DD:EE:FF".to_string(),
            last_rssi_dbm: Some(-54),
            cloud_time_zone: "-03:00".to_string(),
            ..BulbEntry::default()
        };
        let info = tuya_cloud_ext::build_local_device_info(&cfg, &bulb);
        let dp_list = vec!["20".to_string(), "21".to_string(), "22".to_string()];
        let txt = format_device_info_text(&info, None, &dp_list);
        assert!(txt.contains("Bedroom"));
        assert!(txt.contains("192.168.1.50:6668"));
        assert!(txt.contains("AA:BB:CC:DD:EE:FF"));
        assert!(txt.contains("-54 dBm"));
        assert!(txt.contains("-03:00"));
        assert!(txt.contains("20, 21, 22"));
        assert!(txt.contains("no hardware wattmeter"));
    }
}
