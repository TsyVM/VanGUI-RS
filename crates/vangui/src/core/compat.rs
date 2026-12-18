//! 1.x parity: input routing, allocator hooks, debug tools, the controller
//! queries and the remaining small APIs of VanGUI 1.x (port of
//! `src/core/vg_compat.vg`, `src/core/vg_compat_1x.vg` and the query half of
//! `src/core/vg_controller.vg`).
//!
//! C++ → Rust: the `va_list` text variants (`text_colored_v`, `set_tooltip_v`,
//! ...) have no Rust form — every Rust text function takes a formatted `&str`
//! (`ctx.text_colored(col, &format!(...))`); `tree_node_fmt(str_id, fmt, ...)`
//! is [`Context::tree_node_fmt`]; out-parameters are return values.

use std::alloc::{alloc, dealloc, Layout};
use std::sync::Mutex;

use crate::core::config::VERSION_STR;
use crate::core::context::Context;
use crate::core::flags::{InputFlags, ITEM_FLAG_NO_TAB_STOP};
use crate::core::input_types::{GamepadAxis, GamepadState, Key, ModFlags, MouseButton, MouseCursor, KEY_COUNT, MOUSE_COUNT};
use crate::core::style::color_convert_hsv_to_rgb;
use crate::core::style_types::{Style, StyleColor};
use crate::core::types::{Color, DrawIdx, DrawVert, Id, Rect, TextureId, Vec2, Vec4};

/// Where mouse input comes from (`VgMouseSource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[repr(u8)]
pub enum MouseSource {
    #[default]
    Mouse = 0,
    TouchScreen,
    Pen,
}

/// The shortcut set by `set_next_item_shortcut()`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ItemShortcut {
    pub mods: ModFlags,
    pub key: Key,
    pub global: bool,
}

/// The payload being dragged (1.x GetDragDropPayload / VanGuiPayload).
#[derive(Clone, Copy, Debug)]
pub struct Payload<'a> {
    pub data: &'a [u8],
    /// Valid until the end of the frame.
    pub data_type: &'a str,
    /// Hovering a target that accepted it this frame.
    pub preview: bool,
    /// The mouse button was released this frame.
    pub delivery: bool,
}

impl Payload<'_> {
    pub fn is_data_type(&self, t: &str) -> bool { t == self.data_type }
    pub fn is_preview(&self) -> bool { self.preview }
    pub fn is_delivery(&self) -> bool { self.delivery }
}

// FreeType hinting flags (`VgFreeTypeFlags_*`), edited by debug_edit_font_loader_flags().
pub const FREETYPE_FLAGS_NONE: u32 = 0;
pub const FREETYPE_FLAGS_NO_HINTING: u32 = 1 << 0;
pub const FREETYPE_FLAGS_NO_AUTO_HINT: u32 = 1 << 1;
pub const FREETYPE_FLAGS_FORCE_AUTO_HINT: u32 = 1 << 2;
pub const FREETYPE_FLAGS_LIGHT_HINTING: u32 = 1 << 3;
pub const FREETYPE_FLAGS_MONO_HINTING: u32 = 1 << 4;
pub const FREETYPE_FLAGS_BOLD: u32 = 1 << 5;
pub const FREETYPE_FLAGS_OBLIQUE: u32 = 1 << 6;
pub const FREETYPE_FLAGS_MONOCHROME: u32 = 1 << 7;

// ---------------------------------------------------------------------------
// Allocator hooks (process-wide, like the C++ statics)
// ---------------------------------------------------------------------------

/// Allocation hook: (size, user data) → pointer (null on failure).
pub type MemAllocFunc = fn(usize, usize) -> *mut u8;
/// Free hook: (pointer, user data).
pub type MemFreeFunc = fn(*mut u8, usize);

#[derive(Clone, Copy)]
struct AllocatorHooks {
    alloc: MemAllocFunc,
    free: MemFreeFunc,
    user: usize,
}

const ALLOC_HEADER: usize = 16;

