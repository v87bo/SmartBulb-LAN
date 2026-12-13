//! Cross-OS Structured Diagnostics, Standards-Aligned Logging & Privacy Redaction Core (Marco 4.8).
//!
//! Zero external crates; compiles identically on **Windows, Linux, and macOS**:
//! - **Decoupled Long-Term Data Model:** [`StructuredDoc`] / [`InfoSection`] / [`InfoRow`] / [`InfoStatus`]
//!   separate domain facts from UI presentation (consumed by Win32 `RICHEDIT50W` tables, plain-text
//!   clipboard copy, CLI output, and GitHub Bug Reports without duplicating logic).
//! - **International Engineering Standards:**
//!   - **RFC 3339 / ISO 8601** timestamps with milliseconds and UTC offset (`YYYY-MM-DDTHH:MM:SS.mmm±HH:MM`).
//!   - **RFC 5424** severity levels (`INFO`, `WARN`, `ERROR`, `SEC`) and structured component tags.
//!   - **OWASP CWE-117** log-injection sanitization (strips ANSI escapes, CR/LF & ASCII control chars).
//!   - **NIST SP 800-92 / OWASP Logging / LGPD-GDPR** PII & secret redaction (IPv4, IPv6, MAC,
//!     Tuya Device IDs / Local Keys / UUIDs, tokens, emails, OS username paths, and 2FA codes).

use crate::ai_guard::AiGovernorSnapshot;
use crate::energy::{format_energy_cost, PowerReading};
use crate::i18n::Lang;
use crate::trace::TraceEvent;
use crate::tuya_cloud_ext::DeviceFullInfo;
use crate::util::{civil_from_days, local_utc_offset_minutes, now_ms_u64};
use serde::Serialize;

/// Maximum lines retained in the in-RAM GUI Activity Log buffer (L1).
pub const MAX_ACTIVITY_LOG_LINES: usize = 500;
/// Maximum Activity Log lines embedded in a unified Bug Report (L3).
pub const BUG_REPORT_LOG_TAIL: usize = 250;
/// Maximum Flight Recorder spans embedded in a unified Bug Report (L3).
pub const BUG_REPORT_TRACE_TAIL: usize = 100;

// =========================================================================
// 1. STRUCTURED TECHNICAL INFO & REPORT DATA MODEL (PRESENTATION-AGNOSTIC)
// =========================================================================

/// Semantic status tone for a structured key/value row (rendered with colors in GUI or icons/text in CLI).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InfoStatus {
    #[default]
    Normal,
    Ok,
    Warn,
    Error,
    Muted,
}

/// One structured `key / value / status` telemetry row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InfoRow {
    pub key: String,
    pub value: String,
    pub status: InfoStatus,
}

impl InfoRow {
    pub fn new(key: impl Into<String>, value: impl Into<String>, status: InfoStatus) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            status,
        }
    }
}

/// A named section grouping related [`InfoRow`] entries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InfoSection {
    pub title: String,
    pub rows: Vec<InfoRow>,
}

impl InfoSection {
    pub fn new(title: impl Into<String>, rows: Vec<InfoRow>) -> Self {
        Self {
            title: title.into(),
            rows,
        }
    }
}

/// Presentation-agnostic structured document (Technical Info, Home Summary, Environment snapshot).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructuredDoc {
    pub title: String,
    pub subtitle: Option<String>,
    pub sections: Vec<InfoSection>,
}

impl StructuredDoc {
    /// Renders aligned plain text (ideal for `Ctrl+C`, `[Copy Info]`, CLI output, and `EDIT` fallback).
    pub fn to_plain_text(&self) -> String {
        let mut out = String::new();
        if !self.title.is_empty() {
            out.push_str(&self.title);
            out.push_str("\r\n");
        }
        if let Some(sub) = &self.subtitle {
            if !sub.is_empty() {
                out.push_str(sub);
                out.push_str("\r\n");
            }
        }
        for sec in &self.sections {
            if !out.is_empty() {
                out.push_str("\r\n");
            }
            out.push('[');
            out.push_str(&sec.title);
            out.push_str("]\r\n");
            let max_k = sec
                .rows
                .iter()
                .map(|r| r.key.chars().count())
                .max()
                .unwrap_or(14)
                .clamp(12, 22);
            for row in &sec.rows {
                let klen = row.key.chars().count();
                let pad = max_k.saturating_sub(klen);
                out.push_str(&row.key);
                for _ in 0..pad {
                    out.push(' ');
                }
                out.push_str(" : ");
                out.push_str(&row.value);
                out.push_str("\r\n");
            }
        }
        out.trim_end_matches(['\r', '\n']).to_string()
    }

    /// Renders clean GitHub-Flavored Markdown (used in Bug Reports and Markdown previews).
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        if !self.title.is_empty() {
            out.push_str("### ");
            out.push_str(&self.title);
            out.push('\n');
        }
        if let Some(sub) = &self.subtitle {
            if !sub.is_empty() {
                out.push_str(sub);
                out.push('\n');
            }
        }
        for sec in &self.sections {
            out.push_str("\n#### ");
            out.push_str(&sec.title);
            out.push('\n');
            for row in &sec.rows {
                out.push_str("- **");
                out.push_str(&row.key);
                out.push_str(":** ");
                out.push_str(&row.value);
                out.push('\n');
            }
        }
        out
    }
}

/// Summary input for one bulb inside the "All Bulbs" structured summary document.
#[derive(Clone, Debug)]
pub struct HomeBulbSummaryRow {
    pub index_1based: usize,
    pub name: String,
    pub watts: f64,
    pub rated_watts: f64,
    pub online: Option<bool>,
    pub power_on: bool,
    pub ip: String,
    pub wifi_mac: String,
    pub rssi_dbm: Option<i32>,
    pub time_zone: String,
}

