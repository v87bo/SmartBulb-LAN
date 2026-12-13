pub use crate::ap_provisioning::{
    provision_wifi_ap_hotspot, provision_wifi_ap_hotspot_detailed, provision_wifi_ap_over_tcp,
};
#[cfg(windows)]
use crate::config::append_debug_log;
use crate::util::{csprng_array, hex_upper, md5_16};
use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use aes::Aes128;
use serde_json::{Map, Value};
#[cfg(windows)]
use std::collections::HashMap;
use std::collections::VecDeque;
#[cfg(windows)]
use std::sync::{Arc, Condvar, Mutex};
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::Duration;
use std::time::Instant;
#[cfg(windows)]
use windows::Devices::Bluetooth::Advertisement::*;
#[cfg(windows)]
use windows::Devices::Bluetooth::{BluetoothAddressType, BluetoothCacheMode, BluetoothLEDevice};
#[cfg(windows)]
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
    GattCommunicationStatus, GattDeviceService, GattValueChangedEventArgs, GattWriteOption,
};
#[cfg(windows)]
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
#[cfg(windows)]
use windows::Storage::Streams::{DataReader, DataWriter};
use zeroize::Zeroizing;

type Aes128CbcEnc = cbc::Encryptor<Aes128>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

pub const CMD_DEVICE_INFO: u16 = 0x0000;
pub const CMD_PAIR: u16 = 0x0001;
pub const CMD_DPS_V3: u16 = 0x0002;
pub const CMD_DEVICE_STATUS: u16 = 0x0003;
pub const CMD_UNBIND: u16 = 0x0005; // FRM_UNBONDING_REQ (tuya-ble-sdk)
pub const CMD_DEVICE_RESET: u16 = 0x0006; // FRM_DEVICE_RESET (tuya-ble-sdk)
pub const CMD_RPT_NET_STAT: u16 = 0x001E;
pub const CMD_NET_CONFIG_V3: u16 = 0x0021; // FRM_NET_CONFIG_INFO_REQ (Tuya BLE v3.3!)
pub const CMD_NET_CONFIG_RESP_V3: u16 = 0x0022;
pub const CMD_DPS_V4: u16 = 0x0027;
pub const CMD_DP_REPORT_V3: u16 = 0x8001;
pub const CMD_DP_REPORT_TIME_V3: u16 = 0x8003;
pub const CMD_DP_REPORT_V4: u16 = 0x8006;
pub const CMD_DP_REPORT_TIME_V4: u16 = 0x8007;
pub const CMD_DOWNLINK_TRANSPARENT: u16 = 0x801B; // Tuya BLE v3.7 / v4.4
pub const CMD_UPLINK_TRANSPARENT: u16 = 0x801C;
pub const SUBCMD_BT_NETCFG: u16 = 0x0001;
pub const SUBCMD_SET_WIFI: u16 = 0x0002;
pub const SUBCMD_WIFI_LST: u16 = 0x0003;
pub const SUBCMD_NETCFG_STAT: u16 = 0x0004;
pub const SUBCMD_GET_AP_NAME: u16 = 0x0006;

#[derive(Clone, Debug)]
pub struct BleDeviceInfo {
    pub addr: u64,
    pub mac: String,
    pub addr_type: i32,
    pub name: String,
    pub rssi: i16,
    pub is_tuya: bool,
    pub is_bound: Option<bool>,
    pub protocol_ver: Option<u8>,
    pub uuids: Vec<String>,
    pub mfr_hex: String,
    pub svc_hex: String,
    pub mfr_raw: Vec<u8>,
    pub svc_raw: Vec<u8>,
    pub decoded_pid: String,
    pub decoded_uuid: String,
    pub decoded_uuid_raw: Option<[u8; 16]>,
}

pub fn hex_encode(bytes: &[u8]) -> String {
    hex_upper(bytes)
}

pub fn format_mac(addr: u64) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        (addr >> 40) & 0xFF,
        (addr >> 32) & 0xFF,
        (addr >> 24) & 0xFF,
        (addr >> 16) & 0xFF,
        (addr >> 8) & 0xFF,
        addr & 0xFF
    )
}

pub fn parse_mac(mac: &str) -> Result<u64, String> {
    let cleaned: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if cleaned.len() != 12 {
        return Err(format!("Invalid Bluetooth MAC: '{mac}' (expected AA:BB:CC:DD:EE:FF)"));
    }
    u64::from_str_radix(&cleaned, 16).map_err(|e| format!("Invalid MAC: {e}"))
}

pub fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

pub fn pack_varint(mut v: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
    out
}

pub fn unpack_varint(data: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut result = 0usize;
    let mut offset = 0usize;
    while offset < 5 && start + offset < data.len() {
        let b = data[start + offset];
        result |= ((b & 0x7F) as usize) << (offset * 7);
        offset += 1;
        if (b & 0x80) == 0 {
            return Some((result, start + offset));
        }
    }
    None
}

fn random_iv16() -> Result<[u8; 16], String> {
    csprng_array::<16>()
}

/// Build Tuya BLE 44-byte `CMD_PAIR` payload using fixed field offsets:
/// `[0..16]` UUID (zero-padded), `[16..22]` login_key (first 6 bytes of Local Key), `[22..44]` Device ID (zero-padded).
pub fn build_ble_pair_payload_44(uuid: &str, local_key: &str, device_id: &str) -> [u8; 44] {
    let mut out = [0u8; 44];
    let ub = uuid.as_bytes();
    let ulen = ub.len().min(16);
    out[..ulen].copy_from_slice(&ub[..ulen]);
    let lb = local_key.as_bytes();
    let llen = lb.len().min(6);
    out[16..16 + llen].copy_from_slice(&lb[..llen]);
    let db = device_id.as_bytes();
    let dlen = db.len().min(22);
    out[22..22 + dlen].copy_from_slice(&db[..dlen]);
    out
}

/// Decompress 16-byte compressed Tuya 20-char UUID (inverse of tuya_ble_id_compress in ble_cryption.c)
pub fn decompress_tuya_uuid(in16: &[u8; 16]) -> Option<String> {
    if in16[15] != 0xFF {
        return None;
    }
    let map_char = |v: u8| -> Option<char> {
        match v {
            0..=9 => Some((b'0' + v) as char),
            10..=35 => Some((b'a' + (v - 10)) as char),
            36..=61 => Some((b'A' + (v - 36)) as char),
            _ => None,
        }
    };
    let mut s = String::with_capacity(20);
    for i in 0..5 {
        let b0 = in16[i * 3];
        let b1 = in16[i * 3 + 1];
        let b2 = in16[i * 3 + 2];
        let t0 = b0 >> 2;
        let t1 = ((b0 & 0x03) << 4) | (b1 >> 4);
        let t2 = ((b1 & 0x0F) << 2) | (b2 >> 6);
        let t3 = b2 & 0x3F;
        s.push(map_char(t0)?);
        s.push(map_char(t1)?);
        s.push(map_char(t2)?);
        s.push(map_char(t3)?);
    }
    Some(s)
}

/// Attempt to decode Product ID and encrypted 16-byte UUID from Tuya BLE Adv (0xA201 or 0xFD50) + Mfr (0x07D0)
pub fn try_decode_adv_pid_uuid(svc_raw: &[u8], mfr_raw: &[u8]) -> (String, String, Option<[u8; 16]>) {
    let mut pid_str = String::new();
    let mut key_candidates: Vec<&[u8]> = Vec::new();

    if svc_raw.len() >= 4 {
        let uuid16 = u16::from_le_bytes([svc_raw[0], svc_raw[1]]);
        if uuid16 == 0xA201 {
            // [01 A2] [id_type] [pid...]
            let pid_slice = &svc_raw[3..];
            if pid_slice.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
                pid_str = String::from_utf8_lossy(pid_slice).to_string();
            } else {
                pid_str = format!("hex:{}", hex_encode(pid_slice));
            }
            key_candidates.push(pid_slice);
            key_candidates.push(&svc_raw[2..]);
        } else if uuid16 == 0xFD50 && svc_raw.len() >= 7 {
            // [50 FD] [fc_hi fc_lo] [id_type] [id_len] [pid...]
            let pid_slice = &svc_raw[6..];
            if pid_slice.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
                pid_str = String::from_utf8_lossy(pid_slice).to_string();
            } else {
                pid_str = format!("hex:{}", hex_encode(pid_slice));
            }
            key_candidates.push(&svc_raw[2..]);
            key_candidates.push(pid_slice);
        }
    }

    // Encrypted UUID is typically the last 16 bytes of Mfr (at offset 6..22 for v3 0xA201, or offset 4..20 for v4 0xFD50)
    let mut uuid_slices: Vec<&[u8]> = Vec::new();
    if mfr_raw.len() >= 22 {
        uuid_slices.push(&mfr_raw[6..22]);
    }
    if mfr_raw.len() >= 20 {
        uuid_slices.push(&mfr_raw[4..20]);
    }

    let is_comp = mfr_raw.first().map(|b| (b & 0x01) != 0).unwrap_or(false)
        || (mfr_raw.len() >= 4 && (mfr_raw[3] & 0x01) != 0);

    for ksrc in &key_candidates {
        let key = md5_16(ksrc);
        for enc16 in &uuid_slices {
            if let Ok(dec) = Aes128CbcDec::new((&key).into(), (&key).into())
                .decrypt_padded_vec_mut::<NoPadding>(enc16)
            {
                if dec.len() == 16 {
                    let mut arr = [0u8; 16];
                    arr.copy_from_slice(&dec);
                    // Check compressed 20-char UUID (last byte == 0xFF)
                    if is_comp || arr[15] == 0xFF {
                        if let Some(u20) = decompress_tuya_uuid(&arr) {
                            return (pid_str, u20, Some(arr));
                        }
                    }
                    // Check plain 16-char ASCII alphanumeric UUID
                    if arr.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                        let u16s = String::from_utf8_lossy(&arr).to_string();
                        return (pid_str, u16s, Some(arr));
                    }
                }
            }
        }
    }

    // If first candidate produced a 16-byte block even when compressed flag didn't match, expose raw hex too
    if let (Some(ksrc), Some(enc16)) = (key_candidates.first(), uuid_slices.first()) {
        let key = md5_16(ksrc);
        if let Ok(dec) = Aes128CbcDec::new((&key).into(), (&key).into())
            .decrypt_padded_vec_mut::<NoPadding>(enc16)
        {
            if dec.len() == 16 {
                let mut arr = [0u8; 16];
                arr.copy_from_slice(&dec);
                return (pid_str, String::new(), Some(arr));
            }
        }
    }

    (pid_str, String::new(), None)
}

