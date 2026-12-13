# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `0.1.x` | :white_check_mark: Yes |

## Security Architecture & Invariants

SmartBulb-LAN is engineered as a **100% local-first, zero-telemetry** native Rust application with defense-in-depth across storage, network transport, and optional AI/automation tooling:

1. **Encryption at Rest (`EnvelopeV1` — `src/vault.rs`)**:
   - All stored secrets (`local_key`, `cloud_access_secret`, `wifi_password`, `wifi_token`, `qr_access_token`, `qr_refresh_token`) are sealed with **AES-256-GCM** using per-field Authenticated Associated Data (**AAD**) and a fresh 256-bit DEK per field.
   - On Windows, each DEK is wrapped via **Windows DPAPI** (`CryptProtectData`, CurrentUser scope, fail-closed).
   - Encrypted cross-OS backups (`export-config --encrypted`) wrap the DEK with **PBKDF2-HMAC-SHA256 (600,000 iterations)**.
   - Ephemeral keys and decrypted secrets are wiped from memory on drop (`zeroize`).
2. **Transport Hardening (`src/http.rs`, `src/tuya_lan.rs`, `src/tls_psk.rs`, `src/ble.rs`)**:
   - Cloud HTTPS via native WinHTTP enforces **TLS 1.3 preferred / TLS 1.2 minimum**, blocks SSLv3/TLS 1.0/1.1, disables automatic redirects, enforces a strict official Tuya host allowlist, guards against CRLF header injection, and caps response sizes.
   - MAC and token comparisons run in constant time (`subtle`).
   - Nonces and session keys come exclusively from the OS CSPRNG (`getrandom` / `BCryptGenRandom`).
   - BLE diagnostic logs (`smartbulb_debug.log`) are strictly opt-in (`probe-ble` or `SMARTBULB_BLE_DEBUG=1`) with pairing frames redacted.
3. **Zero-File, Zero-Exception 2FA AI & MCP Consent (`src/ai_auth.rs`, `src/gui/ai_auth_win.rs`)**:
   - The optional local automation bridge (`--agent-bridge`) and MCP `stdio` server (`mcp`) are **OFF by default**.
   - **Zero `.tok` files on disk** — ephemeral 60-bit Base32 2FA codes (`XXXX-XXXX-XXXX`) live strictly in RAM (`Zeroizing`).
   - **Zero exception for `--demo`** — demo mode enforces the exact same human consent flow as production.
   - **Mandatory Responsibility Terms** must be explicitly accepted by a human before any session can activate.
   - **Anti-Screen-Capture & Masking**: codes render masked (`••••-••••-••••`) by default, and the Windows 2FA dialog applies `SetWindowDisplayAffinity(..., WDA_EXCLUDEFROMCAPTURE)` to hide the dialog from screenshots, screen-sharing, and Vision AIs.
   - **Physical-TTY-Only CLI (`ai-auth`)**: verifies an interactive console (`GetConsoleMode` + `CONIN$` on Windows; `isatty` + `/dev/tty` on Linux/macOS), rejecting piped/scripted input with `[ERR_TTY_REQUIRED]`.
   - **5-Attempt Hard Lockout (`ERR_LOCKED_OUT`)**, 30-second anti-spam request cooldown, client PID audit (`GetNamedPipeClientProcessId`), Owner+SYSTEM Named Pipe DACL, and `ERR_HUMAN_ONLY` isolation preventing even `UNRESTRICTED` AI sessions from touching the 2FA authorization dialog, Firmware OTA updates, or Cloud/BLE Unbind controls.
