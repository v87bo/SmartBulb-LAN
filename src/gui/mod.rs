use crate::ble;
use crate::config::*;
use crate::i18n::{self, Lang, TextKey, t};
use crate::tuya_cloud;
use crate::tuya_lan;
use crate::tuya_sharing::{self, QrChallenge, QrSession};
use crate::win32_ui::*;
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};


mod about_win;
mod actions_discovery;
mod adv_win;
mod agent_bridge;
mod ai_auth_win;
pub mod ai_consent;
mod audit;
mod backup;
mod cloud_tools_win;
mod cloud_win;
mod energy_win;
mod help_win;
mod hotkeys;
mod live_sync;
mod main_views;
mod main_win;
mod md_view;
mod outcome;
mod paint;
pub mod pixel_oracle;
mod qr_win;
mod query;
mod routes_win;
mod theme;
mod tray;
mod tray_flyout;

use about_win::*;
use actions_discovery::*;
use adv_win::*;
use agent_bridge::*;
use ai_auth_win::*;
use audit::*;
use backup::*;
use cloud_tools_win::*;
use cloud_win::*;
use energy_win::*;
use help_win::*;
use hotkeys::*;
use live_sync::*;
use main_views::*;
use main_win::*;
use md_view::*;
use outcome::*;
use paint::*;
use qr_win::*;
use query::*;
use routes_win::*;
use theme::*;
use tray::*;
use tray_flyout::*;

const BASE_W: i32 = 900;
const BASE_H: i32 = 702;
const BASE_H_COMPACT: i32 = 590;
const HOME_VISIBLE_ROWS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MainView {
    /// Tela 1: Detected/saved bulbs list with ON/OFF icons, quick power toggle, and multi-select
    Home,
    /// Tela 2A: Individual bulb control screen
    BulbControl,
    /// Tela 2B: Simultaneous group control screen for the selected bulb indices
    GroupControl(Vec<usize>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DispatchTarget {
    /// Follow active GUI view (`BulbControl` -> active bulb, `GroupControl` -> selected indices, `Home` -> active/all)
    CurrentView,
    /// Target one specific bulb index (used by Tela 1 quick ON/OFF row toggle & Tray per-bulb submenus)
    SingleIndex(usize),
    /// Target a custom subset of bulb indices in parallel (honors Per-Bulb Via overrides; used by Tray Selected Group)
    SelectedIndices(Vec<usize>),
    /// Target all configured bulbs in parallel (used by Tray "All Bulbs" controls)
    AllConfigured,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrayTargetMode {
    /// Top-level Tray commands target the currently active individual bulb
    ActiveBulb,
    /// Top-level Tray commands target the currently checked custom subset (`selected_bulbs`, 2+ bulbs)
    SelectedGroup,
    /// Top-level Tray commands target all configured bulbs in parallel
    AllBulbs,
}

const WM_APP_WORK_DONE: UINT = WM_APP + 1;
const WM_APP_QR_UPDATE: UINT = WM_APP + 2;
const WM_APP_QR_KEEPALIVE: UINT = WM_APP + 3;
const WM_APP_TRAYICON: UINT = WM_APP + 4;
const WM_APP_SHOW_MAIN: UINT = WM_APP + 5;
const WM_APP_QR_DEVICES_DONE: UINT = WM_APP + 8;
const WM_APP_OTA_CONFIRM: UINT = WM_APP + 9;
const WM_APP_LIVE_SYNC: UINT = WM_APP + 10;
const WM_APP_CLOUD_TOOLS_DONE: UINT = WM_APP + 11;
const WM_APP_ENERGY_DONE: UINT = WM_APP + 12;
const WM_APP_BLE_PROBE_DONE: UINT = WM_APP + 13;
const WM_APP_AI_REVOKED: UINT = WM_APP + 15;
const WM_APP_AI_CONNECTED: UINT = WM_APP + 16;
const WM_APP_QR_EXPIRED: UINT = WM_APP + 17;

/// Repaints a window AND all of its child controls safely even when `WS_CLIPCHILDREN` is set.
/// Avoids stale owner-drawn sibling buttons (e.g. Energy period tabs or Options toggles) while
/// preserving zero-flicker background painting.
pub(super) unsafe fn invalidate_with_children(hwnd: HWND) {
    if !hwnd.is_null() && IsWindow(hwnd) != 0 {
        let _ = RedrawWindow(
            hwnd,
            ptr::null(),
            ptr::null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }
}
const ID_TIMER_QR_KEEPALIVE: usize = 1;

// Main window button IDs
const ID_BTN_HELP: u16 = 101;
const ID_BTN_THEME: u16 = 102;
const ID_BTN_SCAN_LAN: u16 = 103;
const ID_BTN_AI_REVOKE: u16 = 104;
const ID_BTN_ENERGY_INFO: u16 = 105;
const ID_BTN_GROUP_ROUTES: u16 = 106;
const ID_BTN_BACK_HOME: u16 = 107;
const ID_BTN_SYNC_SPECS: u16 = 108;
const ID_BTN_CLOUD_TOOLS: u16 = 109;

// Tela 1 (Home Dashboard) button IDs
const ID_HOME_BTN_REFRESH_ALL: u16 = 150;
const ID_HOME_BTN_SCAN_LAN: u16 = 151;
const ID_HOME_BTN_CLOUD: u16 = 152;
const ID_HOME_BTN_BLE: u16 = 153;
const ID_HOME_BTN_ADD: u16 = 154;
const ID_HOME_BTN_SCROLL_UP: u16 = 155;
const ID_HOME_BTN_SCROLL_DN: u16 = 156;
const ID_HOME_BTN_SEL_ALL: u16 = 157;
const ID_HOME_BTN_REM_SEL: u16 = 158;
const ID_HOME_BTN_GROUP_OPEN: u16 = 159;
const ID_HOME_ROW_SEL_BASE: u16 = 160;
const ID_HOME_ROW_SEL_END: u16 = 164;
const ID_HOME_ROW_PWR_BASE: u16 = 170;
const ID_HOME_ROW_PWR_END: u16 = 174;
const ID_HOME_ROW_OPEN_BASE: u16 = 180;
const ID_HOME_ROW_OPEN_END: u16 = 184;
const ID_HOME_ROW_REN_BASE: u16 = 190;
const ID_HOME_ROW_REN_END: u16 = 194;

const ID_BTN_POWER_ON: u16 = 110;
const ID_BTN_POWER_OFF: u16 = 111;
const ID_BTN_QUERY: u16 = 112;
const ID_BTN_BR_10: u16 = 113;
const ID_BTN_BR_25: u16 = 114;
const ID_BTN_BR_50: u16 = 115;
const ID_BTN_BR_75: u16 = 116;
const ID_BTN_BR_100: u16 = 117;
const ID_BTN_APPLY_WHITE: u16 = 118;
const ID_BTN_TEMP_2700: u16 = 119;
const ID_BTN_TEMP_4500: u16 = 121;
const ID_BTN_TEMP_6500: u16 = 123;
const ID_ACT_APPLY_BRIGHT: u16 = 124;
const ID_BTN_SAVE_LOG: u16 = 128;
const ID_BTN_TOGGLE_RAW_DP: u16 = 129;

const ID_BTN_COLOR_PICK: u16 = 130;
const ID_BTN_COL_RED: u16 = 131;
const ID_BTN_COL_ORANGE: u16 = 132;
const ID_BTN_COL_YELLOW: u16 = 133;
const ID_BTN_COL_GREEN: u16 = 134;
const ID_BTN_COL_CYAN: u16 = 135;
const ID_BTN_COL_BLUE: u16 = 136;
const ID_BTN_COL_PURPLE: u16 = 137;
const ID_BTN_COL_PINK: u16 = 138;
const ID_BTN_LIVE_SYNC: u16 = 139;

const ID_BTN_APPLY_SCENE: u16 = 140;
const ID_BTN_SET_TIMER: u16 = 141;
const ID_BTN_TIMER_15: u16 = 142;
const ID_BTN_TIMER_60: u16 = 143;
const ID_BTN_TIMER_0: u16 = 144;
const ID_BTN_SEND_RAW: u16 = 145;
const ID_BTN_TOGGLE_LOG: u16 = 146;
const ID_BTN_ABOUT: u16 = 147;
const ID_BTN_EXPORT_CFG: u16 = 148;
const ID_BTN_IMPORT_CFG: u16 = 149;

// Main window inputs & sliders
const ID_HOME_RENAME_EDIT: u16 = 204;
const ID_EDIT_IP: u16 = 205;
const ID_EDIT_DEVID: u16 = 206;
const ID_EDIT_LOCALKEY: u16 = 207;
const ID_COMBO_PROTO: u16 = 208;
const ID_COMBO_VIA: u16 = 209;
const ID_COMBO_SYNC: u16 = 210;
const ID_EDIT_BRIGHT: u16 = 211;
const ID_EDIT_TEMP: u16 = 212;
const ID_COMBO_SCENE: u16 = 213;
const ID_EDIT_TIMER: u16 = 214;
const ID_EDIT_RAW_ID: u16 = 215;
const ID_EDIT_RAW_VAL: u16 = 216;
const ID_EDIT_LOG: u16 = 217;
const ID_SLIDER_BRIGHT: u16 = 218;
const ID_SLIDER_TEMP: u16 = 219;

// Help, Cloud (BYOK) & Advanced/BLE subwindows
const ID_HELP_EDIT: u16 = 301;
const ID_CLOUD_REGION: u16 = 310;
const ID_CLOUD_ACC_ID: u16 = 311;
const ID_CLOUD_SECRET: u16 = 312;
const ID_CLOUD_UID: u16 = 313;
const ID_CLOUD_BTN_DEVS: u16 = 314;
const ID_CLOUD_BTN_TOKEN: u16 = 315;
const ID_CLOUD_BTN_CLEAR: u16 = 317;
const ID_CLOUD_BTN_REFRESH_SPEC: u16 = 318;
const ID_CLOUD_BTN_CHECK_FW: u16 = 319;
const ID_CLOUD_BTN_UPDATE_FW: u16 = 320;
const ID_CLOUD_BTN_REDETECT_LOCAL: u16 = 321;
const ID_CLOUD_BTN_UNBIND_DEV: u16 = 322;
const ID_CLOUD_BTN_UNBIND_BLE: u16 = 323;
const ID_CLOUD_BTN_QR_WIN: u16 = 324;
const ID_CLOUD_BTN_DETECT_REG: u16 = 325;
const ID_CLOUD_ENDPOINT: u16 = 326;
const ID_ADV_MAC: u16 = 330;
const ID_ADV_UUID: u16 = 331;
const ID_ADV_SSID: u16 = 332;
const ID_ADV_PWD: u16 = 333;
const ID_ADV_TOK: u16 = 334;
const ID_ADV_BTN_SCAN_BLE: u16 = 335;
const ID_ADV_BTN_PROBE_BLE: u16 = 336;
const ID_ADV_BTN_PROV_BLE: u16 = 337;
const ID_ADV_BTN_PROV_AP: u16 = 338;
const ID_ADV_BTN_GEN_TOK: u16 = 339;
const ID_QR_CLIENT_ID: u16 = 350;
const ID_QR_SCHEMA: u16 = 351;
const ID_QR_USERCODE: u16 = 352;
const ID_QR_SCHEME: u16 = 353;
const ID_QR_TARGET_DEVID: u16 = 354;
const ID_QR_BTN_MINT: u16 = 355;
const ID_QR_BTN_FETCH: u16 = 356;
const ID_QR_BTN_LOGOUT: u16 = 357;
const ID_QR_BTN_UNBIND_BLE: u16 = 358;

// Group Control Per-Bulb Via override subwindow
const ID_ROUTES_BTN_CLEAR: u16 = 370;
const ID_ROUTES_BTN_CLOSE: u16 = 371;
const ID_ROUTES_BTN_UP: u16 = 372;
const ID_ROUTES_BTN_DN: u16 = 373;
const ID_ROUTES_CHK_BASE: u16 = 374;
const ID_ROUTES_CHK_END: u16 = 379;
const ID_ROUTES_CMB_BASE: u16 = 380;
const ID_ROUTES_CMB_END: u16 = 385;

// Cloud Tools subwindow (Tap-to-Run Scenes, Cloud-Lock, Cloud Rename, Offline Queue & Forensic Insights)
const ID_CT_COMBO_BULB: u16 = 386;
const ID_CT_BTN_QR_SCENES: u16 = 387;
const ID_CT_COMBO_SCENE: u16 = 388;
const ID_CT_BTN_QR_RUN: u16 = 389;
const ID_CT_BTN_LOCK_STATUS: u16 = 390;
const ID_CT_BTN_LOCK_ON: u16 = 391;
const ID_CT_BTN_LOCK_OFF: u16 = 392;
const ID_CT_EDIT_RENAME: u16 = 393;
const ID_CT_BTN_RENAME: u16 = 394;
const ID_CT_COMBO_DESIRED_ACT: u16 = 395;
const ID_CT_COMBO_DESIRED_TTL: u16 = 396;
const ID_CT_BTN_DESIRED_SET: u16 = 397;
const ID_CT_BTN_DESIRED_SHOW: u16 = 398;
const ID_CT_COMBO_HOURS: u16 = 399;
const ID_CT_BTN_INSIGHTS: u16 = 400;
const ID_CT_BTN_PULSE_PROBE: u16 = 401;
const ID_CT_EDIT_REPORT: u16 = 420;

// Energy Monitor & Bulb Technical Info subwindow
const ID_ENG_COMBO_TARGET: u16 = 421;
const ID_ENG_TAB_DAILY: u16 = 422;
const ID_ENG_TAB_WEEKLY: u16 = 423;
const ID_ENG_TAB_MONTHLY: u16 = 424;
const ID_ENG_TAB_YEARLY: u16 = 425;
const ID_ENG_EDIT_TARIFF: u16 = 426;
const ID_ENG_EDIT_WATTS: u16 = 427;
const ID_ENG_EDIT_STANDBY: u16 = 428;
const ID_ENG_BTN_SAVE_CAL: u16 = 429;
const ID_ENG_BTN_SYNC_CLOUD: u16 = 430;
const ID_ENG_BTN_REFRESH_INFO: u16 = 431;
const ID_ENG_BTN_COPY_INFO: u16 = 432;
const ID_ENG_EDIT_INFO: u16 = 433;
const ID_ENG_BTN_TOGGLE_MON: u16 = 434;
const ID_ENG_COMBO_CURRENCY: u16 = 435;

// Lock-free globals for re-entrant callbacks
static G_BRUSH_INPUT: AtomicUsize = AtomicUsize::new(0);
static G_BRUSH_CARD: AtomicUsize = AtomicUsize::new(0);
static G_FONT_BOLD: AtomicUsize = AtomicUsize::new(0);
static G_FONT_MONO: AtomicUsize = AtomicUsize::new(0);
static G_FONT_UI: AtomicUsize = AtomicUsize::new(0);
static G_SCALE_PCT: AtomicU32 = AtomicU32::new(100);
static G_MAIN_HWND: AtomicUsize = AtomicUsize::new(0);
static G_HELP_HWND: AtomicUsize = AtomicUsize::new(0);
static G_HELP_EDIT: AtomicUsize = AtomicUsize::new(0);
static G_HELP_REG: AtomicBool = AtomicBool::new(false);
static G_CLOUD_HWND: AtomicUsize = AtomicUsize::new(0);
static G_CLOUD_REG: AtomicBool = AtomicBool::new(false);
static G_QR_HWND: AtomicUsize = AtomicUsize::new(0);
static G_QR_REG: AtomicBool = AtomicBool::new(false);
static G_QR_GEN: AtomicU32 = AtomicU32::new(0);
static G_ROUTES_HWND: AtomicUsize = AtomicUsize::new(0);
static G_ROUTES_REG: AtomicBool = AtomicBool::new(false);
static G_CLOUD_TOOLS_HWND: AtomicUsize = AtomicUsize::new(0);
static G_CLOUD_TOOLS_REG: AtomicBool = AtomicBool::new(false);
static G_ENERGY_HWND: AtomicUsize = AtomicUsize::new(0);
static G_ENERGY_REG: AtomicBool = AtomicBool::new(false);
static G_ADV_HWND: AtomicUsize = AtomicUsize::new(0);
static G_ADV_REG: AtomicBool = AtomicBool::new(false);
static G_ABOUT_HWND: AtomicUsize = AtomicUsize::new(0);
static G_ABOUT_REG: AtomicBool = AtomicBool::new(false);
static G_AI_AUTH_HWND: AtomicUsize = AtomicUsize::new(0);
static G_AI_AUTH_REG: AtomicBool = AtomicBool::new(false);

// Opt-in headless/structured UI self-audit mode (`--ui-audit [output.json]`).
// Zero overhead in normal GUI usage; never touches user config or network/BLE.
static G_AUDIT_MODE: AtomicBool = AtomicBool::new(false);
static G_DEMO_MODE: AtomicBool = AtomicBool::new(false);
static G_LANG_OVERRIDE: AtomicBool = AtomicBool::new(false);
static G_AUDIT_COLLECT: AtomicBool = AtomicBool::new(false);
static G_AUDIT_DRAW_CTRL_ID: AtomicU32 = AtomicU32::new(0);
static G_AUDIT_DRAW_BG: AtomicU32 = AtomicU32::new(rgb(18, 20, 27));
static AUDIT_TEXTS: OnceLock<Mutex<Vec<AuditTextMetric>>> = OnceLock::new();

fn audit_texts() -> &'static Mutex<Vec<AuditTextMetric>> {
    AUDIT_TEXTS.get_or_init(|| Mutex::new(Vec::new()))
}

#[inline]
fn maybe_save_config(cfg: &AppConfig) {
    if !G_AUDIT_MODE.load(Ordering::Relaxed) && !G_DEMO_MODE.load(Ordering::Relaxed) {
        let _ = save_config(cfg);
    }
}

#[inline]
fn audit_show_cmd() -> i32 {
    if G_AUDIT_MODE.load(Ordering::Relaxed) {
        SW_SHOWNOACTIVATE
    } else {
        SW_SHOW
    }
}

#[derive(Default)]
struct PerBulbOutcome {
    bulb_index: usize,
    set_ip: Option<String>,
    set_lan_port: Option<u16>,
    set_wifi_mac: Option<String>,
    set_proto: Option<String>,
    set_profile: Option<DeviceProfile>,
    set_online: Option<bool>,
    set_ble_reachable: Option<bool>,
    set_ble_power: Option<bool>,
    new_dps: Option<Map<String, Value>>,
    set_rgb: Option<(u8, u8, u8)>,
    set_power: Option<bool>,
    set_work_mode: Option<String>,
    set_bright_pct: Option<u32>,
    set_temp_pct: Option<u32>,
    mark_cloud_source: Option<String>,
}

#[derive(Default)]
struct WorkOutcome {
    logs: Vec<String>,
    new_dps: Option<Map<String, Value>>,
    set_device_name: Option<String>,
    detected_device_name: Option<String>,
    set_local_identity: Option<(String, String)>,
    set_mac: Option<String>,
    set_wifi_mac: Option<String>,
    set_ip: Option<String>,
    set_lan_port: Option<u16>,
    set_devid: Option<String>,
    set_localkey: Option<String>,
    set_uuid: Option<String>,
    set_proto: Option<String>,
    set_token: Option<String>,
    set_token_ts: Option<u64>,
    set_rgb: Option<(u8, u8, u8)>,
    set_power: Option<bool>,
    set_work_mode: Option<String>,
    set_bright_pct: Option<u32>,
    set_temp_pct: Option<u32>,
    set_online: Option<bool>,
    set_ble_reachable: Option<bool>,
    set_ble_power: Option<bool>,
    ble_scan_result: Option<Result<HashMap<String, i16>, String>>,
    set_profile: Option<DeviceProfile>,
    save_qr_session: Option<QrSession>,
    set_cloud_region: Option<String>,
    detected_regions: Option<Vec<tuya_cloud::RegionProbeResult>>,
    upsert_bulbs: Vec<BulbEntry>,
    select_bulb_device_id: Option<String>,
    sync_cloud_source_ids: Option<(String, Vec<String>)>,
    mark_active_cloud_source: Option<String>,
    per_bulb_updates: Vec<PerBulbOutcome>,
}

impl WorkOutcome {
    fn log_only(logs: Vec<String>) -> Self {
        Self {
            logs,
            ..Self::default()
        }
    }
}

static WORKER_OUT: OnceLock<Mutex<VecDeque<WorkOutcome>>> = OnceLock::new();
fn worker_out() -> &'static Mutex<VecDeque<WorkOutcome>> {
    WORKER_OUT.get_or_init(|| Mutex::new(VecDeque::new()))
}

static QR_DEVICES_OUT: OnceLock<Mutex<VecDeque<WorkOutcome>>> = OnceLock::new();
fn qr_devices_out() -> &'static Mutex<VecDeque<WorkOutcome>> {
    QR_DEVICES_OUT.get_or_init(|| Mutex::new(VecDeque::new()))
}

struct PendingOtaConfirm {
    reg: String,
    acc_id: String,
    acc_sec: String,
    device_id: String,
    target: tuya_cloud::FirmwareInfo,
}

static OTA_CONFIRM_PENDING: OnceLock<Mutex<Option<PendingOtaConfirm>>> = OnceLock::new();
fn ota_confirm_pending() -> &'static Mutex<Option<PendingOtaConfirm>> {
    OTA_CONFIRM_PENDING.get_or_init(|| Mutex::new(None))
}

