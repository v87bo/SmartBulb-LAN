# SmartBulb-LAN — Technical Architecture

This document is the authoritative technical reference for developers, security reviewers, and AI/MCP tool integrators working on **SmartBulb-LAN**.

---

## 1. Design Philosophy & Hard Invariants

SmartBulb-LAN targets **zero runtime dependencies, ~1.8 MB native Windows binaries, and zero hidden OS footprint**:

| Invariant | Verification / Enforcement |
| :--- | :--- |
| **Pure-Rust, zero-bloat crates** | Only lightweight crypto (`aes`, `aes-gcm`, `cbc`, `ecb`, `md-5`, `sha2`, `hmac`, `p256`, `getrandom`, `subtle`, `zeroize`), `crc32fast`, `qrcode`, `serde`/`serde_json`, and Windows-only `windows` (WinRT BLE). |
| **100% portable footprint** | Zero Windows Registry writes (`REG_AUMID=0`), zero `%LOCALAPPDATA%` folders (`LOCALAPPDATA=0`), config lives beside the executable (`smartbulb_config.json`). Optional Start with Windows uses a standard `Startup\SmartBulb-LAN.lnk` shortcut (OFF by default). |
| **Zero telemetry & zero bundled keys** | No hardcoded third-party Tuya Client IDs, Schemas, or API keys; no analytics; strict official Tuya host allowlists. |
| **Cross-OS core & CLI** | Windows-only FFI is strictly isolated under `#[cfg(windows)]`; `SmartBulbLAN-CLI` builds and passes unit tests on Windows, Linux, and macOS. |
| **Zero-file, zero-exception AI consent** | Zero `.tok` files on disk, zero auth bypass in `--demo`, mandatory human responsibility terms, `WDA_EXCLUDEFROMCAPTURE`, physical TTY check, 5-attempt lockout, and `ERR_HUMAN_ONLY` isolation. |
| **Zero GDI / USER handle leaks** | `--ui-audit` verifies `GR_GDIOBJECTS` and `GR_USEROBJECTS` deltas equal `0` across all 31 audited window states at both `100%` and `150%` DPI. |

---

## 2. Module Map

