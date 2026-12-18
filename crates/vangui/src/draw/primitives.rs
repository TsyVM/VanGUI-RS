//! Anti-aliased geometry (port of `src/draw/vg_primitives.vg`).
//!
//! Strokes: per-point miter normals (clamped) with a 1 px transparent fringe on
//! both sides; thin lines (<= 1 px) use 3 vertices per point, thick lines 4.
//! Fills: a solid core plus a 1 px fringe ring; concave fills use ear
//! clipping. Arc tessellation adapts to the radius (max error about 0.25 px).
//! Text: UTF-8, word wrap, clip culling and pixel snapping.
//!
//! The operation order is kept exactly as in C++ so the vertices are
//! bit-identical (the golden test compares them).

use super::draw_list::{DrawFlags, DrawList};
use crate::core::math::{bezier_cubic, bezier_quadratic, clampi, length, lerp, maxf, minf, HALF_PI, PI, TWO_PI};
use crate::core::types::{length_sq, Color, DrawIdx, TextureId, Vec2};
use crate::text::font::FontAtlas;
use crate::text::layout::{calc_word_wrap_position, line_height_of, utf8_decode, utf8_seq_len};

#[inline]
fn safe_normal(a: Vec2, b: Vec2) -> Vec2 {
    let mut d = b - a;
    let l2 = length_sq(d);
    if l2 > 0.0 { d *= 1.0 / l2.sqrt(); }
    Vec2::new(d.y, -d.x)
}

fn signed_area(p: &[Vec2]) -> f32 {
    let n = p.len();
    let mut a = 0.0f32;
    let mut j = n - 1;
    for i in 0..n {
        a += (p[j].x * p[i].y) - (p[i].x * p[j].y);
        j = i;
    }
    a * 0.5
}

impl DrawList {
    /// Segments for a full circle of this radius (12..512).
    pub fn calc_circle_segments(radius: f32) -> i32 {
        const MAX_ERROR: f32 = 0.25;
        if radius <= MAX_ERROR * 2.0 { return 12; }
        let n = PI / (1.0 - minf(MAX_ERROR, radius) / radius).acos();
        clampi(n.ceil() as i32, 12, 512)
    }

    // -----------------------------------------------------------------------
    // Path building
    // -----------------------------------------------------------------------

    pub fn path_clear(&mut self) { self.path.clear(); }
    pub fn path_line_to(&mut self, p: Vec2) { self.path.push(p); }
    pub fn path_line_to_merge_duplicate(&mut self, p: Vec2) {
        if self.path.last() != Some(&p) { self.path.push(p); }
    }

    /// Arc in twelfths of a circle (0 = +x, 3 = +y, 12 = full turn).
    pub fn path_arc_to_fast(&mut self, center: Vec2, radius: f32, a_min_of_12: i32, a_max_of_12: i32) {
        if radius.is_nan() || radius <= 0.0 || !radius.is_finite() {
            self.path.push(center);
            return;
        }
        let a_min = clampi(a_min_of_12, -48, 48);
        let a_max = clampi(a_max_of_12, -48, 48);
        let step = if a_max >= a_min { 1 } else { -1 };
        let mut a = a_min;
        loop {
            let ang = a as f32 * (TWO_PI / 12.0);
            self.path.push(Vec2::new(center.x + ang.cos() * radius, center.y + ang.sin() * radius));
            if a == a_max { break; }
            a += step;
        }
    }

    /// Arc from `a_min` to `a_max` radians (segments 0 = adaptive).
    ///
    /// Uses `segments = 0`; [`path_arc_to_with`](Self::path_arc_to_with) takes every argument.
    pub fn path_arc_to(&mut self, center: Vec2, radius: f32, a_min: f32, a_max: f32) { self.path_arc_to_with(center, radius, a_min, a_max, 0) }
    /// [`path_arc_to`](Self::path_arc_to) with every argument.
    ///
    /// Arc from `a_min` to `a_max` radians (segments 0 = adaptive).
    pub fn path_arc_to_with(&mut self, center: Vec2, radius: f32, a_min: f32, a_max: f32, mut segments: i32) {
        if radius <= 0.0 {
            self.path.push(center);
            return;
        }
        if segments <= 0 {
            let frac = (a_max - a_min).abs() / TWO_PI;
            segments = core::cmp::max(2, (Self::calc_circle_segments(radius) as f32 * frac).ceil() as i32);
        }
        self.path.reserve(segments as usize + 1);
        for i in 0..=segments {
            let a = a_min + (a_max - a_min) * (i as f32 / segments as f32);
            self.path.push(Vec2::new(center.x + a.cos() * radius, center.y + a.sin() * radius));
        }
    }

    /// Elliptical arc, rotated by `rot` radians.
    ///
    /// Uses `segments = 0`; [`path_elliptical_arc_to_with`](Self::path_elliptical_arc_to_with) takes every argument.
    pub fn path_elliptical_arc_to(&mut self, center: Vec2, radius: Vec2, rot: f32, a_min: f32, a_max: f32) { self.path_elliptical_arc_to_with(center, radius, rot, a_min, a_max, 0) }
    /// [`path_elliptical_arc_to`](Self::path_elliptical_arc_to) with every argument.
    ///
    /// Elliptical arc, rotated by `rot` radians.
    pub fn path_elliptical_arc_to_with(&mut self, center: Vec2, radius: Vec2, rot: f32, a_min: f32, a_max: f32, mut segments: i32) {
        if segments <= 0 {
            let frac = (a_max - a_min).abs() / TWO_PI;
            segments = core::cmp::max(2, (Self::calc_circle_segments(maxf(radius.x, radius.y)) as f32 * frac).ceil() as i32);
        }
        let (cr, sr) = (rot.cos(), rot.sin());
        for i in 0..=segments {
            let a = a_min + (a_max - a_min) * (i as f32 / segments as f32);
            let px = a.cos() * radius.x;
            let py = a.sin() * radius.y;
            self.path.push(Vec2::new(center.x + px * cr - py * sr, center.y + px * sr + py * cr));
        }
    }

