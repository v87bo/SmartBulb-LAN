//! OS-agnostic, zero-file 2FA AI Consent, 5-Tier Capability Model & 5-Attempt Lockout Engine.
//!
//! Compiles identically on **Windows, Linux, and macOS** with zero external crates beyond the
//! workspace's existing `getrandom`, `subtle`, and `zeroize`:
//! - **Zero disk footprint:** 2FA codes live strictly in RAM (`Zeroizing`), never in `.tok` files.
//! - **Zero exceptions:** `--demo` and production share the exact same mandatory human consent rules.
//! - **60-bit CSPRNG Base32 code (`XXXX-XXXX-XXXX`):** unambiguous alphabet (no `0/O/1/I`),
//!   verified in constant time (`subtle::ConstantTimeEq`).
//! - **Hard 5-attempt lockout:** on the 5th invalid code, the session auto-revokes and zeroes RAM.

use crate::util::csprng_array;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

/// Maximum consecutive invalid 2FA attempts before automatic session revocation & lockout.
pub const MAX_FAILED_ATTEMPTS: u8 = 5;

/// Cooldown (seconds) after a user dismisses/declines an incoming AI access request popup.
pub const REQUEST_COOLDOWN_SECS: u64 = 30;

/// Unambiguous 32-character alphabet (5 bits per symbol, excludes `0`, `O`, `1`, `I`).
const CODE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// Granular 5-tier capability model for AI / automation access.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum AiTier {
    #[default]
    Off = 0,
    AuditOnly = 1,
    LightControl = 2,
    FullLab = 3,
    Unrestricted = 4,
}

impl AiTier {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::AuditOnly,
            2 => Self::LightControl,
            3 => Self::FullLab,
            4 => Self::Unrestricted,
            _ => Self::Off,
        }
    }

    pub fn from_str_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "none" => Some(Self::Off),
            "audit" | "audit_only" | "audit-only" | "readonly" | "read" | "1" => Some(Self::AuditOnly),
            "light" | "light_control" | "light-control" | "control" | "2" => Some(Self::LightControl),
            "lab" | "full_lab" | "full-lab" | "3" => Some(Self::FullLab),
            "unrestricted" | "full" | "all" | "4" => Some(Self::Unrestricted),
            _ => None,
        }
    }

    pub fn code_name(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::AuditOnly => "AUDIT_ONLY",
            Self::LightControl => "LIGHT_CONTROL",
            Self::FullLab => "FULL_LAB",
            Self::Unrestricted => "UNRESTRICTED",
        }
    }

    pub fn badge_short(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::AuditOnly => "AI: AUDIT",
            Self::LightControl => "AI: CONTROL",
            Self::FullLab => "AI: LAB",
            Self::Unrestricted => "AI: FULL",
        }
    }

    pub fn is_high_risk(self) -> bool {
        matches!(self, Self::Unrestricted)
    }
}

/// Generates a fresh 60-bit CSPRNG 2FA code formatted as `XXXX-XXXX-XXXX` (unambiguous Base32).
pub fn generate_2fa_code() -> Result<String, String> {
    let raw = Zeroizing::new(csprng_array::<8>()?);
    let mut val = u64::from_le_bytes(*raw);
    let mut chars = [b' '; 14];
    let mut out_idx = 0usize;
    for sym_i in 0..12 {
        if sym_i == 4 || sym_i == 8 {
            chars[out_idx] = b'-';
            out_idx += 1;
        }
        let idx = (val & 0x1F) as usize;
        val >>= 5;
        chars[out_idx] = CODE_ALPHABET[idx];
        out_idx += 1;
    }
    Ok(String::from_utf8_lossy(&chars).into_owned())
}

/// Normalizes a user/AI-supplied 2FA code (ignores spaces/hyphens, ASCII-uppercases) so humans can
/// type `k7m9 p4qx 8w2n` or `K7M9-P4QX-8W2N` while preserving all 60 bits of entropy.
pub fn normalize_2fa_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\t' | '\r' | '\n'))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Standard masked display placeholder shown before the human clicks `[Show Code]` / presses Enter.
pub const fn masked_2fa_code() -> &'static str {
    "••••-••••-••••"
}

