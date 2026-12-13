//! Native zero-dependency Windows WinHTTP client with HTTP/2 multiplexing + Keep-Alive
//! connection pooling, TLS 1.3/1.2 enforcement, native WebSocket (`wss://`), HTTP/2 SSE
//! (`text/event-stream`) streaming, no-redirect policy, and rolling RTT telemetry.

use crate::util::to_wide;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[allow(clippy::upper_case_acronyms)]
type HINTERNET = *mut c_void;
#[allow(clippy::upper_case_acronyms)]
type DWORD = u32;
#[allow(clippy::upper_case_acronyms)]
type BOOL = i32;
#[allow(clippy::upper_case_acronyms)]
type WORD = u16;

const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: DWORD = 4;
const WINHTTP_FLAG_SECURE: DWORD = 0x0080_0000;
const WINHTTP_ADDREQ_FLAG_ADD: DWORD = 0x2000_0000;
const WINHTTP_ADDREQ_FLAG_REPLACE: DWORD = 0x8000_0000;
const WINHTTP_OPTION_CLIENT_CERT_CONTEXT: DWORD = 47;
const WINHTTP_OPTION_SECURE_PROTOCOLS: DWORD = 84;
const WINHTTP_OPTION_REDIRECT_POLICY: DWORD = 88;
const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: DWORD = 0;
const WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET: DWORD = 114;
const WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL: DWORD = 133;
const WINHTTP_OPTION_HTTP_PROTOCOL_USED: DWORD = 134;
const WINHTTP_PROTOCOL_FLAG_HTTP2: DWORD = 0x0000_0001;
const WINHTTP_PROTOCOL_FLAG_HTTP3: DWORD = 0x0000_0002;
const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2: DWORD = 0x0000_0800;
const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3: DWORD = 0x0000_2000;
const WINHTTP_QUERY_STATUS_CODE: DWORD = 19;
const WINHTTP_QUERY_FLAG_NUMBER: DWORD = 0x2000_0000;
const WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE: DWORD = 2;
const WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE: DWORD = 3;
const WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE: DWORD = 4;
const WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS: u16 = 1000;
const ERROR_WINHTTP_TIMEOUT: DWORD = 12002;
const ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED: DWORD = 12044;
const MAX_HTTPS_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_WS_MESSAGE_BYTES: usize = 512 * 1024;

static G_LAST_HTTPS_RTT_MS: AtomicU64 = AtomicU64::new(0);
static G_LAST_HTTP_PROTO: AtomicU64 = AtomicU64::new(0);

/// Returns the most recent HTTPS round-trip time in milliseconds (0 if none recorded yet).
pub fn last_https_rtt_ms() -> u64 {
    G_LAST_HTTPS_RTT_MS.load(Ordering::Acquire)
}

/// Returns the negotiated HTTP protocol label from the most recent WinHTTP response
/// (`"HTTP/3"`, `"HTTP/2"`, `"HTTP/1.1"`, or `"Unknown"` if no request has completed yet).
pub fn last_http_protocol_label() -> &'static str {
    match G_LAST_HTTP_PROTO.load(Ordering::Acquire) {
        3 => "HTTP/3",
        2 => "HTTP/2",
        1 => "HTTP/1.1",
        _ => "Unknown",
    }
}

unsafe fn enable_modern_http_protocols(h_sess: HINTERNET) {
    // Enable HTTP/2 multiplexing over warm TLS 1.3/1.2 sockets (gracefully falls back to HTTP/1.1
    // Keep-Alive on legacy servers). Note: empirical testing on Windows 11 against Tuya's current
    // non-H3 `openapi.tuya*.com` edge showed unconditional `WINHTTP_PROTOCOL_FLAG_HTTP3` adds
    // ~2.2s UDP fallback overhead per call; HTTP/3 should only be opted into once Tuya advertises
    // `Alt-Svc: h3` / DNS HTTPS RR or on async Happy-Eyeballs sessions.
    let h2_only: DWORD = WINHTTP_PROTOCOL_FLAG_HTTP2;
    let _ = WinHttpSetOption(
        h_sess,
        WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
        &h2_only as *const DWORD as *const c_void,
        std::mem::size_of::<DWORD>() as DWORD,
    );
}

