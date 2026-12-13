use super::*;

// =========================================================================
// DRAWING PRIMITIVES
// =========================================================================

pub(super) const HOME_ROW_TOP_BASE: i32 = 169;
pub(super) const HOME_ROW_STRIDE_BASE: i32 = 64;
pub(super) const HOME_ROW_HEIGHT_BASE: i32 = 58;

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars < 4 || s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

pub(super) unsafe fn draw_round_box(hdc: HDC, r: RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    let old_br = SelectObject(hdc, GetStockObject(DC_BRUSH));
    let old_pen = SelectObject(hdc, GetStockObject(DC_PEN));
    SetDCBrushColor(hdc, fill);
    SetDCPenColor(hdc, border);
    RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(hdc, old_br);
    SelectObject(hdc, old_pen);
}

pub(super) unsafe fn draw_text(hdc: HDC, text: &str, r: RECT, color: COLORREF, font: HFONT, flags: UINT) {
    let old_f = SelectObject(hdc, font);
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT);
    let mut rc = r;
    let w = to_wide(text);
    if G_AUDIT_COLLECT.load(Ordering::Relaxed) {
        let bg = G_AUDIT_DRAW_BG.load(Ordering::Relaxed);
        audit_measure_draw_text(hdc, text, &w, r, flags, color, bg);
    }
    // Always include DT_NOPREFIX so literal '&' renders cleanly instead of an accelerator underline '_'.
    DrawTextW(hdc, w.as_ptr(), -1, &mut rc, flags | DT_NOPREFIX);
    SelectObject(hdc, old_f);
}

#[inline]
fn scale_colorref(c: COLORREF, num: u16, den: u16) -> COLORREF {
    let r = (((c & 0xFF) as u16 * num) / den).min(255) as u8;
    let g = ((((c >> 8) & 0xFF) as u16 * num) / den).min(255) as u8;
    let b = ((((c >> 16) & 0xFF) as u16 * num) / den).min(255) as u8;
    rgb(r, g, b)
}

#[inline]
fn lighten_colorref(c: COLORREF, add: u16) -> COLORREF {
    let r = ((c & 0xFF) as u16 + add).min(255) as u8;
    let g = (((c >> 8) & 0xFF) as u16 + add).min(255) as u8;
    let b = (((c >> 16) & 0xFF) as u16 + add).min(255) as u8;
    rgb(r, g, b)
}

#[inline]
fn lerp_colorref(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let (ar, ag, ab) = colorref_to_rgb(a);
    let (br, bg, bb) = colorref_to_rgb(b);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) + ((y as f32) - (x as f32)) * t).round().clamp(0.0, 255.0) as u8 };
    rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

static G_HOVER_BTN_HWND: AtomicUsize = AtomicUsize::new(0);
const SUBCLASS_BTN_HOVER_ID: usize = 0x5B1B_0001;

