use super::dpapi::{
    is_protected_secret_blob, protect_config_secrets_for_disk, unprotect_config_secrets_in_memory,
};
use super::AppConfig;
use crate::platform;
use crate::vault::{
    is_encrypted_backup_json, is_vault_blob, seal_encrypted_backup_json,
    unseal_encrypted_backup_json,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
use zeroize::Zeroize;

const MAX_DEBUG_LOG_BYTES: u64 = 1_048_576;
/// V6: Hard ceiling on config / imported backup JSON size (4 MiB) to prevent OOM DoS.
pub const MAX_CONFIG_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// V6: Hard ceiling on bulb entries loaded from an imported JSON file.
pub const MAX_CONFIG_BULBS: usize = 256;

fn reject_symlink_path(target: &Path) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Refused to write through symlink/reparse point: {}",
                target.display()
            ));
        }
    }
    Ok(())
}

fn read_bounded_config_text(p: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(p).map_err(|e| format!("Failed to inspect {}: {e}", p.display()))?;
    if meta.len() > MAX_CONFIG_FILE_BYTES {
        return Err(format!(
            "Refused to load {}: file size ({} bytes) exceeds {} byte safety limit.",
            p.display(),
            meta.len(),
            MAX_CONFIG_FILE_BYTES
        ));
    }
    std::fs::read_to_string(p).map_err(|e| format!("Failed to read {}: {e}", p.display()))
}

static CONFIG_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn config_write_lock() -> &'static Mutex<()> {
    CONFIG_WRITE_LOCK.get_or_init(|| Mutex::new(()))
}

