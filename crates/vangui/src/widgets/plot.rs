//! XY plot, inline charts, array curve and gradient editors and timeline
//! rows — the 1.x vangui_plot / vangui_charts / vangui_curve_editor /
//! vangui_timeline helpers (port of `src/widgets/vg_plot.vg` and
//! `include/vangui/widgets/vg_plot.h`).
//!
//! ```ignore
//! if ctx.begin_plot("cpu", Vec2::new(0.0, 150.0), 0.0, N as f32, 0.0, 100.0) {
//!     ctx.plot_values("load", &history);
//!     ctx.plot_hline(80.0);
//!     ctx.end_plot();
//! }
//! ctx.sparkline("fps", &fps, Vec2::new(120.0, 24.0));
//! ctx.gauge("disk", 0.42, 36.0);
//! ```
//!
//! C++ → Rust: arrays with a count are slices; the in/out `count` of the
//! editors stays `&mut i32` with the slice length as the capacity
//! (`max_points`). Overloads that clash with the 2.0 widgets get their own
//! names: `bar_chart(id, values, size, color)` → [`Context::bar_chart_colored`],
//! `line_chart(id, values, size, v_min, v_max, color)` →
//! [`Context::line_chart_range`], `curve_editor(id, size, points, ...)` →
//! [`Context::curve_editor_points`]. `begin_timeline` writes the scrubbed
//! time back at once and remembers it for the playhead `end_timeline` draws.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::input_types::MouseButton;
use crate::core::math::{maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2, Vec4};
use crate::draw::draw_list::DrawFlags;
use crate::effects::COLOR_AUTO;
use crate::widgets::common::{cbuf, clampf_std, clampi};

/// A point of an array curve (`VgCurvePoint`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

impl CurvePoint {
    pub const fn new(x: f32, y: f32) -> CurvePoint { CurvePoint { x, y } }
}

/// A stop of a colour gradient (`VgGradientStop`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub t: f32,
    pub color: Vec4,
}

impl Default for GradientStop {
    fn default() -> Self { GradientStop { t: 0.0, color: Vec4::new(1.0, 1.0, 1.0, 1.0) } }
}

/// More samples than pixels gain nothing and cost time.
const PLT_MAX_POINTS: usize = 1 << 20;

fn plt_finite(v: f32) -> bool { v.is_finite() }

/// Data range of the finite values; a usable range even for empty / constant data.
fn plt_range(v: &[f32]) -> (f32, f32) {
    let (mut lo, mut hi) = (1e30f32, -1e30f32);
    for &x in v {
        if !plt_finite(x) { continue; }
        lo = minf(lo, x);
        hi = maxf(hi, x);
    }
    if lo > hi {
        lo = 0.0;
        hi = 1.0;
    }
    if hi - lo < 1e-6 { hi = lo + 1.0; }
    (lo, hi)
}

fn plt_unit(v: f32) -> f32 { if plt_finite(v) { clampf_std(v, 0.0, 1.0) } else { 0.0 } }

fn fmt_g3(v: f32) -> String { cbuf(&sprintf("%.3g", &[Arg::F(v as f64)]), 32).to_owned() }

/// `gradient_sample`: the colour at `t` in `[0, 1]`; stops need not be sorted.
pub fn gradient_sample(stops: &[GradientStop], t: f32) -> Vec4 {
    if stops.is_empty() { return Vec4::new(1.0, 1.0, 1.0, 1.0); }
    let t = plt_unit(t);
    // Nearest stop on each side (stops may be in any order).
    let (mut lo, mut hi) = (-1i32, -1i32);
    for (i, s) in stops.iter().enumerate() {
        if s.t <= t && (lo < 0 || s.t > stops[lo as usize].t) { lo = i as i32; }
        if s.t >= t && (hi < 0 || s.t < stops[hi as usize].t) { hi = i as i32; }
    }
    if lo < 0 { return stops[if hi < 0 { 0 } else { hi as usize }].color; }
    if hi < 0 { return stops[lo as usize].color; }
    let (a, b) = (stops[lo as usize], stops[hi as usize]);
    let span = b.t - a.t;
    let f = if span > 1e-9 { (t - a.t) / span } else { 0.0 };
    let (a, b) = (a.color, b.color);
    Vec4::new(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f, a.z + (b.z - a.z) * f, a.w + (b.w - a.w) * f)
}

/// `curve_value`: piecewise-linear sample, clamped to the end points.
pub fn curve_value(points: &[CurvePoint], x: f32) -> f32 {
    let count = points.len();
    if count == 0 { return 0.0; }
    if !plt_finite(x) || x <= points[0].x { return points[0].y; }
    if x >= points[count - 1].x { return points[count - 1].y; }
    for i in 1..count {
        if x <= points[i].x {
            let span = points[i].x - points[i - 1].x;
            let t = if span > 1e-9 { (x - points[i - 1].x) / span } else { 0.0 };
            return points[i - 1].y + (points[i].y - points[i - 1].y) * t;
        }
    }
    points[count - 1].y
}

impl Context {
    fn plt_color(&self, c: Color, fallback: StyleColor) -> Color { if c == COLOR_AUTO { self.style_color(fallback, 1.0) } else { c } }
    fn plt_dl(&self) -> Option<DrawTarget> { self.current_window.map(DrawTarget::Window) }

    /// Reserves layout space for a chart; None when there is no window.
    fn plt_reserve(&mut self, size: Vec2) -> Option<(Vec2, Vec2)> {
        self.current_window_for_items()?;
        let mn = self.get_cursor_screen_pos();
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !plt_finite(size.x) { size.x = maxf(self.get_content_region_avail().x, 1.0); }
        if size.y.is_nan() || size.y <= 0.0 || !plt_finite(size.y) { size.y = self.get_text_line_height() * 2.0; }
        size.x = minf(size.x, 16384.0);
        size.y = minf(size.y, 16384.0);
        let mx = Vec2::new(mn.x + size.x, mn.y + size.y);
        self.dummy(size);
        Some((mn, mx))
    }

