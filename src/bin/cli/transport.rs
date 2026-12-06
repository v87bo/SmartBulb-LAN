use crate::args::ParsedCliFlags;
use serde_json::{json, Map, Value};
use smartbulb_lan::ble;
use smartbulb_lan::config::*;
use smartbulb_lan::tuya_cloud;
use smartbulb_lan::tuya_lan;
use smartbulb_lan::tuya_sharing::{self, QrSession};
use smartbulb_lan::platform;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

static CLI_DISK_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static CLI_QR_SESSION: OnceLock<Mutex<Option<QrSession>>> = OnceLock::new();

fn cli_disk_lock() -> &'static Mutex<()> {
    CLI_DISK_LOCK.get_or_init(|| Mutex::new(()))
}

fn cli_qr_lock() -> &'static Mutex<Option<QrSession>> {
    CLI_QR_SESSION.get_or_init(|| Mutex::new(None))
}

/// Thread-safe config update for a specific bulb by `device_id` (fixes `--bulb` / `--all` races
/// where updating `disk.ip` directly used to overwrite the active bulb slot!).
pub(crate) fn persist_bulb_lan_update(device_id: &str, new_ip: Option<&str>, new_ver: Option<&str>) {
    let _g = cli_disk_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut disk = load_config();
    let idx = if !device_id.trim().is_empty() {
        disk.bulbs
            .iter()
            .position(|b| b.device_id.trim().eq_ignore_ascii_case(device_id.trim()))
    } else {
        Some(disk.active_bulb_index)
    };
    let Some(i) = idx else {
        return;
    };
    if let Some(b) = disk.bulbs.get_mut(i) {
        if let Some(ip) = new_ip.filter(|s| !s.trim().is_empty()) {
            let (host, port) = parse_ip_and_port(ip, b.lan_port);
            b.ip = host;
            if port > 0 {
                b.lan_port = port;
            }
        }
        if let Some(ver) = new_ver.filter(|v| !v.is_empty() && *v != "auto") {
            b.protocol_version = ver.to_string();
        }
    }
    if i == disk.active_bulb_index {
        let active = disk.bulbs[i].clone();
        disk.ip = if active.lan_port != 0 && active.lan_port != default_lan_port() && !active.ip.is_empty() {
            format_ip_port(&active.ip, active.lan_port)
        } else {
            active.ip
        };
        disk.protocol_version = active.protocol_version;
    }
    let _ = save_config(&disk);
}

fn with_shared_qr_session<T, F>(cfg: &AppConfig, op: F) -> Result<T, String>
where
    F: FnOnce(&mut QrSession) -> Result<T, String>,
{
    let mut guard = cli_qr_lock().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = QrSession::from_config(cfg);
    }
    let sess = guard
        .as_mut()
        .ok_or_else(|| "Cloud QR session missing (run `qr-login` first).".to_string())?;
    let prev_exp = sess.expire_ms;
    let prev_at = sess.access_token.clone();
    let res = op(sess);
    if sess.expire_ms != prev_exp || sess.access_token != prev_at {
        let updated = sess.clone();
        drop(guard);
        let _dg = cli_disk_lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut disk = load_config();
        updated.save_into_config(&mut disk);
        let _ = save_config(&disk);
    }
    res
}

pub(crate) fn send_dps_lan_with_recovery(cfg: &AppConfig, dps: &Map<String, Value>) -> Result<String, String> {
    if cfg.device_id.is_empty() || cfg.local_key.len() != 16 {
        return Err("Configure first with: SmartBulbLAN-CLI.exe config <ip> <device_id> <local_key_16> (or use --qr / --dev)".to_string());
    }
    let res = tuya_lan::pooled_set_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version, dps)?;
    if res.ip_changed || (res.version != "auto" && cfg.protocol_version != res.version) {
        persist_bulb_lan_update(
            &cfg.device_id,
            if res.ip_changed { Some(res.resolved_ip.as_str()) } else { None },
            if res.version != "auto" { Some(res.version.as_str()) } else { None },
        );
    }
    let ip_note = if res.ip_changed {
        format!(" [DHCP IP updated -> {}]", res.resolved_ip)
    } else {
        String::new()
    };
    Ok(format!(
        "OK LAN v{} ({} | {}ms){}: {}",
        res.version,
        res.resolved_ip,
        res.elapsed_ms,
        ip_note,
        serde_json::to_string(&res.dps).unwrap_or_default()
    ))
}