static QR_KEEPALIVE_OUT: OnceLock<Mutex<Option<QrSession>>> = OnceLock::new();
fn qr_keepalive_out() -> &'static Mutex<Option<QrSession>> {
    QR_KEEPALIVE_OUT.get_or_init(|| Mutex::new(None))
}
static G_QR_KEEPALIVE_BUSY: AtomicBool = AtomicBool::new(false);
static G_QR_SESSION_EXPIRED: AtomicBool = AtomicBool::new(false);
static G_QR_EXPIRED_PROMPTED: AtomicBool = AtomicBool::new(false);
static G_QR_EXPIRED_BALLOON_SHOWN: AtomicBool = AtomicBool::new(false);

pub(super) fn is_qr_session_expired() -> bool {
    G_QR_SESSION_EXPIRED.load(Ordering::Acquire)
}

/// Flags the saved Cloud QR session as expired from any thread and wakes the main UI thread
/// to show the persistent amber header banner, a 1-time tray alert, and (for foreground clicks)
/// an actionable prompt to reopen `[QR Login]`.
pub(super) fn mark_qr_session_expired(foreground_interactive: bool) {
    G_QR_SESSION_EXPIRED.store(true, Ordering::Release);
    let hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !hw.is_null() {
        unsafe {
            PostMessageW(
                hw,
                WM_APP_QR_EXPIRED,
                usize::from(foreground_interactive),
                0,
            );
        }
    }
}

/// Clears the expired Cloud QR warning state after a fresh QR login, successful refresh, or logout.
pub(super) fn clear_qr_session_expired() {
    let was = G_QR_SESSION_EXPIRED.swap(false, Ordering::AcqRel);
    G_QR_EXPIRED_PROMPTED.store(false, Ordering::Release);
    G_QR_EXPIRED_BALLOON_SHOWN.store(false, Ordering::Release);
    if was {
        let hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
        if !hw.is_null() {
            unsafe {
                if IsWindow(hw) != 0 {
                    InvalidateRect(hw, ptr::null(), 0);
                }
            }
        }
    }
}

struct BleProbeOutcome {
    gen: u32,
    radio_err: Option<String>,
    seen_macs: HashMap<String, i16>,
}

static G_BLE_PROBE_GEN: AtomicU32 = AtomicU32::new(0);
static BLE_PROBE_OUT: OnceLock<Mutex<Option<BleProbeOutcome>>> = OnceLock::new();
fn ble_probe_out() -> &'static Mutex<Option<BleProbeOutcome>> {
    BLE_PROBE_OUT.get_or_init(|| Mutex::new(None))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowVisualStatus {
    On,
    Off,
    Offline,
    BleReady,
    BleScanning,
    BleUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowBadgeDisplay {
    pub status: RowVisualStatus,
    pub effective_power: bool,
    pub badge_text: &'static str,
}

/// Single source of truth for row visual state (icon lit/unlit, badge text, effective power)
/// shared across Tela 1 (Home), Tela 2A (BulbControl), Quick Power buttons, and Tray Flyout.
pub(super) fn resolve_bulb_visual_status(
    via_raw: &str,
    power: bool,
    online: Option<bool>,
    ble_reachable: Option<bool>,
    ble_power: Option<bool>,
    ble_probe_busy: bool,
) -> RowBadgeDisplay {
    if via_raw == "ble" {
        return match ble_reachable {
            Some(false) => RowBadgeDisplay {
                status: RowVisualStatus::Offline,
                effective_power: false,
                badge_text: "OFFLINE",
            },
            Some(true) => match ble_power {
                Some(true) => RowBadgeDisplay {
                    status: RowVisualStatus::On,
                    effective_power: true,
                    badge_text: "ON",
                },
                Some(false) => RowBadgeDisplay {
                    status: RowVisualStatus::Off,
                    effective_power: false,
                    badge_text: "OFF",
                },
                None => RowBadgeDisplay {
                    status: RowVisualStatus::BleReady,
                    effective_power: false,
                    badge_text: "BLE OK",
                },
            },
            None => {
                if ble_probe_busy {
                    RowBadgeDisplay {
                        status: RowVisualStatus::BleScanning,
                        effective_power: false,
                        badge_text: "SCAN...",
                    }
                } else {
                    RowBadgeDisplay {
                        status: RowVisualStatus::BleUnknown,
                        effective_power: false,
                        badge_text: "BLE ?",
                    }
                }
            }
        };
    }

    // Non-BLE transports (Auto, LAN, Cloud QR, Tuya Dev):
    // OFFLINE always takes precedence over any stale cached `power == true`.
    if online == Some(false) {
        RowBadgeDisplay {
            status: RowVisualStatus::Offline,
            effective_power: false,
            badge_text: "OFFLINE",
        }
    } else if power {
        RowBadgeDisplay {
            status: RowVisualStatus::On,
            effective_power: true,
            badge_text: "ON",
        }
    } else {
        RowBadgeDisplay {
            status: RowVisualStatus::Off,
            effective_power: false,
            badge_text: "OFF",
        }
    }
}

/// Runs a non-blocking 2-second passive WinRT BLE advertisement scan (never opens GATT!)
/// so switching to `Via: BLE` immediately verifies whether Bluetooth is ON and which saved
/// BLE-capable bulbs are actually advertising nearby — without blocking the UI or clobbering
/// LAN/Cloud bulb states.
pub(super) unsafe fn dispatch_passive_ble_probe(hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) || hwnd.is_null() {
        return;
    }
    let has_ble_bulbs = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let Some(st) = g.as_mut() else { return false };
        let any = st.cfg.bulbs.iter().any(|b| b.supports_ble());
        if any {
            st.ble_probe_busy = true;
            st.ble_radio_err = None;
        } else {
            st.ble_probe_busy = false;
        }
        any
    });
    if !has_ble_bulbs {
        return;
    }
    InvalidateRect(hwnd, ptr::null(), 0);
    refresh_tray_flyout();

    let gen = G_BLE_PROBE_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    let hwnd_raw = hwnd as usize;
    thread::spawn(move || {
        let outcome = match ble::scan_ble_devices(2) {
            Ok(devs) => {
                let mut seen_macs = HashMap::new();
                for d in devs {
                    let norm = normalize_mac(&d.mac);
                    if !norm.is_empty() {
                        seen_macs
                            .entry(norm)
                            .and_modify(|prev: &mut i16| {
                                if d.rssi > *prev {
                                    *prev = d.rssi;
                                }
                            })
                            .or_insert(d.rssi);
                    }
                }
                BleProbeOutcome {
                    gen,
                    radio_err: None,
                    seen_macs,
                }
            }
            Err(e) => BleProbeOutcome {
                gen,
                radio_err: Some(e),
                seen_macs: HashMap::new(),
            },
        };
        if let Ok(mut slot) = ble_probe_out().lock() {
            *slot = Some(outcome);
        }
        let hw = hwnd_raw as HWND;
        if !hw.is_null() && IsWindow(hw) != 0 {
            unsafe {
                PostMessageW(hw, WM_APP_BLE_PROBE_DONE, 0, 0);
            }
        }
    });
}

pub(super) unsafe fn apply_ble_probe_outcome(hwnd: HWND) {
    let outcome_opt = ble_probe_out()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let Some(outcome) = outcome_opt else {
        return;
    };
    if outcome.gen != G_BLE_PROBE_GEN.load(Ordering::Acquire) {
        return;
    }
    let log_upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        st.ble_probe_busy = false;
        let ble_bulbs: Vec<(usize, String, String)> = st
            .cfg
            .bulbs
            .iter()
            .enumerate()
            .filter(|(_, b)| b.supports_ble())
            .map(|(i, b)| (i, normalize_mac(&b.ble_mac), bulb_state_key(b, i)))
            .filter(|(_, m, _)| !m.is_empty())
            .collect();
        let total = ble_bulbs.len();
        if let Some(ref err) = outcome.radio_err {
            st.ble_radio_err = Some(err.clone());
            for (_, mac, key) in &ble_bulbs {
                st.ble_reachable.insert(mac.clone(), (false, None));
                st.ble_power_confirmed.remove(key);
            }
            return Some(st.push_log(format!(
                "BLE check: Bluetooth adapter OFF/unavailable — all {total} BLE bulb(s) marked Offline ({err})."
            )));
        }
        st.ble_radio_err = None;
        let mut found_cnt = 0usize;
        for (_, mac, key) in &ble_bulbs {
            if let Some(&rssi) = outcome.seen_macs.get(mac) {
                st.ble_reachable.insert(mac.clone(), (true, Some(rssi)));
                found_cnt += 1;
            } else {
                st.ble_reachable.insert(mac.clone(), (false, None));
                st.ble_power_confirmed.remove(key);
            }
        }
        let msg = if total == 0 {
            return None;
        } else if found_cnt == 0 {
            format!(
                "BLE check: 0/{total} saved bulb(s) advertising nearby (Tuya Wi-Fi+BLE bulbs turn off BLE while connected to Wi-Fi)."
            )
        } else {
            format!("BLE check: {found_cnt}/{total} saved bulb(s) advertising nearby on Bluetooth LE.")
        };
        Some(st.push_log(msg))
    });
    if let Some((hl, txt)) = log_upd {
        sync_log_control(hl, &txt);
    }
    InvalidateRect(hwnd, ptr::null(), 0);
    tray_sync_from_state(hwnd);
    refresh_tray_flyout();
}