    /// `path_bezier_cubic_to` with the default arguments.
    ///
    /// Uses `segments = 0`; [`path_bezier_cubic_to_with`](Self::path_bezier_cubic_to_with) takes every argument.
    pub fn path_bezier_cubic_to(&mut self, p1: Vec2, p2: Vec2, p3: Vec2) { self.path_bezier_cubic_to_with(p1, p2, p3, 0) }
    /// [`path_bezier_cubic_to`](Self::path_bezier_cubic_to) with every argument.
    pub fn path_bezier_cubic_to_with(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, mut segments: i32) {
        let p0 = self.path.last().copied().unwrap_or(p1);
        if segments <= 0 {
            let len = length(p1 - p0) + length(p2 - p1) + length(p3 - p2);
            segments = clampi((len / 6.0) as i32, 4, 64);
        }
        for i in 1..=segments {
            self.path.push(bezier_cubic(p0, p1, p2, p3, i as f32 / segments as f32));
        }
    }

    /// `path_bezier_quadratic_to` with the default arguments.
    ///
    /// Uses `segments = 0`; [`path_bezier_quadratic_to_with`](Self::path_bezier_quadratic_to_with) takes every argument.
    pub fn path_bezier_quadratic_to(&mut self, p1: Vec2, p2: Vec2) { self.path_bezier_quadratic_to_with(p1, p2, 0) }
    /// [`path_bezier_quadratic_to`](Self::path_bezier_quadratic_to) with every argument.
    pub fn path_bezier_quadratic_to_with(&mut self, p1: Vec2, p2: Vec2, mut segments: i32) {
        let p0 = self.path.last().copied().unwrap_or(p1);
        if segments <= 0 {
            let len = length(p1 - p0) + length(p2 - p1);
            segments = clampi((len / 6.0) as i32, 4, 48);
        }
        for i in 1..=segments {
            self.path.push(bezier_quadratic(p0, p1, p2, i as f32 / segments as f32));
        }
    }

    /// Rectangle path with optional per-corner rounding.
    ///
    /// Uses `rounding = 0.0`, `flags = DrawFlags::NONE`; [`path_rect_with`](Self::path_rect_with) takes every argument.
    pub fn path_rect(&mut self, a: Vec2, b: Vec2) { self.path_rect_with(a, b, 0.0, DrawFlags::NONE) }
    /// [`path_rect`](Self::path_rect) with every argument.
    ///
    /// Rectangle path with optional per-corner rounding.
    pub fn path_rect_with(&mut self, a: Vec2, b: Vec2, mut rounding: f32, mut flags: DrawFlags) {
        if !flags.intersects(DrawFlags::ROUND_CORNERS_MASK) { flags |= DrawFlags::ROUND_CORNERS_ALL; }
        if flags.intersects(DrawFlags::ROUND_CORNERS_NONE) { rounding = 0.0; }
        let max_r = minf((b.x - a.x).abs(), (b.y - a.y).abs()) * 0.5;
        rounding = minf(rounding, max_r);
        if rounding < 0.5 {
            self.path.push(a);
            self.path.push(Vec2::new(b.x, a.y));
            self.path.push(b);
            self.path.push(Vec2::new(a.x, b.y));
            return;
        }
        let tl = if flags.intersects(DrawFlags::ROUND_CORNERS_TOP_LEFT) { rounding } else { 0.0 };
        let tr = if flags.intersects(DrawFlags::ROUND_CORNERS_TOP_RIGHT) { rounding } else { 0.0 };
        let br = if flags.intersects(DrawFlags::ROUND_CORNERS_BOTTOM_RIGHT) { rounding } else { 0.0 };
        let bl = if flags.intersects(DrawFlags::ROUND_CORNERS_BOTTOM_LEFT) { rounding } else { 0.0 };
        self.path_arc_to(Vec2::new(a.x + tl, a.y + tl), tl, PI, PI * 1.5);
        self.path_arc_to(Vec2::new(b.x - tr, a.y + tr), tr, PI * 1.5, TWO_PI);
        self.path_arc_to(Vec2::new(b.x - br, b.y - br), br, 0.0, HALF_PI);
        self.path_arc_to(Vec2::new(a.x + bl, b.y - bl), bl, HALF_PI, PI);
    }

    /// `path_stroke` with the default arguments.
    ///
    /// Uses `thickness = 1.0`; [`path_stroke_with`](Self::path_stroke_with) takes every argument.
    pub fn path_stroke(&mut self, col: Color, closed: bool) { self.path_stroke_with(col, closed, 1.0) }
    /// [`path_stroke`](Self::path_stroke) with every argument.
    pub fn path_stroke_with(&mut self, col: Color, closed: bool, thickness: f32) {
        let pts = core::mem::take(&mut self.path);
        self.stroke_points(&pts, col, closed, thickness);
        self.path = pts;
        self.path.clear();
    }

    pub fn path_fill_convex(&mut self, col: Color) {
        let pts = core::mem::take(&mut self.path);
        self.fill_convex_points(&pts, col);
        self.path = pts;
        self.path.clear();
    }

