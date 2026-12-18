//! Text widgets, shared render helpers and log capture (port of
//! `src/widgets/vg_text.vg`).
//!
//! The C++ `text(fmt, ...)` family is printf-style; here they take a `&str`
//! (format with `format!` at the call site), so there is no format-string
//! hazard at all. The `text_fmt!`-style convenience is the [`crate::text!`]
//! macro.

use crate::core::context::{Context, DrawTarget};
use crate::core::input_types::{MouseButton, MouseCursor};
use crate::core::math::maxf;
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::core::window_state::{WinIdx, LOG_MAX_BYTES};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;

/// `ctx.text(format!(...))` in one call: `vangui::text!(ctx, "x = {}", x)`.
#[macro_export]
macro_rules! text {
    ($ctx:expr, $($arg:tt)*) => { $ctx.text(::std::format!($($arg)*)) };
}

impl Context {
    // -----------------------------------------------------------------------
    // Render helpers (shared by every widget)
    // -----------------------------------------------------------------------

    /// Frame background plus the optional border (rounding < 0 = style frame rounding).
    pub(crate) fn render_frame(&mut self, t: DrawTarget, min: Vec2, max: Vec2, fill: Color, border: bool, rounding: f32) {
        let rounding = if rounding < 0.0 { self.style.frame_rounding } else { rounding };
        let fbs = self.style.frame_border_size;
        let bc = self.style_color(StyleColor::Border, 1.0);
        let dl = self.dl(t);
        dl.add_rect_filled_with(min, max, fill, rounding, DrawFlags::NONE);
        if border && fbs > 0.0 { dl.add_rect_with(min, max, bc, rounding, fbs, DrawFlags::NONE); }
    }

    /// Text aligned inside [min, max] and clipped to `clip` (or the box).
    pub(crate) fn render_text_clipped(&mut self, t: DrawTarget, min: Vec2, max: Vec2, text: &str, align: Vec2, clip: Option<Rect>) {
        let vis = visible_label(text);
        if vis.is_empty() { return; }
        let sz = self.calc_text_size_with(vis, false, 0.0);
        let mut pos = min;
        if align.x > 0.0 { pos.x = maxf(pos.x, pos.x + (max.x - min.x - sz.x) * align.x); }
        if align.y > 0.0 { pos.y = maxf(pos.y, pos.y + (max.y - min.y - sz.y) * align.y); }
        let c = clip.unwrap_or(Rect::new(min, max));
        let need_clip = pos.x + sz.x > c.max.x || pos.y + sz.y > c.max.y || pos.x < c.min.x;
        if need_clip { self.dl(t).push_clip_rect(c); }
        let col = self.style_color(StyleColor::Text, 1.0);
        self.dl_text(t, pos, col, vis.as_bytes(), 0.0);
        if need_clip { self.dl(t).pop_clip_rect(); }
    }

    /// Triangle arrow (tree nodes, combos, collapse buttons).
    pub(crate) fn render_arrow(&mut self, t: DrawTarget, pos: Vec2, col: Color, dir: Dir, scale: f32) {
        let h = self.style.font_size;
        let r = h * 0.40 * scale;
        let c = pos + Vec2::new(r, r) + Vec2::new(h * 0.10 * scale, h * 0.10 * scale);
        let (a, b, d) = match dir {
            Dir::Up => (Vec2::new(0.000, -0.75), Vec2::new(-0.866, 0.75), Vec2::new(0.866, 0.75)),
            Dir::Down => (Vec2::new(0.000, 0.75), Vec2::new(0.866, -0.75), Vec2::new(-0.866, -0.75)),
            Dir::Left => (Vec2::new(-0.75, 0.000), Vec2::new(0.75, 0.866), Vec2::new(0.75, -0.866)),
            Dir::Right | Dir::None => (Vec2::new(0.75, 0.000), Vec2::new(-0.75, -0.866), Vec2::new(-0.75, 0.866)),
        };
        self.dl(t).add_triangle_filled(c + a * (r * 0.75), c + b * (r * 0.75), c + d * (r * 0.75), col);
    }

    /// Check mark of size `sz` at `pos`.
    pub(crate) fn render_check_mark(&mut self, t: DrawTarget, mut pos: Vec2, col: Color, mut sz: f32) {
        let thickness = maxf(sz / 5.0, 1.0);
        sz -= thickness * 0.5;
        pos += Vec2::new(thickness * 0.25, thickness * 0.25);
        let third = sz / 3.0;
        let bx = pos.x + third;
        let by = pos.y + sz - third * 0.5;
        let dl = self.dl(t);
        dl.path_clear();
        dl.path_line_to(Vec2::new(bx - third, by - third));
        dl.path_line_to(Vec2::new(bx, by));
        dl.path_line_to(Vec2::new(bx + third * 2.0, by - third * 2.0));
        dl.path_stroke_with(col, false, thickness);
    }

