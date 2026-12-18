//! The 1.x "extras" widgets (port of `src/widgets/vg_extras_1x.vg` and
//! `include/vangui/widgets/vg_extras.h`). Built on the public widget API and
//! the window draw list; per-id state lives in the parity state's extras and
//! is collected when unused for 600 frames.

use crate::core::context::{Context, DrawTarget};
use crate::core::enhance::{ExtraSlot, OpenScope, PARITY_MAX_CACHED_VERTICES};
use crate::core::flags::{ButtonFlags, InputTextFlags};
use crate::core::helpers::ListClipper;
use crate::core::input_types::{Key, MouseButton};
use crate::core::math::{clampf, maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style::color_convert_hsv_to_rgb;
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Rect, TextureId, Vec2};
use crate::core::window_state::{WinIdx, WindowKind};
use crate::draw::draw_list::{DrawData, DrawFlags};

/// `k_color_auto`.
const AUTO: Color = Color(0);

fn ex_lower(c: u8) -> u8 { if c.is_ascii_uppercase() { c + 32 } else { c } }
fn ex_equal_ci(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(x, y)| ex_lower(*x) == ex_lower(*y)) }
fn ex_visible_label(label: &str) -> &str { &label[..label.find("##").unwrap_or(label.len())] }
fn ex_sane(v: f32, fallback: f32) -> f32 { if v.is_finite() { v } else { fallback } }
/// Length of the UTF-8 sequence starting at `c` (1 for anything malformed).
fn ex_utf8_len(c: u8) -> usize {
    if c < 0x80 {
        1
    } else if (c >> 5) == 0x6 {
        2
    } else if (c >> 4) == 0xE {
        3
    } else if (c >> 3) == 0x1E {
        4
    } else {
        1
    }
}
/// The first `max` bytes of `s`, cut back to a character boundary.
fn cut_to(s: &str, max: usize) -> &str {
    if s.len() <= max { return s; }
    let mut n = max;
    while !s.is_char_boundary(n) { n -= 1; }
    &s[..n]
}
fn ex_rect_equal(a: &Rect, b: &Rect) -> bool { a.min.x == b.min.x && a.min.y == b.min.y && a.max.x == b.max.x && a.max.y == b.max.y }

/// A list of short strings for [`Context::tag_input`] (`VgTags`): keeps
/// insertion order and ignores empty and duplicate (ASCII case-insensitive) entries.
#[derive(Clone, Debug, Default)]
pub struct Tags {
    items: Vec<String>,
}

static EMPTY_TAG: String = String::new();

impl Tags {
    pub const MAX_TAGS: usize = 1024;
    pub const MAX_TAG_LENGTH: usize = 256;
    pub fn size(&self) -> i32 { self.items.len() as i32 }
    /// The tag at `i`, or "" when out of range.
    pub fn get(&self, i: i32) -> &str { if i >= 0 && (i as usize) < self.items.len() { &self.items[i as usize] } else { "" } }
    pub fn contains(&self, s: &str) -> bool { self.items.iter().any(|t| ex_equal_ci(t.as_bytes(), s.as_bytes())) }
    /// Trims spaces; false for an empty, duplicate or over-long tag or a full list.
    pub fn add(&mut self, s: &str) -> bool {
        let s = s.trim_matches(' ');
        if s.is_empty() || s.len() > Self::MAX_TAG_LENGTH || self.items.len() >= Self::MAX_TAGS || self.contains(s) { return false; }
        self.items.push(s.to_string());
        true
    }
    pub fn remove(&mut self, i: i32) {
        if i < 0 || i as usize >= self.items.len() { return; }
        self.items.remove(i as usize);
    }
    pub fn clear(&mut self) { self.items.clear(); }
    pub fn items(&self) -> &[String] { &self.items }
}

impl std::ops::Index<i32> for Tags {
    type Output = String;
    fn index(&self, i: i32) -> &String { if i >= 0 && (i as usize) < self.items.len() { &self.items[i as usize] } else { &EMPTY_TAG } }
}

impl Context {
    fn ex_slot_key(&self, id: &str) -> u64 { self.get_id(id).0 }
    fn ex_slot(&mut self, key: u64) -> &mut ExtraSlot {
        let frame = self.frame_count;
        self.enh().parity.extra(key, frame)
    }
    fn ex_dl(&self) -> DrawTarget { DrawTarget::Window(self.current_window.expect("a current window")) }
    fn ex_text(&mut self, pos: Vec2, col: Color, text: &str) {
        let t = self.ex_dl();
        self.dl_text(t, pos, col, text.as_bytes(), 0.0);
    }
    fn ex_size(&self, text: &str) -> Vec2 { self.calc_text_size_with(text, false, -1.0) }
    fn ex_col(&self, c: StyleColor) -> Color { self.style_color(c, 1.0) }

    // -----------------------------------------------------------------------
    // Small widgets
    // -----------------------------------------------------------------------

