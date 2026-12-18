//! Input types (port of `include/vangui/core/vg_input_types.h`).
//!
//! Keys, mouse buttons, gamepad state, modifier flags, cursor shapes, the input
//! [`Event`] queued by platform backends and the per-frame [`InputState`]
//! snapshot the core rebuilds from them. Every query is bounds-checked: an
//! out-of-range key or button reads as "not down", never panics.

use super::types::Vec2;
use crate::vg_flags;

/// Platform-agnostic key codes (same order and values as `VgKey`).
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
#[repr(u16)]
pub enum Key {
    #[default]
    None = 0,
    Space, Apostrophe, Comma, Minus, Period, Slash,
    Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9,
    Semicolon, Equal,
    A, B, C, D, E, F, G, H, I, J, K, L, M,
    N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    LeftBracket, Backslash, RightBracket, GraveAccent,
    Escape, Enter, Tab, Backspace, Insert, Delete,
    RightArrow, LeftArrow, DownArrow, UpArrow,
    PageUp, PageDown, Home, End,
    CapsLock, ScrollLock, NumLock, PrintScreen, Pause,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    Kp0, Kp1, Kp2, Kp3, Kp4, Kp5, Kp6, Kp7, Kp8, Kp9,
    KpDecimal, KpDivide, KpMultiply, KpSubtract, KpAdd, KpEnter, KpEqual,
    LeftShift, LeftControl, LeftAlt, LeftSuper,
    RightShift, RightControl, RightAlt, RightSuper,
    Menu,
    F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
    AppBack, AppForward,
    Oem102,
    /// Number of keys (not a key).
    Count,
}

/// Number of key slots.
pub const KEY_COUNT: usize = Key::Count as usize;

impl Key {
    /// The key with this index, if it is one.
    pub fn from_index(i: usize) -> Option<Key> {
        if i < KEY_COUNT {
            // SAFETY: Key is repr(u16), its variants are 0..KEY_COUNT with no gaps.
            Some(unsafe { core::mem::transmute::<u16, Key>(i as u16) })
        } else {
            None
        }
    }
    /// Index into per-key arrays.
    #[inline]
    pub const fn index(self) -> usize { self as usize }
}

/// Mouse buttons.
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum MouseButton {
    #[default]
    Left = 0,
    Right = 1,
    Middle = 2,
    X1 = 3,
    X2 = 4,
}

/// Number of mouse buttons.
pub const MOUSE_COUNT: usize = 5;

impl MouseButton {
    #[inline]
    pub const fn index(self) -> usize { self as usize }
    pub fn from_index(i: usize) -> Option<MouseButton> {
        Some(match i { 0 => MouseButton::Left, 1 => MouseButton::Right, 2 => MouseButton::Middle,
                       3 => MouseButton::X1, 4 => MouseButton::X2, _ => return None })
    }
}

/// Controller buttons.
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum GamepadButton {
    A = 0, B, X, Y,
    Back, Guide, Start,
    LeftStick, RightStick,
    LeftShoulder, RightShoulder,
    DPadUp, DPadRight, DPadDown, DPadLeft,
}

/// Number of controller buttons.
pub const GAMEPAD_BUTTON_COUNT: usize = 15;

impl GamepadButton {
    #[inline]
    pub const fn index(self) -> usize { self as usize }
    pub fn from_index(i: usize) -> Option<GamepadButton> {
        if i < GAMEPAD_BUTTON_COUNT {
            // SAFETY: repr(u8), variants 0..GAMEPAD_BUTTON_COUNT without gaps.
            Some(unsafe { core::mem::transmute::<u8, GamepadButton>(i as u8) })
        } else {
            None
        }
    }
}

/// Controller axes.
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum GamepadAxis { LeftX = 0, LeftY, RightX, RightY, LeftTrigger, RightTrigger }

/// Number of controller axes.
pub const GAMEPAD_AXIS_COUNT: usize = 6;

impl GamepadAxis {
    #[inline]
    pub const fn index(self) -> usize { self as usize }
}

/// Radial stick deadzone. Triggers are never deadzoned.
pub const GAMEPAD_DEADZONE: f32 = 0.25;

/// Fixed-size bit set (the C++ `std::bitset`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BitSet<const W: usize> {
    words: [u64; W],
}

impl<const W: usize> Default for BitSet<W> {
    fn default() -> Self { BitSet::new() }
}

impl<const W: usize> BitSet<W> {
    pub const fn new() -> Self { BitSet { words: [0; W] } }
    #[inline]
    pub fn get(&self, i: usize) -> bool { i < W * 64 && (self.words[i / 64] >> (i % 64)) & 1 != 0 }
    #[inline]
    pub fn set(&mut self, i: usize, v: bool) {
        if i >= W * 64 { return; }
        if v { self.words[i / 64] |= 1u64 << (i % 64) } else { self.words[i / 64] &= !(1u64 << (i % 64)) }
    }
    pub fn reset(&mut self) { self.words = [0; W]; }
    pub fn any(&self) -> bool { self.words.iter().any(|w| *w != 0) }
}

