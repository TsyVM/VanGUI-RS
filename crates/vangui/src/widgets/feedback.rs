//! Feedback widgets: an eased value, ripple and elevated buttons, and a
//! drag-to-reorder list (port of `src/widgets/vg_feedback.vg` and
//! `include/vangui/widgets/vg_feedback.h`).
//!
//! C++ → Rust: the `const char* const* labels, i32* order, i32 count` and
//! span overloads of `reorderable_list` are one function over slices
//! (count = the shorter slice); `fmt = nullptr` → `None`.

use crate::anim::motion::{AnimParams, Easing, SpringParams};
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::input_types::MouseButton;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::effects::draw::Shadow;
use crate::widgets::common::{cbuf, id_off};

impl Context {
    fn fb_col(&self, c: StyleColor, a: f32) -> Color { Color(self.get_color_u32_with(c, a)) }

    /// Text that eases to `value` (0.5 s cubic-out) each time it changes;
    /// `fmt` None = "%.0f".
    ///
    /// Uses `fmt = Some("%.0f")`; [`animated_value_with`](Self::animated_value_with) takes every argument.
    pub fn animated_value(&mut self, id: &str, value: f32) { self.animated_value_with(id, value, Some("%.0f")) }
    /// [`animated_value`](Self::animated_value) with every argument.
    ///
    /// Text that eases to `value` (0.5 s cubic-out) each time it changes;
    /// `fmt` None = "%.0f".
    pub fn animated_value_with(&mut self, id: &str, value: f32, fmt: Option<&str>) {
        let ap = AnimParams { duration: 0.5, easing: Easing::CubicOut, ..AnimParams::default() };
        let key = self.get_id(id);
        let shown = self.anim().anim_float(key, value, &ap);
        let buf = sprintf(fmt.unwrap_or("%.0f"), &[Arg::F(shown as f64)]);
        self.text_unformatted(cbuf(&buf, 64));
    }

    /// A button with an ink ripple spreading from the press point.
    ///
    /// Uses `size = Vec2::ZERO`; [`ripple_button_with`](Self::ripple_button_with) takes every argument.
    pub fn ripple_button(&mut self, label: &str) -> bool { self.ripple_button_with(label, Vec2::ZERO) }
    /// [`ripple_button`](Self::ripple_button) with every argument.
    ///
    /// A button with an ink ripple spreading from the press point.
    pub fn ripple_button_with(&mut self, label: &str, size: Vec2) -> bool {
        let clicked = self.button_with(label, size);
        let mn = self.get_item_rect_min();
        let mx = self.get_item_rect_max();
        let rid = self.get_item_id();
        if clicked || self.is_item_activated() {
            let m = self.get_mouse_pos();
            let inside = m.x >= mn.x && m.x <= mx.x && m.y >= mn.y && m.y <= mx.y;
            let st = self.get_state_storage();
            st.set_float(id_off(rid, 1), if inside { m.x - mn.x } else { (mx.x - mn.x) * 0.5 });
            st.set_float(id_off(rid, 2), if inside { m.y - mn.y } else { (mx.y - mn.y) * 0.5 });
            self.anim().reset(rid);
            let seed = AnimParams { duration: 0.0, ..AnimParams::default() };
            let _ = self.anim().anim_float(rid, 0.0, &seed);
        }
        let ap = AnimParams { duration: 0.5, easing: Easing::QuadOut, ..AnimParams::default() };
        let t = self.anim().anim_float(rid, 1.0, &ap);
        if t < 1.0 {
            let Some(w) = self.current_window else { return clicked };
            let st = self.get_state_storage();
            let o = Vec2::new(mn.x + st.get_float(id_off(rid, 1), (mx.x - mn.x) * 0.5), mn.y + st.get_float(id_off(rid, 2), (mx.y - mn.y) * 0.5));
            let dx = (o.x - mn.x).max(mx.x - o.x);
            let dy = (o.y - mn.y).max(mx.y - o.y);
            let maxr = (dx * dx + dy * dy).sqrt();
            let a = (1.0 - t) * 0.28;
            let t_dl = DrawTarget::Window(w);
            let rounding = self.style.frame_rounding;
            self.push_clip_rounded_rect_with(mn, mx, rounding, Some(t_dl));
            let c = self.fb_col(StyleColor::Text, a);
            self.dl(t_dl).add_circle_filled(o, t * maxr, c);
            self.pop_clip_shape();
        }
        clicked
    }

