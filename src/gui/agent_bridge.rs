//! Opt-in local Win32 Agent Vision & Control Bridge (`SmartBulbLAN.exe --agent-bridge`).
//!
//! Enables AI agents and local accessibility/automation scripts to **see** any open
//! SmartBulb-LAN window as a lossless pixel-accurate PNG (`PrintWindow` with automatic
//! visual redaction of sensitive fields) AND **operate** real Win32 controls by `(x, y)`
//! coordinates, button label/ID, slider, combo box, or text input — strictly over a local
//! Windows Named Pipe (`PIPE_REJECT_REMOTE_CLIENTS`, zero TCP ports, zero external crates).

use super::ai_consent::{self, AiTier};
use super::pixel_oracle;
use super::*;
use serde_json::{json, Map as JsonMap, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::{mpsc, Arc};

pub fn parse_agent_bridge_arg<I>(args: I) -> bool
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .any(|a| a == "--agent-bridge" || a == "--agent-vision")
}

struct PendingPngCapture {
    cw: i32,
    ch: i32,
    bgra: Vec<u8>,
    out_path: PathBuf,
    display_path: String,
}

struct AgentReply {
    json: Value,
    pending_png: Option<PendingPngCapture>,
}

struct AgentDispatch {
    req: Value,
    tier: AiTier,
    reply_tx: mpsc::SyncSender<AgentReply>,
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone)]
struct CompactCtrlSnap {
    id: u16,
    name: String,
    value: String,
    enabled: bool,
    rect: [i32; 4],
}

#[derive(Clone)]
struct CompactWindowSnap {
    state_hash: String,
    bulb_json: Value,
    controls: HashMap<u16, CompactCtrlSnap>,
}

static AGENT_QUEUE: OnceLock<Mutex<VecDeque<AgentDispatch>>> = OnceLock::new();
static LAST_SNAPS: OnceLock<Mutex<HashMap<String, CompactWindowSnap>>> = OnceLock::new();
static G_AGENT_STOP: AtomicBool = AtomicBool::new(false);
static G_AGENT_RUNNING: AtomicBool = AtomicBool::new(false);

fn last_snaps() -> &'static Mutex<HashMap<String, CompactWindowSnap>> {
    LAST_SNAPS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn agent_queue() -> &'static Mutex<VecDeque<AgentDispatch>> {
    AGENT_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub(super) fn stop_agent_bridge() {
    G_AGENT_STOP.store(true, Ordering::Release);
    // Wake a blocked ConnectNamedPipe by briefly touching the local pipe if active
    if G_AGENT_RUNNING.load(Ordering::Acquire) {
        let _ = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(AGENT_BRIDGE_PIPE_NAME);
    }
}

/// Validates that an agent-requested PNG screenshot path is strictly a local `.png` file
/// (rejecting UNC/device paths, `..` traversal, NTFS ADS, Windows reserved names, symlinks,
/// Startup/system folders, and the running executable's own folder).
pub(super) fn validate_safe_png_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        return Err("Invalid png_path: path is empty or contains control/NUL characters.".to_string());
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err("Invalid png_path: UNC and Win32 device paths are not allowed.".to_string());
    }
    // V6: Reject NTFS Alternate Data Streams (`:` anywhere except Windows drive letter at byte index 1)
    let after_drive = if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        &trimmed[2..]
    } else {
        trimmed
    };
    if after_drive.contains(':') {
        return Err("Invalid png_path: NTFS Alternate Data Streams (':') are not allowed.".to_string());
    }
    let p = Path::new(trimmed);
    for comp in p.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Invalid png_path: parent directory traversal ('..') is not allowed.".to_string());
        }
    }
    // V6: Reject Windows reserved DOS device stems (CON.png, NUL.png, PRN.png, AUX.png, COM1..9, LPT1..9)
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_uppercase();
    let is_reserved_dos = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if stem.is_empty() || is_reserved_dos {
        return Err(format!("Invalid png_path: reserved Windows device name '{stem}' is not allowed."));
    }
    let is_png = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !is_png {
        return Err("Invalid png_path: output file must have a '.png' extension.".to_string());
    }
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("Failed to resolve current directory: {e}"))?
            .join(p)
    };
    let lower = resolved.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    for blocked in [
        "\\windows\\",
        "\\program files\\",
        "\\program files (x86)\\",
        "\\programdata\\",
        "\\start menu\\programs\\startup\\",
    ] {
        if lower.contains(blocked) {
            return Err(format!("Refused to write PNG inside protected system/startup path: {}", resolved.display()));
        }
    }
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let exe_low = exe_dir.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
            if !exe_low.is_empty() && lower.starts_with(&format!("{exe_low}\\")) {
                return Err("Refused to write PNG inside SmartBulb-LAN's own application directory.".to_string());
            }
        }
    }
    // Reject symlinks/junctions on the target itself or any existing parent directory.
    let mut probe = Some(resolved.as_path());
    while let Some(cur) = probe {
        if let Ok(meta) = std::fs::symlink_metadata(cur) {
            if meta.file_type().is_symlink() {
                return Err(format!("Refused to write PNG through symlink/reparse point: {}", cur.display()));
            }
        }
        probe = cur.parent();
    }
    Ok(resolved)
}

/// Spawns the local Named Pipe listener thread (owner-only DACL, `FILE_FLAG_FIRST_PIPE_INSTANCE`,
/// `PIPE_REJECT_REMOTE_CLIENTS`, single persistent pipe instance).
/// Every command is marshaled onto the Win32 GUI thread via `WM_APP_AGENT_CMD` so GDI and
/// thread-local `UI` state are always accessed safely, while PNG encoding/disk I/O run off-thread.
pub(super) fn start_agent_bridge(main_hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || main_hwnd.is_null() {
        return;
    }
    if G_AGENT_RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    G_AGENT_STOP.store(false, Ordering::Release);
    let hwnd_raw = main_hwnd as usize;

    thread::spawn(move || {
        let pipe_w = to_wide(AGENT_BRIDGE_PIPE_NAME);
        // Restrict pipe access strictly to Owner Rights (current user) + SYSTEM (purely in-memory SD).
        let sddl_w = to_wide("D:(A;;GA;;;OW)(A;;GA;;;SY)");
        let mut sd_ptr: *mut c_void = ptr::null_mut();
        let has_sd = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                SDDL_REVISION_1,
                &mut sd_ptr,
                ptr::null_mut(),
            ) != 0
                && !sd_ptr.is_null()
        };
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as DWORD,
            lpSecurityDescriptor: sd_ptr,
            bInheritHandle: 0,
        };
        let sa_ptr = if has_sd {
            &mut sa as *mut SECURITY_ATTRIBUTES as *mut c_void
        } else {
            ptr::null_mut()
        };

        let h_pipe = unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65_536,
                65_536,
                2_000,
                sa_ptr,
            )
        };
        if has_sd && !sd_ptr.is_null() {
            unsafe {
                let _ = LocalFree(sd_ptr);
            }
        }
        if h_pipe.is_null() || h_pipe == (-1isize) as HANDLE {
            G_AGENT_RUNNING.store(false, Ordering::Release);
            return;
        }

        while !G_AGENT_STOP.load(Ordering::Acquire) {
            let connected = unsafe {
                let ok = ConnectNamedPipe(h_pipe, ptr::null_mut()) != 0;
                ok || GetLastError() == ERROR_PIPE_CONNECTED
            };
            if !connected || G_AGENT_STOP.load(Ordering::Acquire) {
                unsafe {
                    let _ = DisconnectNamedPipe(h_pipe);
                }
                if G_AGENT_STOP.load(Ordering::Acquire) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
                continue;
            }

            let mut client_pid: DWORD = 0;
            unsafe {
                let _ = GetNamedPipeClientProcessId(h_pipe, &mut client_pid);
            }

            // Read one JSON line (capped at 64 KB)
            let mut req_bytes = Vec::with_capacity(512);
            let mut buf = [0u8; 4096];
            loop {
                let mut n_read: DWORD = 0;
                let ok = unsafe {
                    ReadFile(
                        h_pipe,
                        buf.as_mut_ptr() as *mut c_void,
                        buf.len() as DWORD,
                        &mut n_read,
                        ptr::null_mut(),
                    ) != 0
                };
                if !ok || n_read == 0 {
                    break;
                }
                req_bytes.extend_from_slice(&buf[..n_read as usize]);
                if req_bytes.contains(&b'\n') || req_bytes.len() >= 65_536 {
                    break;
                }
            }

            let line = String::from_utf8_lossy(&req_bytes);
            let trimmed = line.trim();
            let mut should_stop_after_reply = false;
            let resp_val = if trimmed.is_empty() {
                json!({ "ok": false, "error_code": "ERR_EMPTY_CMD", "error": "Empty agent command" })
            } else {
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(v) => {
                        let token = v["token"].as_str().unwrap_or("");
                        match ai_consent::verify_token_ct_with_pid(
                            token,
                            (client_pid != 0).then_some(client_pid),
                        ) {
                            Err((code, msg, auto_revoked)) => {
                                crate::trace::record_span(
                                    0,
                                    0,
                                    "ai.bridge",
                                    "auth_denied",
                                    0,
                                    false,
                                    format!("pid={client_pid} code={code} auto_revoked={auto_revoked}"),
                                );
                                if auto_revoked {
                                    should_stop_after_reply = true;
                                    let hw = hwnd_raw as HWND;
                                    if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                        let kind = if code == "ERR_LOCKED_OUT" { 1usize } else { 0usize };
                                        unsafe {
                                            let _ = PostMessageW(hw, WM_APP_AI_REVOKED, kind, 0);
                                        }
                                    }
                                }
                                json!({ "ok": false, "error_code": code, "error": msg, "client_pid": client_pid })
                            }
                            Ok((tier, first_conn, _cmds)) => {
                                let hw = hwnd_raw as HWND;
                                if !hw.is_null()
                                    && unsafe { IsWindow(hw) } != 0
                                    && (first_conn || G_AI_AUTH_HWND.load(Ordering::Acquire) != 0)
                                {
                                    unsafe {
                                        let _ = PostMessageW(
                                            hw,
                                            WM_APP_AI_CONNECTED,
                                            client_pid as WPARAM,
                                            if first_conn { 1 } else { 0 },
                                        );
                                    }
                                }
                                let action = v["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                                let win_name = v["window"].as_str().unwrap_or("main");
                                crate::trace::record_span(
                                    0,
                                    0,
                                    "ai.bridge",
                                    "auth_ok",
                                    0,
                                    true,
                                    format!("pid={client_pid} tier={} action={action}", tier.code_name()),
                                );
                                if let Err((code, msg)) = ai_consent::authorize_action(tier, &action, None, win_name) {
                                    match ai_consent::governor_record_external_denial(code, msg) {
                                        ai_consent::GuardDecision::AutoRevoke { error_code, message } => {
                                            should_stop_after_reply = true;
                                            let hw = hwnd_raw as HWND;
                                            if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                                unsafe {
                                                    let _ = PostMessageW(hw, WM_APP_AI_REVOKED, 2, 0);
                                                }
                                            }
                                            json!({ "ok": false, "error_code": error_code, "error": message, "auto_revoked": true, "ai_tier": tier.code_name() })
                                        }
                                        ai_consent::GuardDecision::Deny { error_code, message, .. } => {
                                            json!({ "ok": false, "error_code": error_code, "error": message, "ai_tier": tier.code_name() })
                                        }
                                        _ => json!({ "ok": false, "error_code": code, "ai_tier": tier.code_name() }),
                                    }
                                } else if action == "wait_idle" {
                                    let timeout_ms = v["timeout_ms"].as_u64().unwrap_or(10_000).clamp(100, 60_000);
                                    handle_wait_idle(hwnd_raw, timeout_ms)
                                } else if action == "dialog" {
                                    // V2: Route `dialog` strictly through Safety Governor (G4) + AutoRevoke handling!
                                    match ai_consent::governor_check(ai_consent::GuardOp::ReadOnly) {
                                        ai_consent::GuardDecision::AutoRevoke { error_code, message } => {
                                            should_stop_after_reply = true;
                                            let hw = hwnd_raw as HWND;
                                            if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                                unsafe {
                                                    let _ = PostMessageW(hw, WM_APP_AI_REVOKED, 2, 0);
                                                }
                                            }
                                            json!({ "ok": false, "error_code": error_code, "error": message, "auto_revoked": true })
                                        }
                                        ai_consent::GuardDecision::Deny { error_code, message, retry_after_ms } => {
                                            json!({ "ok": false, "error_code": error_code, "error": message, "retry_after_ms": retry_after_ms })
                                        }
                                        _ => {
                                            let dr = handle_modal_dialog_on_pipe_thread(&v);
                                            if dr["auto_revoked"].as_bool() == Some(true)
                                                || dr["error_code"].as_str() == Some("ERR_AI_RUNAWAY_REVOKED")
                                            {
                                                should_stop_after_reply = true;
                                                let hw = hwnd_raw as HWND;
                                                if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                                    unsafe {
                                                        let _ = PostMessageW(hw, WM_APP_AI_REVOKED, 2, 0);
                                                    }
                                                }
                                            }
                                            dr
                                        }
                                    }
                                } else {
                                    let want_wait = v["wait"].as_bool().unwrap_or(false)
                                        && matches!(action.as_str(), "click" | "click_xy" | "set_slider" | "select" | "type");
                                    let wait_ms = v["timeout_ms"].as_u64().unwrap_or(6_000).clamp(100, 30_000);
                                    let mut r = dispatch_to_ui_thread(hwnd_raw, v.clone(), tier);
                                    if r["auto_revoked"].as_bool() == Some(true)
                                        || r["error_code"].as_str() == Some("ERR_AI_RUNAWAY_REVOKED")
                                    {
                                        should_stop_after_reply = true;
                                        let hw = hwnd_raw as HWND;
                                        if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                            unsafe {
                                                let _ = PostMessageW(hw, WM_APP_AI_REVOKED, 2, 0);
                                            }
                                        }
                                    } else if r["ok"].as_bool() == Some(false) {
                                        let already_counted_by_guard = matches!(
                                            r["error_code"].as_str(),
                                            Some(
                                                "ERR_HW_RATE_LIMIT"
                                                    | "ERR_CLOUD_QUOTA_GUARD"
                                                    | "ERR_CLOUD_CIRCUIT_OPEN"
                                                    | "ERR_AI_CLOUD_DISABLED"
                                                    | "ERR_DISCOVERY_COOLDOWN"
                                                    | "ERR_UNSAFE_RAW_DP"
                                                    | "ERR_SESSION_BUDGET"
                                                    | "ERR_SESSION_RATE_LIMIT"
                                                    | "ERR_TIER_DENIED"
                                                    | "ERR_HUMAN_ONLY"
                                            )
                                        );
                                        if !already_counted_by_guard {
                                            if let Some((rc, rm)) = ai_consent::governor_record_exec_error() {
                                                should_stop_after_reply = true;
                                                let hw = hwnd_raw as HWND;
                                                if !hw.is_null() && unsafe { IsWindow(hw) } != 0 {
                                                    unsafe {
                                                        let _ = PostMessageW(hw, WM_APP_AI_REVOKED, 2, 0);
                                                    }
                                                }
                                                r = json!({ "ok": false, "error_code": rc, "error": rm, "auto_revoked": true });
                                            }
                                        }
                                    } else if r["ok"].as_bool() == Some(true) {
                                        ai_consent::governor_record_exec_success();
                                    }
                                    if want_wait && r["ok"].as_bool() == Some(true) && r["deduplicated"].as_bool() != Some(true) {
                                        thread::sleep(Duration::from_millis(40));
                                        let idle = handle_wait_idle(hwnd_raw, wait_ms);
                                        let post = dispatch_to_ui_thread(
                                            hwnd_raw,
                                            json!({ "action": "inspect", "window": win_name, "_internal": true }),
                                            tier,
                                        );
                                        r["waited_idle"] = Value::Bool(idle["ok"].as_bool() == Some(true));
                                        if let Some(h) = post.get("state_hash").cloned() {
                                            r["state_hash"] = h;
                                        }
                                        if let Some(b) = post.get("bulb_state").cloned() {
                                            r["bulb_state"] = b;
                                        }
                                    }
                                    r
                                }
                            }
                        }
                    }
                    Err(e) => json!({ "ok": false, "error_code": "ERR_INVALID_JSON", "error": format!("Invalid JSON command: {e}") }),
                }
            };

            let mut out_str = serde_json::to_string(&resp_val)
                .unwrap_or_else(|_| r#"{"ok":false,"error":"Serialization failed"}"#.to_string());
            out_str.push('\n');
            let out_bytes = out_str.as_bytes();
            let mut written_total = 0usize;
            while written_total < out_bytes.len() {
                let mut nw: DWORD = 0;
                let rem = &out_bytes[written_total..];
                let ok = unsafe {
                    WriteFile(
                        h_pipe,
                        rem.as_ptr() as *const c_void,
                        rem.len() as DWORD,
                        &mut nw,
                        ptr::null_mut(),
                    ) != 0
                };
                if !ok || nw == 0 {
                    break;
                }
                written_total += nw as usize;
            }
            unsafe {
                let _ = FlushFileBuffers(h_pipe);
                let _ = DisconnectNamedPipe(h_pipe);
            }
            if should_stop_after_reply {
                break;
            }
        }

        unsafe {
            let _ = CloseHandle(h_pipe);
        }
        G_AGENT_RUNNING.store(false, Ordering::Release);
    });
}

