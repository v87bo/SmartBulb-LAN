use super::*;

// =========================================================================
// DYNAMIC DARK / LIGHT THEME PALETTE & LIVE WINDOW REFRESH ENGINE
// Zero-overhead atomic palette lookup with WCAG AA (>= 4.5:1) verified pairs
// across both Dark and Light modes, live DWM titlebar switching, and safe
// GDI brush swapping across all 13 windows without restarting the app.
// =========================================================================

pub(super) struct ThemeColors {
    pub bg: COLORREF,
    pub card: COLORREF,
    pub border: COLORREF,
    pub input_bg: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    pub green: COLORREF,
    pub green_bg: COLORREF,
    pub green_border: COLORREF,
    pub amber: COLORREF,
    pub amber_bg: COLORREF,
    pub amber_border: COLORREF,
    pub blue: COLORREF,
    pub slate_bg: COLORREF,
    pub slate_border: COLORREF,
    pub row_bg: COLORREF,
    pub row_sel_bg: COLORREF,
    pub row_border: COLORREF,
    pub row_on_border: COLORREF,
    pub info_fg: COLORREF,
    pub info_bg: COLORREF,
    pub info_border: COLORREF,
    pub group_fg: COLORREF,
    pub kpi_bg: COLORREF,
    pub kpi_blue: COLORREF,
    pub plot_bg: COLORREF,
    pub grid_line: COLORREF,
    pub bar_zero: COLORREF,
    pub flyout_border: COLORREF,
    pub swatch_border: COLORREF,
    pub btn_disabled_bg: COLORREF,
    pub btn_disabled_fg: COLORREF,
    pub btn_disabled_border: COLORREF,
    pub btn_default_border: COLORREF,
    pub btn_focus_border: COLORREF,
    pub btn_focus_inner_border: COLORREF,
    pub btn_neutral_bg: COLORREF,
    pub btn_neutral_fg: COLORREF,
    pub btn_neutral_border: COLORREF,
    pub btn_chip_card_bg: COLORREF,
    pub btn_chip_canvas_bg: COLORREF,
    pub btn_chip_fg: COLORREF,
    pub btn_chip_border: COLORREF,
    pub btn_nav_bg: COLORREF,
    pub btn_nav_fg: COLORREF,
    pub btn_nav_border: COLORREF,
    pub btn_theme_bg: COLORREF,
    pub btn_theme_fg: COLORREF,
    pub btn_theme_border: COLORREF,
}

const DARK_THEME: ThemeColors = ThemeColors {
    bg: rgb(18, 20, 27),
    card: rgb(27, 31, 41),
    border: rgb(48, 57, 74),
    input_bg: rgb(14, 17, 23),
    text: rgb(238, 242, 248),
    muted: rgb(156, 168, 188),
    green: rgb(34, 197, 94),
    green_bg: rgb(14, 66, 35),
    green_border: rgb(34, 197, 94),
    amber: rgb(245, 158, 11),
    amber_bg: rgb(92, 40, 12),
    amber_border: rgb(245, 158, 11),
    blue: rgb(96, 165, 250),
    slate_bg: rgb(44, 51, 66),
    slate_border: rgb(95, 115, 145),
    row_bg: rgb(22, 26, 36),
    row_sel_bg: rgb(33, 40, 54),
    row_border: rgb(54, 66, 86),
    row_on_border: rgb(217, 155, 25),
    info_fg: rgb(125, 211, 252),
    info_bg: rgb(12, 74, 110),
    info_border: rgb(125, 211, 252),
    group_fg: rgb(147, 197, 253),
    kpi_bg: rgb(20, 24, 33),
    kpi_blue: rgb(96, 165, 250),
    plot_bg: rgb(16, 20, 28),
    grid_line: rgb(36, 44, 58),
    bar_zero: rgb(42, 50, 66),
    flyout_border: rgb(70, 86, 112),
    swatch_border: rgb(235, 240, 250),
    btn_disabled_bg: rgb(45, 52, 65),
    btn_disabled_fg: rgb(156, 168, 188),
    btn_disabled_border: rgb(65, 75, 92),
    btn_default_border: rgb(95, 115, 145),
    btn_focus_border: rgb(191, 219, 254),
    btn_focus_inner_border: rgb(224, 242, 254),
    btn_neutral_bg: rgb(51, 65, 85),
    btn_neutral_fg: rgb(255, 255, 255),
    btn_neutral_border: rgb(95, 115, 145),
    btn_chip_card_bg: rgb(45, 55, 72),
    btn_chip_canvas_bg: rgb(45, 55, 72),
    btn_chip_fg: rgb(255, 255, 255),
    btn_chip_border: rgb(95, 115, 145),
    btn_nav_bg: rgb(37, 63, 110),
    btn_nav_fg: rgb(255, 255, 255),
    btn_nav_border: rgb(95, 115, 145),
    btn_theme_bg: rgb(180, 83, 9),
    btn_theme_fg: rgb(255, 255, 255),
    btn_theme_border: rgb(245, 158, 11),
};