    // -----------------------------------------------------------------------
    // XY plot
    // -----------------------------------------------------------------------

    /// Framed plot with a grid, min / max labels and a hover crosshair with a
    /// value readout (size.x <= 0 fills the width, size.y <= 0 = 140 px). One
    /// plot is active at a time; call [`end_plot`](Self::end_plot) when it returns true.
    pub fn begin_plot(&mut self, id: &str, size: Vec2, x_min: f32, x_max: f32, y_min: f32, y_max: f32) -> bool {
        self.enh().parity.plot.active = false;
        if self.current_window_for_items().is_none() { return false; }
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !plt_finite(size.x) { size.x = maxf(self.get_content_region_avail().x, 1.0); }
        if size.y.is_nan() || size.y <= 0.0 || !plt_finite(size.y) { size.y = 140.0; }
        size.x = minf(size.x, 16384.0);
        size.y = minf(size.y, 16384.0);
        let x_min = if plt_finite(x_min) { x_min } else { 0.0 };
        let y_min = if plt_finite(y_min) { y_min } else { 0.0 };
        let x_max = if !plt_finite(x_max) || x_max <= x_min { x_min + 1.0 } else { x_max };
        let y_max = if !plt_finite(y_max) || y_max <= y_min { y_min + 1.0 } else { y_max };

        let p0 = self.get_cursor_screen_pos();
        let p1 = Vec2::new(p0.x + size.x, p0.y + size.y);
        self.push_id(id);
        let _ = self.invisible_button("##plot", size, ButtonFlags::NONE);
        let hovered = self.is_item_hovered();
        self.pop_id();
        {
            let g = &mut self.enh().parity.plot;
            g.hovered = hovered;
            g.active = true;
            g.p0 = p0;
            g.p1 = p1;
            g.xmin = x_min;
            g.xmax = x_max;
            g.ymin = y_min;
            g.ymax = y_max;
            g.series = 0;
        }
        let Some(t) = self.plt_dl() else { return true };
        let (bg, grid, border, dis) = (
            self.style_color(StyleColor::FrameBg, 1.0),
            self.style_color(StyleColor::Separator, 1.0),
            self.style_color(StyleColor::Border, 1.0),
            self.style_color(StyleColor::TextDisabled, 1.0),
        );
        let lh = self.get_text_line_height();
        {
            let dl = self.dl(t);
            dl.add_rect_filled(p0, p1, bg);
            for i in 1..4 {
                let gx = p0.x + (p1.x - p0.x) * i as f32 / 4.0;
                let gy = p0.y + (p1.y - p0.y) * i as f32 / 4.0;
                dl.add_line(Vec2::new(gx, p0.y), Vec2::new(gx, p1.y), grid);
                dl.add_line(Vec2::new(p0.x, gy), Vec2::new(p1.x, gy), grid);
            }
            dl.add_rect(p0, p1, border);
        }
        self.dl_text(t, Vec2::new(p0.x + 3.0, p0.y + 2.0), dis, fmt_g3(y_max).as_bytes(), 0.0);
        self.dl_text(t, Vec2::new(p0.x + 3.0, p1.y - lh - 2.0), dis, fmt_g3(y_min).as_bytes(), 0.0);
        true
    }

    /// A horizontal line at `y` across the active plot (auto colour = disabled text).
    ///
    /// Uses `color = Color(0)`; [`plot_hline_with`](Self::plot_hline_with) takes every argument.
    pub fn plot_hline(&mut self, y: f32) { self.plot_hline_with(y, Color(0)) }
    /// [`plot_hline`](Self::plot_hline) with every argument.
    ///
    /// A horizontal line at `y` across the active plot (auto colour = disabled text).
    pub fn plot_hline_with(&mut self, y: f32, color: Color) {
        let g = self.enh().parity.plot;
        if !g.active || !plt_finite(y) || y < g.ymin || y > g.ymax { return; }
        let sy = g.p1.y - (y - g.ymin) / (g.ymax - g.ymin) * (g.p1.y - g.p0.y);
        let c = self.plt_color(color, StyleColor::TextDisabled);
        if let Some(t) = self.plt_dl() { self.dl(t).add_line(Vec2::new(g.p0.x, sy), Vec2::new(g.p1.x, sy), c); }
    }

    fn plt_series(&mut self, xs: Option<&[f32]>, ys: &[f32], color: Color) {
        let g = self.enh().parity.plot;
        let Some(t) = self.plt_dl() else { return };
        let c = self.plt_color(color, StyleColor::PlotLines);
        let map_x = |x: f32| g.p0.x + (x - g.xmin) / (g.xmax - g.xmin) * (g.p1.x - g.p0.x);
        let map_y = |y: f32| g.p1.y - (y - g.ymin) / (g.ymax - g.ymin) * (g.p1.y - g.p0.y);
        let count = ys.len().min(xs.map_or(usize::MAX, |x| x.len())).min(PLT_MAX_POINTS);
        let dl = self.dl(t);
        dl.push_clip_rect(Rect::new(g.p0, g.p1));
        dl.path_clear();
        for i in 0..count {
            let x = xs.map_or(i as f32, |x| x[i]);
            if !plt_finite(x) || !plt_finite(ys[i]) {
                // a gap: stroke what we have and start again
                dl.path_stroke_with(c, false, 1.8);
                continue;
            }
            dl.path_line_to(Vec2::new(map_x(x), map_y(ys[i])));
        }
        dl.path_stroke_with(c, false, 1.8);
        dl.pop_clip_rect();
        self.enh().parity.plot.series += 1;
    }