/// Quietly refreshes a saved QR session in the background whenever it is within 30 min of expiry
/// (runs on startup and every 30 min via Win32 timer, keeping the rolling 30-day session alive
/// even when controlling strictly over local LAN!).
unsafe fn trigger_qr_keepalive_if_needed() {
    let sess_opt = UI.with(|cell| {
        let g = cell.borrow();
        let st = g.as_ref()?;
        if st.busy {
            return None;
        }
        QrSession::from_config(&st.cfg)
    });
    let Some(mut sess) = sess_opt else {
        return;
    };
    if !tuya_sharing::is_qr_session_due_for_refresh(&sess) {
        return;
    }
    if G_QR_KEEPALIVE_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    thread::spawn(move || {
        match tuya_sharing::refresh_qr_session_if_needed(&mut sess) {
            Ok(true) => {
                clear_qr_session_expired();
                if let Ok(mut slot) = qr_keepalive_out().lock() {
                    *slot = Some(sess);
                }
                let hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
                if !hw.is_null() {
                    unsafe {
                        PostMessageW(hw, WM_APP_QR_KEEPALIVE, 0, 0);
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                if tuya_sharing::is_token_expired_error(&e) {
                    mark_qr_session_expired(false);
                }
            }
        }
        G_QR_KEEPALIVE_BUSY.store(false, Ordering::Release);
    });
}

fn parse_raw_dp_value(raw: &str) -> Value {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("true") {
        Value::Bool(true)
    } else if s.eq_ignore_ascii_case("false") {
        Value::Bool(false)
    } else if let Ok(n) = s.parse::<i64>() {
        Value::from(n)
    } else if (s.starts_with('{') && s.ends_with('}')) || (s.starts_with('[') && s.ends_with(']')) {
        serde_json::from_str::<Value>(s).unwrap_or_else(|_| Value::String(s.to_string()))
    } else {
        Value::String(s.to_string())
    }
}

#[inline]
fn sc(v: i32, pct: u32) -> i32 {
    if v >= 0 {
        ((v as i64 * pct as i64 + 50) / 100) as i32
    } else {
        -(((-v as i64 * pct as i64 + 50) / 100) as i32)
    }
}

struct GuiState {
    hwnd: usize,
    scale_pct: u32,
    view: MainView,
    tray_target: TrayTargetMode,
    selected_bulbs: BTreeSet<usize>,
    home_scroll: usize,
    renaming_bulb_idx: Option<usize>,
    last_rename_commit: Option<(usize, Instant)>,
    cfg: AppConfig,
    bulb: BulbState,
    bulb_states: HashMap<String, BulbState>,
    ble_reachable: HashMap<String, (bool, Option<i16>)>,
    ble_power_confirmed: HashMap<String, bool>,
    ble_probe_busy: bool,
    ble_radio_err: Option<String>,
    busy: bool,
    busy_text: String,
    pending_external_refresh: bool,
    logs: Vec<String>,
    log_entries: Vec<crate::diagnostics::LogEntry>,
    cust_colors: [COLORREF; 16],

    font_title: usize,
    font_bold: usize,
    font_ui: usize,
    font_mono: usize,
    brush_input: usize,
    brush_card: usize,

    h_log: usize,
    h_btn_toggle_log: usize,
    h_btn_live_sync: usize,
    h_home_rename_edit: usize,
    h_ip: usize,
    h_devid: usize,
    h_localkey: usize,
    h_proto: usize,
    h_via: usize,
    h_sync: usize,
    h_bright: usize,
    h_temp: usize,
    h_slider_bright: usize,
    h_slider_temp: usize,
    h_scene: usize,
    h_timer: usize,
    h_raw_id: usize,
    h_raw_val: usize,
    h_btn_raw: usize,
    h_btn_toggle_raw_dp: usize,
    show_raw_dp: bool,

    // Tela 1 (Home Dashboard) controls
    home_ctrls: Vec<usize>,
    home_scroll_up: usize,
    home_scroll_dn: usize,
    home_btn_sel_all: usize,
    home_btn_rem_sel: usize,
    home_btn_group_open: usize,
    home_row_sel: [usize; HOME_VISIBLE_ROWS],
    home_row_ren: [usize; HOME_VISIBLE_ROWS],
    home_row_pwr: [usize; HOME_VISIBLE_ROWS],
    home_row_open: [usize; HOME_VISIBLE_ROWS],

    // Tela 2 (Detail: Individual / Selected Group) control visibility groups
    detail_common_ctrls: Vec<usize>,
    detail_single_only_ctrls: Vec<usize>,
    detail_group_only_ctrls: Vec<usize>,

    action_btns: Vec<usize>,
    bright_ctrls: Vec<usize>,
    temp_ctrls: Vec<usize>,
    colour_ctrls: Vec<usize>,
    scene_ctrls: Vec<usize>,
    timer_ctrls: Vec<usize>,
}

fn bulb_state_key(entry: &BulbEntry, idx: usize) -> String {
    let id = entry.device_id.trim();
    if !id.is_empty() {
        format!("id:{}", id.to_ascii_lowercase())
    } else {
        format!("idx:{idx}")
    }
}

impl GuiState {
    fn active_state_key(&self) -> String {
        let id = self.cfg.device_id.trim();
        if !id.is_empty() {
            format!("id:{}", id.to_ascii_lowercase())
        } else {
            format!("idx:{}", self.cfg.active_bulb_index)
        }
    }

    fn save_active_bulb_state(&mut self) {
        let k = self.active_state_key();
        self.bulb_states.insert(k, self.bulb.clone());
    }

    fn load_active_bulb_state(&mut self) {
        let k = self.active_state_key();
        self.bulb = self
            .bulb_states
            .get(&k)
            .cloned()
            .unwrap_or_else(BulbState::initial);
    }

    fn any_bulb_power_on(&self) -> bool {
        if self.bulb.power && self.bulb.online != Some(false) {
            return true;
        }
        self.cfg.bulbs.iter().enumerate().any(|(i, b)| {
            let k = bulb_state_key(b, i);
            self.bulb_states
                .get(&k)
                .is_some_and(|st| st.power && st.online != Some(false))
        })
    }

    fn bulbs_on_count(&self) -> usize {
        let active_idx = self.cfg.active_bulb_index;
        self.cfg
            .bulbs
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                if *i == active_idx {
                    self.bulb.power && self.bulb.online != Some(false)
                } else {
                    let k = bulb_state_key(b, *i);
                    self.bulb_states
                        .get(&k)
                        .is_some_and(|st| st.power && st.online != Some(false))
                }
            })
            .count()
    }

    fn ble_status_for_bulb(&self, idx: usize) -> (Option<bool>, Option<i16>, Option<bool>) {
        let Some(b) = self.cfg.bulbs.get(idx) else {
            return (None, None, None);
        };
        let mac = normalize_mac(&b.ble_mac);
        let (reach, rssi) = if mac.is_empty() {
            (None, None)
        } else {
            match self.ble_reachable.get(&mac) {
                Some(&(r, rs)) => (Some(r), rs),
                None => (None, None),
            }
        };
        let key = bulb_state_key(b, idx);
        let ble_pwr = self.ble_power_confirmed.get(&key).copied();
        (reach, rssi, ble_pwr)
    }

    fn row_visual_status_at(&self, idx: usize) -> RowBadgeDisplay {
        let bs = self.bulb_state_at(idx);
        let (ble_reach, _, ble_pwr) = self.ble_status_for_bulb(idx);
        resolve_bulb_visual_status(
            &self.cfg.transport,
            bs.power,
            bs.online,
            ble_reach,
            ble_pwr,
            self.ble_probe_busy,
        )
    }

    fn bulb_state_at(&self, idx: usize) -> BulbState {
        if idx == self.cfg.active_bulb_index {
            return self.bulb.clone();
        }
        if let Some(b) = self.cfg.bulbs.get(idx) {
            let k = bulb_state_key(b, idx);
            if let Some(st) = self.bulb_states.get(&k) {
                return st.clone();
            }
        }
        BulbState::initial()
    }

    fn active_group_indices(&self) -> Option<Vec<usize>> {
        if let MainView::GroupControl(ref indices) = self.view {
            let len = self.cfg.bulbs.len();
            let valid: Vec<usize> = indices.iter().copied().filter(|&i| i < len).collect();
            if valid.len() >= 2 {
                return Some(valid);
            }
        }
        None
    }

    fn selected_group_indices(&self) -> Vec<usize> {
        let len = self.cfg.bulbs.len();
        self.selected_bulbs.iter().copied().filter(|&i| i < len).collect()
    }

    fn effective_tray_target(&self) -> DispatchTarget {
        if self.cfg.bulbs.len() < 2 {
            return DispatchTarget::SingleIndex(self.cfg.active_bulb_index);
        }
        match self.tray_target {
            TrayTargetMode::AllBulbs => DispatchTarget::AllConfigured,
            TrayTargetMode::SelectedGroup => {
                let sel = self.selected_group_indices();
                if sel.len() >= 2 {
                    DispatchTarget::SelectedIndices(sel)
                } else {
                    DispatchTarget::SingleIndex(self.cfg.active_bulb_index)
                }
            }
            TrayTargetMode::ActiveBulb => DispatchTarget::SingleIndex(self.cfg.active_bulb_index),
        }
    }

    fn home_visible_indices(&self) -> Vec<usize> {
        self.cfg.visible_bulb_indices_for_via(&self.cfg.transport)
    }

    fn group_override_count(&self) -> usize {
        let Some(indices) = self.active_group_indices() else {
            return 0;
        };
        indices
            .into_iter()
            .filter(|&i| {
                self.cfg
                    .bulbs
                    .get(i)
                    .is_some_and(|b| !BulbEntry::normalize_via_override(&b.group_via_override).is_empty())
            })
            .count()
    }

    fn prune_selection_and_scroll(&mut self) {
        let len = self.cfg.bulbs.len();
        let visible = self.home_visible_indices();
        self.selected_bulbs.retain(|i| *i < len && visible.contains(i));
        if let Some(ri) = self.renaming_bulb_idx {
            if ri >= len || !visible.contains(&ri) {
                self.renaming_bulb_idx = None;
            }
        }
        let max_scroll = visible.len().saturating_sub(HOME_VISIBLE_ROWS);
        if self.home_scroll > max_scroll {
            self.home_scroll = max_scroll;
        }
        if let MainView::GroupControl(ref mut indices) = self.view {
            indices.retain(|&i| i < len);
            if indices.len() < 2 {
                self.view = MainView::Home;
                self.cfg.control_all_bulbs = false;
            }
        }
        if len < 2 || (self.tray_target == TrayTargetMode::SelectedGroup && self.selected_bulbs.len() < 2) {
            self.tray_target = TrayTargetMode::ActiveBulb;
        }
    }

    fn effective_detail_profile(&self) -> DeviceProfile {
        if let Some(indices) = self.active_group_indices() {
            let mut merged = DeviceProfile {
                has_white_bright: false,
                has_white_temp: false,
                has_colour: false,
                has_scene: false,
                has_countdown: false,
                has_dnd: false,
                ..DeviceProfile::default()
            };
            let mut any = false;
            for idx in indices {
                if let Some(b) = self.cfg.bulbs.get(idx) {
                    any = true;
                    merged.has_white_bright |= b.profile.has_white_bright;
                    merged.has_white_temp |= b.profile.has_white_temp;
                    merged.has_colour |= b.profile.has_colour;
                    merged.has_scene |= b.profile.has_scene;
                    merged.has_countdown |= b.profile.has_countdown;
                    merged.has_dnd |= b.profile.has_dnd;
                }
            }
            if any {
                return merged;
            }
        }
        self.cfg.profile.clone()
    }

    fn push_log(&mut self, line: String) -> (usize, String) {
        let rec = crate::diagnostics::LogEntry::from_raw(&line);
        let gui_line = rec.format_gui_line();
        self.logs.push(gui_line);
        self.log_entries.push(rec);
        let max_lines = crate::diagnostics::MAX_ACTIVITY_LOG_LINES;
        if self.logs.len() > max_lines {
            let excess = self.logs.len() - max_lines;
            self.logs.drain(0..excess);
        }
        if self.log_entries.len() > max_lines {
            let excess = self.log_entries.len() - max_lines;
            self.log_entries.drain(0..excess);
        }
        (self.h_log, self.logs.join("\r\n"))
    }
}

thread_local! {
    static UI: RefCell<Option<GuiState>> = const { RefCell::new(None) };
}

/// Pure scale-percentage calculation against monitor work area + window chrome + system DPI.
/// Always fits the expanded height (`BASE_H`) so toggling the Activity Log never overflows the screen.
pub(super) fn compute_auto_scale_pct(
    work_w: i32,
    work_h: i32,
    chrome_w: i32,
    chrome_h: i32,
    system_dpi: u32,
) -> u32 {
    let dpi = system_dpi.max(96);
    let sc_pct = ((dpi * 100 + 48) / 96).clamp(90, 200);
    let max_cw = (work_w - chrome_w - 24).max(540);
    let max_ch = (work_h - chrome_h - 24).max(400);
    let fit_w = ((max_cw as i64 * 100) / BASE_W as i64) as u32;
    let fit_h = ((max_ch as i64 * 100) / BASE_H as i64) as u32;
    sc_pct.min(fit_w).min(fit_h).clamp(72, 200)
}

/// Pure clamping helper that keeps a top-left `(x, y)` inside `wa` without ever letting
/// a window get pushed off-screen or stranded behind a top/left/bottom/right taskbar.
pub(super) fn clamp_rect_to_work_area(x: i32, y: i32, w: i32, h: i32, wa: RECT) -> (i32, i32) {
    let max_x = (wa.right - w).max(wa.left);
    let max_y = (wa.bottom - h).max(wa.top);
    (x.clamp(wa.left, max_x), y.clamp(wa.top, max_y))
}

/// Resolves the work area (`rcWork`, excluding taskbar) of the monitor hosting `hwnd`,
/// falling back cleanly to the primary monitor work area if `hwnd` is null or unavailable.
pub(super) unsafe fn monitor_work_area_for_window(hwnd: HWND) -> RECT {
    let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    let hmon = if !hwnd.is_null() {
        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    } else {
        ptr::null_mut()
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as DWORD,
        ..Default::default()
    };
    if !hmon.is_null() && GetMonitorInfoW(hmon, &mut mi) != 0 {
        wa = mi.rcWork;
    } else {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
    }
    wa
}

