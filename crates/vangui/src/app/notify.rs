//! Notifications / toasts (port of `src/app/vg_notify.vg` and
//! `include/vangui/app/vg_notify.h`, the 1:1 port of 1.x vangui_notify).
//!
//! The state lives in the context, so every context has its own ring. The
//! ring is bounded (64 entries) and the texts are bounded (title 63 bytes,
//! message 255 bytes), so a flood of notifications cannot grow memory.
//! Notifications render automatically in `end_frame()`; calling
//! [`Context::render_notifications`] earlier in the frame (to control z-order)
//! is also fine — it runs at most once per frame.
//!
//! C++ → Rust: the printf-style `notify_*(fmt, ...)` take the formatted text;
//! the `va_list` variants have no Rust form.

use crate::anim::motion::{ease, AnimParams, Easing, SpringParams};
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, HoveredFlags, WindowFlags};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Id, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::widgets::common::cbuf;
use crate::widgets::loading::progress_bar_prim;
use crate::Cond;

/// Kind of a notification (`VgNotifyType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NotifyType {
    #[default]
    None,
    Info,
    Success,
    Warning,
    Error,
}

/// Screen corner the notifications stack from (`VgNotifyPos`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NotifyPos {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

/// Notification id (`VgNotifyID`); never 0 for a real one.
pub type NotifyId = i32;
/// `k_notify_id_invalid`.
pub const NOTIFY_ID_INVALID: NotifyId = 0;

/// The 2.0 toast types (`VgToastType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToastType {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// Fade / slide-in duration (ms).
const FADE_IN_MS: f32 = 180.0;
/// Fade-out duration (ms).
const FADE_OUT_MS: f32 = 260.0;
/// Default lifetime (ms).
const DEFAULT_MS: f32 = 3000.0;
const PADDING_X: f32 = 20.0;
const PADDING_Y: f32 = 20.0;
/// Gap between toasts (px).
const PADDING_BETWEEN: f32 = 6.0;
/// Left accent stripe width (px).
const BORDER_WIDTH: f32 = 4.0;
/// Peak window opacity.
const MAX_BG_ALPHA: f32 = 0.94;
const MIN_WIDTH: f32 = 260.0;
const MAX_WIDTH: f32 = 400.0;
const PROGRESS_HEIGHT: f32 = 4.0;
/// Slide-in distance (px).
const SLIDE: f32 = 28.0;
/// Absolute ceiling on the ring size.
const HARD_MAX: i32 = 64;
const DEFAULT_MAX: i32 = 8;

#[derive(Clone, Debug, Default)]
struct Notification {
    id: NotifyId,
    kind: NotifyType,
    title: String,
    msg: String,
    /// Time shown so far (paused while hovered).
    elapsed_ms: f32,
    duration_ms: f32,
    /// < 0 = hidden, 0..1 = progress bar.
    progress: f32,
    /// Window height last frame (0 = not measured yet).
    height: f32,
    /// dismiss_notification() or the close button.
    dismissed: bool,
    /// Mouse over the toast last frame.
    hovered: bool,
}

impl Notification {
    fn leaving(&self) -> bool { self.dismissed || self.elapsed_ms >= self.duration_ms }
}

/// Per-context notification ring (`VgToastState`).
#[derive(Clone, Debug)]
pub(crate) struct ToastState {
    ring: Vec<Notification>,
    max_count: i32,
    /// Starts at 1; 0 = invalid.
    next_id: NotifyId,
    pos: NotifyPos,
    rendered_frame: u64,
}

impl Default for ToastState {
    fn default() -> Self { ToastState { ring: Vec::new(), max_count: DEFAULT_MAX, next_id: 1, pos: NotifyPos::BottomRight, rendered_frame: u64::MAX } }
}

