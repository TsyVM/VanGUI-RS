//! Win32 platform backend (port of `backends/win32/vg_platform_win32.vg`).
//!
//! Creates and manages a Win32 window, translates window messages into
//! [`Event`]s, polls XInput controllers and provides display, DPI, clipboard
//! and cursor services. Implements [`vangui::platform::Platform`].
//!
//! Input coverage: every key (letters, digits, punctuation, keypad, F1-F24,
//! navigation, lock keys, left/right modifiers, Windows and Menu keys), UTF-16
//! text with surrogate pairs, five mouse buttons with capture, both wheels,
//! mouse-leave, focus, DPI changes, and XInput controllers (buttons, sticks,
//! triggers, hot-plug, rumble). XInput is loaded at run time, so machines
//! without it simply report no controller.
//!
//! ```ignore
//! let mut platform = PlatformWin32::new();
//! platform.init();
//! while !platform.should_close() {
//!     platform.new_frame();
//!     let events = platform.poll_events().to_vec();
//!     platform.sync_context(&mut ctx);       // flags, OS cursor moves, rumble, viewport requests
//!     ctx.set_display_size(platform.display_size());
//!     ctx.feed_events(&events);
//!     ctx.new_frame();  /* ui */  ctx.render();
//!     platform.set_cursor(ctx.mouse_cursor());
//! }
//! ```
//!
//! C++ → Rust: what the C++ backend read through the current context (backend
//! flags, `want_set_mouse_pos`, the rumble request, viewport OS requests,
//! `NoMouseCursorChange`) is applied by [`PlatformWin32::sync_context`], called
//! once a frame with the context. The multi-viewport callbacks capture the
//! backend's shared window state (`Rc`), so they outlive a moved platform.
//!
//! Fix over C++: input can arrive between two frames (in `attach()` mode the
//! host's window procedure forwards messages to `feed_message()` whenever its
//! own message loop runs), and the C++ `new_frame()` cleared the queue, so
//! everything gathered before it was lost (an overlay rendered after the host's
//! message loop saw no input). Here `new_frame()` keeps the events and
//! `poll_events()` hands over everything gathered since the previous
//! `poll_events()` (at most `MAX_PENDING_EVENTS` wait), so both call orders
//! work.

pub mod audio;
pub mod media;
pub use media::MediaFoundationVideo;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use core::ffi::c_void;

use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, EventType, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton, MouseCursor, INVALID_POS};
use vangui::core::viewport::{PlatformMonitor, Viewport, ViewportFlags};
use vangui::platform::Platform;
use vangui::{Context, Vec2};

use crate::backends::sys::win32::*;
use crate::backends::sys::{wide, Library};

const CLASS_NAME: &str = "VanGUI_Window";
const VIEWPORT_CLASS_NAME: &str = "VanGUI_Viewport";
const CURSOR_COUNT: usize = 12;

