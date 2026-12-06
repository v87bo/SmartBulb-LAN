//! Pure-Rust TLS 1.2 PSK & ECDHE_PSK stream (RFC 5246 / RFC 4279 / RFC 5487 / RFC 5489).
//!
//! Designed specifically for modern Tuya v3.5 AP Mode provisioning (`ap_netcfg.c` on TCP port 6668),
//! where devices use mbedTLS with PSK (`psk_id = "psk_identity"`, `psk = "123456"`) and
//! `TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA256` (`0xC037`), or plain PSK suites (`0x00AE`, `0x00A8`,
//! `0xC035`, `0x008C`).
//!
//! Notably, TuyaOpen's `ap_netcfg.c` accepts a TCP connection on port 6668 and immediately calls
//! `tuya_tls_connect()` (`MBEDTLS_SSL_IS_CLIENT`), meaning the bulb acts as **TCP Server** while
//! initiating the handshake as **TLS Client**! Other firmware builds act as **TLS Server**.
//! `TlsPskStream::handshake_auto` auto-detects the peer's TLS role in <500ms and handles both!

use crate::util::{csprng_array, hmac_sha256};
use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use aes::Aes128;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use p256::ecdh::EphemeralSecret;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::PublicKey;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::Duration;
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

type Aes128CbcEnc = cbc::Encryptor<Aes128>;
type Aes128CbcDec = cbc::Decryptor<Aes128>;

const REC_CHANGE_CIPHER_SPEC: u8 = 20;
const REC_ALERT: u8 = 21;
const REC_HANDSHAKE: u8 = 22;
const REC_APPLICATION_DATA: u8 = 23;

const HS_CLIENT_HELLO: u8 = 1;
const HS_SERVER_HELLO: u8 = 2;
const HS_SERVER_KEY_EXCHANGE: u8 = 12;
const HS_SERVER_HELLO_DONE: u8 = 14;
const HS_CLIENT_KEY_EXCHANGE: u8 = 16;
const HS_FINISHED: u8 = 20;

const EXT_SUPPORTED_GROUPS: u16 = 0x000A;
const EXT_EC_POINT_FORMATS: u16 = 0x000B;
const EXT_ENCRYPT_THEN_MAC: u16 = 0x0016;
const EXT_EXTENDED_MASTER_SECRET: u16 = 0x0017;
const EXT_RENEGOTIATION_INFO: u16 = 0xFF01;

const CURVE_SECP256R1: u16 = 0x0017;
const SCSV_EMPTY_RENEGOTIATION: u16 = 0x00FF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CipherSuite {
    /// RFC 5489: TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA256 (TuyaOpen default!)
    EcdhePskAes128CbcSha256,
    /// RFC 8442: TLS_ECDHE_PSK_WITH_AES_128_GCM_SHA256
    EcdhePskAes128GcmSha256,
    /// RFC 5487: TLS_PSK_WITH_AES_128_CBC_SHA256
    PskAes128CbcSha256,
    /// RFC 5487: TLS_PSK_WITH_AES_128_GCM_SHA256
    PskAes128GcmSha256,
    /// RFC 5489: TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA
    EcdhePskAes128CbcSha,
    /// RFC 4279: TLS_PSK_WITH_AES_128_CBC_SHA
    PskAes128CbcSha,
}