impl ToastState {
    fn insert(&mut self, n: Notification) -> NotifyId {
        let mut live = self.ring.iter().filter(|r| !r.leaving()).count() as i32;
        // Over the limit: start the oldest live ones fading out.
        for r in self.ring.iter_mut() {
            if live < self.max_count { break; }
            if !r.leaving() {
                r.dismissed = true;
                live -= 1;
            }
        }
        if self.ring.len() as i32 == HARD_MAX { self.ring.remove(0); }
        let id = n.id;
        self.ring.push(n);
        id
    }
    fn find(&mut self, id: NotifyId) -> Option<&mut Notification> {
        if id == NOTIFY_ID_INVALID { return None; }
        self.ring.iter_mut().find(|n| n.id == id)
    }
    fn make(&mut self, kind: NotifyType, duration_ms: f32) -> Notification {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if self.next_id == NOTIFY_ID_INVALID || self.next_id < 0 { self.next_id = 1; } // skip 0, survive wrap
        Notification { id, kind, duration_ms: if duration_ms > 0.0 { duration_ms } else { DEFAULT_MS }, progress: -1.0, ..Notification::default() }
    }
}

fn anim_key(id: NotifyId, salt: u32) -> Id { Id(0x4E4F_5400_0000_0000u64 ^ ((salt as u64) << 32) ^ ((id as u32 as u64).wrapping_mul(2_654_435_761))) }

fn is_bottom(pos: NotifyPos) -> bool { matches!(pos, NotifyPos::BottomRight | NotifyPos::BottomLeft) }
fn is_left(pos: NotifyPos) -> bool { matches!(pos, NotifyPos::BottomLeft | NotifyPos::TopLeft) }

fn anchor_for_pos(pos: NotifyPos, work_pos: Vec2, work_size: Vec2, k: f32) -> (Vec2, Vec2) {
    let (wx, wy, ww, wh) = (work_pos.x, work_pos.y, work_size.x, work_size.y);
    let (px, py) = (PADDING_X * k, PADDING_Y * k);
    match pos {
        NotifyPos::TopLeft => (Vec2::new(wx + px, wy + py), Vec2::new(0.0, 0.0)),
        NotifyPos::TopRight => (Vec2::new(wx + ww - px, wy + py), Vec2::new(1.0, 0.0)),
        NotifyPos::BottomLeft => (Vec2::new(wx + px, wy + wh - py), Vec2::new(0.0, 1.0)),
        NotifyPos::BottomRight => (Vec2::new(wx + ww - px, wy + wh - py), Vec2::new(1.0, 1.0)),
    }
}

fn toast_to_notify(t: ToastType) -> NotifyType {
    match t {
        ToastType::Success => NotifyType::Success,
        ToastType::Warning => NotifyType::Warning,
        ToastType::Error => NotifyType::Error,
        ToastType::Info => NotifyType::Info,
    }
}

const WINDOW_FLAGS: WindowFlags = WindowFlags(
    WindowFlags::NO_DECORATION.0
        | WindowFlags::NO_MOVE.0
        | WindowFlags::NO_SAVED_SETTINGS.0
        | WindowFlags::NO_FOCUS_ON_APPEARING.0
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS.0
        | WindowFlags::NO_INPUTS.0
        | WindowFlags::NO_DOCKING.0
        | WindowFlags::ALWAYS_AUTO_RESIZE.0
        | WindowFlags::NO_SCROLLBAR.0,
);

impl Context {
    fn toasts(&mut self) -> &mut ToastState { self.enh().modules.get::<ToastState>("toasts") }
    fn toasts_if_any(&self) -> Option<&ToastState> { self.enhancements.as_deref()?.modules.try_get::<ToastState>("toasts") }
    fn toasts_mut_if_any(&mut self) -> Option<&mut ToastState> {
        self.toasts_if_any()?;
        Some(self.toasts())
    }