unsafe extern "system" fn button_hover_subclass_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    uid: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            if IsWindowEnabled(hwnd) != 0 {
                let cur = hwnd as usize;
                let prev = G_HOVER_BTN_HWND.swap(cur, Ordering::AcqRel);
                if prev != cur {
                    if prev != 0 && IsWindow(prev as HWND) != 0 {
                        InvalidateRect(prev as HWND, ptr::null(), 0);
                    }
                    InvalidateRect(hwnd, ptr::null(), 0);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as DWORD,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
        }
        WM_MOUSELEAVE => {
            if G_HOVER_BTN_HWND
                .compare_exchange(hwnd as usize, 0, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        WM_SETCURSOR => {
            if IsWindowEnabled(hwnd) != 0 {
                let hc = LoadCursorW(ptr::null_mut(), IDC_HAND);
                if !hc.is_null() {
                    SetCursor(hc);
                    return 1;
                }
            }
        }
        WM_NCDESTROY => {
            let _ = G_HOVER_BTN_HWND.compare_exchange(hwnd as usize, 0, Ordering::AcqRel, Ordering::Relaxed);
            let _ = RemoveWindowSubclass(hwnd, button_hover_subclass_proc, uid);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

pub(super) unsafe fn attach_button_hover_subclass(hwnd: HWND) {
    if !hwnd.is_null() && IsWindow(hwnd) != 0 {
        let _ = SetWindowSubclass(hwnd, button_hover_subclass_proc, SUBCLASS_BTN_HOVER_ID, 0);
    }
}

pub(super) fn button_style(id: u16) -> (COLORREF, &'static str, Option<COLORREF>, COLORREF, Option<COLORREF>) {
    let light = is_light_theme();
    let danger_sec = if light { rgb(153, 27, 27) } else { rgb(127, 29, 29) };
    let neutral = (col_btn_neutral_bg(), Some(col_btn_neutral_fg()), Some(col_btn_neutral_border()));
    let chip_card = (col_btn_chip_card_bg(), Some(col_btn_chip_fg()), Some(col_btn_chip_border()));
    let chip_canvas = (col_btn_chip_canvas_bg(), Some(col_btn_chip_fg()), Some(col_btn_chip_border()));
    let nav = (col_btn_nav_bg(), Some(col_btn_nav_fg()), Some(col_btn_nav_border()));
    let neutral_4500_card = if light {
        (col_btn_chip_card_bg(), Some(col_btn_chip_fg()), Some(col_btn_neutral_border()))
    } else {
        (rgb(100, 116, 139), None, None)
    };
    let neutral_4500_canvas = if light {
        (col_btn_chip_canvas_bg(), Some(col_btn_chip_fg()), Some(col_btn_neutral_border()))
    } else {
        (rgb(100, 116, 139), None, None)
    };
    match id {
        ID_BTN_HELP => (nav.0, t(TextKey::BtnGuide), nav.1, col_card(), nav.2),
        ID_BTN_THEME => (col_btn_theme_bg(), t(TextKey::BtnThemeLight), Some(col_btn_theme_fg()), col_card(), Some(col_btn_theme_border())),
        ID_BTN_AI_REVOKE => (rgb(185, 28, 28), t(TextKey::BtnAiRevoke), Some(rgb(255, 255, 255)), col_card(), Some(rgb(248, 113, 113))),
        ID_BTN_BACK_HOME => (neutral.0, t(TextKey::BtnBackBulbs), neutral.1, col_card(), neutral.2),
        ID_HOME_BTN_CLOUD => (rgb(5, 150, 105), t(TextKey::BtnCloudQrSetup), None, col_card(), None),
        ID_BTN_SCAN_LAN | ID_HOME_BTN_SCAN_LAN => (rgb(15, 118, 110), t(TextKey::BtnScanLan), None, col_card(), None),
        ID_BTN_QUERY => (rgb(37, 99, 235), t(TextKey::BtnReadState), None, col_card(), None),
        ID_BTN_SYNC_SPECS => (rgb(14, 116, 144), t(TextKey::BtnSyncSpecs), None, col_card(), None),
        ID_HOME_BTN_BLE => (rgb(67, 56, 202), t(TextKey::BtnPairBle), None, col_card(), None),
        ID_BTN_GROUP_ROUTES => (rgb(67, 56, 202), t(TextKey::BtnPerBulbVia), None, col_card(), None),
        ID_ROUTES_BTN_CLEAR => (rgb(146, 64, 14), t(TextKey::RoutesBtnClear), None, col_bg(), None),
        ID_ROUTES_BTN_CLOSE => (rgb(21, 128, 61), t(TextKey::RoutesBtnDone), None, col_bg(), None),
        ID_ROUTES_BTN_UP => (neutral.0, "Up", neutral.1, col_bg(), neutral.2),
        ID_ROUTES_BTN_DN => (neutral.0, "Dn", neutral.1, col_bg(), neutral.2),
        ID_ROUTES_CHK_BASE..=ID_ROUTES_CHK_END => (col_input_bg(), "Override", None, col_card(), None),
        ID_HOME_BTN_REFRESH_ALL => (rgb(37, 99, 235), t(TextKey::BtnRefreshAll), None, col_card(), None),
        ID_HOME_BTN_ADD => (rgb(15, 118, 110), t(TextKey::BtnAddBulb), None, col_card(), None),
        ID_HOME_BTN_SCROLL_UP => (neutral.0, "Up", neutral.1, col_card(), neutral.2),
        ID_HOME_BTN_SCROLL_DN => (neutral.0, "Dn", neutral.1, col_card(), neutral.2),
        ID_HOME_BTN_SEL_ALL => (neutral.0, t(TextKey::BtnSelectAll), neutral.1, col_card(), neutral.2),
        ID_HOME_BTN_REM_SEL => (danger_sec, t(TextKey::BtnRemoveSel), None, col_card(), None),
        ID_HOME_BTN_GROUP_OPEN => (rgb(5, 122, 85), t(TextKey::BtnControlGroup), None, col_card(), None),
        ID_HOME_ROW_SEL_BASE..=ID_HOME_ROW_SEL_END => (col_input_bg(), "Select", None, col_row_bg(), None),
        ID_HOME_ROW_REN_BASE..=ID_HOME_ROW_REN_END => (neutral.0, t(TextKey::BtnRename), neutral.1, col_row_bg(), neutral.2),
        ID_HOME_ROW_PWR_BASE..=ID_HOME_ROW_PWR_END => (rgb(21, 128, 61), t(TextKey::BtnTurnOn), None, col_row_bg(), None),
        ID_HOME_ROW_OPEN_BASE..=ID_HOME_ROW_OPEN_END => (rgb(37, 99, 235), t(TextKey::BtnControls), None, col_row_bg(), None),
        ID_BTN_POWER_ON => (rgb(22, 163, 74), t(TextKey::BtnPowerOnBig), None, col_card(), None),
        ID_BTN_POWER_OFF => (rgb(185, 28, 28), t(TextKey::BtnPowerOffBig), None, col_card(), None),
        ID_BTN_APPLY_WHITE => (rgb(37, 99, 235), t(TextKey::BtnApplyWhite), None, col_card(), None),
        ID_BTN_BR_10 => (chip_card.0, "10%", chip_card.1, col_card(), chip_card.2),
        ID_BTN_BR_25 => (chip_card.0, "25%", chip_card.1, col_card(), chip_card.2),
        ID_BTN_BR_50 => (chip_card.0, "50%", chip_card.1, col_card(), chip_card.2),
        ID_BTN_BR_75 => (chip_card.0, "75%", chip_card.1, col_card(), chip_card.2),
        ID_BTN_BR_100 => (chip_card.0, "100%", chip_card.1, col_card(), chip_card.2),
        ID_BTN_TEMP_2700 => (rgb(180, 105, 35), "2700K", None, col_card(), None),
        ID_BTN_TEMP_4500 => (neutral_4500_card.0, "4500K", neutral_4500_card.1, col_card(), neutral_4500_card.2),
        ID_BTN_TEMP_6500 => (rgb(59, 120, 198), "6500K", None, col_card(), None),
        ID_BTN_COLOR_PICK => (rgb(124, 58, 237), t(TextKey::BtnCustomColor), None, col_card(), None),
        ID_BTN_COL_RED => (rgb(220, 38, 38), t(TextKey::BtnColRed), None, col_card(), None),
        ID_BTN_COL_ORANGE => (rgb(234, 88, 12), t(TextKey::BtnColOrange), None, col_card(), None),
        ID_BTN_COL_YELLOW => (rgb(250, 204, 21), t(TextKey::BtnColYellow), Some(rgb(15, 23, 42)), col_card(), Some(rgb(202, 138, 4))),
        ID_BTN_COL_GREEN => (rgb(22, 163, 74), t(TextKey::BtnColGreen), None, col_card(), None),
        ID_BTN_COL_CYAN => (rgb(8, 145, 178), t(TextKey::BtnColCyan), None, col_card(), None),
        ID_BTN_COL_BLUE => (rgb(37, 99, 235), t(TextKey::BtnColBlue), None, col_card(), None),
        ID_BTN_COL_PURPLE => (rgb(147, 51, 234), t(TextKey::BtnColPurple), None, col_card(), None),
        ID_BTN_COL_PINK => (rgb(219, 39, 119), t(TextKey::BtnColPink), None, col_card(), None),
        ID_BTN_APPLY_SCENE => (rgb(15, 118, 110), t(TextKey::BtnApplyScene), None, col_card(), None),
        ID_BTN_SET_TIMER => (rgb(37, 99, 235), t(TextKey::BtnSetTimer), None, col_card(), None),
        ID_BTN_TIMER_15 => (chip_card.0, "15m", chip_card.1, col_card(), chip_card.2),
        ID_BTN_TIMER_60 => (chip_card.0, "60m", chip_card.1, col_card(), chip_card.2),
        ID_BTN_TIMER_0 => (danger_sec, t(TextKey::BtnClearTimer), None, col_card(), None),
        ID_BTN_SEND_RAW => (rgb(79, 70, 229), t(TextKey::BtnSendDp), None, col_card(), None),
        ID_BTN_TOGGLE_RAW_DP => (chip_card.0, t(TextKey::BtnShowRawDp), chip_card.1, col_card(), chip_card.2),
        ID_BTN_TOGGLE_LOG => (neutral.0, t(TextKey::BtnHideLog), neutral.1, col_bg(), neutral.2),
        ID_BTN_SAVE_LOG => (neutral.0, t(TextKey::BtnSaveLog), neutral.1, col_bg(), neutral.2),
        ID_BTN_LIVE_SYNC => (rgb(21, 128, 61), t(TextKey::BtnLiveSyncOn), None, col_bg(), None),
        ID_BTN_ENERGY_INFO => (rgb(5, 150, 105), t(TextKey::BtnEnergyInfo), None, col_bg(), None),
        ID_BTN_CLOUD_TOOLS => (rgb(14, 116, 144), t(TextKey::BtnCloudTools), None, col_bg(), None),
        ID_BTN_ABOUT => (nav.0, t(TextKey::BtnAboutOptions), nav.1, col_bg(), nav.2),
        ID_BTN_EXPORT_CFG => (neutral.0, t(TextKey::BtnExportCfg), neutral.1, col_bg(), neutral.2),
        ID_BTN_IMPORT_CFG => (neutral.0, t(TextKey::BtnImportCfg), neutral.1, col_bg(), neutral.2),
        ID_ABOUT_BTN_DONATE => (rgb(5, 150, 105), t(TextKey::AboutBtnReleases), None, col_bg(), None),
        ID_ABOUT_BTN_GITHUB => (rgb(37, 99, 235), t(TextKey::AboutBtnGithub), None, col_bg(), None),
        ID_ABOUT_BTN_CFG_DIR => (neutral.0, t(TextKey::AboutBtnOpenCfgDir), neutral.1, col_bg(), neutral.2),
        ID_ABOUT_BTN_SAVE_LOG => (rgb(67, 56, 202), t(TextKey::AboutBtnSaveLog), None, col_bg(), None),
        ID_ABOUT_BTN_HOTKEYS => (neutral.0, t(TextKey::AboutBtnHotkeysOff), neutral.1, col_card(), neutral.2),
        ID_ABOUT_BTN_STARTUP => (neutral.0, t(TextKey::AboutBtnStartupOff), neutral.1, col_card(), neutral.2),
        ID_ABOUT_BTN_DIAG => (rgb(14, 116, 144), t(TextKey::AboutBtnCopyDiag), None, col_card(), None),
        ID_ABOUT_BTN_AI_AUTH => (rgb(67, 56, 202), t(TextKey::AboutBtnAiAuth), None, col_card(), None),
        ID_AIAUTH_CHK_ACCEPT => (col_input_bg(), "Accept Terms", None, col_card(), None),
        ID_AIAUTH_CHK_ALLOW_CLOUD => (col_input_bg(), "Allow Cloud", None, col_card(), None),
        ID_AIAUTH_BTN_ACTIVATE => (rgb(5, 150, 105), t(TextKey::AiAuthBtnActivate), None, col_card(), None),
        ID_AIAUTH_BTN_REVEAL => (rgb(37, 99, 235), t(TextKey::AiAuthBtnReveal), None, col_card(), None),
        ID_AIAUTH_BTN_COPY => (rgb(14, 116, 144), t(TextKey::AiAuthBtnCopy), None, col_card(), None),
        ID_AIAUTH_BTN_ROTATE => (neutral.0, t(TextKey::AiAuthBtnRotate), neutral.1, col_card(), neutral.2),
        ID_AIAUTH_BTN_REVOKE => (rgb(185, 28, 28), t(TextKey::AiAuthBtnRevoke), None, col_card(), None),
        ID_CLOUD_BTN_DEVS => (rgb(21, 128, 61), t(TextKey::CloudBtnFetch), None, col_bg(), None),
        ID_CLOUD_BTN_TOKEN => (rgb(37, 99, 235), t(TextKey::CloudBtnPair), None, col_bg(), None),
        ID_CLOUD_BTN_REFRESH_SPEC => (rgb(15, 118, 110), t(TextKey::CloudBtnRefreshSpec), None, col_bg(), None),
        ID_CLOUD_BTN_CHECK_FW => (rgb(37, 99, 235), t(TextKey::CloudBtnCheckFw), None, col_bg(), None),
        ID_CLOUD_BTN_UPDATE_FW => (rgb(180, 83, 9), t(TextKey::CloudBtnUpdateFw), None, col_bg(), None),
        ID_CLOUD_BTN_REDETECT_LOCAL => (rgb(67, 56, 202), t(TextKey::CloudBtnRedetect), None, col_bg(), None),
        ID_CLOUD_BTN_CLEAR => (rgb(146, 64, 14), t(TextKey::CloudBtnClear), None, col_bg(), None),
        ID_CLOUD_BTN_UNBIND_DEV => (rgb(153, 27, 27), t(TextKey::CloudBtnUnbindDev), None, col_bg(), None),
        ID_CLOUD_BTN_UNBIND_BLE => (danger_sec, t(TextKey::CloudBtnUnbindBle), None, col_bg(), None),
        ID_CLOUD_BTN_QR_WIN => (rgb(30, 64, 175), t(TextKey::CloudBtnQrWin), None, col_bg(), None),
        ID_CLOUD_BTN_DETECT_REG => (rgb(14, 116, 144), t(TextKey::CloudBtnDetect), None, col_card(), None),
        ID_QR_BTN_MINT => (rgb(5, 150, 105), t(TextKey::QrBtnMint), None, col_bg(), None),
        ID_QR_BTN_FETCH => (rgb(37, 99, 235), t(TextKey::QrBtnFetch), None, col_bg(), None),
        ID_QR_BTN_LOGOUT => (rgb(146, 64, 14), t(TextKey::QrBtnLogout), None, col_bg(), None),
        ID_QR_BTN_UNBIND_BLE => (rgb(153, 27, 27), t(TextKey::QrBtnUnbindBle), None, col_bg(), None),
        ID_ADV_BTN_SCAN_BLE => (rgb(29, 78, 216), t(TextKey::AdvBtnScanBle), None, col_card(), None),
        ID_ADV_BTN_PROBE_BLE => (rgb(67, 56, 202), t(TextKey::AdvBtnProbeBle), None, col_card(), None),
        ID_ADV_BTN_GEN_TOK => (rgb(37, 99, 235), t(TextKey::AdvBtnGenTok), None, col_card(), None),
        ID_ADV_BTN_PROV_BLE => (rgb(21, 128, 61), t(TextKey::AdvBtnPairBle), None, col_card(), None),
        ID_ADV_BTN_PROV_AP => (rgb(146, 64, 14), t(TextKey::AdvBtnProvAp), None, col_card(), None),
        ID_FLY_BTN_READ => (rgb(37, 99, 235), t(TextKey::FlyBtnRead), None, col_bg(), None),
        ID_FLY_BTN_SEL_ALL => (neutral.0, t(TextKey::FlyBtnAll), neutral.1, col_bg(), neutral.2),
        ID_FLY_BTN_SEL_NONE => (neutral.0, t(TextKey::FlyBtnClear), neutral.1, col_bg(), neutral.2),
        ID_FLY_BTN_SCROLL_UP => (neutral.0, "Up", neutral.1, col_bg(), neutral.2),
        ID_FLY_BTN_SCROLL_DN => (neutral.0, "Dn", neutral.1, col_bg(), neutral.2),
        ID_FLY_BTN_ON => (rgb(22, 163, 74), t(TextKey::BtnTurnOn), None, col_bg(), None),
        ID_FLY_BTN_OFF => (rgb(185, 28, 28), t(TextKey::BtnTurnOff), None, col_bg(), None),
        ID_FLY_BTN_BR_BASE..=ID_FLY_BTN_BR_END => {
            const LABELS: [&str; 5] = ["10%", "25%", "50%", "75%", "100%"];
            (chip_canvas.0, LABELS[(id - ID_FLY_BTN_BR_BASE) as usize], chip_canvas.1, col_bg(), chip_canvas.2)
        }
        ID_FLY_BTN_W_WARM50 => (rgb(146, 82, 26), t(TextKey::FlyBtnWarm50), None, col_bg(), None),
        ID_FLY_BTN_W_WARM100 => (rgb(180, 105, 35), "2700K", None, col_bg(), None),
        ID_FLY_BTN_W_NEUTRAL => (neutral_4500_canvas.0, "4500K", neutral_4500_canvas.1, col_bg(), neutral_4500_canvas.2),
        ID_FLY_BTN_W_COOL => (rgb(59, 120, 198), "6500K", None, col_bg(), None),
        ID_FLY_BTN_COL_BASE..=ID_FLY_BTN_COL_END => {
            let (name, (r, g, b)) = TRAY_RGB_PRESETS[(id - ID_FLY_BTN_COL_BASE) as usize];
            (rgb(r, g, b), name, None, col_bg(), None)
        }
        ID_FLY_BTN_SCN_BASE..=ID_FLY_BTN_SCN_END => {
            let sname = match (id - ID_FLY_BTN_SCN_BASE) as usize {
                0 => t(TextKey::FlySceneNight),
                1 => t(TextKey::FlySceneRead),
                2 => t(TextKey::FlySceneWork),
                _ => t(TextKey::FlySceneSoft),
            };
            (rgb(15, 118, 110), sname, None, col_bg(), None)
        }
        ID_FLY_BTN_OPEN_APP => (rgb(37, 99, 235), t(TextKey::BtnOpenFullApp), None, col_bg(), None),
        ID_FLY_BTN_EXIT => (danger_sec, t(TextKey::BtnExitApp), None, col_bg(), None),
        ID_FLY_ROW_CHK_BASE..=ID_FLY_ROW_CHK_END => (col_input_bg(), "Select Bulb", None, col_card(), None),
        ID_FLY_ROW_PWR_BASE..=ID_FLY_ROW_PWR_END => (rgb(21, 128, 61), t(TextKey::BtnTurnOn), None, col_card(), None),
        ID_CT_BTN_QR_SCENES => (rgb(37, 99, 235), t(TextKey::CtBtnLoadScenes), None, col_card(), None),
        ID_CT_BTN_QR_RUN => (rgb(5, 150, 105), t(TextKey::CtBtnRunScene), None, col_card(), None),
        ID_CT_BTN_LOCK_STATUS => (neutral.0, t(TextKey::CtBtnCheckLock), neutral.1, col_card(), neutral.2),
        ID_CT_BTN_LOCK_ON => (rgb(180, 83, 9), t(TextKey::CtBtnLockCloud), None, col_card(), None),
        ID_CT_BTN_LOCK_OFF => (rgb(21, 128, 61), t(TextKey::CtBtnUnlockCloud), None, col_card(), None),
        ID_CT_BTN_RENAME => (rgb(67, 56, 202), t(TextKey::CtBtnRenameBoth), None, col_card(), None),
        ID_CT_BTN_DESIRED_SET => (rgb(37, 99, 235), t(TextKey::CtBtnQueueState), None, col_card(), None),
        ID_CT_BTN_DESIRED_SHOW => (neutral.0, t(TextKey::CtBtnViewQueue), neutral.1, col_card(), neutral.2),
        ID_CT_BTN_INSIGHTS => (rgb(15, 118, 110), t(TextKey::CtBtnInsights), None, col_card(), None),
        ID_CT_BTN_PULSE_PROBE => (rgb(14, 116, 144), t(TextKey::CtBtnProbePulse), None, col_card(), None),
        ID_ENG_TAB_DAILY => (chip_canvas.0, t(TextKey::EngTabDaily), chip_canvas.1, col_bg(), chip_canvas.2),
        ID_ENG_TAB_WEEKLY => (chip_canvas.0, t(TextKey::EngTabWeekly), chip_canvas.1, col_bg(), chip_canvas.2),
        ID_ENG_TAB_MONTHLY => (chip_canvas.0, t(TextKey::EngTabMonthly), chip_canvas.1, col_bg(), chip_canvas.2),
        ID_ENG_TAB_YEARLY => (chip_canvas.0, t(TextKey::EngTabYearly), chip_canvas.1, col_bg(), chip_canvas.2),
        ID_ENG_BTN_SAVE_CAL => (rgb(21, 128, 61), t(TextKey::EngBtnSaveCal), None, col_card(), None),
        ID_ENG_BTN_SYNC_CLOUD => (rgb(37, 99, 235), t(TextKey::EngBtnSyncCloud), None, col_card(), None),
        ID_ENG_BTN_REFRESH_INFO => (rgb(14, 116, 144), t(TextKey::EngBtnRefreshInfo), None, col_card(), None),
        ID_ENG_BTN_COPY_INFO => (neutral.0, t(TextKey::EngBtnCopyInfo), neutral.1, col_card(), neutral.2),
        ID_ENG_BTN_TOGGLE_MON => (rgb(21, 128, 61), t(TextKey::EngMonitorOn), None, col_bg(), None),
        _ => (neutral.0, "Action", neutral.1, col_card(), neutral.2),
    }
}

/// Resolves the LIVE dynamic label painted onto state-dependent owner-draw buttons
/// (used by both `draw_owner_button` and `agent_bridge` `gui inspect` for 100% parity).
pub(super) fn dynamic_button_label(id: u16) -> Option<String> {
    match id {
        ID_BTN_TOGGLE_LOG => {
            let show_log = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.show_log))
                    .unwrap_or(true)
            });
            Some(t(if show_log { TextKey::BtnHideLog } else { TextKey::BtnShowLog }).to_string())
        }
        ID_BTN_TOGGLE_RAW_DP => {
            let show_raw = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.show_raw_dp))
                    .unwrap_or(false)
            });
            Some(t(if show_raw { TextKey::BtnHideRawDp } else { TextKey::BtnShowRawDp }).to_string())
        }
        ID_BTN_LIVE_SYNC => {
            let live_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.live_sync))
                    .unwrap_or(true)
            });
            Some(t(if live_on { TextKey::BtnLiveSyncOn } else { TextKey::BtnLiveSyncOff }).to_string())
        }
        ID_BTN_THEME => Some(
            t(if is_light_theme() {
                TextKey::BtnThemeDark
            } else {
                TextKey::BtnThemeLight
            })
            .to_string(),
        ),
        ID_BTN_ENERGY_INFO => {
            let mon_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
                    .unwrap_or(true)
            });
            Some(t(if mon_on { TextKey::BtnEnergyInfo } else { TextKey::BtnEnergyOff }).to_string())
        }
        ID_ABOUT_BTN_HOTKEYS => {
            let hk_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.global_hotkeys))
                    .unwrap_or(false)
            });
            Some(
                t(if hk_on {
                    TextKey::AboutBtnHotkeysOn
                } else {
                    TextKey::AboutBtnHotkeysOff
                })
                .to_string(),
            )
        }
        ID_ABOUT_BTN_STARTUP => Some(
            t(if is_start_with_windows_enabled() {
                TextKey::AboutBtnStartupOn
            } else {
                TextKey::AboutBtnStartupOff
            })
            .to_string(),
        ),
        ID_ABOUT_BTN_AI_AUTH => {
            if let Some((_, badge)) = ai_consent::banner_status() {
                Some(format!("{}  [{badge}]", t(TextKey::AboutBtnAiAuth)))
            } else {
                Some(t(TextKey::AboutBtnAiAuth).to_string())
            }
        }
        ID_AIAUTH_BTN_REVEAL => Some(
            t(if ai_auth_code_revealed() {
                TextKey::AiAuthBtnHide
            } else {
                TextKey::AiAuthBtnReveal
            })
            .to_string(),
        ),
        ID_ENG_BTN_TOGGLE_MON => {
            let mon_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
                    .unwrap_or(true)
            });
            Some(
                t(if mon_on {
                    TextKey::EngMonitorOn
                } else {
                    TextKey::EngMonitorOff
                })
                .to_string(),
            )
        }
        ID_HOME_BTN_SEL_ALL => {
            let all_sel = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        Some(!vis.is_empty() && vis.iter().all(|i| s.selected_bulbs.contains(i)))
                    })
                    .unwrap_or(false)
            });
            Some(
                t(if all_sel {
                    TextKey::BtnDeselectAll
                } else {
                    TextKey::BtnSelectAll
                })
                .to_string(),
            )
        }
        ID_HOME_BTN_GROUP_OPEN => {
            let cnt = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.selected_group_indices().len()))
                    .unwrap_or(0)
            });
            if cnt >= 2 {
                Some(if i18n::active_lang() == Lang::PtBr {
                    format!("Controlar Grupo ({cnt}) ->")
                } else {
                    format!("Control Group ({cnt}) ->")
                })
            } else {
                Some(t(TextKey::BtnControlGroup).to_string())
            }
        }
        ID_HOME_ROW_REN_BASE..=ID_HOME_ROW_REN_END => {
            let slot = (id - ID_HOME_ROW_REN_BASE) as usize;
            let is_ren = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some(s.renaming_bulb_idx == Some(idx))
                    })
                    .unwrap_or(false)
            });
            Some(t(if is_ren { TextKey::BtnSave } else { TextKey::BtnRename }).to_string())
        }
        ID_HOME_ROW_PWR_BASE..=ID_HOME_ROW_PWR_END => {
            let slot = (id - ID_HOME_ROW_PWR_BASE) as usize;
            let is_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some(s.row_visual_status_at(idx).effective_power)
                    })
                    .unwrap_or(false)
            });
            Some(t(if is_on { TextKey::BtnTurnOff } else { TextKey::BtnTurnOn }).to_string())
        }
        ID_FLY_ROW_PWR_BASE..=ID_FLY_ROW_PWR_END => {
            let slot = (id - ID_FLY_ROW_PWR_BASE) as usize;
            let is_on = flyout_slot_is_on(slot);
            Some(t(if is_on { TextKey::BtnTurnOff } else { TextKey::BtnTurnOn }).to_string())
        }
        _ => None,
    }
}

