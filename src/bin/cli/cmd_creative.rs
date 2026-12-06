use crate::args::parse_u32_range;
use serde_json::{json, Map, Value};
use smartbulb_lan::config::*;
use smartbulb_lan::energy::{self, EnergyPeriod};
use smartbulb_lan::tuya_cloud_ext;
use smartbulb_lan::tuya_sharing;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms_u64() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn require_dev_cloud(cfg: &AppConfig) -> Result<(&str, &str, &str, &str), String> {
    if !cfg.has_cloud_credentials() {
        return Err(
            "Configure Tuya Developer BYOK keys first (`cloud-setup <region> <id> <secret>` or GUI [Cloud Setup])."
                .to_string(),
        );
    }
    let dev_id = cfg.device_id.trim();
    if dev_id.is_empty() {
        return Err("Active bulb has no Device ID configured.".to_string());
    }
    Ok((
        cfg.cloud_region.as_str(),
        cfg.cloud_access_id.as_str(),
        cfg.cloud_access_secret.as_str(),
        dev_id,
    ))
}

fn fmt_duration_human(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else if mins > 0 {
        format!("{mins}m {secs:02}s")
    } else {
        format!("{secs}s")
    }
}

fn fmt_age_human(now_ms: u64, ts_ms: Option<u64>) -> String {
    match ts_ms {
        Some(ts) if now_ms >= ts => format!("{} ago", fmt_duration_human(now_ms - ts)),
        Some(_) => "just now".to_string(),
        None => "unknown".to_string(),
    }
}

/// Creative #1: `cloud-lock [on|off|status] [--force]`
/// Freezes remote cloud control via `POST /v2.0/cloud/thing/{id}/freeze` while local LAN TCP 6668 keeps working.
pub(crate) fn handle_cloud_lock(cfg: &AppConfig, args: &[String], json_mode: bool) -> Result<(), String> {
    let (region, acc_id, acc_sec, dev_id) = require_dev_cloud(cfg)?;
    let force = args.iter().any(|a| a.eq_ignore_ascii_case("--force"));
    let mode = args
        .iter()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "status".to_string());

    match mode.as_str() {
        "status" | "show" => {
            let st = tuya_cloud_ext::cloud_query_freeze_state(region, acc_id, acc_sec, dev_id)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "cloud_lock": st,
                    }))
                    .unwrap_or_default()
                );
            } else {
                let lock_label = match st.frozen {
                    Some(true) => "LOCKED (Cloud frozen — LAN-only privacy mode active)",
                    Some(false) => "UNLOCKED (Cloud remote control enabled)",
                    None => "UNKNOWN (endpoint did not report freeze flag)",
                };
                let online_label = match st.online {
                    Some(true) => "Online",
                    Some(false) => "Offline",
                    None => "Unknown",
                };
                println!("Cloud-Lock status for '{}' ({}):", cfg.device_name, dev_id);
                println!("  Lock State : {lock_label}");
                println!("  Cloud Link : {online_label}");
                println!("  Endpoint   : {}", st.source_endpoint);
            }
            Ok(())
        }
        "on" | "lock" | "1" | "true" => {
            let has_lan = !cfg.ip.trim().is_empty() && cfg.local_key.len() == 16;
            if !has_lan && !force {
                return Err(
                    "Refusing to enable Cloud-Lock without local LAN IP + 16-char Local Key (you could lock yourself out of remote control). Configure LAN first or pass --force."
                        .to_string(),
                );
            }
            let msg = tuya_cloud_ext::cloud_set_freeze_state(region, acc_id, acc_sec, dev_id, true)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "device_id": dev_id,
                        "locked": true,
                        "lan_ready": has_lan,
                        "detail": msg,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("{msg}");
                println!("Local LAN control (TCP 6668) remains available. Run `cloud-lock off` to re-enable mobile app/Alexa control.");
            }
            Ok(())
        }
        "off" | "unlock" | "0" | "false" => {
            let msg = tuya_cloud_ext::cloud_set_freeze_state(region, acc_id, acc_sec, dev_id, false)?;
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "bulb": cfg.device_name,
                        "device_id": dev_id,
                        "locked": false,
                        "detail": msg,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("{msg}");
            }
            Ok(())
        }
        other => Err(format!(
            "Invalid cloud-lock argument '{other}'. Usage: cloud-lock [status|on|off] [--force]"
        )),
    }
}

/// Parses `--ttl <secs>` (or `--ttl=<secs>`) and strips it from positional args.
pub(crate) fn extract_ttl_arg(args: &[String], default_ttl: u64) -> Result<(u64, Vec<String>), String> {
    let mut ttl = default_ttl;
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(raw) = a.strip_prefix("--ttl=") {
            ttl = raw
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("Invalid --ttl value '{raw}' (expected seconds 60..=604800)."))?;
            i += 1;
            continue;
        }
        if a == "--ttl" {
            let raw = args
                .get(i + 1)
                .ok_or("Missing value for --ttl (expected seconds 60..=604800).")?;
            ttl = raw
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("Invalid --ttl value '{raw}' (expected seconds 60..=604800)."))?;
            i += 2;
            continue;
        }
        rest.push(a.clone());
        i += 1;
    }
    Ok((ttl.clamp(60, 604_800), rest))
}

