//! Energy Consumption Engine, Real-Time Power Estimator & Portable Ledger
//!
//! Tracks real-time wattage and cumulative energy (`Wh` / `kWh` / `R$`) across four time scales:
//! **Daily (24h)**, **Weekly (7d)**, **Monthly (30d)**, and **Yearly (12m)**.
//!
//! Hardware honesty & precision:
//! - If a Tuya device exposes a real hardware wattmeter DP (`cur_power` / `power`), hardware
//!   readings are used automatically (`is_hardware_sensor = true`).
//! - For standard Wi-Fi LED RGBCW bulbs (which have no physical wattmeter chip), a calibrated
//!   LED physics model combines live `power`, `work_mode` (`white`/`colour`/`scene`), `brightness`,
//!   `RGB`, and user-editable `rated_watts` / `standby_watts` (`is_hardware_sensor = false`).
//! - All history is stored locally in `smartbulb_energy.json` alongside `smartbulb_config.json`
//!   (100% portable, atomic writes, zero Registry / `%LOCALAPPDATA%` footprint).

use crate::config::{atomic_write_file, default_rated_watts, default_standby_watts, energy_ledger_path, BulbEntry};
use crate::util::{
    civil_from_days, days_from_civil, local_date_time_now, local_utc_offset_minutes, now_ms_u64,
    unix_ms_to_local_ymdh, LocalDateTime,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const MAX_GAP_SECS: f64 = 300.0; // Cap gap integration to 5 min (never inflate across PC sleep/hibernation)
const FLUSH_INTERVAL_MS: u64 = 30_000; // Throttle disk writes to at most once every 30s
const MAX_HOURLY_DAYS: i64 = 45;
const MAX_DAILY_DAYS: i64 = 400;

static G_ENERGY_AUDIT_NO_DISK: AtomicBool = AtomicBool::new(false);

/// Disables disk persistence during `--ui-audit` so audit runs never touch user files.
pub fn set_energy_audit_mode(enabled: bool) {
    G_ENERGY_AUDIT_NO_DISK.store(enabled, Ordering::Release);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnergyPeriod {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl EnergyPeriod {
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "daily" | "day" | "diario" | "diário" | "24h" | "today" | "hoje" => Some(Self::Daily),
            "weekly" | "week" | "semanal" | "7d" => Some(Self::Weekly),
            "monthly" | "month" | "mensal" | "30d" => Some(Self::Monthly),
            "yearly" | "year" | "anual" | "12m" => Some(Self::Yearly),
            _ => None,
        }
    }

    pub fn title_en(&self) -> &'static str {
        match self {
            Self::Daily => "Daily (24h — Today)",
            Self::Weekly => "Weekly (Last 7 days)",
            Self::Monthly => "Monthly (Last 30 days)",
            Self::Yearly => "Yearly (Last 12 months)",
        }
    }

    pub fn title_pt(&self) -> &'static str {
        match self {
            Self::Daily => "Diário (24h — Hoje)",
            Self::Weekly => "Semanal (Últimos 7 dias)",
            Self::Monthly => "Mensal (Últimos 30 dias)",
            Self::Yearly => "Anual (Últimos 12 meses)",
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Yearly => "yearly",
        }
    }
}

/// Formats a currency cost cleanly using the user's configured currency symbol (`$`, `R$`, `€`, `£`, etc.).
pub fn format_energy_cost(val: f64, currency: &str, small_precision: bool) -> String {
    let safe = if val.is_finite() && val >= 0.0 { val } else { 0.0 };
    let sym = crate::config::normalize_energy_currency(currency);
    let num = if small_precision && safe > 0.0 && safe < 0.01 {
        format!("{safe:.4}")
    } else {
        format!("{safe:.2}")
    };
    if sym == "R$" {
        format!("R$ {}", num.replace('.', ","))
    } else if sym.len() > 1 && sym.chars().all(|c| c.is_ascii_alphabetic()) {
        format!("{sym} {num}")
    } else {
        format!("{sym}{num}")
    }
}

/// Instantaneous power measurement or calibrated physical estimate for a bulb.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PowerReading {
    pub watts: f64,
    pub is_hardware_sensor: bool,
    pub source_label: String,
    pub mode_label: String,
}

/// One bar in a Daily / Weekly / Monthly / Yearly energy chart.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EnergyBar {
    pub key: String,
    pub label: String,
    pub wh: f64,
    pub kwh: f64,
    pub cost_brl: f64,
    pub on_secs: f64,
    pub is_current: bool,
}

/// Complete chart series + summary KPIs for one bulb or all bulbs summed together.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EnergySeries {
    pub period: EnergyPeriod,
    pub period_title: String,
    pub tariff_brl_per_kwh: f64,
    pub bars: Vec<EnergyBar>,
    pub total_wh: f64,
    pub total_kwh: f64,
    pub total_cost_brl: f64,
    pub total_on_secs: f64,
    pub peak_wh: f64,
    pub projected_monthly_kwh: f64,
    pub projected_monthly_cost_brl: f64,
}

/// Stable storage key for a bulb inside `smartbulb_energy.json`.
pub fn bulb_energy_key(entry: &BulbEntry, fallback_idx: usize) -> String {
    let id = entry.device_id.trim();
    if !id.is_empty() {
        format!("id:{}", id.to_ascii_lowercase())
    } else if !entry.ip.trim().is_empty() {
        format!("ip:{}", entry.ip.trim().to_ascii_lowercase())
    } else {
        format!("idx:{fallback_idx}")
    }
}

/// Extracts a real hardware power measurement in Watts if the device reports Tuya energy-meter DPs
/// (`cur_power` / `power`, or numeric DP `"19"` when accompanied by `cur_voltage`/`cur_current`).
pub fn extract_hardware_power_watts(dps: &Map<String, Value>) -> Option<f64> {
    for key in ["cur_power", "power", "active_power"] {
        if let Some(v) = dps.get(key) {
            if let Some(w) = parse_tuya_power_value(v) {
                return Some(w);
            }
        }
    }
    // Only treat numeric DP "19" as Tuya `cur_power` if voltage ("20" > 500 or "cur_voltage") or
    // current ("18" / "cur_current") energy-meter DPs are also present (avoids misreading bulb DPs!).
    let has_meter_companion = dps.contains_key("cur_voltage")
        || dps.contains_key("cur_current")
        || dps.contains_key("add_ele")
        || (dps.contains_key("18") && dps.get("20").and_then(Value::as_u64).is_some_and(|v| v > 500));
    if has_meter_companion {
        if let Some(v) = dps.get("19") {
            if let Some(w) = parse_tuya_power_value(v) {
                return Some(w);
            }
        }
    }
    None
}

