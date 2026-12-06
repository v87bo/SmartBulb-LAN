mod dpapi;
mod lighting;
mod profile;
mod storage;

pub use dpapi::{dpapi_protect_secret, dpapi_unprotect_secret};
pub use lighting::*;
pub use profile::DeviceProfile;
pub use storage::*;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use zeroize::Zeroize;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BulbEntry {
    #[serde(default = "default_device_name")]
    pub name: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub local_key: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub ble_mac: String,
    #[serde(default = "default_protocol_version")]
    pub protocol_version: String,
    #[serde(default = "default_dp_profile")]
    pub dp_profile: String,
    #[serde(default)]
    pub profile: DeviceProfile,
    #[serde(default)]
    pub profile_device_id: String,
    /// Discovered or configured local LAN TCP port (standard Tuya LAN port is 6668).
    #[serde(default = "default_lan_port")]
    pub lan_port: u16,
    /// Normalized hardware Wi-Fi MAC address (`AA:BB:CC:DD:EE:FF`) obtained from Tuya Developer
    /// `factory-infos` or Layer-2 Windows ARP (`SendARP`), enabling firewall-proof IP resolution!
    #[serde(default)]
    pub wifi_mac: String,
    /// Confirmed Cloud sources that own this bulb ("qr", "dev") — populated automatically
    /// on Cloud QR / Tuya Dev fetch, pairing, or successful read/command.
    #[serde(default)]
    pub cloud_sources: Vec<String>,
    /// Optional per-bulb transport override used in Group Control ("", "lan", "qr", "dev", "ble").
    /// Empty string = disabled (follows the Group's selected `Via:`).
    #[serde(default)]
    pub group_via_override: String,
    /// Rated full-white LED power consumption in Watts (used for calibrated energy estimation when the
    /// bulb has no hardware wattmeter DP; default 9.0W, user-editable per bulb).
    #[serde(default = "default_rated_watts")]
    pub rated_watts: f64,
    /// Wi-Fi idle / soft-OFF standby consumption in Watts (default 0.5W, user-editable per bulb).
    #[serde(default = "default_standby_watts")]
    pub standby_watts: f64,
    /// Last observed Wi-Fi RSSI signal strength in dBm (e.g. -58), cached from Tuya Cloud telemetry.
    #[serde(default)]
    pub last_rssi_dbm: Option<i32>,
    /// Cloud-reported device time zone (e.g. `"-03:00"` or `"America/Sao_Paulo"`).
    #[serde(default)]
    pub cloud_time_zone: String,
    /// Cloud-reported public/WAN IP of the router hosting this bulb.
    #[serde(default)]
    pub cloud_wan_ip: String,
    /// Last queried firmware version summary (e.g. `"Main 1.2.4"`).
    #[serde(default)]
    pub firmware_version: String,
    #[serde(skip)]
    #[doc(hidden)]
    pub preserved_local_key_dpapi: String,
}

pub fn default_lan_port() -> u16 {
    6668
}

pub fn default_rated_watts() -> f64 {
    9.0
}

pub fn default_standby_watts() -> f64 {
    0.5
}

pub fn default_energy_tariff_brl() -> f64 {
    0.85
}

/// Parse an IP string that may optionally include `:port` (e.g. `"192.168.1.50:6668"` or `"192.168.1.50"`).
pub fn parse_ip_and_port(raw: &str, fallback_port: u16) -> (String, u16) {
    let t = raw.trim();
    let def_port = if fallback_port == 0 { default_lan_port() } else { fallback_port };
    if let Some((host, port_s)) = t.rsplit_once(':') {
        if !host.contains(':') {
            if let Ok(p) = port_s.trim().parse::<u16>() {
                if p > 0 {
                    return (host.trim().to_string(), p);
                }
            }
        }
    }
    (t.to_string(), def_port)
}

/// Format an IP + Port pair cleanly (e.g. `"192.168.1.50:6668"`). Returns `""` if IP is empty.
pub fn format_ip_port(raw_ip: &str, port: u16) -> String {
    let (host, eff_port) = parse_ip_and_port(raw_ip, port);
    if host.is_empty() {
        String::new()
    } else {
        format!("{host}:{eff_port}")
    }
}

/// Normalize any 12-hex MAC representation (`aabbccddeeff`, `AA-BB-...`, `AA:BB:...`) into `"AA:BB:CC:DD:EE:FF"`.
pub fn normalize_mac(raw: &str) -> String {
    let hex: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex.len() != 12 {
        return String::new();
    }
    format!(
        "{}:{}:{}:{}:{}:{}",
        &hex[0..2],
        &hex[2..4],
        &hex[4..6],
        &hex[6..8],
        &hex[8..10],
        &hex[10..12]
    )
}

fn mac_to_bytes6(mac: &str) -> Option<[u8; 6]> {
    let norm = normalize_mac(mac);
    if norm.len() != 17 {
        return None;
    }
    let mut out = [0u8; 6];
    for (i, part) in norm.split(':').enumerate() {
        out[i] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(out)
}

/// Match a Layer-2 ARP MAC against a known Cloud `wifi_mac` (exact) or `ble_mac` (same 5-byte prefix
/// and last-octet offset within `±2`, matching Beken `-1`, ESP32 `+1/+2`, RTL8720 `0/+1` combo chips).
pub fn mac_matches_exact_or_ble_neighbor(arp_mac: &str, known_mac: &str, allow_ble_offset: bool) -> bool {
    let (Some(a), Some(b)) = (mac_to_bytes6(arp_mac), mac_to_bytes6(known_mac)) else {
        return false;
    };
    if a == b {
        return true;
    }
    if allow_ble_offset && a[..5] == b[..5] {
        let diff = (a[5] as i16 - b[5] as i16).abs();
        return diff <= 2;
    }
    false
}

impl Default for BulbEntry {
    fn default() -> Self {
        Self {
            name: default_device_name(),
            ip: String::new(),
            device_id: String::new(),
            local_key: String::new(),
            uuid: String::new(),
            ble_mac: String::new(),
            protocol_version: default_protocol_version(),
            dp_profile: default_dp_profile(),
            profile: DeviceProfile::default(),
            profile_device_id: String::new(),
            lan_port: default_lan_port(),
            wifi_mac: String::new(),
            cloud_sources: Vec::new(),
            group_via_override: String::new(),
            rated_watts: default_rated_watts(),
            standby_watts: default_standby_watts(),
            last_rssi_dbm: None,
            cloud_time_zone: String::new(),
            cloud_wan_ip: String::new(),
            firmware_version: String::new(),
            preserved_local_key_dpapi: String::new(),
        }
    }
}

impl fmt::Debug for BulbEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BulbEntry")
            .field("name", &self.name)
            .field("ip", &self.ip)
            .field("lan_port", &self.lan_port)
            .field("wifi_mac", &self.wifi_mac)
            .field("device_id", &self.device_id)
            .field("local_key", &redact_field(&self.local_key))
            .field("uuid", &self.uuid)
            .field("ble_mac", &self.ble_mac)
            .field("protocol_version", &self.protocol_version)
            .field("dp_profile", &self.dp_profile)
            .field("profile", &self.profile)
            .field("profile_device_id", &self.profile_device_id)
            .field("cloud_sources", &self.cloud_sources)
            .field("group_via_override", &self.group_via_override)
            .finish()
    }
}

impl BulbEntry {
    pub fn zeroize_secrets(&mut self) {
        self.local_key.zeroize();
        self.preserved_local_key_dpapi.zeroize();
    }

    pub fn is_blank(&self) -> bool {
        self.device_id.trim().is_empty()
            && self.ip.trim().is_empty()
            && self.local_key.is_empty()
            && self.ble_mac.trim().is_empty()
    }

    pub fn normalize_via_override(raw: &str) -> String {
        match raw.trim().to_ascii_lowercase().as_str() {
            "lan" => "lan".to_string(),
            "qr" => "qr".to_string(),
            "dev" => "dev".to_string(),
            "ble" => "ble".to_string(),
            _ => String::new(),
        }
    }

    pub fn mark_cloud_source(&mut self, src: &str) {
        let norm = match src.trim().to_ascii_lowercase().as_str() {
            "qr" => "qr",
            "dev" => "dev",
            _ => return,
        };
        if !self.cloud_sources.iter().any(|s| s == norm) {
            self.cloud_sources.push(norm.to_string());
        }
    }

    pub fn remove_cloud_source(&mut self, src: &str) {
        let norm = src.trim().to_ascii_lowercase();
        self.cloud_sources.retain(|s| s != &norm);
    }

    pub fn supports_lan(&self) -> bool {
        !self.ip.trim().is_empty() && !self.device_id.trim().is_empty() && self.local_key.len() == 16
    }

    pub fn supports_ble(&self) -> bool {
        !self.ble_mac.trim().is_empty() && !self.device_id.trim().is_empty() && self.local_key.len() >= 6
    }

    pub fn supports_cloud_source(&self, src: &str, source_synced: bool) -> bool {
        if self.device_id.trim().is_empty() {
            return false;
        }
        let norm = src.trim().to_ascii_lowercase();
        if !self.cloud_sources.is_empty() {
            return self.cloud_sources.iter().any(|s| s == &norm);
        }
        if source_synced {
            return false;
        }
        // Backward compatibility for legacy configs before their first authoritative fetch
        match self.profile.schema_source.as_str() {
            "qr" => norm == "qr",
            "dev" => norm == "dev",
            "cloud" => true,
            "lan" | "ble" => false,
            _ => !self.supports_lan() && !self.supports_ble(),
        }
    }

