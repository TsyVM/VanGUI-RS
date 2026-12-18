//! Loading and activity indicators (port of `src/widgets/vg_loading.vg`,
//! `src/widgets/vg_loading_kit.vg` and `include/vangui/widgets/vg_loading.h`).
//!
//! The 1.x loading kit (spinners, progress rings and bars, countdowns, busy
//! buttons, skeletons, loading overlays and the splash screen), built on the
//! animation clock, the vector stroker and the effects layer, plus the
//! original 2.0 indicators (loading_bar, circular_progress, skeleton_rect,
//! spinner_ring, bounce_dots, typing_indicator, pulse_dots).
//!
//! Every widget takes an id string; text after "##" is never drawn. Colour
//! parameters left at [`COLOR_AUTO`] pick the style default (text colour for
//! spinners, PlotHistogram — or [`LoadingStyle::accent`] — for progress fills,
//! FrameBg for tracks). Radius / thickness / size parameters of 0 derive from
//! the current font size, as in 1.x.
//!
//! C++ → Rust: the loading style (`get_loading_style()`) and the open loading
//! overlays are per context instead of process-wide / per thread; functions
//! that took a `VgDrawList*` take a [`DrawTarget`].

use std::rc::Rc;

use crate::anim::motion::{ease, mix_color, AnimParams, ColorSpace, Easing};
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{Cond, FocusedFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::math::{HALF_PI, TWO_PI};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::draw::draw_list::{DrawFlags, DrawList};
use crate::draw::vector::{stroke_arc, stroke_circle, stroke_line, stroke_path, Stroke, VectorCap, VectorJoin};
use crate::effects::draw::{fill_rect_gradient, transform_vertices, Gradient, Transform};

/// `k_color_auto`.
pub const COLOR_AUTO: Color = Color(0);

/// Plain track + fill bar used by several modules (toasts, banners, data grid).
pub fn progress_bar_prim(dl: &mut DrawList, p_min: Vec2, p_max: Vec2, fraction: f32, track_col: Color, fill_col: Color, rounding: f32) {
    let fraction = fraction.clamp(0.0, 1.0);
    dl.add_rect_filled_with(p_min, p_max, track_col, rounding, DrawFlags::NONE);
    if fraction > 0.0 {
        let fill_max = Vec2::new(p_min.x + (p_max.x - p_min.x) * fraction, p_max.y);
        dl.add_rect_filled_with(p_min, fill_max, fill_col, rounding, DrawFlags::NONE);
    }
}

/// `VgSpinnerStyle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SpinnerStyle {
    /// Growing / shrinking arc (the default spinner).
    #[default]
    Arc = 0,
    /// Fixed three-quarter arc turning at a steady rate.
    Classic,
    /// Arc with a fading tail.
    Comet,
    /// Ring of dots, brightness chasing round.
    Dots,
    /// Row of pulsing bars.
    Bars,
    /// Rings rippling outward.
    Pulse,
    /// Three bouncing dots.
    Typing,
    /// Dots orbiting at different speeds.
    Orbit,
    /// Two arcs turning opposite ways.
    DualRing,
    /// Indeterminate progress ring (with track).
    Ring,
    Count,
}

/// `VgBusyState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BusyState {
    #[default]
    Idle = 0,
    Busy,
    Success,
    Error,
}

impl BusyState {
    fn from_i32(v: i32) -> BusyState {
        match v {
            1 => BusyState::Busy,
            2 => BusyState::Success,
            3 => BusyState::Error,
            _ => BusyState::Idle,
        }
    }
}

/// `VgSpinnerParams`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpinnerParams {
    pub style: SpinnerStyle,
    /// 0 = half the font size.
    pub radius: f32,
    /// 0 = radius / 5.
    pub thickness: f32,
    /// Auto = text colour.
    pub color: Color,
    /// Second colour (dual ring, orbit); auto = accent.
    pub color2: Color,
    pub speed: f32,
    /// Reserve layout space while hidden (spinner_ex).
    pub keep_space: bool,
}

impl Default for SpinnerParams {
    fn default() -> Self {
        SpinnerParams { style: SpinnerStyle::Arc, radius: 0.0, thickness: 0.0, color: COLOR_AUTO, color2: COLOR_AUTO, speed: 1.0, keep_space: true }
    }
}

/// `VgProgressRingParams`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressRingParams {
    /// 0 = font size.
    pub radius: f32,
    /// 0 = radius / 6.
    pub thickness: f32,
    /// Auto = accent (PlotHistogram).
    pub color: Color,
    /// Set: gradient along the arc.
    pub color_end: Color,
    /// Auto = FrameBg.
    pub track_color: Color,
    /// Centre label, e.g. "%.0f%%" (gets fraction * 100).
    pub format: Option<String>,
    /// Also implied by fraction < 0.
    pub indeterminate: bool,
}

impl Default for ProgressRingParams {
    fn default() -> Self {
        ProgressRingParams { radius: 0.0, thickness: 0.0, color: COLOR_AUTO, color_end: COLOR_AUTO, track_color: COLOR_AUTO, format: None, indeterminate: false }
    }
}

/// Draws a splash logo into `dl` within (min, max) at `alpha` (`VgSplashLogoFn` + user data).
pub type SplashLogoFn = Rc<dyn Fn(&mut DrawList, Vec2, Vec2, f32)>;

/// `VgSplashParams`.
#[derive(Clone)]
pub struct SplashParams {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub status: Option<String>,
    /// < 0 = indeterminate.
    pub progress: f32,
    /// Auto = WindowBg, opaque.
    pub background: Color,
    /// Auto = PlotHistogram.
    pub accent: Color,
    /// Seconds.
    pub fade_out: f32,
    pub draw_logo: Option<SplashLogoFn>,
}

impl Default for SplashParams {
    fn default() -> Self {
        SplashParams { title: None, subtitle: None, status: None, progress: -1.0, background: COLOR_AUTO, accent: COLOR_AUTO, fade_out: 0.35, draw_logo: None }
    }
}

/// `VgLoadingStyle`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadingStyle {
    /// Auto = PlotHistogram.
    pub accent: Color,
    pub success: Color,
    pub error: Color,
    pub warning: Color,
    /// Overlay background alpha.
    pub overlay_dim: f32,
}

impl Default for LoadingStyle {
    fn default() -> Self {
        LoadingStyle {
            accent: COLOR_AUTO,
            success: Color::rgba(63, 185, 80, 255),
            error: Color::rgba(248, 81, 73, 255),
            warning: Color::rgba(210, 153, 34, 255),
            overlay_dim: 0.6,
        }
    }
}

#[derive(Clone, Copy)]
struct OverlayEntry {
    #[allow(dead_code)]
    id: Id,
    alpha: f32,
    disabled: bool,
}

#[derive(Default)]
struct LoadingState {
    style: LoadingStyle,
    overlays: Vec<OverlayEntry>,
}

// ---------------------------------------------------------------------------
// loading_detail
// ---------------------------------------------------------------------------

const K_PI: f32 = core::f32::consts::PI;
const K_TWO_PI: f32 = K_PI * 2.0;

