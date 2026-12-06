//! AI Bridge Consent, 5-Tier Capability Matrix, 256-bit CSPRNG Session Token & Kill Switch.
//!
//! Security guarantees:
//! 1. **Default OFF**: in normal usage, no bridge pipe or session token is ever created.
//! 2. **256-bit CSPRNG Session Token**: 32 random bytes verified in constant time (`subtle`),
//!    zeroized in RAM (`Zeroizing`) on revoke/drop, with optional TTL expiration.
//! 3. **5 Granular Capability Tiers**:
//!    - `OFF` (0): Bridge closed.
//!    - `AUDIT_ONLY` (1): Read-only inspection (`ping`, `inspect`, `look`, `diff`, `pixel_probe`, `trace`, `gdi_stats`, `sim_status`).
//!    - `LIGHT_CONTROL` (2): Audit + lighting commands (ON/OFF, brightness, Kelvin, RGB, scenes, timer, sliders, view toggle).
//!    - `FULL_LAB` (3): Full GUI testing with hard block on secrets, destructive buttons, and `close main`.
//!    - `UNRESTRICTED` (4): Full opt-in control under explicit user responsibility (still requires 256-bit token + visible banner + `[Revoke]`).
//! 4. **Non-hideable Visual Banner + `<1ms` Kill Switch (`[Revoke]`)**.

use super::*;
use crate::util::{csprng_array, hex_lower};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum AiTier {
    Off = 0,
    AuditOnly = 1,
    LightControl = 2,
    FullLab = 3,
    Unrestricted = 4,
}

impl AiTier {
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

struct AiSessionState {
    tier: AiTier,
    token_hex: Zeroizing<String>,
    expires_at: Option<Instant>,
    token_file: Option<PathBuf>,
}

impl Default for AiSessionState {
    fn default() -> Self {
        Self {
            tier: AiTier::Off,
            token_hex: Zeroizing::new(String::new()),
            expires_at: None,
            token_file: None,
        }
    }
}

static AI_SESSION: OnceLock<Mutex<AiSessionState>> = OnceLock::new();

fn ai_session() -> &'static Mutex<AiSessionState> {
    AI_SESSION.get_or_init(|| Mutex::new(AiSessionState::default()))
}

/// Default ephemeral per-user token path used when CLI launches `--agent-bridge` locally.
pub fn default_bridge_token_path() -> PathBuf {
    std::env::temp_dir().join("SmartBulbLAN_ai_bridge.tok")
}

/// Parses `--ai-tier=<off|audit|light|lab|unrestricted>` (defaults to `FullLab` when `--agent-bridge` is set).
pub fn parse_ai_tier_arg<I>(args: I) -> AiTier
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--ai-tier=") {
            if let Some(t) = AiTier::from_str_name(v) {
                return t;
            }
        } else if a == "--ai-tier" {
            if let Some(v) = it.next() {
                if let Some(t) = AiTier::from_str_name(&v) {
                    return t;
                }
            }
        }
    }
    AiTier::FullLab
}

/// Parses optional `--ai-ttl=<seconds>` (0 or absent = no expiration, max 86400s).
pub fn parse_ai_ttl_arg<I>(args: I) -> Option<u64>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let val_opt = a
            .strip_prefix("--ai-ttl=")
            .map(str::to_string)
            .or_else(|| if a == "--ai-ttl" { it.next() } else { None });
        if let Some(v) = val_opt {
            if let Ok(secs) = v.trim().parse::<u64>() {
                if secs > 0 {
                    return Some(secs.min(86_400));
                }
            }
        }
    }
    None
}

/// Parses optional `--token-file=<path>` for writing the ephemeral 256-bit session token.
pub fn parse_ai_token_file_arg<I>(args: I) -> Option<PathBuf>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if let Some(v) = a.strip_prefix("--token-file=") {
            if !v.trim().is_empty() {
                return Some(PathBuf::from(v.trim()));
            }
        } else if a == "--token-file" {
            if let Some(v) = it.next() {
                if !v.trim().is_empty() {
                    return Some(PathBuf::from(v.trim()));
                }
            }
        }
    }
    None
}