fn default_alloc(size: usize, _user: usize) -> *mut u8 {
    let Some(total) = size.checked_add(ALLOC_HEADER) else { return core::ptr::null_mut() };
    let Ok(layout) = Layout::from_size_align(total, ALLOC_HEADER) else { return core::ptr::null_mut() };
    // SAFETY: layout has a nonzero size (at least the header).
    let p = unsafe { alloc(layout) };
    if p.is_null() { return p; }
    // SAFETY: the block is at least ALLOC_HEADER bytes and 16-aligned; the size fits in the header.
    unsafe {
        (p as *mut usize).write(total);
        p.add(ALLOC_HEADER)
    }
}

fn default_free(ptr: *mut u8, _user: usize) {
    if ptr.is_null() { return; }
    // SAFETY: `ptr` came from default_alloc, which stored the block size just before it.
    unsafe {
        let base = ptr.sub(ALLOC_HEADER);
        let total = (base as *const usize).read();
        dealloc(base, Layout::from_size_align_unchecked(total, ALLOC_HEADER));
    }
}

static HOOKS: Mutex<AllocatorHooks> = Mutex::new(AllocatorHooks { alloc: default_alloc, free: default_free, user: 0 });

fn hooks() -> AllocatorHooks { *HOOKS.lock().unwrap_or_else(|e| e.into_inner()) }

/// Routes [`mem_alloc`] / [`mem_free`] through the given functions. Both or
/// neither: a custom alloc paired with the default free would corrupt the
/// heap, so passing only one restores the defaults. (Rust code allocates with
/// the global allocator; these hooks serve code that asks for raw blocks.)
pub fn set_allocator_functions(alloc_func: Option<MemAllocFunc>, free_func: Option<MemFreeFunc>, user_data: usize) {
    let mut h = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    match (alloc_func, free_func) {
        (Some(a), Some(f)) => *h = AllocatorHooks { alloc: a, free: f, user: user_data },
        _ => *h = AllocatorHooks { alloc: default_alloc, free: default_free, user: 0 },
    }
}

/// The current allocator hooks (alloc, free, user data).
pub fn get_allocator_functions() -> (MemAllocFunc, MemFreeFunc, usize) {
    let h = hooks();
    (h.alloc, h.free, h.user)
}

/// Allocates `size` bytes (at least 1) through the hooks.
pub fn mem_alloc(size: usize) -> *mut u8 {
    let h = hooks();
    (h.alloc)(size.max(1), h.user)
}

/// Frees a block from [`mem_alloc`] (null is ignored).
///
/// # Safety
/// `ptr` must come from [`mem_alloc`] with the same hooks installed, and must
/// not be used afterwards.
pub unsafe fn mem_free(ptr: *mut u8) {
    if ptr.is_null() { return; }
    let h = hooks();
    (h.free)(ptr, h.user);
}

/// "Ctrl+Shift+S" from modifiers and a key (`get_shortcut_label`).
pub fn get_shortcut_label(mods: ModFlags, key: Key) -> String {
    let mut out = String::new();
    let mut append = |part: &str| {
        if part.is_empty() { return; }
        if !out.is_empty() { out.push('+'); }
        out.push_str(part);
    };
    if mods.has(ModFlags::CTRL) { append("Ctrl"); }
    if mods.has(ModFlags::SHIFT) { append("Shift"); }
    if mods.has(ModFlags::ALT) { append("Alt"); }
    if mods.has(ModFlags::SUPER) { append("Super"); }
    if key != Key::None && key.index() < KEY_COUNT { append(crate::core::input::get_key_name(key)); }
    out
}

/// 1.x VanColor::HSV / SetHSV. Inputs are clamped to 0..1 (NaN counts as 0).
pub fn color_from_hsv(h: f32, s: f32, v: f32, a: f32) -> Color {
    let unit = |v: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    let (r, g, b) = color_convert_hsv_to_rgb(unit(h), unit(s), unit(v));
    Color::from_float(unit(r), unit(g), unit(b), unit(a))
}

/// Detects header/library mismatches: compares the version string and struct
/// sizes (`VG_CHECKVERSION`). Mismatches are reported on stderr.
pub fn debug_check_version_and_data_layout(version: &str, sz_style: usize, sz_vec2: usize, sz_vec4: usize, sz_drawvert: usize,
                                           sz_drawidx: usize) -> bool {
    let mut ok = true;
    let mut check = |cond: bool, what: &str| {
        if !cond {
            ok = false;
            eprintln!("VanGUI-RS: version/layout mismatch: {what}");
        }
    };
    check(version == VERSION_STR, "version string");
    check(sz_style == core::mem::size_of::<Style>(), "sizeof(VgStyle)");
    check(sz_vec2 == core::mem::size_of::<Vec2>(), "sizeof(VgVec2)");
    check(sz_vec4 == core::mem::size_of::<Vec4>(), "sizeof(VgVec4)");
    check(sz_drawvert == core::mem::size_of::<DrawVert>(), "sizeof(VgDrawVert)");
    check(sz_drawidx == core::mem::size_of::<DrawIdx>(), "sizeof(VgDrawIdx)");
    ok
}