    fn notify_type_color(&self, kind: NotifyType, alpha: f32) -> Color {
        let alpha = alpha.clamp(0.0, 1.0);
        let a = (alpha * 255.0 + 0.5) as u8;
        match kind {
            NotifyType::Info => Color::rgba(66, 133, 244, a),
            NotifyType::Success => Color::rgba(52, 168, 83, a),
            NotifyType::Warning => Color::rgba(251, 188, 4, a),
            NotifyType::Error => Color::rgba(234, 67, 53, a),
            NotifyType::None => Color(self.get_color_u32_with(StyleColor::TextDisabled, alpha)),
        }
    }

    pub fn set_notifications_pos(&mut self, pos: NotifyPos) { self.toasts().pos = pos; }
    pub fn get_notifications_pos(&self) -> NotifyPos { self.toasts_if_any().map_or(NotifyPos::BottomRight, |s| s.pos) }
    /// Clamped to 1..64.
    pub fn set_notifications_max_count(&mut self, max_count: i32) { self.toasts().max_count = max_count.clamp(1, HARD_MAX); }
    pub fn get_notifications_max_count(&self) -> i32 { self.toasts_if_any().map_or(DEFAULT_MAX, |s| s.max_count) }

    pub fn clear_notifications(&mut self) {
        let Some(st) = self.toasts_mut_if_any() else { return };
        let ids: Vec<NotifyId> = st.ring.iter().map(|n| n.id).collect();
        st.ring.clear();
        for id in ids {
            self.anim().reset(anim_key(id, 1));
            self.anim().reset(anim_key(id, 2));
        }
    }

    /// Entries still on screen (including those fading out).
    pub fn get_notification_count(&self) -> i32 { self.toasts_if_any().map_or(0, |s| s.ring.len() as i32) }

    pub fn dismiss_notification(&mut self, id: NotifyId) {
        if let Some(n) = self.toasts_mut_if_any().and_then(|s| s.find(id)) { n.dismissed = true; }
    }

    /// progress < 0 hides the bar; 0..1 shows it.
    pub fn set_notification_progress(&mut self, id: NotifyId, progress: f32) {
        if let Some(n) = self.toasts_mut_if_any().and_then(|s| s.find(id)) { n.progress = progress; }
    }

    pub fn is_notification_active(&self, id: NotifyId) -> bool {
        self.toasts_if_any().and_then(|s| s.ring.iter().find(|n| id != NOTIFY_ID_INVALID && n.id == id)).is_some_and(|n| !n.leaving())
    }

    /// duration_ms <= 0 uses the default (3000 ms). Returns the new id (never 0).
    pub fn insert_notification(&mut self, kind: NotifyType, duration_ms: f32, message: &str) -> NotifyId {
        let st = self.toasts();
        let mut n = st.make(kind, duration_ms);
        n.msg = cbuf(message, 256).to_owned();
        st.insert(n)
    }

    /// A toast with a title line above the message (2.0 extension).
    pub fn insert_notification_titled(&mut self, kind: NotifyType, duration_ms: f32, title: Option<&str>, message: Option<&str>) -> NotifyId {
        let st = self.toasts();
        let mut n = st.make(kind, duration_ms);
        n.title = cbuf(title.unwrap_or(""), 64).to_owned();
        n.msg = cbuf(message.unwrap_or(""), 256).to_owned();
        st.insert(n)
    }

    pub fn notify_info(&mut self, message: &str) -> NotifyId { self.insert_notification(NotifyType::Info, DEFAULT_MS, message) }
    pub fn notify_success(&mut self, message: &str) -> NotifyId { self.insert_notification(NotifyType::Success, DEFAULT_MS, message) }
    pub fn notify_warning(&mut self, message: &str) -> NotifyId { self.insert_notification(NotifyType::Warning, DEFAULT_MS, message) }
    pub fn notify_error(&mut self, message: &str) -> NotifyId { self.insert_notification(NotifyType::Error, DEFAULT_MS, message) }
    pub fn notify_info_for(&mut self, ms: f32, message: &str) -> NotifyId { self.insert_notification(NotifyType::Info, ms, message) }
    pub fn notify_success_for(&mut self, ms: f32, message: &str) -> NotifyId { self.insert_notification(NotifyType::Success, ms, message) }
    pub fn notify_warning_for(&mut self, ms: f32, message: &str) -> NotifyId { self.insert_notification(NotifyType::Warning, ms, message) }
    pub fn notify_error_for(&mut self, ms: f32, message: &str) -> NotifyId { self.insert_notification(NotifyType::Error, ms, message) }

