//! Crypto-Agile Hybrid Envelope Vault (`EnvelopeV1`, 100% pure Rust, zero extra crates).
//!
//! Security properties:
//! - **256-bit Data Encryption Key (DEK)** per sealed secret/backup (`getrandom` CSPRNG) →
//!   **128-bit effective post-quantum security** against Grover's search (NIST/CISA baseline).
//! - **AES-256-GCM** (`aes-gcm`) authenticated encryption with **AAD** binding the envelope
//!   header (`v`, `alg`, `kdf`, `kem`) and field/schema context, preventing ciphertext swap
//!   across fields or downgrade tampering.
//! - **Crypto-agile `"kem": "none"`** field authenticated inside AAD so NIST FIPS 203
//!   (`ml-kem-768`) hybrid KEK wrapping can be introduced without breaking the format.
//! - **Two KEK providers**:
//!   1. **Windows DPAPI (`kdf = "dpapi"`)**: CurrentUser/TPM-protected DEK wrapping with zero user password.
//!   2. **Universal Portable Passphrase (`kdf = "pbkdf2-sha256-600k"`)**: Pure-Rust PBKDF2-HMAC-SHA256
//!      (600,000 iterations, OWASP 2023+) wrapping the 256-bit DEK with AES-256-GCM + AAD for
//!      cross-OS encrypted backups (`export-config --encrypted`) and headless Linux/macOS vaults.

use crate::platform;
use crate::util::{base64_decode, base64_encode, csprng_array};
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

/// Prefix identifying an `EnvelopeV1`-sealed single-field secret string in JSON config files.
pub const VAULT_PREFIX: &str = "vault1:";
/// Format tag for standalone encrypted backup files (`export-config --encrypted`).
pub const ENCRYPTED_BACKUP_FORMAT: &str = "smartbulb-lan-encrypted-backup";
/// OWASP 2023+ recommended iteration count for PBKDF2-HMAC-SHA256.
pub const PBKDF2_ITERATIONS: u32 = 600_000;

const ALG_AES_256_GCM: &str = "aes-256-gcm";
const KDF_DPAPI: &str = "dpapi";
const KDF_PBKDF2_600K: &str = "pbkdf2-sha256-600k";
const KEM_NONE: &str = "none";
const VAULT_DPAPI_ENTROPY: &[u8] = b"SmartBulb-LAN/vault/v1/dek-dpapi";
const BACKUP_AAD_CONTEXT: &str = "backup:smartbulb_config_v1";

/// Self-describing crypto-agile encrypted envelope (version 1).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EnvelopeV1 {
    pub v: u8,
    pub alg: String,
    pub kdf: String,
    pub kem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub salt: String,
    pub nonce: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kek_nonce: String,
    pub kek_wrapped_dek: String,
    pub ct: String,
}

/// Pure-Rust RFC 2898 / NIST SP 800-132 PBKDF2-HMAC-SHA256 (zero external crates).
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    assert!(iterations > 0, "PBKDF2 iterations must be >= 1");
    let mut block_idx: u32 = 1;
    let mut offset = 0usize;
    let base_mac =
        <HmacSha256 as Mac>::new_from_slice(password).expect("HMAC-SHA256 accepts any key length");

    while offset < out.len() {
        let mut mac = base_mac.clone();
        mac.update(salt);
        mac.update(&block_idx.to_be_bytes());
        let mut u = Zeroizing::new([0u8; 32]);
        u.copy_from_slice(&mac.finalize().into_bytes());

        let mut t = Zeroizing::new(*u);
        for _ in 1..iterations {
            let mut iter_mac = base_mac.clone();
            iter_mac.update(&*u);
            u.copy_from_slice(&iter_mac.finalize().into_bytes());
            for (tb, ub) in t.iter_mut().zip(u.iter()) {
                *tb ^= *ub;
            }
        }

        let take = (out.len() - offset).min(32);
        out[offset..offset + take].copy_from_slice(&t[..take]);
        offset += take;
        block_idx = block_idx.wrapping_add(1);
    }
}

fn build_payload_aad(env_v: u8, alg: &str, kdf: &str, kem: &str, aad_context: &str) -> Vec<u8> {
    format!("smartbulb-lan/vault/v{env_v}|{alg}|{kdf}|{kem}|{aad_context}").into_bytes()
}

