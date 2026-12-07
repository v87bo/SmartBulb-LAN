//! Windows GUI AI Bridge Consent Adapter (Zero-File 2FA, 5-Tier Capability Matrix & Lockout).
//!
//! Backed by the OS-agnostic [`crate::ai_auth::AiAuthSession`] core:
//! 1. **Default OFF & Zero-Exception:** Both real mode and `--demo` start with the Named Pipe
//!    closed until the human explicitly accepts the responsibility terms in the 2FA dialog.
//! 2. **Zero Disk Files:** Never writes `.tok` files anywhere on disk (`Zeroizing` RAM only).
//! 3. **Constant-Time Verification + 5-Attempt Auto-Lockout:** On the 5th invalid code, the
//!    bridge automatically revokes, zeroes RAM, closes the Named Pipe, and logs a security alert.
//! 4. **Non-Hideable Visual Banner + `<1ms` Kill Switch (`[Revoke]`)**.

use super::*;
pub use crate::ai_auth::{AiAuthSession, AiTier, VerifyOutcome, MAX_FAILED_ATTEMPTS};

static AI_SESSION: OnceLock<Mutex<AiAuthSession>> = OnceLock::new();

fn ai_session() -> &'static Mutex<AiAuthSession> {
    AI_SESSION.get_or_init(|| Mutex::new(AiAuthSession::new()))
}

/// Parses optional `--ai-tier=<off|audit|light|lab|unrestricted>` pre-selection for the 2FA dialog.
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
    AiTier::LightControl
}

/// Parses optional `--ai-ttl=<seconds>` pre-selection (0 or absent = no expiration, max 86400s).
pub fn parse_ai_ttl_arg<I>(args: I) -> Option<u64>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let raw = a
            .strip_prefix("--ai-ttl=")
            .map(str::to_string)
            .or_else(|| if a == "--ai-ttl" { it.next() } else { None });
        if let Some(v) = raw {
            if let Ok(secs) = v.trim().parse::<u64>() {
                return if secs == 0 { None } else { Some(secs.clamp(60, 86_400)) };
            }
        }
    }
    Some(900) // Safe 15-minute default pre-selection in the 2FA dialog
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

/// Activates an in-memory-only 2FA AI session AFTER explicit human responsibility acceptance,
/// starts the Named Pipe bridge (skipped in `--ui-audit`), and reveals the non-hideable UI banner.
pub(super) fn activate_session_with_consent(
    main_hwnd: HWND,
    tier: AiTier,
    ttl_secs: Option<u64>,
    consent_accepted: bool,
) -> Result<String, (&'static str, String)> {
    let code = {
        let mut g = ai_session()
            .lock()
            .map_err(|_| ("ERR_INTERNAL", "AI session state lock poisoned.".to_string()))?;
        g.activate(tier, ttl_secs, consent_accepted)?
    };

    if !G_AUDIT_MODE.load(Ordering::Relaxed) && !main_hwnd.is_null() {
        start_agent_bridge(main_hwnd);
    }
    crate::trace::record_span(
        0,
        0,
        "ai.bridge",
        "session_activated_2fa",
        0,
        true,
        format!("tier={} ttl={:?}", tier.code_name(), ttl_secs),
    );
    if !main_hwnd.is_null() {
        unsafe {
            let h_rev = GetDlgItem(main_hwnd, ID_BTN_AI_REVOKE as i32);
            if !h_rev.is_null() {
                ShowWindow(h_rev, SW_SHOW);
            }
            let ttl_txt = match ttl_secs {
                Some(s) => format!("{} min", s / 60),
                None => "No limit".to_string(),
            };
            let upd = UI.with(|c| {
                c.borrow_mut().as_mut().map(|s| {
                    s.push_log(format!(
                        "[AI] 2FA session ACTIVATED by user (tier={}, TTL={ttl_txt}, RAM-only, 0 disk files).",
                        tier.code_name()
                    ))
                })
            });
            if let Some((hl, txt)) = upd {
                sync_log_control(hl, &txt);
            }
            InvalidateRect(main_hwnd, ptr::null(), 0);
            tray_sync_from_state(main_hwnd);
        }
    }
    Ok(code)
}