impl CipherSuite {
    pub fn id(self) -> u16 {
        match self {
            CipherSuite::EcdhePskAes128CbcSha256 => 0xC037,
            CipherSuite::EcdhePskAes128GcmSha256 => 0xD001,
            CipherSuite::PskAes128CbcSha256 => 0x00AE,
            CipherSuite::PskAes128GcmSha256 => 0x00A8,
            CipherSuite::EcdhePskAes128CbcSha => 0xC035,
            CipherSuite::PskAes128CbcSha => 0x008C,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        match id {
            0xC037 => Some(CipherSuite::EcdhePskAes128CbcSha256),
            0xD001 => Some(CipherSuite::EcdhePskAes128GcmSha256),
            0x00AE => Some(CipherSuite::PskAes128CbcSha256),
            0x00A8 => Some(CipherSuite::PskAes128GcmSha256),
            0xC035 => Some(CipherSuite::EcdhePskAes128CbcSha),
            0x008C => Some(CipherSuite::PskAes128CbcSha),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            CipherSuite::EcdhePskAes128CbcSha256 => "TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA256",
            CipherSuite::EcdhePskAes128GcmSha256 => "TLS_ECDHE_PSK_WITH_AES_128_GCM_SHA256",
            CipherSuite::PskAes128CbcSha256 => "TLS_PSK_WITH_AES_128_CBC_SHA256",
            CipherSuite::PskAes128GcmSha256 => "TLS_PSK_WITH_AES_128_GCM_SHA256",
            CipherSuite::EcdhePskAes128CbcSha => "TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA",
            CipherSuite::PskAes128CbcSha => "TLS_PSK_WITH_AES_128_CBC_SHA",
        }
    }

    pub fn uses_ecdhe(self) -> bool {
        matches!(
            self,
            CipherSuite::EcdhePskAes128CbcSha256
                | CipherSuite::EcdhePskAes128GcmSha256
                | CipherSuite::EcdhePskAes128CbcSha
        )
    }

    pub fn is_gcm(self) -> bool {
        matches!(
            self,
            CipherSuite::PskAes128GcmSha256 | CipherSuite::EcdhePskAes128GcmSha256
        )
    }

    pub fn mac_len(self) -> usize {
        match self {
            CipherSuite::EcdhePskAes128CbcSha256 | CipherSuite::PskAes128CbcSha256 => 32,
            CipherSuite::EcdhePskAes128CbcSha | CipherSuite::PskAes128CbcSha => 20,
            CipherSuite::PskAes128GcmSha256 | CipherSuite::EcdhePskAes128GcmSha256 => 0,
        }
    }
}

const ALL_SUITES: [CipherSuite; 6] = [
    CipherSuite::EcdhePskAes128CbcSha256,
    CipherSuite::EcdhePskAes128GcmSha256,
    CipherSuite::PskAes128CbcSha256,
    CipherSuite::PskAes128GcmSha256,
    CipherSuite::EcdhePskAes128CbcSha,
    CipherSuite::PskAes128CbcSha,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsRole {
    /// Local peer acted as TLS Server (peer sent ClientHello first — TuyaOpen ap_netcfg.c behavior).
    Server,
    /// Local peer acted as TLS Client (peer waited as TLS Server).
    Client,
}

#[cfg_attr(test, derive(Clone))]
struct RecordKeys {
    suite: CipherSuite,
    encrypt_then_mac: bool,
    write_key: [u8; 16],
    read_key: [u8; 16],
    write_mac_key: Vec<u8>,
    read_mac_key: Vec<u8>,
    write_iv: [u8; 4],
    read_iv: [u8; 4],
    write_seq: u64,
    read_seq: u64,
}

impl Drop for RecordKeys {
    fn drop(&mut self) {
        self.write_key.zeroize();
        self.read_key.zeroize();
        self.write_mac_key.zeroize();
        self.read_mac_key.zeroize();
        self.write_iv.zeroize();
        self.read_iv.zeroize();
    }
}

pub struct TlsPskStream {
    stream: TcpStream,
    role: TlsRole,
    suite: CipherSuite,
    keys: RecordKeys,
}

impl TlsPskStream {
    pub fn role(&self) -> TlsRole {
        self.role
    }

    pub fn suite(&self) -> CipherSuite {
        self.suite
    }

    /// Auto-detect whether the remote TCP peer immediately sends a TLS `ClientHello` (TuyaOpen
    /// `ap_netcfg.c` calls `tuya_tls_connect` as TLS client right after `accept()`) or waits
    /// silently as a TLS Server. Completes the matching TLS 1.2 PSK handshake.
    pub fn handshake_auto(
        mut stream: TcpStream,
        psk_id: &[u8],
        psk_key: &[u8],
        logs: &mut Vec<String>,
    ) -> Result<Self, String> {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(650)));

        let mut hdr = [0u8; 5];
        match read_exact_or_timeout(&mut stream, &mut hdr) {
            Ok(true) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                if hdr[0] == REC_HANDSHAKE && hdr[1] == 0x03 {
                    logs.push(format!(
                        "  TCP 6668: bulb initiated TLS Handshake (ClientHello, ver=0x{:02X}{:02X}) -> switching to TLS 1.2 PSK Server mode.",
                        hdr[1], hdr[2]
                    ));
                    Self::accept_with_initial_header(stream, hdr, psk_id, psk_key, logs)
                } else {
                    Err(format!(
                        "Peer sent non-TLS header bytes {:02X} {:02X} {:02X} {:02X} {:02X}",
                        hdr[0], hdr[1], hdr[2], hdr[3], hdr[4]
                    ))
                }
            }
            Ok(false) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                logs.push("  TCP 6668: bulb waited for ClientHello -> starting TLS 1.2 PSK Client handshake...".to_string());
                Self::connect_with_suites(stream, psk_id, psk_key, &ALL_SUITES, true, true, logs)
            }
            Err(e) => Err(e),
        }
    }

    /// Perform TLS 1.2 PSK **Server** handshake over an already-connected `TcpStream`
    /// (used when the bulb runs `MBEDTLS_SSL_IS_CLIENT`, as in TuyaOpen `ap_netcfg.c`).
    pub fn accept_over_stream(
        mut stream: TcpStream,
        psk_id: &[u8],
        psk_key: &[u8],
        logs: &mut Vec<String>,
    ) -> Result<Self, String> {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut hdr = [0u8; 5];
        stream
            .read_exact(&mut hdr)
            .map_err(|e| format!("TLS server failed to read ClientHello record header: {e}"))?;
        if hdr[0] != REC_HANDSHAKE {
            return Err(format!("Expected TLS Handshake record (0x16), got 0x{:02X}", hdr[0]));
        }
        Self::accept_with_initial_header(stream, hdr, psk_id, psk_key, logs)
    }

    /// Perform TLS 1.2 PSK **Client** handshake over an already-connected `TcpStream`.
    pub fn connect_over_stream(
        stream: TcpStream,
        psk_id: &[u8],
        psk_key: &[u8],
        logs: &mut Vec<String>,
    ) -> Result<Self, String> {
        Self::connect_with_suites(stream, psk_id, psk_key, &ALL_SUITES, true, true, logs)
    }

    fn accept_with_initial_header(
        mut stream: TcpStream,
        first_hdr: [u8; 5],
        expected_psk_id: &[u8],
        psk_key: &[u8],
        logs: &mut Vec<String>,
    ) -> Result<Self, String> {
        let mut hs_reader = HandshakeReader::new();
        let rec_len = u16::from_be_bytes([first_hdr[3], first_hdr[4]]) as usize;
        if rec_len == 0 || rec_len > 18432 {
            return Err(format!("Invalid initial TLS record length: {rec_len}"));
        }
        let mut first_body = vec![0u8; rec_len];
        stream
            .read_exact(&mut first_body)
            .map_err(|e| format!("Failed reading ClientHello body: {e}"))?;
        hs_reader.push_bytes(&first_body);

        let mut transcript = Vec::with_capacity(512);

        // 1. Read ClientHello
        let (ch_type, ch_body, ch_raw) = hs_reader.read_message(&mut stream)?;
        if ch_type != HS_CLIENT_HELLO {
            return Err(format!("Expected ClientHello (1), got handshake type {ch_type}"));
        }
        transcript.extend_from_slice(&ch_raw);

        let ch = parse_client_hello(&ch_body)?;
        let offered_hex: Vec<String> = ch.cipher_suites.iter().take(12).map(|c| format!("0x{c:04X}")).collect();
        logs.push(format!(
            "  Bulb ClientHello: suites=[{}] | EMS={} | EtM={}",
            offered_hex.join(","),
            ch.has_extended_master_secret,
            ch.has_encrypt_then_mac
        ));

        // Pick best mutually-supported PSK cipher suite
        let suite = ch
            .cipher_suites
            .iter()
            .find_map(|&id| CipherSuite::from_id(id))
            .ok_or_else(|| {
                format!(
                    "No common TLS-PSK cipher suite with bulb (bulb offered: [{}])",
                    offered_hex.join(", ")
                )
            })?;
        let use_ems = ch.has_extended_master_secret;
        let use_etm = ch.has_encrypt_then_mac && !suite.is_gcm();
        let use_reneg = ch.has_reneg_info || ch.cipher_suites.contains(&SCSV_EMPTY_RENEGOTIATION);

        logs.push(format!(
            "  Selected suite: {} (0x{:04X}) | EMS={use_ems} | EtM={use_etm}",
            suite.name(),
            suite.id()
        ));

        // 2. Build & send ServerHello
        let server_random = random_bytes_32()?;
        let sh_body = build_server_hello(
            &server_random,
            suite,
            use_reneg,
            use_ems,
            use_etm,
            suite.uses_ecdhe() && ch.has_ec_point_formats,
        );
        let sh_msg = wrap_handshake(HS_SERVER_HELLO, &sh_body);
        transcript.extend_from_slice(&sh_msg);

        // 3. Optional ServerKeyExchange (REQUIRED for ECDHE_PSK)
        let mut server_flight = Vec::with_capacity(256);
        server_flight.extend_from_slice(&sh_msg);

        let ecdhe_secret = if suite.uses_ecdhe() {
            let secret = EphemeralSecret::random(&mut rand_core::OsRng);
            let pub_key = PublicKey::from(&secret);
            let pt = pub_key.to_encoded_point(false);
            let pt_bytes = pt.as_bytes();
            let mut ske_body = Vec::with_capacity(2 + 1 + 2 + 1 + pt_bytes.len());
            ske_body.extend_from_slice(&0u16.to_be_bytes()); // empty psk_identity_hint
            ske_body.push(3); // ECCurveType::named_curve
            ske_body.extend_from_slice(&CURVE_SECP256R1.to_be_bytes());
            ske_body.push(pt_bytes.len() as u8);
            ske_body.extend_from_slice(pt_bytes);
            let ske_msg = wrap_handshake(HS_SERVER_KEY_EXCHANGE, &ske_body);
            transcript.extend_from_slice(&ske_msg);
            server_flight.extend_from_slice(&ske_msg);
            Some(secret)
        } else {
            None
        };

        // 4. ServerHelloDone
        let shd_msg = wrap_handshake(HS_SERVER_HELLO_DONE, &[]);
        transcript.extend_from_slice(&shd_msg);
        server_flight.extend_from_slice(&shd_msg);

        write_tls_record(&mut stream, REC_HANDSHAKE, &server_flight)?;

        // 5. Read ClientKeyExchange
        let (cke_type, cke_body, cke_raw) = hs_reader.read_message(&mut stream)?;
        if cke_type != HS_CLIENT_KEY_EXCHANGE {
            return Err(format!("Expected ClientKeyExchange (16), got {cke_type}"));
        }
        transcript.extend_from_slice(&cke_raw);

        let (peer_psk_id, peer_ecdh_pub) = parse_client_key_exchange(&cke_body, suite.uses_ecdhe())?;
        if !expected_psk_id.is_empty() && peer_psk_id != expected_psk_id {
            logs.push(format!(
                "  Note: peer sent PSK identity '{}' (expected '{}') — proceeding with configured PSK key.",
                String::from_utf8_lossy(&peer_psk_id),
                String::from_utf8_lossy(expected_psk_id)
            ));
        }

        let pms = Zeroizing::new(compute_pre_master_secret(
            suite,
            ecdhe_secret,
            peer_ecdh_pub.as_deref(),
            psk_key,
        )?);
        let master_secret = Zeroizing::new(derive_master_secret(
            &pms,
            &ch.client_random,
            &server_random,
            use_ems,
            &transcript,
        ));
        drop(pms);
        let mut keys = derive_record_keys(suite, use_etm, TlsRole::Server, &master_secret, &ch.client_random, &server_random);

        // 6. Expect ChangeCipherSpec from client
        let (ccs_type, ccs_body) = read_tls_record(&mut stream)?;
        if ccs_type == REC_ALERT {
            return Err(format_alert(&ccs_body));
        }
        if ccs_type != REC_CHANGE_CIPHER_SPEC || ccs_body != [1u8] {
            return Err(format!("Expected ChangeCipherSpec, got type={ccs_type} len={}", ccs_body.len()));
        }

        // 7. Read encrypted Client Finished
        let (fin_rec_type, fin_rec_ct) = read_tls_record(&mut stream)?;
        if fin_rec_type == REC_ALERT {
            return Err(format_alert(&fin_rec_ct));
        }
        if fin_rec_type != REC_HANDSHAKE {
            return Err(format!("Expected encrypted Handshake(Finished), got record type {fin_rec_type}"));
        }
        let fin_plain = Zeroizing::new(decrypt_record(&mut keys, REC_HANDSHAKE, &fin_rec_ct)?);
        if fin_plain.len() != 16 || fin_plain[0] != HS_FINISHED || fin_plain[1..4] != [0, 0, 12] {
            return Err(format!("Malformed client Finished message (len={})", fin_plain.len()));
        }
        let expected_client_verify = compute_verify_data(&master_secret, b"client finished", &transcript);
        if !ct_eq(&fin_plain[4..16], &expected_client_verify) {
            return Err("TLS client Finished verify_data mismatch (wrong PSK key?)".to_string());
        }
        transcript.extend_from_slice(&fin_plain);

        // 8. Send Server ChangeCipherSpec + encrypted Server Finished
        write_tls_record(&mut stream, REC_CHANGE_CIPHER_SPEC, &[1u8])?;
        let server_verify = compute_verify_data(&master_secret, b"server finished", &transcript);
        drop(master_secret);
        let server_fin = Zeroizing::new(wrap_handshake(HS_FINISHED, &server_verify));
        let enc_fin = encrypt_record(&mut keys, REC_HANDSHAKE, &server_fin)?;
        write_tls_record(&mut stream, REC_HANDSHAKE, &enc_fin)?;

        logs.push(format!("  TLS 1.2 PSK handshake OK (Role=Server, Suite={})!", suite.name()));
        Ok(Self {
            stream,
            role: TlsRole::Server,
            suite,
            keys,
        })
    }

    pub(crate) fn connect_with_suites(
        mut stream: TcpStream,
        psk_id: &[u8],
        psk_key: &[u8],
        suites: &[CipherSuite],
        offer_ems: bool,
        offer_etm: bool,
        logs: &mut Vec<String>,
    ) -> Result<Self, String> {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let client_random = random_bytes_32()?;
        let mut transcript = Vec::with_capacity(512);

        // 1. Send ClientHello
        let ch_body = build_client_hello(&client_random, suites, offer_ems, offer_etm);
        let ch_msg = wrap_handshake(HS_CLIENT_HELLO, &ch_body);
        transcript.extend_from_slice(&ch_msg);
        write_tls_record(&mut stream, REC_HANDSHAKE, &ch_msg)?;

        let mut hs_reader = HandshakeReader::new();

        // 2. Read ServerHello
        let (sh_type, sh_body, sh_raw) = hs_reader.read_message(&mut stream)?;
        if sh_type != HS_SERVER_HELLO {
            return Err(format!("Expected ServerHello (2), got handshake type {sh_type}"));
        }
        transcript.extend_from_slice(&sh_raw);
        let sh = parse_server_hello(&sh_body)?;
        let suite = CipherSuite::from_id(sh.cipher_suite)
            .filter(|s| suites.contains(s))
            .ok_or_else(|| format!("Server chose unoffered or unsupported cipher suite 0x{:04X}", sh.cipher_suite))?;
        let use_ems = offer_ems && sh.has_extended_master_secret;
        let use_etm = offer_etm && sh.has_encrypt_then_mac && !suite.is_gcm();

        logs.push(format!(
            "  ServerHello OK: {} (0x{:04X}) | EMS={use_ems} | EtM={use_etm}",
            suite.name(),
            suite.id()
        ));

        // 3. Read ServerKeyExchange (at most once; required for ECDHE_PSK, optional for plain PSK) & ServerHelloDone
        let mut server_ecdh_pub: Option<Vec<u8>> = None;
        let mut saw_ske = false;
        loop {
            let (mt, body, raw) = hs_reader.read_message(&mut stream)?;
            transcript.extend_from_slice(&raw);
            match mt {
                HS_SERVER_KEY_EXCHANGE => {
                    if saw_ske {
                        return Err("Duplicate ServerKeyExchange message".to_string());
                    }
                    saw_ske = true;
                    if suite.uses_ecdhe() {
                        server_ecdh_pub = Some(parse_server_key_exchange_ecdhe_psk(&body)?);
                    }
                }
                HS_SERVER_HELLO_DONE => {
                    if !body.is_empty() {
                        return Err(format!("Malformed ServerHelloDone (expected empty body, got {}B)", body.len()));
                    }
                    break;
                }
                other => {
                    return Err(format!("Unexpected handshake message {other} before ServerHelloDone"));
                }
            }
        }

        // 4. Send ClientKeyExchange
        let mut cke_body = Vec::with_capacity(2 + psk_id.len() + 66);
        cke_body.extend_from_slice(&(psk_id.len() as u16).to_be_bytes());
        cke_body.extend_from_slice(psk_id);

        let ecdhe_secret = if suite.uses_ecdhe() {
            if server_ecdh_pub.is_none() {
                return Err("Server omitted ServerKeyExchange for ECDHE_PSK suite".to_string());
            }
            let secret = EphemeralSecret::random(&mut rand_core::OsRng);
            let pub_key = PublicKey::from(&secret);
            let pt = pub_key.to_encoded_point(false);
            let pt_bytes = pt.as_bytes();
            cke_body.push(pt_bytes.len() as u8);
            cke_body.extend_from_slice(pt_bytes);
            Some(secret)
        } else {
            None
        };

        let cke_msg = wrap_handshake(HS_CLIENT_KEY_EXCHANGE, &cke_body);
        transcript.extend_from_slice(&cke_msg);
        write_tls_record(&mut stream, REC_HANDSHAKE, &cke_msg)?;

        let pms = Zeroizing::new(compute_pre_master_secret(
            suite,
            ecdhe_secret,
            server_ecdh_pub.as_deref(),
            psk_key,
        )?);
        let master_secret = Zeroizing::new(derive_master_secret(
            &pms,
            &client_random,
            &sh.server_random,
            use_ems,
            &transcript,
        ));
        drop(pms);
        let mut keys = derive_record_keys(suite, use_etm, TlsRole::Client, &master_secret, &client_random, &sh.server_random);

        // 5. Send ChangeCipherSpec + encrypted Client Finished
        write_tls_record(&mut stream, REC_CHANGE_CIPHER_SPEC, &[1u8])?;
        let client_verify = compute_verify_data(&master_secret, b"client finished", &transcript);
        let client_fin = Zeroizing::new(wrap_handshake(HS_FINISHED, &client_verify));
        let enc_fin = encrypt_record(&mut keys, REC_HANDSHAKE, &client_fin)?;
        write_tls_record(&mut stream, REC_HANDSHAKE, &enc_fin)?;
        transcript.extend_from_slice(&client_fin);

        // 6. Expect Server ChangeCipherSpec + encrypted Server Finished
        let (ccs_type, ccs_body) = read_tls_record(&mut stream)?;
        if ccs_type == REC_ALERT {
            return Err(format_alert(&ccs_body));
        }
        if ccs_type != REC_CHANGE_CIPHER_SPEC || ccs_body != [1u8] {
            return Err(format!("Expected server ChangeCipherSpec, got type={ccs_type}"));
        }

        let (fin_rec_type, fin_rec_ct) = read_tls_record(&mut stream)?;
        if fin_rec_type == REC_ALERT {
            return Err(format_alert(&fin_rec_ct));
        }
        if fin_rec_type != REC_HANDSHAKE {
            return Err(format!("Expected server encrypted Finished, got record type {fin_rec_type}"));
        }
        let fin_plain = Zeroizing::new(decrypt_record(&mut keys, REC_HANDSHAKE, &fin_rec_ct)?);
        if fin_plain.len() != 16 || fin_plain[0] != HS_FINISHED || fin_plain[1..4] != [0, 0, 12] {
            return Err(format!("Malformed server Finished (len={})", fin_plain.len()));
        }
        let expected_server_verify = compute_verify_data(&master_secret, b"server finished", &transcript);
        drop(master_secret);
        if !ct_eq(&fin_plain[4..16], &expected_server_verify) {
            return Err("TLS server Finished verify_data mismatch".to_string());
        }

        logs.push(format!("  TLS 1.2 PSK handshake OK (Role=Client, Suite={})!", suite.name()));
        Ok(Self {
            stream,
            role: TlsRole::Client,
            suite,
            keys,
        })
    }

    pub fn set_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.stream.set_read_timeout(dur);
    }

    pub fn write_app_data(&mut self, data: &[u8]) -> Result<(), String> {
        // Chunk safely under 4096 bytes (respects mbedTLS MAX_FRAG_LEN_4096 / 1024)
        for chunk in data.chunks(1024) {
            let ct = encrypt_record(&mut self.keys, REC_APPLICATION_DATA, chunk)?;
            write_tls_record(&mut self.stream, REC_APPLICATION_DATA, &ct)?;
        }
        Ok(())
    }

    /// Read at least one decrypted TLS application-data chunk.
    pub fn read_app_data(&mut self) -> Result<Vec<u8>, String> {
        let mut empty_app_records = 0usize;
        loop {
            let (rec_type, ct) = read_tls_record(&mut self.stream)?;
            let plain = decrypt_record(&mut self.keys, rec_type, &ct)?;
            match rec_type {
                REC_APPLICATION_DATA => {
                    if !plain.is_empty() {
                        return Ok(plain);
                    }
                    empty_app_records += 1;
                    if empty_app_records > 8 {
                        return Err("Peer sent too many consecutive empty TLS ApplicationData records".to_string());
                    }
                }
                REC_ALERT => {
                    if plain.len() >= 2 && plain[1] == 0 {
                        // close_notify
                        return Ok(Vec::new());
                    }
                    return Err(format_alert(&plain));
                }
                other => {
                    return Err(format!("Unexpected post-handshake TLS record type {other}"));
                }
            }
        }
    }

    /// Gracefully send TLS `close_notify` alert.
    pub fn close(mut self) {
        if let Ok(ct) = encrypt_record(&mut self.keys, REC_ALERT, &[1u8, 0u8]) {
            let _ = write_tls_record(&mut self.stream, REC_ALERT, &ct);
        }
    }
}

