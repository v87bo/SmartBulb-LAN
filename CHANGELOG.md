# Changelog

All notable changes to **SmartBulb-LAN** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-06

Initial public release of **SmartBulb-LAN** — a lightweight (~1.8 MB), 100% portable, zero-runtime native Rust controller for Tuya-compatible Wi-Fi & Bluetooth LE smart bulbs.

### Added
- **Local Wi-Fi LAN Engine (`v3.3`, `v3.4`, `v3.5`):**
  - Direct encrypted TCP `6668` client (AES-ECB + CRC32 / HMAC-SHA256 / AES-128-GCM) with auto-detection, `TCP_NODELAY`, persistent session pool, strict hardware ACK verification, DHCP IP change auto-recovery, and UDP `6666/6667/7000` + parallel `/24` TCP `6668` discovery.
  - Real-time non-blocking LAN push sync (`< 50 ms`) and `Via: Auto` (`LAN -> BLE -> Cloud QR -> Tuya Dev`).
- **Two-Screen Native Win32 Desktop GUI (`SmartBulbLAN.exe`):**
  - Dark & Light theme support, Per-Monitor DPI v2 (`100%`–`150%+`), single-instance focus, 16 persistent custom RGB colors, Smart Brightness (adapting across White, RGB Color, and Animated Scene modes), inline bulb rename, and parallel multi-bulb Group Control with optional per-bulb `Via` overrides.
  - Persistent **System Tray Quick Control Flyout** with dynamic ON/OFF icons, multi-bulb checkboxes, quick presets, and `--tray` startup flag.
- **Native Multi-Language Support (`EN` & `PT-BR`):**
  - Zero-crate compile-time exhaustive i18n engine (`src/i18n.rs`) with automatic OS language detection (`"auto"`), instant live switching across all GUI windows (no restart required), and CLI `lang [auto|en|pt-br]`.
- **Optional BYOK Cloud OpenAPI, BYOC QR & WinRT BLE GATT:**
  - Independent `Via:` (control/read) and `Sync:` (structural `DeviceProfile` + commercial name/model detection with Cloud Profile Lock).
  - Phone-free Windows pairing via WinRT Bluetooth LE (`0x0021`/`0x801B`) and AP Hotspot (`v3.5` TLS 1.2 PSK TCP `6668` + legacy UDP `6669`), plus firmware OTA check/update, Cloud Tools (Tap-to-Run scenes, Cloud-Lock LAN-only privacy, bidirectional cloud rename, offline state queue, forensic insights), and 3-tier **Cloud Pulse** (native WinHTTP Pulsar WSS, HTTP/2 SSE `Last-Event-ID`, and HTTP/2 Harmonic Burst-Decay).
- **Energy Monitor & Technical Diagnostics:**
  - Live wattage tracking (hardware `cur_power` DP or calibrated LED physics model), `24h` / `7d` / `30d` / `12m` charts, configurable currency (`$`, `R$`, `€`, `£`) and kWh tariff, 7-day Cloud history backfill (`energy --sync-cloud`), and 1-click **Copy Redacted Diagnostics** (`diag-report`).
- **Hybrid Post-Quantum-Ready Envelope Vault (`EnvelopeV1`) & Cross-OS Boundary:**
  - AES-256-GCM + per-field AAD + 256-bit DEK wrapped by Windows DPAPI (`vault1:`, auto-migrating legacy `dpapi:`) or **PBKDF2-HMAC-SHA256 (600,000 iterations)** for cross-OS encrypted backups (`export-config --encrypted` / `import-config --passphrase`).
  - Clean `src/platform/` OS boundary enabling `SmartBulbLAN-CLI` to compile and pass unit tests cleanly on **Windows, Linux, and macOS** with zero added crates.
- **Zero-File, Zero-Exception 2FA AI Consent, Safety Governor & Native MCP `stdio`:**
  - `SmartBulbLAN-CLI --schema` auto-discovery and native **MCP JSON-RPC 2.0 `stdio`** server (`mcp`, zero crates, zero open network ports).
  - 5 granular AI capability tiers (`OFF`, `AUDIT_ONLY`, `LIGHT_CONTROL`, `FULL_LAB`, `UNRESTRICTED`), 60-bit Base32 2FA codes (`XXXX-XXXX-XXXX`) kept strictly in RAM (`Zeroizing`) with **zero `.tok` files on disk**, mandatory User Responsibility acceptance, masked-by-default display (`••••-••••-••••`, auto-hidden on first AI connect with live emerald status banner & tray balloon), Windows DWM screen-capture shield (`WDA_EXCLUDEFROMCAPTURE`), physical-TTY-only CLI (`ai-auth` via `CONIN$` / `/dev/tty`), 5-attempt automatic lockout (`ERR_LOCKED_OUT`), 30-second anti-spam cooldown, client PID auditing, and permanent `ERR_HUMAN_ONLY` isolation for the 2FA dialog, OTA Firmware Update, and Cloud/BLE Unbind.
  - **Cross-Platform AI Safety Governor (`src/ai_guard.rs`):** anti-strobe & SPI NOR Flash-wear shield (`1.5 s` power / `500 ms` DP cooldowns + hourly caps + no-op dedup), LAN-first default (`allow_cloud = false` opt-in), AI Cloud quota + `60 s` heavy-discovery cooldown, global Cloud `HTTP 429`/`403` WAF/`1110`/`28841002` exponential circuit breaker (`30s -> 120s -> 300s`), safe lighting Raw DP validator (`<= 128 B`), and runaway-loop Dead-Man's Switch auto-revoke (`ERR_AI_RUNAWAY_REVOKED`).
- **Virtual Hardware Lab (`--demo`) & Automated UI Quality Assurance:**
  - Built-in local Tuya v3.5 TCP + AES-GCM bulb simulator (`SmartBulbLAN.exe --demo`) for hardware-free testing without touching real configs.
  - Automated `--ui-audit` v3 covering all 31 window states across Dark/Light & EN/PT-BR at `100%` and `150%` DPI, with in-RAM Pixel Oracle, GDI/USER handle leak verification (`delta == 0`), and Causal Flight Recorder (`src/trace.rs`).
- **Zero-Bloat Productivity Shortcuts:**
  - In-app keyboard shortcuts (`F5`, `F1`, `Ctrl+T`, `Ctrl+E`, `ESC`), opt-in Global Hotkeys (`Ctrl+Alt+L`, `Ctrl+Alt+Up/Down`, OFF by default), and opt-in Start with Windows via a standard `Startup\SmartBulb-LAN.lnk` shortcut (OFF by default, zero Registry writes).