pub fn build_ble_chunks(
    seq: u32,
    ack: u32,
    cmd: u16,
    payload: &[u8],
    proto_ver: u8,
    security_flag: u8,
    key_opt: Option<&[u8; 16]>,
) -> Result<Vec<Vec<u8>>, String> {
    if payload.len() > u16::MAX as usize {
        return Err(format!("BLE payload too large ({}B > 65535B)", payload.len()));
    }
    let mut raw = Zeroizing::new(Vec::with_capacity(14 + payload.len() + 16));
    raw.extend_from_slice(&seq.to_be_bytes());
    raw.extend_from_slice(&ack.to_be_bytes());
    raw.extend_from_slice(&cmd.to_be_bytes());
    raw.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    raw.extend_from_slice(payload);
    let crc = crc16_modbus(&raw);
    raw.extend_from_slice(&crc.to_be_bytes());

    let wrapped = if security_flag == 0x00 {
        let mut w = Vec::with_capacity(1 + raw.len());
        w.push(0x00);
        w.extend_from_slice(&raw);
        w
    } else {
        let key = key_opt.ok_or_else(|| "AES key required for encrypted BLE packet".to_string())?;
        while raw.len() % 16 != 0 {
            raw.push(0x00);
        }
        let iv = random_iv16()?;
        let ct = Aes128CbcEnc::new(key.into(), (&iv).into())
            .encrypt_padded_vec_mut::<NoPadding>(&raw);
        let mut w = Vec::with_capacity(1 + 16 + ct.len());
        w.push(security_flag);
        w.extend_from_slice(&iv);
        w.extend_from_slice(&ct);
        w
    };

    let mut chunks = Vec::new();
    let mut pkt_num = 0usize;
    let mut pos = 0usize;
    let total = wrapped.len();
    while pos < total {
        let mut chunk = pack_varint(pkt_num);
        if pkt_num == 0 {
            chunk.extend_from_slice(&pack_varint(total));
            chunk.push(proto_ver << 4);
        }
        let avail = 20usize.saturating_sub(chunk.len());
        let end = (pos + avail).min(total);
        chunk.extend_from_slice(&wrapped[pos..end]);
        chunks.push(chunk);
        pos = end;
        pkt_num += 1;
    }
    Ok(chunks)
}

#[derive(Clone, Debug)]
pub struct DecodedBlePacket {
    pub security_flag: u8,
    pub seq: u32,
    pub ack: u32,
    pub cmd: u16,
    pub data: Vec<u8>,
}

fn try_parse_inner_frame(security_flag: u8, raw: &[u8]) -> Result<DecodedBlePacket, String> {
    if raw.len() < 14 {
        return Err(format!("Short inner BLE header ({}B)", raw.len()));
    }
    let seq = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let ack = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let cmd = u16::from_be_bytes([raw[8], raw[9]]);
    let len = u16::from_be_bytes([raw[10], raw[11]]) as usize;
    let end = 12 + len;
    if raw.len() < end + 2 {
        return Err(format!("Inner BLE length mismatch (len={len}, raw={})", raw.len()));
    }
    let calc_crc = crc16_modbus(&raw[..end]);
    let pkt_crc = u16::from_be_bytes([raw[end], raw[end + 1]]);
    if calc_crc != pkt_crc {
        return Err(format!("Invalid BLE CRC16 (calc=0x{calc_crc:04X}, pkt=0x{pkt_crc:04X})"));
    }
    Ok(DecodedBlePacket {
        security_flag,
        seq,
        ack,
        cmd,
        data: raw[12..end].to_vec(),
    })
}

pub fn decode_ble_reassembled(
    buf: &[u8],
    login_key: Option<&[u8; 16]>,
    session_key: Option<&[u8; 16]>,
) -> Result<DecodedBlePacket, String> {
    if buf.len() < 15 {
        return Err(format!("BLE packet too short ({} bytes: {})", buf.len(), hex_encode(buf)));
    }
    let security_flag = buf[0];
    if security_flag == 0x00 {
        // Handle both plain-without-IV (buf[1..]) and TuyaOpen plain-with-16B-IV (buf[17..])
        if let Ok(pkt) = try_parse_inner_frame(0x00, &buf[1..]) {
            return Ok(pkt);
        }
        if buf.len() >= 17 + 14 {
            if let Ok(pkt) = try_parse_inner_frame(0x00, &buf[17..]) {
                return Ok(pkt);
            }
        }
        return Err(format!("Failed to decode plaintext BLE frame (hex={})", hex_encode(buf)));
    }

    if buf.len() < 17 + 16 {
        return Err(format!("Incomplete encrypted BLE packet (hex={})", hex_encode(buf)));
    }
    let key = match security_flag {
        0x04 | 0x0E => login_key.ok_or_else(|| format!("Missing login_key (flag=0x{security_flag:02X}, raw={})", hex_encode(buf)))?,
        0x05 | 0x0F => session_key.ok_or_else(|| format!("Missing session_key (flag=0x{security_flag:02X}, raw={})", hex_encode(buf)))?,
        other => {
            return Err(format!(
                "Unsupported BLE encryption mode without cloud auth_key (security_flag=0x{other:02X}, len={}B)",
                buf.len()
            ))
        }
    };
    let iv = &buf[1..17];
    let enc = &buf[17..];
    if !enc.len().is_multiple_of(16) {
        return Err(format!("Invalid BLE AES block size ({} bytes)", enc.len()));
    }
    let raw = Aes128CbcDec::new(key.into(), iv.into())
        .decrypt_padded_vec_mut::<NoPadding>(enc)
        .map_err(|_| "BLE AES-CBC decrypt failed".to_string())?;
    try_parse_inner_frame(security_flag, &raw)
}

/// Extract ASCII/hex `ProductKey` (PID) from a decoded `CMD_DEVICE_INFO (0x0000)` payload.
pub fn extract_device_info_product_key(data: &[u8]) -> Option<String> {
    if data.len() <= 96 {
        return None;
    }
    let pk_len = data[95] as usize;
    if pk_len == 0 || 96 + pk_len > data.len() {
        return None;
    }
    let pk = &data[96..96 + pk_len];
    let pk_txt = if pk.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
        String::from_utf8_lossy(pk).trim().to_string()
    } else {
        hex_encode(pk)
    };
    if pk_txt.is_empty() { None } else { Some(pk_txt) }
}

