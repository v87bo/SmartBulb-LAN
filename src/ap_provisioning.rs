//! Wi-Fi SoftAP Hotspot Provisioning (`SmartLife-XXXX` / `SL-XXXX`):
//! - Modern Tuya v3.5 AP Mode: TCP 6668 with TLS 1.2 PSK (`ap_netcfg.c`) + `lpv35` (`0x00006699`)
//!   `FRM_AP_CFG_WF_V40 (0x14)` encrypted with `MD5("OXLvslCvUxcTPLGO")`.
//! - Legacy Tuya v3.1 / v3.3 / v3.4 fallback: Wi-Fi NIC-bound UDP 6669 (`0x000055AA`).

use crate::config::append_debug_log;
use crate::tls_psk::TlsPskStream;
use crate::tuya_lan::{encode_55aa_v33, encode_6699_v35, udp_broadcast_key};
use crate::util::{csprng_array, md5_16};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit};
use aes::Aes128;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const AP_TLS_PSK_PORT: u16 = 6668;
const AP_UDP_BROADCAST_PORT: u16 = 6667;
const AP_UDP_LEGACY_PORT: u16 = 6669;
const FRM_TYPE_AP_ENCRYPTION: u32 = 0x11;
const FRM_AP_CFG_WF_V40: u32 = 0x14;
const AP_TLS_PSK_ID: &[u8] = b"psk_identity";
const AP_TLS_PSK_KEY: &[u8] = b"123456";

fn ap_v35_app_key() -> [u8; 16] {
    // Official TuyaOpen ap_netcfg.c ap_app_key_make(): MD5("OXLvslCvUxcTPLGO")
    md5_16(b"OXLvslCvUxcTPLGO")
}

/// Decode an `lpv35` (`0x00006699`) AES-128-GCM frame using the supplied 16-byte key.
/// Returns `(frame_type, decrypted_plaintext)`.
fn decode_lpv35_frame(frame: &[u8], key: &[u8; 16]) -> Result<(u32, Vec<u8>), String> {
    if frame.len() < 18 + 12 + 16 + 4 {
        return Err(format!("lpv35 frame too short ({} bytes)", frame.len()));
    }
    let head = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]);
    let tail = u32::from_be_bytes([
        frame[frame.len() - 4],
        frame[frame.len() - 3],
        frame[frame.len() - 2],
        frame[frame.len() - 1],
    ]);
    if head != 0x0000_6699 || tail != 0x0000_9966 {
        return Err(format!("Invalid lpv35 markers: head=0x{head:08X} tail=0x{tail:08X}"));
    }
    let frame_type = u32::from_be_bytes([frame[10], frame[11], frame[12], frame[13]]);
    let body_len = u32::from_be_bytes([frame[14], frame[15], frame[16], frame[17]]) as usize;
    if 18 + body_len + 4 > frame.len() || body_len < 28 {
        return Err(format!("Invalid lpv35 body_len={body_len} (total={})", frame.len()));
    }
    let aad = &frame[4..18];
    let iv = &frame[18..30];
    let ct_and_tag = &frame[30..18 + body_len];
    let cipher = Aes128Gcm::new(key.into());
    let plain = cipher
        .decrypt(Nonce::from_slice(iv), Payload { msg: ct_and_tag, aad })
        .map_err(|_| "lpv35 AES-128-GCM decrypt failed".to_string())?;
    Ok((frame_type, plain))
}

#[derive(Clone, Debug)]
struct ApBroadcastInfo {
    ip: Ipv4Addr,
    version: String,
    uuid: String,
    ap_config_type: i64,
    frame_type: u32,
}

