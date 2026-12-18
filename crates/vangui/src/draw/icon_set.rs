//! The drawn icon set (port of `src/draw/vg_icon_set.vg`, `include/vangui/draw/vg_icons.h`
//! and `vg_icons_utf8.h`, the 1.x vangui_icons).
//!
//! Line-art icons drawn straight into a draw list: one stroke weight, round
//! caps and joins, filleted corners, on a 24 x 24 grid. They scale to any
//! size, take any colour and can be animated per frame.
//!
//! * Drawing — [`Context::draw_icon`] / [`Context::draw_icon_ex`] (colour,
//!   weight, style, draw-on trim, rotation, scale, offset, alpha).
//! * Styles — Outline, Duotone (closed shapes washed with a second colour),
//!   Filled (closed shapes solid, details knocked out).
//! * Widgets — [`Context::icon`], [`Context::icon_button_ex`],
//!   [`Context::icon_label_button`], [`Context::icon_text`].
//! * In text — [`Context::add_icon_font`] puts the set into a font as
//!   private-use glyphs, so any label can carry one (see [`icon_utf8`]).
//! * Motion — morphs (menu ↔ close, play ↔ pause, ...), transitions between
//!   any two icons, [`Context::animated_icon`].
//! * Registry — [`Context::register_icon`] (draw with an [`IconPen`]),
//!   [`Context::register_icon_svg`].
//! * Cache — static icons are tessellated once per size and copied after.
//!
//! The registry, overrides and the cache belong to the context. C++ → Rust:
//! `VgIcon` is [`Icon`] (an id: the built-ins are `Icon::SAVE` etc., registered
//! icons get ids from [`Icon::USER_FIRST`]); `VgIconDrawFn` + `void*` is an
//! [`IconDrawFn`] closure; the `VgIcon` overload of `icon_button` is
//! [`Context::icon_button_ex`] (the procedural one keeps the name).

#![allow(clippy::excessive_precision)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::anim::motion::{ease, AnimParams, Easing, SpringParams};
use crate::core::context::{Context, DrawTarget};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, DrawIdx, Id, Rect, Vec2, Vec4};
use crate::draw::draw_list::{DrawFlags, DrawList};
use crate::draw::svg::{parse_svg, parse_svg_path, Svg, SvgShape};
use crate::draw::vector::{fill_contours, fill_path, fillet_points, path_length, stroke_fillet, stroke_path, FillRule, Stroke, VectorCap,
                          VectorJoin};
use crate::text::font::{FontAtlas, FONT_ATLAS_RECT_INVALID};

const PI: f32 = std::f32::consts::PI;
/// Grid size: 24 units across.
pub const GRID: f32 = 24.0;
/// Designed stroke weight in grid units.
pub const STROKE: f32 = 2.0;
/// Default corner fillet in grid units.
pub const RADIUS: f32 = 2.0;
/// Fine fillet in grid units.
pub const FINE: f32 = 1.0;
const CODEPOINT_BASE: u32 = 0xE000;
const MAX_USER_ICONS: usize = 1024;
const CACHE_MAX: usize = 2048;

#[inline] fn cos(x: f32) -> f32 { x.cos() }
#[inline] fn sin(x: f32) -> f32 { x.sin() }
#[inline] #[allow(dead_code)] fn sqrt(x: f32) -> f32 { x.sqrt() }
#[inline] #[allow(dead_code)] fn atan2(y: f32, x: f32) -> f32 { y.atan2(x) }
#[inline] #[allow(dead_code)] fn fabs(x: f32) -> f32 { x.abs() }
#[inline] #[allow(dead_code)] fn tan(x: f32) -> f32 { x.tan() }

/// An icon id (`VgIcon`): a built-in (`Icon::SAVE`, ...) or a registered icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Icon(pub i32);

impl Icon {
    /// register_icon() hands out ids from here.
    pub const USER_FIRST: Icon = Icon(1024);
    /// No icon.
    pub const NONE: Icon = Icon(-1);
}

/// Icon look (`VgIconStyle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum IconStyle {
    /// Strokes only (the designed look).
    #[default]
    Outline = 0,
    /// Closed shapes washed with the secondary colour.
    Duotone,
    /// Closed shapes solid; details inside them knocked out in the secondary colour.
    Filled,
}

/// How to draw an icon (`VgIconParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconParams {
    /// `Color(0)` = text colour.
    pub color: Color,
    /// Duotone wash / filled knock-out; `Color(0)` = color at 28% / the window background.
    pub secondary: Color,
    /// Stroke width in pixels; 0 = size / 12 (the designed weight).
    pub thickness: f32,
    pub style: IconStyle,
    /// Draw-on: 0..1 of the icon's total stroke length.
    pub trim: f32,
    /// Radians, about the centre.
    pub rotation: f32,
    /// About the centre.
    pub scale: f32,
    pub offset: Vec2,
    pub alpha: f32,
}

impl Default for IconParams {
    fn default() -> Self {
        IconParams { color: Color(0), secondary: Color(0), thickness: 0.0, style: IconStyle::Outline, trim: 1.0, rotation: 0.0, scale: 1.0,
                     offset: Vec2::ZERO, alpha: 1.0 }
    }
}

/// Two-state morphs between related icons (t = 0 the first, t = 1 the second).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconMorph {
    /// Three bars fold into a cross.
    MenuClose = 0,
    /// The triangle splits into two bars.
    PlayPause,
    /// The vertical bar closes.
    PlusMinus,
    /// The plus turns 45 degrees into a cross.
    PlusClose,
    /// Disclosure arrow turns.
    ChevronRightDown,
    /// Arrow swings round.
    ArrowLeftRight,
    /// Tick redraws as a cross.
    CheckCross,
    /// The slash draws across.
    EyeEyeOff,
    /// The shackle lifts and swings.
    LockUnlock,
    /// The slash draws across.
    MicMute,
}

/// Motion presets for [`Context::animated_icon`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum IconMotion {
    #[default]
    None = 0,
    /// Continuous rotation (refresh, loader, gear).
    Spin,
    /// Gentle scale breathing.
    Pulse,
    /// Bell ring: a damped wobble every couple of seconds.
    Shake,
    /// Springs up when `active` turns on.
    Pop,
    /// Hops.
    Bounce,
    /// Draws itself when it appears (and again when `active` turns on).
    DrawOn,
    /// Small continuous rock.
    Wiggle,
    /// Fades in and out (recording, live).
    Blink,
}

/// A registered icon drawing: called with the grid pen.
pub type IconDrawFn = Rc<dyn Fn(&IconPen<'_, '_>)>;

#[inline] fn ic_sub(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x - b.x, a.y - b.y) }
#[inline] fn ic_add(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x + b.x, a.y + b.y) }
#[inline] fn ic_mul(a: Vec2, s: f32) -> Vec2 { Vec2::new(a.x * s, a.y * s) }
#[inline] fn ic_lensq(a: Vec2) -> f32 { a.x * a.x + a.y * a.y }
#[inline] fn ic_lerpf(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
#[inline] fn ic_vmin(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
#[inline] fn ic_vmax(a: f32, b: f32) -> f32 { if a > b { a } else { b } }
#[inline] fn ic_clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }
#[inline]
fn ic_smooth(t: f32) -> f32 {
    let t = ic_clamp01(t);
    t * t * (3.0 - 2.0 * t)
}
#[inline]
fn ic_scale_alpha(c: Color, k: f32) -> Color {
    let a = c.a() as f32 * ic_clamp01(k);
    Color::rgba(c.r(), c.g(), c.b(), (a + 0.5) as u8)
}
#[inline] fn ic_alpha_of(c: Color) -> f32 { c.a() as f32 / 255.0 }

/// Segments for an arc of `radius` pixels over `angle` at a 0.2 px chord error.
fn ic_arc_steps(radius: f32, angle: f32) -> i32 {
    let tol = 0.2f32;
    if radius <= tol { return 2; }
    let da = 2.0 * (1.0 - tol / radius).acos();
    let n = (angle.abs() / ic_vmax(da, 1e-3)).ceil() as i32;
    n.clamp(2, 256)
}

fn ic_point_in_poly(pt: Vec2, p: &[Vec2]) -> bool {
    let n = p.len();
    let mut inside = false;
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        if ((p[i].y > pt.y) != (p[j].y > pt.y)) && (pt.x < (p[j].x - p[i].x) * (pt.y - p[i].y) / (p[j].y - p[i].y) + p[i].x) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// -- Point generators (pixels) -------------------------------------------------------

fn ic_arc_into(out: &mut Vec<Vec2>, c: Vec2, rx: f32, ry: f32, a0: f32, a1: f32, hw: f32) {
    let n = ic_arc_steps(ic_vmax(rx, ry) + hw, a1 - a0);
    for i in 0..=n {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        out.push(Vec2::new(c.x + a.cos() * rx, c.y + a.sin() * ry));
    }
}

/// A closed ring from 12 o'clock, clockwise, so a trimmed ring grows like a clock hand.
fn ic_ring_into(out: &mut Vec<Vec2>, c: Vec2, rx: f32, ry: f32, hw: f32) {
    let mut n = ic_arc_steps(ic_vmax(rx, ry) + hw, PI * 2.0);
    if n < 12 { n = 12; }
    for i in 0..n {
        let a = -PI * 0.5 + i as f32 / n as f32 * PI * 2.0;
        out.push(Vec2::new(c.x + a.cos() * rx, c.y + a.sin() * ry));
    }
}

/// A closed rounded rectangle from the middle of its top edge, clockwise.
fn ic_round_rect_into(out: &mut Vec<Vec2>, mut a: Vec2, mut b: Vec2, r: f32, hw: f32) {
    if a.x > b.x { core::mem::swap(&mut a.x, &mut b.x); }
    if a.y > b.y { core::mem::swap(&mut a.y, &mut b.y); }
    let r = ic_vmax(0.0, ic_vmin(r, ic_vmin(b.x - a.x, b.y - a.y) * 0.5));
    out.push(Vec2::new((a.x + b.x) * 0.5, a.y));
    if r <= 0.0 {
        out.push(Vec2::new(b.x, a.y));
        out.push(b);
        out.push(Vec2::new(a.x, b.y));
        out.push(a);
        return;
    }
    let cs = [Vec2::new(b.x - r, a.y + r), Vec2::new(b.x - r, b.y - r), Vec2::new(a.x + r, b.y - r), Vec2::new(a.x + r, a.y + r)];
    let steps = ic_arc_steps(r + hw, PI * 0.5);
    for (k, c) in cs.iter().enumerate() {
        let a0 = -PI * 0.5 + k as f32 * PI * 0.5;
        for i in 0..=steps {
            let ang = a0 + PI * 0.5 * i as f32 / steps as f32;
            out.push(Vec2::new(c.x + ang.cos() * r, c.y + ang.sin() * r));
        }
    }
}

/// Adaptive flattening of a cubic (p0 excluded).
fn ic_cubic_into(out: &mut Vec<Vec2>, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, level: i32) {
    let (dx, dy) = (p3.x - p0.x, p3.y - p0.y);
    let d2 = ((p1.x - p3.x) * dy - (p1.y - p3.y) * dx).abs();
    let d3 = ((p2.x - p3.x) * dy - (p2.y - p3.y) * dx).abs();
    let tol = 0.15f32;
    if (d2 + d3) * (d2 + d3) < tol * tol * (dx * dx + dy * dy) || level > 10 {
        out.push(p3);
        return;
    }
    let (p01, p12, p23) = (ic_mul(ic_add(p0, p1), 0.5), ic_mul(ic_add(p1, p2), 0.5), ic_mul(ic_add(p2, p3), 0.5));
    let (p012, p123) = (ic_mul(ic_add(p01, p12), 0.5), ic_mul(ic_add(p12, p23), 0.5));
    let m = ic_mul(ic_add(p012, p123), 0.5);
    ic_cubic_into(out, p0, p01, p012, m, level + 1);
    ic_cubic_into(out, m, p123, p23, p3, level + 1);
}

// -- The recorder ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrimKind {
    Stroke,
    Fill,
}

#[derive(Clone, Copy, Debug)]
struct Contour {
    first: usize,
    count: usize,
    closed: bool,
}

#[derive(Clone, Copy, Debug)]
struct Prim {
    kind: PrimKind,
    rule: FillRule,
    cap: VectorCap,
    join: VectorJoin,
    c0: usize,
    cn: usize,
    /// Stroke width, pixels.
    weight: f32,
    /// 0..1.
    alpha: f32,
    lo: Vec2,
    hi: Vec2,
    /// Its centre: which body a detail belongs to.
    rep: Vec2,
}

/// What a pen recorded: contours and primitives (strokes / fills).
#[derive(Debug)]
struct Rec {
    pts: Vec<Vec2>,
    contours: Vec<Contour>,
    prims: Vec<Prim>,
    /// Applied to what is recorded next (morph fades).
    alpha: f32,
}

impl Default for Rec {
    fn default() -> Self { Rec { pts: Vec::new(), contours: Vec::new(), prims: Vec::new(), alpha: 1.0 } }
}

fn ic_bounds(r: &Rec, pr: &mut Prim) {
    let (mut lo, mut hi) = (Vec2::new(1e30, 1e30), Vec2::new(-1e30, -1e30));
    for c in pr.c0..pr.c0 + pr.cn {
        let ct = r.contours[c];
        for q in &r.pts[ct.first..ct.first + ct.count] {
            lo.x = ic_vmin(lo.x, q.x);
            lo.y = ic_vmin(lo.y, q.y);
            hi.x = ic_vmax(hi.x, q.x);
            hi.y = ic_vmax(hi.y, q.y);
        }
    }
    pr.lo = lo;
    pr.hi = hi;
    pr.rep = Vec2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5);
}

fn ic_finish_prim(r: &mut Rec, mut pr: Prim) {
    ic_bounds(r, &mut pr);
    r.prims.push(pr);
}

/// Where a pen's marks go: a recording (the icon set's own drawing), or
/// straight into a draw list (a pen made by hand: Outline, its own stroke).
enum Sink<'d> {
    Record(Rec),
    Draw(&'d mut DrawList),
}

/// The grid pen (`VgIconPen`): the coordinates, weights and helpers the
/// built-in set is drawn with, for writing your own icons. Grid units: 24
/// across, origin top left; angles in radians, clockwise from +X (y down).
/// Closed shapes (rect, circle, ellipse, closed paths) are what the Duotone
/// and Filled styles fill.
pub struct IconPen<'s, 'd> {
    /// Where grid (0, 0) lands.
    pub origin: Vec2,
    /// One grid unit in pixels.
    pub u: f32,
    /// Colour and weight.
    pub s: Stroke,
    sink: &'s RefCell<Sink<'d>>,
    /// begin() / to() / end() composite path (pixels).
    pending: &'s RefCell<Vec<Vec2>>,
}

type P<'s, 'd> = IconPen<'s, 'd>;

/// Draws with a pen made by hand: marks go straight into `dl` with the pen's
/// own stroke (Outline), as a C++ `VgIconPen` built without a recorder does.
pub fn with_icon_pen<R>(dl: &mut DrawList, origin: Vec2, u: f32, s: Stroke, f: impl FnOnce(&IconPen<'_, '_>) -> R) -> R {
    let sink = RefCell::new(Sink::Draw(dl));
    let pending = RefCell::new(Vec::new());
    let pen = IconPen { origin, u, s, sink: &sink, pending: &pending };
    f(&pen)
}

fn ic_emit_stroke(p: &P<'_, '_>, inp: &[Vec2], mut closed: bool, fillet_px: f32, cap: VectorCap, join: VectorJoin, weight: f32) {
    let mut c: Vec<Vec2> = Vec::with_capacity(inp.len());
    for &q in inp {
        if let Some(&last) = c.last() {
            if ic_lensq(ic_sub(q, last)) < 1e-8 { continue; }
        }
        c.push(q);
    }
    // A closed path must not repeat its first point: the zero-length seam gives the
    // fillet no direction and it scribbles.
    if closed {
        while c.len() > 2 && ic_lensq(ic_sub(*c.last().expect("point"), c[0])) < 1e-6 { c.pop(); }
    }
    if c.len() < 2 { return; }
    if closed && c.len() < 3 { closed = false; }
    if path_length(&c, closed) < 1e-3 { return; }
    let w = if weight > 0.0 { weight } else { p.s.thickness };
    let mut sink = p.sink.borrow_mut();
    match &mut *sink {
        Sink::Draw(dl) => {
            let mut s = p.s;
            s.thickness = w;
            s.cap = cap;
            s.join = join;
            if fillet_px > 0.0 && c.len() >= 3 { stroke_fillet(dl, &c, fillet_px, &s, closed); } else { stroke_path(dl, &c, &s, closed); }
        }
        Sink::Record(r) => {
            let first = r.pts.len();
            if fillet_px > 0.0 && c.len() >= 3 {
                let room = c.len() * 40 + 4;
                let mut buf = vec![Vec2::ZERO; room];
                let m = fillet_points(&c, fillet_px, closed, &mut buf);
                r.pts.extend_from_slice(&buf[..m]);
            } else {
                r.pts.extend_from_slice(&c);
            }
            let ct = Contour { first, count: r.pts.len() - first, closed };
            let pr = Prim { kind: PrimKind::Stroke, rule: FillRule::NonZero, cap, join, c0: r.contours.len(), cn: 1, weight: w, alpha: r.alpha,
                            lo: Vec2::ZERO, hi: Vec2::ZERO, rep: Vec2::ZERO };
            r.contours.push(ct);
            ic_finish_prim(r, pr);
        }
    }
}

fn ic_emit_fill(p: &P<'_, '_>, cs: &[&[Vec2]], rule: FillRule, alpha: f32) {
    let mut sink = p.sink.borrow_mut();
    match &mut *sink {
        Sink::Draw(dl) => fill_contours(dl, cs, ic_scale_alpha(p.s.color, alpha), rule),
        Sink::Record(r) => {
            let mut pr = Prim { kind: PrimKind::Fill, rule, cap: VectorCap::Butt, join: VectorJoin::Miter, c0: r.contours.len(), cn: 0,
                                weight: 0.0, alpha: r.alpha * alpha, lo: Vec2::ZERO, hi: Vec2::ZERO, rep: Vec2::ZERO };
            for c in cs {
                if c.len() < 3 { continue; }
                let ct = Contour { first: r.pts.len(), count: c.len(), closed: true };
                r.pts.extend_from_slice(c);
                r.contours.push(ct);
            }
            pr.cn = r.contours.len() - pr.c0;
            if pr.cn > 0 { ic_finish_prim(r, pr); }
        }
    }
}

fn ic_emit_fill_poly(p: &P<'_, '_>, pts: &[Vec2]) { ic_emit_fill(p, &[pts], FillRule::NonZero, 1.0); }

// -- Rendering a recording ----------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Paint {
    pri: Color,
    sec: Color,
    style: IconStyle,
    trim: f32,
}

impl Default for Paint {
    fn default() -> Self { Paint { pri: Color(0), sec: Color(0), style: IconStyle::Outline, trim: 1.0 } }
}

fn ic_prim_length(r: &Rec, p: &Prim) -> f32 {
    let mut l = 0.0f32;
    for c in p.c0..p.c0 + p.cn {
        let ct = r.contours[c];
        l += path_length(&r.pts[ct.first..ct.first + ct.count], ct.closed);
    }
    // A solid mark takes a quarter of its outline: it fades in as the stroke reaches it.
    if p.kind == PrimKind::Fill { ic_vmax(1.0, l * 0.25) } else { l }
}

fn ic_draw_prim(dl: &mut DrawList, r: &Rec, p: &Prim, col: Color, progress: f32) {
    if progress <= 0.0 { return; }
    let col = ic_scale_alpha(col, p.alpha);
    if p.kind == PrimKind::Stroke {
        let ct = r.contours[p.c0];
        let mut s = Stroke::with(col, p.weight, p.cap, p.join);
        if progress < 1.0 { s.trim_end = progress; }
        stroke_path(dl, &r.pts[ct.first..ct.first + ct.count], &s, ct.closed);
        return;
    }
    let cs: Vec<&[Vec2]> = (p.c0..p.c0 + p.cn).map(|c| &r.pts[r.contours[c].first..r.contours[c].first + r.contours[c].count]).collect();
    fill_contours(dl, &cs, ic_scale_alpha(col, progress), p.rule);
}

/// A detail belongs to a body when it lies wholly within it: its box inside
/// the body's box and its centre inside the outline.
fn ic_inside_body(r: &Rec, body: &Prim, p: &Prim) -> bool {
    let tol = p.weight * 0.5 + 0.5;
    if p.lo.x < body.lo.x - tol || p.lo.y < body.lo.y - tol || p.hi.x > body.hi.x + tol || p.hi.y > body.hi.y + tol { return false; }
    let ct = r.contours[body.c0];
    ic_point_in_poly(p.rep, &r.pts[ct.first..ct.first + ct.count])
}

fn ic_render(dl: &mut DrawList, r: &Rec, pt: &Paint) {
    let n = r.prims.len();
    if n == 0 { return; }
    // Draw-on: the trim runs through the primitives in the order they were drawn.
    let mut progress = vec![1.0f32; n];
    if pt.trim < 1.0 {
        let total: f32 = r.prims.iter().map(|p| ic_prim_length(r, p)).sum();
        let budget = ic_clamp01(pt.trim) * total;
        let mut acc = 0.0f32;
        for (i, pr) in r.prims.iter().enumerate() {
            let l = ic_prim_length(r, pr);
            progress[i] = if l > 0.0 { ic_clamp01((budget - acc) / l) } else { 1.0 };
            acc += l;
        }
    }
    if pt.style == IconStyle::Outline {
        for (p, &pr) in r.prims.iter().zip(&progress).take(n) { ic_draw_prim(dl, r, p, pt.pri, pr); }
        return;
    }
    // Bodies: closed outlines that do not sit inside an earlier one.
    let mut bodies: Vec<usize> = Vec::new();
    let mut is_body = vec![false; n];
    for (i, p) in r.prims.iter().enumerate().take(n) {
        if p.kind != PrimKind::Stroke || !r.contours[p.c0].closed || r.contours[p.c0].count < 3 { continue; }
        let nested = bodies.iter().any(|&b| ic_inside_body(r, &r.prims[b], p));
        if !nested {
            bodies.push(i);
            is_body[i] = true;
        }
    }
    if pt.style == IconStyle::Duotone {
        for &b in &bodies {
            let body = &r.prims[b];
            let ct = r.contours[body.c0];
            fill_path(dl, &r.pts[ct.first..ct.first + ct.count], ic_scale_alpha(pt.sec, body.alpha * progress[b]));
        }
        for (p, &pr) in r.prims.iter().zip(&progress).take(n) { ic_draw_prim(dl, r, p, pt.pri, pr); }
        return;
    }
    // Filled: bodies solid, anything drawn inside one knocked out in the secondary colour.
    for &b in &bodies {
        let body = &r.prims[b];
        let ct = r.contours[body.c0];
        fill_path(dl, &r.pts[ct.first..ct.first + ct.count], ic_scale_alpha(pt.pri, body.alpha * progress[b]));
    }
    for i in 0..n {
        let p = &r.prims[i];
        let inside = !is_body[i] && bodies.iter().any(|&b| ic_inside_body(r, &r.prims[b], p));
        ic_draw_prim(dl, r, p, if inside { pt.sec } else { pt.pri }, progress[i]);
    }
}

fn ic_rotate_recording(r: &mut Rec, c: Vec2, angle: f32) {
    let (cs, sn) = (angle.cos(), angle.sin());
    for q in &mut r.pts {
        let (x, y) = (q.x - c.x, q.y - c.y);
        *q = Vec2::new(c.x + x * cs - y * sn, c.y + x * sn + y * cs);
    }
    let mut prims = core::mem::take(&mut r.prims);
    for p in &mut prims { ic_bounds(r, p); }
    r.prims = prims;
}

// -- The pen -------------------------------------------------------------------------

/// Keeps the shoulders clear of the head at small scales (see `figure`).
fn ic_neck_drop(k: f32) -> f32 {
    let gap = 3.4 * k;
    let want = STROKE + 0.9;
    if gap < want { want - gap } else { 0.0 }
}

