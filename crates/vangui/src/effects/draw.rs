//! Draw-list effects (port of `src/effects/vg_draw_effects.vg`, the 1:1 port
//! of 1.x vangui_effects): opacity groups, transforms, Gaussian-profile
//! shadows, linear / radial / conic gradients, anti-aliased clip shapes, a
//! screen-space shimmer and the backdrop-blur entry point with its
//! custom-renderer hook.
//!
//! The pure drawing functions take the draw list and the effects quality
//! explicitly; the `Context` methods resolve a [`DrawTarget`] (the C++
//! `VgDrawList* = nullptr` → current window) and use the context's quality.

use crate::anim::motion::Quality;
use crate::core::context::{Context, DrawTarget};
use crate::core::types::{Color, DrawIdx, DrawVert, Vec2};
use crate::draw::draw_list::{BlurRequest, DrawCmd, DrawFlags, DrawList};

const K_PI: f32 = std::f32::consts::PI;
const K_AMASK: u32 = 0xFF00_0000;

// ---------------------------------------------------------------------------
// Vector helpers (vg_vec_math.h)
// ---------------------------------------------------------------------------
pub(crate) mod vmath {
    use crate::core::types::Vec2;
    #[inline] pub fn vadd(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x + b.x, a.y + b.y) }
    #[inline] pub fn vsub(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x - b.x, a.y - b.y) }
    #[inline] pub fn vmul(a: Vec2, s: f32) -> Vec2 { Vec2::new(a.x * s, a.y * s) }
    #[inline] pub fn vdot(a: Vec2, b: Vec2) -> f32 { a.x * b.x + a.y * b.y }
    #[inline] pub fn vcross(a: Vec2, b: Vec2) -> f32 { a.x * b.y - a.y * b.x }
    #[inline] pub fn vlen(a: Vec2) -> f32 { (a.x * a.x + a.y * a.y).sqrt() }
    #[inline] pub fn vlerp(a: Vec2, b: Vec2, t: f32) -> Vec2 { Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t) }
    #[inline]
    pub fn vnorm(a: Vec2) -> Vec2 {
        let l = vlen(a);
        if l > 1e-6 { Vec2::new(a.x / l, a.y / l) } else { Vec2::new(0.0, 0.0) }
    }
}
use vmath::*;

unsafe extern "C" {
    /// C99 `erfcf` from the platform C runtime (the function C++ `std::erfc(float)` calls).
    fn erfcf(x: f32) -> f32;
}

#[inline]
fn c_erfc(x: f32) -> f32 {
    // SAFETY: erfcf is a pure C runtime function on a plain float.
    unsafe { erfcf(x) }
}

/// A 2-D affine transform: p' = (a*x + c*y + e, b*x + d*y + f) (`VgTransform`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Default for Transform {
    fn default() -> Self { Transform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 } }
}

impl Transform {
    pub fn apply(&self, p: Vec2) -> Vec2 { Vec2::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f) }
    /// `self` after `o`: (self * o).apply(p) == self.apply(o.apply(p)).
    pub fn mul(&self, o: &Transform) -> Transform {
        Transform {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    pub fn translation(t: Vec2) -> Transform { Transform { e: t.x, f: t.y, ..Default::default() } }
    pub fn rotation(r: f32, pivot: Vec2) -> Transform {
        let (c, s) = (r.cos(), r.sin());
        Transform { a: c, b: s, c: -s, d: c, e: pivot.x - (c * pivot.x - s * pivot.y), f: pivot.y - (s * pivot.x + c * pivot.y) }
    }
    pub fn scaling(s: Vec2, pivot: Vec2) -> Transform {
        Transform { a: s.x, d: s.y, e: pivot.x - s.x * pivot.x, f: pivot.y - s.y * pivot.y, ..Default::default() }
    }
    pub fn skewing(xr: f32, yr: f32, pivot: Vec2) -> Transform {
        let m = Transform { c: xr.tan(), b: yr.tan(), ..Default::default() };
        Transform::translation(pivot).mul(&m).mul(&Transform::translation(Vec2::new(-pivot.x, -pivot.y)))
    }
}

impl core::ops::Mul for Transform {
    type Output = Transform;
    fn mul(self, o: Transform) -> Transform { Transform::mul(&self, &o) }
}

/// Kind of a gradient fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GradientKind {
    /// p0 -> p1.
    #[default]
    Linear = 0,
    /// Centre p0, radius.
    Radial,
    /// Centre p0, starting at angle (radians, clockwise from +X).
    Conic,
}

/// A gradient stop.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FillStop {
    /// 0..1.
    pub pos: f32,
    pub col: Color,
}

/// A gradient with up to 8 stops (`VgGradient`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub p0: Vec2,
    pub p1: Vec2,
    pub radius: f32,
    pub angle: f32,
    pub stops: [FillStop; 8],
    pub stop_count: i32,
}

impl Default for Gradient {
    fn default() -> Self {
        Gradient { kind: GradientKind::Linear, p0: Vec2::ZERO, p1: Vec2::new(1.0, 0.0), radius: 1.0, angle: 0.0, stops: [FillStop::default(); 8],
                   stop_count: 0 }
    }
}

impl Gradient {
    pub fn add(&mut self, pos: f32, col: Color) -> &mut Gradient {
        if self.stop_count < 8 {
            self.stops[self.stop_count as usize] = FillStop { pos, col };
            self.stop_count += 1;
        }
        self
    }
    pub fn linear(a: Vec2, b: Vec2, c0: Color, c1: Color) -> Gradient {
        let mut g = Gradient { kind: GradientKind::Linear, p0: a, p1: b, ..Default::default() };
        g.add(0.0, c0).add(1.0, c1);
        g
    }
    pub fn radial(centre: Vec2, r: f32, inner: Color, outer: Color) -> Gradient {
        let mut g = Gradient { kind: GradientKind::Radial, p0: centre, radius: r, ..Default::default() };
        g.add(0.0, inner).add(1.0, outer);
        g
    }
    pub fn conic(centre: Vec2, start_angle: f32, c0: Color, c1: Color) -> Gradient {
        let mut g = Gradient { kind: GradientKind::Conic, p0: centre, angle: start_angle, ..Default::default() };
        g.add(0.0, c0).add(1.0, c1);
        g
    }
}

/// Soft shadow parameters (`VgShadow`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    /// Softness, pixels (about 2 sigma).
    pub blur: f32,
    pub offset: Vec2,
    /// Grow (+) or shrink (-) the shadow shape.
    pub spread: f32,
    /// Leave the area under the shape empty (translucent shapes).
    pub hollow: bool,
}

impl Default for Shadow {
    fn default() -> Self { Shadow { color: Color::rgba(0, 0, 0, 110), blur: 12.0, offset: Vec2::new(0.0, 4.0), spread: 0.0, hollow: false } }
}

/// Custom blur hook for renderers without native blur: called with the
/// request where the panel sits. Native renderers (software, OpenGL 3,
/// DX9/10/11/12) blur by themselves and never call it.
pub type BlurHandler = Box<dyn FnMut(&DrawList, &DrawCmd, &BlurRequest)>;

#[inline]
fn fx_sat(v: f32) -> f32 { if v > 0.0 { if v < 1.0 { v } else { 1.0 } } else { 0.0 } }
#[inline]
fn fx_finite2(p: Vec2) -> bool { p.x.is_finite() && p.y.is_finite() }

