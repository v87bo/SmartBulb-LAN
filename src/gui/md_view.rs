//! Zero-Crate Native Markdown & Structured-Data Viewer (`RICHEDIT50W` / `Msftedit.dll`).
//!
//! Renders two distinct long-term formats into crisp, Dark/Light synchronized Windows RichEdit 4.1
//! views with selectable/copyable text (`Ctrl+C`), clickable HTTPS links (`EN_LINK`), and safe
//! automatic fallback to a standard read-only `EDIT` control if `Msftedit.dll` is unavailable:
//! 1. **Pure Markdown → RTF** (`markdown_to_rtf`): used by the bilingual Quick Guide & Credits (`help_win.rs`).
//! 2. **Structured Data → Aligned RTF Table** (`structured_doc_to_rtf`): consumes presentation-agnostic
//!    [`crate::diagnostics::StructuredDoc`] sections & `key/value/status` rows (`energy_win.rs` Card 3).

use super::*;
use crate::diagnostics::{InfoStatus, StructuredDoc};
use std::fmt::Write as _;
use std::sync::OnceLock;

const EM_SETMARGINS: UINT = 0x00D3;
const EC_LEFTMARGIN: WPARAM = 0x0001;
const EC_RIGHTMARGIN: WPARAM = 0x0002;
const EM_SETBKGNDCOLOR: UINT = WM_USER + 67;
const EM_SETEVENTMASK: UINT = WM_USER + 69;
const EM_GETTEXTRANGE: UINT = WM_USER + 75;
const EM_AUTOURLDETECT: UINT = WM_USER + 91;
const EM_SETTEXTEX: UINT = WM_USER + 97;
const EN_LINK: UINT = 0x070B;
const ENM_LINK: LPARAM = 0x0400_0000;
const ST_DEFAULT: DWORD = 0;
const CP_ACP: UINT = 0;

#[repr(C)]
#[derive(Clone, Copy)]
struct CharRange {
    cp_min: i32,
    cp_max: i32,
}

#[repr(C)]
struct SetTextEx {
    flags: DWORD,
    codepage: UINT,
}

#[repr(C, packed(4))]
struct TextRangeW {
    chrg: CharRange,
    lpstr_text: *mut u16,
}

/// Exact ABI layout of Windows SDK `ENLINK` (`Richedit.h` under `#include <pshpack4.h>`).
#[repr(C, packed(4))]
struct EnLink {
    nmhdr: NMHDR,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    chrg: CharRange,
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
}

static G_RICHEDIT_AVAILABLE: OnceLock<bool> = OnceLock::new();

/// Loads `Msftedit.dll` once per process to register `RICHEDIT50W`; returns `false` if unavailable.
pub(super) fn ensure_richedit_loaded() -> bool {
    *G_RICHEDIT_AVAILABLE.get_or_init(|| {
        let dll = to_wide("Msftedit.dll");
        // SAFETY: `LoadLibraryW` accepts a NUL-terminated UTF-16 DLL name and returns a module handle or NULL.
        let hmod = unsafe { LoadLibraryW(dll.as_ptr()) };
        !hmod.is_null()
    })
}

/// Returns `true` if `ctrl` is a `RICHEDIT50W` window (vs. fallback `EDIT`).
pub(super) unsafe fn is_richedit_hwnd(ctrl: HWND) -> bool {
    if ctrl.is_null() || IsWindow(ctrl) == 0 {
        return false;
    }
    let mut cls = [0u16; 32];
    let n = GetClassNameW(ctrl, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&cls[..n]).eq_ignore_ascii_case("RICHEDIT50W")
}

