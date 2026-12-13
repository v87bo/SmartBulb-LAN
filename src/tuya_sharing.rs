//! Optional BYOC (Bring Your Own Client ID) client for Tuya's open-source
//! `tuya-device-sharing-sdk` QR login & sharing protocol (`apigw.iotbing.com`).
//!
//! Zero third-party credentials, client IDs, or schemas are bundled in this codebase.
//! Users who possess a compatible `Client ID` and `Schema` can enter them locally
//! inside `smartbulb_config.json` (or via the GUI / CLI) to use QR Code login.

use crate::config::{AppConfig, DeviceProfile};
use crate::http::https_request;
use crate::tuya_cloud::{
    cloud_status_list_to_dps, dps_to_cloud_commands_with_profile,
    is_trusted_tuya_sharing_host, sanitize_endpoint_host, CloudBatchStatusMap, CloudDevice,
};
use crate::util::{
    base64_decode, base64_encode, csprng_array, fill_csprng, hex_lower, hmac_sha256, md5_16,
    now_ms_u64 as now_ms, url_encode_component,
};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use qrcode::{Color, QrCode};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};
use zeroize::{Zeroize, Zeroizing};

pub const QR_HOST: &str = "apigw.iotbing.com";
/// Refresh proactively 30 minutes before `access_token` expires (2h TTL),
/// continuously rolling Tuya's ~30-day `refresh_token` window.
pub const QR_REFRESH_LEAD_MS: u64 = 30 * 60 * 1000;

struct LastQrRefresh {
    client_id: String,
    old_refresh_token: String,
    access_token: String,
    refresh_token: String,
    uid: String,
    terminal_id: String,
    expire_ms: u64,
}

impl Drop for LastQrRefresh {
    fn drop(&mut self) {
        self.old_refresh_token.zeroize();
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

static QR_REFRESH_LOCK: OnceLock<Mutex<Option<LastQrRefresh>>> = OnceLock::new();

fn refresh_lock() -> &'static Mutex<Option<LastQrRefresh>> {
    QR_REFRESH_LOCK.get_or_init(|| Mutex::new(None))
}

#[derive(Clone)]
pub struct QrChallenge {
    pub client_id: String,
    pub schema: String,
    pub token: String,
    pub qr_uri: String,
    pub user_code: String,
    pub app_scheme: String,
    pub width: usize,
    pub modules: Vec<bool>, // row-major: true = dark module
}

impl fmt::Debug for QrChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrChallenge")
            .field("client_id", &if self.client_id.is_empty() { "" } else { "***" })
            .field("schema", &if self.schema.is_empty() { "" } else { "***" })
            .field("token", &"***")
            .field("qr_uri", &"***")
            .field("app_scheme", &self.app_scheme)
            .field("width", &self.width)
            .finish()
    }
}

impl Drop for QrChallenge {
    fn drop(&mut self) {
        self.token.zeroize();
        self.qr_uri.zeroize();
    }
}

#[derive(Clone)]
pub struct QrSession {
    pub client_id: String,
    pub schema: String,
    pub user_code: String,
    pub app_scheme: String,
    pub endpoint: String,
    pub terminal_id: String,
    pub uid: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expire_ms: u64,
}

impl fmt::Debug for QrSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrSession")
            .field("client_id", &if self.client_id.is_empty() { "" } else { "***" })
            .field("schema", &if self.schema.is_empty() { "" } else { "***" })
            .field("app_scheme", &self.app_scheme)
            .field("endpoint", &self.endpoint)
            .field("terminal_id", &self.terminal_id)
            .field("uid", &if self.uid.is_empty() { "" } else { "***" })
            .field("access_token", &if self.access_token.is_empty() { "" } else { "***" })
            .field("refresh_token", &if self.refresh_token.is_empty() { "" } else { "***" })
            .field("expire_ms", &self.expire_ms)
            .finish()
    }
}

impl Drop for QrSession {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

impl QrSession {
    pub fn from_config(cfg: &AppConfig) -> Option<Self> {
        if cfg.qr_client_id.trim().is_empty()
            || cfg.qr_endpoint.trim().is_empty()
            || cfg.qr_access_token.trim().is_empty()
            || cfg.qr_refresh_token.trim().is_empty()
        {
            return None;
        }
        Some(Self {
            client_id: cfg.qr_client_id.trim().to_string(),
            schema: cfg.qr_schema.trim().to_string(),
            user_code: cfg.qr_user_code.trim().to_string(),
            app_scheme: if cfg.qr_app_scheme.trim().is_empty() {
                "smartlife".to_string()
            } else {
                cfg.qr_app_scheme.trim().to_string()
            },
            endpoint: cfg.qr_endpoint.trim().to_string(),
            terminal_id: cfg.qr_terminal_id.trim().to_string(),
            uid: cfg.qr_uid.trim().to_string(),
            access_token: cfg.qr_access_token.trim().to_string(),
            refresh_token: cfg.qr_refresh_token.trim().to_string(),
            expire_ms: cfg.qr_expire_ms,
        })
    }

    pub fn save_into_config(&self, cfg: &mut AppConfig) {
        cfg.qr_client_id = self.client_id.clone();
        cfg.qr_schema = self.schema.clone();
        cfg.qr_user_code = self.user_code.clone();
        cfg.qr_app_scheme = self.app_scheme.clone();
        cfg.qr_endpoint = self.endpoint.clone();
        cfg.qr_terminal_id = self.terminal_id.clone();
        cfg.qr_uid = self.uid.clone();
        cfg.qr_access_token = self.access_token.clone();
        cfg.qr_refresh_token = self.refresh_token.clone();
        cfg.qr_expire_ms = self.expire_ms;
    }
}

fn random_uuid_v4() -> Result<String, String> {
    let mut bytes: [u8; 16] = csprng_array()?;
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11],
        bytes[12], bytes[13], bytes[14], bytes[15]
    ))
}

