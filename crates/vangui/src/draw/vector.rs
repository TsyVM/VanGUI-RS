//! Vector drawing (port of `src/draw/vg_vector_stroke.vg`, the 1.x
//! vangui_vector): strokes with real caps and joins, filleted corners, curves,
//! fills with holes, dashes, draw-on trimming, glow.
//!
//! A stroke is tessellated as ONE mesh (round / bevel / miter joins, caps and
//! the anti-aliasing fringe in the same strip), so a stroke drawn at 50% alpha
//! is 50% everywhere — corners and ends included.

use crate::core::context::Context;
use crate::core::style::color_convert_hsv_to_rgb;
use crate::core::types::{Color, DrawIdx, Vec2};
use crate::draw::draw_list::DrawList;
use crate::effects::draw::vmath::*;

const K_PI: f32 = std::f32::consts::PI;

/// Line cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum VectorCap {
    #[default]
    Butt = 0,
    Round,
    Square,
}

/// Line join.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum VectorJoin {
    #[default]
    Miter = 0,
    Round,
    Bevel,
}

/// Fill rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum FillRule {
    #[default]
    NonZero = 0,
    EvenOdd,
}

/// One stroke's appearance (`VgStroke`). Defaults are line-art: round ends and joins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub thickness: f32,
    pub cap: VectorCap,
    pub join: VectorJoin,
    pub miter_limit: f32,
    /// Set (non-zero): colour runs from `color` to `color_end` along the path.
    pub color_end: Color,
    /// Draw only this part of the length (0..1); closed paths wrap.
    pub trim_start: f32,
    /// Animate 0 -> 1 to "draw on".
    pub trim_end: f32,
}

impl Default for Stroke {
    fn default() -> Self {
        Stroke {
            color: Color::rgba(255, 255, 255, 255),
            thickness: 2.0,
            cap: VectorCap::Round,
            join: VectorJoin::Round,
            miter_limit: 4.0,
            color_end: Color(0),
            trim_start: 0.0,
            trim_end: 1.0,
        }
    }
}

impl Stroke {
    pub fn new(color: Color, thickness: f32) -> Stroke { Stroke { color, thickness, ..Default::default() } }
    pub fn with(color: Color, thickness: f32, cap: VectorCap, join: VectorJoin) -> Stroke { Stroke { color, thickness, cap, join, ..Default::default() } }
}

#[inline]
fn vmin(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
#[inline]
fn vmax(a: f32, b: f32) -> f32 { if a > b { a } else { b } }

/// Segments an arc of `radius` needs over `angle` for a 0.25 px chord error.
fn arc_steps(radius: f32, angle: f32) -> i32 {
    let tol = 0.25f32;
    if radius <= tol { return if angle > 0.0 { 2 } else { 1 }; }
    let da = 2.0 * (1.0 - tol / radius).acos();
    let n = (angle.abs() / if da > 1e-3 { da } else { 1e-3 }).ceil() as i32;
    n.clamp(1, 256)
}

fn lerp_col(a: u32, b: u32, t: f32) -> u32 {
    if t <= 0.0 { return a; }
    if t >= 1.0 { return b; }
    let mut out = 0u32;
    let mut shift = 0;
    while shift < 32 {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        out |= ((ca + (cb - ca) * t + 0.5) as u32) << shift;
        shift += 8;
    }
    out
}

#[inline]
fn scale_alpha(c: u32, k: f32) -> u32 {
    let a = (((c >> 24) & 0xFF) as f32 * k + 0.5) as u32;
    (c & !0xFF00_0000) | ((if a > 255 { 255 } else { a }) << 24)
}

#[derive(Clone, Copy, Default)]
struct Sec {
    /// Left fringe, left solid, right solid, right fringe.
    lf: Vec2,
    ls: Vec2,
    rs: Vec2,
    rf: Vec2,
    /// Colour parameter 0..1.
    u: f32,
    /// Every rail transparent (butt/square end fringe).
    clear: bool,
    /// The bend here may be tighter than the offset: +1 on the left rails, -1 the right.
    fold: i8,
}

/// Remove consecutive duplicates (and a closing repeat of the first point).
fn clean(inp: &[Vec2], closed: bool, out: &mut Vec<Vec2>) -> usize {
    out.clear();
    for &p in inp {
        if let Some(&last) = out.last() {
            let d = vsub(p, last);
            if d.x * d.x + d.y * d.y < 1e-8 { continue; }
        }
        out.push(p);
    }
    if closed {
        while out.len() > 2 {
            let d = vsub(*out.last().expect("point"), out[0]);
            if d.x * d.x + d.y * d.y < 1e-8 { out.pop(); } else { break; }
        }
    }
    out.len()
}

fn poly_length(p: &[Vec2], closed: bool) -> f32 {
    let n = p.len();
    let mut l = 0.0f32;
    for i in 0..n.saturating_sub(1) { l += vlen(vsub(p[i + 1], p[i])); }
    if closed && n > 2 { l += vlen(vsub(p[0], p[n - 1])); }
    l
}

/// Append the part of the path between distances d0 and d1. Closed paths
/// wrap, so d0 may be negative and d1 may exceed the length.
fn extract_range(p: &[Vec2], closed: bool, mut d0: f32, mut d1: f32, out: &mut Vec<Vec2>) {
    out.clear();
    let n = p.len();
    if n < 2 || d1 <= d0 { return; }
    let l = poly_length(p, closed);
    if l <= 0.0 { return; }
    let segs = if closed { n } else { n - 1 };
    if closed {
        let span = vmin(d1 - d0, l);
        d0 %= l;
        if d0 < 0.0 { d0 += l; }
        d1 = d0 + span;
    } else {
        d0 = vmax(0.0, d0);
        d1 = vmin(l, d1);
        if d1 <= d0 { return; }
    }
    let mut acc = 0.0f32;
    let mut started = false;
    for _lap in 0..(if closed { 2 } else { 1 }) {
        for i in 0..segs {
            let (a, b) = (p[i], p[(i + 1) % n]);
            let sl = vlen(vsub(b, a));
            let (s0, s1) = (acc, acc + sl);
            acc = s1;
            if sl <= 0.0 { continue; }
            if !started {
                if d0 > s1 { continue; }
                out.push(vlerp(a, b, (d0 - s0) / sl));
                started = true;
            }
            if d1 <= s1 {
                out.push(vlerp(a, b, (d1 - s0) / sl));
                return;
            }
            out.push(b);
        }
    }
}

/// Adaptive flattening of a cubic into `out` (excluding p0).
pub(crate) fn flatten_cubic(out: &mut Vec<Vec2>, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, tol: f32, level: i32) {
    let (dx, dy) = (p3.x - p0.x, p3.y - p0.y);
    let d2 = ((p1.x - p3.x) * dy - (p1.y - p3.y) * dx).abs();
    let d3 = ((p2.x - p3.x) * dy - (p2.y - p3.y) * dx).abs();
    if (d2 + d3) * (d2 + d3) < tol * tol * (dx * dx + dy * dy) || level > 12 {
        out.push(p3);
        return;
    }
    let (p01, p12, p23) = (vlerp(p0, p1, 0.5), vlerp(p1, p2, 0.5), vlerp(p2, p3, 0.5));
    let (p012, p123) = (vlerp(p01, p12, 0.5), vlerp(p12, p23, 0.5));
    let m = vlerp(p012, p123, 0.5);
    flatten_cubic(out, p0, p01, p012, m, tol, level + 1);
    flatten_cubic(out, m, p123, p23, p3, tol, level + 1);
}

pub(crate) fn flatten_quad(out: &mut Vec<Vec2>, p0: Vec2, p1: Vec2, p2: Vec2, tol: f32) {
    let (c1, c2) = (vlerp(p0, p1, 2.0 / 3.0), vlerp(p2, p1, 2.0 / 3.0));
    flatten_cubic(out, p0, c1, c2, p2, tol, 0);
}

// -- The stroker -------------------------------------------------------------

struct Stroker<'a> {
    s: &'a Stroke,
    aa: bool,
    fringe: f32,
    hw: f32,
    o_s: f32,
    o_f: f32,
    alpha_k: f32,
    secs: Vec<Sec>,
    /// The join being pushed may fold its inner offset.
    folding: bool,
    any_fold: bool,
}

