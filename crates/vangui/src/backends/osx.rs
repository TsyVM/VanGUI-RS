//! macOS (Cocoa) platform backend — port of `backends/osx/vg_platform_osx.h` /
//! `vg_platform_osx.mm`.
//!
//! ```ignore
//! let mut platform = PlatformOsx::new();
//! platform.view = my_nsview;                  // the NSView VanGUI draws in
//! platform.init();
//! // each frame (the application's run loop delivers the events in between):
//! platform.new_frame();
//! let events = platform.poll_events().to_vec();
//! platform.sync_context(&mut ctx);
//! ctx.set_display_size(platform.display_size());
//! ctx.set_framebuffer_scale(platform.framebuffer_scale());
//! ctx.feed_events(&events);
//! ctx.new_frame();  /* ui */  ctx.render();
//! platform.set_cursor(ctx.mouse_cursor());
//! platform.update_text_input(ctx.want_text_input(), ime_x, ime_y);
//! ```
//!
//! Input: a local `NSEvent` monitor captures mouse / scroll / modifier events
//! for the view's window; keys and text (including IME composition results)
//! arrive through an `NSTextInputClient` responder added to the view; game
//! controllers through GameController. Link Cocoa and GameController
//! (done by `sys::appkit`). Pair with the Metal or OpenGL renderer.
//!
//! C++ → Rust: the Objective-C classes (`VgKeyEventResponder`,
//! `VgAppObserver`) are registered at run time (as `VanGUIRsKeyEventResponder`
//! / `VanGUIRsAppObserver`), the event-monitor block is a hand-built block
//! literal, and ARC's work is explicit retain / release (`sys::objc`). What the
//! C++ backend read or wrote through the current context (`want_capture_*`
//! for the responder's "consumed" answer, `NoMouseCursorChange`, the pen mouse
//! source) goes through [`PlatformOsx::sync_context`].
//!
//! Fix over C++: events arrive between frames (from the run loop), and the C++
//! `new_frame()` clears them, so the documented order (`new_frame()`, then
//! `poll_events()`) lost every one; here `poll_events()` hands over all events
//! gathered since the previous `poll_events()` and `new_frame()` keeps them.
//! Optional GameController inputs are probed with `respondsToSelector:` first
//! (C++ calls them unconditionally, which throws on systems without them).

// The SDK's constant names (kVK_ANSI_A, NSEventTypeKeyDown...) are kept.
#![allow(non_upper_case_globals)]

use vangui::core::input_types::{Event, GamepadAxis, GamepadButton, Key, ModFlags, GAMEPAD_AXIS_COUNT, GAMEPAD_BUTTON_COUNT};

use crate::backends::sys::appkit::*;

/// The C++ `push()` limit.
const MAX_EVENTS: usize = 8192;

fn push_capped(events: &mut Vec<Event>, e: Event) {
    if events.len() < MAX_EVENTS {
        events.push(e);
    }
}

// ---------------------------------------------------------------------------
// Platform-independent logic (unit-tested on every target)
// ---------------------------------------------------------------------------

/// Carbon virtual key code → VanGUI key (C++ `Impl::map_key`).
pub(crate) fn map_key(kc: u16) -> Key {
    match kc {
        kVK_ANSI_A => Key::A,
        kVK_ANSI_B => Key::B,
        kVK_ANSI_C => Key::C,
        kVK_ANSI_D => Key::D,
        kVK_ANSI_E => Key::E,
        kVK_ANSI_F => Key::F,
        kVK_ANSI_G => Key::G,
        kVK_ANSI_H => Key::H,
        kVK_ANSI_I => Key::I,
        kVK_ANSI_J => Key::J,
        kVK_ANSI_K => Key::K,
        kVK_ANSI_L => Key::L,
        kVK_ANSI_M => Key::M,
        kVK_ANSI_N => Key::N,
        kVK_ANSI_O => Key::O,
        kVK_ANSI_P => Key::P,
        kVK_ANSI_Q => Key::Q,
        kVK_ANSI_R => Key::R,
        kVK_ANSI_S => Key::S,
        kVK_ANSI_T => Key::T,
        kVK_ANSI_U => Key::U,
        kVK_ANSI_V => Key::V,
        kVK_ANSI_W => Key::W,
        kVK_ANSI_X => Key::X,
        kVK_ANSI_Y => Key::Y,
        kVK_ANSI_Z => Key::Z,
        kVK_ANSI_0 => Key::Num0,
        kVK_ANSI_1 => Key::Num1,
        kVK_ANSI_2 => Key::Num2,
        kVK_ANSI_3 => Key::Num3,
        kVK_ANSI_4 => Key::Num4,
        kVK_ANSI_5 => Key::Num5,
        kVK_ANSI_6 => Key::Num6,
        kVK_ANSI_7 => Key::Num7,
        kVK_ANSI_8 => Key::Num8,
        kVK_ANSI_9 => Key::Num9,
        kVK_ANSI_Equal => Key::Equal,
        kVK_ANSI_Minus => Key::Minus,
        kVK_ANSI_RightBracket => Key::RightBracket,
        kVK_ANSI_LeftBracket => Key::LeftBracket,
        kVK_ANSI_Quote => Key::Apostrophe,
        kVK_ANSI_Semicolon => Key::Semicolon,
        kVK_ANSI_Backslash => Key::Backslash,
        kVK_ANSI_Comma => Key::Comma,
        kVK_ANSI_Slash => Key::Slash,
        kVK_ANSI_Period => Key::Period,
        kVK_ANSI_Grave => Key::GraveAccent,
        kVK_ANSI_KeypadDecimal => Key::KpDecimal,
        kVK_ANSI_KeypadMultiply => Key::KpMultiply,
        kVK_ANSI_KeypadPlus => Key::KpAdd,
        kVK_ANSI_KeypadClear => Key::NumLock,
        kVK_ANSI_KeypadDivide => Key::KpDivide,
        kVK_ANSI_KeypadEnter => Key::KpEnter,
        kVK_ANSI_KeypadMinus => Key::KpSubtract,
        kVK_ANSI_KeypadEquals => Key::KpEqual,
        kVK_ANSI_Keypad0 => Key::Kp0,
        kVK_ANSI_Keypad1 => Key::Kp1,
        kVK_ANSI_Keypad2 => Key::Kp2,
        kVK_ANSI_Keypad3 => Key::Kp3,
        kVK_ANSI_Keypad4 => Key::Kp4,
        kVK_ANSI_Keypad5 => Key::Kp5,
        kVK_ANSI_Keypad6 => Key::Kp6,
        kVK_ANSI_Keypad7 => Key::Kp7,
        kVK_ANSI_Keypad8 => Key::Kp8,
        kVK_ANSI_Keypad9 => Key::Kp9,
        kVK_Return => Key::Enter,
        kVK_Tab => Key::Tab,
        kVK_Space => Key::Space,
        kVK_Delete => Key::Backspace,
        kVK_Escape => Key::Escape,
        kVK_CapsLock => Key::CapsLock,
        kVK_Control => Key::LeftControl,
        kVK_Shift => Key::LeftShift,
        kVK_Option => Key::LeftAlt,
        kVK_Command => Key::LeftSuper,
        kVK_RightControl => Key::RightControl,
        kVK_RightShift => Key::RightShift,
        kVK_RightOption => Key::RightAlt,
        kVK_RightCommand => Key::RightSuper,
        kVK_F1 => Key::F1,
        kVK_F2 => Key::F2,
        kVK_F3 => Key::F3,
        kVK_F4 => Key::F4,
        kVK_F5 => Key::F5,
        kVK_F6 => Key::F6,
        kVK_F7 => Key::F7,
        kVK_F8 => Key::F8,
        kVK_F9 => Key::F9,
        kVK_F10 => Key::F10,
        kVK_F11 => Key::F11,
        kVK_F12 => Key::F12,
        kVK_F13 => Key::F13,
        kVK_F14 => Key::F14,
        kVK_F15 => Key::F15,
        kVK_F16 => Key::F16,
        kVK_F17 => Key::F17,
        kVK_F18 => Key::F18,
        kVK_F19 => Key::F19,
        kVK_F20 => Key::F20,
        kVK_ISO_Section => Key::Oem102,
        0x6E => Key::Menu,
        kVK_Help => Key::Insert,
        kVK_Home => Key::Home,
        kVK_PageUp => Key::PageUp,
        kVK_ForwardDelete => Key::Delete,
        kVK_End => Key::End,
        kVK_PageDown => Key::PageDown,
        kVK_LeftArrow => Key::LeftArrow,
        kVK_RightArrow => Key::RightArrow,
        kVK_DownArrow => Key::DownArrow,
        kVK_UpArrow => Key::UpArrow,
        _ => Key::None,
    }
}