fn fx_arc_steps(radius: f32, angle: f32) -> i32 {
    let tol = 0.25f32;
    if radius.is_nan() || radius <= tol { return 1; }
    let da = 2.0 * (1.0 - tol / radius).acos();
    let n = (angle.abs() / da.max(1e-3)).ceil();
    if n < 1.0 { 1 } else if n > 128.0 { 128 } else { n as i32 }
}

fn fx_scale_a(c: u32, k: f32) -> u32 {
    let a = ((c >> 24) & 0xFF) as f32 * k;
    let ai = (if a < 0.0 { 0.0 } else if a > 255.0 { 255.0 } else { a + 0.5 }) as u32;
    (c & !K_AMASK) | (ai << 24)
}

fn fx_lerp_col(mut a: u32, mut b: u32, t: f32) -> u32 {
    if t.is_nan() || t <= 0.0 { return a; }
    if t >= 1.0 { return b; }
    if (a & K_AMASK) == 0 { a = b & !K_AMASK; } // fading from clear keeps the hue
    if (b & K_AMASK) == 0 { b = a & !K_AMASK; }
    let mut out = 0u32;
    let mut shift = 0;
    while shift < 32 {
        let (ca, cb) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        out |= ((ca + (cb - ca) * t + 0.5) as u32) << shift;
        shift += 8;
    }
    out
}

fn round_rect_ring(mut a: Vec2, mut b: Vec2, r: f32, grow: f32, segs: i32, out: &mut Vec<Vec2>, min_radius: f32) {
    a = vsub(a, Vec2::new(grow, grow));
    b = vadd(b, Vec2::new(grow, grow));
    if b.x < a.x {
        let m = (a.x + b.x) * 0.5;
        a.x = m;
        b.x = m;
    }
    if b.y < a.y {
        let m = (a.y + b.y) * 0.5;
        a.y = m;
        b.y = m;
    }
    let mut rr = min_radius.max(0.0f32.max(r + grow));
    rr = rr.min((b.x - a.x).min(b.y - a.y) * 0.5);
    let cs = [Vec2::new(a.x + rr, a.y + rr), Vec2::new(b.x - rr, a.y + rr), Vec2::new(b.x - rr, b.y - rr), Vec2::new(a.x + rr, b.y - rr)];
    for (c, centre) in cs.iter().enumerate() {
        let a0 = K_PI + c as f32 * K_PI * 0.5;
        for i in 0..=segs {
            let t = a0 + K_PI * 0.5 * i as f32 / segs as f32;
            out.push(Vec2::new(centre.x + t.cos() * rr, centre.y + t.sin() * rr));
        }
    }
}

fn circle_ring(c: Vec2, r: f32, n: i32, out: &mut Vec<Vec2>) {
    let r = r.max(0.0);
    for i in 0..n {
        let t = i as f32 / n as f32 * K_PI * 2.0;
        out.push(Vec2::new(c.x + t.cos() * r, c.y + t.sin() * r));
    }
}

/// `rings` concentric outlines of `per_ring` points, coloured per ring, stitched with quads.
fn emit_rings(dl: &mut DrawList, pts: &[Vec2], rings: i32, per_ring: i32, cols: &[u32], fill_first: bool) {
    if rings < 1 || per_ring < 3 || (pts.len() as i32) < rings * per_ring { return; }
    let uv = dl.white_uv();
    let idx = (rings - 1) * per_ring * 6 + if fill_first { (per_ring - 2) * 3 } else { 0 };
    let base = dl.prim_reserve((rings * per_ring) as u32, idx as u32);
    for k in 0..rings {
        for i in 0..per_ring { dl.prim_write_vtx(pts[(k * per_ring + i) as usize], uv, Color(cols[k as usize])); }
    }
    if fill_first {
        for i in 1..per_ring - 1 {
            dl.prim_write_idx(base);
            dl.prim_write_idx(base + i as DrawIdx);
            dl.prim_write_idx(base + (i + 1) as DrawIdx);
        }
    }
    for k in 0..rings - 1 {
        for i in 0..per_ring {
            let j = (i + 1) % per_ring;
            let a = base + (k * per_ring + i) as DrawIdx;
            let b = base + (k * per_ring + j) as DrawIdx;
            let c = base + ((k + 1) * per_ring + j) as DrawIdx;
            let d = base + ((k + 1) * per_ring + i) as DrawIdx;
            dl.prim_write_idx(a);
            dl.prim_write_idx(b);
            dl.prim_write_idx(c);
            dl.prim_write_idx(a);
            dl.prim_write_idx(c);
            dl.prim_write_idx(d);
        }
    }
}

/// Coverage of a Gaussian-blurred edge at signed distance d (negative = inside).
fn shadow_profile(d: f32, blur: f32) -> f32 {
    let sigma = 0.5f32.max(blur * 0.5);
    0.5 * c_erfc(d / (sigma * std::f32::consts::SQRT_2))
}

fn gradient_t(g: &Gradient, p: Vec2) -> f32 {
    match g.kind {
        GradientKind::Linear => {
            let ax = vsub(g.p1, g.p0);
            let l2 = vdot(ax, ax);
            if l2 > 1e-12 { vdot(vsub(p, g.p0), ax) / l2 } else { 0.0 }
        }
        GradientKind::Radial => if g.radius > 1e-6 { vlen(vsub(p, g.p0)) / g.radius } else { 0.0 },
        GradientKind::Conic => {
            let a = ((p.y - g.p0.y).atan2(p.x - g.p0.x) - g.angle) / (K_PI * 2.0);
            a - a.floor()
        }
    }
}

fn color_at_t(g: &Gradient, t: f32) -> u32 {
    let n = g.stop_count.clamp(0, 8);
    if n <= 0 { return 0; }
    if n == 1 || t.partial_cmp(&g.stops[0].pos) != Some(std::cmp::Ordering::Greater) { return g.stops[0].col.0; }
    for i in 0..(n - 1) as usize {
        let (a, b) = (&g.stops[i], &g.stops[i + 1]);
        if t <= b.pos {
            let span = b.pos - a.pos;
            return if span > 1e-6 { fx_lerp_col(a.col.0, b.col.0, (t - a.pos) / span) } else { b.col.0 };
        }
    }
    g.stops[(n - 1) as usize].col.0
}

fn clip_half(inp: &[Vec2], n: Vec2, c: f32, out: &mut Vec<Vec2>) {
    out.clear();
    let cnt = inp.len();
    for i in 0..cnt {
        let (p, q) = (inp[i], inp[(i + 1) % cnt]);
        let (dp, dq) = (vdot(p, n) - c, vdot(q, n) - c);
        if dp >= 0.0 { out.push(p); }
        if (dp >= 0.0) != (dq >= 0.0) {
            let t = dp / (dp - dq);
            out.push(Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t));
        }
    }
}

fn make_clockwise(poly: &mut [Vec2]) {
    let mut a = 0.0f32;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        a += poly[j].x * poly[i].y - poly[i].x * poly[j].y;
        j = i;
    }
    if a < 0.0 { poly.reverse(); }
}