pub(super) unsafe fn draw_owner_button(dis: &DRAWITEMSTRUCT) {
    let disabled = (dis.itemState & ODS_DISABLED) != 0;
    let selected = (dis.itemState & ODS_SELECTED) != 0;
    let focused = (dis.itemState & ODS_FOCUS) != 0;
    let id = dis.CtlID as u16;
    let (mut base_col, static_text, mut fg_custom, mut outer_bg, mut custom_border) = button_style(id);
    let mut dynamic_text: Option<String> = None;

    match id {
        ID_BTN_TOGGLE_LOG => {
            let show_log = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.show_log))
                    .unwrap_or(true)
            });
            if show_log {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::BtnHideLog).to_string());
            } else {
                base_col = col_btn_nav_bg();
                fg_custom = Some(col_btn_nav_fg());
                custom_border = Some(col_btn_nav_border());
                dynamic_text = Some(t(TextKey::BtnShowLog).to_string());
            }
        }
        ID_BTN_TOGGLE_RAW_DP => {
            let show_raw = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.show_raw_dp))
                    .unwrap_or(false)
            });
            dynamic_text = Some(t(if show_raw { TextKey::BtnHideRawDp } else { TextKey::BtnShowRawDp }).to_string());
        }
        ID_BTN_LIVE_SYNC => {
            let live_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.live_sync))
                    .unwrap_or(true)
            });
            if live_on {
                base_col = rgb(21, 128, 61);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::BtnLiveSyncOn).to_string());
            } else {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::BtnLiveSyncOff).to_string());
            }
        }
        ID_BTN_THEME => {
            base_col = col_btn_theme_bg();
            fg_custom = Some(col_btn_theme_fg());
            custom_border = Some(col_btn_theme_border());
            if is_light_theme() {
                dynamic_text = Some(t(TextKey::BtnThemeDark).to_string());
            } else {
                dynamic_text = Some(t(TextKey::BtnThemeLight).to_string());
            }
        }
        ID_BTN_ENERGY_INFO => {
            let mon_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
                    .unwrap_or(true)
            });
            if mon_on {
                base_col = rgb(5, 150, 105);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::BtnEnergyInfo).to_string());
            } else {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::BtnEnergyOff).to_string());
            }
        }
        ID_ABOUT_BTN_HOTKEYS => {
            let hk_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.global_hotkeys))
                    .unwrap_or(false)
            });
            if hk_on {
                base_col = rgb(21, 128, 61);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::AboutBtnHotkeysOn).to_string());
            } else {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::AboutBtnHotkeysOff).to_string());
            }
        }
        ID_ABOUT_BTN_STARTUP => {
            if is_start_with_windows_enabled() {
                base_col = rgb(21, 128, 61);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::AboutBtnStartupOn).to_string());
            } else {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::AboutBtnStartupOff).to_string());
            }
        }
        ID_ABOUT_BTN_AI_AUTH => {
            if let Some((tier, badge)) = ai_consent::banner_status() {
                base_col = if tier.is_high_risk() {
                    rgb(185, 28, 28)
                } else {
                    rgb(21, 128, 61)
                };
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(format!("{}  [{badge}]", t(TextKey::AboutBtnAiAuth)));
            }
        }
        ID_AIAUTH_CHK_ACCEPT => {
            let checked = ai_auth_terms_accepted();
            outer_bg = col_card();
            if checked {
                base_col = rgb(29, 78, 216);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(29, 78, 216) } else { rgb(147, 197, 253) });
                dynamic_text = Some("✓".to_string());
            } else {
                base_col = col_input_bg();
                custom_border = Some(rgb(100, 116, 139));
                dynamic_text = Some(String::new());
            }
        }
        ID_AIAUTH_CHK_ALLOW_CLOUD => {
            let checked = ai_auth_allow_cloud_checked();
            outer_bg = col_card();
            if checked {
                base_col = rgb(180, 83, 9);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(180, 83, 9) } else { rgb(251, 191, 36) });
                dynamic_text = Some("✓".to_string());
            } else {
                base_col = col_input_bg();
                custom_border = Some(rgb(100, 116, 139));
                dynamic_text = Some(String::new());
            }
        }
        ID_AIAUTH_BTN_REVEAL => {
            if ai_auth_code_revealed() {
                base_col = rgb(180, 83, 9);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::AiAuthBtnHide).to_string());
            } else {
                dynamic_text = Some(t(TextKey::AiAuthBtnReveal).to_string());
            }
        }
        ID_ENG_BTN_TOGGLE_MON => {
            let mon_on = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.cfg.energy_monitoring))
                    .unwrap_or(true)
            });
            if mon_on {
                base_col = rgb(21, 128, 61);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::EngMonitorOn).to_string());
            } else {
                base_col = col_btn_neutral_bg();
                fg_custom = Some(col_btn_neutral_fg());
                custom_border = Some(col_btn_neutral_border());
                dynamic_text = Some(t(TextKey::EngMonitorOff).to_string());
            }
        }
        ID_ENG_TAB_DAILY | ID_ENG_TAB_WEEKLY | ID_ENG_TAB_MONTHLY | ID_ENG_TAB_YEARLY => {
            let active = energy_active_period();
            let is_sel = matches!(
                (id, active),
                (ID_ENG_TAB_DAILY, crate::energy::EnergyPeriod::Daily)
                    | (ID_ENG_TAB_WEEKLY, crate::energy::EnergyPeriod::Weekly)
                    | (ID_ENG_TAB_MONTHLY, crate::energy::EnergyPeriod::Monthly)
                    | (ID_ENG_TAB_YEARLY, crate::energy::EnergyPeriod::Yearly)
            );
            if is_sel {
                base_col = rgb(37, 99, 235);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(29, 78, 216) } else { rgb(147, 197, 253) });
            }
        }
        ID_BTN_GROUP_ROUTES => {
            let ov_n = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.group_override_count()))
                    .unwrap_or(0)
            });
            if ov_n > 0 {
                base_col = rgb(14, 116, 144);
                dynamic_text = Some(format!("Per-Bulb Via ({ov_n})..."));
            }
        }
        ID_ROUTES_CHK_BASE..=ID_ROUTES_CHK_END => {
            let slot = (id - ID_ROUTES_CHK_BASE) as usize;
            let checked = routes_slot_is_checked(slot);
            outer_bg = if checked { col_row_sel_bg() } else { col_card() };
            if checked {
                base_col = rgb(29, 78, 216);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(29, 78, 216) } else { rgb(147, 197, 253) });
                dynamic_text = Some("✓".to_string());
            } else {
                base_col = col_input_bg();
                custom_border = Some(rgb(100, 116, 139));
                dynamic_text = Some(String::new());
            }
        }
        ID_HOME_BTN_SEL_ALL => {
            let all_sel = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        Some(!vis.is_empty() && vis.iter().all(|i| s.selected_bulbs.contains(i)))
                    })
                    .unwrap_or(false)
            });
            if all_sel {
                dynamic_text = Some(t(TextKey::BtnDeselectAll).to_string());
            }
        }
        ID_HOME_BTN_GROUP_OPEN => {
            let sel_n = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.selected_bulbs.len()))
                    .unwrap_or(0)
            });
            if sel_n >= 2 {
                base_col = rgb(5, 122, 85);
                dynamic_text = Some(if i18n::active_lang() == Lang::PtBr {
                    format!("Controlar Grupo ({sel_n}) ->")
                } else {
                    format!("Control Group ({sel_n}) ->")
                });
            } else {
                dynamic_text = Some(t(TextKey::BtnControlGroup).to_string());
            }
        }
        ID_HOME_ROW_SEL_BASE..=ID_HOME_ROW_SEL_END => {
            let slot = (id - ID_HOME_ROW_SEL_BASE) as usize;
            let checked = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some(s.selected_bulbs.contains(&idx))
                    })
                    .unwrap_or(false)
            });
            outer_bg = if checked { col_row_sel_bg() } else { col_row_bg() };
            if checked {
                base_col = rgb(29, 78, 216);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(29, 78, 216) } else { rgb(147, 197, 253) });
                dynamic_text = Some("✓".to_string());
            } else {
                base_col = col_input_bg();
                custom_border = Some(rgb(100, 116, 139));
                dynamic_text = Some(String::new());
            }
        }
        ID_HOME_ROW_REN_BASE..=ID_HOME_ROW_REN_END => {
            let slot = (id - ID_HOME_ROW_REN_BASE) as usize;
            let (is_ren, is_sel) = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some((s.renaming_bulb_idx == Some(idx), s.selected_bulbs.contains(&idx)))
                    })
                    .unwrap_or((false, false))
            });
            outer_bg = if is_sel { col_row_sel_bg() } else { col_row_bg() };
            if is_ren {
                base_col = rgb(5, 122, 85);
                fg_custom = None;
                custom_border = None;
                dynamic_text = Some(t(TextKey::BtnSave).to_string());
            }
        }
        ID_HOME_ROW_PWR_BASE..=ID_HOME_ROW_PWR_END => {
            let slot = (id - ID_HOME_ROW_PWR_BASE) as usize;
            let (is_on, is_sel) = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some((s.row_visual_status_at(idx).effective_power, s.selected_bulbs.contains(&idx)))
                    })
                    .unwrap_or((false, false))
            });
            outer_bg = if is_sel { col_row_sel_bg() } else { col_row_bg() };
            if is_on {
                base_col = rgb(185, 28, 28);
                dynamic_text = Some(t(TextKey::BtnTurnOff).to_string());
            } else {
                base_col = rgb(21, 128, 61);
                dynamic_text = Some(t(TextKey::BtnTurnOn).to_string());
            }
        }
        ID_HOME_ROW_OPEN_BASE..=ID_HOME_ROW_OPEN_END => {
            let slot = (id - ID_HOME_ROW_OPEN_BASE) as usize;
            let is_sel = UI.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| {
                        let s = g.as_ref()?;
                        let vis = s.home_visible_indices();
                        let idx = *vis.get(s.home_scroll + slot)?;
                        Some(s.selected_bulbs.contains(&idx))
                    })
                    .unwrap_or(false)
            });
            outer_bg = if is_sel { col_row_sel_bg() } else { col_row_bg() };
        }
        ID_FLY_ROW_CHK_BASE..=ID_FLY_ROW_CHK_END => {
            let slot = (id - ID_FLY_ROW_CHK_BASE) as usize;
            let checked = flyout_slot_is_checked(slot);
            outer_bg = if checked { col_row_sel_bg() } else { col_card() };
            if checked {
                base_col = rgb(29, 78, 216);
                fg_custom = Some(rgb(255, 255, 255));
                custom_border = Some(if is_light_theme() { rgb(29, 78, 216) } else { rgb(147, 197, 253) });
                dynamic_text = Some("✓".to_string());
            } else {
                base_col = col_input_bg();
                custom_border = Some(rgb(100, 116, 139));
                dynamic_text = Some(String::new());
            }
        }
        ID_FLY_ROW_PWR_BASE..=ID_FLY_ROW_PWR_END => {
            let slot = (id - ID_FLY_ROW_PWR_BASE) as usize;
            let checked = flyout_slot_is_checked(slot);
            let is_on = flyout_slot_is_on(slot);
            outer_bg = if checked { col_row_sel_bg() } else { col_card() };
            if is_on {
                base_col = rgb(185, 28, 28);
                dynamic_text = Some(t(TextKey::BtnTurnOff).to_string());
            } else {
                base_col = rgb(21, 128, 61);
                dynamic_text = Some(t(TextKey::BtnTurnOn).to_string());
            }
        }
        ID_FLY_BTN_COL_BASE..=ID_FLY_BTN_COL_END => {
            dynamic_text = Some(String::new());
            custom_border = Some(if is_light_theme() {
                scale_colorref(base_col, 72, 100)
            } else {
                rgb(203, 213, 225)
            });
        }
        _ => {}
    }

    let text = dynamic_text.as_deref().unwrap_or(static_text);
    let fg = if disabled {
        col_btn_disabled_fg()
    } else {
        fg_custom.unwrap_or(rgb(255, 255, 255))
    };
    let hovered = !disabled
        && !selected
        && !G_AUDIT_MODE.load(Ordering::Relaxed)
        && (dis.hwndItem as usize) == G_HOVER_BTN_HWND.load(Ordering::Acquire);
    let is_light_surface_btn = is_light_theme() && fg != rgb(255, 255, 255) && id != ID_BTN_COL_YELLOW;

    let fill = if disabled {
        col_btn_disabled_bg()
    } else if selected {
        if is_light_surface_btn {
            scale_colorref(base_col, 88, 100)
        } else {
            scale_colorref(base_col, 82, 100)
        }
    } else if hovered {
        if is_light_surface_btn {
            scale_colorref(base_col, 93, 100)
        } else {
            lighten_colorref(base_col, 18)
        }
    } else {
        base_col
    };
    let border = if disabled {
        col_btn_disabled_border()
    } else if focused {
        col_btn_focus_border()
    } else if hovered {
        if is_light_surface_btn {
            rgb(100, 116, 139)
        } else if is_light_theme() {
            scale_colorref(base_col, 78, 100)
        } else {
            lighten_colorref(custom_border.unwrap_or_else(col_btn_default_border), 36)
        }
    } else if let Some(cb) = custom_border {
        cb
    } else if is_light_theme() {
        scale_colorref(fill, 84, 100)
    } else {
        col_btn_default_border()
    };

    let bw = (dis.rcItem.right - dis.rcItem.left).max(1);
    let bh = (dis.rcItem.bottom - dis.rcItem.top).max(1);
    let mem_dc = CreateCompatibleDC(dis.hDC);
    let mem_bmp = if !mem_dc.is_null() {
        CreateCompatibleBitmap(dis.hDC, bw, bh)
    } else {
        ptr::null_mut()
    };
    let use_buf = !mem_dc.is_null() && !mem_bmp.is_null();
    let old_bmp = if use_buf {
        SelectObject(mem_dc, mem_bmp)
    } else {
        ptr::null_mut()
    };
    let target_dc = if use_buf { mem_dc } else { dis.hDC };
    let draw_rc = if use_buf {
        RECT { left: 0, top: 0, right: bw, bottom: bh }
    } else {
        dis.rcItem
    };

    let dc_brush = GetStockObject(DC_BRUSH) as HBRUSH;
    SetDCBrushColor(target_dc, outer_bg);
    FillRect(target_dc, &draw_rc, dc_brush);

    let rad = sc(8, G_SCALE_PCT.load(Ordering::Relaxed));
    draw_round_box(target_dc, draw_rc, fill, border, rad);
    if focused && !disabled {
        let inner = RECT {
            left: draw_rc.left + 1,
            top: draw_rc.top + 1,
            right: draw_rc.right - 1,
            bottom: draw_rc.bottom - 1,
        };
        draw_round_box(target_dc, inner, fill, col_btn_focus_inner_border(), rad.saturating_sub(1).max(2));
    }
    if !text.is_empty() {
        let font = G_FONT_BOLD.load(Ordering::Relaxed) as HFONT;
        if G_AUDIT_COLLECT.load(Ordering::Relaxed) {
            let prev_bg = G_AUDIT_DRAW_BG.swap(fill, Ordering::Relaxed);
            G_AUDIT_DRAW_CTRL_ID.store(id as u32, Ordering::Relaxed);
            draw_text(target_dc, text, draw_rc, fg, font, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            G_AUDIT_DRAW_CTRL_ID.store(0, Ordering::Relaxed);
            G_AUDIT_DRAW_BG.store(prev_bg, Ordering::Relaxed);
        } else {
            draw_text(target_dc, text, draw_rc, fg, font, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
    }

    if use_buf {
        BitBlt(
            dis.hDC,
            dis.rcItem.left,
            dis.rcItem.top,
            bw,
            bh,
            mem_dc,
            0,
            0,
            SRCCOPY,
        );
        SelectObject(mem_dc, old_bmp);
        DeleteObject(mem_bmp);
        DeleteDC(mem_dc);
    } else if !mem_dc.is_null() {
        DeleteDC(mem_dc);
    }
}

static G_HOVER_SLIDER_HWND: AtomicUsize = AtomicUsize::new(0);
const SUBCLASS_SLIDER_PAINT_ID: usize = 0x5B1B_0002;

/// Maps `temp_pct` (`0..=100`) to approximate Kelvin (`2700K` at 0%, `4500K` at 50%, `6500K` at 100%,
/// rounded cleanly to 50K steps so preset buttons match exact labels).
fn white_temp_kelvin_approx(temp_pct: u32) -> u32 {
    let p = temp_pct.min(100);
    let raw = if p <= 50 {
        2700 + (p * 1800) / 50
    } else {
        4500 + ((p - 50) * 2000) / 50
    };
    ((raw + 25) / 50) * 50
}

/// Perceptual relative luma (`0.0..=1.0`, Rec. 709) used to guard against washed-out bright
/// hues (Yellow, Cyan, Lime, Pastel Pink, Pure White, 4500K) on white Light Mode cards.
#[inline]
fn perceptual_luma(c: COLORREF) -> f32 {
    let (r, g, b) = colorref_to_rgb(c);
    (0.2126 * (r as f32) + 0.7152 * (g as f32) + 0.0722 * (b as f32)) / 255.0
}

/// Ensures `c` remains clearly visible on white Light Mode surfaces by capping its perceptual
/// luminance at `max_luma` while faithfully preserving its real hue (e.g. `#FFFF00` -> rich gold,
/// `#00FFFF` -> vivid teal-cyan, `#FFFFFF`/4500K -> warm champagne/slate). Never alters dark hues.
fn ensure_light_mode_chroma(c: COLORREF, max_luma: f32) -> COLORREF {
    let (r, g, b) = colorref_to_rgb(c);
    let luma = perceptual_luma(c);
    if luma <= max_luma {
        return c;
    }
    let max_ch = r.max(g).max(b);
    let min_ch = r.min(g).min(b);
    if max_ch.saturating_sub(min_ch) < 24 {
        // Near-achromatic light color (pure white / 4500K pearl): give a refined warm-champagne tone
        // capped at `max_luma` so tracks, dots, and borders never vanish into `#FFFFFF`.
        let scale = (max_luma / 0.72).clamp(0.45, 1.0);
        return rgb(
            (194.0 * scale).round().clamp(0.0, 255.0) as u8,
            (172.0 * scale).round().clamp(0.0, 255.0) as u8,
            (126.0 * scale).round().clamp(0.0, 255.0) as u8,
        );
    }
    let scale = (max_luma / luma).clamp(0.35, 1.0);
    rgb(
        ((r as f32) * scale).round().clamp(0.0, 255.0) as u8,
        ((g as f32) * scale).round().clamp(0.0, 255.0) as u8,
        ((b as f32) * scale).round().clamp(0.0, 255.0) as u8,
    )
}

/// Ensures `c` remains clearly visible on dark `#1B1F29` cards while keeping vivid & bright
/// real bulb colors (`perceptual_luma >= min_luma`, including Red `#FF0000`, Orange, Yellow,
/// Green, Cyan, Magenta, Violet, 2700K..6500K, and White) 100% BIT-FOR-BIT UNCHANGED!
/// Only ultra-dark or deep-blue hues (e.g. Pure Blue `#0000FF`, Deep Navy, Deep Crimson, Black)
/// are gently lifted while preserving their exact hue angle so they never vanish on Dark Mode.
fn ensure_dark_mode_chroma(c: COLORREF, min_luma: f32) -> COLORREF {
    let luma = perceptual_luma(c);
    if luma >= min_luma {
        return c;
    }
    let (r, g, b) = colorref_to_rgb(c);
    let max_ch = r.max(g).max(b);
    let min_ch = r.min(g).min(b);
    if max_ch.saturating_sub(min_ch) < 24 {
        // Near-achromatic dark color (black / dark charcoal): lift to luminous cool-silver
        return rgb(138, 152, 174);
    }
    // Step 1: scale proportionally up to `max_ch = 255` (preserves 100% pure hue, e.g. Deep Crimson -> Red)
    let max_scale = 255.0 / (max_ch as f32);
    let needed_scale = if luma > 0.001 { min_luma / luma } else { max_scale };
    let s = max_scale.min(needed_scale);
    let mut rf = (r as f32) * s;
    let mut gf = (g as f32) * s;
    let mut bf = (b as f32) * s;
    let l2 = (0.2126 * rf + 0.7152 * gf + 0.0722 * bf) / 255.0;
    if l2 < min_luma {
        // Step 2: exclusively deep blue/indigo (where even B=255 has low Rec. 709 luma = 0.072).
        // Mix minimally toward white (exact hue angle preserved) to guarantee crisp Dark Mode contrast.
        let target = min_luma.max(0.27);
        let t = ((target - l2) / (1.0 - l2)).clamp(0.0, 1.0);
        rf += (255.0 - rf) * t;
        gf += (255.0 - gf) * t;
        bf += (255.0 - bf) * t;
    }
    rgb(
        rf.round().clamp(0.0, 255.0) as u8,
        gf.round().clamp(0.0, 255.0) as u8,
        bf.round().clamp(0.0, 255.0) as u8,
    )
}

/// Computes theme-aware `(bg, fg, border)` colors for an Active Mode pill softly tinted by the
/// bulb's real emitted `accent` color (RGB color, live Kelvin temperature, or Scene hue).
/// Dark Mode keeps vivid real hues untouched via `ensure_dark_mode_chroma` — using the **100% pure
/// real color** on the pill border (`bd = vis_accent`) + a rich 24% real-color dark glass fill +
/// crisp ice-white text (`#F8FAFC`) so the badge glows authentically without clashing with solid
/// clickable buttons; Light Mode caps bright accents via `ensure_light_mode_chroma` so Yellow,
/// Cyan, Lime, and White stay crisp against `#FFFFFF` cards — guaranteeing WCAG AAA (>= 7:1)
/// text readability everywhere!
fn mode_pill_colors(accent: COLORREF, light_mode: bool) -> (COLORREF, COLORREF, COLORREF) {
    if light_mode {
        let base_bg = rgb(241, 245, 249);
        let base_bd = rgb(148, 163, 184);
        let vis_accent = ensure_light_mode_chroma(accent, 0.56);
        let bg = lerp_colorref(base_bg, vis_accent, 0.16);
        let bd = lerp_colorref(base_bd, vis_accent, 0.58);
        (bg, rgb(15, 23, 42), bd)
    } else {
        let base_bg = rgb(27, 31, 41);
        let vis_accent = ensure_dark_mode_chroma(accent, 0.20);
        let bg = lerp_colorref(base_bg, vis_accent, 0.24);
        (bg, rgb(248, 250, 252), vis_accent)
    }
}

/// Evaluates the smooth 2700K (warm amber) -> 4500K (neutral pearl) -> 6500K (cool daylight) spectrum.
fn kelvin_gradient_color(t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let warm = rgb(245, 158, 11);
    let neutral = rgb(254, 249, 232);
    let cool = rgb(96, 165, 250);
    if t <= 0.5 {
        lerp_colorref(warm, neutral, t * 2.0)
    } else {
        lerp_colorref(neutral, cool, (t - 0.5) * 2.0)
    }
}

/// Evaluates the 3-stop active track gradient `(left, mid, right)` and thumb core color for the
/// Brightness slider so it faithfully reflects the bulb's real emitted light across every mode:
///   - `colour`: live bulb RGB color (with contrast floor/ceiling guards for Dark & Light cards)
///   - `white`: live White Kelvin temperature (`2700K` warm amber -> `4500K` neutral pearl -> `6500K` cool blue)
///   - `scene`: thematic gradient matching the active animated scene (Night/Read/Work/Leisure/Colorful)
fn brightness_track_palette(
    work_mode: &str,
    bulb_rgb: (u8, u8, u8),
    temp_pct: u32,
    scene_index: Option<usize>,
    light_mode: bool,
    rail_bg: COLORREF,
) -> ([COLORREF; 3], COLORREF) {
    match work_mode {
        "colour" => {
            let hi = if light_mode {
                ensure_light_mode_chroma(rgb(bulb_rgb.0, bulb_rgb.1, bulb_rgb.2), 0.58)
            } else {
                ensure_dark_mode_chroma(rgb(bulb_rgb.0, bulb_rgb.1, bulb_rgb.2), 0.20)
            };
            let c0 = lerp_colorref(rail_bg, hi, 0.45);
            let c1 = lerp_colorref(rail_bg, hi, 0.78);
            ([c0, c1, hi], hi)
        }
        "scene" => match scene_index {
            Some(0) => {
                // Night: twilight indigo -> warm nightlight amber
                let c0 = rgb(99, 102, 241);
                let c1 = rgb(217, 119, 6);
                let c2 = rgb(251, 191, 36);
                ([c0, c1, c2], c2)
            }
            Some(1) => {
                // Read: soft comfortable neutral-warm reading white
                let hi = if light_mode { rgb(218, 186, 118) } else { kelvin_gradient_color(0.45) };
                ([lerp_colorref(rail_bg, hi, 0.48), lerp_colorref(rail_bg, hi, 0.80), hi], hi)
            }
            Some(2) => {
                // Working: crisp cool daylight blue
                let c0 = rgb(37, 99, 235);
                let c1 = rgb(56, 189, 248);
                let c2 = if light_mode { rgb(37, 99, 235) } else { rgb(125, 211, 252) };
                ([c0, c1, c2], c0)
            }
            Some(3) => {
                // Leisure: calm emerald-teal
                let c0 = rgb(13, 148, 136);
                let c1 = rgb(20, 184, 166);
                let c2 = rgb(52, 211, 153);
                ([c0, c1, c2], c1)
            }
            _ => {
                // Soft / Colorful / Dazzling / Gorgeous: lively prismatic spectrum
                let c0 = rgb(249, 115, 22);
                let c1 = rgb(236, 72, 153);
                let c2 = rgb(99, 102, 241);
                ([c0, c1, c2], rgb(168, 85, 247))
            }
        },
        _ => {
            // White mode: reflect the live Kelvin temperature (0%=2700K amber -> 50%=4500K pearl -> 100%=6500K ice-blue)
            let t = (temp_pct.min(100) as f32) / 100.0;
            let k_col = if light_mode {
                ensure_light_mode_chroma(kelvin_gradient_color(t), 0.62)
            } else {
                kelvin_gradient_color(t)
            };
            let c0 = lerp_colorref(rail_bg, k_col, 0.48);
            let c1 = lerp_colorref(rail_bg, k_col, 0.80);
            ([c0, c1, k_col], k_col)
        }
    }
}

#[inline]
fn sample_3stop_gradient(stops: [COLORREF; 3], t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.5 {
        lerp_colorref(stops[0], stops[1], t * 2.0)
    } else {
        lerp_colorref(stops[1], stops[2], (t - 0.5) * 2.0)
    }
}

/// Reads the live brightness-slider visual state (using the live `White` slider position when
/// available so dragging White Temperature updates the Brightness track color in real time!).
unsafe fn current_bright_slider_palette(rail_bg: COLORREF) -> ([COLORREF; 3], COLORREF) {
    let (work_mode, bulb_rgb, saved_temp, scene_idx, h_temp_slider) = UI.with(|c| {
        c.try_borrow()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|st| {
                    (
                        st.bulb.work_mode.clone(),
                        st.bulb.rgb,
                        st.bulb.temp_pct,
                        st.bulb.scene_index,
                        st.h_slider_temp,
                    )
                })
            })
            .unwrap_or_else(|| ("white".to_string(), (255, 190, 90), 50, None, 0))
    });
    let live_temp = if h_temp_slider != 0 && IsWindow(h_temp_slider as HWND) != 0 {
        (SendMessageW(h_temp_slider as HWND, TBM_GETPOS, 0, 0) as i32).clamp(0, 100) as u32
    } else {
        saved_temp
    };
    brightness_track_palette(&work_mode, bulb_rgb, live_temp, scene_idx, is_light_theme(), rail_bg)
}