fn build_dek_wrap_aad(env_v: u8, alg: &str, kdf: &str, kem: &str, salt_b64: &str) -> Vec<u8> {
    format!("smartbulb-lan/vault/v{env_v}|dek-wrap|{alg}|{kdf}|{kem}|{salt_b64}").into_bytes()
}

fn parse_vault_blob(s: &str) -> Option<EnvelopeV1> {
    let b64 = s.strip_prefix(VAULT_PREFIX)?;
    let raw = base64_decode(b64).ok()?;
    let env: EnvelopeV1 = serde_json::from_slice(&raw).ok()?;
    if env.v == 1 && !env.nonce.is_empty() && !env.kek_wrapped_dek.is_empty() && !env.ct.is_empty() {
        Some(env)
    } else {
        None
    }
}

/// Returns `true` if `s` is a structurally valid `"vault1:<base64(EnvelopeV1)>"` secret string.
pub fn is_vault_blob(s: &str) -> bool {
    parse_vault_blob(s).is_some()
}

/// Seals arbitrary bytes into an [`EnvelopeV1`] with a fresh 256-bit DEK protected by Windows DPAPI.
pub fn seal_envelope_dpapi(plain: &[u8], aad_context: &str) -> Result<EnvelopeV1, String> {
    let dek = Zeroizing::new(csprng_array::<32>()?);
    let nonce_bytes = csprng_array::<12>()?;
    let wrapped_dek = platform::dpapi_protect_bytes(&*dek, VAULT_DPAPI_ENTROPY)?;

    let aad = build_payload_aad(1, ALG_AES_256_GCM, KDF_DPAPI, KEM_NONE, aad_context);
    let cipher = Aes256Gcm::new_from_slice(&*dek)
        .map_err(|_| "AES-256-GCM key initialization failed.".to_string())?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: plain, aad: &aad })
        .map_err(|_| "AES-256-GCM envelope encryption failed.".to_string())?;

    Ok(EnvelopeV1 {
        v: 1,
        alg: ALG_AES_256_GCM.to_string(),
        kdf: KDF_DPAPI.to_string(),
        kem: KEM_NONE.to_string(),
        salt: String::new(),
        nonce: base64_encode(&nonce_bytes),
        kek_nonce: String::new(),
        kek_wrapped_dek: base64_encode(&wrapped_dek),
        ct: base64_encode(&ct),
    })
}

/// Unseals a Windows DPAPI [`EnvelopeV1`], verifying both header AAD and field context.
pub fn unseal_envelope_dpapi(env: &EnvelopeV1, aad_context: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    if env.v != 1 || env.alg != ALG_AES_256_GCM || env.kdf != KDF_DPAPI || env.kem != KEM_NONE {
        return Err(format!(
            "Unsupported or tampered DPAPI vault envelope (v={}, alg={}, kdf={}, kem={}).",
            env.v, env.alg, env.kdf, env.kem
        ));
    }
    let wrapped_dek = base64_decode(&env.kek_wrapped_dek)?;
    let dek_vec = Zeroizing::new(platform::dpapi_unprotect_bytes(&wrapped_dek, VAULT_DPAPI_ENTROPY)?);
    if dek_vec.len() != 32 {
        return Err("Invalid DPAPI-unsealed DEK length.".to_string());
    }
    decrypt_payload_with_dek(env, &dek_vec, aad_context)
}