fn decode_ap_udp_6667_broadcast(pkt: &[u8], src_ip: Ipv4Addr) -> Option<ApBroadcastInfo> {
    if pkt.len() < 28 {
        return None;
    }
    let prefix = u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
    let (frame_type, json_bytes) = if prefix == 0x0000_6699 {
        let mut decoded = None;
        for key in [ap_v35_app_key(), udp_broadcast_key()] {
            if let Ok((ft, plain)) = decode_lpv35_frame(pkt, &key) {
                let body = if plain.len() >= 4 && plain[0] != b'{' {
                    plain[4..].to_vec()
                } else {
                    plain
                };
                decoded = Some((ft, body));
                break;
            }
        }
        decoded?
    } else if prefix == 0x0000_55AA {
        let cmd = u32::from_be_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
        let len_field = u32::from_be_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]) as usize;
        if 16 + len_field > pkt.len() || len_field < 12 {
            return None;
        }
        let slice = &pkt[20..16 + len_field - 8];
        if slice.starts_with(b"{") {
            (cmd, slice.to_vec())
        } else {
            let key = udp_broadcast_key();
            let dec = ecb::Decryptor::<Aes128>::new((&key).into())
                .decrypt_padded_vec_mut::<Pkcs7>(slice)
                .ok()?;
            (cmd, dec)
        }
    } else {
        return None;
    };

    let text = String::from_utf8(json_bytes).ok()?;
    let val: Value = serde_json::from_str(text.trim_matches(|c: char| c == '\0' || c.is_whitespace())).ok()?;
    let ip = val
        .get("ip")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<Ipv4Addr>().ok())
        .filter(|parsed| *parsed == src_ip)
        .unwrap_or(src_ip);
    let version = val.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let uuid = val.get("uuid").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let ap_config_type = val.get("apConfigType").and_then(|v| v.as_i64()).unwrap_or(-1);
    Some(ApBroadcastInfo {
        ip,
        version,
        uuid,
        ap_config_type,
        frame_type,
    })
}