/// Extract `PID=...` token from the hardware string returned by `ble_query_dps`.
pub fn parse_ble_hw_pid(hw: &str) -> Option<String> {
    for part in hw.split('|') {
        let t = part.trim();
        if let Some(pid) = t.strip_prefix("PID=") {
            let clean = pid.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

#[cfg(windows)]
fn parse_device_info_details(data: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!("  DEVICE_INFO len={} bytes", data.len()));
    if data.len() >= 14 {
        let dev_ver = format!("{}.{}", data[0], data[1]);
        let proto_ver = format!("{}.{}", data[2], data[3]);
        let flag = data[4];
        let is_bound = data[5] != 0;
        let srand = hex_encode(&data[6..12]);
        let hw_ver = format!("{}.{}", data[12], data[13]);
        lines.push(format!(
            "  DevVer={dev_ver} | Proto=v{proto_ver} | HwVer={hw_ver} | Flag=0x{flag:02X} | Bound={is_bound} | srand={srand}"
        ));
    }
    if data.len() >= 46 {
        lines.push("  Auth/RegKey(14..46)=<redacted 32B>".to_string());
    }
    if data.len() >= 55 {
        let ability = u16::from_be_bytes([data[52], data[53]]);
        let v2_sup = data[54];
        lines.push(format!(
            "  CommAbility=0x{ability:04X} (WiFi2.4G={}, WiFi5G={}, Mesh={}) | V2Support=0x{v2_sup:02X}",
            (ability & 0x0004) != 0,
            (ability & 0x0008) != 0,
            (ability & 0x0002) != 0
        ));
    }
    if data.len() >= 87 {
        lines.push(format!("  WifiFlag[83]=0x{:02X} | SecFlag[86]=0x{:02X}", data[83], data[86]));
    }
    if data.len() > 96 {
        let pk_len = data[95] as usize;
        if 96 + pk_len <= data.len() {
            let pk = &data[96..96 + pk_len];
            let pk_txt = if pk.iter().all(|&b| (0x20..=0x7E).contains(&b)) {
                String::from_utf8_lossy(pk).to_string()
            } else {
                hex_encode(pk)
            };
            lines.push(format!("  ProductKey(len={pk_len})='{pk_txt}'"));
        }
    }
    lines
}

// =========================================================================
// BLE SCANNER (WINDOWS WINRT)
// =========================================================================

#[cfg(windows)]
pub fn scan_ble_devices(duration_secs: u64) -> Result<Vec<BleDeviceInfo>, String> {
    if crate::sim_bulb::is_demo_network_sandbox() {
        return Err(crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string());
    }
    let seen: Arc<Mutex<HashMap<u64, BleDeviceInfo>>> = Arc::new(Mutex::new(HashMap::new()));
    let seen_cb = seen.clone();

    let watcher = BluetoothLEAdvertisementWatcher::new()
        .map_err(|e| format!("Failed to initialize Bluetooth LE scanner: {e}"))?;
    let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Active);

    let token = watcher
        .Received(&TypedEventHandler::new(
            move |_sender: &Option<BluetoothLEAdvertisementWatcher>,
                  args: &Option<BluetoothLEAdvertisementReceivedEventArgs>| {
                if let Some(a) = args {
                    let addr = a.BluetoothAddress()?;
                    let atype = a.BluetoothAddressType()?.0;
                    let rssi = a.RawSignalStrengthInDBm()?;
                    let adv = a.Advertisement()?;
                    let name = adv.LocalName()?.to_string();

                    let mut uuids = Vec::new();
                    if let Ok(list) = adv.ServiceUuids() {
                        for u in list {
                            uuids.push(format!("{:?}", u));
                        }
                    }

                    let mut mfr_hex = String::new();
                    let mut mfr_raw: Vec<u8> = Vec::new();
                    let mut is_tuya = name == "TY"
                        || name.to_ascii_uppercase().contains("SMART");
                    let mut is_bound = None;
                    let mut proto_ver = None;

                    if let Ok(list) = adv.ManufacturerData() {
                        for m in list {
                            let cid = m.CompanyId()?;
                            let buf = m.Data()?;
                            let len = buf.Length()? as usize;
                            let dr = DataReader::FromBuffer(&buf)?;
                            let mut bytes = vec![0u8; len];
                            dr.ReadBytes(&mut bytes)?;
                            let hex = hex_encode(&bytes);
                            if !mfr_hex.is_empty() {
                                mfr_hex.push(';');
                            }
                            mfr_hex.push_str(&format!("0x{cid:04X}:{hex}"));
                            if cid == 0x07D0 {
                                is_tuya = true;
                                mfr_raw = bytes.clone();
                                if bytes.len() >= 2 {
                                    is_bound = Some((bytes[0] & 0x80) != 0);
                                    proto_ver = Some(bytes[1]);
                                }
                            }
                        }
                    }

                    let mut svc_hex = String::new();
                    let mut svc_raw: Vec<u8> = Vec::new();
                    let mut svc_is_tuya = false;
                    if let Ok(secs) = adv.DataSections() {
                        for s in secs {
                            let dt = s.DataType()?;
                            if dt == 0x16 {
                                let buf = s.Data()?;
                                let len = buf.Length()? as usize;
                                let dr = DataReader::FromBuffer(&buf)?;
                                let mut bytes = vec![0u8; len];
                                dr.ReadBytes(&mut bytes)?;
                                let hex = hex_encode(&bytes);
                                let this_is_tuya = hex.starts_with("01A2") || hex.starts_with("50FD");
                                if this_is_tuya {
                                    is_tuya = true;
                                    svc_is_tuya = true;
                                    svc_hex = hex;
                                    svc_raw = bytes;
                                } else if !svc_is_tuya && svc_raw.is_empty() {
                                    svc_hex = hex;
                                    svc_raw = bytes;
                                }
                            }
                        }
                    }

                    for u in &uuids {
                        let up = u.to_ascii_uppercase();
                        if up.contains("A201") || up.contains("FD50") || up.contains("1910") {
                            is_tuya = true;
                        }
                    }

                    let mut map = seen_cb.lock().unwrap_or_else(|e| e.into_inner());
                    let entry = map.entry(addr).or_insert_with(|| BleDeviceInfo {
                        addr,
                        mac: format_mac(addr),
                        addr_type: atype,
                        name: String::new(),
                        rssi,
                        is_tuya: false,
                        is_bound: None,
                        protocol_ver: None,
                        uuids: Vec::new(),
                        mfr_hex: String::new(),
                        svc_hex: String::new(),
                        mfr_raw: Vec::new(),
                        svc_raw: Vec::new(),
                        decoded_pid: String::new(),
                        decoded_uuid: String::new(),
                        decoded_uuid_raw: None,
                    });
                    entry.rssi = rssi;
                    entry.is_tuya |= is_tuya;
                    if !name.is_empty() {
                        entry.name = name;
                    }
                    if is_bound.is_some() {
                        entry.is_bound = is_bound;
                    }
                    if proto_ver.is_some() {
                        entry.protocol_ver = proto_ver;
                    }
                    if !mfr_hex.is_empty() {
                        entry.mfr_hex = mfr_hex;
                    }
                    if !mfr_raw.is_empty() {
                        entry.mfr_raw = mfr_raw;
                    }
                    let existing_svc_tuya = entry.svc_hex.starts_with("01A2") || entry.svc_hex.starts_with("50FD");
                    if !svc_hex.is_empty() && (svc_is_tuya || !existing_svc_tuya) {
                        entry.svc_hex = svc_hex;
                        entry.svc_raw = svc_raw;
                    }
                    for u in uuids {
                        if !entry.uuids.contains(&u) {
                            entry.uuids.push(u);
                        }
                    }
                    if entry.is_tuya && !entry.svc_raw.is_empty() && !entry.mfr_raw.is_empty() {
                        let (pid, uuid_s, uuid_raw) = try_decode_adv_pid_uuid(&entry.svc_raw, &entry.mfr_raw);
                        if !pid.is_empty() {
                            entry.decoded_pid = pid;
                        }
                        if !uuid_s.is_empty() {
                            entry.decoded_uuid = uuid_s;
                        }
                        if uuid_raw.is_some() {
                            entry.decoded_uuid_raw = uuid_raw;
                        }
                    }
                }
                Ok(())
            },
        ))
        .map_err(|e| format!("Failed to register BLE callback: {e}"))?;

    if let Err(e) = watcher.Start() {
        let _ = watcher.RemoveReceived(token);
        return Err(format!("Failed to start BLE scan (is Bluetooth enabled?): {e}"));
    }
    thread::sleep(Duration::from_secs(duration_secs.clamp(2, 12)));
    let _ = watcher.Stop();
    let _ = watcher.RemoveReceived(token);

    let mut list: Vec<BleDeviceInfo> = seen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    list.sort_by(|a, b| b.is_tuya.cmp(&a.is_tuya).then(b.rssi.cmp(&a.rssi)));
    Ok(list)
}

// =========================================================================
// GATT HELPER SESSION (0x1910 -> 0x2B11 WRITE / 0x2B10 NOTIFY)
// =========================================================================

const BLE_MAX_PACKET_LEN: usize = 4096;
const BLE_MAX_COMPLETED_QUEUE: usize = 64;
const BLE_MAX_RAW_TRACE_CHUNKS: usize = 256;

#[cfg_attr(not(windows), allow(dead_code))]
struct BleRxState {
    t0: Instant,
    buf: Vec<u8>,
    expected_pkt: usize,
    expected_len: usize,
    completed: VecDeque<Vec<u8>>,
    raw_chunks: Vec<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl BleRxState {
    fn new(t0: Instant) -> Self {
        Self {
            t0,
            buf: Vec::new(),
            expected_pkt: 0,
            expected_len: 0,
            completed: VecDeque::new(),
            raw_chunks: Vec::new(),
        }
    }

    fn push_chunk(&mut self, chunk: &[u8]) -> bool {
        let ms = self.t0.elapsed().as_millis();
        if self.raw_chunks.len() < BLE_MAX_RAW_TRACE_CHUNKS {
            self.raw_chunks.push(format!("[+{ms:5}ms] RX[{}B]: {}", chunk.len(), hex_encode(chunk)));
        }
        let Some((pkt_num, mut pos)) = unpack_varint(chunk, 0) else {
            return false;
        };
        if pkt_num == 0 {
            self.buf.clear();
            self.expected_pkt = 0;
            self.expected_len = 0;
            let Some((total_len, next_pos)) = unpack_varint(chunk, pos) else {
                return false;
            };
            if total_len == 0 || total_len > BLE_MAX_PACKET_LEN {
                return false;
            }
            self.expected_len = total_len;
            pos = next_pos + 1;
        }
        if pkt_num != self.expected_pkt || pos > chunk.len() || self.expected_len == 0 {
            self.buf.clear();
            self.expected_pkt = 0;
            self.expected_len = 0;
            return false;
        }
        let remaining_cap = self.expected_len.saturating_sub(self.buf.len());
        let take = (chunk.len() - pos).min(remaining_cap);
        self.buf.extend_from_slice(&chunk[pos..pos + take]);
        self.expected_pkt += 1;
        if self.buf.len() >= self.expected_len {
            let complete = self.buf[..self.expected_len].to_vec();
            if self.completed.len() >= BLE_MAX_COMPLETED_QUEUE {
                self.completed.pop_front();
            }
            self.completed.push_back(complete);
            self.buf.clear();
            self.expected_pkt = 0;
            self.expected_len = 0;
            return true;
        }
        false
    }
}

#[cfg(windows)]
enum BleReply {
    Decoded(DecodedBlePacket),
    EncryptedReply {
        sec_flag: u8,
        raw_len: usize,
        raw_hex: String,
    },
}

#[cfg(windows)]
struct TuyaBleGatt {
    t0: Instant,
    dev: BluetoothLEDevice,
    service: GattDeviceService,
    ch_write: GattCharacteristic,
    ch_notify: GattCharacteristic,
    rx: Arc<(Mutex<BleRxState>, Condvar)>,
    notify_token: EventRegistrationToken,
    seq: u32,
    trace: Vec<String>,
}

#[cfg(windows)]
impl TuyaBleGatt {
    fn connect(mac: &str) -> Result<Self, String> {
        if crate::sim_bulb::is_demo_network_sandbox() {
            return Err(crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string());
        }
        let addr = parse_mac(mac)?;
        let mut last_err = String::new();
        let mut dev_and_svcs = None;
        for attempt in 0..2 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(750));
            }
            let dev = match BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(
                addr,
                BluetoothAddressType::Public,
            )
            .and_then(|op| op.get())
            .or_else(|_| {
                BluetoothLEDevice::FromBluetoothAddressWithBluetoothAddressTypeAsync(
                    addr,
                    BluetoothAddressType::Random,
                )
                .and_then(|op| op.get())
            })
            .or_else(|_| BluetoothLEDevice::FromBluetoothAddressAsync(addr).and_then(|op| op.get()))
            {
                Ok(d) => d,
                Err(e) => {
                    if e.code().0 == 0 {
                        last_err = format!(
                            "BLE device {mac} is not advertising / unreachable right now (most Tuya Wi-Fi+BLE bulbs disable their BLE radio while connected to Wi-Fi; BLE activates when Wi-Fi disconnects or in pairing mode)."
                        );
                    } else {
                        last_err = format!("Failed to open BluetoothLEDevice {mac}: {e}");
                    }
                    continue;
                }
            };
            let svcs = match dev
                .GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
                .and_then(|op| op.get())
            {
                Ok(s) => s,
                Err(e) => {
                    let _ = dev.Close();
                    last_err = format!("Failed to query GATT services on {mac}: {e}");
                    continue;
                }
            };
            if svcs.Status().ok() == Some(GattCommunicationStatus::Success) {
                dev_and_svcs = Some((dev, svcs));
                break;
            }
            last_err = format!(
                "Bulb {mac} is unreachable via BLE (status {:?}). Ensure it is powered on / blinking.",
                svcs.Status().ok()
            );
            let _ = dev.Close();
        }
        let (dev, svcs) = dev_and_svcs.ok_or(last_err)?;

        let mut active_service: Option<GattDeviceService> = None;
        let mut ch_write: Option<GattCharacteristic> = None;
        let mut ch_notify: Option<GattCharacteristic> = None;
        let svc_list = match svcs.Services() {
            Ok(list) => list,
            Err(e) => {
                let _ = dev.Close();
                return Err(e.to_string());
            }
        };
        for s in svc_list {
            let su = match s.Uuid() {
                Ok(u) => format!("{u:?}").to_ascii_uppercase(),
                Err(_) => {
                    let _ = s.Close();
                    continue;
                }
            };
            if active_service.is_none() && (su.contains("1910") || su.contains("FD50")) {
                if let Ok(chars) = s
                    .GetCharacteristicsWithCacheModeAsync(BluetoothCacheMode::Uncached)
                    .and_then(|op| op.get())
                {
                    if chars.Status().ok() == Some(GattCommunicationStatus::Success) {
                        if let Ok(cl) = chars.Characteristics() {
                            let mut cw_local = None;
                            let mut cn_local = None;
                            for c in cl {
                                if let Ok(cu_raw) = c.Uuid() {
                                    let cu = format!("{cu_raw:?}").to_ascii_uppercase();
                                    if cu.contains("2B11") || cu.contains("00000001-0000-1001") {
                                        cw_local = Some(c);
                                    } else if cu.contains("2B10") || cu.contains("00000002-0000-1001") {
                                        cn_local = Some(c);
                                    }
                                }
                            }
                            if cw_local.is_some() && cn_local.is_some() {
                                ch_write = cw_local;
                                ch_notify = cn_local;
                                active_service = Some(s);
                                continue;
                            }
                        }
                    }
                }
            }
            let _ = s.Close();
        }

        let (Some(service), Some(cw), Some(cn)) = (active_service, ch_write, ch_notify) else {
            let _ = dev.Close();
            return Err("Tuya-compatible BLE GATT service (0x1910 -> 0x2B11/0x2B10) not found.".to_string());
        };

        let t0 = Instant::now();
        let rx = Arc::new((Mutex::new(BleRxState::new(t0)), Condvar::new()));
        let rx_cb = rx.clone();
        let notify_token = match cn.ValueChanged(&TypedEventHandler::new(
            move |_s: &Option<GattCharacteristic>, args: &Option<GattValueChangedEventArgs>| {
                if let Some(a) = args {
                    let buf = a.CharacteristicValue()?;
                    let len = buf.Length()? as usize;
                    let dr = DataReader::FromBuffer(&buf)?;
                    let mut bytes = vec![0u8; len];
                    dr.ReadBytes(&mut bytes)?;
                    let completed = {
                        let mut g = rx_cb.0.lock().unwrap_or_else(|e| e.into_inner());
                        g.push_chunk(&bytes)
                    };
                    if completed {
                        rx_cb.1.notify_all();
                    }
                }
                Ok(())
            },
        )) {
            Ok(tok) => tok,
            Err(e) => {
                let _ = service.Close();
                let _ = dev.Close();
                return Err(format!("Failed to subscribe to Notify 0x2B10: {e}"));
            }
        };

        let cccd = match cn
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::Notify,
            )
            .and_then(|op| op.get())
        {
            Ok(st) => st,
            Err(e) => {
                let _ = cn.RemoveValueChanged(notify_token);
                let _ = service.Close();
                let _ = dev.Close();
                return Err(format!("Failed to enable CCCD Notify: {e}"));
            }
        };
        if cccd != GattCommunicationStatus::Success {
            let _ = cn.RemoveValueChanged(notify_token);
            let _ = service.Close();
            let _ = dev.Close();
            return Err(format!("CCCD Notify returned {:?}", cccd));
        }

        Ok(Self {
            t0,
            dev,
            service,
            ch_write: cw,
            ch_notify: cn,
            rx,
            notify_token,
            seq: 1,
            trace: Vec::new(),
        })
    }

    fn write_chunks(&mut self, chunks: &[Vec<u8>], redact_trace: bool) -> Result<(), String> {
        for ch in chunks {
            let ms = self.t0.elapsed().as_millis();
            if redact_trace {
                self.trace.push(format!("[+{ms:5}ms] TX[{}B]: <redacted-sensitive-tx>", ch.len()));
            } else {
                self.trace.push(format!("[+{ms:5}ms] TX[{}B]: {}", ch.len(), hex_encode(ch)));
            }
            let dw = DataWriter::new().map_err(|e| e.to_string())?;
            dw.WriteBytes(ch).map_err(|e| e.to_string())?;
            let buf = dw.DetachBuffer().map_err(|e| e.to_string())?;
            let st = self
                .ch_write
                .WriteValueWithOptionAsync(&buf, GattWriteOption::WriteWithoutResponse)
                .and_then(|op| op.get())
                .map_err(|e| format!("BLE write 0x2B11 failed: {e}"))?;
            if st != GattCommunicationStatus::Success {
                return Err(format!("BLE write returned {:?}", st));
            }
            thread::sleep(Duration::from_millis(25));
        }
        Ok(())
    }

    fn wait_packet(&self, timeout_ms: u64) -> Option<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut g = self.rx.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(pkt) = g.completed.pop_front() {
                return Some(pkt);
            }
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return None;
            }
            let (guard, res) = self
                .rx
                .1
                .wait_timeout(g, rem)
                .unwrap_or_else(|e| e.into_inner());
            g = guard;
            if let Some(pkt) = g.completed.pop_front() {
                return Some(pkt);
            }
            if res.timed_out() {
                return None;
            }
        }
    }

    fn drain_pending_packets(&mut self, settle_ms: u64) -> Vec<Vec<u8>> {
        if settle_ms > 0 {
            thread::sleep(Duration::from_millis(settle_ms));
        }
        let ms = self.t0.elapsed().as_millis();
        let mut g = self.rx.0.lock().unwrap_or_else(|e| e.into_inner());
        let drained: Vec<Vec<u8>> = std::mem::take(&mut g.completed).into_iter().collect();
        for p in &drained {
            let sf = p.first().copied().unwrap_or(0xFF);
            self.trace.push(format!(
                "[+{ms:5}ms] UNSOLICITED RX ({}B, sec_flag=0x{:02X}): {}",
                p.len(),
                sf,
                hex_encode(p)
            ));
        }
        drained
    }

    fn drain_trace(&mut self) -> Vec<String> {
        let mut all = std::mem::take(&mut self.trace);
        let mut g = self.rx.0.lock().unwrap_or_else(|e| e.into_inner());
        all.append(&mut g.raw_chunks);
        all
    }

    #[allow(clippy::too_many_arguments)]
    fn send_and_recv_reply(
        &mut self,
        cmd: u16,
        payload: &[u8],
        proto_ver: u8,
        sec_flag: u8,
        key: Option<&[u8; 16]>,
        login_key: Option<&[u8; 16]>,
        session_key: Option<&[u8; 16]>,
        timeout_ms: u64,
        redact_tx: bool,
    ) -> Result<BleReply, String> {
        // Clear any stale unsolicited notifications queued before our TX
        let _ = self.drain_pending_packets(0);

        let seq = self.seq;
        self.seq += 1;
        let chunks = build_ble_chunks(seq, 0, cmd, payload, proto_ver, sec_flag, key)?;
        self.write_chunks(&chunks, redact_tx)?;

        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut enc_reply: Option<BleReply> = None;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now()).as_millis() as u64;
            let Some(raw) = self.wait_packet(rem.clamp(35, 250)) else {
                // If we already captured a valid encrypted reply (e.g. sec_flag=0x02) and nothing plaintext arrived after 400ms, return it
                if enc_reply.is_some() {
                    break;
                }
                continue;
            };
            let ms = self.t0.elapsed().as_millis();
            match decode_ble_reassembled(&raw, login_key, session_key) {
                Ok(pkt) => {
                    if pkt.ack == seq
                        || pkt.cmd == cmd
                        || (cmd == CMD_DOWNLINK_TRANSPARENT && pkt.cmd == CMD_UPLINK_TRANSPARENT)
                    {
                        return Ok(BleReply::Decoded(pkt));
                    }
                    self.trace.push(format!(
                        "[+{ms:5}ms] SKIPPED RX (seq={}, ack={}, cmd=0x{:04X}, {}B)",
                        pkt.seq,
                        pkt.ack,
                        pkt.cmd,
                        pkt.data.len()
                    ));
                }
                Err(e) => {
                    let sf = raw.first().copied().unwrap_or(0xFF);
                    let hx = hex_encode(&raw);
                    self.trace.push(format!(
                        "[+{ms:5}ms] ENCRYPTED RX ({}B, sec_flag=0x{:02X}): {e} | hex={hx}",
                        raw.len(),
                        sf
                    ));
                    if sf == 0x01 || sf == 0x02 {
                        enc_reply = Some(BleReply::EncryptedReply {
                            sec_flag: sf,
                            raw_len: raw.len(),
                            raw_hex: hx,
                        });
                    }
                }
            }
        }
        if let Some(er) = enc_reply {
            return Ok(er);
        }
        Err(format!("No BLE response for cmd 0x{cmd:04X} (timeout {timeout_ms}ms)"))
    }

    #[allow(clippy::too_many_arguments)]
    fn send_and_recv(
        &mut self,
        cmd: u16,
        payload: &[u8],
        proto_ver: u8,
        sec_flag: u8,
        key: Option<&[u8; 16]>,
        login_key: Option<&[u8; 16]>,
        session_key: Option<&[u8; 16]>,
        timeout_ms: u64,
        redact_tx: bool,
    ) -> Result<DecodedBlePacket, String> {
        match self.send_and_recv_reply(
            cmd,
            payload,
            proto_ver,
            sec_flag,
            key,
            login_key,
            session_key,
            timeout_ms,
            redact_tx,
        )? {
            BleReply::Decoded(pkt) => Ok(pkt),
            BleReply::EncryptedReply { sec_flag: sf, raw_len, .. } => Err(format!(
                "Bulb sent encrypted reply (sec_flag=0x{sf:02X}, {raw_len}B — requires cloud auth_key to decrypt)"
            )),
        }
    }
}

