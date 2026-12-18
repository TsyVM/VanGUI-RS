//! Banners and snackbars (port of `src/app/vg_banners.vg` and
//! `include/vangui/app/vg_banners.h`).
//!
//! * [`Context::banner_show`] / [`Context::banner_draw`]: a per-context queue
//!   of dismissible viewport banners drawn on the foreground layer, fading.
//! * [`Context::banner`]: an inline banner inside any window.
//! * The 1.x Banner / Snackbar: [`Context::banner_with_action`] (C++ overload
//!   `banner(id, type, text, action_label, p_open)`) and the bottom-centre
//!   snackbar queue, rendered automatically in `end_frame()`.

use std::collections::VecDeque;

use crate::anim::motion::{AnimParams, Easing, SpringParams};
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::maxf;
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Id, Rect, Vec2, Vec4};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;
use crate::widgets::common::cbuf;
use crate::Cond;

/// Kind of a banner (`VgBannerType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BannerType {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// A queued viewport banner (`VgBannerItem`).
#[derive(Clone, Debug)]
pub(crate) struct BannerItem {
    pub kind: BannerType,
    pub message: String,
    pub duration: f32,
    pub age: f32,
    pub dismissible: bool,
}

/// One snackbar (`VgSnack`).
#[derive(Clone, Debug, Default)]
struct Snack {
    id: i32,
    text: String,
    action: String,
    /// Seconds left; paused while hovered.
    remaining: f32,
    height: f32,
    leaving: bool,
    hovered: bool,
}

/// The snackbar ring (`VgSnackState`).
#[derive(Clone, Debug)]
pub(crate) struct SnackState {
    snacks: Vec<Snack>,
    next_id: i32,
    frame: u64,
    result: i32,
}

impl Default for SnackState {
    fn default() -> Self { SnackState { snacks: Vec::new(), next_id: 1, frame: u64::MAX, result: -1 } }
}

const SNACK_MAX: usize = 6;
const MAX_QUEUED_BANNERS: usize = 8;
const BANNER_FADE: f32 = 0.35;
const BANNER_WIDTH: f32 = 480.0;

fn banner_accent(kind: BannerType) -> Color {
    match kind {
        BannerType::Info => Color::from_float(0.21, 0.60, 0.92, 1.0),
        BannerType::Success => Color::from_float(0.29, 0.69, 0.34, 1.0),
        BannerType::Warning => Color::from_float(0.95, 0.76, 0.19, 1.0),
        BannerType::Error => Color::from_float(0.90, 0.28, 0.24, 1.0),
    }
}

fn banner_name(kind: BannerType) -> &'static str {
    match kind {
        BannerType::Info => "Info",
        BannerType::Success => "Success",
        BannerType::Warning => "Warning",
        BannerType::Error => "Error",
    }
}

fn fade_alpha(b: &BannerItem) -> u8 {
    let mut a = 1.0f32;
    if b.age < 0.12 { a = b.age / 0.12; }
    let left = b.duration - b.age;
    if left < BANNER_FADE { a = a.min(maxf(left, 0.0) / BANNER_FADE); }
    (a.clamp(0.0, 1.0) * 255.0) as u8
}

fn type_colors(t: BannerType) -> (Vec4, Vec4) {
    let accent = match t {
        BannerType::Success => Vec4::new(0.20, 0.66, 0.33, 1.0),
        BannerType::Warning => Vec4::new(0.98, 0.74, 0.02, 1.0),
        BannerType::Error => Vec4::new(0.91, 0.30, 0.24, 1.0),
        BannerType::Info => Vec4::new(0.26, 0.59, 0.98, 1.0),
    };
    (Vec4::new(accent.x, accent.y, accent.z, 0.15), accent)
}

fn v4col(c: Vec4) -> Color { Color::from_float(c.x, c.y, c.z, c.w) }

