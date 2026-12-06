# SmartBulb-LAN

> **Native Windows desktop GUI & CLI in Rust** for controlling Tuya-compatible Wi-Fi & Bluetooth LE smart bulbs — **100% local LAN (low-latency, offline)**, **official BYOK Cloud OpenAPI**, and **direct Windows WinRT BLE**.

[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform: Windows 10/11](https://img.shields.io/badge/Platform-Windows%2010%2F11-blue.svg)](#building-from-source)
[![Language: Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](#building-from-source)

**[Ler em Português (PT-BR)](README.pt-BR.md)**

---

## Why SmartBulb-LAN?

Most smart bulbs force you through slow mobile apps or heavy Electron/Python runtimes. **SmartBulb-LAN** compiles into two tiny, zero-runtime native Windows executables (`SmartBulbLAN.exe` and `SmartBulbLAN-CLI.exe`) written in pure Rust with direct Win32 UI, WinHTTP HTTPS, and Windows WinRT Bluetooth LE APIs.

### Compatible Hardware
Works with standard **Tuya Wi-Fi + BLE RGBCW / CCT / White** smart bulbs (protocol **v3.3**, **v3.4**, and **v3.5**, DP profiles `v1` `1..7` and `v2` `20..26, 34`), including many white-label brands such as Ekaza, Positivo Casa Inteligente, Elgin, Zemismart, Geonav, Treatlife, LSC Smart Connect, Merkury, and Feit.

> *Disclaimer: SmartBulb-LAN is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Tuya Inc. or any bulb manufacturer. All trademarks belong to their respective owners.*

---

## Key Features

| Area | Highlights |
| :--- | :--- |
| **Local Wi-Fi LAN (low-latency)** | Direct encrypted TCP `6668` client supporting **Tuya v3.3** (AES-ECB + CRC32), **v3.4** (AES-ECB + HMAC-SHA256 + session negotiation), and **v3.5** (AES-128-GCM `0x00006699` + session negotiation) with auto-detection, **`TCP_NODELAY`**, a **smart persistent session pool** (reuses the negotiated session for ~70–110 ms responses, strictly requires real hardware ACK/status confirmation before updating UI power state, auto-reconnects on timeout/drop, **auto-recovers DHCP IP changes**, and cleanly releases port `6668` after 25s idle), plus **`Via: Auto`** (`LAN -> BLE -> Cloud QR -> Tuya Dev`). Smart LAN discovery combines UDP `6666/6667/7000` broadcast listening with a 64-worker parallel TCP `6668` `/24` sweep fallback. |
| **Separate Remote Transports (`Cloud QR` vs `Tuya Dev`)** | Choose **`Cloud QR`** (optional BYOC Smart Life / Tuya Smart session via MIT-licensed `tuya-device-sharing-sdk`, with optional target `Device ID` selector and automatic 30-min token keep-alive) or **`Tuya Dev`** (official free `developer.tuya.com` OpenAPI, HMAC-SHA256 via native WinHTTP, with live **`Detect Servers`** discovery & editable **`Endpoint Host:`** allowlisted strictly to official Tuya OpenAPI domains) **independently** in both **`Via:`** and **`Sync:`**. **Zero hardcoded third-party keys, Client IDs, or Schemas** — all credentials stay strictly local in `smartbulb_config.json`. |
| **Dynamic `DeviceProfile` Sync, Name/Model Auto-Detection & Cloud Lock** | Dedicated **`Read State`** (follows **`Via:`**, Auto: `LAN -> BLE -> Cloud QR -> Tuya Dev`) and **`Sync Specs`** (follows **`Sync:`**, Auto: **`Cloud QR -> Tuya Dev -> LAN -> BLE`**) buttons — plus **total auto-save** on every field, dropdown, and subwindow close (no manual Save button needed). Keep daily control & state reads on **`LAN`** while syncing official manufacturer specifications (`DP IDs`, `min/max` scales, RGB/CCT/Scene/Timer capabilities) and **auto-detecting bulb Name & Model** (commercial `product_name`, `model`, and friendly name from **`Cloud QR`** / **`Tuya Dev`**, plus offline `productKey` / protocol hints from **`LAN`** / **`BLE`** — shown cleanly in the header, logs, and CLI without ever overwriting custom names or locked Cloud models!). Once synced from Cloud, the exact schema **stays locked even after `Clear Developer Keys (Offline)` / `Sign Out QR Session`** (and automatically resets if you switch to a different `Device ID`). |
| **Firmware OTA & Specs Refresh** | Inside **`Cloud / QR Setup`** (or CLI), check & refresh official bulb specifications (**`Refresh Bulb Specs`** / `profile-refresh`), inspect firmware versions (**`Check Firmware`** / `firmware-check`), and start confirmed OTA firmware updates via official Tuya OpenAPI v2.0 (**`Update Firmware`** / `firmware-update [channel] --confirm`, always gated by a power-loss warning confirmation). |
| **Two-Screen Multi-Bulb Dashboard & Selected Group Control** | **Screen 1 (`My Smart Bulbs`)** keeps all global setup & organization in one place (`Refresh All`, `Scan LAN`, `Cloud / QR Setup`, `Pair / BLE`, `+ Add Bulb`, `Export/Import Config`, `About`) and lists every bulb in crisp rows with **glowing ON / dim OFF lightbulb icons**, detected model & live status, inline **`Rename`** (`ENTER` saves, `ESC` cancels), a **1-click `Turn ON / Turn OFF` quick button**, **`[ ]` checkboxes** for Group Control or **`Remove Sel`** (with single `Select All / Deselect All` toggle), and **`Controls >`** (or double-click) to open any bulb. **Screen 2 (`Clean Lighting Controls`)** removes all global setup clutter and focuses purely on controlling either **one bulb** OR **any 2+ checked bulbs simultaneously in parallel** (`Control Group (N) ->`) using per-device LAN sessions and each bulb's own `DeviceProfile`! Click **`<- Bulbs`** anytime to return to Screen 1. System Tray adds a **`Bulbs`** switcher submenu + **`All Bulbs: Turn ON/OFF`**; CLI supports **`bulbs`**, **`bulb-use`**, **`bulb-add`**, **`bulb-rename`**, **`bulb-remove`**, **`--bulb <name|id|idx|ip>`**, and **`--all`**. |
| **Smart Brightness & Native Win32 UI** | Dark-mode DPI-aware native Win32 UI (`msctls_trackbar32` sliders, **16 persistent custom colors** saved in `smartbulb_config.json`, and zero-beep `ENTER` key support). Smart Brightness respects the active mode: adjusts RGB HSV `V` in **Color** mode, scales every unit in **Scene** mode (keeping animated RGB scenes running without kicking out to static white), and adjusts white brightness in **White** mode. |
| **Bluetooth LE GATT (WinRT)** | Built-in BLE scanner, deep GATT diagnostics (`0x1910` / `0x2B11` / `0x2B10`), encrypted Tuya BLE v3/v4 DP read (`0x0003` + `0x8001`/`0x8006` TLV decoder) & write (`0x0002`/`0x0027`), and Wi-Fi provisioning (`0x0021` v3.3 / `0x801B` v3.7+ + AP hotspot v3.5 TLS 1.2 PSK TCP `6668` + legacy UDP `6669`). |

---

## Quick Start

### 1. Create a free Tuya Developer project (BYOK — 7 Data Centers + live discovery)
Create a free developer account at [developer.tuya.com](https://developer.tuya.com/) and create a Cloud Project in your region (`us` Western America, `ue` Eastern America, `eu` Central Europe, `we` Western Europe, `in` India, `sg` Singapore, or `cn` China), then enter your `Access ID` and `Access Secret` under **`Cloud / QR Setup`** and click **`Detect Servers`** (or choose your region / edit **`Endpoint Host:`** directly).

### 2. Pair your bulb directly from Windows (NO Android/iOS app needed!)
* **Option A — 1-Click Direct Pairing via Bluetooth LE (No Phone!):**
  1. Reset the bulb (turn off/on 3 times until it blinks rapidly).
  2. In **`Cloud / QR Setup`**, enter your keys and click **`Pair New Bulb ->`** (or open **`Pair / BLE`**).
  3. At the top (**Step 1**), enter your **2.4 GHz Wi-Fi SSID & Password** and click **`1-Click Pair Bulb to Account (Bluetooth - No Phone!)`**.
  4. SmartBulb-LAN detects the blinking bulb over WinRT BLE, creates a Cloud Asset, generates an official BLE pairing token (`POST /v1.0/iot-03/device-registration/token` with `extension.uuid`), sends Wi-Fi + Token (`0x0021`/`0x801B`), polls Tuya Cloud for the new `Device ID` + `Local Key`, syncs `DeviceProfile`, and auto-discovers its local LAN IP & protocol (`v3.3`/`v3.4`/`v3.5`)!
* **Option B — AP Hotspot Mode (PCs without Bluetooth — v3.5 TLS 1.2 PSK TCP `6668` + Legacy UDP `6669`):**
  1. While online, click **`Gen AP Token`** inside **`Pair / BLE`** (valid 5 min; on dual-NIC Ethernet+Wi-Fi PCs, **`Send Wi-Fi (AP)`** can also auto-generate it).
  2. Put the bulb in **slow-blink AP mode** (if fast-blinking, power-cycle OFF/ON 3 times again until it blinks slowly), connect Windows Wi-Fi to `SmartLife-XXXX`, and click **`Send Wi-Fi (AP)`**.
  3. If your PC also has Ethernet, `Send Wi-Fi (AP)` automatically waits for Cloud registration and fills `Device ID`, 16-char `Local Key`, `DeviceProfile`, and local `LAN IP`. On Wi-Fi-only PCs, reconnect to your home Wi-Fi and click **`Fetch Devices & Keys`** in **`Cloud / QR Setup`** in ~15s.
* **Option C — Already paired with a mobile app or project:**
  Click **`Fetch Devices & Keys`** inside **`Cloud / QR Setup`** (automatically fetches `Device ID`, `Local Key`, `DeviceProfile`, and local `LAN IP`), use the optional **`QR Login (BYOC)`** window if you have your own `tuya-device-sharing-sdk` `Client ID` & `Schema` (plus optional target `Device ID`), or enter `IP`, `Device ID`, and `Local Key` manually.

### 3. Control Locally (`LAN`) or Remotely (`Cloud QR` / `Tuya Dev`)
* **At home (100% offline, low-latency):** click **`Scan LAN`** and set **`Via: LAN`** (all fields, selectors & subwindows auto-save immediately on finish/close — no Save button needed!).
* **Independent Specs Sync (`Sync Specs` + `Sync:`):** **`Read State`** reads live bulb state (ON/OFF, brightness, color, timer) via **`Via:`** (`Auto: LAN -> BLE -> Cloud QR -> Tuya Dev`), while **`Sync Specs`** synchronizes bulb capabilities/DP ranges via **`Sync:`** (`Auto: Cloud QR -> Tuya Dev -> LAN -> BLE` so any bulb model gets the richest official manufacturer schema first!).
* **Away from home / behind a VPN:** switch **`Via:`** to **`Cloud QR`** (your BYOC Smart Life / Tuya Smart QR session) or **`Tuya Dev`** (your official `developer.tuya.com` OpenAPI project) independently!

---

## CLI Usage (`SmartBulbLAN-CLI.exe`)

```powershell
# Discover bulbs on local Wi-Fi (UDP + TCP 6668 sweep)
.\SmartBulbLAN-CLI.exe scan-lan 3

# Configure manually, or export/import portable JSON backups
.\SmartBulbLAN-CLI.exe config 192.168.1.50 <DEVICE_ID> <16_CHAR_LOCAL_KEY> auto lan
.\SmartBulbLAN-CLI.exe export-config smartbulb_backup.json                   # Portable backup (no passwords/tokens)
.\SmartBulbLAN-CLI.exe export-config smartbulb_full.json --include-secrets   # Full migration backup (keep private!)
.\SmartBulbLAN-CLI.exe import-config smartbulb_backup.json                   # Imports & protects secrets via DPAPI

# Set default Control & Read State transport (Via) and Specs Sync transport (Sync) independently
.\SmartBulbLAN-CLI.exe via lan                  # auto | lan | qr | dev | ble
.\SmartBulbLAN-CLI.exe sync-via auto            # auto | lan | qr | dev | ble

# Read live bulb state & active config (pass --json for machine-readable output)
.\SmartBulbLAN-CLI.exe status
.\SmartBulbLAN-CLI.exe --json status
.\SmartBulbLAN-CLI.exe config-show
.\SmartBulbLAN-CLI.exe --qr status              # Read state via BYOC Cloud QR session
.\SmartBulbLAN-CLI.exe --dev status             # Read state via official Tuya Developer OpenAPI
.\SmartBulbLAN-CLI.exe --ble status
.\SmartBulbLAN-CLI.exe profile
.\SmartBulbLAN-CLI.exe sync-specs               # Sync bulb specs/profile using Sync (Auto: Cloud QR -> Tuya Dev -> LAN -> BLE)

# Firmware OTA check & confirmed upgrade (Tuya OpenAPI v2.0 BYOK)
.\SmartBulbLAN-CLI.exe firmware-check
.\SmartBulbLAN-CLI.exe firmware-update           # Preview available update + warning
.\SmartBulbLAN-CLI.exe firmware-update 0 --confirm

# Multi-bulb management & parallel group control
.\SmartBulbLAN-CLI.exe bulbs                                                 # List all saved bulbs (* = active)
.\SmartBulbLAN-CLI.exe bulb-add "Bedroom" 192.168.1.51 <DEV_ID> <KEY16> 3.5  # Add/update bulb & make active
.\SmartBulbLAN-CLI.exe bulb-use "Bedroom"                                    # Switch active bulb
.\SmartBulbLAN-CLI.exe --bulb "Bedroom" color 255 120 0 60                   # Target a specific bulb without switching active
.\SmartBulbLAN-CLI.exe --all off                                             # Turn ALL configured bulbs OFF in parallel!

# Power, Smart Brightness, White, RGB Color, Scaled Scenes, Timer & Raw DPs
.\SmartBulbLAN-CLI.exe on
.\SmartBulbLAN-CLI.exe off
.\SmartBulbLAN-CLI.exe bright 40                # Smart Brightness (preserves White / RGB Color / Scene mode!)
.\SmartBulbLAN-CLI.exe white 80 50              # 80% brightness, 50% temp (4500K)
.\SmartBulbLAN-CLI.exe color 0 180 255 60       # Cyan RGB at 60% brightness
.\SmartBulbLAN-CLI.exe scene 5 40               # Scene 6 (RGB Cycle) at 40% brightness
.\SmartBulbLAN-CLI.exe timer 30                 # Turn off in 30 minutes
.\SmartBulbLAN-CLI.exe dp 34 true               # Send any custom DP ID or cloud code

# Official BYOK Tuya Developer OpenAPI, BLE Diagnostics & Phone-Free Pairing
.\SmartBulbLAN-CLI.exe cloud-regions [id] [sec] [--save] # Fetch live subdomains from developer.tuya.com & detect active project server(s)
.\SmartBulbLAN-CLI.exe cloud-setup auto <ACCESS_ID> <ACCESS_SECRET> [UID] # Or pass us|ue|eu|we|in|sg|cn or custom openapi host
.\SmartBulbLAN-CLI.exe scan-ble 5
.\SmartBulbLAN-CLI.exe probe-ble [MAC]
.\SmartBulbLAN-CLI.exe pair-ble "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe cloud-token ap           # Mint & save AP pairing token before switching Wi-Fi to SmartLife-XXXX
.\SmartBulbLAN-CLI.exe provision-ap "<WIFI_24GHZ_SSID>" "<WIFI_PASSWORD>"
.\SmartBulbLAN-CLI.exe cloud-devices [--reveal-keys] [--select <DEVICE_ID>]
.\SmartBulbLAN-CLI.exe --dev on

# Optional: Real-time GUI automation bridge (opt-in --agent-bridge, local owner-only Named Pipe)
.\SmartBulbLAN-CLI.exe gui launch
.\SmartBulbLAN-CLI.exe gui look main capture.png
.\SmartBulbLAN-CLI.exe gui click "TURN ON"

# Optional: BYOC QR Login (bring your own tuya-device-sharing-sdk Client ID & Schema — zero keys bundled)
.\SmartBulbLAN-CLI.exe qr-login <YOUR_CLIENT_ID> <YOUR_SCHEMA> <USER_CODE> smartlife [TARGET_DEVICE_ID]
.\SmartBulbLAN-CLI.exe qr-devices [TARGET_DEVICE_ID]
.\SmartBulbLAN-CLI.exe qr-refresh [--if-needed] # Rotate QR tokens to keep the rolling session alive
.\SmartBulbLAN-CLI.exe --qr on
.\SmartBulbLAN-CLI.exe qr-logout

# Optional: remove Tuya Developer keys after pairing for 100% offline LAN-only operation
.\SmartBulbLAN-CLI.exe cloud-clear

# Optional: unbind bulb from Tuya Developer Cloud (or directly over Bluetooth LE)
.\SmartBulbLAN-CLI.exe unbind --confirm
.\SmartBulbLAN-CLI.exe --ble unbind --confirm
```

---

## Building from Source

Requires **Windows 10/11** and the **Rust stable toolchain** (`rustup.rs` + MSVC Build Tools).

```powershell
cargo test
cargo build --release
```

Compiled binaries will be placed in:
* `target\release\SmartBulbLAN.exe` (100% portable Native Win32 GUI — zero Registry writes, zero `%LOCALAPPDATA%` footprint — with Per-Monitor DPI v2, single-instance focus, and System Tray quick controls with dynamic ON/OFF icons and 48×48 balloon icon; clicking **`[X]`** automatically hides to the System Tray — right-click the tray lightbulb → **`Exit SmartBulb-LAN`** to close permanently, or launch `SmartBulbLAN.exe --tray`; also supports `SmartBulbLAN.exe --ui-audit [report.json]` with GDI `DT_CALCRECT` text-overflow checks, WCAG contrast checks, 2D ASCII wireframes, and 12 interactive tests)
* `target\release\SmartBulbLAN-CLI.exe` (Command-Line Interface)

---

## Privacy & Security

* **100% portable — no telemetry, no external relay servers, no embedded third-party keys, zero Windows Registry writes.**
* **Windows DPAPI encryption at rest, portable Export/Import & atomic saves:** sensitive credentials (`local_key`, `cloud_access_secret`, `wifi_password`, `wifi_token`, `qr_access_token`, `qr_refresh_token`) are transparently encrypted at rest in `smartbulb_config.json` using native Windows DPAPI (`CryptProtectData`, CurrentUser scope, fail-closed) while keeping `ip`, `device_id`, `DeviceProfile`, and `custom_colors` readable. Use **`Export Config` / `Import Config`** (GUI or CLI `export-config` / `import-config`) to create clean portable backups (without passwords/tokens by default, keeping `local_key` portable for migration, or optional full migration backups that automatically re-encrypt under Windows DPAPI on import). Config writes are atomic (`MoveFileExW` write-through with serialized per-save temp files), and optional diagnostics (`smartbulb_debug.log`, excluded by `.gitignore`) auto-rotate at 1 MiB.
* **Hardened transport & cryptography:** WinHTTP Cloud HTTPS enforces **TLS 1.3 preferred / TLS 1.2 minimum** (blocking SSLv3/TLS 1.0/1.1, redirects disabled, strict trusted-host allowlists) with explicit timeouts, CRLF header guards, and a 4 MiB response cap. *(AP Wi-Fi provisioning in `src/tls_psk.rs` uses constant-time MAC-then-Pad CBC / GCM TLS 1.2 PSK for hardware compatibility with TuyaOS `mbedTLS` bulbs.)* All AES-GCM/BLE/handshake nonces use the OS CSPRNG (`getrandom` / `BCryptGenRandom`), MAC checks run in constant time (`subtle`), and ephemeral/session keys & secrets are wiped from RAM on drop (`zeroize`). The optional `--agent-bridge` Named Pipe enforces an Owner+SYSTEM-only Windows DACL (`D:(A;;GA;;;OW)(A;;GA;;;SY)`).
* After pairing once, you can click **`Clear Developer Keys (Offline)`** (or run `SmartBulbLAN-CLI.exe cloud-clear`) to wipe your Tuya Cloud `Access ID` / `Access Secret` while keeping your bulb's `IP`, `Device ID`, `Local Key`, `DeviceProfile`, and 16 custom colors for pure offline LAN control.

### FAQ: Can I obtain the `Local Key` 100% offline (without touching Tuya Cloud even once)?

**Not on sealed stock Tuya v3.5 firmware** — and this is a cryptographic restriction inside the bulb itself, not a limitation of SmartBulb-LAN:
1. Every Tuya bulb leaves the factory with a unique secret 32-character **`authkey`** burned into flash memory (known only to that chip and Tuya's servers).
2. During first-time activation (`tuya.device.active`), modern TuyaOS 3.x / v3.5 firmware uses **TLS certificate pinning / TLS-PSK v2** derived from that secret `authkey`, and requires the activation response containing the `Local Key` to be **AES-encrypted and signed with that `authkey`**. A generic local fake server cannot forge that handshake or response without knowing the bulb's factory `authkey`.
3. **Recommended offline workflow:** Pair **once** directly from Windows via SmartBulb-LAN (no mobile app needed) → click **`Clear Developer Keys (Offline)`** → reserve the bulb's IP in your router DHCP. As long as you do not factory-reset or unbind the bulb, the `Local Key` **never expires** and LAN control works 100% offline. *(You can also test blocking WAN/internet access for the bulb's IP on your router; note that some Tuya firmwares periodically reconnect Wi-Fi if MQTT is blocked, so verify stability on your specific firmware.)*

## Credits & Acknowledgments

* **Author & Maintainer:** [Jaefferson](https://github.com/Jaefferson) — project conception, product direction, hardware testing, and maintenance.
* **AI-Assisted Development:** Built with the assistance of **[Antigravity](https://deepmind.google/)** (Google DeepMind) — Rust architecture, protocol implementation & debugging, Win32 GUI/CLI engineering, and automated verification.
* **Open-Source Rust Ecosystem (MIT / Apache-2.0 / BSD-3-Clause — full inventory & texts in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)):**
  * [RustCrypto](https://github.com/RustCrypto) (`aes`, `aes-gcm`, `cbc`, `md-5`, `sha2`, `hmac`, `p256`, `zeroize`) — pure-Rust cryptographic primitives, P-256 ECDH, and secure key zeroization.
  * [`ecb`](https://github.com/magic-akari/ecb) (`magic-akari/ecb`, MIT) — AES-ECB block cipher mode for Tuya LAN v3.3/v3.4.
  * [`rust-random`](https://github.com/rust-random) (`getrandom`, `rand_core`) — OS CSPRNG bindings for cryptographic nonces and ephemeral keys.
  * [`dalek-cryptography/subtle`](https://github.com/dalek-cryptography/subtle) (`subtle`, `BSD-3-Clause`) — constant-time cryptographic equality checks.
  * [Microsoft `windows-rs`](https://github.com/microsoft/windows-rs) (`windows`) — WinRT Bluetooth LE bindings.
  * [`serde`](https://github.com/serde-rs/serde) & [`serde_json`](https://github.com/serde-rs/json) — configuration and DP serialization.
  * [`crc32fast`](https://github.com/srijs/rust-crc32fast) — fast CRC32 framing for Tuya v3.3.
  * [`qrcode`](https://github.com/kennytm/qrcode-rust) — lightweight QR matrix generation.
* **Protocol Specifications & Open-Source Community:**
  * [TuyaOpen / `tuya-ble-sdk`](https://github.com/tuya/tuya-ble-sdk) & [`tuya-device-sharing-sdk`](https://github.com/tuya/tuya-device-sharing-sdk) — public Bluetooth LE and MIT-licensed device-sharing protocol documentation.
  * [TinyTuya](https://github.com/jasonacox/tinytuya) (`jasonacox/tinytuya`), [TuyaAPI](https://github.com/codetheweb/tuyapi), and the [Home Assistant](https://www.home-assistant.io/) / [LocalTuya](https://github.com/rospogrigio/localtuya) community — invaluable public documentation and community research on Tuya LAN protocols v3.3/v3.4/v3.5 and DP schemas.
  * **IETF RFC 4279 & RFC 5246** — TLS 1.2 Pre-Shared Key (TLS-PSK) specification implemented in `src/tls_psk.rs`.

## Support / Donate (Optional)

SmartBulb-LAN is **100% free and open-source** under the MIT License — zero ads, zero telemetry, zero paywalls. If it saves you time or keeps your smart lights fast and local, you can support ongoing maintenance by starring the repository or via [GitHub Sponsors](https://github.com/sponsors/Jaefferson) (also accessible from **`About & Support`** in the GUI or tray menu).

## License

Copyright (c) 2026 **Jaefferson**. Licensed under the [MIT License](LICENSE). All Rust dependencies are permissively licensed (`MIT`, `Apache-2.0`, `BSD-3-Clause`, `Unlicense`, and `Unicode-3.0` for compile-time proc-macros) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete dependency inventory, copyright notices, and redistributed license texts.