/// Ensures an existing top-level window remains inside its nearest monitor's work area
/// (prevents windows stranded off-screen after unplugging an external display or changing resolution).
pub(super) unsafe fn clamp_window_to_monitor_work_area(hwnd: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed)
        || hwnd.is_null()
        || IsWindow(hwnd) == 0
        || IsIconic(hwnd) != 0
    {
        return;
    }
    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr) == 0 {
        return;
    }
    let w = (wr.right - wr.left).max(1);
    let h = (wr.bottom - wr.top).max(1);
    let wa = monitor_work_area_for_window(hwnd);
    let (nx, ny) = clamp_rect_to_work_area(wr.left, wr.top, w, h, wa);
    if nx != wr.left || ny != wr.top {
        MoveWindow(hwnd, nx, ny, w, h, 1);
    }
}

fn compute_window_layout_with_height(style: DWORD, client_h_base: i32) -> (u32, i32, i32, i32, i32) {
    compute_window_layout_for_scale(style, client_h_base, None)
}

fn compute_window_layout_for_scale(
    style: DWORD,
    client_h_base: i32,
    forced_scale: Option<u32>,
) -> (u32, i32, i32, i32, i32) {
    unsafe {
        let mut wa = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut RECT as *mut c_void, 0);
        let work_w = (wa.right - wa.left).max(640);
        let work_h = (wa.bottom - wa.top).max(480);
        let dpi = get_system_dpi().max(96);

        let scale = if let Some(forced) = forced_scale {
            forced.clamp(75, 200)
        } else {
            let init_pct = ((dpi * 100 + 48) / 96).clamp(90, 200);
            // Always compute scale against the full expanded height BASE_H so toggling the log panel
            // never alters DPI scale or overflows the screen when expanding.
            let mut rc = RECT { left: 0, top: 0, right: sc(BASE_W, init_pct), bottom: sc(BASE_H, init_pct) };
            adjust_window_rect_for_dpi(&mut rc, style, 0, dpi);
            let chrome_w = (rc.right - rc.left) - sc(BASE_W, init_pct);
            let chrome_h = (rc.bottom - rc.top) - sc(BASE_H, init_pct);
            compute_auto_scale_pct(work_w, work_h, chrome_w, chrome_h, dpi)
        };

        let mut final_rc = RECT { left: 0, top: 0, right: sc(BASE_W, scale), bottom: sc(client_h_base, scale) };
        adjust_window_rect_for_dpi(&mut final_rc, style, 0, dpi);
        let win_w = final_rc.right - final_rc.left;
        let win_h = final_rc.bottom - final_rc.top;
        let (win_x, win_y) = clamp_rect_to_work_area(
            wa.left + (work_w - win_w) / 2,
            wa.top + (work_h - win_h) / 2,
            win_w,
            win_h,
            wa,
        );
        (scale, win_x, win_y, win_w, win_h)
    }
}

/// Computes a centered, monitor-work-area-clamped outer rect `(x, y, win_w, win_h)` for any subwindow.
pub(super) unsafe fn subwindow_centered_rect(
    owner: HWND,
    base_w: i32,
    base_h: i32,
    style: DWORD,
) -> (i32, i32, i32, i32) {
    let p = G_SCALE_PCT.load(Ordering::Acquire);
    let dpi = get_dpi_for_window(owner);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: sc(base_w, p),
        bottom: sc(base_h, p),
    };
    adjust_window_rect_for_dpi(&mut rc, style, 0, dpi);
    let win_w = rc.right - rc.left;
    let win_h = rc.bottom - rc.top;

    let wa = monitor_work_area_for_window(owner);
    let work_w = (wa.right - wa.left).max(1);
    let work_h = (wa.bottom - wa.top).max(1);
    let (x, y) = clamp_rect_to_work_area(
        wa.left + (work_w - win_w) / 2,
        wa.top + (work_h - win_h) / 2,
        win_w,
        win_h,
        wa,
    );
    (x, y, win_w, win_h)
}

/// During `--ui-audit --scale=<pct>`, lift Win32's default monitor max-track clamp so `150%` DPI
/// audits never get truncated by a small headless CI virtual display.
pub(super) unsafe fn allow_audit_minmaxinfo(lparam: LPARAM) -> bool {
    if !G_AUDIT_MODE.load(Ordering::Relaxed) || lparam == 0 {
        return false;
    }
    let mmi = &mut *(lparam as *mut MINMAXINFO);
    mmi.ptMaxTrackSize.x = 4096;
    mmi.ptMaxTrackSize.y = 4096;
    mmi.ptMaxSize.x = 4096;
    mmi.ptMaxSize.y = 4096;
    true
}

/// Intercepts ENTER in numeric/text fields before TranslateMessage -> zero Windows error beep
unsafe fn handle_enter_key(focused: HWND) -> bool {
    if focused.is_null() {
        return false;
    }
    let f = focused as usize;
    if f == G_ADV_SSID.load(Ordering::Acquire)
        || f == G_ADV_PWD.load(Ordering::Acquire)
        || f == G_ADV_MAC.load(Ordering::Acquire)
        || f == G_ADV_UUID.load(Ordering::Acquire)
        || f == G_ADV_TOK.load(Ordering::Acquire)
    {
        autosave_adv_fields(true);
        return true;
    }
    if f == G_CL_ENDPOINT.load(Ordering::Acquire) {
        apply_cloud_endpoint_edit(true);
        return true;
    }
    if f == G_CL_REG.load(Ordering::Acquire)
        || f == G_CL_ID.load(Ordering::Acquire)
        || f == G_CL_SEC.load(Ordering::Acquire)
        || f == G_CL_UID.load(Ordering::Acquire)
    {
        autosave_cloud_fields(true);
        return true;
    }
    if f == G_QR_EDIT_CID.load(Ordering::Acquire)
        || f == G_QR_EDIT_SCH.load(Ordering::Acquire)
        || f == G_QR_EDIT_DEVID.load(Ordering::Acquire)
    {
        autosave_qr_fields(true);
        return true;
    }
    if f == G_QR_EDIT_UC.load(Ordering::Acquire) {
        autosave_qr_fields(false);
        let qhw = G_QR_HWND.load(Ordering::Acquire) as HWND;
        if !qhw.is_null() {
            PostMessageW(qhw, WM_COMMAND, ID_QR_BTN_MINT as WPARAM, 0);
            return true;
        }
    }
    if f == G_ENG_TARIFF.load(Ordering::Acquire)
        || f == G_ENG_WATTS.load(Ordering::Acquire)
        || f == G_ENG_STANDBY.load(Ordering::Acquire)
    {
        let ehw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
        if !ehw.is_null() && IsWindow(ehw) != 0 {
            PostMessageW(ehw, WM_COMMAND, ID_ENG_BTN_SAVE_CAL as WPARAM, 0);
            return true;
        }
    }
    if f == G_CT_RENAME.load(Ordering::Acquire) {
        let chw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
        if !chw.is_null() && IsWindow(chw) != 0 {
            PostMessageW(chw, WM_COMMAND, ID_CT_BTN_RENAME as WPARAM, 0);
            return true;
        }
    }
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() {
        let is_home_rename = UI.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|s| f == s.h_home_rename_edit && s.renaming_bulb_idx.is_some())
        });
        if is_home_rename {
            commit_home_rename(main_hw, true);
            return true;
        }
        let is_main_cfg = UI.with(|c| {
            let g = c.borrow();
            let st = match g.as_ref() { Some(s) => s, None => return false };
            f == st.h_ip || f == st.h_devid || f == st.h_localkey
        });
        if is_main_cfg {
            autosave_main_fields(true);
            return true;
        }
        let act = UI.with(|c| {
            let g = c.borrow();
            let st = g.as_ref()?;
            if f == st.h_bright {
                Some(ID_ACT_APPLY_BRIGHT)
            } else if f == st.h_temp {
                Some(ID_BTN_APPLY_WHITE)
            } else if f == st.h_timer {
                Some(ID_BTN_SET_TIMER)
            } else if f == st.h_raw_id || f == st.h_raw_val {
                Some(ID_BTN_SEND_RAW)
            } else {
                None
            }
        });
        if let Some(cmd_id) = act {
            PostMessageW(main_hw, WM_COMMAND, cmd_id as WPARAM, 0);
            return true;
        }
    }
    false
}

pub fn parse_ui_audit_arg<I>(args: I) -> Option<std::path::PathBuf>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg == "--ui-audit" {
            let next = it.next().filter(|s| !s.trim().is_empty() && !s.starts_with('-'));
            return Some(std::path::PathBuf::from(
                next.unwrap_or_else(|| "smartbulb_ui_audit.json".to_string()),
            ));
        }
        if let Some(rest) = arg.strip_prefix("--ui-audit=") {
            let p = rest.trim();
            return Some(std::path::PathBuf::from(if p.is_empty() {
                "smartbulb_ui_audit.json"
            } else {
                p
            }));
        }
    }
    None
}

pub fn parse_start_in_tray_arg<I>(args: I) -> bool
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .any(|a| a.eq_ignore_ascii_case("--tray") || a.eq_ignore_ascii_case("tray"))
}

struct ComStaGuard(bool);
impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct OwnedHandleGuard(HANDLE);
impl Drop for OwnedHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Parses `--scale=<pct>` (or `--scale <pct>`) for deterministic `--ui-audit` runs (default `100`).
pub fn parse_audit_scale_arg<I>(args: I) -> u32
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let raw = arg
            .strip_prefix("--scale=")
            .map(str::to_string)
            .or_else(|| if arg == "--scale" { it.next() } else { None });
        if let Some(v) = raw {
            if let Ok(pct) = v.trim().trim_end_matches('%').parse::<u32>() {
                return pct.clamp(75, 200);
            }
        }
    }
    100
}

/// Parses optional `--lang=<auto|en|pt-br>` (or `--lang <val>`) override for `--demo` / testing.
pub fn parse_lang_arg<I>(args: I) -> Option<String>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let raw = arg
            .strip_prefix("--lang=")
            .map(str::to_string)
            .or_else(|| if arg == "--lang" { it.next() } else { None });
        if let Some(v) = raw {
            let norm = i18n::normalize_language_pref(&v);
            return Some(norm.to_string());
        }
    }
    None
}

/// Refreshes active localized window titles, accessible owner-drawn button labels, and repaints
/// every open window live without restarting the app.
pub(super) unsafe fn refresh_all_windows_language() {
    unsafe extern "system" fn sync_btn_text_cb(child: HWND, _lp: LPARAM) -> BOOL {
        let mut cls = [0u16; 32];
        let n = GetClassNameW(child, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
        if String::from_utf16_lossy(&cls[..n]).eq_ignore_ascii_case("Button") {
            let id = GetDlgCtrlID(child);
            if id > 0 {
                let lbl = dynamic_button_label(id as u16)
                    .unwrap_or_else(|| button_style(id as u16).1.to_string());
                if !lbl.is_empty() {
                    let w = to_wide(&lbl);
                    SetWindowTextW(child, w.as_ptr());
                }
            }
        }
        1
    }

    let main_hw_title = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw_title.is_null() && IsWindow(main_hw_title) != 0 {
        let wt = to_wide(&format!(
            "SmartBulb-LAN v{} — {}",
            env!("CARGO_PKG_VERSION"),
            t(TextKey::MainWinTitleSuffix)
        ));
        SetWindowTextW(main_hw_title, wt.as_ptr());
    }
    let about_hw = G_ABOUT_HWND.load(Ordering::Acquire) as HWND;
    if !about_hw.is_null() && IsWindow(about_hw) != 0 {
        let wt = to_wide(t(TextKey::AboutWinTitle));
        SetWindowTextW(about_hw, wt.as_ptr());
        sync_about_lang_combo(about_hw);
    }
    let eng_hw = G_ENERGY_HWND.load(Ordering::Acquire) as HWND;
    if !eng_hw.is_null() && IsWindow(eng_hw) != 0 {
        let wt = to_wide(t(TextKey::EngWinTitle));
        SetWindowTextW(eng_hw, wt.as_ptr());
        sync_energy_window_targets();
    }
    let ct_hw = G_CLOUD_TOOLS_HWND.load(Ordering::Acquire) as HWND;
    if !ct_hw.is_null() && IsWindow(ct_hw) != 0 {
        let wt = to_wide(t(TextKey::CtWinTitle));
        SetWindowTextW(ct_hw, wt.as_ptr());
    }
    let ai_hw = G_AI_AUTH_HWND.load(Ordering::Acquire) as HWND;
    if !ai_hw.is_null() && IsWindow(ai_hw) != 0 {
        let wt = to_wide(t(TextKey::AiAuthWinTitle));
        SetWindowTextW(ai_hw, wt.as_ptr());
        sync_ai_auth_combos(ai_hw);
    }
    for (atom, key) in [
        (&G_CLOUD_HWND, TextKey::CloudWinTitle),
        (&G_ADV_HWND, TextKey::AdvWinTitle),
        (&G_QR_HWND, TextKey::QrWinTitle),
        (&G_ROUTES_HWND, TextKey::RoutesWinTitle),
    ] {
        let sw = atom.load(Ordering::Acquire) as HWND;
        if !sw.is_null() && IsWindow(sw) != 0 {
            let wt = to_wide(t(key));
            SetWindowTextW(sw, wt.as_ptr());
        }
    }
    refresh_help_window_content();

    let atoms = [
        &G_MAIN_HWND,
        &G_HELP_HWND,
        &G_CLOUD_HWND,
        &G_QR_HWND,
        &G_ADV_HWND,
        &G_ABOUT_HWND,
        &G_AI_AUTH_HWND,
        &G_ROUTES_HWND,
        &G_CLOUD_TOOLS_HWND,
        &G_ENERGY_HWND,
        &G_FLYOUT_HWND,
    ];
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW;
    for atom in atoms {
        let hw = atom.load(Ordering::Acquire) as HWND;
        if !hw.is_null() && IsWindow(hw) != 0 {
            let _ = EnumChildWindows(hw, Some(sync_btn_text_cb), 0);
            let _ = RedrawWindow(hw, ptr::null(), ptr::null_mut(), flags);
        }
    }
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() && IsWindow(main_hw) != 0 {
        tray_sync_from_state(main_hw);
    }
}

/// Parses optional `--capture-dir=<dir>` strictly for offline `--ui-audit` visual inspection.
pub fn parse_audit_capture_dir_arg<I>(args: I) -> Option<std::path::PathBuf>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let raw = arg
            .strip_prefix("--capture-dir=")
            .map(str::to_string)
            .or_else(|| if arg == "--capture-dir" { it.next() } else { None });
        if let Some(v) = raw {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(std::path::PathBuf::from(trimmed));
            }
        }
    }
    None
}