fn send_dps_qr(cfg: &AppConfig, dps: &Map<String, Value>) -> Result<String, String> {
    with_shared_qr_session(cfg, |sess| {
        tuya_sharing::send_qr_cloud_dps_with_profile(sess, &cfg.device_id, dps, &cfg.profile)
    })
}

fn send_dps_dev(cfg: &AppConfig, dps: &Map<String, Value>) -> Result<String, String> {
    if !cfg.has_cloud_credentials() {
        return Err("Tuya Developer credentials missing (run `cloud-setup` first).".to_string());
    }
    tuya_cloud::send_cloud_dps_with_profile(
        &cfg.cloud_region,
        &cfg.cloud_access_id,
        &cfg.cloud_access_secret,
        &cfg.device_id,
        dps,
        &cfg.profile,
    )
}

pub(crate) fn send_dps_cfg(cfg: &AppConfig, dps: &Map<String, Value>) -> Result<String, String> {
    match cfg.transport.as_str() {
        "qr" => send_dps_qr(cfg, dps),
        "dev" => send_dps_dev(cfg, dps),
        "ble" => ble::ble_send_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key, dps),
        "lan" => send_dps_lan_with_recovery(cfg, dps),
        _ => {
            // Auto priority: 1) LAN -> 2) BLE -> 3) Cloud QR -> 4) Tuya Dev
            let mut errs = Vec::new();
            if !cfg.device_id.is_empty() && cfg.local_key.len() == 16 {
                match send_dps_lan_with_recovery(cfg, dps) {
                    Ok(m) => return Ok(m),
                    Err(e) => errs.push(format!("LAN: {e}")),
                }
            }
            if !cfg.ble_mac.trim().is_empty() && !cfg.device_id.is_empty() && cfg.local_key.len() >= 6 {
                match ble::ble_send_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key, dps) {
                    Ok(m) => return Ok(m),
                    Err(e) => errs.push(format!("BLE: {e}")),
                }
            }
            if cfg.has_qr_session() && !cfg.device_id.is_empty() {
                match send_dps_qr(cfg, dps) {
                    Ok(m) => return Ok(m),
                    Err(e) => errs.push(format!("Cloud QR: {e}")),
                }
            }
            if cfg.has_cloud_credentials() && !cfg.device_id.is_empty() {
                match send_dps_dev(cfg, dps) {
                    Ok(m) => return Ok(m),
                    Err(e) => errs.push(format!("Tuya Dev: {e}")),
                }
            }
            if errs.is_empty() {
                Err("Configure first with: SmartBulbLAN-CLI.exe config <ip> <device_id> <local_key_16>".to_string())
            } else {
                Err(format!("Auto mode failed ({})", errs.join(" | ")))
            }
        }
    }
}

pub(crate) struct LiveStatus {
    pub transport: String,
    pub target: String,
    pub detail: String,
    pub online: bool,
    pub elapsed_ms: Option<u128>,
    pub dps: Map<String, Value>,
}

