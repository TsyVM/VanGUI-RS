//! Text input widgets: single-line, multi-line and numeric (port of
//! `src/widgets/vg_input_text.vg`).
//!
//! Editing state lives in the context and is keyed by widget ID; the caller's
//! `String` is only touched during the call that passes it in. Edits: caret
//! and selection by mouse (double-click selects a word) and keys (word jumps
//! with Ctrl, or Alt with `mac_osx_behaviors`), undo / redo (64 steps),
//! clipboard (pastes capped at 1 MiB, filtered like typing), overwrite mode
//! (Insert), password display (one bullet per code point), word wrap and
//! edit callbacks.
//!
//! The C++ callback is a `std::function` plus a `void*`; here it is a
//! closure, which captures whatever the C++ `user_data` pointed to.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::InputTextFlags;
use crate::core::id::hash_str;
use crate::core::input_types::{Key, ModFlags, MouseButton, MouseCursor};
use crate::core::math::{clampf, maxf};
use crate::core::number_format::{format_number, Scalar};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::text::font::FontAtlas;
use crate::text::layout::{calc_text_size_bytes, calc_word_wrap_position, hit_test_text, text_offset_of, utf8_decode,
                          utf8_encode, utf8_seq_len, visible_label};

const MAX_UNDO: usize = 64;
/// Bytes one paste may add: protects against runaway clipboard data.
const MAX_PASTE: usize = 1 << 20;
/// Bytes one `insert_chars()` may add.
const MAX_CALLBACK_INSERT: usize = 1 << 20;

#[derive(Clone, Debug, Default)]
struct Snap {
    text: String,
    cursor: usize,
}

/// Editor state of the focused text field (`VgTextEditState`).
#[derive(Clone, Debug, Default)]
pub(crate) struct TextEditState {
    pub id: Id,
    pub cursor: usize,
    /// Selection = [min(anchor, cursor), max(...)).
    pub anchor: usize,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub blink: f32,
    /// For Escape-to-revert.
    pub initial: String,
    /// Text being typed into numeric inputs.
    pub number_buf: String,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    pub mouse_selecting: bool,
    /// Insert toggles overwrite mode.
    pub overwrite: bool,
}

impl TextEditState {
    fn has_selection(&self) -> bool { self.cursor != self.anchor }
    fn sel_min(&self) -> usize { self.cursor.min(self.anchor) }
    fn sel_max(&self) -> usize { self.cursor.max(self.anchor) }
}

/// What an edit callback sees and may change (`VgInputTextCallbackData`).
/// Positions are byte offsets into the UTF-8 text. Edit through
/// [`delete_chars`](Self::delete_chars) / [`insert_chars`](Self::insert_chars):
/// both clamp to the text and keep the caret and selection valid.
pub struct InputTextCallbackData<'a> {
    /// Which `CALLBACK_*` flag fired.
    pub event_flag: InputTextFlags,
    /// The flags the field was created with.
    pub flags: InputTextFlags,
    /// `CALLBACK_CHAR_FILTER`: the character (write 0 or return non-zero to drop it).
    pub event_char: u32,
    /// `CALLBACK_COMPLETION`: Tab; `CALLBACK_HISTORY`: UpArrow / DownArrow.
    pub event_key: Key,
    /// The edited text.
    pub buf: &'a mut String,
    /// Set by `delete_chars` / `insert_chars`.
    pub buf_dirty: bool,
    pub cursor_pos: i32,
    pub selection_start: i32,
    pub selection_end: i32,
}

impl InputTextCallbackData<'_> {
    pub fn text(&self) -> &str { self.buf }
    pub fn text_len(&self) -> i32 { self.buf.len().min(0x7FFF_FFFF) as i32 }

    /// Removes `bytes_count` bytes at `pos` (clamped; a cut inside a UTF-8
    /// sequence is widened to whole characters).
    pub fn delete_chars(&mut self, pos: i32, bytes_count: i32) {
        if pos < 0 || bytes_count <= 0 {
            return;
        }
        let size = self.buf.len();
        let mut p = pos as usize;
        if p >= size {
            return;
        }
        let mut end = p + (bytes_count as usize).min(size - p);
        while p > 0 && !self.buf.is_char_boundary(p) {
            p -= 1;
        }
        while end < size && !self.buf.is_char_boundary(end) {
            end += 1;
        }
        let n = end - p;
        self.buf.replace_range(p..end, "");
        self.buf_dirty = true;
        let fix = |v: &mut i32| {
            let u = (*v).max(0) as usize;
            if u >= p + n {
                *v = (u - n) as i32;
            } else if u > p {
                *v = p as i32;
            }
        };
        fix(&mut self.cursor_pos);
        fix(&mut self.selection_start);
        fix(&mut self.selection_end);
    }

    /// Inserts `text` at `pos` (clamped to the text and to a character boundary).
    pub fn insert_chars(&mut self, pos: i32, text: &str) {
        if text.is_empty() || text.len() > MAX_CALLBACK_INSERT {
            return;
        }
        if self.buf.len() > 0x7FFF_FFFF - text.len() {
            return; // positions are i32
        }
        let mut p = (pos.max(0) as usize).min(self.buf.len());
        while p > 0 && !self.buf.is_char_boundary(p) {
            p -= 1;
        }
        self.buf.insert_str(p, text);
        self.buf_dirty = true;
        let added = text.len() as i32;
        if self.cursor_pos >= p as i32 {
            self.cursor_pos += added;
        }
        self.selection_start = self.cursor_pos;
        self.selection_end = self.cursor_pos;
    }

    pub fn select_all(&mut self) {
        self.selection_start = 0;
        self.selection_end = self.text_len();
        self.cursor_pos = self.selection_end;
    }
    pub fn clear_selection(&mut self) {
        self.selection_start = self.cursor_pos;
        self.selection_end = self.cursor_pos;
    }
    pub fn has_selection(&self) -> bool { self.selection_start != self.selection_end }
}

/// An edit callback: return 0; for `CALLBACK_CHAR_FILTER` a non-zero result
/// drops the character (`VgInputTextCallback`).
pub type InputTextCallback<'a> = &'a mut dyn FnMut(&mut InputTextCallbackData<'_>) -> i32;

// ---------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------

fn is_word_char(c: u8) -> bool { c >= 0x80 || c.is_ascii_alphanumeric() || c == b'_' }

fn prev_cp(s: &[u8], mut i: usize) -> usize {
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && (s[i] & 0xC0) == 0x80 {
        i -= 1;
    }
    i
}

fn next_cp(s: &[u8], i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    i + utf8_seq_len(s, i)
}

fn prev_word(s: &[u8], mut i: usize) -> usize {
    while i > 0 && !is_word_char(s[i - 1]) {
        i = prev_cp(s, i);
    }
    while i > 0 && is_word_char(s[i - 1]) {
        i = prev_cp(s, i);
    }
    i
}

fn next_word(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && is_word_char(s[i]) {
        i = next_cp(s, i);
    }
    while i < s.len() && !is_word_char(s[i]) {
        i = next_cp(s, i);
    }
    i
}

fn line_start(s: &[u8], mut i: usize) -> usize {
    while i > 0 && s[i - 1] != b'\n' {
        i -= 1;
    }
    i
}

fn line_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && s[i] != b'\n' {
        i += 1;
    }
    i
}

