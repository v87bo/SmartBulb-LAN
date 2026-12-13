//! Zero-crate native Windows TLS 1.3 / TLS 1.2 client stream powered by inbox `secur32.dll`
//! (Windows Schannel SSPI).
//!
//! Benefits vs. bundling OpenSSL or `rustls`:
//! - Zero external crates and zero binary bloat (`~0 KB` crypto overhead).
//! - Automatically trusts the Windows System Root CA store with full server certificate chain
//!   and SNI hostname validation (`SCH_CRED_AUTO_CRED_VALIDATION | SCH_USE_STRONG_CRYPTO`).
//! - Negotiates TLS 1.3 on Windows 11 and TLS 1.2 on Windows 10 using OS-patched ciphers.

use crate::util::to_wide;
use std::ffi::c_void;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::ptr;
use std::time::Duration;

#[allow(clippy::upper_case_acronyms)]
type DWORD = u32;
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
type SECURITY_STATUS = i32;

const SECPKG_CRED_OUTBOUND: DWORD = 0x0000_0002;
const SECURITY_NETWORK_DREP: DWORD = 0x0000_0000;
const SECBUFFER_VERSION: DWORD = 0;
const SECBUFFER_EMPTY: DWORD = 0;
const SECBUFFER_DATA: DWORD = 1;
const SECBUFFER_TOKEN: DWORD = 2;
const SECBUFFER_EXTRA: DWORD = 5;
const SECBUFFER_STREAM_TRAILER: DWORD = 6;
const SECBUFFER_STREAM_HEADER: DWORD = 7;

const SECPKG_ATTR_STREAM_SIZES: DWORD = 4;

const SCHANNEL_CRED_VERSION: DWORD = 4;
const SCH_CRED_NO_DEFAULT_CREDS: DWORD = 0x0000_0010;
const SCH_CRED_AUTO_CRED_VALIDATION: DWORD = 0x0000_0020;
const SCH_USE_STRONG_CRYPTO: DWORD = 0x0040_0000;
const SCHANNEL_SHUTDOWN: DWORD = 1;

const ISC_REQ_REPLAY_DETECT: DWORD = 0x0000_0004;
const ISC_REQ_SEQUENCE_DETECT: DWORD = 0x0000_0008;
const ISC_REQ_CONFIDENTIALITY: DWORD = 0x0000_0010;
const ISC_REQ_ALLOCATE_MEMORY: DWORD = 0x0000_0100;
const ISC_REQ_EXTENDED_ERROR: DWORD = 0x0000_4000;
const ISC_REQ_STREAM: DWORD = 0x0000_8000;

const SEC_E_OK: SECURITY_STATUS = 0x0000_0000_u32 as i32;
const SEC_I_CONTINUE_NEEDED: SECURITY_STATUS = 0x0009_0312_u32 as i32;
const SEC_I_CONTEXT_EXPIRED: SECURITY_STATUS = 0x0009_0317_u32 as i32;
const SEC_I_RENEGOTIATE: SECURITY_STATUS = 0x0009_0321_u32 as i32;
const SEC_E_INCOMPLETE_MESSAGE: SECURITY_STATUS = 0x8009_0318_u32 as i32;
const SEC_I_INCOMPLETE_CREDENTIALS: SECURITY_STATUS = 0x0009_0320_u32 as i32;