/// `VG_CHECKVERSION()`: true when this crate's layout is the expected one
/// (asserts in debug builds otherwise).
pub fn check_version() -> bool {
    let ok = debug_check_version_and_data_layout(VERSION_STR, core::mem::size_of::<Style>(), core::mem::size_of::<Vec2>(),
        core::mem::size_of::<Vec4>(), core::mem::size_of::<DrawVert>(), core::mem::size_of::<DrawIdx>());
    debug_assert!(ok, "Header/library mismatch (see stderr)");
    ok
}

impl Context {
    // -----------------------------------------------------------------------
    // Controller queries (vg_controller.vg)
    // -----------------------------------------------------------------------

    /// Index of the connected controller.
    pub fn gamepad_index(&self) -> i32 { self.gamepad.index }
    /// Processed axis (sticks deadzoned, triggers 0..1); 0 when disconnected.
    pub fn gamepad_axis(&self, axis: GamepadAxis) -> f32 { if self.gamepad.connected { self.gamepad.axis(axis) } else { 0.0 } }
    /// Deadzoned stick; zero when disconnected.
    ///
    /// Uses `right = false`; [`gamepad_stick_with`](Self::gamepad_stick_with) takes every argument.
    pub fn gamepad_stick(&self) -> Vec2 { self.gamepad_stick_with(false) }
    /// [`gamepad_stick`](Self::gamepad_stick) with every argument.
    ///
    /// Deadzoned stick; zero when disconnected.
    pub fn gamepad_stick_with(&self, right: bool) -> Vec2 { if self.gamepad.connected { self.gamepad.stick(right) } else { Vec2::ZERO } }
    /// Trigger 0..1; 0 when disconnected.
    ///
    /// Uses `right = false`; [`gamepad_trigger_with`](Self::gamepad_trigger_with) takes every argument.
    pub fn gamepad_trigger(&self) -> f32 { self.gamepad_trigger_with(false) }
    /// [`gamepad_trigger`](Self::gamepad_trigger) with every argument.
    ///
    /// Trigger 0..1; 0 when disconnected.
    pub fn gamepad_trigger_with(&self, right: bool) -> f32 { if self.gamepad.connected { self.gamepad.trigger(right) } else { 0.0 } }
    /// Radial stick deadzone (clamped to 0..0.9; non-finite values are ignored).
    pub fn gamepad_set_deadzone(&mut self, deadzone: f32) {
        if !deadzone.is_finite() { return; }
        self.gamepad.deadzone = deadzone.clamp(0.0, 0.9);
    }
    pub fn gamepad_deadzone(&self) -> f32 { self.gamepad.deadzone }
    /// The controller snapshot.
    pub fn gamepad_state(&self) -> &GamepadState { &self.gamepad }
    /// Requests rumble (low / high motor 0..1) for up to 10 s; false when no
    /// controller is connected. The backend reads `gamepad_state().rumble_*`.
    ///
    /// Uses `seconds = 0.2`; [`gamepad_rumble_with`](Self::gamepad_rumble_with) takes every argument.
    pub fn gamepad_rumble(&mut self, low: f32, high: f32) -> bool { self.gamepad_rumble_with(low, high, 0.2) }
    /// [`gamepad_rumble`](Self::gamepad_rumble) with every argument.
    ///
    /// Requests rumble (low / high motor 0..1) for up to 10 s; false when no
    /// controller is connected. The backend reads `gamepad_state().rumble_*`.
    pub fn gamepad_rumble_with(&mut self, low: f32, high: f32, seconds: f32) -> bool {
        if !self.gamepad.connected { return false; }
        let low = if low.is_finite() { low } else { 0.0 };
        let high = if high.is_finite() { high } else { 0.0 };
        let duration = if seconds.is_finite() { seconds.clamp(0.0, 10.0) } else { 0.0 };
        self.gamepad.rumble_low = if duration > 0.0 { low.clamp(0.0, 1.0) } else { 0.0 };
        self.gamepad.rumble_high = if duration > 0.0 { high.clamp(0.0, 1.0) } else { 0.0 };
        self.gamepad.rumble_time = duration;
        true
    }

