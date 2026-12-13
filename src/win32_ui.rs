#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;

pub type BOOL = i32;
pub type DWORD = u32;
pub type WORD = u16;
pub type UINT = u32;
pub type LONG = i32;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HDC = *mut c_void;
pub type HFONT = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HPEN = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HMENU = *mut c_void;
pub type HMONITOR = *mut c_void;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type ATOM = u16;
pub type COLORREF = u32;

pub const WS_OVERLAPPED: DWORD = 0x0000_0000;
pub const WS_POPUP: DWORD = 0x8000_0000;
pub const WS_CAPTION: DWORD = 0x00C0_0000;
pub const WS_SYSMENU: DWORD = 0x0008_0000;
pub const WS_THICKFRAME: DWORD = 0x0004_0000;
pub const WS_MINIMIZEBOX: DWORD = 0x0002_0000;
pub const WS_MAXIMIZEBOX: DWORD = 0x0001_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;
pub const WS_CHILD: DWORD = 0x4000_0000;
pub const WS_TABSTOP: DWORD = 0x0001_0000;
pub const WS_BORDER: DWORD = 0x0080_0000;
pub const WS_VSCROLL: DWORD = 0x0020_0000;
pub const WS_CLIPCHILDREN: DWORD = 0x0200_0000;
pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;

pub const ES_MULTILINE: DWORD = 0x0004;
pub const ES_AUTOHSCROLL: DWORD = 0x0080;
pub const ES_AUTOVSCROLL: DWORD = 0x0040;
pub const ES_PASSWORD: DWORD = 0x0020;
pub const ES_READONLY: DWORD = 0x0800;
pub const ES_NUMBER: DWORD = 0x2000;
pub const ES_CENTER: DWORD = 0x0001;
pub const EN_KILLFOCUS: WORD = 0x0200;

pub const BS_OWNERDRAW: DWORD = 0x0000_000B;

pub const CBS_DROPDOWNLIST: DWORD = 0x0003;
pub const CB_ADDSTRING: UINT = 0x0143;
pub const CB_GETCOUNT: UINT = 0x0146;
pub const CB_GETCURSEL: UINT = 0x0147;
pub const CB_GETLBTEXT: UINT = 0x0148;
pub const CB_GETLBTEXTLEN: UINT = 0x0149;
pub const CB_RESETCONTENT: UINT = 0x014B;
pub const CB_SETCURSEL: UINT = 0x014E;

pub const PM_REMOVE: UINT = 0x0001;
pub const RDW_INVALIDATE: UINT = 0x0001;
pub const RDW_ALLCHILDREN: UINT = 0x0080;
pub const RDW_UPDATENOW: UINT = 0x0100;

pub const SW_HIDE: i32 = 0;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const SW_SHOW: i32 = 5;
pub const SW_RESTORE: i32 = 9;
pub const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;

pub const WM_NULL: UINT = 0x0000;
pub const WM_CREATE: UINT = 0x0001;
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_SIZE: UINT = 0x0005;
pub const WM_ACTIVATE: UINT = 0x0006;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_ERASEBKGND: UINT = 0x0014;
pub const WM_ENDSESSION: UINT = 0x0016;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const WM_SETFONT: UINT = 0x0030;
pub const WM_DRAWITEM: UINT = 0x002B;
pub const WM_NOTIFY: UINT = 0x004E;
pub const WM_CONTEXTMENU: UINT = 0x007B;
pub const WM_DISPLAYCHANGE: UINT = 0x007E;
pub const WM_NCDESTROY: UINT = 0x0082;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_COMMAND: UINT = 0x0111;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_HSCROLL: UINT = 0x0114;
pub const WM_CTLCOLOREDIT: UINT = 0x0133;
pub const WM_CTLCOLORLISTBOX: UINT = 0x0134;
pub const WM_CTLCOLORSTATIC: UINT = 0x0138;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_MOUSEWHEEL: UINT = 0x020A;
pub const WM_MOUSELEAVE: UINT = 0x02A3;
pub const WM_USER: UINT = 0x0400;
pub const WM_APP: UINT = 0x8000;
pub const DI_NORMAL: UINT = 0x0003;

pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

pub const NIM_ADD: DWORD = 0x0000_0000;
pub const NIM_MODIFY: DWORD = 0x0000_0001;
pub const NIM_DELETE: DWORD = 0x0000_0002;
pub const NIF_MESSAGE: UINT = 0x0000_0001;
pub const NIF_ICON: UINT = 0x0000_0002;
pub const NIF_TIP: UINT = 0x0000_0004;
pub const NIF_INFO: UINT = 0x0000_0010;
pub const NIIF_INFO: DWORD = 0x0000_0001;
pub const NIIF_USER: DWORD = 0x0000_0004;
pub const NIIF_LARGE_ICON: DWORD = 0x0000_0020;

pub const TPM_LEFTALIGN: UINT = 0x0000;
pub const TPM_RIGHTBUTTON: UINT = 0x0002;
pub const TPM_BOTTOMALIGN: UINT = 0x0020;
pub const MF_STRING: UINT = 0x0000_0000;
pub const MF_GRAYED: UINT = 0x0000_0001;
pub const MF_CHECKED: UINT = 0x0000_0008;
pub const MF_POPUP: UINT = 0x0000_0010;
pub const MF_SEPARATOR: UINT = 0x0000_0800;
pub const IDI_APPLICATION: *const u16 = 32512 as *const u16;
pub const BI_RGB: DWORD = 0;
pub const DIB_RGB_COLORS: UINT = 0;