```text
src/
├── lib.rs                  # Public crate root & OS-conditional module wiring
├── bin/
│   ├── gui.rs              # Windows GUI entry point (`SmartBulbLAN.exe`, Windows subsystem)
│   └── cli/
│       ├── main.rs         # Cross-platform CLI entry (`SmartBulbLAN-CLI`), `ai-auth`, `lang`, `diag-report`
│       ├── args.rs         # Order-independent flag parser & help reference
│       ├── transport.rs    # Unified Via/Sync router (LAN -> BLE -> Cloud QR -> Tuya Dev)
│       ├── cmd_creative.rs # Energy, Cloud Tools, Cloud Pulse, Home Anchor & creative commands
│       ├── cmd_gui.rs      # Windows Named Pipe client (`gui request`, `gui inspect/click/look/...`)
│       └── mcp.rs          # Zero-crate `--schema` & native MCP JSON-RPC 2.0 `stdio` server
├── tuya_lan.rs             # Tuya LAN v3.3 (ECB+CRC32), v3.4 (ECB+HMAC), v3.5 (AES-128-GCM) + pool + push
├── tuya_cloud.rs           # Official BYOK Tuya OpenAPI v1.0/v2.0 (HMAC-SHA256, 7 regions + discovery)
├── tuya_cloud_ext.rs       # Cloud Tools (Thing Shadow, Cloud-Lock, Insights, Energy history)
├── tuya_sharing.rs         # Optional BYOC Smart Life / Tuya Smart QR session (MIT sharing protocol)
├── cloud_push.rs           # 3-tier Cloud Pulse (Pulsar WSS, HTTP/2 SSE, Harmonic Burst-Decay, δ-CRDT, Merkle)
├── anchor.rs               # Optional local Home Anchor HTTP/SSE relay with Merkle digest & Bearer auth
├── ble.rs                  # Windows WinRT BLE GATT scanner, Tuya BLE v3/v4 crypto, Wi-Fi provisioning
├── ap_provisioning.rs      # Phone-free SoftAP provisioning (v3.5 TLS-PSK TCP 6668 + legacy UDP 6669)
├── tls_psk.rs              # Pure-Rust RFC 4279 / RFC 5246 TLS 1.2 PSK (constant-time CBC & GCM)
├── http.rs                 # Windows native WinHTTP TLS 1.3/1.2 + HTTP/2 + WebSocket client
├── win_tls.rs              # Windows Schannel TLS wrapper for direct sockets
├── vault.rs                # Hybrid post-quantum-ready `EnvelopeV1` (AES-256-GCM + AAD + DPAPI/PBKDF2-600k)
├── config/                 # `AppConfig`, multi-bulb CRUD, `DeviceProfile`, atomic storage & DPAPI bridge
├── diagnostics.rs          # Cross-OS structured `StructuredDoc`, RFC 3339/5424 logs, CWE-117 & PII redactor
├── energy.rs               # Real-time wattage physics model, 24h/7d/30d/12m ledger, configurable currency
├── i18n.rs                 # Compile-time exhaustive EN / PT-BR localization + OS language auto-detection
├── ai_auth.rs              # OS-agnostic 60-bit Base32 2FA RAM-only session, lockout & cooldown engine
├── ai_guard.rs             # Cross-OS AI Safety Governor (anti-strobe/Flash, Raw DP filter, WAF/429 circuit breaker, runaway auto-revoke)
├── trace.rs                # Always-on RAM-only Causal Flight Recorder (`256` default / `2048` `--trace`, auto-redacted)
├── sim_bulb.rs             # Local virtual Tuya v3.5 TCP+AES-GCM bulb simulator (`--demo` lab)
├── platform/               # Clean OS boundary: `windows.rs`, `unix.rs`, `http_stub.rs`, `tls_stub.rs`
├── win32_ui.rs             # Pure Win32 FFI bindings (GDI, DWM, ComCtl32, Shell, Named Pipes, Raw Dylib)
└── gui/                    # Native Win32 Per-Monitor DPI v2 desktop interface (`#[cfg(windows)]`)
    ├── mod.rs              # Single-instance mutex, `--demo` / `--ui-audit` / `--tray` bootstrap
    ├── main_win.rs         # Main window message loop, Screen 1/2 orchestration & `WM_APP_AI_REQUEST`
    ├── main_views.rs       # Screen 1 (Dashboard) & Screen 2 (Clean Controls / Group Control) layout
    ├── paint.rs            # Double-buffered custom GDI painting (buttons, sliders, glowing icons, pills)
    ├── theme.rs            # WCAG-verified Dark & Light color palettes + DWM titlebar immersion
    ├── tray.rs             # System Tray icon, dynamic ON/OFF rendering, balloons & minimize-to-tray
    ├── tray_flyout.rs      # Persistent Quick Control Flyout popup with multi-bulb selection
    ├── energy_win.rs       # Energy Monitor charts, currency/tariff settings & Bulb Technical Info
    ├── cloud_win.rs        # Tuya Developer BYOK setup, server auto-detect & Firmware OTA
    ├── qr_win.rs           # Optional BYOC QR Login window
    ├── cloud_tools_win.rs  # Tap-to-Run scenes, Cloud-Lock, Cloud Rename, Offline Queue & Insights
    ├── adv_win.rs          # Pair / BLE scanner, GATT diagnostics & BLE/AP Wi-Fi provisioning
    ├── routes_win.rs       # Optional per-bulb transport (`Via`) overrides in Group Control
    ├── about_win.rs        # Options & About (Language, Global Hotkeys, Startup `.lnk`, Diagnostics, AI 2FA)
    ├── ai_auth_win.rs      # Human-only 2FA AI Authorization dialog (`WDA_EXCLUDEFROMCAPTURE`)
    ├── ai_consent.rs       # Capability tier gate (`OFF`..`UNRESTRICTED`) & `ERR_HUMAN_ONLY` guard
    ├── agent_bridge.rs     # Opt-in Owner+SYSTEM Named Pipe automation server + PID audit + redaction
    ├── hotkeys.rs          # In-app shortcuts, opt-in `RegisterHotKey`, Startup `.lnk` & diagnostics redactor
    ├── live_sync.rs        # Background LAN push (<50ms) + adaptive Cloud Pulse orchestrator
    ├── pixel_oracle.rs     # In-RAM GDI pixel verifier (Delta-E, invisible-control detection, dHash)
    ├── audit.rs            # `--ui-audit` v3 semantic tree, GDI `DT_CALCRECT`, WCAG, GDI/USER leak check
    ├── backup.rs           # Export/Import JSON config dialogs
    ├── md_view.rs          # Zero-crate `RICHEDIT50W` Markdown/StructuredDoc -> RTF viewer with `EDIT` fallback
    └── help_win.rs         # Bilingual EN/PT-BR Quick Guide & Credits window (`RICHEDIT50W`)