// ---------------------------------------------------------------------------
// XInput, declared locally so no XInput header / import library is needed
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputGamepad {
    buttons: WORD,
    left_trigger: BYTE,
    right_trigger: BYTE,
    thumb_lx: SHORT,
    thumb_ly: SHORT,
    thumb_rx: SHORT,
    thumb_ry: SHORT,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet_number: DWORD,
    gamepad: XInputGamepad,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputVibration {
    left_motor_speed: WORD,
    right_motor_speed: WORD,
}

type PfnXInputGetState = unsafe extern "system" fn(DWORD, *mut XInputState) -> DWORD;
type PfnXInputSetState = unsafe extern "system" fn(DWORD, *mut XInputVibration) -> DWORD;

const XI_DPAD_UP: WORD = 0x0001;
const XI_DPAD_DOWN: WORD = 0x0002;
const XI_DPAD_LEFT: WORD = 0x0004;
const XI_DPAD_RIGHT: WORD = 0x0008;
const XI_START: WORD = 0x0010;
const XI_BACK: WORD = 0x0020;
const XI_LEFT_THUMB: WORD = 0x0040;
const XI_RIGHT_THUMB: WORD = 0x0080;
const XI_LEFT_SHOULDER: WORD = 0x0100;
const XI_RIGHT_SHOULDER: WORD = 0x0200;
const XI_A: WORD = 0x1000;
const XI_B: WORD = 0x2000;
const XI_X: WORD = 0x4000;
const XI_Y: WORD = 0x8000;
const XI_MAX_CONTROLLERS: DWORD = 4;

struct XInput {
    _dll: Library,
    get: PfnXInputGetState,
    set: Option<PfnXInputSetState>,
}

// ---------------------------------------------------------------------------
// State shared with the window procedures and the viewport callbacks
// ---------------------------------------------------------------------------

/// Per secondary (viewport) OS window.
#[derive(Clone, Copy)]
struct VpWin {
    flags: ViewportFlags,
    style: DWORD,
    ex_style: DWORD,
    /// OpenGL viewports only.
    dc: HDC,
    req_close: bool,
    req_move: bool,
    req_resize: bool,
}

#[derive(Clone, Copy)]
struct GlShared {
    make_current: Option<unsafe extern "system" fn(HDC, HGLRC) -> BOOL>,
    main_rc: HGLRC,
    main_dc: HDC,
}

struct Shared {
    main_hwnd: Cell<HWND>,
    events: RefCell<Vec<Event>>,
    should_close: Cell<bool>,
    buttons_down: Cell<i32>,
    high_surrogate: Cell<u16>,
    mouse_tracked: Cell<bool>,
    /// Which modifier keys were reported down (for the stuck-key fix).
    mod_down: Cell<[bool; 8]>,
    current_cursor: Cell<MouseCursor>,
    cursors: Cell<[usize; CURSOR_COUNT]>,
    /// Mirror of `!ConfigFlags::NO_MOUSE_CURSOR_CHANGE` (updated by sync_context).
    may_change_cursor: Cell<bool>,
    /// WM_DEVICECHANGE: re-probe XInput slots soon.
    pad_reprobe: Cell<bool>,
    /// WM_DISPLAYCHANGE / WM_MOVE of the main window: refresh the monitor list.
    monitors_dirty: Cell<bool>,
    viewports: RefCell<HashMap<isize, VpWin>>,
    viewports_installed: Cell<bool>,
    gl: Cell<GlShared>,
}

impl Shared {
    fn new() -> Shared {
        Shared {
            main_hwnd: Cell::new(core::ptr::null_mut()),
            events: RefCell::new(Vec::new()),
            should_close: Cell::new(false),
            buttons_down: Cell::new(0),
            high_surrogate: Cell::new(0),
            mouse_tracked: Cell::new(false),
            mod_down: Cell::new([false; 8]),
            current_cursor: Cell::new(MouseCursor::Arrow),
            cursors: Cell::new([0; CURSOR_COUNT]),
            may_change_cursor: Cell::new(true),
            pad_reprobe: Cell::new(false),
            monitors_dirty: Cell::new(true),
            viewports: RefCell::new(HashMap::new()),
            viewports_installed: Cell::new(false),
            gl: Cell::new(GlShared { make_current: None, main_rc: core::ptr::null_mut(), main_dc: core::ptr::null_mut() }),
        }
    }

    fn push(&self, e: Event) {
        let mut ev = self.events.borrow_mut();
        if ev.len() < crate::backends::MAX_PENDING_EVENTS {
            ev.push(e);
        }
    }

    fn apply_cursor(&self, cursor: MouseCursor) {
        if !self.may_change_cursor.get() {
            return;
        }
        self.current_cursor.set(cursor);
        // SAFETY: SetCursor accepts null and any loaded cursor handle.
        unsafe {
            if cursor == MouseCursor::None {
                SetCursor(core::ptr::null_mut());
                return;
            }
            let c = self.cursors.get();
            let idx = cursor as usize;
            let h = if idx < CURSOR_COUNT && c[idx] != 0 { c[idx] } else { c[MouseCursor::Arrow as usize] };
            SetCursor(h as HCURSOR);
        }
    }

    /// Client coordinates of `hwnd` → main-viewport coordinates.
    fn to_main(&self, hwnd: HWND, x: &mut i32, y: &mut i32) {
        let main = self.main_hwnd.get();
        if hwnd == main || main.is_null() {
            return;
        }
        let mut p = POINT { x: *x, y: *y };
        // SAFETY: both are live windows of this process.
        unsafe {
            ClientToScreen(hwnd, &mut p);
            ScreenToClient(main, &mut p);
        }
        *x = p.x;
        *y = p.y;
    }

    fn main_origin(&self) -> POINT {
        let mut o = POINT::default();
        let main = self.main_hwnd.get();
        if !main.is_null() {
            // SAFETY: live window.
            unsafe { ClientToScreen(main, &mut o) };
        }
        o
    }

    fn push_mouse_pos(&self, hwnd: HWND, lparam: LPARAM) {
        let (mut x, mut y) = (get_x_lparam(lparam), get_y_lparam(lparam));
        self.to_main(hwnd, &mut x, &mut y); // secondary viewports report in main-window coordinates
        self.push(Event::make_mouse_move(x as f32, y as f32));
    }

    fn push_key(&self, key: Key, down: bool) {
        if key == Key::None {
            return;
        }
        self.push(Event::make_key(key, down, current_mods()));
        if let Some(slot) = modifier_slot(key) {
            let mut m = self.mod_down.get();
            m[slot] = down;
            self.mod_down.set(m);
        }
    }

    /// Windows does not always send a key-up for a modifier (both shifts held,
    /// Win+key shortcuts handled by the shell): re-sync with the real state.
    fn fix_stuck_modifiers(&self) {
        const KEYS: [Key; 8] = [Key::LeftShift, Key::RightShift, Key::LeftControl, Key::RightControl, Key::LeftAlt, Key::RightAlt,
                                Key::LeftSuper, Key::RightSuper];
        const VKS: [i32; 8] = [VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN];
        for i in 0..8 {
            // SAFETY: GetKeyState has no preconditions.
            if self.mod_down.get()[i] && (unsafe { GetKeyState(VKS[i]) } as u16 & 0x8000) == 0 {
                self.push_key(KEYS[i], false);
            }
        }
    }

    fn wnd_proc(&self, hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let main = self.main_hwnd.get();
        // Secondary viewport windows: OS-side move/resize/close become requests
        // the core reads in new_frame(); input is shared with the main window.
        if hwnd != main {
            let key = hwnd as isize;
            let flags = self.viewports.borrow().get(&key).map(|v| v.flags);
            match msg {
                WM_CLOSE => {
                    if let Some(v) = self.viewports.borrow_mut().get_mut(&key) {
                        v.req_close = true;
                    }
                    return 0;
                }
                WM_MOVE => {
                    if let Some(v) = self.viewports.borrow_mut().get_mut(&key) {
                        v.req_move = true;
                    }
                    return 0;
                }
                WM_SIZE => {
                    if wparam != SIZE_MINIMIZED {
                        if let Some(v) = self.viewports.borrow_mut().get_mut(&key) {
                            v.req_resize = true;
                        }
                    }
                    return 0;
                }
                WM_MOUSEACTIVATE => {
                    if flags.is_some_and(|f| f.has(ViewportFlags::NO_FOCUS_ON_CLICK)) {
                        return MA_NOACTIVATE;
                    }
                }
                WM_NCHITTEST => {
                    // NoInputs: let the mouse reach the window below (dragging a window over a dock space).
                    if flags.is_some_and(|f| f.has(ViewportFlags::NO_INPUTS)) {
                        return HTTRANSPARENT;
                    }
                }
                WM_ERASEBKGND => return 1, // the renderer fills it
                _ => {}
            }
        } else if msg == WM_DISPLAYCHANGE || msg == WM_MOVE {
            self.monitors_dirty.set(true);
        }
        // SAFETY (block): plain Win32 calls on windows of this process.
        unsafe {
            match msg {
                WM_CLOSE => {
                    self.should_close.set(true);
                    PostQuitMessage(0);
                    return 0;
                }
                WM_SIZE => {
                    if wparam != SIZE_MINIMIZED {
                        self.push(Event::make_resize(loword(lparam as usize) as f32, hiword(lparam as usize) as f32));
                    }
                    return 0;
                }
                WM_DPICHANGED => {
                    // Move/resize to the rectangle Windows suggests for the new monitor.
                    let suggested = lparam as *const RECT;
                    if !suggested.is_null() {
                        let r = *suggested;
                        SetWindowPos(hwnd, core::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top,
                                     SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                    return 0;
                }
                WM_MOUSEMOVE => {
                    if !self.mouse_tracked.get() {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as DWORD,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        self.mouse_tracked.set(TrackMouseEvent(&mut tme) != FALSE);
                    }
                    self.push_mouse_pos(hwnd, lparam);
                    return 0;
                }
                WM_MOUSELEAVE => {
                    self.mouse_tracked.set(false);
                    // Moving between the main window and a viewport window is not "leaving".
                    let mut cp = POINT::default();
                    GetCursorPos(&mut cp);
                    let under = WindowFromPoint(cp);
                    let ours = !under.is_null() && std::ptr::eq(GetWindowLongPtrW(under, GWLP_USERDATA) as *const Shared, self);
                    if self.buttons_down.get() == 0 && !ours {
                        // while captured (dragging) keep the last position
                        self.push(Event::make_mouse_move(INVALID_POS, INVALID_POS));
                    }
                    return 0;
                }
                WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN
                | WM_MBUTTONUP | WM_MBUTTONDBLCLK | WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => {
                    let down = msg != WM_LBUTTONUP && msg != WM_RBUTTONUP && msg != WM_MBUTTONUP && msg != WM_XBUTTONUP;
                    let b = if (WM_RBUTTONDOWN..=WM_RBUTTONDBLCLK).contains(&msg) {
                        MouseButton::Right
                    } else if (WM_MBUTTONDOWN..=WM_MBUTTONDBLCLK).contains(&msg) {
                        MouseButton::Middle
                    } else if (WM_XBUTTONDOWN..=WM_XBUTTONDBLCLK).contains(&msg) {
                        if get_xbutton_wparam(wparam) == XBUTTON1 { MouseButton::X1 } else { MouseButton::X2 }
                    } else {
                        MouseButton::Left
                    };
                    self.push_mouse_pos(hwnd, lparam);
                    self.push(Event::make_mouse_button(b, down));
                    // Keep receiving mouse-up/move while dragging outside the window.
                    let n = if down { self.buttons_down.get() + 1 } else { (self.buttons_down.get() - 1).max(0) };
                    self.buttons_down.set(n);
                    if down && n == 1 && GetCapture().is_null() {
                        SetCapture(hwnd);
                    }
                    if !down && n == 0 && GetCapture() == hwnd {
                        ReleaseCapture();
                    }
                    return if (WM_XBUTTONDOWN..=WM_XBUTTONDBLCLK).contains(&msg) { TRUE as LRESULT } else { 0 };
                }
                WM_CAPTURECHANGED => {
                    self.buttons_down.set(0);
                    return 0;
                }
                WM_MOUSEWHEEL => {
                    self.push(Event::make_mouse_wheel(0.0, get_wheel_delta_wparam(wparam) as f32 / WHEEL_DELTA as f32));
                    return 0;
                }
                WM_MOUSEHWHEEL => {
                    self.push(Event::make_mouse_wheel(-(get_wheel_delta_wparam(wparam) as f32) / WHEEL_DELTA as f32, 0.0));
                    return 0;
                }
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
                    let key = translate_vk(wparam as i32, lparam);
                    if key == Key::PrintScreen && !down {
                        self.push_key(key, true); // Windows only sends the key-up for PrintScreen
                        self.push_key(key, false);
                    } else {
                        self.push_key(key, down);
                    }
                    if msg != WM_SYSKEYDOWN && msg != WM_SYSKEYUP {
                        return 0;
                    }
                    // Alt+F4, Alt+Space reach DefWindowProc
                }
                WM_CHAR => {
                    // WM_CHAR delivers UTF-16: combine surrogate pairs into one code point.
                    let unit = wparam as u32;
                    if (0xD800..=0xDBFF).contains(&unit) {
                        self.high_surrogate.set(unit as u16);
                        return 0;
                    }
                    let mut cp = unit;
                    if (0xDC00..=0xDFFF).contains(&unit) {
                        let hi = self.high_surrogate.get();
                        if hi == 0 {
                            return 0;
                        }
                        cp = 0x10000 + ((hi as u32 - 0xD800) << 10) + (unit - 0xDC00);
                    }
                    self.high_surrogate.set(0);
                    if (cp >= 32 && cp != 127) || cp == '\t' as u32 {
                        self.push(Event::make_char(cp));
                    }
                    return 0;
                }
                WM_SETFOCUS => {
                    self.push(Event::make_focus(true));
                    return 0;
                }
                WM_KILLFOCUS => {
                    self.push(Event::make_focus(false)); // the core releases held keys
                    self.mod_down.set([false; 8]);
                    return 0;
                }
                WM_SETCURSOR => {
                    // Let VanGUI own the cursor inside the client area.
                    if loword(lparam as usize) == HTCLIENT && self.may_change_cursor.get() {
                        self.apply_cursor(self.current_cursor.get());
                        return TRUE as LRESULT;
                    }
                }
                WM_DEVICECHANGE => self.pad_reprobe.set(true), // re-probe XInput slots soon
                _ => {}
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // Viewport windows still open (the context dropped its callbacks without
        // destroy_platform_windows): they point at us, so close them now.
        let wins: Vec<isize> = self.viewports.borrow().keys().copied().collect();
        for h in wins {
            // SAFETY: windows we created; USERDATA cleared first so no message reaches a dead object.
            unsafe {
                SetWindowLongPtrW(h as HWND, GWLP_USERDATA, 0);
                DestroyWindow(h as HWND);
            }
        }
    }
}

unsafe extern "system" fn wnd_proc_thunk(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA holds a `*const Shared` kept alive by its owners for
    // as long as the window exists (cleared before the window is destroyed).
    unsafe {
        let shared: *const Shared = if msg == WM_NCCREATE {
            let cs = lparam as *const CREATESTRUCTW;
            let p = (*cs).lpCreateParams as *const Shared;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, p as isize);
            p
        } else {
            GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared
        };
        if shared.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        (*shared).wnd_proc(hwnd, msg, wparam, lparam)
    }
}

fn modifier_slot(key: Key) -> Option<usize> {
    Some(match key {
        Key::LeftShift => 0,
        Key::RightShift => 1,
        Key::LeftControl => 2,
        Key::RightControl => 3,
        Key::LeftAlt => 4,
        Key::RightAlt => 5,
        Key::LeftSuper => 6,
        Key::RightSuper => 7,
        _ => return None,
    })
}

fn key_offset(base: Key, n: i32) -> Key { Key::from_index(base as usize + n as usize).unwrap_or(Key::None) }

/// Virtual key (+ lparam for the extended bit / scan code) → [`Key`].
pub fn translate_vk(vk: i32, lparam: LPARAM) -> Key {
    let extended = (hiword(lparam as usize) & KF_EXTENDED) != 0;
    if (b'A' as i32..=b'Z' as i32).contains(&vk) {
        return key_offset(Key::A, vk - b'A' as i32);
    }
    if (b'0' as i32..=b'9' as i32).contains(&vk) {
        return key_offset(Key::Num0, vk - b'0' as i32);
    }
    if (VK_NUMPAD0..=VK_NUMPAD9).contains(&vk) {
        return key_offset(Key::Kp0, vk - VK_NUMPAD0);
    }
    if (VK_F1..=VK_F12).contains(&vk) {
        return key_offset(Key::F1, vk - VK_F1);
    }
    if (VK_F13..=VK_F24).contains(&vk) {
        return key_offset(Key::F13, vk - VK_F13);
    }
    match vk {
        VK_BROWSER_BACK => Key::AppBack,
        VK_BROWSER_FORWARD => Key::AppForward,
        VK_OEM_102 => Key::Oem102,
        VK_TAB => Key::Tab,
        VK_LEFT => Key::LeftArrow,
        VK_RIGHT => Key::RightArrow,
        VK_UP => Key::UpArrow,
        VK_DOWN => Key::DownArrow,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_INSERT => Key::Insert,
        VK_DELETE => Key::Delete,
        VK_BACK => Key::Backspace,
        VK_SPACE => Key::Space,
        VK_RETURN => {
            if extended { Key::KpEnter } else { Key::Enter }
        }
        VK_ESCAPE => Key::Escape,
        VK_OEM_7 => Key::Apostrophe,
        VK_OEM_COMMA => Key::Comma,
        VK_OEM_MINUS => Key::Minus,
        VK_OEM_PERIOD => Key::Period,
        VK_OEM_2 => Key::Slash,
        VK_OEM_1 => Key::Semicolon,
        VK_OEM_PLUS => Key::Equal,
        VK_OEM_4 => Key::LeftBracket,
        VK_OEM_5 => Key::Backslash,
        VK_OEM_6 => Key::RightBracket,
        VK_OEM_3 => Key::GraveAccent,
        VK_CAPITAL => Key::CapsLock,
        VK_SCROLL => Key::ScrollLock,
        VK_NUMLOCK => Key::NumLock,
        VK_SNAPSHOT => Key::PrintScreen,
        VK_PAUSE => Key::Pause,
        VK_DECIMAL => Key::KpDecimal,
        VK_DIVIDE => Key::KpDivide,
        VK_MULTIPLY => Key::KpMultiply,
        VK_SUBTRACT => Key::KpSubtract,
        VK_ADD => Key::KpAdd,
        VK_LSHIFT => Key::LeftShift,
        VK_RSHIFT => Key::RightShift,
        VK_SHIFT => {
            // The scan code tells left from right shift.
            let scan = ((lparam as u32) >> 16) & 0xFF;
            // SAFETY: MapVirtualKeyW has no preconditions.
            if unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) } == VK_RSHIFT as u32 { Key::RightShift } else { Key::LeftShift }
        }
        VK_CONTROL => {
            if extended { Key::RightControl } else { Key::LeftControl }
        }
        VK_LCONTROL => Key::LeftControl,
        VK_RCONTROL => Key::RightControl,
        VK_MENU => {
            if extended { Key::RightAlt } else { Key::LeftAlt }
        }
        VK_LMENU => Key::LeftAlt,
        VK_RMENU => Key::RightAlt,
        VK_LWIN => Key::LeftSuper,
        VK_RWIN => Key::RightSuper,
        VK_APPS => Key::Menu,
        _ => Key::None,
    }
}

fn current_mods() -> ModFlags {
    let mut mods = ModFlags::NONE;
    // SAFETY: GetKeyState has no preconditions.
    unsafe {
        if GetKeyState(VK_CONTROL) as u16 & 0x8000 != 0 {
            mods |= ModFlags::CTRL;
        }
        if GetKeyState(VK_SHIFT) as u16 & 0x8000 != 0 {
            mods |= ModFlags::SHIFT;
        }
        if GetKeyState(VK_MENU) as u16 & 0x8000 != 0 {
            mods |= ModFlags::ALT;
        }
        if (GetKeyState(VK_LWIN) | GetKeyState(VK_RWIN)) as u16 & 0x8000 != 0 {
            mods |= ModFlags::SUPER;
        }
    }
    mods
}

fn stick(v: SHORT) -> f32 { (v as f32 / 32767.0).clamp(-1.0, 1.0) }

fn load_cursors() -> [usize; CURSOR_COUNT] {
    let mut c = [0usize; CURSOR_COUNT];
    let set = |c: &mut [usize; CURSOR_COUNT], k: MouseCursor, id: LPCWSTR| {
        // SAFETY: system cursor ids.
        c[k as usize] = unsafe { LoadCursorW(core::ptr::null_mut(), id) } as usize;
    };
    set(&mut c, MouseCursor::Arrow, IDC_ARROW);
    set(&mut c, MouseCursor::TextInput, IDC_IBEAM);
    set(&mut c, MouseCursor::ResizeNS, IDC_SIZENS);
    set(&mut c, MouseCursor::ResizeEW, IDC_SIZEWE);
    set(&mut c, MouseCursor::ResizeNWSE, IDC_SIZENWSE);
    set(&mut c, MouseCursor::ResizeNESW, IDC_SIZENESW);
    set(&mut c, MouseCursor::Move, IDC_SIZEALL);
    set(&mut c, MouseCursor::Hand, IDC_HAND);
    set(&mut c, MouseCursor::NotAllowed, IDC_NO);
    set(&mut c, MouseCursor::Wait, IDC_WAIT);
    set(&mut c, MouseCursor::Progress, IDC_APPSTARTING);
    c
}

fn dpi_of(hwnd: HWND) -> f32 {
    type PfnGetDpiForWindow = unsafe extern "system" fn(HWND) -> UINT;
    if hwnd.is_null() {
        return 1.0;
    }
    let get = Library::loaded("user32.dll").and_then(|u| {
        // SAFETY: GetDpiForWindow's documented signature.
        unsafe { u.get::<PfnGetDpiForWindow>("GetDpiForWindow") }
    });
    // SAFETY: valid window.
    let dpi = get.map_or(96, |f| unsafe { f(hwnd) });
    if dpi != 0 { dpi as f32 / 96.0 } else { 1.0 }
}

/// Marker stored in `PlatformIO::platform_user_data` by
/// [`PlatformWin32::install_viewport_callbacks`].
pub struct Win32ViewportMarker(pub usize);

// ---------------------------------------------------------------------------
// PlatformWin32
// ---------------------------------------------------------------------------

/// The Win32 implementation of [`Platform`] (`VgPlatformWin32`).
pub struct PlatformWin32 {
    /// Window title, read by `init()`.
    pub title: String,
    pub initial_width: i32,
    pub initial_height: i32,
    /// Poll XInput controllers (read by `init()`).
    pub enable_gamepad: bool,
    shared: Rc<Shared>,
    hwnd: HWND,
    /// True when `attach()` uses an HWND owned by the application.
    attached: bool,
    perf_freq: i64,
    perf_start: i64,
    out_events: Vec<Event>,
    xinput: Option<XInput>,
    pad_index: i32,
    pad_probe_frames: u32,
    pad_buttons: WORD,
    pad_axes: [f32; 6],
    rumble_low: f32,
    rumble_high: f32,
}

impl Default for PlatformWin32 {
    fn default() -> Self { PlatformWin32::new() }
}

impl PlatformWin32 {
    pub fn new() -> PlatformWin32 {
        PlatformWin32 {
            title: "VanGUI-RS Application".into(),
            initial_width: 1280,
            initial_height: 800,
            enable_gamepad: true,
            shared: Rc::new(Shared::new()),
            hwnd: core::ptr::null_mut(),
            attached: false,
            perf_freq: 0,
            perf_start: 0,
            out_events: Vec::new(),
            xinput: None,
            pad_index: -1,
            pad_probe_frames: 0,
            pad_buttons: 0,
            pad_axes: [0.0; 6],
            rumble_low: 0.0,
            rumble_high: 0.0,
        }
    }

    // -- Non-trait public API ---------------------------------------------------

    pub fn hwnd(&self) -> HWND { self.hwnd }
    pub fn should_close(&self) -> bool { self.shared.should_close.get() }
    pub fn gamepad_available(&self) -> bool { self.xinput.is_some() }
    /// The XInput slot mapped to the VanGUI pad, or -1.
    pub fn gamepad_slot(&self) -> i32 { self.pad_index }

    /// The monitor's scale for the window (96 DPI = 1.0).
    pub fn dpi_scale(&self) -> f32 { dpi_of(self.hwnd) }

    /// Attach to an existing HWND instead of creating a window (overlays,
    /// tools inside an engine). Call in place of `init()`; forward the window's
    /// messages with [`PlatformWin32::feed_message`].
    pub fn attach(&mut self, game_hwnd: HWND) -> bool {
        if game_hwnd.is_null() || !self.hwnd.is_null() {
            return false;
        }
        self.hwnd = game_hwnd;
        self.attached = true;
        self.shared.main_hwnd.set(game_hwnd);
        self.start_clock();
        self.shared.cursors.set(load_cursors());
        if self.enable_gamepad {
            self.load_xinput();
        }
        true
    }

    /// Feeds one window message from an external window procedure (subclass
    /// hook); returns VanGUI's result, or DefWindowProc's when unhandled.
    pub fn feed_message(&mut self, hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        self.shared.wnd_proc(hwnd, msg, wparam, lparam)
    }

    pub fn set_title(&mut self, text: &str) {
        if !self.hwnd.is_null() {
            let w = wide(text);
            // SAFETY: live window, NUL-terminated text.
            unsafe { SetWindowTextW(self.hwnd, w.as_ptr()) };
        }
    }

    pub fn set_size(&mut self, w: i32, h: i32) {
        if self.hwnd.is_null() {
            return;
        }
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        // SAFETY: live window.
        unsafe {
            AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, FALSE, 0);
            SetWindowPos(self.hwnd, core::ptr::null_mut(), 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER);
        }
    }

    /// Request a quit (as if the window's close button was pressed).
    pub fn request_close(&mut self) { self.shared.should_close.set(true); }

    /// The context-dependent half of a frame; call once a frame after
    /// `poll_events()` and before `ctx.new_frame()`: reports the backend's
    /// capabilities, moves the OS cursor when navigation asks, forwards the
    /// rumble request, hands OS move / resize / close of viewport windows to
    /// the core, and refreshes the monitor list.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        ctx.config_mut().backend_flags |= BackendFlags::HAS_MOUSE_CURSORS | BackendFlags::HAS_GAMEPAD | BackendFlags::HAS_SET_MOUSE_POS;
        self.shared.may_change_cursor.set(!ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE));
        // Navigation asked to move the OS cursor (Config::nav_move_set_mouse_pos).
        if ctx.want_set_mouse_pos() && !self.hwnd.is_null() {
            let m = ctx.get_mouse_pos();
            let mut pt = POINT { x: m.x as LONG, y: m.y as LONG };
            // SAFETY: live window.
            unsafe {
                if ClientToScreen(self.hwnd, &mut pt) != 0 {
                    SetCursorPos(pt.x, pt.y);
                }
            }
        }
        self.update_rumble(ctx);
        if self.shared.viewports_installed.get() {
            let mut map = self.shared.viewports.borrow_mut();
            for vp in ctx.viewports_mut() {
                if let Some(w) = map.get_mut(&(vp.platform_handle as isize)) {
                    if w.req_close {
                        vp.platform_request_close = true;
                    }
                    if w.req_move {
                        vp.platform_request_move = true;
                    }
                    if w.req_resize {
                        vp.platform_request_resize = true;
                    }
                    w.req_close = false;
                    w.req_move = false;
                    w.req_resize = false;
                }
            }
            drop(map);
            if self.shared.monitors_dirty.replace(false) {
                self.update_monitors(ctx);
            }
        }
    }

    // -- Multi-viewport ---------------------------------------------------------

    /// Installs the platform callbacks so windows dragged out of the main
    /// window become OS windows. Call after `init()`, then
    /// `ctx.enable_viewports(true)`. The renderer installs its own half.
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.hwnd.is_null() {
            return;
        }
        register_class(VIEWPORT_CLASS_NAME);
        self.shared.viewports_installed.set(true);
        let io = ctx.platform_io_mut();
        io.platform_user_data = Some(Box::new(Win32ViewportMarker(Rc::as_ptr(&self.shared) as usize)));
        let sh = self.shared.clone();
        io.platform_create_window = Some(Box::new(move |vp: &mut Viewport| vp_create(&sh, vp)));
        let sh = self.shared.clone();
        io.platform_destroy_window = Some(Box::new(move |vp: &mut Viewport| vp_destroy(&sh, vp)));
        io.platform_show_window = Some(Box::new(|vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            if !h.is_null() {
                // SAFETY: our viewport window.
                unsafe { ShowWindow(h, if vp.flags.has(ViewportFlags::NO_FOCUS_ON_APPEARING) { SW_SHOWNA } else { SW_SHOW }) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_set_window_pos = Some(Box::new(move |vp: &mut Viewport, pos: Vec2| {
            let h = vp.platform_handle as HWND;
            let Some(w) = sh.viewports.borrow().get(&(h as isize)).copied() else { return };
            let r = outer_rect(&sh, pos, vp.size, w.style, w.ex_style);
            // SAFETY: our viewport window.
            unsafe { SetWindowPos(h, core::ptr::null_mut(), r.left, r.top, 0, 0, SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE) };
        }));
        let sh = self.shared.clone();
        io.platform_get_window_pos = Some(Box::new(move |vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            if h.is_null() || !sh.viewports.borrow().contains_key(&(h as isize)) {
                return vp.pos;
            }
            let mut p = POINT::default();
            // SAFETY: our viewport window.
            unsafe { ClientToScreen(h, &mut p) };
            let o = sh.main_origin();
            Vec2::new((p.x - o.x) as f32, (p.y - o.y) as f32)
        }));
        let sh = self.shared.clone();
        io.platform_set_window_size = Some(Box::new(move |vp: &mut Viewport, size: Vec2| {
            let h = vp.platform_handle as HWND;
            let Some(w) = sh.viewports.borrow().get(&(h as isize)).copied() else { return };
            let mut r = RECT { left: 0, top: 0, right: size.x as LONG, bottom: size.y as LONG };
            // SAFETY: our viewport window.
            unsafe {
                AdjustWindowRectEx(&mut r, w.style, FALSE, w.ex_style);
                SetWindowPos(h, core::ptr::null_mut(), 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE);
            }
        }));
        io.platform_get_window_size = Some(Box::new(|vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            let mut r = RECT::default();
            // SAFETY: GetClientRect fails cleanly on a null / dead window.
            if h.is_null() || unsafe { GetClientRect(h, &mut r) } == 0 {
                return vp.size;
            }
            Vec2::new((r.right - r.left) as f32, (r.bottom - r.top) as f32)
        }));
        io.platform_set_window_focus = Some(Box::new(|vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            if !h.is_null() {
                // SAFETY: our viewport window.
                unsafe {
                    BringWindowToTop(h);
                    SetForegroundWindow(h);
                    SetFocus(h);
                }
            }
        }));
        io.platform_get_window_focus = Some(Box::new(|vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            // SAFETY: GetForegroundWindow has no preconditions.
            !h.is_null() && unsafe { GetForegroundWindow() } == h
        }));
        io.platform_get_window_minimized = Some(Box::new(|vp: &mut Viewport| {
            let h = vp.platform_handle as HWND;
            // SAFETY: IsIconic fails cleanly on a dead window.
            !h.is_null() && unsafe { IsIconic(h) } != FALSE
        }));
        io.platform_set_window_title = Some(Box::new(|vp: &mut Viewport, title: &str| {
            let h = vp.platform_handle as HWND;
            if h.is_null() || title.len() > 16384 {
                return;
            }
            let w = wide(title);
            // SAFETY: our viewport window, NUL-terminated text.
            unsafe { SetWindowTextW(h, w.as_ptr()) };
        }));
        let sh = self.shared.clone();
        io.platform_set_window_alpha = Some(Box::new(move |vp: &mut Viewport, alpha: f32| {
            let h = vp.platform_handle as HWND;
            let Some(w) = sh.viewports.borrow().get(&(h as isize)).copied() else { return };
            if !alpha.is_finite() {
                return;
            }
            let alpha = alpha.clamp(0.0, 1.0);
            // SAFETY: our viewport window.
            unsafe {
                if alpha < 1.0 {
                    SetWindowLongW(h, GWL_EXSTYLE, (w.ex_style | WS_EX_LAYERED) as LONG);
                    SetLayeredWindowAttributes(h, 0, (255.0 * alpha) as BYTE, LWA_ALPHA);
                } else {
                    SetWindowLongW(h, GWL_EXSTYLE, w.ex_style as LONG);
                }
            }
        }));
        let sh = self.shared.clone();
        io.platform_update_window = Some(Box::new(move |vp: &mut Viewport| vp_update(&sh, vp)));
        io.platform_get_window_dpi_scale = Some(Box::new(|vp: &mut Viewport| dpi_of(vp.platform_handle as HWND)));
        let main = ctx.find_viewport_by_id_mut(vangui::core::viewport::MAIN_VIEWPORT_ID);
        if let Some(main) = main {
            main.platform_handle = self.hwnd as usize;
            main.platform_handle_raw = self.hwnd as usize;
        }
        self.update_monitors(ctx);
    }

    /// For OpenGL apps: secondary windows get the main window's pixel format and
    /// are rendered with the main WGL context (made current on their DC), so
    /// every GL object is shared. Call after `install_viewport_callbacks()` with
    /// the main context current; pair with the OpenGL 3 renderer's callbacks.
    pub fn enable_opengl_viewports(&mut self, ctx: &mut Context) -> bool {
        if self.hwnd.is_null() {
            return false;
        }
        // SAFETY: plain WGL / GDI calls.
        let (rc, dc) = unsafe { (wglGetCurrentContext(), GetDC(self.hwnd)) };
        if rc.is_null() || dc.is_null() {
            return false;
        }
        self.shared.gl.set(GlShared { make_current: Some(wglMakeCurrent), main_rc: rc, main_dc: dc });
        let io = ctx.platform_io_mut();
        let sh = self.shared.clone();
        io.platform_render_window = Some(Box::new(move |vp: &Viewport, _dd: &vangui::DrawData<'_>| {
            let g = sh.gl.get();
            let dc = sh.viewports.borrow().get(&(vp.platform_handle as isize)).map_or(core::ptr::null_mut(), |w| w.dc);
            if let (Some(mc), false) = (g.make_current, dc.is_null() || g.main_rc.is_null()) {
                // SAFETY: the DC has the main window's pixel format.
                unsafe { mc(dc, g.main_rc) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_swap_buffers = Some(Box::new(move |vp: &Viewport| {
            let g = sh.gl.get();
            let dc = sh.viewports.borrow().get(&(vp.platform_handle as isize)).map_or(core::ptr::null_mut(), |w| w.dc);
            // SAFETY: GDI / WGL calls on our DCs.
            unsafe {
                if !dc.is_null() {
                    SwapBuffers(dc);
                }
                if let (Some(mc), false) = (g.make_current, g.main_rc.is_null()) {
                    mc(g.main_dc, g.main_rc); // back to the main window
                }
            }
        }));
        true
    }

    /// Removes the viewport callbacks (destroying the viewport windows first).
    /// The C++ `shutdown()` does this through the current context; call it
    /// before `shutdown()` when viewports were installed.
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().platform_user_data.as_ref().and_then(|d| d.downcast_ref::<Win32ViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.shared) as usize);
        if !ours {
            return;
        }
        ctx.destroy_platform_windows();
        let io = ctx.platform_io_mut();
        io.platform_user_data = None;
        io.platform_create_window = None;
        io.platform_destroy_window = None;
        io.platform_render_window = None;
        io.platform_swap_buffers = None;
        self.shared.viewports_installed.set(false);
    }

    fn update_monitors(&self, ctx: &mut Context) {
        struct Acc<'a> {
            sh: &'a Shared,
            out: Vec<PlatformMonitor>,
        }
        unsafe extern "system" fn monitor_enum(mon: HMONITOR, _: HDC, _: *mut RECT, user: LPARAM) -> BOOL {
            // SAFETY: `user` is the &mut Acc passed below, alive for the enumeration.
            let acc = unsafe { &mut *(user as *mut Acc<'_>) };
            let mut mi = MONITORINFO { cbSize: core::mem::size_of::<MONITORINFO>() as DWORD, ..Default::default() };
            // SAFETY: valid monitor handle from the enumeration.
            if unsafe { GetMonitorInfoW(mon, &mut mi) } == 0 {
                return TRUE;
            }
            let o = acc.sh.main_origin();
            let m = PlatformMonitor {
                main_pos: Vec2::new((mi.rcMonitor.left - o.x) as f32, (mi.rcMonitor.top - o.y) as f32),
                main_size: Vec2::new((mi.rcMonitor.right - mi.rcMonitor.left) as f32, (mi.rcMonitor.bottom - mi.rcMonitor.top) as f32),
                work_pos: Vec2::new((mi.rcWork.left - o.x) as f32, (mi.rcWork.top - o.y) as f32),
                work_size: Vec2::new((mi.rcWork.right - mi.rcWork.left) as f32, (mi.rcWork.bottom - mi.rcWork.top) as f32),
                dpi_scale: 1.0,
                platform_handle: mon as usize,
            };
            if mi.dwFlags & MONITORINFOF_PRIMARY != 0 {
                acc.out.insert(0, m);
            } else if acc.out.len() < 32 {
                acc.out.push(m);
            }
            TRUE
        }
        let mut acc = Acc { sh: &self.shared, out: Vec::new() };
        // SAFETY: the callback only touches `acc` for the duration of the call.
        unsafe { EnumDisplayMonitors(core::ptr::null_mut(), core::ptr::null(), Some(monitor_enum), &mut acc as *mut Acc<'_> as LPARAM) };
        ctx.platform_io_mut().monitors = acc.out;
    }

    // -- Window creation ----------------------------------------------------------

    fn start_clock(&mut self) {
        // SAFETY: plain QPC calls.
        unsafe {
            QueryPerformanceFrequency(&mut self.perf_freq);
            QueryPerformanceCounter(&mut self.perf_start);
        }
    }

    fn create_window(&mut self) -> bool {
        let mut r = RECT { left: 0, top: 0, right: self.initial_width.max(64), bottom: self.initial_height.max(64) };
        let class = wide(CLASS_NAME);
        let title = wide(if self.title.is_empty() { "VanGUI-RS Application" } else { &self.title });
        // SAFETY: registered class; lpCreateParams points at the shared state, which outlives the window.
        unsafe {
            AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, FALSE, 0);
            self.hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT,
                                        r.right - r.left, r.bottom - r.top, core::ptr::null_mut(), core::ptr::null_mut(), instance(),
                                        Rc::as_ptr(&self.shared) as *mut c_void);
        }
        self.shared.main_hwnd.set(self.hwnd);
        !self.hwnd.is_null()
    }

    // -- XInput -------------------------------------------------------------------

    fn load_xinput(&mut self) {
        let Some(dll) = Library::open_any(&["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"]) else { return };
        // SAFETY: documented XInput signatures.
        let get = unsafe { dll.get::<PfnXInputGetState>("XInputGetState") };
        let set = unsafe { dll.get::<PfnXInputSetState>("XInputSetState") };
        if let Some(get) = get {
            self.xinput = Some(XInput { _dll: dll, get, set });
        }
    }

    fn poll_gamepad(&mut self) {
        let Some(xi) = self.xinput.as_ref() else { return };
        let get = xi.get;
        if self.shared.pad_reprobe.replace(false) {
            self.pad_probe_frames = 0;
        }
        let mut st = XInputState::default();
        if self.pad_index >= 0 {
            // SAFETY: valid slot index and out pointer.
            if unsafe { get(self.pad_index as DWORD, &mut st) } != ERROR_SUCCESS {
                self.pad_index = -1;
                self.pad_buttons = 0;
                self.pad_axes = [0.0; 6];
                self.shared.push(Event::make_gamepad_connected(false, 0));
                return;
            }
        } else {
            // Probing empty slots is slow on some systems: once a second.
            let n = self.pad_probe_frames;
            self.pad_probe_frames = self.pad_probe_frames.wrapping_add(1);
            if n % 60 != 0 {
                return;
            }
            for i in 0..XI_MAX_CONTROLLERS {
                // SAFETY: valid slot index and out pointer.
                if unsafe { get(i, &mut st) } == ERROR_SUCCESS {
                    self.pad_index = i as i32;
                    break;
                }
            }
            if self.pad_index < 0 {
                return;
            }
            self.shared.push(Event::make_gamepad_connected(true, self.pad_index));
        }
        const MAP: [(WORD, GamepadButton); 14] = [
            (XI_A, GamepadButton::A), (XI_B, GamepadButton::B), (XI_X, GamepadButton::X), (XI_Y, GamepadButton::Y),
            (XI_BACK, GamepadButton::Back), (XI_START, GamepadButton::Start), (XI_LEFT_THUMB, GamepadButton::LeftStick),
            (XI_RIGHT_THUMB, GamepadButton::RightStick), (XI_LEFT_SHOULDER, GamepadButton::LeftShoulder),
            (XI_RIGHT_SHOULDER, GamepadButton::RightShoulder), (XI_DPAD_UP, GamepadButton::DPadUp),
            (XI_DPAD_DOWN, GamepadButton::DPadDown), (XI_DPAD_LEFT, GamepadButton::DPadLeft), (XI_DPAD_RIGHT, GamepadButton::DPadRight),
        ];
        let buttons = st.gamepad.buttons;
        let changed = buttons ^ self.pad_buttons;
        for (mask, b) in MAP {
            if changed & mask != 0 {
                self.shared.push(Event::make_gamepad_button(b, buttons & mask != 0));
            }
        }
        self.pad_buttons = buttons;
        // XInput's +Y is up; VanGUI's is down (screen space).
        let axes = [
            stick(st.gamepad.thumb_lx),
            -stick(st.gamepad.thumb_ly),
            stick(st.gamepad.thumb_rx),
            -stick(st.gamepad.thumb_ry),
            st.gamepad.left_trigger as f32 / 255.0,
            st.gamepad.right_trigger as f32 / 255.0,
        ];
        const AXES: [GamepadAxis; 6] = [GamepadAxis::LeftX, GamepadAxis::LeftY, GamepadAxis::RightX, GamepadAxis::RightY,
                                        GamepadAxis::LeftTrigger, GamepadAxis::RightTrigger];
        for i in 0..6 {
            if axes[i] == self.pad_axes[i] {
                continue;
            }
            self.pad_axes[i] = axes[i];
            self.shared.push(Event::make_gamepad_axis(AXES[i], axes[i]));
        }
    }

    /// Forwards `gamepad_rumble()` requests to the controller.
    fn update_rumble(&mut self, ctx: &Context) {
        let Some(set) = self.xinput.as_ref().and_then(|x| x.set) else { return };
        if self.pad_index < 0 {
            return;
        }
        let gp = ctx.gamepad_state();
        if gp.rumble_low == self.rumble_low && gp.rumble_high == self.rumble_high {
            return;
        }
        self.rumble_low = gp.rumble_low;
        self.rumble_high = gp.rumble_high;
        let mut vib = XInputVibration {
            left_motor_speed: (self.rumble_low.clamp(0.0, 1.0) * 65535.0) as WORD,
            right_motor_speed: (self.rumble_high.clamp(0.0, 1.0) * 65535.0) as WORD,
        };
        // SAFETY: valid slot and vibration struct.
        unsafe { set(self.pad_index as DWORD, &mut vib) };
    }
}

fn register_class(name: &str) -> bool {
    let class = wide(name);
    let wc = WNDCLASSEXW {
        cbSize: core::mem::size_of::<WNDCLASSEXW>() as UINT,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS | CS_OWNDC,
        lpfnWndProc: Some(wnd_proc_thunk),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance(),
        hIcon: core::ptr::null_mut(),
        // SAFETY: system cursor.
        hCursor: unsafe { LoadCursorW(core::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: core::ptr::null_mut(),
        lpszMenuName: core::ptr::null(),
        lpszClassName: class.as_ptr(),
        hIconSm: core::ptr::null_mut(),
    };
    // SAFETY: valid class description; the name buffer outlives the call (Windows copies it).
    unsafe { RegisterClassExW(&wc) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS }
}

fn styles_for(f: ViewportFlags) -> (DWORD, DWORD) {
    let style = if f.has(ViewportFlags::NO_DECORATION) { WS_POPUP } else { WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX };
    let mut ex = if f.has(ViewportFlags::NO_TASK_BAR_ICON) { WS_EX_TOOLWINDOW } else { WS_EX_APPWINDOW };
    if f.has(ViewportFlags::TOP_MOST) {
        ex |= WS_EX_TOPMOST;
    }
    (style, ex)
}

/// Outer window rectangle for a client rectangle at viewport pos / size.
fn outer_rect(sh: &Shared, pos: Vec2, size: Vec2, style: DWORD, ex: DWORD) -> RECT {
    let o = sh.main_origin();
    let mut r = RECT {
        left: o.x + pos.x as LONG,
        top: o.y + pos.y as LONG,
        right: o.x + (pos.x + size.x) as LONG,
        bottom: o.y + (pos.y + size.y) as LONG,
    };
    // SAFETY: plain computation.
    unsafe { AdjustWindowRectEx(&mut r, style, FALSE, ex) };
    r
}

fn vp_create(sh: &Rc<Shared>, vp: &mut Viewport) {
    let (style, ex_style) = styles_for(vp.flags);
    let r = outer_rect(sh, vp.pos, vp.size, style, ex_style);
    let class = wide(VIEWPORT_CLASS_NAME);
    let title = wide("Untitled");
    // The owner window of a viewport is its parent viewport's window; the core
    // only hands us the id, so the main window owns parentless ones.
    let owner: HWND = core::ptr::null_mut();
    // SAFETY: registered class; the shared state outlives the window (vp_destroy / Shared::drop close it).
    let hwnd = unsafe {
        CreateWindowExW(ex_style, class.as_ptr(), title.as_ptr(), style, r.left, r.top, r.right - r.left, r.bottom - r.top, owner,
                        core::ptr::null_mut(), instance(), Rc::as_ptr(sh) as *mut c_void)
    };
    vp.platform_handle = hwnd as usize;
    vp.platform_handle_raw = hwnd as usize;
    if hwnd.is_null() {
        return;
    }
    let mut dc: HDC = core::ptr::null_mut();
    let g = sh.gl.get();
    if !g.main_rc.is_null() && !g.main_dc.is_null() {
        // same pixel format as the main window
        // SAFETY: GDI calls on our windows.
        unsafe {
            dc = GetDC(hwnd);
            let mut pfd = PIXELFORMATDESCRIPTOR::default();
            let fmt = GetPixelFormat(g.main_dc);
            if !dc.is_null() && fmt > 0 && DescribePixelFormat(g.main_dc, fmt, core::mem::size_of::<PIXELFORMATDESCRIPTOR>() as UINT, &mut pfd) > 0 {
                SetPixelFormat(dc, fmt, &pfd);
            }
        }
    }
    sh.viewports.borrow_mut().insert(hwnd as isize, VpWin {
        flags: vp.flags,
        style,
        ex_style,
        dc,
        req_close: false,
        req_move: false,
        req_resize: false,
    });
}

fn vp_destroy(sh: &Rc<Shared>, vp: &mut Viewport) {
    let hwnd = vp.platform_handle as HWND;
    let entry = sh.viewports.borrow_mut().remove(&(hwnd as isize));
    if let Some(w) = entry {
        // SAFETY: our viewport window.
        unsafe {
            if GetCapture() == hwnd {
                // hand the mouse capture back to the main window
                ReleaseCapture();
                let main = sh.main_hwnd.get();
                if !main.is_null() {
                    SetCapture(main);
                }
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !w.dc.is_null() {
                let g = sh.gl.get();
                if let (Some(mc), false) = (g.make_current, g.main_rc.is_null()) {
                    mc(g.main_dc, g.main_rc);
                }
                ReleaseDC(hwnd, w.dc);
            }
            DestroyWindow(hwnd);
        }
    }
    vp.platform_user_data = None;
    vp.platform_handle = 0;
    vp.platform_handle_raw = 0;
}

/// Re-applies the window styles when the viewport's flags changed
/// (decoration, task bar icon, top-most).
fn vp_update(sh: &Rc<Shared>, vp: &mut Viewport) {
    let hwnd = vp.platform_handle as HWND;
    let mask = ViewportFlags::NO_DECORATION | ViewportFlags::NO_TASK_BAR_ICON | ViewportFlags::TOP_MOST;
    let (old_flags, old_ex) = {
        let map = sh.viewports.borrow();
        let Some(w) = map.get(&(hwnd as isize)) else { return };
        (w.flags, w.ex_style)
    };
    if (vp.flags & mask) == (old_flags & mask) {
        if let Some(w) = sh.viewports.borrow_mut().get_mut(&(hwnd as isize)) {
            w.flags = vp.flags;
        }
        return;
    }
    let was_topmost = old_ex & WS_EX_TOPMOST != 0;
    let (style, ex_style) = styles_for(vp.flags);
    if let Some(w) = sh.viewports.borrow_mut().get_mut(&(hwnd as isize)) {
        w.flags = vp.flags;
        w.style = style;
        w.ex_style = ex_style;
    }
    let r = outer_rect(sh, vp.pos, vp.size, style, ex_style);
    let top = ex_style & WS_EX_TOPMOST != 0;
    // SAFETY: our viewport window.
    unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, style as LONG);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style as LONG);
        let after = if top { HWND_TOPMOST } else if was_topmost { HWND_NOTOPMOST } else { core::ptr::null_mut() };
        let z = if top || was_topmost { 0 } else { SWP_NOZORDER };
        SetWindowPos(hwnd, after, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW | z);
    }
}

impl Platform for PlatformWin32 {
    fn init(&mut self) -> bool {
        if !self.hwnd.is_null() {
            return true;
        }
        // Per-monitor DPI awareness when the process has not chosen one.
        type PfnSetDpiCtx = unsafe extern "system" fn(HANDLE) -> BOOL;
        if let Some(u) = Library::loaded("user32.dll") {
            // SAFETY: documented signature; -4 = DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2.
            if let Some(f) = unsafe { u.get::<PfnSetDpiCtx>("SetProcessDpiAwarenessContext") } {
                unsafe { f(-4isize as HANDLE) };
            }
        }
        if !register_class(CLASS_NAME) {
            return false;
        }
        if !self.create_window() {
            let class = wide(CLASS_NAME);
            // SAFETY: our class.
            unsafe { UnregisterClassW(class.as_ptr(), instance()) };
            return false;
        }
        self.start_clock();
        self.shared.cursors.set(load_cursors());
        if self.enable_gamepad {
            self.load_xinput();
        }
        // SAFETY: live window.
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            UpdateWindow(self.hwnd);
        }
        true
    }

    fn shutdown(&mut self) {
        if let (Some(set), true) = (self.xinput.as_ref().and_then(|x| x.set), self.pad_index >= 0) {
            let mut off = XInputVibration::default();
            // SAFETY: valid slot.
            unsafe { set(self.pad_index as DWORD, &mut off) };
        }
        self.xinput = None;
        let g = self.shared.gl.get();
        if !g.main_dc.is_null() && !self.hwnd.is_null() {
            // SAFETY: our DC.
            unsafe { ReleaseDC(self.hwnd, g.main_dc) };
        }
        self.shared.gl.set(GlShared { make_current: None, main_rc: core::ptr::null_mut(), main_dc: core::ptr::null_mut() });
        if !self.hwnd.is_null() {
            if !self.attached {
                let (c1, c2) = (wide(CLASS_NAME), wide(VIEWPORT_CLASS_NAME));
                // SAFETY: our window and classes; USERDATA cleared so no callback reaches a dying object.
                unsafe {
                    SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                    DestroyWindow(self.hwnd);
                    UnregisterClassW(c1.as_ptr(), instance());
                    UnregisterClassW(c2.as_ptr(), instance());
                }
            }
            self.hwnd = core::ptr::null_mut();
            self.shared.main_hwnd.set(core::ptr::null_mut());
            self.attached = false;
        }
    }

    /// Releases stuck modifiers and polls the gamepad; keeps the events
    /// gathered so far (the C++ cleared them: see the module notes).
    fn new_frame(&mut self) {
        self.shared.fix_stuck_modifiers();
        self.poll_gamepad();
    }

    fn poll_events(&mut self) -> &[Event] {
        let mut msg = MSG { hwnd: core::ptr::null_mut(), message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT::default() };
        // SAFETY: standard message pump.
        unsafe {
            while PeekMessageW(&mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    self.shared.push(Event { kind: EventType::WindowClose, ..Default::default() });
                    self.shared.should_close.set(true);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        self.out_events.clear();
        self.out_events.append(&mut self.shared.events.borrow_mut());
        &self.out_events
    }

    fn display_size(&self) -> Vec2 {
        let mut r = RECT::default();
        // SAFETY: GetClientRect fails cleanly on a null window.
        if self.hwnd.is_null() || unsafe { GetClientRect(self.hwnd, &mut r) } == 0 {
            return Vec2::ZERO;
        }
        Vec2::new((r.right - r.left) as f32, (r.bottom - r.top) as f32)
    }

    /// Client coordinates are physical pixels for a per-monitor-aware window,
    /// so the framebuffer matches the display size 1:1; [`PlatformWin32::dpi_scale`]
    /// reports the monitor's scale for apps that scale their style / fonts.
    fn framebuffer_scale(&self) -> Vec2 { Vec2::new(1.0, 1.0) }

    fn time_seconds(&self) -> f64 {
        let mut now = 0i64;
        // SAFETY: plain QPC call.
        unsafe { QueryPerformanceCounter(&mut now) };
        if self.perf_freq == 0 {
            return 0.0;
        }
        (now - self.perf_start) as f64 / self.perf_freq as f64
    }

    fn set_cursor(&mut self, cursor: MouseCursor) { self.shared.apply_cursor(cursor); }

    fn set_clipboard_text(&mut self, text: &str) {
        if text.len() > 0x7FFF_FFFF {
            return;
        }
        let w: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: standard clipboard protocol; ownership of the memory passes only on success.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, (w.len() + 1) * 2);
            if hmem.is_null() {
                CloseClipboard();
                return;
            }
            let dst = GlobalLock(hmem) as *mut u16;
            if dst.is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                return;
            }
            core::ptr::copy_nonoverlapping(w.as_ptr(), dst, w.len());
            *dst.add(w.len()) = 0;
            GlobalUnlock(hmem);
            if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                GlobalFree(hmem);
            }
            CloseClipboard();
        }
    }

    fn clipboard_text(&mut self) -> String {
        let mut out = String::new();
        // SAFETY: standard clipboard protocol; the data is NUL-terminated UTF-16.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return out;
            }
            let h = GetClipboardData(CF_UNICODETEXT);
            let p = if h.is_null() { core::ptr::null() } else { GlobalLock(h) as *const u16 };
            if !p.is_null() {
                let mut n = 0usize;
                while *p.add(n) != 0 {
                    n += 1;
                }
                out = String::from_utf16_lossy(core::slice::from_raw_parts(p, n));
                GlobalUnlock(h);
            }
            CloseClipboard();
        }
        out
    }
}

