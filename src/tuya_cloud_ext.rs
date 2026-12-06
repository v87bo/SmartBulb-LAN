//! Creative & Extended Tuya Developer OpenAPI v2.0 Capabilities
//!
//! Uses official Tuya IoT Core OpenAPI v2.0 / v1.0 endpoints in adapted, high-value ways:
//!   1. **Cloud-Lock (LAN-Only Privacy Mode)** via `POST /v2.0/cloud/thing/{id}/freeze`
//!      (freezes remote cloud control while local LAN TCP 6668 continues operating).
//!   2. **Offline Desired-State Queue** via `POST/GET /v2.0/cloud/thing/{id}/shadow/properties/desired`
//!      (repurposes battery-sensor desired shadow so a wall-switched-off bulb adopts your target
//!      state automatically the moment power/Wi-Fi returns — even with the PC powered off).
//!   3. **Forensic Bulb Insights** via `GET /v2.0/cloud/thing/{id}/shadow/properties` (timestamps),
//!      `GET /v2.0/cloud/thing/{id}/logs` (`query_type=1`, free tier), and
//!      `GET /v2.0/cloud/thing/{id}/report-logs`:
//!      Wi-Fi RSSI signal health, disconnect/power-outage stability, real ON-time uptime & cycles,
//!      last-change timestamps per DP, and discovery of undocumented/hidden vendor DPs.
//!   4. **Bidirectional Cloud Rename** via `PUT /v1.0/devices/{id}`.

use crate::config::DeviceProfile;
use crate::tuya_cloud::{
    dps_to_v2_shadow_properties_json, get_access_token, tuya_signed_call_mut, url_encode_segment,
};
use crate::util::now_ms_u64;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Single property from `GET /v2.0/cloud/thing/{id}/shadow/properties` (or `.../desired`),
/// preserving the exact server-side `time` (Unix ms) when the property last changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CloudShadowProperty {
    pub code: String,
    pub dp_id: Option<String>,
    pub value: Value,
    pub time_ms: Option<u64>,
    pub custom_name: String,
}

/// Cloud freeze / runtime lock state returned by `cloud_query_freeze_state`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CloudFreezeStatus {
    pub device_id: String,
    pub frozen: Option<bool>,
    pub online: Option<bool>,
    pub raw_state: Option<i64>,
    pub source_endpoint: String,
}

/// Result of queuing desired properties in the Tuya Cloud Shadow.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DesiredQueueResult {
    pub device_id: String,
    pub duration_secs: u64,
    pub properties_json: String,
    pub endpoint: String,
}

/// Normalized event from `GET /v2.0/cloud/thing/{id}/logs` or `report-logs`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CloudLogEvent {
    pub event_time_ms: u64,
    pub event_type: i64,
    pub event_label: String,
    pub code: String,
    pub value: Value,
}

/// Wi-Fi RSSI signal health derived from `type=8` device logs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WifiHealthSummary {
    pub samples: usize,
    pub latest_rssi_dbm: Option<i32>,
    pub avg_rssi_dbm: Option<f64>,
    pub min_rssi_dbm: Option<i32>,
    pub max_rssi_dbm: Option<i32>,
    pub quality: String,
}

/// Connectivity stability & event-origin summary derived from `logs`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StabilitySummary {
    pub total_events: usize,
    pub online_events: usize,
    pub offline_events: usize,
    pub restart_events: usize,
    pub reset_events: usize,
    pub cloud_command_events: usize,
    pub dp_report_events: usize,
    pub ota_events: usize,
    pub timer_events: usize,
    pub suspected_power_outages: usize,
}

/// Reconstructed power uptime & ON/OFF cycle analytics across the queried window.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PowerUptimeSummary {
    pub window_hours: f64,
    pub on_ms: u64,
    pub off_ms: u64,
    pub on_pct: f64,
    pub on_cycles: usize,
    pub off_cycles: usize,
    pub current_power: Option<bool>,
    pub last_power_change_ms: Option<u64>,
    pub data_source: String,
}

/// An unmapped / hidden DP observed in Cloud Shadow or device logs that is not in `DeviceProfile`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HiddenDpDiscovery {
    pub code: String,
    pub dp_id: Option<String>,
    pub sample_value: Value,
    pub last_seen_ms: Option<u64>,
    pub source: String,
}

/// Full forensic & telemetry report produced by `query_cloud_bulb_insights`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BulbCloudInsights {
    pub device_id: String,
    pub window_start_ms: u64,
    pub window_end_ms: u64,
    pub window_hours: f64,
    pub shadow_latest_time_ms: Option<u64>,
    pub wifi_health: WifiHealthSummary,
    pub stability: StabilitySummary,
    pub uptime: PowerUptimeSummary,
    pub hidden_dps: Vec<HiddenDpDiscovery>,
    pub shadow_properties: Vec<CloudShadowProperty>,
    pub recent_events: Vec<CloudLogEvent>,
    pub notes: Vec<String>,
    #[serde(skip)]
    pub power_transitions: Vec<(u64, bool)>,
}

// =========================================================================
// 1. SHADOW PROPERTY METADATA & ANTI-STALE FRESHNESS HELPERS
// =========================================================================

/// Extracts all shadow properties including their exact `time` (Unix ms) and `dp_id`.
pub fn parse_v2_shadow_properties_detailed(props: &[Value]) -> Vec<CloudShadowProperty> {
    let mut out = Vec::with_capacity(props.len());
    for item in props {
        let code = item
            .get("code")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let dp_id = item
            .get("dp_id")
            .and_then(|v| {
                v.as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(|s| s.trim().to_string()))
            })
            .filter(|s| !s.is_empty());
        if code.is_empty() && dp_id.is_none() {
            continue;
        }
        let Some(value) = item.get("value").cloned() else {
            continue;
        };
        let time_ms = item
            .get("time")
            .or_else(|| item.get("update_time"))
            .and_then(parse_timestamp_ms);
        let custom_name = item
            .get("custom_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        out.push(CloudShadowProperty {
            code,
            dp_id,
            value,
            time_ms,
            custom_name,
        });
    }
    out
}

/// Returns the newest property `time` (Unix ms) across a v2.0 Thing Shadow property list.
pub fn shadow_latest_time_ms(props: &[Value]) -> Option<u64> {
    props
        .iter()
        .filter_map(|p| {
            p.get("time")
                .or_else(|| p.get("update_time"))
                .and_then(parse_timestamp_ms)
        })
        .max()
}

/// Anti-stale freshness check: returns `true` when an incoming shadow timestamp is at least as
/// new as the previously observed shadow timestamp for that device (or when timestamps are absent).
pub fn is_shadow_update_fresh(prev_ms: Option<u64>, incoming_ms: Option<u64>) -> bool {
    match (prev_ms, incoming_ms) {
        (Some(prev), Some(inc)) => inc >= prev,
        _ => true,
    }
}