/// Parses `--demo` virtual Tuya v3.5 bulb lab flag.
pub fn parse_demo_arg<I>(args: I) -> bool
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .any(|a| a.eq_ignore_ascii_case("--demo") || a.eq_ignore_ascii_case("--sim"))
}

/// Parses `--trace` opt-in Causal Flight Recorder flag.
pub fn parse_trace_arg<I>(args: I) -> bool
where
    I: IntoIterator<Item = String>,
{
    args.into_iter().any(|a| a.eq_ignore_ascii_case("--trace"))
}

/// Activates an AI bridge session with a fresh 256-bit CSPRNG token and optional TTL.
pub fn activate_session(
    tier: AiTier,
    ttl_secs: Option<u64>,
    token_file: Option<PathBuf>,
) -> Result<String, String> {
    if tier == AiTier::Off {
        revoke_session_memory_only();
        return Ok(String::new());
    }
    let raw = Zeroizing::new(csprng_array::<32>()?);
    let tok_hex = hex_lower(&*raw);
    let expires_at = ttl_secs.map(|s| Instant::now() + Duration::from_secs(s));

    if let Some(ref p) = token_file {
        std::fs::write(p, format!("{tok_hex}\n"))
            .map_err(|e| format!("Failed to write ephemeral bridge token file {}: {e}", p.display()))?;
    }

    if let Ok(mut g) = ai_session().lock() {
        g.tier = tier;
        g.token_hex = Zeroizing::new(tok_hex.clone());
        g.expires_at = expires_at;
        g.token_file = token_file;
    }
    Ok(tok_hex)
}

fn revoke_session_memory_only() {
    if let Ok(mut g) = ai_session().lock() {
        g.tier = AiTier::Off;
        g.token_hex.zeroize();
        g.expires_at = None;
        if let Some(p) = g.token_file.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// `< 1 ms` Kill Switch: zeroes the 256-bit token in RAM, deletes the ephemeral token file,
/// sets tier to `OFF`, stops the Named Pipe server, and refreshes GUI + Tray visuals.
pub(super) fn revoke_session_now(main_hwnd: HWND) {
    revoke_session_memory_only();
    stop_agent_bridge();
    crate::trace::record_span(0, 0, "ai.bridge", "session_revoked", 0, true, "user_kill_switch");
    if !main_hwnd.is_null() {
        unsafe {
            let h_rev = GetDlgItem(main_hwnd, ID_BTN_AI_REVOKE as i32);
            if !h_rev.is_null() {
                ShowWindow(h_rev, SW_HIDE);
            }
            let upd = UI.with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map(|s| s.push_log("[AI] Session REVOKED by user — bridge pipe closed & token zeroized.".to_string()))
            });
            if let Some((hl, txt)) = upd {
                sync_log_control(hl, &txt);
            }
            InvalidateRect(main_hwnd, ptr::null(), 0);
            tray_sync_from_state(main_hwnd);
        }
    }
}

pub fn current_tier() -> AiTier {
    let mut expired = false;
    let tier = ai_session()
        .lock()
        .map(|g| {
            if g.tier != AiTier::Off {
                if let Some(exp) = g.expires_at {
                    if Instant::now() >= exp {
                        expired = true;
                        return AiTier::Off;
                    }
                }
            }
            g.tier
        })
        .unwrap_or(AiTier::Off);
    if expired {
        revoke_session_memory_only();
        stop_agent_bridge();
    }
    tier
}

pub fn is_active() -> bool {
    current_tier() != AiTier::Off
}

pub fn remaining_ttl_secs() -> Option<u64> {
    ai_session().lock().ok().and_then(|g| {
        if g.tier == AiTier::Off {
            return None;
        }
        g.expires_at
            .map(|exp| exp.saturating_duration_since(Instant::now()).as_secs())
    })
}

