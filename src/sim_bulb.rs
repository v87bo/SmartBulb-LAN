//! Real local virtual Tuya v3.5 Smart Bulb simulator (`127.0.0.1`, TCP + AES-128-GCM).
//!
//! Used by `SmartBulbLAN.exe --demo` and automated end-to-end tests so developers, users without
//! hardware, and AI agents can test real Tuya v3.5 handshakes, DP queries, commands, Live Sync
//! heartbeats, unsolicited external pushes, and fault injection (latency/timeout/offline/reject)
//! with ZERO disk mutation and ZERO traffic to physical bulbs.

use crate::config::{AppConfig, BulbEntry, DeviceProfile};
use crate::trace;
use crate::tuya_lan::{
    encode_6699_v35, extract_dps_from_json, read_exact_frame, CMD_CONTROL, CMD_CONTROL_NEW,
    CMD_DP_QUERY, CMD_DP_QUERY_NEW, CMD_HEARTBEAT, CMD_SESS_KEY_NEG_FINISH,
    CMD_SESS_KEY_NEG_RESP, CMD_SESS_KEY_NEG_START, CMD_STATUS,
};
use crate::util::{csprng_array, hmac_sha256};
use aes_gcm::{
    aead::{Aead, Payload},
    Aes128Gcm, KeyInit, Nonce,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use subtle::ConstantTimeEq;

/// Controllable fault-injection parameters for testing resilience deterministically.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SimFaultConfig {
    /// Artificial response latency in milliseconds (0..=5000).
    pub latency_ms: u64,
    /// When `true`, refuses/closes new connections immediately (simulating wall-switch OFF).
    pub offline: bool,
    /// When `true`, accepts connections & commands silently without replying (timeout test).
    pub drop_acks: bool,
    /// When `true`, rejects `CMD_CONTROL_NEW` with `ret_code = 1`.
    pub reject_commands: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SimBulbSnapshot {
    pub name: String,
    pub device_id: String,
    pub ip: String,
    pub port: u16,
    pub dps: Map<String, Value>,
    pub faults: SimFaultConfig,
    pub connections_served: u64,
}

struct SimBulbShared {
    name: String,
    device_id: String,
    local_key: [u8; 16],
    dps: Mutex<Map<String, Value>>,
    faults: Mutex<SimFaultConfig>,
    pending_pushes: Mutex<Vec<Map<String, Value>>>,
    connections_served: Mutex<u64>,
    stop: AtomicBool,
}

/// Handle to one running virtual Tuya v3.5 bulb on `127.0.0.1:<port>`.
pub struct SimBulb {
    port: u16,
    shared: Arc<SimBulbShared>,
}

impl SimBulb {
    /// Spawns a virtual Tuya v3.5 smart bulb bound exclusively to loopback `127.0.0.1:0`.
    pub fn spawn(
        name: impl Into<String>,
        device_id: impl Into<String>,
        local_key_str: &str,
        initial_dps: Map<String, Value>,
    ) -> Result<Self, String> {
        let key_bytes = local_key_str.as_bytes();
        if key_bytes.len() != 16 {
            return Err("SimBulb local_key must be exactly 16 ASCII bytes.".to_string());
        }
        let mut local_key = [0u8; 16];
        local_key.copy_from_slice(key_bytes);

        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind virtual bulb on 127.0.0.1:0: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read SimBulb port: {e}"))?
            .port();
        let _ = listener.set_nonblocking(true);

        let shared = Arc::new(SimBulbShared {
            name: name.into(),
            device_id: device_id.into(),
            local_key,
            dps: Mutex::new(initial_dps),
            faults: Mutex::new(SimFaultConfig::default()),
            pending_pushes: Mutex::new(Vec::new()),
            connections_served: Mutex::new(0),
            stop: AtomicBool::new(false),
        });

        let accept_shared = Arc::clone(&shared);
        thread::spawn(move || {
            while !accept_shared.stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let faults = accept_shared
                            .faults
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        if faults.offline {
                            drop(stream);
                            continue;
                        }
                        if let Ok(mut cnt) = accept_shared.connections_served.lock() {
                            *cnt += 1;
                        }
                        let conn_shared = Arc::clone(&accept_shared);
                        thread::spawn(move || handle_sim_client(stream, conn_shared));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(12));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self { port, shared })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn set_faults(&self, faults: SimFaultConfig) {
        if let Ok(mut g) = self.shared.faults.lock() {
            *g = SimFaultConfig {
                latency_ms: faults.latency_ms.min(5000),
                ..faults
            };
        }
    }

    pub fn inject_external_push(&self, delta: Map<String, Value>) {
        if let Ok(mut d) = self.shared.dps.lock() {
            for (k, v) in &delta {
                d.insert(k.clone(), v.clone());
            }
        }
        if let Ok(mut q) = self.shared.pending_pushes.lock() {
            q.push(delta);
        }
    }

    pub fn snapshot(&self) -> SimBulbSnapshot {
        let dps = self.shared.dps.lock().map(|g| g.clone()).unwrap_or_default();
        let faults = self
            .shared
            .faults
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let connections_served = self.shared.connections_served.lock().map(|g| *g).unwrap_or(0);
        SimBulbSnapshot {
            name: self.shared.name.clone(),
            device_id: self.shared.device_id.clone(),
            ip: "127.0.0.1".to_string(),
            port: self.port,
            dps,
            faults,
            connections_served,
        }
    }
}

impl Drop for SimBulb {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

fn decode_v35_raw_plaintext(frame: &[u8], key: &[u8; 16]) -> Result<(u32, u32, Vec<u8>), String> {
    let n = frame.len();
    if n < 18 + 12 + 16 + 4 {
        return Err("v3.5 frame too short".to_string());
    }
    let seq = u32::from_be_bytes([frame[6], frame[7], frame[8], frame[9]]);
    let cmd = u32::from_be_bytes([frame[10], frame[11], frame[12], frame[13]]);
    let aad = &frame[4..18];
    let iv = &frame[18..30];
    let ct_and_tag = &frame[30..n - 4];
    let cipher = Aes128Gcm::new(key.into());
    let plain = cipher
        .decrypt(Nonce::from_slice(iv), Payload { msg: ct_and_tag, aad })
        .map_err(|_| "AES-GCM decrypt v3.5 raw failed".to_string())?;
    Ok((seq, cmd, plain))
}

fn handle_sim_client(mut stream: TcpStream, shared: Arc<SimBulbShared>) {
    // Accepted sockets from a non-blocking TcpListener inherit non-blocking mode on Windows!
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let mut session_key = shared.local_key;
    let mut handshake_done = false;
    let mut seq_out: u32 = 100;

    while !shared.stop.load(Ordering::Acquire) {
        let faults = shared.faults.lock().map(|g| g.clone()).unwrap_or_default();
        if faults.offline {
            break;
        }

        // Flush any queued unsolicited external push frames to live connected clients
        if handshake_done {
            let pushes: Vec<Map<String, Value>> = shared
                .pending_pushes
                .lock()
                .map(|mut q| std::mem::take(&mut *q))
                .unwrap_or_default();
            for delta in pushes {
                let mut st_plain = vec![0u8; 4];
                st_plain.extend_from_slice(b"3.5");
                st_plain.extend_from_slice(&[0u8; 12]);
                let payload = json!({ "dps": delta }).to_string();
                st_plain.extend_from_slice(payload.as_bytes());
                let iv = csprng_array::<12>().unwrap_or(*b"123456789012");
                if let Ok(frame) = encode_6699_v35(seq_out, CMD_STATUS, &session_key, &st_plain, &iv) {
                    seq_out = seq_out.wrapping_add(1);
                    if stream.write_all(&frame).is_err() {
                        return;
                    }
                    trace::record_span(0, 0, "sim.bulb", "external_push", 0, true, format!("dev={}", shared.device_id));
                }
            }
        }

        // Poll socket readability via locale-independent ErrorKind (no localized OS message matching!)
        let mut peek_b = [0u8; 1];
        let _ = stream.set_nonblocking(true);
        let peek_res = stream.peek(&mut peek_b);
        let _ = stream.set_nonblocking(false);
        match peek_res {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {
                thread::sleep(Duration::from_millis(12));
                continue;
            }
            Err(_) => break,
        }

        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let Ok(raw) = read_exact_frame(&mut stream) else {
            break;
        };

        let key_now = if handshake_done { &session_key } else { &shared.local_key };
        let Ok((seq, cmd, raw_plain)) = decode_v35_raw_plaintext(&raw, key_now) else {
            break;
        };

        let faults = shared.faults.lock().map(|g| g.clone()).unwrap_or_default();
        if faults.offline {
            break;
        }
        if faults.latency_ms > 0 {
            thread::sleep(Duration::from_millis(faults.latency_ms));
        }

        match cmd {
            CMD_SESS_KEY_NEG_START => {
                if raw_plain.len() < 16 {
                    break;
                }
                let mut rand_a = [0u8; 16];
                rand_a.copy_from_slice(&raw_plain[..16]);
                let rand_b = csprng_array::<16>().unwrap_or(*b"fedcba9876543210");
                let hmac_a = hmac_sha256(&shared.local_key, &rand_a);
                let mut body2 = vec![0u8; 4];
                body2.extend_from_slice(&rand_b);
                body2.extend_from_slice(&hmac_a);
                let iv2 = csprng_array::<12>().unwrap_or(*b"123456789012");
                let Ok(resp2) =
                    encode_6699_v35(seq, CMD_SESS_KEY_NEG_RESP, &shared.local_key, &body2, &iv2)
                else {
                    break;
                };
                if stream.write_all(&resp2).is_err() {
                    break;
                }

                // Step 3: read CMD_SESS_KEY_NEG_FINISH
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let Ok(raw3) = read_exact_frame(&mut stream) else {
                    break;
                };
                let Ok((_seq3, cmd3, plain3)) = decode_v35_raw_plaintext(&raw3, &shared.local_key) else {
                    break;
                };
                if cmd3 != CMD_SESS_KEY_NEG_FINISH || plain3.len() < 32 {
                    break;
                }
                let expected_b = hmac_sha256(&shared.local_key, &rand_b);
                if plain3[..32].ct_eq(&expected_b).unwrap_u8() == 0 {
                    break;
                }

                // Derive authentic Tuya v3.5 AES-128-GCM session key!
                let mut xored = [0u8; 16];
                for i in 0..16 {
                    xored[i] = rand_a[i] ^ rand_b[i];
                }
                let cipher = Aes128Gcm::new((&shared.local_key).into());
                let Ok(enc) = cipher.encrypt(
                    Nonce::from_slice(&rand_a[..12]),
                    Payload {
                        msg: &xored,
                        aad: &[],
                    },
                ) else {
                    break;
                };
                session_key.copy_from_slice(&enc[..16]);
                handshake_done = true;
                trace::record_span(0, 0, "sim.bulb", "v35_handshake", 0, true, format!("dev={}", shared.device_id));
            }
            CMD_DP_QUERY | CMD_DP_QUERY_NEW => {
                if faults.drop_acks {
                    continue;
                }
                let dps = shared.dps.lock().map(|g| g.clone()).unwrap_or_default();
                let mut plain = vec![0u8; 4];
                plain.extend_from_slice(b"3.5");
                plain.extend_from_slice(&[0u8; 12]);
                let payload = json!({ "dps": dps }).to_string();
                plain.extend_from_slice(payload.as_bytes());
                let iv = csprng_array::<12>().unwrap_or(*b"222222222222");
                if let Ok(resp) = encode_6699_v35(seq, cmd, &session_key, &plain, &iv) {
                    if stream.write_all(&resp).is_err() {
                        break;
                    }
                }
            }
            CMD_CONTROL | CMD_CONTROL_NEW => {
                if faults.drop_acks {
                    continue;
                }
                if faults.reject_commands {
                    let iv = csprng_array::<12>().unwrap_or(*b"333333333333");
                    if let Ok(rej) =
                        encode_6699_v35(seq, cmd, &session_key, &[0, 0, 0, 1], &iv)
                    {
                        let _ = stream.write_all(&rej);
                    }
                    continue;
                }
                let body = if raw_plain.starts_with(b"3.5") && raw_plain.len() >= 15 {
                    &raw_plain[15..]
                } else {
                    &raw_plain[..]
                };
                let mut updated = Map::new();
                if let Ok(incoming) = extract_dps_from_json(body) {
                    if let Ok(mut cur) = shared.dps.lock() {
                        for (k, v) in incoming {
                            cur.insert(k.clone(), v.clone());
                            updated.insert(k, v);
                        }
                    }
                }
                // 1. Empty ACK ret_code = 0
                let iv1 = csprng_array::<12>().unwrap_or(*b"444444444444");
                if let Ok(ack) = encode_6699_v35(seq, cmd, &session_key, &[0; 4], &iv1) {
                    if stream.write_all(&ack).is_err() {
                        break;
                    }
                }
                // 2. Confirmed hardware CMD_STATUS push with resulting DPs
                let full_dps = shared.dps.lock().map(|g| g.clone()).unwrap_or_default();
                let report = if updated.is_empty() { full_dps } else { updated };
                let mut st_plain = vec![0u8; 4];
                st_plain.extend_from_slice(b"3.5");
                st_plain.extend_from_slice(&[0u8; 12]);
                let payload = json!({ "dps": report }).to_string();
                st_plain.extend_from_slice(payload.as_bytes());
                let iv2 = csprng_array::<12>().unwrap_or(*b"555555555555");
                if let Ok(push) = encode_6699_v35(seq_out, CMD_STATUS, &session_key, &st_plain, &iv2) {
                    seq_out = seq_out.wrapping_add(1);
                    if stream.write_all(&push).is_err() {
                        break;
                    }
                }
                trace::record_span(0, 0, "sim.bulb", "v35_control_ack", 0, true, format!("dev={}", shared.device_id));
            }
            CMD_HEARTBEAT => {
                if faults.drop_acks {
                    continue;
                }
                let iv = csprng_array::<12>().unwrap_or(*b"666666666666");
                if let Ok(ack) = encode_6699_v35(seq, CMD_HEARTBEAT, &session_key, &[0; 4], &iv) {
                    if stream.write_all(&ack).is_err() {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Process-wide virtual bulb lab used by `--demo` (2 live Tuya v3.5 bulbs on `127.0.0.1`).
pub struct SimLab {
    bulbs: Vec<SimBulb>,
}

static GLOBAL_SIM_LAB: OnceLock<Mutex<Option<SimLab>>> = OnceLock::new();
static G_DEMO_NET_SANDBOX: AtomicBool = AtomicBool::new(false);

/// Error returned whenever code running inside `--demo` tries to reach real LAN/Internet/BLE hardware.
pub const DEMO_NET_BLOCKED_MSG: &str = "Blocked by --demo sandbox: only local virtual bulbs (127.0.0.1) are allowed. Run without --demo for real LAN, Cloud, or BLE.";

/// Enables or disables the process-wide `--demo` network/radio sandbox.
/// When active, only loopback (`127.0.0.1` / `::1`) sockets are permitted; all real LAN,
/// Internet/HTTPS/WSS/SSE/TLS, Bluetooth LE, and SoftAP operations are strictly denied.
pub fn set_demo_network_sandbox(enabled: bool) {
    G_DEMO_NET_SANDBOX.store(enabled, Ordering::Release);
}

/// Returns `true` when running inside the strict `--demo` virtual sandbox.
#[inline]
pub fn is_demo_network_sandbox() -> bool {
    G_DEMO_NET_SANDBOX.load(Ordering::Acquire)
}

/// Pure predicate checking whether `ip` is permitted under a given sandbox state.
#[inline]
pub fn demo_sandbox_allows_ip_when(sandbox_enabled: bool, ip: std::net::IpAddr) -> bool {
    !sandbox_enabled || ip.is_loopback()
}

/// Returns `true` if `ip` is permitted under the active `--demo` sandbox state.
#[inline]
pub fn demo_sandbox_allows_ip(ip: std::net::IpAddr) -> bool {
    demo_sandbox_allows_ip_when(is_demo_network_sandbox(), ip)
}

fn global_sim_lab() -> &'static Mutex<Option<SimLab>> {
    GLOBAL_SIM_LAB.get_or_init(|| Mutex::new(None))
}

/// Starts (or reuses) the 2-bulb virtual Tuya v3.5 demo lab on `127.0.0.1` and returns an
/// in-memory `AppConfig` pre-wired to those live loopback bulbs (zero disk mutation!).
#[allow(clippy::field_reassign_with_default)]
pub fn start_global_demo_lab() -> Result<AppConfig, String> {
    let mut guard = global_sim_lab()
        .lock()
        .map_err(|_| "SimLab lock poisoned.".to_string())?;
    if guard.is_none() {
        let mut dps1 = Map::new();
        dps1.insert("20".to_string(), Value::Bool(true));
        dps1.insert("21".to_string(), Value::String("white".to_string()));
        dps1.insert("22".to_string(), Value::from(850));
        dps1.insert("23".to_string(), Value::from(600));
        dps1.insert("24".to_string(), Value::String("00d403e80352".to_string()));
        dps1.insert("26".to_string(), Value::from(0));
        let b1 = SimBulb::spawn("Desk Lamp", "eb00000000000000demo01", "0123456789abcdef", dps1)?;

        let mut dps2 = Map::new();
        dps2.insert("20".to_string(), Value::Bool(true));
        dps2.insert("21".to_string(), Value::String("colour".to_string()));
        dps2.insert("22".to_string(), Value::from(720));
        dps2.insert("23".to_string(), Value::from(450));
        dps2.insert("24".to_string(), Value::String("0018037a0320".to_string())); // Warm coral orange
        dps2.insert("26".to_string(), Value::from(0));
        let b2 = SimBulb::spawn("Living Room", "eb00000000000000demo02", "fedcba9876543210", dps2)?;

        *guard = Some(SimLab {
            bulbs: vec![b1, b2],
        });
    }

    let lab = guard.as_ref().expect("initialized above");
    let p1 = lab.bulbs[0].port();
    let p2 = lab.bulbs[1].port();

    let mut prof = DeviceProfile::default();
    prof.schema_source = "lan".to_string();
    prof.last_sync_source = "lan".to_string();
    prof.product_name = "Smart LED RGBCW 9W (Demo)".to_string();
    prof.model = "A60-RGBCW-SIM".to_string();
    prof.product_key = "demo_pid_rgbcw".to_string();

    let mut cfg = AppConfig::default();
    cfg.device_name = "Desk Lamp".to_string();
    cfg.ip = format!("127.0.0.1:{p1}");
    cfg.device_id = "eb00000000000000demo01".to_string();
    cfg.local_key = "0123456789abcdef".to_string();
    cfg.protocol_version = "3.5".to_string();
    cfg.transport = "lan".to_string();
    cfg.sync_transport = "lan".to_string();
    cfg.live_sync = true;
    cfg.profile = prof.clone();
    cfg.profile_device_id = cfg.device_id.clone();
    cfg.sync_active_to_bulbs();
    if let Some(b0) = cfg.bulbs.first_mut() {
        b0.lan_port = p1;
    }

    cfg.upsert_bulb(
        BulbEntry {
            name: "Living Room".to_string(),
            ip: format!("127.0.0.1:{p2}"),
            lan_port: p2,
            device_id: "eb00000000000000demo02".to_string(),
            local_key: "fedcba9876543210".to_string(),
            protocol_version: "3.5".to_string(),
            profile: prof,
            profile_device_id: "eb00000000000000demo02".to_string(),
            rated_watts: 12.0,
            standby_watts: 0.4,
            ..BulbEntry::default()
        },
        false,
    );
    Ok(cfg)
}

/// Returns live snapshots of all active virtual demo bulbs (empty if `--demo` is inactive).
pub fn demo_lab_snapshots() -> Vec<SimBulbSnapshot> {
    global_sim_lab()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|lab| lab.bulbs.iter().map(SimBulb::snapshot).collect()))
        .unwrap_or_default()
}

/// Applies fault-injection settings to virtual bulb `index` (0 or 1).
pub fn demo_lab_set_faults(index: usize, faults: SimFaultConfig) -> Result<SimBulbSnapshot, String> {
    let guard = global_sim_lab()
        .lock()
        .map_err(|_| "SimLab lock poisoned.".to_string())?;
    let lab = guard
        .as_ref()
        .ok_or_else(|| "Demo simulator lab is not running (launch with `--demo`).".to_string())?;
    let bulb = lab
        .bulbs
        .get(index)
        .ok_or_else(|| format!("Invalid demo bulb index {index}."))?;
    bulb.set_faults(faults);
    Ok(bulb.snapshot())
}

/// Injects an unsolicited external DP push (simulating phone/Alexa toggle) into virtual bulb `index`.
pub fn demo_lab_inject_push(index: usize, delta: Map<String, Value>) -> Result<SimBulbSnapshot, String> {
    let guard = global_sim_lab()
        .lock()
        .map_err(|_| "SimLab lock poisoned.".to_string())?;
    let lab = guard
        .as_ref()
        .ok_or_else(|| "Demo simulator lab is not running (launch with `--demo`).".to_string())?;
    let bulb = lab
        .bulbs
        .get(index)
        .ok_or_else(|| format!("Invalid demo bulb index {index}."))?;
    bulb.inject_external_push(delta);
    Ok(bulb.snapshot())
}

/// Stops all global demo virtual bulbs cleanly on GUI exit.
pub fn stop_global_demo_lab() {
    set_demo_network_sandbox(false);
    if let Ok(mut g) = global_sim_lab().lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuya_lan::{TuyaLanClient, TuyaVersion};

    #[test]
    fn test_sim_bulb_v35_full_handshake_control_push_and_fault_injection() {
        let mut init = Map::new();
        init.insert("20".to_string(), Value::Bool(false));
        init.insert("21".to_string(), Value::String("white".to_string()));
        init.insert("22".to_string(), Value::from(500));
        let sim = SimBulb::spawn("Test Virtual", "ebsimtest001", "0123456789abcdef", init)
            .expect("spawn sim bulb");

        // 1. Real TuyaLanClient v3.5 handshake + DP query
        let mut client = TuyaLanClient::connect_on_port(
            "127.0.0.1",
            sim.port(),
            "ebsimtest001",
            "0123456789abcdef",
            TuyaVersion::V35,
        )
        .expect("v3.5 handshake with SimBulb must succeed");
        let q = client.query_dps().expect("query_dps ok");
        assert_eq!(q.get("20"), Some(&Value::Bool(false)));
        assert_eq!(q.get("22"), Some(&Value::from(500)));

        // 2. Real encrypted CMD_CONTROL_NEW -> confirmed ACK + state persisted on virtual bulb
        let mut set = Map::new();
        set.insert("20".to_string(), Value::Bool(true));
        set.insert("22".to_string(), Value::from(900));
        let confirmed = client.set_dps(&set).expect("set_dps ok");
        assert_eq!(confirmed.get("20"), Some(&Value::Bool(true)));
        assert_eq!(confirmed.get("22"), Some(&Value::from(900)));
        assert_eq!(sim.snapshot().dps.get("22"), Some(&Value::from(900)));

        // 3. Unsolicited external push (phone app toggle) received via poll_unsolicited_dps!
        let mut ext = Map::new();
        ext.insert("21".to_string(), Value::String("colour".to_string()));
        sim.inject_external_push(ext);
        let mut got_push = None;
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(30));
            if let Ok(Some(p)) = client.poll_unsolicited_dps() {
                got_push = Some(p);
                break;
            }
        }
        assert_eq!(
            got_push.and_then(|m| m.get("21").cloned()),
            Some(Value::String("colour".to_string()))
        );

        // 4. Fault injection: reject_commands returns Err cleanly
        sim.set_faults(SimFaultConfig {
            reject_commands: true,
            ..SimFaultConfig::default()
        });
        assert!(client.set_dps(&set).is_err());

        // 5. Fault injection: offline refuses new connections
        sim.set_faults(SimFaultConfig {
            offline: true,
            ..SimFaultConfig::default()
        });
        assert!(TuyaLanClient::connect_on_port(
            "127.0.0.1",
            sim.port(),
            "ebsimtest001",
            "0123456789abcdef",
            TuyaVersion::V35,
        )
        .is_err());
    }

    #[test]
    fn test_demo_network_sandbox_ip_policy() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let lo4 = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let lo6 = IpAddr::V6(Ipv6Addr::LOCALHOST);
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        let wan = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));

        // Sandbox OFF: allows loopback, LAN, and WAN
        assert!(demo_sandbox_allows_ip_when(false, lo4));
        assert!(demo_sandbox_allows_ip_when(false, lan));
        assert!(demo_sandbox_allows_ip_when(false, wan));

        // Sandbox ON (--demo): allows ONLY loopback (127.0.0.1 / ::1); blocks LAN & Internet
        assert!(demo_sandbox_allows_ip_when(true, lo4));
        assert!(demo_sandbox_allows_ip_when(true, lo6));
        assert!(!demo_sandbox_allows_ip_when(true, lan));
        assert!(!demo_sandbox_allows_ip_when(true, wan));
    }
}