/// Rotates the RAM-only 2FA code for the currently active session.
pub(super) fn rotate_session_code(main_hwnd: HWND) -> Result<String, (&'static str, String)> {
    let code = {
        let mut g = ai_session()
            .lock()
            .map_err(|_| ("ERR_INTERNAL", "AI session state lock poisoned.".to_string()))?;
        g.rotate_code()?
    };
    if !main_hwnd.is_null() {
        unsafe {
            let upd = UI.with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map(|s| s.push_log("[AI] 2FA session code rotated by user (previous code invalidated).".to_string()))
            });
            if let Some((hl, txt)) = upd {
                sync_log_control(hl, &txt);
            }
        }
    }
    Ok(code)
}

/// Returns the current RAM-only 2FA code exclusively for the local human-facing 2FA dialog.
pub(super) fn current_code_for_owner() -> Option<String> {
    ai_session()
        .lock()
        .ok()
        .and_then(|mut g| g.current_code_for_owner())
}

/// `< 1 ms` Kill Switch: zeroes the 2FA code in RAM, sets tier to `OFF`, stops the Named Pipe
/// server, and refreshes GUI + Tray + 2FA dialog visuals.
pub(super) fn revoke_session_now(main_hwnd: HWND) {
    revoke_session_with_reason(
        main_hwnd,
        "[AI] Session REVOKED by user — bridge pipe closed & RAM 2FA code zeroized.",
    );
}

pub(super) fn revoke_session_with_reason(main_hwnd: HWND, log_reason: &str) {
    if let Ok(mut g) = ai_session().lock() {
        g.revoke();
    }
    stop_agent_bridge();
    crate::trace::record_span(0, 0, "ai.bridge", "session_revoked", 0, true, log_reason);
    if !main_hwnd.is_null() {
        unsafe {
            let h_rev = GetDlgItem(main_hwnd, ID_BTN_AI_REVOKE as i32);
            if !h_rev.is_null() {
                ShowWindow(h_rev, SW_HIDE);
            }
            let upd = UI.with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map(|s| s.push_log(log_reason.to_string()))
            });
            if let Some((hl, txt)) = upd {
                sync_log_control(hl, &txt);
            }
            InvalidateRect(main_hwnd, ptr::null(), 0);
            tray_sync_from_state(main_hwnd);
            refresh_ai_auth_window_state();
            let ahw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
            if !ahw.is_null() && IsWindow(ahw) != 0 {
                invalidate_with_children(ahw);
            }
        }
    }
}

pub fn note_request_dismissed() {
    if let Ok(mut g) = ai_session().lock() {
        g.note_request_dismissed();
    }
}

pub fn check_request_cooldown() -> Result<(), u64> {
    ai_session()
        .lock()
        .map(|g| g.check_request_cooldown())
        .unwrap_or(Ok(()))
}

pub fn current_tier() -> AiTier {
    let mut expired = false;
    let tier = ai_session()
        .lock()
        .map(|mut g| {
            expired = g.expire_if_due();
            g.current_tier()
        })
        .unwrap_or(AiTier::Off);
    if expired {
        stop_agent_bridge();
    }
    tier
}

pub fn is_active() -> bool {
    current_tier() != AiTier::Off
}

pub fn remaining_ttl_secs() -> Option<u64> {
    ai_session()
        .lock()
        .ok()
        .and_then(|mut g| g.remaining_ttl_secs())
}

/// Returns `(is_connected, last_client_pid, commands_served)` for the active 2FA session.
pub fn connection_info() -> (bool, Option<u32>, u64) {
    ai_session()
        .lock()
        .map(|g| g.connection_info())
        .unwrap_or((false, None, 0))
}

/// Returns `true` when at least one AI client has authenticated with the current 2FA code.
pub fn is_client_connected() -> bool {
    connection_info().0
}

/// Returns the non-hideable UI badge text when an AI session is active
/// (e.g. `"AI: LAB [14:32]"` while waiting, `"● AI: LAB [14:32]"` once connected).
pub fn banner_status() -> Option<(AiTier, String)> {
    let tier = current_tier();
    if tier == AiTier::Off {
        return None;
    }
    let connected = is_client_connected();
    let prefix = if connected { "● " } else { "" };
    let text = if let Some(rem) = remaining_ttl_secs() {
        format!("{prefix}{} [{:02}:{:02}]", tier.badge_short(), rem / 60, rem % 60)
    } else {
        format!("{prefix}{}", tier.badge_short())
    };
    Some((tier, text))
}