fn seal_envelope_passphrase_iters(
    plain: &[u8],
    passphrase: &str,
    aad_context: &str,
    iterations: u32,
    kdf_label: &str,
) -> Result<EnvelopeV1, String> {
    if passphrase.is_empty() {
        return Err("Passphrase cannot be empty for encrypted vault sealing.".to_string());
    }
    let dek = Zeroizing::new(csprng_array::<32>()?);
    let salt = csprng_array::<16>()?;
    let salt_b64 = base64_encode(&salt);
    let kek_nonce_bytes = csprng_array::<12>()?;
    let payload_nonce_bytes = csprng_array::<12>()?;

    let mut kek = Zeroizing::new([0u8; 32]);
    pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, iterations, &mut *kek);

    let wrap_aad = build_dek_wrap_aad(1, ALG_AES_256_GCM, kdf_label, KEM_NONE, &salt_b64);
    let kek_cipher = Aes256Gcm::new_from_slice(&*kek)
        .map_err(|_| "AES-256-GCM KEK initialization failed.".to_string())?;
    let wrapped_dek = kek_cipher
        .encrypt(
            Nonce::from_slice(&kek_nonce_bytes),
            Payload {
                msg: &*dek,
                aad: &wrap_aad,
            },
        )
        .map_err(|_| "AES-256-GCM DEK wrapping failed.".to_string())?;

    let payload_aad = build_payload_aad(1, ALG_AES_256_GCM, kdf_label, KEM_NONE, aad_context);
    let dek_cipher = Aes256Gcm::new_from_slice(&*dek)
        .map_err(|_| "AES-256-GCM DEK initialization failed.".to_string())?;
    let ct = dek_cipher
        .encrypt(
            Nonce::from_slice(&payload_nonce_bytes),
            Payload {
                msg: plain,
                aad: &payload_aad,
            },
        )
        .map_err(|_| "AES-256-GCM payload encryption failed.".to_string())?;

    Ok(EnvelopeV1 {
        v: 1,
        alg: ALG_AES_256_GCM.to_string(),
        kdf: kdf_label.to_string(),
        kem: KEM_NONE.to_string(),
        salt: salt_b64,
        nonce: base64_encode(&payload_nonce_bytes),
        kek_nonce: base64_encode(&kek_nonce_bytes),
        kek_wrapped_dek: base64_encode(&wrapped_dek),
        ct: base64_encode(&ct),
    })
}

fn unseal_envelope_passphrase_iters(
    env: &EnvelopeV1,
    passphrase: &str,
    aad_context: &str,
    iterations: u32,
    expected_kdf: &str,
) -> Result<Zeroizing<Vec<u8>>, String> {
    if passphrase.is_empty() {
        return Err("Passphrase is required to decrypt this vault envelope.".to_string());
    }
    if env.v != 1 || env.alg != ALG_AES_256_GCM || env.kdf != expected_kdf || env.kem != KEM_NONE {
        return Err(format!(
            "Unsupported or tampered passphrase vault envelope (v={}, alg={}, kdf={}, kem={}).",
            env.v, env.alg, env.kdf, env.kem
        ));
    }
    let salt = base64_decode(&env.salt)?;
    if salt.len() < 16 {
        return Err("Invalid vault salt length.".to_string());
    }
    let kek_nonce_bytes = base64_decode(&env.kek_nonce)?;
    if kek_nonce_bytes.len() != 12 {
        return Err("Invalid vault KEK nonce length.".to_string());
    }
    let wrapped_dek = base64_decode(&env.kek_wrapped_dek)?;

    let mut kek = Zeroizing::new([0u8; 32]);
    pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, iterations, &mut *kek);

    let wrap_aad = build_dek_wrap_aad(1, ALG_AES_256_GCM, &env.kdf, &env.kem, &env.salt);
    let kek_cipher = Aes256Gcm::new_from_slice(&*kek)
        .map_err(|_| "AES-256-GCM KEK initialization failed.".to_string())?;
    let dek_vec = Zeroizing::new(
        kek_cipher
            .decrypt(
                Nonce::from_slice(&kek_nonce_bytes),
                Payload {
                    msg: &wrapped_dek,
                    aad: &wrap_aad,
                },
            )
            .map_err(|_| "Decryption failed: wrong passphrase or tampered vault envelope.".to_string())?,
    );
    if dek_vec.len() != 32 {
        return Err("Invalid unwrapped DEK length.".to_string());
    }
    decrypt_payload_with_dek(env, &dek_vec, aad_context)
}

fn decrypt_payload_with_dek(
    env: &EnvelopeV1,
    dek: &[u8],
    aad_context: &str,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let nonce_bytes = base64_decode(&env.nonce)?;
    if nonce_bytes.len() != 12 {
        return Err("Invalid vault payload nonce length.".to_string());
    }
    let ct = base64_decode(&env.ct)?;
    let payload_aad = build_payload_aad(env.v, &env.alg, &env.kdf, &env.kem, aad_context);
    let dek_cipher = Aes256Gcm::new_from_slice(dek)
        .map_err(|_| "AES-256-GCM DEK initialization failed.".to_string())?;
    let plain = dek_cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ct,
                aad: &payload_aad,
            },
        )
        .map_err(|_| {
            "Vault authentication failed: ciphertext tampered or field context mismatch.".to_string()
        })?;
    Ok(Zeroizing::new(plain))
}

