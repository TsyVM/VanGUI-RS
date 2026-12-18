//! Hex editor (port of `src/widgets/vg_hex_editor.vg` and
//! `include/vangui/widgets/vg_hex_editor.h`).
//!
//! C++ → Rust: `u8* data, usize size` → `&mut [u8]`; the optional
//! `VgHexEditorState*` out-parameter → `Option<&mut HexEditorState>`.

use crate::core::context::{Context, DrawTarget};
use crate::core::id::hash_str;
use crate::core::input_types::{Key, MouseButton, KEY_COUNT};
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::widgets::common::{clampf_std, clampi};

/// Display options (`VgHexEditorOptions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexEditorOptions {
    /// Clamped to 1..=32.
    pub bytes_per_row: i32,
    pub show_ascii: bool,
    pub read_only: bool,
    /// The offset column.
    pub show_address: bool,
    /// Added to the offsets shown (display only).
    pub base_address: usize,
    /// Bytes in [min, max) are tinted when max > min.
    pub highlight_min: usize,
    pub highlight_max: usize,
}

impl Default for HexEditorOptions {
    fn default() -> Self {
        HexEditorOptions {
            bytes_per_row: 16,
            show_ascii: true,
            read_only: false,
            show_address: true,
            base_address: 0,
            highlight_min: usize::MAX,
            highlight_max: usize::MAX,
        }
    }
}

/// Selection reported back to the caller (`VgHexEditorState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HexEditorState {
    pub selection_start: usize,
    pub selection_end: usize,
    pub cursor: usize,
    pub has_selection: bool,
}

/// Per-id editor state (`VgHexState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct HexState {
    pub last_frame: u64,
    pub cursor: usize,
    pub anchor: usize,
    pub selecting: bool,
    pub high_nibble: bool,
    pub scroll: f32,
}

impl Default for HexState {
    fn default() -> Self { HexState { last_frame: 0, cursor: 0, anchor: 0, selecting: false, high_nibble: true, scroll: 0.0 } }
}

impl crate::core::enhance::LastFrame for HexState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

fn key_hex_value(key: usize) -> i32 {
    let num0 = Key::Num0 as usize;
    let a = Key::A as usize;
    if key >= num0 && key <= num0 + 9 { return (key - num0) as i32; }
    if key >= a && key <= a + 5 { return 10 + (key - a) as i32; }
    -1
}

/// `std::isprint` in the "C" locale.
fn is_print(c: u8) -> bool { (0x20..=0x7E).contains(&c) }