/// Creative #2: `queue-state <show|on|off|white <br> <tp>|color <r> <g> <b> [br]|scene <0..7> [br]> [--ttl <secs>]`
/// Uses Tuya v2.0 Thing Shadow Desired Properties so an offline / wall-switched-off bulb receives
/// the desired lighting state the instant power returns (even with the PC turned off).
pub(crate) fn handle_queue_state(cfg: &AppConfig, args: &[String], json_mode: bool) -> Result<(), String> {
    let (region, acc_id, acc_sec, dev_id) = require_dev_cloud(cfg)?;
    let (ttl_secs, pos) = extract_ttl_arg(&args[1..], 86_400)?;
    let sub = pos
        .first()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "show".to_string());

    if sub == "show" || sub == "get" || sub == "status" {
        let props = tuya_cloud_ext::query_cloud_desired_properties(region, acc_id, acc_sec, dev_id)?;
        if json_mode {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "bulb": cfg.device_name,
                    "device_id": dev_id,
                    "desired_properties": props,
                }))
                .unwrap_or_default()
            );
        } else if props.is_empty() {
            println!(
                "No pending offline Desired Shadow properties queued for '{}' ({}).",
                cfg.device_name, dev_id
            );
        } else {
            let now = now_ms_u64();
            println!(
                "Pending Desired Shadow properties for '{}' ({}):",
                cfg.device_name, dev_id
            );
            for p in &props {
                println!(
                    "  - {} (dp={}): {} (updated {})",
                    p.code,
                    p.dp_id.as_deref().unwrap_or("?"),
                    p.value,
                    fmt_age_human(now, p.time_ms)
                );
            }
        }
        return Ok(());
    }

    let prof = &cfg.profile;
    let dps: Map<String, Value> = match sub.as_str() {
        "on" => build_power_dps_p(true, prof),
        "off" => build_power_dps_p(false, prof),
        "white" => {
            if pos.len() < 3 {
                return Err("Usage: queue-state white <bright_1..100> <temp_0..100> [--ttl <secs>]".to_string());
            }
            let br = parse_u32_range(&pos[1], "brightness", 1, 100)?;
            let tp = parse_u32_range(&pos[2], "temperature", 0, 100)?;
            build_white_dps_p(br, tp, prof)
        }
        "color" | "colour" => {
            if pos.len() < 4 {
                return Err("Usage: queue-state color <r_0..255> <g_0..255> <b_0..255> [bright_1..100] [--ttl <secs>]".to_string());
            }
            let r = parse_u32_range(&pos[1], "red", 0, 255)? as u8;
            let g = parse_u32_range(&pos[2], "green", 0, 255)? as u8;
            let b = parse_u32_range(&pos[3], "blue", 0, 255)? as u8;
            let br = match pos.get(4) {
                Some(v) => Some(parse_u32_range(v, "brightness", 1, 100)?),
                None => None,
            };
            build_color_dps_p(r, g, b, br, prof)
        }
        "scene" => {
            if pos.len() < 2 {
                return Err("Usage: queue-state scene <0..7> [bright_1..100] [--ttl <secs>]".to_string());
            }
            let idx = parse_u32_range(&pos[1], "scene index", 0, 7)? as usize;
            let br = match pos.get(2) {
                Some(v) => parse_u32_range(v, "brightness", 1, 100)?,
                None => 100,
            };
            build_scene_dps_scaled(idx, br, prof)
        }
        other => {
            return Err(format!(
                "Unknown queue-state action '{other}'. Expected: show | on | off | white <br> <tp> | color <r> <g> <b> [br] | scene <0..7> [br]"
            ));
        }
    };

    let res = tuya_cloud_ext::set_cloud_desired_properties(
        region, acc_id, acc_sec, dev_id, &dps, prof, ttl_secs,
    )?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "bulb": cfg.device_name,
                "queued": res,
            }))
            .unwrap_or_default()
        );
    } else {
        println!(
            "Queued offline Desired Shadow state for '{}' ({}):",
            cfg.device_name, dev_id
        );
        println!("  Properties : {}", res.properties_json);
        println!(
            "  TTL        : {}s ({})",
            res.duration_secs,
            fmt_duration_human(res.duration_secs.saturating_mul(1000))
        );
        println!("  Delivery   : Tuya Cloud will push this state automatically when the bulb comes back online.");
    }
    Ok(())
}

