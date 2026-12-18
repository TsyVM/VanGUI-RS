//! Android (NDK) platform backend — port of `backends/android/vg_platform_android.vg`.
//!
//! Feed every `AInputEvent` from your native activity's input queue to
//! [`PlatformAndroid::process_event`]; render with OpenGL ES 3 (the OpenGL 3
//! renderer with `use_es3 = true`) or Vulkan.
//!
//! ```ignore
//! let mut platform = PlatformAndroid::new();
//! platform.window = native_window;  platform.init();
//! // input callback:  handled = unsafe { platform.process_event(event) };
//! // each frame:
//! platform.new_frame();
//! let events = platform.poll_events().to_vec();
//! platform.sync_context(&mut ctx);
//! ctx.set_display_size(platform.display_size());
//! ctx.feed_events(&events);
//! ctx.new_frame();  /* ui */  ctx.render();
//! ```
//!
//! Touch: the first finger acts as the left mouse button (mouse source
//! TouchScreen, so scroll-by-drag works); styluses report as Pen; mice /
//! trackpads as Mouse, with buttons and wheel. Text: the NDK has no text input
//! API: show the soft keyboard and forward characters from Java
//! ([`PlatformAndroid::push_char`]) when VanGUI wants text input. The
//! clipboard is kept in-process (the NDK has no clipboard API either).
//!
//! C++ → Rust: the mouse source the C++ backend set on the current context
//! while decoding an event is queued and applied by
//! [`PlatformAndroid::sync_context`]. Fix over C++: input arrives between
//! frames (the looper dispatches it before the frame is drawn), and the C++
//! `new_frame()` clears it, so the documented order (and the C++ example's
//! `draw_frame`) lost every event; here `poll_events()` hands over all events
//! gathered since the previous `poll_events()` and `new_frame()` keeps them.

// The NDK's constant names (AKEYCODE_A, AMOTION_EVENT_ACTION_DOWN...) are kept.
#![allow(non_upper_case_globals)]

use std::time::Instant;

use vangui::core::input_types::{Event, Key, ModFlags, MouseButton};
use vangui::{Context, MouseSource};

use crate::backends::sys::android::*;

/// The C++ `push()` limit.
const MAX_EVENTS: usize = 8192;
/// The C++ "nothing is hovered" position (`-3.4e38f`).
const MOUSE_GONE: f32 = -3.4e38;

/// The Android implementation of `Platform` (`VgPlatformAndroid`).
// Off Android (the unit tests), the Platform impl that reads some fields is compiled out.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct PlatformAndroid {
    /// `ANativeWindow*` (may change on resume: set it again before `new_frame()`).
    pub window: *mut ANativeWindow,
    events: Vec<Event>,
    out_events: Vec<Event>,
    clipboard: String,
    time_base: Instant,
    buttons: [bool; 3],
    pending_source: Option<MouseSource>,
}

impl Default for PlatformAndroid {
    fn default() -> Self { PlatformAndroid::new() }
}

impl PlatformAndroid {
    pub fn new() -> PlatformAndroid {
        PlatformAndroid {
            window: core::ptr::null_mut(),
            events: Vec::new(),
            out_events: Vec::new(),
            clipboard: String::new(),
            time_base: Instant::now(),
            buttons: [false; 3],
            pending_source: None,
        }
    }