pub fn run_gui() -> i32 {
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if ai_consent::parse_trace_arg(cli_args.clone()) {
        crate::trace::enable_extended_tracing();
    }
    if let Some(lang_pref) = parse_lang_arg(cli_args.clone()) {
        i18n::set_active_lang_from_config(&lang_pref);
        G_LANG_OVERRIDE.store(true, Ordering::Release);
    }
    if let Some(out_path) = parse_ui_audit_arg(cli_args.clone()) {
        let forced_scale = parse_audit_scale_arg(cli_args.clone());
        let cap_dir = parse_audit_capture_dir_arg(cli_args);
        return run_ui_audit(&out_path, forced_scale, cap_dir);
    }
    let demo_mode = ai_consent::parse_demo_arg(cli_args.clone());
    let start_in_tray = !demo_mode && parse_start_in_tray_arg(cli_args.clone());
    let request_ai_auth = parse_agent_bridge_arg(cli_args.clone());
    let ai_tier = ai_consent::parse_ai_tier_arg(cli_args.clone());
    let ai_ttl = ai_consent::parse_ai_ttl_arg(cli_args);
    if demo_mode {
        G_DEMO_MODE.store(true, Ordering::Release);
        crate::sim_bulb::set_demo_network_sandbox(true);
        crate::energy::set_energy_audit_mode(true);
        let _ = crate::sim_bulb::start_global_demo_lab();
    }
    // Zero-Exception security invariant: neither real mode nor `--demo` ever auto-activates the
    // AI bridge or writes any `.tok` file; the Named Pipe stays OFF until human 2FA consent!
    unsafe {
        let co_hr = CoInitializeEx(
            ptr::null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        );
        let _com_guard = ComStaGuard(co_hr >= 0);

        enable_best_dpi_awareness();
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
            dwICC: 0x0000_FFFF,
        };
        InitCommonControlsEx(&icc);

        let cls_name = to_wide(if demo_mode {
            "SmartBulbLanDemoWinClass"
        } else {
            MAIN_WIN_CLASS_NAME
        });

        // Atomic single-instance guard via named kernel mutex (always BEFORE any AI request!).
        // V5: Both production AND `--demo` use a single-instance mutex so repeated `gui launch --demo`
        // calls focus/prompt the existing demo window instead of spawning duplicate windows.
        let mutex_name = to_wide(if demo_mode {
            "Local\\SmartBulbLAN_DemoInstance"
        } else {
            "Local\\SmartBulbLAN_SingleInstance"
        });
        let _mutex_guard = {
            let h_mutex = CreateMutexW(ptr::null_mut(), 0, mutex_name.as_ptr());
            let already_running = !h_mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
            if already_running {
                for _ in 0..15 {
                    let existing = FindWindowW(cls_name.as_ptr(), ptr::null());
                    if !existing.is_null() && IsWindow(existing) != 0 {
                        if request_ai_auth {
                            let _ = PostMessageW(
                                existing,
                                WM_APP_AI_REQUEST,
                                ai_tier as WPARAM,
                                ai_ttl.unwrap_or(0) as LPARAM,
                            );
                        } else if !start_in_tray {
                            let _ = PostMessageW(existing, WM_APP_SHOW_MAIN, 0, 0);
                        }
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let _ = OwnedHandleGuard(h_mutex);
                return 0;
            }
            let existing = FindWindowW(cls_name.as_ptr(), ptr::null());
            if !existing.is_null() && IsWindow(existing) != 0 {
                if request_ai_auth {
                    let _ = PostMessageW(
                        existing,
                        WM_APP_AI_REQUEST,
                        ai_tier as WPARAM,
                        ai_ttl.unwrap_or(0) as LPARAM,
                    );
                } else if !start_in_tray {
                    let _ = PostMessageW(existing, WM_APP_SHOW_MAIN, 0, 0);
                }
                let _ = OwnedHandleGuard(h_mutex);
                return 0;
            }
            Some(OwnedHandleGuard(h_mutex))
        };

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let init_h = if demo_mode || load_config().show_log { BASE_H } else { BASE_H_COMPACT };
        let (scale_pct, win_x, win_y, win_w, win_h) = compute_window_layout_with_height(style, init_h);
        G_SCALE_PCT.store(scale_pct, Ordering::Release);

        let hinst = GetModuleHandleW(ptr::null());
        let (app_icon, app_icon_sm) = get_app_icon_pair();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: app_icon,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: cls_name.as_ptr(),
            hIconSm: app_icon_sm,
        };
        if RegisterClassExW(&wc) == 0 {
            return 1;
        }

        let title = to_wide(&if demo_mode {
            format!(
                "SmartBulb-LAN v{} [DEMO LAB] — Virtual Tuya v3.5 Bulbs (127.0.0.1)",
                env!("CARGO_PKG_VERSION")
            )
        } else {
            format!(
                "SmartBulb-LAN v{} — {}",
                env!("CARGO_PKG_VERSION"),
                t(TextKey::MainWinTitleSuffix)
            )
        });
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            style,
            win_x,
            win_y,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if hwnd.is_null() {
            return 1;
        }
        G_MAIN_HWND.store(hwnd as usize, Ordering::Release);

        apply_window_theme_chrome(hwnd);

        if !start_in_tray || !tray_hide_window(hwnd, false) {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
        if request_ai_auth {
            let _ = PostMessageW(
                hwnd,
                WM_APP_AI_REQUEST,
                ai_tier as WPARAM,
                ai_ttl.unwrap_or(0) as LPARAM,
            );
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN && handle_enter_key(msg.hwnd) {
                continue;
            }
            if msg.message == WM_KEYDOWN && handle_gui_shortcut_keydown(hwnd, msg.hwnd, msg.wParam) {
                continue;
            }
            if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE {
                let active_win = GetActiveWindow();
                let fly_hw = G_FLYOUT_HWND.load(Ordering::Acquire) as HWND;
                if !fly_hw.is_null() && active_win == fly_hw {
                    close_tray_flyout();
                    continue;
                }
                let mut closed_sub = false;
                for atom in [
                    &G_CLOUD_TOOLS_HWND,
                    &G_ENERGY_HWND,
                    &G_HELP_HWND,
                    &G_ABOUT_HWND,
                    &G_AI_AUTH_HWND,
                    &G_CLOUD_HWND,
                    &G_QR_HWND,
                    &G_ADV_HWND,
                    &G_ROUTES_HWND,
                ] {
                    let shw = atom.load(Ordering::Acquire) as HWND;
                    if !shw.is_null() && active_win == shw {
                        SendMessageW(shw, WM_CLOSE, 0, 0);
                        closed_sub = true;
                        break;
                    }
                }
                if closed_sub {
                    continue;
                }
                let is_ren = UI.with(|c| {
                    c.borrow()
                        .as_ref()
                        .is_some_and(|s| (msg.hwnd as usize) == s.h_home_rename_edit && s.renaming_bulb_idx.is_some())
                });
                if is_ren {
                    cancel_home_rename(hwnd);
                    continue;
                }
                if active_win == hwnd {
                    let in_detail = UI.with(|c| {
                        c.borrow()
                            .as_ref()
                            .is_some_and(|s| s.view != MainView::Home && !s.busy)
                    });
                    if in_detail {
                        PostMessageW(hwnd, WM_COMMAND, ID_BTN_BACK_HOME as WPARAM, 0);
                        continue;
                    }
                }
            }
            let active = GetActiveWindow();
            if !active.is_null() && IsDialogMessageW(active, &mut msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        0
    }
}

unsafe fn create_font(height: i32, weight: i32, face: &str) -> HFONT {
    let wface = to_wide(face);
    CreateFontW(
        height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, wface.as_ptr(),
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_child(
    parent: HWND,
    class: &str,
    text: &str,
    style: DWORD,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: u16,
    font: HFONT,
) -> HWND {
    // Expose real accessible button labels to Windows UI Automation / screen readers (NVDA, Narrator)
    // even for BS_OWNERDRAW buttons whose visuals are painted via WM_DRAWITEM.
    let eff_text = if class == "BUTTON" && text.is_empty() {
        button_style(id).1
    } else {
        text
    };
    let wcls = to_wide(class);
    let wtxt = to_wide(eff_text);
    let ctrl = CreateWindowExW(
        0,
        wcls.as_ptr(),
        wtxt.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        id as usize as HMENU,
        GetModuleHandleW(ptr::null()),
        ptr::null_mut(),
    );
    if !ctrl.is_null() && !font.is_null() {
        SendMessageW(ctrl, WM_SETFONT, font as WPARAM, 1);
    }
    if !ctrl.is_null() {
        apply_child_native_theme(ctrl);
        if class.eq_ignore_ascii_case("BUTTON") && (style & BS_OWNERDRAW) != 0 {
            attach_button_hover_subclass(ctrl);
        } else if class.eq_ignore_ascii_case("msctls_trackbar32") {
            attach_slider_paint_subclass(ctrl);
        }
    }
    ctrl
}

unsafe fn create_tooltip_window(parent: HWND, scale_pct: u32) -> HWND {
    let cls = to_wide("tooltips_class32");
    let h_tip = CreateWindowExW(
        WS_EX_TOPMOST,
        cls.as_ptr(),
        ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        parent,
        ptr::null_mut(),
        GetModuleHandleW(ptr::null()),
        ptr::null_mut(),
    );
    if !h_tip.is_null() {
        SendMessageW(h_tip, TTM_SETMAXTIPWIDTH, 0, sc(380, scale_pct) as LPARAM);
        SendMessageW(h_tip, TTM_SETDELAYTIME, TTDT_INITIAL, 250);
        SendMessageW(h_tip, TTM_SETDELAYTIME, TTDT_AUTOPOP, 15000);
    }
    h_tip
}

unsafe fn add_tooltip(h_tip: HWND, parent: HWND, ctrl: HWND, text: &str) {
    if h_tip.is_null() || ctrl.is_null() {
        return;
    }
    let mut wtxt = to_wide(text);
    // Use TTTOOLINFOW_V2_SIZE (omitting lpReserved) so TTM_ADDTOOLW succeeds on both ComCtl32 v5 and v6.
    let v2_size = (std::mem::size_of::<TTTOOLINFOW>() - std::mem::size_of::<*mut c_void>()) as UINT;
    let mut ti = TTTOOLINFOW {
        cbSize: v2_size,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: parent,
        uId: ctrl as usize,
        rect: RECT::default(),
        hinst: ptr::null_mut(),
        lpszText: wtxt.as_mut_ptr(),
        lParam: 0,
        lpReserved: ptr::null_mut(),
    };
    SendMessageW(h_tip, TTM_ADDTOOLW, 0, &mut ti as *mut TTTOOLINFOW as LPARAM);
}

unsafe fn read_edit_string_raw(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let cap = (len as usize).min(65_536);
    let mut buf = vec![0u16; cap + 1];
    let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
    let slice_len = got.min(cap);
    from_wide_slice(&buf[..slice_len])
}

unsafe fn read_edit_string(hwnd: HWND) -> String {
    read_edit_string_raw(hwnd).trim().to_string()
}

unsafe fn set_edit_string(hwnd_raw: usize, text: &str) {
    if hwnd_raw != 0 {
        let w = to_wide(text);
        SetWindowTextW(hwnd_raw as HWND, w.as_ptr());
    }
}

unsafe fn set_slider_pos(hwnd_raw: usize, val: u32) {
    if hwnd_raw != 0 {
        let hw = hwnd_raw as HWND;
        SendMessageW(hw, TBM_SETPOS, 1, val as LPARAM);
        InvalidateRect(hw, ptr::null(), 0);
    }
}

unsafe fn sync_log_control(h_log_raw: usize, full: &str) {
    let h = h_log_raw as HWND;
    if !h.is_null() {
        let w = to_wide(full);
        SetWindowTextW(h, w.as_ptr());
        let len_utf16 = w.len().saturating_sub(1) as WPARAM;
        SendMessageW(h, EM_SETSEL, len_utf16, len_utf16 as LPARAM);
        SendMessageW(h, EM_SCROLLCARET, 0, 0);
    }
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() {
        let log_hidden = UI.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(|s| !s.cfg.show_log)).unwrap_or(false));
        if log_hidden {
            InvalidateRect(main_hw, ptr::null(), 0);
        }
    }
}

unsafe fn set_buttons_enabled(handles: &[usize], enabled: bool) {
    let b = if enabled { 1 } else { 0 };
    for &h in handles {
        if h != 0 {
            EnableWindow(h as HWND, b);
        }
    }
}

unsafe fn apply_profile_control_enables(
    prof: &DeviceProfile,
    bright_ctrls: &[usize],
    temp_ctrls: &[usize],
    colour_ctrls: &[usize],
    scene_ctrls: &[usize],
    timer_ctrls: &[usize],
) {
    set_buttons_enabled(bright_ctrls, prof.has_white_bright || prof.has_colour);
    set_buttons_enabled(temp_ctrls, prof.has_white_temp);
    set_buttons_enabled(colour_ctrls, prof.has_colour);
    set_buttons_enabled(scene_ctrls, prof.has_scene);
    set_buttons_enabled(timer_ctrls, prof.has_countdown);
}

fn read_form_config() -> AppConfig {
    let handles = UI.with(|cell| {
        let g = cell.borrow();
        let st = g.as_ref()?;
        Some((
            st.cfg.clone(),
            st.view == MainView::BulbControl,
            st.h_ip,
            st.h_devid,
            st.h_localkey,
            st.h_proto,
            st.h_via,
            st.h_sync,
        ))
    });
    let Some((mut cfg, in_single_detail, h_ip, h_id, h_lk, h_pr, h_via, h_sync)) = handles else {
        return AppConfig::default();
    };
    unsafe {
        if in_single_detail {
            cfg.ip = read_edit_string(h_ip as HWND);
            cfg.device_id = read_edit_string(h_id as HWND);
            cfg.local_key = read_edit_string_raw(h_lk as HWND);
            let pr_idx = SendMessageW(h_pr as HWND, CB_GETCURSEL, 0, 0);
            cfg.protocol_version = match pr_idx {
                1 => "3.5",
                2 => "3.4",
                3 => "3.3",
                _ => "auto",
            }
            .to_string();
        }
        let via_idx = SendMessageW(h_via as HWND, CB_GETCURSEL, 0, 0);
        cfg.transport = match via_idx {
            1 => "lan",
            2 => "qr",
            3 => "dev",
            4 => "ble",
            _ => "auto",
        }
        .to_string();
        let sync_idx = SendMessageW(h_sync as HWND, CB_GETCURSEL, 0, 0);
        cfg.sync_transport = match sync_idx {
            1 => "lan",
            2 => "qr",
            3 => "dev",
            4 => "ble",
            _ => "auto",
        }
        .to_string();

        let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
        if !adv_hw.is_null() && IsWindow(adv_hw) != 0 {
            cfg.ble_mac = read_edit_string(G_ADV_MAC.load(Ordering::Acquire) as HWND);
            cfg.uuid = read_edit_string(G_ADV_UUID.load(Ordering::Acquire) as HWND);
            cfg.wifi_ssid = read_edit_string_raw(G_ADV_SSID.load(Ordering::Acquire) as HWND);
            cfg.wifi_password = read_edit_string_raw(G_ADV_PWD.load(Ordering::Acquire) as HWND);
            cfg.wifi_token = read_edit_string(G_ADV_TOK.load(Ordering::Acquire) as HWND);
        }

        let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
        if !cl_hw.is_null() && IsWindow(cl_hw) != 0 {
            cfg.cloud_region = read_effective_cloud_region();
            cfg.cloud_access_id = read_edit_string(G_CL_ID.load(Ordering::Acquire) as HWND);
            cfg.cloud_access_secret = read_edit_string_raw(G_CL_SEC.load(Ordering::Acquire) as HWND);
            cfg.cloud_uid = read_edit_string(G_CL_UID.load(Ordering::Acquire) as HWND);
        }

        let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
        if !qr_hw.is_null() && IsWindow(qr_hw) != 0 {
            cfg.qr_client_id = read_edit_string(G_QR_EDIT_CID.load(Ordering::Acquire) as HWND);
            cfg.qr_schema = read_edit_string(G_QR_EDIT_SCH.load(Ordering::Acquire) as HWND);
            cfg.qr_user_code = read_edit_string(G_QR_EDIT_UC.load(Ordering::Acquire) as HWND);
            let sel = SendMessageW(G_QR_CMB_APP.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0);
            cfg.qr_app_scheme = if sel == 1 { "tuyaSmart" } else { "smartlife" }.to_string();
        }
    }
    cfg.sync_active_to_bulbs();
    cfg
}

/// Auto-saves main window technical connection fields (`IP`, `Device ID`, `Local Key`) whenever edited & committed.
unsafe fn autosave_main_fields(log_if_changed: bool) {
    let handles = UI.with(|cell| {
        let g = cell.borrow();
        let st = g.as_ref()?;
        if st.view != MainView::BulbControl {
            return None;
        }
        Some((st.hwnd, st.h_ip, st.h_devid, st.h_localkey))
    });
    let Some((hwnd_raw, h_ip, h_id, h_lk)) = handles else {
        return;
    };
    let new_ip = read_edit_string(h_ip as HWND);
    let new_id = read_edit_string(h_id as HWND);
    let new_lk = read_edit_string_raw(h_lk as HWND);

    let upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        let net_changed = st.cfg.ip != new_ip || st.cfg.device_id != new_id || st.cfg.local_key != new_lk;
        if !net_changed {
            return None;
        }
        tuya_lan::close_pooled_lan_for(&st.cfg.device_id);
        st.cfg.ip = new_ip;
        st.cfg.local_key = new_lk;
        let profile_reset = st.cfg.apply_device_id_change(new_id);
        st.cfg.sync_active_to_bulbs();
        maybe_save_config(&st.cfg);
        let log = if profile_reset {
            Some(st.push_log(
                "Device ID changed (auto-saved). Click [Sync Specs] to sync the new bulb's capabilities.".to_string(),
            ))
        } else if log_if_changed {
            Some(st.push_log("Connection settings auto-saved.".to_string()))
        } else {
            None
        };
        Some((
            st.busy,
            profile_reset,
            st.cfg.clone(),
            st.bright_ctrls.clone(),
            st.temp_ctrls.clone(),
            st.colour_ctrls.clone(),
            st.scene_ctrls.clone(),
            st.timer_ctrls.clone(),
            log,
        ))
    });
    if let Some((was_busy, profile_reset, cfg_snap, br_c, tp_c, col_c, scn_c, tmr_c, log)) = upd {
        if let Some((hl, txt)) = log {
            sync_log_control(hl, &txt);
        }
        if profile_reset && !was_busy {
            apply_profile_control_enables(&cfg_snap.profile, &br_c, &tp_c, &col_c, &scn_c, &tmr_c);
        }
        InvalidateRect(hwnd_raw as HWND, ptr::null(), 0);
        tray_sync_from_state(hwnd_raw as HWND);
    }
}

/// Auto-saves `Pair / BLE` subwindow fields (`Wi-Fi SSID/Password`, `BLE MAC`, `UUID`, `AP Token`).
unsafe fn autosave_adv_fields(log_if_changed: bool) {
    let adv_hw = G_ADV_HWND.load(Ordering::Acquire) as HWND;
    if adv_hw.is_null() || IsWindow(adv_hw) == 0 {
        return;
    }
    let mac = read_edit_string(G_ADV_MAC.load(Ordering::Acquire) as HWND);
    let uuid = read_edit_string(G_ADV_UUID.load(Ordering::Acquire) as HWND);
    let ssid = read_edit_string_raw(G_ADV_SSID.load(Ordering::Acquire) as HWND);
    let pwd = read_edit_string_raw(G_ADV_PWD.load(Ordering::Acquire) as HWND);
    let tok = read_edit_string(G_ADV_TOK.load(Ordering::Acquire) as HWND);

    let log_upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        let changed = st.cfg.ble_mac != mac
            || st.cfg.uuid != uuid
            || st.cfg.wifi_ssid != ssid
            || st.cfg.wifi_password != pwd
            || st.cfg.wifi_token != tok;
        if !changed {
            return None;
        }
        st.cfg.ble_mac = mac;
        st.cfg.uuid = uuid;
        st.cfg.wifi_ssid = ssid;
        st.cfg.wifi_password = pwd;
        st.cfg.wifi_token = tok;
        maybe_save_config(&st.cfg);
        if log_if_changed {
            Some(st.push_log("BLE / Wi-Fi settings auto-saved.".to_string()))
        } else {
            None
        }
    });
    if let Some((hl, txt)) = log_upd {
        sync_log_control(hl, &txt);
    }
}

