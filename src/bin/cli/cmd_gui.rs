#[cfg(windows)]
use serde_json::{json, Value};
#[cfg(windows)]
use smartbulb_lan::ai_auth::AiTier;
#[cfg(windows)]
use smartbulb_lan::platform;
#[cfg(windows)]
use smartbulb_lan::win32_ui;

/// Resolves the ephemeral 2FA session code strictly from explicit `--token` or `SMARTBULB_AI_TOKEN`
/// environment variable (ZERO `.tok` files on disk!).
#[cfg(windows)]
fn resolve_bridge_token(explicit: Option<&str>) -> String {
    if let Some(t) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return t.to_string();
    }
    if let Ok(env_t) = std::env::var("SMARTBULB_AI_TOKEN") {
        let trimmed = env_t.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

#[cfg(windows)]
pub(crate) fn send_agent_bridge_cmd(req: &Value, explicit_token: Option<&str>) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let mut payload = req.clone();
    if let Some(obj) = payload.as_object_mut() {
        if !obj.contains_key("token") {
            let tok = resolve_bridge_token(explicit_token);
            if !tok.is_empty() {
                obj.insert("token".to_string(), Value::String(tok));
            }
        }
    }
    let pipe_w = win32_ui::to_wide(win32_ui::AGENT_BRIDGE_PIPE_NAME);
    let _ = unsafe { win32_ui::WaitNamedPipeW(pipe_w.as_ptr(), 1500) };
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(win32_ui::AGENT_BRIDGE_PIPE_NAME)
        .map_err(|e| {
            format!(
                "Agent Bridge is not running ({e}). Start it with `SmartBulbLAN.exe --agent-bridge` or `SmartBulbLAN-CLI.exe gui launch [--demo]`."
            )
        })?;
    let mut line = serde_json::to_string(&payload).map_err(|e| format!("JSON encode error: {e}"))?;
    line.push('\n');
    pipe.write_all(line.as_bytes())
        .map_err(|e| format!("Failed to send command to Agent Bridge: {e}"))?;
    let _ = pipe.flush();

    let mut reader = BufReader::new(pipe);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("Failed to read Agent Bridge reply: {e}"))?;
    serde_json::from_str::<Value>(resp_line.trim())
        .map_err(|e| format!("Invalid Agent Bridge JSON reply: {e}"))
}