/// `NSEventModifierFlags` → VanGUI modifiers (C++ `Impl::mods`).
pub(crate) fn mods(f: NSUInteger) -> ModFlags {
    let mut m = ModFlags::NONE;
    if f & NSEventModifierFlagShift != 0 {
        m |= ModFlags::SHIFT;
    }
    if f & NSEventModifierFlagControl != 0 {
        m |= ModFlags::CTRL;
    }
    if f & NSEventModifierFlagOption != 0 {
        m |= ModFlags::ALT;
    }
    if f & NSEventModifierFlagCommand != 0 {
        m |= ModFlags::SUPER;
    }
    m
}

/// The device-dependent modifier bit of a modifier key ("flags changed" only
/// says that some modifier changed; this bit tells whether this key is down).
pub(crate) fn flags_changed_mask(k: Key) -> Option<NSUInteger> {
    Some(match k {
        Key::LeftControl => 0x0001,
        Key::RightControl => 0x2000,
        Key::LeftShift => 0x0002,
        Key::RightShift => 0x0004,
        Key::LeftSuper => 0x0008,
        Key::RightSuper => 0x0010,
        Key::LeftAlt => 0x0020,
        Key::RightAlt => 0x0040,
        _ => return None,
    })
}

/// Scroll deltas in lines: trackpads report pixels (×0.01), wheels lines (×0.1).
pub(crate) fn scroll_lines(dx: f64, dy: f64, precise: bool) -> (f64, f64) {
    if precise { (dx * 0.01, dy * 0.01) } else { (dx * 0.1, dy * 0.1) }
}

/// `insertText:` → code points: `units` holds the string's first UTF-16 units
/// (at least `min(len, 257)`), `len` its length. At most 256 units are read
/// (a surrogate pair started at unit 255 is completed); control characters
/// and DEL are dropped (C++ `insertText:replacementRange:`).
pub(crate) fn insert_text_codepoints(units: &[u16], len: usize, mut push: impl FnMut(u32)) {
    let mut i = 0usize;
    while i < len && i < 256 {
        let mut c = u32::from(units[i]);
        if (0xD800..=0xDBFF).contains(&c) && i + 1 < len {
            let lo = u32::from(units[i + 1]);
            if (0xDC00..=0xDFFF).contains(&lo) {
                c = 0x10000 + ((c - 0xD800) << 10) + (lo - 0xDC00);
                i += 1;
            }
        }
        if c >= 32 && c != 127 {
            push(c);
        }
        i += 1;
    }
}

/// One reading of the extended gamepad (C++ `poll_gamepad` reads properties
/// directly): the buttons present, in the C++ order, and the axes in VanGUI
/// order (sticks +y down).
pub(crate) struct PadSnapshot {
    pub buttons: Vec<(GamepadButton, bool)>,
    pub axes: [f32; GAMEPAD_AXIS_COUNT],
}

/// Gamepad change detection (C++ `pad_connected`, `pad_buttons`, `pad_axes`).
#[derive(Default)]
pub(crate) struct PadState {
    connected: bool,
    buttons: [bool; GAMEPAD_BUTTON_COUNT],
    axes: [f32; GAMEPAD_AXIS_COUNT],
}

const AXES: [GamepadAxis; GAMEPAD_AXIS_COUNT] =
    [GamepadAxis::LeftX, GamepadAxis::LeftY, GamepadAxis::RightX, GamepadAxis::RightY, GamepadAxis::LeftTrigger, GamepadAxis::RightTrigger];

impl PadState {
    /// Events for what changed since the last reading (`None` = no gamepad).
    pub(crate) fn update(&mut self, snap: Option<&PadSnapshot>, events: &mut Vec<Event>) {
        let Some(s) = snap else {
            if self.connected {
                self.connected = false;
                push_capped(events, Event::make_gamepad_connected(false, 0));
            }
            return;
        };
        if !self.connected {
            self.connected = true;
            self.buttons = [false; GAMEPAD_BUTTON_COUNT];
            self.axes = [0.0; GAMEPAD_AXIS_COUNT];
            push_capped(events, Event::make_gamepad_connected(true, 0));
        }
        for &(b, down) in &s.buttons {
            let i = b as usize;
            if self.buttons[i] == down {
                continue;
            }
            self.buttons[i] = down;
            push_capped(events, Event::make_gamepad_button(b, down));
        }
        for (i, &v) in s.axes.iter().enumerate() {
            if v == self.axes[i] {
                continue;
            }
            self.axes[i] = v;
            push_capped(events, Event::make_gamepad_axis(AXES[i], v.clamp(-1.0, 1.0)));
        }
    }
}