pub(crate) fn atomic_write_file(target: &Path, content: &[u8]) -> Result<(), String> {
    use std::io::Write;
    reject_symlink_path(target)?;
    let _write_guard = config_write_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
    let base_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("smartbulb_config.json");
    let tmp = target.with_file_name(format!("{base_name}.{}.{}.tmp", std::process::id(), seq));
    let write_res: Result<(), String> = (|| {
        let mut f = std::fs::File::create(&tmp)
            .map_err(|e| format!("Failed to create temp file {}: {e}", tmp.display()))?;
        platform::set_private_file_permissions(&tmp);
        f.write_all(content)
            .map_err(|e| format!("Failed to write temp file {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("Failed to flush temp file {}: {e}", tmp.display()))?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }

    if let Err(e) = platform::atomic_replace_file(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

struct SavedConfigFingerprint {
    digest: [u8; 32],
    file_len: u64,
    modified: Option<SystemTime>,
}

static SAVED_CONFIG_CACHE: OnceLock<Mutex<HashMap<PathBuf, SavedConfigFingerprint>>> =
    OnceLock::new();

fn saved_config_cache() -> &'static Mutex<HashMap<PathBuf, SavedConfigFingerprint>> {
    SAVED_CONFIG_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn config_needs_secret_migration(raw: &AppConfig) -> bool {
    let check = |s: &str| {
        if s.is_empty() {
            return false;
        }
        if platform::dpapi_available() {
            // Migrate plaintext or legacy `dpapi:` secrets to `vault1:` EnvelopeV1 on next save.
            !is_vault_blob(s)
        } else {
            !is_protected_secret_blob(s)
        }
    };
    let top_needs = [
        raw.local_key.as_str(),
        raw.cloud_access_secret.as_str(),
        raw.wifi_password.as_str(),
        raw.wifi_token.as_str(),
        raw.qr_access_token.as_str(),
        raw.qr_refresh_token.as_str(),
    ]
    .iter()
    .any(|s| check(s));
    let bulbs_needs = raw.bulbs.iter().any(|b| check(&b.local_key));
    top_needs || bulbs_needs
}

fn config_content_digest(cfg: &AppConfig) -> Option<[u8; 32]> {
    let mut bytes = serde_json::to_vec(cfg).ok()?;
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&Sha256::digest(&bytes));
    bytes.zeroize();
    Some(digest)
}

fn file_stat_sig(p: &Path) -> Option<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(p).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

pub fn try_load_config_from_path(p: &Path) -> Result<AppConfig, String> {
    let text = read_bounded_config_text(p)?;
    let clean = text.trim_start_matches('\u{FEFF}');
    let mut cfg: AppConfig = serde_json::from_str(clean)
        .map_err(|e| format!("Invalid config JSON in {}: {e}", p.display()))?;
    if cfg.bulbs.len() > MAX_CONFIG_BULBS {
        cfg.bulbs.truncate(MAX_CONFIG_BULBS);
    }
    let needs_migration = config_needs_secret_migration(&cfg);
    unprotect_config_secrets_in_memory(&mut cfg);
    if let Ok(mut cache) = saved_config_cache().lock() {
        if !needs_migration {
            if let (Some(digest), Some((file_len, modified))) =
                (config_content_digest(&cfg), file_stat_sig(p))
            {
                if cache.len() >= 16 && !cache.contains_key(p) {
                    cache.clear();
                }
                cache.insert(
                    p.to_path_buf(),
                    SavedConfigFingerprint {
                        digest,
                        file_len,
                        modified,
                    },
                );
            }
        } else {
            cache.remove(p);
        }
    }
    Ok(cfg)
}

pub fn load_config_from_path(p: &Path) -> AppConfig {
    try_load_config_from_path(p).unwrap_or_default()
}

pub fn save_config_to_path(p: &Path, cfg: &AppConfig) -> Result<(), String> {
    let mut normalized = cfg.clone();
    normalized.sync_active_to_bulbs();
    let digest_opt = config_content_digest(&normalized);
    // Skip redundant encryption + atomic SSD write when config & on-disk file are unchanged
    if let (Some(digest), Some((file_len, modified))) = (digest_opt, file_stat_sig(p)) {
        if let Ok(cache) = saved_config_cache().lock() {
            if let Some(prev) = cache.get(p) {
                if prev.digest == digest && prev.file_len == file_len && prev.modified == modified {
                    return Ok(());
                }
            }
        }
    }

    let protected = protect_config_secrets_for_disk(&normalized)?;
    let mut json = serde_json::to_string_pretty(&protected).map_err(|e| e.to_string())?;
    let res = atomic_write_file(p, json.as_bytes());
    json.zeroize();
    res?;

    if let (Some(digest), Some((file_len, modified))) = (digest_opt, file_stat_sig(p)) {
        if let Ok(mut cache) = saved_config_cache().lock() {
            if cache.len() >= 16 && !cache.contains_key(p) {
                cache.clear();
            }
            cache.insert(
                p.to_path_buf(),
                SavedConfigFingerprint {
                    digest,
                    file_len,
                    modified,
                },
            );
        }
    }
    Ok(())
}

/// Export configuration to a portable JSON file for backup or migration to another PC.
/// When `include_secrets` is `false` (recommended default), sensitive account/Wi-Fi secrets
/// (`cloud_access_secret`, `wifi_password`, `qr_access_token`, `qr_refresh_token`, `wifi_token`)
/// are stripped while preserving all saved bulbs (`ip`, `device_id`, `local_key`, `ble_mac`,
/// `DeviceProfile`), `custom_colors`, `transport`, `sync_transport`, and non-secret IDs.
/// When `include_secrets` is `true`, secrets are written in portable plaintext (decrypted from vault).
pub fn export_config_to_path(p: &Path, cfg: &AppConfig, include_secrets: bool) -> Result<(), String> {
    let mut out = cfg.clone();
    out.sync_active_to_bulbs();
    unprotect_config_secrets_in_memory(&mut out);
    if !include_secrets {
        out.cloud_access_secret.zeroize();
        out.wifi_password.zeroize();
        out.qr_access_token.zeroize();
        out.qr_refresh_token.zeroize();
        out.wifi_token.zeroize();
    }
    let mut json = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
    let res = atomic_write_file(p, json.as_bytes());
    json.zeroize();
    res
}

/// Export FULL configuration (including all bulbs, `local_key`s, Cloud keys, and tokens) inside a
/// portable cross-OS `EnvelopeV1` AES-256-GCM + PBKDF2-HMAC-SHA256 (600,000 iterations) encrypted file.
/// Never writes any plaintext secret to disk!
pub fn export_config_encrypted_to_path(
    p: &Path,
    cfg: &AppConfig,
    passphrase: &str,
) -> Result<(), String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty for encrypted config export.".to_string());
    }
    let mut out = cfg.clone();
    out.sync_active_to_bulbs();
    unprotect_config_secrets_in_memory(&mut out);
    let mut plain_json = serde_json::to_string(&out).map_err(|e| e.to_string())?;
    let sealed_res = seal_encrypted_backup_json(&plain_json, passphrase);
    plain_json.zeroize();
    let sealed = sealed_res?;
    atomic_write_file(p, sealed.as_bytes())
}

fn parse_and_validate_config_value(p: &Path, val: Value) -> Result<AppConfig, String> {
    let Some(obj) = val.as_object() else {
        return Err(format!(
            "Invalid config file {}: expected a JSON object.",
            p.display()
        ));
    };
    const KNOWN_KEYS: &[&str] = &[
        "device_name",
        "ip",
        "device_id",
        "local_key",
        "uuid",
        "ble_mac",
        "protocol_version",
        "transport",
        "sync_transport",
        "wifi_ssid",
        "wifi_password",
        "wifi_token",
        "cloud_region",
        "cloud_access_id",
        "cloud_access_secret",
        "cloud_uid",
        "qr_client_id",
        "qr_schema",
        "qr_user_code",
        "qr_endpoint",
        "dp_profile",
        "profile",
        "custom_colors",
        "bulbs",
        "active_bulb_index",
        "control_all_bulbs",
        "group_via_override",
        "show_log",
        "live_sync",
        "cloud_sources_synced",
        "energy_tariff_brl",
        "energy_currency",
        "energy_monitoring",
        "theme",
        "language",
        "global_hotkeys",
        "cloud_sse_url",
    ];
    if !KNOWN_KEYS.iter().any(|k| obj.contains_key(*k)) {
        return Err(format!(
            "Unrecognized JSON file {}: missing SmartBulb-LAN configuration keys.",
            p.display()
        ));
    }
    let mut cfg: AppConfig = serde_json::from_value(val)
        .map_err(|e| format!("Failed to parse SmartBulb-LAN config: {e}"))?;
    if cfg.bulbs.len() > MAX_CONFIG_BULBS {
        return Err(format!(
            "Config file {} contains {} bulbs (max {MAX_CONFIG_BULBS} permitted).",
            p.display(),
            cfg.bulbs.len()
        ));
    }
    unprotect_config_secrets_in_memory(&mut cfg);
    Ok(cfg)
}

/// Import and validate an `AppConfig` JSON file (accepting portable plaintext, `dpapi:`, `vault1:`,
/// or passphrase-encrypted `EnvelopeV1` backup files when `passphrase` is provided).
pub fn import_config_with_passphrase(
    p: &Path,
    passphrase: Option<&str>,
) -> Result<AppConfig, String> {
    let text = read_bounded_config_text(p)?;
    let clean = text.trim_start_matches('\u{FEFF}');
    let val: Value = serde_json::from_str(clean)
        .map_err(|e| format!("Invalid JSON in {}: {e}", p.display()))?;
    if is_encrypted_backup_json(&val) {
        let pass = passphrase.filter(|s| !s.is_empty()).ok_or_else(|| {
            "This backup is encrypted (EnvelopeV1 AES-256-GCM). Provide --passphrase <passphrase> (or set SMARTBULB_BACKUP_PASSPHRASE) to decrypt."
                .to_string()
        })?;
        let plain_json = unseal_encrypted_backup_json(&val, pass)?;
        let inner: Value = serde_json::from_str(&plain_json)
            .map_err(|e| format!("Decrypted backup JSON is malformed: {e}"))?;
        return parse_and_validate_config_value(p, inner);
    }
    parse_and_validate_config_value(p, val)
}

/// Import and validate an `AppConfig` JSON file (accepting portable plaintext, `dpapi:`, or `vault1:` fields).
pub fn import_config_from_path(p: &Path) -> Result<AppConfig, String> {
    import_config_with_passphrase(p, None)
}

pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("smartbulb_config.json");
        }
    }
    PathBuf::from("smartbulb_config.json")
}

