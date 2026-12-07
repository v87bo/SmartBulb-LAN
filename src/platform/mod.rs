//! OS abstraction boundary isolating Windows-specific FFI (`crypt32`, `iphlpapi`,
//! `kernel32`, Win32 IPC) from portable core logic so `SmartBulbLAN-CLI` builds
//! cleanly on Linux/macOS with zero extra crates.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as imp;

use crate::util::LocalDateTime;
use std::net::Ipv4Addr;
use std::path::Path;

/// Atomically replaces `dst` with `src` (using `MoveFileExW` on Windows or POSIX `rename` on Unix).
pub(crate) fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    imp::atomic_replace_file(src, dst)
}

/// Applies strict owner-only permissions (`0600`) on Unix; no-op on Windows (where DPAPI protects secrets).
pub(crate) fn set_private_file_permissions(path: &Path) {
    imp::set_private_file_permissions(path)
}

/// Returns `true` when OS-native DPAPI key sealing is available (`true` on Windows, `false` on Unix).
pub(crate) fn dpapi_available() -> bool {
    imp::dpapi_available()
}

/// Seals raw bytes under the OS user credential store (Windows DPAPI CurrentUser + optional entropy).
pub(crate) fn dpapi_protect_bytes(plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    imp::dpapi_protect_bytes(plain, entropy)
}

/// Unseals raw bytes previously sealed by [`dpapi_protect_bytes`].
pub(crate) fn dpapi_unprotect_bytes(cipher: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
    imp::dpapi_unprotect_bytes(cipher, entropy)
}

/// Enumerates active local IPv4 interface addresses for LAN subnet discovery.
pub(crate) fn enumerate_local_ipv4_adapters() -> Vec<Ipv4Addr> {
    imp::enumerate_local_ipv4_adapters()
}

/// Reads the OS IPv4 ARP neighbor cache as `(ip, "AA:BB:CC:DD:EE:FF")` pairs.
pub(crate) fn enumerate_arp_table() -> Vec<(Ipv4Addr, String)> {
    imp::enumerate_arp_table()
}

/// Resolves the Layer-2 hardware MAC address for a local IPv4 host (Windows `SendARP` / Unix ARP table).
pub(crate) fn lookup_arp_mac_for_ip(ip: Ipv4Addr) -> Option<String> {
    imp::lookup_arp_mac_for_ip(ip)
}

/// Reads the current local wall-clock date/time without external date crates.
pub(crate) fn local_date_time_now() -> LocalDateTime {
    imp::local_date_time_now()
}

/// Returns the local UTC offset in minutes (e.g. `-180` for `UTC-03:00`).
pub(crate) fn local_utc_offset_minutes() -> i32 {
    imp::local_utc_offset_minutes()
}

/// Resolves the local IANA timezone ID (or `Etc/GMT±N` / `"UTC"`).
pub(crate) fn local_timezone_id() -> String {
    imp::local_timezone_id()
}

/// Notifies a running native GUI instance that config or bulb state changed (no-op on headless Unix).
pub fn notify_running_gui_sync(refresh_state: bool) {
    imp::notify_running_gui_sync(refresh_state)
}

/// Returns `true` ONLY when the current process is attached to an interactive physical human
/// terminal/console (returns `false` for redirected pipes like `echo y | ...` or non-TTY AI shells).
pub fn is_interactive_human_tty() -> bool {
    imp::is_interactive_human_tty()
}

/// Reads a single trimmed line directly from the OS physical controlling terminal (`CONIN$` on
/// Windows, `/dev/tty` on Unix). Refuses non-TTY / piped stdin.
pub fn read_physical_tty_line() -> Result<String, String> {
    imp::read_physical_tty_line()
}

/// Sends a passive, non-authorizing AI access request signal (`WM_APP_AI_REQUEST` on Windows)
/// to an already-running GUI window so the human can review terms & approve via 2FA.
/// Returns `true` if a running GUI window received the notification.
pub fn notify_running_gui_ai_request(suggested_tier: u8, suggested_ttl_secs: u32) -> bool {
    imp::notify_running_gui_ai_request(suggested_tier, suggested_ttl_secs)
}
