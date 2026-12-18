//! KeyInput: context-scoped action bindings (port of `src/keyinput/vg_keyinput.vg`,
//! `vg_keyinput_state.h` and `include/vangui/keyinput/vg_keyinput.h`).
//!
//! Built on [`Key`] / [`ModFlags`]: backends only feed ordinary key events;
//! this layer turns them into named actions, supports runtime rebinding and
//! serializes chords ("Ctrl+Shift+S") for menus.
//!
//! ```
//! # use vangui::{Context, Key, ModFlags};
//! let mut ctx = Context::new();
//! ctx.keyinput_bind_with("file.save", Key::S, ModFlags::CTRL, "global");
//! assert_eq!(ctx.keyinput_binding_chord("file.save"), "Ctrl+S");
//! if ctx.keyinput_pressed("file.save") { /* save() */ }
//! ```

use crate::core::context::Context;
use crate::core::input_types::{GamepadAxis, GamepadButton, Key, ModFlags, GAMEPAD_BUTTON_COUNT, KEY_COUNT};

/// Maximum depth of the keyinput context stack (push without pop is repaired).
pub const KEYINPUT_MAX_CONTEXTS: usize = 32;
/// Upper bound on bindings created by loading a bindings file.
pub const KEYINPUT_MAX_BINDINGS: usize = 4096;

/// One action in one context (`VgKeyInputBinding`). An action can carry a
/// keyboard chord and a controller button at the same time ("confirm" = Enter
/// or Pad A).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyInputBinding {
    pub action: String,
    pub context: String,
    pub key: Key,
    pub mods: ModFlags,
    /// `None` = no controller button.
    pub pad: Option<GamepadButton>,
    pub allow_repeat: bool,
    pub enabled: bool,
}

impl Default for KeyInputBinding {
    fn default() -> Self {
        KeyInputBinding {
            action: String::new(),
            context: "global".into(),
            key: Key::None,
            mods: ModFlags::NONE,
            pad: None,
            allow_repeat: true,
            enabled: true,
        }
    }
}

impl KeyInputBinding {
    pub fn has_key(&self) -> bool { self.key != Key::None }
    pub fn is_gamepad(&self) -> bool { self.pad.is_some() }
    pub fn empty(&self) -> bool { !self.has_key() && !self.is_gamepad() }
}

/// Per-context KeyInput state (`VgKeyInputState`).
#[derive(Clone, Debug, Default)]
pub struct KeyInputState {
    pub bindings: Vec<KeyInputBinding>,
    pub contexts: Vec<String>,
    // Rebinding capture (processed in new_frame, starting the frame after the
    // request so the key that triggered "Rebind" is never captured).
    pub capturing: bool,
    pub capture_action: String,
    pub capture_context: String,
    pub capture_frame: u64,
    /// Lone modifier held during capture.
    pub capture_modifier: Key,
    /// Another key was pressed while it was held.
    pub capture_modifier_dirty: bool,
    // The action just rebound does not also fire on the capturing press.
    pub suppress_action: String,
    pub suppress_frame: u64,
}

/// `std::isspace` in the "C" locale.
fn is_c_space(c: u8) -> bool { matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) }

fn trim_copy(text: &str) -> String {
    let b = text.as_bytes();
    let (mut begin, mut end) = (0, b.len());
    while begin < end && is_c_space(b[begin]) { begin += 1; }
    while end > begin && is_c_space(b[end - 1]) { end -= 1; }
    text[begin..end].to_string()
}

fn upper_copy(text: &str) -> String { text.to_ascii_uppercase() }

fn is_modifier_key(key: Key) -> bool {
    matches!(key, Key::LeftShift | Key::RightShift | Key::LeftControl | Key::RightControl | Key::LeftAlt | Key::RightAlt
        | Key::LeftSuper | Key::RightSuper)
}