fn emit_fringe(dl: &mut DrawList, outline: &[Vec2], cols: &[u32]) {
    if !dl.anti_aliased || outline.len() < 3 || cols.len() < outline.len() { return; }
    let f = dl.fringe_scale;
    let n = outline.len();
    let uv = dl.white_uv();
    let base = dl.prim_reserve((n * 2) as u32, (n * 6) as u32);
    for i in 0..n {
        let (p0, p1, p2) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        let (d0, d1) = (vnorm(vsub(p1, p0)), vnorm(vsub(p2, p1)));
        let (n0, n1) = (Vec2::new(d0.y, -d0.x), Vec2::new(d1.y, -d1.x)); // outward for clockwise
        let mut nm = vadd(n0, n1);
        let dd = 1.0 + vdot(n0, n1);
        nm = if dd > 1e-3 { vmul(nm, 1.0 / dd) } else { n0 };
        if vlen(nm) > 3.0 { nm = vmul(vnorm(nm), 3.0); }
        dl.prim_write_vtx(p1, uv, Color(cols[i]));
        dl.prim_write_vtx(vadd(p1, vmul(nm, f)), uv, Color(cols[i] & !K_AMASK));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (base + (i * 2) as DrawIdx, base + (j * 2) as DrawIdx);
        dl.prim_write_idx(a);
        dl.prim_write_idx(b);
        dl.prim_write_idx(b + 1);
        dl.prim_write_idx(a);
        dl.prim_write_idx(b + 1);
        dl.prim_write_idx(a + 1);
    }
}

fn fill_linear(dl: &mut DrawList, g: &Gradient, poly: &[Vec2]) {
    let ax = vsub(g.p1, g.p0);
    let axl = vlen(ax);
    let n = if axl > 1e-6 { vmul(ax, 1.0 / axl) } else { Vec2::new(1.0, 0.0) };
    let stops = g.stop_count.clamp(0, 8) as usize;
    let ts: Vec<f32> = (0..stops).map(|i| vdot(g.p0, n) + g.stops[i].pos * axl).collect();
    // Outline with a vertex wherever an edge crosses a stop line, so colour is exact there.
    let mut outline = Vec::new();
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        outline.push(p);
        let (dp, dq) = (vdot(p, n), vdot(q, n));
        if dq > dp {
            for &t in &ts {
                if t > dp && t < dq { outline.push(vadd(p, vmul(vsub(q, p), (t - dp) / (dq - dp)))); }
            }
        } else if dq < dp {
            for &t in ts.iter().rev() {
                if t < dp && t > dq { outline.push(vadd(p, vmul(vsub(q, p), (t - dp) / (dq - dp)))); }
            }
        }
    }
    let uv = dl.white_uv();
    // One convex band between consecutive stop lines: linear colour inside each is exact.
    let mut tmp = Vec::new();
    for b in 0..=ts.len() {
        let mut band = outline.clone();
        if b > 0 {
            clip_half(&band, n, ts[b - 1], &mut tmp);
            core::mem::swap(&mut band, &mut tmp);
        }
        if b < ts.len() {
            clip_half(&band, vmul(n, -1.0), -ts[b], &mut tmp);
            core::mem::swap(&mut band, &mut tmp);
        }
        if band.len() < 3 { continue; }
        let base = dl.prim_reserve(band.len() as u32, ((band.len() - 2) * 3) as u32);
        for &p in &band { dl.prim_write_vtx(p, uv, Color(color_at_t(g, gradient_t(g, p)))); }
        for i in 1..band.len() - 1 {
            dl.prim_write_idx(base);
            dl.prim_write_idx(base + i as DrawIdx);
            dl.prim_write_idx(base + (i + 1) as DrawIdx);
        }
    }
    let cols: Vec<u32> = outline.iter().map(|&p| color_at_t(g, gradient_t(g, p))).collect();
    emit_fringe(dl, &outline, &cols);
}

fn ray_to_boundary(poly: &[Vec2], c: Vec2, dir: Vec2) -> f32 {
    let mut best = 1e30f32;
    for i in 0..poly.len() {
        let a = poly[i];
        let e = vsub(poly[(i + 1) % poly.len()], a);
        let den = vcross(dir, e);
        if den.abs() < 1e-9 { continue; }
        let ac = vsub(a, c);
        let t = vcross(ac, e) / den;
        let u = vcross(ac, dir) / den;
        if t >= 0.0 && (-1e-4..=1.0 + 1e-4).contains(&u) && t < best { best = t; }
    }
    if best < 1e29 { best } else { 0.0 }
}

fn point_in_convex(poly: &[Vec2], p: Vec2) -> bool {
    for i in 0..poly.len() {
        if vcross(vsub(poly[(i + 1) % poly.len()], poly[i]), vsub(p, poly[i])) < 0.0 { return false; }
    }
    true
}

/// Radial and conic: a polar mesh of spokes and rings clipped to the shape.
fn fill_polar(dl: &mut DrawList, g: &Gradient, poly: &[Vec2]) {
    let mut c = g.p0;
    if !point_in_convex(poly, c) {
        c = Vec2::ZERO;
        for &p in poly { c = vadd(c, p); }
        c = vmul(c, 1.0 / poly.len() as f32);
    }
    let centred = c.x == g.p0.x && c.y == g.p0.y;
    let conic = g.kind == GradientKind::Conic;
    let stops = g.stop_count.clamp(0, 8) as usize;
    let mut rmax = 0.0f32;
    for &p in poly { rmax = rmax.max(vlen(vsub(p, c))); }
    if rmax.is_nan() || rmax <= 0.0 || !rmax.is_finite() || rmax > 1e6 { return; }
    let spokes = ((2.0 * K_PI * rmax / 4.0).ceil() as i32).clamp(48, 360);
    let mut ts: Vec<f32> = (0..spokes).map(|i| i as f32 / spokes as f32 * K_PI * 2.0).collect();
    if conic && centred {
        for k in 0..stops {
            if g.stops[k].pos > 0.0 && g.stops[k].pos < 1.0 { ts.push(g.stops[k].pos * K_PI * 2.0); }
        }
    }
    ts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ts.push(K_PI * 2.0); // closing spoke
    let a0 = if conic { g.angle } else { 0.0 };
    let mut radii: Vec<f32> = Vec::with_capacity(96);
    let steps = 40.0f32.min(4.0f32.max(rmax / 6.0)) as i32;
    for i in 0..=steps { radii.push(rmax * i as f32 / steps as f32); }
    if !conic && centred {
        for k in 0..stops {
            if radii.len() >= 90 { break; }
            radii.push(g.stops[k].pos * g.radius);
        }
    }
    radii.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut w: Vec<f32> = Vec::with_capacity(radii.len());
    for &r in &radii {
        if w.is_empty() || r - *w.last().expect("radius") > 1e-3 { w.push(r); }
    }
    let radii = w;
    let nr = radii.len();
    let ns = ts.len();
    let vtx = ns * nr;
    if vtx > 60000 || nr < 2 { return; }
    let uv = dl.white_uv();
    let mut outline = Vec::new();
    let base = dl.prim_reserve(vtx as u32, ((ns - 1) * (nr - 1) * 6) as u32);
    for (i, &ti) in ts.iter().enumerate() {
        let a = a0 + ti;
        let dir = Vec2::new(a.cos(), a.sin());
        let bd = ray_to_boundary(poly, c, dir);
        if i + 1 < ns { outline.push(vadd(c, vmul(dir, bd))); }
        let spoke_col = if conic && centred { color_at_t(g, ti / (K_PI * 2.0)) } else { 0 };
        for &r in &radii {
            let p = vadd(c, vmul(dir, r.min(bd)));
            dl.prim_write_vtx(p, uv, Color(if conic && centred { spoke_col } else { color_at_t(g, gradient_t(g, p)) }));
        }
    }
    for i in 0..ns - 1 {
        for r in 0..nr - 1 {
            let a = base + (i * nr + r) as DrawIdx;
            let b = base + ((i + 1) * nr + r) as DrawIdx;
            dl.prim_write_idx(a);
            dl.prim_write_idx(b);
            dl.prim_write_idx(b + 1);
            dl.prim_write_idx(a);
            dl.prim_write_idx(b + 1);
            dl.prim_write_idx(a + 1);
        }
    }
    let cols: Vec<u32> = (0..outline.len())
        .map(|i| if conic && centred { color_at_t(g, ts[i] / (K_PI * 2.0)) } else { color_at_t(g, gradient_t(g, outline[i])) })
        .collect();
    emit_fringe(dl, &outline, &cols);
}