#[cfg(windows)]
fn extract_flag_val(args: &[String], name: &str) -> Option<String> {
    let eq_prefix = format!("{name}=");
    let mut i = 0;
    while i < args.len() {
        if let Some(v) = args[i].strip_prefix(&eq_prefix) {
            return Some(v.to_string());
        }
        if args[i] == name && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

#[cfg(windows)]
pub(crate) fn handle_gui_command(args: &[String], json_mode: bool) -> Result<(), String> {
    let sub = args.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    let explicit_token = extract_flag_val(args, "--token");
    if sub.is_empty() || sub == "help" || sub == "-h" || sub == "--help" {
        println!(
            "\
Real-time Win32 GUI AI Bridge v3 (Zero-File 2FA RAM Code + 5-Attempt Lockout + WDA_EXCLUDEFROMCAPTURE):
  gui request [--tier=<audit|light|lab|unrestricted>] [--ttl=<secs>]
                                               Send passive access request to running GUI (human approves via 2FA dialog)
  gui launch [--demo] [--tier=<audit|light|lab|unrestricted>] [--ttl=<secs>] [--trace]
                                               Launch SmartBulbLAN.exe and open the human-only 2FA Consent dialog (bridge starts OFF)
  gui ping --token=<CODE>                      Check bridge status, AI tier, GDI/USER handles, and open windows
  gui inspect [window] [--pixels]              Compact (~1-2 KB) visible-only vector tree + state_hash (+ optional RAM Pixel Oracle)
  gui diff [window]                            Return ONLY UI & bulb state delta since previous inspect/diff
  gui pixel-probe [window] [control_id]        In-RAM GDI Pixel Oracle (mean RGB, ΔE, invisible-control detector, dHash — 0 PNGs)
  gui look [window] [out.png] [--crop <spec>]  Capture lossless PNG (optional --crop header|body|controls|footer|x,y,w,h) + live controls
  gui click-xy <x> <y> [window] [--preview] [--wait] [--expect-hash <h>]
  gui click <button_label_or_id> [window] [--wait] [--expect-hash <h>]
  gui set-slider <bright|temp> <value> [--preview] [--wait]
  gui select <via|sync|proto|scene|region|id> <idx_or_text> [window]
  gui type <field_or_id> <text> [window] [--enter]
  gui open | close <main|cloud|qr|ble|routes|tools|energy|flyout|help|about>
  gui show | hide | wait-idle [timeout_ms] | dialog [button_label]
  gui trace [on|off|dump|clear]                Control or dump opt-in Causal Flight Recorder NDJSON
  gui gdi-stats                                Read live process GR_GDIOBJECTS & GR_USEROBJECTS counts
  gui sim <status | fault <idx> [--latency=<ms>] [--offline] [--drop-acks] [--reject] | push <idx> <dp_json>>

Note: Supply the 2FA code via `--token=XXXX-XXXX-XXXX` or `SMARTBULB_AI_TOKEN` env var (zero `.tok` files)."
        );
        return Ok(());
    }

    if sub == "request" || sub == "request-access" {
        let req_tier = extract_flag_val(args, "--tier")
            .or_else(|| extract_flag_val(args, "--ai-tier"))
            .and_then(|v| AiTier::from_str_name(&v))
            .unwrap_or(AiTier::LightControl);
        let req_ttl = extract_flag_val(args, "--ttl")
            .or_else(|| extract_flag_val(args, "--ai-ttl"))
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(900);
        let delivered = platform::notify_running_gui_ai_request(req_tier as u8, req_ttl);
        if !delivered {
            return Err("No running SmartBulbLAN.exe GUI found. Ask the user to start SmartBulbLAN.exe (or run `gui launch [--demo]`).".to_string());
        }
        let msg = "Passive 2FA authorization request sent to the user's screen. The AI bridge stays OFF until the user accepts the Responsibility Terms, activates a session, and shares the RAM-only 2FA code (`--token=XXXX-XXXX-XXXX`).";
        if json_mode {
            println!("{}", serde_json::to_string_pretty(&json!({
                "ok": true,
                "status": "awaiting_human_2fa",
                "suggested_tier": req_tier.code_name(),
                "suggested_ttl_secs": req_ttl,
                "message": msg,
            })).unwrap_or_default());
        } else {
            println!("{msg}");
        }
        return Ok(());
    }

    if sub == "launch" {
        let is_demo = args.iter().skip(2).any(|a| a == "--demo" || a == "--sim");
        let req_tier = extract_flag_val(args, "--tier")
            .or_else(|| extract_flag_val(args, "--ai-tier"))
            .and_then(|v| AiTier::from_str_name(&v))
            .unwrap_or(AiTier::LightControl);
        let req_ttl = extract_flag_val(args, "--ttl")
            .or_else(|| extract_flag_val(args, "--ai-ttl"))
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(900);

        let already_notified = if is_demo {
            win32_ui::notify_running_demo_gui_ai_request(req_tier as u8, req_ttl)
        } else {
            platform::notify_running_gui_ai_request(req_tier as u8, req_ttl)
        };
        if already_notified {
            let msg = "SmartBulbLAN.exe is already running — sent passive 2FA consent prompt to the user's screen (bridge remains OFF until user approves and shares the 2FA code).";
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "status": "awaiting_human_2fa",
                    "already_running": true,
                    "demo": is_demo,
                    "message": msg,
                })).unwrap_or_default());
            } else {
                println!("{msg}");
            }
            return Ok(());
        }

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let gui_exe = exe_dir.join("SmartBulbLAN.exe");
        if !gui_exe.exists() {
            return Err(format!("Could not locate {} next to CLI executable.", gui_exe.display()));
        }
        let mut owned_args: Vec<String> = vec!["--agent-bridge".to_string()];
        if is_demo {
            owned_args.push("--demo".to_string());
        }
        if args.iter().skip(2).any(|a| a == "--trace") {
            owned_args.push("--trace".to_string());
        }
        owned_args.push(format!("--ai-tier={}", req_tier.code_name().to_ascii_lowercase()));
        owned_args.push(format!("--ai-ttl={req_ttl}"));
        let spawn_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
        win32_ui::spawn_detached_windows_exe(&gui_exe, &spawn_refs)?;

        let msg = "Launched SmartBulbLAN.exe with the capture-shielded 2FA Consent dialog. The bridge stays OFF until the user accepts the Responsibility Terms on screen and provides the ephemeral RAM-only 2FA code (`--token=XXXX-XXXX-XXXX`).";
        if json_mode {
            println!("{}", serde_json::to_string_pretty(&json!({
                "ok": true,
                "status": "awaiting_human_2fa",
                "demo": is_demo,
                "suggested_tier": req_tier.code_name(),
                "suggested_ttl_secs": req_ttl,
                "message": msg,
            })).unwrap_or_default());
        } else {
            println!("{msg}");
        }
        return Ok(());
    }

    let req: Value = match sub.as_str() {
        "ping" => json!({ "action": "ping" }),
        "gdi-stats" | "gdi_stats" => json!({ "action": "gdi_stats" }),
        "show" => json!({ "action": "show" }),
        "hide" => json!({ "action": "hide" }),
        "inspect" => {
            let pixels = args.iter().skip(2).any(|a| a == "--pixels");
            let win = args
                .iter()
                .skip(2)
                .find(|a| !a.starts_with("--"))
                .map(String::as_str)
                .unwrap_or("main");
            json!({ "action": "inspect", "window": win, "pixels": pixels })
        }
        "diff" => {
            let win = args
                .iter()
                .skip(2)
                .find(|a| !a.starts_with("--"))
                .map(String::as_str)
                .unwrap_or("main");
            json!({ "action": "diff", "window": win })
        }
        "pixel-probe" | "pixel_probe" => {
            let pos: Vec<&str> = args
                .iter()
                .skip(2)
                .filter(|a| !a.starts_with("--"))
                .map(String::as_str)
                .collect();
            let win = pos.first().copied().unwrap_or("main");
            let ctrl_id = pos.get(1).and_then(|s| s.parse::<u16>().ok());
            json!({ "action": "pixel_probe", "window": win, "control_id": ctrl_id })
        }
        "trace" => {
            let mode = args.get(2).map(String::as_str).unwrap_or("dump");
            let since = extract_flag_val(args, "--since")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let limit = extract_flag_val(args, "--limit")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(100);
            json!({ "action": "trace", "mode": mode, "since_seq": since, "limit": limit })
        }
        "sim" => {
            let ssub = args.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "status".to_string());
            match ssub.as_str() {
                "status" => json!({ "action": "sim_status" }),
                "fault" => {
                    let idx = args.get(3).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    let lat = extract_flag_val(args, "--latency")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    let offline = args.iter().any(|a| a == "--offline");
                    let drop_acks = args.iter().any(|a| a == "--drop-acks");
                    let reject = args.iter().any(|a| a == "--reject");
                    json!({
                        "action": "sim_fault",
                        "index": idx,
                        "latency_ms": lat,
                        "offline": offline,
                        "drop_acks": drop_acks,
                        "reject_commands": reject,
                    })
                }
                "push" => {
                    let idx = args.get(3).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    let raw_dps = args.get(4).ok_or("Usage: gui sim push <bulb_index> '<dps_json>'")?;
                    let dps: Value = serde_json::from_str(raw_dps)
                        .map_err(|e| format!("Invalid DP JSON object: {e}"))?;
                    json!({ "action": "sim_push", "index": idx, "dps": dps })
                }
                other => return Err(format!("Unknown gui sim subcommand '{other}'. Use: status, fault, push.")),
            }
        }
        "open" => {
            let w = args.get(2).ok_or("Usage: gui open <main|cloud|qr|ble|routes|tools|energy|flyout|help|about>")?;
            json!({ "action": "open", "window": w })
        }
        "close" => {
            let w = args.get(2).map(|s| s.as_str()).unwrap_or("main");
            json!({ "action": "close", "window": w })
        }
        "wait-idle" | "wait_idle" => {
            let ms = args.get(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(10_000);
            json!({ "action": "wait_idle", "timeout_ms": ms })
        }
        "dialog" => {
            let btn = args.get(2).map(|s| s.as_str()).unwrap_or("");
            json!({ "action": "dialog", "button": btn })
        }
        "look" => {
            let crop = extract_flag_val(args, "--crop");
            let mut pos: Vec<&str> = Vec::new();
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--crop" || args[i] == "--token" {
                    i += 2;
                    continue;
                }
                if args[i].starts_with("--") {
                    i += 1;
                    continue;
                }
                pos.push(&args[i]);
                i += 1;
            }
            let (win, png_raw) = match (pos.first(), pos.get(1)) {
                (Some(a), Some(b)) => (*a, Some(*b)),
                (Some(a), None) => {
                    if a.to_ascii_lowercase().ends_with(".png") || a.contains('\\') || a.contains('/') {
                        ("main", Some(*a))
                    } else {
                        (*a, None)
                    }
                }
                _ => ("main", None),
            };
            let png_resolved: Option<String> = png_raw.map(|p| {
                let pb = std::path::PathBuf::from(p);
                if pb.is_relative() {
                    std::env::current_dir()
                        .map(|cwd| cwd.join(&pb).display().to_string())
                        .unwrap_or_else(|_| p.to_string())
                } else {
                    p.to_string()
                }
            });
            json!({ "action": "look", "window": win, "png_path": png_resolved, "crop": crop })
        }
        "click-xy" | "click_xy" => {
            if args.len() < 4 {
                return Err("Usage: gui click-xy <x> <y> [window] [--preview] [--wait] [--expect-hash <h>]".to_string());
            }
            let x: i32 = args[2].parse().map_err(|_| "Invalid integer x")?;
            let y: i32 = args[3].parse().map_err(|_| "Invalid integer y")?;
            let preview = args.iter().skip(4).any(|a| a == "--preview");
            let wait = args.iter().skip(4).any(|a| a == "--wait");
            let expect_hash = extract_flag_val(args, "--expect-hash");
            let win = args
                .iter()
                .skip(4)
                .find(|a| !a.starts_with("--"))
                .map(|s| s.as_str())
                .unwrap_or("main");
            json!({
                "action": "click_xy",
                "x": x,
                "y": y,
                "window": win,
                "preview_only": preview,
                "wait": wait,
                "expect_hash": expect_hash,
            })
        }
        "click" => {
            if args.len() < 3 {
                return Err("Usage: gui click <button_label_or_id> [window] [--wait] [--expect-hash <h>]".to_string());
            }
            let wait = args.iter().skip(3).any(|a| a == "--wait");
            let expect_hash = extract_flag_val(args, "--expect-hash");
            let mut win = "main";
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--expect-hash" || args[i] == "--token" {
                    i += 2;
                    continue;
                }
                if !args[i].starts_with("--") {
                    win = &args[i];
                    break;
                }
                i += 1;
            }
            json!({
                "action": "click",
                "target": args[2],
                "window": win,
                "wait": wait,
                "expect_hash": expect_hash,
            })
        }
        "set-slider" | "set_slider" => {
            if args.len() < 4 {
                return Err("Usage: gui set-slider <bright|temp> <value> [--preview] [--wait]".to_string());
            }
            let val: i32 = args[3].parse().map_err(|_| "Invalid slider integer value")?;
            let preview = args.iter().skip(4).any(|a| a == "--preview");
            let wait = args.iter().skip(4).any(|a| a == "--wait");
            json!({ "action": "set_slider", "slider": args[2], "value": val, "apply": !preview, "wait": wait })
        }
        "select" => {
            if args.len() < 4 {
                return Err("Usage: gui select <via|sync|proto|scene|region|id> <index_or_text> [window]".to_string());
            }
            let win = args.get(4).filter(|s| !s.starts_with("--")).map(|s| s.as_str()).unwrap_or("main");
            json!({ "action": "select", "target": args[2], "value": args[3], "window": win })
        }
        "type" => {
            if args.len() < 4 {
                return Err("Usage: gui type <field_or_id> <text> [window] [--enter]".to_string());
            }
            let enter = args.iter().skip(4).any(|a| a == "--enter");
            let win = args
                .iter()
                .skip(4)
                .find(|a| !a.starts_with("--"))
                .map(|s| s.as_str())
                .unwrap_or("main");
            json!({ "action": "type", "target": args[2], "text": args[3], "window": win, "press_enter": enter })
        }
        other => return Err(format!("Unknown gui subcommand '{other}'. Run `SmartBulbLAN-CLI.exe gui help`.")),
    };

    let resp = send_agent_bridge_cmd(&req, explicit_token.as_deref())?;
    if let Some(png_err) = resp.get("png_error").and_then(|v| v.as_str()) {
        return Err(format!("PNG capture failed: {png_err}"));
    }
    if resp["ok"].as_bool() != Some(true) {
        let code = resp["error_code"].as_str().unwrap_or("");
        let msg = resp["error"].as_str().unwrap_or("Agent Bridge command failed");
        return Err(if code.is_empty() {
            msg.to_string()
        } else {
            format!("[{code}] {msg}")
        });
    }
    if json_mode || sub == "look" || sub == "inspect" || sub == "diff" || sub == "pixel-probe" {
        println!("{}", serde_json::to_string_pretty(&resp).unwrap_or_default());
    } else {
        println!("{}", serde_json::to_string(&resp).unwrap_or_default());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn send_agent_bridge_cmd(
    _req: &serde_json::Value,
    _explicit_token: Option<&str>,
) -> Result<serde_json::Value, String> {
    Err("Native Win32 GUI Agent Bridge is only available on Windows.".to_string())
}

#[cfg(not(windows))]
pub(crate) fn handle_gui_command(_args: &[String], _json_mode: bool) -> Result<(), String> {
    Err("Native Win32 GUI Agent Bridge (`gui`) is only available on Windows.".to_string())
}