// =========================================================================
// HANDSHAKE MESSAGE PARSERS & BUILDERS
// =========================================================================

struct HandshakeReader {
    buf: Vec<u8>,
}

impl HandshakeReader {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn push_bytes(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    fn read_message(&mut self, stream: &mut TcpStream) -> Result<(u8, Vec<u8>, Vec<u8>), String> {
        loop {
            if self.buf.len() >= 4 {
                let msg_type = self.buf[0];
                let len = ((self.buf[1] as usize) << 16)
                    | ((self.buf[2] as usize) << 8)
                    | (self.buf[3] as usize);
                if len > 65536 {
                    return Err(format!("TLS handshake message too large: {len}"));
                }
                if self.buf.len() >= 4 + len {
                    let raw = self.buf[..4 + len].to_vec();
                    let body = self.buf[4..4 + len].to_vec();
                    self.buf.drain(..4 + len);
                    return Ok((msg_type, body, raw));
                }
            }
            let (rec_type, rec_body) = read_tls_record(stream)?;
            if rec_type == REC_ALERT {
                return Err(format_alert(&rec_body));
            }
            if rec_type != REC_HANDSHAKE {
                return Err(format!("Expected Handshake record (22), got {rec_type}"));
            }
            self.buf.extend_from_slice(&rec_body);
        }
    }
}

struct ParsedClientHello {
    client_random: [u8; 32],
    cipher_suites: Vec<u16>,
    has_reneg_info: bool,
    has_extended_master_secret: bool,
    has_encrypt_then_mac: bool,
    has_ec_point_formats: bool,
}

fn parse_client_hello(body: &[u8]) -> Result<ParsedClientHello, String> {
    if body.len() < 38 {
        return Err("ClientHello too short".to_string());
    }
    if body[0] != 0x03 || body[1] < 0x03 {
        return Err(format!(
            "ClientHello unsupported TLS version 0x{:02X}{:02X}",
            body[0], body[1]
        ));
    }
    let mut off = 2; // legacy_version
    let mut client_random = [0u8; 32];
    client_random.copy_from_slice(&body[off..off + 32]);
    off += 32;

    let sid_len = body[off] as usize;
    off += 1;
    if off + sid_len + 2 > body.len() {
        return Err("ClientHello truncated in session_id".to_string());
    }
    off += sid_len;

    let cs_len = u16::from_be_bytes([body[off], body[off + 1]]) as usize;
    off += 2;
    if cs_len == 0 || !cs_len.is_multiple_of(2) || off + cs_len + 1 > body.len() {
        return Err("ClientHello truncated in cipher_suites".to_string());
    }
    let mut cipher_suites = Vec::with_capacity(cs_len / 2);
    for chunk in body[off..off + cs_len].as_chunks::<2>().0 {
        cipher_suites.push(u16::from_be_bytes(*chunk));
    }
    off += cs_len;

    let comp_len = body[off] as usize;
    off += 1;
    if comp_len == 0 || off + comp_len > body.len() {
        return Err("ClientHello truncated in compression_methods".to_string());
    }
    if !body[off..off + comp_len].contains(&0) {
        return Err("ClientHello omitted null compression method".to_string());
    }
    off += comp_len;

    let mut has_reneg_info = false;
    let mut has_extended_master_secret = false;
    let mut has_encrypt_then_mac = false;
    let mut has_ec_point_formats = false;

    if off < body.len() {
        if off + 2 > body.len() {
            return Err("ClientHello truncated extensions length".to_string());
        }
        let ext_total = u16::from_be_bytes([body[off], body[off + 1]]) as usize;
        off += 2;
        if off + ext_total != body.len() {
            return Err("ClientHello extensions length mismatch".to_string());
        }
        let end = off + ext_total;
        while off < end {
            if off + 4 > end {
                return Err("ClientHello truncated extension header".to_string());
            }
            let ext_type = u16::from_be_bytes([body[off], body[off + 1]]);
            let ext_len = u16::from_be_bytes([body[off + 2], body[off + 3]]) as usize;
            off += 4;
            if off + ext_len > end {
                return Err("ClientHello truncated extension body".to_string());
            }
            match ext_type {
                EXT_RENEGOTIATION_INFO => has_reneg_info = true,
                EXT_EXTENDED_MASTER_SECRET => has_extended_master_secret = true,
                EXT_ENCRYPT_THEN_MAC => has_encrypt_then_mac = true,
                EXT_EC_POINT_FORMATS => has_ec_point_formats = true,
                _ => {}
            }
            off += ext_len;
        }
    }

    Ok(ParsedClientHello {
        client_random,
        cipher_suites,
        has_reneg_info,
        has_extended_master_secret,
        has_encrypt_then_mac,
        has_ec_point_formats,
    })
}

fn build_client_hello(
    client_random: &[u8; 32],
    suites: &[CipherSuite],
    offer_ems: bool,
    offer_etm: bool,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(128);
    body.extend_from_slice(&[0x03, 0x03]); // TLS 1.2
    body.extend_from_slice(client_random);
    body.push(0); // session_id len = 0

    let cs_bytes = (suites.len() + 1) * 2;
    body.extend_from_slice(&(cs_bytes as u16).to_be_bytes());
    for s in suites {
        body.extend_from_slice(&s.id().to_be_bytes());
    }
    body.extend_from_slice(&SCSV_EMPTY_RENEGOTIATION.to_be_bytes());

    body.push(1); // compression methods len = 1
    body.push(0); // null compression

    let mut exts = Vec::with_capacity(48);
    // supported_groups: secp256r1 (0x0017)
    exts.extend_from_slice(&EXT_SUPPORTED_GROUPS.to_be_bytes());
    exts.extend_from_slice(&4u16.to_be_bytes());
    exts.extend_from_slice(&2u16.to_be_bytes());
    exts.extend_from_slice(&CURVE_SECP256R1.to_be_bytes());
    // ec_point_formats: uncompressed (0)
    exts.extend_from_slice(&EXT_EC_POINT_FORMATS.to_be_bytes());
    exts.extend_from_slice(&2u16.to_be_bytes());
    exts.push(1);
    exts.push(0);
    if offer_ems {
        exts.extend_from_slice(&EXT_EXTENDED_MASTER_SECRET.to_be_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
    }
    if offer_etm {
        exts.extend_from_slice(&EXT_ENCRYPT_THEN_MAC.to_be_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
    }

    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);
    body
}

fn build_server_hello(
    server_random: &[u8; 32],
    suite: CipherSuite,
    include_reneg: bool,
    include_ems: bool,
    include_etm: bool,
    include_ec_fmt: bool,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(96);
    body.extend_from_slice(&[0x03, 0x03]); // TLS 1.2
    body.extend_from_slice(server_random);
    body.push(0); // session_id len = 0
    body.extend_from_slice(&suite.id().to_be_bytes());
    body.push(0); // compression = null

    let mut exts = Vec::with_capacity(32);
    if include_reneg {
        exts.extend_from_slice(&EXT_RENEGOTIATION_INFO.to_be_bytes());
        exts.extend_from_slice(&1u16.to_be_bytes());
        exts.push(0);
    }
    if include_ems {
        exts.extend_from_slice(&EXT_EXTENDED_MASTER_SECRET.to_be_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
    }
    if include_etm {
        exts.extend_from_slice(&EXT_ENCRYPT_THEN_MAC.to_be_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
    }
    if include_ec_fmt {
        exts.extend_from_slice(&EXT_EC_POINT_FORMATS.to_be_bytes());
        exts.extend_from_slice(&2u16.to_be_bytes());
        exts.push(1);
        exts.push(0);
    }
    if !exts.is_empty() {
        body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
        body.extend_from_slice(&exts);
    }
    body
}

struct ParsedServerHello {
    server_random: [u8; 32],
    cipher_suite: u16,
    has_extended_master_secret: bool,
    has_encrypt_then_mac: bool,
}

fn parse_server_hello(body: &[u8]) -> Result<ParsedServerHello, String> {
    if body.len() < 38 {
        return Err("ServerHello too short".to_string());
    }
    if body[0] != 0x03 || body[1] != 0x03 {
        return Err(format!("Server chose unsupported TLS version 0x{:02X}{:02X}", body[0], body[1]));
    }
    let mut off = 2;
    let mut server_random = [0u8; 32];
    server_random.copy_from_slice(&body[off..off + 32]);
    off += 32;

    let sid_len = body[off] as usize;
    off += 1;
    if off + sid_len + 3 > body.len() {
        return Err("ServerHello truncated".to_string());
    }
    off += sid_len;

    let cipher_suite = u16::from_be_bytes([body[off], body[off + 1]]);
    off += 2;
    let comp = body[off];
    if comp != 0 {
        return Err(format!("Server chose unsupported compression method {comp}"));
    }
    off += 1;

    let mut has_extended_master_secret = false;
    let mut has_encrypt_then_mac = false;

    if off < body.len() {
        if off + 2 > body.len() {
            return Err("ServerHello truncated extensions length".to_string());
        }
        let ext_total = u16::from_be_bytes([body[off], body[off + 1]]) as usize;
        off += 2;
        if off + ext_total != body.len() {
            return Err("ServerHello extensions length mismatch".to_string());
        }
        let end = off + ext_total;
        while off < end {
            if off + 4 > end {
                return Err("ServerHello truncated extension header".to_string());
            }
            let ext_type = u16::from_be_bytes([body[off], body[off + 1]]);
            let ext_len = u16::from_be_bytes([body[off + 2], body[off + 3]]) as usize;
            off += 4;
            if off + ext_len > end {
                return Err("ServerHello truncated extension body".to_string());
            }
            match ext_type {
                EXT_EXTENDED_MASTER_SECRET => has_extended_master_secret = true,
                EXT_ENCRYPT_THEN_MAC => has_encrypt_then_mac = true,
                _ => {}
            }
            off += ext_len;
        }
    }

    Ok(ParsedServerHello {
        server_random,
        cipher_suite,
        has_extended_master_secret,
        has_encrypt_then_mac,
    })
}

fn parse_server_key_exchange_ecdhe_psk(body: &[u8]) -> Result<Vec<u8>, String> {
    if body.len() < 2 {
        return Err("ServerKeyExchange too short".to_string());
    }
    let hint_len = u16::from_be_bytes([body[0], body[1]]) as usize;
    let off = 2 + hint_len;
    if off + 4 > body.len() {
        return Err("ServerKeyExchange truncated before ECDH params".to_string());
    }
    let curve_type = body[off];
    let named_curve = u16::from_be_bytes([body[off + 1], body[off + 2]]);
    let pt_len = body[off + 3] as usize;
    if curve_type != 3 || named_curve != CURVE_SECP256R1 {
        return Err(format!(
            "Unsupported ECDHE curve in ServerKeyExchange: type={curve_type} curve=0x{named_curve:04X}"
        ));
    }
    if pt_len == 0 || off + 4 + pt_len != body.len() {
        return Err("ServerKeyExchange invalid EC public point length".to_string());
    }
    Ok(body[off + 4..off + 4 + pt_len].to_vec())
}

fn parse_client_key_exchange(body: &[u8], uses_ecdhe: bool) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    if body.len() < 2 {
        return Err("ClientKeyExchange too short".to_string());
    }
    let id_len = u16::from_be_bytes([body[0], body[1]]) as usize;
    if 2 + id_len > body.len() {
        return Err("ClientKeyExchange truncated in psk_identity".to_string());
    }
    let psk_id = body[2..2 + id_len].to_vec();
    let off = 2 + id_len;
    if uses_ecdhe {
        if off + 1 > body.len() {
            return Err("ClientKeyExchange missing ECDH public key".to_string());
        }
        let pt_len = body[off] as usize;
        if pt_len == 0 || off + 1 + pt_len != body.len() {
            return Err("ClientKeyExchange invalid ECDH public key length".to_string());
        }
        Ok((psk_id, Some(body[off + 1..off + 1 + pt_len].to_vec())))
    } else {
        if off != body.len() {
            return Err("ClientKeyExchange has unexpected trailing bytes".to_string());
        }
        Ok((psk_id, None))
    }
}

fn wrap_handshake(msg_type: u8, body: &[u8]) -> Vec<u8> {
    let len = body.len();
    let mut out = Vec::with_capacity(4 + len);
    out.push(msg_type);
    out.push(((len >> 16) & 0xFF) as u8);
    out.push(((len >> 8) & 0xFF) as u8);
    out.push((len & 0xFF) as u8);
    out.extend_from_slice(body);
    out
}

// =========================================================================
// KEY DERIVATION (RFC 4279, RFC 5246, RFC 5489, RFC 7627)
// =========================================================================

fn compute_pre_master_secret(
    suite: CipherSuite,
    ecdhe_secret: Option<EphemeralSecret>,
    peer_ecdh_pub: Option<&[u8]>,
    psk: &[u8],
) -> Result<Vec<u8>, String> {
    if suite.uses_ecdhe() {
        let secret = ecdhe_secret.ok_or_else(|| "Missing local ECDHE secret".to_string())?;
        let peer_bytes = peer_ecdh_pub.ok_or_else(|| "Missing peer ECDH public key".to_string())?;
        let peer_pub = PublicKey::from_sec1_bytes(peer_bytes)
            .map_err(|_| "Invalid P-256 SEC1 public point from peer".to_string())?;
        let shared = secret.diffie_hellman(&peer_pub);
        let z = shared.raw_secret_bytes();
        let mut pms = Vec::with_capacity(2 + z.len() + 2 + psk.len());
        pms.extend_from_slice(&(z.len() as u16).to_be_bytes());
        pms.extend_from_slice(z.as_slice());
        pms.extend_from_slice(&(psk.len() as u16).to_be_bytes());
        pms.extend_from_slice(psk);
        Ok(pms)
    } else {
        // RFC 4279 §2: uint16(N) || zeros[N] || uint16(N) || psk[N]
        let n = psk.len();
        let mut pms = Vec::with_capacity(4 + 2 * n);
        pms.extend_from_slice(&(n as u16).to_be_bytes());
        pms.resize(2 + n, 0u8);
        pms.extend_from_slice(&(n as u16).to_be_bytes());
        pms.extend_from_slice(psk);
        Ok(pms)
    }
}

fn prf_sha256(secret: &[u8], label: &[u8], seed: &[u8], out_len: usize) -> Zeroizing<Vec<u8>> {
    let mut full_seed = Vec::with_capacity(label.len() + seed.len());
    full_seed.extend_from_slice(label);
    full_seed.extend_from_slice(seed);

    let mut out = Zeroizing::new(Vec::with_capacity(out_len + 32));
    let mut a = hmac_sha256(secret, &full_seed);
    let mut input = Vec::with_capacity(32 + full_seed.len());
    while out.len() < out_len {
        input.clear();
        input.extend_from_slice(&a);
        input.extend_from_slice(&full_seed);
        let mut block = hmac_sha256(secret, &input);
        out.extend_from_slice(&block);
        block.zeroize();
        a = hmac_sha256(secret, &a);
    }
    a.zeroize();
    input.zeroize();
    out.truncate(out_len);
    out
}

fn derive_master_secret(
    pms: &[u8],
    client_random: &[u8; 32],
    server_random: &[u8; 32],
    use_ems: bool,
    transcript: &[u8],
) -> [u8; 48] {
    let bytes = if use_ems {
        let session_hash = Sha256::digest(transcript);
        prf_sha256(pms, b"extended master secret", &session_hash, 48)
    } else {
        let mut seed = [0u8; 64];
        seed[..32].copy_from_slice(client_random);
        seed[32..64].copy_from_slice(server_random);
        prf_sha256(pms, b"master secret", &seed, 48)
    };
    let mut ms = [0u8; 48];
    ms.copy_from_slice(&bytes);
    ms
}

fn derive_record_keys(
    suite: CipherSuite,
    encrypt_then_mac: bool,
    role: TlsRole,
    master_secret: &[u8; 48],
    client_random: &[u8; 32],
    server_random: &[u8; 32],
) -> RecordKeys {
    let mut seed = [0u8; 64];
    seed[..32].copy_from_slice(server_random);
    seed[32..64].copy_from_slice(client_random);

    let mac_len = suite.mac_len();
    let iv_len = if suite.is_gcm() { 4 } else { 0 };
    let total = 2 * mac_len + 32 + 2 * iv_len;
    let kb = prf_sha256(master_secret, b"key expansion", &seed, total);

    let mut off = 0;
    let client_mac = kb[off..off + mac_len].to_vec();
    off += mac_len;
    let server_mac = kb[off..off + mac_len].to_vec();
    off += mac_len;

    let mut client_key = [0u8; 16];
    client_key.copy_from_slice(&kb[off..off + 16]);
    off += 16;
    let mut server_key = [0u8; 16];
    server_key.copy_from_slice(&kb[off..off + 16]);
    off += 16;

    let mut client_iv = [0u8; 4];
    let mut server_iv = [0u8; 4];
    if iv_len == 4 {
        client_iv.copy_from_slice(&kb[off..off + 4]);
        off += 4;
        server_iv.copy_from_slice(&kb[off..off + 4]);
    }
    drop(kb);

    let out = match role {
        TlsRole::Client => RecordKeys {
            suite,
            encrypt_then_mac,
            write_key: client_key,
            read_key: server_key,
            write_mac_key: client_mac,
            read_mac_key: server_mac,
            write_iv: client_iv,
            read_iv: server_iv,
            write_seq: 0,
            read_seq: 0,
        },
        TlsRole::Server => RecordKeys {
            suite,
            encrypt_then_mac,
            write_key: server_key,
            read_key: client_key,
            write_mac_key: server_mac,
            read_mac_key: client_mac,
            write_iv: server_iv,
            read_iv: client_iv,
            write_seq: 0,
            read_seq: 0,
        },
    };
    client_key.zeroize();
    server_key.zeroize();
    client_iv.zeroize();
    server_iv.zeroize();
    out
}

fn compute_verify_data(master_secret: &[u8; 48], label: &[u8], transcript: &[u8]) -> [u8; 12] {
    let hash = Sha256::digest(transcript);
    let bytes = prf_sha256(master_secret, label, &hash, 12);
    let mut out = [0u8; 12];
    out.copy_from_slice(&bytes);
    out
}

// =========================================================================
// TLS 1.2 RECORD ENCRYPTION / DECRYPTION
// =========================================================================

fn compute_record_mac(suite: CipherSuite, mac_key: &[u8], seq: u64, rec_type: u8, payload: &[u8]) -> Vec<u8> {
    let mut mac_input = Vec::with_capacity(13 + payload.len());
    mac_input.extend_from_slice(&seq.to_be_bytes());
    mac_input.push(rec_type);
    mac_input.extend_from_slice(&[0x03, 0x03]);
    mac_input.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    mac_input.extend_from_slice(payload);

    match suite {
        CipherSuite::EcdhePskAes128CbcSha256 | CipherSuite::PskAes128CbcSha256 => {
            hmac_sha256(mac_key, &mac_input).to_vec()
        }
        CipherSuite::EcdhePskAes128CbcSha | CipherSuite::PskAes128CbcSha => {
            hmac_sha1(mac_key, &mac_input).to_vec()
        }
        CipherSuite::PskAes128GcmSha256 | CipherSuite::EcdhePskAes128GcmSha256 => Vec::new(),
    }
}

fn encrypt_record(keys: &mut RecordKeys, rec_type: u8, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let seq = keys.write_seq;
    keys.write_seq = keys
        .write_seq
        .checked_add(1)
        .ok_or_else(|| "TLS write sequence number overflow".to_string())?;

    if keys.suite.is_gcm() {
        let explicit_nonce = seq.to_be_bytes();
        let mut nonce12 = [0u8; 12];
        nonce12[..4].copy_from_slice(&keys.write_iv);
        nonce12[4..12].copy_from_slice(&explicit_nonce);

        let mut aad = [0u8; 13];
        aad[..8].copy_from_slice(&seq.to_be_bytes());
        aad[8] = rec_type;
        aad[9] = 0x03;
        aad[10] = 0x03;
        aad[11..13].copy_from_slice(&(plaintext.len() as u16).to_be_bytes());

        let cipher = Aes128Gcm::new((&keys.write_key).into());
        let ct_and_tag = cipher
            .encrypt(Nonce::from_slice(&nonce12), Payload { msg: plaintext, aad: &aad })
            .map_err(|_| "TLS AES-GCM encrypt failed".to_string())?;
        let mut out = Vec::with_capacity(8 + ct_and_tag.len());
        out.extend_from_slice(&explicit_nonce);
        out.extend_from_slice(&ct_and_tag);
        return Ok(out);
    }

    let iv = random_bytes_16()?;
    if keys.encrypt_then_mac {
        // RFC 7366: pad(plaintext) -> AES-CBC -> IV || CT || MAC(seq || type || 0303 || len(IV||CT) || IV || CT)
        let mut padded = Zeroizing::new(plaintext.to_vec());
        append_tls_cbc_padding(&mut padded);
        let ct = Aes128CbcEnc::new((&keys.write_key).into(), (&iv).into())
            .encrypt_padded_vec_mut::<NoPadding>(&padded);
        let mut enc_frag = Vec::with_capacity(16 + ct.len() + keys.suite.mac_len());
        enc_frag.extend_from_slice(&iv);
        enc_frag.extend_from_slice(&ct);
        let mac = compute_record_mac(keys.suite, &keys.write_mac_key, seq, rec_type, &enc_frag);
        enc_frag.extend_from_slice(&mac);
        Ok(enc_frag)
    } else {
        // RFC 5246: MAC(plaintext) -> pad(plaintext || MAC) -> AES-CBC -> IV || CT
        let mac = compute_record_mac(keys.suite, &keys.write_mac_key, seq, rec_type, plaintext);
        let mut buf = Zeroizing::new(Vec::with_capacity(plaintext.len() + mac.len() + 16));
        buf.extend_from_slice(plaintext);
        buf.extend_from_slice(&mac);
        append_tls_cbc_padding(&mut buf);
        let ct = Aes128CbcEnc::new((&keys.write_key).into(), (&iv).into())
            .encrypt_padded_vec_mut::<NoPadding>(&buf);
        let mut out = Vec::with_capacity(16 + ct.len());
        out.extend_from_slice(&iv);
        out.extend_from_slice(&ct);
        Ok(out)
    }
}

fn decrypt_record(keys: &mut RecordKeys, rec_type: u8, body: &[u8]) -> Result<Vec<u8>, String> {
    let seq = keys.read_seq;
    keys.read_seq = keys
        .read_seq
        .checked_add(1)
        .ok_or_else(|| "TLS read sequence number overflow".to_string())?;

    if keys.suite.is_gcm() {
        if body.len() < 8 + 16 {
            return Err("TLS record authentication failed".to_string());
        }
        let mut nonce12 = [0u8; 12];
        nonce12[..4].copy_from_slice(&keys.read_iv);
        nonce12[4..12].copy_from_slice(&body[..8]);
        let ct_and_tag = &body[8..];
        let plain_len = ct_and_tag.len() - 16;

        let mut aad = [0u8; 13];
        aad[..8].copy_from_slice(&seq.to_be_bytes());
        aad[8] = rec_type;
        aad[9] = 0x03;
        aad[10] = 0x03;
        aad[11..13].copy_from_slice(&(plain_len as u16).to_be_bytes());

        let cipher = Aes128Gcm::new((&keys.read_key).into());
        return cipher
            .decrypt(Nonce::from_slice(&nonce12), Payload { msg: ct_and_tag, aad: &aad })
            .map_err(|_| "TLS record authentication failed".to_string());
    }

    let mac_len = keys.suite.mac_len();
    if keys.encrypt_then_mac {
        if body.len() < 16 + 16 + mac_len {
            return Err("TLS record authentication failed".to_string());
        }
        let mac_pos = body.len() - mac_len;
        let enc_frag = &body[..mac_pos];
        let got_mac = &body[mac_pos..];
        let exp_mac = compute_record_mac(keys.suite, &keys.read_mac_key, seq, rec_type, enc_frag);
        if !ct_eq(got_mac, &exp_mac) {
            return Err("TLS record authentication failed".to_string());
        }
        let iv: &[u8; 16] = enc_frag[..16].try_into().unwrap();
        let ct = &enc_frag[16..];
        if ct.is_empty() || !ct.len().is_multiple_of(16) {
            return Err("TLS record authentication failed".to_string());
        }
        let dec = Zeroizing::new(
            Aes128CbcDec::new((&keys.read_key).into(), iv.into())
                .decrypt_padded_vec_mut::<NoPadding>(ct)
                .map_err(|_| "TLS record authentication failed".to_string())?,
        );
        let (plain_len, pad_ok) = inspect_tls_cbc_padding_ct(&dec, 0);
        if !pad_ok {
            return Err("TLS record authentication failed".to_string());
        }
        Ok(dec[..plain_len].to_vec())
    } else {
        // Constant-time MAC-then-Pad verification: always compute MAC even if padding is invalid
        // and return a single unified error so no padding oracle can distinguish padding vs MAC.
        if body.len() < 16 + 16 || !(body.len() - 16).is_multiple_of(16) {
            return Err("TLS record authentication failed".to_string());
        }
        let iv: &[u8; 16] = body[..16].try_into().unwrap();
        let ct = &body[16..];
        let dec = Zeroizing::new(
            Aes128CbcDec::new((&keys.read_key).into(), iv.into())
                .decrypt_padded_vec_mut::<NoPadding>(ct)
                .map_err(|_| "TLS record authentication failed".to_string())?,
        );
        if dec.len() < mac_len + 1 {
            return Err("TLS record authentication failed".to_string());
        }
        let (unpadded_len, pad_ok) = inspect_tls_cbc_padding_ct(&dec, mac_len);
        let split = if pad_ok {
            unpadded_len - mac_len
        } else {
            dec.len() - mac_len
        };
        let plain = &dec[..split];
        let got_mac = &dec[split..split + mac_len];
        let exp_mac = compute_record_mac(keys.suite, &keys.read_mac_key, seq, rec_type, plain);
        let mac_ok = ct_eq(got_mac, &exp_mac);
        if !(pad_ok & mac_ok) {
            return Err("TLS record authentication failed".to_string());
        }
        Ok(plain.to_vec())
    }
}

/// TLS 1.2 CBC padding (RFC 5246 §6.2.3.2):
/// Append `pad_len + 1` bytes each equal to `pad_len` (0..=15) so total length is a multiple of 16.
fn append_tls_cbc_padding(buf: &mut Vec<u8>) {
    let rem = buf.len() % 16;
    let total_pad = 16 - rem; // 1..=16
    let pad_val = (total_pad - 1) as u8; // 0..=15
    buf.resize(buf.len() + total_pad, pad_val);
}

/// Constant-time TLS 1.2 CBC padding validator over the trailing window (`<= 256` bytes).
/// Returns `(unpadded_len, is_valid)` while scanning all candidate bytes unconditionally.
fn inspect_tls_cbc_padding_ct(dec: &[u8], min_remaining: usize) -> (usize, bool) {
    if dec.is_empty() {
        return (0, false);
    }
    let pad_byte = *dec.last().unwrap();
    let total_pad = (pad_byte as usize) + 1;
    let len_ok = total_pad <= dec.len() && (dec.len() - total_pad) >= min_remaining;
    let start = if len_ok { dec.len() - total_pad } else { dec.len() };

    let check_from = dec.len().saturating_sub(256);
    let mut bad = 0u8;
    for (idx, &b) in dec.iter().enumerate().skip(check_from) {
        let in_pad = (idx >= start) as u8;
        let mask = 0u8.wrapping_sub(in_pad);
        bad |= (b ^ pad_byte) & mask;
    }
    let ok = len_ok & (bad == 0);
    (if ok { start } else { 0 }, ok)
}

// =========================================================================
// RECORD I/O & CRYPTO PRIMITIVES
// =========================================================================

fn write_tls_record(stream: &mut TcpStream, rec_type: u8, payload: &[u8]) -> Result<(), String> {
    let rec_len = u16::try_from(payload.len())
        .map_err(|_| format!("TLS record payload too large: {} bytes", payload.len()))?;
    let mut frame = Vec::with_capacity(5 + payload.len());
    frame.push(rec_type);
    frame.extend_from_slice(&[0x03, 0x03]);
    frame.extend_from_slice(&rec_len.to_be_bytes());
    frame.extend_from_slice(payload);
    stream
        .write_all(&frame)
        .map_err(|e| format!("TLS write failed: {e}"))
}

fn read_tls_record(stream: &mut TcpStream) -> Result<(u8, Vec<u8>), String> {
    let mut hdr = [0u8; 5];
    stream
        .read_exact(&mut hdr)
        .map_err(|e| format!("TLS read header failed: {e}"))?;
    let rec_type = hdr[0];
    if hdr[1] != 0x03 {
        return Err(format!("Invalid TLS record version 0x{:02X}{:02X}", hdr[1], hdr[2]));
    }
    let len = u16::from_be_bytes([hdr[3], hdr[4]]) as usize;
    if len > 18432 {
        return Err(format!("TLS record too large: {len}"));
    }
    if len == 0 && rec_type != REC_APPLICATION_DATA {
        return Err(format!("Empty non-application TLS record (type={rec_type})"));
    }
    let mut body = vec![0u8; len];
    stream
        .read_exact(&mut body)
        .map_err(|e| format!("TLS read body ({len}B) failed: {e}"))?;
    Ok((rec_type, body))
}

fn read_exact_or_timeout(stream: &mut TcpStream, buf: &mut [u8]) -> Result<bool, String> {
    let mut filled = 0;
    while filled < buf.len() {
        match stream.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Err("Peer closed TCP connection before TLS handshake".to_string());
                }
                return Err("Peer closed TCP connection mid-header".to_string());
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(format!("Timed out after reading {filled}/{} TLS header bytes", buf.len()));
            }
            Err(e) => return Err(format!("TCP read error during TLS role detection: {e}")),
        }
    }
    Ok(true)
}