fn fill_gradient_poly(dl: &mut DrawList, g: &Gradient, poly: &mut [Vec2]) {
    if poly.len() < 3 || g.stop_count <= 0 { return; }
    if poly.iter().any(|&p| !fx_finite2(p)) { return; }
    make_clockwise(poly);
    if g.kind == GradientKind::Linear { fill_linear(dl, g, poly); } else { fill_polar(dl, g, poly); }
}

fn quality_rings(full: i32, q: Quality) -> i32 {
    match q {
        Quality::Reduced => full / 2,
        Quality::Low => 3,
        Quality::Full => full,
    }
}

// ===========================================================================
// Vertex operations
// ===========================================================================

/// Apply `m` to vertices [vtx_begin, end) of `dl` right now.
pub fn transform_vertices(dl: &mut DrawList, vtx_begin: i32, m: &Transform) {
    for v in dl.vertices_mut().iter_mut().skip(vtx_begin.max(0) as usize) { v.pos = m.apply(v.pos); }
}

/// Scale the alpha of vertices [vtx_begin, end).
pub fn scale_vertex_alpha(dl: &mut DrawList, vtx_begin: i32, alpha: f32) {
    let alpha = fx_sat(alpha);
    for v in dl.vertices_mut().iter_mut().skip(vtx_begin.max(0) as usize) { v.col = Color(fx_scale_a(v.col.0, alpha)); }
}

/// Multiply the colour of vertices [vtx_begin, end).
pub fn tint_vertices(dl: &mut DrawList, vtx_begin: i32, multiply: Color) {
    let mut k = [0.0f32; 4];
    for (c, kc) in k.iter_mut().enumerate() { *kc = ((multiply.0 >> (c * 8)) & 0xFF) as f32 / 255.0; }
    for v in dl.vertices_mut().iter_mut().skip(vtx_begin.max(0) as usize) {
        let col = v.col.0;
        let mut out = 0u32;
        for (c, kc) in k.iter().enumerate() { out |= ((((col >> (c * 8)) & 0xFF) as f32 * kc + 0.5) as u32) << (c * 8); }
        v.col = Color(out);
    }
}

// ===========================================================================
// Shadows
// ===========================================================================

/// Soft (Gaussian profile) drop shadow of a rounded rectangle.
pub fn draw_shadow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, s: &Shadow, quality: Quality) {
    if s.color.a() == 0 || !fx_finite2(min) || !fx_finite2(max) || !s.blur.is_finite() { return; }
    let a = vadd(vsub(min, Vec2::new(s.spread, s.spread)), s.offset);
    let b = vadd(vadd(max, Vec2::new(s.spread, s.spread)), s.offset);
    let r = (rounding + s.spread).max(0.0);
    let blur = s.blur.clamp(0.0, 512.0);
    if blur < 0.5 {
        dl.add_rect_filled_with(a, b, s.color, r, DrawFlags::NONE);
        return;
    }
    let segs = fx_arc_steps(r + blur, K_PI * 0.5) + 1;
    let mut pts = Vec::new();
    let k_rings = quality_rings(12, quality);
    let mut cols = [0u32; 13];
    let d0 = if s.hollow { 0.0 } else { -blur };
    let mut rings = 0usize;
    for k in 0..=k_rings {
        let d = d0 + (blur - d0) * k as f32 / k_rings as f32;
        round_rect_ring(a, b, r, d, segs, &mut pts, blur * 0.45);
        cols[rings] = fx_scale_a(s.color.0, if k == k_rings { 0.0 } else { shadow_profile(d, blur) });
        rings += 1;
    }
    emit_rings(dl, &pts, rings as i32, 4 * (segs + 1), &cols, !s.hollow);
}

/// Soft drop shadow of a circle.
pub fn draw_shadow_circle(dl: &mut DrawList, centre: Vec2, radius: f32, s: &Shadow, quality: Quality) {
    if s.color.a() == 0 || !fx_finite2(centre) || !radius.is_finite() || !s.blur.is_finite() { return; }
    let c = vadd(centre, s.offset);
    let big_r = (radius + s.spread).clamp(0.0, 1e5);
    let blur = s.blur.clamp(0.0, 512.0);
    if blur < 0.5 {
        dl.add_circle_filled(c, big_r, s.color);
        return;
    }
    let n = fx_arc_steps(big_r + blur, K_PI * 2.0).max(24);
    let mut pts = Vec::new();
    let k_rings = quality_rings(12, quality);
    let mut cols = [0u32; 13];
    let d0 = if s.hollow { 0.0 } else { -blur.min(big_r) };
    for k in 0..=k_rings {
        let d = d0 + (blur - d0) * k as f32 / k_rings as f32;
        circle_ring(c, big_r + d, n, &mut pts);
        cols[k as usize] = fx_scale_a(s.color.0, if k == k_rings { 0.0 } else { shadow_profile(d, blur) });
    }
    emit_rings(dl, &pts, k_rings + 1, n, &cols, !s.hollow);
}

/// A glow is a centred, hollow shadow in a light colour.
pub fn draw_glow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, quality: Quality) {
    let s = Shadow { color, blur, offset: Vec2::ZERO, hollow: true, ..Default::default() };
    draw_shadow_rect(dl, min, max, rounding, &s, quality);
}

/// Shading that falls inward from the edge of a rounded rectangle (inset fields, wells).
pub fn draw_inner_shadow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, offset: Vec2, quality: Quality) {
    if color.a() == 0 || blur.is_nan() || blur <= 0.0 || !fx_finite2(min) || !fx_finite2(max) { return; }
    if quality == Quality::Low { return; } // a decoration, not information
    let blur = blur.min(512.0);
    let r = rounding.max(0.0);
    let segs = fx_arc_steps(r, K_PI * 0.5) + 1;
    let mut pts = Vec::new();
    let k_rings = quality_rings(8, quality);
    let mut cols = [0u32; 9];
    for k in 0..=k_rings {
        let t = k as f32 / k_rings as f32;
        let start = pts.len();
        round_rect_ring(min, max, r, -blur * t, segs, &mut pts, 0.0);
        for p in pts.iter_mut().skip(start) { *p = vadd(*p, vmul(offset, t * blur * 0.35)); }
        cols[k as usize] = fx_scale_a(color.0, if k == k_rings { 0.0 } else { (1.0 - t) * (1.0 - t) });
    }
    emit_rings(dl, &pts, k_rings + 1, 4 * (segs + 1), &cols, false);
}

