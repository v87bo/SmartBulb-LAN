use crate::util::{csprng_array, hmac_sha256, md5_16, unix_secs};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncrypt, BlockEncryptMut, KeyInit};
use aes::Aes128;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use serde_json::{Map, Value};
use sha2::Digest as _;
use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

type Aes128EcbEnc = ecb::Encryptor<Aes128>;
type Aes128EcbDec = ecb::Decryptor<Aes128>;

const PREFIX_55AA: u32 = 0x0000_55AA;
const SUFFIX_AA55: u32 = 0x0000_AA55;
const PREFIX_6699: u32 = 0x0000_6699;
const SUFFIX_9966: u32 = 0x0000_9966;

const CMD_SESS_KEY_NEG_START: u32 = 0x03;
const CMD_SESS_KEY_NEG_RESP: u32 = 0x04;
const CMD_SESS_KEY_NEG_FINISH: u32 = 0x05;
const CMD_CONTROL: u32 = 0x07;
const CMD_STATUS: u32 = 0x08;
const CMD_HEARTBEAT: u32 = 0x09;
const CMD_DP_QUERY: u32 = 0x0A;
const CMD_CONTROL_NEW: u32 = 0x0D;
const CMD_DP_QUERY_NEW: u32 = 0x10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuyaVersion {
    V33,
    V34,
    V35,
}

impl TuyaVersion {
    pub fn as_str(&self) -> &'static str {
        match self {
            TuyaVersion::V33 => "3.3",
            TuyaVersion::V34 => "3.4",
            TuyaVersion::V35 => "3.5",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim() {
            "3.3" => Some(TuyaVersion::V33),
            "3.4" => Some(TuyaVersion::V34),
            "3.5" => Some(TuyaVersion::V35),
            _ => None,
        }
    }
}

impl fmt::Display for TuyaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TuyaVersion {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str_opt(s).ok_or_else(|| format!("Unsupported Tuya protocol version: '{s}'"))
    }
}

#[derive(Clone, Debug)]
pub struct DiscoveredLanDevice {
    pub ip: String,
    /// Discovered local LAN TCP port (standard Tuya LAN port is 6668).
    pub port: u16,
    pub device_id: String,
    pub uuid: String,
    pub product_key: String,
    /// Layer-2 Wi-Fi MAC address (`AA:BB:CC:DD:EE:FF`) from Windows ARP / Cloud `factory-infos`.
    pub wifi_mac: String,
    pub version: String,
    pub udp_port: u16,
    /// Human-readable discovery path (`"UDP broadcast"`, `"Cloud MAC + ARP"`, `"BLE MAC + ARP"`,
    /// `"Cloud private IP"`, or `"TCP 6668 sweep"`).
    pub discovery_source: String,
    /// True when TCP 6668 accepted a connection on LAN, but none of the saved Local Keys matched
    /// (e.g. bulb was re-paired and its Local Key rotated, or a new bulb is not yet imported).
    pub auth_mismatch: bool,
}

#[derive(Clone, Debug)]
pub struct CloudLanTarget {
    pub device_id: String,
    pub local_key: String,
    pub cloud_ip: String,
    pub wifi_mac: String,
    pub ble_mac: String,
    pub hint_ip: String,
    pub preferred_port: u16,
}

pub fn udp_broadcast_key() -> [u8; 16] {
    md5_16(b"yGAdlopoPVldABfn")
}

fn aes_ecb_encrypt_pkcs7(key: &[u8; 16], data: &[u8]) -> Vec<u8> {
    Aes128EcbEnc::new(key.into()).encrypt_padded_vec_mut::<Pkcs7>(data)
}

fn aes_ecb_decrypt_pkcs7(key: &[u8; 16], data: &[u8]) -> Result<Vec<u8>, String> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(format!("Invalid AES-ECB payload size: {}", data.len()));
    }
    Aes128EcbDec::new(key.into())
        .decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|_| "AES-ECB decrypt failed (wrong Local Key or mismatched protocol version)".to_string())
}

fn aes_ecb_encrypt_block(key: &[u8; 16], block16: &[u8; 16]) -> [u8; 16] {
    let cipher = Aes128::new(key.into());
    let mut block = aes::Block::from(*block16);
    cipher.encrypt_block(&mut block);
    let mut out = [0u8; 16];
    out.copy_from_slice(&block);
    out
}

fn key16_from_str(local_key: &str) -> Result<[u8; 16], String> {
    let b = local_key.as_bytes();
    if b.len() != 16 {
        return Err(format!(
            "Local Key must be exactly 16 characters (got {}).",
            b.len()
        ));
    }
    let mut k = [0u8; 16];
    k.copy_from_slice(b);
    Ok(k)
}

// =========================================================================
// UDP DISCOVERY (PORTS 6666, 6667, 7000)
// =========================================================================