/// Key bit set (enough words for every key).
pub type KeyBits = BitSet<3>;
/// Mouse-button / gamepad bit set.
pub type SmallBits = BitSet<1>;

const _: () = assert!(KEY_COUNT <= 3 * 64);

/// Snapshot of one controller (`VgGamepadState`).
#[derive(Clone, Debug)]
pub struct GamepadState {
    pub connected: bool,
    pub index: i32,
    pub deadzone: f32,
    pub down: SmallBits,
    pub prev: SmallBits,
    pub pressed: SmallBits,
    pub released: SmallBits,
    pub axes: [f32; GAMEPAD_AXIS_COUNT],
    pub rumble_low: f32,
    pub rumble_high: f32,
    pub rumble_time: f32,
}

impl Default for GamepadState {
    fn default() -> Self {
        GamepadState {
            connected: false, index: 0, deadzone: GAMEPAD_DEADZONE,
            down: SmallBits::new(), prev: SmallBits::new(), pressed: SmallBits::new(), released: SmallBits::new(),
            axes: [0.0; GAMEPAD_AXIS_COUNT], rumble_low: 0.0, rumble_high: 0.0, rumble_time: 0.0,
        }
    }
}

impl GamepadState {
    pub fn is_down(&self, b: GamepadButton) -> bool { self.down.get(b.index()) }
    pub fn is_pressed(&self, b: GamepadButton) -> bool { self.pressed.get(b.index()) }
    pub fn is_released(&self, b: GamepadButton) -> bool { self.released.get(b.index()) }
    pub fn raw_axis(&self, a: GamepadAxis) -> f32 { self.axes[a.index()] }

    /// Deadzoned stick vector; magnitude re-normalised past the deadzone.
    pub fn stick(&self, right: bool) -> Vec2 {
        let x = self.raw_axis(if right { GamepadAxis::RightX } else { GamepadAxis::LeftX });
        let y = self.raw_axis(if right { GamepadAxis::RightY } else { GamepadAxis::LeftY });
        let len2 = x * x + y * y;
        if len2 <= self.deadzone * self.deadzone { return Vec2::ZERO; }
        let len = len2.sqrt();
        let span = 1.0 - self.deadzone;
        let scale = if span > 0.0 { super::math::minf((len - self.deadzone) / span, 1.0) / len } else { 1.0 };
        Vec2::new(x * scale, y * scale)
    }

    /// Processed axis: sticks deadzoned, triggers clamped to 0..1.
    pub fn axis(&self, a: GamepadAxis) -> f32 {
        match a {
            GamepadAxis::LeftX => self.stick(false).x,
            GamepadAxis::LeftY => self.stick(false).y,
            GamepadAxis::RightX => self.stick(true).x,
            GamepadAxis::RightY => self.stick(true).y,
            GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger => super::math::clampf(self.raw_axis(a), 0.0, 1.0),
        }
    }

    pub fn trigger(&self, right: bool) -> f32 {
        self.axis(if right { GamepadAxis::RightTrigger } else { GamepadAxis::LeftTrigger })
    }
}

vg_flags! {
    /// Keyboard modifiers.
    pub struct ModFlags: u8 {
        const NONE = 0;
        const SHIFT = 1 << 0;
        const CTRL = 1 << 1;
        const ALT = 1 << 2;
        const SUPER = 1 << 3;
    }
}

/// Mouse cursor shape requested by widgets; the platform backend shows it.
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum MouseCursor {
    None = 0,
    #[default]
    Arrow,
    TextInput,
    ResizeNS,
    ResizeEW,
    ResizeNESW,
    ResizeNWSE,
    /// All-direction resize / move (`ResizeAll`).
    Move,
    Hand,
    NotAllowed,
    Wait,
    Progress,
}

impl MouseCursor {
    pub const RESIZE_ALL: MouseCursor = MouseCursor::Move;
}

/// Kind of an input [`Event`].
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum EventType {
    #[default]
    KeyDown,
    KeyUp,
    TextInput,
    MouseMove,
    MouseDown,
    MouseUp,
    MouseWheel,
    FocusGained,
    FocusLost,
    WindowResize,
    WindowClose,
    Quit,
    TouchDown,
    TouchUp,
    TouchMove,
    GamepadConnected,
    GamepadDisconnected,
    GamepadButtonDown,
    GamepadButtonUp,
    GamepadAxis,
}

/// Position meaning "unchanged / no mouse" (`-3.4e38`).
pub const INVALID_POS: f32 = -3.4e38;