impl Stroker<'_> {
    fn straight(&mut self, p: Vec2, n: Vec2, u: f32, clear: bool) {
        self.secs.push(Sec {
            lf: vadd(p, vmul(n, self.o_f)),
            ls: vadd(p, vmul(n, self.o_s)),
            rs: vsub(p, vmul(n, self.o_s)),
            rf: vsub(p, vmul(n, self.o_f)),
            u,
            clear,
            fold: 0,
        });
    }

    fn push(&mut self, inner_s: Vec2, inner_f: Vec2, outer_s: Vec2, outer_f: Vec2, inner_left: bool, u: f32) {
        let mut q = Sec { u, clear: false, fold: if self.folding { if inner_left { 1 } else { -1 } } else { 0 }, ..Default::default() };
        if inner_left {
            q.lf = inner_f;
            q.ls = inner_s;
            q.rs = outer_s;
            q.rf = outer_f;
        } else {
            q.lf = outer_f;
            q.ls = outer_s;
            q.rs = inner_s;
            q.rf = inner_f;
        }
        self.secs.push(q);
    }

    fn cap_start(&mut self, p: Vec2, d: Vec2, n: Vec2) {
        if self.s.cap == VectorCap::Round {
            let k_n = arc_steps(self.o_f, K_PI * 0.5) + 1;
            for k in 0..=k_n {
                let b = K_PI * 0.5 * (1.0 - k as f32 / k_n as f32);
                let (c, sn) = (b.cos(), b.sin());
                let l = vsub(vmul(n, c), vmul(d, sn));
                let r = vsub(vmul(n, -c), vmul(d, sn));
                self.secs.push(Sec {
                    lf: vadd(p, vmul(l, self.o_f)),
                    ls: vadd(p, vmul(l, self.o_s)),
                    rs: vadd(p, vmul(r, self.o_s)),
                    rf: vadd(p, vmul(r, self.o_f)),
                    u: 0.0,
                    clear: false,
                    fold: 0,
                });
            }
            return;
        }
        let ext = if self.s.cap == VectorCap::Square { self.hw } else { 0.0 };
        if self.aa { self.straight(vsub(p, vmul(d, ext + self.fringe)), n, 0.0, true); }
        self.straight(vsub(p, vmul(d, ext)), n, 0.0, false);
    }

    fn cap_end(&mut self, p: Vec2, d: Vec2, n: Vec2) {
        if self.s.cap == VectorCap::Round {
            let k_n = arc_steps(self.o_f, K_PI * 0.5) + 1;
            for k in 0..=k_n {
                let b = K_PI * 0.5 * (k as f32 / k_n as f32);
                let (c, sn) = (b.cos(), b.sin());
                let l = vadd(vmul(n, c), vmul(d, sn));
                let r = vadd(vmul(n, -c), vmul(d, sn));
                self.secs.push(Sec {
                    lf: vadd(p, vmul(l, self.o_f)),
                    ls: vadd(p, vmul(l, self.o_s)),
                    rs: vadd(p, vmul(r, self.o_s)),
                    rf: vadd(p, vmul(r, self.o_f)),
                    u: 1.0,
                    clear: false,
                    fold: 0,
                });
            }
            return;
        }
        let ext = if self.s.cap == VectorCap::Square { self.hw } else { 0.0 };
        self.straight(vadd(p, vmul(d, ext)), n, 1.0, false);
        if self.aa { self.straight(vadd(p, vmul(d, ext + self.fringe)), n, 1.0, true); }
    }

    fn join(&mut self, p: Vec2, da: Vec2, na: Vec2, db: Vec2, nb: Vec2, len_a: f32, len_b: f32, u: f32) {
        let cr = vcross(da, db);
        let dt = vdot(da, db);
        // Straight through (the threshold covers f32 noise far from the origin).
        if cr.abs() < 1e-3 && dt > 0.0 {
            self.straight(p, na, u, false);
            return;
        }
        // The offset on the inside of a bend folds back over itself when the bend is
        // tighter than the offset; unloop() cuts those folds out afterwards.
        let reach = 0.5 * (len_a + len_b);
        self.folding = self.o_s * K_PI > reach && self.o_s * dt.clamp(-1.0f32, 1.0).acos() > reach;
        self.any_fold = self.any_fold || self.folding;
        let inner_left = if cr.abs() < 1e-5 { true } else { cr > 0.0 };
        let sgn = if inner_left { 1.0f32 } else { -1.0 };
        let cos_t = vdot(na, nb);
        let denom = 1.0 + cos_t; // 1 + cos(turn)
        let m = if denom > 1e-4 { vmul(vadd(na, nb), 1.0 / denom) } else { Vec2::new(0.0, 0.0) };
        let half_tan = if denom > 1e-4 { (vmax(0.0, (1.0 - cos_t) / denom)).sqrt() } else { 1e6 };
        let limit = vmin(len_a, len_b);
        let inner = |o: f32| -> Vec2 {
            if denom <= 1e-4 { return p; } // a full reversal pinches to the point
            let proj = o * half_tan;
            let k = if proj > limit && proj > 0.0 { limit / proj } else { 1.0 };
            vadd(p, vmul(m, sgn * o * k))
        };
        let (is, inf) = (inner(self.o_s), inner(self.o_f));
        let a_dir = vmul(na, -sgn);
        let b_dir = vmul(nb, -sgn); // outer offset directions

        let mut join = self.s.join;
        if join == VectorJoin::Miter {
            let mlen = if denom > 1e-4 { vlen(m) } else { 1e9 };
            if mlen <= self.s.miter_limit {
                let (os, of) = (vadd(p, vmul(m, -sgn * self.o_s)), vadd(p, vmul(m, -sgn * self.o_f)));
                self.push(is, inf, os, of, inner_left, u);
                return;
            }
            join = VectorJoin::Bevel;
        }
        if join == VectorJoin::Bevel {
            let (os, of) = (vadd(p, vmul(a_dir, self.o_s)), vadd(p, vmul(a_dir, self.o_f)));
            self.push(is, inf, os, of, inner_left, u);
            let (os, of) = (vadd(p, vmul(b_dir, self.o_s)), vadd(p, vmul(b_dir, self.o_f)));
            self.push(is, inf, os, of, inner_left, u);
            return;
        }
        // Round: sweep the outer side from A to B.
        let theta = cos_t.clamp(-1.0f32, 1.0).acos();
        let k_n = arc_steps(self.o_f, theta);
        let sin_t = theta.sin();
        for k in 0..=k_n {
            let t = k as f32 / k_n as f32;
            let dir = if sin_t > 1e-4 {
                let (wa, wb) = (((1.0 - t) * theta).sin() / sin_t, (t * theta).sin() / sin_t);
                vadd(vmul(a_dir, wa), vmul(b_dir, wb))
            } else if cos_t < 0.0 {
                vadd(vmul(a_dir, (t * K_PI).cos()), vmul(da, (t * K_PI).sin())) // U-turn: round the front
            } else {
                a_dir // no turn to speak of
            };
            let (os, of) = (vadd(p, vmul(dir, self.o_s)), vadd(p, vmul(dir, self.o_f)));
            self.push(is, inf, os, of, inner_left, u);
        }
    }

    fn emit(&self, dl: &mut DrawList) {
        let q = &self.secs;
        if q.len() < 2 { return; }
        let uv = dl.white_uv();
        let s = self.s;
        let grad = s.color_end.0 != 0;
        let per: usize = if self.aa { 4 } else { 2 };
        let max_secs = 60000 / per;
        let mut start = 0usize;
        while start < q.len() - 1 {
            let end = if start + max_secs < q.len() { start + max_secs } else { q.len() }; // exclusive
            let count = end - start;
            if count < 2 { break; }
            let idx_count = (count - 1) * if self.aa { 18 } else { 6 };
            let base = dl.prim_reserve((count * per) as u32, idx_count as u32);
            for c in &q[start..end] {
                let solid = scale_alpha(if grad { lerp_col(s.color.0, s.color_end.0, c.u) } else { s.color.0 }, self.alpha_k);
                let clear = solid & !0xFF00_0000;
                let mid = if c.clear { clear } else { solid };
                if self.aa {
                    dl.prim_write_vtx(c.lf, uv, Color(clear));
                    dl.prim_write_vtx(c.ls, uv, Color(mid));
                    dl.prim_write_vtx(c.rs, uv, Color(mid));
                    dl.prim_write_vtx(c.rf, uv, Color(clear));
                } else {
                    dl.prim_write_vtx(c.ls, uv, Color(mid));
                    dl.prim_write_vtx(c.rs, uv, Color(mid));
                }
            }
            for j in 0..count - 1 {
                let v = base + (j * per) as DrawIdx;
                let w = v + per as DrawIdx;
                let bands = if self.aa { 3 } else { 1 };
                for b in 0..bands as DrawIdx {
                    dl.prim_write_idx(v + b);
                    dl.prim_write_idx(v + b + 1);
                    dl.prim_write_idx(w + b + 1);
                    dl.prim_write_idx(v + b);
                    dl.prim_write_idx(w + b + 1);
                    dl.prim_write_idx(w + b);
                }
            }
            if end == q.len() { break; }
            start += max_secs - 1;
        }
    }
}