// ---------------------------------------------------------------------------
// Cocoa
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
pub use cocoa::PlatformOsx;

#[cfg(target_os = "macos")]
mod cocoa {
    use core::ffi::{c_void, CStr};
    use std::cell::{Cell, RefCell};
    use std::sync::OnceLock;
    use std::time::Instant;

    use vangui::core::flags::ConfigFlags;
    use vangui::core::input_types::{Event, GamepadButton, Key, MouseButton, MouseCursor, GAMEPAD_AXIS_COUNT};
    use vangui::platform::Platform;
    use vangui::{Context, MouseSource, Vec2};

    use super::{flags_changed_mask, insert_text_codepoints, map_key, mods, push_capped, scroll_lines, PadSnapshot, PadState};
    use crate::backends::sys::appkit::*;
    use crate::backends::sys::objc::{self, autoreleasepool, class, is_yes, sel, BlockDescriptor, Class, ClassBuilder, GlobalBlock, Imp, NSInteger, Sel,
                           WeakRef, BOOL, NO, YES};
    use crate::{msg_send, msg_send_stret, msg_send_super};

    const CURSOR_COUNT: usize = 12;
    const OWNER_IVAR: &CStr = c"vg_owner";

    /// What the Objective-C callbacks reach (heap, stable address; its pointer
    /// is stored in the responder / observer ivars and the monitor block).
    struct Shared {
        view: WeakRef,
        events: RefCell<Vec<Event>>,
        capture_mouse: Cell<bool>,
        capture_keyboard: Cell<bool>,
        pen: Cell<bool>,
        ime_rect: Cell<CGRect>,
    }

    impl Shared {
        fn push(&self, e: Event) {
            if let Ok(mut ev) = self.events.try_borrow_mut() {
                push_capped(&mut ev, e);
            }
        }

        /// C++ `Impl::handle`: true when VanGUI consumed the event.
        unsafe fn handle(&self, event: Id) -> bool {
            let v = self.view.load_retained();
            if v.is_null() {
                return false;
            }
            // SAFETY: a live view (retained above, released below) and event.
            let r = unsafe { self.handle_in(event, v) };
            // SAFETY: the reference loaded above.
            unsafe { objc::release(v) };
            r
        }

        unsafe fn handle_in(&self, event: Id, v: Id) -> bool {
            // SAFETY (block): messages to a live event and view.
            unsafe {
                if msg_send!(event, sel(c"window") => Id) != msg_send!(v, sel(c"window") => Id) {
                    return false;
                }
                let t = msg_send!(event, sel(c"type") => NSUInteger);
                match t {
                    NSEventTypeLeftMouseDown | NSEventTypeRightMouseDown | NSEventTypeOtherMouseDown | NSEventTypeLeftMouseUp
                    | NSEventTypeRightMouseUp | NSEventTypeOtherMouseUp => {
                        let b = msg_send!(event, sel(c"buttonNumber") => NSInteger);
                        if !(0..=4).contains(&b) {
                            return false;
                        }
                        self.push_mouse_pos(event, v);
                        let down = matches!(t, NSEventTypeLeftMouseDown | NSEventTypeRightMouseDown | NSEventTypeOtherMouseDown);
                        if let Some(button) = MouseButton::from_index(b as usize) {
                            self.push(Event::make_mouse_button(button, down));
                        }
                        self.capture_mouse.get()
                    }
                    NSEventTypeMouseMoved | NSEventTypeLeftMouseDragged | NSEventTypeRightMouseDragged | NSEventTypeOtherMouseDragged => {
                        self.push_mouse_pos(event, v);
                        self.capture_mouse.get()
                    }
                    NSEventTypeScrollWheel => {
                        if msg_send!(event, sel(c"phase") => NSUInteger) == NSEventPhaseCancelled {
                            return false;
                        }
                        let dx = msg_send!(event, sel(c"scrollingDeltaX") => CGFloat);
                        let dy = msg_send!(event, sel(c"scrollingDeltaY") => CGFloat);
                        let precise = is_yes(msg_send!(event, sel(c"hasPreciseScrollingDeltas") => BOOL));
                        let (dx, dy) = scroll_lines(dx, dy, precise);
                        if dx != 0.0 || dy != 0.0 {
                            self.push(Event::make_mouse_wheel(dx as f32, dy as f32));
                        }
                        self.capture_mouse.get()
                    }
                    NSEventTypeKeyDown | NSEventTypeKeyUp => {
                        if is_yes(msg_send!(event, sel(c"isARepeat") => BOOL)) {
                            return self.capture_keyboard.get();
                        }
                        let k = map_key(msg_send!(event, sel(c"keyCode") => u16));
                        if k != Key::None {
                            let m = mods(msg_send!(event, sel(c"modifierFlags") => NSUInteger));
                            self.push(Event::make_key(k, t == NSEventTypeKeyDown, m));
                        }
                        self.capture_keyboard.get()
                    }
                    NSEventTypeFlagsChanged => {
                        // Modifier keys only report "flags changed": derive up / down from the device-specific bits.
                        let k = map_key(msg_send!(event, sel(c"keyCode") => u16));
                        let Some(mask) = flags_changed_mask(k) else { return false };
                        let flags = msg_send!(event, sel(c"modifierFlags") => NSUInteger);
                        self.push(Event::make_key(k, flags & mask != 0, mods(flags)));
                        self.capture_keyboard.get()
                    }
                    _ => false,
                }
            }
        }

