//! Zero-bloat Windows desktop power features (`R2`, `R3`, `R5`):
//! - In-app keyboard shortcuts (`F5` Refresh, `F1` Guide, `Ctrl+T` Theme, `Ctrl+E` Energy)
//! - Opt-in global Win32 `RegisterHotKey` (`Ctrl+Alt+L` power toggle, `Ctrl+Alt+Up/Down` brightness; default OFF)
//! - Opt-in Start with Windows via standard `%APPDATA%\...\Startup\SmartBulb-LAN.lnk` (`--tray`, default OFF, zero Registry writes!)
//! - 1-click Copy Redacted Diagnostics (masks IPs, MACs, Device IDs, Local Keys, WAN IPs & tokens)

use super::*;
use std::path::PathBuf;

pub(super) const WM_HOTKEY: UINT = 0x0312;
pub(super) const ID_TIMER_HOTKEY_RAMP: usize = 2;
const MOD_ALT: UINT = 0x0001;
const MOD_CONTROL: UINT = 0x0002;
const MOD_NOREPEAT: UINT = 0x4000;

const HOTKEY_ID_TOGGLE_POWER: i32 = 0x5342;
const HOTKEY_ID_BRIGHT_UP: i32 = 0x5343;
const HOTKEY_ID_BRIGHT_DOWN: i32 = 0x5344;

const RAMP_INITIAL_DELAY_MS: UINT = 350;
const RAMP_INTERVAL_LOCAL_MS: UINT = 260;
const RAMP_INTERVAL_CLOUD_MS: UINT = 600;
const TAP_STEP_PCT: u32 = 15;
const RAMP_STEP_LOCAL_PCT: u32 = 10;
const RAMP_STEP_CLOUD_PCT: u32 = 15;

const VK_F1: usize = 0x70;
const VK_F5: usize = 0x74;
const VK_CONTROL_I32: i32 = 0x11;
const VK_ALT_I32: i32 = 0x12;
const VK_UP: UINT = 0x26;
const VK_DOWN: UINT = 0x28;
const VK_E: usize = 0x45;
const VK_T: usize = 0x54;
const VK_L: UINT = 0x4C;

#[link(name = "user32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn RegisterHotKey(hWnd: HWND, id: i32, fsModifiers: UINT, vk: UINT) -> BOOL;
    fn UnregisterHotKey(hWnd: HWND, id: i32) -> BOOL;
    fn GetKeyState(nVirtKey: i32) -> i16;
    fn GetAsyncKeyState(vKey: i32) -> i16;
}

static G_HOTKEYS_REGISTERED: AtomicBool = AtomicBool::new(false);
static G_RAMP_DIR: std::sync::atomic::AtomicI8 = std::sync::atomic::AtomicI8::new(0);
static G_RAMP_PHASE_INITIAL: AtomicBool = AtomicBool::new(false);

/// Computes the next brightness percentage (`1..=100`) for a hotkey step, returning `None`
/// once the floor (`1%`) or ceiling (`100%`) is already reached (prevents redundant hardware writes).
pub(super) fn compute_hotkey_brightness_step(cur_br: u32, dir: i8, step: u32) -> Option<u32> {
    let clamped = cur_br.clamp(1, 100);
    let next = if dir > 0 {
        clamped.saturating_add(step).min(100)
    } else if dir < 0 {
        clamped.saturating_sub(step).max(1)
    } else {
        return None;
    };
    if next == clamped { None } else { Some(next) }
}

/// Picks transport-aware hold-to-ramp cadence (`(interval_ms, step_pct)`):
/// smooth fast steps on local LAN/BLE (`260ms`, `±10%`), conservative pacing on Cloud (`600ms`, `±15%`)
/// to protect Tuya Cloud quotas & WAF/429 limits.
pub(super) fn hotkey_ramp_cadence_for_transport(transport: &str, has_lan_ip: bool) -> (UINT, u32) {
    let local = matches!(transport, "lan" | "ble") || (transport == "auto" && has_lan_ip);
    if local {
        (RAMP_INTERVAL_LOCAL_MS, RAMP_STEP_LOCAL_PCT)
    } else {
        (RAMP_INTERVAL_CLOUD_MS, RAMP_STEP_CLOUD_PCT)
    }
}

