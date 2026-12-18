//! Bar, pie, scatter and animated line charts (port of
//! `src/widgets/vg_charts.vg` and `include/vangui/widgets/vg_charts.h`).
//!
//! C++ → Rust: `const f32* values, i32 count` → `&[f32]`; `const VgVec2*
//! points, i32 count` → `&[Vec2]`.

use crate::core::context::{Context, DrawTarget};
use crate::core::math::{maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::{DrawFlags, DrawList};
use crate::text::layout::visible_label;
use crate::widgets::common::{cbuf, clampf_std};

/// HSV to a colour (hue wraps), as the chart palette uses it.
fn hue_color(hue: f32, saturation: f32, value: f32) -> Color {
    let hue = hue - hue.floor();
    let h = hue * 6.0;
    let sector = h.floor() as i32;
    let f = h - sector as f32;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * f);
    let t = value * (1.0 - saturation * (1.0 - f));
    match sector % 6 {
        0 => Color::from_float(value, t, p, 1.0),
        1 => Color::from_float(q, value, p, 1.0),
        2 => Color::from_float(p, value, t, 1.0),
        3 => Color::from_float(p, q, value, 1.0),
        4 => Color::from_float(t, p, value, 1.0),
        _ => Color::from_float(value, p, q, 1.0),
    }
}

