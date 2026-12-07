pub(crate) struct ParsedCliFlags {
    pub transport_override: Option<String>,
    pub bulb_selector: Option<String>,
    pub all_bulbs: bool,
    pub json_mode: bool,
    pub args: Vec<String>,
}

pub(crate) fn print_help() {
    println!(
        "\
SmartBulb-LAN CLI (Rust — Local Wi-Fi LAN v3.3/3.4/3.5 + Official BYOK Cloud v2.0 + BLE)

Usage:
  SmartBulbLAN-CLI.exe [--auto|--lan|--qr|--dev|--ble] [--bulb <name|id|idx|ip> | --all] [--json] <command> [args...]

Core commands:
  status                                       Read live bulb state using Via (Auto: LAN -> BLE -> Cloud QR -> Tuya Dev)
  watch [seconds]                              Stream real-time LAN push (<50ms) + Batch Cloud state changes (Ctrl+C to stop)
  bulbs | list-bulbs                           List all saved bulbs (* = active bulb, with routes & Cloud sources)
  bulb-use <name|id|index|ip>                  Switch active bulb in smartbulb_config.json
  bulb-add <name> <ip> <dev_id> <key16> [proto] [ble_mac]  Add or update a saved bulb and make it active
  bulb-rename [selector] <new_name> [--cloud]  Rename active/selected bulb locally (+ sync to Tuya Cloud with --cloud)
  bulb-route <selector> <auto|lan|qr|dev|ble|clear>  Set or clear Per-Bulb Via override for Group/--all control
  bulb-remove <name|id|index|ip>               Remove a bulb from your saved list
  config-show                                  Show active settings & transport status (all secrets redacted)
  live-sync [on|off]                           Show or toggle GUI background Live Sync (saved to config + synced to GUI)
  show-log [on|off]                            Show or toggle GUI Activity Log panel (saved to config + synced to GUI)
  theme [dark|light]                           Show or toggle GUI Dark / Light theme (saved to config + synced to GUI)
  lang [auto|en|pt-br]                         Show or switch GUI/CLI language live (auto detects OS language)
  hotkeys [on|off]                             Show or toggle opt-in Windows global hotkeys (Ctrl+Alt+L / Up / Down)
  diag-report                                  Print safe auto-redacted Markdown diagnostics for GitHub bug reports
  energy-monitor [on|off]                      Show or toggle live energy consumption monitoring & ledger recording
  profile                                      Show currently synchronized DeviceProfile
  profile-refresh | sync-specs                 Sync bulb specs/profile using Sync (Auto: Cloud QR -> Tuya Dev -> LAN -> BLE)
  firmware-check                               Check current bulb firmware & OTA updates (BYOK Cloud v2.0; respects --bulb)
  firmware-update [channel] [--confirm]        Start confirmed OTA firmware update (requires --confirm; respects --bulb)
  firmware-progress [channel]                  Query ongoing OTA firmware upgrade progress (respects --bulb)
  via <auto|lan|qr|dev|ble>                    Set default Control & Read State transport (Via)
  sync-via <auto|lan|qr|dev|ble>               Set default Specs Sync transport (Sync; Auto: QR -> Dev -> LAN -> BLE)
  on | off                                     Turn bulb ON / OFF
  bright <1..100>                              Smart Brightness (preserves current White / RGB Color / Scene mode!)
  white <bright_1..100> <temp_0..100>          White mode (brightness % and warm->cool temp %)
  color <r> <g> <b> [bright_1..100]            RGB / HSV color
  scene <0..7> [bright_1..100]                 Apply animated/preset scene (with optional brightness %)
  timer <minutes>                              Countdown timer in minutes (0 = clear; clamped to bulb countdown_max)
  dp <id_or_code> <value>                      Send raw DP (bool/int/string/JSON object)

Discovery & setup:
  scan-lan [seconds]                           Discover bulbs on local Wi-Fi (MAC/ARP + UDP + TCP 6668 sweep)
  scan-ble [seconds]                           Scan nearby Tuya-compatible BLE bulbs
  probe-ble [mac]                              Deep BLE GATT diagnostics (0x1910)
  pair-ble <ssid> <pass> [mac]                 1-command phone-free bulb pairing to your Tuya account (BLE -> Cloud -> LAN!)
  provision-ble <mac> <ssid> <pass> [token]    Send Wi-Fi credentials over BLE (0x0021 / 0x801B)
  provision-ap <ssid> <pass> [token]           Send Wi-Fi credentials over AP hotspot (v3.5 TLS-PSK 6668 + UDP 6669)
  cloud-setup <auto|region|host> <id> <sec> [uid]  Save Tuya Developer OpenAPI keys ('auto', us|ue|eu|we|in|sg|cn, or custom openapi host)
  cloud-regions [id] [sec] [--save]            Fetch live Tuya subdomains from developer.tuya.com & detect active Data Center(s) on your project
  cloud-clear                                  Remove Tuya Developer keys (keep IP/Device ID/Local Key offline)
  qr-login <client_id> <schema> <user_code> [smartlife|tuyaSmart] [device_id]  Optional BYOC QR login (no keys bundled)
  qr-devices [target_device_id]                List devices from saved BYOC QR session (optionally select target)
  qr-refresh [--if-needed]                     Rotate BYOC QR access/refresh tokens to keep session alive
  qr-logout                                    Revoke & clear BYOC QR session (keep offline LAN & profile)
  qr-scenes                                    List Smart Life / Tuya Smart Tap-to-Run scenes (via BYOC QR session)
  qr-scene-run <scene_name_or_id>              Trigger a whole-home Tap-to-Run scene from Windows / CLI
  cloud-lock [status|on|off] [--force]         Freeze/unfreeze remote Cloud control while keeping local LAN TCP 6668 active
  queue-state <show|on|off|white|color|scene> [--ttl <secs>]
                                               Queue desired state in Tuya v2.0 Shadow for offline/wall-switched-off bulbs
  insights [hours_1..168]                      Forensic Cloud report: Wi-Fi RSSI health, uptime, power outages & hidden DPs
  energy [daily|weekly|monthly|yearly] [--sync-cloud]  Show consumption chart, configurable currency cost & monthly estimate (--all supported)
  energy-config [--currency <$|R$|€|£>] [--tariff <rate>] [--watts <W>] [--standby <W>] [--monitor on|off]  Configure energy monitor
  cloud-pulse [--probe] [--sse <https://...|clear>]  OmniPulse v2 / Cloud Pulse diagnostics & optional port-443 SSE stream URL
  anchor [--port <8787>] [--lan] [--token <sec>]  Run opt-in Tier-4 Home Anchor (/v2/events SSE + /v2/merkle 32B digest)
  device-info [--refresh]                      Show full bulb technical info (LAN/WAN IP, ID, MAC, RSSI, Time Zone, FW)
  unbind [--ble] [--confirm]                   Unbind bulb from Tuya Developer (or via BLE 0x0005; clears stale key; needs --confirm)
  cloud-devices [region] [id] [sec] [uid] [--reveal-keys] [--select <device_id>] [--import-all]
                                               Fetch Device ID & Local Key via official OpenAPI (keys redacted by default)
  cloud-token [ble|ap]                         Generate phone-free Wi-Fi pairing token via official OpenAPI
  config <ip> <dev_id> <key16> [proto] [auto|lan|qr|dev|ble] [ble_mac]
  export-config <file.json> [--include-secrets | --encrypted [pass]]  Export portable JSON or AES-256-GCM encrypted backup
  import-config <file.json> [--passphrase <pass>]  Import JSON or encrypted backup (re-seals secrets into EnvelopeV1 vault)
  gui <request|launch|ping|inspect|diff|pixel-probe|look|click|set-slider|select|type|open|close|trace|gdi-stats|sim> ...
                                               Real-time Win32 GUI AI Bridge v3 (Zero-File 2FA + 5-attempt lockout)
  ai-auth [--tier=<audit|light|lab|unrestricted>] [--ttl=<secs>] [--run-mcp]
                                               Interactive physical-TTY 2FA consent (Windows/Linux/macOS; rejects pipes)
  mcp [--tier=<audit|light|lab|unrestricted>] [--token=<code_2fa>] [--require-token=<code_2fa>]
                                               Run native Model Context Protocol (MCP) JSON-RPC 2.0 stdio server (0 ports)
  --schema                                     Print compact JSON Schema of all CLI commands & MCP capabilities
  about | version | --version | -v             Show version, program metadata, config path & license info

Flags:
  --bulb <name|id|idx|ip>  (or -b)             Target a specific saved bulb without changing the active bulb
  --all                                        Run control/status/watch across ALL configured bulbs in parallel
  --json                                       Output machine-readable JSON (or NDJSON for `watch`)
  --                                           End of global flags (subsequent arguments are treated literally)

License: MIT (Copyright (c) 2026 Jaefferson Queiroz) — see LICENSE & THIRD_PARTY_NOTICES.md.
"
    );
}

pub(crate) fn parse_cli_flags(raw_args: Vec<String>) -> ParsedCliFlags {
    let mut transport_override: Option<String> = None;
    let mut bulb_selector: Option<String> = None;
    let mut all_bulbs = false;
    let mut json_mode = false;
    let mut args: Vec<String> = Vec::with_capacity(raw_args.len());
    let mut literal_rest = false;
    let mut it = raw_args.into_iter().peekable();
    while let Some(a) = it.next() {
        if literal_rest {
            args.push(a);
            continue;
        }
        if a == "--" {
            literal_rest = true;
            continue;
        }
        if args.is_empty() {
            if let Some(val) = a.strip_prefix("--bulb=") {
                bulb_selector = Some(val.to_string());
                continue;
            }
            match a.as_str() {
                "--json" => json_mode = true,
                "--all" => all_bulbs = true,
                "--bulb" | "-b" => {
                    if let Some(val) = it.next() {
                        bulb_selector = Some(val);
                    }
                }
                "--auto" => transport_override = Some("auto".to_string()),
                "--qr" => transport_override = Some("qr".to_string()),
                "--dev" => transport_override = Some("dev".to_string()),
                "--lan" => transport_override = Some("lan".to_string()),
                "--ble" => transport_override = Some("ble".to_string()),
                _ => args.push(a),
            }
        } else {
            let cmd = args[0].to_ascii_lowercase();
            // Accept trailing flags on commands that don't take arbitrary user text/passwords as trailing args.
            let prev_is_passphrase = args.last().is_some_and(|p| p == "--encrypted" || p == "--passphrase");
            let allows_trailing_flags = !prev_is_passphrase
                && !matches!(
                    cmd.as_str(),
                    "pair-ble" | "provision-ble" | "provision-ap" | "cloud-setup" | "qr-login" | "dp"
                )
                && !(cmd == "gui" && args.get(1).is_some_and(|s| s.eq_ignore_ascii_case("type")));
            if allows_trailing_flags {
                if a == "--json" {
                    json_mode = true;
                    continue;
                }
                if a == "--all" {
                    all_bulbs = true;
                    continue;
                }
                if let Some(val) = a.strip_prefix("--bulb=") {
                    bulb_selector = Some(val.to_string());
                    continue;
                }
                if a == "--bulb" || a == "-b" {
                    if let Some(val) = it.next() {
                        bulb_selector = Some(val);
                        continue;
                    }
                }
                // Accept trailing transport override flags except on commands where `--lan`/`--ble` have own meanings
                if !matches!(cmd.as_str(), "anchor" | "home-anchor" | "unbind") {
                    match a.as_str() {
                        "--auto" => {
                            transport_override = Some("auto".to_string());
                            continue;
                        }
                        "--lan" => {
                            transport_override = Some("lan".to_string());
                            continue;
                        }
                        "--qr" => {
                            transport_override = Some("qr".to_string());
                            continue;
                        }
                        "--dev" => {
                            transport_override = Some("dev".to_string());
                            continue;
                        }
                        "--ble" => {
                            transport_override = Some("ble".to_string());
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            args.push(a);
        }
    }
    ParsedCliFlags {
        transport_override,
        bulb_selector,
        all_bulbs,
        json_mode,
        args,
    }
}

pub(crate) fn parse_u32_range(raw: &str, name: &str, min: u32, max: u32) -> Result<u32, String> {
    let v = raw
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("Invalid {name} '{raw}' (expected integer {min}..={max})."))?;
    if v < min || v > max {
        return Err(format!("{name} out of range: {v} (expected {min}..={max})."));
    }
    Ok(v)
}

pub(crate) fn validate_cli_dp_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty() || id.len() > 64 {
        return Err("DP ID/code must be 1..=64 ASCII characters (e.g. '20' or 'switch_led').".to_string());
    }
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(format!(
            "Invalid DP ID/code '{id}' (only ASCII letters, digits, '_' and '-' are allowed)."
        ));
    }
    Ok(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_flag_parsing_preserves_literal_values_and_double_dash() {
        let f1 = parse_cli_flags(vec![
            "--lan".to_string(),
            "--bulb".to_string(),
            "Bedroom".to_string(),
            "--json".to_string(),
            "status".to_string(),
        ]);
        assert_eq!(f1.transport_override.as_deref(), Some("lan"));
        assert_eq!(f1.bulb_selector.as_deref(), Some("Bedroom"));
        assert!(!f1.all_bulbs);
        assert!(f1.json_mode);
        assert_eq!(f1.args, vec!["status"]);

        let f_all = parse_cli_flags(vec!["--all".to_string(), "off".to_string()]);
        assert!(f_all.all_bulbs);
        assert_eq!(f_all.args, vec!["off"]);

        let f_eq = parse_cli_flags(vec!["--bulb=Living".to_string(), "on".to_string()]);
        assert_eq!(f_eq.bulb_selector.as_deref(), Some("Living"));
        assert_eq!(f_eq.args, vec!["on"]);

        // Password equal to "--json" in pair-ble must NOT be stripped as a flag
        let f2 = parse_cli_flags(vec![
            "pair-ble".to_string(),
            "MyWiFi".to_string(),
            "--json".to_string(),
        ]);
        assert!(!f2.json_mode);
        assert_eq!(f2.args, vec!["pair-ble", "MyWiFi", "--json"]);

        // Trailing `--json` and transport flags on status work
        let f3 = parse_cli_flags(vec!["status".to_string(), "--lan".to_string(), "--json".to_string()]);
        assert!(f3.json_mode);
        assert_eq!(f3.transport_override.as_deref(), Some("lan"));
        assert_eq!(f3.args, vec!["status"]);

        // `anchor --lan` and `unbind --ble` keep their own subcommand flags intact!
        let f_anchor = parse_cli_flags(vec!["anchor".to_string(), "--lan".to_string()]);
        assert!(f_anchor.transport_override.is_none());
        assert_eq!(f_anchor.args, vec!["anchor", "--lan"]);
        let f_unbind = parse_cli_flags(vec!["unbind".to_string(), "--ble".to_string(), "--confirm".to_string()]);
        assert!(f_unbind.transport_override.is_none());
        assert_eq!(f_unbind.args, vec!["unbind", "--ble", "--confirm"]);

        // `--` stops flag extraction
        let f4 = parse_cli_flags(vec![
            "status".to_string(),
            "--".to_string(),
            "--json".to_string(),
        ]);
        assert!(!f4.json_mode);
        assert_eq!(f4.args, vec!["status", "--json"]);

        // Passphrase equal to "--json" after `--encrypted` or `--passphrase` must NOT be stripped!
        let f5 = parse_cli_flags(vec![
            "export-config".to_string(),
            "vault.json".to_string(),
            "--encrypted".to_string(),
            "--json".to_string(),
        ]);
        assert!(!f5.json_mode);
        assert_eq!(f5.args, vec!["export-config", "vault.json", "--encrypted", "--json"]);
    }

    #[test]
    fn test_cli_parse_u32_range_and_dp_id_validation() {
        assert_eq!(parse_u32_range("50", "brightness", 1, 100).unwrap(), 50);
        assert!(parse_u32_range("0", "brightness", 1, 100).is_err());
        assert!(parse_u32_range("101", "brightness", 1, 100).is_err());
        assert!(parse_u32_range("abc", "brightness", 1, 100).is_err());
        assert!(parse_u32_range("-5", "brightness", 1, 100).is_err());

        assert_eq!(validate_cli_dp_id("20").unwrap(), "20");
        assert_eq!(validate_cli_dp_id("switch_led").unwrap(), "switch_led");
        assert!(validate_cli_dp_id("").is_err());
        assert!(validate_cli_dp_id("bad id").is_err());
        assert!(validate_cli_dp_id("dp\n20").is_err());
    }
}