/// Immediately stops any active hold-to-ramp brightness timer (zero idle CPU, zero post-release overshoot).
pub(super) unsafe fn stop_hotkey_ramp(main_hwnd: HWND) {
    let was = G_RAMP_DIR.swap(0, Ordering::AcqRel);
    G_RAMP_PHASE_INITIAL.store(false, Ordering::Release);
    if was != 0 && !main_hwnd.is_null() && IsWindow(main_hwnd) != 0 {
        let _ = KillTimer(main_hwnd, ID_TIMER_HOTKEY_RAMP);
    }
}

/// Registers or unregisters the opt-in global hotkeys (`Ctrl+Alt+L`, `Ctrl+Alt+Up`, `Ctrl+Alt+Down`).
/// Skipped in `--ui-audit` and `--demo` sandboxes so tests never collide with system hotkeys.
pub(super) unsafe fn sync_global_hotkeys(main_hwnd: HWND, enable: bool) -> bool {
    if main_hwnd.is_null() || G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) {
        return false;
    }
    if !enable {
        unregister_global_hotkeys(main_hwnd);
        return true;
    }
    if G_HOTKEYS_REGISTERED.load(Ordering::Acquire) {
        return true;
    }
    let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
    let ok1 = RegisterHotKey(main_hwnd, HOTKEY_ID_TOGGLE_POWER, mods, VK_L) != 0;
    let ok2 = RegisterHotKey(main_hwnd, HOTKEY_ID_BRIGHT_UP, mods, VK_UP) != 0;
    let ok3 = RegisterHotKey(main_hwnd, HOTKEY_ID_BRIGHT_DOWN, mods, VK_DOWN) != 0;
    if ok1 || ok2 || ok3 {
        G_HOTKEYS_REGISTERED.store(true, Ordering::Release);
        true
    } else {
        false
    }
}

pub(super) unsafe fn unregister_global_hotkeys(main_hwnd: HWND) {
    stop_hotkey_ramp(main_hwnd);
    if !G_HOTKEYS_REGISTERED.swap(false, Ordering::AcqRel) || main_hwnd.is_null() {
        return;
    }
    let _ = UnregisterHotKey(main_hwnd, HOTKEY_ID_TOGGLE_POWER);
    let _ = UnregisterHotKey(main_hwnd, HOTKEY_ID_BRIGHT_UP);
    let _ = UnregisterHotKey(main_hwnd, HOTKEY_ID_BRIGHT_DOWN);
}