pub const VK_RETURN: WPARAM = 0x0D;
pub const VK_ESCAPE: WPARAM = 0x1B;

pub const TBS_HORZ: DWORD = 0x0000;
pub const TBS_NOTICKS: DWORD = 0x0010;
pub const TBM_GETPOS: UINT = WM_USER;
pub const TBM_SETPOS: UINT = WM_USER + 5;
pub const TBM_SETRANGEMIN: UINT = WM_USER + 7;
pub const TBM_SETRANGEMAX: UINT = WM_USER + 8;
pub const TBM_GETTHUMBRECT: UINT = WM_USER + 25;
pub const TBM_GETCHANNELRECT: UINT = WM_USER + 26;
pub const TB_THUMBTRACK: u16 = 5;
pub const TB_ENDTRACK: u16 = 8;

pub const TTS_ALWAYSTIP: DWORD = 0x01;
pub const TTS_NOPREFIX: DWORD = 0x02;
pub const TTF_IDISHWND: UINT = 0x0001;
pub const TTF_SUBCLASS: UINT = 0x0010;
pub const TTM_SETDELAYTIME: UINT = WM_USER + 3;
pub const TTM_SETMAXTIPWIDTH: UINT = WM_USER + 24;
pub const TTM_ADDTOOLW: UINT = WM_USER + 50;
pub const TTDT_AUTOPOP: WPARAM = 2;
pub const TTDT_INITIAL: WPARAM = 3;

pub const BN_CLICKED: WORD = 0;
pub const ODS_SELECTED: UINT = 0x0001;
pub const ODS_DISABLED: UINT = 0x0004;
pub const ODS_FOCUS: UINT = 0x0010;

pub const DC_BRUSH: i32 = 18;
pub const DC_PEN: i32 = 19;
pub const NULL_BRUSH: i32 = 5;
pub const LOGPIXELSX: i32 = 88;
pub const TME_LEAVE: DWORD = 0x0000_0002;
pub const NM_CUSTOMDRAW: UINT = (-12i32) as UINT;
pub const CDDS_PREPAINT: DWORD = 0x0000_0001;
pub const CDDS_ITEM: DWORD = 0x0001_0000;
pub const CDDS_ITEMPREPAINT: DWORD = CDDS_ITEM | CDDS_PREPAINT;
pub const CDRF_DODEFAULT: LRESULT = 0x0000_0000;
pub const CDRF_SKIPDEFAULT: LRESULT = 0x0000_0004;
pub const CDRF_NOTIFYITEMDRAW: LRESULT = 0x0000_0020;
pub const TBCD_TICS: usize = 1;
pub const TBCD_THUMB: usize = 2;
pub const TBCD_CHANNEL: usize = 3;
pub const CDIS_SELECTED: UINT = 0x0001;
pub const CDIS_DISABLED: UINT = 0x0004;
pub const CDIS_FOCUS: UINT = 0x0010;
pub const CDIS_HOT: UINT = 0x0040;
pub const ERROR_ALREADY_EXISTS: DWORD = 183;
pub const SMTO_ABORTIFHUNG: UINT = 0x0002;
pub const COINIT_APARTMENTTHREADED: DWORD = 0x2;
pub const COINIT_DISABLE_OLE1DDE: DWORD = 0x4;

pub const DT_LEFT: UINT = 0x0000;
pub const DT_CENTER: UINT = 0x0001;
pub const DT_RIGHT: UINT = 0x0002;
pub const DT_VCENTER: UINT = 0x0004;
pub const DT_WORDBREAK: UINT = 0x0010;
pub const DT_SINGLELINE: UINT = 0x0020;
pub const DT_CALCRECT: UINT = 0x0400;
pub const DT_NOPREFIX: UINT = 0x0800;
pub const DT_END_ELLIPSIS: UINT = 0x8000;

pub const RDW_ERASE: UINT = 0x0004;
pub const RDW_FRAME: UINT = 0x0400;

pub const TRANSPARENT: i32 = 1;
pub const PS_SOLID: i32 = 0;
pub const SRCCOPY: DWORD = 0x00CC_0020;

pub const FW_NORMAL: i32 = 400;
pub const FW_SEMIBOLD: i32 = 600;
pub const FW_BOLD: i32 = 700;
pub const DEFAULT_CHARSET: DWORD = 1;
pub const CLEARTYPE_QUALITY: DWORD = 5;

pub const IDC_ARROW: *const u16 = std::ptr::without_provenance(32512);
pub const IDC_HAND: *const u16 = std::ptr::without_provenance(32649);
pub const CS_HREDRAW: UINT = 0x0002;
pub const CS_VREDRAW: UINT = 0x0001;
pub const CS_DBLCLKS: UINT = 0x0008;
pub const DWMWA_USE_IMMERSIVE_DARK_MODE: DWORD = 20;
pub const DWMWA_WINDOW_CORNER_PREFERENCE: DWORD = 33;
pub const DWMWCP_ROUND: DWORD = 2;

pub const EM_SETSEL: UINT = 0x00B1;
pub const EM_SCROLLCARET: UINT = 0x00B7;
pub const SPI_GETWORKAREA: UINT = 0x0030;
pub const MONITOR_DEFAULTTONEAREST: DWORD = 0x0000_0002;

pub const CC_RGBINIT: DWORD = 0x0000_0001;
pub const CC_FULLOPEN: DWORD = 0x0000_0002;