/// Opt-in BLE wire debug log guard (`SMARTBULB_BLE_DEBUG=1`).
/// Disabled by default so routine BLE operations never write hex frames to disk.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn ble_debug_logging_enabled() -> bool {
    std::env::var("SMARTBULB_BLE_DEBUG")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
}

#[cfg(windows)]
impl Drop for TuyaBleGatt {
    fn drop(&mut self) {
        let trace = self.drain_trace();
        if !trace.is_empty() && ble_debug_logging_enabled() {
            append_debug_log(&trace);
        }
        let _ = self
            .ch_notify
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::None,
            )
            .and_then(|op| op.get());
        let _ = self.ch_notify.RemoveValueChanged(self.notify_token);
        let _ = self.service.Close();
        let _ = self.dev.Close();
    }
}

// =========================================================================
// BLE GATT DIAGNOSTIC PROBE
// =========================================================================

#[cfg(windows)]
pub fn probe_ble_bulb(mac_opt: Option<&str>) -> (Option<BleDeviceInfo>, Vec<String>) {
    let mut logs = Vec::new();
    logs.push("=== DEEP BLE DIAGNOSTICS (Tuya-Compatible Smart Bulb) ===".to_string());

    let devs = match scan_ble_devices(4) {
        Ok(d) => d,
        Err(e) => {
            logs.push(format!("BLE scan ERROR: {e}"));
            append_debug_log(&logs);
            return (None, logs);
        }
    };

    let target = if let Some(m) = mac_opt.filter(|s| !s.trim().is_empty()) {
        devs.iter()
            .find(|d| d.mac.eq_ignore_ascii_case(m.trim()))
            .or_else(|| devs.iter().find(|d| d.is_tuya))
            .cloned()
    } else {
        devs.iter().find(|d| d.is_tuya).cloned()
    };

    let Some(dev_info) = target else {
        logs.push(format!(
            "No Tuya-compatible BLE bulb advertising right now ({} BLE device(s) seen). Note: most Tuya Wi-Fi+BLE bulbs disable their BLE radio while connected to Wi-Fi (BLE activates when Wi-Fi disconnects or in pairing mode).",
            devs.len()
        ));
        append_debug_log(&logs);
        return (None, logs);
    };

    logs.push(format!(
        "BLE Advertisement: MAC={} | RSSI={} | Name='{}' | Proto={:?} | Bound={:?}",
        dev_info.mac, dev_info.rssi, dev_info.name, dev_info.protocol_ver, dev_info.is_bound
    ));
    logs.push(format!("  SvcData(0x16) = {}", dev_info.svc_hex));
    logs.push(format!("  MfrData(0xFF) = {}", dev_info.mfr_hex));
    if !dev_info.decoded_pid.is_empty() {
        logs.push(format!("  Decoded ProductID = '{}'", dev_info.decoded_pid));
    }
    if !dev_info.decoded_uuid.is_empty() {
        logs.push(format!("  Decoded UUID = '{}'", dev_info.decoded_uuid));
    } else if let Some(raw_u) = dev_info.decoded_uuid_raw {
        logs.push(format!("  Decoded raw UUID (16B) = {}", hex_encode(&raw_u)));
    }

    thread::sleep(Duration::from_millis(300));
    let mut gatt = match TuyaBleGatt::connect(&dev_info.mac) {
        Ok(g) => g,
        Err(e) => {
            logs.push(format!("GATT connect ERROR: {e}"));
            append_debug_log(&logs);
            return (Some(dev_info), logs);
        }
    };
    logs.push("GATT 0x1910 connected (Write 0x2B11 + Notify 0x2B10 active).".to_string());

    // Step 1: DEVICE_INFO (0x0000)
    let mut proto_ver = dev_info.protocol_ver.unwrap_or(3).max(3);
    match gatt.send_and_recv(CMD_DEVICE_INFO, &[0x00, 0x14], proto_ver, 0x00, None, None, None, 3000, false) {
        Ok(pkt) => {
            logs.push(format!(
                "DEVICE_INFO OK (sec_flag=0x{:02X}, seq={}, ack={}, cmd=0x{:04X}):",
                pkt.security_flag, pkt.seq, pkt.ack, pkt.cmd
            ));
            for l in parse_device_info_details(&pkt.data) {
                logs.push(l);
            }
            if pkt.data.len() >= 3 {
                proto_ver = pkt.data[2].max(3);
            }
        }
        Err(e) => {
            logs.push(format!("DEVICE_INFO (sec=0x00) error: {e}"));
        }
    }

    // Step 2: Test PAIR (0x0001) if UUID decoded
    let uuid_bytes_16: Option<[u8; 16]> = if let Some(raw) = dev_info.decoded_uuid_raw {
        Some(raw)
    } else if dev_info.decoded_uuid.len() >= 16 {
        let mut a = [0u8; 16];
        a.copy_from_slice(&dev_info.decoded_uuid.as_bytes()[..16]);
        Some(a)
    } else {
        None
    };

    if let Some(u16b) = uuid_bytes_16 {
        match gatt.send_and_recv(CMD_PAIR, &u16b, proto_ver, 0x00, None, None, None, 2500, false) {
            Ok(pr) => {
                logs.push(format!("PAIR (0x0001, 16B UUID) reply: {:02X?}", pr.data));
                // Wait 1200ms to capture & drain unsolicited post-PAIR notifications (e.g. FRM_RPT_NET_STAT_REQ 0x001E)
                let unsol = gatt.drain_pending_packets(1200);
                for u in &unsol {
                    let sf = u.first().copied().unwrap_or(0xFF);
                    logs.push(format!(
                        "  Unsolicited post-PAIR notification: {}B, sec_flag=0x{:02X}, hex={}",
                        u.len(),
                        sf,
                        hex_encode(u)
                    ));
                }

                // Step 3a: Probe v3.3 FRM_NET_CONFIG_INFO_REQ (0x0021) with harmless empty JSON "{}"
                match gatt.send_and_recv_reply(CMD_NET_CONFIG_V3, b"{}", proto_ver, 0x00, None, None, None, 2500, false) {
                    Ok(BleReply::Decoded(r)) => logs.push(format!(
                        "PROBE v3.3 NET_CONFIG (0x0021 '{{}}') REPLIED (plaintext)! cmd=0x{:04X}, sec=0x{:02X}, hex={}, ascii='{}'",
                        r.cmd,
                        r.security_flag,
                        hex_encode(&r.data),
                        String::from_utf8_lossy(&r.data)
                    )),
                    Ok(BleReply::EncryptedReply { sec_flag, raw_len, raw_hex }) => {
                        logs.push(format!(
                            "PROBE v3.3 NET_CONFIG (0x0021 '{{}}') REPLIED (KEY_2 encrypted)! sec=0x{:02X}, {}B, hex={}",
                            sec_flag, raw_len, raw_hex
                        ));
                        // Capture any follow-up 0x0022 NET_CONFIG_RESPONSE_REPORT (~800-1000ms after 0x0021)
                        let extra = gatt.drain_pending_packets(1100);
                        for u in &extra {
                            let sf = u.first().copied().unwrap_or(0xFF);
                            logs.push(format!(
                                "  Post-0x0021 follow-up (e.g. 0x0022 report): {}B, sec_flag=0x{:02X}, hex={}",
                                u.len(),
                                sf,
                                hex_encode(u)
                            ));
                        }
                    }
                    Err(e) => logs.push(format!("PROBE v3.3 NET_CONFIG (0x0021 '{{}}'): {e}")),
                }

                // Step 3b: Probe read-only STATE_QUERY (0x0003)
                match gatt.send_and_recv_reply(CMD_DEVICE_STATUS, &[], proto_ver, 0x00, None, None, None, 1500, false) {
                    Ok(BleReply::Decoded(r)) => logs.push(format!(
                        "PROBE STATE_QUERY (0x0003) REPLIED! cmd=0x{:04X}, sec=0x{:02X}, hex={}",
                        r.cmd,
                        r.security_flag,
                        hex_encode(&r.data)
                    )),
                    Ok(BleReply::EncryptedReply { sec_flag, raw_len, .. }) => logs.push(format!(
                        "PROBE STATE_QUERY (0x0003) REPLIED (encrypted sec=0x{:02X}, {}B)",
                        sec_flag, raw_len
                    )),
                    Err(e) => logs.push(format!("PROBE STATE_QUERY (0x0003): {e}")),
                }

                // Step 3c: Probe v3.7+/v4.4 channel 0x801B GET_AP_NAME (0x0006)
                let mut p = vec![0x00, 0x01];
                p.extend_from_slice(&SUBCMD_GET_AP_NAME.to_be_bytes());
                match gatt.send_and_recv_reply(CMD_DOWNLINK_TRANSPARENT, &p, proto_ver, 0x00, None, None, None, 1500, false) {
                    Ok(BleReply::Decoded(r)) => logs.push(format!(
                        "PROBE Channel 0x801B GET_AP_NAME(0x0006) REPLIED! cmd=0x{:04X}, hex={}, ascii='{}'",
                        r.cmd,
                        hex_encode(&r.data),
                        String::from_utf8_lossy(&r.data)
                    )),
                    Ok(BleReply::EncryptedReply { sec_flag, raw_len, .. }) => logs.push(format!(
                        "PROBE Channel 0x801B GET_AP_NAME(0x0006) REPLIED (encrypted sec=0x{:02X}, {}B)",
                        sec_flag, raw_len
                    )),
                    Err(e) => logs.push(format!("PROBE Channel 0x801B GET_AP_NAME(0x0006): {e}")),
                }
            }
            Err(e) => logs.push(format!("PAIR (0x0001) error: {e}")),
        }
    } else {
        logs.push("UUID not decoded from BLE advertisement — skipping automatic PAIR test.".to_string());
    }

    let raw_trace = gatt.drain_trace();
    append_debug_log(&logs);
    append_debug_log(&raw_trace);
    (Some(dev_info), logs)
}