        unsafe fn push_mouse_pos(&self, event: Id, v: Id) {
            // SAFETY (block): messages to a live event and view; NSPoint
            // (16 bytes) comes back in registers on both architectures.
            unsafe {
                let mut p = msg_send!(event, sel(c"locationInWindow") => CGPoint);
                if msg_send!(event, sel(c"window") => Id).is_null() {
                    let w = msg_send!(v, sel(c"window") => Id);
                    p = msg_send!(w, sel(c"convertPointFromScreen:"), p; CGPoint => CGPoint);
                }
                p = msg_send!(v, sel(c"convertPoint:fromView:"), p; CGPoint, core::ptr::null_mut::<c_void>(); Id => CGPoint);
                if !is_yes(msg_send!(v, sel(c"isFlipped") => BOOL)) {
                    let bounds = msg_send_stret!(v, sel(c"bounds") => CGRect);
                    p.y = bounds.size.height - p.y;
                }
                if msg_send!(event, sel(c"subtype") => i16) == NSEventSubtypeTabletPoint {
                    self.pen.set(true); // C++ add_mouse_source_event(Pen), applied by sync_context()
                }
                self.push(Event::make_mouse_move(p.x as f32, p.y as f32));
            }
        }
    }

    /// The `Shared` behind an object's `vg_owner` ivar (None once shut down).
    unsafe fn owner<'a>(this: Id) -> Option<&'a Shared> {
        // SAFETY: `this` is an instance of one of our classes (which have the ivar);
        // the pointer is a live Shared or null (cleared by shutdown()).
        unsafe {
            let slot = objc::ivar_slot(this, OWNER_IVAR);
            if slot.is_null() { None } else { (*slot as *const Shared).as_ref() }
        }
    }

    unsafe fn set_owner(this: Id, shared: *const Shared) {
        // SAFETY: `this` is an instance of one of our classes.
        unsafe {
            let slot = objc::ivar_slot(this, OWNER_IVAR);
            if !slot.is_null() {
                *slot = shared as *mut c_void;
            }
        }
    }

    // -- VanGUIRsKeyEventResponder : NSView <NSTextInputClient> ------------------

    fn responder_class() -> Class {
        static CLS: OnceLock<usize> = OnceLock::new();
        *CLS.get_or_init(|| {
            let name = c"VanGUIRsKeyEventResponder";
            // SAFETY: the superclass comes from the runtime (or is null).
            let Some(mut b) = (unsafe { ClassBuilder::new(name, class(c"NSView")) }) else { return class(name) as usize };
            // `BOOL` is `B` (bool) on arm64, `c` (signed char) on x86-64.
            #[cfg(target_arch = "aarch64")]
            let enc_bool = c"B@:";
            #[cfg(not(target_arch = "aarch64"))]
            let enc_bool = c"c@:";
            b.pointer_ivar(OWNER_IVAR).protocol(c"NSTextInputClient");
            // SAFETY (block): each IMP has the C signature its encoding describes.
            unsafe {
                b.method(c"viewDidMoveToWindow", imp(view_did_move_to_window as unsafe extern "C" fn(Id, Sel)), c"v@:")
                    .method(c"acceptsFirstResponder", imp(yes as unsafe extern "C" fn(Id, Sel) -> BOOL), enc_bool)
                    .method(c"keyDown:", imp(key_down as unsafe extern "C" fn(Id, Sel, Id)), c"v@:@")
                    .method(c"keyUp:", imp(key_up as unsafe extern "C" fn(Id, Sel, Id)), c"v@:@")
                    .method(c"insertText:replacementRange:", imp(insert_text as unsafe extern "C" fn(Id, Sel, Id, NSRange)), c"v@:@{_NSRange=QQ}")
                    .method(c"doCommandBySelector:", imp(do_command as unsafe extern "C" fn(Id, Sel, Sel)), c"v@::")
                    .method(c"attributedSubstringForProposedRange:actualRange:",
                            imp(attributed_substring as unsafe extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> Id), c"@@:{_NSRange=QQ}^{_NSRange=QQ}")
                    .method(c"characterIndexForPoint:", imp(character_index as unsafe extern "C" fn(Id, Sel, CGPoint) -> NSUInteger),
                            c"Q@:{CGPoint=dd}")
                    .method(c"firstRectForCharacterRange:actualRange:",
                            imp(first_rect as unsafe extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> CGRect),
                            c"{CGRect={CGPoint=dd}{CGSize=dd}}@:{_NSRange=QQ}^{_NSRange=QQ}")
                    .method(c"hasMarkedText", imp(no as unsafe extern "C" fn(Id, Sel) -> BOOL), enc_bool)
                    .method(c"markedRange", imp(not_found_range as unsafe extern "C" fn(Id, Sel) -> NSRange), c"{_NSRange=QQ}@:")
                    .method(c"selectedRange", imp(not_found_range as unsafe extern "C" fn(Id, Sel) -> NSRange), c"{_NSRange=QQ}@:")
                    .method(c"setMarkedText:selectedRange:replacementRange:",
                            imp(set_marked_text as unsafe extern "C" fn(Id, Sel, Id, NSRange, NSRange)), c"v@:@{_NSRange=QQ}{_NSRange=QQ}")
                    .method(c"unmarkText", imp(nothing as unsafe extern "C" fn(Id, Sel)), c"v@:")
                    .method(c"validAttributesForMarkedText", imp(empty_array as unsafe extern "C" fn(Id, Sel) -> Id), c"@@:");
            }
            b.register() as usize
        }) as Class
    }

    /// An IMP of any signature as `Imp`.
    fn imp<F: Copy>(f: F) -> Imp {
        debug_assert_eq!(core::mem::size_of::<F>(), core::mem::size_of::<Imp>());
        // SAFETY: `F` is an `unsafe extern "C" fn` pointer (the call sites pass one).
        unsafe { core::mem::transmute_copy(&f) }
    }

    unsafe extern "C" fn view_did_move_to_window(this: Id, _cmd: Sel) {
        // SAFETY: AppKit calls this on our live view.
        unsafe {
            let w = msg_send!(this, sel(c"window") => Id);
            if !w.is_null() {
                msg_send!(w, sel(c"makeFirstResponder:"), this; Id => BOOL);
            }
        }
    }
    unsafe extern "C" fn yes(_this: Id, _cmd: Sel) -> BOOL { YES }
    unsafe extern "C" fn no(_this: Id, _cmd: Sel) -> BOOL { NO }
    unsafe extern "C" fn nothing(_this: Id, _cmd: Sel) {}

    unsafe extern "C" fn key_down(this: Id, cmd: Sel, event: Id) {
        // SAFETY: AppKit calls this on our live view with a live event.
        unsafe {
            let consumed = owner(this).is_some_and(|o| o.handle(event));
            if !consumed {
                msg_send_super!(this, responder_class(), cmd, event; Id => ());
            }
            // Produces insertText: for printable input / IME results.
            let array = msg_send!(class(c"NSArray"), sel(c"arrayWithObject:"), event; Id => Id);
            msg_send!(this, sel(c"interpretKeyEvents:"), array; Id => ());
        }
    }