```

---

## 3. Cryptography & Secret Storage (`EnvelopeV1`)

All sensitive fields in `smartbulb_config.json` (`local_key`, `cloud_access_secret`, `wifi_password`, `wifi_token`, `qr_access_token`, `qr_refresh_token`) are stored as `"vault1:<base64(EnvelopeV1)>"`:

```json
{
  "v": 1,
  "alg": "aes-256-gcm",
  "kdf": "dpapi",
  "kem": "none",
  "nonce": "<12-byte CSPRNG base64>",
  "kek_wrapped_dek": "<DPAPI or PBKDF2-wrapped 32-byte DEK>",
  "ciphertext": "<AES-256-GCM ciphertext + 16-byte tag>"
}
```

- **Per-field AAD binding:** Every field binds `smartbulb-lan/vault/v1|alg|kdf|kem|<field_context>` as AES-256-GCM AAD, preventing cross-field ciphertext swapping.
- **256-bit post-Grover margin:** Each field gets a fresh 256-bit DEK from the OS CSPRNG (`getrandom`), delivering 128-bit effective post-quantum symmetric security. The explicit `"kem"` field keeps the format crypto-agile for future NIST FIPS 203 (`ML-KEM-768`) wrapping without breaking compatibility.
- **Two KEK providers:**
  1. `dpapi` (Windows default, zero password): wraps each DEK with Windows `CryptProtectData` (CurrentUser scope, fail-closed). Automatically migrates legacy `dpapi:` configs on save.
  2. `pbkdf2-sha256-600k` (Cross-OS encrypted backups via `export-config --encrypted` / `import-config --passphrase`): pure-Rust 600,000-iteration PBKDF2-HMAC-SHA256 wrapping the DEK so secrets migrate safely across Windows, Linux, and macOS without touching plaintext disk storage.
- **Memory hygiene:** All DEKs, session keys, passphrases, and 2FA codes are wrapped in `zeroize::Zeroizing` and compared with `subtle::ConstantTimeEq`.

---

## 4. Zero-File, Zero-Exception 2FA AI & MCP Security Model

SmartBulb-LAN supports native AI-agent integration via **MCP JSON-RPC 2.0 over `stdio`** (`SmartBulbLAN-CLI mcp`) and the local Windows GUI bridge (`--agent-bridge`), engineered under a strict **human-sovereign zero-trust model**:

```text
AI Client (MCP / CLI)
   │  (1) Passive request only (`gui request`) — NEVER returns code or opens bridge
   ▼
Human-Only Authorization Surface
   ├── Windows GUI (`ai_auth_win.rs`)
   │     • Window shielded by `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`
   │     • Terms of Responsibility + mandatory unchecked checkbox
   │     • Tier (`OFF`..`UNRESTRICTED`) + TTL (`15m` / `1h` / `No limit`)
   │     • Generates 60-bit Base32 code (`XXXX-XXXX-XXXX`) strictly in RAM (`Zeroizing`)
   │     • Displayed masked (`••••-••••-••••`) until human clicks `[Show Code]`
   │     • Hard-blocked from ALL AI tiers via `ERR_HUMAN_ONLY`
   │
   └── Cross-OS CLI (`SmartBulbLAN-CLI ai-auth [--run-mcp]`)
         • Requires physical controlling TTY (`GetConsoleMode`+`CONIN$` / `isatty`+`/dev/tty`)
         • Pipes (`echo y | ...`) & non-TTY AI shells rejected with `[ERR_TTY_REQUIRED]`
         • Explicit typed acceptance (`I ACCEPT` / `ACEITO`) + Enter-to-reveal masking
   │
   ▼  (2) Human manually hands 2FA code to AI (`--token` or `SMARTBULB_AI_TOKEN`)
Active Session (`src/ai_auth.rs`)
   • Constant-time verify (`subtle`), Owner+SYSTEM Named Pipe DACL + client PID log
   • 5 invalid attempts -> immediate RAM zeroization + lockout (`ERR_LOCKED_OUT`)
   • 30s anti-spam cooldown after cancel/reject · `<1 ms` `[Revoke Now]` kill switch
   • ZERO `.tok` files on disk · ZERO exception in `--demo` mode
