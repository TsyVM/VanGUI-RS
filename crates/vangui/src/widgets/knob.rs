//! Rotary knob (port of `src/widgets/vg_knob.vg`): a 270-degree dial dragged
//! by angle, with the value inside and the label below.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::widgets::common::cbuf;

/// 135 degrees (7π/4 mirrored).
const KNOB_START_ANGLE: f32 = 2.356194;
/// 270-degree sweep.
const KNOB_RANGE: f32 = 4.712389;

/// t in [0,1] → angle in the 270-degree arc starting from bottom-left.
fn angle_for_value(t: f32) -> f32 { KNOB_START_ANGLE + t * KNOB_RANGE }

fn value_for_angle(angle: f32) -> f32 {
    let t = (angle - KNOB_START_ANGLE) / KNOB_RANGE;
    t.clamp(0.0, 1.0)
}

impl Context {
    /// Rotary knob (radius_px <= 0 = the frame height; C++ default 24).
    /// Returns true while the value changes.
    ///
    /// Uses `radius_px = 24.0`; [`knob_with`](Self::knob_with) takes every argument.
    pub fn knob(&mut self, label: &str, value: &mut f32, v_min: f32, v_max: f32) -> bool { self.knob_with(label, value, v_min, v_max, 24.0) }
    /// [`knob`](Self::knob) with every argument.
    ///
    /// Rotary knob (radius_px <= 0 = the frame height; C++ default 24).
    /// Returns true while the value changes.
    pub fn knob_with(&mut self, label: &str, value: &mut f32, v_min: f32, v_max: f32, radius_px: f32) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str(label, self.id_seed());
        let r = if radius_px > 0.0 { radius_px } else { self.style.frame_height };
        let diameter = r * 2.0;
        let label_h = self.style.font_size + 4.0;
        let pos = self.win(w).cursor;
        let size = Vec2::new(diameter, diameter + label_h);
        let bb = Rect::new(pos, Vec2::new(pos.x + size.x, pos.y + size.y));
        let center = Vec2::new(pos.x + r, pos.y + r);

        self.item_add(id, Rect::new(pos, Vec2::new(pos.x + diameter, pos.y + diameter)));
        let (_, hovered, held) = self.button_behavior(Rect::new(pos, Vec2::new(pos.x + diameter, pos.y + diameter)), id, ButtonFlags::NONE);

        // Drag interaction
        let mut changed = false;
        if held {
            let mp = self.input.mouse_pos;
            let dx = mp.x - center.x;
            let dy = mp.y - center.y;
            #[allow(clippy::approx_constant)] // the C++ literal 1.5707963f: not FRAC_PI_2's bits
            let mut angle = dy.atan2(dx) + 1.5707963; // rotate so up = 0
            if angle < 0.0 { angle += std::f32::consts::TAU; }
            let t = value_for_angle(angle);
            let new_val = v_min + t * (v_max - v_min);
            if new_val != *value {
                *value = new_val;
                changed = true;
            }
        }

        // Clamp
        if *value < v_min { *value = v_min; }
        if *value > v_max { *value = v_max; }
        let t = if v_max > v_min { (*value - v_min) / (v_max - v_min) } else { 0.0 };

        let tgt = DrawTarget::Window(w);
        let track_col = self.style.colors[StyleColor::FrameBg];
        let fill_col = if hovered { self.style.colors[StyleColor::SliderGrabActive] } else { self.style.colors[StyleColor::SliderGrab] };
        // Background circle
        self.dl(tgt).add_circle_filled(center, r, track_col);

        // Arc track (unfilled)
        const SEGMENTS: i32 = 40;
        let arc_r = r - 4.0;
        let dim_col = Color::from_float(0.30, 0.30, 0.30, 1.0);
        let seg = |i: i32| -> (Vec2, Vec2) {
            let a0 = angle_for_value(i as f32 / SEGMENTS as f32);
            let a1 = angle_for_value((i + 1) as f32 / SEGMENTS as f32);
            (Vec2::new(center.x + a0.cos() * arc_r, center.y + a0.sin() * arc_r), Vec2::new(center.x + a1.cos() * arc_r, center.y + a1.sin() * arc_r))
        };
        for i in 0..SEGMENTS {
            let (p0, p1) = seg(i);
            self.dl(tgt).add_line_with(p0, p1, dim_col, 3.0);
        }
        // Arc fill (value)
        let fill_segs = (t * SEGMENTS as f32) as i32;
        for i in 0..fill_segs {
            let (p0, p1) = seg(i);
            self.dl(tgt).add_line_with(p0, p1, fill_col, 3.0);
        }

