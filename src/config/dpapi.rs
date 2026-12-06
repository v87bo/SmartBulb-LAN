use super::AppConfig;
use crate::util::{base64_decode, base64_encode};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use zeroize::Zeroize;

pub(super) const DPAPI_PREFIX: &str = "dpapi:";
const DPAPI_ENTROPY: &[u8] = b"SmartBulb-LAN/dpapi/v1";
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn CryptProtectData(
        pDataIn: *const DataBlob,
        szDataDescr: *const u16,
        pOptionalEntropy: *const DataBlob,
        pvReserved: *mut c_void,
        pPromptStruct: *mut c_void,
        dwFlags: u32,
        pDataOut: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        pDataIn: *const DataBlob,
        ppszDataDescr: *mut *mut u16,
        pOptionalEntropy: *const DataBlob,
        pvReserved: *mut c_void,
        pPromptStruct: *mut c_void,
        dwFlags: u32,
        pDataOut: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn LocalFree(hMem: *mut c_void) -> *mut c_void;
}

pub(super) fn is_dpapi_blob(s: &str) -> bool {
    s.strip_prefix(DPAPI_PREFIX)
        .and_then(|b64| base64_decode(b64).ok())
        .is_some_and(|ct| ct.len() >= 32)
}

/// Protect a sensitive string using Windows native DPAPI (CurrentUser scope, AES-256).
/// Empty strings stay empty; valid already-protected DPAPI blobs are left untouched.
/// Fails closed with `Err` if `CryptProtectData` fails (never silently persists plaintext!).
pub fn dpapi_protect_secret(plain: &str) -> Result<String, String> {
    if plain.is_empty() || is_dpapi_blob(plain) {
        return Ok(plain.to_string());
    }
    let mut in_bytes = plain.as_bytes().to_vec();
    let mut entropy = DPAPI_ENTROPY.to_vec();
    let in_blob = DataBlob {
        cb_data: in_bytes.len() as u32,
        pb_data: in_bytes.as_mut_ptr(),
    };
    let ent_blob = DataBlob {
        cb_data: entropy.len() as u32,
        pb_data: entropy.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            &ent_blob,
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    in_bytes.zeroize();
    entropy.zeroize();
    if ok == 0 || out_blob.pb_data.is_null() || out_blob.cb_data == 0 {
        if !out_blob.pb_data.is_null() {
            unsafe {
                LocalFree(out_blob.pb_data as *mut c_void);
            }
        }
        return Err("Windows DPAPI CryptProtectData failed; refusing to write plaintext secret to disk.".to_string());
    }
    let ct = unsafe { std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec() };
    unsafe {
        LocalFree(out_blob.pb_data as *mut c_void);
    }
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
    let mut entropy = DPAPI_ENTROPY.to_vec();
    let in_blob = DataBlob {
        cb_data: ct.len() as u32,
        pb_data: ct.as_mut_ptr(),
    };
    let ent_blob = DataBlob {
        cb_data: entropy.len() as u32,
        pb_data: entropy.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            &ent_blob,
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    ct.zeroize();
    entropy.zeroize();
    if ok == 0 || out_blob.pb_data.is_null() {
        if !out_blob.pb_data.is_null() {
            unsafe {
                LocalFree(out_blob.pb_data as *mut c_void);
            }
        }
        return Err(stored.to_string());
    }
    let plain_bytes = unsafe {
        let slice = std::slice::from_raw_parts_mut(out_blob.pb_data, out_blob.cb_data as usize);
        let copy = slice.to_vec();
        slice.zeroize();
        LocalFree(out_blob.pb_data as *mut c_void);
        copy
    };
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
    dpapi_protect_secret(val)
}

pub(super) fn protect_config_secrets_for_disk(cfg: &AppConfig) -> Result<AppConfig, String> {
    let mut disk = cfg.clone();
    disk.sync_active_to_bulbs();
    disk.local_key = protect_field_with_preservation(&disk.local_key, "local_key", &disk.preserved_dpapi_blobs)?;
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
            b.local_key = dpapi_protect_secret(&b.local_key)?;
        }
    }
    Ok(disk)
}

fn unprotect_field_with_preservation(
    field: &mut String,
    field_key: &'static str,
    preserved: &mut HashMap<&'static str, String>,
) {
    match dpapi_unprotect_secret_checked(field) {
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
    unprotect_field_with_preservation(&mut cfg.cloud_access_secret, "cloud_access_secret", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.wifi_password, "wifi_password", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.wifi_token, "wifi_token", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.qr_access_token, "qr_access_token", &mut preserved);
    unprotect_field_with_preservation(&mut cfg.qr_refresh_token, "qr_refresh_token", &mut preserved);
    cfg.preserved_dpapi_blobs = preserved;
    for b in &mut cfg.bulbs {
        match dpapi_unprotect_secret_checked(&b.local_key) {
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
