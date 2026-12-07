# Contributing to SmartBulb-LAN

Thank you for your interest in contributing to **SmartBulb-LAN**! Whether you are reporting a bug, adding support for a new Tuya DP profile, improving translations, or refining the Win32 GUI / cross-platform CLI, please review the guidelines below.

## Core Project Invariants

To keep SmartBulb-LAN ultra-fast (~1.8 MB native binaries), auditable, and 100% portable, every pull request must preserve these invariants:

1. **Zero Bloat / Strict Dependency Discipline:** Do not add new crates to `Cargo.toml` / `Cargo.lock` unless there is a compelling, thoroughly justified reason that cannot be solved cleanly with the existing cryptographic/Win32/POSIX primitives.
2. **100% Portable Footprint:** Zero Windows Registry writes (`REG_AUMID=0`), zero hidden files in `%LOCALAPPDATA%` or `%APPDATA%`, zero telemetry, and zero hardcoded third-party credentials, Client IDs, or Schemas.
3. **Cross-Platform Core & CLI:** Keep Windows-only FFI inside `#[cfg(windows)]` modules (`src/gui/`, `src/win32_ui.rs`, `src/win_tls.rs`, `src/platform/windows.rs`) so `SmartBulbLAN-CLI` builds and passes tests cleanly on Windows, Linux, and macOS.
4. **Zero-File, Zero-Exception AI Security:** Never write AI session tokens (`.tok`) to disk, never bypass human 2FA consent in `--demo` mode, and never allow AI tiers to access the human-only `ai_auth` authorization dialog (`ERR_HUMAN_ONLY`).
5. **Bilingual & Dual-Theme UI Parity:** Any GUI label or window change must:
   - Add translations to both `Lang::En` and `Lang::PtBr` in `src/i18n.rs`.
   - Pass `--ui-audit` with **0 issues and 0 GDI/USER handle leaks** at both `100%` and `150%` DPI.
   - Look clean in both **Dark Mode** and **Light Mode** (and in both **EN** and **PT-BR**).

## Local Development & Mandatory Verification Gate

Requires **Rust 1.88+** (`rustup.rs`). On Windows, MSVC Build Tools are required for native Win32/WinRT compilation.

```powershell
# 1. Lint (zero warnings allowed)
cargo clippy --locked --all-targets -- -D warnings

# 2. Full test suite
cargo test --locked

# 3. Release build
cargo build --locked --release

# 4. Automated GUI self-audit at 100% and 150% DPI (Windows)
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_100.json --scale=100
.\target\release\SmartBulbLAN.exe --ui-audit=ui_audit_150.json --scale=150
```

On **Linux / macOS** (CLI & core library):

```bash
cargo clippy --locked --lib --bin SmartBulbLAN-CLI -- -D warnings
cargo test --locked --lib --bin SmartBulbLAN-CLI
cargo build --locked --bin SmartBulbLAN-CLI
```

### Hardware-Free Testing (`--demo`)

You can test the full GUI end-to-end without owning a physical Tuya bulb (and without touching your real `smartbulb_config.json`):

```powershell
.\target\release\SmartBulbLAN.exe --demo
```

This launches local virtual Tuya v3.5 TCP + AES-128-GCM bulbs on `127.0.0.1` inside an isolated in-memory session.

## Privacy Reminder

Never commit or paste real LAN/WAN IP addresses, MAC addresses, Tuya Device IDs, `local_key`s, Wi-Fi SSIDs/passwords, `smartbulb_config.json`, or `smartbulb_debug.log` into commits, issues, or pull requests. Use **Copy Redacted Diagnostics** (GUI) or `SmartBulbLAN-CLI diag-report` when sharing debug info.

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