fn finish_pending_png(cap: PendingPngCapture) -> Result<(String, usize), String> {
    let png = encode_png_from_bgra(cap.cw as u32, cap.ch as u32, &cap.bgra);
    if let Some(parent) = cap.out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create PNG directory {}: {e}", parent.display()))?;
        }
    }
    std::fs::write(&cap.out_path, &png)
        .map_err(|e| format!("Failed to save PNG {}: {e}", cap.out_path.display()))?;
    Ok((cap.display_path, png.len()))
}

fn dispatch_to_ui_thread(hwnd_raw: usize, req: Value, tier: AiTier) -> Value {
    let hw = hwnd_raw as HWND;
    if hw.is_null() || unsafe { IsWindow(hw) } == 0 {
        return json!({ "ok": false, "error_code": "ERR_WINDOW_CLOSED", "error": "GUI window is no longer running." });
    }
    let (tx, rx) = mpsc::sync_channel::<AgentReply>(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    if let Ok(mut q) = agent_queue().lock() {
        q.push_back(AgentDispatch {
            req,
            tier,
            reply_tx: tx,
            cancelled: Arc::clone(&cancelled),
        });
    } else {
        return json!({ "ok": false, "error_code": "ERR_INTERNAL", "error": "Agent queue lock poisoned." });
    }
    unsafe {
        let _ = PostMessageW(hw, WM_APP_AGENT_CMD, 0, 0);
    }
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(mut reply) => {
            if let Some(cap) = reply.pending_png {
                match finish_pending_png(cap) {
                    Ok((p_str, bytes)) => {
                        reply.json["ok"] = Value::Bool(true);
                        reply.json["png_path"] = Value::String(p_str);
                        reply.json["png_bytes"] = Value::from(bytes);
                        reply.json["png_error"] = Value::Null;
                    }
                    Err(e) => {
                        reply.json["ok"] = Value::Bool(false);
                        reply.json["png_path"] = Value::Null;
                        reply.json["png_bytes"] = Value::Null;
                        reply.json["png_error"] = Value::String(e);
                    }
                }
            }
            reply.json
        }
        Err(_) => {
            cancelled.store(true, Ordering::Release);
            json!({ "ok": false, "error": "Timed out waiting for GUI thread." })
        }
    }
}

unsafe fn read_window_text_timeout(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut len_res: usize = 0;
    let ok_len = SendMessageTimeoutW(
        hwnd,
        WM_GETTEXTLENGTH,
        0,
        0,
        SMTO_ABORTIFHUNG,
        400,
        &mut len_res,
    );
    if ok_len == 0 || len_res == 0 {
        return String::new();
    }
    let cap = len_res.min(4096);
    let mut buf = vec![0u16; cap + 1];
    let mut copied: usize = 0;
    let ok_txt = SendMessageTimeoutW(
        hwnd,
        WM_GETTEXT,
        buf.len(),
        buf.as_mut_ptr() as LPARAM,
        SMTO_ABORTIFHUNG,
        400,
        &mut copied,
    );
    if ok_txt == 0 {
        return String::new();
    }
    from_wide_slice(&buf[..copied.min(cap)]).trim().to_string()
}

fn handle_wait_idle(hwnd_raw: usize, timeout_ms: u64) -> Value {
    let t0 = Instant::now();
    loop {
        let snap = dispatch_to_ui_thread(hwnd_raw, json!({ "action": "ping", "_internal": true }), AiTier::AuditOnly);
        if snap["ok"].as_bool() != Some(true) {
            return snap;
        }
        if snap["busy"].as_bool() == Some(false) {
            return json!({
                "ok": true,
                "idle": true,
                "waited_ms": t0.elapsed().as_millis() as u64,
                "busy_text": snap["busy_text"],
            });
        }
        if t0.elapsed().as_millis() as u64 >= timeout_ms {
            return json!({
                "ok": false,
                "idle": false,
                "error": format!("GUI still busy after {timeout_ms}ms"),
                "busy_text": snap["busy_text"],
            });
        }
        thread::sleep(Duration::from_millis(80));
    }
}

