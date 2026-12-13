use super::*;

// =========================================================================
// LIVE STATE QUERY DISPATCHER (Single Bulb, Selected Group, or All Bulbs)
// Supports LAN (DP_QUERY), BLE (0x0003), Cloud QR Session & Tuya Developer OpenAPI
// with parallel group queries and Per-Bulb Via overrides.
// =========================================================================

pub(super) fn dispatch_query_state(
    cfg: AppConfig,
    target: DispatchTarget,
    is_group_query: bool,
    is_home_refresh_all: bool,
) {
    let mode = cfg.transport.clone();
    let query_indices: Option<Vec<usize>> = match target {
        DispatchTarget::SingleIndex(idx) => {
            if idx == cfg.active_bulb_index {
                None
            } else if idx < cfg.bulbs.len() {
                Some(vec![idx])
            } else {
                None
            }
        }
        DispatchTarget::SelectedIndices(mut v) => {
            v.retain(|&i| i < cfg.bulbs.len());
            v.sort_unstable();
            v.dedup();
            Some(v)
        }
        DispatchTarget::AllConfigured => Some(cfg.configured_bulb_indices()),
        DispatchTarget::CurrentView => None,
    };
    let label = if let Some(ref idxs) = query_indices {
        if idxs.len() == 1 {
            let nm = cfg.bulbs.get(idxs[0]).map(|b| b.name.as_str()).unwrap_or("Bulb");
            format!("Read live state of '{nm}' (Via: {})", mode.to_ascii_uppercase())
        } else if is_home_refresh_all {
            format!("Refresh live state of {} visible bulb(s) (Via: {})", idxs.len(), mode.to_ascii_uppercase())
        } else {
            format!("Read live state of {} selected bulb(s) (Via: {})", idxs.len(), mode.to_ascii_uppercase())
        }
    } else {
        match mode.as_str() {
            "qr" => "Read live bulb state via Cloud QR Session".to_string(),
            "dev" => "Read live bulb state via Tuya Developer OpenAPI".to_string(),
            "ble" => "Read live bulb state via Bluetooth LE (0x0003)".to_string(),
            "lan" => "Read live bulb state via LAN (DP_QUERY)".to_string(),
            _ => "Read live bulb state (Via Auto: LAN -> BLE -> Cloud QR -> Tuya Dev)".to_string(),
        }
    };
    spawn_worker(&label, move || {
        let mut out = WorkOutcome::log_only(Vec::new());
        let shared_qr = Mutex::new(QrSession::from_config(&cfg));

        let query_one = |bulb_index: usize, bcfg: &AppConfig| -> (bool, PerBulbOutcome, Vec<String>) {
            let mut logs = Vec::new();
            let mut u = PerBulbOutcome {
                bulb_index,
                set_ip: None,
                set_lan_port: None,
                set_wifi_mac: None,
                set_proto: None,
                set_profile: None,
                set_online: None,
                set_ble_reachable: None,
                set_ble_power: None,
                new_dps: None,
                set_rgb: None,
                set_power: None,
                set_work_mode: None,
                set_bright_pct: None,
                set_temp_pct: None,
                mark_cloud_source: None,
            };
            let eff_mode = bcfg.transport.as_str();
            let can_lan = !bcfg.device_id.trim().is_empty() && bcfg.local_key.len() == 16;
            let can_ble = !bcfg.ble_mac.trim().is_empty() && !bcfg.device_id.trim().is_empty() && bcfg.local_key.len() >= 6;
            let can_qr = !bcfg.device_id.trim().is_empty() && shared_qr.lock().ok().is_some_and(|g| g.is_some());
            let can_dev = !bcfg.device_id.trim().is_empty() && bcfg.has_cloud_credentials();

            let try_lan = |u: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
                if !can_lan {
                    return false;
                }
                match tuya_lan::pooled_query_dps(&bcfg.ip, &bcfg.device_id, &bcfg.local_key, &bcfg.protocol_version) {
                    Ok(res) => {
                        let tag = if res.reused_conn { "persistent" } else { "new conn" };
                        if res.ip_changed {
                            logs.push(format!("Auto-recovered bulb DHCP IP: '{}' -> '{}' (auto-saved).", bcfg.ip, res.resolved_ip));
                            u.set_ip = Some(res.resolved_ip.clone());
                        }
                        logs.push(format!(
                            "Live State LAN (v{} | {} | {}ms | {}): {}",
                            res.version,
                            res.resolved_ip,
                            res.elapsed_ms,
                            tag,
                            serde_json::to_string(&res.dps).unwrap_or_default()
                        ));
                        u.set_proto = Some(res.version);
                        u.set_online = Some(true);
                        u.new_dps = Some(res.dps);
                        true
                    }
                    Err(e) => {
                        logs.push(format!("LAN DP_QUERY ERROR: {e}"));
                        false
                    }
                }
            };

            let try_ble = |u: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
                if !can_ble {
                    return false;
                }
                match ble::ble_query_dps(&bcfg.ble_mac, &bcfg.device_id, &bcfg.uuid, &bcfg.local_key) {
                    Ok((dps, hw)) => {
                        u.set_ble_reachable = Some(true);
                        if dps.is_empty() {
                            logs.push(format!("Live State BLE ({hw}): authenticated, but no DPs returned via 0x0003."));
                        } else {
                            logs.push(format!("Live State BLE ({hw}): {}", serde_json::to_string(&dps).unwrap_or_default()));
                            if let Some(pwr) = dps
                                .get(&bcfg.profile.dp_power)
                                .or_else(|| dps.get("20"))
                                .or_else(|| dps.get("1"))
                                .and_then(|v| v.as_bool())
                            {
                                u.set_ble_power = Some(pwr);
                            }
                            u.new_dps = Some(dps);
                        }
                        u.set_online = Some(true);
                        true
                    }
                    Err(e) => {
                        u.set_ble_reachable = Some(false);
                        logs.push(format!("BLE query ERROR: {e}"));
                        false
                    }
                }
            };

            let try_qr = |u: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
                let mut guard = shared_qr.lock().unwrap_or_else(|e| e.into_inner());
                let Some(ref mut sess) = *guard else {
                    return false;
                };
                match tuya_sharing::query_qr_cloud_status_only(sess, &bcfg.device_id, &bcfg.profile) {
                    Ok((dps, online)) => {
                        clear_qr_session_expired();
                        logs.push(format!(
                            "Live State Cloud QR (Online={}): {}",
                            if online { "Yes" } else { "NO/OFFLINE" },
                            serde_json::to_string(&dps).unwrap_or_default()
                        ));
                        u.mark_cloud_source = Some("qr".to_string());
                        u.set_online = Some(online);
                        u.new_dps = Some(dps);
                        true
                    }
                    Err(e) => {
                        if tuya_sharing::is_token_expired_error(&e) {
                            mark_qr_session_expired(true);
                        }
                        logs.push(format!("Cloud QR ERROR: {e}"));
                        false
                    }
                }
            };

            let try_dev = |u: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
                if !can_dev {
                    return false;
                }
                match tuya_cloud::query_cloud_status_only(
                    &bcfg.cloud_region,
                    &bcfg.cloud_access_id,
                    &bcfg.cloud_access_secret,
                    &bcfg.device_id,
                    &bcfg.profile,
                ) {
                    Ok((dps, online)) => {
                        logs.push(format!(
                            "Live State Tuya Dev (Online={}): {}",
                            if online { "Yes" } else { "NO/OFFLINE" },
                            serde_json::to_string(&dps).unwrap_or_default()
                        ));
                        u.mark_cloud_source = Some("dev".to_string());
                        u.set_online = Some(online);
                        u.new_dps = Some(dps);
                        true
                    }
                    Err(e) => {
                        logs.push(format!("Tuya Developer OpenAPI ERROR: {e}"));
                        false
                    }
                }
            };

            let ok = match eff_mode {
                "qr" => {
                    if !can_qr {
                        logs.push("Cloud QR session missing. Open [Cloud / QR Setup] -> [QR Login] first.".to_string());
                        false
                    } else {
                        try_qr(&mut u, &mut logs)
                    }
                }
                "dev" => {
                    if !can_dev {
                        logs.push("Tuya Developer keys missing. Open [Cloud / QR Setup] first.".to_string());
                        false
                    } else {
                        try_dev(&mut u, &mut logs)
                    }
                }
                "ble" => {
                    if !can_ble {
                        logs.push("BLE read requires BLE MAC (in [Pair / BLE]), Device ID and 16-char Local Key.".to_string());
                        false
                    } else {
                        try_ble(&mut u, &mut logs)
                    }
                }
                "lan" => {
                    if !can_lan {
                        logs.push("Enter LAN IP, Device ID and 16-char Local Key — or switch 'Via:' to [Auto] / [Cloud QR] / [Tuya Dev].".to_string());
                        false
                    } else {
                        try_lan(&mut u, &mut logs)
                    }
                }
                _ => {
                    if !can_lan && !can_ble && !can_qr && !can_dev {
                        logs.push("Enter LAN IP, Device ID and 16-char Local Key — or open [Cloud / QR Setup].".to_string());
                        false
                    } else {
                        try_lan(&mut u, &mut logs)
                            || (can_ble && {
                                logs.push(format!("[Via Auto] Falling back to offline BLE ({})...", bcfg.ble_mac));
                                try_ble(&mut u, &mut logs)
                            })
                            || (can_qr && {
                                logs.push("[Via Auto] Falling back to Cloud QR...".to_string());
                                try_qr(&mut u, &mut logs)
                            })
                            || (can_dev && {
                                logs.push("[Via Auto] Falling back to Tuya Developer OpenAPI...".to_string());
                                try_dev(&mut u, &mut logs)
                            })
                    }
                }
            };
            if !ok {
                if eff_mode == "ble" {
                    u.set_ble_reachable = Some(false);
                } else {
                    u.set_online = Some(false);
                }
            }
            (ok, u, logs)
        };

        if let Some(ref target_indices) = query_indices {
            let want_lan_scan = is_home_refresh_all
                && mode.eq_ignore_ascii_case("lan")
                && !G_DEMO_MODE.load(Ordering::Relaxed);
            let mut udp_discovered: Vec<tuya_lan::DiscoveredLanDevice> = Vec::new();
            let mut any_failed_lan = false;

            if target_indices.is_empty() {
                if !want_lan_scan {
                    out.logs.push(format!(
                        "No saved bulbs match Via: [{}] — switch 'Via:' to [Auto] or run [Scan LAN] / [Cloud / QR Setup].",
                        mode.to_ascii_uppercase()
                    ));
                }
            } else {
                let targets: Vec<(usize, String, AppConfig)> = target_indices
                    .iter()
                    .copied()
                    .filter_map(|idx| {
                        let bcfg = if is_group_query {
                            cfg.config_for_group_bulb_index(idx)?
                        } else {
                            cfg.config_for_bulb_index(idx)?
                        };
                        let route_lbl = if is_group_query
                            && cfg.bulbs.get(idx).is_some_and(|b| {
                                !BulbEntry::normalize_via_override(&b.group_via_override).is_empty()
                            })
                        {
                            format!("{} [{}*]", bcfg.device_name, bcfg.transport.to_ascii_uppercase())
                        } else {
                            bcfg.device_name.clone()
                        };
                        Some((idx, route_lbl, bcfg))
                    })
                    .collect();
                let total = targets.len();
                type BulbQueryRow = (usize, String, bool, PerBulbOutcome, Vec<String>);
                let (results, udp_devs): (Vec<BulbQueryRow>, Vec<tuya_lan::DiscoveredLanDevice>) =
                    thread::scope(|s| {
                    let udp_handle = want_lan_scan
                        .then(|| s.spawn(|| tuya_lan::listen_udp_lan_broadcasts(1_600)));
                    let hs: Vec<_> = targets
                        .iter()
                        .map(|(idx, name, bcfg)| {
                            let q = &query_one;
                            s.spawn(move || {
                                let (ok, u, logs) = q(*idx, bcfg);
                                (*idx, name.clone(), ok, u, logs)
                            })
                        })
                        .collect();
                    let res: Vec<_> = hs.into_iter().filter_map(|h| h.join().ok()).collect();
                    let udevs = udp_handle
                        .and_then(|h| h.join().ok())
                        .unwrap_or_default();
                    (res, udevs)
                });
                udp_discovered = udp_devs;
                let mut ok_cnt = 0usize;
                for (idx, name, ok, u, logs) in results {
                    if ok {
                        ok_cnt += 1;
                    } else {
                        any_failed_lan = true;
                    }
                    let line = logs.last().cloned().unwrap_or_else(|| "No response".to_string());
                    out.logs.push(format!("  [{}. {}] {}", idx + 1, name, line));
                    out.per_bulb_updates.push(u);
                }
                out.logs.push(format!("Read State complete: {ok_cnt}/{total} bulb(s) online/read."));
            }

            // Smart LAN Auto-Scan on Tela 1 Refresh All when Via == LAN:
            // 1. Merges any brand-new or DHCP-moved bulbs heard via parallel UDP broadcasts (zero disruption to warm TCP 6668).
            // 2. If zero bulbs are configured OR any saved LAN bulb failed to respond, runs a fast full discovery fallback!
            if want_lan_scan {
                if target_indices.is_empty() || (any_failed_lan && udp_discovered.is_empty()) {
                    let lan_targets: Vec<tuya_lan::CloudLanTarget> = cfg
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
                    udp_discovered = tuya_lan::discover_lan_for_cloud_bulbs(2, &lan_targets);
                }

                let mut added_cnt = 0usize;
                let mut updated_ip_cnt = 0usize;
                for d in &udp_discovered {
                    let valid_id = !d.auth_mismatch
                        && !d.device_id.is_empty()
                        && !d.device_id.starts_with('(');
                    if !valid_id {
                        continue;
                    }
                    let existing = cfg
                        .bulbs
                        .iter()
                        .find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                    let eff_port = if d.port > 0 { d.port } else { default_lan_port() };
                    match existing {
                        None => {
                            let mut entry = BulbEntry {
                                name: format!("LAN Bulb ({})", d.ip),
                                ip: d.ip.clone(),
                                lan_port: eff_port,
                                device_id: d.device_id.clone(),
                                wifi_mac: d.wifi_mac.clone(),
                                uuid: d.uuid.clone(),
                                protocol_version: if d.version != "auto" {
                                    d.version.clone()
                                } else {
                                    "auto".to_string()
                                },
                                ..BulbEntry::default()
                            };
                            entry.profile.apply_local_identity(
                                &d.product_key,
                                &format!("Tuya LAN v{}", d.version),
                            );
                            out.upsert_bulbs.push(entry);
                            added_cnt += 1;
                        }
                        Some(prev) => {
                            let ip_diff = prev.ip.trim() != d.ip.trim();
                            let mac_new = prev.wifi_mac.trim().is_empty() && !d.wifi_mac.trim().is_empty();
                            if ip_diff || mac_new {
                                let mut entry = prev.clone();
                                entry.ip = d.ip.clone();
                                entry.lan_port = eff_port;
                                if !d.wifi_mac.trim().is_empty() {
                                    entry.wifi_mac = d.wifi_mac.clone();
                                }
                                if d.version != "auto" {
                                    entry.protocol_version = d.version.clone();
                                }
                                out.upsert_bulbs.push(entry);
                                updated_ip_cnt += 1;
                            }
                        }
                    }
                }
                if added_cnt > 0 || updated_ip_cnt > 0 {
                    out.logs.push(format!(
                        "LAN Auto-Scan: discovered {added_cnt} new bulb(s), updated {updated_ip_cnt} IP/MAC entry(s)."
                    ));
                } else if target_indices.is_empty() {
                    out.logs.push(
                        "LAN Auto-Scan: no Tuya LAN bulbs found yet — ensure bulbs are powered on the same 2.4 GHz Wi-Fi."
                            .to_string(),
                    );
                }
            }
        } else {
            let (_ok, u, logs) = query_one(cfg.active_bulb_index, &cfg);
            out.logs.extend(logs);
            out.set_ip = u.set_ip;
            out.set_proto = u.set_proto;
            out.set_online = u.set_online;
            out.set_ble_reachable = u.set_ble_reachable;
            out.set_ble_power = u.set_ble_power;
            out.new_dps = u.new_dps;
            out.mark_active_cloud_source = u.mark_cloud_source;
        }

        if let Ok(mut g) = shared_qr.lock() {
            if let Some(sess) = g.take() {
                if cfg.has_qr_session() {
                    out.save_qr_session = Some(sess);
                }
            }
        }
        out
    });
}