/// Name used in chords ("A", "5", "Space", "Right", "F12", "Kp0", ...).
pub fn key_name(key: Key) -> String {
    let v = key as i32;
    let (a, z, n0, n9) = (Key::A as i32, Key::Z as i32, Key::Num0 as i32, Key::Num9 as i32);
    if v >= a && v <= z { return ((b'A' + (v - a) as u8) as char).to_string(); }
    if v >= n0 && v <= n9 { return ((b'0' + (v - n0) as u8) as char).to_string(); }
    let s = match key {
        Key::Space => "Space",
        Key::Apostrophe => "Apostrophe",
        Key::Comma => "Comma",
        Key::Minus => "Minus",
        Key::Period => "Period",
        Key::Slash => "Slash",
        Key::Semicolon => "Semicolon",
        Key::Equal => "Equal",
        Key::LeftBracket => "LeftBracket",
        Key::Backslash => "Backslash",
        Key::RightBracket => "RightBracket",
        Key::GraveAccent => "GraveAccent",
        Key::Escape => "Escape",
        Key::Enter => "Enter",
        Key::Tab => "Tab",
        Key::Backspace => "Backspace",
        Key::Insert => "Insert",
        Key::Delete => "Delete",
        Key::RightArrow => "Right",
        Key::LeftArrow => "Left",
        Key::DownArrow => "Down",
        Key::UpArrow => "Up",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::Home => "Home",
        Key::End => "End",
        Key::CapsLock => "CapsLock",
        Key::ScrollLock => "ScrollLock",
        Key::NumLock => "NumLock",
        Key::PrintScreen => "PrintScreen",
        Key::Pause => "Pause",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        Key::F21 => "F21",
        Key::F22 => "F22",
        Key::F23 => "F23",
        Key::F24 => "F24",
        Key::AppBack => "AppBack",
        Key::AppForward => "AppForward",
        Key::Oem102 => "Oem102",
        Key::Kp0 => "Kp0",
        Key::Kp1 => "Kp1",
        Key::Kp2 => "Kp2",
        Key::Kp3 => "Kp3",
        Key::Kp4 => "Kp4",
        Key::Kp5 => "Kp5",
        Key::Kp6 => "Kp6",
        Key::Kp7 => "Kp7",
        Key::Kp8 => "Kp8",
        Key::Kp9 => "Kp9",
        Key::KpDecimal => "KpDecimal",
        Key::KpDivide => "KpDivide",
        Key::KpMultiply => "KpMultiply",
        Key::KpSubtract => "KpSubtract",
        Key::KpAdd => "KpAdd",
        Key::KpEnter => "KpEnter",
        Key::KpEqual => "KpEqual",
        Key::LeftShift => "LeftShift",
        Key::RightShift => "RightShift",
        Key::LeftControl => "LeftControl",
        Key::RightControl => "RightControl",
        Key::LeftAlt => "LeftAlt",
        Key::RightAlt => "RightAlt",
        Key::LeftSuper => "LeftSuper",
        Key::RightSuper => "RightSuper",
        Key::Menu => "Menu",
        _ => "",
    };
    s.to_string()
}

/// Key from a chord name (case-insensitive, with a few aliases); `Key::None` when unknown.
pub fn key_from_name(name: &str) -> Key {
    let upper = upper_copy(&trim_copy(name));
    if upper.is_empty() || upper.len() > 32 { return Key::None; }
    if upper.len() == 1 {
        let c = upper.as_bytes()[0];
        if c.is_ascii_uppercase() { return Key::from_index(Key::A as usize + (c - b'A') as usize).unwrap_or(Key::None); }
        if c.is_ascii_digit() { return Key::from_index(Key::Num0 as usize + (c - b'0') as usize).unwrap_or(Key::None); }
    }
    // Every name key_name() produces round-trips (persisted bindings).
    for i in 1..KEY_COUNT {
        let key = Key::from_index(i).unwrap_or(Key::None);
        if upper_copy(&key_name(key)) == upper { return key; }
    }
    const ALIASES: [(&str, Key); 22] = [
        ("SPACEBAR", Key::Space), ("ESC", Key::Escape), ("RETURN", Key::Enter),
        ("BACK", Key::Backspace), ("DEL", Key::Delete), ("INS", Key::Insert),
        ("PGUP", Key::PageUp), ("PGDN", Key::PageDown),
        ("LEFTARROW", Key::LeftArrow), ("RIGHTARROW", Key::RightArrow),
        ("UPARROW", Key::UpArrow), ("DOWNARROW", Key::DownArrow),
        ("GRAVE", Key::GraveAccent), ("TILDE", Key::GraveAccent),
        ("LSHIFT", Key::LeftShift), ("RSHIFT", Key::RightShift),
        ("LCTRL", Key::LeftControl), ("RCTRL", Key::RightControl),
        ("LALT", Key::LeftAlt), ("RALT", Key::RightAlt),
        ("PRTSC", Key::PrintScreen), ("CAPS", Key::CapsLock),
    ];
    for (n, k) in ALIASES {
        if upper == n { return k; }
    }
    Key::None
}

fn parse_modifier(token: &str, mods: &mut ModFlags) -> bool {
    let upper = upper_copy(token);
    match upper.as_str() {
        "CTRL" | "CONTROL" => *mods |= ModFlags::CTRL,
        "SHIFT" => *mods |= ModFlags::SHIFT,
        "ALT" | "OPTION" => *mods |= ModFlags::ALT,
        "SUPER" | "CMD" | "META" => *mods |= ModFlags::SUPER,
        _ => return false,
    }
    true
}

fn modifier_flag_of(key: Key) -> ModFlags {
    match key {
        Key::LeftShift | Key::RightShift => ModFlags::SHIFT,
        Key::LeftControl | Key::RightControl => ModFlags::CTRL,
        Key::LeftAlt | Key::RightAlt => ModFlags::ALT,
        Key::LeftSuper | Key::RightSuper => ModFlags::SUPER,
        _ => ModFlags::NONE,
    }
}

fn mod_bits(m: ModFlags) -> u8 { m.bits() & 0x0F }

fn active_context(state: &KeyInputState) -> &str { state.contexts.last().map_or("global", |s| s.as_str()) }

fn is_global(context: &str) -> bool { context.is_empty() || context == "global" }

fn context_active(binding: &KeyInputBinding, top: &str) -> bool { is_global(&binding.context) || binding.context == top }

/// The binding that serves `action` right now: the top context's own binding
/// wins over the global one.
fn find_binding<'a>(state: &'a KeyInputState, action: &str, top: &str) -> Option<&'a KeyInputBinding> {
    let mut global: Option<&KeyInputBinding> = None;
    for b in state.bindings.iter().rev() {
        if !b.enabled || b.action != action || !context_active(b, top) { continue; }
        if !is_global(top) && b.context == top { return Some(b); }
        if global.is_none() && is_global(&b.context) { global = Some(b); }
    }
    global
}