    /// A toast with an optional bold title line (duration in seconds).
    ///
    /// Uses `dur = 3.0`; [`toast_with`](Self::toast_with) takes every argument.
    pub fn toast(&mut self, kind: ToastType, title: Option<&str>, msg: Option<&str>) { self.toast_with(kind, title, msg, 3.0) }
    /// [`toast`](Self::toast) with every argument.
    ///
    /// A toast with an optional bold title line (duration in seconds).
    pub fn toast_with(&mut self, kind: ToastType, title: Option<&str>, msg: Option<&str>, dur: f32) {
        let _ = self.insert_notification_titled(toast_to_notify(kind), dur * 1000.0, title, msg);
    }
    /// Info toast (C++ default 3 s).
    ///
    /// Uses `dur = 3.0`; [`toast_info_with`](Self::toast_info_with) takes every argument.
    pub fn toast_info(&mut self, msg: &str) { self.toast_info_with(msg, 3.0) }
    /// [`toast_info`](Self::toast_info) with every argument.
    ///
    /// Info toast (C++ default 3 s).
    pub fn toast_info_with(&mut self, msg: &str, dur: f32) { self.toast_with(ToastType::Info, None, Some(msg), dur); }
    /// Success toast (C++ default 3 s).
    ///
    /// Uses `dur = 3.0`; [`toast_success_with`](Self::toast_success_with) takes every argument.
    pub fn toast_success(&mut self, msg: &str) { self.toast_success_with(msg, 3.0) }
    /// [`toast_success`](Self::toast_success) with every argument.
    ///
    /// Success toast (C++ default 3 s).
    pub fn toast_success_with(&mut self, msg: &str, dur: f32) { self.toast_with(ToastType::Success, None, Some(msg), dur); }
    /// Warning toast (C++ default 5 s).
    ///
    /// Uses `dur = 5.0`; [`toast_warning_with`](Self::toast_warning_with) takes every argument.
    pub fn toast_warning(&mut self, msg: &str) { self.toast_warning_with(msg, 5.0) }
    /// [`toast_warning`](Self::toast_warning) with every argument.
    ///
    /// Warning toast (C++ default 5 s).
    pub fn toast_warning_with(&mut self, msg: &str, dur: f32) { self.toast_with(ToastType::Warning, None, Some(msg), dur); }
    /// Error toast (C++ default 5 s).
    ///
    /// Uses `dur = 5.0`; [`toast_error_with`](Self::toast_error_with) takes every argument.
    pub fn toast_error(&mut self, msg: &str) { self.toast_error_with(msg, 5.0) }
    /// [`toast_error`](Self::toast_error) with every argument.
    ///
    /// Error toast (C++ default 5 s).
    pub fn toast_error_with(&mut self, msg: &str, dur: f32) { self.toast_with(ToastType::Error, None, Some(msg), dur); }
    /// = render_notifications().
    pub fn render_toasts(&mut self) { self.render_notifications(); }
    /// = clear_notifications().
    pub fn clear_toasts(&mut self) { self.clear_notifications(); }