fn parse_timestamp_ms(v: &Value) -> Option<u64> {
    let raw = v
        .as_u64()
        .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))?;
    if raw == 0 {
        return None;
    }
    // Normalize 10-digit Unix seconds into 13-digit milliseconds
    if raw < 10_000_000_000 {
        Some(raw.saturating_mul(1000))
    } else {
        Some(raw)
    }
}

fn parse_bool_loose(v: &Value) -> Option<bool> {
    if let Some(b) = v.as_bool() {
        return Some(b);
    }
    if let Some(n) = v.as_i64() {
        return match n {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
    }
    if let Some(s) = v.as_str() {
        match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "on" => return Some(true),
            "false" | "0" | "off" => return Some(false),
            _ => {}
        }
    }
    None
}

fn parse_rssi_dbm(v: &Value) -> Option<i32> {
    if let Some(n) = v.as_i64() {
        if (-120..=-1).contains(&n) {
            return Some(n as i32);
        }
    }
    if let Some(obj) = v.as_object() {
        for k in ["rssi", "signal", "wifi_rssi", "value"] {
            if let Some(n) = obj.get(k).and_then(parse_rssi_dbm) {
                return Some(n);
            }
        }
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i32>() {
            if (-120..=-1).contains(&n) {
                return Some(n);
            }
        }
        if trimmed.starts_with('{') {
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                if let Some(n) = parse_rssi_dbm(&parsed) {
                    return Some(n);
                }
            }
        }
        // Extract negative integer from strings like "rssi:-58" or "-62 dBm"
        for tok in trimmed.split(|c: char| !c.is_ascii_digit() && c != '-') {
            if tok.starts_with('-') && tok.len() >= 2 {
                if let Ok(n) = tok.parse::<i32>() {
                    if (-120..=-1).contains(&n) {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

fn classify_wifi_rssi(avg_dbm: f64) -> &'static str {
    if avg_dbm >= -55.0 {
        "Excellent"
    } else if avg_dbm >= -67.0 {
        "Good"
    } else if avg_dbm >= -75.0 {
        "Fair"
    } else {
        "Weak"
    }
}

pub fn event_type_label(t: i64) -> &'static str {
    match t {
        1 => "online",
        2 => "offline",
        3 => "activation",
        4 => "reset",
        5 => "cloud_cmd",
        6 => "ota_upgrade",
        7 => "dp_report",
        8 => "wifi_rssi",
        9 => "restart",
        10 => "timer",
        _ => "other",
    }
}

// =========================================================================
// 2. CREATIVE #1 — CLOUD-LOCK (LAN-ONLY PRIVACY MODE) VIA FREEZE API
// =========================================================================

/// Freezes (`lock = true`, state = 1) or unfreezes (`lock = false`, state = 0) a device on Tuya Cloud.
///
/// Creative use: when frozen, remote Tuya app / Alexa cloud commands are blocked while direct local
/// LAN TCP 6668 control from SmartBulb-LAN continues working cleanly.
pub fn cloud_set_freeze_state(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    lock: bool,
) -> Result<String, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let state_val = if lock { 1 } else { 0 };
    let body = json!({ "state": state_val }).to_string();

    let attempts: [(&str, String); 2] = [
        ("POST", format!("/v2.0/cloud/thing/{dev_enc}/freeze")),
        ("PUT", format!("/v1.0/iot-03/devices/{dev_enc}/freeze-state")),
    ];
    let mut last_err = String::new();
    for (method, path) in &attempts {
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, method, path, &body) {
            Ok(_) => {
                let mode = if lock {
                    "LOCKED (Cloud frozen; local LAN control remains active)"
                } else {
                    "UNLOCKED (Cloud remote control restored)"
                };
                return Ok(format!("Cloud-Lock {mode} via {method} {path}"));
            }
            Err(e) => last_err = format!("{method} {path}: {e}"),
        }
    }
    Err(format!("Failed to update Cloud-Lock freeze state ({last_err})."))
}

/// Queries the current cloud freeze & online runtime state via OpenAPI v2.0 `GET /v2.0/cloud/thing/{id}/state`
/// (falling back to `GET /v1.0/iot-03/devices/{id}/freeze-state`).
pub fn cloud_query_freeze_state(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
) -> Result<CloudFreezeStatus, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let paths = [
        format!("/v1.0/iot-03/devices/{dev_enc}/freeze-state"),
        format!("/v2.0/cloud/thing/{dev_enc}/state"),
    ];
    let mut last_err = String::new();
    for path in &paths {
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", path, "") {
            Ok(resp) => {
                return Ok(parse_freeze_status_response(dev_id, path, &resp));
            }
            Err(e) => last_err = format!("GET {path}: {e}"),
        }
    }
    Err(format!("Failed to query Cloud-Lock freeze state ({last_err})."))
}

pub fn parse_freeze_status_response(dev_id: &str, endpoint: &str, resp: &Value) -> CloudFreezeStatus {
    let r = &resp["result"];
    let raw_state = r
        .as_i64()
        .or_else(|| r.get("state").and_then(|v| v.as_i64()))
        .or_else(|| r.get("freeze_state").and_then(|v| v.as_i64()));
    let frozen = r
        .get("frozen")
        .or_else(|| r.get("is_frozen"))
        .and_then(parse_bool_loose)
        .or_else(|| raw_state.map(|n| n == 1));
    let online = r
        .get("online")
        .or_else(|| r.get("is_online"))
        .and_then(parse_bool_loose);
    CloudFreezeStatus {
        device_id: dev_id.to_string(),
        frozen,
        online,
        raw_state,
        source_endpoint: endpoint.to_string(),
    }
}

// =========================================================================
// 3. CREATIVE #2 — OFFLINE DESIRED-STATE QUEUE VIA THING SHADOW DESIRED
// =========================================================================

/// Builds the exact double-serialized JSON body expected by
/// `POST /v2.0/cloud/thing/{device_id}/shadow/properties/desired`:
/// `{"properties": "{\"switch_led\":true,...}", "duration": 86400}`.
pub fn build_desired_properties_body(
    dps: &Map<String, Value>,
    prof: &DeviceProfile,
    duration_secs: u64,
) -> Result<(String, String, u64), String> {
    let props_str = dps_to_v2_shadow_properties_json(dps, prof)
        .ok_or_else(|| "No mappable bulb properties to queue in Cloud Shadow.".to_string())?;
    let clamped_ttl = duration_secs.clamp(60, 604_800);
    let body = json!({
        "properties": props_str,
        "duration": clamped_ttl,
    })
    .to_string();
    Ok((body, props_str, clamped_ttl))
}