/// Creative #3: `insights [hours]`
/// Forensic Bulb Insights: Wi-Fi RSSI health, disconnect/power-outage stability, real ON uptime,
/// per-DP last-change timestamps, and discovery of undocumented/hidden vendor DPs.
pub(crate) fn handle_insights(cfg: &AppConfig, args: &[String], json_mode: bool) -> Result<(), String> {
    let (region, acc_id, acc_sec, dev_id) = require_dev_cloud(cfg)?;
    let hours = match args.get(1) {
        Some(raw) => parse_u32_range(raw, "hours", 1, 168)?,
        None => 24,
    };
    let report = tuya_cloud_ext::query_cloud_bulb_insights(
        region,
        acc_id,
        acc_sec,
        dev_id,
        &cfg.profile,
        hours,
    )?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "bulb": cfg.device_name,
                "insights": report,
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }

    let now = now_ms_u64();
    println!(
        "=== Cloud Forensic Insights: '{}' (last {:.1}h) ===",
        cfg.device_name, report.window_hours
    );
    println!(
        "  Last Shadow Update : {}",
        fmt_age_human(now, report.shadow_latest_time_ms)
    );
    if report.wifi_health.samples > 0 {
        println!(
            "  Wi-Fi Signal (RSSI): {} | latest={} dBm | avg={:.1} dBm | min/max={}/{} dBm ({} samples)",
            report.wifi_health.quality,
            report.wifi_health.latest_rssi_dbm.unwrap_or(0),
            report.wifi_health.avg_rssi_dbm.unwrap_or(0.0),
            report.wifi_health.min_rssi_dbm.unwrap_or(0),
            report.wifi_health.max_rssi_dbm.unwrap_or(0),
            report.wifi_health.samples
        );
    } else {
        println!("  Wi-Fi Signal (RSSI): No RSSI samples logged in this window");
    }
    println!(
        "  Power Uptime       : {} ON ({:.1}%) | {} OFF | Cycles: {} ON / {} OFF | Current={} [src={}]",
        fmt_duration_human(report.uptime.on_ms),
        report.uptime.on_pct,
        fmt_duration_human(report.uptime.off_ms),
        report.uptime.on_cycles,
        report.uptime.off_cycles,
        match report.uptime.current_power {
            Some(true) => "ON",
            Some(false) => "OFF",
            None => "Unknown",
        },
        report.uptime.data_source
    );
    println!(
        "  Stability & Events : {} total | online={} offline={} restarts/outages={} cloud_cmds={} dp_reports={} ota={} timers={}",
        report.stability.total_events,
        report.stability.online_events,
        report.stability.offline_events,
        report.stability.suspected_power_outages,
        report.stability.cloud_command_events,
        report.stability.dp_report_events,
        report.stability.ota_events,
        report.stability.timer_events
    );
    if !report.hidden_dps.is_empty() {
        println!(
            "  Hidden / Unmapped DPs Discovered ({}):",
            report.hidden_dps.len()
        );
        for h in &report.hidden_dps {
            println!(
                "    - {} (dp={}, src={}): sample={} (seen {})",
                h.code,
                h.dp_id.as_deref().unwrap_or("?"),
                h.source,
                h.sample_value,
                fmt_age_human(now, h.last_seen_ms)
            );
        }
    } else {
        println!("  Hidden / Unmapped DPs Discovered: none (all observed DPs match your DeviceProfile)");
    }
    if !report.recent_events.is_empty() {
        println!(
            "  Recent Events (showing up to {}):",
            report.recent_events.len().min(10)
        );
        for ev in report.recent_events.iter().take(10) {
            let code_part = if ev.code.is_empty() {
                String::new()
            } else {
                format!(" {}={}", ev.code, ev.value)
            };
            println!(
                "    - [{}] {}{}",
                fmt_age_human(now, Some(ev.event_time_ms)),
                ev.event_label,
                code_part
            );
        }
    }
    for note in &report.notes {
        println!("  Note: {note}");
    }
    Ok(())
}

/// Creative #5A: `qr-scenes` — list Smart Life / Tuya Smart Tap-to-Run scenes via Cloud QR session.
pub(crate) fn handle_qr_scenes(json_mode: bool) -> Result<(), String> {
    let mut cfg = load_config();
    let mut sess = tuya_sharing::QrSession::from_config(&cfg).ok_or(
        "No saved BYOC QR Cloud session. Run `qr-login <client_id> <schema> <user_code>` or sign in via GUI [Cloud QR].",
    )?;
    let old_at = sess.access_token.clone();
    let old_rt = sess.refresh_token.clone();
    let scenes = tuya_sharing::fetch_qr_scenes(&mut sess)?;
    if sess.access_token != old_at || sess.refresh_token != old_rt {
        sess.save_into_config(&mut cfg);
        let _ = save_config(&cfg);
    }
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "count": scenes.len(),
                "scenes": scenes,
            }))
            .unwrap_or_default()
        );
    } else if scenes.is_empty() {
        println!("No Smart Life / Tuya Smart Tap-to-Run scenes found in your account.");
    } else {
        println!("Smart Life Tap-to-Run scenes ({}):", scenes.len());
        for (i, s) in scenes.iter().enumerate() {
            println!(
                "  {}. '{}' | ID={} | Home='{}' ({}) | Actions={} | Enabled={}",
                i + 1,
                s.name,
                s.scene_id,
                s.home_name,
                s.home_id,
                s.action_count,
                s.enabled
            );
        }
    }
    Ok(())
}