    /// A series at `(xs[i], ys[i])` in the active plot (count = the shorter slice).
    ///
    /// Uses `color = Color(0)`; [`plot_xy_with`](Self::plot_xy_with) takes every argument.
    pub fn plot_xy(&mut self, _label: &str, xs: &[f32], ys: &[f32]) { self.plot_xy_with(_label, xs, ys, Color(0)) }
    /// [`plot_xy`](Self::plot_xy) with every argument.
    ///
    /// A series at `(xs[i], ys[i])` in the active plot (count = the shorter slice).
    pub fn plot_xy_with(&mut self, _label: &str, xs: &[f32], ys: &[f32], color: Color) {
        let n = xs.len().min(ys.len());
        if !self.enh().parity.plot.active || n < 2 { return; }
        self.plt_series(Some(&xs[..n]), &ys[..n], color);
    }

    /// A series with x = index.
    ///
    /// Uses `color = Color(0)`; [`plot_values_with`](Self::plot_values_with) takes every argument.
    pub fn plot_values(&mut self, _label: &str, values: &[f32]) { self.plot_values_with(_label, values, Color(0)) }
    /// [`plot_values`](Self::plot_values) with every argument.
    ///
    /// A series with x = index.
    pub fn plot_values_with(&mut self, _label: &str, values: &[f32], color: Color) {
        if !self.enh().parity.plot.active || values.len() < 2 { return; }
        self.plt_series(None, values, color);
    }

    pub fn end_plot(&mut self) {
        let g = self.enh().parity.plot;
        if !g.active { return; }
        if g.hovered {
            if let Some(t) = self.plt_dl() {
                let m = self.get_mouse_pos();
                let cc = self.style_color(StyleColor::Text, 1.0);
                let lh = self.get_text_line_height();
                self.dl(t).add_line_with(Vec2::new(m.x, g.p0.y), Vec2::new(m.x, g.p1.y), cc, 0.7);
                self.dl(t).add_line_with(Vec2::new(g.p0.x, m.y), Vec2::new(g.p1.x, m.y), cc, 0.7);
                let dx = g.xmin + (m.x - g.p0.x) / (g.p1.x - g.p0.x) * (g.xmax - g.xmin);
                let dy = g.ymin + (g.p1.y - m.y) / (g.p1.y - g.p0.y) * (g.ymax - g.ymin);
                let rb = sprintf("%.3g, %.3g", &[Arg::F(dx as f64), Arg::F(dy as f64)]);
                self.dl_text(t, Vec2::new(m.x + 6.0, m.y - lh - 2.0), cc, cbuf(&rb, 48).as_bytes(), 0.0);
            }
        }
        self.enh().parity.plot.active = false;
    }

    // -----------------------------------------------------------------------
    // Inline charts
    // -----------------------------------------------------------------------

    /// Minimal line trace, auto-scaled to the data range.
    ///
    /// Uses `color = Color(0)`; [`sparkline_with`](Self::sparkline_with) takes every argument.
    pub fn sparkline(&mut self, _id: &str, values: &[f32], size: Vec2) { self.sparkline_with(_id, values, size, Color(0)) }
    /// [`sparkline`](Self::sparkline) with every argument.
    ///
    /// Minimal line trace, auto-scaled to the data range.
    pub fn sparkline_with(&mut self, _id: &str, values: &[f32], size: Vec2, color: Color) {
        let Some((mn, mx)) = self.plt_reserve(size) else { return };
        if values.len() < 2 { return; }
        let count = values.len().min(PLT_MAX_POINTS);
        let values = &values[..count];
        let (lo, hi) = plt_range(values);
        let Some(t) = self.plt_dl() else { return };
        let (w, h) = (mx.x - mn.x, mx.y - mn.y);
        let c = self.plt_color(color, StyleColor::PlotLines);
        let dl = self.dl(t);
        dl.path_clear();
        for (i, &v) in values.iter().enumerate() {
            if !plt_finite(v) {
                dl.path_stroke_with(c, false, 1.5);
                continue;
            }
            let x = mn.x + w * i as f32 / (count - 1) as f32;
            dl.path_line_to(Vec2::new(x, mx.y - h * (v - lo) / (hi - lo)));
        }
        dl.path_stroke_with(c, false, 1.5);
    }

    /// Bars growing from a zero baseline (1.x BarChart; C++ `bar_chart(id,
    /// values, count, size, color)`; the 2.0 bar chart is [`Context::bar_chart`]).
    pub fn bar_chart_colored(&mut self, _id: &str, values: &[f32], size: Vec2, color: Color) {
        if values.is_empty() { return; }
        let Some((mn, mx)) = self.plt_reserve(size) else { return };
        let count = values.len().min(1 << 16);
        let values = &values[..count];
        let (mut lo, hi) = plt_range(values);
        if lo > 0.0 { lo = 0.0; } // bars grow from a zero baseline
        let Some(t) = self.plt_dl() else { return };
        let (w, h) = (mx.x - mn.x, mx.y - mn.y);
        let bw = w / count as f32;
        let col = self.plt_color(color, StyleColor::PlotHistogram);
        let dl = self.dl(t);
        for (i, &v) in values.iter().enumerate() {
            if !plt_finite(v) { continue; }
            let x0 = mn.x + bw * i as f32 + 1.0;
            let x1 = maxf(mn.x + bw * (i + 1) as f32 - 1.0, x0 + 1.0);
            let y = mx.y - h * (v - lo) / (hi - lo);
            dl.add_rect_filled_with(Vec2::new(x0, y), Vec2::new(x1, mx.y), col, 1.0, DrawFlags::NONE);
        }
    }