    pub fn path_fill_concave(&mut self, col: Color) {
        let pts = core::mem::take(&mut self.path);
        self.fill_concave_points(&pts, col);
        self.path = pts;
        self.path.clear();
    }

    // -----------------------------------------------------------------------
    // Stroke tessellation
    // -----------------------------------------------------------------------

    pub(crate) fn stroke_points(&mut self, pts: &[Vec2], col: Color, closed: bool, thickness: f32) {
        let count = pts.len();
        if count < 2 || col.a() == 0 || thickness <= 0.0 { return; }
        let seg_count = if closed { count } else { count - 1 };
        let uv = self.white_uv;
        let transparent = col.with_alpha(0);
        let fringe = if self.aa_lines() { self.fringe_scale } else { 0.0 };

        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        scratch.resize(count * 2, Vec2::ZERO);
        {
            let (seg_n, pt_n) = scratch.split_at_mut(count);
            for i in 0..seg_count { seg_n[i] = safe_normal(pts[i], pts[(i + 1) % count]); }
            if !closed { seg_n[count - 1] = seg_n[count - 2]; }
            for i in 0..count {
                let n0 = if i == 0 { if closed { seg_n[count - 1] } else { seg_n[0] } } else { seg_n[i - 1] };
                let n1 = seg_n[i];
                let mut dm = (n0 + n1) * 0.5;
                let dmr2 = length_sq(dm);
                if dmr2 > 1e-6 { dm *= minf(1.0 / dmr2, 16.0); }
                pt_n[i] = dm;
            }
        }
        let pt_n = &scratch[count..];

        if !self.aa_lines() {
            let h = thickness * 0.5;
            let base = self.prim_reserve((count * 2) as u32, (seg_count * 6) as u32);
            for i in 0..count {
                self.prim_write_vtx(pts[i] + pt_n[i] * h, uv, col);
                self.prim_write_vtx(pts[i] - pt_n[i] * h, uv, col);
            }
            for i in 0..seg_count {
                let a = base + (i * 2) as DrawIdx;
                let b = base + (((i + 1) % count) * 2) as DrawIdx;
                self.prim_write_idx(a); self.prim_write_idx(a + 1); self.prim_write_idx(b + 1);
                self.prim_write_idx(a); self.prim_write_idx(b + 1); self.prim_write_idx(b);
            }
        } else if thickness <= 1.0 {
            let core = if thickness < 1.0 { col.with_alpha((col.a() as f32 * thickness) as u8) } else { col };
            let base = self.prim_reserve((count * 3) as u32, (seg_count * 12) as u32);
            for i in 0..count {
                self.prim_write_vtx(pts[i], uv, core);
                self.prim_write_vtx(pts[i] + pt_n[i] * fringe, uv, transparent);
                self.prim_write_vtx(pts[i] - pt_n[i] * fringe, uv, transparent);
            }
            for i in 0..seg_count {
                let a = base + (i * 3) as DrawIdx;
                let b = base + (((i + 1) % count) * 3) as DrawIdx;
                self.prim_write_idx(b); self.prim_write_idx(a); self.prim_write_idx(a + 2);
                self.prim_write_idx(a + 2); self.prim_write_idx(b + 2); self.prim_write_idx(b);
                self.prim_write_idx(b + 1); self.prim_write_idx(a + 1); self.prim_write_idx(a);
                self.prim_write_idx(a); self.prim_write_idx(b); self.prim_write_idx(b + 1);
            }
        } else {
            let h = (thickness - fringe) * 0.5;
            let base = self.prim_reserve((count * 4) as u32, (seg_count * 18) as u32);
            for i in 0..count {
                let n = pt_n[i];
                self.prim_write_vtx(pts[i] + n * (h + fringe), uv, transparent);
                self.prim_write_vtx(pts[i] + n * h, uv, col);
                self.prim_write_vtx(pts[i] - n * h, uv, col);
                self.prim_write_vtx(pts[i] - n * (h + fringe), uv, transparent);
            }
            for i in 0..seg_count {
                let a = base + (i * 4) as DrawIdx;
                let b = base + (((i + 1) % count) * 4) as DrawIdx;
                self.prim_write_idx(b + 1); self.prim_write_idx(a + 1); self.prim_write_idx(a + 2);
                self.prim_write_idx(a + 2); self.prim_write_idx(b + 2); self.prim_write_idx(b + 1);
                self.prim_write_idx(b + 1); self.prim_write_idx(b); self.prim_write_idx(a);
                self.prim_write_idx(a); self.prim_write_idx(a + 1); self.prim_write_idx(b + 1);
                self.prim_write_idx(a + 2); self.prim_write_idx(a + 3); self.prim_write_idx(b + 3);
                self.prim_write_idx(b + 3); self.prim_write_idx(b + 2); self.prim_write_idx(a + 2);
            }
        }
        self.scratch = scratch;
    }

    // -----------------------------------------------------------------------
    // Fill tessellation
    // -----------------------------------------------------------------------

