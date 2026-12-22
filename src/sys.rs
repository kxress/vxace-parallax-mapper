// Win32 declarations this DLL uses. Declared by hand to keep the build small.
#![allow(non_camel_case_types, clippy::upper_case_acronyms)]

use core::ffi::c_void;

pub type HANDLE = *mut c_void;
pub type HMODULE = HANDLE;
pub type HWND = HANDLE;
pub type HGDIOBJ = HANDLE;
pub type HHOOK = HANDLE;
pub type HDC = HANDLE;
pub type BOOL = i32;
pub type HOOKPROC = unsafe extern "system" fn(i32, usize, isize) -> isize;
pub type WNDPROC = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BITMAP {
    pub bm_type: i32,
    pub bm_width: i32,
    pub bm_height: i32,
    pub bm_width_bytes: i32,
    pub bm_planes: u16,
    pub bm_bits_pixel: u16,
    pub bm_bits: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BITMAPINFOHEADER {
    pub bi_size: u32,
    pub bi_width: i32,
    pub bi_height: i32,
    pub bi_planes: u16,
    pub bi_bit_count: u16,
    pub bi_compression: u32,
    pub bi_size_image: u32,
    pub bi_x_pels_per_meter: i32,
    pub bi_y_pels_per_meter: i32,
    pub bi_clr_used: u32,
    pub bi_clr_important: u32,
}

impl BITMAPINFOHEADER {
    /// A 32-bit image whose rows go from the top down.
    pub fn top_down(width: i32, height: i32) -> BITMAPINFOHEADER {
        BITMAPINFOHEADER {
            bi_size: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            bi_width: width,
            bi_height: -height,
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DIBSECTION {
    pub bm: BITMAP,
    pub bmih: BITMAPINFOHEADER,
    pub bitfields: [u32; 3],
    pub section: HANDLE,
    pub offset: u32,
}

#[repr(C)]
pub struct WNDCLASSW {
    pub style: u32,
    pub wnd_proc: WNDPROC,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: HMODULE,
    pub icon: HANDLE,
    pub cursor: HANDLE,
    pub background: HANDLE,
    pub menu_name: *const u16,
    pub class_name: *const u16,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub erase: BOOL,
    pub paint: RECT,
    pub restore: BOOL,
    pub inc_update: BOOL,
    pub reserved: [u8; 32],
}

#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub size: u32,
    pub flags: u32,
    pub hwnd: HWND,
    pub hover_time: u32,
}

/// The first version of TOOLINFOW, which every version of the tooltip
/// control accepts.
#[repr(C)]
pub struct TOOLINFOW {
    pub size: u32,
    pub flags: u32,
    pub hwnd: HWND,
    pub id: usize,
    pub rect: RECT,
    pub instance: HMODULE,
    pub text: *const u16,
}

#[repr(C)]
pub struct INITCOMMONCONTROLSEX {
    pub size: u32,
    pub icc: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct MONITORINFO {
    pub size: u32,
    pub monitor: RECT,
    /// Without the taskbar.
    pub work: RECT,
    pub flags: u32,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: POINT,
}

pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const GA_ROOT: u32 = 2;
pub const WH_GETMESSAGE: i32 = 3;
pub const HC_ACTION: i32 = 0;
pub const PM_REMOVE: usize = 1;
pub const WM_NULL: u32 = 0;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_PAINT: u32 = 0x000f;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_SETTEXT: u32 = 0x000c;
pub const WM_GETTEXT: u32 = 0x000d;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_RBUTTONDBLCLK: u32 = 0x0206;
pub const WM_APP: u32 = 0x8000;
pub const HTCLIENT: usize = 1;
pub const SWP_NOSIZE: u32 = 0x1;
pub const SWP_NOMOVE: u32 = 0x2;
pub const WM_WINDOWPOSCHANGED: u32 = 0x0047;
pub const SWP_NOZORDER: u32 = 0x4;
pub const SWP_NOACTIVATE: u32 = 0x10;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOWNA: i32 = 8;
pub const SW_SHOW: i32 = 5;
pub const RGN_OR: i32 = 2;
pub const MB_OKCANCEL: u32 = 0x1;
pub const MB_ICONINFORMATION: u32 = 0x40;
pub const MB_DEFBUTTON2: u32 = 0x100;
pub const IDOK: i32 = 1;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_NCACTIVATE: u32 = 0x0086;
pub const WM_HSCROLL: u32 = 0x0114;
pub const WM_VSCROLL: u32 = 0x0115;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_MOUSEWHEEL: u32 = 0x020a;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const GWL_WNDPROC: i32 = -4;
pub const GWL_STYLE: i32 = -16;
pub const SB_HORZ: i32 = 0;
pub const SB_VERT: i32 = 1;
/// To the top, or to the left.
pub const SB_TOP: usize = 6;
pub const SB_THUMBTRACK: usize = 5;
pub const MB_ICONWARNING: u32 = 0x30;
pub const MB_ICONERROR: u32 = 0x10;
pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
pub const RRF_RT_REG_SZ: u32 = 0x2;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_MOUSELEAVE: u32 = 0x02a3;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_CAPTION: u32 = 0x00c0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_EX_TOPMOST: u32 = 0x8;
pub const WS_EX_TOOLWINDOW: u32 = 0x80;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
pub const CS_DROPSHADOW: u32 = 0x2_0000;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub const WS_EX_NOPARENTNOTIFY: u32 = 0x4;
pub const CW_USEDEFAULT: i32 = 0x8000_0000_u32 as i32;
pub const GW_HWNDNEXT: u32 = 2;
pub const GW_OWNER: u32 = 4;
pub const GW_CHILD: u32 = 5;
pub const IDC_ARROW: usize = 32512;
pub const IDC_CROSS: usize = 32515;
pub const IDC_SIZEALL: usize = 32646;
pub const IDC_SIZENWSE: usize = 32642;
pub const IDC_NO: usize = 32648;
pub const IDC_SIZENESW: usize = 32643;
pub const OFN_HIDEREADONLY: u32 = 0x4;
pub const OFN_NOCHANGEDIR: u32 = 0x8;
pub const OFN_FILEMUSTEXIST: u32 = 0x1000;
pub const TME_LEAVE: u32 = 2;
pub const TTS_ALWAYSTIP: u32 = 0x1;
pub const TTS_NOPREFIX: u32 = 0x2;
pub const TTF_SUBCLASS: u32 = 0x10;
pub const TTM_ADDTOOLW: u32 = 0x0432;
pub const TTM_DELTOOLW: u32 = 0x0433;
pub const TTM_NEWTOOLRECTW: u32 = 0x0434;
pub const TTM_GETTOOLCOUNT: u32 = 0x040d;
pub const TTM_ENUMTOOLSW: u32 = 0x043a;
pub const IMAGE_BITMAP: u32 = 0;
pub const LR_CREATEDIBSECTION: u32 = 0x2000;
pub const TTM_SETMAXTIPWIDTH: u32 = 0x0418;
pub const ICC_BAR_CLASSES: u32 = 0x4;
pub const DIB_RGB_COLORS: u32 = 0;
pub const TRANSPARENT: i32 = 1;
pub const DEFAULT_CHARSET: u32 = 1;
pub const CLEARTYPE_QUALITY: u32 = 5;
pub const SRCCOPY: u32 = 0x00cc_0020;
pub const VK_F2: usize = 0x71;
pub const VK_F3: usize = 0x72;
pub const VK_F4: usize = 0x73;
pub const VK_F8: usize = 0x77;
pub const VK_BACK: usize = 0x08;
pub const VK_SHIFT: usize = 0x10;
pub const VK_CONTROL: usize = 0x11;
pub const VK_MENU: usize = 0x12;
/// Mouse message wParam flags.
pub const MK_LBUTTON: usize = 0x1;
pub const MK_RBUTTON: usize = 0x2;
pub const MK_SHIFT: usize = 0x4;
pub const MK_CONTROL: usize = 0x8;
pub const VK_RETURN: usize = 0x0d;
pub const VK_ESCAPE: usize = 0x1b;
pub const VK_LEFT: usize = 0x25;
pub const VK_UP: usize = 0x26;
pub const VK_RIGHT: usize = 0x27;
pub const VK_DOWN: usize = 0x28;
pub const VK_DELETE: usize = 0x2e;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> HMODULE;
    pub fn GetModuleFileNameW(module: HMODULE, buf: *mut u16, size: u32) -> u32;
    pub fn LoadLibraryW(name: *const u16) -> HMODULE;
    pub fn GetProcAddress(module: HMODULE, name: *const u8) -> *const c_void;
    pub fn VirtualProtect(addr: *const c_void, size: usize, new: u32, old: *mut u32) -> BOOL;
    pub fn VirtualAlloc(addr: *const c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    pub fn FlushInstructionCache(process: HANDLE, addr: *const c_void, size: usize) -> BOOL;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn DisableThreadLibraryCalls(module: HMODULE) -> BOOL;
    pub fn GetTickCount() -> u32;
    pub fn GetCurrentThreadId() -> u32;
}

#[link(name = "user32")]
extern "system" {
    pub fn GetClassNameW(hwnd: HWND, buf: *mut u16, size: i32) -> i32;
    pub fn GetDlgCtrlID(hwnd: HWND) -> i32;
    pub fn EnumThreadWindows(thread: u32, found: unsafe extern "system" fn(HWND, isize) -> BOOL, param: isize) -> BOOL;
    pub fn LoadImageW(module: HMODULE, name: *const u16, kind: u32, width: i32, height: i32, flags: u32) -> HANDLE;
    pub fn GetAncestor(hwnd: HWND, flags: u32) -> HWND;
    pub fn IsWindow(hwnd: HWND) -> BOOL;
    pub fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: BOOL) -> BOOL;
    pub fn SetWindowsHookExW(id: i32, proc: HOOKPROC, module: HMODULE, thread: u32) -> HHOOK;
    pub fn CallNextHookEx(hook: HHOOK, code: i32, wparam: usize, lparam: isize) -> isize;
    pub fn GetWindow(hwnd: HWND, cmd: u32) -> HWND;
    pub fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    pub fn RegisterClassW(class: *const WNDCLASSW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: HWND,
        menu: HANDLE,
        instance: HMODULE,
        param: *const c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SendMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn LoadCursorW(instance: HMODULE, name: *const u16) -> HANDLE;
    pub fn BeginPaint(hwnd: HWND, paint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hwnd: HWND, paint: *const PAINTSTRUCT) -> BOOL;
    pub fn SetCapture(hwnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn TrackMouseEvent(track: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn GetWindowLongW(hwnd: HWND, index: i32) -> i32;
    pub fn GetParent(hwnd: HWND) -> HWND;
    pub fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    pub fn AdjustWindowRect(rect: *mut RECT, style: u32, menu: BOOL) -> BOOL;
    pub fn ClientToScreen(hwnd: HWND, point: *mut POINT) -> BOOL;
    pub fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> BOOL;
    pub fn ShowWindow(hwnd: HWND, show: i32) -> BOOL;
    pub fn DestroyWindow(hwnd: HWND) -> BOOL;
    pub fn SetWindowRgn(hwnd: HWND, region: HGDIOBJ, redraw: BOOL) -> i32;
    pub fn PostMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> BOOL;
    pub fn SetCursor(cursor: HANDLE) -> HANDLE;
    pub fn GetMessageW(msg: *mut MSG, hwnd: HWND, first: u32, last: u32) -> BOOL;
    pub fn DispatchMessageW(msg: *const MSG) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SetTimer(hwnd: HWND, id: usize, time: u32, proc: *const c_void) -> usize;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetCursorPos(point: *mut POINT) -> BOOL;
    pub fn IsWindowVisible(hwnd: HWND) -> BOOL;
    pub fn MonitorFromPoint(point: POINT, flags: u32) -> HANDLE;
    pub fn GetMonitorInfoW(monitor: HANDLE, info: *mut MONITORINFO) -> BOOL;
    pub fn SetWindowLongW(hwnd: HWND, index: i32, value: i32) -> i32;
    pub fn CallWindowProcW(proc: usize, hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn GetScrollPos(hwnd: HWND, bar: i32) -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn GetCapture() -> HWND;
    pub fn SetFocus(hwnd: HWND) -> HWND;
    pub fn MessageBeep(kind: u32) -> BOOL;
    pub fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegGetValueW(key: usize, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
}

#[repr(C)]
pub struct OPENFILENAMEW {
    pub size: u32,
    pub owner: HWND,
    pub instance: HMODULE,
    pub filter: *const u16,
    pub custom_filter: *mut u16,
    pub custom_filter_size: u32,
    pub filter_index: u32,
    pub file: *mut u16,
    pub file_size: u32,
    pub file_title: *mut u16,
    pub file_title_size: u32,
    pub initial_dir: *const u16,
    pub title: *const u16,
    pub flags: u32,
    pub file_offset: u16,
    pub file_extension: u16,
    pub default_extension: *const u16,
    pub custom_data: isize,
    pub hook: *const c_void,
    pub template: *const u16,
    pub reserved: *const c_void,
    pub reserved_size: u32,
    pub flags_ex: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    pub fn GetOpenFileNameW(info: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "comctl32")]
extern "system" {
    pub fn InitCommonControlsEx(init: *const INITCOMMONCONTROLSEX) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn GetObjectW(obj: HGDIOBJ, size: i32, out: *mut c_void) -> i32;
    pub fn GdiFlush() -> BOOL;
    pub fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> HGDIOBJ;
    pub fn SetBkMode(dc: HDC, mode: i32) -> i32;
    pub fn SetTextColor(dc: HDC, color: u32) -> u32;
    pub fn TextOutW(dc: HDC, x: i32, y: i32, text: *const u16, len: i32) -> BOOL;
    /// `size` is a SIZE, laid out like a POINT.
    pub fn GetTextExtentPoint32W(dc: HDC, text: *const u16, len: i32, size: *mut POINT) -> BOOL;
    pub fn CreateCompatibleDC(dc: HDC) -> HDC;
    pub fn CreateCompatibleBitmap(dc: HDC, width: i32, height: i32) -> HGDIOBJ;
    pub fn BitBlt(dc: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, op: u32) -> BOOL;
    pub fn SaveDC(dc: HDC) -> i32;
    pub fn RestoreDC(dc: HDC, saved: i32) -> BOOL;
    pub fn DeleteDC(dc: HDC) -> BOOL;
    pub fn SelectObject(dc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(obj: HGDIOBJ) -> BOOL;
    pub fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> HGDIOBJ;
    pub fn CombineRgn(to: HGDIOBJ, a: HGDIOBJ, b: HGDIOBJ, mode: i32) -> i32;
    pub fn CreateDIBSection(dc: HDC, info: *const BITMAPINFOHEADER, usage: u32, bits: *mut *mut c_void, section: HANDLE, offset: u32) -> HGDIOBJ;
    /// `blend` is a BLENDFUNCTION, four bytes passed by value.
    pub fn GdiAlphaBlend(dc: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, blend: u32) -> BOOL;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// True while `key` is held down.
pub unsafe fn key_down(key: usize) -> bool {
    GetKeyState(key as i32) < 0
}

pub unsafe fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    from_wide(&buf)
}