    // -----------------------------------------------------------------------
    // Core text emission
    // -----------------------------------------------------------------------

    fn wrap_width_for(&self, wi: WinIdx, wrapped: bool) -> f32 {
        let mut wrap_x = -1.0f32;
        if let Some(&top) = self.text_wrap_pos_stack.last() { wrap_x = top; }
        if wrapped && wrap_x < 0.0 { wrap_x = 0.0; }
        if wrap_x < 0.0 { return 0.0; }
        let w = self.win(wi);
        let max_x = if wrap_x == 0.0 { self.line_max_x(wi) } else { w.pos.x + wrap_x };
        maxf(max_x - w.cursor.x, 1.0)
    }

    fn text_impl(&mut self, s: &str, col: Color, wrapped: bool) {
        let Some(wi) = self.current_window_for_items() else { return };
        let wrap = self.wrap_width_for(wi, wrapped);
        let (cursor, off) = { let w = self.win(wi); (w.cursor, w.curr_line_text_offset) };
        let pos = Vec2::new(cursor.x, cursor.y + off);
        let mut sz = self.text_size_raw(s.as_bytes(), wrap);
        sz.x = sz.x.ceil();
        let bb = Rect::new(pos, pos + sz);
        self.item_size(Vec2::new(sz.x, sz.y + off), -1.0);
        if !self.item_add(Id::NONE, bb) && self.is_clipped(bb) { return; }
        self.dl_text(DrawTarget::Window(wi), pos, col, s.as_bytes(), wrap);
        if self.log_active && self.log_buffer.len() + s.len() < LOG_MAX_BYTES {
            self.log_buffer.push_str(s);
            self.log_buffer.push('\n');
        }
    }

    /// Text (no formatting is applied; see [`crate::text!`]).
    pub fn text(&mut self, s: impl AsRef<str>) {
        let c = self.style_color(StyleColor::Text, 1.0);
        self.text_impl(s.as_ref(), c, false);
    }
    /// Same as [`Context::text`] (the C++ `text_unformatted`).
    pub fn text_unformatted(&mut self, s: &str) { self.text(s); }
    pub fn text_colored(&mut self, col: Color, s: impl AsRef<str>) { self.text_impl(s.as_ref(), col, false); }
    pub fn text_disabled(&mut self, s: impl AsRef<str>) {
        let c = self.style_color(StyleColor::TextDisabled, 1.0);
        self.text_impl(s.as_ref(), c, false);
    }
    /// Text wrapped at the content edge (or the pushed wrap position).
    pub fn text_wrapped(&mut self, s: impl AsRef<str>) {
        let c = self.style_color(StyleColor::Text, 1.0);
        self.text_impl(s.as_ref(), c, true);
    }

    /// Value text in an item-width box, label on the right (like an input).
    pub fn label_text(&mut self, label: &str, value: impl AsRef<str>) {
        let value = value.as_ref();
        let Some(wi) = self.current_window_for_items() else { return };
        let width = self.calc_item_width();
        let vis = visible_label(label);
        let st_fp = self.style.frame_padding;
        let st_iis = self.style.item_inner_spacing;
        let cursor = self.win(wi).cursor;
        let pos = Vec2::new(cursor.x, cursor.y + st_fp.y);
        let lsz = self.calc_text_size_with(vis, false, 0.0);
        let h = self.style.font_size + st_fp.y * 2.0;
        let bb = Rect::from_coords(cursor.x, cursor.y, cursor.x + width + if lsz.x > 0.0 { st_iis.x + lsz.x } else { 0.0 }, cursor.y + h);
        self.item_size(bb.size(), -1.0);
        if !self.item_add(Id::NONE, bb) && self.is_clipped(bb) { return; }
        let col = self.style_color(StyleColor::Text, 1.0);
        let t = DrawTarget::Window(wi);
        self.dl(t).push_clip_rect(Rect::from_coords(pos.x, bb.min.y, pos.x + width, bb.max.y));
        self.dl_text(t, pos, col, value.as_bytes(), 0.0);
        self.dl(t).pop_clip_rect();
        if !vis.is_empty() { self.dl_text(t, Vec2::new(pos.x + width + st_iis.x, pos.y), col, vis.as_bytes(), 0.0); }
    }