    /// A button that rises with a soft shadow on hover and settles when pressed.
    ///
    /// Uses `size = Vec2::ZERO`; [`elevated_button_with`](Self::elevated_button_with) takes every argument.
    pub fn elevated_button(&mut self, label: &str) -> bool { self.elevated_button_with(label, Vec2::ZERO) }
    /// [`elevated_button`](Self::elevated_button) with every argument.
    ///
    /// A button that rises with a soft shadow on hover and settles when pressed.
    pub fn elevated_button_with(&mut self, label: &str, size: Vec2) -> bool {
        let id = self.get_id(label);
        let pos = self.get_cursor_screen_pos();
        let label_size = self.calc_text_size(label);
        let (fp, r, isp) = (self.style.frame_padding, self.style.frame_rounding, self.style.item_spacing);
        let sz = Vec2::new(
            if size.x > 0.0 { size.x } else { label_size.x + fp.x * 2.0 },
            if size.y > 0.0 { size.y } else { label_size.y + fp.y * 2.0 },
        );
        let (hovered_prev, held_prev) = {
            let st = self.get_state_storage();
            (st.get_bool(id_off(id, 8), false), st.get_bool(id_off(id, 9), false))
        };
        let ap = AnimParams { duration: 0.14, easing: Easing::CubicOut, ..AnimParams::default() };
        let lift = self.anim().anim_float(id_off(id, 6), if held_prev { 0.2 } else if hovered_prev { 1.0 } else { 0.0 }, &ap);
        let rise = if self.anim().is_motion_reduced() { 0.0 } else { lift * 2.0 };
        let mn = Vec2::new(pos.x, pos.y - rise);
        let mx = Vec2::new(pos.x + sz.x, pos.y + sz.y - rise);
        let sh = Shadow {
            color: Color::rgba(0, 0, 0, (70.0 + 60.0 * lift) as u8),
            blur: 4.0 + 10.0 * lift,
            offset: Vec2::new(0.0, 1.0 + 3.0 * lift + rise),
            ..Shadow::default()
        };
        if let Some(w) = self.current_window {
            self.draw_shadow_rect_with(DrawTarget::Window(w), mn, mx, r, &sh);
        }
        self.set_cursor_screen_pos(mn);
        let clicked = self.button_with(label, sz);
        let (hov, act) = (self.is_item_hovered(), self.is_item_active());
        let st = self.get_state_storage();
        st.set_bool(id_off(id, 8), hov);
        st.set_bool(id_off(id, 9), act);
        self.set_cursor_screen_pos(Vec2::new(pos.x, pos.y + sz.y + isp.y));
        clicked
    }