fn format_alert(body: &[u8]) -> String {
    if body.len() >= 2 {
        let level = if body[0] == 2 { "fatal" } else { "warning" };
        let desc = match body[1] {
            0 => "close_notify",
            10 => "unexpected_message",
            20 => "bad_record_mac",
            40 => "handshake_failure",
            47 => "illegal_parameter",
            50 => "decode_error",
            51 => "decrypt_error",
            70 => "protocol_version",
            71 => "insufficient_security",
            80 => "internal_error",
            115 => "unknown_psk_identity",
            _ => "other",
        };
        format!("TLS Alert ({level}, code={} {desc})", body[1])
    } else {
        "TLS Alert (malformed)".to_string()
    }
}

fn random_bytes_32() -> Result<[u8; 32], String> {
    csprng_array::<32>()
}

fn random_bytes_16() -> Result<[u8; 16], String> {
    csprng_array::<16>()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

/// Minimal RFC 3174 SHA-1 for legacy TLS 1.2 PSK suites (`0xC035`, `0x008C`).
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64) * 8;
    let mut msg = Zeroizing::new(Vec::with_capacity(data.len() + 72));
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.as_chunks::<64>().0 {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }
    w.zeroize();

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k_block = Zeroizing::new([0u8; 64]);
    if key.len() > 64 {
        let mut h = sha1_digest(key);
        k_block[..20].copy_from_slice(&h);
        h.zeroize();
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Zeroizing::new(Vec::with_capacity(64 + data.len()));
    for &b in k_block.iter() {
        ipad.push(b ^ 0x36);
    }
    ipad.extend_from_slice(data);
    let mut inner = sha1_digest(&ipad);

    let mut opad = Zeroizing::new(Vec::with_capacity(64 + 20));
    for &b in k_block.iter() {
        opad.push(b ^ 0x5C);
    }
    opad.extend_from_slice(&inner);
    inner.zeroize();
    sha1_digest(&opad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn test_sha1_and_hmac_sha1_rfc_vectors() {
        // FIPS 180-4 SHA-1("abc")
        let d = sha1_digest(b"abc");
        let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");

        // RFC 2202 HMAC-SHA1 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        let mac = hmac_sha1(b"Jefe", b"what do ya want for nothing?");
        let mac_hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(mac_hex, "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
    }

    #[test]
    fn test_tls_psk_all_suites_and_extensions_roundtrip() {
        for &suite in &ALL_SUITES {
            for &(ems, etm) in &[(true, true), (true, false), (false, true), (false, false)] {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let addr = listener.local_addr().unwrap();

                let server_handle = thread::spawn(move || {
                    let (sock, _) = listener.accept().unwrap();
                    let mut logs = Vec::new();
                    let mut tls = TlsPskStream::accept_over_stream(sock, b"psk_identity", b"123456", &mut logs)
                        .unwrap_or_else(|e| panic!("Server failed for {suite:?} ems={ems} etm={etm}: {e} | {logs:?}"));
                    assert_eq!(tls.suite(), suite);
                    let req = tls.read_app_data().unwrap();
                    assert_eq!(req, b"hello-tuya-ap-v35");
                    tls.write_app_data(b"ack-ok-0").unwrap();
                    tls.close();
                });

                let sock = TcpStream::connect(addr).unwrap();
                let mut logs = Vec::new();
                let mut cli = TlsPskStream::connect_with_suites(
                    sock,
                    b"psk_identity",
                    b"123456",
                    &[suite],
                    ems,
                    etm,
                    &mut logs,
                )
                .unwrap_or_else(|e| panic!("Client failed for {suite:?} ems={ems} etm={etm}: {e} | {logs:?}"));
                assert_eq!(cli.suite(), suite);
                cli.write_app_data(b"hello-tuya-ap-v35").unwrap();
                let resp = cli.read_app_data().unwrap();
                assert_eq!(resp, b"ack-ok-0");
                cli.close();

                server_handle.join().unwrap();
            }
        }
    }

    #[test]
    fn test_handshake_auto_detects_tuyaopen_bulb_as_tls_client() {
        // Exact TuyaOpen ap_netcfg.c pattern:
        // Bulb is TCP Server (accepts), then immediately runs TLS Client (MBEDTLS_SSL_IS_CLIENT)
        // offering ONLY TLS_ECDHE_PSK_WITH_AES_128_CBC_SHA256 (0xC037)!
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let bulb_handle = thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut logs = Vec::new();
            let mut bulb_tls = TlsPskStream::connect_with_suites(
                sock,
                b"psk_identity",
                b"123456",
                &[CipherSuite::EcdhePskAes128CbcSha256],
                true,
                true,
                &mut logs,
            )
            .expect("Bulb TLS client connect failed");
            let msg = bulb_tls.read_app_data().unwrap();
            assert_eq!(msg, b"FRM_AP_CFG_WF_V40_PAYLOAD");
            bulb_tls.write_app_data(b"BULB_ACK_OK").unwrap();
            bulb_tls.close();
        });

        let sock = TcpStream::connect(addr).unwrap();
        let mut logs = Vec::new();
        let mut pc_tls = TlsPskStream::handshake_auto(sock, b"psk_identity", b"123456", &mut logs)
            .expect("PC auto handshake failed");
        assert_eq!(pc_tls.role(), TlsRole::Server);
        assert_eq!(pc_tls.suite(), CipherSuite::EcdhePskAes128CbcSha256);
        pc_tls.write_app_data(b"FRM_AP_CFG_WF_V40_PAYLOAD").unwrap();
        let reply = pc_tls.read_app_data().unwrap();
        assert_eq!(reply, b"BULB_ACK_OK");
        pc_tls.close();

        bulb_handle.join().unwrap();
    }

    #[test]
    fn test_handshake_auto_detects_bulb_as_tls_server() {
        // Commercial firmware pattern where bulb is BOTH TCP Server AND TLS Server.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let bulb_handle = thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let mut logs = Vec::new();
            let mut bulb_tls = TlsPskStream::accept_over_stream(sock, b"psk_identity", b"123456", &mut logs)
                .expect("Bulb TLS server accept failed");
            let msg = bulb_tls.read_app_data().unwrap();
            assert_eq!(msg, b"WIFI_CFG");
            bulb_tls.write_app_data(b"OK").unwrap();
            bulb_tls.close();
        });

        let sock = TcpStream::connect(addr).unwrap();
        let mut logs = Vec::new();
        let mut pc_tls = TlsPskStream::handshake_auto(sock, b"psk_identity", b"123456", &mut logs)
            .expect("PC auto handshake failed");
        assert_eq!(pc_tls.role(), TlsRole::Client);
        pc_tls.write_app_data(b"WIFI_CFG").unwrap();
        assert_eq!(pc_tls.read_app_data().unwrap(), b"OK");
        pc_tls.close();

        bulb_handle.join().unwrap();
    }

    #[test]
    fn test_tls_psk_hardening_parsers_oracle_and_seq_overflow() {
        // 1. Non-zero compression in ServerHello rejected
        let mut sh_bad_comp = build_server_hello(&[1u8; 32], CipherSuite::PskAes128CbcSha256, false, false, false, false);
        sh_bad_comp[37] = 1; // compression = 1 (invalid)
        assert!(parse_server_hello(&sh_bad_comp).is_err());

        // 2. Trailing bytes in ClientKeyExchange rejected
        let mut cke_extra = vec![0, 2, b'i', b'd', 0xFF];
        assert!(parse_client_key_exchange(&cke_extra, false).is_err());
        cke_extra.pop();
        assert!(parse_client_key_exchange(&cke_extra, false).is_ok());

        // 3. Padding vs MAC failure produce identical unified error message (no padding oracle)
        let mut enc_keys = derive_record_keys(
            CipherSuite::PskAes128CbcSha256,
            false,
            TlsRole::Client,
            &[0x42u8; 48],
            &[0x11u8; 32],
            &[0x22u8; 32],
        );
        let mut dec_keys1 = derive_record_keys(
            CipherSuite::PskAes128CbcSha256,
            false,
            TlsRole::Server,
            &[0x42u8; 48],
            &[0x11u8; 32],
            &[0x22u8; 32],
        );
        let mut dec_keys2 = dec_keys1.clone();
        let ct = encrypt_record(&mut enc_keys, REC_APPLICATION_DATA, b"hello-world").unwrap();
        let mut bad_pad = ct.clone();
        *bad_pad.last_mut().unwrap() ^= 0x01; // corrupt padding byte
        let mut bad_mac = ct.clone();
        bad_mac[16] ^= 0x01; // corrupt plaintext/MAC block
        let err_pad = decrypt_record(&mut dec_keys1, REC_APPLICATION_DATA, &bad_pad).unwrap_err();
        let err_mac = decrypt_record(&mut dec_keys2, REC_APPLICATION_DATA, &bad_mac).unwrap_err();
        assert_eq!(err_pad, err_mac);

        // 4. Sequence number overflow fails closed instead of wrapping
        enc_keys.write_seq = u64::MAX;
        assert!(encrypt_record(&mut enc_keys, REC_APPLICATION_DATA, b"x").is_err());
        dec_keys1.read_seq = u64::MAX;
        assert!(decrypt_record(&mut dec_keys1, REC_APPLICATION_DATA, &ct).is_err());
    }
}