impl<'s, 'd> IconPen<'s, 'd> {
    /// Grid point to pixels.
    pub fn at(&self, x: f32, y: f32) -> Vec2 { Vec2::new(self.origin.x + x * self.u, self.origin.y + y * self.u) }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let q = [self.at(x0, y0), self.at(x1, y1)];
        ic_emit_stroke(self, &q, false, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    /// Open or closed run of (x, y) pairs, corners rounded by `fillet` grid units.
    pub fn path(&self, xy: &[f32], closed: bool, fillet: f32) {
        let pairs = xy.len() / 2;
        if pairs < 2 { return; }
        let t: Vec<Vec2> = (0..pairs).map(|i| self.at(xy[i * 2], xy[i * 2 + 1])).collect();
        ic_emit_stroke(self, &t, closed, fillet * self.u, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    pub fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let mut t = Vec::new();
        ic_round_rect_into(&mut t, self.at(x0, y0), self.at(x1, y1), r * self.u, self.s.thickness * 0.5);
        ic_emit_stroke(self, &t, true, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32) { self.ellipse(cx, cy, r, r); }

    pub fn ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32) {
        if rx <= 0.0 || ry <= 0.0 { return; }
        let mut t = Vec::new();
        ic_ring_into(&mut t, self.at(cx, cy), rx * self.u, ry * self.u, self.s.thickness * 0.5);
        ic_emit_stroke(self, &t, true, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    pub fn arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) { self.ellipse_arc(cx, cy, r, r, a0, a1); }

    pub fn ellipse_arc(&self, cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32) {
        if rx <= 0.0 || ry <= 0.0 || a0 == a1 { return; }
        let mut t = Vec::new();
        let full = (a1 - a0).abs() >= PI * 2.0 - 1e-3;
        ic_arc_into(&mut t, self.at(cx, cy), rx * self.u, ry * self.u, a0, a1, self.s.thickness * 0.5);
        if full { t.pop(); }
        ic_emit_stroke(self, &t, full, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    pub fn curve(&self, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) {
        let mut t = vec![self.at(x0, y0)];
        ic_cubic_into(&mut t, self.at(x0, y0), self.at(x1, y1), self.at(x2, y2), self.at(x3, y3), 0);
        ic_emit_stroke(self, &t, false, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    pub fn dashed(&self, x0: f32, y0: f32, x1: f32, y1: f32, dash: f32, gap: f32) {
        let (a, b) = (self.at(x0, y0), self.at(x1, y1));
        let l = ic_lensq(ic_sub(b, a)).sqrt();
        if l <= 0.0 || dash <= 0.0 { return; }
        if gap <= 0.0 {
            self.line(x0, y0, x1, y1);
            return;
        }
        let d = ic_mul(ic_sub(b, a), 1.0 / l);
        let (dp, period) = (dash * self.u, (dash + gap) * self.u);
        let mut s0 = 0.0f32;
        while s0 < l {
            let q = [ic_add(a, ic_mul(d, s0)), ic_add(a, ic_mul(d, ic_vmin(s0 + dp, l)))];
            ic_emit_stroke(self, &q, false, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
            s0 += period;
        }
    }

    pub fn dashed_ring(&self, cx: f32, cy: f32, r: f32, dash: f32, gap: f32) {
        if r <= 0.0 || dash <= 0.0 { return; }
        if gap <= 0.0 {
            self.circle(cx, cy, r);
            return;
        }
        let circ = PI * 2.0 * r;
        let mut s0 = 0.0f32;
        while s0 < circ - 1e-4 {
            let mut t = Vec::new();
            ic_arc_into(&mut t, self.at(cx, cy), r * self.u, r * self.u, s0 / r, ic_vmin(s0 + dash, circ) / r, self.s.thickness * 0.5);
            ic_emit_stroke(self, &t, false, 0.0, VectorCap::Round, VectorJoin::Round, 0.0);
            s0 += dash + gap;
        }
    }

    /// A solid dot sized in stroke widths, so it carries the lines' weight.
    pub fn dot(&self, cx: f32, cy: f32, weights: f32) {
        let rad = self.s.thickness * 0.5 * weights;
        if rad <= 0.0 { return; }
        let mut t = Vec::new();
        ic_ring_into(&mut t, self.at(cx, cy), rad, rad, 0.0);
        ic_emit_fill_poly(self, &t);
    }

    /// A solid disc of radius `r` grid units.
    pub fn disc(&self, cx: f32, cy: f32, r: f32) {
        if r <= 0.0 { return; }
        let mut t = Vec::new();
        ic_ring_into(&mut t, self.at(cx, cy), r * self.u, r * self.u, 0.0);
        ic_emit_fill_poly(self, &t);
    }

    /// A solid polygon of (x, y) pairs.
    pub fn fill(&self, xy: &[f32]) {
        let pairs = xy.len() / 2;
        if pairs < 3 { return; }
        let t: Vec<Vec2> = (0..pairs).map(|i| self.at(xy[i * 2], xy[i * 2 + 1])).collect();
        ic_emit_fill_poly(self, &t);
    }

    /// Covers exactly what rect() with the same arguments would outline.
    pub fn fill_rect(&self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        let hw = self.s.thickness * 0.5;
        let mut a = self.at(ic_vmin(x0, x1), ic_vmin(y0, y1));
        let mut b = self.at(ic_vmax(x0, x1), ic_vmax(y0, y1));
        a = Vec2::new(a.x - hw, a.y - hw);
        b = Vec2::new(b.x + hw, b.y + hw);
        let mut t = Vec::new();
        ic_round_rect_into(&mut t, a, b, r * self.u + hw, 0.0);
        ic_emit_fill_poly(self, &t);
    }

    /// Composite path: begin(), then to() / arc_to() / curve_to(), then end().
    pub fn begin(&self) { self.pending.borrow_mut().clear(); }

    pub fn to(&self, x: f32, y: f32) {
        let q = self.at(x, y);
        self.pending.borrow_mut().push(q);
    }

    pub fn arc_to(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        let c = self.at(cx, cy);
        ic_arc_into(&mut self.pending.borrow_mut(), c, r * self.u, r * self.u, a0, a1, self.s.thickness * 0.5);
    }

    pub fn curve_to(&self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        let (c1, c2, e) = (self.at(c1x, c1y), self.at(c2x, c2y), self.at(x, y));
        let mut pd = self.pending.borrow_mut();
        if pd.is_empty() { pd.push(c1); }
        let p0 = *pd.last().expect("point");
        ic_cubic_into(&mut pd, p0, c1, c2, e, 0);
    }

    pub fn end(&self, closed: bool, fillet: f32) {
        let pd = core::mem::take(&mut *self.pending.borrow_mut());
        ic_emit_stroke(self, &pd, closed, fillet * self.u, VectorCap::Round, VectorJoin::Round, 0.0);
    }

    /// A head over a pair of shoulders at scale k.
    pub fn figure(&self, cx: f32, cy: f32, k: f32) {
        self.circle(cx, cy - 4.6 * k, 3.4 * k);
        self.arc(cx, cy + 8.6 * k + ic_neck_drop(k), 6.4 * k, PI, PI * 2.0);
    }

    /// The shoulders cut short on one side, so a second figure can stand there.
    pub fn figure_half(&self, cx: f32, cy: f32, k: f32, keep_right: bool) {
        let sy = cy + 8.6 * k + ic_neck_drop(k);
        self.circle(cx, cy - 4.6 * k, 3.4 * k);
        if keep_right { self.arc(cx, sy, 6.4 * k, PI * 1.5, PI * 2.0); } else { self.arc(cx, sy, 6.4 * k, PI, PI * 1.5); }
    }

    /// A chevron pointing along (dx, dy).
    pub fn chevron(&self, cx: f32, cy: f32, reach: f32, span: f32, dx: f32, dy: f32) {
        if dx != 0.0 {
            self.path(&[cx - reach * dx, cy - span, cx + reach * dx, cy, cx - reach * dx, cy + span], false, FINE);
        } else {
            self.path(&[cx - span, cy - reach * dy, cx, cy + reach * dy, cx + span, cy - reach * dy], false, FINE);
        }
    }

    pub fn arrow(&self, x0: f32, y0: f32, x1: f32, y1: f32, head: f32) {
        self.line(x0, y0, x1, y1);
        let (dx, dy) = (x1 - x0, y1 - y0);
        if dx * dx + dy * dy < 1e-8 { return; }
        self.arrow_head(x1, y1, dy.atan2(dx), head);
    }

    /// A head of barb length `head` on (x, y) pointing along `angle`.
    pub fn arrow_head(&self, x: f32, y: f32, angle: f32, head: f32) {
        #[allow(clippy::approx_constant)] // the C++ literal 0.7071f: not FRAC_1_SQRT_2's bits
        let (ux, uy, c) = (angle.cos(), angle.sin(), 0.7071f32);
        self.path(&[x - (ux * c - uy * c) * head, y - (uy * c + ux * c) * head, x, y, x - (ux * c + uy * c) * head, y - (uy * c - ux * c) * head],
                  false, FINE);
    }

    pub fn check(&self, cx: f32, cy: f32, k: f32) {
        self.path(&[cx - 4.8 * k, cy, cx - 1.6 * k, cy + 3.4 * k, cx + 4.8 * k, cy - 3.8 * k], false, FINE);
    }

    pub fn ex(&self, cx: f32, cy: f32, r: f32) {
        self.line(cx - r, cy - r, cx + r, cy + r);
        self.line(cx + r, cy - r, cx - r, cy + r);
    }

    pub fn plus(&self, cx: f32, cy: f32, r: f32) {
        self.line(cx - r, cy, cx + r, cy);
        self.line(cx, cy - r, cx, cy + r);
    }

    pub fn star(&self, cx: f32, cy: f32, r: f32, filled: bool) {
        let mut xy = [0.0f32; 20];
        for i in 0..10 {
            let a = -PI * 0.5 + i as f32 * PI / 5.0;
            let rr = if (i & 1) != 0 { r * 0.44 } else { r };
            xy[i * 2] = cx + a.cos() * rr;
            xy[i * 2 + 1] = cy + a.sin() * rr;
        }
        if filled { self.fill(&xy); } else { self.path(&xy, true, FINE); }
    }

    /// The same pen on a grid shrunk about the icon's centre; the stroke keeps its weight.
    pub fn scaled(&self, k: f32) -> IconPen<'s, 'd> {
        let u = self.u * k;
        let shift = GRID * 0.5 * (self.u - u);
        IconPen { origin: Vec2::new(self.origin.x + shift, self.origin.y + shift), u, s: self.s, sink: self.sink, pending: self.pending }
    }

    fn fade_next(&self, a: f32) {
        if let Sink::Record(r) = &mut *self.sink.borrow_mut() { r.alpha = ic_clamp01(a); }
    }
}

// -- The drawings (one function per shape family, then the id dispatch) ------------------------

#[allow(clippy::all)]
mod drawn {
    use super::*;




    // ── Shell ─────────────────────────────────────────────────────────────────────

    pub(super) fn people(p: &P, n: i32) {
        if n >= 3 {
            // The outer pair sit at 5.0 / 19.0: their shoulders run 3.7 wide, which from
            // 4.6 reached past the 1-unit margin and clipped.
            p.figure(12.0, 10.4, 0.80);
            p.figure_half(5.0, 12.0, 0.60, false);
            p.figure_half(19.0, 12.0, 0.60, true);
        } else {
            p.figure(9.4, 10.6, 0.80);
            p.figure_half(17.6, 11.4, 0.64, true);
        }
    }

    pub(super) fn backpack(p: &P) {
        p.rect(5.0, 6.4, 19.0, 21.0, 3.2);
        p.arc(12.0, 6.8, 3.4, PI, PI * 2.0);
        p.line(5.0, 13.2, 19.0, 13.2);
        p.rect(9.4, 15.8, 14.6, 21.0, FINE);
    }

    pub(super) fn cart(p: &P) {
        p.path(&[2.0, 3.2, 4.8, 3.2, 7.2, 15.0, 19.2, 15.0, 21.2, 6.8, 5.6, 6.8], false, FINE);
        p.circle(8.8, 19.8, 1.7);
        p.circle(17.8, 19.8, 1.7);
    }

    pub(super) fn shield(p: &P, with_star: bool) {
        p.path(&[12.0, 2.4, 20.0, 5.6, 20.0, 12.2, 12.0, 21.2, 4.0, 12.2, 4.0, 5.6], true, RADIUS);
        if with_star { p.star(12.0, 10.6, 4.2, true); }
    }

    pub(super) fn house_plus(p: &P) {
        p.path(&[2.8, 11.6, 12.0, 3.2, 21.2, 11.6], false, RADIUS);
        p.path(&[5.2, 10.2, 5.2, 20.8, 18.8, 20.8, 18.8, 10.2], false, RADIUS);
        p.plus(12.0, 15.8, 3.0);
    }

    pub(super) fn door(p: &P, out: bool) {
        if out {
            p.path(&[12.6, 3.2, 3.8, 3.2, 3.8, 20.8, 12.6, 20.8], false, RADIUS);
            p.arrow(10.2, 12.0, 20.4, 12.0, 3.6);
        } else {
            p.path(&[11.4, 3.2, 20.2, 3.2, 20.2, 20.8, 11.4, 20.8], false, RADIUS);
            p.arrow(13.8, 12.0, 3.6, 12.0, 3.6);
        }
    }

    pub(super) fn crosshair(p: &P) {
        p.circle(12.0, 12.0, 7.2);
        p.line(12.0, 1.8, 12.0, 6.2);
        p.line(12.0, 17.8, 12.0, 22.2);
        p.line(1.8, 12.0, 6.2, 12.0);
        p.line(17.8, 12.0, 22.2, 12.0);
        p.dot(12.0, 12.0, 1.3);
    }

    pub(super) fn trophy(p: &P) {
        p.path(&[7.0, 3.0, 17.0, 3.0, 16.4, 11.2, 12.0, 14.2, 7.6, 11.2], true, RADIUS);
        p.arc(6.4, 6.2, 3.2, PI * 0.45, PI * 1.5);
        p.arc(17.6, 6.2, 3.2, -PI * 0.5, PI * 0.55);
        p.line(12.0, 14.2, 12.0, 17.8);
        p.path(&[8.4, 21.0, 9.4, 17.8, 14.6, 17.8, 15.6, 21.0], true, FINE);
    }

    pub(super) fn gear(p: &P) {
        // Eight teeth as short radial strokes outside a ring. An outlined cog silhouette
        // closes up the moment the icon is small; at one stroke weight these stay teeth.
        p.circle(12.0, 12.0, 6.4);
        p.circle(12.0, 12.0, 2.6);
        for i in 0..8i32 {
            let a: f32 = (i as f32) * PI / 4.0 + PI / 8.0;
            p.line(12.0 + cos(a) * 6.4, 12.0 + sin(a) * 6.4, 12.0 + cos(a) * 10.0,
                   12.0 + sin(a) * 10.0);
        }
    }

    pub(super) fn newspaper(p: &P) {
        p.path(&[18.6, 7.0, 21.6, 7.0, 21.6, 18.4, 18.6, 19.6], false, FINE);
        p.rect(2.4, 4.4, 18.6, 19.6, RADIUS);
        p.rect(5.0, 7.4, 10.2, 12.2, FINE);
        p.line(12.8, 8.0, 16.2, 8.0);
        p.line(12.8, 11.6, 16.2, 11.6);
        p.line(5.0, 15.2, 16.2, 15.2);
        p.line(5.0, 17.4, 16.2, 17.4);
    }

    pub(super) fn envelope(p: &P) {
        p.rect(2.4, 5.2, 21.6, 18.8, RADIUS);
        p.path(&[2.4, 6.6, 12.0, 13.2, 21.6, 6.6], false, FINE);
    }

    pub(super) fn power(p: &P) {
        p.arc(12.0, 12.8, 7.8, -PI * 0.36, PI * 1.36);
        p.line(12.0, 2.6, 12.0, 11.2);
    }

    pub(super) fn question(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.curve(8.6, 9.2, 8.8, 5.4, 15.4, 5.6, 14.4, 9.6);
        p.curve(14.4, 9.6, 13.6, 11.8, 12.0, 12.2, 12.0, 14.6);
        p.dot(12.0, 17.6, 1.15);
    }

    pub(super) fn calendar(p: &P) {
        p.rect(3.2, 5.2, 20.8, 21.0, RADIUS);
        p.line(3.2, 10.0, 20.8, 10.0);
        p.line(8.2, 2.8, 8.2, 7.2);
        p.line(15.8, 2.8, 15.8, 7.2);
        p.check(12.0, 15.6, 0.92);
    }

    // ── Combat ────────────────────────────────────────────────────────────────────

    pub(super) fn skull(p: &P) {
        // Cranium, cheeks and jaw as one outline; the sockets and the nose are solid, which
        // is what a skull is -- holes. An outline plus solid marks keeps it legible at 16 px.
        p.path(&[4.4, 15.4, 4.4, 10.4, 12.0, 2.8, 19.6, 10.4, 19.6, 15.4, 16.2, 17.4, 16.2,
                20.8, 7.8, 20.8, 7.8, 17.4], true, 3.4);
        p.disc(8.9, 11.6, 2.2);
        p.disc(15.1, 11.6, 2.2);
        p.fill(&[12.0, 14.0, 13.4, 16.8, 10.6, 16.8]);
        p.line(10.3, 18.2, 10.3, 20.8);
        p.line(13.7, 18.2, 13.7, 20.8);
    }

    pub(super) fn explosion(p: &P) {
        // A blast has to be irregular in both the angles and the radii. Even spacing reads
        // as a star however uneven the radii: seven spikes, none opposite another.
        const K_DEG: [f32; 14] = [-90.0, -62.0, -28.0, 8.0, 42.0, 74.0, 110.0, 140.0, 168.0, 198.0, 228.0, 258.0, 292.0, 322.0];
        const K_R: [f32; 14] = [9.9, 4.3, 8.4, 4.8, 9.5, 4.1, 9.0, 4.7, 9.8, 4.2, 8.2, 4.9, 9.4, 4.4];
        let mut xy = [0.0f32; 28];
        for i in 0..14usize {
            let a: f32 = K_DEG[i] * PI / 180.0;
            xy[i * 2] = 12.0 + cos(a) * K_R[i];
            xy[i * 2 + 1] = 12.0 + sin(a) * K_R[i];
        }
        p.path(&xy, true, 0.35);
    }

    pub(super) fn flame(p: &P) {
        p.begin();
        p.to(12.0, 2.4);
        p.curve_to(18.4, 9.0, 19.2, 14.6, 15.4, 18.4);
        p.curve_to(12.2, 22.0, 6.4, 21.2, 5.2, 16.0);
        p.curve_to(4.2, 11.4, 8.8, 8.0, 12.0, 2.4);
        p.end(true, 0.0);
        p.begin();
        p.to(12.0, 11.8);
        p.curve_to(14.8, 14.6, 14.4, 17.8, 12.2, 19.2);
        p.curve_to(9.6, 17.8, 9.2, 14.6, 12.0, 11.8);
        p.end(true, 0.0);
    }

    pub(super) fn knife(p: &P) {
        // A knife reads as one when the blade is a long wedge running to a point.
        p.path(&[2.4, 13.2, 13.0, 8.4, 13.0, 14.4], true, FINE);   // the blade
        p.line(13.6, 6.8, 13.6, 15.8);                               // the guard, across its root
        p.rect(14.6, 9.8, 21.6, 13.0, FINE);                        // the grip
    }

    pub(super) fn grenade(p: &P) {
        p.circle(11.2, 14.6, 6.4);
        p.rect(9.6, 4.8, 12.8, 8.0, FINE);
        p.arc(15.2, 5.2, 2.8, -PI * 0.95, PI * 0.25);
    }

    // A round stood on its base, nose up.
    pub(super) fn round_up(p: &P, cx: f32, top: f32, k: f32) {
        let w: f32 = 2.6 * k;
        p.path(&[cx - w, top + 4.6 * k, cx - w, top + 2.8 * k, cx, top, cx + w, top + 2.8 * k, cx + w, top + 4.6 * k], false, FINE);
        p.rect(cx - w, top + 4.6 * k, cx + w, top + 11.8 * k, FINE);
    }

    // ── Weapons: receiver, barrel, grip, stock, so they read as a family ─────────

    pub(super) fn rifle(p: &P) {
        p.rect(5.6, 9.8, 15.4, 13.8, FINE);
        p.line(15.4, 11.2, 22.2, 11.2);
        p.line(9.6, 13.8, 8.4, 18.4);
        p.rect(10.8, 13.8, 13.4, 19.2, FINE);
        p.line(1.8, 11.8, 5.6, 11.8);
        p.line(9.4, 8.2, 12.4, 8.2);
    }

    pub(super) fn smg(p: &P) {
        p.rect(6.6, 9.4, 15.0, 13.2, FINE);
        p.line(15.0, 10.8, 20.8, 10.8);
        p.line(10.0, 13.2, 8.8, 18.0);
        p.rect(12.0, 13.2, 14.4, 17.4, FINE);
        p.line(2.8, 11.2, 6.6, 11.2);
    }

    pub(super) fn sniper(p: &P) {
        p.rect(6.0, 11.2, 15.6, 14.6, FINE);
        p.line(15.6, 12.6, 22.4, 12.6);
        p.rect(8.6, 6.6, 16.0, 9.2, FINE);
        p.line(10.4, 9.2, 10.4, 11.2);
        p.line(14.2, 9.2, 14.2, 11.2);
        p.line(10.2, 14.6, 9.0, 19.0);
        p.line(1.6, 12.8, 6.0, 12.8);
    }

    pub(super) fn shotgun(p: &P) {
        p.rect(6.0, 10.2, 14.6, 13.6, FINE);
        p.line(14.6, 10.8, 22.2, 10.8);
        p.line(14.6, 13.0, 22.2, 13.0);
        p.line(9.6, 13.6, 8.4, 18.2);
        p.line(1.8, 11.8, 6.0, 11.8);
    }

    pub(super) fn machinegun(p: &P) {
        p.rect(6.6, 8.8, 15.4, 12.6, FINE);
        p.line(15.4, 10.2, 22.2, 10.2);
        p.line(10.2, 12.6, 9.0, 16.6);
        p.circle(13.2, 17.4, 3.6);
        p.line(1.8, 10.8, 6.6, 10.8);
    }

    pub(super) fn pistol(p: &P) {
        p.rect(3.6, 6.8, 19.2, 10.8, FINE);
        p.path(&[7.8, 10.8, 6.4, 19.4, 11.6, 19.4, 12.0, 10.8], false, FINE);
        p.arc(11.2, 11.6, 2.8, 0.0, PI * 0.75);
    }

    pub(super) fn c4(p: &P) {
        p.rect(3.0, 7.8, 21.0, 19.0, RADIUS);
        p.rect(9.2, 4.4, 14.8, 7.8, FINE);
        p.line(3.0, 13.4, 21.0, 13.4);
        p.dot(17.2, 10.6, 1.1);
    }

    pub(super) fn rocket(p: &P) {
        p.path(&[12.0, 2.4, 15.6, 8.2, 15.6, 15.8, 8.4, 15.8, 8.4, 8.2], true, RADIUS);
        p.path(&[8.4, 11.6, 4.2, 16.8, 8.4, 16.8], false, FINE);
        p.path(&[15.6, 11.6, 19.8, 16.8, 15.6, 16.8], false, FINE);
        p.circle(12.0, 9.4, 1.8);
        p.path(&[9.8, 18.0, 12.0, 21.6, 14.2, 18.0], false, FINE);
    }

    // ── Kit ───────────────────────────────────────────────────────────────────────

    pub(super) fn helmet(p: &P) {
        p.arc(12.0, 15.0, 8.4, PI, PI * 2.0);
        p.rect(2.6, 15.0, 21.4, 18.4, FINE);
        p.line(12.0, 6.8, 12.0, 9.6);
    }

    pub(super) fn vest(p: &P) {
        // One garment: a neck cut out of the top, shoulders, and the arm holes taken out of
        // the sides, with a single plate seam across it. What makes it armour is the neck
        // and the arm holes, so those have to be in the silhouette.
        p.path(&[9.2, 3.4, 14.8, 3.4, 15.2, 5.8, 18.8, 6.8, 20.4, 10.0, 18.2, 11.4, 18.2, 20.6,
                5.8, 20.6, 5.8, 11.4, 3.6, 10.0, 5.2, 6.8, 8.8, 5.8], true, RADIUS);
        p.line(5.8, 14.2, 18.2, 14.2);
    }

    pub(super) fn boots(p: &P) {
        p.path(&[6.2, 3.6, 11.0, 3.6, 11.0, 13.4, 20.2, 16.4, 20.2, 19.4, 6.2, 19.4], true, RADIUS);
        p.line(6.2, 7.6, 11.0, 7.6);
        p.line(6.2, 10.6, 11.0, 10.6);
    }

    pub(super) fn gloves(p: &P) {
        p.path(&[7.0, 10.4, 7.0, 5.4, 9.4, 5.4, 9.4, 9.8], false, FINE);
        p.path(&[9.4, 9.4, 9.4, 3.8, 11.8, 3.8, 11.8, 9.4], false, FINE);
        p.path(&[11.8, 9.4, 11.8, 4.4, 14.2, 4.4, 14.2, 9.8], false, FINE);
        p.path(&[14.2, 10.4, 14.2, 6.2, 16.6, 6.2, 16.6, 11.6], false, FINE);
        p.path(&[7.0, 10.0, 7.0, 16.4, 10.0, 20.4, 15.0, 20.4, 16.6, 16.6, 16.6, 11.2], false, RADIUS);
        p.path(&[7.0, 12.6, 4.2, 14.2, 5.0, 17.0, 7.4, 17.4], false, FINE);
    }

    pub(super) fn mask(p: &P) {
        p.path(&[4.2, 12.8, 4.2, 7.8, 12.0, 3.2, 19.8, 7.8, 19.8, 12.8, 15.4, 15.4, 15.4, 18.6, 8.6,
                18.6, 8.6, 15.4], true, 3.2);
        p.disc(8.9, 10.0, 2.1);
        p.disc(15.1, 10.0, 2.1);
        p.circle(12.0, 19.4, 2.4);
    }

    pub(super) fn magazine(p: &P) {
        p.rect(8.6, 3.2, 15.4, 20.8, RADIUS);
        p.line(8.6, 7.4, 15.4, 7.4);
        p.line(8.6, 11.4, 15.4, 11.4);
        p.line(8.6, 15.4, 15.4, 15.4);
    }

    pub(super) fn scope(p: &P) {
        p.rect(4.2, 9.2, 19.8, 14.8, 2.8);
        p.line(2.2, 8.2, 2.2, 15.8);
        p.line(21.8, 8.2, 21.8, 15.8);
        p.rect(10.4, 5.8, 13.6, 9.2, FINE);
    }

    pub(super) fn suppressor(p: &P) {
        p.line(2.2, 12.0, 8.6, 12.0);
        p.rect(8.6, 8.4, 21.8, 15.6, 2.6);
        p.line(13.0, 8.4, 13.0, 15.6);
        p.line(17.4, 8.4, 17.4, 15.6);
    }

    pub(super) fn laser(p: &P) {
        p.rect(2.6, 8.8, 10.0, 15.2, FINE);
        p.line(10.0, 12.0, 21.6, 12.0);
        p.dot(11.8, 12.0, 1.2);
    }

    pub(super) fn grip(p: &P) {
        p.line(4.2, 4.8, 19.8, 4.8);
        p.rect(9.4, 4.8, 14.6, 20.8, RADIUS);
        p.line(9.4, 10.4, 14.6, 10.4);
        p.line(9.4, 14.4, 14.6, 14.4);
    }

    // ── Numbers and money ─────────────────────────────────────────────────────────

    pub(super) fn medal(p: &P) {
        p.line(7.2, 2.6, 10.6, 9.2);
        p.line(16.8, 2.6, 13.4, 9.2);
        p.circle(12.0, 15.4, 6.0);
        p.star(12.0, 15.4, 3.2, true);
    }

    pub(super) fn crown(p: &P) {
        p.path(&[3.0, 18.0, 4.6, 6.4, 9.4, 11.6, 12.0, 4.6, 14.6, 11.6, 19.4, 6.4, 21.0, 18.0], true, FINE);
        p.line(5.4, 20.8, 18.6, 20.8);
    }

    pub(super) fn rank_chevrons(p: &P, with_bar: bool) {
        p.chevron(12.0, 7.6, 4.2, 7.8, 0.0, -1.0);
        p.chevron(12.0, 13.6, 4.2, 7.8, 0.0, -1.0);
        if with_bar { p.line(4.2, 20.2, 19.8, 20.2); }
    }

    pub(super) fn graph(p: &P) {
        p.path(&[3.6, 3.0, 3.6, 20.4, 21.0, 20.4], false, FINE);
        p.line(8.2, 20.4, 8.2, 13.6);
        p.line(12.8, 20.4, 12.8, 8.6);
        p.line(17.4, 20.4, 17.4, 15.6);
    }

    pub(super) fn trend(p: &P, up: bool) {
        if up {
            p.path(&[2.8, 17.2, 9.2, 10.8, 13.0, 14.6, 21.2, 6.4], false, FINE);
            p.path(&[15.6, 6.4, 21.2, 6.4, 21.2, 12.0], false, FINE);
        } else {
            p.path(&[2.8, 6.8, 9.2, 13.2, 13.0, 9.4, 21.2, 17.6], false, FINE);
            p.path(&[15.6, 17.6, 21.2, 17.6, 21.2, 12.0], false, FINE);
        }
    }

    pub(super) fn coin(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.line(12.0, 6.6, 12.0, 17.4);
        p.arc(12.0, 9.6, 2.8, PI * 0.85, PI * 2.1);
        p.arc(12.0, 14.4, 2.8, -PI * 0.1, PI * 1.15);
    }

    pub(super) fn cash(p: &P) {
        p.rect(2.2, 6.2, 21.8, 17.8, RADIUS);
        p.circle(12.0, 12.0, 3.2);
        p.line(5.8, 9.6, 5.8, 14.4);
        p.line(18.2, 9.6, 18.2, 14.4);
    }

    pub(super) fn gem(p: &P) {
        p.path(&[7.6, 3.6, 16.4, 3.6, 21.0, 10.0, 12.0, 20.6, 3.0, 10.0], true, FINE);
        p.line(3.0, 10.0, 21.0, 10.0);
        p.path(&[7.6, 3.6, 9.4, 10.0, 12.0, 20.6], false, FINE);
        p.path(&[16.4, 3.6, 14.6, 10.0, 12.0, 20.6], false, FINE);
    }

    pub(super) fn price_tag(p: &P) {
        p.path(&[11.2, 2.8, 21.2, 12.8, 12.8, 21.2, 2.8, 11.2, 2.8, 2.8], true, RADIUS);
        p.dot(7.2, 7.2, 1.3);
    }

    pub(super) fn padlock(p: &P, open: bool) {
        let cx: f32 = if open { 15.8 } else { 12.0 };
        p.arc(cx, 9.6, 4.4, PI, PI * 2.0);
        if !open { p.line(cx - 4.4, 9.6, cx - 4.4, 11.4); }
        p.line(cx + 4.4, 9.6, cx + 4.4, 11.4);
        p.rect(4.6, 11.4, 19.4, 20.8, RADIUS);
        p.dot(12.0, 16.0, 1.2);
    }

    pub(super) fn crate_icon(p: &P) {
        p.rect(3.2, 8.2, 20.8, 20.8, FINE);
        p.rect(2.0, 4.6, 22.0, 8.2, FINE);
        p.line(9.2, 8.2, 9.2, 20.8);
        p.line(14.8, 8.2, 14.8, 20.8);
    }

    pub(super) fn gift(p: &P) {
        p.rect(2.8, 8.4, 21.2, 12.4, FINE);
        p.rect(4.6, 12.4, 19.4, 20.8, FINE);
        p.line(12.0, 8.4, 12.0, 20.8);
        p.arc(8.8, 5.8, 2.8, -PI * 0.08, PI * 1.08);
        p.arc(15.2, 5.8, 2.8, -PI * 0.08, PI * 1.08);
    }

    pub(super) fn key(p: &P) {
        p.circle(7.6, 9.8, 4.6);
        p.dot(7.6, 9.8, 1.2);
        p.line(10.8, 13.0, 20.4, 20.8);
        p.line(17.0, 18.0, 19.0, 15.8);
        p.line(19.6, 20.0, 21.4, 17.8);
    }

    pub(super) fn percent(p: &P) {
        p.circle(7.2, 7.2, 3.4);
        p.circle(16.8, 16.8, 3.4);
        p.line(19.2, 4.8, 4.8, 19.2);
    }

    // Clockwise round from three o'clock, the head at the top right pointing on round. There
    // the head's barbs run straight up and straight back and stay on the grid; anywhere
    // higher the upper barb runs off the top.
    pub(super) fn refresh(p: &P) {
        let a1: f32 = PI * 1.75;
        p.arc(12.0, 12.0, 8.4, 0.0, a1);
        p.arrow_head(12.0 + 8.4 * cos(a1), 12.0 + 8.4 * sin(a1), a1 + PI * 0.5, 4.0);
    }

    pub(super) fn timer(p: &P) {
        p.circle(12.0, 14.2, 7.8);
        p.path(&[15.4, 14.2, 12.0, 14.2, 12.0, 9.8], false, 0.0);
        p.line(9.4, 2.8, 14.6, 2.8);
        p.line(12.0, 2.8, 12.0, 6.4);
    }

    pub(super) fn trash(p: &P) {
        p.line(3.0, 6.6, 21.0, 6.6);
        p.path(&[9.2, 6.6, 9.2, 3.6, 14.8, 3.6, 14.8, 6.6], false, FINE);
        p.path(&[5.6, 6.6, 6.8, 20.8, 17.2, 20.8, 18.4, 6.6], false, FINE);
        p.line(10.4, 10.4, 10.8, 17.2);
        p.line(13.6, 10.4, 13.2, 17.2);
    }

    // ── People, matches, interface ────────────────────────────────────────────────

    pub(super) fn bubble(p: &P, x0: f32, y0: f32, x1: f32, y1: f32, tail_left: bool) {
        p.rect(x0, y0, x1, y1, RADIUS);
        if tail_left {
            p.path(&[x0 + 2.6, y1, x0 + 2.2, y1 + 3.4, x0 + 6.6, y1], false, FINE);
        } else {
            p.path(&[x1 - 2.6, y1, x1 - 2.2, y1 + 3.4, x1 - 6.6, y1], false, FINE);
        }
    }

    pub(super) fn mic_body(p: &P) {
        p.rect(9.2, 2.6, 14.8, 13.4, 2.8);
        p.arc(12.0, 12.0, 5.6, 0.0, PI);
        p.line(12.0, 17.6, 12.0, 21.2);
    }

    pub(super) fn speaker(p: &P, muted: bool) {
        p.path(&[2.4, 9.4, 6.6, 9.4, 11.4, 4.6, 11.4, 19.4, 6.6, 14.6, 2.4, 14.6], true, FINE);
        if muted {
            p.ex(17.8, 12.0, 3.0);
        } else {
            p.arc(12.8, 12.0, 4.2, -PI * 0.36, PI * 0.36);
            p.arc(12.8, 12.0, 7.6, -PI * 0.36, PI * 0.36);
        }
    }

    pub(super) fn person_mark(p: &P, kind: i32) {
        p.figure(9.6, 11.0, 0.78);
        if kind == 0 {
            p.plus(18.2, 8.4, 2.8);
        } else if kind == 1 {
            p.line(15.4, 8.4, 21.0, 8.4);
        } else {
            p.circle(17.8, 7.8, 3.8);
            p.line(15.1, 10.5, 20.5, 5.1);
        }
    }

    pub(super) fn map_icon(p: &P) {
        p.path(&[2.8, 6.2, 9.0, 3.4, 15.0, 6.8, 21.2, 4.0, 21.2, 17.8, 15.0, 20.6, 9.0, 17.2, 2.8, 20.0], true, FINE);
        p.line(9.0, 3.4, 9.0, 17.2);
        p.line(15.0, 6.8, 15.0, 20.6);
    }

    pub(super) fn flag(p: &P) {
        p.line(5.2, 2.8, 5.2, 21.2);
        p.path(&[5.2, 4.2, 19.6, 7.0, 19.6, 13.8, 5.2, 11.0], true, FINE);
    }

    pub(super) fn bomb(p: &P, defuse: bool) {
        p.circle(10.6, 15.0, 6.4);
        p.line(14.4, 9.8, 16.4, 7.6);
        p.arc(18.8, 6.6, 2.6, -PI * 0.95, PI * 0.3);
        if defuse { p.check(10.6, 15.0, 0.88); }
    }

    // The lids as one closed outline, so Filled makes a solid almond with the iris cut out.
    pub(super) fn eye(p: &P) {
        p.begin();
        p.to(2.2, 12.0);
        p.curve_to(7.0, 5.6, 17.0, 5.6, 21.8, 12.0);
        p.curve_to(17.0, 18.4, 7.0, 18.4, 2.2, 12.0);
        p.end(true, 0.0);
        p.circle(12.0, 12.0, 3.4);
    }

    pub(super) fn keyboard(p: &P) {
        p.rect(2.0, 6.6, 22.0, 17.4, RADIUS);
        for row in 0..2i32 {
            for i in 0..5i32 { p.dot(4.8 + (i as f32) * 3.6, 9.8 + (row as f32) * 3.2, 0.9); }
        }
        p.line(7.8, 15.4, 16.2, 15.4);
    }

    pub(super) fn mouse_icon(p: &P) {
        p.rect(6.8, 2.6, 17.2, 21.4, 5.2);
        p.line(12.0, 6.2, 12.0, 10.2);
    }

    pub(super) fn monitor(p: &P) {
        p.rect(2.2, 3.8, 21.8, 16.4, RADIUS);
        p.line(12.0, 16.4, 12.0, 19.6);
        p.line(7.8, 20.4, 16.2, 20.4);
    }

    pub(super) fn bars(p: &P) {
        for i in 0..4i32 {
            let x: f32 = 4.2 + (i as f32) * 5.2;
            p.line(x, 20.2, x, 16.8 - (i as f32) * 4.4);
        }
    }

    pub(super) fn save_icon(p: &P) {
        p.path(&[3.4, 20.6, 3.4, 3.4, 16.4, 3.4, 20.6, 7.6, 20.6, 20.6], true, RADIUS);
        p.rect(7.6, 3.4, 15.2, 8.6, FINE);
        p.rect(6.6, 13.4, 17.4, 20.6, FINE);
    }

    pub(super) fn folder(p: &P) {
        p.path(&[2.6, 19.6, 2.6, 5.2, 9.2, 5.2, 11.6, 8.4, 21.4, 8.4, 21.4, 19.6], true, RADIUS);
    }

    pub(super) fn edit_icon(p: &P) {
        p.path(&[3.2, 20.8, 4.0, 16.4, 16.4, 4.0, 20.0, 7.6, 7.6, 20.0], true, FINE);
        p.line(14.2, 6.2, 17.8, 9.8);
    }

    pub(super) fn copy_icon(p: &P) {
        p.rect(2.8, 2.8, 14.4, 14.4, RADIUS);
        p.rect(9.6, 9.6, 21.2, 21.0, RADIUS);
    }

    pub(super) fn brightness(p: &P) {
        p.circle(12.0, 12.0, 4.2);
        for i in 0..8i32 {
            let a: f32 = (i as f32) * PI / 4.0;
            p.line(12.0 + cos(a) * 7.0, 12.0 + sin(a) * 7.0, 12.0 + cos(a) * 10.0,
                   12.0 + sin(a) * 10.0);
        }
    }

    pub(super) fn fullscreen(p: &P) {
        for i in 0..4i32 {
            let sx: f32 = if (i & 1) != 0 { 1.0 } else { -1.0 };
            let sy: f32 = if (i & 2) != 0 { 1.0 } else { -1.0 };
            let x: f32 = 12.0 + sx * 8.8;
            let y: f32 = 12.0 + sy * 8.8;
            p.path(&[x - sx * 4.4, y, x, y, x, y - sy * 4.4], false, FINE);
        }
    }

    pub(super) fn filter_icon(p: &P) {
        p.path(&[2.8, 4.2, 21.2, 4.2, 14.0, 12.6, 14.0, 20.2, 10.0, 17.8, 10.0, 12.6], true, FINE);
    }

    pub(super) fn warning(p: &P) {
        p.path(&[12.0, 3.2, 21.8, 20.2, 2.2, 20.2], true, RADIUS);
        p.line(12.0, 9.8, 12.0, 14.6);
        p.dot(12.0, 17.4, 1.1);
    }

    pub(super) fn info_icon(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.dot(12.0, 7.6, 1.1);
        p.line(12.0, 11.2, 12.0, 16.6);
    }

    pub(super) fn ring_check(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.check(12.0, 12.0, 1.0);
    }

    pub(super) fn search(p: &P) {
        p.circle(10.4, 10.4, 6.6);
        p.line(15.2, 15.2, 20.8, 20.8);
    }

    // ── Media ─────────────────────────────────────────────────────────────────────

    pub(super) fn play(p: &P) { p.path(&[6.8, 4.0, 19.8, 12.0, 6.8, 20.0], true, RADIUS); }

    pub(super) fn pause(p: &P) {
        p.rect(6.0, 4.0, 10.0, 20.0, FINE);
        p.rect(14.0, 4.0, 18.0, 20.0, FINE);
    }

    pub(super) fn skip(p: &P, forward: bool) {
        if forward {
            p.path(&[5.4, 4.4, 15.6, 12.0, 5.4, 19.6], true, RADIUS);
            p.line(19.0, 4.6, 19.0, 19.4);
        } else {
            p.path(&[18.6, 4.4, 8.4, 12.0, 18.6, 19.6], true, RADIUS);
            p.line(5.0, 4.6, 5.0, 19.4);
        }
    }

    pub(super) fn repeat(p: &P) {
        p.path(&[16.8, 2.8, 20.6, 6.6, 16.8, 10.4], false, FINE);
        p.path(&[3.4, 11.2, 3.4, 6.6, 20.6, 6.6], false, 3.0);
        p.path(&[20.6, 12.8, 20.6, 17.4, 3.4, 17.4], false, 3.0);
        p.path(&[7.2, 21.2, 3.4, 17.4, 7.2, 13.6], false, FINE);
    }

    pub(super) fn shuffle(p: &P) {
        // One route runs through; the other breaks where it passes under, so the crossing
        // reads as two paths rather than an X.
        p.path(&[2.8, 17.6, 6.4, 17.6, 15.6, 6.4, 20.8, 6.4], false, RADIUS);
        p.path(&[2.8, 6.4, 6.4, 6.4, 9.1, 9.7], false, RADIUS);
        p.path(&[12.9, 14.3, 15.6, 17.6, 20.8, 17.6], false, RADIUS);
        p.path(&[17.6, 3.2, 20.8, 6.4, 17.6, 9.6], false, FINE);
        p.path(&[17.6, 14.4, 20.8, 17.6, 17.6, 20.8], false, FINE);
    }

    // ── Editing and tools ─────────────────────────────────────────────────────────

    pub(super) fn undo(p: &P, redo: bool) {
        if !redo {
            p.path(&[8.6, 4.4, 4.0, 9.0, 8.6, 13.6], false, FINE);
            p.begin();
            p.to(4.0, 9.0);
            p.to(14.4, 9.0);
            p.arc_to(14.4, 14.4, 5.4, -PI * 0.5, PI * 0.5);
            p.to(10.6, 19.8);
            p.end(false, 0.0);
        } else {
            p.path(&[15.4, 4.4, 20.0, 9.0, 15.4, 13.6], false, FINE);
            p.begin();
            p.to(20.0, 9.0);
            p.to(9.6, 9.0);
            p.arc_to(9.6, 14.4, 5.4, PI * 1.5, PI * 0.5);
            p.to(13.4, 19.8);
            p.end(false, 0.0);
        }
    }

    pub(super) fn cut(p: &P) {
        p.circle(6.2, 6.2, 2.8);
        p.circle(6.2, 17.8, 2.8);
        p.line(20.0, 4.0, 8.2, 15.8);
        p.line(14.6, 14.6, 20.0, 20.0);
        p.line(8.2, 8.2, 11.8, 11.8);
    }

    pub(super) fn clipboard(p: &P) {
        p.path(&[15.8, 4.4, 18.6, 4.4, 18.6, 21.2, 5.4, 21.2, 5.4, 4.4, 8.2, 4.4], false, RADIUS);
        p.rect(8.6, 2.6, 15.4, 6.2, FINE);
    }

    pub(super) fn link(p: &P, broken: bool) {
        if !broken {
            p.arc(8.6, 15.4, 5.0, PI * 0.25, PI * 1.5);
            p.arc(15.4, 8.6, 5.0, PI * 1.25, PI * 2.5);
            p.line(9.8, 14.2, 14.2, 9.8);
        } else {
            p.arc(7.8, 16.2, 5.0, PI * 0.25, PI * 1.5);
            p.arc(16.2, 7.8, 5.0, PI * 1.25, PI * 2.5);
            p.line(8.6, 2.8, 8.6, 5.2);
            p.line(2.8, 8.6, 5.2, 8.6);
            p.line(15.4, 18.8, 15.4, 21.2);
            p.line(18.8, 15.4, 21.2, 15.4);
        }
    }

    pub(super) fn zoom(p: &P, zoom_in: bool) {
        search(p);
        if zoom_in { p.plus(10.4, 10.4, 3.0); } else { p.line(7.4, 10.4, 13.4, 10.4); }
    }

    pub(super) fn move_icon(p: &P) {
        p.line(12.0, 2.8, 12.0, 21.2);
        p.line(2.8, 12.0, 21.2, 12.0);
        p.path(&[9.2, 5.6, 12.0, 2.8, 14.8, 5.6], false, FINE);
        p.path(&[9.2, 18.4, 12.0, 21.2, 14.8, 18.4], false, FINE);
        p.path(&[5.6, 9.2, 2.8, 12.0, 5.6, 14.8], false, FINE);
        p.path(&[18.4, 9.2, 21.2, 12.0, 18.4, 14.8], false, FINE);
    }

    // Refresh mirrored -- counter-clockwise, the head at the top left -- round a pivot dot.
    pub(super) fn rotate_icon(p: &P) {
        let a0: f32 = -PI * 0.75;
        p.arc(12.0, 12.0, 8.0, a0, PI);
        p.arrow_head(12.0 + 8.0 * cos(a0), 12.0 + 8.0 * sin(a0), a0 - PI * 0.5, 3.8);
        p.dot(12.0, 12.0, 1.2);
    }

    pub(super) fn crop(p: &P) {
        p.path(&[6.2, 2.6, 6.2, 17.8, 21.4, 17.8], false, RADIUS);
        p.path(&[17.8, 21.4, 17.8, 6.2, 2.6, 6.2], false, RADIUS);
    }

    pub(super) fn scale_icon(p: &P) {
        p.rect(3.0, 12.4, 11.6, 21.0, FINE);
        p.line(13.6, 10.4, 21.0, 3.0);
        p.path(&[15.2, 3.0, 21.0, 3.0, 21.0, 8.8], false, FINE);
    }

    pub(super) fn pointer(p: &P) { p.path(&[4.2, 4.2, 20.4, 10.6, 13.6, 13.6, 10.6, 20.4], true, FINE); }

    pub(super) fn ruler(p: &P) {
        p.rect(2.2, 7.6, 21.8, 16.4, FINE);
        p.line(6.4, 7.6, 6.4, 11.0);
        p.line(10.2, 7.6, 10.2, 12.4);
        p.line(14.0, 7.6, 14.0, 11.0);
        p.line(17.8, 7.6, 17.8, 12.4);
    }

    pub(super) fn magnet(p: &P) {
        p.begin();
        p.to(3.6, 20.6);
        p.to(3.6, 11.0);
        p.arc_to(12.0, 11.0, 8.4, PI, PI * 2.0);
        p.to(20.4, 20.6);
        p.to(15.4, 20.6);
        p.to(15.4, 11.0);
        p.arc_to(12.0, 11.0, 3.4, PI * 2.0, PI);
        p.to(8.6, 20.6);
        p.end(true, FINE);
        p.line(3.6, 16.4, 8.6, 16.4);
        p.line(15.4, 16.4, 20.4, 16.4);
    }

    // ── Files and data ────────────────────────────────────────────────────────────

    pub(super) fn file_body(p: &P) {
        p.path(&[5.0, 2.6, 14.2, 2.6, 19.4, 7.8, 19.4, 21.4, 5.0, 21.4], true, RADIUS);
        p.path(&[14.2, 2.6, 14.2, 7.8, 19.4, 7.8], false, FINE);
    }

    pub(super) fn folder_open(p: &P) {
        p.path(&[2.6, 19.6, 2.6, 5.2, 9.2, 5.2, 11.6, 8.4, 18.6, 8.4, 18.6, 11.4], false, RADIUS);
        p.path(&[2.6, 19.6, 6.2, 11.4, 21.6, 11.4, 18.2, 19.6], true, FINE);
    }

    pub(super) fn image(p: &P) {
        p.rect(2.6, 3.4, 21.4, 20.6, RADIUS);
        p.path(&[2.6, 16.8, 8.6, 10.8, 14.0, 16.2, 17.0, 13.2, 21.4, 17.6], false, FINE);
        p.disc(15.8, 8.4, 1.8);
    }

    pub(super) fn tray(p: &P) { p.path(&[3.0, 15.6, 3.0, 20.8, 21.0, 20.8, 21.0, 15.6], false, FINE); }

    pub(super) fn archive(p: &P) {
        p.rect(2.6, 3.4, 21.4, 8.2, FINE);
        p.path(&[4.4, 8.2, 4.4, 20.6, 19.6, 20.6, 19.6, 8.2], false, RADIUS);
        p.line(10.0, 12.6, 14.0, 12.6);
    }

    pub(super) fn code(p: &P) {
        p.path(&[16.6, 5.6, 21.6, 12.0, 16.6, 18.4], false, FINE);
        p.path(&[7.4, 5.6, 2.4, 12.0, 7.4, 18.4], false, FINE);
        p.line(13.6, 4.2, 10.4, 19.8);
    }

    pub(super) fn terminal(p: &P) {
        p.rect(2.4, 4.0, 21.6, 20.0, RADIUS);
        p.path(&[6.6, 8.6, 10.2, 12.0, 6.6, 15.4], false, FINE);
        p.line(12.6, 15.6, 17.4, 15.6);
    }

    pub(super) fn database(p: &P) {
        p.ellipse(12.0, 5.8, 8.4, 3.0);
        p.line(3.6, 5.8, 3.6, 18.2);
        p.line(20.4, 5.8, 20.4, 18.2);
        p.ellipse_arc(12.0, 12.0, 8.4, 3.0, 0.0, PI);
        p.ellipse_arc(12.0, 18.2, 8.4, 3.0, 0.0, PI);
    }

    pub(super) fn server(p: &P) {
        p.rect(2.8, 3.2, 21.2, 10.8, RADIUS);
        p.rect(2.8, 13.2, 21.2, 20.8, RADIUS);
        p.dot(6.8, 7.0, 1.1);
        p.dot(6.8, 17.0, 1.1);
        p.line(11.0, 7.0, 17.2, 7.0);
        p.line(11.0, 17.0, 17.2, 17.0);
    }

    pub(super) fn hexagon(p: &P) {
        p.path(&[12.0, 2.6, 20.4, 7.2, 20.4, 16.8, 12.0, 21.4, 3.6, 16.8, 3.6, 7.2], true, FINE);
    }

    pub(super) fn package(p: &P) {
        hexagon(p);
        p.path(&[3.6, 7.2, 12.0, 11.8, 20.4, 7.2], false, FINE);
        p.line(12.0, 11.8, 12.0, 21.4);
        p.line(7.8, 4.9, 16.2, 9.5);
    }

    pub(super) fn clock_face(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.path(&[12.0, 6.8, 12.0, 12.4, 15.8, 14.8], false, FINE);
    }

    pub(super) fn table(p: &P) {
        p.rect(2.6, 4.0, 21.4, 20.0, RADIUS);
        p.line(2.6, 9.4, 21.4, 9.4);
        p.line(2.6, 14.8, 21.4, 14.8);
        p.line(9.6, 9.4, 9.6, 20.0);
    }

    pub(super) fn tag(p: &P) {
        p.path(&[12.8, 2.8, 21.2, 2.8, 21.2, 11.2, 11.2, 21.2, 2.8, 12.8], true, RADIUS);
        p.dot(16.8, 7.2, 1.3);
    }

    pub(super) fn hash(p: &P) {
        p.line(9.6, 3.0, 7.8, 21.0);
        p.line(16.2, 3.0, 14.4, 21.0);
        p.line(3.6, 8.6, 20.8, 8.6);
        p.line(3.2, 15.4, 20.4, 15.4);
    }

    // A root node with two children hanging off one trunk.
    pub(super) fn tree(p: &P) {
        p.rect(2.8, 2.8, 9.2, 8.4, FINE);
        p.path(&[6.0, 8.4, 6.0, 18.4, 13.6, 18.4], false, RADIUS);
        p.line(6.0, 11.2, 13.6, 11.2);
        p.rect(13.6, 8.6, 21.2, 13.8, FINE);
        p.rect(13.6, 15.8, 21.2, 21.0, FINE);
    }

    pub(super) fn chart(p: &P) {
        p.path(&[3.0, 3.0, 3.0, 21.0, 21.0, 21.0], false, FINE);
        p.fill_rect(6.8, 12.8, 9.2, 17.0, 0.5);
        p.fill_rect(11.6, 7.4, 14.0, 17.0, 0.5);
        p.fill_rect(16.4, 10.4, 18.8, 17.0, 0.5);
    }

    // ── Navigation, layout and view ───────────────────────────────────────────────

    pub(super) fn home(p: &P) {
        p.path(&[2.8, 11.6, 12.0, 3.2, 21.2, 11.6], false, RADIUS);
        p.path(&[5.2, 10.2, 5.2, 20.8, 18.8, 20.8, 18.8, 10.2], false, RADIUS);
        p.path(&[10.0, 20.8, 10.0, 15.0, 14.0, 15.0, 14.0, 20.8], false, FINE);
    }

    pub(super) fn external_link(p: &P) {
        p.path(&[14.8, 3.2, 20.8, 3.2, 20.8, 9.2], false, FINE);
        p.line(10.4, 13.6, 20.8, 3.2);
        p.path(&[17.8, 13.4, 17.8, 20.8, 3.2, 20.8, 3.2, 6.2, 10.6, 6.2], false, RADIUS);
    }

    pub(super) fn window_frame(p: &P) { p.rect(2.4, 4.0, 21.6, 20.0, RADIUS); }

    pub(super) fn grid(p: &P) {
        p.rect(3.0, 3.0, 21.0, 21.0, RADIUS);
        p.line(9.0, 3.0, 9.0, 21.0);
        p.line(15.0, 3.0, 15.0, 21.0);
        p.line(3.0, 9.0, 21.0, 9.0);
        p.line(3.0, 15.0, 21.0, 15.0);
    }

    pub(super) fn list(p: &P) {
        for i in 0..3i32 {
            let y: f32 = 6.0 + (i as f32) * 6.0;
            p.dot(4.2, y, 1.2);
            p.line(8.8, y, 21.0, y);
        }
    }

    pub(super) fn layers(p: &P) {
        p.path(&[12.0, 2.6, 21.4, 7.6, 12.0, 12.6, 2.6, 7.6], true, FINE);
        p.path(&[2.6, 12.2, 12.0, 17.2, 21.4, 12.2], false, FINE);
        p.path(&[2.6, 16.4, 12.0, 21.4, 21.4, 16.4], false, FINE);
    }

    pub(super) fn restore(p: &P) {
        p.rect(3.2, 7.6, 16.4, 20.8, FINE);
        p.path(&[7.6, 7.6, 7.6, 3.2, 20.8, 3.2, 20.8, 16.4, 16.4, 16.4], false, FINE);
    }

    pub(super) fn dots(p: &P, vertical: bool) {
        for i in 0..3i32 {
            let d: f32 = 5.2 + (i as f32) * 6.8;
            if vertical { p.dot(12.0, d, 1.3); } else { p.dot(d, 12.0, 1.3); }
        }
    }

    pub(super) fn drag_handle(p: &P) {
        for i in 0..3i32 {
            p.dot(8.6, 5.4 + (i as f32) * 6.6, 1.3);
            p.dot(15.4, 5.4 + (i as f32) * 6.6, 1.3);
        }
    }

    pub(super) fn history(p: &P) {
        p.arc(12.0, 12.0, 8.8, PI * 1.25, PI * 3.0);
        p.arrow_head(12.0 + 8.8 * cos(PI * 1.25), 12.0 + 8.8 * sin(PI * 1.25), PI * 0.75, 3.6);
        p.path(&[12.0, 7.4, 12.0, 12.0, 15.4, 14.0], false, FINE);
    }

    pub(super) fn frame_corners(p: &P) {
        p.path(&[2.6, 7.6, 2.6, 2.6, 7.6, 2.6], false, FINE);
        p.path(&[16.4, 2.6, 21.4, 2.6, 21.4, 7.6], false, FINE);
        p.path(&[21.4, 16.4, 21.4, 21.4, 16.4, 21.4], false, FINE);
        p.path(&[7.6, 21.4, 2.6, 21.4, 2.6, 16.4], false, FINE);
    }

    pub(super) fn focus(p: &P) {
        p.circle(12.0, 12.0, 4.0);
        p.line(12.0, 2.6, 12.0, 4.8);
        p.line(12.0, 19.2, 12.0, 21.4);
        p.line(2.6, 12.0, 4.8, 12.0);
        p.line(19.2, 12.0, 21.4, 12.0);
    }

    // ── Status ────────────────────────────────────────────────────────────────────

    pub(super) fn bell(p: &P) {
        p.begin();
        p.to(3.6, 16.6);
        p.to(5.8, 13.4);
        p.to(5.8, 9.6);
        p.arc_to(12.0, 9.6, 6.2, PI, PI * 2.0);
        p.to(18.2, 13.4);
        p.to(20.4, 16.6);
        p.end(true, FINE);
        p.arc(12.0, 19.4, 2.2, 0.0, PI);
    }

    pub(super) fn loader(p: &P) {
        for i in 0..8i32 {
            let a: f32 = (i as f32) * PI / 4.0 - PI * 0.5;
            p.line(12.0 + cos(a) * 5.0, 12.0 + sin(a) * 5.0, 12.0 + cos(a) * 9.4, 12.0 + sin(a) * 9.4);
        }
    }

    pub(super) fn pin(p: &P) {
        p.circle(12.0, 8.8, 5.6);
        p.dot(12.0, 8.8, 1.2);
        p.line(12.0, 14.4, 12.0, 21.4);
    }

    pub(super) fn heart(p: &P) {
        p.begin();
        p.to(12.0, 20.4);
        p.curve_to(4.4, 14.8, 1.8, 9.8, 4.4, 6.0);
        p.curve_to(6.8, 2.8, 10.6, 3.8, 12.0, 6.8);
        p.curve_to(13.4, 3.8, 17.2, 2.8, 19.6, 6.0);
        p.curve_to(22.2, 9.8, 19.6, 14.8, 12.0, 20.4);
        p.end(true, FINE);
    }

    pub(super) fn share(p: &P) {
        p.circle(17.8, 5.4, 2.8);
        p.circle(6.2, 12.0, 2.8);
        p.circle(17.8, 18.6, 2.8);
        p.line(8.6, 10.6, 15.4, 6.8);
        p.line(8.6, 13.4, 15.4, 17.2);
    }

    pub(super) fn send(p: &P) {
        p.path(&[21.2, 2.8, 14.6, 21.0, 10.8, 13.2, 2.8, 9.4], true, FINE);
        p.line(21.2, 2.8, 10.8, 13.2);
    }

    pub(super) fn inbox(p: &P) {
        p.path(&[5.8, 4.0, 18.2, 4.0, 21.4, 12.0, 21.4, 20.0, 2.6, 20.0, 2.6, 12.0], true, RADIUS);
        p.path(&[2.6, 12.0, 8.0, 12.0, 9.8, 15.0, 14.2, 15.0, 16.0, 12.0, 21.4, 12.0], false, FINE);
    }

    pub(super) fn sparkle(p: &P) {
        p.path(&[12.0, 2.6, 14.2, 9.8, 21.4, 12.0, 14.2, 14.2, 12.0, 21.4, 9.8, 14.2, 2.6, 12.0, 9.8, 9.8], true, FINE);
    }

    // ── World and map editing ─────────────────────────────────────────────────────

    pub(super) fn globe(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.line(2.6, 12.0, 21.4, 12.0);
        p.curve(12.0, 2.6, 7.4, 8.9, 7.4, 15.1, 12.0, 21.4);
        p.curve(12.0, 2.6, 16.6, 8.9, 16.6, 15.1, 12.0, 21.4);
    }

    pub(super) fn cube(p: &P) {
        hexagon(p);
        p.path(&[3.6, 16.8, 12.0, 12.0, 20.4, 16.8], false, FINE);
        p.line(12.0, 2.6, 12.0, 12.0);
    }

    pub(super) fn wire(p: &P) {
        hexagon(p);
        p.line(3.6, 7.2, 20.4, 16.8);
        p.line(20.4, 7.2, 3.6, 16.8);
    }

    pub(super) fn road(p: &P) {
        p.line(6.6, 2.6, 3.2, 21.4);
        p.line(17.4, 2.6, 20.8, 21.4);
        p.line(12.0, 3.4, 12.0, 6.0);
        p.line(12.0, 10.0, 12.0, 13.6);
        p.line(12.0, 17.6, 12.0, 21.4);
    }

    pub(super) fn street(p: &P) {
        p.line(9.2, 2.6, 4.0, 21.4);
        p.line(14.8, 2.6, 20.0, 21.4);
        p.line(12.0, 4.8, 12.0, 8.2);
        p.line(12.0, 12.4, 12.0, 17.0);
    }

    pub(super) fn route(p: &P) {
        p.circle(5.6, 5.8, 2.6);
        p.circle(18.4, 18.2, 2.6);
        p.curve(5.6, 8.4, 13.8, 7.8, 18.2, 9.8, 18.4, 15.6);
    }

    pub(super) fn zone(p: &P) {
        p.path(&[3.4, 8.3, 9.8, 3.2, 19.7, 6.6, 20.8, 15.7, 13.5, 21.1, 4.9, 16.9], true, RADIUS);
    }

    pub(super) fn marker(p: &P) {
        p.line(9.6, 2.6, 9.6, 21.4);
        p.path(&[9.6, 2.6, 18.6, 6.0, 9.6, 9.4], false, FINE);
    }

    pub(super) fn boundary(p: &P) {
        p.line(2.6, 6.8, 21.4, 6.8);
        p.line(2.6, 17.2, 21.4, 17.2);
        p.line(7.2, 10.2, 7.2, 13.8);
        p.line(16.8, 10.2, 16.8, 13.8);
    }

    pub(super) fn chunk(p: &P) {
        p.rect(2.8, 2.8, 10.8, 10.8, FINE);
        p.rect(13.2, 2.8, 21.2, 10.8, FINE);
        p.rect(2.8, 13.2, 10.8, 21.2, FINE);
        p.fill_rect(13.2, 13.2, 21.2, 21.2, FINE);
    }

    pub(super) fn stream(p: &P) {
        p.dot(4.6, 19.4, 1.3);
        p.arc(4.0, 20.0, 6.0, -PI * 0.5, 0.0);
        p.arc(4.0, 20.0, 11.0, -PI * 0.5, 0.0);
        p.arc(4.0, 20.0, 16.0, -PI * 0.5, 0.0);
    }

    pub(super) fn texture(p: &P) {
        p.rect(3.0, 3.0, 21.0, 21.0, RADIUS);
        p.fill(&[12.0, 3.0, 21.0, 3.0, 21.0, 12.0, 12.0, 12.0]);
        p.fill(&[3.0, 12.0, 12.0, 12.0, 12.0, 21.0, 3.0, 21.0]);
    }

    pub(super) fn traffic(p: &P) {
        p.path(&[4.8, 16.6, 2.6, 16.6, 2.6, 12.6, 5.0, 11.6, 7.8, 7.2, 16.2, 7.2, 19.0, 11.6, 21.4, 12.6,
                21.4, 16.6, 19.2, 16.6], false, FINE);
        p.line(5.0, 11.6, 19.0, 11.6);
        p.line(9.2, 16.6, 14.8, 16.6);
        p.circle(7.0, 16.6, 2.2);
        p.circle(17.0, 16.6, 2.2);
    }

    pub(super) fn gauge(p: &P) {
        p.arc(12.0, 15.6, 9.0, PI, PI * 2.0);
        p.line(12.0, 15.6, 16.6, 10.0);
        p.dot(12.0, 15.6, 1.4);
    }

    pub(super) fn sun(p: &P) {
        p.circle(12.0, 12.0, 4.6);
        for i in 0..8i32 {
            let a: f32 = (i as f32) * PI / 4.0 + PI / 8.0;
            p.line(12.0 + cos(a) * 7.4, 12.0 + sin(a) * 7.4, 12.0 + cos(a) * 10.0,
                   12.0 + sin(a) * 10.0);
        }
    }

    pub(super) fn moon(p: &P) {
        p.begin();
        p.arc_to(12.0, 12.0, 9.0, 0.0, PI * 1.5);
        p.arc_to(16.5, 7.5, 6.36, PI * 1.25, PI * 0.25);
        p.end(true, FINE);
    }

    pub(super) fn cloud(p: &P) {
        p.begin();
        p.arc_to(7.0, 14.5, 4.0, PI * 0.5, PI * 1.5);
        p.arc_to(12.0, 10.5, 5.0, PI, PI * 2.0);
        p.arc_to(17.0, 14.5, 4.0, PI * 1.5, PI * 2.5);
        p.end(true, FINE);
    }

    pub(super) fn map_pin(p: &P) {
        p.begin();
        p.to(12.0, 21.4);
        p.arc_to(12.0, 9.4, 7.4, PI * 0.82, PI * 2.18);
        p.end(true, FINE);
        p.circle(12.0, 9.4, 2.8);
    }

    pub(super) fn compass(p: &P) {
        p.circle(12.0, 12.0, 9.4);
        p.path(&[16.6, 7.4, 14.0, 14.0, 7.4, 16.6, 10.0, 10.0], true, FINE);
    }

    // ── Things ────────────────────────────────────────────────────────────────────

    pub(super) fn palette(p: &P) {
        p.begin();
        p.to(12.0, 21.4);
        p.arc_to(12.0, 12.0, 9.4, PI * 0.5, PI * 2.0);
        p.arc_to(16.8, 12.0, 4.6, 0.0, PI * 0.5);
        p.to(14.6, 16.6);
        p.arc_to(14.6, 18.4, 1.8, PI * 1.5, PI * 0.75);
        p.end(true, FINE);
        p.dot(12.8, 6.6, 1.2);
        p.dot(17.0, 9.4, 1.2);
        p.dot(8.2, 7.8, 1.2);
        p.dot(6.4, 12.6, 1.2);
    }

    pub(super) fn brush(p: &P) {
        p.line(20.4, 3.6, 12.6, 11.4);
        p.begin();
        p.to(9.4, 13.6);
        p.curve_to(6.6, 13.6, 4.8, 15.4, 4.8, 17.8);
        p.curve_to(4.8, 19.4, 4.0, 20.2, 2.8, 20.6);
        p.curve_to(8.6, 21.8, 12.8, 20.0, 12.8, 17.0);
        p.curve_to(12.8, 15.2, 11.4, 13.6, 9.4, 13.6);
        p.end(true, FINE);
    }

    pub(super) fn camera(p: &P) {
        p.rect(2.4, 7.4, 21.6, 19.8, RADIUS);
        p.path(&[7.6, 7.4, 9.4, 4.2, 14.6, 4.2, 16.4, 7.4], false, FINE);
        p.circle(12.0, 13.6, 3.6);
    }

    pub(super) fn bulb(p: &P) {
        p.begin();
        p.to(9.0, 15.2);
        p.curve_to(8.8, 13.2, 5.8, 11.6, 5.8, 8.8);
        p.arc_to(12.0, 8.8, 6.2, PI, PI * 2.0);
        p.curve_to(18.2, 11.6, 15.2, 13.2, 15.0, 15.2);
        p.end(false, FINE);
        p.line(9.0, 18.2, 15.0, 18.2);
        p.line(10.4, 21.2, 13.6, 21.2);
    }

    pub(super) fn bug(p: &P) {
        p.ellipse(12.0, 14.6, 5.0, 6.4);
        p.arc(12.0, 6.6, 3.0, PI, PI * 2.0);
        p.line(12.0, 11.0, 12.0, 18.8);
        p.line(7.2, 11.6, 3.4, 9.8);
        p.line(7.0, 15.2, 2.8, 15.2);
        p.line(7.6, 18.6, 3.8, 20.6);
        p.line(16.8, 11.6, 20.6, 9.8);
        p.line(17.0, 15.2, 21.2, 15.2);
        p.line(16.4, 18.6, 20.2, 20.6);
    }

    pub(super) fn wrench(p: &P) {
        p.arc(16.0, 8.0, 4.6, -PI * 0.05, PI * 1.45);
        p.line(12.75, 11.25, 4.2, 19.8);
    }

    pub(super) fn wifi(p: &P) {
        p.dot(12.0, 18.2, 1.3);
        p.arc(12.0, 19.2, 4.6, PI * 1.25, PI * 1.75);
        p.arc(12.0, 19.2, 9.2, PI * 1.25, PI * 1.75);
        p.arc(12.0, 19.2, 13.8, PI * 1.25, PI * 1.75);
    }

    pub(super) fn battery(p: &P) {
        p.rect(2.6, 7.0, 19.0, 17.0, RADIUS);
        p.line(21.4, 10.4, 21.4, 13.6);
        p.fill_rect(6.0, 10.4, 10.8, 13.6, 0.5);
    }

    pub(super) fn cpu(p: &P) {
        p.rect(6.2, 6.2, 17.8, 17.8, FINE);
        p.rect(9.6, 9.6, 14.4, 14.4, 0.5);
        for i in 0..3i32 {
            let d: f32 = 9.4 + (i as f32) * 2.6;
            p.line(d, 2.8, d, 6.2);
            p.line(d, 17.8, d, 21.2);
            p.line(2.8, d, 6.2, d);
            p.line(17.8, d, 21.2, d);
        }
    }

    pub(super) fn plug(p: &P) {
        p.line(9.0, 2.8, 9.0, 7.6);
        p.line(15.0, 2.8, 15.0, 7.6);
        p.begin();
        p.to(5.6, 7.6);
        p.to(18.4, 7.6);
        p.to(18.4, 11.4);
        p.arc_to(13.8, 11.4, 4.6, 0.0, PI * 0.5);
        p.to(10.2, 16.0);
        p.arc_to(10.2, 11.4, 4.6, PI * 0.5, PI);
        p.end(true, FINE);
        p.line(12.0, 16.0, 12.0, 21.4);
    }

    pub(super) fn music(p: &P) {
        p.path(&[9.0, 17.8, 9.0, 5.0, 20.6, 3.0, 20.6, 15.6], false, FINE);
        p.circle(6.2, 17.8, 2.8);
        p.circle(17.8, 15.6, 2.8);
    }

    pub(super) fn video(p: &P) {
        p.rect(2.4, 6.2, 15.6, 17.8, RADIUS);
        p.path(&[15.6, 10.2, 21.4, 6.8, 21.4, 17.2, 15.6, 13.8], false, FINE);
    }

    pub(super) fn headphones(p: &P) {
        p.begin();
        p.to(3.4, 14.6);
        p.to(3.4, 12.2);
        p.arc_to(12.0, 12.2, 8.6, PI, PI * 2.0);
        p.to(20.6, 14.6);
        p.end(false, 0.0);
        p.rect(3.4, 14.6, 7.8, 20.8, FINE);
        p.rect(16.2, 14.6, 20.6, 20.8, FINE);
    }

    pub(super) fn gamepad(p: &P) {
        p.rect(2.4, 6.8, 21.6, 17.6, 5.4);
        p.plus(7.8, 12.2, 2.4);
        p.dot(15.8, 11.0, 1.1);
        p.dot(18.0, 13.4, 1.1);
    }

    pub(super) fn book(p: &P) {
        p.path(&[2.6, 4.4, 8.6, 4.4, 12.0, 7.4, 12.0, 20.2, 8.6, 17.8, 2.6, 17.8], true, FINE);
        p.path(&[12.0, 7.4, 15.4, 4.4, 21.4, 4.4, 21.4, 17.8, 15.4, 17.8, 12.0, 20.2], false, FINE);
    }

    pub(super) fn sliders(p: &P) {
        const K_ROWS: [[f32; 2]; 3] = [[5.6, 15.0], [12.0, 8.4], [18.4, 13.6]];
        for row in K_ROWS {
            p.line(3.0, row[0], 21.0, row[0]);
            p.line(row[1], row[0] - 2.6, row[1], row[0] + 2.6);
        }
    }

    pub(super) fn flask(p: &P) {
        p.path(&[10.0, 3.2, 10.0, 9.4, 4.4, 19.6, 5.4, 21.2, 18.6, 21.2, 19.6, 19.6, 14.0, 9.4, 14.0, 3.2], false, FINE);
        p.line(8.4, 3.2, 15.6, 3.2);
        p.line(6.8, 15.8, 17.2, 15.8);
    }




    /// Records built-in icon `icon` through the pen.
    pub(super) fn draw_builtin(p: &P, icon: i32) {
        let ic = Icon(icon);
        match ic {
            // Shell
            Icon::PEOPLE => {
                people(p, 3);
            }
            Icon::FRIENDS => {
                people(p, 2);
            }
            Icon::BACKPACK => {
                backpack(p);
            }
            Icon::CART => {
                cart(p);
            }
            Icon::SHIELD => {
                shield(p, true);
            }
            Icon::HOUSE_PLUS => {
                house_plus(p);
            }
            Icon::DOOR_IN => {
                door(p, false);
            }
            Icon::CROSSHAIR => {
                crosshair(p);
            }
            Icon::PERSON => {
                p.figure(12.0, 11.0, 0.98);
            }
            Icon::TROPHY => {
                trophy(p);
            }
            Icon::GEAR => {
                gear(p);
            }
            Icon::DOOR_OUT => {
                door(p, true);
            }
            Icon::NEWSPAPER => {
                newspaper(p);
            }
            Icon::ENVELOPE => {
                envelope(p);
            }
            Icon::POWER => {
                power(p);
            }
            Icon::QUESTION => {
                question(p);
            }
            Icon::PERSON_PLUS => {
                person_mark(p, 0);
            }
            Icon::CALENDAR => {
                calendar(p);
            }

            // Combat
            Icon::SKULL => {
                skull(p);
            }
            Icon::HEADSHOT => {
                    // The skull drawn small enough that the reticle has somewhere to go. A ring
                    // round it beads (round caps lengthen every dash) and a forehead mark reads as
                    // a third socket; ticks either side, allowing for their own caps, is what fits.
                    skull(&p.scaled(0.78));
                    p.line(2.2, 11.6, 3.3, 11.6);
                    p.line(20.7, 11.6, 21.8, 11.6);
            }
            Icon::KNIFE_KILL => {
                knife(p);
            }
            Icon::GRENADE_KILL => {
                grenade(p);
            }
            Icon::EXPLOSION => {
                explosion(p);
            }
            Icon::FIRE => {
                flame(p);
            }
            Icon::WALLBANG => {
                    // A wall with the shot punched straight through it: one line carrying all the
                    // way through says it in one go.
                    p.rect(8.4, 2.6, 15.6, 21.4, FINE);
                    p.line(8.4, 9.0, 15.6, 9.0);
                    p.line(8.4, 15.0, 15.6, 15.0);
                    p.arrow(1.8, 12.0, 22.2, 12.0, 3.2);
            }
            Icon::LONG_SHOT => {
                    // Gap wider than the stroke, or the round caps close it and the trace goes solid.
                    p.dashed(2.6, 20.2, 13.8, 9.0, 2.6, 3.4);
                    p.circle(17.8, 6.2, 4.0);
                    p.dot(17.8, 6.2, 1.2);
            }
            Icon::NO_SCOPE => {
                    crosshair(p);
                    p.line(4.4, 19.6, 19.6, 4.4);
            }
            Icon::BACKSTAB => {
                    p.figure(16.2, 11.8, 0.72);
                    p.path(&[2.4, 16.2, 9.2, 12.2, 10.8, 14.8, 3.8, 18.2], true, FINE);
            }
            Icon::ASSIST => {
                    p.figure_half(7.4, 13.4, 0.78, false);
                    p.figure_half(16.6, 13.4, 0.78, true);
                    p.arrow(9.8, 4.2, 14.2, 4.2, 2.4);
            }
            Icon::REVENGE => {
                    p.arc(12.0, 12.0, 7.6, PI * 0.16, PI * 0.94);
                    p.path(&[7.6, 16.4, 4.0, 18.4, 6.0, 21.6], false, FINE);
                    p.arc(12.0, 12.0, 7.6, PI * 1.16, PI * 1.94);
                    p.path(&[16.4, 7.6, 20.0, 5.6, 18.0, 2.4], false, FINE);
            }
            Icon::FIRST_BLOOD => {
                    p.begin();
                    p.to(12.0, 2.6);
                    p.curve_to(19.2, 11.0, 19.8, 15.4, 16.4, 18.8);
                    p.curve_to(12.8, 22.0, 7.0, 20.8, 5.4, 16.0);
                    p.curve_to(4.2, 11.2, 8.8, 8.0, 12.0, 2.6);
                    p.end(true, 0.0);
            }
            Icon::DOUBLE_KILL => {
                    skull(p);
                    p.line(17.6, 3.2, 21.2, 6.8);
                    p.line(21.2, 3.2, 17.6, 6.8);
            }
            Icon::STREAK => {
                    p.path(&[13.4, 2.6, 6.2, 12.6, 11.2, 12.6, 9.8, 21.4, 17.8, 10.6, 12.8, 10.6], true, FINE);
            }
            Icon::DAMAGE => {
                    for i in 0..8i32 {
                        let a: f32 = (i as f32) * PI / 4.0 + PI * 0.12;
                        p.line(12.0 + cos(a) * 4.8, 12.0 + sin(a) * 4.8, 12.0 + cos(a) * 10.0,
                               12.0 + sin(a) * 10.0);
                    }
                    p.circle(12.0, 12.0, 2.6);
            }
            Icon::HIT_MARKER => {
                    for i in 0..4i32 {
                        let sx: f32 = if (i & 1) != 0 { 1.0 } else { -1.0 };
                        let sy: f32 = if (i & 2) != 0 { 1.0 } else { -1.0 };
                        p.line(12.0 + sx * 3.4, 12.0 + sy * 3.4, 12.0 + sx * 9.4, 12.0 + sy * 9.4);
                    }
            }
            Icon::ARMOUR => {
                shield(p, false);
            }
            Icon::HEALTH => {
                    p.path(&[9.4, 3.2, 14.6, 3.2, 14.6, 9.4, 20.8, 9.4, 20.8, 14.6, 14.6, 14.6, 14.6, 20.8, 9.4,
                            20.8, 9.4, 14.6, 3.2, 14.6, 3.2, 9.4, 9.4, 9.4], true, FINE);
            }
            Icon::AMMO => {
                    round_up(p, 8.2, 4.8, 0.98);
                    round_up(p, 15.8, 4.8, 0.98);
            }

            // Weapons
            Icon::RIFLE => {
                rifle(p);
            }
            Icon::SMG => {
                smg(p);
            }
            Icon::SNIPER => {
                sniper(p);
            }
            Icon::SHOTGUN => {
                shotgun(p);
            }
            Icon::MACHINE_GUN => {
                machinegun(p);
            }
            Icon::PISTOL => {
                pistol(p);
            }
            Icon::KNIFE => {
                knife(p);
            }
            Icon::GRENADE_ITEM => {
                grenade(p);
            }
            Icon::C4 => {
                c4(p);
            }
            Icon::ROCKET => {
                rocket(p);
            }

            // Kit
            Icon::HELMET => {
                helmet(p);
            }
            Icon::VEST => {
                vest(p);
            }
            Icon::BOOTS => {
                boots(p);
            }
            Icon::GLOVES => {
                gloves(p);
            }
            Icon::MASK => {
                mask(p);
            }
            Icon::MAGAZINE => {
                magazine(p);
            }
            Icon::SCOPE => {
                scope(p);
            }
            Icon::SUPPRESSOR => {
                suppressor(p);
            }
            Icon::LASER => {
                laser(p);
            }
            Icon::GRIP => {
                grip(p);
            }

            // Numbers
            Icon::KILLS => {
                skull(p);
            }
            Icon::DEATHS => {
                    p.line(12.0, 3.2, 12.0, 20.8);
                    p.line(6.2, 9.2, 17.8, 9.2);
            }
            Icon::RATIO => {
                    // A division sign: one number over another. A slash between two rings is the
                    // percent glyph, and the two could not be told apart.
                    p.line(4.0, 12.0, 20.0, 12.0);
                    p.dot(12.0, 6.6, 1.4);
                    p.dot(12.0, 17.4, 1.4);
            }
            Icon::ACCURACY => {
                    p.circle(12.0, 12.0, 9.4);
                    p.circle(12.0, 12.0, 5.2);
                    p.dot(12.0, 12.0, 1.4);
            }
            Icon::SCORE => {
                p.star(12.0, 12.0, 9.4, true);
            }
            Icon::MEDAL => {
                medal(p);
            }
            Icon::STAR => {
                p.star(12.0, 12.0, 9.4, true);
            }
            Icon::STAR_OUTLINE => {
                p.star(12.0, 12.0, 9.2, false);
            }
            Icon::CROWN => {
                crown(p);
            }
            Icon::CHEVRON => {
                rank_chevrons(p, false);
            }
            Icon::LEVEL => {
                rank_chevrons(p, true);
            }
            Icon::GRAPH => {
                graph(p);
            }
            Icon::TREND_UP => {
                trend(p, true);
            }
            Icon::TREND_DOWN => {
                trend(p, false);
            }

            // Money and the shop
            Icon::COIN => {
                coin(p);
            }
            Icon::CASH => {
                cash(p);
            }
            Icon::GEM => {
                gem(p);
            }
            Icon::PRICE_TAG => {
                price_tag(p);
            }
            Icon::LOCK => {
                padlock(p, false);
            }
            Icon::UNLOCK => {
                padlock(p, true);
            }
            Icon::CRATE => {
                crate_icon(p);
            }
            Icon::GIFT => {
                gift(p);
            }
            Icon::KEY => {
                key(p);
            }
            Icon::PERCENT => {
                percent(p);
            }
            Icon::RESTOCK => {
                    // Stock going into a crate. Refresh owns the circular arrow and Round needs one.
                    p.rect(3.6, 12.4, 20.4, 21.0, FINE);
                    p.line(3.6, 16.0, 20.4, 16.0);
                    p.arrow(12.0, 2.2, 12.0, 10.2, 3.0);
            }
            Icon::TIMER => {
                timer(p);
            }
            Icon::TRASH => {
                trash(p);
            }
            Icon::BUNDLE => {
                    p.rect(2.8, 7.6, 14.4, 20.8, FINE);
                    p.rect(9.6, 3.2, 21.2, 16.4, FINE);
            }

            // People
            Icon::CHAT => {
                bubble(p, 2.8, 4.2, 21.2, 15.8, true);
            }
            Icon::TEAM_CHAT => {
                    bubble(p, 2.4, 3.2, 15.4, 12.0, true);
                    bubble(p, 9.8, 11.4, 21.6, 18.2, false);
            }
            Icon::MIC => {
                mic_body(p);
            }
            Icon::MIC_MUTE => {
                    mic_body(p);
                    p.line(3.8, 3.8, 20.2, 20.2);
            }
            Icon::SPEAKER => {
                speaker(p, false);
            }
            Icon::SPEAKER_MUTE => {
                speaker(p, true);
            }
            Icon::ADD_FRIEND => {
                person_mark(p, 0);
            }
            Icon::REMOVE_FRIEND => {
                person_mark(p, 1);
            }
            Icon::BLOCK => {
                person_mark(p, 2);
            }
            Icon::REPORT => {
                    p.line(5.2, 2.8, 5.2, 21.2);
                    p.path(&[5.2, 4.2, 19.2, 7.2, 15.6, 11.2, 19.2, 15.2, 5.2, 12.2], true, FINE);
            }
            Icon::ONLINE => {
                p.disc(12.0, 12.0, 6.2);
            }
            Icon::OFFLINE => {
                p.circle(12.0, 12.0, 6.2);
            }

            // Matches
            Icon::MAP => {
                map_icon(p);
            }
            Icon::MODE_TDM => {
                    // Whole figures, not halves: half a shoulder arc parted from its head reads as a
                    // dot beside a hook. The divider's marks stay above the shoulders (y 14.4).
                    p.figure(6.3, 12.4, 0.72);
                    p.figure(17.7, 12.4, 0.72);
                    p.line(12.0, 2.4, 12.0, 6.6);
                    p.line(12.0, 9.4, 12.0, 13.4);
            }
            Icon::MODE_FFA => {
                    // One figure with the fire coming in from both sides. The arrows stop two units
                    // clear of the head, or the barbs sit on it and read as horns.
                    p.figure(12.0, 14.6, 0.84);
                    p.arrow(1.5, 4.1, 6.2, 8.8, 2.4);
                    p.arrow(22.5, 4.1, 17.8, 8.8, 2.4);
            }
            Icon::MODE_BOMB => {
                bomb(p, false);
            }
            Icon::FLAG => {
                flag(p);
            }
            Icon::PLAYERS => {
                people(p, 3);
            }
            Icon::PRIVATE => {
                padlock(p, false);
            }
            Icon::HOST => {
                crown(p);
            }
            Icon::READY => {
                ring_check(p);
            }
            Icon::SPECTATE => {
                eye(p);
            }
            Icon::BOMB => {
                bomb(p, false);
            }
            Icon::DEFUSE => {
                bomb(p, true);
            }
            Icon::ROUND => {
                    // A ring broken into three. The gaps are 0.6 rad, 5 units of arc at this radius;
                    // the round caps take 2 of it.
                    for i in 0..3i32 {
                        let a0: f32 = (i as f32) * PI * 2.0 / 3.0 + 0.30;
                        p.arc(12.0, 12.0, 8.4, a0, a0 + PI * 2.0 / 3.0 - 0.60);
                    }
                    p.dot(12.0, 12.0, 1.5);
            }
            Icon::CLOCK => {
                timer(p);
            }

            // Interface
            Icon::CHECK => {
                p.check(12.0, 12.0, 1.9);
            }
            Icon::CROSS => {
                p.ex(12.0, 12.0, 7.2);
            }
            Icon::PLUS => {
                p.plus(12.0, 12.0, 8.4);
            }
            Icon::MINUS => {
                p.line(3.8, 12.0, 20.2, 12.0);
            }
            Icon::CHEVRON_LEFT => {
                p.chevron(12.8, 12.0, 4.2, 6.2, -1.0, 0.0);
            }
            Icon::CHEVRON_RIGHT => {
                p.chevron(11.2, 12.0, 4.2, 6.2, 1.0, 0.0);
            }
            Icon::CHEVRON_UP => {
                p.chevron(12.0, 12.8, 4.2, 6.2, 0.0, -1.0);
            }
            Icon::CHEVRON_DOWN => {
                p.chevron(12.0, 11.2, 4.2, 6.2, 0.0, 1.0);
            }
            Icon::ARROW_LEFT => {
                p.arrow(20.2, 12.0, 3.8, 12.0, 5.0);
            }
            Icon::ARROW_RIGHT => {
                p.arrow(3.8, 12.0, 20.2, 12.0, 5.0);
            }
            Icon::CLOSE => {
                p.ex(12.0, 12.0, 7.2);
            }
            Icon::MENU => {
                    for i in 0..3i32 { p.line(3.8, 6.6 + (i as f32) * 5.4, 20.2, 6.6 + (i as f32) * 5.4); }
            }
            Icon::MORE => {
                dots(p, false);
            }
            Icon::INFO => {
                info_icon(p);
            }
            Icon::WARNING => {
                warning(p);
            }
            Icon::REFRESH => {
                refresh(p);
            }
            Icon::SEARCH => {
                search(p);
            }
            Icon::FILTER => {
                filter_icon(p);
            }
            Icon::SORT => {
                    p.arrow(7.2, 20.2, 7.2, 3.8, 4.2);
                    p.arrow(16.8, 3.8, 16.8, 20.2, 4.2);
            }
            Icon::EYE => {
                eye(p);
            }

            // System
            Icon::EYE_OFF => {
                    eye(p);
                    p.line(3.4, 3.4, 20.6, 20.6);
            }
            Icon::VOLUME => {
                speaker(p, false);
            }
            Icon::BRIGHTNESS => {
                brightness(p);
            }
            Icon::FULLSCREEN => {
                fullscreen(p);
            }
            Icon::KEYBOARD => {
                keyboard(p);
            }
            Icon::MOUSE => {
                mouse_icon(p);
            }
            Icon::MONITOR => {
                monitor(p);
            }
            Icon::PING => {
                bars(p);
            }
            Icon::SAVE => {
                save_icon(p);
            }
            Icon::FOLDER => {
                folder(p);
            }
            Icon::EDIT => {
                edit_icon(p);
            }
            Icon::COPY => {
                copy_icon(p);
            }

            // Media
            Icon::PLAY => {
                play(p);
            }
            Icon::PAUSE => {
                pause(p);
            }
            Icon::STOP => {
                p.rect(5.0, 5.0, 19.0, 19.0, RADIUS);
            }
            Icon::SKIP_BACK => {
                skip(p, false);
            }
            Icon::SKIP_FORWARD => {
                skip(p, true);
            }
            Icon::RECORD => {
                    p.circle(12.0, 12.0, 9.0);
                    p.disc(12.0, 12.0, 4.4);
            }
            Icon::REPEAT => {
                repeat(p);
            }
            Icon::SHUFFLE => {
                shuffle(p);
            }

            // Editing and tools
            Icon::UNDO => {
                undo(p, false);
            }
            Icon::REDO => {
                undo(p, true);
            }
            Icon::CUT => {
                cut(p);
            }
            Icon::CLIPBOARD => {
                clipboard(p);
            }
            Icon::PASTE => {
                    clipboard(p);
                    p.arrow(12.0, 9.6, 12.0, 17.4, 3.4);
            }
            Icon::LINK => {
                link(p, false);
            }
            Icon::UNLINK => {
                link(p, true);
            }
            Icon::ZOOM_IN => {
                zoom(p, true);
            }
            Icon::ZOOM_OUT => {
                zoom(p, false);
            }
            Icon::MOVE => {
                move_icon(p);
            }
            Icon::ROTATE => {
                rotate_icon(p);
            }
            Icon::CROP => {
                crop(p);
            }
            Icon::SCALE => {
                scale_icon(p);
            }
            Icon::POINTER => {
                pointer(p);
            }
            Icon::RULER => {
                ruler(p);
            }
            Icon::MAGNET => {
                magnet(p);
            }

            // Files and data
            Icon::FILE => {
                file_body(p);
            }
            Icon::FILE_TEXT => {
                    file_body(p);
                    p.line(8.4, 8.4, 10.6, 8.4);
                    p.line(8.4, 12.4, 15.8, 12.4);
                    p.line(8.4, 16.4, 15.8, 16.4);
            }
            Icon::FILE_PLUS => {
                    file_body(p);
                    p.plus(12.2, 14.4, 3.2);
            }
            Icon::FOLDER_OPEN => {
                folder_open(p);
            }
            Icon::IMAGE => {
                image(p);
            }
            Icon::DOWNLOAD => {
                    p.arrow(12.0, 2.8, 12.0, 15.0, 5.2);
                    tray(p);
            }
            Icon::UPLOAD => {
                    p.arrow(12.0, 15.4, 12.0, 3.0, 5.2);
                    tray(p);
            }
            Icon::ARCHIVE => {
                archive(p);
            }
            Icon::CODE => {
                code(p);
            }
            Icon::TERMINAL => {
                terminal(p);
            }
            Icon::DATABASE => {
                database(p);
            }
            Icon::SERVER => {
                server(p);
            }
            Icon::PACKAGE => {
                package(p);
            }
            Icon::RECENT => {
                clock_face(p);
            }
            Icon::TABLE => {
                table(p);
            }
            Icon::TAG => {
                tag(p);
            }
            Icon::HASH => {
                hash(p);
            }
            Icon::TREE => {
                tree(p);
            }
            Icon::CHART => {
                chart(p);
            }

            // Navigation, layout and view
            Icon::HOME => {
                home(p);
            }
            Icon::ARROW_UP => {
                p.arrow(12.0, 20.2, 12.0, 3.8, 5.0);
            }
            Icon::ARROW_DOWN => {
                p.arrow(12.0, 3.8, 12.0, 20.2, 5.0);
            }
            Icon::EXTERNAL_LINK => {
                external_link(p);
            }
            Icon::SIDEBAR => {
                    window_frame(p);
                    p.line(9.0, 4.0, 9.0, 20.0);
            }
            Icon::PANEL => {
                    window_frame(p);
                    p.line(2.4, 14.4, 21.6, 14.4);
            }
            Icon::COLUMNS => {
                    window_frame(p);
                    p.line(8.8, 4.0, 8.8, 20.0);
                    p.line(15.2, 4.0, 15.2, 20.0);
            }
            Icon::GRID => {
                grid(p);
            }
            Icon::LIST => {
                list(p);
            }
            Icon::LAYERS => {
                layers(p);
            }
            Icon::MAXIMIZE => {
                p.rect(4.2, 4.2, 19.8, 19.8, FINE);
            }
            Icon::RESTORE => {
                restore(p);
            }
            Icon::MINIMIZE => {
                p.line(4.2, 16.0, 19.8, 16.0);
            }
            Icon::MORE_VERTICAL => {
                dots(p, true);
            }
            Icon::DRAG_HANDLE => {
                drag_handle(p);
            }
            Icon::HISTORY => {
                history(p);
            }
            Icon::FRAME => {
                    frame_corners(p);
                    p.rect(8.8, 8.8, 15.2, 15.2, FINE);
            }
            Icon::FRAME_ALL => {
                    frame_corners(p);
                    p.dot(8.4, 14.6, 1.2);
                    p.dot(13.4, 9.4, 1.2);
                    p.dot(16.0, 15.6, 1.2);
            }
            Icon::FOCUS => {
                focus(p);
            }

            // Status
            Icon::BELL => {
                bell(p);
            }
            Icon::BELL_OFF => {
                    bell(p);
                    p.line(3.4, 3.4, 20.6, 20.6);
            }
            Icon::CHECK_CIRCLE => {
                ring_check(p);
            }
            Icon::X_CIRCLE => {
                    p.circle(12.0, 12.0, 9.4);
                    p.ex(12.0, 12.0, 3.6);
            }
            Icon::ALERT_CIRCLE => {
                    p.circle(12.0, 12.0, 9.4);
                    p.line(12.0, 7.2, 12.0, 12.8);
                    p.dot(12.0, 16.6, 1.1);
            }
            Icon::HELP => {
                question(p);
            }
            Icon::LOADER => {
                loader(p);
            }
            Icon::PIN => {
                pin(p);
            }
            Icon::BOOKMARK => {
                p.path(&[6.0, 2.8, 18.0, 2.8, 18.0, 21.2, 12.0, 16.4, 6.0, 21.2], true, RADIUS);
            }
            Icon::HEART => {
                heart(p);
            }
            Icon::SHARE => {
                share(p);
            }
            Icon::SEND => {
                send(p);
            }
            Icon::INBOX => {
                inbox(p);
            }
            Icon::SPARKLE => {
                sparkle(p);
            }

            // World and map editing
            Icon::GLOBE => {
                globe(p);
            }
            Icon::CUBE => {
                cube(p);
            }
            Icon::WIRE => {
                wire(p);
            }
            Icon::ROAD => {
                road(p);
            }
            Icon::STREET => {
                street(p);
            }
            Icon::ROUTE => {
                route(p);
            }
            Icon::ZONE => {
                zone(p);
            }
            Icon::MARKER => {
                marker(p);
            }
            Icon::BOUNDARY => {
                boundary(p);
            }
            Icon::CHUNK => {
                chunk(p);
            }
            Icon::STREAM => {
                stream(p);
            }
            Icon::TEXTURE => {
                texture(p);
            }
            Icon::TRAFFIC => {
                traffic(p);
            }
            Icon::GAUGE => {
                gauge(p);
            }
            Icon::SUN => {
                sun(p);
            }
            Icon::MOON => {
                moon(p);
            }
            Icon::CLOUD => {
                cloud(p);
            }
            Icon::MAP_PIN => {
                map_pin(p);
            }
            Icon::COMPASS => {
                compass(p);
            }

            // Things
            Icon::PALETTE => {
                palette(p);
            }
            Icon::BRUSH => {
                brush(p);
            }
            Icon::CAMERA => {
                camera(p);
            }
            Icon::BULB => {
                bulb(p);
            }
            Icon::BUG => {
                bug(p);
            }
            Icon::WRENCH => {
                wrench(p);
            }
            Icon::WIFI => {
                wifi(p);
            }
            Icon::BATTERY => {
                battery(p);
            }
            Icon::CPU => {
                cpu(p);
            }
            Icon::PLUG => {
                plug(p);
            }
            Icon::MUSIC => {
                music(p);
            }
            Icon::VIDEO => {
                video(p);
            }
            Icon::HEADPHONES => {
                headphones(p);
            }
            Icon::GAMEPAD => {
                gamepad(p);
            }
            Icon::BOOK => {
                book(p);
            }
            Icon::SLIDERS => {
                sliders(p);
            }
            Icon::FLASK => {
                flask(p);
            }

            _ => {}
        }
    }
}

// -- Morphs --------------------------------------------------------------------------------

/// A bar of half-length `half` through (cx, cy) at `angle`.
fn ic_bar(p: &P<'_, '_>, cx: f32, cy: f32, half: f32, angle: f32) {
    let (dx, dy) = (angle.cos() * half, angle.sin() * half);
    p.line(cx - dx, cy - dy, cx + dx, cy + dy);
}

/// The first `frac` of an open path, by length (grid units).
fn ic_partial_path(p: &P<'_, '_>, xy: &[f32], frac: f32, fillet: f32) {
    let pairs = xy.len() / 2;
    if frac <= 0.0 || pairs < 2 { return; }
    if frac >= 1.0 {
        p.path(xy, false, fillet);
        return;
    }
    let mut total = 0.0f32;
    for i in 1..pairs { total += ic_lensq(Vec2::new(xy[i * 2] - xy[i * 2 - 2], xy[i * 2 + 1] - xy[i * 2 - 1])).sqrt(); }
    let mut want = total * frac;
    let mut out = [0.0f32; 32];
    let mut n = 0usize;
    out[n] = xy[0];
    out[n + 1] = xy[1];
    n += 2;
    let mut i = 1;
    while i < pairs && n < 30 {
        let (sx, sy) = (xy[i * 2] - xy[i * 2 - 2], xy[i * 2 + 1] - xy[i * 2 - 1]);
        let l = (sx * sx + sy * sy).sqrt();
        if l >= want {
            let k = if l > 0.0 { want / l } else { 0.0 };
            out[n] = xy[i * 2 - 2] + sx * k;
            out[n + 1] = xy[i * 2 - 1] + sy * k;
            n += 2;
            break;
        }
        out[n] = xy[i * 2];
        out[n + 1] = xy[i * 2 + 1];
        n += 2;
        want -= l;
        i += 1;
    }
    p.path(&out[..n], false, fillet);
}

fn ic_record_morph(p: &P<'_, '_>, morph: IconMorph, t: f32) {
    let t = ic_clamp01(t);
    match morph {
        IconMorph::MenuClose => {
            let half = ic_lerpf(8.2, 10.18, t);
            ic_bar(p, 12.0, ic_lerpf(6.6, 12.0, t), half, t * PI * 0.25);
            if t < 0.5 {
                p.fade_next(1.0 - t * 2.0);
                ic_bar(p, 12.0, 12.0, 8.2 * (1.0 - t), 0.0);
                p.fade_next(1.0);
            }
            ic_bar(p, 12.0, ic_lerpf(17.4, 12.0, t), half, -t * PI * 0.25);
        }
        IconMorph::PlayPause => {
            // The triangle becomes the left bar; the right bar grows out of the middle.
            let q = [ic_lerpf(6.8, 6.0, t), 4.0, ic_lerpf(19.8, 10.0, t), ic_lerpf(12.0, 4.0, t), ic_lerpf(19.8, 10.0, t), ic_lerpf(12.0, 20.0, t),
                     ic_lerpf(6.8, 6.0, t), 20.0];
            p.path(&q, true, ic_lerpf(RADIUS, FINE, t));
            if t > 0.02 {
                p.fade_next(t);
                let hh = 8.0 * t;
                p.rect(14.0, 12.0 - hh, 18.0, 12.0 + hh, FINE);
                p.fade_next(1.0);
            }
        }
        IconMorph::PlusMinus => {
            p.line(ic_lerpf(3.6, 3.8, t), 12.0, ic_lerpf(20.4, 20.2, t), 12.0);
            if t < 0.98 {
                p.fade_next(1.0 - t);
                ic_bar(p, 12.0, 12.0, 8.4 * (1.0 - t), PI * 0.5);
                p.fade_next(1.0);
            }
        }
        IconMorph::PlusClose => {
            let half = ic_lerpf(8.4, 10.18, t);
            let a = t * PI * 0.25;
            ic_bar(p, 12.0, 12.0, half, a);
            ic_bar(p, 12.0, 12.0, half, a + PI * 0.5);
        }
        IconMorph::ChevronRightDown => {
            let a = t * PI * 0.5;
            let (cs, sn) = (a.cos(), a.sin());
            let src = [7.0f32, 5.8, 15.4, 12.0, 7.0, 18.2];
            let mut xy = [0.0f32; 6];
            for i in 0..3 {
                let (x, y) = (src[i * 2] - 12.0, src[i * 2 + 1] - 12.0);
                xy[i * 2] = 12.0 + x * cs - y * sn;
                xy[i * 2 + 1] = 12.0 + x * sn + y * cs;
            }
            p.path(&xy, false, FINE);
        }
        IconMorph::ArrowLeftRight => {
            let a = t * PI;
            let (cs, sn) = (a.cos(), a.sin());
            // ArrowLeft runs 20.2 -> 3.8; half a turn later it is ArrowRight.
            p.arrow(12.0 + 8.2 * cs, 12.0 + 8.2 * sn, 12.0 - 8.2 * cs, 12.0 - 8.2 * sn, 5.0);
        }
        IconMorph::CheckCross => {
            let chk = [12.0 - 9.12, 12.0, 12.0 - 3.04, 12.0 + 6.46, 12.0 + 9.12, 12.0 - 7.22];
            ic_partial_path(p, &chk, 1.0 - ic_clamp01(t * 2.0), FINE);
            let f = ic_clamp01(t * 2.0 - 1.0);
            let (a, b) = ([4.8f32, 4.8, 19.2, 19.2], [19.2f32, 4.8, 4.8, 19.2]);
            ic_partial_path(p, &a, ic_clamp01(f * 2.0), 0.0);
            ic_partial_path(p, &b, ic_clamp01(f * 2.0 - 1.0), 0.0);
        }
        IconMorph::EyeEyeOff => {
            drawn::eye(p);
            ic_partial_path(p, &[3.4, 3.4, 20.6, 20.6], t, 0.0);
        }
        IconMorph::LockUnlock => {
            // The shackle lifts clear of the body, swings out to the right and settles.
            let lift = ic_smooth(t / 0.45) - ic_smooth((t - 0.55) / 0.45);
            let swing = ic_smooth((t - 0.35) / 0.65);
            let (cx, ly) = (ic_lerpf(12.0, 15.8, swing), 9.6 - 2.2 * lift);
            p.arc(cx, ly, 4.4, PI, PI * 2.0);
            p.line(cx - 4.4, ly, cx - 4.4, ic_lerpf(11.4, ly, swing));
            p.line(cx + 4.4, ly, cx + 4.4, 11.4);
            p.rect(4.6, 11.4, 19.4, 20.8, RADIUS);
            p.dot(12.0, 16.0, 1.2);
        }
        IconMorph::MicMute => {
            drawn::mic_body(p);
            ic_partial_path(p, &[3.8, 3.8, 20.2, 20.2], t, 0.0);
        }
    }
}

// -- Registry --------------------------------------------------------------------------------

struct UserIcon {
    name: String,
    f: Option<IconDrawFn>,
}

/// A static icon is tessellated once per size and copied after. The mesh is
/// recorded with sentinel colours (white = primary, black = secondary), so
/// one entry serves any colour, and stored unrotated about the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct CacheKey {
    icon: i32,
    style: i32,
    size8: i32,
    thick16: i32,
    fringe64: i32,
    flags: i32,
}

#[derive(Default)]
struct CacheEntry {
    key: CacheKey,
    pos: Vec<Vec2>,
    alpha: Vec<u8>,
    tag: Vec<u8>,
    idx: Vec<i32>,
}

/// Everything the module remembers, per context (`ic_IconState`): registered
/// icons, overrides of the built-in set, imported SVGs and the cache.
pub(crate) struct IconState {
    user: Vec<UserIcon>,
    overrides: Vec<Option<IconDrawFn>>,
    cache: Vec<CacheEntry>,
    /// Key hash -> index + 1.
    cache_map: HashMap<u64, i32>,
    cache_on: bool,
    /// animated_icon(): last frame's `active`.
    active_edge: HashMap<u64, bool>,
}

impl Default for IconState {
    fn default() -> Self {
        IconState { user: Vec::new(), overrides: vec![None; ICON_COUNT as usize], cache: Vec::new(), cache_map: HashMap::new(), cache_on: true,
                    active_edge: HashMap::new() }
    }
}

#[inline]
fn ic_is_builtin(id: i32) -> bool { (0..ICON_COUNT).contains(&id) }

impl IconState {
    fn user(&self, id: i32) -> Option<&UserIcon> {
        let k = id - Icon::USER_FIRST.0;
        if k >= 0 { self.user.get(k as usize) } else { None }
    }
    fn exists(&self, id: i32) -> bool { ic_is_builtin(id) || self.user(id).is_some() }
    fn cache_clear_all(&mut self) {
        self.cache.clear();
        self.cache_map.clear();
    }
}

/// Names compare case-insensitively on letters and digits only.
fn ic_same_name(a: &str, b: &str) -> bool {
    let fa = a.bytes().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase());
    let fb = b.bytes().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase());
    fa.eq(fb)
}

/// Records icon `id` through the pen (an override or user drawing when the
/// registry has one). False when the icon does not exist.
fn ic_record_icon(p: &P<'_, '_>, id: i32, st: Option<&IconState>) -> bool {
    if ic_is_builtin(id) {
        match st.and_then(|s| s.overrides[id as usize].clone()) {
            Some(f) => f(p),
            None => drawn::draw_builtin(p, id),
        }
        return true;
    }
    if let Some(ui) = st.and_then(|s| s.user(id)) {
        if let Some(f) = ui.f.clone() { f(p); }
        return true;
    }
    false
}

/// An SVG drawn through the pen, so it takes the icon's colour, weight and
/// style. Everything is tinted with the icon colour; each paint's own opacity is kept.
fn ic_draw_svg_icon(p: &P<'_, '_>, svg: &Svg) {
    let vb = svg.view_box;
    let span = ic_vmax(vb.z, vb.w);
    let k = if span > 0.0 { GRID / span } else { 1.0 };
    let (ox, oy) = ((GRID - vb.z * k) * 0.5 - vb.x * k, (GRID - vb.w * k) * 0.5 - vb.y * k);
    let mut pts: Vec<Vec2> = Vec::new();
    for sh in &svg.shapes {
        pts.clear();
        for c in sh.first_contour..sh.first_contour + sh.contour_count {
            let (first, n) = (svg.contour_start[c as usize] as usize, svg.contour_size(c) as usize);
            for q in &svg.points[first..first + n] { pts.push(p.at(ox + q.x * k, oy + q.y * k)); }
        }
        let fill = sh.fill_current || sh.fill.a() != 0;
        let stroke = sh.stroke_current || sh.stroke.a() != 0;
        if fill {
            let mut spans: Vec<&[Vec2]> = Vec::new();
            let mut at = 0usize;
            for c in sh.first_contour..sh.first_contour + sh.contour_count {
                let n = svg.contour_size(c) as usize;
                spans.push(&pts[at..at + n]);
                at += n;
            }
            ic_emit_fill(p, &spans, sh.fill_rule, if sh.fill_current { 1.0 } else { ic_alpha_of(sh.fill) });
        }
        if stroke {
            // Widths keep their ratio to the grid's 2-unit stroke.
            let w = p.s.thickness * sh.stroke_width * k / STROKE;
            let a = if sh.stroke_current { 1.0 } else { ic_alpha_of(sh.stroke) };
            let keep = match &*p.sink.borrow() { Sink::Record(r) => r.alpha, Sink::Draw(_) => 1.0 };
            if let Sink::Record(r) = &mut *p.sink.borrow_mut() { r.alpha = keep * a; }
            let mut at = 0usize;
            for c in sh.first_contour..sh.first_contour + sh.contour_count {
                let n = svg.contour_size(c) as usize;
                ic_emit_stroke(p, &pts[at..at + n], svg.contour_closed[c as usize] != 0, 0.0, sh.cap, sh.join, w);
                at += n;
            }
            if let Sink::Record(r) = &mut *p.sink.borrow_mut() { r.alpha = keep; }
        }
    }
}

// -- Cache -----------------------------------------------------------------------------------

const SENT_PRI: Color = Color::rgba(255, 255, 255, 255);
const SENT_SEC: Color = Color::rgba(0, 0, 0, 255);

fn ic_hash_key(k: &CacheKey) -> u64 {
    let f = [k.icon, k.style, k.size8, k.thick16, k.fringe64, k.flags];
    let mut h: u64 = 1_469_598_103_934_665_603;
    for v in f {
        for b in 0..4 {
            h ^= ((v as u32) >> (b * 8)) as u8 as u64;
            h = h.wrapping_mul(1_099_511_628_211);
        }
    }
    if h != 0 { h } else { 1 }
}

fn ic_cache_find<'a>(st: &'a IconState, k: &CacheKey) -> Option<&'a CacheEntry> {
    let &i = st.cache_map.get(&ic_hash_key(k))?;
    if i <= 0 || i as usize > st.cache.len() { return None; }
    let e = &st.cache[i as usize - 1];
    if e.key == *k { Some(e) } else { None }
}

/// Stores what was drawn into [vtx0, end) / [idx0, end).
fn ic_cache_store(st: &mut IconState, k: &CacheKey, dl: &DrawList, vtx0: usize, idx0: usize, c: Vec2) {
    let h = ic_hash_key(k);
    if st.cache_map.contains_key(&h) { return; } // a different key on the same hash: leave it uncached
    if st.cache.len() >= CACHE_MAX { st.cache_clear_all(); }
    let (vtx, idx) = (dl.vertices(), dl.indices());
    let nv = vtx.len() - vtx0;
    let mut e = CacheEntry { key: *k, pos: Vec::with_capacity(nv), alpha: Vec::with_capacity(nv), tag: Vec::with_capacity(nv), idx: Vec::new() };
    for v in &vtx[vtx0..] {
        e.pos.push(ic_sub(v.pos, c));
        e.alpha.push(v.col.a());
        e.tag.push(if v.col.r() > 127 { 0 } else { 1 });
    }
    for &i in &idx[idx0..] {
        let local = i as i64 - vtx0 as i64;
        if local < 0 || local >= nv as i64 { return; }
        e.idx.push(local as i32);
    }
    st.cache.push(e);
    st.cache_map.insert(h, st.cache.len() as i32);
}

fn ic_copy_entry(dl: &mut DrawList, e: &CacheEntry, c: Vec2, rotation: f32, pri: Color, sec: Color) {
    let (nv, ni) = (e.pos.len(), e.idx.len());
    if nv == 0 || ni == 0 { return; }
    let base = dl.prim_reserve(nv as u32, ni as u32);
    let uv = dl.white_uv();
    let (cs, sn) = (rotation.cos(), rotation.sin());
    let ga = dl.global_alpha;
    for i in 0..nv {
        let q = e.pos[i];
        let pos = Vec2::new(c.x + q.x * cs - q.y * sn, c.y + q.x * sn + q.y * cs);
        dl.prim_write_vtx(pos, uv, ic_scale_alpha(if e.tag[i] != 0 { sec } else { pri }, e.alpha[i] as f32 / 255.0 * ga));
    }
    for &i in &e.idx { dl.prim_write_idx(base + i as DrawIdx); }
}

/// Sentinel colours drawn into [vtx0, end) become the real ones; rotate about c.
fn ic_recolour(dl: &mut DrawList, vtx0: usize, c: Vec2, rotation: f32, pri: Color, sec: Color) {
    let (cs, sn) = (rotation.cos(), rotation.sin());
    for v in dl.vertices_mut().iter_mut().skip(vtx0) {
        let is_sec = v.col.r() <= 127;
        v.col = ic_scale_alpha(if is_sec { sec } else { pri }, v.col.a() as f32 / 255.0);
        if rotation != 0.0 {
            let (x, y) = (v.pos.x - c.x, v.pos.y - c.y);
            v.pos = Vec2::new(c.x + x * cs - y * sn, c.y + x * sn + y * cs);
        }
    }
}

// -- Drawing ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Job {
    icon: i32,
    morph: Option<IconMorph>,
    morph_t: f32,
    centre: Vec2,
    size: f32,
    thickness: f32,
    rotation: f32,
}

impl Default for Job {
    fn default() -> Self { Job { icon: Icon::NONE.0, morph: None, morph_t: 0.0, centre: Vec2::ZERO, size: 0.0, thickness: 0.0, rotation: 0.0 } }
}

fn ic_draw_job(dl: &mut DrawList, job: &Job, pt: &Paint, st: Option<&IconState>) {
    let sink = RefCell::new(Sink::Record(Rec::default()));
    let pending = RefCell::new(Vec::new());
    {
        let pen = IconPen {
            origin: Vec2::new(job.centre.x - job.size * 0.5, job.centre.y - job.size * 0.5),
            u: job.size / GRID,
            s: Stroke::new(pt.pri, job.thickness),
            sink: &sink,
            pending: &pending,
        };
        match job.morph {
            Some(m) => ic_record_morph(&pen, m, job.morph_t),
            None => {
                if !ic_record_icon(&pen, job.icon, st) { return; }
            }
        }
    }
    let Sink::Record(mut r) = sink.into_inner() else { return };
    if job.rotation != 0.0 { ic_rotate_recording(&mut r, job.centre, job.rotation); }
    ic_render(dl, &r, pt);
}

/// Text colour and window background: the style colours a paint resolves against.
#[derive(Clone, Copy, Debug)]
struct StyleCols {
    text: Color,
    window_bg: Color,
}

fn ic_resolve_paint(p: &IconParams, sc: StyleCols) -> Paint {
    let col = if p.color.0 != 0 { p.color } else { sc.text };
    let mut sec = p.secondary;
    if sec.0 == 0 {
        // Filled knocks details out in the window background; Duotone washes in the colour.
        sec = if p.style == IconStyle::Filled {
            let bg = sc.window_bg;
            ic_scale_alpha(Color::rgba(bg.r(), bg.g(), bg.b(), 255), ic_alpha_of(col))
        } else {
            ic_scale_alpha(col, 0.28)
        };
    }
    Paint { style: p.style, trim: ic_clamp01(p.trim), pri: ic_scale_alpha(col, p.alpha), sec: ic_scale_alpha(sec, p.alpha) }
}

/// The designed weight is 2 of the grid's 24 units; Scale grows the stroke with the icon.
fn ic_geometry(p: &IconParams, centre: Vec2, size: f32) -> (Vec2, f32, f32) {
    let sz = size * p.scale;
    let th = if p.thickness > 0.0 { p.thickness * p.scale } else { sz / GRID * STROKE };
    let mut c = ic_add(centre, p.offset);
    if p.rotation == 0.0 && p.scale == 1.0 {
        // Still icons land their grid origin on a whole pixel, so a row of them renders alike.
        let (ox, oy) = ((c.x - sz * 0.5 + 0.5).floor(), (c.y - sz * 0.5 + 0.5).floor());
        c = Vec2::new(ox + sz * 0.5, oy + sz * 0.5);
    }
    (c, sz, th)
}

fn ic_draw_icon_id(dl: &mut DrawList, st: &mut IconState, sc: StyleCols, icon: i32, centre: Vec2, size: f32, p: &IconParams) {
    if !(size > 0.0 && p.scale > 0.0 && p.alpha > 0.0 && p.trim > 0.0 && st.exists(icon)) { return; }
    if !size.is_finite() || !centre.x.is_finite() || !centre.y.is_finite() || !p.scale.is_finite() || !p.rotation.is_finite()
        || !p.thickness.is_finite() || !p.offset.x.is_finite() || !p.offset.y.is_finite()
    {
        return;
    }
    let pt = ic_resolve_paint(p, sc);
    let (c, sz, th) = ic_geometry(p, centre, size);
    let mut job = Job { icon, centre: c, size: sz, thickness: th, ..Default::default() };
    if !st.cache_on || p.trim < 1.0 || p.scale != 1.0 {
        job.rotation = p.rotation;
        ic_draw_job(dl, &job, &pt, Some(st));
        return;
    }
    let key = CacheKey {
        icon,
        style: p.style as i32,
        size8: (job.size.min(1.0e6) * 8.0 + 0.5) as i32,
        thick16: (job.thickness.min(1.0e6) * 16.0 + 0.5) as i32,
        fringe64: (dl.fringe_scale.clamp(0.0, 1.0e4) * 64.0 + 0.5) as i32,
        flags: if dl.anti_aliased { 1 } else { 0 },
    };
    if let Some(e) = ic_cache_find(st, &key) {
        ic_copy_entry(dl, e, job.centre, p.rotation, pt.pri, pt.sec);
        return;
    }
    // Recorded at full strength in sentinel colours; the list's own alpha is applied by recolour().
    let (vtx0, idx0) = (dl.vertices().len(), dl.indices().len());
    let cmd0 = dl.commands().len();
    let list_alpha = dl.global_alpha;
    dl.global_alpha = 1.0;
    let sent = Paint { pri: SENT_PRI, sec: SENT_SEC, ..pt };
    ic_draw_job(dl, &job, &sent, Some(st));
    dl.global_alpha = list_alpha;
    if dl.commands().len() <= cmd0 + 1 && dl.vertices().len() > vtx0 { ic_cache_store(st, &key, dl, vtx0, idx0, job.centre); }
    ic_recolour(dl, vtx0, job.centre, p.rotation, ic_scale_alpha(pt.pri, list_alpha), ic_scale_alpha(pt.sec, list_alpha));
}

/// The code point of a built-in icon's glyph (U+E000 + id; 0 when not built in).
pub fn get_builtin_icon_codepoint(icon: Icon) -> u32 { if ic_is_builtin(icon.0) { CODEPOINT_BASE + icon.0 as u32 } else { 0 } }

/// Name of a built-in icon ("" when not built in).
pub fn get_builtin_icon_name(icon: Icon) -> &'static str { if ic_is_builtin(icon.0) { ICON_NAMES[icon.0 as usize] } else { "" } }

// -- Icons in text -----------------------------------------------------------------------------

/// Coverage of a draw list's triangles in a w x h mask: vertex alpha, 4 x 4
/// samples a pixel, composited with "over". `dst` is pre-cleared.
fn ic_raster_coverage(dl: &DrawList, dst: &mut [u8], w: i32, h: i32) {
    let (vtx, idx) = (dl.vertices(), dl.indices());
    let mut t = 0;
    while t + 2 < idx.len() {
        let (ia, ib, ic) = (idx[t] as usize, idx[t + 1] as usize, idx[t + 2] as usize);
        t += 3;
        if ia >= vtx.len() || ib >= vtx.len() || ic >= vtx.len() { continue; }
        let (a, b, c) = (&vtx[ia], &vtx[ib], &vtx[ic]);
        let area = (b.pos.x - a.pos.x) * (c.pos.y - a.pos.y) - (b.pos.y - a.pos.y) * (c.pos.x - a.pos.x);
        if area.is_nan() || area.abs() <= 1e-9 { continue; } // degenerate, or NaN
        let inv = 1.0 / area;
        let (fx0, fx1) = (ic_vmin(a.pos.x, ic_vmin(b.pos.x, c.pos.x)), ic_vmax(a.pos.x, ic_vmax(b.pos.x, c.pos.x)));
        let (fy0, fy1) = (ic_vmin(a.pos.y, ic_vmin(b.pos.y, c.pos.y)), ic_vmax(a.pos.y, ic_vmax(b.pos.y, c.pos.y)));
        if !(fx1 >= 0.0 && fy1 >= 0.0 && fx0 <= w as f32 && fy0 <= h as f32) { continue; }
        let (x0, x1) = (ic_vmax(fx0, 0.0).floor() as i32, ic_vmin(fx1, w as f32).ceil() as i32);
        let (y0, y1) = (ic_vmax(fy0, 0.0).floor() as i32, ic_vmin(fy1, h as f32).ceil() as i32);
        let (aa, ab, ac) = (a.col.a() as f32, b.col.a() as f32, c.col.a() as f32);
        if aa + ab + ac <= 0.0 { continue; }
        let mut y = y0;
        while y < y1 && y < h {
            let mut x = x0;
            while x < x1 && x < w {
                let mut sum = 0.0f32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                        let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                        let w0 = ((b.pos.x - px) * (c.pos.y - py) - (b.pos.y - py) * (c.pos.x - px)) * inv;
                        let w1 = ((c.pos.x - px) * (a.pos.y - py) - (c.pos.y - py) * (a.pos.x - px)) * inv;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 { continue; }
                        sum += w0 * aa + w1 * ab + w2 * ac;
                    }
                }
                if sum > 0.0 {
                    let cov = ic_clamp01(sum / (16.0 * 255.0));
                    let d = &mut dst[y as usize * w as usize + x as usize];
                    let out = *d as f32 + (255.0 - *d as f32) * cov;
                    *d = (if out > 255.0 { 255.0 } else { out + 0.5 }) as u8;
                }
                x += 1;
            }
            y += 1;
        }
    }
}