/// Handles `WM_HOTKEY` dispatched to the main window (works even when hidden in Tray or inside games).
/// - `Ctrl+Alt+L`: always single-shot (`MOD_NOREPEAT`) to prevent accidental power strobing.
/// - `Ctrl+Alt+Up/Down`: instant `±15%` tap + smooth transport-aware hold-to-ramp after `350ms`.
pub(super) unsafe fn handle_wm_hotkey(main_hwnd: HWND, hotkey_id: i32) {
    let snap = UI.with(|c| {
        let g = c.borrow();
        let s = g.as_ref()?;
        let eff_power = s.row_visual_status_at(s.cfg.active_bulb_index).effective_power;
        let cur_br = s.bulb.brightness_pct.clamp(1, 100);
        let tgt = s.effective_tray_target();
        Some((s.busy, eff_power, cur_br, tgt))
    });
    let Some((busy, eff_power, cur_br, tgt)) = snap else {
        return;
    };
    match hotkey_id {
        HOTKEY_ID_TOGGLE_POWER => {
            stop_hotkey_ramp(main_hwnd);
            if busy {
                return;
            }
            let next_on = !eff_power;
            let lbl = if next_on { "Hotkey: Turn ON" } else { "Hotkey: Turn OFF" };
            dispatch_bulb_command(lbl, BulbCommand::Power(next_on), tgt);
        }
        HOTKEY_ID_BRIGHT_UP | HOTKEY_ID_BRIGHT_DOWN => {
            let dir: i8 = if hotkey_id == HOTKEY_ID_BRIGHT_UP { 1 } else { -1 };
            let mut at_limit = false;
            if !busy {
                if let Some(next) = compute_hotkey_brightness_step(cur_br, dir, TAP_STEP_PCT) {
                    apply_brightness_smart_for(next, tgt);
                    at_limit = (dir > 0 && next >= 100) || (dir < 0 && next <= 1);
                } else {
                    at_limit = true;
                }
            }
            if at_limit {
                stop_hotkey_ramp(main_hwnd);
            } else if !main_hwnd.is_null() && IsWindow(main_hwnd) != 0 {
                G_RAMP_DIR.store(dir, Ordering::Release);
                G_RAMP_PHASE_INITIAL.store(true, Ordering::Release);
                SetTimer(main_hwnd, ID_TIMER_HOTKEY_RAMP, RAMP_INITIAL_DELAY_MS, ptr::null());
            }
        }
        _ => {}
    }
}

/// Advances smooth brightness ramping while `Ctrl+Alt+Up` or `Ctrl+Alt+Down` remains physically held.
/// Automatically stops the instant any key is released or `1%`/`100%` is reached; skips ticks while busy.
pub(super) unsafe fn handle_hotkey_ramp_tick(main_hwnd: HWND) {
    let dir = G_RAMP_DIR.load(Ordering::Acquire);
    if dir == 0 {
        stop_hotkey_ramp(main_hwnd);
        return;
    }
    let ctrl_held = (GetAsyncKeyState(VK_CONTROL_I32) as u16 & 0x8000) != 0;
    let alt_held = (GetAsyncKeyState(VK_ALT_I32) as u16 & 0x8000) != 0;
    let arrow_vk = if dir > 0 { VK_UP as i32 } else { VK_DOWN as i32 };
    let arrow_held = (GetAsyncKeyState(arrow_vk) as u16 & 0x8000) != 0;
    if !(ctrl_held && alt_held && arrow_held) {
        stop_hotkey_ramp(main_hwnd);
        return;
    }

    let snap = UI.with(|c| {
        let g = c.borrow();
        let s = g.as_ref()?;
        let cur_br = s.bulb.brightness_pct.clamp(1, 100);
        let tgt = s.effective_tray_target();
        let has_lan_ip = !s.cfg.ip.trim().is_empty()
            || s.cfg.bulbs.iter().any(|b| !b.ip.trim().is_empty());
        let (interval_ms, step_pct) =
            hotkey_ramp_cadence_for_transport(&s.cfg.transport, has_lan_ip);
        Some((s.busy, cur_br, tgt, interval_ms, step_pct))
    });
    let Some((busy, cur_br, tgt, interval_ms, step_pct)) = snap else {
        stop_hotkey_ramp(main_hwnd);
        return;
    };

    if G_RAMP_PHASE_INITIAL.swap(false, Ordering::AcqRel)
        && !main_hwnd.is_null()
        && IsWindow(main_hwnd) != 0
    {
        SetTimer(main_hwnd, ID_TIMER_HOTKEY_RAMP, interval_ms, ptr::null());
    }
    if busy {
        return;
    }
    if let Some(next) = compute_hotkey_brightness_step(cur_br, dir, step_pct) {
        apply_brightness_smart_for(next, tgt);
        if (dir > 0 && next >= 100) || (dir < 0 && next <= 1) {
            stop_hotkey_ramp(main_hwnd);
        }
    } else {
        stop_hotkey_ramp(main_hwnd);
    }
}