/// Queues a desired lighting state in Tuya Cloud Thing Shadow (`POST /v2.0/cloud/thing/{id}/shadow/properties/desired`).
///
/// Creative use: when a bulb is offline (wall switch turned off or power outage), Tuya stores these
/// desired properties for `duration_secs` (60s..7 days) and pushes them automatically once the bulb
/// reconnects — even while the PC is off.
pub fn set_cloud_desired_properties(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    dps: &Map<String, Value>,
    prof: &DeviceProfile,
    duration_secs: u64,
) -> Result<DesiredQueueResult, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let (body, props_str, clamped_ttl) = build_desired_properties_body(dps, prof, duration_secs)?;
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let path = format!("/v2.0/cloud/thing/{dev_enc}/shadow/properties/desired");
    let _resp = tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "POST", &path, &body)?;
    Ok(DesiredQueueResult {
        device_id: dev_id.to_string(),
        duration_secs: clamped_ttl,
        properties_json: props_str,
        endpoint: path,
    })
}

/// Queries currently queued desired properties (`GET /v2.0/cloud/thing/{id}/shadow/properties/desired`).
pub fn query_cloud_desired_properties(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
) -> Result<Vec<CloudShadowProperty>, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let path = format!("/v2.0/cloud/thing/{dev_enc}/shadow/properties/desired");
    let resp = tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &path, "")?;
    let props = resp["result"]["properties"]
        .as_array()
        .or_else(|| resp["result"].as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    Ok(parse_v2_shadow_properties_detailed(props))
}

// =========================================================================
// 4. CREATIVE #4 — BIDIRECTIONAL CLOUD RENAME
// =========================================================================

/// Renames a device on Tuya Cloud so the mobile app stays synchronized with SmartBulb-LAN.
/// Uses `PUT /v1.0/devices/{id}` with fallback to `PUT /v1.0/iot-03/devices/{id}`.
pub fn rename_cloud_device(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    new_name: &str,
) -> Result<String, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let clean_name = new_name.trim();
    if clean_name.is_empty() {
        return Err("New bulb name cannot be empty.".to_string());
    }
    if clean_name.chars().count() > 64 {
        return Err("New bulb name must be at most 64 characters.".to_string());
    }
    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;
    let body = json!({ "name": clean_name }).to_string();
    let paths = [
        format!("/v1.0/devices/{dev_enc}"),
        format!("/v1.0/iot-03/devices/{dev_enc}"),
    ];
    let mut last_err = String::new();
    for path in &paths {
        match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "PUT", path, &body) {
            Ok(_) => {
                return Ok(format!("Renamed device on Tuya Cloud to '{clean_name}' via PUT {path}"));
            }
            Err(e) => last_err = format!("PUT {path}: {e}"),
        }
    }
    Err(format!("Failed to rename device on Tuya Cloud ({last_err})."))
}

// =========================================================================
// 5. CREATIVE #3 — FORENSIC INSIGHTS, WI-FI RSSI, UPTIME & HIDDEN DPs
// =========================================================================

fn parse_log_items(arr: &[Value], default_type: i64) -> Vec<CloudLogEvent> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(ts) = item
            .get("event_time")
            .or_else(|| item.get("time"))
            .and_then(parse_timestamp_ms)
        else {
            continue;
        };
        let ev_type = item
            .get("type")
            .or_else(|| item.get("event_id"))
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(default_type);
        let code = item
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let value = item.get("value").cloned().unwrap_or(Value::Null);
        out.push(CloudLogEvent {
            event_time_ms: ts,
            event_type: ev_type,
            event_label: event_type_label(ev_type).to_string(),
            code,
            value,
        });
    }
    out
}

fn known_profile_codes(prof: &DeviceProfile) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for code in [
        prof.code_power.as_str(),
        prof.code_work_mode.as_str(),
        prof.code_bright.as_str(),
        prof.code_temp.as_str(),
        prof.code_colour.as_str(),
        prof.code_scene.as_str(),
        prof.code_countdown.as_str(),
        prof.code_dnd.as_str(),
    ] {
        let c = code.trim();
        if !c.is_empty() {
            set.insert(c.to_ascii_lowercase());
        }
    }
    set
}

fn is_power_code(code: &str, prof: &DeviceProfile) -> bool {
    let low = code.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    let prof_pwr = prof.code_power.trim().to_ascii_lowercase();
    (!prof_pwr.is_empty() && low == prof_pwr)
        || matches!(low.as_str(), "switch_led" | "switch_1" | "switch" | "led_switch")
}