    /// Text with a bullet in front.
    pub fn bullet_text(&mut self, value: impl AsRef<str>) {
        let value = value.as_ref();
        let Some(wi) = self.current_window_for_items() else { return };
        let line_h = self.style.font_size;
        let (cursor, off) = { let w = self.win(wi); (w.cursor, w.curr_line_text_offset) };
        let pos = Vec2::new(cursor.x, cursor.y + off);
        let tsz = self.calc_text_size_with(value, false, 0.0);
        let indent_w = line_h + self.style.item_inner_spacing.x * 0.5;
        let bb = Rect::from_coords(pos.x, pos.y, pos.x + indent_w + tsz.x, pos.y + maxf(tsz.y, line_h));
        self.item_size(bb.size(), -1.0);
        if !self.item_add(Id::NONE, bb) && self.is_clipped(bb) { return; }
        let col = self.style_color(StyleColor::Text, 1.0);
        let t = DrawTarget::Window(wi);
        self.dl(t).add_circle_filled(Vec2::new(pos.x + line_h * 0.5, pos.y + line_h * 0.5), line_h * 0.14, col);
        self.dl_text(t, Vec2::new(pos.x + indent_w, pos.y), col, value.as_bytes(), 0.0);
    }

    /// A bullet; the next item continues on the same line.
    pub fn bullet(&mut self) {
        let Some(wi) = self.current_window_for_items() else { return };
        let line_h = self.style.font_size;
        let pos = self.win(wi).cursor;
        let bb = Rect::new(pos, Vec2::new(pos.x + line_h, pos.y + line_h));
        self.item_size(bb.size(), -1.0);
        let _ = self.item_add(Id::NONE, bb);
        let off = self.win(wi).curr_line_text_offset;
        let col = self.style_color(StyleColor::Text, 1.0);
        self.dl(DrawTarget::Window(wi)).add_circle_filled(Vec2::new(pos.x + line_h * 0.5, pos.y + line_h * 0.5 + off), line_h * 0.14, col);
        let sp = self.style.item_inner_spacing.x * 0.5;
        self.same_line_with(0.0, sp);
    }

    /// Separator with a text label on the left.
    pub fn separator_text(&mut self, label: impl AsRef<str>) {
        let label = label.as_ref();
        let Some(wi) = self.current_window_for_items() else { return };
        let vis = visible_label(label);
        let tsz = self.calc_text_size_with(vis, false, 0.0);
        let pad_y = self.style.frame_padding.y;
        let pos = self.win(wi).cursor;
        let x_end = self.line_max_x(wi);
        let h = tsz.y + pad_y * 2.0;
        let bb = Rect::from_coords(pos.x, pos.y, x_end, pos.y + h);
        self.item_size(Vec2::new(x_end - pos.x, h), -1.0);
        if !self.item_add(Id::NONE, bb) && self.is_clipped(bb) { return; }
        let y = (pos.y + h * 0.5).round() + 0.5;
        let sep = self.style_color(StyleColor::Separator, 1.0);
        let tcol = self.style_color(StyleColor::Text, 1.0);
        let t = DrawTarget::Window(wi);
        self.dl_text(t, Vec2::new(pos.x, pos.y + pad_y), tcol, vis.as_bytes(), 0.0);
        let lx = pos.x + tsz.x + self.style.item_spacing.x;
        if lx < x_end { self.dl(t).add_line(Vec2::new(lx, y), Vec2::new(x_end, y), sep); }
    }

    // -----------------------------------------------------------------------
    // Value helpers
    // -----------------------------------------------------------------------

    pub fn value_bool(&mut self, prefix: &str, b: bool) { self.text(format!("{}: {}", prefix, if b { "true" } else { "false" })); }
    pub fn value_i32(&mut self, prefix: &str, v: i32) { self.text(format!("{prefix}: {v}")); }
    pub fn value_u32(&mut self, prefix: &str, v: u32) { self.text(format!("{prefix}: {v}")); }
    /// `prefix: value` with 3 decimals (the C++ default "%.3f").
    pub fn value_f32(&mut self, prefix: &str, v: f32) { self.value_f32_fmt(prefix, v, ""); }
    /// `prefix: value` with a printf format for the value (`value(prefix, f32, fmt)`);
    /// a format without `%` means "%.3f". The text is cut at 127 bytes like the C++ buffer.
    pub fn value_f32_fmt(&mut self, prefix: &str, v: f32, fmt: &str) {
        use crate::core::number_format::{sprintf, Arg};
        use crate::widgets::common::cbuf_string;
        let s = if fmt.contains('%') {
            let full = cbuf_string(format!("%s: {fmt}"), 96);
            sprintf(&full, &[Arg::S(prefix), Arg::F(v as f64)])
        } else {
            sprintf("%s: %.3f", &[Arg::S(prefix), Arg::F(v as f64)])
        };
        let s = cbuf_string(s, 128);
        self.text_unformatted(&s);
    }

    // -----------------------------------------------------------------------
    // Hyperlink-style text
    // -----------------------------------------------------------------------