    // -----------------------------------------------------------------------
    // Input routing
    // -----------------------------------------------------------------------

    pub fn add_mouse_source_event(&mut self, source: MouseSource) { self.mouse_source = source as i32; }

    pub fn get_mouse_source(&self) -> MouseSource {
        match self.mouse_source {
            1 => MouseSource::TouchScreen,
            2 => MouseSource::Pen,
            _ => MouseSource::Mouse,
        }
    }

    /// Analog key (e.g. a pressure-sensitive pad key): down state + 0..1 value.
    pub fn add_key_analog_event(&mut self, key: Key, down: bool, value: f32) {
        let k = key.index();
        if k == 0 || k >= KEY_COUNT { return; }
        self.key_analog[k] = if value.is_finite() { value.clamp(0.0, 1.0) } else if down { 1.0 } else { 0.0 };
        self.add_key_event(key, down);
    }

    pub fn get_key_analog_value(&self, key: Key) -> f32 {
        let k = key.index();
        if k >= KEY_COUNT || !self.input.keys_down.get(k) { return 0.0; }
        if self.key_analog[k] > 0.0 { self.key_analog[k] } else { 1.0 }
    }

    /// Records the platform's native key/scan code of the last key event (debug tools).
    pub fn set_key_event_native_data(&mut self, key: Key, native_keycode: i32, native_scancode: i32) {
        let k = key.index();
        if k == 0 || k >= KEY_COUNT { return; }
        self.key_native[k] = (native_keycode, native_scancode);
    }

    /// The platform codes last reported for `key` (`None` when none were).
    pub fn get_key_native_data(&self, key: Key) -> Option<(i32, i32)> {
        let k = key.index();
        if k == 0 || k >= KEY_COUNT { return None; }
        let (kc, sc) = self.key_native[k];
        if kc != 0 || sc != 0 { Some((kc, sc)) } else { None }
    }

    /// Identity (1.x compatibility).
    pub fn get_key_index(key: Key) -> Key { key }

    /// The button was clicked with exactly `mods` held.
    pub fn is_mouse_chord_pressed(&self, mods: ModFlags, button: MouseButton) -> bool {
        self.input.mod_flags == mods && self.input.is_mouse_clicked(button)
    }

    /// True once, `delay` seconds after a release that was not followed by another click.
    pub fn is_mouse_released_with_delay(&mut self, button: MouseButton, delay: f32) -> bool {
        let b = button.index();
        if b >= MOUSE_COUNT || !delay.is_finite() { return false; }
        // A new click cancels a pending delayed release.
        if self.input.mouse_clicked.get(b) {
            self.mouse_release_reported[b] = true;
            return false;
        }
        if self.input.mouse_released.get(b) {
            self.mouse_released_time[b] = self.time;
            self.mouse_release_reported[b] = false;
        }
        if self.mouse_release_reported[b] || self.input.mouse_down.get(b) { return false; }
        if self.time - self.mouse_released_time[b] >= delay.max(0.0) as f64 {
            self.mouse_release_reported[b] = true;
            return true;
        }
        false
    }

    /// The next item is activated when the chord is pressed while its window
    /// is focused (or anywhere with `global`).
    ///
    /// Uses `global = false`; [`set_next_item_shortcut_with`](Self::set_next_item_shortcut_with) takes every argument.
    pub fn set_next_item_shortcut(&mut self, mods: ModFlags, key: Key) { self.set_next_item_shortcut_with(mods, key, false) }
    /// [`set_next_item_shortcut`](Self::set_next_item_shortcut) with every argument.
    ///
    /// The next item is activated when the chord is pressed while its window
    /// is focused (or anywhere with `global`).
    pub fn set_next_item_shortcut_with(&mut self, mods: ModFlags, key: Key, global: bool) {
        self.set_next_item_shortcut_flags(mods, key, if global { InputFlags::ROUTE_GLOBAL } else { InputFlags::NONE });
    }