pub(crate) fn query_live_status(cfg: &AppConfig) -> Result<LiveStatus, String> {
    let query_lan = |cfg: &AppConfig| -> Result<LiveStatus, String> {
        let res = tuya_lan::pooled_query_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version)?;
        if res.ip_changed || (res.version != "auto" && cfg.protocol_version != res.version) {
            persist_bulb_lan_update(
                &cfg.device_id,
                if res.ip_changed { Some(res.resolved_ip.as_str()) } else { None },
                if res.version != "auto" { Some(res.version.as_str()) } else { None },
            );
        }
        let ip_note = if res.ip_changed {
            format!(" [DHCP IP auto-updated -> {}]", res.resolved_ip)
        } else {
            String::new()
        };
        Ok(LiveStatus {
            transport: "lan".to_string(),
            target: res.resolved_ip.clone(),
            detail: format!("Tuya LAN v{} | {}ms{}", res.version, res.elapsed_ms, ip_note),
            online: true,
            elapsed_ms: Some(res.elapsed_ms),
            dps: res.dps,
        })
    };
    let query_ble = |cfg: &AppConfig| -> Result<LiveStatus, String> {
        let (dps, hw) = ble::ble_query_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key)?;
        Ok(LiveStatus {
            transport: "ble".to_string(),
            target: cfg.ble_mac.clone(),
            detail: hw,
            online: true,
            elapsed_ms: None,
            dps,
        })
    };
    let query_qr = |cfg: &AppConfig| -> Result<LiveStatus, String> {
        let (dps, online) = with_shared_qr_session(cfg, |sess| {
            tuya_sharing::query_qr_cloud_status_only(sess, &cfg.device_id, &cfg.profile)
        })?;
        Ok(LiveStatus {
            transport: "qr".to_string(),
            target: cfg.device_id.clone(),
            detail: format!("Cloud QR | Online={}", if online { "Yes" } else { "NO" }),
            online,
            elapsed_ms: None,
            dps,
        })
    };
    let query_dev = |cfg: &AppConfig| -> Result<LiveStatus, String> {
        if !cfg.has_cloud_credentials() {
            return Err("Tuya Developer credentials missing (run `cloud-setup` first).".to_string());
        }
        let (dps, online) = tuya_cloud::query_cloud_status_only(
            &cfg.cloud_region,
            &cfg.cloud_access_id,
            &cfg.cloud_access_secret,
            &cfg.device_id,
            &cfg.profile,
        )?;
        Ok(LiveStatus {
            transport: "dev".to_string(),
            target: cfg.device_id.clone(),
            detail: format!("Tuya Developer | Online={}", if online { "Yes" } else { "NO" }),
            online,
            elapsed_ms: None,
            dps,
        })
    };

    match cfg.transport.as_str() {
        "qr" => query_qr(cfg),
        "dev" => query_dev(cfg),
        "ble" => query_ble(cfg),
        "lan" => query_lan(cfg),
        _ => {
            let mut errs = Vec::new();
            if !cfg.device_id.is_empty() && cfg.local_key.len() == 16 {
                match query_lan(cfg) {
                    Ok(st) => return Ok(st),
                    Err(e) => errs.push(format!("LAN: {e}")),
                }
            }
            if !cfg.ble_mac.trim().is_empty() && !cfg.device_id.is_empty() && cfg.local_key.len() >= 6 {
                match query_ble(cfg) {
                    Ok(st) => return Ok(st),
                    Err(e) => errs.push(format!("BLE: {e}")),
                }
            }
            if cfg.has_qr_session() && !cfg.device_id.is_empty() {
                match query_qr(cfg) {
                    Ok(st) => return Ok(st),
                    Err(e) => errs.push(format!("Cloud QR: {e}")),
                }
            }
            if cfg.has_cloud_credentials() && !cfg.device_id.is_empty() {
                match query_dev(cfg) {
                    Ok(st) => return Ok(st),
                    Err(e) => errs.push(format!("Tuya Dev: {e}")),
                }
            }
            if errs.is_empty() {
                Err("No transport credentials configured. Run `config` or `cloud-setup` first.".to_string())
            } else {
                Err(format!("Auto status failed ({})", errs.join(" | ")))
            }
        }
    }
}

pub(crate) fn resolve_cli_targets(flags: &ParsedCliFlags) -> Result<Vec<(usize, AppConfig)>, String> {
    let mut base = load_config();
    if let Some(ref tr) = flags.transport_override {
        base.transport = tr.clone();
    }
    if flags.all_bulbs {
        let out: Vec<(usize, AppConfig)> = base
            .configured_bulb_indices()
            .into_iter()
            .filter_map(|idx| {
                let mut c = base.config_for_bulb_index(idx)?;
                // Honor Per-Bulb Via override in `--all` group mode when no explicit CLI transport flag was given!
                if flags.transport_override.is_none() {
                    if let Some(ov) = base
                        .bulbs
                        .get(idx)
                        .map(|b| b.group_via_override.trim().to_ascii_lowercase())
                        .filter(|s| matches!(s.as_str(), "auto" | "lan" | "qr" | "dev" | "ble"))
                    {
                        c.transport = ov;
                    }
                }
                Some((idx, c))
            })
            .collect();
        if out.is_empty() {
            return Err("No configured bulbs found in smartbulb_config.json.".to_string());
        }
        return Ok(out);
    }
    if let Some(ref sel) = flags.bulb_selector {
        let Some(idx) = base.find_bulb_index(sel) else {
            let names: Vec<String> = (0..base.bulbs.len()).map(|i| base.bulb_display_label(i)).collect();
            return Err(format!(
                "Bulb '{sel}' not found. Saved bulbs: {}",
                names.join(" | ")
            ));
        };
        let cfg = base
            .config_for_bulb_index(idx)
            .ok_or_else(|| format!("Bulb '{sel}' index out of range."))?;
        return Ok(vec![(idx, cfg)]);
    }
    Ok(vec![(base.active_bulb_index, base)])
}