/// Pure deterministic analytics engine for `query_cloud_bulb_insights` (fully unit-testable offline).
pub fn analyze_bulb_insights(
    device_id: &str,
    window_ms: (u64, u64),
    prof: &DeviceProfile,
    shadow_properties: &[CloudShadowProperty],
    op_logs: &[CloudLogEvent],
    power_report_logs: &[CloudLogEvent],
    notes: Vec<String>,
) -> BulbCloudInsights {
    let (window_start_ms, window_end_ms) = window_ms;
    let end_ms = window_end_ms.max(window_start_ms.saturating_add(1));
    let span_ms = end_ms - window_start_ms;
    let window_hours = (span_ms as f64) / 3_600_000.0;

    let shadow_latest_time_ms = shadow_properties.iter().filter_map(|p| p.time_ms).max();

    // 1. Wi-Fi Signal Health (type=8 RSSI logs)
    let mut rssi_samples: Vec<(u64, i32)> = op_logs
        .iter()
        .filter(|e| e.event_type == 8 || e.code.eq_ignore_ascii_case("rssi"))
        .filter_map(|e| parse_rssi_dbm(&e.value).map(|dbm| (e.event_time_ms, dbm)))
        .collect();
    rssi_samples.sort_by_key(|(ts, _)| *ts);
    let wifi_health = if rssi_samples.is_empty() {
        WifiHealthSummary {
            samples: 0,
            latest_rssi_dbm: None,
            avg_rssi_dbm: None,
            min_rssi_dbm: None,
            max_rssi_dbm: None,
            quality: "Unknown".to_string(),
        }
    } else {
        let sum: i64 = rssi_samples.iter().map(|(_, v)| *v as i64).sum();
        let avg = (sum as f64) / (rssi_samples.len() as f64);
        let min_v = rssi_samples.iter().map(|(_, v)| *v).min();
        let max_v = rssi_samples.iter().map(|(_, v)| *v).max();
        let latest = rssi_samples.last().map(|(_, v)| *v);
        WifiHealthSummary {
            samples: rssi_samples.len(),
            latest_rssi_dbm: latest,
            avg_rssi_dbm: Some((avg * 10.0).round() / 10.0),
            min_rssi_dbm: min_v,
            max_rssi_dbm: max_v,
            quality: classify_wifi_rssi(avg).to_string(),
        }
    };

    // 2. Connectivity Stability & Event Origin Breakdown
    let mut online_events = 0usize;
    let mut offline_events = 0usize;
    let mut restart_events = 0usize;
    let mut reset_events = 0usize;
    let mut cloud_command_events = 0usize;
    let mut dp_report_events = 0usize;
    let mut ota_events = 0usize;
    let mut timer_events = 0usize;
    for e in op_logs {
        match e.event_type {
            1 => online_events += 1,
            2 => offline_events += 1,
            4 => reset_events += 1,
            5 => cloud_command_events += 1,
            6 => ota_events += 1,
            7 => dp_report_events += 1,
            9 => restart_events += 1,
            10 => timer_events += 1,
            _ => {}
        }
    }
    let stability = StabilitySummary {
        total_events: op_logs.len(),
        online_events,
        offline_events,
        restart_events,
        reset_events,
        cloud_command_events,
        dp_report_events,
        ota_events,
        timer_events,
        suspected_power_outages: restart_events,
    };

    // 3. Reconstruct Power Uptime & ON/OFF Cycles
    let current_power_prop = shadow_properties.iter().find(|p| is_power_code(&p.code, prof));
    let current_power = current_power_prop.and_then(|p| parse_bool_loose(&p.value));
    let shadow_power_time = current_power_prop.and_then(|p| p.time_ms);

    let (mut transitions, data_source): (Vec<(u64, bool)>, &str) = if !power_report_logs.is_empty() {
        let pts = power_report_logs
            .iter()
            .filter(|e| e.event_time_ms >= window_start_ms && e.event_time_ms <= end_ms)
            .filter_map(|e| parse_bool_loose(&e.value).map(|b| (e.event_time_ms, b)))
            .collect();
        (pts, "report-logs")
    } else {
        let pts: Vec<(u64, bool)> = op_logs
            .iter()
            .filter(|e| e.event_type == 7 && is_power_code(&e.code, prof))
            .filter(|e| e.event_time_ms >= window_start_ms && e.event_time_ms <= end_ms)
            .filter_map(|e| parse_bool_loose(&e.value).map(|b| (e.event_time_ms, b)))
            .collect();
        if !pts.is_empty() {
            (pts, "op-logs")
        } else {
            (Vec::new(), "shadow-only")
        }
    };
    transitions.sort_by_key(|(ts, _)| *ts);
    transitions.dedup();

    let mut on_ms = 0u64;
    let mut off_ms = 0u64;
    let mut on_cycles = 0usize;
    let mut off_cycles = 0usize;
    let last_power_change_ms: Option<u64>;

    if !transitions.is_empty() {
        let mut cursor = window_start_ms;
        // Before the first observed state transition `v0`, the prior state was `!v0`.
        let mut state = !transitions[0].1;
        for &(ts, next_state) in &transitions {
            let dt = ts.saturating_sub(cursor);
            if state {
                on_ms = on_ms.saturating_add(dt);
            } else {
                off_ms = off_ms.saturating_add(dt);
            }
            if next_state != state {
                if next_state {
                    on_cycles += 1;
                } else {
                    off_cycles += 1;
                }
            }
            state = next_state;
            cursor = ts;
        }
        let tail_state = current_power.unwrap_or(state);
        let tail_dt = end_ms.saturating_sub(cursor);
        if tail_state {
            on_ms = on_ms.saturating_add(tail_dt);
        } else {
            off_ms = off_ms.saturating_add(tail_dt);
        }
        last_power_change_ms = transitions.last().map(|(ts, _)| *ts).or(shadow_power_time);
    } else if let Some(pwr_now) = current_power {
        if let Some(ch_ts) = shadow_power_time.filter(|&t| t >= window_start_ms && t <= end_ms) {
            let before_dt = ch_ts.saturating_sub(window_start_ms);
            let after_dt = end_ms.saturating_sub(ch_ts);
            if pwr_now {
                off_ms = before_dt;
                on_ms = after_dt;
                on_cycles = 1;
            } else {
                on_ms = before_dt;
                off_ms = after_dt;
                off_cycles = 1;
            }
        } else if pwr_now {
            on_ms = span_ms;
        } else {
            off_ms = span_ms;
        }
        last_power_change_ms = shadow_power_time;
    } else {
        last_power_change_ms = shadow_power_time;
    }

    let accounted = on_ms.saturating_add(off_ms);
    let on_pct = if accounted > 0 {
        (((on_ms as f64) * 100.0 / (accounted as f64)) * 10.0).round() / 10.0
    } else {
        0.0
    };
    let uptime = PowerUptimeSummary {
        window_hours: (window_hours * 100.0).round() / 100.0,
        on_ms,
        off_ms,
        on_pct,
        on_cycles,
        off_cycles,
        current_power,
        last_power_change_ms,
        data_source: data_source.to_string(),
    };

    // 4. Undocumented / Hidden DP Discovery (codes seen in shadow or logs not mapped in DeviceProfile)
    let known = known_profile_codes(prof);
    let mut hidden_map: BTreeMap<String, HiddenDpDiscovery> = BTreeMap::new();
    for sp in shadow_properties {
        let code_low = sp.code.trim().to_ascii_lowercase();
        if code_low.is_empty() || known.contains(&code_low) {
            continue;
        }
        hidden_map.insert(
            code_low,
            HiddenDpDiscovery {
                code: sp.code.clone(),
                dp_id: sp.dp_id.clone(),
                sample_value: sp.value.clone(),
                last_seen_ms: sp.time_ms,
                source: "shadow".to_string(),
            },
        );
    }
    for ev in op_logs {
        if !matches!(ev.event_type, 5 | 7) {
            continue;
        }
        let code_low = ev.code.trim().to_ascii_lowercase();
        if code_low.is_empty() || known.contains(&code_low) {
            continue;
        }
        hidden_map
            .entry(code_low)
            .and_modify(|h| {
                if ev.event_time_ms > h.last_seen_ms.unwrap_or(0) {
                    h.last_seen_ms = Some(ev.event_time_ms);
                    h.sample_value = ev.value.clone();
                }
            })
            .or_insert_with(|| HiddenDpDiscovery {
                code: ev.code.clone(),
                dp_id: None,
                sample_value: ev.value.clone(),
                last_seen_ms: Some(ev.event_time_ms),
                source: "logs".to_string(),
            });
    }
    let hidden_dps: Vec<HiddenDpDiscovery> = hidden_map.into_values().collect();

    // 5. Recent Events Timeline (up to 25 newest events)
    let mut recent_events: Vec<CloudLogEvent> = op_logs.to_vec();
    recent_events.sort_by_key(|a| std::cmp::Reverse(a.event_time_ms));
    recent_events.truncate(25);

    BulbCloudInsights {
        device_id: device_id.to_string(),
        window_start_ms,
        window_end_ms: end_ms,
        window_hours: (window_hours * 100.0).round() / 100.0,
        shadow_latest_time_ms,
        wifi_health,
        stability,
        uptime,
        hidden_dps,
        shadow_properties: shadow_properties.to_vec(),
        recent_events,
        notes,
        power_transitions: transitions,
    }
}

