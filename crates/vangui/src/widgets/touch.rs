//! Touch gestures: pull to refresh, swipe rows, long press, a pannable /
//! zoomable canvas and platform pinch events (port of `src/widgets/vg_touch.vg`
//! and `include/vangui/widgets/vg_touch.h`). Per-id state lives in the parity
//! state's extras.

use crate::core::context::{Context, DrawTarget};
use crate::core::enhance::SwipeScope;
use crate::core::flags::{ButtonFlags, HoveredFlags};
use crate::core::input_types::MouseButton;
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::effects::COLOR_AUTO;
use crate::widgets::common::clampf_std;

/// Pixels before a press becomes a drag.
const TC_DRAG_SLOP: f32 = 8.0;

/// What a swipe reveals (`VgSwipeAction`): `leading` sits on the left (swipe
/// right), `trailing` on the right (swipe left).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwipeAction<'a> {
    /// None = no action on that side.
    pub label: Option<&'a str>,
    /// [`COLOR_AUTO`]: green leading, red trailing.
    pub color: Color,
}

impl Default for SwipeAction<'_> {
    fn default() -> Self { SwipeAction { label: None, color: COLOR_AUTO } }
}

impl<'a> SwipeAction<'a> {
    pub fn new(label: &'a str) -> SwipeAction<'a> { SwipeAction { label: Some(label), color: COLOR_AUTO } }
}

/// Which side of a swipe row fired (`VgSwipe`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Swipe {
    #[default]
    None,
    Leading,
    Trailing,
}

/// A pannable, zoomable view (`VgCanvasView`). `offset` and `zoom` are kept
/// by the caller between frames; `origin` is set by begin_canvas().
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    /// Canvas point shown at the canvas' top-left corner.
    pub offset: Vec2,
    pub zoom: f32,
    pub origin: Vec2,
}

impl Default for CanvasView {
    fn default() -> Self { CanvasView { offset: Vec2::ZERO, zoom: 1.0, origin: Vec2::ZERO } }
}

impl CanvasView {
    pub fn to_screen(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.origin.x + (p.x - self.offset.x) * self.zoom, self.origin.y + (p.y - self.offset.y) * self.zoom)
    }
    pub fn to_canvas(&self, s: Vec2) -> Vec2 {
        let z = if self.zoom != 0.0 { self.zoom } else { 1.0 };
        Vec2::new(self.offset.x + (s.x - self.origin.x) / z, self.offset.y + (s.y - self.origin.y) / z)
    }
}

impl Context {
    /// Frame delta clamped to (0, 0.1], 0 when unusable.
    fn tc_dt(&self) -> f32 {
        let dt = self.delta_time;
        if dt.is_finite() && dt > 0.0 { minf(dt, 0.1) } else { 0.0 }
    }

    /// Call first inside a scrollable window or child. Pulled down past the
    /// top by `threshold` pixels (0 = 4 lines) and released, it returns true
    /// once and sets `refreshing`; while `refreshing` stays true a spinner row shows.
    ///
    /// Uses `threshold = 0.0`; [`pull_to_refresh_with`](Self::pull_to_refresh_with) takes every argument.
    pub fn pull_to_refresh(&mut self, id: &str, refreshing: &mut bool) -> bool { self.pull_to_refresh_with(id, refreshing, 0.0) }
    /// [`pull_to_refresh`](Self::pull_to_refresh) with every argument.
    ///
    /// Call first inside a scrollable window or child. Pulled down past the
    /// top by `threshold` pixels (0 = 4 lines) and released, it returns true
    /// once and sets `refreshing`; while `refreshing` stays true a spinner row shows.
    pub fn pull_to_refresh_with(&mut self, id: &str, refreshing: &mut bool, threshold: f32) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let key = self.get_id(id).0;
        let frame = self.frame_count;
        let mut s = self.enh().parity.extra(key, frame).clone();
        let mut threshold = threshold;
        if threshold.is_nan() || threshold <= 0.0 || !threshold.is_finite() { threshold = self.get_text_line_height_with_spacing() * 4.0; }
        let row_h = self.get_text_line_height_with_spacing() * 1.6;
        let mut fired = false;