/// Returns the non-hideable UI badge text when an AI session is active (e.g. `"AI: LAB [14:32]"`).
pub fn banner_status() -> Option<(AiTier, String)> {
    let tier = current_tier();
    if tier == AiTier::Off {
        return None;
    }
    let text = if let Some(rem) = remaining_ttl_secs() {
        format!("{} [{:02}:{:02}]", tier.badge_short(), rem / 60, rem % 60)
    } else {
        tier.badge_short().to_string()
    };
    Some((tier, text))
}

/// Verifies a presented 256-bit hex token in constant time (`subtle::ConstantTimeEq`).
pub fn verify_token_ct(presented: &str) -> Result<AiTier, (&'static str, String)> {
    let mut expired = false;
    let res = ai_session()
        .lock()
        .map(|g| {
            if g.tier == AiTier::Off || g.token_hex.is_empty() {
                return Err(("ERR_BRIDGE_OFF", "AI bridge session is not active (OFF).".to_string()));
            }
            if let Some(exp) = g.expires_at {
                if Instant::now() >= exp {
                    expired = true;
                    return Err(("ERR_TOKEN_EXPIRED", "AI session TTL expired; re-authorize to continue.".to_string()));
                }
            }
            let cand = presented.trim().as_bytes();
            let expect = g.token_hex.as_bytes();
            if cand.len() == expect.len() && cand.ct_eq(expect).unwrap_u8() == 1 {
                Ok(g.tier)
            } else {
                Err((
                    "ERR_AUTH_REQUIRED",
                    "Invalid or missing 256-bit AI session token.".to_string(),
                ))
            }
        })
        .unwrap_or_else(|_| Err(("ERR_INTERNAL", "AI session state lock poisoned.".to_string())));

    if expired {
        revoke_session_memory_only();
        stop_agent_bridge();
    }
    res
}

fn is_light_control_ctrl_id(id: u16) -> bool {
    matches!(
        id,
        ID_BTN_POWER_ON
            | ID_BTN_POWER_OFF
            | ID_BTN_QUERY
            | ID_BTN_BR_10..=ID_BTN_BR_100
            | ID_BTN_APPLY_WHITE
            | ID_BTN_TEMP_2700
            | ID_BTN_TEMP_4500
            | ID_BTN_TEMP_6500
            | ID_ACT_APPLY_BRIGHT
            | ID_BTN_COLOR_PICK..=ID_BTN_COL_PINK
            | ID_BTN_APPLY_SCENE
            | ID_BTN_SET_TIMER
            | ID_BTN_TIMER_15..=ID_BTN_TIMER_0
            | ID_BTN_BACK_HOME
            | ID_BTN_THEME
            | ID_SLIDER_BRIGHT
            | ID_SLIDER_TEMP
            | ID_COMBO_SCENE
            | ID_HOME_BTN_REFRESH_ALL
            | ID_HOME_BTN_SEL_ALL
            | ID_HOME_BTN_GROUP_OPEN
            | ID_HOME_ROW_PWR_BASE..=ID_HOME_ROW_PWR_END
            | ID_HOME_ROW_OPEN_BASE..=ID_HOME_ROW_OPEN_END
            | ID_HOME_ROW_SEL_BASE..=ID_HOME_ROW_SEL_END
    )
}

fn is_destructive_or_secret_ctrl_id(id: u16) -> bool {
    is_sensitive_ctrl_id(id)
        || matches!(
            id,
            ID_HOME_BTN_REM_SEL
                | ID_BTN_EXPORT_CFG
                | ID_BTN_IMPORT_CFG
                | ID_CLOUD_BTN_CLEAR
                | ID_CLOUD_BTN_UPDATE_FW
                | ID_CLOUD_BTN_UNBIND_DEV
                | ID_CLOUD_BTN_UNBIND_BLE
                | ID_QR_BTN_LOGOUT
                | ID_QR_BTN_UNBIND_BLE
        )
}