/// Verifies a presented 2FA code in constant time with 5-attempt automatic lockout,
/// returning `Ok((tier, first_connection, commands_served))`.
pub fn verify_token_ct_with_pid(
    presented: &str,
    client_pid: Option<u32>,
) -> Result<(AiTier, bool, u64), (&'static str, String, bool)> {
    let (outcome, first_conn, cmds) = ai_session()
        .lock()
        .map(|mut g| {
            let (out, first) = g.verify_and_track(presented, client_pid);
            let cmds = g.connection_info().2;
            (out, first, cmds)
        })
        .unwrap_or((
            VerifyOutcome::Denied {
                error_code: "ERR_INTERNAL",
                message: "AI session state lock poisoned.".to_string(),
                auto_revoked: false,
            },
            false,
            0,
        ));
    match outcome {
        VerifyOutcome::Authorized(tier) => Ok((tier, first_conn, cmds)),
        VerifyOutcome::Denied {
            error_code,
            message,
            auto_revoked,
        } => {
            if auto_revoked {
                stop_agent_bridge();
            }
            Err((error_code, message, auto_revoked))
        }
    }
}

/// Verifies a presented 2FA code in constant time with 5-attempt automatic lockout.
/// Returns `Ok(tier)` or `Err((error_code, msg, auto_revoked))`.
#[allow(dead_code)]
pub fn verify_token_ct(presented: &str) -> Result<AiTier, (&'static str, String, bool)> {
    verify_token_ct_with_pid(presented, None).map(|(tier, _, _)| tier)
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
    matches!(
        id,
        ID_BTN_AI_REVOKE
            | ID_HOME_BTN_REM_SEL
            | ID_BTN_EXPORT_CFG
            | ID_BTN_IMPORT_CFG
            | ID_CLOUD_BTN_CLEAR
            | ID_CLOUD_BTN_UNBIND_DEV
            | ID_CLOUD_BTN_UNBIND_BLE
            | ID_CLOUD_BTN_UPDATE_FW
            | ID_QR_BTN_LOGOUT
            | ID_QR_BTN_UNBIND_BLE
            | ID_CT_BTN_LOCK_ON
            | ID_CT_BTN_LOCK_OFF
            | ID_EDIT_LOCALKEY
            | ID_CLOUD_ACC_ID
            | ID_CLOUD_SECRET
            | ID_ADV_PWD
            | ID_ABOUT_BTN_AI_AUTH
            | ID_AIAUTH_CHK_ACCEPT..=ID_AIAUTH_BTN_REVOKE
    )
}