// =========================================================================
// BLE WI-FI PROVISIONING (PRESERVES ALL STEP LOGS + PAIR + FLAG 0x0001!)
// =========================================================================

#[cfg(windows)]
pub fn provision_wifi_over_ble(
    mac: &str,
    ssid: &str,
    password: &str,
    token: &str,
    local_key: &str,
    uuid: &str,
    device_id: &str,
) -> (bool, Vec<String>) {
    let mut logs = Vec::new();
    if ssid.trim().is_empty() {
        logs.push("ERROR: Enter your 2.4 GHz Wi-Fi network name (SSID).".to_string());
        return (false, logs);
    }

    // Quick 2s adv peek if UUID not supplied so we can decrypt UUID for PAIR (0x0001)!
    let mut resolved_uuid_raw: Option<[u8; 16]> = None;
    let mut resolved_uuid_str = uuid.trim().to_string();
    if resolved_uuid_str.is_empty() {
        if let Ok(devs) = scan_ble_devices(2) {
            let matched = if !mac.trim().is_empty() {
                devs.iter().find(|d| d.mac.eq_ignore_ascii_case(mac.trim()))
            } else {
                devs.iter().find(|d| d.is_tuya)
            };
            if let Some(d) = matched {
                if !d.decoded_uuid.is_empty() {
                    resolved_uuid_str = d.decoded_uuid.clone();
                    logs.push(format!("UUID decoded from BLE advertisement: '{resolved_uuid_str}' (PID='{}')", d.decoded_pid));
                }
                resolved_uuid_raw = d.decoded_uuid_raw;
            }
        }
        thread::sleep(Duration::from_millis(250));
    }

    let has_lk = local_key.len() >= 6;
    let login_key: Option<Zeroizing<[u8; 16]>> = if has_lk {
        Some(Zeroizing::new(md5_16(&local_key.as_bytes()[..6])))
    } else {
        None
    };

    // Step 1: Connect GATT + DEVICE_INFO (0x0000) with automatic 1x reconnect retry if Windows WinRT BLE
    // returns a stale cached GATT handle (0x80000013) right after a BLE scan or bulb reboot.
    let mut proto_ver = 3u8;
    let mut proto_minor = 3u8;
    let mut session_key: Option<Zeroizing<[u8; 16]>> = None;
    let mut used_sec_flag = 0x00u8;

    let mut gatt_opt: Option<TuyaBleGatt> = None;
    let mut info_ok: Option<DecodedBlePacket> = None;
    let mut last_err = String::new();

    for attempt in 1..=2 {
        if attempt > 1 {
            logs.push("Reconnecting BLE GATT (attempt 2/2 after WinRT cache reset)...".to_string());
            thread::sleep(Duration::from_millis(900));
        } else {
            thread::sleep(Duration::from_millis(300));
        }
        let mut g = match TuyaBleGatt::connect(mac) {
            Ok(g) => g,
            Err(e) => {
                last_err = format!("BLE connect ERROR: {e}");
                continue;
            }
        };
        logs.push(format!("BLE connected to {mac} (GATT 0x1910 -> 0x2B11/0x2B10)."));
        let info_res = if let Some(ref lk) = login_key {
            g.send_and_recv(CMD_DEVICE_INFO, &[0x00, 0x14], 3, 0x04, Some(&**lk), Some(&**lk), None, 2500, false)
                .or_else(|_| {
                    g.send_and_recv(CMD_DEVICE_INFO, &[0x00, 0x14], 3, 0x00, None, None, None, 2500, false)
                })
        } else {
            g.send_and_recv(CMD_DEVICE_INFO, &[0x00, 0x14], 3, 0x00, None, None, None, 2500, false)
        };
        match info_res {
            Ok(info) => {
                gatt_opt = Some(g);
                info_ok = Some(info);
                break;
            }
            Err(e) => {
                last_err = format!("DEVICE_INFO (0x0000) ERROR: {e}");
                let tr = g.drain_trace();
                append_debug_log(&tr);
            }
        }
    }

    let (mut gatt, info) = match (gatt_opt, info_ok) {
        (Some(g), Some(i)) => (g, i),
        _ => {
            logs.push(last_err);
            logs.push("Hint: if the bulb is already bound, unbind it first or power-cycle it 3 times until it blinks rapidly.".to_string());
            append_debug_log(&logs);
            return (false, logs);
        }
    };

    logs.push(format!("DEVICE_INFO OK (sec_flag=0x{:02X}):", info.security_flag));
    for l in parse_device_info_details(&info.data) {
        logs.push(l);
    }
    if info.data.len() >= 12 {
        proto_ver = info.data[2].max(3);
        proto_minor = info.data[3];
        let is_bound = info.data[5] != 0;
        let srand = &info.data[6..12];
        if has_lk && info.security_flag != 0x00 {
            let mut seed = Zeroizing::new(Vec::with_capacity(12));
            seed.extend_from_slice(&local_key.as_bytes()[..6]);
            seed.extend_from_slice(srand);
            session_key = Some(Zeroizing::new(md5_16(&seed)));
            used_sec_flag = 0x05;
        } else {
            used_sec_flag = 0x00;
            if is_bound && !has_lk {
                logs.push("WARNING: Bulb reported Bound=true! If pairing fails, unbind it first or power-cycle 3x until blinking fast.".to_string());
            }
        }
    }

    // Step 2: ALWAYS run FRM_PAIR_REQ (0x0001) BEFORE NetConfig!
    let pair_payload: Option<Vec<u8>> = if used_sec_flag == 0x05 && !resolved_uuid_str.is_empty() && !device_id.is_empty() {
        Some(build_ble_pair_payload_44(&resolved_uuid_str, local_key, device_id).to_vec())
    } else if let Some(raw16) = resolved_uuid_raw {
        Some(raw16.to_vec())
    } else if resolved_uuid_str.len() >= 16 {
        Some(resolved_uuid_str.as_bytes()[..16].to_vec())
    } else {
        None
    };

    let lk_ref: Option<&[u8; 16]> = login_key.as_deref();
    let sk_ref: Option<&[u8; 16]> = session_key.as_deref();
    let send_key = if used_sec_flag == 0x05 { sk_ref } else { None };
    if let Some(pp) = pair_payload {
        match gatt.send_and_recv(
            CMD_PAIR,
            &pp,
            proto_ver,
            used_sec_flag,
            send_key,
            lk_ref,
            sk_ref,
            2500,
            false,
        ) {
            Ok(pr) => {
                logs.push(format!("BLE PAIR (0x0001) OK: reply={:02X?}", pr.data));
                // Drain unsolicited post-PAIR notification (FRM_RPT_NET_STAT_REQ 0x001E) so it doesn't collide with NetConfig reply
                let unsol = gatt.drain_pending_packets(1100);
                if !unsol.is_empty() {
                    logs.push(format!(
                        "  ({} post-PAIR notification(s) drained before Wi-Fi provisioning)",
                        unsol.len()
                    ));
                }
            }
            Err(e) => logs.push(format!("BLE PAIR (0x0001) note: {e}")),
        }
    } else {
        logs.push("Note: UUID not available for PAIR (0x0001); trying NetConfig directly...".to_string());
    }

    // Step 3: Auto-select Wi-Fi NetConfig command by BLE protocol version:
    //   - v3.0..v3.6 (including v3.3 bulbs): CMD_NET_CONFIG_V3 (0x0021) + JSON {"ssid","pwd","passwd","token"}
    //   - v3.7+ / v4.x:                      CMD_DOWNLINK_TRANSPARENT (0x801B) + [00 01 00 01] + JSON
    // Include BOTH "pwd" (ble_netcfg v4) and "passwd" (legacy v3.3 / AP parsers) so either firmware key succeeds!
    let tok_val = if token.trim().is_empty() { "00000000" } else { token.trim() };
    let cfg_json = Zeroizing::new(
        serde_json::json!({
            "ssid": ssid,
            "pwd": password,
            "passwd": password,
            "token": tok_val,
        })
        .to_string(),
    );

    let mut ch801b_payload = Zeroizing::new(Vec::with_capacity(4 + cfg_json.len()));
    ch801b_payload.extend_from_slice(&[0x00, 0x01]); // flag bit0=1 (need response), bit1=0 (single packet)
    ch801b_payload.extend_from_slice(&SUBCMD_BT_NETCFG.to_be_bytes());
    ch801b_payload.extend_from_slice(cfg_json.as_bytes());

    let use_v3_first = (proto_ver, proto_minor) < (3, 7);
    let attempts: [(&str, u16, &[u8]); 2] = if use_v3_first {
        [
            ("NET_CONFIG v3.3 (0x0021)", CMD_NET_CONFIG_V3, cfg_json.as_bytes()),
            ("BT_NETCFG v4 (0x801B)", CMD_DOWNLINK_TRANSPARENT, &ch801b_payload),
        ]
    } else {
        [
            ("BT_NETCFG v4 (0x801B)", CMD_DOWNLINK_TRANSPARENT, &ch801b_payload),
            ("NET_CONFIG v3.3 (0x0021)", CMD_NET_CONFIG_V3, cfg_json.as_bytes()),
        ]
    };

    let mut ok = false;
    for (label, cmd_id, pay) in attempts {
        logs.push(format!(
            "Sending Wi-Fi credentials via {label} (Proto=v{proto_ver}.{proto_minor}, sec=0x{used_sec_flag:02X})..."
        ));
        match gatt.send_and_recv_reply(
            cmd_id,
            pay,
            proto_ver,
            used_sec_flag,
            send_key,
            lk_ref,
            sk_ref,
            4000,
            true,
        ) {
            Ok(BleReply::Decoded(resp)) => {
                logs.push(format!(
                    "{label} OK! SSID='{ssid}' | Resp cmd=0x{:04X}, bytes={:02X?}",
                    resp.cmd, resp.data
                ));
                ok = true;
                break;
            }
            Ok(BleReply::EncryptedReply { sec_flag, raw_len, .. }) => {
                logs.push(format!(
                    "{label} RECEIVED by bulb! (Encrypted reply sec_flag=0x{sec_flag:02X}, {raw_len}B — expected for Tuya BLE v3.3 unbound mode)."
                ));
                // Wait up to 3.5s to capture follow-up 0x0022 NET_CONFIG_RESPONSE_REPORT frames before closing GATT
                let extra = gatt.drain_pending_packets(3500);
                if !extra.is_empty() {
                    logs.push(format!(
                        "  (+{} NetConfig status notification(s) received from bulb)",
                        extra.len()
                    ));
                }
                ok = true;
                break;
            }
            Err(e) => {
                logs.push(format!("{label} failed: {e}"));
            }
        }
    }

    if ok {
        if token.trim().is_empty() {
            logs.push(
                "NOTICE (Cloud Token): Sent without a Tuya Cloud pairing token (placeholder used). Stock Tuya firmware requires a valid Cloud pairing token (from [Tuya Developer (BYOK)] or initial mobile app pairing) to complete Wi-Fi binding and generate a Local Key."
                    .to_string(),
            );
        } else {
            logs.push(
                "Wait 10-25s: the bulb should stop blinking, join your Wi-Fi, and appear under [Scan LAN]!"
                    .to_string(),
            );
        }
    } else {
        logs.push("ERROR: Neither BLE NetConfig command (0x0021 / 0x801B) received a reply. Run [BLE Diagnostics] and check smartbulb_debug.log.".to_string());
    }

    let tr = gatt.drain_trace();
    append_debug_log(&logs);
    append_debug_log(&tr);
    (ok, logs)
}