/// V2: Detects sensitive modal confirmation dialogs (`#32770`) whose affirmative buttons
/// (`yes`/`ok`) must never be clicked automatically by an AI (Export/Import/Unbind/OTA/Clear/2FA).
fn is_sensitive_modal_dialog(title: &str, body: &str) -> bool {
    let combined = format!("{title} {body}").to_ascii_lowercase();
    [
        "export",
        "import",
        "secret",
        "plaintext",
        "unbind",
        "firmware",
        "ota",
        "clear",
        "delete",
        "remove",
        "reset",
        "2fa",
        "responsibility",
        "responsabilidade",
        "revogar",
        "segredo",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
}

fn handle_modal_dialog_on_pipe_thread(req: &Value) -> Value {
    unsafe {
        let my_pid = GetCurrentProcessId();
        struct FindCtx {
            pid: DWORD,
            found: HWND,
        }
        unsafe extern "system" fn cb(hw: HWND, lp: LPARAM) -> BOOL {
            let ctx = &mut *(lp as *mut FindCtx);
            let mut wpid: DWORD = 0;
            GetWindowThreadProcessId(hw, &mut wpid);
            if wpid == ctx.pid && IsWindowVisible(hw) != 0 {
                let mut cls = [0u16; 32];
                let n = GetClassNameW(hw, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
                if String::from_utf16_lossy(&cls[..n]) == "#32770" {
                    ctx.found = hw;
                    return 0;
                }
            }
            1
        }
        let mut ctx = FindCtx { pid: my_pid, found: ptr::null_mut() };
        let _ = EnumWindows(Some(cb), &mut ctx as *mut FindCtx as LPARAM);
        if ctx.found.is_null() {
            return json!({ "ok": true, "open": false });
        }
        let dlg = ctx.found;
        let raw_title = read_window_text_timeout(dlg);
        let mut texts: Vec<String> = Vec::new();
        unsafe extern "system" fn child_cb(ch: HWND, lp: LPARAM) -> BOOL {
            let list = &mut *(lp as *mut Vec<String>);
            let mut cls = [0u16; 32];
            let n = GetClassNameW(ch, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
            let c = String::from_utf16_lossy(&cls[..n]);
            if c.eq_ignore_ascii_case("Static") {
                let t = read_window_text_timeout(ch);
                if !t.is_empty() {
                    list.push(t);
                }
            }
            1
        }
        let _ = EnumChildWindows(dlg, Some(child_cb), &mut texts as *mut Vec<String> as LPARAM);
        let raw_body = texts.join(" | ");
        let safe_title = crate::ai_guard::sanitize_untrusted_ai_text(&redact_diagnostics_text(&raw_title), 120);
        let safe_body = crate::ai_guard::sanitize_untrusted_ai_text(&redact_diagnostics_text(&raw_body), 240);

        let btn = req["button"].as_str().unwrap_or("").trim().to_ascii_lowercase();
        if matches!(btn.as_str(), "ok" | "yes") && is_sensitive_modal_dialog(&raw_title, &raw_body) {
            let dec = ai_consent::governor_record_external_denial(
                "ERR_HUMAN_ONLY",
                "Affirmative confirmation ('yes'/'ok') on sensitive modal dialogs (Export/Import/Unbind/OTA/Clear) is strictly human-only.".to_string(),
            );
            return match dec {
                ai_consent::GuardDecision::AutoRevoke { error_code, message } => {
                    json!({ "ok": false, "error_code": error_code, "error": message, "auto_revoked": true })
                }
                ai_consent::GuardDecision::Deny { error_code, message, .. } => {
                    json!({ "ok": false, "error_code": error_code, "error": message, "open": true, "title": safe_title })
                }
                _ => json!({ "ok": false, "error_code": "ERR_HUMAN_ONLY", "open": true }),
            };
        }

        let clicked = match btn.as_str() {
            "ok" => {
                let _ = PostMessageW(dlg, WM_COMMAND, IDOK as WPARAM, 0);
                Some("ok")
            }
            "yes" => {
                let _ = PostMessageW(dlg, WM_COMMAND, IDYES as WPARAM, 0);
                Some("yes")
            }
            "no" => {
                let _ = PostMessageW(dlg, WM_COMMAND, IDNO as WPARAM, 0);
                Some("no")
            }
            "cancel" => {
                let _ = PostMessageW(dlg, WM_COMMAND, IDCANCEL as WPARAM, 0);
                Some("cancel")
            }
            _ => None,
        };
        json!({
            "ok": true,
            "open": true,
            "title": safe_title,
            "text": safe_body,
            "clicked": clicked,
        })
    }
}

/// Drains queued agent commands on the Win32 GUI thread (`WM_APP_AGENT_CMD`).
pub(super) unsafe fn process_pending_agent_commands(main_hwnd: HWND) {
    loop {
        let next = agent_queue().lock().ok().and_then(|mut q| q.pop_front());
        let Some(item) = next else {
            break;
        };
        if item.cancelled.load(Ordering::Acquire) {
            continue;
        }
        let resp = execute_agent_action_on_ui(main_hwnd, &item.req, item.tier);
        let _ = item.reply_tx.send(resp);
    }
}

// =========================================================================
// WINDOW & CONTROL RESOLUTION + REAL WIN32 INTERACTIONS
// =========================================================================

unsafe fn resolve_target_window(main_hwnd: HWND, name: &str) -> Result<(&'static str, HWND), String> {
    let key = name.trim().to_ascii_lowercase();
    let (canon, hw) = match key.as_str() {
        "" | "main" => ("main", main_hwnd),
        "cloud" | "cloudsetup" | "cloud_setup" => ("cloud", G_CLOUD_HWND.load(Ordering::Acquire) as HWND),
        "qr" | "qrlogin" | "qr_login" => ("qr", G_QR_HWND.load(Ordering::Acquire) as HWND),
        "ble" | "pair" | "pairble" | "pair_ble" | "adv" => ("ble", G_ADV_HWND.load(Ordering::Acquire) as HWND),
        "routes" | "via" | "per_bulb_via" => ("routes", G_ROUTES_HWND.load(Ordering::Acquire) as HWND),
        "tools" | "cloudtools" | "cloud_tools" => ("tools", G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND),
        "energy" | "info" | "energy_info" | "monitor" => ("energy", G_ENERGY_HWND.load(Ordering::Acquire) as HWND),
        "flyout" | "tray" | "tray_flyout" => ("flyout", G_FLYOUT_HWND.load(Ordering::Acquire) as HWND),
        "help" | "guide" | "helpguide" | "help_guide" => ("help", G_HELP_HWND.load(Ordering::Acquire) as HWND),
        "about" | "aboutsupport" | "about_support" | "support" => ("about", G_ABOUT_HWND.load(Ordering::Acquire) as HWND),
        other => return Err(format!("Unknown window '{other}'. Use: main, cloud, qr, ble, routes, tools, energy, flyout, help, about.")),
    };
    if hw.is_null() || IsWindow(hw) == 0 {
        return Err(format!("Window '{canon}' is not currently open. Call action 'open' first."));
    }
    Ok((canon, hw))
}

unsafe fn open_windows_list(main_hwnd: HWND) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !main_hwnd.is_null() && IsWindow(main_hwnd) != 0 {
        out.push("main");
    }
    for (name, atom) in [
        ("cloud", &G_CLOUD_HWND),
        ("qr", &G_QR_HWND),
        ("ble", &G_ADV_HWND),
        ("routes", &G_ROUTES_HWND),
        ("tools", &G_CLOUD_TOOLS_HWND),
        ("energy", &G_ENERGY_HWND),
        ("flyout", &G_FLYOUT_HWND),
        ("help", &G_HELP_HWND),
        ("about", &G_ABOUT_HWND),
    ] {
        let h = atom.load(Ordering::Acquire) as HWND;
        if !h.is_null() && IsWindow(h) != 0 {
            out.push(name);
        }
    }
    out
}

#[derive(Clone)]
struct LiveControlInfo {
    hwnd: HWND,
    id: u16,
    class: String,
    name: String,
    value: String,
    enabled: bool,
    visible: bool,
    rect: [i32; 4],
}

/// V4: Controls whose contents/pixels must be redacted from AI inspection outside `--demo`
/// (extends `is_sensitive_ctrl_id` with real LAN IP, Device ID, BLE MAC/UUID, Wi-Fi SSID & reports).
fn is_ai_private_ctrl_id(id: u16) -> bool {
    is_sensitive_ctrl_id(id)
        || (!G_DEMO_MODE.load(Ordering::Relaxed)
            && matches!(
                id,
                ID_EDIT_IP
                    | ID_EDIT_DEVID
                    | ID_ADV_MAC
                    | ID_ADV_UUID
                    | ID_ADV_SSID
                    | ID_QR_TARGET_DEVID
                    | ID_CT_EDIT_REPORT
            ))
}

unsafe fn collect_window_controls(parent: HWND) -> Vec<LiveControlInfo> {
    let mut raw_list: Vec<HWND> = Vec::new();
    unsafe extern "system" fn enum_cb(child: HWND, lparam: LPARAM) -> BOOL {
        let list = &mut *(lparam as *mut Vec<HWND>);
        list.push(child);
        1
    }
    let _ = EnumChildWindows(parent, Some(enum_cb), &mut raw_list as *mut Vec<HWND> as LPARAM);

    let mut out = Vec::with_capacity(raw_list.len());
    for child in raw_list {
        let id_i = GetDlgCtrlID(child);
        if id_i <= 0 {
            continue;
        }
        let id = id_i as u16;
        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(child, cls_buf.as_mut_ptr(), cls_buf.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&cls_buf[..clen]);

        let mut wr = RECT::default();
        GetWindowRect(child, &mut wr);
        let mut tl = POINT { x: wr.left, y: wr.top };
        let mut br = POINT { x: wr.right, y: wr.bottom };
        ScreenToClient(parent, &mut tl);
        ScreenToClient(parent, &mut br);

        let enabled = IsWindowEnabled(child) != 0;
        let visible = IsWindowVisible(child) != 0;
        let sensitive = is_ai_private_ctrl_id(id);

        let raw_txt = if sensitive {
            "***".to_string()
        } else {
            let t = read_edit_string(child);
            crate::ai_guard::sanitize_untrusted_ai_text(&t, 200)
        };

        let (name, value) = if class.eq_ignore_ascii_case("Button") {
            let disp = if let Some(dyn_lbl) = dynamic_button_label(id) {
                dyn_lbl
            } else {
                let lbl = button_style(id).1;
                if raw_txt.is_empty() || lbl != "Action" {
                    lbl.to_string()
                } else {
                    raw_txt.clone()
                }
            };
            (disp, String::new())
        } else if class.eq_ignore_ascii_case("msctls_trackbar32") {
            let pos = SendMessageW(child, TBM_GETPOS, 0, 0) as i32;
            let lbl = if id == ID_SLIDER_BRIGHT {
                "Bright Slider"
            } else if id == ID_SLIDER_TEMP {
                "White Temp Slider"
            } else {
                "Slider"
            };
            (lbl.to_string(), pos.to_string())
        } else if class.eq_ignore_ascii_case("ComboBox") {
            let sel = SendMessageW(child, CB_GETCURSEL, 0, 0) as i32;
            let cur_text = if sel >= 0 {
                combo_item_text(child, sel as usize).unwrap_or_else(|| raw_txt.clone())
            } else {
                raw_txt.clone()
            };
            let lbl = match id {
                ID_COMBO_PROTO => "Proto",
                ID_COMBO_VIA => "Via",
                ID_COMBO_SYNC => "Sync",
                ID_COMBO_SCENE => "Scene",
                ID_CLOUD_REGION => "Cloud Region",
                ID_QR_SCHEME => "QR App",
                ID_CT_COMBO_BULB => "Target Bulb",
                ID_CT_COMBO_SCENE => "Tap-to-Run Scene",
                ID_CT_COMBO_DESIRED_ACT => "Offline Queue State",
                ID_CT_COMBO_DESIRED_TTL => "Offline Queue TTL",
                ID_CT_COMBO_HOURS => "Insights Window",
                ID_ENG_COMBO_TARGET => "Energy Target Bulb",
                _ => "ComboBox",
            };
            (lbl.to_string(), format!("[{sel}] {cur_text}"))
        } else {
            let lbl = match id {
                ID_HOME_RENAME_EDIT => "Bulb Name",
                ID_EDIT_IP => "LAN IP",
                ID_EDIT_DEVID => "Device ID",
                ID_EDIT_LOCALKEY => "Local Key",
                ID_EDIT_BRIGHT => "Bright %",
                ID_EDIT_TEMP => "White Temp %",
                ID_EDIT_TIMER => "Timer (min)",
                ID_EDIT_RAW_ID => "Raw DP ID",
                ID_EDIT_RAW_VAL => "Raw DP Value",
                ID_EDIT_LOG => "Activity Log",
                ID_HELP_EDIT => "Quick Guide",
                ID_CT_EDIT_RENAME => "Cloud Rename",
                ID_CT_EDIT_REPORT => "Cloud Tools Output",
                ID_ENG_EDIT_TARIFF => "Tariff R$/kWh",
                ID_ENG_EDIT_WATTS => "Rated Watts",
                ID_ENG_EDIT_STANDBY => "Standby Watts",
                ID_ENG_EDIT_INFO => "Bulb Technical Info",
                ID_CLOUD_ACC_ID => "Access ID",
                ID_CLOUD_SECRET => "Access Secret",
                ID_CLOUD_UID => "Cloud UID",
                ID_CLOUD_ENDPOINT => "Endpoint Host",
                ID_ADV_MAC => "BLE MAC",
                ID_ADV_UUID => "BLE UUID",
                ID_ADV_SSID => "Wi-Fi SSID",
                ID_ADV_PWD => "Wi-Fi Password",
                ID_ADV_TOK => "AP Pairing Token",
                ID_QR_CLIENT_ID => "QR Client ID",
                ID_QR_SCHEMA => "QR Schema",
                ID_QR_USERCODE => "QR User Code",
                ID_QR_TARGET_DEVID => "QR Target Device ID",
                _ => "Field",
            };
            (lbl.to_string(), raw_txt)
        };

        out.push(LiveControlInfo {
            hwnd: child,
            id,
            class,
            name: crate::ai_guard::sanitize_untrusted_ai_text(&name, 120),
            value: if sensitive { value } else { crate::ai_guard::sanitize_untrusted_ai_text(&value, 200) },
            enabled,
            visible,
            rect: [tl.x, tl.y, br.x, br.y],
        });
    }
    out
}

unsafe fn combo_item_text(combo: HWND, idx: usize) -> Option<String> {
    let len = SendMessageW(combo, CB_GETLBTEXTLEN, idx, 0);
    if len <= 0 || len > 512 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let got = SendMessageW(combo, CB_GETLBTEXT, idx, buf.as_mut_ptr() as LPARAM);
    if got <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..got as usize]))
}