    pub fn effective_group_via(&self, group_via: &str) -> String {
        let ov = Self::normalize_via_override(&self.group_via_override);
        if !ov.is_empty() {
            ov
        } else {
            group_via.to_string()
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_device_name")]
    pub device_name: String,
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub local_key: String,
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub ble_mac: String,
    #[serde(default = "default_protocol_version")]
    pub protocol_version: String, // "auto", "3.3", "3.4", "3.5"
    #[serde(default = "default_transport")]
    pub transport: String,        // Control & Read State transport: "auto", "lan", "qr", "dev", or "ble"
    #[serde(default = "default_sync_transport")]
    pub sync_transport: String,   // Specs Sync transport: "auto", "lan", "qr", "dev", or "ble"
    #[serde(default)]
    pub wifi_ssid: String,
    #[serde(default)]
    pub wifi_password: String,
    #[serde(default)]
    pub wifi_token: String,
    #[serde(default)]
    pub wifi_token_ts: u64,
    #[serde(default = "default_cloud_region")]
    pub cloud_region: String,     // "us", "eu", "cn", "in"
    #[serde(default)]
    pub cloud_access_id: String,
    #[serde(default)]
    pub cloud_access_secret: String,
    #[serde(default)]
    pub cloud_uid: String,
    #[serde(default)]
    pub qr_client_id: String,     // Optional BYOC tuya-device-sharing-sdk Client ID (empty by default!)
    #[serde(default)]
    pub qr_schema: String,        // Optional BYOC tuya-device-sharing-sdk Schema (empty by default!)
    #[serde(default)]
    pub qr_user_code: String,
    #[serde(default = "default_qr_scheme")]
    pub qr_app_scheme: String,    // "smartlife" or "tuyaSmart"
    #[serde(default)]
    pub qr_endpoint: String,
    #[serde(default)]
    pub qr_terminal_id: String,
    #[serde(default)]
    pub qr_uid: String,
    #[serde(default)]
    pub qr_access_token: String,
    #[serde(default)]
    pub qr_refresh_token: String,
    #[serde(default)]
    pub qr_expire_ms: u64,
    #[serde(default = "default_dp_profile")]
    pub dp_profile: String,       // "v2" (20..26) or "v1" (1..7)
    #[serde(default)]
    pub profile: DeviceProfile,
    #[serde(default)]
    pub profile_device_id: String,
    #[serde(default = "default_custom_colors")]
    pub custom_colors: Vec<String>,
    /// Multi-bulb saved device list (100% backward compatible: top-level fields mirror `bulbs[active_bulb_index]`).
    #[serde(default)]
    pub bulbs: Vec<BulbEntry>,
    #[serde(default)]
    pub active_bulb_index: usize,
    #[serde(default)]
    pub control_all_bulbs: bool,
    /// Whether the bottom Activity Log panel is expanded in the GUI (auto-saved).
    #[serde(default = "default_show_log")]
    pub show_log: bool,
    /// Whether silent background Live Sync (LAN real-time push + gentle Cloud sync) is active (auto-saved).
    #[serde(default = "default_live_sync")]
    pub live_sync: bool,
    /// Tracks which Cloud sources ("qr", "dev") have completed an authoritative device list sync,
    /// so bulbs absent from that account are accurately filtered out under that Via.
    #[serde(default)]
    pub cloud_sources_synced: Vec<String>,
    /// Electricity tariff per kWh used by Energy Monitor cost calculations (default 0.85/kWh).
    #[serde(default = "default_energy_tariff_brl", alias = "energy_tariff")]
    pub energy_tariff_brl: f64,
    /// Display currency symbol for Energy Monitor & CLI cost output (`"$"`, `"R$"`, `"€"`, `"£"`, etc.).
    #[serde(default = "default_energy_currency")]
    pub energy_currency: String,
    /// Whether live energy consumption monitoring & disk ledger recording (`smartbulb_energy.json`) is enabled (auto-saved).
    #[serde(default = "default_energy_monitoring")]
    pub energy_monitoring: bool,
    /// GUI visual theme: `"dark"` (default) or `"light"` (auto-saved).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Display language preference: `"auto"` (OS default), `"en"`, or `"pt-br"` (auto-saved).
    #[serde(default = "default_language")]
    pub language: String,
    /// Opt-in Windows global hotkeys (`Ctrl+Alt+L` toggle power, `Ctrl+Alt+Up/Down` brightness; OFF by default).
    #[serde(default)]
    pub global_hotkeys: bool,
    /// Optional open HTTP/2 SSE (`text/event-stream`) push URL (`https://...`) for zero-MQTT
    /// port-443 real-time event streaming (empty by default).
    #[serde(default)]
    pub cloud_sse_url: String,
    /// Preserves raw `"dpapi:..."` blobs that could not be decrypted on load (e.g. cross-user
    /// read or transient DPAPI failure) so autosave never silently destroys them on disk.
    #[serde(skip)]
    preserved_dpapi_blobs: HashMap<&'static str, String>,
}

fn default_device_name() -> String {
    "Smart Bulb".to_string()
}

fn default_protocol_version() -> String {
    "auto".to_string()
}

fn default_transport() -> String {
    "auto".to_string()
}

fn default_cloud_region() -> String {
    "us".to_string()
}

fn default_dp_profile() -> String {
    "v2".to_string()
}

pub fn default_show_log() -> bool {
    true
}

pub fn default_live_sync() -> bool {
    true
}

pub fn default_energy_monitoring() -> bool {
    true
}

pub fn default_energy_currency() -> String {
    "$".to_string()
}

/// Normalizes a user-supplied currency symbol/code into a concise display token (`$`, `R$`, `€`, `£`, etc.).
pub fn normalize_energy_currency(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return default_energy_currency();
    }
    match t.to_ascii_lowercase().as_str() {
        "$" | "usd" | "us$" | "dollar" | "dollars" => "$".to_string(),
        "r$" | "brl" | "real" | "reais" => "R$".to_string(),
        "€" | "eur" | "euro" | "euros" => "€".to_string(),
        "£" | "gbp" | "pound" | "pounds" => "£".to_string(),
        _ => {
            let clean: String = t.chars().filter(|c| !c.is_control()).take(5).collect();
            if clean.is_empty() {
                default_energy_currency()
            } else {
                clean
            }
        }
    }
}

pub fn default_theme() -> String {
    "dark".to_string()
}

pub fn default_language() -> String {
    "auto".to_string()
}

/// Normalizes a user/config language setting into `"auto"`, `"en"`, or `"pt-br"`.
pub fn normalize_language(raw: &str) -> &'static str {
    crate::i18n::normalize_language_pref(raw)
}

/// Normalizes any user/config theme string into `"light"` or `"dark"` (default `"dark"`).
pub fn normalize_theme(raw: &str) -> &'static str {
    if raw.trim().eq_ignore_ascii_case("light") || raw.trim().eq_ignore_ascii_case("claro") {
        "light"
    } else {
        "dark"
    }
}

fn redact_field(s: &str) -> &'static str {
    if s.is_empty() { "" } else { "***" }
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("device_name", &self.device_name)
            .field("ip", &self.ip)
            .field("device_id", &self.device_id)
            .field("local_key", &redact_field(&self.local_key))
            .field("uuid", &self.uuid)
            .field("ble_mac", &self.ble_mac)
            .field("protocol_version", &self.protocol_version)
            .field("transport", &self.transport)
            .field("sync_transport", &self.sync_transport)
            .field("wifi_ssid", &self.wifi_ssid)
            .field("wifi_password", &redact_field(&self.wifi_password))
            .field("wifi_token", &redact_field(&self.wifi_token))
            .field("wifi_token_ts", &self.wifi_token_ts)
            .field("cloud_region", &self.cloud_region)
            .field("cloud_access_id", &redact_field(&self.cloud_access_id))
            .field("cloud_access_secret", &redact_field(&self.cloud_access_secret))
            .field("cloud_uid", &redact_field(&self.cloud_uid))
            .field("qr_client_id", &redact_field(&self.qr_client_id))
            .field("qr_schema", &redact_field(&self.qr_schema))
            .field("qr_user_code", &redact_field(&self.qr_user_code))
            .field("qr_app_scheme", &self.qr_app_scheme)
            .field("qr_endpoint", &self.qr_endpoint)
            .field("qr_terminal_id", &self.qr_terminal_id)
            .field("qr_uid", &redact_field(&self.qr_uid))
            .field("qr_access_token", &redact_field(&self.qr_access_token))
            .field("qr_refresh_token", &redact_field(&self.qr_refresh_token))
            .field("qr_expire_ms", &self.qr_expire_ms)
            .field("dp_profile", &self.dp_profile)
            .field("profile", &self.profile)
            .field("profile_device_id", &self.profile_device_id)
            .field("custom_colors", &self.custom_colors)
            .field("bulbs", &self.bulbs)
            .field("active_bulb_index", &self.active_bulb_index)
            .field("control_all_bulbs", &self.control_all_bulbs)
            .field("cloud_sources_synced", &self.cloud_sources_synced)
            .field("show_log", &self.show_log)
            .field("live_sync", &self.live_sync)
            .field("energy_monitoring", &self.energy_monitoring)
            .field("theme", &self.theme)
            .field("language", &self.language)
            .field("global_hotkeys", &self.global_hotkeys)
            .finish()
    }
}

impl Drop for AppConfig {
    fn drop(&mut self) {
        self.local_key.zeroize();
        self.wifi_password.zeroize();
        self.wifi_token.zeroize();
        self.cloud_access_secret.zeroize();
        self.qr_access_token.zeroize();
        self.qr_refresh_token.zeroize();
        for b in &mut self.bulbs {
            b.zeroize_secrets();
        }
        for v in self.preserved_dpapi_blobs.values_mut() {
            v.zeroize();
        }
    }
}

pub fn default_sync_transport() -> String {
    "auto".to_string()
}

pub fn default_qr_scheme() -> String {
    "smartlife".to_string()
}

pub fn default_custom_colors() -> Vec<String> {
    vec!["#FFFFFF".to_string(); 16]
}

/// Convert saved "#RRGGBB" slots into Windows COLORREF (0x00BBGGRR) array for ChooseColorW.
pub fn parse_custom_colors_colorref(hexes: &[String]) -> [u32; 16] {
    let mut out = [0x00FF_FFFFu32; 16];
    for (i, s) in hexes.iter().take(16).enumerate() {
        let t = s.trim().trim_start_matches('#');
        if t.is_ascii() && t.len() == 6 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&t[0..2], 16),
                u8::from_str_radix(&t[2..4], 16),
                u8::from_str_radix(&t[4..6], 16),
            ) {
                out[i] = (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
            }
        }
    }
    out
}

/// Convert Windows COLORREF (0x00BBGGRR) array from ChooseColorW into readable "#RRGGBB" hex slots.
pub fn format_custom_colors_hex(colors: &[u32; 16]) -> Vec<String> {
    colors
        .iter()
        .map(|&c| {
            let r = (c & 0xFF) as u8;
            let g = ((c >> 8) & 0xFF) as u8;
            let b = ((c >> 16) & 0xFF) as u8;
            format!("#{r:02X}{g:02X}{b:02X}")
        })
        .collect()
}