    /// Copies `text_to_copy` to the clipboard when clicked; shows a check for
    /// about a second. size <= 0 = the frame height.
    ///
    /// Uses `size = 0.0`; [`copy_button_with`](Self::copy_button_with) takes every argument.
    pub fn copy_button(&mut self, id: &str, text_to_copy: &str) -> bool { self.copy_button_with(id, text_to_copy, 0.0) }
    /// [`copy_button`](Self::copy_button) with every argument.
    ///
    /// Copies `text_to_copy` to the clipboard when clicked; shows a check for
    /// about a second. size <= 0 = the frame height.
    pub fn copy_button_with(&mut self, id: &str, text_to_copy: &str, size: f32) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let key = self.ex_slot_key(id);
        let mut timer = self.ex_slot(key).timer;
        let mut size = size;
        if size.is_nan() || size <= 0.0 || !size.is_finite() { size = self.get_frame_height(); }
        size = minf(size, 512.0);
        self.push_id(id);
        let p = self.get_cursor_screen_pos();
        let clicked = self.invisible_button("##copy", Vec2::new(size, size), ButtonFlags::NONE);
        let hovered = self.is_item_hovered();
        if clicked {
            self.set_clipboard_text(text_to_copy);
            timer = 1.0;
        }
        if timer > 0.0 { timer = maxf(0.0, timer - ex_sane(self.delta_time(), 0.0)); }
        self.ex_slot(key).timer = timer;
        let t = self.ex_dl();
        if hovered {
            let c = self.ex_col(StyleColor::FrameBgHovered);
            self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + size, p.y + size), c, 3.0, DrawFlags::NONE);
        }
        let ink = self.ex_col(StyleColor::Text);
        let u = size / 16.0;
        if timer > 0.0 {
            // a check mark
            let pts = [Vec2::new(p.x + 4.0 * u, p.y + 8.5 * u), Vec2::new(p.x + 7.0 * u, p.y + 11.5 * u), Vec2::new(p.x + 12.0 * u, p.y + 5.0 * u)];
            let c = self.ex_col(StyleColor::CheckMark);
            self.dl(t).add_polyline_with(&pts, c, false, maxf(1.5 * u, 1.0));
        } else {
            // two overlapping sheets
            let dl = self.dl(t);
            dl.add_rect_with(Vec2::new(p.x + 5.5 * u, p.y + 5.5 * u), Vec2::new(p.x + 12.5 * u, p.y + 12.5 * u), ink, 1.5 * u, 1.0, DrawFlags::NONE);
            dl.add_line_with(Vec2::new(p.x + 3.5 * u, p.y + 10.0 * u), Vec2::new(p.x + 3.5 * u, p.y + 3.5 * u), ink, maxf(u, 1.0));
            dl.add_line_with(Vec2::new(p.x + 3.5 * u, p.y + 3.5 * u), Vec2::new(p.x + 10.0 * u, p.y + 3.5 * u), ink, maxf(u, 1.0));
        }
        if hovered { self.set_tooltip(if timer > 0.0 { "Copied" } else { "Copy" }); }
        self.pop_id();
        clicked
    }

    /// keycap("Ctrl+Shift+P") draws each key in its own cap. "+" alone, or "++"
    /// at the end, is the plus key.
    pub fn keycap(&mut self, keys: &str) {
        if self.current_window_for_items().is_none() { return; }
        let h = self.get_text_line_height() + 4.0;
        let b = keys.as_bytes();
        let mut first = true;
        let mut i = 0usize;
        while i < b.len() {
            // A key runs to the next '+'; a '+' at the very start of a key is the plus key itself.
            let from = if i == b.len() - 1 || b[i] != b'+' { i } else { i + 1 };
            let mut end = b[from..].iter().position(|&c| c == b'+').map(|p| p + from);
            if b[i] == b'+' { end = Some(if i + 1 < b.len() && b[i + 1] == b'+' { i + 1 } else { b.len() }); }
            let end = end.unwrap_or(b.len());
            let key = &keys[i..end];
            i = if end < b.len() { end + 1 } else { end };
            if key.is_empty() { continue; }
            if !first { self.same_line_with(0.0, 3.0); }
            first = false;
            let ts = self.ex_size(key);
            let w = maxf(ts.x + 10.0, h);
            let p = self.get_cursor_screen_pos();
            let (border, frame, text) = (self.ex_col(StyleColor::Border), self.ex_col(StyleColor::FrameBg), self.ex_col(StyleColor::Text));
            let t = self.ex_dl();
            let dl = self.dl(t);
            dl.add_rect_filled_with(Vec2::new(p.x, p.y + 1.0), Vec2::new(p.x + w, p.y + h + 1.0), border, 4.0, DrawFlags::NONE); // the key's depth
            dl.add_rect_filled_with(p, Vec2::new(p.x + w, p.y + h - 1.0), frame, 4.0, DrawFlags::NONE);
            dl.add_rect_with(p, Vec2::new(p.x + w, p.y + h - 1.0), border, 4.0, 1.0, DrawFlags::NONE);
            self.ex_text(Vec2::new(p.x + (w - ts.x) * 0.5, p.y + 1.0), text, key);
            self.dummy(Vec2::new(w, h + 1.0));
        }
    }

    /// Round avatar: `image` clipped to a circle, or the initials of `name` on a
    /// colour derived from the name. size <= 0 = two text lines. A
    /// non-transparent `ring` draws a status ring.
    ///
    /// Uses `size = 0.0`, `image = TextureId::NONE`, `ring = Color(0)`; [`avatar_named_with`](Self::avatar_named_with) takes every argument.
    pub fn avatar_named(&mut self, name: &str) { self.avatar_named_with(name, 0.0, TextureId::NONE, Color(0)) }
    /// [`avatar_named`](Self::avatar_named) with every argument.
    ///
    /// Round avatar: `image` clipped to a circle, or the initials of `name` on a
    /// colour derived from the name. size <= 0 = two text lines. A
    /// non-transparent `ring` draws a status ring.
    pub fn avatar_named_with(&mut self, name: &str, size: f32, image: TextureId, ring: Color) {
        if self.current_window_for_items().is_none() { return; }
        let mut size = size;
        if size.is_nan() || size <= 0.0 || !size.is_finite() { size = self.get_text_line_height() * 2.0; }
        size = minf(size, 2048.0);
        let p = self.get_cursor_screen_pos();
        let c = Vec2::new(p.x + size * 0.5, p.y + size * 0.5);
        let t = self.ex_dl();
        if image != TextureId::NONE {
            self.dl(t).add_image_rounded(image, p, Vec2::new(p.x + size, p.y + size), Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), Color::rgba(255, 255, 255, 255), size * 0.5);
        } else {
            // The same name always gets the same colour.
            let mut h: u32 = 2166136261;
            for &ch in name.as_bytes() {
                h ^= ex_lower(ch) as u32;
                h = h.wrapping_mul(16777619);
            }
            let hue = (h % 360) as f32 / 360.0;
            let (r, g, b) = color_convert_hsv_to_rgb(hue, 0.45, 0.62);
            self.dl(t).add_circle_filled_with(c, size * 0.5, Color::from_float(r, g, b, 1.0), 32);
            // Initials: the first letter of the first two words.
            let nb = name.as_bytes();
            let mut initials: Vec<u8> = Vec::new();
            let mut words = 0;
            let mut at_word_start = true;
            let mut i = 0;
            while i < nb.len() && words < 2 {
                let len = ex_utf8_len(nb[i]).min(nb.len() - i);
                if nb[i] == b' ' {
                    at_word_start = true;
                    i += 1;
                    continue;
                }
                if at_word_start && initials.len() + len < 10 {
                    for k in 0..len { initials.push(if len == 1 { nb[i].to_ascii_uppercase() } else { nb[i + k] }); }
                    words += 1;
                }
                at_word_start = false;
                i += len;
            }
            let text_view = String::from_utf8_lossy(&initials).into_owned();
            let ts = self.ex_size(&text_view);
            self.ex_text(Vec2::new(c.x - ts.x * 0.5, c.y - ts.y * 0.5), Color::rgba(255, 255, 255, 255), &text_view);
        }
        if ring.a() != 0 { self.dl(t).add_circle_with(c, size * 0.5 + 1.5, ring, 32, 2.0); }
        self.dummy(Vec2::new(size, size));
    }

    /// "Nothing here yet" block centred in the space left, with an action
    /// button. Returns true when the action is clicked.
    ///
    /// Uses `hint = ""`, `action = ""`; [`empty_state_with`](Self::empty_state_with) takes every argument.
    pub fn empty_state(&mut self, title: &str) -> bool { self.empty_state_with(title, "", "") }
    /// [`empty_state`](Self::empty_state) with every argument.
    ///
    /// "Nothing here yet" block centred in the space left, with an action
    /// button. Returns true when the action is clicked.
    pub fn empty_state_with(&mut self, title: &str, hint: &str, action: &str) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let avail = self.get_content_region_avail();
        let line = self.get_text_line_height_with_spacing();
        let block_h = line * if hint.is_empty() { 1.0 } else { 2.0 } + if action.is_empty() { 0.0 } else { self.get_frame_height() + 8.0 };
        if avail.y > block_h { self.dummy(Vec2::new(0.0, (avail.y - block_h) * 0.4)); }
        let centred = |ctx: &mut Context, s: &str, col: StyleColor| {
            let w = ctx.ex_size(s).x;
            let cur = ctx.get_cursor_pos();
            if avail.x > w { ctx.set_cursor_pos(Vec2::new(cur.x + (avail.x - w) * 0.5, cur.y)); }
            let c = ctx.ex_col(col);
            ctx.push_style_color(StyleColor::Text, c);
            ctx.text_unformatted(s);
            ctx.pop_style_color();
        };
        centred(self, title, StyleColor::Text);
        if !hint.is_empty() { centred(self, hint, StyleColor::TextDisabled); }
        let mut clicked = false;
        if !action.is_empty() {
            self.dummy(Vec2::new(0.0, 4.0));
            let w = self.ex_size(ex_visible_label(action)).x + self.style.frame_padding.x * 2.0;
            let cur = self.get_cursor_pos();
            if avail.x > w { self.set_cursor_pos(Vec2::new(cur.x + (avail.x - w) * 0.5, cur.y)); }
            clicked = self.button(action);
        }
        clicked
    }

    /// Password field with a show / hide button.
    ///
    /// Uses `flags = InputTextFlags::NONE`; [`password_input_with`](Self::password_input_with) takes every argument.
    pub fn password_input(&mut self, label: &str, text_value: &mut String) -> bool { self.password_input_with(label, text_value, InputTextFlags::NONE) }
    /// [`password_input`](Self::password_input) with every argument.
    ///
    /// Password field with a show / hide button.
    pub fn password_input_with(&mut self, label: &str, text_value: &mut String, flags: InputTextFlags) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        self.push_id(label);
        let key = self.ex_slot_key("##reveal");
        let mut flag = self.ex_slot(key).flag;
        let h = self.get_frame_height();
        let w = self.calc_item_width();
        self.set_next_item_width(maxf(w - h - 2.0, h));
        let f = if flag { flags } else { flags | InputTextFlags::PASSWORD };
        let changed = self.input_text_with("##pw", text_value, f);
        self.same_line_with(0.0, 2.0);
        let p = self.get_cursor_screen_pos();
        if self.invisible_button("##eye", Vec2::new(h, h), ButtonFlags::NONE) { flag = !flag; }
        self.ex_slot(key).flag = flag;
        let hovered = self.is_item_hovered();
        let t = self.ex_dl();
        if hovered {
            let c = self.ex_col(StyleColor::FrameBgHovered);
            self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + h, p.y + h), c, 3.0, DrawFlags::NONE);
        }
        let c = Vec2::new(p.x + h * 0.5, p.y + h * 0.5);
        let ink = self.ex_col(StyleColor::Text);
        let dl = self.dl(t);
        dl.add_ngon_with(c, h * 0.28, ink, 16, 1.2); // the eye
        dl.add_circle_filled_with(c, h * 0.10, ink, 8);
        if !flag { dl.add_line_with(Vec2::new(c.x - h * 0.3, c.y + h * 0.3), Vec2::new(c.x + h * 0.3, c.y - h * 0.3), ink, 1.5); } // struck through: hidden
        if hovered { self.set_tooltip(if flag { "Hide" } else { "Show" }); }
        let shown = ex_visible_label(label);
        if !shown.is_empty() {
            self.same_line();
            self.text_unformatted(shown);
        }
        self.pop_id();
        changed
    }

    /// One line cut to `width` (<= 0 = the space left) with an ellipsis; the
    /// whole text shows in a tooltip when it was cut.
    ///
    /// Uses `width = 0.0`; [`text_ellipsis_with`](Self::text_ellipsis_with) takes every argument.
    pub fn text_ellipsis(&mut self, text_value: &str) { self.text_ellipsis_with(text_value, 0.0) }
    /// [`text_ellipsis`](Self::text_ellipsis) with every argument.
    ///
    /// One line cut to `width` (<= 0 = the space left) with an ellipsis; the
    /// whole text shows in a tooltip when it was cut.
    pub fn text_ellipsis_with(&mut self, text_value: &str, width: f32) {
        if self.current_window_for_items().is_none() { return; }
        let mut width = width;
        if width.is_nan() || width <= 0.0 || !width.is_finite() { width = self.get_content_region_avail().x; }
        let full = self.ex_size(text_value).x;
        if full <= width || text_value.is_empty() {
            self.text_unformatted(text_value);
            return;
        }
        // Longest prefix (on a UTF-8 boundary) that fits together with the dots.
        const DOTS: &str = "...";
        let dots_w = self.ex_size(DOTS).x;
        // Candidate cut points are UTF-8 character boundaries (within a sane
        // prefix: nobody reads a 4,000-character single line through an ellipsis).
        let tb = text_value.as_bytes();
        let limit = tb.len().min(4096);
        let mut cuts: Vec<usize> = Vec::new();
        let mut i = 0;
        while i < limit {
            cuts.push(i);
            i += ex_utf8_len(tb[i]).min(limit - i);
        }
        let (mut lo, mut hi) = (0usize, cuts.len()); // largest index whose prefix still fits
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if self.ex_size(&text_value[..cuts[mid]]).x + dots_w <= width { lo = mid; } else { hi = mid; }
        }
        let lo = if cuts.is_empty() { 0 } else { cuts[lo] };
        let mut cut = text_value[..lo].to_string();
        cut += DOTS;
        self.text_unformatted(&cut);
        if self.is_item_hovered() {
            let whole = cut_to(text_value, 4096).to_string();
            self.set_tooltip(&whole);
        }
    }

    /// Dimmed key and its value in two columns (key_width <= 0 = 40% of the row).
    ///
    /// Uses `key_width = 0.0`; [`key_value_with`](Self::key_value_with) takes every argument.
    pub fn key_value(&mut self, key: &str, value: &str) { self.key_value_with(key, value, 0.0) }
    /// [`key_value`](Self::key_value) with every argument.
    ///
    /// Dimmed key and its value in two columns (key_width <= 0 = 40% of the row).
    pub fn key_value_with(&mut self, key: &str, value: &str, key_width: f32) {
        if self.current_window_for_items().is_none() { return; }
        let mut key_width = key_width;
        if key_width.is_nan() || key_width <= 0.0 || !key_width.is_finite() { key_width = self.get_content_region_avail().x * 0.4; }
        key_width = minf(key_width, 16384.0);
        let x0 = self.get_cursor_screen_pos().x;
        let c = self.ex_col(StyleColor::TextDisabled);
        self.push_style_color(StyleColor::Text, c);
        self.text_unformatted(key);
        self.pop_style_color();
        self.same_line();
        let y = self.get_cursor_screen_pos().y;
        self.set_cursor_screen_pos(Vec2::new(x0 + key_width, y)); // the value column
        self.text_unformatted(value);
    }

    /// key_value() with a formatted value (`key_value_f(key, fmt, ...)`): at most 511 bytes.
    pub fn key_value_f(&mut self, key: &str, args: std::fmt::Arguments<'_>) {
        let s = std::fmt::format(args);
        let buf = cut_to(&s, 511).to_string();
        self.key_value(key, &buf);
    }

    /// Separator with a centred label: ------ OR ------
    pub fn divider_text(&mut self, text_value: &str) {
        if self.current_window_for_items().is_none() { return; }
        let p = self.get_cursor_screen_pos();
        let avail = maxf(self.get_content_region_avail().x, 1.0);
        let ts = self.ex_size(text_value);
        let line_h = self.get_text_line_height();
        let y = p.y + line_h * 0.5;
        let line = self.ex_col(StyleColor::Separator);
        let dis = self.ex_col(StyleColor::TextDisabled);
        let t = self.ex_dl();
        if text_value.is_empty() || ts.x + 24.0 >= avail {
            self.dl(t).add_line(Vec2::new(p.x, y), Vec2::new(p.x + avail, y), line);
            if !text_value.is_empty() { self.ex_text(Vec2::new(p.x, p.y), dis, text_value); }
        } else {
            let tx = p.x + (avail - ts.x) * 0.5;
            self.dl(t).add_line(Vec2::new(p.x, y), Vec2::new(tx - 8.0, y), line);
            self.dl(t).add_line(Vec2::new(tx + ts.x + 8.0, y), Vec2::new(p.x + avail, y), line);
            self.ex_text(Vec2::new(tx, p.y), dis, text_value);
        }
        self.dummy(Vec2::new(avail, line_h));
    }

    /// Notification badge on the corner of the last item: a dot when count <=
    /// 0, else the count in a pill ("99+" past 99). Auto colour = red.
    ///
    /// Uses `count = 0`, `color = Color(0)`; [`badge_dot_with`](Self::badge_dot_with) takes every argument.
    pub fn badge_dot(&mut self) { self.badge_dot_with(0, Color(0)) }
    /// [`badge_dot`](Self::badge_dot) with every argument.
    ///
    /// Notification badge on the corner of the last item: a dot when count <=
    /// 0, else the count in a pill ("99+" past 99). Auto colour = red.
    pub fn badge_dot_with(&mut self, count: i32, color: Color) {
        if self.current_window_for_items().is_none() { return; }
        let corner = Vec2::new(self.get_item_rect_max().x, self.get_item_rect_min().y);
        let col = if color == AUTO { Color::rgba(229, 72, 77, 255) } else { color };
        let t = self.ex_dl();
        if count <= 0 {
            self.dl(t).add_circle_filled_with(corner, 4.0, col, 12);
            return;
        }
        let buf = if count > 99 { "99+".to_string() } else { sprintf("%d", &[Arg::I(count as i64)]) };
        let ts = self.ex_size(&buf);
        let h = ts.y + 2.0;
        let w = maxf(ts.x + 8.0, h);
        let mn = Vec2::new(corner.x - w * 0.5, corner.y - h * 0.5);
        self.dl(t).add_rect_filled_with(mn, Vec2::new(mn.x + w, mn.y + h), col, h * 0.5, DrawFlags::NONE);
        self.ex_text(Vec2::new(mn.x + (w - ts.x) * 0.5, mn.y + 1.0), Color::rgba(255, 255, 255, 255), &buf);
    }

    /// A number whose digits roll like an odometer to each new value over
    /// `duration` seconds. Empty prefix / suffix draw nothing.
    ///
    /// Uses `decimals = 0`, `prefix = ""`, `suffix = ""`, `duration = 0.6`; [`rolling_number_with`](Self::rolling_number_with) takes every argument.
    pub fn rolling_number(&mut self, id: &str, value: f64) { self.rolling_number_with(id, value, 0, "", "", 0.6) }
    /// [`rolling_number`](Self::rolling_number) with every argument.
    ///
    /// A number whose digits roll like an odometer to each new value over
    /// `duration` seconds. Empty prefix / suffix draw nothing.
    pub fn rolling_number_with(&mut self, id: &str, value: f64, decimals: i32, prefix: &str, suffix: &str, duration: f32) {
        if self.current_window_for_items().is_none() { return; }
        let mut value = if value.is_finite() { value } else { 0.0 };
        value = value.clamp(-1e15, 1e15);
        let decimals = decimals.clamp(0, 9);
        let key = self.ex_slot_key(id);
        let dt = ex_sane(self.delta_time(), 0.0);
        let s = self.ex_slot(key);
        if !s.number_init {
            s.number_init = true;
            s.number = value;
            s.number_from = value;
            s.number_to = value;
            s.number_t = 1.0;
        }
        if value != s.number_to {
            s.number_from = s.number;
            s.number_to = value;
            s.number_t = 0.0;
        }
        if s.number_t < 1.0 {
            s.number_t = if duration > 0.0 && duration.is_finite() { minf(1.0, s.number_t + dt / duration) } else { 1.0 };
            let e = 1.0 - (1.0 - s.number_t as f64).powf(3.0); // ease-out cubic
            s.number = s.number_from + (s.number_to - s.number_from) * e;
        } else {
            s.number = s.number_to;
        }
        let (number, number_t) = (s.number, s.number_t);
        // Two neighbouring values and how far we are between them: each digit
        // column that differs slides vertically by that fraction.
        let scale = 10.0f64.powf(decimals as f64);
        let scaled = number * scale;
        let base = scaled.floor();
        let frac = if number_t < 1.0 { (scaled - base) as f32 } else { 0.0 };
        let cur = sprintf("%.*f", &[Arg::I(decimals as i64), Arg::F((if number_t < 1.0 { base } else { scaled.round() }) / scale)]);
        let next = sprintf("%.*f", &[Arg::I(decimals as i64), Arg::F((base + 1.0) / scale)]);
        let (cur, next) = (cut_to(&cur, 47).as_bytes().to_vec(), cut_to(&next, 47).as_bytes().to_vec());
        let (len_cur, len_next) = (cur.len(), next.len());

        let line_h = self.get_text_line_height();
        let mut digit_w = 0.0f32;
        for d in b'0'..=b'9' {
            let s = [d];
            digit_w = maxf(digit_w, self.ex_size(std::str::from_utf8(&s).unwrap_or("0")).x);
        }
        let ink = self.ex_col(StyleColor::Text);
        let mut p = self.get_cursor_screen_pos();
        let start = p;
        let t = self.ex_dl();
        if !prefix.is_empty() {
            self.ex_text(p, ink, prefix);
            p.x += self.ex_size(prefix).x;
        }
        let cols = len_cur.max(len_next);
        self.dl(t).push_clip_rect(Rect::new(Vec2::new(p.x, p.y), Vec2::new(p.x + digit_w * cols as f32 + 1.0, p.y + line_h)));
        for c in 0..cols {
            // Right-aligned columns so a growing number does not shift its digits.
            let a = if c + len_cur >= cols { cur[c + len_cur - cols] } else { b' ' };
            let b = if c + len_next >= cols { next[c + len_next - cols] } else { b' ' };
            let x = p.x + digit_w * c as f32;
            let draw = |ctx: &mut Context, ch: u8, dy: f32| {
                if ch == b' ' { return; }
                let s = [ch];
                let st = std::str::from_utf8(&s).unwrap_or(" ");
                let cw = ctx.ex_size(st).x;
                ctx.ex_text(Vec2::new(x + (digit_w - cw) * 0.5, p.y + dy), ink, st);
            };
            if a == b || frac <= 0.0 {
                draw(self, a, 0.0);
            } else {
                draw(self, a, -line_h * frac);
                draw(self, b, line_h * (1.0 - frac));
            }
        }
        self.dl(t).pop_clip_rect();
        p.x += digit_w * cols as f32;
        if !suffix.is_empty() {
            self.ex_text(p, ink, suffix);
            p.x += self.ex_size(suffix).x;
        }
        self.dummy(Vec2::new(p.x - start.x, line_h));
    }

    // -----------------------------------------------------------------------
    // Cached / lazy / auto-height / loading regions
    // -----------------------------------------------------------------------

    fn ex_style_stamp(&self) -> u64 {
        let st = &self.style;
        let mut h: u64 = 1469598103934665603;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(1099511628211);
        };
        mix(self.ex_col(StyleColor::Text).0 as u64);
        mix(self.ex_col(StyleColor::FrameBg).0 as u64);
        mix(self.ex_col(StyleColor::Button).0 as u64);
        mix(self.ex_col(StyleColor::Border).0 as u64);
        mix((self.get_font_size() * 64.0) as u64);
        mix((st.alpha * 1024.0) as u64);
        mix(((st.frame_padding.x * 64.0) as u64) << 20 | (st.item_spacing.y * 64.0) as u64);
        mix(self.font_atlas().tex_id().0);
        h
    }

    /// Cached region: while it is not hovered, not dirty and nothing around it
    /// changed, last frame's drawing is replayed and this returns false (skip
    /// the contents). Otherwise draw them and call end_cached(). The contents
    /// must draw into the current window with one texture (no child windows,
    /// images or callbacks inside); regions that do are simply not cached.
    ///
    /// Uses `dirty = false`; [`begin_cached_with`](Self::begin_cached_with) takes every argument.
    pub fn begin_cached(&mut self, id: &str) -> bool { self.begin_cached_with(id, false) }
    /// [`begin_cached`](Self::begin_cached) with every argument.
    ///
    /// Cached region: while it is not hovered, not dirty and nothing around it
    /// changed, last frame's drawing is replayed and this returns false (skip
    /// the contents). Otherwise draw them and call end_cached(). The contents
    /// must draw into the current window with one texture (no child windows,
    /// images or callbacks inside); regions that do are simply not cached.
    pub fn begin_cached_with(&mut self, id: &str, dirty: bool) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let key = self.get_id(id).0;
        let t = self.ex_dl();
        let origin = self.get_cursor_screen_pos();
        let clip = self.dl(t).clip_rect();
        let stamp = self.ex_style_stamp();
        let (cache_valid, s_origin, s_size, s_stamp, s_clip, has_vtx) = {
            let s = self.ex_slot(key);
            (s.cache_valid, s.origin, s.size, s.style_stamp, s.clip, !s.vtx.is_empty())
        };
        let hovered = cache_valid && self.is_mouse_hovering_rect(s_origin, Vec2::new(s_origin.x + s_size.x, s_origin.y + s_size.y), true);
        // The C++ also tests `!(interacting && hovered)` (interacting = an active item or
        // the left button down): implied by `!hovered`, so it is left out.
        if cache_valid
            && !dirty
            && !hovered
            && s_stamp == stamp
            && s_origin.x == origin.x
            && s_origin.y == origin.y
            && ex_rect_equal(&s_clip, &clip)
            && has_vtx
        {
            // Replay last frame's geometry and take the same space.
            let (vtx, idx) = {
                let s = self.ex_slot(key);
                (core::mem::take(&mut s.vtx), core::mem::take(&mut s.idx))
            };
            {
                let dl = self.dl(t);
                let base = dl.prim_reserve(vtx.len() as u32, idx.len() as u32);
                for v in &vtx { dl.prim_write_vtx(v.pos, v.uv, v.col); }
                for &i in &idx { dl.prim_write_idx(base + i); }
            }
            {
                let s = self.ex_slot(key);
                s.vtx = vtx;
                s.idx = idx;
            }
            self.dummy(s_size);
            self.enh().parity.cached_replayed += 1;
            return false;
        }
        let dl = self.dl(t);
        let sc = OpenScope { key, vtx0: dl.vtx_count(), idx0: dl.indices().len() as u32, cmd0: dl.commands().len(), origin, ..OpenScope::default() };
        self.enh().parity.cached_stack.push(sc);
        let s = self.ex_slot(key);
        s.cache_valid = false;
        s.clip = clip;
        s.style_stamp = stamp;
        self.begin_group();
        true
    }

    pub fn end_cached(&mut self) {
        let Some(sc) = self.enh().parity.cached_stack.pop() else { return };
        self.end_group();
        let Some(w) = self.current_window else { return };
        let size = Vec2::new(self.get_item_rect_max().x - self.get_item_rect_min().x, self.get_item_rect_max().y - self.get_item_rect_min().y);
        let (vtx, idx, ok) = {
            let dl = &self.win(w).draw_list;
            let verts = dl.vertices();
            let inds = dl.indices();
            // Cacheable only when everything went into the command that was current
            // at begin_cached(): one texture, one clip rectangle, no callbacks.
            let simple = dl.commands().len() == sc.cmd0
                && verts.len() >= sc.vtx0 as usize
                && inds.len() >= sc.idx0 as usize
                && verts.len() - sc.vtx0 as usize <= PARITY_MAX_CACHED_VERTICES;
            if !simple || verts.len() == sc.vtx0 as usize {
                (Vec::new(), Vec::new(), false)
            } else {
                let vtx = verts[sc.vtx0 as usize..].to_vec();
                let mut idx = Vec::with_capacity(inds.len() - sc.idx0 as usize);
                let mut ok = true;
                for &i in &inds[sc.idx0 as usize..] {
                    if i < sc.vtx0 {
                        ok = false; // refers to geometry outside the region
                        break;
                    }
                    idx.push(i - sc.vtx0);
                }
                if ok { (vtx, idx, true) } else { (Vec::new(), Vec::new(), false) }
            }
        };
        let s = self.ex_slot(sc.key);
        s.origin = sc.origin;
        s.size = size;
        s.vtx = vtx;
        s.idx = idx;
        if ok { s.cache_valid = true; }
    }

    pub fn clear_cached_regions(&mut self) {
        for s in self.enh().parity.extras.values_mut() {
            s.cache_valid = false;
            s.vtx.clear();
            s.idx.clear();
        }
    }

    /// (cached regions, regions replayed this frame).
    pub fn get_cached_region_stats(&mut self) -> (i32, i32) {
        let st = &self.enh().parity;
        (st.extras.values().filter(|s| s.cache_valid).count() as i32, st.cached_replayed)
    }

    /// Lazy section: off-screen (with half a window of margin) the contents are
    /// not built; their last height (or `estimated_height`) is reserved instead.
    ///
    /// Uses `estimated_height = 0.0`; [`begin_lazy_with`](Self::begin_lazy_with) takes every argument.
    pub fn begin_lazy(&mut self, id: &str) -> bool { self.begin_lazy_with(id, 0.0) }
    /// [`begin_lazy`](Self::begin_lazy) with every argument.
    ///
    /// Lazy section: off-screen (with half a window of margin) the contents are
    /// not built; their last height (or `estimated_height`) is reserved instead.
    pub fn begin_lazy_with(&mut self, id: &str, estimated_height: f32) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let key = self.get_id(id).0;
        let height = self.ex_slot(key).height;
        let mut estimated_height = estimated_height;
        if estimated_height.is_nan() || estimated_height <= 0.0 || !estimated_height.is_finite() { estimated_height = self.get_text_line_height() * 4.0; }
        let h = if height > 0.0 { height } else { minf(estimated_height, 1e6) };
        let p = self.get_cursor_screen_pos();
        let margin = self.get_window_height() * 0.5;
        let w = maxf(self.get_content_region_avail().x, 1.0);
        if !self.is_rect_visible_rect(Vec2::new(p.x, p.y - margin), Vec2::new(p.x + w, p.y + h + margin)) {
            self.dummy(Vec2::new(w, h)); // keep the scroll range stable
            return false;
        }
        self.enh().parity.lazy_stack.push(OpenScope { key, start_y: p.y, ..OpenScope::default() });
        self.begin_group();
        true
    }

    pub fn end_lazy(&mut self) {
        let Some(sc) = self.enh().parity.lazy_stack.pop() else { return };
        self.end_group();
        let h = maxf(self.get_item_rect_max().y - self.get_item_rect_min().y, 1.0);
        self.ex_slot(sc.key).height = h;
    }

    /// Auto-height panel: the region's height eases to its contents'; what does
    /// not fit yet is clipped. Always pair with end_auto_height().
    ///
    /// Uses `duration = 0.18`; [`begin_auto_height_with`](Self::begin_auto_height_with) takes every argument.
    pub fn begin_auto_height(&mut self, id: &str) { self.begin_auto_height_with(id, 0.18) }
    /// [`begin_auto_height`](Self::begin_auto_height) with every argument.
    ///
    /// Auto-height panel: the region's height eases to its contents'; what does
    /// not fit yet is clipped. Always pair with end_auto_height().
    pub fn begin_auto_height_with(&mut self, id: &str, duration: f32) {
        let key = self.get_id(id).0;
        let _ = self.ex_slot(key);
        let mut sc = OpenScope { key, ..OpenScope::default() };
        if self.current_window_for_items().is_some() {
            let p = self.get_cursor_screen_pos();
            sc.origin = p;
            sc.start_y = p.y;
            // Ease the shown height towards the contents' height from last frame.
            let dt = ex_sane(self.delta_time(), 0.0);
            let shown = {
                let s = self.ex_slot(key);
                if s.shown_height < 0.0 { s.shown_height = s.height; }
                let k = if duration > 0.0 && duration.is_finite() { minf(1.0, dt / duration * 3.0) } else { 1.0 };
                s.shown_height += (s.height - s.shown_height) * k;
                if (s.height - s.shown_height).abs() < 0.5 { s.shown_height = s.height; }
                s.shown_height
            };
            let w = maxf(self.get_content_region_avail().x, 1.0);
            let t = self.ex_dl();
            self.dl(t).push_clip_rect(Rect::new(p, Vec2::new(p.x + w, p.y + maxf(shown, 0.0))));
            sc.clip = true;
            self.begin_group();
        }
        self.enh().parity.auto_stack.push(sc);
    }

    pub fn end_auto_height(&mut self) {
        let Some(sc) = self.enh().parity.auto_stack.pop() else { return };
        if !sc.clip { return; }
        self.end_group();
        let t = self.ex_dl();
        self.dl(t).pop_clip_rect();
        let h = maxf(self.get_item_rect_max().y - self.get_item_rect_min().y, 0.0);
        let shown = {
            let s = self.ex_slot(sc.key);
            s.height = h;
            s.shown_height
        };
        // The layout advances by the eased height, not the contents' height.
        self.set_cursor_screen_pos(Vec2::new(sc.origin.x, sc.origin.y + maxf(shown, 0.0)));
        self.dummy(Vec2::new(0.0, 0.0));
    }

    /// While `ready` is false a skeleton of `skeleton_lines` lines is drawn and
    /// this returns false. Call end_loading_swap() only when it returned true.
    ///
    /// Uses `skeleton_lines = 3`; [`begin_loading_swap_with`](Self::begin_loading_swap_with) takes every argument.
    pub fn begin_loading_swap(&mut self, id: &str, ready: bool) -> bool { self.begin_loading_swap_with(id, ready, 3) }
    /// [`begin_loading_swap`](Self::begin_loading_swap) with every argument.
    ///
    /// While `ready` is false a skeleton of `skeleton_lines` lines is drawn and
    /// this returns false. Call end_loading_swap() only when it returned true.
    pub fn begin_loading_swap_with(&mut self, id: &str, ready: bool, skeleton_lines: i32) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let aid = self.get_id(id);
        let a = self.anim_lerp(aid, if ready { 1.0 } else { 0.0 }, 10.0);
        if !ready {
            self.skeleton_text(skeleton_lines.clamp(1, 64));
            return false;
        }
        let alpha = clampf(self.style.alpha * maxf(a, 0.05), 0.0, 1.0);
        self.push_style_var(StyleVar::Alpha, alpha);
        self.enh().parity.swap_depth += 1;
        true
    }

    pub fn end_loading_swap(&mut self) {
        let st = &mut self.enh().parity;
        if st.swap_depth <= 0 { return; }
        st.swap_depth -= 1;
        self.pop_style_var();
    }

    /// 2.0 bakes every glyph of a font when the font is added, so there is
    /// nothing to pre-bake: these exist for 1.x source compatibility and return 0.
    ///
    /// Uses `_size = 0.0`; [`prebake_glyphs_with`](Self::prebake_glyphs_with) takes every argument.
    pub fn prebake_glyphs(&mut self, _text: &str) -> i32 { self.prebake_glyphs_with(_text, 0.0) }
    /// [`prebake_glyphs`](Self::prebake_glyphs) with every argument.
    ///
    /// 2.0 bakes every glyph of a font when the font is added, so there is
    /// nothing to pre-bake: these exist for 1.x source compatibility and return 0.
    pub fn prebake_glyphs_with(&mut self, _text: &str, _size: f32) -> i32 { 0 }
    /// `prebake_glyph_range` with the default arguments.
    ///
    /// Uses `_size = 0.0`; [`prebake_glyph_range_with`](Self::prebake_glyph_range_with) takes every argument.
    pub fn prebake_glyph_range(&mut self, _first: u32, _last: u32) -> i32 { self.prebake_glyph_range_with(_first, _last, 0.0) }
    /// [`prebake_glyph_range`](Self::prebake_glyph_range) with every argument.
    pub fn prebake_glyph_range_with(&mut self, _first: u32, _last: u32, _size: f32) -> i32 { 0 }

    // -----------------------------------------------------------------------
    // Range slider
    // -----------------------------------------------------------------------

    /// Two-handle slider: lo <= hi within [v_min, v_max]; the nearer handle is picked.
    ///
    /// Uses `format = "%.2f"`; [`slider_range_with`](Self::slider_range_with) takes every argument.
    pub fn slider_range(&mut self, label: &str, lo: &mut f32, hi: &mut f32, v_min: f32, v_max: f32) -> bool { self.slider_range_with(label, lo, hi, v_min, v_max, "%.2f") }
    /// [`slider_range`](Self::slider_range) with every argument.
    ///
    /// Two-handle slider: lo <= hi within [v_min, v_max]; the nearer handle is picked.
    pub fn slider_range_with(&mut self, label: &str, lo: &mut f32, hi: &mut f32, v_min: f32, v_max: f32, format: &str) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let v_min = if v_min.is_finite() { v_min } else { 0.0 };
        let v_max = if !v_max.is_finite() || v_max <= v_min { v_min + 1.0 } else { v_max };
        let (lo0, hi0) = (*lo, *hi);
        let mut a = if lo.is_finite() { clampf(*lo, v_min, v_max) } else { v_min };
        let mut b = if hi.is_finite() { clampf(*hi, v_min, v_max) } else { v_max };
        if a > b { core::mem::swap(&mut a, &mut b); }

        self.push_id(label);
        let key = self.ex_slot_key("##range");
        let mut grab = self.ex_slot(key).grab;
        let w = maxf(self.calc_item_width(), 24.0);
        let h = self.get_frame_height();
        let p = self.get_cursor_screen_pos();
        let _ = self.invisible_button("##track", Vec2::new(w, h), ButtonFlags::NONE);
        let active = self.is_item_active();
        let hovered = self.is_item_hovered();
        let grab_r = h * 0.32;
        let x0 = p.x + grab_r;
        let x1 = p.x + w - grab_r;
        let to_x = |v: f32| x0 + (v - v_min) / (v_max - v_min) * (x1 - x0);
        if active {
            let mx = self.get_mouse_pos().x;
            if grab < 0 { grab = if (mx - to_x(a)).abs() <= (mx - to_x(b)).abs() { 0 } else { 1 }; } // the nearer handle
            let v = v_min + clampf((mx - x0) / maxf(x1 - x0, 1.0), 0.0, 1.0) * (v_max - v_min);
            if grab == 0 { a = minf(v, b); } else { b = maxf(v, a); }
        } else {
            grab = -1;
        }
        self.ex_slot(key).grab = grab;
        let t = self.ex_dl();
        let cy = p.y + h * 0.5;
        let (fbg, sg, sga) = (self.ex_col(StyleColor::FrameBg), self.ex_col(StyleColor::SliderGrab), self.ex_col(StyleColor::SliderGrabActive));
        {
            let dl = self.dl(t);
            dl.add_rect_filled_with(Vec2::new(p.x, cy - 2.0), Vec2::new(p.x + w, cy + 2.0), fbg, 2.0, DrawFlags::NONE);
            dl.add_rect_filled_with(Vec2::new(to_x(a), cy - 2.0), Vec2::new(to_x(b), cy + 2.0), sg, 2.0, DrawFlags::NONE);
            for i in 0..2 {
                let grabbed = active && grab == i;
                dl.add_circle_filled_with(Vec2::new(to_x(if i == 0 { a } else { b }), cy), if grabbed { grab_r + 1.0 } else { grab_r }, if grabbed || hovered { sga } else { sg }, 16);
            }
        }
        self.same_line();
        // The format is the caller's: only ever used with exactly two float arguments.
        let fmt_ok = format.contains('%') && !format.contains("%n") && !format.contains("%s");
        let f = if fmt_ok { format } else { "%.2f" };
        let one = cut_to(&sprintf(f, &[Arg::F(a as f64)]), 39).to_string();
        let two = cut_to(&sprintf(f, &[Arg::F(b as f64)]), 39).to_string();
        let buf = cut_to(&sprintf("%s - %s", &[Arg::S(&one), Arg::S(&two)]), 95).to_string();
        self.text_unformatted(&buf);
        let shown = ex_visible_label(label);
        if !shown.is_empty() {
            self.same_line();
            self.text_unformatted(shown);
        }
        self.pop_id();
        *lo = a;
        *hi = b;
        a != lo0 || b != hi0
    }

    pub fn slider_range_int(&mut self, label: &str, lo: &mut i32, hi: &mut i32, v_min: i32, v_max: i32) -> bool {
        let v_max = if v_max <= v_min { if v_min < i32::MAX { v_min + 1 } else { v_min } } else { v_max };
        let (lo0, hi0) = (*lo, *hi);
        let mut a = *lo as f32;
        let mut b = *hi as f32;
        let _ = self.slider_range_with(label, &mut a, &mut b, v_min as f32, v_max as f32, "%.0f");
        let ia = ((a as f64).round() as i64).clamp(v_min as i64, v_max as i64);
        let ib = ((b as f64).round() as i64).clamp(v_min as i64, v_max as i64);
        *lo = ia.min(ib) as i32;
        *hi = ia.max(ib) as i32;
        *lo != lo0 || *hi != hi0
    }

    // -----------------------------------------------------------------------
    // Tag input
    // -----------------------------------------------------------------------

    /// Tags as chips followed by an input: Enter or a comma adds, a chip's x or
    /// Backspace in the empty input removes. Returns true when the list changed.
    ///
    /// Uses `hint = "Add a tag"`; [`tag_input_with`](Self::tag_input_with) takes every argument.
    pub fn tag_input(&mut self, id: &str, tags: &mut Tags) -> bool { self.tag_input_with(id, tags, "Add a tag") }
    /// [`tag_input`](Self::tag_input) with every argument.
    ///
    /// Tags as chips followed by an input: Enter or a comma adds, a chip's x or
    /// Backspace in the empty input removes. Returns true when the list changed.
    pub fn tag_input_with(&mut self, id: &str, tags: &mut Tags, hint: &str) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        let mut changed = false;
        self.push_id(id);
        let key = self.ex_slot_key("##tags");
        let mut text = core::mem::take(&mut self.ex_slot(key).text);
        let right = self.get_cursor_screen_pos().x + maxf(self.get_content_region_avail().x, 1.0);
        let fp = self.style.frame_padding;
        let h = self.get_frame_height();
        let mut remove = -1;
        for i in 0..tags.size() {
            let tag = tags.get(i).to_string();
            let w = self.ex_size(&tag).x + fp.x * 2.0 + h * 0.8;
            if i > 0 {
                self.same_line_with(0.0, 4.0);
                if self.get_cursor_screen_pos().x + w > right { self.new_line(); } // wrap to the next row
            }
            self.push_id_int(i);
            let p = self.get_cursor_screen_pos();
            let _ = self.invisible_button("##chip", Vec2::new(w, h), ButtonFlags::NONE);
            let hovered = self.is_item_hovered();
            let t = self.ex_dl();
            let bg = self.ex_col(if hovered { StyleColor::ButtonHovered } else { StyleColor::Button });
            self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + w, p.y + h), bg, h * 0.5, DrawFlags::NONE);
            let tc = self.ex_col(StyleColor::Text);
            self.ex_text(Vec2::new(p.x + fp.x, p.y + fp.y), tc, &tag);
            // The x at the chip's right end removes it.
            let xc = Vec2::new(p.x + w - h * 0.5, p.y + h * 0.5);
            let r = h * 0.16;
            let over_x = hovered && self.get_mouse_pos().x > p.x + w - h * 0.9;
            let xcol = self.ex_col(if over_x { StyleColor::Text } else { StyleColor::TextDisabled });
            self.dl(t).add_line_with(Vec2::new(xc.x - r, xc.y - r), Vec2::new(xc.x + r, xc.y + r), xcol, 1.5);
            self.dl(t).add_line_with(Vec2::new(xc.x - r, xc.y + r), Vec2::new(xc.x + r, xc.y - r), xcol, 1.5);
            if over_x && self.is_mouse_clicked(MouseButton::Left) { remove = i; }
            self.pop_id();
        }
        if tags.size() > 0 {
            self.same_line_with(0.0, 6.0);
            if right - self.get_cursor_screen_pos().x < 90.0 { self.new_line(); }
        }
        let x = self.get_cursor_screen_pos().x;
        self.set_next_item_width(maxf(right - x, 60.0));
        let was_empty = text.is_empty();
        let enter = self.input_text_with_hint_with("##new", hint, &mut text, InputTextFlags::ENTER_RETURNS_TRUE);
        let focused = self.is_item_focused() || self.is_item_active();
        // A comma commits like Enter (pasting "a, b, c" adds three).
        while let Some(comma) = text.find(',') {
            changed = tags.add(&text[..comma]) || changed;
            text.drain(..comma + 1);
        }
        if enter {
            changed = tags.add(&text) || changed;
            text.clear();
            self.set_keyboard_focus_here_with(-1); // Enter leaves the field: come straight back for the next tag
        }
        if focused && was_empty && text.is_empty() && tags.size() > 0 && self.is_key_pressed(Key::Backspace) { remove = tags.size() - 1; }
        if remove >= 0 {
            tags.remove(remove);
            changed = true;
        }
        if text.len() > Tags::MAX_TAG_LENGTH {
            let n = cut_to(&text, Tags::MAX_TAG_LENGTH).len();
            text.truncate(n);
        }
        self.ex_slot(key).text = text;
        self.pop_id();
        changed
    }

    // -----------------------------------------------------------------------
    // Stat card / highlighted text
    // -----------------------------------------------------------------------

    /// Statistic with a change arrow: green when it goes the good way. Pass a
    /// non-finite delta for none.
    ///
    /// Uses `delta_suffix = "%"`, `up_is_good = true`, `width = 0.0`; [`stat_card_with`](Self::stat_card_with) takes every argument.
    pub fn stat_card(&mut self, label: &str, value: &str, delta: f32) { self.stat_card_with(label, value, delta, "%", true, 0.0) }
    /// [`stat_card`](Self::stat_card) with every argument.
    ///
    /// Statistic with a change arrow: green when it goes the good way. Pass a
    /// non-finite delta for none.
    pub fn stat_card_with(&mut self, label: &str, value: &str, delta: f32, delta_suffix: &str, up_is_good: bool, width: f32) {
        if self.current_window_for_items().is_none() { return; }
        let mut width = width;
        if width.is_nan() || width <= 0.0 || !width.is_finite() { width = maxf(160.0, self.ex_size(value).x * 1.6 + 24.0); }
        width = minf(width, 4096.0);
        let line = self.get_text_line_height();
        let has_delta = delta.is_finite() && delta < 3.0e38;
        let pad = self.style.frame_padding.x + 4.0;
        let h = pad * 2.0 + line * if has_delta { 3.4 } else { 2.4 };
        let p = self.get_cursor_screen_pos();
        let t = self.ex_dl();
        let (fbg, border, dis, text) =
            (self.ex_col(StyleColor::FrameBg), self.ex_col(StyleColor::Border), self.ex_col(StyleColor::TextDisabled), self.ex_col(StyleColor::Text));
        {
            let dl = self.dl(t);
            dl.add_rect_filled_with(p, Vec2::new(p.x + width, p.y + h), fbg, 6.0, DrawFlags::NONE);
            dl.add_rect_with(p, Vec2::new(p.x + width, p.y + h), border, 6.0, 1.0, DrawFlags::NONE);
            dl.push_clip_rect(Rect::new(p, Vec2::new(p.x + width, p.y + h)));
        }
        self.ex_text(Vec2::new(p.x + pad, p.y + pad), dis, label);
        // The value twice, offset by half a pixel: a bolder look without a second font.
        self.ex_text(Vec2::new(p.x + pad, p.y + pad + line * 1.2), text, value);
        self.ex_text(Vec2::new(p.x + pad + 0.5, p.y + pad + line * 1.2), text, value);
        if has_delta {
            let up = delta >= 0.0;
            let good = up == up_is_good;
            let col = if delta == 0.0 {
                dis
            } else if good {
                Color::rgba(48, 164, 108, 255)
            } else {
                Color::rgba(229, 72, 77, 255)
            };
            let y = p.y + pad + line * 2.4;
            let (ax, ay, s) = (p.x + pad + 5.0, y + line * 0.5, line * 0.28);
            if up {
                self.dl(t).add_triangle_filled(Vec2::new(ax, ay - s), Vec2::new(ax - s, ay + s), Vec2::new(ax + s, ay + s), col);
            } else {
                self.dl(t).add_triangle_filled(Vec2::new(ax, ay + s), Vec2::new(ax - s, ay - s), Vec2::new(ax + s, ay - s), col);
            }
            let suffix = cut_to(delta_suffix, 16);
            let buf = cut_to(&sprintf("%.1f%s", &[Arg::F(delta.abs() as f64), Arg::S(suffix)]), 63).to_string();
            self.ex_text(Vec2::new(p.x + pad + 14.0, y), col, &buf);
        }
        self.dl(t).pop_clip_rect();
        self.dummy(Vec2::new(width, h));
    }

    /// Text with every ASCII case-insensitive match of `query` marked. True on a match.
    ///
    /// Uses `highlight = Color(0)`; [`text_highlight_with`](Self::text_highlight_with) takes every argument.
    pub fn text_highlight(&mut self, text_value: &str, query: &str) -> bool { self.text_highlight_with(text_value, query, Color(0)) }
    /// [`text_highlight`](Self::text_highlight) with every argument.
    ///
    /// Text with every ASCII case-insensitive match of `query` marked. True on a match.
    pub fn text_highlight_with(&mut self, text_value: &str, query: &str, highlight: Color) -> bool {
        if self.current_window_for_items().is_none() { return false; }
        if query.is_empty() || query.len() > text_value.len() {
            self.text_unformatted(text_value);
            return false;
        }
        let mark = if highlight == AUTO { Color::rgba(255, 213, 79, 110) } else { highlight };
        let p = self.get_cursor_screen_pos();
        let line = self.get_text_line_height();
        let t = self.ex_dl();
        let tb = text_value.as_bytes();
        let qb = query.as_bytes();
        let mut any = false;
        let mut i = 0usize;
        let mut guard = 0;
        while i + qb.len() <= tb.len() && guard < 4096 {
            if ex_equal_ci(&tb[i..i + qb.len()], qb) {
                // Only single-line text is measured: a match after a newline is still reported.
                if !tb[..i + qb.len()].contains(&b'\n') {
                    if let (Some(pre), Some(upto), Some(m)) = (text_value.get(..i), text_value.get(..i + qb.len()), text_value.get(i..i + qb.len())) {
                        let x0 = self.ex_size(pre).x;
                        let x1 = self.ex_size(upto).x;
                        self.dl(t).add_rect_filled_with(Vec2::new(p.x + x0 - 1.0, p.y), Vec2::new(p.x + x1 + 1.0, p.y + line), mark, 2.0, DrawFlags::NONE);
                        let tc = self.ex_col(StyleColor::Text);
                        self.ex_text(Vec2::new(p.x + x0 + 0.5, p.y), tc, m); // bold
                    }
                }
                any = true;
                guard += 1;
                i += qb.len();
            } else {
                i += 1;
            }
        }
        self.text_unformatted(text_value);
        any
    }

    /// Long lists: `draw_row(ctx, i)` is called for the rows in view only.
    /// row_height <= 0 uses the text line height.
    pub fn virtual_list(&mut self, count: i32, row_height: f32, mut draw_row: impl FnMut(&mut Context, i32)) {
        let mut clipper = ListClipper::default();
        let h = if row_height > 0.0 { row_height } else { self.get_text_line_height_with_spacing() };
        clipper.begin(self, if count < 0 { 0 } else { count }, h);
        while clipper.step(self) {
            for i in clipper.display_start..clipper.display_end { draw_row(self, i); }
        }
    }

    // -----------------------------------------------------------------------
    // Window draw data
    // -----------------------------------------------------------------------

    fn add_window_lists<'a>(&'a self, dd: &mut DrawData<'a>, w: WinIdx, depth: i32) {
        let win = self.win(w);
        if !win.active || win.hidden_frames > 0 || win.dock_hidden || depth > 64 {
            return;
        }
        if !win.draw_list.commands().is_empty() {
            dd.add_draw_list(&win.draw_list);
        }
        for &c in &win.children_this_frame {
            if self.win(c).kind == WindowKind::Child {
                self.add_window_lists(dd, c, depth + 1);
            }
        }
    }

    /// After `render()`: the draw data of one top-level window and its child
    /// windows (in submission order, as `render()` does), positioned so the
    /// window's top-left corner is the origin, with the window rectangle.
    /// `None` when the window was not drawn this frame.
    pub fn get_window_draw_data(&self, window_name: &str) -> Option<(DrawData<'_>, Rect)> {
        let target = self.window_order.iter().copied().find(|&wi| {
            let w = self.win(wi);
            w.name == window_name && w.root == Some(wi)
        })?;
        let tw = self.win(target);
        if !tw.active || tw.hidden_frames > 0 {
            return None;
        }
        let mut dd = DrawData {
            display_pos: tw.pos,
            display_size: tw.size,
            framebuffer_scale: self.draw_framebuffer_scale,
            ..Default::default()
        };
        self.add_window_lists(&mut dd, target, 0);
        let rect = Rect::new(tw.pos, tw.pos + tw.size);
        (!dd.draw_lists.is_empty()).then_some((dd, rect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::flags::Cond;

    #[test]
    fn tags_dedupe_and_trim() {
        let mut t = Tags::default();
        assert!(t.add("  Rust "));
        assert!(!t.add("rust"));
        assert!(!t.add("   "));
        assert!(t.add("C++"));
        assert_eq!(t.size(), 2);
        assert_eq!(&t[0], "Rust");
        assert_eq!(t.get(5), "");
        t.remove(0);
        assert_eq!(t.items(), &["C++".to_string()]);
    }

    #[test]
    fn extras_draw_and_cache() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut tags = Tags::default();
        let (mut lo, mut hi) = (0.2f32, 0.8f32);
        let (mut ilo, mut ihi) = (2, 8);
        let mut pw = String::from("secret");
        let mut replayed = 0;
        for f in 0..6 {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(700.0, 560.0));
            let _ = ctx.begin("extras");
            if ctx.begin_cached("cached") {
                ctx.text("cached text");
                ctx.end_cached();
            }
            ctx.copy_button("copy", "text");
            ctx.keycap("Ctrl+Shift++");
            ctx.avatar_named_with("Ada Lovelace", 0.0, TextureId::NONE, Color::rgba(0, 200, 0, 255));
            ctx.password_input("Password", &mut pw);
            ctx.text_ellipsis_with("A rather long line of text that will not fit in the space", 120.0);
            ctx.key_value_f("Count", format_args!("{}", 42));
            ctx.divider_text("OR");
            ctx.badge_dot_with(120, AUTO);
            ctx.rolling_number_with("n", f as f64 * 10.0, 1, "$", " USD", 0.6);
            if ctx.begin_lazy_with("lazy", 40.0) {
                ctx.text("lazy");
                ctx.end_lazy();
            }
            ctx.begin_auto_height("auto");
            ctx.text("auto");
            ctx.end_auto_height();
            if ctx.begin_loading_swap("swap", f > 2) {
                ctx.text("loaded");
                ctx.end_loading_swap();
            }
            ctx.slider_range("Range", &mut lo, &mut hi, 0.0, 1.0);
            ctx.slider_range_int("IRange", &mut ilo, &mut ihi, 0, 10);
            ctx.tag_input("tags", &mut tags);
            ctx.stat_card("Users", "1,204", 3.5);
            assert!(ctx.text_highlight("Hello World", "world"));
            ctx.virtual_list(1000, 0.0, |c, i| c.text(format!("row {i}")));
            ctx.end();
            ctx.render();
            replayed += ctx.get_cached_region_stats().1;
        }
        assert!(replayed > 0, "the cached region replays once nothing changes");
        assert_eq!((ilo, ihi), (2, 8));
        assert!(ctx.get_window_draw_data("extras").is_some());
    }
}