/// Coverage of `icon` in a w x h mask (pre-cleared), centred at (cx, cy) texels.
fn ic_raster_glyph(icon: i32, style: IconStyle, px: f32, cx: f32, cy: f32, w: i32, h: i32, out: &mut [u8], st: Option<&IconState>) {
    let mut dl = DrawList::new();
    let reset = |dl: &mut DrawList| {
        dl.clear();
        dl.reset_for_new_frame();
        dl.anti_aliased = true;
        dl.fringe_scale = 1.0;
        dl.global_alpha = 1.0;
        dl.push_clip_rect_with(Rect::new(Vec2::ZERO, Vec2::new(w as f32, h as f32)), false);
    };
    let job = Job { icon, centre: Vec2::new(cx, cy), size: px, thickness: px / GRID * STROKE, ..Default::default() };
    let mut pt = Paint { style, pri: Color::rgba(255, 255, 255, 255), ..Default::default() };
    if style == IconStyle::Filled {
        // Knock-outs have to be holes in a coverage mask: the solid pass, minus the details.
        pt.sec = Color::rgba(255, 255, 255, 0);
        reset(&mut dl);
        ic_draw_job(&mut dl, &job, &pt, st);
        ic_raster_coverage(&dl, out, w, h);
        let mut knock = vec![0u8; out.len()];
        pt.pri = Color::rgba(255, 255, 255, 0);
        pt.sec = Color::rgba(255, 255, 255, 255);
        reset(&mut dl);
        ic_draw_job(&mut dl, &job, &pt, st);
        ic_raster_coverage(&dl, &mut knock, w, h);
        for i in 0..out.len() { out[i] = ((out[i] as u32 * (255 - knock[i] as u32) + 127) / 255) as u8; }
        return;
    }
    pt.sec = if style == IconStyle::Duotone { Color::rgba(255, 255, 255, 71) } else { Color::rgba(255, 255, 255, 0) };
    reset(&mut dl);
    ic_draw_job(&mut dl, &job, &pt, st);
    ic_raster_coverage(&dl, out, w, h);
}

