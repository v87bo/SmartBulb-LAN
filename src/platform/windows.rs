//! Windows platform backend (`kernel32.dll`, `crypt32.dll`, `iphlpapi.dll`, Win32 IPC).

use crate::util::LocalDateTime;
use std::ffi::{c_void, OsStr};
use std::net::Ipv4Addr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use zeroize::Zeroize;

const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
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

#[repr(C)]
#[derive(Clone, Copy)]
struct MibIpAddrRow {
    dw_addr: u32,
    dw_index: u32,
    dw_mask: u32,
    dw_bcast_addr: u32,
    dw_reasm_size: u32,
    unused1: u16,
    w_type: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibIpNetRow {
    dw_index: u32,
    dw_phys_addr_len: u32,
    b_phys_addr: [u8; 8],
    dw_addr: u32,
    dw_type: u32,
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn MoveFileExW(lpExistingFileName: *const u16, lpNewFileName: *const u16, dwFlags: u32) -> i32;
    fn LocalFree(hMem: *mut c_void) -> *mut c_void;
    fn GetTimeZoneInformation(lpTimeZoneInformation: *mut TimeZoneInformation) -> u32;
    fn GetLocalTime(lpSystemTime: *mut WinSystemTime);
}

#[link(name = "crypt32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn CryptProtectData(
        pDataIn: *const DataBlob,
        szDataDescr: *const u16,
        pOptionalEntropy: *const DataBlob,
        pvReserved: *mut c_void,
        pPromptStruct: *mut c_void,
        dwFlags: u32,
        pDataOut: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        pDataIn: *const DataBlob,
        ppszDataDescr: *mut *mut u16,
        pOptionalEntropy: *const DataBlob,
        pvReserved: *mut c_void,
        pPromptStruct: *mut c_void,
        dwFlags: u32,
        pDataOut: *mut DataBlob,
    ) -> i32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn GetIpAddrTable(p_ip_addr_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
    fn GetIpNetTable(p_ip_net_table: *mut u8, pdw_size: *mut u32, b_order: i32) -> u32;
    fn SendARP(dest_ip: u32, src_ip: u32, p_mac_addr: *mut [u8; 8], phy_addr_len: *mut u32) -> u32;
}

fn os_str_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub(super) fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    let src_w = os_str_wide(src.as_os_str());
    let dst_w = os_str_wide(dst.as_os_str());
    let mut moved = 0i32;
    for attempt in 0..5 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20 * attempt));
        }
        // SAFETY: Both `src_w` and `dst_w` are NUL-terminated UTF-16 path buffers.
        moved = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if moved != 0 {
            break;
        }
    }
    if moved == 0 {
        return Err(format!(
            "Atomic replace (MoveFileExW) failed for {} after 5 retries.",
            dst.display()
        ));
    }
    Ok(())
}

pub(super) fn set_private_file_permissions(_path: &Path) {}

pub(super) fn dpapi_available() -> bool {
    true
}

pub(super) fn dpapi_protect_bytes(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    let mut in_bytes = plain.to_vec();
    let mut ent_bytes = entropy.to_vec();
    let in_blob = DataBlob {
        cb_data: in_bytes.len() as u32,
        pb_data: in_bytes.as_mut_ptr(),
    };
    let ent_blob = DataBlob {
        cb_data: ent_bytes.len() as u32,
        pb_data: ent_bytes.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };
    // SAFETY: `in_blob` and `ent_blob` point to valid initialized buffers for the duration of the call.
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            if ent_bytes.is_empty() { ptr::null() } else { &ent_blob },
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    in_bytes.zeroize();
    ent_bytes.zeroize();
    if ok == 0 || out_blob.pb_data.is_null() || out_blob.cb_data == 0 {
        if !out_blob.pb_data.is_null() {
            // SAFETY: Buffer allocated by `CryptProtectData` must be released with `LocalFree`.
            unsafe {
                LocalFree(out_blob.pb_data as *mut c_void);
            }
        }
        return Err(
            "Windows DPAPI CryptProtectData failed; refusing to write plaintext secret to disk."
                .to_string(),
        );
    }
    // SAFETY: `out_blob.pb_data` is valid for `out_blob.cb_data` bytes until `LocalFree`.
    let ct = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize);
        let copy = slice.to_vec();
        LocalFree(out_blob.pb_data as *mut c_void);
        copy
    };
    Ok(ct)
}

pub(super) fn dpapi_unprotect_bytes(cipher: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    if cipher.is_empty() {
        return Err("Empty DPAPI ciphertext".to_string());
    }
    let mut ct = cipher.to_vec();
    let mut ent_bytes = entropy.to_vec();
    let in_blob = DataBlob {
        cb_data: ct.len() as u32,
        pb_data: ct.as_mut_ptr(),
    };
    let ent_blob = DataBlob {
        cb_data: ent_bytes.len() as u32,
        pb_data: ent_bytes.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };
    // SAFETY: `in_blob` and `ent_blob` point to valid initialized buffers for the duration of the call.
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            if ent_bytes.is_empty() { ptr::null() } else { &ent_blob },
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    ct.zeroize();
    ent_bytes.zeroize();
    if ok == 0 || out_blob.pb_data.is_null() {
        if !out_blob.pb_data.is_null() {
            // SAFETY: Buffer allocated by `CryptUnprotectData` must be released with `LocalFree`.
            unsafe {
                LocalFree(out_blob.pb_data as *mut c_void);
            }
        }
        return Err("Windows DPAPI CryptUnprotectData failed".to_string());
    }
    // SAFETY: `out_blob.pb_data` is valid for `out_blob.cb_data` bytes; zeroized before `LocalFree`.
    let plain = unsafe {
        let slice = std::slice::from_raw_parts_mut(out_blob.pb_data, out_blob.cb_data as usize);
        let copy = slice.to_vec();
        slice.zeroize();
        LocalFree(out_blob.pb_data as *mut c_void);
        copy
    };
    Ok(plain)
}