pub const OFN_OVERWRITEPROMPT: DWORD = 0x0000_0002;
pub const OFN_NOCHANGEDIR: DWORD = 0x0000_0008;
pub const OFN_PATHMUSTEXIST: DWORD = 0x0000_0800;
pub const OFN_FILEMUSTEXIST: DWORD = 0x0000_1000;

pub const IMAGE_ICON: UINT = 1;
pub const LR_SHARED: UINT = 0x8000;
pub const SM_CXICON: i32 = 11;
pub const SM_CYICON: i32 = 12;
pub const SM_CXSMICON: i32 = 49;
pub const SM_CYSMICON: i32 = 50;

pub const MAIN_WIN_CLASS_NAME: &str = "SmartBulbLanWinClass";
pub const WM_APP_EXTERNAL_SYNC: UINT = WM_APP + 6;
pub const WM_APP_AGENT_CMD: UINT = WM_APP + 7;
pub const WM_APP_AI_REQUEST: UINT = WM_APP + 14;
pub const AGENT_BRIDGE_PIPE_NAME: &str = r"\\.\pipe\SmartBulbLAN_AgentBridge";
pub const WDA_NONE: DWORD = 0x0000_0000;
pub const WDA_EXCLUDEFROMCAPTURE: DWORD = 0x0000_0011;

pub const PW_CLIENTONLY: UINT = 0x0000_0001;
pub const PW_RENDERFULLCONTENT: UINT = 0x0000_0002;

pub const PIPE_ACCESS_DUPLEX: DWORD = 0x0000_0003;
pub const FILE_FLAG_FIRST_PIPE_INSTANCE: DWORD = 0x0008_0000;
pub const PIPE_TYPE_BYTE: DWORD = 0x0000_0000;
pub const PIPE_READMODE_BYTE: DWORD = 0x0000_0000;
pub const PIPE_WAIT: DWORD = 0x0000_0000;
pub const PIPE_REJECT_REMOTE_CLIENTS: DWORD = 0x0000_0008;
pub const ERROR_PIPE_CONNECTED: DWORD = 535;
pub const SDDL_REVISION_1: DWORD = 1;
pub const GWL_STYLE: i32 = -16;
pub const WM_GETTEXT: UINT = 0x000D;
pub const WM_GETTEXTLENGTH: UINT = 0x000E;
pub const CBN_SELCHANGE: WORD = 1;
pub const EN_CHANGE_CODE: WORD = 0x0300;

#[repr(C)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MONITORINFO {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct DRAWITEMSTRUCT {
    pub CtlType: UINT,
    pub CtlID: UINT,
    pub itemID: UINT,
    pub itemAction: UINT,
    pub itemState: UINT,
    pub hwndItem: HWND,
    pub hDC: HDC,
    pub rcItem: RECT,
    pub itemData: usize,
}

#[repr(C)]
pub struct INITCOMMONCONTROLSEX {
    pub dwSize: DWORD,
    pub dwICC: DWORD,
}

#[repr(C)]
pub struct TTTOOLINFOW {
    pub cbSize: UINT,
    pub uFlags: UINT,
    pub hwnd: HWND,
    pub uId: usize,
    pub rect: RECT,
    pub hinst: HINSTANCE,
    pub lpszText: *mut u16,
    pub lParam: LPARAM,
    pub lpReserved: *mut c_void,
}

#[repr(C)]
pub struct CHOOSECOLORW {
    pub lStructSize: DWORD,
    pub hwndOwner: HWND,
    pub hInstance: HWND,
    pub rgbResult: COLORREF,
    pub lpCustColors: *mut COLORREF,
    pub Flags: DWORD,
    pub lCustData: LPARAM,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: *const u16,
}

#[repr(C)]
pub struct OPENFILENAMEW {
    pub lStructSize: DWORD,
    pub hwndOwner: HWND,
    pub hInstance: HINSTANCE,
    pub lpstrFilter: *const u16,
    pub lpstrCustomFilter: *mut u16,
    pub nMaxCustFilter: DWORD,
    pub nFilterIndex: DWORD,
    pub lpstrFile: *mut u16,
    pub nMaxFile: DWORD,
    pub lpstrFileTitle: *mut u16,
    pub nMaxFileTitle: DWORD,
    pub lpstrInitialDir: *const u16,
    pub lpstrTitle: *const u16,
    pub Flags: DWORD,
    pub nFileOffset: WORD,
    pub nFileExtension: WORD,
    pub lpstrDefExt: *const u16,
    pub lCustData: LPARAM,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: *const u16,
    pub pvReserved: *mut c_void,
    pub dwReserved: DWORD,
    pub FlagsEx: DWORD,
}