    /// Framed line with an explicit range (auto when v_max <= v_min) (C++
    /// `line_chart(id, values, count, size, v_min, v_max, color)`).
    pub fn line_chart_range(&mut self, _id: &str, values: &[f32], size: Vec2, v_min: f32, v_max: f32, color: Color) {
        if values.len() < 2 { return; }
        let Some((mn, mx)) = self.plt_reserve(size) else { return };
        let count = values.len().min(PLT_MAX_POINTS);
        let values = &values[..count];
        let (lo, hi) = if !plt_finite(v_min) || !plt_finite(v_max) || v_max <= v_min { plt_range(values) } else { (v_min, v_max) };
        let Some(t) = self.plt_dl() else { return };
        let border = self.style_color(StyleColor::Border, 1.0);
        let c = self.plt_color(color, StyleColor::PlotLines);
        let (w, h) = (mx.x - mn.x, mx.y - mn.y);
        let dl = self.dl(t);
        dl.add_rect_with(mn, mx, border, 2.0, 1.0, DrawFlags::NONE);
        dl.path_clear();
        for (i, &v) in values.iter().enumerate() {
            if !plt_finite(v) {
                dl.path_stroke_with(c, false, 1.5);
                continue;
            }
            let x = mn.x + w * i as f32 / (count - 1) as f32;
            dl.path_line_to(Vec2::new(x, mx.y - h * plt_unit((v - lo) / (hi - lo))));
        }
        dl.path_stroke_with(c, false, 1.5);
    }

    /// Radial gauge for a 0..1 fraction (270° sweep) with the percentage, or
    /// `center_label`, in the middle.
    ///
    /// Uses `center_label = None`, `color = Color(0)`; [`gauge_with`](Self::gauge_with) takes every argument.
    pub fn gauge(&mut self, _id: &str, fraction: f32, radius: f32) { self.gauge_with(_id, fraction, radius, None, Color(0)) }
    /// [`gauge`](Self::gauge) with every argument.
    ///
    /// Radial gauge for a 0..1 fraction (270° sweep) with the percentage, or
    /// `center_label`, in the middle.
    pub fn gauge_with(&mut self, _id: &str, fraction: f32, radius: f32, center_label: Option<&str>, color: Color) {
        let fraction = plt_unit(fraction);
        let mut radius = radius;
        if !plt_finite(radius) || radius < 4.0 { radius = 4.0; }
        radius = minf(radius, 4096.0);
        let Some((mn, _)) = self.plt_reserve(Vec2::new(radius * 2.0, radius * 2.0)) else { return };
        let Some(t) = self.plt_dl() else { return };
        let c = Vec2::new(mn.x + radius, mn.y + radius);
        let a0 = 2.3561945f32; // 135 degrees
        let sweep = 4.712389f32; // 270 degrees
        let thick = radius * 0.16;
        let (track, fill, text) = (
            self.style_color(StyleColor::FrameBg, 1.0),
            self.plt_color(color, StyleColor::PlotHistogram),
            self.style_color(StyleColor::Text, 1.0),
        );
        {
            let dl = self.dl(t);
            dl.path_clear();
            dl.path_arc_to_with(c, radius - thick, a0, a0 + sweep, 48);
            dl.path_stroke_with(track, false, thick);
            if fraction > 0.0 {
                dl.path_arc_to_with(c, radius - thick, a0, a0 + sweep * fraction, 48);
                dl.path_stroke_with(fill, false, thick);
            }
        }
        let buf;
        let label = match center_label {
            Some(l) => l,
            None => {
                buf = cbuf(&sprintf("%d%%", &[Arg::I((fraction * 100.0 + 0.5) as i32 as i64)]), 16).to_owned();
                &buf
            }
        };
        let ts = self.calc_text_size_with(label, false, -1.0);
        self.dl_text(t, Vec2::new(c.x - ts.x * 0.5, c.y - ts.y * 0.5), text, label.as_bytes(), 0.0);
    }

    /// Horizontal strip, each value mapped cool (low) to warm (high).
    pub fn heat_strip(&mut self, _id: &str, values: &[f32], size: Vec2) {
        if values.is_empty() { return; }
        let Some((mn, mx)) = self.plt_reserve(size) else { return };
        let count = values.len().min(1 << 16);
        let values = &values[..count];
        let (lo, hi) = plt_range(values);
        let Some(t) = self.plt_dl() else { return };
        let w = (mx.x - mn.x) / count as f32;
        let dl = self.dl(t);
        for (i, &v) in values.iter().enumerate() {
            let f = plt_unit((v - lo) / (hi - lo));
            let col = Color::from_float(f, 1.0 - (f - 0.5).abs() * 2.0, 1.0 - f, 1.0);
            dl.add_rect_filled(Vec2::new(mn.x + w * i as f32, mn.y), Vec2::new(mn.x + w * (i + 1) as f32, mx.y), col);
        }
    }

    // -----------------------------------------------------------------------
    // Array curve editor
    // -----------------------------------------------------------------------