/// Handles focused in-app keyboard shortcuts (`F5`, `F1`, `Ctrl+T`, `Ctrl+E`) inside the Win32 message loop.
pub(super) unsafe fn handle_gui_shortcut_keydown(main_hwnd: HWND, focused_hwnd: HWND, vk: usize) -> bool {
    if main_hwnd.is_null() || IsWindow(main_hwnd) == 0 {
        return false;
    }
    let ctrl_down = (GetKeyState(VK_CONTROL_I32) as u16 & 0x8000) != 0;
    let alt_down = (GetKeyState(VK_ALT_I32) as u16 & 0x8000) != 0;
    if alt_down {
        return false;
    }

    // Never hijack Ctrl+T / Ctrl+E if the user is typing inside an EDIT box (F1 & F5 still work everywhere!)
    let in_edit = if !focused_hwnd.is_null() {
        let mut cls = [0u16; 32];
        let len = GetClassNameW(focused_hwnd, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&cls[..len]).eq_ignore_ascii_case("Edit")
    } else {
        false
    };

    if !ctrl_down && vk == VK_F1 {
        PostMessageW(main_hwnd, WM_COMMAND, ((BN_CLICKED as WPARAM) << 16) | (ID_BTN_HELP as WPARAM), 0);
        return true;
    }
    if !ctrl_down && vk == VK_F5 {
        let is_home = UI.with(|c| c.borrow().as_ref().is_some_and(|s| s.view == MainView::Home));
        let cmd_id = if is_home { ID_HOME_BTN_REFRESH_ALL } else { ID_BTN_QUERY };
        PostMessageW(main_hwnd, WM_COMMAND, ((BN_CLICKED as WPARAM) << 16) | (cmd_id as WPARAM), 0);
        return true;
    }
    if ctrl_down && !in_edit && vk == VK_T {
        PostMessageW(main_hwnd, WM_COMMAND, ((BN_CLICKED as WPARAM) << 16) | (ID_BTN_THEME as WPARAM), 0);
        return true;
    }
    if ctrl_down && !in_edit && vk == VK_E {
        PostMessageW(main_hwnd, WM_COMMAND, ((BN_CLICKED as WPARAM) << 16) | (ID_BTN_ENERGY_INFO as WPARAM), 0);
        return true;
    }
    false
}

// =========================================================================
// OPT-IN START WITH WINDOWS (STANDARD STARTUP .LNK -> `--tray`, ZERO REGISTRY!)
// =========================================================================

pub(super) fn startup_shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let p = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup")
        .join("SmartBulb-LAN.lnk");
    Some(p)
}

pub(super) fn is_start_with_windows_enabled() -> bool {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) {
        return false;
    }
    startup_shortcut_path().is_some_and(|p| p.exists())
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x00021401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x000214F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const CLSCTX_INPROC_SERVER: DWORD = 0x1;

#[link(name = "ole32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn CoCreateInstance(
        rclsid: *const Guid,
        pUnkOuter: *mut c_void,
        dwClsContext: DWORD,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