// ===========================================================================
// Gradients
// ===========================================================================

/// The gradient's colour at a point (match strokes or text to a fill).
pub fn gradient_color_at(g: &Gradient, p: Vec2) -> Color { Color(color_at_t(g, gradient_t(g, p))) }

/// Rounded rectangle filled with a gradient.
pub fn fill_rect_gradient(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, g: &Gradient) {
    if g.stop_count <= 0 || !(max.x > min.x && max.y > min.y) { return; }
    let mut poly = Vec::new();
    let r = rounding.max(0.0).min((max.x - min.x).min(max.y - min.y) * 0.5);
    if r <= 0.0 {
        poly.extend_from_slice(&[min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]);
    } else {
        round_rect_ring(min, max, r, 0.0, fx_arc_steps(r, K_PI * 0.5) + 1, &mut poly, 0.0);
    }
    fill_gradient_poly(dl, g, &mut poly);
}

/// Circle filled with a gradient.
pub fn fill_circle_gradient(dl: &mut DrawList, centre: Vec2, radius: f32, g: &Gradient) {
    if g.stop_count <= 0 || radius.is_nan() || radius <= 0.0 || radius > 1e5 { return; }
    let mut poly = Vec::new();
    circle_ring(centre, radius, fx_arc_steps(radius, K_PI * 2.0).max(24), &mut poly);
    fill_gradient_poly(dl, g, &mut poly);
}

/// Convex polygon (any winding) filled with a gradient.
pub fn fill_convex_gradient(dl: &mut DrawList, points: &[Vec2], g: &Gradient) {
    if points.len() < 3 || points.len() > 4096 { return; }
    let mut poly = points.to_vec();
    fill_gradient_poly(dl, g, &mut poly);
}

// ===========================================================================
// Clip shapes
// ===========================================================================

#[derive(Clone, Copy, Default)]
struct ClipVert {
    pos: Vec2,
    uv: Vec2,
    col: [f32; 4],
    k: f32,
}

fn from_vtx(v: &DrawVert) -> ClipVert {
    let mut c = ClipVert { pos: v.pos, uv: v.uv, col: [0.0; 4], k: 1.0 };
    for i in 0..4 { c.col[i] = ((v.col.0 >> (i * 8)) & 0xFF) as f32; }
    c
}

fn lerp_v(a: &ClipVert, b: &ClipVert, t: f32) -> ClipVert {
    let mut c = ClipVert {
        pos: Vec2::new(a.pos.x + (b.pos.x - a.pos.x) * t, a.pos.y + (b.pos.y - a.pos.y) * t),
        uv: Vec2::new(a.uv.x + (b.uv.x - a.uv.x) * t, a.uv.y + (b.uv.y - a.uv.y) * t),
        col: [0.0; 4],
        k: a.k + (b.k - a.k) * t,
    };
    for i in 0..4 { c.col[i] = a.col[i] + (b.col[i] - a.col[i]) * t; }
    c
}

/// Sutherland-Hodgman against a clockwise convex polygon.
fn clip_convex(inp: &[ClipVert], poly: &[Vec2], out: &mut Vec<ClipVert>, cap: usize) {
    let mut src: Vec<ClipVert> = inp.to_vec();
    let mut dst: Vec<ClipVert> = Vec::with_capacity(cap);
    let pn = poly.len();
    let mut e = 0;
    while e < pn && !src.is_empty() {
        let a = poly[e];
        let ed = vsub(poly[(e + 1) % pn], a);
        dst.clear();
        let cnt = src.len();
        for i in 0..cnt {
            let (p, q) = (&src[i], &src[(i + 1) % cnt]);
            let (dp, dq) = (vcross(ed, vsub(p.pos, a)), vcross(ed, vsub(q.pos, a)));
            if dp >= 0.0 && dst.len() < cap { dst.push(*p); }
            if (dp >= 0.0) != (dq >= 0.0) && dst.len() < cap { dst.push(lerp_v(p, q, dp / (dp - dq))); }
        }
        core::mem::swap(&mut src, &mut dst);
        e += 1;
    }
    out.clear();
    out.extend_from_slice(&src);
}

fn to_vtx(c: &ClipVert) -> DrawVert {
    let mut col = 0u32;
    for i in 0..4 {
        let mut x = c.col[i];
        if i == 3 { x *= fx_sat(c.k); }
        col |= ((if x < 0.0 { 0.0 } else if x > 255.0 { 255.0 } else { x + 0.5 }) as u32) << (i * 8);
    }
    DrawVert { pos: c.pos, uv: c.uv, col: Color(col) }
}

fn inside_convex(poly: &[Vec2], p: Vec2) -> bool {
    let n = poly.len();
    for i in 0..n {
        if vcross(vsub(poly[(i + 1) % n], poly[i]), vsub(p, poly[i])) < 0.0 { return false; }
    }
    true
}

fn outside_convex(poly: &[Vec2], a: Vec2, b: Vec2, c: Vec2) -> bool {
    let n = poly.len();
    for i in 0..n {
        let e = vsub(poly[(i + 1) % n], poly[i]);
        if vcross(e, vsub(a, poly[i])) < 0.0 && vcross(e, vsub(b, poly[i])) < 0.0 && vcross(e, vsub(c, poly[i])) < 0.0 { return true; }
    }
    false
}

/// An open clip shape (`VgEffectsClip`).
#[derive(Clone, Debug)]
pub(crate) struct EffectsClip {
    pub target: DrawTarget,
    pub idx_start: i32,
    pub cmd_start: i32,
    /// Outline (clockwise).
    pub p: Vec<Vec2>,
    /// Inset by the AA fringe.
    pub q: Vec<Vec2>,
}