unsafe fn log_agent_activity(msg: String) {
    let upd = UI.with(|cell| {
        cell.borrow_mut()
            .as_mut()
            .map(|st| st.push_log(format!("[AI] {msg}")))
    });
    if let Some((hl, txt)) = upd {
        sync_log_control(hl, &txt);
    }
}

unsafe fn log_guard_activity(msg: String) {
    let upd = UI.with(|cell| {
        cell.borrow_mut()
            .as_mut()
            .map(|st| st.push_log(format!("[AI-GUARD] {msg}")))
    });
    if let Some((hl, txt)) = upd {
        sync_log_control(hl, &txt);
    }
}

/// Evaluates an AI GUI interaction against the Safety Governor (G1–G5).
/// Returns `Ok(None)` to proceed, `Ok(Some(reply))` if deduplicated as a safe no-op,
/// or `Err(reply)` if denied or auto-revoked.
unsafe fn evaluate_gui_control_guard(ctrl_id: u16, extra_fp: Option<&str>) -> Result<Option<AgentReply>, AgentReply> {
    let demo_mode = G_DEMO_MODE.load(Ordering::Relaxed);
    let (bulb_key, active_route_is_cloud, bulb_power, prof, h_raw_id, h_raw_val) = UI.with(|c| {
        c.borrow()
            .as_ref()
            .map(|s| {
                let key = if !s.cfg.device_id.trim().is_empty() {
                    s.cfg.device_id.clone()
                } else {
                    s.cfg.device_name.clone()
                };
                // V1: Detect Cloud usage across global Via, per-bulb Group overrides, AND `auto` bulbs lacking LAN/BLE!
                let explicit_cloud = matches!(s.cfg.transport.as_str(), "qr" | "dev");
                let group_override_cloud = s.active_group_indices().is_some_and(|grp| {
                    grp.iter().any(|&idx| {
                        s.cfg.bulbs.get(idx).is_some_and(|b| {
                            let ov = BulbEntry::normalize_via_override(&b.group_via_override);
                            matches!(ov.as_str(), "qr" | "dev")
                        })
                    })
                });
                let auto_would_require_cloud = s.cfg.transport == "auto"
                    && !s.cfg.bulb_supports_via(s.cfg.active_bulb_index, "lan")
                    && !s.cfg.bulb_supports_via(s.cfg.active_bulb_index, "ble")
                    && (s.cfg.bulb_supports_via(s.cfg.active_bulb_index, "qr")
                        || s.cfg.bulb_supports_via(s.cfg.active_bulb_index, "dev"));
                let route_cloud = !demo_mode && (explicit_cloud || group_override_cloud || auto_would_require_cloud);
                (
                    key,
                    route_cloud,
                    s.bulb.power,
                    s.effective_detail_profile(),
                    s.h_raw_id,
                    s.h_raw_val,
                )
            })
            .unwrap_or_else(|| (
                "_active".to_string(),
                false,
                false,
                DeviceProfile::default(),
                0,
                0,
            ))
    });

    // V1: Guard per-bulb Group Route checkboxes when `allow_cloud == false` (toggling may assign `qr`/`dev`!)
    if (ID_ROUTES_CHK_BASE..=ID_ROUTES_CHK_END).contains(&ctrl_id) && !demo_mode && !ai_consent::allow_cloud() {
        let dec = ai_consent::governor_check(ai_consent::GuardOp::CloudCall {
            op_name: "toggle_group_via_override",
        });
        if !matches!(dec, ai_consent::GuardDecision::Allow | ai_consent::GuardDecision::NoOpDeduplicated { .. }) {
            return Err(guard_decision_to_reply(dec, Some(ctrl_id)));
        }
    }

    // G3: Strict Raw DP allowlist & payload validator when clicking [Send DP]
    if ctrl_id == ID_BTN_SEND_RAW && h_raw_id != 0 && h_raw_val != 0 {
        let raw_id = read_edit_string(h_raw_id as HWND);
        let raw_val = read_edit_string(h_raw_val as HWND);
        let parsed = parse_raw_dp_value(raw_val.trim());
        if let Err((code, msg)) = crate::ai_guard::validate_ai_raw_dp(&raw_id, &parsed, Some(&prof)) {
            let dec = ai_consent::governor_record_external_denial(code, msg);
            return Err(guard_decision_to_reply(dec, Some(ctrl_id)));
        }
    }

    let decision = if let Some((op_name, uses_cloud)) = ai_consent::heavy_discovery_ctrl_info(ctrl_id) {
        ai_consent::governor_check(ai_consent::GuardOp::HeavyDiscovery {
            op_name,
            uses_cloud: uses_cloud && !demo_mode,
        })
    } else if ai_consent::is_cloud_only_ctrl_id(ctrl_id) {
        ai_consent::governor_check(ai_consent::GuardOp::CloudCall {
            op_name: button_style(ctrl_id).1,
        })
    } else if ai_consent::is_power_ctrl_id(ctrl_id) {
        let fp_owned = match ctrl_id {
            ID_BTN_POWER_ON => {
                if bulb_power {
                    ai_consent::governor_seed_fingerprint(&bulb_key, "power:true");
                }
                Some("power:true".to_string())
            }
            ID_BTN_POWER_OFF => {
                if !bulb_power {
                    ai_consent::governor_seed_fingerprint(&bulb_key, "power:false");
                }
                Some("power:false".to_string())
            }
            _ => extra_fp.map(str::to_string),
        };
        ai_consent::governor_check(ai_consent::GuardOp::PowerToggle {
            bulb_key: &bulb_key,
            fingerprint: fp_owned.as_deref(),
            uses_cloud: active_route_is_cloud,
        })
    } else if ai_consent::is_hw_write_ctrl_id(ctrl_id) {
        let fp = extra_fp.map(str::to_string).or_else(|| {
            if ctrl_id == ID_BTN_SEND_RAW {
                None
            } else {
                Some(format!("btn:{ctrl_id}"))
            }
        });
        ai_consent::governor_check(ai_consent::GuardOp::HardwareWrite {
            bulb_key: &bulb_key,
            fingerprint: fp.as_deref(),
            uses_cloud: active_route_is_cloud,
        })
    } else if matches!(ctrl_id, ID_BTN_QUERY | ID_HOME_BTN_REFRESH_ALL | ID_FLY_BTN_READ) && active_route_is_cloud {
        ai_consent::governor_check(ai_consent::GuardOp::CloudCall {
            op_name: "query_cloud_status",
        })
    } else {
        ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
    };

    match decision {
        ai_consent::GuardDecision::Allow => Ok(None),
        ai_consent::GuardDecision::NoOpDeduplicated { message } => {
            log_guard_activity(message.clone());
            Ok(Some(AgentReply {
                json: json!({
                    "ok": true,
                    "deduplicated": true,
                    "control_id": ctrl_id,
                    "message": message,
                }),
                pending_png: None,
            }))
        }
        other => Err(guard_decision_to_reply(other, Some(ctrl_id))),
    }
}

unsafe fn guard_decision_to_reply(dec: ai_consent::GuardDecision, ctrl_id: Option<u16>) -> AgentReply {
    match dec {
        ai_consent::GuardDecision::AutoRevoke { error_code, message } => {
            log_guard_activity(message.clone());
            AgentReply {
                json: json!({
                    "ok": false,
                    "error_code": error_code,
                    "error": message,
                    "auto_revoked": true,
                    "control_id": ctrl_id,
                }),
                pending_png: None,
            }
        }
        ai_consent::GuardDecision::Deny {
            error_code,
            message,
            retry_after_ms,
        } => {
            log_guard_activity(format!("Blocked ({error_code}): {message}"));
            AgentReply {
                json: json!({
                    "ok": false,
                    "error_code": error_code,
                    "error": message,
                    "retry_after_ms": retry_after_ms,
                    "control_id": ctrl_id,
                }),
                pending_png: None,
            }
        }
        _ => AgentReply {
            json: json!({ "ok": true }),
            pending_png: None,
        },
    }
}

fn short_class_code(cls: &str) -> &'static str {
    if cls.eq_ignore_ascii_case("Button") {
        "btn"
    } else if cls.eq_ignore_ascii_case("Edit") {
        "edit"
    } else if cls.eq_ignore_ascii_case("ComboBox") {
        "combo"
    } else if cls.eq_ignore_ascii_case("msctls_trackbar32") {
        "slider"
    } else {
        "ctrl"
    }
}

fn current_bulb_json() -> Value {
    UI.with(|cell| {
        let g = cell.borrow();
        if let Some(st) = g.as_ref() {
            json!({
                "power": st.bulb.power,
                "online": st.bulb.online,
                "work_mode": st.bulb.work_mode,
                "brightness_pct": st.bulb.brightness_pct,
                "temp_pct": st.bulb.temp_pct,
                "rgb": [st.bulb.rgb.0, st.bulb.rgb.1, st.bulb.rgb.2],
                "scene_index": st.bulb.scene_index,
                "countdown_sec": st.bulb.countdown_sec,
            })
        } else {
            json!({})
        }
    })
}

fn compute_window_state_hash(
    canon: &str,
    cw: i32,
    ch: i32,
    controls: &[LiveControlInfo],
    bulb_json: &Value,
) -> String {
    let mut h = Sha256::new();
    h.update(canon.as_bytes());
    h.update(cw.to_le_bytes());
    h.update(ch.to_le_bytes());
    for c in controls.iter().filter(|c| c.visible) {
        h.update(c.id.to_le_bytes());
        h.update([u8::from(c.enabled)]);
        h.update(c.name.as_bytes());
        h.update([0]);
        h.update(c.value.as_bytes());
        h.update([0]);
        for v in c.rect {
            h.update(v.to_le_bytes());
        }
    }
    h.update(bulb_json.to_string().as_bytes());
    let dig = h.finalize();
    crate::util::hex_lower(&dig[..8])
}

fn build_compact_snap(
    canon: &str,
    cw: i32,
    ch: i32,
    controls: &[LiveControlInfo],
    bulb_json: Value,
) -> CompactWindowSnap {
    let state_hash = compute_window_state_hash(canon, cw, ch, controls, &bulb_json);
    let mut map = HashMap::new();
    for c in controls.iter().filter(|c| c.visible) {
        map.insert(
            c.id,
            CompactCtrlSnap {
                id: c.id,
                name: c.name.clone(),
                value: c.value.clone(),
                enabled: c.enabled,
                rect: c.rect,
            },
        );
    }
    CompactWindowSnap {
        state_hash,
        bulb_json,
        controls: map,
    }
}