pub(crate) fn run_control_targets<F>(
    flags: &ParsedCliFlags,
    cmd_name: &str,
    run_one: F,
) -> Result<(), String>
where
    F: Fn(&AppConfig) -> Result<String, String> + Sync,
{
    let targets = resolve_cli_targets(flags)?;
    if !flags.all_bulbs && targets.len() == 1 {
        let msg = run_one(&targets[0].1)?;
        platform::notify_running_gui_sync(true);
        if flags.json_mode {
            println!("{}", json!({ "ok": true, "command": cmd_name, "bulb": targets[0].1.device_name, "message": msg }));
        } else {
            println!("{msg}");
        }
        return Ok(());
    }

    let results: Vec<(usize, String, String, Result<String, String>)> = thread::scope(|s| {
        let hs: Vec<_> = targets
            .iter()
            .map(|(idx, cfg)| {
                let f = &run_one;
                s.spawn(move || (*idx, cfg.device_name.clone(), cfg.device_id.clone(), f(cfg)))
            })
            .collect();
        hs.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let total = results.len();
    let ok_cnt = results.iter().filter(|(_, _, _, r)| r.is_ok()).count();
    if ok_cnt > 0 {
        platform::notify_running_gui_sync(true);
    }
    if flags.json_mode {
        let items: Vec<Value> = results
            .iter()
            .map(|(idx, name, dev_id, r)| match r {
                Ok(m) => json!({ "index": idx + 1, "name": name, "device_id": dev_id, "ok": true, "message": m }),
                Err(e) => json!({ "index": idx + 1, "name": name, "device_id": dev_id, "ok": false, "error": e }),
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": ok_cnt == total,
                "command": cmd_name,
                "all": true,
                "succeeded": ok_cnt,
                "total": total,
                "results": items,
            }))
            .unwrap_or_default()
        );
    } else {
        for (idx, name, _dev_id, r) in &results {
            match r {
                Ok(m) => println!("  [{}. {}] {}", idx + 1, name, m),
                Err(e) => eprintln!("  [{}. {}] ERROR: {}", idx + 1, name, e),
            }
        }
        println!("All Bulbs '{cmd_name}': {ok_cnt}/{total} succeeded.");
    }
    if ok_cnt == total {
        Ok(())
    } else {
        Err(format!("{cmd_name} failed on {} of {total} bulb(s).", total - ok_cnt))
    }
}

#[derive(PartialEq, Eq)]
struct WatchStateSig {
    online: Option<bool>,
    power: bool,
    work_mode: String,
    brightness_pct: u32,
    temp_pct: u32,
    rgb: (u8, u8, u8),
    scene_index: Option<usize>,
    countdown_sec: u32,
}

fn watch_state_sig(st: &BulbState) -> WatchStateSig {
    WatchStateSig {
        online: st.online,
        power: st.power,
        work_mode: st.work_mode.clone(),
        brightness_pct: st.brightness_pct,
        temp_pct: st.temp_pct,
        rgb: st.rgb,
        scene_index: st.scene_index,
        countdown_sec: st.countdown_sec,
    }
}