    /// `set_next_item_shortcut` with routing / tooltip flags.
    pub fn set_next_item_shortcut_flags(&mut self, mods: ModFlags, key: Key, flags: InputFlags) {
        self.next_item_shortcut = ItemShortcut { mods, key, global: flags.has(InputFlags::ROUTE_GLOBAL) };
        self.next_item_shortcut_flags = flags;
        self.next_item_shortcut_set = key.index() > 0 && key.index() < KEY_COUNT;
    }

    /// Called by item_add(): activates the item when its shortcut chord is pressed.
    pub(crate) fn apply_next_item_shortcut(&mut self, id: Id) {
        if !self.next_item_shortcut_set { return; }
        self.next_item_shortcut_set = false;
        if id == Id::NONE { return; }
        let sc = self.next_item_shortcut;
        let flags = self.next_item_shortcut_flags;
        self.next_item_shortcut_flags = InputFlags::NONE;
        if self.is_key_owned(sc.key) && self.key_owner[sc.key.index()] != id { return; }
        // Items route through their window like shortcut() (global when asked);
        // the item itself is never the "other active item" that blocks it.
        let mut route = flags.without(InputFlags::TOOLTIP);
        if !route.has(InputFlags::ROUTE_GLOBAL) && !route.has(InputFlags::ROUTE_ALWAYS) && !route.has(InputFlags::ROUTE_OVER_FOCUSED)
            && !route.has(InputFlags::ROUTE_UNLESS_BG_FOCUSED) && !route.has(InputFlags::ROUTE_ACTIVE)
        {
            route = route | InputFlags::ROUTE_FOCUSED | InputFlags::ROUTE_FROM_ROOT_WINDOW;
        }
        if sc.global { route |= InputFlags::ROUTE_GLOBAL; }
        if self.shortcut_with(sc.mods, sc.key, route | InputFlags::ROUTE_OVER_ACTIVE) { self.nav_activate_id = id; }
        // The chord in the tooltip.
        if flags.has(InputFlags::TOOLTIP) && self.item_state.last_item_hovered && self.item_state.active_id != id
            && self.hover_delay_timer >= self.style.hover_delay_normal
        {
            let label = get_shortcut_label(sc.mods, sc.key);
            self.set_tooltip(&label);
        }
    }

    /// Claims `key` for the last item while it is hovered or active:
    /// shortcut(), keyinput actions and navigation then ignore it.
    pub fn set_item_key_owner(&mut self, key: Key) -> bool {
        let k = key.index();
        let id = self.item_state.last_item_id;
        if k == 0 || k >= KEY_COUNT || id == Id::NONE { return false; }
        let hovered_or_active = self.item_state.last_item_hovered || self.item_state.active_id == id;
        if !hovered_or_active { return false; }
        if self.key_owner[k] != Id::NONE && self.key_owner[k] != id && self.key_owner_frame[k] + 1 >= self.frame_count { return false; }
        self.key_owner[k] = id;
        self.key_owner_frame[k] = self.frame_count;
        true
    }

    pub fn set_nav_cursor_visible(&mut self, visible: bool) { self.nav_focus_visible = visible; }

    // -----------------------------------------------------------------------
    // Items
    // -----------------------------------------------------------------------

    /// Drop the press the last/active item got (gestures that take over a press).
    pub fn cancel_item_press(&mut self) {
        if self.item_state.active_id != Id::NONE { self.clear_active_id(); }
        self.item_state.clicked = false;
    }

    /// A hit area over earlier items: does not move the cursor, takes the mouse
    /// from items under it, activates on mouse down. Returns (pressed, hovered, held).
    pub fn overlay_hit_area(&mut self, id: Id, p_min: Vec2, p_max: Vec2) -> (bool, bool, bool) {
        let Some(w) = self.current_window else { return (false, false, false) };
        if id == Id::NONE { return (false, false, false); }
        let bb = Rect::new(p_min, p_max);
        // Over earlier items: take their hover and any press they got this frame.
        let inside = self.hovered_window == Some(w) && bb.intersect(self.win(w).clip_rect).contains(self.input.mouse_pos)
            && self.disabled_count == 0;
        if id == self.item_state.active_id { self.item_state.active_id_alive = id; }
        let mut pressed = false;
        if inside && self.input.is_mouse_clicked(MouseButton::Left) {
            self.set_active_id(id, Some(w));
            self.item_state.activated = true;
            pressed = true;
        }
        let held = self.item_state.active_id == id && self.input.is_mouse_down(MouseButton::Left);
        if self.item_state.active_id == id && !self.input.is_mouse_down(MouseButton::Left) {
            self.clear_active_id();
            self.item_state.deactivated = true;
        }
        let is = &mut self.item_state;
        if inside { is.hovered_id = id; }
        is.last_item_id = id;
        is.last_item_rect = bb;
        is.last_item_hovered = inside;
        is.last_item_active = held;
        (pressed, inside, held)
    }