    fn push(&mut self, e: Event) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(e);
        }
    }

    fn set_button(&mut self, b: MouseButton, down: bool) {
        let i = b as usize;
        if i >= 3 || self.buttons[i] == down {
            return;
        }
        self.buttons[i] = down;
        self.push(Event::make_mouse_button(b, down));
    }

    /// Characters from the Java side (soft keyboard / InputConnection).
    pub fn push_char(&mut self, codepoint: u32) {
        if codepoint >= 32 && codepoint != 127 {
            self.push(Event::make_char(codepoint));
        }
    }

    /// The context-dependent part of a frame: the mouse source of the last
    /// pointer event (C++ `add_mouse_source_event` during decoding). Call
    /// after `poll_events()`.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        if let Some(s) = self.pending_source.take() {
            ctx.add_mouse_source_event(s);
        }
    }

    /// A key event (C++ `process_event`, `AINPUT_EVENT_TYPE_KEY`): true when VanGUI consumed it.
    pub(crate) fn process_key(&mut self, code: i32, action: i32, meta: i32, repeat_count: i32) -> bool {
        let mut mods = ModFlags::NONE;
        if meta & AMETA_CTRL_ON != 0 {
            mods |= ModFlags::CTRL;
        }
        if meta & AMETA_SHIFT_ON != 0 {
            mods |= ModFlags::SHIFT;
        }
        if meta & AMETA_ALT_ON != 0 {
            mods |= ModFlags::ALT;
        }
        if meta & AMETA_META_ON != 0 {
            mods |= ModFlags::SUPER;
        }
        if action != AKEY_EVENT_ACTION_DOWN && action != AKEY_EVENT_ACTION_UP {
            return false; // MULTIPLE: unsupported
        }
        if repeat_count > 0 && action == AKEY_EVENT_ACTION_DOWN {
            return true; // VanGUI repeats itself
        }
        let k = map_key(code);
        if k == Key::None {
            return false;
        }
        self.push(Event::make_key(k, action == AKEY_EVENT_ACTION_DOWN, mods));
        true
    }

    /// A motion event for one pointer (C++ `process_event`,
    /// `AINPUT_EVENT_TYPE_MOTION`, after the pointer index check): `action` is
    /// already masked; `button_state` and the scroll axes are only read by the
    /// actions that use them.
    pub(crate) fn process_motion(&mut self, action: i32, tool: i32, x: f32, y: f32, button_state: impl FnOnce() -> i32,
                                 scroll: impl FnOnce() -> (f32, f32)) -> bool {
        self.pending_source = Some(match tool {
            AMOTION_EVENT_TOOL_TYPE_MOUSE => MouseSource::Mouse,
            AMOTION_EVENT_TOOL_TYPE_STYLUS | AMOTION_EVENT_TOOL_TYPE_ERASER => MouseSource::Pen,
            _ => MouseSource::TouchScreen,
        });
        match action {
            AMOTION_EVENT_ACTION_DOWN | AMOTION_EVENT_ACTION_UP | AMOTION_EVENT_ACTION_CANCEL => {
                // Fingers / styluses press the left button; mice report BUTTON_PRESS / RELEASE below.
                if tool == AMOTION_EVENT_TOOL_TYPE_FINGER || tool == AMOTION_EVENT_TOOL_TYPE_UNKNOWN || tool == AMOTION_EVENT_TOOL_TYPE_STYLUS {
                    self.push(Event::make_mouse_move(x, y));
                    self.push(Event::make_mouse_button(MouseButton::Left, action == AMOTION_EVENT_ACTION_DOWN));
                    if action != AMOTION_EVENT_ACTION_DOWN && tool == AMOTION_EVENT_TOOL_TYPE_FINGER {
                        self.push(Event::make_mouse_move(MOUSE_GONE, MOUSE_GONE)); // finger lifted: nothing is hovered
                    }
                }
                true
            }
            AMOTION_EVENT_ACTION_BUTTON_PRESS | AMOTION_EVENT_ACTION_BUTTON_RELEASE => {
                let bs = button_state();
                self.push(Event::make_mouse_move(x, y));
                self.set_button(MouseButton::Left, bs & AMOTION_EVENT_BUTTON_PRIMARY != 0);
                self.set_button(MouseButton::Right, bs & AMOTION_EVENT_BUTTON_SECONDARY != 0);
                self.set_button(MouseButton::Middle, bs & AMOTION_EVENT_BUTTON_TERTIARY != 0);
                true
            }
            AMOTION_EVENT_ACTION_HOVER_MOVE | AMOTION_EVENT_ACTION_MOVE => {
                self.push(Event::make_mouse_move(x, y));
                true
            }
            AMOTION_EVENT_ACTION_SCROLL => {
                let (h, v) = scroll();
                self.push(Event::make_mouse_wheel(h, v));
                true
            }
            _ => false,
        }
    }

    /// Returns true when VanGUI consumed the event (the input queue's
    /// `handled` flag).
    ///
    /// # Safety
    /// `e` is a live `AInputEvent*` (from `AInputQueue_getEvent`) or null.
    #[cfg(target_os = "android")]
    pub unsafe fn process_event(&mut self, e: *const AInputEvent) -> bool {
        if e.is_null() {
            return false;
        }
        // SAFETY (block): NDK getters on a live event; the pointer index is
        // checked against the pointer count before any per-pointer read.
        unsafe {
            match AInputEvent_getType(e) {
                AINPUT_EVENT_TYPE_KEY => self.process_key(AKeyEvent_getKeyCode(e), AKeyEvent_getAction(e), AKeyEvent_getMetaState(e),
                                                          AKeyEvent_getRepeatCount(e)),
                AINPUT_EVENT_TYPE_MOTION => {
                    let action = AMotionEvent_getAction(e);
                    let pointer = ((action & AMOTION_EVENT_ACTION_POINTER_INDEX_MASK) >> AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT) as usize;
                    if pointer >= AMotionEvent_getPointerCount(e) {
                        return false;
                    }
                    let tool = AMotionEvent_getToolType(e, pointer);
                    let (x, y) = (AMotionEvent_getX(e, pointer), AMotionEvent_getY(e, pointer));
                    self.process_motion(action & AMOTION_EVENT_ACTION_MASK, tool, x, y, || AMotionEvent_getButtonState(e), || {
                        (AMotionEvent_getAxisValue(e, AMOTION_EVENT_AXIS_HSCROLL, pointer), AMotionEvent_getAxisValue(e, AMOTION_EVENT_AXIS_VSCROLL, pointer))
                    })
                }
                _ => false,
            }
        }
    }
}