/// Creates or removes `%APPDATA%\...\Startup\SmartBulb-LAN.lnk` pointing to `<exe> --tray`
/// using zero-crate COM `IShellLinkW` + `IPersistFile` (0 Registry writes, 0 child processes!).
pub(super) fn set_start_with_windows(enable: bool) -> Result<bool, String> {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || G_DEMO_MODE.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let lnk = startup_shortcut_path()
        .ok_or_else(|| "Could not resolve %APPDATA% Startup folder.".to_string())?;
    if !enable {
        if lnk.exists() {
            std::fs::remove_file(&lnk)
                .map_err(|e| format!("Failed to remove Startup shortcut: {e}"))?;
        }
        return Ok(false);
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve executable path: {e}"))?;
    let exe_str = exe.to_string_lossy().into_owned();
    let dir_str = exe
        .parent()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lnk_str = lnk.to_string_lossy().into_owned();

    if let Some(parent) = lnk.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let w_exe = to_wide(&exe_str);
    let w_args = to_wide("--tray");
    let w_dir = to_wide(&dir_str);
    let w_desc = to_wide("SmartBulb-LAN (Start minimized to System Tray)");
    let w_lnk = to_wide(&lnk_str);

    // SAFETY: Standard Windows COM vtable layout for `IShellLinkW` and `IPersistFile`
    // (initialized on our GUI STA thread via `CoInitializeEx` in `run_gui`).
    unsafe {
        let mut psl: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut psl,
        );
        if hr < 0 || psl.is_null() {
            return Err(format!("COM IShellLinkW creation failed (HRESULT 0x{:08X}).", hr as u32));
        }

        let vtbl = *(psl as *const *const *const c_void);
        let qi: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            std::mem::transmute(*vtbl.add(0));
        let release_sl: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let set_desc: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(7));
        let set_dir: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(9));
        let set_args: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(11));
        let set_path: extern "system" fn(*mut c_void, *const u16) -> i32 =
            std::mem::transmute(*vtbl.add(20));

        let r1 = set_path(psl, w_exe.as_ptr());
        let r2 = set_args(psl, w_args.as_ptr());
        let r3 = set_dir(psl, w_dir.as_ptr());
        let _ = set_desc(psl, w_desc.as_ptr());
        if r1 < 0 || r2 < 0 || r3 < 0 {
            release_sl(psl);
            return Err("Failed to populate Startup shortcut properties.".to_string());
        }

        let mut ppf: *mut c_void = ptr::null_mut();
        let hr_pf = qi(psl, &IID_IPERSIST_FILE, &mut ppf);
        if hr_pf < 0 || ppf.is_null() {
            release_sl(psl);
            return Err(format!("COM IPersistFile query failed (HRESULT 0x{:08X}).", hr_pf as u32));
        }
        let pf_vtbl = *(ppf as *const *const *const c_void);
        let release_pf: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*pf_vtbl.add(2));
        let save_pf: extern "system" fn(*mut c_void, *const u16, BOOL) -> i32 =
            std::mem::transmute(*pf_vtbl.add(6));

        let hr_save = save_pf(ppf, w_lnk.as_ptr(), 1);
        release_pf(ppf);
        release_sl(psl);
        if hr_save < 0 {
            return Err(format!("Failed to save Startup .lnk (HRESULT 0x{:08X}).", hr_save as u32));
        }
    }
    Ok(true)
}

// =========================================================================
// UNIFIED REDACTED DIAGNOSTICS & SAVE BUG REPORT (L3 / L4 — ZERO PII/SECRETS!)
// =========================================================================

pub(super) use crate::diagnostics::redact_diagnostics_text;