/// Creative #5B: `qr-scene-run <name_or_scene_id>` — trigger a whole-home Tap-to-Run scene from Windows/CLI!
pub(crate) fn handle_qr_scene_run(args: &[String], json_mode: bool) -> Result<(), String> {
    let selector = args
        .get(1)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or("Usage: qr-scene-run <scene_name_or_id>")?;
    let mut cfg = load_config();
    let mut sess = tuya_sharing::QrSession::from_config(&cfg).ok_or(
        "No saved BYOC QR Cloud session. Run `qr-login <client_id> <schema> <user_code>` or sign in via GUI [Cloud QR].",
    )?;
    let old_at = sess.access_token.clone();
    let old_rt = sess.refresh_token.clone();
    let scenes = tuya_sharing::fetch_qr_scenes(&mut sess)?;
    let sel_low = selector.to_ascii_lowercase();

    let matched = scenes
        .iter()
        .find(|s| s.scene_id.eq_ignore_ascii_case(selector))
        .or_else(|| scenes.iter().find(|s| s.name.eq_ignore_ascii_case(selector)))
        .or_else(|| {
            let partial: Vec<&tuya_sharing::QrScene> = scenes
                .iter()
                .filter(|s| s.name.to_ascii_lowercase().contains(&sel_low))
                .collect();
            if partial.len() == 1 {
                Some(partial[0])
            } else {
                None
            }
        })
        .cloned()
        .ok_or_else(|| {
            format!("Tap-to-Run scene '{selector}' not found (or ambiguous). Run `qr-scenes` to list available scenes.")
        })?;

    let msg = tuya_sharing::trigger_qr_scene(&mut sess, &matched.home_id, &matched.scene_id)?;
    if sess.access_token != old_at || sess.refresh_token != old_rt {
        sess.save_into_config(&mut cfg);
        let _ = save_config(&cfg);
    }
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "scene": matched,
                "detail": msg,
            }))
            .unwrap_or_default()
        );
    } else {
        println!(
            "Triggered Tap-to-Run scene '{}' (ID={}, Home='{}')!",
            matched.name, matched.scene_id, matched.home_name
        );
    }
    Ok(())
}

/// CLI parity for Energy Monitor: `energy [daily|weekly|monthly|yearly] [--sync-cloud] [--all] [--json]`
pub(crate) fn handle_energy(
    cfg: &AppConfig,
    all_bulbs: bool,
    args: &[String],
    json_mode: bool,
) -> Result<(), String> {
    let mut period = EnergyPeriod::Daily;
    let mut sync_cloud = false;
    for a in args.iter().skip(1) {
        if a.eq_ignore_ascii_case("--sync-cloud") {
            sync_cloud = true;
        } else if let Some(p) = EnergyPeriod::parse_str(a) {
            period = p;
        } else {
            return Err(format!(
                "Invalid energy argument '{a}'. Expected: daily | weekly | monthly | yearly | --sync-cloud."
            ));
        }
    }
    let (label, target_indices): (String, Vec<usize>) = if all_bulbs {
        (format!("All Bulbs ({})", cfg.bulbs.len()), (0..cfg.bulbs.len()).collect())
    } else {
        let idx = cfg.active_bulb_index;
        let b = cfg.bulbs.get(idx).ok_or("No active bulb configured.")?;
        (b.name.clone(), vec![idx])
    };
    let keys: Vec<String> = target_indices
        .iter()
        .filter_map(|&i| cfg.bulbs.get(i).map(|b| energy::bulb_energy_key(b, i)))
        .collect();

    let mut cloud_synced_buckets = 0usize;
    let mut cloud_synced_bulbs = 0usize;
    if sync_cloud {
        if !cfg.has_cloud_credentials() {
            return Err("energy --sync-cloud requires Tuya Developer keys (`cloud-setup`).".to_string());
        }
        for &i in &target_indices {
            let Some(b) = cfg.bulbs.get(i) else { continue };
            if b.device_id.trim().is_empty() {
                continue;
            }
            let tl = tuya_cloud_ext::query_cloud_power_timeline(
                &cfg.cloud_region,
                &cfg.cloud_access_id,
                &cfg.cloud_access_secret,
                &b.device_id,
                &b.profile,
                168,
            )?;
            let bk = energy::bulb_energy_key(b, i);
            cloud_synced_buckets += energy::energy_merge_cloud_power_timeline(
                &bk,
                tl.window_start_ms,
                tl.window_end_ms,
                &tl.transitions,
                tl.current_power,
                b.rated_watts,
                b.standby_watts,
            );
            cloud_synced_bulbs += 1;
        }
    }

    let currency = normalize_energy_currency(&cfg.energy_currency);
    let series = energy::energy_query_series(&keys, period, cfg.energy_tariff_brl);
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "target": label,
                "currency": currency,
                "monitoring_enabled": cfg.energy_monitoring,
                "cloud_synced": sync_cloud,
                "cloud_synced_bulbs": cloud_synced_bulbs,
                "cloud_synced_buckets": cloud_synced_buckets,
                "energy": series,
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }

    let fmt_c = |v: f64| energy::format_energy_cost(v, &currency, false);
    println!("=== Energy Monitor: '{}' — {} ===", label, series.period_title);
    if sync_cloud {
        println!("  Cloud 7d Sync    : {cloud_synced_bulbs} bulb(s), {cloud_synced_buckets} hourly bucket(s) enriched");
    }
    println!(
        "  Monitoring       : {}",
        if cfg.energy_monitoring { "Active" } else { "PAUSED (disabled)" }
    );
    println!("  Rate             : {}/kWh", fmt_c(series.tariff_brl_per_kwh));
    println!("  Period Usage     : {:.3} kWh ({:.1} Wh)", series.total_kwh, series.total_wh);
    println!("  Period Cost      : {}", fmt_c(series.total_cost_brl));
    println!(
        "  Monthly Estimate : {:.3} kWh/mo ({}/mo)",
        series.projected_monthly_kwh,
        fmt_c(series.projected_monthly_cost_brl)
    );
    let max_wh = series.peak_wh.max(0.001);
    for bar in &series.bars {
        if bar.wh > 0.0001 || bar.is_current {
            let blocks = ((bar.wh / max_wh) * 20.0).round() as usize;
            let bar_str = "#".repeat(blocks.min(20));
            let mark = if bar.is_current { "*" } else { " " };
            println!(
                "  {mark} {:<10} | {:<20} | {:>7.2} Wh | {}",
                bar.label,
                bar_str,
                bar.wh,
                fmt_c(bar.cost_brl)
            );
        }
    }
    Ok(())
}