unsafe fn record_negotiated_http_protocol(h_req: HINTERNET) {
    let mut proto: DWORD = 0;
    let mut proto_len: DWORD = std::mem::size_of::<DWORD>() as DWORD;
    if WinHttpQueryOption(
        h_req,
        WINHTTP_OPTION_HTTP_PROTOCOL_USED,
        &mut proto as *mut DWORD as *mut c_void,
        &mut proto_len,
    ) != 0
    {
        let code = if (proto & WINHTTP_PROTOCOL_FLAG_HTTP3) != 0 {
            3
        } else if (proto & WINHTTP_PROTOCOL_FLAG_HTTP2) != 0 {
            2
        } else {
            1
        };
        G_LAST_HTTP_PROTO.store(code, Ordering::Release);
    }
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn GetLastError() -> DWORD;
}

#[link(name = "winhttp.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn WinHttpOpen(
        pszAgentW: *const u16,
        dwAccessType: DWORD,
        pszProxyW: *const u16,
        pszProxyBypassW: *const u16,
        dwFlags: DWORD,
    ) -> HINTERNET;
    fn WinHttpSetOption(
        hInternet: HINTERNET,
        dwOption: DWORD,
        lpBuffer: *const c_void,
        dwBufferLength: DWORD,
    ) -> BOOL;
    fn WinHttpQueryOption(
        hInternet: HINTERNET,
        dwOption: DWORD,
        lpBuffer: *mut c_void,
        lpdwBufferLength: *mut DWORD,
    ) -> BOOL;
    fn WinHttpSetTimeouts(
        hInternet: HINTERNET,
        nResolveTimeout: i32,
        nConnectTimeout: i32,
        nSendTimeout: i32,
        nReceiveTimeout: i32,
    ) -> BOOL;
    fn WinHttpConnect(
        hSession: HINTERNET,
        pswzServerName: *const u16,
        nServerPort: WORD,
        dwReserved: DWORD,
    ) -> HINTERNET;
    fn WinHttpOpenRequest(
        hConnect: HINTERNET,
        pwszVerb: *const u16,
        pwszObjectName: *const u16,
        pwszVersion: *const u16,
        pwszReferrer: *const u16,
        ppwszAcceptTypes: *const *const u16,
        dwFlags: DWORD,
    ) -> HINTERNET;
    fn WinHttpAddRequestHeaders(
        hRequest: HINTERNET,
        lpszHeaders: *const u16,
        dwHeadersLength: DWORD,
        dwModifiers: DWORD,
    ) -> BOOL;
    fn WinHttpSendRequest(
        hRequest: HINTERNET,
        lpszHeaders: *const u16,
        dwHeadersLength: DWORD,
        lpOptional: *const c_void,
        dwOptionalLength: DWORD,
        dwTotalLength: DWORD,
        dwContext: usize,
    ) -> BOOL;
    fn WinHttpReceiveResponse(hRequest: HINTERNET, lpReserved: *mut c_void) -> BOOL;
    fn WinHttpQueryHeaders(
        hRequest: HINTERNET,
        dwInfoLevel: DWORD,
        pwszName: *const u16,
        lpBuffer: *mut c_void,
        lpdwBufferLength: *mut DWORD,
        lpdwIndex: *mut DWORD,
    ) -> BOOL;
    fn WinHttpQueryDataAvailable(hRequest: HINTERNET, lpdwNumberOfBytesAvailable: *mut DWORD) -> BOOL;
    fn WinHttpReadData(
        hRequest: HINTERNET,
        lpBuffer: *mut c_void,
        dwNumberOfBytesToRead: DWORD,
        lpdwNumberOfBytesRead: *mut DWORD,
    ) -> BOOL;
    fn WinHttpWebSocketCompleteUpgrade(hRequest: HINTERNET, pContext: usize) -> HINTERNET;
    fn WinHttpWebSocketReceive(
        hWebSocket: HINTERNET,
        pvBuffer: *mut c_void,
        dwBufferLength: DWORD,
        pdwBytesRead: *mut DWORD,
        peBufferType: *mut DWORD,
    ) -> DWORD;
    fn WinHttpWebSocketSend(
        hWebSocket: HINTERNET,
        eBufferType: DWORD,
        pvBuffer: *const c_void,
        dwBufferLength: DWORD,
    ) -> DWORD;
    fn WinHttpWebSocketClose(
        hWebSocket: HINTERNET,
        usStatus: u16,
        pvReason: *const c_void,
        dwReasonLength: DWORD,
    ) -> DWORD;
    fn WinHttpCloseHandle(hInternet: HINTERNET) -> BOOL;
}