    unsafe extern "C" fn key_up(this: Id, cmd: Sel, event: Id) {
        // SAFETY: as above.
        unsafe {
            let consumed = owner(this).is_some_and(|o| o.handle(event));
            if !consumed {
                msg_send_super!(this, responder_class(), cmd, event; Id => ());
            }
        }
    }

    unsafe extern "C" fn insert_text(this: Id, _cmd: Sel, string: Id, _replacement: NSRange) {
        // SAFETY: AppKit passes an NSString or NSAttributedString.
        unsafe {
            let Some(o) = owner(this) else { return };
            let attributed = class(c"NSAttributedString");
            let is_attr = is_yes(msg_send!(string, sel(c"isKindOfClass:"), attributed; Class => BOOL));
            let chars = if is_attr { msg_send!(string, sel(c"string") => Id) } else { string };
            let n = msg_send!(chars, sel(c"length") => NSUInteger);
            // UTF-16 -> code points (surrogate pairs combined).
            let units: Vec<u16> = (0..n.min(257)).map(|i| msg_send!(chars, sel(c"characterAtIndex:"), i; NSUInteger => u16)).collect();
            insert_text_codepoints(&units, n, |c| o.push(Event::make_char(c)));
        }
    }

    // Keys are already handled as key events.
    unsafe extern "C" fn do_command(_this: Id, _cmd: Sel, _selector: Sel) {}
    unsafe extern "C" fn attributed_substring(_this: Id, _cmd: Sel, _r: NSRange, _actual: *mut NSRange) -> Id { core::ptr::null_mut() }
    unsafe extern "C" fn character_index(_this: Id, _cmd: Sel, _p: CGPoint) -> NSUInteger { 0 }
    unsafe extern "C" fn first_rect(this: Id, _cmd: Sel, _r: NSRange, _actual: *mut NSRange) -> CGRect {
        // SAFETY: our live view.
        unsafe { owner(this).map_or_else(CGRect::default, |o| o.ime_rect.get()) }
    }
    unsafe extern "C" fn not_found_range(_this: Id, _cmd: Sel) -> NSRange { NSRange { location: NSNotFound, length: 0 } }
    unsafe extern "C" fn set_marked_text(_this: Id, _cmd: Sel, _s: Id, _sr: NSRange, _rr: NSRange) {}
    unsafe extern "C" fn empty_array(_this: Id, _cmd: Sel) -> Id {
        // SAFETY: an autoreleased empty array (`@[]`).
        unsafe { msg_send!(class(c"NSArray"), sel(c"array") => Id) }
    }

    // -- VanGUIRsAppObserver : NSObject -------------------------------------------

    fn observer_class() -> Class {
        static CLS: OnceLock<usize> = OnceLock::new();
        *CLS.get_or_init(|| {
            let name = c"VanGUIRsAppObserver";
            // SAFETY: the superclass comes from the runtime (or is null).
            let Some(mut b) = (unsafe { ClassBuilder::new(name, class(c"NSObject")) }) else { return class(name) as usize };
            b.pointer_ivar(OWNER_IVAR);
            // SAFETY: the IMPs have the `v@:@` signature.
            unsafe {
                b.method(c"onBecomeActive:", imp(on_become_active as unsafe extern "C" fn(Id, Sel, Id)), c"v@:@")
                    .method(c"onResignActive:", imp(on_resign_active as unsafe extern "C" fn(Id, Sel, Id)), c"v@:@");
            }
            b.register() as usize
        }) as Class
    }

    unsafe extern "C" fn on_become_active(this: Id, _cmd: Sel, _n: Id) {
        // SAFETY: our live observer.
        if let Some(o) = unsafe { owner(this) } {
            o.push(Event::make_focus(true));
        }
    }
    unsafe extern "C" fn on_resign_active(this: Id, _cmd: Sel, _n: Id) {
        // SAFETY: our live observer.
        if let Some(o) = unsafe { owner(this) } {
            o.push(Event::make_focus(false));
        }
    }

    // -- The local event monitor (an `NSEvent* (^)(NSEvent*)` block) ----------

    type MonitorBlock = GlobalBlock<*const Shared>;
    static MONITOR_DESCRIPTOR: BlockDescriptor = BlockDescriptor::new::<*const Shared>(c"@16@?0@8");

    unsafe extern "C" fn monitor_invoke(block: *mut MonitorBlock, event: Id) -> Id {
        // SAFETY: AppKit invokes our block with a live event; the context is
        // the live Shared (the monitor is removed before Shared goes away).
        unsafe {
            if let Some(s) = (*block).context.as_ref() {
                // Key events also reach the responder (text input): handle them there to avoid duplicates.
                let t = msg_send!(event, sel(c"type") => NSUInteger);
                if t != NSEventTypeKeyDown && t != NSEventTypeKeyUp {
                    s.handle(event);
                }
            }
        }
        event
    }

    /// The macOS implementation of [`Platform`] (`VgPlatformOSX`).
    pub struct PlatformOsx {
        /// `NSView*` VanGUI draws in. Must be set before `init()`.
        pub view: Id,
        shared: Box<Shared>,
        responder: Id,
        observer: Id,
        monitor: Id,
        block: Option<Box<MonitorBlock>>,
        cursors: [Id; CURSOR_COUNT],
        cursor: MouseCursor,
        cursor_hidden: bool,
        may_change_cursor: bool,
        clipboard: String,
        time_base: Instant,
        pad: PadState,
        out_events: Vec<Event>,
    }

    impl Default for PlatformOsx {
        fn default() -> Self { PlatformOsx::new() }
    }

    impl PlatformOsx {
        pub fn new() -> PlatformOsx {
            PlatformOsx {
                view: core::ptr::null_mut(),
                shared: Box::new(Shared {
                    view: WeakRef::new(),
                    events: RefCell::new(Vec::new()),
                    capture_mouse: Cell::new(false),
                    capture_keyboard: Cell::new(false),
                    pen: Cell::new(false),
                    ime_rect: Cell::new(CGRect::default()),
                }),
                responder: core::ptr::null_mut(),
                observer: core::ptr::null_mut(),
                monitor: core::ptr::null_mut(),
                block: None,
                cursors: [core::ptr::null_mut(); CURSOR_COUNT],
                cursor: MouseCursor::Arrow,
                cursor_hidden: false,
                may_change_cursor: true,
                clipboard: String::new(),
                time_base: Instant::now(),
                pad: PadState::default(),
                out_events: Vec::new(),
            }
        }