unsafe fn execute_agent_action_on_ui(main_hwnd: HWND, req: &Value, tier: AiTier) -> AgentReply {
    let reply = |json: Value| AgentReply { json, pending_png: None };
    let action = req["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    let win_name = req["window"].as_str().unwrap_or("main");
    let is_internal = req["_internal"].as_bool().unwrap_or(false);
    let _tr = crate::trace::TraceGuard::start(0, 0, "ai.bridge", format!("bridge_{action}"));

    // Count non-internal read/navigation/meta commands toward G4 session budget (actions that
    // carry a specific control ID enforce G1–G5 per control inside their own branches below).
    let needs_top_budget = !is_internal
        && !matches!(action.as_str(), "click" | "click_xy" | "set_slider" | "select" | "type");
    if needs_top_budget {
        match ai_consent::governor_check(ai_consent::GuardOp::ReadOnly) {
            ai_consent::GuardDecision::Allow | ai_consent::GuardDecision::NoOpDeduplicated { .. } => {}
            other => return guard_decision_to_reply(other, None),
        }
    }

    match action.as_str() {
        "ping" => {
            let (busy, busy_text, scale_pct) = UI.with(|c| {
                c.borrow()
                    .as_ref()
                    .map(|s| (s.busy, s.busy_text.clone(), s.scale_pct))
                    .unwrap_or((false, String::new(), 100))
            });
            let gsnap = ai_consent::governor_snapshot();
            let proc_h = GetCurrentProcess();
            reply(json!({
                "ok": true,
                "bridge": "SmartBulbLAN_AgentBridge",
                "schema_version": 3,
                "version": env!("CARGO_PKG_VERSION"),
                "ai_tier": tier.code_name(),
                "allow_cloud": gsnap.allow_cloud,
                "ttl_remaining_s": ai_consent::remaining_ttl_secs(),
                "safety_governor": {
                    "commands_session": gsnap.commands_session,
                    "commands_session_max": gsnap.commands_session_max,
                    "hw_writes_hour": gsnap.hw_writes_hour,
                    "hw_writes_hour_max": gsnap.hw_writes_hour_max,
                    "power_toggles_hour": gsnap.power_toggles_hour,
                    "power_toggles_hour_max": gsnap.power_toggles_hour_max,
                    "cloud_calls_session": gsnap.cloud_calls_session,
                    "cloud_calls_session_max": gsnap.cloud_calls_session_max,
                    "blocked_total": gsnap.blocked_total,
                    "dedup_saved_total": gsnap.dedup_saved_total,
                    "cloud_circuit_open_secs": gsnap.cloud_circuit_open_secs,
                },
                "demo_mode": G_DEMO_MODE.load(Ordering::Relaxed),
                "trace_enabled": crate::trace::is_tracing_enabled(),
                "main_visible": IsWindowVisible(main_hwnd) != 0,
                "busy": busy,
                "busy_text": busy_text,
                "scale_pct": scale_pct,
                "gdi_objects": GetGuiResources(proc_h, GR_GDIOBJECTS),
                "user_objects": GetGuiResources(proc_h, GR_USEROBJECTS),
                "open_windows": open_windows_list(main_hwnd),
            }))
        }
        "gdi_stats" => {
            let proc_h = GetCurrentProcess();
            reply(json!({
                "ok": true,
                "gdi_objects": GetGuiResources(proc_h, GR_GDIOBJECTS),
                "user_objects": GetGuiResources(proc_h, GR_USEROBJECTS),
                "open_windows": open_windows_list(main_hwnd),
            }))
        }
        "trace" => {
            let mode = req["mode"].as_str().unwrap_or("dump").trim().to_ascii_lowercase();
            match mode.as_str() {
                "on" | "enable" => {
                    crate::trace::enable_tracing(true);
                    reply(json!({ "ok": true, "trace_enabled": true }))
                }
                "off" | "disable" => {
                    crate::trace::enable_tracing(false);
                    reply(json!({ "ok": true, "trace_enabled": false }))
                }
                "clear" => {
                    crate::trace::clear_trace();
                    reply(json!({ "ok": true, "cleared": true }))
                }
                _ => {
                    let since = req["since_seq"].as_u64().unwrap_or(0);
                    let limit = req["limit"].as_u64().unwrap_or(100) as usize;
                    let (events, ndjson) = crate::trace::snapshot_events(since, limit);
                    reply(json!({
                        "ok": true,
                        "trace_enabled": crate::trace::is_tracing_enabled(),
                        "count": events.len(),
                        "events": events,
                        "ndjson": ndjson,
                    }))
                }
            }
        }
        "sim_status" => {
            let snaps = crate::sim_bulb::demo_lab_snapshots();
            reply(json!({
                "ok": true,
                "demo_mode": G_DEMO_MODE.load(Ordering::Relaxed),
                "bulbs": snaps,
            }))
        }
        "sim_fault" => {
            let idx = req["index"].as_u64().unwrap_or(0) as usize;
            let faults = crate::sim_bulb::SimFaultConfig {
                latency_ms: req["latency_ms"].as_u64().unwrap_or(0),
                offline: req["offline"].as_bool().unwrap_or(false),
                drop_acks: req["drop_acks"].as_bool().unwrap_or(false),
                reject_commands: req["reject_commands"].as_bool().unwrap_or(false),
            };
            match crate::sim_bulb::demo_lab_set_faults(idx, faults) {
                Ok(snap) => reply(json!({ "ok": true, "bulb": snap })),
                Err(e) => reply(json!({ "ok": false, "error_code": "ERR_SIM", "error": e })),
            }
        }
        "sim_push" => {
            let idx = req["index"].as_u64().unwrap_or(0) as usize;
            let dps = req["dps"].as_object().cloned().unwrap_or_default();
            match crate::sim_bulb::demo_lab_inject_push(idx, dps) {
                Ok(snap) => reply(json!({ "ok": true, "bulb": snap })),
                Err(e) => reply(json!({ "ok": false, "error_code": "ERR_SIM", "error": e })),
            }
        }
        "inspect" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let mut cr = RECT::default();
                GetClientRect(hw, &mut cr);
                let cw = (cr.right - cr.left).max(1);
                let ch = (cr.bottom - cr.top).max(1);
                let controls = collect_window_controls(hw);
                let bulb_json = current_bulb_json();
                let snap = build_compact_snap(canon, cw, ch, &controls, bulb_json.clone());
                let state_hash = snap.state_hash.clone();
                if let Ok(mut m) = last_snaps().lock() {
                    m.insert(canon.to_string(), snap);
                }

                let fw = cw as f64;
                let fh = ch as f64;
                let rn = |v: f64| (v * 1000.0).round() / 1000.0;
                let compact_ctrls: Vec<Value> = controls
                    .iter()
                    .filter(|c| c.visible)
                    .map(|c| {
                        let mut obj = JsonMap::new();
                        obj.insert("id".to_string(), Value::from(c.id));
                        obj.insert("c".to_string(), Value::from(short_class_code(&c.class)));
                        obj.insert("n".to_string(), Value::from(c.name.clone()));
                        if !c.value.is_empty() {
                            obj.insert("v".to_string(), Value::from(c.value.clone()));
                        }
                        if !c.enabled {
                            obj.insert("en".to_string(), Value::Bool(false));
                        }
                        obj.insert(
                            "nr".to_string(),
                            json!([
                                rn(c.rect[0] as f64 / fw),
                                rn(c.rect[1] as f64 / fh),
                                rn(c.rect[2] as f64 / fw),
                                rn(c.rect[3] as f64 / fh),
                            ]),
                        );
                        Value::Object(obj)
                    })
                    .collect();

                let pixel_summary = if req["pixels"].as_bool().unwrap_or(false) {
                    let redact: Vec<[i32; 4]> = controls
                        .iter()
                        .filter(|c| c.visible && is_sensitive_ctrl_id(c.id))
                        .map(|c| c.rect)
                        .collect();
                    match capture_window_bgra(hw, cw, ch, &redact) {
                        Ok(bgra) => {
                            let (br, bg, bb) = colorref_to_rgb(col_card());
                            let mut suspects = Vec::new();
                            let mut sampled = 0usize;
                            for c in controls.iter().filter(|c| c.visible && c.class.eq_ignore_ascii_case("Button")) {
                                let st = pixel_oracle::analyze_control_region(&bgra, cw, ch, c.rect, [br, bg, bb]);
                                sampled += 1;
                                if st.invisible_suspect {
                                    suspects.push(json!({ "id": c.id, "name": c.name, "delta_e": st.delta_e_vs_bg, "stddev": st.stddev_luma }));
                                }
                            }
                            let win_dhash = format!("{:016x}", pixel_oracle::compute_region_dhash(&bgra, cw, ch, [0, 0, cw, ch]));
                            Some(json!({ "sampled": sampled, "invisible_suspects": suspects, "window_dhash": win_dhash }))
                        }
                        Err(e) => Some(json!({ "error": e })),
                    }
                } else {
                    None
                };

                let proc_h = GetCurrentProcess();
                reply(json!({
                    "ok": true,
                    "w": canon,
                    "sz": [cw, ch],
                    "theme": if is_light_theme() { "light" } else { "dark" },
                    "ai_tier": tier.code_name(),
                    "demo": G_DEMO_MODE.load(Ordering::Relaxed),
                    "state_hash": state_hash,
                    "gdi": GetGuiResources(proc_h, GR_GDIOBJECTS),
                    "user": GetGuiResources(proc_h, GR_USEROBJECTS),
                    "bulb_state": bulb_json,
                    "open_windows": open_windows_list(main_hwnd),
                    "controls": compact_ctrls,
                    "pixels": pixel_summary,
                }))
            }
            Err(e) => reply(json!({ "ok": false, "error_code": "ERR_WINDOW_NOT_OPEN", "error": e })),
        },
        "pixel_probe" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let mut cr = RECT::default();
                GetClientRect(hw, &mut cr);
                let cw = (cr.right - cr.left).max(1);
                let ch = (cr.bottom - cr.top).max(1);
                let controls = collect_window_controls(hw);
                let redact: Vec<[i32; 4]> = controls
                    .iter()
                    .filter(|c| c.visible && is_sensitive_ctrl_id(c.id))
                    .map(|c| c.rect)
                    .collect();
                match capture_window_bgra(hw, cw, ch, &redact) {
                    Ok(bgra) => {
                        let (br, bg, bb) = colorref_to_rgb(col_card());
                        let filter_id = req["control_id"].as_u64().map(|v| v as u16);
                        let mut probes = Vec::new();
                        let mut invisible_count = 0usize;
                        for c in controls.iter().filter(|c| {
                            c.visible && filter_id.is_none_or(|fid| fid == c.id)
                        }) {
                            let stats = pixel_oracle::analyze_control_region(&bgra, cw, ch, c.rect, [br, bg, bb]);
                            if stats.invisible_suspect {
                                invisible_count += 1;
                            }
                            probes.push(json!({
                                "id": c.id,
                                "name": c.name,
                                "stats": stats,
                            }));
                        }
                        let win_dhash = format!("{:016x}", pixel_oracle::compute_region_dhash(&bgra, cw, ch, [0, 0, cw, ch]));
                        reply(json!({
                            "ok": true,
                            "window": canon,
                            "window_dhash": win_dhash,
                            "probed": probes.len(),
                            "invisible_suspects": invisible_count,
                            "controls": probes,
                        }))
                    }
                    Err(e) => reply(json!({ "ok": false, "error_code": "ERR_CAPTURE", "error": e })),
                }
            }
            Err(e) => reply(json!({ "ok": false, "error_code": "ERR_WINDOW_NOT_OPEN", "error": e })),
        },
        "diff" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let mut cr = RECT::default();
                GetClientRect(hw, &mut cr);
                let cw = (cr.right - cr.left).max(1);
                let ch = (cr.bottom - cr.top).max(1);
                let controls = collect_window_controls(hw);
                let bulb_json = current_bulb_json();
                let cur = build_compact_snap(canon, cw, ch, &controls, bulb_json);
                let prev = last_snaps()
                    .lock()
                    .ok()
                    .and_then(|mut m| m.insert(canon.to_string(), cur.clone()));

                let Some(old) = prev else {
                    return reply(json!({
                        "ok": true,
                        "window": canon,
                        "baseline_created": true,
                        "state_hash": cur.state_hash,
                        "changed_count": cur.controls.len(),
                    }));
                };

                let mut added = Vec::new();
                let mut removed = Vec::new();
                let mut changed = Vec::new();
                for (id, c) in &cur.controls {
                    match old.controls.get(id) {
                        None => added.push(json!({ "id": c.id, "n": c.name, "v": c.value })),
                        Some(p) => {
                            if p.name != c.name || p.value != c.value || p.enabled != c.enabled || p.rect != c.rect {
                                changed.push(json!({
                                    "id": c.id,
                                    "n": c.name,
                                    "prev_v": p.value,
                                    "v": c.value,
                                    "en": c.enabled,
                                }));
                            }
                        }
                    }
                }
                for (id, p) in &old.controls {
                    if !cur.controls.contains_key(id) {
                        removed.push(json!({ "id": p.id, "n": p.name }));
                    }
                }
                let bulb_changed = old.bulb_json != cur.bulb_json;
                reply(json!({
                    "ok": true,
                    "window": canon,
                    "prev_hash": old.state_hash,
                    "state_hash": cur.state_hash,
                    "unchanged": old.state_hash == cur.state_hash,
                    "bulb_changed": bulb_changed,
                    "bulb_state": if bulb_changed { cur.bulb_json } else { Value::Null },
                    "added": added,
                    "removed": removed,
                    "changed": changed,
                }))
            }
            Err(e) => reply(json!({ "ok": false, "error_code": "ERR_WINDOW_NOT_OPEN", "error": e })),
        },
        "show" => {
            tray_show_window(main_hwnd);
            reply(json!({ "ok": true, "visible": IsWindowVisible(main_hwnd) != 0 }))
        }
        "hide" => {
            tray_hide_window(main_hwnd, false);
            reply(json!({ "ok": true, "visible": IsWindowVisible(main_hwnd) != 0 }))
        }
        "open" => {
            let target = req["window"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            match target.as_str() {
                "main" => {
                    tray_show_window(main_hwnd);
                    reply(json!({ "ok": true, "opened": "main" }))
                }
                "cloud" | "cloudsetup" | "cloud_setup" => {
                    open_cloud_window(main_hwnd);
                    log_agent_activity("Opened Cloud / QR Setup window.".to_string());
                    reply(json!({ "ok": true, "opened": "cloud" }))
                }
                "qr" | "qrlogin" | "qr_login" => {
                    open_qr_window(main_hwnd);
                    log_agent_activity("Opened QR Login window.".to_string());
                    reply(json!({ "ok": true, "opened": "qr" }))
                }
                "ble" | "pair" | "pairble" | "pair_ble" | "adv" => {
                    open_adv_window(main_hwnd);
                    log_agent_activity("Opened Pair / BLE window.".to_string());
                    reply(json!({ "ok": true, "opened": "ble" }))
                }
                "routes" | "via" | "per_bulb_via" => {
                    open_routes_window(main_hwnd);
                    log_agent_activity("Opened Per-Bulb Via window.".to_string());
                    reply(json!({ "ok": true, "opened": "routes" }))
                }
                "tools" | "cloudtools" | "cloud_tools" => {
                    open_cloud_tools_window(main_hwnd);
                    log_agent_activity("Opened Cloud Tools window.".to_string());
                    reply(json!({ "ok": true, "opened": "tools" }))
                }
                "energy" | "info" | "energy_info" | "monitor" => {
                    open_energy_window(main_hwnd);
                    log_agent_activity("Opened Energy Monitor & Bulb Info window.".to_string());
                    reply(json!({ "ok": true, "opened": "energy" }))
                }
                "flyout" | "tray" | "tray_flyout" => {
                    let ok = open_tray_flyout(main_hwnd);
                    if ok {
                        log_agent_activity("Opened Tray Quick Control Flyout.".to_string());
                    }
                    reply(json!({ "ok": ok, "opened": "flyout" }))
                }
                "help" | "guide" | "helpguide" | "help_guide" => {
                    open_help_window(main_hwnd);
                    log_agent_activity("Opened Quick Guide window.".to_string());
                    reply(json!({ "ok": true, "opened": "help" }))
                }
                "about" | "aboutsupport" | "about_support" | "support" => {
                    open_about_window(main_hwnd);
                    log_agent_activity("Opened About & Support window.".to_string());
                    reply(json!({ "ok": true, "opened": "about" }))
                }
                other => reply(json!({ "ok": false, "error": format!("Unknown window to open: '{other}'") })),
            }
        }
        "close" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                if canon == "main" {
                    PostMessageW(hw, WM_COMMAND, ((BN_CLICKED as WPARAM) << 16) | (ID_TRAY_EXIT as WPARAM), 0);
                } else {
                    SendMessageW(hw, WM_CLOSE, 0, 0);
                    log_agent_activity(format!("Closed '{canon}' window."));
                }
                reply(json!({ "ok": true, "closed": canon }))
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        "look" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let mut cr = RECT::default();
                GetClientRect(hw, &mut cr);
                let cw = (cr.right - cr.left).max(0);
                let ch = (cr.bottom - cr.top).max(0);
                let visible = IsWindowVisible(hw) != 0;
                let title = read_edit_string(hw);
                let controls = collect_window_controls(hw);

                let png_path_req = req["png_path"].as_str().map(|s| s.trim()).filter(|s| !s.is_empty());
                let (pending_png, png_err) = if let Some(p_str) = png_path_req {
                    match validate_safe_png_path(p_str) {
                        Err(e) => (None, Some(e)),
                        Ok(safe_path) => {
                            if cw > 0 && ch > 0 {
                                let mut redact_rects: Vec<[i32; 4]> = controls
                                    .iter()
                                    .filter(|c| c.visible && is_ai_private_ctrl_id(c.id))
                                    .map(|c| c.rect)
                                    .collect();
                                if canon == "qr" {
                                    let p = G_SCALE_PCT.load(Ordering::Relaxed);
                                    redact_rects.push([sc(140, p), sc(236, p), sc(380, p), sc(476, p)]);
                                }
                                if canon == "about" && !G_DEMO_MODE.load(Ordering::Relaxed) {
                                    // V4: Mask local OS user config path painted in About Card 1
                                    let p = G_SCALE_PCT.load(Ordering::Relaxed);
                                    redact_rects.push([sc(28, p), sc(134, p), cw - sc(28, p), sc(158, p)]);
                                }
                                match capture_window_bgra(hw, cw, ch, &redact_rects) {
                                    Ok(bgra) => {
                                        let crop_spec = req["crop"].as_str().map(str::trim).filter(|s| !s.is_empty());
                                        let (out_w, out_h, out_bgra) = if let Some(spec) = crop_spec {
                                            if let Some(crect) = pixel_oracle::resolve_named_crop(spec, cw, ch) {
                                                pixel_oracle::crop_bgra(&bgra, cw, ch, crect).unwrap_or((cw, ch, bgra))
                                            } else {
                                                (cw, ch, bgra)
                                            }
                                        } else {
                                            (cw, ch, bgra)
                                        };
                                        (
                                            Some(PendingPngCapture {
                                                cw: out_w,
                                                ch: out_h,
                                                bgra: out_bgra,
                                                out_path: safe_path,
                                                display_path: p_str.to_string(),
                                            }),
                                            None,
                                        )
                                    }
                                    Err(e) => (None, Some(e)),
                                }
                            } else {
                                (None, Some("Window client size is 0x0 (minimized/hidden).".to_string()))
                            }
                        }
                    }
                } else {
                    (None, None)
                };

                let ctrls_json: Vec<Value> = controls
                    .iter()
                    .map(|c| {
                        let cx = (c.rect[0] + c.rect[2]) / 2;
                        let cy = (c.rect[1] + c.rect[3]) / 2;
                        json!({
                            "id": c.id,
                            "class": c.class,
                            "name": c.name,
                            "value": c.value,
                            "enabled": c.enabled,
                            "visible": c.visible,
                            "rect": c.rect,
                            "center": [cx, cy],
                        })
                    })
                    .collect();

                let (busy, busy_text, scale_pct, bulb_json, logs_tail) = UI.with(|cell| {
                    let g = cell.borrow();
                    if let Some(st) = g.as_ref() {
                        let b = json!({
                            "power": st.bulb.power,
                            "online": st.bulb.online,
                            "work_mode": st.bulb.work_mode,
                            "brightness_pct": st.bulb.brightness_pct,
                            "temp_pct": st.bulb.temp_pct,
                            "rgb": [st.bulb.rgb.0, st.bulb.rgb.1, st.bulb.rgb.2],
                            "scene_index": st.bulb.scene_index,
                            "countdown_sec": st.bulb.countdown_sec,
                        });
                        let tail: Vec<String> = st
                            .logs
                            .iter()
                            .rev()
                            .take(8)
                            .map(|line| redact_diagnostics_text(line))
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect();
                        (st.busy, st.busy_text.clone(), st.scale_pct, b, tail)
                    } else {
                        (false, String::new(), 100, json!({}), Vec::new())
                    }
                });

                let state_hash = compute_window_state_hash(canon, cw, ch, &controls, &bulb_json);
                AgentReply {
                    json: json!({
                        "ok": png_err.is_none(),
                        "window": canon,
                        "title": title,
                        "visible": visible,
                        "client_w": cw,
                        "client_h": ch,
                        "scale_pct": scale_pct,
                        "ai_tier": tier.code_name(),
                        "state_hash": state_hash,
                        "busy": busy,
                        "busy_text": busy_text,
                        "open_windows": open_windows_list(main_hwnd),
                        "bulb_state": bulb_json,
                        "png_path": Value::Null,
                        "png_bytes": Value::Null,
                        "png_error": png_err,
                        "controls": ctrls_json,
                        "recent_logs": logs_tail,
                    }),
                    pending_png,
                }
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        "click_xy" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let Some(x) = req["x"].as_i64().map(|v| v as i32) else {
                    return reply(json!({ "ok": false, "error": "Missing integer 'x'" }));
                };
                let Some(y) = req["y"].as_i64().map(|v| v as i32) else {
                    return reply(json!({ "ok": false, "error": "Missing integer 'y'" }));
                };
                let preview_only = req["preview_only"].as_bool().unwrap_or(false);
                let controls = collect_window_controls(hw);
                if let Some(exp) = req["expect_hash"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let mut cr = RECT::default();
                    GetClientRect(hw, &mut cr);
                    let actual = compute_window_state_hash(canon, (cr.right - cr.left).max(1), (cr.bottom - cr.top).max(1), &controls, &current_bulb_json());
                    if actual != exp {
                        return reply(json!({
                            "ok": false,
                            "error_code": "ERR_STALE_STATE_HASH",
                            "expected_hash": exp,
                            "actual_hash": actual,
                            "error": format!("Stale UI state_hash (expected {exp}, actual {actual}). Re-inspect before acting.")
                        }));
                    }
                }
                let hit = controls.into_iter().find(|c| {
                    c.visible && x >= c.rect[0] && x <= c.rect[2] && y >= c.rect[1] && y <= c.rect[3]
                });
                let Some(ctrl) = hit else {
                    return reply(json!({
                        "ok": false,
                        "error_code": "ERR_CONTROL_NOT_FOUND",
                        "window": canon,
                        "error": format!("No visible control at ({x}, {y}) in window '{canon}'.")
                    }));
                };
                if let Err((code, msg)) = ai_consent::authorize_action(tier, "click_xy", Some(ctrl.id), canon) {
                    let dec = ai_consent::governor_record_external_denial(code, msg);
                    return guard_decision_to_reply(dec, Some(ctrl.id));
                }
                if !ctrl.enabled {
                    return reply(json!({
                        "ok": false,
                        "window": canon,
                        "control_id": ctrl.id,
                        "control_name": ctrl.name,
                        "error": format!("Control '{}' (id={}) is disabled.", ctrl.name, ctrl.id),
                    }));
                }
                if ctrl.class.eq_ignore_ascii_case("Button") {
                    match evaluate_gui_control_guard(ctrl.id, None) {
                        Ok(Some(dedup_reply)) => return dedup_reply,
                        Err(blocked_reply) => return blocked_reply,
                        Ok(None) => {}
                    }
                    let wp = ((BN_CLICKED as WPARAM) << 16) | (ctrl.id as WPARAM);
                    log_agent_activity(format!("Clicked '{}' at ({x}, {y}) in '{canon}'.", ctrl.name));
                    let _ = PostMessageW(hw, WM_COMMAND, wp, ctrl.hwnd as LPARAM);
                    reply(json!({
                        "ok": true,
                        "window": canon,
                        "clicked": { "id": ctrl.id, "class": ctrl.class, "name": ctrl.name, "x": x, "y": y },
                    }))
                } else if ctrl.class.eq_ignore_ascii_case("msctls_trackbar32") {
                    let w = (ctrl.rect[2] - ctrl.rect[0]).max(1);
                    let frac = ((x - ctrl.rect[0]) as f32 / w as f32).clamp(0.0, 1.0);
                    let (min_v, max_v) = if ctrl.id == ID_SLIDER_BRIGHT { (1, 100) } else { (0, 100) };
                    let val = (min_v as f32 + frac * (max_v - min_v) as f32).round() as i32;
                    if !preview_only {
                        let fp = format!("slider:{}:{val}", ctrl.id);
                        let (bulb_key, uses_cloud) = UI.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map(|s| {
                                    let key = if !s.cfg.device_id.trim().is_empty() { s.cfg.device_id.clone() } else { s.cfg.device_name.clone() };
                                    (key, !G_DEMO_MODE.load(Ordering::Relaxed) && matches!(s.cfg.transport.as_str(), "qr" | "dev"))
                                })
                                .unwrap_or_else(|| ("_active".to_string(), false))
                        });
                        match ai_consent::governor_check(ai_consent::GuardOp::HardwareWrite {
                            bulb_key: &bulb_key,
                            fingerprint: Some(&fp),
                            uses_cloud,
                        }) {
                            ai_consent::GuardDecision::Allow => {}
                            ai_consent::GuardDecision::NoOpDeduplicated { message } => {
                                log_guard_activity(message.clone());
                                return reply(json!({ "ok": true, "deduplicated": true, "slider": ctrl.name, "value": val, "message": message }));
                            }
                            other => return guard_decision_to_reply(other, Some(ctrl.id)),
                        }
                    } else if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                        ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
                    {
                        return guard_decision_to_reply(other, Some(ctrl.id));
                    }
                    SendMessageW(ctrl.hwnd, TBM_SETPOS, 1, val as LPARAM);
                    SendMessageW(hw, WM_HSCROLL, TB_THUMBTRACK as WPARAM, ctrl.hwnd as LPARAM);
                    if !preview_only {
                        SendMessageW(hw, WM_HSCROLL, TB_ENDTRACK as WPARAM, ctrl.hwnd as LPARAM);
                    }
                    log_agent_activity(format!("Moved {} to {val}% via ({x}, {y}).", ctrl.name));
                    reply(json!({
                        "ok": true,
                        "window": canon,
                        "slider": ctrl.name,
                        "value": val,
                        "applied": !preview_only,
                    }))
                } else {
                    if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                        ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
                    {
                        return guard_decision_to_reply(other, Some(ctrl.id));
                    }
                    SetFocus(ctrl.hwnd);
                    reply(json!({
                        "ok": true,
                        "window": canon,
                        "focused": { "id": ctrl.id, "class": ctrl.class, "name": ctrl.name, "x": x, "y": y },
                    }))
                }
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        "click" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let target = req["target"].as_str().unwrap_or("").trim();
                if target.is_empty() {
                    return reply(json!({ "ok": false, "error": "Missing 'target' (button ID or label)." }));
                }
                let controls = collect_window_controls(hw);
                if let Some(exp) = req["expect_hash"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let mut cr = RECT::default();
                    GetClientRect(hw, &mut cr);
                    let actual = compute_window_state_hash(canon, (cr.right - cr.left).max(1), (cr.bottom - cr.top).max(1), &controls, &current_bulb_json());
                    if actual != exp {
                        return reply(json!({
                            "ok": false,
                            "error_code": "ERR_STALE_STATE_HASH",
                            "expected_hash": exp,
                            "actual_hash": actual,
                            "error": format!("Stale UI state_hash (expected {exp}, actual {actual}). Re-inspect before acting.")
                        }));
                    }
                }
                let target_id = target.parse::<u16>().ok();
                let target_low = target.to_ascii_lowercase();
                let found = controls
                    .iter()
                    .find(|c| {
                        c.visible
                            && c.class.eq_ignore_ascii_case("Button")
                            && (target_id == Some(c.id) || c.name.eq_ignore_ascii_case(target))
                    })
                    .or_else(|| {
                        controls.iter().find(|c| {
                            c.visible
                                && c.class.eq_ignore_ascii_case("Button")
                                && c.name.to_ascii_lowercase().contains(&target_low)
                        })
                    })
                    .cloned();
                let Some(ctrl) = found else {
                    return reply(json!({
                        "ok": false,
                        "error_code": "ERR_CONTROL_NOT_FOUND",
                        "window": canon,
                        "error": format!("No visible button matching '{target}' in window '{canon}'.")
                    }));
                };
                if let Err((code, msg)) = ai_consent::authorize_action(tier, "click", Some(ctrl.id), canon) {
                    let dec = ai_consent::governor_record_external_denial(code, msg);
                    return guard_decision_to_reply(dec, Some(ctrl.id));
                }
                if !ctrl.enabled {
                    return reply(json!({
                        "ok": false,
                        "error_code": "ERR_CONTROL_DISABLED",
                        "window": canon,
                        "error": format!("Button '{}' (id={}) is disabled.", ctrl.name, ctrl.id),
                    }));
                }
                match evaluate_gui_control_guard(ctrl.id, None) {
                    Ok(Some(dedup_reply)) => return dedup_reply,
                    Err(blocked_reply) => return blocked_reply,
                    Ok(None) => {}
                }
                let cx = (ctrl.rect[0] + ctrl.rect[2]) / 2;
                let cy = (ctrl.rect[1] + ctrl.rect[3]) / 2;
                log_agent_activity(format!("Clicked '{}' (id={}) in '{canon}'.", ctrl.name, ctrl.id));
                let wp = ((BN_CLICKED as WPARAM) << 16) | (ctrl.id as WPARAM);
                let _ = PostMessageW(hw, WM_COMMAND, wp, ctrl.hwnd as LPARAM);
                reply(json!({
                    "ok": true,
                    "window": canon,
                    "clicked": { "id": ctrl.id, "name": ctrl.name, "center": [cx, cy] },
                }))
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        "set_slider" => {
            let which = req["slider"].as_str().unwrap_or("").trim().to_ascii_lowercase();
            let Some(raw_val) = req["value"].as_i64().map(|v| v as i32) else {
                return reply(json!({ "ok": false, "error": "Missing integer 'value'" }));
            };
            let apply = req["apply"].as_bool().unwrap_or(true);
            let slider_hw = UI.with(|c| {
                let g = c.borrow();
                let st = g.as_ref()?;
                match which.as_str() {
                    "bright" | "brightness" => Some((st.h_slider_bright as HWND, raw_val.clamp(1, 100), "Bright")),
                    "temp" | "white" | "temperature" => Some((st.h_slider_temp as HWND, raw_val.clamp(0, 100), "White Temp")),
                    _ => None,
                }
            });
            let Some((shw, val, label)) = slider_hw else {
                return reply(json!({ "ok": false, "error": "Unknown slider. Use 'bright' or 'temp'." }));
            };
            if shw.is_null() || IsWindowEnabled(shw) == 0 {
                return reply(json!({ "ok": false, "error": format!("{label} slider is disabled for this bulb profile.") }));
            }
            if apply {
                let fp = format!("slider:{which}:{val}");
                let (bulb_key, uses_cloud) = UI.with(|c| {
                    c.borrow()
                        .as_ref()
                        .map(|s| {
                            let key = if !s.cfg.device_id.trim().is_empty() { s.cfg.device_id.clone() } else { s.cfg.device_name.clone() };
                            (key, !G_DEMO_MODE.load(Ordering::Relaxed) && matches!(s.cfg.transport.as_str(), "qr" | "dev"))
                        })
                        .unwrap_or_else(|| ("_active".to_string(), false))
                });
                match ai_consent::governor_check(ai_consent::GuardOp::HardwareWrite {
                    bulb_key: &bulb_key,
                    fingerprint: Some(&fp),
                    uses_cloud,
                }) {
                    ai_consent::GuardDecision::Allow => {}
                    ai_consent::GuardDecision::NoOpDeduplicated { message } => {
                        log_guard_activity(message.clone());
                        return reply(json!({ "ok": true, "deduplicated": true, "slider": label, "value": val, "message": message }));
                    }
                    other => return guard_decision_to_reply(other, None),
                }
            } else if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
            {
                return guard_decision_to_reply(other, None);
            }
            SendMessageW(shw, TBM_SETPOS, 1, val as LPARAM);
            SendMessageW(main_hwnd, WM_HSCROLL, TB_THUMBTRACK as WPARAM, shw as LPARAM);
            if apply {
                SendMessageW(main_hwnd, WM_HSCROLL, TB_ENDTRACK as WPARAM, shw as LPARAM);
            }
            log_agent_activity(format!("Set {label} slider to {val}% (apply={apply})."));
            reply(json!({ "ok": true, "slider": label, "value": val, "applied": apply }))
        }
        "select" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let target = req["target"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                let val_str = req["value"].as_str().unwrap_or("").trim();
                let controls = collect_window_controls(hw);
                let target_id = match target.as_str() {
                    "via" => Some(ID_COMBO_VIA),
                    "sync" => Some(ID_COMBO_SYNC),
                    "proto" | "protocol" => Some(ID_COMBO_PROTO),
                    "scene" => Some(ID_COMBO_SCENE),
                    "region" | "server" => Some(ID_CLOUD_REGION),
                    "app" | "scheme" => Some(ID_QR_SCHEME),
                    other => other.parse::<u16>().ok(),
                };
                let found = controls
                    .into_iter()
                    .find(|c| c.visible && c.class.eq_ignore_ascii_case("ComboBox") && target_id == Some(c.id));
                let Some(ctrl) = found else {
                    return reply(json!({ "ok": false, "error_code": "ERR_CONTROL_NOT_FOUND", "error": format!("ComboBox '{target}' not found in '{canon}'.") }));
                };
                if let Err((code, msg)) = ai_consent::authorize_action(tier, "select", Some(ctrl.id), canon) {
                    let dec = ai_consent::governor_record_external_denial(code, msg);
                    return guard_decision_to_reply(dec, Some(ctrl.id));
                }
                if !ctrl.enabled {
                    return reply(json!({ "ok": false, "error": format!("ComboBox '{}' is disabled.", ctrl.name) }));
                }
                let count = SendMessageW(ctrl.hwnd, CB_GETCOUNT, 0, 0).max(0) as usize;
                let chosen_idx = if let Ok(idx) = val_str.parse::<usize>() {
                    if idx < count { Some(idx) } else { None }
                } else {
                    let needle = val_str.to_ascii_lowercase();
                    (0..count).find(|&i| {
                        combo_item_text(ctrl.hwnd, i)
                            .map(|t| t.to_ascii_lowercase().contains(&needle))
                            .unwrap_or(false)
                    })
                };
                let Some(idx) = chosen_idx else {
                    return reply(json!({ "ok": false, "error": format!("Option '{val_str}' not found in ComboBox '{}' ({count} items).", ctrl.name) }));
                };
                // G5 + V1: Prevent AI from switching Via/Sync (indices 2/3) OR per-bulb Group Route combos
                // (indices 1=qr / 2=dev) to Cloud when allow_cloud == false!
                let selects_cloud_via = (matches!(ctrl.id, ID_COMBO_VIA | ID_COMBO_SYNC) && matches!(idx, 2 | 3))
                    || ((ID_ROUTES_CMB_BASE..=ID_ROUTES_CMB_END).contains(&ctrl.id) && matches!(idx, 1 | 2));
                if selects_cloud_via && !G_DEMO_MODE.load(Ordering::Relaxed) {
                    match ai_consent::governor_check(ai_consent::GuardOp::CloudCall {
                        op_name: "select_cloud_transport",
                    }) {
                        ai_consent::GuardDecision::Allow | ai_consent::GuardDecision::NoOpDeduplicated { .. } => {}
                        other => return guard_decision_to_reply(other, Some(ctrl.id)),
                    }
                } else if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                    ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
                {
                    return guard_decision_to_reply(other, Some(ctrl.id));
                }
                SendMessageW(ctrl.hwnd, CB_SETCURSEL, idx, 0);
                let wp = ((CBN_SELCHANGE as WPARAM) << 16) | (ctrl.id as WPARAM);
                SendMessageW(hw, WM_COMMAND, wp, ctrl.hwnd as LPARAM);
                let label = combo_item_text(ctrl.hwnd, idx).unwrap_or_default();
                log_agent_activity(format!("Selected '{label}' in {} combo.", ctrl.name));
                reply(json!({ "ok": true, "window": canon, "combo": ctrl.name, "index": idx, "label": label }))
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        "type" => match resolve_target_window(main_hwnd, win_name) {
            Ok((canon, hw)) => {
                let target = req["target"].as_str().unwrap_or("").trim().to_ascii_lowercase();
                let text = req["text"].as_str().unwrap_or("");
                let press_enter = req["press_enter"].as_bool().unwrap_or(false);
                let target_id = match target.as_str() {
                    "name" | "bulb_name" => Some(ID_HOME_RENAME_EDIT),
                    "ip" => Some(ID_EDIT_IP),
                    "devid" | "device_id" => Some(ID_EDIT_DEVID),
                    "bright" => Some(ID_EDIT_BRIGHT),
                    "temp" => Some(ID_EDIT_TEMP),
                    "timer" => Some(ID_EDIT_TIMER),
                    "raw_id" => Some(ID_EDIT_RAW_ID),
                    "raw_val" => Some(ID_EDIT_RAW_VAL),
                    "endpoint" => Some(ID_CLOUD_ENDPOINT),
                    other => other.parse::<u16>().ok(),
                };
                let controls = collect_window_controls(hw);
                let found = controls
                    .into_iter()
                    .find(|c| c.visible && c.class.eq_ignore_ascii_case("Edit") && target_id == Some(c.id));
                let Some(ctrl) = found else {
                    return reply(json!({ "ok": false, "error_code": "ERR_CONTROL_NOT_FOUND", "error": format!("Edit field '{target}' not found in '{canon}'.") }));
                };
                if let Err((code, msg)) = ai_consent::authorize_action(tier, "type", Some(ctrl.id), canon) {
                    let dec = ai_consent::governor_record_external_denial(code, msg);
                    return guard_decision_to_reply(dec, Some(ctrl.id));
                }
                if !ctrl.enabled {
                    return reply(json!({ "ok": false, "error": format!("Edit field '{}' is disabled.", ctrl.name) }));
                }
                if (GetWindowLongW(ctrl.hwnd, GWL_STYLE) as DWORD & ES_READONLY) != 0 {
                    return reply(json!({ "ok": false, "error": format!("Edit field '{}' is read-only.", ctrl.name) }));
                }
                // Guard hardware writes & Raw DP validation BEFORE pressing Enter inside an edit field
                if press_enter {
                    let enter_cmd = match ctrl.id {
                        ID_EDIT_BRIGHT => Some(ID_ACT_APPLY_BRIGHT),
                        ID_EDIT_TEMP => Some(ID_BTN_APPLY_WHITE),
                        ID_EDIT_TIMER => Some(ID_BTN_SET_TIMER),
                        ID_EDIT_RAW_ID | ID_EDIT_RAW_VAL => Some(ID_BTN_SEND_RAW),
                        _ => None,
                    };
                    if let Some(cmd_id) = enter_cmd {
                        // Pre-apply edit text before Raw DP validation when typing into raw_id/raw_val
                        if cmd_id == ID_BTN_SEND_RAW {
                            set_edit_string(ctrl.hwnd as usize, text);
                        }
                        match evaluate_gui_control_guard(cmd_id, None) {
                            Ok(Some(dedup_reply)) => return dedup_reply,
                            Err(blocked_reply) => return blocked_reply,
                            Ok(None) => {}
                        }
                    } else if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                        ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
                    {
                        return guard_decision_to_reply(other, Some(ctrl.id));
                    }
                } else if let other @ (ai_consent::GuardDecision::Deny { .. } | ai_consent::GuardDecision::AutoRevoke { .. }) =
                    ai_consent::governor_check(ai_consent::GuardOp::ReadOnly)
                {
                    return guard_decision_to_reply(other, Some(ctrl.id));
                }
                set_edit_string(ctrl.hwnd as usize, text);
                let wp = ((EN_CHANGE_CODE as WPARAM) << 16) | (ctrl.id as WPARAM);
                SendMessageW(hw, WM_COMMAND, wp, ctrl.hwnd as LPARAM);
                if press_enter {
                    let _ = handle_enter_key(ctrl.hwnd);
                } else {
                    let kf_wp = ((EN_KILLFOCUS as WPARAM) << 16) | (ctrl.id as WPARAM);
                    SendMessageW(hw, WM_COMMAND, kf_wp, ctrl.hwnd as LPARAM);
                }
                let safe_log = if is_sensitive_ctrl_id(ctrl.id) { "***" } else { text };
                log_agent_activity(format!("Typed '{safe_log}' into '{}' (enter={press_enter}).", ctrl.name));
                reply(json!({ "ok": true, "window": canon, "field": ctrl.name, "enter_pressed": press_enter }))
            }
            Err(e) => reply(json!({ "ok": false, "error": e })),
        },
        other => reply(json!({
            "ok": false,
            "error_code": "ERR_UNKNOWN_ACTION",
            "error": format!("Unknown agent action '{other}'. Supported: ping, inspect, diff, pixel_probe, look, click_xy, click, set_slider, select, type, open, close, show, hide, wait_idle, dialog, trace, gdi_stats, sim_status, sim_fault, sim_push.")
        })),
    }
}