        // f1 = current pull distance, b2 = a pull is in progress.
        let at_top = self.get_scroll_y() <= 0.0;
        let down = self.is_mouse_down(MouseButton::Left);
        if !*refreshing {
            if !s.b2 && down && at_top && self.is_window_hovered() && self.is_mouse_dragging_with(MouseButton::Left, TC_DRAG_SLOP) {
                let d = self.get_mouse_drag_delta();
                if d.y > 0.0 && d.y.abs() > d.x.abs() { s.b2 = true; }
            }
            if s.b2 && down {
                s.f1 = clampf_std(self.get_mouse_drag_delta().y * 0.5, 0.0, threshold * 1.5); // rubber band
            } else if s.b2 {
                if s.f1 >= threshold {
                    *refreshing = true;
                    fired = true;
                }
                s.b2 = false;
            }
        } else {
            s.b2 = false;
        }
        if !s.b2 { s.f1 = maxf(0.0, s.f1 - s.f1 * minf(1.0, self.tc_dt() * 14.0) - 0.5); } // settle back

        let shown = if *refreshing { row_h } else { s.f1 };
        if shown > 0.5 {
            let p = self.get_cursor_screen_pos();
            let width = maxf(self.get_content_region_avail().x, 1.0);
            let c = Vec2::new(p.x + width * 0.5, p.y + shown * 0.5);
            let r = minf(row_h * 0.3, shown * 0.45);
            let t = DrawTarget::Window(w);
            if *refreshing {
                let a = self.time as f32 * 6.0;
                let col = self.style_color(StyleColor::CheckMark, 1.0);
                let dl = self.dl(t);
                dl.path_clear();
                dl.path_arc_to_with(c, r, a, a + 4.2, 24);
                dl.path_stroke_with(col, false, 2.0);
            } else if r > 1.0 {
                let frac = clampf_std(s.f1 / threshold, 0.0, 1.0);
                let col = self.style_color(if frac >= 1.0 { StyleColor::CheckMark } else { StyleColor::TextDisabled }, 1.0);
                let dl = self.dl(t);
                dl.path_clear();
                #[allow(clippy::approx_constant)] // the C++ literals: not FRAC_PI_2 / TAU's bits
                let (a0, turn) = (-1.5708f32, 6.2832f32);
                dl.path_arc_to_with(c, r, a0, a0 + turn * frac, 24);
                dl.path_stroke_with(col, false, 2.0);
            }
            self.dummy(Vec2::new(width, shown));
        }
        *self.enh().parity.extra(key, frame) = s;
        fired
    }

    /// A row that can be swiped. Draw its contents between this and
    /// [`end_swipe_row`](Self::end_swipe_row); they slide with the pointer and
    /// the action colour shows behind them.
    ///
    /// Uses `leading = SwipeAction::default()`, `trailing = SwipeAction::default()`; [`begin_swipe_row_with`](Self::begin_swipe_row_with) takes every argument.
    pub fn begin_swipe_row(&mut self, id: &str) { self.begin_swipe_row_with(id, SwipeAction::default(), SwipeAction::default()) }
    /// [`begin_swipe_row`](Self::begin_swipe_row) with every argument.
    ///
    /// A row that can be swiped. Draw its contents between this and
    /// [`end_swipe_row`](Self::end_swipe_row); they slide with the pointer and
    /// the action colour shows behind them.
    pub fn begin_swipe_row_with(&mut self, id: &str, leading: SwipeAction<'_>, trailing: SwipeAction<'_>) {
        self.push_id(id);
        let mut sc = SwipeScope {
            key: self.get_id("##swipe").0,
            has_lead: leading.label.is_some(),
            has_trail: trailing.label.is_some(),
            lead_col: if leading.color == COLOR_AUTO { Color::rgba(48, 164, 108, 255) } else { leading.color }.0,
            trail_col: if trailing.color == COLOR_AUTO { Color::rgba(229, 72, 77, 255) } else { trailing.color }.0,
            ..SwipeScope::default()
        };
        if let Some(w) = self.current_window_for_items() {
            let frame = self.frame_count;
            let s = self.enh().parity.extra(sc.key, frame).clone();
            sc.origin = self.get_cursor_screen_pos();
            sc.width = maxf(self.get_content_region_avail().x, 1.0);
            // f1 = slide offset, height = the row's height last frame.
            if s.f1.abs() > 0.5 && s.height > 0.0 {
                let t = DrawTarget::Window(w);
                let lead = s.f1 > 0.0;
                let a = sc.origin;
                let b = Vec2::new(sc.origin.x + sc.width, sc.origin.y + s.height);
                self.dl(t).push_clip_rect(Rect::new(a, b));
                self.dl(t).add_rect_filled(a, b, Color(if lead { sc.lead_col } else { sc.trail_col }));
                if let Some(label) = if lead { leading.label } else { trailing.label } {
                    let ts = self.calc_text_size_with(label, false, -1.0);
                    let tx = if lead { a.x + 12.0 } else { b.x - 12.0 - ts.x };
                    self.dl_text(t, Vec2::new(tx, a.y + (s.height - ts.y) * 0.5), Color::rgba(255, 255, 255, 255), label.as_bytes(), 0.0);
                }
                self.dl(t).pop_clip_rect();
                // The contents sit on an opaque strip that slides with them.
                let bg = self.style_color(StyleColor::WindowBg, 1.0);
                self.dl(t).add_rect_filled(Vec2::new(a.x + s.f1, a.y), Vec2::new(b.x + s.f1, b.y), bg);
            }
            self.set_cursor_screen_pos(Vec2::new(sc.origin.x + s.f1, sc.origin.y));
        }
        self.enh().parity.swipe_stack.push(sc);
        self.begin_group();
    }

    /// Ends a swipe row: past 40% of the width on release it returns which
    /// side fired (the row springs back either way).
    pub fn end_swipe_row(&mut self) -> Swipe {
        let Some(sc) = self.enh().parity.swipe_stack.pop() else { return Swipe::None };
        self.end_group();
        let mut result = Swipe::None;
        if self.current_window_for_items().is_some() && sc.width > 0.0 {
            let frame = self.frame_count;
            let mut s = self.enh().parity.extra(sc.key, frame).clone();
            s.height = maxf(self.get_item_rect_max().y - self.get_item_rect_min().y, 1.0);
            let a = sc.origin;
            let b = Vec2::new(sc.origin.x + sc.width, sc.origin.y + s.height);
            let down = self.is_mouse_down(MouseButton::Left);
            // b2 = this row is being dragged; vec = where the press started.
            if !s.b2 && self.is_mouse_clicked(MouseButton::Left) && self.is_mouse_hovering_rect(a, b, true)
                && self.is_window_hovered_with(HoveredFlags::CHILD_WINDOWS)
            {
                s.vec = self.get_mouse_pos();
                s.b3 = true; // armed: a press that began on this row
            }
            if !down && !s.b2 { s.b3 = false; }
            if s.b3 && !s.b2 && down {
                let m = self.get_mouse_pos();
                let d = Vec2::new(m.x - s.vec.x, m.y - s.vec.y);
                if d.x.abs() > TC_DRAG_SLOP && d.x.abs() > d.y.abs() * 1.5 && ((d.x > 0.0 && sc.has_lead) || (d.x < 0.0 && sc.has_trail)) {
                    s.b2 = true;
                    self.clear_active_id(); // the sideways drag takes over the press
                }
            }
            if s.b2 && down {
                let mut off = self.get_mouse_pos().x - s.vec.x;
                if off > 0.0 && !sc.has_lead { off = 0.0; }
                if off < 0.0 && !sc.has_trail { off = 0.0; }
                s.f1 = clampf_std(off, -sc.width, sc.width);
            } else {
                if s.b2 {
                    // released
                    if s.f1 > sc.width * 0.4 {
                        result = Swipe::Leading;
                    } else if s.f1 < -sc.width * 0.4 {
                        result = Swipe::Trailing;
                    }
                    s.b2 = false;
                    s.b3 = false;
                }
                s.f1 -= s.f1 * minf(1.0, self.tc_dt() * 16.0); // spring back
                if s.f1.abs() < 0.5 { s.f1 = 0.0; }
            }
            *self.enh().parity.extra(sc.key, frame) = s.clone();
            // The row always takes the full width in the layout, wherever it slid to.
            self.set_cursor_screen_pos(Vec2::new(sc.origin.x, sc.origin.y + s.height));
            self.dummy(Vec2::new(sc.width, 0.0));
        }
        self.pop_id();
        result
    }

    /// The last item has been held for `seconds` (<= 0 = 0.5) without moving:
    /// true once, and its press is cancelled so letting go does not also click it.
    ///
    /// Uses `seconds = 0.5`; [`is_item_long_pressed_with`](Self::is_item_long_pressed_with) takes every argument.
    pub fn is_item_long_pressed(&mut self) -> bool { self.is_item_long_pressed_with(0.5) }
    /// [`is_item_long_pressed`](Self::is_item_long_pressed) with every argument.
    ///
    /// The last item has been held for `seconds` (<= 0 = 0.5) without moving:
    /// true once, and its press is cancelled so letting go does not also click it.
    pub fn is_item_long_pressed_with(&mut self, seconds: f32) -> bool {
        let item = self.item_state.last_item_id;
        if item == Id::NONE { return false; }
        let seconds = if seconds.is_nan() || seconds <= 0.0 || !seconds.is_finite() { 0.5 } else { seconds };
        let key = item.0 ^ 0x9E37_79B9_7F4A_7C15;
        // Only track items that are being pressed, so idle items cost nothing.
        let held = self.is_item_active() && self.is_mouse_down(MouseButton::Left);
        if !held {
            if let Some(e) = self.enh().parity.extras.get_mut(&key) {
                e.f2 = 0.0;
                e.b2 = false;
            }
            return false;
        }
        let frame = self.frame_count;
        let m = self.get_mouse_pos();
        let dt = self.tc_dt();
        let mut fire = false;
        {
            let s = self.enh().parity.extra(key, frame);
            if s.f2 == 0.0 { s.vec = m; }
            if (m.x - s.vec.x).abs() > TC_DRAG_SLOP || (m.y - s.vec.y).abs() > TC_DRAG_SLOP {
                s.f2 = 1e-6; // moved: it is a drag, start over
                s.vec = m;
                return false;
            }
            s.f2 += maxf(dt, 1e-6);
            if !s.b2 && s.f2 >= seconds {
                s.b2 = true; // once per press
                fire = true;
            }
        }
        if fire {
            self.clear_active_id(); // letting go must not also click
        }
        fire
    }

    /// begin_popup_context_item() that a long press opens too.
    ///
    /// Uses `str_id = None`; [`begin_popup_context_item_touch_with`](Self::begin_popup_context_item_touch_with) takes every argument.
    pub fn begin_popup_context_item_touch(&mut self) -> bool { self.begin_popup_context_item_touch_with(None) }
    /// [`begin_popup_context_item_touch`](Self::begin_popup_context_item_touch) with every argument.
    ///
    /// begin_popup_context_item() that a long press opens too.
    pub fn begin_popup_context_item_touch_with(&mut self, str_id: Option<&str>) -> bool {
        let last = self.item_state.last_item_id;
        if str_id.is_none() && last == Id::NONE { return false; } // nothing to attach to
        if self.is_item_long_pressed() {
            // The same popup id begin_popup_context_item() derives.
            match str_id {
                Some(s) => self.open_popup(s),
                None => self.open_popup_id(last),
            }
        }
        self.begin_popup_context_item_with(str_id, MouseButton::Right)
    }

    /// A two-finger pinch reported by the platform: the scale since the
    /// previous event, about `centre` (screen). The hovered canvas takes it next frame.
    pub fn add_pinch_event(&mut self, scale: f32, centre: Vec2) {
        if !scale.is_finite() || scale <= 0.0 || !centre.x.is_finite() || !centre.y.is_finite() { return; }
        let st = &mut self.enh().parity;
        st.pinch_scale = clampf_std((if st.pinch_pending { st.pinch_scale } else { 1.0 }) * scale, 0.01, 100.0);
        st.pinch_centre = centre;
        st.pinch_pending = true;
    }

    /// A canvas of `size` (0 = the space left): drag to pan (it keeps
    /// drifting after a flick), wheel or pinch to zoom about the pointer. Draw
    /// with `view.to_screen()`. Returns true when visible; ALWAYS call
    /// [`end_canvas`](Self::end_canvas).
    ///
    /// Uses `size = Vec2::ZERO`, `min_zoom = 0.1`, `max_zoom = 8.0`, `grid = true`; [`begin_canvas_with`](Self::begin_canvas_with) takes every argument.
    pub fn begin_canvas(&mut self, id: &str, view: &mut CanvasView) -> bool { self.begin_canvas_with(id, view, Vec2::ZERO, 0.1, 8.0, true) }
    /// [`begin_canvas`](Self::begin_canvas) with every argument.
    ///
    /// A canvas of `size` (0 = the space left): drag to pan (it keeps
    /// drifting after a flick), wheel or pinch to zoom about the pointer. Draw
    /// with `view.to_screen()`. Returns true when visible; ALWAYS call
    /// [`end_canvas`](Self::end_canvas).
    pub fn begin_canvas_with(&mut self, id: &str, view: &mut CanvasView, size: Vec2, min_zoom: f32, max_zoom: f32, grid: bool) -> bool {
        let Some(w) = self.current_window_for_items() else {
            self.enh().parity.canvas_stack.push(false);
            return false;
        };
        let mut min_zoom = min_zoom;
        let mut max_zoom = max_zoom;
        if min_zoom.is_nan() || min_zoom <= 0.0 || !min_zoom.is_finite() { min_zoom = 0.1; }
        if !max_zoom.is_finite() || max_zoom < min_zoom { max_zoom = maxf(min_zoom, 8.0); }
        if !view.zoom.is_finite() || view.zoom <= 0.0 { view.zoom = 1.0; }
        if !view.offset.x.is_finite() || !view.offset.y.is_finite() { view.offset = Vec2::ZERO; }
        view.zoom = clampf_std(view.zoom, min_zoom, max_zoom);
        let avail = self.get_content_region_avail();
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !size.x.is_finite() { size.x = maxf(avail.x, 16.0); }
        if size.y.is_nan() || size.y <= 0.0 || !size.y.is_finite() { size.y = maxf(avail.y, 16.0); }
        size.x = minf(size.x, 16384.0);
        size.y = minf(size.y, 16384.0);

        self.push_id(id);
        let skey = self.get_id("##canvas").0;
        let frame = self.frame_count;
        let mut s = self.enh().parity.extra(skey, frame).clone();
        let p0 = self.get_cursor_screen_pos();
        let p1 = Vec2::new(p0.x + size.x, p0.y + size.y);
        view.origin = p0;
        self.set_next_item_allow_overlap(); // widgets drawn on the canvas stay clickable
        let _ = self.invisible_button("##area", size, ButtonFlags::NONE);
        let hovered = self.is_item_hovered();
        let active = self.is_item_active();
        let after = self.get_cursor_screen_pos();

        // Pan: drag, then keep drifting with the release velocity (vec).
        let dragging = self.is_mouse_dragging_with(MouseButton::Left, 2.0);
        if active && dragging {
            let d = self.input.mouse_delta;
            if d.x.is_finite() && d.y.is_finite() {
                view.offset.x -= d.x / view.zoom;
                view.offset.y -= d.y / view.zoom;
                let dt = self.tc_dt();
                if dt > 0.0 { s.vec = Vec2::new(d.x / dt, d.y / dt); }
            }
        } else if !active && (s.vec.x.abs() > 5.0 || s.vec.y.abs() > 5.0) {
            let dt = self.tc_dt();
            view.offset.x -= s.vec.x * dt / view.zoom;
            view.offset.y -= s.vec.y * dt / view.zoom;
            let decay = (-dt * 5.0).exp();
            s.vec = Vec2::new(s.vec.x * decay, s.vec.y * decay);
        } else if !active {
            s.vec = Vec2::ZERO;
        }
        if active && !self.is_mouse_dragging_with(MouseButton::Left, 2.0) { s.vec = Vec2::ZERO; }

        // Zoom about the pointer: wheel, or a platform pinch.
        let zoom_about = |view: &mut CanvasView, factor: f32, screen: Vec2| {
            let before = view.to_canvas(screen);
            view.zoom = clampf_std(view.zoom * factor, min_zoom, max_zoom);
            view.offset.x = before.x - (screen.x - p0.x) / view.zoom;
            view.offset.y = before.y - (screen.y - p0.y) / view.zoom;
        };
        if hovered {
            let wheel = self.input.scroll_delta.y;
            if wheel != 0.0 && wheel.is_finite() {
                zoom_about(view, 1.15f32.powf(clampf_std(wheel, -10.0, 10.0)), self.get_mouse_pos());
                self.input.scroll_delta.y = 0.0; // the canvas used it
            }
            let (pending, ps, pc) = {
                let st = &self.enh().parity;
                (st.pinch_pending, st.pinch_scale, st.pinch_centre)
            };
            if pending { zoom_about(view, ps, pc); }
            if self.input.pinch_frame == self.frame_count && self.input.pinch_scale.is_finite() && self.input.pinch_scale > 0.0
                && self.input.pinch_scale != 1.0
            {
                let (scale, m) = (self.input.pinch_scale, self.get_mouse_pos());
                zoom_about(view, scale, m);
            }
        }
        {
            let st = &mut self.enh().parity;
            st.pinch_pending = false;
            st.pinch_scale = 1.0;
        }
        // Keep the numbers in a range where float precision still means something.
        view.offset.x = clampf_std(view.offset.x, -1e7, 1e7);
        view.offset.y = clampf_std(view.offset.y, -1e7, 1e7);
        *self.enh().parity.extra(skey, frame) = s;

        let t = DrawTarget::Window(w);
        let bg = self.style_color(StyleColor::FrameBg, 1.0);
        let line = self.style_color(StyleColor::Separator, 0.5);
        let dl = self.dl(t);
        dl.add_rect_filled(p0, p1, bg);
        dl.push_clip_rect(Rect::new(p0, p1));
        if grid {
            // A step that stays between 16 and 64 pixels on screen at any zoom.
            let mut step = 32.0 * view.zoom;
            while step < 16.0 { step *= 4.0; }
            while step > 64.0 { step *= 0.25; }
            let ox = (-view.offset.x * view.zoom) % step;
            let oy = (-view.offset.y * view.zoom) % step;
            let mut x = p0.x + ox - step;
            while x < p1.x {
                if x >= p0.x { dl.add_line(Vec2::new(x, p0.y), Vec2::new(x, p1.y), line); }
                x += step;
            }
            let mut y = p0.y + oy - step;
            while y < p1.y {
                if y >= p0.y { dl.add_line(Vec2::new(p0.x, y), Vec2::new(p1.x, y), line); }
                y += step;
            }
        }
        self.enh().parity.canvas_stack.push(true);
        self.set_cursor_screen_pos(after);
        self.is_rect_visible_rect(p0, p1)
    }

    pub fn end_canvas(&mut self) {
        let Some(clip) = self.enh().parity.canvas_stack.pop() else { return };
        if !clip { return; }
        if let Some(dl) = self.window_draw_list() { dl.pop_clip_rect(); }
        self.pop_id();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    fn frame(ctx: &mut Context, view: &mut CanvasView) -> (Swipe, Vec2) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 400.0));
        ctx.begin("touch");
        let row = ctx.get_cursor_screen_pos();
        ctx.begin_swipe_row_with("row", SwipeAction::new("Archive"), SwipeAction::new("Delete"));
        ctx.text("Swipe me");
        let sw = ctx.end_swipe_row();
        if ctx.begin_canvas_with("canvas", view, Vec2::new(200.0, 150.0), 0.1, 8.0, true) {
            let p = view.to_screen(Vec2::new(10.0, 10.0));
            ctx.window_draw_list().unwrap().add_circle_filled(p, 4.0, Color::WHITE);
        }
        ctx.end_canvas();
        ctx.end();
        ctx.render();
        (sw, row)
    }

    #[test]
    fn swipe_fires_trailing_and_pinch_zooms() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut view = CanvasView::default();
        let (_, row) = frame(&mut ctx, &mut view);
        let start = row + Vec2::new(300.0, 5.0);
        ctx.feed_event(Event::make_mouse_move(start.x, start.y));
        frame(&mut ctx, &mut view);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, &mut view);
        for dx in [20.0, 100.0, 220.0] {
            ctx.feed_event(Event::make_mouse_move(start.x - dx, start.y));
            assert_eq!(frame(&mut ctx, &mut view).0, Swipe::None);
        }
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        assert_eq!(frame(&mut ctx, &mut view).0, Swipe::Trailing);

        // A pinch over the canvas doubles the zoom about the centre.
        let c = view.origin + Vec2::new(100.0, 75.0);
        ctx.feed_event(Event::make_mouse_move(c.x, c.y));
        frame(&mut ctx, &mut view);
        ctx.add_pinch_event(2.0, c);
        frame(&mut ctx, &mut view);
        assert!((view.zoom - 2.0).abs() < 1e-6, "zoom = {}", view.zoom);
        let back = view.to_canvas(view.to_screen(Vec2::new(3.0, 4.0)));
        assert!((back.x - 3.0).abs() < 1e-4 && (back.y - 4.0).abs() < 1e-4);
    }
}