pub(super) fn enumerate_local_ipv4_adapters() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut size: u32 = 0;
    // SAFETY: First call queries required buffer size; second call fills `buf` of exact `size`,
    // and row reads are bounded by `max_rows = (buf.len() - 4) / size_of::<MibIpAddrRow>()`.
    unsafe {
        let _ = GetIpAddrTable(ptr::null_mut(), &mut size, 0);
        if !(4..=1024 * 1024).contains(&size) {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if GetIpAddrTable(buf.as_mut_ptr(), &mut size, 0) != 0 {
            return out;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_sz = std::mem::size_of::<MibIpAddrRow>();
        let max_rows = (buf.len().saturating_sub(4)) / row_sz;
        for i in 0..count.min(max_rows) {
            let row = ptr::read_unaligned(buf.as_ptr().add(4 + i * row_sz) as *const MibIpAddrRow);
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

pub(super) fn enumerate_arp_table() -> Vec<(Ipv4Addr, String)> {
    let mut out = Vec::new();
    let mut size: u32 = 0;
    // SAFETY: Buffer size queried first, capped at 4 MiB, and every unaligned row read is bounds-checked.
    unsafe {
        let _ = GetIpNetTable(ptr::null_mut(), &mut size, 0);
        if !(4..=4 * 1024 * 1024).contains(&size) {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if GetIpNetTable(buf.as_mut_ptr(), &mut size, 0) != 0 {
            return out;
        }
        let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_sz = std::mem::size_of::<MibIpNetRow>();
        let max_rows = (buf.len().saturating_sub(4)) / row_sz;
        for i in 0..count.min(max_rows) {
            let row = ptr::read_unaligned(buf.as_ptr().add(4 + i * row_sz) as *const MibIpNetRow);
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

pub(super) fn lookup_arp_mac_for_ip(ip: Ipv4Addr) -> Option<String> {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return None;
    }
    let dest = u32::from_ne_bytes(ip.octets());
    let mut mac_buf = [0u8; 8];
    let mut len: u32 = 6;
    // SAFETY: `mac_buf` is an 8-byte aligned stack buffer and `len` starts at 6 (<= 8).
    let rc = unsafe { SendARP(dest, 0, &mut mac_buf as *mut [u8; 8], &mut len) };
    if rc == 0 && len == 6 && mac_buf[0..6] != [0; 6] && mac_buf[0..6] != [0xFF; 6] {
        Some(format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            mac_buf[0], mac_buf[1], mac_buf[2], mac_buf[3], mac_buf[4], mac_buf[5]
        ))
    } else {
        None
    }
}

pub(super) fn local_date_time_now() -> LocalDateTime {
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

pub(super) fn local_utc_offset_minutes() -> i32 {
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

pub(super) fn local_timezone_id() -> String {
    let mut tzi = std::mem::MaybeUninit::<TimeZoneInformation>::zeroed();
    // SAFETY: `tzi` points to a valid `TimeZoneInformation` struct sized for Win32 `GetTimeZoneInformation`.
    let rc = unsafe { GetTimeZoneInformation(tzi.as_mut_ptr()) };
    if rc == u32::MAX {
        return "UTC".to_string();
    }
    // SAFETY: `GetTimeZoneInformation` initialized `tzi` when `rc != TIME_ZONE_ID_INVALID (0xFFFF_FFFF)`.
    let tzi = unsafe { tzi.assume_init() };
    let nul = tzi
        .standard_name
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(tzi.standard_name.len());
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

pub(super) fn notify_running_gui_sync(refresh_state: bool) {
    crate::win32_ui::notify_running_gui_sync(refresh_state);
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn GetStdHandle(n_std_handle: u32) -> *mut c_void;
    fn GetConsoleMode(h_console_handle: *mut c_void, lp_mode: *mut u32) -> i32;
}

const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;

pub(super) fn is_interactive_human_tty() -> bool {
    // SAFETY: `GetStdHandle` + `GetConsoleMode` succeed ONLY when attached to a real Windows
    // Console (returns 0 on redirected pipes like `echo y | ...` or non-interactive subprocesses).
    unsafe {
        let h_in = GetStdHandle(STD_INPUT_HANDLE);
        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if h_in.is_null()
            || h_in == (-1isize) as *mut c_void
            || h_out.is_null()
            || h_out == (-1isize) as *mut c_void
        {
            return false;
        }
        let mut mode_in: u32 = 0;
        let mut mode_out: u32 = 0;
        GetConsoleMode(h_in, &mut mode_in) != 0 && GetConsoleMode(h_out, &mut mode_out) != 0
    }
}

pub(super) fn read_physical_tty_line() -> Result<String, String> {
    if !is_interactive_human_tty() {
        return Err(
            "[ERR_TTY_REQUIRED] Interactive human console required (piped/non-TTY input rejected)."
                .to_string(),
        );
    }
    use std::io::{BufRead, BufReader};
    let conin = std::fs::OpenOptions::new()
        .read(true)
        .open("CONIN$")
        .map_err(|e| format!("[ERR_TTY_REQUIRED] Cannot open physical Windows console CONIN$: {e}"))?;
    let mut reader = BufReader::new(conin);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("Failed reading from CONIN$: {e}"))?;
    Ok(line.trim().to_string())
}

pub(super) fn notify_running_gui_ai_request(suggested_tier: u8, suggested_ttl_secs: u32) -> bool {
    crate::win32_ui::notify_running_gui_ai_request(suggested_tier, suggested_ttl_secs)
}