// =========================================================================
// LIVE PIXEL CAPTURE (PrintWindow) + PURE-RUST LOSSLESS RGB PNG ENCODER
// =========================================================================

pub(super) unsafe fn capture_window_bgra(
    hwnd: HWND,
    cw: i32,
    ch: i32,
    redact_rects: &[[i32; 4]],
) -> Result<Vec<u8>, String> {
    let hdc_win = GetDC(hwnd);
    if hdc_win.is_null() {
        return Err("GetDC failed for target window.".to_string());
    }
    let mem_dc = CreateCompatibleDC(hdc_win);
    let mem_bmp = CreateCompatibleBitmap(hdc_win, cw, ch);
    if mem_dc.is_null() || mem_bmp.is_null() {
        if !mem_bmp.is_null() {
            DeleteObject(mem_bmp);
        }
        if !mem_dc.is_null() {
            DeleteDC(mem_dc);
        }
        ReleaseDC(hwnd, hdc_win);
        return Err("Failed to allocate compatible capture bitmap.".to_string());
    }
    let old_bmp = SelectObject(mem_dc, mem_bmp);

    let ok = PrintWindow(hwnd, mem_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0
        || PrintWindow(hwnd, mem_dc, PW_CLIENTONLY) != 0;

    // GDI contract: mem_bmp MUST be deselected from mem_dc BEFORE calling GetDIBits.
    SelectObject(mem_dc, old_bmp);

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as DWORD,
            biWidth: cw,
            biHeight: -ch, // top-down scanlines
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [0],
    };

    let mut bgra = vec![0u8; (cw as usize) * (ch as usize) * 4];
    let lines = if ok {
        GetDIBits(
            mem_dc,
            mem_bmp,
            0,
            ch as UINT,
            bgra.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        )
    } else {
        0
    };

    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);
    ReleaseDC(hwnd, hdc_win);

    if lines <= 0 {
        return Err("PrintWindow / GetDIBits failed to capture window pixels.".to_string());
    }

    // Visually redact any sensitive field rect (e.g. Local Key, Access Secret, Wi-Fi Password, QR canvas)
    // directly on the captured frame so secrets never appear in agent screenshots.
    let w_usize = cw as usize;
    for r in redact_rects {
        let x0 = (r[0] + 2).clamp(0, cw) as usize;
        let y0 = (r[1] + 2).clamp(0, ch) as usize;
        let x1 = (r[2] - 2).clamp(0, cw) as usize;
        let y1 = (r[3] - 2).clamp(0, ch) as usize;
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = (py * w_usize + px) * 4;
                // Dark slate privacy mask (#1E293B) with subtle dotted indicator in center row
                let mid_y = (y0 + y1) / 2;
                let dot = py.abs_diff(mid_y) <= 1 && px > x0 + 6 && px + 6 < x1 && (px - x0) % 10 < 4;
                if dot {
                    bgra[idx] = 184; // B
                    bgra[idx + 1] = 163; // G
                    bgra[idx + 2] = 148; // R
                } else {
                    bgra[idx] = 59; // B
                    bgra[idx + 1] = 41; // G
                    bgra[idx + 2] = 30; // R
                }
                bgra[idx + 3] = 255;
            }
        }
    }

    Ok(bgra)
}