        /// The context-dependent part of a frame: what VanGUI captures (the
        /// responder's "consumed" answer), `NoMouseCursorChange`, and the pen
        /// mouse source of tablet events. Call after `poll_events()`.
        pub fn sync_context(&mut self, ctx: &mut Context) {
            self.shared.capture_mouse.set(ctx.want_capture_mouse());
            self.shared.capture_keyboard.set(ctx.want_capture_keyboard());
            self.may_change_cursor = !ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE);
            if self.shared.pen.replace(false) {
                ctx.add_mouse_source_event(MouseSource::Pen);
            }
        }

        /// Where the IME candidate window should appear (text cursor, view coordinates).
        pub fn update_text_input(&mut self, want_text: bool, ime_x: f32, ime_y: f32) {
            if !want_text || self.responder.is_null() {
                return;
            }
            let v = self.shared.view.load_retained();
            if v.is_null() {
                return;
            }
            // SAFETY (block): a live view (released below) and its window.
            unsafe {
                let w = msg_send!(v, sel(c"window") => Id);
                if !w.is_null() {
                    let frame = msg_send_stret!(w, sel(c"frame") => CGRect);
                    let content = msg_send_stret!(w, sel(c"contentRectForFrameRect:"), frame; CGRect => CGRect);
                    let r = CGRect {
                        origin: CGPoint { x: f64::from(ime_x), y: content.size.height - f64::from(ime_y) },
                        size: CGSize { width: 0.0, height: 0.0 },
                    };
                    self.shared.ime_rect.set(msg_send_stret!(w, sel(c"convertRectToScreen:"), r; CGRect => CGRect));
                }
                objc::release(v);
            }
        }

        fn poll_gamepad(&mut self) {
            let snap = autoreleasepool(|| {
                // SAFETY (block): GameController class messages; every object is
                // used inside this pool.
                unsafe {
                    let cls = class(c"GCController");
                    if cls.is_null() {
                        return None;
                    }
                    let responds = |o: Id, s: &CStr| is_yes(msg_send!(o, sel(c"respondsToSelector:"), sel(s); Sel => BOOL));
                    let mut c: Id = if responds(cls, c"current") { msg_send!(cls, sel(c"current") => Id) } else { core::ptr::null_mut() };
                    if c.is_null() {
                        let list = msg_send!(cls, sel(c"controllers") => Id);
                        c = msg_send!(list, sel(c"firstObject") => Id);
                    }
                    if c.is_null() {
                        return None;
                    }
                    let gp = msg_send!(c, sel(c"extendedGamepad") => Id);
                    if gp.is_null() {
                        return None;
                    }
                    let get = |o: Id, s: &CStr| msg_send!(o, sel(s) => Id);
                    let pressed = |input: Id| is_yes(msg_send!(input, sel(c"isPressed") => BOOL));
                    let value = |input: Id| msg_send!(input, sel(c"value") => f32);
                    let dpad = get(gp, c"dpad");
                    let mut buttons = vec![
                        (GamepadButton::A, pressed(get(gp, c"buttonA"))),
                        (GamepadButton::B, pressed(get(gp, c"buttonB"))),
                        (GamepadButton::X, pressed(get(gp, c"buttonX"))),
                        (GamepadButton::Y, pressed(get(gp, c"buttonY"))),
                        (GamepadButton::LeftShoulder, pressed(get(gp, c"leftShoulder"))),
                        (GamepadButton::RightShoulder, pressed(get(gp, c"rightShoulder"))),
                        (GamepadButton::DPadUp, pressed(get(dpad, c"up"))),
                        (GamepadButton::DPadDown, pressed(get(dpad, c"down"))),
                        (GamepadButton::DPadLeft, pressed(get(dpad, c"left"))),
                        (GamepadButton::DPadRight, pressed(get(dpad, c"right"))),
                    ];
                    if responds(gp, c"buttonMenu") {
                        buttons.push((GamepadButton::Start, pressed(get(gp, c"buttonMenu"))));
                    }
                    for (b, s) in [(GamepadButton::Back, c"buttonOptions"), (GamepadButton::Guide, c"buttonHome"),
                                   (GamepadButton::LeftStick, c"leftThumbstickButton"), (GamepadButton::RightStick, c"rightThumbstickButton")]
                    {
                        if responds(gp, s) {
                            let input = get(gp, s);
                            if !input.is_null() {
                                buttons.push((b, pressed(input)));
                            }
                        }
                    }
                    let (ls, rs) = (get(gp, c"leftThumbstick"), get(gp, c"rightThumbstick"));
                    // GameController's +y is up; VanGUI's is down.
                    let axes: [f32; GAMEPAD_AXIS_COUNT] = [
                        value(get(ls, c"xAxis")),
                        -value(get(ls, c"yAxis")),
                        value(get(rs, c"xAxis")),
                        -value(get(rs, c"yAxis")),
                        value(get(gp, c"leftTrigger")),
                        value(get(gp, c"rightTrigger")),
                    ];
                    Some(PadSnapshot { buttons, axes })
                }
            });
            let mut events = self.shared.events.borrow_mut();
            self.pad.update(snap.as_ref(), &mut events);
        }

        fn set_cursor_slot(&mut self, c: MouseCursor, cls: Class, name: &CStr) {
            // SAFETY: a shared system cursor (+0), retained here.
            unsafe { self.cursors[c as usize] = objc::retain(msg_send!(cls, sel(name) => Id)) };
        }