fn emit_watch_event(json_mode: bool, idx: usize, cfg: &AppConfig, st: &BulbState, source: &str) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if json_mode {
        let ev = json!({
            "event": "state",
            "ts": ts,
            "source": source,
            "index": idx + 1,
            "bulb": cfg.device_name,
            "device_id": cfg.device_id,
            "online": st.online,
            "power": st.power,
            "mode": st.work_mode,
            "brightness_pct": st.brightness_pct,
            "temp_pct": st.temp_pct,
            "rgb": [st.rgb.0, st.rgb.1, st.rgb.2],
            "scene_index": st.scene_index,
            "countdown_sec": st.countdown_sec,
        });
        println!("{ev}");
    } else {
        let pwr = if st.online == Some(false) {
            "OFFLINE".to_string()
        } else if st.power {
            format!("ON ({} {}%)", st.work_mode, st.brightness_pct)
        } else {
            "OFF".to_string()
        };
        let extra = match st.work_mode.as_str() {
            "colour" => format!(" RGB({},{},{})", st.rgb.0, st.rgb.1, st.rgb.2),
            "scene" => st
                .scene_index
                .and_then(|i| SCENE_PRESETS.get(i).map(|p| format!(" Scene={}", p.name)))
                .unwrap_or_default(),
            _ => format!(" Temp={}%", st.temp_pct),
        };
        println!("[{ts}] #{}. {} [{source}] -> {pwr}{extra}", idx + 1, cfg.device_name);
    }
    let _ = std::io::stdout().flush();
}