/// An input event, queued by platform backends (or tests) and consumed by
/// [`crate::Context::new_frame`]. Build them with the `make_*` constructors.
///
/// Field use per type: KeyDown/KeyUp — `key`, `mods`; TextInput — `codepoint`;
/// MouseMove — `pos`; MouseDown/Up — `button` (and `pos`, unless invalid);
/// MouseWheel — `delta`; WindowResize — `delta` = new size; touch — `finger`,
/// `pos`; GamepadConnected — `finger` = device index; gamepad buttons —
/// `pad_button`; GamepadAxis — `pad_axis`, `value`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Event {
    pub kind: EventType,
    pub key: Key,
    pub mods: ModFlags,
    pub button: MouseButton,
    pub pos: Vec2,
    pub delta: Vec2,
    pub codepoint: u32,
    pub finger: i32,
    /// `None` = the C++ `VgGamepadButton::COUNT` (no button).
    pub pad_button: Option<GamepadButton>,
    /// `None` = no axis.
    pub pad_axis: Option<GamepadAxis>,
    pub value: f32,
}

impl Default for Event {
    fn default() -> Self {
        Event {
            kind: EventType::KeyDown, key: Key::None, mods: ModFlags::NONE, button: MouseButton::Left,
            pos: Vec2::new(INVALID_POS, INVALID_POS), delta: Vec2::ZERO, codepoint: 0, finger: 0,
            pad_button: None, pad_axis: None, value: 0.0,
        }
    }
}

impl Event {
    pub fn make_key(k: Key, down: bool, mods: ModFlags) -> Event {
        Event { kind: if down { EventType::KeyDown } else { EventType::KeyUp }, key: k, mods, ..Default::default() }
    }
    pub fn make_char(cp: u32) -> Event { Event { kind: EventType::TextInput, codepoint: cp, ..Default::default() } }
    pub fn make_mouse_move(x: f32, y: f32) -> Event {
        Event { kind: EventType::MouseMove, pos: Vec2::new(x, y), ..Default::default() }
    }
    pub fn make_mouse_button(b: MouseButton, down: bool) -> Event {
        Event { kind: if down { EventType::MouseDown } else { EventType::MouseUp }, button: b, ..Default::default() }
    }
    pub fn make_mouse_wheel(dx: f32, dy: f32) -> Event {
        Event { kind: EventType::MouseWheel, delta: Vec2::new(dx, dy), ..Default::default() }
    }
    pub fn make_resize(w: f32, h: f32) -> Event {
        Event { kind: EventType::WindowResize, delta: Vec2::new(w, h), ..Default::default() }
    }
    pub fn make_focus(gained: bool) -> Event {
        Event { kind: if gained { EventType::FocusGained } else { EventType::FocusLost }, ..Default::default() }
    }
    pub fn make_touch(finger: i32, x: f32, y: f32, down: bool) -> Event {
        Event { kind: if down { EventType::TouchDown } else { EventType::TouchUp }, finger, pos: Vec2::new(x, y), ..Default::default() }
    }
    pub fn make_touch_move(finger: i32, x: f32, y: f32) -> Event {
        Event { kind: EventType::TouchMove, finger, pos: Vec2::new(x, y), ..Default::default() }
    }
    pub fn make_gamepad_connected(connected: bool, index: i32) -> Event {
        Event { kind: if connected { EventType::GamepadConnected } else { EventType::GamepadDisconnected }, finger: index, ..Default::default() }
    }
    pub fn make_gamepad_button(b: GamepadButton, down: bool) -> Event {
        Event { kind: if down { EventType::GamepadButtonDown } else { EventType::GamepadButtonUp }, pad_button: Some(b), ..Default::default() }
    }
    pub fn make_gamepad_axis(a: GamepadAxis, v: f32) -> Event {
        Event { kind: EventType::GamepadAxis, pad_axis: Some(a), value: v, ..Default::default() }
    }
}

/// Touch points tracked at once.
pub const TOUCH_COUNT: usize = 8;
/// Bound of the unprocessed event queue (mouse moves are coalesced first, then
/// the oldest events dropped).
pub const EVENT_QUEUE_CAPACITY: usize = 4096;

/// One tracked finger.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TouchPoint {
    pub pos: Vec2,
    pub finger: i32,
    pub down: bool,
}

impl Default for TouchPoint {
    fn default() -> Self { TouchPoint { pos: Vec2::ZERO, finger: -1, down: false } }
}