/// Detect local Windows Wi-Fi NICs connected directly to a Tuya SoftAP subnet
/// (`192.168.176.x`, `192.168.175.x`, or `192.168.4.x`), bypassing Ethernet and VPN tunnels.
/// Returns `(local_wifi_ip, ap_gateway_ip, subnet_broadcast_ip)`.
fn detect_ap_network_endpoints() -> Vec<(Ipv4Addr, Ipv4Addr, Ipv4Addr)> {
    let mut out = Vec::new();
    for gw in [
        Ipv4Addr::new(192, 168, 176, 1),
        Ipv4Addr::new(192, 168, 175, 1),
        Ipv4Addr::new(192, 168, 4, 1),
    ] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(SocketAddrV4::new(gw, AP_TLS_PSK_PORT)).is_ok() {
                if let Ok(SocketAddr::V4(v4)) = sock.local_addr() {
                    let loc = *v4.ip();
                    let lo = loc.octets();
                    let go = gw.octets();
                    if lo[0] == go[0] && lo[1] == go[1] && lo[2] == go[2] && loc != gw {
                        let bcast = Ipv4Addr::new(go[0], go[1], go[2], 255);
                        if !out.iter().any(|(_, g, _)| *g == gw) {
                            out.push((loc, gw, bcast));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Listen briefly on UDP 6667 for a Tuya AP discovery broadcast (`FRM_TYPE_AP_ENCRYPTION = 0x11`).
fn sniff_ap_udp_6667(bind_ip: Ipv4Addr, timeout_ms: u64) -> Option<ApBroadcastInfo> {
    let sock = UdpSocket::bind(SocketAddrV4::new(bind_ip, AP_UDP_BROADCAST_PORT))
        .or_else(|_| UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, AP_UDP_BROADCAST_PORT)))
        .ok()?;
    let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut buf = [0u8; 1024];
    while Instant::now() < deadline {
        if let Ok((n, SocketAddr::V4(src))) = sock.recv_from(&mut buf) {
            if let Some(info) = decode_ap_udp_6667_broadcast(&buf[..n], *src.ip()) {
                return Some(info);
            }
        }
    }
    None
}

/// Provision Wi-Fi credentials to a Tuya v3.5 AP device over TCP (port 6668):
/// 1. Auto-detects TLS 1.2 PSK role (`TuyaOpen` bulb as TLS Client OR commercial bulb as TLS Server)
///    using `psk_id = "psk_identity"`, `psk = "123456"`.
/// 2. Sends `lpv35` (`0x00006699`) `FRM_AP_CFG_WF_V40 (0x14)` encrypted with `MD5("OXLvslCvUxcTPLGO")`.
/// 3. Verifies decrypted `lpv35` ACK (`ret_code == 0`).
pub fn provision_wifi_ap_over_tcp(
    addr: SocketAddr,
    ssid: &str,
    password: &str,
    token: &str,
    logs: &mut Vec<String>,
) -> Result<bool, String> {
    if !crate::sim_bulb::demo_sandbox_allows_ip(addr.ip()) {
        return Err(crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string());
    }
    let json = Zeroizing::new(
        serde_json::json!({
            "ssid": ssid,
            "passwd": password,
            "token": token.trim(),
        })
        .to_string(),
    );
    let app_key = ap_v35_app_key();
    let iv = csprng_array::<12>()?;
    // Official TuyaOpen ap_netcfg.c line 791: incoming FRM_AP_CFG_WF_V40 data is raw JSON (no 4-byte ret_code prefix!)
    let frame = encode_6699_v35(0, FRM_AP_CFG_WF_V40, &app_key, json.as_bytes(), &iv)?;

    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(2200))
        .map_err(|e| format!("TCP connect {addr} failed: {e}"))?;
    let local_desc = stream
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "?".to_string());
    logs.push(format!("Connected TCP {addr} from local {local_desc} (Tuya v3.5 AP TLS-PSK port)."));

    match TlsPskStream::handshake_auto(stream, AP_TLS_PSK_ID, AP_TLS_PSK_KEY, logs) {
        Ok(mut tls) => {
            logs.push(format!(
                "  Sending lpv35 FRM_AP_CFG_WF_V40 (0x14, {}B encrypted) over TLS 1.2 PSK...",
                frame.len()
            ));
            tls.write_app_data(&frame)?;
            tls.set_read_timeout(Some(Duration::from_secs(4)));
            match tls.read_app_data() {
                Ok(reply) if !reply.is_empty() => {
                    if let Ok((rtype, plain)) = decode_lpv35_frame(&reply, &app_key) {
                        let ret_code = if plain.len() >= 4 {
                            u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]])
                        } else {
                            0
                        };
                        if ret_code == 0 {
                            logs.push(format!(
                                "  CONFIRMED! Bulb accepted Wi-Fi over Tuya v3.5 AP TLS-PSK (type=0x{rtype:02X}, ret_code=0, {}B)!",
                                reply.len()
                            ));
                            tls.close();
                            return Ok(true);
                        }
                        let ret_le = if plain.len() >= 4 {
                            u32::from_le_bytes([plain[0], plain[1], plain[2], plain[3]])
                        } else {
                            ret_code
                        };
                        tls.close();
                        return Err(format!(
                            "Bulb replied to FRM_AP_CFG_WF_V40 with non-zero error code (be=0x{ret_code:08X} / le={ret_le})"
                        ));
                    }
                    logs.push(format!(
                        "  Bulb replied over TLS-PSK ({}B) — credentials delivered!",
                        reply.len()
                    ));
                    tls.close();
                    Ok(true)
                }
                Ok(_) => {
                    logs.push("  Bulb closed TLS-PSK session cleanly right after receiving FRM_AP_CFG_WF_V40 (switching to home Wi-Fi!).".to_string());
                    Ok(true)
                }
                Err(e) => {
                    logs.push(format!(
                        "  Credentials sent over TLS-PSK; bulb dropped AP link while reading ACK ({e}) — normal if SoftAP stopped immediately to join '{ssid}'."
                    ));
                    Ok(true)
                }
            }
        }
        Err(tls_err) => {
            logs.push(format!("  TLS-PSK handshake on {addr} failed: {tls_err}"));
            // Fallback: try raw (non-TLS) lpv35 FRM_AP_CFG_WF_V40 over TCP 6668
            if let Ok(mut raw_stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(1500)) {
                let _ = raw_stream.set_read_timeout(Some(Duration::from_millis(1500)));
                let _ = raw_stream.set_write_timeout(Some(Duration::from_secs(3)));
                if raw_stream.write_all(&frame).is_ok() {
                    let mut resp = [0u8; 256];
                    if let Ok(n) = raw_stream.read(&mut resp) {
                        if let Ok((_ft, plain)) = decode_lpv35_frame(&resp[..n], &app_key) {
                            let rc = if plain.len() >= 4 {
                                u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]])
                            } else {
                                0
                            };
                            if rc == 0 {
                                logs.push(format!("  Raw TCP 6668 lpv35 accepted ({n}B valid reply, ret_code=0)!"));
                                return Ok(true);
                            }
                        }
                    }
                }
            }
            Err(tls_err)
        }
    }
}

