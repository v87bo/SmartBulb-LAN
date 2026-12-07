## Summary

- What does this PR change and why?
- Related issue(s): `#...`

## Verification Checklist

- [ ] `cargo clippy --locked --all-targets -- -D warnings` passes with 0 warnings (or `--lib --bin SmartBulbLAN-CLI` on Unix).
- [ ] `cargo test --locked` passes 100%.
- [ ] If GUI changed: `SmartBulbLAN.exe --ui-audit` passes with **0 issues** and **0 GDI/USER handle leaks** at both `100%` and `150%` DPI.
- [ ] If GUI changed: visually checked in **Dark Mode & Light Mode** and in **EN & PT-BR**.
- [ ] Preserves portability & security invariants (`0` Registry writes, `0` `%LOCALAPPDATA%` footprint, `0` `.tok` files, `0` hardcoded secrets/keys, `Cargo.lock` unchanged unless justified).
- [ ] Confirmed zero private IPs, MACs, Device IDs, Local Keys, Wi-Fi credentials, or Cloud tokens appear in code, tests, screenshots, or PR text.