    /// Clickable text; returns true when clicked.
    pub fn text_link(&mut self, label: &str) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let sz = self.calc_text_size_with(vis, false, 0.0);
        let (cursor, off) = { let w = self.win(wi); (w.cursor, w.curr_line_text_offset) };
        let pos = Vec2::new(cursor.x, cursor.y + off);
        let bb = Rect::new(pos, pos + sz);
        self.item_size(sz, -1.0);
        let _ = self.item_add(id, bb);
        let (pressed, hovered, _held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        if hovered { self.mouse_cursor = MouseCursor::Hand; }
        let col = if hovered { Color::rgba(130, 180, 255, 255) } else { Color::rgba(100, 150, 240, 255) };
        let t = DrawTarget::Window(wi);
        self.dl_text(t, pos, col, vis.as_bytes(), 0.0);
        if hovered { self.dl(t).add_line(Vec2::new(pos.x, pos.y + sz.y - 1.0), Vec2::new(pos.x + sz.x, pos.y + sz.y - 1.0), col); }
        pressed
    }

    /// `text_link` that calls the open-URL handler when clicked.
    ///
    /// Uses `url = ""`; [`text_link_open_url_with`](Self::text_link_open_url_with) takes every argument.
    pub fn text_link_open_url(&mut self, label: &str) -> bool { self.text_link_open_url_with(label, "") }
    /// [`text_link_open_url`](Self::text_link_open_url) with every argument.
    ///
    /// `text_link` that calls the open-URL handler when clicked.
    pub fn text_link_open_url_with(&mut self, label: &str, url: &str) -> bool {
        let clicked = self.text_link(label);
        if clicked {
            if let Some(f) = self.open_url_fn.as_mut() {
                f(url);
            } else {
                self.debug_log(format!("text_link_open_url: no open_url handler set (url: {url})"));
            }
        }
        clicked
    }

    /// Handler for `text_link_open_url` (e.g. the platform's browser launcher).
    pub fn set_open_url_handler(&mut self, f: Option<crate::core::context::TextFn>) { self.open_url_fn = f; }

    // -----------------------------------------------------------------------
    // Logging (log_to_* capture text emitted by widgets)
    // -----------------------------------------------------------------------

    /// Adds a line to the active capture (bounded at 8 MB).
    pub fn log_text(&mut self, s: &str) {
        if !self.log_active || self.log_buffer.len() + s.len() >= LOG_MAX_BYTES { return; }
        self.log_buffer.push_str(s);
        self.log_buffer.push('\n');
    }
    /// Starts capturing into the log buffer (`depth`: tree nodes opened while logging).
    pub fn log_to_buffer(&mut self, auto_open_depth: i32) {
        self.log_auto_open_depth = auto_open_depth;
        self.log_active = true;
        self.log_buffer.clear();
        self.log_to_clipboard = false;
        self.log_file_path.clear();
    }
    pub fn log_to_clipboard(&mut self, depth: i32) {
        self.log_to_buffer(depth);
        self.log_to_clipboard = true;
    }
    /// Capture to a file (`None` = Config::log_filename or "vangui_log.txt").
    ///
    /// Uses `path = None`; [`log_to_file_with`](Self::log_to_file_with) takes every argument.
    pub fn log_to_file(&mut self, depth: i32) { self.log_to_file_with(depth, None) }
    /// [`log_to_file`](Self::log_to_file) with every argument.
    ///
    /// Capture to a file (`None` = Config::log_filename or "vangui_log.txt").
    pub fn log_to_file_with(&mut self, depth: i32, path: Option<&str>) {
        self.log_to_buffer(depth);
        self.log_file_path = match path {
            Some(p) => p.to_string(),
            None => if self.config.log_filename.is_empty() { "vangui_log.txt".to_string() } else { self.config.log_filename.clone() },
        };
    }
    /// Capture to stdout.
    pub fn log_to_tty(&mut self, depth: i32) {
        self.log_to_file(depth);
        self.log_file_path = "-".to_string();
    }
    /// Ends the capture and delivers it.
    pub fn log_finish(&mut self) {
        if self.log_active && self.log_to_clipboard {
            let text = self.log_buffer.clone();
            self.set_clipboard_text(&text);
        }
        if self.log_active && !self.log_file_path.is_empty() {
            if self.log_file_path == "-" {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(self.log_buffer.as_bytes());
                let _ = out.flush();
            } else {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.log_file_path) {
                    let _ = f.write_all(self.log_buffer.as_bytes());
                }
            }
        }
        self.log_active = false;
        self.log_to_clipboard = false;
        self.log_file_path.clear();
    }
    pub fn get_log_buffer(&self) -> &str { &self.log_buffer }

    /// Unused-click helper so `MouseButton` stays referenced for docs.
    #[allow(dead_code)]
    fn _mb(_: MouseButton) {}
}