/// Creates a read-only `RICHEDIT50W` viewer (or falls back cleanly to `EDIT` if `Msftedit.dll` fails).
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn create_rich_viewer(
    parent: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: u16,
    fallback_font: HFONT,
    scale_pct: u32,
) -> HWND {
    let style = WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY;
    if ensure_richedit_loaded() {
        let rich = create_child(parent, "RICHEDIT50W", "", style, x, y, w, h, id, ptr::null_mut());
        if !rich.is_null() {
            SendMessageW(rich, EM_AUTOURLDETECT, 1, 0);
            SendMessageW(rich, EM_SETEVENTMASK, 0, ENM_LINK);
            let pad = sc(10, scale_pct).clamp(4, 24) as usize;
            let margins = ((pad & 0xFFFF) << 16) | (pad & 0xFFFF);
            SendMessageW(rich, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, margins as LPARAM);
            SendMessageW(rich, EM_SETBKGNDCOLOR, 0, col_input_bg() as LPARAM);
            apply_child_native_theme(rich);
            rich
        } else {
            create_child(parent, "EDIT", "", style, x, y, w, h, id, fallback_font)
        }
    } else {
        create_child(parent, "EDIT", "", style, x, y, w, h, id, fallback_font)
    }
}

/// Updates the background, scrollbar chrome, and rendered RTF (or plain fallback) of a viewer control.
pub(super) unsafe fn apply_rich_content(ctrl: HWND, rtf: &str, plain_fallback: &str) {
    if ctrl.is_null() || IsWindow(ctrl) == 0 {
        return;
    }
    if is_richedit_hwnd(ctrl) {
        SendMessageW(ctrl, EM_SETBKGNDCOLOR, 0, col_input_bg() as LPARAM);
        apply_child_native_theme(ctrl);
        let mut bytes = Vec::with_capacity(rtf.len() + 1);
        bytes.extend_from_slice(rtf.as_bytes());
        bytes.push(0);
        let st = SetTextEx {
            flags: ST_DEFAULT,
            codepage: CP_ACP,
        };
        SendMessageW(
            ctrl,
            EM_SETTEXTEX,
            &st as *const SetTextEx as WPARAM,
            bytes.as_ptr() as LPARAM,
        );
        // Reset caret & scroll to top so refreshed docs start cleanly at the first heading
        SendMessageW(ctrl, EM_SETSEL, 0, 0);
    } else {
        let w = to_wide(plain_fallback);
        SetWindowTextW(ctrl, w.as_ptr());
    }
}

/// Handles `WM_NOTIFY` (`EN_LINK`) on a parent window hosting a `RICHEDIT50W` viewer.
/// Opens clicked `https://` or `mailto:` URLs safely via [`shell_open_target`].
pub(super) unsafe fn handle_rich_notify(parent: HWND, lparam: LPARAM) -> bool {
    if lparam == 0 || G_AUDIT_MODE.load(Ordering::Relaxed) {
        return false;
    }
    let hdr = &*(lparam as *const NMHDR);
    if hdr.code != EN_LINK {
        return false;
    }
    let enl = &*(lparam as *const EnLink);
    let click_msg = enl.msg;
    if click_msg != WM_LBUTTONUP {
        return false;
    }
    let chrg = enl.chrg;
    let ctrl = hdr.hwndFrom;
    if ctrl.is_null() || chrg.cp_max <= chrg.cp_min {
        return false;
    }
    let span_len = (chrg.cp_max - chrg.cp_min) as usize;
    if span_len == 0 || span_len > 512 {
        return false;
    }
    let mut buf = vec![0u16; span_len + 2];
    let mut tr = TextRangeW {
        chrg,
        lpstr_text: buf.as_mut_ptr(),
    };
    let copied = SendMessageW(ctrl, EM_GETTEXTRANGE, 0, &mut tr as *mut TextRangeW as LPARAM);
    if copied <= 0 {
        return false;
    }
    let url = from_wide_slice(&buf).trim().to_string();
    if url.starts_with("https://") || url.starts_with("mailto:") {
        shell_open_target(parent, &url);
        return true;
    }
    false
}

// =========================================================================
// PURE-RUST RTF GENERATORS (0 CRATES · 100% UNIT-TESTABLE · UNICODE SAFE)
// =========================================================================

fn rtf_col(c: COLORREF) -> String {
    let (r, g, b) = colorref_to_rgb(c);
    format!("\\red{r}\\green{g}\\blue{b};")
}