#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[inline]
pub const fn colorref_to_rgb(c: COLORREF) -> (u8, u8, u8) {
    ((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn from_wide_slice(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: DWORD,
    pub hWnd: HWND,
    pub uID: UINT,
    pub uFlags: UINT,
    pub uCallbackMessage: UINT,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: DWORD,
    pub dwStateMask: DWORD,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: UINT,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: DWORD,
    pub guidItem: [u32; 4],
    pub hBalloonIcon: HICON,
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: DWORD,
    pub yHotspot: DWORD,
    pub hbmMask: HANDLE,
    pub hbmColor: HANDLE,
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: DWORD,
    pub biWidth: LONG,
    pub biHeight: LONG,
    pub biPlanes: WORD,
    pub biBitCount: WORD,
    pub biCompression: DWORD,
    pub biSizeImage: DWORD,
    pub biXPelsPerMeter: LONG,
    pub biYPelsPerMeter: LONG,
    pub biClrUsed: DWORD,
    pub biClrImportant: DWORD,
}

#[repr(C)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [DWORD; 1],
}

#[repr(C)]
pub struct SECURITY_ATTRIBUTES {
    pub nLength: DWORD,
    pub lpSecurityDescriptor: *mut c_void,
    pub bInheritHandle: BOOL,
}

pub const WM_GETMINMAXINFO: UINT = 0x0024;
pub const GR_GDIOBJECTS: DWORD = 0;
pub const GR_USEROBJECTS: DWORD = 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MINMAXINFO {
    pub ptReserved: POINT,
    pub ptMaxSize: POINT,
    pub ptMaxPosition: POINT,
    pub ptMinTrackSize: POINT,
    pub ptMaxTrackSize: POINT,
}

#[link(name = "advapi32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        StringSecurityDescriptor: *const u16,
        StringSDRevision: DWORD,
        SecurityDescriptor: *mut *mut c_void,
        SecurityDescriptorSize: *mut DWORD,
    ) -> BOOL;
}

#[link(name = "kernel32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn LocalFree(hMem: *mut c_void) -> *mut c_void;
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *const c_void;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentProcessId() -> DWORD;
    pub fn SetProcessWorkingSetSize(
        hProcess: HANDLE,
        dwMinimumWorkingSetSize: usize,
        dwMaximumWorkingSetSize: usize,
    ) -> BOOL;
    pub fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME);
    pub fn CreateNamedPipeW(
        lpName: *const u16,
        dwOpenMode: DWORD,
        dwPipeMode: DWORD,
        nMaxInstances: DWORD,
        nOutBufferSize: DWORD,
        nInBufferSize: DWORD,
        nDefaultTimeOut: DWORD,
        lpSecurityAttributes: *mut c_void,
    ) -> HANDLE;
    pub fn ConnectNamedPipe(hNamedPipe: HANDLE, lpOverlapped: *mut c_void) -> BOOL;
    pub fn DisconnectNamedPipe(hNamedPipe: HANDLE) -> BOOL;
    pub fn GetNamedPipeClientProcessId(Pipe: HANDLE, ClientProcessId: *mut DWORD) -> BOOL;
    pub fn WaitNamedPipeW(lpNamedPipeName: *const u16, nTimeOut: DWORD) -> BOOL;
    pub fn ReadFile(
        hFile: HANDLE,
        lpBuffer: *mut c_void,
        nNumberOfBytesToRead: DWORD,
        lpNumberOfBytesRead: *mut DWORD,
        lpOverlapped: *mut c_void,
    ) -> BOOL;
    pub fn WriteFile(
        hFile: HANDLE,
        lpBuffer: *const c_void,
        nNumberOfBytesToWrite: DWORD,
        lpNumberOfBytesWritten: *mut DWORD,
        lpOverlapped: *mut c_void,
    ) -> BOOL;
    pub fn FlushFileBuffers(hFile: HANDLE) -> BOOL;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn GetLastError() -> DWORD;
    pub fn CreateMutexW(
        lpMutexAttributes: *mut c_void,
        bInitialOwner: BOOL,
        lpName: *const u16,
    ) -> HANDLE;
    pub fn CreateProcessW(
        lpApplicationName: *const u16,
        lpCommandLine: *mut u16,
        lpProcessAttributes: *mut c_void,
        lpThreadAttributes: *mut c_void,
        bInheritHandles: BOOL,
        dwCreationFlags: DWORD,
        lpEnvironment: *mut c_void,
        lpCurrentDirectory: *const u16,
        lpStartupInfo: *const STARTUPINFOW,
        lpProcessInformation: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

#[repr(C)]
pub struct STARTUPINFOW {
    pub cb: DWORD,
    pub lpReserved: *mut u16,
    pub lpDesktop: *mut u16,
    pub lpTitle: *mut u16,
    pub dwX: DWORD,
    pub dwY: DWORD,
    pub dwXSize: DWORD,
    pub dwYSize: DWORD,
    pub dwXCountChars: DWORD,
    pub dwYCountChars: DWORD,
    pub dwFillAttribute: DWORD,
    pub dwFlags: DWORD,
    pub wShowWindow: WORD,
    pub cbReserved2: WORD,
    pub lpReserved2: *mut u8,
    pub hStdInput: HANDLE,
    pub hStdOutput: HANDLE,
    pub hStdError: HANDLE,
}

#[repr(C)]
pub struct PROCESS_INFORMATION {
    pub hProcess: HANDLE,
    pub hThread: HANDLE,
    pub dwProcessId: DWORD,
    pub dwThreadId: DWORD,
}

/// Escapes a single argument according to Windows `CommandLineToArgvW` / MSVCRT quoting rules.
pub fn quote_win32_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.bytes().any(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\x0B' | b'"')) {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            backslashes = 0;
            out.push('"');
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Spawns a detached Windows executable with `bInheritHandles = FALSE` so caller shell pipes
/// (e.g. PowerShell `| Out-Null` or `$(...)`) never inherit handles or hang waiting for the GUI.
pub fn spawn_detached_windows_exe(exe_path: &std::path::Path, args: &[&str]) -> Result<(), String> {
    const DETACHED_PROCESS: DWORD = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: DWORD = 0x0000_0200;

    let mut app_w: Vec<u16> = exe_path.as_os_str().encode_wide().collect();
    app_w.push(0);

    let mut cmd_w: Vec<u16> = Vec::with_capacity(app_w.len() + 32);
    cmd_w.push(b'"' as u16);
    cmd_w.extend_from_slice(&app_w[..app_w.len() - 1]);
    cmd_w.push(b'"' as u16);
    for a in args {
        cmd_w.push(b' ' as u16);
        let escaped = quote_win32_arg(a);
        cmd_w.extend(OsStr::new(&escaped).encode_wide());
    }
    cmd_w.push(0);

    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as DWORD;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            app_w.as_ptr(),
            cmd_w.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0, // bInheritHandles = FALSE (zero inherited console/pipe handles!)
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            std::ptr::null_mut(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        if ok == 0 {
            return Err(format!(
                "CreateProcessW failed for {} (win32 error {})",
                exe_path.display(),
                GetLastError()
            ));
        }
        if !pi.hThread.is_null() {
            let _ = CloseHandle(pi.hThread);
        }
        if !pi.hProcess.is_null() {
            let _ = CloseHandle(pi.hProcess);
        }
    }
    Ok(())
}

#[link(name = "shell32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn Shell_NotifyIconW(dwMessage: DWORD, lpData: *const NOTIFYICONDATAW) -> BOOL;
    pub fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: i32,
    ) -> HINSTANCE;
}

