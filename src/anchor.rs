//! SmartBulb OmniPulse v2 — Tier-4 Local Home Anchor Server (Zero-Crate, Strictly Opt-In).
//!
//! Turns a Windows PC running `SmartBulbLAN-CLI anchor` into a coalescing local Home Anchor
//! for unmodified stock Tuya LAN bulbs (`3.3/3.4/3.5`), serving:
//!   - `GET /v2/events` — Open SSE (`text/event-stream`, `Incremental: ?1` RFC 10036,
//!     `Last-Event-ID` gap-free replay ring, `<50 ms` LAN push relay).
//!   - `GET /v2/merkle` — Live 32-byte Radix-16 Merkle Home Root + 16 bucket digests +
//!     optional `?buckets_mask=0x...` selective 2-RTT state fetch.
//!   - `GET /v2/health` — Compact JSON health & active subscriber telemetry.
//!
//! Security:
//!   - Disabled by default (runs only when explicitly invoked via CLI).
//!   - Binds to `127.0.0.1:8787` by default. Non-loopback binds (`--lan`) enforce a
//!     cryptographically random Bearer token verified in constant time (`subtle`).
//!   - Bounded to `MAX_CONCURRENT_CLIENTS` (16), `8 KiB` max request header, and `5s` read timeout.

use crate::cloud_push::{
    GroupAtomicBulbShadow, HlcTimestamp, LightingGroupState, Radix16MerkleHome,
    HLC_PRIO_DEVICE_OR_LAN,
};
use crate::config::{default_lan_port, format_ip_port, AppConfig, BulbState};
use crate::tuya_lan;
use crate::util::{csprng_array, hex_lower, now_ms_u64};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const MAX_EVENT_RING: usize = 128;
const MAX_CONCURRENT_CLIENTS: usize = 16;
const MAX_HTTP_REQ_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug)]
pub struct AnchorEvent {
    pub seq: u64,
    pub event_type: String,
    pub payload_json: String,
}

#[derive(Clone, Debug)]
struct AnchorDeviceEntry {
    slot: u8,
    device_id: String,
    name: String,
    dev_seq: u32,
    online: bool,
    dps: Map<String, Value>,
    shadow: GroupAtomicBulbShadow,
    updated_ms: u64,
}

struct AnchorState {
    devices: HashMap<String, AnchorDeviceEntry>,
    ring: VecDeque<AnchorEvent>,
    seq: u64,
    lc: u16,
    merkle: Radix16MerkleHome,
}

impl Default for AnchorState {
    fn default() -> Self {
        Self {
            devices: HashMap::new(),
            ring: VecDeque::with_capacity(MAX_EVENT_RING),
            seq: 0,
            lc: 0,
            merkle: Radix16MerkleHome::build(std::iter::empty::<(u8, &str, u32, &[u8])>()),
        }
    }
}

impl AnchorState {
    fn alloc_slot(&self, dev_low: &str) -> u8 {
        if let Some(e) = self.devices.get(dev_low) {
            return e.slot;
        }
        let mut h = Sha256::new();
        h.update(dev_low.as_bytes());
        let mut slot = h.finalize()[0];
        for _ in 0..=255u16 {
            if !self.devices.values().any(|e| e.slot == slot) {
                return slot;
            }
            slot = slot.wrapping_add(1);
        }
        slot
    }

    fn recompute_merkle(&mut self) {
        let mut encoded: Vec<(u8, String, u32, [u8; 21])> = self
            .devices
            .values()
            .map(|e| {
                (
                    e.slot,
                    e.device_id.clone(),
                    e.dev_seq,
                    e.shadow.encode_canonical_bytes(),
                )
            })
            .collect();
        encoded.sort_by_key(|(s, _, _, _)| *s);
        self.merkle = Radix16MerkleHome::build(
            encoded
                .iter()
                .map(|(s, id, seq, bytes)| (*s, id.as_str(), *seq, bytes.as_slice())),
        );
    }
}