// =========================================================================
// DIRECT BLE DP CONTROL (TUYA BLE v3 / v4 WITH LOCAL KEY)
// =========================================================================

pub fn encode_ble_dps_v3(dps: &Map<String, Value>) -> Vec<u8> {
    let mut out = Vec::new();
    for (k, v) in dps {
        let Ok(dp_id) = k.parse::<u8>() else { continue };
        match v {
            Value::Bool(b) => {
                out.push(dp_id);
                out.push(1);
                out.push(1);
                out.push(if *b { 1 } else { 0 });
            }
            Value::Number(n) => {
                if let Some(iv) = n.as_i64() {
                    out.push(dp_id);
                    out.push(2);
                    out.push(4);
                    out.extend_from_slice(&(iv as i32).to_be_bytes());
                }
            }
            Value::String(s) => {
                if dp_id == 21 || dp_id == 2 {
                    let enum_v: u8 = match s.as_str() {
                        "white" => 0,
                        "colour" => 1,
                        "scene" => 2,
                        "music" => 3,
                        _ => 0,
                    };
                    out.push(dp_id);
                    out.push(4);
                    out.push(1);
                    out.push(enum_v);
                } else {
                    let b = s.as_bytes();
                    out.push(dp_id);
                    out.push(3);
                    out.push(b.len().min(255) as u8);
                    out.extend_from_slice(&b[..b.len().min(255)]);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(windows)]
struct AuthenticatedBleSession {
    gatt: TuyaBleGatt,
    login_key: Zeroizing<[u8; 16]>,
    session_key: Zeroizing<[u8; 16]>,
    proto_ver: u8,
    info_data: Vec<u8>,
}

#[cfg(windows)]
impl AuthenticatedBleSession {
    fn connect(
        mac: &str,
        device_id: &str,
        uuid: &str,
        local_key: &str,
        op_label: &str,
    ) -> Result<Self, String> {
        if local_key.len() < 6 {
            return Err(format!("{op_label} requires a 16-character Local Key."));
        }
        let dev_id = device_id.trim();
        if dev_id.is_empty() {
            return Err(format!("{op_label} requires a Device ID."));
        }
        let eff_uuid = if uuid.trim().is_empty() { dev_id } else { uuid.trim() };

        let mut gatt = TuyaBleGatt::connect(mac)?;
        let login_key = Zeroizing::new(md5_16(&local_key.as_bytes()[..6]));

        let info = gatt.send_and_recv(
            CMD_DEVICE_INFO,
            &[0x00, 0x14],
            3,
            0x04,
            Some(&*login_key),
            Some(&*login_key),
            None,
            3000,
            false,
        )?;
        if info.data.len() < 12 {
            return Err("Incomplete BLE DEVICE_INFO response.".to_string());
        }
        let proto_ver = info.data[2].max(3);
        let srand = &info.data[6..12];
        let mut seed = Zeroizing::new(Vec::with_capacity(12));
        seed.extend_from_slice(&local_key.as_bytes()[..6]);
        seed.extend_from_slice(srand);
        let session_key = Zeroizing::new(md5_16(&seed));

        let pair_payload = build_ble_pair_payload_44(eff_uuid, local_key, dev_id);
        let pair_resp = gatt.send_and_recv(
            CMD_PAIR,
            &pair_payload,
            proto_ver,
            0x05,
            Some(&*session_key),
            Some(&*login_key),
            Some(&*session_key),
            3000,
            true,
        )?;
        let pair_code = pair_resp.data.first().copied().unwrap_or(1);
        if pair_code != 0 && pair_code != 2 {
            return Err(format!("BLE authentication rejected by bulb (code {pair_code})."));
        }

        Ok(Self {
            gatt,
            login_key,
            session_key,
            proto_ver,
            info_data: info.data,
        })
    }

    fn send_cmd_reply(&mut self, cmd: u16, payload: &[u8], timeout_ms: u64) -> Result<BleReply, String> {
        self.gatt.send_and_recv_reply(
            cmd,
            payload,
            self.proto_ver,
            0x05,
            Some(&*self.session_key),
            Some(&*self.login_key),
            Some(&*self.session_key),
            timeout_ms,
            false,
        )
    }

    fn send_cmd(&mut self, cmd: u16, payload: &[u8], timeout_ms: u64) -> Result<DecodedBlePacket, String> {
        self.gatt.send_and_recv(
            cmd,
            payload,
            self.proto_ver,
            0x05,
            Some(&*self.session_key),
            Some(&*self.login_key),
            Some(&*self.session_key),
            timeout_ms,
            false,
        )
    }
}

#[cfg(windows)]
pub fn ble_send_dps(
    mac: &str,
    device_id: &str,
    uuid: &str,
    local_key: &str,
    dps: &Map<String, Value>,
) -> Result<String, String> {
    let mut sess = AuthenticatedBleSession::connect(mac, device_id, uuid, local_key, "Direct BLE control")?;
    let dp_bytes = encode_ble_dps_v3(dps);
    let reply = if sess.proto_ver >= 4 {
        let mut v4_payload = Vec::with_capacity(7 + dp_bytes.len());
        v4_payload.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00]);
        let mut i = 0;
        while i + 3 <= dp_bytes.len() {
            let id = dp_bytes[i];
            let ty = dp_bytes[i + 1];
            let ln = dp_bytes[i + 2] as usize;
            if i + 3 + ln > dp_bytes.len() {
                break;
            }
            v4_payload.push(id);
            v4_payload.push(ty);
            v4_payload.extend_from_slice(&(ln as u16).to_be_bytes());
            v4_payload.extend_from_slice(&dp_bytes[i + 3..i + 3 + ln]);
            i += 3 + ln;
        }
        sess.send_cmd_reply(CMD_DPS_V4, &v4_payload, 2500)?
    } else {
        sess.send_cmd_reply(CMD_DPS_V3, &dp_bytes, 2500)?
    };

    match reply {
        BleReply::Decoded(pkt) => {
            if (pkt.cmd == CMD_DPS_V3 || pkt.cmd == CMD_DPS_V4)
                && pkt.data.len() == 1
                && pkt.data[0] != 0
            {
                return Err(format!("Bulb rejected BLE DP command (code 0x{:02X}).", pkt.data[0]));
            }
        }
        BleReply::EncryptedReply { sec_flag, raw_len, .. } => {
            return Err(format!(
                "Bulb sent undecryptable BLE DP reply (sec_flag=0x{sec_flag:02X}, {raw_len}B)."
            ));
        }
    }

    Ok(format!("BLE v{} command confirmed by bulb {mac}.", sess.proto_ver))
}

/// Decode Tuya BLE v3 (`0x8001`/`0x8003`) or v4 (`0x8006`/`0x8007`) binary DP report payload into unified DP Map!
pub fn decode_ble_dps_payload(cmd: u16, data: &[u8]) -> Map<String, Value> {
    let mut out = Map::new();
    let is_v4 = cmd == CMD_DP_REPORT_V4 || cmd == CMD_DP_REPORT_TIME_V4;
    let has_time = cmd == CMD_DP_REPORT_TIME_V3 || cmd == CMD_DP_REPORT_TIME_V4;

    let mut pos: usize = 0;
    if is_v4 {
        // v4 report starts with [sn: 4B][flag: 1B]
        if data.len() < 5 {
            return out;
        }
        pos += 5;
    }
    if has_time {
        if pos >= data.len() {
            return out;
        }
        let time_type = data[pos];
        pos += 1;
        // Tuya BLE SDK: time_type 0 = 13-byte ASCII ms timestamp, time_type 1 = 4-byte uint32 Unix seconds
        let skip = if time_type == 0 { 13 } else { 4 };
        if pos + skip > data.len() {
            return out;
        }
        pos += skip;
    }

    let hdr_len = if is_v4 { 4 } else { 3 };
    while pos + hdr_len <= data.len() {
        let dp_id = data[pos];
        let dp_type = data[pos + 1];
        let val_len = if is_v4 {
            u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize
        } else {
            data[pos + 2] as usize
        };
        pos += hdr_len;
        if pos + val_len > data.len() {
            break;
        }
        let val_bytes = &data[pos..pos + val_len];
        pos += val_len;

        let val = match dp_type {
            1 => Value::Bool(val_bytes.first().copied().unwrap_or(0) != 0),
            2 => {
                let n: i64 = match val_bytes.len() {
                    4 => i32::from_be_bytes([val_bytes[0], val_bytes[1], val_bytes[2], val_bytes[3]]) as i64,
                    2 => i16::from_be_bytes([val_bytes[0], val_bytes[1]]) as i64,
                    1 => val_bytes[0] as i64,
                    _ => 0,
                };
                Value::from(n)
            }
            3 => {
                let s = String::from_utf8_lossy(val_bytes).to_string();
                Value::String(s)
            }
            4 => {
                let e = val_bytes.first().copied().unwrap_or(0);
                if dp_id == 21 || dp_id == 2 {
                    let mode = match e {
                        0 => "white",
                        1 => "colour",
                        2 => "scene",
                        3 => "music",
                        _ => "white",
                    };
                    Value::String(mode.to_string())
                } else {
                    Value::from(e)
                }
            }
            5 => {
                let mut u: u32 = 0;
                for &b in val_bytes.iter().take(4) {
                    u = (u << 8) | (b as u32);
                }
                Value::from(u)
            }
            _ => Value::String(hex_encode(val_bytes).to_ascii_lowercase()),
        };
        out.insert(dp_id.to_string(), val);
    }
    out
}

/// Query live DPs and hardware info directly from the bulb over Bluetooth LE (Tuya BLE v3/v4, 100% offline)!
#[cfg(windows)]
pub fn ble_query_dps(
    mac: &str,
    device_id: &str,
    uuid: &str,
    local_key: &str,
) -> Result<(Map<String, Value>, String), String> {
    let mut sess = AuthenticatedBleSession::connect(mac, device_id, uuid, local_key, "BLE status query")?;
    let dev_ver = format!("{}.{}", sess.info_data[0], sess.info_data[1]);
    let proto_ver = sess.proto_ver;
    let proto_minor = sess.info_data[3];
    let is_bound = sess.info_data[5] != 0;
    let hw_ver = if sess.info_data.len() >= 14 {
        format!("{}.{}", sess.info_data[12], sess.info_data[13])
    } else {
        "?".to_string()
    };

    // Send CMD_DEVICE_STATUS (0x0003 = FRM_STATE_QUERY) and collect all incoming DP report frames!
    let _ = sess.gatt.drain_pending_packets(0);
    let seq = sess.gatt.seq;
    sess.gatt.seq += 1;
    let chunks = build_ble_chunks(seq, 0, CMD_DEVICE_STATUS, &[], proto_ver, 0x05, Some(&*sess.session_key))?;
    sess.gatt.write_chunks(&chunks, false)?;

    let mut merged = Map::new();
    let deadline = Instant::now() + Duration::from_millis(2800);
    let mut last_dp_at: Option<Instant> = None;

    while Instant::now() < deadline {
        if let Some(t) = last_dp_at {
            if t.elapsed() >= Duration::from_millis(750) {
                break;
            }
        }
        let Some(raw) = sess.gatt.wait_packet(180) else { continue };
        let Ok(pkt) = decode_ble_reassembled(&raw, Some(&*sess.login_key), Some(&*sess.session_key)) else {
            continue;
        };
        if matches!(
            pkt.cmd,
            CMD_DP_REPORT_V3 | CMD_DP_REPORT_TIME_V3 | CMD_DP_REPORT_V4 | CMD_DP_REPORT_TIME_V4
        ) {
            let parsed = decode_ble_dps_payload(pkt.cmd, &pkt.data);
            for (k, v) in parsed {
                merged.insert(k, v);
            }
            last_dp_at = Some(Instant::now());

            // Send ACK so device flushes any subsequent DP frames immediately
            let ack_seq = sess.gatt.seq;
            sess.gatt.seq += 1;
            let ack_payload: Vec<u8> = if pkt.cmd == CMD_DP_REPORT_V4 || pkt.cmd == CMD_DP_REPORT_TIME_V4 {
                if pkt.data.len() >= 5 {
                    let mut v = pkt.data[..5].to_vec();
                    v.push(0x00);
                    v
                } else {
                    vec![0x00]
                }
            } else {
                vec![0x00]
            };
            if let Ok(ack_chunks) = build_ble_chunks(
                ack_seq,
                pkt.seq,
                pkt.cmd,
                &ack_payload,
                proto_ver,
                0x05,
                Some(&*sess.session_key),
            ) {
                let _ = sess.gatt.write_chunks(&ack_chunks, false);
            }
        }
    }

    let pid_part = extract_device_info_product_key(&sess.info_data)
        .map(|pk| format!(" | PID={pk}"))
        .unwrap_or_default();
    let hw_info = format!(
        "BLE v{proto_ver}.{proto_minor} | DevVer={dev_ver} | HwVer={hw_ver} | Bound={is_bound}{pid_part}"
    );
    Ok((merged, hw_info))
}

/// Scan Bluetooth LE and automatically select the best Tuya bulb for pairing (preferring unbound bulbs in pairing mode).
#[cfg(windows)]
pub fn find_tuya_ble_bulb_for_pairing(preferred_mac: &str, duration_secs: u64) -> Result<BleDeviceInfo, String> {
    let devs = scan_ble_devices(duration_secs.clamp(2, 8))?;
    let pref = preferred_mac.trim();
    if !pref.is_empty() {
        if let Some(d) = devs.iter().find(|d| d.mac.eq_ignore_ascii_case(pref)) {
            return Ok(d.clone());
        }
    }
    // Prefer unbound Tuya BLE bulb (blinking in pairing mode), then any Tuya BLE device with strongest RSSI
    if let Some(unbound) = devs.iter().find(|d| d.is_tuya && d.is_bound == Some(false)) {
        return Ok(unbound.clone());
    }
    if let Some(any_tuya) = devs.iter().find(|d| d.is_tuya) {
        return Ok(any_tuya.clone());
    }
    Err("No Tuya-compatible BLE bulb detected nearby. Turn the bulb OFF/ON 3 times until it blinks rapidly, and ensure Windows Bluetooth is enabled.".to_string())
}

/// Unbind / reset the bulb directly over Bluetooth LE using official `tuya-ble-sdk` frames
/// (`CMD_UNBIND 0x0005` / fallback `CMD_DEVICE_RESET 0x0006`), returning it to pairing mode.
#[cfg(windows)]
pub fn ble_unbind_device(
    mac: &str,
    device_id: &str,
    uuid: &str,
    local_key: &str,
) -> Result<String, String> {
    if local_key.len() < 6 {
        return Err("BLE unbind requires Local Key (at least 6 chars).".to_string());
    }
    if device_id.trim().is_empty() {
        return Err("BLE unbind requires Device ID.".to_string());
    }
    let target_mac = if mac.trim().is_empty() {
        find_tuya_ble_bulb_for_pairing("", 4)?.mac
    } else {
        mac.trim().to_string()
    };

    let mut sess = AuthenticatedBleSession::connect(&target_mac, device_id, uuid, local_key, "BLE unbind")?;
    if let Ok(ack) = sess.send_cmd(CMD_UNBIND, &[], 3000) {
        let code = ack.data.first().copied().unwrap_or(0);
        if code == 0 {
            return Ok(format!(
                "OK BLE ({target_mac}): bulb accepted unbind (CMD_UNBIND 0x0005, status=0x00) and should return to pairing mode!"
            ));
        }
    }

    match sess.send_cmd(CMD_DEVICE_RESET, &[], 3000) {
        Ok(ack) => {
            let code = ack.data.first().copied().unwrap_or(0);
            if code == 0 {
                Ok(format!(
                    "OK BLE ({target_mac}): bulb accepted reset/unbind (CMD_DEVICE_RESET 0x0006, status=0x00)!"
                ))
            } else {
                Err(format!("Bulb rejected BLE reset (status=0x{code:02X})."))
            }
        }
        Err(e) => Err(format!(
            "Bulb did not confirm BLE unbind ({e}). Some Wi-Fi+BLE firmwares require unbinding via Tuya Developer Cloud or power-cycling 3x."
        )),
    }
}

#[cfg(not(windows))]
pub fn scan_ble_devices(_duration_secs: u64) -> Result<Vec<BleDeviceInfo>, String> {
    Err("Bluetooth LE GATT radio access requires Windows WinRT (use `--lan` or AP provisioning on Unix).".to_string())
}

#[cfg(not(windows))]
pub fn probe_ble_bulb(_mac_opt: Option<&str>) -> (Option<BleDeviceInfo>, Vec<String>) {
    (
        None,
        vec!["BLE GATT probe requires Windows WinRT (Bluetooth radio backend not enabled on Unix).".to_string()],
    )
}

#[cfg(not(windows))]
pub fn provision_wifi_over_ble(
    _mac: &str,
    _ssid: &str,
    _password: &str,
    _token: &str,
    _local_key: &str,
    _uuid: &str,
    _device_id: &str,
) -> (bool, Vec<String>) {
    (
        false,
        vec!["BLE Wi-Fi provisioning requires Windows WinRT (use `provision-ap` over Wi-Fi hotspot on Unix).".to_string()],
    )
}

#[cfg(not(windows))]
pub fn ble_send_dps(
    _mac: &str,
    _device_id: &str,
    _uuid: &str,
    _local_key: &str,
    _dps: &Map<String, Value>,
) -> Result<String, String> {
    Err("Direct BLE GATT control requires Windows WinRT (use `--lan` on Unix).".to_string())
}

#[cfg(not(windows))]
pub fn ble_query_dps(
    _mac: &str,
    _device_id: &str,
    _uuid: &str,
    _local_key: &str,
) -> Result<(Map<String, Value>, String), String> {
    Err("Direct BLE GATT query requires Windows WinRT (use `--lan` on Unix).".to_string())
}

#[cfg(not(windows))]
pub fn find_tuya_ble_bulb_for_pairing(
    _preferred_mac: &str,
    _duration_secs: u64,
) -> Result<BleDeviceInfo, String> {
    Err("BLE bulb discovery requires Windows WinRT.".to_string())
}

#[cfg(not(windows))]
pub fn ble_unbind_device(
    _mac: &str,
    _device_id: &str,
    _uuid: &str,
    _local_key: &str,
) -> Result<String, String> {
    Err("BLE unbind requires Windows WinRT.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ble_frame_roundtrip_encrypted_and_plain() {
        let key = md5_16(b"abcdef");
        let chunks = build_ble_chunks(1, 0, CMD_DEVICE_INFO, &[0x00, 0x14], 3, 0x04, Some(&key)).unwrap();
        let mut rx = BleRxState::new(Instant::now());
        for c in &chunks {
            rx.push_chunk(c);
        }
        assert_eq!(rx.completed.len(), 1);
        let dec = decode_ble_reassembled(&rx.completed[0], Some(&key), None).unwrap();
        assert_eq!(dec.cmd, CMD_DEVICE_INFO);
        assert_eq!(dec.data, vec![0x00, 0x14]);

        // Plaintext without IV
        let pchunks = build_ble_chunks(2, 0, CMD_DEVICE_INFO, &[0x00, 0x14], 3, 0x00, None).unwrap();
        let mut rx2 = BleRxState::new(Instant::now());
        for c in &pchunks {
            rx2.push_chunk(c);
        }
        let dec2 = decode_ble_reassembled(&rx2.completed[0], None, None).unwrap();
        assert_eq!(dec2.seq, 2);
        assert_eq!(dec2.data, vec![0x00, 0x14]);

        // Plaintext WITH 16-byte IV prefix (as sent by TuyaOpen ble_mgr.c line 545!)
        let mut with_iv = vec![0x00u8];
        with_iv.extend_from_slice(&[0xAA; 16]);
        with_iv.extend_from_slice(&rx2.completed[0][1..]);
        let dec3 = decode_ble_reassembled(&with_iv, None, None).unwrap();
        assert_eq!(dec3.seq, 2);
        assert_eq!(dec3.data, vec![0x00, 0x14]);
    }

    #[test]
    fn test_adv_uuid_decrypt_roundtrip() {
        let pid = b"testpid1";
        let uuid = b"uuid1234567890ab";
        let key = md5_16(pid);
        let enc = Aes128CbcEnc::new((&key).into(), (&key).into())
            .encrypt_padded_vec_mut::<NoPadding>(uuid);
        let mut svc = vec![0x01, 0xA2, 0x00];
        svc.extend_from_slice(pid);
        let mut mfr = vec![0x08, 0x03, 0x00, 0x00, 0x0C, 0x00];
        mfr.extend_from_slice(&enc);
        let (dpid, duuid, raw) = try_decode_adv_pid_uuid(&svc, &mfr);
        assert_eq!(dpid, "testpid1");
        assert_eq!(duuid, "uuid1234567890ab");
        assert_eq!(raw, Some(*uuid));
    }

    #[test]
    fn test_ble_dp_decode_v3_and_v4() {
        let mut dps = Map::new();
        dps.insert("20".to_string(), Value::Bool(true));
        dps.insert("21".to_string(), Value::String("colour".to_string()));
        dps.insert("22".to_string(), Value::from(750));
        dps.insert("24".to_string(), Value::String("007803e801f4".to_string()));
        let enc_v3 = encode_ble_dps_v3(&dps);
        let dec_v3 = decode_ble_dps_payload(CMD_DP_REPORT_V3, &enc_v3);
        assert_eq!(dec_v3["20"], Value::Bool(true));
        assert_eq!(dec_v3["21"], Value::String("colour".to_string()));
        assert_eq!(dec_v3["22"], Value::from(750));
        assert_eq!(dec_v3["24"], Value::String("007803e801f4".to_string()));

        // Build v4 frame (5B header + 2-byte length TLV)
        let mut enc_v4 = vec![0x00, 0x00, 0x00, 0x01, 0x00];
        enc_v4.extend_from_slice(&[20, 1, 0, 1, 1]); // DP 20 = true
        enc_v4.extend_from_slice(&[23, 2, 0, 4, 0, 0, 0x01, 0xF4]); // DP 23 = 500
        let dec_v4 = decode_ble_dps_payload(CMD_DP_REPORT_V4, &enc_v4);
        assert_eq!(dec_v4["20"], Value::Bool(true));
        assert_eq!(dec_v4["23"], Value::from(500));
    }

    #[test]
    fn test_ble_unbind_and_reset_frame_roundtrip() {
        let sess_key = md5_16(b"abcdef123456");
        for cmd in [CMD_UNBIND, CMD_DEVICE_RESET] {
            let chunks = build_ble_chunks(7, 0, cmd, &[], 3, 0x05, Some(&sess_key)).unwrap();
            let mut rx = BleRxState::new(Instant::now());
            for c in &chunks {
                rx.push_chunk(c);
            }
            assert_eq!(rx.completed.len(), 1);
            let dec = decode_ble_reassembled(&rx.completed[0], None, Some(&sess_key)).unwrap();
            assert_eq!(dec.cmd, cmd);
            assert!(dec.data.is_empty());
        }
    }

    #[test]
    fn test_ble_pair_payload_44_fixed_offsets_and_timed_dp_report() {
        // 20-char UUID must NOT shift login_key off offset 16..22
        let p = build_ble_pair_payload_44("12345678901234567890", "ABCDEF1234567890", "eb12345678901234567890");
        assert_eq!(&p[0..16], b"1234567890123456");
        assert_eq!(&p[16..22], b"ABCDEF");
        assert_eq!(&p[22..44], b"eb12345678901234567890");

        // Short UUID must be zero-padded before offset 16
        let p2 = build_ble_pair_payload_44("short", "123456", "dev1");
        assert_eq!(&p2[0..5], b"short");
        assert_eq!(&p2[5..16], &[0u8; 11]);
        assert_eq!(&p2[16..22], b"123456");
        assert_eq!(&p2[22..26], b"dev1");
        assert_eq!(&p2[26..44], &[0u8; 18]);

        // Timed DP report: time_type=0 => 13-byte ASCII ms timestamp, time_type=1 => 4-byte uint32
        let mut t0 = vec![0u8];
        t0.extend_from_slice(b"1700000000000");
        t0.extend_from_slice(&[20, 1, 1, 1]); // DP 20 = true
        let d0 = decode_ble_dps_payload(CMD_DP_REPORT_TIME_V3, &t0);
        assert_eq!(d0.get("20"), Some(&Value::Bool(true)));

        let mut t1 = vec![1u8, 0x65, 0x53, 0xF1, 0x00]; // 4-byte Unix timestamp
        t1.extend_from_slice(&[20, 1, 1, 0]); // DP 20 = false
        let d1 = decode_ble_dps_payload(CMD_DP_REPORT_TIME_V3, &t1);
        assert_eq!(d1.get("20"), Some(&Value::Bool(false)));

        // BLE wire logging is strictly opt-in via SMARTBULB_BLE_DEBUG=1
        if std::env::var("SMARTBULB_BLE_DEBUG").is_err() {
            assert!(!ble_debug_logging_enabled());
        }
    }
}