/// V3: Strict allowlist for `shell_open_target`: only official SmartBulb-LAN GitHub/Sponsor/Ko-fi
/// HTTPS URLs or an existing local directory (no UNC paths, no control chars, no executables/schemes).
pub fn is_safe_shell_open_target(target: &str) -> bool {
    if target.chars().any(|c| c.is_control()) {
        return false;
    }
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed == "https://github.com/v87bo/SmartBulb-LAN"
        || trimmed.starts_with("https://github.com/v87bo/SmartBulb-LAN/")
        || trimmed == "https://github.com/sponsors/v87bo"
        || trimmed == "https://ko-fi.com/v87bo"
    {
        return !trimmed.contains(' ') && !trimmed.contains('"');
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") || trimmed.contains("://") {
        return false;
    }
    let p = std::path::Path::new(trimmed);
    p.is_dir()
}

/// Opens a validated official `https://` URL or local directory path cleanly via Windows Shell (`ShellExecuteW`).
///
/// # Safety
/// `hwnd` must be either null or a valid Win32 window handle owned by the calling thread.
pub unsafe fn shell_open_target(hwnd: HWND, target: &str) {
    if !is_safe_shell_open_target(target) {
        return;
    }
    let verb = to_wide("open");
    let file = to_wide(target.trim());
    unsafe {
        let _ = ShellExecuteW(
            hwnd,
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
}

#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: DWORD,
    pub dwFlags: DWORD,
    pub hwndTrack: HWND,
    pub dwHoverTime: DWORD,
}

#[repr(C)]
pub struct NMHDR {
    pub hwndFrom: HWND,
    pub idFrom: usize,
    pub code: UINT,
}

#[repr(C)]
pub struct NMCUSTOMDRAW {
    pub hdr: NMHDR,
    pub dwDrawStage: DWORD,
    pub hdc: HDC,
    pub rc: RECT,
    pub dwItemSpec: usize,
    pub uItemState: UINT,
    pub lItemlParam: LPARAM,
}

pub type SUBCLASSPROC = unsafe extern "system" fn(
    hWnd: HWND,
    uMsg: UINT,
    wParam: WPARAM,
    lParam: LPARAM,
    uIdSubclass: usize,
    dwRefData: usize,
) -> LRESULT;

#[link(name = "comctl32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn InitCommonControlsEx(picce: *const INITCOMMONCONTROLSEX) -> BOOL;
    pub fn SetWindowSubclass(
        hWnd: HWND,
        pfnSubclass: SUBCLASSPROC,
        uIdSubclass: usize,
        dwRefData: usize,
    ) -> BOOL;
    pub fn RemoveWindowSubclass(
        hWnd: HWND,
        pfnSubclass: SUBCLASSPROC,
        uIdSubclass: usize,
    ) -> BOOL;
    pub fn DefSubclassProc(hWnd: HWND, uMsg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
}

#[link(name = "comdlg32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn ChooseColorW(lpcc: *mut CHOOSECOLORW) -> BOOL;
    pub fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
    pub fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "dwmapi.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn DwmSetWindowAttribute(
        hwnd: HWND,
        dwAttribute: DWORD,
        pvAttribute: *const c_void,
        cbAttribute: DWORD,
    ) -> LONG;
}

#[link(name = "ole32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: DWORD) -> LONG;
    pub fn CoUninitialize();
}