/// Translates raw Tuya firmware DP identifiers (e.g. `rhythm_mode`, `sleep_mode`, `wakeup_mode`)
/// into clear, human-readable names in `PT-BR` or `EN`, with a clean `snake_case` -> `Title Case`
/// fallback for unknown vendor-specific firmware codes.
pub fn humanize_dp_name(code: &str, lang: Lang) -> String {
    let pt = lang == Lang::PtBr;
    let norm = code.trim().to_ascii_lowercase();
    let known = match norm.as_str() {
        "rhythm_mode" => Some(if pt { "Ritmo Circadiano" } else { "Circadian Rhythm" }),
        "sleep_mode" => Some(if pt { "Modo Dormir" } else { "Sleep Mode" }),
        "wakeup_mode" => Some(if pt { "Modo Despertar" } else { "Wake-Up Mode" }),
        "power_memory" => Some(if pt { "Memória Pós-Queda" } else { "Power-On Memory" }),
        "do_not_disturb" => Some(if pt { "Não Perturbe" } else { "Do Not Disturb" }),
        "switch_led" => Some(if pt { "Liga/Desliga" } else { "Power Switch" }),
        "work_mode" => Some(if pt { "Modo de Luz" } else { "Light Mode" }),
        "bright_value" | "bright_value_v2" => Some(if pt { "Brilho" } else { "Brightness" }),
        "temp_value" | "temp_value_v2" => Some(if pt { "Temperatura (K)" } else { "Color Temp" }),
        "colour_data" | "colour_data_v2" => Some(if pt { "Cor RGB" } else { "RGB Color" }),
        "scene_data" | "scene_data_v2" => Some(if pt { "Cenas" } else { "Scenes" }),
        "countdown" | "countdown_1" => Some(if pt { "Timer Regressivo" } else { "Countdown Timer" }),
        "music_data" => Some(if pt { "Sinc. Música" } else { "Music Sync" }),
        "control_data" => Some(if pt { "Controle Contínuo" } else { "Live Control" }),
        "dreamlight_scene_mode" => Some(if pt { "Cenas Dinâmicas" } else { "Dynamic Scenes" }),
        "dreamlightmic_music_data" => Some(if pt { "Música (Microfone)" } else { "Mic Music Sync" }),
        "switch_gradient" | "switch_off_gradient" => {
            Some(if pt { "Transição Suave" } else { "Fade Transition" })
        }
        "lightpixel_number_set" => Some(if pt { "Qtd. de Pixels" } else { "Pixel Count" }),
        "cycle_timing" => Some(if pt { "Agenda Cíclica" } else { "Cycle Schedule" }),
        "random_timing" => Some(if pt { "Agenda Aleatória" } else { "Random Schedule" }),
        "cur_power" => Some(if pt { "Potência (W)" } else { "Live Power (W)" }),
        "cur_voltage" => Some(if pt { "Tensão (V)" } else { "Voltage (V)" }),
        "cur_current" => Some(if pt { "Corrente (mA)" } else { "Current (mA)" }),
        "add_ele" => Some(if pt { "Energia Acumulada" } else { "Cumulative Energy" }),
        "min_brightness" => Some(if pt { "Brilho Mínimo" } else { "Min Brightness" }),
        "max_brightness" => Some(if pt { "Brilho Máximo" } else { "Max Brightness" }),
        "led_type" | "led_type_1" => Some(if pt { "Tipo de LED" } else { "LED Type" }),
        "night_light" | "night_mode" => Some(if pt { "Luz Noturna" } else { "Night Light" }),
        _ => None,
    };
    if let Some(label) = known {
        return label.to_string();
    }

    // Fallback: convert unknown snake_case/kebab-case identifiers into readable Title Case
    let mut words: Vec<String> = Vec::new();
    for part in norm.split(['_', '-']).filter(|p| !p.is_empty()) {
        if matches!(part, "v1" | "v2" | "v3") {
            words.push(part.to_string());
        } else if matches!(part, "rgb" | "cct" | "led" | "ble" | "lan" | "dp" | "dps" | "ir" | "rf" | "pir" | "mic") {
            words.push(part.to_ascii_uppercase());
        } else {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                let mut w = String::new();
                w.extend(first.to_uppercase());
                w.push_str(chars.as_str());
                words.push(w);
            }
        }
    }
    if words.is_empty() {
        code.trim().to_string()
    } else {
        words.join(" ")
    }
}