    /// Editable piecewise-linear curve over `points[..*count]` (capacity =
    /// `points.len()`), kept sorted by x. Double-click empty space adds a
    /// point, right-click a point removes it (two are always kept). Returns
    /// true the frame a point is added, moved or removed (C++ `curve_editor`
    /// over an array).
    #[allow(clippy::too_many_arguments)]
    pub fn curve_editor_points(&mut self, id: &str, size: Vec2, points: &mut [CurvePoint], count: &mut i32, x_min: f32, x_max: f32, y_min: f32,
                               y_max: f32, color: Color) -> bool {
        let max_points = points.len().min(i32::MAX as usize) as i32;
        if max_points < 2 || self.current_window_for_items().is_none() { return false; }
        *count = clampi(*count, 0, max_points);
        let x_min = if plt_finite(x_min) { x_min } else { 0.0 };
        let y_min = if plt_finite(y_min) { y_min } else { 0.0 };
        let x_max = if !plt_finite(x_max) || x_max <= x_min { x_min + 1.0 } else { x_max };
        let y_max = if !plt_finite(y_max) || y_max <= y_min { y_min + 1.0 } else { y_max };
        let mut changed = false;
        if *count < 2 {
            // an editor always has two end points
            points[0] = CurvePoint::new(x_min, y_min);
            points[1] = CurvePoint::new(x_max, y_max);
            *count = 2;
            changed = true;
        }
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !plt_finite(size.x) { size.x = maxf(self.get_content_region_avail().x, 1.0); }
        if size.y.is_nan() || size.y <= 0.0 || !plt_finite(size.y) { size.y = 140.0; }
        size.x = minf(size.x, 16384.0);
        size.y = minf(size.y, 16384.0);

        let p0 = self.get_cursor_screen_pos();
        let p1 = Vec2::new(p0.x + size.x, p0.y + size.y);
        let to_screen = |p: CurvePoint| Vec2::new(p0.x + (p.x - x_min) / (x_max - x_min) * size.x, p1.y - (p.y - y_min) / (y_max - y_min) * size.y);
        let from_screen = |s: Vec2| {
            CurvePoint::new(
                clampf_std(x_min + (s.x - p0.x) / size.x * (x_max - x_min), x_min, x_max),
                clampf_std(y_min + (p1.y - s.y) / size.y * (y_max - y_min), y_min, y_max),
            )
        };

        self.push_id(id);
        let Some(t) = self.plt_dl() else {
            self.pop_id();
            return changed;
        };
        let (bg, grid, border) = (self.style_color(StyleColor::FrameBg, 1.0), self.style_color(StyleColor::Separator, 1.0), self.style_color(StyleColor::Border, 1.0));
        {
            let dl = self.dl(t);
            dl.add_rect_filled(p0, p1, bg);
            for i in 1..4 {
                let gx = p0.x + size.x * i as f32 / 4.0;
                let gy = p0.y + size.y * i as f32 / 4.0;
                dl.add_line(Vec2::new(gx, p0.y), Vec2::new(gx, p1.y), grid);
                dl.add_line(Vec2::new(p0.x, gy), Vec2::new(p1.x, gy), grid);
            }
            dl.add_rect(p0, p1, border);
        }

        // Background: double-click adds a point.
        let _ = self.invisible_button("##bg", size, ButtonFlags::NONE);
        let after = self.get_cursor_screen_pos();
        if self.is_item_hovered() && self.is_mouse_double_clicked(MouseButton::Left) && *count < max_points {
            let np = from_screen(self.get_mouse_pos());
            let n = *count as usize;
            let at = points[..n].iter().position(|p| p.x > np.x).unwrap_or(n);
            let mut i = n;
            while i > at {
                points[i] = points[i - 1];
                i -= 1;
            }
            points[at] = np;
            *count += 1;
            changed = true;
        }

        let line = self.plt_color(color, StyleColor::PlotLines);
        {
            let dl = self.dl(t);
            dl.push_clip_rect(Rect::new(p0, p1));
            dl.path_clear();
            for p in &points[..*count as usize] { dl.path_line_to(to_screen(*p)); }
            dl.path_stroke_with(line, false, 1.8);
            dl.pop_clip_rect();
        }

        // Points: drag to move (kept between the neighbours), right-click removes.
        let r = 5.0f32;
        let mut remove = -1i32;
        let text = self.style_color(StyleColor::Text, 1.0);
        let mut i = 0i32;
        while i < *count {
            let iu = i as usize;
            let s = to_screen(points[iu]);
            self.push_id_int(i);
            self.set_cursor_screen_pos(Vec2::new(s.x - r - 2.0, s.y - r - 2.0));
            let _ = self.invisible_button("##pt", Vec2::new((r + 2.0) * 2.0, (r + 2.0) * 2.0), ButtonFlags::NONE);
            let hot = self.is_item_hovered();
            let held = self.is_item_active();
            if held {
                let mut np = from_screen(self.get_mouse_pos());
                let left = if i > 0 { points[iu - 1].x } else { x_min };
                let right = if i + 1 < *count { points[iu + 1].x } else { x_max };
                np.x = clampf_std(np.x, left, right);
                if np.x != points[iu].x || np.y != points[iu].y {
                    points[iu] = np;
                    changed = true;
                }
            }
            if hot && self.is_mouse_clicked(MouseButton::Right) && *count > 2 { remove = i; }
            let c = to_screen(points[iu]);
            self.dl(t).add_circle_filled(c, if held { r + 1.0 } else { r }, if hot || held { text } else { line });
            self.pop_id();
            i += 1;
        }
        if remove >= 0 {
            let mut i = remove as usize;
            while i + 1 < *count as usize {
                points[i] = points[i + 1];
                i += 1;
            }
            *count -= 1;
            changed = true;
        }
        self.set_cursor_screen_pos(after);
        self.pop_id();
        changed
    }

    // -----------------------------------------------------------------------
    // Gradients
    // -----------------------------------------------------------------------

    fn plt_draw_gradient(&mut self, t: DrawTarget, p0: Vec2, p1: Vec2, stops: &[GradientStop]) {
        let w = p1.x - p0.x;
        let slices = clampi((w / 3.0) as i32, 1, 512);
        let border = self.style_color(StyleColor::Border, 1.0);
        let dl = self.dl(t);
        for i in 0..slices {
            let t0 = i as f32 / slices as f32;
            let t1 = (i + 1) as f32 / slices as f32;
            let c = gradient_sample(stops, (t0 + t1) * 0.5);
            dl.add_rect_filled(Vec2::new(p0.x + w * t0, p0.y), Vec2::new(p0.x + w * t1 + 0.5, p1.y), Color::from_float(c.x, c.y, c.z, c.w));
        }
        dl.add_rect(p0, p1, border);
    }

    /// A gradient as a bar.
    pub fn gradient_bar(&mut self, _id: &str, size: Vec2, stops: &[GradientStop]) {
        let Some((mn, mx)) = self.plt_reserve(size) else { return };
        if let Some(t) = self.plt_dl() { self.plt_draw_gradient(t, mn, mx, stops); }
    }

