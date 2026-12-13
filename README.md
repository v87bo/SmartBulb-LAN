# SmartBulb-LAN

> **Native Windows desktop GUI & cross-platform CLI in pure Rust** for controlling Tuya-compatible Wi-Fi & Bluetooth LE smart bulbs — **100% local LAN (low-latency, offline)**, **official BYOK Cloud OpenAPI**, **direct Windows WinRT BLE**, **EnvelopeV1 encryption**, and **Zero-File 2FA AI / MCP integration**.

[![CI](https://github.com/v87bo/SmartBulb-LAN/actions/workflows/ci.yml/badge.svg)](https://github.com/v87bo/SmartBulb-LAN/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/v87bo/SmartBulb-LAN?display_name=tag)](https://github.com/v87bo/SmartBulb-LAN/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform: Windows 10/11 | Cross-OS CLI](https://img.shields.io/badge/Platform-Windows%20GUI%20%7C%20Win%2FLinux%2FmacOS%20CLI-blue.svg)](#download-portable-windows-x64)
[![Language: Rust 1.88+](https://img.shields.io/badge/Built%20with-Rust%201.88%2B-orange.svg)](#building-from-source)
[![GitHub Sponsors](https://img.shields.io/badge/Sponsor-GitHub%20Sponsors-ea4aaa?logo=githubsponsors)](https://github.com/sponsors/v87bo)
[![Ko-fi](https://img.shields.io/badge/Support-Ko--fi-ff5e5b?logo=kofi&logoColor=white)](https://ko-fi.com/v87bo)

**[Ler em Português (PT-BR)](README.pt-BR.md)** · **[Technical Architecture](docs/ARCHITECTURE.md)** · **[Security Policy](SECURITY.md)** · **[Changelog](CHANGELOG.md)**

---

## Screenshots (Dark & Light — Native Win32 DPI-Aware UI)

<table>
  <tr>
    <td align="center"><strong>Dashboard — Dark Mode</strong><br><img src="docs/screenshots/dashboard-dark.png" alt="SmartBulb-LAN Dashboard Dark Mode" width="440"></td>
    <td align="center"><strong>Dashboard — Light Mode</strong><br><img src="docs/screenshots/dashboard-light.png" alt="SmartBulb-LAN Dashboard Light Mode" width="440"></td>
  </tr>
  <tr>
    <td align="center"><strong>Lighting Controls — Dark Mode</strong><br><img src="docs/screenshots/controls-dark.png" alt="SmartBulb-LAN Controls Dark Mode" width="440"></td>
    <td align="center"><strong>Lighting Controls — Light Mode</strong><br><img src="docs/screenshots/controls-light.png" alt="SmartBulb-LAN Controls Light Mode" width="440"></td>
  </tr>
  <tr>
    <td align="center"><strong>Energy Monitor & Diagnostics</strong><br><img src="docs/screenshots/energy-monitor-dark.png" alt="SmartBulb-LAN Energy Monitor" width="440"></td>
    <td align="center"><strong>Quick Tray Flyout & Zero-File 2FA AI Dialog</strong><br><img src="docs/screenshots/tray-flyout-dark.png" alt="SmartBulb-LAN Quick Tray Flyout" width="200"> <img src="docs/screenshots/ai-2fa-dark.png" alt="SmartBulb-LAN 2FA AI Authorization" width="235"></td>
  </tr>
</table>

> *Want to test the entire interface without owning a physical bulb? Run `SmartBulbLAN.exe --demo` to launch built-in virtual Tuya v3.5 bulbs on `127.0.0.1` with zero changes to your real configuration!*

---

## Download (Portable Windows x64)

Download the latest portable ZIP from **[GitHub Releases](https://github.com/v87bo/SmartBulb-LAN/releases)** — **no installer, zero Windows Registry writes, zero `%LOCALAPPDATA%` footprint**:

1. Download `SmartBulb-LAN-v0.1.0-Windows-x64.zip` and `SHA256SUMS.txt`.
2. *(Optional, recommended)* Verify the SHA-256 checksum in PowerShell:
   ```powershell
   Get-FileHash .\SmartBulb-LAN-v0.1.0-Windows-x64.zip -Algorithm SHA256
   Get-Content .\SHA256SUMS.txt
   ```
3. Extract anywhere (USB drive, portable folder, etc.) and run **`SmartBulbLAN.exe`** (GUI) or **`SmartBulbLAN-CLI.exe`** (CLI).

> **Note about Windows Defender SmartScreen:** Because SmartBulb-LAN is an independent, free open-source project without a paid commercial Authenticode certificate, Windows SmartScreen may show *"Windows protected your PC"* on first launch. You can verify the SHA-256 hash against the GitHub Actions build log, or click **More info → Run anyway** (or build directly from source in 1 minute with `cargo build --release`).

---

## Why SmartBulb-LAN?

Most smart bulbs force you through slow mobile apps or heavy Electron/Python runtimes. **SmartBulb-LAN** compiles into two tiny (~2.0 MB GUI / ~1.6 MB CLI), zero-runtime native executables (`SmartBulbLAN.exe` and `SmartBulbLAN-CLI.exe`) written in pure Rust with direct Win32 UI, native WinHTTP TLS 1.3/HTTP/2, Windows WinRT Bluetooth LE, and a clean cross-OS CLI (`Windows`, `Linux`, and `macOS`).

### Compatible Hardware
Works with standard **Tuya Wi-Fi + BLE RGBCW / CCT / White** smart bulbs (protocol **v3.3**, **v3.4**, and **v3.5**, DP profiles `v1` `1..7` and `v2` `20..26, 34`), including many white-label brands such as Ekaza, Positivo Casa Inteligente, Elgin, Zemismart, Geonav, Treatlife, LSC Smart Connect, Merkury, and Feit.

> *Disclaimer: SmartBulb-LAN is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Tuya Inc. or any bulb manufacturer. All trademarks belong to their respective owners.*

---

## Key Features

| Area | Highlights |
| :--- | :--- |
| **Local Wi-Fi LAN (`v3.3`–`v3.5`)** | Direct encrypted TCP `6668` client supporting **Tuya v3.3** (AES-ECB + CRC32), **v3.4** (AES-ECB + HMAC-SHA256), and **v3.5** (AES-128-GCM `0x00006699`) with auto-detection, **`TCP_NODELAY`**, persistent session pool (~70–110 ms commands, strict hardware ACK verification, automatic DHCP IP recovery, 25s idle port release), `< 50 ms` non-blocking LAN push sync, hybrid UDP `6666/6667/7000` + parallel `/24` TCP `6668` discovery, and **`Via: Auto`** (`LAN -> BLE -> Cloud QR -> Tuya Dev`). |
| **Two-Screen Dashboard, Group Control & Tray Flyout** | **Screen 1 (`My Smart Bulbs`)** organizes all bulbs with glowing ON / dim OFF icons, detected model, inline **`Rename`**, 1-click **`Turn ON / Turn OFF`**, multi-bulb checkboxes for parallel **Group Control (`Control Group (N) ->`)** with optional per-bulb `Via` overrides, and global setup actions. **Screen 2** provides distraction-free controls with Smart Brightness (adapting across White, RGB Color, and Animated Scene modes), 16 persistent custom colors, Dark & Light themes, and Per-Monitor DPI v2. Clicking **`[X]`** minimizes to the persistent **System Tray Quick Control Flyout** (`--tray`). |
| **Multi-Language (`EN` / `PT-BR`), Hotkeys & Productivity** | Zero-crate native localization (`EN` + `PT-BR`) with automatic OS language detection (`"auto"`) and instant live switching across all windows (GUI + CLI `lang`). In-app shortcuts (`F5`, `F1`, `Ctrl+T`, `Ctrl+E`, `ESC`), opt-in Global Hotkeys (`Ctrl+Alt+L`, `Ctrl+Alt+Up/Down`, OFF by default), opt-in Start with Windows via a standard `Startup\SmartBulb-LAN.lnk` shortcut (OFF by default, zero Registry writes), and 1-click **Copy Redacted Diagnostics** (`diag-report`). |
| **Energy Monitor & Cloud Tools** | Live wattage tracking (hardware `cur_power` DP or calibrated LED physics model), `24h` / `7d` / `30d` / `12m` charts, configurable currency (`$` / `R$` / `€` / `£`) and kWh tariff, 7-day Cloud history backfill (`energy --sync-cloud`), technical diagnostics, plus **Cloud Tools**: Smart Life Tap-to-Run scenes (`qr-scenes`), Cloud-Lock LAN-only privacy (`cloud-lock`), bidirectional Cloud Rename, Offline State Queue (`queue-state`), Forensic Insights (`insights`), and 3-tier **Cloud Pulse** (WinHTTP Pulsar WSS, HTTP/2 SSE, HTTP/2 Harmonic Burst-Decay). |
| **Separate Remote Transports & Phone-Free Pairing** | Independently select **`Cloud QR`** (optional BYOC Smart Life / Tuya Smart session) or **`Tuya Dev`** (official free `developer.tuya.com` OpenAPI with live **`Detect Servers`** discovery & Firmware OTA) in **`Via:`** and **`Sync:`**, locking official `DeviceProfile` specs even after clearing keys. Pair new bulbs directly from Windows (no phone app!) via **WinRT Bluetooth LE** (`0x0021`/`0x801B`) or **AP Hotspot** (v3.5 TLS 1.2 PSK TCP `6668` + legacy UDP `6669`). |
| **EnvelopeV1 Hybrid Vault & Cross-OS CLI** | Secrets sealed at rest in `smartbulb_config.json` with **AES-256-GCM + per-field AAD + 256-bit DEK** (`vault1:`, wrapped by Windows DPAPI; auto-migrating legacy `dpapi:`). Encrypted cross-OS backups (`export-config --encrypted` / `import-config --passphrase`) use **PBKDF2-HMAC-SHA256 (600,000 iterations)**. Clean `src/platform/` boundary compiles `SmartBulbLAN-CLI` natively on **Windows, Linux, and macOS**. |
| **Zero-File 2FA AI Consent, Native MCP `stdio` & `--demo` Lab** | Self-describing `SmartBulbLAN-CLI --schema` + native **MCP JSON-RPC 2.0 `stdio`** server (`mcp`, zero crates, zero network ports) with 5 granular capability tiers (`OFF` → `UNRESTRICTED`). **ZERO `.tok` files on disk**, **ZERO auth bypass in `--demo`**, mandatory human Responsibility Terms, 60-bit Base32 2FA code held strictly in RAM (`Zeroizing`), masked by default (`••••-••••-••••`), Windows DWM screen-capture shield (`WDA_EXCLUDEFROMCAPTURE`), physical-TTY-only CLI (`ai-auth`), 5-attempt auto-lockout, PID audit, and `<1 ms` `[Revoke Now]`. |

---

## Quick Start

### 1. Create a free Tuya Developer project (BYOK — 7 Data Centers + live discovery)
Create a free developer account at [developer.tuya.com](https://developer.tuya.com/) and create a Cloud Project in your region (`us`, `ue`, `eu`, `we`, `in`, `sg`, or `cn`), then enter your `Access ID` and `Access Secret` under **`Cloud / QR Setup`** and click **`Detect Servers`** (or edit **`Endpoint Host:`** directly).

### 2. Pair your bulb directly from Windows (No mobile app required!)
* **Option A — 1-Click Direct Pairing via Bluetooth LE:**
  1. Reset the bulb (power OFF/ON 3 times until it blinks rapidly).
  2. Open **`Pair / BLE`** (or **`Cloud / QR Setup` → `Pair New Bulb ->`**), enter your **2.4 GHz Wi-Fi SSID & Password**, and click **`1-Click Pair Bulb to Account (Bluetooth - No Phone!)`**.
  3. SmartBulb-LAN pairs over WinRT BLE, retrieves `Device ID` + 16-char `Local Key`, syncs `DeviceProfile`, and discovers the bulb's local LAN IP & protocol (`v3.3`/`v3.4`/`v3.5`).
* **Option B — AP Hotspot Mode (PCs without Bluetooth — v3.5 TLS 1.2 PSK TCP `6668` + Legacy UDP `6669`):**
  1. Click **`Gen AP Token`** inside **`Pair / BLE`** while online.
  2. Put the bulb in slow-blink AP mode, connect Windows Wi-Fi to `SmartLife-XXXX`, and click **`Send Wi-Fi (AP)`**.
* **Option C — Already paired with a mobile app or project:**
  Click **`Fetch Devices & Keys`** in **`Cloud / QR Setup`**, use optional **`QR Login (BYOC)`** with your own `tuya-device-sharing-sdk` Client ID & Schema, or enter `IP`, `Device ID`, and `Local Key` manually.

### 3. Control Locally (`LAN`) or Remotely (`Cloud QR` / `Tuya Dev`)
* **At home (100% offline, low-latency):** click **`Scan LAN`** and leave **`Via: LAN`** (all fields auto-save immediately).
* **Specs Sync:** **`Read State`** follows **`Via:`**, while **`Sync Specs`** follows **`Sync:`** (`Auto: Cloud QR -> Tuya Dev -> LAN -> BLE`) and locks official manufacturer specs even after **`Clear Developer Keys (Offline)`**.

---

## CLI Usage (`SmartBulbLAN-CLI`)

```powershell
# Discovery, configuration & encrypted cross-OS backups
.\SmartBulbLAN-CLI.exe scan-lan 3
.\SmartBulbLAN-CLI.exe config 192.168.1.50 <DEVICE_ID> <16_CHAR_LOCAL_KEY> auto lan
.\SmartBulbLAN-CLI.exe export-config backup_clean.json                         # Portable backup (strips cloud/Wi-Fi secrets)
.\SmartBulbLAN-CLI.exe export-config backup_vault.json --encrypted             # PBKDF2-SHA256 600k + AES-256-GCM cross-OS vault
.\SmartBulbLAN-CLI.exe import-config backup_vault.json --passphrase            # Prompts/decrypts & re-seals with Windows DPAPI

# Multi-bulb control, Smart Brightness, Color, Scenes, Timer & Raw DPs
.\SmartBulbLAN-CLI.exe bulbs                                                   # List saved bulbs (* = active)
.\SmartBulbLAN-CLI.exe bulb-add "Bedroom" 192.168.1.51 <DEV_ID> <KEY16> 3.5
.\SmartBulbLAN-CLI.exe --bulb "Bedroom" color 255 120 0 60                     # Target a specific bulb
.\SmartBulbLAN-CLI.exe --all off                                               # Turn ALL bulbs OFF in parallel
.\SmartBulbLAN-CLI.exe on
.\SmartBulbLAN-CLI.exe off
.\SmartBulbLAN-CLI.exe bright 40                                               # Adapts to White / RGB Color / Animated Scene!
.\SmartBulbLAN-CLI.exe white 80 50                                             # 80% brightness, 50% temp (4500K)
.\SmartBulbLAN-CLI.exe color 0 180 255 60                                      # Cyan RGB at 60% brightness
.\SmartBulbLAN-CLI.exe scene 5 40                                              # Scene 6 (RGB Cycle) at 40% brightness
.\SmartBulbLAN-CLI.exe timer 30                                                # Countdown off in 30 min
.\SmartBulbLAN-CLI.exe dp 34 true                                              # Raw DP ID or cloud code

# Status, Specs, Energy Monitor, Language, Hotkeys & Redacted Diagnostics
.\SmartBulbLAN-CLI.exe --json status                                           # Machine-readable JSON output
.\SmartBulbLAN-CLI.exe via lan                                                 # auto | lan | qr | dev | ble
.\SmartBulbLAN-CLI.exe sync-via auto                                           # auto | lan | qr | dev | ble
.\SmartBulbLAN-CLI.exe sync-specs
.\SmartBulbLAN-CLI.exe energy --period=7d --currency=USD --sync-cloud          # Energy report + 7d Cloud backfill
.\SmartBulbLAN-CLI.exe lang en                                                 # auto | en | pt-br
.\SmartBulbLAN-CLI.exe hotkeys off                                             # Opt-in global hotkeys: on | off
.\SmartBulbLAN-CLI.exe diag-report --save bug_report.txt                        # Save redacted bug report (RFC 3339 + Flight Recorder)

# Cloud BYOK / BYOC, Cloud Tools, Firmware OTA & Phone-Free Pairing
.\SmartBulbLAN-CLI.exe cloud-regions [id] [sec] [--save]
.\SmartBulbLAN-CLI.exe cloud-setup auto <ACCESS_ID> <ACCESS_SECRET> [UID]
.\SmartBulbLAN-CLI.exe pair-ble "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe cloud-token ap
.\SmartBulbLAN-CLI.exe provision-ap "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe firmware-check
.\SmartBulbLAN-CLI.exe firmware-update 0 --confirm
.\SmartBulbLAN-CLI.exe cloud-lock on                                           # LAN-only privacy lock
.\SmartBulbLAN-CLI.exe insights
.\SmartBulbLAN-CLI.exe cloud-clear                                             # Remove cloud keys for pure offline LAN use

# Zero-File 2FA AI Consent & Native MCP stdio Server (Windows / Linux / macOS)
.\SmartBulbLAN-CLI.exe --schema                                                # Machine-readable JSON Schema catalog
.\SmartBulbLAN-CLI.exe ai-auth --tier=light --ttl=900 --run-mcp                # Interactive human-only TTY 2FA + MCP stdio
.\SmartBulbLAN-CLI.exe gui request --tier=light --ttl=900                      # Ask running Windows GUI to open 2FA dialog
.\SmartBulbLAN-CLI.exe gui status --token XXXX-XXXX-XXXX                       # Authenticate using the human-granted RAM 2FA code
```

---

## Building from Source

Requires **Rust 1.88+** (`rustup.rs`). On Windows 10/11, install the MSVC Build Tools.

```powershell
# Windows (GUI + CLI + automated UI self-audit)
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_100.json --scale=100
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_150.json --scale=150
```

On **Linux / macOS** (cross-platform CLI & core library — LAN, AP TLS-PSK, EnvelopeV1 Vault, Energy, Home Anchor, `ai-auth`, and MCP `stdio`):

```bash
cargo clippy --locked --lib --bin SmartBulbLAN-CLI -- -D warnings
cargo test --locked --lib --bin SmartBulbLAN-CLI
cargo build --locked --release --bin SmartBulbLAN-CLI
```

---

## Privacy & Security

* **100% portable — zero telemetry, zero external relay servers, zero embedded third-party keys, zero Windows Registry writes, zero `%LOCALAPPDATA%` footprint.**
* **Hybrid `EnvelopeV1` encryption at rest (`src/vault.rs`):** All stored secrets are sealed with **AES-256-GCM + per-field AAD + 256-bit DEKs** (`vault1:`, wrapped by Windows DPAPI on desktop or **PBKDF2-HMAC-SHA256 600k** for cross-OS encrypted backups). Writes are atomic (`MoveFileExW` / POSIX `rename`), and BLE debug logging (`smartbulb_debug.log`) is strictly opt-in (`probe-ble` or `SMARTBULB_BLE_DEBUG=1`) with pairing frames redacted.
* **Hardened transport & cryptography:** WinHTTP enforces **TLS 1.3 preferred / TLS 1.2 minimum**, disables redirects, enforces strict official Tuya host allowlists, guards CRLF headers, and caps response sizes. Nonces use OS CSPRNG (`getrandom`), MAC/token checks run in constant time (`subtle`), and secrets are zeroed from RAM on drop (`zeroize`).
* **Zero-File, Zero-Exception 2FA AI Consent & Safety Governor (`src/ai_auth.rs`, `src/ai_guard.rs`, `src/gui/ai_auth_win.rs`):** AI access is **OFF by default**, writes **zero `.tok` files to disk**, applies **zero bypasses in `--demo`**, requires explicit human acceptance of Responsibility Terms, protects the Windows 2FA dialog with **`WDA_EXCLUDEFROMCAPTURE`**, auto-hides the code on first AI connection, rejects piped/non-TTY CLI invocation (`[ERR_TTY_REQUIRED]`), locks out after **5 invalid attempts (`ERR_LOCKED_OUT`)**, and keeps the 2FA dialog, **OTA Firmware Update**, and **Cloud/BLE Unbind** permanently `ERR_HUMAN_ONLY`. Every authorized AI session also runs behind the **AI Safety Governor**: LAN-only by default (`--allow-cloud` opt-in), anti-strobe/SPI Flash-wear cooldowns (`1.5 s` power, `500 ms` DP writes, no-op dedup), safe lighting Raw DP allowlist, global Cloud `HTTP 429`/`403` WAF circuit breaker (`30s -> 120s -> 300s`), and runaway-loop Dead-Man's Switch auto-revoke (`ERR_AI_RUNAWAY_REVOKED`). See [SECURITY.md](SECURITY.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### FAQ: Can I obtain the `Local Key` 100% offline (without touching Tuya Cloud even once)?

**Not on sealed stock Tuya v3.5 firmware** — and this is a cryptographic restriction inside the bulb itself, not a limitation of SmartBulb-LAN:
1. Every Tuya bulb leaves the factory with a unique secret 32-character **`authkey`** burned into flash memory (known only to that chip and Tuya's servers).
2. During first-time activation (`tuya.device.active`), modern TuyaOS 3.x / v3.5 firmware uses **TLS certificate pinning / TLS-PSK v2** derived from that secret `authkey`, and requires the activation response containing the `Local Key` to be **AES-encrypted and signed with that `authkey`**.
3. **Recommended offline workflow:** Pair **once** directly from Windows via SmartBulb-LAN (no mobile app needed) → click **`Clear Developer Keys (Offline)`** → reserve the bulb's IP in your router DHCP. As long as you do not factory-reset or unbind the bulb, the `Local Key` **never expires** and LAN control works 100% offline.

---

## Support the Project & Contact

**SmartBulb-LAN** is 100% free, open-source (MIT), and ad-free. If it helped you control your bulbs locally without bloat or cloud lock-in, optional contributions help support ongoing maintenance and hardware testing:

* **GitHub Sponsors:** [github.com/sponsors/v87bo](https://github.com/sponsors/v87bo)
* **Ko-fi:** [ko-fi.com/v87bo](https://ko-fi.com/v87bo)
* **PayPal:** `v87bo@proton.me`
* **Pix (Brazil):** `v87bo@proton.me`
* **Contact Email:** `v87bo@proton.me` *(for security vulnerabilities, please use [GitHub Security Advisories](https://github.com/v87bo/SmartBulb-LAN/security/advisories/new) or email directly)*

---

## Credits & Acknowledgments

* **Author & Maintainer:** [Jaefferson Queiroz (`@v87bo`)](https://github.com/v87bo) — project conception, product direction, hardware testing, and maintenance.
* **AI-Assisted Development:** Built with the assistance of **[Antigravity](https://deepmind.google/)** (Google DeepMind) — Rust architecture, protocol implementation & debugging, Win32 GUI/CLI engineering, and automated verification.
* **Open-Source Rust Ecosystem (MIT / Apache-2.0 / BSD-3-Clause — full inventory & texts in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)):**
  * [RustCrypto](https://github.com/RustCrypto) (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`), [`magic-akari/ecb`](https://github.com/magic-akari/ecb), [`rust-random`](https://github.com/rust-random) (`getrandom`, `rand_core`), [`dalek-cryptography/subtle`](https://github.com/dalek-cryptography/subtle), [Microsoft `windows-rs`](https://github.com/microsoft/windows-rs), [`serde`](https://github.com/serde-rs/serde) & [`serde_json`](https://github.com/serde-rs/json), [`crc32fast`](https://github.com/srijs/rust-crc32fast), and [`qrcode-rust`](https://github.com/kennytm/qrcode-rust).
* **Protocol Specifications & Open-Source Community:**
  * [TuyaOpen / `tuya-ble-sdk`](https://github.com/tuya/tuya-ble-sdk) & [`tuya-device-sharing-sdk`](https://github.com/tuya/tuya-device-sharing-sdk), [TinyTuya](https://github.com/jasonacox/tinytuya), [TuyaAPI](https://github.com/codetheweb/tuyapi), [Home Assistant](https://www.home-assistant.io/) / [LocalTuya](https://github.com/rospogrigio/localtuya), and **IETF RFC 4279 & RFC 5246** (TLS 1.2 PSK).

## Disclaimer & Limitation of Liability

* **"AS IS" Software (MIT License):** SmartBulb-LAN is provided **"AS IS"**, without warranty of any kind, express or implied. In no event shall the author or contributors be liable for any claim, damages, or other liability arising from the use of this software (see [LICENSE](LICENSE)).
* **Hardware, Firmware OTA & Raw DPs:** You use SmartBulb-LAN entirely at your own risk. The author is not responsible for hardware damage, bricked devices (e.g., interrupted OTA firmware updates), electrical issues, unbinding, or unintended behavior from custom Raw DP commands.
* **Third-Party Accounts & Trademarks:** SmartBulb-LAN is an independent open-source project not affiliated with, endorsed by, or sponsored by Tuya Inc. or any bulb manufacturer. You supply your own credentials (BYOK/BYOC) and are solely responsible for complying with third-party Terms of Service, API quotas, and policies.
* **Energy Monitor Estimates:** Calibrated wattage and cost projections are informational estimates only and do not replace certified power meters or utility billing.
* **Optional AI / MCP Automation:** Local AI/MCP access is OFF by default and strictly opt-in; every action executed under an approved 2FA session is the sole responsibility of the user.

## License

Copyright (c) 2026 **Jaefferson Queiroz**. Licensed under the [MIT License](LICENSE). All Rust dependencies are permissively licensed — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete dependency inventory, copyright notices, and redistributed license texts.
