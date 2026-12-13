use super::*;

/// LAN discovery + automatic Cloud Local Key / MAC recovery when a live TCP 6668 bulb rejects a stale key.
pub(super) fn dispatch_scan_lan(cfg: AppConfig) {
    spawn_worker("Scan local Wi-Fi LAN (MAC/ARP + UDP + TCP 6668 Port Probe)", move || {
        let mut out = WorkOutcome::log_only(Vec::new());
        // Release any warm pooled LAN TCP 6668 sockets so bulbs don't refuse our probe!
        tuya_lan::close_pooled_lan();

        let mut targets: Vec<tuya_lan::CloudLanTarget> = cfg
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

        let mut devs = tuya_lan::discover_lan_for_cloud_bulbs(4, &targets);

        // Auto-recovery: if a live Tuya TCP 6668 bulb rejected our saved Local Key
        // (e.g. re-paired in Smart Life / rotated Local Key) AND a Cloud session exists,
        // automatically refresh keys & factory MACs from Cloud QR / Tuya Dev and re-verify!
        let mut refreshed_entries: Vec<BulbEntry> = Vec::new();
        if devs.iter().any(|d| d.auth_mismatch) {
            let mut fetched_any = false;
            let mut absorb_cloud_devices = |cdevs: Vec<tuya_cloud::CloudDevice>, source: &str| {
                for d in cdevs {
                    if d.device_id.trim().is_empty() || d.local_key.len() != 16 {
                        continue;
                    }
                    let prev = cfg
                        .bulbs
                        .iter()
                        .find(|b| b.device_id.trim().eq_ignore_ascii_case(d.device_id.trim()));
                    targets.push(tuya_lan::CloudLanTarget {
                        device_id: d.device_id.clone(),
                        local_key: d.local_key.clone(),
                        cloud_ip: d.ip.clone(),
                        wifi_mac: if !d.mac.is_empty() {
                            d.mac.clone()
                        } else {
                            prev.map(|p| p.wifi_mac.clone()).unwrap_or_default()
                        },
                        ble_mac: prev.map(|p| p.ble_mac.clone()).unwrap_or_default(),
                        hint_ip: prev.map(|p| p.ip.clone()).unwrap_or_default(),
                        preferred_port: prev.map(|p| p.lan_port).unwrap_or_else(default_lan_port),
                    });
                    let mut prof = DeviceProfile::default();
                    if !d.product_id.is_empty() {
                        prof.product_key = d.product_id.clone();
                    }
                    if !d.product_name.is_empty() {
                        prof.product_name = d.product_name.clone();
                    }
                    if !d.model.is_empty() {
                        prof.model = d.model.clone();
                    }
                    if !d.name.is_empty() {
                        prof.detected_name = d.name.clone();
                    }
                    refreshed_entries.push(BulbEntry {
                        name: d.name.clone(),
                        device_id: d.device_id.clone(),
                        local_key: d.local_key.clone(),
                        uuid: d.uuid.clone(),
                        wifi_mac: normalize_mac(&d.mac),
                        profile: prof,
                        cloud_sources: vec![source.to_string()],
                        ..BulbEntry::default()
                    });
                    fetched_any = true;
                }
            };

            if let Some(mut sess) = QrSession::from_config(&cfg) {
                match tuya_sharing::fetch_qr_devices(&mut sess) {
                    Ok(qdevs) => {
                        clear_qr_session_expired();
                        out.save_qr_session = Some(sess);
                        out.sync_cloud_source_ids = Some((
                            "qr".to_string(),
                            qdevs.iter().map(|d| d.device_id.clone()).collect(),
                        ));
                        absorb_cloud_devices(qdevs, "qr");
                    }
                    Err(e) => {
                        if tuya_sharing::is_token_expired_error(&e) {
                            mark_qr_session_expired(false);
                        }
                    }
                }
            }
            if cfg.has_cloud_credentials() {
                if let Ok(cdevs) = tuya_cloud::fetch_cloud_devices(
                    &cfg.cloud_region,
                    &cfg.cloud_access_id,
                    &cfg.cloud_access_secret,
                    &cfg.cloud_uid,
                ) {
                    absorb_cloud_devices(cdevs, "dev");
                }
            }
            if fetched_any {
                out.logs.push(
                    "Detected live TCP 6668 bulb with outdated Local Key — refreshed keys & MACs from Cloud & re-verifying..."
                        .to_string(),
                );
                devs = tuya_lan::discover_lan_for_cloud_bulbs(0, &targets);
            }
        }

        if devs.is_empty() {
            out.logs.push(
                "No Tuya-compatible bulbs found on LAN (ARP/MAC, UDP 6666/6667/7000 & TCP 6668). Ensure bulb is powered ON and on the same 2.4 GHz network."
                    .to_string(),
            );
            return out;
        }

        out.logs.push(format!("LAN Discovery: {} bulb(s) found:", devs.len()));
        for d in &devs {
            let eff_port = if d.port > 0 { d.port } else { default_lan_port() };
            let via = if d.discovery_source.is_empty() {
                if d.udp_port == 6668 { "TCP 6668 sweep" } else { "UDP broadcast" }
            } else {
                d.discovery_source.as_str()
            };
            let pid_txt = if d.product_key.is_empty() {
                String::new()
            } else {
                format!(" | PID={}", d.product_key)
            };
            let mac_txt = if d.wifi_mac.is_empty() {
                String::new()
            } else {
                format!(" | MAC={}", d.wifi_mac)
            };
            if d.auth_mismatch {
                out.logs.push(format!(
                    "  * {}:{}{} | TCP {} OPEN, but Local Key rejected (re-paired or new bulb — refresh keys in [Cloud / QR Setup]!)",
                    d.ip, eff_port, mac_txt, eff_port
                ));
            } else {
                out.logs.push(format!(
                    "  * {}:{} | DeviceID={} | Ver=v{}{}{} | Via={}",
                    d.ip, eff_port, d.device_id, d.version, pid_txt, mac_txt, via
                ));
            }
        }

        let mut upserted_any = false;
        for d in &devs {
            let valid_id = !d.auth_mismatch && !d.device_id.is_empty() && !d.device_id.starts_with('(');
            if valid_id {
                upserted_any = true;
                let mut entry = refreshed_entries
                    .iter()
                    .find(|e| e.device_id.eq_ignore_ascii_case(&d.device_id))
                    .cloned()
                    .unwrap_or_else(|| BulbEntry {
                        name: format!("LAN Bulb ({})", d.ip),
                        device_id: d.device_id.clone(),
                        ..BulbEntry::default()
                    });
                entry.ip = d.ip.clone();
                entry.lan_port = if d.port > 0 { d.port } else { default_lan_port() };
                if !d.wifi_mac.is_empty() {
                    entry.wifi_mac = d.wifi_mac.clone();
                }
                if !d.uuid.is_empty() {
                    entry.uuid = d.uuid.clone();
                }
                if d.version != "auto" {
                    entry.protocol_version = d.version.clone();
                }
                entry.profile.apply_local_identity(&d.product_key, &format!("Tuya LAN v{}", d.version));
                out.upsert_bulbs.push(entry);
            }
        }

        if upserted_any {
            let keep_cur = !cfg.device_id.trim().is_empty()
                && devs
                    .iter()
                    .any(|d| !d.auth_mismatch && d.device_id.eq_ignore_ascii_case(cfg.device_id.trim()));
            if keep_cur {
                out.select_bulb_device_id = Some(cfg.device_id.clone());
            } else if let Some(first_valid) = out.upsert_bulbs.first() {
                out.select_bulb_device_id = Some(first_valid.device_id.clone());
            }
            out.logs.push(format!(
                "Updated/added {} LAN bulb(s) in your Bulb list!",
                out.upsert_bulbs.len()
            ));
        } else if let Some(first) = devs.iter().find(|d| !d.auth_mismatch) {
            let eff_port = if first.port > 0 { first.port } else { default_lan_port() };
            out.set_ip = Some(if eff_port == default_lan_port() {
                first.ip.clone()
            } else {
                format_ip_port(&first.ip, eff_port)
            });
            out.set_lan_port = Some(eff_port);
            if !first.wifi_mac.is_empty() {
                out.set_wifi_mac = Some(first.wifi_mac.clone());
            }
            if first.version != "auto" {
                out.set_proto = Some(first.version.clone());
            }
            out.logs.push(format!(
                "Auto-filled {}:{} (Proto=v{})!",
                first.ip, eff_port, first.version
            ));
        }
        out
    });
}