/// CLI parity for Energy calibration: `energy-config [--currency <$|R$|€|£>] [--tariff <rate/kWh>] [--watts <W>] [--standby <W>] [--monitor on|off] [--json]`
pub(crate) fn handle_energy_config(
    bulb_selector: Option<&str>,
    args: &[String],
    json_mode: bool,
) -> Result<(), String> {
    let mut cfg = load_config();
    let idx = if let Some(sel) = bulb_selector {
        cfg.find_bulb_index(sel)
            .ok_or_else(|| format!("Bulb '{sel}' not found."))?
    } else {
        cfg.active_bulb_index
    };
    let mut changed = false;
    let mut i = 1usize;
    while i < args.len() {
        let a = args[i].as_str();
        let parse_val = |raw: &str, name: &str| -> Result<f64, String> {
            raw.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| format!("Invalid {name} '{raw}'."))
        };
        if let Some(raw) = a.strip_prefix("--currency=") {
            cfg.energy_currency = normalize_energy_currency(raw);
            changed = true;
            i += 1;
        } else if a == "--currency" {
            let raw = args.get(i + 1).ok_or("Missing value for --currency (e.g. $, R$, €, £)")?;
            cfg.energy_currency = normalize_energy_currency(raw);
            changed = true;
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--tariff=") {
            cfg.energy_tariff_brl = parse_val(raw, "tariff")?.clamp(0.0, 50.0);
            changed = true;
            i += 1;
        } else if a == "--tariff" {
            let raw = args.get(i + 1).ok_or("Missing value for --tariff")?;
            cfg.energy_tariff_brl = parse_val(raw, "tariff")?.clamp(0.0, 50.0);
            changed = true;
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--watts=") {
            if let Some(b) = cfg.bulbs.get_mut(idx) {
                b.rated_watts = parse_val(raw, "watts")?.clamp(0.5, 500.0);
                changed = true;
            }
            i += 1;
        } else if a == "--watts" {
            let raw = args.get(i + 1).ok_or("Missing value for --watts")?;
            if let Some(b) = cfg.bulbs.get_mut(idx) {
                b.rated_watts = parse_val(raw, "watts")?.clamp(0.5, 500.0);
                changed = true;
            }
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--standby=") {
            if let Some(b) = cfg.bulbs.get_mut(idx) {
                b.standby_watts = parse_val(raw, "standby")?.clamp(0.0, b.rated_watts.min(10.0));
                changed = true;
            }
            i += 1;
        } else if a == "--standby" {
            let raw = args.get(i + 1).ok_or("Missing value for --standby")?;
            if let Some(b) = cfg.bulbs.get_mut(idx) {
                b.standby_watts = parse_val(raw, "standby")?.clamp(0.0, b.rated_watts.min(10.0));
                changed = true;
            }
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--monitor=") {
            cfg.energy_monitoring = match raw.trim().to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "enable" | "yes" => true,
                "off" | "0" | "false" | "disable" | "no" => false,
                other => return Err(format!("Invalid --monitor value '{other}' (use on or off).")),
            };
            changed = true;
            i += 1;
        } else if a == "--monitor" {
            let raw = args.get(i + 1).ok_or("Missing value for --monitor (on|off)")?;
            cfg.energy_monitoring = match raw.trim().to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "enable" | "yes" => true,
                "off" | "0" | "false" | "disable" | "no" => false,
                other => return Err(format!("Invalid --monitor value '{other}' (use on or off).")),
            };
            changed = true;
            i += 2;
        } else if a == "--enable" {
            cfg.energy_monitoring = true;
            changed = true;
            i += 1;
        } else if a == "--disable" {
            cfg.energy_monitoring = false;
            changed = true;
            i += 1;
        } else {
            return Err(format!(
                "Unknown option '{a}'. Usage: energy-config [--currency <$|R$|€|£>] [--tariff <rate/kWh>] [--watts <W>] [--standby <W>] [--monitor on|off]"
            ));
        }
    }
    if changed {
        save_config(&cfg)?;
    }
    let currency = normalize_energy_currency(&cfg.energy_currency);
    let b = cfg.bulbs.get(idx).ok_or("No bulb configured.")?;
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "bulb": b.name,
                "energy_monitoring": cfg.energy_monitoring,
                "energy_currency": currency,
                "energy_tariff_brl": cfg.energy_tariff_brl,
                "rated_watts": b.rated_watts,
                "standby_watts": b.standby_watts,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("Energy calibration for '{}':", b.name);
        println!(
            "  Monitoring    : {}",
            if cfg.energy_monitoring { "ON (Active)" } else { "OFF (Paused)" }
        );
        println!("  Currency      : {currency}");
        println!("  Global Rate   : {}/kWh", energy::format_energy_cost(cfg.energy_tariff_brl, &currency, false));
        println!("  Rated Power   : {:.1} W", b.rated_watts);
        println!("  Wi-Fi Standby : {:.1} W", b.standby_watts);
    }
    Ok(())
}