/// Re-triangulates everything drawn since the clip was pushed: triangles
/// inside the inset outline stay, triangles outside go, the rest are clipped,
/// and a fringe band fades alpha to zero across the outline.
fn apply_clip(dl: &mut DrawList, ce: &EffectsClip) {
    let fringe = if dl.anti_aliased { dl.fringe_scale } else { 0.0 };
    let (vtx, idx, cmds) = dl.raw_buffers();
    let idx_end = idx.len() as i32;
    let n = ce.p.len();
    if idx_end <= ce.idx_start || n < 3 || ce.cmd_start < 0 || ce.cmd_start >= cmds.len() as i32 { return; }
    let mut old_idx: Vec<DrawIdx> = Vec::new();
    let mut old_cmd: Vec<i32> = Vec::new();
    for (ci, cmd) in cmds.iter().enumerate().skip(ce.cmd_start as usize) {
        if cmd.callback.is_some() { continue; }
        let s0 = (cmd.idx_offset as i32).max(ce.idx_start);
        let e0 = ((cmd.idx_offset + cmd.elem_count) as i32).min(idx_end);
        for i in s0..e0 {
            old_idx.push(idx[i as usize]);
            old_cmd.push(ci as i32);
        }
    }
    idx.truncate(ce.idx_start as usize);
    let cap = 256usize;
    let mut out: Vec<ClipVert> = Vec::with_capacity(cap);
    let mut cursor = 0usize;
    for (ci, cmd) in cmds.iter_mut().enumerate().skip(ce.cmd_start as usize) {
        if cmd.callback.is_some() {
            cmd.idx_offset = idx.len() as u32;
            continue;
        }
        let before = if ci == ce.cmd_start as usize { 0.max(ce.idx_start - cmd.idx_offset as i32) } else { 0 };
        if ci != ce.cmd_start as usize { cmd.idx_offset = idx.len() as u32; }
        let mut count = 0i32;
        let emit = |out: &[ClipVert], vtx: &mut Vec<DrawVert>, idx: &mut Vec<DrawIdx>, count: &mut i32| {
            let m = out.len();
            if m < 3 { return; }
            let vb = vtx.len() as DrawIdx;
            for v in out { vtx.push(to_vtx(v)); }
            for i in 1..m - 1 {
                idx.push(vb);
                idx.push(vb + i as DrawIdx);
                idx.push(vb + (i + 1) as DrawIdx);
                *count += 3;
            }
        };
        while cursor + 2 < old_idx.len() && old_cmd[cursor] == ci as i32 {
            let (i0, i1, i2) = (old_idx[cursor], old_idx[cursor + 1], old_idx[cursor + 2]);
            cursor += 3;
            let nv = vtx.len() as DrawIdx;
            if i0 >= nv || i1 >= nv || i2 >= nv { continue; }
            let (v0, v1, v2) = (vtx[i0 as usize], vtx[i1 as usize], vtx[i2 as usize]);
            if inside_convex(&ce.q, v0.pos) && inside_convex(&ce.q, v1.pos) && inside_convex(&ce.q, v2.pos) {
                idx.push(i0);
                idx.push(i1);
                idx.push(i2);
                count += 3;
                continue;
            }
            if outside_convex(&ce.p, v0.pos, v1.pos, v2.pos) { continue; }
            let tri = [from_vtx(&v0), from_vtx(&v1), from_vtx(&v2)];
            clip_convex(&tri, &ce.q, &mut out, cap);
            emit(&out, vtx, idx, &mut count);
            if fringe > 0.0 {
                for e in 0..n {
                    let e1 = (e + 1) % n;
                    let quad = [ce.p[e], ce.p[e1], ce.q[e1], ce.q[e]];
                    if outside_convex(&quad, v0.pos, v1.pos, v2.pos) { continue; }
                    let ed = vsub(ce.p[e1], ce.p[e]);
                    let el = vlen(ed);
                    if el < 1e-6 { continue; }
                    clip_convex(&tri, &quad, &mut out, cap);
                    for o in out.iter_mut() {
                        let dist = vcross(ed, vsub(o.pos, ce.p[e])) / el; // inward distance from the outline edge
                        o.k = fx_sat(dist / fringe);
                    }
                    emit(&out, vtx, idx, &mut count);
                }
            }
        }
        cmd.elem_count = (before + count) as u32;
    }
    dl.raw_buffers_changed();
}

/// Builds a clip from an outline (deduplicated, made clockwise, inset by the fringe).
fn make_clip(dl: &mut DrawList, target: DrawTarget, pts: &[Vec2]) -> EffectsClip {
    let (_, idx, cmds) = dl.raw_buffers();
    let idx_start = idx.len() as i32;
    let cmd_start = cmds.len() as i32 - 1;
    let mut uniq: Vec<Vec2> = Vec::with_capacity(192);
    for &p in pts {
        if uniq.len() >= 192 { break; }
        if !fx_finite2(p) { continue; }
        if let Some(last) = uniq.last() {
            if (p.x - last.x).abs() < 1e-3 && (p.y - last.y).abs() < 1e-3 { continue; }
        }
        uniq.push(p);
    }
    while uniq.len() > 2 {
        let (l, f) = (uniq[uniq.len() - 1], uniq[0]);
        if (l.x - f.x).abs() < 1e-3 && (l.y - f.y).abs() < 1e-3 { uniq.pop(); } else { break; }
    }
    let n = uniq.len();
    let mut area = 0.0f32;
    if n > 0 {
        let mut j = n - 1;
        for i in 0..n {
            area += uniq[j].x * uniq[i].y - uniq[i].x * uniq[j].y;
            j = i;
        }
    }
    let p: Vec<Vec2> = (0..n).map(|i| if area >= 0.0 { uniq[i] } else { uniq[n - 1 - i] }).collect();
    let f = if dl.anti_aliased { dl.fringe_scale } else { 0.0 };
    let mut q = Vec::with_capacity(n);
    for i in 0..n {
        let (p0, p1, p2) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        let (d0, d1) = (vnorm(vsub(p1, p0)), vnorm(vsub(p2, p1)));
        let (n0, n1) = (Vec2::new(-d0.y, d0.x), Vec2::new(-d1.y, d1.x)); // inward for clockwise
        let mut nm = vadd(n0, n1);
        let dd = 1.0 + vdot(n0, n1);
        nm = if dd > 1e-3 { vmul(nm, 1.0 / dd) } else { n0 };
        if vlen(nm) > 3.0 { nm = vmul(vnorm(nm), 3.0); }
        q.push(vadd(p1, vmul(nm, f)));
    }
    EffectsClip { target, idx_start, cmd_start, p, q }
}

/// An open opacity / transform group (`VgEffectsGroup`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EffectsGroup {
    pub target: DrawTarget,
    pub vtx_start: i32,
    pub is_transform: bool,
    pub alpha: f32,
    pub m: Transform,
}

impl Context {
    fn effects_resolve(&self, target: Option<DrawTarget>) -> Option<DrawTarget> {
        match target {
            Some(t) => Some(t),
            None => self.current_window.map(DrawTarget::Window),
        }
    }

    // -- Opacity groups and transforms ---------------------------------------

    /// Fade everything drawn into `target` (`None`: the current window) until
    /// pop_opacity() as one.
    ///
    /// Uses `target = None`; [`push_opacity_with`](Self::push_opacity_with) takes every argument.
    pub fn push_opacity(&mut self, alpha: f32) { self.push_opacity_with(alpha, None) }
    /// [`push_opacity`](Self::push_opacity) with every argument.
    ///
    /// Fade everything drawn into `target` (`None`: the current window) until
    /// pop_opacity() as one.
    pub fn push_opacity_with(&mut self, alpha: f32, target: Option<DrawTarget>) {
        let t = self.effects_resolve(target);
        let st = self.effects_state();
        debug_assert!(t.is_some(), "push_opacity(): no draw list");
        let Some(t) = t else { return };
        if st.groups.len() >= 64 { return; }
        let vtx = self.dl(t).vtx_count() as i32;
        self.effects_state().groups.push(EffectsGroup { target: t, vtx_start: vtx, is_transform: false, alpha: if alpha.is_finite() { alpha } else { 1.0 }, m: Transform::default() });
    }

    pub fn pop_opacity(&mut self) {
        let st = self.effects_state();
        let ok = st.groups.last().is_some_and(|g| !g.is_transform);
        debug_assert!(ok, "pop_opacity() without a matching push_opacity()");
        if !ok { return; }
        let e = st.groups.pop().expect("group");
        if e.alpha < 1.0 { scale_vertex_alpha(self.dl(e.target), e.vtx_start, e.alpha); }
    }