    /// Arrow + gap, as tree nodes lay out.
    pub fn get_tree_node_to_label_spacing(&self) -> f32 { self.style.font_size + self.style.item_inner_spacing.x }

    /// An image over a background colour.
    ///
    /// Uses `uv0 = Vec2::ZERO`, `uv1 = Vec2::new(1.0, 1.0)`, `bg_col = Color(0)`, `tint_col = Color::WHITE`; [`image_with_bg_with`](Self::image_with_bg_with) takes every argument.
    pub fn image_with_bg(&mut self, tex: TextureId, size: Vec2) { self.image_with_bg_with(tex, size, Vec2::ZERO, Vec2::new(1.0, 1.0), Color(0), Color::WHITE) }
    /// [`image_with_bg`](Self::image_with_bg) with every argument.
    ///
    /// An image over a background colour.
    pub fn image_with_bg_with(&mut self, tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2, bg_col: Color, tint_col: Color) {
        let Some(w) = self.current_window else { return };
        let pos = self.win(w).cursor;
        if bg_col.a() > 0 { self.win_mut(w).draw_list.add_rect_filled(pos, pos + size, bg_col); }
        self.image_with(tex, size, uv0, uv1, tint_col);
    }

    /// A style colour as floats.
    pub fn get_style_color_vec4(&self, idx: StyleColor) -> Vec4 {
        let col = self.style.colors[idx];
        Vec4::new(col.r() as f32 / 255.0, col.g() as f32 / 255.0, col.b() as f32 / 255.0, col.a() as f32 / 255.0)
    }

    /// Current font index.
    pub fn get_font(&self) -> usize { self.current_font_index }

    pub fn get_font_tex_uv_white_pixel(&self) -> Vec2 { self.font_atlas.white_pixel_uv() }

    /// Byte offset where a line of `text` should wrap for `wrap_width` pixels.
    pub fn calc_word_wrap_position(&self, text: &str, wrap_width: f32) -> usize {
        if text.is_empty() { return 0; }
        if wrap_width.is_nan() || wrap_width <= 0.0 { return text.len(); }
        crate::text::layout::calc_word_wrap_position(&self.font_atlas, self.current_font_index, text.as_bytes(), 0, wrap_width)
    }

    // -----------------------------------------------------------------------
    // Logging buttons and debug tools
    // -----------------------------------------------------------------------

    /// "Log To TTY / File / Clipboard" buttons.
    pub fn log_buttons(&mut self) {
        self.push_id("LogButtons");
        let tty = self.button("Log To TTY");
        self.same_line();
        let file = self.button("Log To File");
        self.same_line();
        let clip = self.button("Log To Clipboard");
        self.pop_id();
        if tty { self.log_to_tty(-1); }
        if file { self.log_to_file(-1); }
        if clip { self.log_to_clipboard(-1); }
    }

    /// Starts the item picker: the next clicked item's ID is reported by
    /// [`Context::debug_item_picker_result`] and logged; Escape cancels.
    pub fn debug_start_item_picker(&mut self) {
        self.debug_item_picker_active = true;
        self.debug_item_picker_result = Id::NONE;
    }

    pub fn debug_item_picker_result(&self) -> Id { self.debug_item_picker_result }