/// Portable sidecar energy ledger path (`smartbulb_energy.json` alongside `smartbulb_config.json`).
pub fn energy_ledger_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("smartbulb_energy.json");
        }
    }
    PathBuf::from("smartbulb_energy.json")
}

pub fn load_config() -> AppConfig {
    load_config_from_path(&config_path())
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    save_config_to_path(&config_path(), cfg)
}

pub fn debug_log_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("smartbulb_debug.log");
        }
    }
    PathBuf::from("smartbulb_debug.log")
}

static DEBUG_LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub fn append_debug_log(lines: &[String]) {
    use std::io::Write;
    let _guard = DEBUG_LOG_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let p = debug_log_path();
    if let Ok(meta) = std::fs::metadata(&p) {
        if meta.len() >= MAX_DEBUG_LOG_BYTES {
            let old = p.with_extension("log.old");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&p, &old);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        for line in lines {
            let _ = writeln!(f, "[{ts}] {line}");
        }
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[test]
    fn test_v6_config_loader_rejects_oversized_files_and_excessive_bulbs() {
        let dir = std::env::temp_dir().join(format!("smartbulb_v6_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        // 1. Oversized (> 4 MiB) file MUST fail closed before reading into RAM
        let big = dir.join("oversized.json");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_CONFIG_FILE_BYTES + 1024).unwrap();
        drop(f);
        let err = import_config_from_path(&big).unwrap_err();
        assert!(err.contains("safety limit"), "Expected size limit error, got: {err}");

        // 2. JSON with > MAX_CONFIG_BULBS entries MUST be rejected on import
        let mut bulbs = Vec::new();
        for i in 0..(MAX_CONFIG_BULBS + 5) {
            bulbs.push(serde_json::json!({ "name": format!("B{i}") }));
        }
        let many = dir.join("many_bulbs.json");
        std::fs::write(&many, serde_json::json!({ "bulbs": bulbs }).to_string()).unwrap();
        let err2 = import_config_from_path(&many).unwrap_err();
        assert!(err2.contains("max 256"), "Expected bulb cap error, got: {err2}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
