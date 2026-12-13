use super::*;

// =========================================================================
// SILENT BACKGROUND LIVE SYNC (Phone Tuya App / Alexa / Wall Switch -> PC)
//
// Decoupled dual-thread architecture with ZERO UI blocking (`st.busy` untouched):
//   Thread 1 — Fast LAN Push Watcher (50ms non-blocking peek, ZERO blocking I/O):
//      Exclusively peeks already-open pooled LAN TCP sockets via `try_lock`.
//      Delivers unsolicited `CMD_STATUS` (`0x08`) pushes in <= 50ms (~25ms avg)
//      — never delayed by offline bulbs, TCP timeouts, or Cloud HTTP requests!
//      If a single-socket bulb closes our TCP 6668 socket when the phone connects
//      locally, signals Thread 2 for an immediate 350ms handoff reconnect.
//   Thread 2 — Reconciler & Adaptive Cloud Sync:
//      Establishes/maintains LAN TCP 6668 push sessions (`CMD_HEARTBEAT 0x09`)
//      and runs adaptive Cloud sync for Cloud-only / fallback bulbs:
//        - Foreground window / open Tray Flyout: 2s
//        - Visible in background:                5s
//        - Minimized to System Tray:            25s
//   BLE is NEVER auto-polled in the background (avoids Bluetooth radio contention).
// =========================================================================

pub(super) static G_LIVE_SYNC_USER_BUSY: AtomicBool = AtomicBool::new(false);
static G_LIVE_SYNC_STOP: AtomicBool = AtomicBool::new(false);
static G_LIVE_SYNC_RUNNING: AtomicBool = AtomicBool::new(false);
static G_CLOUD_PUSH_DEMAND: AtomicBool = AtomicBool::new(false);
static G_PREV_UI_FOREGROUND: AtomicBool = AtomicBool::new(false);
static G_LIVE_SYNC_LAST_USER_CMD_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn live_sync_monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub(super) fn live_sync_mark_user_command_done() {
    G_LIVE_SYNC_LAST_USER_CMD_MS.store(live_sync_monotonic_ms(), Ordering::Release);
}

#[derive(Clone)]
struct LiveSyncBulbTarget {
    bulb_index: usize,
    lan_addr: String,
    device_id: String,
    local_key: String,
    protocol_version: String,
    profile: DeviceProfile,
}

#[derive(Clone, Default)]
struct LiveSyncSnapshot {
    enabled: bool,
    global_via: String,
    ui_visible: bool,
    ui_foreground: bool,
    bulbs: Vec<LiveSyncBulbTarget>,
    cloud_region: String,
    cloud_access_id: String,
    cloud_access_secret: String,
    cloud_sse_url: String,
    qr_session: Option<QrSession>,
}

#[derive(Clone)]
pub(super) struct LiveSyncUpdate {
    pub bulb_index: usize,
    pub device_id: String,
    pub source: &'static str,
    pub dps: Option<Map<String, Value>>,
    pub online: Option<bool>,
    pub proto_ver: Option<String>,
    pub refreshed_qr: Option<QrSession>,
}

static LIVE_SYNC_SNAP: OnceLock<Mutex<LiveSyncSnapshot>> = OnceLock::new();
static LIVE_SYNC_OUT: OnceLock<Mutex<VecDeque<LiveSyncUpdate>>> = OnceLock::new();
static FAST_RECONNECT_DUE: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

fn live_sync_snap() -> &'static Mutex<LiveSyncSnapshot> {
    LIVE_SYNC_SNAP.get_or_init(|| Mutex::new(LiveSyncSnapshot::default()))
}

fn live_sync_out() -> &'static Mutex<VecDeque<LiveSyncUpdate>> {
    LIVE_SYNC_OUT.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn fast_reconnect_due() -> &'static Mutex<HashMap<String, Instant>> {
    FAST_RECONNECT_DUE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveRoute {
    LanWithCloudFallback,
    LanOnly,
    CloudQr,
    CloudDev,
    CloudAuto,
    None,
}

fn effective_live_sync_route(
    via: &str,
    can_lan: bool,
    can_qr: bool,
    can_dev: bool,
) -> LiveRoute {
    match via {
        "ble" => LiveRoute::None,
        "lan" => {
            if can_lan {
                LiveRoute::LanOnly
            } else {
                LiveRoute::None
            }
        }
        "qr" => {
            if can_qr {
                LiveRoute::CloudQr
            } else {
                LiveRoute::None
            }
        }
        "dev" => {
            if can_dev {
                LiveRoute::CloudDev
            } else {
                LiveRoute::None
            }
        }
        _ => {
            if can_lan {
                if can_qr || can_dev {
                    LiveRoute::LanWithCloudFallback
                } else {
                    LiveRoute::LanOnly
                }
            } else if can_qr || can_dev {
                LiveRoute::CloudAuto
            } else {
                LiveRoute::None
            }
        }
    }
}

#[cfg(test)]
fn adaptive_cloud_poll_interval(ui_visible: bool, ui_foreground: bool) -> Duration {
    crate::cloud_push::compute_harmonic_cloud_interval(u64::MAX, ui_visible, ui_foreground, false)
}