    /// Rotate, scale, move or skew everything drawn into `target` until pop_transform().
    ///
    /// Uses `target = None`; [`push_transform_with`](Self::push_transform_with) takes every argument.
    pub fn push_transform(&mut self, m: &Transform) { self.push_transform_with(m, None) }
    /// [`push_transform`](Self::push_transform) with every argument.
    ///
    /// Rotate, scale, move or skew everything drawn into `target` until pop_transform().
    pub fn push_transform_with(&mut self, m: &Transform, target: Option<DrawTarget>) {
        let t = self.effects_resolve(target);
        debug_assert!(t.is_some(), "push_transform(): no draw list");
        let Some(t) = t else { return };
        if self.effects_state().groups.len() >= 64 { return; }
        let vtx = self.dl(t).vtx_count() as i32;
        self.effects_state().groups.push(EffectsGroup { target: t, vtx_start: vtx, is_transform: true, alpha: 1.0, m: *m });
    }

    pub fn pop_transform(&mut self) {
        let st = self.effects_state();
        let ok = st.groups.last().is_some_and(|g| g.is_transform);
        debug_assert!(ok, "pop_transform() without a matching push_transform()");
        if !ok { return; }
        let e = st.groups.pop().expect("group");
        transform_vertices(self.dl(e.target), e.vtx_start, &e.m);
    }

    /// `push_rotation` with the default arguments.
    ///
    /// Uses `target = None`; [`push_rotation_with`](Self::push_rotation_with) takes every argument.
    pub fn push_rotation(&mut self, radians: f32, pivot: Vec2) { self.push_rotation_with(radians, pivot, None) }
    /// [`push_rotation`](Self::push_rotation) with every argument.
    pub fn push_rotation_with(&mut self, radians: f32, pivot: Vec2, target: Option<DrawTarget>) {
        self.push_transform_with(&Transform::rotation(radians, pivot), target);
    }
    /// `push_scale` with the default arguments.
    ///
    /// Uses `target = None`; [`push_scale_with`](Self::push_scale_with) takes every argument.
    pub fn push_scale(&mut self, s: f32, pivot: Vec2) { self.push_scale_with(s, pivot, None) }
    /// [`push_scale`](Self::push_scale) with every argument.
    pub fn push_scale_with(&mut self, s: f32, pivot: Vec2, target: Option<DrawTarget>) {
        self.push_transform_with(&Transform::scaling(Vec2::new(s, s), pivot), target);
    }

    // -- Clip shapes -----------------------------------------------------------

    fn push_clip_outline(&mut self, target: Option<DrawTarget>, pts: &[Vec2]) {
        let Some(t) = self.effects_resolve(target) else { return };
        if self.effects_state().clips.len() >= 32 {
            debug_assert!(false, "push_clip_*(): too deep");
            return;
        }
        let ce = make_clip(self.dl(t), t, pts);
        self.effects_state().clips.push(ce);
    }

    /// Everything drawn into `target` until pop_clip_shape() is clipped to the
    /// rounded rectangle with an anti-aliased edge. Nests.
    ///
    /// Uses `target = None`; [`push_clip_rounded_rect_with`](Self::push_clip_rounded_rect_with) takes every argument.
    pub fn push_clip_rounded_rect(&mut self, min: Vec2, max: Vec2, rounding: f32) { self.push_clip_rounded_rect_with(min, max, rounding, None) }
    /// [`push_clip_rounded_rect`](Self::push_clip_rounded_rect) with every argument.
    ///
    /// Everything drawn into `target` until pop_clip_shape() is clipped to the
    /// rounded rectangle with an anti-aliased edge. Nests.
    pub fn push_clip_rounded_rect_with(&mut self, min: Vec2, max: Vec2, rounding: f32, target: Option<DrawTarget>) {
        let mut pts = Vec::new();
        let r = rounding.max(0.0).min((max.x - min.x).min(max.y - min.y) * 0.5);
        if r.is_nan() || r <= 0.0 {
            pts.extend_from_slice(&[min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]);
        } else {
            round_rect_ring(min, max, r, 0.0, (fx_arc_steps(r, K_PI * 0.5) + 1).min(40), &mut pts, 0.0);
        }
        self.push_clip_outline(target, &pts);
    }

    /// Clip to a circle (avatar circles).
    ///
    /// Uses `target = None`; [`push_clip_circle_with`](Self::push_clip_circle_with) takes every argument.
    pub fn push_clip_circle(&mut self, centre: Vec2, radius: f32) { self.push_clip_circle_with(centre, radius, None) }
    /// [`push_clip_circle`](Self::push_clip_circle) with every argument.
    ///
    /// Clip to a circle (avatar circles).
    pub fn push_clip_circle_with(&mut self, centre: Vec2, radius: f32, target: Option<DrawTarget>) {
        let mut pts = Vec::new();
        circle_ring(centre, radius, fx_arc_steps(radius, K_PI * 2.0).clamp(24, 160), &mut pts);
        self.push_clip_outline(target, &pts);
    }

    /// Clip to a convex polygon (fewer than three points still pushes, so the pop balances).
    ///
    /// Uses `target = None`; [`push_clip_convex_with`](Self::push_clip_convex_with) takes every argument.
    pub fn push_clip_convex(&mut self, points: &[Vec2]) { self.push_clip_convex_with(points, None) }
    /// [`push_clip_convex`](Self::push_clip_convex) with every argument.
    ///
    /// Clip to a convex polygon (fewer than three points still pushes, so the pop balances).
    pub fn push_clip_convex_with(&mut self, points: &[Vec2], target: Option<DrawTarget>) {
        let n = if points.len() < 3 { 0 } else { points.len().min(192) };
        self.push_clip_outline(target, &points[..n]);
    }

    pub fn pop_clip_shape(&mut self) {
        let st = self.effects_state();
        debug_assert!(!st.clips.is_empty(), "pop_clip_shape() without a matching push_clip_*()");
        let Some(ce) = st.clips.pop() else { return };
        apply_clip(self.dl(ce.target), &ce);
    }

    // -- Context forms of the drawing functions -----------------------------