/// Persist custom colors immediately to disk without clobbering unsaved form edits.
pub fn persist_custom_colors(fallback_cfg: &AppConfig, colors: &[u32; 16]) -> Result<(), String> {
    let hexes = format_custom_colors_hex(colors);
    let p = config_path();
    let mut disk_cfg = if p.exists() {
        try_load_config_from_path(&p).unwrap_or_else(|_| fallback_cfg.clone())
    } else {
        fallback_cfg.clone()
    };
    disk_cfg.custom_colors = hexes;
    save_config(&disk_cfg)
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            device_name: "Smart Bulb".to_string(),
            ip: String::new(),
            device_id: String::new(),
            local_key: String::new(),
            uuid: String::new(),
            ble_mac: String::new(),
            protocol_version: "auto".to_string(),
            transport: "auto".to_string(),
            sync_transport: default_sync_transport(),
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            wifi_token: String::new(),
            wifi_token_ts: 0,
            cloud_region: "us".to_string(),
            cloud_access_id: String::new(),
            cloud_access_secret: String::new(),
            cloud_uid: String::new(),
            qr_client_id: String::new(),
            qr_schema: String::new(),
            qr_user_code: String::new(),
            qr_app_scheme: default_qr_scheme(),
            qr_endpoint: String::new(),
            qr_terminal_id: String::new(),
            qr_uid: String::new(),
            qr_access_token: String::new(),
            qr_refresh_token: String::new(),
            qr_expire_ms: 0,
            dp_profile: "v2".to_string(),
            profile: DeviceProfile::default(),
            profile_device_id: String::new(),
            custom_colors: default_custom_colors(),
            bulbs: vec![BulbEntry::default()],
            active_bulb_index: 0,
            control_all_bulbs: false,
            show_log: default_show_log(),
            live_sync: default_live_sync(),
            cloud_sources_synced: Vec::new(),
            energy_tariff_brl: default_energy_tariff_brl(),
            energy_currency: default_energy_currency(),
            energy_monitoring: default_energy_monitoring(),
            theme: default_theme(),
            language: default_language(),
            global_hotkeys: false,
            cloud_sse_url: String::new(),
            preserved_dpapi_blobs: HashMap::new(),
        }
    }
}