#[cfg(target_os = "android")]
impl vangui::platform::Platform for PlatformAndroid {
    fn init(&mut self) -> bool {
        self.time_base = Instant::now();
        true
    }

    fn shutdown(&mut self) { self.events.clear(); }

    fn new_frame(&mut self) {}

    /// The events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        self.out_events.clear();
        self.out_events.append(&mut self.events);
        &self.out_events
    }

    fn display_size(&self) -> vangui::Vec2 {
        if self.window.is_null() {
            return vangui::Vec2::default();
        }
        // SAFETY: the application's live native window.
        unsafe { vangui::Vec2::new(ANativeWindow_getWidth(self.window) as f32, ANativeWindow_getHeight(self.window) as f32) }
    }

    /// `ANativeWindow` sizes are already pixels.
    fn framebuffer_scale(&self) -> vangui::Vec2 { vangui::Vec2::new(1.0, 1.0) }

    fn time_seconds(&self) -> f64 { self.time_base.elapsed().as_secs_f64() }

    /// No cursor shapes on Android.
    fn set_cursor(&mut self, _cursor: vangui::MouseCursor) {}

    fn set_clipboard_text(&mut self, text: &str) {
        // At most 16 MiB, cut at a character boundary.
        let mut end = text.len().min(1 << 24);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.clipboard = text[..end].to_owned();
    }

    fn clipboard_text(&mut self) -> String { self.clipboard.clone() }
}

fn key_offset(base: Key, off: i32) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