fn auto_resolve_missing_lan_ip(
    bcfg: &AppConfig,
    saved_wmac: &str,
    pref_port: u16,
    u: &mut PerBulbOutcome,
) -> Option<(String, u16, String, String)> {
    if !bcfg.ip.trim().is_empty() {
        return None;
    }
    if bcfg.local_key.is_empty() && saved_wmac.is_empty() && bcfg.ble_mac.is_empty() {
        return None;
    }
    tuya_lan::close_pooled_lan_for(&bcfg.device_id);
    let tgt = tuya_lan::CloudLanTarget {
        device_id: bcfg.device_id.clone(),
        local_key: bcfg.local_key.clone(),
        cloud_ip: String::new(),
        wifi_mac: saved_wmac.to_string(),
        ble_mac: bcfg.ble_mac.clone(),
        hint_ip: String::new(),
        preferred_port: pref_port,
    };
    let hits = tuya_lan::discover_lan_for_cloud_bulbs(2, &[tgt]);
    let ld = hits.iter().find(|x| !x.auth_mismatch && x.device_id == bcfg.device_id)?;
    let eff_p = if ld.port > 0 { ld.port } else { default_lan_port() };
    u.set_ip = Some(if eff_p == default_lan_port() {
        ld.ip.clone()
    } else {
        format_ip_port(&ld.ip, eff_p)
    });
    u.set_lan_port = Some(eff_p);
    if !ld.wifi_mac.is_empty() {
        u.set_wifi_mac = Some(ld.wifi_mac.clone());
    }
    if ld.version != "auto" {
        u.set_proto = Some(ld.version.clone());
    }
    Some((ld.ip.clone(), eff_p, ld.version.clone(), ld.discovery_source.clone()))
}