    /// Runs at the end of each frame (from end_frame).
    pub(crate) fn debug_tools_end_frame(&mut self) {
        if self.debug_item_picker_active {
            let hovered = if self.item_state.hovered_id != Id::NONE { self.item_state.hovered_id } else { self.item_state.hovered_id_prev };
            self.mouse_cursor = MouseCursor::Hand;
            if self.input.mouse_pos.x > -1e37 {
                let buf = format!("Item picker: 0x{:016X}", hovered.0);
                let p = Vec2::new(self.input.mouse_pos.x + 16.0, self.input.mouse_pos.y + 16.0);
                self.dl_text(crate::core::context::DrawTarget::Foreground, p, Color::rgba(255, 255, 0, 255), buf.as_bytes(), 0.0);
            }
            if self.input.is_key_pressed(Key::Escape) {
                self.debug_item_picker_active = false;
            } else if self.input.is_mouse_clicked(MouseButton::Left) {
                self.debug_item_picker_result = hovered;
                self.debug_item_picker_active = false;
                self.debug_log(format!("item picker: picked 0x{:016X}", hovered.0));
            }
        }
        if let Some(c) = self.debug_flash_color {
            self.debug_flash_timer -= self.delta_time.max(0.0);
            if self.debug_flash_timer <= 0.0 {
                self.style.colors[c] = self.debug_flash_backup;
                self.debug_flash_color = None;
            } else {
                let on = (self.debug_flash_timer % 0.2) > 0.1;
                self.style.colors[c] = if on { Color::rgba(255, 0, 255, 255) } else { self.debug_flash_backup };
            }
        }
    }

    /// Flashes a style colour for half a second (find where it is used).
    pub fn debug_flash_style_color(&mut self, idx: StyleColor) {
        if let Some(c) = self.debug_flash_color { self.style.colors[c] = self.debug_flash_backup; }
        self.debug_flash_color = Some(idx);
        self.debug_flash_backup = self.style.colors[idx];
        self.debug_flash_timer = 0.5;
    }

    /// Shows each code point of a UTF-8 string with its bytes (encoding debugging).
    pub fn debug_text_encoding(&mut self, s: &str) {
        if self.current_window.is_none() { return; }
        self.text(format!("Text: \"{s}\""));
        use crate::tables::TableFlags;
        if self.begin_table_with("##encoding", 4, TableFlags::BORDERS | TableFlags::ROW_BG, Vec2::ZERO, 0.0) {
            self.table_setup_column("Offset");
            self.table_setup_column("UTF-8");
            self.table_setup_column("Glyph");
            self.table_setup_column("Codepoint");
            self.table_headers_row();
            let p = s.as_bytes();
            let mut off = 0usize;
            let mut guard = 0usize;
            while off < p.len() && p[off] != 0 && guard < 4096 {
                guard += 1;
                let b0 = p[off];
                let len = if b0 < 0x80 { 1 } else if (b0 >> 5) == 0x6 { 2 } else if (b0 >> 4) == 0xE { 3 } else if (b0 >> 3) == 0x1E { 4 } else { 1 };
                let mut cp: u32 = if len == 1 { b0 as u32 } else if len == 2 { (b0 & 0x1F) as u32 } else if len == 3 { (b0 & 0x0F) as u32 } else { (b0 & 0x07) as u32 };
                let mut got = 1usize;
                while got < len && off + got < p.len() && p[off + got] != 0 && (p[off + got] & 0xC0) == 0x80 {
                    cp = (cp << 6) | (p[off + got] & 0x3F) as u32;
                    got += 1;
                }
                if got != len {
                    cp = 0xFFFD;
                    got = 1;
                }
                let mut bytes = String::new();
                for k in 0..got { bytes += &format!("{:02X} ", p[off + k]); }
                self.table_next_row();
                let _ = self.table_next_column();
                self.text(off.to_string());
                let _ = self.table_next_column();
                self.text_unformatted(&bytes);
                let _ = self.table_next_column();
                self.text_unformatted(&String::from_utf8_lossy(&p[off..off + got]));
                let _ = self.table_next_column();
                self.text(format!("U+{cp:04X}"));
                off += got;
            }
            self.end_table();
        }
    }

    // -----------------------------------------------------------------------
    // vg_compat_1x.vg
    // -----------------------------------------------------------------------

    /// Tree node with a formatted label and a separate, stable id
    /// (`tree_node_fmt` / `tree_node_ex_fmt`): shows `label`, keyed by `str_id`.
    pub fn tree_node_with_id(&mut self, str_id: &str, flags: crate::core::flags::TreeNodeFlags, label: &str) -> bool {
        let full = format!("{label}###{str_id}");
        self.tree_node_ex(&full, flags)
    }