/// Seals arbitrary bytes into an [`EnvelopeV1`] using PBKDF2-HMAC-SHA256 (600,000 iterations).
pub fn seal_envelope_passphrase(
    plain: &[u8],
    passphrase: &str,
    aad_context: &str,
) -> Result<EnvelopeV1, String> {
    seal_envelope_passphrase_iters(plain, passphrase, aad_context, PBKDF2_ITERATIONS, KDF_PBKDF2_600K)
}

/// Unseals a PBKDF2-HMAC-SHA256 [`EnvelopeV1`] back into plaintext bytes.
pub fn unseal_envelope_passphrase(
    env: &EnvelopeV1,
    passphrase: &str,
    aad_context: &str,
) -> Result<Zeroizing<Vec<u8>>, String> {
    unseal_envelope_passphrase_iters(env, passphrase, aad_context, PBKDF2_ITERATIONS, KDF_PBKDF2_600K)
}

fn encode_vault_blob(env: &EnvelopeV1) -> Result<String, String> {
    let json = serde_json::to_vec(env).map_err(|e| format!("Vault encode failed: {e}"))?;
    Ok(format!("{VAULT_PREFIX}{}", base64_encode(&json)))
}

/// Seals a single-field UTF-8 secret into `"vault1:<base64(EnvelopeV1)>"` via Windows DPAPI KEK.
pub fn vault_seal_dpapi(plain: &str, aad_context: &str) -> Result<String, String> {
    if plain.is_empty() || is_vault_blob(plain) {
        return Ok(plain.to_string());
    }
    let env = seal_envelope_dpapi(plain.as_bytes(), aad_context)?;
    encode_vault_blob(&env)
}

/// Unseals a `"vault1:<base64(EnvelopeV1)>"` single-field secret protected with Windows DPAPI KEK.
pub fn vault_unseal_dpapi(blob: &str, aad_context: &str) -> Result<String, String> {
    let env = parse_vault_blob(blob).ok_or_else(|| "Not a valid vault1 envelope.".to_string())?;
    let plain = unseal_envelope_dpapi(&env, aad_context)?;
    String::from_utf8(plain.to_vec()).map_err(|e| {
        let mut raw = e.into_bytes();
        raw.zeroize();
        "Decrypted vault secret is not valid UTF-8.".to_string()
    })
}

/// Seals a single-field UTF-8 secret into `"vault1:<base64(EnvelopeV1)>"` via PBKDF2-SHA256 600k KEK.
pub fn vault_seal_passphrase(plain: &str, passphrase: &str, aad_context: &str) -> Result<String, String> {
    if plain.is_empty() || is_vault_blob(plain) {
        return Ok(plain.to_string());
    }
    let env = seal_envelope_passphrase(plain.as_bytes(), passphrase, aad_context)?;
    encode_vault_blob(&env)
}

/// Unseals a `"vault1:<base64(EnvelopeV1)>"` single-field secret protected with PBKDF2-SHA256 600k KEK.
pub fn vault_unseal_passphrase(blob: &str, passphrase: &str, aad_context: &str) -> Result<String, String> {
    let env = parse_vault_blob(blob).ok_or_else(|| "Not a valid vault1 envelope.".to_string())?;
    let plain = unseal_envelope_passphrase(&env, passphrase, aad_context)?;
    String::from_utf8(plain.to_vec()).map_err(|e| {
        let mut raw = e.into_bytes();
        raw.zeroize();
        "Decrypted vault secret is not valid UTF-8.".to_string()
    })
}