/// Real-time live event watcher (`watch [duration_secs]`): combines instant LAN TCP push (`50ms` peek
/// + `8s` heartbeat keepalive) with `2s` Batch Cloud polling (OpenAPI v2.0 / Cloud QR).
pub(crate) fn run_watch_loop(flags: &ParsedCliFlags, duration_secs: Option<u64>) -> Result<(), String> {
    let targets = resolve_cli_targets(flags)?;
    if targets.is_empty() {
        return Err("No configured bulbs to watch.".to_string());
    }
    if !flags.json_mode {
        let names: Vec<String> = targets.iter().map(|(i, c)| format!("#{}. {}", i + 1, c.device_name)).collect();
        let dur_txt = duration_secs
            .map(|s| format!("for {s}s"))
            .unwrap_or_else(|| "until Ctrl+C".to_string());
        println!("Watching {} ({dur_txt})...", names.join(", "));
        let _ = std::io::stdout().flush();
    }

    let mut states: HashMap<usize, BulbState> = targets
        .iter()
        .map(|(i, _)| (*i, BulbState::initial()))
        .collect();
    let mut last_hb: HashMap<usize, Instant> = HashMap::new();
    let mut lan_down: HashSet<usize> = HashSet::new();
    let mut last_cloud = Instant::now() - Duration::from_secs(10);
    let start = Instant::now();

    // Initial snapshot read
    for (idx, cfg) in &targets {
        if let Ok(live) = query_live_status(cfg) {
            let st = states.get_mut(idx).expect("state initialized");
            st.online = Some(live.online);
            st.update_from_dps_with_profile(&live.dps, &cfg.profile);
            emit_watch_event(flags.json_mode, *idx, cfg, st, &live.transport);
            last_hb.insert(*idx, Instant::now());
        }
    }

    loop {
        if let Some(max_s) = duration_secs {
            if start.elapsed() >= Duration::from_secs(max_s) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(50));
        let now = Instant::now();

        // 1. Instant 50ms non-blocking LAN TCP push peek + 8s heartbeat keepalive
        for (idx, cfg) in &targets {
            let can_lan = matches!(cfg.transport.as_str(), "auto" | "lan")
                && !cfg.ip.trim().is_empty()
                && cfg.local_key.len() == 16;
            if !can_lan {
                continue;
            }
            if let Some(peek) = tuya_lan::try_peek_pooled_push(&cfg.ip, &cfg.device_id, &cfg.local_key) {
                match peek {
                    Ok(Some((dps, _))) => {
                        lan_down.remove(idx);
                        let st = states.get_mut(idx).expect("state initialized");
                        let prev = watch_state_sig(st);
                        st.online = Some(true);
                        st.update_from_dps_with_profile(&dps, &cfg.profile);
                        if watch_state_sig(st) != prev {
                            emit_watch_event(flags.json_mode, *idx, cfg, st, "lan-push");
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        lan_down.insert(*idx);
                    }
                }
            }
            let due_hb = last_hb
                .get(idx)
                .map(|t| now.duration_since(*t) >= Duration::from_secs(if lan_down.contains(idx) { 2 } else { 8 }))
                .unwrap_or(true);
            if due_hb {
                last_hb.insert(*idx, now);
                let force_q = lan_down.contains(idx);
                if let Some(res) = tuya_lan::try_live_sync_lan_bulb(
                    &cfg.ip,
                    &cfg.device_id,
                    &cfg.local_key,
                    &cfg.protocol_version,
                    force_q,
                ) {
                    match res {
                        Ok(Some((dps, _))) => {
                            lan_down.remove(idx);
                            let st = states.get_mut(idx).expect("state initialized");
                            let prev = watch_state_sig(st);
                            st.online = Some(true);
                            st.update_from_dps_with_profile(&dps, &cfg.profile);
                            if watch_state_sig(st) != prev {
                                emit_watch_event(flags.json_mode, *idx, cfg, st, "lan");
                            }
                        }
                        Ok(None) => {
                            lan_down.remove(idx);
                        }
                        Err(_) => {
                            lan_down.insert(*idx);
                        }
                    }
                }
            }
        }

        // 2. 2s Batch Cloud sync for Cloud-only or LAN-fallback bulbs
        if now.duration_since(last_cloud) >= Duration::from_secs(2) {
            last_cloud = now;
            let cloud_targets: Vec<(usize, &AppConfig)> = targets
                .iter()
                .filter(|(idx, cfg)| {
                    !cfg.device_id.trim().is_empty()
                        && (matches!(cfg.transport.as_str(), "qr" | "dev")
                            || (cfg.transport == "auto"
                                && (cfg.ip.trim().is_empty() || lan_down.contains(idx))))
                })
                .map(|(i, c)| (*i, c))
                .collect();

            if !cloud_targets.is_empty() {
                let mut synced: HashSet<usize> = HashSet::new();
                // 2A. QR Batch
                let qr_list: Vec<(usize, &AppConfig)> = cloud_targets
                    .iter()
                    .copied()
                    .filter(|(_, c)| matches!(c.transport.as_str(), "qr" | "auto") && c.has_qr_session())
                    .collect();
                if !qr_list.is_empty() {
                    let req: Vec<(String, DeviceProfile)> = qr_list
                        .iter()
                        .map(|(_, c)| (c.device_id.clone(), c.profile.clone()))
                        .collect();
                    if let Ok(mut batch) = with_shared_qr_session(qr_list[0].1, |sess| {
                        tuya_sharing::query_qr_cloud_batch_status(sess, &req)
                    }) {
                        for (idx, cfg) in &qr_list {
                            if let Some((dps, online)) = batch.remove(&cfg.device_id.to_ascii_lowercase()) {
                                synced.insert(*idx);
                                let st = states.get_mut(idx).expect("state initialized");
                                let prev = watch_state_sig(st);
                                st.online = Some(online);
                                st.update_from_dps_with_profile(&dps, &cfg.profile);
                                if watch_state_sig(st) != prev {
                                    emit_watch_event(flags.json_mode, *idx, cfg, st, "qr");
                                }
                            }
                        }
                    }
                }
                // 2B. Tuya Developer OpenAPI v2.0 Batch
                let dev_list: Vec<(usize, &AppConfig)> = cloud_targets
                    .iter()
                    .copied()
                    .filter(|(idx, c)| {
                        !synced.contains(idx)
                            && matches!(c.transport.as_str(), "dev" | "auto")
                            && c.has_cloud_credentials()
                    })
                    .collect();
                if !dev_list.is_empty() {
                    let first = dev_list[0].1;
                    let req: Vec<(String, DeviceProfile)> = dev_list
                        .iter()
                        .map(|(_, c)| (c.device_id.clone(), c.profile.clone()))
                        .collect();
                    if let Ok(mut batch) = tuya_cloud::query_cloud_batch_status(
                        &first.cloud_region,
                        &first.cloud_access_id,
                        &first.cloud_access_secret,
                        &req,
                    ) {
                        for (idx, cfg) in &dev_list {
                            if let Some((dps, online)) = batch.remove(&cfg.device_id.to_ascii_lowercase()) {
                                let st = states.get_mut(idx).expect("state initialized");
                                let prev = watch_state_sig(st);
                                st.online = Some(online);
                                st.update_from_dps_with_profile(&dps, &cfg.profile);
                                if watch_state_sig(st) != prev {
                                    emit_watch_event(flags.json_mode, *idx, cfg, st, "dev");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