/// CLI parity for Device Technical Info: `device-info [--refresh] [--json]`
pub(crate) fn handle_device_info(
    bulb_selector: Option<&str>,
    args: &[String],
    json_mode: bool,
) -> Result<(), String> {
    let do_refresh = args.iter().any(|a| a.eq_ignore_ascii_case("--refresh"));
    let mut cfg = load_config();
    let idx = if let Some(sel) = bulb_selector {
        cfg.find_bulb_index(sel)
            .ok_or_else(|| format!("Bulb '{sel}' not found."))?
    } else {
        cfg.active_bulb_index
    };
    let bulb = cfg.bulbs.get(idx).cloned().ok_or("No bulb configured.")?;
    let info = if do_refresh {
        let mut qr = tuya_sharing::QrSession::from_config(&cfg);
        let old_tokens = qr.as_ref().map(|q| (q.access_token.clone(), q.refresh_token.clone()));
        let refreshed = tuya_cloud_ext::refresh_device_full_info(&cfg, &bulb, qr.as_mut());
        if let (Some(q), Some((oa, or))) = (qr, old_tokens) {
            if q.access_token != oa || q.refresh_token != or {
                q.save_into_config(&mut cfg);
            }
        }
        if let Some(b) = cfg.bulbs.get_mut(idx) {
            if !refreshed.wifi_mac.is_empty() {
                b.wifi_mac = refreshed.wifi_mac.clone();
            }
            if refreshed.rssi_dbm.is_some() {
                b.last_rssi_dbm = refreshed.rssi_dbm;
            }
            if !refreshed.time_zone.is_empty() {
                b.cloud_time_zone = refreshed.time_zone.clone();
            }
            if !refreshed.wan_ip.is_empty() {
                b.cloud_wan_ip = refreshed.wan_ip.clone();
            }
            if !refreshed.firmware_version.is_empty() {
                b.firmware_version = refreshed.firmware_version.clone();
            }
            if (b.rated_watts - default_rated_watts()).abs() < 0.05
                && (refreshed.rated_watts - b.rated_watts).abs() >= 0.1
            {
                b.rated_watts = refreshed.rated_watts;
            }
        }
        let _ = save_config(&cfg);
        refreshed
    } else {
        tuya_cloud_ext::build_local_device_info(&cfg, &bulb)
    };

    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "device_info": info,
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }

    println!("=== Device Technical Info: '{}' ===", info.name);
    println!("  Model / Product : {} / {} (cat={})", info.model, info.product_name, info.category);
    println!("  Device ID / UUID: {} / {}", info.device_id, info.uuid);
    println!("  LAN IP:Port     : {} (proto v{})", info.lan_ip_port, info.protocol_version);
    println!("  Wi-Fi MAC / BLE : {} / {}", info.wifi_mac, info.ble_mac);
    println!("  WAN IP          : {}", info.wan_ip);
    println!(
        "  Wi-Fi RSSI      : {}",
        info.rssi_dbm
            .map(|v| format!("{v} dBm ({})", info.rssi_quality))
            .unwrap_or_else(|| "Unknown".to_string())
    );
    println!(
        "  Time Zone       : Cloud='{}' | Windows='{}' ({})",
        info.time_zone, info.local_time_zone, info.local_utc_offset
    );
    println!("  Firmware        : {}", info.firmware_version);
    println!("  Rated / Standby : {:.1}W / {:.1}W", info.rated_watts, info.standby_watts);
    println!(
        "  Wattmeter Sensor: {}",
        if info.hardware_power_sensor {
            "Yes (hardware cur_power DP)"
        } else {
            "No (calibrated LED physics estimate)"
        }
    );
    println!("  Local Key       : {}", if info.local_key_configured { "Configured (16 chars)" } else { "Missing" });
    Ok(())
}