/// Builds a unified, standards-aligned, automatically redacted bug report (Environment +
/// last 250 Activity Log lines + last 100 Flight Recorder spans) safe for GitHub Issues.
pub(super) unsafe fn build_redacted_diagnostics_report() -> String {
    let proc_h = GetCurrentProcess();
    let gdi = GetGuiResources(proc_h, GR_GDIOBJECTS);
    let user = GetGuiResources(proc_h, GR_USEROBJECTS);
    let scale = G_SCALE_PCT.load(Ordering::Relaxed);
    let lang_active = crate::i18n::active_lang().code().to_string();
    let startup_on = is_start_with_windows_enabled();
    let (trace_events, _) =
        crate::trace::snapshot_events(0, crate::diagnostics::BUG_REPORT_TRACE_TAIL);
    let governor = Some(ai_consent::governor_snapshot());

    let input = UI.with(|cell| {
        let g = cell.borrow();
        if let Some(st) = g.as_ref() {
            let prof = format!(
                "source={} mode={} white={} temp={} color={} scene={} timer={}",
                st.cfg.profile.schema_source,
                st.cfg.dp_profile,
                st.cfg.profile.has_white_bright,
                st.cfg.profile.has_white_temp,
                st.cfg.profile.has_colour,
                st.cfg.profile.has_scene,
                st.cfg.profile.has_countdown
            );
            crate::diagnostics::BugReportInput {
                os_label: format!("Windows {}", std::env::consts::ARCH),
                display_scale_pct: Some(scale),
                theme: st.cfg.theme.clone(),
                language_pref: normalize_language(&st.cfg.language).to_string(),
                language_active: lang_active,
                transport_via: st.cfg.transport.clone(),
                sync_via: st.cfg.sync_transport.clone(),
                protocol_version: st.cfg.protocol_version.clone(),
                bulb_count: st.cfg.bulbs.len(),
                profile_summary: prof,
                live_sync: st.cfg.live_sync,
                energy_monitoring: st.cfg.energy_monitoring,
                global_hotkeys: st.cfg.global_hotkeys,
                start_with_windows: Some(startup_on),
                demo_mode: G_DEMO_MODE.load(Ordering::Relaxed),
                win32_handles: Some((gdi, user)),
                governor,
                log_entries: st.log_entries.clone(),
                trace_events,
            }
        } else {
            crate::diagnostics::BugReportInput {
                os_label: format!("Windows {}", std::env::consts::ARCH),
                display_scale_pct: Some(scale),
                theme: "dark".to_string(),
                language_pref: "auto".to_string(),
                language_active: lang_active,
                transport_via: "auto".to_string(),
                sync_via: "auto".to_string(),
                protocol_version: "auto".to_string(),
                bulb_count: 0,
                profile_summary: "default".to_string(),
                live_sync: false,
                energy_monitoring: false,
                global_hotkeys: false,
                start_with_windows: Some(startup_on),
                demo_mode: G_DEMO_MODE.load(Ordering::Relaxed),
                win32_handles: Some((gdi, user)),
                governor,
                log_entries: Vec::new(),
                trace_events,
            }
        }
    });

    crate::diagnostics::build_unified_bug_report(&input)
}

pub(super) unsafe fn copy_redacted_diagnostics(hwnd: HWND) -> bool {
    let report = build_redacted_diagnostics_report();
    let ok = copy_text_to_clipboard(hwnd, &report);
    let upd = UI.with(|c| {
        c.borrow_mut().as_mut().map(|s| {
            s.push_log(if ok {
                "Copied redacted diagnostics to clipboard (IPs, MACs, IDs, Keys, paths & tokens scrubbed).".to_string()
            } else {
                "Failed to access Windows clipboard for diagnostics.".to_string()
            })
        })
    });
    if let Some((hl, txt)) = upd {
        sync_log_control(hl, &txt);
    }
    ok
}