    pub(crate) fn fill_convex_points(&mut self, pts: &[Vec2], col: Color) {
        let count = pts.len();
        if count < 3 || col.a() == 0 { return; }
        let uv = self.white_uv;
        if !self.aa_fill() {
            let base = self.prim_reserve(count as u32, ((count - 2) * 3) as u32);
            for &p in pts { self.prim_write_vtx(p, uv, col); }
            for i in 2..count {
                self.prim_write_idx(base);
                self.prim_write_idx(base + (i - 1) as DrawIdx);
                self.prim_write_idx(base + i as DrawIdx);
            }
            return;
        }
        let orient = if signed_area(pts) >= 0.0 { -1.0 } else { 1.0 };
        let fringe = self.fringe_scale;
        let transparent = col.with_alpha(0);
        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        scratch.resize(count, Vec2::ZERO);
        let mut i0 = count - 1;
        for i1 in 0..count {
            scratch[i0] = safe_normal(pts[i0], pts[i1]) * orient;
            i0 = i1;
        }
        let base = self.prim_reserve((count * 2) as u32, ((count - 2) * 3 + count * 6) as u32);
        let mut i0 = count - 1;
        for i1 in 0..count {
            let mut dm = (scratch[i0] + scratch[i1]) * 0.5;
            let dmr2 = length_sq(dm);
            if dmr2 > 1e-6 { dm *= minf(1.0 / dmr2, 16.0); }
            dm *= fringe * 0.5;
            self.prim_write_vtx(pts[i1] - dm, uv, col);
            self.prim_write_vtx(pts[i1] + dm, uv, transparent);
            i0 = i1;
        }
        for i in 2..count {
            self.prim_write_idx(base);
            self.prim_write_idx(base + ((i - 1) * 2) as DrawIdx);
            self.prim_write_idx(base + (i * 2) as DrawIdx);
        }
        let mut i0 = count - 1;
        for i1 in 0..count {
            let a = base + (i0 * 2) as DrawIdx;
            let b = base + (i1 * 2) as DrawIdx;
            self.prim_write_idx(b); self.prim_write_idx(a); self.prim_write_idx(a + 1);
            self.prim_write_idx(a + 1); self.prim_write_idx(b + 1); self.prim_write_idx(b);
            i0 = i1;
        }
        self.scratch = scratch;
    }

    /// Ear clipping (O(n²), fine for UI-sized polygons) plus an AA ring.
    pub(crate) fn fill_concave_points(&mut self, pts: &[Vec2], col: Color) {
        let count = pts.len();
        if count < 3 || col.a() == 0 { return; }
        if count == 3 {
            self.fill_convex_points(pts, col);
            return;
        }
        let ccw = signed_area(pts) > 0.0;
        let mut idx = core::mem::take(&mut self.scratch_idx);
        idx.clear();
        idx.extend(0..count as u32);

        let cross = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let inside = |p: Vec2, a: Vec2, b: Vec2, c: Vec2| {
            let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
            let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
            let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
            !(neg && pos)
        };

        let uv = self.white_uv;
        let base = self.prim_reserve(count as u32, ((count - 2) * 3) as u32);
        for &p in pts { self.prim_write_vtx(p, uv, col); }
        let mut n = count;
        let mut guard = 0usize;
        let mut written = 0usize;
        while n > 3 && guard < count * count {
            guard += 1;
            let mut ear_at = None;
            for i in 0..n {
                let ia = idx[(i + n - 1) % n];
                let ib = idx[i];
                let ic = idx[(i + 1) % n];
                let cz = cross(pts[ia as usize], pts[ib as usize], pts[ic as usize]);
                if if ccw { cz <= 0.0 } else { cz >= 0.0 } { continue; }
                let mut ear = true;
                for &ik in idx.iter().take(n) {
                    if !ear { break; }
                    if ik == ia || ik == ib || ik == ic { continue; }
                    if inside(pts[ik as usize], pts[ia as usize], pts[ib as usize], pts[ic as usize]) { ear = false; }
                }
                if !ear { continue; }
                ear_at = Some((i, ia, ib, ic));
                break;
            }
            let Some((i, ia, ib, ic)) = ear_at else { break };
            self.prim_write_idx(base + ia);
            self.prim_write_idx(base + ib);
            self.prim_write_idx(base + ic);
            written += 3;
            idx.remove(i);
            n -= 1;
        }
        if n == 3 {
            self.prim_write_idx(base + idx[0]);
            self.prim_write_idx(base + idx[1]);
            self.prim_write_idx(base + idx[2]);
            written += 3;
        }
        let expected = (count - 2) * 3;
        while written < expected {
            self.prim_write_idx(base);
            written += 1;
        }
        self.scratch_idx = idx;
        if self.aa_fill() {
            let mut ring: Vec<Vec2> = pts.to_vec();
            ring.push(pts[0]);
            self.stroke_points(&ring[..ring.len() - 1], col.with_alpha(col.a() / 2), true, 1.0);
        }
    }

    // -----------------------------------------------------------------------
    // High-level primitives
    // -----------------------------------------------------------------------

    /// Line (axis-aligned thin lines snap to pixel centres).
    ///
    /// Uses `thickness = 1.0`; [`add_line_with`](Self::add_line_with) takes every argument.
    pub fn add_line(&mut self, p1: Vec2, p2: Vec2, col: Color) { self.add_line_with(p1, p2, col, 1.0) }
    /// [`add_line`](Self::add_line) with every argument.
    ///
    /// Line (axis-aligned thin lines snap to pixel centres).
    pub fn add_line_with(&mut self, mut p1: Vec2, mut p2: Vec2, col: Color, thickness: f32) {
        if col.a() == 0 { return; }
        if thickness <= 1.0 && (p1.x == p2.x || p1.y == p2.y) {
            if p1.y == p2.y {
                p1.y = p1.y.floor() + 0.5;
                p2.y = p1.y;
            }
            if p1.x == p2.x {
                p1.x = p1.x.floor() + 0.5;
                p2.x = p1.x;
            }
        }
        self.stroke_points(&[p1, p2], col, false, thickness);
    }