const LIGHT_THEME: ThemeColors = ThemeColors {
    bg: rgb(241, 245, 249),
    card: rgb(255, 255, 255),
    border: rgb(203, 213, 225),
    input_bg: rgb(255, 255, 255),
    text: rgb(15, 23, 42),
    muted: rgb(71, 85, 105),
    green: rgb(22, 101, 52),
    green_bg: rgb(220, 252, 231),
    green_border: rgb(134, 239, 172),
    amber: rgb(146, 64, 14),
    amber_bg: rgb(254, 243, 199),
    amber_border: rgb(252, 211, 77),
    blue: rgb(29, 78, 216),
    slate_bg: rgb(226, 232, 240),
    slate_border: rgb(186, 199, 214),
    row_bg: rgb(248, 250, 252),
    row_sel_bg: rgb(219, 234, 254),
    row_border: rgb(203, 213, 225),
    row_on_border: rgb(217, 119, 6),
    info_fg: rgb(7, 89, 133),
    info_bg: rgb(224, 242, 254),
    info_border: rgb(125, 211, 252),
    group_fg: rgb(29, 78, 216),
    kpi_bg: rgb(248, 250, 252),
    kpi_blue: rgb(29, 78, 216),
    plot_bg: rgb(248, 250, 252),
    grid_line: rgb(226, 232, 240),
    bar_zero: rgb(203, 213, 225),
    flyout_border: rgb(148, 163, 184),
    swatch_border: rgb(100, 116, 139),
    btn_disabled_bg: rgb(241, 245, 249),
    btn_disabled_fg: rgb(91, 107, 130),
    btn_disabled_border: rgb(203, 213, 225),
    btn_default_border: rgb(148, 163, 184),
    btn_focus_border: rgb(29, 78, 216),
    btn_focus_inner_border: rgb(147, 197, 253),
    btn_neutral_bg: rgb(226, 232, 240),
    btn_neutral_fg: rgb(15, 23, 42),
    btn_neutral_border: rgb(148, 163, 184),
    btn_chip_card_bg: rgb(241, 245, 249),
    btn_chip_canvas_bg: rgb(255, 255, 255),
    btn_chip_fg: rgb(15, 23, 42),
    btn_chip_border: rgb(186, 199, 214),
    btn_nav_bg: rgb(219, 234, 254),
    btn_nav_fg: rgb(30, 58, 138),
    btn_nav_border: rgb(147, 197, 253),
    btn_theme_bg: rgb(224, 231, 255),
    btn_theme_fg: rgb(49, 46, 129),
    btn_theme_border: rgb(165, 180, 252),
};

static G_LIGHT_THEME: AtomicBool = AtomicBool::new(false);

#[inline]
pub(super) fn is_light_theme() -> bool {
    G_LIGHT_THEME.load(Ordering::Acquire)
}

#[inline]
pub(super) fn set_light_theme(light: bool) {
    G_LIGHT_THEME.store(light, Ordering::Release);
}