/// Builds the RTF header with `Segoe UI` (`\f0`), `Consolas` (`\f1`), and active Dark/Light color table:
/// `\cf1` text, `\cf2` muted, `\cf3` blue accent, `\cf4` green OK, `\cf5` amber warn, `\cf6` red err, `\cf7` inline code.
fn rtf_header(light: bool) -> String {
    let (c_text, c_muted, c_blue, c_green, c_amber, c_red, c_code) = if light {
        (
            rgb(15, 23, 42),
            rgb(71, 85, 105),
            rgb(29, 78, 216),
            rgb(22, 101, 52),
            rgb(146, 64, 14),
            rgb(185, 28, 28),
            rgb(15, 118, 110),
        )
    } else {
        (
            rgb(238, 242, 248),
            rgb(156, 168, 188),
            rgb(96, 165, 250),
            rgb(34, 197, 94),
            rgb(245, 158, 11),
            rgb(248, 113, 113),
            rgb(125, 211, 252),
        )
    };
    format!(
        "{{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1\
         {{\\fonttbl{{\\f0\\fswiss Segoe UI;}}{{\\f1\\fmodern Consolas;}}}}\
         {{\\colortbl;{}{}{}{}{}{}{}}}\
         \\viewkind4\\f0\\fs19\\cf1 ",
        rtf_col(c_text),
        rtf_col(c_muted),
        rtf_col(c_blue),
        rtf_col(c_green),
        rtf_col(c_amber),
        rtf_col(c_red),
        rtf_col(c_code),
    )
}

/// Appends arbitrary UTF-8 text as pure ASCII RTF with `\uN?` Unicode escapes.
fn push_rtf_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\t' => out.push_str("\\tab "),
            '\r' | '\n' => {}
            c if c.is_ascii() && (c as u32) >= 0x20 => out.push(c),
            c => {
                let mut u16buf = [0u16; 2];
                for unit in c.encode_utf16(&mut u16buf).iter().copied() {
                    let _ = write!(out, "\\u{}?", unit as i16);
                }
            }
        }
    }
}

/// Renders inline Markdown (`**bold**`, `` `code` ``, `[label](https://...)`) into RTF runs.
fn push_md_inline_rtf(out: &mut String, line: &str) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // Bold `**...**`
        if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'*' {
            if let Some(end_rel) = line[i + 2..].find("**") {
                let inner = &line[i + 2..i + 2 + end_rel];
                out.push_str("{\\b ");
                push_rtf_escaped(out, inner);
                out.push('}');
                i += 4 + end_rel;
                continue;
            }
        }
        // Inline code `` `...` ``
        if bytes[i] == b'`' {
            if let Some(end_rel) = line[i + 1..].find('`') {
                let inner = &line[i + 1..i + 1 + end_rel];
                out.push_str("{\\f1\\fs18\\cf7 ");
                push_rtf_escaped(out, inner);
                out.push('}');
                i += 2 + end_rel;
                continue;
            }
        }
        // Markdown link `[label](url)` -> `label (url)` so EM_AUTOURLDETECT makes url clickable!
        if bytes[i] == b'[' {
            if let Some(close_br) = line[i + 1..].find("](") {
                let label_end = i + 1 + close_br;
                let url_start = label_end + 2;
                if let Some(close_par) = line[url_start..].find(')') {
                    let label = &line[i + 1..label_end];
                    let url = &line[url_start..url_start + close_par];
                    out.push_str("{\\b ");
                    push_rtf_escaped(out, label);
                    out.push_str("} (");
                    push_rtf_escaped(out, url);
                    out.push(')');
                    i = url_start + close_par + 1;
                    continue;
                }
            }
        }
        // Plain character (UTF-8 aware)
        let ch = line[i..].chars().next().unwrap_or(' ');
        let mut tmp = [0u8; 4];
        push_rtf_escaped(out, ch.encode_utf8(&mut tmp));
        i += ch.len_utf8();
    }
}

