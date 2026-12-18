//! GLUT / freeglut platform backend (port of `backends/glut/vg_platform_glut.vg`,
//! itself the 1.x glut backend). GLUT has a single global window / callback
//! state, so one `PlatformGlut` is active at a time. Pair it with the OpenGL 2
//! renderer (or OpenGL 3 with a core context from freeglut's
//! `glutInitContextVersion`).
//!
//! ```ignore
//! let glut = Glut::open().expect("freeglut");
//! // glutInit, glutCreateWindow ... through glut.api
//! let mut platform = PlatformGlut::new(glut.clone());
//! platform.init();                                   // installs the callbacks
//! loop {                                             // a frame:
//!     (glut.ext.glutMainLoopEvent.unwrap())();       // GLUT delivers the input here
//!     let events = platform.poll_events().to_vec();
//!     platform.sync_context(&mut ctx);
//!     ctx.feed_events(&events);
//!     platform.new_frame();
//!     ctx.set_display_size(platform.display_size());
//!     ctx.new_frame(); /* ui */ ctx.render(); renderer.render_draw_data(&ctx.draw_data());
//! }
//! ```
//!
//! Limitations inherited from GLUT: no clipboard (kept in-process), no cursor
//! shapes beyond GLUT's set, mouse wheel and window entry only with freeglut.
//!
//! C++ → Rust: GLUT is loaded at run time ([`Glut`]); the callbacks reach the
//! active backend through a process-wide slot (C++ `active_`) pointing at
//! heap state, so the platform value may move; the backend flags and
//! `NoMouseCursorChange` the C++ backend read through the current context come
//! from [`PlatformGlut::sync_context`].
//!
//! Fix over C++: input can arrive between two frames (GLUT runs the input
//! callbacks from `glutMainLoopEvent` / `glutMainLoop`, outside the frame), and
//! the C++ `new_frame()` cleared the queue, so everything gathered before it
//! was lost (the documented C++ display-callback order delivered none). Here
//! `new_frame()` keeps the events and `poll_events()` hands over everything
//! gathered since the previous `poll_events()` (at most `MAX_PENDING_EVENTS`
//! wait), so both call orders work.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, Key, ModFlags, MouseButton, MouseCursor, INVALID_POS};
use vangui::platform::Platform;
use vangui::{Context, Vec2};

pub use crate::backends::sys::glut::Glut;
use crate::backends::sys::glut::*;

/// The active backend's shared state (`active_`): GLUT callbacks are global.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// What the callbacks write (heap, stable address).
struct Shared {
    glut: Rc<Glut>,
    events: RefCell<Vec<Event>>,
    display: Cell<Vec2>,
}

impl Shared {
    fn push(&self, e: Event) {
        if let Ok(mut ev) = self.events.try_borrow_mut() {
            if ev.len() < crate::backends::MAX_PENDING_EVENTS {
                ev.push(e);
            }
        }
    }

    fn push_key(&self, k: Key, down: bool, mods: ModFlags) {
        if k == Key::None {
            return;
        }
        if let Ok(mut ev) = self.events.try_borrow_mut() {
            if ev.len() < 4096 {
                ev.push(Event::make_key(k, down, mods));
            }
        }
    }

    /// `glutGetModifiers()` is only valid inside input callbacks (where this is called).
    fn current_mods(&self) -> ModFlags {
        // SAFETY: plain GLUT query (freeglut warns and returns 0 outside a callback).
        let m = unsafe { (self.glut.api.glutGetModifiers)() };
        let mut f = ModFlags::NONE;
        if m & GLUT_ACTIVE_SHIFT != 0 {
            f |= ModFlags::SHIFT;
        }
        if m & GLUT_ACTIVE_CTRL != 0 {
            f |= ModFlags::CTRL;
        }
        if m & GLUT_ACTIVE_ALT != 0 {
            f |= ModFlags::ALT;
        }
        f
    }

    fn on_reshape(&self, w: c_int, h: c_int) {
        let d = Vec2::new(w.max(0) as f32, h.max(0) as f32);
        self.display.set(d);
        self.push(Event::make_resize(d.x, d.y));
    }

    fn on_motion(&self, x: c_int, y: c_int) { self.push(Event::make_mouse_move(x as f32, y as f32)); }

    fn on_entry(&self, state: c_int) {
        if state == GLUT_LEFT {
            self.push(Event::make_mouse_move(INVALID_POS, INVALID_POS));
        }
    }