/// True if `name` is an auto-generated placeholder rather than a custom name typed by the user.
pub fn is_default_bulb_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("Smart Bulb") || t.eq_ignore_ascii_case("TY") {
        return true;
    }
    if t.starts_with("LAN Bulb") || t.starts_with("BLE Bulb") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("Bulb ") {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

impl AppConfig {
    /// Apply an auto-detected bulb name ONLY if the current active bulb name is still a default placeholder
    /// (never overwrites a custom name typed by the user!). Returns `true` if renamed.
    pub fn maybe_apply_detected_name(&mut self, detected: &str) -> bool {
        let cand = detected.trim();
        if cand.is_empty() || is_default_bulb_name(cand) {
            return false;
        }
        if is_default_bulb_name(&self.device_name) {
            self.rename_active_bulb(cand);
            true
        } else {
            false
        }
    }

    /// Snapshot the top-level active bulb fields into a `BulbEntry`.
    pub fn active_bulb_to_entry(&self) -> BulbEntry {
        let name = if self.device_name.trim().is_empty() {
            default_device_name()
        } else {
            self.device_name.trim().to_string()
        };
        let (ip_clean, parsed_port) = parse_ip_and_port(&self.ip, default_lan_port());
        let prev = self.bulbs.get(self.active_bulb_index);
        BulbEntry {
            name,
            ip: ip_clean,
            device_id: self.device_id.clone(),
            local_key: self.local_key.clone(),
            uuid: self.uuid.clone(),
            ble_mac: self.ble_mac.clone(),
            protocol_version: self.protocol_version.clone(),
            dp_profile: self.dp_profile.clone(),
            profile: self.profile.clone(),
            profile_device_id: self.profile_device_id.clone(),
            lan_port: parsed_port,
            wifi_mac: prev.map(|p| p.wifi_mac.clone()).unwrap_or_default(),
            cloud_sources: prev.map(|p| p.cloud_sources.clone()).unwrap_or_default(),
            group_via_override: prev.map(|p| p.group_via_override.clone()).unwrap_or_default(),
            rated_watts: prev.map(|p| p.rated_watts).unwrap_or_else(default_rated_watts),
            standby_watts: prev.map(|p| p.standby_watts).unwrap_or_else(default_standby_watts),
            last_rssi_dbm: prev.and_then(|p| p.last_rssi_dbm),
            cloud_time_zone: prev.map(|p| p.cloud_time_zone.clone()).unwrap_or_default(),
            cloud_wan_ip: prev.map(|p| p.cloud_wan_ip.clone()).unwrap_or_default(),
            firmware_version: prev.map(|p| p.firmware_version.clone()).unwrap_or_default(),
            preserved_local_key_dpapi: self
                .preserved_dpapi_blobs
                .get("local_key")
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn apply_entry_to_active_fields(&mut self, entry: &BulbEntry) {
        self.device_name = if entry.name.trim().is_empty() {
            default_device_name()
        } else {
            entry.name.trim().to_string()
        };
        self.ip = if entry.lan_port != 0 && entry.lan_port != default_lan_port() && !entry.ip.trim().is_empty() {
            format_ip_port(&entry.ip, entry.lan_port)
        } else {
            entry.ip.clone()
        };
        self.device_id = entry.device_id.clone();
        self.local_key = entry.local_key.clone();
        self.uuid = entry.uuid.clone();
        self.ble_mac = entry.ble_mac.clone();
        self.protocol_version = if entry.protocol_version.trim().is_empty() {
            default_protocol_version()
        } else {
            entry.protocol_version.clone()
        };
        self.dp_profile = if entry.dp_profile.trim().is_empty() {
            default_dp_profile()
        } else {
            entry.dp_profile.clone()
        };
        self.profile = entry.profile.clone();
        self.profile_device_id = entry.profile_device_id.clone();
        if entry.preserved_local_key_dpapi.is_empty() {
            self.preserved_dpapi_blobs.remove("local_key");
        } else {
            self.preserved_dpapi_blobs
                .insert("local_key", entry.preserved_local_key_dpapi.clone());
        }
    }

    /// Ensure `bulbs` is non-empty, `active_bulb_index` is in range, and single-bulb configs
    /// automatically migrate from legacy top-level fields.
    pub fn normalize_bulbs(&mut self) {
        if self.bulbs.is_empty() {
            let entry = self.active_bulb_to_entry();
            self.bulbs.push(entry);
            self.active_bulb_index = 0;
        }
        if self.active_bulb_index >= self.bulbs.len() {
            self.active_bulb_index = 0;
        }
        if self.bulbs.len() < 2 {
            self.control_all_bulbs = false;
        }
        if self.device_id.trim().is_empty()
            && self.ip.trim().is_empty()
            && !self.bulbs[self.active_bulb_index].is_blank()
        {
            let active = self.bulbs[self.active_bulb_index].clone();
            self.apply_entry_to_active_fields(&active);
        }
    }

    /// Mirror top-level active bulb fields back into `bulbs[active_bulb_index]`,
    /// preserving per-bulb metadata (`cloud_sources`, `group_via_override`).
    pub fn sync_active_to_bulbs(&mut self) {
        if self.bulbs.is_empty() {
            let entry = self.active_bulb_to_entry();
            self.bulbs.push(entry);
            self.active_bulb_index = 0;
        } else {
            if self.active_bulb_index >= self.bulbs.len() {
                self.active_bulb_index = 0;
            }
            let mut entry = self.active_bulb_to_entry();
            if let Some(prev) = self.bulbs.get(self.active_bulb_index) {
                if self.ip.trim().is_empty() && prev.lan_port != 0 {
                    entry.lan_port = prev.lan_port;
                }
                entry.wifi_mac = prev.wifi_mac.clone();
                entry.cloud_sources = prev.cloud_sources.clone();
                entry.group_via_override = prev.group_via_override.clone();
            }
            self.bulbs[self.active_bulb_index] = entry;
        }
        if self.bulbs.len() < 2 {
            self.control_all_bulbs = false;
        }
    }

    /// Switch the active bulb to `idx`, syncing any pending edits on the previous bulb first.
    pub fn select_bulb(&mut self, idx: usize) -> bool {
        self.sync_active_to_bulbs();
        if idx >= self.bulbs.len() {
            return false;
        }
        self.active_bulb_index = idx;
        let chosen = self.bulbs[idx].clone();
        self.apply_entry_to_active_fields(&chosen);
        true
    }

    /// Append a new empty bulb slot, make it active, and return its index.
    pub fn add_new_bulb(&mut self, name: Option<String>) -> usize {
        self.sync_active_to_bulbs();
        let next_num = self.bulbs.len() + 1;
        let label = name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Bulb {next_num}"));
        self.bulbs.push(BulbEntry {
            name: label,
            ..BulbEntry::default()
        });
        let idx = self.bulbs.len() - 1;
        self.active_bulb_index = idx;
        self.control_all_bulbs = false;
        let chosen = self.bulbs[idx].clone();
        self.apply_entry_to_active_fields(&chosen);
        idx
    }

    /// Rename the currently active bulb.
    pub fn rename_active_bulb(&mut self, new_name: &str) {
        let trimmed = new_name.trim();
        let final_name = if trimmed.is_empty() {
            default_device_name()
        } else {
            trimmed.to_string()
        };
        self.device_name = final_name.clone();
        self.sync_active_to_bulbs();
        if let Some(b) = self.bulbs.get_mut(self.active_bulb_index) {
            b.name = final_name;
        }
    }

    /// Remove bulb at `idx` (refuses to delete the last remaining bulb slot).
    pub fn remove_bulb(&mut self, idx: usize) -> Result<String, String> {
        self.sync_active_to_bulbs();
        if self.bulbs.len() <= 1 {
            return Err("Cannot remove the only remaining bulb slot.".to_string());
        }
        if idx >= self.bulbs.len() {
            return Err(format!("Bulb index {} out of range.", idx + 1));
        }
        let mut removed = self.bulbs.remove(idx);
        let removed_name = removed.name.clone();
        removed.zeroize_secrets();
        if self.active_bulb_index >= self.bulbs.len() {
            self.active_bulb_index = self.bulbs.len() - 1;
        } else if idx < self.active_bulb_index {
            self.active_bulb_index -= 1;
        }
        if self.bulbs.len() < 2 {
            self.control_all_bulbs = false;
        }
        let active = self.bulbs[self.active_bulb_index].clone();
        self.apply_entry_to_active_fields(&active);
        Ok(removed_name)
    }

    /// Insert or update a bulb in `self.bulbs` matching by `device_id` (or blank slot / IP fallback),
    /// preserving existing non-empty fields (such as custom name, BLE MAC, IP, or Cloud-locked profile)
    /// whenever the incoming update omits them. Returns the slot index.
    pub fn upsert_bulb(&mut self, incoming: BulbEntry, make_active: bool) -> usize {
        self.sync_active_to_bulbs();
        let inc_id = incoming.device_id.trim();
        let inc_ip = incoming.ip.trim();

        let existing_idx = if !inc_id.is_empty() {
            self.bulbs
                .iter()
                .position(|b| b.device_id.trim().eq_ignore_ascii_case(inc_id))
        } else if !inc_ip.is_empty() {
            self.bulbs
                .iter()
                .position(|b| b.ip.trim() == inc_ip)
        } else {
            None
        }
        .or_else(|| {
            if self.bulbs.len() == 1 && self.bulbs[0].is_blank() {
                Some(0)
            } else {
                None
            }
        });

        let target_idx = if let Some(idx) = existing_idx {
            let slot = &mut self.bulbs[idx];
            let incoming_name = incoming.name.trim();
            let slot_is_default_name = is_default_bulb_name(&slot.name);
            if !incoming_name.is_empty()
                && (slot.name.trim().is_empty()
                    || (!is_default_bulb_name(incoming_name) && (slot_is_default_name || slot.is_blank())))
            {
                slot.name = incoming_name.to_string();
            }
            if !inc_id.is_empty() {
                if !slot.device_id.trim().is_empty() && !slot.device_id.trim().eq_ignore_ascii_case(inc_id) {
                    slot.profile = DeviceProfile::default();
                    slot.profile_device_id.clear();
                    slot.dp_profile = "v2".to_string();
                    slot.cloud_sources.clear();
                    slot.group_via_override.clear();
                }
                slot.device_id = inc_id.to_string();
            }
            if !inc_ip.is_empty() {
                let (clean_host, parsed_port) = parse_ip_and_port(inc_ip, incoming.lan_port);
                slot.ip = clean_host;
                if incoming.lan_port != 0 && (incoming.lan_port != default_lan_port() || slot.lan_port == 0) {
                    slot.lan_port = incoming.lan_port;
                } else if inc_ip.contains(':') {
                    slot.lan_port = parsed_port;
                } else if slot.lan_port == 0 {
                    slot.lan_port = default_lan_port();
                }
            }
            let inc_wmac = normalize_mac(&incoming.wifi_mac);
            if !inc_wmac.is_empty() {
                slot.wifi_mac = inc_wmac;
            }
            if !incoming.local_key.is_empty() {
                slot.local_key = incoming.local_key.clone();
                slot.preserved_local_key_dpapi.clear();
            }
            if !incoming.uuid.trim().is_empty() {
                slot.uuid = incoming.uuid.trim().to_string();
            }
            if !incoming.ble_mac.trim().is_empty() {
                slot.ble_mac = incoming.ble_mac.trim().to_string();
            }
            if !incoming.protocol_version.trim().is_empty() && incoming.protocol_version != "auto" {
                slot.protocol_version = incoming.protocol_version.clone();
            }
            if incoming.profile.schema_source != "default"
                && (incoming.profile.is_cloud_locked() || !slot.profile.is_cloud_locked())
            {
                slot.profile = incoming.profile.clone();
                slot.dp_profile = if slot.profile.is_v1() { "v1" } else { "v2" }.to_string();
                if !slot.device_id.trim().is_empty() {
                    slot.profile_device_id = slot.device_id.trim().to_string();
                }
            } else {
                // Even if structural schema stays locked, merge richer identity metadata cleanly
                if !incoming.profile.product_name.trim().is_empty() {
                    slot.profile.product_name = incoming.profile.product_name.clone();
                }
                if !incoming.profile.model.trim().is_empty()
                    && (incoming.profile.is_cloud_locked() || slot.profile.product_name.trim().is_empty())
                {
                    slot.profile.model = incoming.profile.model.clone();
                }
                if !incoming.profile.product_key.trim().is_empty() && slot.profile.product_key.trim().is_empty() {
                    slot.profile.product_key = incoming.profile.product_key.clone();
                }
                if !incoming.profile.detected_name.trim().is_empty() {
                    slot.profile.detected_name = incoming.profile.detected_name.clone();
                }
            }
            for src in &incoming.cloud_sources {
                slot.mark_cloud_source(src);
            }
            let inc_ov = BulbEntry::normalize_via_override(&incoming.group_via_override);
            if !inc_ov.is_empty() {
                slot.group_via_override = inc_ov;
            }
            idx
        } else {
            let mut entry = incoming;
            if entry.name.trim().is_empty() {
                entry.name = format!("Bulb {}", self.bulbs.len() + 1);
            }
            if entry.profile.schema_source != "default" && !entry.device_id.trim().is_empty() {
                entry.profile_device_id = entry.device_id.trim().to_string();
                entry.dp_profile = if entry.profile.is_v1() { "v1" } else { "v2" }.to_string();
            }
            self.bulbs.push(entry);
            self.bulbs.len() - 1
        };

        if make_active {
            self.active_bulb_index = target_idx;
            let active = self.bulbs[target_idx].clone();
            self.apply_entry_to_active_fields(&active);
        } else if target_idx == self.active_bulb_index {
            let active = self.bulbs[target_idx].clone();
            self.apply_entry_to_active_fields(&active);
        }
        target_idx
    }

    /// Resolve a user selector (1-based index, exact Device ID, exact IP, exact name, or unique substring)
    /// into a `self.bulbs` index.
    pub fn find_bulb_index(&self, selector: &str) -> Option<usize> {
        let q = selector.trim();
        if q.is_empty() || self.bulbs.is_empty() {
            return None;
        }
        if let Some(idx) = self
            .bulbs
            .iter()
            .position(|b| !b.device_id.trim().is_empty() && b.device_id.trim().eq_ignore_ascii_case(q))
        {
            return Some(idx);
        }
        if let Ok(one_based) = q.parse::<usize>() {
            if one_based >= 1 && one_based <= self.bulbs.len() {
                return Some(one_based - 1);
            }
        }
        if let Some(idx) = self
            .bulbs
            .iter()
            .position(|b| b.name.trim().eq_ignore_ascii_case(q))
        {
            return Some(idx);
        }
        if let Some(idx) = self
            .bulbs
            .iter()
            .position(|b| !b.ip.trim().is_empty() && b.ip.trim() == q)
        {
            return Some(idx);
        }
        let ql = q.to_ascii_lowercase();
        let matches: Vec<usize> = self
            .bulbs
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                b.name.to_ascii_lowercase().contains(&ql)
                    || b.device_id.to_ascii_lowercase().contains(&ql)
            })
            .map(|(i, _)| i)
            .collect();
        if matches.len() == 1 {
            return Some(matches[0]);
        }
        None
    }

    /// Build a standalone `AppConfig` clone targeting `bulbs[idx]` (for per-bulb execution / parallel group commands).
    pub fn config_for_bulb_index(&self, idx: usize) -> Option<AppConfig> {
        let mut c = self.clone();
        c.sync_active_to_bulbs();
        if idx >= c.bulbs.len() {
            return None;
        }
        c.active_bulb_index = idx;
        c.control_all_bulbs = false;
        let entry = c.bulbs[idx].clone();
        c.apply_entry_to_active_fields(&entry);
        Some(c)
    }

    /// Build a standalone `AppConfig` clone for Group Control targeting `bulbs[idx]`,
    /// honoring that bulb's optional `group_via_override` (or falling back to the Group's `Via:`).
    pub fn config_for_group_bulb_index(&self, idx: usize) -> Option<AppConfig> {
        let mut c = self.config_for_bulb_index(idx)?;
        if let Some(b) = self.bulbs.get(idx) {
            c.transport = b.effective_group_via(&self.transport);
        }
        Some(c)
    }

    /// Returns `true` if `bulbs[idx]` can be controlled via the requested transport (`auto`, `lan`, `qr`, `dev`, `ble`).
    /// Bulbs supporting multiple transports return `true` for each matching transport simultaneously.
    pub fn bulb_supports_via(&self, idx: usize, via: &str) -> bool {
        let Some(b) = self.bulbs.get(idx) else {
            return false;
        };
        match via.trim().to_ascii_lowercase().as_str() {
            "lan" => b.supports_lan(),
            "ble" => b.supports_ble(),
            "qr" => {
                let synced = self.cloud_sources_synced.iter().any(|s| s == "qr");
                self.has_qr_session() && b.supports_cloud_source("qr", synced)
            }
            "dev" => {
                let synced = self.cloud_sources_synced.iter().any(|s| s == "dev");
                self.has_cloud_credentials() && b.supports_cloud_source("dev", synced)
            }
            _ => true, // "auto" always shows all saved bulbs
        }
    }

    /// Returns the indices of `self.bulbs` that are controllable via `via` (`"auto"` returns all bulbs).
    pub fn visible_bulb_indices_for_via(&self, via: &str) -> Vec<usize> {
        (0..self.bulbs.len())
            .filter(|&i| self.bulb_supports_via(i, via))
            .collect()
    }

    /// Human-readable list of transports currently available for `bulbs[idx]`, e.g. `"LAN, BLE, Cloud QR"`.
    pub fn bulb_supported_vias_label(&self, idx: usize) -> String {
        let mut vias = Vec::new();
        if self.bulb_supports_via(idx, "lan") {
            vias.push("LAN");
        }
        if self.bulb_supports_via(idx, "ble") {
            vias.push("BLE");
        }
        if self.bulb_supports_via(idx, "qr") {
            vias.push("Cloud QR");
        }
        if self.bulb_supports_via(idx, "dev") {
            vias.push("Tuya Dev");
        }
        if vias.is_empty() {
            "Not configured".to_string()
        } else {
            vias.join(", ")
        }
    }

    /// Authoritatively synchronize membership for a Cloud source (`"qr"` or `"dev"`):
    /// marks `source` on all saved bulbs whose `device_id` is present in `device_ids`,
    /// and removes `source` from saved bulbs not present in that account's device list.
    pub fn sync_cloud_source_membership(&mut self, source: &str, device_ids: &[String]) {
        let norm = match source.trim().to_ascii_lowercase().as_str() {
            "qr" => "qr",
            "dev" => "dev",
            _ => return,
        };
        if !self.cloud_sources_synced.iter().any(|s| s == norm) {
            self.cloud_sources_synced.push(norm.to_string());
        }
        for b in &mut self.bulbs {
            let id = b.device_id.trim();
            if id.is_empty() {
                continue;
            }
            if device_ids.iter().any(|d| d.trim().eq_ignore_ascii_case(id)) {
                b.mark_cloud_source(norm);
            } else {
                b.remove_cloud_source(norm);
            }
        }
    }

    /// Mark a confirmed Cloud source (`"qr"` or `"dev"`) on `bulbs[idx]` after a live read/command succeeds.
    pub fn mark_bulb_cloud_source(&mut self, idx: usize, source: &str) -> bool {
        if let Some(b) = self.bulbs.get_mut(idx) {
            let before = b.cloud_sources.len();
            b.mark_cloud_source(source);
            return b.cloud_sources.len() != before;
        }
        false
    }

    /// Return indices of all bulbs that have at least a Device ID or LAN IP configured
    /// (falling back to `[active_bulb_index]` if none are configured yet).
    pub fn configured_bulb_indices(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .bulbs
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.device_id.trim().is_empty() || !b.ip.trim().is_empty())
            .map(|(i, _)| i)
            .collect();
        if out.is_empty() && !self.bulbs.is_empty() {
            out.push(self.active_bulb_index.min(self.bulbs.len() - 1));
        }
        out
    }

    /// Concise human-readable dropdown/menu label for bulb `idx`, e.g. `"1. Bedroom (192.168.1.50)"`.
    pub fn bulb_display_label(&self, idx: usize) -> String {
        let Some(b) = self.bulbs.get(idx) else {
            return format!("{}. Smart Bulb", idx + 1);
        };
        let name = if b.name.trim().is_empty() {
            "Smart Bulb"
        } else {
            b.name.trim()
        };
        let ip = b.ip.trim();
        let dev = b.device_id.trim();
        if !ip.is_empty() {
            format!("{}. {} ({})", idx + 1, name, ip)
        } else if !dev.is_empty() {
            let short: String = dev.chars().take(10).collect();
            format!("{}. {} ({}...)", idx + 1, name, short)
        } else {
            format!("{}. {} (unconfigured)", idx + 1, name)
        }
    }

    pub fn has_cloud_credentials(&self) -> bool {
        !self.cloud_access_id.trim().is_empty() && !self.cloud_access_secret.trim().is_empty()
    }

    pub fn has_qr_session(&self) -> bool {
        !self.qr_client_id.trim().is_empty()
            && !self.qr_endpoint.trim().is_empty()
            && !self.qr_access_token.trim().is_empty()
            && !self.qr_refresh_token.trim().is_empty()
    }

    pub fn has_any_cloud(&self) -> bool {
        self.has_cloud_credentials() || self.has_qr_session()
    }

    /// True if the current `device_id` has never had its structural `DeviceProfile` synced,
    /// or if the user switched to a different bulb (`device_id != profile_device_id`).
    pub fn needs_profile_sync(&self) -> bool {
        let cur = self.device_id.trim();
        if cur.is_empty() {
            return false;
        }
        if self.profile.schema_source == "default" {
            return true;
        }
        let cached = self.profile_device_id.trim();
        !cached.is_empty() && cached != cur
    }

    /// Store a newly synced `DeviceProfile` and bind it to the current `device_id`.
    pub fn mark_profile_synced(&mut self, prof: DeviceProfile) {
        self.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
        self.profile = prof;
        let cur = self.device_id.trim();
        if !cur.is_empty() {
            self.profile_device_id = cur.to_string();
        }
    }

    /// Update `device_id`; if switching from one non-empty bulb to another, invalidate the old
    /// cached `DeviceProfile` so the new bulb's specs will be synced fresh instead of inheriting old specs.
    /// Returns `true` if the cached profile was reset for a new bulb.
    pub fn apply_device_id_change(&mut self, new_id: String) -> bool {
        let trimmed = new_id.trim().to_string();
        let old = self.device_id.trim().to_string();
        let cached_prof_id = self.profile_device_id.trim().to_string();
        self.device_id = trimmed.clone();
        let switched_nonempty = !old.is_empty() && !trimmed.is_empty() && old != trimmed;
        let mismatches_cached =
            old.is_empty() && !trimmed.is_empty() && !cached_prof_id.is_empty() && cached_prof_id != trimmed;
        if switched_nonempty || mismatches_cached {
            self.profile = DeviceProfile::default();
            self.dp_profile = "v2".to_string();
            self.profile_device_id.clear();
            return true;
        }
        false
    }

    pub fn has_fresh_ap_token(&self) -> bool {
        if self.wifi_token.trim().is_empty() || self.wifi_token_ts == 0 {
            return false;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        now >= self.wifi_token_ts && (now - self.wifi_token_ts) < 240
    }

    /// Clear all BYOK Tuya Developer credentials while preserving offline LAN settings
    /// (`ip`, `device_id`, `local_key`, `protocol_version`, `profile`, `custom_colors`).
    pub fn clear_cloud_credentials(&mut self) {
        self.cloud_access_id.zeroize();
        self.cloud_access_secret.zeroize();
        self.cloud_uid.zeroize();
        self.wifi_token.zeroize();
        self.wifi_token_ts = 0;
        self.preserved_dpapi_blobs.remove("cloud_access_secret");
        self.preserved_dpapi_blobs.remove("wifi_token");
        if self.transport == "dev" {
            self.transport = "lan".to_string();
        }
        if self.sync_transport == "dev" {
            self.sync_transport = "lan".to_string();
        }
    }

    /// Clear BYOC QR Login session tokens while preserving offline LAN settings & Cloud profile.
    pub fn clear_qr_session(&mut self) {
        self.qr_endpoint.clear();
        self.qr_terminal_id.clear();
        self.qr_uid.zeroize();
        self.qr_access_token.zeroize();
        self.qr_refresh_token.zeroize();
        self.qr_expire_ms = 0;
        self.preserved_dpapi_blobs.remove("qr_access_token");
        self.preserved_dpapi_blobs.remove("qr_refresh_token");
        if self.transport == "qr" {
            self.transport = "lan".to_string();
        }
        if self.sync_transport == "qr" {
            self.sync_transport = "lan".to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::dpapi::DPAPI_PREFIX;
    use super::*;
    use serde_json::{Map, Value};

    #[test]
    fn test_rgb_hsv_roundtrip() {
        let h_red = rgb_to_tuya_hsv_v2(255, 0, 0, Some(100));
        assert_eq!(h_red, "000003e803e8");
        assert_eq!(tuya_hsv_v2_to_rgb(&h_red), Some((255, 0, 0)));

        let h_green = rgb_to_tuya_hsv_v2(0, 255, 0, Some(50));
        assert_eq!(h_green, "007803e801f4");
        assert_eq!(tuya_hsv_v2_to_rgb(&h_green), Some((0, 128, 0)));
    }

    #[test]
    fn test_profile_inference_and_scene_scaling() {
        let mut p = DeviceProfile::default();
        let mut dps = Map::new();
        dps.insert("1".to_string(), Value::Bool(true));
        dps.insert("2".to_string(), Value::String("white".to_string()));
        dps.insert("3".to_string(), Value::from(133));
        p.infer_from_live_dps(&dps, "lan");
        assert!(p.is_v1());
        assert_eq!(p.dp_power, "1");
        assert!(p.has_white_bright);
        assert!(!p.has_white_temp);
        assert!(!p.has_colour);

        let def = DeviceProfile::default();
        let rgb_40 = scale_scene_hex_brightness(SCENE_PRESETS[5].data, 40, &def);
        let (v_raw, is_rgb) = parse_scene_brightness_raw(&Value::String(rgb_40)).unwrap();
        assert!(is_rgb);
        assert!((395..=415).contains(&v_raw));
    }

    #[test]
    fn test_custom_colors_roundtrip() {
        let cfg: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg.custom_colors.len(), 16);
        assert_eq!(cfg.custom_colors[0], "#FFFFFF");

        let mut arr = [0x00FF_FFFFu32; 16];
        arr[0] = 0x00AB_3412;
        arr[15] = 0x0000_80FF;
        let hexes = format_custom_colors_hex(&arr);
        assert_eq!(hexes[0], "#1234AB");
        assert_eq!(hexes[15], "#FF8000");

        let parsed = parse_custom_colors_colorref(&hexes);
        assert_eq!(parsed, arr);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_clear_cloud_credentials_preserves_offline_lan() {
        let mut cfg = AppConfig::default();
        cfg.ip = "192.168.1.50".to_string();
        cfg.device_id = "dev_test_123".to_string();
        cfg.local_key = "0123456789abcdef".to_string();
        cfg.protocol_version = "3.5".to_string();
        cfg.transport = "dev".to_string();
        cfg.sync_transport = "dev".to_string();
        cfg.cloud_access_id = "acc_id".to_string();
        cfg.cloud_access_secret = "acc_secret".to_string();
        cfg.cloud_uid = "uid_1".to_string();
        cfg.wifi_token = "tok_123".to_string();
        cfg.custom_colors[0] = "#FFBE5A".to_string();

        assert!(cfg.has_cloud_credentials());
        cfg.clear_cloud_credentials();
        assert!(!cfg.has_cloud_credentials());
        assert!(cfg.cloud_access_id.is_empty());
        assert!(cfg.cloud_access_secret.is_empty());
        assert!(cfg.cloud_uid.is_empty());
        assert!(cfg.wifi_token.is_empty());
        assert_eq!(cfg.transport, "lan");
        assert_eq!(cfg.sync_transport, "lan");
        assert_eq!(cfg.ip, "192.168.1.50");
        assert_eq!(cfg.device_id, "dev_test_123");
        assert_eq!(cfg.local_key, "0123456789abcdef");
        assert_eq!(cfg.protocol_version, "3.5");
        assert_eq!(cfg.custom_colors[0], "#FFBE5A");
    }

    #[test]
    fn test_cloud_profile_locked_against_lan_overwrite_unless_forced() {
        let mut p = DeviceProfile {
            schema_source: "qr".to_string(),
            dp_power: "20".to_string(),
            bright_max: 500,
            has_colour: true,
            ..Default::default()
        };
        assert!(p.is_cloud_locked());
        assert!(p.summary().contains("(CLOUD QR)"));

        // Incoming LAN payload looking like v1 white-only MUST NOT overwrite locked Cloud QR / Tuya Dev / Cloud profile!
        let mut v1_dps = Map::new();
        v1_dps.insert("1".to_string(), Value::Bool(true));
        v1_dps.insert("3".to_string(), Value::from(120));
        p.infer_from_live_dps(&v1_dps, "lan");
        assert_eq!(p.schema_source, "qr");
        assert_eq!(p.last_sync_source, "lan");
        assert_eq!(p.dp_power, "20");
        assert_eq!(p.bright_max, 500);
        assert!(p.has_colour);

        p.schema_source = "dev".to_string();
        assert!(p.is_cloud_locked());
        assert!(p.summary().contains("(TUYA DEV)"));
        p.infer_from_live_dps(&v1_dps, "lan");
        assert_eq!(p.schema_source, "dev");
        assert_eq!(p.bright_max, 500);

        // Legacy "cloud" remains locked too
        p.schema_source = "cloud".to_string();
        assert!(p.is_cloud_locked());
        assert!(p.summary().contains("(CLOUD)"));

        // Explicit user-triggered re-detection unlocks and adapts to LAN DPs
        p.force_infer_from_live_dps(&v1_dps, "lan");
        assert_eq!(p.schema_source, "lan");
        assert!(!p.is_cloud_locked());
        assert_eq!(p.dp_power, "1");
        assert_eq!(p.bright_max, 255);
        assert!(!p.has_colour);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_sync_transport_independent_and_backward_compatible() {
        let mut cfg = AppConfig::default();
        cfg.transport = "lan".to_string();
        cfg.sync_transport = "dev".to_string();
        let js = serde_json::to_string(&cfg).unwrap();
        let rt: AppConfig = serde_json::from_str(&js).unwrap();
        assert_eq!(rt.transport, "lan");
        assert_eq!(rt.sync_transport, "dev");

        // Legacy JSON missing sync_transport must deserialize cleanly with default "auto"
        let mut val: Value = serde_json::from_str(&js).unwrap();
        val.as_object_mut().unwrap().remove("sync_transport");
        let legacy: AppConfig = serde_json::from_value(val).unwrap();
        assert_eq!(legacy.transport, "lan");
        assert_eq!(legacy.sync_transport, "auto");
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_profile_device_id_reset_on_bulb_change() {
        let mut cfg = AppConfig::default();
        cfg.device_id = "bulb_aaa".to_string();
        assert!(cfg.needs_profile_sync());

        let prof = DeviceProfile {
            schema_source: "cloud".to_string(),
            bright_max: 500,
            ..Default::default()
        };
        cfg.mark_profile_synced(prof);
        assert!(!cfg.needs_profile_sync());
        assert_eq!(cfg.profile_device_id, "bulb_aaa");

        // Switching to a different bulb resets the locked Cloud profile so specs re-sync cleanly
        assert!(cfg.apply_device_id_change("bulb_bbb".to_string()));
        assert_eq!(cfg.profile.schema_source, "default");
        assert!(cfg.needs_profile_sync());
    }

    #[test]
    fn test_byoc_qr_defaults_empty_and_logout_preserves_lan() {
        let mut cfg = AppConfig::default();
        assert!(cfg.qr_client_id.is_empty());
        assert!(cfg.qr_schema.is_empty());
        assert!(!cfg.has_qr_session());

        cfg.ip = "192.168.1.50".to_string();
        cfg.device_id = "dev_test_123".to_string();
        cfg.local_key = "0123456789abcdef".to_string();
        cfg.transport = "qr".to_string();
        cfg.sync_transport = "qr".to_string();
        cfg.qr_client_id = "test_client_id".to_string();
        cfg.qr_schema = "test_schema".to_string();
        cfg.qr_endpoint = "https://apigw.iotbing.com".to_string();
        cfg.qr_access_token = "tok_a".to_string();
        cfg.qr_refresh_token = "tok_r".to_string();
        assert!(cfg.has_qr_session());
        assert!(cfg.has_any_cloud());

        cfg.clear_qr_session();
        assert!(!cfg.has_qr_session());
        assert_eq!(cfg.transport, "lan");
        assert_eq!(cfg.sync_transport, "lan");
        assert_eq!(cfg.ip, "192.168.1.50");
        assert_eq!(cfg.local_key, "0123456789abcdef");
    }

    #[cfg(windows)]
    #[test]
    fn test_dpapi_secret_protection_roundtrip() {
        assert_eq!(dpapi_protect_secret("").unwrap(), "");
        assert_eq!(dpapi_unprotect_secret(""), "");
        // Legacy plaintext passes through transparently
        assert_eq!(dpapi_unprotect_secret("plain_legacy_secret"), "plain_legacy_secret");

        // A literal password starting with "dpapi:" (not a valid DPAPI blob) still gets protected!
        let tricky = "dpapi:my_wifi_pass";
        let tricky_enc = dpapi_protect_secret(tricky).unwrap();
        assert_ne!(tricky_enc, tricky);
        assert_eq!(dpapi_unprotect_secret(&tricky_enc), tricky);

        let secret = "SuperSecret_WiFi_Pass!@#2026";
        let enc = dpapi_protect_secret(secret).unwrap();
        assert!(enc.starts_with(DPAPI_PREFIX));
        assert!(!enc.contains(secret));
        // Idempotent when already protected
        assert_eq!(dpapi_protect_secret(&enc).unwrap(), enc);
        // Round-trips cleanly under current Windows user
        assert_eq!(dpapi_unprotect_secret(&enc), secret);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_atomic_config_roundtrip_encrypts_secrets_on_disk() {
        let mut path = std::env::temp_dir();
        path.push(format!("smartbulb_dpapi_test_{}.json", std::process::id()));
        let mut cfg = AppConfig::default();
        cfg.ip = "192.168.1.99".to_string();
        cfg.device_id = "dev_dpapi_01".to_string();
        cfg.local_key = "0123456789abcdef".to_string();
        cfg.cloud_access_secret = "my_dev_secret_xyz".to_string();
        cfg.wifi_password = "my_wifi_password_99".to_string();
        cfg.wifi_token = "USpairToken9999".to_string();
        cfg.qr_access_token = "qr_tok_access_123".to_string();
        cfg.qr_refresh_token = "qr_tok_refresh_456".to_string();
        // Redacted Debug never prints secrets
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("0123456789abcdef"));
        assert!(!dbg.contains("my_dev_secret_xyz"));
        assert!(!dbg.contains("my_wifi_password_99"));
        assert!(!dbg.contains("qr_tok_refresh_456"));

        save_config_to_path(&path, &cfg).expect("atomic save should succeed");
        let raw_disk = std::fs::read_to_string(&path).expect("saved JSON readable");
        #[cfg(windows)]
        {
            assert!(!raw_disk.contains("0123456789abcdef"));
            assert!(!raw_disk.contains("my_dev_secret_xyz"));
            assert!(!raw_disk.contains("my_wifi_password_99"));
            assert!(!raw_disk.contains("USpairToken9999"));
            assert!(!raw_disk.contains("qr_tok_access_123"));
            assert!(!raw_disk.contains("qr_tok_refresh_456"));
            assert!(raw_disk.contains("\"vault1:"));
        }

        let loaded = load_config_from_path(&path);
        assert_eq!(loaded.ip, "192.168.1.99");
        assert_eq!(loaded.local_key, "0123456789abcdef");
        assert_eq!(loaded.cloud_access_secret, "my_dev_secret_xyz");
        assert_eq!(loaded.wifi_password, "my_wifi_password_99");
        assert_eq!(loaded.wifi_token, "USpairToken9999");
        assert_eq!(loaded.qr_access_token, "qr_tok_access_123");
        assert_eq!(loaded.qr_refresh_token, "qr_tok_refresh_456");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_utf8_inputs_never_panic_and_import_rejects_unrelated_json() {
        // Multi-byte UTF-8 inputs across all hex/scene helpers must return None/fallback cleanly
        assert_eq!(parse_custom_colors_colorref(&["ééé".to_string()])[0], 0x00FF_FFFF);
        assert_eq!(parse_scene_index(&Value::String("🔥abc".to_string())), None);
        assert_eq!(parse_scene_brightness_raw(&Value::String("é".repeat(14))), None);
        let prof = DeviceProfile::default();
        assert_eq!(scale_scene_hex_brightness(&"é".repeat(14), 50, &prof), "é".repeat(14));
        assert_eq!(tuya_hsv_v2_to_rgb(&"é".repeat(6)), None);

        // Unrelated JSON rejected by import_config_from_path
        let mut bad = std::env::temp_dir();
        bad.push(format!("smartbulb_unrelated_{}.json", std::process::id()));
        std::fs::write(&bad, r#"{"name":"package","version":"1.0.0"}"#).unwrap();
        assert!(import_config_from_path(&bad).is_err());
        let _ = std::fs::remove_file(&bad);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_export_and_import_config_portable_and_full() {
        let mut p_safe = std::env::temp_dir();
        p_safe.push(format!("smartbulb_export_safe_{}.json", std::process::id()));
        let mut p_full = std::env::temp_dir();
        p_full.push(format!("smartbulb_export_full_{}.json", std::process::id()));

        let mut cfg = AppConfig::default();
        cfg.ip = "192.168.1.77".to_string();
        cfg.device_id = "dev_export_01".to_string();
        cfg.local_key = "0123456789abcdef".to_string();
        cfg.transport = "lan".to_string();
        cfg.sync_transport = "qr".to_string();
        cfg.cloud_access_secret = "secret_dev_abc".to_string();
        cfg.wifi_password = "secret_wifi_123".to_string();
        cfg.qr_access_token = "secret_qr_acc".to_string();
        cfg.qr_refresh_token = "secret_qr_ref".to_string();

        // 1. Safe portable export strips account/Wi-Fi secrets but preserves LAN/Profile/Via/Sync
        export_config_to_path(&p_safe, &cfg, false).expect("safe export ok");
        let raw_safe = std::fs::read_to_string(&p_safe).unwrap();
        assert!(!raw_safe.contains("secret_dev_abc"));
        assert!(!raw_safe.contains("secret_wifi_123"));
        assert!(!raw_safe.contains("secret_qr_acc"));
        let imp_safe = import_config_from_path(&p_safe).expect("safe import ok");
        assert_eq!(imp_safe.ip, "192.168.1.77");
        assert_eq!(imp_safe.local_key, "0123456789abcdef");
        assert_eq!(imp_safe.sync_transport, "qr");
        assert!(imp_safe.cloud_access_secret.is_empty());
        assert!(imp_safe.wifi_password.is_empty());
        assert!(imp_safe.qr_access_token.is_empty());

        // 2. Full portable export preserves plaintext secrets for migration and imports cleanly
        export_config_to_path(&p_full, &cfg, true).expect("full export ok");
        let imp_full = import_config_from_path(&p_full).expect("full import ok");
        assert_eq!(imp_full.cloud_access_secret, "secret_dev_abc");
        assert_eq!(imp_full.wifi_password, "secret_wifi_123");
        assert_eq!(imp_full.qr_access_token, "secret_qr_acc");
        assert_eq!(imp_full.qr_refresh_token, "secret_qr_ref");

        let _ = std::fs::remove_file(&p_safe);
        let _ = std::fs::remove_file(&p_full);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_encrypted_backup_export_and_import_roundtrip() {
        let mut p_enc = std::env::temp_dir();
        p_enc.push(format!("smartbulb_export_enc_{}.json", std::process::id()));

        let mut cfg = AppConfig::default();
        cfg.device_name = "Studio".to_string();
        cfg.ip = "192.168.1.42".to_string();
        cfg.device_id = "dev_enc_01".to_string();
        cfg.local_key = "0123456789abcdef".to_string();
        cfg.cloud_access_secret = "super_cloud_secret".to_string();
        cfg.wifi_password = "super_wifi_pass".to_string();

        assert!(export_config_encrypted_to_path(&p_enc, &cfg, "").is_err());
        export_config_encrypted_to_path(&p_enc, &cfg, "VaultBackupPass#2026").expect("encrypted export ok");
        let raw = std::fs::read_to_string(&p_enc).unwrap();
        assert!(raw.contains("smartbulb-lan-encrypted-backup"));
        assert!(!raw.contains("0123456789abcdef"));
        assert!(!raw.contains("super_cloud_secret"));
        assert!(!raw.contains("super_wifi_pass"));

        // Importing without passphrase or with wrong passphrase must fail cleanly
        assert!(import_config_from_path(&p_enc).is_err());
        assert!(import_config_with_passphrase(&p_enc, Some("wrong")).is_err());

        // Importing with right passphrase restores every field & secret
        let restored = import_config_with_passphrase(&p_enc, Some("VaultBackupPass#2026"))
            .expect("encrypted import ok");
        assert_eq!(restored.device_name, "Studio");
        assert_eq!(restored.local_key, "0123456789abcdef");
        assert_eq!(restored.cloud_access_secret, "super_cloud_secret");
        assert_eq!(restored.wifi_password, "super_wifi_pass");
        let _ = std::fs::remove_file(&p_enc);
    }

    #[cfg(windows)]
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_legacy_dpapi_config_auto_migrates_to_vault1_on_save() {
        let mut p_leg = std::env::temp_dir();
        p_leg.push(format!("smartbulb_legacy_dpapi_{}.json", std::process::id()));

        let mut raw_cfg = AppConfig::default();
        raw_cfg.ip = "192.168.1.55".to_string();
        raw_cfg.device_id = "dev_legacy_01".to_string();
        raw_cfg.local_key = dpapi_protect_secret("abcdef0123456789").unwrap();
        raw_cfg.cloud_access_secret = dpapi_protect_secret("legacy_cloud_secret").unwrap();
        raw_cfg.bulbs = vec![BulbEntry {
            name: "Legacy Bulb".to_string(),
            ip: "192.168.1.55".to_string(),
            device_id: "dev_legacy_01".to_string(),
            local_key: dpapi_protect_secret("abcdef0123456789").unwrap(),
            ..BulbEntry::default()
        }];
        let legacy_json = serde_json::to_string_pretty(&raw_cfg).unwrap();
        assert!(legacy_json.contains("\"dpapi:"));
        std::fs::write(&p_leg, legacy_json).unwrap();

        // 1. Load seamlessly decrypts legacy dpapi: secrets
        let loaded = try_load_config_from_path(&p_leg).expect("legacy load ok");
        assert_eq!(loaded.local_key, "abcdef0123456789");
        assert_eq!(loaded.cloud_access_secret, "legacy_cloud_secret");
        assert_eq!(loaded.bulbs[0].local_key, "abcdef0123456789");

        // 2. Saving upgrades disk representation automatically from dpapi: -> vault1: EnvelopeV1!
        save_config_to_path(&p_leg, &loaded).expect("migration save ok");
        let upgraded_disk = std::fs::read_to_string(&p_leg).unwrap();
        assert!(upgraded_disk.contains("\"vault1:"));
        assert!(!upgraded_disk.contains("\"dpapi:"));
        assert!(!upgraded_disk.contains("abcdef0123456789"));
        assert!(!upgraded_disk.contains("legacy_cloud_secret"));

        // 3. Reloading upgraded vault1: file recovers exact secrets
        let reloaded = try_load_config_from_path(&p_leg).expect("vault1 reload ok");
        assert_eq!(reloaded.local_key, "abcdef0123456789");
        assert_eq!(reloaded.cloud_access_secret, "legacy_cloud_secret");
        let _ = std::fs::remove_file(&p_leg);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_save_config_deduplicates_identical_writes_and_migrates_plaintext() {
        let mut path = std::env::temp_dir();
        path.push(format!("smartbulb_dedup_test_{}.json", std::process::id()));

        let mut cfg = AppConfig::default();
        cfg.ip = "192.168.1.88".to_string();
        cfg.device_id = "dev_dedup_01".to_string();
        cfg.local_key = "fedcba9876543210".to_string();
        cfg.cloud_access_secret = "plain_secret_before_dpapi".to_string();

        // 1. First save writes EnvelopeV1 (`vault1:`) encrypted JSON on Windows
        save_config_to_path(&path, &cfg).expect("first save ok");
        let bytes1 = std::fs::read(&path).unwrap();
        let text1 = String::from_utf8(bytes1.clone()).unwrap();
        #[cfg(windows)]
        assert!(text1.contains("vault1:"));
        #[cfg(windows)]
        assert!(!text1.contains("plain_secret_before_dpapi"));

        // 2. Identical second save skips encryption & SSD rewrite -> file bytes remain 100% identical!
        // (EnvelopeV1 uses random DEK + nonce per call, so any actual rewrite would produce different bytes.)
        save_config_to_path(&path, &cfg).expect("dedup save ok");
        let bytes2 = std::fs::read(&path).unwrap();
        assert_eq!(bytes1, bytes2);

        // 3. Modifying a field triggers a real write immediately
        cfg.transport = "dev".to_string();
        save_config_to_path(&path, &cfg).expect("changed save ok");
        let bytes3 = std::fs::read(&path).unwrap();
        assert_ne!(bytes2, bytes3);
        assert!(String::from_utf8(bytes3).unwrap().contains("\"transport\": \"dev\""));

        // 4. Legacy plaintext secret file loaded from disk MUST NOT be cached as protected,
        // so the very next save migrates it to DPAPI immediately!
        let legacy_json = serde_json::to_string_pretty(&cfg).unwrap();
        std::fs::write(&path, &legacy_json).unwrap();
        let loaded = load_config_from_path(&path);
        assert_eq!(loaded.cloud_access_secret, "plain_secret_before_dpapi");
        save_config_to_path(&path, &loaded).expect("dpapi migration save ok");
        let migrated = std::fs::read_to_string(&path).unwrap();
        #[cfg(windows)]
        {
            assert!(migrated.contains("vault1:"));
            assert!(!migrated.contains("plain_secret_before_dpapi"));
        }

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("json.tmp"));
    }

    #[test]
    fn test_profile_empty_cloud_spec_monotonic_lan_and_countdown_clamp() {
        // 1. Empty cloud spec must NOT lock default profile
        let mut prof = DeviceProfile::default();
        prof.update_from_cloud_schema_with_source(&serde_json::json!({}), &serde_json::json!({}), "dev");
        assert_eq!(prof.schema_source, "default");
        assert!(!prof.is_cloud_locked());

        // 2. Partial LAN DP report after initial local inference must NOT wipe existing capabilities
        let mut full_dps = Map::new();
        full_dps.insert("20".to_string(), Value::Bool(true));
        full_dps.insert("22".to_string(), Value::from(800));
        full_dps.insert("24".to_string(), Value::String("000003e803e8".to_string()));
        prof.infer_from_live_dps(&full_dps, "lan");
        assert!(prof.has_white_bright && prof.has_colour);

        let mut partial_dps = Map::new();
        partial_dps.insert("20".to_string(), Value::Bool(true));
        partial_dps.insert("22".to_string(), Value::from(500));
        prof.infer_from_live_dps(&partial_dps, "lan");
        assert!(prof.has_colour, "partial DP report must preserve discovered RGB capability");

        // 3. Countdown honors custom smaller countdown_max (e.g. 3600s)
        prof.countdown_max = 3600;
        let cd = build_countdown_dps_p(7200, &prof);
        assert_eq!(cd.get(&prof.dp_countdown), Some(&Value::from(3600)));

        // 4. White brightness DP must not clobber colour brightness when in colour mode
        let mut bulb = BulbState::initial();
        let mut col_dps = Map::new();
        col_dps.insert("21".to_string(), Value::String("colour".to_string()));
        col_dps.insert("22".to_string(), Value::from(1000)); // stale white 100%
        col_dps.insert("24".to_string(), Value::String("000003e801f4".to_string())); // colour 50%
        bulb.update_from_dps_with_profile(&col_dps, &DeviceProfile::default());
        assert_eq!(bulb.brightness_pct, 50);
    }

    #[test]
    fn test_multi_bulb_migration_crud_dpapi_and_export() {
        let dir = std::env::temp_dir();
        let legacy_path = dir.join(format!("smartbulb_legacy_multi_{}.json", std::process::id()));
        let backup_path = dir.join(format!("smartbulb_backup_multi_{}.json", std::process::id()));

        // 1. Legacy single-bulb JSON (no `bulbs` field) migrates cleanly into `bulbs[0]`
        let legacy = serde_json::json!({
            "device_name": "Desk Lamp",
            "ip": "192.168.1.50",
            "device_id": "dev_desk_001",
            "local_key": "0123456789abcdef",
            "protocol_version": "3.5"
        });
        std::fs::write(&legacy_path, serde_json::to_string_pretty(&legacy).unwrap()).unwrap();
        let mut cfg = load_config_from_path(&legacy_path);
        assert_eq!(cfg.bulbs.len(), 1);
        assert_eq!(cfg.active_bulb_index, 0);
        assert_eq!(cfg.bulbs[0].name, "Desk Lamp");
        assert_eq!(cfg.bulbs[0].device_id, "dev_desk_001");
        assert!(!cfg.control_all_bulbs);

        // 2. Upsert a second bulb + switch + rename + selector matching
        let idx2 = cfg.upsert_bulb(
            BulbEntry {
                name: "Living Room".to_string(),
                ip: "192.168.1.51".to_string(),
                device_id: "dev_living_002".to_string(),
                local_key: "fedcba9876543210".to_string(),
                protocol_version: "3.4".to_string(),
                ..BulbEntry::default()
            },
            true,
        );
        assert_eq!(idx2, 1);
        assert_eq!(cfg.bulbs.len(), 2);
        assert_eq!(cfg.device_id, "dev_living_002");
        assert_eq!(cfg.ip, "192.168.1.51");
        assert_eq!(cfg.find_bulb_index("1"), Some(0));
        assert_eq!(cfg.find_bulb_index("2"), Some(1));
        assert_eq!(cfg.find_bulb_index("desk lamp"), Some(0));
        assert_eq!(cfg.find_bulb_index("living"), Some(1));
        assert_eq!(cfg.find_bulb_index("192.168.1.50"), Some(0));
        assert_eq!(cfg.find_bulb_index("dev_desk_001"), Some(0));

        cfg.rename_active_bulb("Main Lounge");
        assert_eq!(cfg.device_name, "Main Lounge");
        assert_eq!(cfg.bulbs[1].name, "Main Lounge");

        // 3. Save encrypts ALL bulbs' local_keys with EnvelopeV1 (`vault1:`) on Windows, and reload decrypts all cleanly
        cfg.control_all_bulbs = true;
        save_config_to_path(&legacy_path, &cfg).expect("multi-bulb save ok");
        let raw = std::fs::read_to_string(&legacy_path).unwrap();
        #[cfg(windows)]
        {
            assert!(!raw.contains("0123456789abcdef"));
            assert!(!raw.contains("fedcba9876543210"));
            assert!(raw.contains("vault1:"));
        }

        let mut reloaded = load_config_from_path(&legacy_path);
        assert_eq!(reloaded.bulbs.len(), 2);
        assert_eq!(reloaded.bulbs[0].local_key, "0123456789abcdef");
        assert_eq!(reloaded.bulbs[1].local_key, "fedcba9876543210");
        assert!(reloaded.control_all_bulbs);

        // 4. Portable export keeps both bulbs' local keys readable; import restores both
        export_config_to_path(&backup_path, &reloaded, false).expect("export ok");
        let imported = import_config_from_path(&backup_path).expect("import ok");
        assert_eq!(imported.bulbs.len(), 2);
        assert_eq!(imported.bulbs[0].local_key, "0123456789abcdef");
        assert_eq!(imported.bulbs[1].local_key, "fedcba9876543210");

        // 5. Removing one bulb drops back to single bulb & clears control_all_bulbs
        let removed = reloaded.remove_bulb(1).expect("remove ok");
        assert_eq!(removed, "Main Lounge");
        assert_eq!(reloaded.bulbs.len(), 1);
        assert!(!reloaded.control_all_bulbs);
        assert_eq!(reloaded.device_id, "dev_desk_001");
        assert!(reloaded.remove_bulb(0).is_err(), "cannot remove sole bulb");

        let _ = std::fs::remove_file(&legacy_path);
        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn test_name_and_model_detection_hierarchy_preserves_custom_names_and_cloud_model() {
        let mut cfg = AppConfig::default();
        assert!(is_default_bulb_name(&cfg.device_name));
        assert!(is_default_bulb_name("Bulb 2"));
        assert!(is_default_bulb_name("LAN Bulb (192.168.1.50)"));
        assert!(is_default_bulb_name("TY"));
        assert!(!is_default_bulb_name("Quarto"));

        // 1. Offline LAN/BLE sets PID + fallback model hint
        cfg.profile.apply_local_identity("pid_abc123", "Tuya LAN v3.5");
        assert_eq!(cfg.profile.product_key, "pid_abc123");
        assert_eq!(cfg.profile.model_display(), "Tuya LAN v3.5 (PID: pid_abc123)");

        // 2. Cloud identity upgrades product_name + model + detected_name
        let detail = serde_json::json!({
            "custom_name": "Abajur Escritório",
            "name": "Smart Bulb Default",
            "product_id": "pid_cloud_999",
            "product_name": "Ekaza Smart LED Bulb RGBCW 9W",
            "model": "EKGC-T102",
            "category": "dj"
        });
        cfg.profile.apply_cloud_identity(&detail);
        assert_eq!(cfg.profile.product_key, "pid_cloud_999");
        assert_eq!(cfg.profile.model_display(), "Ekaza Smart LED Bulb RGBCW 9W (EKGC-T102)");
        assert!(cfg.profile.model_display_short(22).chars().count() <= 22);

        // 3. Default name gets auto-filled from Cloud; custom user name is NEVER overwritten
        assert!(cfg.maybe_apply_detected_name(&cfg.profile.detected_name.clone()));
        assert_eq!(cfg.device_name, "Abajur Escritório");
        cfg.rename_active_bulb("Minha Luminária");
        assert!(!cfg.maybe_apply_detected_name("Outro Nome Cloud"));
        assert_eq!(cfg.device_name, "Minha Luminária");

        // 4. Subsequent offline LAN/BLE hint must NOT overwrite official Cloud product_name/model
        cfg.profile.schema_source = "dev".to_string();
        cfg.profile.apply_local_identity("pid_local_bad", "Tuya BLE v4");
        assert_eq!(cfg.profile.product_key, "pid_cloud_999");
        assert_eq!(cfg.profile.product_name, "Ekaza Smart LED Bulb RGBCW 9W");
        assert_eq!(cfg.profile.model, "EKGC-T102");
    }

    #[test]
    fn test_via_transport_filtering_and_group_per_bulb_via_override() {
        let mut cfg = AppConfig::default();
        cfg.qr_access_token = "tok_qr_at".to_string();
        cfg.qr_refresh_token = "tok_qr_rt".to_string();
        cfg.qr_client_id = "cid_qr".to_string();
        cfg.qr_endpoint = "https://apigw.iotbing.com".to_string();
        cfg.cloud_access_id = "aid_dev".to_string();
        cfg.cloud_access_secret = "sec_dev".to_string();

        // Bulb 0: Multi-transport (LAN + BLE + Cloud QR + Tuya Dev)
        cfg.bulbs = vec![
            BulbEntry {
                name: "Desk Multi".to_string(),
                ip: "192.168.1.50".to_string(),
                device_id: "dev_multi_01".to_string(),
                local_key: "0123456789abcdef".to_string(),
                ble_mac: "AA:BB:CC:DD:EE:01".to_string(),
                cloud_sources: vec!["qr".to_string(), "dev".to_string()],
                ..BulbEntry::default()
            },
            // Bulb 1: Cloud QR only (remote bulb, no LAN IP / no BLE MAC)
            BulbEntry {
                name: "Remote QR".to_string(),
                ip: String::new(),
                device_id: "dev_qr_02".to_string(),
                local_key: String::new(),
                ble_mac: String::new(),
                cloud_sources: vec!["qr".to_string()],
                ..BulbEntry::default()
            },
            // Bulb 2: Offline LAN only (no Cloud accounts)
            BulbEntry {
                name: "Offline LAN".to_string(),
                ip: "192.168.1.52".to_string(),
                device_id: "dev_lan_03".to_string(),
                local_key: "fedcba9876543210".to_string(),
                ble_mac: String::new(),
                cloud_sources: Vec::new(),
                profile: DeviceProfile {
                    schema_source: "lan".to_string(),
                    ..DeviceProfile::default()
                },
                ..BulbEntry::default()
            },
        ];
        // Explicitly sync authoritative membership so Bulb 2 is NOT marked in qr/dev
        cfg.sync_cloud_source_membership("qr", &["dev_multi_01".to_string(), "dev_qr_02".to_string()]);
        cfg.sync_cloud_source_membership("dev", &["dev_multi_01".to_string()]);

        assert_eq!(cfg.visible_bulb_indices_for_via("auto"), vec![0, 1, 2]);
        assert_eq!(cfg.visible_bulb_indices_for_via("lan"), vec![0, 2]);
        assert_eq!(cfg.visible_bulb_indices_for_via("ble"), vec![0]);
        assert_eq!(cfg.visible_bulb_indices_for_via("qr"), vec![0, 1]);
        assert_eq!(cfg.visible_bulb_indices_for_via("dev"), vec![0, 2].into_iter().filter(|&i| i == 0).collect::<Vec<_>>());
        // Bulb 0 appears simultaneously in ALL 4 transports + Auto
        assert!(cfg.bulb_supports_via(0, "lan") && cfg.bulb_supports_via(0, "ble") && cfg.bulb_supports_via(0, "qr") && cfg.bulb_supports_via(0, "dev"));

        // Per-bulb Group Via override: Group is on Cloud QR, Bulb 0 forces LAN, Bulb 1 follows Group (Cloud QR)
        cfg.transport = "qr".to_string();
        cfg.bulbs[0].group_via_override = "lan".to_string();
        let g0 = cfg.config_for_group_bulb_index(0).unwrap();
        let g1 = cfg.config_for_group_bulb_index(1).unwrap();
        assert_eq!(g0.transport, "lan");
        assert_eq!(g1.transport, "qr");

        // Disabling Bulb 0 override restores Group Via
        cfg.bulbs[0].group_via_override.clear();
        assert_eq!(cfg.config_for_group_bulb_index(0).unwrap().transport, "qr");
    }

    #[test]
    fn test_ip_port_and_mac_arp_matching_helpers() {
        assert_eq!(parse_ip_and_port("192.168.1.50", 6668), ("192.168.1.50".to_string(), 6668));
        assert_eq!(parse_ip_and_port("192.168.1.50:16668", 6668), ("192.168.1.50".to_string(), 16668));
        assert_eq!(parse_ip_and_port("  10.0.0.8 : 6669 ", 6668), ("10.0.0.8".to_string(), 6669));
        assert_eq!(parse_ip_and_port("", 0), ("".to_string(), 6668));

        assert_eq!(format_ip_port("192.168.1.50", 6668), "192.168.1.50:6668");
        assert_eq!(format_ip_port("192.168.1.50:16668", 6668), "192.168.1.50:16668");
        assert_eq!(format_ip_port("", 6668), "");

        assert_eq!(normalize_mac("aabbccddeeff"), "AA:BB:CC:DD:EE:FF");
        assert_eq!(normalize_mac("aa-bb-cc-dd-ee-01"), "AA:BB:CC:DD:EE:01");
        assert_eq!(normalize_mac("not-a-mac"), "");

        // Exact Wi-Fi MAC match
        assert!(mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EE:10", "aa-bb-cc-dd-ee-10", false));
        assert!(!mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EE:0F", "AA:BB:CC:DD:EE:10", false));

        // Wi-Fi <-> BLE combo chip neighbor (±2 on last byte, exact first 5 bytes)
        assert!(mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EE:0F", "AA:BB:CC:DD:EE:10", true));
        assert!(mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EE:12", "AA:BB:CC:DD:EE:10", true));
        assert!(!mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EE:13", "AA:BB:CC:DD:EE:10", true));
        assert!(!mac_matches_exact_or_ble_neighbor("AA:BB:CC:DD:EF:10", "AA:BB:CC:DD:EE:10", true));

        // Upsert preserves lan_port and wifi_mac across updates
        let mut cfg = AppConfig::default();
        cfg.upsert_bulb(
            BulbEntry {
                name: "Desk".to_string(),
                ip: "192.168.1.50".to_string(),
                lan_port: 6669,
                wifi_mac: "aa-bb-cc-dd-ee-01".to_string(),
                device_id: "eb_test_port_1".to_string(),
                local_key: "0123456789abcdef".to_string(),
                ..BulbEntry::default()
            },
            true,
        );
        assert_eq!(cfg.bulbs[0].lan_port, 6669);
        assert_eq!(cfg.bulbs[0].wifi_mac, "AA:BB:CC:DD:EE:01");
        assert_eq!(cfg.ip, "192.168.1.50:6669");

        // show_log, energy_monitoring & theme default safely on legacy configs and persist cleanly
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(legacy.show_log);
        assert!(legacy.energy_monitoring);
        assert_eq!(normalize_theme(&legacy.theme), "dark");
        let custom: AppConfig =
            serde_json::from_str(r#"{"show_log":false,"energy_monitoring":false,"theme":"light"}"#).unwrap();
        assert!(!custom.show_log);
        assert!(!custom.energy_monitoring);
        assert_eq!(normalize_theme(&custom.theme), "light");
        assert_eq!(normalize_theme("CLARO"), "light");
        assert_eq!(normalize_theme("unknown"), "dark");
    }
}