/// Pure-Rust Markdown → RTF converter (`H1/H2/H3`, dividers, bullets, numbered lists, `**bold**`, `` `code` ``, links).
pub(super) fn markdown_to_rtf(md: &str, light_theme: bool) -> String {
    let mut out = rtf_header(light_theme);
    let mut first = true;
    for raw_line in md.lines() {
        let line = raw_line.trim_end();
        if !first {
            out.push_str("\\par\n");
        }
        first = false;

        if line.trim().is_empty() {
            out.push_str("\\pard\\sa40 ");
            continue;
        }
        if line.trim() == "---" {
            out.push_str("\\pard\\sb40\\sa80\\cf2 ");
            push_rtf_escaped(&mut out, "────────────────────────────────────────────────────────");
            continue;
        }
        if let Some(h1) = line.strip_prefix("# ") {
            out.push_str("\\pard\\sb40\\sa100\\b\\fs26\\cf3 ");
            push_rtf_escaped(&mut out, h1.trim());
            out.push_str("\\b0\\fs19\\cf1 ");
            continue;
        }
        if let Some(h2) = line.strip_prefix("## ") {
            out.push_str("\\pard\\sb140\\sa60\\b\\fs22\\cf3 ");
            push_rtf_escaped(&mut out, h2.trim());
            out.push_str("\\b0\\fs19\\cf1 ");
            continue;
        }
        if let Some(h3) = line.strip_prefix("### ") {
            out.push_str("\\pard\\sb100\\sa40\\b\\fs20\\cf4 ");
            push_rtf_escaped(&mut out, h3.trim());
            out.push_str("\\b0\\fs19\\cf1 ");
            continue;
        }
        if let Some(item) = line.trim_start().strip_prefix("- ").or_else(|| line.trim_start().strip_prefix("* ")) {
            out.push_str("\\pard\\li280\\fi-180\\sa40\\tx280\\cf3 ");
            push_rtf_escaped(&mut out, "•");
            out.push_str("\\cf1\\tab ");
            push_md_inline_rtf(&mut out, item.trim());
            continue;
        }
        // Numbered list (`1. `, `2. `, ...)
        let trimmed = line.trim_start();
        if let Some((num_part, rest)) = trimmed.split_once(". ") {
            if !num_part.is_empty() && num_part.len() <= 3 && num_part.bytes().all(|b| b.is_ascii_digit()) {
                out.push_str("\\pard\\li300\\fi-220\\sa40\\tx300{\\b\\cf3 ");
                push_rtf_escaped(&mut out, num_part);
                out.push_str(".}\\tab ");
                push_md_inline_rtf(&mut out, rest.trim());
                continue;
            }
        }
        out.push_str("\\pard\\sa60\\cf1 ");
        push_md_inline_rtf(&mut out, trimmed);
    }
    out.push('}');
    out
}

/// Converts a presentation-agnostic [`StructuredDoc`] into a color-coded, tab-aligned RTF table view.
pub(super) fn structured_doc_to_rtf(doc: &StructuredDoc, light_theme: bool) -> String {
    let mut out = rtf_header(light_theme);
    let mut first = true;

    if !doc.title.is_empty() {
        out.push_str("\\pard\\sb20\\sa50\\b\\fs21\\cf3 ");
        push_rtf_escaped(&mut out, &doc.title);
        out.push_str("\\b0\\fs19\\cf1 ");
        first = false;
    }
    if let Some(sub) = &doc.subtitle {
        if !sub.is_empty() {
            if !first {
                out.push_str("\\par\n");
            }
            out.push_str("\\pard\\sa70\\fs18\\cf2 ");
            push_rtf_escaped(&mut out, sub);
            out.push_str("\\fs19\\cf1 ");
            first = false;
        }
    }

    for sec in &doc.sections {
        if !first {
            out.push_str("\\par\n");
        }
        first = false;
        out.push_str("\\pard\\sb100\\sa40\\b\\fs19\\cf3 ");
        push_rtf_escaped(&mut out, &sec.title.to_ascii_uppercase());
        out.push_str("\\b0\\cf1 ");

        for row in &sec.rows {
            out.push_str("\\par\n\\pard\\li120\\tx2380\\sa30{\\b\\fs18\\cf2 ");
            push_rtf_escaped(&mut out, &row.key);
            out.push_str("}\\tab ");
            let (val_style, reset) = match row.status {
                InfoStatus::Ok => ("\\b\\cf4 ", "\\b0\\cf1 "),
                InfoStatus::Warn => ("\\b\\cf5 ", "\\b0\\cf1 "),
                InfoStatus::Error => ("\\b\\cf6 ", "\\b0\\cf1 "),
                InfoStatus::Muted => ("\\cf2 ", "\\cf1 "),
                InfoStatus::Normal => ("\\cf1 ", ""),
            };
            out.push_str("\\fs18");
            out.push_str(val_style);
            push_rtf_escaped(&mut out, &row.value);
            out.push_str(reset);
        }
    }
    out.push('}');
    out
}