#[inline]
fn rail_ref(q: &mut Sec, rail: i32) -> &mut Vec2 {
    match rail {
        0 => &mut q.lf,
        1 => &mut q.ls,
        2 => &mut q.rs,
        _ => &mut q.rf,
    }
}

fn segments_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<Vec2> {
    let (r, t) = (vsub(b, a), vsub(d, c));
    let den = vcross(r, t);
    if den.abs() < 1e-12 { return None; }
    let ca = vsub(c, a);
    let (u, v) = (vcross(ca, t) / den, vcross(ca, r) / den);
    // Strictly inside both: segments that only meet end to end do not cross.
    let e = 1e-4f32;
    if u <= e || u >= 1.0 - e || v <= e || v >= 1.0 - e { return None; }
    Some(vadd(a, vmul(r, u)))
}

/// Where a path bends tighter than the offset, that rail loops back across
/// itself; the loop is cut at the crossing so a translucent stroke covers each
/// pixel once. Only rails near a flagged join are searched; closed paths wrap.
fn unloop(q: &mut [Sec], rail: i32, closed: bool) {
    let n = q.len() as i32;
    if n < 4 { return; }
    let side: i8 = if rail < 2 { 1 } else { -1 }; // the rails this pass may cut: the inside of the turn
    let window = if closed { if n / 2 - 1 < 32 { n / 2 - 1 } else { 32 } } else { 32 };
    let idx = |i: i32| -> usize {
        let mut i = i % n;
        if i < 0 { i += n; }
        i as usize
    };
    let mut j = if closed { 0 } else { 1 };
    while j < n {
        if q[j as usize].fold != side {
            j += 1;
            continue;
        }
        // The loop has to contain the flagged join; the outermost crossing is cut.
        let (mut first, mut last) = (0i32, -1i32);
        let mut x = Vec2::ZERO;
        let a0 = if !closed && j - window < 0 { 0 } else { j - window };
        let b1 = if !closed && j + window > n - 2 { n - 2 } else { j + window };
        let mut a = a0;
        while a < j && last < 0 {
            let mut b = b1;
            let lo = if a + 2 > j { a + 2 } else { j };
            while b >= lo {
                let (pa, pa1) = (*rail_ref(&mut q[idx(a)], rail), *rail_ref(&mut q[idx(a + 1)], rail));
                let (pb, pb1) = (*rail_ref(&mut q[idx(b)], rail), *rail_ref(&mut q[idx(b + 1)], rail));
                if let Some(p) = segments_cross(pa, pa1, pb, pb1) {
                    x = p;
                    first = a + 1;
                    last = b;
                    break;
                }
                b -= 1;
            }
            a += 1;
        }
        if last < 0 {
            j += 1;
            continue;
        }
        for m in first..=last { *rail_ref(&mut q[idx(m)], rail) = x; }
        if last >= n { break; } // ran on past the end: the sections after j belonged to this loop
        j = last + 1;
    }
}

/// Stroke an already cleaned, already trimmed polyline.
fn stroke_core(dl: &mut DrawList, p: &[Vec2], mut closed: bool, s: &Stroke) {
    let n = p.len();
    if n < 1 { return; }
    let aa = dl.anti_aliased;
    let fringe = if aa { dl.fringe_scale } else { 0.0 };
    let hw = s.thickness * 0.5;
    let (mut alpha_k, o_s, o_f);
    alpha_k = 1.0;
    if aa {
        if s.thickness < fringe {
            // hairline: fade instead of thinning past a pixel
            alpha_k = s.thickness / fringe;
            o_s = 0.0;
            o_f = fringe * 0.5 + 0.25;
        } else {
            o_s = hw - fringe * 0.5;
            o_f = hw + fringe * 0.5;
        }
    } else {
        o_s = hw;
        o_f = hw;
    }
    if n == 1 {
        if s.cap == VectorCap::Round {
            dl.add_circle_filled(p[0], hw, s.color);
        } else if s.cap == VectorCap::Square {
            dl.add_rect_filled(vsub(p[0], Vec2::new(hw, hw)), vadd(p[0], Vec2::new(hw, hw)), s.color);
        }
        return;
    }
    if closed && n < 3 { closed = false; }
    let mut k = Stroker { s, aa, fringe, hw, o_s, o_f, alpha_k, secs: Vec::new(), folding: false, any_fold: false };
    let segs = if closed { n } else { n - 1 };
    let mut dirs = vec![Vec2::ZERO; segs];
    let mut nrms = vec![Vec2::ZERO; segs];
    let mut lens = vec![0.0f32; segs];
    let mut cum = vec![0.0f32; n + 1];
    for i in 0..segs {
        let d = vsub(p[(i + 1) % n], p[i]);
        let l = vlen(d);
        lens[i] = l;
        dirs[i] = if l > 0.0 { vmul(d, 1.0 / l) } else { Vec2::new(1.0, 0.0) };
        nrms[i] = Vec2::new(-dirs[i].y, dirs[i].x);
        cum[i + 1] = cum[i] + l;
    }
    let total = if cum[segs] > 0.0 { cum[segs] } else { 1.0 };
    if !closed {
        k.cap_start(p[0], dirs[0], nrms[0]);
        for i in 1..n - 1 { k.join(p[i], dirs[i - 1], nrms[i - 1], dirs[i], nrms[i], lens[i - 1], lens[i], cum[i] / total); }
        k.cap_end(p[n - 1], dirs[n - 2], nrms[n - 2]);
        if k.any_fold {
            for rail in 0..4 { unloop(&mut k.secs, rail, false); }
        }
    } else {
        for i in 0..n {
            let a = (i + n - 1) % n;
            k.join(p[i], dirs[a], nrms[a], dirs[i], nrms[i], lens[a], lens[i], cum[i] / total);
        }
        if k.any_fold {
            for rail in 0..4 { unloop(&mut k.secs, rail, true); }
        }
        let mut first = k.secs[0];
        first.u = 1.0;
        k.secs.push(first);
    }
    k.emit(dl);
}

fn is_trimmed(s: &Stroke) -> bool { s.trim_start > 0.0 || s.trim_end < 1.0 }

// -- Strokes -------------------------------------------------------------------

/// Strokes a polyline (`closed` joins the last point to the first).
pub fn stroke_path(dl: &mut DrawList, points: &[Vec2], s: &Stroke, closed: bool) {
    let points = &points[..points.len().min(1 << 24)];
    if points.is_empty() || s.thickness <= 0.0 { return; }
    if (s.color.0 & 0xFF00_0000) == 0 && (s.color_end.0 & 0xFF00_0000) == 0 { return; }
    let mut cl = Vec::with_capacity(points.len());
    let n = clean(points, closed, &mut cl);
    if n < 1 { return; }
    if n == 1 || !is_trimmed(s) {
        stroke_core(dl, &cl, closed && n > 2, s);
        return;
    }
    let l = poly_length(&cl, closed);
    if l <= 0.0 { return; }
    let (mut t0, mut t1) = (s.trim_start, s.trim_end);
    if !closed {
        t0 = vmax(0.0, t0);
        t1 = vmin(1.0, t1);
    }
    if t1 <= t0 { return; }
    if closed && t1 - t0 >= 1.0 {
        stroke_core(dl, &cl, true, s);
        return;
    }
    let mut trimmed = Vec::new();
    extract_range(&cl, closed, t0 * l, t1 * l, &mut trimmed);
    if !trimmed.is_empty() { stroke_core(dl, &trimmed, false, s); }
}