/// Builds a presentation-agnostic [`StructuredDoc`] for one bulb's technical details (`EN` / `PT-BR`).
pub fn build_device_info_doc(
    info: &DeviceFullInfo,
    live_pwr: Option<&PowerReading>,
    active_dp_keys: &[String],
    lang: Lang,
) -> StructuredDoc {
    let pt = lang == Lang::PtBr;

    let (online_lbl, online_st) = match info.online {
        Some(true) => ("Online", InfoStatus::Ok),
        Some(false) => ("Offline", InfoStatus::Warn),
        None => (
            if pt { "Não consultado (clique Atualizar Info)" } else { "Not queried (click Refresh Info)" },
            InfoStatus::Muted,
        ),
    };

    let (rssi_lbl, rssi_st) = match info.rssi_dbm {
        Some(dbm) => {
            let st = if dbm >= -67 {
                InfoStatus::Ok
            } else if dbm >= -78 {
                InfoStatus::Warn
            } else {
                InfoStatus::Error
            };
            (format!("{dbm} dBm ({})", info.rssi_quality), st)
        }
        None => (
            if pt { "Sem amostra (requer Tuya Dev / Atualizar Info)" } else { "No sample (requires Tuya Dev / Refresh Info)" }.to_string(),
            InfoStatus::Muted,
        ),
    };

    let (pwr_lbl, pwr_st) = match live_pwr {
        Some(r) => (
            format!("{:.2} W ({} · {})", r.watts, r.source_label, r.mode_label),
            if r.watts > info.standby_watts + 0.1 { InfoStatus::Ok } else { InfoStatus::Normal },
        ),
        None => (
            if pt {
                format!("Aguardando leitura ({:.1} W nominal · {:.1} W standby)", info.rated_watts, info.standby_watts)
            } else {
                format!("Waiting for reading ({:.1} W rated · {:.1} W standby)", info.rated_watts, info.standby_watts)
            },
            InfoStatus::Muted,
        ),
    };

    let has_hw_sensor = info.hardware_power_sensor || live_pwr.is_some_and(|r| r.is_hardware_sensor);
    let (sensor_lbl, sensor_st) = if has_hw_sensor {
        (
            if pt { "Sim (DP cur_power ativo)" } else { "Yes (hardware cur_power DP active)" },
            InfoStatus::Ok,
        )
    } else {
        (
            if pt { "Não (modelo LED calibrado)" } else { "No (calibrated LED model)" },
            InfoStatus::Muted,
        )
    };

    let mut numeric_dps: Vec<&str> = Vec::new();
    let mut named_dps: Vec<String> = Vec::new();
    for k in active_dp_keys {
        if !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()) {
            numeric_dps.push(k.as_str());
        } else if !k.is_empty() {
            let label = humanize_dp_name(k, lang);
            if !named_dps.contains(&label) {
                named_dps.push(label);
            }
        }
    }
    let dps_lbl = if !numeric_dps.is_empty() {
        numeric_dps.join(", ")
    } else if !named_dps.is_empty() {
        named_dps.join(", ")
    } else if pt {
        "Ainda não lido".to_string()
    } else {
        "Not read yet".to_string()
    };
    let extra_cloud_dps: Option<String> = if !numeric_dps.is_empty() && !named_dps.is_empty() {
        Some(named_dps.join(", "))
    } else {
        None
    };

    let tz_cloud = if info.time_zone.is_empty() {
        if pt { "Não sincronizado" } else { "Not synced" }.to_string()
    } else {
        info.time_zone.clone()
    };

    let sources = if info.cloud_sources.is_empty() {
        if pt { "Somente Local" } else { "Local Only" }.to_string()
    } else {
        info.cloud_sources.join(" + ").to_ascii_uppercase()
    };

    let mut sections = vec![
        InfoSection::new(
            if pt { "Identificação & Hardware" } else { "Identity & Hardware" },
            vec![
                InfoRow::new(
                    if pt { "Nome / Modelo" } else { "Name / Model" },
                    format!("{} · {}", info.name, if info.model.is_empty() { "-" } else { &info.model }),
                    InfoStatus::Normal,
                ),
                InfoRow::new(
                    if pt { "Produto / Cat." } else { "Product / Cat." },
                    format!(
                        "{} · {} · {}",
                        if info.product_name.is_empty() { "-" } else { &info.product_name },
                        if info.product_key.is_empty() { "-" } else { &info.product_key },
                        if info.category.is_empty() { "-" } else { &info.category },
                    ),
                    InfoStatus::Normal,
                ),
                InfoRow::new(
                    "Device ID / UUID",
                    format!(
                        "{} · {}",
                        if info.device_id.is_empty() { "<vazio>" } else { &info.device_id },
                        if info.uuid.is_empty() { "-" } else { &info.uuid },
                    ),
                    if info.device_id.is_empty() { InfoStatus::Warn } else { InfoStatus::Normal },
                ),
                InfoRow::new(
                    if pt { "Firmware / Chave" } else { "Firmware / Key" },
                    format!(
                        "FW {} · {}",
                        if info.firmware_version.is_empty() { "-" } else { &info.firmware_version },
                        if info.local_key_configured {
                            if pt { "Local Key OK (protegida)" } else { "Local Key OK (protected)" }
                        } else if pt {
                            "Local Key ausente"
                        } else {
                            "Local Key missing"
                        },
                    ),
                    if info.local_key_configured { InfoStatus::Ok } else { InfoStatus::Warn },
                ),
            ],
        ),
        InfoSection::new(
            if pt { "Rede & Conectividade" } else { "Network & Connectivity" },
            vec![
                InfoRow::new("Status", online_lbl, online_st),
                InfoRow::new(
                    "LAN IP : Porta",
                    format!(
                        "{} (v{})",
                        if info.lan_ip_port.is_empty() {
                            if pt { "<não descoberto>" } else { "<not discovered>" }
                        } else {
                            &info.lan_ip_port
                        },
                        info.protocol_version,
                    ),
                    if info.lan_ip_port.is_empty() { InfoStatus::Muted } else { InfoStatus::Ok },
                ),
                InfoRow::new(
                    "Wi-Fi / BLE MAC",
                    format!(
                        "Wi-Fi: {} · BLE: {}",
                        if info.wifi_mac.is_empty() { "-" } else { &info.wifi_mac },
                        if info.ble_mac.is_empty() { "-" } else { &info.ble_mac },
                    ),
                    InfoStatus::Normal,
                ),
                InfoRow::new(
                    if pt { "Sinal Wi-Fi (RSSI)" } else { "Wi-Fi Signal (RSSI)" },
                    rssi_lbl,
                    rssi_st,
                ),
                InfoRow::new(
                    if pt { "IP Público (WAN)" } else { "Public IP (WAN)" },
                    if info.wan_ip.is_empty() { "-" } else { &info.wan_ip },
                    InfoStatus::Muted,
                ),
                InfoRow::new(
                    if pt { "Fuso Horário" } else { "Time Zone" },
                    format!(
                        "{}: {} · PC: {} ({})",
                        if pt { "Lâmpada" } else { "Bulb" },
                        tz_cloud,
                        info.local_time_zone,
                        info.local_utc_offset
                    ),
                    InfoStatus::Normal,
                ),
            ],
        ),
        InfoSection::new(
            if pt { "Energia, Nuvem & Perfil DP" } else { "Power, Cloud & DP Profile" },
            vec![
                InfoRow::new(if pt { "Potência Atual" } else { "Live Power" }, pwr_lbl, pwr_st),
                InfoRow::new(if pt { "Medidor Hardware" } else { "Wattmeter Sensor" }, sensor_lbl, sensor_st),
                InfoRow::new(if pt { "DPs Ativos" } else { "Active DPs" }, dps_lbl, InfoStatus::Normal),
                InfoRow::new(
                    if pt { "Nuvem / Região" } else { "Cloud / Region" },
                    format!("{sources} · {} ({})", info.cloud_region, info.cloud_endpoint),
                    InfoStatus::Normal,
                ),
                InfoRow::new(
                    if pt { "Perfil DP" } else { "DP Profile" },
                    info.dp_profile_summary.clone(),
                    InfoStatus::Muted,
                ),
            ],
        ),
    ];

    if let Some(extra) = extra_cloud_dps {
        if let Some(sec) = sections.get_mut(2) {
            sec.rows.insert(
                3,
                InfoRow::new(
                    if pt { "Recursos do Firmware" } else { "Firmware Features" },
                    extra,
                    InfoStatus::Muted,
                ),
            );
        }
    }

    if !info.notes.is_empty() {
        let note_rows = info
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| InfoRow::new(format!("{} {}", if pt { "Nota" } else { "Note" }, i + 1), n.clone(), InfoStatus::Muted))
            .collect();
        sections.push(InfoSection::new(if pt { "Observações" } else { "Notes" }, note_rows));
    }

    StructuredDoc {
        title: if pt {
            format!("Perfil Técnico — {}", info.name)
        } else {
            format!("Technical Profile — {}", info.name)
        },
        subtitle: None,
        sections,
    }
}