fn find_binding_index(state: &KeyInputState, action: &str, top: &str) -> Option<usize> {
    let mut global: Option<usize> = None;
    for (i, b) in state.bindings.iter().enumerate().rev() {
        if !b.enabled || b.action != action || !context_active(b, top) { continue; }
        if !is_global(top) && b.context == top { return Some(i); }
        if global.is_none() && is_global(&b.context) { global = Some(i); }
    }
    global
}

fn find_exact(state: &KeyInputState, action: &str, context: &str) -> Option<usize> {
    let ctx_name = if is_global(context) { "global" } else { context };
    state.bindings.iter().position(|b| b.action == action && b.context == ctx_name)
}

fn find_or_add(state: &mut KeyInputState, action: &str, context: &str) -> usize {
    if let Some(i) = find_exact(state, action, context) { return i; }
    state.bindings.push(KeyInputBinding {
        action: action.to_string(),
        context: if is_global(context) { "global".into() } else { context.to_string() },
        ..Default::default()
    });
    state.bindings.len() - 1
}

fn finish_capture(st: &mut KeyInputState, frame: u64) {
    st.suppress_action = core::mem::take(&mut st.capture_action);
    st.suppress_frame = frame;
    st.capturing = false;
    st.capture_context.clear();
    st.capture_modifier = Key::None;
    st.capture_modifier_dirty = false;
}

/// Gamepad button name used by bindings, menus and settings files.
pub fn gamepad_button_name(button: GamepadButton) -> &'static str {
    const NAMES: [&str; GAMEPAD_BUTTON_COUNT] = [
        "A", "B", "X", "Y", "Back", "Guide", "Start", "LeftStick", "RightStick", "LeftShoulder", "RightShoulder", "DPadUp",
        "DPadRight", "DPadDown", "DPadLeft",
    ];
    NAMES.get(button.index()).copied().unwrap_or("None")
}

/// Gamepad button from a name or alias ("A", "Cross", "LB", "DPad Up", ...);
/// `None` when unknown.
pub fn gamepad_button_from_string(name: &str) -> Option<GamepadButton> {
    let key: String = name.bytes().filter(|&c| !matches!(c, b' ' | b'_' | b'-' | b'+')).map(|c| c.to_ascii_uppercase() as char).collect();
    if key.is_empty() { return None; }
    use GamepadButton as B;
    const ALIASES: [(&str, GamepadButton); 47] = [
        ("A", B::A), ("SOUTH", B::A), ("CROSS", B::A),
        ("B", B::B), ("EAST", B::B), ("CIRCLE", B::B),
        ("X", B::X), ("WEST", B::X), ("SQUARE", B::X),
        ("Y", B::Y), ("NORTH", B::Y), ("TRIANGLE", B::Y),
        ("BACK", B::Back), ("SELECT", B::Back), ("VIEW", B::Back), ("SHARE", B::Back),
        ("GUIDE", B::Guide), ("HOME", B::Guide), ("PS", B::Guide), ("XBOX", B::Guide),
        ("START", B::Start), ("MENU", B::Start), ("OPTIONS", B::Start),
        ("LEFTSTICK", B::LeftStick), ("LS", B::LeftStick), ("L3", B::LeftStick), ("STICKL", B::LeftStick),
        ("RIGHTSTICK", B::RightStick), ("RS", B::RightStick), ("R3", B::RightStick), ("STICKR", B::RightStick),
        ("LEFTSHOULDER", B::LeftShoulder), ("LB", B::LeftShoulder), ("L1", B::LeftShoulder), ("L", B::LeftShoulder),
        ("RIGHTSHOULDER", B::RightShoulder), ("RB", B::RightShoulder), ("R1", B::RightShoulder), ("R", B::RightShoulder),
        ("DPADUP", B::DPadUp), ("UP", B::DPadUp),
        ("DPADDOWN", B::DPadDown), ("DOWN", B::DPadDown),
        ("DPADLEFT", B::DPadLeft), ("LEFT", B::DPadLeft),
        ("DPADRIGHT", B::DPadRight), ("RIGHT", B::DPadRight),
    ];
    ALIASES.iter().find(|(n, _)| *n == key).map(|(_, b)| *b)
}

/// "Ctrl+Shift+S" for a key and modifiers.
pub fn keyinput_chord_to_string(key: Key, mods: ModFlags) -> String {
    let mut out = String::new();
    if mods.has(ModFlags::CTRL) { out += "Ctrl+"; }
    if mods.has(ModFlags::SHIFT) { out += "Shift+"; }
    if mods.has(ModFlags::ALT) { out += "Alt+"; }
    if mods.has(ModFlags::SUPER) { out += "Super+"; }
    out += &key_name(key);
    out
}