impl Context {
    /// Edits `data` in place. Click selects, Shift+click extends, arrows /
    /// Home / End / PageUp / PageDown move, hex digits edit a nibble,
    /// Backspace / Delete zero the byte. Returns true when the buffer changed.
    ///
    /// Uses `view_size = Vec2::ZERO`, `out_state = None`, `options = HexEditorOptions::default()`; [`hex_editor_with`](Self::hex_editor_with) takes every argument.
    pub fn hex_editor(&mut self, id: &str, data: &mut [u8]) -> bool { self.hex_editor_with(id, data, Vec2::ZERO, None, HexEditorOptions::default()) }
    /// [`hex_editor`](Self::hex_editor) with every argument.
    ///
    /// Edits `data` in place. Click selects, Shift+click extends, arrows /
    /// Home / End / PageUp / PageDown move, hex digits edit a nibble,
    /// Backspace / Delete zero the byte. Returns true when the buffer changed.
    pub fn hex_editor_with(&mut self, id: &str, data: &mut [u8], view_size: Vec2, out_state: Option<&mut HexEditorState>,
                      options: HexEditorOptions) -> bool {
        let Some(win) = self.current_window_for_items() else { return false };
        let size = data.len();
        if size == 0 {
            self.text_disabled("hex_editor: empty buffer");
            return false;
        }
        let bpr = clampi(options.bytes_per_row, 1, 32);
        let bytes_per_row = bpr as usize;
        let rows = size.div_ceil(bytes_per_row);
        let cw = maxf(self.calc_text_size("0").x, 1.0);
        let (fs, rounding) = (self.style.font_size, self.style.frame_rounding);
        let row_h = fs + 2.0;
        let mut view_size = view_size;
        if view_size.x <= 0.0 { view_size.x = maxf(320.0, self.calc_item_width()); }
        if view_size.y <= 0.0 { view_size.y = minf(320.0, rows as f32 * row_h + row_h + 8.0); }

        let origin = self.win(win).cursor;
        let rect = Rect::new(origin, origin + view_size);
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let mut hs = {
            let s = self.enh().hex_editors.entry(key).or_default();
            s.last_frame = frame;
            *s
        };
        self.item_size(view_size, -1.0);
        let seed = self.id_seed();
        let _ = self.item_add(hash_str("##hex_canvas", seed), rect);
        if self.is_clipped(rect) { return false; }

        let mouse = self.input.mouse_pos;
        let hovered = rect.contains(mouse) && self.hovered_window == Some(win);
        let offset_w = if options.show_address { cw * 9.0 } else { 0.0 };
        let bytes_x = rect.min.x + offset_w + 6.0;
        let ascii_x = bytes_x + bpr as f32 * 3.0 * cw + 8.0;
        let body_y = rect.min.y + row_h + 4.0;
        let body_h = maxf(rect.height() - row_h - 6.0, row_h);

        if hs.cursor >= size { hs.cursor = size - 1; }
        if hs.anchor >= size { hs.anchor = size - 1; }

        // ---- Scroll ----
        let content_h = rows as f32 * row_h;
        let max_scroll = maxf(0.0, content_h - body_h);
        if hovered && self.input.scroll_delta.y != 0.0 {
            hs.scroll -= self.input.scroll_delta.y * row_h * 3.0;
        }
        hs.scroll = clampf_std(hs.scroll, 0.0, max_scroll);

        let index_at = |p: Vec2, scroll: f32| -> usize {
            let y = p.y - body_y + scroll;
            let row = maxf(0.0, (y / row_h).floor()) as usize;
            let col = if options.show_ascii && p.x >= ascii_x {
                ((p.x - ascii_x) / cw).floor() as i32
            } else {
                ((p.x - bytes_x) / (cw * 3.0)).floor() as i32
            };
            let col = clampi(col, 0, bpr - 1);
            let idx = row.wrapping_mul(bytes_per_row).wrapping_add(col as usize);
            idx.min(size - 1)
        };

        // ---- Mouse selection ----
        if hovered && self.input.is_mouse_clicked(MouseButton::Left) {
            let idx = index_at(mouse, hs.scroll);
            hs.cursor = idx;
            hs.anchor = if self.input.key_shift() { hs.anchor } else { idx };
            hs.selecting = true;
            hs.high_nibble = true;
        } else if hs.selecting && self.input.is_mouse_down(MouseButton::Left) {
            hs.cursor = index_at(mouse, hs.scroll);
        } else {
            hs.selecting = false;
        }

        // ---- Keyboard ----
        let mut changed = false;
        if hovered {
            let shift = self.input.key_shift();
            let mut next = hs.cursor;
            let mut moved = false;
            if self.is_key_pressed_repeat(Key::LeftArrow) { next = if hs.cursor > 0 { hs.cursor - 1 } else { 0 }; moved = true; }
            if self.is_key_pressed_repeat(Key::RightArrow) { next = (hs.cursor + 1).min(size - 1); moved = true; }
            if self.is_key_pressed_repeat(Key::UpArrow) { next = hs.cursor.saturating_sub(bytes_per_row); moved = true; }
            if self.is_key_pressed_repeat(Key::DownArrow) { next = (hs.cursor + bytes_per_row).min(size - 1); moved = true; }
            if self.is_key_pressed(Key::Home) { next = (hs.cursor / bytes_per_row) * bytes_per_row; moved = true; }
            if self.is_key_pressed(Key::End) {
                next = ((hs.cursor / bytes_per_row) * bytes_per_row + bytes_per_row - 1).min(size - 1);
                moved = true;
            }
            if self.is_key_pressed(Key::PageDown) { next = (hs.cursor + bytes_per_row * 8).min(size - 1); moved = true; }
            if self.is_key_pressed(Key::PageUp) { next = hs.cursor.saturating_sub(bytes_per_row * 8); moved = true; }
            if moved {
                if !shift { hs.anchor = next; }
                hs.cursor = next;
                hs.high_nibble = true;
            }

            if !options.read_only {
                for k in 0..KEY_COUNT {
                    let v = key_hex_value(k);
                    let Some(key_k) = Key::from_index(k) else { continue };
                    if v < 0 || !self.is_key_pressed(key_k) { continue; }
                    let byte = &mut data[hs.cursor];
                    if hs.high_nibble {
                        *byte = (*byte & 0x0F) | ((v as u32) << 4) as u8;
                        hs.high_nibble = false;
                    } else {
                        *byte = (*byte & 0xF0) | v as u8;
                        hs.high_nibble = true;
                        if hs.cursor + 1 < size { hs.cursor += 1; }
                        hs.anchor = hs.cursor;
                    }
                    changed = true;
                    break;
                }
                if self.is_key_pressed(Key::Backspace) || self.is_key_pressed(Key::Delete) {
                    data[hs.cursor] = 0;
                    if self.is_key_pressed(Key::Backspace) && hs.cursor > 0 { hs.cursor -= 1; }
                    hs.anchor = hs.cursor;
                    hs.high_nibble = true;
                    changed = true;
                }
            }
        }

        // Keep the cursor row visible.
        let cursor_y = (hs.cursor / bytes_per_row) as f32 * row_h;
        if cursor_y < hs.scroll { hs.scroll = cursor_y; }
        if cursor_y + row_h > hs.scroll + body_h { hs.scroll = minf(cursor_y + row_h - body_h, max_scroll); }

        // ---- Draw ----
        let t = DrawTarget::Window(win);
        let (bg, border, dim, text) = (
            self.style_color(StyleColor::FrameBg, 1.0),
            self.style_color(StyleColor::Border, 1.0),
            self.style_color(StyleColor::TextDisabled, 1.0),
            self.style_color(StyleColor::Text, 1.0),
        );
        let (hl, sel_cur, sel) = (
            self.style_color(StyleColor::PlotHistogram, 0.35),
            self.style_color(StyleColor::TextSelectedBg, 0.75),
            self.style_color(StyleColor::TextSelectedBg, 0.45),
        );
        self.dl(t).push_clip_rect(rect);
        self.dl(t).add_rect_filled_with(rect.min, rect.max, bg, rounding, DrawFlags::NONE);
        self.dl(t).add_rect_with(rect.min, rect.max, border, rounding, 1.0, DrawFlags::NONE);
        if options.show_address { self.dl_text(t, Vec2::new(rect.min.x + 4.0, rect.min.y + 2.0), dim, b"OFFSET", 0.0); }
        let have_highlight = options.highlight_max > options.highlight_min;
        for i in 0..bpr {
            let col_buf = format!("{:02X}", i as u32);
            self.dl_text(t, Vec2::new(bytes_x + i as f32 * 3.0 * cw, rect.min.y + 2.0), dim, col_buf.as_bytes(), 0.0);
        }
        if options.show_ascii { self.dl_text(t, Vec2::new(ascii_x, rect.min.y + 2.0), dim, b"ASCII", 0.0); }

        let sel0 = hs.anchor.min(hs.cursor);
        let sel1 = hs.anchor.max(hs.cursor);
        let have_selection = sel0 != sel1;
        let first_row = maxf(0.0, hs.scroll / row_h) as usize;
        let visible = (body_h / row_h).ceil() as usize + 1;

        let mut row = first_row;
        while row < rows && row < first_row + visible {
            let y = body_y + row as f32 * row_h - hs.scroll;
            if !(y + row_h < body_y || y > rect.max.y) {
                if options.show_address {
                    // Display only: the sum wraps like an address would.
                    let off = format!("{:08X}", options.base_address.wrapping_add(row.wrapping_mul(bytes_per_row)) as u64);
                    self.dl_text(t, Vec2::new(rect.min.x + 4.0, y + 1.0), dim, off.as_bytes(), 0.0);
                }
                let mut ascii = String::with_capacity(bytes_per_row);
                for col in 0..bytes_per_row {
                    let idx = row * bytes_per_row + col;
                    if idx >= size { break; }
                    let bx = bytes_x + col as f32 * 3.0 * cw;
                    let ax = ascii_x + col as f32 * cw;
                    if have_highlight && idx >= options.highlight_min && idx < options.highlight_max {
                        self.dl(t).add_rect_filled(Vec2::new(bx - 1.0, y), Vec2::new(bx + 2.0 * cw + 1.0, y + row_h), hl);
                    }
                    if (have_selection && idx >= sel0 && idx <= sel1) || idx == hs.cursor {
                        let c = if idx == hs.cursor { sel_cur } else { sel };
                        self.dl(t).add_rect_filled(Vec2::new(bx - 1.0, y), Vec2::new(bx + 2.0 * cw + 1.0, y + row_h), c);
                        if options.show_ascii {
                            self.dl(t).add_rect_filled(Vec2::new(ax - 1.0, y), Vec2::new(ax + cw + 1.0, y + row_h), c);
                        }
                    }
                    let byte_buf = format!("{:02X}", data[idx]);
                    self.dl_text(t, Vec2::new(bx, y + 1.0), text, byte_buf.as_bytes(), 0.0);
                    let ch = data[idx];
                    ascii.push(if is_print(ch) { ch as char } else { '.' });
                }
                if options.show_ascii { self.dl_text(t, Vec2::new(ascii_x, y + 1.0), dim, ascii.as_bytes(), 0.0); }
            }
            row += 1;
        }

        if max_scroll > 0.0 {
            let track_h = body_h;
            let grab_h = maxf(track_h * body_h / content_h, 18.0);
            let grab_y = body_y + (body_h - grab_h) * (hs.scroll / maxf(max_scroll, 1.0));
            let (sb, sg) = (self.style_color(StyleColor::ScrollbarBg, 1.0), self.style_color(StyleColor::ScrollbarGrab, 1.0));
            self.dl(t).add_rect_filled_with(Vec2::new(rect.max.x - 6.0, body_y), Vec2::new(rect.max.x - 2.0, body_y + track_h), sb, 2.0, DrawFlags::NONE);
            self.dl(t).add_rect_filled_with(Vec2::new(rect.max.x - 6.0, grab_y), Vec2::new(rect.max.x - 2.0, grab_y + grab_h), sg, 2.0, DrawFlags::NONE);
        }
        self.dl(t).pop_clip_rect();

        if let Some(o) = out_state {
            o.selection_start = sel0;
            o.selection_end = sel1;
            o.cursor = hs.cursor;
            o.has_selection = have_selection;
        }
        *self.enh().hex_editors.entry(key).or_default() = hs;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, ModFlags};
    use crate::Cond;