/// Refreshes the snapshot consumed by the background Live Sync threads.
/// Safe to call from the UI thread on config, view, focus, or visibility changes.
pub(super) unsafe fn sync_live_sync_snapshot(main_hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) {
        return;
    }
    let main_vis = !main_hwnd.is_null()
        && IsWindow(main_hwnd) != 0
        && IsWindowVisible(main_hwnd) != 0
        && IsIconic(main_hwnd) == 0;
    let fly_hw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
    let fly_vis = !fly_hw.is_null() && IsWindow(fly_hw) != 0 && IsWindowVisible(fly_hw) != 0;
    let ui_visible = main_vis || fly_vis;
    let fg = GetForegroundWindow();
    let ui_foreground = fly_vis || (!fg.is_null() && (fg == main_hwnd || fg == fly_hw));

    let snap_opt = UI.with(|cell| {
        let g = cell.try_borrow().ok()?;
        let st = g.as_ref()?;
        let bulbs: Vec<LiveSyncBulbTarget> = st
            .cfg
            .bulbs
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.device_id.trim().is_empty())
            .map(|(idx, b)| {
                let lan_addr = if b.lan_port != 0 && b.lan_port != default_lan_port() && !b.ip.trim().is_empty() {
                    format_ip_port(&b.ip, b.lan_port)
                } else {
                    b.ip.trim().to_string()
                };
                LiveSyncBulbTarget {
                    bulb_index: idx,
                    lan_addr,
                    device_id: b.device_id.trim().to_string(),
                    local_key: b.local_key.clone(),
                    protocol_version: b.protocol_version.clone(),
                    profile: b.profile.clone(),
                }
            })
            .collect();
        Some(LiveSyncSnapshot {
            enabled: st.cfg.live_sync,
            global_via: st.cfg.transport.clone(),
            ui_visible,
            ui_foreground,
            bulbs,
            cloud_region: st.cfg.cloud_region.clone(),
            cloud_access_id: st.cfg.cloud_access_id.clone(),
            cloud_access_secret: st.cfg.cloud_access_secret.clone(),
            cloud_sse_url: st.cfg.cloud_sse_url.clone(),
            qr_session: QrSession::from_config(&st.cfg),
        })
    });

    let became_foreground = ui_foreground && !G_PREV_UI_FOREGROUND.swap(ui_foreground, Ordering::AcqRel);
    if let Some(snap) = snap_opt {
        let mut via_changed = false;
        if let Ok(mut g) = live_sync_snap().lock() {
            via_changed = g.global_via != snap.global_via || g.enabled != snap.enabled;
            *g = snap;
        }
        if became_foreground || via_changed {
            crate::cloud_push::excite_cloud_pulse(if became_foreground {
                "UI focus"
            } else {
                "Via/Sync changed"
            });
        }
    }
}

struct BulbPollTracker {
    last_lan_keepalive: Option<Instant>,
    last_lan_full_query: Option<Instant>,
    last_cloud_poll: Option<Instant>,
    last_shadow_ts_ms: Option<u64>,
    fail_streak: u32,
}

impl BulbPollTracker {
    fn new() -> Self {
        Self {
            last_lan_keepalive: None,
            last_lan_full_query: None,
            last_cloud_poll: None,
            last_shadow_ts_ms: None,
            fail_streak: 0,
        }
    }
}

fn push_live_update(main_hwnd_raw: usize, upd: LiveSyncUpdate) {
    {
        let mut q = live_sync_out().lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= 64 {
            q.pop_front();
        }
        q.push_back(upd);
    }
    let hw = main_hwnd_raw as HWND;
    if !hw.is_null() {
        unsafe {
            let _ = PostMessageW(hw, WM_APP_LIVE_SYNC, 0, 0);
        }
    }
}

/// Thread 1: Ultra-fast 50ms non-blocking LAN push watcher.
/// Performs ZERO blocking I/O and ZERO network sends — only peeks local OS TCP buffers!
fn run_lan_push_fast_loop(hwnd_raw: usize) {
    while !G_LIVE_SYNC_STOP.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(50));
        if G_LIVE_SYNC_STOP.load(Ordering::Acquire) || G_LIVE_SYNC_USER_BUSY.load(Ordering::Acquire) {
            continue;
        }
        let snap = live_sync_snap()
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        if !snap.enabled || snap.bulbs.is_empty() {
            continue;
        }
        let via = snap.global_via.as_str();
        if via != "auto" && via != "lan" {
            continue;
        }
        for b in &snap.bulbs {
            if G_LIVE_SYNC_STOP.load(Ordering::Acquire) || G_LIVE_SYNC_USER_BUSY.load(Ordering::Acquire) {
                break;
            }
            if b.lan_addr.is_empty() || b.local_key.len() != 16 {
                continue;
            }
            if let Some(peek_res) =
                tuya_lan::try_peek_pooled_push(&b.lan_addr, &b.device_id, &b.local_key)
            {
                match peek_res {
                    Ok(Some((dps, ver))) => {
                        // Cross-Transport LAN Whisper: immediately wake Cloud reconciler for any
                        // cloud-only bulbs in the same home/room (e.g. multi-bulb scene trigger)!
                        crate::cloud_push::excite_cloud_pulse("LAN push whisper");
                        push_live_update(
                            hwnd_raw,
                            LiveSyncUpdate {
                                bulb_index: b.bulb_index,
                                device_id: b.device_id.clone(),
                                source: "LAN push",
                                dps: Some(dps),
                                online: Some(true),
                                proto_ver: Some(ver),
                                refreshed_qr: None,
                            },
                        );
                    }
                    Ok(None) => {}
                    Err(_) => {
                        // Peer closed TCP 6668 (often because the phone Tuya app briefly took the
                        // single local TCP slot!): request a fast 350ms handoff reconnect!
                        let tkey = b.device_id.to_ascii_lowercase();
                        if let Ok(mut due) = fast_reconnect_due().lock() {
                            due.entry(tkey)
                                .or_insert_with(|| Instant::now() + Duration::from_millis(350));
                        }
                    }
                }
            }
        }
    }
}