#[inline]
pub(super) fn set_theme_from_str(raw: &str) {
    set_light_theme(normalize_theme(raw) == "light");
}

#[inline]
pub(super) fn theme() -> &'static ThemeColors {
    if is_light_theme() {
        &LIGHT_THEME
    } else {
        &DARK_THEME
    }
}

#[inline]
pub(super) fn col_bg() -> COLORREF { theme().bg }
#[inline]
pub(super) fn col_card() -> COLORREF { theme().card }
#[inline]
pub(super) fn col_border() -> COLORREF { theme().border }
#[inline]
pub(super) fn col_input_bg() -> COLORREF { theme().input_bg }
#[inline]
pub(super) fn col_text() -> COLORREF { theme().text }
#[inline]
pub(super) fn col_muted() -> COLORREF { theme().muted }
#[inline]
pub(super) fn col_green() -> COLORREF { theme().green }
#[inline]
pub(super) fn col_green_bg() -> COLORREF { theme().green_bg }
#[inline]
pub(super) fn col_green_border() -> COLORREF { theme().green_border }
#[inline]
pub(super) fn col_amber() -> COLORREF { theme().amber }
#[inline]
pub(super) fn col_amber_bg() -> COLORREF { theme().amber_bg }
#[inline]
pub(super) fn col_amber_border() -> COLORREF { theme().amber_border }
#[inline]
pub(super) fn col_blue() -> COLORREF { theme().blue }
#[inline]
pub(super) fn col_slate_bg() -> COLORREF { theme().slate_bg }
#[inline]
pub(super) fn col_slate_border() -> COLORREF { theme().slate_border }
#[inline]
pub(super) fn col_row_bg() -> COLORREF { theme().row_bg }
#[inline]
pub(super) fn col_row_sel_bg() -> COLORREF { theme().row_sel_bg }
#[inline]
pub(super) fn col_row_border() -> COLORREF { theme().row_border }
#[inline]
pub(super) fn col_row_on_border() -> COLORREF { theme().row_on_border }
#[inline]
pub(super) fn col_info_fg() -> COLORREF { theme().info_fg }
#[inline]
pub(super) fn col_info_bg() -> COLORREF { theme().info_bg }
#[inline]
pub(super) fn col_info_border() -> COLORREF { theme().info_border }
#[inline]
pub(super) fn col_group_fg() -> COLORREF { theme().group_fg }
#[inline]
pub(super) fn col_kpi_bg() -> COLORREF { theme().kpi_bg }
#[inline]
pub(super) fn col_kpi_blue() -> COLORREF { theme().kpi_blue }
#[inline]
pub(super) fn col_plot_bg() -> COLORREF { theme().plot_bg }
#[inline]
pub(super) fn col_grid_line() -> COLORREF { theme().grid_line }
#[inline]
pub(super) fn col_bar_zero() -> COLORREF { theme().bar_zero }
#[inline]
pub(super) fn col_flyout_border() -> COLORREF { theme().flyout_border }
#[inline]
pub(super) fn col_swatch_border() -> COLORREF { theme().swatch_border }
#[inline]
pub(super) fn col_btn_disabled_bg() -> COLORREF { theme().btn_disabled_bg }
#[inline]
pub(super) fn col_btn_disabled_fg() -> COLORREF { theme().btn_disabled_fg }
#[inline]
pub(super) fn col_btn_disabled_border() -> COLORREF { theme().btn_disabled_border }
#[inline]
pub(super) fn col_btn_default_border() -> COLORREF { theme().btn_default_border }
#[inline]
pub(super) fn col_btn_focus_border() -> COLORREF { theme().btn_focus_border }
#[inline]
pub(super) fn col_btn_focus_inner_border() -> COLORREF { theme().btn_focus_inner_border }
#[inline]
pub(super) fn col_btn_neutral_bg() -> COLORREF { theme().btn_neutral_bg }
#[inline]
pub(super) fn col_btn_neutral_fg() -> COLORREF { theme().btn_neutral_fg }
#[inline]
pub(super) fn col_btn_neutral_border() -> COLORREF { theme().btn_neutral_border }
#[inline]
pub(super) fn col_btn_chip_card_bg() -> COLORREF { theme().btn_chip_card_bg }
#[inline]
pub(super) fn col_btn_chip_canvas_bg() -> COLORREF { theme().btn_chip_canvas_bg }
#[inline]
pub(super) fn col_btn_chip_fg() -> COLORREF { theme().btn_chip_fg }
#[inline]
pub(super) fn col_btn_chip_border() -> COLORREF { theme().btn_chip_border }
#[inline]
pub(super) fn col_btn_nav_bg() -> COLORREF { theme().btn_nav_bg }
#[inline]
pub(super) fn col_btn_nav_fg() -> COLORREF { theme().btn_nav_fg }
#[inline]
pub(super) fn col_btn_nav_border() -> COLORREF { theme().btn_nav_border }
#[inline]
pub(super) fn col_btn_theme_bg() -> COLORREF { theme().btn_theme_bg }
#[inline]
pub(super) fn col_btn_theme_fg() -> COLORREF { theme().btn_theme_fg }
#[inline]
pub(super) fn col_btn_theme_border() -> COLORREF { theme().btn_theme_border }