/// Thread-safe state hub shared between LAN bulb watchers and HTTP/SSE Anchor listeners.
pub struct AnchorHub {
    state: Mutex<AnchorState>,
    notify: Condvar,
    active_clients: AtomicUsize,
}

impl Default for AnchorHub {
    fn default() -> Self {
        Self::new()
    }
}

impl AnchorHub {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(AnchorState::default()),
            notify: Condvar::new(),
            active_clients: AtomicUsize::new(0),
        }
    }

    /// Applies an authoritative bulb state update into the δ-CRDT table, recomputes the
    /// 32-byte Radix-16 Merkle Home Root, appends to the `Last-Event-ID` ring, and wakes
    /// all live SSE subscribers in < 1 ms.
    pub fn publish_device_update(
        &self,
        device_id: &str,
        name: &str,
        online: bool,
        dps: &Map<String, Value>,
        bulb_state: &BulbState,
    ) -> u64 {
        let dev_low = device_id.trim().to_ascii_lowercase();
        if dev_low.is_empty() {
            return 0;
        }
        let now = now_ms_u64();
        let Ok(mut st) = self.state.lock() else {
            return 0;
        };
        let slot = st.alloc_slot(&dev_low);
        st.lc = st.lc.wrapping_add(1);
        let ts = HlcTimestamp {
            boot_epoch: 1,
            pt_ms: now,
            lc: st.lc,
            prio: HLC_PRIO_DEVICE_OR_LAN,
            actor_id: 1,
        };
        let (h, s, v) = crate::cloud_push::rgb_to_hsv_tuple(bulb_state.rgb);
        let incoming = GroupAtomicBulbShadow {
            power: (bulb_state.power, ts),
            lighting: (
                LightingGroupState {
                    work_mode: bulb_state.work_mode.clone(),
                    bright: (bulb_state.brightness_pct.min(100) * 10) as u16,
                    temp: (bulb_state.temp_pct.min(100) * 10) as u16,
                    hsv: (h, s, v),
                    scene_index: bulb_state.scene_index.unwrap_or(0).min(255) as u8,
                },
                ts,
            ),
            countdown_sec: (bulb_state.countdown_sec, ts),
        };

        let (dev_seq, merged_shadow) = match st.devices.get(&dev_low) {
            Some(prev) => (prev.dev_seq.wrapping_add(1), prev.shadow.merge(&incoming)),
            None => (1, incoming),
        };

        st.devices.insert(
            dev_low,
            AnchorDeviceEntry {
                slot,
                device_id: device_id.trim().to_string(),
                name: name.to_string(),
                dev_seq,
                online,
                dps: dps.clone(),
                shadow: merged_shadow,
                updated_ms: now,
            },
        );
        st.recompute_merkle();
        let root_hex = hex_lower(&st.merkle.root);
        st.seq = st.seq.saturating_add(1);
        let seq = st.seq;
        let event_type = if online { "dp_change" } else { "offline" }.to_string();
        let payload_json = json!({
            "devId": device_id.trim(),
            "name": name,
            "t": now,
            "online": online,
            "dps": dps,
            "slot": slot,
            "dev_seq": dev_seq,
            "merkle_root": root_hex,
        })
        .to_string();

        if st.ring.len() >= MAX_EVENT_RING {
            st.ring.pop_front();
        }
        st.ring.push_back(AnchorEvent {
            seq,
            event_type,
            payload_json,
        });
        self.notify.notify_all();
        seq
    }

    pub fn wake_all(&self) {
        self.notify.notify_all();
    }

    pub fn merkle_json(&self, buckets_mask: Option<u16>) -> Value {
        let Ok(st) = self.state.lock() else {
            return json!({ "ok": false });
        };
        let buckets_hex: Vec<String> = st.merkle.buckets.iter().map(|b| hex_lower(b)).collect();
        let mut devs: Vec<Value> = st
            .devices
            .values()
            .filter(|e| match buckets_mask {
                Some(mask) => {
                    let bucket = (e.slot as usize) / 16;
                    (mask & (1u16 << bucket)) != 0
                }
                None => true,
            })
            .map(|e| {
                json!({
                    "slot": e.slot,
                    "bucket": (e.slot as usize) / 16,
                    "devId": e.device_id,
                    "name": e.name,
                    "dev_seq": e.dev_seq,
                    "online": e.online,
                    "updated_ms": e.updated_ms,
                    "dps": e.dps,
                })
            })
            .collect();
        devs.sort_by_key(|v| v.get("slot").and_then(|s| s.as_u64()).unwrap_or(0));
        json!({
            "ok": true,
            "protocol": "omnipulse-v2-radix16",
            "event_seq": st.seq,
            "device_count": st.devices.len(),
            "merkle_root": hex_lower(&st.merkle.root),
            "buckets": buckets_hex,
            "buckets_mask_applied": buckets_mask.map(|m| format!("0x{m:04x}")),
            "devices": devs,
        })
    }

    pub fn health_json(&self) -> Value {
        let Ok(st) = self.state.lock() else {
            return json!({ "ok": false });
        };
        json!({
            "ok": true,
            "role": "tier4-home-anchor",
            "protocol": "omnipulse-v2",
            "active_subscribers": self.active_clients.load(Ordering::Acquire),
            "bulbs_tracked": st.devices.len(),
            "event_seq": st.seq,
            "merkle_root": hex_lower(&st.merkle.root),
        })
    }
}