#[link(name = "user32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn SetProcessDPIAware() -> BOOL;
    pub fn SystemParametersInfoW(uiAction: UINT, uiParam: UINT, pvParam: *mut c_void, fWinIni: UINT) -> BOOL;
    pub fn AdjustWindowRectEx(lpRect: *mut RECT, dwStyle: DWORD, bMenu: BOOL, dwExStyle: DWORD) -> BOOL;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn SetCursor(hCursor: HCURSOR) -> HCURSOR;
    pub fn TrackMouseEvent(lpEventTrack: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub fn UpdateWindow(hWnd: HWND) -> BOOL;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn PeekMessageW(
        lpMsg: *mut MSG,
        hWnd: HWND,
        wMsgFilterMin: UINT,
        wMsgFilterMax: UINT,
        wRemoveMsg: UINT,
    ) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    pub fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub fn RedrawWindow(hWnd: HWND, lprcUpdate: *const RECT, hrgnUpdate: HANDLE, flags: UINT) -> BOOL;
    pub fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    pub fn DrawTextW(hdc: HDC, lpchText: *const u16, cchText: i32, lprc: *mut RECT, format: UINT) -> i32;
    pub fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    pub fn SendMessageTimeoutW(
        hWnd: HWND,
        Msg: UINT,
        wParam: WPARAM,
        lParam: LPARAM,
        fuFlags: UINT,
        uTimeout: UINT,
        lpdwResult: *mut usize,
    ) -> LRESULT;
    pub fn GetClassNameW(hWnd: HWND, lpClassName: *mut u16, nMaxCount: i32) -> i32;
    pub fn GetWindowLongW(hWnd: HWND, nIndex: i32) -> LONG;
    pub fn GetDlgCtrlID(hWnd: HWND) -> i32;
    pub fn GetDlgItem(hDlg: HWND, nIDDlgItem: i32) -> HWND;
    pub fn GetActiveWindow() -> HWND;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetLastActivePopup(hWnd: HWND) -> HWND;
    pub fn IsDialogMessageW(hDlg: HWND, lpMsg: *mut MSG) -> BOOL;
    pub fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn IsWindowEnabled(hWnd: HWND) -> BOOL;
    pub fn IsIconic(hWnd: HWND) -> BOOL;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn SetActiveWindow(hWnd: HWND) -> HWND;
    pub fn BringWindowToTop(hWnd: HWND) -> BOOL;
    pub fn MoveWindow(hWnd: HWND, X: i32, Y: i32, nWidth: i32, nHeight: i32, bRepaint: BOOL) -> BOOL;
    pub fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn ClientToScreen(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub fn EnumChildWindows(
        hWndParent: HWND,
        lpEnumFunc: Option<unsafe extern "system" fn(HWND, LPARAM) -> BOOL>,
        lParam: LPARAM,
    ) -> BOOL;
    pub fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: UINT, lpTimerFunc: *const c_void) -> usize;
    pub fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    pub fn MessageBoxW(hWnd: HWND, lpText: *const u16, lpCaption: *const u16, uType: UINT) -> i32;
    pub fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> HWND;
    pub fn LoadIconW(hInstance: HINSTANCE, lpIconName: *const u16) -> HICON;
    pub fn LoadImageW(
        hInst: HINSTANCE,
        name: *const u16,
        img_type: UINT,
        cx: i32,
        cy: i32,
        fuLoad: UINT,
    ) -> HANDLE;
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn DestroyIcon(hIcon: HICON) -> BOOL;
    pub fn CreateIconIndirect(piconinfo: *const ICONINFO) -> HICON;
    pub fn DrawIconEx(
        hdc: HDC,
        xLeft: i32,
        yTop: i32,
        hIcon: HICON,
        cxWidth: i32,
        cyWidth: i32,
        istepIfAniCur: UINT,
        hbrFlickerFreeDraw: HBRUSH,
        diFlags: UINT,
    ) -> BOOL;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(hMenu: HMENU, uFlags: UINT, uIDNewItem: usize, lpNewItem: *const u16) -> BOOL;
    pub fn SetMenuDefaultItem(hMenu: HMENU, uItem: UINT, fByPos: UINT) -> BOOL;
    pub fn TrackPopupMenu(
        hMenu: HMENU,
        uFlags: UINT,
        x: i32,
        y: i32,
        nReserved: i32,
        hWnd: HWND,
        prcRect: *const RECT,
    ) -> BOOL;
    pub fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    pub fn RegisterWindowMessageW(lpString: *const u16) -> UINT;
    pub fn PrintWindow(hwnd: HWND, hdcBlt: HDC, nFlags: UINT) -> BOOL;
    pub fn SetFocus(hWnd: HWND) -> HWND;
    pub fn GetFocus() -> HWND;
    pub fn MonitorFromPoint(pt: POINT, dwFlags: DWORD) -> HMONITOR;
    pub fn MonitorFromWindow(hwnd: HWND, dwFlags: DWORD) -> HMONITOR;
    pub fn GetMonitorInfoW(hMonitor: HMONITOR, lpmi: *mut MONITORINFO) -> BOOL;
    pub fn GetGuiResources(hProcess: HANDLE, uiFlags: DWORD) -> DWORD;
    pub fn ScreenToClient(hWnd: HWND, lpPoint: *mut POINT) -> BOOL;
    pub fn EnumWindows(
        lpEnumFunc: Option<unsafe extern "system" fn(HWND, LPARAM) -> BOOL>,
        lParam: LPARAM,
    ) -> BOOL;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn SetWindowDisplayAffinity(hWnd: HWND, dwAffinity: DWORD) -> BOOL;
}

