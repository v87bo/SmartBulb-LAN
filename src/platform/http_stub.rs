//! Non-Windows HTTP/WebSocket/SSE stub (zero extra crates).
//!
//! On Windows, `src/http.rs` uses native `winhttp.dll` (HTTP/2 + TLS 1.3/1.2 + WSS + SSE).
//! On Linux/macOS, LAN v3.3/3.4/3.5, AP TLS-PSK, Envelope Vault, Energy Ledger, and Home Anchor
//! work natively; optional `rustls` cloud support is reserved for future Unix releases.

#![allow(dead_code)]

pub fn last_https_rtt_ms() -> u64 {
    0
}

pub fn last_http_protocol_label() -> &'static str {
    "Unavailable (Unix build without rustls)"
}

fn has_header_ctl(s: &str) -> bool {
    s.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
}

pub(crate) fn redact_url_path(path_and_query: &str) -> String {
    let base = path_and_query.split('?').next().unwrap_or(path_and_query);
    if let Some(pos) = base.find("/token/") {
        return format!("{}/token/***", &base[..pos]);
    }
    if let Some(pos) = base.find("/tokens/") {
        return format!("{}/tokens/***", &base[..pos]);
    }
    base.to_string()
}

pub(crate) struct HttpResponse {
    pub status: u32,
    pub body: String,
}

#[derive(Debug)]
pub(crate) enum WsConnectError {
    #[allow(dead_code)]
    HttpRejected(u32),
    Network(String),
}

impl std::fmt::Display for WsConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HttpRejected(code) => write!(f, "HTTP {code} (WebSocket upgrade rejected)"),
            Self::Network(msg) => write!(f, "{msg}"),
        }
    }
}

#[derive(Debug)]
#[allow(dead_code)]
pub(crate) enum WsRecvEvent {
    Text(String),
    Timeout,
    Closed,
}

pub(crate) struct WinHttpWebSocket;

impl WinHttpWebSocket {
    pub(crate) fn connect(
        _host: &str,
        _port: u16,
        _path_and_query: &str,
        _headers: &[(&str, &str)],
        _recv_timeout_ms: i32,
    ) -> Result<Self, WsConnectError> {
        Err(WsConnectError::Network(
            "Cloud WebSocket push requires Windows WinHTTP (or future Unix rustls backend)."
                .to_string(),
        ))
    }

    pub(crate) fn send_text(&self, _text: &str) -> Result<(), String> {
        Err("Cloud WebSocket push is unavailable on this OS build.".to_string())
    }

    pub(crate) fn recv_text(&self) -> Result<WsRecvEvent, String> {
        Ok(WsRecvEvent::Closed)
    }
}

pub(crate) struct WinHttpSseStream;

impl WinHttpSseStream {
    pub(crate) fn connect(
        _host: &str,
        _port: u16,
        _path_and_query: &str,
        _extra_headers: &[(&str, &str)],
        _last_event_id: Option<&str>,
        _read_timeout_ms: i32,
    ) -> Result<Self, WsConnectError> {
        Err(WsConnectError::Network(
            "HTTPS SSE streaming requires Windows WinHTTP (or future Unix rustls backend)."
                .to_string(),
        ))
    }

    pub(crate) fn read_chunk(&self, _buf: &mut [u8]) -> Result<Option<usize>, String> {
        Ok(None)
    }
}

pub(crate) fn https_request_detailed(
    host: &str,
    method: &str,
    path_and_query: &str,
    headers: &[(&str, &str)],
    _body: &str,
) -> Result<HttpResponse, String> {
    let host = host.trim();
    if host.is_empty()
        || has_header_ctl(host)
        || has_header_ctl(method)
        || has_header_ctl(path_and_query)
    {
        return Err("Invalid HTTPS host, method, or path (control characters rejected).".to_string());
    }
    for (k, v) in headers {
        if has_header_ctl(k) || has_header_ctl(v) {
            return Err(format!(
                "Invalid HTTP header '{k}' (control characters rejected)."
            ));
        }
    }
    let _ = HttpResponse {
        status: 0,
        body: String::new(),
    };
    Err(
        "HTTPS Cloud API requests require Windows WinHTTP (use `--lan` on Linux/macOS until the optional rustls backend is enabled)."
            .to_string(),
    )
}

pub(crate) fn https_request(
    host: &str,
    method: &str,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<String, String> {
    let resp = https_request_detailed(host, method, path_and_query, headers, body)?;
    Ok(resp.body)
}