/// Auto-saves `Tuya Developer (BYOK)` subwindow fields (`Region / Endpoint`, `Access ID`, `Access Secret`, `UID`).
unsafe fn autosave_cloud_fields(log_if_changed: bool) {
    let cl_hw = G_CLOUD_HWND.load(Ordering::Acquire) as HWND;
    if cl_hw.is_null() || IsWindow(cl_hw) == 0 {
        return;
    }
    let reg = read_effective_cloud_region();
    let acc_id = read_edit_string(G_CL_ID.load(Ordering::Acquire) as HWND);
    let acc_sec = read_edit_string_raw(G_CL_SEC.load(Ordering::Acquire) as HWND);
    let uid = read_edit_string(G_CL_UID.load(Ordering::Acquire) as HWND);

    let log_upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        let reg_changed = st.cfg.cloud_region != reg;
        let creds_changed = st.cfg.cloud_access_id != acc_id
            || st.cfg.cloud_access_secret != acc_sec
            || st.cfg.cloud_uid != uid;
        if !reg_changed && !creds_changed {
            return None;
        }
        if st.cfg.cloud_access_id != acc_id || st.cfg.cloud_access_secret != acc_sec {
            G_CLOUD_DETECT_GEN.fetch_add(1, Ordering::AcqRel);
            if let Ok(mut det) = detected_regions_store().lock() {
                *det = None;
            }
        }
        st.cfg.cloud_region = reg.clone();
        st.cfg.cloud_access_id = acc_id;
        st.cfg.cloud_access_secret = acc_sec;
        st.cfg.cloud_uid = uid;
        maybe_save_config(&st.cfg);
        if log_if_changed {
            if reg_changed && !creds_changed {
                let (code, label, host) = tuya_cloud::describe_region_or_host(&reg);
                Some(st.push_log(format!(
                    "Tuya Developer server auto-saved: {label} ({code} -> https://{host})."
                )))
            } else {
                Some(st.push_log("Tuya Developer credentials auto-saved.".to_string()))
            }
        } else {
            None
        }
    });
    if let Some((hl, txt)) = log_upd {
        sync_log_control(hl, &txt);
    }
}

/// Auto-saves `QR Login (BYOC)` subwindow fields (`Client ID`, `Schema`, `User Code`, `App`, optional `Device ID`).
unsafe fn autosave_qr_fields(log_if_changed: bool) {
    let qr_hw = G_QR_HWND.load(Ordering::Acquire) as HWND;
    if qr_hw.is_null() || IsWindow(qr_hw) == 0 {
        return;
    }
    let cid = read_edit_string(G_QR_EDIT_CID.load(Ordering::Acquire) as HWND);
    let sch = read_edit_string(G_QR_EDIT_SCH.load(Ordering::Acquire) as HWND);
    let uc = read_edit_string(G_QR_EDIT_UC.load(Ordering::Acquire) as HWND);
    let sel = SendMessageW(G_QR_CMB_APP.load(Ordering::Acquire) as HWND, CB_GETCURSEL, 0, 0);
    let scheme = if sel == 1 { "tuyaSmart" } else { "smartlife" }.to_string();
    let target_dev = read_edit_string(G_QR_EDIT_DEVID.load(Ordering::Acquire) as HWND);

    let upd = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        let dev_changed = !target_dev.is_empty() && st.cfg.device_id != target_dev;
        let changed = st.cfg.qr_client_id != cid
            || st.cfg.qr_schema != sch
            || st.cfg.qr_user_code != uc
            || st.cfg.qr_app_scheme != scheme
            || dev_changed;
        if !changed {
            return None;
        }
        st.cfg.qr_client_id = cid;
        st.cfg.qr_schema = sch;
        st.cfg.qr_user_code = uc;
        st.cfg.qr_app_scheme = scheme;
        let sync_main_dev = if dev_changed {
            tuya_lan::close_pooled_lan();
            let _ = st.cfg.apply_device_id_change(target_dev.clone());
            Some((st.h_devid, target_dev))
        } else {
            None
        };
        maybe_save_config(&st.cfg);
        let log = if log_if_changed {
            Some(st.push_log("BYOC QR Login settings auto-saved.".to_string()))
        } else {
            None
        };
        Some((sync_main_dev, log))
    });
    if let Some((sync_main_dev, log)) = upd {
        if let Some((h_id, v)) = sync_main_dev {
            set_edit_string(h_id, &v);
        }
        if let Some((hl, txt)) = log {
            sync_log_control(hl, &txt);
        }
    }
}

fn spawn_worker<F>(label: &str, job: F)
where
    F: FnOnce() -> WorkOutcome + Send + 'static,
{
    if G_AUDIT_MODE.load(Ordering::Relaxed) {
        return;
    }
    let prep = UI.with(|cell| {
        let mut g = cell.borrow_mut();
        let st = g.as_mut()?;
        if st.busy {
            return None;
        }
        st.busy = true;
        st.busy_text = label.to_string();
        G_LIVE_SYNC_USER_BUSY.store(true, Ordering::Release);
        let (h_log, log_text) = st.push_log(format!("Running: {label}..."));
        Some((st.hwnd, st.action_btns.clone(), h_log, log_text))
    });
    let Some((hwnd_raw, btns, h_log, log_text)) = prep else {
        return;
    };
    unsafe {
        set_buttons_enabled(&btns, false);
        sync_log_control(h_log, &log_text);
        InvalidateRect(hwnd_raw as HWND, ptr::null(), 0);
        refresh_tray_flyout();
    }

    thread::spawn(move || {
        let out = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
            Ok(outcome) => outcome,
            Err(_) => WorkOutcome::log_only(vec![
                "INTERNAL ERROR: background worker panicked unexpectedly (UI state recovered).".to_string(),
            ]),
        };
        worker_out()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(out);
        unsafe {
            PostMessageW(hwnd_raw as HWND, WM_APP_WORK_DONE, 0, 0);
        }
    });
}

#[derive(Clone)]
pub(super) enum BulbCommand {
    Power(bool),
    White {
        bright_pct: u32,
        temp_pct: u32,
    },
    SmartBright {
        bright_pct: u32,
        fallback_temp: u32,
        fallback_scene: usize,
    },
    Color {
        r: u8,
        g: u8,
        b: u8,
        bright_pct: Option<u32>,
    },
    Scene {
        idx: usize,
        bright_pct: u32,
    },
    Timer {
        raw_mins: u32,
    },
    RawDp {
        dp_id: String,
        val: Value,
    },
}

struct BuiltCmd {
    dps: Map<String, Value>,
    rgb_opt: Option<(u8, u8, u8)>,
    pwr_opt: Option<bool>,
    mode_opt: Option<String>,
    bright_opt: Option<u32>,
    temp_opt: Option<u32>,
}

fn build_cmd_for_bulb(cmd: &BulbCommand, prof: &DeviceProfile, state: &BulbState) -> BuiltCmd {
    match cmd {
        BulbCommand::Power(on) => BuiltCmd {
            dps: build_power_dps_p(*on, prof),
            rgb_opt: None,
            pwr_opt: Some(*on),
            mode_opt: None,
            bright_opt: None,
            temp_opt: None,
        },
        BulbCommand::White { bright_pct, temp_pct } => BuiltCmd {
            dps: build_white_dps_p(*bright_pct, *temp_pct, prof),
            rgb_opt: None,
            pwr_opt: Some(true),
            mode_opt: Some("white".to_string()),
            bright_opt: Some(*bright_pct),
            temp_opt: Some(*temp_pct),
        },
        BulbCommand::SmartBright {
            bright_pct,
            fallback_temp,
            fallback_scene,
        } => {
            let pct = (*bright_pct).clamp(1, 100);
            if state.work_mode == "colour" && prof.has_colour {
                let (r, g, b) = state.rgb;
                BuiltCmd {
                    dps: build_color_dps_p(r, g, b, Some(pct), prof),
                    rgb_opt: Some((r, g, b)),
                    pwr_opt: Some(true),
                    mode_opt: Some("colour".to_string()),
                    bright_opt: Some(pct),
                    temp_opt: None,
                }
            } else if state.work_mode == "scene" && prof.has_scene {
                let idx = state.scene_index.unwrap_or(*fallback_scene);
                BuiltCmd {
                    dps: build_scene_dps_scaled(idx, pct, prof),
                    rgb_opt: None,
                    pwr_opt: Some(true),
                    mode_opt: Some("scene".to_string()),
                    bright_opt: Some(pct),
                    temp_opt: None,
                }
            } else {
                let tp = if state.online.is_some() {
                    state.temp_pct
                } else {
                    *fallback_temp
                };
                BuiltCmd {
                    dps: build_white_dps_p(pct, tp, prof),
                    rgb_opt: None,
                    pwr_opt: Some(true),
                    mode_opt: Some("white".to_string()),
                    bright_opt: Some(pct),
                    temp_opt: Some(tp),
                }
            }
        }
        BulbCommand::Color { r, g, b, bright_pct } => BuiltCmd {
            dps: build_color_dps_p(*r, *g, *b, *bright_pct, prof),
            rgb_opt: Some((*r, *g, *b)),
            pwr_opt: Some(true),
            mode_opt: Some("colour".to_string()),
            bright_opt: *bright_pct,
            temp_opt: None,
        },
        BulbCommand::Scene { idx, bright_pct } => BuiltCmd {
            dps: build_scene_dps_scaled(*idx, *bright_pct, prof),
            rgb_opt: None,
            pwr_opt: Some(true),
            mode_opt: Some("scene".to_string()),
            bright_opt: Some(*bright_pct),
            temp_opt: None,
        },
        BulbCommand::Timer { raw_mins } => {
            let (_mins, secs) = clamp_timer_minutes(*raw_mins, prof);
            BuiltCmd {
                dps: build_countdown_dps_p(secs, prof),
                rgb_opt: None,
                pwr_opt: None,
                mode_opt: None,
                bright_opt: None,
                temp_opt: None,
            }
        }
        BulbCommand::RawDp { dp_id, val } => {
            let mut m = Map::new();
            m.insert(dp_id.clone(), val.clone());
            BuiltCmd {
                dps: m,
                rgb_opt: None,
                pwr_opt: None,
                mode_opt: None,
                bright_opt: None,
                temp_opt: None,
            }
        }
    }
}