    /// Editable colour gradient over `stops[..*count]` (capacity =
    /// `stops.len()`). Double-click the bar adds a stop, double-click a
    /// marker opens a colour picker, right-click a marker removes it (two kept).
    pub fn gradient_editor(&mut self, id: &str, size: Vec2, stops: &mut [GradientStop], count: &mut i32) -> bool {
        let max_stops = stops.len().min(i32::MAX as usize) as i32;
        if max_stops < 2 || self.current_window_for_items().is_none() { return false; }
        *count = clampi(*count, 0, max_stops);
        let mut changed = false;
        if *count < 2 {
            stops[0] = GradientStop { t: 0.0, color: Vec4::new(0.0, 0.0, 0.0, 1.0) };
            stops[1] = GradientStop { t: 1.0, color: Vec4::new(1.0, 1.0, 1.0, 1.0) };
            *count = 2;
            changed = true;
        }
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !plt_finite(size.x) { size.x = maxf(self.get_content_region_avail().x, 1.0); }
        if size.y.is_nan() || size.y <= 0.0 || !plt_finite(size.y) { size.y = self.get_text_line_height() * 1.5; }
        size.x = minf(size.x, 16384.0);
        size.y = minf(size.y, 16384.0);
        let marker_h = 10.0f32;

        self.push_id(id);
        let me = self.get_id("##gradient").0;
        let p0 = self.get_cursor_screen_pos();
        let p1 = Vec2::new(p0.x + size.x, p0.y + size.y);
        let Some(t) = self.plt_dl() else {
            self.pop_id();
            return changed;
        };
        let _ = self.invisible_button("##bar", size, ButtonFlags::NONE);
        if self.is_item_hovered() && self.is_mouse_double_clicked(MouseButton::Left) && *count < max_stops {
            let tt = plt_unit((self.get_mouse_pos().x - p0.x) / size.x);
            let n = *count as usize;
            stops[n] = GradientStop { t: tt, color: gradient_sample(&stops[..n], tt) };
            *count += 1;
            changed = true;
        }
        self.plt_draw_gradient(t, p0, p1, &stops[..*count as usize]);

        // Markers under the bar.
        let mut remove = -1i32;
        let (text, border) = (self.style_color(StyleColor::Text, 1.0), self.style_color(StyleColor::Border, 1.0));
        let mut i = 0i32;
        while i < *count {
            let iu = i as usize;
            stops[iu].t = plt_unit(stops[iu].t);
            let x = p0.x + stops[iu].t * size.x;
            self.push_id_int(i);
            self.set_cursor_screen_pos(Vec2::new(x - 6.0, p1.y));
            let _ = self.invisible_button("##stop", Vec2::new(12.0, marker_h + 2.0), ButtonFlags::NONE);
            let hot = self.is_item_hovered();
            let held = self.is_item_active();
            if held && self.get_mouse_drag_delta().x != 0.0 {
                let tt = plt_unit((self.get_mouse_pos().x - p0.x) / size.x);
                if tt != stops[iu].t {
                    stops[iu].t = tt;
                    changed = true;
                }
            }
            if hot && self.is_mouse_double_clicked(MouseButton::Left) {
                let ps = &mut self.enh().parity;
                ps.gradient_owner = me;
                ps.gradient_stop = i;
                self.open_popup("##stop_color");
            }
            if hot && self.is_mouse_clicked(MouseButton::Right) && *count > 2 { remove = i; }
            let c = stops[iu].color;
            let mx = p0.x + stops[iu].t * size.x;
            {
                let dl = self.dl(t);
                dl.add_triangle_filled(Vec2::new(mx, p1.y), Vec2::new(mx - 5.0, p1.y + marker_h), Vec2::new(mx + 5.0, p1.y + marker_h),
                                       Color::from_float(c.x, c.y, c.z, 1.0));
                dl.add_triangle(Vec2::new(mx, p1.y), Vec2::new(mx - 5.0, p1.y + marker_h), Vec2::new(mx + 5.0, p1.y + marker_h),
                                if hot || held { text } else { border });
            }
            if self.begin_popup("##stop_color") {
                let (owner, stop) = (self.enh().parity.gradient_owner, self.enh().parity.gradient_stop);
                if owner == me && stop == i {
                    let mut col = [stops[iu].color.x, stops[iu].color.y, stops[iu].color.z, stops[iu].color.w];
                    if self.color_picker4("##pick", &mut col) {
                        stops[iu].color = Vec4::new(col[0], col[1], col[2], col[3]);
                        changed = true;
                    }
                }
                self.end_popup();
            }
            self.pop_id();
            i += 1;
        }
        if remove >= 0 {
            let mut i = remove as usize;
            while i + 1 < *count as usize {
                stops[i] = stops[i + 1];
                i += 1;
            }
            *count -= 1;
            let ps = &mut self.enh().parity;
            if ps.gradient_owner == me { ps.gradient_stop = -1; }
            changed = true;
        }
        self.set_cursor_screen_pos(Vec2::new(p0.x, p1.y + marker_h + 2.0));
        self.dummy(Vec2::new(size.x, 0.0));
        self.pop_id();
        changed
    }

    // -----------------------------------------------------------------------
    // Timeline rows
    // -----------------------------------------------------------------------

