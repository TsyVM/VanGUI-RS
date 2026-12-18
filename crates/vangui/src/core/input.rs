//! Input queries, item status, clipboard and routed shortcuts
//! (port of `src/core/vg_input.vg`, plus `is_key_owned` from `vg_compat.vg`).
//!
//! Item queries refer to the last submitted item. Repeat timing follows
//! `Config::key_repeat_delay` / `key_repeat_rate`. Shortcut routing: each call
//! claims a route for its chord with a score (active item 1, over-focused 4,
//! focused 100 − depth, global 250); last frame's winner fires.

use crate::core::context::Context;
use crate::core::flags::{ConfigFlags, HoveredFlags, InputFlags};
use crate::core::input_types::{Key, ModFlags, MouseButton, MouseCursor, KEY_COUNT, MOUSE_COUNT};
use crate::core::math::maxf;
use crate::core::types::{length_sq, Id, Rect, Vec2};
use crate::core::window_state::is_popup_kind;

/// One shortcut route claim.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShortcutRoute {
    pub chord: u32,
    pub owner: Id,
    pub score: u8,
}

const KEY_NAMES: [&str; KEY_COUNT] = [
    "None", "Space", "'", ",", "-", ".", "/",
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", ";", "=",
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
    "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
    "[", "\\", "]", "`",
    "Escape", "Enter", "Tab", "Backspace", "Insert", "Delete",
    "RightArrow", "LeftArrow", "DownArrow", "UpArrow", "PageUp", "PageDown", "Home", "End",
    "CapsLock", "ScrollLock", "NumLock", "PrintScreen", "Pause",
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    "Keypad0", "Keypad1", "Keypad2", "Keypad3", "Keypad4", "Keypad5", "Keypad6", "Keypad7", "Keypad8", "Keypad9",
    "KeypadDecimal", "KeypadDivide", "KeypadMultiply", "KeypadSubtract", "KeypadAdd", "KeypadEnter", "KeypadEqual",
    "LeftShift", "LeftCtrl", "LeftAlt", "LeftSuper", "RightShift", "RightCtrl", "RightAlt", "RightSuper", "Menu",
    "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    "AppBack", "AppForward", "Oem102",
];

/// Display name of a key.
pub fn get_key_name(key: Key) -> &'static str { KEY_NAMES.get(key.index()).copied().unwrap_or("Unknown") }

impl Context {
    // -----------------------------------------------------------------------
    // Item status
    // -----------------------------------------------------------------------