fn execute_send_for_bulb(
    bulb_index: usize,
    cfg: &AppConfig,
    built: &BuiltCmd,
    shared_qr: &Mutex<Option<QrSession>>,
) -> (bool, PerBulbOutcome, Vec<String>) {
    let mut logs = Vec::new();
    let mut upd = PerBulbOutcome {
        bulb_index,
        set_ip: None,
        set_lan_port: None,
        set_wifi_mac: None,
        set_proto: None,
        set_profile: None,
        set_online: None,
        set_ble_reachable: None,
        set_ble_power: None,
        new_dps: None,
        set_rgb: None,
        set_power: None,
        set_work_mode: None,
        set_bright_pct: None,
        set_temp_pct: None,
        mark_cloud_source: None,
    };
    let mode = cfg.transport.as_str();
    let can_lan = !cfg.device_id.trim().is_empty() && cfg.local_key.len() == 16;
    let can_ble = !cfg.ble_mac.trim().is_empty() && !cfg.device_id.trim().is_empty() && cfg.local_key.len() >= 6;
    let has_qr = shared_qr.lock().ok().is_some_and(|g| g.is_some());
    let has_dev = cfg.has_cloud_credentials();
    let can_cloud = !cfg.device_id.trim().is_empty() && (has_qr || has_dev);

    let apply_lan = |upd: &mut PerBulbOutcome, logs: &mut Vec<String>, res: tuya_lan::LanOpResult| {
        let tag = if res.reused_conn { "persistent" } else { "new conn" };
        if res.ip_changed {
            logs.push(format!(
                "Auto-recovered bulb DHCP IP: '{}' -> '{}' (saved automatically).",
                cfg.ip, res.resolved_ip
            ));
            upd.set_ip = Some(res.resolved_ip.clone());
        }
        logs.push(format!(
            "OK LAN v{} ({} | {}ms | {}): confirmed DPs = {}",
            res.version,
            res.resolved_ip,
            res.elapsed_ms,
            tag,
            serde_json::to_string(&res.dps).unwrap_or_default()
        ));
        upd.set_proto = Some(res.version);
        upd.set_online = Some(true);
        let has_pwr_dp = res.dps.contains_key(&cfg.profile.dp_power);
        upd.new_dps = Some(res.dps);
        if !has_pwr_dp {
            upd.set_power = built.pwr_opt;
        }
    };

    let apply_non_lan = |upd: &mut PerBulbOutcome, logs: &mut Vec<String>, msg: String| {
        logs.push(msg);
        upd.set_online = Some(true);
        upd.new_dps = Some(built.dps.clone());
        upd.set_rgb = built.rgb_opt;
        upd.set_power = built.pwr_opt;
        upd.set_work_mode = built.mode_opt.clone();
        upd.set_bright_pct = built.bright_opt;
        upd.set_temp_pct = built.temp_opt;
    };

    let try_qr = |upd: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
        let mut qr_guard = shared_qr.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref mut sess) = *qr_guard else {
            return false;
        };
        match tuya_sharing::send_qr_cloud_dps_with_profile(sess, &cfg.device_id, &built.dps, &cfg.profile) {
            Ok(msg) => {
                clear_qr_session_expired();
                upd.mark_cloud_source = Some("qr".to_string());
                apply_non_lan(upd, logs, msg);
                true
            }
            Err(e) => {
                if tuya_sharing::is_token_expired_error(&e) {
                    mark_qr_session_expired(true);
                }
                logs.push(format!("Cloud QR ERROR: {e}"));
                false
            }
        }
    };

    let try_dev = |upd: &mut PerBulbOutcome, logs: &mut Vec<String>| -> bool {
        if !has_dev {
            return false;
        }
        match tuya_cloud::send_cloud_dps_with_profile(
            &cfg.cloud_region,
            &cfg.cloud_access_id,
            &cfg.cloud_access_secret,
            &cfg.device_id,
            &built.dps,
            &cfg.profile,
        ) {
            Ok(msg) => {
                upd.mark_cloud_source = Some("dev".to_string());
                apply_non_lan(upd, logs, msg);
                true
            }
            Err(e) => {
                logs.push(format!("Tuya Developer OpenAPI ERROR: {e}"));
                false
            }
        }
    };

    if mode == "qr" {
        if !has_qr || cfg.device_id.trim().is_empty() {
            logs.push("Cloud QR session missing. Open [Cloud / QR Setup] -> [QR Login (Optional BYOC)] first.".to_string());
            return (false, upd, logs);
        }
        let ok = try_qr(&mut upd, &mut logs);
        if !ok {
            upd.set_online = Some(false);
        }
        return (ok, upd, logs);
    }
    if mode == "dev" {
        if !has_dev || cfg.device_id.trim().is_empty() {
            logs.push("Tuya Developer keys missing. Open [Cloud / QR Setup] and enter your developer.tuya.com Access ID & Secret.".to_string());
            return (false, upd, logs);
        }
        let ok = try_dev(&mut upd, &mut logs);
        if !ok {
            upd.set_online = Some(false);
        }
        return (ok, upd, logs);
    }
    if mode == "ble" {
        if !can_ble {
            logs.push("BLE control requires BLE MAC (in [Pair / BLE]), Device ID and 16-char Local Key.".to_string());
            return (false, upd, logs);
        }
        return match ble::ble_send_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key, &built.dps) {
            Ok(msg) => {
                upd.set_ble_reachable = Some(true);
                upd.set_ble_power = built.pwr_opt;
                apply_non_lan(&mut upd, &mut logs, msg);
                (true, upd, logs)
            }
            Err(e) => {
                // Track BLE offline separately without clobbering LAN/Cloud online state!
                upd.set_ble_reachable = Some(false);
                logs.push(format!("BLE ERROR: {e}"));
                if can_lan || can_cloud {
                    logs.push(
                        "Note: Tuya Wi-Fi+BLE bulbs usually stop BLE advertising while connected to Wi-Fi. Switch 'Via:' to [Auto] or [LAN]."
                            .to_string(),
                    );
                }
                (false, upd, logs)
            }
        };
    }
    if mode == "lan" {
        if !can_lan {
            logs.push("Enter LAN IP, Device ID and 16-char Local Key (or switch 'Via:' to [Auto] / [Cloud QR] / [Tuya Dev]).".to_string());
            return (false, upd, logs);
        }
        return match tuya_lan::pooled_set_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version, &built.dps) {
            Ok(res) => {
                apply_lan(&mut upd, &mut logs, res);
                (true, upd, logs)
            }
            Err(e) => {
                upd.set_online = Some(false);
                logs.push(format!("LAN ERROR (bulb did NOT confirm): {e}"));
                if can_cloud {
                    logs.push("Tip: switch 'Via:' to [Auto], [Cloud QR], or [Tuya Dev] if away from home or behind a VPN.".to_string());
                }
                (false, upd, logs)
            }
        };
    }

    // AUTO priority: 1) LAN -> 2) BLE -> 3) Cloud QR -> 4) Tuya Dev
    if !can_lan && !can_ble && !can_cloud {
        logs.push("Not configured yet: enter LAN IP + Device ID + 16-char Local Key, or open [Cloud / QR Setup].".to_string());
        return (false, upd, logs);
    }
    if can_lan {
        match tuya_lan::pooled_set_dps(&cfg.ip, &cfg.device_id, &cfg.local_key, &cfg.protocol_version, &built.dps) {
            Ok(res) => {
                apply_lan(&mut upd, &mut logs, res);
                return (true, upd, logs);
            }
            Err(e) => logs.push(format!("[Auto] LAN unreachable ({e})")),
        }
    }
    if can_ble {
        logs.push(format!("[Auto] Trying offline BLE fallback ({})...", cfg.ble_mac));
        match ble::ble_send_dps(&cfg.ble_mac, &cfg.device_id, &cfg.uuid, &cfg.local_key, &built.dps) {
            Ok(msg) => {
                upd.set_ble_reachable = Some(true);
                upd.set_ble_power = built.pwr_opt;
                apply_non_lan(&mut upd, &mut logs, msg);
                return (true, upd, logs);
            }
            Err(e) => {
                upd.set_ble_reachable = Some(false);
                logs.push(format!("[Auto] BLE fallback failed ({e})"));
            }
        }
    }
    if has_qr && !cfg.device_id.trim().is_empty() {
        logs.push("[Auto] Trying Cloud QR fallback...".to_string());
        if try_qr(&mut upd, &mut logs) {
            return (true, upd, logs);
        }
    }
    if has_dev && !cfg.device_id.trim().is_empty() {
        logs.push("[Auto] Trying Tuya Developer OpenAPI fallback...".to_string());
        if try_dev(&mut upd, &mut logs) {
            return (true, upd, logs);
        }
    }
    upd.set_online = Some(false);
    logs.push("Command NOT confirmed by bulb (status unchanged — check power switch / Wi-Fi).".to_string());
    (false, upd, logs)
}