    fn frame(ctx: &mut Context, data: &mut [u8], st: &mut HexEditorState) -> (bool, Vec2) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(600.0, 400.0));
        ctx.begin("hex");
        let origin = ctx.get_cursor_screen_pos();
        let c = ctx.hex_editor_with("bytes", data, Vec2::ZERO, Some(st), HexEditorOptions::default());
        ctx.end();
        ctx.render();
        (c, origin)
    }

    #[test]
    fn typing_hex_digits_edits_nibbles() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut data = [0u8; 40];
        let mut st = HexEditorState::default();
        let (_, origin) = frame(&mut ctx, &mut data, &mut st);
        // Hover the body, then type "A" "5": byte 0 = 0xA5, cursor moves to 1.
        let p = origin + Vec2::new(200.0, 40.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, &mut data, &mut st);
        for k in [Key::A, Key::Num5] {
            ctx.feed_event(Event::make_key(k, true, ModFlags::NONE));
            assert!(frame(&mut ctx, &mut data, &mut st).0);
            ctx.feed_event(Event::make_key(k, false, ModFlags::NONE));
            frame(&mut ctx, &mut data, &mut st);
        }
        assert_eq!(data[0], 0xA5);
        assert_eq!(st.cursor, 1);
        // Shift+Right extends the selection.
        ctx.feed_event(Event::make_key(Key::LeftShift, true, ModFlags::SHIFT));
        ctx.feed_event(Event::make_key(Key::RightArrow, true, ModFlags::SHIFT));
        frame(&mut ctx, &mut data, &mut st);
        assert!(st.has_selection);
        assert_eq!((st.selection_start, st.selection_end), (1, 2));
        assert_eq!(key_hex_value(Key::F as usize), 15);
        assert_eq!(key_hex_value(Key::G as usize), -1);
        assert!(is_print(b'~') && !is_print(0x7F) && !is_print(0xE9));
    }
}
