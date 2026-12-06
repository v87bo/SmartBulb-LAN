//! Shared low-level utilities: timestamps, OS CSPRNG, hex/Base64/URL encoding,
//! HMAC-SHA256, MD5, Win32 UTF-16 conversion, and local IANA timezone resolution.

use hmac::{Hmac, Mac};
use md5::{Digest as Md5Digest, Md5};
use sha2::Sha256;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::time::{SystemTime, UNIX_EPOCH};

type HmacSha256 = Hmac<Sha256>;

pub(crate) fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1_700_000_000_000)
}

pub(crate) fn now_ms_u64() -> u64 {
    now_ms().min(u64::MAX as u128) as u64
}

pub(crate) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000)
}

pub(crate) fn fill_csprng(buf: &mut [u8]) -> Result<(), String> {
    getrandom::getrandom(buf)
        .map_err(|e| format!("OS CSPRNG (BCryptGenRandom) unavailable: {e}"))
}

pub(crate) fn csprng_array<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    fill_csprng(&mut buf)?;
    Ok(buf)
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub(crate) fn hex_upper(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

pub(crate) fn url_encode_component(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    out
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        if i + 1 < input.len() {
            out.push(TBL[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TBL[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !cleaned.len().is_multiple_of(4) {
        return Err("Invalid Base64 length".to_string());
    }
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    let total_chunks = cleaned.len() / 4;
    for (ci, chunk) in cleaned.chunks(4).enumerate() {
        let is_last = ci + 1 == total_chunks;
        let c0 = val(chunk[0]).ok_or("Invalid Base64 character")?;
        let c1 = val(chunk[1]).ok_or("Invalid Base64 character")?;
        out.push((c0 << 2) | (c1 >> 4));
        if chunk[2] == b'=' {
            if !is_last || chunk[3] != b'=' {
                return Err("Invalid Base64 padding".to_string());
            }
        } else {
            let c2 = val(chunk[2]).ok_or("Invalid Base64 character")?;
            out.push((c1 << 4) | (c2 >> 2));
            if chunk[3] == b'=' {
                if !is_last {
                    return Err("Invalid Base64 padding".to_string());
                }
            } else {
                let c3 = val(chunk[3]).ok_or("Invalid Base64 character")?;
                out.push((c2 << 6) | c3);
            }
        }
    }
    Ok(out)
}

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC-SHA256 accepts any key size");
    mac.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

pub(crate) fn md5_16(data: &[u8]) -> [u8; 16] {
    let mut hasher = Md5::new();
    hasher.update(data);
    let mut out = [0u8; 16];
    out.copy_from_slice(&hasher.finalize());
    out
}

pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

#[repr(C)]
struct WinSystemTime {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

#[repr(C)]
struct TimeZoneInformation {
    bias: i32,
    standard_name: [u16; 32],
    standard_date: WinSystemTime,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight_date: WinSystemTime,
    daylight_bias: i32,
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn GetTimeZoneInformation(lpTimeZoneInformation: *mut TimeZoneInformation) -> u32;
    fn GetLocalTime(lpSystemTime: *mut WinSystemTime);
}

/// Snapshot of local Windows date/time (no external `chrono`/`time` crate needed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8, // 0 = Sun .. 6 = Sat
}

/// Reads the current local wall-clock date/time via Win32 `GetLocalTime`.
pub(crate) fn local_date_time_now() -> LocalDateTime {
    let mut st = std::mem::MaybeUninit::<WinSystemTime>::zeroed();
    // SAFETY: `st` points to a properly sized `WinSystemTime` for Win32 `GetLocalTime`.
    unsafe { GetLocalTime(st.as_mut_ptr()) };
    // SAFETY: `GetLocalTime` always initializes every field of `WinSystemTime`.
    let st = unsafe { st.assume_init() };
    LocalDateTime {
        year: st.w_year as i32,
        month: st.w_month.clamp(1, 12) as u8,
        day: st.w_day.clamp(1, 31) as u8,
        hour: (st.w_hour % 24) as u8,
        minute: (st.w_minute % 60) as u8,
        second: (st.w_second % 60) as u8,
        weekday: (st.w_day_of_week % 7) as u8,
    }
}

/// Returns the local UTC offset in minutes (e.g. `-180` for `UTC-03:00` Brazil, `+60` for `UTC+01:00`).
pub(crate) fn local_utc_offset_minutes() -> i32 {
    let mut tzi = std::mem::MaybeUninit::<TimeZoneInformation>::zeroed();
    // SAFETY: `tzi` points to a valid `TimeZoneInformation` struct.
    let rc = unsafe { GetTimeZoneInformation(tzi.as_mut_ptr()) };
    if rc == u32::MAX {
        return 0;
    }
    // SAFETY: `GetTimeZoneInformation` initialized `tzi` when `rc != u32::MAX`.
    let tzi = unsafe { tzi.assume_init() };
    // Win32 Bias is defined as `UTC = local + bias`, so `local - UTC = -bias`.
    let bias = match rc {
        2 => tzi.bias.saturating_add(tzi.daylight_bias),
        1 => tzi.bias.saturating_add(tzi.standard_bias),
        _ => tzi.bias,
    };
    -bias
}

/// Formats the local UTC offset cleanly (e.g. `"UTC-03:00"` or `"UTC+05:30"`).
pub(crate) fn local_utc_offset_label() -> String {
    let off = local_utc_offset_minutes();
    let sign = if off >= 0 { '+' } else { '-' };
    let abs = off.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", abs / 60, abs % 60)
}

/// Howard Hinnant's exact civil-date to days-since-1970-01-01 conversion (proleptic Gregorian).
pub(crate) fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Howard Hinnant's exact days-since-1970-01-01 to `(year, month, day, weekday 0=Sun..6=Sat)`.
pub(crate) fn civil_from_days(days_since_epoch: i64) -> (i32, u8, u8, u8) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + i64::from(m <= 2)) as i32;
    // 1970-01-01 was Thursday (weekday = 4)
    let wd = (days_since_epoch + 4).rem_euclid(7) as u8;
    (year, m, d, wd)
}

/// Converts a Unix timestamp in milliseconds to local `(year, month, day, hour)` using `offset_min`.
pub(crate) fn unix_ms_to_local_ymdh(unix_ms: u64, offset_min: i32) -> (i32, u8, u8, u8) {
    let secs = (unix_ms / 1000) as i64 + (offset_min as i64) * 60;
    let days = secs.div_euclid(86_400);
    let rem_secs = secs.rem_euclid(86_400);
    let hour = (rem_secs / 3600) as u8;
    let (y, m, d, _) = civil_from_days(days);
    (y, m, d, hour)
}

/// Maps the local Windows timezone to an IANA timezone ID (falling back to `Etc/GMT±N` or `"UTC"`).
pub(crate) fn local_timezone_id() -> String {
    let mut tzi = std::mem::MaybeUninit::<TimeZoneInformation>::zeroed();
    // SAFETY: `tzi` points to a valid `TimeZoneInformation` struct sized for Win32 `GetTimeZoneInformation`.
    let rc = unsafe { GetTimeZoneInformation(tzi.as_mut_ptr()) };
    if rc == u32::MAX {
        return "UTC".to_string();
    }
    // SAFETY: `GetTimeZoneInformation` initialized `tzi` when `rc != TIME_ZONE_ID_INVALID (0xFFFF_FFFF)`.
    let tzi = unsafe { tzi.assume_init() };
    let nul = tzi.standard_name.iter().position(|&c| c == 0).unwrap_or(tzi.standard_name.len());
    let std_name = String::from_utf16_lossy(&tzi.standard_name[..nul]);
    let mapped = match std_name.trim() {
        "E. South America Standard Time" | "Hora oficial do Brasil" => Some("America/Sao_Paulo"),
        "Argentina Standard Time" => Some("America/Buenos_Aires"),
        "Eastern Standard Time" => Some("America/New_York"),
        "Central Standard Time" => Some("America/Chicago"),
        "Mountain Standard Time" => Some("America/Denver"),
        "Pacific Standard Time" => Some("America/Los_Angeles"),
        "GMT Standard Time" | "UTC" => Some("Europe/London"),
        "W. Europe Standard Time" => Some("Europe/Berlin"),
        "Romance Standard Time" => Some("Europe/Paris"),
        "Central European Standard Time" => Some("Europe/Warsaw"),
        "India Standard Time" => Some("Asia/Kolkata"),
        "China Standard Time" => Some("Asia/Shanghai"),
        "Singapore Standard Time" | "Malay Peninsula Standard Time" => Some("Asia/Singapore"),
        "Tokyo Standard Time" => Some("Asia/Tokyo"),
        "AUS Eastern Standard Time" => Some("Australia/Sydney"),
        _ => None,
    };
    if let Some(iana) = mapped {
        return iana.to_string();
    }
    let total_bias_min = match rc {
        2 => tzi.bias.saturating_add(tzi.daylight_bias),
        1 => tzi.bias.saturating_add(tzi.standard_bias),
        _ => tzi.bias,
    };
    if total_bias_min == 0 {
        return "UTC".to_string();
    }
    if total_bias_min % 60 == 0 {
        let hrs = total_bias_min / 60;
        if (-14..=12).contains(&hrs) {
            // Note: IANA Etc/GMT uses POSIX sign convention (UTC-3 == Etc/GMT+3, UTC+2 == Etc/GMT-2).
            return if hrs > 0 {
                format!("Etc/GMT+{hrs}")
            } else {
                format!("Etc/GMT{hrs}")
            };
        }
    }
    "UTC".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_and_url_encode() {
        assert_eq!(hex_lower(&[0x00, 0x0a, 0xfe, 0xff]), "000afeff");
        assert_eq!(hex_upper(&[0x00, 0x0a, 0xfe, 0xff]), "000AFEFF");
        assert_eq!(url_encode_component("aB0-_.~"), "aB0-_.~");
        assert_eq!(url_encode_component("a b/c+d=e"), "a%20b%2Fc%2Bd%3De");
    }

    #[test]
    fn test_base64_roundtrip_and_strict_padding() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(base64_decode("Zg==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        assert!(base64_decode("aGVs====").is_err());
        assert!(base64_decode("aG=s").is_err());
        assert!(base64_decode("aGVsbG8=aGVs").is_err());
    }

    #[test]
    fn test_crypto_helpers_and_timezone() {
        assert_eq!(hex_lower(&md5_16(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        let mac = hmac_sha256(b"key", b"The quick brown fox jumps over the lazy dog");
        assert_eq!(
            hex_lower(&mac),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        let rnd: [u8; 16] = csprng_array().unwrap();
        assert_ne!(rnd, [0u8; 16]);
        let tz = local_timezone_id();
        assert!(!tz.is_empty());

        // Civil calendar roundtrip & leap year verification
        let d_epoch = days_from_civil(1970, 1, 1);
        assert_eq!(d_epoch, 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1, 4)); // Thursday
        let leap = days_from_civil(2024, 2, 29);
        assert_eq!(civil_from_days(leap), (2024, 2, 29, 4));
        assert_eq!(civil_from_days(leap + 1), (2024, 3, 1, 5));
        let (yy, mm, dd, hh) = unix_ms_to_local_ymdh(1_704_067_200_000, -180); // 2024-01-01 00:00 UTC -> 2023-12-31 21:00 UTC-3
        assert_eq!((yy, mm, dd, hh), (2023, 12, 31, 21));
    }
}