/// Builds a presentation-agnostic [`StructuredDoc`] for the "All Bulbs" overview (`EN` / `PT-BR`).
pub fn build_home_summary_doc(
    tariff: f64,
    currency: &str,
    local_tz: &str,
    local_utc: &str,
    bulbs: &[HomeBulbSummaryRow],
    lang: Lang,
) -> StructuredDoc {
    let pt = lang == Lang::PtBr;
    let rate_str = format!("{}/kWh", format_energy_cost(tariff, currency, false));
    let mut sections = vec![InfoSection::new(
        if pt { "Resumo da Casa" } else { "Home Summary" },
        vec![
            InfoRow::new(
                if pt { "Lâmpadas Salvas" } else { "Saved Bulbs" },
                bulbs.len().to_string(),
                InfoStatus::Ok,
            ),
            InfoRow::new(if pt { "Tarifa" } else { "Energy Rate" }, rate_str, InfoStatus::Normal),
            InfoRow::new(
                if pt { "Fuso do Sistema" } else { "System Time Zone" },
                format!("{local_tz} ({local_utc})"),
                InfoStatus::Normal,
            ),
        ],
    )];

    let mut bulb_rows = Vec::with_capacity(bulbs.len());
    for b in bulbs {
        let ip_disp = if b.ip.is_empty() { "-" } else { b.ip.as_str() };
        let mac_disp = if b.wifi_mac.is_empty() { "-" } else { b.wifi_mac.as_str() };
        let rssi_disp = b.rssi_dbm.map(|v| format!("{v} dBm")).unwrap_or_else(|| "-".to_string());
        let st = match (b.online, b.power_on) {
            (Some(false), _) => InfoStatus::Warn,
            (_, true) => InfoStatus::Ok,
            _ => InfoStatus::Normal,
        };
        let state_word = match (b.online, b.power_on) {
            (Some(false), _) => "Offline",
            (_, true) => if pt { "Ligada" } else { "ON" },
            _ => if pt { "Desligada" } else { "OFF" },
        };
        bulb_rows.push(InfoRow::new(
            format!("{}. {}", b.index_1based, b.name),
            format!(
                "{state_word} · {:.2} W ({:.0} W) · LAN {} · MAC {} · RSSI {}",
                b.watts, b.rated_watts, ip_disp, mac_disp, rssi_disp
            ),
            st,
        ));
    }
    if !bulb_rows.is_empty() {
        sections.push(InfoSection::new(
            if pt { "Dispositivos" } else { "Devices" },
            bulb_rows,
        ));
    }

    StructuredDoc {
        title: if pt { "Visão Geral das Lâmpadas" } else { "All Bulbs Overview" }.to_string(),
        subtitle: Some(
            if pt {
                "Selecione uma lâmpada em [Alvo:] acima para ver todos os campos técnicos e calibrar watts."
            } else {
                "Select an individual bulb in [Target:] above to inspect all technical fields and calibrate watts."
            }
            .to_string(),
        ),
        sections,
    }
}

// =========================================================================
// 2. STANDARDS-ALIGNED LOGGING (RFC 3339 · RFC 5424 · OWASP CWE-117)
// =========================================================================

/// RFC 5424-inspired structured severity levels for activity and bug report logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LogSeverity {
    Info,
    Warn,
    Error,
    Sec,
}

impl LogSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Sec => "SEC",
        }
    }
}

/// One structured activity log record kept in RAM (supports both compact GUI view and RFC 3339 export).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    pub rfc3339: String,
    pub hms_ms: String,
    pub severity: LogSeverity,
    pub component: &'static str,
    pub message: String,
}

impl LogEntry {
    /// Creates a new sanitized log entry with automatic severity and component classification.
    pub fn from_raw(raw_msg: &str) -> Self {
        let clean = sanitize_log_message(raw_msg);
        let (severity, component) = infer_severity_and_tag(&clean);
        let (rfc3339, hms_ms, _) = now_timestamps();
        Self {
            rfc3339,
            hms_ms,
            severity,
            component,
            message: clean,
        }
    }

    /// Compact GUI display line: `[HH:MM:SS.mmm] [TAG] message` (avoids cluttering the log pane).
    pub fn format_gui_line(&self) -> String {
        if self.message.starts_with('[') {
            format!("[{}] {}", self.hms_ms, self.message)
        } else {
            format!("[{}] [{}] {}", self.hms_ms, self.component, self.message)
        }
    }

    /// Standards-aligned export line (RFC 3339 + RFC 5424 severity + component + PII redaction).
    pub fn format_redacted_export_line(&self) -> String {
        let msg = redact_diagnostics_text(&self.message);
        format!(
            "{} [{}] [{}] {}",
            self.rfc3339,
            self.severity.as_str(),
            self.component,
            msg
        )
    }
}

/// Formats a Unix millisecond timestamp + local UTC offset into `(rfc3339, hms_ms, file_stamp)`.
pub fn format_timestamps_from_unix_ms(unix_ms: u64, offset_min: i32) -> (String, String, String) {
    let ms = (unix_ms % 1000) as u16;
    let total_secs = (unix_ms / 1000) as i64 + (offset_min as i64) * 60;
    let days = total_secs.div_euclid(86_400);
    let rem = total_secs.rem_euclid(86_400);
    let hour = (rem / 3600) as u8;
    let min = ((rem % 3600) / 60) as u8;
    let sec = (rem % 60) as u8;
    let (year, month, day, _) = civil_from_days(days);

    let off_str = if offset_min == 0 {
        "Z".to_string()
    } else {
        let sign = if offset_min > 0 { '+' } else { '-' };
        let abs = offset_min.unsigned_abs();
        format!("{sign}{:02}:{:02}", abs / 60, abs % 60)
    };
    let rfc3339 = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{ms:03}{off_str}");
    let hms_ms = format!("{hour:02}:{min:02}:{sec:02}.{ms:03}");
    let file_stamp = format!("{year:04}{month:02}{day:02}_{hour:02}{min:02}{sec:02}");
    (rfc3339, hms_ms, file_stamp)
}

/// Returns current local `(rfc3339, hms_ms, YYYYMMDD_HHMMSS)` with zero external crates.
pub fn now_timestamps() -> (String, String, String) {
    format_timestamps_from_unix_ms(now_ms_u64(), local_utc_offset_minutes())
}

/// Returns the default suggested filename for saved bug reports:
/// `SmartBulb-LAN_BugReport_YYYYMMDD_HHMMSS.txt`.
pub fn default_bug_report_filename() -> String {
    let (_, _, stamp) = now_timestamps();
    format!("SmartBulb-LAN_BugReport_{stamp}.txt")
}