    /// Drag rows to reorder. `order` is a permutation of 0..n-1 indexing
    /// `labels` (n = the shorter slice); it is rewritten in place. Returns true
    /// on the frames it changes. A corrupt permutation draws nothing.
    pub fn reorderable_list(&mut self, id: &str, labels: &[&str], order: &mut [i32]) -> bool {
        let count = labels.len().min(order.len()) as i32;
        if count <= 0 { return false; }
        // Self-protection: a corrupt permutation would index labels out of range.
        for &o in order.iter().take(count as usize) {
            if o < 0 || o >= count { return false; }
        }
        let Some(w) = self.current_window else { return false };
        let t_dl = DrawTarget::Window(w);
        let mut changed = false;
        let row_h = self.get_frame_height() + 4.0;
        let origin = self.get_cursor_screen_pos();
        let width = self.get_content_region_avail().x;
        self.push_id(id);
        let drag_key = self.get_id("##drag");
        let mut drag = self.get_state_storage().get_int(drag_key, -1);
        if drag >= count { drag = -1; }
        for slot in 0..count {
            self.push_id_int(slot);
            self.set_cursor_screen_pos(Vec2::new(origin.x, origin.y + slot as f32 * row_h));
            let _ = self.invisible_button("##row", Vec2::new(width, row_h), ButtonFlags::NONE);
            if self.is_item_activated() { drag = slot; }
            self.pop_id();
        }
        let down = self.is_mouse_down(MouseButton::Left);
        if drag >= 0 && down {
            let my = self.get_mouse_pos().y;
            let dy = my - origin.y;
            let mut target = (dy / row_h) as i32;
            if dy.is_nan() || dy < 0.0 { target = 0; }
            if target < 0 { target = 0; }
            if target > count - 1 { target = count - 1; }
            if target != drag {
                let step = if target > drag { 1 } else { -1 };
                let mut i = drag;
                while i != target {
                    order.swap(i as usize, (i + step) as usize);
                    i += step;
                }
                drag = target;
                changed = true;
            }
        }
        if !down { drag = -1; }
        self.get_state_storage().set_int(drag_key, drag);

        let draw_row = |c: &mut Context, slot: i32, order: &[i32]| {
            let item = order[slot as usize];
            c.push_id_int(item + 10000);
            let target_y = origin.y + slot as f32 * row_h;
            let sp = SpringParams { stiffness: 220.0, damping: 26.0, ..SpringParams::default() };
            let dragging = drag == slot;
            let row_key = c.get_id("##rowY");
            let y = if dragging { c.get_mouse_pos().y - row_h * 0.5 } else { c.anim().spring_float(row_key, target_y, &sp) };
            if dragging {
                let _ = c.anim().spring_float(row_key, y, &sp); // release settles from where the row is
            }
            let a = Vec2::new(origin.x, y);
            let b = Vec2::new(origin.x + width, y + row_h - 2.0);
            if dragging {
                let sh = Shadow { blur: 12.0, offset: Vec2::new(0.0, 4.0), ..Shadow::default() };
                c.draw_shadow_rect_with(t_dl, a, b, 4.0, &sh);
            }
            let fill = c.fb_col(if dragging { StyleColor::FrameBgActive } else { StyleColor::FrameBg }, 1.0);
            c.dl(t_dl).add_rect_filled_with(a, b, fill, 4.0, DrawFlags::NONE);
            let text = c.fb_col(StyleColor::Text, 1.0);
            let lh = c.get_text_line_height();
            c.dl_text(t_dl, Vec2::new(a.x + 8.0, a.y + (row_h - 2.0 - lh) * 0.5), text, labels[item as usize].as_bytes(), 0.0);
            let grip = c.fb_col(StyleColor::TextDisabled, 1.0);
            for g in 0..3 {
                c.dl(t_dl).add_circle_filled(Vec2::new(b.x - 14.0, a.y + (row_h - 2.0) * 0.5 - 5.0 + g as f32 * 5.0), 1.3, grip);
            }
            c.pop_id();
        };
        for slot in 0..count {
            if slot != drag { draw_row(self, slot, order); }
        }
        if drag >= 0 { draw_row(self, drag, order); } // the dragged row floats on top
        self.set_cursor_screen_pos(origin);
        self.dummy(Vec2::new(width, row_h * count as f32));
        self.pop_id();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(300.0, 300.0));
        ctx.begin("fb");
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn buttons_value_and_reorder() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let labels = ["a", "b", "c"];
        let mut order = [0, 1, 2];
        fn body(c: &mut Context, labels: &[&str], order: &mut [i32]) -> (bool, Vec2, f32) {
            c.animated_value_with("v", 10.0, None);
            let _ = c.ripple_button("Ripple");
            let _ = c.elevated_button("Up");
            let origin = c.get_cursor_screen_pos();
            let row_h = c.get_frame_height() + 4.0;
            (c.reorderable_list("list", labels, order), origin, row_h)
        }
        let (mut origin, mut row_h) = (Vec2::ZERO, 0.0);
        frame(&mut ctx, |c| {
            let (ch, o, r) = body(c, &labels, &mut order);
            assert!(!ch);
            origin = o;
            row_h = r;
            let mut bad = [0, 5, 1];
            assert!(!c.reorderable_list("bad", &labels, &mut bad));
        });
        // Press on row 0 and drag it below row 2.
        let p0 = origin + Vec2::new(10.0, row_h * 0.5);
        ctx.feed_event(Event::make_mouse_move(p0.x, p0.y));
        frame(&mut ctx, |c| { body(c, &labels, &mut order); });
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, |c| { body(c, &labels, &mut order); });
        let p2 = origin + Vec2::new(10.0, row_h * 2.5);
        ctx.feed_event(Event::make_mouse_move(p2.x, p2.y));
        let mut changed = false;
        frame(&mut ctx, |c| { changed = body(c, &labels, &mut order).0; });
        assert!(changed);
        assert_eq!(order, [1, 2, 0]);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        frame(&mut ctx, |c| { assert!(!body(c, &labels, &mut order).0); });
    }
}