pub fn stroke_line(dl: &mut DrawList, a: Vec2, b: Vec2, s: &Stroke) { stroke_path(dl, &[a, b], s, false); }

/// Angles in radians, clockwise from +X (like `DrawList::path_arc_to`); `segments <= 0` = automatic.
pub fn stroke_arc(dl: &mut DrawList, centre: Vec2, radius: f32, a_min: f32, a_max: f32, s: &Stroke, mut segments: i32) {
    if radius <= 0.0 { return; }
    if segments <= 0 { segments = arc_steps(radius + s.thickness * 0.5, a_max - a_min) + 1; }
    let pts: Vec<Vec2> = (0..=segments)
        .map(|i| {
            let a = a_min + (a_max - a_min) * (i as f32 / segments as f32);
            Vec2::new(centre.x + a.cos() * radius, centre.y + a.sin() * radius)
        })
        .collect();
    stroke_path(dl, &pts, s, false);
}

/// A ring starting at 12 o'clock, clockwise (so a trimmed ring grows like a clock hand).
pub fn stroke_circle(dl: &mut DrawList, centre: Vec2, radius: f32, s: &Stroke, mut segments: i32) {
    if radius <= 0.0 { return; }
    if segments <= 0 { segments = arc_steps(radius + s.thickness * 0.5, K_PI * 2.0); }
    if segments < 8 { segments = 8; }
    let pts: Vec<Vec2> = (0..segments)
        .map(|i| {
            let a = -K_PI * 0.5 + i as f32 / segments as f32 * K_PI * 2.0;
            Vec2::new(centre.x + a.cos() * radius, centre.y + a.sin() * radius)
        })
        .collect();
    stroke_path(dl, &pts, s, true);
}

pub fn stroke_ellipse(dl: &mut DrawList, centre: Vec2, radius: Vec2, s: &Stroke, rotation: f32) {
    if radius.x <= 0.0 || radius.y <= 0.0 { return; }
    let mut segments = arc_steps(vmax(radius.x, radius.y) + s.thickness * 0.5, K_PI * 2.0);
    if segments < 8 { segments = 8; }
    let (cr, sr) = (rotation.cos(), rotation.sin());
    let pts: Vec<Vec2> = (0..segments)
        .map(|i| {
            let a = -K_PI * 0.5 + i as f32 / segments as f32 * K_PI * 2.0;
            let (x, y) = (a.cos() * radius.x, a.sin() * radius.y);
            Vec2::new(centre.x + x * cr - y * sr, centre.y + x * sr + y * cr)
        })
        .collect();
    stroke_path(dl, &pts, s, true);
}

/// Rounded rectangle outline (a trimmed one draws on from the middle of its top edge).
pub fn stroke_rect(dl: &mut DrawList, a: Vec2, b: Vec2, rounding: f32, s: &Stroke) {
    let mut pts = Vec::new();
    let (w, h) = (b.x - a.x, b.y - a.y);
    let r = vmax(0.0, vmin(rounding, vmin(w.abs(), h.abs()) * 0.5));
    if r <= 0.0 {
        pts.extend_from_slice(&[a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)]);
    } else {
        let cs = [Vec2::new(b.x - r, a.y + r), Vec2::new(b.x - r, b.y - r), Vec2::new(a.x + r, b.y - r), Vec2::new(a.x + r, a.y + r)];
        let steps = arc_steps(r + s.thickness * 0.5, K_PI * 0.5);
        pts.push(Vec2::new((a.x + b.x) * 0.5, a.y));
        for (c, centre) in cs.iter().enumerate() {
            let a0 = -K_PI * 0.5 + c as f32 * K_PI * 0.5;
            for i in 0..=steps {
                let ang = a0 + K_PI * 0.5 * i as f32 / steps as f32;
                pts.push(Vec2::new(centre.x + ang.cos() * r, centre.y + ang.sin() * r));
            }
        }
    }
    stroke_path(dl, &pts, s, true);
}

pub fn stroke_bezier_cubic(dl: &mut DrawList, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, s: &Stroke) {
    let mut pts = vec![p0];
    flatten_cubic(&mut pts, p0, p1, p2, p3, 0.2, 0);
    stroke_path(dl, &pts, s, false);
}

pub fn stroke_bezier_quadratic(dl: &mut DrawList, p0: Vec2, p1: Vec2, p2: Vec2, s: &Stroke) {
    let mut pts = vec![p0];
    flatten_quad(&mut pts, p0, p1, p2, 0.2);
    stroke_path(dl, &pts, s, false);
}

/// The filleted outline itself; returns the number of points written to `out`.
pub fn fillet_points(points: &[Vec2], radius: f32, closed: bool, out: &mut [Vec2]) -> usize {
    let count = points.len().min(1 << 24);
    let cap = out.len().min(1 << 24);
    if count < 1 || cap < 1 { return 0; }
    let mut n = 0usize;
    if radius <= 0.0 || count < 3 {
        for &p in points.iter().take(count) {
            if n >= cap { break; }
            out[n] = p;
            n += 1;
        }
        return n;
    }
    let (first, last) = if closed { (0, count) } else { (1, count - 1) };
    if !closed {
        out[n] = points[0];
        n += 1;
    }
    for i in first..last {
        let p = points[i];
        let a = points[(i + count - 1) % count];
        let b = points[(i + 1) % count];
        let (da, db) = (vnorm(vsub(a, p)), vnorm(vsub(b, p)));
        let d = vdot(da, db);
        let theta = d.clamp(-1.0f32, 1.0).acos();
        // A straight run or a fold-back has no corner to take off.
        if !theta.is_nan() && !(0.08..=K_PI - 0.08).contains(&theta) { // NaN takes the corner path, as in C++
            if n < cap {
                out[n] = p;
                n += 1;
            }
            continue;
        }
        // How far back along each edge the fillet starts, never past the middle of either.
        let mut back = radius / (theta * 0.5).tan();
        let room = vmin(vlen(vsub(a, p)), vlen(vsub(b, p))) * 0.5;
        if back > room { back = room; }
        let r = back * (theta * 0.5).tan();
        let s0 = vadd(p, vmul(da, back));
        let s1 = vadd(p, vmul(db, back));
        // The arc centre lies along the bisector, r / sin(theta/2) away from the corner.
        let bis = vnorm(vadd(da, db));
        let cc = vadd(p, vmul(bis, r / (theta * 0.5).sin()));
        let a0 = (s0.y - cc.y).atan2(s0.x - cc.x);
        let a1 = (s1.y - cc.y).atan2(s1.x - cc.x);
        let mut sweep = a1 - a0;
        while sweep > K_PI { sweep -= K_PI * 2.0; }
        while sweep < -K_PI { sweep += K_PI * 2.0; }
        let steps = 2 + arc_steps(r * 4.0, sweep.abs());
        let mut k = 0;
        while k <= steps && n < cap {
            let t = a0 + sweep * (k as f32 / steps as f32);
            out[n] = Vec2::new(cc.x + t.cos() * r, cc.y + t.sin() * r);
            n += 1;
            k += 1;
        }
    }
    if !closed && n < cap {
        out[n] = points[count - 1];
        n += 1;
    }
    n
}

/// A polyline whose corners are rounded by `radius` before stroking.
pub fn stroke_fillet(dl: &mut DrawList, points: &[Vec2], radius: f32, s: &Stroke, closed: bool) {
    let count = points.len().min(1 << 24);
    if count < 2 { return; }
    let cap = count * 40 + 4;
    let mut out = vec![Vec2::ZERO; cap];
    let n = fillet_points(points, radius, closed, &mut out);
    stroke_path(dl, &out[..n], s, closed);
}