    /// Pixel-aligned horizontal line.
    ///
    /// Uses `thickness = 1.0`; [`add_line_h_with`](Self::add_line_h_with) takes every argument.
    pub fn add_line_h(&mut self, x1: f32, x2: f32, y: f32, col: Color) { self.add_line_h_with(x1, x2, y, col, 1.0) }
    /// [`add_line_h`](Self::add_line_h) with every argument.
    ///
    /// Pixel-aligned horizontal line.
    pub fn add_line_h_with(&mut self, x1: f32, x2: f32, y: f32, col: Color, thickness: f32) {
        if col.a() == 0 || thickness.is_nan() || thickness <= 0.0 { return; }
        let y0 = y.floor();
        self.add_rect_filled(Vec2::new(minf(x1, x2), y0), Vec2::new(maxf(x1, x2), y0 + maxf(1.0, thickness.round())), col);
    }

    /// Pixel-aligned vertical line.
    ///
    /// Uses `thickness = 1.0`; [`add_line_v_with`](Self::add_line_v_with) takes every argument.
    pub fn add_line_v(&mut self, x: f32, y1: f32, y2: f32, col: Color) { self.add_line_v_with(x, y1, y2, col, 1.0) }
    /// [`add_line_v`](Self::add_line_v) with every argument.
    ///
    /// Pixel-aligned vertical line.
    pub fn add_line_v_with(&mut self, x: f32, y1: f32, y2: f32, col: Color, thickness: f32) {
        if col.a() == 0 || thickness.is_nan() || thickness <= 0.0 { return; }
        let x0 = x.floor();
        self.add_rect_filled(Vec2::new(x0, minf(y1, y2)), Vec2::new(x0 + maxf(1.0, thickness.round()), maxf(y1, y2)), col);
    }

    /// Rectangle outline, stroked inside the rectangle.
    ///
    /// Uses `rounding = 0.0`, `thickness = 1.0`, `flags = DrawFlags::NONE`; [`add_rect_with`](Self::add_rect_with) takes every argument.
    pub fn add_rect(&mut self, min: Vec2, max: Vec2, col: Color) { self.add_rect_with(min, max, col, 0.0, 1.0, DrawFlags::NONE) }
    /// [`add_rect`](Self::add_rect) with every argument.
    ///
    /// Rectangle outline, stroked inside the rectangle.
    pub fn add_rect_with(&mut self, min: Vec2, max: Vec2, col: Color, rounding: f32, thickness: f32, flags: DrawFlags) {
        if col.a() == 0 { return; }
        let h = if thickness <= 1.0 { 0.5 } else { 0.5 * thickness };
        self.path_clear();
        self.path_rect_with(min + Vec2::new(h, h), max - Vec2::new(h, h), maxf(0.0, rounding - h), flags);
        self.path_stroke_with(col, true, thickness);
    }

    /// `add_rect_filled` with the default arguments.
    ///
    /// Uses `rounding = 0.0`, `flags = DrawFlags::NONE`; [`add_rect_filled_with`](Self::add_rect_filled_with) takes every argument.
    pub fn add_rect_filled(&mut self, min: Vec2, max: Vec2, col: Color) { self.add_rect_filled_with(min, max, col, 0.0, DrawFlags::NONE) }
    /// [`add_rect_filled`](Self::add_rect_filled) with every argument.
    pub fn add_rect_filled_with(&mut self, min: Vec2, max: Vec2, col: Color, rounding: f32, flags: DrawFlags) {
        if col.a() == 0 || max.x <= min.x || max.y <= min.y { return; }
        if rounding < 0.5 || flags.intersects(DrawFlags::ROUND_CORNERS_NONE) {
            self.prim_reserve(4, 6);
            self.prim_rect(min, max, col);
            return;
        }
        self.path_clear();
        self.path_rect_with(min, max, rounding, flags);
        self.path_fill_convex(col);
    }

    pub fn add_rect_filled_multicolor(&mut self, min: Vec2, max: Vec2, tl: Color, tr: Color, br: Color, bl: Color) {
        if (tl.a() | tr.a() | br.a() | bl.a()) == 0 { return; }
        let uv = self.white_uv;
        let base = self.prim_reserve(4, 6);
        self.prim_write_vtx(min, uv, tl);
        self.prim_write_vtx(Vec2::new(max.x, min.y), uv, tr);
        self.prim_write_vtx(max, uv, br);
        self.prim_write_vtx(Vec2::new(min.x, max.y), uv, bl);
        self.prim_write_idx(base); self.prim_write_idx(base + 1); self.prim_write_idx(base + 2);
        self.prim_write_idx(base); self.prim_write_idx(base + 2); self.prim_write_idx(base + 3);
    }

    pub fn add_triangle_filled_multicolor(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, c1: Color, c2: Color, c3: Color) {
        if (c1.a() | c2.a() | c3.a()) == 0 { return; }
        let uv = self.white_uv;
        let base = self.prim_reserve(3, 3);
        self.prim_write_vtx(p1, uv, c1);
        self.prim_write_vtx(p2, uv, c2);
        self.prim_write_vtx(p3, uv, c3);
        self.prim_write_idx(base); self.prim_write_idx(base + 1); self.prim_write_idx(base + 2);
    }