impl Drop for PlatformWin32 {
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_keys_translate() {
        assert_eq!(translate_vk('A' as i32, 0), Key::A);
        assert_eq!(translate_vk('7' as i32, 0), Key::Num7);
        assert_eq!(translate_vk(VK_NUMPAD0 + 3, 0), Key::Kp3);
        assert_eq!(translate_vk(VK_F1 + 11, 0), Key::F12);
        assert_eq!(translate_vk(VK_F13 + 11, 0), Key::F24);
        assert_eq!(translate_vk(VK_RETURN, 0), Key::Enter);
        assert_eq!(translate_vk(VK_RETURN, (KF_EXTENDED as isize) << 16), Key::KpEnter);
        assert_eq!(translate_vk(VK_CONTROL, (KF_EXTENDED as isize) << 16), Key::RightControl);
        assert_eq!(translate_vk(VK_OEM_102, 0), Key::Oem102);
        assert_eq!(translate_vk(0xFF, 0), Key::None);
    }

    #[test]
    fn lparam_macros_sign_extend() {
        let lp: LPARAM = ((-5i16 as u16 as u32) | ((300u32) << 16)) as isize;
        assert_eq!(get_x_lparam(lp), -5);
        assert_eq!(get_y_lparam(lp), 300);
        assert_eq!(get_wheel_delta_wparam((-120i16 as u16 as usize) << 16), -120);
    }
}