const MAX_TLS_RECORD_BUF: usize = 64 * 1024;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SecHandle {
    dw_lower: usize,
    dw_upper: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SecBuffer {
    cb_buffer: DWORD,
    buffer_type: DWORD,
    pv_buffer: *mut c_void,
}

impl Default for SecBuffer {
    fn default() -> Self {
        Self {
            cb_buffer: 0,
            buffer_type: SECBUFFER_EMPTY,
            pv_buffer: ptr::null_mut(),
        }
    }
}

#[repr(C)]
struct SecBufferDesc {
    ul_version: DWORD,
    c_buffers: DWORD,
    p_buffers: *mut SecBuffer,
}

#[repr(C)]
#[derive(Default)]
struct SecPkgContextStreamSizes {
    cb_header: DWORD,
    cb_trailer: DWORD,
    cb_maximum_message: DWORD,
    c_buffers: DWORD,
    cb_block_size: DWORD,
}

#[repr(C)]
struct SchannelCred {
    dw_version: DWORD,
    c_creds: DWORD,
    pa_cred: *const *const c_void,
    h_root_store: *mut c_void,
    c_mappers: DWORD,
    aph_mappers: *mut *mut c_void,
    c_supported_algs: DWORD,
    palg_supported_algs: *const DWORD,
    grbit_enabled_protocols: DWORD,
    dw_minimum_cipher_strength: DWORD,
    dw_maximum_cipher_strength: DWORD,
    dw_session_lifespan: DWORD,
    dw_flags: DWORD,
    dw_cred_format: DWORD,
}

#[link(name = "secur32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn AcquireCredentialsHandleW(
        pszPrincipal: *const u16,
        pszPackage: *const u16,
        fCredentialUse: DWORD,
        pvLogonId: *const c_void,
        pAuthData: *mut c_void,
        pGetKeyFn: *const c_void,
        pvGetKeyArgument: *const c_void,
        phCredential: *mut SecHandle,
        ptsExpiry: *mut i64,
    ) -> SECURITY_STATUS;
    fn InitializeSecurityContextW(
        phCredential: *mut SecHandle,
        phContext: *mut SecHandle,
        pszTargetName: *const u16,
        fContextReq: DWORD,
        Reserved1: DWORD,
        TargetDataRep: DWORD,
        pInput: *mut SecBufferDesc,
        Reserved2: DWORD,
        phNewContext: *mut SecHandle,
        pOutput: *mut SecBufferDesc,
        pfContextAttr: *mut DWORD,
        ptsExpiry: *mut i64,
    ) -> SECURITY_STATUS;
    fn QueryContextAttributesW(
        phContext: *mut SecHandle,
        ulAttribute: DWORD,
        pBuffer: *mut c_void,
    ) -> SECURITY_STATUS;
    fn EncryptMessage(
        phContext: *mut SecHandle,
        fQOP: DWORD,
        pMessage: *mut SecBufferDesc,
        MessageSeqNo: DWORD,
    ) -> SECURITY_STATUS;
    fn DecryptMessage(
        phContext: *mut SecHandle,
        pMessage: *mut SecBufferDesc,
        MessageSeqNo: DWORD,
        pfQOP: *mut DWORD,
    ) -> SECURITY_STATUS;
    fn ApplyControlToken(
        phContext: *mut SecHandle,
        pInput: *mut SecBufferDesc,
    ) -> SECURITY_STATUS;
    fn FreeContextBuffer(pvContextBuffer: *mut c_void) -> SECURITY_STATUS;
    fn DeleteSecurityContext(phContext: *mut SecHandle) -> SECURITY_STATUS;
    fn FreeCredentialsHandle(phCredential: *mut SecHandle) -> SECURITY_STATUS;
}

#[derive(Debug, PartialEq, Eq)]
pub enum WinTlsRead {
    Data(usize),
    Timeout,
    Closed,
}

pub struct WinTlsStream {
    tcp: TcpStream,
    cred: SecHandle,
    ctx: SecHandle,
    has_ctx: bool,
    sizes: SecPkgContextStreamSizes,
    enc_buf: Vec<u8>,
    plain_buf: Vec<u8>,
    plain_pos: usize,
}