/// Applies the character filters of `flags`; false drops the character.
fn filter_char(c: &mut u32, flags: InputTextFlags) -> bool {
    let ch = *c;
    if ch < 0x20 && ch != '\t' as u32 && ch != '\n' as u32 {
        return false;
    }
    if ch == 0x7F {
        return false;
    }
    if ch == '\t' as u32 && !flags.intersects(InputTextFlags::ALLOW_TAB_INPUT) {
        return false;
    }
    if ch == '\n' as u32 && !flags.intersects(InputTextFlags::MULTILINE) {
        return false;
    }
    let is = |set: &str| set.chars().any(|x| x as u32 == ch);
    if (flags.intersects(InputTextFlags::CHARS_DECIMAL) || flags.intersects(InputTextFlags::CHARS_SCIENTIFIC))
        && !(('0' as u32..='9' as u32).contains(&ch) || is(".-+eE")) {
            return false;
        }
    if flags.intersects(InputTextFlags::CHARS_HEXADECIMAL)
        && !(('0' as u32..='9' as u32).contains(&ch) || ('a' as u32..='f' as u32).contains(&ch) || ('A' as u32..='F' as u32).contains(&ch))
    {
        return false;
    }
    if flags.intersects(InputTextFlags::CHARS_NO_BLANK) && (ch == ' ' as u32 || ch == '\t' as u32) {
        return false;
    }
    if flags.intersects(InputTextFlags::CHARS_UPPERCASE) && ('a' as u32..='z' as u32).contains(&ch) {
        *c = ch - 32;
    }
    true
}

/// Text as displayed (password fields show one bullet per code point).
fn display_text(buf: &str, password: bool) -> String {
    if !password {
        return buf.to_owned();
    }
    let b = buf.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let _ = utf8_decode(b, &mut i);
        out.push('\u{2022}');
    }
    out
}

/// A byte offset in `buf` -> the matching offset in the password display.
fn display_offset(buf: &str, pos: usize, password: bool) -> usize {
    if !password {
        return pos;
    }
    let b = buf.as_bytes();
    let end = pos.min(b.len());
    let (mut n, mut s) = (0usize, 0usize);
    while s < end {
        let _ = utf8_decode(b, &mut s);
        n += 1;
    }
    n * 3
}

fn buffer_offset(buf: &str, disp: usize, password: bool) -> usize {
    if !password {
        return disp;
    }
    let b = buf.as_bytes();
    let (mut cps, mut i) = (disp / 3, 0usize);
    while cps > 0 && i < b.len() {
        i = next_cp(b, i);
        cps -= 1;
    }
    i
}

/// What the field shows and how its offsets map back to the text: password
/// bullets (3 bytes per code point) or word-wrap breaks. A wrap at a blank
/// turns that blank into the break (1:1); a wrap inside a word inserts one
/// extra '\n' before buffer position b (listed in `ins`, ascending).
#[derive(Default)]
struct DispMap {
    password: bool,
    ins: Vec<usize>,
}

impl DispMap {
    fn to_disp(&self, buf: &str, pos: usize) -> usize {
        if self.password {
            return display_offset(buf, pos, true);
        }
        pos + self.ins.iter().take_while(|&&b| b <= pos).count()
    }
    fn to_buf(&self, buf: &str, d: usize) -> usize {
        if self.password {
            return buffer_offset(buf, d, true);
        }
        let mut k = 0usize;
        for &b in &self.ins {
            if d <= b + k {
                return d - k;
            }
            k += 1;
        }
        (d - k).min(buf.len())
    }
}

fn build_display(buf: &str, password: bool, wrap_width: f32, atlas: &FontAtlas, font: usize) -> (String, DispMap) {
    let mut map = DispMap { password, ins: Vec::new() };
    if password || wrap_width <= 0.0 {
        return (display_text(buf, password), map);
    }
    let b = buf.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len() + 16);
    let mut s = 0usize;
    let e = b.len();
    while s < e {
        let mut le = s;
        while le < e && b[le] != b'\n' {
            le += 1;
        }
        while s < le {
            let mut p = calc_word_wrap_position(atlas, font, &b[..le], s, wrap_width);
            if p >= le {
                out.extend_from_slice(&b[s..le]);
                s = le;
                break;
            }
            if p <= s {
                // Always make progress.
                let mut q = s;
                let _ = utf8_decode(&b[..le], &mut q);
                p = q;
            }
            out.extend_from_slice(&b[s..p]);
            if p < le && (b[p] == b' ' || b[p] == b'\t') {
                out.push(b'\n');
                s = p + 1;
            } else {
                out.push(b'\n');
                map.ins.push(p);
                s = p;
            }
        }
        if le < e {
            out.push(b'\n');
            s = le + 1;
        }
    }
    (String::from_utf8(out).unwrap_or_default(), map)
}

/// Single-line text too wide for the field: "..." followed by the tail that fits.
fn elide_left(text: &str, atlas: &FontAtlas, font: usize, width: f32) -> String {
    let b = text.as_bytes();
    if calc_text_size_bytes(atlas, font, b, 0.0).x <= width {
        return text.to_owned();
    }
    let dots = calc_text_size_bytes(atlas, font, b"...", 0.0).x;
    let mut start = b.len();
    let mut w = dots;
    while start > 0 {
        let p = prev_cp(b, start);
        let adv = calc_text_size_bytes(atlas, font, &b[p..start], 0.0).x;
        if w + adv > width {
            break;
        }
        w += adv;
        start = p;
    }
    format!("...{}", &text[start..])
}

fn snapshot(es: &mut TextEditState, buf: &str, flags: InputTextFlags) {
    if flags.intersects(InputTextFlags::NO_UNDO_REDO) {
        return;
    }
    if es.undo.len() >= MAX_UNDO {
        es.undo.remove(0);
    }
    es.undo.push(Snap { text: buf.to_owned(), cursor: es.cursor });
    es.redo.clear();
}

fn erase_sel(es: &mut TextEditState, buf: &mut String) {
    let (a, b) = (es.sel_min(), es.sel_max());
    buf.replace_range(a..b, "");
    es.cursor = a;
    es.anchor = a;
}

fn insert(es: &mut TextEditState, buf: &mut String, t: &str, changed: &mut bool) {
    if es.has_selection() {
        erase_sel(es, buf);
    }
    buf.insert_str(es.cursor, t);
    es.cursor += t.len();
    es.anchor = es.cursor;
    *changed = true;
}

fn move_to(es: &mut TextEditState, to: usize, select: bool) {
    es.cursor = to;
    if !select {
        es.anchor = to;
    }
    es.blink = 0.0;
}

impl Context {
    /// Where the platform should place an IME candidate window (`set_ime_input_pos`).
    pub fn set_ime_input_pos(&mut self, pos: Vec2) { self.ime_pos = pos; }
    pub fn get_ime_input_pos(&self) -> Vec2 { self.ime_pos }

