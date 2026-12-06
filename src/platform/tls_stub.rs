//! Non-Windows TLS stream stub (zero extra crates).
//!
//! On Windows, `src/win_tls.rs` uses native `secur32.dll` (Schannel TLS 1.3/1.2).

use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum WinTlsRead {
    Data(usize),
    Timeout,
    Closed,
}

pub struct WinTlsStream;

impl WinTlsStream {
    pub fn connect(
        _host: &str,
        _port: u16,
        _connect_timeout: Duration,
        _io_timeout: Duration,
    ) -> Result<Self, String> {
        Err(
            "TLS client stream requires Windows Schannel (or future Unix rustls backend)."
                .to_string(),
        )
    }

    pub fn set_read_timeout(&self, _timeout: Duration) {}

    pub fn write_all(&mut self, _data: &[u8]) -> Result<(), String> {
        Err("TLS stream is unavailable on this OS build.".to_string())
    }

    pub fn read_chunk(&mut self, _out: &mut [u8]) -> Result<WinTlsRead, String> {
        Ok(WinTlsRead::Closed)
    }
}