/// A dashed run along a path; `offset` slides the pattern (animate it for marching ants).
pub fn stroke_dashed(dl: &mut DrawList, points: &[Vec2], dash: f32, gap: f32, s: &Stroke, closed: bool, offset: f32) {
    let points = &points[..points.len().min(1 << 24)];
    if points.len() < 2 || dash <= 0.0 { return; }
    let mut base = Vec::new();
    let n = clean(points, closed, &mut base);
    if n < 2 { return; }
    let l = poly_length(&base, closed);
    if l <= 0.0 { return; }
    if gap <= 0.0 {
        stroke_path(dl, &base, s, closed);
        return;
    }
    let period = dash + gap;
    let mut phase = offset % period;
    if phase < 0.0 { phase += period; }
    let mut piece = *s;
    piece.trim_start = 0.0;
    piece.trim_end = 1.0;
    let grad = s.color_end.0 != 0;
    let mut dashpts = Vec::new();
    let mut a = -phase;
    while a < l {
        let (mut d0, mut d1) = (a, a + dash);
        if !closed {
            d0 = vmax(0.0, d0);
            d1 = vmin(l, d1);
            if d1 <= d0 {
                a += period;
                continue;
            }
        }
        extract_range(&base, closed, d0, d1, &mut dashpts);
        if dashpts.len() >= 2 {
            if grad {
                let (u0, u1) = (vmax(0.0, d0) / l, vmin(l, d1) / l);
                piece.color = Color(lerp_col(s.color.0, s.color_end.0, u0));
                piece.color_end = Color(lerp_col(s.color.0, s.color_end.0, u1));
            }
            stroke_core(dl, &dashpts, false, &piece);
        }
        a += period;
    }
}

// -- Fills ---------------------------------------------------------------------

fn signed_area(p: &[Vec2]) -> f32 {
    let n = p.len();
    let mut a = 0.0f32;
    let mut j = n - 1;
    for i in 0..n {
        a += p[j].x * p[i].y - p[i].x * p[j].y;
        j = i;
    }
    a * 0.5
}