/// Strips simple Markdown markers for the plain-text `EDIT` fallback.
pub(super) fn markdown_to_plain(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    for line in md.lines() {
        let clean = line
            .replace("**", "")
            .replace('`', "");
        if let Some(h) = clean.strip_prefix("# ") {
            out.push_str(&h.to_ascii_uppercase());
        } else if let Some(h) = clean.strip_prefix("## ") {
            out.push('[');
            out.push_str(h);
            out.push(']');
        } else if let Some(h) = clean.strip_prefix("### ") {
            out.push_str(h);
        } else {
            out.push_str(&clean);
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::{InfoRow, InfoSection};

    #[test]
    fn test_enlink_abi_size_matches_win32_pshpack4() {
        // Under Windows SDK Richedit.h `#include <pshpack4.h>`:
        // NMHDR (24 on x64) + UINT (4) + WPARAM (8) + LPARAM (8) + CHARRANGE (8) = 52 bytes
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<EnLink>(), 52);
        assert_eq!(std::mem::size_of::<SetTextEx>(), 8);
    }

    #[test]
    fn test_markdown_to_rtf_unicode_and_inline_styles() {
        let md = "# Guia Rápido\n## Conexão\n- Use **LAN** (`< 20 ms`) e [GitHub](https://github.com/v87bo/SmartBulb-LAN)\n---";
        let rtf = markdown_to_rtf(md, false);
        assert!(rtf.starts_with("{\\rtf1\\ansi"));
        assert!(rtf.ends_with('}'));
        assert!(rtf.is_ascii(), "RTF output must be pure ASCII with \\uN? escapes");
        assert!(rtf.contains("{\\b LAN}"));
        assert!(rtf.contains("{\\f1\\fs18\\cf7 < 20 ms}"));
        assert!(rtf.contains("https://github.com/v87bo/SmartBulb-LAN"));
        // PT-BR accented chars (`á`, `ã`) encoded cleanly via `\uN?`
        assert!(rtf.contains("\\u225?"));
        assert!(rtf.contains("\\u227?"));
    }

    #[test]
    fn test_structured_doc_to_rtf_status_colors_and_tabs() {
        let doc = StructuredDoc {
            title: "Perfil Técnico".to_string(),
            subtitle: Some("Resumo".to_string()),
            sections: vec![InfoSection::new(
                "Rede",
                vec![
                    InfoRow::new("Status", "Online", InfoStatus::Ok),
                    InfoRow::new("Sinal", "-85 dBm", InfoStatus::Error),
                ],
            )],
        };
        let rtf_dark = structured_doc_to_rtf(&doc, false);
        let rtf_light = structured_doc_to_rtf(&doc, true);
        assert!(rtf_dark.is_ascii());
        assert!(rtf_light.is_ascii());
        assert!(rtf_dark.contains("\\tx2380"));
        assert!(rtf_dark.contains("\\cf4 Online"));
        assert!(rtf_dark.contains("\\cf6 -85 dBm"));
        assert_ne!(rtf_dark, rtf_light);
    }
}