/// Outcome of verifying a presented 2FA code against [`AiAuthSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyOutcome {
    Authorized(AiTier),
    Denied {
        error_code: &'static str,
        message: String,
        /// `true` when the session just auto-revoked due to TTL expiry or hitting 5 failed attempts.
        auto_revoked: bool,
    },
}

/// In-memory-only AI 2FA consent session state (zero disk persistence, constant-time verification,
/// mandatory user responsibility acceptance, 5-attempt lockout, and 30s request anti-spam cooldown).
#[derive(Default)]
pub struct AiAuthSession {
    tier: AiTier,
    code_formatted: Zeroizing<String>,
    code_normalized: Zeroizing<String>,
    expires_at: Option<Instant>,
    failed_attempts: u8,
    last_dismissed_at: Option<Instant>,
    allow_cloud: bool,
    connected: bool,
    last_client_pid: Option<u32>,
    commands_served: u64,
}

impl AiAuthSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Activates a new RAM-only 2FA session with LAN-first default (`allow_cloud = false`).
    /// Requires explicit `consent_accepted == true` and `tier != AiTier::Off`. Never writes to disk.
    pub fn activate(
        &mut self,
        tier: AiTier,
        ttl_secs: Option<u64>,
        consent_accepted: bool,
    ) -> Result<String, (&'static str, String)> {
        self.activate_with_options(tier, ttl_secs, consent_accepted, false)
    }

    /// Activates a new RAM-only 2FA session with explicit Cloud opt-in flag (`allow_cloud`).
    pub fn activate_with_options(
        &mut self,
        tier: AiTier,
        ttl_secs: Option<u64>,
        consent_accepted: bool,
        allow_cloud: bool,
    ) -> Result<String, (&'static str, String)> {
        if !consent_accepted {
            return Err((
                "ERR_CONSENT_REQUIRED",
                "User must explicitly accept the responsibility terms before enabling AI access."
                    .to_string(),
            ));
        }
        if tier == AiTier::Off {
            self.revoke();
            return Err((
                "ERR_INVALID_TIER",
                "Select an active AI capability tier (Audit, Light Control, Full Lab, or Unrestricted)."
                    .to_string(),
            ));
        }
        let code = generate_2fa_code().map_err(|e| ("ERR_CSPRNG", e))?;
        let norm = normalize_2fa_code(&code);
        let clamped_ttl = ttl_secs.filter(|&s| s > 0).map(|s| s.clamp(60, 86_400));
        self.tier = tier;
        self.code_formatted = Zeroizing::new(code.clone());
        self.code_normalized = Zeroizing::new(norm);
        self.expires_at = clamped_ttl.map(|s| Instant::now() + Duration::from_secs(s));
        self.failed_attempts = 0;
        self.last_dismissed_at = None;
        self.allow_cloud = allow_cloud;
        self.connected = false;
        self.last_client_pid = None;
        self.commands_served = 0;
        Ok(code)
    }

    /// Rotates the RAM-only 2FA code for an already-active session (resets failed attempts & connection state).
    pub fn rotate_code(&mut self) -> Result<String, (&'static str, String)> {
        if !self.is_active() {
            return Err(("ERR_BRIDGE_OFF", "AI session is not active.".to_string()));
        }
        let code = generate_2fa_code().map_err(|e| ("ERR_CSPRNG", e))?;
        let norm = normalize_2fa_code(&code);
        self.code_formatted = Zeroizing::new(code.clone());
        self.code_normalized = Zeroizing::new(norm);
        self.failed_attempts = 0;
        self.connected = false;
        self.last_client_pid = None;
        self.commands_served = 0;
        Ok(code)
    }

    /// Immediately zeroes all code material in RAM and drops the session to `AiTier::Off`.
    pub fn revoke(&mut self) {
        self.tier = AiTier::Off;
        self.code_formatted.zeroize();
        self.code_normalized.zeroize();
        self.expires_at = None;
        self.failed_attempts = 0;
        self.allow_cloud = false;
        self.connected = false;
        self.last_client_pid = None;
        self.commands_served = 0;
    }

    /// Returns `true` if the session expired and was auto-revoked.
    pub fn expire_if_due(&mut self) -> bool {
        if self.tier != AiTier::Off {
            if let Some(exp) = self.expires_at {
                if Instant::now() >= exp {
                    self.revoke();
                    return true;
                }
            }
        }
        false
    }

    pub fn current_tier(&mut self) -> AiTier {
        let _ = self.expire_if_due();
        self.tier
    }

    pub fn is_active(&mut self) -> bool {
        self.current_tier() != AiTier::Off && !self.code_normalized.is_empty()
    }

    pub fn remaining_ttl_secs(&mut self) -> Option<u64> {
        if !self.is_active() {
            return None;
        }
        self.expires_at
            .map(|exp| exp.saturating_duration_since(Instant::now()).as_secs())
    }

    pub fn failed_attempts(&self) -> u8 {
        self.failed_attempts
    }

    /// Returns `(is_connected, last_client_pid, commands_served)` for live UI/CLI status feedback.
    pub fn connection_info(&self) -> (bool, Option<u32>, u64) {
        (self.connected, self.last_client_pid, self.commands_served)
    }

    /// Returns whether the user explicitly opted into allowing limited Tuya Cloud calls for this session.
    pub fn allow_cloud(&self) -> bool {
        self.allow_cloud
    }

    /// Returns the formatted `XXXX-XXXX-XXXX` code strictly for displaying inside the local
    /// human-only consent UI (never exposed over any IPC/log/file).
    pub fn current_code_for_owner(&mut self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        Some(self.code_formatted.as_str().to_string())
    }

    /// Constant-time 2FA verification with strict 5-attempt automatic lockout.
    pub fn verify(&mut self, presented: &str) -> VerifyOutcome {
        self.verify_and_track(presented, None).0
    }

    /// Constant-time 2FA verification returning `(outcome, first_connection)` while recording
    /// authenticated client PID and total commands served in RAM.
    pub fn verify_and_track(
        &mut self,
        presented: &str,
        client_pid: Option<u32>,
    ) -> (VerifyOutcome, bool) {
        if self.tier == AiTier::Off || self.code_normalized.is_empty() {
            return (
                VerifyOutcome::Denied {
                    error_code: "ERR_BRIDGE_OFF",
                    message: "AI access is OFF. Ask the user to approve access via the 2FA dialog or `ai-auth`."
                        .to_string(),
                    auto_revoked: false,
                },
                false,
            );
        }
        if self.expire_if_due() {
            return (
                VerifyOutcome::Denied {
                    error_code: "ERR_TOKEN_EXPIRED",
                    message: "AI 2FA session TTL expired; user must re-authorize.".to_string(),
                    auto_revoked: true,
                },
                false,
            );
        }
        let cand_norm = Zeroizing::new(normalize_2fa_code(presented));
        let cand_b = cand_norm.as_bytes();
        let expect_b = self.code_normalized.as_bytes();
        let matched = !expect_b.is_empty()
            && cand_b.len() == expect_b.len()
            && cand_b.ct_eq(expect_b).unwrap_u8() == 1;
        if matched {
            self.failed_attempts = 0;
            let first_connection = !self.connected;
            self.connected = true;
            self.commands_served = self.commands_served.saturating_add(1);
            if client_pid.is_some() {
                self.last_client_pid = client_pid;
            }
            return (VerifyOutcome::Authorized(self.tier), first_connection);
        }

        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= MAX_FAILED_ATTEMPTS {
            self.revoke();
            return (
                VerifyOutcome::Denied {
                    error_code: "ERR_LOCKED_OUT",
                    message: format!(
                        "SECURITY LOCKOUT: {MAX_FAILED_ATTEMPTS} invalid 2FA attempts — AI session automatically revoked."
                    ),
                    auto_revoked: true,
                },
                false,
            );
        }
        let rem = MAX_FAILED_ATTEMPTS.saturating_sub(self.failed_attempts);
        (
            VerifyOutcome::Denied {
                error_code: "ERR_AUTH_REQUIRED",
                message: format!(
                    "Invalid or missing 2FA code ({rem} attempt(s) remaining before automatic lockout)."
                ),
                auto_revoked: false,
            },
            false,
        )
    }

    /// Records that the user dismissed/declined an AI authorization popup to enforce a 30s anti-spam cooldown.
    pub fn note_request_dismissed(&mut self) {
        self.last_dismissed_at = Some(Instant::now());
    }

    /// Returns `Ok(())` when an incoming passive request may open the 2FA dialog, or `Err(secs_left)` during cooldown.
    pub fn check_request_cooldown(&self) -> Result<(), u64> {
        if let Some(ts) = self.last_dismissed_at {
            let elapsed = ts.elapsed().as_secs();
            if elapsed < REQUEST_COOLDOWN_SECS {
                return Err(REQUEST_COOLDOWN_SECS - elapsed);
            }
        }
        Ok(())
    }

    /// Configures a pre-validated custom/existing code strictly in RAM (used by `mcp --require-token`).
    pub fn activate_with_explicit_code(
        &mut self,
        tier: AiTier,
        code: &str,
        ttl_secs: Option<u64>,
    ) -> Result<(), String> {
        self.activate_with_explicit_code_and_options(tier, code, ttl_secs, false)
    }

    pub fn activate_with_explicit_code_and_options(
        &mut self,
        tier: AiTier,
        code: &str,
        ttl_secs: Option<u64>,
        allow_cloud: bool,
    ) -> Result<(), String> {
        let norm = normalize_2fa_code(code);
        if norm.len() < 8 {
            return Err("AI session code must contain at least 8 alphanumeric characters.".to_string());
        }
        if tier == AiTier::Off {
            self.revoke();
            return Err("Cannot activate explicit code for tier OFF.".to_string());
        }
        let clamped_ttl = ttl_secs.filter(|&s| s > 0).map(|s| s.clamp(60, 86_400));
        self.tier = tier;
        self.code_formatted = Zeroizing::new(code.trim().to_string());
        self.code_normalized = Zeroizing::new(norm);
        self.expires_at = clamped_ttl.map(|s| Instant::now() + Duration::from_secs(s));
        self.failed_attempts = 0;
        self.allow_cloud = allow_cloud;
        self.connected = false;
        self.last_client_pid = None;
        self.commands_served = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_2fa_code_format_entropy_and_normalization() {
        let c1 = generate_2fa_code().expect("csprng code 1");
        let c2 = generate_2fa_code().expect("csprng code 2");
        assert_eq!(c1.len(), 14); // XXXX-XXXX-XXXX
        assert_eq!(&c1[4..5], "-");
        assert_eq!(&c1[9..10], "-");
        assert_ne!(c1, c2);
        for ch in c1.chars().filter(|&c| c != '-') {
            assert!(CODE_ALPHABET.contains(&(ch as u8)), "Unexpected char {ch}");
            assert!(!matches!(ch, '0' | 'O' | '1' | 'I'));
        }
        let spaced = format!("  {}  ", c1.to_ascii_lowercase().replace('-', " "));
        assert_eq!(normalize_2fa_code(&spaced), normalize_2fa_code(&c1));
    }

    #[test]
    fn test_consent_required_and_five_attempt_lockout() {
        let mut sess = AiAuthSession::new();
        assert!(!sess.is_active());

        // Must refuse activation without explicit human terms acceptance
        let err = sess.activate(AiTier::LightControl, Some(900), false).unwrap_err();
        assert_eq!(err.0, "ERR_CONSENT_REQUIRED");
        assert!(!sess.is_active());

        // Activate cleanly in RAM
        let code = sess.activate(AiTier::FullLab, Some(900), true).unwrap();
        assert!(sess.is_active());
        assert_eq!(sess.current_tier(), AiTier::FullLab);

        // Tolerant case/hyphen match succeeds
        assert_eq!(
            sess.verify(&code.to_ascii_lowercase().replace('-', "")),
            VerifyOutcome::Authorized(AiTier::FullLab)
        );

        // 4 wrong attempts stay active, 5th auto-revokes & locks out!
        for attempt in 1..MAX_FAILED_ATTEMPTS {
            match sess.verify("AAAA-BBBB-CCCC") {
                VerifyOutcome::Denied { error_code, auto_revoked, .. } => {
                    assert_eq!(error_code, "ERR_AUTH_REQUIRED");
                    assert!(!auto_revoked, "Should not lock out on attempt {attempt}");
                }
                other => panic!("Unexpected outcome on attempt {attempt}: {other:?}"),
            }
            assert!(sess.is_active());
        }
        match sess.verify("AAAA-BBBB-CCCC") {
            VerifyOutcome::Denied { error_code, auto_revoked, .. } => {
                assert_eq!(error_code, "ERR_LOCKED_OUT");
                assert!(auto_revoked);
            }
            other => panic!("Expected lockout on 5th attempt, got {other:?}"),
        }
        assert!(!sess.is_active());
        assert_eq!(sess.current_tier(), AiTier::Off);
        // Even the previously valid code is now rejected!
        match sess.verify(&code) {
            VerifyOutcome::Denied { error_code, .. } => assert_eq!(error_code, "ERR_BRIDGE_OFF"),
            other => panic!("Expected ERR_BRIDGE_OFF after lockout, got {other:?}"),
        }
    }

    #[test]
    fn test_rotate_code_invalidates_old_and_cooldown_enforced() {
        let mut sess = AiAuthSession::new();
        let old_code = sess.activate(AiTier::AuditOnly, None, true).unwrap();
        let new_code = sess.rotate_code().unwrap();
        assert_ne!(old_code, new_code);
        assert!(matches!(sess.verify(&old_code), VerifyOutcome::Denied { error_code: "ERR_AUTH_REQUIRED", .. }));
        assert_eq!(sess.verify(&new_code), VerifyOutcome::Authorized(AiTier::AuditOnly));

        assert!(sess.check_request_cooldown().is_ok());
        sess.note_request_dismissed();
        assert!(sess.check_request_cooldown().is_err());
    }

    #[test]
    fn test_connection_tracking_first_connect_and_reset_on_rotate_revoke() {
        let mut sess = AiAuthSession::new();
        let code = sess.activate(AiTier::LightControl, Some(900), true).unwrap();
        assert_eq!(sess.connection_info(), (false, None, 0));

        // 1st authenticated request triggers first_connection == true and captures client PID
        let (out1, first1) = sess.verify_and_track(&code, Some(4242));
        assert_eq!(out1, VerifyOutcome::Authorized(AiTier::LightControl));
        assert!(first1);
        assert_eq!(sess.connection_info(), (true, Some(4242), 1));

        // 2nd authenticated request increments command count with first_connection == false
        let (out2, first2) = sess.verify_and_track(&code, Some(4242));
        assert_eq!(out2, VerifyOutcome::Authorized(AiTier::LightControl));
        assert!(!first2);
        assert_eq!(sess.connection_info(), (true, Some(4242), 2));

        // Rotating code resets connection state until the new code is presented
        let code2 = sess.rotate_code().unwrap();
        assert_eq!(sess.connection_info(), (false, None, 0));
        let (out3, first3) = sess.verify_and_track(&code2, Some(7777));
        assert_eq!(out3, VerifyOutcome::Authorized(AiTier::LightControl));
        assert!(first3);
        assert_eq!(sess.connection_info(), (true, Some(7777), 1));

        sess.revoke();
        assert_eq!(sess.connection_info(), (false, None, 0));
        assert!(!sess.allow_cloud());

        // Opt-in Cloud flag persists only while active and resets on revoke
        let _ = sess
            .activate_with_options(AiTier::LightControl, Some(300), true, true)
            .unwrap();
        assert!(sess.allow_cloud());
        sess.revoke();
        assert!(!sess.allow_cloud());
    }
}