/// Enables Per-Monitor DPI Awareness v2 on Windows 10 1703+ with graceful fallback to
/// `SetProcessDPIAware()` on older Windows builds.
pub fn enable_best_dpi_awareness() {
    unsafe {
        let w_user32 = to_wide("user32.dll");
        let h_user32 = GetModuleHandleW(w_user32.as_ptr());
        if !h_user32.is_null() {
            let proc = GetProcAddress(
                h_user32,
                c"SetProcessDpiAwarenessContext".as_ptr().cast::<u8>(),
            );
            if !proc.is_null() {
                let func: unsafe extern "system" fn(isize) -> BOOL = std::mem::transmute(proc);
                if func(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 {
                    return;
                }
            }
        }
        let _ = SetProcessDPIAware();
    }
}

/// Returns the system DPI dynamically via `GetDpiForSystem` (Win10 1607+) with fallback to
/// `GetDeviceCaps(LOGPIXELSX)` on older Windows versions (avoids static import load failure).
pub fn get_system_dpi() -> u32 {
    unsafe {
        let w_user32 = to_wide("user32.dll");
        let h_user32 = GetModuleHandleW(w_user32.as_ptr());
        if !h_user32.is_null() {
            let proc = GetProcAddress(h_user32, c"GetDpiForSystem".as_ptr().cast::<u8>());
            if !proc.is_null() {
                let func: unsafe extern "system" fn() -> UINT = std::mem::transmute(proc);
                let dpi = func();
                if dpi >= 96 {
                    return dpi;
                }
            }
        }
        let hdc = GetDC(std::ptr::null_mut());
        if !hdc.is_null() {
            let dpi = GetDeviceCaps(hdc, LOGPIXELSX);
            ReleaseDC(std::ptr::null_mut(), hdc);
            if dpi >= 96 {
                return dpi as u32;
            }
        }
        96
    }
}

/// Returns the per-monitor DPI for `hwnd` via `GetDpiForWindow` (Win10 1607+) with graceful
/// fallback to `get_system_dpi()` on older Windows builds or when `hwnd` is null.
///
/// # Safety
/// `hwnd` must be null or a valid window handle.
pub unsafe fn get_dpi_for_window(hwnd: HWND) -> u32 {
    if !hwnd.is_null() {
        let w_user32 = to_wide("user32.dll");
        let h_user32 = GetModuleHandleW(w_user32.as_ptr());
        if !h_user32.is_null() {
            let proc = GetProcAddress(h_user32, c"GetDpiForWindow".as_ptr().cast::<u8>());
            if !proc.is_null() {
                let func: unsafe extern "system" fn(HWND) -> UINT = std::mem::transmute(proc);
                let dpi = func(hwnd);
                if dpi >= 96 {
                    return dpi;
                }
            }
        }
    }
    get_system_dpi()
}

/// Adjusts a client rect into an outer window rect for the specified monitor DPI via
/// `AdjustWindowRectExForDpi` (Win10 1607+), falling back to `AdjustWindowRectEx`.
pub fn adjust_window_rect_for_dpi(rc: &mut RECT, style: DWORD, ex_style: DWORD, dpi: u32) {
    unsafe {
        let eff_dpi = dpi.max(96);
        let w_user32 = to_wide("user32.dll");
        let h_user32 = GetModuleHandleW(w_user32.as_ptr());
        if !h_user32.is_null() {
            let proc = GetProcAddress(h_user32, c"AdjustWindowRectExForDpi".as_ptr().cast::<u8>());
            if !proc.is_null() {
                let func: unsafe extern "system" fn(*mut RECT, DWORD, BOOL, DWORD, UINT) -> BOOL =
                    std::mem::transmute(proc);
                if func(rc as *mut RECT, style, 0, ex_style, eff_dpi) != 0 {
                    return;
                }
            }
        }
        let _ = AdjustWindowRectEx(rc, style, 0, ex_style);
    }
}

/// Hints Windows to trim unused working-set pages (typically drops RAM to ~1–2 MB while hidden in tray).
pub fn trim_process_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Loads the multi-resolution icon resource (ID 1) embedded in the `.exe` at exact system metrics size.
/// Returns null if the current binary has no embedded icon resource (e.g. unit-test harness).
pub fn load_embedded_app_icon(small: bool) -> HICON {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        if hinst.is_null() {
            return std::ptr::null_mut();
        }
        let cx = GetSystemMetrics(if small { SM_CXSMICON } else { SM_CXICON }).max(16);
        let cy = GetSystemMetrics(if small { SM_CYSMICON } else { SM_CYICON }).max(16);
        LoadImageW(hinst, std::ptr::without_provenance::<u16>(1), IMAGE_ICON, cx, cy, LR_SHARED) as HICON
    }
}

/// Non-blocking notification to a running `SmartBulbLAN.exe` GUI (visible or in System Tray)
/// so its window controls and tray lightbulb icon stay live-synced after CLI commands.
pub fn notify_running_gui_sync(refresh_bulb: bool) {
    unsafe {
        let cls = to_wide(MAIN_WIN_CLASS_NAME);
        let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
        if !hwnd.is_null() && IsWindow(hwnd) != 0 {
            let _ = PostMessageW(hwnd, WM_APP_EXTERNAL_SYNC, usize::from(refresh_bulb), 0);
        }
    }
}

/// Sends a passive, non-authorizing `WM_APP_AI_REQUEST` signal to a running `--demo` GUI instance
/// so repeated `gui launch --demo` calls focus/prompt the existing demo window instead of spawning duplicates.
pub fn notify_running_demo_gui_ai_request(suggested_tier: u8, suggested_ttl_secs: u32) -> bool {
    unsafe {
        let cls = to_wide("SmartBulbLanDemoWinClass");
        let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
        if !hwnd.is_null() && IsWindow(hwnd) != 0 {
            let _ = PostMessageW(
                hwnd,
                WM_APP_AI_REQUEST,
                suggested_tier as WPARAM,
                suggested_ttl_secs as LPARAM,
            );
            return true;
        }
        false
    }
}