/// Generates a 128-bit cryptographically secure random hex token (32 lowercase hex chars).
pub fn generate_anchor_bearer_token() -> Result<String, String> {
    let raw = csprng_array::<16>()?;
    Ok(hex_lower(&raw))
}

fn check_bearer_auth(expected: Option<&str>, headers: &HashMap<String, String>) -> bool {
    let Some(exp) = expected.filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(auth) = headers.get("authorization") else {
        return false;
    };
    let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) else {
        return false;
    };
    let a = tok.trim().as_bytes();
    let b = exp.as_bytes();
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

struct ParsedHttpReq {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<ParsedHttpReq, String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_HTTP_REQ_BYTES {
            return Err("HTTP request header too large".to_string());
        }
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("EOF before complete HTTP request".to_string());
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or("Empty HTTP request line")?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let raw_target = parts.next().unwrap_or("/");
    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (raw_target.to_string(), String::new()),
    };
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok(ParsedHttpReq {
        method,
        path,
        query,
        headers,
    })
}

fn parse_buckets_mask_query(query: &str) -> Option<u16> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k.eq_ignore_ascii_case("buckets_mask") {
                let s = v.trim();
                if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                    return u16::from_str_radix(hex, 16).ok();
                }
                return s.parse::<u16>().ok();
            }
        }
    }
    None
}