    fn on_mouse(&self, button: c_int, state: c_int, x: c_int, y: c_int) {
        self.on_motion(x, y);
        let b = match button {
            GLUT_LEFT_BUTTON => MouseButton::Left,
            GLUT_RIGHT_BUTTON => MouseButton::Right,
            GLUT_MIDDLE_BUTTON => MouseButton::Middle,
            3 | 4 => {
                // classic GLUT reports the wheel as buttons 3/4
                if state == GLUT_DOWN {
                    self.push(Event::make_mouse_wheel(0.0, if button == 3 { 1.0 } else { -1.0 }));
                }
                return;
            }
            _ => return,
        };
        if state == GLUT_DOWN || state == GLUT_UP {
            self.push(Event::make_mouse_button(b, state == GLUT_DOWN));
        }
    }

    fn on_wheel(&self, _wheel: c_int, dir: c_int, x: c_int, y: c_int) {
        self.on_motion(x, y);
        if dir != 0 {
            self.push(Event::make_mouse_wheel(0.0, if dir > 0 { 1.0 } else { -1.0 }));
        }
    }

    fn on_keyboard(&self, c: u8) {
        let mods = self.current_mods();
        // GLUT turns Ctrl+letter into control characters (1..26): recover the letter.
        let mut k = c;
        if mods.has(ModFlags::CTRL) && (1..=26).contains(&c) {
            k = b'a' + c - 1;
        } else if c >= 32 && c != 127 {
            self.push(Event::make_char(u32::from(c)));
        }
        self.push_key(map_ascii(k), true, mods);
    }

    fn on_keyboard_up(&self, c: u8) {
        let mods = self.current_mods();
        let mut k = c;
        if mods.has(ModFlags::CTRL) && (1..=26).contains(&c) {
            k = b'a' + c - 1;
        }
        self.push_key(map_ascii(k), false, mods);
    }

    fn on_special(&self, key: c_int, down: bool) { self.push_key(map_special(key), down, self.current_mods()); }
}

fn active<'a>() -> Option<&'a Shared> {
    let p = ACTIVE.load(Ordering::Relaxed) as *const Shared;
    // SAFETY: set by init() to the live shared state of the active backend,
    // cleared by its shutdown() (and drop) before that state can go.
    unsafe { p.as_ref() }
}

unsafe extern "C" fn cb_reshape(w: c_int, h: c_int) {
    if let Some(s) = active() {
        s.on_reshape(w, h);
    }
}
unsafe extern "C" fn cb_motion(x: c_int, y: c_int) {
    if let Some(s) = active() {
        s.on_motion(x, y);
    }
}
unsafe extern "C" fn cb_mouse(b: c_int, st: c_int, x: c_int, y: c_int) {
    if let Some(s) = active() {
        s.on_mouse(b, st, x, y);
    }
}
unsafe extern "C" fn cb_wheel(w: c_int, d: c_int, x: c_int, y: c_int) {
    if let Some(s) = active() {
        s.on_wheel(w, d, x, y);
    }
}
unsafe extern "C" fn cb_entry(state: c_int) {
    if let Some(s) = active() {
        s.on_entry(state);
    }
}
unsafe extern "C" fn cb_keyboard(c: u8, _x: c_int, _y: c_int) {
    if let Some(s) = active() {
        s.on_keyboard(c);
    }
}
unsafe extern "C" fn cb_keyboard_up(c: u8, _x: c_int, _y: c_int) {
    if let Some(s) = active() {
        s.on_keyboard_up(c);
    }
}
unsafe extern "C" fn cb_special(k: c_int, _x: c_int, _y: c_int) {
    if let Some(s) = active() {
        s.on_special(k, true);
    }
}
unsafe extern "C" fn cb_special_up(k: c_int, _x: c_int, _y: c_int) {
    if let Some(s) = active() {
        s.on_special(k, false);
    }
}

fn key_offset(base: Key, off: u8) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

fn map_ascii(c: u8) -> Key {
    match c {
        b'a'..=b'z' => key_offset(Key::A, c - b'a'),
        b'A'..=b'Z' => key_offset(Key::A, c - b'A'),
        b'0'..=b'9' => key_offset(Key::Num0, c - b'0'),
        b'\t' => Key::Tab,
        127 => Key::Delete,
        8 => Key::Backspace,
        b' ' => Key::Space,
        13 => Key::Enter,
        27 => Key::Escape,
        b'\'' => Key::Apostrophe,
        b',' => Key::Comma,
        b'-' => Key::Minus,
        b'.' => Key::Period,
        b'/' => Key::Slash,
        b';' => Key::Semicolon,
        b'=' => Key::Equal,
        b'[' => Key::LeftBracket,
        b'\\' => Key::Backslash,
        b']' => Key::RightBracket,
        b'`' => Key::GraveAccent,
        b'*' => Key::KpMultiply,
        b'+' => Key::KpAdd,
        _ => Key::None,
    }
}