        /// A private (long-standing) resize cursor when NSCursor has it, else `fallback`.
        fn pick_cursor(&mut self, c: MouseCursor, cls: Class, private: &CStr, fallback: &CStr) {
            // SAFETY: class messages to NSCursor.
            let has = unsafe { is_yes(msg_send!(cls, sel(c"respondsToSelector:"), sel(private); Sel => BOOL)) };
            self.set_cursor_slot(c, cls, if has { private } else { fallback });
        }
    }

    impl Platform for PlatformOsx {
        fn init(&mut self) -> bool {
            if self.view.is_null() {
                return false;
            }
            let shared: *const Shared = &*self.shared;
            autoreleasepool(|| {
                // SAFETY (block): AppKit setup on the main thread with the
                // application's live view; objects created here are released
                // in shutdown().
                unsafe {
                    self.shared.view.set(self.view);
                    self.time_base = Instant::now();

                    let nscursor = class(c"NSCursor");
                    self.set_cursor_slot(MouseCursor::Arrow, nscursor, c"arrowCursor");
                    self.set_cursor_slot(MouseCursor::TextInput, nscursor, c"IBeamCursor");
                    self.set_cursor_slot(MouseCursor::Move, nscursor, c"closedHandCursor");
                    self.pick_cursor(MouseCursor::ResizeNS, nscursor, c"_windowResizeNorthSouthCursor", c"resizeUpDownCursor");
                    self.pick_cursor(MouseCursor::ResizeEW, nscursor, c"_windowResizeEastWestCursor", c"resizeLeftRightCursor");
                    self.pick_cursor(MouseCursor::ResizeNESW, nscursor, c"_windowResizeNorthEastSouthWestCursor", c"closedHandCursor");
                    self.pick_cursor(MouseCursor::ResizeNWSE, nscursor, c"_windowResizeNorthWestSouthEastCursor", c"closedHandCursor");
                    self.set_cursor_slot(MouseCursor::Hand, nscursor, c"pointingHandCursor");
                    self.set_cursor_slot(MouseCursor::NotAllowed, nscursor, c"operationNotAllowedCursor");

                    let r = msg_send!(responder_class(), sel(c"alloc") => Id);
                    self.responder = msg_send!(r, sel(c"initWithFrame:"), CGRect::default(); CGRect => Id);
                    if !self.responder.is_null() {
                        set_owner(self.responder, shared);
                        msg_send!(self.view, sel(c"addSubview:"), self.responder; Id => ());
                    }

                    self.observer = msg_send!(observer_class(), sel(c"new") => Id);
                    if !self.observer.is_null() {
                        set_owner(self.observer, shared);
                        let center = msg_send!(class(c"NSNotificationCenter"), sel(c"defaultCenter") => Id);
                        let add = sel(c"addObserver:selector:name:object:");
                        msg_send!(center, add, self.observer; Id, sel(c"onBecomeActive:"); Sel, NSApplicationDidBecomeActiveNotification; Id,
                                  core::ptr::null_mut::<c_void>(); Id => ());
                        msg_send!(center, add, self.observer; Id, sel(c"onResignActive:"); Sel, NSApplicationDidResignActiveNotification; Id,
                                  core::ptr::null_mut::<c_void>(); Id => ());
                    }

                    let mask = [NSEventTypeMouseMoved, NSEventTypeScrollWheel, NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp,
                                NSEventTypeLeftMouseDragged, NSEventTypeRightMouseDown, NSEventTypeRightMouseUp, NSEventTypeRightMouseDragged,
                                NSEventTypeOtherMouseDown, NSEventTypeOtherMouseUp, NSEventTypeOtherMouseDragged, NSEventTypeKeyDown,
                                NSEventTypeKeyUp, NSEventTypeFlagsChanged]
                        .iter()
                        .fold(0u64, |m, &t| m | event_mask(t));
                    let invoke: unsafe extern "C" fn(*mut MonitorBlock, Id) -> Id = monitor_invoke;
                    let block = GlobalBlock::new(core::mem::transmute::<unsafe extern "C" fn(*mut MonitorBlock, Id) -> Id, Imp>(invoke),
                                                 &MONITOR_DESCRIPTOR, shared);
                    let monitor = msg_send!(class(c"NSEvent"), sel(c"addLocalMonitorForEventsMatchingMask:handler:"), mask; u64,
                                            block.as_id(); Id => Id);
                    self.monitor = objc::retain(monitor);
                    self.block = Some(block);
                }
            });
            true
        }

        fn shutdown(&mut self) {
            // SAFETY (block): our objects, each released once; the callbacks'
            // owner pointers are cleared before the shared state can go away.
            unsafe {
                if !self.monitor.is_null() {
                    msg_send!(class(c"NSEvent"), sel(c"removeMonitor:"), self.monitor; Id => ());
                    objc::clear(&mut self.monitor);
                }
                self.block = None; // AppKit no longer holds it
                if !self.observer.is_null() {
                    let center = msg_send!(class(c"NSNotificationCenter"), sel(c"defaultCenter") => Id);
                    msg_send!(center, sel(c"removeObserver:"), self.observer; Id => ());
                    set_owner(self.observer, core::ptr::null());
                    objc::clear(&mut self.observer);
                }
                if !self.responder.is_null() {
                    set_owner(self.responder, core::ptr::null());
                    msg_send!(self.responder, sel(c"removeFromSuperview") => ());
                    objc::clear(&mut self.responder);
                }
                if self.cursor_hidden {
                    msg_send!(class(c"NSCursor"), sel(c"unhide") => ());
                    self.cursor_hidden = false;
                }
                for c in self.cursors.iter_mut() {
                    objc::clear(c);
                }
                self.shared.view.set(core::ptr::null_mut());
            }
        }

        fn new_frame(&mut self) { self.poll_gamepad(); }

        /// The events gathered since the previous call.
        fn poll_events(&mut self) -> &[Event] {
            self.out_events.clear();
            self.out_events.append(&mut self.shared.events.borrow_mut());
            &self.out_events
        }

        fn display_size(&self) -> Vec2 {
            let v = self.shared.view.load_retained();
            if v.is_null() {
                return Vec2::default();
            }
            // SAFETY: a live view (released below).
            unsafe {
                let b = msg_send_stret!(v, sel(c"bounds") => CGRect);
                objc::release(v);
                Vec2::new(b.size.width as f32, b.size.height as f32)
            }
        }

        fn framebuffer_scale(&self) -> Vec2 {
            let v = self.shared.view.load_retained();
            let mut s = 1.0f32;
            if !v.is_null() {
                // SAFETY: a live view (released below) and its window.
                unsafe {
                    let w = msg_send!(v, sel(c"window") => Id);
                    if !w.is_null() {
                        s = msg_send!(w, sel(c"backingScaleFactor") => CGFloat) as f32;
                    }
                    objc::release(v);
                }
            }
            Vec2::new(s, s)
        }

        fn time_seconds(&self) -> f64 { self.time_base.elapsed().as_secs_f64() }

        fn set_cursor(&mut self, cursor: MouseCursor) {
            if !self.may_change_cursor {
                return; // ConfigFlags::NO_MOUSE_CURSOR_CHANGE
            }
            let nscursor = class(c"NSCursor");
            // SAFETY (block): NSCursor class / instance messages on the main thread.
            unsafe {
                if cursor == MouseCursor::None {
                    if !self.cursor_hidden {
                        msg_send!(nscursor, sel(c"hide") => ());
                        self.cursor_hidden = true;
                    }
                    self.cursor = cursor;
                    return;
                }
                if self.cursor_hidden {
                    msg_send!(nscursor, sel(c"unhide") => ());
                    self.cursor_hidden = false;
                }
                let i = cursor as usize;
                let desired = if i < CURSOR_COUNT && !self.cursors[i].is_null() { self.cursors[i] } else { self.cursors[MouseCursor::Arrow as usize] };
                if !desired.is_null() && desired != msg_send!(nscursor, sel(c"currentCursor") => Id) {
                    msg_send!(desired, sel(c"set") => ()); // -set is costly; only on change
                }
            }
            self.cursor = cursor;
        }

        fn set_clipboard_text(&mut self, text: &str) {
            // At most 16 MiB, cut at a character boundary.
            let mut end = text.len().min(1 << 24);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.clipboard = text[..end].to_owned();
            let bytes = self.clipboard.as_bytes();
            autoreleasepool(|| {
                // SAFETY (block): Foundation / AppKit messages; the string is released.
                unsafe {
                    let s = msg_send!(class(c"NSString"), sel(c"alloc") => Id);
                    let s = msg_send!(s, sel(c"initWithBytes:length:encoding:"), bytes.as_ptr(); *const u8, bytes.len(); NSUInteger,
                                      NSUTF8StringEncoding; NSUInteger => Id);
                    if s.is_null() {
                        return;
                    }
                    let pb = msg_send!(class(c"NSPasteboard"), sel(c"generalPasteboard") => Id);
                    msg_send!(pb, sel(c"clearContents") => NSInteger);
                    msg_send!(pb, sel(c"setString:forType:"), s; Id, NSPasteboardTypeString; Id => BOOL);
                    objc::release(s);
                }
            });
        }

        fn clipboard_text(&mut self) -> String {
            self.clipboard = autoreleasepool(|| {
                // SAFETY: pasteboard messages; the string is read inside this pool.
                unsafe {
                    let pb = msg_send!(class(c"NSPasteboard"), sel(c"generalPasteboard") => Id);
                    let s = msg_send!(pb, sel(c"stringForType:"), NSPasteboardTypeString; Id => Id);
                    objc::nsstring_to_string(s)
                }
            });
            self.clipboard.clone()
        }
    }

    impl Drop for PlatformOsx {
        /// C++ `~VgPlatformOSX() { shutdown(); }`: no callback may outlive the shared state.
        fn drop(&mut self) { self.shutdown(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_like_the_cpp_backend() {
        assert_eq!(map_key(kVK_ANSI_A), Key::A);
        assert_eq!(map_key(kVK_ANSI_Z), Key::Z);
        assert_eq!(map_key(kVK_ANSI_5), Key::Num5);
        assert_eq!(map_key(kVK_ANSI_Keypad9), Key::Kp9);
        assert_eq!(map_key(kVK_F20), Key::F20);
        assert_eq!(map_key(kVK_Delete), Key::Backspace);
        assert_eq!(map_key(kVK_ForwardDelete), Key::Delete);
        assert_eq!(map_key(kVK_Help), Key::Insert);
        assert_eq!(map_key(0x6E), Key::Menu);
        assert_eq!(map_key(kVK_ISO_Section), Key::Oem102);
        assert_eq!(map_key(0x3F), Key::None); // kVK_Function
        // Every letter and digit maps to a distinct key.
        let mut seen = std::collections::HashSet::new();
        for kc in 0u16..0x80 {
            let k = map_key(kc);
            if k != Key::None {
                assert!(seen.insert(k), "key code {kc:#x} maps to {k:?} twice");
            }
        }
        assert_eq!(mods(NSEventModifierFlagCommand | NSEventModifierFlagShift), ModFlags::SUPER | ModFlags::SHIFT);
        assert_eq!(flags_changed_mask(Key::RightAlt), Some(0x40));
        assert_eq!(flags_changed_mask(Key::A), None);
        assert_eq!(scroll_lines(100.0, -50.0, true), (1.0, -0.5));
        assert_eq!(scroll_lines(1.0, 2.0, false), (0.1, 0.2));
    }

    #[test]
    fn insert_text_like_the_cpp_responder() {
        let s: Vec<u16> = "a\u{1F600}\u{7}b\u{7F}".encode_utf16().collect();
        let mut out = Vec::new();
        insert_text_codepoints(&s, s.len(), |c| out.push(c));
        assert_eq!(out, vec![b'a' as u32, 0x1F600, b'b' as u32]);
        // A lone high surrogate at the end stays as is (C++ pushes it).
        let mut out = Vec::new();
        insert_text_codepoints(&[0xD83D], 1, |c| out.push(c));
        assert_eq!(out, vec![0xD83D]);
        // At most 256 units read; a pair starting at unit 255 is completed.
        let mut long: Vec<u16> = vec![u16::from(b'x'); 255];
        long.extend("\u{1F600}yz".encode_utf16());
        let mut out = Vec::new();
        insert_text_codepoints(&long, long.len(), |c| out.push(c));
        assert_eq!(out.len(), 256);
        assert_eq!(*out.last().unwrap(), 0x1F600);
    }

    #[test]
    fn gamepad_changes_become_events() {
        let mut pad = PadState::default();
        let mut ev = Vec::new();
        pad.update(None, &mut ev);
        assert!(ev.is_empty());
        let snap = PadSnapshot { buttons: vec![(GamepadButton::A, true), (GamepadButton::B, false)], axes: [0.5, -0.25, 0.0, 0.0, 2.0, 0.0] };
        pad.update(Some(&snap), &mut ev);
        let kinds: Vec<_> = ev.iter().map(|e| e.kind).collect();
        use vangui::core::input_types::EventType;
        assert_eq!(kinds, vec![EventType::GamepadConnected, EventType::GamepadButtonDown, EventType::GamepadAxis, EventType::GamepadAxis,
                               EventType::GamepadAxis]);
        assert_eq!(ev[4].value, 1.0); // clamped
        ev.clear();
        pad.update(Some(&snap), &mut ev);
        assert!(ev.is_empty()); // nothing changed
        pad.update(None, &mut ev);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, EventType::GamepadDisconnected);
    }
}