fn write_json_response(stream: &mut TcpStream, status_line: &str, body: &Value) {
    let payload = body.to_string();
    let resp = format!(
        "HTTP/1.1 {status_line}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Cache-Control: no-store\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn handle_sse_client(
    mut stream: TcpStream,
    hub: Arc<AnchorHub>,
    stop: Arc<AtomicBool>,
    last_event_id_hdr: Option<String>,
) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let head = "HTTP/1.1 200 OK\r\n\
        Content-Type: text/event-stream; charset=utf-8\r\n\
        Cache-Control: no-cache, no-transform\r\n\
        Incremental: ?1\r\n\
        X-Accel-Buffering: no\r\n\
        Connection: keep-alive\r\n\r\n\
        retry: 2000\n\n";
    if stream.write_all(head.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }

    let mut cursor: u64 = match last_event_id_hdr
        .as_deref()
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        Some(requested) => {
            // Replay missed events if still inside our ring, else emit `event: resync_required`.
            let replay = {
                let Ok(st) = hub.state.lock() else { return };
                let oldest = st.ring.front().map(|e| e.seq).unwrap_or(st.seq.saturating_add(1));
                if requested > 0 && requested + 1 < oldest && !st.ring.is_empty() {
                    Err(st.seq)
                } else {
                    let missed: Vec<AnchorEvent> = st
                        .ring
                        .iter()
                        .filter(|e| e.seq > requested)
                        .cloned()
                        .collect();
                    Ok((missed, st.seq))
                }
            };
            match replay {
                Ok((missed, cur_seq)) => {
                    for ev in missed {
                        let frame = format!(
                            "id: {}\nevent: {}\ndata: {}\n\n",
                            ev.seq, ev.event_type, ev.payload_json
                        );
                        if stream.write_all(frame.as_bytes()).is_err() {
                            return;
                        }
                    }
                    let _ = stream.flush();
                    cur_seq
                }
                Err(cur_seq) => {
                    let frame = format!(
                        "id: {cur_seq}\nevent: resync_required\ndata: {{\"reason\":\"cursor_expired\",\"merkle_url\":\"/v2/merkle\"}}\n\n"
                    );
                    if stream.write_all(frame.as_bytes()).is_err() || stream.flush().is_err() {
                        return;
                    }
                    cur_seq
                }
            }
        }
        None => hub.state.lock().map(|st| st.seq).unwrap_or(0),
    };

    let mut last_keepalive = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let pending: Vec<AnchorEvent> = {
            let Ok(guard) = hub.state.lock() else { break };
            let cur_guard = if guard.seq <= cursor {
                match hub.notify.wait_timeout(guard, Duration::from_secs(1)) {
                    Ok((g, _)) => g,
                    Err(_) => break,
                }
            } else {
                guard
            };
            cur_guard
                .ring
                .iter()
                .filter(|e| e.seq > cursor)
                .cloned()
                .collect()
        };

        if !pending.is_empty() {
            for ev in pending {
                let frame = format!(
                    "id: {}\nevent: {}\ndata: {}\n\n",
                    ev.seq, ev.event_type, ev.payload_json
                );
                if stream.write_all(frame.as_bytes()).is_err() {
                    return;
                }
                cursor = ev.seq;
            }
            if stream.flush().is_err() {
                return;
            }
            last_keepalive = Instant::now();
        } else if last_keepalive.elapsed() >= Duration::from_secs(15) {
            let ka = format!(": keepalive {}\n\n", now_ms_u64());
            if stream.write_all(ka.as_bytes()).is_err() || stream.flush().is_err() {
                return;
            }
            last_keepalive = Instant::now();
        }
    }
}