pub(super) fn dispatch_bulb_command(label: &str, cmd: BulbCommand, target: DispatchTarget) {
    let cfg = read_form_config();
    let (active_state, states_map, view_group) = UI.with(|cell| {
        let g = cell.borrow();
        if let Some(st) = g.as_ref() {
            let mut m = st.bulb_states.clone();
            m.insert(st.active_state_key(), st.bulb.clone());
            (st.bulb.clone(), m, st.active_group_indices())
        } else {
            (BulbState::initial(), HashMap::new(), None)
        }
    });

    enum ExecPlan {
        ActiveSingle,
        SpecificSingle(usize),
        Group(Vec<usize>, String),
    }

    let plan = match target {
        DispatchTarget::SingleIndex(idx) if idx < cfg.bulbs.len() => ExecPlan::SpecificSingle(idx),
        DispatchTarget::SelectedIndices(mut indices) => {
            indices.retain(|&i| i < cfg.bulbs.len());
            indices.sort_unstable();
            indices.dedup();
            if indices.len() >= 2 {
                ExecPlan::Group(indices, "GROUP".to_string())
            } else if let Some(&idx) = indices.first() {
                ExecPlan::SpecificSingle(idx)
            } else {
                ExecPlan::ActiveSingle
            }
        }
        DispatchTarget::AllConfigured if cfg.bulbs.len() >= 2 => {
            let all = cfg.configured_bulb_indices();
            ExecPlan::Group(all, "ALL".to_string())
        }
        DispatchTarget::CurrentView => {
            if let Some(group_indices) = view_group {
                ExecPlan::Group(group_indices, "GROUP".to_string())
            } else if cfg.control_all_bulbs && cfg.bulbs.len() >= 2 {
                let all = cfg.configured_bulb_indices();
                ExecPlan::Group(all, "ALL".to_string())
            } else {
                ExecPlan::ActiveSingle
            }
        }
        _ => ExecPlan::ActiveSingle,
    };

    let worker_label = match &plan {
        ExecPlan::Group(indices, tag) => format!("[{tag} {} BULBS] {label}", indices.len()),
        ExecPlan::SpecificSingle(idx) => {
            let nm = cfg.bulbs.get(*idx).map(|b| b.name.as_str()).unwrap_or("Bulb");
            format!("[{nm}] {label}")
        }
        ExecPlan::ActiveSingle => label.to_string(),
    };

    spawn_worker(&worker_label, move || {
        let mut out = WorkOutcome::log_only(Vec::new());
        let shared_qr = Mutex::new(QrSession::from_config(&cfg));

        match plan {
            ExecPlan::ActiveSingle => {
                let built = build_cmd_for_bulb(&cmd, &cfg.profile, &active_state);
                let (_ok, upd, logs) = execute_send_for_bulb(cfg.active_bulb_index, &cfg, &built, &shared_qr);
                out.logs.extend(logs);
                out.set_ip = upd.set_ip;
                out.set_proto = upd.set_proto;
                out.set_online = upd.set_online;
                out.set_ble_reachable = upd.set_ble_reachable;
                out.set_ble_power = upd.set_ble_power;
                out.new_dps = upd.new_dps;
                out.set_rgb = upd.set_rgb;
                out.set_power = upd.set_power;
                out.set_work_mode = upd.set_work_mode;
                out.set_bright_pct = upd.set_bright_pct;
                out.set_temp_pct = upd.set_temp_pct;
                out.mark_active_cloud_source = upd.mark_cloud_source;
            }
            ExecPlan::SpecificSingle(idx) => {
                if let Some(bcfg) = cfg.config_for_bulb_index(idx) {
                    let bkey = cfg.bulbs.get(idx).map(|b| bulb_state_key(b, idx)).unwrap_or_default();
                    let bstate = states_map.get(&bkey).cloned().unwrap_or_else(BulbState::initial);
                    let built = build_cmd_for_bulb(&cmd, &bcfg.profile, &bstate);
                    let (ok, upd, logs) = execute_send_for_bulb(idx, &bcfg, &built, &shared_qr);
                    let summary = logs
                        .last()
                        .cloned()
                        .unwrap_or_else(|| if ok { "OK".to_string() } else { "Failed".to_string() });
                    out.logs.push(format!("[{}. {}] {}", idx + 1, bcfg.device_name, summary));
                    out.per_bulb_updates.push(upd);
                }
            }
            ExecPlan::Group(indices, tag) => {
                let use_group_routes = tag == "GROUP";
                let tasks: Vec<(usize, String, AppConfig, BuiltCmd)> = indices
                    .into_iter()
                    .filter_map(|idx| {
                        let bcfg = if use_group_routes {
                            cfg.config_for_group_bulb_index(idx)?
                        } else {
                            cfg.config_for_bulb_index(idx)?
                        };
                        let bkey = cfg.bulbs.get(idx).map(|b| bulb_state_key(b, idx)).unwrap_or_default();
                        let bstate = states_map.get(&bkey).cloned().unwrap_or_else(BulbState::initial);
                        let built = build_cmd_for_bulb(&cmd, &bcfg.profile, &bstate);
                        let route_tag = if use_group_routes
                            && cfg
                                .bulbs
                                .get(idx)
                                .is_some_and(|b| !BulbEntry::normalize_via_override(&b.group_via_override).is_empty())
                        {
                            format!("{} [{}*]", bcfg.device_name, bcfg.transport.to_ascii_uppercase())
                        } else {
                            bcfg.device_name.clone()
                        };
                        Some((idx, route_tag, bcfg, built))
                    })
                    .collect();

                let total = tasks.len();
                let results: Vec<(usize, String, bool, PerBulbOutcome, Vec<String>)> = thread::scope(|s| {
                    let handles: Vec<_> = tasks
                        .iter()
                        .map(|(idx, name, bcfg, built)| {
                            let qr_ref = &shared_qr;
                            s.spawn(move || {
                                let (ok, upd, logs) = execute_send_for_bulb(*idx, bcfg, built, qr_ref);
                                (*idx, name.clone(), ok, upd, logs)
                            })
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                });

                let mut ok_count = 0usize;
                for (idx, name, ok, upd, logs) in results {
                    if ok {
                        ok_count += 1;
                    }
                    let summary = logs
                        .last()
                        .cloned()
                        .unwrap_or_else(|| if ok { "OK".to_string() } else { "Failed".to_string() });
                    out.logs.push(format!("  [{}. {}] {}", idx + 1, name, summary));
                    out.per_bulb_updates.push(upd);
                }
                let heading = if tag == "ALL" { "All Bulbs" } else { "Selected Group" };
                out.logs.push(format!("{heading} command finished: {ok_count}/{total} confirmed."));
            }
        }

        if let Ok(mut g) = shared_qr.lock() {
            if let Some(sess) = g.take() {
                if cfg.has_qr_session() {
                    out.save_qr_session = Some(sess);
                }
            }
        }
        out
    });
}

pub(super) fn clamp_timer_minutes(raw_mins: u32, prof: &DeviceProfile) -> (u32, u32) {
    let max_secs = if prof.countdown_max > 0 {
        prof.countdown_max
    } else {
        86_400
    };
    let max_mins = (max_secs / 60).max(1);
    let mins = raw_mins.min(max_mins);
    (mins, mins.saturating_mul(60))
}

pub(super) fn validate_raw_dp_inputs(dp_id_raw: &str, dp_val_raw: &str) -> Result<(String, String), String> {
    let dp_id = dp_id_raw.trim();
    let dp_val = dp_val_raw.trim();
    if dp_id.is_empty() {
        return Err("Raw DP ignored: enter a DP ID (e.g. 20) first.".to_string());
    }
    let valid_numeric = dp_id.parse::<u16>().map(|n| (1..=255).contains(&n)).unwrap_or(false);
    let valid_code = dp_id.len() <= 64
        && dp_id.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && dp_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_numeric && !valid_code {
        return Err(format!(
            "Raw DP ignored: invalid DP ID '{dp_id}' (use numeric 1..255 or a valid DP code)."
        ));
    }
    if dp_val.is_empty() {
        return Err(format!("Raw DP ignored: enter a value for DP '{dp_id}' (e.g. true, 500, or JSON)."));
    }
    Ok((dp_id.to_string(), dp_val.to_string()))
}

unsafe fn apply_brightness_smart(pct_raw: u32) {
    apply_brightness_smart_for(pct_raw, DispatchTarget::CurrentView);
}

unsafe fn apply_brightness_smart_for(pct_raw: u32, target: DispatchTarget) {
    let pct = pct_raw.clamp(1, 100);
    let snap = UI.with(|c| {
        let g = c.borrow();
        let s = g.as_ref()?;
        if s.busy {
            return None;
        }
        let (mode, rgb_v, scn_opt, prof) = match &target {
            DispatchTarget::SingleIndex(idx) => {
                let bs = s.bulb_state_at(*idx);
                let pr = s.cfg.bulbs.get(*idx).map(|b| b.profile.clone()).unwrap_or_else(|| s.cfg.profile.clone());
                (bs.work_mode, bs.rgb, bs.scene_index, pr)
            }
            _ => (s.bulb.work_mode.clone(), s.bulb.rgb, s.bulb.scene_index, s.cfg.profile.clone()),
        };
        let sync_edits = matches!(target, DispatchTarget::CurrentView)
            || matches!(target, DispatchTarget::SingleIndex(i) if i == s.cfg.active_bulb_index);
        Some((
            sync_edits,
            s.h_bright,
            s.h_slider_bright,
            s.h_temp,
            s.h_scene,
            mode,
            rgb_v,
            scn_opt,
            prof,
        ))
    });
    let Some((sync_edits, h_br, h_sbr, h_tp, h_scn, mode, (r, g, b), scn_idx_opt, prof)) = snap else {
        return;
    };
    if sync_edits {
        set_edit_string(h_br, &pct.to_string());
        set_slider_pos(h_sbr, pct);
    }

    let tp = read_edit_string(h_tp as HWND).parse::<u32>().unwrap_or(50).clamp(0, 100);
    let scn_idx = scn_idx_opt.unwrap_or_else(|| SendMessageW(h_scn as HWND, CB_GETCURSEL, 0, 0).max(0) as usize);
    let label = if mode == "colour" && prof.has_colour {
        format!("RGB Color Brightness #{r:02X}{g:02X}{b:02X} = {pct}%")
    } else if mode == "scene" && prof.has_scene {
        let name = SCENE_PRESETS.get(scn_idx).map(|p| p.name).unwrap_or("Scene");
        format!("Scene '{name}' Brightness = {pct}%")
    } else {
        format!("White Brightness = {pct}% (Temp {tp}%)")
    };
    dispatch_bulb_command(
        &label,
        BulbCommand::SmartBright {
            bright_pct: pct,
            fallback_temp: tp,
            fallback_scene: scn_idx,
        },
        target,
    );
}

unsafe fn apply_white_mode(br_raw: u32, tp_raw: u32) {
    apply_white_mode_for(br_raw, tp_raw, DispatchTarget::CurrentView);
}

unsafe fn apply_white_mode_for(br_raw: u32, tp_raw: u32, target: DispatchTarget) {
    let br = br_raw.clamp(1, 100);
    let tp = tp_raw.clamp(0, 100);
    let snap = UI.with(|c| {
        let g = c.borrow();
        let s = g.as_ref()?;
        if s.busy {
            return None;
        }
        let sync_edits = matches!(target, DispatchTarget::CurrentView)
            || matches!(target, DispatchTarget::SingleIndex(i) if i == s.cfg.active_bulb_index);
        Some((sync_edits, s.h_bright, s.h_slider_bright, s.h_temp, s.h_slider_temp))
    });
    let Some((sync_edits, h_br, h_sbr, h_tp, h_stp)) = snap else {
        return;
    };
    if sync_edits {
        set_edit_string(h_br, &br.to_string());
        set_slider_pos(h_sbr, br);
        set_edit_string(h_tp, &tp.to_string());
        set_slider_pos(h_stp, tp);
    }
    dispatch_bulb_command(
        &format!("White Mode (Bright={br}%, Temp={tp}%)"),
        BulbCommand::White {
            bright_pct: br,
            temp_pct: tp,
        },
        target,
    );
}


unsafe fn restore_parent_focus(prefer_hw: HWND) {
    if G_AUDIT_MODE.load(Ordering::Relaxed) {
        return;
    }
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    let target = if !prefer_hw.is_null() && IsWindow(prefer_hw) != 0 {
        prefer_hw
    } else {
        main_hw
    };
    if !target.is_null() && IsWindow(target) != 0 && IsWindowVisible(target) != 0 {
        if IsIconic(target) != 0 {
            ShowWindow(target, SW_RESTORE);
        }
        SetForegroundWindow(target);
        SetActiveWindow(target);
        BringWindowToTop(target);
    }
}

unsafe fn resolve_main_owner(fallback: HWND) -> HWND {
    let main_hw = G_MAIN_HWND.load(Ordering::Acquire) as HWND;
    if !main_hw.is_null() && IsWindow(main_hw) != 0 {
        main_hw
    } else {
        fallback
    }
}

#[cfg(test)]
mod gui_input_tests {
    use super::*;

    #[test]
    fn test_clamp_timer_minutes_prevents_u32_overflow() {
        let prof = DeviceProfile::default();
        assert_eq!(clamp_timer_minutes(0, &prof), (0, 0));
        assert_eq!(clamp_timer_minutes(15, &prof), (15, 900));
        assert_eq!(clamp_timer_minutes(1440, &prof), (1440, 86_400));
        assert_eq!(clamp_timer_minutes(5000, &prof), (1440, 86_400));
        assert_eq!(clamp_timer_minutes(u32::MAX, &prof), (1440, 86_400));

        // Respect custom bulb countdown_max < 86_400 (e.g. 1-hour limit)
        let short_prof = DeviceProfile {
            countdown_max: 3600,
            ..Default::default()
        };
        assert_eq!(clamp_timer_minutes(120, &short_prof), (60, 3600));

        // Fallback to 86_400 when countdown_max == 0
        let zero_prof = DeviceProfile {
            countdown_max: 0,
            ..Default::default()
        };
        assert_eq!(clamp_timer_minutes(2000, &zero_prof), (1440, 86_400));
    }

    #[test]
    fn test_validate_raw_dp_inputs() {
        assert_eq!(
            validate_raw_dp_inputs(" 20 ", " true ").unwrap(),
            ("20".to_string(), "true".to_string())
        );
        assert_eq!(
            validate_raw_dp_inputs("switch_led", "false").unwrap(),
            ("switch_led".to_string(), "false".to_string())
        );
        assert!(validate_raw_dp_inputs("", "true").is_err());
        assert!(validate_raw_dp_inputs("0", "true").is_err());
        assert!(validate_raw_dp_inputs("999", "true").is_err());
        assert!(validate_raw_dp_inputs("-5", "true").is_err());
        assert!(validate_raw_dp_inputs("20", "   ").is_err());
    }

    #[test]
    fn test_resolve_bulb_visual_status_offline_priority_and_ble_isolation() {
        // 1. Non-BLE: OFFLINE MUST override stale cached power=true (never falsely show green ON!)
        let stale_lan = resolve_bulb_visual_status("lan", true, Some(false), None, None, false);
        assert_eq!(stale_lan.status, RowVisualStatus::Offline);
        assert!(!stale_lan.effective_power);
        assert_eq!(stale_lan.badge_text, "OFFLINE");

        let lan_on = resolve_bulb_visual_status("auto", true, Some(true), None, None, false);
        assert_eq!(lan_on.status, RowVisualStatus::On);
        assert!(lan_on.effective_power);
        assert_eq!(lan_on.badge_text, "ON");

        let lan_off = resolve_bulb_visual_status("lan", false, Some(true), None, None, false);
        assert_eq!(lan_off.status, RowVisualStatus::Off);
        assert!(!lan_off.effective_power);
        assert_eq!(lan_off.badge_text, "OFF");

        // 2. Via BLE: LAN online+ON MUST NOT leak as green ON when BLE is offline or unchecked
        let ble_offline = resolve_bulb_visual_status("ble", true, Some(true), Some(false), None, false);
        assert_eq!(ble_offline.status, RowVisualStatus::Offline);
        assert!(!ble_offline.effective_power);
        assert_eq!(ble_offline.badge_text, "OFFLINE");

        let ble_scanning = resolve_bulb_visual_status("ble", true, Some(true), None, None, true);
        assert_eq!(ble_scanning.status, RowVisualStatus::BleScanning);
        assert!(!ble_scanning.effective_power);
        assert_eq!(ble_scanning.badge_text, "SCAN...");

        let ble_unknown = resolve_bulb_visual_status("ble", true, Some(true), None, None, false);
        assert_eq!(ble_unknown.status, RowVisualStatus::BleUnknown);
        assert!(!ble_unknown.effective_power);
        assert_eq!(ble_unknown.badge_text, "BLE ?");

        // 3. Via BLE reachable: passive adv shows BLE OK; confirmed BLE power shows ON/OFF
        let ble_nearby = resolve_bulb_visual_status("ble", true, Some(true), Some(true), None, false);
        assert_eq!(ble_nearby.status, RowVisualStatus::BleReady);
        assert!(!ble_nearby.effective_power);
        assert_eq!(ble_nearby.badge_text, "BLE OK");

        let ble_on = resolve_bulb_visual_status("ble", false, Some(false), Some(true), Some(true), false);
        assert_eq!(ble_on.status, RowVisualStatus::On);
        assert!(ble_on.effective_power);
        assert_eq!(ble_on.badge_text, "ON");

        let ble_off = resolve_bulb_visual_status("ble", true, Some(true), Some(true), Some(false), false);
        assert_eq!(ble_off.status, RowVisualStatus::Off);
        assert!(!ble_off.effective_power);
        assert_eq!(ble_off.badge_text, "OFF");
    }

    #[test]
    fn test_compute_auto_scale_pct_fits_every_display_class() {
        // (name, work_w, work_h, chrome_w, chrome_h, dpi)
        let cases = [
            ("Netbook 1024x600@100%", 1024, 560, 16, 39, 96u32),
            ("HD 1280x720@100%", 1280, 672, 16, 39, 96),
            ("Laptop 1366x768@100%", 1366, 720, 16, 39, 96),
            ("FHD 1920x1080@100%", 1920, 1032, 16, 39, 96),
            ("FHD 1920x1080@125%", 1920, 1020, 18, 47, 120),
            ("FHD 1920x1080@150%", 1920, 1008, 22, 56, 144),
            ("WUXGA 1920x1200@150%", 1920, 1128, 22, 56, 144),
            ("Portrait 1080x1920@125%", 1080, 1860, 18, 47, 120),
            ("4K 3840x2160@150%", 3840, 2088, 22, 56, 144),
            ("4K 3840x2160@200%", 3840, 2064, 26, 71, 192),
        ];
        for (label, work_w, work_h, cw, ch, dpi) in cases {
            let pct = compute_auto_scale_pct(work_w, work_h, cw, ch, dpi);
            let outer_w = sc(BASE_W, pct) + cw;
            let outer_h_expanded = sc(BASE_H, pct) + ch;
            assert!(
                outer_w <= work_w && outer_h_expanded <= work_h,
                "{label}: scaled {outer_w}x{outer_h_expanded} ({pct}%) overflowed work area {work_w}x{work_h}"
            );
            assert!((72..=200).contains(&pct), "{label}: out-of-range scale {pct}%");
        }
        // Full HD @ 100% keeps native 100%; 4K @ 200% reaches native 200%.
        assert_eq!(compute_auto_scale_pct(1920, 1032, 16, 39, 96), 100);
        assert_eq!(compute_auto_scale_pct(3840, 2064, 26, 71, 192), 200);
    }

    #[test]
    fn test_clamp_rect_to_work_area_keeps_windows_visible_across_monitors() {
        // Secondary monitor on negative X coordinates (left of primary) with top taskbar (top=48)
        let wa_left = RECT { left: -1920, top: 48, right: 0, bottom: 1080 };
        assert_eq!(
            clamp_rect_to_work_area(-2100, 10, 900, 620, wa_left),
            (-1920, 48)
        );
        assert_eq!(
            clamp_rect_to_work_area(-400, 700, 900, 620, wa_left),
            (-900, 460)
        );

        // Unplugged monitor: window was at x=2500 on removed monitor, now clamped back to primary
        let wa_primary = RECT { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert_eq!(
            clamp_rect_to_work_area(2500, 1200, 916, 741, wa_primary),
            (1004, 291)
        );

        // Oversized window larger than target work area anchors top-left instead of panicking/inverting
        let wa_tiny = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        assert_eq!(
            clamp_rect_to_work_area(100, 100, 1000, 700, wa_tiny),
            (0, 0)
        );
    }
}