/// Parses "Ctrl+Shift+S" (a lone modifier such as "Shift" binds the modifier key).
pub fn keyinput_chord_from_string(chord: &str) -> Option<(Key, ModFlags)> {
    if chord.is_empty() || chord.len() > 128 { return None; }
    let mut parsed_mods = ModFlags::NONE;
    let mut parsed_key = Key::None;
    let mut start = 0usize;
    while start <= chord.len() {
        let plus = chord[start..].find('+').map(|p| p + start);
        let token = match plus { Some(p) => &chord[start..p], None => &chord[start..] };
        let trimmed = trim_copy(token);
        if !trimmed.is_empty() && !parse_modifier(&trimmed, &mut parsed_mods) {
            if parsed_key != Key::None { return None; }
            parsed_key = key_from_name(&trimmed);
            if parsed_key == Key::None { return None; }
        }
        match plus {
            None => break,
            Some(p) => start = p + 1,
        }
    }
    // "Shift" alone is a valid binding: the modifier itself becomes the key.
    if parsed_key == Key::None {
        let bits = mod_bits(parsed_mods);
        parsed_key = if bits == mod_bits(ModFlags::SHIFT) {
            Key::LeftShift
        } else if bits == mod_bits(ModFlags::CTRL) {
            Key::LeftControl
        } else if bits == mod_bits(ModFlags::ALT) {
            Key::LeftAlt
        } else if bits == mod_bits(ModFlags::SUPER) {
            Key::LeftSuper
        } else {
            return None;
        };
        parsed_mods = ModFlags::NONE;
    }
    Some((parsed_key, parsed_mods))
}

impl Context {
    /// Modifiers held right now, minus the bit contributed by the bound key
    /// itself (so "sprint = LeftShift" is not blocked by Shift being held).
    fn keyinput_effective_mods(&self, key: Key) -> u8 { mod_bits(self.input.mod_flags) & !mod_bits(modifier_flag_of(key)) }

    fn keyinput_suppressed(&self, action: &str) -> bool {
        let st = &self.keyinput;
        st.suppress_frame == self.frame_count && st.suppress_action == action
    }

    fn binding_key_pressed(&self, b: &KeyInputBinding) -> bool {
        if !b.has_key() || self.is_key_owned(b.key) { return false; }
        if self.keyinput_effective_mods(b.key) != mod_bits(b.mods) { return false; }
        if b.allow_repeat { self.is_key_pressed_repeat(b.key) } else { self.is_key_pressed(b.key) }
    }

    fn binding_key_down(&self, b: &KeyInputBinding) -> bool {
        if !b.has_key() || self.is_key_owned(b.key) || !self.is_key_down(b.key) { return false; }
        let need = mod_bits(b.mods);
        (self.keyinput_effective_mods(b.key) & need) == need // extra modifiers are fine while held
    }