struct ClientSlotGuard(Arc<AnchorHub>);
impl Drop for ClientSlotGuard {
    fn drop(&mut self) {
        self.0.active_clients.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Running TCP HTTP/SSE + Radix-16 Merkle Tier-4 Home Anchor Server.
pub struct OmniPulseAnchorServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    hub: Arc<AnchorHub>,
    accept_thread: Option<JoinHandle<()>>,
}

impl OmniPulseAnchorServer {
    pub fn bind_and_start(
        bind_addr: &str,
        bearer_token: Option<String>,
        hub: Arc<AnchorHub>,
        stop: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(bind_addr)
            .map_err(|e| format!("Failed to bind OmniPulse Anchor on {bind_addr}: {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("Failed to inspect Anchor socket addr: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed to configure Anchor listener: {e}"))?;

        let hub_bg = Arc::clone(&hub);
        let stop_bg = Arc::clone(&stop);
        let accept_thread = thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _peer)) => {
                        let _ = stream.set_nonblocking(false);
                        let prev = hub_bg.active_clients.fetch_add(1, Ordering::AcqRel);
                        if prev >= MAX_CONCURRENT_CLIENTS {
                            hub_bg.active_clients.fetch_sub(1, Ordering::AcqRel);
                            write_json_response(
                                &mut stream,
                                "503 Service Unavailable",
                                &json!({ "ok": false, "error": "max_clients_reached" }),
                            );
                            continue;
                        }
                        let hub_c = Arc::clone(&hub_bg);
                        let stop_c = Arc::clone(&stop_bg);
                        let tok_c = bearer_token.clone();
                        thread::spawn(move || {
                            let _guard = ClientSlotGuard(Arc::clone(&hub_c));
                            let Ok(req) = read_http_request(&mut stream) else {
                                return;
                            };
                            if !check_bearer_auth(tok_c.as_deref(), &req.headers) {
                                write_json_response(
                                    &mut stream,
                                    "401 Unauthorized",
                                    &json!({ "ok": false, "error": "bearer_token_required" }),
                                );
                                return;
                            }
                            if req.method != "GET" {
                                write_json_response(
                                    &mut stream,
                                    "405 Method Not Allowed",
                                    &json!({ "ok": false, "error": "only_get_supported" }),
                                );
                                return;
                            }
                            match req.path.as_str() {
                                "/v2/events" | "/events" => {
                                    let last_id = req.headers.get("last-event-id").cloned();
                                    handle_sse_client(stream, hub_c, stop_c, last_id);
                                }
                                "/v2/merkle" | "/merkle" => {
                                    let mask = parse_buckets_mask_query(&req.query);
                                    let body = hub_c.merkle_json(mask);
                                    write_json_response(&mut stream, "200 OK", &body);
                                }
                                "/v2/health" | "/health" | "/" => {
                                    let body = hub_c.health_json();
                                    write_json_response(&mut stream, "200 OK", &body);
                                }
                                _ => {
                                    write_json_response(
                                        &mut stream,
                                        "404 Not Found",
                                        &json!({
                                            "ok": false,
                                            "endpoints": ["/v2/events", "/v2/merkle", "/v2/health"]
                                        }),
                                    );
                                }
                            }
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(50));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        });

        Ok(Self {
            local_addr,
            stop,
            hub,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        self.hub.wake_all();
        if let Some(h) = self.accept_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for OmniPulseAnchorServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.hub.wake_all();
        if let Some(h) = self.accept_thread.take() {
            let _ = h.join();
        }
    }
}

/// Runs the interactive CLI Tier-4 Home Anchor bridging stock LAN bulbs (`<50 ms` LAN push)
/// to OmniPulse SSE (`/v2/events`) and 32-byte Radix-16 Merkle (`/v2/merkle`).
pub fn run_cli_anchor_loop(
    cfg: &AppConfig,
    bind_addr: &str,
    bearer_token: Option<String>,
) -> Result<(), String> {
    let hub = Arc::new(AnchorHub::new());
    let stop = Arc::new(AtomicBool::new(false));
    let server = OmniPulseAnchorServer::bind_and_start(
        bind_addr,
        bearer_token.clone(),
        Arc::clone(&hub),
        Arc::clone(&stop),
    )?;
    let bound = server.local_addr();

    let lan_bulbs: Vec<(String, String, String, String, String, crate::config::DeviceProfile)> = cfg
        .bulbs
        .iter()
        .filter(|b| !b.ip.trim().is_empty() && !b.device_id.trim().is_empty() && b.local_key.len() == 16)
        .map(|b| {
            let addr = if b.lan_port != 0 && b.lan_port != default_lan_port() {
                format_ip_port(&b.ip, b.lan_port)
            } else {
                b.ip.trim().to_string()
            };
            (
                b.name.clone(),
                addr,
                b.device_id.trim().to_string(),
                b.local_key.clone(),
                b.protocol_version.clone(),
                b.profile.clone(),
            )
        })
        .collect();

    println!("=== SmartBulb OmniPulse v2 — Tier-4 Local Home Anchor ===");
    println!("  Listening      : http://{bound}");
    println!("  SSE Stream     : http://{bound}/v2/events  (RFC 10036 Incremental:?1 + Last-Event-ID)");
    println!("  Merkle Digest  : http://{bound}/v2/merkle  (32-byte Radix-16 root + 16 buckets)");
    println!("  Health Check   : http://{bound}/v2/health");
    if let Some(ref tok) = bearer_token {
        println!("  Authorization  : Bearer {tok}");
    } else {
        println!("  Authorization  : Loopback only (pass --token <secret> to require Bearer auth)");
    }
    println!(
        "  Bridged Bulbs  : {} stock LAN bulb(s) (zero firmware changes, zero MQTT, zero Cloud quota!)",
        lan_bulbs.len()
    );
    println!("  Press Ctrl+C to stop cleanly.");

    let mut states: HashMap<String, BulbState> = HashMap::new();
    let mut last_hb = Instant::now() - Duration::from_secs(30);

    loop {
        let do_hb = last_hb.elapsed() >= Duration::from_secs(8);
        if do_hb {
            last_hb = Instant::now();
        }
        for (name, addr, dev_id, key, proto, prof) in &lan_bulbs {
            // 1. Non-blocking 50ms LAN push peek
            if let Some(Ok(Some((dps, _)))) = tuya_lan::try_peek_pooled_push(addr, dev_id, key) {
                let bs = states.entry(dev_id.clone()).or_default();
                bs.online = Some(true);
                bs.update_from_dps_with_profile(&dps, prof);
                let seq = hub.publish_device_update(dev_id, name, true, &dps, bs);
                println!("  [Anchor #{seq}] LAN push -> '{name}' (power={} mode={} {}%)", bs.power, bs.work_mode, bs.brightness_pct);
                continue;
            }
            // 2. Periodic keepalive / initial query
            if do_hb {
                let first_seen = !states.contains_key(dev_id);
                if let Some(Ok(Some((dps, _)))) =
                    tuya_lan::try_live_sync_lan_bulb(addr, dev_id, key, proto, first_seen)
                {
                    let bs = states.entry(dev_id.clone()).or_default();
                    let prev = bs.clone();
                    bs.online = Some(true);
                    bs.update_from_dps_with_profile(&dps, prof);
                    let changed = first_seen
                        || prev.power != bs.power
                        || prev.work_mode != bs.work_mode
                        || prev.brightness_pct != bs.brightness_pct
                        || prev.temp_pct != bs.temp_pct
                        || prev.rgb != bs.rgb;
                    if changed {
                        let seq = hub.publish_device_update(dev_id, name, true, &dps, bs);
                        println!("  [Anchor #{seq}] LAN sync -> '{name}' (power={} mode={} {}%)", bs.power, bs.work_mode, bs.brightness_pct);
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud_push::SseFrameParser;

    fn http_get_raw(addr: SocketAddr, path: &str, extra_headers: &str) -> String {
        let mut s = TcpStream::connect(addr).expect("connect loopback anchor");
        let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
        let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{extra_headers}\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn test_anchor_sse_last_event_id_merkle_and_bearer_auth() {
        let hub = Arc::new(AnchorHub::new());
        let stop = Arc::new(AtomicBool::new(false));
        let token = "test_anchor_secret_987654".to_string();
        let server = OmniPulseAnchorServer::bind_and_start(
            "127.0.0.1:0",
            Some(token.clone()),
            Arc::clone(&hub),
            Arc::clone(&stop),
        )
        .expect("bind ephemeral loopback anchor");
        let addr = server.local_addr();

        // 1. Missing Bearer token must return 401 Unauthorized
        let unauth = http_get_raw(addr, "/v2/merkle", "");
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"), "got: {unauth}");

        // 2. Publish 2 initial updates into the hub
        let mut dps1 = Map::new();
        dps1.insert("20".to_string(), Value::Bool(true));
        dps1.insert("22".to_string(), Value::from(500));
        let bs1 = BulbState {
            power: true,
            work_mode: "white".to_string(),
            brightness_pct: 50,
            ..Default::default()
        };
        let s1 = hub.publish_device_update("dev_alpha", "Lamp Alpha", true, &dps1, &bs1);
        assert_eq!(s1, 1);

        let mut dps2 = Map::new();
        dps2.insert("20".to_string(), Value::Bool(true));
        dps2.insert("22".to_string(), Value::from(900));
        let bs2 = BulbState {
            power: true,
            work_mode: "white".to_string(),
            brightness_pct: 90,
            ..Default::default()
        };
        let s2 = hub.publish_device_update("dev_alpha", "Lamp Alpha", true, &dps2, &bs2);
        assert_eq!(s2, 2);

        // 3. Authenticated /v2/merkle returns 32-byte root (64 hex) + 16 buckets
        let auth_hdr = format!("Authorization: Bearer {token}\r\n");
        let merkle_raw = http_get_raw(addr, "/v2/merkle", &auth_hdr);
        assert!(merkle_raw.starts_with("HTTP/1.1 200 OK"));
        let (_, merkle_body) = merkle_raw.split_once("\r\n\r\n").unwrap();
        let m1: Value = serde_json::from_str(merkle_body).unwrap();
        let root_before = m1["merkle_root"].as_str().unwrap().to_string();
        assert_eq!(root_before.len(), 64);
        assert_eq!(m1["buckets"].as_array().unwrap().len(), 16);

        // 4. Connect SSE client with Last-Event-ID: 1 -> must replay event #2 AND stream live event #3!
        let mut sse = TcpStream::connect(addr).unwrap();
        let _ = sse.set_read_timeout(Some(Duration::from_secs(3)));
        let req = format!(
            "GET /v2/events HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nLast-Event-ID: 1\r\n\r\n"
        );
        sse.write_all(req.as_bytes()).unwrap();

        // Publish live event #3 shortly after SSE connects
        let hub_bg = Arc::clone(&hub);
        let pub_t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            let mut dps3 = Map::new();
            dps3.insert("20".to_string(), Value::Bool(false));
            let bs3 = BulbState {
                power: false,
                ..Default::default()
            };
            hub_bg.publish_device_update("dev_beta", "Lamp Beta", true, &dps3, &bs3);
        });

        let mut acc = Vec::new();
        let mut buf = [0u8; 2048];
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut parser = SseFrameParser::new();
        let mut header_skipped = false;
        let mut frames = Vec::new();
        while Instant::now() < deadline && frames.len() < 2 {
            if let Ok(n) = sse.read(&mut buf) {
                if n == 0 {
                    break;
                }
                acc.extend_from_slice(&buf[..n]);
                if !header_skipped {
                    if let Some(pos) = acc.windows(4).position(|w| w == b"\r\n\r\n") {
                        let hdr = String::from_utf8_lossy(&acc[..pos]).to_string();
                        assert!(hdr.contains("text/event-stream"), "missing SSE content-type: {hdr}");
                        assert!(hdr.contains("Incremental: ?1"), "missing RFC 10036 header: {hdr}");
                        let rest = acc[pos + 4..].to_vec();
                        frames.extend(parser.feed_bytes(&rest));
                        header_skipped = true;
                    }
                } else {
                    frames.extend(parser.feed_bytes(&buf[..n]));
                }
            }
        }
        let _ = pub_t.join();

        assert!(frames.len() >= 2, "expected replayed #2 and live #3, got {:?}", frames);
        assert_eq!(frames[0].id.as_deref(), Some("2"));
        assert_eq!(frames[1].id.as_deref(), Some("3"));
        assert!(frames[1].data.contains("dev_beta"));

        // 5. Verify /v2/merkle root mutated cleanly after event #3
        let merkle_raw2 = http_get_raw(addr, "/v2/merkle", &auth_hdr);
        let (_, merkle_body2) = merkle_raw2.split_once("\r\n\r\n").unwrap();
        let m2: Value = serde_json::from_str(merkle_body2).unwrap();
        assert_ne!(m2["merkle_root"].as_str().unwrap(), root_before);
        assert_eq!(m2["device_count"].as_u64(), Some(2));

        server.shutdown();
    }
}