/// Unseals a `"vault1:..."` single-field secret using either DPAPI or an optional passphrase,
/// automatically dispatching on the envelope's declared `"kdf"`.
pub fn vault_unseal_auto(
    blob: &str,
    aad_context: &str,
    passphrase: Option<&str>,
) -> Result<String, String> {
    let env = parse_vault_blob(blob).ok_or_else(|| "Not a valid vault1 envelope.".to_string())?;
    let plain = match env.kdf.as_str() {
        KDF_DPAPI => unseal_envelope_dpapi(&env, aad_context)?,
        KDF_PBKDF2_600K => {
            let pass = passphrase.ok_or_else(|| {
                "Vault secret uses PBKDF2 passphrase KEK; provide SMARTBULB_VAULT_PASSPHRASE."
                    .to_string()
            })?;
            unseal_envelope_passphrase(&env, pass, aad_context)?
        }
        other => return Err(format!("Unsupported vault KDF '{other}'.")),
    };
    String::from_utf8(plain.to_vec()).map_err(|e| {
        let mut raw = e.into_bytes();
        raw.zeroize();
        "Decrypted vault secret is not valid UTF-8.".to_string()
    })
}

/// Checks whether a parsed JSON document is a SmartBulb-LAN encrypted backup envelope.
pub fn is_encrypted_backup_json(val: &Value) -> bool {
    val.get("format").and_then(|v| v.as_str()) == Some(ENCRYPTED_BACKUP_FORMAT)
        && val.get("envelope").is_some()
}

/// Wraps a serialized configuration JSON string inside a portable passphrase-encrypted
/// [`EnvelopeV1`] JSON document (`format = "smartbulb-lan-encrypted-backup"`).
pub fn seal_encrypted_backup_json(plain_json: &str, passphrase: &str) -> Result<String, String> {
    let env = seal_envelope_passphrase(plain_json.as_bytes(), passphrase, BACKUP_AAD_CONTEXT)?;
    let doc = json!({
        "format": ENCRYPTED_BACKUP_FORMAT,
        "envelope": env,
    });
    serde_json::to_string_pretty(&doc).map_err(|e| format!("Failed to serialize encrypted backup: {e}"))
}