    /// `draw_shadow_rect` with the default arguments.
    ///
    /// Uses `s = &Shadow::default()`; [`draw_shadow_rect_with`](Self::draw_shadow_rect_with) takes every argument.
    pub fn draw_shadow_rect(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32) { self.draw_shadow_rect_with(target, min, max, rounding, &Shadow::default()) }
    /// [`draw_shadow_rect`](Self::draw_shadow_rect) with every argument.
    pub fn draw_shadow_rect_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, s: &Shadow) {
        let q = self.anim_quality();
        draw_shadow_rect(self.dl(target), min, max, rounding, s, q);
    }
    /// `draw_shadow_circle` with the default arguments.
    ///
    /// Uses `s = &Shadow::default()`; [`draw_shadow_circle_with`](Self::draw_shadow_circle_with) takes every argument.
    pub fn draw_shadow_circle(&mut self, target: DrawTarget, centre: Vec2, radius: f32) { self.draw_shadow_circle_with(target, centre, radius, &Shadow::default()) }
    /// [`draw_shadow_circle`](Self::draw_shadow_circle) with every argument.
    pub fn draw_shadow_circle_with(&mut self, target: DrawTarget, centre: Vec2, radius: f32, s: &Shadow) {
        let q = self.anim_quality();
        draw_shadow_circle(self.dl(target), centre, radius, s, q);
    }
    pub fn draw_glow_rect(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32) {
        let q = self.anim_quality();
        draw_glow_rect(self.dl(target), min, max, rounding, color, blur, q);
    }
    /// `draw_inner_shadow_rect` with the default arguments.
    ///
    /// Uses `offset = Vec2::new(0.0, 1.0)`; [`draw_inner_shadow_rect_with`](Self::draw_inner_shadow_rect_with) takes every argument.
    pub fn draw_inner_shadow_rect(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32) { self.draw_inner_shadow_rect_with(target, min, max, rounding, color, blur, Vec2::new(0.0, 1.0)) }
    /// [`draw_inner_shadow_rect`](Self::draw_inner_shadow_rect) with every argument.
    pub fn draw_inner_shadow_rect_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, offset: Vec2) {
        let q = self.anim_quality();
        draw_inner_shadow_rect(self.dl(target), min, max, rounding, color, blur, offset, q);
    }

    /// One highlight band sweeping across the display every `period` seconds,
    /// in screen space, so every call shimmers in step.
    ///
    /// Uses `period = 1.4`; [`draw_shimmer_rect_with`](Self::draw_shimmer_rect_with) takes every argument.
    pub fn draw_shimmer_rect(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, base: Color, highlight: Color) { self.draw_shimmer_rect_with(target, min, max, rounding, base, highlight, 1.4) }
    /// [`draw_shimmer_rect`](Self::draw_shimmer_rect) with every argument.
    ///
    /// One highlight band sweeping across the display every `period` seconds,
    /// in screen space, so every call shimmers in step.
    pub fn draw_shimmer_rect_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, base: Color, highlight: Color, period: f32) {
        self.dl(target).add_rect_filled_with(min, max, base, rounding, DrawFlags::NONE);
        if self.anim().get_quality() == Quality::Low { return; } // the placeholder alone still says "loading"
        let ph = self.anim().phase(period.max(0.05), 0.0, true);
        let (x0, w) = {
            let vp = self.get_main_viewport();
            (vp.pos.x, vp.size.x)
        };
        let band = 120.0f32.max(w * 0.18);
        let cx = x0 - band + ph * (w + band * 2.0);
        if cx + band < min.x || cx - band > max.x { return; }
        let mut g = Gradient { kind: GradientKind::Linear, p0: Vec2::new(cx - band, 0.0), p1: Vec2::new(cx + band, 0.0), ..Default::default() };
        let clear = Color(highlight.0 & !K_AMASK);
        g.add(0.0, clear).add(0.5, highlight).add(1.0, clear);
        fill_rect_gradient(self.dl(target), min, max, rounding, &g);
    }

    // -- Backdrop blur -------------------------------------------------------

    /// Installs the blur hook for renderers without native blur (`None` removes it).
    pub fn set_blur_handler(&mut self, handler: Option<BlurHandler>) { self.effects_state().blur_handler = handler; }

    pub fn has_blur_handler(&self) -> bool { self.effects.as_ref().is_some_and(|e| e.blur_handler.is_some()) }

    /// Moves the blur handler out (to hand it to a renderer while the draw data
    /// borrows the context); put it back with [`Context::set_blur_handler`].
    pub fn take_blur_handler(&mut self) -> Option<BlurHandler> { self.effects.as_deref_mut().and_then(|e| e.blur_handler.take()) }

    /// Renderers without native blur call this for each blur command; it runs
    /// the handler from set_blur_handler(), if any. Returns true when one ran.
    pub fn run_blur_handler(&mut self, list: &DrawList, cmd: &DrawCmd) -> bool {
        let Some(st) = self.effects.as_deref_mut() else { return false };
        let Some(h) = st.blur_handler.as_mut() else { return false };
        let Some(req) = list.blur_request(cmd) else { return false };
        h(list, cmd, req);
        true
    }

    /// Frosted glass behind [min, max]. Quality Reduced halves the radius, Low draws a tint.
    pub fn draw_backdrop_blur_q(&mut self, target: DrawTarget, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32) {
        let q = self.anim_quality();
        draw_backdrop_blur_quality(self.dl(target), min, max, radius, rounding, tint, saturation, q);
    }
}

/// Frosted glass behind [min, max] with the effects quality applied
/// (the `VgDrawList*` form of C++ `draw_backdrop_blur`).
pub fn draw_backdrop_blur_quality(dl: &mut DrawList, min: Vec2, max: Vec2, mut radius: f32, rounding: f32, tint: Color, saturation: f32, q: Quality) {
    if !(max.x > min.x && max.y > min.y) { return; }
    if q == Quality::Reduced { radius *= 0.5; }
    if q == Quality::Low || radius.is_nan() || radius <= 0.0 {
        // No blur: a stronger tint so the panel still reads (1.x fallback).
        let a = tint.a() as f32 / 255.0;
        dl.add_rect_filled_with(min, max, Color(fx_scale_a(tint.0 | K_AMASK, (a * 2.0 + 0.35).min(1.0))), rounding, DrawFlags::NONE);
        return;
    }
    dl.add_backdrop_blur_with(min, max, radius, rounding, tint, saturation);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_compose() {
        let r = Transform::rotation(K_PI * 0.5, Vec2::new(10.0, 10.0));
        let p = r.apply(Vec2::new(20.0, 10.0));
        assert!((p.x - 10.0).abs() < 1e-4 && (p.y - 20.0).abs() < 1e-4);
        let s = Transform::scaling(Vec2::new(2.0, 2.0), Vec2::ZERO);
        let t = Transform::translation(Vec2::new(1.0, 0.0));
        assert_eq!((t * s).apply(Vec2::new(1.0, 1.0)), Vec2::new(3.0, 2.0));
    }

    #[test]
    fn gradients_and_shadows_emit_geometry() {
        let mut dl = DrawList::new();
        dl.reset_for_new_frame();
        let g = Gradient::linear(Vec2::ZERO, Vec2::new(100.0, 0.0), Color::rgba(255, 0, 0, 255), Color::rgba(0, 0, 255, 255));
        fill_rect_gradient(&mut dl, Vec2::ZERO, Vec2::new(100.0, 50.0), 8.0, &g);
        assert!(dl.vtx_count() > 4);
        assert_eq!(gradient_color_at(&g, Vec2::new(0.0, 0.0)), Color::rgba(255, 0, 0, 255));
        let before = dl.vtx_count();
        draw_shadow_rect(&mut dl, Vec2::ZERO, Vec2::new(50.0, 50.0), 4.0, &Shadow::default(), Quality::Full);
        assert!(dl.vtx_count() > before);
        assert!((shadow_profile(0.0, 10.0) - 0.5).abs() < 1e-6);
        let rg = Gradient::radial(Vec2::new(50.0, 50.0), 50.0, Color::rgba(255, 255, 255, 255), Color::rgba(0, 0, 0, 255));
        fill_circle_gradient(&mut dl, Vec2::new(50.0, 50.0), 40.0, &rg);
    }

    #[test]
    fn clip_shape_removes_outside_triangles() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.new_frame();
        ctx.push_clip_circle_with(Vec2::new(100.0, 100.0), 20.0, Some(DrawTarget::Foreground));
        ctx.foreground_draw_list().add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(300.0, 300.0), Color::rgba(255, 255, 255, 255));
        ctx.pop_clip_shape();
        let dl = ctx.foreground_draw_list();
        let (vtx, idx) = (dl.vertices().to_vec(), dl.indices().to_vec());
        assert!(!idx.is_empty());
        for &i in &idx {
            let v = vtx[i as usize];
            if v.col.a() > 0 {
                let d = ((v.pos.x - 100.0).powi(2) + (v.pos.y - 100.0).powi(2)).sqrt();
                assert!(d <= 20.5, "opaque vertex outside the clip: {d}");
            }
        }
        ctx.render();
    }
}