fn vmin(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
fn vmax(a: f32, b: f32) -> f32 { if a > b { a } else { b } }
fn sat(v: f32) -> f32 { v.clamp(0.0, 1.0) }
fn is_auto(c: Color) -> bool { c.0 == 0 }
fn with_alpha(c: Color, k: f32) -> Color {
    let a = c.a() as f32 * sat(k);
    Color::rgba(c.r(), c.g(), c.b(), (a + 0.5) as u8)
}
fn id_off(k: Id, n: u64) -> Id { Id(k.0.wrapping_add(n)) }
fn v2(x: f32, y: f32) -> Vec2 { Vec2::new(x, y) }
fn round_stroke(col: Color, th: f32) -> Stroke { Stroke::with(col, th, VectorCap::Round, VectorJoin::Round) }
/// Visible part of a label (stops at "##").
fn label_end(s: &str) -> &str { &s[..s.find("##").unwrap_or(s.len())] }
fn appear_params(duration: f32) -> AnimParams { AnimParams { duration, animate_appear: true, ..AnimParams::default() } }
fn spinner_radius_of(r: f32, font_size: f32) -> f32 { if r > 0.0 { r } else { font_size * 0.5 } }
fn spinner_thick(r: f32, th: f32) -> f32 { if th > 0.0 { th } else { vmax(1.5, r * 0.2) } }
fn style_size_of(p: &SpinnerParams, font_size: f32) -> Vec2 {
    let r = spinner_radius_of(p.radius, font_size);
    if p.style == SpinnerStyle::Bars { return v2(r * 3.2, r * 2.0); }
    if p.style == SpinnerStyle::Typing { return v2(r * 3.0, r * 1.4); }
    v2(r * 2.0, r * 2.0)
}

const OVERLAY_FLAGS: WindowFlags = WindowFlags::NO_DECORATION
    .with(WindowFlags::NO_SAVED_SETTINGS)
    .with(WindowFlags::NO_MOVE)
    .with(WindowFlags::NO_RESIZE)
    .with(WindowFlags::NO_SCROLLBAR)
    .with(WindowFlags::NO_INPUTS)
    .with(WindowFlags::NO_DOCKING);

impl Context {
    fn ld_state(&mut self) -> &mut LoadingState { self.enh().modules.get::<LoadingState>("loading") }

    /// The loading kit's colours (`get_loading_style()`), per context.
    pub fn get_loading_style(&mut self) -> &mut LoadingStyle { &mut self.ld_state().style }

    fn ld_style_col(&self, idx: StyleColor, alpha: f32) -> Color { Color(self.get_color_u32_with(idx, alpha)) }
    fn ld_text_col(&self, c: Color) -> Color { if is_auto(c) { self.ld_style_col(StyleColor::Text, 1.0) } else { c } }
    fn ld_accent_col(&mut self, c: Color) -> Color {
        if !is_auto(c) { return c; }
        let accent = self.ld_state().style.accent;
        if is_auto(accent) { self.ld_style_col(StyleColor::PlotHistogram, 1.0) } else { accent }
    }
    fn ld_track_col(&self, c: Color) -> Color { if is_auto(c) { self.ld_style_col(StyleColor::FrameBg, 1.0) } else { c } }
    fn ld_window(&self) -> DrawTarget { DrawTarget::Window(self.current_window.expect("a current window")) }

    fn ld_reserve(&mut self, size: Vec2) -> (bool, Vec2, Vec2) {
        let mn = self.get_cursor_screen_pos();
        let mx = v2(mn.x + size.x, mn.y + size.y);
        self.dummy(size);
        (self.is_item_visible(), mn, mx)
    }

    fn paint_arc(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, speed: f32, alpha: f32) {
        let period = 1.4 / vmax(0.05, speed);
        let tt = self.anim().phase(period, 0.0, false);
        let cycles = (self.anim().get_anim_time() / period as f64).floor();
        let carry = ((cycles * 0.78) % 1.0) as f32;
        let head = ease(Easing::QuadInOut, vmin(tt * 2.0, 1.0));
        let tail = ease(Easing::QuadInOut, vmax(tt * 2.0 - 1.0, 0.0));
        let rot = self.anim().phase(period * 1.9, 0.0, false) * K_TWO_PI;
        let a0 = -K_PI * 0.5 + rot + (carry + tail * 0.78) * K_TWO_PI;
        let a1 = -K_PI * 0.5 + rot + (carry + head * 0.78 + 0.06) * K_TWO_PI;
        stroke_arc(self.dl(t), c, r - th * 0.5, a0, a1, &round_stroke(with_alpha(col, alpha), th), 0);
    }

    fn paint_classic(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, speed: f32, alpha: f32) {
        let a = self.anim().phase(1.0 / vmax(0.05, speed), 0.0, false) * K_TWO_PI - K_PI * 0.5;
        stroke_arc(self.dl(t), c, r - th * 0.5, a, a + K_TWO_PI * 0.75, &round_stroke(with_alpha(col, alpha), th), 0);
    }

    fn paint_comet(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, speed: f32, alpha: f32) {
        let a = self.anim().phase(0.9 / vmax(0.05, speed), 0.0, false) * K_TWO_PI - K_PI * 0.5;
        let mut s = round_stroke(with_alpha(col, 0.0), th);
        s.color_end = with_alpha(col, alpha);
        s.cap = VectorCap::Round;
        stroke_arc(self.dl(t), c, r - th * 0.5, a, a + K_TWO_PI * 0.82, &s, 0);
    }

    fn paint_dots(&mut self, t: DrawTarget, c: Vec2, r: f32, count: i32, col: Color, speed: f32, alpha: f32) {
        let count = if count < 1 { 1 } else { count };
        let dot_r = r * 0.16;
        let orbit_r = r - dot_r;
        let head = self.anim().phase(0.9 / vmax(0.05, speed), 0.0, false);
        let dl = self.dl(t);
        for i in 0..count {
            let frac = i as f32 / count as f32;
            let a = frac * K_TWO_PI - K_PI * 0.5;
            let mut d = head - frac;
            if d < 0.0 { d += 1.0; }
            let k = 1.0 - d; // 1 at the head, fading behind it
            let rr = dot_r * (0.55 + 0.45 * k);
            dl.add_circle_filled(v2(c.x + a.cos() * orbit_r, c.y + a.sin() * orbit_r), rr, with_alpha(col, alpha * (0.25 + 0.75 * k)));
        }
    }

    fn paint_bars(&mut self, t: DrawTarget, mn: Vec2, size: Vec2, col: Color, speed: f32, alpha: f32) {
        let bars = 5;
        let gap = size.x * 0.08;
        let bw = (size.x - gap * (bars - 1) as f32) / bars as f32;
        for i in 0..bars {
            let ph = self.anim().phase(1.1 / vmax(0.05, speed), -(i as f32) * 0.12, false);
            let s = 0.35 + 0.65 * (0.5 + 0.5 * (ph * K_TWO_PI).sin());
            let h = size.y * s;
            let x0 = mn.x + i as f32 * (bw + gap);
            let y0 = mn.y + (size.y - h) * 0.5;
            self.dl(t).add_rect_filled_with(v2(x0, y0), v2(x0 + bw, y0 + h), with_alpha(col, alpha), bw * 0.5, DrawFlags::NONE);
        }
    }

    fn paint_pulse(&mut self, t: DrawTarget, c: Vec2, r: f32, col: Color, speed: f32, alpha: f32) {
        for k in 0..3 {
            let p = self.anim().phase(1.8 / vmax(0.05, speed), k as f32 / 3.0, false);
            let rr = r * (0.15 + 0.85 * ease(Easing::QuadOut, p));
            let a = (1.0 - p) * (1.0 - p);
            stroke_circle(self.dl(t), c, rr, &round_stroke(with_alpha(col, alpha * a), vmax(1.0, r * 0.12)), 0);
        }
        self.dl(t).add_circle_filled(c, r * 0.16, with_alpha(col, alpha));
    }

    fn paint_typing(&mut self, t: DrawTarget, mn: Vec2, size: Vec2, col: Color, speed: f32, alpha: f32) {
        let dot_r = vmin(size.y * 0.22, size.x / 7.0);
        let gap = (size.x - dot_r * 6.0) / 2.0;
        let base_y = mn.y + size.y * 0.5;
        for i in 0..3 {
            let p = self.anim().phase(1.2 / vmax(0.05, speed), -(i as f32) * 0.15, false);
            let hop = if p < 0.5 { (p * 2.0 * K_PI).sin() } else { 0.0 };
            let x = mn.x + dot_r + i as f32 * (dot_r * 2.0 + gap);
            let y = base_y - hop * (size.y * 0.5 - dot_r);
            self.dl(t).add_circle_filled(v2(x, y), dot_r, with_alpha(col, alpha * (0.45 + 0.55 * hop)));
        }
    }

    fn paint_orbit(&mut self, t: DrawTarget, c: Vec2, r: f32, col: Color, col2: Color, speed: f32, alpha: f32) {
        stroke_circle(self.dl(t), c, r * 0.72, &round_stroke(with_alpha(col, alpha * 0.18), vmax(1.0, r * 0.06)), 0);
        let a1 = self.anim().phase(1.1 / vmax(0.05, speed), 0.0, false) * K_TWO_PI - K_PI * 0.5;
        let a2 = -self.anim().phase(1.7 / vmax(0.05, speed), 0.0, false) * K_TWO_PI + K_PI * 0.5;
        let dl = self.dl(t);
        dl.add_circle_filled(v2(c.x + a1.cos() * r * 0.72, c.y + a1.sin() * r * 0.72), r * 0.2, with_alpha(col, alpha));
        dl.add_circle_filled(v2(c.x + a2.cos() * r * 0.40, c.y + a2.sin() * r * 0.40), r * 0.14, with_alpha(col2, alpha));
        dl.add_circle_filled(c, r * 0.1, with_alpha(col, alpha * 0.8));
    }

    fn paint_dual_ring(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, col2: Color, speed: f32, alpha: f32) {
        let a = self.anim().phase(1.2 / vmax(0.05, speed), 0.0, false) * K_TWO_PI;
        let dl = self.dl(t);
        stroke_arc(dl, c, r - th * 0.5, a, a + K_PI * 0.9, &round_stroke(with_alpha(col, alpha), th), 0);
        stroke_arc(dl, c, r - th * 0.5, a + K_PI, a + K_PI * 1.9, &round_stroke(with_alpha(col, alpha * 0.35), th), 0);
        let b = -a * 1.35;
        let ri = r - th * 2.4;
        if ri > th { stroke_arc(dl, c, ri, b, b + K_PI * 1.2, &round_stroke(with_alpha(col2, alpha), th * 0.8), 0); }
    }

    fn paint_ring(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, track: Color, speed: f32, alpha: f32) {
        stroke_circle(self.dl(t), c, r - th * 0.5, &round_stroke(with_alpha(track, alpha), th), 0);
        self.paint_arc(t, c, r, th, col, speed, alpha);
    }

    fn paint_check(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, tt: f32) {
        if tt <= 0.0 { return; }
        let pts = [v2(c.x - r * 0.42, c.y + r * 0.02), v2(c.x - r * 0.10, c.y + r * 0.34), v2(c.x + r * 0.46, c.y - r * 0.32)];
        let mut s = round_stroke(col, th);
        s.trim_end = sat(tt);
        stroke_path(self.dl(t), &pts, &s, false);
    }

    fn paint_cross(&mut self, t: DrawTarget, c: Vec2, r: f32, th: f32, col: Color, tt: f32) {
        if tt <= 0.0 { return; }
        let k = r * 0.34;
        let mut s = round_stroke(col, th);
        s.trim_end = sat(tt * 2.0);
        stroke_line(self.dl(t), v2(c.x - k, c.y - k), v2(c.x + k, c.y + k), &s);
        if tt > 0.5 {
            s.trim_end = sat(tt * 2.0 - 1.0);
            stroke_line(self.dl(t), v2(c.x + k, c.y - k), v2(c.x - k, c.y + k), &s);
        }
    }

    fn paint_status(&mut self, t: DrawTarget, c: Vec2, r: f32, st: BusyState, tt: f32, base: Color, alpha: f32) {
        let th = vmax(1.5, r * 0.16);
        if st == BusyState::Busy || st == BusyState::Idle {
            self.paint_arc(t, c, r, th, base, 1.0, alpha);
            return;
        }
        let reduced = self.anim().is_motion_reduced();
        let style = self.ld_state().style;
        let target = if st == BusyState::Success { style.success } else { style.error };
        let close = if reduced { 1.0 } else { ease(Easing::CubicOut, sat(tt / 0.25)) };
        let draw = if reduced { 1.0 } else { ease(Easing::CubicOut, sat((tt - 0.18) / 0.32)) };
        let col = mix_color(base, target, close, ColorSpace::OkLab);
        let mut ring = round_stroke(with_alpha(col, alpha), th);
        ring.trim_end = close;
        stroke_circle(self.dl(t), c, r - th * 0.5, &ring, 0);
        if close >= 1.0 { self.dl(t).add_circle_filled(c, r - th, with_alpha(col, alpha * 0.14 * draw)); }
        if st == BusyState::Success {
            self.paint_check(t, c, r, th * 1.1, with_alpha(col, alpha), draw);
        } else {
            self.paint_cross(t, c, r, th * 1.1, with_alpha(col, alpha), draw);
        }
        if draw < 1.0 { self.anim().keep_animating(); }
    }

    fn paint_overlay(&mut self, t: DrawTarget, mn: Vec2, mx: Vec2, a: f32, label: Option<&str>, rounding: f32) {
        let dim = self.ld_state().style.overlay_dim;
        let bg = self.ld_style_col(StyleColor::WindowBg, a * dim);
        self.dl(t).add_rect_filled_with(mn, mx, bg, rounding, DrawFlags::NONE);
        let r = self.get_font_size() * 0.9;
        let th = vmax(2.0, r * 0.14);
        let shown = label.map(label_end).unwrap_or("");
        let ts = if !shown.is_empty() { self.calc_text_size_with(shown, false, -1.0) } else { v2(0.0, 0.0) };
        let spacing = self.style.item_spacing.y;
        let block_h = r * 2.0 + if ts.y > 0.0 { ts.y + spacing } else { 0.0 };
        let c = v2((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5 - block_h * 0.5 + r);
        let text = self.ld_style_col(StyleColor::Text, 1.0);
        self.paint_arc(t, c, r, th, text, 1.0, a);
        if ts.x > 0.0 {
            let col = self.ld_style_col(StyleColor::Text, a);
            self.dl_text(t, v2(c.x - ts.x * 0.5, c.y + r + spacing), col, shown.as_bytes(), 0.0);
        }
    }

    fn spinner_widget(&mut self, id: &str, p: &SpinnerParams) {
        let key = self.get_id(id);
        let sz = style_size_of(p, self.get_font_size());
        let (vis, mn, mx) = self.ld_reserve(sz);
        if !vis { return; }
        let a = self.anim().anim_bool(key, true, &appear_params(0.18));
        let t = self.ld_window();
        self.draw_spinner_with(t, v2((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5), p, a);
    }

    /// Tracks the last non-idle busy state per widget (so the success tick keeps
    /// showing while it fades out). Returns (state changed, shown state).
    fn track_busy(&mut self, key: Id, state: BusyState, fallback: BusyState) -> (bool, i32) {
        let st = self.get_state_storage();
        let s = state as i32;
        let prev = st.get_int(key, -1);
        let mut shown = st.get_int(id_off(key, 3), fallback as i32);
        if prev != s {
            st.set_int(key, s);
            if state != BusyState::Idle {
                st.set_int(id_off(key, 3), s);
                shown = s;
            }
        }
        (prev != s, shown)
    }

    fn begin_fullscreen_window(&mut self, pos: Vec2, size: Vec2, focus: bool, zero_rounding: bool) -> i32 {
        self.set_next_window_pos(pos, Cond::Always);
        self.set_next_window_size(size);
        self.set_next_window_bg_alpha(0.0);
        if focus { self.set_next_window_focus(); }
        self.push_style_var(StyleVar::WindowBorderSize, 0.0);
        self.push_style_var_vec2(StyleVar::WindowPadding, v2(0.0, 0.0));
        let mut vars = 2;
        if zero_rounding {
            self.push_style_var(StyleVar::WindowRounding, 0.0);
            vars += 1;
        }
        vars
    }

    // -----------------------------------------------------------------------
    // Spinners
    // -----------------------------------------------------------------------

    /// Paints a spinner at `centre` without touching layout (for custom widgets).
    ///
    /// Uses `alpha = 1.0`; [`draw_spinner_with`](Self::draw_spinner_with) takes every argument.
    pub fn draw_spinner(&mut self, target: DrawTarget, centre: Vec2, p: &SpinnerParams) { self.draw_spinner_with(target, centre, p, 1.0) }
    /// [`draw_spinner`](Self::draw_spinner) with every argument.
    ///
    /// Paints a spinner at `centre` without touching layout (for custom widgets).
    pub fn draw_spinner_with(&mut self, target: DrawTarget, centre: Vec2, p: &SpinnerParams, alpha: f32) {
        if alpha <= 0.0 { return; }
        let r = spinner_radius_of(p.radius, self.get_font_size());
        let th = spinner_thick(r, p.thickness);
        let col = self.ld_text_col(p.color);
        let col2 = self.ld_accent_col(p.color2);
        let sp = p.speed;
        let sz = style_size_of(p, self.get_font_size());
        let mn = v2(centre.x - sz.x * 0.5, centre.y - sz.y * 0.5);
        let t = target;
        match p.style {
            SpinnerStyle::Arc => self.paint_arc(t, centre, r, th, col, sp, alpha),
            SpinnerStyle::Classic => self.paint_classic(t, centre, r, th, col, sp, alpha),
            SpinnerStyle::Comet => self.paint_comet(t, centre, r, th, col, sp, alpha),
            SpinnerStyle::Dots => self.paint_dots(t, centre, r, 8, col, sp, alpha),
            SpinnerStyle::Bars => self.paint_bars(t, mn, sz, col, sp, alpha),
            SpinnerStyle::Pulse => self.paint_pulse(t, centre, r, col, sp, alpha),
            SpinnerStyle::Typing => self.paint_typing(t, mn, sz, col, sp, alpha),
            SpinnerStyle::Orbit => self.paint_orbit(t, centre, r, col, col2, sp, alpha),
            SpinnerStyle::DualRing => self.paint_dual_ring(t, centre, r, th, col, col2, sp, alpha),
            SpinnerStyle::Ring => {
                let acc = self.ld_accent_col(p.color);
                let track = self.ld_track_col(COLOR_AUTO);
                self.paint_ring(t, centre, r, th, acc, track, sp, alpha)
            }
            SpinnerStyle::Count => {}
        }
    }

    fn make_spinner(style: SpinnerStyle, radius: f32, thickness: f32, color: Color, color2: Color, speed: f32) -> SpinnerParams {
        SpinnerParams { style, radius, thickness, color, color2, speed, ..SpinnerParams::default() }
    }

    /// `spinner` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`, `speed = 1.0`; [`spinner_with`](Self::spinner_with) takes every argument.
    pub fn spinner(&mut self, id: &str) { self.spinner_with(id, 0.0, 0.0, Color(0), 1.0) }
    /// [`spinner`](Self::spinner) with every argument.
    pub fn spinner_with(&mut self, id: &str, radius: f32, thickness: f32, color: Color, speed: f32) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Arc, radius, thickness, color, COLOR_AUTO, speed));
    }

    /// `spinner_classic` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`, `speed = 1.0`; [`spinner_classic_with`](Self::spinner_classic_with) takes every argument.
    pub fn spinner_classic(&mut self, id: &str) { self.spinner_classic_with(id, 0.0, 0.0, Color(0), 1.0) }
    /// [`spinner_classic`](Self::spinner_classic) with every argument.
    pub fn spinner_classic_with(&mut self, id: &str, radius: f32, thickness: f32, color: Color, speed: f32) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Classic, radius, thickness, color, COLOR_AUTO, speed));
    }

    /// `spinner_comet` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`, `speed = 1.0`; [`spinner_comet_with`](Self::spinner_comet_with) takes every argument.
    pub fn spinner_comet(&mut self, id: &str) { self.spinner_comet_with(id, 0.0, 0.0, Color(0), 1.0) }
    /// [`spinner_comet`](Self::spinner_comet) with every argument.
    pub fn spinner_comet_with(&mut self, id: &str, radius: f32, thickness: f32, color: Color, speed: f32) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Comet, radius, thickness, color, COLOR_AUTO, speed));
    }

    /// `spinner_dots` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `count = 8`, `color = Color(0)`; [`spinner_dots_with`](Self::spinner_dots_with) takes every argument.
    pub fn spinner_dots(&mut self, id: &str) { self.spinner_dots_with(id, 0.0, 8, Color(0)) }
    /// [`spinner_dots`](Self::spinner_dots) with every argument.
    pub fn spinner_dots_with(&mut self, id: &str, radius: f32, count: i32, color: Color) {
        let r = spinner_radius_of(radius, self.get_font_size());
        let (vis, mn, _) = self.ld_reserve(v2(r * 2.0, r * 2.0));
        if !vis { return; }
        let key = self.get_id(id);
        let a = self.anim().anim_bool(key, true, &appear_params(0.18));
        let t = self.ld_window();
        let col = self.ld_text_col(color);
        self.paint_dots(t, v2(mn.x + r, mn.y + r), r, count, col, 1.0, a);
    }

    /// `spinner_bars` with the default arguments.
    ///
    /// Uses `size = Vec2::ZERO`, `color = Color(0)`; [`spinner_bars_with`](Self::spinner_bars_with) takes every argument.
    pub fn spinner_bars(&mut self, id: &str) { self.spinner_bars_with(id, Vec2::ZERO, Color(0)) }
    /// [`spinner_bars`](Self::spinner_bars) with every argument.
    pub fn spinner_bars_with(&mut self, id: &str, size: Vec2, color: Color) {
        if size.x > 0.0 && size.y > 0.0 {
            let (vis, mn, _) = self.ld_reserve(size);
            if !vis { return; }
            let t = self.ld_window();
            let col = self.ld_text_col(color);
            let key = self.get_id(id);
            let a = self.anim().anim_bool(key, true, &appear_params(0.18));
            self.paint_bars(t, mn, size, col, 1.0, a);
            return;
        }
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Bars, 0.0, 0.0, color, COLOR_AUTO, 1.0));
    }

    /// `spinner_pulse` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `color = Color(0)`; [`spinner_pulse_with`](Self::spinner_pulse_with) takes every argument.
    pub fn spinner_pulse(&mut self, id: &str) { self.spinner_pulse_with(id, 0.0, Color(0)) }
    /// [`spinner_pulse`](Self::spinner_pulse) with every argument.
    pub fn spinner_pulse_with(&mut self, id: &str, radius: f32, color: Color) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Pulse, radius, 0.0, color, COLOR_AUTO, 1.0));
    }

    /// `typing_dots` with the default arguments.
    ///
    /// Uses `size = Vec2::ZERO`, `color = Color(0)`; [`typing_dots_with`](Self::typing_dots_with) takes every argument.
    pub fn typing_dots(&mut self, id: &str) { self.typing_dots_with(id, Vec2::ZERO, Color(0)) }
    /// [`typing_dots`](Self::typing_dots) with every argument.
    pub fn typing_dots_with(&mut self, id: &str, size: Vec2, color: Color) {
        if size.x > 0.0 && size.y > 0.0 {
            let (vis, mn, _) = self.ld_reserve(size);
            if !vis { return; }
            let t = self.ld_window();
            let col = self.ld_text_col(color);
            let key = self.get_id(id);
            let a = self.anim().anim_bool(key, true, &appear_params(0.18));
            self.paint_typing(t, mn, size, col, 1.0, a);
            return;
        }
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Typing, 0.0, 0.0, color, COLOR_AUTO, 1.0));
    }

    /// `spinner_orbit` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `color = Color(0)`, `color2 = Color(0)`; [`spinner_orbit_with`](Self::spinner_orbit_with) takes every argument.
    pub fn spinner_orbit(&mut self, id: &str) { self.spinner_orbit_with(id, 0.0, Color(0), Color(0)) }
    /// [`spinner_orbit`](Self::spinner_orbit) with every argument.
    pub fn spinner_orbit_with(&mut self, id: &str, radius: f32, color: Color, color2: Color) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::Orbit, radius, 0.0, color, color2, 1.0));
    }

    /// `spinner_dual_ring` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`, `color2 = Color(0)`; [`spinner_dual_ring_with`](Self::spinner_dual_ring_with) takes every argument.
    pub fn spinner_dual_ring(&mut self, id: &str) { self.spinner_dual_ring_with(id, 0.0, 0.0, Color(0), Color(0)) }
    /// [`spinner_dual_ring`](Self::spinner_dual_ring) with every argument.
    pub fn spinner_dual_ring_with(&mut self, id: &str, radius: f32, thickness: f32, color: Color, color2: Color) {
        self.spinner_widget(id, &Self::make_spinner(SpinnerStyle::DualRing, radius, thickness, color, color2, 1.0));
    }

    /// Fades / scales in while `busy`, out when it clears. Returns true while anything is drawn.
    pub fn spinner_ex(&mut self, id: &str, busy: bool, p: &SpinnerParams) -> bool {
        let key = self.get_id(id);
        let ap = AnimParams { duration: 0.2, ..AnimParams::default() };
        let pr = self.anim().anim_presence(key, busy, &ap);
        let sz = style_size_of(p, self.get_font_size());
        if !pr.visible {
            if p.keep_space { self.dummy(sz); }
            return false;
        }
        let (vis, mn, mx) = self.ld_reserve(sz);
        if !vis { return true; }
        let c = v2((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5);
        let t = self.ld_window();
        let s = 0.8 + 0.2 * pr.t;
        self.push_transform_with(&Transform::scaling(v2(s, s), c), Some(t));
        self.draw_spinner_with(t, c, p, pr.t);
        self.pop_transform();
        true
    }

    // -----------------------------------------------------------------------
    // Progress
    // -----------------------------------------------------------------------

    /// `indeterminate_bar` with the default arguments.
    ///
    /// Uses `size = Vec2::ZERO`, `color = Color(0)`; [`indeterminate_bar_with`](Self::indeterminate_bar_with) takes every argument.
    pub fn indeterminate_bar(&mut self, id: &str) { self.indeterminate_bar_with(id, Vec2::ZERO, Color(0)) }
    /// [`indeterminate_bar`](Self::indeterminate_bar) with every argument.
    pub fn indeterminate_bar_with(&mut self, id: &str, size: Vec2, color: Color) {
        let mut size = size;
        if size.x <= 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = vmax(3.0, self.get_font_size() * 0.25); }
        let (vis, mn, mx) = self.ld_reserve(size);
        if !vis { return; }
        let t = self.ld_window();
        let rr = size.y * 0.5;
        let acc = self.ld_accent_col(color);
        let key = self.get_id(id);
        let fade = self.anim().anim_bool(key, true, &appear_params(0.18));
        let track = self.ld_track_col(COLOR_AUTO);
        self.dl(t).add_rect_filled_with(mn, mx, with_alpha(track, fade), rr, DrawFlags::NONE);
        let ph = self.anim().phase(1.9, 0.0, false);
        let w = size.x;
        let seg = |ctx: &mut Context, t0: f32, t1: f32| {
            let mut tt = ph;
            if tt < t0 { tt += 1.0; } // the second sweep wraps into the next cycle
            if tt < t0 || tt > t1 { return; }
            let u = (tt - t0) / (t1 - t0);
            let span = w * 1.08;
            let head = ease(Easing::CubicOut, u) * span;
            let tail = ease(Easing::CubicIn, u) * span;
            let x0 = mn.x + tail;
            let x1 = vmin(mn.x + head, mx.x + rr);
            if x1 > x0 + 0.5 { ctx.dl(t).add_rect_filled_with(v2(x0 - rr, mn.y), v2(x1, mx.y), with_alpha(acc, fade), rr, DrawFlags::NONE); }
        };
        self.push_clip_rounded_rect_with(mn, mx, rr, Some(t));
        seg(self, 0.0, 0.72);
        seg(self, 0.48, 1.20);
        self.pop_clip_shape();
    }

    /// Progress ring with full parameters (`progress_ring(id, fraction, VgProgressRingParams)`).
    pub fn progress_ring_ex(&mut self, id: &str, fraction: f32, p: &ProgressRingParams) {
        let r = if p.radius > 0.0 { p.radius } else { self.get_font_size() };
        let th = if p.thickness > 0.0 { p.thickness } else { vmax(2.0, r / 6.0) };
        let (vis, mn, _) = self.ld_reserve(v2(r * 2.0, r * 2.0));
        if !vis { return; }
        let t = self.ld_window();
        let c = v2(mn.x + r, mn.y + r);
        let acc = self.ld_accent_col(p.color);
        let indeterminate = p.indeterminate || fraction < 0.0;
        let track = self.ld_track_col(p.track_color);
        stroke_circle(self.dl(t), c, r - th * 0.5, &round_stroke(track, th), 0);
        if indeterminate {
            self.paint_arc(t, c, r, th, acc, 1.0, 1.0);
            return;
        }
        let fraction = sat(fraction);
        let ap = AnimParams { duration: 0.35, easing: Easing::CubicOut, ..AnimParams::default() };
        let key = self.get_id(id);
        let shown = self.anim().anim_float(key, fraction, &ap);
        if shown > 0.0005 {
            let mut s = round_stroke(acc, th);
            s.color_end = p.color_end;
            s.trim_end = shown;
            stroke_circle(self.dl(t), c, r - th * 0.5, &s, 0);
        }
        if let Some(fmt) = p.format.as_deref() {
            let full = sprintf(fmt, &[Arg::F((shown * 100.0) as f64)]);
            let mut n = full.len().min(31);
            while !full.is_char_boundary(n) { n -= 1; }
            let buf = &full[..n];
            let ts = self.calc_text_size_with(buf, false, -1.0);
            let col = self.ld_style_col(StyleColor::Text, 1.0);
            self.dl_text(t, v2(c.x - ts.x * 0.5, c.y - ts.y * 0.5), col, buf.as_bytes(), 0.0);
        }
    }

    /// `progress_ring` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`; [`progress_ring_with`](Self::progress_ring_with) takes every argument.
    pub fn progress_ring(&mut self, id: &str, fraction: f32) { self.progress_ring_with(id, fraction, 0.0, 0.0, Color(0)) }
    /// [`progress_ring`](Self::progress_ring) with every argument.
    pub fn progress_ring_with(&mut self, id: &str, fraction: f32, radius: f32, thickness: f32, color: Color) {
        let p = ProgressRingParams { radius, thickness, color, ..ProgressRingParams::default() };
        self.progress_ring_ex(id, fraction, &p);
    }

    /// Eased progress bar with a moving sheen; an `overlay` label is centred on it.
    ///
    /// Uses `size = Vec2::ZERO`, `overlay = None`, `color = Color(0)`; [`progress_bar_smooth_with`](Self::progress_bar_smooth_with) takes every argument.
    pub fn progress_bar_smooth(&mut self, id: &str, fraction: f32) { self.progress_bar_smooth_with(id, fraction, Vec2::ZERO, None, Color(0)) }
    /// [`progress_bar_smooth`](Self::progress_bar_smooth) with every argument.
    ///
    /// Eased progress bar with a moving sheen; an `overlay` label is centred on it.
    pub fn progress_bar_smooth_with(&mut self, id: &str, fraction: f32, size: Vec2, overlay: Option<&str>, color: Color) {
        let mut size = size;
        if size.x <= 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = self.get_frame_height(); }
        let (vis, mn, mx) = self.ld_reserve(size);
        if !vis { return; }
        let t = self.ld_window();
        let rr = vmin(self.style.frame_rounding, size.y * 0.5);
        let ap = AnimParams { duration: 0.35, easing: Easing::CubicOut, ..AnimParams::default() };
        let key = self.get_id(id);
        let shown = sat(self.anim().anim_float(key, sat(fraction), &ap));
        let track = self.ld_track_col(COLOR_AUTO);
        self.dl(t).add_rect_filled_with(mn, mx, track, rr, DrawFlags::NONE);
        let acc = self.ld_accent_col(color);
        if shown > 0.0 {
            let fmx = v2(mn.x + size.x * shown, mx.y);
            self.push_clip_rounded_rect_with(mn, mx, rr, Some(t));
            self.dl(t).add_rect_filled_with(mn, fmx, acc, rr, DrawFlags::NONE);
            if shown < 0.999 {
                let ph = self.anim().phase(1.6, 0.0, true);
                let band = vmax(24.0, size.y * 3.0);
                let cx = mn.x - band + ph * (fmx.x - mn.x + band * 2.0);
                let mut g = Gradient::linear(v2(cx - band, 0.0), v2(cx + band, 0.0), Color::rgba(255, 255, 255, 0), Color::rgba(255, 255, 255, 0));
                g.stop_count = 0;
                g.add(0.0, Color::rgba(255, 255, 255, 0)).add(0.5, Color::rgba(255, 255, 255, 70)).add(1.0, Color::rgba(255, 255, 255, 0));
                fill_rect_gradient(self.dl(t), mn, fmx, rr, &g);
            }
            self.pop_clip_shape();
        }
        if let Some(overlay) = overlay.filter(|o| !o.is_empty()) {
            let shown_text = label_end(overlay);
            let ts = self.calc_text_size_with(shown_text, false, -1.0);
            let col = self.ld_style_col(StyleColor::Text, 1.0);
            self.dl_text(t, v2((mn.x + mx.x - ts.x) * 0.5, (mn.y + mx.y - ts.y) * 0.5), col, shown_text.as_bytes(), 0.0);
        }
    }

    /// `progress_bar_buffered` with the default arguments.
    ///
    /// Uses `size = Vec2::ZERO`, `color = Color(0)`; [`progress_bar_buffered_with`](Self::progress_bar_buffered_with) takes every argument.
    pub fn progress_bar_buffered(&mut self, id: &str, value: f32, buffer: f32) { self.progress_bar_buffered_with(id, value, buffer, Vec2::ZERO, Color(0)) }
    /// [`progress_bar_buffered`](Self::progress_bar_buffered) with every argument.
    pub fn progress_bar_buffered_with(&mut self, id: &str, value: f32, buffer: f32, size: Vec2, color: Color) {
        let mut size = size;
        if size.x <= 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = vmax(4.0, self.get_font_size() * 0.3); }
        let (vis, mn, mx) = self.ld_reserve(size);
        if !vis { return; }
        let t = self.ld_window();
        let rr = size.y * 0.5;
        let key = self.get_id(id);
        let ap = AnimParams { duration: 0.3, ..AnimParams::default() };
        let v = sat(self.anim().anim_float(key, sat(value), &ap));
        let b = sat(self.anim().anim_float(id_off(key, 1), vmax(sat(buffer), sat(value)), &ap));
        let acc = self.ld_accent_col(color);
        let track = self.ld_track_col(COLOR_AUTO);
        self.dl(t).add_rect_filled_with(mn, mx, track, rr, DrawFlags::NONE);
        self.push_clip_rounded_rect_with(mn, mx, rr, Some(t));
        if b > 0.0 { self.dl(t).add_rect_filled_with(mn, v2(mn.x + size.x * b, mx.y), with_alpha(acc, 0.35), rr, DrawFlags::NONE); }
        if v > 0.0 { self.dl(t).add_rect_filled_with(mn, v2(mn.x + size.x * v, mx.y), acc, rr, DrawFlags::NONE); }
        self.pop_clip_shape();
    }

    /// `progress_segments` with the default arguments.
    ///
    /// Uses `size = Vec2::ZERO`, `color = Color(0)`; [`progress_segments_with`](Self::progress_segments_with) takes every argument.
    pub fn progress_segments(&mut self, id: &str, value: f32, segments: i32) { self.progress_segments_with(id, value, segments, Vec2::ZERO, Color(0)) }
    /// [`progress_segments`](Self::progress_segments) with every argument.
    pub fn progress_segments_with(&mut self, id: &str, value: f32, segments: i32, size: Vec2, color: Color) {
        let segments = if segments < 1 { 1 } else { segments };
        let mut size = size;
        if size.x <= 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = vmax(4.0, self.get_font_size() * 0.3); }
        let (vis, mn, mx) = self.ld_reserve(size);
        if !vis { return; }
        let t = self.ld_window();
        let ap = AnimParams { duration: 0.3, ..AnimParams::default() };
        let segs = segments as f32;
        let key = self.get_id(id);
        let v = vmax(0.0, vmin(segs, self.anim().anim_float(key, value, &ap)));
        let gap = vmax(2.0, size.y * 0.6);
        let sw = (size.x - gap * (segs - 1.0)) / segs;
        let rr = size.y * 0.5;
        let acc = self.ld_accent_col(color);
        let track = self.ld_track_col(COLOR_AUTO);
        for i in 0..segments {
            let fi = i as f32;
            let a = v2(mn.x + fi * (sw + gap), mn.y);
            let b = v2(a.x + sw, mx.y);
            self.dl(t).add_rect_filled_with(a, b, track, rr, DrawFlags::NONE);
            let f = sat(v - fi);
            if f <= 0.0 { continue; }
            self.push_clip_rounded_rect_with(a, b, rr, Some(t));
            let k = if f < 1.0 { 0.7 + 0.3 * self.breathe_with(1.2, 0.0) } else { 1.0 };
            self.dl(t).add_rect_filled_with(a, v2(a.x + sw * f, b.y), with_alpha(acc, k), rr, DrawFlags::NONE);
            self.pop_clip_shape();
        }
    }

    /// `countdown_ring` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `thickness = 0.0`, `color = Color(0)`; [`countdown_ring_with`](Self::countdown_ring_with) takes every argument.
    pub fn countdown_ring(&mut self, id: &str, remaining: f32, total: f32) { self.countdown_ring_with(id, remaining, total, 0.0, 0.0, Color(0)) }
    /// [`countdown_ring`](Self::countdown_ring) with every argument.
    pub fn countdown_ring_with(&mut self, id: &str, remaining: f32, total: f32, radius: f32, thickness: f32, color: Color) {
        let r = if radius > 0.0 { radius } else { self.get_font_size() * 1.1 };
        let th = if thickness > 0.0 { thickness } else { vmax(2.0, r / 6.0) };
        let (vis, mn, _) = self.ld_reserve(v2(r * 2.0, r * 2.0));
        if !vis { return; }
        let t = self.ld_window();
        let c = v2(mn.x + r, mn.y + r);
        let frac = if total > 0.0 { sat(remaining / total) } else { 0.0 };
        let ap = AnimParams { duration: 0.25, easing: Easing::Linear, ..AnimParams::default() };
        let key = self.get_id(id);
        let shown = sat(self.anim().anim_float(key, frac, &ap));
        let mut col = self.ld_accent_col(color);
        let style = self.ld_state().style;
        if shown < 0.30 { col = mix_color(col, style.warning, sat((0.30 - shown) / 0.10), ColorSpace::OkLab); }
        if shown < 0.15 { col = mix_color(col, style.error, sat((0.15 - shown) / 0.08), ColorSpace::OkLab); }
        let track = self.ld_track_col(COLOR_AUTO);
        stroke_circle(self.dl(t), c, r - th * 0.5, &round_stroke(track, th), 0);
        if shown > 0.0005 {
            let mut s = round_stroke(col, th);
            s.trim_start = 1.0 - shown;
            s.trim_end = 1.0;
            stroke_circle(self.dl(t), c, r - th * 0.5, &s, 0);
        }
        let secs = (vmax(0.0, remaining) - 1e-3).ceil() as i32;
        let buf = if secs >= 60 { sprintf("%d:%02d", &[Arg::I((secs / 60) as i64), Arg::I((secs % 60) as i64)]) } else { sprintf("%d", &[Arg::I(secs as i64)]) };
        let ts = self.calc_text_size_with(&buf, false, -1.0);
        let mut k = 1.0f32;
        if remaining > 0.0 && remaining <= 3.0 {
            let ph = remaining - remaining.floor();
            k = 1.0 + 0.18 * ease(Easing::QuadOut, ph);
            self.anim().keep_animating();
        }
        let vtx0 = self.dl(t).vtx_count() as i32;
        let tc = if shown < 0.15 { col } else { self.ld_style_col(StyleColor::Text, 1.0) };
        self.dl_text(t, v2(c.x - ts.x * 0.5, c.y - ts.y * 0.5), tc, buf.as_bytes(), 0.0);
        if k != 1.0 { transform_vertices(self.dl(t), vtx0, &Transform::scaling(v2(k, k), c)); }
    }

    // -----------------------------------------------------------------------
    // Busy state
    // -----------------------------------------------------------------------

    /// `spinner_status` with the default arguments.
    ///
    /// Uses `radius = 0.0`, `color = Color(0)`; [`spinner_status_with`](Self::spinner_status_with) takes every argument.
    pub fn spinner_status(&mut self, id: &str, state: BusyState) { self.spinner_status_with(id, state, 0.0, Color(0)) }
    /// [`spinner_status`](Self::spinner_status) with every argument.
    pub fn spinner_status_with(&mut self, id: &str, state: BusyState, radius: f32, color: Color) {
        let key = self.get_id(id);
        let r = spinner_radius_of(radius, self.get_font_size());
        let (visible, mn, _) = self.ld_reserve(v2(r * 2.0, r * 2.0));
        let (changed, shown) = self.track_busy(key, state, BusyState::Idle);
        let tt = self.anim().anim_clock(id_off(key, 2), true, 1.0, changed);
        let ap = AnimParams { duration: 0.2, ..AnimParams::default() };
        let pr = self.anim().anim_presence(id_off(key, 1), state != BusyState::Idle, &ap);
        if !visible || !pr.visible { return; }
        let t = self.ld_window();
        let col = self.ld_text_col(color);
        self.paint_status(t, v2(mn.x + r, mn.y + r), r, BusyState::from_i32(shown), tt, col, pr.t);
    }

    /// A button that turns into a spinner / tick / cross. Returns true only when clicked while Idle.
    ///
    /// Uses `size = Vec2::ZERO`; [`busy_button_with`](Self::busy_button_with) takes every argument.
    pub fn busy_button(&mut self, label: &str, state: BusyState) -> bool { self.busy_button_with(label, state, Vec2::ZERO) }
    /// [`busy_button`](Self::busy_button) with every argument.
    ///
    /// A button that turns into a spinner / tick / cross. Returns true only when clicked while Idle.
    pub fn busy_button_with(&mut self, label: &str, state: BusyState, size: Vec2) -> bool {
        let shown_label = label_end(label);
        let ts = self.calc_text_size_with(shown_label, false, -1.0);
        let h = if size.y > 0.0 { size.y } else { self.get_frame_height() };
        let w = if size.x > 0.0 { size.x } else { vmax(ts.x, h) + self.style.frame_padding.x * 2.0 };
        self.push_id(label);
        let pressed = self.button_with("##busy", v2(w, h));
        self.pop_id();
        let mn = self.get_item_rect_min();
        let mx = self.get_item_rect_max();
        let key = self.get_id(label);
        let (changed, shown) = self.track_busy(key, state, BusyState::Busy);
        let tt = self.anim().anim_clock(id_off(key, 2), true, 1.0, changed);
        let ap = AnimParams { duration: 0.18, ..AnimParams::default() };
        let k = self.anim().anim_bool(id_off(key, 1), state != BusyState::Idle, &ap);
        let t = self.ld_window();
        let c = v2((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5);
        if k < 1.0 {
            let slide = if self.anim().is_motion_reduced() { 0.0 } else { -k * h * 0.25 };
            let col = self.ld_style_col(StyleColor::Text, 1.0 - k);
            self.dl_text(t, v2(c.x - ts.x * 0.5, c.y - ts.y * 0.5 + slide), col, shown_label.as_bytes(), 0.0);
        }
        if k > 0.0 {
            let r = h * 0.3;
            let slide = if self.anim().is_motion_reduced() { 0.0 } else { (1.0 - k) * h * 0.25 };
            let col = self.ld_style_col(StyleColor::Text, 1.0);
            self.paint_status(t, v2(c.x, c.y + slide), r, BusyState::from_i32(shown), tt, col, k);
        }
        pressed && state == BusyState::Idle
    }

    // -----------------------------------------------------------------------
    // Skeletons
    // -----------------------------------------------------------------------

    /// Shimmering placeholder (size 0 = the space left x one text line).
    ///
    /// Uses `size = Vec2::ZERO`, `rounding = 4.0`; [`skeleton_with`](Self::skeleton_with) takes every argument.
    pub fn skeleton(&mut self) { self.skeleton_with(Vec2::ZERO, 4.0) }
    /// [`skeleton`](Self::skeleton) with every argument.
    ///
    /// Shimmering placeholder (size 0 = the space left x one text line).
    pub fn skeleton_with(&mut self, size: Vec2, rounding: f32) {
        let mut size = size;
        if size.x <= 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = self.get_text_line_height(); }
        let (vis, mn, mx) = self.ld_reserve(size);
        if !vis { return; }
        let t = self.ld_window();
        let (base, hi) = (self.ld_style_col(StyleColor::FrameBg, 1.0), self.ld_style_col(StyleColor::Text, 0.10));
        self.draw_shimmer_rect(t, mn, mx, rounding, base, hi);
    }

    /// `lines` shimmering text lines (the last one shorter); line_height <= 0 = the text line height.
    ///
    /// Uses `line_height = 0.0`; [`skeleton_text_with`](Self::skeleton_text_with) takes every argument.
    pub fn skeleton_text(&mut self, lines: i32) { self.skeleton_text_with(lines, 0.0) }
    /// [`skeleton_text`](Self::skeleton_text) with every argument.
    ///
    /// `lines` shimmering text lines (the last one shorter); line_height <= 0 = the text line height.
    pub fn skeleton_text_with(&mut self, lines: i32, line_height: f32) {
        let lines = if lines < 1 { 1 } else { lines };
        let line_height = if line_height <= 0.0 { self.get_text_line_height() } else { line_height };
        let avail = self.get_content_region_avail().x;
        for i in 0..lines {
            let w = if i == lines - 1 && lines > 1 { avail * 0.6 } else { avail };
            self.skeleton_with(v2(w, line_height), line_height * 0.35);
        }
    }

    /// `skeleton_circle` with the default arguments.
    ///
    /// Uses `radius = 0.0`; [`skeleton_circle_with`](Self::skeleton_circle_with) takes every argument.
    pub fn skeleton_circle(&mut self) { self.skeleton_circle_with(0.0) }
    /// [`skeleton_circle`](Self::skeleton_circle) with every argument.
    pub fn skeleton_circle_with(&mut self, radius: f32) {
        let r = if radius > 0.0 { radius } else { self.get_font_size() };
        self.skeleton_with(v2(r * 2.0, r * 2.0), r);
    }

    // -----------------------------------------------------------------------
    // Overlays & splash
    // -----------------------------------------------------------------------

    /// Dims and disables the group that follows while busy; pair with end_loading_overlay().
    pub fn begin_loading_overlay(&mut self, id: &str, busy: bool) -> bool {
        let key = self.get_id(id);
        let ap = AnimParams { duration: 0.18, easing: Easing::QuadOut, ..AnimParams::default() };
        let a = self.anim().anim_bool(key, busy, &ap);
        self.ld_state().overlays.push(OverlayEntry { id: key, alpha: a, disabled: busy });
        if busy { self.begin_disabled(); }
        self.begin_group();
        a > 0.001
    }

    /// `end_loading_overlay` with the default arguments.
    ///
    /// Uses `label = None`; [`end_loading_overlay_with`](Self::end_loading_overlay_with) takes every argument.
    pub fn end_loading_overlay(&mut self) { self.end_loading_overlay_with(None) }
    /// [`end_loading_overlay`](Self::end_loading_overlay) with every argument.
    pub fn end_loading_overlay_with(&mut self, label: Option<&str>) {
        debug_assert!(!self.ld_state().overlays.is_empty(), "end_loading_overlay() without begin_loading_overlay()");
        let Some(e) = self.ld_state().overlays.pop() else { return };
        self.end_group();
        if e.disabled { self.end_disabled(); }
        if e.alpha <= 0.001 { return; }
        let t = self.ld_window();
        let (mn, mx, rounding) = (self.get_item_rect_min(), self.get_item_rect_max(), self.style.frame_rounding);
        self.paint_overlay(t, mn, mx, e.alpha, label, rounding);
    }

    /// Dims the whole current window with a spinner while busy. Returns true while visible.
    ///
    /// Uses `label = None`; [`loading_overlay_with`](Self::loading_overlay_with) takes every argument.
    pub fn loading_overlay(&mut self, id: &str, busy: bool) -> bool { self.loading_overlay_with(id, busy, None) }
    /// [`loading_overlay`](Self::loading_overlay) with every argument.
    ///
    /// Dims the whole current window with a spinner while busy. Returns true while visible.
    pub fn loading_overlay_with(&mut self, id: &str, busy: bool, label: Option<&str>) -> bool {
        let key = self.get_id(id);
        let ap = AnimParams { duration: 0.18, easing: Easing::QuadOut, ..AnimParams::default() };
        let a = self.anim().anim_bool(key, busy, &ap);
        if a <= 0.001 { return false; }
        let pos = self.get_window_pos();
        let size = self.get_window_size();
        let parent_focused = self.is_window_focused_with(FocusedFlags::ROOT_AND_CHILD_WINDOWS);
        let name = sprintf("##van_overlay_%016llX", &[Arg::U(key.0)]);
        let vars = self.begin_fullscreen_window(pos, size, busy && parent_focused, false);
        if self.begin_with(&name, None, OVERLAY_FLAGS) {
            let t = self.ld_window();
            let rounding = self.style.window_rounding;
            self.paint_overlay(t, pos, v2(pos.x + size.x, pos.y + size.y), a, label, rounding);
        }
        self.end();
        self.pop_style_var_with(vars);
        true
    }

    /// Full-viewport splash. Returns true while visible (including the fade-out).
    ///
    /// Uses `p = &SplashParams::default()`; [`splash_screen_with`](Self::splash_screen_with) takes every argument.
    pub fn splash_screen(&mut self, id: &str, show: bool) -> bool { self.splash_screen_with(id, show, &SplashParams::default()) }
    /// [`splash_screen`](Self::splash_screen) with every argument.
    ///
    /// Full-viewport splash. Returns true while visible (including the fade-out).
    pub fn splash_screen_with(&mut self, id: &str, show: bool, p: &SplashParams) -> bool {
        let key = self.get_id(id);
        let ap = AnimParams { duration: if p.fade_out > 0.0 { p.fade_out } else { 0.01 }, easing: Easing::QuadOut, ..AnimParams::default() };
        let pr = self.anim().anim_presence(key, show, &ap);
        if !pr.visible { return false; }
        let a = pr.t;
        let (vp_pos, vp_size) = {
            let vp = self.get_main_viewport();
            (vp.pos, vp.size)
        };
        let name = sprintf("##van_splash_%016llX", &[Arg::U(key.0)]);
        let vars = self.begin_fullscreen_window(vp_pos, vp_size, show, true);
        if self.begin_with(&name, None, OVERLAY_FLAGS) {
            let t = self.ld_window();
            let mn = vp_pos;
            let mx = v2(vp_pos.x + vp_size.x, vp_pos.y + vp_size.y);
            let mut bg = p.background;
            if is_auto(bg) {
                let wb = self.ld_style_col(StyleColor::WindowBg, 1.0);
                bg = Color::rgba(wb.r(), wb.g(), wb.b(), 255);
            }
            self.dl(t).add_rect_filled(mn, mx, with_alpha(bg, a));
            let c = v2((mn.x + mx.x) * 0.5, (mn.y + mx.y) * 0.5);
            let unit = self.get_font_size();
            let mut y = c.y - unit * 4.0;
            if let Some(logo) = p.draw_logo.clone() {
                let ls = unit * 5.0;
                logo(self.dl(t), v2(c.x - ls * 0.5, y - ls), v2(c.x + ls * 0.5, y), a);
                y += unit * 0.8;
            }
            if let Some(title) = p.title.as_deref() {
                // Title at twice the font size: lay out at 1x, then scale the glyph quads.
                let te = label_end(title);
                let ts1 = self.calc_text_size_with(te, false, -1.0);
                let ts = v2(ts1.x * 2.0, ts1.y * 2.0);
                let at = v2(c.x - ts.x * 0.5, y);
                let vtx0 = self.dl(t).vtx_count() as i32;
                let col = self.ld_style_col(StyleColor::Text, a);
                self.dl_text(t, at, col, te.as_bytes(), 0.0);
                transform_vertices(self.dl(t), vtx0, &Transform::scaling(v2(2.0, 2.0), at));
                y += ts.y + unit * 0.3;
            }
            if let Some(subtitle) = p.subtitle.as_deref() {
                let ts = self.calc_text_size_with(subtitle, false, -1.0);
                let col = self.ld_style_col(StyleColor::TextDisabled, a);
                self.dl_text(t, v2(c.x - ts.x * 0.5, y), col, subtitle.as_bytes(), 0.0);
                y += ts.y;
            }
            y += unit * 1.6;
            let bw = vmin(vp_size.x * 0.4, unit * 24.0);
            let bh = vmax(3.0, unit * 0.22);
            let bmn = v2(c.x - bw * 0.5, y);
            let bmx = v2(c.x + bw * 0.5, y + bh);
            let acc = if is_auto(p.accent) { self.ld_accent_col(COLOR_AUTO) } else { p.accent };
            let track = self.ld_track_col(COLOR_AUTO);
            self.dl(t).add_rect_filled_with(bmn, bmx, with_alpha(track, a), bh * 0.5, DrawFlags::NONE);
            self.push_clip_rounded_rect_with(bmn, bmx, bh * 0.5, Some(t));
            if p.progress >= 0.0 {
                let pp = AnimParams { duration: 0.35, ..AnimParams::default() };
                let v = sat(self.anim().anim_float(id_off(key, 1), sat(p.progress), &pp));
                self.dl(t).add_rect_filled_with(bmn, v2(bmn.x + bw * v, bmx.y), with_alpha(acc, a), bh * 0.5, DrawFlags::NONE);
            } else {
                let ph = self.anim().phase(1.5, 0.0, false);
                let head = ease(Easing::CubicInOut, ph) * bw * 1.4 - bw * 0.2;
                self.dl(t).add_rect_filled_with(v2(bmn.x + head - bw * 0.35, bmn.y), v2(bmn.x + head, bmx.y), with_alpha(acc, a), bh * 0.5, DrawFlags::NONE);
            }
            self.pop_clip_shape();
            y += bh + unit * 0.8;
            if let Some(status) = p.status.as_deref() {
                let ts = self.calc_text_size_with(status, false, -1.0);
                let col = self.ld_style_col(StyleColor::TextDisabled, a);
                self.dl_text(t, v2(c.x - ts.x * 0.5, y), col, status.as_bytes(), 0.0);
            }
        }
        self.end();
        self.pop_style_var_with(vars);
        true
    }

    // -----------------------------------------------------------------------
    // Original 2.0 indicators (vg_loading.vg)
    // -----------------------------------------------------------------------

    fn ld_time(&self) -> f32 { self.time as f32 }

    /// Three pulsing dots (2.0 original; spinner_dots is the 1.x ring).
    ///
    /// Uses `dot_radius = 3.0`, `spacing = 8.0`, `color = Color(0)`; [`pulse_dots_with`](Self::pulse_dots_with) takes every argument.
    pub fn pulse_dots(&mut self, label: &str) { self.pulse_dots_with(label, 3.0, 8.0, Color(0)) }
    /// [`pulse_dots`](Self::pulse_dots) with every argument.
    ///
    /// Three pulsing dots (2.0 original; spinner_dots is the 1.x ring).
    pub fn pulse_dots_with(&mut self, label: &str, dot_radius: f32, spacing: f32, color: Color) {
        let Some(w) = self.current_window else { return };
        let color = if color.a() == 0 { self.style.colors[StyleColor::ButtonActive] } else { color };
        let pos = self.win(w).cursor;
        let time = self.ld_time();
        for i in 0..3 {
            let phase = time * 3.0 - i as f32 * 0.6;
            let scale = 0.5 + 0.5 * phase.sin();
            let r = dot_radius * (0.5 + 0.5 * scale);
            let alpha = (color.a() as f32 * (0.3 + 0.7 * scale)) as u8;
            let dot_col = Color::rgba(color.r(), color.g(), color.b(), alpha);
            let center = v2(pos.x + dot_radius + i as f32 * (dot_radius * 2.0 + spacing), pos.y + dot_radius);
            self.dl(DrawTarget::Window(w)).add_circle_filled_with(center, r, dot_col, 12);
        }
        let total_size = v2(3.0 * dot_radius * 2.0 + 2.0 * spacing, dot_radius * 2.0);
        let bb = Rect::new(pos, pos + total_size);
        let id = hash_str(label, self.id_seed());
        self.item_add(id, bb);
        self.item_size(total_size, -1.0);
    }

    /// Indeterminate horizontal bar.
    ///
    /// Uses `size = Vec2::new(200.0, 4.0)`, `bar_color = Color(0)`, `bg_color = Color(0)`; [`loading_bar_with`](Self::loading_bar_with) takes every argument.
    pub fn loading_bar(&mut self, label: &str) { self.loading_bar_with(label, Vec2::new(200.0, 4.0), Color(0), Color(0)) }
    /// [`loading_bar`](Self::loading_bar) with every argument.
    ///
    /// Indeterminate horizontal bar.
    pub fn loading_bar_with(&mut self, label: &str, size: Vec2, bar_color: Color, bg_color: Color) {
        let Some(w) = self.current_window else { return };
        let mut size = size;
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = 4.0; }
        let bar_color = if bar_color.a() == 0 { self.style.colors[StyleColor::ButtonActive] } else { bar_color };
        let bg_color = if bg_color.a() == 0 { self.style.colors[StyleColor::FrameBg] } else { bg_color };
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, pos + size);
        // Background
        let rounding = size.y * 0.5;
        let t = DrawTarget::Window(w);
        self.dl(t).add_rect_filled_with(bb.min, bb.max, bg_color, rounding, DrawFlags::NONE);
        // Animated bar segment
        let time = self.ld_time();
        let cycle = (time * 0.8) % 1.0;
        let bar_w = size.x * 0.3;
        let eased_pos = cycle;
        let mut bar_start = pos.x + eased_pos * (size.x + bar_w) - bar_w;
        let mut bar_end = bar_start + bar_w;
        // Clamp to bounds
        bar_start = if bar_start < pos.x { pos.x } else { bar_start };
        bar_end = if pos.x + size.x < bar_end { pos.x + size.x } else { bar_end };
        if bar_end > bar_start { self.dl(t).add_rect_filled_with(v2(bar_start, pos.y), v2(bar_end, pos.y + size.y), bar_color, rounding, DrawFlags::NONE); }
        let id = hash_str(label, self.id_seed());
        self.item_add(id, bb);
        self.item_size(size, -1.0);
    }

    /// Determinate ring with the percentage in the middle.
    ///
    /// Uses `radius = 16.0`, `thickness = 3.0`, `fg_color = Color(0)`, `bg_color = Color(0)`; [`circular_progress_with`](Self::circular_progress_with) takes every argument.
    pub fn circular_progress(&mut self, label: &str, fraction: f32) { self.circular_progress_with(label, fraction, 16.0, 3.0, Color(0), Color(0)) }
    /// [`circular_progress`](Self::circular_progress) with every argument.
    ///
    /// Determinate ring with the percentage in the middle.
    pub fn circular_progress_with(&mut self, label: &str, fraction: f32, radius: f32, thickness: f32, fg_color: Color, bg_color: Color) {
        let Some(w) = self.current_window else { return };
        let fg_color = if fg_color.a() == 0 { self.style.colors[StyleColor::ButtonActive] } else { fg_color };
        let bg_color = if bg_color.a() == 0 { Color::rgba(fg_color.r() / 3, fg_color.g() / 3, fg_color.b() / 3, 80) } else { bg_color };
        let pos = self.win(w).cursor;
        let center = v2(pos.x + radius, pos.y + radius);
        let diameter = radius * 2.0;
        let fraction = fraction.clamp(0.0, 1.0);
        // Background ring
        let segments = 24.max(radius as i32);
        let step = TWO_PI / segments as f32;
        let t = DrawTarget::Window(w);
        for i in 0..segments {
            let a0 = step * i as f32 - HALF_PI;
            let a1 = step * (i + 1) as f32 - HALF_PI;
            let p0 = v2(center.x + a0.cos() * radius, center.y + a0.sin() * radius);
            let p1 = v2(center.x + a1.cos() * radius, center.y + a1.sin() * radius);
            self.dl(t).add_line_with(p0, p1, bg_color, thickness);
        }
        // Foreground arc
        let fill_segments = (segments as f32 * fraction) as i32;
        for i in 0..fill_segments {
            let a0 = step * i as f32 - HALF_PI;
            let a1 = step * (i + 1) as f32 - HALF_PI;
            let p0 = v2(center.x + a0.cos() * radius, center.y + a0.sin() * radius);
            let p1 = v2(center.x + a1.cos() * radius, center.y + a1.sin() * radius);
            self.dl(t).add_line_with(p0, p1, fg_color, thickness);
        }
        // Percentage text in center
        let pct = sprintf("%d%%", &[Arg::I((fraction * 100.0) as i32 as i64)]);
        let text_col = self.style.colors[StyleColor::Text];
        self.dl_text(t, v2(center.x - radius * 0.3, center.y - 6.0), text_col, pct.as_bytes(), 0.0);
        let total_size = v2(diameter, diameter);
        let bb = Rect::new(pos, pos + total_size);
        let id = hash_str(label, self.id_seed());
        self.item_add(id, bb);
        self.item_size(total_size, -1.0);
    }

    /// Animated placeholder rectangle with a shimmer band.
    ///
    /// Uses `rounding = 4.0`; [`skeleton_rect_with`](Self::skeleton_rect_with) takes every argument.
    pub fn skeleton_rect(&mut self, size: Vec2) { self.skeleton_rect_with(size, 4.0) }
    /// [`skeleton_rect`](Self::skeleton_rect) with every argument.
    ///
    /// Animated placeholder rectangle with a shimmer band.
    pub fn skeleton_rect_with(&mut self, size: Vec2, rounding: f32) {
        let Some(w) = self.current_window else { return };
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, pos + size);
        let time = self.ld_time();
        let shimmer = (time * 1.5) % 2.0;
        let base = Color::rgba(50, 50, 60, 255);
        let highlight = Color::rgba(70, 70, 85, 255);
        let t = DrawTarget::Window(w);
        let dl = self.dl(t);
        dl.add_rect_filled_with(bb.min, bb.max, base, rounding, DrawFlags::NONE);
        // Animated shimmer band, clipped to the rect.
        let band_w = size.x * 0.4;
        let band_x = pos.x + (shimmer - 0.4) * (size.x + band_w);
        dl.push_clip_rect(Rect::new(bb.min, bb.max));
        if band_x < pos.x + size.x && band_x + band_w > pos.x {
            let x0 = if band_x < pos.x { pos.x } else { band_x };
            let x1 = if pos.x + size.x < band_x + band_w { pos.x + size.x } else { band_x + band_w };
            dl.add_rect_filled_with(v2(x0, pos.y), v2(x1, pos.y + size.y), highlight, rounding, DrawFlags::NONE);
        }
        dl.pop_clip_rect();
        self.item_add(Id(0), bb);
        self.item_size(size, -1.0);
    }

    pub fn skeleton_circle_pulse(&mut self, radius: f32) {
        let Some(w) = self.current_window else { return };
        let pos = self.win(w).cursor;
        let center = v2(pos.x + radius, pos.y + radius);
        let time = self.ld_time();
        let pulse_val = 0.5 + 0.5 * (time * 3.0).sin();
        let base = Color::rgba(50, 50, 60, 255);
        let lit = Color::rgba(70, 70, 85, 255);
        let col = Color::rgba(
            (base.r() as f32 + pulse_val * (lit.r() as i32 - base.r() as i32) as f32) as u8,
            (base.g() as f32 + pulse_val * (lit.g() as i32 - base.g() as i32) as f32) as u8,
            (base.b() as f32 + pulse_val * (lit.b() as i32 - base.b() as i32) as f32) as u8,
            255,
        );
        self.dl(DrawTarget::Window(w)).add_circle_filled_with(center, radius, col, 24);
        let diameter = radius * 2.0;
        let total_size = v2(diameter, diameter);
        let bb = Rect::new(pos, pos + total_size);
        self.item_add(Id(0), bb);
        self.item_size(total_size, -1.0);
    }

    /// `skeleton_text(width, lines, line_height)` of the 2.0 set: `lines` rects
    /// of `width` (the last at 60%), each 60% of `line_height` tall.
    pub fn skeleton_text_width(&mut self, width: f32, lines: i32, line_height: f32) {
        for i in 0..lines {
            let w = if i == lines - 1 { width * 0.6 } else { width };
            self.skeleton_rect(v2(w, line_height * 0.6));
            // Add spacing between lines
            if let Some(win) = self.current_window { self.win_mut(win).cursor.y += line_height * 0.4; }
        }
    }

    /// Thin rotating ring with a gap.
    ///
    /// Uses `radius = 12.0`, `thickness = 2.0`, `color = Color(0)`, `bg_color = Color(0)`, `speed = 1.0`; [`spinner_ring_with`](Self::spinner_ring_with) takes every argument.
    pub fn spinner_ring(&mut self, label: &str) { self.spinner_ring_with(label, 12.0, 2.0, Color(0), Color(0), 1.0) }
    /// [`spinner_ring`](Self::spinner_ring) with every argument.
    ///
    /// Thin rotating ring with a gap.
    pub fn spinner_ring_with(&mut self, label: &str, radius: f32, thickness: f32, color: Color, bg_color: Color, speed: f32) {
        let Some(w) = self.current_window else { return };
        let color = if color.a() == 0 { self.style.colors[StyleColor::ButtonActive] } else { color };
        let pos = self.win(w).cursor;
        let center = v2(pos.x + radius, pos.y + radius);
        let bg_color = if bg_color.a() == 0 { self.style.colors[StyleColor::FrameBg] } else { bg_color };
        let t = DrawTarget::Window(w);
        self.dl(t).add_circle_with(center, radius, bg_color, 0, thickness);
        let time = self.ld_time() * speed;
        let start = time % TWO_PI;
        let gap = core::f32::consts::PI * 0.4;
        let arc_length = TWO_PI - gap;
        let segments = 16.max((radius * 1.5) as i32);
        let step = arc_length / segments as f32;
        for i in 0..segments {
            let a0 = start + step * i as f32;
            let a1 = start + step * (i + 1) as f32;
            let p0 = v2(center.x + a0.cos() * radius, center.y + a0.sin() * radius);
            let p1 = v2(center.x + a1.cos() * radius, center.y + a1.sin() * radius);
            self.dl(t).add_line_with(p0, p1, color, thickness);
        }
        let diameter = radius * 2.0;
        let total_size = v2(diameter, diameter);
        let bb = Rect::new(pos, pos + total_size);
        let id = hash_str(label, self.id_seed());
        self.item_add(id, bb);
        self.item_size(total_size, -1.0);
    }

    /// Dots that bounce up and down.
    ///
    /// Uses `dot_count = 3`, `dot_radius = 3.0`, `spacing = 8.0`, `color = Color(0)`, `bounce_height = 6.0`; [`bounce_dots_with`](Self::bounce_dots_with) takes every argument.
    pub fn bounce_dots(&mut self, label: &str) { self.bounce_dots_with(label, 3, 3.0, 8.0, Color(0), 6.0) }
    /// [`bounce_dots`](Self::bounce_dots) with every argument.
    ///
    /// Dots that bounce up and down.
    pub fn bounce_dots_with(&mut self, label: &str, dot_count: i32, dot_radius: f32, spacing: f32, color: Color, bounce_height: f32) {
        let dot_count = dot_count.clamp(1, 64);
        let Some(w) = self.current_window else { return };
        let color = if color.a() == 0 { self.style.colors[StyleColor::ButtonActive] } else { color };
        let pos = self.win(w).cursor;
        let time = self.ld_time();
        for i in 0..dot_count {
            let phase = time * 4.0 - i as f32 * 0.5;
            let bounce = phase.sin().abs();
            let y_offset = -bounce * bounce_height;
            let center = v2(pos.x + dot_radius + i as f32 * (dot_radius * 2.0 + spacing), pos.y + dot_radius + bounce_height + y_offset);
            self.dl(DrawTarget::Window(w)).add_circle_filled_with(center, dot_radius, color, 12);
        }
        let total_w = dot_count as f32 * dot_radius * 2.0 + (dot_count - 1) as f32 * spacing;
        let total_h = dot_radius * 2.0 + bounce_height;
        let total_size = v2(total_w, total_h);
        let bb = Rect::new(pos, pos + total_size);
        let id = hash_str(label, self.id_seed());
        self.item_add(id, bb);
        self.item_size(total_size, -1.0);
    }

    /// Three dots with a wave animation on a pill.
    ///
    /// Uses `dot_radius = 3.0`, `spacing = 6.0`, `color = Color(0)`; [`typing_indicator_with`](Self::typing_indicator_with) takes every argument.
    pub fn typing_indicator(&mut self) { self.typing_indicator_with(3.0, 6.0, Color(0)) }
    /// [`typing_indicator`](Self::typing_indicator) with every argument.
    ///
    /// Three dots with a wave animation on a pill.
    pub fn typing_indicator_with(&mut self, dot_radius: f32, spacing: f32, color: Color) {
        let Some(w) = self.current_window else { return };
        let color = if color.a() == 0 { self.style.colors[StyleColor::TextDisabled] } else { color };
        let pos = self.win(w).cursor;
        let time = self.ld_time();
        // Background pill
        let total_w = 3.0 * dot_radius * 2.0 + 2.0 * spacing + 16.0;
        let total_h = dot_radius * 2.0 + 12.0;
        let bg = Color::rgba(80, 80, 90, 200);
        let t = DrawTarget::Window(w);
        self.dl(t).add_rect_filled_with(pos, pos + v2(total_w, total_h), bg, total_h * 0.5, DrawFlags::NONE);
        for i in 0..3 {
            let phase = time * 2.5 - i as f32 * 0.4;
            let s = phase.sin();
            let scale = 0.6 + 0.4 * if 0.0 < s { s } else { 0.0 };
            let center = v2(pos.x + 8.0 + dot_radius + i as f32 * (dot_radius * 2.0 + spacing), pos.y + total_h * 0.5);
            let dot_col = Color::rgba(color.r(), color.g(), color.b(), (color.a() as f32 * scale) as u8);
            self.dl(t).add_circle_filled_with(center, dot_radius * scale, dot_col, 12);
        }
        let total_size = v2(total_w, total_h);
        let bb = Rect::new(pos, pos + total_size);
        self.item_add(Id(0), bb);
        self.item_size(total_size, -1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_widgets_draw() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(900.0, 700.0));
        let splash = SplashParams { title: Some("VanGUI".into()), subtitle: Some("Loading".into()), status: Some("assets".into()), progress: 0.5, ..SplashParams::default() };
        for f in 0..8 {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(800.0, 650.0));
            let _ = ctx.begin("loading");
            for (i, style) in [SpinnerStyle::Arc, SpinnerStyle::Classic, SpinnerStyle::Comet, SpinnerStyle::Dots, SpinnerStyle::Bars, SpinnerStyle::Pulse, SpinnerStyle::Typing, SpinnerStyle::Orbit, SpinnerStyle::DualRing, SpinnerStyle::Ring].into_iter().enumerate() {
                let p = SpinnerParams { style, ..SpinnerParams::default() };
                ctx.spinner_ex(&format!("s{i}"), true, &p);
                ctx.same_line();
            }
            ctx.new_line();
            ctx.spinner("a");
            ctx.spinner_dots("d");
            ctx.indeterminate_bar("ib");
            ctx.progress_ring_ex("pr", 0.6, &ProgressRingParams { format: Some("%.0f%%".into()), ..ProgressRingParams::default() });
            ctx.progress_bar_smooth_with("pb", 0.4, Vec2::ZERO, Some("40%##x"), COLOR_AUTO);
            ctx.progress_bar_buffered("pbb", 0.3, 0.6);
            ctx.progress_segments("ps", 2.5, 5);
            ctx.countdown_ring("cd", 2.5, 10.0);
            ctx.spinner_status("st", if f < 4 { BusyState::Busy } else { BusyState::Success });
            let _ = ctx.busy_button("Save", if f < 4 { BusyState::Idle } else { BusyState::Error });
            ctx.skeleton_text(3);
            ctx.skeleton_circle();
            ctx.begin_loading_overlay("ov", true);
            ctx.text("behind the overlay");
            ctx.end_loading_overlay_with(Some("Working"));
            ctx.pulse_dots("pd");
            ctx.loading_bar("lb");
            ctx.circular_progress("cp", 0.75);
            ctx.skeleton_text_width(200.0, 3, 14.0);
            ctx.skeleton_circle_pulse(10.0);
            ctx.spinner_ring("sr");
            ctx.bounce_dots("bd");
            ctx.typing_indicator();
            ctx.loading_overlay_with("wov", f < 6, Some("Loading"));
            ctx.end();
            ctx.splash_screen_with("splash", f < 3, &splash);
            ctx.render();
        }
        assert_eq!(ctx.get_loading_style().overlay_dim, 0.6);
        assert!(ctx.draw_data().total_vtx_count > 0);
    }
}