/// Authorizes an agent bridge action against the active [`AiTier`].
/// Hard-blocks any remote manipulation of the human-only 2FA consent dialog (`ai_auth`) or
/// its launcher button (`ID_ABOUT_BTN_AI_AUTH`) even in `UNRESTRICTED`!
pub fn authorize_action(
    tier: AiTier,
    action: &str,
    ctrl_id: Option<u16>,
    window: &str,
) -> Result<(), (&'static str, String)> {
    // Hard security invariant: NO AI tier (not even UNRESTRICTED) may inspect, open, click,
    // or manipulate the human-only 2FA consent window or its controls.
    if window.eq_ignore_ascii_case("ai_auth")
        || ctrl_id.is_some_and(|id| {
            id == ID_ABOUT_BTN_AI_AUTH
                || (ID_AIAUTH_CHK_ACCEPT..=ID_AIAUTH_BTN_REVOKE).contains(&id)
        })
    {
        return Err((
            "ERR_HUMAN_ONLY",
            "The 2FA authorization dialog is strictly human-only and cannot be accessed by AI."
                .to_string(),
        ));
    }

    if tier == AiTier::Off {
        return Err(("ERR_BRIDGE_OFF", "AI bridge is disabled (OFF).".to_string()));
    }
    let act = action.trim().to_ascii_lowercase();
    let is_read_only = matches!(
        act.as_str(),
        "ping" | "inspect" | "diff" | "pixel_probe" | "look" | "wait_idle" | "trace" | "gdi_stats" | "sim_status"
    );
    if is_read_only {
        return Ok(());
    }
    match tier {
        AiTier::Off => Err(("ERR_BRIDGE_OFF", "AI bridge is disabled (OFF).".to_string())),
        AiTier::AuditOnly => Err((
            "ERR_TIER_DENIED",
            format!("Action '{act}' denied under AI tier AUDIT_ONLY (read-only)."),
        )),
        AiTier::LightControl => {
            if matches!(act.as_str(), "set_slider" | "show" | "hide") {
                return Ok(());
            }
            if act == "click" && ctrl_id.is_some_and(is_light_control_ctrl_id) {
                return Ok(());
            }
            if act == "select" && ctrl_id == Some(ID_COMBO_SCENE) {
                return Ok(());
            }
            Err((
                "ERR_TIER_DENIED",
                format!("Action '{act}' (ctrl={ctrl_id:?}, win='{window}') requires tier FULL_LAB or UNRESTRICTED (current: LIGHT_CONTROL)."),
            ))
        }
        AiTier::FullLab => {
            if act == "close" && window.eq_ignore_ascii_case("main") {
                return Err((
                    "ERR_TIER_DENIED",
                    "Closing the main window is blocked under FULL_LAB (requires UNRESTRICTED).".to_string(),
                ));
            }
            if let Some(id) = ctrl_id {
                if is_destructive_or_secret_ctrl_id(id) {
                    return Err((
                        "ERR_TIER_DENIED",
                        format!("Destructive/secret control id={id} is blocked under FULL_LAB (requires UNRESTRICTED)."),
                    ));
                }
            }
            Ok(())
        }
        AiTier::Unrestricted => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ai_consent_2fa_lockout_and_human_only_dialog_guard() {
        // Explicit human consent is mandatory!
        let err = activate_session_with_consent(ptr::null_mut(), AiTier::LightControl, Some(300), false)
            .unwrap_err();
        assert_eq!(err.0, "ERR_CONSENT_REQUIRED");

        // Activate in RAM only
        let code = activate_session_with_consent(ptr::null_mut(), AiTier::LightControl, Some(300), true)
            .expect("activate 2fa");
        assert_eq!(code.len(), 14);
        assert!(is_active());
        assert_eq!(verify_token_ct(&code), Ok(AiTier::LightControl));
        assert!(verify_token_ct("WRONG-CODE-1234").is_err());

        // Tier matrix checks
        assert!(authorize_action(AiTier::AuditOnly, "inspect", None, "main").is_ok());
        assert!(authorize_action(AiTier::AuditOnly, "click", Some(ID_BTN_POWER_ON), "main").is_err());
        assert!(authorize_action(AiTier::LightControl, "click", Some(ID_BTN_POWER_ON), "main").is_ok());
        assert!(authorize_action(AiTier::LightControl, "click", Some(ID_BTN_EXPORT_CFG), "main").is_err());
        assert!(authorize_action(AiTier::FullLab, "click", Some(ID_CLOUD_BTN_UNBIND_DEV), "cloud").is_err());
        assert!(authorize_action(AiTier::Unrestricted, "click", Some(ID_CLOUD_BTN_UNBIND_DEV), "cloud").is_ok());

        // Human-only 2FA dialog is hard-blocked EVEN under UNRESTRICTED!
        assert_eq!(
            authorize_action(AiTier::Unrestricted, "inspect", None, "ai_auth").unwrap_err().0,
            "ERR_HUMAN_ONLY"
        );
        assert_eq!(
            authorize_action(AiTier::Unrestricted, "click", Some(ID_AIAUTH_BTN_REVEAL), "main").unwrap_err().0,
            "ERR_HUMAN_ONLY"
        );
        // Launcher button ID 368 in About & Options is also strictly human-only (prevents cooldown bypass!)
        assert_eq!(
            authorize_action(AiTier::Unrestricted, "click", Some(ID_ABOUT_BTN_AI_AUTH), "about").unwrap_err().0,
            "ERR_HUMAN_ONLY"
        );

        revoke_session_now(ptr::null_mut());
        assert!(!is_active());
        assert!(verify_token_ct(&code).is_err());
    }
}