/// Android key code → VanGUI key (C++ `map_key`).
pub(crate) fn map_key(k: i32) -> Key {
    if (AKEYCODE_A..=AKEYCODE_Z).contains(&k) {
        return key_offset(Key::A, k - AKEYCODE_A);
    }
    if (AKEYCODE_0..=AKEYCODE_9).contains(&k) {
        return key_offset(Key::Num0, k - AKEYCODE_0);
    }
    if (AKEYCODE_NUMPAD_0..=AKEYCODE_NUMPAD_9).contains(&k) {
        return key_offset(Key::Kp0, k - AKEYCODE_NUMPAD_0);
    }
    if (AKEYCODE_F1..=AKEYCODE_F12).contains(&k) {
        return key_offset(Key::F1, k - AKEYCODE_F1);
    }
    match k {
        AKEYCODE_TAB => Key::Tab,
        AKEYCODE_DPAD_LEFT => Key::LeftArrow,
        AKEYCODE_DPAD_RIGHT => Key::RightArrow,
        AKEYCODE_DPAD_UP => Key::UpArrow,
        AKEYCODE_DPAD_DOWN => Key::DownArrow,
        AKEYCODE_PAGE_UP => Key::PageUp,
        AKEYCODE_PAGE_DOWN => Key::PageDown,
        AKEYCODE_MOVE_HOME => Key::Home,
        AKEYCODE_MOVE_END => Key::End,
        AKEYCODE_INSERT => Key::Insert,
        AKEYCODE_FORWARD_DEL => Key::Delete,
        AKEYCODE_DEL => Key::Backspace,
        AKEYCODE_SPACE => Key::Space,
        AKEYCODE_ENTER => Key::Enter,
        AKEYCODE_ESCAPE => Key::Escape,
        AKEYCODE_BACK => Key::Escape,
        AKEYCODE_FORWARD => Key::AppForward,
        AKEYCODE_APOSTROPHE => Key::Apostrophe,
        AKEYCODE_COMMA => Key::Comma,
        AKEYCODE_MINUS => Key::Minus,
        AKEYCODE_PERIOD => Key::Period,
        AKEYCODE_SLASH => Key::Slash,
        AKEYCODE_SEMICOLON => Key::Semicolon,
        AKEYCODE_EQUALS => Key::Equal,
        AKEYCODE_LEFT_BRACKET => Key::LeftBracket,
        AKEYCODE_BACKSLASH => Key::Backslash,
        AKEYCODE_RIGHT_BRACKET => Key::RightBracket,
        AKEYCODE_GRAVE => Key::GraveAccent,
        AKEYCODE_CAPS_LOCK => Key::CapsLock,
        AKEYCODE_SCROLL_LOCK => Key::ScrollLock,
        AKEYCODE_NUM_LOCK => Key::NumLock,
        AKEYCODE_SYSRQ => Key::PrintScreen,
        AKEYCODE_BREAK => Key::Pause,
        AKEYCODE_NUMPAD_DOT => Key::KpDecimal,
        AKEYCODE_NUMPAD_DIVIDE => Key::KpDivide,
        AKEYCODE_NUMPAD_MULTIPLY => Key::KpMultiply,
        AKEYCODE_NUMPAD_SUBTRACT => Key::KpSubtract,
        AKEYCODE_NUMPAD_ADD => Key::KpAdd,
        AKEYCODE_NUMPAD_ENTER => Key::KpEnter,
        AKEYCODE_NUMPAD_EQUALS => Key::KpEqual,
        AKEYCODE_CTRL_LEFT => Key::LeftControl,
        AKEYCODE_SHIFT_LEFT => Key::LeftShift,
        AKEYCODE_ALT_LEFT => Key::LeftAlt,
        AKEYCODE_META_LEFT => Key::LeftSuper,
        AKEYCODE_CTRL_RIGHT => Key::RightControl,
        AKEYCODE_SHIFT_RIGHT => Key::RightShift,
        AKEYCODE_ALT_RIGHT => Key::RightAlt,
        AKEYCODE_META_RIGHT => Key::RightSuper,
        AKEYCODE_MENU => Key::Menu,
        _ => Key::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangui::core::input_types::EventType;

    #[test]
    fn keys_map_like_the_cpp_backend() {
        assert_eq!(map_key(AKEYCODE_A), Key::A);
        assert_eq!(map_key(AKEYCODE_Z), Key::Z);
        assert_eq!(map_key(AKEYCODE_0 + 3), Key::Num3);
        assert_eq!(map_key(AKEYCODE_NUMPAD_9), Key::Kp9);
        assert_eq!(map_key(AKEYCODE_F12), Key::F12);
        assert_eq!(map_key(AKEYCODE_BACK), Key::Escape);
        assert_eq!(map_key(AKEYCODE_DEL), Key::Backspace);
        assert_eq!(map_key(AKEYCODE_FORWARD_DEL), Key::Delete);
        assert_eq!(map_key(3), Key::None); // AKEYCODE_HOME (the system's)
    }

    #[test]
    fn key_events_like_the_cpp_backend() {
        let mut p = PlatformAndroid::new();
        assert!(p.process_key(AKEYCODE_S, AKEY_EVENT_ACTION_DOWN, AMETA_CTRL_ON | AMETA_SHIFT_ON, 0));
        assert!(p.process_key(AKEYCODE_S, AKEY_EVENT_ACTION_DOWN, 0, 2)); // a repeat: consumed, no event
        assert!(!p.process_key(AKEYCODE_S, AKEY_EVENT_ACTION_MULTIPLE, 0, 0));
        assert!(!p.process_key(3, AKEY_EVENT_ACTION_DOWN, 0, 0)); // unmapped
        assert_eq!(p.events.len(), 1);
        assert_eq!(p.events[0].kind, EventType::KeyDown);
        assert_eq!(p.events[0].key, Key::S);
        assert_eq!(p.events[0].mods, ModFlags::CTRL | ModFlags::SHIFT);
        p.push_char(0x7F);
        p.push_char(u32::from('é'));
        assert_eq!(p.events.len(), 2);
    }

    const AKEYCODE_S: i32 = AKEYCODE_A + 18;

    #[test]
    fn touch_mouse_and_scroll_like_the_cpp_backend() {
        let mut p = PlatformAndroid::new();
        let no_buttons = || -> i32 { unreachable!() };
        let no_scroll = || -> (f32, f32) { unreachable!() };
        // A finger: move + press, then release + move away.
        assert!(p.process_motion(AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_TOOL_TYPE_FINGER, 10.0, 20.0, no_buttons, no_scroll));
        assert!(p.process_motion(AMOTION_EVENT_ACTION_UP, AMOTION_EVENT_TOOL_TYPE_FINGER, 11.0, 21.0, no_buttons, no_scroll));
        let kinds: Vec<EventType> = p.events.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![EventType::MouseMove, EventType::MouseDown, EventType::MouseMove, EventType::MouseUp, EventType::MouseMove]);
        assert_eq!(p.events[4].pos.x, MOUSE_GONE);
        assert_eq!(p.pending_source, Some(MouseSource::TouchScreen));
        p.events.clear();
        // A mouse: DOWN reports nothing; buttons come with BUTTON_PRESS, once per change.
        assert!(p.process_motion(AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_TOOL_TYPE_MOUSE, 5.0, 5.0, no_buttons, no_scroll));
        assert!(p.events.is_empty());
        assert!(p.process_motion(AMOTION_EVENT_ACTION_BUTTON_PRESS, AMOTION_EVENT_TOOL_TYPE_MOUSE, 5.0, 5.0,
                                 || AMOTION_EVENT_BUTTON_PRIMARY | AMOTION_EVENT_BUTTON_SECONDARY, no_scroll));
        assert!(p.process_motion(AMOTION_EVENT_ACTION_BUTTON_PRESS, AMOTION_EVENT_TOOL_TYPE_MOUSE, 5.0, 5.0,
                                 || AMOTION_EVENT_BUTTON_PRIMARY | AMOTION_EVENT_BUTTON_SECONDARY, no_scroll));
        let downs = p.events.iter().filter(|e| e.kind == EventType::MouseDown).count();
        assert_eq!(downs, 2);
        assert_eq!(p.pending_source, Some(MouseSource::Mouse));
        p.events.clear();
        assert!(p.process_motion(AMOTION_EVENT_ACTION_SCROLL, AMOTION_EVENT_TOOL_TYPE_MOUSE, 0.0, 0.0, no_buttons, || (1.5, -2.0)));
        assert_eq!(p.events[0].kind, EventType::MouseWheel);
        assert!(!p.process_motion(AMOTION_EVENT_ACTION_OUTSIDE, AMOTION_EVENT_TOOL_TYPE_FINGER, 0.0, 0.0, no_buttons, no_scroll));
        // A stylus is a pen and presses the left button.
        p.events.clear();
        assert!(p.process_motion(AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_TOOL_TYPE_STYLUS, 1.0, 1.0, no_buttons, no_scroll));
        assert_eq!(p.events.len(), 2);
        assert_eq!(p.pending_source, Some(MouseSource::Pen));
        // The source reaches the context through sync_context().
        let mut ctx = Context::new();
        p.sync_context(&mut ctx);
        assert_eq!(p.pending_source, None);
    }
}