impl WinTlsStream {
    /// Connects over TCP and completes a verified Windows Schannel TLS 1.3 / 1.2 client handshake
    /// with SNI (`host`) and Windows Root CA chain validation.
    pub fn connect(
        host: &str,
        port: u16,
        connect_timeout: Duration,
        io_timeout: Duration,
    ) -> Result<Self, String> {
        if crate::sim_bulb::is_demo_network_sandbox() {
            return Err(crate::sim_bulb::DEMO_NET_BLOCKED_MSG.to_string());
        }
        let host = host.trim();
        if host.is_empty() {
            return Err("TLS host is empty.".to_string());
        }
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolution failed for {host}:{port}: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("No IP addresses resolved for {host}:{port}."));
        }

        let mut last_err = String::new();
        let mut tcp_opt = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, connect_timeout) {
                Ok(s) => {
                    tcp_opt = Some(s);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        let tcp = tcp_opt.ok_or_else(|| format!("TCP connect failed for {host}:{port}: {last_err}"))?;
        let _ = tcp.set_nodelay(true);
        let _ = tcp.set_read_timeout(Some(connect_timeout));
        let _ = tcp.set_write_timeout(Some(connect_timeout));

        let pkg = to_wide("Microsoft Unified Security Protocol Provider");
        let mut cred_data = SchannelCred {
            dw_version: SCHANNEL_CRED_VERSION,
            c_creds: 0,
            pa_cred: ptr::null(),
            h_root_store: ptr::null_mut(),
            c_mappers: 0,
            aph_mappers: ptr::null_mut(),
            c_supported_algs: 0,
            palg_supported_algs: ptr::null(),
            // 0 = defer to OS-recommended strong protocols (TLS 1.3 on Win11, TLS 1.2 on Win10).
            grbit_enabled_protocols: 0,
            dw_minimum_cipher_strength: 0,
            dw_maximum_cipher_strength: 0,
            dw_session_lifespan: 0,
            dw_flags: SCH_CRED_NO_DEFAULT_CREDS
                | SCH_CRED_AUTO_CRED_VALIDATION
                | SCH_USE_STRONG_CRYPTO,
            dw_cred_format: 0,
        };
        let mut cred = SecHandle::default();
        let mut expiry: i64 = 0;
        let status = unsafe {
            AcquireCredentialsHandleW(
                ptr::null(),
                pkg.as_ptr(),
                SECPKG_CRED_OUTBOUND,
                ptr::null(),
                &mut cred_data as *mut SchannelCred as *mut c_void,
                ptr::null(),
                ptr::null(),
                &mut cred,
                &mut expiry,
            )
        };
        if status != SEC_E_OK {
            return Err(format!(
                "Schannel AcquireCredentialsHandleW failed (0x{:08X}).",
                status as u32
            ));
        }

        let mut tls = Self {
            tcp,
            cred,
            ctx: SecHandle::default(),
            has_ctx: false,
            sizes: SecPkgContextStreamSizes::default(),
            enc_buf: Vec::with_capacity(16 * 1024),
            plain_buf: Vec::with_capacity(8 * 1024),
            plain_pos: 0,
        };

        tls.run_handshake(host)?;
        let _ = tls.tcp.set_read_timeout(Some(io_timeout));
        let _ = tls.tcp.set_write_timeout(Some(Duration::from_secs(5)));
        Ok(tls)
    }

    pub fn set_read_timeout(&self, timeout: Duration) {
        let _ = self.tcp.set_read_timeout(Some(timeout));
    }

    fn run_handshake(&mut self, host: &str) -> Result<(), String> {
        let target = to_wide(host);
        let req_flags = ISC_REQ_SEQUENCE_DETECT
            | ISC_REQ_REPLAY_DETECT
            | ISC_REQ_CONFIDENTIALITY
            | ISC_REQ_ALLOCATE_MEMORY
            | ISC_REQ_EXTENDED_ERROR
            | ISC_REQ_STREAM;

        let mut out_attr: DWORD = 0;
        let mut expiry: i64 = 0;

        // Initial ClientHello flight
        let mut out_buf = [SecBuffer {
            cb_buffer: 0,
            buffer_type: SECBUFFER_TOKEN,
            pv_buffer: ptr::null_mut(),
        }];
        let mut out_desc = SecBufferDesc {
            ul_version: SECBUFFER_VERSION,
            c_buffers: 1,
            p_buffers: out_buf.as_mut_ptr(),
        };

        let mut status = unsafe {
            InitializeSecurityContextW(
                &mut self.cred,
                ptr::null_mut(),
                target.as_ptr(),
                req_flags,
                0,
                SECURITY_NETWORK_DREP,
                ptr::null_mut(),
                0,
                &mut self.ctx,
                &mut out_desc,
                &mut out_attr,
                &mut expiry,
            )
        };
        if status != SEC_I_CONTINUE_NEEDED && status != SEC_E_OK {
            return Err(format!(
                "Schannel ClientHello failed for {host} (0x{:08X}).",
                status as u32
            ));
        }
        self.has_ctx = true;

        if out_buf[0].cb_buffer > 0 && !out_buf[0].pv_buffer.is_null() {
            let slice = unsafe {
                std::slice::from_raw_parts(
                    out_buf[0].pv_buffer as *const u8,
                    out_buf[0].cb_buffer as usize,
                )
            };
            let send_res = self.tcp.write_all(slice);
            unsafe {
                FreeContextBuffer(out_buf[0].pv_buffer);
            }
            send_res.map_err(|e| format!("TLS ClientHello send failed: {e}"))?;
        }

        let mut tmp = [0u8; 8192];
        while status == SEC_I_CONTINUE_NEEDED || status == SEC_E_INCOMPLETE_MESSAGE || status == SEC_I_INCOMPLETE_CREDENTIALS {
            if self.enc_buf.is_empty() || status == SEC_E_INCOMPLETE_MESSAGE {
                if self.enc_buf.len() >= MAX_TLS_RECORD_BUF {
                    return Err("TLS handshake buffer overflow.".to_string());
                }
                let n = self
                    .tcp
                    .read(&mut tmp)
                    .map_err(|e| format!("TLS handshake read failed for {host}: {e}"))?;
                if n == 0 {
                    return Err(format!("TLS peer {host} closed connection during handshake."));
                }
                self.enc_buf.extend_from_slice(&tmp[..n]);
            }

            let mut in_bufs = [
                SecBuffer {
                    cb_buffer: self.enc_buf.len() as DWORD,
                    buffer_type: SECBUFFER_TOKEN,
                    pv_buffer: self.enc_buf.as_mut_ptr() as *mut c_void,
                },
                SecBuffer::default(),
            ];
            let mut in_desc = SecBufferDesc {
                ul_version: SECBUFFER_VERSION,
                c_buffers: 2,
                p_buffers: in_bufs.as_mut_ptr(),
            };

            let mut step_out = [SecBuffer {
                cb_buffer: 0,
                buffer_type: SECBUFFER_TOKEN,
                pv_buffer: ptr::null_mut(),
            }];
            let mut step_out_desc = SecBufferDesc {
                ul_version: SECBUFFER_VERSION,
                c_buffers: 1,
                p_buffers: step_out.as_mut_ptr(),
            };

            status = unsafe {
                InitializeSecurityContextW(
                    &mut self.cred,
                    &mut self.ctx,
                    target.as_ptr(),
                    req_flags,
                    0,
                    SECURITY_NETWORK_DREP,
                    &mut in_desc,
                    0,
                    ptr::null_mut(),
                    &mut step_out_desc,
                    &mut out_attr,
                    &mut expiry,
                )
            };

            if step_out[0].cb_buffer > 0 && !step_out[0].pv_buffer.is_null() {
                let slice = unsafe {
                    std::slice::from_raw_parts(
                        step_out[0].pv_buffer as *const u8,
                        step_out[0].cb_buffer as usize,
                    )
                };
                let send_res = self.tcp.write_all(slice);
                unsafe {
                    FreeContextBuffer(step_out[0].pv_buffer);
                }
                send_res.map_err(|e| format!("TLS handshake reply send failed: {e}"))?;
            }

            if status == SEC_E_INCOMPLETE_MESSAGE {
                continue;
            }
            if status != SEC_E_OK && status != SEC_I_CONTINUE_NEEDED && status != SEC_I_INCOMPLETE_CREDENTIALS {
                return Err(format!(
                    "Schannel TLS handshake rejected for {host} (0x{:08X}).",
                    status as u32
                ));
            }

            // Preserve any unconsumed trailing bytes (next handshake flight or early app data).
            if in_bufs[1].buffer_type == SECBUFFER_EXTRA && in_bufs[1].cb_buffer > 0 {
                let extra = in_bufs[1].cb_buffer as usize;
                let start = self.enc_buf.len().saturating_sub(extra);
                self.enc_buf.drain(..start);
            } else {
                self.enc_buf.clear();
            }
        }

        let q_status = unsafe {
            QueryContextAttributesW(
                &mut self.ctx,
                SECPKG_ATTR_STREAM_SIZES,
                &mut self.sizes as *mut SecPkgContextStreamSizes as *mut c_void,
            )
        };
        if q_status != SEC_E_OK || self.sizes.cb_maximum_message == 0 {
            return Err(format!(
                "Schannel QueryContextAttributesW(STREAM_SIZES) failed (0x{:08X}).",
                q_status as u32
            ));
        }
        Ok(())
    }

    /// Encrypts and writes all bytes cleanly across one or more TLS records.
    pub fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        let hdr_len = self.sizes.cb_header as usize;
        let trl_len = self.sizes.cb_trailer as usize;
        let max_chunk = (self.sizes.cb_maximum_message as usize).clamp(512, 16_384);

        let mut offset = 0usize;
        while offset < data.len() {
            let chunk = &data[offset..(offset + max_chunk).min(data.len())];
            let mut rec = vec![0u8; hdr_len + chunk.len() + trl_len];
            rec[hdr_len..hdr_len + chunk.len()].copy_from_slice(chunk);

            let mut bufs = [
                SecBuffer {
                    cb_buffer: hdr_len as DWORD,
                    buffer_type: SECBUFFER_STREAM_HEADER,
                    pv_buffer: rec.as_mut_ptr() as *mut c_void,
                },
                SecBuffer {
                    cb_buffer: chunk.len() as DWORD,
                    buffer_type: SECBUFFER_DATA,
                    pv_buffer: unsafe { rec.as_mut_ptr().add(hdr_len) as *mut c_void },
                },
                SecBuffer {
                    cb_buffer: trl_len as DWORD,
                    buffer_type: SECBUFFER_STREAM_TRAILER,
                    pv_buffer: unsafe { rec.as_mut_ptr().add(hdr_len + chunk.len()) as *mut c_void },
                },
                SecBuffer::default(),
            ];
            let mut desc = SecBufferDesc {
                ul_version: SECBUFFER_VERSION,
                c_buffers: 4,
                p_buffers: bufs.as_mut_ptr(),
            };

            let status = unsafe { EncryptMessage(&mut self.ctx, 0, &mut desc, 0) };
            if status != SEC_E_OK {
                return Err(format!("Schannel EncryptMessage failed (0x{:08X}).", status as u32));
            }
            let total = (bufs[0].cb_buffer + bufs[1].cb_buffer + bufs[2].cb_buffer) as usize;
            self.tcp
                .write_all(&rec[..total])
                .map_err(|e| format!("TLS write failed: {e}"))?;
            offset += chunk.len();
        }
        let _ = self.tcp.flush();
        Ok(())
    }

    /// Reads decrypted plaintext into `out`. Returns `Timeout` cleanly on socket timeout so
    /// caller loops can send keepalives or check stop flags without blocking.
    pub fn read_chunk(&mut self, out: &mut [u8]) -> Result<WinTlsRead, String> {
        if out.is_empty() {
            return Ok(WinTlsRead::Data(0));
        }
        loop {
            if self.plain_pos < self.plain_buf.len() {
                let avail = self.plain_buf.len() - self.plain_pos;
                let n = avail.min(out.len());
                out[..n].copy_from_slice(&self.plain_buf[self.plain_pos..self.plain_pos + n]);
                self.plain_pos += n;
                if self.plain_pos >= self.plain_buf.len() {
                    self.plain_buf.clear();
                    self.plain_pos = 0;
                }
                return Ok(WinTlsRead::Data(n));
            }

            if !self.enc_buf.is_empty() {
                let mut bufs = [
                    SecBuffer {
                        cb_buffer: self.enc_buf.len() as DWORD,
                        buffer_type: SECBUFFER_DATA,
                        pv_buffer: self.enc_buf.as_mut_ptr() as *mut c_void,
                    },
                    SecBuffer::default(),
                    SecBuffer::default(),
                    SecBuffer::default(),
                ];
                let mut desc = SecBufferDesc {
                    ul_version: SECBUFFER_VERSION,
                    c_buffers: 4,
                    p_buffers: bufs.as_mut_ptr(),
                };
                let status = unsafe { DecryptMessage(&mut self.ctx, &mut desc, 0, ptr::null_mut()) };

                if status == SEC_E_OK {
                    let mut extra_len = 0usize;
                    for b in &bufs {
                        if b.buffer_type == SECBUFFER_DATA && b.cb_buffer > 0 && !b.pv_buffer.is_null() {
                            let s = unsafe {
                                std::slice::from_raw_parts(
                                    b.pv_buffer as *const u8,
                                    b.cb_buffer as usize,
                                )
                            };
                            self.plain_buf.extend_from_slice(s);
                        } else if b.buffer_type == SECBUFFER_EXTRA && b.cb_buffer > 0 {
                            extra_len = b.cb_buffer as usize;
                        }
                    }
                    if extra_len > 0 {
                        let start = self.enc_buf.len().saturating_sub(extra_len);
                        self.enc_buf.drain(..start);
                    } else {
                        self.enc_buf.clear();
                    }
                    if !self.plain_buf.is_empty() {
                        continue;
                    }
                    // Decrypted empty record (e.g. TLS 1.3 NewSessionTicket); keep going!
                    continue;
                } else if status == SEC_E_INCOMPLETE_MESSAGE {
                    // Need more ciphertext from TCP below
                } else if status == SEC_I_CONTEXT_EXPIRED || status == SEC_I_RENEGOTIATE {
                    return Ok(WinTlsRead::Closed);
                } else {
                    return Err(format!("Schannel DecryptMessage failed (0x{:08X}).", status as u32));
                }
            }

            if self.enc_buf.len() >= MAX_TLS_RECORD_BUF {
                return Err("TLS ciphertext buffer exceeded 64 KiB limit.".to_string());
            }
            let mut tmp = [0u8; 4096];
            match self.tcp.read(&mut tmp) {
                Ok(0) => return Ok(WinTlsRead::Closed),
                Ok(n) => self.enc_buf.extend_from_slice(&tmp[..n]),
                Err(ref e)
                    if e.kind() == ErrorKind::TimedOut || e.kind() == ErrorKind::WouldBlock =>
                {
                    return Ok(WinTlsRead::Timeout);
                }
                Err(e) => return Err(format!("TLS socket read error: {e}")),
            }
        }
    }
}

impl Drop for WinTlsStream {
    fn drop(&mut self) {
        unsafe {
            if self.has_ctx {
                let mut shut = SCHANNEL_SHUTDOWN;
                let mut buf = [SecBuffer {
                    cb_buffer: std::mem::size_of::<DWORD>() as DWORD,
                    buffer_type: SECBUFFER_TOKEN,
                    pv_buffer: &mut shut as *mut DWORD as *mut c_void,
                }];
                let mut desc = SecBufferDesc {
                    ul_version: SECBUFFER_VERSION,
                    c_buffers: 1,
                    p_buffers: buf.as_mut_ptr(),
                };
                let _ = ApplyControlToken(&mut self.ctx, &mut desc);
                let _ = DeleteSecurityContext(&mut self.ctx);
            }
            let _ = FreeCredentialsHandle(&mut self.cred);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_schannel_struct_abi_sanity() {
        assert_eq!(std::mem::size_of::<SecHandle>(), 2 * std::mem::size_of::<usize>());
        assert_eq!(std::mem::size_of::<SecPkgContextStreamSizes>(), 20);
        assert!(std::mem::size_of::<SchannelCred>() >= 56);
    }
}