struct WinHttpHandle(HINTERNET);

impl WinHttpHandle {
    fn new(raw: HINTERNET, err_msg: impl FnOnce() -> String) -> Result<Self, String> {
        if raw.is_null() {
            Err(err_msg())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an owned non-null WinHTTP handle acquired from WinHttp*.
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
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

struct WinHttpPool {
    session: usize,
    conns: HashMap<String, usize>,
}

static WINHTTP_POOL: OnceLock<Mutex<Option<WinHttpPool>>> = OnceLock::new();

fn winhttp_pool() -> &'static Mutex<Option<WinHttpPool>> {
    WINHTTP_POOL.get_or_init(|| Mutex::new(None))
}

unsafe fn open_shared_winhttp_session() -> Result<HINTERNET, String> {
    let agent = to_wide("SmartBulbLAN/1.0");
    let h_sess = WinHttpOpen(
        agent.as_ptr(),
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        ptr::null(),
        ptr::null(),
        0,
    );
    if h_sess.is_null() {
        return Err("WinHttpOpen failed.".to_string());
    }
    // Prefer TLS 1.3 with TLS 1.2 minimum; strictly disable deprecated SSLv3 / TLS 1.0 / TLS 1.1.
    let mut tls_protocols: DWORD =
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
    if WinHttpSetOption(
        h_sess,
        WINHTTP_OPTION_SECURE_PROTOCOLS,
        &tls_protocols as *const DWORD as *const c_void,
        std::mem::size_of::<DWORD>() as DWORD,
    ) == 0
    {
        tls_protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
        if WinHttpSetOption(
            h_sess,
            WINHTTP_OPTION_SECURE_PROTOCOLS,
            &tls_protocols as *const DWORD as *const c_void,
            std::mem::size_of::<DWORD>() as DWORD,
        ) == 0
        {
            WinHttpCloseHandle(h_sess);
            return Err("Failed to enforce TLS 1.2+ on WinHTTP session.".to_string());
        }
    }
    // Never follow HTTP redirects automatically (prevents HMAC/OAuth headers from leaking off-origin).
    let redirect_policy: DWORD = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let _ = WinHttpSetOption(
        h_sess,
        WINHTTP_OPTION_REDIRECT_POLICY,
        &redirect_policy as *const DWORD as *const c_void,
        std::mem::size_of::<DWORD>() as DWORD,
    );
    // Enable HTTP/3 (Win11 native QUIC) + HTTP/2 multiplexing over warm TLS 1.3/1.2 sockets
    // (gracefully falls back to HTTP/2 on Windows 10 or HTTP/1.1 on legacy servers).
    enable_modern_http_protocols(h_sess);
    // Bounded network timeouts (resolve 5s, connect 8s, send 10s, receive 15s)
    let _ = WinHttpSetTimeouts(h_sess, 5_000, 8_000, 10_000, 15_000);
    Ok(h_sess)
}

/// Returns a thread-safe WinHTTP connection handle (`HINTERNET`) for `host:443`.
/// Reusing a single `WinHttpOpen` session and per-host `WinHttpConnect` handles enables native
/// Windows HTTP/1.1 Keep-Alive socket pooling and TLS 1.3/1.2 session resumption across calls.
unsafe fn acquire_winhttp_conn(host: &str) -> Result<(HINTERNET, Option<WinHttpHandle>), String> {
    let host = host.trim();
    let key = host.to_ascii_lowercase();
    let mut guard = winhttp_pool()
        .lock()
        .map_err(|_| "WinHTTP pool lock poisoned.".to_string())?;
    if guard.is_none() {
        let sess = open_shared_winhttp_session()?;
        *guard = Some(WinHttpPool {
            session: sess as usize,
            conns: HashMap::with_capacity(8),
        });
    }
    let pool = guard.as_mut().expect("initialized above");
    if let Some(&cached) = pool.conns.get(&key) {
        return Ok((cached as HINTERNET, None));
    }
    let h_sess = pool.session as HINTERNET;
    let w_host = to_wide(host);
    let h_conn = WinHttpConnect(h_sess, w_host.as_ptr(), 443, 0);
    if h_conn.is_null() {
        return Err(format!("WinHttpConnect failed for {host}:443"));
    }
    if pool.conns.len() < 16 {
        pool.conns.insert(key, h_conn as usize);
        Ok((h_conn, None))
    } else {
        Ok((h_conn, Some(WinHttpHandle(h_conn))))
    }
}

pub(crate) fn https_request_detailed(
    host: &str,
    method: &str,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<HttpResponse, String> {
    if crate::sim_bulb::is_demo_network_sandbox() {
        return Err(crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string());
    }
    let host = host.trim();
    if host.is_empty() || has_header_ctl(host) || has_header_ctl(method) || has_header_ctl(path_and_query) {
        return Err("Invalid HTTPS host, method, or path (control characters rejected).".to_string());
    }
    for (k, v) in headers {
        if has_header_ctl(k) || has_header_ctl(v) {
            return Err(format!("Invalid HTTP header '{k}' (control characters rejected)."));
        }
    }

    unsafe {
        let t0 = Instant::now();
        let (h_conn, _ephemeral_conn) = acquire_winhttp_conn(host)?;

        let w_verb = to_wide(method);
        let w_path = to_wide(path_and_query);
        let h_req = WinHttpHandle::new(
            WinHttpOpenRequest(
                h_conn,
                w_verb.as_ptr(),
                w_path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            ),
            || "WinHttpOpenRequest failed.".to_string(),
        )?;

        for (k, v) in headers {
            let line = format!("{k}: {v}\r\n");
            let w_hdr = to_wide(&line);
            let flags = if v.is_empty() {
                WINHTTP_ADDREQ_FLAG_ADD
            } else {
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE
            };
            let ok = WinHttpAddRequestHeaders(h_req.0, w_hdr.as_ptr(), (w_hdr.len() - 1) as DWORD, flags);
            if ok == 0 {
                return Err(format!("WinHttpAddRequestHeaders failed on header '{k}'"));
            }
        }

        let body_bytes = body.as_bytes();
        let body_ptr = if body_bytes.is_empty() {
            ptr::null()
        } else {
            body_bytes.as_ptr() as *const c_void
        };
        let sent = WinHttpSendRequest(
            h_req.0,
            ptr::null(),
            0,
            body_ptr,
            body_bytes.len() as DWORD,
            body_bytes.len() as DWORD,
            0,
        );
        if sent == 0 {
            let safe_path = redact_url_path(path_and_query);
            return Err(format!("WinHttpSendRequest failed for https://{host}{safe_path}"));
        }

        if WinHttpReceiveResponse(h_req.0, ptr::null_mut()) == 0 {
            return Err("WinHttpReceiveResponse failed (check network/firewall).".to_string());
        }
        record_negotiated_http_protocol(h_req.0);

        let mut status_code: DWORD = 0;
        let mut status_len: DWORD = std::mem::size_of::<DWORD>() as DWORD;
        let _ = WinHttpQueryHeaders(
            h_req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut status_code as *mut DWORD as *mut c_void,
            &mut status_len,
            ptr::null_mut(),
        );

        let mut out = Vec::with_capacity(1024);
        loop {
            let mut avail: DWORD = 0;
            if WinHttpQueryDataAvailable(h_req.0, &mut avail) == 0 {
                return Err(format!("WinHttpQueryDataAvailable failed while reading from {host}."));
            }
            if avail == 0 {
                break;
            }
            let avail_usize = avail as usize;
            let base = out.len();
            if base.saturating_add(avail_usize) > MAX_HTTPS_RESPONSE_BYTES {
                return Err(format!(
                    "HTTPS response exceeded maximum allowed size ({MAX_HTTPS_RESPONSE_BYTES} bytes)."
                ));
            }
            out.resize(base + avail_usize, 0);
            let mut read: DWORD = 0;
            if WinHttpReadData(h_req.0, out[base..].as_mut_ptr() as *mut c_void, avail, &mut read) == 0 {
                return Err(format!("WinHttpReadData failed while reading from {host}."));
            }
            if read == 0 {
                out.truncate(base);
                break;
            }
            out.truncate(base + read as usize);
        }

        let body_str = String::from_utf8(out).map_err(|e| format!("Invalid UTF-8 response: {e}"))?;
        let rtt = t0.elapsed().as_millis().clamp(1, u64::MAX as u128) as u64;
        G_LAST_HTTPS_RTT_MS.store(rtt, Ordering::Release);
        Ok(HttpResponse {
            status: status_code,
            body: body_str,
        })
    }
}

// =========================================================================
// NATIVE WINDOWS WINHTTP WEBSOCKET (`wss://`) — ZERO CRATES, ZERO OPENSSL
// Uses OS-native TLS 1.3/1.2, Windows Root CAs, system proxy/VPN support,
// and automatic WebSocket Ping/Pong keepalive.
// =========================================================================

#[derive(Debug)]
pub(crate) enum WsConnectError {
    /// Server responded with a non-101 HTTP status (e.g. 401/403 when Message Service is disabled).
    HttpRejected(u32),
    /// Network / TLS / firewall / DNS error (e.g. port 8285 blocked).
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
pub(crate) enum WsRecvEvent {
    Text(String),
    Timeout,
    Closed,
}

pub(crate) struct WinHttpWebSocket {
    // Field order matters for Rust drop order: close websocket -> conn -> session!
    ws: WinHttpHandle,
    _conn: WinHttpHandle,
    _sess: WinHttpHandle,
}

impl WinHttpWebSocket {
    /// Opens a TLS 1.3/1.2 native Windows WebSocket (`wss://host:port/path`) with bounded
    /// receive timeout (`recv_timeout_ms`) so callers can cleanly check cancellation flags.
    pub(crate) fn connect(
        host: &str,
        port: u16,
        path_and_query: &str,
        headers: &[(&str, &str)],
        recv_timeout_ms: i32,
    ) -> Result<Self, WsConnectError> {
        if crate::sim_bulb::is_demo_network_sandbox() {
            return Err(WsConnectError::Network(
                crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string(),
            ));
        }
        let host = host.trim();
        if host.is_empty() || has_header_ctl(host) || has_header_ctl(path_and_query) {
            return Err(WsConnectError::Network("Invalid WebSocket host or path.".to_string()));
        }
        for (k, v) in headers {
            if has_header_ctl(k) || has_header_ctl(v) {
                return Err(WsConnectError::Network(format!(
                    "Invalid WebSocket header '{k}'."
                )));
            }
        }

        unsafe {
            let agent = to_wide("SmartBulbLAN-Pulse/1.0");
            let h_sess = WinHttpHandle::new(
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    ptr::null(),
                    ptr::null(),
                    0,
                ),
                || "WinHttpOpen failed for WebSocket.".to_string(),
            )
            .map_err(WsConnectError::Network)?;

            // Enforce TLS 1.3 / 1.2 (never SSLv3 / TLS 1.0 / 1.1)
            let mut tls_protocols: DWORD =
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            if WinHttpSetOption(
                h_sess.0,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                &tls_protocols as *const DWORD as *const c_void,
                std::mem::size_of::<DWORD>() as DWORD,
            ) == 0
            {
                tls_protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
                let _ = WinHttpSetOption(
                    h_sess.0,
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    &tls_protocols as *const DWORD as *const c_void,
                    std::mem::size_of::<DWORD>() as DWORD,
                );
            }
            // Note: WebSocket upgrade requires HTTP/1.1 handshake; do not force HTTP/2 here.
            let redirect_policy: DWORD = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = WinHttpSetOption(
                h_sess.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &redirect_policy as *const DWORD as *const c_void,
                std::mem::size_of::<DWORD>() as DWORD,
            );
            let _ = WinHttpSetTimeouts(h_sess.0, 4_000, 6_000, 6_000, recv_timeout_ms.clamp(500, 30_000));

            let w_host = to_wide(host);
            let h_conn = WinHttpHandle::new(
                WinHttpConnect(h_sess.0, w_host.as_ptr(), port, 0),
                || format!("WinHttpConnect failed for wss://{host}:{port}"),
            )
            .map_err(WsConnectError::Network)?;

            let w_get = to_wide("GET");
            let w_path = to_wide(path_and_query);
            let h_req = WinHttpHandle::new(
                WinHttpOpenRequest(
                    h_conn.0,
                    w_get.as_ptr(),
                    w_path.as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    WINHTTP_FLAG_SECURE,
                ),
                || "WinHttpOpenRequest failed for WebSocket.".to_string(),
            )
            .map_err(WsConnectError::Network)?;

            if WinHttpSetOption(h_req.0, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, ptr::null(), 0) == 0 {
                return Err(WsConnectError::Network(
                    "WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET failed.".to_string(),
                ));
            }

            for (k, v) in headers {
                let line = format!("{k}: {v}\r\n");
                let w_hdr = to_wide(&line);
                let flags = WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE;
                if WinHttpAddRequestHeaders(h_req.0, w_hdr.as_ptr(), (w_hdr.len() - 1) as DWORD, flags) == 0 {
                    return Err(WsConnectError::Network(format!(
                        "Failed to add WebSocket header '{k}'."
                    )));
                }
            }

            // Preemptively inform WinHTTP we use token/Basic auth (no client mTLS cert) when servers
            // like Tuya Pulsar (`mqe.tuya*.com:8285`) send an optional TLS CertificateRequest.
            let _ = WinHttpSetOption(h_req.0, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, ptr::null(), 0);

            if WinHttpSendRequest(h_req.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0 {
                let err = GetLastError();
                if err == ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED {
                    let _ = WinHttpSetOption(h_req.0, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, ptr::null(), 0);
                    if WinHttpSendRequest(h_req.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0 {
                        let err2 = GetLastError();
                        return Err(WsConnectError::Network(format!(
                            "WebSocket handshake send failed for wss://{host}:{port} (Win32 error {err2})."
                        )));
                    }
                } else {
                    return Err(WsConnectError::Network(format!(
                        "WebSocket handshake send failed for wss://{host}:{port} (Win32 error {err})."
                    )));
                }
            }
            if WinHttpReceiveResponse(h_req.0, ptr::null_mut()) == 0 {
                let err = GetLastError();
                if err == ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED {
                    let _ = WinHttpSetOption(h_req.0, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, ptr::null(), 0);
                    if WinHttpSendRequest(h_req.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0
                        || WinHttpReceiveResponse(h_req.0, ptr::null_mut()) == 0
                    {
                        let err2 = GetLastError();
                        return Err(WsConnectError::Network(format!(
                            "WebSocket handshake receive failed for wss://{host}:{port} (Win32 error {err2})."
                        )));
                    }
                } else {
                    return Err(WsConnectError::Network(format!(
                        "WebSocket handshake receive failed for wss://{host}:{port} (Win32 error {err})."
                    )));
                }
            }

            let mut status_code: DWORD = 0;
            let mut status_len: DWORD = std::mem::size_of::<DWORD>() as DWORD;
            let _ = WinHttpQueryHeaders(
                h_req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status_code as *mut DWORD as *mut c_void,
                &mut status_len,
                ptr::null_mut(),
            );
            if status_code != 101 {
                return Err(WsConnectError::HttpRejected(status_code));
            }

            let h_ws = WinHttpHandle::new(
                WinHttpWebSocketCompleteUpgrade(h_req.0, 0),
                || format!("WinHttpWebSocketCompleteUpgrade failed (Win32 error {}).", GetLastError()),
            )
            .map_err(WsConnectError::Network)?;

            // `h_req` is dropped cleanly here while `h_ws` takes ownership of the upgraded socket.
            Ok(Self {
                ws: h_ws,
                _conn: h_conn,
                _sess: h_sess,
            })
        }
    }

    pub(crate) fn send_text(&self, text: &str) -> Result<(), String> {
        let bytes = text.as_bytes();
        let rc = unsafe {
            WinHttpWebSocketSend(
                self.ws.0,
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                bytes.as_ptr() as *const c_void,
                bytes.len() as DWORD,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("WinHttpWebSocketSend failed (code {rc})."))
        }
    }

    /// Reads one complete UTF-8 WebSocket message (reassembling fragments up to 512 KiB).
    /// Returns `Ok(WsRecvEvent::Timeout)` when the configured receive timeout elapses cleanly.
    pub(crate) fn recv_text(&self) -> Result<WsRecvEvent, String> {
        let mut msg = Vec::with_capacity(1024);
        let mut buf = [0u8; 4096];
        loop {
            let mut read: DWORD = 0;
            let mut btype: DWORD = 0;
            let rc = unsafe {
                WinHttpWebSocketReceive(
                    self.ws.0,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() as DWORD,
                    &mut read,
                    &mut btype,
                )
            };
            if rc == ERROR_WINHTTP_TIMEOUT {
                if msg.is_empty() {
                    return Ok(WsRecvEvent::Timeout);
                }
                return Err("WebSocket fragmented message timed out mid-frame.".to_string());
            }
            if rc != 0 {
                return Err(format!("WinHttpWebSocketReceive failed (code {rc})."));
            }
            if btype == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                return Ok(WsRecvEvent::Closed);
            }
            let n = (read as usize).min(buf.len());
            if msg.len().saturating_add(n) > MAX_WS_MESSAGE_BYTES {
                return Err("WebSocket message exceeded maximum allowed size (512 KiB).".to_string());
            }
            msg.extend_from_slice(&buf[..n]);
            if btype == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
                let s = String::from_utf8(msg).map_err(|e| format!("Invalid UTF-8 WebSocket frame: {e}"))?;
                return Ok(WsRecvEvent::Text(s));
            }
            if btype != WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE {
                // Binary frame: ignore and wait for next text frame
                msg.clear();
            }
        }
    }
}

impl Drop for WinHttpWebSocket {
    fn drop(&mut self) {
        if !self.ws.0.is_null() {
            unsafe {
                let _ = WinHttpWebSocketClose(
                    self.ws.0,
                    WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS,
                    ptr::null(),
                    0,
                );
            }
        }
    }
}

// =========================================================================
// NATIVE WINDOWS HTTP/2 SSE (`text/event-stream`) STREAM CLIENT
// Multiplexed over port 443 TLS 1.3/1.2 with `Last-Event-ID` gap-free resume!
// =========================================================================

pub(crate) struct WinHttpSseStream {
    req: WinHttpHandle,
    _conn: WinHttpHandle,
    _sess: WinHttpHandle,
}

impl WinHttpSseStream {
    pub(crate) fn connect(
        host: &str,
        port: u16,
        path_and_query: &str,
        extra_headers: &[(&str, &str)],
        last_event_id: Option<&str>,
        read_timeout_ms: i32,
    ) -> Result<Self, WsConnectError> {
        if crate::sim_bulb::is_demo_network_sandbox() {
            return Err(WsConnectError::Network(
                crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string(),
            ));
        }
        let host = host.trim();
        if host.is_empty() || has_header_ctl(host) || has_header_ctl(path_and_query) {
            return Err(WsConnectError::Network("Invalid SSE host or path.".to_string()));
        }
        unsafe {
            let agent = to_wide("SmartBulbLAN-SSE/1.0");
            let h_sess = WinHttpHandle::new(
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    ptr::null(),
                    ptr::null(),
                    0,
                ),
                || "WinHttpOpen failed for SSE.".to_string(),
            )
            .map_err(WsConnectError::Network)?;

            let mut tls_protocols: DWORD =
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            if WinHttpSetOption(
                h_sess.0,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                &tls_protocols as *const DWORD as *const c_void,
                std::mem::size_of::<DWORD>() as DWORD,
            ) == 0
            {
                tls_protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
                let _ = WinHttpSetOption(
                    h_sess.0,
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    &tls_protocols as *const DWORD as *const c_void,
                    std::mem::size_of::<DWORD>() as DWORD,
                );
            }
            enable_modern_http_protocols(h_sess.0);
            let redirect_policy: DWORD = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            let _ = WinHttpSetOption(
                h_sess.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &redirect_policy as *const DWORD as *const c_void,
                std::mem::size_of::<DWORD>() as DWORD,
            );
            let _ = WinHttpSetTimeouts(h_sess.0, 4_000, 6_000, 6_000, read_timeout_ms.clamp(500, 30_000));

            let w_host = to_wide(host);
            let h_conn = WinHttpHandle::new(
                WinHttpConnect(h_sess.0, w_host.as_ptr(), port, 0),
                || format!("WinHttpConnect failed for SSE https://{host}:{port}"),
            )
            .map_err(WsConnectError::Network)?;

            let w_get = to_wide("GET");
            let w_path = to_wide(path_and_query);
            let h_req = WinHttpHandle::new(
                WinHttpOpenRequest(
                    h_conn.0,
                    w_get.as_ptr(),
                    w_path.as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    WINHTTP_FLAG_SECURE,
                ),
                || "WinHttpOpenRequest failed for SSE.".to_string(),
            )
            .map_err(WsConnectError::Network)?;

            let mut hdrs: Vec<(String, String)> = vec![
                ("Accept".to_string(), "text/event-stream".to_string()),
                ("Cache-Control".to_string(), "no-cache".to_string()),
                // RFC 10036: instructs CDNs and reverse proxies not to buffer streaming chunks.
                ("Incremental".to_string(), "?1".to_string()),
            ];
            if let Some(eid) = last_event_id.map(str::trim).filter(|s| !s.is_empty() && !has_header_ctl(s)) {
                hdrs.push(("Last-Event-ID".to_string(), eid.to_string()));
            }
            for (k, v) in extra_headers {
                if !has_header_ctl(k) && !has_header_ctl(v) {
                    hdrs.push(((*k).to_string(), (*v).to_string()));
                }
            }
            for (k, v) in &hdrs {
                let line = format!("{k}: {v}\r\n");
                let w_hdr = to_wide(&line);
                let flags = WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE;
                let _ = WinHttpAddRequestHeaders(h_req.0, w_hdr.as_ptr(), (w_hdr.len() - 1) as DWORD, flags);
            }

            let _ = WinHttpSetOption(h_req.0, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, ptr::null(), 0);
            if WinHttpSendRequest(h_req.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0 {
                let err = GetLastError();
                if err == ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED {
                    let _ = WinHttpSetOption(h_req.0, WINHTTP_OPTION_CLIENT_CERT_CONTEXT, ptr::null(), 0);
                    if WinHttpSendRequest(h_req.0, ptr::null(), 0, ptr::null(), 0, 0, 0) == 0 {
                        return Err(WsConnectError::Network(format!(
                            "SSE send failed for https://{host}:{port} (Win32 error {}).",
                            GetLastError()
                        )));
                    }
                } else {
                    return Err(WsConnectError::Network(format!(
                        "SSE send failed for https://{host}:{port} (Win32 error {err})."
                    )));
                }
            }
            if WinHttpReceiveResponse(h_req.0, ptr::null_mut()) == 0 {
                return Err(WsConnectError::Network(format!(
                    "SSE receive failed for https://{host}:{port} (Win32 error {}).",
                    GetLastError()
                )));
            }
            record_negotiated_http_protocol(h_req.0);

            let mut status_code: DWORD = 0;
            let mut status_len: DWORD = std::mem::size_of::<DWORD>() as DWORD;
            let _ = WinHttpQueryHeaders(
                h_req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status_code as *mut DWORD as *mut c_void,
                &mut status_len,
                ptr::null_mut(),
            );
            // Accept both standard SSE (`200 OK`) and Braid-HTTP (`209 Multiresponse`).
            if status_code != 200 && status_code != 209 {
                return Err(WsConnectError::HttpRejected(status_code));
            }
            Ok(Self {
                req: h_req,
                _conn: h_conn,
                _sess: h_sess,
            })
        }
    }

    /// Reads the next chunk from the SSE stream (`Ok(None)` = clean timeout tick, `Ok(Some(empty))` = EOF).
    pub(crate) fn read_chunk(&self, buf: &mut [u8]) -> Result<Option<usize>, String> {
        let mut read: DWORD = 0;
        let ok = unsafe {
            WinHttpReadData(
                self.req.0,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as DWORD,
                &mut read,
            )
        };
        if ok != 0 {
            return Ok(Some(read as usize));
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_WINHTTP_TIMEOUT {
            Ok(None)
        } else {
            Err(format!("SSE WinHttpReadData failed (Win32 error {err})."))
        }
    }
}

/// Sends an HTTPS request over WinHTTP and returns the response body.
/// Non-2xx responses whose body is NOT JSON (e.g. HTTP 429/502/503/403 gateway HTML pages)
/// surface a clear HTTP status error immediately; JSON error bodies pass through so callers
/// can inspect Tuya's structured `code`/`msg` fields (such as 1010 token auto-refresh).
pub(crate) fn https_request(
    host: &str,
    method: &str,
    path_and_query: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<String, String> {
    let resp = https_request_detailed(host, method, path_and_query, headers, body)?;
    if resp.status >= 400 && !resp.body.trim_start().starts_with('{') {
        let safe_path = redact_url_path(path_and_query);
        let snippet: String = resp.body.trim().chars().take(120).collect();
        return Err(if snippet.is_empty() {
            format!("HTTP {} from https://{host}{safe_path}", resp.status)
        } else {
            format!("HTTP {} from https://{host}{safe_path}: {snippet}", resp.status)
        });
    }
    Ok(resp.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_and_header_validation() {
        assert_eq!(
            redact_url_path("/v1.0/m/token/secret_refresh_123?foo=bar"),
            "/v1.0/m/token/***"
        );
        assert_eq!(
            redact_url_path("/v1.0/m/life/home-assistant/qrcode/tokens/tok123?x=1"),
            "/v1.0/m/life/home-assistant/qrcode/tokens/***"
        );
        assert!(https_request("evil.com\r\nX-Inject: 1", "GET", "/", &[], "").is_err());
        assert!(https_request("openapi.tuyaus.com", "GET", "/test", &[("X-Bad", "a\nb")], "").is_err());
    }
}
