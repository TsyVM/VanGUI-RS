//! Sliders and drags (port of `src/widgets/vg_slider.vg` and the
//! type-generic `*_scalar_n` helpers of `src/core/vg_scalar.vg`).
//!
//! * Format strings are validated: exactly one numeric conversion matching
//!   the value type, otherwise a safe default is used.
//! * Ctrl+click (sliders / drags) or double-click (drags) switches the widget
//!   into a text field to type an exact value; Enter applies, Escape cancels.
//! * Drag: Shift = 10x slower, Alt = 10x faster.
//!
//! The C++ `VgDataType` + `void*` scalar functions are generic over
//! [`Scalar`] here (`i8`..`u64`, `f32`, `f64`).

use std::cmp::Ordering;

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, InputTextFlags, SliderFlags};
use crate::core::id::hash_str;
use crate::core::input_types::{Key, MouseButton, MouseCursor};
use crate::core::math::{clampf, maxf, PI};
use crate::core::number_format::{format_number, round_to_format, temp_input_text, Scalar};
use crate::core::style_types::StyleColor;
use crate::core::types::{length_sq, Color, Id, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

/// `std::clamp` for f64 (no panic on NaN bounds).
#[inline]
fn clamp64(v: f64, lo: f64, hi: f64) -> f64 { if v < lo { lo } else if hi < v { hi } else { v } }

#[inline]
fn min64(a: f64, b: f64) -> f64 { if b < a { b } else { a } }
#[inline]
fn max64(a: f64, b: f64) -> f64 { if a < b { b } else { a } }

/// `std::clamp` for any scalar.
#[inline]
fn clamp_t<T: Scalar>(v: T, lo: T, hi: T) -> T { if v < lo { lo } else if hi < v { hi } else { v } }

fn value_to_t<T: Scalar>(v: T, mn: T, mx: T, log: bool) -> f32 {
    if mx.partial_cmp(&mn) != Some(Ordering::Greater) {
        return 0.0;
    }
    let (a, b) = (mn.to_f64(), mx.to_f64());
    let x = clamp64(v.to_f64(), a, b);
    if log && a > 0.0 {
        return ((x / a).ln() / (b / a).ln()) as f32;
    }
    ((x - a) / (b - a)) as f32
}

fn t_to_value<T: Scalar>(t: f32, mn: T, mx: T, log: bool) -> T {
    let (a, b) = (mn.to_f64(), mx.to_f64());
    let mut r = if log && a > 0.0 { a * (b / a).powf(t as f64) } else { a + (b - a) * t as f64 };
    if !T::IS_FLOAT {
        r = r.round();
    }
    T::saturate_from(clamp64(r, min64(a, b), max64(a, b)))
}

/// R / G / B / A marker colours on the left edge of component `i` (`ColorMarkers`).
const MARKER: [Color; 4] = [Color::rgb(230, 70, 70), Color::rgb(90, 200, 90), Color::rgb(80, 130, 255), Color::rgb(200, 200, 200)];

impl Context {
    fn slider_color_marker(&mut self, t: DrawTarget, frame: Rect, i: i32) {
        if i < 0 {
            return;
        }
        let w = maxf(1.0, self.style.color_marker_size);
        let r = self.style.frame_rounding;
        self.dl(t).add_rect_filled_with(frame.min, Vec2::new(frame.min.x + w, frame.max.y), MARKER[(i & 3) as usize], r,
                                   DrawFlags::ROUND_CORNERS_LEFT);
    }

    /// The Ctrl+click text field of a slider / drag; true when a typed value was applied.
    fn temp_input<T: Scalar>(&mut self, id: Id, frame: Rect, v: &mut T, v_min: T, v_max: T, clamp: bool, out_active: &mut bool) -> bool {
        *out_active = false;
        if self.temp_input_id != id {
            return false;
        }
        *out_active = true;
        let Some(wi) = self.current_window else { return false };
        let save_cursor = self.win(wi).cursor;
        self.win_mut(wi).cursor = frame.min;
        self.push_id_int((id.0 & 0x7FFF_FFFF) as i32);
        if self.temp_input_first_frame {
            self.set_keyboard_focus_here();
        }
        self.set_next_item_width(frame.width());
        let input_id = hash_str("##temp_input", self.id_seed());
        let mut buf = core::mem::take(&mut self.temp_input_buf);
        let _ = self.input_text_with("##temp_input", &mut buf, InputTextFlags::CHARS_DECIMAL | InputTextFlags::AUTO_SELECT_ALL);
        self.temp_input_buf = buf;
        self.pop_id();
        self.win_mut(wi).cursor = save_cursor;
        let mut changed = false;
        if !self.temp_input_first_frame && self.focus_id != input_id {
            // Focus left the field: apply (Enter / click away) unless Escape was pressed.
            if !self.input.is_key_pressed(Key::Escape) {
                let t = self.temp_input_buf.trim_start_matches([' ', '+']);
                if let Some(mut parsed) = T::from_chars(t) {
                    if clamp && v_min < v_max {
                        parsed = clamp_t(parsed, v_min, v_max);
                    }
                    if parsed != *v {
                        *v = parsed;
                        changed = true;
                    }
                }
            }
            self.temp_input_id = Id::NONE;
        }
        self.temp_input_first_frame = false;
        changed
    }

    fn start_temp_input<T: Scalar>(&mut self, id: Id, v: T) {
        self.temp_input_id = id;
        self.temp_input_first_frame = true;
        self.temp_input_buf = temp_input_text(v);
        self.clear_active_id();
    }

    fn slider_impl<T: Scalar>(&mut self, label: &str, v: &mut T, v_min: T, v_max: T, format: &str, flags: SliderFlags, vertical: bool,
                              size: Vec2) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let lw = if vertical { 0.0 } else { self.calc_text_size_with(vis, false, 0.0).x };
        let fh = self.style.font_size + self.style.frame_padding.y * 2.0;
        let fsz = if vertical { size } else { Vec2::new(self.calc_item_width(), fh) };
        let pos = self.win(wi).cursor;
        let frame = Rect::new(pos, pos + fsz);
        let inner_sp = self.style.item_inner_spacing.x;
        let total = Rect::new(pos, Vec2::new(frame.max.x + if lw > 0.0 { inner_sp + lw } else { 0.0 }, frame.max.y));
        let label_pos = Vec2::new(frame.max.x + inner_sp, frame.min.y + self.style.frame_padding.y);
        let t = DrawTarget::Window(wi);

        let mut temp_active = false;
        if self.temp_input_id == id {
            let changed = self.temp_input(id, frame, v, v_min, v_max, true, &mut temp_active);
            if temp_active {
                if lw > 0.0 {
                    let c = self.style_color(StyleColor::Text, 1.0);
                    self.dl_text(t, label_pos, c, vis.as_bytes(), 0.0);
                }
                let w = self.win_mut(wi);
                w.cursor_max_x = maxf(w.cursor_max_x, total.max.x);
                if changed {
                    self.mark_item_edited(id);
                }
                return changed;
            }
        }
        self.item_size_framed(total.size());
        self.item_add(id, frame);
        let (_, hovered, mut held) = self.button_behavior(frame, id, ButtonFlags::NONE);
        if hovered && self.input.is_mouse_clicked(MouseButton::Left) && self.input.key_ctrl() && !flags.intersects(SliderFlags::NO_INPUT) {
            self.start_temp_input(id, *v);
            held = false;
        }

        let log = flags.intersects(SliderFlags::LOGARITHMIC);
        let extent = if vertical { fsz.y } else { fsz.x };
        let k = if T::IS_FLOAT { 0.0 } else { 1.0 / maxf(1.0, (v_max.to_f64() - v_min.to_f64()).abs() as f32 + 1.0) };
        let grab_len = maxf(self.style.grab_min_size, extent * k);
        let pad = 2.0f32;
        let track = extent - pad * 2.0 - grab_len;
        let mut changed = false;
        if held && track > 0.0 {
            let m = if vertical { self.input.mouse_pos.y } else { self.input.mouse_pos.x };
            let mut tt = (m - if vertical { frame.min.y } else { frame.min.x } - pad - grab_len * 0.5) / track;
            tt = clampf(tt, 0.0, 1.0);
            if vertical {
                tt = 1.0 - tt;
            }
            let mut nv = t_to_value(tt, v_min, v_max, log);
            if !flags.intersects(SliderFlags::NO_ROUND_TO_FORMAT) {
                nv = round_to_format(nv, format);
            }
            if nv != *v {
                *v = nv;
                changed = true;
            }
        }
        if flags.intersects(SliderFlags::ALWAYS_CLAMP) && v_min < v_max {
            let c = clamp_t(*v, v_min, v_max);
            if c != *v {
                *v = c;
                changed = true;
            }
        }

        if !self.is_clipped(total) {
            let fill = self.style_color(
                if held { StyleColor::FrameBgActive } else if hovered { StyleColor::FrameBgHovered } else { StyleColor::FrameBg },
                1.0,
            );
            self.render_frame(t, frame.min, frame.max, fill, true, -1.0);
            let mut tv = value_to_t(*v, v_min, v_max, log);
            if vertical {
                tv = 1.0 - tv;
            }
            let g0 = if vertical { frame.min.y } else { frame.min.x } + pad + tv * maxf(track, 0.0);
            let grab = if vertical {
                Rect::from_coords(frame.min.x + pad, g0, frame.max.x - pad, g0 + grab_len)
            } else {
                Rect::from_coords(g0, frame.min.y + pad, g0 + grab_len, frame.max.y - pad)
            };
            let gc = self.style_color(if held { StyleColor::SliderGrabActive } else { StyleColor::SliderGrab }, 1.0);
            let gr = self.style.grab_rounding;
            self.dl(t).add_rect_filled_with(grab.min, grab.max, gc, gr, DrawFlags::NONE);
            if flags.intersects(SliderFlags::COLOR_MARKERS) {
                let i = self.color_marker_index;
                self.slider_color_marker(t, frame, i);
            }
            let text = format_number(format, *v);
            self.render_text_clipped(t, frame.min, frame.max, &text, Vec2::new(0.5, 0.5), None);
            if lw > 0.0 {
                let c = self.style_color(StyleColor::Text, 1.0);
                self.dl_text(t, label_pos, c, vis.as_bytes(), 0.0);
            }
        }
        if changed {
            self.mark_item_edited(id);
        }
        changed
    }

    fn drag_impl<T: Scalar>(&mut self, label: &str, v: &mut T, speed: f32, v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let lw = self.calc_text_size_with(vis, false, 0.0).x;
        let pos = self.win(wi).cursor;
        let frame = Rect::new(pos, Vec2::new(pos.x + self.calc_item_width(), pos.y + self.style.font_size + self.style.frame_padding.y * 2.0));
        let inner_sp = self.style.item_inner_spacing.x;
        let total = Rect::new(pos, Vec2::new(frame.max.x + if lw > 0.0 { inner_sp + lw } else { 0.0 }, frame.max.y));
        let label_pos = Vec2::new(frame.max.x + inner_sp, frame.min.y + self.style.frame_padding.y);
        let t = DrawTarget::Window(wi);
        // A drag clamps to [min, max] when that is a range (or, with
        // CLAMP_ZERO_RANGE / ALWAYS_CLAMP, also when min == max).
        let clamp = v_min < v_max
            || (v_min == v_max && (flags.intersects(SliderFlags::CLAMP_ZERO_RANGE) || flags.intersects(SliderFlags::ALWAYS_CLAMP)));
        let wrap = flags.intersects(SliderFlags::WRAP_AROUND) && v_min < v_max;

        let mut temp_active = false;
        if self.temp_input_id == id {
            let changed = self.temp_input(id, frame, v, v_min, v_max, clamp, &mut temp_active);
            if temp_active {
                if lw > 0.0 {
                    let c = self.style_color(StyleColor::Text, 1.0);
                    self.dl_text(t, label_pos, c, vis.as_bytes(), 0.0);
                }
                let w = self.win_mut(wi);
                w.cursor_max_x = maxf(w.cursor_max_x, total.max.x);
                if changed {
                    self.mark_item_edited(id);
                }
                return changed;
            }
        }
        self.item_size_framed(total.size());
        self.item_add(id, frame);
        let (released, hovered, mut held) = self.button_behavior(frame, id, ButtonFlags::NONE);
        // Config::drag_click_to_input_text: a click that never dragged edits as text.
        let thr = self.config.mouse_drag_threshold;
        let click_to_text = released
            && self.config.drag_click_to_input_text
            && length_sq(self.input.mouse_pos - self.input.mouse_clicked_pos[0]) < thr * thr;
        if !flags.intersects(SliderFlags::NO_INPUT)
            && (click_to_text
                || (hovered
                    && ((self.input.is_mouse_clicked(MouseButton::Left) && self.input.key_ctrl())
                        || self.input.is_mouse_double_clicked(MouseButton::Left))))
        {
            self.start_temp_input(id, *v);
            held = false;
        }
        if hovered || held {
            self.mouse_cursor = MouseCursor::ResizeEW;
        }

        let mut changed = false;
        if held && self.input.mouse_delta.x != 0.0 {
            let mut sp = if speed != 0.0 { speed } else { 1.0 };
            if !flags.intersects(SliderFlags::NO_SPEED_TWEAKS) {
                if self.input.key_shift() {
                    sp *= 0.1;
                }
                if self.input.key_alt() {
                    sp *= 10.0;
                }
            }
            // Accumulate sub-unit motion so slow drags still move integer values.
            self.drag_accum += (self.input.mouse_delta.x * sp) as f64;
            let mut nv = v.to_f64() + self.drag_accum;
            if !T::IS_FLOAT {
                let whole = self.drag_accum.trunc();
                nv = v.to_f64() + whole;
                self.drag_accum -= whole;
            } else {
                self.drag_accum = 0.0;
            }
            if wrap {
                // Integers wrap over max - min + 1 values, floats over max - min.
                let lo = v_min.to_f64();
                let span = v_max.to_f64() - lo + if T::IS_FLOAT { 0.0 } else { 1.0 };
                if span > 0.0 {
                    nv = (nv - lo) % span;
                    if nv < 0.0 {
                        nv += span;
                    }
                    nv += lo;
                }
            } else if clamp && v_min <= v_max {
                nv = clamp64(nv, v_min.to_f64(), v_max.to_f64());
            }
            let mut out = T::saturate_from(nv);
            if !flags.intersects(SliderFlags::NO_ROUND_TO_FORMAT) {
                let r = round_to_format(out, format);
                // Keep sub-step motion: rounding must not swallow a small drag.
                if T::IS_FLOAT {
                    self.drag_accum += out.to_f64() - r.to_f64();
                }
                out = r;
            }
            if out != *v {
                *v = out;
                changed = true;
            }
        }
        if !held && self.item_state.active_id == Id::NONE {
            self.drag_accum = 0.0;
        }

        if !self.is_clipped(total) {
            let fill = self.style_color(
                if held { StyleColor::FrameBgActive } else if hovered { StyleColor::FrameBgHovered } else { StyleColor::FrameBg },
                1.0,
            );
            self.render_frame(t, frame.min, frame.max, fill, true, -1.0);
            if flags.intersects(SliderFlags::COLOR_MARKERS) {
                let i = self.color_marker_index;
                self.slider_color_marker(t, frame, i);
            }
            let text = format_number(format, *v);
            self.render_text_clipped(t, frame.min, frame.max, &text, Vec2::new(0.5, 0.5), None);
            if lw > 0.0 {
                let c = self.style_color(StyleColor::Text, 1.0);
                self.dl_text(t, label_pos, c, vis.as_bytes(), 0.0);
            }
        }
        if changed {
            self.mark_item_edited(id);
        }
        changed
    }

    /// `[a][b][c] Label`: one widget per component, sharing the item width.
    fn multi<T: Scalar>(&mut self, label: &str, v: &mut [T], mut f: impl FnMut(&mut Context, &mut T) -> bool) -> bool {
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
            self.set_next_item_width(if i == n - 1 { maxf(1.0, full - (each + sp) * (n - 1) as f32) } else { each });
            self.color_marker_index = i as i32;
            changed |= f(self, item);
            self.pop_id();
        }
        self.color_marker_index = -1;
        self.pop_id();
        let vis = visible_label(label);
        if !vis.is_empty() {
            self.same_line_with(0.0, sp);
            if let Some(w) = self.current_window {
                let fp = self.style.frame_padding.y;
                self.win_mut(w).curr_line_text_offset = fp;
            }
            self.text_unformatted(vis);
        }
        changed
    }

    // -----------------------------------------------------------------------
    // Sliders
    // -----------------------------------------------------------------------

    /// Horizontal float slider (C++ default format "%.3f").
    ///
    /// Uses `format = "%.3f"`, `flags = SliderFlags::NONE`; [`slider_float_with`](Self::slider_float_with) takes every argument.
    pub fn slider_float(&mut self, label: &str, v: &mut f32, v_min: f32, v_max: f32) -> bool { self.slider_float_with(label, v, v_min, v_max, "%.3f", SliderFlags::NONE) }
    /// [`slider_float`](Self::slider_float) with every argument.
    ///
    /// Horizontal float slider (C++ default format "%.3f").
    pub fn slider_float_with(&mut self, label: &str, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, false, Vec2::ZERO)
    }
    /// Horizontal integer slider (C++ default format "%d").
    ///
    /// Uses `format = "%d"`, `flags = SliderFlags::NONE`; [`slider_int_with`](Self::slider_int_with) takes every argument.
    pub fn slider_int(&mut self, label: &str, v: &mut i32, v_min: i32, v_max: i32) -> bool { self.slider_int_with(label, v, v_min, v_max, "%d", SliderFlags::NONE) }
    /// [`slider_int`](Self::slider_int) with every argument.
    ///
    /// Horizontal integer slider (C++ default format "%d").
    pub fn slider_int_with(&mut self, label: &str, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, false, Vec2::ZERO)
    }
    /// Same as [`Context::slider_float`] (the C++ `_ex` spelling).
    pub fn slider_float_ex(&mut self, label: &str, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool {
        self.slider_float_with(label, v, v_min, v_max, format, flags)
    }
    pub fn slider_int_ex(&mut self, label: &str, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool {
        self.slider_int_with(label, v, v_min, v_max, format, flags)
    }
    pub fn slider_double(&mut self, label: &str, v: &mut f64, v_min: f64, v_max: f64, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, false, Vec2::ZERO)
    }
    /// `slider_float2` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = SliderFlags::NONE`; [`slider_float2_with`](Self::slider_float2_with) takes every argument.
    pub fn slider_float2(&mut self, label: &str, v: &mut [f32; 2], mn: f32, mx: f32) -> bool { self.slider_float2_with(label, v, mn, mx, "%.3f", SliderFlags::NONE) }
    /// [`slider_float2`](Self::slider_float2) with every argument.
    pub fn slider_float2_with(&mut self, label: &str, v: &mut [f32; 2], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_float_with("##v", p, mn, mx, format, flags))
    }
    /// `slider_float3` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = SliderFlags::NONE`; [`slider_float3_with`](Self::slider_float3_with) takes every argument.
    pub fn slider_float3(&mut self, label: &str, v: &mut [f32; 3], mn: f32, mx: f32) -> bool { self.slider_float3_with(label, v, mn, mx, "%.3f", SliderFlags::NONE) }
    /// [`slider_float3`](Self::slider_float3) with every argument.
    pub fn slider_float3_with(&mut self, label: &str, v: &mut [f32; 3], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_float_with("##v", p, mn, mx, format, flags))
    }
    /// `slider_float4` with the default arguments.
    ///
    /// Uses `format = "%.3f"`, `flags = SliderFlags::NONE`; [`slider_float4_with`](Self::slider_float4_with) takes every argument.
    pub fn slider_float4(&mut self, label: &str, v: &mut [f32; 4], mn: f32, mx: f32) -> bool { self.slider_float4_with(label, v, mn, mx, "%.3f", SliderFlags::NONE) }
    /// [`slider_float4`](Self::slider_float4) with every argument.
    pub fn slider_float4_with(&mut self, label: &str, v: &mut [f32; 4], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_float_with("##v", p, mn, mx, format, flags))
    }
    /// `slider_int2` with the default arguments.
    ///
    /// Uses `format = "%d"`, `flags = SliderFlags::NONE`; [`slider_int2_with`](Self::slider_int2_with) takes every argument.
    pub fn slider_int2(&mut self, label: &str, v: &mut [i32; 2], mn: i32, mx: i32) -> bool { self.slider_int2_with(label, v, mn, mx, "%d", SliderFlags::NONE) }
    /// [`slider_int2`](Self::slider_int2) with every argument.
    pub fn slider_int2_with(&mut self, label: &str, v: &mut [i32; 2], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_int_with("##v", p, mn, mx, format, flags))
    }
    /// `slider_int3` with the default arguments.
    ///
    /// Uses `format = "%d"`, `flags = SliderFlags::NONE`; [`slider_int3_with`](Self::slider_int3_with) takes every argument.
    pub fn slider_int3(&mut self, label: &str, v: &mut [i32; 3], mn: i32, mx: i32) -> bool { self.slider_int3_with(label, v, mn, mx, "%d", SliderFlags::NONE) }
    /// [`slider_int3`](Self::slider_int3) with every argument.
    pub fn slider_int3_with(&mut self, label: &str, v: &mut [i32; 3], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_int_with("##v", p, mn, mx, format, flags))
    }
    /// `slider_int4` with the default arguments.
    ///
    /// Uses `format = "%d"`, `flags = SliderFlags::NONE`; [`slider_int4_with`](Self::slider_int4_with) takes every argument.
    pub fn slider_int4(&mut self, label: &str, v: &mut [i32; 4], mn: i32, mx: i32) -> bool { self.slider_int4_with(label, v, mn, mx, "%d", SliderFlags::NONE) }
    /// [`slider_int4`](Self::slider_int4) with every argument.
    pub fn slider_int4_with(&mut self, label: &str, v: &mut [i32; 4], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.slider_int_with("##v", p, mn, mx, format, flags))
    }

    /// Angle slider: the value is in radians, shown in degrees (format "" =
    /// "%.0f deg"; C++ defaults -360..360).
    ///
    /// Uses `deg_min = -360.0`, `deg_max = 360.0`, `format = "%.0f deg"`, `flags = SliderFlags::NONE`; [`slider_angle_with`](Self::slider_angle_with) takes every argument.
    pub fn slider_angle(&mut self, label: &str, v_rad: &mut f32) -> bool { self.slider_angle_with(label, v_rad, -360.0, 360.0, "%.0f deg", SliderFlags::NONE) }
    /// [`slider_angle`](Self::slider_angle) with every argument.
    ///
    /// Angle slider: the value is in radians, shown in degrees (format "" =
    /// "%.0f deg"; C++ defaults -360..360).
    pub fn slider_angle_with(&mut self, label: &str, v_rad: &mut f32, deg_min: f32, deg_max: f32, format: &str, flags: SliderFlags) -> bool {
        let mut deg = *v_rad * (180.0 / PI);
        let fmt = if format.is_empty() { "%.0f deg" } else { format };
        let changed = self.slider_float_with(label, &mut deg, deg_min, deg_max, fmt, flags);
        if changed {
            *v_rad = deg * (PI / 180.0);
        }
        changed
    }

    /// Vertical float slider of the given size.
    ///
    /// Uses `format = "%.3f"`, `flags = SliderFlags::NONE`; [`vslider_float_with`](Self::vslider_float_with) takes every argument.
    pub fn vslider_float(&mut self, label: &str, size: Vec2, v: &mut f32, v_min: f32, v_max: f32) -> bool { self.vslider_float_with(label, size, v, v_min, v_max, "%.3f", SliderFlags::NONE) }
    /// [`vslider_float`](Self::vslider_float) with every argument.
    ///
    /// Vertical float slider of the given size.
    pub fn vslider_float_with(&mut self, label: &str, size: Vec2, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, true, size)
    }
    /// `vslider_int` with the default arguments.
    ///
    /// Uses `format = "%d"`, `flags = SliderFlags::NONE`; [`vslider_int_with`](Self::vslider_int_with) takes every argument.
    pub fn vslider_int(&mut self, label: &str, size: Vec2, v: &mut i32, v_min: i32, v_max: i32) -> bool { self.vslider_int_with(label, size, v, v_min, v_max, "%d", SliderFlags::NONE) }
    /// [`vslider_int`](Self::vslider_int) with every argument.
    pub fn vslider_int_with(&mut self, label: &str, size: Vec2, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, true, size)
    }

    /// Slider for any numeric type (`slider_scalar`); format "" = the type's default.
    ///
    /// Uses `format = ""`, `flags = SliderFlags::NONE`; [`slider_scalar_with`](Self::slider_scalar_with) takes every argument.
    pub fn slider_scalar<T: Scalar>(&mut self, label: &str, v: &mut T, v_min: T, v_max: T) -> bool { self.slider_scalar_with(label, v, v_min, v_max, "", SliderFlags::NONE) }
    /// [`slider_scalar`](Self::slider_scalar) with every argument.
    ///
    /// Slider for any numeric type (`slider_scalar`); format "" = the type's default.
    pub fn slider_scalar_with<T: Scalar>(&mut self, label: &str, v: &mut T, v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, false, Vec2::ZERO)
    }
    /// `vslider_scalar` with the default arguments.
    ///
    /// Uses `format = ""`, `flags = SliderFlags::NONE`; [`vslider_scalar_with`](Self::vslider_scalar_with) takes every argument.
    pub fn vslider_scalar<T: Scalar>(&mut self, label: &str, size: Vec2, v: &mut T, v_min: T, v_max: T) -> bool { self.vslider_scalar_with(label, size, v, v_min, v_max, "", SliderFlags::NONE) }
    /// [`vslider_scalar`](Self::vslider_scalar) with every argument.
    pub fn vslider_scalar_with<T: Scalar>(&mut self, label: &str, size: Vec2, v: &mut T, v_min: T, v_max: T, format: &str,
                                     flags: SliderFlags) -> bool {
        self.slider_impl(label, v, v_min, v_max, format, flags, true, size)
    }

    /// Several values side by side (`slider_scalar_n`): each slider takes an
    /// equal share of what is left of the line.
    ///
    /// Uses `format = ""`, `flags = SliderFlags::NONE`; [`slider_scalar_n_with`](Self::slider_scalar_n_with) takes every argument.
    pub fn slider_scalar_n<T: Scalar>(&mut self, label: &str, v: &mut [T], v_min: T, v_max: T) -> bool { self.slider_scalar_n_with(label, v, v_min, v_max, "", SliderFlags::NONE) }
    /// [`slider_scalar_n`](Self::slider_scalar_n) with every argument.
    ///
    /// Several values side by side (`slider_scalar_n`): each slider takes an
    /// equal share of what is left of the line.
    pub fn slider_scalar_n_with<T: Scalar>(&mut self, label: &str, v: &mut [T], v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool {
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
            self.color_marker_index = i as i32;
            changed |= self.slider_scalar_with(if i == 0 { label } else { "##v" }, item, v_min, v_max, format, flags);
            self.pop_item_width();
            self.pop_id();
        }
        self.pop_id();
        self.color_marker_index = -1;
        changed
    }

    // -----------------------------------------------------------------------
    // Drags
    // -----------------------------------------------------------------------

    /// Drag for any numeric type (`drag_scalar`): `None` bounds are 0.
    ///
    /// Uses `speed = 1.0`, `v_min = None`, `v_max = None`, `format = ""`, `flags = SliderFlags::NONE`; [`drag_scalar_with`](Self::drag_scalar_with) takes every argument.
    pub fn drag_scalar<T: Scalar>(&mut self, label: &str, v: &mut T) -> bool { self.drag_scalar_with(label, v, 1.0, None, None, "", SliderFlags::NONE) }
    /// [`drag_scalar`](Self::drag_scalar) with every argument.
    ///
    /// Drag for any numeric type (`drag_scalar`): `None` bounds are 0.
    pub fn drag_scalar_with<T: Scalar>(&mut self, label: &str, v: &mut T, speed: f32, v_min: Option<T>, v_max: Option<T>, format: &str,
                                  flags: SliderFlags) -> bool {
        self.drag_impl(label, v, speed, v_min.unwrap_or_default(), v_max.unwrap_or_default(), format, flags)
    }
    /// Float drag (C++ defaults: speed 1, no range, "%.3f").
    ///
    /// Uses `speed = 1.0`, `v_min = 0.0`, `v_max = 0.0`, `format = "%.3f"`, `flags = SliderFlags::NONE`; [`drag_float_with`](Self::drag_float_with) takes every argument.
    pub fn drag_float(&mut self, label: &str, v: &mut f32) -> bool { self.drag_float_with(label, v, 1.0, 0.0, 0.0, "%.3f", SliderFlags::NONE) }
    /// [`drag_float`](Self::drag_float) with every argument.
    ///
    /// Float drag (C++ defaults: speed 1, no range, "%.3f").
    pub fn drag_float_with(&mut self, label: &str, v: &mut f32, speed: f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool {
        self.drag_impl(label, v, speed, v_min, v_max, format, flags)
    }
    /// `drag_int` with the default arguments.
    ///
    /// Uses `speed = 1.0`, `v_min = 0`, `v_max = 0`, `format = "%d"`, `flags = SliderFlags::NONE`; [`drag_int_with`](Self::drag_int_with) takes every argument.
    pub fn drag_int(&mut self, label: &str, v: &mut i32) -> bool { self.drag_int_with(label, v, 1.0, 0, 0, "%d", SliderFlags::NONE) }
    /// [`drag_int`](Self::drag_int) with every argument.
    pub fn drag_int_with(&mut self, label: &str, v: &mut i32, speed: f32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool {
        self.drag_impl(label, v, speed, v_min, v_max, format, flags)
    }
    /// `drag_double` with the default arguments.
    ///
    /// Uses `speed = 1.0`, `v_min = 0.0`, `v_max = 0.0`, `format = "%.6f"`, `flags = SliderFlags::NONE`; [`drag_double_with`](Self::drag_double_with) takes every argument.
    pub fn drag_double(&mut self, label: &str, v: &mut f64) -> bool { self.drag_double_with(label, v, 1.0, 0.0, 0.0, "%.6f", SliderFlags::NONE) }
    /// [`drag_double`](Self::drag_double) with every argument.
    pub fn drag_double_with(&mut self, label: &str, v: &mut f64, speed: f32, v_min: f64, v_max: f64, format: &str, flags: SliderFlags) -> bool {
        self.drag_impl(label, v, speed, v_min, v_max, format, flags)
    }
    /// `drag_float2` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0.0`, `mx = 0.0`, `format = "%.3f"`, `flags = SliderFlags::NONE`; [`drag_float2_with`](Self::drag_float2_with) takes every argument.
    pub fn drag_float2(&mut self, label: &str, v: &mut [f32; 2]) -> bool { self.drag_float2_with(label, v, 1.0, 0.0, 0.0, "%.3f", SliderFlags::NONE) }
    /// [`drag_float2`](Self::drag_float2) with every argument.
    pub fn drag_float2_with(&mut self, label: &str, v: &mut [f32; 2], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_float_with("##v", p, s, mn, mx, format, flags))
    }
    /// `drag_float3` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0.0`, `mx = 0.0`, `format = "%.3f"`, `flags = SliderFlags::NONE`; [`drag_float3_with`](Self::drag_float3_with) takes every argument.
    pub fn drag_float3(&mut self, label: &str, v: &mut [f32; 3]) -> bool { self.drag_float3_with(label, v, 1.0, 0.0, 0.0, "%.3f", SliderFlags::NONE) }
    /// [`drag_float3`](Self::drag_float3) with every argument.
    pub fn drag_float3_with(&mut self, label: &str, v: &mut [f32; 3], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_float_with("##v", p, s, mn, mx, format, flags))
    }
    /// `drag_float4` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0.0`, `mx = 0.0`, `format = "%.3f"`, `flags = SliderFlags::NONE`; [`drag_float4_with`](Self::drag_float4_with) takes every argument.
    pub fn drag_float4(&mut self, label: &str, v: &mut [f32; 4]) -> bool { self.drag_float4_with(label, v, 1.0, 0.0, 0.0, "%.3f", SliderFlags::NONE) }
    /// [`drag_float4`](Self::drag_float4) with every argument.
    pub fn drag_float4_with(&mut self, label: &str, v: &mut [f32; 4], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_float_with("##v", p, s, mn, mx, format, flags))
    }
    /// `drag_int2` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0`, `mx = 0`, `format = "%d"`, `flags = SliderFlags::NONE`; [`drag_int2_with`](Self::drag_int2_with) takes every argument.
    pub fn drag_int2(&mut self, label: &str, v: &mut [i32; 2]) -> bool { self.drag_int2_with(label, v, 1.0, 0, 0, "%d", SliderFlags::NONE) }
    /// [`drag_int2`](Self::drag_int2) with every argument.
    pub fn drag_int2_with(&mut self, label: &str, v: &mut [i32; 2], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_int_with("##v", p, s, mn, mx, format, flags))
    }
    /// `drag_int3` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0`, `mx = 0`, `format = "%d"`, `flags = SliderFlags::NONE`; [`drag_int3_with`](Self::drag_int3_with) takes every argument.
    pub fn drag_int3(&mut self, label: &str, v: &mut [i32; 3]) -> bool { self.drag_int3_with(label, v, 1.0, 0, 0, "%d", SliderFlags::NONE) }
    /// [`drag_int3`](Self::drag_int3) with every argument.
    pub fn drag_int3_with(&mut self, label: &str, v: &mut [i32; 3], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_int_with("##v", p, s, mn, mx, format, flags))
    }
    /// `drag_int4` with the default arguments.
    ///
    /// Uses `s = 1.0`, `mn = 0`, `mx = 0`, `format = "%d"`, `flags = SliderFlags::NONE`; [`drag_int4_with`](Self::drag_int4_with) takes every argument.
    pub fn drag_int4(&mut self, label: &str, v: &mut [i32; 4]) -> bool { self.drag_int4_with(label, v, 1.0, 0, 0, "%d", SliderFlags::NONE) }
    /// [`drag_int4`](Self::drag_int4) with every argument.
    pub fn drag_int4_with(&mut self, label: &str, v: &mut [i32; 4], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool {
        self.multi(label, v, |c, p| c.drag_int_with("##v", p, s, mn, mx, format, flags))
    }

    /// Several drags side by side (`drag_scalar_n`).
    ///
    /// Uses `speed = 1.0`, `v_min = None`, `v_max = None`, `format = ""`, `flags = SliderFlags::NONE`; [`drag_scalar_n_with`](Self::drag_scalar_n_with) takes every argument.
    pub fn drag_scalar_n<T: Scalar>(&mut self, label: &str, v: &mut [T]) -> bool { self.drag_scalar_n_with(label, v, 1.0, None, None, "", SliderFlags::NONE) }
    /// [`drag_scalar_n`](Self::drag_scalar_n) with every argument.
    ///
    /// Several drags side by side (`drag_scalar_n`).
    pub fn drag_scalar_n_with<T: Scalar>(&mut self, label: &str, v: &mut [T], speed: f32, v_min: Option<T>, v_max: Option<T>, format: &str,
                                    flags: SliderFlags) -> bool {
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
            self.color_marker_index = i as i32;
            changed |= self.drag_scalar_with(if i == 0 { label } else { "##v" }, item, speed, v_min, v_max, format, flags);
            self.pop_item_width();
            self.pop_id();
        }
        self.pop_id();
        self.color_marker_index = -1;
        changed
    }

    /// Two drags editing a range: `lo` cannot pass `hi` (C++ formats default
    /// to "%.3f"; `format_max` "" = `format`).
    ///
    /// Uses `speed = 1.0`, `mn = 0.0`, `mx = 0.0`, `format = "%.3f"`, `format_max = ""`, `flags = SliderFlags::NONE`; [`drag_float_range2_with`](Self::drag_float_range2_with) takes every argument.
    pub fn drag_float_range2(&mut self, label: &str, v_lo: &mut f32, v_hi: &mut f32) -> bool { self.drag_float_range2_with(label, v_lo, v_hi, 1.0, 0.0, 0.0, "%.3f", "", SliderFlags::NONE) }
    /// [`drag_float_range2`](Self::drag_float_range2) with every argument.
    ///
    /// Two drags editing a range: `lo` cannot pass `hi` (C++ formats default
    /// to "%.3f"; `format_max` "" = `format`).
    pub fn drag_float_range2_with(&mut self, label: &str, v_lo: &mut f32, v_hi: &mut f32, speed: f32, mn: f32, mx: f32, format: &str,
                             format_max: &str, flags: SliderFlags) -> bool {
        let f_lo = if format.is_empty() { "%.3f" } else { format };
        let f_hi = if format_max.is_empty() { f_lo } else { format_max };
        let mut v = [*v_lo, *v_hi];
        let mut changed = false;
        self.push_id(label);
        let sp = self.style.item_inner_spacing.x;
        let each = maxf(1.0, ((self.calc_item_width() - sp) * 0.5).floor());
        self.set_next_item_width(each);
        let hi0 = if mx > mn { if v[1] < mx { v[1] } else { mx } } else { v[1] };
        changed |= self.drag_float_with("##min", &mut v[0], speed, mn, hi0, f_lo, flags | SliderFlags::ALWAYS_CLAMP);
        self.same_line_with(0.0, sp);
        self.set_next_item_width(each);
        let lo1 = maxf(mn, v[0]);
        changed |= self.drag_float_with("##max", &mut v[1], speed, lo1, if mx > mn { mx } else { 3.4e38 }, f_hi, flags | SliderFlags::ALWAYS_CLAMP);
        self.pop_id();
        let vis = visible_label(label);
        if !vis.is_empty() {
            self.same_line_with(0.0, sp);
            self.text_unformatted(vis);
        }
        if changed {
            *v_lo = v[0];
            *v_hi = maxf(v[0], v[1]);
        }
        changed
    }

    /// Integer range (C++ format default "%d").
    ///
    /// Uses `speed = 1.0`, `mn = 0`, `mx = 0`, `format = "%d"`, `format_max = ""`, `flags = SliderFlags::NONE`; [`drag_int_range2_with`](Self::drag_int_range2_with) takes every argument.
    pub fn drag_int_range2(&mut self, label: &str, v_lo: &mut i32, v_hi: &mut i32) -> bool { self.drag_int_range2_with(label, v_lo, v_hi, 1.0, 0, 0, "%d", "", SliderFlags::NONE) }
    /// [`drag_int_range2`](Self::drag_int_range2) with every argument.
    ///
    /// Integer range (C++ format default "%d").
    pub fn drag_int_range2_with(&mut self, label: &str, v_lo: &mut i32, v_hi: &mut i32, speed: f32, mn: i32, mx: i32, format: &str,
                           format_max: &str, flags: SliderFlags) -> bool {
        let f_lo = if format.is_empty() { "%d" } else { format };
        let f_hi = if format_max.is_empty() { f_lo } else { format_max };
        let mut v = [*v_lo, *v_hi];
        let mut changed = false;
        self.push_id(label);
        let sp = self.style.item_inner_spacing.x;
        let each = maxf(1.0, ((self.calc_item_width() - sp) * 0.5).floor());
        self.set_next_item_width(each);
        let hi0 = if mx > mn { mx.min(v[1]) } else { v[1] };
        changed |= self.drag_int_with("##min", &mut v[0], speed, mn, hi0, f_lo, flags | SliderFlags::ALWAYS_CLAMP);
        self.same_line_with(0.0, sp);
        self.set_next_item_width(each);
        let lo1 = mn.max(v[0]);
        changed |= self.drag_int_with("##max", &mut v[1], speed, lo1, if mx > mn { mx } else { 0x7FFF_FFFF }, f_hi, flags | SliderFlags::ALWAYS_CLAMP);
        self.pop_id();
        let vis = visible_label(label);
        if !vis.is_empty() {
            self.same_line_with(0.0, sp);
            self.text_unformatted(vis);
        }
        if changed {
            *v_lo = v[0];
            *v_hi = v[0].max(v[1]);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::flags::Cond;
    use crate::core::input_types::{Event, ModFlags};

    fn run(ctx: &mut Context, events: &[Event], f: &mut dyn FnMut(&mut Context)) {
        ctx.feed_events(events);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 300.0));
        if ctx.begin("S") {
            f(ctx);
        }
        ctx.end();
        ctx.render();
    }

    #[test]
    fn value_mapping() {
        assert_eq!(value_to_t(5.0f32, 0.0, 10.0, false), 0.5);
        assert_eq!(value_to_t(5.0f32, 10.0, 0.0, false), 0.0);
        assert!((value_to_t(10.0f32, 1.0, 100.0, true) - 0.5).abs() < 1e-6);
        assert_eq!(t_to_value(0.5, 0i32, 10, false), 5);
        assert_eq!(t_to_value(0.26, 0i32, 10, false), 3);
        assert_eq!(t_to_value(1.0, 0u8, 255, false), 255);
        assert_eq!(t_to_value(0.5, 0.0f32, f32::NAN, false), 0.0); // NaN bounds never panic
        assert!((t_to_value(0.5, 1.0f64, 100.0, true) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn dragging_a_slider_sets_the_value() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut v = 0.0f32;
        let mut frame = Rect::default();
        run(&mut ctx, &[], &mut |c| {
            c.slider_float_with("V", &mut v, 0.0, 100.0, "%.1f", SliderFlags::NONE);
            frame = c.item_state.last_item_rect;
        });
        // Press at the right end: the value goes to the maximum.
        let p = Vec2::new(frame.max.x - 1.0, frame.center().y);
        run(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
            c.slider_float_with("V", &mut v, 0.0, 100.0, "%.1f", SliderFlags::NONE);
        });
        assert_eq!(v, 100.0);
        // Midpoint, rounded to the format's one decimal.
        let p = Vec2::new(frame.center().x, frame.center().y);
        run(&mut ctx, &[Event::make_mouse_move(p.x, p.y)], &mut |c| {
            c.slider_float_with("V", &mut v, 0.0, 100.0, "%.1f", SliderFlags::NONE);
        });
        assert!((v - 50.0).abs() < 0.11 && (v * 10.0).fract() == 0.0, "{v}");
        run(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| {
            c.slider_float_with("V", &mut v, 0.0, 100.0, "%.1f", SliderFlags::NONE);
        });
    }

    #[test]
    fn drag_moves_by_speed_and_clamps() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut v = 5i32;
        let mut frame = Rect::default();
        run(&mut ctx, &[], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
            frame = c.item_state.last_item_rect;
        });
        let p = frame.center();
        run(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
        });
        // 3 px * 0.5 = 1.5 -> +1 now, the half is kept for the next move.
        run(&mut ctx, &[Event::make_mouse_move(p.x + 3.0, p.y)], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
        });
        assert_eq!(v, 6);
        run(&mut ctx, &[Event::make_mouse_move(p.x + 4.0, p.y)], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
        });
        assert_eq!(v, 7);
        run(&mut ctx, &[Event::make_mouse_move(p.x + 400.0, p.y)], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
        });
        assert_eq!(v, 10);
        run(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| {
            c.drag_int_with("D", &mut v, 0.5, 0, 10, "%d", SliderFlags::NONE);
        });
    }

    #[test]
    fn ctrl_click_types_a_value() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut v = 1u8;
        let mut frame = Rect::default();
        let f = |c: &mut Context, v: &mut u8| { c.slider_scalar("U", v, 0u8, 200u8); };
        run(&mut ctx, &[], &mut |c| {
            f(c, &mut v);
            frame = c.item_state.last_item_rect;
        });
        let p = frame.center();
        run(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_key(Key::LeftControl, true, ModFlags::CTRL),
                        Event::make_mouse_button(MouseButton::Left, true)], &mut |c| f(c, &mut v));
        assert_eq!(ctx.temp_input_id, hash_str("U", hash_str("S", Id::NONE)));
        run(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false), Event::make_key(Key::LeftControl, false, ModFlags::NONE)],
            &mut |c| f(c, &mut v));
        // The field selected everything: typing replaces it; Enter applies, clamped.
        run(&mut ctx, &[Event::make_char('2' as u32), Event::make_char('5' as u32), Event::make_char('0' as u32)], &mut |c| f(c, &mut v));
        run(&mut ctx, &[Event::make_key(Key::Enter, true, ModFlags::NONE)], &mut |c| f(c, &mut v));
        run(&mut ctx, &[Event::make_key(Key::Enter, false, ModFlags::NONE)], &mut |c| f(c, &mut v));
        assert_eq!(v, 200);
        assert_eq!(ctx.temp_input_id, Id::NONE);
    }
}