fn snack_key(id: i32, salt: u32) -> Id { Id(0x534E_4B00_0000_0000u64 ^ ((salt as u64) << 32) ^ ((id as u32 as u64).wrapping_mul(2_654_435_761))) }

impl Context {
    fn banners(&mut self) -> &mut VecDeque<BannerItem> { self.enh().modules.get::<VecDeque<BannerItem>>("banners") }
    fn snacks(&mut self) -> &mut SnackState { self.enh().modules.get::<SnackState>("snacks") }
    fn scol(&self, c: StyleColor, a: f32) -> Color { Color(self.get_color_u32_with(c, a)) }

    // -----------------------------------------------------------------------
    // Queue API
    // -----------------------------------------------------------------------

    /// Queues a dismissible banner at the top of the viewport (see [`banner_draw`](Self::banner_draw)).
    ///
    /// Uses `duration = 4.0`, `dismissible = true`; [`banner_show_with`](Self::banner_show_with) takes every argument.
    pub fn banner_show(&mut self, kind: BannerType, message: &str) { self.banner_show_with(kind, message, 4.0, true) }
    /// [`banner_show`](Self::banner_show) with every argument.
    ///
    /// Queues a dismissible banner at the top of the viewport (see [`banner_draw`](Self::banner_draw)).
    pub fn banner_show_with(&mut self, kind: BannerType, message: &str, duration: f32, dismissible: bool) {
        let q = self.banners();
        if q.len() >= MAX_QUEUED_BANNERS { q.pop_front(); }
        q.push_back(BannerItem { kind, message: message.to_owned(), duration: maxf(duration, 0.5), age: 0.0, dismissible });
    }

    pub fn banner_clear(&mut self) { self.banners().clear(); }

    pub fn banner_count(&self) -> i32 {
        self.enhancements.as_deref().and_then(|e| e.modules.try_get::<VecDeque<BannerItem>>("banners")).map_or(0, |q| q.len() as i32)
    }