        // Indicator dot
        let ind_angle = angle_for_value(t);
        let ind_r = r - 10.0;
        let ind = Vec2::new(center.x + ind_angle.cos() * ind_r, center.y + ind_angle.sin() * ind_r);
        self.dl(tgt).add_circle_filled(ind, 3.0, Color::rgba(255, 255, 255, 255));

        // Value text
        let buf = sprintf("%.1f", &[Arg::F(*value as f64)]);
        let buf = cbuf(&buf, 32);
        let val_w = self.calc_text_width(buf);
        let (fs, text) = (self.style.font_size, self.style.colors[StyleColor::Text]);
        self.dl_text(tgt, Vec2::new(center.x - val_w * 0.5, center.y - fs * 0.5), text, buf.as_bytes(), 0.0);

        // Label below
        let lbl_w = self.calc_text_width(label);
        self.dl_text(tgt, Vec2::new(center.x - lbl_w * 0.5, pos.y + diameter + 2.0), text, label.as_bytes(), 0.0);

        self.item_add(id, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
        changed
    }

    /// Knob over integers (rounded to the nearest).
    ///
    /// Uses `radius_px = 24.0`; [`knob_int_with`](Self::knob_int_with) takes every argument.
    pub fn knob_int(&mut self, label: &str, value: &mut i32, v_min: i32, v_max: i32) -> bool { self.knob_int_with(label, value, v_min, v_max, 24.0) }
    /// [`knob_int`](Self::knob_int) with every argument.
    ///
    /// Knob over integers (rounded to the nearest).
    pub fn knob_int_with(&mut self, label: &str, value: &mut i32, v_min: i32, v_max: i32, radius_px: f32) -> bool {
        let mut fv = *value as f32;
        let changed = self.knob_with(label, &mut fv, v_min as f32, v_max as f32, radius_px);
        let iv = (fv + 0.5) as i32;
        if iv != *value {
            *value = iv;
            return true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, MouseButton};
    use crate::Cond;

    #[test]
    fn knob_follows_the_mouse_angle() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 400.0));
        let mut v = 0.0f32;
        let mut iv = 3;
        fn run(ctx: &mut Context, v: &mut f32, iv: &mut i32) -> (bool, Vec2) {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.begin("k");
            let centre = ctx.get_cursor_screen_pos() + Vec2::new(24.0, 24.0);
            let c = ctx.knob("Gain", v, 0.0, 1.0);
            ctx.knob_int_with("Steps", iv, 0, 10, 0.0);
            ctx.end();
            ctx.render();
            (c, centre)
        }
        let (c0, centre) = run(&mut ctx, &mut v, &mut iv);
        assert!(!c0);
        assert_eq!(iv, 3);
        // Left of the centre: atan2 = pi, + pi/2 = 3pi/2, the middle of the sweep (t = 0.5).
        let left = centre + Vec2::new(-10.0, 0.0);
        ctx.feed_event(Event::make_mouse_move(left.x, left.y));
        run(&mut ctx, &mut v, &mut iv);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        assert!(run(&mut ctx, &mut v, &mut iv).0);
        assert!((v - 0.5).abs() < 1e-3, "v = {v}");
        // Straight up wraps: 1.5707963 is just under pi/2 in f32, so the angle is
        // -1e-7 + 2pi (as in C++), t = 0.8333.
        let up = centre + Vec2::new(0.0, -10.0);
        ctx.feed_event(Event::make_mouse_move(up.x, up.y));
        run(&mut ctx, &mut v, &mut iv);
        assert!((v - 0.8333335).abs() < 1e-5, "v = {v}");
        assert_eq!(value_for_angle(0.0), 0.0);
        assert_eq!(value_for_angle(100.0), 1.0);
    }
}