4. **AI Safety Governor & Global Cloud WAF/429 Circuit Breaker (`src/ai_guard.rs`)**:
   - **Hardware Anti-Strobe & SPI NOR Flash-Wear Shield:** enforces minimum per-bulb write intervals (`1.5 s` ON/OFF power toggle, `500 ms` DP write), rolling per-minute/per-hour ceilings (`8/min`, `40/hr` power; `20/min`, `150/hr` DP writes), and no-op deduplication so an authorized AI loop cannot stress LED drivers/capacitors or wear out bulb SPI Flash.
   - **LAN-First Default & Cloud Circuit Breaker:** AI sessions default to **LAN-only (`allow_cloud = false`)** until explicitly opted in via the 2FA dialog or `--allow-cloud`. Opt-in AI Cloud calls are capped (`6/min`, `40/session`), heavy discovery (`scan-lan`, `scan-ble`, `detect-servers`) has a `60 s` cooldown, and a global exponential-backoff circuit breaker (`30s -> 120s -> 300s`) pauses Tuya Cloud traffic on `HTTP 429`, `HTTP 403` WAF blocks, Tuya `1110`, `28841002`, or 3 consecutive `1010/1011/1012` token failures to protect the user's WAN IP and Tuya account.
   - **Safe Raw DP Validator & Dead-Man's Switch:** AI Raw DP writes are restricted to validated lighting DPs (`<= 128 B`, strict scalar type/range bounds -> `ERR_UNSAFE_RAW_DP`), and `5` consecutive Governor denials or `10` consecutive errors trigger immediate `< 1 ms` auto-revocation (`ERR_AI_RUNAWAY_REVOKED`).
5. **Defense-in-Depth Hardening (`V1–V8`):**
   - **Zero Shell Execution:** `0` calls to `Command::new` / `cmd.exe` / `powershell.exe` / `sh -c`; `ShellExecuteW` strictly allowlists official `https://github.com/v87bo/SmartBulb-LAN` URLs or validated local directories.
   - **Expanded `ERR_HUMAN_ONLY` Boundary:** BLE/AP Wi-Fi provisioning, Config Export/Import, OS Startup `.lnk`, Global Hotkeys, Shell links, Diagnostics clipboard, and affirmative clicks (`yes`/`ok`) on sensitive `#32770` modal dialogs are permanently blocked from AI even in `UNRESTRICTED`.
   - **Privacy, Input & Local Network Hardening:** AI inspection redacts live IPs/Device IDs/MACs/SSIDs/Cloud reports outside `--demo`; untrusted bulb/scene strings are stripped of ANSI/control chars (`sanitize_untrusted_ai_text`); config loads are bounded (`4 MiB`, `256` bulbs) with symlink rejection; PNG paths reject NTFS ADS, DOS reserved names, and app/Startup folders; `OmniPulseAnchorServer` (`src/anchor.rs`) enforces strict loopback `Host:` validation (anti-DNS-Rebinding), cross-origin `Origin:` blocking, `32`-header cap, per-IP connection limits, and `401` lockout.

## Reporting a Vulnerability

**Please do NOT report security vulnerabilities in public GitHub Issues.**

1. Use GitHub's private vulnerability reporting channel:
   **[Report a Security Advisory](https://github.com/v87bo/SmartBulb-LAN/security/advisories/new)**
   (or contact the maintainer directly at **`v87bo@proton.me`**).
2. Include a clear description, reproduction steps, affected version/OS, and potential impact.
3. **Never include personal secrets** (real LAN/WAN IPs, MAC addresses, Device IDs, `local_key`s, Wi-Fi passwords, or Tuya Cloud keys/tokens).

You will receive an acknowledgment within **72 hours**, and we will coordinate a fix and disclosure timeline with you once confirmed.

## No Warranty & Scope

SmartBulb-LAN is an independent, free open-source project provided **"AS IS"** under the [MIT License](LICENSE), without warranty of any kind. While its architecture is engineered to align with recognized cryptographic, transport, logging, and application security standards (NIST SP 800-38D / 800-132, RFC 8446 / 5246 / 4279 / 3339 / 5424, OWASP ASVS / CWE-117), it is **not** formally lab-certified (e.g., FIPS 140-3, ISO 27001, or commercial Authenticode signing). Use of this software — including optional Cloud APIs, Firmware OTA updates, Raw DP commands, and opt-in AI/MCP automation — is solely at the user's own risk.