fn map_special(key: c_int) -> Key {
    if (GLUT_KEY_F1..=GLUT_KEY_F12).contains(&key) {
        return Key::from_index(Key::F1 as usize + (key - GLUT_KEY_F1) as usize).unwrap_or(Key::None);
    }
    match key {
        GLUT_KEY_LEFT => Key::LeftArrow,
        GLUT_KEY_RIGHT => Key::RightArrow,
        GLUT_KEY_UP => Key::UpArrow,
        GLUT_KEY_DOWN => Key::DownArrow,
        GLUT_KEY_PAGE_UP => Key::PageUp,
        GLUT_KEY_PAGE_DOWN => Key::PageDown,
        GLUT_KEY_HOME => Key::Home,
        GLUT_KEY_END => Key::End,
        GLUT_KEY_INSERT => Key::Insert,
        // freeglut extensions (0x6D..0x75)
        GLUT_KEY_NUM_LOCK => Key::NumLock,
        GLUT_KEY_SHIFT_L => Key::LeftShift,
        GLUT_KEY_SHIFT_R => Key::RightShift,
        GLUT_KEY_CTRL_L => Key::LeftControl,
        GLUT_KEY_CTRL_R => Key::RightControl,
        GLUT_KEY_ALT_L => Key::LeftAlt,
        GLUT_KEY_ALT_R => Key::RightAlt,
        _ => Key::None,
    }
}

/// The GLUT implementation of [`Platform`] (`VgPlatformGLUT`).
pub struct PlatformGlut {
    /// false: no callbacks are installed; forward GLUT's yourself to the `on_*` methods.
    pub install_callbacks: bool,
    shared: Rc<Shared>,
    out_events: Vec<Event>,
    clipboard: String,
    current_cursor: MouseCursor,
    may_change_cursor: bool,
}

impl PlatformGlut {
    pub fn new(glut: Rc<Glut>) -> PlatformGlut {
        PlatformGlut {
            install_callbacks: true,
            shared: Rc::new(Shared { glut, events: RefCell::new(Vec::new()), display: Cell::new(Vec2::ZERO) }),
            out_events: Vec::new(),
            clipboard: String::new(),
            current_cursor: MouseCursor::Arrow,
            may_change_cursor: true,
        }
    }

    fn me(&self) -> usize { Rc::as_ptr(&self.shared) as usize }

    fn is_active(&self) -> bool { ACTIVE.load(Ordering::Relaxed) == self.me() }

    /// The context-dependent half of a frame (C++ `new_frame` read it through
    /// the current context): reports the backend's capabilities and applies
    /// `NoMouseCursorChange`.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        ctx.config_mut().backend_flags |= BackendFlags::HAS_MOUSE_CURSORS;
        self.may_change_cursor = !ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE);
    }

    // -- GLUT callbacks (public so applications with install_callbacks = false can forward) --
    pub fn on_reshape(&mut self, w: c_int, h: c_int) { self.shared.on_reshape(w, h); }
    pub fn on_motion(&mut self, x: c_int, y: c_int) { self.shared.on_motion(x, y); }
    pub fn on_entry(&mut self, state: c_int) { self.shared.on_entry(state); }
    pub fn on_mouse(&mut self, button: c_int, state: c_int, x: c_int, y: c_int) { self.shared.on_mouse(button, state, x, y); }
    pub fn on_wheel(&mut self, wheel: c_int, dir: c_int, x: c_int, y: c_int) { self.shared.on_wheel(wheel, dir, x, y); }
    pub fn on_keyboard(&mut self, c: u8, _x: c_int, _y: c_int) { self.shared.on_keyboard(c); }
    pub fn on_keyboard_up(&mut self, c: u8, _x: c_int, _y: c_int) { self.shared.on_keyboard_up(c); }
    pub fn on_special(&mut self, key: c_int, _x: c_int, _y: c_int) { self.shared.on_special(key, true); }
    pub fn on_special_up(&mut self, key: c_int, _x: c_int, _y: c_int) { self.shared.on_special(key, false); }
}

impl Platform for PlatformGlut {
    fn init(&mut self) -> bool {
        let me = self.me();
        // GLUT state is global: one instance.
        if ACTIVE.compare_exchange(0, me, Ordering::AcqRel, Ordering::Relaxed).is_err() && !self.is_active() {
            return false;
        }
        let glut = self.shared.glut.clone();
        let api = &glut.api;
        // SAFETY (block): GLUT registration calls for the current window.
        unsafe {
            if self.install_callbacks {
                (api.glutReshapeFunc)(Some(cb_reshape));
                (api.glutMotionFunc)(Some(cb_motion));
                (api.glutPassiveMotionFunc)(Some(cb_motion));
                (api.glutMouseFunc)(Some(cb_mouse));
                if let Some(f) = glut.ext.glutMouseWheelFunc {
                    f(Some(cb_wheel));
                }
                if let Some(f) = glut.ext.glutEntryFunc {
                    f(Some(cb_entry));
                }
                (api.glutKeyboardFunc)(Some(cb_keyboard));
                (api.glutKeyboardUpFunc)(Some(cb_keyboard_up));
                (api.glutSpecialFunc)(Some(cb_special));
                (api.glutSpecialUpFunc)(Some(cb_special_up));
            }
            let (w, h) = ((api.glutGet)(GLUT_WINDOW_WIDTH), (api.glutGet)(GLUT_WINDOW_HEIGHT));
            self.shared.display.set(Vec2::new(w as f32, h as f32));
        }
        true
    }