/// Thread 2: LAN session keep-alive/reconnect + adaptive Cloud sync reconciler.
fn run_reconciler_loop(hwnd_raw: usize) {
    // Brief 600ms startup grace so initial startup Read State begins cleanly first.
    for _ in 0..4 {
        if G_LIVE_SYNC_STOP.load(Ordering::Acquire) {
            G_LIVE_SYNC_RUNNING.store(false, Ordering::Release);
            return;
        }
        thread::sleep(Duration::from_millis(150));
    }

    let mut trackers: HashMap<String, BulbPollTracker> = HashMap::new();
    let mut local_qr: Option<QrSession> = None;

    while !G_LIVE_SYNC_STOP.load(Ordering::Acquire) {
        let _woken = crate::cloud_push::wait_for_pulse_or_timeout(
            Duration::from_millis(150),
            &G_LIVE_SYNC_STOP,
        );
        if G_LIVE_SYNC_STOP.load(Ordering::Acquire) {
            break;
        }
        if G_LIVE_SYNC_USER_BUSY.load(Ordering::Acquire) {
            continue;
        }

        let snap = live_sync_snap()
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        if !snap.enabled || snap.bulbs.is_empty() {
            G_CLOUD_PUSH_DEMAND.store(false, Ordering::Release);
            continue;
        }

        match (&local_qr, &snap.qr_session) {
            (None, Some(s)) => local_qr = Some(s.clone()),
            (Some(cur), Some(fresh))
                if cur.client_id != fresh.client_id
                    || cur.uid != fresh.uid
                    || fresh.expire_ms > cur.expire_ms =>
            {
                local_qr = Some(fresh.clone());
            }
            (_, None) => local_qr = None,
            _ => {}
        }

        let now = Instant::now();
        let lan_hb_interval = Duration::from_secs(if snap.ui_visible { 8 } else { 16 });
        let lan_query_interval = Duration::from_secs(if snap.ui_visible { 25 } else { 60 });
        let cloud_interval = crate::cloud_push::current_harmonic_cloud_interval(snap.ui_visible, snap.ui_foreground);
        let user_cmd_cooldown_active = {
            let last = G_LIVE_SYNC_LAST_USER_CMD_MS.load(Ordering::Acquire);
            last > 0 && live_sync_monotonic_ms().saturating_sub(last) < 2200
        };

        let can_dev_global = !snap.cloud_access_id.trim().is_empty()
            && !snap.cloud_access_secret.trim().is_empty();
        let can_qr_global = local_qr.is_some();
        let mut due_cloud_bulbs: Vec<(LiveSyncBulbTarget, LiveRoute)> = Vec::new();
        let mut any_cloud_demand = false;

        for b in &snap.bulbs {
            if G_LIVE_SYNC_STOP.load(Ordering::Acquire) || G_LIVE_SYNC_USER_BUSY.load(Ordering::Acquire) {
                break;
            }
            let tkey = b.device_id.to_ascii_lowercase();
            let tr = trackers.entry(tkey.clone()).or_insert_with(BulbPollTracker::new);
            let can_lan = !b.lan_addr.is_empty() && b.local_key.len() == 16;
            let route = effective_live_sync_route(
                snap.global_via.as_str(),
                can_lan,
                can_qr_global,
                can_dev_global,
            );
            if route == LiveRoute::None {
                continue;
            }

            // =================================================================
            // TIER 1: LAN KEEP-ALIVE, FAST HANDOFF RECONNECT & RECONCILIATION
            // =================================================================
            if matches!(route, LiveRoute::LanOnly | LiveRoute::LanWithCloudFallback) {
                let fast_handoff_due = fast_reconnect_due()
                    .lock()
                    .ok()
                    .is_some_and(|m| m.get(&tkey).is_some_and(|&t| now >= t));
                let has_conn = tuya_lan::has_pooled_lan_conn(&b.lan_addr, &b.device_id, &b.local_key);
                let backoff_secs = match tr.fail_streak {
                    0 => 0,
                    1 => 1,
                    2 => 3,
                    3 => 8,
                    _ => 20,
                };
                let due_hb = tr
                    .last_lan_keepalive
                    .map(|t| now.duration_since(t) >= lan_hb_interval.max(Duration::from_secs(backoff_secs)))
                    .unwrap_or(true);
                let due_full_q = tr
                    .last_lan_full_query
                    .map(|t| now.duration_since(t) >= lan_query_interval)
                    .unwrap_or(true);

                let should_lan_tick = if fast_handoff_due && !has_conn {
                    true
                } else if has_conn {
                    due_hb || due_full_q
                } else if tr.fail_streak == 0 {
                    tr.last_lan_keepalive.is_none() || due_hb
                } else {
                    tr.last_lan_keepalive
                        .map(|t| now.duration_since(t) >= Duration::from_secs(backoff_secs))
                        .unwrap_or(true)
                };

                if should_lan_tick {
                    if let Ok(mut m) = fast_reconnect_due().lock() {
                        m.remove(&tkey);
                    }
                    tr.last_lan_keepalive = Some(now);
                    let force_q = !has_conn || due_full_q || fast_handoff_due;
                    if let Some(res) = tuya_lan::try_live_sync_lan_bulb(
                        &b.lan_addr,
                        &b.device_id,
                        &b.local_key,
                        &b.protocol_version,
                        force_q,
                    ) {
                        match res {
                            Ok(Some((dps, ver))) => {
                                tr.fail_streak = 0;
                                if force_q {
                                    tr.last_lan_full_query = Some(now);
                                }
                                push_live_update(
                                    hwnd_raw,
                                    LiveSyncUpdate {
                                        bulb_index: b.bulb_index,
                                        device_id: b.device_id.clone(),
                                        source: if fast_handoff_due {
                                            "LAN sync"
                                        } else if force_q {
                                            "LAN"
                                        } else {
                                            "LAN push"
                                        },
                                        dps: Some(dps),
                                        online: Some(true),
                                        proto_ver: Some(ver),
                                        refreshed_qr: None,
                                    },
                                );
                                continue;
                            }
                            Ok(None) => {
                                tr.fail_streak = 0;
                                continue;
                            }
                            Err(_) => {
                                tr.fail_streak = tr.fail_streak.saturating_add(1);
                                if route == LiveRoute::LanOnly && tr.fail_streak >= 3 {
                                    push_live_update(
                                        hwnd_raw,
                                        LiveSyncUpdate {
                                            bulb_index: b.bulb_index,
                                            device_id: b.device_id.clone(),
                                            source: "LAN",
                                            dps: None,
                                            online: Some(false),
                                            proto_ver: None,
                                            refreshed_qr: None,
                                        },
                                    );
                                }
                            }
                        }
                    }
                } else {
                    continue;
                }
            }

            // Collect bulbs due for Tier 2 Batch Cloud sync (QR Sharing / OpenAPI v2.0)
            let allow_cloud = matches!(
                route,
                LiveRoute::CloudQr | LiveRoute::CloudDev | LiveRoute::CloudAuto
            ) || (route == LiveRoute::LanWithCloudFallback && tr.fail_streak > 0);
            if allow_cloud {
                any_cloud_demand = true;
            }
            if !allow_cloud || user_cmd_cooldown_active {
                continue;
            }
            let cloud_backoff = match tr.fail_streak {
                0 => cloud_interval,
                1 => cloud_interval.max(Duration::from_secs(6)),
                2 => Duration::from_secs(15),
                _ => Duration::from_secs(35),
            };
            let due_cloud = tr
                .last_cloud_poll
                .map(|t| now.duration_since(t) >= cloud_backoff)
                .unwrap_or(true);
            if due_cloud {
                tr.last_cloud_poll = Some(now);
                due_cloud_bulbs.push((b.clone(), route));
            }
        }
        G_CLOUD_PUSH_DEMAND.store(any_cloud_demand, Ordering::Release);
        if any_cloud_demand && !crate::cloud_push::is_push_stream_live() {
            let cur = crate::cloud_push::cloud_pulse_snapshot();
            if cur.mode_label.starts_with("LAN") {
                crate::cloud_push::set_push_state(
                    crate::cloud_push::PUSH_STATE_FALLBACK_BURST,
                    "HTTP/2 Harmonic Burst-Decay active (400ms burst -> 3s/6s/30s idle)",
                );
            }
        } else if !any_cloud_demand && !crate::cloud_push::is_push_stream_live() {
            crate::cloud_push::set_push_state(
                crate::cloud_push::PUSH_STATE_INACTIVE,
                "All bulbs synced locally via LAN (<50ms)",
            );
        }

        // =================================================================
        // TIER 2: BATCH ADAPTIVE CLOUD LIVE SYNC (1 HTTP CALL PER CLOUD!)
        // =================================================================
        if !due_cloud_bulbs.is_empty()
            && !G_LIVE_SYNC_STOP.load(Ordering::Acquire)
            && !G_LIVE_SYNC_USER_BUSY.load(Ordering::Acquire)
        {
            let mut synced_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

            // 2A. Cloud QR batch (`/v1.0/m/life/ha/devices/detail?devIds=...`, 1 HTTP call for up to 20 bulbs!)
            let qr_eligible: Vec<&LiveSyncBulbTarget> = due_cloud_bulbs
                .iter()
                .filter(|(_, r)| {
                    matches!(
                        r,
                        LiveRoute::CloudQr | LiveRoute::CloudAuto | LiveRoute::LanWithCloudFallback
                    )
                })
                .map(|(b, _)| b)
                .collect();
            if !qr_eligible.is_empty() {
                if let Some(ref mut sess) = local_qr {
                    let prev_exp = sess.expire_ms;
                    let req_targets: Vec<(String, DeviceProfile)> = qr_eligible
                        .iter()
                        .map(|b| (b.device_id.clone(), b.profile.clone()))
                        .collect();
                    match tuya_sharing::query_qr_cloud_batch_status(sess, &req_targets) {
                        Ok(mut batch) => {
                            clear_qr_session_expired();
                            let mut refreshed = if sess.expire_ms != prev_exp {
                                Some(sess.clone())
                            } else {
                                None
                            };
                            for b in &qr_eligible {
                                let key_low = b.device_id.to_ascii_lowercase();
                                if let Some((dps, online)) = batch.remove(&key_low) {
                                    if let Some(tr) = trackers.get_mut(&key_low) {
                                        tr.fail_streak = 0;
                                    }
                                    synced_ids.insert(key_low);
                                    push_live_update(
                                        hwnd_raw,
                                        LiveSyncUpdate {
                                            bulb_index: b.bulb_index,
                                            device_id: b.device_id.clone(),
                                            source: "Cloud QR",
                                            dps: Some(dps),
                                            online: Some(online),
                                            proto_ver: None,
                                            refreshed_qr: refreshed.take(),
                                        },
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            if tuya_sharing::is_token_expired_error(&e) {
                                mark_qr_session_expired(false);
                            }
                        }
                    }
                }
            }

            // 2B. Tuya Developer OpenAPI v2.0 batch (`/v2.0/cloud/thing/batch` for 2+ bulbs, direct shadow for 1 bulb)
            let dev_eligible: Vec<&LiveSyncBulbTarget> = if can_dev_global {
                due_cloud_bulbs
                    .iter()
                    .filter(|(b, r)| {
                        !synced_ids.contains(&b.device_id.to_ascii_lowercase())
                            && matches!(
                                r,
                                LiveRoute::CloudDev | LiveRoute::CloudAuto | LiveRoute::LanWithCloudFallback
                            )
                    })
                    .map(|(b, _)| b)
                    .collect()
            } else {
                Vec::new()
            };
            if dev_eligible.len() == 1 {
                let b = dev_eligible[0];
                if let Ok((dps, online)) = tuya_cloud::query_cloud_status_only(
                    &snap.cloud_region,
                    &snap.cloud_access_id,
                    &snap.cloud_access_secret,
                    &b.device_id,
                    &b.profile,
                ) {
                    let key_low = b.device_id.to_ascii_lowercase();
                    let incoming_ts = tuya_cloud::last_shadow_time_ms(&b.device_id);
                    let mut is_fresh = true;
                    if let Some(tr) = trackers.get_mut(&key_low) {
                        tr.fail_streak = 0;
                        is_fresh = crate::tuya_cloud_ext::is_shadow_update_fresh(tr.last_shadow_ts_ms, incoming_ts);
                        if is_fresh && incoming_ts.is_some() {
                            tr.last_shadow_ts_ms = incoming_ts;
                        }
                    }
                    synced_ids.insert(key_low);
                    if is_fresh {
                        push_live_update(
                            hwnd_raw,
                            LiveSyncUpdate {
                                bulb_index: b.bulb_index,
                                device_id: b.device_id.clone(),
                                source: "Tuya Dev",
                                dps: Some(dps),
                                online: Some(online),
                                proto_ver: None,
                                refreshed_qr: None,
                            },
                        );
                    }
                }
            } else if dev_eligible.len() >= 2 {
                let req_targets: Vec<(String, DeviceProfile)> = dev_eligible
                    .iter()
                    .map(|b| (b.device_id.clone(), b.profile.clone()))
                    .collect();
                if let Ok(mut batch) = tuya_cloud::query_cloud_batch_status(
                    &snap.cloud_region,
                    &snap.cloud_access_id,
                    &snap.cloud_access_secret,
                    &req_targets,
                ) {
                    for b in &dev_eligible {
                        let key_low = b.device_id.to_ascii_lowercase();
                        if let Some((dps, online)) = batch.remove(&key_low) {
                            let incoming_ts = tuya_cloud::last_shadow_time_ms(&b.device_id);
                            let mut is_fresh = true;
                            if let Some(tr) = trackers.get_mut(&key_low) {
                                tr.fail_streak = 0;
                                is_fresh = crate::tuya_cloud_ext::is_shadow_update_fresh(tr.last_shadow_ts_ms, incoming_ts);
                                if is_fresh && incoming_ts.is_some() {
                                    tr.last_shadow_ts_ms = incoming_ts;
                                }
                            }
                            synced_ids.insert(key_low);
                            if is_fresh {
                                push_live_update(
                                    hwnd_raw,
                                    LiveSyncUpdate {
                                        bulb_index: b.bulb_index,
                                        device_id: b.device_id.clone(),
                                        source: "Tuya Dev",
                                        dps: Some(dps),
                                        online: Some(online),
                                        proto_ver: None,
                                        refreshed_qr: None,
                                    },
                                );
                            }
                        }
                    }
                }
            }

            // 2C. Record consecutive failures for any due Cloud bulb that was not synced
            for (b, route) in &due_cloud_bulbs {
                let key_low = b.device_id.to_ascii_lowercase();
                if !synced_ids.contains(&key_low) {
                    if let Some(tr) = trackers.get_mut(&key_low) {
                        tr.fail_streak = tr.fail_streak.saturating_add(1);
                        if tr.fail_streak >= 3 && *route == LiveRoute::LanWithCloudFallback {
                            push_live_update(
                                hwnd_raw,
                                LiveSyncUpdate {
                                    bulb_index: b.bulb_index,
                                    device_id: b.device_id.clone(),
                                    source: "Auto",
                                    dps: None,
                                    online: Some(false),
                                    proto_ver: None,
                                    refreshed_qr: None,
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    G_LIVE_SYNC_RUNNING.store(false, Ordering::Release);
}

/// Thread 3: On-Demand Zero-Crate Real-Time Cloud Push Stream (native Windows DLLs only).
/// Activates ONLY when `Live Sync` is enabled AND at least one bulb needs Cloud sync:
///   - Priority 1: Open HTTP/2 SSE stream (`cloud_sse_url` on port 443 with `Last-Event-ID`).
///   - Priority 2: Cloud QR Instant Push (`POST /v1.0/m/life/ha/access/config` + native Windows
///     `secur32.dll` Schannel TLS 1.3/1.2 — ~100–250 ms real-time push on 100% of free Smart Life accounts!).
///   - Priority 3: Tuya Developer Pulsar WebSocket (`wss://mqe.<region>:8285`, native `winhttp.dll`).
///
/// If all push channels are unavailable or firewalled, backs off silently while Tier 2
/// HTTP Harmonic Burst-Decay keeps Cloud sync ultra-responsive on port 443!
fn run_cloud_push_loop(hwnd_raw: usize) {
    let mut backoff_secs: u64 = 3;
    let mut last_sse_event_id: Option<String> = None;
    let mut local_qr: Option<QrSession> = None;

    while !G_LIVE_SYNC_STOP.load(Ordering::Acquire) {
        let snap = live_sync_snap()
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        match (&local_qr, &snap.qr_session) {
            (None, Some(s)) => local_qr = Some(s.clone()),
            (Some(cur), Some(fresh))
                if cur.client_id != fresh.client_id
                    || cur.uid != fresh.uid
                    || fresh.expire_ms > cur.expire_ms =>
            {
                local_qr = Some(fresh.clone());
            }
            (_, None) => local_qr = None,
            _ => {}
        }

        let wants_push = snap.enabled
            && !snap.bulbs.is_empty()
            && G_CLOUD_PUSH_DEMAND.load(Ordering::Acquire);
        let has_sse = !snap.cloud_sse_url.trim().is_empty();
        let has_qr = local_qr.is_some() && matches!(snap.global_via.as_str(), "qr" | "auto");
        let has_dev = !snap.cloud_access_id.trim().is_empty()
            && !snap.cloud_access_secret.trim().is_empty()
            && matches!(snap.global_via.as_str(), "dev" | "auto");

        if !wants_push || (!has_sse && !has_qr && !has_dev) {
            let _ = crate::cloud_push::wait_for_pulse_or_timeout(
                Duration::from_millis(800),
                &G_LIVE_SYNC_STOP,
            );
            continue;
        }

        let mut profiles: HashMap<String, DeviceProfile> = HashMap::new();
        let mut idx_by_dev: HashMap<String, usize> = HashMap::new();
        for b in &snap.bulbs {
            let k = b.device_id.to_ascii_lowercase();
            profiles.insert(k.clone(), b.profile.clone());
            idx_by_dev.insert(k, b.bulb_index);
        }

        let emit = |ev: crate::cloud_push::CloudPushEvent| {
            let k = ev.device_id.to_ascii_lowercase();
            if let Some(&bulb_index) = idx_by_dev.get(&k) {
                push_live_update(
                    hwnd_raw,
                    LiveSyncUpdate {
                        bulb_index,
                        device_id: ev.device_id,
                        source: ev.source,
                        dps: ev.dps,
                        online: ev.online,
                        proto_ver: None,
                        refreshed_qr: None,
                    },
                );
            }
        };

        let stop_reason = if has_sse {
            crate::cloud_push::run_http2_sse_session(
                &snap.cloud_sse_url,
                &mut last_sse_event_id,
                &profiles,
                &G_LIVE_SYNC_STOP,
                emit,
            )
        } else if has_qr {
            if let Some(ref mut sess) = local_qr {
                let prev_exp = sess.expire_ms;
                let reason = crate::cloud_push::run_tuya_qr_instant_push_session(
                    sess,
                    &profiles,
                    &G_LIVE_SYNC_STOP,
                    emit,
                );
                if sess.expire_ms != prev_exp {
                    if let Some(first_b) = snap.bulbs.first() {
                        push_live_update(
                            hwnd_raw,
                            LiveSyncUpdate {
                                bulb_index: first_b.bulb_index,
                                device_id: first_b.device_id.clone(),
                                source: "Cloud QR Push",
                                dps: None,
                                online: None,
                                proto_ver: None,
                                refreshed_qr: Some(sess.clone()),
                            },
                        );
                    }
                }
                if let crate::cloud_push::PushSessionStopReason::NetworkOrFirewall(ref err_msg) = reason {
                    if tuya_sharing::is_token_expired_error(err_msg) {
                        mark_qr_session_expired(false);
                    }
                }
                reason
            } else {
                crate::cloud_push::PushSessionStopReason::StreamClosed
            }
        } else {
            crate::cloud_push::run_tuya_pulsar_ws_session(
                &snap.cloud_region,
                &snap.cloud_access_id,
                &snap.cloud_access_secret,
                &profiles,
                &G_LIVE_SYNC_STOP,
                emit,
            )
        };

        match stop_reason {
            crate::cloud_push::PushSessionStopReason::StoppedByApp => break,
            crate::cloud_push::PushSessionStopReason::AuthOrDisabled(_) => {
                // Message Service disabled on account (or auth rejected): stay quiet for 10 min
                // while Tier 2 HTTP Harmonic Burst runs smoothly on port 443.
                backoff_secs = 600;
            }
            crate::cloud_push::PushSessionStopReason::StreamClosed => {
                backoff_secs = 3;
            }
            crate::cloud_push::PushSessionStopReason::NetworkOrFirewall(_) => {
                backoff_secs = (backoff_secs.saturating_mul(2)).clamp(5, 180);
            }
        }

        let deadline = Instant::now() + Duration::from_secs(backoff_secs);
        while !G_LIVE_SYNC_STOP.load(Ordering::Acquire) && Instant::now() < deadline {
            if crate::cloud_push::wait_for_pulse_or_timeout(
                Duration::from_millis(500),
                &G_LIVE_SYNC_STOP,
            ) {
                // If the user switched Via/config, re-evaluate immediately rather than sleeping 10 min.
                let latest_via = live_sync_snap()
                    .lock()
                    .map(|g| g.global_via.clone())
                    .unwrap_or_default();
                if latest_via != snap.global_via {
                    break;
                }
            }
        }
    }
}

pub(super) unsafe fn start_live_sync_monitor(main_hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || main_hwnd.is_null() {
        return;
    }
    sync_live_sync_snapshot(main_hwnd);
    if G_LIVE_SYNC_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    G_LIVE_SYNC_STOP.store(false, Ordering::Release);
    let hwnd_raw = main_hwnd as usize;

    thread::spawn(move || run_lan_push_fast_loop(hwnd_raw));
    thread::spawn(move || run_reconciler_loop(hwnd_raw));
    thread::spawn(move || run_cloud_push_loop(hwnd_raw));
}

pub(super) fn stop_live_sync_monitor() {
    G_LIVE_SYNC_STOP.store(true, Ordering::Release);
    crate::cloud_push::excite_cloud_pulse("shutdown");
}

/// Computes a concise human-readable description ONLY when a real visible state change occurred
/// between `prev` and `next` (returns `None` when nothing changed so logs stay noise-free).
fn describe_state_transition(
    source: &str,
    bulb_name: &str,
    prev: &BulbState,
    next: &BulbState,
) -> Option<String> {
    let was_known = prev.online.is_some();
    let pwr_chg = prev.power != next.power;
    let onl_chg = prev.online != next.online;
    let mode_chg = prev.work_mode != next.work_mode;
    let br_chg = prev.brightness_pct != next.brightness_pct;
    let tp_chg = prev.temp_pct != next.temp_pct;
    let rgb_chg = prev.rgb != next.rgb;
    let tmr_chg = prev.countdown_sec != next.countdown_sec;

    if !pwr_chg && !onl_chg && !mode_chg && !br_chg && !tp_chg && !rgb_chg && !tmr_chg {
        return None;
    }
    if !was_known {
        // First silent sync after startup: update UI silently without noisy log lines.
        return None;
    }
    if next.online == Some(false) && prev.online != Some(false) {
        return Some(format!("Live Sync ({source}): '{bulb_name}' is now OFFLINE."));
    }
    if pwr_chg {
        if next.power {
            return Some(format!(
                "Live Sync ({source}): '{bulb_name}' turned ON ({} {}%).",
                next.work_mode, next.brightness_pct
            ));
        } else {
            return Some(format!("Live Sync ({source}): '{bulb_name}' turned OFF."));
        }
    }
    if next.power && (mode_chg || br_chg || tp_chg || rgb_chg) {
        if next.work_mode == "colour" {
            let (r, g, b) = next.rgb;
            return Some(format!(
                "Live Sync ({source}): '{bulb_name}' updated -> Color #{r:02X}{g:02X}{b:02X} ({}%).",
                next.brightness_pct
            ));
        }
        return Some(format!(
            "Live Sync ({source}): '{bulb_name}' updated -> {} {}% (White {}%).",
            next.work_mode, next.brightness_pct, next.temp_pct
        ));
    }
    if onl_chg && next.online == Some(true) {
        let st = if next.power { "ON" } else { "OFF" };
        return Some(format!("Live Sync ({source}): '{bulb_name}' came back ONLINE ({st})."));
    }
    if tmr_chg {
        return Some(format!(
            "Live Sync ({source}): '{bulb_name}' timer -> {}s.",
            next.countdown_sec
        ));
    }
    None
}

/// Drains queued background `LiveSyncUpdate`s on the UI thread, silently updating Tela 1, Tela 2,
/// sliders (when not being edited), System Tray tooltip, and an open Tray Quick Flyout!
pub(super) unsafe fn apply_pending_live_sync_updates(hwnd: HWND) {
    let items: Vec<LiveSyncUpdate> = {
        let mut q = live_sync_out().lock().unwrap_or_else(|e| e.into_inner());
        q.drain(..).collect()
    };
    if items.is_empty() {
        return;
    }

    let focused = GetFocus() as usize;
    let res = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if !st.cfg.live_sync || st.busy {
            return None;
        }
        let mut any_ui_change = false;
        let mut active_changed = false;
        let mut should_save_qr = false;
        let mut last_log = None;

        for upd in items {
            if let Some(ref sess) = upd.refreshed_qr {
                if st.cfg.has_qr_session() && st.cfg.qr_client_id == sess.client_id {
                    sess.save_into_config(&mut st.cfg);
                    should_save_qr = true;
                }
            }

            let idx_opt = st
                .cfg
                .bulbs
                .iter()
                .position(|b| !upd.device_id.is_empty() && b.device_id.trim().eq_ignore_ascii_case(&upd.device_id))
                .or_else(|| (upd.bulb_index < st.cfg.bulbs.len()).then_some(upd.bulb_index));
            let Some(idx) = idx_opt else {
                continue;
            };

            let prev = st.bulb_state_at(idx);
            let mut next = prev.clone();
            let (b_name, prof_clone, key, eng_key, rated_w, standby_w) = {
                let b = &st.cfg.bulbs[idx];
                (
                    b.name.clone(),
                    b.profile.clone(),
                    bulb_state_key(b, idx),
                    crate::energy::bulb_energy_key(b, idx),
                    b.rated_watts,
                    b.standby_watts,
                )
            };
            let hw_watts = upd.dps.as_ref().and_then(crate::energy::extract_hardware_power_watts);
            if let Some(ref dps) = upd.dps {
                next.update_from_dps_with_profile(dps, &prof_clone);
            }
            if let Some(onl) = upd.online {
                next.online = Some(onl);
                if !onl {
                    next.power = false;
                }
            }
            if st.cfg.energy_monitoring {
                let _ = crate::energy::energy_record_live_sample(
                    &eng_key,
                    next.online,
                    next.power,
                    &next.work_mode,
                    next.brightness_pct,
                    next.rgb,
                    next.scene_index,
                    rated_w,
                    standby_w,
                    hw_watts,
                );
            }

            let changed = prev.power != next.power
                || prev.online != next.online
                || prev.work_mode != next.work_mode
                || prev.brightness_pct != next.brightness_pct
                || prev.temp_pct != next.temp_pct
                || prev.rgb != next.rgb
                || prev.scene_index != next.scene_index
                || prev.countdown_sec != next.countdown_sec;

            if !changed {
                continue;
            }

            // OmniPulse v2 Group-Atomic HLC-LWW δ-CRDT gate: rejects stale polled Cloud echoes
            // arriving right after a local PC command (zero slider snap-back!) and updates the
            // live 32-byte Radix-16 Merkle Home Root.
            let dev_id_for_crdt = st
                .cfg
                .bulbs
                .get(idx)
                .map(|b| b.device_id.as_str())
                .unwrap_or(&upd.device_id);
            if !crate::cloud_push::omnipulse_merge_incoming_update(
                dev_id_for_crdt,
                upd.source,
                next.power,
                &next.work_mode,
                next.brightness_pct,
                next.temp_pct,
                next.rgb,
                next.scene_index,
                next.countdown_sec,
            ) {
                continue;
            }

            any_ui_change = true;
            if upd.source == "Cloud QR" || upd.source == "Tuya Dev" {
                // Excites 400ms Hyper-Pulse burst so consecutive phone/Alexa adjustments feel instant!
                crate::cloud_push::excite_cloud_pulse("Cloud delta");
            }
            if let Some(log_line) = describe_state_transition(upd.source, &b_name, &prev, &next) {
                last_log = Some(st.push_log(log_line));
            }

            st.bulb_states.insert(key, next.clone());
            if idx == st.cfg.active_bulb_index {
                st.bulb = next;
                active_changed = true;
            }
            let _ = upd.proto_ver;
        }

        if should_save_qr {
            maybe_save_config(&st.cfg);
        }

        if !any_ui_change {
            return None;
        }
        Some((
            active_changed,
            st.bulb.clone(),
            last_log,
            st.h_bright,
            st.h_temp,
            st.h_slider_bright,
            st.h_slider_temp,
            st.h_scene,
            st.h_timer,
        ))
    });

    if let Some((active_changed, bulb_snap, last_log, h_br, h_tp, h_sbr, h_stp, h_scn, h_tmr)) = res {
        if active_changed {
            if focused != h_br {
                set_edit_string(h_br, &bulb_snap.brightness_pct.to_string());
                set_slider_pos(h_sbr, bulb_snap.brightness_pct);
            }
            if focused != h_tp {
                set_edit_string(h_tp, &bulb_snap.temp_pct.to_string());
                set_slider_pos(h_stp, bulb_snap.temp_pct);
            }
            if let Some(idx) = bulb_snap.scene_index {
                SendMessageW(h_scn as HWND, CB_SETCURSEL, idx, 0);
            }
            if focused != h_tmr {
                let mins = bulb_snap.countdown_sec.div_ceil(60);
                set_edit_string(h_tmr, &mins.to_string());
            }
        }
        if let Some((hl, txt)) = last_log {
            sync_log_control(hl, &txt);
        }
        apply_view_visibility(hwnd);
        tray_sync_from_state(hwnd);
        let ct_hw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
        if !ct_hw.is_null() && IsWindow(ct_hw) != 0 {
            InvalidateRect(ct_hw, ptr::null(), 0);
        }
    }
}

#[cfg(test)]
mod live_sync_tests {
    use super::*;

    #[test]
    fn test_effective_live_sync_route_matrix_and_adaptive_cloud_cadence() {
        assert_eq!(effective_live_sync_route("ble", true, true, true), LiveRoute::None);
        assert_eq!(effective_live_sync_route("lan", true, true, true), LiveRoute::LanOnly);
        assert_eq!(effective_live_sync_route("lan", false, true, true), LiveRoute::None);
        assert_eq!(effective_live_sync_route("qr", true, true, false), LiveRoute::CloudQr);
        assert_eq!(effective_live_sync_route("dev", true, false, true), LiveRoute::CloudDev);
        assert_eq!(
            effective_live_sync_route("auto", true, true, false),
            LiveRoute::LanWithCloudFallback
        );
        assert_eq!(effective_live_sync_route("auto", true, false, false), LiveRoute::LanOnly);
        assert_eq!(effective_live_sync_route("auto", false, false, true), LiveRoute::CloudAuto);

        assert_eq!(adaptive_cloud_poll_interval(true, true), Duration::from_secs(3));
        assert_eq!(adaptive_cloud_poll_interval(true, false), Duration::from_secs(6));
        assert_eq!(adaptive_cloud_poll_interval(false, false), Duration::from_secs(30));
    }

    #[test]
    fn test_describe_state_transition_logs_only_real_changes() {
        let mut prev = BulbState::initial();
        let mut next = prev.clone();
        next.online = Some(true);
        next.power = true;
        assert!(describe_state_transition("LAN", "Lamp", &prev, &next).is_none());

        prev = next.clone();
        assert!(describe_state_transition("LAN", "Lamp", &prev, &next).is_none());

        next.power = false;
        let msg_off = describe_state_transition("LAN push", "Lamp", &prev, &next).unwrap();
        assert!(msg_off.contains("turned OFF"));
        assert!(msg_off.contains("LAN push"));

        prev = next.clone();
        next.power = true;
        next.work_mode = "colour".to_string();
        next.brightness_pct = 65;
        let msg_on = describe_state_transition("Cloud QR", "Lamp", &prev, &next).unwrap();
        assert!(msg_on.contains("turned ON"));
        assert!(msg_on.contains("colour 65%"));

        prev = next.clone();
        next.online = Some(false);
        next.power = false;
        let msg_offl = describe_state_transition("LAN", "Lamp", &prev, &next).unwrap();
        assert!(msg_offl.contains("OFFLINE"));
    }
}
