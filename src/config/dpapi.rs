use super::AppConfig;
use crate::platform;
use crate::util::{base64_decode, base64_encode};
use crate::vault::{is_vault_blob, vault_seal_dpapi, vault_seal_passphrase, vault_unseal_auto};
use std::collections::HashMap;
use zeroize::Zeroize;

pub(super) const DPAPI_PREFIX: &str = "dpapi:";
const DPAPI_ENTROPY: &[u8] = b"SmartBulb-LAN/dpapi/v1";

pub(super) fn is_dpapi_blob(s: &str) -> bool {
    s.strip_prefix(DPAPI_PREFIX)
        .and_then(|b64| base64_decode(b64).ok())
        .is_some_and(|ct| ct.len() >= 32)
}

pub(super) fn is_protected_secret_blob(s: &str) -> bool {
    is_vault_blob(s) || is_dpapi_blob(s)
}

fn env_vault_passphrase() -> Option<String> {
    std::env::var("SMARTBULB_VAULT_PASSPHRASE")
        .ok()
        .filter(|s| !s.is_empty())
}

/// Protect a sensitive string using Windows native DPAPI (CurrentUser scope, AES-256).
/// Empty strings stay empty; valid already-protected DPAPI blobs are left untouched.
/// Fails closed with `Err` if `CryptProtectData` fails (never silently persists plaintext!).
pub fn dpapi_protect_secret(plain: &str) -> Result<String, String> {
    if plain.is_empty() || is_dpapi_blob(plain) {
        return Ok(plain.to_string());
    }
    let ct = platform::dpapi_protect_bytes(plain.as_bytes(), DPAPI_ENTROPY)?;
    Ok(format!("{DPAPI_PREFIX}{}", base64_encode(&ct)))
}

/// Internal checked DPAPI unprotect: returns `Ok(plain)` on success or legacy plaintext,
/// or `Err(raw_blob)` when a `"dpapi:..."` blob could not be decrypted under this Windows user.
fn dpapi_unprotect_secret_checked(stored: &str) -> Result<String, String> {
    if !is_dpapi_blob(stored) {
        return Ok(stored.to_string());
    }
    let b64 = stored.strip_prefix(DPAPI_PREFIX).unwrap_or("");
    let Ok(mut ct) = base64_decode(b64) else {
        return Err(stored.to_string());
    };
    if ct.is_empty() {
        return Err(stored.to_string());
    }
    let plain_res = platform::dpapi_unprotect_bytes(&ct, DPAPI_ENTROPY);
    ct.zeroize();
    let plain_bytes = plain_res.map_err(|_| stored.to_string())?;
    String::from_utf8(plain_bytes).map_err(|e| {
        let mut raw_bad = e.into_bytes();
        raw_bad.zeroize();
        stored.to_string()
    })
}

/// Unprotect a `"dpapi:<base64>"` secret back into plaintext.
/// Plaintext strings (from legacy configs or manual edits) pass through seamlessly.
/// If decryption fails (e.g., JSON moved to a different Windows user/PC), returns `""` cleanly.
pub fn dpapi_unprotect_secret(stored: &str) -> String {
    dpapi_unprotect_secret_checked(stored).unwrap_or_default()
}

fn protect_secret_for_field(plain: &str, field_key: &str) -> Result<String, String> {
    if plain.is_empty() || is_vault_blob(plain) {
        return Ok(plain.to_string());
    }
    if platform::dpapi_available() {
        // Windows: seal every secret into EnvelopeV1 (AES-256-GCM + field AAD + DPAPI-wrapped 256-bit DEK).
        // Fails closed if DPAPI fails — never silently writes plaintext secrets to disk.
        vault_seal_dpapi(plain, field_key)
    } else if let Some(pass) = env_vault_passphrase() {
        // Headless Unix/macOS with passphrase vault enabled: seal via PBKDF2-SHA256 600k.
        vault_seal_passphrase(plain, &pass, field_key)
    } else {
        // Unix without DPAPI or passphrase: file permissions are locked to 0600 by platform::atomic_replace_file.
        Ok(plain.to_string())
    }
}