/// Per-frame input snapshot (`VgInputState`).
#[derive(Clone, Debug)]
pub struct InputState {
    pub mouse_pos: Vec2,
    pub mouse_pos_prev: Vec2,
    pub mouse_delta: Vec2,
    pub scroll_delta: Vec2,
    pub keys_down: KeyBits,
    pub keys_down_prev: KeyBits,
    pub keys_pressed: KeyBits,
    pub keys_released: KeyBits,
    pub mouse_down: SmallBits,
    pub mouse_clicked: SmallBits,
    pub mouse_double_clicked: SmallBits,
    pub mouse_released: SmallBits,
    pub mouse_clicked_pos: [Vec2; MOUSE_COUNT],
    pub mouse_clicked_time: [f64; MOUSE_COUNT],
    pub mouse_down_duration: [f32; MOUSE_COUNT],
    pub mouse_clicked_count: [i32; MOUSE_COUNT],
    pub key_down_duration: [f32; KEY_COUNT],
    pub mod_flags: ModFlags,
    pub has_focus: bool,
    pub touches: [TouchPoint; TOUCH_COUNT],
    pub touch_count: i32,
    pub pinch_scale: f32,
    pub pinch_last_distance: f32,
    pub pinch_frame: u64,
}

impl Default for InputState {
    fn default() -> Self {
        InputState {
            mouse_pos: Vec2::new(INVALID_POS, INVALID_POS),
            mouse_pos_prev: Vec2::new(INVALID_POS, INVALID_POS),
            mouse_delta: Vec2::ZERO,
            scroll_delta: Vec2::ZERO,
            keys_down: KeyBits::new(), keys_down_prev: KeyBits::new(),
            keys_pressed: KeyBits::new(), keys_released: KeyBits::new(),
            mouse_down: SmallBits::new(), mouse_clicked: SmallBits::new(),
            mouse_double_clicked: SmallBits::new(), mouse_released: SmallBits::new(),
            mouse_clicked_pos: [Vec2::ZERO; MOUSE_COUNT],
            mouse_clicked_time: [-1e9; MOUSE_COUNT],
            mouse_down_duration: [-1.0; MOUSE_COUNT],
            mouse_clicked_count: [0; MOUSE_COUNT],
            key_down_duration: [0.0; KEY_COUNT],
            mod_flags: ModFlags::NONE,
            has_focus: true,
            touches: [TouchPoint::default(); TOUCH_COUNT],
            touch_count: 0,
            pinch_scale: 1.0,
            pinch_last_distance: 0.0,
            pinch_frame: 0,
        }
    }
}

impl InputState {
    pub fn is_key_down(&self, k: Key) -> bool { self.keys_down.get(k.index()) }
    pub fn is_key_pressed(&self, k: Key) -> bool { self.keys_pressed.get(k.index()) }
    pub fn is_key_released(&self, k: Key) -> bool { self.keys_released.get(k.index()) }
    pub fn is_mouse_down(&self, b: MouseButton) -> bool { self.mouse_down.get(b.index()) }
    pub fn is_mouse_clicked(&self, b: MouseButton) -> bool { self.mouse_clicked.get(b.index()) }
    pub fn is_mouse_released(&self, b: MouseButton) -> bool { self.mouse_released.get(b.index()) }
    pub fn is_mouse_double_clicked(&self, b: MouseButton) -> bool { self.mouse_double_clicked.get(b.index()) }
    pub fn key_ctrl(&self) -> bool { self.mod_flags.has(ModFlags::CTRL) }
    pub fn key_shift(&self) -> bool { self.mod_flags.has(ModFlags::SHIFT) }
    pub fn key_alt(&self) -> bool { self.mod_flags.has(ModFlags::ALT) }
    pub fn key_super(&self) -> bool { self.mod_flags.has(ModFlags::SUPER) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_indices_match_cpp() {
        assert_eq!(Key::Space as usize, 1);
        assert_eq!(Key::A as usize, 19);
        assert_eq!(Key::Escape as usize, 49);
        assert_eq!(Key::Oem102 as usize, KEY_COUNT - 1);
        assert_eq!(Key::from_index(Key::Enter as usize), Some(Key::Enter));
        assert_eq!(Key::from_index(KEY_COUNT), None);
    }

    #[test]
    fn stick_deadzone() {
        let mut g = GamepadState::default();
        g.axes[GamepadAxis::LeftX.index()] = 0.2;
        assert_eq!(g.stick(false), Vec2::ZERO);
        g.axes[GamepadAxis::LeftX.index()] = 1.0;
        assert_eq!(g.stick(false).x, 1.0);
        g.axes[GamepadAxis::LeftTrigger.index()] = 2.0;
        assert_eq!(g.trigger(false), 1.0);
    }

    #[test]
    fn bitset() {
        let mut b = KeyBits::new();
        b.set(130, true);
        assert!(b.get(130) && !b.get(129) && b.any());
        b.set(1000, true);
        assert!(!b.get(1000));
        b.reset();
        assert!(!b.any());
    }
}