struct SingleSyncResult {
    ok: bool,
    outcome: PerBulbOutcome,
    note: String,
    verbose_logs: Vec<String>,
}

fn sync_one_bulb_specs(
    bcfg: &AppConfig,
    bulb_index: usize,
    saved_wmac: &str,
    pref_port: u16,
    mode: &str,
    shared_qr: &Mutex<Option<QrSession>>,
    verbose: bool,
) -> SingleSyncResult {
    let mut prof = bcfg.profile.clone();
    let old_sum = prof.summary();
    let mut u = PerBulbOutcome {
        bulb_index,
        ..PerBulbOutcome::default()
    };
    let mut note = String::new();
    let mut vlogs = Vec::new();

    let can_qr = !bcfg.device_id.trim().is_empty() && shared_qr.lock().ok().is_some_and(|g| g.is_some());
    let can_dev = !bcfg.device_id.trim().is_empty() && bcfg.has_cloud_credentials();
    let can_lan = !bcfg.device_id.trim().is_empty() && bcfg.local_key.len() == 16;
    let can_ble = !bcfg.ble_mac.trim().is_empty()
        && !bcfg.device_id.trim().is_empty()
        && bcfg.local_key.len() >= 6;

    let push_cloud_summary = |vlogs: &mut Vec<String>, src: &str, online: bool, prof: &DeviceProfile| {
        if !verbose {
            return;
        }
        let new_sum = prof.summary();
        vlogs.push(format!(
            "Bulb Specs Synced ({src} | Online={}):",
            if online { "Yes" } else { "NO" }
        ));
        let md = prof.model_display();
        if !prof.detected_name.is_empty() || !md.is_empty() {
            vlogs.push(format!(
                "  Identity: Name='{}' | Model='{}'",
                if prof.detected_name.is_empty() { "-" } else { &prof.detected_name },
                if md.is_empty() { "-" } else { &md }
            ));
        }
        if old_sum == new_sum {
            vlogs.push(format!("  Profile up to date: {new_sum}"));
        } else {
            vlogs.push(format!("  Before: {old_sum}"));
            vlogs.push(format!("  After : {new_sum}"));
        }
    };

    let try_qr = |prof: &mut DeviceProfile, u: &mut PerBulbOutcome, note: &mut String, vlogs: &mut Vec<String>| -> bool {
        let mut g = shared_qr.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut sess) = *g else { return false };
        match tuya_sharing::query_qr_cloud_full(sess, &bcfg.device_id, prof) {
            Ok((dps, online)) => {
                drop(g);
                clear_qr_session_expired();
                u.set_profile = Some(prof.clone());
                u.set_online = Some(online);
                u.new_dps = Some(dps);
                push_cloud_summary(vlogs, "Cloud QR", online, prof);
                let mut lan_tag = String::new();
                if let Some((ip, port, ver, src)) = auto_resolve_missing_lan_ip(bcfg, saved_wmac, pref_port, u) {
                    lan_tag = format!(" | LAN={ip}:{port}");
                    if verbose {
                        vlogs.push(format!("  LAN IP:Port auto-discovered via {src} -> {ip}:{port} (v{ver})"));
                    }
                }
                *note = format!("Cloud QR OK ({}){lan_tag}", prof.summary());
                true
            }
            Err(e) => {
                if tuya_sharing::is_token_expired_error(&e) {
                    mark_qr_session_expired(true);
                }
                *note = format!("Cloud QR: {e}");
                if verbose {
                    vlogs.push(format!("Cloud QR Specs Sync ERROR: {e}"));
                }
                false
            }
        }
    };

    let try_dev = |prof: &mut DeviceProfile, u: &mut PerBulbOutcome, note: &mut String, vlogs: &mut Vec<String>| -> bool {
        if !can_dev {
            return false;
        }
        match tuya_cloud::query_cloud_full(
            &bcfg.cloud_region,
            &bcfg.cloud_access_id,
            &bcfg.cloud_access_secret,
            &bcfg.device_id,
            prof,
        ) {
            Ok((dps, online)) => {
                u.set_profile = Some(prof.clone());
                u.set_online = Some(online);
                u.new_dps = Some(dps);
                push_cloud_summary(vlogs, "Tuya Dev", online, prof);
                let fmac = tuya_cloud::fetch_cloud_factory_infos(
                    &bcfg.cloud_region,
                    &bcfg.cloud_access_id,
                    &bcfg.cloud_access_secret,
                    std::slice::from_ref(&bcfg.device_id),
                )
                .remove(&bcfg.device_id.to_ascii_lowercase())
                .unwrap_or_default();
                if !fmac.is_empty() {
                    u.set_wifi_mac = Some(fmac.clone());
                }
                let eff_wmac = if !fmac.is_empty() { fmac.as_str() } else { saved_wmac };
                let mut lan_tag = String::new();
                if let Some((ip, port, ver, src)) = auto_resolve_missing_lan_ip(bcfg, eff_wmac, pref_port, u) {
                    lan_tag = format!(" | LAN={ip}:{port}");
                    if verbose {
                        vlogs.push(format!("  LAN IP:Port auto-discovered via {src} -> {ip}:{port} (v{ver})"));
                    }
                }
                *note = format!("Tuya Dev OK ({}){lan_tag}", prof.summary());
                true
            }
            Err(e) => {
                *note = format!("Tuya Dev: {e}");
                if verbose {
                    vlogs.push(format!("Tuya Dev Specs Sync ERROR: {e}"));
                }
                false
            }
        }
    };

    let try_lan = |prof: &mut DeviceProfile, u: &mut PerBulbOutcome, note: &mut String, vlogs: &mut Vec<String>, force: bool| -> bool {
        if !can_lan {
            return false;
        }
        match tuya_lan::pooled_query_dps(&bcfg.ip, &bcfg.device_id, &bcfg.local_key, &bcfg.protocol_version) {
            Ok(res) => {
                if res.ip_changed {
                    u.set_ip = Some(res.resolved_ip.clone());
                }
                if force {
                    prof.force_infer_from_live_dps(&res.dps, "lan");
                } else {
                    prof.infer_from_live_dps(&res.dps, "lan");
                }
                prof.apply_local_identity("", &format!("Tuya LAN v{}", res.version));
                let new_sum = prof.summary();
                if verbose {
                    vlogs.push(format!(
                        "Bulb Specs Synced (LAN v{} | {} | {}ms): {new_sum}",
                        res.version, res.resolved_ip, res.elapsed_ms
                    ));
                    if !force && prof.is_cloud_locked() {
                        vlogs.push(
                            "  Note: Cloud schema remains locked (switch Sync to [LAN] to override explicitly)."
                                .to_string(),
                        );
                    }
                }
                u.set_proto = Some(res.version.clone());
                u.set_profile = Some(prof.clone());
                u.set_online = Some(true);
                u.new_dps = Some(res.dps);
                *note = format!("LAN v{} OK ({new_sum})", res.version);
                true
            }
            Err(e) => {
                *note = format!("LAN: {e}");
                if verbose {
                    vlogs.push(format!("LAN Specs Sync ERROR: {e}"));
                }
                false
            }
        }
    };

    let try_ble = |prof: &mut DeviceProfile, u: &mut PerBulbOutcome, note: &mut String, vlogs: &mut Vec<String>, force: bool| -> bool {
        if !can_ble {
            return false;
        }
        match ble::ble_query_dps(&bcfg.ble_mac, &bcfg.device_id, &bcfg.uuid, &bcfg.local_key) {
            Ok((dps, hw)) => {
                if force {
                    prof.force_infer_from_live_dps(&dps, "ble");
                } else {
                    prof.infer_from_live_dps(&dps, "ble");
                }
                let pid = ble::parse_ble_hw_pid(&hw).unwrap_or_default();
                let short_hw = hw.split('|').next().unwrap_or("BLE").trim();
                prof.apply_local_identity(&pid, &format!("Tuya {short_hw}"));
                if verbose {
                    vlogs.push(format!("Bulb Specs Synced (BLE {hw}): {}", prof.summary()));
                }
                if !dps.is_empty() {
                    u.new_dps = Some(dps);
                }
                u.set_profile = Some(prof.clone());
                u.set_online = Some(true);
                *note = format!("BLE OK ({})", prof.summary());
                true
            }
            Err(e) => {
                *note = format!("BLE: {e}");
                if verbose {
                    vlogs.push(format!("BLE Specs Sync ERROR: {e}"));
                }
                false
            }
        }
    };

    let ok = match mode {
        "qr" => {
            if !can_qr {
                if verbose {
                    vlogs.push("Cloud QR session missing. Open [Cloud / QR Setup] -> [QR Login] first.".to_string());
                }
                false
            } else {
                try_qr(&mut prof, &mut u, &mut note, &mut vlogs)
            }
        }
        "dev" => {
            if !can_dev {
                if verbose {
                    vlogs.push("Tuya Developer keys missing. Open [Cloud / QR Setup] first.".to_string());
                }
                false
            } else {
                try_dev(&mut prof, &mut u, &mut note, &mut vlogs)
            }
        }
        "lan" => {
            if !can_lan {
                if verbose {
                    vlogs.push("LAN specs sync requires Device ID and 16-char Local Key.".to_string());
                }
                false
            } else {
                try_lan(&mut prof, &mut u, &mut note, &mut vlogs, true)
            }
        }
        "ble" => {
            if !can_ble {
                if verbose {
                    vlogs.push("BLE specs sync requires BLE MAC (in [Pair / BLE]), Device ID and Local Key.".to_string());
                }
                false
            } else {
                try_ble(&mut prof, &mut u, &mut note, &mut vlogs, true)
            }
        }
        _ => {
            if !can_qr && !can_dev && !can_lan && !can_ble {
                if verbose {
                    vlogs.push("Configure Device ID + Local Key (or [Cloud / QR Setup]) before syncing specs.".to_string());
                }
                false
            } else {
                (can_qr && try_qr(&mut prof, &mut u, &mut note, &mut vlogs))
                    || (can_dev && {
                        if verbose && can_qr {
                            vlogs.push("[Sync Auto] Cloud QR unavailable; trying Tuya Developer OpenAPI...".to_string());
                        }
                        try_dev(&mut prof, &mut u, &mut note, &mut vlogs)
                    })
                    || (can_lan && {
                        if verbose && (can_qr || can_dev) {
                            vlogs.push("[Sync Auto] Cloud unavailable; falling back to LAN specs inference...".to_string());
                        }
                        try_lan(&mut prof, &mut u, &mut note, &mut vlogs, false)
                    })
                    || (can_ble && {
                        if verbose {
                            vlogs.push(format!("[Sync Auto] Falling back to BLE specs inference ({})...", bcfg.ble_mac));
                        }
                        try_ble(&mut prof, &mut u, &mut note, &mut vlogs, false)
                    })
            }
        }
    };

    if !ok {
        u.set_online = Some(false);
        if note.is_empty() {
            note = "No configured transport available".to_string();
        }
    }

    SingleSyncResult {
        ok,
        outcome: u,
        note,
        verbose_logs: vlogs,
    }
}