fn png_chunk(chunk_type: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(chunk_type);
    hasher.update(data);
    out.extend_from_slice(&hasher.finalize().to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    const NMAX: usize = 5552;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(NMAX) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MOD_ADLER;
        b %= MOD_ADLER;
    }
    (b << 16) | a
}

/// Pure-Rust lossless 24-bit RGB PNG encoder (RFC 1950 zlib + RFC 1951 stored blocks, zero extra crates).
pub(super) fn encode_png_from_bgra(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let row_bytes = 1 + w * 3;
    let mut raw = Vec::with_capacity(row_bytes * h);
    for y in 0..h {
        raw.push(0u8); // PNG filter type 0 (None)
        let row_off = y * w * 4;
        for x in 0..w {
            let idx = row_off + x * 4;
            raw.push(bgra[idx + 2]); // R
            raw.push(bgra[idx + 1]); // G
            raw.push(bgra[idx]); // B
        }
    }

    // Wrap raw scanlines in valid zlib stream (stored DEFLATE blocks of max 65,535 bytes)
    let block_count = raw.len().div_ceil(65_535).max(1);
    let mut zlib = Vec::with_capacity(2 + raw.len() + block_count * 5 + 4);
    zlib.push(0x78); // CMF: DEFLATE, 32K window
    zlib.push(0x01); // FLG: no preset dict, FCHECK valid ((0x78*256+0x01) % 31 == 0)

    let mut pos = 0usize;
    while pos < raw.len() {
        let take = (raw.len() - pos).min(65_535);
        let is_last = pos + take >= raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 }); // BFINAL | BTYPE=00 (stored)
        let len16 = take as u16;
        let nlen16 = !len16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&nlen16.to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + take]);
        pos += take;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(8 + 25 + 12 + zlib.len() + 12);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // color type: Truecolor RGB
    ihdr.push(0); // compression: deflate
    ihdr.push(0); // filter: adaptive
    ihdr.push(0); // interlace: none
    png_chunk(b"IHDR", &ihdr, &mut png);
    png_chunk(b"IDAT", &zlib, &mut png);
    png_chunk(b"IEND", &[], &mut png);
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_png_encoder_header_chunks_and_arg_parser() {
        assert!(parse_agent_bridge_arg(["SmartBulbLAN.exe".into(), "--agent-bridge".into()]));
        assert!(parse_agent_bridge_arg(["SmartBulbLAN.exe".into(), "--agent-vision".into()]));
        assert!(!parse_agent_bridge_arg(["SmartBulbLAN.exe".into(), "--tray".into()]));

        // 2x2 BGRA image (red, green, blue, white)
        let bgra = [
            0, 0, 255, 255, // Red
            0, 255, 0, 255, // Green
            255, 0, 0, 255, // Blue
            255, 255, 255, 255, // White
        ];
        let png = encode_png_from_bgra(2, 2, &bgra);
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), 2);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), 2);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        // Verify Adler-32 sanity on known RFC 1950 vector "Wikipedia" -> 0x11E60398
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);

        // Verify safe png_path containment checks (V6: UNC, traversal, ADS, reserved DOS, Startup, system)
        assert!(validate_safe_png_path(r"R:\Temp\look.png").is_ok());
        assert!(validate_safe_png_path(r"\\attacker\share\x.png").is_err());
        assert!(validate_safe_png_path(r"..\escape.png").is_err());
        assert!(validate_safe_png_path("smartbulb_config.json").is_err());
        assert!(validate_safe_png_path(r"C:\Windows\System32\evil.png").is_err());
        assert!(validate_safe_png_path(r"R:\Temp\photo.png:hidden_stream").is_err());
        assert!(validate_safe_png_path(r"R:\Temp\CON.png").is_err());
        assert!(validate_safe_png_path(r"R:\Temp\NUL.png").is_err());
        assert!(validate_safe_png_path(r"R:\Temp\COM1.png").is_err());
        assert!(validate_safe_png_path(r"C:\Users\Test\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\x.png").is_err());

        // V2: Sensitive modal confirmation dialog classifier
        assert!(is_sensitive_modal_dialog("Export Configuration — SmartBulb-LAN", "Include plaintext secrets?"));
        assert!(is_sensitive_modal_dialog("Confirm Unbind", "Remove device from Tuya Cloud?"));
        assert!(!is_sensitive_modal_dialog("Info", "Bulb color updated cleanly."));
    }
}