/// Opens the native Windows "Save As..." dialog (`GetSaveFileNameW`) suggesting
/// `SmartBulb-LAN_BugReport_YYYYMMDD_HHMMSS.txt` and saves the 100% redacted bug report.
/// Strictly human-only (`ERR_HUMAN_ONLY` for all AI tiers) and never writes automatically without a human click.
pub(super) unsafe fn save_redacted_bug_report(hwnd: HWND) -> bool {
    if G_AUDIT_MODE.load(Ordering::Relaxed) {
        return false;
    }
    let report = build_redacted_diagnostics_report();
    let default_name = crate::diagnostics::default_bug_report_filename();
    let mut file_buf = vec![0u16; 1024];
    let def_w = to_wide(&default_name);
    let n = def_w.len().min(file_buf.len());
    file_buf[..n].copy_from_slice(&def_w[..n]);

    let filter: Vec<u16> = if i18n::active_lang() == Lang::PtBr {
        "Relatório de Bug (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0Todos os Arquivos (*.*)\0*.*\0\0"
    } else {
        "Bug Report Text (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0All Files (*.*)\0*.*\0\0"
    }
    .encode_utf16()
    .collect();
    let title = to_wide(if i18n::active_lang() == Lang::PtBr {
        "Salvar Relatório de Bug Seguro — SmartBulb-LAN"
    } else {
        "Save Redacted Bug Report — SmartBulb-LAN"
    });
    let def_ext = to_wide("txt");

    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as DWORD;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as DWORD;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    if GetSaveFileNameW(&mut ofn) == 0 {
        return false;
    }
    let chosen = from_wide_slice(&file_buf);
    if chosen.trim().is_empty() {
        return false;
    }
    let path = std::path::PathBuf::from(chosen.trim());
    let (ok, log_msg) = match std::fs::write(&path, report.as_bytes()) {
        Ok(()) => {
            let fname = path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_else(|| default_name.clone());
            (
                true,
                format!("Saved redacted bug report to '{fname}' ({} bytes, zero secrets).", report.len()),
            )
        }
        Err(e) => (false, format!("Save Bug Report ERROR: {e}")),
    };
    let upd = UI.with(|c| c.borrow_mut().as_mut().map(|s| s.push_log(log_msg)));
    if let Some((hl, txt)) = upd {
        sync_log_control(hl, &txt);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_diagnostics_scrubs_ips_macs_ids_keys_and_tokens() {
        let sample = "Connected LAN 192.168.1.50:6668 MAC AA:BB:CC:DD:EE:FF dev=eb1234567890abcdef12 local_key=0123456789abcdef wan=203.0.113.42 token=secretTok999999999";
        let clean = redact_diagnostics_text(sample);
        assert!(!clean.contains("192.168.1.50"), "LAN IP leaked: {clean}");
        assert!(!clean.contains("AA:BB:CC:DD:EE:FF"), "MAC leaked: {clean}");
        assert!(!clean.contains("eb1234567890abcdef12"), "Device ID leaked: {clean}");
        assert!(!clean.contains("0123456789abcdef"), "Local Key leaked: {clean}");
        assert!(!clean.contains("203.0.113.42"), "WAN IP leaked: {clean}");
        assert!(!clean.contains("secretTok999999999"), "Token leaked: {clean}");
        assert!(clean.contains("[REDACTED_IP]"));
        assert!(clean.contains("[REDACTED_MAC]"));
        assert!(clean.contains("[REDACTED_ID]"));

        // Loopback demo address remains readable for demo bug reports
        assert!(redact_diagnostics_text("Demo bulb 127.0.0.1:54321").contains("127.0.0.1"));
    }

    #[test]
    fn test_hotkey_hold_to_ramp_steps_clamping_and_transport_cadence() {
        assert_eq!(compute_hotkey_brightness_step(20, 1, 15), Some(35));
        assert_eq!(compute_hotkey_brightness_step(95, 1, 10), Some(100));
        assert_eq!(compute_hotkey_brightness_step(100, 1, 10), None);
        assert_eq!(compute_hotkey_brightness_step(8, -1, 10), Some(1));
        assert_eq!(compute_hotkey_brightness_step(1, -1, 10), None);
        assert_eq!(compute_hotkey_brightness_step(50, 0, 10), None);

        assert_eq!(hotkey_ramp_cadence_for_transport("lan", false), (RAMP_INTERVAL_LOCAL_MS, RAMP_STEP_LOCAL_PCT));
        assert_eq!(hotkey_ramp_cadence_for_transport("auto", true), (RAMP_INTERVAL_LOCAL_MS, RAMP_STEP_LOCAL_PCT));
        assert_eq!(hotkey_ramp_cadence_for_transport("qr", true), (RAMP_INTERVAL_CLOUD_MS, RAMP_STEP_CLOUD_PCT));
        assert_eq!(hotkey_ramp_cadence_for_transport("dev", true), (RAMP_INTERVAL_CLOUD_MS, RAMP_STEP_CLOUD_PCT));
        assert_eq!(hotkey_ramp_cadence_for_transport("auto", false), (RAMP_INTERVAL_CLOUD_MS, RAMP_STEP_CLOUD_PCT));
    }
}