/// Unified single-bulb & selected-group structural `DeviceProfile` synchronization.
pub(super) fn dispatch_sync_specs(cfg: AppConfig, group_indices: Option<Vec<usize>>) {
    let mode = cfg.sync_transport.clone();
    let label = if let Some(ref idxs) = group_indices {
        format!(
            "Sync specs for {} selected bulb(s) (Sync: {})",
            idxs.len(),
            mode.to_ascii_uppercase()
        )
    } else {
        match mode.as_str() {
            "qr" => "Sync bulb specs / DeviceProfile via Cloud QR Session".to_string(),
            "dev" => "Sync bulb specs / DeviceProfile via Tuya Developer OpenAPI".to_string(),
            "lan" => "Sync bulb specs / DeviceProfile via LAN".to_string(),
            "ble" => "Sync bulb specs / DeviceProfile via Bluetooth LE".to_string(),
            _ => "Sync bulb specs / DeviceProfile (Auto: Cloud QR -> Tuya Dev -> LAN -> BLE)".to_string(),
        }
    };

    spawn_worker(&label, move || {
        let mut out = WorkOutcome::log_only(Vec::new());
        let shared_qr = Mutex::new(QrSession::from_config(&cfg));

        if let Some(ref target_indices) = group_indices {
            let mut ok_cnt = 0usize;
            let total = target_indices.len();
            for &idx in target_indices {
                let Some(bcfg) = cfg.config_for_bulb_index(idx) else { continue };
                let saved_b = cfg.bulbs.get(idx);
                let saved_wmac = saved_b.map(|b| b.wifi_mac.as_str()).unwrap_or("");
                let pref_port = saved_b.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
                let res = sync_one_bulb_specs(&bcfg, idx, saved_wmac, pref_port, &mode, &shared_qr, false);
                if res.ok {
                    ok_cnt += 1;
                }
                out.logs.push(format!("  [{}. {}] {}", idx + 1, bcfg.device_name, res.note));
                out.per_bulb_updates.push(res.outcome);
            }
            out.logs.push(format!("Group Specs Sync complete: {ok_cnt}/{total} bulb(s) synced."));
        } else {
            let active_b = cfg.bulbs.get(cfg.active_bulb_index);
            let saved_wmac = active_b.map(|b| b.wifi_mac.as_str()).unwrap_or("");
            let pref_port = active_b.map(|b| b.lan_port).unwrap_or_else(default_lan_port);
            let res = sync_one_bulb_specs(
                &cfg,
                cfg.active_bulb_index,
                saved_wmac,
                pref_port,
                &mode,
                &shared_qr,
                true,
            );
            out.logs.extend(res.verbose_logs);
            out.set_ip = res.outcome.set_ip;
            out.set_lan_port = res.outcome.set_lan_port;
            out.set_wifi_mac = res.outcome.set_wifi_mac;
            out.set_proto = res.outcome.set_proto;
            out.set_profile = res.outcome.set_profile;
            out.set_online = res.outcome.set_online;
            out.new_dps = res.outcome.new_dps;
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
