//! Human-Only AI Access Authorization (2FA) Dialog — Zero Disk Files & DWM Capture Shield.
//!
//! Security properties:
//! - Protected with `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` on Windows 10/11
//!   so PrintScreen, OBS, Discord screen-share, and Vision/Computer-Use AIs cannot capture the code.
//! - Mandatory User Responsibility checkbox (unchecked by default) gates `[Activate & Generate 2FA Code]`.
//! - Ephemeral 60-bit Base32 code (`XXXX-XXXX-XXXX`) lives strictly in RAM and starts **masked**
//!   (`••••-••••-••••`) until the user explicitly clicks `[Show Code]`.
//! - Hard-blocked from `agent_bridge` even under `UNRESTRICTED`.

use super::*;
use crate::ai_auth::{masked_2fa_code, AiTier};

pub(super) const ID_AIAUTH_CHK_ACCEPT: u16 = 440;
pub(super) const ID_AIAUTH_COMBO_TIER: u16 = 441;
pub(super) const ID_AIAUTH_COMBO_TTL: u16 = 442;
pub(super) const ID_AIAUTH_BTN_ACTIVATE: u16 = 443;
pub(super) const ID_AIAUTH_BTN_REVEAL: u16 = 444;
pub(super) const ID_AIAUTH_BTN_COPY: u16 = 445;
pub(super) const ID_AIAUTH_BTN_ROTATE: u16 = 446;
pub(super) const ID_AIAUTH_BTN_REVOKE: u16 = 447;
pub(super) const ID_AIAUTH_CHK_ALLOW_CLOUD: u16 = 448;
pub(super) const ID_AIAUTH_MAX_ID: u16 = ID_AIAUTH_CHK_ALLOW_CLOUD;

const AIAUTH_BASE_W: i32 = 584;
const AIAUTH_BASE_H: i32 = 538;

static G_AIAUTH_ACCEPTED: AtomicBool = AtomicBool::new(false);
static G_AIAUTH_ALLOW_CLOUD: AtomicBool = AtomicBool::new(false);
static G_AIAUTH_REVEALED: AtomicBool = AtomicBool::new(false);
static G_AIAUTH_PENDING_TIER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
static G_AIAUTH_PENDING_TTL: AtomicU32 = AtomicU32::new(900);
static G_AIAUTH_TIER_CMB: AtomicUsize = AtomicUsize::new(0);
static G_AIAUTH_TTL_CMB: AtomicUsize = AtomicUsize::new(0);

pub(super) fn ai_auth_terms_accepted() -> bool {
    G_AIAUTH_ACCEPTED.load(Ordering::Acquire)
}

pub(super) fn ai_auth_allow_cloud_checked() -> bool {
    G_AIAUTH_ALLOW_CLOUD.load(Ordering::Acquire)
}

pub(super) fn ai_auth_code_revealed() -> bool {
    G_AIAUTH_REVEALED.load(Ordering::Acquire)
}

/// Immediately auto-hides the plaintext 2FA code as soon as an AI client authenticates
/// and repaints the 2FA dialog so the user sees the live green CONNECTED banner right away.
pub(super) unsafe fn ai_auth_on_client_connected() {
    G_AIAUTH_REVEALED.store(false, Ordering::Release);
    refresh_ai_auth_window_state();
}

unsafe fn selected_tier_from_combo() -> AiTier {
    let hc = G_AIAUTH_TIER_CMB.load(Ordering::Acquire) as HWND;
    if hc.is_null() || IsWindow(hc) == 0 {
        return AiTier::from_u8(G_AIAUTH_PENDING_TIER.load(Ordering::Acquire));
    }
    match SendMessageW(hc, CB_GETCURSEL, 0, 0) {
        0 => AiTier::AuditOnly,
        1 => AiTier::LightControl,
        2 => AiTier::FullLab,
        3 => AiTier::Unrestricted,
        _ => AiTier::LightControl,
    }
}

