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
   - **5-Attempt Hard Lockout (`ERR_LOCKED_OUT`)**, 30-second anti-spam request cooldown, client PID audit (`GetNamedPipeClientProcessId`), Owner+SYSTEM Named Pipe DACL, and `ERR_HUMAN_ONLY` isolation preventing even `UNRESTRICTED` AI sessions from touching the 2FA authorization dialog.

## Reporting a Vulnerability

**Please do NOT report security vulnerabilities in public GitHub Issues.**

1. Use GitHub's private vulnerability reporting channel:
   **[Report a Security Advisory](https://github.com/v87bo/SmartBulb-LAN/security/advisories/new)**
2. Include a clear description, reproduction steps, affected version/OS, and potential impact.
3. **Never include personal secrets** (real LAN/WAN IPs, MAC addresses, Device IDs, `local_key`s, Wi-Fi passwords, or Tuya Cloud keys/tokens).

You will receive an acknowledgment within **72 hours**, and we will coordinate a fix and disclosure timeline with you once confirmed.