/// Adds the icon set to a font of the atlas as private-use glyphs at U+E000 +
/// icon id. Call after adding the font and before `FontAtlas::build()`.
/// `font_index` `None` = the font added last; `size_pixels` 0 = that font's
/// size. Glyphs are white with coverage in alpha, so text colour tints them.
/// Returns the number of glyphs added (0 on failure). This free form adds the
/// built-in set; [`Context::add_icon_font`] adds the registered icons too.
pub fn add_icon_font(atlas: &mut FontAtlas, size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32 {
    add_icon_font_impl(atlas, size_pixels, font_index, style, None)
}

fn add_icon_font_impl(atlas: &mut FontAtlas, size_pixels: f32, font_index: Option<usize>, style: IconStyle, st: Option<&IconState>) -> i32 {
    if atlas.font_count() == 0 { return 0; }
    let font_index = font_index.unwrap_or(atlas.font_count() - 1);
    if font_index >= atlas.font_count() { return 0; }
    let mut px = if size_pixels > 0.0 && size_pixels.is_finite() { size_pixels } else { atlas.get_font_size(font_index) };
    if px.is_nan() || px < 4.0 { px = 4.0; }
    if px > 256.0 { px = 256.0; }
    // An icon is a square of the font size centred on the text's line: a pixel of margin
    // each side keeps the round caps' anti-aliasing inside the bitmap.
    let cell = px.ceil() as i32 + 2;
    let mut mask = vec![0u8; (cell * cell) as usize];
    let mut rgba = vec![0u8; mask.len() * 4];
    let mut added = 0;
    let total = ICON_COUNT + st.map_or(0, |s| s.user.len() as i32);
    for n in 0..total {
        let id = if n < ICON_COUNT { n } else { Icon::USER_FIRST.0 + (n - ICON_COUNT) };
        mask.fill(0);
        ic_raster_glyph(id, style, px, cell as f32 * 0.5, cell as f32 * 0.5, cell, cell, &mut mask, st);
        for (i, &m) in mask.iter().enumerate() {
            rgba[i * 4] = 255;
            rgba[i * 4 + 1] = 255;
            rgba[i * 4 + 2] = 255;
            rgba[i * 4 + 3] = m;
        }
        let r = atlas.add_custom_glyph(font_index, CODEPOINT_BASE + id as u32, cell as u32, cell as u32, px, Vec2::new(-1.0, 0.0), &rgba);
        if r == FONT_ATLAS_RECT_INVALID { continue; }
        atlas.set_custom_glyph_line_centered(r, true); // the font's metrics are only known at build()
        added += 1;
    }
    added
}

// -- Context API -------------------------------------------------------------------------------

impl Context {
    fn icon_state_take(&mut self) -> Box<IconState> { self.enh().icons.take().unwrap_or_default() }
    fn icon_state_put(&mut self, st: Box<IconState>) { self.enh().icons = Some(st); }
    fn icon_style_cols(&self) -> StyleCols {
        StyleCols { text: self.style_color(StyleColor::Text, 1.0), window_bg: self.style.colors[StyleColor::WindowBg] }
    }

    /// Draws an icon in a square of `size` centred on `centre`. `col`
    /// `Color(0)` = the text colour; `thickness` 0 = the designed weight (size/12).
    ///
    /// Uses `col = Color(0)`, `thickness = 0.0`; [`draw_icon_with`](Self::draw_icon_with) takes every argument.
    pub fn draw_icon(&mut self, target: DrawTarget, icon: Icon, centre: Vec2, size: f32) { self.draw_icon_with(target, icon, centre, size, Color(0), 0.0) }
    /// [`draw_icon`](Self::draw_icon) with every argument.
    ///
    /// Draws an icon in a square of `size` centred on `centre`. `col`
    /// `Color(0)` = the text colour; `thickness` 0 = the designed weight (size/12).
    pub fn draw_icon_with(&mut self, target: DrawTarget, icon: Icon, centre: Vec2, size: f32, col: Color, thickness: f32) {
        let p = IconParams { color: col, thickness, ..Default::default() };
        self.draw_icon_ex(target, icon, centre, size, &p);
    }

    /// Draws an icon with every parameter.
    pub fn draw_icon_ex(&mut self, target: DrawTarget, icon: Icon, centre: Vec2, size: f32, p: &IconParams) {
        let sc = self.icon_style_cols();
        let mut st = self.icon_state_take();
        ic_draw_icon_id(self.dl(target), &mut st, sc, icon.0, centre, size, p);
        self.icon_state_put(st);
    }

    /// A two-state morph between related icons at `t` (0..1).
    ///
    /// Uses `p = &IconParams::default()`; [`draw_icon_morph_with`](Self::draw_icon_morph_with) takes every argument.
    pub fn draw_icon_morph(&mut self, target: DrawTarget, morph: IconMorph, t: f32, centre: Vec2, size: f32) { self.draw_icon_morph_with(target, morph, t, centre, size, &IconParams::default()) }
    /// [`draw_icon_morph`](Self::draw_icon_morph) with every argument.
    ///
    /// A two-state morph between related icons at `t` (0..1).
    pub fn draw_icon_morph_with(&mut self, target: DrawTarget, morph: IconMorph, t: f32, centre: Vec2, size: f32, p: &IconParams) {
        if !(size > 0.0 && p.scale > 0.0 && p.alpha > 0.0 && size.is_finite() && t.is_finite() && centre.x.is_finite() && centre.y.is_finite()) {
            return;
        }
        let pt = ic_resolve_paint(p, self.icon_style_cols());
        let (c, sz, th) = ic_geometry(p, centre, size);
        let job = Job { morph: Some(morph), morph_t: t, rotation: p.rotation, centre: c, size: sz, thickness: th, ..Default::default() };
        let st = self.icon_state_take();
        ic_draw_job(self.dl(target), &job, &pt, Some(&st));
        self.icon_state_put(st);
    }

    /// Any icon to any other: the old one turns and shrinks away as the new one turns in.
    ///
    /// Uses `p = &IconParams::default()`; [`draw_icon_transition_with`](Self::draw_icon_transition_with) takes every argument.
    pub fn draw_icon_transition(&mut self, target: DrawTarget, from: Icon, to: Icon, t: f32, centre: Vec2, size: f32) { self.draw_icon_transition_with(target, from, to, t, centre, size, &IconParams::default()) }
    /// [`draw_icon_transition`](Self::draw_icon_transition) with every argument.
    ///
    /// Any icon to any other: the old one turns and shrinks away as the new one turns in.
    pub fn draw_icon_transition_with(&mut self, target: DrawTarget, from: Icon, to: Icon, t: f32, centre: Vec2, size: f32, p: &IconParams) {
        let e = ic_smooth(if t.is_finite() { t } else { 1.0 });
        if e < 1.0 {
            let a = IconParams { scale: p.scale * (1.0 - 0.45 * e), rotation: p.rotation + 0.9 * e, alpha: p.alpha * (1.0 - e), ..*p };
            self.draw_icon_ex(target, from, centre, size, &a);
        }
        if e > 0.0 {
            let b = IconParams { scale: p.scale * (0.55 + 0.45 * e), rotation: p.rotation - 0.9 * (1.0 - e), alpha: p.alpha * e, ..*p };
            self.draw_icon_ex(target, to, centre, size, &b);
        }
    }

    // -- Names and the registry --

    /// Name of an icon ("" when unknown).
    pub fn get_icon_name(&mut self, icon: Icon) -> String {
        if ic_is_builtin(icon.0) { return ICON_NAMES[icon.0 as usize].to_string(); }
        let st = self.icon_state_take();
        let r = st.user(icon.0).map(|u| u.name.clone()).unwrap_or_default();
        self.icon_state_put(st);
        r
    }

    /// Icon by name (case-insensitive, `_` and `-` ignored; "VgIcon::" / "VanIcon_" prefixes accepted).
    pub fn find_icon(&mut self, name: &str) -> Icon {
        if name.is_empty() { return Icon::NONE; }
        let name = name.strip_prefix("VgIcon::").or_else(|| name.strip_prefix("VanIcon_")).unwrap_or(name);
        if let Some(i) = ICON_NAMES.iter().position(|n| ic_same_name(n, name)) { return Icon(i as i32); }
        let st = self.icon_state_take();
        let r = st.user.iter().position(|u| ic_same_name(&u.name, name)).map_or(Icon::NONE, |i| Icon(Icon::USER_FIRST.0 + i as i32));
        self.icon_state_put(st);
        r
    }

    /// Built-in + registered icons.
    pub fn get_icon_count(&mut self) -> i32 {
        let st = self.icon_state_take();
        let n = ICON_COUNT + st.user.len() as i32;
        self.icon_state_put(st);
        n
    }

    /// Icon by index (for pickers and galleries).
    pub fn get_icon_by_index(&mut self, index: i32) -> Icon {
        if index < 0 { return Icon::NONE; }
        if index < ICON_COUNT { return Icon(index); }
        let st = self.icon_state_take();
        let k = index - ICON_COUNT;
        let r = if (k as usize) < st.user.len() { Icon(Icon::USER_FIRST.0 + k) } else { Icon::NONE };
        self.icon_state_put(st);
        r
    }

    /// Registers a drawing. Registering a built-in's name redraws that built-in
    /// everywhere and returns its id; `None` gives it its own drawing back. Any
    /// other name gets a new id from [`Icon::USER_FIRST`].
    pub fn register_icon(&mut self, name: &str, draw: Option<IconDrawFn>) -> Icon {
        if name.is_empty() { return Icon::NONE; }
        let found = self.find_icon(name).0;
        if draw.is_none() && found == Icon::NONE.0 { return Icon::NONE; }
        let mut st = self.icon_state_take();
        st.cache_clear_all();
        let r = if ic_is_builtin(found) {
            st.overrides[found as usize] = draw;
            Icon(found)
        } else if found >= Icon::USER_FIRST.0 && st.user(found).is_some() {
            st.user[(found - Icon::USER_FIRST.0) as usize].f = draw;
            Icon(found)
        } else if st.user.len() >= MAX_USER_ICONS {
            Icon::NONE
        } else {
            let mut end = name.len().min(47);
            while !name.is_char_boundary(end) { end -= 1; }
            st.user.push(UserIcon { name: name[..end].to_string(), f: draw });
            Icon(Icon::USER_FIRST.0 + st.user.len() as i32 - 1)
        };
        self.icon_state_put(st);
        r
    }

    /// Registers an SVG document or bare path data ("M4 4 L20 20 ..." on a 24
    /// grid, stroked 2 wide with round caps and joins like the built-in set).
    pub fn register_icon_svg(&mut self, name: &str, svg_or_path_data: &str) -> Icon {
        if name.is_empty() { return Icon::NONE; }
        let mut svg = Svg::default();
        let ok = if svg_or_path_data.trim_start().starts_with('<') {
            parse_svg(svg_or_path_data, &mut svg)
        } else {
            let style = SvgShape { stroke_current: true, stroke_width: STROKE, cap: VectorCap::Round, join: VectorJoin::Round, ..Default::default() };
            parse_svg_path(svg_or_path_data, &mut svg, &style, Vec4::new(0.0, 0.0, 24.0, 24.0))
        };
        if !ok || svg.empty() { return Icon::NONE; }
        let svg = Rc::new(svg);
        let f: IconDrawFn = Rc::new(move |p: &IconPen<'_, '_>| ic_draw_svg_icon(p, &svg));
        self.register_icon(name, Some(f))
    }

    // -- Widgets --

    fn ic_button_plate(&mut self, w: crate::core::window_state::WinIdx, id: Id, a: Vec2, b: Vec2, hovered: bool, held: bool) {
        let mut target = self.get_style_color_vec4(if held { StyleColor::ButtonActive } else { StyleColor::ButtonHovered });
        let mut rest = target;
        rest.w = 0.0;
        if !hovered && !held { target = rest; }
        let mc = *self.anim().get_motion_config();
        let dur = self.anim().scaled_fade_duration(if held { mc.press } else if hovered { mc.hover_in } else { mc.hover_out }, false);
        let c = self.anim().state_color(id, target, rest, dur);
        if c.w > 0.0 {
            let (alpha, rounding) = (self.style.alpha, self.style.frame_rounding);
            self.win_mut(w).draw_list.add_rect_filled_with(a, b, Color::from_float(c.x, c.y, c.z, c.w * alpha), rounding, DrawFlags::NONE);
        }
    }

    fn ic_press_scale(&mut self, id: Id, held: bool) -> f32 {
        self.anim().state_float(Id(id.0 ^ 0x9E37_79B9), if held { 0.86 } else { 1.0 }, 1.0, 0.09, Easing::CubicOut)
    }

    fn ic_icon_px(&self, size: f32) -> f32 { if size > 0.0 && size.is_finite() { size } else { self.get_font_size() } }

    /// An inline icon (size 0 = the font size; `Color(0)` = text colour).
    ///
    /// Uses `size = 0.0`, `col = Color(0)`; [`icon_with`](Self::icon_with) takes every argument.
    pub fn icon(&mut self, id: Icon) { self.icon_with(id, 0.0, Color(0)) }
    /// [`icon`](Self::icon) with every argument.
    ///
    /// An inline icon (size 0 = the font size; `Color(0)` = text colour).
    pub fn icon_with(&mut self, id: Icon, size: f32, col: Color) {
        let Some(w) = self.current_window_for_items() else { return };
        let s = self.ic_icon_px(size);
        let pos = self.get_cursor_screen_pos();
        self.dummy(Vec2::new(s, s));
        if !self.is_item_visible() { return; }
        self.draw_icon_with(DrawTarget::Window(w), id, Vec2::new(pos.x + s * 0.5, pos.y + s * 0.5), s, col, 0.0);
    }

    /// Icon button (the `VgIcon` overload of C++ `icon_button`). Returns true when clicked.
    pub fn icon_button_ex(&mut self, str_id: &str, id: Icon, size: f32, tooltip: Option<&str>) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let isz = self.ic_icon_px(size);
        let pad = self.style.frame_padding.y;
        let bx = Vec2::new(isz + pad * 2.0, isz + pad * 2.0);
        let a = self.get_cursor_screen_pos();
        let clicked = self.invisible_button(str_id, bx, crate::core::flags::ButtonFlags::NONE);
        let item = self.get_item_id();
        let (hovered, held) = (self.is_item_hovered(), self.is_item_active());
        if self.is_item_visible() {
            let b = Vec2::new(a.x + bx.x, a.y + bx.y);
            self.ic_button_plate(w, item, a, b, hovered, held);
            let p = IconParams { scale: self.ic_press_scale(item, held), ..Default::default() };
            self.draw_icon_ex(DrawTarget::Window(w), id, Vec2::new(a.x + bx.x * 0.5, a.y + bx.y * 0.5), isz, &p);
        }
        if let Some(t) = tooltip.filter(|t| !t.is_empty()) { self.set_item_tooltip(t); }
        clicked
    }

    /// A button with an icon before its label.
    ///
    /// Uses `size = Vec2::ZERO`; [`icon_label_button_with`](Self::icon_label_button_with) takes every argument.
    pub fn icon_label_button(&mut self, id: Icon, label: Option<&str>) -> bool { self.icon_label_button_with(id, label, Vec2::ZERO) }
    /// [`icon_label_button`](Self::icon_label_button) with every argument.
    ///
    /// A button with an icon before its label.
    pub fn icon_label_button_with(&mut self, id: Icon, label: Option<&str>, size: Vec2) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let label_vis = label.map(|l| match l.find("##") { Some(e) => &l[..e], None => l });
        let ts = match label_vis { Some(l) => self.calc_text_size_with(l, false, 0.0), None => Vec2::ZERO };
        let fs = self.get_font_size();
        let (frame_padding, inner, align) = (self.style.frame_padding, self.style.item_inner_spacing.x, self.style.button_text_align.x);
        let gap = if ts.x > 0.0 { inner } else { 0.0 };
        let content = Vec2::new(fs + gap + ts.x, ic_vmax(fs, ts.y));
        let avail = self.get_content_region_avail();
        let mut sz = size;
        if sz.x == 0.0 || sz.x.is_nan() { sz.x = content.x + frame_padding.x * 2.0; } else if sz.x < 0.0 { sz.x = ic_vmax(4.0, avail.x + sz.x); }
        if sz.y == 0.0 || sz.y.is_nan() { sz.y = content.y + frame_padding.y * 2.0; } else if sz.y < 0.0 { sz.y = ic_vmax(4.0, avail.y + sz.y); }
        self.push_id(label.unwrap_or("##icon"));
        let pressed = self.button_with("##icon_label", sz); // the core draws the frame, motion included
        self.pop_id();
        if self.is_item_visible() {
            let (a, b) = (self.get_item_rect_min(), self.get_item_rect_max());
            let x = (a.x + ic_vmax(frame_padding.x, (b.x - a.x - content.x) * align)).floor();
            let cy = (a.y + b.y) * 0.5;
            let col = self.style_color(StyleColor::Text, 1.0);
            self.draw_icon_with(DrawTarget::Window(w), id, Vec2::new(x + fs * 0.5, cy), fs, col, 0.0);
            if ts.x > 0.0 {
                if let Some(l) = label_vis {
                    self.dl_text(DrawTarget::Window(w), Vec2::new(x + fs + gap, (cy - ts.y * 0.5).floor()), col, l.as_bytes(), 0.0);
                }
            }
        }
        pressed
    }

    /// An icon followed by text on the same line.
    pub fn icon_text(&mut self, id: Icon, text: &str) {
        self.icon(id);
        let sp = self.style.item_inner_spacing.x;
        self.same_line_with(0.0, sp);
        self.text(text);
    }

    /// A button whose icon morphs as `state` flips (menu/close, play/pause ...). Returns true when clicked.
    ///
    /// Uses `size = 0.0`; [`icon_toggle_button_with`](Self::icon_toggle_button_with) takes every argument.
    pub fn icon_toggle_button(&mut self, str_id: &str, morph: IconMorph, state: &mut bool) -> bool { self.icon_toggle_button_with(str_id, morph, state, 0.0) }
    /// [`icon_toggle_button`](Self::icon_toggle_button) with every argument.
    ///
    /// A button whose icon morphs as `state` flips (menu/close, play/pause ...). Returns true when clicked.
    pub fn icon_toggle_button_with(&mut self, str_id: &str, morph: IconMorph, state: &mut bool, size: f32) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let isz = self.ic_icon_px(size);
        let pad = self.style.frame_padding.y;
        let bx = Vec2::new(isz + pad * 2.0, isz + pad * 2.0);
        let a = self.get_cursor_screen_pos();
        let clicked = self.invisible_button(str_id, bx, crate::core::flags::ButtonFlags::NONE);
        if clicked { *state = !*state; }
        let item = self.get_item_id();
        let (hovered, held) = (self.is_item_hovered(), self.is_item_active());
        let ap = AnimParams { duration: 0.26, easing: Easing::CubicInOut, ..Default::default() };
        let t = self.anim().anim_float(Id(item.0 ^ 0x2545_F491), if *state { 1.0 } else { 0.0 }, &ap);
        if self.is_item_visible() {
            self.ic_button_plate(w, item, a, Vec2::new(a.x + bx.x, a.y + bx.y), hovered, held);
            let p = IconParams { scale: self.ic_press_scale(item, held), ..Default::default() };
            self.draw_icon_morph_with(DrawTarget::Window(w), morph, t, Vec2::new(a.x + bx.x * 0.5, a.y + bx.y * 0.5), isz, &p);
        }
        clicked
    }

    /// An inline icon with a motion preset. `active` drives Pop / DrawOn / Shake.
    ///
    /// Uses `size = 0.0`, `col = Color(0)`, `active = true`; [`animated_icon_with`](Self::animated_icon_with) takes every argument.
    pub fn animated_icon(&mut self, str_id: &str, id: Icon, motion: IconMotion) { self.animated_icon_with(str_id, id, motion, 0.0, Color(0), true) }
    /// [`animated_icon`](Self::animated_icon) with every argument.
    ///
    /// An inline icon with a motion preset. `active` drives Pop / DrawOn / Shake.
    pub fn animated_icon_with(&mut self, str_id: &str, id: Icon, motion: IconMotion, size: f32, col: Color, active: bool) {
        let Some(w) = self.current_window_for_items() else { return };
        let s = self.ic_icon_px(size);
        let item = self.get_id(str_id);
        let pos = self.get_cursor_screen_pos();
        self.dummy(Vec2::new(s, s));
        // `active` rising is what starts Pop and restarts DrawOn.
        let mut st = self.icon_state_take();
        let was = st.active_edge.entry(item.0).or_insert(false);
        let rising = active && !*was;
        *was = active;
        if st.active_edge.len() > 4096 { st.active_edge.clear(); } // ids that keep changing: start over
        self.icon_state_put(st);
        if !self.is_item_visible() { return; }
        let mut p = IconParams { color: col, ..Default::default() };
        let c = Vec2::new(pos.x + s * 0.5, pos.y + s * 0.5);
        let tau = PI * 2.0;
        match motion {
            IconMotion::Spin => {
                // Not decorative: a spinning refresh says "working", so it keeps turning under reduce_motion.
                p.rotation = self.anim().phase(1.1, 0.0, false) * tau;
            }
            IconMotion::Pulse => p.scale = 1.0 + 0.09 * (self.anim().phase(1.4, 0.0, true) * tau).sin(),
            IconMotion::Shake => {
                if active {
                    // A bell ring: a damped wobble about the top of the icon, then a rest.
                    let tt = self.anim().phase(2.4, 0.0, true) * 2.4;
                    if tt < 0.9 {
                        let ang = 0.30 * (-4.5 * tt).exp() * (tt * tau * 5.5).sin();
                        let pivot = Vec2::new(c.x, c.y - s * 0.38);
                        let (x, y, cs, sn) = (c.x - pivot.x, c.y - pivot.y, ang.cos(), ang.sin());
                        p.rotation = ang;
                        p.offset = Vec2::new(pivot.x + x * cs - y * sn - c.x, pivot.y + x * sn + y * cs - c.y);
                    }
                }
            }
            IconMotion::Pop => {
                let spring = SpringParams { stiffness: 380.0, damping: 13.0, ..Default::default() };
                p.scale = ic_vmax(0.2, self.anim().spring_float(item, 1.0, &spring));
                if rising { self.anim().spring_impulse(item, 7.0); }
            }
            IconMotion::Bounce => {
                let ph = self.anim().phase(1.5, 0.0, true);
                let h = if ph < 0.4 { (ph / 0.4 * PI).sin() } else { 0.0 };
                p.offset = Vec2::new(0.0, -h * s * 0.16);
            }
            IconMotion::DrawOn => {
                if !self.anim().is_motion_reduced() {
                    let clock = self.anim().anim_clock(item, true, 1.0, rising);
                    p.trim = ease(Easing::CubicInOut, (clock / 0.7).clamp(0.0, 1.0));
                    if p.trim < 1.0 {
                        p.trim = ic_vmax(p.trim, 0.001);
                        self.anim().keep_animating();
                    }
                }
            }
            IconMotion::Wiggle => p.rotation = 0.16 * (self.anim().phase(0.9, 0.0, true) * tau).sin(),
            IconMotion::Blink => p.alpha = 0.35 + 0.65 * (0.5 + 0.5 * (self.anim().phase(1.2, 0.0, true) * tau).cos()),
            IconMotion::None => {}
        }
        self.draw_icon_ex(DrawTarget::Window(w), id, c, s, &p);
    }

    // -- Icons in text --

    /// Adds the built-in and registered icons to a font of the context's atlas
    /// (see [`add_icon_font`]). Rebuilds happen on the next frame.
    ///
    /// Uses `size_pixels = 0.0`, `font_index = None`, `style = IconStyle::Outline`; [`add_icon_font_with`](Self::add_icon_font_with) takes every argument.
    pub fn add_icon_font(&mut self) -> i32 { self.add_icon_font_with(0.0, None, IconStyle::Outline) }
    /// [`add_icon_font`](Self::add_icon_font) with every argument.
    ///
    /// Adds the built-in and registered icons to a font of the context's atlas
    /// (see [`add_icon_font`]). Rebuilds happen on the next frame.
    pub fn add_icon_font_with(&mut self, size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32 {
        let st = self.icon_state_take();
        let n = add_icon_font_impl(&mut self.font_atlas, size_pixels, font_index, style, Some(&st));
        self.icon_state_put(st);
        n
    }

    /// Adds the built-in and this context's registered icons to a font of
    /// another atlas: the C++ `add_icon_font(VgFontAtlas*, ...)`, which reads
    /// the current context's icon registry whatever atlas it is given.
    pub fn add_icon_font_to(&mut self, atlas: &mut FontAtlas, size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32 {
        let st = self.icon_state_take();
        let n = add_icon_font_impl(atlas, size_pixels, font_index, style, Some(&st));
        self.icon_state_put(st);
        n
    }

    /// Code point of an icon's glyph (U+E000 + id; 0 when unknown).
    pub fn get_icon_codepoint(&mut self, icon: Icon) -> u32 {
        if ic_is_builtin(icon.0) { return CODEPOINT_BASE + icon.0 as u32; }
        let st = self.icon_state_take();
        let ok = st.user(icon.0).is_some();
        self.icon_state_put(st);
        if ok { CODEPOINT_BASE + icon.0 as u32 } else { 0 }
    }

    /// UTF-8 of an icon's glyph ("" when unknown).
    pub fn get_icon_utf8(&mut self, icon: Icon) -> String {
        let cp = self.get_icon_codepoint(icon);
        if cp == 0 { return String::new(); }
        let v = [(0xE0 | (cp >> 12)) as u8, (0x80 | ((cp >> 6) & 0x3F)) as u8, (0x80 | (cp & 0x3F)) as u8];
        String::from_utf8_lossy(&v).into_owned()
    }

    // -- Cache --

    pub fn set_icon_cache_enabled(&mut self, enabled: bool) {
        let mut st = self.icon_state_take();
        st.cache_on = enabled;
        if !enabled { st.cache_clear_all(); }
        self.icon_state_put(st);
    }

    pub fn clear_icon_cache(&mut self) {
        let mut st = self.icon_state_take();
        st.cache_clear_all();
        self.icon_state_put(st);
    }

    pub fn get_icon_cache_size(&mut self) -> i32 {
        let st = self.icon_state_take();
        let n = st.cache.len() as i32;
        self.icon_state_put(st);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_records_and_draws() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.new_frame();
        for i in 0..ICON_COUNT {
            let before = ctx.foreground_draw_list().vtx_count();
            ctx.draw_icon_with(DrawTarget::Foreground, Icon(i), Vec2::new(50.0, 50.0), 24.0, Color::rgba(255, 255, 255, 255), 0.0);
            assert!(ctx.foreground_draw_list().vtx_count() > before, "icon {} ({}) drew nothing", i, ICON_NAMES[i as usize]);
        }
        assert!(ctx.get_icon_cache_size() > 0);
        // Cached copy draws the same number of vertices.
        let a0 = ctx.foreground_draw_list().vtx_count();
        ctx.draw_icon(DrawTarget::Foreground, Icon::SAVE, Vec2::new(80.0, 80.0), 24.0);
        let a1 = ctx.foreground_draw_list().vtx_count();
        ctx.draw_icon(DrawTarget::Foreground, Icon::SAVE, Vec2::new(120.0, 80.0), 24.0);
        assert_eq!(ctx.foreground_draw_list().vtx_count() - a1, a1 - a0);
        for style in [IconStyle::Duotone, IconStyle::Filled] {
            let p = IconParams { style, trim: 0.5, rotation: 0.3, ..Default::default() };
            ctx.draw_icon_ex(DrawTarget::Foreground, Icon::SHIELD, Vec2::new(60.0, 60.0), 32.0, &p);
        }
        for m in [IconMorph::MenuClose, IconMorph::PlayPause, IconMorph::PlusMinus, IconMorph::PlusClose, IconMorph::ChevronRightDown,
                  IconMorph::ArrowLeftRight, IconMorph::CheckCross, IconMorph::EyeEyeOff, IconMorph::LockUnlock, IconMorph::MicMute]
        {
            ctx.draw_icon_morph(DrawTarget::Foreground, m, 0.4, Vec2::new(60.0, 60.0), 24.0);
        }
        ctx.render();
    }

    #[test]
    fn registry_names_and_font() {
        let mut ctx = Context::new();
        assert_eq!(ctx.find_icon("house-plus"), Icon::HOUSE_PLUS);
        assert_eq!(ctx.find_icon("VgIcon::Save"), Icon::SAVE);
        assert_eq!(ctx.get_icon_name(Icon::TREND_UP), "TrendUp");
        let id = ctx.register_icon_svg("my_star", "M12 2 L15 9 L22 9 L16 14 L18 21 L12 17 L6 21 L8 14 L2 9 L9 9 Z");
        assert_eq!(id, Icon::USER_FIRST);
        assert_eq!(ctx.find_icon("MyStar"), id);
        assert_eq!(ctx.get_icon_count(), ICON_COUNT + 1);
        assert_eq!(ctx.get_icon_utf8(Icon(0)), "\u{E000}");
        assert_eq!(icon_utf8::SAVE, ctx.get_icon_utf8(Icon::SAVE));
        let n = ctx.add_icon_font_with(16.0, None, IconStyle::Outline);
        assert_eq!(n, ICON_COUNT + 1);
        let mut atlas = FontAtlas::new();
        atlas.add_default_font(13.0);
        assert_eq!(add_icon_font(&mut atlas, 0.0, None, IconStyle::Filled), ICON_COUNT);
        assert!(atlas.build().is_ok());
    }

    #[test]
    fn hand_made_pen_draws_immediately() {
        let mut dl = DrawList::new();
        dl.reset_for_new_frame();
        with_icon_pen(&mut dl, Vec2::ZERO, 1.0, Stroke::new(Color::rgba(255, 0, 0, 255), 2.0), |p| {
            p.figure(12.0, 12.0, 1.0);
            p.star(12.0, 12.0, 6.0, true);
            p.begin();
            p.to(2.0, 2.0);
            p.curve_to(4.0, 2.0, 6.0, 6.0, 8.0, 8.0);
            p.end(false, 0.0);
        });
        assert!(dl.vtx_count() > 0);
    }
}

impl Icon {
    pub const PEOPLE: Icon = Icon(0);
    pub const FRIENDS: Icon = Icon(1);
    pub const BACKPACK: Icon = Icon(2);
    pub const CART: Icon = Icon(3);
    pub const SHIELD: Icon = Icon(4);
    pub const HOUSE_PLUS: Icon = Icon(5);
    pub const DOOR_IN: Icon = Icon(6);
    pub const CROSSHAIR: Icon = Icon(7);
    pub const PERSON: Icon = Icon(8);
    pub const TROPHY: Icon = Icon(9);
    pub const GEAR: Icon = Icon(10);
    pub const DOOR_OUT: Icon = Icon(11);
    pub const NEWSPAPER: Icon = Icon(12);
    pub const ENVELOPE: Icon = Icon(13);
    pub const POWER: Icon = Icon(14);
    pub const QUESTION: Icon = Icon(15);
    pub const PERSON_PLUS: Icon = Icon(16);
    pub const CALENDAR: Icon = Icon(17);
    pub const SKULL: Icon = Icon(18);
    pub const HEADSHOT: Icon = Icon(19);
    pub const KNIFE_KILL: Icon = Icon(20);
    pub const GRENADE_KILL: Icon = Icon(21);
    pub const EXPLOSION: Icon = Icon(22);
    pub const FIRE: Icon = Icon(23);
    pub const WALLBANG: Icon = Icon(24);
    pub const LONG_SHOT: Icon = Icon(25);
    pub const NO_SCOPE: Icon = Icon(26);
    pub const BACKSTAB: Icon = Icon(27);
    pub const ASSIST: Icon = Icon(28);
    pub const REVENGE: Icon = Icon(29);
    pub const FIRST_BLOOD: Icon = Icon(30);
    pub const DOUBLE_KILL: Icon = Icon(31);
    pub const STREAK: Icon = Icon(32);
    pub const DAMAGE: Icon = Icon(33);
    pub const HIT_MARKER: Icon = Icon(34);
    pub const ARMOUR: Icon = Icon(35);
    pub const HEALTH: Icon = Icon(36);
    pub const AMMO: Icon = Icon(37);
    pub const RIFLE: Icon = Icon(38);
    pub const SMG: Icon = Icon(39);
    pub const SNIPER: Icon = Icon(40);
    pub const SHOTGUN: Icon = Icon(41);
    pub const MACHINE_GUN: Icon = Icon(42);
    pub const PISTOL: Icon = Icon(43);
    pub const KNIFE: Icon = Icon(44);
    pub const GRENADE_ITEM: Icon = Icon(45);
    pub const C4: Icon = Icon(46);
    pub const ROCKET: Icon = Icon(47);
    pub const HELMET: Icon = Icon(48);
    pub const VEST: Icon = Icon(49);
    pub const BOOTS: Icon = Icon(50);
    pub const GLOVES: Icon = Icon(51);
    pub const MASK: Icon = Icon(52);
    pub const MAGAZINE: Icon = Icon(53);
    pub const SCOPE: Icon = Icon(54);
    pub const SUPPRESSOR: Icon = Icon(55);
    pub const LASER: Icon = Icon(56);
    pub const GRIP: Icon = Icon(57);
    pub const KILLS: Icon = Icon(58);
    pub const DEATHS: Icon = Icon(59);
    pub const RATIO: Icon = Icon(60);
    pub const ACCURACY: Icon = Icon(61);
    pub const SCORE: Icon = Icon(62);
    pub const MEDAL: Icon = Icon(63);
    pub const STAR: Icon = Icon(64);
    pub const STAR_OUTLINE: Icon = Icon(65);
    pub const CROWN: Icon = Icon(66);
    pub const CHEVRON: Icon = Icon(67);
    pub const LEVEL: Icon = Icon(68);
    pub const GRAPH: Icon = Icon(69);
    pub const TREND_UP: Icon = Icon(70);
    pub const TREND_DOWN: Icon = Icon(71);
    pub const COIN: Icon = Icon(72);
    pub const CASH: Icon = Icon(73);
    pub const GEM: Icon = Icon(74);
    pub const PRICE_TAG: Icon = Icon(75);
    pub const LOCK: Icon = Icon(76);
    pub const UNLOCK: Icon = Icon(77);
    pub const CRATE: Icon = Icon(78);
    pub const GIFT: Icon = Icon(79);
    pub const KEY: Icon = Icon(80);
    pub const PERCENT: Icon = Icon(81);
    pub const RESTOCK: Icon = Icon(82);
    pub const TIMER: Icon = Icon(83);
    pub const TRASH: Icon = Icon(84);
    pub const BUNDLE: Icon = Icon(85);
    pub const CHAT: Icon = Icon(86);
    pub const TEAM_CHAT: Icon = Icon(87);
    pub const MIC: Icon = Icon(88);
    pub const MIC_MUTE: Icon = Icon(89);
    pub const SPEAKER: Icon = Icon(90);
    pub const SPEAKER_MUTE: Icon = Icon(91);
    pub const ADD_FRIEND: Icon = Icon(92);
    pub const REMOVE_FRIEND: Icon = Icon(93);
    pub const BLOCK: Icon = Icon(94);
    pub const REPORT: Icon = Icon(95);
    pub const ONLINE: Icon = Icon(96);
    pub const OFFLINE: Icon = Icon(97);
    pub const MAP: Icon = Icon(98);
    pub const MODE_TDM: Icon = Icon(99);
    pub const MODE_FFA: Icon = Icon(100);
    pub const MODE_BOMB: Icon = Icon(101);
    pub const FLAG: Icon = Icon(102);
    pub const PLAYERS: Icon = Icon(103);
    pub const PRIVATE: Icon = Icon(104);
    pub const HOST: Icon = Icon(105);
    pub const READY: Icon = Icon(106);
    pub const SPECTATE: Icon = Icon(107);
    pub const BOMB: Icon = Icon(108);
    pub const DEFUSE: Icon = Icon(109);
    pub const ROUND: Icon = Icon(110);
    pub const CLOCK: Icon = Icon(111);
    pub const CHECK: Icon = Icon(112);
    pub const CROSS: Icon = Icon(113);
    pub const PLUS: Icon = Icon(114);
    pub const MINUS: Icon = Icon(115);
    pub const CHEVRON_LEFT: Icon = Icon(116);
    pub const CHEVRON_RIGHT: Icon = Icon(117);
    pub const CHEVRON_UP: Icon = Icon(118);
    pub const CHEVRON_DOWN: Icon = Icon(119);
    pub const ARROW_LEFT: Icon = Icon(120);
    pub const ARROW_RIGHT: Icon = Icon(121);
    pub const CLOSE: Icon = Icon(122);
    pub const MENU: Icon = Icon(123);
    pub const MORE: Icon = Icon(124);
    pub const INFO: Icon = Icon(125);
    pub const WARNING: Icon = Icon(126);
    pub const REFRESH: Icon = Icon(127);
    pub const SEARCH: Icon = Icon(128);
    pub const FILTER: Icon = Icon(129);
    pub const SORT: Icon = Icon(130);
    pub const EYE: Icon = Icon(131);
    pub const EYE_OFF: Icon = Icon(132);
    pub const VOLUME: Icon = Icon(133);
    pub const BRIGHTNESS: Icon = Icon(134);
    pub const FULLSCREEN: Icon = Icon(135);
    pub const KEYBOARD: Icon = Icon(136);
    pub const MOUSE: Icon = Icon(137);
    pub const MONITOR: Icon = Icon(138);
    pub const PING: Icon = Icon(139);
    pub const SAVE: Icon = Icon(140);
    pub const FOLDER: Icon = Icon(141);
    pub const EDIT: Icon = Icon(142);
    pub const COPY: Icon = Icon(143);
    pub const PLAY: Icon = Icon(144);
    pub const PAUSE: Icon = Icon(145);
    pub const STOP: Icon = Icon(146);
    pub const SKIP_BACK: Icon = Icon(147);
    pub const SKIP_FORWARD: Icon = Icon(148);
    pub const RECORD: Icon = Icon(149);
    pub const REPEAT: Icon = Icon(150);
    pub const SHUFFLE: Icon = Icon(151);
    pub const UNDO: Icon = Icon(152);
    pub const REDO: Icon = Icon(153);
    pub const CUT: Icon = Icon(154);
    pub const CLIPBOARD: Icon = Icon(155);
    pub const PASTE: Icon = Icon(156);
    pub const LINK: Icon = Icon(157);
    pub const UNLINK: Icon = Icon(158);
    pub const ZOOM_IN: Icon = Icon(159);
    pub const ZOOM_OUT: Icon = Icon(160);
    pub const MOVE: Icon = Icon(161);
    pub const ROTATE: Icon = Icon(162);
    pub const CROP: Icon = Icon(163);
    pub const SCALE: Icon = Icon(164);
    pub const POINTER: Icon = Icon(165);
    pub const RULER: Icon = Icon(166);
    pub const MAGNET: Icon = Icon(167);
    pub const FILE: Icon = Icon(168);
    pub const FILE_TEXT: Icon = Icon(169);
    pub const FILE_PLUS: Icon = Icon(170);
    pub const FOLDER_OPEN: Icon = Icon(171);
    pub const IMAGE: Icon = Icon(172);
    pub const DOWNLOAD: Icon = Icon(173);
    pub const UPLOAD: Icon = Icon(174);
    pub const ARCHIVE: Icon = Icon(175);
    pub const CODE: Icon = Icon(176);
    pub const TERMINAL: Icon = Icon(177);
    pub const DATABASE: Icon = Icon(178);
    pub const SERVER: Icon = Icon(179);
    pub const PACKAGE: Icon = Icon(180);
    pub const RECENT: Icon = Icon(181);
    pub const TABLE: Icon = Icon(182);
    pub const TAG: Icon = Icon(183);
    pub const HASH: Icon = Icon(184);
    pub const TREE: Icon = Icon(185);
    pub const CHART: Icon = Icon(186);
    pub const HOME: Icon = Icon(187);
    pub const ARROW_UP: Icon = Icon(188);
    pub const ARROW_DOWN: Icon = Icon(189);
    pub const EXTERNAL_LINK: Icon = Icon(190);
    pub const SIDEBAR: Icon = Icon(191);
    pub const PANEL: Icon = Icon(192);
    pub const COLUMNS: Icon = Icon(193);
    pub const GRID: Icon = Icon(194);
    pub const LIST: Icon = Icon(195);
    pub const LAYERS: Icon = Icon(196);
    pub const MAXIMIZE: Icon = Icon(197);
    pub const RESTORE: Icon = Icon(198);
    pub const MINIMIZE: Icon = Icon(199);
    pub const MORE_VERTICAL: Icon = Icon(200);
    pub const DRAG_HANDLE: Icon = Icon(201);
    pub const HISTORY: Icon = Icon(202);
    pub const FRAME: Icon = Icon(203);
    pub const FRAME_ALL: Icon = Icon(204);
    pub const FOCUS: Icon = Icon(205);
    pub const BELL: Icon = Icon(206);
    pub const BELL_OFF: Icon = Icon(207);
    pub const CHECK_CIRCLE: Icon = Icon(208);
    pub const X_CIRCLE: Icon = Icon(209);
    pub const ALERT_CIRCLE: Icon = Icon(210);
    pub const HELP: Icon = Icon(211);
    pub const LOADER: Icon = Icon(212);
    pub const PIN: Icon = Icon(213);
    pub const BOOKMARK: Icon = Icon(214);
    pub const HEART: Icon = Icon(215);
    pub const SHARE: Icon = Icon(216);
    pub const SEND: Icon = Icon(217);
    pub const INBOX: Icon = Icon(218);
    pub const SPARKLE: Icon = Icon(219);
    pub const GLOBE: Icon = Icon(220);
    pub const CUBE: Icon = Icon(221);
    pub const WIRE: Icon = Icon(222);
    pub const ROAD: Icon = Icon(223);
    pub const STREET: Icon = Icon(224);
    pub const ROUTE: Icon = Icon(225);
    pub const ZONE: Icon = Icon(226);
    pub const MARKER: Icon = Icon(227);
    pub const BOUNDARY: Icon = Icon(228);
    pub const CHUNK: Icon = Icon(229);
    pub const STREAM: Icon = Icon(230);
    pub const TEXTURE: Icon = Icon(231);
    pub const TRAFFIC: Icon = Icon(232);
    pub const GAUGE: Icon = Icon(233);
    pub const SUN: Icon = Icon(234);
    pub const MOON: Icon = Icon(235);
    pub const CLOUD: Icon = Icon(236);
    pub const MAP_PIN: Icon = Icon(237);
    pub const COMPASS: Icon = Icon(238);
    pub const PALETTE: Icon = Icon(239);
    pub const BRUSH: Icon = Icon(240);
    pub const CAMERA: Icon = Icon(241);
    pub const BULB: Icon = Icon(242);
    pub const BUG: Icon = Icon(243);
    pub const WRENCH: Icon = Icon(244);
    pub const WIFI: Icon = Icon(245);
    pub const BATTERY: Icon = Icon(246);
    pub const CPU: Icon = Icon(247);
    pub const PLUG: Icon = Icon(248);
    pub const MUSIC: Icon = Icon(249);
    pub const VIDEO: Icon = Icon(250);
    pub const HEADPHONES: Icon = Icon(251);
    pub const GAMEPAD: Icon = Icon(252);
    pub const BOOK: Icon = Icon(253);
    pub const SLIDERS: Icon = Icon(254);
    pub const FLASK: Icon = Icon(255);
}

/// Number of built-in icons (`VgIcon::Count`).
pub const ICON_COUNT: i32 = 256;

/// Names of the built-in icons, in id order.
pub(crate) const ICON_NAMES: [&str; 256] = [
    "People", "Friends", "Backpack", "Cart", "Shield", "HousePlus", "DoorIn", "Crosshair", "Person", "Trophy", "Gear",
    "DoorOut", "Newspaper", "Envelope", "Power", "Question", "PersonPlus", "Calendar", "Skull", "Headshot", "KnifeKill",
    "GrenadeKill", "Explosion", "Fire", "Wallbang", "LongShot", "NoScope", "Backstab", "Assist", "Revenge",
    "FirstBlood", "DoubleKill", "Streak", "Damage", "HitMarker", "Armour", "Health", "Ammo", "Rifle", "Smg", "Sniper",
    "Shotgun", "MachineGun", "Pistol", "Knife", "GrenadeItem", "C4", "Rocket", "Helmet", "Vest", "Boots", "Gloves",
    "Mask", "Magazine", "Scope", "Suppressor", "Laser", "Grip", "Kills", "Deaths", "Ratio", "Accuracy", "Score",
    "Medal", "Star", "StarOutline", "Crown", "Chevron", "Level", "Graph", "TrendUp", "TrendDown", "Coin", "Cash", "Gem",
    "PriceTag", "Lock", "Unlock", "Crate", "Gift", "Key", "Percent", "Restock", "Timer", "Trash", "Bundle", "Chat",
    "TeamChat", "Mic", "MicMute", "Speaker", "SpeakerMute", "AddFriend", "RemoveFriend", "Block", "Report", "Online",
    "Offline", "Map", "ModeTdm", "ModeFfa", "ModeBomb", "Flag", "Players", "Private", "Host", "Ready", "Spectate",
    "Bomb", "Defuse", "Round", "Clock", "Check", "Cross", "Plus", "Minus", "ChevronLeft", "ChevronRight", "ChevronUp",
    "ChevronDown", "ArrowLeft", "ArrowRight", "Close", "Menu", "More", "Info", "Warning", "Refresh", "Search", "Filter",
    "Sort", "Eye", "EyeOff", "Volume", "Brightness", "Fullscreen", "Keyboard", "Mouse", "Monitor", "Ping", "Save",
    "Folder", "Edit", "Copy", "Play", "Pause", "Stop", "SkipBack", "SkipForward", "Record", "Repeat", "Shuffle", "Undo",
    "Redo", "Cut", "Clipboard", "Paste", "Link", "Unlink", "ZoomIn", "ZoomOut", "Move", "Rotate", "Crop", "Scale",
    "Pointer", "Ruler", "Magnet", "File", "FileText", "FilePlus", "FolderOpen", "Image", "Download", "Upload",
    "Archive", "Code", "Terminal", "Database", "Server", "Package", "Recent", "Table", "Tag", "Hash", "Tree", "Chart",
    "Home", "ArrowUp", "ArrowDown", "ExternalLink", "Sidebar", "Panel", "Columns", "Grid", "List", "Layers", "Maximize",
    "Restore", "Minimize", "MoreVertical", "DragHandle", "History", "Frame", "FrameAll", "Focus", "Bell", "BellOff",
    "CheckCircle", "XCircle", "AlertCircle", "Help", "Loader", "Pin", "Bookmark", "Heart", "Share", "Send", "Inbox",
    "Sparkle", "Globe", "Cube", "Wire", "Road", "Street", "Route", "Zone", "Marker", "Boundary", "Chunk", "Stream",
    "Texture", "Traffic", "Gauge", "Sun", "Moon", "Cloud", "MapPin", "Compass", "Palette", "Brush", "Camera", "Bulb",
    "Bug", "Wrench", "Wifi", "Battery", "Cpu", "Plug", "Music", "Video", "Headphones", "Gamepad", "Book", "Sliders",
    "Flask",
];

/// UTF-8 of each built-in icon's glyph (U+E000 + id) for labels once
/// [`add_icon_font`] has put the set into a font (`vg_icons_utf8.h`):
/// `ctx.button(&format!("{} Save", icon_utf8::SAVE))`.
pub mod icon_utf8 {
    /// First private-use code point of the set.
    pub const CODEPOINT_MIN: u32 = 0xE000;
    /// Last built-in icon.
    pub const CODEPOINT_MAX: u32 = 0xE0FF;
    pub const PEOPLE: &str = "\u{E000}";
    pub const FRIENDS: &str = "\u{E001}";
    pub const BACKPACK: &str = "\u{E002}";
    pub const CART: &str = "\u{E003}";
    pub const SHIELD: &str = "\u{E004}";
    pub const HOUSE_PLUS: &str = "\u{E005}";
    pub const DOOR_IN: &str = "\u{E006}";
    pub const CROSSHAIR: &str = "\u{E007}";
    pub const PERSON: &str = "\u{E008}";
    pub const TROPHY: &str = "\u{E009}";
    pub const GEAR: &str = "\u{E00A}";
    pub const DOOR_OUT: &str = "\u{E00B}";
    pub const NEWSPAPER: &str = "\u{E00C}";
    pub const ENVELOPE: &str = "\u{E00D}";
    pub const POWER: &str = "\u{E00E}";
    pub const QUESTION: &str = "\u{E00F}";
    pub const PERSON_PLUS: &str = "\u{E010}";
    pub const CALENDAR: &str = "\u{E011}";
    pub const SKULL: &str = "\u{E012}";
    pub const HEADSHOT: &str = "\u{E013}";
    pub const KNIFE_KILL: &str = "\u{E014}";
    pub const GRENADE_KILL: &str = "\u{E015}";
    pub const EXPLOSION: &str = "\u{E016}";
    pub const FIRE: &str = "\u{E017}";
    pub const WALLBANG: &str = "\u{E018}";
    pub const LONG_SHOT: &str = "\u{E019}";
    pub const NO_SCOPE: &str = "\u{E01A}";
    pub const BACKSTAB: &str = "\u{E01B}";
    pub const ASSIST: &str = "\u{E01C}";
    pub const REVENGE: &str = "\u{E01D}";
    pub const FIRST_BLOOD: &str = "\u{E01E}";
    pub const DOUBLE_KILL: &str = "\u{E01F}";
    pub const STREAK: &str = "\u{E020}";
    pub const DAMAGE: &str = "\u{E021}";
    pub const HIT_MARKER: &str = "\u{E022}";
    pub const ARMOUR: &str = "\u{E023}";
    pub const HEALTH: &str = "\u{E024}";
    pub const AMMO: &str = "\u{E025}";
    pub const RIFLE: &str = "\u{E026}";
    pub const SMG: &str = "\u{E027}";
    pub const SNIPER: &str = "\u{E028}";
    pub const SHOTGUN: &str = "\u{E029}";
    pub const MACHINE_GUN: &str = "\u{E02A}";
    pub const PISTOL: &str = "\u{E02B}";
    pub const KNIFE: &str = "\u{E02C}";
    pub const GRENADE_ITEM: &str = "\u{E02D}";
    pub const C4: &str = "\u{E02E}";
    pub const ROCKET: &str = "\u{E02F}";
    pub const HELMET: &str = "\u{E030}";
    pub const VEST: &str = "\u{E031}";
    pub const BOOTS: &str = "\u{E032}";
    pub const GLOVES: &str = "\u{E033}";
    pub const MASK: &str = "\u{E034}";
    pub const MAGAZINE: &str = "\u{E035}";
    pub const SCOPE: &str = "\u{E036}";
    pub const SUPPRESSOR: &str = "\u{E037}";
    pub const LASER: &str = "\u{E038}";
    pub const GRIP: &str = "\u{E039}";
    pub const KILLS: &str = "\u{E03A}";
    pub const DEATHS: &str = "\u{E03B}";
    pub const RATIO: &str = "\u{E03C}";
    pub const ACCURACY: &str = "\u{E03D}";
    pub const SCORE: &str = "\u{E03E}";
    pub const MEDAL: &str = "\u{E03F}";
    pub const STAR: &str = "\u{E040}";
    pub const STAR_OUTLINE: &str = "\u{E041}";
    pub const CROWN: &str = "\u{E042}";
    pub const CHEVRON: &str = "\u{E043}";
    pub const LEVEL: &str = "\u{E044}";
    pub const GRAPH: &str = "\u{E045}";
    pub const TREND_UP: &str = "\u{E046}";
    pub const TREND_DOWN: &str = "\u{E047}";
    pub const COIN: &str = "\u{E048}";
    pub const CASH: &str = "\u{E049}";
    pub const GEM: &str = "\u{E04A}";
    pub const PRICE_TAG: &str = "\u{E04B}";
    pub const LOCK: &str = "\u{E04C}";
    pub const UNLOCK: &str = "\u{E04D}";
    pub const CRATE: &str = "\u{E04E}";
    pub const GIFT: &str = "\u{E04F}";
    pub const KEY: &str = "\u{E050}";
    pub const PERCENT: &str = "\u{E051}";
    pub const RESTOCK: &str = "\u{E052}";
    pub const TIMER: &str = "\u{E053}";
    pub const TRASH: &str = "\u{E054}";
    pub const BUNDLE: &str = "\u{E055}";
    pub const CHAT: &str = "\u{E056}";
    pub const TEAM_CHAT: &str = "\u{E057}";
    pub const MIC: &str = "\u{E058}";
    pub const MIC_MUTE: &str = "\u{E059}";
    pub const SPEAKER: &str = "\u{E05A}";
    pub const SPEAKER_MUTE: &str = "\u{E05B}";
    pub const ADD_FRIEND: &str = "\u{E05C}";
    pub const REMOVE_FRIEND: &str = "\u{E05D}";
    pub const BLOCK: &str = "\u{E05E}";
    pub const REPORT: &str = "\u{E05F}";
    pub const ONLINE: &str = "\u{E060}";
    pub const OFFLINE: &str = "\u{E061}";
    pub const MAP: &str = "\u{E062}";
    pub const MODE_TDM: &str = "\u{E063}";
    pub const MODE_FFA: &str = "\u{E064}";
    pub const MODE_BOMB: &str = "\u{E065}";
    pub const FLAG: &str = "\u{E066}";
    pub const PLAYERS: &str = "\u{E067}";
    pub const PRIVATE: &str = "\u{E068}";
    pub const HOST: &str = "\u{E069}";
    pub const READY: &str = "\u{E06A}";
    pub const SPECTATE: &str = "\u{E06B}";
    pub const BOMB: &str = "\u{E06C}";
    pub const DEFUSE: &str = "\u{E06D}";
    pub const ROUND: &str = "\u{E06E}";
    pub const CLOCK: &str = "\u{E06F}";
    pub const CHECK: &str = "\u{E070}";
    pub const CROSS: &str = "\u{E071}";
    pub const PLUS: &str = "\u{E072}";
    pub const MINUS: &str = "\u{E073}";
    pub const CHEVRON_LEFT: &str = "\u{E074}";
    pub const CHEVRON_RIGHT: &str = "\u{E075}";
    pub const CHEVRON_UP: &str = "\u{E076}";
    pub const CHEVRON_DOWN: &str = "\u{E077}";
    pub const ARROW_LEFT: &str = "\u{E078}";
    pub const ARROW_RIGHT: &str = "\u{E079}";
    pub const CLOSE: &str = "\u{E07A}";
    pub const MENU: &str = "\u{E07B}";
    pub const MORE: &str = "\u{E07C}";
    pub const INFO: &str = "\u{E07D}";
    pub const WARNING: &str = "\u{E07E}";
    pub const REFRESH: &str = "\u{E07F}";
    pub const SEARCH: &str = "\u{E080}";
    pub const FILTER: &str = "\u{E081}";
    pub const SORT: &str = "\u{E082}";
    pub const EYE: &str = "\u{E083}";
    pub const EYE_OFF: &str = "\u{E084}";
    pub const VOLUME: &str = "\u{E085}";
    pub const BRIGHTNESS: &str = "\u{E086}";
    pub const FULLSCREEN: &str = "\u{E087}";
    pub const KEYBOARD: &str = "\u{E088}";
    pub const MOUSE: &str = "\u{E089}";
    pub const MONITOR: &str = "\u{E08A}";
    pub const PING: &str = "\u{E08B}";
    pub const SAVE: &str = "\u{E08C}";
    pub const FOLDER: &str = "\u{E08D}";
    pub const EDIT: &str = "\u{E08E}";
    pub const COPY: &str = "\u{E08F}";
    pub const PLAY: &str = "\u{E090}";
    pub const PAUSE: &str = "\u{E091}";
    pub const STOP: &str = "\u{E092}";
    pub const SKIP_BACK: &str = "\u{E093}";
    pub const SKIP_FORWARD: &str = "\u{E094}";
    pub const RECORD: &str = "\u{E095}";
    pub const REPEAT: &str = "\u{E096}";
    pub const SHUFFLE: &str = "\u{E097}";
    pub const UNDO: &str = "\u{E098}";
    pub const REDO: &str = "\u{E099}";
    pub const CUT: &str = "\u{E09A}";
    pub const CLIPBOARD: &str = "\u{E09B}";
    pub const PASTE: &str = "\u{E09C}";
    pub const LINK: &str = "\u{E09D}";
    pub const UNLINK: &str = "\u{E09E}";
    pub const ZOOM_IN: &str = "\u{E09F}";
    pub const ZOOM_OUT: &str = "\u{E0A0}";
    pub const MOVE: &str = "\u{E0A1}";
    pub const ROTATE: &str = "\u{E0A2}";
    pub const CROP: &str = "\u{E0A3}";
    pub const SCALE: &str = "\u{E0A4}";
    pub const POINTER: &str = "\u{E0A5}";
    pub const RULER: &str = "\u{E0A6}";
    pub const MAGNET: &str = "\u{E0A7}";
    pub const FILE: &str = "\u{E0A8}";
    pub const FILE_TEXT: &str = "\u{E0A9}";
    pub const FILE_PLUS: &str = "\u{E0AA}";
    pub const FOLDER_OPEN: &str = "\u{E0AB}";
    pub const IMAGE: &str = "\u{E0AC}";
    pub const DOWNLOAD: &str = "\u{E0AD}";
    pub const UPLOAD: &str = "\u{E0AE}";
    pub const ARCHIVE: &str = "\u{E0AF}";
    pub const CODE: &str = "\u{E0B0}";
    pub const TERMINAL: &str = "\u{E0B1}";
    pub const DATABASE: &str = "\u{E0B2}";
    pub const SERVER: &str = "\u{E0B3}";
    pub const PACKAGE: &str = "\u{E0B4}";
    pub const RECENT: &str = "\u{E0B5}";
    pub const TABLE: &str = "\u{E0B6}";
    pub const TAG: &str = "\u{E0B7}";
    pub const HASH: &str = "\u{E0B8}";
    pub const TREE: &str = "\u{E0B9}";
    pub const CHART: &str = "\u{E0BA}";
    pub const HOME: &str = "\u{E0BB}";
    pub const ARROW_UP: &str = "\u{E0BC}";
    pub const ARROW_DOWN: &str = "\u{E0BD}";
    pub const EXTERNAL_LINK: &str = "\u{E0BE}";
    pub const SIDEBAR: &str = "\u{E0BF}";
    pub const PANEL: &str = "\u{E0C0}";
    pub const COLUMNS: &str = "\u{E0C1}";
    pub const GRID: &str = "\u{E0C2}";
    pub const LIST: &str = "\u{E0C3}";
    pub const LAYERS: &str = "\u{E0C4}";
    pub const MAXIMIZE: &str = "\u{E0C5}";
    pub const RESTORE: &str = "\u{E0C6}";
    pub const MINIMIZE: &str = "\u{E0C7}";
    pub const MORE_VERTICAL: &str = "\u{E0C8}";
    pub const DRAG_HANDLE: &str = "\u{E0C9}";
    pub const HISTORY: &str = "\u{E0CA}";
    pub const FRAME: &str = "\u{E0CB}";
    pub const FRAME_ALL: &str = "\u{E0CC}";
    pub const FOCUS: &str = "\u{E0CD}";
    pub const BELL: &str = "\u{E0CE}";
    pub const BELL_OFF: &str = "\u{E0CF}";
    pub const CHECK_CIRCLE: &str = "\u{E0D0}";
    pub const X_CIRCLE: &str = "\u{E0D1}";
    pub const ALERT_CIRCLE: &str = "\u{E0D2}";
    pub const HELP: &str = "\u{E0D3}";
    pub const LOADER: &str = "\u{E0D4}";
    pub const PIN: &str = "\u{E0D5}";
    pub const BOOKMARK: &str = "\u{E0D6}";
    pub const HEART: &str = "\u{E0D7}";
    pub const SHARE: &str = "\u{E0D8}";
    pub const SEND: &str = "\u{E0D9}";
    pub const INBOX: &str = "\u{E0DA}";
    pub const SPARKLE: &str = "\u{E0DB}";
    pub const GLOBE: &str = "\u{E0DC}";
    pub const CUBE: &str = "\u{E0DD}";
    pub const WIRE: &str = "\u{E0DE}";
    pub const ROAD: &str = "\u{E0DF}";
    pub const STREET: &str = "\u{E0E0}";
    pub const ROUTE: &str = "\u{E0E1}";
    pub const ZONE: &str = "\u{E0E2}";
    pub const MARKER: &str = "\u{E0E3}";
    pub const BOUNDARY: &str = "\u{E0E4}";
    pub const CHUNK: &str = "\u{E0E5}";
    pub const STREAM: &str = "\u{E0E6}";
    pub const TEXTURE: &str = "\u{E0E7}";
    pub const TRAFFIC: &str = "\u{E0E8}";
    pub const GAUGE: &str = "\u{E0E9}";
    pub const SUN: &str = "\u{E0EA}";
    pub const MOON: &str = "\u{E0EB}";
    pub const CLOUD: &str = "\u{E0EC}";
    pub const MAP_PIN: &str = "\u{E0ED}";
    pub const COMPASS: &str = "\u{E0EE}";
    pub const PALETTE: &str = "\u{E0EF}";
    pub const BRUSH: &str = "\u{E0F0}";
    pub const CAMERA: &str = "\u{E0F1}";
    pub const BULB: &str = "\u{E0F2}";
    pub const BUG: &str = "\u{E0F3}";
    pub const WRENCH: &str = "\u{E0F4}";
    pub const WIFI: &str = "\u{E0F5}";
    pub const BATTERY: &str = "\u{E0F6}";
    pub const CPU: &str = "\u{E0F7}";
    pub const PLUG: &str = "\u{E0F8}";
    pub const MUSIC: &str = "\u{E0F9}";
    pub const VIDEO: &str = "\u{E0FA}";
    pub const HEADPHONES: &str = "\u{E0FB}";
    pub const GAMEPAD: &str = "\u{E0FC}";
    pub const BOOK: &str = "\u{E0FD}";
    pub const SLIDERS: &str = "\u{E0FE}";
    pub const FLASK: &str = "\u{E0FF}";
}