```

### Capability Tiers

| Tier | Allowed Operations | Blocked Operations |
| :--- | :--- | :--- |
| **`OFF`** *(default)* | None (Named Pipe is not even created) | Everything |
| **`AUDIT_ONLY`** | Geometry inspect, diff, redacted `look`, Pixel Oracle, GDI stats, traces, bulb status | All clicks, typing, sliders, bulb state changes |
| **`LIGHT_CONTROL`** | `AUDIT_ONLY` + ON/OFF, brightness, Kelvin, RGB, scenes, timer | Destructive actions, settings/secrets, `ai_auth` |
| **`FULL_LAB`** | Full GUI testing & simulator control | Destructive actions (unbind/remove/clear keys), secrets, `ai_auth` |
| **`UNRESTRICTED`** | Explicit opt-in full control under user responsibility (red alert banner + `[Revoke]`) | Still blocked from `ai_auth`, **OTA Firmware Update** & **Cloud/BLE Unbind** (`ERR_HUMAN_ONLY`), and always protected by the **AI Safety Governor** (`src/ai_guard.rs`) |

### AI Safety Governor (`src/ai_guard.rs`)

Even an explicitly authorized AI is always bounded by six runtime guardrails (applied identically to both the Windows GUI Named Pipe bridge and the cross-OS MCP `stdio` server):

1. **Anti-Strobe & SPI NOR Flash-Wear Shield (`G1`):** per-bulb minimum intervals (`1.5 s` ON/OFF power, `500 ms` DP writes), rolling caps (`8/min`, `40/hr` power; `20/min`, `150/hr` DP writes), and no-op deduplication (`ERR_HW_RATE_LIMIT`).
2. **AI Cloud Quota & Global Circuit Breaker (`G2`):** AI Cloud cap (`6/min`, `40/session`), `60 s` cooldown on `scan-lan`/`scan-ble`/`detect-servers`, plus a global exponential-backoff circuit breaker (`30s -> 120s -> 300s`) in `tuya_cloud.rs` / `tuya_sharing.rs` tripping on `HTTP 429`, `HTTP 403` WAF, `1110`, `28841002`, or `3x 1010/1011/1012` (`ERR_CLOUD_CIRCUIT_OPEN`).
3. **Safe Raw DP Filter & Permanent OTA/Unbind Lock (`G3`):** AI Raw DPs limited to known lighting DPs (`<= 128 B`, strict scalar type/range bounds -> `ERR_UNSAFE_RAW_DP`); Firmware OTA & Unbind permanently `ERR_HUMAN_ONLY`.
4. **Dead-Man's Switch (`G4`):** `30/min`, `150/session` command budget; `5` consecutive Governor denials or `10` consecutive errors immediately auto-revoke the 2FA session (`< 1 ms`, RAM zeroized, tray alert -> `ERR_AI_RUNAWAY_REVOKED`).
5. **LAN-First Isolation (`G5`):** AI sessions default to **LAN-only (`allow_cloud = false`)** unless the human explicitly checks *"Allow Tuya Cloud calls"* in the 2FA dialog or passes `--allow-cloud` to `ai-auth`/`mcp` (`ERR_AI_CLOUD_DISABLED`).
6. **Live Telemetry (`G6`):** live counters surfaced in the 2FA dialog, `gui ping`, and `[AI-GUARD]` Activity Log entries.

---

## 5. Multi-Transport & Live Sync Architecture

- **Independent `Via:` & `Sync:` routes:** Daily commands/state reads follow `Via:` (`Auto: LAN -> BLE -> Cloud QR -> Tuya Dev`), while structural `DeviceProfile` & Name/Model discovery follows `Sync:` (`Auto: Cloud QR -> Tuya Dev -> LAN -> BLE`). Once locked from Cloud, official specs are never degraded by offline probes.
- **Persistent LAN Session Pool (`src/tuya_lan.rs`):** Reuses negotiated v3.4/v3.5 sessions with `TCP_NODELAY`, requires real hardware ACK before updating power state, auto-recovers DHCP IP changes via ARP/broadcast re-discovery, and cleanly releases port `6668` after 25s idle.
- **Live Sync & 3-Tier Cloud Pulse (`src/gui/live_sync.rs`, `src/cloud_push.rs`):** Combines `< 50 ms` non-blocking LAN TCP push with native WinHTTP Pulsar WSS (`wss://mqe.*:8285`), HTTP/2 SSE (`Last-Event-ID`), and HTTP/2 Harmonic Burst-Decay (`400 ms` active burst → `3s/6s/30s` idle).

---

## 6. Automated Verification & Virtual Lab

- **Virtual Tuya v3.5 Lab (`--demo` / `src/sim_bulb.rs`):** Spawns local TCP + AES-128-GCM virtual bulbs on `127.0.0.1` supporting full session handshake, DP mutations, external push notifications, and fault injection (latency, offline, dropped ACKs) with zero writes to the user's real `smartbulb_config.json`.
- **Automated GUI Self-Audit (`--ui-audit` v3 / `src/gui/audit.rs` + `pixel_oracle.rs`):** Runs headlessly in CI at both `100%` and `150%` DPI across **31 window states** (Dark, Light, EN, and PT-BR), verifying zero overlapping controls, zero clipped controls, zero GDI `DT_CALCRECT` text overflows, WCAG AA contrast, interactive control behavior (including 2FA consent gating and masking), and `GR_GDIOBJECTS` / `GR_USEROBJECTS` handle deltas `== 0`.