    /// Tab / Shift+Tab skip the items submitted while `tab_stop` is false.
    pub fn push_tab_stop(&mut self, tab_stop: bool) { self.push_item_flag(ITEM_FLAG_NO_TAB_STOP, !tab_stop); }
    pub fn pop_tab_stop(&mut self) { self.pop_item_flag(); }

    /// The `ITEM_FLAG_*` bits in effect for the next item.
    pub fn get_item_flags(&self) -> u32 { self.item_flags }

    /// Items submitted this frame whose ID was already used by another item.
    pub fn debug_id_conflict_count(&self) -> u32 { self.id_conflict_count }

    /// Peek at the payload from anywhere; `None` when nothing is being dragged.
    pub fn get_drag_drop_payload(&self) -> Option<Payload<'_>> {
        if !self.drag_drop_active { return None; }
        Some(Payload {
            data: &self.drag_drop_payload_data,
            data_type: &self.drag_drop_payload_type,
            preview: self.drag_drop_accepted,
            delivery: self.input.is_mouse_released(MouseButton::Left),
        })
    }

    /// Checkboxes for a font's FreeType flags (1.x VanGuiFreeType::DebugEditFontLoaderFlags).
    /// True when a flag changed; rebuild the atlas for it to take effect.
    pub fn debug_edit_font_loader_flags(&mut self, freetype_flags: &mut u32) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        const FLAGS: [(&str, u32); 8] = [
            ("NoHinting", FREETYPE_FLAGS_NO_HINTING), ("NoAutoHint", FREETYPE_FLAGS_NO_AUTO_HINT),
            ("ForceAutoHint", FREETYPE_FLAGS_FORCE_AUTO_HINT), ("LightHinting", FREETYPE_FLAGS_LIGHT_HINTING),
            ("MonoHinting", FREETYPE_FLAGS_MONO_HINTING), ("Bold", FREETYPE_FLAGS_BOLD),
            ("Oblique", FREETYPE_FLAGS_OBLIQUE), ("Monochrome", FREETYPE_FLAGS_MONOCHROME),
        ];
        let mut edited = false;
        for (label, bit) in FLAGS { edited |= self.checkbox_flags(label, freetype_flags, bit); }
        edited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_hooks_round_trip() {
        let p = mem_alloc(100);
        assert!(!p.is_null());
        // SAFETY: p is a fresh 100-byte block.
        unsafe {
            p.write_bytes(0xAB, 100);
            mem_free(p);
        }
        set_allocator_functions(None, None, 0);
        let (a, _, u) = get_allocator_functions();
        assert_eq!(u, 0);
        let q = a(8, 0);
        // SAFETY: from the default allocator.
        unsafe { mem_free(q) };
    }

    #[test]
    fn hsv_and_labels() {
        assert_eq!(color_from_hsv(0.0, 1.0, 1.0, 1.0), Color::rgba(255, 0, 0, 255));
        assert_eq!(color_from_hsv(f32::NAN, 0.0, 1.0, 1.0), Color::rgba(255, 255, 255, 255));
        assert_eq!(get_shortcut_label(ModFlags::CTRL | ModFlags::SHIFT, Key::S), "Ctrl+Shift+S");
        assert!(check_version());
    }

    #[test]
    fn delayed_release_and_analog_keys() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.add_key_analog_event(Key::W, true, 0.5);
        ctx.new_frame();
        assert_eq!(ctx.get_key_analog_value(Key::W), 0.5);
        ctx.render();
        ctx.add_mouse_button_event(MouseButton::Left, true);
        ctx.new_frame();
        assert!(!ctx.is_mouse_released_with_delay(MouseButton::Left, 0.15));
        ctx.render();
        ctx.add_mouse_button_event(MouseButton::Left, false);
        ctx.new_frame();
        assert!(!ctx.is_mouse_released_with_delay(MouseButton::Left, 0.15));
        ctx.render();
        let mut fired = 0;
        for _ in 0..4 {
            ctx.new_frame();
            if ctx.is_mouse_released_with_delay(MouseButton::Left, 0.15) { fired += 1; }
            ctx.render();
        }
        assert_eq!(fired, 1);
    }
}