    /// Draws the queued banners as an overlay. True when one was dismissed.
    pub fn banner_draw(&mut self) -> bool {
        if self.banners().is_empty() { return false; }
        let t = DrawTarget::Foreground;
        let width = BANNER_WIDTH.min(maxf(120.0, self.display_size.x - 32.0));
        let pad = 12.0f32;
        let close_w = 22.0f32;
        let wrap = width - pad * 2.0 - close_w;
        let mut y = 12.0f32;
        let mut dismissed = false;
        let dt = self.delta_time;
        let mut queue = std::mem::take(self.banners());

        let mut i = 0;
        while i < queue.len() {
            queue[i].age += dt;
            let b = queue[i].clone();
            let expired = b.age >= b.duration;
            let msg_size = self.calc_text_size_with(&b.message, false, wrap);
            let h = msg_size.y + pad * 2.0;
            let x = (self.display_size.x - width) * 0.5;
            let bb = Rect::new(Vec2::new(x, y), Vec2::new(x + width, y + h));
            let alpha = fade_alpha(&b);
            y += h + 8.0;
            if alpha < 4 {
                if expired {
                    queue.remove(i);
                    dismissed = true;
                } else {
                    i += 1;
                }
                continue;
            }
            let accent = banner_accent(b.kind).with_alpha(alpha);
            let bg = self.style_color(StyleColor::PopupBg, 1.0).with_alpha((alpha as u32 * 245 / 255) as u8);
            let border = self.style_color(StyleColor::Border, 1.0).with_alpha(alpha);
            let text = self.style_color(StyleColor::Text, 1.0).with_alpha(alpha);
            {
                let dl = self.dl(t);
                dl.add_rect_filled_with(Vec2::new(bb.min.x + 1.5, bb.min.y + 2.5), Vec2::new(bb.max.x + 1.5, bb.max.y + 2.5), Color::rgba(0, 0, 0, alpha / 5), 6.0,
                                   DrawFlags::NONE);
                dl.add_rect_filled_with(bb.min, bb.max, bg, 6.0, DrawFlags::NONE);
                dl.add_rect_with(bb.min, bb.max, border, 6.0, 1.0, DrawFlags::NONE);
                dl.add_rect_filled_with(bb.min, Vec2::new(bb.min.x + 4.0, bb.max.y), accent, 6.0, DrawFlags::NONE);
            }
            self.dl_text(t, Vec2::new(bb.min.x + 14.0, bb.min.y + pad - 2.0), accent, banner_name(b.kind).as_bytes(), 0.0);
            self.dl_text(t, Vec2::new(bb.min.x + 14.0, bb.min.y + pad + 12.0), text, b.message.as_bytes(), wrap);

            // Close button.
            let close_bb = Rect::new(Vec2::new(bb.max.x - close_w - 4.0, bb.min.y + 6.0), Vec2::new(bb.max.x - 4.0, bb.min.y + 6.0 + close_w));
            let mut close_clicked = false;
            if b.dismissible {
                let close_hovered = close_bb.contains(self.input.mouse_pos);
                let c = close_bb.center();
                let k = 4.0;
                let xcol = if close_hovered { self.style_color(StyleColor::Text, 1.0) } else { self.style_color(StyleColor::TextDisabled, 1.0).with_alpha(alpha) };
                self.dl(t).add_line_with(Vec2::new(c.x - k, c.y - k), Vec2::new(c.x + k, c.y + k), xcol, 1.4);
                self.dl(t).add_line_with(Vec2::new(c.x + k, c.y - k), Vec2::new(c.x - k, c.y + k), xcol, 1.4);
                close_clicked = close_hovered && self.input.is_mouse_clicked(MouseButton::Left);
            }
            if expired || close_clicked {
                queue.remove(i);
                dismissed = true;
            } else {
                i += 1;
            }
        }
        // Age out expired banners even when they were not clicked.
        let before = queue.len();
        queue.retain(|b| b.age < b.duration);
        if queue.len() != before { dismissed = true; }
        *self.banners() = queue;
        dismissed
    }

    // -----------------------------------------------------------------------
    // Inline banner
    // -----------------------------------------------------------------------

    /// Inline banner inside the current window: title, message and (with
    /// `p_open`) a close button that clears it. False on the frame it is
    /// dismissed (and while it is closed).
    ///
    /// Uses `p_open = None`; [`banner_with`](Self::banner_with) takes every argument.
    pub fn banner(&mut self, kind: BannerType, title: &str, message: &str) -> bool { self.banner_with(kind, title, message, None) }
    /// [`banner`](Self::banner) with every argument.
    ///
    /// Inline banner inside the current window: title, message and (with
    /// `p_open`) a close button that clears it. False on the frame it is
    /// dismissed (and while it is closed).
    pub fn banner_with(&mut self, kind: BannerType, title: &str, message: &str, p_open: Option<&mut bool>) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        if p_open.as_deref() == Some(&false) { return false; }
        let rounding = self.style.frame_rounding;
        let vis_title = visible_label(title);
        let id = hash_str(if title.is_empty() { "##banner" } else { title }, self.id_seed());
        let cursor = self.win(w).cursor;
        let width = maxf(80.0, self.line_max_x(w) - cursor.x);
        let pad = 10.0f32;
        let close_w = 20.0f32;
        let text_w = maxf(20.0, width - pad * 2.0 - close_w - 6.0);
        let title_size = self.calc_text_size_with(vis_title, false, text_w);
        let msg_size = if message.is_empty() { Vec2::ZERO } else { self.calc_text_size_with(message, false, text_w) };
        let h = pad * 2.0 + title_size.y + if message.is_empty() { 0.0 } else { msg_size.y + 3.0 };
        let bb = Rect::new(cursor, Vec2::new(cursor.x + width, cursor.y + h));