unsafe fn selected_ttl_from_combo() -> Option<u64> {
    let hc = G_AIAUTH_TTL_CMB.load(Ordering::Acquire) as HWND;
    if hc.is_null() || IsWindow(hc) == 0 {
        let s = G_AIAUTH_PENDING_TTL.load(Ordering::Acquire) as u64;
        return if s == 0 { None } else { Some(s) };
    }
    match SendMessageW(hc, CB_GETCURSEL, 0, 0) {
        0 => Some(900),   // 15 min
        1 => Some(3600),  // 1 hour
        _ => None,        // No limit
    }
}

pub(super) unsafe fn sync_ai_auth_combos(hwnd: HWND) {
    let h_tier = G_AIAUTH_TIER_CMB.load(Ordering::Acquire) as HWND;
    if !h_tier.is_null() && IsWindow(h_tier) != 0 {
        let prev = SendMessageW(h_tier, CB_GETCURSEL, 0, 0);
        SendMessageW(h_tier, CB_RESETCONTENT, 0, 0);
        let items: [&str; 4] = if i18n::active_lang() == Lang::PtBr {
            [
                "Somente Leitura (Audit)",
                "Controle de Luz (Light Control)",
                "Laboratório GUI (Full Lab)",
                "Irrestrito (Alto Risco!)",
            ]
        } else {
            [
                "Audit Only (Read-Only)",
                "Light Control (Power/Color)",
                "Full Lab (GUI Testing)",
                "Unrestricted (High Risk!)",
            ]
        };
        for it in items {
            let w = to_wide(it);
            SendMessageW(h_tier, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
        let sel = if (0..=3).contains(&prev) {
            prev as usize
        } else {
            match AiTier::from_u8(G_AIAUTH_PENDING_TIER.load(Ordering::Acquire)) {
                AiTier::AuditOnly => 0,
                AiTier::FullLab => 2,
                AiTier::Unrestricted => 3,
                _ => 1,
            }
        };
        SendMessageW(h_tier, CB_SETCURSEL, sel, 0);
    }

    let h_ttl = G_AIAUTH_TTL_CMB.load(Ordering::Acquire) as HWND;
    if !h_ttl.is_null() && IsWindow(h_ttl) != 0 {
        let prev = SendMessageW(h_ttl, CB_GETCURSEL, 0, 0);
        SendMessageW(h_ttl, CB_RESETCONTENT, 0, 0);
        let items: [&str; 3] = if i18n::active_lang() == Lang::PtBr {
            ["15 min", "1 hora", "Sem limite"]
        } else {
            ["15 min", "1 hour", "No limit"]
        };
        for it in items {
            let w = to_wide(it);
            SendMessageW(h_ttl, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
        let sel = if (0..=2).contains(&prev) {
            prev as usize
        } else {
            match G_AIAUTH_PENDING_TTL.load(Ordering::Acquire) {
                0 => 2,
                1801..=u32::MAX => 1,
                _ => 0,
            }
        };
        SendMessageW(h_ttl, CB_SETCURSEL, sel, 0);
    }
    let _ = hwnd;
}

pub(super) unsafe fn refresh_ai_auth_window_state() {
    let hw = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
    if hw.is_null() || IsWindow(hw) == 0 {
        return;
    }
    let active = ai_consent::is_active();
    if !active {
        G_AIAUTH_REVEALED.store(false, Ordering::Release);
    }
    let accepted = G_AIAUTH_ACCEPTED.load(Ordering::Acquire);
    let h_act = GetDlgItem(hw, ID_AIAUTH_BTN_ACTIVATE as i32);
    if !h_act.is_null() {
        EnableWindow(h_act, if accepted { 1 } else { 0 });
    }
    for id in [
        ID_AIAUTH_BTN_REVEAL,
        ID_AIAUTH_BTN_COPY,
        ID_AIAUTH_BTN_ROTATE,
        ID_AIAUTH_BTN_REVOKE,
    ] {
        let hb = GetDlgItem(hw, id as i32);
        if !hb.is_null() {
            EnableWindow(hb, if active { 1 } else { 0 });
        }
    }
    let _ = RedrawWindow(
        hw,
        ptr::null(),
        ptr::null_mut(),
        RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
    );
}

unsafe extern "system" fn ai_auth_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            if allow_audit_minmaxinfo(lparam) {
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CREATE => {
            let p = G_SCALE_PCT.load(Ordering::Acquire);
            let s = |v: i32| sc(v, p);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;

            // Reset consent & Cloud opt-in checkboxes on every fresh dialog open unless already active
            let already_active = ai_consent::is_active();
            G_AIAUTH_ACCEPTED.store(already_active, Ordering::Release);
            G_AIAUTH_ALLOW_CLOUD.store(if already_active { ai_consent::allow_cloud() } else { false }, Ordering::Release);
            G_AIAUTH_REVEALED.store(false, Ordering::Release);

            let h_chk = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(133), s(24), s(24), ID_AIAUTH_CHK_ACCEPT, f_bold);
            let h_tier = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(122),
                s(171),
                s(226),
                s(150),
                ID_AIAUTH_COMBO_TIER,
                f_ui,
            );
            let h_ttl = create_child(
                hwnd,
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP,
                s(438),
                s(171),
                s(118),
                s(140),
                ID_AIAUTH_COMBO_TTL,
                f_ui,
            );
            G_AIAUTH_TIER_CMB.store(h_tier as usize, Ordering::Release);
            G_AIAUTH_TTL_CMB.store(h_ttl as usize, Ordering::Release);
            sync_ai_auth_combos(hwnd);

            let h_chk_cloud = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(206), s(24), s(24), ID_AIAUTH_CHK_ALLOW_CLOUD, f_bold);
            let h_act = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(242), s(528), s(34), ID_AIAUTH_BTN_ACTIVATE, f_bold);
            let h_rev = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(28), s(474), s(126), s(34), ID_AIAUTH_BTN_REVEAL, f_bold);
            let h_cpy = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(162), s(474), s(126), s(34), ID_AIAUTH_BTN_COPY, f_bold);
            let h_rot = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(296), s(474), s(126), s(34), ID_AIAUTH_BTN_ROTATE, f_bold);
            let h_kil = create_child(hwnd, "BUTTON", "", BS_OWNERDRAW | WS_TABSTOP, s(430), s(474), s(126), s(34), ID_AIAUTH_BTN_REVOKE, f_bold);

            EnableWindow(h_act, if already_active { 1 } else { 0 });
            for hb in [h_rev, h_cpy, h_rot, h_kil] {
                EnableWindow(hb, if already_active { 1 } else { 0 });
            }

            let h_tip = create_tooltip_window(hwnd, p);
            if !h_tip.is_null() {
                add_tooltip(h_tip, hwnd, h_chk, "Required: confirm that you accept responsibility for all actions performed by the AI under the chosen tier.");
                add_tooltip(h_tip, hwnd, h_chk_cloud, "Optional (OFF by default): allow the AI to invoke rate-limited Tuya Cloud calls (max 6/min, 40/session) with global WAF/429 circuit breaker protection.");
                add_tooltip(h_tip, hwnd, h_tier, "Choose the maximum capability tier granted to this 2FA session.");
                add_tooltip(h_tip, hwnd, h_ttl, "Automatic expiration time limit for this 2FA session.");
                add_tooltip(h_tip, hwnd, h_act, "Start the local Named Pipe bridge and generate an ephemeral 60-bit RAM-only 2FA code (zero files written to disk).");
                add_tooltip(h_tip, hwnd, h_rev, "Toggle visibility of the 2FA code (starts masked to protect screen-sharing).");
                add_tooltip(h_tip, hwnd, h_cpy, "Copy the ephemeral 2FA code to clipboard to share with your chosen AI.");
                add_tooltip(h_tip, hwnd, h_rot, "Generate a fresh 2FA code immediately (invalidates the previous code and re-masks).");
                add_tooltip(h_tip, hwnd, h_kil, "Kill Switch (<1ms): immediately close the Named Pipe bridge and zeroize the 2FA code in RAM.");
            }
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC => {
            SetTextColor(wparam as HDC, col_text());
            SetBkColor(wparam as HDC, col_input_bg());
            G_BRUSH_INPUT.load(Ordering::Relaxed) as LRESULT
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONUP => {
            // Allow clicking the label text beside either checkbox to toggle it cleanly
            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let x = (lparam as i32 & 0xFFFF) as i16 as i32;
            let y = ((lparam as i32 >> 16) & 0xFFFF) as i16 as i32;
            if x >= sc(56, p) && x <= sc(556, p) && y >= sc(128, p) && y <= sc(164, p) {
                let next = !G_AIAUTH_ACCEPTED.load(Ordering::Acquire);
                G_AIAUTH_ACCEPTED.store(next, Ordering::Release);
                refresh_ai_auth_window_state();
            } else if x >= sc(56, p) && x <= sc(556, p) && y >= sc(202, p) && y <= sc(236, p) {
                let next = !G_AIAUTH_ALLOW_CLOUD.load(Ordering::Acquire);
                G_AIAUTH_ALLOW_CLOUD.store(next, Ordering::Release);
                refresh_ai_auth_window_state();
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut cr = RECT::default();
            GetClientRect(hwnd, &mut cr);
            let br = CreateSolidBrush(col_bg());
            FillRect(hdc, &cr, br);
            DeleteObject(br);

            let p = G_SCALE_PCT.load(Ordering::Relaxed);
            let s = |v: i32| sc(v, p);
            let rad = s(10);
            let f_bold = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
            let f_ui = G_FONT_UI.load(Ordering::Relaxed) as HFONT;
            let f_code = create_font(-s(24), FW_BOLD, "Consolas");

            let sel_tier = selected_tier_from_combo();
            let is_high_risk = sel_tier.is_high_risk();
            let active = ai_consent::is_active();
            let revealed = G_AIAUTH_REVEALED.load(Ordering::Acquire);
            let (connected, conn_pid, conn_cmds) = ai_consent::connection_info();

            // Card 1: Responsibility, Capability Level & Cloud Opt-in (14..312)
            let card1 = RECT { left: s(16), top: s(14), right: cr.right - s(16), bottom: s(312) };
            let card1_bd = if is_high_risk { rgb(220, 38, 38) } else { col_border() };
            draw_round_box(hdc, card1, col_card(), card1_bd, rad);
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);

            draw_text(
                hdc,
                t(TextKey::AiAuthCardTerms),
                RECT { left: s(28), top: s(20), right: cr.right - s(28), bottom: s(40) },
                if is_high_risk { col_amber() } else { col_blue() },
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let terms_txt = if is_high_risk {
                t(TextKey::AiAuthTermsUnrestrictedWarn)
            } else {
                t(TextKey::AiAuthTermsBody)
            };
            draw_text(
                hdc,
                terms_txt,
                RECT { left: s(28), top: s(43), right: cr.right - s(28), bottom: s(126) },
                if is_high_risk { col_amber() } else { col_muted() },
                if is_high_risk { f_bold } else { f_ui },
                DT_LEFT | DT_WORDBREAK,
            );

            // Checkbox 1 text beside ID_AIAUTH_CHK_ACCEPT
            draw_text(
                hdc,
                t(TextKey::AiAuthChkAccept),
                RECT { left: s(60), top: s(129), right: cr.right - s(28), bottom: s(163) },
                col_text(),
                f_bold,
                DT_LEFT | DT_WORDBREAK,
            );

            // Tier & TTL labels
            draw_text(
                hdc,
                t(TextKey::AiAuthLblTier),
                RECT { left: s(28), top: s(171), right: s(118), bottom: s(197) },
                col_muted(),
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            draw_text(
                hdc,
                t(TextKey::AiAuthLblTtl),
                RECT { left: s(354), top: s(171), right: s(432), bottom: s(197) },
                col_muted(),
                f_bold,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );

            // Checkbox 2 text beside ID_AIAUTH_CHK_ALLOW_CLOUD (LAN-first default OFF)
            draw_text(
                hdc,
                t(TextKey::AiAuthChkAllowCloud),
                RECT { left: s(60), top: s(203), right: cr.right - s(28), bottom: s(236) },
                if ai_auth_allow_cloud_checked() { col_amber() } else { col_muted() },
                f_ui,
                DT_LEFT | DT_WORDBREAK,
            );

            // Screen-capture shield notice
            draw_text(
                hdc,
                t(TextKey::AiAuthCaptureShieldOn),
                RECT { left: s(28), top: s(283), right: cr.right - s(28), bottom: s(304) },
                col_green(),
                f_ui,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            // Card 2: Ephemeral 2FA Session Code & Live Safety Governor (320..522)
            let card2 = RECT { left: s(16), top: s(320), right: cr.right - s(16), bottom: s(522) };
            let card2_bd = if active && connected { col_green() } else { col_border() };
            draw_round_box(hdc, card2, col_card(), card2_bd, rad);
            draw_text(
                hdc,
                t(TextKey::AiAuthCardCode),
                RECT { left: s(28), top: s(327), right: cr.right - s(28), bottom: s(347) },
                if active && connected { col_green() } else { col_blue() },
                f_bold,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            let code_box = RECT { left: s(28), top: s(354), right: cr.right - s(28), bottom: s(410) };
            let box_bg = if active && connected && !revealed {
                col_green_bg()
            } else {
                col_input_bg()
            };
            let box_bd = if active {
                if connected || revealed { col_green() } else { col_amber() }
            } else {
                col_border()
            };
            draw_round_box(hdc, code_box, box_bg, box_bd, s(8));
            G_AUDIT_DRAW_BG.store(box_bg, Ordering::Relaxed);
            if active && connected && !revealed {
                let pid_str = conn_pid
                    .map(|id| format!("PID {id}"))
                    .unwrap_or_else(|| "local".to_string());
                let conn_title = if i18n::active_lang() == Lang::PtBr {
                    format!("● IA CONECTADA ({pid_str} · {conn_cmds} cmd)")
                } else {
                    format!("● AI CONNECTED ({pid_str} · {conn_cmds} cmd)")
                };
                let conn_sub = if i18n::active_lang() == Lang::PtBr {
                    format!("Código ocultado por segurança ({})", masked_2fa_code())
                } else {
                    format!("Code auto-hidden for safety ({})", masked_2fa_code())
                };
                draw_text(
                    hdc,
                    &conn_title,
                    RECT { left: code_box.left + s(8), top: code_box.top + s(6), right: code_box.right - s(8), bottom: code_box.top + s(30) },
                    col_green(),
                    f_bold,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                draw_text(
                    hdc,
                    &conn_sub,
                    RECT { left: code_box.left + s(8), top: code_box.top + s(30), right: code_box.right - s(8), bottom: code_box.bottom - s(4) },
                    col_text(),
                    f_ui,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            } else if active {
                let disp = if revealed {
                    ai_consent::current_code_for_owner().unwrap_or_else(|| masked_2fa_code().to_string())
                } else {
                    masked_2fa_code().to_string()
                };
                draw_text(
                    hdc,
                    &disp,
                    code_box,
                    if revealed { col_green() } else { col_amber() },
                    f_code,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            } else {
                draw_text(
                    hdc,
                    t(TextKey::AiAuthStatusOff),
                    RECT {
                        left: code_box.left + s(10),
                        top: code_box.top + s(6),
                        right: code_box.right - s(10),
                        bottom: code_box.bottom - s(6),
                    },
                    col_muted(),
                    f_ui,
                    DT_CENTER | DT_WORDBREAK,
                );
            }

            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
            let hint_owned: String;
            let (hint_txt, hint_col) = if active && connected {
                let pid_str = conn_pid
                    .map(|id| format!("PID {id}"))
                    .unwrap_or_else(|| "local".to_string());
                hint_owned = if i18n::active_lang() == Lang::PtBr {
                    format!("Sessão em uso ({pid_str} · {conn_cmds} cmd) — clique [Revogar] para encerrar.")
                } else {
                    format!("Live AI session ({pid_str} · {conn_cmds} cmd) — click [Revoke Now] anytime to stop.")
                };
                (hint_owned.as_str(), col_green())
            } else if !active || !revealed {
                (t(TextKey::AiAuthCodeHiddenHint), col_muted())
            } else {
                (t(TextKey::AiAuthCodeVisibleHint), col_muted())
            };
            draw_text(
                hdc,
                hint_txt,
                RECT { left: s(28), top: s(416), right: cr.right - s(28), bottom: s(438) },
                hint_col,
                f_ui,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            // Live Safety Governor telemetry line (G6)
            let gsnap = ai_consent::governor_snapshot();
            let cloud_part = if gsnap.cloud_circuit_open_secs > 0 {
                if i18n::active_lang() == Lang::PtBr {
                    format!("Nuvem: PAUSADA {}s (WAF/429)", gsnap.cloud_circuit_open_secs)
                } else {
                    format!("Cloud: PAUSED {}s (WAF/429)", gsnap.cloud_circuit_open_secs)
                }
            } else if gsnap.allow_cloud {
                if i18n::active_lang() == Lang::PtBr {
                    format!("Nuvem: {}/{}", gsnap.cloud_calls_session, gsnap.cloud_calls_session_max)
                } else {
                    format!("Cloud: {}/{}", gsnap.cloud_calls_session, gsnap.cloud_calls_session_max)
                }
            } else if i18n::active_lang() == Lang::PtBr {
                "Nuvem: OFF (Só LAN)".to_string()
            } else {
                "Cloud: OFF (LAN-only)".to_string()
            };
            let guard_line = if i18n::active_lang() == Lang::PtBr {
                format!(
                    "Guarda IA: ON · Cmd {}/{} · HW {}/{} · {cloud_part}",
                    gsnap.commands_session,
                    gsnap.commands_session_max,
                    gsnap.hw_writes_hour,
                    gsnap.hw_writes_hour_max,
                )
            } else {
                format!(
                    "Safety Guard: ON · Cmd {}/{} · HW {}/{} · {cloud_part}",
                    gsnap.commands_session,
                    gsnap.commands_session_max,
                    gsnap.hw_writes_hour,
                    gsnap.hw_writes_hour_max,
                )
            };
            let guard_col = if gsnap.cloud_circuit_open_secs > 0 || gsnap.blocked_total > 0 {
                col_amber()
            } else {
                col_muted()
            };
            draw_text(
                hdc,
                &guard_line,
                RECT { left: s(28), top: s(442), right: cr.right - s(28), bottom: s(464) },
                guard_col,
                f_ui,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );

            DeleteObject(f_code);
            G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
            EndPaint(hwnd, &ps);
            0
        }
        WM_DRAWITEM => {
            if lparam != 0 {
                let dis = &*(lparam as *const DRAWITEMSTRUCT);
                draw_owner_button(dis);
            }
            1
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as WORD;
            if code == CBN_SELCHANGE && matches!(id, ID_AIAUTH_COMBO_TIER | ID_AIAUTH_COMBO_TTL) {
                InvalidateRect(hwnd, ptr::null(), 0);
                return 0;
            }
            if code == BN_CLICKED {
                let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                match id {
                    ID_AIAUTH_CHK_ACCEPT => {
                        let next = !G_AIAUTH_ACCEPTED.load(Ordering::Acquire);
                        G_AIAUTH_ACCEPTED.store(next, Ordering::Release);
                        refresh_ai_auth_window_state();
                    }
                    ID_AIAUTH_CHK_ALLOW_CLOUD => {
                        let next = !G_AIAUTH_ALLOW_CLOUD.load(Ordering::Acquire);
                        G_AIAUTH_ALLOW_CLOUD.store(next, Ordering::Release);
                        refresh_ai_auth_window_state();
                    }
                    ID_AIAUTH_BTN_ACTIVATE => {
                        let accepted = G_AIAUTH_ACCEPTED.load(Ordering::Acquire);
                        let allow_cloud = G_AIAUTH_ALLOW_CLOUD.load(Ordering::Acquire);
                        let tier = selected_tier_from_combo();
                        let ttl = selected_ttl_from_combo();
                        if ai_consent::activate_session_with_consent_opts(
                            main_hw,
                            tier,
                            ttl,
                            accepted,
                            allow_cloud,
                        )
                        .is_ok()
                        {
                            // Always start masked (`••••-••••-••••`) until user explicitly clicks [Show Code]
                            G_AIAUTH_REVEALED.store(false, Ordering::Release);
                            refresh_ai_auth_window_state();
                            let ahw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
                            if !ahw.is_null() && IsWindow(ahw) != 0 {
                                invalidate_with_children(ahw);
                            }
                        }
                    }
                    ID_AIAUTH_BTN_REVEAL => {
                        if ai_consent::is_active() {
                            let next = !G_AIAUTH_REVEALED.load(Ordering::Acquire);
                            G_AIAUTH_REVEALED.store(next, Ordering::Release);
                            refresh_ai_auth_window_state();
                        }
                    }
                    ID_AIAUTH_BTN_COPY => {
                        if !G_AUDIT_MODE.load(Ordering::Relaxed) {
                            if let Some(code_str) = ai_consent::current_code_for_owner() {
                                let ok = copy_text_to_clipboard(hwnd, &code_str);
                                let upd = UI.with(|c| {
                                    c.borrow_mut().as_mut().map(|s| {
                                        s.push_log(if ok {
                                            "[AI] Copied ephemeral 2FA code to clipboard (never logged or saved to disk).".to_string()
                                        } else {
                                            "[AI] Failed to open Windows clipboard.".to_string()
                                        })
                                    })
                                });
                                if let Some((hl, txt)) = upd {
                                    sync_log_control(hl, &txt);
                                }
                            }
                        }
                    }
                    ID_AIAUTH_BTN_ROTATE => {
                        if ai_consent::rotate_session_code(main_hw).is_ok() {
                            G_AIAUTH_REVEALED.store(false, Ordering::Release);
                            refresh_ai_auth_window_state();
                        }
                    }
                    ID_AIAUTH_BTN_REVOKE => {
                        ai_consent::revoke_session_now(main_hw);
                        G_AIAUTH_ALLOW_CLOUD.store(false, Ordering::Release);
                        G_AIAUTH_REVEALED.store(false, Ordering::Release);
                        refresh_ai_auth_window_state();
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CLOSE => {
            if !ai_consent::is_active() && !G_AUDIT_MODE.load(Ordering::Relaxed) {
                ai_consent::note_request_dismissed();
            }
            restore_parent_focus(ptr::null_mut());
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            G_AIAUTH_REVEALED.store(false, Ordering::Release);
            G_AIAUTH_TIER_CMB.store(0, Ordering::Release);
            G_AIAUTH_TTL_CMB.store(0, Ordering::Release);
            G_AI_AUTH_HWND.store(0, Ordering::Release);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Opens the human-only AI 2FA Authorization dialog, optionally pre-selecting a suggested tier/TTL.
/// Applies `WDA_EXCLUDEFROMCAPTURE` outside `--ui-audit` so screen captures cannot read the 2FA code.
pub(super) unsafe fn open_ai_auth_window(
    owner: HWND,
    suggested_tier: Option<AiTier>,
    suggested_ttl_secs: Option<u64>,
) {
    if let Some(t) = suggested_tier.filter(|&x| x != AiTier::Off) {
        G_AIAUTH_PENDING_TIER.store(t as u8, Ordering::Release);
    }
    if let Some(ttl) = suggested_ttl_secs {
        G_AIAUTH_PENDING_TTL.store(ttl.min(u32::MAX as u64) as u32, Ordering::Release);
    }

    let existing = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        refresh_ai_auth_window_state();
        return;
    }

    let hinst = GetModuleHandleW(ptr::null());
    let cls_name = to_wide("SmartBulbAiAuthWinClass");
    if !G_AI_AUTH_REG.load(Ordering::Acquire) {
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(ai_auth_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: app_icon,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: app_icon_sm,
        };
        if RegisterClassExW(&wc) != 0 {
            G_AI_AUTH_REG.store(true, Ordering::Release);
        }
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let real_owner = resolve_main_owner(owner);
    let (x, y, w, h) = subwindow_centered_rect(real_owner, AIAUTH_BASE_W, AIAUTH_BASE_H, style);
    let title = to_wide(t(TextKey::AiAuthWinTitle));
    let hw = CreateWindowExW(
        0,
        cls_name.as_ptr(),
        title.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        real_owner,
        ptr::null_mut(),
        hinst,
        ptr::null_mut(),
    );
    if !hw.is_null() {
        G_AI_AUTH_HWND.store(hw as usize, Ordering::Release);
        if !G_AUDIT_MODE.load(Ordering::Relaxed) {
            // Shield window from OBS, Discord, PrintScreen & Vision AIs at Windows DWM level!
            let _ = SetWindowDisplayAffinity(hw, WDA_EXCLUDEFROMCAPTURE);
        }
        apply_window_theme_chrome(hw);
        ShowWindow(hw, audit_show_cmd());
        UpdateWindow(hw);
    }
}