fn point_in_poly(pt: Vec2, p: &[Vec2]) -> bool {
    let n = p.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        if ((p[i].y > pt.y) != (p[j].y > pt.y)) && (pt.x < (p[j].x - p[i].x) * (pt.y - p[i].y) / (p[j].y - p[i].y) + p[i].x) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn point_in_tri(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = vcross(vsub(b, a), vsub(p, a));
    let d2 = vcross(vsub(c, b), vsub(p, b));
    let d3 = vcross(vsub(a, c), vsub(p, c));
    d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0
}

#[inline]
fn same_pt(a: Vec2, b: Vec2) -> bool { (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6 }

/// Index into `poly` of the vertex a bridge from hole point `m` can use.
fn find_bridge(pts: &[Vec2], poly: &[usize], m: Vec2) -> Option<usize> {
    let n = poly.len();
    let mut best_x = 1e30f32;
    let mut edge: Option<usize> = None;
    for i in 0..n {
        let (a, b) = (pts[poly[i]], pts[poly[(i + 1) % n]]);
        if (a.y <= m.y && b.y >= m.y) || (b.y <= m.y && a.y >= m.y) {
            if a.y == b.y { continue; }
            let x = a.x + (m.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if x >= m.x && x < best_x {
                best_x = x;
                edge = Some(i);
            }
        }
    }
    let edge = edge?;
    let (ia, ib) = (edge, (edge + 1) % n);
    let cand = if pts[poly[ia]].x > pts[poly[ib]].x { ia } else { ib };
    let ip = Vec2::new(best_x, m.y);
    let pp = pts[poly[cand]];
    // A vertex inside (m, I, P) would block the bridge: take the one closest in angle to +X.
    let (mut best_cos, mut best_d) = (-2.0f32, 1e30f32);
    let mut blocker: Option<usize> = None;
    for i in 0..n {
        if i == cand { continue; }
        let r = pts[poly[i]];
        if r.x < m.x { continue; }
        let inside = point_in_tri(r, m, ip, pp) || point_in_tri(r, m, pp, ip);
        if !inside { continue; }
        let d = vsub(r, m);
        let l = vlen(d);
        if l <= 0.0 { continue; }
        let c = d.x / l;
        if c > best_cos || (c == best_cos && l < best_d) {
            best_cos = c;
            best_d = l;
            blocker = Some(i);
        }
    }
    Some(blocker.unwrap_or(cand))
}

struct FillSet {
    pts: Vec<Vec2>,
    start: Vec<usize>,
    count: Vec<usize>,
    area: Vec<f32>,
    /// 1 = outer boundary, -1 = hole boundary, 0 = not a boundary.
    kind: Vec<i32>,
    /// Owning outer of a hole (-1 none, -2 consumed).
    owner: Vec<i32>,
}

fn emit_fill(dl: &mut DrawList, fs: &mut FillSet, col: u32) {
    let nc = fs.start.len();
    let aa = dl.anti_aliased;
    let fringe = if aa { dl.fringe_scale } else { 0.0 };
    let total_pts: usize = fs.count.iter().sum();
    if total_pts == 0 || total_pts > 20000 { return; }

    // Triangulate each outer with its holes merged in.
    let mut tris_all: Vec<usize> = Vec::new();
    for o in 0..nc {
        if fs.kind[o] != 1 { continue; }
        let mut poly: Vec<usize> = (0..fs.count[o]).map(|i| fs.start[o] + i).collect();
        // Holes owned by this outer, right-most first.
        loop {
            let (mut pick, mut px, mut pm) = (usize::MAX, -1e30f32, 0usize);
            for h in 0..nc {
                if fs.kind[h] != -1 || fs.owner[h] != o as i32 { continue; }
                for i in 0..fs.count[h] {
                    let q = fs.pts[fs.start[h] + i];
                    if q.x > px {
                        px = q.x;
                        pick = h;
                        pm = fs.start[h] + i;
                    }
                }
            }
            if pick == usize::MAX { break; }
            fs.owner[pick] = -2; // consumed
            let Some(bi) = find_bridge(&fs.pts, &poly, fs.pts[pm]) else { continue };
            let mut merged: Vec<usize> = Vec::with_capacity(poly.len() + fs.count[pick] + 2);
            merged.extend_from_slice(&poly[..=bi]);
            let (hs, hn) = (fs.start[pick], fs.count[pick]);
            let hm = pm - hs;
            for k in 0..=hn { merged.push(hs + (hm + k) % hn); }
            merged.push(poly[bi]);
            merged.extend_from_slice(&poly[bi + 1..]);
            poly = merged;
        }
        // Ear clipping over a doubly linked ring.
        let m = poly.len();
        let mut prev: Vec<usize> = (0..m).map(|i| (i + m - 1) % m).collect();
        let mut next: Vec<usize> = (0..m).map(|i| (i + 1) % m).collect();
        let (mut remaining, mut cur, mut guard) = (m, 0usize, 0usize);
        while remaining > 3 && guard < m * m + 16 {
            guard += 1;
            let (ip, inn) = (prev[cur], next[cur]);
            let (a, b, c) = (fs.pts[poly[ip]], fs.pts[poly[cur]], fs.pts[poly[inn]]);
            let cv = vcross(vsub(b, a), vsub(c, b));
            let mut ear = cv > 1e-9;
            if ear {
                let mut j = next[inn];
                while j != ip {
                    let q = fs.pts[poly[j]];
                    if !(same_pt(q, a) || same_pt(q, b) || same_pt(q, c)) && point_in_tri(q, a, b, c) {
                        ear = false;
                        break;
                    }
                    j = next[j];
                }
            }
            if !ear && guard > remaining * 2 + 8 && cv.abs() <= 1e-9 { ear = true; } // drop degenerate spikes
            if !ear && guard > remaining * 4 + 16 { ear = cv >= 0.0; } // last resort: any non-reflex
            if ear {
                if cv.abs() > 1e-9 {
                    tris_all.push(poly[ip]);
                    tris_all.push(poly[cur]);
                    tris_all.push(poly[inn]);
                }
                next[ip] = inn;
                prev[inn] = ip;
                remaining -= 1;
                cur = inn;
                guard = 0;
            } else {
                cur = inn;
            }
        }
        if remaining == 3 {
            let (ip, inn) = (prev[cur], next[cur]);
            tris_all.push(poly[ip]);
            tris_all.push(poly[cur]);
            tris_all.push(poly[inn]);
        }
    }

    // Fringe: every boundary contour gets a band outward (away from the fill).
    let (mut fringe_vtx, mut fringe_idx) = (0usize, 0usize);
    if aa {
        for c in 0..nc {
            if fs.kind[c] != 0 {
                fringe_vtx += fs.count[c];
                fringe_idx += fs.count[c] * 6;
            }
        }
    }
    let uv = dl.white_uv();
    let base = dl.prim_reserve((total_pts + fringe_vtx) as u32, (tris_all.len() + fringe_idx) as u32);
    for &p in &fs.pts[..total_pts] { dl.prim_write_vtx(p, uv, Color(col)); }
    for &t in &tris_all { dl.prim_write_idx(base + t as DrawIdx); }
    if aa {
        let clear = col & !0xFF00_0000;
        let mut fb = total_pts;
        for c in 0..nc {
            if fs.kind[c] == 0 { continue; }
            let (s0, cn) = (fs.start[c], fs.count[c]);
            for i in 0..cn {
                let p0 = fs.pts[s0 + (i + cn - 1) % cn];
                let p1 = fs.pts[s0 + i];
                let p2 = fs.pts[s0 + (i + 1) % cn];
                let (d0, d1) = (vnorm(vsub(p1, p0)), vnorm(vsub(p2, p1)));
                let (n0, n1) = (Vec2::new(d0.y, -d0.x), Vec2::new(d1.y, -d1.x)); // away from the fill
                let mut nm = vadd(n0, n1);
                let dd = 1.0 + vdot(n0, n1);
                nm = if dd > 1e-3 { vmul(nm, 1.0 / dd) } else { n0 };
                let l = vlen(nm);
                if l > 3.0 { nm = vmul(nm, 3.0 / l); }
                dl.prim_write_vtx(vadd(p1, vmul(nm, fringe)), uv, Color(clear));
            }
            for i in 0..cn {
                let j = (i + 1) % cn;
                let (a, b) = (base + (s0 + i) as DrawIdx, base + (s0 + j) as DrawIdx);
                let (fa, fbv) = (base + (fb + i) as DrawIdx, base + (fb + j) as DrawIdx);
                dl.prim_write_idx(a);
                dl.prim_write_idx(b);
                dl.prim_write_idx(fbv);
                dl.prim_write_idx(a);
                dl.prim_write_idx(fbv);
                dl.prim_write_idx(fa);
            }
            fb += cn;
        }
    }
}

/// Several contours filled together; nested contours become holes. Anti-aliased.
pub fn fill_contours(dl: &mut DrawList, contours: &[&[Vec2]], col: Color, rule: FillRule) {
    if contours.is_empty() || contours.len() > 4096 || (col.0 & 0xFF00_0000) == 0 { return; }
    let mut fs = FillSet { pts: Vec::new(), start: Vec::new(), count: Vec::new(), area: Vec::new(), kind: Vec::new(), owner: Vec::new() };
    let mut cl = Vec::new();
    for c in contours {
        let c = &c[..c.len().min(1 << 24)];
        let n = clean(c, true, &mut cl);
        if n < 3 { continue; }
        let area = signed_area(&cl);
        if area.abs() < 1e-6 { continue; }
        fs.start.push(fs.pts.len());
        fs.count.push(n);
        fs.area.push(area);
        fs.pts.extend_from_slice(&cl);
    }
    let nc = fs.start.len();
    if nc == 0 { return; }
    fs.kind = vec![0; nc];
    fs.owner = vec![-1; nc];
    // Winding just inside and just outside every contour decides what it bounds.
    for c in 0..nc {
        let probe = fs.pts[fs.start[c]];
        let (mut wind, mut depth) = (0i32, 0i32);
        for o in 0..nc {
            if o == c { continue; }
            if point_in_poly(probe, &fs.pts[fs.start[o]..fs.start[o] + fs.count[o]]) {
                wind += if fs.area[o] > 0.0 { 1 } else { -1 };
                depth += 1;
            }
        }
        let own = if fs.area[c] > 0.0 { 1 } else { -1 };
        let (inside, outside) = if rule == FillRule::EvenOdd { (((depth + 1) & 1) != 0, (depth & 1) != 0) } else { ((wind + own) != 0, wind != 0) };
        fs.kind[c] = if inside && !outside { 1 } else if !inside && outside { -1 } else { 0 };
    }
    // Orient: outers positive (clockwise on screen), holes negative.
    for c in 0..nc {
        if fs.kind[c] == 0 { continue; }
        let want_pos = fs.kind[c] == 1;
        if (fs.area[c] > 0.0) != want_pos {
            let (s, n) = (fs.start[c], fs.count[c]);
            fs.pts[s..s + n].reverse();
            fs.area[c] = -fs.area[c];
        }
    }
    // Every hole belongs to the smallest outer that contains it.
    for h in 0..nc {
        fs.owner[h] = -1;
        if fs.kind[h] != -1 { continue; }
        let mut best = 1e30f32;
        let probe = fs.pts[fs.start[h]];
        for o in 0..nc {
            if fs.kind[o] != 1 { continue; }
            if fs.area[o].abs() < best && point_in_poly(probe, &fs.pts[fs.start[o]..fs.start[o] + fs.count[o]]) {
                best = fs.area[o].abs();
                fs.owner[h] = o as i32;
            }
        }
    }
    emit_fill(dl, &mut fs, col.0);
}

/// A simple polygon (concave allowed, any winding), anti-aliased.
pub fn fill_path(dl: &mut DrawList, points: &[Vec2], col: Color) {
    if points.len() < 3 { return; }
    fill_contours(dl, &[points], col, FillRule::NonZero);
}

// -- Measuring -------------------------------------------------------------------

/// Length of a polyline.
pub fn path_length(points: &[Vec2], closed: bool) -> f32 {
    if points.len() < 2 { return 0.0; }
    poly_length(&points[..points.len().min(1 << 24)], closed)
}

/// The point `distance` along the path (clamped; closed paths wrap) and the direction there.
pub fn point_at_length(points: &[Vec2], mut distance: f32, closed: bool) -> (Vec2, Vec2) {
    let count = points.len().min(1 << 24);
    if count < 1 { return (Vec2::ZERO, Vec2::ZERO); }
    if count == 1 { return (points[0], Vec2::new(1.0, 0.0)); }
    let points = &points[..count];
    let l = poly_length(points, closed);
    if closed && l > 0.0 {
        distance %= l;
        if distance < 0.0 { distance += l; }
    }
    distance = vmax(0.0, vmin(l, distance));
    let segs = if closed { count } else { count - 1 };
    let mut acc = 0.0f32;
    for i in 0..segs {
        let (a, b) = (points[i], points[(i + 1) % count]);
        let sl = vlen(vsub(b, a));
        if acc + sl >= distance && sl > 0.0 { return (vlerp(a, b, (distance - acc) / sl), vmul(vsub(b, a), 1.0 / sl)); }
        acc += sl;
    }
    let dir = vnorm(vsub(points[count - 1], points[count - 2]));
    (if closed { points[0] } else { points[count - 1] }, dir)
}

// -- Treatments ------------------------------------------------------------------

/// A stroke with a soft light around it.
pub fn glow_path(dl: &mut DrawList, points: &[Vec2], s: &Stroke, glow_color: Color, spread: f32, passes: i32, closed: bool) {
    if points.len() < 2 || passes < 1 || spread <= 0.0 { return; }
    let base_a = ((glow_color.0 >> 24) & 0xFF) as f32 / 255.0;
    let mut i = passes;
    while i >= 1 {
        let k = i as f32 / passes as f32;
        let mut pass = *s;
        pass.color_end = Color(0);
        pass.thickness = s.thickness + spread * 2.0 * k;
        // Wider passes are fainter, so the falloff reads as light rather than as rings.
        let a = base_a * 0.30 * (1.0 - k) + base_a * 0.06;
        pass.color = Color((glow_color.0 & !0xFF00_0000) | (((a * 255.0 + 0.5) as u32) << 24));
        stroke_path(dl, points, &pass, closed);
        i -= 1;
    }
    stroke_path(dl, points, s, closed);
}

/// `a` to `b` by `t`, per channel (sRGB). See `anim::motion::mix_color` for OKLab.
pub fn mix_color_rgb(a: Color, b: Color, t: f32) -> Color { Color(lerp_col(a.0, b.0, t)) }

impl Context {
    /// A smooth 0..1 rise and fall at `hz`, never below `floor_value` (reads the anim clock).
    ///
    /// Uses `hz = 1.0`, `floor_value = 0.0`; [`breathe_with`](Self::breathe_with) takes every argument.
    pub fn breathe(&mut self) -> f32 { self.breathe_with(1.0, 0.0) }
    /// [`breathe`](Self::breathe) with every argument.
    ///
    /// A smooth 0..1 rise and fall at `hz`, never below `floor_value` (reads the anim clock).
    pub fn breathe_with(&mut self, hz: f32, floor_value: f32) -> f32 {
        if hz.is_nan() || hz <= 0.0 { return 1.0; }
        let ph = self.anim().phase(1.0 / hz, 0.25, true); // offset so a held (reduced-motion) value is full brightness
        let w = 0.5 + 0.5 * (ph * K_PI * 2.0).sin();
        floor_value + (1.0 - floor_value) * w
    }

    /// A hue sweep at `hz`, as a colour (reads the anim clock).
    ///
    /// Uses `hz = 0.1`, `saturation = 0.7`, `value = 1.0`, `alpha = 1.0`; [`hue_cycle_with`](Self::hue_cycle_with) takes every argument.
    pub fn hue_cycle(&mut self) -> Color { self.hue_cycle_with(0.1, 0.7, 1.0, 1.0) }
    /// [`hue_cycle`](Self::hue_cycle) with every argument.
    ///
    /// A hue sweep at `hz`, as a colour (reads the anim clock).
    pub fn hue_cycle_with(&mut self, hz: f32, saturation: f32, value: f32, alpha: f32) -> Color {
        let h = if hz > 0.0 { self.anim().phase(1.0 / hz, 0.0, true) } else { 0.0 };
        let (r, g, b) = color_convert_hsv_to_rgb(h, saturation, value);
        Color::from_float(r, g, b, alpha)
    }
}

// -- VectorPath --------------------------------------------------------------------

/// A reusable path of contours (lines, curves and arcs flattened as they are
/// added). Reuse one across frames to avoid allocating. (1.x VanPath, `VgVectorPath`)
#[derive(Clone, Debug, PartialEq)]
pub struct VectorPath {
    /// Every contour's points, back to back.
    pub points: Vec<Vec2>,
    /// Index into points where each contour begins.
    pub starts: Vec<i32>,
    /// Per contour.
    pub closed_flags: Vec<u8>,
    /// Curve flattening error, in path units.
    pub tolerance: f32,
    open: bool,
}

impl Default for VectorPath {
    fn default() -> Self { VectorPath { points: Vec::new(), starts: Vec::new(), closed_flags: Vec::new(), tolerance: 0.25, open: false } }
}

impl VectorPath {
    pub fn new() -> VectorPath { VectorPath::default() }

    fn current(&self) -> Vec2 { self.points.last().copied().unwrap_or(Vec2::new(0.0, 0.0)) }

    pub fn clear(&mut self) {
        self.points.clear();
        self.starts.clear();
        self.closed_flags.clear();
        self.open = false;
    }

    pub fn move_to(&mut self, p: Vec2) -> &mut VectorPath {
        self.starts.push(self.points.len() as i32);
        self.closed_flags.push(0);
        self.points.push(p);
        self.open = true;
        self
    }

    pub fn line_to(&mut self, p: Vec2) -> &mut VectorPath {
        if !self.open {
            // After close() a new contour continues from where the closed one began.
            let from = match self.starts.last() { Some(&s) => self.points[s as usize], None => p };
            self.move_to(from);
            if from.x == p.x && from.y == p.y { return self; }
        }
        self.points.push(p);
        self
    }

    pub fn quad_to(&mut self, c: Vec2, p: Vec2) -> &mut VectorPath {
        if !self.open {
            let cur = self.current();
            self.line_to(cur);
        }
        let p0 = self.current();
        let tol = self.tolerance;
        flatten_quad(&mut self.points, p0, c, p, tol);
        self
    }

    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, p: Vec2) -> &mut VectorPath {
        if !self.open {
            let cur = self.current();
            self.line_to(cur);
        }
        let p0 = self.current();
        let tol = self.tolerance;
        flatten_cubic(&mut self.points, p0, c1, c2, p, tol, 0);
        self
    }

    /// Arc around `centre` from a0 to a1 (radians, clockwise from +X, y down).
    pub fn arc_to(&mut self, centre: Vec2, radius: f32, a0: f32, a1: f32) -> &mut VectorPath {
        let start = Vec2::new(centre.x + a0.cos() * radius, centre.y + a0.sin() * radius);
        if !self.open { self.move_to(start); } else { self.line_to(start); }
        let tol = if self.tolerance > 1e-4 { self.tolerance } else { 1e-4 };
        let mut steps = 1i32;
        if radius > tol {
            let da = 2.0 * (1.0 - tol / radius).acos();
            steps = ((a1 - a0).abs() / if da > 1e-3 { da } else { 1e-3 }).ceil() as i32;
        }
        steps = steps.clamp(1, 512);
        for i in 1..=steps {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            self.points.push(Vec2::new(centre.x + a.cos() * radius, centre.y + a.sin() * radius));
        }
        self
    }

    /// SVG elliptical arc from the current point to `p`.
    pub fn svg_arc_to(&mut self, mut rx: f32, mut ry: f32, rot_deg: f32, large_arc: bool, sweep: bool, p: Vec2) -> &mut VectorPath {
        let p0 = self.current();
        if !self.open { self.move_to(p0); }
        rx = rx.abs();
        ry = ry.abs();
        if rx < 1e-6 || ry < 1e-6 || (p0.x == p.x && p0.y == p.y) { return self.line_to(p); }
        let phi = rot_deg * K_PI / 180.0;
        let (cp, sp) = (phi.cos(), phi.sin());
        let (dx, dy) = ((p0.x - p.x) * 0.5, (p0.y - p.y) * 0.5);
        let (x1, y1) = (cp * dx + sp * dy, -sp * dx + cp * dy);
        let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
        if lam > 1.0 {
            let s = lam.sqrt();
            rx *= s;
            ry *= s;
        }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
        let mut coef = if den > 0.0 { vmax(0.0, num / den).sqrt() } else { 0.0 };
        if large_arc == sweep { coef = -coef; }
        let (cx1, cy1) = (coef * (rx * y1 / ry), coef * -(ry * x1 / rx));
        let cx = cp * cx1 - sp * cy1 + (p0.x + p.x) * 0.5;
        let cy = sp * cx1 + cp * cy1 + (p0.y + p.y) * 0.5;
        let ang = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
            let d = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt();
            let mut c = if d > 0.0 { (ux * vx + uy * vy) / d } else { 1.0 };
            c = c.clamp(-1.0, 1.0);
            let a = c.acos();
            if (ux * vy - uy * vx) < 0.0 { -a } else { a }
        };
        let t1 = ang(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
        let mut dt = ang((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
        if !sweep && dt > 0.0 { dt -= K_PI * 2.0; }
        if sweep && dt < 0.0 { dt += K_PI * 2.0; }
        let tol = if self.tolerance > 1e-4 { self.tolerance } else { 1e-4 };
        let rmax = vmax(rx, ry);
        let mut steps = if rmax > tol { (dt.abs() / (2.0 * (1.0 - tol / rmax).acos())).ceil() as i32 } else { 1 };
        steps = steps.clamp(1, 512);
        for i in 1..=steps {
            let t = t1 + dt * i as f32 / steps as f32;
            let (ex, ey) = (rx * t.cos(), ry * t.sin());
            self.points.push(Vec2::new(cp * ex - sp * ey + cx, sp * ex + cp * ey + cy));
        }
        if let Some(last) = self.points.last_mut() { *last = p; }
        self
    }

    pub fn close(&mut self) -> &mut VectorPath {
        if self.open {
            if let Some(f) = self.closed_flags.last_mut() { *f = 1; }
        }
        self.open = false;
        self
    }

    pub fn rect(&mut self, a: Vec2, b: Vec2, rounding: f32) -> &mut VectorPath {
        let r = vmax(0.0, vmin(rounding, vmin((b.x - a.x).abs(), (b.y - a.y).abs()) * 0.5));
        if r <= 0.0 {
            self.move_to(a);
            self.line_to(Vec2::new(b.x, a.y));
            self.line_to(b);
            self.line_to(Vec2::new(a.x, b.y));
            return self.close();
        }
        self.move_to(Vec2::new(a.x + r, a.y));
        self.arc_to(Vec2::new(b.x - r, a.y + r), r, -K_PI * 0.5, 0.0);
        self.arc_to(Vec2::new(b.x - r, b.y - r), r, 0.0, K_PI * 0.5);
        self.arc_to(Vec2::new(a.x + r, b.y - r), r, K_PI * 0.5, K_PI);
        self.arc_to(Vec2::new(a.x + r, a.y + r), r, K_PI, K_PI * 1.5);
        self.close()
    }

    pub fn circle(&mut self, centre: Vec2, radius: f32) -> &mut VectorPath { self.ellipse(centre, Vec2::new(radius, radius)) }

    pub fn ellipse(&mut self, centre: Vec2, radius: Vec2) -> &mut VectorPath {
        let tol = if self.tolerance > 1e-4 { self.tolerance } else { 1e-4 };
        let rmax = vmax(radius.x, radius.y);
        let mut steps = if rmax > tol { (K_PI * 2.0 / (2.0 * (1.0 - tol / rmax).acos())).ceil() as i32 } else { 8 };
        steps = steps.clamp(8, 512);
        self.move_to(Vec2::new(centre.x, centre.y - radius.y));
        for i in 1..steps {
            let a = -K_PI * 0.5 + K_PI * 2.0 * i as f32 / steps as f32;
            self.points.push(Vec2::new(centre.x + a.cos() * radius.x, centre.y + a.sin() * radius.y));
        }
        self.close()
    }

    pub fn polygon(&mut self, pts: &[Vec2], closed: bool) -> &mut VectorPath {
        let count = pts.len().min(0x7FF_FFFF);
        if count < 1 { return self; }
        self.move_to(pts[0]);
        for &p in &pts[1..count] { self.line_to(p); }
        if closed { self.close(); } else { self.open = false; }
        self
    }

    /// p' = (a*x + c*y + e, b*x + d*y + f) for every point (SVG matrix order).
    pub fn transform(&mut self, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        for p in &mut self.points {
            let (x, y) = (p.x, p.y);
            *p = Vec2::new(a * x + c * y + e, b * x + d * y + f);
        }
    }
    pub fn translate(&mut self, t: Vec2) { self.transform(1.0, 0.0, 0.0, 1.0, t.x, t.y); }
    pub fn scale(&mut self, sx: f32, sy: f32) { self.transform(sx, 0.0, 0.0, sy, 0.0, 0.0); }

    pub fn contour_count(&self) -> i32 { self.starts.len() as i32 }
    pub fn contour_size(&self, i: i32) -> i32 {
        let i = i as usize;
        (if i + 1 < self.starts.len() { self.starts[i + 1] } else { self.points.len() as i32 }) - self.starts[i]
    }
    pub fn contour(&self, i: i32) -> &[Vec2] {
        let s = self.starts[i as usize] as usize;
        &self.points[s..s + self.contour_size(i) as usize]
    }
    pub fn length(&self) -> f32 {
        (0..self.starts.len() as i32).map(|i| poly_length(self.contour(i), self.closed_flags[i as usize] != 0)).sum()
    }
    pub fn empty(&self) -> bool { self.points.is_empty() }

    /// Stroke every contour (trim spans the whole path, contour by contour).
    pub fn stroke(&self, dl: &mut DrawList, s: &Stroke) {
        if self.points.is_empty() { return; }
        if !is_trimmed(s) {
            for i in 0..self.starts.len() as i32 { stroke_path(dl, self.contour(i), s, self.closed_flags[i as usize] != 0); }
            return;
        }
        // The trim runs across the whole path, contour after contour.
        let total = self.length();
        if total <= 0.0 { return; }
        let (t0, t1) = (vmax(0.0, s.trim_start) * total, vmin(1.0, s.trim_end) * total);
        let mut acc = 0.0f32;
        for i in 0..self.starts.len() as i32 {
            let closed = self.closed_flags[i as usize] != 0;
            let l = poly_length(self.contour(i), closed);
            let (c0, c1) = (acc, acc + l);
            acc = c1;
            if l <= 0.0 || t1 <= c0 || t0 >= c1 { continue; }
            let mut local = *s;
            local.trim_start = (vmax(t0, c0) - c0) / l;
            local.trim_end = (vmin(t1, c1) - c0) / l;
            if local.trim_start <= 0.0 && local.trim_end >= 1.0 {
                local.trim_start = 0.0;
                local.trim_end = 1.0;
            } else if closed && local.trim_end >= 1.0 {
                local.trim_end = 0.99999; // do not wrap past the seam
            }
            stroke_path(dl, self.contour(i), &local, closed);
        }
    }

    /// Fill the contours together, so inner contours become holes.
    pub fn fill(&self, dl: &mut DrawList, col: Color, rule: FillRule) {
        if self.points.is_empty() { return; }
        let contours: Vec<&[Vec2]> = (0..self.starts.len() as i32).map(|i| self.contour(i)).collect();
        fill_contours(dl, &contours, col, rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dl() -> DrawList {
        let mut d = DrawList::new();
        d.reset_for_new_frame();
        d
    }

    #[test]
    fn strokes_and_fills_emit_geometry() {
        let mut d = dl();
        stroke_line(&mut d, Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), &Stroke::default());
        assert!(d.vtx_count() > 8);
        let pts = [Vec2::new(0.0, 0.0), Vec2::new(50.0, 40.0), Vec2::new(100.0, 0.0), Vec2::new(60.0, 80.0)];
        for join in [VectorJoin::Miter, VectorJoin::Round, VectorJoin::Bevel] {
            for cap in [VectorCap::Butt, VectorCap::Round, VectorCap::Square] {
                stroke_path(&mut d, &pts, &Stroke::with(Color::rgba(255, 0, 0, 128), 6.0, cap, join), false);
            }
        }
        stroke_dashed(&mut d, &pts, 5.0, 3.0, &Stroke::default(), true, 1.0);
        let mut p = VectorPath::new();
        p.rect(Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0), 10.0);
        p.circle(Vec2::new(50.0, 50.0), 20.0);
        let before = d.idx_count();
        p.fill(&mut d, Color::rgba(0, 255, 0, 255), FillRule::EvenOdd);
        assert!(d.idx_count() > before);
        assert!((path_length(&[Vec2::ZERO, Vec2::new(3.0, 4.0)], false) - 5.0).abs() < 1e-6);
        let (pt, dir) = point_at_length(&[Vec2::ZERO, Vec2::new(10.0, 0.0)], 4.0, false);
        assert_eq!(pt, Vec2::new(4.0, 0.0));
        assert_eq!(dir, Vec2::new(1.0, 0.0));
    }

    #[test]
    fn fillet_and_arcs() {
        let pts = [Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)];
        let mut out = [Vec2::ZERO; 200];
        let n = fillet_points(&pts, 20.0, false, &mut out);
        assert!(n > 3);
        assert_eq!(out[0], pts[0]);
        assert_eq!(out[n - 1], pts[2]);
        let mut p = VectorPath::new();
        p.move_to(Vec2::new(0.0, 0.0));
        p.svg_arc_to(10.0, 10.0, 0.0, false, true, Vec2::new(20.0, 0.0));
        assert_eq!(*p.points.last().unwrap(), Vec2::new(20.0, 0.0));
        assert!(p.length() > 20.0);
    }
}