    /// Is the last item hovered (with the relaxations and delays of `flags`)?
    ///
    /// Uses `flags = HoveredFlags::NONE`; [`is_item_hovered_with`](Self::is_item_hovered_with) takes every argument.
    pub fn is_item_hovered(&self) -> bool { self.is_item_hovered_with(HoveredFlags::NONE) }
    /// [`is_item_hovered`](Self::is_item_hovered) with every argument.
    ///
    /// Is the last item hovered (with the relaxations and delays of `flags`)?
    pub fn is_item_hovered_with(&self, flags: HoveredFlags) -> bool {
        let is = &self.item_state;
        let mut f = flags;
        if f.intersects(HoveredFlags::FOR_TOOLTIP) {
            let nav = self.nav_enabled && self.nav_focus_visible && self.nav_focused_id == is.last_item_id;
            let user = if nav { self.style.hover_flags_for_tooltip_nav } else { self.style.hover_flags_for_tooltip_mouse };
            let def = if nav {
                HoveredFlags::NO_SHARED_DELAY | HoveredFlags::DELAY_NORMAL | HoveredFlags::ALLOW_WHEN_DISABLED
            } else {
                HoveredFlags::STATIONARY | HoveredFlags::DELAY_SHORT | HoveredFlags::ALLOW_WHEN_DISABLED
            };
            f |= if user != 0 { HoveredFlags(user) } else { def };
            if nav { return true; }
        }
        let bit = |b: HoveredFlags| f.intersects(b);
        let mut hovered = is.last_item_hovered;
        let relaxed = bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP) || bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
            || bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_ITEM) || bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_WINDOW)
            || bit(HoveredFlags::ALLOW_WHEN_DISABLED);
        if !hovered && relaxed {
            if let Some(wi) = self.current_window {
                let w = self.win(wi);
                hovered = is.last_item_rect.intersect(w.clip_rect).contains(self.input.mouse_pos);
                if hovered && self.hovered_window != Some(wi) {
                    let by_popup = self.hovered_root.is_some_and(|hr| is_popup_kind(self.win(hr).kind) && Some(hr) != w.root);
                    hovered = if by_popup { bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP) } else { bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_WINDOW) };
                }
                if hovered && is.active_id != Id::NONE && is.active_id != is.last_item_id
                    && !bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) && !bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_ITEM)
                {
                    hovered = false;
                }
                if hovered && is.last_item_disabled && !bit(HoveredFlags::ALLOW_WHEN_DISABLED) { hovered = false; }
                if hovered && !is.last_item_disabled && !bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_ITEM) && is.hovered_id != Id::NONE
                    && is.hovered_id != is.last_item_id && !bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                    && !bit(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP) && !bit(HoveredFlags::ALLOW_WHEN_OVERLAPPED_BY_WINDOW)
                {
                    hovered = false;
                }
            }
        }
        if !hovered { return false; }
        if bit(HoveredFlags::DELAY_NONE) { return true; }
        let own_timer = is.last_item_hovered && is.last_item_id != Id::NONE && is.hovered_id_prev == is.last_item_id;
        if bit(HoveredFlags::STATIONARY) {
            let rested = if own_timer { self.hover_item_stationary } else { self.mouse_stationary_timer >= self.style.hover_stationary_delay };
            if !rested { return false; }
        }
        let timer = if bit(HoveredFlags::NO_SHARED_DELAY) && own_timer {
            is.hovered_id_timer
        } else if own_timer {
            maxf(is.hovered_id_timer, self.hover_delay_timer)
        } else {
            self.mouse_stationary_timer
        };
        if bit(HoveredFlags::DELAY_SHORT) && timer < self.style.hover_delay_short { return false; }
        if bit(HoveredFlags::DELAY_NORMAL) && timer < self.style.hover_delay_normal { return false; }
        true
    }

    pub fn is_item_active(&self) -> bool { self.item_state.last_item_id != Id::NONE && self.item_state.active_id == self.item_state.last_item_id }
    pub fn is_item_focused(&self) -> bool {
        let id = self.item_state.last_item_id;
        id != Id::NONE && (self.focus_id == id || self.nav_focused_id == id)
    }
    /// `is_item_clicked` with the default arguments.
    ///
    /// Uses `b = MouseButton::Left`; [`is_item_clicked_with`](Self::is_item_clicked_with) takes every argument.
    pub fn is_item_clicked(&self) -> bool { self.is_item_clicked_with(MouseButton::Left) }
    /// [`is_item_clicked`](Self::is_item_clicked) with every argument.
    pub fn is_item_clicked_with(&self, b: MouseButton) -> bool { self.is_item_hovered() && self.input.is_mouse_clicked(b) }
    /// `is_item_double_clicked` with the default arguments.
    ///
    /// Uses `b = MouseButton::Left`; [`is_item_double_clicked_with`](Self::is_item_double_clicked_with) takes every argument.
    pub fn is_item_double_clicked(&self) -> bool { self.is_item_double_clicked_with(MouseButton::Left) }
    /// [`is_item_double_clicked`](Self::is_item_double_clicked) with every argument.
    pub fn is_item_double_clicked_with(&self, b: MouseButton) -> bool { self.is_item_hovered() && self.input.is_mouse_double_clicked(b) }
    pub fn is_item_toggled_open(&self) -> bool { self.item_state.toggled }
    pub fn is_item_edited(&self) -> bool { self.item_state.edited }
    pub fn is_item_activated(&self) -> bool { self.item_state.activated }
    pub fn is_item_deactivated(&self) -> bool { self.item_state.deactivated }
    pub fn is_item_deactivated_after_edit(&self) -> bool { self.item_state.deactivated && self.item_state.edited_since_activation }
    pub fn is_item_visible(&self) -> bool { self.current_window.is_some() && !self.is_clipped(self.item_state.last_item_rect) }
    pub fn is_rect_visible_rect(&self, min: Vec2, max: Vec2) -> bool {
        let Some(wi) = self.current_window else { return false };
        let r = self.win(wi).clip_rect.intersect(Rect::new(min, max));
        r.width() > 0.0 && r.height() > 0.0
    }
    pub fn is_rect_visible(&self, size: Vec2) -> bool {
        let Some(wi) = self.current_window else { return false };
        let p = self.win(wi).cursor;
        self.is_rect_visible_rect(p, Vec2::new(p.x + maxf(size.x, 1.0), p.y + maxf(size.y, 1.0)))
    }
    pub fn is_any_item_hovered(&self) -> bool { self.item_state.hovered_id != Id::NONE || self.item_state.hovered_id_prev != Id::NONE }
    pub fn is_any_item_active(&self) -> bool { self.item_state.active_id != Id::NONE }
    pub fn is_any_item_focused(&self) -> bool { self.focus_id != Id::NONE || self.nav_focused_id != Id::NONE }
    pub fn get_item_id(&self) -> Id { self.item_state.last_item_id }
    pub fn get_item_rect_min(&self) -> Vec2 { self.item_state.last_item_rect.min }
    pub fn get_item_rect_max(&self) -> Vec2 { self.item_state.last_item_rect.max }
    pub fn get_item_rect_size(&self) -> Vec2 { self.item_state.last_item_rect.size() }
    pub fn set_next_item_allow_overlap(&mut self) { self.next_item_allow_overlap = true; }
    pub fn set_item_default_focus(&mut self) {
        if let Some(wi) = self.current_window {
            if self.win(wi).appearing && self.item_state.last_item_id != Id::NONE { self.nav_focused_id = self.item_state.last_item_id; }
        }
    }
    /// Keyboard focus to the `offset`-th next item (negative: the last item).
    ///
    /// Uses `offset = 0`; [`set_keyboard_focus_here_with`](Self::set_keyboard_focus_here_with) takes every argument.
    pub fn set_keyboard_focus_here(&mut self) { self.set_keyboard_focus_here_with(0) }
    /// [`set_keyboard_focus_here`](Self::set_keyboard_focus_here) with every argument.
    ///
    /// Keyboard focus to the `offset`-th next item (negative: the last item).
    pub fn set_keyboard_focus_here_with(&mut self, offset: i32) {
        if offset < 0 {
            if self.item_state.last_item_id != Id::NONE { self.focus_id = self.item_state.last_item_id; }
            return;
        }
        self.focus_request_offset = offset;
        self.focus_request_pending = true;
    }

    // -----------------------------------------------------------------------
    // Mouse
    // -----------------------------------------------------------------------

    pub fn get_mouse_pos(&self) -> Vec2 { self.input.mouse_pos }
    pub fn is_mouse_clicked(&self, b: MouseButton) -> bool { self.input.is_mouse_clicked(b) }
    /// Clicked this frame, or (with `repeat`) a repeat tick while held.
    pub fn is_mouse_clicked_repeat(&self, b: MouseButton, repeat: bool) -> bool {
        let i = b.index();
        if self.input.mouse_clicked.get(i) { return true; }
        if !repeat || !self.input.mouse_down.get(i) { return false; }
        let delay = self.config.key_repeat_delay;
        let rate = maxf(self.config.key_repeat_rate, 0.001);
        let t = self.input.mouse_down_duration[i];
        if t < delay { return false; }
        ((t - delay) / rate).floor() != (maxf(t - self.delta_time - delay, -rate) / rate).floor()
    }
    pub fn is_mouse_double_clicked(&self, b: MouseButton) -> bool { self.input.is_mouse_double_clicked(b) }
    pub fn is_mouse_down(&self, b: MouseButton) -> bool { self.input.is_mouse_down(b) }
    pub fn is_mouse_released(&self, b: MouseButton) -> bool { self.input.is_mouse_released(b) }
    pub fn get_mouse_clicked_count(&self, b: MouseButton) -> i32 {
        let i = b.index();
        if self.input.mouse_clicked.get(i) { self.input.mouse_clicked_count[i] } else { 0 }
    }
    /// Is the mouse in the rectangle (clipped by the current window when `clip`)?
    pub fn is_mouse_hovering_rect(&self, mn: Vec2, mx: Vec2, clip: bool) -> bool {
        let mut r = Rect::new(mn, mx);
        if clip {
            if let Some(wi) = self.current_window { r = r.intersect(self.win(wi).clip_rect); }
        }
        let pad = self.style.touch_extra_padding;
        r.min -= pad;
        r.max += pad;
        r.contains(self.input.mouse_pos)
    }
    /// Held and moved past the threshold (negative: Config::mouse_drag_threshold).
    ///
    /// Uses `lock_threshold = -1.0`; [`is_mouse_dragging_with`](Self::is_mouse_dragging_with) takes every argument.
    pub fn is_mouse_dragging(&self, b: MouseButton) -> bool { self.is_mouse_dragging_with(b, -1.0) }
    /// [`is_mouse_dragging`](Self::is_mouse_dragging) with every argument.
    ///
    /// Held and moved past the threshold (negative: Config::mouse_drag_threshold).
    pub fn is_mouse_dragging_with(&self, b: MouseButton, lock_threshold: f32) -> bool {
        let i = b.index();
        if !self.input.mouse_down.get(i) { return false; }
        let t = if lock_threshold < 0.0 { self.config.mouse_drag_threshold } else { lock_threshold };
        length_sq(self.input.mouse_pos - self.input.mouse_clicked_pos[i]) >= t * t
    }
    /// `get_mouse_drag_delta` with the default arguments.
    ///
    /// Uses `b = MouseButton::Left`, `lock_threshold = -1.0`; [`get_mouse_drag_delta_with`](Self::get_mouse_drag_delta_with) takes every argument.
    pub fn get_mouse_drag_delta(&self) -> Vec2 { self.get_mouse_drag_delta_with(MouseButton::Left, -1.0) }
    /// [`get_mouse_drag_delta`](Self::get_mouse_drag_delta) with every argument.
    pub fn get_mouse_drag_delta_with(&self, b: MouseButton, lock_threshold: f32) -> Vec2 {
        let i = b.index();
        if !self.input.mouse_down.get(i) && !self.input.mouse_released.get(i) { return Vec2::ZERO; }
        let d = self.input.mouse_pos - self.input.mouse_clicked_pos[i];
        let t = if lock_threshold < 0.0 { self.config.mouse_drag_threshold } else { lock_threshold };
        if length_sq(d) >= t * t { d } else { Vec2::ZERO }
    }
    /// `reset_mouse_drag_delta` with the default arguments.
    ///
    /// Uses `b = MouseButton::Left`; [`reset_mouse_drag_delta_with`](Self::reset_mouse_drag_delta_with) takes every argument.
    pub fn reset_mouse_drag_delta(&mut self) { self.reset_mouse_drag_delta_with(MouseButton::Left) }
    /// [`reset_mouse_drag_delta`](Self::reset_mouse_drag_delta) with every argument.
    pub fn reset_mouse_drag_delta_with(&mut self, b: MouseButton) {
        let i = b.index();
        if i < MOUSE_COUNT { self.input.mouse_clicked_pos[i] = self.input.mouse_pos; }
    }
    pub fn get_mouse_cursor(&self) -> MouseCursor { self.mouse_cursor }
    pub fn is_any_mouse_down(&self) -> bool { self.input.mouse_down.any() }
    /// The mouse (or `pos`) is a real position (not the "no mouse" sentinel).
    ///
    /// Uses `pos = None`; [`is_mouse_pos_valid_with`](Self::is_mouse_pos_valid_with) takes every argument.
    pub fn is_mouse_pos_valid(&self) -> bool { self.is_mouse_pos_valid_with(None) }
    /// [`is_mouse_pos_valid`](Self::is_mouse_pos_valid) with every argument.
    ///
    /// The mouse (or `pos`) is a real position (not the "no mouse" sentinel).
    pub fn is_mouse_pos_valid_with(&self, pos: Option<Vec2>) -> bool {
        let p = pos.unwrap_or(self.input.mouse_pos);
        p.x.is_finite() && p.y.is_finite() && p.x > -1e37 && p.y > -1e37
    }
    /// Platform backends: false when Config::flags has NO_MOUSE_CURSOR_CHANGE.
    pub fn backend_may_change_cursor(&self) -> bool { !self.config.flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE) }

    // -----------------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------------

    pub fn is_key_down(&self, k: Key) -> bool { self.input.is_key_down(k) }
    pub fn is_key_released(&self, k: Key) -> bool { self.input.is_key_released(k) }
    pub fn is_key_pressed(&self, k: Key) -> bool { self.input.is_key_pressed(k) }
    /// Pressed this frame, or a repeat tick while held.
    pub fn is_key_pressed_repeat(&self, key: Key) -> bool {
        let i = key.index();
        if i >= KEY_COUNT || !self.input.keys_down.get(i) { return false; }
        if self.input.keys_pressed.get(i) { return true; }
        let delay = self.config.key_repeat_delay;
        let rate = maxf(self.config.key_repeat_rate, 0.001);
        let t = self.input.key_down_duration[i];
        if t < delay { return false; }
        let prev = t - self.delta_time;
        ((t - delay) / rate).floor() != (maxf(prev - delay, -rate) / rate).floor()
    }
    /// Repeat ticks this frame for a held key (0, 1, or more on a hitch; at most 64).
    pub fn get_key_pressed_amount(&self, key: Key, repeat_delay: f32, rate: f32) -> i32 {
        let i = key.index();
        if i >= KEY_COUNT || !self.input.keys_down.get(i) { return 0; }
        let t = self.input.key_down_duration[i];
        if t == 0.0 { return 1; }
        if rate.is_nan() || rate <= 0.0 || !repeat_delay.is_finite() || t < repeat_delay { return 0; }
        let prev = t - self.delta_time;
        let count = ((t - repeat_delay) / rate) as i32 - if prev < repeat_delay { -1 } else { ((prev - repeat_delay) / rate) as i32 };
        count.clamp(0, 64)
    }
    /// `key` pressed with exactly `mods` held.
    ///
    /// Uses `repeat = false`; [`is_key_chord_pressed_with`](Self::is_key_chord_pressed_with) takes every argument.
    pub fn is_key_chord_pressed(&self, mods: ModFlags, key: Key) -> bool { self.is_key_chord_pressed_with(mods, key, false) }
    /// [`is_key_chord_pressed`](Self::is_key_chord_pressed) with every argument.
    ///
    /// `key` pressed with exactly `mods` held.
    pub fn is_key_chord_pressed_with(&self, mods: ModFlags, key: Key, repeat: bool) -> bool {
        if self.input.mod_flags != mods { return false; }
        if repeat { self.is_key_pressed_repeat(key) } else { self.input.is_key_pressed(key) }
    }
    pub fn get_key_mods(&self) -> ModFlags { self.input.mod_flags }

    /// Ownership lasts while it is refreshed every frame.
    pub fn is_key_owned(&self, key: Key) -> bool {
        let k = key.index();
        k < KEY_COUNT && self.key_owner[k] != Id::NONE && self.key_owner_frame[k] + 1 >= self.frame_count
    }

    /// Unrouted shortcut: `mods` exactly and `key` pressed, unless the key is owned.
    pub fn shortcut_simple(&self, mods: ModFlags, key: Key) -> bool {
        !self.is_key_owned(key) && self.input.mod_flags == mods && self.input.is_key_pressed(key)
    }

    /// Routed shortcut (see the module docs for the routing rules).
    ///
    /// Uses `flags = InputFlags::NONE`; [`shortcut_with`](Self::shortcut_with) takes every argument.
    pub fn shortcut(&mut self, mods: ModFlags, key: Key) -> bool { self.shortcut_with(mods, key, InputFlags::NONE) }
    /// [`shortcut`](Self::shortcut) with every argument.
    ///
    /// Routed shortcut (see the module docs for the routing rules).
    pub fn shortcut_with(&mut self, mods: ModFlags, key: Key, flags: InputFlags) -> bool {
        let k = key.index();
        if k == 0 || k >= KEY_COUNT { return false; }
        let always = flags.has(InputFlags::ROUTE_ALWAYS);
        let w = self.current_window;
        let root = w.map(|wi| self.win(wi).root.unwrap_or(wi));
        let mut owner = match w {
            Some(wi) => match root.filter(|_| flags.has(InputFlags::ROUTE_FROM_ROOT_WINDOW)) {
                Some(r) => self.win(r).id,
                None => self.win(wi).id,
            },
            None => Id::NONE,
        };
        let score: u8; // C++ starts it at 255; every route below sets it before use
        if !always {
            if flags.has(InputFlags::ROUTE_ACTIVE) {
                owner = self.item_state.active_id;
                if owner == Id::NONE { return false; }
                score = 1;
            } else if flags.has(InputFlags::ROUTE_OVER_FOCUSED) {
                score = 4;
            } else if flags.has(InputFlags::ROUTE_GLOBAL) || flags.has(InputFlags::ROUTE_UNLESS_BG_FOCUSED) {
                if flags.has(InputFlags::ROUTE_UNLESS_BG_FOCUSED) && self.focused_window.is_none() { return false; }
                score = 250;
            } else {
                let Some(root) = root else { return false };
                if self.focused_window != Some(root) { return false; }
                let mut depth = 0;
                let mut p = w;
                while let Some(pw) = p {
                    if pw == root || depth >= 40 { break; }
                    depth += 1;
                    p = self.win(pw).parent;
                }
                score = (100 - depth) as u8;
            }
            let active = self.item_state.active_id;
            if active != Id::NONE && active != owner && !flags.has(InputFlags::ROUTE_OVER_ACTIVE) && !flags.has(InputFlags::ROUTE_ACTIVE) {
                return false;
            }
            let typing = self.focus_id != Id::NONE && self.want_text_input_this_frame;
            if typing && !mods.has(ModFlags::CTRL) && !mods.has(ModFlags::ALT) && !mods.has(ModFlags::SUPER) { return false; }
            if self.is_key_owned(key) && self.key_owner[k] != owner { return false; }
            let chord = ((mods.bits() as u32) << 16) | k as u32;
            match self.routes_cur.iter_mut().find(|r| r.chord == chord) {
                None => {
                    if self.routes_cur.len() < 1024 { self.routes_cur.push(ShortcutRoute { chord, owner, score }); }
                }
                Some(best) => {
                    if score < best.score {
                        best.owner = owner;
                        best.score = score;
                    }
                }
            }
            let winner = match self.routes_prev.iter().find(|r| r.chord == chord) {
                Some(p) => p.owner,
                None => self.routes_cur.iter().find(|r| r.chord == chord).map_or(owner, |r| r.owner),
            };
            if winner != owner { return false; }
        }
        if self.input.mod_flags != mods { return false; }
        if flags.has(InputFlags::REPEAT) { self.is_key_pressed_repeat(key) } else { self.input.is_key_pressed(key) }
    }

    // -----------------------------------------------------------------------
    // Clipboard
    // -----------------------------------------------------------------------

    /// Clipboard text (the backend's handler, or the internal buffer).
    pub fn get_clipboard_text(&mut self) -> String {
        if let Some(f) = self.get_clipboard_fn.as_mut() { return f().unwrap_or_default(); }
        self.clipboard_text.clone()
    }
    pub fn set_clipboard_text(&mut self, text: &str) {
        if let Some(f) = self.set_clipboard_fn.as_mut() {
            f(text);
            return;
        }
        self.clipboard_text = text.to_string();
    }
    /// Installs the platform clipboard (both `None` = the internal buffer).
    pub fn set_clipboard_handlers(&mut self, get: Option<crate::core::context::ClipboardGetFn>, set: Option<crate::core::context::TextFn>) {
        self.get_clipboard_fn = get;
        self.set_clipboard_fn = set;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;

    #[test]
    fn key_names() {
        assert_eq!(get_key_name(Key::A), "A");
        assert_eq!(get_key_name(Key::Oem102), "Oem102");
        assert_eq!(get_key_name(Key::KpEnter), "KeypadEnter");
    }

    #[test]
    fn key_repeat_timing() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.05);
        ctx.feed_event(Event::make_key(Key::A, true, ModFlags::NONE));
        ctx.new_frame();
        assert!(ctx.is_key_pressed(Key::A) && ctx.is_key_pressed_repeat(Key::A));
        assert_eq!(ctx.get_key_pressed_amount(Key::A, 0.275, 0.05), 1);
        ctx.render();
        let mut repeats = 0;
        for _ in 0..20 {
            ctx.new_frame();
            if ctx.is_key_pressed_repeat(Key::A) { repeats += 1; }
            ctx.render();
        }
        // 20 frames × 50 ms = 1 s held: first repeat at 0.275 s, then every 50 ms.
        assert!((13..=16).contains(&repeats), "{repeats}");
    }

    #[test]
    fn clipboard_internal_and_handler() {
        let mut ctx = Context::new();
        ctx.set_clipboard_text("abc");
        assert_eq!(ctx.get_clipboard_text(), "abc");
        ctx.set_clipboard_handlers(Some(Box::new(|| Some("os".to_string()))), Some(Box::new(|_| {})));
        assert_eq!(ctx.get_clipboard_text(), "os");
    }

    #[test]
    fn global_shortcut_fires_once_routed() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.feed_event(Event::make_key(Key::LeftControl, true, ModFlags::NONE));
        ctx.feed_event(Event::make_key(Key::S, true, ModFlags::NONE));
        ctx.new_frame();
        assert!(ctx.shortcut_with(ModFlags::CTRL, Key::S, InputFlags::ROUTE_GLOBAL));
        assert!(!ctx.shortcut_with(ModFlags::SHIFT, Key::S, InputFlags::ROUTE_GLOBAL));
        ctx.render();
    }
}