    /// Per-frame update (rebinding capture). Called by new_frame() after input
    /// and controller state are updated.
    pub(crate) fn keyinput_new_frame(&mut self) {
        let frame = self.frame_count;
        let st = &mut self.keyinput;
        if st.contexts.len() > KEYINPUT_MAX_CONTEXTS { st.contexts.truncate(KEYINPUT_MAX_CONTEXTS); }
        if !st.capturing || frame <= st.capture_frame { return; }

        // Escape cancels a capture instead of being bound.
        if self.input.is_key_pressed(Key::Escape) {
            finish_capture(st, frame);
            st.suppress_action.clear();
            return;
        }

        // A non-modifier key: bind it with the modifiers held right now.
        for i in 1..KEY_COUNT {
            let key = Key::from_index(i).unwrap_or(Key::None);
            if is_modifier_key(key) || !self.input.is_key_pressed(key) { continue; }
            let (a, c) = (st.capture_action.clone(), st.capture_context.clone());
            let bi = find_or_add(st, &a, &c);
            let b = &mut st.bindings[bi];
            b.key = key;
            b.mods = ModFlags(mod_bits(self.input.mod_flags));
            b.enabled = true;
            finish_capture(st, frame);
            return;
        }

        // A modifier on its own ("sprint = LeftShift") binds when it is released
        // without any other key having been pressed in between.
        for i in 1..KEY_COUNT {
            let key = Key::from_index(i).unwrap_or(Key::None);
            if !is_modifier_key(key) { continue; }
            if self.input.is_key_pressed(key) {
                if st.capture_modifier == Key::None {
                    st.capture_modifier = key;
                    st.capture_modifier_dirty = false;
                } else {
                    st.capture_modifier_dirty = true;
                }
            }
        }
        if st.capture_modifier != Key::None && self.input.is_key_released(st.capture_modifier) {
            if !st.capture_modifier_dirty {
                let (a, c) = (st.capture_action.clone(), st.capture_context.clone());
                let bi = find_or_add(st, &a, &c);
                let m = st.capture_modifier;
                let b = &mut st.bindings[bi];
                b.key = m;
                b.mods = ModFlags::NONE;
                b.enabled = true;
                finish_capture(st, frame);
                return;
            }
            st.capture_modifier = Key::None;
            st.capture_modifier_dirty = false;
        }

        // A controller button replaces only the controller half of the binding.
        if self.gamepad.connected {
            for i in 0..GAMEPAD_BUTTON_COUNT {
                if !self.gamepad.pressed.get(i) { continue; }
                let (a, c) = (st.capture_action.clone(), st.capture_context.clone());
                let bi = find_or_add(st, &a, &c);
                let b = &mut st.bindings[bi];
                b.pad = GamepadButton::from_index(i);
                b.enabled = true;
                finish_capture(st, frame);
                return;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Binding management
    // -----------------------------------------------------------------------

    /// Removes every binding and context (keeps the implicit global context).
    pub fn keyinput_clear(&mut self) { self.keyinput = KeyInputState::default(); }

    /// Binds (or updates) an action in `context`. The default "global" context
    /// is active everywhere; a pushed context also activates its own bindings,
    /// and its bindings win over a global binding with the same chord.
    ///
    /// Uses `mods = ModFlags::NONE`, `context = "global"`; [`keyinput_bind_with`](Self::keyinput_bind_with) takes every argument.
    pub fn keyinput_bind(&mut self, action: &str, key: Key) -> bool { self.keyinput_bind_with(action, key, ModFlags::NONE, "global") }
    /// [`keyinput_bind`](Self::keyinput_bind) with every argument.
    ///
    /// Binds (or updates) an action in `context`. The default "global" context
    /// is active everywhere; a pushed context also activates its own bindings,
    /// and its bindings win over a global binding with the same chord.
    pub fn keyinput_bind_with(&mut self, action: &str, key: Key, mods: ModFlags, context: &str) -> bool {
        if action.is_empty() || key == Key::None || key.index() >= KEY_COUNT { return false; }
        let state = &mut self.keyinput;
        if find_exact(state, action, context).is_none() && state.bindings.len() >= KEYINPUT_MAX_BINDINGS { return false; }
        let bi = find_or_add(state, action, context);
        let b = &mut state.bindings[bi];
        b.key = key;
        b.mods = ModFlags(mod_bits(mods));
        b.enabled = true;
        true
    }

    /// Binds an action to a controller button (kept beside its keyboard chord).
    /// Controller bindings ignore modifiers and use the pressed/released edges.
    ///
    /// Uses `context = "global"`; [`keyinput_bind_gamepad_with`](Self::keyinput_bind_gamepad_with) takes every argument.
    pub fn keyinput_bind_gamepad(&mut self, action: &str, button: GamepadButton) -> bool { self.keyinput_bind_gamepad_with(action, button, "global") }
    /// [`keyinput_bind_gamepad`](Self::keyinput_bind_gamepad) with every argument.
    ///
    /// Binds an action to a controller button (kept beside its keyboard chord).
    /// Controller bindings ignore modifiers and use the pressed/released edges.
    pub fn keyinput_bind_gamepad_with(&mut self, action: &str, button: GamepadButton, context: &str) -> bool {
        if action.is_empty() || button.index() >= GAMEPAD_BUTTON_COUNT { return false; }
        let state = &mut self.keyinput;
        if find_exact(state, action, context).is_none() && state.bindings.len() >= KEYINPUT_MAX_BINDINGS { return false; }
        let bi = find_or_add(state, action, context);
        let b = &mut state.bindings[bi];
        b.pad = Some(button);
        b.enabled = true;
        true
    }

    /// Parses "Ctrl+Shift+S" (or "Pad A") and binds it.
    ///
    /// Uses `context = "global"`; [`keyinput_bind_chord_with`](Self::keyinput_bind_chord_with) takes every argument.
    pub fn keyinput_bind_chord(&mut self, action: &str, chord: &str) -> bool { self.keyinput_bind_chord_with(action, chord, "global") }
    /// [`keyinput_bind_chord`](Self::keyinput_bind_chord) with every argument.
    ///
    /// Parses "Ctrl+Shift+S" (or "Pad A") and binds it.
    pub fn keyinput_bind_chord_with(&mut self, action: &str, chord: &str, context: &str) -> bool {
        let trimmed = trim_copy(chord);
        let upper = upper_copy(&trimmed);
        let prefix = if upper.starts_with("GAMEPAD") { 7 } else if upper.starts_with("PAD") { 3 } else { 0 };
        if prefix > 0 && trimmed.len() > prefix {
            let tb = trimmed.as_bytes();
            let mut start = prefix;
            while start < tb.len() && matches!(tb[start], b' ' | b'+' | b'_') { start += 1; }
            let Some(button) = gamepad_button_from_string(&trimmed[start..]) else { return false };
            return self.keyinput_bind_gamepad_with(action, button, context);
        }
        let Some((key, mods)) = keyinput_chord_from_string(chord) else { return false };
        self.keyinput_bind_with(action, key, mods, context)
    }

    /// Removes matching bindings. An empty context removes the action everywhere.
    ///
    /// Uses `context = ""`; [`keyinput_unbind_with`](Self::keyinput_unbind_with) takes every argument.
    pub fn keyinput_unbind(&mut self, action: &str) -> bool { self.keyinput_unbind_with(action, "") }
    /// [`keyinput_unbind`](Self::keyinput_unbind) with every argument.
    ///
    /// Removes matching bindings. An empty context removes the action everywhere.
    pub fn keyinput_unbind_with(&mut self, action: &str, context: &str) -> bool {
        let state = &mut self.keyinput;
        let before = state.bindings.len();
        state.bindings.retain(|b| !(b.action == action && (context.is_empty() || b.context == context)));
        state.bindings.len() != before
    }

    /// Removes only the controller half of a binding.
    ///
    /// Uses `context = "global"`; [`keyinput_unbind_gamepad_with`](Self::keyinput_unbind_gamepad_with) takes every argument.
    pub fn keyinput_unbind_gamepad(&mut self, action: &str) -> bool { self.keyinput_unbind_gamepad_with(action, "global") }
    /// [`keyinput_unbind_gamepad`](Self::keyinput_unbind_gamepad) with every argument.
    ///
    /// Removes only the controller half of a binding.
    pub fn keyinput_unbind_gamepad_with(&mut self, action: &str, context: &str) -> bool {
        let Some(bi) = find_exact(&self.keyinput, action, context) else { return false };
        let b = &mut self.keyinput.bindings[bi];
        if !b.is_gamepad() { return false; }
        b.pad = None;
        if b.empty() {
            let c = b.context.clone();
            let _ = self.keyinput_unbind_with(action, &c);
        }
        true
    }

    /// Keyboard repeat for keyinput_pressed() (on by default).
    ///
    /// Uses `context = "global"`; [`keyinput_set_repeat_with`](Self::keyinput_set_repeat_with) takes every argument.
    pub fn keyinput_set_repeat(&mut self, action: &str, allow_repeat: bool) -> bool { self.keyinput_set_repeat_with(action, allow_repeat, "global") }
    /// [`keyinput_set_repeat`](Self::keyinput_set_repeat) with every argument.
    ///
    /// Keyboard repeat for keyinput_pressed() (on by default).
    pub fn keyinput_set_repeat_with(&mut self, action: &str, allow_repeat: bool, context: &str) -> bool {
        let Some(bi) = find_exact(&self.keyinput, action, context) else { return false };
        self.keyinput.bindings[bi].allow_repeat = allow_repeat;
        true
    }

    // -----------------------------------------------------------------------
    // Queries
    // -----------------------------------------------------------------------

    /// True on the frame the chord or pad button was pressed. Keys repeat
    /// while held (see keyinput_set_repeat); pads fire on the press edge.
    /// pressed() needs exactly the bound modifiers, down() needs at least them.
    /// Nothing fires while a rebinding capture is in progress.
    pub fn keyinput_pressed(&self, action: &str) -> bool {
        let state = &self.keyinput;
        if state.capturing || self.keyinput_suppressed(action) { return false; }
        let Some(b) = find_binding(state, action, active_context(state)) else { return false };
        if let Some(p) = b.pad {
            if self.gamepad_pressed(p) { return true; }
        }
        self.binding_key_pressed(b)
    }

    pub fn keyinput_released(&self, action: &str) -> bool {
        if self.keyinput.capturing || self.keyinput_suppressed(action) { return false; }
        let Some(b) = find_binding(&self.keyinput, action, active_context(&self.keyinput)) else { return false };
        if let Some(p) = b.pad {
            if self.gamepad_released(p) { return true; }
        }
        b.has_key() && self.is_key_released(b.key)
    }

    pub fn keyinput_down(&self, action: &str) -> bool {
        if self.keyinput.capturing { return false; }
        let Some(b) = find_binding(&self.keyinput, action, active_context(&self.keyinput)) else { return false };
        if let Some(p) = b.pad {
            if self.gamepad_down(p) { return true; }
        }
        self.binding_key_down(b)
    }

    /// -1 / +1 from two bound actions plus one controller axis (`None`: keys only).
    ///
    /// Uses `stick = Some(GamepadAxis::LeftX)`; [`keyinput_axis_with`](Self::keyinput_axis_with) takes every argument.
    pub fn keyinput_axis(&self, negative: &str, positive: &str) -> f32 { self.keyinput_axis_with(negative, positive, Some(GamepadAxis::LeftX)) }
    /// [`keyinput_axis`](Self::keyinput_axis) with every argument.
    ///
    /// -1 / +1 from two bound actions plus one controller axis (`None`: keys only).
    pub fn keyinput_axis_with(&self, negative: &str, positive: &str, stick: Option<GamepadAxis>) -> f32 {
        let mut value = 0.0f32;
        if self.keyinput_down(negative) { value -= 1.0; }
        if self.keyinput_down(positive) { value += 1.0; }
        if let Some(a) = stick { value += self.gamepad_axis(a); }
        value.clamp(-1.0, 1.0)
    }

    /// Left stick X (vertical=false) or Y (vertical=true), deadzoned.
    ///
    /// Uses `vertical = false`; [`keyinput_gamepad_axis_with`](Self::keyinput_gamepad_axis_with) takes every argument.
    pub fn keyinput_gamepad_axis(&self) -> f32 { self.keyinput_gamepad_axis_with(false) }
    /// [`keyinput_gamepad_axis`](Self::keyinput_gamepad_axis) with every argument.
    ///
    /// Left stick X (vertical=false) or Y (vertical=true), deadzoned.
    pub fn keyinput_gamepad_axis_with(&self, vertical: bool) -> f32 {
        let s = self.gamepad_stick();
        if vertical { s.y } else { s.x }
    }

    /// Left (right=false) or right trigger, 0..1.
    ///
    /// Uses `right = false`; [`keyinput_gamepad_trigger_with`](Self::keyinput_gamepad_trigger_with) takes every argument.
    pub fn keyinput_gamepad_trigger(&self) -> f32 { self.keyinput_gamepad_trigger_with(false) }
    /// [`keyinput_gamepad_trigger`](Self::keyinput_gamepad_trigger) with every argument.
    ///
    /// Left (right=false) or right trigger, 0..1.
    pub fn keyinput_gamepad_trigger_with(&self, right: bool) -> f32 { self.gamepad_trigger_with(right) }

    // -----------------------------------------------------------------------
    // Context stack
    // -----------------------------------------------------------------------

    /// Pushes a context (menus, modal dialogs, a game layer).
    pub fn keyinput_push_context(&mut self, context: &str) {
        if context.is_empty() { return; }
        let state = &mut self.keyinput;
        debug_assert!(state.contexts.len() < KEYINPUT_MAX_CONTEXTS, "keyinput_push_context(): stack too deep (missing keyinput_pop_context?)");
        if state.contexts.len() >= KEYINPUT_MAX_CONTEXTS { return; }
        state.contexts.push(context.to_string());
    }

    pub fn keyinput_pop_context(&mut self) { self.keyinput.contexts.pop(); }

    /// The active context ("global" when none is pushed).
    pub fn keyinput_context(&self) -> &str { active_context(&self.keyinput) }

    // -----------------------------------------------------------------------
    // Rebinding capture
    // -----------------------------------------------------------------------

    /// Starts rebinding capture from the next frame on. The next key chord (or
    /// a lone modifier, bound on release) replaces the keyboard half of
    /// `action`; a controller button replaces the controller half. Escape cancels.
    ///
    /// Uses `context = ""`; [`keyinput_capture_next_with`](Self::keyinput_capture_next_with) takes every argument.
    pub fn keyinput_capture_next(&mut self, action: &str) -> bool { self.keyinput_capture_next_with(action, "") }
    /// [`keyinput_capture_next`](Self::keyinput_capture_next) with every argument.
    ///
    /// Starts rebinding capture from the next frame on. The next key chord (or
    /// a lone modifier, bound on release) replaces the keyboard half of
    /// `action`; a controller button replaces the controller half. Escape cancels.
    pub fn keyinput_capture_next_with(&mut self, action: &str, context: &str) -> bool {
        if action.is_empty() { return false; }
        let frame = self.frame_count;
        let state = &mut self.keyinput;
        state.capturing = true;
        state.capture_action = action.to_string();
        state.capture_context = if context.is_empty() { active_context(state).to_string() } else { context.to_string() };
        state.capture_frame = frame;
        state.capture_modifier = Key::None;
        state.capture_modifier_dirty = false;
        true
    }

    pub fn keyinput_cancel_capture(&mut self) {
        let frame = self.frame_count;
        finish_capture(&mut self.keyinput, frame);
        self.keyinput.suppress_action.clear();
    }

    pub fn keyinput_capturing(&self) -> bool { self.keyinput.capturing }

    pub fn keyinput_capturing_action(&self) -> &str { if self.keyinput.capturing { &self.keyinput.capture_action } else { "" } }

    // -----------------------------------------------------------------------
    // Chords
    // -----------------------------------------------------------------------

    /// Display string: "Ctrl+S", "Pad A" or "Ctrl+S / Pad A"; "" when unbound.
    pub fn keyinput_binding_chord(&self, action: &str) -> String {
        let Some(b) = find_binding(&self.keyinput, action, active_context(&self.keyinput)) else { return String::new() };
        let mut out = String::new();
        if b.has_key() { out = keyinput_chord_to_string(b.key, b.mods); }
        if let Some(p) = b.pad {
            if !out.is_empty() { out += " / "; }
            out += "Pad ";
            out += gamepad_button_name(p);
        }
        out
    }

    pub fn keyinput_binding_count(&self) -> i32 { self.keyinput.bindings.len() as i32 }

    /// Every binding (read-only).
    pub fn keyinput_bindings(&self) -> &[KeyInputBinding] { &self.keyinput.bindings }

    /// Action id already using the same chord in an active context, or "".
    pub fn keyinput_conflict(&self, action: &str) -> String {
        let top = active_context(&self.keyinput);
        let Some(si) = find_binding_index(&self.keyinput, action, top) else { return String::new() };
        let source = &self.keyinput.bindings[si];
        if source.empty() { return String::new(); }
        for (i, other) in self.keyinput.bindings.iter().enumerate() {
            if i == si || !other.enabled || other.action == action { continue; }
            if !context_active(other, top) { continue; }
            if source.has_key() && other.has_key() && other.key == source.key && mod_bits(other.mods) == mod_bits(source.mods) {
                return other.action.clone();
            }
            if source.is_gamepad() && other.pad == source.pad { return other.action.clone(); }
        }
        String::new()
    }

    // -----------------------------------------------------------------------
    // Persistence: one binding per line, "context|action = Ctrl+S, Pad A".
    // Bounded parsing: long lines and excess bindings are skipped, never trusted.
    // -----------------------------------------------------------------------

    /// Persists every binding.
    pub fn keyinput_save_to_string(&self) -> String {
        let mut out = String::from("# VanGUI key bindings\n");
        let bad = |s: &str| s.contains(['|', '=', '\n', '\r']);
        for b in &self.keyinput.bindings {
            if b.empty() || bad(&b.action) || bad(&b.context) { continue; }
            out += &b.context;
            out.push('|');
            out += &b.action;
            out += " = ";
            let mut first = true;
            if b.has_key() {
                out += &keyinput_chord_to_string(b.key, b.mods);
                first = false;
            }
            if let Some(p) = b.pad {
                if !first { out += ", "; }
                out += "Pad ";
                out += gamepad_button_name(p);
            }
            if !b.allow_repeat { out += ", NoRepeat"; }
            out.push('\n');
        }
        out
    }

    /// Loads bindings saved by keyinput_save_to_string(); malformed lines are
    /// skipped. Returns the number of bindings loaded.
    ///
    /// Uses `replace = true`; [`keyinput_load_from_string_with`](Self::keyinput_load_from_string_with) takes every argument.
    pub fn keyinput_load_from_string(&mut self, text: &str) -> i32 { self.keyinput_load_from_string_with(text, true) }
    /// [`keyinput_load_from_string`](Self::keyinput_load_from_string) with every argument.
    ///
    /// Loads bindings saved by keyinput_save_to_string(); malformed lines are
    /// skipped. Returns the number of bindings loaded.
    pub fn keyinput_load_from_string_with(&mut self, text: &str, replace: bool) -> i32 {
        if replace { self.keyinput.bindings.clear(); }
        let mut loaded = 0;
        for raw in text.split('\n') {
            let line = trim_copy(raw);
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.len() > 512 { continue; }
            let (Some(eq), Some(bar)) = (line.find('='), line.find('|')) else { continue };
            if bar > eq { continue; }
            let context = trim_copy(&line[..bar]);
            let action = trim_copy(&line[bar + 1..eq]);
            if action.is_empty() || context.is_empty() { continue; }
            let mut any = false;
            let mut no_repeat = false;
            for tok in line[eq + 1..].split(',') {
                let token = trim_copy(tok);
                if token.is_empty() { continue; }
                if upper_copy(&token) == "NOREPEAT" {
                    no_repeat = true;
                    continue;
                }
                if self.keyinput_bind_chord_with(&action, &token, &context) { any = true; }
            }
            if any {
                if no_repeat { let _ = self.keyinput_set_repeat_with(&action, false, &context); }
                loaded += 1;
            }
        }
        loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;

    fn frame(ctx: &mut Context, events: &[Event]) {
        ctx.feed_events(events);
        ctx.new_frame();
        ctx.render();
    }

    #[test]
    fn chords_round_trip() {
        for i in 1..KEY_COUNT {
            let k = Key::from_index(i).unwrap();
            let name = key_name(k);
            if name.is_empty() { continue; }
            assert_eq!(key_from_name(&name), k, "{name}");
        }
        assert_eq!(keyinput_chord_from_string("Ctrl+Shift+S"), Some((Key::S, ModFlags::CTRL | ModFlags::SHIFT)));
        assert_eq!(keyinput_chord_from_string(" shift "), Some((Key::LeftShift, ModFlags::NONE)));
        assert_eq!(keyinput_chord_from_string("Ctrl+A+B"), None);
        assert_eq!(keyinput_chord_to_string(Key::F5, ModFlags::ALT), "Alt+F5");
        assert_eq!(gamepad_button_from_string("dpad-up"), Some(GamepadButton::DPadUp));
        assert_eq!(gamepad_button_from_string("cross"), Some(GamepadButton::A));
    }

    #[test]
    fn bind_press_contexts_and_persistence() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        assert!(ctx.keyinput_bind_chord("save", "Ctrl+S"));
        assert!(ctx.keyinput_bind_chord("confirm", "Enter"));
        assert!(ctx.keyinput_bind_chord("confirm", "Pad A"));
        assert!(ctx.keyinput_bind_chord_with("menu.close", "Escape", "menu"));
        assert_eq!(ctx.keyinput_binding_chord("confirm"), "Enter / Pad A");

        frame(&mut ctx, &[Event::make_key(Key::LeftControl, true, ModFlags::CTRL), Event::make_key(Key::S, true, ModFlags::CTRL)]);
        assert!(ctx.keyinput_pressed("save"));
        frame(&mut ctx, &[Event::make_key(Key::S, false, ModFlags::CTRL), Event::make_key(Key::LeftControl, false, ModFlags::NONE)]);
        assert!(!ctx.keyinput_pressed("save"));

        // Context-only action.
        frame(&mut ctx, &[Event::make_key(Key::Escape, true, ModFlags::NONE)]);
        assert!(!ctx.keyinput_pressed("menu.close"));
        ctx.keyinput_push_context("menu");
        assert!(ctx.keyinput_pressed("menu.close"));
        ctx.keyinput_pop_context();
        frame(&mut ctx, &[Event::make_key(Key::Escape, false, ModFlags::NONE)]);

        let saved = ctx.keyinput_save_to_string();
        assert!(saved.contains("global|confirm = Enter, Pad A"));
        let mut other = Context::new();
        assert_eq!(other.keyinput_load_from_string(&saved), 3);
        assert_eq!(other.keyinput_binding_chord("save"), "Ctrl+S");
    }

    #[test]
    fn capture_rebinds_next_chord() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        frame(&mut ctx, &[]);
        ctx.keyinput_bind("jump", Key::Space);
        assert!(ctx.keyinput_capture_next("jump"));
        frame(&mut ctx, &[Event::make_key(Key::J, true, ModFlags::NONE)]);
        assert!(!ctx.keyinput_capturing());
        assert_eq!(ctx.keyinput_binding_chord("jump"), "J");
        // The capturing press does not also fire the action.
        assert!(!ctx.keyinput_pressed("jump"));
    }
}