fn unprotect_secret_for_field_checked(stored: &str, field_key: &str) -> Result<String, String> {
    if stored.is_empty() {
        return Ok(String::new());
    }
    if is_vault_blob(stored) {
        let pass = env_vault_passphrase();
        return vault_unseal_auto(stored, field_key, pass.as_deref())
            .map_err(|_| stored.to_string());
    }
    if is_dpapi_blob(stored) {
        return dpapi_unprotect_secret_checked(stored);
    }
    Ok(stored.to_string())
}

fn protect_field_with_preservation(
    val: &str,
    field_key: &'static str,
    preserved: &HashMap<&'static str, String>,
) -> Result<String, String> {
    if val.is_empty() {
        if let Some(raw_blob) = preserved.get(field_key) {
            return Ok(raw_blob.clone());
        }
        return Ok(String::new());
    }
    protect_secret_for_field(val, field_key)
}

pub(super) fn protect_config_secrets_for_disk(cfg: &AppConfig) -> Result<AppConfig, String> {
    let mut disk = cfg.clone();
    disk.sync_active_to_bulbs();
    disk.local_key =
        protect_field_with_preservation(&disk.local_key, "local_key", &disk.preserved_dpapi_blobs)?;
    disk.cloud_access_secret = protect_field_with_preservation(
        &disk.cloud_access_secret,
        "cloud_access_secret",
        &disk.preserved_dpapi_blobs,
    )?;
    disk.wifi_password = protect_field_with_preservation(
        &disk.wifi_password,
        "wifi_password",
        &disk.preserved_dpapi_blobs,
    )?;
    disk.wifi_token = protect_field_with_preservation(
        &disk.wifi_token,
        "wifi_token",
        &disk.preserved_dpapi_blobs,
    )?;
    disk.qr_access_token = protect_field_with_preservation(
        &disk.qr_access_token,
        "qr_access_token",
        &disk.preserved_dpapi_blobs,
    )?;
    disk.qr_refresh_token = protect_field_with_preservation(
        &disk.qr_refresh_token,
        "qr_refresh_token",
        &disk.preserved_dpapi_blobs,
    )?;
    for b in &mut disk.bulbs {
        if b.local_key.is_empty() {
            if !b.preserved_local_key_dpapi.is_empty() {
                b.local_key = b.preserved_local_key_dpapi.clone();
            }
        } else {
            b.local_key = protect_secret_for_field(&b.local_key, "bulb.local_key")?;
        }
    }
    Ok(disk)
}

fn unprotect_field_with_preservation(
    field: &mut String,
    field_key: &'static str,
    preserved: &mut HashMap<&'static str, String>,
) {
    match unprotect_secret_for_field_checked(field, field_key) {
        Ok(plain) => {
            field.zeroize();
            *field = plain;
            preserved.remove(field_key);
        }
        Err(raw_blob) => {
            field.zeroize();
            preserved.insert(field_key, raw_blob);
        }
    }
}

pub(super) fn unprotect_config_secrets_in_memory(cfg: &mut AppConfig) {
    let mut preserved = std::mem::take(&mut cfg.preserved_dpapi_blobs);
    unprotect_field_with_preservation(&mut cfg.local_key, "local_key", &mut preserved);
    unprotect_field_with_preservation(
        &mut cfg.cloud_access_secret,
        "cloud_access_secret",
        &mut preserved,
    );
    unprotect_field_with_preservation(&mut cfg.wifi_password, "wifi_password", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.wifi_token, "wifi_token", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.qr_access_token, "qr_access_token", &mut preserved);
    unprotect_field_with_preservation(
        &mut cfg.qr_refresh_token,
        "qr_refresh_token",
        &mut preserved,
    );
    cfg.preserved_dpapi_blobs = preserved;
    for b in &mut cfg.bulbs {
        match unprotect_secret_for_field_checked(&b.local_key, "bulb.local_key") {
            Ok(plain) => {
                b.local_key.zeroize();
                b.local_key = plain;
                b.preserved_local_key_dpapi.zeroize();
            }
            Err(raw_blob) => {
                b.local_key.zeroize();
                b.preserved_local_key_dpapi = raw_blob;
            }
        }
    }
    cfg.normalize_bulbs();
}