    fn draw_type_glyph(&mut self, t: DrawTarget, kind: NotifyType, p: Vec2, s: f32, col: Color) {
        let th = if s * 0.12 > 1.2 { s * 0.12 } else { 1.2 };
        let c = Vec2::new(p.x + s * 0.5, p.y + s * 0.5);
        let r = s * 0.44;
        let dl = self.dl(t);
        match kind {
            NotifyType::Info => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.add_line_with(Vec2::new(c.x, c.y - r * 0.05), Vec2::new(c.x, c.y + r * 0.5), col, th);
                dl.add_circle_filled(Vec2::new(c.x, c.y - r * 0.42), th * 0.7, col);
            }
            NotifyType::Success => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.path_line_to(Vec2::new(c.x - r * 0.45, c.y + r * 0.02));
                dl.path_line_to(Vec2::new(c.x - r * 0.12, c.y + r * 0.35));
                dl.path_line_to(Vec2::new(c.x + r * 0.48, c.y - r * 0.32));
                dl.path_stroke_with(col, false, th);
            }
            NotifyType::Warning => {
                dl.add_triangle_with(Vec2::new(c.x, c.y - r), Vec2::new(c.x + r * 1.05, c.y + r * 0.85), Vec2::new(c.x - r * 1.05, c.y + r * 0.85), col, th);
                dl.add_line_with(Vec2::new(c.x, c.y - r * 0.35), Vec2::new(c.x, c.y + r * 0.25), col, th);
                dl.add_circle_filled(Vec2::new(c.x, c.y + r * 0.55), th * 0.7, col);
            }
            NotifyType::Error => {
                dl.add_circle_with(c, r, col, 0, th);
                dl.add_line_with(Vec2::new(c.x - r * 0.38, c.y - r * 0.38), Vec2::new(c.x + r * 0.38, c.y + r * 0.38), col, th);
                dl.add_line_with(Vec2::new(c.x + r * 0.38, c.y - r * 0.38), Vec2::new(c.x - r * 0.38, c.y + r * 0.38), col, th);
            }
            NotifyType::None => {}
        }
    }

    /// Submits the notification windows (once per frame; end_frame() calls it).
    pub fn render_notifications(&mut self) {
        let frame = self.frame_count;
        {
            let Some(st) = self.toasts_mut_if_any() else { return };
            if st.rendered_frame == frame { return; }
            st.rendered_frame = frame;
            if st.ring.is_empty() { return; }
        }
        let dt_ms = self.delta_time * 1000.0;
        let k = self.get_font_size() / 13.0; // pixel constants follow the font (DPI)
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
        let pos = self.toasts().pos;
        let (base_anchor, pivot) = anchor_for_pos(pos, work_pos, work_size, k);
        let bottom = is_bottom(pos);
        let side = if is_left(pos) { -1.0 } else { 1.0 };

        // Advance timers and drop entries whose fade-out has finished.
        let mut i = 0;
        while i < self.toasts().ring.len() {
            let (id, leaving) = {
                let n = &mut self.toasts().ring[i];
                if !n.hovered || n.dismissed { n.elapsed_ms += dt_ms; }
                (n.id, n.leaving())
            };
            let ap = AnimParams {
                easing: Easing::CubicOut,
                duration: (if leaving { FADE_OUT_MS } else { FADE_IN_MS }) / 1000.0,
                animate_appear: true,
                ..AnimParams::default()
            };
            let fade = self.anim().anim_bool(anim_key(id, 1), !leaving, &ap);
            if leaving && fade <= 0.0 {
                self.anim().reset(anim_key(id, 1));
                self.anim().reset(anim_key(id, 2));
                self.toasts().ring.remove(i);
                continue;
            }
            i += 1;
        }

        // Newest first, stacked away from the anchor corner.
        let mut y_offset = 0.0f32;
        let count = self.toasts().ring.len();
        for i in (0..count).rev() {
            let n = self.toasts().ring[i].clone();
            let ap = AnimParams { duration: (if n.leaving() { FADE_OUT_MS } else { FADE_IN_MS }) / 1000.0, animate_appear: true, ..AnimParams::default() };
            let fade = self.anim().anim_bool(anim_key(n.id, 1), !n.leaving(), &ap);
            let sp = SpringParams { stiffness: 380.0, damping: 34.0, ..SpringParams::default() };
            let y = self.anim().spring_float(anim_key(n.id, 2), y_offset, &sp);
            let h = if n.height > 0.0 { n.height } else { self.get_text_line_height_with_spacing() * 2.0 };
            y_offset += (h + PADDING_BETWEEN * k) * ease(Easing::QuadOut, fade);
            let slide = if self.anim().is_motion_reduced() { 0.0 } else { (1.0 - fade) * SLIDE * k * side };
            let mut anchor = base_anchor;
            anchor.x += slide;
            anchor.y += if bottom { -y } else { y };

            self.set_next_window_pos_with(anchor, Cond::Always, pivot);
            self.set_next_window_bg_alpha(MAX_BG_ALPHA); // the style alpha below fades it
            self.set_next_window_size_constraints(Vec2::new(MIN_WIDTH * k, 0.0), Vec2::new(MAX_WIDTH * k, f32::MAX));
            let alpha = self.style.alpha * fade;
            self.push_style_var(StyleVar::Alpha, alpha); // popped after end()
            self.push_style_var(StyleVar::WindowRounding, 6.0 * k);
            self.push_style_var(StyleVar::WindowBorderSize, 1.0);
            let glyph = self.get_font_size() * 1.25;
            self.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new((BORDER_WIDTH + 10.0) * k + glyph + 8.0 * k, 9.0 * k));

            let wid = cbuf(&format!("##notify_{}", n.id), 32).to_owned();
            let visible = self.begin_with(&wid, None, WINDOW_FLAGS);
            self.pop_style_var_with(3);
            if visible {
                if let Some(w) = self.current_window {
                    let t = DrawTarget::Window(w);
                    let wp = self.get_window_pos();
                    let ws = self.get_window_size();
                    let acc_col = self.notify_type_color(n.kind, fade);
                    let rounding = 6.0 * k;
                    let hovered = self.is_window_hovered_with(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM);
                    {
                        let e = &mut self.toasts().ring[i];
                        e.height = ws.y;
                        e.hovered = hovered;
                    }
                    self.dl(t).add_rect_filled_with(wp, Vec2::new(wp.x + BORDER_WIDTH * k, wp.y + ws.y), acc_col, rounding, DrawFlags::ROUND_CORNERS_LEFT);
                    self.draw_type_glyph(t, n.kind, Vec2::new(wp.x + (BORDER_WIDTH + 9.0) * k, wp.y + 8.0 * k), glyph, acc_col);

                    // Close button (top-right).
                    let btn_sz = 14.0 * k;
                    let btn_pad = 5.0 * k;
                    let btn_min = Vec2::new(wp.x + ws.x - btn_sz - btn_pad, wp.y + btn_pad);
                    let btn_max = Vec2::new(btn_min.x + btn_sz, btn_min.y + btn_sz);
                    let back = self.get_cursor_screen_pos();
                    self.set_cursor_screen_pos(btn_min);
                    self.push_id_int(n.id);
                    let _ = self.invisible_button("##close", Vec2::new(btn_sz, btn_sz), ButtonFlags::NONE);
                    let btn_hovered = self.is_item_hovered();
                    if self.is_item_clicked() { self.toasts().ring[i].dismissed = true; }
                    self.pop_id();
                    self.set_cursor_screen_pos(back);
                    if btn_hovered {
                        let c = Color(self.get_color_u32(StyleColor::ButtonHovered));
                        self.dl(t).add_rect_filled_with(btn_min, btn_max, c, 3.0 * k, DrawFlags::NONE);
                    }
                    let pad = 3.5 * k;
                    let x_col = Color(self.get_color_u32(if btn_hovered { StyleColor::Text } else { StyleColor::TextDisabled }));
                    self.dl(t).add_line_with(Vec2::new(btn_min.x + pad, btn_min.y + pad), Vec2::new(btn_max.x - pad, btn_max.y - pad), x_col, 1.5 * k);
                    self.dl(t).add_line_with(Vec2::new(btn_max.x - pad, btn_min.y + pad), Vec2::new(btn_min.x + pad, btn_max.y - pad), x_col, 1.5 * k);

                    // Message, wrapped short of the close button.
                    let text_max_x = wp.x + ws.x - btn_sz - btn_pad * 2.0 - 4.0 * k;
                    self.push_text_wrap_pos_with(text_max_x - wp.x);
                    if !n.title.is_empty() { self.text_unformatted(&n.title); }
                    if !n.msg.is_empty() {
                        if !n.title.is_empty() {
                            let c = Color(self.get_color_u32(StyleColor::TextDisabled));
                            self.push_style_color(StyleColor::Text, c);
                        }
                        self.text_unformatted(&n.msg);
                        if !n.title.is_empty() { self.pop_style_color(); }
                    }
                    self.pop_text_wrap_pos();

                    // Optional progress bar.
                    if n.progress >= 0.0 {
                        let progress = if n.progress < 1.0 { n.progress } else { 1.0 };
                        self.spacing();
                        let cursor = self.get_cursor_screen_pos();
                        let bar_w = self.get_content_region_avail().x;
                        let track = Color(self.get_color_u32(StyleColor::FrameBg));
                        progress_bar_prim(self.dl(t), cursor, Vec2::new(cursor.x + bar_w, cursor.y + PROGRESS_HEIGHT * k), progress, track, acc_col, 2.0 * k);
                        self.dummy(Vec2::new(bar_w, PROGRESS_HEIGHT * k));
                    }

                    // Remaining-time line along the bottom edge.
                    let (dismissed, elapsed, duration, hov) = {
                        let e = &self.toasts().ring[i];
                        (e.dismissed, e.elapsed_ms, e.duration_ms, e.hovered)
                    };
                    if !dismissed && duration > 0.0 {
                        let left = (1.0 - elapsed / duration).clamp(0.0, 1.0);
                        let lx0 = wp.x + BORDER_WIDTH * k + rounding * 0.5;
                        let lx1 = wp.x + ws.x - rounding;
                        let c = self.notify_type_color(n.kind, fade * if hov { 0.8 } else { 0.45 });
                        self.dl(t).add_line_with(Vec2::new(lx0, wp.y + ws.y - 1.5 * k), Vec2::new(lx0 + (lx1 - lx0) * left, wp.y + ws.y - 1.5 * k), c, 2.0 * k);
                        if !hov { self.anim().keep_animating(); }
                    }
                }
            }
            self.end();
            self.pop_style_var();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_show_expire_and_cap() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let a = ctx.notify_info("Saved");
        let b = ctx.notify_error_for(10_000.0, "Disk full");
        assert!(a != NOTIFY_ID_INVALID && b == a + 1);
        ctx.toast(ToastType::Warning, Some("Title"), Some("body"));
        ctx.set_notification_progress(b, 0.5);
        assert_eq!(ctx.get_notification_count(), 3);
        for _ in 0..3 {
            ctx.new_frame();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 0, "toasts draw at end_frame");
        assert!(ctx.is_notification_active(a));
        ctx.dismiss_notification(a);
        assert!(!ctx.is_notification_active(a));
        // 3 s lifetime + fade-out: gone after enough frames; the 10 s one stays.
        for _ in 0..40 {
            ctx.new_frame();
            ctx.render();
        }
        assert!(!ctx.is_notification_active(a));
        assert!(ctx.is_notification_active(b));
        // A full ring drops the oldest.
        ctx.set_notifications_max_count(1000);
        assert_eq!(ctx.get_notifications_max_count(), 64);
        for i in 0..70 { ctx.notify_success(&format!("n{i}")); }
        assert_eq!(ctx.get_notification_count(), 64);
        ctx.clear_notifications();
        assert_eq!(ctx.get_notification_count(), 0);
        ctx.set_notifications_pos(NotifyPos::TopLeft);
        assert_eq!(ctx.get_notifications_pos(), NotifyPos::TopLeft);
    }
}