        self.item_size(Vec2::new(width, h), -1.0);
        self.item_add(id, bb);
        let t = DrawTarget::Window(w);
        let accent = banner_accent(kind);
        let bg = self.style_color(StyleColor::PopupBg, 1.0).blend(accent, 0.10);
        let border = self.style_color(StyleColor::Border, 1.0);
        let (text, dis) = (self.style_color(StyleColor::Text, 1.0), self.style_color(StyleColor::TextDisabled, 1.0));
        {
            let dl = self.dl(t);
            dl.add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
            dl.add_rect_with(bb.min, bb.max, border, rounding, 1.0, DrawFlags::NONE);
            dl.add_rect_filled_with(bb.min, Vec2::new(bb.min.x + 4.0, bb.max.y), accent, rounding, DrawFlags::NONE);
        }
        self.dl_text(t, Vec2::new(bb.min.x + pad + 4.0, bb.min.y + pad), text, vis_title.as_bytes(), text_w);
        if !message.is_empty() {
            self.dl_text(t, Vec2::new(bb.min.x + pad + 4.0, bb.min.y + pad + title_size.y + 3.0), dis, message.as_bytes(), text_w);
        }

        let mut closed = false;
        if p_open.is_some() {
            let close_bb = Rect::new(Vec2::new(bb.max.x - close_w - 4.0, bb.min.y + 5.0), Vec2::new(bb.max.x - 5.0, bb.min.y + close_w + 5.0));
            let close_id = hash_str("#close", id);
            self.set_next_item_allow_overlap();
            self.item_add(close_id, close_bb);
            let (pressed, hovered, _) = self.button_behavior(close_bb, close_id, ButtonFlags::NONE);
            if pressed { closed = true; }
            let c = close_bb.center();
            let k = 4.0;
            let xcol = if hovered { text } else { dis };
            self.dl(t).add_line_with(Vec2::new(c.x - k, c.y - k), Vec2::new(c.x + k, c.y + k), xcol, 1.4);
            self.dl(t).add_line_with(Vec2::new(c.x + k, c.y - k), Vec2::new(c.x - k, c.y + k), xcol, 1.4);
        }
        if closed {
            if let Some(o) = p_open { *o = false; }
            return false;
        }
        true
    }

    // -----------------------------------------------------------------------
    // 1.x Banner / Snackbar
    // -----------------------------------------------------------------------

    fn draw_banner_glyph(&mut self, t: DrawTarget, kind: BannerType, c: Vec2, r: f32, col: Color) {
        let th = if r * 0.24 > 1.2 { r * 0.24 } else { 1.2 };
        let dl = self.dl(t);
        match kind {
            BannerType::Success => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.path_line_to(Vec2::new(c.x - r * 0.45, c.y + r * 0.02));
                dl.path_line_to(Vec2::new(c.x - r * 0.12, c.y + r * 0.35));
                dl.path_line_to(Vec2::new(c.x + r * 0.48, c.y - r * 0.32));
                dl.path_stroke_with(col, false, th);
            }
            BannerType::Warning => {
                dl.add_triangle_with(Vec2::new(c.x, c.y - r), Vec2::new(c.x + r * 1.05, c.y + r * 0.85), Vec2::new(c.x - r * 1.05, c.y + r * 0.85), col, th);
                dl.add_line_with(Vec2::new(c.x, c.y - r * 0.35), Vec2::new(c.x, c.y + r * 0.25), col, th);
                dl.add_circle_filled(Vec2::new(c.x, c.y + r * 0.55), th * 0.7, col);
            }
            BannerType::Error => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.add_line_with(Vec2::new(c.x - r * 0.38, c.y - r * 0.38), Vec2::new(c.x + r * 0.38, c.y + r * 0.38), col, th);
                dl.add_line_with(Vec2::new(c.x + r * 0.38, c.y - r * 0.38), Vec2::new(c.x - r * 0.38, c.y + r * 0.38), col, th);
            }
            BannerType::Info => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.add_line_with(Vec2::new(c.x, c.y - r * 0.05), Vec2::new(c.x, c.y + r * 0.5), col, th);
                dl.add_circle_filled(Vec2::new(c.x, c.y - r * 0.42), th * 0.7, col);
            }
        }
    }

    /// Inline full-width banner (1.x Banner; C++ overload `banner(id, type,
    /// text, action_label, p_open)`): tinted background, accent stripe, type
    /// glyph, optional action button (returns true when pressed) and an
    /// optional close button that clears `p_open`.
    pub fn banner_with_action(&mut self, id: &str, kind: BannerType, text: Option<&str>, action_label: Option<&str>, p_open: Option<&mut bool>) -> bool {
        let Some(w) = self.current_window else { return false };
        let t = DrawTarget::Window(w);
        let k = self.get_font_size() / 13.0;
        let pad = 8.0 * k;
        let avail = self.get_content_region_avail().x;
        let h = self.get_frame_height() + pad;
        let p0 = self.get_cursor_screen_pos();
        let p1 = Vec2::new(p0.x + avail, p0.y + h);
        let (bg, accent) = type_colors(kind);
        let rounding = 4.0 * k;
        self.dl(t).add_rect_filled_with(p0, p1, v4col(bg), rounding, DrawFlags::NONE);
        self.dl(t).add_rect_filled_with(p0, Vec2::new(p0.x + 3.0 * k, p1.y), v4col(accent), rounding, DrawFlags::ROUND_CORNERS_LEFT);
        self.push_id(id);
        let mut action = false;
        let gr = self.get_font_size() * 0.42;
        self.draw_banner_glyph(t, kind, Vec2::new(p0.x + pad + 4.0 * k + gr, p0.y + h * 0.5), gr, v4col(accent));
        let ty = p0.y + (h - self.get_text_line_height()) * 0.5;
        if let Some(text) = text {
            let c = self.scol(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(p0.x + pad + 8.0 * k + gr * 2.0 + 6.0 * k, ty), c, text.as_bytes(), 0.0);
        }
        let mut rx = p1.x - pad;
        if let Some(open) = p_open {
            let bw = self.get_frame_height();
            rx -= bw;
            self.set_cursor_screen_pos(Vec2::new(rx, p0.y + (h - bw) * 0.5));
            let bmn = self.get_cursor_screen_pos();
            if self.invisible_button("##close", Vec2::new(bw, bw), ButtonFlags::NONE) { *open = false; }
            let hov = self.is_item_hovered();
            if hov {
                let c = self.scol(StyleColor::ButtonHovered, 1.0);
                self.dl(t).add_rect_filled_with(bmn, Vec2::new(bmn.x + bw, bmn.y + bw), c, rounding, DrawFlags::NONE);
            }
            let x = bw * 0.3;
            let xc = self.scol(if hov { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
            self.dl(t).add_line_with(Vec2::new(bmn.x + x, bmn.y + x), Vec2::new(bmn.x + bw - x, bmn.y + bw - x), xc, 1.5 * k);
            self.dl(t).add_line_with(Vec2::new(bmn.x + bw - x, bmn.y + x), Vec2::new(bmn.x + x, bmn.y + bw - x), xc, 1.5 * k);
            rx -= pad;
        }
        if let Some(label) = action_label.filter(|l| !l.is_empty()) {
            let bw = self.calc_text_size(label).x + self.style.frame_padding.x * 2.0;
            rx -= bw;
            let fh = self.get_frame_height();
            self.set_cursor_screen_pos(Vec2::new(rx, p0.y + (h - fh) * 0.5));
            if self.small_button(label) { action = true; }
        }
        self.pop_id();
        self.set_cursor_screen_pos(p0);
        self.dummy(Vec2::new(avail, h));
        action
    }

    /// Queues a bottom-centre snackbar (max 6, oldest dropped; duration <= 0
    /// = 4 s). Returns its id.
    ///
    /// Uses `action_label = None`, `duration = 4.0`; [`snackbar_with`](Self::snackbar_with) takes every argument.
    pub fn snackbar(&mut self, text: &str) -> i32 { self.snackbar_with(text, None, 4.0) }
    /// [`snackbar`](Self::snackbar) with every argument.
    ///
    /// Queues a bottom-centre snackbar (max 6, oldest dropped; duration <= 0
    /// = 4 s). Returns its id.
    pub fn snackbar_with(&mut self, text: &str, action_label: Option<&str>, duration: f32) -> i32 {
        let st = self.snacks();
        if st.snacks.len() == SNACK_MAX { st.snacks.remove(0); }
        let id = st.next_id;
        st.next_id = st.next_id.wrapping_add(1);
        if st.next_id <= 0 { st.next_id = 1; }
        st.snacks.push(Snack {
            id,
            text: cbuf(text, 256).to_owned(),
            action: cbuf(action_label.unwrap_or(""), 48).to_owned(),
            remaining: if duration > 0.0 { duration } else { 4.0 },
            ..Snack::default()
        });
        id
    }

    pub fn dismiss_snackbar(&mut self, id: i32) {
        for s in self.snacks().snacks.iter_mut() {
            if s.id == id { s.leaving = true; }
        }
    }

    pub fn snackbar_count(&self) -> i32 {
        self.enhancements.as_deref().and_then(|e| e.modules.try_get::<SnackState>("snacks")).map_or(0, |s| s.snacks.len() as i32)
    }

    /// Draws the snackbars (once per frame; end_frame() calls it). Returns
    /// the id whose action button was clicked this frame, or -1.
    pub fn render_snackbars(&mut self) -> i32 {
        if self.enhancements.is_none() { return -1; }
        let frame = self.frame_count;
        {
            let st = self.snacks();
            if st.frame == frame { return st.result; }
            st.frame = frame;
        }
        let r = self.draw_snackbars();
        self.snacks().result = r;
        r
    }

    fn draw_snackbars(&mut self) -> i32 {
        if self.snacks().snacks.is_empty() { return -1; }
        let dt = self.delta_time;
        let k = self.get_font_size() / 13.0;
        let mut ap = AnimParams { easing: Easing::CubicOut, animate_appear: true, ..AnimParams::default() };
        let mut i = 0;
        while i < self.snacks().snacks.len() {
            let (id, leaving) = {
                let s = &mut self.snacks().snacks[i];
                if !s.hovered { s.remaining -= dt; }
                if s.remaining <= 0.0 { s.leaving = true; }
                (s.id, s.leaving)
            };
            ap.duration = if leaving { 0.22 } else { 0.2 };
            let a = self.anim().anim_bool(snack_key(id, 1), !leaving, &ap);
            if leaving && a <= 0.0 {
                self.anim().reset(snack_key(id, 1));
                self.anim().reset(snack_key(id, 2));
                self.snacks().snacks.remove(i);
                continue;
            }
            i += 1;
        }
        let mut clicked = -1;
        let mut work_pos = Vec2::ZERO;
        let mut work_size = self.display_size;
        {
            let vp = self.get_main_viewport();
            if vp.work_size.x > 0.0 && vp.work_size.y > 0.0 {
                work_pos = vp.work_pos;
                work_size = vp.work_size;
            } else if vp.size.x > 0.0 && vp.size.y > 0.0 {
                work_pos = vp.pos;
                work_size = vp.size;
            }
        }
        let anchor = Vec2::new(work_pos.x + work_size.x * 0.5, work_pos.y + work_size.y - 16.0 * k);
        let mut y_offset = 0.0f32;
        let count = self.snacks().snacks.len();
        for i in (0..count).rev() {
            let s = self.snacks().snacks[i].clone();
            ap.duration = if s.leaving { 0.22 } else { 0.2 };
            let a = self.anim().anim_bool(snack_key(s.id, 1), !s.leaving, &ap);
            let sp = SpringParams { stiffness: 380.0, damping: 34.0, ..SpringParams::default() };
            let y = self.anim().spring_float(snack_key(s.id, 2), y_offset, &sp);
            let h = if s.height > 0.0 { s.height } else { self.get_frame_height_with_spacing() * 1.5 };
            y_offset += (h + 6.0 * k) * a;
            let rise = if self.anim().is_motion_reduced() { 0.0 } else { (1.0 - a) * 24.0 * k };
            self.set_next_window_pos_with(Vec2::new(anchor.x, anchor.y - y + rise), Cond::Always, Vec2::new(0.5, 1.0));
            self.set_next_window_bg_alpha(0.95);
            let alpha = self.style.alpha * a;
            self.push_style_var(StyleVar::Alpha, alpha);
            self.push_style_var(StyleVar::WindowRounding, 6.0 * k);
            self.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(14.0 * k, 9.0 * k));
            let name = cbuf(&format!("##notify_snack_{}", s.id), 40).to_owned();
            let f = WindowFlags::NO_DECORATION
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::ALWAYS_AUTO_RESIZE
                | WindowFlags::NO_FOCUS_ON_APPEARING
                | WindowFlags::NO_INPUTS
                | WindowFlags::NO_DOCKING
                | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
                | WindowFlags::NO_SCROLLBAR;
            let open = self.begin_with(&name, None, f);
            self.pop_style_var_with(2);
            if open {
                let height = self.get_window_size().y;
                let hovered = self.is_window_hovered();
                {
                    let e = &mut self.snacks().snacks[i];
                    e.height = height;
                    e.hovered = hovered;
                }
                self.align_text_to_frame_padding();
                self.text_unformatted(&s.text);
                if !s.action.is_empty() {
                    self.same_line_with(0.0, 16.0 * k);
                    self.push_id_int(s.id);
                    let c = self.scol(StyleColor::PlotHistogram, 1.0);
                    self.push_style_color(StyleColor::Text, c);
                    let leaving = self.snacks().snacks[i].leaving;
                    if self.small_button(&s.action) && !leaving {
                        clicked = s.id;
                        self.snacks().snacks[i].leaving = true;
                    }
                    self.pop_style_color();
                    self.pop_id();
                }
                let leaving = self.snacks().snacks[i].leaving;
                if !hovered && !leaving { self.anim().keep_animating(); } // the timer is running
            }
            self.end();
            self.pop_style_var();
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banners_and_snackbars() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        for i in 0..10 { ctx.banner_show_with(BannerType::Info, &format!("b{i}"), 1.0, true); }
        assert_eq!(ctx.banner_count(), 8, "the queue keeps the newest 8");
        let ids: Vec<i32> = (0..8).map(|i| ctx.snackbar_with(&format!("s{i}"), Some("Undo"), 0.5)).collect();
        assert_eq!(ctx.snackbar_count(), 6);
        ctx.dismiss_snackbar(ids[7]);
        let mut open = true;
        for _ in 0..3 {
            ctx.new_frame();
            ctx.begin("inline");
            assert!(ctx.banner_with(BannerType::Warning, "Heads up", "Something to know", Some(&mut open)));
            assert!(!ctx.banner_with_action("b", BannerType::Error, Some("Failed"), Some("Retry"), Some(&mut open)));
            ctx.end();
            let _ = ctx.banner_draw();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 0);
        for _ in 0..30 {
            ctx.new_frame();
            let _ = ctx.banner_draw();
            ctx.render();
        }
        assert_eq!(ctx.banner_count(), 0, "1 s banners expire");
        assert_eq!(ctx.snackbar_count(), 0, "0.5 s snackbars leave and fade out");
    }
}