fn random_nonce_12() -> Result<String, String> {
    // 48-char alphabet -> 240 is an exact multiple of 48 (unbiased rejection sampling via OS CSPRNG!)
    const CHARS: &[u8] = b"ABCDEFGHJKMNPQRSTWXYZabcdefhijkmnprstwxyz2345678";
    const LIMIT: u8 = 240; // (256 / 48) * 48
    let mut out = String::with_capacity(12);
    let mut buf = [0u8; 24];
    while out.len() < 12 {
        fill_csprng(&mut buf)?;
        for &b in &buf {
            if b < LIMIT {
                out.push(CHARS[(b as usize) % CHARS.len()] as char);
                if out.len() == 12 {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn secret_generating(rid: &str, sid: &str, hash_key: &str) -> Zeroizing<String> {
    let mut message = Zeroizing::new(hash_key.to_string());
    if !sid.is_empty() {
        let sid_b = sid.as_bytes();
        let len = sid_b.len().min(16);
        let mut ecode = String::with_capacity(len);
        for &b in &sid_b[..len] {
            let idx = (b as usize) % 16;
            if let Some(&ch) = sid_b.get(idx) {
                ecode.push(ch as char);
            }
        }
        message.push('_');
        message.push_str(&ecode);
    }
    let hex = Zeroizing::new(hex_lower(&hmac_sha256(rid.as_bytes(), message.as_bytes())));
    Zeroizing::new(hex[..16].to_string())
}

fn aes_gcm_encrypt_sharing(raw_json: &str, secret: &str, nonce_str: &str) -> Result<String, String> {
    if nonce_str.len() != 12 {
        return Err("Invalid AES-GCM nonce length (expected 12 bytes)".to_string());
    }
    let cipher = Aes128Gcm::new_from_slice(secret.as_bytes())
        .map_err(|_| "Invalid AES-128-GCM key".to_string())?;
    let nonce = Nonce::from_slice(nonce_str.as_bytes());
    let ct = cipher
        .encrypt(nonce, raw_json.as_bytes())
        .map_err(|_| "AES-GCM encrypt failed".to_string())?;
    Ok(format!("{}{}", base64_encode(nonce_str.as_bytes()), base64_encode(&ct)))
}

fn aes_gcm_decrypt_sharing(b64_cipher: &str, secret: &str) -> Result<String, String> {
    let raw = base64_decode(b64_cipher)?;
    if raw.len() < 28 {
        return Err("AES-GCM ciphertext too short".to_string());
    }
    let cipher = Aes128Gcm::new_from_slice(secret.as_bytes())
        .map_err(|_| "Invalid AES-128-GCM key".to_string())?;
    let nonce = Nonce::from_slice(&raw[..12]);
    let pt = cipher
        .decrypt(nonce, &raw[12..])
        .map_err(|_| "Failed to decrypt Tuya Sharing API response (AES-GCM)".to_string())?;
    String::from_utf8(pt).map_err(|e| {
        let mut raw_bad = e.into_bytes();
        raw_bad.zeroize();
        "Invalid UTF-8 in Tuya response".to_string()
    })
}

#[allow(clippy::too_many_arguments)]
fn restful_sign(
    hash_key: &str,
    query_encdata: &str,
    body_encdata: &str,
    app_key: &str,
    req_id: &str,
    sid: &str,
    time_ms: &str,
    token: &str,
) -> String {
    let pairs = [
        ("X-appKey", app_key),
        ("X-requestId", req_id),
        ("X-sid", sid),
        ("X-time", time_ms),
        ("X-token", token),
    ];
    let mut sign_parts = Vec::new();
    for (k, v) in pairs {
        if !v.is_empty() {
            sign_parts.push(format!("{k}={v}"));
        }
    }
    let mut sign_str = sign_parts.join("||");
    if !query_encdata.is_empty() {
        sign_str.push_str(query_encdata);
    }
    if !body_encdata.is_empty() {
        sign_str.push_str(body_encdata);
    }
    hex_lower(&hmac_sha256(hash_key.as_bytes(), sign_str.as_bytes()))
}

fn endpoint_to_host(endpoint: &str) -> Result<String, String> {
    let host = sanitize_endpoint_host(endpoint)
        .ok_or_else(|| format!("Invalid QR Sharing endpoint '{endpoint}'."))?;
    if !is_trusted_tuya_sharing_host(&host) {
        return Err(format!(
            "Untrusted QR Sharing endpoint host '{host}' rejected (must be an official Tuya apigw/openapi domain)."
        ));
    }
    Ok(host)
}

pub fn build_qr_matrix(content: &str) -> Result<(usize, Vec<bool>), String> {
    let code = QrCode::new(content.as_bytes()).map_err(|e| format!("QR generation failed: {e}"))?;
    let w = code.width();
    let mut mods = Vec::with_capacity(w * w);
    for y in 0..w {
        for x in 0..w {
            mods.push(code[(x, y)] == Color::Dark);
        }
    }
    Ok((w, mods))
}

pub fn render_qr_ascii(width: usize, modules: &[bool]) -> String {
    if width == 0 || modules.len() < width.saturating_mul(width) {
        return String::new();
    }
    let mut out = String::new();
    let pad = 2usize;
    let full = width + pad * 2;
    let is_dark = |x: usize, y: usize| -> bool {
        if x < pad || y < pad || x >= width + pad || y >= width + pad {
            false
        } else {
            modules[(y - pad) * width + (x - pad)]
        }
    };
    let mut y = 0;
    while y < full {
        for x in 0..full {
            let top_dark = is_dark(x, y);
            let bot_dark = if y + 1 < full { is_dark(x, y + 1) } else { false };
            let ch = match (top_dark, bot_dark) {
                (false, false) => '\u{2588}',
                (false, true) => '\u{2580}',
                (true, false) => '\u{2584}',
                (true, true) => ' ',
            };
            out.push(ch);
        }
        out.push('\n');
        y += 2;
    }
    out
}

pub fn mint_qr_login(
    client_id: &str,
    schema: &str,
    user_code: &str,
    app_scheme: &str,
) -> Result<QrChallenge, String> {
    let cid = client_id.trim();
    let sch = schema.trim();
    let uc = user_code.trim();
    if cid.is_empty() || sch.is_empty() {
        return Err(
            "Client ID and Schema are required for BYOC QR Login (no third-party keys are bundled). Enter your own tuya-device-sharing-sdk Client ID & Schema, or use free Tuya Developer (BYOK)."
                .to_string(),
        );
    }
    if uc.is_empty() {
        return Err("Enter your Smart Life / Tuya Smart User Code first (Me -> Settings -> Account & Security -> User Code).".to_string());
    }
    let scheme = if app_scheme.eq_ignore_ascii_case("tuyaSmart") {
        "tuyaSmart"
    } else {
        "smartlife"
    };
    let path = format!(
        "/v1.0/m/life/home-assistant/qrcode/tokens?clientid={}&usercode={}&schema={}",
        url_encode_component(cid),
        url_encode_component(uc),
        url_encode_component(sch)
    );
    crate::ai_guard::check_cloud_circuit("Smart Life Cloud QR").map_err(|(_, m)| m)?;
    let resp_str = match https_request(QR_HOST, "POST", &path, &[], "") {
        Ok(s) => s,
        Err(e) => {
            crate::ai_guard::record_cloud_error(None, &e);
            return Err(e);
        }
    };
    let val: Value = serde_json::from_str(&resp_str)
        .map_err(|e| format!("Invalid JSON response from {QR_HOST}: {e}"))?;
    if val.get("success").and_then(|v| v.as_bool()) != Some(true) {
        let code = val
            .get("code")
            .map(|v| v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string()))
            .unwrap_or_else(|| "ERR".to_string());
        let msg = val.get("msg").and_then(|v| v.as_str()).unwrap_or("unknown error");
        let parsed_code = code.parse::<i64>().ok();
        crate::ai_guard::record_cloud_error(parsed_code, &format!("({code}) {msg}"));
        return Err(format!("QR mint failed [{code}]: {msg} (check Client ID, Schema & User Code)."));
    }
    crate::ai_guard::record_cloud_success();
    let token = val["result"]["qrcode"]
        .as_str()
        .ok_or("Missing result.qrcode in response")?
        .to_string();
    let qr_uri = format!("{scheme}--qrLogin?token={token}");
    let (width, modules) = build_qr_matrix(&qr_uri)?;
    Ok(QrChallenge {
        client_id: cid.to_string(),
        schema: sch.to_string(),
        token,
        qr_uri,
        user_code: uc.to_string(),
        app_scheme: scheme.to_string(),
        width,
        modules,
    })
}

pub fn poll_qr_login(
    client_id: &str,
    schema: &str,
    token: &str,
    user_code: &str,
    app_scheme: &str,
) -> Result<Option<QrSession>, String> {
    let cid = client_id.trim();
    if cid.is_empty() {
        return Err("Client ID is empty.".to_string());
    }
    let path = format!(
        "/v1.0/m/life/home-assistant/qrcode/tokens/{}?clientid={}&usercode={}",
        url_encode_component(token),
        url_encode_component(cid),
        url_encode_component(user_code.trim())
    );
    crate::ai_guard::check_cloud_circuit("Smart Life Cloud QR").map_err(|(_, m)| m)?;
    let resp_str = match https_request(QR_HOST, "GET", &path, &[], "") {
        Ok(s) => s,
        Err(e) => {
            crate::ai_guard::record_cloud_error(None, &e);
            return Err(e);
        }
    };
    let val: Value = serde_json::from_str(&resp_str)
        .map_err(|e| format!("Invalid poll JSON: {e}"))?;
    if val.get("success").and_then(|v| v.as_bool()) != Some(true) {
        return Ok(None);
    }
    crate::ai_guard::record_cloud_success();
    let res = &val["result"];
    let t_ms = val.get("t").and_then(|v| v.as_u64()).unwrap_or_else(now_ms);
    let expire_sec = res.get("expire_time").and_then(|v| v.as_u64()).unwrap_or(7200);
    let raw_endpoint = res
        .get("endpoint")
        .or_else(|| res.get("end_point"))
        .and_then(|v| v.as_str())
        .unwrap_or("https://apigw.iotbing.com");
    let valid_host = endpoint_to_host(raw_endpoint)?;
    let endpoint = format!("https://{valid_host}");
    let access_token = res
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or("Missing access_token after QR login")?
        .to_string();
    let refresh_token = res
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .ok_or("Missing refresh_token after QR login")?
        .to_string();
    let uid = res.get("uid").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let terminal_id = res.get("terminal_id").and_then(|v| v.as_str()).unwrap_or("").to_string();

    Ok(Some(QrSession {
        client_id: cid.to_string(),
        schema: schema.trim().to_string(),
        user_code: user_code.trim().to_string(),
        app_scheme: app_scheme.to_string(),
        endpoint,
        terminal_id,
        uid,
        access_token,
        refresh_token,
        expire_ms: t_ms.saturating_add(expire_sec.saturating_mul(1000)),
    }))
}

fn sharing_api_request(
    session: &QrSession,
    method: &str,
    path: &str,
    params: Option<&Value>,
    body: Option<&Value>,
) -> Result<Value, String> {
    sharing_api_request_inner(session, method, path, params, body, true)
}

fn sharing_api_request_inner(
    session: &QrSession,
    method: &str,
    path: &str,
    params: Option<&Value>,
    body: Option<&Value>,
    include_access_token: bool,
) -> Result<Value, String> {
    if session.client_id.trim().is_empty() {
        return Err("QR Session Client ID is empty.".to_string());
    }
    let host = endpoint_to_host(&session.endpoint)?;
    let rid = random_uuid_v4()?;
    let sid = "";

    let md5_in = Zeroizing::new(format!("{rid}{}", session.refresh_token));
    let hash_key = Zeroizing::new(hex_lower(&md5_16(md5_in.as_bytes())));
    let secret = secret_generating(&rid, sid, &hash_key);

    let mut query_encdata = String::new();
    let mut full_path = path.to_string();
    if let Some(p) = params {
        if p.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
            let compact = Zeroizing::new(serde_json::to_string(p).map_err(|e| e.to_string())?);
            let nonce = random_nonce_12()?;
            query_encdata = aes_gcm_encrypt_sharing(&compact, &secret, &nonce)?;
            let sep = if full_path.contains('?') { '&' } else { '?' };
            full_path.push_str(&format!("{sep}encdata={}", url_encode_component(&query_encdata)));
        }
    }

    let mut body_encdata = String::new();
    let mut http_body = String::new();
    if let Some(b) = body {
        if b.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
            let compact = Zeroizing::new(serde_json::to_string(b).map_err(|e| e.to_string())?);
            let nonce = random_nonce_12()?;
            body_encdata = aes_gcm_encrypt_sharing(&compact, &secret, &nonce)?;
            http_body = json!({ "encdata": body_encdata }).to_string();
        }
    }

    let tok_hdr = if include_access_token { session.access_token.as_str() } else { "" };
    let t_str = now_ms().to_string();
    let sign = restful_sign(
        &hash_key,
        &query_encdata,
        &body_encdata,
        session.client_id.trim(),
        &rid,
        sid,
        &t_str,
        tok_hdr,
    );

    let mut hdrs = vec![
        ("X-appKey", session.client_id.trim()),
        ("X-requestId", rid.as_str()),
        ("X-sid", sid),
        ("X-time", t_str.as_str()),
        ("X-sign", sign.as_str()),
    ];
    if !tok_hdr.is_empty() {
        hdrs.push(("X-token", tok_hdr));
    }
    if !http_body.is_empty() {
        hdrs.push(("Content-Type", "application/json"));
    }

    crate::ai_guard::check_cloud_circuit("Smart Life Cloud QR").map_err(|(_, m)| m)?;
    let resp_str = match https_request(&host, method, &full_path, &hdrs, &http_body) {
        Ok(s) => s,
        Err(e) => {
            crate::ai_guard::record_cloud_error(None, &e);
            return Err(e);
        }
    };
    let mut ret: Value = serde_json::from_str(&resp_str)
        .map_err(|e| format!("Invalid JSON from QR Sharing API ({host}): {e}"))?;
    if ret.get("success").and_then(|v| v.as_bool()) != Some(true) {
        let code = ret
            .get("code")
            .map(|v| v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string()))
            .unwrap_or_default();
        let msg = ret.get("msg").and_then(|v| v.as_str()).unwrap_or("unknown error");
        let parsed_code = code.parse::<i64>().ok();
        crate::ai_guard::record_cloud_error(parsed_code, &format!("({code}) {msg}"));
        return Err(format!("QR Sharing API error ({code}): {msg}"));
    }
    crate::ai_guard::record_cloud_success();

    if let Some(enc_res) = ret.get("result").and_then(|v| v.as_str()) {
        let dec = aes_gcm_decrypt_sharing(enc_res, &secret)?;
        let parsed = serde_json::from_str::<Value>(&dec).unwrap_or(Value::String(dec));
        ret["result"] = parsed;
    }
    Ok(ret)
}

fn apply_refresh_response(session: &mut QrSession, ret: &Value) -> Result<(), String> {
    let res = &ret["result"];
    let t_ms = ret.get("t").and_then(|v| v.as_u64()).unwrap_or_else(now_ms);
    let expire_sec = res
        .get("expireTime")
        .or_else(|| res.get("expire_time"))
        .and_then(|v| v.as_u64())
        .unwrap_or(7200);
    let new_at = res
        .get("accessToken")
        .or_else(|| res.get("access_token"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or("Refresh response missing access_token / accessToken")?;
    session.access_token = new_at.to_string();
    if let Some(rt) = res
        .get("refreshToken")
        .or_else(|| res.get("refresh_token"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        session.refresh_token = rt.to_string();
    }
    if let Some(uid) = res.get("uid").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
        session.uid = uid.to_string();
    }
    if let Some(tid) = res
        .get("terminalId")
        .or_else(|| res.get("terminal_id"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        session.terminal_id = tid.to_string();
    }
    session.expire_ms = t_ms.saturating_add(expire_sec.saturating_mul(1000));
    Ok(())
}

pub fn is_qr_session_due_for_refresh(session: &QrSession) -> bool {
    let now = now_ms();
    session.expire_ms <= now.saturating_add(QR_REFRESH_LEAD_MS)
}

pub fn is_token_expired_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("(1010)")
        || low.contains("(\"1010\")")
        || low.contains("(1011)")
        || low.contains("(\"1011\")")
        || low.contains("(1012)")
        || low.contains("(\"1012\")")
        || low.contains("-9999999")
        || low.contains("token is invalid")
        || low.contains("token invalid")
        || low.contains("token is expired")
        || low.contains("token expired")
        || low.contains("session expired")
        || low.contains("missing refresh token")
        || low.contains("sign invalid")
}

pub fn force_refresh_qr_session(session: &mut QrSession) -> Result<(), String> {
    let mut cache_guard = refresh_lock().lock().unwrap_or_else(|e| e.into_inner());
    if session.refresh_token.trim().is_empty() {
        return Err("Missing refresh token. Sign in again via [QR Login (BYOC)].".to_string());
    }
    // Singleflight deduplication: if another thread JUST rotated this exact single-use refresh_token,
    // adopt the already-refreshed credentials instead of failing against a revoked token!
    if let Some(ref last) = *cache_guard {
        if last.client_id == session.client_id
            && last.old_refresh_token == session.refresh_token
            && last.expire_ms > now_ms()
        {
            session.access_token = last.access_token.clone();
            session.refresh_token = last.refresh_token.clone();
            if !last.uid.is_empty() {
                session.uid = last.uid.clone();
            }
            if !last.terminal_id.is_empty() {
                session.terminal_id = last.terminal_id.clone();
            }
            session.expire_ms = last.expire_ms;
            return Ok(());
        }
    }
    let old_rt = session.refresh_token.clone();
    let path = format!("/v1.0/m/token/{}", url_encode_component(&session.refresh_token));
    let ret = sharing_api_request_inner(session, "GET", &path, None, None, false)
        .or_else(|_| sharing_api_request_inner(session, "GET", &path, None, None, true))?;
    apply_refresh_response(session, &ret)?;
    *cache_guard = Some(LastQrRefresh {
        client_id: session.client_id.clone(),
        old_refresh_token: old_rt,
        access_token: session.access_token.clone(),
        refresh_token: session.refresh_token.clone(),
        uid: session.uid.clone(),
        terminal_id: session.terminal_id.clone(),
        expire_ms: session.expire_ms,
    });
    Ok(())
}

/// Refreshes the QR session if within `QR_REFRESH_LEAD_MS` (30 min) of expiration.
/// Returns `Ok(true)` if a refresh occurred, `Ok(false)` if still fresh.
pub fn refresh_qr_session_if_needed(session: &mut QrSession) -> Result<bool, String> {
    if !is_qr_session_due_for_refresh(session) {
        return Ok(false);
    }
    force_refresh_qr_session(session)?;
    Ok(true)
}

fn sharing_api_request_auto_refresh(
    session: &mut QrSession,
    method: &str,
    path: &str,
    params: Option<&Value>,
    body: Option<&Value>,
) -> Result<Value, String> {
    let _ = refresh_qr_session_if_needed(session);
    match sharing_api_request(session, method, path, params, body) {
        Ok(v) => Ok(v),
        Err(e) if is_token_expired_error(&e) => {
            force_refresh_qr_session(session)?;
            sharing_api_request(session, method, path, params, body)
        }
        Err(e) => Err(e),
    }
}

pub fn logout_qr_session(session: &mut QrSession) -> Result<(), String> {
    let body = json!({
        "accessToken": session.access_token,
        "terminalId": session.terminal_id,
    });
    // Call directly WITHOUT auto-refreshing an already-expired session just to revoke it.
    let res = sharing_api_request(
        session,
        "POST",
        "/v1.0/m/token/terminal/expire",
        None,
        Some(&body),
    );
    session.access_token.zeroize();
    session.refresh_token.zeroize();
    session.expire_ms = 0;
    if let Ok(mut guard) = refresh_lock().lock() {
        *guard = None;
    }
    res.map(|_| ())
}

pub fn fetch_qr_devices(session: &mut QrSession) -> Result<Vec<CloudDevice>, String> {
    let homes_resp = sharing_api_request_auto_refresh(session, "GET", "/v1.0/m/life/users/homes", None, None)?;
    let homes = homes_resp["result"].as_array().cloned().unwrap_or_default();
    if homes.is_empty() {
        return Err("No homes found in this Smart Life / Tuya Smart account.".to_string());
    }

    let mut out = Vec::new();
    for h in homes {
        let home_id = if let Some(n) = h.get("ownerId").and_then(|v| v.as_i64()) {
            n.to_string()
        } else if let Some(s) = h.get("ownerId").and_then(|v| v.as_str()) {
            s.to_string()
        } else {
            continue;
        };
        let params = json!({ "homeId": home_id });
        let dev_resp = sharing_api_request_auto_refresh(
            session,
            "GET",
            "/v1.0/m/life/ha/home/devices",
            Some(&params),
            None,
        )?;
        if let Some(arr) = dev_resp["result"].as_array() {
            for item in arr {
                let device_id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let local_key = item
                    .get("local_key")
                    .or_else(|| item.get("localKey"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if device_id.is_empty() {
                    continue;
                }
                out.push(CloudDevice {
                    name: item
                        .get("custom_name")
                        .or_else(|| item.get("customName"))
                        .or_else(|| item.get("name"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Smart Bulb")
                        .to_string(),
                    device_id,
                    local_key,
                    uuid: item.get("uuid").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    ip: item.get("ip").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    mac: crate::config::normalize_mac(item.get("mac").and_then(|v| v.as_str()).unwrap_or("")),
                    product_id: item
                        .get("product_id")
                        .or_else(|| item.get("productKey"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    product_name: item
                        .get("product_name")
                        .or_else(|| item.get("productName"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                    model: item
                        .get("model")
                        .or_else(|| item.get("modelName"))
                        .or_else(|| item.get("product_model"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                    online: parse_sharing_online(item),
                });
            }
        }
    }
    Ok(out)
}

fn parse_sharing_online(item: &Value) -> bool {
    item.get("online")
        .or_else(|| item.get("is_online"))
        .or_else(|| item.get("isOnline"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn cloud_detail_to_dps(dev: &Value, prof: &DeviceProfile) -> (Map<String, Value>, bool) {
    let online = parse_sharing_online(dev);
    let dps = dev
        .get("status")
        .and_then(|v| v.as_array())
        .map(|arr| cloud_status_list_to_dps(arr, prof))
        .unwrap_or_default();
    (dps, online)
}

/// Full QR Cloud sync: fetches manufacturer specifications + DP strategy mapping + live status.
pub fn query_qr_cloud_full(
    session: &mut QrSession,
    device_id: &str,
    profile: &mut DeviceProfile,
) -> Result<(Map<String, Value>, bool), String> {
    if device_id.trim().is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_id = device_id.trim();
    let spec_path = format!("/v1.1/m/life/{}/specifications", url_encode_component(dev_id));
    let spec = sharing_api_request_auto_refresh(session, "GET", &spec_path, None, None)
        .map(|v| v["result"].clone())
        .unwrap_or(Value::Null);
    let strat_path = format!("/v1.0/m/life/devices/{}/status", url_encode_component(dev_id));
    let strat = sharing_api_request_auto_refresh(session, "GET", &strat_path, None, None)
        .map(|v| v["result"].clone())
        .unwrap_or(Value::Null);
    if !spec.is_null() || !strat.is_null() {
        profile.update_from_cloud_schema_with_source(&spec, &strat, "qr");
    }

    let params = json!({ "devIds": dev_id });
    let resp = sharing_api_request_auto_refresh(session, "GET", "/v1.0/m/life/ha/devices/detail", Some(&params), None)?;
    let arr = resp["result"]
        .as_array()
        .ok_or("Empty device detail list returned by QR Sharing API")?;
    let dev = arr
        .first()
        .ok_or("Device not found in this QR account")?;
    profile.apply_cloud_identity(dev);
    Ok(cloud_detail_to_dps(dev, profile))
}

/// Fast 1-request QR Cloud live-state read ONLY (online + DPs). Never alters `DeviceProfile`.
pub fn query_qr_cloud_status_only(
    session: &mut QrSession,
    device_id: &str,
    profile: &DeviceProfile,
) -> Result<(Map<String, Value>, bool), String> {
    if device_id.trim().is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let dev_id = device_id.trim();
    let params = json!({ "devIds": dev_id });
    let resp = sharing_api_request_auto_refresh(session, "GET", "/v1.0/m/life/ha/devices/detail", Some(&params), None)?;
    let arr = resp["result"]
        .as_array()
        .ok_or("Empty device detail list returned by QR Sharing API")?;
    let dev = arr
        .first()
        .ok_or("Device not found in this QR account")?;
    Ok(cloud_detail_to_dps(dev, profile))
}

/// Batch QR Cloud live-state read: fetches online state + full DPs for up to 20 devices per
/// single `/v1.0/m/life/ha/devices/detail` request (`devIds` comma-separated).
/// Keys in the returned map are lowercase `device_id`.
pub fn query_qr_cloud_batch_status(
    session: &mut QrSession,
    targets: &[(String, DeviceProfile)],
) -> Result<CloudBatchStatusMap, String> {
    let valid: Vec<(&str, &DeviceProfile)> = targets
        .iter()
        .map(|(id, p)| (id.trim(), p))
        .filter(|(id, _)| !id.is_empty())
        .collect();
    if valid.is_empty() {
        return Ok(HashMap::new());
    }
    let prof_by_id: HashMap<String, &DeviceProfile> = valid
        .iter()
        .map(|(id, p)| (id.to_ascii_lowercase(), *p))
        .collect();
    let mut out = HashMap::with_capacity(valid.len());
    for chunk in valid.chunks(20) {
        let joined = chunk.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(",");
        let params = json!({ "devIds": joined });
        let resp = sharing_api_request_auto_refresh(
            session,
            "GET",
            "/v1.0/m/life/ha/devices/detail",
            Some(&params),
            None,
        )?;
        if let Some(arr) = resp["result"].as_array() {
            for dev in arr {
                let id = dev
                    .get("id")
                    .or_else(|| dev.get("devId"))
                    .or_else(|| dev.get("device_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if id.is_empty() {
                    continue;
                }
                let key_low = id.to_ascii_lowercase();
                if let Some(&prof) = prof_by_id.get(&key_low) {
                    out.insert(key_low, cloud_detail_to_dps(dev, prof));
                }
            }
        }
    }
    Ok(out)
}

/// Smart Life / Tuya Smart "Tap-to-Run" scene exposed by `GET /v1.0/m/scene/ha/home/scenes`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct QrScene {
    pub home_id: String,
    pub home_name: String,
    pub scene_id: String,
    pub name: String,
    pub enabled: bool,
    pub action_count: usize,
}

fn parse_qr_scenes_array(home_id: &str, home_name: &str, arr: &[Value]) -> Vec<QrScene> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let scene_id = item
            .get("scene_id")
            .or_else(|| item.get("sceneId"))
            .or_else(|| item.get("id"))
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.trim().to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        if scene_id.is_empty() {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Scene")
            .trim()
            .to_string();
        let enabled = item
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let action_count = item
            .get("actions")
            .and_then(|v| v.as_array())
            .map(Vec::len)
            .unwrap_or(0);
        out.push(QrScene {
            home_id: home_id.to_string(),
            home_name: home_name.to_string(),
            scene_id,
            name,
            enabled,
            action_count,
        });
    }
    out
}

/// Lists all Smart Life / Tuya Smart "Tap-to-Run" scenes across all homes of the active QR session
/// (`GET /v1.0/m/life/users/homes` + `GET /v1.0/m/scene/ha/home/scenes?homeId=...`).
///
/// Creative use: enables SmartBulb-LAN to trigger whole-home automations (even across non-bulb
/// Tuya devices such as strips, plugs, switches, or AC units) directly from Windows / CLI scripts.
pub fn fetch_qr_scenes(session: &mut QrSession) -> Result<Vec<QrScene>, String> {
    let homes_resp = sharing_api_request_auto_refresh(session, "GET", "/v1.0/m/life/users/homes", None, None)?;
    let homes = homes_resp["result"].as_array().cloned().unwrap_or_default();
    if homes.is_empty() {
        return Err("No homes found in this Smart Life / Tuya Smart account.".to_string());
    }
    let mut out = Vec::new();
    for h in homes {
        let home_id = if let Some(n) = h.get("ownerId").and_then(|v| v.as_i64()) {
            n.to_string()
        } else if let Some(s) = h.get("ownerId").and_then(|v| v.as_str()) {
            s.trim().to_string()
        } else {
            continue;
        };
        if home_id.is_empty() {
            continue;
        }
        let home_name = h
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Home")
            .trim()
            .to_string();
        let params = json!({ "homeId": home_id });
        let resp = sharing_api_request_auto_refresh(
            session,
            "GET",
            "/v1.0/m/scene/ha/home/scenes",
            Some(&params),
            None,
        )?;
        if let Some(arr) = resp["result"].as_array() {
            out.extend(parse_qr_scenes_array(&home_id, &home_name, arr));
        }
    }
    Ok(out)
}

/// Triggers a Smart Life / Tuya Smart "Tap-to-Run" scene (`POST /v1.0/m/scene/ha/trigger`).
pub fn trigger_qr_scene(session: &mut QrSession, home_id: &str, scene_id: &str) -> Result<String, String> {
    let hid = home_id.trim();
    let sid = scene_id.trim();
    if hid.is_empty() || sid.is_empty() {
        return Err("Both home_id and scene_id are required to trigger a Tap-to-Run scene.".to_string());
    }
    let body = json!({
        "homeId": hid,
        "sceneId": sid,
    });
    let _resp = sharing_api_request_auto_refresh(
        session,
        "POST",
        "/v1.0/m/scene/ha/trigger",
        None,
        Some(&body),
    )?;
    Ok(format!("Triggered Smart Life Tap-to-Run scene '{sid}' in home '{hid}'"))
}

/// Fetches the raw detail JSON object for a single device via Cloud QR
/// (`GET /v1.0/m/life/ha/devices/detail?devIds=...`), exposing `ip` (WAN), `time_zone`, `online`,
/// `model`, `product_name`, `category`, `active_time`, `update_time`, `uuid`, and `status`.
pub fn fetch_qr_device_detail_raw(session: &mut QrSession, device_id: &str) -> Result<Value, String> {
    let dev_id = device_id.trim();
    if dev_id.is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let params = json!({ "devIds": dev_id });
    let resp = sharing_api_request_auto_refresh(
        session,
        "GET",
        "/v1.0/m/life/ha/devices/detail",
        Some(&params),
        None,
    )?;
    resp["result"]
        .as_array()
        .and_then(|a| a.first())
        .cloned()
        .ok_or_else(|| "Device not returned by Cloud QR detail endpoint.".to_string())
}

/// Send remote control commands over the Internet via QR Sharing session using `DeviceProfile`.
pub fn send_qr_cloud_dps_with_profile(
    session: &mut QrSession,
    device_id: &str,
    dps: &Map<String, Value>,
    prof: &DeviceProfile,
) -> Result<String, String> {
    if device_id.trim().is_empty() {
        return Err("Device ID is empty.".to_string());
    }
    let commands = dps_to_cloud_commands_with_profile(dps, prof);
    if commands.is_empty() {
        return Err("No valid commands to send over QR Cloud.".to_string());
    }
    let path = format!("/v1.1/m/thing/{}/commands", url_encode_component(device_id.trim()));
    let body = json!({ "commands": commands });
    let _resp = sharing_api_request_auto_refresh(session, "POST", &path, None, Some(&body))?;
    Ok(format!(
        "OK QR Cloud (remote): sent commands = {}",
        serde_json::to_string(&body["commands"]).unwrap_or_default()
    ))
}

/// Ephemeral real-time Cloud QR push broker configuration returned by Tuya's
/// `POST /v1.0/m/life/ha/access/config` endpoint (identical to `tuya-device-sharing-sdk`).
#[derive(Clone)]
pub struct QrMqConfig {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: String,
    pub password: String,
    pub device_topic: String,
    pub owner_topic: Option<String>,
    pub expire_time_secs: u64,
}

impl QrMqConfig {
    /// Expands template placeholders (`{devId}`, `{ownerId}`) into concrete broker subscription topics.
    pub fn expand_subscribe_topics(&self, device_ids: &[String], owner_id: &str) -> Vec<String> {
        let mut topics: Vec<String> = Vec::new();
        let mut push_unique = |t: String| {
            let clean = t.trim().to_string();
            if !clean.is_empty() && !clean.contains('{') && !topics.contains(&clean) {
                topics.push(clean);
            }
        };
        if self.device_topic.contains("{devId}") || self.device_topic.contains("{dev_id}") {
            for id in device_ids {
                let d = id.trim();
                if !d.is_empty() {
                    push_unique(
                        self.device_topic
                            .replace("{devId}", d)
                            .replace("{dev_id}", d),
                    );
                }
            }
        } else {
            push_unique(self.device_topic.clone());
        }
        if let Some(ref ot) = self.owner_topic {
            let oid = owner_id.trim();
            if ot.contains("{ownerId}") || ot.contains("{owner_id}") {
                if !oid.is_empty() {
                    push_unique(ot.replace("{ownerId}", oid).replace("{owner_id}", oid));
                }
            } else {
                push_unique(ot.clone());
            }
        }
        topics
    }
}

impl fmt::Debug for QrMqConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrMqConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("client_id", &if self.client_id.is_empty() { "" } else { "***" })
            .field("username", &if self.username.is_empty() { "" } else { "***" })
            .field("password", &"***")
            .field("device_topic", &if self.device_topic.is_empty() { "" } else { "***" })
            .field("expire_time_secs", &self.expire_time_secs)
            .finish()
    }
}

impl Drop for QrMqConfig {
    fn drop(&mut self) {
        self.password.zeroize();
        self.username.zeroize();
    }
}

fn is_trusted_tuya_mq_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() || h.contains('/') || h.contains('@') || h.contains(char::is_whitespace) {
        return false;
    }
    const SUFFIXES: [&str; 6] = [
        ".tuyaus.com",
        ".tuyaeu.com",
        ".tuyacn.com",
        ".tuyain.com",
        ".iotbing.com",
        ".tuyacloud.com",
    ];
    SUFFIXES.iter().any(|suf| h.ends_with(suf) && h.len() > suf.len())
}

pub(crate) fn parse_qr_mq_url(raw_url: &str) -> Result<(String, u16), String> {
    let mut s = raw_url.trim();
    for prefix in ["ssl://", "tls://", "mqtts://", "wss://", "https://", "tcp://"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    if let Some((hp, _)) = s.split_once('/') {
        s = hp;
    }
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() => {
            let pnum = p
                .parse::<u16>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or_else(|| format!("Invalid MQ broker port in URL '{raw_url}'"))?;
            (h.trim().to_ascii_lowercase(), pnum)
        }
        _ => (s.trim().to_ascii_lowercase(), 8883),
    };
    if !is_trusted_tuya_mq_host(&host) {
        return Err(format!("Untrusted Tuya MQ broker host rejected: '{host}'"));
    }
    Ok((host, port))
}

fn extract_topic_leaf(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(obj) = val.as_object() {
        for key in ["sub", "subscribe", "in", "device", "dev", "sta", "report"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
        }
        for v in obj.values() {
            if let Some(found) = extract_topic_leaf(v) {
                return Some(found);
            }
        }
    }
    if let Some(arr) = val.as_array() {
        for v in arr {
            if let Some(found) = extract_topic_leaf(v) {
                return Some(found);
            }
        }
    }
    None
}

pub(crate) fn parse_qr_mq_config_response(res: &Value) -> Result<QrMqConfig, String> {
    let url = res
        .get("url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Cloud QR MQ config response missing 'url'.")?;
    let (host, port) = parse_qr_mq_url(url)?;
    let client_id = res
        .get("clientId")
        .or_else(|| res.get("client_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Cloud QR MQ config response missing 'client_id'.")?
        .to_string();
    let username = res
        .get("username")
        .or_else(|| res.get("userName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Cloud QR MQ config response missing 'username'.")?
        .to_string();
    let password = res
        .get("password")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Cloud QR MQ config response missing 'password'.")?
        .to_string();
    let src_val = res
        .get("sourceTopic")
        .or_else(|| res.get("source_topic"))
        .or_else(|| res.get("topic"));
    let owner_topic = src_val
        .and_then(|v| v.get("ownerId").or_else(|| v.get("owner_id")))
        .and_then(extract_topic_leaf);
    let device_topic = src_val
        .and_then(|v| {
            v.get("devId")
                .or_else(|| v.get("dev_id"))
                .or_else(|| v.get("device"))
                .or_else(|| v.get("dev"))
                .and_then(extract_topic_leaf)
                .or_else(|| extract_topic_leaf(v))
        })
        .ok_or_else(|| {
            let keys: Vec<&str> = res
                .as_object()
                .map(|m| m.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let sub_keys: Vec<&str> = src_val
                .and_then(|v| v.as_object())
                .map(|m| m.keys().map(String::as_str).collect())
                .unwrap_or_default();
            format!(
                "Cloud QR MQ config response missing device topic (keys={keys:?}, source_topic_keys={sub_keys:?})."
            )
        })?;
    let expire_time_secs = res
        .get("expireTime")
        .or_else(|| res.get("expire_time"))
        .and_then(|v| v.as_u64())
        .unwrap_or(7200)
        .clamp(120, 86_400);

    Ok(QrMqConfig {
        host,
        port,
        client_id,
        username,
        password,
        device_topic,
        owner_topic,
        expire_time_secs,
    })
}

/// Fetches ephemeral real-time push credentials for the signed-in Cloud QR (`Smart Life`) session
/// via `POST /v1.0/m/life/ha/access/config` (automatically refreshing the QR access token if due).
pub fn fetch_qr_mq_config(session: &mut QrSession) -> Result<QrMqConfig, String> {
    let uuid = random_uuid_v4()?;
    let link_id = format!("tuya.{uuid}");
    let body = json!({ "linkId": link_id });
    let ret = sharing_api_request_auto_refresh(
        session,
        "POST",
        "/v1.0/m/life/ha/access/config",
        None,
        Some(&body),
    )?;
    parse_qr_mq_config_response(&ret["result"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_and_sharing_crypto_vectors() {
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert!(base64_decode("aGVs====").is_err());
        assert!(base64_decode("aG=s").is_err());
        assert!(base64_decode("aGVsbG8=aGVs").is_err());

        assert_eq!(render_qr_ascii(0, &[]), "");
        assert_eq!(render_qr_ascii(5, &[true; 3]), "");
        assert!(endpoint_to_host("https://apigw.iotbing.com").is_ok());
        assert!(endpoint_to_host("https://evil.example.com").is_err());

        let sec = secret_generating("req-1234", "", "abcdef0123456789abcdef0123456789");
        assert_eq!(sec.len(), 16);
        assert!(aes_gcm_encrypt_sharing("{}", &sec, "short").is_err());
        let enc = aes_gcm_encrypt_sharing("{\"ok\":true}", &sec, "123456789012").unwrap();
        let dec = aes_gcm_decrypt_sharing(&enc, &sec).unwrap();
        assert_eq!(dec, "{\"ok\":true}");

        let (w, mods) = build_qr_matrix("smartlife--qrLogin?token=test_token").unwrap();
        assert!(w >= 21);
        assert_eq!(mods.len(), w * w);
    }

    #[test]
    fn test_byoc_qr_requires_client_id_and_schema() {
        let e1 = mint_qr_login("", "test_schema", "user123", "smartlife").unwrap_err();
        assert!(e1.contains("Client ID and Schema are required"));
        let e2 = mint_qr_login("test_client_id", "", "user123", "smartlife").unwrap_err();
        assert!(e2.contains("Client ID and Schema are required"));
        let e3 = mint_qr_login("test_client_id", "test_schema", "", "smartlife").unwrap_err();
        assert!(e3.contains("User Code"));
    }

    #[test]
    fn test_refresh_response_parses_camel_and_snake_case() {
        let mut sess = QrSession {
            client_id: "test_cid".to_string(),
            schema: "test_sch".to_string(),
            user_code: "u1".to_string(),
            app_scheme: "smartlife".to_string(),
            endpoint: "https://apigw.iotbing.com".to_string(),
            terminal_id: "t1".to_string(),
            uid: "uid1".to_string(),
            access_token: "old_at".to_string(),
            refresh_token: "old_rt".to_string(),
            expire_ms: 0,
        };
        assert!(is_qr_session_due_for_refresh(&sess));

        let camel = json!({
            "t": 1_800_000_000_000u64,
            "result": { "accessToken": "at_camel", "refreshToken": "rt_camel", "expireTime": 7200 }
        });
        apply_refresh_response(&mut sess, &camel).unwrap();
        assert_eq!(sess.access_token, "at_camel");
        assert_eq!(sess.refresh_token, "rt_camel");
        assert_eq!(sess.expire_ms, 1_800_007_200_000u64);

        let snake = json!({
            "t": 1_800_010_000_000u64,
            "result": { "access_token": "at_snake", "refresh_token": "rt_snake", "expire_time": 3600 }
        });
        apply_refresh_response(&mut sess, &snake).unwrap();
        assert_eq!(sess.access_token, "at_snake");
        assert_eq!(sess.refresh_token, "rt_snake");
        assert_eq!(sess.expire_ms, 1_800_013_600_000u64);
    }

    #[test]
    fn test_qr_token_expired_error_matching() {
        assert!(is_token_expired_error("QR Sharing API error (1010): token is expired"));
        assert!(is_token_expired_error("QR Sharing API error (\"1010\"): token is expired"));
        assert!(is_token_expired_error("QR Sharing API error (1011): token is invalid"));
        assert!(is_token_expired_error("QR Sharing API error (9999): token expired"));
        assert!(is_token_expired_error("Missing refresh token. Sign in again via [QR Login (BYOC)]."));
        assert!(is_token_expired_error("Session expired on server"));
        assert!(!is_token_expired_error("QR Sharing API error (1106): permission deny"));

        let prof = DeviceProfile::default();
        let dev = json!({
            "is_online": true,
            "status": [
                { "code": "switch_led", "value": true },
                { "code": "bright_value_v2", "value": 500 }
            ]
        });
        let (dps, online) = cloud_detail_to_dps(&dev, &prof);
        assert!(online);
        assert_eq!(dps.get("20"), Some(&Value::Bool(true)));
        assert_eq!(dps.get("22"), Some(&json!(500)));
    }

    #[test]
    fn test_parse_qr_scenes_array() {
        let items = vec![
            json!({
                "scene_id": "sc_cinema_01",
                "name": "Cinema Mode",
                "enabled": true,
                "actions": [{"entity_id": "dev1"}, {"entity_id": "dev2"}]
            }),
            json!({
                "sceneId": "sc_sleep_02",
                "name": "Good Night",
                "enabled": false,
                "actions": []
            }),
            json!({ "name": "Missing ID ignored" }),
        ];
        let scenes = parse_qr_scenes_array("123456", "My Home", &items);
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].scene_id, "sc_cinema_01");
        assert_eq!(scenes[0].home_id, "123456");
        assert_eq!(scenes[0].home_name, "My Home");
        assert_eq!(scenes[0].name, "Cinema Mode");
        assert!(scenes[0].enabled);
        assert_eq!(scenes[0].action_count, 2);
        assert_eq!(scenes[1].scene_id, "sc_sleep_02");
        assert!(!scenes[1].enabled);
    }

    #[test]
    fn test_parse_qr_mq_config_response_and_ssrf_guard() {
        let good = json!({
            "url": "ssl://m1.tuyaus.com:8883",
            "clientId": "cloud_client_1",
            "username": "cloud_user_1",
            "password": "0123456789abcdef0123456789abcdef",
            "sourceTopic": { "device": "cloud/token/in/abc123" },
            "expireTime": 7200
        });
        let cfg = parse_qr_mq_config_response(&good).unwrap();
        assert_eq!(cfg.host, "m1.tuyaus.com");
        assert_eq!(cfg.port, 8883);
        assert_eq!(cfg.client_id, "cloud_client_1");
        assert_eq!(cfg.device_topic, "cloud/token/in/abc123");
        assert_eq!(cfg.expire_time_secs, 7200);

        let nested = json!({
            "url": "ssl://m1.tuyaus.com:8883",
            "clientId": "c2",
            "username": "u2",
            "password": "0123456789abcdef0123456789abcdef",
            "topic": {
                "devId": { "sub": "m/life/device/{devId}/sta" },
                "ownerId": { "sub": "m/life/home/{ownerId}/sta" }
            },
            "expireTime": 3600
        });
        let cfg2 = parse_qr_mq_config_response(&nested).unwrap();
        let expanded = cfg2.expand_subscribe_topics(&["eb001".to_string()], "home99");
        assert_eq!(
            expanded,
            vec!["m/life/device/eb001/sta".to_string(), "m/life/home/home99/sta".to_string()]
        );

        let evil = json!({
            "url": "ssl://evil.example.com:8883",
            "client_id": "c",
            "username": "u",
            "password": "0123456789abcdef0123456789abcdef",
            "source_topic": { "device": "t" }
        });
        assert!(parse_qr_mq_config_response(&evil).is_err());
    }
}