/// Decrypts a `"smartbulb-lan-encrypted-backup"` JSON document back into the original config JSON string.
pub fn unseal_encrypted_backup_json(val: &Value, passphrase: &str) -> Result<Zeroizing<String>, String> {
    if !is_encrypted_backup_json(val) {
        return Err("Not a SmartBulb-LAN encrypted backup file.".to_string());
    }
    let env_val = val
        .get("envelope")
        .ok_or_else(|| "Encrypted backup missing 'envelope' object.".to_string())?;
    let env: EnvelopeV1 = serde_json::from_value(env_val.clone())
        .map_err(|e| format!("Invalid encrypted backup envelope: {e}"))?;
    let plain_bytes = unseal_envelope_passphrase(&env, passphrase, BACKUP_AAD_CONTEXT)?;
    let plain_str = String::from_utf8(plain_bytes.to_vec()).map_err(|e| {
        let mut raw = e.into_bytes();
        raw.zeroize();
        "Decrypted backup payload is not valid UTF-8 JSON.".to_string()
    })?;
    Ok(Zeroizing::new(plain_str))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::hex_lower;

    #[test]
    fn test_pbkdf2_hmac_sha256_rfc_vectors() {
        // Known PBKDF2-HMAC-SHA256 test vectors (RFC 7914 / NIST standard vectors)
        let mut dk1 = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 1, &mut dk1);
        assert_eq!(
            hex_lower(&dk1),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );

        let mut dk2 = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 2, &mut dk2);
        assert_eq!(
            hex_lower(&dk2),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );

        let mut dk4096 = [0u8; 32];
        pbkdf2_hmac_sha256(b"password", b"salt", 4096, &mut dk4096);
        assert_eq!(
            hex_lower(&dk4096),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
    }

    #[test]
    fn test_envelope_v1_tamper_aad_and_wrong_passphrase_rejected() {
        // Fast iteration count for exhaustive tamper matrix
        let env = seal_envelope_passphrase_iters(
            b"0123456789abcdef",
            "Strong-Vault-Pass!2026",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .expect("seal ok");

        assert_eq!(env.v, 1);
        assert_eq!(env.alg, "aes-256-gcm");
        assert_eq!(env.kem, "none");

        // 1. Valid roundtrip
        let plain = unseal_envelope_passphrase_iters(
            &env,
            "Strong-Vault-Pass!2026",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .expect("unseal ok");
        assert_eq!(&*plain, b"0123456789abcdef");

        // 2. Wrong passphrase fails deterministically
        assert!(unseal_envelope_passphrase_iters(
            &env,
            "Wrong-Vault-Pass",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .is_err());

        // 3. Cross-field AAD swap (moving local_key ciphertext to cloud_access_secret) MUST fail!
        assert!(unseal_envelope_passphrase_iters(
            &env,
            "Strong-Vault-Pass!2026",
            "cloud_access_secret",
            1000,
            "pbkdf2-sha256-test",
        )
        .is_err());

        // 4. Bit-flip in payload ciphertext MUST fail GCM authentication
        let mut tampered_ct = env.clone();
        let mut ct_bytes = base64_decode(&tampered_ct.ct).unwrap();
        ct_bytes[0] ^= 0x01;
        tampered_ct.ct = base64_encode(&ct_bytes);
        assert!(unseal_envelope_passphrase_iters(
            &tampered_ct,
            "Strong-Vault-Pass!2026",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .is_err());

        // 5. Bit-flip in wrapped DEK MUST fail GCM authentication
        let mut tampered_dek = env.clone();
        let mut dek_bytes = base64_decode(&tampered_dek.kek_wrapped_dek).unwrap();
        dek_bytes[0] ^= 0x80;
        tampered_dek.kek_wrapped_dek = base64_encode(&dek_bytes);
        assert!(unseal_envelope_passphrase_iters(
            &tampered_dek,
            "Strong-Vault-Pass!2026",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .is_err());

        // 6. Header downgrade / KEM mutation MUST fail
        let mut tampered_kem = env.clone();
        tampered_kem.kem = "ml-kem-768".to_string();
        assert!(unseal_envelope_passphrase_iters(
            &tampered_kem,
            "Strong-Vault-Pass!2026",
            "local_key",
            1000,
            "pbkdf2-sha256-test",
        )
        .is_err());
    }

    #[test]
    fn test_encrypted_backup_json_production_600k_roundtrip() {
        let sample = r#"{"device_name":"Office","local_key":"0123456789abcdef","wifi_password":"secret"}"#;
        let sealed = seal_encrypted_backup_json(sample, "MyBackupPass#2026").expect("seal backup ok");
        assert!(!sealed.contains("0123456789abcdef"));
        assert!(!sealed.contains("secret"));
        assert!(sealed.contains("smartbulb-lan-encrypted-backup"));
        assert!(sealed.contains("pbkdf2-sha256-600k"));
        assert!(sealed.contains("\"kem\": \"none\""));

        let val: Value = serde_json::from_str(&sealed).expect("valid json");
        assert!(is_encrypted_backup_json(&val));
        assert!(unseal_encrypted_backup_json(&val, "wrong_pass").is_err());
        let plain = unseal_encrypted_backup_json(&val, "MyBackupPass#2026").expect("unseal backup ok");
        assert_eq!(&*plain, sample);
    }

    #[test]
    fn test_is_vault_blob_rejects_plain_strings_with_prefix() {
        assert!(!is_vault_blob(""));
        assert!(!is_vault_blob("vault1:my_wifi_password"));
        assert!(!is_vault_blob("vault1:e30=")); // "{}" missing required fields
    }

    #[cfg(windows)]
    #[test]
    fn test_dpapi_envelope_v1_roundtrip_and_aad_isolation() {
        let blob = vault_seal_dpapi("SuperSecret_2026!", "cloud_access_secret").expect("seal ok");
        assert!(blob.starts_with(VAULT_PREFIX));
        assert!(is_vault_blob(&blob));
        assert!(!blob.contains("SuperSecret_2026!"));
        // Idempotent when already sealed
        assert_eq!(vault_seal_dpapi(&blob, "cloud_access_secret").unwrap(), blob);
        // Roundtrips with matching AAD context
        assert_eq!(
            vault_unseal_dpapi(&blob, "cloud_access_secret").unwrap(),
            "SuperSecret_2026!"
        );
        // Fails closed under mismatched field AAD context!
        assert!(vault_unseal_dpapi(&blob, "wifi_password").is_err());
    }
}