/// Flicker-free double-buffered modern Windows 11 TrackBar renderer for Brightness & White Temp
/// sliders. Uses native `TBM_GETCHANNELRECT` / `TBM_GETTHUMBRECT` / `TBM_GETPOS` so keyboard,
/// mouse dragging, accessibility (NVDA/Narrator), `--ui-audit`, and `--agent-bridge` remain 100%
/// native while painting smooth rounded gradient tracks (live RGB / Fluent blue for Brightness,
/// continuous 2700K -> 4500K -> 6500K Kelvin spectrum for White Temp) and modern circular thumbs.
unsafe fn paint_modern_slider(hw: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc_win = BeginPaint(hw, &mut ps);
    let mut cr = RECT::default();
    GetClientRect(hw, &mut cr);
    let cw = (cr.right - cr.left).max(1);
    let ch = (cr.bottom - cr.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc_win);
    let mem_bmp = CreateCompatibleBitmap(hdc_win, cw, ch);
    let old_bmp = SelectObject(mem_dc, mem_bmp);

    let dc_brush = GetStockObject(DC_BRUSH) as HBRUSH;
    SetDCBrushColor(mem_dc, col_card());
    FillRect(mem_dc, &cr, dc_brush);

    let ctrl_id = GetDlgCtrlID(hw) as u16;
    let enabled = IsWindowEnabled(hw) != 0;
    let focused = GetFocus() == hw;
    let hovered = enabled
        && !G_AUDIT_MODE.load(Ordering::Relaxed)
        && (hw as usize) == G_HOVER_SLIDER_HWND.load(Ordering::Acquire);
    let p = G_SCALE_PCT.load(Ordering::Relaxed);
    let s = |v: i32| sc(v, p);

    let mut ch_rc = RECT::default();
    SendMessageW(hw, TBM_GETCHANNELRECT, 0, &mut ch_rc as *mut RECT as LPARAM);
    if ch_rc.right <= ch_rc.left {
        ch_rc = RECT { left: s(8), top: 0, right: (cw - s(8)).max(s(16)), bottom: ch };
    }
    let mut th_rc = RECT::default();
    SendMessageW(hw, TBM_GETTHUMBRECT, 0, &mut th_rc as *mut RECT as LPARAM);

    let mid_y = ch / 2;
    let bar_h = s(8).max(6);
    let bar_r = RECT {
        left: ch_rc.left,
        top: mid_y - bar_h / 2,
        right: ch_rc.right,
        bottom: mid_y + (bar_h + 1) / 2,
    };
    let bar_w = (bar_r.right - bar_r.left).max(1);

    let saved = SaveDC(mem_dc);
    let rgn = CreateRoundRectRgn(bar_r.left, bar_r.top, bar_r.right + 1, bar_r.bottom + 1, bar_h, bar_h);
    if !rgn.is_null() {
        SelectClipRgn(mem_dc, rgn);
    }

    let rail_bg = if is_light_theme() { rgb(226, 232, 240) } else { rgb(48, 57, 74) };
    let (bright_stops, bright_thumb) = if ctrl_id == ID_SLIDER_BRIGHT {
        current_bright_slider_palette(rail_bg)
    } else {
        ([rail_bg, rail_bg, rail_bg], rgb(37, 99, 235))
    };

    if !enabled {
        SetDCBrushColor(mem_dc, col_btn_disabled_bg());
        FillRect(mem_dc, &bar_r, dc_brush);
    } else if ctrl_id == ID_SLIDER_TEMP {
        let steps = (bar_w / 3).clamp(24, 128);
        for i in 0..steps {
            let x0 = bar_r.left + (bar_w * i) / steps;
            let x1 = bar_r.left + (bar_w * (i + 1)) / steps;
            if x1 <= x0 {
                continue;
            }
            let t = (i as f32 + 0.5) / (steps as f32);
            SetDCBrushColor(mem_dc, kelvin_gradient_color(t));
            let seg = RECT { left: x0, top: bar_r.top, right: x1, bottom: bar_r.bottom };
            FillRect(mem_dc, &seg, dc_brush);
        }
    } else {
        SetDCBrushColor(mem_dc, rail_bg);
        FillRect(mem_dc, &bar_r, dc_brush);

        let pos = (SendMessageW(hw, TBM_GETPOS, 0, 0) as i32).clamp(1, 100);
        let frac = ((pos - 1) as f32) / 99.0;
        let fill_w = ((bar_w as f32) * frac).round() as i32;
        if fill_w > 0 {
            let steps = (fill_w / 3).clamp(1, 96);
            for i in 0..steps {
                let x0 = bar_r.left + (fill_w * i) / steps;
                let x1 = bar_r.left + (fill_w * (i + 1)) / steps;
                if x1 <= x0 {
                    continue;
                }
                let t = (i as f32 + 0.5) / (steps as f32);
                SetDCBrushColor(mem_dc, sample_3stop_gradient(bright_stops, t));
                let seg = RECT { left: x0, top: bar_r.top, right: x1, bottom: bar_r.bottom };
                FillRect(mem_dc, &seg, dc_brush);
            }
        }
    }

    if saved != 0 {
        RestoreDC(mem_dc, saved);
    }
    if !rgn.is_null() {
        DeleteObject(rgn);
    }

    // Crisp 1px rounded outline around track
    let old_br = SelectObject(mem_dc, GetStockObject(NULL_BRUSH));
    let old_pen = SelectObject(mem_dc, GetStockObject(DC_PEN));
    let track_bd = if !enabled {
        col_btn_disabled_border()
    } else if is_light_theme() {
        rgb(186, 199, 214)
    } else {
        rgb(66, 78, 98)
    };
    SetDCPenColor(mem_dc, track_bd);
    RoundRect(mem_dc, bar_r.left, bar_r.top, bar_r.right, bar_r.bottom, bar_h, bar_h);

    // Modern Windows 11 circular thumb aligned exactly with native thumb center
    let outer_r = s(9).max(7).min((ch / 2 - 1).max(6));
    let inner_r = if hovered || focused {
        (outer_r - s(4).max(3)).max(4)
    } else {
        (outer_r - s(5).max(3)).max(3)
    };
    let raw_cx = if th_rc.right > th_rc.left {
        (th_rc.left + th_rc.right) / 2
    } else {
        let pos = SendMessageW(hw, TBM_GETPOS, 0, 0) as i32;
        let frac = if ctrl_id == ID_SLIDER_TEMP {
            (pos.clamp(0, 100) as f32) / 100.0
        } else {
            ((pos.clamp(1, 100) - 1) as f32) / 99.0
        };
        bar_r.left + ((bar_w as f32) * frac).round() as i32
    };
    let cx = raw_cx.clamp(outer_r + 1, (cw - outer_r - 2).max(outer_r + 1));
    let cy = mid_y;

    let core_col = if !enabled {
        col_muted()
    } else if ctrl_id == ID_SLIDER_TEMP {
        let is_white_mode = UI.with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|st| st.bulb.work_mode == "white"))
                .unwrap_or(true)
        });
        if is_white_mode {
            let pos = (SendMessageW(hw, TBM_GETPOS, 0, 0) as i32).clamp(0, 100);
            kelvin_gradient_color((pos as f32) / 100.0)
        } else {
            // Subtle muted thumb core when RGB or Scene is active (still 1-click draggable to switch to White!)
            col_muted()
        }
    } else {
        bright_thumb
    };

    let ring_bg = if is_light_theme() { rgb(255, 255, 255) } else { rgb(241, 245, 249) };
    let ring_bd = if !enabled {
        col_btn_disabled_border()
    } else if hovered || focused {
        rgb(37, 99, 235)
    } else if is_light_theme() {
        rgb(148, 163, 184)
    } else {
        rgb(71, 85, 105)
    };

    SelectObject(mem_dc, GetStockObject(DC_BRUSH));
    SetDCBrushColor(mem_dc, ring_bg);
    SetDCPenColor(mem_dc, ring_bd);
    Ellipse(mem_dc, cx - outer_r, cy - outer_r, cx + outer_r + 1, cy + outer_r + 1);

    let core_bd = scale_colorref(core_col, 82, 100);
    SetDCBrushColor(mem_dc, core_col);
    SetDCPenColor(mem_dc, core_bd);
    Ellipse(mem_dc, cx - inner_r, cy - inner_r, cx + inner_r + 1, cy + inner_r + 1);

    SelectObject(mem_dc, old_br);
    SelectObject(mem_dc, old_pen);

    BitBlt(hdc_win, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);
    EndPaint(hw, &ps);
}