/// CLI diagnostics & configuration for SmartBulb Cloud Pulse:
/// `cloud-pulse [--probe] [--listen <secs>] [--sse <https://...|clear>] [--json]`
pub(crate) fn handle_cloud_pulse(args: &[String], json_mode: bool) -> Result<(), String> {
    let mut cfg = load_config();
    let mut do_probe = false;
    let mut listen_secs: Option<u64> = None;
    let mut changed = false;
    let mut i = 1usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a.eq_ignore_ascii_case("--probe") {
            do_probe = true;
            i += 1;
        } else if let Some(raw) = a.strip_prefix("--listen=") {
            listen_secs = Some(u64::from(parse_u32_range(raw, "listen seconds", 3, 120)?));
            i += 1;
        } else if a.eq_ignore_ascii_case("--listen") {
            let raw = args.get(i + 1).ok_or("Missing value for --listen <3..120>")?;
            listen_secs = Some(u64::from(parse_u32_range(raw, "listen seconds", 3, 120)?));
            i += 2;
        } else if let Some(raw) = a.strip_prefix("--sse=") {
            let v = raw.trim();
            if v.eq_ignore_ascii_case("clear") || v.eq_ignore_ascii_case("off") || v.is_empty() {
                cfg.cloud_sse_url.clear();
            } else if smartbulb_lan::cloud_push::parse_https_stream_url(v).is_some() {
                cfg.cloud_sse_url = v.to_string();
            } else {
                return Err(format!("Invalid --sse URL '{v}' (must start with https://)."));
            }
            changed = true;
            i += 1;
        } else if a.eq_ignore_ascii_case("--sse") {
            let raw = args.get(i + 1).ok_or("Missing value for --sse (<https://...> or clear)")?;
            let v = raw.trim();
            if v.eq_ignore_ascii_case("clear") || v.eq_ignore_ascii_case("off") || v.is_empty() {
                cfg.cloud_sse_url.clear();
            } else if smartbulb_lan::cloud_push::parse_https_stream_url(v).is_some() {
                cfg.cloud_sse_url = v.to_string();
            } else {
                return Err(format!("Invalid --sse URL '{v}' (must start with https://)."));
            }
            changed = true;
            i += 2;
        } else {
            return Err(format!(
                "Unknown option '{a}'. Usage: cloud-pulse [--probe] [--sse <https://...|clear>] [--json]"
            ));
        }
    }
    if changed {
        save_config(&cfg)?;
    }

    if let Some(secs) = listen_secs {
        let mut sess = tuya_sharing::QrSession::from_config(&cfg)
            .ok_or("Cloud QR session not signed in (required for --listen).")?;
        let mut profs = std::collections::HashMap::new();
        for b in &cfg.bulbs {
            if !b.device_id.trim().is_empty() {
                profs.insert(b.device_id.trim().to_ascii_lowercase(), b.profile.clone());
            }
        }
        if profs.is_empty() && !cfg.device_id.trim().is_empty() {
            profs.insert(cfg.device_id.trim().to_ascii_lowercase(), cfg.profile.clone());
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_t = std::sync::Arc::clone(&stop);
        let t0 = std::time::Instant::now();
        let _timer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(secs));
            stop_t.store(true, std::sync::atomic::Ordering::Release);
        });
        println!("=== Live Cloud QR Instant Push Listener ({secs}s) — toggle your bulb now! ===");
        let mut count = 0u64;
        let reason = smartbulb_lan::cloud_push::run_tuya_qr_instant_push_session(
            &mut sess,
            &profs,
            &stop,
            |ev| {
                count += 1;
                let ms = t0.elapsed().as_millis();
                let dp_summary = ev
                    .dps
                    .as_ref()
                    .map(|m| {
                        m.iter()
                            .map(|(k, v)| format!("dp{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_else(|| format!("online={:?}", ev.online));
                println!("  [+{ms:5} ms] #{count} {} -> {dp_summary}", ev.source);
            },
        );
        println!("=== Listener ended ({count} real-time push event(s) received; reason={reason:?}) ===");
        return Ok(());
    }

    let (pulsar_host, pulsar_port) =
        smartbulb_lan::cloud_push::pulsar_ws_endpoint_for_region(&cfg.cloud_region);
    let mut qr_opt = tuya_sharing::QrSession::from_config(&cfg);
    let old_qr_exp = qr_opt.as_ref().map(|q| q.expire_ms).unwrap_or(0);
    let probe_opt = if do_probe {
        let rep = smartbulb_lan::cloud_push::probe_cloud_pulse(
            &cfg.cloud_region,
            &cfg.cloud_access_id,
            &cfg.cloud_access_secret,
            &cfg.device_id,
            &cfg.profile,
            qr_opt.as_mut(),
        );
        if let Some(ref sess) = qr_opt {
            if sess.expire_ms != old_qr_exp {
                sess.save_into_config(&mut cfg);
                let _ = save_config(&cfg);
            }
        }
        Some(rep)
    } else {
        None
    };

    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "live_sync_enabled": cfg.live_sync,
                "via": cfg.transport,
                "pulsar_ws_endpoint": format!("wss://{pulsar_host}:{pulsar_port}"),
                "cloud_sse_url": cfg.cloud_sse_url,
                "harmonic_burst_ms": {
                    "foreground_burst": 400,
                    "foreground_warm": 1200,
                    "foreground_steady": 3000,
                    "background_burst": 1000,
                    "background_calm": 6000,
                    "tray_idle": 30000,
                    "push_connected_safety_heartbeat": 60000
                },
                "probe": probe_opt,
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }

    println!("=== SmartBulb OmniPulse v2 / Cloud Pulse (Zero-Crate Native Windows Engine) ===");
    println!("  Live Sync         : {} | Active Via: {}", if cfg.live_sync { "ON" } else { "OFF" }, cfg.transport.to_ascii_uppercase());
    println!(
        "  Tier 1A (Cloud QR): {} (native Windows Schannel TLS, 0 MQTT/TLS crates)",
        if cfg.has_qr_session() {
            "Signed in -> ~150ms instant Cloud push ready!"
        } else {
            "Not signed in (sign in via QR Login for free ~150ms Cloud push)"
        }
    );
    println!("  Tier 1B (Pulsar)  : wss://{pulsar_host}:{pulsar_port} (native WinHTTP WebSocket, 0 SDK)");
    println!(
        "  Tier 1C (SSE 443) : {}",
        if cfg.cloud_sse_url.is_empty() {
            "Not configured (optional open HTTP/2 SSE stream via --sse <https://...>)"
        } else {
            &cfg.cloud_sse_url
        }
    );
    println!("  Tier 2 (HTTP)     : Harmonic Burst-Decay 400ms (active) -> 1.2s -> 3s/6s/30s (idle) + LAN Whisper");
    if let Some(p) = probe_opt {
        println!("  --- Live Probe ---");
        println!("  Cloud QR Push     : {}", p.qr_push_status);
        println!("  Pulsar WSS Status : {}", p.pulsar_ws_status);
        println!(
            "  HTTP Protocol/RTT : {} | cold={} | warm={}",
            p.negotiated_http_protocol,
            p.http2_cold_rtt_ms.map(|v| format!("{v} ms")).unwrap_or_else(|| "-".to_string()),
            p.http2_warm_rtt_ms.map(|v| format!("{v} ms")).unwrap_or_else(|| "-".to_string()),
        );
        println!("  Active Strategy   : {}", p.recommended_active_tier);
    } else {
        println!("  Tip: run `SmartBulbLAN-CLI cloud-pulse --probe` to test live WSS Push & HTTP RTT.");
    }
    Ok(())
}

/// Opt-in OmniPulse v2 Tier-4 Local Home Anchor:
/// `anchor [--port <1..65535>] [--bind <ip:port>] [--lan] [--token <secret>]`
pub(crate) fn handle_anchor(args: &[String]) -> Result<(), String> {
    let cfg = load_config();
    let mut port: u16 = 8787;
    let mut bind_explicit: Option<String> = None;
    let mut lan_bind = false;
    let mut token: Option<String> = None;

    let mut i = 1usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a.eq_ignore_ascii_case("--lan") {
            lan_bind = true;
            i += 1;
        } else if let Some(val) = a.strip_prefix("--port=") {
            port = parse_u32_range(val, "port", 1, 65_535)? as u16;
            i += 1;
        } else if a.eq_ignore_ascii_case("--port") {
            let val = args.get(i + 1).ok_or("Missing value for --port <1..65535>")?;
            port = parse_u32_range(val, "port", 1, 65_535)? as u16;
            i += 2;
        } else if let Some(val) = a.strip_prefix("--bind=") {
            bind_explicit = Some(val.trim().to_string());
            i += 1;
        } else if a.eq_ignore_ascii_case("--bind") {
            let val = args.get(i + 1).ok_or("Missing value for --bind <ip:port>")?;
            bind_explicit = Some(val.trim().to_string());
            i += 2;
        } else if let Some(val) = a.strip_prefix("--token=") {
            token = Some(val.trim().to_string());
            i += 1;
        } else if a.eq_ignore_ascii_case("--token") {
            let val = args.get(i + 1).ok_or("Missing value for --token <secret>")?;
            token = Some(val.trim().to_string());
            i += 2;
        } else {
            return Err(format!(
                "Unknown option '{a}'. Usage: anchor [--port <1..65535>] [--bind <ip:port>] [--lan] [--token <secret>]"
            ));
        }
    }

    let bind_addr = bind_explicit.unwrap_or_else(|| {
        if lan_bind {
            format!("0.0.0.0:{port}")
        } else {
            format!("127.0.0.1:{port}")
        }
    });
    let is_loopback = bind_addr.starts_with("127.") || bind_addr.starts_with("[::1]");
    let effective_token = match token.filter(|t| !t.is_empty()) {
        Some(t) => Some(t),
        None if !is_loopback => Some(smartbulb_lan::anchor::generate_anchor_bearer_token()?),
        None => None,
    };

    smartbulb_lan::anchor::run_cli_anchor_loop(&cfg, &bind_addr, effective_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_ttl_arg_clamps_and_preserves_positionals() {
        let a = vec![
            "white".to_string(),
            "25".to_string(),
            "10".to_string(),
            "--ttl".to_string(),
            "3600".to_string(),
        ];
        let (ttl, rest) = extract_ttl_arg(&a, 86_400).unwrap();
        assert_eq!(ttl, 3600);
        assert_eq!(rest, vec!["white", "25", "10"]);

        let b = vec!["off".to_string(), "--ttl=9999999".to_string()];
        let (ttl_b, rest_b) = extract_ttl_arg(&b, 86_400).unwrap();
        assert_eq!(ttl_b, 604_800);
        assert_eq!(rest_b, vec!["off"]);

        let c = vec!["on".to_string(), "--ttl=5".to_string()];
        let (ttl_c, _) = extract_ttl_arg(&c, 86_400).unwrap();
        assert_eq!(ttl_c, 60);
    }
}
