mod args;
mod cmd_creative;
mod cmd_gui;
mod mcp;
mod transport;

use args::{parse_cli_flags, parse_u32_range, print_help, validate_cli_dp_id};
use cmd_creative::{
    handle_anchor, handle_cloud_lock, handle_cloud_pulse, handle_device_info, handle_energy,
    handle_energy_config, handle_insights, handle_qr_scene_run, handle_qr_scenes,
    handle_queue_state,
};
use cmd_gui::handle_gui_command;
use serde_json::{json, Map, Value};
use smartbulb_lan::ble;
use smartbulb_lan::config::*;
use smartbulb_lan::tuya_cloud;
use smartbulb_lan::tuya_cloud_ext;
use smartbulb_lan::tuya_lan;
use smartbulb_lan::tuya_sharing::{self, QrSession};
use smartbulb_lan::platform;
use std::thread;
use std::time::Duration;
use transport::{
    query_live_status, resolve_cli_targets, run_control_targets, run_watch_loop, send_dps_cfg,
    LiveStatus,
};

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let flags = parse_cli_flags(raw_args);
    let transport_override = flags.transport_override.clone();
    let json_mode = flags.json_mode;
    let args = flags.args.clone();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_help();
        return;
    }
    if args[0] == "--schema" || args[0] == "schema" {
        println!(
            "{}",
            serde_json::to_string_pretty(&mcp::build_cli_schema_json()).unwrap_or_default()
        );
        return;
    }
    if args[0].eq_ignore_ascii_case("mcp") {
        if let Err(e) = mcp::run_mcp_stdio_server(&args) {
            eprintln!("ERROR: {e}");
            std::process::exit(1);
        }
        return;
    }

    let load_effective_cfg = || -> Result<AppConfig, String> {
        let mut list = resolve_cli_targets(&flags)?;
        Ok(list.remove(0).1)
    };

    let cmd = args[0].to_ascii_lowercase();
    let res: Result<(), String> = match cmd.as_str() {
        "bulbs" | "list-bulbs" => {
            let cfg = load_config();
            if json_mode {
                let list: Vec<Value> = cfg
                    .bulbs
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        json!({
                            "index": i + 1,
                            "active": i == cfg.active_bulb_index,
                            "name": b.name,
                            "detected_name": b.profile.detected_name,
                            "model": b.profile.model_display(),
                            "product_name": b.profile.product_name,
                            "product_key": b.profile.product_key,
                            "ip": b.ip,
                            "lan_port": b.lan_port,
                            "ip_port": format_ip_port(&b.ip, b.lan_port),
                            "wifi_mac": b.wifi_mac,
                            "device_id": b.device_id,
                            "local_key_configured": b.local_key.len() == 16,
                            "protocol_version": b.protocol_version,
                            "ble_mac": b.ble_mac,
                            "group_via_override": b.group_via_override,
                            "cloud_sources": b.cloud_sources,
                            "profile_summary": b.profile.summary(),
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "active_bulb_index": cfg.active_bulb_index + 1,
                        "control_all_bulbs": cfg.control_all_bulbs,
                        "live_sync": cfg.live_sync,
                        "bulbs": list,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "Saved bulbs ({} | Group All={} | Live Sync={}):",
                    cfg.bulbs.len(),
                    if cfg.control_all_bulbs { "ON" } else { "OFF" },
                    if cfg.live_sync { "ON" } else { "OFF" }
                );
                for (i, b) in cfg.bulbs.iter().enumerate() {
                    let star = if i == cfg.active_bulb_index { "*" } else { " " };
                    let mdl = b.profile.model_display();
                    let mdl_part = if mdl.is_empty() { String::new() } else { format!(" | Model={mdl}") };
                    let ip_disp = if b.ip.is_empty() {
                        "<empty>".to_string()
                    } else {
                        format_ip_port(&b.ip, b.lan_port)
                    };
                    let mac_part = if b.wifi_mac.is_empty() {
                        String::new()
                    } else {
                        format!(" | MAC={}", b.wifi_mac)
                    };
                    let route_part = if b.group_via_override.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" | Route={}", b.group_via_override.trim().to_ascii_uppercase())
                    };
                    let src_part = if b.cloud_sources.is_empty() {
                        String::new()
                    } else {
                        format!(" | Cloud={}", b.cloud_sources.join("+"))
                    };
                    println!(
                        "  {star} {}. {}{} | LAN={}{} | ID={} | Key={} | v{}{}{} | {}",
                        i + 1,
                        b.name,
                        mdl_part,
                        ip_disp,
                        mac_part,
                        if b.device_id.is_empty() { "<empty>" } else { &b.device_id },
                        if b.local_key.len() == 16 { "OK" } else { "none" },
                        b.protocol_version,
                        route_part,
                        src_part,
                        b.profile.summary()
                    );
                }
            }
            Ok(())
        }
        "bulb-route" => (|| -> Result<(), String> {
            let sel = args
                .get(1)
                .ok_or("Usage: bulb-route <name|id|index|ip> <auto|lan|qr|dev|ble|clear>")?;
            let raw_route = args
                .get(2)
                .ok_or("Usage: bulb-route <name|id|index|ip> <auto|lan|qr|dev|ble|clear>")?
                .trim()
                .to_ascii_lowercase();
            let mut cfg = load_config();
            let idx = cfg
                .find_bulb_index(sel)
                .ok_or_else(|| format!("Bulb '{sel}' not found. Run `bulbs` to list saved bulbs."))?;
            let new_val = match raw_route.as_str() {
                "clear" | "none" | "off" | "-" => String::new(),
                "auto" | "lan" | "qr" | "dev" | "ble" => raw_route.clone(),
                _ => {
                    return Err(format!(
                        "Invalid route '{raw_route}' (expected auto|lan|qr|dev|ble|clear)."
                    ))
                }
            };
            let bname = cfg.bulbs[idx].name.clone();
            cfg.bulbs[idx].group_via_override = new_val.clone();
            save_config(&cfg)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "index": idx + 1,
                        "bulb": bname,
                        "group_via_override": new_val,
                    }))
                    .unwrap_or_default()
                );
            } else if !new_val.is_empty() {
                println!(
                    "Set Per-Bulb Via override for #{}. '{bname}' to [{}].",
                    idx + 1,
                    new_val.to_ascii_uppercase()
                );
            } else {
                println!(
                    "Cleared Per-Bulb Via override for #{}. '{bname}' (now follows global Via).",
                    idx + 1
                );
            }
            Ok(())
        })(),
        "live-sync" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                cfg.live_sync = match arg.trim().to_ascii_lowercase().as_str() {
                    "on" | "1" | "true" | "enable" => true,
                    "off" | "0" | "false" | "disable" => false,
                    other => return Err(format!("Invalid live-sync value '{other}' (use 'on' or 'off').")),
                };
                save_config(&cfg)?;
            }
            if json_mode {
                println!("{}", json!({ "ok": true, "live_sync": cfg.live_sync }));
            } else {
                println!("Live Sync: {}", if cfg.live_sync { "ON" } else { "OFF" });
            }
            Ok(())
        })(),
        "show-log" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                cfg.show_log = match arg.trim().to_ascii_lowercase().as_str() {
                    "on" | "1" | "true" | "show" => true,
                    "off" | "0" | "false" | "hide" => false,
                    other => return Err(format!("Invalid show-log value '{other}' (use 'on' or 'off').")),
                };
                save_config(&cfg)?;
            }
            if json_mode {
                println!("{}", json!({ "ok": true, "show_log": cfg.show_log }));
            } else {
                println!("GUI Activity Log Panel: {}", if cfg.show_log { "SHOWN" } else { "HIDDEN" });
            }
            Ok(())
        })(),
        "theme" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                let norm = match arg.trim().to_ascii_lowercase().as_str() {
                    "dark" | "escuro" => "dark",
                    "light" | "claro" => "light",
                    other => return Err(format!("Invalid theme '{other}' (use 'dark' or 'light').")),
                };
                cfg.theme = norm.to_string();
                save_config(&cfg)?;
            }
            let effective = normalize_theme(&cfg.theme);
            if json_mode {
                println!("{}", json!({ "ok": true, "theme": effective }));
            } else {
                println!("GUI Theme: {}", effective.to_ascii_uppercase());
            }
            Ok(())
        })(),
        "lang" | "language" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                let low = arg.trim().to_ascii_lowercase();
                if !matches!(
                    low.as_str(),
                    "auto" | "en" | "en-us" | "en-gb" | "english" | "pt" | "pt-br" | "pt_br" | "pt-pt" | "portuguese" | "portugues" | "português"
                ) {
                    return Err(format!("Invalid language '{arg}' (use 'auto', 'en', or 'pt-br')."));
                }
                cfg.language = smartbulb_lan::i18n::normalize_language_pref(&low).to_string();
                save_config(&cfg)?;
            }
            let pref = normalize_language(&cfg.language);
            let resolved = smartbulb_lan::i18n::resolve_lang(pref);
            if json_mode {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "language": pref,
                        "resolved": resolved.code(),
                        "display": resolved.display_name(),
                    })
                );
            } else {
                println!("Language: {} (active: {})", pref, resolved.display_name());
            }
            Ok(())
        })(),
        "hotkeys" | "global-hotkeys" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                cfg.global_hotkeys = match arg.trim().to_ascii_lowercase().as_str() {
                    "on" | "1" | "true" | "enable" => true,
                    "off" | "0" | "false" | "disable" => false,
                    other => return Err(format!("Invalid hotkeys value '{other}' (use 'on' or 'off').")),
                };
                save_config(&cfg)?;
            }
            if json_mode {
                println!("{}", json!({ "ok": true, "global_hotkeys": cfg.global_hotkeys }));
            } else {
                println!(
                    "Global Hotkeys: {} (Ctrl+Alt+L toggle power, Ctrl+Alt+Up/Down brightness)",
                    if cfg.global_hotkeys { "ON" } else { "OFF" }
                );
            }
            Ok(())
        })(),
        "diag-report" | "bug-report" => (|| -> Result<(), String> {
            let cfg = load_config();
            let active = smartbulb_lan::i18n::resolve_lang(&cfg.language);
            let mut save_path: Option<String> = None;
            let mut idx = 1usize;
            while idx < args.len() {
                let a = args[idx].as_str();
                if let Some(p) = a.strip_prefix("--save=").or_else(|| a.strip_prefix("--out=")) {
                    if !p.trim().is_empty() {
                        save_path = Some(p.trim().to_string());
                    }
                } else if matches!(a, "--save" | "--out" | "-o") {
                    if let Some(next) = args.get(idx + 1).filter(|s| !s.starts_with('-')) {
                        save_path = Some(next.clone());
                        idx += 1;
                    } else {
                        save_path = Some(smartbulb_lan::diagnostics::default_bug_report_filename());
                    }
                }
                idx += 1;
            }
            let (trace_events, _) = smartbulb_lan::trace::snapshot_events(
                0,
                smartbulb_lan::diagnostics::BUG_REPORT_TRACE_TAIL,
            );
            let report = smartbulb_lan::diagnostics::build_unified_bug_report(
                &smartbulb_lan::diagnostics::BugReportInput {
                    os_label: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
                    display_scale_pct: None,
                    theme: normalize_theme(&cfg.theme).to_string(),
                    language_pref: normalize_language(&cfg.language).to_string(),
                    language_active: active.code().to_string(),
                    transport_via: cfg.transport.clone(),
                    sync_via: cfg.sync_transport.clone(),
                    protocol_version: cfg.protocol_version.clone(),
                    bulb_count: cfg.bulbs.len(),
                    profile_summary: cfg.profile.summary(),
                    live_sync: cfg.live_sync,
                    energy_monitoring: cfg.energy_monitoring,
                    global_hotkeys: cfg.global_hotkeys,
                    start_with_windows: None,
                    demo_mode: false,
                    win32_handles: None,
                    governor: None,
                    log_entries: Vec::new(),
                    trace_events,
                },
            );
            if let Some(dest) = save_path {
                std::fs::write(&dest, report.as_bytes())
                    .map_err(|e| format!("Failed to save bug report to '{dest}': {e}"))?;
                if json_mode {
                    println!(
                        "{}",
                        json!({ "ok": true, "saved_to": dest, "bytes": report.len(), "report": report })
                    );
                } else {
                    println!(
                        "Saved redacted bug report to '{dest}' ({} bytes, zero secrets).",
                        report.len()
                    );
                }
            } else if json_mode {
                println!("{}", json!({ "ok": true, "report": report }));
            } else {
                println!("{report}");
            }
            Ok(())
        })(),
        "energy-monitor" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(arg) = args.get(1) {
                cfg.energy_monitoring = match arg.trim().to_ascii_lowercase().as_str() {
                    "on" | "1" | "true" | "enable" => true,
                    "off" | "0" | "false" | "disable" => false,
                    other => return Err(format!("Invalid energy-monitor value '{other}' (use 'on' or 'off').")),
                };
                save_config(&cfg)?;
            }
            if json_mode {
                println!("{}", json!({ "ok": true, "energy_monitoring": cfg.energy_monitoring }));
            } else {
                println!(
                    "Energy Monitoring: {}",
                    if cfg.energy_monitoring { "ON" } else { "OFF (paused)" }
                );
            }
            Ok(())
        })(),
        "watch" => (|| -> Result<(), String> {
            let dur = match args.get(1) {
                Some(raw) => Some(parse_u32_range(raw, "watch seconds", 1, 86_400)? as u64),
                None => None,
            };
            run_watch_loop(&flags, dur)
        })(),
        "bulb-use" | "use-bulb" => (|| -> Result<(), String> {
            let sel = args.get(1).ok_or("Usage: bulb-use <name|device_id|index|ip>")?;
            let mut cfg = load_config();
            let idx = cfg
                .find_bulb_index(sel)
                .ok_or_else(|| format!("Bulb '{sel}' not found. Run `bulbs` to list saved bulbs."))?;
            cfg.select_bulb(idx);
            cfg.control_all_bulbs = false;
            save_config(&cfg)?;
            println!(
                "Active bulb switched to #{}: '{}' (IP='{}' | ID='{}').",
                idx + 1,
                cfg.device_name,
                cfg.ip,
                cfg.device_id
            );
            Ok(())
        })(),
        "bulb-add" | "add-bulb" => (|| -> Result<(), String> {
            if args.len() < 5 {
                return Err("Usage: bulb-add <name> <ip> <device_id> <local_key_16> [auto|3.3|3.4|3.5] [ble_mac]".to_string());
            }
            let name = args[1].trim();
            let raw_ip = args[2].trim();
            let (ip_clean, lan_port) = parse_ip_and_port(raw_ip, default_lan_port());
            if !ip_clean.is_empty() && ip_clean.parse::<std::net::Ipv4Addr>().is_err() {
                return Err(format!("Invalid IPv4 address '{raw_ip}' (use IP or IP:PORT)."));
            }
            let dev_id = args[3].trim();
            if dev_id.is_empty() {
                return Err("Device ID cannot be empty.".to_string());
            }
            let lk = args[4].as_str();
            if lk.len() != 16 {
                return Err(format!("Local Key must be exactly 16 characters (got {}).", lk.len()));
            }
            let proto = match args.get(5) {
                Some(v) => {
                    let vn = v.trim().to_ascii_lowercase();
                    if !matches!(vn.as_str(), "auto" | "3.3" | "3.4" | "3.5") {
                        return Err(format!("Invalid protocol version '{v}' (expected auto|3.3|3.4|3.5)."));
                    }
                    vn
                }
                None => "auto".to_string(),
            };
            let ble_mac = match args.get(6) {
                Some(m) if !m.trim().is_empty() => {
                    ble::parse_mac(m.trim())?;
                    m.trim().to_string()
                }
                _ => String::new(),
            };
            let mut cfg = load_config();
            let idx = cfg.upsert_bulb(
                BulbEntry {
                    name: name.to_string(),
                    ip: ip_clean,
                    lan_port,
                    device_id: dev_id.to_string(),
                    local_key: lk.to_string(),
                    protocol_version: proto,
                    ble_mac,
                    ..BulbEntry::default()
                },
                true,
            );
            save_config(&cfg)?;
            println!(
                "Saved bulb #{}: '{}' (IP='{}' | ID='{}') and set active.",
                idx + 1,
                cfg.device_name,
                cfg.ip,
                cfg.device_id
            );
            Ok(())
        })(),
        "bulb-rename" | "rename-bulb" => (|| -> Result<(), String> {
            let sync_cloud = args.iter().any(|a| a.eq_ignore_ascii_case("--cloud"));
            let pos: Vec<&String> = args
                .iter()
                .skip(1)
                .filter(|a| !a.eq_ignore_ascii_case("--cloud"))
                .collect();
            let mut cfg = load_config();
            let (idx, new_name) = if pos.len() >= 2 {
                let idx = cfg
                    .find_bulb_index(pos[0])
                    .ok_or_else(|| format!("Bulb '{}' not found.", pos[0]))?;
                (idx, pos[1].trim().to_string())
            } else if pos.len() == 1 {
                (cfg.active_bulb_index, pos[0].trim().to_string())
            } else {
                return Err("Usage: bulb-rename [selector] <new_name> [--cloud]".to_string());
            };
            if new_name.is_empty() {
                return Err("New bulb name cannot be empty.".to_string());
            }
            let dev_id = cfg
                .bulbs
                .get(idx)
                .map(|b| b.device_id.clone())
                .unwrap_or_default();
            let mut cloud_synced = false;
            let mut cloud_msg = String::new();
            if sync_cloud {
                if !cfg.has_cloud_credentials() {
                    return Err("Cannot sync rename to Tuya Cloud: configure Tuya Developer keys first.".to_string());
                }
                if dev_id.trim().is_empty() {
                    return Err("Cannot sync rename to Tuya Cloud: bulb has no Device ID.".to_string());
                }
                cloud_msg = tuya_cloud_ext::rename_cloud_device(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &dev_id,
                    &new_name,
                )?;
                cloud_synced = true;
            }
            if let Some(b) = cfg.bulbs.get_mut(idx) {
                b.name = new_name.clone();
            }
            if idx == cfg.active_bulb_index {
                cfg.device_name = new_name.clone();
            }
            save_config(&cfg)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "index": idx + 1,
                        "name": new_name,
                        "cloud_synced": cloud_synced,
                        "cloud_detail": cloud_msg,
                    }))
                    .unwrap_or_default()
                );
            } else if cloud_synced {
                println!("Renamed bulb #{} to '{}' (local + Tuya Cloud: {cloud_msg}).", idx + 1, new_name);
            } else {
                println!("Renamed bulb #{} to '{}'.", idx + 1, new_name);
            }
            Ok(())
        })(),
        "bulb-remove" | "remove-bulb" => (|| -> Result<(), String> {
            let sel = args.get(1).ok_or("Usage: bulb-remove <name|device_id|index|ip>")?;
            let mut cfg = load_config();
            let idx = cfg
                .find_bulb_index(sel)
                .ok_or_else(|| format!("Bulb '{sel}' not found."))?;
            let removed = cfg.remove_bulb(idx)?;
            save_config(&cfg)?;
            println!("Removed bulb '{}'. Active bulb is now '{}'.", removed, cfg.device_name);
            Ok(())
        })(),
        "scan-ble" => {
            let secs = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(5);
            match ble::scan_ble_devices(secs) {
                Ok(devs) => {
                    println!("BLE devices found ({}):", devs.len());
                    for d in devs {
                        println!(
                            "  {} | RSSI={:4} | Name='{}' | Tuya={} | Proto={:?} | Bound={:?}",
                            d.mac, d.rssi, d.name, d.is_tuya, d.protocol_ver, d.is_bound
                        );
                        if !d.decoded_pid.is_empty() || !d.decoded_uuid.is_empty() {
                            println!("     PID='{}' | UUID='{}'", d.decoded_pid, d.decoded_uuid);
                        }
                    }
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        "probe-ble" => (|| -> Result<(), String> {
            let mac_arg = args.get(1).map(|s| s.as_str());
            if let Some(m) = mac_arg.filter(|s| !s.trim().is_empty()) {
                ble::parse_mac(m)?;
            }
            let (dev, lines) = ble::probe_ble_bulb(mac_arg);
            for l in lines {
                println!("{l}");
            }
            if dev.is_some() {
                Ok(())
            } else {
                Err("No Tuya-compatible BLE bulb detected nearby.".to_string())
            }
        })(),
        "scan-lan" => {
            let secs = args.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(4);
            let cfg = load_config();
            tuya_lan::close_pooled_lan();
            let targets: Vec<tuya_lan::CloudLanTarget> = cfg
                .bulbs
                .iter()
                .filter(|b| !b.is_blank())
                .map(|b| tuya_lan::CloudLanTarget {
                    device_id: b.device_id.trim().to_string(),
                    local_key: b.local_key.clone(),
                    cloud_ip: String::new(),
                    wifi_mac: b.wifi_mac.clone(),
                    ble_mac: b.ble_mac.clone(),
                    hint_ip: b.ip.trim().to_string(),
                    preferred_port: b.lan_port,
                })
                .collect();
            let devs = tuya_lan::discover_lan_for_cloud_bulbs(secs, &targets);
            if json_mode {
                let list: Vec<Value> = devs
                    .iter()
                    .map(|d| {
                        let eff_port = if d.port > 0 { d.port } else { default_lan_port() };
                        json!({
                            "ip": d.ip,
                            "port": eff_port,
                            "ip_port": format_ip_port(&d.ip, eff_port),
                            "device_id": d.device_id,
                            "uuid": d.uuid,
                            "product_key": d.product_key,
                            "wifi_mac": d.wifi_mac,
                            "version": d.version,
                            "udp_port": d.udp_port,
                            "discovery_source": d.discovery_source,
                            "auth_mismatch": d.auth_mismatch,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&json!({ "ok": true, "devices": list })).unwrap_or_default());
            } else {
                println!("Tuya-compatible LAN devices found ({}):", devs.len());
                for d in devs {
                    let eff_port = if d.port > 0 { d.port } else { default_lan_port() };
                    let pid_part = if d.product_key.is_empty() {
                        String::new()
                    } else {
                        format!(" | PID={}", d.product_key)
                    };
                    let mac_part = if d.wifi_mac.is_empty() {
                        String::new()
                    } else {
                        format!(" | MAC={}", d.wifi_mac)
                    };
                    if d.auth_mismatch {
                        println!(
                            "  LAN={}:{}{} | TCP {} OPEN, but Local Key rejected (re-paired or new bulb — run `qr-devices` or `cloud-devices --import-all`!)",
                            d.ip, eff_port, mac_part, eff_port
                        );
                    } else {
                        println!(
                            "  LAN={}:{} | DeviceID={} | UUID={}{}{} | Ver=v{} | Via={}",
                            d.ip, eff_port, d.device_id, d.uuid, pid_part, mac_part, d.version, d.discovery_source
                        );
                    }
                }
            }
            Ok(())
        }
        "pair-ble" => (|| -> Result<(), String> {
            if args.len() < 3 {
                return Err("Usage: pair-ble <2.4ghz_ssid> <wifi_password> [ble_mac]".to_string());
            }
            let mut cfg = load_config();
            if !cfg.has_cloud_credentials() {
                return Err("Configure Tuya Developer keys first: SmartBulbLAN-CLI.exe cloud-setup <us|ue|eu|we|in|sg|cn> <access_id> <access_secret>".to_string());
            }
            let ssid = args[1].clone();
            let pass = args[2].clone();
            let pref_mac = args.get(3).map(|s| s.as_str()).unwrap_or(&cfg.ble_mac);

            let ble_dev = ble::find_tuya_ble_bulb_for_pairing(pref_mac, 5)?;
            println!("[1/4] Found BLE bulb {} (RSSI={}, Bound={:?}, UUID='{}').", ble_dev.mac, ble_dev.rssi, ble_dev.is_bound, ble_dev.decoded_uuid);

            let known_before: Vec<(String, String)> = tuya_cloud::fetch_cloud_devices(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.cloud_uid,
            )
            .unwrap_or_default()
            .into_iter()
            .map(|d| (d.device_id.clone(), d.local_key.clone()))
            .collect();

            let uuid_opt = if ble_dev.decoded_uuid.is_empty() { None } else { Some(ble_dev.decoded_uuid.as_str()) };
            let pt = tuya_cloud::create_pairing_token_auto_ext(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.cloud_uid,
                "BLE",
                uuid_opt,
            )?;
            println!("[2/4] Official BLE Pairing Token generated (Asset={}, valid {}s).", pt.asset_id, pt.expire_secs);

            println!("[3/4] Sending 2.4 GHz Wi-Fi '{}' + Token over BLE...", ssid);
            let (ok, lines) = ble::provision_wifi_over_ble(
                &ble_dev.mac, &ssid, &pass, &pt.full_token, "", &ble_dev.decoded_uuid, "",
            );
            for l in lines {
                println!("  {l}");
            }
            if !ok {
                return Err("BLE Wi-Fi provisioning failed.".to_string());
            }

            println!("[4/4] Waiting for bulb to join Wi-Fi & bind to your Tuya account (up to 45s)...");
            let dev = tuya_cloud::wait_for_paired_bulb(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.cloud_uid,
                &pt.raw_token,
                &known_before,
                45,
            )?;
            cfg.wifi_ssid = ssid;
            cfg.wifi_password = pass;
            cfg.wifi_token = pt.full_token.clone();
            cfg.wifi_token_ts = 0;
            let mut entry = BulbEntry {
                name: if dev.name.trim().is_empty() {
                    "Smart Bulb".to_string()
                } else {
                    dev.name.trim().to_string()
                },
                device_id: dev.device_id.clone(),
                local_key: if dev.local_key.len() == 16 { dev.local_key.clone() } else { String::new() },
                uuid: dev.uuid.clone(),
                ble_mac: ble_dev.mac,
                ..BulbEntry::default()
            };
            let mut prof = DeviceProfile::default();
            if !dev.product_id.trim().is_empty() {
                prof.product_key = dev.product_id.trim().to_string();
            } else if !ble_dev.decoded_pid.trim().is_empty() {
                prof.product_key = ble_dev.decoded_pid.trim().to_string();
            }
            if !dev.product_name.trim().is_empty() {
                prof.product_name = dev.product_name.trim().to_string();
            }
            if !dev.model.trim().is_empty() {
                prof.model = dev.model.trim().to_string();
            }
            if !dev.name.trim().is_empty() {
                prof.detected_name = dev.name.trim().to_string();
            }
            if tuya_cloud::query_cloud_full(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &dev.device_id,
                &mut prof,
            )
            .is_ok()
            {
                entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                entry.profile_device_id = dev.device_id.clone();
            }
            entry.profile = prof;
            let lan_tgt = tuya_lan::CloudLanTarget {
                device_id: dev.device_id.clone(),
                local_key: dev.local_key.clone(),
                cloud_ip: dev.ip.clone(),
                wifi_mac: dev.mac.clone(),
                ble_mac: entry.ble_mac.clone(),
                hint_ip: String::new(),
                preferred_port: default_lan_port(),
            };
            let lan_devs = tuya_lan::discover_lan_for_cloud_bulbs(3, &[lan_tgt]);
            if let Some(ld) = lan_devs.iter().find(|d| !d.auth_mismatch && d.device_id == dev.device_id) {
                entry.ip = ld.ip.clone();
                entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                if !ld.wifi_mac.is_empty() {
                    entry.wifi_mac = ld.wifi_mac.clone();
                }
                if ld.version != "auto" {
                    entry.protocol_version = ld.version.clone();
                }
                entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
            }
            let lan_port_disp = entry.lan_port;
            cfg.upsert_bulb(entry, true);
            save_config(&cfg)?;
            let mdl = cfg.profile.model_display();
            let mdl_part = if mdl.is_empty() { String::new() } else { format!(" | Model='{mdl}'") };
            println!(
                "SUCCESS! Paired '{}'{} -> DeviceID={} | LocalKey={} chars | LAN='{}' (v{}) | Saved to {}",
                dev.name,
                mdl_part,
                cfg.device_id,
                cfg.local_key.len(),
                format_ip_port(&cfg.ip, lan_port_disp),
                cfg.protocol_version,
                config_path().display()
            );
            Ok(())
        })(),
        "provision-ble" => {
            if args.len() < 4 {
                Err("Usage: provision-ble <mac> <ssid> <password> [token]".to_string())
            } else {
                let cfg = load_config();
                let tok = args.get(4).map(|s| s.as_str()).unwrap_or("");
                let (ok, lines) = ble::provision_wifi_over_ble(
                    &args[1], &args[2], &args[3], tok, &cfg.local_key, &cfg.uuid, &cfg.device_id,
                );
                for l in lines {
                    println!("{l}");
                }
                if ok { Ok(()) } else { Err("BLE Wi-Fi provisioning not confirmed.".to_string()) }
            }
        }
        "provision-ap" => (|| -> Result<(), String> {
            if args.len() < 3 {
                return Err("Usage: provision-ap <ssid> <password> [token]".to_string());
            }
            let mut cfg = load_config();
            let ssid = &args[1];
            let pass = &args[2];
            let explicit_token = args
                .get(3)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let mut full_token = String::new();
            let mut raw_tok_opt: Option<String> = None;

            let known_before: Vec<(String, String)> = if cfg.has_cloud_credentials() {
                tuya_cloud::fetch_cloud_devices(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.cloud_uid,
                )
                .unwrap_or_default()
                .into_iter()
                .map(|d| (d.device_id.clone(), d.local_key.clone()))
                .collect()
            } else {
                Vec::new()
            };

            if let Some(tok) = explicit_token {
                full_token = tok;
                if full_token.is_ascii() && full_token.len() >= 10 {
                    let end = full_token.len().saturating_sub(4).max(2);
                    if end > 2 {
                        raw_tok_opt = Some(full_token[2..end].to_string());
                    }
                }
            } else if cfg.has_cloud_credentials() {
                match tuya_cloud::create_pairing_token_auto(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.cloud_uid,
                    "AP",
                ) {
                    Ok(pt) => {
                        println!("Generated fresh official AP Pairing Token (Asset={}, valid {}s).", pt.asset_id, pt.expire_secs);
                        full_token = pt.full_token.clone();
                        raw_tok_opt = Some(pt.raw_token.clone());
                        cfg.wifi_token = pt.full_token.clone();
                        cfg.wifi_token_ts = 0;
                    }
                    Err(e) => {
                        if cfg.has_fresh_ap_token() {
                            println!("Note: offline ({e}); using fresh saved AP Token (<4 min old).");
                            full_token = cfg.wifi_token.trim().to_string();
                            cfg.wifi_token_ts = 0;
                            if full_token.is_ascii() && full_token.len() >= 10 {
                                let end = full_token.len().saturating_sub(4).max(2);
                                if end > 2 {
                                    raw_tok_opt = Some(full_token[2..end].to_string());
                                }
                            }
                        } else {
                            return Err(format!("Could not mint fresh AP Token ({e}) and no fresh saved token (<4 min) exists."));
                        }
                    }
                }
            } else if cfg.has_fresh_ap_token() {
                full_token = cfg.wifi_token.trim().to_string();
                cfg.wifi_token_ts = 0;
            }
            if full_token.is_empty() {
                return Err("AP Pairing Token required (pass [token] or configure cloud-setup first).".to_string());
            }

            let (ok, logs) = ble::provision_wifi_ap_hotspot_detailed(ssid, pass, &full_token);
            for l in &logs {
                println!("{l}");
            }
            if !ok {
                return Err("AP Wi-Fi provisioning failed.".to_string());
            }
            cfg.wifi_ssid = ssid.clone();
            cfg.wifi_password = pass.clone();
            cfg.wifi_token = full_token;
            cfg.wifi_token_ts = 0;
            let _ = save_config(&cfg);

            if cfg.has_cloud_credentials() {
                if let Some(raw_tok) = raw_tok_opt {
                    println!("Waiting for bulb to bind on Tuya Developer Cloud (up to 35s)...");
                    if let Ok(dev) = tuya_cloud::wait_for_paired_bulb(
                        &cfg.cloud_region,
                        &cfg.cloud_access_id,
                        &cfg.cloud_access_secret,
                        &cfg.cloud_uid,
                        &raw_tok,
                        &known_before,
                        35,
                    ) {
                        let mut entry = BulbEntry {
                            name: if dev.name.trim().is_empty() { "Smart Bulb".to_string() } else { dev.name.trim().to_string() },
                            device_id: dev.device_id.clone(),
                            local_key: if dev.local_key.len() == 16 {
                                tuya_lan::close_pooled_lan_for(&dev.device_id);
                                dev.local_key.clone()
                            } else {
                                String::new()
                            },
                            uuid: dev.uuid.clone(),
                            ..BulbEntry::default()
                        };
                        let mut prof = DeviceProfile::default();
                        if !dev.product_id.trim().is_empty() {
                            prof.product_key = dev.product_id.trim().to_string();
                        }
                        if !dev.product_name.trim().is_empty() {
                            prof.product_name = dev.product_name.trim().to_string();
                        }
                        if !dev.model.trim().is_empty() {
                            prof.model = dev.model.trim().to_string();
                        }
                        if !dev.name.trim().is_empty() {
                            prof.detected_name = dev.name.trim().to_string();
                        }
                        if tuya_cloud::query_cloud_full(
                            &cfg.cloud_region,
                            &cfg.cloud_access_id,
                            &cfg.cloud_access_secret,
                            &dev.device_id,
                            &mut prof,
                        )
                        .is_ok()
                        {
                            entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                            entry.profile_device_id = dev.device_id.clone();
                        }
                        entry.profile = prof;
                        let lan_tgt = tuya_lan::CloudLanTarget {
                            device_id: dev.device_id.clone(),
                            local_key: dev.local_key.clone(),
                            cloud_ip: dev.ip.clone(),
                            wifi_mac: dev.mac.clone(),
                            ble_mac: String::new(),
                            hint_ip: String::new(),
                            preferred_port: default_lan_port(),
                        };
                        let lan_devs = tuya_lan::discover_lan_for_cloud_bulbs(3, &[lan_tgt]);
                        if let Some(ld) = lan_devs.iter().find(|d| !d.auth_mismatch && d.device_id == dev.device_id) {
                            entry.ip = ld.ip.clone();
                            entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                            if !ld.wifi_mac.is_empty() {
                                entry.wifi_mac = ld.wifi_mac.clone();
                            }
                            if ld.version != "auto" {
                                entry.protocol_version = ld.version.clone();
                            }
                            entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                        }
                        let lan_port_disp = entry.lan_port;
                        cfg.upsert_bulb(entry, true);
                        save_config(&cfg)?;
                        let mdl = cfg.profile.model_display();
                        let mdl_part = if mdl.is_empty() { String::new() } else { format!(" | Model='{mdl}'") };
                        println!(
                            "SUCCESS! Bound '{}'{} -> DeviceID={} | LocalKey={} chars | LAN='{}' (v{}) | Saved to {}",
                            dev.name,
                            mdl_part,
                            cfg.device_id,
                            cfg.local_key.len(),
                            format_ip_port(&cfg.ip, lan_port_disp),
                            cfg.protocol_version,
                            config_path().display()
                        );
                    }
                }
            }
            Ok(())
        })(),
        "cloud-regions" | "cloud-servers" | "detect-regions" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            let mut positional: Vec<&str> = Vec::new();
            let mut do_save = false;
            for a in args.iter().skip(1) {
                if a == "--save" || a == "--apply" {
                    do_save = true;
                } else {
                    positional.push(a.as_str());
                }
            }
            let acc_id = positional
                .first()
                .copied()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(cfg.cloud_access_id.as_str())
                .trim()
                .to_string();
            let acc_sec = positional
                .get(1)
                .copied()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(cfg.cloud_access_secret.as_str())
                .trim()
                .to_string();
            let uid = positional
                .get(2)
                .copied()
                .unwrap_or(cfg.cloud_uid.as_str())
                .trim()
                .to_string();

            let cur_norm = tuya_cloud::normalize_region_or_host(&cfg.cloud_region);
            let cur_host = tuya_cloud::region_host(&cfg.cloud_region);
            if acc_id.is_empty() || acc_sec.is_empty() {
                let (eps, _synced, note, _new_h) = tuya_cloud::fetch_available_endpoints_catalog();
                println!("{note}");
                println!(
                    "Available Tuya Developer OpenAPI Data Centers ({} | current: '{}' -> https://{cur_host}):",
                    eps.len(),
                    cur_norm
                );
                for ep in &eps {
                    let cur_tag = if ep.host == cur_host { " [CURRENT]" } else { "" };
                    let src = if ep.from_docs { "live" } else { "built-in" };
                    println!(
                        "  {:<22} | {:<16} | https://{:<26} | {}{}",
                        ep.code, ep.label, ep.host, src, cur_tag
                    );
                }
                println!("\nTip: pass <access_id> <access_secret> (or configure via `cloud-setup`) to probe all discovered servers in parallel and detect which Data Center(s) are active on your project.");
                return Ok(());
            }

            println!("Fetching live Tuya Developer subdomains & probing all servers in parallel...");
            let extra = if cfg.cloud_region.contains('.') {
                Some(cfg.cloud_region.as_str())
            } else {
                None
            };
            let scan = tuya_cloud::detect_project_regions_with_discovery(&acc_id, &acc_sec, &uid, extra);
            println!("{}", scan.docs_note);
            let active: Vec<_> = scan.results.iter().filter(|r| r.enabled).collect();
            println!(
                "Server scan complete ({}/{} enabled on this project | current: '{}' -> https://{cur_host}):",
                active.len(),
                scan.results.len(),
                cur_norm
            );
            for r in &scan.results {
                let mark = if r.enabled { "[ACTIVE]" } else { "[  --  ]" };
                let cur_tag = if r.host == cur_host { " *" } else { "" };
                println!(
                    "  {mark} {:<16} | https://{:<26} | {}{}",
                    r.label, r.host, r.detail, cur_tag
                );
            }
            if let Some(best) = tuya_cloud::recommended_region(&scan.results) {
                let (_c, label, host) = tuya_cloud::describe_region_or_host(&best);
                println!("Recommended active server: {label} ({best} -> https://{host})");
                if do_save {
                    cfg.cloud_region = best.clone();
                    if cfg.cloud_access_id.is_empty() {
                        cfg.cloud_access_id = acc_id;
                    }
                    if cfg.cloud_access_secret.is_empty() {
                        cfg.cloud_access_secret = acc_sec;
                    }
                    save_config(&cfg)?;
                    println!("Saved active endpoint '{best}' (https://{host}) to {}", config_path().display());
                } else if best != cur_norm {
                    println!("Run with `--save` (or `cloud-setup {best} <id> <secret>`) to switch to '{best}'.");
                }
                Ok(())
            } else {
                Err("No Tuya Developer Data Center accepted these credentials (check Access ID & Access Secret).".to_string())
            }
        })(),
        "cloud-setup" => (|| -> Result<(), String> {
            if args.len() < 4 {
                return Err("Usage: cloud-setup <auto|us|ue|eu|we|in|sg|cn|openapi-host> <access_id> <access_secret> [uid]".to_string());
            }
            let mut cfg = load_config();
            let raw_reg = args[1].trim().to_ascii_lowercase();
            let acc_id = args[2].clone();
            let acc_sec = args[3].clone();
            let uid = args.get(4).cloned().unwrap_or_default();
            let chosen_reg = if raw_reg == "auto" {
                println!("Fetching live Tuya subdomains & auto-detecting active Data Center...");
                let scan = tuya_cloud::detect_project_regions_with_discovery(&acc_id, &acc_sec, &uid, None);
                println!("{}", scan.docs_note);
                for r in &scan.results {
                    let mark = if r.enabled { "[ACTIVE]" } else { "[  --  ]" };
                    println!("  {mark} {:<16} | https://{:<26} | {}", r.label, r.host, r.detail);
                }
                tuya_cloud::recommended_region(&scan.results)
                    .ok_or_else(|| "Could not detect an active Data Center for these credentials.".to_string())?
            } else {
                let is_builtin = tuya_cloud::TUYA_REGIONS
                    .iter()
                    .any(|r| r.code.eq_ignore_ascii_case(&raw_reg));
                let is_trusted_host = tuya_cloud::sanitize_endpoint_host(&raw_reg)
                    .is_some_and(|h| tuya_cloud::is_trusted_tuya_openapi_host(&h));
                if !is_builtin && !is_trusted_host {
                    return Err(format!(
                        "Invalid region or untrusted OpenAPI host '{raw_reg}'. Use auto, us|ue|eu|we|in|sg|cn, or an official openapi*.tuya*/openapi*.iotbing.com host."
                    ));
                }
                tuya_cloud::normalize_region_or_host(&raw_reg)
            };
            cfg.cloud_region = chosen_reg.clone();
            cfg.cloud_access_id = acc_id;
            cfg.cloud_access_secret = acc_sec;
            if let Some(u) = args.get(4) {
                cfg.cloud_uid = u.clone();
            }
            let (code, label, host) = tuya_cloud::describe_region_or_host(&chosen_reg);
            save_config(&cfg)?;
            println!(
                "Saved BYOK Cloud credentials ({label} | {code} -> https://{host}) to {}",
                config_path().display()
            );
            Ok(())
        })(),
        "cloud-clear" => {
            let mut cfg = load_config();
            cfg.clear_cloud_credentials();
            save_config(&cfg).map(|_| {
                println!(
                    "Cleared Tuya Developer credentials from {} (offline LAN settings & Cloud profile preserved).",
                    config_path().display()
                )
            })
        }
        "qr-login" => (|| -> Result<(), String> {
            if args.len() < 4 {
                return Err(
                    "Usage: qr-login <client_id> <schema> <user_code> [smartlife|tuyaSmart] [target_device_id]"
                        .to_string(),
                );
            }
            let client_id = args[1].trim();
            let schema = args[2].trim();
            let user_code = args[3].trim();
            let app_scheme = args.get(4).map(|s| s.as_str()).unwrap_or("smartlife");
            let target_dev = args.get(5).map(|s| s.trim().to_string()).unwrap_or_default();

            let ch = tuya_sharing::mint_qr_login(client_id, schema, user_code, app_scheme)?;
            println!("Scan this QR Code in Smart Life / Tuya Smart (+ -> Scan -> Confirm Login):\n");
            println!("{}", tuya_sharing::render_qr_ascii(ch.width, &ch.modules));
            println!("Waiting up to 150s for confirmation...");

            let mut session_opt = None;
            for _ in 0..75 {
                thread::sleep(Duration::from_secs(2));
                if let Some(s) = tuya_sharing::poll_qr_login(client_id, schema, &ch.token, user_code, &ch.app_scheme)? {
                    session_opt = Some(s);
                    break;
                }
            }
            let mut sess = session_opt.ok_or("QR Code expired before confirmation (150s).")?;
            let devs = tuya_sharing::fetch_qr_devices(&mut sess)?;
            let mut cfg = load_config();
            sess.save_into_config(&mut cfg);
            println!("Login confirmed! Found {} device(s):", devs.len());
            for d in &devs {
                let mdl_part = if !d.product_name.is_empty() {
                    format!(" | Model='{}'", d.product_name)
                } else if !d.model.is_empty() {
                    format!(" | Model='{}'", d.model)
                } else {
                    String::new()
                };
                println!(
                    "  * {}{} | ID={} | LocalKey={} chars | Online={}",
                    d.name,
                    mdl_part,
                    d.device_id,
                    d.local_key.len(),
                    d.online
                );
            }
            if !devs.is_empty() {
                let picked = if !target_dev.is_empty() {
                    devs.iter().find(|d| d.device_id == target_dev).or_else(|| devs.first())
                } else {
                    devs.first()
                };
                let targets: Vec<tuya_lan::CloudLanTarget> = devs
                    .iter()
                    .filter(|d| !d.device_id.trim().is_empty())
                    .map(|d| {
                        let prev = cfg.bulbs.iter().find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                        let wifi_mac = if !d.mac.trim().is_empty() {
                            d.mac.clone()
                        } else {
                            prev.map(|p| p.wifi_mac.clone()).unwrap_or_default()
                        };
                        tuya_lan::CloudLanTarget {
                            device_id: d.device_id.clone(),
                            local_key: d.local_key.clone(),
                            cloud_ip: d.ip.clone(),
                            wifi_mac,
                            ble_mac: prev.map(|p| p.ble_mac.clone()).unwrap_or_default(),
                            hint_ip: prev.map(|p| p.ip.clone()).unwrap_or_default(),
                            preferred_port: prev.map(|p| p.lan_port).unwrap_or_else(default_lan_port),
                        }
                    })
                    .collect();
                tuya_lan::close_pooled_lan();
                let lan_devs = if !targets.is_empty() {
                    tuya_lan::discover_lan_for_cloud_bulbs(3, &targets)
                } else {
                    Vec::new()
                };
                let picked_id = picked.map(|d| d.device_id.as_str()).unwrap_or("");
                for d in &devs {
                    let mut entry = BulbEntry {
                        name: if d.name.trim().is_empty() { "Smart Bulb".to_string() } else { d.name.trim().to_string() },
                        device_id: d.device_id.clone(),
                        local_key: if d.local_key.len() == 16 { d.local_key.clone() } else { String::new() },
                        uuid: d.uuid.clone(),
                        wifi_mac: normalize_mac(&d.mac),
                        cloud_sources: vec!["qr".to_string()],
                        ..BulbEntry::default()
                    };
                    let mut prof = DeviceProfile::default();
                    if !d.product_id.trim().is_empty() {
                        prof.product_key = d.product_id.trim().to_string();
                    }
                    if !d.product_name.trim().is_empty() {
                        prof.product_name = d.product_name.trim().to_string();
                    }
                    if !d.model.trim().is_empty() {
                        prof.model = d.model.trim().to_string();
                    }
                    if !d.name.trim().is_empty() {
                        prof.detected_name = d.name.trim().to_string();
                    }
                    if tuya_sharing::query_qr_cloud_full(&mut sess, &d.device_id, &mut prof).is_ok() {
                        sess.save_into_config(&mut cfg);
                        entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                        entry.profile_device_id = d.device_id.clone();
                    }
                    entry.profile = prof;
                    if let Some(ld) = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id) {
                        entry.ip = ld.ip.clone();
                        entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                        if !ld.wifi_mac.is_empty() {
                            entry.wifi_mac = ld.wifi_mac.clone();
                        }
                        if ld.version != "auto" {
                            entry.protocol_version = ld.version.clone();
                        }
                        entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                        let mac_tag = if entry.wifi_mac.is_empty() { String::new() } else { format!(" | MAC={}", entry.wifi_mac) };
                        println!(
                            "    -> LAN resolved: {}:{} (v{}{} | Via={})",
                            entry.ip, entry.lan_port, ld.version, mac_tag, ld.discovery_source
                        );
                    }
                    cfg.upsert_bulb(entry, d.device_id == picked_id);
                }
                let qr_ids: Vec<String> = devs.iter().map(|d| d.device_id.clone()).collect();
                cfg.sync_cloud_source_membership("qr", &qr_ids);
                let mdl = cfg.profile.model_display();
                let mdl_part = if mdl.is_empty() { String::new() } else { format!(" ({mdl})") };
                let active_port = cfg.bulbs.get(cfg.active_bulb_index).map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                println!(
                    "Selected '{}{}' -> DeviceID={} | LAN='{}' (v{}) | {}",
                    cfg.device_name,
                    mdl_part,
                    cfg.device_id,
                    format_ip_port(&cfg.ip, active_port),
                    cfg.protocol_version,
                    cfg.profile.summary()
                );
            }
            save_config(&cfg)?;
            println!("Saved BYOC QR session & device config to {}", config_path().display());
            Ok(())
        })(),
        "qr-devices" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            let mut sess = QrSession::from_config(&cfg)
                .ok_or("No saved BYOC QR session. Run `qr-login <client_id> <schema> <user_code>` first.")?;
            let devs = tuya_sharing::fetch_qr_devices(&mut sess)?;
            sess.save_into_config(&mut cfg);
            println!("BYOC QR Session devices ({}):", devs.len());
            for d in &devs {
                let mdl_part = if !d.product_name.is_empty() {
                    format!(" | Model='{}'", d.product_name)
                } else if !d.model.is_empty() {
                    format!(" | Model='{}'", d.model)
                } else {
                    String::new()
                };
                println!(
                    "  * {}{} | ID={} | LocalKey={} chars | UUID={} | Online={}",
                    d.name,
                    mdl_part,
                    d.device_id,
                    d.local_key.len(),
                    d.uuid,
                    d.online
                );
            }
            let target_opt = args.get(1).map(|s| s.trim()).filter(|s| !s.is_empty());
            if let Some(target) = target_opt {
                if !devs.iter().any(|x| x.device_id == target) {
                    return Err(format!("Target Device ID '{target}' not found in QR account."));
                }
            }
            if !devs.is_empty() {
                let targets: Vec<tuya_lan::CloudLanTarget> = devs
                    .iter()
                    .filter(|d| !d.device_id.trim().is_empty())
                    .map(|d| {
                        let prev = cfg.bulbs.iter().find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                        let wifi_mac = if !d.mac.trim().is_empty() {
                            d.mac.clone()
                        } else {
                            prev.map(|p| p.wifi_mac.clone()).unwrap_or_default()
                        };
                        tuya_lan::CloudLanTarget {
                            device_id: d.device_id.clone(),
                            local_key: d.local_key.clone(),
                            cloud_ip: d.ip.clone(),
                            wifi_mac,
                            ble_mac: prev.map(|p| p.ble_mac.clone()).unwrap_or_default(),
                            hint_ip: prev.map(|p| p.ip.clone()).unwrap_or_default(),
                            preferred_port: prev.map(|p| p.lan_port).unwrap_or_else(default_lan_port),
                        }
                    })
                    .collect();
                tuya_lan::close_pooled_lan();
                let lan_devs = if !targets.is_empty() {
                    tuya_lan::discover_lan_for_cloud_bulbs(3, &targets)
                } else {
                    Vec::new()
                };
                for d in &devs {
                    let mut entry = BulbEntry {
                        name: if d.name.trim().is_empty() { "Smart Bulb".to_string() } else { d.name.trim().to_string() },
                        device_id: d.device_id.clone(),
                        local_key: if d.local_key.len() == 16 { d.local_key.clone() } else { String::new() },
                        uuid: d.uuid.clone(),
                        wifi_mac: normalize_mac(&d.mac),
                        cloud_sources: vec!["qr".to_string()],
                        ..BulbEntry::default()
                    };
                    let mut prof = DeviceProfile::default();
                    if !d.product_id.trim().is_empty() {
                        prof.product_key = d.product_id.trim().to_string();
                    }
                    if !d.product_name.trim().is_empty() {
                        prof.product_name = d.product_name.trim().to_string();
                    }
                    if !d.model.trim().is_empty() {
                        prof.model = d.model.trim().to_string();
                    }
                    if !d.name.trim().is_empty() {
                        prof.detected_name = d.name.trim().to_string();
                    }
                    if tuya_sharing::query_qr_cloud_full(&mut sess, &d.device_id, &mut prof).is_ok() {
                        sess.save_into_config(&mut cfg);
                        entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                        entry.profile_device_id = d.device_id.clone();
                    }
                    entry.profile = prof;
                    if let Some(ld) = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id) {
                        entry.ip = ld.ip.clone();
                        entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                        if !ld.wifi_mac.is_empty() {
                            entry.wifi_mac = ld.wifi_mac.clone();
                        }
                        if ld.version != "auto" {
                            entry.protocol_version = ld.version.clone();
                        }
                        entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                        let mac_tag = if entry.wifi_mac.is_empty() { String::new() } else { format!(" | MAC={}", entry.wifi_mac) };
                        println!(
                            "    -> LAN resolved for '{}': {}:{} (v{}{} | Via={})",
                            entry.name, entry.ip, entry.lan_port, ld.version, mac_tag, ld.discovery_source
                        );
                    }
                    let make_active = target_opt == Some(d.device_id.as_str());
                    cfg.upsert_bulb(entry, make_active);
                }
                let qr_ids: Vec<String> = devs.iter().map(|d| d.device_id.clone()).collect();
                cfg.sync_cloud_source_membership("qr", &qr_ids);
                let active_port = cfg.bulbs.get(cfg.active_bulb_index).map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                if let Some(target) = target_opt {
                    println!("Selected target Device ID {target} (LAN='{}') and synced {} bulb(s).", format_ip_port(&cfg.ip, active_port), devs.len());
                } else {
                    println!("Imported/updated {} bulb(s) into smartbulb_config.json.", devs.len());
                }
            }
            save_config(&cfg)?;
            Ok(())
        })(),
        "qr-refresh" | "qr-keepalive" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            let mut sess = QrSession::from_config(&cfg)
                .ok_or("No saved BYOC QR session. Run `qr-login <client_id> <schema> <user_code>` first.")?;
            let only_if_needed = args.iter().skip(1).any(|a| a == "--if-needed");
            let refreshed = if only_if_needed {
                tuya_sharing::refresh_qr_session_if_needed(&mut sess)?
            } else {
                tuya_sharing::force_refresh_qr_session(&mut sess)?;
                true
            };
            if refreshed {
                sess.save_into_config(&mut cfg);
                save_config(&cfg)?;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let mins = sess.expire_ms.saturating_sub(now) / 60_000;
                println!(
                    "BYOC QR session refreshed & saved (new access token valid ~{mins} min; rolling refresh token rotated)."
                );
            } else {
                println!("BYOC QR session is already fresh (>30 min remaining); no refresh needed.");
            }
            Ok(())
        })(),
        "qr-logout" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            if let Some(mut sess) = QrSession::from_config(&cfg) {
                if let Err(e) = tuya_sharing::logout_qr_session(&mut sess) {
                    println!("Note: remote revoke warning ({e}); clearing local tokens anyway.");
                }
            }
            cfg.clear_qr_session();
            save_config(&cfg)?;
            println!(
                "Cleared BYOC QR session from {} (offline LAN IP, Local Key & Cloud profile preserved).",
                config_path().display()
            );
            Ok(())
        })(),
        "unbind" => (|| -> Result<(), String> {
            let cfg = load_effective_cfg()?;
            let confirmed = args.iter().skip(1).any(|a| a == "--confirm" || a == "-y");
            let use_ble = transport_override.as_deref() == Some("ble")
                || args.iter().skip(1).any(|a| a == "--ble");
            if cfg.device_id.trim().is_empty() {
                return Err("Device ID is empty in smartbulb_config.json.".to_string());
            }
            if !confirmed {
                let mode = if use_ble { "Bluetooth LE (CMD_UNBIND 0x0005 / RESET 0x0006)" } else { "Tuya Developer Cloud (DELETE)" };
                let flag = if use_ble { "--ble " } else { "" };
                println!("WARNING: This will UNBIND device {} via {mode}!", cfg.device_id);
                println!("Its current Local Key will stop working and you will need to pair again.");
                println!("To confirm, run:\n  SmartBulbLAN-CLI.exe {flag}unbind --confirm");
                return Ok(());
            }
            let msg = if use_ble {
                ble::ble_unbind_device(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key)?
            } else {
                if !cfg.has_cloud_credentials() {
                    return Err("Tuya Developer keys required (`cloud-setup`), or pass `--ble unbind --confirm`.".to_string());
                }
                tuya_cloud::unbind_cloud_device(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.device_id,
                )?
            };
            // Clear stale Local Key on the unbound bulb (matching GUI behavior) and drop pooled socket.
            tuya_lan::close_pooled_lan_for(&cfg.device_id);
            let mut disk = load_config();
            if let Some(idx) = disk
                .bulbs
                .iter()
                .position(|b| b.device_id.trim().eq_ignore_ascii_case(cfg.device_id.trim()))
            {
                disk.bulbs[idx].local_key.clear();
                if idx == disk.active_bulb_index {
                    disk.local_key.clear();
                }
                let _ = save_config(&disk);
            }
            println!("{msg}");
            println!("Cleared stale Local Key for {} in smartbulb_config.json.", cfg.device_id);
            Ok(())
        })(),
        "cloud-devices" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            let mut reveal_keys = false;
            let mut import_all = false;
            let mut select_id: Option<String> = None;
            let mut pos: Vec<&str> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--reveal-keys" => reveal_keys = true,
                    "--import-all" => import_all = true,
                    "--select" => {
                        let val = args
                            .get(i + 1)
                            .ok_or("Usage: cloud-devices ... --select <device_id>")?;
                        select_id = Some(val.trim().to_string());
                        i += 1;
                    }
                    other => pos.push(other),
                }
                i += 1;
            }
            let reg = pos.first().copied().unwrap_or(&cfg.cloud_region).to_string();
            let aid = pos.get(1).copied().unwrap_or(&cfg.cloud_access_id).to_string();
            let sec = pos.get(2).copied().unwrap_or(&cfg.cloud_access_secret).to_string();
            let uid = pos.get(3).copied().unwrap_or(&cfg.cloud_uid).to_string();
            let devs = tuya_cloud::fetch_cloud_devices(&reg, &aid, &sec, &uid)?;
            let host = tuya_cloud::region_host(&reg);
            let lan_targets: Vec<tuya_lan::CloudLanTarget> = devs
                .iter()
                .filter(|d| !d.device_id.trim().is_empty())
                .map(|d| {
                    let prev = cfg.bulbs.iter().find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                    let wifi_mac = if !d.mac.trim().is_empty() {
                        d.mac.clone()
                    } else {
                        prev.map(|p| p.wifi_mac.clone()).unwrap_or_default()
                    };
                    tuya_lan::CloudLanTarget {
                        device_id: d.device_id.clone(),
                        local_key: d.local_key.clone(),
                        cloud_ip: d.ip.clone(),
                        wifi_mac,
                        ble_mac: prev.map(|p| p.ble_mac.clone()).unwrap_or_default(),
                        hint_ip: prev.map(|p| p.ip.clone()).unwrap_or_default(),
                        preferred_port: prev.map(|p| p.lan_port).unwrap_or_else(default_lan_port),
                    }
                })
                .collect();
            tuya_lan::close_pooled_lan();
            let lan_devs = if !lan_targets.is_empty() {
                tuya_lan::discover_lan_for_cloud_bulbs(3, &lan_targets)
            } else {
                Vec::new()
            };
            if select_id.is_some() || import_all {
                if let Some(ref target) = select_id {
                    if !devs.iter().any(|x| x.device_id == *target) {
                        return Err(format!("Device ID '{target}' not found on {host}."));
                    }
                }
                for d in &devs {
                    let mut entry = BulbEntry {
                        name: if d.name.trim().is_empty() { "Smart Bulb".to_string() } else { d.name.trim().to_string() },
                        device_id: d.device_id.clone(),
                        local_key: if d.local_key.len() == 16 { d.local_key.clone() } else { String::new() },
                        uuid: d.uuid.clone(),
                        wifi_mac: normalize_mac(&d.mac),
                        cloud_sources: vec!["dev".to_string()],
                        ..BulbEntry::default()
                    };
                    let mut prof = DeviceProfile::default();
                    if !d.product_id.trim().is_empty() {
                        prof.product_key = d.product_id.trim().to_string();
                    }
                    if !d.product_name.trim().is_empty() {
                        prof.product_name = d.product_name.trim().to_string();
                    }
                    if !d.model.trim().is_empty() {
                        prof.model = d.model.trim().to_string();
                    }
                    if !d.name.trim().is_empty() {
                        prof.detected_name = d.name.trim().to_string();
                    }
                    if tuya_cloud::query_cloud_full(&reg, &aid, &sec, &d.device_id, &mut prof).is_ok() {
                        entry.dp_profile = if prof.is_v1() { "v1" } else { "v2" }.to_string();
                        entry.profile_device_id = d.device_id.clone();
                    }
                    entry.profile = prof;
                    if let Some(ld) = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id) {
                        entry.ip = ld.ip.clone();
                        entry.lan_port = if ld.port > 0 { ld.port } else { default_lan_port() };
                        if !ld.wifi_mac.is_empty() {
                            entry.wifi_mac = ld.wifi_mac.clone();
                        }
                        if ld.version != "auto" {
                            entry.protocol_version = ld.version.clone();
                        }
                        entry.profile.apply_local_identity(&ld.product_key, &format!("Tuya LAN v{}", ld.version));
                    }
                    let make_active = select_id.as_deref() == Some(d.device_id.as_str());
                    cfg.upsert_bulb(entry, make_active);
                }
                let dev_ids: Vec<String> = devs.iter().map(|d| d.device_id.clone()).collect();
                cfg.sync_cloud_source_membership("dev", &dev_ids);
                save_config(&cfg)?;
            }
            if json_mode {
                let list: Vec<Value> = devs
                    .iter()
                    .map(|d| {
                        let key_val = if reveal_keys {
                            Value::String(d.local_key.clone())
                        } else {
                            Value::String(format!("<redacted {} chars>", d.local_key.len()))
                        };
                        let ld = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id);
                        let eff_mac = if !d.mac.is_empty() {
                            d.mac.clone()
                        } else {
                            ld.map(|x| x.wifi_mac.clone()).unwrap_or_default()
                        };
                        json!({
                            "name": d.name,
                            "product_name": d.product_name,
                            "model": d.model,
                            "product_id": d.product_id,
                            "device_id": d.device_id,
                            "local_key": key_val,
                            "uuid": d.uuid,
                            "mac": eff_mac,
                            "lan_ip": ld.map(|x| x.ip.as_str()).unwrap_or(""),
                            "lan_port": ld.map(|x| x.port).unwrap_or(0),
                            "lan_version": ld.map(|x| x.version.as_str()).unwrap_or(""),
                            "lan_discovery": ld.map(|x| x.discovery_source.as_str()).unwrap_or(""),
                            "online": d.online,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "host": host,
                        "selected": select_id,
                        "devices": list,
                    }))
                    .unwrap_or_default()
                );
            } else if devs.is_empty() {
                println!("Connected to {host} OK, but 0 devices were found in this project/data center.");
                println!("Hint: Link your Smart Life / Tuya Smart app account under developer.tuya.com -> Cloud -> Project -> Devices -> Link App Account (make sure Data Center matches your app account, e.g. 'us' Western America for Brazil/Americas).");
            } else {
                for d in &devs {
                    let key_disp = if reveal_keys {
                        d.local_key.clone()
                    } else {
                        format!("<redacted {} chars; pass --reveal-keys>", d.local_key.len())
                    };
                    let mdl_part = if !d.product_name.is_empty() {
                        format!(" | Model='{}'", d.product_name)
                    } else if !d.model.is_empty() {
                        format!(" | Model='{}'", d.model)
                    } else {
                        String::new()
                    };
                    let ld = lan_devs.iter().find(|x| !x.auth_mismatch && x.device_id == d.device_id);
                    let eff_mac = if !d.mac.is_empty() {
                        d.mac.clone()
                    } else {
                        ld.map(|x| x.wifi_mac.clone()).unwrap_or_default()
                    };
                    let mac_part = if eff_mac.is_empty() { String::new() } else { format!(" | MAC={eff_mac}") };
                    let lan_part = if let Some(x) = ld {
                        format!(" | LAN={}:{} (v{} via {})", x.ip, x.port, x.version, x.discovery_source)
                    } else {
                        String::new()
                    };
                    println!(
                        "  * {}{} | ID={} | LocalKey={} | UUID={}{}{} | Online={}",
                        d.name, mdl_part, d.device_id, key_disp, d.uuid, mac_part, lan_part, d.online
                    );
                }
                if let Some(ref target) = select_id {
                    let active_port = cfg.bulbs.get(cfg.active_bulb_index).map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                    println!("Selected '{target}' (LAN='{}') and saved to {}", format_ip_port(&cfg.ip, active_port), config_path().display());
                }
            }
            Ok(())
        })(),
        "cloud-token" => (|| -> Result<(), String> {
            let mut cfg = load_config();
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("BLE");
            let pt = tuya_cloud::create_pairing_token_auto(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.cloud_uid,
                mode,
            )?;
            if mode.eq_ignore_ascii_case("ap") {
                cfg.wifi_token = pt.full_token.clone();
                cfg.wifi_token_ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                save_config(&cfg)?;
            }
            println!(
                "Official {} Pairing Token (Asset={}, valid {}s): {}",
                mode.to_ascii_uppercase(),
                pt.asset_id,
                pt.expire_secs,
                pt.full_token
            );
            Ok(())
        })(),
        "via" => {
            if args.len() < 2 {
                let cfg = load_config();
                println!("Saved control transport (Via): {} | Sync transport: {}", cfg.transport, cfg.sync_transport);
                Ok(())
            } else {
                let tr = args[1].to_ascii_lowercase();
                if tr != "auto" && tr != "lan" && tr != "qr" && tr != "dev" && tr != "ble" {
                    Err("Usage: via <auto|lan|qr|dev|ble>".to_string())
                } else {
                    let mut cfg = load_config();
                    cfg.transport = tr.clone();
                    save_config(&cfg).map(|_| println!("Control transport (Via) saved as: {tr}"))
                }
            }
        }
        "sync-via" => {
            if args.len() < 2 {
                let cfg = load_config();
                println!("Saved sync transport (Sync Via): {} | Control transport: {}", cfg.sync_transport, cfg.transport);
                Ok(())
            } else {
                let tr = args[1].to_ascii_lowercase();
                if tr != "auto" && tr != "lan" && tr != "qr" && tr != "dev" && tr != "ble" {
                    Err("Usage: sync-via <auto|lan|qr|dev|ble>".to_string())
                } else {
                    let mut cfg = load_config();
                    cfg.sync_transport = tr.clone();
                    save_config(&cfg).map(|_| println!("Sync transport saved as: {tr}"))
                }
            }
        }
        "profile" => (|| -> Result<(), String> {
            let cfg = load_effective_cfg()?;
            let mdl = cfg.profile.model_display();
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "model": mdl,
                        "summary": cfg.profile.summary(),
                        "profile": cfg.profile,
                    }))
                    .unwrap_or_default()
                );
            } else {
                if mdl.is_empty() {
                    println!("{} — {}", cfg.device_name, cfg.profile.summary());
                } else {
                    println!("{} ({mdl}) — {}", cfg.device_name, cfg.profile.summary());
                }
                println!("{}", serde_json::to_string_pretty(&cfg.profile).unwrap_or_default());
            }
            Ok(())
        })(),
        "config-show" | "show-config" => {
            let cfg = load_config();
            let (reg_code, reg_label, reg_host) = tuya_cloud::describe_region_or_host(&cfg.cloud_region);
            let mdl = cfg.profile.model_display();
            let active_entry = cfg.bulbs.get(cfg.active_bulb_index);
            let active_port = active_entry.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
            let active_wmac = active_entry.map(|b| b.wifi_mac.as_str()).unwrap_or("");
            let payload = json!({
                "ok": true,
                "config_path": config_path().display().to_string(),
                "active_bulb_name": cfg.device_name,
                "active_bulb_model": mdl,
                "product_name": cfg.profile.product_name,
                "product_key": cfg.profile.product_key,
                "active_bulb_index": cfg.active_bulb_index + 1,
                "total_bulbs": cfg.bulbs.len(),
                "control_all_bulbs": cfg.control_all_bulbs,
                "ip": cfg.ip,
                "lan_port": active_port,
                "ip_port": format_ip_port(&cfg.ip, active_port),
                "wifi_mac": active_wmac,
                "device_id": cfg.device_id,
                "local_key_configured": cfg.local_key.len() == 16,
                "protocol_version": cfg.protocol_version,
                "transport_via": cfg.transport,
                "sync_transport": cfg.sync_transport,
                "ble_mac": cfg.ble_mac,
                "uuid": cfg.uuid,
                "cloud_region": reg_code,
                "cloud_region_label": reg_label,
                "cloud_endpoint_host": reg_host,
                "cloud_credentials_configured": cfg.has_cloud_credentials(),
                "qr_session_configured": cfg.has_qr_session(),
                "cloud_sources_synced": cfg.cloud_sources_synced,
                "live_sync": cfg.live_sync,
                "show_log": cfg.show_log,
                "profile_summary": cfg.profile.summary(),
            });
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else {
                println!("Config Path    : {}", config_path().display());
                println!("Active Bulb    : {} (#{}/{}, Group All={})", cfg.device_name, cfg.active_bulb_index + 1, cfg.bulbs.len(), if cfg.control_all_bulbs { "ON" } else { "OFF" });
                println!(
                    "Model / PID    : {} / {}",
                    if mdl.is_empty() { "<unknown>" } else { &mdl },
                    if cfg.profile.product_key.is_empty() { "<empty>" } else { &cfg.profile.product_key }
                );
                let lan_disp = if cfg.ip.is_empty() {
                    "<empty>".to_string()
                } else {
                    format_ip_port(&cfg.ip, active_port)
                };
                println!("LAN IP:Port    : {} (v{})", lan_disp, cfg.protocol_version);
                if !active_wmac.is_empty() {
                    println!("Wi-Fi MAC      : {active_wmac}");
                }
                println!("Device ID      : {}", if cfg.device_id.is_empty() { "<empty>" } else { &cfg.device_id });
                println!("Local Key      : {}", if cfg.local_key.len() == 16 { "<configured (16 chars, redacted)>" } else { "<not set>" });
                println!("Via / Sync     : {} / {}", cfg.transport, cfg.sync_transport);
                println!(
                    "Live Sync / Log: {} / {}",
                    if cfg.live_sync { "ON" } else { "OFF" },
                    if cfg.show_log { "Shown" } else { "Hidden" }
                );
                println!("BLE MAC / UUID : {} / {}", if cfg.ble_mac.is_empty() { "<empty>" } else { &cfg.ble_mac }, if cfg.uuid.is_empty() { "<empty>" } else { &cfg.uuid });
                println!("Tuya Developer : {} | {} (https://{})", if cfg.has_cloud_credentials() { "configured (DPAPI)" } else { "not configured" }, reg_label, reg_host);
                println!("BYOC QR Session: {}", if cfg.has_qr_session() { "active (DPAPI)" } else { "not signed in" });
                println!("Profile        : {}", cfg.profile.summary());
            }
            Ok(())
        }
        "profile-refresh" | "sync-specs" | "sync-configs" => (|| -> Result<(), String> {
            let mut cfg = load_effective_cfg()?;
            let old_sum = cfg.profile.summary();
            let sync_mode = transport_override
                .as_deref()
                .unwrap_or(cfg.sync_transport.as_str())
                .to_string();

            let persist_synced = |disk: &mut AppConfig, target_dev_id: &str, prof: DeviceProfile, new_ip: Option<String>, new_port: Option<u16>, new_wmac: Option<String>, new_proto: Option<String>| {
                let prev_idx = disk.active_bulb_index;
                let matched = if !target_dev_id.is_empty() {
                    disk.bulbs.iter().position(|b| b.device_id == target_dev_id)
                } else {
                    Some(prev_idx)
                };
                if let Some(idx) = matched {
                    disk.select_bulb(idx);
                }
                let det_name = prof.detected_name.clone();
                disk.mark_profile_synced(prof);
                if !det_name.is_empty() {
                    disk.maybe_apply_detected_name(&det_name);
                }
                if let Some(ip) = new_ip {
                    disk.ip = ip;
                }
                if let Some(p) = new_port.filter(|&v| v > 0) {
                    if let Some(b) = disk.bulbs.get_mut(disk.active_bulb_index) {
                        b.lan_port = p;
                    }
                    if p != default_lan_port() && !disk.ip.trim().is_empty() && !disk.ip.contains(':') {
                        disk.ip = format_ip_port(&disk.ip, p);
                    }
                }
                if let Some(wmac) = new_wmac {
                    let norm = normalize_mac(&wmac);
                    if !norm.is_empty() {
                        if let Some(b) = disk.bulbs.get_mut(disk.active_bulb_index) {
                            b.wifi_mac = norm;
                        }
                    }
                }
                if let Some(v) = new_proto {
                    disk.protocol_version = v;
                }
                disk.sync_active_to_bulbs();
                if matched.is_some() && prev_idx < disk.bulbs.len() && disk.active_bulb_index != prev_idx {
                    disk.select_bulb(prev_idx);
                }
            };

            let try_qr = |cfg: &mut AppConfig| -> Result<(), String> {
                if cfg.device_id.trim().is_empty() {
                    return Err("Device ID is empty.".to_string());
                }
                let mut sess = QrSession::from_config(cfg)
                    .ok_or("Cloud QR session missing (run `qr-login` first).")?;
                let res = tuya_sharing::query_qr_cloud_full(&mut sess, &cfg.device_id, &mut cfg.profile);
                let mut disk = load_config();
                sess.save_into_config(&mut disk);
                match res {
                    Ok((_dps, online)) => {
                        let mut new_ip = None;
                        let mut new_port = None;
                        let mut new_wmac = None;
                        let mut new_proto = None;
                        let saved_b = disk.bulbs.iter().find(|b| b.device_id == cfg.device_id);
                        let saved_wmac = saved_b.map(|b| b.wifi_mac.clone()).unwrap_or_default();
                        let pref_port = saved_b.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                        let mut lan_note = String::new();
                        if cfg.ip.trim().is_empty() && (!cfg.local_key.is_empty() || !saved_wmac.is_empty() || !cfg.ble_mac.is_empty()) {
                            tuya_lan::close_pooled_lan_for(&cfg.device_id);
                            let tgt = tuya_lan::CloudLanTarget {
                                device_id: cfg.device_id.clone(),
                                local_key: cfg.local_key.clone(),
                                cloud_ip: String::new(),
                                wifi_mac: saved_wmac,
                                ble_mac: cfg.ble_mac.clone(),
                                hint_ip: cfg.ip.clone(),
                                preferred_port: pref_port,
                            };
                            let hits = tuya_lan::discover_lan_for_cloud_bulbs(2, &[tgt]);
                            if let Some(ld) = hits.iter().find(|x| !x.auth_mismatch && x.device_id == cfg.device_id) {
                                let eff_p = if ld.port > 0 { ld.port } else { default_lan_port() };
                                new_ip = Some(ld.ip.clone());
                                new_port = Some(eff_p);
                                if !ld.wifi_mac.is_empty() { new_wmac = Some(ld.wifi_mac.clone()); }
                                if ld.version != "auto" { new_proto = Some(ld.version.clone()); }
                                lan_note = format!("  LAN     : {}:{} (v{} via {})", ld.ip, eff_p, ld.version, ld.discovery_source);
                            }
                        }
                        persist_synced(&mut disk, &cfg.device_id, cfg.profile.clone(), new_ip, new_port, new_wmac, new_proto);
                        save_config(&disk)?;
                        println!("Bulb specs synced via Cloud QR (Online={}):", if online { "Yes" } else { "NO" });
                        let mdl = cfg.profile.model_display();
                        if !cfg.profile.detected_name.is_empty() || !mdl.is_empty() {
                            println!(
                                "  Identity: Name='{}' | Model='{}'",
                                if cfg.profile.detected_name.is_empty() { &cfg.device_name } else { &cfg.profile.detected_name },
                                if mdl.is_empty() { "-" } else { &mdl }
                            );
                        }
                        if !lan_note.is_empty() {
                            println!("{lan_note}");
                        }
                        println!("  Before: {old_sum}");
                        println!("  After : {}", cfg.profile.summary());
                        Ok(())
                    }
                    Err(e) => {
                        let _ = save_config(&disk);
                        Err(e)
                    }
                }
            };

            let try_dev = |cfg: &mut AppConfig| -> Result<(), String> {
                if !cfg.has_cloud_credentials() || cfg.device_id.trim().is_empty() {
                    return Err("Tuya Developer credentials (cloud-setup) and Device ID are required.".to_string());
                }
                let (_dps, online) = tuya_cloud::query_cloud_full(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.device_id,
                    &mut cfg.profile,
                )?;
                let mut disk = load_config();
                let fmac = tuya_cloud::fetch_cloud_factory_infos(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    std::slice::from_ref(&cfg.device_id),
                )
                .remove(&cfg.device_id.to_ascii_lowercase())
                .unwrap_or_default();
                let saved_b = disk.bulbs.iter().find(|b| b.device_id == cfg.device_id);
                let saved_wmac = if !fmac.is_empty() { fmac.clone() } else { saved_b.map(|b| b.wifi_mac.clone()).unwrap_or_default() };
                let pref_port = saved_b.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                let mut new_ip = None;
                let mut new_port = None;
                let mut new_wmac = if !fmac.is_empty() { Some(fmac) } else { None };
                let mut new_proto = None;
                let mut lan_note = String::new();
                if cfg.ip.trim().is_empty() || !saved_wmac.is_empty() {
                    tuya_lan::close_pooled_lan_for(&cfg.device_id);
                    let tgt = tuya_lan::CloudLanTarget {
                        device_id: cfg.device_id.clone(),
                        local_key: cfg.local_key.clone(),
                        cloud_ip: String::new(),
                        wifi_mac: saved_wmac,
                        ble_mac: cfg.ble_mac.clone(),
                        hint_ip: cfg.ip.clone(),
                        preferred_port: pref_port,
                    };
                    let hits = tuya_lan::discover_lan_for_cloud_bulbs(2, &[tgt]);
                    if let Some(ld) = hits.iter().find(|x| !x.auth_mismatch && x.device_id == cfg.device_id) {
                        let eff_p = if ld.port > 0 { ld.port } else { default_lan_port() };
                        new_ip = Some(ld.ip.clone());
                        new_port = Some(eff_p);
                        if !ld.wifi_mac.is_empty() { new_wmac = Some(ld.wifi_mac.clone()); }
                        if ld.version != "auto" { new_proto = Some(ld.version.clone()); }
                        lan_note = format!("  LAN     : {}:{} (v{} via {})", ld.ip, eff_p, ld.version, ld.discovery_source);
                    }
                }
                persist_synced(&mut disk, &cfg.device_id, cfg.profile.clone(), new_ip, new_port, new_wmac, new_proto);
                save_config(&disk)?;
                println!("Bulb specs synced via Tuya Developer (Online={}):", if online { "Yes" } else { "NO" });
                let mdl = cfg.profile.model_display();
                if !cfg.profile.detected_name.is_empty() || !mdl.is_empty() {
                    println!(
                        "  Identity: Name='{}' | Model='{}'",
                        if cfg.profile.detected_name.is_empty() { &cfg.device_name } else { &cfg.profile.detected_name },
                        if mdl.is_empty() { "-" } else { &mdl }
                    );
                }
                if !lan_note.is_empty() {
                    println!("{lan_note}");
                }
                println!("  Before: {old_sum}");
                println!("  After : {}", cfg.profile.summary());
                Ok(())
            };

            let try_lan = |cfg: &mut AppConfig, force: bool| -> Result<(), String> {
                if cfg.device_id.trim().is_empty() || cfg.local_key.len() != 16 {
                    return Err("Device ID and 16-char Local Key are required for LAN specs sync.".to_string());
                }
                let res = tuya_lan::pooled_query_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version)?;
                if force {
                    cfg.profile.force_infer_from_live_dps(&res.dps, "lan");
                } else {
                    cfg.profile.infer_from_live_dps(&res.dps, "lan");
                }
                cfg.profile.apply_local_identity("", &format!("Tuya LAN v{}", res.version));
                let mut disk = load_config();
                persist_synced(
                    &mut disk,
                    &cfg.device_id,
                    cfg.profile.clone(),
                    if res.ip_changed { Some(res.resolved_ip.clone()) } else { None },
                    None,
                    None,
                    if res.version != "auto" { Some(res.version.clone()) } else { None },
                );
                save_config(&disk)?;
                println!(
                    "Bulb specs synced via LAN v{} ({} | {}ms):",
                    res.version, res.resolved_ip, res.elapsed_ms
                );
                println!("  Before: {old_sum}");
                println!("  After : {}", cfg.profile.summary());
                Ok(())
            };

            let try_ble = |cfg: &mut AppConfig, force: bool| -> Result<(), String> {
                if cfg.ble_mac.trim().is_empty() || cfg.device_id.trim().is_empty() || cfg.local_key.len() < 6 {
                    return Err("BLE MAC, Device ID and Local Key are required for BLE specs sync.".to_string());
                }
                let (dps, hw) = ble::ble_query_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key)?;
                if force {
                    cfg.profile.force_infer_from_live_dps(&dps, "ble");
                } else {
                    cfg.profile.infer_from_live_dps(&dps, "ble");
                }
                let pid = ble::parse_ble_hw_pid(&hw).unwrap_or_default();
                cfg.profile.apply_local_identity(&pid, "Tuya BLE");
                let mut disk = load_config();
                persist_synced(&mut disk, &cfg.device_id, cfg.profile.clone(), None, None, None, None);
                save_config(&disk)?;
                println!("Bulb specs synced via BLE ({hw}):");
                println!("  Before: {old_sum}");
                println!("  After : {}", cfg.profile.summary());
                Ok(())
            };

            match sync_mode.as_str() {
                "qr" => try_qr(&mut cfg),
                "dev" => try_dev(&mut cfg),
                "lan" => try_lan(&mut cfg, true),
                "ble" => try_ble(&mut cfg, true),
                _ => {
                    // Auto priority for Specs Sync: Cloud QR -> Tuya Dev -> LAN -> BLE
                    let mut errs = Vec::new();
                    if cfg.has_qr_session() && !cfg.device_id.trim().is_empty() {
                        match try_qr(&mut cfg) {
                            Ok(()) => return Ok(()),
                            Err(e) => errs.push(format!("Cloud QR: {e}")),
                        }
                    }
                    if cfg.has_cloud_credentials() && !cfg.device_id.trim().is_empty() {
                        match try_dev(&mut cfg) {
                            Ok(()) => return Ok(()),
                            Err(e) => errs.push(format!("Tuya Dev: {e}")),
                        }
                    }
                    if !cfg.device_id.trim().is_empty() && cfg.local_key.len() == 16 {
                        match try_lan(&mut cfg, false) {
                            Ok(()) => return Ok(()),
                            Err(e) => errs.push(format!("LAN: {e}")),
                        }
                    }
                    if !cfg.ble_mac.trim().is_empty() && !cfg.device_id.trim().is_empty() && cfg.local_key.len() >= 6 {
                        match try_ble(&mut cfg, false) {
                            Ok(()) => return Ok(()),
                            Err(e) => errs.push(format!("BLE: {e}")),
                        }
                    }
                    if errs.is_empty() {
                        Err("Configure Cloud keys (cloud-setup) or LAN/BLE credentials before syncing specs.".to_string())
                    } else {
                        Err(format!("Auto specs sync failed ({})", errs.join(" | ")))
                    }
                }
            }
        })(),
        "firmware-check" => (|| -> Result<(), String> {
            let cfg = load_effective_cfg()?;
            if !cfg.has_cloud_credentials() {
                return Err("BYOK Cloud keys required: run `cloud-setup <region> <access_id> <access_secret>` first.".to_string());
            }
            if cfg.device_id.trim().is_empty() {
                return Err("Device ID is empty in smartbulb_config.json.".to_string());
            }
            let mods = tuya_cloud::check_firmware_updates(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.device_id,
            )?;
            if json_mode {
                let items: Vec<Value> = mods
                    .iter()
                    .map(|m| {
                        json!({
                            "channel": m.channel,
                            "type_desc": m.type_desc,
                            "current_version": m.current_version,
                            "target_version": m.target_version,
                            "upgrade_status": m.upgrade_status,
                            "status_text": m.status_text(),
                            "has_update": m.has_update(),
                            "desc": m.desc,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "device_id": cfg.device_id,
                        "has_update": mods.iter().any(|m| m.has_update()),
                        "modules": items,
                    }))
                    .unwrap_or_default()
                );
                return Ok(());
            }
            if mods.is_empty() {
                println!("Tuya Cloud returned 0 firmware modules for device {}.", cfg.device_id);
                return Ok(());
            }
            let mut any_upd = false;
            println!("Firmware modules for {} ({}):", cfg.device_id, mods.len());
            for m in &mods {
                let ver = if m.has_update() && !m.target_version.is_empty() {
                    any_upd = true;
                    format!("{} -> {}", m.current_version, m.target_version)
                } else {
                    m.current_version.clone()
                };
                println!("  * [ch {}] {}: v{} [{}]", m.channel, m.type_desc, ver, m.status_text());
                if !m.desc.is_empty() {
                    println!("      Notes: {}", m.desc);
                }
            }
            if any_upd {
                println!("Update available! Run `SmartBulbLAN-CLI.exe firmware-update [channel] --confirm` to install.");
            } else {
                println!("All firmware modules are up to date.");
            }
            Ok(())
        })(),
        "firmware-progress" => (|| -> Result<(), String> {
            let cfg = load_effective_cfg()?;
            if !cfg.has_cloud_credentials() {
                return Err("BYOK Cloud keys required: run `cloud-setup <region> <access_id> <access_secret>` first.".to_string());
            }
            if cfg.device_id.trim().is_empty() {
                return Err("Device ID is empty in smartbulb_config.json.".to_string());
            }
            let channel: i64 = match args.get(1) {
                Some(raw) => {
                    let ch = raw
                        .trim()
                        .parse::<i64>()
                        .map_err(|_| format!("Invalid firmware channel '{raw}' (expected non-negative integer)."))?;
                    if ch < 0 {
                        return Err(format!("Invalid firmware channel '{raw}' (expected non-negative integer)."));
                    }
                    ch
                }
                None => 0,
            };
            let pr = tuya_cloud::get_firmware_progress(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.device_id,
                channel,
            )?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "device_id": cfg.device_id,
                        "channel": pr.channel,
                        "progress": pr.progress,
                        "status": pr.status,
                        "status_text": pr.status_text(),
                        "current_version": pr.current_version,
                        "target_version": pr.target_version,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "OTA Progress for {} [ch {}]: {}% [{}] ({} -> {})",
                    cfg.device_name,
                    pr.channel,
                    pr.progress,
                    pr.status_text(),
                    pr.current_version,
                    pr.target_version
                );
            }
            Ok(())
        })(),
        "firmware-update" => (|| -> Result<(), String> {
            let cfg = load_effective_cfg()?;
            if !cfg.has_cloud_credentials() {
                return Err("BYOK Cloud keys required: run `cloud-setup <region> <access_id> <access_secret>` first.".to_string());
            }
            if cfg.device_id.trim().is_empty() {
                return Err("Device ID is empty in smartbulb_config.json.".to_string());
            }
            let mut confirmed = false;
            let mut chan_arg: Option<i64> = None;
            for a in args.iter().skip(1) {
                if a == "--confirm" || a == "-y" {
                    confirmed = true;
                } else if let Ok(ch) = a.parse::<i64>() {
                    if ch < 0 {
                        return Err(format!("Invalid firmware channel '{a}' (expected non-negative integer)."));
                    }
                    chan_arg = Some(ch);
                } else {
                    return Err(format!("Unknown argument '{a}' for firmware-update. Usage: firmware-update [channel] [--confirm]"));
                }
            }

            let mods = tuya_cloud::check_firmware_updates(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.device_id,
            )?;
            let target = if let Some(ch) = chan_arg {
                mods.iter().find(|m| m.channel == ch && m.has_update())
            } else {
                mods.iter().find(|m| m.has_update())
            };
            let Some(fw) = target else {
                println!("No OTA firmware update is currently available for device {}.", cfg.device_id);
                for m in &mods {
                    println!("  * [ch {}] {}: v{} [{}]", m.channel, m.type_desc, m.current_version, m.status_text());
                }
                return Ok(());
            };
            if !confirmed {
                println!(
                    "Update available on channel {} ({}): v{} -> v{}",
                    fw.channel, fw.type_desc, fw.current_version, fw.target_version
                );
                if !fw.desc.is_empty() {
                    println!("Release notes: {}", fw.desc);
                }
                println!("WARNING: Do NOT cut power to the bulb during an OTA firmware update!");
                println!(
                    "To start this update, re-run with confirmation:\n  SmartBulbLAN-CLI.exe firmware-update {} --confirm",
                    fw.channel
                );
                return Ok(());
            }

            tuya_cloud::start_firmware_upgrade(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &cfg.device_id,
                fw.channel,
            )?;
            println!(
                "OTA firmware update STARTED on channel {} ({}: v{} -> v{}). Keep power ON!",
                fw.channel, fw.type_desc, fw.current_version, fw.target_version
            );
            let mut last_pct = -1i64;
            for _ in 0..12 {
                std::thread::sleep(std::time::Duration::from_secs(5));
                match tuya_cloud::get_firmware_progress(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.device_id,
                    fw.channel,
                ) {
                    Ok(pr) => {
                        if pr.progress != last_pct || pr.status == 3 || pr.status == 4 || pr.status == 7 {
                            println!("  Progress (ch {}): {}% [{}]", pr.channel, pr.progress, pr.status_text());
                            last_pct = pr.progress;
                        }
                        if pr.status == 3 || pr.progress >= 100 {
                            println!("OTA firmware update COMPLETED! The bulb may reboot briefly.");
                            return Ok(());
                        }
                        if pr.status == 4 || pr.status == 7 {
                            return Err(format!("OTA firmware update ended with status: {}.", pr.status_text()));
                        }
                    }
                    Err(e) => println!("  Progress poll note: {e}"),
                }
            }
            println!("OTA update is still running in the background. Run `firmware-check` in a minute.");
            Ok(())
        })(),
        "export-config" => {
            if args.len() < 2 {
                Err("Usage: export-config <output.json> [--include-secrets | --encrypted [passphrase]]".to_string())
            } else {
                let path = std::path::PathBuf::from(&args[1]);
                let include_secrets = args.iter().skip(2).any(|a| a == "--include-secrets");
                let enc_pos = args.iter().skip(2).position(|a| a == "--encrypted" || a.starts_with("--encrypted="));
                if include_secrets && enc_pos.is_some() {
                    Err("Cannot combine --include-secrets with --encrypted (--encrypted already includes all secrets safely inside AES-256-GCM).".to_string())
                } else if let Some(rel_idx) = enc_pos {
                    let arg_idx = 2 + rel_idx;
                    let inline_pass = if let Some(v) = args[arg_idx].strip_prefix("--encrypted=") {
                        Some(v.to_string())
                    } else {
                        args.get(arg_idx + 1).cloned()
                    };
                    let pass_opt = inline_pass
                        .filter(|s| !s.is_empty())
                        .or_else(|| std::env::var("SMARTBULB_BACKUP_PASSPHRASE").ok().filter(|s| !s.is_empty()));
                    match pass_opt {
                        None => Err("Encrypted export requires a passphrase: pass `--encrypted <passphrase>` or set SMARTBULB_BACKUP_PASSPHRASE.".to_string()),
                        Some(pass) => {
                            let cfg = load_config();
                            export_config_encrypted_to_path(&path, &cfg, &pass).map(|_| {
                                println!(
                                    "Exported ENCRYPTED portable backup (EnvelopeV1 AES-256-GCM + PBKDF2-SHA256 600k) to {}",
                                    path.display()
                                );
                            })
                        }
                    }
                } else {
                    let cfg = load_config();
                    export_config_to_path(&path, &cfg, include_secrets).map(|_| {
                        if include_secrets {
                            println!(
                                "Exported FULL portable config (WITH plaintext secrets — keep private!) to {}",
                                path.display()
                            );
                        } else {
                            println!(
                                "Exported portable config (without passwords/tokens) to {}",
                                path.display()
                            );
                        }
                    })
                }
            }
        }
        "import-config" => {
            if args.len() < 2 {
                Err("Usage: import-config <input.json> [--passphrase <passphrase>]".to_string())
            } else {
                let path = std::path::PathBuf::from(&args[1]);
                let mut pass: Option<String> = None;
                let mut i = 2;
                while i < args.len() {
                    if let Some(v) = args[i].strip_prefix("--passphrase=") {
                        pass = Some(v.to_string());
                    } else if args[i] == "--passphrase" && i + 1 < args.len() {
                        pass = Some(args[i + 1].clone());
                        i += 1;
                    }
                    i += 1;
                }
                let pass = pass
                    .filter(|s| !s.is_empty())
                    .or_else(|| std::env::var("SMARTBULB_BACKUP_PASSPHRASE").ok().filter(|s| !s.is_empty()));
                import_config_with_passphrase(&path, pass.as_deref()).and_then(|imported| {
                    save_config(&imported).map(|_| {
                        println!(
                            "Imported configuration from {} -> saved to {} (secrets sealed with EnvelopeV1 vault).",
                            path.display(),
                            config_path().display()
                        );
                    })
                })
            }
        }
        "config" => (|| -> Result<(), String> {
            if args.len() < 4 {
                return Err("Usage: config <ip> <device_id> <local_key_16> [auto|3.3|3.4|3.5] [auto|lan|qr|dev|ble] [ble_mac]".to_string());
            }
            let raw_ip = args[1].trim();
            let (ip_clean, lan_port) = parse_ip_and_port(raw_ip, default_lan_port());
            if !ip_clean.is_empty() && ip_clean.parse::<std::net::Ipv4Addr>().is_err() {
                return Err(format!("Invalid IPv4 address '{raw_ip}' (use IP or IP:PORT)."));
            }
            let dev_id = args[2].trim();
            if dev_id.is_empty() {
                return Err("Device ID cannot be empty.".to_string());
            }
            let lk = args[3].as_str();
            if lk.len() != 16 {
                return Err(format!("Local Key must be exactly 16 characters (got {}).", lk.len()));
            }
            let mut cfg = load_config();
            cfg.ip = if lan_port != default_lan_port() && !ip_clean.is_empty() {
                format_ip_port(&ip_clean, lan_port)
            } else {
                ip_clean
            };
            if let Some(b) = cfg.bulbs.get_mut(cfg.active_bulb_index) {
                b.lan_port = lan_port;
            }
            let _ = cfg.apply_device_id_change(dev_id.to_string());
            cfg.local_key = lk.to_string();
            if let Some(v) = args.get(4) {
                let vn = v.trim().to_ascii_lowercase();
                if !matches!(vn.as_str(), "auto" | "3.3" | "3.4" | "3.5") {
                    return Err(format!("Invalid protocol version '{v}' (expected auto|3.3|3.4|3.5)."));
                }
                cfg.protocol_version = vn;
            }
            if let Some(t) = args.get(5) {
                let tn = t.trim().to_ascii_lowercase();
                if !matches!(tn.as_str(), "auto" | "lan" | "qr" | "dev" | "ble") {
                    return Err(format!("Invalid transport '{t}' (expected auto|lan|qr|dev|ble)."));
                }
                cfg.transport = tn;
            }
            if let Some(m) = args.get(6) {
                let mt = m.trim();
                if !mt.is_empty() {
                    ble::parse_mac(mt)?;
                }
                cfg.ble_mac = mt.to_string();
            }
            save_config(&cfg).map(|_| println!("Configuration saved to {}", config_path().display()))
        })(),
        "status" => (|| -> Result<(), String> {
            let targets = resolve_cli_targets(&flags)?;
            if !flags.all_bulbs && targets.len() == 1 {
                let cfg = &targets[0].1;
                let st = query_live_status(cfg)?;
                let mut parsed = BulbState::initial();
                parsed.online = Some(st.online);
                parsed.update_from_dps_with_profile(&st.dps, &cfg.profile);
                if json_mode {
                    let payload = json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "transport": st.transport,
                        "target": st.target,
                        "detail": st.detail,
                        "online": st.online,
                        "elapsed_ms": st.elapsed_ms,
                        "state": {
                            "power": parsed.power,
                            "work_mode": parsed.work_mode,
                            "brightness_pct": parsed.brightness_pct,
                            "temp_pct": parsed.temp_pct,
                            "rgb": [parsed.rgb.0, parsed.rgb.1, parsed.rgb.2],
                            "scene_index": parsed.scene_index,
                            "countdown_sec": parsed.countdown_sec,
                        },
                        "profile_summary": cfg.profile.summary(),
                        "dps": st.dps,
                    });
                    println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
                } else {
                    println!("Bulb '{}' — {} ({}):", cfg.device_name, st.target, st.detail);
                    println!("{}", cfg.profile.summary());
                    println!("{}", serde_json::to_string_pretty(&st.dps).unwrap_or_default());
                }
                return Ok(());
            }

            let results: Vec<(usize, AppConfig, Result<LiveStatus, String>)> = thread::scope(|s| {
                let hs: Vec<_> = targets
                    .into_iter()
                    .map(|(idx, cfg)| {
                        s.spawn(move || {
                            let r = query_live_status(&cfg);
                            (idx, cfg, r)
                        })
                    })
                    .collect();
                hs.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let total = results.len();
            let ok_cnt = results.iter().filter(|(_, _, r)| r.is_ok()).count();
            if json_mode {
                let items: Vec<Value> = results
                    .iter()
                    .map(|(idx, cfg, r)| match r {
                        Ok(st) => {
                            let mut parsed = BulbState::initial();
                            parsed.online = Some(st.online);
                            parsed.update_from_dps_with_profile(&st.dps, &cfg.profile);
                            json!({
                                "index": idx + 1,
                                "name": cfg.device_name,
                                "device_id": cfg.device_id,
                                "ok": true,
                                "transport": st.transport,
                                "target": st.target,
                                "detail": st.detail,
                                "online": st.online,
                                "state": {
                                    "power": parsed.power,
                                    "work_mode": parsed.work_mode,
                                    "brightness_pct": parsed.brightness_pct,
                                    "temp_pct": parsed.temp_pct,
                                    "rgb": [parsed.rgb.0, parsed.rgb.1, parsed.rgb.2],
                                },
                                "dps": st.dps,
                            })
                        }
                        Err(e) => json!({
                            "index": idx + 1,
                            "name": cfg.device_name,
                            "device_id": cfg.device_id,
                            "ok": false,
                            "error": e,
                        }),
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": ok_cnt == total,
                        "all": true,
                        "succeeded": ok_cnt,
                        "total": total,
                        "results": items,
                    }))
                    .unwrap_or_default()
                );
            } else {
                for (idx, cfg, r) in &results {
                    match r {
                        Ok(st) => {
                            let mut parsed = BulbState::initial();
                            parsed.online = Some(st.online);
                            parsed.update_from_dps_with_profile(&st.dps, &cfg.profile);
                            println!(
                                "  [{}. {}] {} | {} {}% ({})",
                                idx + 1,
                                cfg.device_name,
                                if parsed.power { "ON" } else { "OFF" },
                                parsed.work_mode,
                                parsed.brightness_pct,
                                st.detail
                            );
                        }
                        Err(e) => eprintln!("  [{}. {}] ERROR: {}", idx + 1, cfg.device_name, e),
                    }
                }
            }
            if ok_cnt == total {
                Ok(())
            } else {
                Err(format!("status failed on {} of {total} bulb(s).", total - ok_cnt))
            }
        })(),
        "on" => run_control_targets(&flags, "on", |cfg| {
            send_dps_cfg(cfg, &build_power_dps_p(true, &cfg.profile))
        }),
        "off" => run_control_targets(&flags, "off", |cfg| {
            send_dps_cfg(cfg, &build_power_dps_p(false, &cfg.profile))
        }),
        "bright" | "brightness" => (|| -> Result<(), String> {
            if args.len() < 2 {
                return Err("Usage: bright <1..100>".to_string());
            }
            let br = parse_u32_range(&args[1], "brightness", 1, 100)?;
            run_control_targets(&flags, "bright", |cfg| {
                let mut cur = BulbState::initial();
                if let Ok(live) = query_live_status(cfg) {
                    cur.update_from_dps_with_profile(&live.dps, &cfg.profile);
                }
                let dps = match cur.work_mode.as_str() {
                    "colour" if cfg.profile.has_colour => {
                        let (r, g, b) = cur.rgb;
                        build_color_dps_p(r, g, b, Some(br), &cfg.profile)
                    }
                    "scene" if cfg.profile.has_scene => {
                        let idx = cur.scene_index.unwrap_or(0);
                        build_scene_dps_scaled(idx, br, &cfg.profile)
                    }
                    _ => build_white_dps_p(br, cur.temp_pct, &cfg.profile),
                };
                send_dps_cfg(cfg, &dps)
            })
        })(),
        "white" => (|| -> Result<(), String> {
            if args.len() < 3 {
                return Err("Usage: white <bright_1..100> <temp_0..100>".to_string());
            }
            let br = parse_u32_range(&args[1], "brightness", 1, 100)?;
            let tp = parse_u32_range(&args[2], "white temperature", 0, 100)?;
            run_control_targets(&flags, "white", |cfg| {
                send_dps_cfg(cfg, &build_white_dps_p(br, tp, &cfg.profile))
            })
        })(),
        "color" => (|| -> Result<(), String> {
            if args.len() < 4 {
                return Err("Usage: color <r> <g> <b> [bright_1..100]".to_string());
            }
            let r = parse_u32_range(&args[1], "red (r)", 0, 255)? as u8;
            let g = parse_u32_range(&args[2], "green (g)", 0, 255)? as u8;
            let b = parse_u32_range(&args[3], "blue (b)", 0, 255)? as u8;
            let br = match args.get(4) {
                Some(raw) => Some(parse_u32_range(raw, "brightness", 1, 100)?),
                None => None,
            };
            run_control_targets(&flags, "color", |cfg| {
                send_dps_cfg(cfg, &build_color_dps_p(r, g, b, br, &cfg.profile))
            })
        })(),
        "scene" => (|| -> Result<(), String> {
            let max_idx = SCENE_PRESETS.len().saturating_sub(1) as u32;
            let raw_idx = args
                .get(1)
                .ok_or_else(|| format!("Usage: scene <0..{max_idx}> [bright_1..100]"))?;
            let idx = parse_u32_range(raw_idx, "scene index", 0, max_idx)? as usize;
            let br_opt = match args.get(2) {
                Some(raw) => Some(parse_u32_range(raw, "brightness", 1, 100)?),
                None => None,
            };
            run_control_targets(&flags, "scene", |cfg| {
                let dps = match br_opt {
                    Some(br) => build_scene_dps_scaled(idx, br, &cfg.profile),
                    None => build_scene_dps_p(idx, &cfg.profile),
                };
                send_dps_cfg(cfg, &dps)
            })
        })(),
        "timer" => (|| -> Result<(), String> {
            let raw_mins = args.get(1).ok_or("Usage: timer <minutes> (0 = clear)")?;
            let mins = raw_mins
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("Invalid minutes '{raw_mins}' (expected non-negative integer)."))?;
            run_control_targets(&flags, "timer", |cfg| {
                let max_s = if cfg.profile.countdown_max > 0 { cfg.profile.countdown_max } else { 86_400 };
                let secs = mins.saturating_mul(60).min(max_s);
                send_dps_cfg(cfg, &build_countdown_dps_p(secs, &cfg.profile))
            })
        })(),
        "dp" => (|| -> Result<(), String> {
            if args.len() < 3 {
                return Err("Usage: dp <id_or_code> <value>".to_string());
            }
            let dp_id = validate_cli_dp_id(&args[1])?;
            let mut m = Map::new();
            let raw = args[2].trim();
            let val = if raw.eq_ignore_ascii_case("true") {
                Value::Bool(true)
            } else if raw.eq_ignore_ascii_case("false") {
                Value::Bool(false)
            } else if let Ok(n) = raw.parse::<i64>() {
                Value::from(n)
            } else if (raw.starts_with('{') && raw.ends_with('}'))
                || (raw.starts_with('[') && raw.ends_with(']'))
            {
                serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
            } else {
                Value::String(raw.to_string())
            };
            m.insert(dp_id, val);
            run_control_targets(&flags, "dp", |cfg| send_dps_cfg(cfg, &m))
        })(),
        "gui" => handle_gui_command(&args, json_mode),
        "about" | "version" | "--version" | "-v" => {
            if json_mode {
                let payload = json!({
                    "ok": true,
                    "name": "SmartBulb-LAN",
                    "version": env!("CARGO_PKG_VERSION"),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "author": "Jaefferson Queiroz",
                    "ai_assisted": "Antigravity (Google DeepMind)",
                    "license": "MIT",
                    "transports": ["lan", "dev", "qr", "ble"],
                    "config_path": config_path().display().to_string(),
                    "repository": "https://github.com/v87bo/SmartBulb-LAN",
                    "releases": "https://github.com/v87bo/SmartBulb-LAN/releases",
                });
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else {
                println!("SmartBulb-LAN v{} ({} {} — Native Rust)", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
                println!("Author & Maintainer : Jaefferson Queiroz");
                println!("AI-Assisted Dev     : Antigravity (Google DeepMind)");
                println!("License             : MIT (Copyright (c) 2026 Jaefferson Queiroz)");
                println!("Transports          : Local LAN (v3.3-v3.5) | BYOK Tuya Dev (TLS 1.3/1.2) | BYOC QR | BLE GATT");
                println!("Config Path         : {}", config_path().display());
                println!("Repository          : https://github.com/v87bo/SmartBulb-LAN");
                println!("Releases            : https://github.com/v87bo/SmartBulb-LAN/releases");
            }
            Ok(())
        }
        "cloud-lock" | "freeze" => {
            load_effective_cfg().and_then(|cfg| handle_cloud_lock(&cfg, &args, json_mode))
        }
        "queue-state" | "desired" => {
            load_effective_cfg().and_then(|cfg| handle_queue_state(&cfg, &args, json_mode))
        }
        "insights" | "cloud-insights" | "diagnostics" => {
            load_effective_cfg().and_then(|cfg| handle_insights(&cfg, &args, json_mode))
        }
        "qr-scenes" => handle_qr_scenes(json_mode),
        "qr-scene-run" | "qr-trigger-scene" => handle_qr_scene_run(&args, json_mode),
        "energy" | "consumption" => {
            if flags.all_bulbs {
                let cfg = load_config();
                handle_energy(&cfg, true, &args, json_mode)
            } else {
                load_effective_cfg().and_then(|cfg| handle_energy(&cfg, false, &args, json_mode))
            }
        }
        "energy-config" | "tariff" => {
            handle_energy_config(flags.bulb_selector.as_deref(), &args, json_mode)
        }
        "device-info" | "bulb-info" => {
            handle_device_info(flags.bulb_selector.as_deref(), &args, json_mode)
        }
        "cloud-pulse" | "pulse" => handle_cloud_pulse(&args, json_mode),
        "ai-auth" | "ai-consent" => (|| -> Result<(), String> {
            use smartbulb_lan::ai_auth::{masked_2fa_code, AiAuthSession, AiTier};
            use smartbulb_lan::i18n::{self, Lang};
            if !platform::is_interactive_human_tty() {
                return Err(
                    "[ERR_TTY_REQUIRED] `ai-auth` requires an interactive physical human terminal (piped/non-TTY AI execution is blocked by design). On Windows GUI, use `gui request` to prompt the user on screen."
                        .to_string(),
                );
            }
            let cfg = load_config();
            let lang = i18n::resolve_lang(&cfg.language);
            let mut tier = AiTier::LightControl;
            let mut ttl_secs: Option<u64> = Some(900);
            let mut run_mcp = false;
            let mut allow_cloud = false;
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                if let Some(v) = a.strip_prefix("--tier=").or_else(|| a.strip_prefix("--ai-tier=")) {
                    tier = AiTier::from_str_name(v)
                        .filter(|&t| t != AiTier::Off)
                        .ok_or_else(|| format!("Invalid tier '{v}' (use audit|light|lab|unrestricted)."))?;
                } else if (a == "--tier" || a == "--ai-tier") && i + 1 < args.len() {
                    tier = AiTier::from_str_name(&args[i + 1])
                        .filter(|&t| t != AiTier::Off)
                        .ok_or_else(|| format!("Invalid tier '{}'.", args[i + 1]))?;
                    i += 1;
                } else if let Some(v) = a.strip_prefix("--ttl=").or_else(|| a.strip_prefix("--ai-ttl=")) {
                    let s = v.trim().parse::<u64>().map_err(|_| format!("Invalid TTL '{v}'."))?;
                    ttl_secs = if s == 0 { None } else { Some(s.clamp(60, 86_400)) };
                } else if a == "--run-mcp" {
                    run_mcp = true;
                } else if a == "--allow-cloud" {
                    allow_cloud = true;
                }
                i += 1;
            }

            let ttl_label = match ttl_secs {
                Some(s) => format!("{} min", s / 60),
                None => if lang == Lang::PtBr { "Sem limite".to_string() } else { "No limit".to_string() },
            };
            let cloud_label = if allow_cloud {
                if lang == Lang::PtBr { "OPT-IN (cota limitada + disjuntor WAF/429)" } else { "OPT-IN (rate-limited + WAF/429 breaker)" }
            } else if lang == Lang::PtBr {
                "DESATIVADA (somente LAN local)"
            } else {
                "DISABLED (local LAN-only)"
            };
            if lang == Lang::PtBr {
                println!("=== SmartBulb-LAN — Autorização de Acesso IA (2FA · Zero Arquivos) ===");
                println!("Nível escolhido : {} | Validade: {} | Nuvem: {cloud_label}", tier.code_name(), ttl_label);
                println!("Guarda IA       : ATIVA (anti-strobe 1,5s · proteção Flash · OTA/Unbind bloqueados · auto-revogação em loop)");
                println!("Termo           : {}", i18n::tr(Lang::PtBr, i18n::TextKey::AiAuthTermsBody));
                if tier.is_high_risk() {
                    println!("AVISO           : {}", i18n::tr(Lang::PtBr, i18n::TextKey::AiAuthTermsUnrestrictedWarn));
                }
                println!("\nDigite ACEITO (ou I ACCEPT) no seu teclado físico para confirmar:");
            } else {
                println!("=== SmartBulb-LAN — AI Access Authorization (2FA · Zero Disk Files) ===");
                println!("Selected Tier   : {} | Time Limit: {} | Cloud: {cloud_label}", tier.code_name(), ttl_label);
                println!("Safety Governor : ON (1.5s anti-strobe · Flash-wear shield · OTA/Unbind locked · runaway auto-revoke)");
                println!("Terms           : {}", i18n::tr(Lang::En, i18n::TextKey::AiAuthTermsBody));
                if tier.is_high_risk() {
                    println!("WARNING         : {}", i18n::tr(Lang::En, i18n::TextKey::AiAuthTermsUnrestrictedWarn));
                }
                println!("\nType I ACCEPT (or ACEITO) on your physical keyboard to continue:");
            }

            let answer = platform::read_physical_tty_line()?;
            let ok_terms = answer.eq_ignore_ascii_case("I ACCEPT") || answer.eq_ignore_ascii_case("ACEITO");
            if !ok_terms {
                return Err("Authorization cancelled — responsibility terms were not accepted.".to_string());
            }

            let mut sess = AiAuthSession::new();
            let code = sess
                .activate_with_options(tier, ttl_secs, true, allow_cloud)
                .map_err(|(c, m)| format!("[{c}] {m}"))?;

            if lang == Lang::PtBr {
                println!("\nCódigo 2FA gerado em RAM (0 arquivos .tok): {}", masked_2fa_code());
                println!("Pressione ENTER quando ninguém estiver vendo sua tela para revelar o código...");
            } else {
                println!("\n2FA code generated in RAM (0 `.tok` files): {}", masked_2fa_code());
                println!("Press ENTER when your screen is private to reveal the 2FA code...");
            }
            let _ = platform::read_physical_tty_line()?;

            if lang == Lang::PtBr {
                println!("\n  CÓDIGO 2FA : {code}");
                println!("  Uso        : passe `--token={code}` ou `SMARTBULB_AI_TOKEN={code}` à sua IA.");
                println!("  Segurança  : bloqueio em 5 erros + Guarda IA (anti-strobe, Flash, WAF/429 & loop kill).");
            } else {
                println!("\n  2FA CODE   : {code}");
                println!("  Usage      : pass `--token={code}` or `SMARTBULB_AI_TOKEN={code}` to your AI.");
                println!("  Security   : 5-error lockout + Safety Governor (anti-strobe, Flash, WAF/429 & runaway kill).");
            }

            if run_mcp {
                let mcp_tier = match tier {
                    AiTier::Off => mcp::McpTier::Off,
                    AiTier::AuditOnly => mcp::McpTier::AuditOnly,
                    AiTier::LightControl => mcp::McpTier::LightControl,
                    AiTier::FullLab => mcp::McpTier::FullLab,
                    AiTier::Unrestricted => mcp::McpTier::Unrestricted,
                };
                eprintln!(
                    "[MCP] Starting stdio server (tier={}, cloud={}, 2FA RAM-only + Safety Governor active)...",
                    tier.code_name(),
                    if allow_cloud { "OPT-IN" } else { "LAN-only" }
                );
                mcp::run_mcp_stdio_loop(mcp_tier, Some(sess), None, allow_cloud)?;
            }
            Ok(())
        })(),
        "anchor" | "home-anchor" => handle_anchor(&args),
        other => Err(format!("Unknown command: '{other}'. Use --help.")),
    };

    if res.is_ok()
        && matches!(
            cmd.as_str(),
            "via"
                | "sync-via"
                | "live-sync"
                | "show-log"
                | "theme"
                | "lang"
                | "language"
                | "hotkeys"
                | "global-hotkeys"
                | "energy-monitor"
                | "energy-config"
                | "energy"
                | "device-info"
                | "bulb-info"
                | "cloud-pulse"
                | "pulse"
                | "tariff"
                | "bulb-route"
                | "bulb-use"
                | "use-bulb"
                | "bulb-add"
                | "add-bulb"
                | "bulb-rename"
                | "rename-bulb"
                | "bulb-remove"
                | "remove-bulb"
                | "config"
                | "cloud-setup"
                | "cloud-clear"
                | "cloud-devices"
                | "cloud-token"
                | "cloud-regions"
                | "cloud-servers"
                | "detect-regions"
                | "qr-login"
                | "qr-devices"
                | "qr-refresh"
                | "qr-keepalive"
                | "qr-logout"
                | "pair-ble"
                | "provision-ap"
                | "unbind"
                | "import-config"
                | "profile-refresh"
                | "sync-specs"
                | "sync-configs"
        )
    {
        platform::notify_running_gui_sync(false);
    }

    if let Err(e) = res {
        if json_mode {
            println!("{}", json!({ "ok": false, "error": e }));
        } else {
            eprintln!("ERROR: {e}");
        }
        std::process::exit(1);
    }
}