/// Applies native Windows 10/11 visual styles (`uxtheme.dll::SetWindowTheme`, documented public API)
/// to a single child control so ComboBoxes (`DarkMode_CFD`) and scrollable Edit controls
/// (`DarkMode_Explorer`) match the active Dark/Light theme instead of staying bright white in Dark Mode.
/// Silently no-ops on older Windows builds that do not ship dark visual style classes.
pub(super) unsafe fn apply_child_native_theme(ctrl: HWND) {
    if ctrl.is_null() || IsWindow(ctrl) == 0 {
        return;
    }
    #[link(name = "uxtheme.dll", kind = "raw-dylib", modifiers = "+verbatim")]
    extern "system" {
        fn SetWindowTheme(hwnd: HWND, psz_sub_app_name: *const u16, psz_sub_id_list: *const u16) -> i32;
    }
    let mut cls = [0u16; 48];
    let n = GetClassNameW(ctrl, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
    let class_name = String::from_utf16_lossy(&cls[..n]);
    let light = is_light_theme();
    if class_name.eq_ignore_ascii_case("ComboBox") {
        if light {
            let _ = SetWindowTheme(ctrl, ptr::null(), ptr::null());
        } else {
            let sub = to_wide("DarkMode_CFD");
            let _ = SetWindowTheme(ctrl, sub.as_ptr(), ptr::null());
        }
    } else if class_name.eq_ignore_ascii_case("Edit") || class_name.eq_ignore_ascii_case("RICHEDIT50W") {
        let sub = to_wide(if light { "Explorer" } else { "DarkMode_Explorer" });
        let _ = SetWindowTheme(ctrl, sub.as_ptr(), ptr::null());
    } else if class_name.eq_ignore_ascii_case("msctls_trackbar32") {
        // Force comctl32 TrackBar to drop its cached WM_CTLCOLORSTATIC background bitmap
        // when toggling Dark <-> Light live!
        const WM_THEMECHANGED: UINT = 0x031A;
        let _ = SendMessageW(ctrl, WM_THEMECHANGED, 0, 0);
        let _ = InvalidateRect(ctrl, ptr::null(), 1);
    }
}

/// Applies the active Dark/Light Windows DWM titlebar attribute to `hwnd` and syncs native
/// uxtheme styles on all child ComboBox / Edit controls.
pub(super) unsafe fn apply_window_theme_chrome(hwnd: HWND) {
    if hwnd.is_null() || IsWindow(hwnd) == 0 {
        return;
    }
    let dark: DWORD = if is_light_theme() { 0 } else { 1 };
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &dark as *const _ as *const _,
        std::mem::size_of::<DWORD>() as DWORD,
    );
    unsafe extern "system" fn enum_child_theme_cb(child: HWND, _lp: LPARAM) -> BOOL {
        apply_child_native_theme(child);
        1
    }
    let _ = EnumChildWindows(hwnd, Some(enum_child_theme_cb), 0);
}