/// Checks whether `action` (and optional `ctrl_id`/`window`) is permitted under `tier`.
pub fn authorize_action(
    tier: AiTier,
    action: &str,
    ctrl_id: Option<u16>,
    window: &str,
) -> Result<(), (&'static str, String)> {
    if tier == AiTier::Off {
        return Err(("ERR_BRIDGE_OFF", "AI bridge is OFF.".to_string()));
    }
    if tier == AiTier::Unrestricted {
        return Ok(());
    }

    let is_read_only = matches!(
        action,
        "ping" | "inspect" | "look" | "diff" | "pixel_probe" | "trace" | "gdi_stats" | "sim_status" | "wait_idle"
    );
    if is_read_only {
        return Ok(());
    }
    if tier == AiTier::AuditOnly {
        return Err((
            "ERR_TIER_DENIED",
            format!("Action '{action}' denied under AUDIT_ONLY tier (read-only)."),
        ));
    }

    if tier == AiTier::LightControl {
        let allowed = match action {
            "show" | "hide" | "set_slider" => true,
            "click" | "click_xy" => ctrl_id.is_none_or(is_light_control_ctrl_id),
            "select" => ctrl_id.is_none_or(|id| id == ID_COMBO_SCENE),
            _ => false,
        };
        return if allowed {
            Ok(())
        } else {
            Err((
                "ERR_TIER_DENIED",
                format!("Action '{action}' denied under LIGHT_CONTROL tier (lighting controls only)."),
            ))
        };
    }

    // Tier 3: FullLab — full GUI testing except secret fields, destructive actions, and closing main app
    if action == "close" && window.eq_ignore_ascii_case("main") {
        return Err((
            "ERR_TIER_DENIED",
            "Closing main application is blocked under FULL_LAB tier (requires UNRESTRICTED).".to_string(),
        ));
    }
    if let Some(id) = ctrl_id {
        if is_destructive_or_secret_ctrl_id(id) {
            return Err((
                "ERR_TIER_DENIED",
                format!("Control id={id} is protected (secret or destructive) under FULL_LAB tier."),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ai_consent_token_constant_time_and_tier_matrix() {
        let tok = activate_session(AiTier::LightControl, Some(300), None).expect("activate ok");
        assert_eq!(tok.len(), 64);
        assert_eq!(verify_token_ct(&tok), Ok(AiTier::LightControl));
        assert_eq!(verify_token_ct("0000").unwrap_err().0, "ERR_AUTH_REQUIRED");

        // Tier matrix checks
        assert!(authorize_action(AiTier::Off, "ping", None, "main").is_err());
        assert!(authorize_action(AiTier::AuditOnly, "inspect", None, "main").is_ok());
        assert!(authorize_action(AiTier::AuditOnly, "click", Some(ID_BTN_POWER_ON), "main").is_err());
        assert!(authorize_action(AiTier::LightControl, "click", Some(ID_BTN_POWER_ON), "main").is_ok());
        assert!(authorize_action(AiTier::LightControl, "click", Some(ID_BTN_EXPORT_CFG), "main").is_err());
        assert!(authorize_action(AiTier::FullLab, "open", None, "energy").is_ok());
        assert!(authorize_action(AiTier::FullLab, "click", Some(ID_CLOUD_BTN_UNBIND_DEV), "cloud").is_err());
        assert!(authorize_action(AiTier::FullLab, "type", Some(ID_EDIT_LOCALKEY), "main").is_err());
        assert!(authorize_action(AiTier::FullLab, "close", None, "main").is_err());
        assert!(authorize_action(AiTier::Unrestricted, "close", None, "main").is_ok());

        // Kill switch wipes RAM immediately
        revoke_session_memory_only();
        assert_eq!(current_tier(), AiTier::Off);
        assert_eq!(verify_token_ct(&tok).unwrap_err().0, "ERR_BRIDGE_OFF");
    }
}