/// Multi-version Tuya AP Hotspot Wi-Fi provisioning (`SmartLife-XXXX` / `SL-XXXX`):
/// 1. Detects active Wi-Fi AP subnet (`192.168.176.x`, `192.168.175.x`, `192.168.4.x`) directly,
///    bypassing Ethernet and VPN tunnels.
/// 2. Sniffs UDP 6667 AP broadcast (`FRM_TYPE_AP_ENCRYPTION = 0x11`).
/// 3. Uses **Tuya v3.5 AP TLS 1.2 PSK on TCP 6668** (`lpv35` `FRM_AP_CFG_WF_V40 = 0x14`,
///    key `MD5("OXLvslCvUxcTPLGO")`) with automatic TLS Server/Client role detection.
/// 4. Falls back to Wi-Fi-bound **UDP 6669** (legacy v3.1 plaintext `0x01`, v3.3/v3.4 encrypted
///    `0x14`, and v3.5 `lpv35` `0x14`) for older firmwares.
pub fn provision_wifi_ap_hotspot_detailed(
    ssid: &str,
    password: &str,
    token: &str,
) -> (bool, Vec<String>) {
    let mut logs = Vec::new();
    if crate::sim_bulb::is_demo_network_sandbox() {
        logs.push(format!("ERROR: {}", crate::sim_bulb::DEMO_NET_BLOCKED_MSG));
        return (false, logs);
    }
    if ssid.trim().is_empty() {
        logs.push("ERROR: Enter your 2.4 GHz Wi-Fi SSID first.".to_string());
        return (false, logs);
    }
    if token.trim().is_empty() {
        logs.push("ERROR: Generate an AP Pairing Token first while connected to the Internet, then connect Windows Wi-Fi to 'SmartLife-XXXX' and click Send Wi-Fi (AP).".to_string());
        return (false, logs);
    }

    let endpoints = detect_ap_network_endpoints();
    let has_ap_nic = !endpoints.is_empty();
    for (loc, gw, _) in &endpoints {
        logs.push(format!("Detected Wi-Fi AP interface: local={loc} -> bulb AP gateway={gw}"));
    }

    if !has_ap_nic {
        logs.push(
            "ERROR: No local Wi-Fi adapter is connected to a Tuya SoftAP subnet (192.168.176.x / 192.168.175.x / 192.168.4.x)! Refusing to transmit Wi-Fi credentials to non-AP networks.\n\
             1) Put the bulb into SLOW-BLINK AP mode (if fast-blinking, do another 3x OFF-ON until it blinks slowly every ~1.5s).\n\
             2) Connect Windows Wi-Fi to the bulb's open hotspot ('SmartLife-XXXX' or 'SL-XXXX').\n\
             3) Then click [Send Wi-Fi (AP)] again (or use 1-Click Bluetooth Pairing in fast-blink mode without switching Wi-Fi!)."
                .to_string(),
        );
        return (false, logs);
    }

    // Listen briefly for the bulb's own UDP 6667 AP broadcast on our verified SoftAP Wi-Fi NIC
    let sniff_bind = endpoints[0].0;
    let bcast_info = sniff_ap_udp_6667(sniff_bind, 1400).filter(|info| {
        let oct = info.ip.octets();
        endpoints.iter().any(|(loc, _, _)| loc.octets()[0..3] == oct[0..3])
    });
    if let Some(ref info) = bcast_info {
        let kind = if info.frame_type == FRM_TYPE_AP_ENCRYPTION {
            "FRM_TYPE_AP_ENCRYPTION"
        } else {
            "AP_BCAST"
        };
        logs.push(format!(
            "Heard AP UDP 6667 broadcast from {} | version='{}' | apConfigType={} | uuid='{}' | frame={kind}(0x{:02X})",
            info.ip, info.version, info.ap_config_type, info.uuid, info.frame_type
        ));
    }

    // Build prioritized list of verified SoftAP gateway IPs to try
    let mut gw_candidates: Vec<(Option<Ipv4Addr>, Ipv4Addr, Ipv4Addr)> = Vec::new();
    if let Some(ref info) = bcast_info {
        let oct = info.ip.octets();
        let matched_loc = endpoints
            .iter()
            .find(|(loc, _, _)| loc.octets()[0..3] == oct[0..3])
            .map(|(loc, _, _)| *loc);
        gw_candidates.push((matched_loc, info.ip, Ipv4Addr::new(oct[0], oct[1], oct[2], 255)));
    }
    for (loc, gw, bcast) in &endpoints {
        if !gw_candidates.iter().any(|(_, g, _)| g == gw) {
            gw_candidates.push((Some(*loc), *gw, *bcast));
        }
    }

    // Stage 1: Modern Tuya v3.5 AP Mode — TCP 6668 TLS 1.2 PSK + lpv35 FRM_AP_CFG_WF_V40 (0x14)
    for &(_, gw, _) in &gw_candidates {
        let addr = SocketAddr::V4(SocketAddrV4::new(gw, AP_TLS_PSK_PORT));
        match provision_wifi_ap_over_tcp(addr, ssid, password, token, &mut logs) {
            Ok(true) => {
                append_debug_log(&logs);
                return (true, logs);
            }
            Ok(false) => {}
            Err(e) => {
                logs.push(format!("  TCP {gw}:6668 unavailable ({e})"));
            }
        }
    }

    // Stage 2: Legacy / v3.1 / v3.3 / v3.4 AP Mode Fallback — UDP 6669 bound explicitly to Wi-Fi AP NIC!
    let json = Zeroizing::new(
        serde_json::json!({
            "ssid": ssid,
            "passwd": password,
            "token": token.trim(),
        })
        .to_string(),
    );
    let pkt_v31_plain = encode_55aa_v33(0, 0x01, json.as_bytes());
    let enc_v34 = ecb::Encryptor::<Aes128>::new((&udp_broadcast_key()).into())
        .encrypt_padded_vec_mut::<Pkcs7>(json.as_bytes());
    let pkt_v34_enc = encode_55aa_v33(0, FRM_AP_CFG_WF_V40, &enc_v34);
    let pkt_v35_udp = csprng_array::<12>()
        .ok()
        .and_then(|iv| encode_6699_v35(0, FRM_AP_CFG_WF_V40, &ap_v35_app_key(), json.as_bytes(), &iv).ok());

    let bind_ip = gw_candidates.first().and_then(|(loc, _, _)| *loc).unwrap_or(Ipv4Addr::UNSPECIFIED);
    let sock = match UdpSocket::bind(SocketAddrV4::new(bind_ip, 0)) {
        Ok(s) => s,
        Err(e) => {
            logs.push(format!("UDP bind error on {bind_ip}: {e}"));
            return (false, logs);
        }
    };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(650)));

    logs.push(format!(
        "TCP 6668 not active; falling back to UDP 6669 from local Wi-Fi {bind_ip} (v3.1 plain 0x01 + v3.4 enc 0x14 + v3.5 lpv35)..."
    ));
    let mut buf = [0u8; 512];
    for burst in 0..4 {
        for &(_, gw, bcast) in &gw_candidates {
            let t_gw = SocketAddrV4::new(gw, AP_UDP_LEGACY_PORT);
            let t_bc = SocketAddrV4::new(bcast, AP_UDP_LEGACY_PORT);
            let _ = sock.send_to(&pkt_v31_plain, t_gw);
            let _ = sock.send_to(&pkt_v34_enc, t_gw);
            if let Some(ref p35) = pkt_v35_udp {
                let _ = sock.send_to(p35, t_gw);
            }
            let _ = sock.send_to(&pkt_v31_plain, t_bc);
        }
        if let Ok((n, addr)) = sock.recv_from(&mut buf) {
            let valid_magic = n >= 4
                && matches!(
                    u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]),
                    0x0000_55AA | 0x0000_6699
                );
            if valid_magic {
                logs.push(format!(
                    "CONFIRMED! AP UDP 6669 packet accepted by {addr} ({n} bytes, burst #{})!",
                    burst + 1
                ));
                append_debug_log(&logs);
                return (true, logs);
            }
        }
    }

    logs.push(format!(
        "Sent 4 AP Wi-Fi bursts directly on Wi-Fi interface {bind_ip} -> UDP 6669 (no UDP ACK — older v3.1 bulbs often drop SoftAP immediately without replying). Reconnect PC Wi-Fi to '{ssid}' and wait ~15-25s."
    ));
    (true, logs)
}