/// Rebuilds the shared input/card GDI brushes for the active theme and forces an immediate
/// flicker-free redraw (client + children + DWM titlebar) of every currently open window.
pub(super) unsafe fn refresh_all_windows_theme() {
    let new_input = CreateSolidBrush(col_input_bg());
    let new_card = CreateSolidBrush(col_card());
    let old_input = G_BRUSH_INPUT.swap(new_input as usize, Ordering::AcqRel);
    let old_card = G_BRUSH_CARD.swap(new_card as usize, Ordering::AcqRel);

    UI.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(st) = g.as_mut() {
                st.brush_input = new_input as usize;
                st.brush_card = new_card as usize;
            }
        }
    });

    if old_input != 0 && old_input != new_input as usize {
        DeleteObject(old_input as HGDIOBJ);
    }
    if old_card != 0 && old_card != new_card as usize {
        DeleteObject(old_card as HGDIOBJ);
    }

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
    let flags = RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW;
    for atom in atoms {
        let hw = atom.load(Ordering::Acquire) as HWND;
        if !hw.is_null() && IsWindow(hw) != 0 {
            apply_window_theme_chrome(hw);
            let _ = RedrawWindow(hw, ptr::null(), ptr::null_mut(), flags);
        }
    }
    refresh_help_window_content();
    refresh_energy_info_view();
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    fn rel_lum(c: COLORREF) -> f64 {
        let (r, g, b) = colorref_to_rgb(c);
        let lin = |ch: u8| {
            let s = ch as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(fg: COLORREF, bg: COLORREF) -> f64 {
        let l1 = rel_lum(fg);
        let l2 = rel_lum(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn test_dark_and_light_theme_wcag_aa_contrast_pairs() {
        for (name, t) in [("dark", &DARK_THEME), ("light", &LIGHT_THEME)] {
            let pairs = [
                ("text/bg", t.text, t.bg),
                ("text/card", t.text, t.card),
                ("text/input", t.text, t.input_bg),
                ("text/row", t.text, t.row_bg),
                ("text/row_sel", t.text, t.row_sel_bg),
                ("text/slate", t.text, t.slate_bg),
                ("muted/bg", t.muted, t.bg),
                ("muted/card", t.muted, t.card),
                ("muted/row", t.muted, t.row_bg),
                ("muted/row_sel", t.muted, t.row_sel_bg),
                ("muted/slate", t.muted, t.slate_bg),
                ("muted/plot", t.muted, t.plot_bg),
                ("disabled_fg/disabled_btn", t.btn_disabled_fg, t.btn_disabled_bg),
                ("neutral_fg/neutral_btn", t.btn_neutral_fg, t.btn_neutral_bg),
                ("chip_fg/chip_card", t.btn_chip_fg, t.btn_chip_card_bg),
                ("chip_fg/chip_canvas", t.btn_chip_fg, t.btn_chip_canvas_bg),
                ("nav_fg/nav_btn", t.btn_nav_fg, t.btn_nav_bg),
                ("theme_fg/theme_btn", t.btn_theme_fg, t.btn_theme_bg),
                ("green/card", t.green, t.card),
                ("green/green_bg", t.green, t.green_bg),
                ("amber/card", t.amber, t.card),
                ("amber/amber_bg", t.amber, t.amber_bg),
                ("blue/card", t.blue, t.card),
                ("info/info_bg", t.info_fg, t.info_bg),
                ("group/slate", t.group_fg, t.slate_bg),
                ("kpi_blue/kpi_bg", t.kpi_blue, t.kpi_bg),
            ];
            for (label, fg, bg) in pairs {
                let cr = contrast(fg, bg);
                assert!(
                    cr >= 4.5,
                    "Theme '{name}' pair '{label}' failed WCAG AA contrast: {cr:.2}:1 (< 4.5:1)"
                );
            }
        }
    }
}