    /// Ruler + playhead; `current_time` is scrubbed by dragging the ruler
    /// (written at once). Call [`end_timeline`](Self::end_timeline) when it returns true.
    pub fn begin_timeline(&mut self, id: &str, size: Vec2, t_min: f32, t_max: f32, current_time: Option<&mut f32>) -> bool {
        self.enh().parity.timeline.active = false;
        if self.current_window_for_items().is_none() { return false; }
        let mut size = size;
        if size.x.is_nan() || size.x <= 0.0 || !plt_finite(size.x) { size.x = maxf(self.get_content_region_avail().x, 1.0); }
        size.x = minf(size.x, 16384.0);
        let t_min = if plt_finite(t_min) { t_min } else { 0.0 };
        let t_max = if !plt_finite(t_max) || t_max <= t_min { t_min + 1.0 } else { t_max };
        let line_h = self.get_text_line_height() + 6.0;
        let label_w = minf(110.0, size.x * 0.3);

        self.push_id(id);
        let p0 = self.get_cursor_screen_pos();
        let ruler0 = Vec2::new(p0.x + label_w, p0.y);
        let ruler1 = Vec2::new(p0.x + size.x, p0.y + line_h);
        let Some(t) = self.plt_dl() else { return false };
        let (bg, tick) = (self.style_color(StyleColor::FrameBg, 1.0), self.style_color(StyleColor::TextDisabled, 1.0));
        self.dl(t).add_rect_filled(ruler0, ruler1, bg);
        for i in 0..=4 {
            let f = i as f32 / 4.0;
            let x = ruler0.x + (ruler1.x - ruler0.x) * f;
            self.dl(t).add_line(Vec2::new(x, ruler0.y + line_h * 0.5), Vec2::new(x, ruler1.y), tick);
            let lb = cbuf(&sprintf("%.3g", &[Arg::F((t_min + (t_max - t_min) * f) as f64)]), 24).to_owned();
            if i < 4 { self.dl_text(t, Vec2::new(x + 3.0, ruler0.y + 2.0), tick, lb.as_bytes(), 0.0); }
        }
        // Scrub by dragging the ruler.
        self.set_cursor_screen_pos(ruler0);
        let _ = self.invisible_button("##ruler", Vec2::new(maxf(ruler1.x - ruler0.x, 1.0), line_h), ButtonFlags::NONE);
        let mut changed = false;
        let mut current = None;
        if let Some(ct) = current_time {
            if self.is_item_active() {
                let tt = t_min + plt_unit((self.get_mouse_pos().x - ruler0.x) / maxf(ruler1.x - ruler0.x, 1.0)) * (t_max - t_min);
                if tt != *ct {
                    *ct = tt;
                    changed = true;
                }
            }
            current = Some(*ct);
        }
        {
            let tl = &mut self.enh().parity.timeline;
            tl.changed = changed;
            tl.active = true;
            tl.p0 = ruler0;
            tl.p1 = ruler1;
            tl.t_min = t_min;
            tl.t_max = t_max;
            tl.current = current;
            tl.label_w = label_w;
            tl.row_h = line_h;
            tl.row_y = ruler1.y;
            tl.track = 0;
        }
        self.set_cursor_screen_pos(Vec2::new(p0.x, ruler1.y));
        true
    }

    /// One row of keyframes over `keys[..*count]` (capacity = `keys.len()`;
    /// times in [t_min, t_max]). Drag a key to move it, double-click the row
    /// to add one, right-click a key to remove it. True on change.
    pub fn timeline_track(&mut self, name: &str, keys: &mut [f32], count: &mut i32) -> bool {
        let tl = self.enh().parity.timeline;
        let max_keys = keys.len().min(i32::MAX as usize) as i32;
        if !tl.active || max_keys < 1 { return false; }
        *count = clampi(*count, 0, max_keys);
        let (x0, x1) = (tl.p0.x, tl.p1.x);
        let w = maxf(x1 - x0, 1.0);
        let y0 = tl.row_y;
        let y1 = y0 + tl.row_h;
        let Some(t) = self.plt_dl() else { return false };
        let mut changed = false;

        self.push_id_int(tl.track);
        let (text, half_bg, sep, hist) = (
            self.style_color(StyleColor::Text, 1.0),
            self.style_color(StyleColor::FrameBg, 0.5),
            self.style_color(StyleColor::Separator, 1.0),
            self.style_color(StyleColor::PlotHistogram, 1.0),
        );
        self.dl_text(t, Vec2::new(x0 - tl.label_w + 2.0, y0 + 3.0), text, name.as_bytes(), 0.0);
        if tl.track % 2 != 0 { self.dl(t).add_rect_filled(Vec2::new(x0, y0), Vec2::new(x1, y1), half_bg); }
        self.dl(t).add_line(Vec2::new(x0, y1), Vec2::new(x1, y1), sep);

        self.set_cursor_screen_pos(Vec2::new(x0, y0));
        let _ = self.invisible_button("##row", Vec2::new(w, tl.row_h), ButtonFlags::NONE);
        if self.is_item_hovered() && self.is_mouse_double_clicked(MouseButton::Left) && *count < max_keys {
            keys[*count as usize] = tl.t_min + plt_unit((self.get_mouse_pos().x - x0) / w) * (tl.t_max - tl.t_min);
            *count += 1;
            changed = true;
        }
        let mut remove = -1i32;
        let r = minf(5.0, tl.row_h * 0.35);
        let mut i = 0i32;
        while i < *count {
            let iu = i as usize;
            if !plt_finite(keys[iu]) { keys[iu] = tl.t_min; }
            keys[iu] = clampf_std(keys[iu], tl.t_min, tl.t_max);
            let kx = x0 + (keys[iu] - tl.t_min) / (tl.t_max - tl.t_min) * w;
            let ky = (y0 + y1) * 0.5;
            self.push_id_int(i);
            self.set_cursor_screen_pos(Vec2::new(kx - r - 2.0, y0));
            let _ = self.invisible_button("##key", Vec2::new((r + 2.0) * 2.0, tl.row_h), ButtonFlags::NONE);
            let hot = self.is_item_hovered();
            let held = self.is_item_active();
            if held && self.get_mouse_drag_delta().x != 0.0 {
                let tt = tl.t_min + plt_unit((self.get_mouse_pos().x - x0) / w) * (tl.t_max - tl.t_min);
                if tt != keys[iu] {
                    keys[iu] = tt;
                    changed = true;
                }
            }
            if hot && self.is_mouse_clicked(MouseButton::Right) { remove = i; }
            let dx = x0 + (keys[iu] - tl.t_min) / (tl.t_max - tl.t_min) * w;
            let col = if hot || held { text } else { hist };
            self.dl(t).add_quad_filled(Vec2::new(dx, ky - r), Vec2::new(dx + r, ky), Vec2::new(dx, ky + r), Vec2::new(dx - r, ky), col);
            self.pop_id();
            i += 1;
        }
        if remove >= 0 {
            let mut i = remove as usize;
            while i + 1 < *count as usize {
                keys[i] = keys[i + 1];
                i += 1;
            }
            *count -= 1;
            changed = true;
        }
        self.pop_id();
        let tl = &mut self.enh().parity.timeline;
        tl.row_y = y1;
        tl.track += 1;
        tl.changed = tl.changed || changed;
        changed
    }

