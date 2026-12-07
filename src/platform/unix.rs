//! Unix/POSIX platform backend (Linux & macOS) — zero external crates.

use crate::util::{civil_from_days, unix_secs, LocalDateTime};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::Path;

pub(super) fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::rename(src, dst)
        .map_err(|e| format!("Atomic rename failed for {}: {e}", dst.display()))?;
    set_private_file_permissions(dst);
    Ok(())
}

pub(super) fn set_private_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub(super) fn dpapi_available() -> bool {
    false
}

pub(super) fn dpapi_protect_bytes(_plain: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err(
        "Windows DPAPI is unavailable on this OS; use passphrase-encrypted vault (`export-config --encrypted` or `SMARTBULB_VAULT_PASSPHRASE`)."
            .to_string(),
    )
}

pub(super) fn dpapi_unprotect_bytes(_cipher: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
    Err("Windows DPAPI blobs can only be decrypted on the original Windows user account.".to_string())
}

pub(super) fn enumerate_local_ipv4_adapters() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    for probe in ["192.168.1.1:80", "10.0.0.1:80", "172.16.0.1:80", "1.1.1.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(probe).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    if let IpAddr::V4(v4) = addr.ip() {
                        if !v4.is_loopback()
                            && !v4.is_unspecified()
                            && !v4.is_link_local()
                            && !out.contains(&v4)
                        {
                            out.push(v4);
                        }
                    }
                }
            }
        }
    }
    out
}

pub(super) fn enumerate_arp_table() -> Vec<(Ipv4Addr, String)> {
    let mut out = Vec::new();
    let Ok(text) = std::fs::read_to_string("/proc/net/arp") else {
        return out;
    };
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(ip) = cols[0].parse::<Ipv4Addr>() else {
            continue;
        };
        let mac = crate::config::normalize_mac(cols[3]);
        if !mac.is_empty()
            && mac != "00:00:00:00:00:00"
            && mac != "FF:FF:FF:FF:FF:FF"
            && !ip.is_loopback()
            && !ip.is_unspecified()
        {
            out.push((ip, mac));
        }
    }
    out
}

pub(super) fn lookup_arp_mac_for_ip(ip: Ipv4Addr) -> Option<String> {
    enumerate_arp_table()
        .into_iter()
        .find(|(entry_ip, _)| *entry_ip == ip)
        .map(|(_, mac)| mac)
}

pub(super) fn local_date_time_now() -> LocalDateTime {
    let secs = unix_secs() as i64 + (local_utc_offset_minutes() as i64) * 60;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day, weekday) = civil_from_days(days);
    LocalDateTime {
        year,
        month,
        day,
        hour: (rem / 3600) as u8,
        minute: ((rem % 3600) / 60) as u8,
        second: (rem % 60) as u8,
        weekday,
    }
}

pub(super) fn local_utc_offset_minutes() -> i32 {
    0
}

pub(super) fn local_timezone_id() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let clean = tz.trim().trim_start_matches(':');
        if !clean.is_empty() && clean.len() <= 64 {
            return clean.to_string();
        }
    }
    if let Ok(tz) = std::fs::read_to_string("/etc/timezone") {
        let clean = tz.trim();
        if !clean.is_empty() && clean.len() <= 64 {
            return clean.to_string();
        }
    }
    "UTC".to_string()
}

pub(super) fn notify_running_gui_sync(_refresh_state: bool) {}

extern "C" {
    fn isatty(fd: i32) -> i32;
}

pub(super) fn is_interactive_human_tty() -> bool {
    // SAFETY: POSIX `isatty` takes only an integer file descriptor and never dereferences pointers.
    unsafe { isatty(0) == 1 && isatty(1) == 1 }
}

pub(super) fn read_physical_tty_line() -> Result<String, String> {
    if !is_interactive_human_tty() {
        return Err(
            "[ERR_TTY_REQUIRED] Interactive human terminal required (piped/non-TTY input rejected)."
                .to_string(),
        );
    }
    use std::io::{BufRead, BufReader};
    let tty = std::fs::File::open("/dev/tty").map_err(|e| {
        format!("[ERR_TTY_REQUIRED] Cannot open controlling physical terminal /dev/tty: {e}")
    })?;
    let mut reader = BufReader::new(tty);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("Failed reading from /dev/tty: {e}"))?;
    Ok(line.trim().to_string())
}

pub(super) fn notify_running_gui_ai_request(_suggested_tier: u8, _suggested_ttl_secs: u32) -> bool {
    false
}