/// Runs the full Forensic & Telemetry query against Tuya OpenAPI v2.0 for a bulb over the last `hours` (1..=168).
pub fn query_cloud_bulb_insights(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    prof: &DeviceProfile,
    hours: u32,
) -> Result<BulbCloudInsights, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let clamped_hours = hours.clamp(1, 168);
    let end_ms = now_ms_u64();
    let start_ms = end_ms.saturating_sub((clamped_hours as u64).saturating_mul(3_600_000));

    let dev_enc = url_encode_segment(dev_id);
    let acc_id = access_id.trim();
    let acc_sec = access_secret.trim();
    let (mut token, _) = get_access_token(region, acc_id, acc_sec)?;

    let mut notes = Vec::new();

    // 1. Thing Shadow Properties (with per-DP timestamps; fallback to v1.0 status if v2.0 space permission denied)
    let shadow_properties = match tuya_signed_call_mut(
        region,
        acc_id,
        acc_sec,
        &mut token,
        "GET",
        &format!("/v2.0/cloud/thing/{dev_enc}/shadow/properties"),
        "",
    ) {
        Ok(resp) => {
            let arr = resp["result"]["properties"]
                .as_array()
                .or_else(|| resp["result"].as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            parse_v2_shadow_properties_detailed(arr)
        }
        Err(v2_err) => {
            match tuya_signed_call_mut(
                region,
                acc_id,
                acc_sec,
                &mut token,
                "GET",
                &format!("/v1.0/iot-03/devices/{dev_enc}/status"),
                "",
            ) {
                Ok(resp) => {
                    let arr = resp["result"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                    notes.push("Used v1.0 /iot-03/status fallback (v2.0 shadow/properties not authorized on this project).".to_string());
                    parse_v2_shadow_properties_detailed(arr)
                }
                Err(_) => {
                    notes.push(format!("shadow/properties unavailable: {v2_err}"));
                    Vec::new()
                }
            }
        }
    };

    // 2. Device Operation & Telemetry Logs (query_type=1 -> Free Tier, up to 5 pages / 500 items;
    //    auto-falls back to v1.0 /iot-03/devices/{id}/logs if v2.0 space permission is denied)
    let mut op_logs = Vec::new();
    let mut row_key = String::new();
    let mut use_v1_logs = false;
    for page in 0..5 {
        let base = if use_v1_logs {
            format!("/v1.0/iot-03/devices/{dev_enc}/logs")
        } else {
            format!("/v2.0/cloud/thing/{dev_enc}/logs")
        };
        let mut path = format!(
            "{base}?end_time={end_ms}&query_type=1&size=100&start_time={start_ms}&type=1,2,4,5,6,7,8,9,10"
        );
        if !row_key.is_empty() {
            path.push_str(&format!("&start_row_key={}", url_encode_segment(&row_key)));
        }
        let call_res = match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &path, "") {
            Ok(r) => Ok(r),
            Err(e) if page == 0 && !use_v1_logs => {
                use_v1_logs = true;
                let v1_path = format!(
                    "/v1.0/iot-03/devices/{dev_enc}/logs?end_time={end_ms}&query_type=1&size=100&start_time={start_ms}&type=1,2,4,5,6,7,8,9,10"
                );
                tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &v1_path, "")
                    .map_err(|_| e)
            }
            Err(e) => Err(e),
        };
        match call_res {
            Ok(resp) => {
                let logs_arr = resp["result"]["logs"]
                    .as_array()
                    .or_else(|| resp["result"].as_array())
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let parsed = parse_log_items(logs_arr, 0);
                let count = parsed.len();
                op_logs.extend(parsed);
                let has_more = resp["result"]["has_more"].as_bool().unwrap_or(false);
                let next_key = resp["result"]["next_row_key"]
                    .as_str()
                    .or_else(|| resp["result"]["last_row_key"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !has_more || count == 0 || next_key.is_empty() || next_key == row_key {
                    break;
                }
                row_key = next_key;
            }
            Err(e) => {
                if page == 0 {
                    notes.push(format!("logs unavailable: {e}"));
                }
                break;
            }
        }
    }

    // 3. Status Reporting Logs for power DP (high-precision uptime timeline, up to 5 pages;
    //    auto-falls back to v1.0 /iot-03/devices/{id}/report-logs)
    let pwr_code = if prof.code_power.trim().is_empty() {
        "switch_led"
    } else {
        prof.code_power.trim()
    };
    let mut power_report_logs = Vec::new();
    let mut rpt_key = String::new();
    let mut use_v1_rpt = false;
    for page in 0..5 {
        let base = if use_v1_rpt {
            format!("/v1.0/iot-03/devices/{dev_enc}/report-logs")
        } else {
            format!("/v2.0/cloud/thing/{dev_enc}/report-logs")
        };
        let mut path = format!(
            "{base}?codes={}&end_time={end_ms}&size=100&start_time={start_ms}",
            url_encode_segment(pwr_code)
        );
        if !rpt_key.is_empty() {
            path.push_str(&format!("&last_row_key={}", url_encode_segment(&rpt_key)));
        }
        let call_res = match tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &path, "") {
            Ok(r) => Ok(r),
            Err(e) if page == 0 && !use_v1_rpt => {
                use_v1_rpt = true;
                let v1_path = format!(
                    "/v1.0/iot-03/devices/{dev_enc}/report-logs?codes={}&end_time={end_ms}&size=100&start_time={start_ms}",
                    url_encode_segment(pwr_code)
                );
                tuya_signed_call_mut(region, acc_id, acc_sec, &mut token, "GET", &v1_path, "")
                    .map_err(|_| e)
            }
            Err(e) => Err(e),
        };
        match call_res {
            Ok(resp) => {
                let logs_arr = resp["result"]["logs"]
                    .as_array()
                    .or_else(|| resp["result"].as_array())
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let parsed = parse_log_items(logs_arr, 7);
                let count = parsed.len();
                power_report_logs.extend(parsed);
                let has_more = resp["result"]["has_more"].as_bool().unwrap_or(false);
                let next_key = resp["result"]["last_row_key"]
                    .as_str()
                    .or_else(|| resp["result"]["next_row_key"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !has_more || count == 0 || next_key.is_empty() || next_key == rpt_key {
                    break;
                }
                rpt_key = next_key;
            }
            Err(e) => {
                if page == 0 {
                    notes.push(format!("report-logs fallback to op-logs/shadow: {e}"));
                }
                break;
            }
        }
    }

    if shadow_properties.is_empty() && op_logs.is_empty() && power_report_logs.is_empty() && !notes.is_empty() {
        return Err(format!(
            "No insights data returned from Tuya Cloud ({}).",
            notes.join("; ")
        ));
    }

    Ok(analyze_bulb_insights(
        dev_id,
        (start_ms, end_ms),
        prof,
        &shadow_properties,
        &op_logs,
        &power_report_logs,
        notes,
    ))
}

// =========================================================================
// 6. COMPLETE DEVICE TECHNICAL INFO (LAN + ARP + CLOUD QR + TUYA DEV)
// =========================================================================

/// Unified technical profile of a bulb combining local LAN/ARP + Cloud QR + Tuya Developer data.
/// Never exposes plaintext `local_key` or cloud credentials.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeviceFullInfo {
    pub name: String,
    pub device_id: String,
    pub uuid: String,
    pub model: String,
    pub product_name: String,
    pub product_key: String,
    pub category: String,
    pub lan_ip_port: String,
    pub protocol_version: String,
    pub wifi_mac: String,
    pub ble_mac: String,
    pub wan_ip: String,
    pub time_zone: String,
    pub local_time_zone: String,
    pub local_utc_offset: String,
    pub cloud_region: String,
    pub cloud_endpoint: String,
    pub cloud_sources: Vec<String>,
    pub local_key_configured: bool,
    pub online: Option<bool>,
    pub rssi_dbm: Option<i32>,
    pub rssi_quality: String,
    pub firmware_version: String,
    pub active_time_secs: Option<u64>,
    pub update_time_secs: Option<u64>,
    pub rated_watts: f64,
    pub standby_watts: f64,
    pub hardware_power_sensor: bool,
    pub dp_profile_summary: String,
    pub notes: Vec<String>,
}

fn extract_str_any(obj: &Value, keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Some(s) = obj.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    None
}

fn extract_u64_any(obj: &Value, keys: &[&str]) -> Option<u64> {
    for &k in keys {
        if let Some(n) = obj
            .get(k)
            .and_then(|v| v.as_u64().or_else(|| v.as_i64().and_then(|x| u64::try_from(x).ok())))
            .filter(|&v| v > 0)
        {
            return Some(n);
        }
    }
    None
}

fn rssi_quality_for(rssi: Option<i32>) -> String {
    match rssi {
        Some(v) => classify_wifi_rssi(v as f64).to_string(),
        None => "Unknown".to_string(),
    }
}

/// Builds a baseline `DeviceFullInfo` immediately from saved config + Windows ARP table (zero network wait).
pub fn build_local_device_info(cfg: &crate::config::AppConfig, bulb: &crate::config::BulbEntry) -> DeviceFullInfo {
    let mut wifi_mac = bulb.wifi_mac.trim().to_string();
    if wifi_mac.is_empty() && !bulb.ip.trim().is_empty() {
        if let Some(arp_mac) = crate::tuya_lan::lookup_arp_mac_for_ip(&bulb.ip) {
            wifi_mac = arp_mac;
        }
    }
    DeviceFullInfo {
        name: bulb.name.clone(),
        device_id: bulb.device_id.clone(),
        uuid: bulb.uuid.clone(),
        model: bulb.profile.model_display(),
        product_name: bulb.profile.product_name.clone(),
        product_key: bulb.profile.product_key.clone(),
        category: bulb.profile.category.clone(),
        lan_ip_port: crate::config::format_ip_port(&bulb.ip, bulb.lan_port),
        protocol_version: bulb.protocol_version.clone(),
        wifi_mac,
        ble_mac: bulb.ble_mac.clone(),
        wan_ip: bulb.cloud_wan_ip.clone(),
        time_zone: bulb.cloud_time_zone.clone(),
        local_time_zone: crate::util::local_timezone_id(),
        local_utc_offset: crate::util::local_utc_offset_label(),
        cloud_region: cfg.cloud_region.clone(),
        cloud_endpoint: crate::tuya_cloud::region_host(&cfg.cloud_region),
        cloud_sources: bulb.cloud_sources.clone(),
        local_key_configured: bulb.local_key.len() == 16,
        online: None,
        rssi_dbm: bulb.last_rssi_dbm,
        rssi_quality: rssi_quality_for(bulb.last_rssi_dbm),
        firmware_version: bulb.firmware_version.clone(),
        active_time_secs: None,
        update_time_secs: None,
        rated_watts: bulb.rated_watts,
        standby_watts: bulb.standby_watts,
        hardware_power_sensor: false,
        dp_profile_summary: bulb.profile.summary(),
        notes: Vec::new(),
    }
}

/// Live-refreshes `DeviceFullInfo` across Windows ARP, Cloud QR (`devices/detail`), and Tuya Developer
/// (`/v2.0/cloud/thing/{id}`, `factory-infos`, `firmware`, and `logs?type=8` Wi-Fi RSSI).
pub fn refresh_device_full_info(
    cfg: &crate::config::AppConfig,
    bulb: &crate::config::BulbEntry,
    qr_session: Option<&mut crate::tuya_sharing::QrSession>,
) -> DeviceFullInfo {
    let mut info = build_local_device_info(cfg, bulb);
    let dev_id = bulb.device_id.trim();
    if dev_id.is_empty() {
        info.notes.push("No Device ID set — showing local LAN/ARP details only.".to_string());
        return info;
    }

    // 1. Cloud QR detail (works seamlessly for Smart Life / Tuya Smart accounts)
    if let Some(sess) = qr_session {
        match crate::tuya_sharing::fetch_qr_device_detail_raw(sess, dev_id) {
            Ok(detail) => {
                if let Some(wan) = extract_str_any(&detail, &["ip"]) {
                    info.wan_ip = wan;
                }
                if let Some(tz) = extract_str_any(&detail, &["time_zone", "timeZone"]) {
                    info.time_zone = tz;
                }
                if let Some(m) = extract_str_any(&detail, &["model"]) {
                    info.model = m;
                }
                if let Some(pn) = extract_str_any(&detail, &["product_name", "productName"]) {
                    info.product_name = pn;
                }
                if let Some(pk) = extract_str_any(&detail, &["product_id", "productId", "product_key"]) {
                    info.product_key = pk;
                }
                if let Some(cat) = extract_str_any(&detail, &["category"]) {
                    info.category = cat;
                }
                if info.uuid.is_empty() {
                    if let Some(u) = extract_str_any(&detail, &["uuid"]) {
                        info.uuid = u;
                    }
                }
                info.online = detail
                    .get("online")
                    .or_else(|| detail.get("is_online"))
                    .or_else(|| detail.get("isOnline"))
                    .and_then(parse_bool_loose)
                    .or(info.online);
                info.active_time_secs = extract_u64_any(&detail, &["active_time", "activeTime"]).or(info.active_time_secs);
                info.update_time_secs = extract_u64_any(&detail, &["update_time", "updateTime"]).or(info.update_time_secs);
                if let Some(arr) = detail.get("status").and_then(|v| v.as_array()) {
                    if arr.iter().any(|it| {
                        it.get("code")
                            .and_then(|c| c.as_str())
                            .is_some_and(|c| matches!(c, "cur_power" | "power" | "active_power"))
                    }) {
                        info.hardware_power_sensor = true;
                    }
                }
                info.notes.push("Refreshed live metadata from Cloud QR (Smart Life).".to_string());
            }
            Err(e) => {
                info.notes.push(format!("Cloud QR detail skipped: {e}"));
            }
        }
    }

    // 2. Tuya Developer OpenAPI v2.0 (detail + factory MAC + firmware + Wi-Fi RSSI log)
    if cfg.has_cloud_credentials() {
        let reg = cfg.cloud_region.as_str();
        let aid = cfg.cloud_access_id.trim();
        let asec = cfg.cloud_access_secret.trim();
        let dev_enc = url_encode_segment(dev_id);
        if let Ok((mut token, _)) = get_access_token(reg, aid, asec) {
            // 2a. Thing detail
            let det_res = tuya_signed_call_mut(
                reg,
                aid,
                asec,
                &mut token,
                "GET",
                &format!("/v2.0/cloud/thing/{dev_enc}"),
                "",
            )
            .or_else(|_| {
                tuya_signed_call_mut(
                    reg,
                    aid,
                    asec,
                    &mut token,
                    "GET",
                    &format!("/v1.0/devices/{dev_enc}"),
                    "",
                )
            });
            if let Ok(resp) = det_res {
                let d = &resp["result"];
                if let Some(wan) = extract_str_any(d, &["ip"]) {
                    info.wan_ip = wan;
                }
                if let Some(tz) = extract_str_any(d, &["time_zone", "timeZone"]) {
                    info.time_zone = tz;
                }
                if let Some(m) = extract_str_any(d, &["model"]) {
                    info.model = m;
                }
                if let Some(pn) = extract_str_any(d, &["product_name", "productName"]) {
                    info.product_name = pn;
                }
                if let Some(pk) = extract_str_any(d, &["product_id", "product_key"]) {
                    info.product_key = pk;
                }
                if let Some(cat) = extract_str_any(d, &["category"]) {
                    info.category = cat;
                }
                if info.uuid.is_empty() {
                    if let Some(u) = extract_str_any(d, &["uuid"]) {
                        info.uuid = u;
                    }
                }
                info.online = d
                    .get("is_online")
                    .or_else(|| d.get("online"))
                    .and_then(parse_bool_loose)
                    .or(info.online);
                info.active_time_secs = extract_u64_any(d, &["active_time", "activeTime"]).or(info.active_time_secs);
                info.update_time_secs = extract_u64_any(d, &["update_time", "updateTime"]).or(info.update_time_secs);
                info.notes.push("Refreshed live metadata from Tuya Developer v2.0.".to_string());
            }

            // 2b. Hardware Wi-Fi MAC via factory-infos (if still missing)
            if info.wifi_mac.is_empty() {
                let ids = vec![dev_id.to_string()];
                let mac_map = crate::tuya_cloud::fetch_cloud_factory_infos(reg, aid, asec, &ids);
                if let Some(mac) = mac_map.get(&dev_id.to_ascii_lowercase()) {
                    info.wifi_mac = mac.clone();
                }
            }

            // 2c. Firmware version summary
            if let Ok(fw_list) = crate::tuya_cloud::check_firmware_updates(reg, aid, asec, dev_id) {
                if !fw_list.is_empty() {
                    let summary = fw_list
                        .iter()
                        .map(|f| format!("{} v{}", f.type_desc, f.current_version))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    if !summary.is_empty() {
                        info.firmware_version = summary;
                    }
                }
            }

            // 2d. Latest Wi-Fi RSSI signal strength (type=8 over last 7 days, free query_type=1)
            let end_ms = now_ms_u64();
            let start_ms = end_ms.saturating_sub(168 * 3_600_000);
            let rssi_path = format!(
                "/v2.0/cloud/thing/{dev_enc}/logs?end_time={end_ms}&query_type=1&size=20&start_time={start_ms}&type=8"
            );
            if let Ok(resp) = tuya_signed_call_mut(reg, aid, asec, &mut token, "GET", &rssi_path, "") {
                let logs_arr = resp["result"]["logs"]
                    .as_array()
                    .or_else(|| resp["result"].as_array())
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let parsed = parse_log_items(logs_arr, 8);
                if let Some(latest) = parsed
                    .iter()
                    .filter_map(|e| parse_rssi_dbm(&e.value).map(|v| (e.event_time_ms, v)))
                    .max_by_key(|(ts, _)| *ts)
                    .map(|(_, v)| v)
                {
                    info.rssi_dbm = Some(latest);
                    info.rssi_quality = rssi_quality_for(Some(latest));
                }
            }
        }
    }

    // Auto-detect rated wattage from product_name / model / bulb name when still at default 9.0W
    if (info.rated_watts - crate::config::default_rated_watts()).abs() < 0.05 {
        for cand in [&info.product_name, &info.model, &info.name] {
            if let Some(w) = crate::energy::infer_rated_watts_from_text(cand) {
                if (w - info.rated_watts).abs() >= 0.1 {
                    info.rated_watts = w;
                    info.notes.push(format!(
                        "Auto-detected rated wattage {w:.1}W from product metadata ('{cand}')."
                    ));
                }
                break;
            }
        }
    }

    info
}

/// Power ON/OFF transition timeline fetched from Tuya Cloud for 7-day energy ledger backfill.
#[derive(Clone, Debug)]
pub struct CloudPowerTimeline {
    pub window_start_ms: u64,
    pub window_end_ms: u64,
    pub transitions: Vec<(u64, bool)>,
    pub current_power: Option<bool>,
}

/// Fetches up to 7 days (`hours = 1..=168`) of power ON/OFF transitions from Tuya Developer OpenAPI
/// (`report-logs` with fallback to `logs` + `shadow/properties`) for energy ledger backfill.
pub fn query_cloud_power_timeline(
    region: &str,
    access_id: &str,
    access_secret: &str,
    device_id: &str,
    prof: &DeviceProfile,
    hours: u32,
) -> Result<CloudPowerTimeline, String> {
    let rep = query_cloud_bulb_insights(region, access_id, access_secret, device_id, prof, hours)?;
    let mut transitions = rep.power_transitions;
    if transitions.is_empty() {
        if let (Some(ts), Some(pwr)) = (rep.uptime.last_power_change_ms, rep.uptime.current_power) {
            if ts >= rep.window_start_ms && ts <= rep.window_end_ms {
                transitions.push((ts, pwr));
            }
        }
    }
    Ok(CloudPowerTimeline {
        window_start_ms: rep.window_start_ms,
        window_end_ms: rep.window_end_ms,
        transitions,
        current_power: rep.uptime.current_power,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_desired_properties_body_double_serializes_json_string() {
        let prof = DeviceProfile::default();
        let mut dps = Map::new();
        dps.insert("20".to_string(), Value::Bool(true));
        dps.insert("22".to_string(), json!(250));
        let (body, inner_json, ttl) = build_desired_properties_body(&dps, &prof, 999_999).unwrap();
        assert_eq!(ttl, 604_800); // clamped to 7 days max
        let outer: Value = serde_json::from_str(&body).unwrap();
        assert!(outer["properties"].is_string(), "properties MUST be a JSON string per Tuya v2.0 spec");
        assert_eq!(outer["duration"], json!(604_800));
        assert_eq!(outer["properties"].as_str().unwrap(), inner_json);
        let inner: Value = serde_json::from_str(&inner_json).unwrap();
        assert_eq!(inner["switch_led"], Value::Bool(true));
        assert_eq!(inner["bright_value_v2"], json!(250));

        // Lower bound clamp to 60s
        let (_, _, min_ttl) = build_desired_properties_body(&dps, &prof, 5).unwrap();
        assert_eq!(min_ttl, 60);
    }

    #[test]
    fn test_shadow_detailed_timestamps_and_anti_stale_freshness() {
        let raw = vec![
            json!({ "code": "switch_led", "dp_id": 20, "value": true, "time": 1_750_000_000_000u64 }),
            json!({ "code": "bright_value_v2", "dp_id": 22, "value": 800, "time": 1_750_000_050_000u64, "custom_name": "Main" }),
        ];
        let parsed = parse_v2_shadow_properties_detailed(&raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].dp_id.as_deref(), Some("20"));
        assert_eq!(parsed[1].time_ms, Some(1_750_000_050_000u64));
        assert_eq!(parsed[1].custom_name, "Main");
        assert_eq!(shadow_latest_time_ms(&raw), Some(1_750_000_050_000u64));

        assert!(is_shadow_update_fresh(None, Some(100)));
        assert!(is_shadow_update_fresh(Some(100), Some(100)));
        assert!(is_shadow_update_fresh(Some(100), Some(150)));
        assert!(!is_shadow_update_fresh(Some(200), Some(150)));
    }

    #[test]
    fn test_freeze_status_response_parsing() {
        let r1 = json!({ "success": true, "result": { "state": 1, "online": true } });
        let f1 = parse_freeze_status_response("dev1", "/v1.0/iot-03/devices/dev1/freeze-state", &r1);
        assert_eq!(f1.frozen, Some(true));
        assert_eq!(f1.online, Some(true));
        assert_eq!(f1.raw_state, Some(1));

        let r2 = json!({ "success": true, "result": 0 });
        let f2 = parse_freeze_status_response("dev1", "/v1.0/iot-03/devices/dev1/freeze-state", &r2);
        assert_eq!(f2.frozen, Some(false));
        assert_eq!(f2.raw_state, Some(0));
    }

    #[test]
    fn test_analyze_bulb_insights_rssi_uptime_and_hidden_dps() {
        let prof = DeviceProfile::default();
        let t0 = 1_750_000_000_000u64;
        let hour = 3_600_000u64;
        let end = t0 + 4 * hour; // 4-hour window

        let shadow = vec![
            CloudShadowProperty {
                code: "switch_led".to_string(),
                dp_id: Some("20".to_string()),
                value: Value::Bool(false),
                time_ms: Some(t0 + 3 * hour),
                custom_name: String::new(),
            },
            CloudShadowProperty {
                code: "power_memory".to_string(),
                dp_id: Some("33".to_string()),
                value: Value::String("000203e8".to_string()),
                time_ms: Some(t0 + hour),
                custom_name: String::new(),
            },
        ];

        let op_logs = vec![
            CloudLogEvent {
                event_time_ms: t0 + 10_000,
                event_type: 8,
                event_label: "wifi_rssi".to_string(),
                code: String::new(),
                value: Value::String("-52".to_string()),
            },
            CloudLogEvent {
                event_time_ms: t0 + 20_000,
                event_type: 8,
                event_label: "wifi_rssi".to_string(),
                code: String::new(),
                value: json!({ "rssi": -64 }),
            },
            CloudLogEvent {
                event_time_ms: t0 + 30_000,
                event_type: 9,
                event_label: "restart".to_string(),
                code: String::new(),
                value: Value::Null,
            },
            CloudLogEvent {
                event_time_ms: t0 + 40_000,
                event_type: 5,
                event_label: "cloud_cmd".to_string(),
                code: "switch_led".to_string(),
                value: Value::String("true".to_string()),
            },
            CloudLogEvent {
                event_time_ms: t0 + 50_000,
                event_type: 7,
                event_label: "dp_report".to_string(),
                code: "rhythm_mode".to_string(),
                value: Value::String("evening".to_string()),
            },
        ];

        // Turned ON at t0 + 1h, turned OFF at t0 + 3h => ON for exactly 2h out of 4h = 50.0%
        let report_logs = vec![
            CloudLogEvent {
                event_time_ms: t0 + hour,
                event_type: 7,
                event_label: "dp_report".to_string(),
                code: "switch_led".to_string(),
                value: Value::String("true".to_string()),
            },
            CloudLogEvent {
                event_time_ms: t0 + 3 * hour,
                event_type: 7,
                event_label: "dp_report".to_string(),
                code: "switch_led".to_string(),
                value: Value::String("false".to_string()),
            },
        ];

        let report = analyze_bulb_insights(
            "dev_test",
            (t0, end),
            &prof,
            &shadow,
            &op_logs,
            &report_logs,
            vec![],
        );

        assert_eq!(report.wifi_health.samples, 2);
        assert_eq!(report.wifi_health.latest_rssi_dbm, Some(-64));
        assert_eq!(report.wifi_health.avg_rssi_dbm, Some(-58.0));
        assert_eq!(report.wifi_health.quality, "Good");

        assert_eq!(report.stability.restart_events, 1);
        assert_eq!(report.stability.suspected_power_outages, 1);
        assert_eq!(report.stability.cloud_command_events, 1);

        assert_eq!(report.uptime.on_ms, 2 * hour);
        assert_eq!(report.uptime.off_ms, 2 * hour);
        assert_eq!(report.uptime.on_pct, 50.0);
        assert_eq!(report.uptime.on_cycles, 1);
        assert_eq!(report.uptime.off_cycles, 1);
        assert_eq!(report.uptime.data_source, "report-logs");

        // Discovered BOTH hidden DPs (power_memory from shadow + rhythm_mode from logs)
        assert_eq!(report.hidden_dps.len(), 2);
        assert!(report.hidden_dps.iter().any(|h| h.code == "power_memory" && h.dp_id.as_deref() == Some("33")));
        assert!(report.hidden_dps.iter().any(|h| h.code == "rhythm_mode" && h.source == "logs"));
    }
}