unsafe extern "system" fn slider_paint_subclass_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    uid: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            paint_modern_slider(hwnd);
            return 0;
        }
        WM_MOUSEMOVE => {
            if IsWindowEnabled(hwnd) != 0 {
                let cur = hwnd as usize;
                let prev = G_HOVER_SLIDER_HWND.swap(cur, Ordering::AcqRel);
                if prev != cur {
                    if prev != 0 && IsWindow(prev as HWND) != 0 {
                        InvalidateRect(prev as HWND, ptr::null(), 0);
                    }
                    InvalidateRect(hwnd, ptr::null(), 0);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as DWORD,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
            }
        }
        WM_MOUSELEAVE => {
            if G_HOVER_SLIDER_HWND
                .compare_exchange(hwnd as usize, 0, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                InvalidateRect(hwnd, ptr::null(), 0);
            }
        }
        WM_SETCURSOR => {
            if IsWindowEnabled(hwnd) != 0 {
                let hc = LoadCursorW(ptr::null_mut(), IDC_HAND);
                if !hc.is_null() {
                    SetCursor(hc);
                    return 1;
                }
            }
        }
        WM_NCDESTROY => {
            let _ = G_HOVER_SLIDER_HWND.compare_exchange(hwnd as usize, 0, Ordering::AcqRel, Ordering::Relaxed);
            let _ = RemoveWindowSubclass(hwnd, slider_paint_subclass_proc, uid);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

pub(super) unsafe fn attach_slider_paint_subclass(hwnd: HWND) {
    if !hwnd.is_null() && IsWindow(hwnd) != 0 {
        let _ = SetWindowSubclass(hwnd, slider_paint_subclass_proc, SUBCLASS_SLIDER_PAINT_ID, 0);
    }
}

struct HomeRowSnap {
    name: String,
    model_short: String,
    ip: String,
    lan_port: u16,
    ble_mac: String,
    ble_rssi: Option<i16>,
    visual: RowBadgeDisplay,
    online: Option<bool>,
    work_mode: String,
    brightness_pct: u32,
    rgb: (u8, u8, u8),
    selected: bool,
    is_renaming: bool,
}

struct PaintSnap {
    scale_pct: u32,
    view: MainView,
    busy: bool,
    busy_text: String,
    bulb: BulbState,
    active_visual: RowBadgeDisplay,
    bulb_name: String,
    model_short: String,
    bulb_count: usize,
    visible_count: usize,
    bulbs_on_count: usize,
    ble_on_count: usize,
    ble_ready_count: usize,
    ble_offline_count: usize,
    visible_offline_count: usize,
    selected_count: usize,
    selected_names: Vec<String>,
    group_names: Vec<(String, bool, String)>,
    home_scroll: usize,
    home_rows: Vec<HomeRowSnap>,
    via_raw: String,
    via_label: String,
    ble_probe_busy: bool,
    ble_radio_err: Option<String>,
    show_log: bool,
    show_raw_dp: bool,
    last_log: String,
    profile: DeviceProfile,
    font_title: usize,
    font_bold: usize,
    font_ui: usize,
}

fn via_short_label(raw: &str) -> String {
    match raw {
        "lan" => "LAN".to_string(),
        "qr" => "Cloud QR".to_string(),
        "dev" => "Tuya Dev".to_string(),
        "ble" => "BLE".to_string(),
        _ => "Auto".to_string(),
    }
}

pub(super) unsafe fn paint_window(hwnd: HWND) {
    let snap = UI.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let visible_indices = st.home_visible_indices();
        let mut ble_on_count = 0usize;
        let mut ble_ready_count = 0usize;
        let mut ble_offline_count = 0usize;
        let mut visible_offline_count = 0usize;
        for &idx in &visible_indices {
            let vis_st = st.row_visual_status_at(idx);
            match vis_st.status {
                RowVisualStatus::Offline => {
                    visible_offline_count += 1;
                    ble_offline_count += 1;
                }
                RowVisualStatus::On => {
                    ble_on_count += 1;
                    ble_ready_count += 1;
                }
                RowVisualStatus::Off => {
                    if st.cfg.transport == "ble" {
                        ble_ready_count += 1;
                    }
                }
                RowVisualStatus::BleReady => {
                    ble_ready_count += 1;
                }
                RowVisualStatus::BleScanning | RowVisualStatus::BleUnknown => {}
            }
        }
        let mut home_rows = Vec::with_capacity(HOME_VISIBLE_ROWS);
        if st.view == MainView::Home {
            for slot in 0..HOME_VISIBLE_ROWS {
                let Some(&idx) = visible_indices.get(st.home_scroll + slot) else { break };
                let Some(b) = st.cfg.bulbs.get(idx) else { break };
                let bs = st.bulb_state_at(idx);
                let (_, ble_rssi, _) = st.ble_status_for_bulb(idx);
                let visual = st.row_visual_status_at(idx);
                home_rows.push(HomeRowSnap {
                    name: b.name.clone(),
                    model_short: b.profile.model_display_short(26),
                    ip: b.ip.clone(),
                    lan_port: b.lan_port,
                    ble_mac: normalize_mac(&b.ble_mac),
                    ble_rssi,
                    visual,
                    online: bs.online,
                    work_mode: bs.work_mode,
                    brightness_pct: bs.brightness_pct,
                    rgb: bs.rgb,
                    selected: st.selected_bulbs.contains(&idx),
                    is_renaming: st.renaming_bulb_idx == Some(idx),
                });
            }
        }
        let selected_names: Vec<String> = st
            .selected_bulbs
            .iter()
            .filter_map(|&idx| st.cfg.bulbs.get(idx).map(|b| b.name.clone()))
            .collect();
        let group_names: Vec<(String, bool, String)> = st
            .active_group_indices()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|idx| {
                let b = st.cfg.bulbs.get(idx)?;
                let ov = BulbEntry::normalize_via_override(&b.group_via_override);
                let ov_lbl = if ov.is_empty() {
                    String::new()
                } else {
                    via_short_label(&ov)
                };
                Some((b.name.clone(), st.row_visual_status_at(idx).effective_power, ov_lbl))
            })
            .collect();
        let active_visual = st.row_visual_status_at(st.cfg.active_bulb_index);
        Some(PaintSnap {
            scale_pct: st.scale_pct,
            view: st.view.clone(),
            busy: st.busy,
            busy_text: st.busy_text.clone(),
            bulb: st.bulb.clone(),
            active_visual,
            bulb_name: st.cfg.device_name.clone(),
            model_short: st.cfg.profile.model_display_short(26),
            bulb_count: st.cfg.bulbs.len(),
            visible_count: visible_indices.len(),
            bulbs_on_count: st.bulbs_on_count(),
            ble_on_count,
            ble_ready_count,
            ble_offline_count,
            visible_offline_count,
            selected_count: st.selected_bulbs.len(),
            selected_names,
            group_names,
            home_scroll: st.home_scroll,
            home_rows,
            via_raw: st.cfg.transport.clone(),
            via_label: via_short_label(&st.cfg.transport),
            ble_probe_busy: st.ble_probe_busy,
            ble_radio_err: st.ble_radio_err.clone(),
            show_log: st.cfg.show_log,
            show_raw_dp: st.show_raw_dp,
            last_log: st.logs.last().cloned().unwrap_or_default(),
            profile: st.effective_detail_profile(),
            font_title: st.font_title,
            font_bold: st.font_bold,
            font_ui: st.font_ui,
        })
    });

    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc_win = BeginPaint(hwnd, &mut ps);
    let mut cr = RECT::default();
    GetClientRect(hwnd, &mut cr);
    let cw = (cr.right - cr.left).max(1);
    let ch = (cr.bottom - cr.top).max(1);

    let mem_dc = CreateCompatibleDC(hdc_win);
    let mem_bmp = CreateCompatibleBitmap(hdc_win, cw, ch);
    let old_bmp = SelectObject(mem_dc, mem_bmp);

    let bg_br = CreateSolidBrush(col_bg());
    FillRect(mem_dc, &cr, bg_br);
    DeleteObject(bg_br);

    if let Some(d) = snap {
        let p = d.scale_pct;
        let s = |v: i32| sc(v, p);
        let rad = s(10);
        let f_title = d.font_title as HFONT;
        let f_bold = d.font_bold as HFONT;
        let f_ui = d.font_ui as HFONT;

        // =================================================================
        // SHARED HEADER CARD (y: 12..66)
        // =================================================================
        let qr_expired = is_qr_session_expired();
        G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
        draw_round_box(
            mem_dc,
            RECT { left: s(16), top: s(12), right: cw - s(16), bottom: s(66) },
            col_card(),
            if qr_expired && !d.busy { col_amber() } else { col_border() },
            rad,
        );
        let ai_active = ai_consent::banner_status();
        let header_title = if G_DEMO_MODE.load(Ordering::Relaxed) {
            format!(
                "SmartBulb-LAN v{} [DEMO] — Virtual Bulbs",
                env!("CARGO_PKG_VERSION")
            )
        } else {
            format!(
                "SmartBulb-LAN v{}  (Local Wi-Fi, Cloud & BLE)",
                env!("CARGO_PKG_VERSION")
            )
        };
        let header_text_right = if ai_active.is_some() { s(484) } else { s(550) };
        draw_text(
            mem_dc,
            &header_title,
            RECT { left: s(28), top: s(14), right: header_text_right, bottom: s(42) },
            col_text(),
            f_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let sub = if d.busy {
            format!("{} {}", t(TextKey::HdrRunningPrefix), truncate_chars(&d.busy_text, 64))
        } else {
            let lbl_bulbs = t(TextKey::HdrMyBulbs);
            let lbl_sel = t(TextKey::HdrSelected);
            match d.view {
                MainView::Home => {
                    if d.via_raw == "ble" {
                        if d.ble_probe_busy {
                            format!(
                                "{lbl_bulbs}: {}/{} | Via: BLE | Checking nearby Bluetooth LE...",
                                d.visible_count, d.bulb_count
                            )
                        } else if d.ble_radio_err.is_some() {
                            format!(
                                "{lbl_bulbs}: {}/{} | Via: BLE | Bluetooth adapter OFF or unavailable",
                                d.visible_count, d.bulb_count
                            )
                        } else if d.visible_count > 0 && d.ble_ready_count == 0 && d.ble_offline_count == d.visible_count {
                            format!(
                                "{lbl_bulbs}: {}/{} | Via: BLE | 0 nearby (Wi-Fi bulbs disable BLE while online)",
                                d.visible_count, d.bulb_count
                            )
                        } else if d.ble_ready_count > 0 {
                            format!(
                                "{lbl_bulbs}: {}/{} | Via: BLE | {} nearby ({} ON)",
                                d.visible_count, d.bulb_count, d.ble_ready_count, d.ble_on_count
                            )
                        } else {
                            format!(
                                "{lbl_bulbs}: {}/{} | {lbl_sel}: {} | Via: BLE",
                                d.visible_count, d.bulb_count, d.selected_count
                            )
                        }
                    } else if d.visible_count < d.bulb_count {
                        format!(
                            "{lbl_bulbs}: {}/{} ({} ON) | {lbl_sel}: {} | Via: {}",
                            d.visible_count, d.bulb_count, d.bulbs_on_count, d.selected_count, d.via_label
                        )
                    } else {
                        format!(
                            "{lbl_bulbs}: {} ({} ON) | {lbl_sel}: {} | Via: {}",
                            d.bulb_count, d.bulbs_on_count, d.selected_count, d.via_label
                        )
                    }
                }
                MainView::GroupControl(_) => {
                    let grp_on = d.group_names.iter().filter(|(_, on, _)| *on).count();
                    let names_joined = d
                        .group_names
                        .iter()
                        .map(|(n, _, _)| n.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "{}: {} {lbl_sel} ({} ON) | {} | Via: {}",
                        if i18n::active_lang() == Lang::PtBr { "GRUPO" } else { "GROUP" },
                        d.group_names.len(),
                        grp_on,
                        truncate_chars(&names_joined, 26),
                        d.via_label
                    )
                }
                MainView::BulbControl => {
                    let on_tag = if d.via_raw == "ble" {
                        match d.active_visual.status {
                            RowVisualStatus::Offline => {
                                if d.ble_radio_err.is_some() {
                                    "Bluetooth OFF | "
                                } else {
                                    "BLE OFFLINE | "
                                }
                            }
                            RowVisualStatus::BleScanning => "Checking BLE... | ",
                            RowVisualStatus::BleUnknown => "BLE Unchecked | ",
                            RowVisualStatus::BleReady => "BLE Nearby | ",
                            RowVisualStatus::On | RowVisualStatus::Off => "BLE Online | ",
                        }
                    } else {
                        match d.bulb.online {
                            Some(true) => "Online | ",
                            Some(false) => "OFFLINE | ",
                            None => "",
                        }
                    };
                    let name_short = truncate_chars(&d.bulb_name, 14);
                    let ident = if !d.model_short.is_empty() {
                        format!("{name_short} ({}) | ", truncate_chars(&d.model_short, 14))
                    } else {
                        format!("{name_short} | ")
                    };
                    let mode_disp = if i18n::active_lang() == Lang::PtBr {
                        match d.bulb.work_mode.as_str() {
                            "colour" => "cor",
                            "white" => "branco",
                            "scene" => "cena",
                            other => other,
                        }
                    } else {
                        d.bulb.work_mode.as_str()
                    };
                    format!(
                        "{}{}{} | {} {}% | {} {}% | Timer {}s",
                        ident,
                        on_tag,
                        mode_disp,
                        t(TextKey::HdrBrightShort),
                        d.bulb.brightness_pct,
                        t(TextKey::HdrWhiteShort),
                        d.bulb.temp_pct,
                        d.bulb.countdown_sec
                    )
                }
            }
        };
        let sub_display: &str = if qr_expired && !d.busy {
            t(TextKey::QrExpiredBanner)
        } else {
            &sub
        };
        let sub_col = if (qr_expired && !d.busy) || d.busy || (d.via_raw == "ble" && d.ble_probe_busy) {
            col_amber()
        } else {
            col_muted()
        };
        let sub_font = if qr_expired && !d.busy { f_bold } else { f_ui };
        draw_text(
            mem_dc,
            sub_display,
            RECT { left: s(28), top: s(42), right: header_text_right, bottom: s(63) },
            sub_col,
            sub_font,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let (b_txt, b_fg, b_bg, b_bd): (String, COLORREF, COLORREF, COLORREF) = if d.busy {
            (t(TextKey::HdrStatusCommunicating).to_string(), col_amber(), col_amber_bg(), col_amber_border())
        } else {
            match d.view {
                MainView::Home => {
                    if d.via_raw == "ble" {
                        if d.ble_probe_busy {
                            ("SCANNING BLE...".to_string(), col_amber(), col_amber_bg(), col_amber_border())
                        } else if d.ble_radio_err.is_some() {
                            ("BLUETOOTH OFF".to_string(), col_muted(), col_slate_bg(), col_slate_border())
                        } else if d.visible_count == 0 {
                            ("NO BLE BULBS".to_string(), col_muted(), col_slate_bg(), col_slate_border())
                        } else if d.ble_on_count > 0 {
                            (format!("{} / {} BLE ON", d.ble_on_count, d.visible_count), col_green(), col_green_bg(), col_green_border())
                        } else if d.ble_ready_count > 0 {
                            (
                                format!("{} / {} BLE READY", d.ble_ready_count, d.visible_count),
                                col_info_fg(),
                                col_info_bg(),
                                col_info_border(),
                            )
                        } else if d.ble_offline_count > 0 {
                            ("BLE OFFLINE".to_string(), col_muted(), col_slate_bg(), col_slate_border())
                        } else {
                            ("BLE UNCHECKED".to_string(), col_muted(), col_slate_bg(), col_slate_border())
                        }
                    } else if d.bulbs_on_count > 0 {
                        (format!("{} / {} {}", d.bulbs_on_count, d.bulb_count, t(TextKey::HdrStatusAllOn)), col_green(), col_green_bg(), col_green_border())
                    } else if d.visible_count > 0 && d.visible_offline_count == d.visible_count {
                        (t(TextKey::HdrStatusAllOffline).to_string(), col_muted(), col_slate_bg(), col_slate_border())
                    } else {
                        (t(TextKey::HdrStatusAllOff).to_string(), col_muted(), col_slate_bg(), col_slate_border())
                    }
                }
                MainView::GroupControl(_) => {
                    let grp_on = d.group_names.iter().filter(|(_, on, _)| *on).count();
                    if grp_on > 0 {
                        (format!("GROUP: {grp_on} / {} ON", d.group_names.len()), col_green(), col_green_bg(), col_green_border())
                    } else {
                        (format!("GROUP: {} BULBS", d.group_names.len()), col_group_fg(), col_slate_bg(), col_slate_border())
                    }
                }
                MainView::BulbControl => {
                    if d.via_raw == "ble" {
                        match d.active_visual.status {
                            RowVisualStatus::On => ("BULB IS ON (BLE)".to_string(), col_green(), col_green_bg(), col_green_border()),
                            RowVisualStatus::Off => ("BULB IS OFF (BLE)".to_string(), col_muted(), col_slate_bg(), col_slate_border()),
                            RowVisualStatus::BleReady => {
                                ("BLE NEARBY".to_string(), col_info_fg(), col_info_bg(), col_info_border())
                            }
                            RowVisualStatus::BleScanning => ("SCANNING BLE...".to_string(), col_amber(), col_amber_bg(), col_amber_border()),
                            RowVisualStatus::Offline => {
                                let txt = if d.ble_radio_err.is_some() {
                                    "BLUETOOTH OFF"
                                } else {
                                    "BLE OFFLINE"
                                };
                                (txt.to_string(), col_muted(), col_slate_bg(), col_slate_border())
                            }
                            RowVisualStatus::BleUnknown => ("BLE UNCHECKED".to_string(), col_muted(), col_slate_bg(), col_slate_border()),
                        }
                    } else if d.active_visual.status == RowVisualStatus::Offline {
                        (t(TextKey::HdrStatusBulbOffline).to_string(), col_muted(), col_slate_bg(), col_slate_border())
                    } else if d.active_visual.effective_power {
                        (t(TextKey::HdrStatusBulbOn).to_string(), col_green(), col_green_bg(), col_green_border())
                    } else {
                        (t(TextKey::HdrStatusBulbOff).to_string(), col_muted(), col_slate_bg(), col_slate_border())
                    }
                }
            }
        };
        if let Some((ai_tier, ai_label)) = ai_active {
            let ai_connected = ai_consent::is_client_connected();
            let (pill_bg, pill_border, pill_fg) = if ai_tier.is_high_risk() {
                if is_light_theme() {
                    (rgb(254, 226, 226), rgb(220, 38, 38), rgb(153, 27, 27))
                } else {
                    (rgb(69, 10, 10), rgb(248, 113, 113), rgb(254, 226, 226))
                }
            } else if ai_connected {
                (col_green_bg(), col_green_border(), col_green())
            } else if is_light_theme() {
                (rgb(224, 242, 254), rgb(2, 132, 199), rgb(7, 89, 133))
            } else {
                (rgb(12, 74, 110), rgb(56, 189, 248), rgb(224, 242, 254))
            };
            let pill_r = RECT { left: s(492), top: s(21), right: s(630), bottom: s(55) };
            draw_round_box(mem_dc, pill_r, pill_bg, pill_border, rad);
            G_AUDIT_DRAW_BG.store(pill_bg, Ordering::Relaxed);
            draw_text(
                mem_dc,
                &ai_label,
                RECT { left: pill_r.left + s(6), top: pill_r.top, right: pill_r.right - s(6), bottom: pill_r.bottom },
                pill_fg,
                f_bold,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
        } else {
            let badge_r = RECT { left: s(556), top: s(21), right: s(706), bottom: s(55) };
            draw_round_box(mem_dc, badge_r, b_bg, b_bd, rad);
            G_AUDIT_DRAW_BG.store(b_bg, Ordering::Relaxed);
            draw_text(mem_dc, &b_txt, badge_r, b_fg, f_bold, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
        }

        // =================================================================
        // VIEW-SPECIFIC BODY (y: 74..552)
        // =================================================================
        match d.view {
            MainView::Home => {
                // CARD A: GLOBAL DISCOVERY, ACCOUNT & SETUP BAR (74..132)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(74), right: cw - s(16), bottom: s(132) }, col_card(), col_border(), rad);
                draw_text(
                    mem_dc,
                    t(TextKey::HdrHomeCard1),
                    RECT { left: s(28), top: s(77), right: cw - s(28), bottom: s(95) },
                    col_blue(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                draw_text(mem_dc, "Via:", RECT { left: s(706), top: s(98), right: s(748), bottom: s(126) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                // CARD B: BULB ROWS LIST (140..498)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(140), right: cw - s(16), bottom: s(498) }, col_card(), col_border(), rad);
                let list_hdr = if d.visible_count < d.bulb_count {
                    format!(
                        "{} ({}/{} — VIA: {})",
                        t(TextKey::HdrHomeCard2),
                        d.visible_count,
                        d.bulb_count,
                        d.via_label.to_ascii_uppercase()
                    )
                } else {
                    format!("{} ({})", t(TextKey::HdrHomeCard2), d.bulb_count)
                };
                draw_text(mem_dc, &list_hdr, RECT { left: s(28), top: s(144), right: s(448), bottom: s(164) }, col_green(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                let has_scroll = d.visible_count > HOME_VISIBLE_ROWS;
                let right_hint = if has_scroll {
                    let first = d.home_scroll + 1;
                    let last = (d.home_scroll + d.home_rows.len()).min(d.visible_count);
                    format!("Showing {first}-{last} of {} (wheel / Up-Dn)", d.visible_count)
                } else if d.visible_count < d.bulb_count {
                    format!("{} hidden (switch Via to Auto to see all)", d.bulb_count - d.visible_count)
                } else {
                    t(TextKey::HdrHomeHint).to_string()
                };
                draw_text(mem_dc, &right_hint, RECT { left: s(454), top: s(144), right: cw - s(28), bottom: s(164) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                if d.home_rows.is_empty() {
                    let empty_r = RECT { left: s(40), top: s(250), right: cw - s(40), bottom: s(344) };
                    draw_round_box(mem_dc, empty_r, col_row_bg(), col_border(), s(8));
                    G_AUDIT_DRAW_BG.store(col_row_bg(), Ordering::Relaxed);
                    let e1 = format!("No saved bulbs are ready for Via: {} yet.", d.via_label);
                    draw_text(
                        mem_dc,
                        &e1,
                        RECT { left: s(52), top: s(266), right: cw - s(52), bottom: s(292) },
                        col_text(),
                        f_bold,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    let e2 = "Switch 'Via:' to [Auto] to view all saved bulbs, or configure via [Scan LAN] / [Cloud / QR Setup].";
                    draw_text(
                        mem_dc,
                        e2,
                        RECT { left: s(52), top: s(296), right: cw - s(52), bottom: s(326) },
                        col_muted(),
                        f_ui,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                }

                let (icon_on, icon_off) = get_bulb_ui_icons();
                let row_right = if has_scroll { s(832) } else { cw - s(26) };
                for (slot, row) in d.home_rows.iter().enumerate() {
                    let y0 = s(HOME_ROW_TOP_BASE + (slot as i32) * HOME_ROW_STRIDE_BASE);
                    let y1 = y0 + s(HOME_ROW_HEIGHT_BASE);
                    let row_r = RECT { left: s(26), top: y0, right: row_right, bottom: y1 };
                    let eff_on = row.visual.effective_power;
                    let row_bg = if row.selected { col_row_sel_bg() } else { col_row_bg() };
                    let row_border = if row.selected {
                        col_blue()
                    } else if eff_on {
                        col_row_on_border()
                    } else {
                        col_row_border()
                    };
                    draw_round_box(mem_dc, row_r, row_bg, row_border, s(8));

                    // Warm glowing left accent bar when bulb is ON (never when OFFLINE)
                    if eff_on {
                        let accent = RECT {
                            left: s(28),
                            top: y0 + s(8),
                            right: s(32),
                            bottom: y1 - s(8),
                        };
                        draw_round_box(mem_dc, accent, rgb(245, 180, 35), rgb(245, 180, 35), s(2));
                    }

                    // Crisp anti-aliased glowing ON / slate OFF lightbulb icon
                    let hicon = if eff_on { icon_on } else { icon_off };
                    if !hicon.is_null() {
                        let ico_sz = s(36);
                        let _ = DrawIconEx(
                            mem_dc,
                            s(70),
                            y0 + s(11),
                            hicon,
                            ico_sz,
                            ico_sz,
                            0,
                            ptr::null_mut(),
                            DI_NORMAL,
                        );
                    }

                    G_AUDIT_DRAW_BG.store(row_bg, Ordering::Relaxed);
                    if !row.is_renaming {
                        let display_name = truncate_chars(&row.name, 30);
                        draw_text(
                            mem_dc,
                            &display_name,
                            RECT { left: s(114), top: y0 + s(6), right: s(424), bottom: y0 + s(28) },
                            col_text(),
                            f_bold,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }

                    // Color swatch preview when bulb is ON in RGB Color mode
                    if eff_on && row.work_mode == "colour" {
                        let (rr, gg, bb) = row.rgb;
                        draw_round_box(
                            mem_dc,
                            RECT { left: s(428), top: y0 + s(11), right: s(442), bottom: y0 + s(25) },
                            rgb(rr, gg, bb),
                            col_swatch_border(),
                            s(4),
                        );
                    }

                    // Compact status badge per bulb row (OFFLINE always overrides stale ON)
                    let (st_fg, st_bg, st_bd) = match row.visual.status {
                        RowVisualStatus::On => (col_green(), col_green_bg(), col_green_border()),
                        RowVisualStatus::BleReady => (col_info_fg(), col_info_bg(), col_info_border()),
                        RowVisualStatus::BleScanning => (col_amber(), col_amber_bg(), col_amber_border()),
                        RowVisualStatus::Off | RowVisualStatus::Offline | RowVisualStatus::BleUnknown => {
                            (col_muted(), col_slate_bg(), col_slate_border())
                        }
                    };
                    let st_txt = row.visual.badge_text;
                    let st_r = RECT { left: s(448), top: y0 + s(8), right: s(512), bottom: y0 + s(27) };
                    draw_round_box(mem_dc, st_r, st_bg, st_bd, s(6));
                    G_AUDIT_DRAW_BG.store(st_bg, Ordering::Relaxed);
                    draw_text(mem_dc, st_txt, st_r, st_fg, f_bold, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                    // Row Line 2: Model / Transport endpoint (BLE MAC in Via: BLE, else LAN IP) / Live state summary
                    G_AUDIT_DRAW_BG.store(row_bg, Ordering::Relaxed);
                    let mut parts: Vec<String> = Vec::new();
                    if !row.model_short.is_empty() {
                        parts.push(row.model_short.clone());
                    }
                    if d.via_raw == "ble" {
                        if !row.ble_mac.is_empty() {
                            parts.push(format!("BLE: {}", row.ble_mac));
                        } else {
                            parts.push("BLE MAC not set".to_string());
                        }
                        match row.visual.status {
                            RowVisualStatus::On => {
                                let rssi_tag = row.ble_rssi.map(|r| format!(" ({r} dBm)")).unwrap_or_default();
                                parts.push(format!("{} {}%{rssi_tag}", row.work_mode, row.brightness_pct));
                            }
                            RowVisualStatus::Off => {
                                let rssi_tag = row.ble_rssi.map(|r| format!(" ({r} dBm)")).unwrap_or_default();
                                parts.push(format!("Standby{rssi_tag}"));
                            }
                            RowVisualStatus::BleReady => {
                                if let Some(r) = row.ble_rssi {
                                    parts.push(format!("BLE Nearby ({r} dBm)"));
                                } else {
                                    parts.push("BLE Nearby".to_string());
                                }
                            }
                            RowVisualStatus::BleScanning => {
                                parts.push("Checking BLE...".to_string());
                            }
                            RowVisualStatus::Offline => {
                                if d.ble_radio_err.is_some() {
                                    parts.push("Bluetooth OFF".to_string());
                                } else {
                                    parts.push("BLE Offline (Wi-Fi / out of range)".to_string());
                                }
                            }
                            RowVisualStatus::BleUnknown => {
                                parts.push("Click Refresh All to check BLE".to_string());
                            }
                        }
                    } else {
                        if !row.ip.is_empty() {
                            parts.push(format_ip_port(&row.ip, row.lan_port));
                        } else {
                            parts.push("IP not set".to_string());
                        }
                        if row.visual.status == RowVisualStatus::Offline {
                            parts.push("Offline".to_string());
                        } else if eff_on {
                            parts.push(format!("{} {}%", row.work_mode, row.brightness_pct));
                        } else if row.online == Some(true) {
                            parts.push("Standby".to_string());
                        } else if !row.ip.is_empty() {
                            parts.push("Ready".to_string());
                        } else {
                            parts.push("Not scanned".to_string());
                        }
                    }
                    let row_sub = parts.join(" | ");
                    draw_text(
                        mem_dc,
                        &row_sub,
                        RECT { left: s(114), top: y0 + s(31), right: s(512), bottom: y0 + s(52) },
                        col_muted(),
                        f_ui,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                }

                // CARD C: GROUP SELECTION & REMOVE BAR (505..552)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(505), right: cw - s(16), bottom: s(552) }, col_card(), col_border(), rad);
                let (sel_msg, sel_col, sel_font) = if d.selected_count >= 2 {
                    let joined = d.selected_names.join(", ");
                    (
                        format!("Selected ({}): {}", d.selected_count, truncate_chars(&joined, 26)),
                        col_green(),
                        f_bold,
                    )
                } else if d.selected_count == 1 {
                    (
                        "1 selected — check 1+ more for Group".to_string(),
                        col_muted(),
                        f_ui,
                    )
                } else {
                    (
                        t(TextKey::HdrGroupHint).to_string(),
                        col_muted(),
                        f_ui,
                    )
                };
                draw_text(
                    mem_dc,
                    &sel_msg,
                    RECT { left: s(266), top: s(514), right: s(602), bottom: s(542) },
                    sel_col,
                    sel_font,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            MainView::BulbControl | MainView::GroupControl(_) => {
                let is_group = matches!(d.view, MainView::GroupControl(_));

                // CARD 1: COMPACT BULB CONNECTION OR SELECTED GROUP BAR (74..178)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(74), right: cw - s(16), bottom: s(178) }, col_card(), col_border(), rad);
                if is_group {
                    let grp_title = format!(
                        "1. GROUP CONTROL — {} SELECTED BULBS (PARALLEL)",
                        d.group_names.len()
                    );
                    draw_text(mem_dc, &grp_title, RECT { left: s(28), top: s(79), right: s(490), bottom: s(99) }, col_blue(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Click [<- Bulbs] to change selection", RECT { left: s(496), top: s(79), right: cw - s(26), bottom: s(99) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                    draw_text(mem_dc, "Via:", RECT { left: s(358), top: s(103), right: s(388), bottom: s(131) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Sync:", RECT { left: s(494), top: s(103), right: s(536), bottom: s(131) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

                    let banner_r = RECT { left: s(26), top: s(140), right: cw - s(26), bottom: s(168) };
                    draw_round_box(mem_dc, banner_r, col_row_bg(), col_blue(), s(6));
                    G_AUDIT_DRAW_BG.store(col_row_bg(), Ordering::Relaxed);
                    let chips: String = d
                        .group_names
                        .iter()
                        .map(|(nm, on, ov)| {
                            let st = if *on { "ON" } else { "OFF" };
                            if ov.is_empty() {
                                format!("{nm} [{st}]")
                            } else {
                                format!("{nm} [{st} • {ov}*]")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let banner_txt = format!("Targets ({}): {}", d.group_names.len(), truncate_chars(&chips, 86));
                    draw_text(
                        mem_dc,
                        &banner_txt,
                        RECT { left: s(36), top: s(140), right: cw - s(36), bottom: s(168) },
                        col_text(),
                        f_bold,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                } else {
                    draw_text(mem_dc, t(TextKey::HdrDetailConn), RECT { left: s(28), top: s(79), right: s(296), bottom: s(99) }, col_blue(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(
                        mem_dc,
                        &d.profile.summary(),
                        RECT { left: s(300), top: s(79), right: cw - s(26), bottom: s(99) },
                        col_muted(),
                        f_ui,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );

                    draw_text(mem_dc, "Via:", RECT { left: s(358), top: s(103), right: s(388), bottom: s(131) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Sync:", RECT { left: s(494), top: s(103), right: s(536), bottom: s(131) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
                    let right_info = if !d.model_short.is_empty() {
                        format!("{} {}", t(TextKey::LblModelPrefix), d.model_short)
                    } else {
                        t(TextKey::LblAutoSaveOn).to_string()
                    };
                    draw_text(mem_dc, &right_info, RECT { left: s(648), top: s(103), right: cw - s(26), bottom: s(131) }, col_muted(), f_ui, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);

                    draw_text(mem_dc, "LAN IP:", RECT { left: s(26), top: s(142), right: s(72), bottom: s(166) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Device ID:", RECT { left: s(200), top: s(142), right: s(268), bottom: s(166) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Local Key:", RECT { left: s(464), top: s(142), right: s(534), bottom: s(166) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, "Proto:", RECT { left: s(714), top: s(142), right: s(756), bottom: s(166) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                }

                // CARD 2: POWER, SMART BRIGHTNESS & WHITE TEMP (188..354)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(188), right: cw - s(16), bottom: s(354) }, col_card(), col_border(), rad);
                let card2_title = if is_group {
                    format!("2. POWER, SMART BRIGHTNESS (GROUP: {} BULBS) & WHITE TEMPERATURE", d.group_names.len())
                } else {
                    t(TextKey::HdrDetailCard2Title).to_string()
                };
                draw_text(
                    mem_dc,
                    &card2_title,
                    RECT { left: s(28), top: s(194), right: if is_group { cw - s(28) } else { cw - s(228) }, bottom: s(214) },
                    col_green(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Prominent Active Mode indicator pill (White Kelvin / RGB Color / Scene) on Card 2,
                // softly tinted by the bulb's real emitted light color (separate Dark/Light palettes!)
                if !is_group {
                    let live_temp_pct = UI.with(|c| {
                        c.try_borrow()
                            .ok()
                            .and_then(|g| g.as_ref().map(|st| st.h_slider_temp))
                            .filter(|&h| h != 0 && IsWindow(h as HWND) != 0)
                            .map(|h| (SendMessageW(h as HWND, TBM_GETPOS, 0, 0) as i32).clamp(0, 100) as u32)
                    })
                    .unwrap_or(d.bulb.temp_pct);
                    let (mode_txt, dot_col) = match d.bulb.work_mode.as_str() {
                        "colour" => (
                            t(TextKey::PillModeRgb).to_string(),
                            rgb(d.bulb.rgb.0, d.bulb.rgb.1, d.bulb.rgb.2),
                        ),
                        "scene" => (
                            t(TextKey::PillModeScene).to_string(),
                            rgb(16, 185, 129),
                        ),
                        _ => {
                            let k = white_temp_kelvin_approx(live_temp_pct);
                            (
                                format!("{} • {k}K", t(TextKey::PillModeWhitePrefix)),
                                kelvin_gradient_color((live_temp_pct as f32) / 100.0),
                            )
                        }
                    };
                    let (mode_bg, mode_fg, mode_bd) = mode_pill_colors(dot_col, is_light_theme());
                    let dot_fill = if is_light_theme() {
                        ensure_light_mode_chroma(dot_col, 0.72)
                    } else {
                        ensure_dark_mode_chroma(dot_col, 0.20)
                    };
                    let dot_bd = if is_light_theme() {
                        scale_colorref(ensure_light_mode_chroma(dot_col, 0.52), 78, 100)
                    } else {
                        col_swatch_border()
                    };
                    let pill_r = RECT { left: cw - s(218), top: s(193), right: cw - s(26), bottom: s(214) };
                    draw_round_box(mem_dc, pill_r, mode_bg, mode_bd, s(9));
                    let dot_d = s(9).max(7);
                    let dot_x = pill_r.left + s(10);
                    let dot_y = (pill_r.top + pill_r.bottom - dot_d) / 2;
                    let old_br = SelectObject(mem_dc, GetStockObject(DC_BRUSH));
                    let old_pen = SelectObject(mem_dc, GetStockObject(DC_PEN));
                    SetDCBrushColor(mem_dc, dot_fill);
                    SetDCPenColor(mem_dc, dot_bd);
                    Ellipse(mem_dc, dot_x, dot_y, dot_x + dot_d, dot_y + dot_d);
                    SelectObject(mem_dc, old_br);
                    SelectObject(mem_dc, old_pen);
                    G_AUDIT_DRAW_BG.store(mode_bg, Ordering::Relaxed);
                    draw_text(
                        mem_dc,
                        &mode_txt,
                        RECT { left: dot_x + dot_d + s(6), top: pill_r.top, right: pill_r.right - s(8), bottom: pill_r.bottom },
                        mode_fg,
                        f_bold,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                }

                draw_text(mem_dc, t(TextKey::HdrDetailBrightLbl), RECT { left: s(26), top: s(270), right: s(108), bottom: s(294) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                draw_text(mem_dc, "%", RECT { left: s(854), top: s(270), right: s(874), bottom: s(294) }, col_muted(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                draw_text(mem_dc, t(TextKey::HdrDetailWhiteLbl), RECT { left: s(26), top: s(312), right: s(84), bottom: s(336) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                draw_text(mem_dc, "%", RECT { left: s(854), top: s(312), right: s(874), bottom: s(336) }, col_muted(), f_bold, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                // CARD 3: RGB COLOR, SCENES, TIMER & RAW DP (364..544)
                draw_round_box(mem_dc, RECT { left: s(16), top: s(364), right: cw - s(16), bottom: s(544) }, col_card(), col_border(), rad);
                let has_card3_pill = !is_group && matches!(d.bulb.work_mode.as_str(), "colour" | "scene");
                let card3_title = if d.show_raw_dp {
                    format!(
                        "{} (DP {}), {} (DP {}), {} (DP {}) & {}",
                        t(TextKey::Card3RgbPrefix),
                        d.profile.dp_colour,
                        t(TextKey::Card3ScenesWord),
                        d.profile.dp_scene,
                        t(TextKey::Card3TimerWord),
                        d.profile.dp_countdown,
                        t(TextKey::Card3RawDpSuffix),
                    )
                } else {
                    format!(
                        "{} (DP {}), {} (DP {}) & {} (DP {})",
                        t(TextKey::Card3RgbPrefix),
                        d.profile.dp_colour,
                        t(TextKey::Card3ScenesWord),
                        d.profile.dp_scene,
                        t(TextKey::Card3TimerWord),
                        d.profile.dp_countdown,
                    )
                };
                draw_text(
                    mem_dc,
                    &card3_title,
                    RECT { left: s(28), top: s(370), right: if has_card3_pill { cw - s(164) } else { cw - s(28) }, bottom: s(390) },
                    col_amber(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                if has_card3_pill {
                    let (c3_txt, c3_dot) = if d.bulb.work_mode == "colour" {
                        (t(TextKey::PillRgbActive), rgb(d.bulb.rgb.0, d.bulb.rgb.1, d.bulb.rgb.2))
                    } else {
                        (t(TextKey::PillSceneActive), rgb(16, 185, 129))
                    };
                    let (c3_bg, c3_fg, c3_bd) = mode_pill_colors(c3_dot, is_light_theme());
                    let c3_dot_fill = if is_light_theme() {
                        ensure_light_mode_chroma(c3_dot, 0.72)
                    } else {
                        ensure_dark_mode_chroma(c3_dot, 0.20)
                    };
                    let c3_dot_bd = if is_light_theme() {
                        scale_colorref(ensure_light_mode_chroma(c3_dot, 0.52), 78, 100)
                    } else {
                        col_swatch_border()
                    };
                    let c3_r = RECT { left: cw - s(154), top: s(369), right: cw - s(26), bottom: s(390) };
                    draw_round_box(mem_dc, c3_r, c3_bg, c3_bd, s(9));
                    let dot_d = s(8).max(6);
                    let dot_x = c3_r.left + s(9);
                    let dot_y = (c3_r.top + c3_r.bottom - dot_d) / 2;
                    let old_br = SelectObject(mem_dc, GetStockObject(DC_BRUSH));
                    let old_pen = SelectObject(mem_dc, GetStockObject(DC_PEN));
                    SetDCBrushColor(mem_dc, c3_dot_fill);
                    SetDCPenColor(mem_dc, c3_dot_bd);
                    Ellipse(mem_dc, dot_x, dot_y, dot_x + dot_d, dot_y + dot_d);
                    SelectObject(mem_dc, old_br);
                    SelectObject(mem_dc, old_pen);
                    G_AUDIT_DRAW_BG.store(c3_bg, Ordering::Relaxed);
                    draw_text(
                        mem_dc,
                        c3_txt,
                        RECT { left: dot_x + dot_d + s(4), top: c3_r.top, right: c3_r.right - s(6), bottom: c3_r.bottom },
                        c3_fg,
                        f_bold,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    G_AUDIT_DRAW_BG.store(col_card(), Ordering::Relaxed);
                }

                let (rr, gg, bb) = d.bulb.rgb;
                draw_round_box(
                    mem_dc,
                    RECT { left: s(194), top: s(398), right: s(234), bottom: s(430) },
                    rgb(rr, gg, bb),
                    col_swatch_border(),
                    s(6),
                );

                draw_text(mem_dc, t(TextKey::HdrDetailSceneLbl), RECT { left: s(26), top: s(448), right: s(66), bottom: s(474) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                draw_text(mem_dc, t(TextKey::HdrDetailTimerLbl), RECT { left: s(422), top: s(448), right: s(504), bottom: s(474) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

                if d.show_raw_dp {
                    draw_text(mem_dc, t(TextKey::HdrDetailRawIdLbl), RECT { left: s(26), top: s(498), right: s(106), bottom: s(522) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, t(TextKey::HdrDetailRawValLbl), RECT { left: s(166), top: s(498), right: s(314), bottom: s(522) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                    draw_text(mem_dc, t(TextKey::HdrDetailTipEnter), RECT { left: s(668), top: s(498), right: s(790), bottom: s(522) }, col_amber(), f_ui, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                } else {
                    draw_text(mem_dc, t(TextKey::RawDpCollapsedHint), RECT { left: s(170), top: s(498), right: cw - s(24), bottom: s(522) }, col_muted(), f_ui, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                }
            }
        }

        // =================================================================
        // SHARED LOG FOOTER (558..582) — Collapsible Log + Save Log + Live Sync + Energy & Info + Cloud Tools
        // =================================================================
        G_AUDIT_DRAW_BG.store(col_bg(), Ordering::Relaxed);
        if d.view != MainView::Home {
            let footer_right = cw - s(16);
            if d.show_log {
                draw_text(
                    mem_dc,
                    t(TextKey::HdrActivityLogDetail),
                    RECT { left: s(490), top: s(560), right: footer_right, bottom: s(580) },
                    col_muted(),
                    f_bold,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            } else {
                let preview = if d.last_log.is_empty() {
                    t(TextKey::HdrLogHidden).to_string()
                } else {
                    truncate_chars(&d.last_log, 52)
                };
                draw_text(
                    mem_dc,
                    &preview,
                    RECT { left: s(490), top: s(560), right: footer_right, bottom: s(580) },
                    col_muted(),
                    f_ui,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        }
    }

    BitBlt(hdc_win, 0, 0, cw, ch, mem_dc, 0, 0, SRCCOPY);
    SelectObject(mem_dc, old_bmp);
    DeleteObject(mem_bmp);
    DeleteDC(mem_dc);
    EndPaint(hwnd, &ps);
}

#[cfg(test)]
mod paint_tests {
    use super::*;

    #[test]
    fn test_brightness_track_palette_reflects_rgb_white_kelvin_and_scenes() {
        let dark_rail = rgb(48, 57, 74);
        let light_rail = rgb(226, 232, 240);

        // 1. Colour mode reflects bulb RGB directly
        let (stops_red, thumb_red) = brightness_track_palette("colour", (220, 40, 40), 50, None, false, dark_rail);
        assert_eq!(stops_red[2], thumb_red);
        let (rr, rg, rb) = colorref_to_rgb(thumb_red);
        assert!(rr > 200 && rg < 60 && rb < 60);

        // Near-white RGB on Light Mode stays gently tinted (never invisible white-on-white)
        let (_, thumb_white_rgb_light) = brightness_track_palette("colour", (255, 255, 255), 50, None, true, light_rail);
        assert_ne!(thumb_white_rgb_light, rgb(255, 255, 255));

        // 2. White mode shifts smoothly from warm amber (0%) -> neutral (50%) -> cool blue (100%)
        let (_, w_warm) = brightness_track_palette("white", (255, 0, 0), 0, None, false, dark_rail);
        let (_, w_neut) = brightness_track_palette("white", (255, 0, 0), 50, None, false, dark_rail);
        let (_, w_cool) = brightness_track_palette("white", (255, 0, 0), 100, None, false, dark_rail);
        assert_ne!(w_warm, w_neut);
        assert_ne!(w_neut, w_cool);
        let (wr, _, wb) = colorref_to_rgb(w_warm);
        let (cr, _, cb) = colorref_to_rgb(w_cool);
        assert!(wr > wb, "2700K warm white must be warmer (R > B)");
        assert!(cb > cr, "6500K cool white must be cooler (B > R)");

        // Light mode 4500K neutral must stay distinguishable from pure white card
        let (_, w_neut_light) = brightness_track_palette("white", (0, 0, 0), 50, None, true, light_rail);
        assert_ne!(w_neut_light, rgb(255, 255, 255));

        // 3. Scene mode yields multi-stop thematic / prismatic palettes
        let (sc_stops, _) = brightness_track_palette("scene", (0, 0, 0), 50, Some(5), false, dark_rail);
        assert_ne!(sc_stops[0], sc_stops[1]);
        assert_ne!(sc_stops[1], sc_stops[2]);

        // 4. Kelvin display helper maps exact preset points cleanly
        assert_eq!(white_temp_kelvin_approx(0), 2700);
        assert_eq!(white_temp_kelvin_approx(50), 4500);
        assert_eq!(white_temp_kelvin_approx(100), 6500);

        // 5. Adaptive mode pill colors maintain WCAG AAA (>= 7.0:1) across ALL RGB extremes in Dark & Light
        let test_accents = [
            rgb(0, 0, 0),
            rgb(255, 255, 255),
            rgb(255, 0, 0),
            rgb(0, 255, 0),
            rgb(0, 0, 255),
            rgb(255, 255, 0),
            rgb(0, 255, 255),
            rgb(255, 0, 255),
            rgb(255, 120, 0),
            kelvin_gradient_color(0.0),
            kelvin_gradient_color(0.5),
            kelvin_gradient_color(1.0),
        ];
        for light in [false, true] {
            for acc in test_accents {
                let (bg, fg, bd) = mode_pill_colors(acc, light);
                let cr = wcag_contrast_ratio(fg, bg);
                assert!(
                    cr >= 7.0,
                    "Adaptive mode pill (light={light}, accent=0x{acc:06X}) contrast {cr:.2}:1 (< 7.0:1)"
                );
                if light {
                    // Pill border and Brightness track must stay clearly visible against white #FFFFFF cards
                    // even for super-bright hues (Yellow #FFFF00, Cyan #00FFFF, Lime, Pure White #FFFFFF)!
                    let bd_vs_white = wcag_contrast_ratio(bd, rgb(255, 255, 255));
                    assert!(
                        bd_vs_white >= 1.9,
                        "Light mode pill border for accent=0x{acc:06X} too faint against white: {bd_vs_white:.2}:1"
                    );
                } else {
                    // Dark mode pill border must stay clearly visible against dark #1B1F29 cards
                    // even for ultra-dark hues (Pure Blue #0000FF, Black #000000)!
                    let bd_vs_dark = wcag_contrast_ratio(bd, rgb(27, 31, 41));
                    assert!(
                        bd_vs_dark >= 2.1,
                        "Dark mode pill border for accent=0x{acc:06X} too faint against dark card: {bd_vs_dark:.2}:1"
                    );
                }
            }
        }
        // Bright RGB colors (Yellow, Cyan, Lime, White) stay clearly visible on white Light Mode Brightness track
        for (r, g, b) in [(255, 255, 0), (0, 255, 255), (144, 238, 144), (255, 255, 255)] {
            let (stops, thumb) = brightness_track_palette("colour", (r, g, b), 50, None, true, light_rail);
            let track_vs_white = wcag_contrast_ratio(stops[2], rgb(255, 255, 255));
            assert!(
                track_vs_white >= 2.1,
                "Light mode Brightness bar for RGB({r},{g},{b}) too faint against white: {track_vs_white:.2}:1"
            );
            assert_eq!(stops[2], thumb);
        }
        // Dark Mode preserves 100% BIT-FOR-BIT REAL COLOR for all 8 quick RGB presets & bright hues
        // on BOTH the Brightness slider AND the Active Mode pill border (zero desaturation / grey wash!)
        for (r, g, b) in [
            (255, 0, 0),
            (255, 100, 0),
            (255, 220, 0),
            (255, 255, 0),
            (0, 255, 0),
            (0, 235, 255),
            (0, 255, 255),
            (0, 60, 255),
            (160, 0, 255),
            (255, 0, 150),
            (255, 0, 255),
            (255, 255, 255),
        ] {
            let (stops, thumb) = brightness_track_palette("colour", (r, g, b), 50, None, false, dark_rail);
            assert_eq!(
                stops[2],
                rgb(r, g, b),
                "Dark mode must preserve exact real RGB({r},{g},{b}) without desaturation"
            );
            assert_eq!(thumb, rgb(r, g, b));
            let (_, _, pill_bd) = mode_pill_colors(rgb(r, g, b), false);
            assert_eq!(
                pill_bd,
                rgb(r, g, b),
                "Dark mode pill border must be exact real RGB({r},{g},{b})"
            );
        }
        // Dark Mode lifts ultra-dark hues (Pure Blue, Deep Indigo, Deep Crimson, Deep Navy, Black) so they never vanish
        for (r, g, b) in [(0, 0, 255), (55, 0, 180), (100, 0, 0), (0, 0, 100), (0, 0, 0)] {
            let (stops, thumb) = brightness_track_palette("colour", (r, g, b), 50, None, false, dark_rail);
            let track_vs_dark = wcag_contrast_ratio(stops[2], rgb(27, 31, 41));
            assert!(
                track_vs_dark >= 2.4,
                "Dark mode Brightness bar for dark RGB({r},{g},{b}) too faint against dark card: {track_vs_dark:.2}:1"
            );
            assert_eq!(stops[2], thumb);
        }
    }
}