    /// The shared implementation of every text field (`input_text_ex`).
    pub(crate) fn input_text_ex(&mut self, label: &str, hint: &str, buf: &mut String, size_arg: Vec2, flags: InputTextFlags,
                                out_enter: Option<&mut bool>, mut callback: Option<InputTextCallback<'_>>) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let multiline = flags.intersects(InputTextFlags::MULTILINE);
        let read_only = flags.intersects(InputTextFlags::READ_ONLY);
        let password = flags.intersects(InputTextFlags::PASSWORD) && !multiline;
        let word_wrap = multiline && flags.intersects(InputTextFlags::WORD_WRAP);
        let no_hscroll = word_wrap || flags.intersects(InputTextFlags::NO_HORIZONTAL_SCROLL);
        let size_at_start = buf.len();
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let lw = self.calc_text_size_with(vis, false, 0.0).x;
        let st_font_size = self.style.font_size;
        let frame_padding = self.style.frame_padding;
        let inner_spacing = self.style.item_inner_spacing;
        let line_h = st_font_size;
        let frame_h = if multiline {
            if size_arg.y > 0.0 { size_arg.y } else { line_h * 8.0 + frame_padding.y * 2.0 }
        } else {
            line_h + frame_padding.y * 2.0
        };
        let width = if size_arg.x > 0.0 { size_arg.x } else { self.calc_item_width() };
        let pos = self.win(wi).cursor;
        let frame = Rect::new(pos, Vec2::new(pos.x + width, pos.y + frame_h));
        let total = Rect::new(pos, Vec2::new(frame.max.x + if lw > 0.0 { inner_spacing.x + lw } else { 0.0 }, frame.max.y));
        self.item_size_framed(total.size());
        let hovered = self.item_add(id, frame);
        if hovered {
            self.mouse_cursor = MouseCursor::TextInput;
        }

        let was_focused = self.focus_id == id;
        let clicked = hovered && self.input.is_mouse_clicked(MouseButton::Left);
        if clicked {
            self.focus_id = id;
            self.set_active_id(id, Some(wi));
            self.focus_window(Some(wi));
        } else if was_focused && self.input.is_mouse_clicked(MouseButton::Left) && !hovered {
            self.focus_id = Id::NONE;
        }
        if self.item_state.active_id == id {
            self.keep_alive_id(id);
            if !self.input.is_mouse_down(MouseButton::Left) {
                self.clear_active_id();
            }
        }
        let focused = self.focus_id == id;
        let mut es = core::mem::take(&mut self.text_edit);
        let inner = Rect::new(frame.min + frame_padding, frame.max - frame_padding);
        let font = self.current_font_index;
        let wrap_w = if word_wrap { maxf(inner.width() - 2.0, st_font_size) } else { 0.0 };

        let mut changed = false;
        let mut enter = false;
        if focused {
            self.want_text_input_this_frame = true;
            if es.id != id {
                // Gained focus: initialize the editor state.
                es = TextEditState::default();
                es.id = id;
                es.cursor = buf.len();
                es.anchor = buf.len();
                es.initial = buf.clone();
                es.scroll_y = self.state_storage.get_float(hash_str("#scrolly", id), 0.0);
                if flags.intersects(InputTextFlags::AUTO_SELECT_ALL) {
                    es.anchor = 0;
                }
                self.item_state.activated = true;
            }
            es.cursor = es.cursor.min(buf.len());
            es.anchor = es.anchor.min(buf.len());
            while !buf.is_char_boundary(es.cursor) {
                es.cursor -= 1;
            }
            while !buf.is_char_boundary(es.anchor) {
                es.anchor -= 1;
            }
            es.blink += self.delta_time;

            // ---- Mouse: place caret / select ----
            let (disp, map) = build_display(buf, password, wrap_w, &self.font_atlas, font);
            let text_origin = Vec2::new(inner.min.x - es.scroll_x, inner.min.y - es.scroll_y);
            let hit = |ctx: &Context, mp: Vec2| -> usize {
                map.to_buf(buf, hit_test_text(&ctx.font_atlas, font, text_origin, disp.as_bytes(), mp))
            };
            if clicked {
                let at = hit(self, self.input.mouse_pos);
                if self.input.is_mouse_double_clicked(MouseButton::Left) && !password {
                    let b = buf.as_bytes();
                    es.anchor = if at > 0 && is_word_char(b[at - 1]) { prev_word(b, at) } else { at };
                    es.cursor = at;
                    while es.cursor < b.len() && is_word_char(b[es.cursor]) {
                        es.cursor += 1;
                    }
                } else if self.input.key_shift() {
                    es.cursor = at;
                } else if was_focused || !flags.intersects(InputTextFlags::AUTO_SELECT_ALL) {
                    es.cursor = at;
                    es.anchor = at;
                }
                es.mouse_selecting = true;
                es.blink = 0.0;
            } else if es.mouse_selecting && self.input.is_mouse_down(MouseButton::Left) {
                es.cursor = hit(self, self.input.mouse_pos);
            } else {
                es.mouse_selecting = false;
            }
            if multiline && hovered && self.input.scroll_delta.y != 0.0 {
                es.scroll_y -= self.input.scroll_delta.y * line_h * 3.0;
            }

            // ---- Edit callbacks ----
            let has_cb = callback.is_some();
            let mut run_callback = |es: &mut TextEditState, buf: &mut String, changed: &mut bool, event: InputTextFlags, key: Key,
                                    ch: Option<&mut u32>| -> i32 {
                let Some(cb) = callback.as_mut() else { return 0 };
                if !flags.intersects(event) {
                    return 0;
                }
                let to_i32 = |v: usize| v.min(0x7FFF_FFFF) as i32;
                let before = if read_only { Some(buf.clone()) } else { None };
                let (cursor, s0, s1) = (to_i32(es.cursor), to_i32(es.sel_min()), to_i32(es.sel_max()));
                let event_char = ch.as_deref().copied().unwrap_or(0);
                let mut d = InputTextCallbackData {
                    event_flag: event,
                    flags,
                    event_char,
                    event_key: key,
                    buf: &mut *buf,
                    buf_dirty: false,
                    cursor_pos: cursor,
                    selection_start: s0,
                    selection_end: s1,
                };
                let result = cb(&mut d);
                let (dirty, cursor_pos, sel_start, sel_end, out_char) =
                    (d.buf_dirty, d.cursor_pos, d.selection_start, d.selection_end, d.event_char);
                let mut dirty = dirty;
                if let Some(b) = before {
                    if *buf != b {
                        *buf = b; // a read-only field stays as it was
                    }
                    dirty = false;
                }
                // Whatever the callback left behind is clamped back into the text.
                let to_pos = |buf: &str, v: i32| {
                    let mut p = (v.max(0) as usize).min(buf.len());
                    while !buf.is_char_boundary(p) {
                        p -= 1;
                    }
                    p
                };
                es.cursor = to_pos(buf, cursor_pos);
                if sel_start != sel_end {
                    let (a, b) = (to_pos(buf, sel_start), to_pos(buf, sel_end));
                    es.anchor = if es.cursor == a { b } else { a };
                } else {
                    es.anchor = es.cursor;
                }
                if dirty {
                    *changed = true;
                    es.blink = 0.0;
                }
                if let Some(c) = ch {
                    *c = out_char;
                }
                result
            };

            let shift = self.input.key_shift();
            let ctrl = self.input.key_ctrl() || self.input.mod_flags.has(ModFlags::SUPER);
            // ---- Navigation ----
            // Word jumps: Ctrl, or Alt with mac_osx_behaviors (where Cmd+Left /
            // Right go to the line start / end).
            let mac = self.config.mac_osx_behaviors;
            let word = if mac { self.input.key_alt() } else { ctrl };
            let line_jump = mac && ctrl;
            if self.is_key_pressed_repeat(Key::LeftArrow) {
                let b = buf.as_bytes();
                if line_jump {
                    let to = if multiline { line_start(b, es.cursor) } else { 0 };
                    move_to(&mut es, to, shift);
                } else if es.has_selection() && !shift {
                    let m = es.sel_min();
                    move_to(&mut es, m, false);
                } else {
                    let to = if word { prev_word(b, es.cursor) } else { prev_cp(b, es.cursor) };
                    move_to(&mut es, to, shift);
                }
            }
            if self.is_key_pressed_repeat(Key::RightArrow) {
                let b = buf.as_bytes();
                if line_jump {
                    let to = if multiline { line_end(b, es.cursor) } else { b.len() };
                    move_to(&mut es, to, shift);
                } else if es.has_selection() && !shift {
                    let m = es.sel_max();
                    move_to(&mut es, m, false);
                } else {
                    let to = if word { next_word(b, es.cursor) } else { next_cp(b, es.cursor) };
                    move_to(&mut es, to, shift);
                }
            }
            if self.is_key_pressed_repeat(Key::Home) {
                let to = if ctrl || !multiline { 0 } else { line_start(buf.as_bytes(), es.cursor) };
                move_to(&mut es, to, shift);
            }
            if self.is_key_pressed_repeat(Key::End) {
                let to = if ctrl || !multiline { buf.len() } else { line_end(buf.as_bytes(), es.cursor) };
                move_to(&mut es, to, shift);
            }
            if !multiline && has_cb && flags.intersects(InputTextFlags::CALLBACK_HISTORY) {
                if self.is_key_pressed_repeat(Key::UpArrow) {
                    snapshot(&mut es, buf, flags);
                    let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_HISTORY, Key::UpArrow, None);
                } else if self.is_key_pressed_repeat(Key::DownArrow) {
                    snapshot(&mut es, buf, flags);
                    let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_HISTORY, Key::DownArrow, None);
                }
            }
            if multiline && (self.is_key_pressed_repeat(Key::UpArrow) || self.is_key_pressed_repeat(Key::DownArrow)) {
                let up = self.is_key_pressed_repeat(Key::UpArrow);
                let d = disp.as_bytes();
                let dc = map.to_disp(buf, es.cursor);
                let ls = line_start(d, dc);
                let x = text_offset_of(&self.font_atlas, font, &d[ls..dc], dc - ls).x;
                let target_ls = if up {
                    if ls == 0 { 0 } else { line_start(d, ls - 1) }
                } else {
                    let le = line_end(d, dc);
                    if le < d.len() { le + 1 } else { ls }
                };
                if (up && ls == 0) || (!up && target_ls == ls) {
                    move_to(&mut es, if up { 0 } else { buf.len() }, shift);
                } else {
                    let te = line_end(d, target_ls);
                    let off = hit_test_text(&self.font_atlas, font, Vec2::ZERO, &d[target_ls..te], Vec2::new(x, 0.0));
                    let to = map.to_buf(buf, target_ls + off);
                    move_to(&mut es, to, shift);
                }
            }
            if ctrl && self.input.is_key_pressed(Key::A) {
                es.anchor = 0;
                es.cursor = buf.len();
            }
            if !read_only && self.input.is_key_pressed(Key::Insert) && !shift && !ctrl {
                es.overwrite = !es.overwrite;
            }
            let overwrite = es.overwrite || flags.intersects(InputTextFlags::ALWAYS_OVERWRITE);