fn parse_tuya_power_value(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_u64() {
        // Standard Tuya `cur_power` is reported in tenths of a Watt (scale = 1, e.g. 92 => 9.2 W).
        return Some((n as f64) / 10.0);
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f >= 0.0 {
            return Some(f);
        }
    }
    if let Some(s) = v.as_str() {
        if let Ok(f) = s.trim().parse::<f64>() {
            if f.is_finite() && f >= 0.0 {
                return Some(f);
            }
        }
    }
    None
}

/// Attempts to extract a bulb's rated wattage (e.g. `"10W"`, `"12 W"`, `"4.5W"`) from its model
/// or product name while strictly rejecting false positives like `"RGBCW"`, `"WW"`, `"Wi-Fi"`, or
/// incandescent equivalents (`"60W eq"`). Returns `Some(watts)` in `2.0..=60.0` if unambiguous.
pub fn infer_rated_watts_from_text(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i].is_ascii_digit() {
            // Ensure the number isn't embedded in an identifier like "A60W" or "E27W"
            if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b',') {
                    i += 1;
                }
                continue;
            }
            let start = i;
            let mut has_sep = false;
            while i < len {
                let b = bytes[i];
                if b.is_ascii_digit() {
                    i += 1;
                } else if (b == b'.' || b == b',') && !has_sep && i + 1 < len && bytes[i + 1].is_ascii_digit() {
                    has_sep = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let num_end = i;
            // Allow at most one optional space between number and 'W'
            let mut j = num_end;
            if j < len && bytes[j] == b' ' {
                j += 1;
            }
            if j < len && (bytes[j] == b'W' || bytes[j] == b'w') {
                let after = j + 1;
                // Reject "Wi-Fi", "WW", "W-eq", or digits directly following 'W'
                let boundary_ok = after >= len || !bytes[after].is_ascii_alphanumeric();
                let tail_low = text[after..].trim_start().to_ascii_lowercase();
                let is_equiv = tail_low.starts_with("eq") || tail_low.starts_with("-eq");
                if boundary_ok && !is_equiv {
                    let num_s = text[start..num_end].replace(',', ".");
                    if let Ok(w) = num_s.parse::<f64>() {
                        if (2.0..=60.0).contains(&w) {
                            return Some((w * 10.0).round() / 10.0);
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Estimates instantaneous bulb power in Watts using either a real hardware wattmeter reading
/// (`hw_watts`) or a calibrated RGBCW LED physics model (differentiating white LEDs, per-channel
/// RGB forward voltages, and white vs. RGB scene presets).
#[allow(clippy::too_many_arguments)]
pub fn estimate_bulb_power_watts(
    online: Option<bool>,
    power: bool,
    work_mode: &str,
    bright_pct: u32,
    rgb: (u8, u8, u8),
    scene_index: Option<usize>,
    rated_watts: f64,
    standby_watts: f64,
    hw_watts: Option<f64>,
) -> PowerReading {
    let rated = if rated_watts.is_finite() && rated_watts > 0.1 {
        rated_watts.clamp(0.5, 500.0)
    } else {
        default_rated_watts()
    };
    let standby = if standby_watts.is_finite() && standby_watts >= 0.0 {
        standby_watts.clamp(0.0, rated.min(10.0))
    } else {
        default_standby_watts()
    };

    if let Some(hw) = hw_watts.filter(|w| w.is_finite() && *w >= 0.0) {
        return PowerReading {
            watts: (hw * 100.0).round() / 100.0,
            is_hardware_sensor: true,
            source_label: "Hardware Sensor (DP)".to_string(),
            mode_label: if power { work_mode.to_string() } else { "standby".to_string() },
        };
    }

    if online == Some(false) {
        return PowerReading {
            watts: 0.0,
            is_hardware_sensor: false,
            source_label: format!("Offline / No Power ({rated:.1}W)"),
            mode_label: "offline".to_string(),
        };
    }

    if !power {
        return PowerReading {
            watts: (standby * 100.0).round() / 100.0,
            is_hardware_sensor: false,
            source_label: format!("Wi-Fi Standby ({rated:.1}W)"),
            mode_label: "standby".to_string(),
        };
    }

    let br = (bright_pct.clamp(1, 100) as f64) / 100.0;
    let active_headroom = (rated - standby).max(0.0);
    let mode_low = work_mode.trim().to_ascii_lowercase();
    let raw_w = match mode_low.as_str() {
        "colour" | "color" => {
            // SMD 5050 RGB LEDs in RGBCW bulbs typically peak around ~42% of full-white wattage.
            // Weight channels by physical LED forward voltage (Red ~2.0V < Green ~3.1V <= Blue ~3.2V).
            let weighted_rgb = (0.27 * (rgb.0 as f64) + 0.36 * (rgb.1 as f64) + 0.37 * (rgb.2 as f64)) / 255.0;
            let rgb_factor = 0.25 + 0.75 * weighted_rgb.clamp(0.0, 1.0);
            let rgb_max_w = active_headroom * 0.42;
            standby + rgb_max_w * (0.12 + 0.88 * br) * rgb_factor
        }
        "scene" => {
            // Differentiate white-LED scenes (0..3) from RGB cycle scenes (4..7) per SCENE_PRESETS:
            //  0: Night (white), 1: Read (white), 2: Work (white), 3: Leisure (white),
            //  4: Soft (G/B fade), 5: Colorful (R->G->B 1-ch jump), 6: Dazzling (1-2ch party), 7: Gorgeous (rainbow fade).
            let scene_scale = match scene_index {
                Some(0) => 0.85, // Night uses white LEDs (brightness_pct already reflects low ~20% level)
                Some(1..=3) => 0.96, // Read / Work / Leisure use full white LED channels
                Some(4) => 0.30, // Soft Green/Blue breathe (~1.3ch RGB)
                Some(5) => 0.24, // Colorful RGB jump (1 primary RGB channel at a time)
                Some(6) => 0.34, // Dazzling party (R + Yellow + Cyan + Magenta ~1.75ch RGB)
                Some(7) => 0.31, // Gorgeous rainbow fade (~1.5ch RGB average)
                _ => 0.40,       // Unknown custom scene fallback
            };
            standby + active_headroom * scene_scale * (0.10 + 0.90 * br)
        }
        _ => {
            // Full-white SMD 2835 curve: ~8% driver floor + 92% linear with brightness.
            standby + active_headroom * (0.08 + 0.92 * br)
        }
    };
    let clamped = raw_w.clamp(standby, rated);
    PowerReading {
        watts: (clamped * 100.0).round() / 100.0,
        is_hardware_sensor: false,
        source_label: format!("Calibrated ({rated:.1}W)"),
        mode_label: if mode_low.is_empty() { "white".to_string() } else { mode_low },
    }
}

/// Per-bulb energy history buckets persisted inside `smartbulb_energy.json`.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BulbEnergyHistory {
    /// Hourly watt-hours keyed by `"YYYY-MM-DDTHH"` (local time).
    pub hourly_wh: BTreeMap<String, f64>,
    /// Hourly seconds spent powered ON keyed by `"YYYY-MM-DDTHH"`.
    pub hourly_on_secs: BTreeMap<String, f64>,
    /// Daily watt-hours keyed by `"YYYY-MM-DD"` (local time).
    pub daily_wh: BTreeMap<String, f64>,
    /// Daily seconds spent powered ON keyed by `"YYYY-MM-DD"`.
    pub daily_on_secs: BTreeMap<String, f64>,
}

/// Top-level portable JSON energy ledger (`smartbulb_energy.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EnergyLedger {
    pub schema_version: u32,
    pub bulbs: BTreeMap<String, BulbEnergyHistory>,
}

impl Default for EnergyLedger {
    fn default() -> Self {
        Self {
            schema_version: 1,
            bulbs: BTreeMap::new(),
        }
    }
}

impl EnergyLedger {
    pub fn load_from_path(p: &Path) -> Self {
        let Ok(txt) = std::fs::read_to_string(p) else {
            return Self::default();
        };
        let clean = txt.trim_start_matches('\u{FEFF}');
        serde_json::from_str(clean).unwrap_or_default()
    }

    pub fn save_to_path(&self, p: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        atomic_write_file(p, json.as_bytes())
    }

    /// Integrates energy `[start_ms, end_ms]` at constant `watts`, accurately splitting across
    /// local hour and midnight boundaries.
    pub fn add_interval(
        &mut self,
        bulb_key: &str,
        start_ms: u64,
        end_ms: u64,
        watts: f64,
        is_on: bool,
        offset_min: i32,
    ) {
        if end_ms <= start_ms || !watts.is_finite() || watts < 0.0 || bulb_key.trim().is_empty() {
            return;
        }
        let hist = self.bulbs.entry(bulb_key.to_string()).or_default();
        let mut cursor = start_ms;
        let off_ms = (offset_min as i64) * 60_000;
        while cursor < end_ms {
            let local_ms = (cursor as i64) + off_ms;
            let rem_in_hour_ms = 3_600_000 - local_ms.rem_euclid(3_600_000);
            let next_boundary = cursor.saturating_add(rem_in_hour_ms as u64).min(end_ms);
            let dt_secs = (next_boundary.saturating_sub(cursor) as f64) / 1000.0;
            if dt_secs > 0.0 {
                let wh = watts * (dt_secs / 3600.0);
                let (y, m, d, h) = unix_ms_to_local_ymdh(cursor, offset_min);
                let hkey = format!("{y:04}-{m:02}-{d:02}T{h:02}");
                let dkey = format!("{y:04}-{m:02}-{d:02}");
                *hist.hourly_wh.entry(hkey.clone()).or_insert(0.0) += wh;
                *hist.daily_wh.entry(dkey.clone()).or_insert(0.0) += wh;
                if is_on {
                    *hist.hourly_on_secs.entry(hkey).or_insert(0.0) += dt_secs;
                    *hist.daily_on_secs.entry(dkey).or_insert(0.0) += dt_secs;
                }
            }
            if next_boundary <= cursor {
                break;
            }
            cursor = next_boundary;
        }
    }

    /// Merges cloud-estimated buckets into this ledger using `max(local, cloud)` per bucket
    /// so previously logged local intervals are never double-counted, and recomputes touched
    /// daily totals from merged hourly buckets so disjoint local + cloud hours combine accurately.
    pub fn merge_cloud_history_max(&mut self, bulb_key: &str, cloud_hist: &BulbEnergyHistory) -> usize {
        if bulb_key.trim().is_empty() {
            return 0;
        }
        let hist = self.bulbs.entry(bulb_key.to_string()).or_default();
        let mut updated = 0usize;
        let mut touched_days = std::collections::BTreeSet::<String>::new();
        for (k, &v) in &cloud_hist.hourly_wh {
            let entry = hist.hourly_wh.entry(k.clone()).or_insert(0.0);
            if v > *entry + 0.0001 {
                *entry = v;
                updated += 1;
                if let Some((dkey, _)) = k.split_once('T') {
                    touched_days.insert(dkey.to_string());
                }
            }
        }
        for (k, &v) in &cloud_hist.hourly_on_secs {
            let entry = hist.hourly_on_secs.entry(k.clone()).or_insert(0.0);
            if v > *entry + 0.1 {
                *entry = v;
                if let Some((dkey, _)) = k.split_once('T') {
                    touched_days.insert(dkey.to_string());
                }
            }
        }
        for (k, &v) in &cloud_hist.daily_wh {
            let entry = hist.daily_wh.entry(k.clone()).or_insert(0.0);
            if v > *entry + 0.0001 {
                *entry = v;
            }
        }
        for (k, &v) in &cloud_hist.daily_on_secs {
            let entry = hist.daily_on_secs.entry(k.clone()).or_insert(0.0);
            if v > *entry + 0.1 {
                *entry = v;
            }
        }
        // Recompute daily totals cleanly from merged hourly buckets on every day enriched by cloud data
        for dkey in touched_days {
            let prefix = format!("{dkey}T");
            let sum_wh: f64 = hist
                .hourly_wh
                .iter()
                .filter(|(hk, _)| hk.starts_with(&prefix))
                .map(|(_, &w)| w)
                .sum();
            let e_wh = hist.daily_wh.entry(dkey.clone()).or_insert(0.0);
            if sum_wh > *e_wh + 0.0001 {
                *e_wh = sum_wh;
            }
            let sum_secs: f64 = hist
                .hourly_on_secs
                .iter()
                .filter(|(hk, _)| hk.starts_with(&prefix))
                .map(|(_, &s)| s)
                .sum();
            let e_secs = hist.daily_on_secs.entry(dkey).or_insert(0.0);
            if sum_secs > *e_secs + 0.1 {
                *e_secs = sum_secs;
            }
        }
        updated
    }

    /// Prunes old hourly (> 45 days) and daily (> 400 days) buckets to keep the file compact forever.
    pub(crate) fn prune_old(&mut self, now_local: LocalDateTime) {
        let today_days = days_from_civil(now_local.year, now_local.month, now_local.day);
        let (hy, hm, hd, _) = civil_from_days(today_days - MAX_HOURLY_DAYS);
        let min_hkey = format!("{hy:04}-{hm:02}-{hd:02}T00");
        let (dy, dm, dd, _) = civil_from_days(today_days - MAX_DAILY_DAYS);
        let min_dkey = format!("{dy:04}-{dm:02}-{dd:02}");
        for hist in self.bulbs.values_mut() {
            hist.hourly_wh.retain(|k, _| k.as_str() >= min_hkey.as_str());
            hist.hourly_on_secs.retain(|k, _| k.as_str() >= min_hkey.as_str());
            hist.daily_wh.retain(|k, _| k.as_str() >= min_dkey.as_str());
            hist.daily_on_secs.retain(|k, _| k.as_str() >= min_dkey.as_str());
        }
    }

    /// Builds a complete chart series (`Daily`, `Weekly`, `Monthly`, or `Yearly`) summing across
    /// `bulb_keys` (pass 1 key for an individual bulb, or all keys for Total Home view).
    pub(crate) fn build_chart_series(
        &self,
        bulb_keys: &[String],
        period: EnergyPeriod,
        tariff_brl: f64,
        now_local: LocalDateTime,
    ) -> EnergySeries {
        let tariff = if tariff_brl.is_finite() && tariff_brl >= 0.0 {
            tariff_brl
        } else {
            0.85
        };
        let today_days = days_from_civil(now_local.year, now_local.month, now_local.day);
        let mut bars: Vec<EnergyBar> = Vec::new();

        match period {
            EnergyPeriod::Daily => {
                let date_prefix = format!("{:04}-{:02}-{:02}", now_local.year, now_local.month, now_local.day);
                for hr in 0..24u8 {
                    let key = format!("{date_prefix}T{hr:02}");
                    let (wh, on_s) = self.sum_hourly(bulb_keys, &key);
                    let kwh = wh / 1000.0;
                    bars.push(EnergyBar {
                        key,
                        label: format!("{hr:02}h"),
                        wh,
                        kwh,
                        cost_brl: kwh * tariff,
                        on_secs: on_s,
                        is_current: hr == now_local.hour,
                    });
                }
            }
            EnergyPeriod::Weekly => {
                const WD_EN: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                for offset in (0..7i64).rev() {
                    let (y, m, d, wd) = civil_from_days(today_days - offset);
                    let key = format!("{y:04}-{m:02}-{d:02}");
                    let (wh, on_s) = self.sum_daily(bulb_keys, &key);
                    let kwh = wh / 1000.0;
                    bars.push(EnergyBar {
                        key,
                        label: format!("{} {m:02}/{d:02}", WD_EN[(wd % 7) as usize]),
                        wh,
                        kwh,
                        cost_brl: kwh * tariff,
                        on_secs: on_s,
                        is_current: offset == 0,
                    });
                }
            }
            EnergyPeriod::Monthly => {
                for offset in (0..30i64).rev() {
                    let (y, m, d, _) = civil_from_days(today_days - offset);
                    let key = format!("{y:04}-{m:02}-{d:02}");
                    let (wh, on_s) = self.sum_daily(bulb_keys, &key);
                    let kwh = wh / 1000.0;
                    bars.push(EnergyBar {
                        key,
                        label: format!("{m:02}/{d:02}"),
                        wh,
                        kwh,
                        cost_brl: kwh * tariff,
                        on_secs: on_s,
                        is_current: offset == 0,
                    });
                }
            }
            EnergyPeriod::Yearly => {
                const MON_EN: [&str; 12] = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
                ];
                let total_months = now_local.year * 12 + (now_local.month as i32 - 1);
                for back in (0..12i32).rev() {
                    let ym = total_months - back;
                    let y = ym.div_euclid(12);
                    let m0 = ym.rem_euclid(12); // 0..11
                    let m = (m0 + 1) as u8;
                    let prefix = format!("{y:04}-{m:02}-");
                    let (wh, on_s) = self.sum_daily_prefix(bulb_keys, &prefix);
                    let kwh = wh / 1000.0;
                    bars.push(EnergyBar {
                        key: format!("{y:04}-{m:02}"),
                        label: format!("{}/{:02}", MON_EN[m0 as usize], y.rem_euclid(100)),
                        wh,
                        kwh,
                        cost_brl: kwh * tariff,
                        on_secs: on_s,
                        is_current: back == 0,
                    });
                }
            }
        }

        let total_wh: f64 = bars.iter().map(|b| b.wh).sum();
        let total_kwh = total_wh / 1000.0;
        let total_cost_brl = total_kwh * tariff;
        let total_on_secs: f64 = bars.iter().map(|b| b.on_secs).sum();
        let peak_wh = bars.iter().map(|b| b.wh).fold(0.0f64, f64::max);

        // Compute monthly projection normalized by actual elapsed active days in the active window
        // (prevents Yearly 12m from treating a partial month like 5 recorded days as 30 full days).
        let today_key = format!("{:04}-{:02}-{:02}", now_local.year, now_local.month, now_local.day);
        let today_frac = (((now_local.hour as f64) + (now_local.minute as f64) / 60.0) / 24.0)
            .clamp(1.0 / 24.0, 1.0);
        let elapsed_days = match period {
            EnergyPeriod::Daily => today_frac,
            EnergyPeriod::Weekly => {
                let d: f64 = bars
                    .iter()
                    .filter(|b| b.wh > 0.001)
                    .map(|b| if b.key == today_key { today_frac } else { 1.0 })
                    .sum();
                d.clamp(today_frac, 7.0)
            }
            EnergyPeriod::Monthly => {
                let d: f64 = bars
                    .iter()
                    .filter(|b| b.wh > 0.001)
                    .map(|b| if b.key == today_key { today_frac } else { 1.0 })
                    .sum();
                d.clamp(today_frac, 30.0)
            }
            EnergyPeriod::Yearly => {
                let prefixes: Vec<String> = bars.iter().map(|b| format!("{}-", b.key)).collect();
                let d = self.effective_active_days_in_months(bulb_keys, &prefixes, &today_key, today_frac);
                d.clamp(today_frac, 365.0)
            }
        };
        let projected_monthly_kwh = if total_kwh > 0.0 {
            (total_kwh / elapsed_days) * 30.0
        } else {
            0.0
        };
        let projected_monthly_cost_brl = projected_monthly_kwh * tariff;

        EnergySeries {
            period,
            period_title: period.title_en().to_string(),
            tariff_brl_per_kwh: tariff,
            bars,
            total_wh,
            total_kwh,
            total_cost_brl,
            total_on_secs,
            peak_wh,
            projected_monthly_kwh,
            projected_monthly_cost_brl,
        }
    }

    fn sum_hourly(&self, bulb_keys: &[String], hkey: &str) -> (f64, f64) {
        let mut wh = 0.0;
        let mut on_s = 0.0;
        for bk in bulb_keys {
            if let Some(h) = self.bulbs.get(bk) {
                wh += h.hourly_wh.get(hkey).copied().unwrap_or(0.0);
                on_s += h.hourly_on_secs.get(hkey).copied().unwrap_or(0.0);
            }
        }
        (wh, on_s)
    }

    fn sum_daily(&self, bulb_keys: &[String], dkey: &str) -> (f64, f64) {
        let mut wh = 0.0;
        let mut on_s = 0.0;
        for bk in bulb_keys {
            if let Some(h) = self.bulbs.get(bk) {
                wh += h.daily_wh.get(dkey).copied().unwrap_or(0.0);
                on_s += h.daily_on_secs.get(dkey).copied().unwrap_or(0.0);
            }
        }
        (wh, on_s)
    }

    fn sum_daily_prefix(&self, bulb_keys: &[String], prefix: &str) -> (f64, f64) {
        let mut wh = 0.0;
        let mut on_s = 0.0;
        for bk in bulb_keys {
            if let Some(h) = self.bulbs.get(bk) {
                for (k, &v) in &h.daily_wh {
                    if k.starts_with(prefix) {
                        wh += v;
                    }
                }
                for (k, &v) in &h.daily_on_secs {
                    if k.starts_with(prefix) {
                        on_s += v;
                    }
                }
            }
        }
        (wh, on_s)
    }

    fn effective_active_days_in_months(
        &self,
        bulb_keys: &[String],
        month_prefixes: &[String],
        today_key: &str,
        today_frac: f64,
    ) -> f64 {
        let mut day_totals: HashMap<&str, f64> = HashMap::new();
        for bk in bulb_keys {
            if let Some(h) = self.bulbs.get(bk) {
                for (dkey, &wh) in &h.daily_wh {
                    if wh > 0.0 && month_prefixes.iter().any(|p| dkey.starts_with(p.as_str())) {
                        *day_totals.entry(dkey.as_str()).or_insert(0.0) += wh;
                    }
                }
            }
        }
        let mut total_days = 0.0f64;
        for (dkey, wh) in day_totals {
            if wh > 0.001 {
                total_days += if dkey == today_key { today_frac } else { 1.0 };
            }
        }
        total_days
    }
}

// =========================================================================
// GLOBAL LIVE ENERGY RUNTIME (USED BY GUI LIVE SYNC, OUTCOMES & ENERGY WIN)
// =========================================================================

struct LiveSampleCursor {
    last_ts_ms: u64,
    last_reading: PowerReading,
    last_is_on: bool,
}

struct LiveEnergyRuntime {
    ledger: EnergyLedger,
    cursors: HashMap<String, LiveSampleCursor>,
    dirty: bool,
    last_flush_ms: u64,
}

static ENERGY_RUNTIME: OnceLock<Mutex<LiveEnergyRuntime>> = OnceLock::new();
static G_ENERGY_MONITORING_ENABLED: AtomicBool = AtomicBool::new(true);

/// Returns whether live consumption tracking & ledger disk recording is currently enabled.
pub fn is_energy_monitoring_enabled() -> bool {
    G_ENERGY_MONITORING_ENABLED.load(Ordering::Acquire)
}

/// Enables or disables live consumption tracking & disk persistence (`smartbulb_energy.json`).
/// When disabling, flushes any pending intervals collected prior to pausing and clears active
/// integration cursors so re-enabling later never falsely bridges the paused interval.
pub fn set_energy_monitoring_enabled(enabled: bool) {
    if !enabled {
        let was_enabled = G_ENERGY_MONITORING_ENABLED.swap(false, Ordering::AcqRel);
        if was_enabled {
            if let Some(rt_mtx) = ENERGY_RUNTIME.get() {
                if let Ok(mut rt) = rt_mtx.lock() {
                    if rt.dirty && !G_ENERGY_AUDIT_NO_DISK.load(Ordering::Acquire) {
                        rt.ledger.prune_old(local_date_time_now());
                        if rt.ledger.save_to_path(&energy_ledger_path()).is_ok() {
                            rt.dirty = false;
                            rt.last_flush_ms = now_ms_u64();
                        }
                    }
                    rt.cursors.clear();
                }
            }
        }
    } else {
        G_ENERGY_MONITORING_ENABLED.store(true, Ordering::Release);
    }
}

fn energy_runtime() -> &'static Mutex<LiveEnergyRuntime> {
    ENERGY_RUNTIME.get_or_init(|| {
        let ledger = if G_ENERGY_AUDIT_NO_DISK.load(Ordering::Acquire) {
            EnergyLedger::default()
        } else {
            EnergyLedger::load_from_path(&energy_ledger_path())
        };
        Mutex::new(LiveEnergyRuntime {
            ledger,
            cursors: HashMap::new(),
            dirty: false,
            last_flush_ms: now_ms_u64(),
        })
    })
}

/// Records a live bulb state sample, integrates elapsed energy since the previous sample (capped at
/// 5 min per gap), updates the real-time wattage reading, and periodically persists to disk.
#[allow(clippy::too_many_arguments)]
pub fn energy_record_live_sample(
    bulb_key: &str,
    online: Option<bool>,
    power: bool,
    work_mode: &str,
    bright_pct: u32,
    rgb: (u8, u8, u8),
    scene_index: Option<usize>,
    rated_watts: f64,
    standby_watts: f64,
    hw_watts: Option<f64>,
) -> PowerReading {
    let reading = estimate_bulb_power_watts(
        online,
        power,
        work_mode,
        bright_pct,
        rgb,
        scene_index,
        rated_watts,
        standby_watts,
        hw_watts,
    );
    if !G_ENERGY_MONITORING_ENABLED.load(Ordering::Acquire) {
        return reading;
    }
    let now_ms = now_ms_u64();
    let offset_min = local_utc_offset_minutes();
    let is_on = online != Some(false) && power;

    if let Ok(mut rt) = energy_runtime().lock() {
        if let Some(prev) = rt.cursors.get(bulb_key) {
            let dt_ms = now_ms.saturating_sub(prev.last_ts_ms);
            let max_gap_ms = (MAX_GAP_SECS * 1000.0) as u64;
            if dt_ms > 0 && dt_ms <= max_gap_ms {
                let prev_ts = prev.last_ts_ms;
                let prev_w = prev.last_reading.watts;
                let prev_on = prev.last_is_on;
                rt.ledger
                    .add_interval(bulb_key, prev_ts, now_ms, prev_w, prev_on, offset_min);
                rt.dirty = true;
            }
        }
        rt.cursors.insert(
            bulb_key.to_string(),
            LiveSampleCursor {
                last_ts_ms: now_ms,
                last_reading: reading.clone(),
                last_is_on: is_on,
            },
        );
        if rt.dirty
            && !G_ENERGY_AUDIT_NO_DISK.load(Ordering::Acquire)
            && now_ms.saturating_sub(rt.last_flush_ms) >= FLUSH_INTERVAL_MS
        {
            rt.ledger.prune_old(local_date_time_now());
            if rt.ledger.save_to_path(&energy_ledger_path()).is_ok() {
                rt.dirty = false;
                rt.last_flush_ms = now_ms;
            }
        }
    }
    reading
}

/// Returns the most recent live `PowerReading` observed for `bulb_key`.
pub fn energy_current_power(bulb_key: &str) -> Option<PowerReading> {
    energy_runtime()
        .lock()
        .ok()
        .and_then(|rt| rt.cursors.get(bulb_key).map(|c| c.last_reading.clone()))
}

/// Immediately flushes any pending energy buckets to `smartbulb_energy.json`.
pub fn energy_flush_to_disk() {
    if G_ENERGY_AUDIT_NO_DISK.load(Ordering::Acquire)
        || !G_ENERGY_MONITORING_ENABLED.load(Ordering::Acquire)
    {
        return;
    }
    let Some(rt_mtx) = ENERGY_RUNTIME.get() else {
        return;
    };
    if let Ok(mut rt) = rt_mtx.lock() {
        if rt.dirty {
            rt.ledger.prune_old(local_date_time_now());
            if rt.ledger.save_to_path(&energy_ledger_path()).is_ok() {
                rt.dirty = false;
                rt.last_flush_ms = now_ms_u64();
            }
        }
    }
}

/// Builds a fresh chart series from the live in-memory ledger (including unsaved recent seconds).
pub fn energy_query_series(bulb_keys: &[String], period: EnergyPeriod, tariff_brl: f64) -> EnergySeries {
    let now_local = local_date_time_now();
    if let Ok(rt) = energy_runtime().lock() {
        rt.ledger.build_chart_series(bulb_keys, period, tariff_brl, now_local)
    } else {
        EnergyLedger::default().build_chart_series(bulb_keys, period, tariff_brl, now_local)
    }
}

/// Reconstructs up to 7 days of hourly/daily energy history from Tuya Cloud power transitions
/// (`report-logs` / `logs`) and merges into the portable ledger without double-counting.
pub fn energy_merge_cloud_power_timeline(
    bulb_key: &str,
    window_start_ms: u64,
    window_end_ms: u64,
    transitions: &[(u64, bool)],
    current_power: Option<bool>,
    rated_watts: f64,
    standby_watts: f64,
) -> usize {
    let rated = rated_watts.clamp(0.5, 500.0);
    let standby = standby_watts.clamp(0.0, rated.min(10.0));
    // Typical real-world ON average across dimming/modes when historical brightness wasn't logged: ~75% rated
    let avg_on_watts = standby + (rated - standby) * 0.75;
    let offset_min = local_utc_offset_minutes();

    let mut temp = EnergyLedger::default();
    let mut pts: Vec<(u64, bool)> = transitions
        .iter()
        .copied()
        .filter(|&(ts, _)| ts >= window_start_ms && ts <= window_end_ms)
        .collect();
    pts.sort_by_key(|(ts, _)| *ts);
    pts.dedup();

    if !pts.is_empty() {
        let mut cursor = window_start_ms;
        let mut state = !pts[0].1;
        for &(ts, next) in &pts {
            let w = if state { avg_on_watts } else { standby };
            temp.add_interval(bulb_key, cursor, ts, w, state, offset_min);
            state = next;
            cursor = ts;
        }
        let tail_state = current_power.unwrap_or(state);
        let tail_w = if tail_state { avg_on_watts } else { standby };
        temp.add_interval(bulb_key, cursor, window_end_ms, tail_w, tail_state, offset_min);
    } else if let Some(pwr) = current_power {
        let w = if pwr { avg_on_watts } else { standby };
        temp.add_interval(bulb_key, window_start_ms, window_end_ms, w, pwr, offset_min);
    }

    let Some(cloud_hist) = temp.bulbs.get(bulb_key) else {
        return 0;
    };
    let mut updated = 0usize;
    if let Ok(mut rt) = energy_runtime().lock() {
        updated = rt.ledger.merge_cloud_history_max(bulb_key, cloud_hist);
        if updated > 0 {
            rt.dirty = true;
            if !G_ENERGY_AUDIT_NO_DISK.load(Ordering::Acquire) {
                rt.ledger.prune_old(local_date_time_now());
                if rt.ledger.save_to_path(&energy_ledger_path()).is_ok() {
                    rt.dirty = false;
                    rt.last_flush_ms = now_ms_u64();
                }
            }
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_power_physics_model_and_hardware_sensor_priority() {
        // Offline => 0W
        let off = estimate_bulb_power_watts(Some(false), false, "white", 100, (255, 255, 255), None, 10.0, 0.5, None);
        assert_eq!(off.watts, 0.0);
        assert!(!off.is_hardware_sensor);

        // Soft OFF (standby Wi-Fi) => 0.5W
        let sb = estimate_bulb_power_watts(Some(true), false, "white", 100, (255, 255, 255), None, 10.0, 0.5, None);
        assert_eq!(sb.watts, 0.5);

        // Full white 100% => 10.0W
        let w100 = estimate_bulb_power_watts(Some(true), true, "white", 100, (255, 255, 255), None, 10.0, 0.5, None);
        assert_eq!(w100.watts, 10.0);

        // White 50% => ~5.63W
        let w50 = estimate_bulb_power_watts(Some(true), true, "white", 50, (255, 255, 255), None, 10.0, 0.5, None);
        assert!(w50.watts > 4.5 && w50.watts < 6.5);

        // Per-channel LED forward voltage physics: Red < Blue < Yellow (2-ch) < RGB White (3-ch) < Full White
        let red = estimate_bulb_power_watts(Some(true), true, "colour", 100, (255, 0, 0), None, 10.0, 0.5, None);
        let blue = estimate_bulb_power_watts(Some(true), true, "colour", 100, (0, 0, 255), None, 10.0, 0.5, None);
        let yellow = estimate_bulb_power_watts(Some(true), true, "colour", 100, (255, 255, 0), None, 10.0, 0.5, None);
        let rgb_w = estimate_bulb_power_watts(Some(true), true, "colour", 100, (255, 255, 255), None, 10.0, 0.5, None);
        assert!(red.watts < blue.watts);
        assert!(blue.watts < yellow.watts);
        assert!(yellow.watts < rgb_w.watts);
        assert!(rgb_w.watts < w100.watts);

        // Per-scene physics: Colorful (1-ch RGB jump) < Gorgeous (rainbow fade ~1.5ch) < Dazzling (party) < Work (white)
        let sc_colorful = estimate_bulb_power_watts(Some(true), true, "scene", 100, (0, 0, 0), Some(5), 10.0, 0.5, None);
        let sc_gorgeous = estimate_bulb_power_watts(Some(true), true, "scene", 100, (0, 0, 0), Some(7), 10.0, 0.5, None);
        let sc_dazzling = estimate_bulb_power_watts(Some(true), true, "scene", 100, (0, 0, 0), Some(6), 10.0, 0.5, None);
        let sc_work = estimate_bulb_power_watts(Some(true), true, "scene", 100, (0, 0, 0), Some(2), 10.0, 0.5, None);
        assert!(sc_colorful.watts < sc_gorgeous.watts);
        assert!(sc_gorgeous.watts < sc_dazzling.watts);
        assert!(sc_dazzling.watts < sc_work.watts);

        // Auto wattage inference from product/model strings
        assert_eq!(infer_rated_watts_from_text("Smart Bulb Wi-Fi RGBCW 12W"), Some(12.0));
        assert_eq!(infer_rated_watts_from_text("Lâmpada LED A60 9,5 W"), Some(9.5));
        assert_eq!(infer_rated_watts_from_text("GU10 4.5W Spot"), Some(4.5));
        assert_eq!(infer_rated_watts_from_text("Smart Bulb Wi-Fi RGBCW 60W eq"), None);
        assert_eq!(infer_rated_watts_from_text("A60W Wi-Fi Bulb"), None);

        // Hardware sensor wins over estimate
        let mut dps = Map::new();
        dps.insert("cur_power".to_string(), serde_json::json!(74)); // 7.4 W
        let hw = extract_hardware_power_watts(&dps);
        assert_eq!(hw, Some(7.4));
        let hw_read = estimate_bulb_power_watts(Some(true), true, "white", 100, (255, 255, 255), None, 10.0, 0.5, hw);
        assert!(hw_read.is_hardware_sensor);
        assert_eq!(hw_read.watts, 7.4);
    }

    #[test]
    fn test_ledger_interval_splitting_chart_series_and_brl_cost() {
        let mut ledger = EnergyLedger::default();
        // 2026-11-29 22:30:00 UTC-3 (= 2026-11-30 01:30:00 UTC) for 2 hours at 100 W =>
        // 0.5h (50 Wh) in 22h, 1.0h (100 Wh) in 23h, 0.5h (50 Wh) in next day 00h!
        let offset_min = -180;
        let day_29 = days_from_civil(2026, 11, 29);
        let start_local_secs = day_29 * 86_400 + 22 * 3600 + 1800;
        let start_utc_ms = ((start_local_secs - (offset_min as i64) * 60) * 1000) as u64;
        let end_utc_ms = start_utc_ms + 2 * 3_600_000;

        ledger.add_interval("id:b1", start_utc_ms, end_utc_ms, 100.0, true, offset_min);

        let h = ledger.bulbs.get("id:b1").unwrap();
        assert!((h.hourly_wh["2026-11-29T22"] - 50.0).abs() < 0.01);
        assert!((h.hourly_wh["2026-11-29T23"] - 100.0).abs() < 0.01);
        assert!((h.hourly_wh["2026-11-30T00"] - 50.0).abs() < 0.01);
        assert!((h.daily_wh["2026-11-29"] - 150.0).abs() < 0.01);
        assert!((h.daily_wh["2026-11-30"] - 50.0).abs() < 0.01);

        let now_local = LocalDateTime {
            year: 2026,
            month: 11,
            day: 29,
            hour: 23,
            minute: 30,
            second: 0,
            weekday: 0,
        };
        let keys = vec!["id:b1".to_string()];

        // Daily (24 bars): total = 150 Wh = 0.15 kWh; at R$ 1.00/kWh => R$ 0.15
        let daily = ledger.build_chart_series(&keys, EnergyPeriod::Daily, 1.0, now_local);
        assert_eq!(daily.bars.len(), 24);
        assert!((daily.total_wh - 150.0).abs() < 0.01);
        assert!((daily.total_cost_brl - 0.15).abs() < 0.001);
        assert!(daily.bars[23].is_current);

        // Weekly (7 bars), Monthly (30 bars), Yearly (12 bars)
        let weekly = ledger.build_chart_series(&keys, EnergyPeriod::Weekly, 0.85, now_local);
        assert_eq!(weekly.bars.len(), 7);
        assert!((weekly.total_wh - 150.0).abs() < 0.01);
        assert!((weekly.total_cost_brl - 0.15 * 0.85).abs() < 0.001);

        let monthly = ledger.build_chart_series(&keys, EnergyPeriod::Monthly, 0.85, now_local);
        assert_eq!(monthly.bars.len(), 30);

        let yearly = ledger.build_chart_series(&keys, EnergyPeriod::Yearly, 0.85, now_local);
        assert_eq!(yearly.bars.len(), 12);
        assert!((yearly.bars[11].wh - 200.0).abs() < 0.01); // both 29 & 30 Nov fall in Nov/26
    }

    #[test]
    fn test_monthly_projection_consistent_between_30d_and_12m() {
        // Reproduces real-world bug: 5 recorded days in December totaling $0.03 at $1.00/kWh
        // (6 Wh/day * 5 days = 30 Wh = 0.03 kWh -> $0.18/month).
        // Both Monthly (30d) AND Yearly (12m) MUST report $0.18/month (never $0.03/month!).
        let mut ledger = EnergyLedger::default();
        let h = ledger.bulbs.entry("id:b1".to_string()).or_default();
        for day in 8..=12u8 {
            h.daily_wh.insert(format!("2026-12-{day:02}"), 6.0);
            h.daily_on_secs.insert(format!("2026-12-{day:02}"), 3600.0);
        }
        let now_local = LocalDateTime {
            year: 2026,
            month: 12,
            day: 13,
            hour: 2,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        let keys = vec!["id:b1".to_string()];
        let weekly = ledger.build_chart_series(&keys, EnergyPeriod::Weekly, 1.0, now_local);
        let monthly = ledger.build_chart_series(&keys, EnergyPeriod::Monthly, 1.0, now_local);
        let yearly = ledger.build_chart_series(&keys, EnergyPeriod::Yearly, 1.0, now_local);

        assert!((weekly.projected_monthly_cost_brl - 0.18).abs() < 0.001, "weekly={}", weekly.projected_monthly_cost_brl);
        assert!((monthly.projected_monthly_cost_brl - 0.18).abs() < 0.001, "monthly={}", monthly.projected_monthly_cost_brl);
        assert!((yearly.projected_monthly_cost_brl - 0.18).abs() < 0.001, "yearly={}", yearly.projected_monthly_cost_brl);

        // Partial current day (today at 12:00 = 0.5 day with 3.0 Wh) keeps projection steady at $0.18/mo!
        ledger.bulbs.get_mut("id:b1").unwrap().daily_wh.insert("2026-12-13".to_string(), 3.0);
        let noon_local = LocalDateTime { hour: 12, minute: 0, ..now_local };
        let m_noon = ledger.build_chart_series(&keys, EnergyPeriod::Monthly, 1.0, noon_local);
        let y_noon = ledger.build_chart_series(&keys, EnergyPeriod::Yearly, 1.0, noon_local);
        assert!((m_noon.projected_monthly_cost_brl - 0.18).abs() < 0.001, "m_noon={}", m_noon.projected_monthly_cost_brl);
        assert!((y_noon.projected_monthly_cost_brl - 0.18).abs() < 0.001, "y_noon={}", y_noon.projected_monthly_cost_brl);
    }

    #[test]
    fn test_merge_cloud_history_max_never_double_counts() {
        let mut ledger = EnergyLedger::default();
        let mut cloud = BulbEnergyHistory::default();
        {
            let h = ledger.bulbs.entry("id:b1".to_string()).or_default();
            h.hourly_wh.insert("2026-11-29T10".to_string(), 8.0);
            h.hourly_on_secs.insert("2026-11-29T10".to_string(), 3200.0);
            h.daily_wh.insert("2026-11-29".to_string(), 8.0);
            h.daily_on_secs.insert("2026-11-29".to_string(), 3200.0);
        }
        cloud.hourly_wh.insert("2026-11-29T10".to_string(), 6.0); // smaller -> keep local 8.0
        cloud.hourly_wh.insert("2026-11-29T11".to_string(), 9.5); // missing -> add 9.5
        cloud.hourly_on_secs.insert("2026-11-29T11".to_string(), 3600.0);
        cloud.daily_wh.insert("2026-11-29".to_string(), 15.5); // cloud daily alone < merged 8.0 + 9.5 = 17.5!
        cloud.daily_on_secs.insert("2026-11-29".to_string(), 3600.0);

        let upd = ledger.merge_cloud_history_max("id:b1", &cloud);
        assert_eq!(upd, 1);
        assert_eq!(ledger.bulbs["id:b1"].hourly_wh["2026-11-29T10"], 8.0);
        assert_eq!(ledger.bulbs["id:b1"].hourly_wh["2026-11-29T11"], 9.5);
        // Recomputed daily total MUST equal 8.0 + 9.5 = 17.5 Wh and 3200 + 3600 = 6800s (never undercounted!)
        assert!((ledger.bulbs["id:b1"].daily_wh["2026-11-29"] - 17.5).abs() < 0.001);
        assert!((ledger.bulbs["id:b1"].daily_on_secs["2026-11-29"] - 6800.0).abs() < 0.5);
    }

    #[test]
    fn test_energy_monitoring_disable_stops_cursor_recording_and_re_enables_cleanly() {
        set_energy_audit_mode(true);
        let key = "test_pause_toggle_bulb";
        set_energy_monitoring_enabled(true);
        let _ = energy_record_live_sample(key, Some(true), true, "white", 100, (255, 255, 255), None, 9.0, 0.5, None);
        assert!(energy_current_power(key).is_some());

        // Disabling clears cursors and prevents future samples from being stored in runtime
        set_energy_monitoring_enabled(false);
        assert!(!is_energy_monitoring_enabled());
        assert!(energy_current_power(key).is_none());
        let reading = energy_record_live_sample(key, Some(true), true, "white", 100, (255, 255, 255), None, 9.0, 0.5, None);
        assert!(reading.watts > 8.0);
        assert!(energy_current_power(key).is_none());

        // Restore default enabled state for other tests
        set_energy_monitoring_enabled(true);
        assert!(is_energy_monitoring_enabled());
    }
}