    /// `add_quad` with the default arguments.
    ///
    /// Uses `thickness = 1.0`; [`add_quad_with`](Self::add_quad_with) takes every argument.
    pub fn add_quad(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color) { self.add_quad_with(p1, p2, p3, p4, col, 1.0) }
    /// [`add_quad`](Self::add_quad) with every argument.
    pub fn add_quad_with(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color, thickness: f32) {
        self.stroke_points(&[p1, p2, p3, p4], col, true, thickness);
    }
    pub fn add_quad_filled(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color) {
        self.fill_convex_points(&[p1, p2, p3, p4], col);
    }
    /// `add_triangle` with the default arguments.
    ///
    /// Uses `thickness = 1.0`; [`add_triangle_with`](Self::add_triangle_with) takes every argument.
    pub fn add_triangle(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, col: Color) { self.add_triangle_with(p1, p2, p3, col, 1.0) }
    /// [`add_triangle`](Self::add_triangle) with every argument.
    pub fn add_triangle_with(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, col: Color, thickness: f32) {
        self.stroke_points(&[p1, p2, p3], col, true, thickness);
    }
    pub fn add_triangle_filled(&mut self, p1: Vec2, p2: Vec2, p3: Vec2, col: Color) {
        self.fill_convex_points(&[p1, p2, p3], col);
    }