pub fn decode_udp_broadcast(pkt: &[u8], port: u16, src_ip: &str) -> Option<DiscoveredLanDevice> {
    if pkt.len() < 28 {
        return None;
    }
    let prefix = u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
    let key = udp_broadcast_key();

    let json_bytes: Vec<u8> = if prefix == PREFIX_6699 {
        // v3.5 GCM broadcast
        if pkt.len() < 18 + 12 + 16 + 4 {
            return None;
        }
        let body_len = u32::from_be_bytes([pkt[14], pkt[15], pkt[16], pkt[17]]) as usize;
        let end = 18usize.checked_add(body_len)?;
        let total = end.checked_add(4)?;
        if total > pkt.len() || body_len < 28 {
            return None;
        }
        let suffix = u32::from_be_bytes([pkt[end], pkt[end + 1], pkt[end + 2], pkt[end + 3]]);
        if suffix != SUFFIX_9966 {
            return None;
        }
        let aad = &pkt[4..18];
        let iv = &pkt[18..30];
        let ct_and_tag = &pkt[30..end];
        let cipher = Aes128Gcm::new((&key).into());
        let plain = cipher
            .decrypt(Nonce::from_slice(iv), Payload { msg: ct_and_tag, aad })
            .ok()?;
        if plain.len() >= 4 && plain[0] != b'{' {
            plain[4..].to_vec()
        } else {
            plain
        }
    } else if prefix == PREFIX_55AA {
        let len_field = u32::from_be_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]) as usize;
        let total = 16usize.checked_add(len_field)?;
        if total > pkt.len() || len_field < 12 {
            return None;
        }
        let suffix = u32::from_be_bytes([pkt[total - 4], pkt[total - 3], pkt[total - 2], pkt[total - 1]]);
        if suffix != SUFFIX_AA55 {
            return None;
        }
        let expected_crc = u32::from_be_bytes([pkt[total - 8], pkt[total - 7], pkt[total - 6], pkt[total - 5]]);
        if crc32fast::hash(&pkt[..total - 8]) != expected_crc {
            return None;
        }
        // Payload after 16B header + 4B retcode, before 8B tail (crc32 + 0x0000AA55)
        let data_slice = &pkt[20..total - 8];
        if port == 6666 && data_slice.starts_with(b"{") {
            data_slice.to_vec()
        } else {
            aes_ecb_decrypt_pkcs7(&key, data_slice).ok()?
        }
    } else {
        return None;
    };

    let text = String::from_utf8(json_bytes).ok()?;
    let trimmed = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let claimed_ip = val.get("ip").and_then(|v| v.as_str()).unwrap_or("").trim();
    let ip = validate_broadcast_ip(claimed_ip, src_ip);
    let gw_id = val
        .get("gwId")
        .or_else(|| val.get("devId"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if gw_id.is_empty() {
        return None;
    }
    let uuid = val
        .get("uuid")
        .and_then(|v| v.as_str())
        .unwrap_or(&gw_id)
        .to_string();
    let product_key = val
        .get("productKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("3.3")
        .to_string();

    Some(DiscoveredLanDevice {
        ip,
        port: 6668,
        device_id: gw_id,
        uuid,
        product_key,
        wifi_mac: String::new(),
        version,
        udp_port: port,
        discovery_source: format!("UDP {port} broadcast"),
        auth_mismatch: false,
    })
}

fn validate_broadcast_ip(claimed_ip: &str, src_ip: &str) -> String {
    let parsed_src = src_ip.trim().parse::<std::net::Ipv4Addr>().ok();
    let parsed_claimed = claimed_ip.trim().parse::<std::net::Ipv4Addr>().ok();
    match (parsed_claimed, parsed_src) {
        (Some(c), Some(s)) => {
            let co = c.octets();
            let so = s.octets();
            let claimed_valid = !c.is_loopback() && !c.is_unspecified() && !c.is_link_local() && !c.is_multicast();
            if claimed_valid && co[0..3] == so[0..3] {
                c.to_string()
            } else {
                s.to_string()
            }
        }
        (Some(c), None) if !c.is_loopback() && !c.is_unspecified() && !c.is_link_local() => c.to_string(),
        _ => src_ip.trim().to_string(),
    }
}

#[cfg(windows)]
mod win_iphlpapi {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MibIpAddrRow {
        pub dw_addr: u32,
        pub dw_index: u32,
        pub dw_mask: u32,
        pub dw_bcast_addr: u32,
        pub dw_reasm_size: u32,
        pub unused1: u16,
        pub w_type: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MibIpNetRow {
        pub dw_index: u32,
        pub dw_phys_addr_len: u32,
        pub b_phys_addr: [u8; 8],
        pub dw_addr: u32,
        pub dw_type: u32,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        pub(super) fn GetIpAddrTable(p_ip_addr_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
        pub(super) fn GetIpNetTable(p_ip_net_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
        pub(super) fn SendARP(dest_ip: u32, src_ip: u32, p_mac_addr: *mut [u8; 8], phy_addr_len: *mut u32) -> u32;
    }
}

/// Enumerate active local IPv4 interface addresses natively via Windows `GetIpAddrTable`
/// (zero external crates; discovers ANY home/office/hotspot subnet even under active VPNs!).
#[cfg(windows)]
fn enumerate_windows_ipv4_adapters() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut size: u32 = 0;
    // SAFETY: First call queries required buffer size; second call fills `buf` of exact `size`,
    // and row reads are bounded by `max_rows = (buf.len() - 4) / size_of::<MibIpAddrRow>()`.
    unsafe {
        let _ = win_iphlpapi::GetIpAddrTable(std::ptr::null_mut(), &mut size, 0);
        if !(4..=1024 * 1024).contains(&size) {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if win_iphlpapi::GetIpAddrTable(buf.as_mut_ptr(), &mut size, 0) != 0 {
            return out;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_sz = std::mem::size_of::<win_iphlpapi::MibIpAddrRow>();
        let max_rows = (buf.len().saturating_sub(4)) / row_sz;
        for i in 0..count.min(max_rows) {
            let row = std::ptr::read_unaligned(
                buf.as_ptr().add(4 + i * row_sz) as *const win_iphlpapi::MibIpAddrRow,
            );
            // MIB_IPADDR_DISCONNECTED (0x0008) | MIB_IPADDR_DELETED (0x0040)
            if (row.w_type & 0x0048) != 0 {
                continue;
            }
            let ip = Ipv4Addr::from(row.dw_addr.to_ne_bytes());
            if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() && !ip.is_multicast() {
                out.push(ip);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn enumerate_windows_ipv4_adapters() -> Vec<Ipv4Addr> {
    Vec::new()
}

/// Read Windows's live IPv4 ARP cache (`GetIpNetTable` via `iphlpapi.dll`, zero external crates).
#[cfg(windows)]
pub fn enumerate_windows_arp_table() -> Vec<(Ipv4Addr, String)> {
    let mut out = Vec::new();
    let mut size: u32 = 0;
    // SAFETY: Buffer size queried first, capped at 4 MiB, and every unaligned row read is bounds-checked.
    unsafe {
        let _ = win_iphlpapi::GetIpNetTable(std::ptr::null_mut(), &mut size, 0);
        if !(4..=4 * 1024 * 1024).contains(&size) {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if win_iphlpapi::GetIpNetTable(buf.as_mut_ptr(), &mut size, 0) != 0 {
            return out;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_sz = std::mem::size_of::<win_iphlpapi::MibIpNetRow>();
        let max_rows = (buf.len().saturating_sub(4)) / row_sz;
        for i in 0..count.min(max_rows) {
            let row = std::ptr::read_unaligned(
                buf.as_ptr().add(4 + i * row_sz) as *const win_iphlpapi::MibIpNetRow,
            );
            // MIB_IPNET_TYPE_DYNAMIC (3) or STATIC (4) with 6-byte Ethernet MAC
            if (row.dw_type == 3 || row.dw_type == 4) && row.dw_phys_addr_len == 6 {
                let ip = Ipv4Addr::from(row.dw_addr.to_ne_bytes());
                if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast() {
                    let b = &row.b_phys_addr;
                    if b[0..6] != [0, 0, 0, 0, 0, 0] && b[0..6] != [0xFF; 6] {
                        let mac = format!(
                            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                            b[0], b[1], b[2], b[3], b[4], b[5]
                        );
                        out.push((ip, mac));
                    }
                }
            }
        }
    }
    out
}

#[cfg(not(windows))]
pub fn enumerate_windows_arp_table() -> Vec<(Ipv4Addr, String)> {
    Vec::new()
}

/// Resolve the exact Layer-2 hardware MAC address for an IPv4 address on the local LAN via `SendARP`
/// (works at Layer 2 even when Windows Firewall blocks 100% of UDP/TCP/ICMP!).
#[cfg(windows)]
pub fn lookup_arp_mac_for_ip(ip: &str) -> Option<String> {
    let (host, _) = crate::config::parse_ip_and_port(ip, 6668);
    let parsed: Ipv4Addr = host.parse().ok()?;
    if parsed.is_loopback() || parsed.is_unspecified() || parsed.is_multicast() {
        return None;
    }
    let dest = u32::from_ne_bytes(parsed.octets());
    let mut mac_buf = [0u8; 8];
    let mut len: u32 = 6;
    // SAFETY: `mac_buf` is an 8-byte aligned stack buffer and `len` starts at 6 (<= 8).
    let rc = unsafe { win_iphlpapi::SendARP(dest, 0, &mut mac_buf as *mut [u8; 8], &mut len) };
    if rc == 0 && len == 6 && mac_buf[0..6] != [0; 6] && mac_buf[0..6] != [0xFF; 6] {
        Some(format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            mac_buf[0], mac_buf[1], mac_buf[2], mac_buf[3], mac_buf[4], mac_buf[5]
        ))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn lookup_arp_mac_for_ip(_ip: &str) -> Option<String> {
    None
}

/// Resolve Cloud `wifi_mac` (exact) and/or `ble_mac` (`±2` last byte on Wi-Fi+BLE combo chips)
/// directly to private LAN IPs at Layer 2 using Windows ARP cache (`GetIpNetTable`) + fast parallel `SendARP` sweep!
/// Returns `(device_id, resolved_ip, real_wifi_mac, used_ble_neighbor)`.
pub fn resolve_ips_by_macs_via_arp(
    targets: &[(String, String, bool)],
    hint_ips: &[String],
) -> Vec<(String, String, String, bool)> {
    let valid_targets: Vec<(String, String, bool)> = targets
        .iter()
        .filter_map(|(id, mac, allow_ble)| {
            let norm = crate::config::normalize_mac(mac);
            if !id.trim().is_empty() && !norm.is_empty() {
                Some((id.trim().to_string(), norm, *allow_ble))
            } else {
                None
            }
        })
        .collect();
    if valid_targets.is_empty() {
        return Vec::new();
    }

    let mut matched: HashMap<String, (String, String, bool)> = HashMap::new();
    let match_pair = |matched: &mut HashMap<String, (String, String, bool)>, ip: std::net::Ipv4Addr, arp_mac: &str| {
        for (dev_id, target_mac, allow_ble) in &valid_targets {
            if matched.contains_key(dev_id) {
                continue;
            }
            if crate::config::mac_matches_exact_or_ble_neighbor(arp_mac, target_mac, *allow_ble) {
                let exact = arp_mac.eq_ignore_ascii_case(target_mac);
                matched.insert(dev_id.clone(), (ip.to_string(), arp_mac.to_string(), !exact));
            }
        }
    };

    // Pass 1: Instant (<1ms) Windows ARP cache check
    for (ip, arp_mac) in enumerate_windows_arp_table() {
        match_pair(&mut matched, ip, &arp_mac);
    }

    // Pass 2: If any target MACs weren't in ARP cache yet, run a fast parallel Layer-2 SendARP sweep
    // across the local /24 subnet(s) (bypasses Windows Firewall Public profile completely!)
    if matched.len() < valid_targets.len() {
        let subnets = detect_local_lan_subnets_multi(hint_ips);
        let mut scan_ips: Vec<std::net::Ipv4Addr> = Vec::with_capacity(254 * subnets.len().min(2));
        for ([a, b, c], self_d) in subnets.into_iter().take(2) {
            for d in 1u8..=254u8 {
                if self_d == Some(d) {
                    continue;
                }
                scan_ips.push(std::net::Ipv4Addr::new(a, b, c, d));
            }
        }
        if !scan_ips.is_empty() {
            let arp_hits = Arc::new(Mutex::new(Vec::<(std::net::Ipv4Addr, String)>::new()));
            let chunk_size = scan_ips.len().div_ceil(96).max(1);
            let mut handles = Vec::new();
            for chunk in scan_ips.chunks(chunk_size) {
                let batch = chunk.to_vec();
                let out_ref = arp_hits.clone();
                handles.push(std::thread::spawn(move || {
                    for ip in batch {
                        if let Some(mac) = lookup_arp_mac_for_ip(&ip.to_string()) {
                            if let Ok(mut g) = out_ref.lock() {
                                g.push((ip, mac));
                            }
                        }
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
            let collected = arp_hits.lock().map(|g| g.clone()).unwrap_or_default();
            for (ip, arp_mac) in collected {
                match_pair(&mut matched, ip, &arp_mac);
            }
        }
    }

    matched
        .into_iter()
        .map(|(dev_id, (ip, mac, via_ble))| (dev_id, ip, mac, via_ble))
        .collect()
}

/// Cryptographically verify a Tuya LAN bulb on `ip` across candidate TCP ports (`preferred_port`,
/// standard `6668`, plus fallback `6669`/`6667`), returning the confirmed `(port, protocol_version)`.
pub fn probe_lan_port_and_version(
    ip: &str,
    device_id: &str,
    local_key: &str,
    preferred_port: u16,
) -> Option<(u16, String)> {
    let (host, parsed_p) = crate::config::parse_ip_and_port(ip, preferred_port);
    if host.is_empty() || device_id.trim().is_empty() || local_key.len() != 16 {
        return None;
    }
    let mut ports: Vec<u16> = Vec::new();
    for p in [parsed_p, 6668u16, 6669u16, 6667u16] {
        if p > 0 && !ports.contains(&p) {
            ports.push(p);
        }
    }
    for port in ports {
        let target = format!("{host}:{port}");
        if let Ok(mut client) =
            TuyaLanClient::connect_with_timeout(&target, device_id, local_key, "auto", Duration::from_millis(750))
        {
            let ver = if client.version() == TuyaVersion::V33 {
                client.query_dps().is_ok().then(|| "3.3".to_string())
            } else {
                Some(client.version().as_str().to_string())
            };
            if let Some(v) = ver {
                return Some((port, v));
            }
        }
    }
    None
}

fn detect_local_lan_subnets_multi(hint_ips: &[String]) -> Vec<([u8; 3], Option<u8>)> {
    let mut subnets: Vec<([u8; 3], Option<u8>)> = Vec::new();
    let mut push_sub = |prefix: [u8; 3], self_d: Option<u8>| {
        if let Some(existing) = subnets.iter_mut().find(|(p, _)| *p == prefix) {
            if existing.1.is_none() && self_d.is_some() {
                existing.1 = self_d;
            }
        } else {
            subnets.push((prefix, self_d));
        }
    };

    // 1. Always prioritize previously known bulb subnets (works even when a VPN hijacks the default route!)
    for hint_ip in hint_ips {
        let (clean_host, _) = crate::config::parse_ip_and_port(hint_ip, 6668);
        if let Ok(ip) = clean_host.parse::<std::net::Ipv4Addr>() {
            let oct = ip.octets();
            if oct[0] != 127 && oct[0] != 169 && oct[0] != 0 {
                push_sub([oct[0], oct[1], oct[2]], None);
            }
        }
    }

    // 2. Native Windows IPv4 adapter table: prioritize standard 192.168.x.x physical LANs first,
    //    then 10.x.x.x / 172.16..31.x.x (so Hyper-V 172.17.x.x never crowds out the real home router!).
    let adapters = enumerate_windows_ipv4_adapters();
    for ip in &adapters {
        let oct = ip.octets();
        if oct[0] == 192 && oct[1] == 168 {
            push_sub([oct[0], oct[1], oct[2]], Some(oct[3]));
        }
    }
    let mut secondary_private: Vec<([u8; 3], Option<u8>)> = Vec::new();
    for ip in &adapters {
        let oct = ip.octets();
        if oct[0] == 10 || (oct[0] == 172 && (16..=31).contains(&oct[1])) {
            secondary_private.push(([oct[0], oct[1], oct[2]], Some(oct[3])));
        }
    }

    // 3. Probe private LAN gateways & public route as fallback/supplement
    let mut vpn_fallback: Vec<([u8; 3], Option<u8>)> = Vec::new();
    for target in [
        "192.168.0.1:80",
        "192.168.1.1:80",
        "192.168.2.1:80",
        "192.168.15.1:80",
        "192.168.100.1:80",
        "10.0.0.1:80",
        "172.16.0.1:80",
        "1.1.1.1:53",
        "8.8.8.8:53",
    ] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(SocketAddr::V4(v4)) = sock.local_addr() {
                    let oct = v4.ip().octets();
                    if oct[0] != 127 && oct[0] != 169 && oct[0] != 0 {
                        let pref = [oct[0], oct[1], oct[2]];
                        if oct[0] == 192 && oct[1] == 168 {
                            push_sub(pref, Some(oct[3]));
                        } else if target.starts_with("1.1.") || target.starts_with("8.8.") {
                            vpn_fallback.push((pref, Some(oct[3])));
                        } else if (target.starts_with("10.0.") && oct[0] == 10 && oct[1] == 0)
                            || (target.starts_with("172.16.") && oct[0] == 172 && oct[1] == 16)
                        {
                            push_sub(pref, Some(oct[3]));
                        }
                    }
                }
            }
        }
    }
    for (p, sd) in secondary_private {
        push_sub(p, sd);
    }
    drop(push_sub);
    if subnets.is_empty() {
        for (p, sd) in vpn_fallback {
            if !subnets.iter().any(|(ep, _)| *ep == p) {
                subnets.push((p, sd));
            }
        }
    }
    subnets
}

/// Fast parallel TCP port 6668 subnet sweep (/24) — works even with Windows Firewall (Public profile)
/// blocking UDP broadcasts or an active VPN!
pub fn scan_tcp_6668_subnets_with_hints(hint_ips: &[String]) -> Vec<String> {
    let subnets = detect_local_lan_subnets_multi(hint_ips);
    if subnets.is_empty() {
        return Vec::new();
    }
    let mut addrs: Vec<SocketAddr> = Vec::with_capacity(254 * subnets.len().min(3));
    for ([a, b, c], self_d) in subnets.into_iter().take(3) {
        for d in 1u8..=254u8 {
            if self_d == Some(d) {
                continue;
            }
            addrs.push(SocketAddr::from(([a, b, c, d], 6668)));
        }
    }

    let found = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    // 96 workers (~3 IPs/worker x 450ms timeout => ~1.3s worst-case /24 sweep; reliably wakes Wi-Fi power-save bulbs!)
    let chunk_size = addrs.len().div_ceil(96).max(1);
    let mut handles = Vec::new();

    for chunk in addrs.chunks(chunk_size) {
        let batch: Vec<SocketAddr> = chunk.to_vec();
        let f = found.clone();
        handles.push(std::thread::spawn(move || {
            for sa in batch {
                if TcpStream::connect_timeout(&sa, Duration::from_millis(450)).is_ok() {
                    if let Ok(mut guard) = f.lock() {
                        guard.push(sa.ip().to_string());
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let mut res = found.lock().map(|g| g.clone()).unwrap_or_default();
    res.sort();
    res.dedup();
    res
}

pub fn scan_tcp_6668_subnet_with_hint(hint_ip: &str) -> Vec<String> {
    if hint_ip.trim().is_empty() {
        scan_tcp_6668_subnets_with_hints(&[])
    } else {
        scan_tcp_6668_subnets_with_hints(&[hint_ip.to_string()])
    }
}

pub fn scan_tcp_6668_subnet() -> Vec<String> {
    scan_tcp_6668_subnets_with_hints(&[])
}

pub fn discover_lan_devices(duration_secs: u64) -> Vec<DiscoveredLanDevice> {
    discover_lan_devices_multi(duration_secs, &[], &[])
}

pub fn discover_lan_devices_smart(
    duration_secs: u64,
    known_dev_id: &str,
    known_local_key: &str,
) -> Vec<DiscoveredLanDevice> {
    discover_lan_devices_with_hint(duration_secs, "", known_dev_id, known_local_key)
}

pub fn discover_lan_devices_with_hint(
    duration_secs: u64,
    hint_ip: &str,
    known_dev_id: &str,
    known_local_key: &str,
) -> Vec<DiscoveredLanDevice> {
    let hints: Vec<String> = if hint_ip.trim().is_empty() {
        Vec::new()
    } else {
        vec![hint_ip.trim().to_string()]
    };
    let known: Vec<(String, String)> = if !known_dev_id.trim().is_empty() && known_local_key.len() == 16 {
        vec![(known_dev_id.trim().to_string(), known_local_key.to_string())]
    } else {
        Vec::new()
    };
    discover_lan_devices_multi(duration_secs, &hints, &known)
}

/// Multi-bulb LAN discovery: runs passive UDP 6666/6667/7000 listening IN PARALLEL with the
/// active TCP 6668 subnet sweep across all active local IPv4 subnets & saved bulb hint IPs.
/// Matches TCP 6668 hosts against ALL saved `(device_id, local_key)` pairs and explicitly flags
/// live Tuya TCP 6668 hosts whose Local Key did not match (`auth_mismatch = true`) instead of
/// silently hiding them!
pub fn discover_lan_devices_multi(
    duration_secs: u64,
    hint_ips: &[String],
    known_bulbs: &[(String, String)],
) -> Vec<DiscoveredLanDevice> {
    let hints_owned: Vec<String> = hint_ips
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // Run TCP 6668 subnet sweep concurrently with UDP broadcast listening so even when Windows
    // Firewall (Public profile) blocks inbound UDP, discovery completes in a single fast pass!
    let tcp_handle = std::thread::spawn(move || scan_tcp_6668_subnets_with_hints(&hints_owned));

    let mut sockets: Vec<(u16, UdpSocket)> = Vec::new();
    for port in [6666u16, 6667u16, 7000u16] {
        if let Ok(sock) = UdpSocket::bind(("0.0.0.0", port)) {
            let _ = sock.set_nonblocking(true);
            sockets.push((port, sock));
        }
    }

    let mut found: HashMap<String, DiscoveredLanDevice> = HashMap::new();
    if duration_secs > 0 && !sockets.is_empty() {
        let deadline = Instant::now() + Duration::from_secs(duration_secs.clamp(1, 5));
        let mut buf = [0u8; 4096];

        while Instant::now() < deadline {
            for (port, sock) in &sockets {
                while let Ok((n, addr)) = sock.recv_from(&mut buf) {
                    let src_ip = addr.ip().to_string();
                    if src_ip == "127.0.0.1" {
                        continue;
                    }
                    if let Some(dev) = decode_udp_broadcast(&buf[..n], *port, &src_ip) {
                        found.insert(dev.ip.clone(), dev);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    let tcp_ips = tcp_handle.join().unwrap_or_default();
    let valid_known: Vec<(&str, &str)> = known_bulbs
        .iter()
        .filter(|(id, k)| !id.trim().is_empty() && k.len() == 16)
        .map(|(id, k)| (id.trim(), k.as_str()))
        .collect();

    for ip in tcp_ips {
        if found.contains_key(&ip) {
            continue;
        }
        if !valid_known.is_empty() {
            let mut matched: Option<(String, String)> = None;
            let mut tuya_like_reject = false;
            for &(dev_id, key16) in &valid_known {
                match TuyaLanClient::connect(&ip, dev_id, key16, "auto") {
                    Ok(mut client) => {
                        let ok_ver = if client.version() == TuyaVersion::V33 {
                            client.query_dps().is_ok().then(|| "3.3".to_string())
                        } else {
                            Some(client.version().as_str().to_string())
                        };
                        if let Some(ver) = ok_ver {
                            matched = Some((dev_id.to_string(), ver));
                            break;
                        }
                    }
                    Err(e) => {
                        if e.contains("failed to fill whole buffer")
                            || e.contains("forcibly closed")
                            || e.contains("AES-GCM")
                            || e.contains("HMAC")
                            || e.contains("Unexpected handshake")
                        {
                            tuya_like_reject = true;
                        }
                    }
                }
            }
            if let Some((dev_id, proto_ver)) = matched {
                let wifi_mac = lookup_arp_mac_for_ip(&ip).unwrap_or_default();
                found.insert(
                    ip.clone(),
                    DiscoveredLanDevice {
                        ip,
                        port: 6668,
                        device_id: dev_id,
                        uuid: String::new(),
                        product_key: String::new(),
                        wifi_mac,
                        version: proto_ver,
                        udp_port: 6668,
                        discovery_source: "TCP 6668 sweep".to_string(),
                        auth_mismatch: false,
                    },
                );
            } else if tuya_like_reject {
                let wifi_mac = lookup_arp_mac_for_ip(&ip).unwrap_or_default();
                // Live Tuya TCP 6668 device responded with a handshake rejection — NEVER drop silently!
                found.insert(
                    ip.clone(),
                    DiscoveredLanDevice {
                        ip,
                        port: 6668,
                        device_id: "(Local Key outdated or new bulb)".to_string(),
                        uuid: String::new(),
                        product_key: String::new(),
                        wifi_mac,
                        version: "auto".to_string(),
                        udp_port: 6668,
                        discovery_source: "TCP 6668 sweep".to_string(),
                        auth_mismatch: true,
                    },
                );
            }
        } else {
            let wifi_mac = lookup_arp_mac_for_ip(&ip).unwrap_or_default();
            found.insert(
                ip.clone(),
                DiscoveredLanDevice {
                    ip,
                    port: 6668,
                    device_id: "(fetch via Cloud Setup)".to_string(),
                    uuid: String::new(),
                    product_key: String::new(),
                    wifi_mac,
                    version: "auto".to_string(),
                    udp_port: 6668,
                    discovery_source: "TCP 6668 sweep".to_string(),
                    auth_mismatch: false,
                },
            );
        }
    }

    for dev in found.values_mut() {
        if dev.wifi_mac.is_empty() {
            dev.wifi_mac = lookup_arp_mac_for_ip(&dev.ip).unwrap_or_default();
        }
    }

    let mut list: Vec<DiscoveredLanDevice> = found.into_values().collect();
    list.sort_by(|a, b| a.ip.cmp(&b.ip));
    list
}

/// Complete Cloud-assisted LAN IP & Port resolver for Cloud QR and Tuya Developer devices:
///   1. Direct private RFC1918 IP check (when Cloud reports an intranet IP directly),
///   2. Layer-2 Windows ARP (`GetIpNetTable` + parallel `SendARP`) matching Tuya Developer
///      `factory-infos` `wifi_mac` (exact) OR `ble_mac` (`±2` last byte on Wi-Fi+BLE chips),
///      followed by cryptographic TCP port + protocol probing (`6668` + fallbacks),
///   3. Parallel UDP `6666/6667/7000` + TCP `6668` sweep authenticated with all Cloud `local_key`s!
pub fn discover_lan_for_cloud_bulbs(
    duration_secs: u64,
    targets: &[CloudLanTarget],
) -> Vec<DiscoveredLanDevice> {
    let mut resolved: HashMap<String, DiscoveredLanDevice> = HashMap::new();
    let mut hint_ips: Vec<String> = Vec::new();
    for t in targets {
        let (h, _) = crate::config::parse_ip_and_port(&t.hint_ip, t.preferred_port);
        if !h.is_empty() && !hint_ips.contains(&h) {
            hint_ips.push(h);
        }
    }

    // Layer 1: Direct private IP returned by Cloud (rare non-NAT / enterprise intranet setups)
    for t in targets {
        let (cid_ip, _) = crate::config::parse_ip_and_port(&t.cloud_ip, t.preferred_port);
        if let Ok(v4) = cid_ip.parse::<std::net::Ipv4Addr>() {
            if v4.is_private() && !v4.is_loopback() && !v4.is_link_local() {
                if let Some((port, ver)) =
                    probe_lan_port_and_version(&cid_ip, &t.device_id, &t.local_key, t.preferred_port)
                {
                    let wmac = lookup_arp_mac_for_ip(&cid_ip).unwrap_or_else(|| t.wifi_mac.clone());
                    resolved.insert(
                        t.device_id.to_ascii_lowercase(),
                        DiscoveredLanDevice {
                            ip: cid_ip,
                            port,
                            device_id: t.device_id.clone(),
                            uuid: String::new(),
                            product_key: String::new(),
                            wifi_mac: wmac,
                            version: ver,
                            udp_port: port,
                            discovery_source: "Cloud private IP".to_string(),
                            auth_mismatch: false,
                        },
                    );
                }
            }
        }
    }

    // Layer 2: Cloud Wi-Fi MAC (`factory-infos`) & BLE MAC -> Layer-2 Windows ARP -> LAN IP & Port!
    // Exact Cloud `wifi_mac` matches are authoritative; `ble_mac ± 2` neighbor matches are verified
    // cryptographically with `local_key` (when available) so 2-pack bulbs with sequential MACs never collide!
    let mut exact_mac_queries: Vec<(String, String, bool)> = Vec::new();
    let mut ble_mac_queries: Vec<(String, String, bool)> = Vec::new();
    for t in targets {
        if resolved.contains_key(&t.device_id.to_ascii_lowercase()) || t.device_id.trim().is_empty() {
            continue;
        }
        let wm = crate::config::normalize_mac(&t.wifi_mac);
        if !wm.is_empty() {
            exact_mac_queries.push((t.device_id.clone(), wm, false));
        }
        let bm = crate::config::normalize_mac(&t.ble_mac);
        if !bm.is_empty() {
            ble_mac_queries.push((t.device_id.clone(), bm, true));
        }
    }
    if !exact_mac_queries.is_empty() {
        for (dev_id, ip, arp_mac, _) in resolve_ips_by_macs_via_arp(&exact_mac_queries, &hint_ips) {
            if resolved.contains_key(&dev_id.to_ascii_lowercase()) {
                continue;
            }
            if let Some(t) = targets.iter().find(|x| x.device_id.eq_ignore_ascii_case(&dev_id)) {
                let (port, ver) = if t.local_key.len() == 16 {
                    probe_lan_port_and_version(&ip, &t.device_id, &t.local_key, t.preferred_port)
                        .unwrap_or_else(|| {
                            let def_p = if t.preferred_port == 0 { 6668 } else { t.preferred_port };
                            (def_p, "auto".to_string())
                        })
                } else {
                    let def_p = if t.preferred_port == 0 { 6668 } else { t.preferred_port };
                    (def_p, "auto".to_string())
                };
                resolved.insert(
                    t.device_id.to_ascii_lowercase(),
                    DiscoveredLanDevice {
                        ip,
                        port,
                        device_id: t.device_id.clone(),
                        uuid: String::new(),
                        product_key: String::new(),
                        wifi_mac: arp_mac,
                        version: ver,
                        udp_port: port,
                        discovery_source: "Cloud MAC + ARP".to_string(),
                        auth_mismatch: false,
                    },
                );
            }
        }
    }
    let remaining_ble: Vec<(String, String, bool)> = ble_mac_queries
        .into_iter()
        .filter(|(id, _, _)| !resolved.contains_key(&id.to_ascii_lowercase()))
        .collect();
    if !remaining_ble.is_empty() {
        for (dev_id, ip, arp_mac, _) in resolve_ips_by_macs_via_arp(&remaining_ble, &hint_ips) {
            if resolved.contains_key(&dev_id.to_ascii_lowercase()) {
                continue;
            }
            if let Some(t) = targets.iter().find(|x| x.device_id.eq_ignore_ascii_case(&dev_id)) {
                if t.local_key.len() == 16 {
                    if let Some((port, ver)) =
                        probe_lan_port_and_version(&ip, &t.device_id, &t.local_key, t.preferred_port)
                    {
                        resolved.insert(
                            t.device_id.to_ascii_lowercase(),
                            DiscoveredLanDevice {
                                ip,
                                port,
                                device_id: t.device_id.clone(),
                                uuid: String::new(),
                                product_key: String::new(),
                                wifi_mac: arp_mac,
                                version: ver,
                                udp_port: port,
                                discovery_source: "BLE MAC + ARP".to_string(),
                                auth_mismatch: false,
                            },
                        );
                    }
                } else {
                    let def_p = if t.preferred_port == 0 { 6668 } else { t.preferred_port };
                    resolved.insert(
                        t.device_id.to_ascii_lowercase(),
                        DiscoveredLanDevice {
                            ip,
                            port: def_p,
                            device_id: t.device_id.clone(),
                            uuid: String::new(),
                            product_key: String::new(),
                            wifi_mac: arp_mac,
                            version: "auto".to_string(),
                            udp_port: def_p,
                            discovery_source: "BLE MAC + ARP".to_string(),
                            auth_mismatch: false,
                        },
                    );
                }
            }
        }
    }

    // Layer 3: Parallel UDP 6666/6667/7000 + TCP 6668 sweep authenticated with Cloud local_keys
    // (runs whenever any target is still unresolved, OR when doing an open multi-bulb scan!)
    let unresolved_exists = targets.is_empty()
        || targets
            .iter()
            .any(|t| !t.device_id.trim().is_empty() && !resolved.contains_key(&t.device_id.to_ascii_lowercase()));
    if unresolved_exists {
        let known_pairs: Vec<(String, String)> = targets
            .iter()
            .filter(|t| !t.device_id.trim().is_empty() && t.local_key.len() == 16)
            .map(|t| (t.device_id.trim().to_string(), t.local_key.clone()))
            .collect();
        for mut d in discover_lan_devices_multi(duration_secs, &hint_ips, &known_pairs) {
            let key = if !d.auth_mismatch && !d.device_id.is_empty() && !d.device_id.starts_with('(') {
                d.device_id.to_ascii_lowercase()
            } else {
                format!("ip:{}", d.ip)
            };
            if let Some(existing) = resolved.get_mut(&key) {
                if existing.product_key.is_empty() && !d.product_key.is_empty() {
                    existing.product_key = d.product_key;
                }
                if existing.uuid.is_empty() && !d.uuid.is_empty() {
                    existing.uuid = d.uuid;
                }
                if existing.version == "auto" && d.version != "auto" {
                    existing.version = d.version;
                }
            } else {
                if d.discovery_source == "TCP 6668 sweep" && !known_pairs.is_empty() && !d.auth_mismatch {
                    d.discovery_source = "Cloud Key + TCP 6668".to_string();
                }
                resolved.insert(key, d);
            }
        }
    }

    let mut list: Vec<DiscoveredLanDevice> = resolved.into_values().collect();
    list.sort_by(|a, b| {
        match (a.ip.parse::<Ipv4Addr>(), b.ip.parse::<Ipv4Addr>()) {
            (Ok(ia), Ok(ib)) => ia.cmp(&ib),
            _ => a.ip.cmp(&b.ip),
        }
    });
    list
}

// =========================================================================
// FRAME ENCODE / DECODE FOR v3.3, v3.4, v3.5
// =========================================================================

pub fn encode_55aa_v33(seq: u32, cmd: u32, payload: &[u8]) -> Vec<u8> {
    let len_field = (payload.len() + 8) as u32;
    let mut out = Vec::with_capacity(16 + payload.len() + 8);
    out.extend_from_slice(&PREFIX_55AA.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&cmd.to_be_bytes());
    out.extend_from_slice(&len_field.to_be_bytes());
    out.extend_from_slice(payload);
    let crc = crc32fast::hash(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&SUFFIX_AA55.to_be_bytes());
    out
}

pub fn encode_55aa_v34(seq: u32, cmd: u32, key: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    let ct = aes_ecb_encrypt_pkcs7(key, plain);
    let len_field = (ct.len() + 36) as u32;
    let mut out = Vec::with_capacity(16 + ct.len() + 36);
    out.extend_from_slice(&PREFIX_55AA.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&cmd.to_be_bytes());
    out.extend_from_slice(&len_field.to_be_bytes());
    out.extend_from_slice(&ct);
    let mac = hmac_sha256(key, &out);
    out.extend_from_slice(&mac);
    out.extend_from_slice(&SUFFIX_AA55.to_be_bytes());
    out
}

pub fn encode_6699_v35(seq: u32, cmd: u32, key: &[u8; 16], plain: &[u8], iv12: &[u8; 12]) -> Result<Vec<u8>, String> {
    let body_len = (12 + plain.len() + 16) as u32;
    let mut header = Vec::with_capacity(18);
    header.extend_from_slice(&PREFIX_6699.to_be_bytes());
    header.extend_from_slice(&0u16.to_be_bytes());
    header.extend_from_slice(&seq.to_be_bytes());
    header.extend_from_slice(&cmd.to_be_bytes());
    header.extend_from_slice(&body_len.to_be_bytes());

    let aad = &header[4..18];
    let cipher = Aes128Gcm::new(key.into());
    let ct_and_tag = cipher
        .encrypt(Nonce::from_slice(iv12), Payload { msg: plain, aad })
        .map_err(|_| "AES-GCM encrypt v3.5 failed".to_string())?;

    let mut out = Vec::with_capacity(18 + 12 + ct_and_tag.len() + 4);
    out.extend_from_slice(&header);
    out.extend_from_slice(iv12);
    out.extend_from_slice(&ct_and_tag);
    out.extend_from_slice(&SUFFIX_9966.to_be_bytes());
    Ok(out)
}

#[derive(Debug)]
struct DecodedFrame {
    seq: u32,
    cmd: u32,
    ret_code: u32,
    body: Vec<u8>,
}

fn read_exact_frame(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    let mut head = [0u8; 16];
    stream
        .read_exact(&mut head)
        .map_err(|e| format!("Failed to read TCP header: {e}"))?;
    let prefix = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);

    if prefix == PREFIX_55AA {
        let len_field = u32::from_be_bytes([head[12], head[13], head[14], head[15]]) as usize;
        if !(8..=65536).contains(&len_field) {
            return Err(format!("55AA packet invalid length: {len_field}"));
        }
        let total = 16usize
            .checked_add(len_field)
            .ok_or_else(|| "55AA frame length overflow".to_string())?;
        let mut frame = vec![0u8; total];
        frame[..16].copy_from_slice(&head);
        stream
            .read_exact(&mut frame[16..])
            .map_err(|e| format!("Failed to read 55AA body: {e}"))?;
        Ok(frame)
    } else if prefix == PREFIX_6699 {
        let mut extra2 = [0u8; 2];
        stream
            .read_exact(&mut extra2)
            .map_err(|e| format!("Failed to read 6699 header: {e}"))?;
        let mut hdr18 = [0u8; 18];
        hdr18[..16].copy_from_slice(&head);
        hdr18[16..18].copy_from_slice(&extra2);
        let body_len = u32::from_be_bytes([hdr18[14], hdr18[15], hdr18[16], hdr18[17]]) as usize;
        if !(28..=65536).contains(&body_len) {
            return Err(format!("6699 packet invalid length: {body_len}"));
        }
        let total = 18usize
            .checked_add(body_len)
            .and_then(|v| v.checked_add(4))
            .ok_or_else(|| "6699 frame length overflow".to_string())?;
        let mut frame = vec![0u8; total];
        frame[..18].copy_from_slice(&hdr18);
        stream
            .read_exact(&mut frame[18..])
            .map_err(|e| format!("Failed to read 6699 body: {e}"))?;
        Ok(frame)
    } else {
        Err(format!("Unknown Tuya frame prefix: 0x{prefix:08X}"))
    }
}

fn decode_frame(frame: &[u8], version: TuyaVersion, key: &[u8; 16]) -> Result<DecodedFrame, String> {
    if frame.len() < 20 {
        return Err("Frame too short".to_string());
    }
    let prefix = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]);
    let n = frame.len();
    match version {
        TuyaVersion::V33 => {
            if prefix != PREFIX_55AA || n < 28 {
                return Err("Invalid v3.3 frame".to_string());
            }
            let suffix = u32::from_be_bytes([frame[n - 4], frame[n - 3], frame[n - 2], frame[n - 1]]);
            if suffix != SUFFIX_AA55 {
                return Err(format!("Invalid v3.3 frame suffix: 0x{suffix:08X}"));
            }
            let expected_crc = u32::from_be_bytes([frame[n - 8], frame[n - 7], frame[n - 6], frame[n - 5]]);
            let actual_crc = crc32fast::hash(&frame[..n - 8]);
            if actual_crc != expected_crc {
                return Err(format!("Invalid v3.3 CRC32 (got 0x{expected_crc:08X}, expected 0x{actual_crc:08X})"));
            }
            let seq = u32::from_be_bytes([frame[4], frame[5], frame[6], frame[7]]);
            let cmd = u32::from_be_bytes([frame[8], frame[9], frame[10], frame[11]]);
            let ret_code = u32::from_be_bytes([frame[16], frame[17], frame[18], frame[19]]);
            let enc = &frame[20..n - 8];
            let body = if enc.is_empty() {
                Vec::new()
            } else {
                let raw = if enc.starts_with(b"3.3") && enc.len() >= 15 {
                    &enc[15..]
                } else {
                    enc
                };
                if raw.is_empty() {
                    Vec::new()
                } else {
                    aes_ecb_decrypt_pkcs7(key, raw)?
                }
            };
            Ok(DecodedFrame { seq, cmd, ret_code, body })
        }
        TuyaVersion::V34 => {
            if prefix != PREFIX_55AA || n < 16 + 36 {
                return Err("Invalid v3.4 frame".to_string());
            }
            let suffix = u32::from_be_bytes([frame[n - 4], frame[n - 3], frame[n - 2], frame[n - 1]]);
            if suffix != SUFFIX_AA55 {
                return Err(format!("Invalid v3.4 frame suffix: 0x{suffix:08X}"));
            }
            let seq = u32::from_be_bytes([frame[4], frame[5], frame[6], frame[7]]);
            let cmd = u32::from_be_bytes([frame[8], frame[9], frame[10], frame[11]]);
            let mac_start = n - 36;
            let expected_mac = hmac_sha256(key, &frame[..mac_start]);
            if frame[mac_start..mac_start + 32].ct_eq(&expected_mac).unwrap_u8() == 0 {
                return Err("Invalid v3.4 HMAC-SHA256 (wrong Local Key?)".to_string());
            }
            let ct = &frame[16..mac_start];
            let plain = if ct.is_empty() {
                Vec::new()
            } else {
                aes_ecb_decrypt_pkcs7(key, ct)?
            };
            let (ret_code, rest) = if plain.starts_with(b"{") || plain.starts_with(b"3.4") {
                (0, plain.as_slice())
            } else if plain.len() >= 4 {
                (u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]), &plain[4..])
            } else {
                (0, plain.as_slice())
            };
            let body = if rest.starts_with(b"3.4") && rest.len() >= 15 {
                rest[15..].to_vec()
            } else {
                rest.to_vec()
            };
            Ok(DecodedFrame { seq, cmd, ret_code, body })
        }
        TuyaVersion::V35 => {
            if prefix != PREFIX_6699 || n < 18 + 12 + 16 + 4 {
                return Err("Invalid v3.5 frame".to_string());
            }
            let suffix = u32::from_be_bytes([frame[n - 4], frame[n - 3], frame[n - 2], frame[n - 1]]);
            if suffix != SUFFIX_9966 {
                return Err(format!("Invalid v3.5 frame suffix: 0x{suffix:08X}"));
            }
            let seq = u32::from_be_bytes([frame[6], frame[7], frame[8], frame[9]]);
            let cmd = u32::from_be_bytes([frame[10], frame[11], frame[12], frame[13]]);
            let aad = &frame[4..18];
            let iv = &frame[18..30];
            let ct_and_tag = &frame[30..n - 4];
            let cipher = Aes128Gcm::new(key.into());
            let plain = cipher
                .decrypt(Nonce::from_slice(iv), Payload { msg: ct_and_tag, aad })
                .map_err(|_| "AES-GCM decrypt v3.5 failed (wrong Local Key?)".to_string())?;
            let (ret_code, rest) = if plain.starts_with(b"{") || plain.starts_with(b"3.5") {
                (0, plain.as_slice())
            } else if plain.len() >= 4 {
                (u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]), &plain[4..])
            } else {
                (0, plain.as_slice())
            };
            let body = if rest.starts_with(b"3.5") && rest.len() >= 15 {
                rest[15..].to_vec()
            } else {
                rest.to_vec()
            };
            Ok(DecodedFrame { seq, cmd, ret_code, body })
        }
    }
}

// =========================================================================
// HIGH-LEVEL LOCAL LAN CLIENT (AUTO-NEGOTIATES v3.3 / v3.4 / v3.5)
// =========================================================================

pub struct TuyaLanClient {
    stream: TcpStream,
    version: TuyaVersion,
    device_id: String,
    session_key: Zeroizing<[u8; 16]>,
    seq: u32,
}

impl TuyaLanClient {
    pub fn connect(ip: &str, device_id: &str, local_key: &str, version_hint: &str) -> Result<Self, String> {
        Self::connect_with_timeout(ip, device_id, local_key, version_hint, Duration::from_secs(3))
    }

    pub fn connect_with_timeout(
        ip: &str,
        device_id: &str,
        local_key: &str,
        version_hint: &str,
        connect_timeout: Duration,
    ) -> Result<Self, String> {
        let key16 = Zeroizing::new(key16_from_str(local_key)?);
        let versions: Vec<TuyaVersion> = match TuyaVersion::from_str_opt(version_hint) {
            Some(v) => vec![v],
            None => vec![TuyaVersion::V35, TuyaVersion::V34, TuyaVersion::V33],
        };

        let mut last_err = String::new();
        for ver in versions {
            match Self::connect_with_version(ip, device_id, &key16, ver, connect_timeout) {
                Ok(c) => return Ok(c),
                Err(e) => {
                    let is_unreachable = e.starts_with("Invalid IP address:")
                        || e.starts_with("TCP connect ");
                    let is_auth_rejection = e.contains("AES-GCM decrypt v3.5 failed")
                        || e.contains("Handshake randA HMAC verification failed")
                        || e.contains("Invalid v3.4 HMAC-SHA256");
                    last_err = format!("v{}: {e}", ver.as_str());
                    if is_unreachable || is_auth_rejection {
                        break;
                    }
                }
            }
        }
        let (host, port) = crate::config::parse_ip_and_port(ip, 6668);
        Err(format!("Could not connect to {host}:{port} ({last_err})"))
    }

    fn connect_with_version(
        ip: &str,
        device_id: &str,
        local_key: &[u8; 16],
        version: TuyaVersion,
        connect_timeout: Duration,
    ) -> Result<Self, String> {
        let (host, port) = crate::config::parse_ip_and_port(ip, 6668);
        let addr_str = format!("{host}:{port}");
        let sock_addr: SocketAddr = addr_str
            .parse()
            .map_err(|_| format!("Invalid IP address: '{ip}'"))?;
        let mut stream = TcpStream::connect_timeout(&sock_addr, connect_timeout)
            .map_err(|e| format!("TCP connect {addr_str} failed: {e}"))?;
        let _ = stream.set_nodelay(true); // Eliminate ~200ms Nagle + Delayed ACK stall between handshake & command!
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

        let mut seq = 1u32;
        let session_key = match version {
            TuyaVersion::V33 => *local_key,
            TuyaVersion::V34 | TuyaVersion::V35 => {
                let rand_a = Zeroizing::new(csprng_array::<16>()?);

                let pkt1 = if version == TuyaVersion::V34 {
                    encode_55aa_v34(seq, CMD_SESS_KEY_NEG_START, local_key, &*rand_a)
                } else {
                    let iv = csprng_array::<12>()?;
                    encode_6699_v35(seq, CMD_SESS_KEY_NEG_START, local_key, &*rand_a, &iv)?
                };
                seq += 1;
                stream.write_all(&pkt1).map_err(|e| format!("Handshake step 1 failed: {e}"))?;

                let raw_resp = read_exact_frame(&mut stream).map_err(|e| {
                    if e.contains("failed to fill whole buffer") || e.contains("forcibly closed") {
                        format!(
                            "{e} — bulb closed connection during handshake (Local Key may be outdated after re-pairing; refresh keys in [Cloud / QR Setup])"
                        )
                    } else {
                        e
                    }
                })?;
                let resp = decode_frame(&raw_resp, version, local_key)?;
                if resp.cmd != CMD_SESS_KEY_NEG_RESP || resp.body.len() < 48 {
                    return Err(format!(
                        "Unexpected handshake step 2 reply (cmd=0x{:X}, len={})",
                        resp.cmd,
                        resp.body.len()
                    ));
                }
                let mut rand_b = Zeroizing::new([0u8; 16]);
                rand_b.copy_from_slice(&resp.body[..16]);
                let dev_hmac = &resp.body[16..48];
                let expected_a = hmac_sha256(local_key, &*rand_a);
                if dev_hmac.ct_eq(&expected_a).unwrap_u8() == 0 {
                    return Err("Handshake randA HMAC verification failed (wrong Local Key)".to_string());
                }

                let hmac_b = Zeroizing::new(hmac_sha256(local_key, &*rand_b));
                let pkt3 = if version == TuyaVersion::V34 {
                    encode_55aa_v34(seq, CMD_SESS_KEY_NEG_FINISH, local_key, &*hmac_b)
                } else {
                    let iv = csprng_array::<12>()?;
                    encode_6699_v35(seq, CMD_SESS_KEY_NEG_FINISH, local_key, &*hmac_b, &iv)?
                };
                drop(hmac_b);
                seq += 1;
                stream.write_all(&pkt3).map_err(|e| format!("Handshake step 3 failed: {e}"))?;

                let mut xored = Zeroizing::new([0u8; 16]);
                for i in 0..16 {
                    xored[i] = rand_a[i] ^ rand_b[i];
                }
                if version == TuyaVersion::V34 {
                    aes_ecb_encrypt_block(local_key, &xored)
                } else {
                    // Verified directly from TuyaOpen tuya_lan.c lines 776-792!
                    let cipher = Aes128Gcm::new(local_key.into());
                    let enc = Zeroizing::new(
                        cipher
                            .encrypt(Nonce::from_slice(&rand_a[..12]), Payload { msg: &*xored, aad: &[] })
                            .map_err(|_| "Failed to derive v3.5 session_key".to_string())?,
                    );
                    let mut sk = [0u8; 16];
                    sk.copy_from_slice(&enc[..16]);
                    sk
                }
            }
        };

        Ok(Self {
            stream,
            version,
            device_id: device_id.to_string(),
            session_key: Zeroizing::new(session_key),
            seq,
        })
    }

    pub fn version(&self) -> TuyaVersion {
        self.version
    }

    /// Non-blocking peek for unsolicited real-time push frames (e.g. `CMD_STATUS` `0x08`) sent by
    /// the bulb whenever its state changes externally (Tuya mobile app, Alexa/Google, wall switch).
    /// Returns `Ok(None)` immediately (zero network traffic) when no bytes are queued,
    /// `Ok(Some(dps))` when one or more push frames delivered live DP updates,
    /// or `Err` if the peer closed the TCP socket or decryption failed.
    pub fn poll_unsolicited_dps(&mut self) -> Result<Option<Map<String, Value>>, String> {
        let mut merged = Map::new();
        for _ in 0..8 {
            let mut peek_b = [0u8; 1];
            let _ = self.stream.set_nonblocking(true);
            let peek_res = self.stream.peek(&mut peek_b);
            let _ = self.stream.set_nonblocking(false);
            match peek_res {
                Ok(0) => return Err("Peer closed pooled LAN socket".to_string()),
                Ok(_) => {
                    let _ = self.stream.set_read_timeout(Some(Duration::from_millis(150)));
                    let raw = read_exact_frame(&mut self.stream)?;
                    let resp = decode_frame(&raw, self.version, &self.session_key)?;
                    if resp.ret_code == 0
                        && !resp.body.is_empty()
                        && matches!(
                            resp.cmd,
                            CMD_STATUS | CMD_DP_QUERY | CMD_DP_QUERY_NEW | CMD_CONTROL | CMD_CONTROL_NEW
                        )
                    {
                        if let Ok(dps) = extract_dps_from_json(&resp.body) {
                            for (k, v) in dps {
                                merged.insert(k, v);
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Pooled LAN socket peek failed: {e}")),
            }
        }
        if merged.is_empty() {
            Ok(None)
        } else {
            Ok(Some(merged))
        }
    }

    /// Sends a lightweight `CMD_HEARTBEAT` (`0x09`) keep-alive frame to keep the LAN TCP session
    /// alive for instant `CMD_STATUS` (`0x08`) push notifications, returning any push DPs received.
    pub fn send_heartbeat(&mut self) -> Result<Option<Map<String, Value>>, String> {
        let mut merged = self.poll_unsolicited_dps()?.unwrap_or_default();
        let req_seq = self.seq;
        let pkt = match self.version {
            TuyaVersion::V33 => encode_55aa_v33(req_seq, CMD_HEARTBEAT, &[]),
            TuyaVersion::V34 => encode_55aa_v34(req_seq, CMD_HEARTBEAT, &self.session_key, &[]),
            TuyaVersion::V35 => {
                let iv = csprng_array::<12>()?;
                encode_6699_v35(req_seq, CMD_HEARTBEAT, &self.session_key, &[], &iv)?
            }
        };
        self.seq = self.seq.wrapping_add(1);
        self.stream
            .write_all(&pkt)
            .map_err(|e| format!("HEARTBEAT send failed: {e}"))?;

        let _ = self.stream.set_read_timeout(Some(Duration::from_millis(700)));
        for _ in 0..4 {
            let raw = match read_exact_frame(&mut self.stream) {
                Ok(r) => r,
                Err(_) => {
                    // Some minimal Tuya firmwares don't reply to empty 0x09 heartbeats:
                    // fall back cleanly to a fast DP_QUERY on this same socket!
                    let q = self.query_dps()?;
                    for (k, v) in q {
                        merged.insert(k, v);
                    }
                    break;
                }
            };
            let resp = decode_frame(&raw, self.version, &self.session_key)?;
            if resp.ret_code == 0 && !resp.body.is_empty() {
                if let Ok(dps) = extract_dps_from_json(&resp.body) {
                    for (k, v) in dps {
                        merged.insert(k, v);
                    }
                }
            }
            if resp.cmd == CMD_HEARTBEAT || resp.seq == req_seq {
                break;
            }
        }
        if merged.is_empty() {
            Ok(None)
        } else {
            Ok(Some(merged))
        }
    }

    /// Frame-aware drain of unsolicited async push frames (e.g. CMD_STATUS 0x08) waiting in the socket buffer.
    /// Returns `Err` immediately if the peer already closed the TCP connection (`peek == 0`), so the pool reconnects cleanly.
    fn drain_stale(&mut self) -> Result<(), String> {
        for _ in 0..8 {
            let mut peek_b = [0u8; 1];
            let _ = self.stream.set_nonblocking(true);
            let peek_res = self.stream.peek(&mut peek_b);
            let _ = self.stream.set_nonblocking(false);
            match peek_res {
                Ok(0) => return Err("Peer closed pooled LAN socket".to_string()),
                Ok(_) => {
                    let _ = self.stream.set_read_timeout(Some(Duration::from_millis(120)));
                    let _ = read_exact_frame(&mut self.stream)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Pooled LAN socket check failed: {e}")),
            }
        }
        Ok(())
    }

    pub fn query_dps(&mut self) -> Result<Map<String, Value>, String> {
        self.drain_stale()?;
        let _ = self.stream.set_read_timeout(Some(Duration::from_millis(2500)));
        let now = unix_secs();
        let req_seq = self.seq;
        let expected_cmd = match self.version {
            TuyaVersion::V33 => CMD_DP_QUERY,
            TuyaVersion::V34 | TuyaVersion::V35 => CMD_DP_QUERY_NEW,
        };
        let pkt = match self.version {
            TuyaVersion::V33 => {
                let json = serde_json::json!({
                    "gwId": self.device_id,
                    "devId": self.device_id,
                    "uid": self.device_id,
                    "t": now.to_string(),
                })
                .to_string();
                let enc = aes_ecb_encrypt_pkcs7(&self.session_key, json.as_bytes());
                encode_55aa_v33(req_seq, CMD_DP_QUERY, &enc)
            }
            TuyaVersion::V34 => encode_55aa_v34(req_seq, CMD_DP_QUERY_NEW, &self.session_key, b"{}"),
            TuyaVersion::V35 => {
                let iv = csprng_array::<12>()?;
                encode_6699_v35(req_seq, CMD_DP_QUERY_NEW, &self.session_key, b"{}", &iv)?
            }
        };
        self.seq = self.seq.wrapping_add(1);
        self.stream.write_all(&pkt).map_err(|e| format!("DP_QUERY send failed: {e}"))?;

        let mut fallback_dps: Option<Map<String, Value>> = None;
        for _ in 0..5 {
            let raw = match read_exact_frame(&mut self.stream) {
                Ok(r) => r,
                Err(e) => {
                    if let Some(fb) = fallback_dps {
                        return Ok(fb);
                    }
                    return Err(e);
                }
            };
            let resp = decode_frame(&raw, self.version, &self.session_key)?;
            let is_matching = resp.seq == req_seq || resp.cmd == expected_cmd;
            if is_matching && resp.ret_code != 0 && resp.body.is_empty() {
                return Err(format!("Bulb returned error ret_code={}", resp.ret_code));
            }
            if !resp.body.is_empty() {
                let parsed = extract_dps_from_json(&resp.body)?;
                if is_matching {
                    return Ok(parsed);
                }
                if !parsed.is_empty() {
                    fallback_dps = Some(parsed);
                    let _ = self.stream.set_read_timeout(Some(Duration::from_millis(250)));
                }
            }
        }
        Ok(fallback_dps.unwrap_or_default())
    }

    pub fn set_dps(&mut self, dps: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        self.drain_stale()?;
        let now = unix_secs();
        let req_seq = self.seq;
        let expected_cmd = match self.version {
            TuyaVersion::V33 => CMD_CONTROL,
            TuyaVersion::V34 | TuyaVersion::V35 => CMD_CONTROL_NEW,
        };
        let pkt = match self.version {
            TuyaVersion::V33 => {
                let json = serde_json::json!({
                    "devId": self.device_id,
                    "uid": self.device_id,
                    "t": now.to_string(),
                    "dps": dps,
                })
                .to_string();
                let enc = aes_ecb_encrypt_pkcs7(&self.session_key, json.as_bytes());
                let mut payload = Vec::with_capacity(15 + enc.len());
                payload.extend_from_slice(b"3.3");
                payload.extend_from_slice(&[0u8; 12]);
                payload.extend_from_slice(&enc);
                encode_55aa_v33(req_seq, CMD_CONTROL, &payload)
            }
            TuyaVersion::V34 => {
                let json = serde_json::json!({
                    "protocol": 5,
                    "t": now,
                    "data": { "dps": dps },
                })
                .to_string();
                let mut plain = Vec::with_capacity(15 + json.len());
                plain.extend_from_slice(b"3.4");
                plain.extend_from_slice(&[0u8; 12]);
                plain.extend_from_slice(json.as_bytes());
                encode_55aa_v34(req_seq, CMD_CONTROL_NEW, &self.session_key, &plain)
            }
            TuyaVersion::V35 => {
                let json = serde_json::json!({
                    "protocol": 5,
                    "t": now,
                    "data": { "dps": dps },
                })
                .to_string();
                let mut plain = Vec::with_capacity(15 + json.len());
                plain.extend_from_slice(b"3.5");
                plain.extend_from_slice(&[0u8; 12]);
                plain.extend_from_slice(json.as_bytes());
                let iv = csprng_array::<12>()?;
                encode_6699_v35(req_seq, CMD_CONTROL_NEW, &self.session_key, &plain, &iv)?
            }
        };
        self.seq = self.seq.wrapping_add(1);
        self.stream.write_all(&pkt).map_err(|e| format!("CONTROL send failed: {e}"))?;

        // Step 1: REQUIRE a valid decrypted ACK/status frame matching our CONTROL request (up to 1200ms).
        // Skip unsolicited CMD_STATUS (0x08) frames with a different seq while collecting their DPs.
        let _ = self.stream.set_read_timeout(Some(Duration::from_millis(1200)));
        let mut confirmed = Map::new();
        let mut got_ack = false;
        for _ in 0..4 {
            let raw1 = read_exact_frame(&mut self.stream)?;
            let resp1 = decode_frame(&raw1, self.version, &self.session_key)?;
            let is_ack = resp1.seq == req_seq || resp1.cmd == expected_cmd;
            if is_ack {
                if resp1.ret_code != 0 {
                    return Err(format!("Bulb rejected CONTROL command (ret_code={})", resp1.ret_code));
                }
                if !resp1.body.is_empty() {
                    if let Ok(pushed) = extract_dps_from_json(&resp1.body) {
                        for (k, v) in pushed {
                            confirmed.insert(k, v);
                        }
                    }
                }
                got_ack = true;
                break;
            }
            // Unsolicited push (e.g. 0x08) from an earlier transition: merge DPs & keep reading for our ACK
            if resp1.ret_code == 0 && !resp1.body.is_empty() {
                if let Ok(pushed) = extract_dps_from_json(&resp1.body) {
                    for (k, v) in pushed {
                        confirmed.insert(k, v);
                    }
                }
            }
        }
        if !got_ack {
            return Err("Did not receive CONTROL ACK frame from bulb".to_string());
        }

        // Step 2: If Frame 1 was an empty ACK (standard Tuya v3.4/v3.5 behavior) or did not include
        // the requested DPs yet, wait briefly (~160ms) for the immediate CMD_STATUS (0x08) push frame.
        let requested_confirmed = |m: &Map<String, Value>| {
            !m.is_empty() && dps.keys().all(|k| m.contains_key(k))
        };
        if !requested_confirmed(&confirmed) {
            let _ = self.stream.set_read_timeout(Some(Duration::from_millis(160)));
            if let Ok(raw2) = read_exact_frame(&mut self.stream) {
                if let Ok(resp2) = decode_frame(&raw2, self.version, &self.session_key) {
                    if !resp2.body.is_empty() {
                        if let Ok(pushed) = extract_dps_from_json(&resp2.body) {
                            for (k, v) in pushed {
                                confirmed.insert(k, v);
                            }
                        }
                    }
                }
            }
        }

        // Step 3: If the bulb only sent an empty ACK (e.g. already in that state or firmware doesn't push),
        // verify the real hardware state via a fast DP_QUERY on this exact same persistent socket (~20ms)!
        if !requested_confirmed(&confirmed) {
            let queried = self.query_dps()?;
            for (k, v) in queried {
                confirmed.insert(k, v);
            }
        }
        if confirmed.is_empty() {
            // Rare minimal firmware that ACKed ret_code=0 and returned empty DP_QUERY map
            confirmed = dps.clone();
        }

        Ok(confirmed)
    }
}

// =========================================================================
// PERSISTENT PER-DEVICE LAN CONNECTION POOL (25s AUTO-IDLE + PARALLEL SAFE)
// =========================================================================

const LAN_IDLE_TTL: Duration = Duration::from_secs(25);
const LAN_POOL_MAX_DEVICES: usize = 32;

struct PooledLan {
    client: TuyaLanClient,
    ip: String,
    device_id: String,
    local_key_hash: [u8; 32],
    last_used: Instant,
}

fn hash_local_key(local_key: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&sha2::Sha256::digest(local_key.as_bytes()));
    out
}

fn pool_key(device_id: &str, ip: &str) -> String {
    let id = device_id.trim();
    if !id.is_empty() {
        format!("id:{}", id.to_ascii_lowercase())
    } else {
        format!("ip:{}", ip.trim())
    }
}

static LAN_POOL: OnceLock<Mutex<HashMap<String, PooledLan>>> = OnceLock::new();
static LAN_DEVICE_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
static LAN_REAPER_ACTIVE: AtomicBool = AtomicBool::new(false);

fn lan_pool() -> &'static Mutex<HashMap<String, PooledLan>> {
    LAN_POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

fn device_op_lock(device_id: &str, ip: &str) -> Arc<Mutex<()>> {
    let key = pool_key(device_id, ip);
    let mut map = LAN_DEVICE_LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if map.len() >= 64 && !map.contains_key(&key) {
        map.retain(|_, v| Arc::strong_count(v) > 1);
    }
    Arc::clone(map.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

fn ensure_lan_reaper_running() {
    if LAN_REAPER_ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(10));
                let mut g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
                g.retain(|_, entry| entry.last_used.elapsed() < LAN_IDLE_TTL);
                if g.is_empty() {
                    LAN_REAPER_ACTIVE.store(false, Ordering::Release);
                    break;
                }
            }
        });
    }
}

/// Immediately release all cached persistent LAN TCP sockets (e.g. when switching Via to Cloud/BLE or exiting).
pub fn close_pooled_lan() {
    let mut g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
    g.clear();
}

/// Release the cached persistent LAN TCP socket for a single device (leaving other bulbs' sessions warm).
pub fn close_pooled_lan_for(device_id: &str) {
    let key = pool_key(device_id, "");
    let mut g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
    g.remove(&key);
}

fn take_pooled_with_ts(ip: &str, device_id: &str, local_key: &str) -> Option<(TuyaLanClient, Instant)> {
    let key = pool_key(device_id, ip);
    let key_hash = hash_local_key(local_key);
    let mut g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
    let entry = g.remove(&key)?;
    let matches = entry.ip == ip
        && entry.device_id == device_id
        && entry.local_key_hash.ct_eq(&key_hash).unwrap_u8() == 1
        && entry.last_used.elapsed() < LAN_IDLE_TTL;
    if matches {
        Some((entry.client, entry.last_used))
    } else {
        None
    }
}

fn take_pooled_if_match(ip: &str, device_id: &str, local_key: &str) -> Option<TuyaLanClient> {
    take_pooled_with_ts(ip, device_id, local_key).map(|(c, _)| c)
}

fn store_pooled_with_ts(ip: &str, device_id: &str, local_key: &str, client: TuyaLanClient, last_used: Instant) {
    let key = pool_key(device_id, ip);
    let key_hash = hash_local_key(local_key);
    {
        let mut g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
        if g.len() >= LAN_POOL_MAX_DEVICES && !g.contains_key(&key) {
            if let Some(oldest_k) = g
                .iter()
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
            {
                g.remove(&oldest_k);
            }
        }
        g.insert(
            key,
            PooledLan {
                client,
                ip: ip.to_string(),
                device_id: device_id.to_string(),
                local_key_hash: key_hash,
                last_used,
            },
        );
    }
    ensure_lan_reaper_running();
}

fn store_pooled(ip: &str, device_id: &str, local_key: &str, client: TuyaLanClient) {
    store_pooled_with_ts(ip, device_id, local_key, client, Instant::now());
}

/// Returns `true` if a warm persistent LAN socket is currently open in the pool for this bulb.
pub fn has_pooled_lan_conn(ip: &str, device_id: &str, local_key: &str) -> bool {
    let ip_trim = ip.trim();
    if ip_trim.is_empty() || local_key.len() != 16 {
        return false;
    }
    let key = pool_key(device_id, ip_trim);
    let key_hash = hash_local_key(local_key);
    let g = lan_pool().lock().unwrap_or_else(|e| e.into_inner());
    g.get(&key).is_some_and(|e| {
        e.ip == ip_trim
            && e.device_id == device_id
            && e.local_key_hash.ct_eq(&key_hash).unwrap_u8() == 1
            && e.last_used.elapsed() < LAN_IDLE_TTL
    })
}

/// Return type for non-blocking background LAN live-sync operations (`Ok(Some((dps, proto_ver)))`).
pub type LanLivePollResult = Result<Option<(Map<String, Value>, String)>, String>;

/// Contention-free, zero-packet non-blocking peek for unsolicited `CMD_STATUS` (`0x08`) push DPs
/// on an already-open pooled LAN TCP socket.
/// Returns `None` if a user command is currently in flight or no pooled socket is open.
pub fn try_peek_pooled_push(
    ip: &str,
    device_id: &str,
    local_key: &str,
) -> Option<LanLivePollResult> {
    let ip_trim = ip.trim();
    if ip_trim.is_empty() || local_key.len() != 16 {
        return None;
    }
    let dev_lock = device_op_lock(device_id, ip_trim);
    let _op_guard = dev_lock.try_lock().ok()?;
    let (mut client, prev_ts) = take_pooled_with_ts(ip_trim, device_id, local_key)?;
    match client.poll_unsolicited_dps() {
        Ok(Some(dps)) => {
            let ver = client.version().as_str().to_string();
            store_pooled(ip_trim, device_id, local_key, client);
            Some(Ok(Some((dps, ver))))
        }
        Ok(None) => {
            store_pooled_with_ts(ip_trim, device_id, local_key, client, prev_ts);
            Some(Ok(None))
        }
        Err(e) => Some(Err(e)),
    }
}

/// Contention-free background LAN live-sync tick (never blocks user commands and never runs
/// slow subnet sweeps):
/// - If a pooled socket is open: sends `CMD_HEARTBEAT` (`0x09`) or `DP_QUERY` (`force_query`).
/// - If no pooled socket is open: connects quickly (1.2s timeout) + `DP_QUERY` to establish the
///   persistent push channel.
pub fn try_live_sync_lan_bulb(
    ip: &str,
    device_id: &str,
    local_key: &str,
    version_hint: &str,
    force_query: bool,
) -> Option<LanLivePollResult> {
    let ip_trim = ip.trim();
    if ip_trim.is_empty() || device_id.trim().is_empty() || local_key.len() != 16 {
        return None;
    }
    let dev_lock = device_op_lock(device_id, ip_trim);
    let _op_guard = dev_lock.try_lock().ok()?;

    if let Some(mut client) = take_pooled_if_match(ip_trim, device_id, local_key) {
        let res = if force_query {
            client.query_dps().map(Some)
        } else {
            client.send_heartbeat()
        };
        if let Ok(dps_opt) = res {
            let ver = client.version().as_str().to_string();
            store_pooled(ip_trim, device_id, local_key, client);
            return Some(Ok(dps_opt.map(|d| (d, ver))));
        }
        // Dropped socket -> fall through to a single fast reconnect
    }

    match TuyaLanClient::connect_with_timeout(
        ip_trim,
        device_id,
        local_key,
        version_hint,
        Duration::from_millis(1200),
    )
    .and_then(|mut c| {
        let dps = c.query_dps()?;
        Ok((c, dps))
    }) {
        Ok((client, dps)) => {
            let ver = client.version().as_str().to_string();
            store_pooled(ip_trim, device_id, local_key, client);
            Some(Ok(Some((dps, ver))))
        }
        Err(e) => Some(Err(e)),
    }
}

/// Result of a pooled LAN operation (including automatic DHCP IP change recovery).
#[derive(Clone, Debug)]
pub struct LanOpResult {
    pub dps: Map<String, Value>,
    pub version: String,
    pub resolved_ip: String,
    pub reused_conn: bool,
    pub ip_changed: bool,
    pub elapsed_ms: u128,
}

fn try_rediscover_ip(old_ip: &str, device_id: &str, local_key: &str) -> Option<(String, String)> {
    if device_id.trim().is_empty() {
        return None;
    }
    let (old_host, _) = crate::config::parse_ip_and_port(old_ip, 6668);
    // Pass old_host as subnet hint & jump directly to verified TCP 6668 sweep on the real LAN subnet (fast ~1.5s, VPN-safe!)
    let devs = discover_lan_devices_with_hint(0, &old_host, device_id, local_key);
    let found = devs
        .iter()
        .find(|d| !d.auth_mismatch && d.device_id == device_id && !d.ip.is_empty() && d.ip != old_host)
        .or_else(|| {
            if old_host.is_empty() {
                devs.iter().find(|d| !d.auth_mismatch && !d.ip.is_empty())
            } else {
                None
            }
        })?;
    Some((found.ip.clone(), found.version.clone()))
}

fn pooled_exec<F>(
    ip: &str,
    device_id: &str,
    local_key: &str,
    version_hint: &str,
    mut op: F,
) -> Result<LanOpResult, String>
where
    F: FnMut(&mut TuyaLanClient) -> Result<Map<String, Value>, String>,
{
    let dev_lock = device_op_lock(device_id, ip);
    let _op_guard = dev_lock.lock().unwrap_or_else(|e| e.into_inner());
    let t0 = Instant::now();
    let ip_trim = ip.trim();
    if !ip_trim.is_empty() {
        if let Some(mut client) = take_pooled_if_match(ip_trim, device_id, local_key) {
            if let Ok(dps) = op(&mut client) {
                let ver = client.version().as_str().to_string();
                store_pooled(ip_trim, device_id, local_key, client);
                return Ok(LanOpResult {
                    dps,
                    version: ver,
                    resolved_ip: ip_trim.to_string(),
                    reused_conn: true,
                    ip_changed: false,
                    elapsed_ms: t0.elapsed().as_millis(),
                });
            }
            // Stale/dropped/timed-out socket -> fall through to clean reconnect & retry
        }
        match TuyaLanClient::connect(ip_trim, device_id, local_key, version_hint)
            .and_then(|mut c| {
                let dps = op(&mut c)?;
                Ok((c, dps))
            }) {
            Ok((client, dps)) => {
                let ver = client.version().as_str().to_string();
                store_pooled(ip_trim, device_id, local_key, client);
                return Ok(LanOpResult {
                    dps,
                    version: ver,
                    resolved_ip: ip_trim.to_string(),
                    reused_conn: false,
                    ip_changed: false,
                    elapsed_ms: t0.elapsed().as_millis(),
                });
            }
            Err(first_err) => {
                // Automatic DHCP IP change recovery: if the bulb moved to a new IP on the subnet, find & reconnect!
                if let Some((new_ip, new_ver)) = try_rediscover_ip(ip_trim, device_id, local_key) {
                    let hint = if new_ver != "auto" { new_ver.as_str() } else { version_hint };
                    if let Ok(mut client) = TuyaLanClient::connect(&new_ip, device_id, local_key, hint) {
                        if let Ok(dps) = op(&mut client) {
                            let ver = client.version().as_str().to_string();
                            store_pooled(&new_ip, device_id, local_key, client);
                            return Ok(LanOpResult {
                                dps,
                                version: ver,
                                resolved_ip: new_ip,
                                reused_conn: false,
                                ip_changed: true,
                                elapsed_ms: t0.elapsed().as_millis(),
                            });
                        }
                    }
                }
                return Err(first_err);
            }
        }
    }

    // Empty IP configured -> try discovering bulb by Device ID automatically!
    let (new_ip, new_ver) = try_rediscover_ip("", device_id, local_key)
        .ok_or_else(|| "LAN IP is empty and bulb was not found on local subnet.".to_string())?;
    let hint = if new_ver != "auto" { new_ver.as_str() } else { version_hint };
    let mut client = TuyaLanClient::connect(&new_ip, device_id, local_key, hint)?;
    let dps = op(&mut client)?;
    let ver = client.version().as_str().to_string();
    store_pooled(&new_ip, device_id, local_key, client);
    Ok(LanOpResult {
        dps,
        version: ver,
        resolved_ip: new_ip,
        reused_conn: false,
        ip_changed: true,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}

/// Send DPs over LAN using persistent session pool (auto-reconnects on drop/timeout + auto-recovers DHCP IP changes).
pub fn pooled_set_dps(
    ip: &str,
    device_id: &str,
    local_key: &str,
    version_hint: &str,
    dps: &Map<String, Value>,
) -> Result<LanOpResult, String> {
    pooled_exec(ip, device_id, local_key, version_hint, |c| c.set_dps(dps))
}

/// Query live DPs over LAN using persistent session pool (auto-reconnects + auto-recovers DHCP IP changes).
pub fn pooled_query_dps(
    ip: &str,
    device_id: &str,
    local_key: &str,
    version_hint: &str,
) -> Result<LanOpResult, String> {
    pooled_exec(ip, device_id, local_key, version_hint, |c| c.query_dps())
}

fn extract_dps_from_json(body: &[u8]) -> Result<Map<String, Value>, String> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    let s = String::from_utf8_lossy(body);
    let trimmed = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if trimmed.is_empty() {
        return Ok(Map::new());
    }
    let val: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(first_err) => {
            // Some Tuya v3.4/v3.5 unsolicited CMD_STATUS frames carry a variable binary prefix before '{'
            if let Some(pos) = trimmed.find('{') {
                serde_json::from_str(&trimmed[pos..])
                    .map_err(|_| format!("Invalid JSON response ('{trimmed}'): {first_err}"))?
            } else {
                return Err(format!("Invalid JSON response ('{trimmed}'): {first_err}"));
            }
        }
    };
    if let Some(m) = val.get("dps").and_then(|v| v.as_object()) {
        return Ok(m.clone());
    }
    if let Some(m) = val
        .get("data")
        .and_then(|d| d.get("dps"))
        .and_then(|v| v.as_object())
    {
        return Ok(m.clone());
    }
    Ok(Map::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_v33_v34_v35_roundtrip() {
        let key = *b"0123456789abcdef";

        // v3.3
        let pt = b"{\"dps\":{\"20\":true}}";
        let enc = aes_ecb_encrypt_pkcs7(&key, pt);
        let mut payload = vec![0u8; 4]; // retcode=0
        payload.extend_from_slice(b"3.3");
        payload.extend_from_slice(&[0u8; 12]);
        payload.extend_from_slice(&enc);
        let frame33 = encode_55aa_v33(1, CMD_DP_QUERY, &payload);
        let dec33 = decode_frame(&frame33, TuyaVersion::V33, &key).unwrap();
        assert_eq!(dec33.body, pt);

        // v3.4
        let mut p34 = vec![0u8; 4];
        p34.extend_from_slice(b"3.4");
        p34.extend_from_slice(&[0u8; 12]);
        p34.extend_from_slice(pt);
        let frame34 = encode_55aa_v34(2, CMD_DP_QUERY_NEW, &key, &p34);
        let dec34 = decode_frame(&frame34, TuyaVersion::V34, &key).unwrap();
        assert_eq!(dec34.body, pt);

        // v3.5
        let mut p35 = vec![0u8; 4];
        p35.extend_from_slice(b"3.5");
        p35.extend_from_slice(&[0u8; 12]);
        p35.extend_from_slice(pt);
        let iv = *b"123456789012";
        let frame35 = encode_6699_v35(3, CMD_DP_QUERY_NEW, &key, &p35, &iv).unwrap();
        let dec35 = decode_frame(&frame35, TuyaVersion::V35, &key).unwrap();
        assert_eq!(dec35.body, pt);
    }

    #[test]
    fn test_udp_broadcast_v35_decode() {
        let key = udp_broadcast_key();
        let json = br#"{"ip":"192.168.0.50","gwId":"eb1234567890","version":"3.5","productKey":"pk123"}"#;
        let mut plain = vec![0u8; 4];
        plain.extend_from_slice(json);
        let iv = *b"abcdefghijkl";
        let frame = encode_6699_v35(0, 0x25, &key, &plain, &iv).unwrap();
        let dev = decode_udp_broadcast(&frame, 7000, "192.168.0.50").unwrap();
        assert_eq!(dev.ip, "192.168.0.50");
        assert_eq!(dev.device_id, "eb1234567890");
        assert_eq!(dev.version, "3.5");
    }

    #[test]
    fn test_set_dps_strict_ack_and_timeout_rejection() {
        use std::net::TcpListener;
        let key = *b"0123456789abcdef";
        let mut req = Map::new();
        req.insert("20".to_string(), Value::Bool(true));

        // 1. Silent/zombie socket MUST return Err (never falsely confirm ON!)
        let listener_dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr_dead = listener_dead.local_addr().unwrap();
        let srv_dead = std::thread::spawn(move || {
            let (_s, _) = listener_dead.accept().unwrap();
            std::thread::sleep(Duration::from_millis(1600));
        });
        let stream_dead = TcpStream::connect(addr_dead).unwrap();
        let mut client_dead = TuyaLanClient {
            stream: stream_dead,
            version: TuyaVersion::V35,
            device_id: "dev1".to_string(),
            session_key: Zeroizing::new(key),
            seq: 1,
        };
        assert!(client_dead.set_dps(&req).is_err());
        let _ = srv_dead.join();

        // 2. Healthy socket returning empty ACK (ret_code=0) + CMD_STATUS push {"20":true}
        let listener_ok = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr_ok = listener_ok.local_addr().unwrap();
        let srv_ok = std::thread::spawn(move || {
            let (mut s, _) = listener_ok.accept().unwrap();
            let _ = read_exact_frame(&mut s).unwrap();
            // Frame 1: empty ACK ret_code=0
            let ack_plain = vec![0u8; 4];
            let iv1 = *b"111111111111";
            let ack = encode_6699_v35(1, CMD_CONTROL_NEW, &key, &ack_plain, &iv1).unwrap();
            s.write_all(&ack).unwrap();
            // Frame 2: real hardware status push
            let mut st_plain = vec![0u8; 4];
            st_plain.extend_from_slice(b"3.5");
            st_plain.extend_from_slice(&[0u8; 12]);
            st_plain.extend_from_slice(br#"{"dps":{"20":true,"21":"white"}}"#);
            let iv2 = *b"222222222222";
            let push = encode_6699_v35(2, 0x08, &key, &st_plain, &iv2).unwrap();
            s.write_all(&push).unwrap();
        });
        let stream_ok = TcpStream::connect(addr_ok).unwrap();
        let mut client_ok = TuyaLanClient {
            stream: stream_ok,
            version: TuyaVersion::V35,
            device_id: "dev1".to_string(),
            session_key: Zeroizing::new(key),
            seq: 1,
        };
        let confirmed = client_ok.set_dps(&req).unwrap();
        assert_eq!(confirmed.get("20"), Some(&Value::Bool(true)));
        assert_eq!(confirmed.get("21"), Some(&Value::String("white".to_string())));
        let _ = srv_ok.join();

        // 3. Socket rejecting command with ret_code=1 MUST return Err!
        let listener_rej = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr_rej = listener_rej.local_addr().unwrap();
        let srv_rej = std::thread::spawn(move || {
            let (mut s, _) = listener_rej.accept().unwrap();
            let _ = read_exact_frame(&mut s).unwrap();
            let rej_plain = vec![0u8, 0, 0, 1]; // ret_code = 1
            let iv = *b"333333333333";
            let rej = encode_6699_v35(1, CMD_CONTROL_NEW, &key, &rej_plain, &iv).unwrap();
            s.write_all(&rej).unwrap();
        });
        let stream_rej = TcpStream::connect(addr_rej).unwrap();
        let mut client_rej = TuyaLanClient {
            stream: stream_rej,
            version: TuyaVersion::V35,
            device_id: "dev1".to_string(),
            session_key: Zeroizing::new(key),
            seq: 1,
        };
        assert!(client_rej.set_dps(&req).is_err());
        let _ = srv_rej.join();
    }

    #[test]
    fn test_frame_validation_crc_suffix_and_broadcast_ip_spoof() {
        let key = *b"0123456789abcdef";
        let pt = b"{\"dps\":{\"20\":true}}";
        let enc = aes_ecb_encrypt_pkcs7(&key, pt);
        let mut payload = vec![0u8; 4];
        payload.extend_from_slice(&enc);
        let mut frame33 = encode_55aa_v33(7, CMD_DP_QUERY, &payload);
        let ok = decode_frame(&frame33, TuyaVersion::V33, &key).unwrap();
        assert_eq!(ok.seq, 7);

        // Corrupt CRC32 -> must reject
        let crc_idx = frame33.len() - 6;
        frame33[crc_idx] ^= 0xFF;
        assert!(decode_frame(&frame33, TuyaVersion::V33, &key).is_err());
        frame33[crc_idx] ^= 0xFF;

        // Corrupt suffix -> must reject
        *frame33.last_mut().unwrap() ^= 0x01;
        assert!(decode_frame(&frame33, TuyaVersion::V33, &key).is_err());

        // Spoofed UDP broadcast claiming 127.0.0.1 from 192.168.1.40 must resolve to src_ip
        let bkey = udp_broadcast_key();
        let spoof_json = br#"{"ip":"127.0.0.1","gwId":"ebspoof1","version":"3.5"}"#;
        let mut plain = vec![0u8; 4];
        plain.extend_from_slice(spoof_json);
        let frame = encode_6699_v35(0, 0x25, &bkey, &plain, b"abcdefghijkl").unwrap();
        let dev = decode_udp_broadcast(&frame, 7000, "192.168.1.40").unwrap();
        assert_eq!(dev.ip, "192.168.1.40");
        assert_eq!(dev.port, 6668);
        assert_eq!(dev.discovery_source, "UDP 7000 broadcast");
    }

    #[test]
    fn test_probe_lan_port_and_version_on_custom_port_v35() {
        use std::net::TcpListener;
        let key_str = "0123456789abcdef";
        let key = *b"0123456789abcdef";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let raw1 = read_exact_frame(&mut s).unwrap();
            let req1 = decode_frame(&raw1, TuyaVersion::V35, &key).unwrap();
            assert_eq!(req1.cmd, CMD_SESS_KEY_NEG_START);
            let mut rand_a = [0u8; 16];
            rand_a[..4].copy_from_slice(&req1.ret_code.to_be_bytes());
            rand_a[4..16].copy_from_slice(&req1.body[..12]);
            let rand_b = *b"fedcba9876543210";
            let hmac_a = hmac_sha256(&key, &rand_a);
            let mut body2 = vec![0u8; 4];
            body2.extend_from_slice(&rand_b);
            body2.extend_from_slice(&hmac_a);
            let iv2 = *b"123456789012";
            let resp2 = encode_6699_v35(req1.seq, CMD_SESS_KEY_NEG_RESP, &key, &body2, &iv2).unwrap();
            s.write_all(&resp2).unwrap();
            let raw3 = read_exact_frame(&mut s).unwrap();
            let req3 = decode_frame(&raw3, TuyaVersion::V35, &key).unwrap();
            assert_eq!(req3.cmd, CMD_SESS_KEY_NEG_FINISH);
        });
        let found = probe_lan_port_and_version("127.0.0.1", "dev_custom_port", key_str, port);
        assert_eq!(found, Some((port, "3.5".to_string())));
        let _ = srv.join();
    }

    #[test]
    fn test_live_push_status_and_heartbeat_v35() {
        use std::net::TcpListener;
        let key = *b"0123456789abcdef";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            // 1A. Simulate phone Tuya app turning bulb OFF -> unsolicited CMD_STATUS (0x08) WITH 4-byte retcode
            let mut st_plain = vec![0u8; 4];
            st_plain.extend_from_slice(b"3.5");
            st_plain.extend_from_slice(&[0u8; 12]);
            st_plain.extend_from_slice(br#"{"dps":{"20":false,"22":400}}"#);
            let push = encode_6699_v35(99, CMD_STATUS, &key, &st_plain, b"123456789012").unwrap();
            s.write_all(&push).unwrap();

            // 1B. Simulate unsolicited CMD_STATUS (0x08) starting DIRECTLY with "3.5" (NO 4-byte retcode!)
            let mut st_plain2 = Vec::new();
            st_plain2.extend_from_slice(b"3.5");
            st_plain2.extend_from_slice(&[0u8; 12]);
            st_plain2.extend_from_slice(br#"{"protocol":4,"data":{"dps":{"20":true,"21":"colour"}}}"#);
            let push2 = encode_6699_v35(100, CMD_STATUS, &key, &st_plain2, b"123456789013").unwrap();
            s.write_all(&push2).unwrap();

            // 2. Receive CMD_HEARTBEAT (0x09) and reply with empty heartbeat ACK
            let raw_hb = read_exact_frame(&mut s).unwrap();
            let req_hb = decode_frame(&raw_hb, TuyaVersion::V35, &key).unwrap();
            assert_eq!(req_hb.cmd, CMD_HEARTBEAT);
            let ack = encode_6699_v35(req_hb.seq, CMD_HEARTBEAT, &key, &[0u8; 4], b"210987654321").unwrap();
            s.write_all(&ack).unwrap();
        });

        let stream = TcpStream::connect(addr).unwrap();
        let mut client = TuyaLanClient {
            stream,
            version: TuyaVersion::V35,
            device_id: "dev_live_push".to_string(),
            session_key: Zeroizing::new(key),
            seq: 1,
        };
        // Give loopback thread a tiny moment to enqueue both push frames
        std::thread::sleep(Duration::from_millis(40));
        let pushed = client.poll_unsolicited_dps().unwrap().expect("must decode both CMD_STATUS formats");
        assert_eq!(pushed.get("20"), Some(&Value::Bool(true)));
        assert_eq!(pushed.get("21"), Some(&Value::String("colour".to_string())));
        assert_eq!(pushed.get("22"), Some(&Value::from(400)));
        // Second peek with nothing queued -> immediate Ok(None)
        assert!(client.poll_unsolicited_dps().unwrap().is_none());
        // Heartbeat roundtrip keeps session alive cleanly
        assert!(client.send_heartbeat().unwrap().is_none());
        let _ = srv.join();
    }
}