/// OWASP CWE-117 log-injection defense: strips ANSI escape sequences, normalizes CR/LF/TAB to
/// single spaces, and drops ASCII/C1 control characters so untrusted inputs cannot forge log lines.
pub fn sanitize_log_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(512));
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Strip ANSI CSI (`\x1b[...letter`) or 2-byte escape sequence
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for nc in chars.by_ref() {
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
            continue;
        }
        if matches!(c, '\r' | '\n' | '\t') {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if c.is_control() {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Case-insensitive whole-word ASCII matcher (prevents `"disabled"`/`"enabled"` from matching
/// `"ble"`, `"language"` from matching `"lan"`, or `"total"`/`"rotate"` from matching `"ota"`).
fn contains_ascii_word(haystack_lower: &str, word_lower: &str) -> bool {
    if word_lower.is_empty() || haystack_lower.len() < word_lower.len() {
        return false;
    }
    let bytes = haystack_lower.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack_lower[start..].find(word_lower) {
        let idx = start + rel;
        let end = idx + word_lower.len();
        let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Infers RFC 5424 severity and a concise component tag (`LAN`, `CLOUD`, `BLE`, `SYNC`, `AI-GUARD`, `ERR`, ...)
/// from existing free-form log messages.
pub fn infer_severity_and_tag(msg: &str) -> (LogSeverity, &'static str) {
    let low = msg.to_ascii_lowercase();

    let severity = if low.contains("lockout")
        || low.contains("err_human_only")
        || low.contains("blocked")
        || low.contains("revoked")
        || low.contains("rejected untrusted")
        || low.contains("security")
        || low.contains("2fa")
    {
        LogSeverity::Sec
    } else if low.contains("error")
        || low.contains("failed")
        || low.contains("erro:")
        || low.contains("falha")
        || low.contains("could not")
        || low.contains("timed out")
        || low.contains("timeout")
    {
        LogSeverity::Error
    } else if low.contains("warn")
        || low.contains("circuit")
        || low.contains("paused")
        || low.contains("429")
        || contains_ascii_word(&low, "waf")
        || low.contains("offline")
        || low.contains("cooldown")
    {
        LogSeverity::Warn
    } else {
        LogSeverity::Info
    };

    let component = if low.contains("governor")
        || low.contains("err_human_only")
        || low.contains("ai-guard")
        || low.contains("lockout")
        || low.contains("[ai]")
        || low.contains("2fa")
        || low.contains("bridge")
    {
        "AI-GUARD"
    } else if low.contains("live sync")
        || low.contains("omnipulse")
        || low.contains("sync specs")
        || contains_ascii_word(&low, "crdt")
        || low.contains("pulse")
    {
        "SYNC"
    } else if contains_ascii_word(&low, "ble")
        || low.contains("bluetooth")
        || contains_ascii_word(&low, "gatt")
    {
        "BLE"
    } else if low.contains("energy")
        || low.contains("energia")
        || low.contains("watt")
        || low.contains("kwh")
    {
        "ENERGY"
    } else if low.contains("cloud")
        || low.contains("openapi")
        || low.contains("tuya dev")
        || contains_ascii_word(&low, "qr")
        || contains_ascii_word(&low, "waf")
        || low.contains("429")
        || low.contains("firmware")
        || contains_ascii_word(&low, "ota")
    {
        "CLOUD"
    } else if contains_ascii_word(&low, "lan")
        || low.contains("scan")
        || contains_ascii_word(&low, "udp")
        || contains_ascii_word(&low, "tcp")
        || low.contains("v3.3")
        || low.contains("v3.4")
        || low.contains("v3.5")
    {
        "LAN"
    } else if low.contains("config")
        || low.contains("export")
        || low.contains("import")
        || low.contains("backup")
        || low.contains("dpapi")
        || low.contains("vault")
    {
        "CFG"
    } else if severity == LogSeverity::Error {
        "ERR"
    } else {
        "APP"
    };

    (severity, component)
}

// =========================================================================
// 3. HARDENED PII & SECRET REDACTION (OWASP LOGGING / NIST SP 800-92 / LGPD)
// =========================================================================

fn looks_like_ipv4(tok: &str) -> bool {
    let base = tok.split(':').next().unwrap_or(tok);
    if base == "127.0.0.1" || base == "0.0.0.0" {
        return false; // Non-sensitive loopback / unspecified demo address
    }
    let parts: Vec<&str> = base.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
}

fn looks_like_mac(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    let sep = bytes[2];
    if sep != b':' && sep != b'-' {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if i % 3 == 2 {
            if b != sep {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn looks_like_ipv6(tok: &str) -> bool {
    let trimmed = tok.trim_matches(|c| matches!(c, '[' | ']'));
    if trimmed == "::1" || trimmed == "::" || trimmed.len() < 6 {
        return false;
    }
    let colons = trimmed.bytes().filter(|&b| b == b':').count();
    if !(2..=7).contains(&colons) {
        return false;
    }
    // Avoid matching timestamps like `12:34:56` (which have 2 colons, 3 2-digit decimal groups, no `::`)
    if colons == 2 && !trimmed.contains("::") {
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() == 3
            && parts[0].len() == 2
            && parts[1].len() == 2
            && parts[2].split('.').next().is_some_and(|s| s.len() == 2)
            && parts[0].bytes().all(|b| b.is_ascii_digit())
            && parts[1].bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
    }
    // Exclude standard MAC addresses (handled separately)
    if looks_like_mac(trimmed) {
        return false;
    }
    // Must contain only hex digits, `:`, or `.` (IPv4-mapped IPv6)
    trimmed
        .bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        && (trimmed.contains("::") || colons >= 3)
}

fn looks_like_2fa_code(tok: &str) -> bool {
    let b = tok.as_bytes();
    b.len() == 14
        && b[4] == b'-'
        && b[9] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, &ch)| i == 4 || i == 9 || ch.is_ascii_uppercase() || ch.is_ascii_digit())
}

fn looks_like_email(tok: &str) -> bool {
    let Some((local, domain)) = tok.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
        && domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

fn looks_like_tuya_id_or_key(tok: &str) -> bool {
    let len = tok.len();
    if !(16..=64).contains(&len)
        || !tok
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return false;
    }
    // Don't redact known harmless uppercase enum/error/timestamp tokens (e.g. `SmartBulb-LAN_BugReport`, `WDA_EXCLUDEFROMCAPTURE`)
    if tok.starts_with("ERR_") || tok.starts_with("WDA_") || tok.starts_with("SmartBulb-LAN") {
        return false;
    }
    let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = tok.bytes().any(|b| b.is_ascii_alphabetic());
    // Pure hex >= 16 chars OR mixed alnum >= 18 chars (Tuya Device IDs, UUIDs, Local Keys, tokens)
    (tok.bytes().all(|b| b.is_ascii_hexdigit()) && len >= 16)
        || (has_digit && has_alpha && len >= 18)
}

/// Scrubs Windows (`C:\Users\<name>\...`) and Unix (`/home/<name>/...`, `/Users/<name>/...`)
/// home directory segments so local OS usernames never leak in bug reports.
fn redact_os_user_paths(input: &str) -> String {
    let mut out = input.to_string();
    for prefix in [
        "\\users\\",
        "/users/",
        "/home/",
        "\\home\\",
    ] {
        let mut search = 0usize;
        loop {
            let lower = out[search..].to_ascii_lowercase();
            let Some(rel) = lower.find(prefix) else {
                break;
            };
            let user_start = search + rel + prefix.len();
            if user_start >= out.len() {
                break;
            }
            let end = out[user_start..]
                .find(['\\', '/', ' ', '\t', '\r', '\n', '"', '\'', ')', ',', ';'])
                .map(|i| user_start + i)
                .unwrap_or(out.len());
            let seg = &out[user_start..end];
            if !seg.is_empty() && seg != "<USER>" && seg != "Public" && seg != "Default" {
                out.replace_range(user_start..end, "<USER>");
                search = user_start + "<USER>".len();
            } else {
                search = end;
            }
        }
    }
    out
}

/// Scrubs extra secret `key=value` pairs (beyond `trace::redact_trace_detail`), then masks
/// OS user paths, emails, 2FA codes, MACs, IPv4, IPv6, Device IDs, Local Keys & long tokens.
pub fn redact_diagnostics_text(raw: &str) -> String {
    let mut pre = crate::trace::redact_secret_kv(raw);
    for marker in [
        "ssid=",
        "wifi_pwd=",
        "access_id=",
        "uid=",
        "client_id=",
        "user_code=",
        "code=",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = pre[search_from..].to_ascii_lowercase().find(marker) {
            let start = search_from + rel + marker.len();
            let end = pre[start..]
                .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '"' | '\'' | '}' | ')'))
                .map(|i| start + i)
                .unwrap_or(pre.len());
            if end > start {
                pre.replace_range(start..end, "***");
                search_from = start + 3;
            } else {
                search_from = start;
            }
        }
    }
    pre = redact_os_user_paths(&pre);

    let mut out = String::with_capacity(pre.len());
    let mut word = String::new();
    let flush = |w: &mut String, dst: &mut String| {
        if w.is_empty() {
            return;
        }
        if looks_like_email(w) {
            dst.push_str("[REDACTED_EMAIL]");
        } else if looks_like_2fa_code(w) {
            dst.push_str("[REDACTED_2FA]");
        } else if looks_like_mac(w) {
            dst.push_str("[REDACTED_MAC]");
        } else if looks_like_ipv4(w) {
            dst.push_str("[REDACTED_IP]");
        } else if looks_like_ipv6(w) {
            dst.push_str("[REDACTED_IPV6]");
        } else if looks_like_tuya_id_or_key(w) {
            dst.push_str("[REDACTED_ID]");
        } else {
            dst.push_str(w);
        }
        w.clear();
    };
    for ch in pre.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | ':' | '-' | '_' | '@' | '+') {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

// =========================================================================
// 4. UNIFIED REDACTED BUG REPORT GENERATOR (GUI + CLI)
// =========================================================================

/// Input snapshot for [`build_unified_bug_report`], shared cleanly by Windows GUI and cross-OS CLI.
pub struct BugReportInput {
    pub os_label: String,
    pub display_scale_pct: Option<u32>,
    pub theme: String,
    pub language_pref: String,
    pub language_active: String,
    pub transport_via: String,
    pub sync_via: String,
    pub protocol_version: String,
    pub bulb_count: usize,
    pub profile_summary: String,
    pub live_sync: bool,
    pub energy_monitoring: bool,
    pub global_hotkeys: bool,
    pub start_with_windows: Option<bool>,
    pub demo_mode: bool,
    pub win32_handles: Option<(u32, u32)>,
    pub governor: Option<AiGovernorSnapshot>,
    pub log_entries: Vec<LogEntry>,
    pub trace_events: Vec<TraceEvent>,
}

/// Builds the unified, standards-aligned, 100% redacted Bug Report (`.txt` / Markdown).
pub fn build_unified_bug_report(input: &BugReportInput) -> String {
    let (generated_rfc3339, _, _) = now_timestamps();
    let tz_id = crate::util::local_timezone_id();
    let tz_off = crate::util::local_utc_offset_label();

    let mut env_rows = vec![
        InfoRow::new("Version", format!("v{} ({})", env!("CARGO_PKG_VERSION"), input.os_label), InfoStatus::Normal),
        InfoRow::new("Generated", format!("{generated_rfc3339} ({tz_id} / {tz_off})"), InfoStatus::Normal),
        InfoRow::new("Log Standards", "RFC 3339 | RFC 5424 | OWASP CWE-117 | PII-Redacted", InfoStatus::Ok),
    ];
    if let Some(scale) = input.display_scale_pct {
        env_rows.push(InfoRow::new(
            "UI",
            format!("Scale={scale}% | Theme={} | Language={} (active: {})", input.theme, input.language_pref, input.language_active),
            InfoStatus::Normal,
        ));
    } else {
        env_rows.push(InfoRow::new(
            "UI",
            format!("Theme={} | Language={} (active: {})", input.theme, input.language_pref, input.language_active),
            InfoStatus::Normal,
        ));
    }
    env_rows.push(InfoRow::new(
        "Transport",
        format!(
            "Via=`{}` | Sync=`{}` | Proto=`{}` | Bulbs={}",
            input.transport_via, input.sync_via, input.protocol_version, input.bulb_count
        ),
        InfoStatus::Normal,
    ));
    env_rows.push(InfoRow::new(
        "Active Profile",
        format!("`{}`", redact_diagnostics_text(&input.profile_summary)),
        InfoStatus::Normal,
    ));
    let startup_txt = match input.start_with_windows {
        Some(v) => format!(" | StartWithWindows={v}"),
        None => String::new(),
    };
    env_rows.push(InfoRow::new(
        "Options",
        format!(
            "LiveSync={} | EnergyMonitor={} | GlobalHotkeys={}{startup_txt} | Demo={}",
            input.live_sync, input.energy_monitoring, input.global_hotkeys, input.demo_mode
        ),
        InfoStatus::Normal,
    ));
    if let Some((gdi, user)) = input.win32_handles {
        env_rows.push(InfoRow::new("Win32 Handles", format!("GDI={gdi} | USER={user}"), InfoStatus::Normal));
    }
    if let Some(gov) = &input.governor {
        let cb_state = if gov.cloud_circuit_open_secs > 0 {
            format!("OPEN ({}s remaining)", gov.cloud_circuit_open_secs)
        } else {
            "CLOSED".to_string()
        };
        env_rows.push(InfoRow::new(
            "Safety Governor",
            format!(
                "Cmd={}/{} | HwWritesHr={}/{} | CloudOptIn={} ({}/{}) | Blocked={} | CloudCircuitBreaker={cb_state}",
                gov.commands_session,
                gov.commands_session_max,
                gov.hw_writes_hour,
                gov.hw_writes_hour_max,
                gov.allow_cloud,
                gov.cloud_calls_session,
                gov.cloud_calls_session_max,
                gov.blocked_total,
            ),
            if gov.cloud_circuit_open_secs > 0 { InfoStatus::Warn } else { InfoStatus::Ok },
        ));
    }

    let env_doc = StructuredDoc {
        title: "SmartBulb-LAN Redacted Bug Report".to_string(),
        subtitle: Some(
            "Privacy guarantee: LAN/WAN IPs, IPv6, MACs, Device IDs, Local Keys, SSIDs, Wi-Fi passwords, Cloud tokens, OS usernames, emails & 2FA codes are automatically redacted."
                .to_string(),
        ),
        sections: vec![InfoSection::new("Environment", env_rows)],
    };

    let mut out = env_doc.to_markdown();

    // Activity Log section (last BUG_REPORT_LOG_TAIL lines)
    let log_start = input.log_entries.len().saturating_sub(BUG_REPORT_LOG_TAIL);
    let log_slice = &input.log_entries[log_start..];
    out.push_str(&format!(
        "\n#### Activity Log (last {} of {} buffered, auto-redacted)\n```log\n",
        log_slice.len(),
        input.log_entries.len()
    ));
    if log_slice.is_empty() {
        out.push_str("(no GUI activity log entries in this process)\n");
    } else {
        for entry in log_slice {
            out.push_str(&entry.format_redacted_export_line());
            out.push('\n');
        }
    }
    out.push_str("```\n");

    // Causal Flight Recorder section (last BUG_REPORT_TRACE_TAIL spans)
    let tr_start = input.trace_events.len().saturating_sub(BUG_REPORT_TRACE_TAIL);
    let tr_slice = &input.trace_events[tr_start..];
    out.push_str(&format!(
        "\n#### Causal Flight Recorder (last {} spans, RAM-only, auto-redacted)\n```log\n",
        tr_slice.len()
    ));
    if tr_slice.is_empty() {
        out.push_str("(no causal spans recorded yet)\n");
    } else {
        for ev in tr_slice {
            let status = if ev.ok { "OK " } else { "ERR" };
            let ms_off = ev.ts_us as f64 / 1000.0;
            let dur_ms = ev.dur_us as f64 / 1000.0;
            let clean_op = redact_diagnostics_text(&sanitize_log_message(&ev.op));
            let clean_det = redact_diagnostics_text(&sanitize_log_message(&ev.detail));
            if clean_det.is_empty() {
                out.push_str(&format!(
                    "#{:04} [+{ms_off:8.1}ms | {dur_ms:6.2}ms] [{status}] [{stage}] {clean_op}\n",
                    ev.seq,
                    stage = ev.stage,
                ));
            } else {
                out.push_str(&format!(
                    "#{:04} [+{ms_off:8.1}ms | {dur_ms:6.2}ms] [{status}] [{stage}] {clean_op} - {clean_det}\n",
                    ev.seq,
                    stage = ev.stage,
                ));
            }
        }
    }
    out.push_str("```\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rfc3339_timestamps_and_filename() {
        // 2024-01-01 00:00:00.250 UTC at UTC-03:00 -> 2023-12-31T21:00:00.250-03:00
        let (rfc, hms, stamp) = format_timestamps_from_unix_ms(1_704_067_200_250, -180);
        assert_eq!(rfc, "2023-12-31T21:00:00.250-03:00");
        assert_eq!(hms, "21:00:00.250");
        assert_eq!(stamp, "20231231_210000");

        let (rfc_z, _, _) = format_timestamps_from_unix_ms(1_704_067_200_005, 0);
        assert_eq!(rfc_z, "2024-01-01T00:00:00.005Z");

        let fname = default_bug_report_filename();
        assert!(fname.starts_with("SmartBulb-LAN_BugReport_"));
        assert!(fname.ends_with(".txt"));
    }

    #[test]
    fn test_cwe117_log_injection_sanitization() {
        let evil = "Bulb renamed\r\n2026-12-13T00:00:00Z [INFO] [APP] Fake injected line\x1b[31mRED\x1b[0m\x07";
        let clean = sanitize_log_message(evil);
        assert!(!clean.contains('\n'), "Newline survived: {clean:?}");
        assert!(!clean.contains('\r'), "CR survived: {clean:?}");
        assert!(!clean.contains('\x1b'), "ANSI ESC survived: {clean:?}");
        assert!(!clean.contains('\x07'), "Control bell survived: {clean:?}");
        assert!(clean.contains("Bulb renamed"));
        assert!(clean.contains("RED"));
    }

    #[test]
    fn test_expanded_pii_redaction_covers_all_sensitive_classes() {
        let sample = concat!(
            "LAN 192.168.1.50:6668 IPv6 2001:db8::8a2e:370:7334 MAC AA:BB:CC:DD:EE:FF ",
            "dev=eb1234567890abcdef12 local_key=0123456789abcdef wan=203.0.113.42 ",
            "token=secretTok999999999 ssid=MyHomeWiFi wifi_pwd=SuperPass! ",
            "path=C:\\Users\\AliceSecret\\AppData\\smartbulb_config.json ",
            "unix=/home/bobuser/.config/sb.json email=alice.smith@example.org ",
            "pin=K7M9-P4QX-8W2N demo=127.0.0.1:54321 ts=14:25:36"
        );
        let clean = redact_diagnostics_text(sample);
        for forbidden in [
            "192.168.1.50",
            "2001:db8::8a2e:370:7334",
            "AA:BB:CC:DD:EE:FF",
            "eb1234567890abcdef12",
            "0123456789abcdef",
            "203.0.113.42",
            "secretTok999999999",
            "MyHomeWiFi",
            "SuperPass!",
            "AliceSecret",
            "bobuser",
            "alice.smith@example.org",
            "K7M9-P4QX-8W2N",
        ] {
            assert!(!clean.contains(forbidden), "Sensitive token '{forbidden}' leaked in: {clean}");
        }
        assert!(clean.contains("[REDACTED_IP]"));
        assert!(clean.contains("[REDACTED_IPV6]"));
        assert!(clean.contains("[REDACTED_MAC]"));
        assert!(clean.contains("[REDACTED_ID]"));
        assert!(clean.contains("[REDACTED_EMAIL]"));
        assert!(clean.contains("[REDACTED_2FA]"));
        assert!(clean.contains("C:\\Users\\<USER>\\AppData"));
        assert!(clean.contains("/home/<USER>/.config"));
        // Non-sensitive demo loopback & wall-clock time preserved
        assert!(clean.contains("127.0.0.1"));
        assert!(clean.contains("14:25:36"));
    }

    #[test]
    fn test_log_entry_classification_and_unified_bug_report() {
        let e1 = LogEntry::from_raw("Connected LAN v3.5 at 192.168.1.25:6668");
        assert_eq!(e1.severity, LogSeverity::Info);
        assert_eq!(e1.component, "LAN");
        let exp1 = e1.format_redacted_export_line();
        assert!(exp1.contains("[INFO] [LAN]"));
        assert!(!exp1.contains("192.168.1.25"));

        let e2 = LogEntry::from_raw("SECURITY LOCKOUT: 5 invalid 2FA attempts");
        assert_eq!(e2.severity, LogSeverity::Sec);
        assert_eq!(e2.component, "AI-GUARD");

        // Whole-word guard: "disabled"/"enabled" must NOT trigger [BLE], "Language" must NOT trigger [LAN], "total" must NOT trigger [CLOUD] (ota)
        let e_eng_off = LogEntry::from_raw("Energy monitoring disabled: live sampling & disk writes paused");
        assert_eq!(e_eng_off.component, "ENERGY");
        let e_eng_on = LogEntry::from_raw("Energy monitoring enabled: live wattage tracking resumed");
        assert_eq!(e_eng_on.component, "ENERGY");
        let e_lang = LogEntry::from_raw("Language switched to PT-BR");
        assert_eq!(e_lang.component, "APP");
        let e_ble = LogEntry::from_raw("BLE GATT probe ok");
        assert_eq!(e_ble.component, "BLE");

        let report = build_unified_bug_report(&BugReportInput {
            os_label: "Windows x86_64".to_string(),
            display_scale_pct: Some(100),
            theme: "dark".to_string(),
            language_pref: "auto".to_string(),
            language_active: "pt-br".to_string(),
            transport_via: "lan".to_string(),
            sync_via: "auto".to_string(),
            protocol_version: "3.5".to_string(),
            bulb_count: 2,
            profile_summary: "v2 RGBCCT".to_string(),
            live_sync: true,
            energy_monitoring: true,
            global_hotkeys: false,
            start_with_windows: Some(false),
            demo_mode: false,
            win32_handles: Some((45, 22)),
            governor: Some(AiGovernorSnapshot::default()),
            log_entries: vec![e1, e2],
            trace_events: vec![TraceEvent {
                seq: 1,
                trace_id: 1,
                span_id: 1,
                parent_span: 0,
                ts_us: 12_500,
                dur_us: 4_200,
                stage: "wire.codec",
                op: "lan_set_dps".to_string(),
                ok: true,
                detail: "ip=192.168.1.25 ret=0".to_string(),
            }],
        });
        assert!(report.contains("SmartBulb-LAN Redacted Bug Report"));
        assert!(report.contains("RFC 3339"));
        assert!(report.contains("Causal Flight Recorder"));
        assert!(!report.contains("192.168.1.25"));
    }

    #[test]
    fn test_structured_doc_plain_text_and_markdown() {
        let doc = build_home_summary_doc(
            0.85,
            "R$",
            "America/Sao_Paulo",
            "UTC-03:00",
            &[HomeBulbSummaryRow {
                index_1based: 1,
                name: "Quarto".to_string(),
                watts: 6.5,
                rated_watts: 9.0,
                online: Some(true),
                power_on: true,
                ip: "192.168.0.10".to_string(),
                wifi_mac: "AA:BB:CC:DD:EE:FF".to_string(),
                rssi_dbm: Some(-52),
                time_zone: "-03:00".to_string(),
            }],
            Lang::PtBr,
        );
        let plain = doc.to_plain_text();
        assert!(plain.contains("[Resumo da Casa]"));
        assert!(plain.contains("1. Quarto"));
        let md = doc.to_markdown();
        assert!(md.contains("#### Resumo da Casa"));
    }

    #[test]
    fn test_humanize_dp_name_translates_and_titlecases_fallback() {
        assert_eq!(humanize_dp_name("rhythm_mode", Lang::PtBr), "Ritmo Circadiano");
        assert_eq!(humanize_dp_name("sleep_mode", Lang::PtBr), "Modo Dormir");
        assert_eq!(humanize_dp_name("wakeup_mode", Lang::PtBr), "Modo Despertar");
        assert_eq!(humanize_dp_name("power_memory", Lang::PtBr), "Memória Pós-Queda");
        assert_eq!(humanize_dp_name("rhythm_mode", Lang::En), "Circadian Rhythm");
        assert_eq!(humanize_dp_name("sleep_mode", Lang::En), "Sleep Mode");
        assert_eq!(humanize_dp_name("wakeup_mode", Lang::En), "Wake-Up Mode");
        // Unknown vendor snake_case falls back cleanly without raw underscores
        assert_eq!(humanize_dp_name("fade_in_speed_v2", Lang::PtBr), "Fade In Speed v2");
        assert_eq!(humanize_dp_name("custom_rgb_effect", Lang::En), "Custom RGB Effect");
    }
}