impl Context {
    /// Reserves the chart area at the cursor (width 0 = item width, height 0 = `default_height`).
    fn reserve_chart(&mut self, size: Vec2, default_height: f32) -> Rect {
        let Some(w) = self.current_window_for_items() else { return Rect::default() };
        let mut size = size;
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = default_height; }
        let origin = self.win(w).cursor;
        self.dummy(size);
        Rect::new(origin, Vec2::new(origin.x + size.x, origin.y + size.y))
    }

    fn chart_frame(&mut self, t: DrawTarget, bb: Rect) {
        let (bg, sep, r) = (self.style_color(StyleColor::ChildBg, 1.0), self.style_color(StyleColor::Separator, 1.0), self.style.child_rounding);
        let dl: &mut DrawList = self.dl(t);
        dl.add_rect_filled_with(bb.min, bb.max, bg, r, DrawFlags::NONE);
        for i in 1..4 {
            let y = bb.min.y + bb.height() * i as f32 / 4.0;
            dl.add_line(Vec2::new(bb.min.x + 6.0, y), Vec2::new(bb.max.x - 6.0, y), sep);
        }
    }

    /// Vertical bars (max_value <= 0 = the largest value). `label` is not drawn.
    ///
    /// Uses `size = Vec2::new(0.0, 120.0)`, `max_value = 0.0`; [`bar_chart_with`](Self::bar_chart_with) takes every argument.
    pub fn bar_chart(&mut self, _label: &str, values: &[f32]) { self.bar_chart_with(_label, values, Vec2::new(0.0, 120.0), 0.0) }
    /// [`bar_chart`](Self::bar_chart) with every argument.
    ///
    /// Vertical bars (max_value <= 0 = the largest value). `label` is not drawn.
    pub fn bar_chart_with(&mut self, _label: &str, values: &[f32], size: Vec2, max_value: f32) {
        if values.is_empty() { return; }
        let bb = self.reserve_chart(size, 120.0);
        if bb.width() <= 0.0 || bb.height() <= 0.0 { return; }
        let Some(w) = self.current_window_for_items() else { return };
        let t = DrawTarget::Window(w);
        self.chart_frame(t, bb);
        let count = values.len() as i32;
        let mut peak = max_value;
        if peak <= 0.0 {
            for &v in values { peak = maxf(peak, v); }
        }
        if peak <= 0.0 { peak = 1.0; }
        let inner_w = bb.width() - 12.0;
        let slot = inner_w / count as f32;
        let bar_w = maxf(slot * 0.65, 1.0);
        let col = self.style_color(StyleColor::PlotHistogram, 1.0);
        let rounding = minf(self.style.frame_rounding, 2.0);
        for (i, &v) in values.iter().enumerate() {
            let raw = clampf_std(v, 0.0, peak);
            let h = (raw / peak) * (bb.height() - 10.0);
            let x = bb.min.x + 6.0 + slot * i as f32 + (slot - bar_w) * 0.5;
            self.dl(t).add_rect_filled_with(Vec2::new(x, bb.max.y - 5.0 - h), Vec2::new(x + bar_w, bb.max.y - 5.0), col, rounding, DrawFlags::NONE);
        }
    }

    /// Pie with a legend of up to 12 entries. `label` is not drawn.
    ///
    /// Uses `size = Vec2::new(0.0, 140.0)`; [`pie_chart_with`](Self::pie_chart_with) takes every argument.
    pub fn pie_chart(&mut self, _label: &str, values: &[f32]) { self.pie_chart_with(_label, values, Vec2::new(0.0, 140.0)) }
    /// [`pie_chart`](Self::pie_chart) with every argument.
    ///
    /// Pie with a legend of up to 12 entries. `label` is not drawn.
    pub fn pie_chart_with(&mut self, _label: &str, values: &[f32], size: Vec2) {
        if values.is_empty() { return; }
        let bb = self.reserve_chart(size, 140.0);
        if bb.width() <= 0.0 || bb.height() <= 0.0 { return; }
        let Some(w) = self.current_window_for_items() else { return };
        let t = DrawTarget::Window(w);
        let count = values.len() as i32;
        let mut total = 0.0f32;
        for &v in values { total += maxf(v, 0.0); }
        if total <= 0.0 { return; }

        let legend_w = minf(bb.width() * 0.45, 140.0);
        let plot = Rect::new(bb.min, Vec2::new(bb.max.x - legend_w, bb.max.y));
        let center = plot.center();
        let radius = maxf(minf(plot.width(), plot.height()) * 0.42, 2.0);

        #[allow(clippy::approx_constant)] // the C++ literal 1.5707963f: not FRAC_PI_2's bits
        let mut angle = -1.5707963f32;
        for (i, &v) in values.iter().enumerate() {
            let share = maxf(v, 0.0) / total;
            let sweep = share * std::f32::consts::TAU;
            let col = hue_color(i as f32 / count as f32, 0.55, 0.92);
            let steps = ((sweep / 0.15).ceil() as i32).max(2);
            let dl = self.dl(t);
            for s in 0..steps {
                let a0 = angle + sweep * s as f32 / steps as f32;
                let a1 = angle + sweep * (s + 1) as f32 / steps as f32;
                dl.add_triangle_filled(
                    center,
                    Vec2::new(center.x + a0.cos() * radius, center.y + a0.sin() * radius),
                    Vec2::new(center.x + a1.cos() * radius, center.y + a1.sin() * radius),
                    col,
                );
            }
            let mid = angle + sweep * 0.5;
            let dot = Vec2::new(center.x + mid.cos() * radius * 0.62, center.y + mid.sin() * radius * 0.62);
            dl.add_circle_filled(dot, 3.0, Color::rgba(0, 0, 0, 160));
            angle += sweep;
        }

        let lx = plot.max.x + 10.0;
        let text = self.style_color(StyleColor::Text, 1.0);
        for (i, &v) in values.iter().enumerate().take(12) {
            let y = bb.min.y + 8.0 + i as f32 * 16.0;
            let col = hue_color(i as f32 / count as f32, 0.55, 0.92);
            self.dl(t).add_rect_filled_with(Vec2::new(lx, y), Vec2::new(lx + 8.0, y + 8.0), col, 2.0, DrawFlags::NONE);
            let buf = sprintf("%d: %.0f%%", &[Arg::I(i as i64 + 1), Arg::F((maxf(v, 0.0) / total * 100.0) as f64)]);
            self.dl_text(t, Vec2::new(lx + 12.0, y), text, cbuf(&buf, 64).as_bytes(), 0.0);
        }
    }

    /// Scatter plot: `points.x` in `[0, 1]`; `points.y` within min/max (auto when max <= min).
    ///
    /// Uses `size = Vec2::new(0.0, 140.0)`, `min_value = 0.0`, `max_value = 0.0`; [`scatter_chart_with`](Self::scatter_chart_with) takes every argument.
    pub fn scatter_chart(&mut self, _label: &str, points: &[Vec2]) { self.scatter_chart_with(_label, points, Vec2::new(0.0, 140.0), 0.0, 0.0) }
    /// [`scatter_chart`](Self::scatter_chart) with every argument.
    ///
    /// Scatter plot: `points.x` in `[0, 1]`; `points.y` within min/max (auto when max <= min).
    pub fn scatter_chart_with(&mut self, _label: &str, points: &[Vec2], size: Vec2, min_value: f32, max_value: f32) {
        if points.is_empty() { return; }
        let bb = self.reserve_chart(size, 140.0);
        if bb.width() <= 0.0 || bb.height() <= 0.0 { return; }
        let Some(w) = self.current_window_for_items() else { return };
        let t = DrawTarget::Window(w);
        self.chart_frame(t, bb);
        let (mut lo, mut hi) = (min_value, max_value);
        if hi <= lo {
            lo = points[0].y;
            hi = points[0].y;
            for p in &points[1..] {
                lo = minf(lo, p.y);
                hi = maxf(hi, p.y);
            }
        }
        if hi - lo < 1e-5 {
            lo -= 1.0;
            hi += 1.0;
        }
        let inner_w = bb.width() - 12.0;
        let inner_h = bb.height() - 12.0;
        let col = self.style_color(StyleColor::PlotLinesHovered, 1.0);
        let dl = self.dl(t);
        for p in points {
            let u = clampf_std(p.x, 0.0, 1.0);
            let v = clampf_std((p.y - lo) / (hi - lo), 0.0, 1.0);
            dl.add_circle_filled_with(Vec2::new(bb.min.x + 6.0 + u * inner_w, bb.max.y - 6.0 - v * inner_h), 3.0, col, 10);
        }
    }

    /// Line chart whose points ease toward new values, with the visible label,
    /// a min/max legend and a hover readout. The full label keys the tween state.
    ///
    /// Uses `size = Vec2::new(0.0, 150.0)`, `animated = true`; [`line_chart_with`](Self::line_chart_with) takes every argument.
    pub fn line_chart(&mut self, label: &str, values: &[f32]) { self.line_chart_with(label, values, Vec2::new(0.0, 150.0), true) }
    /// [`line_chart`](Self::line_chart) with every argument.
    ///
    /// Line chart whose points ease toward new values, with the visible label,
    /// a min/max legend and a hover readout. The full label keys the tween state.
    pub fn line_chart_with(&mut self, label: &str, values: &[f32], size: Vec2, animated: bool) {
        if values.is_empty() { return; }
        let area = self.reserve_chart(size, 150.0);
        if area.width() <= 0.0 || area.height() <= 0.0 { return; }
        let Some(w) = self.current_window_for_items() else { return };
        let t = DrawTarget::Window(w);
        self.chart_frame(t, area);
        let count = values.len() as i32;
        let (frame, dt) = (self.frame_count, self.delta_time);
        let shown: Vec<f32> = {
            let tween = self.enh().chart_tweens.entry(label.to_owned()).or_default();
            tween.last_frame = frame;
            if tween.shown.len() != values.len() {
                tween.shown = values.to_vec();
            } else if animated {
                let blend = 1.0 - (-12.0 * dt).exp();
                for (s, &v) in tween.shown.iter_mut().zip(values) { *s += (v - *s) * blend; }
            } else {
                tween.shown.copy_from_slice(values);
            }
            tween.shown.clone()
        };

        let (mut low, mut high) = (shown[0], shown[0]);
        for &v in &shown {
            low = minf(low, v);
            high = maxf(high, v);
        }
        if high - low < 1e-5 {
            low -= 1.0;
            high += 1.0;
        }
        let inner_left = area.min.x + 10.0;
        let inner_right = area.max.x - 10.0;
        let inner_top = area.min.y + 26.0;
        let inner_bottom = area.max.y - 10.0;
        let width = maxf(inner_right - inner_left, 1.0);
        let height = maxf(inner_bottom - inner_top, 1.0);

        let points: Vec<Vec2> = (0..count)
            .map(|i| {
                let x = if count == 1 { inner_left } else { inner_left + width * i as f32 / (count - 1) as f32 };
                let y = inner_bottom - (shown[i as usize] - low) / (high - low) * height;
                Vec2::new(x, y)
            })
            .collect();
        let (lines, dots) = (self.style_color(StyleColor::PlotLines, 1.0), self.style_color(StyleColor::PlotLinesHovered, 1.0));
        self.dl(t).add_polyline_with(&points, lines, false, 1.5);
        for p in &points { self.dl(t).add_circle_filled_with(*p, 2.5, dots, 8); }

        let title = visible_label(label);
        let (text, dis) = (self.style_color(StyleColor::Text, 1.0), self.style_color(StyleColor::TextDisabled, 1.0));
        self.dl_text(t, Vec2::new(area.min.x + 8.0, area.min.y + 6.0), text, title.as_bytes(), 0.0);
        let legend = sprintf("min %.2f  max %.2f", &[Arg::F(low as f64), Arg::F(high as f64)]);
        self.dl_text(t, Vec2::new(area.max.x - 150.0, area.min.y + 6.0), dis, cbuf(&legend, 64).as_bytes(), 0.0);

        let mouse = self.input.mouse_pos;
        if area.contains(mouse) {
            let u = clampf_std((mouse.x - inner_left) / width, 0.0, 1.0);
            let index = if count == 1 { 0 } else { (u * (count - 1) as f32).round() as i32 };
            if (0..count).contains(&index) {
                let point = points[index as usize];
                let (sep, grab, popup) = (
                    self.style_color(StyleColor::Separator, 1.0),
                    self.style_color(StyleColor::SliderGrabActive, 1.0),
                    self.style_color(StyleColor::PopupBg, 1.0),
                );
                self.dl(t).add_line(Vec2::new(point.x, inner_top), Vec2::new(point.x, inner_bottom), sep);
                self.dl(t).add_circle_filled_with(point, 4.5, grab, 12);
                let readout = sprintf("%d: %.3f", &[Arg::I(index as i64), Arg::F(shown[index as usize] as f64)]);
                let readout = cbuf(&readout, 64);
                let text_width = self.calc_text_size(readout).x;
                let tx = clampf_std(point.x + 8.0, area.min.x + 4.0, area.max.x - text_width - 8.0);
                let ty = maxf(point.y - 24.0, area.min.y + 24.0);
                let fs = self.style.font_size;
                self.dl(t).add_rect_filled_with(Vec2::new(tx - 4.0, ty - 2.0), Vec2::new(tx + text_width + 4.0, ty + fs + 4.0), popup, 3.0, DrawFlags::NONE);
                self.dl_text(t, Vec2::new(tx, ty), text, readout.as_bytes(), 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    #[test]
    fn charts_draw_and_tween() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 800.0));
        let mut last = 0.0;
        for frame in 0..3 {
            if frame == 2 { ctx.feed_event(Event::make_mouse_move(100.0, 600.0)); }
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(500.0, 780.0));
            ctx.begin("charts");
            ctx.bar_chart_with("bars", &[1.0, 3.0, 2.0], Vec2::ZERO, 0.0);
            ctx.pie_chart_with("pie", &[1.0, 1.0, 2.0], Vec2::ZERO);
            ctx.scatter_chart_with("dots", &[Vec2::new(0.2, 1.0), Vec2::new(0.8, 4.0)], Vec2::ZERO, 0.0, 0.0);
            let target = if frame == 0 { [0.0, 1.0, 0.0] } else { [0.0, 2.0, 0.0] };
            ctx.line_chart_with("Load##lc", &target, Vec2::ZERO, true);
            last = ctx.enh().chart_tweens["Load##lc"].shown[1];
            ctx.end();
            ctx.render();
        }
        // Eased part of the way from 1 to 2 over two frames.
        assert!(last > 1.0 && last < 2.0, "shown = {last}");
        assert!(ctx.draw_data().total_vtx_count > 0);
        assert_eq!(hue_color(0.0, 0.0, 1.0), Color::rgb(255, 255, 255));
        assert_eq!(hue_color(1.0 / 3.0, 1.0, 1.0), Color::rgb(0, 255, 0));
    }
}