/// Sends a passive, non-authorizing `WM_APP_AI_REQUEST` signal to a running SmartBulb-LAN GUI
/// (real or `--demo`) so the user can review terms and explicitly authorize AI access via 2FA.
pub fn notify_running_gui_ai_request(suggested_tier: u8, suggested_ttl_secs: u32) -> bool {
    unsafe {
        for cls_name in [MAIN_WIN_CLASS_NAME, "SmartBulbLanDemoWinClass"] {
            let cls = to_wide(cls_name);
            let hwnd = FindWindowW(cls.as_ptr(), std::ptr::null());
            if !hwnd.is_null() && IsWindow(hwnd) != 0 {
                let _ = PostMessageW(
                    hwnd,
                    WM_APP_AI_REQUEST,
                    suggested_tier as WPARAM,
                    suggested_ttl_secs as LPARAM,
                );
                return true;
            }
        }
        false
    }
}

pub const MB_OK: UINT = 0x0000_0000;
pub const MB_YESNOCANCEL: UINT = 0x0000_0003;
pub const MB_YESNO: UINT = 0x0000_0004;
pub const MB_ICONERROR: UINT = 0x0000_0010;
pub const MB_ICONQUESTION: UINT = 0x0000_0020;
pub const MB_ICONWARNING: UINT = 0x0000_0030;
pub const MB_ICONINFORMATION: UINT = 0x0000_0040;
pub const MB_DEFBUTTON2: UINT = 0x0000_0100;
pub const MB_SETFOREGROUND: UINT = 0x0001_0000;
pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

#[link(name = "gdi32.dll", kind = "raw-dylib", modifiers = "+verbatim")]
extern "system" {
    pub fn CreateSolidBrush(color: COLORREF) -> HBRUSH;
    pub fn CreatePen(iStyle: i32, cWidth: i32, color: COLORREF) -> HPEN;
    pub fn CreateFontW(
        cHeight: i32,
        cWidth: i32,
        cEscapement: i32,
        cOrientation: i32,
        cWeight: i32,
        bItalic: DWORD,
        bUnderline: DWORD,
        bStrikeOut: DWORD,
        iCharSet: DWORD,
        iOutPrecision: DWORD,
        iClipPrecision: DWORD,
        iQuality: DWORD,
        iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HFONT;
    pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    pub fn GetStockObject(i: i32) -> HGDIOBJ;
    pub fn SetDCBrushColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn SetDCPenColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub fn SetBkColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn SetTextColor(hdc: HDC, color: COLORREF) -> COLORREF;
    pub fn RoundRect(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> BOOL;
    pub fn Ellipse(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> BOOL;
    pub fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> HANDLE;
    pub fn SelectClipRgn(hdc: HDC, hrgn: HANDLE) -> i32;
    pub fn SaveDC(hdc: HDC) -> i32;
    pub fn RestoreDC(hdc: HDC, nSavedDC: i32) -> BOOL;
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HANDLE;
    pub fn BitBlt(
        hdc: HDC,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdcSrc: HDC,
        x1: i32,
        y1: i32,
        rop: DWORD,
    ) -> BOOL;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn CreateBitmap(nWidth: i32, nHeight: i32, nPlanes: UINT, nBitCount: UINT, lpBits: *const c_void) -> HANDLE;
    pub fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: UINT,
        ppvBits: *mut *mut c_void,
        hSection: HANDLE,
        offset: DWORD,
    ) -> HANDLE;
    pub fn GetDIBits(
        hdc: HDC,
        hbm: HANDLE,
        start: UINT,
        cLines: UINT,
        lpvBits: *mut c_void,
        lpbmi: *mut BITMAPINFO,
        usage: UINT,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_colorref_wide_and_win32_arg_quoting() {
        let c = rgb(0x12, 0x34, 0x56);
        assert_eq!(colorref_to_rgb(c), (0x12, 0x34, 0x56));

        let w = to_wide("Olá Bulb");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(from_wide_slice(&w), "Olá Bulb");
        assert_eq!(from_wide_slice(&[b'A' as u16, b'B' as u16, 0, b'C' as u16]), "AB");

        assert_eq!(quote_win32_arg("plain"), "plain");
        assert_eq!(quote_win32_arg(""), "\"\"");
        assert_eq!(quote_win32_arg("hello world"), "\"hello world\"");
        assert_eq!(quote_win32_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_win32_arg(r"C:\My Folder\"), r#""C:\My Folder\\""#);

        // V3: ShellExecuteW allowlist blocks command/scheme/foreign-URL injection
        assert!(is_safe_shell_open_target("https://github.com/v87bo/SmartBulb-LAN"));
        assert!(is_safe_shell_open_target("https://github.com/v87bo/SmartBulb-LAN/releases"));
        assert!(is_safe_shell_open_target("https://github.com/sponsors/v87bo"));
        assert!(is_safe_shell_open_target("https://ko-fi.com/v87bo"));
        assert!(!is_safe_shell_open_target("https://evil.example.com/phish"));
        assert!(!is_safe_shell_open_target("cmd.exe /c calc"));
        assert!(!is_safe_shell_open_target("powershell:calc"));
        assert!(!is_safe_shell_open_target("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_safe_shell_open_target(r"\\attacker\share\payload"));
        assert!(!is_safe_shell_open_target("https://github.com/v87bo/SmartBulb-LAN\r\n"));

        // Win32 x64 ABI sanity checks for NM_CUSTOMDRAW & TrackMouseEvent structs
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(std::mem::size_of::<NMHDR>(), 24);
            assert_eq!(std::mem::size_of::<NMCUSTOMDRAW>(), 80);
            assert_eq!(std::mem::size_of::<TRACKMOUSEEVENT>(), 24);
        }
    }
}
