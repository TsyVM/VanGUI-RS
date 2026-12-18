//! The subset of the Win32 API the Windows backends use (windows.h, winuser.h,
//! wingdi.h, mmsystem.h). Bound with `raw-dylib`, so no import library is
//! needed to build.

use core::ffi::{c_char, c_int, c_void};

pub type BOOL = i32;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type UINT = u32;
pub type LONG = i32;
pub type ULONG = u32;
pub type SHORT = i16;
pub type WCHAR = u16;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HDC = *mut c_void;
pub type HGLRC = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HMENU = *mut c_void;
pub type HMONITOR = *mut c_void;
pub type HGLOBAL = *mut c_void;
pub type HWAVEOUT = *mut c_void;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type ATOM = u16;
pub type MMRESULT = u32;
pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;
pub type MONITORENUMPROC = Option<unsafe extern "system" fn(HMONITOR, HDC, *mut RECT, LPARAM) -> BOOL>;

pub const TRUE: BOOL = 1;
pub const FALSE: BOOL = 0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: c_int,
    pub cbWndExtra: c_int,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: LPCWSTR,
    pub lpszClassName: LPCWSTR,
    pub hIconSm: HICON,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CREATESTRUCTW {
    pub lpCreateParams: *mut c_void,
    pub hInstance: HINSTANCE,
    pub hMenu: HMENU,
    pub hwndParent: HWND,
    pub cy: c_int,
    pub cx: c_int,
    pub y: c_int,
    pub x: c_int,
    pub style: LONG,
    pub lpszName: LPCWSTR,
    pub lpszClass: LPCWSTR,
    pub dwExStyle: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: DWORD,
    pub dwFlags: DWORD,
    pub hwndTrack: HWND,
    pub dwHoverTime: DWORD,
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
#[derive(Clone, Copy, Default)]
pub struct PIXELFORMATDESCRIPTOR {
    pub nSize: WORD,
    pub nVersion: WORD,
    pub dwFlags: DWORD,
    pub iPixelType: BYTE,
    pub cColorBits: BYTE,
    pub cRedBits: BYTE,
    pub cRedShift: BYTE,
    pub cGreenBits: BYTE,
    pub cGreenShift: BYTE,
    pub cBlueBits: BYTE,
    pub cBlueShift: BYTE,
    pub cAlphaBits: BYTE,
    pub cAlphaShift: BYTE,
    pub cAccumBits: BYTE,
    pub cAccumRedBits: BYTE,
    pub cAccumGreenBits: BYTE,
    pub cAccumBlueBits: BYTE,
    pub cAccumAlphaBits: BYTE,
    pub cDepthBits: BYTE,
    pub cStencilBits: BYTE,
    pub cAuxBuffers: BYTE,
    pub iLayerType: BYTE,
    pub bReserved: BYTE,
    pub dwLayerMask: DWORD,
    pub dwVisibleMask: DWORD,
    pub dwDamageMask: DWORD,
}

/// Byte-packed in the SDK (`pshpack1.h` around the wave structures).
#[repr(C, packed(1))]
#[derive(Clone, Copy, Default)]
pub struct WAVEFORMATEX {
    pub wFormatTag: WORD,
    pub nChannels: WORD,
    pub nSamplesPerSec: DWORD,
    pub nAvgBytesPerSec: DWORD,
    pub nBlockAlign: WORD,
    pub wBitsPerSample: WORD,
    pub cbSize: WORD,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WAVEHDR {
    pub lpData: *mut c_char,
    pub dwBufferLength: DWORD,
    pub dwBytesRecorded: DWORD,
    pub dwUser: usize,
    pub dwFlags: DWORD,
    pub dwLoops: DWORD,
    pub lpNext: *mut WAVEHDR,
    pub reserved: usize,
}

impl Default for WAVEHDR {
    fn default() -> Self {
        WAVEHDR { lpData: core::ptr::null_mut(), dwBufferLength: 0, dwBytesRecorded: 0, dwUser: 0, dwFlags: 0, dwLoops: 0,
                  lpNext: core::ptr::null_mut(), reserved: 0 }
    }
}

// ---- Window messages -------------------------------------------------------
pub const WM_NULL: UINT = 0x0000;
pub const WM_CREATE: UINT = 0x0001;
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_MOVE: UINT = 0x0003;
pub const WM_SIZE: UINT = 0x0005;
pub const WM_SETFOCUS: UINT = 0x0007;
pub const WM_KILLFOCUS: UINT = 0x0008;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_QUIT: UINT = 0x0012;
pub const WM_ERASEBKGND: UINT = 0x0014;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const WM_MOUSEACTIVATE: UINT = 0x0021;
pub const WM_NCCREATE: UINT = 0x0081;
pub const WM_NCHITTEST: UINT = 0x0084;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_KEYUP: UINT = 0x0101;
pub const WM_CHAR: UINT = 0x0102;
pub const WM_SYSKEYDOWN: UINT = 0x0104;
pub const WM_SYSKEYUP: UINT = 0x0105;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const WM_LBUTTONDOWN: UINT = 0x0201;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const WM_RBUTTONDOWN: UINT = 0x0204;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_RBUTTONDBLCLK: UINT = 0x0206;
pub const WM_MBUTTONDOWN: UINT = 0x0207;
pub const WM_MBUTTONUP: UINT = 0x0208;
pub const WM_MBUTTONDBLCLK: UINT = 0x0209;
pub const WM_MOUSEWHEEL: UINT = 0x020A;
pub const WM_XBUTTONDOWN: UINT = 0x020B;
pub const WM_XBUTTONUP: UINT = 0x020C;
pub const WM_XBUTTONDBLCLK: UINT = 0x020D;
pub const WM_MOUSEHWHEEL: UINT = 0x020E;
pub const WM_CAPTURECHANGED: UINT = 0x0215;
pub const WM_DEVICECHANGE: UINT = 0x0219;
pub const WM_MOUSELEAVE: UINT = 0x02A3;
pub const WM_DPICHANGED: UINT = 0x02E0;
pub const WM_DISPLAYCHANGE: UINT = 0x007E;

pub const SIZE_MINIMIZED: WPARAM = 1;
pub const MA_NOACTIVATE: LRESULT = 3;
pub const HTTRANSPARENT: LRESULT = -1;
pub const HTCLIENT: u16 = 1;
pub const WHEEL_DELTA: i16 = 120;
pub const XBUTTON1: u16 = 0x0001;
pub const KF_EXTENDED: u16 = 0x0100;
pub const MAPVK_VSC_TO_VK_EX: UINT = 3;

// ---- Window styles ---------------------------------------------------------
pub const WS_OVERLAPPED: DWORD = 0x0000_0000;
pub const WS_POPUP: DWORD = 0x8000_0000;
pub const WS_CAPTION: DWORD = 0x00C0_0000;
pub const WS_SYSMENU: DWORD = 0x0008_0000;
pub const WS_THICKFRAME: DWORD = 0x0004_0000;
pub const WS_MINIMIZEBOX: DWORD = 0x0002_0000;
pub const WS_MAXIMIZEBOX: DWORD = 0x0001_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;
pub const WS_OVERLAPPEDWINDOW: DWORD = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_EX_APPWINDOW: DWORD = 0x0004_0000;
pub const WS_EX_LAYERED: DWORD = 0x0008_0000;
pub const CS_VREDRAW: UINT = 0x0001;
pub const CS_HREDRAW: UINT = 0x0002;
pub const CS_DBLCLKS: UINT = 0x0008;
pub const CS_OWNDC: UINT = 0x0020;
pub const CW_USEDEFAULT: c_int = 0x8000_0000u32 as c_int;
pub const GWLP_USERDATA: c_int = -21;
pub const GWL_STYLE: c_int = -16;
pub const GWL_EXSTYLE: c_int = -20;
pub const SW_HIDE: c_int = 0;
pub const SW_SHOW: c_int = 5;
pub const SW_SHOWNA: c_int = 8;
pub const SWP_NOSIZE: UINT = 0x0001;
pub const SWP_NOMOVE: UINT = 0x0002;
pub const SWP_NOZORDER: UINT = 0x0004;
pub const SWP_NOACTIVATE: UINT = 0x0010;
pub const SWP_FRAMECHANGED: UINT = 0x0020;
pub const SWP_SHOWWINDOW: UINT = 0x0040;
pub const HWND_TOPMOST: HWND = -1isize as HWND;
pub const HWND_NOTOPMOST: HWND = -2isize as HWND;
pub const LWA_ALPHA: DWORD = 0x0000_0002;
pub const PM_REMOVE: UINT = 0x0001;
pub const TME_LEAVE: DWORD = 0x0000_0002;
pub const MONITORINFOF_PRIMARY: DWORD = 0x0000_0001;
pub const ERROR_SUCCESS: DWORD = 0;
pub const ERROR_CLASS_ALREADY_EXISTS: DWORD = 1410;
pub const CF_UNICODETEXT: UINT = 13;
pub const GMEM_MOVEABLE: UINT = 0x0002;
pub const CP_UTF8: UINT = 65001;
pub const MB_OK: UINT = 0x0000_0000;
pub const MB_ICONERROR: UINT = 0x0000_0010;
pub const INFINITE: DWORD = 0xFFFF_FFFF;
pub const WAIT_OBJECT_0: DWORD = 0;

// ---- Cursors (MAKEINTRESOURCE ids) -----------------------------------------
pub const IDC_ARROW: LPCWSTR = 32512 as LPCWSTR;
pub const IDC_IBEAM: LPCWSTR = 32513 as LPCWSTR;
pub const IDC_WAIT: LPCWSTR = 32514 as LPCWSTR;
pub const IDC_SIZENWSE: LPCWSTR = 32642 as LPCWSTR;
pub const IDC_SIZENESW: LPCWSTR = 32643 as LPCWSTR;
pub const IDC_SIZEWE: LPCWSTR = 32644 as LPCWSTR;
pub const IDC_SIZENS: LPCWSTR = 32645 as LPCWSTR;
pub const IDC_SIZEALL: LPCWSTR = 32646 as LPCWSTR;
pub const IDC_NO: LPCWSTR = 32648 as LPCWSTR;
pub const IDC_HAND: LPCWSTR = 32649 as LPCWSTR;
pub const IDC_APPSTARTING: LPCWSTR = 32650 as LPCWSTR;

// ---- Virtual keys ----------------------------------------------------------
pub const VK_BACK: i32 = 0x08;
pub const VK_TAB: i32 = 0x09;
pub const VK_RETURN: i32 = 0x0D;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
pub const VK_PAUSE: i32 = 0x13;
pub const VK_CAPITAL: i32 = 0x14;
pub const VK_ESCAPE: i32 = 0x1B;
pub const VK_SPACE: i32 = 0x20;
pub const VK_PRIOR: i32 = 0x21;
pub const VK_NEXT: i32 = 0x22;
pub const VK_END: i32 = 0x23;
pub const VK_HOME: i32 = 0x24;
pub const VK_LEFT: i32 = 0x25;
pub const VK_UP: i32 = 0x26;
pub const VK_RIGHT: i32 = 0x27;
pub const VK_DOWN: i32 = 0x28;
pub const VK_SNAPSHOT: i32 = 0x2C;
pub const VK_INSERT: i32 = 0x2D;
pub const VK_DELETE: i32 = 0x2E;
pub const VK_LWIN: i32 = 0x5B;
pub const VK_RWIN: i32 = 0x5C;
pub const VK_APPS: i32 = 0x5D;
pub const VK_NUMPAD0: i32 = 0x60;
pub const VK_NUMPAD9: i32 = 0x69;
pub const VK_MULTIPLY: i32 = 0x6A;
pub const VK_ADD: i32 = 0x6B;
pub const VK_SUBTRACT: i32 = 0x6D;
pub const VK_DECIMAL: i32 = 0x6E;
pub const VK_DIVIDE: i32 = 0x6F;
pub const VK_F1: i32 = 0x70;
pub const VK_F12: i32 = 0x7B;
pub const VK_F13: i32 = 0x7C;
pub const VK_F24: i32 = 0x87;
pub const VK_NUMLOCK: i32 = 0x90;
pub const VK_SCROLL: i32 = 0x91;
pub const VK_LSHIFT: i32 = 0xA0;
pub const VK_RSHIFT: i32 = 0xA1;
pub const VK_LCONTROL: i32 = 0xA2;
pub const VK_RCONTROL: i32 = 0xA3;
pub const VK_LMENU: i32 = 0xA4;
pub const VK_RMENU: i32 = 0xA5;
pub const VK_BROWSER_BACK: i32 = 0xA6;
pub const VK_BROWSER_FORWARD: i32 = 0xA7;
pub const VK_OEM_1: i32 = 0xBA;
pub const VK_OEM_PLUS: i32 = 0xBB;
pub const VK_OEM_COMMA: i32 = 0xBC;
pub const VK_OEM_MINUS: i32 = 0xBD;
pub const VK_OEM_PERIOD: i32 = 0xBE;
pub const VK_OEM_2: i32 = 0xBF;
pub const VK_OEM_3: i32 = 0xC0;
pub const VK_OEM_4: i32 = 0xDB;
pub const VK_OEM_5: i32 = 0xDC;
pub const VK_OEM_6: i32 = 0xDD;
pub const VK_OEM_7: i32 = 0xDE;
pub const VK_OEM_102: i32 = 0xE2;

// ---- GDI / WGL -------------------------------------------------------------
pub const PFD_DRAW_TO_WINDOW: DWORD = 0x0000_0004;
pub const PFD_SUPPORT_OPENGL: DWORD = 0x0000_0020;
pub const PFD_DOUBLEBUFFER: DWORD = 0x0000_0001;
pub const PFD_TYPE_RGBA: BYTE = 0;
pub const PFD_MAIN_PLANE: BYTE = 0;

// ---- waveOut ---------------------------------------------------------------
pub const WAVE_FORMAT_PCM: WORD = 1;
pub const WAVE_MAPPER: UINT = 0xFFFF_FFFF;
pub const CALLBACK_EVENT: DWORD = 0x0005_0000;
pub const MMSYSERR_NOERROR: MMRESULT = 0;
pub const WHDR_DONE: DWORD = 0x0000_0001;
pub const WHDR_PREPARED: DWORD = 0x0000_0002;

#[link(name = "kernel32", kind = "raw-dylib")]
extern "system" {
    pub fn GetModuleHandleW(name: LPCWSTR) -> HMODULE;
    pub fn LoadLibraryW(name: LPCWSTR) -> HMODULE;
    pub fn GetProcAddress(module: HMODULE, name: *const c_char) -> *mut c_void;
    pub fn FreeLibrary(module: HMODULE) -> BOOL;
    pub fn GetLastError() -> DWORD;
    pub fn QueryPerformanceCounter(count: *mut i64) -> BOOL;
    pub fn QueryPerformanceFrequency(freq: *mut i64) -> BOOL;
    pub fn GlobalAlloc(flags: UINT, bytes: usize) -> HGLOBAL;
    pub fn GlobalLock(mem: HGLOBAL) -> *mut c_void;
    pub fn GlobalUnlock(mem: HGLOBAL) -> BOOL;
    pub fn GlobalFree(mem: HGLOBAL) -> HGLOBAL;
    pub fn MultiByteToWideChar(cp: UINT, flags: DWORD, src: *const c_char, src_len: c_int, dst: LPWSTR, dst_len: c_int) -> c_int;
    pub fn WideCharToMultiByte(cp: UINT, flags: DWORD, src: LPCWSTR, src_len: c_int, dst: *mut c_char, dst_len: c_int,
                               default_char: *const c_char, used_default: *mut BOOL) -> c_int;
    pub fn CreateEventW(attrs: *mut c_void, manual_reset: BOOL, initial: BOOL, name: LPCWSTR) -> HANDLE;
    pub fn SetEvent(event: HANDLE) -> BOOL;
    pub fn CloseHandle(h: HANDLE) -> BOOL;
    pub fn WaitForSingleObject(h: HANDLE, ms: DWORD) -> DWORD;
    pub fn Sleep(ms: DWORD);
}

#[link(name = "user32", kind = "raw-dylib")]
extern "system" {
    pub fn RegisterClassExW(wc: *const WNDCLASSEXW) -> ATOM;
    pub fn UnregisterClassW(class: LPCWSTR, inst: HINSTANCE) -> BOOL;
    pub fn CreateWindowExW(ex_style: DWORD, class: LPCWSTR, name: LPCWSTR, style: DWORD, x: c_int, y: c_int, w: c_int, h: c_int,
                           parent: HWND, menu: HMENU, inst: HINSTANCE, param: *mut c_void) -> HWND;
    pub fn DestroyWindow(hwnd: HWND) -> BOOL;
    pub fn DefWindowProcW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    pub fn ShowWindow(hwnd: HWND, cmd: c_int) -> BOOL;
    pub fn UpdateWindow(hwnd: HWND) -> BOOL;
    pub fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT, remove: UINT) -> BOOL;
    pub fn TranslateMessage(msg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    pub fn PostQuitMessage(code: c_int);
    pub fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    pub fn AdjustWindowRectEx(rect: *mut RECT, style: DWORD, menu: BOOL, ex_style: DWORD) -> BOOL;
    pub fn SetWindowPos(hwnd: HWND, after: HWND, x: c_int, y: c_int, cx: c_int, cy: c_int, flags: UINT) -> BOOL;
    pub fn SetWindowTextW(hwnd: HWND, text: LPCWSTR) -> BOOL;
    pub fn LoadCursorW(inst: HINSTANCE, name: LPCWSTR) -> HCURSOR;
    pub fn SetCursor(cursor: HCURSOR) -> HCURSOR;
    pub fn GetCursorPos(pt: *mut POINT) -> BOOL;
    pub fn SetCursorPos(x: c_int, y: c_int) -> BOOL;
    pub fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> BOOL;
    pub fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> BOOL;
    pub fn WindowFromPoint(pt: POINT) -> HWND;
    pub fn SetCapture(hwnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn GetCapture() -> HWND;
    pub fn TrackMouseEvent(tme: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn GetKeyState(vk: c_int) -> SHORT;
    pub fn MapVirtualKeyW(code: UINT, map_type: UINT) -> UINT;
    pub fn OpenClipboard(hwnd: HWND) -> BOOL;
    pub fn CloseClipboard() -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn GetClipboardData(format: UINT) -> HANDLE;
    pub fn SetClipboardData(format: UINT, mem: HANDLE) -> HANDLE;
    pub fn SetWindowLongPtrW(hwnd: HWND, index: c_int, value: isize) -> isize;
    pub fn GetWindowLongPtrW(hwnd: HWND, index: c_int) -> isize;
    pub fn SetWindowLongW(hwnd: HWND, index: c_int, value: LONG) -> LONG;
    pub fn GetDC(hwnd: HWND) -> HDC;
    pub fn ReleaseDC(hwnd: HWND, dc: HDC) -> c_int;
    pub fn BringWindowToTop(hwnd: HWND) -> BOOL;
    pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    pub fn SetFocus(hwnd: HWND) -> HWND;
    pub fn GetForegroundWindow() -> HWND;
    pub fn IsIconic(hwnd: HWND) -> BOOL;
    pub fn IsWindow(hwnd: HWND) -> BOOL;
    pub fn SetLayeredWindowAttributes(hwnd: HWND, key: DWORD, alpha: BYTE, flags: DWORD) -> BOOL;
    pub fn EnumDisplayMonitors(dc: HDC, clip: *const RECT, proc_: MONITORENUMPROC, data: LPARAM) -> BOOL;
    pub fn GetMonitorInfoW(mon: HMONITOR, info: *mut MONITORINFO) -> BOOL;
    pub fn MessageBoxW(hwnd: HWND, text: LPCWSTR, caption: LPCWSTR, kind: UINT) -> c_int;
}

#[link(name = "gdi32", kind = "raw-dylib")]
extern "system" {
    pub fn ChoosePixelFormat(dc: HDC, pfd: *const PIXELFORMATDESCRIPTOR) -> c_int;
    pub fn SetPixelFormat(dc: HDC, format: c_int, pfd: *const PIXELFORMATDESCRIPTOR) -> BOOL;
    pub fn GetPixelFormat(dc: HDC) -> c_int;
    pub fn DescribePixelFormat(dc: HDC, format: c_int, bytes: UINT, pfd: *mut PIXELFORMATDESCRIPTOR) -> c_int;
    pub fn SwapBuffers(dc: HDC) -> BOOL;
}

#[link(name = "winmm", kind = "raw-dylib")]
extern "system" {
    pub fn waveOutOpen(out: *mut HWAVEOUT, device: UINT, fmt: *const WAVEFORMATEX, callback: usize, instance: usize, flags: DWORD)
        -> MMRESULT;
    pub fn waveOutPrepareHeader(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT;
    pub fn waveOutUnprepareHeader(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT;
    pub fn waveOutWrite(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT;
    pub fn waveOutReset(out: HWAVEOUT) -> MMRESULT;
    pub fn waveOutClose(out: HWAVEOUT) -> MMRESULT;
}

#[link(name = "opengl32", kind = "raw-dylib")]
extern "system" {
    pub fn wglCreateContext(dc: HDC) -> HGLRC;
    pub fn wglDeleteContext(rc: HGLRC) -> BOOL;
    pub fn wglMakeCurrent(dc: HDC, rc: HGLRC) -> BOOL;
    pub fn wglGetCurrentContext() -> HGLRC;
    pub fn wglGetCurrentDC() -> HDC;
    pub fn wglGetProcAddress(name: *const c_char) -> *mut c_void;
}

// ---- windowsx.h / winuser.h macros -----------------------------------------
#[inline]
pub fn loword(v: usize) -> u16 { (v & 0xFFFF) as u16 }
#[inline]
pub fn hiword(v: usize) -> u16 { ((v >> 16) & 0xFFFF) as u16 }
#[inline]
pub fn get_x_lparam(lp: LPARAM) -> i32 { (lp as u32 & 0xFFFF) as u16 as i16 as i32 }
#[inline]
pub fn get_y_lparam(lp: LPARAM) -> i32 { ((lp as u32 >> 16) & 0xFFFF) as u16 as i16 as i32 }
#[inline]
pub fn get_wheel_delta_wparam(wp: WPARAM) -> i16 { hiword(wp) as i16 }
#[inline]
pub fn get_xbutton_wparam(wp: WPARAM) -> u16 { hiword(wp) }

/// The module handle of the executable.
pub fn instance() -> HINSTANCE {
    // SAFETY: GetModuleHandleW(NULL) is always valid.
    unsafe { GetModuleHandleW(core::ptr::null()) }
}

/// UTF-8 → UTF-16 with a terminating NUL.
pub fn to_wide(s: &str) -> Vec<u16> { super::wide(s) }

/// UTF-16 (NUL-terminated or not) → UTF-8 (lossy).
pub fn from_wide(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}