    /// Circle outline (segments 0 = adaptive).
    ///
    /// Uses `segments = 0`, `thickness = 1.0`; [`add_circle_with`](Self::add_circle_with) takes every argument.
    pub fn add_circle(&mut self, c: Vec2, r: f32, col: Color) { self.add_circle_with(c, r, col, 0, 1.0) }
    /// [`add_circle`](Self::add_circle) with every argument.
    ///
    /// Circle outline (segments 0 = adaptive).
    pub fn add_circle_with(&mut self, c: Vec2, r: f32, col: Color, mut segments: i32, thickness: f32) {
        if col.a() == 0 || r <= 0.0 { return; }
        if segments <= 0 { segments = Self::calc_circle_segments(r); }
        self.path_clear();
        let a_max = TWO_PI * ((segments - 1) as f32 / segments as f32);
        self.path_arc_to_with(c, r, 0.0, a_max, segments - 1);
        self.path_stroke_with(col, true, thickness);
    }
    /// `add_circle_filled` with the default arguments.
    ///
    /// Uses `segments = 0`; [`add_circle_filled_with`](Self::add_circle_filled_with) takes every argument.
    pub fn add_circle_filled(&mut self, c: Vec2, r: f32, col: Color) { self.add_circle_filled_with(c, r, col, 0) }
    /// [`add_circle_filled`](Self::add_circle_filled) with every argument.
    pub fn add_circle_filled_with(&mut self, c: Vec2, r: f32, col: Color, mut segments: i32) {
        if col.a() == 0 || r <= 0.0 { return; }
        if segments <= 0 { segments = Self::calc_circle_segments(r); }
        self.path_clear();
        let a_max = TWO_PI * ((segments - 1) as f32 / segments as f32);
        self.path_arc_to_with(c, r, 0.0, a_max, segments - 1);
        self.path_fill_convex(col);
    }
    /// `add_ngon` with the default arguments.
    ///
    /// Uses `thickness = 1.0`; [`add_ngon_with`](Self::add_ngon_with) takes every argument.
    pub fn add_ngon(&mut self, c: Vec2, r: f32, col: Color, n: i32) { self.add_ngon_with(c, r, col, n, 1.0) }
    /// [`add_ngon`](Self::add_ngon) with every argument.
    pub fn add_ngon_with(&mut self, c: Vec2, r: f32, col: Color, n: i32, thickness: f32) {
        if col.a() == 0 || n < 3 { return; }
        self.path_clear();
        self.path_arc_to_with(c, r, 0.0, TWO_PI * ((n - 1) as f32 / n as f32), n - 1);
        self.path_stroke_with(col, true, thickness);
    }
    pub fn add_ngon_filled(&mut self, c: Vec2, r: f32, col: Color, n: i32) {
        if col.a() == 0 || n < 3 { return; }
        self.path_clear();
        self.path_arc_to_with(c, r, 0.0, TWO_PI * ((n - 1) as f32 / n as f32), n - 1);
        self.path_fill_convex(col);
    }
    /// `add_ellipse` with the default arguments.
    ///
    /// Uses `rot = 0.0`, `segments = 0`, `thickness = 1.0`; [`add_ellipse_with`](Self::add_ellipse_with) takes every argument.
    pub fn add_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, col: Color) { self.add_ellipse_with(c, rx, ry, col, 0.0, 0, 1.0) }
    /// [`add_ellipse`](Self::add_ellipse) with every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn add_ellipse_with(&mut self, c: Vec2, rx: f32, ry: f32, col: Color, rot: f32, mut segments: i32, thickness: f32) {
        if col.a() == 0 { return; }
        if segments <= 0 { segments = Self::calc_circle_segments(maxf(rx, ry)); }
        self.path_clear();
        self.path_elliptical_arc_to_with(c, Vec2::new(rx, ry), rot, 0.0, TWO_PI * ((segments - 1) as f32 / segments as f32), segments - 1);
        self.path_stroke_with(col, true, thickness);
    }
    /// `add_ellipse_filled` with the default arguments.
    ///
    /// Uses `rot = 0.0`, `segments = 0`; [`add_ellipse_filled_with`](Self::add_ellipse_filled_with) takes every argument.
    pub fn add_ellipse_filled(&mut self, c: Vec2, rx: f32, ry: f32, col: Color) { self.add_ellipse_filled_with(c, rx, ry, col, 0.0, 0) }
    /// [`add_ellipse_filled`](Self::add_ellipse_filled) with every argument.
    pub fn add_ellipse_filled_with(&mut self, c: Vec2, rx: f32, ry: f32, col: Color, rot: f32, mut segments: i32) {
        if col.a() == 0 { return; }
        if segments <= 0 { segments = Self::calc_circle_segments(maxf(rx, ry)); }
        self.path_clear();
        self.path_elliptical_arc_to_with(c, Vec2::new(rx, ry), rot, 0.0, TWO_PI * ((segments - 1) as f32 / segments as f32), segments - 1);
        self.path_fill_convex(col);
    }
    /// `add_bezier_cubic` with the default arguments.
    ///
    /// Uses `thickness = 1.0`, `segments = 0`; [`add_bezier_cubic_with`](Self::add_bezier_cubic_with) takes every argument.
    pub fn add_bezier_cubic(&mut self, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, col: Color) { self.add_bezier_cubic_with(p0, p1, p2, p3, col, 1.0, 0) }
    /// [`add_bezier_cubic`](Self::add_bezier_cubic) with every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn add_bezier_cubic_with(&mut self, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, col: Color, thickness: f32, segments: i32) {
        if col.a() == 0 { return; }
        self.path_clear();
        self.path_line_to(p0);
        self.path_bezier_cubic_to_with(p1, p2, p3, segments);
        self.path_stroke_with(col, false, thickness);
    }
    /// `add_bezier_quadratic` with the default arguments.
    ///
    /// Uses `thickness = 1.0`, `segments = 0`; [`add_bezier_quadratic_with`](Self::add_bezier_quadratic_with) takes every argument.
    pub fn add_bezier_quadratic(&mut self, p0: Vec2, p1: Vec2, p2: Vec2, col: Color) { self.add_bezier_quadratic_with(p0, p1, p2, col, 1.0, 0) }
    /// [`add_bezier_quadratic`](Self::add_bezier_quadratic) with every argument.
    pub fn add_bezier_quadratic_with(&mut self, p0: Vec2, p1: Vec2, p2: Vec2, col: Color, thickness: f32, segments: i32) {
        if col.a() == 0 { return; }
        self.path_clear();
        self.path_line_to(p0);
        self.path_bezier_quadratic_to_with(p1, p2, segments);
        self.path_stroke_with(col, false, thickness);
    }
    /// `add_polyline` with the default arguments.
    ///
    /// Uses `thickness = 1.0`; [`add_polyline_with`](Self::add_polyline_with) takes every argument.
    pub fn add_polyline(&mut self, points: &[Vec2], col: Color, closed: bool) { self.add_polyline_with(points, col, closed, 1.0) }
    /// [`add_polyline`](Self::add_polyline) with every argument.
    pub fn add_polyline_with(&mut self, points: &[Vec2], col: Color, closed: bool, thickness: f32) {
        self.stroke_points(points, col, closed, thickness);
    }
    pub fn add_convex_poly_filled(&mut self, points: &[Vec2], col: Color) { self.fill_convex_points(points, col); }
    pub fn add_concave_poly_filled(&mut self, points: &[Vec2], col: Color) { self.fill_concave_points(points, col); }

    // -----------------------------------------------------------------------
    // Images
    // -----------------------------------------------------------------------

    /// `add_image` with the default arguments.
    ///
    /// Uses `uv_min = Vec2::ZERO`, `uv_max = Vec2::new(1.0, 1.0)`, `col = Color::WHITE`; [`add_image_with`](Self::add_image_with) takes every argument.
    pub fn add_image(&mut self, id: TextureId, min: Vec2, max: Vec2) { self.add_image_with(id, min, max, Vec2::ZERO, Vec2::new(1.0, 1.0), Color::WHITE) }
    /// [`add_image`](Self::add_image) with every argument.
    pub fn add_image_with(&mut self, id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2, col: Color) {
        if col.a() == 0 { return; }
        self.push_texture(id);
        self.prim_reserve(4, 6);
        self.prim_rect_uv(min, max, uv_min, uv_max, col);
        self.pop_texture();
    }

    /// `add_image_quad` with the default arguments.
    ///
    /// Uses `uv1 = Vec2::ZERO`, `uv2 = Vec2::new(1.0, 0.0)`, `uv3 = Vec2::new(1.0, 1.0)`, `uv4 = Vec2::new(0.0, 1.0)`, `col = Color::WHITE`; [`add_image_quad_with`](Self::add_image_quad_with) takes every argument.
    pub fn add_image_quad(&mut self, id: TextureId, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2) { self.add_image_quad_with(id, p1, p2, p3, p4, Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0), Color::WHITE) }
    /// [`add_image_quad`](Self::add_image_quad) with every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn add_image_quad_with(&mut self, id: TextureId, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2,
                          uv1: Vec2, uv2: Vec2, uv3: Vec2, uv4: Vec2, col: Color) {
        if col.a() == 0 { return; }
        self.push_texture(id);
        self.prim_reserve(4, 6);
        self.prim_quad_uv(p1, p2, p3, p4, uv1, uv2, uv3, uv4, col);
        self.pop_texture();
    }

    /// `add_image_rounded` with the default arguments.
    ///
    /// Uses `flags = DrawFlags::NONE`; [`add_image_rounded_with`](Self::add_image_rounded_with) takes every argument.
    pub fn add_image_rounded(&mut self, id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2, col: Color, rounding: f32) { self.add_image_rounded_with(id, min, max, uv_min, uv_max, col, rounding, DrawFlags::NONE) }
    /// [`add_image_rounded`](Self::add_image_rounded) with every argument.
    #[allow(clippy::too_many_arguments)]
    pub fn add_image_rounded_with(&mut self, id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2,
                             col: Color, rounding: f32, flags: DrawFlags) {
        if col.a() == 0 { return; }
        if rounding < 0.5 {
            self.add_image_with(id, min, max, uv_min, uv_max, col);
            return;
        }
        self.push_texture(id);
        self.path_clear();
        self.path_rect_with(min, max, rounding, flags);
        let path = core::mem::take(&mut self.path);
        let n = path.len();
        let base = self.prim_reserve(n as u32, ((n - 2) * 3) as u32);
        let size = max - min;
        for &p in &path {
            let tx = if size.x > 0.0 { (p.x - min.x) / size.x } else { 0.0 };
            let ty = if size.y > 0.0 { (p.y - min.y) / size.y } else { 0.0 };
            self.prim_write_vtx(p, Vec2::new(lerp(uv_min.x, uv_max.x, tx), lerp(uv_min.y, uv_max.y, ty)), col);
        }
        for i in 2..n {
            self.prim_write_idx(base);
            self.prim_write_idx(base + (i - 1) as DrawIdx);
            self.prim_write_idx(base + i as DrawIdx);
        }
        self.path = path;
        self.path_clear();
        self.pop_texture();
    }

    // -----------------------------------------------------------------------
    // Text
    // -----------------------------------------------------------------------

    /// UTF-8 text in `font` of `atlas`. `wrap_width` > 0 wraps at word
    /// boundaries; glyphs fully outside the clip rect are culled.
    pub fn add_text_font(&mut self, atlas: &FontAtlas, font: usize, pos: Vec2, col: Color, text: &[u8], wrap_width: f32) {
        if col.a() == 0 || text.is_empty() { return; }
        let line_h = line_height_of(atlas, font);
        let tex = atlas.tex_id();
        let switch_tex = tex != self.current_texture();
        if switch_tex { self.push_texture(tex); }

        let clip = self.current_clip_rect();
        let x0 = pos.x.round();
        let mut x = x0;
        let mut y = pos.y.round();
        let end = text.len();
        let mut wrap_at: Option<usize> = if wrap_width > 0.0 { Some(calc_word_wrap_position(atlas, font, text, 0, wrap_width)) } else { None };

        let max_glyphs = end as u32;
        self.prim_reserve(max_glyphs * 4, max_glyphs * 6);
        let mut used = 0u32;
        let mut s = 0usize;
        while s < end {
            if let Some(w) = wrap_at {
                if s >= w {
                    x = x0;
                    y += line_h;
                    while s < end && (text[s] == b' ' || text[s] == b'\t') { s += 1; }
                    if s < end && text[s] == b'\n' { s += 1; }
                    let mut nw = calc_word_wrap_position(atlas, font, text, s, wrap_width);
                    if nw == s && s < end { nw = s + utf8_seq_len(text, s); }
                    wrap_at = Some(nw);
                    continue;
                }
            }
            let cp = utf8_decode(text, &mut s);
            if cp == '\n' as u32 {
                x = x0;
                y += line_h;
                if wrap_width > 0.0 { wrap_at = Some(calc_word_wrap_position(atlas, font, text, s, wrap_width)); }
                if y > clip.max.y { break; }
                continue;
            }
            if cp == '\r' as u32 { continue; }
            let g = match atlas.find_glyph(font, cp) {
                Some(g) => g,
                None => match atlas.find_glyph(font, '?' as u32) {
                    Some(g) => g,
                    None => {
                        x += atlas.get_font_size(font) * 0.5;
                        continue;
                    }
                },
            };
            if g.size.x > 0.0 && g.size.y > 0.0 {
                let gx = x + g.offset.x;
                let gy = y + g.offset.y;
                let gx1 = gx + g.size.x;
                let gy1 = gy + g.size.y;
                if gx1 >= clip.min.x && gx <= clip.max.x && gy1 >= clip.min.y && gy <= clip.max.y {
                    self.prim_rect_uv(Vec2::new(gx, gy), Vec2::new(gx1, gy1), g.uv_min, g.uv_max, col);
                    used += 1;
                }
            }
            x += g.advance_x;
        }
        self.prim_unreserve((max_glyphs - used) * 4, (max_glyphs - used) * 6);
        if switch_tex { self.pop_texture(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_segments() {
        assert_eq!(DrawList::calc_circle_segments(0.1), 12);
        assert_eq!(DrawList::calc_circle_segments(30.0), 25);
        assert_eq!(DrawList::calc_circle_segments(1e9), 512);
    }

    #[test]
    fn rect_filled_aa_ring() {
        let mut dl = DrawList::new();
        dl.add_rect_filled_with(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), Color::WHITE, 3.0, DrawFlags::NONE);
        // Convex fill with fringe: 2 vertices per path point.
        assert!(dl.vtx_count() > 8 && dl.vtx_count() % 2 == 0);
        assert_eq!(dl.idx_count() as usize, (dl.vtx_count() as usize / 2 - 2) * 3 + dl.vtx_count() as usize / 2 * 6);
    }

    #[test]
    fn concave_fill_degenerate_is_safe() {
        let mut dl = DrawList::new();
        let pts = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0)];
        dl.add_concave_poly_filled(&pts, Color::WHITE);
        assert!(dl.indices().iter().all(|&i| (i as usize) < dl.vertices().len()));
    }

    #[test]
    fn text_culls_and_unreserves() {
        let mut atlas = FontAtlas::new();
        atlas.build().unwrap();
        let mut dl = DrawList::new();
        dl.push_clip_rect_with(crate::core::types::Rect::from_coords(0.0, 0.0, 30.0, 30.0), false);
        dl.add_text_font(&atlas, 0, Vec2::new(0.0, 0.0), Color::WHITE, b"Hello wide world", 0.0);
        let quads = dl.vtx_count() / 4;
        assert!(quads > 0 && quads < 14);
        assert_eq!(dl.idx_count(), quads * 6);
    }
}
