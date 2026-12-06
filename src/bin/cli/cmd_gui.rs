#[cfg(windows)]
use serde_json::{json, Value};
#[cfg(windows)]
use smartbulb_lan::win32_ui;
#[cfg(windows)]
use std::thread;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
fn send_agent_bridge_cmd(req: &Value) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let pipe_w = win32_ui::to_wide(win32_ui::AGENT_BRIDGE_PIPE_NAME);
    let _ = unsafe { win32_ui::WaitNamedPipeW(pipe_w.as_ptr(), 1500) };
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(win32_ui::AGENT_BRIDGE_PIPE_NAME)
        .map_err(|e| {
            format!(
                "Agent Bridge is not running ({e}). Start it with `SmartBulbLAN.exe --agent-bridge` or `SmartBulbLAN-CLI.exe gui launch`."
            )
        })?;
    let mut line = serde_json::to_string(req).map_err(|e| format!("JSON encode error: {e}"))?;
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
pub(crate) fn handle_gui_command(args: &[String], json_mode: bool) -> Result<(), String> {
    let sub = args.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    if sub.is_empty() || sub == "help" || sub == "-h" || sub == "--help" {
        println!(
            "\
Real-time Win32 GUI Agent Vision & Mouse Bridge (local Named Pipe, zero TCP ports):
  gui launch [--tray]                          Launch SmartBulbLAN.exe --agent-bridge and wait until ready
  gui ping                                     Check bridge status, open windows, and busy state
  gui look [main|cloud|qr|ble|routes|tools|energy|flyout|help|about] [out.png]  Capture lossless PNG + live control coordinates (secrets redacted)
  gui click-xy <x> <y> [window] [--preview]    Click exact pixel (x, y) in window without hijacking physical mouse
  gui click <button_label_or_id> [window]      Click a visible button by label or numeric ID
  gui set-slider <bright|temp> <value> [--preview]   Move visual slider (use --preview to skip sending to bulb)
  gui select <via|sync|proto|scene|region|id> <idx_or_text> [window]  Select ComboBox item
  gui type <field_or_id> <text> [window] [--enter]   Type into Edit control (optionally press ENTER)
  gui open <main|cloud|qr|ble|routes|tools|energy|flyout|help|about>  Open a window
  gui close <main|cloud|qr|ble|routes|tools|energy|flyout|help|about> Close a window
  gui show | hide                              Show main window or minimize to System Tray
  gui wait-idle [timeout_ms]                   Wait until GUI finishes communicating
  gui dialog [button_label]                    Inspect or click a button on an active modal dialog"
        );
        return Ok(());
    }

    if sub == "launch" {
        if let Ok(v) = send_agent_bridge_cmd(&json!({ "action": "ping" })) {
            if v["ok"].as_bool() == Some(true) {
                if json_mode {
                    println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                } else {
                    println!("Agent Bridge already running (open windows: {:?}).", v["open_windows"]);
                }
                return Ok(());
            }
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let gui_exe = exe_dir.join("SmartBulbLAN.exe");
        if !gui_exe.exists() {
            return Err(format!("Could not locate {} next to CLI executable.", gui_exe.display()));
        }
        let mut spawn_args = vec!["--agent-bridge"];
        if args.iter().skip(2).any(|a| a == "--tray") {
            spawn_args.push("--tray");
        }
        win32_ui::spawn_detached_windows_exe(&gui_exe, &spawn_args)?;
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(100));
            if let Ok(v) = send_agent_bridge_cmd(&json!({ "action": "ping" })) {
                if v["ok"].as_bool() == Some(true) {
                    if json_mode {
                        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
                    } else {
                        println!("Launched SmartBulbLAN.exe --agent-bridge (open windows: {:?}).", v["open_windows"]);
                    }
                    return Ok(());
                }
            }
        }
        return Err("SmartBulbLAN.exe launched, but Agent Bridge did not respond within 4s (check if another non-bridge instance was already open).".to_string());
    }

    let req: Value = match sub.as_str() {
        "ping" => json!({ "action": "ping" }),
        "show" => json!({ "action": "show" }),
        "hide" => json!({ "action": "hide" }),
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
            let (win, png_raw) = match (args.get(2), args.get(3)) {
                (Some(a), Some(b)) => (a.as_str(), Some(b.as_str())),
                (Some(a), None) => {
                    if a.to_ascii_lowercase().ends_with(".png") || a.contains('\\') || a.contains('/') {
                        ("main", Some(a.as_str()))
                    } else {
                        (a.as_str(), None)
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
            json!({ "action": "look", "window": win, "png_path": png_resolved })
        }
        "click-xy" | "click_xy" => {
            if args.len() < 4 {
                return Err("Usage: gui click-xy <x> <y> [window] [--preview]".to_string());
            }
            let x: i32 = args[2].parse().map_err(|_| "Invalid integer x")?;
            let y: i32 = args[3].parse().map_err(|_| "Invalid integer y")?;
            let preview = args.iter().skip(4).any(|a| a == "--preview");
            let win = args
                .iter()
                .skip(4)
                .find(|a| !a.starts_with("--"))
                .map(|s| s.as_str())
                .unwrap_or("main");
            json!({ "action": "click_xy", "x": x, "y": y, "window": win, "preview_only": preview })
        }
        "click" => {
            if args.len() < 3 {
                return Err("Usage: gui click <button_label_or_id> [window]".to_string());
            }
            let win = args.get(3).map(|s| s.as_str()).unwrap_or("main");
            json!({ "action": "click", "target": args[2], "window": win })
        }
        "set-slider" | "set_slider" => {
            if args.len() < 4 {
                return Err("Usage: gui set-slider <bright|temp> <value> [--preview]".to_string());
            }
            let val: i32 = args[3].parse().map_err(|_| "Invalid slider integer value")?;
            let preview = args.iter().skip(4).any(|a| a == "--preview");
            json!({ "action": "set_slider", "slider": args[2], "value": val, "apply": !preview })
        }
        "select" => {
            if args.len() < 4 {
                return Err("Usage: gui select <via|sync|proto|scene|region|id> <index_or_text> [window]".to_string());
            }
            let win = args.get(4).map(|s| s.as_str()).unwrap_or("main");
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

    let resp = send_agent_bridge_cmd(&req)?;
    if let Some(png_err) = resp.get("png_error").and_then(|v| v.as_str()) {
        return Err(format!("PNG capture failed: {png_err}"));
    }
    if resp["ok"].as_bool() != Some(true) {
        return Err(resp["error"].as_str().unwrap_or("Agent Bridge command failed").to_string());
    }
    if json_mode || sub == "look" {
        println!("{}", serde_json::to_string_pretty(&resp).unwrap_or_default());
    } else {
        println!("{}", serde_json::to_string(&resp).unwrap_or_default());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn handle_gui_command(_args: &[String], _json_mode: bool) -> Result<(), String> {
    Err("Native Win32 GUI Agent Bridge (`gui`) is only available on Windows.".to_string())
}