            // ---- Clipboard ----
            if ctrl && (self.input.is_key_pressed(Key::C) || self.input.is_key_pressed(Key::X)) && es.has_selection() && !password {
                let sel = buf[es.sel_min()..es.sel_max()].to_owned();
                self.set_clipboard_text(&sel);
                if self.input.is_key_pressed(Key::X) && !read_only {
                    snapshot(&mut es, buf, flags);
                    erase_sel(&mut es, buf);
                    changed = true;
                }
            }
            if !read_only {
                if ctrl && self.input.is_key_pressed(Key::V) {
                    let mut clip = self.get_clipboard_text();
                    if clip.len() > MAX_PASTE {
                        let mut end = MAX_PASTE;
                        while !clip.is_char_boundary(end) {
                            end -= 1;
                        }
                        clip.truncate(end);
                    }
                    let mut filtered = String::new();
                    let cb = clip.as_bytes();
                    let mut i = 0usize;
                    while i < cb.len() {
                        let mut c = utf8_decode(cb, &mut i);
                        if c == '\r' as u32 || !filter_char(&mut c, flags) {
                            continue;
                        }
                        let mut tmp = [0u8; 4];
                        let n = utf8_encode(c, &mut tmp);
                        filtered.push_str(core::str::from_utf8(&tmp[..n]).unwrap_or("\u{FFFD}"));
                    }
                    if !filtered.is_empty() {
                        snapshot(&mut es, buf, flags);
                        insert(&mut es, buf, &filtered, &mut changed);
                    }
                }
                if ctrl && self.input.is_key_pressed(Key::Z) {
                    if let Some(s) = es.undo.pop() {
                        es.redo.push(Snap { text: core::mem::take(buf), cursor: es.cursor });
                        *buf = s.text;
                        es.cursor = s.cursor.min(buf.len());
                        es.anchor = es.cursor;
                        changed = true;
                    }
                }
                if ctrl && self.input.is_key_pressed(Key::Y) {
                    if let Some(s) = es.redo.pop() {
                        es.undo.push(Snap { text: core::mem::take(buf), cursor: es.cursor });
                        *buf = s.text;
                        es.cursor = s.cursor.min(buf.len());
                        es.anchor = es.cursor;
                        changed = true;
                    }
                }
                // ---- Deletion ----
                if self.is_key_pressed_repeat(Key::Backspace) {
                    snapshot(&mut es, buf, flags);
                    if es.has_selection() {
                        erase_sel(&mut es, buf);
                    } else if es.cursor > 0 {
                        let b = buf.as_bytes();
                        let p = if ctrl { prev_word(b, es.cursor) } else { prev_cp(b, es.cursor) };
                        buf.replace_range(p..es.cursor, "");
                        es.cursor = p;
                        es.anchor = p;
                    }
                    changed = true;
                }
                if self.is_key_pressed_repeat(Key::Delete) {
                    snapshot(&mut es, buf, flags);
                    if es.has_selection() {
                        erase_sel(&mut es, buf);
                    } else if es.cursor < buf.len() {
                        let b = buf.as_bytes();
                        let n = if ctrl { next_word(b, es.cursor) } else { next_cp(b, es.cursor) };
                        buf.replace_range(es.cursor..n, "");
                    }
                    changed = true;
                }
                // ---- Typed characters ----
                let chars = self.input_chars.clone();
                for mut c in chars {
                    if !filter_char(&mut c, flags) {
                        continue;
                    }
                    if has_cb && flags.intersects(InputTextFlags::CALLBACK_CHAR_FILTER) {
                        if run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_CHAR_FILTER, Key::None, Some(&mut c)) != 0 {
                            continue;
                        }
                        if c == 0 || c > 0x10FFFF || (0xD800..=0xDFFF).contains(&c) {
                            continue; // dropped, or not a scalar value
                        }
                    }
                    snapshot(&mut es, buf, flags);
                    // Overwrite mode replaces the next character (never a line break).
                    if overwrite && !es.has_selection() && es.cursor < buf.len() && buf.as_bytes()[es.cursor] != b'\n' {
                        let n = next_cp(buf.as_bytes(), es.cursor);
                        buf.replace_range(es.cursor..n, "");
                    }
                    let mut tmp = [0u8; 4];
                    let n = utf8_encode(c, &mut tmp);
                    let s = core::str::from_utf8(&tmp[..n]).unwrap_or("\u{FFFD}").to_owned();
                    insert(&mut es, buf, &s, &mut changed);
                }
                // Multi-line: Enter adds a line and Ctrl+Enter finishes, or the
                // reverse with CTRL_ENTER_FOR_NEW_LINE.
                let ctrl_enter_nl = flags.intersects(InputTextFlags::CTRL_ENTER_FOR_NEW_LINE);
                if multiline && self.is_key_pressed_repeat(Key::Enter) && ctrl == ctrl_enter_nl {
                    snapshot(&mut es, buf, flags);
                    insert(&mut es, buf, "\n", &mut changed);
                }
                if flags.intersects(InputTextFlags::ALLOW_TAB_INPUT) && self.input.is_key_pressed(Key::Tab) {
                    snapshot(&mut es, buf, flags);
                    insert(&mut es, buf, "\t", &mut changed);
                } else if has_cb && flags.intersects(InputTextFlags::CALLBACK_COMPLETION) && self.input.is_key_pressed(Key::Tab) {
                    snapshot(&mut es, buf, flags);
                    let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_COMPLETION, Key::Tab, None);
                }
            }
            if has_cb {
                if changed {
                    let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_EDIT, Key::None, None);
                }
                if buf.len() != size_at_start {
                    let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_RESIZE, Key::None, None);
                }
                let _ = run_callback(&mut es, buf, &mut changed, InputTextFlags::CALLBACK_ALWAYS, Key::None, None);
            }
            let enter_key = self.input.is_key_pressed(Key::Enter) || self.input.is_key_pressed(Key::KpEnter);
            let finish = if multiline { enter_key && ctrl != flags.intersects(InputTextFlags::CTRL_ENTER_FOR_NEW_LINE) } else { enter_key };
            if finish {
                enter = true;
                if !multiline && self.config.input_text_enter_keep_active {
                    es.anchor = 0; // stay in the field, ready to retype
                    es.cursor = buf.len();
                    es.initial = buf.clone();
                } else {
                    self.focus_id = Id::NONE;
                    self.item_state.deactivated = true;
                }
            }
            if self.input.is_key_pressed(Key::Escape) {
                if !read_only && *buf != es.initial {
                    *buf = if flags.intersects(InputTextFlags::ESCAPE_CLEARS_ALL) { String::new() } else { es.initial.clone() };
                    changed = true;
                }
                self.focus_id = Id::NONE;
                self.item_state.deactivated = true;
            }
            if changed {
                es.blink = 0.0;
                self.item_state.edited_since_activation = true;
            }
        } else if was_focused || es.id == id {
            if es.id == id {
                self.state_storage.set_float(hash_str("#scrolly", id), es.scroll_y);
                es.id = Id::NONE;
            }
            if was_focused {
                self.item_state.deactivated = true;
            }
        }
        if changed {
            self.item_state.edited = true;
            self.mark_item_edited(id);
        }
        if let Some(e) = out_enter {
            *e = enter;
        }
        let result = if flags.intersects(InputTextFlags::ENTER_RETURNS_TRUE) { enter } else { changed };

        // ---- Render ----
        if self.is_clipped(total) {
            self.text_edit = es;
            return result;
        }
        let t = DrawTarget::Window(wi);
        let focused_now = self.focus_id == id && es.id == id;
        let fill = self.style_color(
            if focused_now { StyleColor::FrameBgActive } else if hovered { StyleColor::FrameBgHovered } else { StyleColor::FrameBg },
            1.0,
        );
        self.render_frame(t, frame.min, frame.max, fill, true, -1.0);
        if focused_now {
            let c = self.style_color(StyleColor::SliderGrab, 0.8);
            let r = self.style.frame_rounding;
            self.dl(t).add_rect_with(frame.min, frame.max, c, r, 1.0, crate::draw::draw_list::DrawFlags::NONE);
        }
        if lw > 0.0 {
            let c = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(frame.max.x + inner_spacing.x, frame.min.y + frame_padding.y), c, vis.as_bytes(), 0.0);
        }

        let (disp, map) = build_display(buf, password, wrap_w, &self.font_atlas, font);
        self.dl(t).push_clip_rect(Rect::from_coords(inner.min.x - 1.0, frame.min.y, inner.max.x + 1.0, frame.max.y));
        if focused_now {
            // Keep the caret visible.
            let d = disp.as_bytes();
            let dc = map.to_disp(buf, es.cursor);
            let caret = text_offset_of(&self.font_atlas, font, d, dc);
            let (cx, cy) = (caret.x, caret.y * line_h);
            if cx - es.scroll_x > inner.width() - 2.0 {
                es.scroll_x = cx - inner.width() + inner.width() * 0.25;
            }
            if cx - es.scroll_x < 0.0 {
                es.scroll_x = maxf(0.0, cx - inner.width() * 0.25);
            }
            if multiline {
                if cy - es.scroll_y > inner.height() - line_h {
                    es.scroll_y = cy - inner.height() + line_h;
                }
                if cy < es.scroll_y {
                    es.scroll_y = cy;
                }
                let total_h = calc_text_size_bytes(&self.font_atlas, font, d, 0.0).y;
                es.scroll_y = clampf(es.scroll_y, 0.0, maxf(0.0, total_h - inner.height()));
            } else {
                es.scroll_y = 0.0;
            }
            es.scroll_x = if no_hscroll { 0.0 } else { maxf(0.0, es.scroll_x) };
            let origin = Vec2::new(inner.min.x - es.scroll_x, inner.min.y - es.scroll_y);
            // Selection rectangles (one per line).
            if es.has_selection() {
                let a = map.to_disp(buf, es.sel_min());
                let b = map.to_disp(buf, es.sel_max());
                let sel_col = self.style_color(StyleColor::TextSelectedBg, 1.0);
                let mut p = a;
                while p < b {
                    let mut le = p;
                    while le < b && d[le] != b'\n' {
                        le += 1;
                    }
                    let o0 = text_offset_of(&self.font_atlas, font, d, p);
                    let o1 = text_offset_of(&self.font_atlas, font, d, le);
                    let extra = if le < b { 4.0 } else { 0.0 }; // show selected newlines
                    self.dl(t).add_rect_filled(
                        Vec2::new(origin.x + o0.x, origin.y + o0.y * line_h),
                        Vec2::new(origin.x + o1.x + extra, origin.y + (o0.y + 1.0) * line_h),
                        sel_col,
                    );
                    p = le + 1;
                }
            }
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, origin, tc, d, 0.0);
            let caret_on = !self.config.input_text_cursor_blink || es.blink % 1.0 < 0.6;
            if caret_on && !read_only {
                let x = (origin.x + cx).round() + 0.5;
                let cc = self.style_color(StyleColor::InputTextCursor, 1.0);
                if es.overwrite || flags.intersects(InputTextFlags::ALWAYS_OVERWRITE) {
                    // Overwrite caret: a block over the next character.
                    let nd = (dc + 1).min(d.len());
                    let cw = maxf(st_font_size * 0.5, text_offset_of(&self.font_atlas, font, d, nd).x - cx);
                    self.dl(t).add_rect_filled(
                        Vec2::new(x, origin.y + cy),
                        Vec2::new(x + cw, origin.y + cy + line_h - 1.0),
                        Color::rgba(cc.r(), cc.g(), cc.b(), cc.a() / 2),
                    );
                } else {
                    let th = maxf(1.0, self.style.input_text_cursor_size);
                    self.dl(t).add_line_with(Vec2::new(x, origin.y + cy), Vec2::new(x, origin.y + cy + line_h - 1.0), cc, th);
                }
            }
            self.set_ime_input_pos(Vec2::new(origin.x + cx, origin.y + cy + line_h));
        } else if buf.is_empty() && !hint.is_empty() {
            let c = self.style_color(StyleColor::TextDisabled, 1.0);
            self.dl_text(t, inner.min, c, hint.as_bytes(), 0.0);
        } else if !multiline && flags.intersects(InputTextFlags::ELIDE_LEFT) {
            let shown = elide_left(&disp, &self.font_atlas, font, inner.width());
            let c = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, inner.min, c, shown.as_bytes(), 0.0);
        } else {
            let sy = if multiline { self.state_storage.get_float(hash_str("#scrolly", id), 0.0) } else { 0.0 };
            let c = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(inner.min.x, inner.min.y - sy), c, disp.as_bytes(), 0.0);
        }
        self.dl(t).pop_clip_rect();
        self.text_edit = es;
        result
    }

    // -----------------------------------------------------------------------
    // Public text fields
    // -----------------------------------------------------------------------

    /// Single-line text field; true when the text changed (or, with
    /// `ENTER_RETURNS_TRUE`, when Enter was pressed).
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`input_text_with`](Self::input_text_with) takes every argument.
    pub fn input_text(&mut self, label: &str, buf: &mut String) -> bool { self.input_text_with(label, buf, InputTextFlags::NONE) }
    /// [`input_text`](Self::input_text) with every argument.
    ///
    /// Single-line text field; true when the text changed (or, with
    /// `ENTER_RETURNS_TRUE`, when Enter was pressed).
    pub fn input_text_with(&mut self, label: &str, buf: &mut String, flags: InputTextFlags) -> bool {
        self.input_text_ex(label, "", buf, Vec2::ZERO, flags, None, None)
    }
    /// Text field with an edit callback.
    pub fn input_text_with_callback(&mut self, label: &str, buf: &mut String, flags: InputTextFlags,
                                    callback: InputTextCallback<'_>) -> bool {
        self.input_text_ex(label, "", buf, Vec2::ZERO, flags, None, Some(callback))
    }
    /// Multi-line text field (`size` 0 = item width x 8 lines).
    ///
    /// Uses `size = Vec2::ZERO`, `flags = InputTextFlags::NONE`; [`input_text_multiline_with`](Self::input_text_multiline_with) takes every argument.
    pub fn input_text_multiline(&mut self, label: &str, buf: &mut String) -> bool { self.input_text_multiline_with(label, buf, Vec2::ZERO, InputTextFlags::NONE) }
    /// [`input_text_multiline`](Self::input_text_multiline) with every argument.
    ///
    /// Multi-line text field (`size` 0 = item width x 8 lines).
    pub fn input_text_multiline_with(&mut self, label: &str, buf: &mut String, size: Vec2, flags: InputTextFlags) -> bool {
        self.input_text_ex(label, "", buf, size, flags | InputTextFlags::MULTILINE, None, None)
    }
    pub fn input_text_multiline_with_callback(&mut self, label: &str, buf: &mut String, size: Vec2, flags: InputTextFlags,
                                              callback: InputTextCallback<'_>) -> bool {
        self.input_text_ex(label, "", buf, size, flags | InputTextFlags::MULTILINE, None, Some(callback))
    }
    /// Text field showing `hint` (greyed) while empty.
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`input_text_with_hint_with`](Self::input_text_with_hint_with) takes every argument.
    pub fn input_text_with_hint(&mut self, label: &str, hint: &str, buf: &mut String) -> bool { self.input_text_with_hint_with(label, hint, buf, InputTextFlags::NONE) }
    /// [`input_text_with_hint`](Self::input_text_with_hint) with every argument.
    ///
    /// Text field showing `hint` (greyed) while empty.
    pub fn input_text_with_hint_with(&mut self, label: &str, hint: &str, buf: &mut String, flags: InputTextFlags) -> bool {
        self.input_text_ex(label, hint, buf, Vec2::ZERO, flags, None, None)
    }
    pub fn input_text_with_hint_and_callback(&mut self, label: &str, hint: &str, buf: &mut String, flags: InputTextFlags,
                                             callback: InputTextCallback<'_>) -> bool {
        self.input_text_ex(label, hint, buf, Vec2::ZERO, flags, None, Some(callback))
    }

    // -----------------------------------------------------------------------
    // Numeric inputs: the typed text is kept while editing and parsed like
    // std::from_chars (locale-independent, never fails loudly).
    // -----------------------------------------------------------------------

    fn input_number<T: Scalar>(&mut self, label: &str, v: &mut T, step: T, step_fast: T, fmt: &str, flags: InputTextFlags) -> bool {
        if self.current_window_for_items().is_none() {
            return false;
        }
        let btn = self.style.font_size + self.style.frame_padding.y * 2.0;
        let sp = self.style.item_inner_spacing.x;
        self.push_id(label);
        let field_id = hash_str(label, self.id_seed());
        let editing = self.focus_id == field_id && self.text_edit.id == field_id;
        let mut text = if editing {
            self.text_edit.number_buf.clone()
        } else if flags.intersects(InputTextFlags::DISPLAY_EMPTY_REF_VAL) && *v == T::default() {
            String::new()
        } else {
            // The caller's format is validated (one numeric conversion).
            format_number(fmt, *v)
        };
        let full_w = self.calc_item_width();
        let steps = step != T::default();
        let vis = visible_label(label).to_owned();
        let field_label = format!("##{label}");
        self.pop_id();

        self.set_next_item_width(if steps { maxf(1.0, full_w - (btn + sp) * 2.0) } else { full_w });
        let mut changed = false;
        // The caller's flags pass through, except ones that make no sense for a number.
        let keep = InputTextFlags::READ_ONLY
            | InputTextFlags::ENTER_RETURNS_TRUE
            | InputTextFlags::NO_UNDO_REDO
            | InputTextFlags::ESCAPE_CLEARS_ALL
            | InputTextFlags::ALWAYS_OVERWRITE
            | InputTextFlags::CHARS_HEXADECIMAL
            | InputTextFlags::NO_HORIZONTAL_SCROLL;
        let field_flags = InputTextFlags::from_bits(flags.bits() & keep.bits())
            | if flags.intersects(InputTextFlags::CHARS_HEXADECIMAL) { InputTextFlags::NONE } else { InputTextFlags::CHARS_DECIMAL }
            | InputTextFlags::AUTO_SELECT_ALL;
        if self.input_text_ex(&field_label, "", &mut text, Vec2::ZERO, field_flags, None, None) {
            let t = text.trim_start_matches('+');
            if t.is_empty() && flags.intersects(InputTextFlags::PARSE_EMPTY_REF_VAL) {
                if *v != T::default() {
                    *v = T::default();
                    changed = true;
                }
            } else if let Some(parsed) = T::from_chars(t) {
                if parsed != *v {
                    *v = parsed;
                    changed = true;
                }
            }
        }
        if self.focus_id == field_id && self.text_edit.id == field_id {
            self.text_edit.number_buf = text;
        }

        if steps && !flags.intersects(InputTextFlags::READ_ONLY) {
            self.push_id(label);
            let inc = if self.input.key_ctrl() && step_fast != T::default() { step_fast } else { step };
            self.same_line_with(0.0, sp);
            self.push_button_repeat(true);
            if self.button_with("-", Vec2::new(btn, btn)) {
                *v = v.saturating_sub(inc);
                changed = true;
            }
            self.same_line_with(0.0, sp);
            if self.button_with("+", Vec2::new(btn, btn)) {
                *v = v.saturating_add(inc);
                changed = true;
            }
            self.pop_button_repeat();
            self.pop_id();
        }
        if !vis.is_empty() {
            self.same_line_with(0.0, sp);
            self.text_unformatted(&vis);
        }
        if changed {
            self.mark_item_edited(field_id);
        }
        changed
    }

    /// Float field with optional -/+ step buttons (C++ defaults: step 0, format "%.3f").
    ///
    /// Uses `step = 0.0`, `step_fast = 0.0`, `format = "%.3f"`, `flags = InputTextFlags::NONE`; [`input_float_with`](Self::input_float_with) takes every argument.
    pub fn input_float(&mut self, label: &str, v: &mut f32) -> bool { self.input_float_with(label, v, 0.0, 0.0, "%.3f", InputTextFlags::NONE) }
    /// [`input_float`](Self::input_float) with every argument.
    ///
    /// Float field with optional -/+ step buttons (C++ defaults: step 0, format "%.3f").
    pub fn input_float_with(&mut self, label: &str, v: &mut f32, step: f32, step_fast: f32, format: &str, flags: InputTextFlags) -> bool {
        let fmt = if format.is_empty() { "%.3f" } else { format };
        self.input_number(label, v, step, step_fast, fmt, flags)
    }
    /// Double field (C++ default format "%.6f").
    ///
    /// Uses `step = 0.0`, `step_fast = 0.0`, `format = "%.6f"`, `flags = InputTextFlags::NONE`; [`input_double_with`](Self::input_double_with) takes every argument.
    pub fn input_double(&mut self, label: &str, v: &mut f64) -> bool { self.input_double_with(label, v, 0.0, 0.0, "%.6f", InputTextFlags::NONE) }
    /// [`input_double`](Self::input_double) with every argument.
    ///
    /// Double field (C++ default format "%.6f").
    pub fn input_double_with(&mut self, label: &str, v: &mut f64, step: f64, step_fast: f64, format: &str, flags: InputTextFlags) -> bool {
        let fmt = if format.is_empty() { "%.6f" } else { format };
        self.input_number(label, v, step, step_fast, fmt, flags)
    }
    /// Integer field (C++ defaults: step 1, step_fast 100; hexadecimal shows "%08X").
    ///
    /// Uses `step = 1`, `step_fast = 100`, `flags = InputTextFlags::NONE`; [`input_int_with`](Self::input_int_with) takes every argument.
    pub fn input_int(&mut self, label: &str, v: &mut i32) -> bool { self.input_int_with(label, v, 1, 100, InputTextFlags::NONE) }
    /// [`input_int`](Self::input_int) with every argument.
    ///
    /// Integer field (C++ defaults: step 1, step_fast 100; hexadecimal shows "%08X").
    pub fn input_int_with(&mut self, label: &str, v: &mut i32, step: i32, step_fast: i32, flags: InputTextFlags) -> bool {
        let fmt = if flags.intersects(InputTextFlags::CHARS_HEXADECIMAL) { "%08X" } else { "%d" };
        self.input_number(label, v, step, step_fast, fmt, flags)
    }
    /// Any numeric type (`input_scalar`); `step` 0 hides the buttons.
    ///
    /// Uses `step = None`, `step_fast = None`, `format = ""`, `flags = InputTextFlags::NONE`; [`input_scalar_with`](Self::input_scalar_with) takes every argument.
    pub fn input_scalar<T: Scalar>(&mut self, label: &str, v: &mut T) -> bool { self.input_scalar_with(label, v, None, None, "", InputTextFlags::NONE) }
    /// [`input_scalar`](Self::input_scalar) with every argument.
    ///
    /// Any numeric type (`input_scalar`); `step` 0 hides the buttons.
    pub fn input_scalar_with<T: Scalar>(&mut self, label: &str, v: &mut T, step: Option<T>, step_fast: Option<T>, format: &str,
                                   flags: InputTextFlags) -> bool {
        self.input_number(label, v, step.unwrap_or_default(), step_fast.unwrap_or_default(), format, flags)
    }

    fn input_n<T: Scalar>(&mut self, label: &str, v: &mut [T], format: &str, flags: InputTextFlags) -> bool {
        if self.current_window_for_items().is_none() || v.is_empty() {
            return false;
        }
        let n = v.len();
        let sp = self.style.item_inner_spacing.x;
        let full = self.calc_item_width();
        let each = maxf(1.0, ((full - sp * (n - 1) as f32) / n as f32).floor());
        let mut changed = false;
        self.push_id(label);
        for (i, item) in v.iter_mut().enumerate() {
            self.push_id_int(i as i32);
            if i > 0 {
                self.same_line_with(0.0, sp);
            }
            self.set_next_item_width(each);
            changed |= if T::IS_FLOAT {
                let fmt = if format.is_empty() { "%.3f" } else { format };
                self.input_number("##v", item, T::default(), T::default(), fmt, flags)
            } else {
                let fmt = if flags.intersects(InputTextFlags::CHARS_HEXADECIMAL) { "%08X" } else { "%d" };
                self.input_number("##v", item, T::default(), T::default(), fmt, flags)
            };
            self.pop_id();
        }
        self.pop_id();
        let vis = visible_label(label);
        if !vis.is_empty() {
            self.same_line_with(0.0, sp);
            self.text_unformatted(vis);
        }
        changed
    }

    /// `input_float2` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = InputTextFlags::NONE`; [`input_float2_with`](Self::input_float2_with) takes every argument.
    pub fn input_float2(&mut self, label: &str, v: &mut [f32; 2]) -> bool { self.input_float2_with(label, v, "%.3f", InputTextFlags::NONE) }
    /// [`input_float2`](Self::input_float2) with every argument.
    pub fn input_float2_with(&mut self, label: &str, v: &mut [f32; 2], format: &str, flags: InputTextFlags) -> bool { self.input_n(label, v, format, flags) }
    /// `input_float3` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = InputTextFlags::NONE`; [`input_float3_with`](Self::input_float3_with) takes every argument.
    pub fn input_float3(&mut self, label: &str, v: &mut [f32; 3]) -> bool { self.input_float3_with(label, v, "%.3f", InputTextFlags::NONE) }
    /// [`input_float3`](Self::input_float3) with every argument.
    pub fn input_float3_with(&mut self, label: &str, v: &mut [f32; 3], format: &str, flags: InputTextFlags) -> bool { self.input_n(label, v, format, flags) }
    /// `input_float4` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = InputTextFlags::NONE`; [`input_float4_with`](Self::input_float4_with) takes every argument.
    pub fn input_float4(&mut self, label: &str, v: &mut [f32; 4]) -> bool { self.input_float4_with(label, v, "%.3f", InputTextFlags::NONE) }
    /// [`input_float4`](Self::input_float4) with every argument.
    pub fn input_float4_with(&mut self, label: &str, v: &mut [f32; 4], format: &str, flags: InputTextFlags) -> bool { self.input_n(label, v, format, flags) }
    /// `input_int2` with the default arguments.
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`input_int2_with`](Self::input_int2_with) takes every argument.
    pub fn input_int2(&mut self, label: &str, v: &mut [i32; 2]) -> bool { self.input_int2_with(label, v, InputTextFlags::NONE) }
    /// [`input_int2`](Self::input_int2) with every argument.
    pub fn input_int2_with(&mut self, label: &str, v: &mut [i32; 2], flags: InputTextFlags) -> bool { self.input_n(label, v, "", flags) }
    /// `input_int3` with the default arguments.
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`input_int3_with`](Self::input_int3_with) takes every argument.
    pub fn input_int3(&mut self, label: &str, v: &mut [i32; 3]) -> bool { self.input_int3_with(label, v, InputTextFlags::NONE) }
    /// [`input_int3`](Self::input_int3) with every argument.
    pub fn input_int3_with(&mut self, label: &str, v: &mut [i32; 3], flags: InputTextFlags) -> bool { self.input_n(label, v, "", flags) }
    /// `input_int4` with the default arguments.
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`input_int4_with`](Self::input_int4_with) takes every argument.
    pub fn input_int4(&mut self, label: &str, v: &mut [i32; 4]) -> bool { self.input_int4_with(label, v, InputTextFlags::NONE) }
    /// [`input_int4`](Self::input_int4) with every argument.
    pub fn input_int4_with(&mut self, label: &str, v: &mut [i32; 4], flags: InputTextFlags) -> bool { self.input_n(label, v, "", flags) }

    /// Several values of one type side by side (`input_scalar_n`): each field
    /// takes an equal share of what is left of the line.
    ///
    /// Uses `step = None`, `step_fast = None`, `format = ""`, `flags = InputTextFlags::NONE`; [`input_scalar_n_with`](Self::input_scalar_n_with) takes every argument.
    pub fn input_scalar_n<T: Scalar>(&mut self, label: &str, v: &mut [T]) -> bool { self.input_scalar_n_with(label, v, None, None, "", InputTextFlags::NONE) }
    /// [`input_scalar_n`](Self::input_scalar_n) with every argument.
    ///
    /// Several values of one type side by side (`input_scalar_n`): each field
    /// takes an equal share of what is left of the line.
    pub fn input_scalar_n_with<T: Scalar>(&mut self, label: &str, v: &mut [T], step: Option<T>, step_fast: Option<T>, format: &str,
                                     flags: InputTextFlags) -> bool {
        if v.is_empty() || v.len() > 64 {
            return false;
        }
        let n = v.len();
        let mut changed = false;
        self.push_id(label);
        for (i, item) in v.iter_mut().enumerate() {
            self.push_id_int(i as i32);
            if i > 0 {
                self.same_line();
            }
            let w = self.get_content_region_avail().x / (n - i) as f32;
            self.push_item_width(w);
            changed |= self.input_scalar_with(if i == 0 { label } else { "##v" }, item, step, step_fast, format, flags);
            self.pop_item_width();
            self.pop_id();
        }
        self.pop_id();
        self.color_marker_index = -1;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    use crate::core::input_types::Event;
    use crate::core::flags::Cond;

    fn frame(ctx: &mut Context, events: &[Event], f: &mut dyn FnMut(&mut Context)) {
        ctx.feed_events(events);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 300.0));
        if ctx.begin("T") {
            f(ctx);
        }
        ctx.end();
        ctx.render();
    }

    fn key(k: Key, down: bool) -> Event { Event::make_key(k, down, ModFlags::NONE) }

    #[test]
    fn helpers() {
        let s = "ab cd_e  f\u{e9}";
        let b = s.as_bytes();
        assert_eq!(next_word(b, 0), 3);
        assert_eq!(prev_word(b, 8), 3);
        assert_eq!(prev_cp(b, b.len()), b.len() - 2);
        assert_eq!(next_cp(b, b.len() - 2), b.len());
        let mut c = 'a' as u32;
        assert!(filter_char(&mut c, InputTextFlags::CHARS_UPPERCASE));
        assert_eq!(c, 'A' as u32);
        let mut c = 'x' as u32;
        assert!(!filter_char(&mut c, InputTextFlags::CHARS_DECIMAL));
        let mut c = '\n' as u32;
        assert!(!filter_char(&mut c, InputTextFlags::NONE));
        assert_eq!(display_text("h\u{e9}", true), "\u{2022}\u{2022}");
        assert_eq!(display_offset("h\u{e9}x", 3, true), 6);
        assert_eq!(buffer_offset("h\u{e9}x", 6, true), 3);
    }

    #[test]
    fn typing_editing_and_undo() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut s = String::from("hi");
        let mut changed = false;
        // Click into the field (frame at the cursor of window "T").
        frame(&mut ctx, &[], &mut |c| changed |= c.input_text("##f", &mut s));
        let r = ctx.item_state.last_item_rect;
        let p = r.center();
        frame(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
            changed |= c.input_text("##f", &mut s)
        });
        frame(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false), Event::make_key(Key::End, true, ModFlags::NONE)], &mut |c| {
            changed |= c.input_text("##f", &mut s)
        });
        frame(&mut ctx, &[key(Key::End, false), Event::make_char('!' as u32)], &mut |c| {
            changed |= c.input_text("##f", &mut s)
        });
        assert_eq!(s, "hi!");
        assert!(changed);
        // Backspace, then Ctrl+Z restores.
        frame(&mut ctx, &[key(Key::Backspace, true)], &mut |c| { c.input_text("##f", &mut s); });
        assert_eq!(s, "hi");
        frame(&mut ctx, &[key(Key::Backspace, false), Event::make_key(Key::LeftControl, true, ModFlags::CTRL), Event::make_key(Key::Z, true, ModFlags::CTRL)],
              &mut |c| { c.input_text("##f", &mut s); });
        assert_eq!(s, "hi!");
        // Escape reverts to the text at focus time.
        frame(&mut ctx, &[Event::make_key(Key::Z, false, ModFlags::CTRL), Event::make_key(Key::LeftControl, false, ModFlags::NONE), key(Key::Escape, true)],
              &mut |c| { c.input_text("##f", &mut s); });
        assert_eq!(s, "hi");
        assert_eq!(ctx.focus_id, Id::NONE);
    }

    #[test]
    fn callback_data_edits_are_clamped() {
        let mut s = String::from("h\u{e9}llo");
        let mut d = InputTextCallbackData {
            event_flag: InputTextFlags::CALLBACK_EDIT,
            flags: InputTextFlags::NONE,
            event_char: 0,
            event_key: Key::None,
            buf: &mut s,
            buf_dirty: false,
            cursor_pos: 6,
            selection_start: 6,
            selection_end: 6,
        };
        d.delete_chars(2, 1); // inside 'é': widened to the whole character
        assert_eq!(d.text(), "hllo");
        assert_eq!(d.cursor_pos, 4);
        d.insert_chars(100, "!");
        assert_eq!(d.text(), "hllo!");
        assert!(d.buf_dirty);
        d.select_all();
        assert!(d.has_selection());
        d.clear_selection();
        assert!(!d.has_selection());
    }

    #[test]
    fn numeric_input_formats_and_parses() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut v = 1.5f32;
        let mut field = Rect::default();
        frame(&mut ctx, &[], &mut |c| {
            let start = c.get_cursor_screen_pos();
            c.input_float_with("F", &mut v, 0.0, 0.0, "%.2f", InputTextFlags::NONE);
            field = Rect::new(start, start + Vec2::new(20.0, 20.0));
        });
        // Click into the field: the shown "1.50" is selected (AUTO_SELECT_ALL);
        // typing replaces it and Enter applies the parsed value.
        let p = field.center();
        let f = |c: &mut Context, v: &mut f32| { c.input_float_with("F", v, 0.0, 0.0, "%.2f", InputTextFlags::NONE); };
        frame(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| f(c, &mut v));
        frame(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false), Event::make_char('4' as u32), Event::make_char('2' as u32),
                          Event::make_char('x' as u32)], &mut |c| f(c, &mut v));
        assert_eq!(v, 42.0, "typed digits apply as they are typed; 'x' is filtered");
        frame(&mut ctx, &[key(Key::Enter, true)], &mut |c| f(c, &mut v));
        assert_eq!(ctx.focus_id, Id::NONE);
        assert_eq!(v, 42.0);
        // Integers with step buttons saturate instead of overflowing.
        let mut i = i32::MAX;
        assert_eq!(Scalar::saturating_add(i, 1), i32::MAX);
        frame(&mut ctx, &[], &mut |c| { c.input_int("I", &mut i); });
        assert_eq!(i, i32::MAX);
    }
}