    fn shutdown(&mut self) {
        if !self.is_active() {
            return;
        }
        let glut = self.shared.glut.clone();
        let api = &glut.api;
        if self.install_callbacks {
            // SAFETY: GLUT registration calls (null removes a callback).
            unsafe {
                (api.glutReshapeFunc)(None);
                (api.glutMotionFunc)(None);
                (api.glutPassiveMotionFunc)(None);
                (api.glutMouseFunc)(None);
                if let Some(f) = glut.ext.glutMouseWheelFunc {
                    f(None);
                }
                if let Some(f) = glut.ext.glutEntryFunc {
                    f(None);
                }
                (api.glutKeyboardFunc)(None);
                (api.glutKeyboardUpFunc)(None);
                (api.glutSpecialFunc)(None);
                (api.glutSpecialUpFunc)(None);
            }
        }
        ACTIVE.store(0, Ordering::Release);
    }

    /// Keeps the events gathered so far (the C++ cleared them: see the module notes).
    fn new_frame(&mut self) {}

    /// GLUT delivers events through its main loop (`glutMainLoopEvent`): the
    /// events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        self.out_events.clear();
        self.out_events.append(&mut self.shared.events.borrow_mut());
        &self.out_events
    }

    fn display_size(&self) -> Vec2 { self.shared.display.get() }
    fn framebuffer_scale(&self) -> Vec2 { Vec2::new(1.0, 1.0) }

    fn time_seconds(&self) -> f64 {
        // SAFETY: plain GLUT query.
        f64::from(unsafe { (self.shared.glut.api.glutGet)(GLUT_ELAPSED_TIME) }) / 1000.0
    }

    fn set_cursor(&mut self, cursor: MouseCursor) {
        if !self.may_change_cursor || cursor == self.current_cursor {
            return; // ConfigFlags::NO_MOUSE_CURSOR_CHANGE, or unchanged
        }
        self.current_cursor = cursor;
        let c = match cursor {
            MouseCursor::None => GLUT_CURSOR_NONE,
            MouseCursor::TextInput => GLUT_CURSOR_TEXT,
            MouseCursor::ResizeNS => GLUT_CURSOR_UP_DOWN,
            MouseCursor::ResizeEW => GLUT_CURSOR_LEFT_RIGHT,
            MouseCursor::ResizeNWSE => GLUT_CURSOR_BOTTOM_RIGHT_CORNER,
            MouseCursor::ResizeNESW => GLUT_CURSOR_BOTTOM_LEFT_CORNER,
            MouseCursor::Move => GLUT_CURSOR_CROSSHAIR,
            MouseCursor::Hand => GLUT_CURSOR_INFO,
            MouseCursor::NotAllowed => GLUT_CURSOR_DESTROY,
            MouseCursor::Wait | MouseCursor::Progress => GLUT_CURSOR_WAIT,
            _ => GLUT_CURSOR_LEFT_ARROW,
        };
        // SAFETY: plain GLUT call for the current window.
        unsafe { (self.shared.glut.api.glutSetCursor)(c) };
    }

    /// GLUT has no clipboard: kept in-process (at most 16 MiB).
    fn set_clipboard_text(&mut self, text: &str) {
        let mut end = text.len().min(1 << 24);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.clipboard = text[..end].to_string();
    }

    fn clipboard_text(&mut self) -> String { self.clipboard.clone() }
}

impl Drop for PlatformGlut {
    /// Releases the global slot, so no GLUT callback reaches freed state.
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_and_special_keys_map_like_the_cpp_backend() {
        assert_eq!(map_ascii(b'a'), Key::A);
        assert_eq!(map_ascii(b'Q'), Key::Q);
        assert_eq!(map_ascii(b'7'), Key::Num7);
        assert_eq!(map_ascii(13), Key::Enter);
        assert_eq!(map_ascii(b'+'), Key::KpAdd);
        assert_eq!(map_ascii(200), Key::None);
        assert_eq!(map_special(GLUT_KEY_F12), Key::F12);
        assert_eq!(map_special(GLUT_KEY_ALT_R), Key::RightAlt);
        assert_eq!(map_special(0x6E), Key::None); // GLUT_KEY_BEGIN
    }
}