pub fn provision_wifi_ap_hotspot(ssid: &str, password: &str, token: &str) -> Result<String, String> {
    let (ok, logs) = provision_wifi_ap_hotspot_detailed(ssid, password, token);
    let joined = logs.join("\n");
    if ok {
        Ok(joined)
    } else {
        Err(joined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn test_decode_ap_udp_6667_broadcast_v35() {
        let mut plain = vec![0u8, 0, 0, 0];
        plain.extend_from_slice(
            br#"{"ip":"192.168.176.1", "uuid":"testuuid12345678", "active":0,"version":"3.5","sl":1,"apConfigType":1,"CombosFlag":8}"#,
        );
        let key = ap_v35_app_key();
        let pkt = encode_6699_v35(0, FRM_TYPE_AP_ENCRYPTION, &key, &plain, &[0x11; 12]).unwrap();
        let info = decode_ap_udp_6667_broadcast(&pkt, Ipv4Addr::new(192, 168, 176, 1)).unwrap();
        assert_eq!(info.ip, Ipv4Addr::new(192, 168, 176, 1));
        assert_eq!(info.version, "3.5");
        assert_eq!(info.uuid, "testuuid12345678");
        assert_eq!(info.ap_config_type, 1);
        assert_eq!(info.frame_type, FRM_TYPE_AP_ENCRYPTION);
    }

    #[test]
    fn test_ap_v35_tuyaopen_tls_psk_end_to_end() {
        use crate::tls_psk::CipherSuite;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let bulb = thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut bl = Vec::new();
            let mut tls = TlsPskStream::connect_with_suites(
                sock,
                AP_TLS_PSK_ID,
                AP_TLS_PSK_KEY,
                &[CipherSuite::EcdhePskAes128CbcSha256],
                true,
                true,
                &mut bl,
            )
            .expect("Mock TuyaOpen bulb TLS client connect failed");

            let app_key = ap_v35_app_key();
            let req = tls.read_app_data().expect("Mock bulb failed reading AP frame");
            let (ft, plain) = decode_lpv35_frame(&req, &app_key).expect("Mock bulb failed decrypting lpv35");
            assert_eq!(ft, FRM_AP_CFG_WF_V40);
            let val: Value = serde_json::from_slice(&plain).expect("Mock bulb failed parsing JSON");
            assert_eq!(val["ssid"], "Home24G");
            assert_eq!(val["passwd"], "my-pass-123");
            assert_eq!(val["token"], "AZ12345678abcd");

            let ack = encode_6699_v35(0, FRM_AP_CFG_WF_V40, &app_key, &[0, 0, 0, 0], &[0x22; 12]).unwrap();
            tls.write_app_data(&ack).unwrap();
            tls.close();
        });

        let mut logs = Vec::new();
        let ok = provision_wifi_ap_over_tcp(addr, "Home24G", "my-pass-123", "AZ12345678abcd", &mut logs)
            .expect("provision_wifi_ap_over_tcp should succeed");
        assert!(ok);
        assert!(logs.iter().any(|l| l.contains("ret_code=0")));
        bulb.join().unwrap();
    }
}