    pub fn end_timeline(&mut self) {
        let tl = self.enh().parity.timeline;
        if !tl.active { return; }
        if let Some(t) = self.plt_dl() {
            if let Some(cur) = tl.current.filter(|c| plt_finite(*c)) {
                let tt = clampf_std(cur, tl.t_min, tl.t_max);
                let x = tl.p0.x + (tt - tl.t_min) / (tl.t_max - tl.t_min) * (tl.p1.x - tl.p0.x);
                let head = self.style_color(StyleColor::SliderGrabActive, 1.0);
                self.dl(t).add_line_with(Vec2::new(x, tl.p0.y), Vec2::new(x, tl.row_y), head, 1.5);
                self.dl(t).add_triangle_filled(Vec2::new(x - 5.0, tl.p0.y), Vec2::new(x + 5.0, tl.p0.y), Vec2::new(x, tl.p0.y + 7.0), head);
            }
            let border = self.style_color(StyleColor::Border, 1.0);
            self.dl(t).add_rect(Vec2::new(tl.p0.x - tl.label_w, tl.p0.y), Vec2::new(tl.p1.x, tl.row_y), border);
        }
        self.set_cursor_screen_pos(Vec2::new(tl.p0.x - tl.label_w, tl.row_y));
        self.dummy(Vec2::new(tl.p1.x - tl.p0.x + tl.label_w, 2.0));
        let st = &mut self.enh().parity.timeline;
        st.active = false;
        st.current = None;
        self.pop_id();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    #[test]
    fn samplers() {
        let pts = [CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 2.0), CurvePoint::new(2.0, 2.0)];
        assert_eq!(curve_value(&pts, -1.0), 0.0);
        assert_eq!(curve_value(&pts, 0.5), 1.0);
        assert_eq!(curve_value(&pts, 9.0), 2.0);
        assert_eq!(curve_value(&[], 0.5), 0.0);
        let stops = [GradientStop { t: 1.0, color: Vec4::new(1.0, 1.0, 1.0, 1.0) }, GradientStop { t: 0.0, color: Vec4::new(0.0, 0.0, 0.0, 1.0) }];
        assert_eq!(gradient_sample(&stops, 0.25), Vec4::new(0.25, 0.25, 0.25, 1.0));
        assert_eq!(gradient_sample(&[], 0.25), Vec4::new(1.0, 1.0, 1.0, 1.0));
        assert_eq!(plt_range(&[f32::NAN]), (0.0, 1.0));
        assert_eq!(plt_range(&[3.0, 3.0]), (3.0, 4.0));
    }

    #[test]
    fn plot_charts_editors_and_timeline() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 900.0));
        let mut pts = [CurvePoint::default(); 8];
        let mut n_pts = 0;
        let mut stops = [GradientStop::default(); 4];
        let mut n_stops = 0;
        let mut keys = [0.25f32, 0.0, 0.0];
        let mut n_keys = 1;
        let mut now = 0.5f32;
        let mut ruler = Vec2::ZERO;
        for frame in 0..3 {
            if frame == 1 {
                ctx.feed_event(Event::make_mouse_move(ruler.x + 1.0, ruler.y + 2.0));
            }
            if frame == 2 {
                ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
            }
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(600.0, 880.0));
            ctx.begin("plots");
            assert!(ctx.begin_plot("cpu", Vec2::new(0.0, 100.0), 0.0, 4.0, 0.0, 10.0));
            ctx.plot_values("load", &[1.0, 5.0, f32::NAN, 7.0, 2.0]);
            ctx.plot_xy_with("xy", &[0.0, 2.0, 4.0], &[1.0, 9.0, 3.0], Color::rgb(255, 0, 0));
            ctx.plot_hline(8.0);
            ctx.end_plot();
            ctx.sparkline("s", &[1.0, 2.0, 1.5], Vec2::new(100.0, 20.0));
            ctx.bar_chart_colored("b", &[1.0, -1.0, 2.0], Vec2::new(100.0, 30.0), COLOR_AUTO);
            ctx.line_chart_range("l", &[0.0, 1.0], Vec2::new(100.0, 30.0), 0.0, 0.0, COLOR_AUTO);
            ctx.gauge("g", 0.42, 24.0);
            ctx.heat_strip("h", &[0.0, 0.5, 1.0], Vec2::new(90.0, 10.0));
            ctx.curve_editor_points("c", Vec2::new(200.0, 80.0), &mut pts, &mut n_pts, 0.0, 1.0, 0.0, 1.0, COLOR_AUTO);
            ctx.gradient_editor("grad", Vec2::new(200.0, 0.0), &mut stops, &mut n_stops);
            ctx.gradient_bar("gb", Vec2::new(100.0, 10.0), &stops[..n_stops as usize]);
            ruler = ctx.get_cursor_screen_pos() + Vec2::new(minf(110.0, ctx.get_content_region_avail().x * 0.3), 0.0);
            assert!(ctx.begin_timeline("tl", Vec2::ZERO, 0.0, 10.0, Some(&mut now)));
            ctx.timeline_track("pos", &mut keys, &mut n_keys);
            ctx.end_timeline();
            ctx.end();
            ctx.render();
        }
        assert_eq!(n_pts, 2, "two end points are made");
        assert_eq!(pts[1], CurvePoint::new(1.0, 1.0));
        assert_eq!(n_stops, 2);
        assert!(now < 0.1, "dragging the ruler's left end scrubs to the start: {now}");
        assert_eq!(n_keys, 1);
        assert!(!ctx.enh().parity.plot.active && !ctx.enh().parity.timeline.active);
    }
}
