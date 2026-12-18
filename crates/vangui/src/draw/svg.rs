//! SVG import for icons and line art (port of `src/draw/vg_svg.vg` and
//! `include/vangui/draw/vg_svg.h`, the 1.x vangui_svg).
//!
//! Parses SVG path data and the subset of SVG documents icon sets are
//! published in, and draws them through the vector module (round caps /
//! joins, fills with holes, anti-aliased, crisp at any size, tintable).
//!
//! Supported: `<svg viewBox width height>`, `<g>`, `<path d>`, `<circle>`,
//! `<ellipse>`, `<rect rx ry>`, `<line>`, `<polyline>`, `<polygon>`;
//! presentation attributes and `style="..."` for fill, stroke, stroke-width,
//! stroke-linecap, stroke-linejoin, stroke-miterlimit, fill-rule, opacity,
//! fill-opacity, stroke-opacity; transform (matrix, translate, scale, rotate,
//! skewX, skewY), inherited through groups; colours #rgb #rgba #rrggbb
//! #rrggbbaa rgb() rgba() named, none, currentColor (drawn with the tint you
//! pass). Path data: every command, absolute and relative (M L H V C S Q T A Z).
//! Not supported (ignored): gradients, patterns, masks, clip paths, text,
//! `<use>`, CSS stylesheets, filters — see [`crate::draw::path`] for those.

use crate::core::context::Context;
use crate::core::number_format::atof;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Vec2, Vec4};
use crate::draw::draw_list::DrawList;
use crate::draw::vector::{fill_contours, stroke_path, FillRule, Stroke, VectorCap, VectorJoin, VectorPath};

const SV_PI: f32 = std::f32::consts::PI;

/// One drawable element, flattened; its points live in the owning [`Svg`] (`VgSvgShape`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgShape {
    pub first_contour: i32,
    pub contour_count: i32,
    /// Straight RGBA; 0 alpha = no fill.
    pub fill: Color,
    pub stroke: Color,
    /// fill = currentColor (use the tint).
    pub fill_current: bool,
    pub stroke_current: bool,
    pub stroke_width: f32,
    pub miter_limit: f32,
    pub cap: VectorCap,
    pub join: VectorJoin,
    pub fill_rule: FillRule,
}

impl Default for SvgShape {
    fn default() -> Self {
        SvgShape {
            first_contour: 0,
            contour_count: 0,
            fill: Color(0),
            stroke: Color(0),
            fill_current: false,
            stroke_current: false,
            stroke_width: 1.0,
            miter_limit: 4.0,
            cap: VectorCap::Butt,
            join: VectorJoin::Miter,
            fill_rule: FillRule::NonZero,
        }
    }
}

/// A parsed SVG document (or a single path), in its own viewBox units (`VgSvg`).
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    /// x, y, w, h.
    pub view_box: Vec4,
    pub points: Vec<Vec2>,
    pub contour_start: Vec<i32>,
    pub contour_closed: Vec<u8>,
    pub shapes: Vec<SvgShape>,
}

impl Default for Svg {
    fn default() -> Self {
        Svg { view_box: Vec4::new(0.0, 0.0, 24.0, 24.0), points: Vec::new(), contour_start: Vec::new(), contour_closed: Vec::new(), shapes: Vec::new() }
    }
}

impl Svg {
    pub fn empty(&self) -> bool { self.shapes.is_empty() }
    pub fn clear(&mut self) { *self = Svg::default(); }
    pub fn contour_size(&self, c: i32) -> i32 {
        let c = c as usize;
        (if c + 1 < self.contour_start.len() { self.contour_start[c + 1] } else { self.points.len() as i32 }) - self.contour_start[c]
    }
}

/// Drawing parameters (`VgSvgDrawParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgDrawParams {
    /// What currentColor means (the tint).
    pub current_color: Color,
    /// Multiplies every fill and stroke.
    pub opacity: f32,
    /// Thicken / thin every stroke (1 = as authored).
    pub stroke_scale: f32,
    /// Draw-on: 0..1 of every stroke's length.
    pub trim_end: f32,
    /// Snap the drawing origin to whole pixels.
    pub pixel_snap: bool,
}

impl Default for SvgDrawParams {
    fn default() -> Self { SvgDrawParams { current_color: Color::rgba(255, 255, 255, 255), opacity: 1.0, stroke_scale: 1.0, trim_end: 1.0, pixel_snap: false } }
}

// -- Lexing helpers ------------------------------------------------------------

#[inline]
fn sv_is_ws(c: u8) -> bool { matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b',') }

/// A NUL-terminated view: reading past the end gives 0, like the C++ C strings.
#[derive(Clone, Copy)]
struct Cs<'a>(&'a [u8]);

impl Cs<'_> {
    #[inline]
    fn at(&self, i: usize) -> u8 { self.0.get(i).copied().unwrap_or(0) }
}

fn sv_skip_ws(s: Cs<'_>, p: &mut usize) {
    while s.at(*p) != 0 && sv_is_ws(s.at(*p)) { *p += 1; }
}

fn sv_i_eq(s: &[u8], w: &str) -> bool {
    let w = w.as_bytes();
    s.len() == w.len() && s.iter().zip(w).all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Parse a number the way SVG path data allows: "-1.5e2", ".5", "1.5.5" (= 1.5 .5).
fn sv_read_number(s: Cs<'_>, p: &mut usize) -> Option<f32> {
    sv_skip_ws(s, p);
    let start = *p;
    let mut q = *p;
    if s.at(q) == b'+' || s.at(q) == b'-' { q += 1; }
    let mut digits = false;
    while s.at(q).is_ascii_digit() {
        q += 1;
        digits = true;
    }
    if s.at(q) == b'.' {
        q += 1;
        while s.at(q).is_ascii_digit() {
            q += 1;
            digits = true;
        }
    }
    if !digits { return None; }
    if s.at(q) == b'e' || s.at(q) == b'E' {
        let mut e = q + 1;
        if s.at(e) == b'+' || s.at(e) == b'-' { e += 1; }
        if s.at(e).is_ascii_digit() {
            q = e;
            while s.at(q).is_ascii_digit() { q += 1; }
        }
    }
    let n = (q - start).min(63);
    *p = q;
    Some(atof(std::str::from_utf8(&s.0[start..start + n]).unwrap_or("0")) as f32)
}

fn sv_read_flag(s: Cs<'_>, p: &mut usize) -> Option<bool> {
    sv_skip_ws(s, p);
    let c = s.at(*p);
    if c == b'0' || c == b'1' {
        *p += 1;
        return Some(c == b'1');
    }
    None
}

// -- Affine transforms: [a c e; b d f] ----------------------------------------------

#[derive(Clone, Copy, Debug)]
struct SvXf {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Default for SvXf {
    fn default() -> Self { SvXf { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 } }
}

impl SvXf {
    fn apply(&self, p: Vec2) -> Vec2 { Vec2::new(self.a * p.x + self.c * p.y + self.e, self.b * p.x + self.d * p.y + self.f) }
    fn scale(&self) -> f32 { (self.a * self.d - self.b * self.c).abs().sqrt() }
}

fn sv_mul(m: &SvXf, n: &SvXf) -> SvXf {
    SvXf {
        a: m.a * n.a + m.c * n.b,
        b: m.b * n.a + m.d * n.b,
        c: m.a * n.c + m.c * n.d,
        d: m.b * n.c + m.d * n.d,
        e: m.a * n.e + m.c * n.f + m.e,
        f: m.b * n.e + m.d * n.f + m.f,
    }
}

fn sv_parse_transform(s: &[u8]) -> SvXf {
    let cs = Cs(s);
    let end = s.len();
    let mut m = SvXf::default();
    let mut p = 0usize;
    while p < end {
        while p < end && sv_is_ws(s[p]) { p += 1; }
        let name = p;
        while p < end && s[p].is_ascii_alphabetic() { p += 1; }
        let nm = &s[name..p];
        while p < end && s[p] != b'(' { p += 1; }
        if p >= end { break; }
        p += 1;
        let mut v = [0.0f32; 6];
        let mut n = 0usize;
        while p < end && s[p] != b')' && n < 6 {
            let mut q = p;
            match sv_read_number(cs, &mut q) {
                Some(x) => {
                    v[n] = x;
                    p = q;
                    n += 1;
                }
                None => p += 1,
            }
        }
        while p < end && s[p] != b')' { p += 1; }
        if p < end { p += 1; }
        let mut t = SvXf::default();
        match nm {
            b"matrix" if n == 6 => t = SvXf { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] },
            b"translate" => {
                t.e = v[0];
                t.f = if n > 1 { v[1] } else { 0.0 };
            }
            b"scale" => {
                t.a = v[0];
                t.d = if n > 1 { v[1] } else { v[0] };
            }
            b"rotate" => {
                let r = v[0] * SV_PI / 180.0;
                let (cr, sr) = (r.cos(), r.sin());
                t.a = cr;
                t.b = sr;
                t.c = -sr;
                t.d = cr;
                if n >= 3 {
                    let a = SvXf { e: v[1], f: v[2], ..Default::default() };
                    let b = SvXf { e: -v[1], f: -v[2], ..Default::default() };
                    t = sv_mul(&sv_mul(&a, &t), &b);
                }
            }
            b"skewX" => t.c = (v[0] * SV_PI / 180.0).tan(),
            b"skewY" => t.b = (v[0] * SV_PI / 180.0).tan(),
            _ => {}
        }
        m = sv_mul(&m, &t);
    }
    m
}

// -- Colours -------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
struct SvPaint {
    set: bool,
    none: bool,
    current: bool,
    col: Color,
}

fn sv_hex(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        _ => 0,
    }
}

fn sv_parse_paint(mut s: &[u8]) -> SvPaint {
    let mut pt = SvPaint { set: true, ..Default::default() };
    while !s.is_empty() && sv_is_ws(s[0]) { s = &s[1..]; }
    while !s.is_empty() && sv_is_ws(s[s.len() - 1]) { s = &s[..s.len() - 1]; }
    let n = s.len();
    if n == 0 || sv_i_eq(s, "none") || sv_i_eq(s, "transparent") {
        pt.none = true;
        return pt;
    }
    if sv_i_eq(s, "currentColor") {
        pt.current = true;
        return pt;
    }
    let (mut r, mut g, mut b, mut a) = (0i32, 0i32, 0i32, 255i32);
    if s[0] == b'#' {
        if n == 4 || n == 5 {
            r = sv_hex(s[1]) * 17;
            g = sv_hex(s[2]) * 17;
            b = sv_hex(s[3]) * 17;
            if n == 5 { a = sv_hex(s[4]) * 17; }
        } else if n == 7 || n == 9 {
            r = sv_hex(s[1]) * 16 + sv_hex(s[2]);
            g = sv_hex(s[3]) * 16 + sv_hex(s[4]);
            b = sv_hex(s[5]) * 16 + sv_hex(s[6]);
            if n == 9 { a = sv_hex(s[7]) * 16 + sv_hex(s[8]); }
        }
    } else if n > 4 && sv_i_eq(&s[..3], "rgb") {
        let cs = Cs(s);
        let mut p = 0usize;
        while p < n && s[p] != b'(' { p += 1; }
        p += 1;
        let mut v = [0.0f32, 0.0, 0.0, 1.0];
        let mut k = 0usize;
        while p < n && k < 4 {
            match sv_read_number(cs, &mut p) {
                Some(x) => {
                    v[k] = x;
                    if p < n && s[p] == b'%' {
                        v[k] *= 2.55;
                        p += 1;
                    }
                    k += 1;
                }
                None => p += 1,
            }
        }
        r = v[0] as i32;
        g = v[1] as i32;
        b = v[2] as i32;
        a = if k == 4 { ((if v[3] <= 1.0 { v[3] * 255.0 } else { v[3] }) + 0.5) as i32 } else { 255 };
    } else {
        const NAMES: [(&str, i32, i32, i32); 25] = [
            ("black", 0, 0, 0), ("white", 255, 255, 255), ("red", 255, 0, 0), ("green", 0, 128, 0), ("lime", 0, 255, 0), ("blue", 0, 0, 255),
            ("yellow", 255, 255, 0), ("cyan", 0, 255, 255), ("aqua", 0, 255, 255), ("magenta", 255, 0, 255), ("fuchsia", 255, 0, 255),
            ("gray", 128, 128, 128), ("grey", 128, 128, 128), ("silver", 192, 192, 192), ("maroon", 128, 0, 0), ("olive", 128, 128, 0),
            ("navy", 0, 0, 128), ("purple", 128, 0, 128), ("teal", 0, 128, 128), ("orange", 255, 165, 0), ("pink", 255, 192, 203),
            ("brown", 165, 42, 42), ("gold", 255, 215, 0), ("darkgray", 169, 169, 169), ("lightgray", 211, 211, 211),
        ];
        match NAMES.iter().find(|nm| sv_i_eq(s, nm.0)) {
            Some(nm) => {
                r = nm.1;
                g = nm.2;
                b = nm.3;
            }
            None => {
                pt.none = true;
                return pt;
            }
        }
    }
    let cl = |v: i32| v.clamp(0, 255) as u8;
    pt.col = Color::rgba(cl(r), cl(g), cl(b), cl(a));
    pt
}

// -- Inherited style -------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct SvStyle {
    fill: SvPaint,
    stroke: SvPaint,
    stroke_width: f32,
    miter: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    cap: VectorCap,
    join: VectorJoin,
    rule: FillRule,
    xf: SvXf,
}

impl Default for SvStyle {
    fn default() -> Self {
        SvStyle {
            fill: SvPaint::default(),
            stroke: SvPaint::default(),
            stroke_width: 1.0,
            miter: 4.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            cap: VectorCap::Butt,
            join: VectorJoin::Miter,
            rule: FillRule::NonZero,
            xf: SvXf::default(),
        }
    }
}

fn sv_apply_property(st: &mut SvStyle, name: &[u8], v: &[u8]) {
    let cs = Cs(v);
    let num = || {
        let mut q = 0usize;
        sv_read_number(cs, &mut q)
    };
    match name {
        b"fill" => st.fill = sv_parse_paint(v),
        b"stroke" => st.stroke = sv_parse_paint(v),
        b"stroke-width" => {
            if let Some(x) = num() { st.stroke_width = x; }
        }
        b"stroke-miterlimit" => {
            if let Some(x) = num() { st.miter = x; }
        }
        b"opacity" => {
            if let Some(x) = num() { st.opacity *= x; }
        }
        b"fill-opacity" => {
            if let Some(x) = num() { st.fill_opacity = x; }
        }
        b"stroke-opacity" => {
            if let Some(x) = num() { st.stroke_opacity = x; }
        }
        b"stroke-linecap" => {
            st.cap = match v {
                b"round" => VectorCap::Round,
                b"square" => VectorCap::Square,
                _ => VectorCap::Butt,
            }
        }
        b"stroke-linejoin" => {
            st.join = match v {
                b"round" => VectorJoin::Round,
                b"bevel" => VectorJoin::Bevel,
                _ => VectorJoin::Miter,
            }
        }
        b"fill-rule" => st.rule = if v == b"evenodd" { FillRule::EvenOdd } else { FillRule::NonZero },
        _ => {}
    }
}

fn sv_apply_style_attr(st: &mut SvStyle, v: &[u8]) {
    let ve = v.len();
    let mut p = 0usize;
    while p < ve {
        while p < ve && matches!(v[p], b' ' | b';' | b'\n' | b'\t') { p += 1; }
        let name = p;
        while p < ve && v[p] != b':' { p += 1; }
        let mut ne = p;
        while ne > name && v[ne - 1] == b' ' { ne -= 1; }
        if p >= ve { break; }
        p += 1;
        while p < ve && v[p] == b' ' { p += 1; }
        let val = p;
        while p < ve && v[p] != b';' { p += 1; }
        let mut vend = p;
        while vend > val && v[vend - 1] == b' ' { vend -= 1; }
        sv_apply_property(st, &v[name..ne], &v[val..vend]);
    }
}

#[derive(Clone, Copy)]
struct SvAttr<'a> {
    n: &'a [u8],
    v: &'a [u8],
}

fn sv_find_attr<'a>(attrs: &[SvAttr<'a>], name: &str) -> Option<SvAttr<'a>> { attrs.iter().find(|a| a.n == name.as_bytes()).copied() }

fn sv_attr_num(attrs: &[SvAttr<'_>], name: &str, def: f32) -> f32 {
    match sv_find_attr(attrs, name) {
        None => def,
        Some(a) => {
            let mut p = 0usize;
            sv_read_number(Cs(a.v), &mut p).unwrap_or(def)
        }
    }
}

fn sv_append_shape(svg: &mut Svg, path: &VectorPath, st: &SvStyle) {
    if path.empty() { return; }
    let mut sh = SvgShape { first_contour: svg.contour_start.len() as i32, contour_count: path.contour_count(), ..Default::default() };
    for c in 0..path.contour_count() {
        svg.contour_start.push(svg.points.len() as i32);
        svg.contour_closed.push(if path.closed_flags[c as usize] != 0 { 1 } else { 0 });
        for &p in path.contour(c) { svg.points.push(st.xf.apply(p)); }
    }
    let with_alpha = |c: Color, k: f32| {
        let a = c.a() as f32 * k;
        Color::rgba(c.r(), c.g(), c.b(), (if a < 0.0 { 0.0 } else if a > 255.0 { 255.0 } else { a + 0.5 }) as u8)
    };
    // Unset fill means black (the SVG default); unset stroke means none.
    let fill = if st.fill.set { st.fill } else { SvPaint { set: true, none: false, current: false, col: Color::rgba(0, 0, 0, 255) } };
    if !fill.none {
        sh.fill_current = fill.current;
        sh.fill = with_alpha(if fill.current { Color::rgba(255, 255, 255, 255) } else { fill.col }, st.opacity * st.fill_opacity);
    }
    if st.stroke.set && !st.stroke.none {
        sh.stroke_current = st.stroke.current;
        sh.stroke = with_alpha(if st.stroke.current { Color::rgba(255, 255, 255, 255) } else { st.stroke.col }, st.opacity * st.stroke_opacity);
    }
    sh.stroke_width = st.stroke_width * st.xf.scale();
    sh.miter_limit = st.miter;
    sh.cap = st.cap;
    sh.join = st.join;
    sh.fill_rule = st.rule;
    svg.shapes.push(sh);
}

// -- Path data ---------------------------------------------------------------------------

/// Appends path data to a [`VectorPath`] (in path units).
pub fn append_svg_path(d: &str, path: &mut VectorPath) -> bool {
    let s = Cs(d.as_bytes());
    let mut p = 0usize;
    let mut cmd = 0u8;
    let (mut cur, mut start, mut last_ctrl) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
    let mut prev = 0u8;
    let mut any = false;
    loop {
        sv_skip_ws(s, &mut p);
        if s.at(p) == 0 { break; }
        if s.at(p).is_ascii_alphabetic() {
            cmd = s.at(p);
            p += 1;
        } else if cmd == 0 {
            return false;
        }
        let rel = cmd.is_ascii_lowercase();
        let up = cmd.to_ascii_uppercase();
        let pt = |cur: Vec2, x: f32, y: f32| if rel { Vec2::new(cur.x + x, cur.y + y) } else { Vec2::new(x, y) };
        let mut v = [0.0f32; 7];
        let read = |p: &mut usize, n: usize, v: &mut [f32; 7]| -> bool {
            for slot in v.iter_mut().take(n) {
                match sv_read_number(s, p) {
                    Some(x) => *slot = x,
                    None => return false,
                }
            }
            true
        };
        match up {
            b'M' => {
                if !read(&mut p, 2, &mut v) { return any; }
                cur = pt(cur, v[0], v[1]);
                start = cur;
                path.move_to(cur);
                cmd = if rel { b'l' } else { b'L' }; // further pairs are line-tos
            }
            b'L' => {
                if !read(&mut p, 2, &mut v) { return any; }
                cur = pt(cur, v[0], v[1]);
                path.line_to(cur);
            }
            b'H' => {
                if !read(&mut p, 1, &mut v) { return any; }
                cur = Vec2::new(if rel { cur.x + v[0] } else { v[0] }, cur.y);
                path.line_to(cur);
            }
            b'V' => {
                if !read(&mut p, 1, &mut v) { return any; }
                cur = Vec2::new(cur.x, if rel { cur.y + v[0] } else { v[0] });
                path.line_to(cur);
            }
            b'C' => {
                if !read(&mut p, 6, &mut v) { return any; }
                let (c1, c2, e) = (pt(cur, v[0], v[1]), pt(cur, v[2], v[3]), pt(cur, v[4], v[5]));
                path.cubic_to(c1, c2, e);
                last_ctrl = c2;
                cur = e;
            }
            b'S' => {
                if !read(&mut p, 4, &mut v) { return any; }
                let c1 = if prev == b'C' || prev == b'S' { Vec2::new(2.0 * cur.x - last_ctrl.x, 2.0 * cur.y - last_ctrl.y) } else { cur };
                let (c2, e) = (pt(cur, v[0], v[1]), pt(cur, v[2], v[3]));
                path.cubic_to(c1, c2, e);
                last_ctrl = c2;
                cur = e;
            }
            b'Q' => {
                if !read(&mut p, 4, &mut v) { return any; }
                let (c, e) = (pt(cur, v[0], v[1]), pt(cur, v[2], v[3]));
                path.quad_to(c, e);
                last_ctrl = c;
                cur = e;
            }
            b'T' => {
                if !read(&mut p, 2, &mut v) { return any; }
                let c = if prev == b'Q' || prev == b'T' { Vec2::new(2.0 * cur.x - last_ctrl.x, 2.0 * cur.y - last_ctrl.y) } else { cur };
                let e = pt(cur, v[0], v[1]);
                path.quad_to(c, e);
                last_ctrl = c;
                cur = e;
            }
            b'A' => {
                let (Some(rx), Some(ry), Some(rot)) = (sv_read_number(s, &mut p), sv_read_number(s, &mut p), sv_read_number(s, &mut p)) else { return any };
                let (Some(large), Some(sweep)) = (sv_read_flag(s, &mut p), sv_read_flag(s, &mut p)) else { return any };
                let (Some(x), Some(y)) = (sv_read_number(s, &mut p), sv_read_number(s, &mut p)) else { return any };
                let e = pt(cur, x, y);
                path.svg_arc_to(rx, ry, rot, large, sweep, e);
                cur = e;
            }
            b'Z' => {
                path.close();
                cur = start;
            }
            _ => return any,
        }
        prev = if up == b'M' { b'L' } else { up };
        any = true;
    }
    any
}

/// Parse bare path data ("M4 4 L20 20 ...") as one shape in a viewBox; the
/// style comes from `style`.
pub fn parse_svg_path(d: &str, out: &mut Svg, style: &SvgShape, view_box: Vec4) -> bool {
    out.clear();
    out.view_box = view_box;
    let mut path = VectorPath::new();
    path.tolerance = (if view_box.z > view_box.w { view_box.z } else { view_box.w }) / 1500.0;
    if !append_svg_path(d, &mut path) || path.empty() { return false; }
    let mut sh = *style;
    sh.first_contour = 0;
    sh.contour_count = path.contour_count();
    for c in 0..path.contour_count() {
        out.contour_start.push(out.points.len() as i32);
        out.contour_closed.push(if path.closed_flags[c as usize] != 0 { 1 } else { 0 });
        out.points.extend_from_slice(path.contour(c));
    }
    out.shapes.push(sh);
    true
}

// -- Documents ----------------------------------------------------------------------------

/// Parse a whole SVG document. Returns false (and leaves `out` empty) on malformed input.
pub fn parse_svg(text: &str, out: &mut Svg) -> bool {
    out.clear();
    if parse_svg_impl(text.as_bytes(), out) { return true; }
    out.clear();
    false
}

fn find_bytes(h: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > h.len() { return None; }
    h[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn parse_svg_impl(t: &[u8], out: &mut Svg) -> bool {
    let s = Cs(t);
    let mut stack = [SvStyle::default(); 32];
    let mut depth = 0usize;
    let mut saw_svg = false;
    let mut have_vb = false;
    let mut tol = 24.0f32 / 1500.0;
    let mut p = 0usize;
    while s.at(p) != 0 {
        if s.at(p) != b'<' {
            p += 1;
            continue;
        }
        if t[p..].starts_with(b"<!--") {
            match find_bytes(t, p + 4, b"-->") {
                Some(e) => {
                    p = e + 3;
                    continue;
                }
                None => break,
            }
        }
        if s.at(p + 1) == b'?' || s.at(p + 1) == b'!' {
            match find_bytes(t, p, b">") {
                Some(e) => {
                    p = e + 1;
                    continue;
                }
                None => break,
            }
        }
        if s.at(p + 1) == b'/' {
            depth = depth.saturating_sub(1);
            match find_bytes(t, p, b">") {
                Some(e) => {
                    p = e + 1;
                    continue;
                }
                None => break,
            }
        }
        p += 1;
        let name = p;
        while s.at(p) != 0 && !sv_is_ws(s.at(p)) && s.at(p) != b'>' && s.at(p) != b'/' { p += 1; }
        let nm = &t[name..p];
        let mut attrs: Vec<SvAttr<'_>> = Vec::with_capacity(16);
        let mut self_close = false;
        loop {
            while s.at(p) != 0 && (sv_is_ws(s.at(p)) || s.at(p) == b'\n') { p += 1; }
            if s.at(p) == 0 { return false; }
            if s.at(p) == b'/' {
                self_close = true;
                p += 1;
                continue;
            }
            if s.at(p) == b'>' {
                p += 1;
                break;
            }
            let an = p;
            while s.at(p) != 0 && s.at(p) != b'=' && !sv_is_ws(s.at(p)) && s.at(p) != b'>' && s.at(p) != b'/' { p += 1; }
            let anl = p;
            while s.at(p) != 0 && sv_is_ws(s.at(p)) { p += 1; }
            if s.at(p) != b'=' { continue; }
            p += 1;
            while s.at(p) != 0 && sv_is_ws(s.at(p)) { p += 1; }
            let q = s.at(p);
            if q != b'"' && q != b'\'' { return false; }
            p += 1;
            let v = p;
            while s.at(p) != 0 && s.at(p) != q { p += 1; }
            if s.at(p) == 0 { return false; }
            if attrs.len() < 48 { attrs.push(SvAttr { n: &t[an..anl], v: &t[v..p] }); }
            p += 1;
        }

        let mut st = stack[depth];
        for a in &attrs {
            if a.n == b"transform" {
                st.xf = sv_mul(&st.xf, &sv_parse_transform(a.v));
            } else if a.n == b"style" {
                sv_apply_style_attr(&mut st, a.v);
            } else {
                sv_apply_property(&mut st, a.n, a.v);
            }
        }

        let mut path = VectorPath::new();
        path.tolerance = tol;
        let mut shape = true;
        match nm {
            b"svg" => {
                shape = false;
                if !saw_svg {
                    saw_svg = true;
                    if let Some(vb) = sv_find_attr(&attrs, "viewBox") {
                        let mut q = 0usize;
                        let mut v = [0.0f32, 0.0, 24.0, 24.0];
                        let mut k = 0;
                        while k < 4 {
                            match sv_read_number(Cs(vb.v), &mut q) {
                                Some(x) => {
                                    v[k] = x;
                                    k += 1;
                                }
                                None => break,
                            }
                        }
                        if k == 4 && v[2] > 0.0 && v[3] > 0.0 {
                            out.view_box = Vec4::new(v[0], v[1], v[2], v[3]);
                            have_vb = true;
                        }
                    }
                    if !have_vb {
                        let (w, h) = (sv_attr_num(&attrs, "width", 24.0), sv_attr_num(&attrs, "height", 24.0));
                        out.view_box = Vec4::new(0.0, 0.0, if w > 0.0 { w } else { 24.0 }, if h > 0.0 { h } else { 24.0 });
                    }
                    tol = (if out.view_box.z > out.view_box.w { out.view_box.z } else { out.view_box.w }) / 1500.0;
                }
            }
            b"path" => {
                if let Some(d) = sv_find_attr(&attrs, "d") {
                    append_svg_path(&String::from_utf8_lossy(d.v), &mut path);
                }
            }
            b"circle" => {
                let r = sv_attr_num(&attrs, "r", 0.0);
                if r > 0.0 { path.circle(Vec2::new(sv_attr_num(&attrs, "cx", 0.0), sv_attr_num(&attrs, "cy", 0.0)), r); }
            }
            b"ellipse" => {
                let (rx, ry) = (sv_attr_num(&attrs, "rx", 0.0), sv_attr_num(&attrs, "ry", 0.0));
                if rx > 0.0 && ry > 0.0 {
                    path.ellipse(Vec2::new(sv_attr_num(&attrs, "cx", 0.0), sv_attr_num(&attrs, "cy", 0.0)), Vec2::new(rx, ry));
                }
            }
            b"rect" => {
                let (x, y) = (sv_attr_num(&attrs, "x", 0.0), sv_attr_num(&attrs, "y", 0.0));
                let (w, h) = (sv_attr_num(&attrs, "width", 0.0), sv_attr_num(&attrs, "height", 0.0));
                let (mut rx, mut ry) = (sv_attr_num(&attrs, "rx", -1.0), sv_attr_num(&attrs, "ry", -1.0));
                if rx < 0.0 { rx = ry; }
                if ry < 0.0 { ry = rx; }
                if rx < 0.0 {
                    rx = 0.0;
                    ry = 0.0;
                }
                rx = if rx > w * 0.5 { w * 0.5 } else { rx };
                ry = if ry > h * 0.5 { h * 0.5 } else { ry };
                if w > 0.0 && h > 0.0 {
                    if rx <= 0.0 || ry <= 0.0 {
                        path.rect(Vec2::new(x, y), Vec2::new(x + w, y + h), 0.0);
                    } else {
                        path.move_to(Vec2::new(x + rx, y))
                            .line_to(Vec2::new(x + w - rx, y))
                            .svg_arc_to(rx, ry, 0.0, false, true, Vec2::new(x + w, y + ry))
                            .line_to(Vec2::new(x + w, y + h - ry))
                            .svg_arc_to(rx, ry, 0.0, false, true, Vec2::new(x + w - rx, y + h))
                            .line_to(Vec2::new(x + rx, y + h))
                            .svg_arc_to(rx, ry, 0.0, false, true, Vec2::new(x, y + h - ry))
                            .line_to(Vec2::new(x, y + ry))
                            .svg_arc_to(rx, ry, 0.0, false, true, Vec2::new(x + rx, y))
                            .close();
                    }
                }
            }
            b"line" => {
                path.move_to(Vec2::new(sv_attr_num(&attrs, "x1", 0.0), sv_attr_num(&attrs, "y1", 0.0)))
                    .line_to(Vec2::new(sv_attr_num(&attrs, "x2", 0.0), sv_attr_num(&attrs, "y2", 0.0)));
            }
            b"polyline" | b"polygon" => {
                if let Some(pts) = sv_find_attr(&attrs, "points") {
                    let cs = Cs(pts.v);
                    let mut q = 0usize;
                    let mut first = true;
                    while q < pts.v.len() {
                        let Some(x) = sv_read_number(cs, &mut q) else { break };
                        let Some(y) = sv_read_number(cs, &mut q) else { break };
                        if first {
                            path.move_to(Vec2::new(x, y));
                            first = false;
                        } else {
                            path.line_to(Vec2::new(x, y));
                        }
                    }
                    if !first && nm == b"polygon" { path.close(); }
                }
            }
            _ => shape = false, // g, defs, title, ...: style/transform carriers or ignored
        }
        if shape { sv_append_shape(out, &path, &st); }
        if !self_close && depth + 1 < 32 {
            depth += 1;
            stack[depth] = st;
        }
        // Skip the text content of <title>/<desc>/<style> etc.
        if !self_close {
            let close: Option<&[u8]> = match nm {
                b"defs" => Some(b"</defs>"),
                b"style" => Some(b"</style>"),
                b"title" => Some(b"</title>"),
                b"desc" => Some(b"</desc>"),
                _ => None,
            };
            if let Some(c) = close {
                if let Some(e) = find_bytes(t, p, c) { p = e; }
            }
        }
    }
    saw_svg
}

// -- Drawing ---------------------------------------------------------------------------------

/// Draw into the rectangle [pos, pos + size], fitted (aspect kept, centred).
pub fn draw_svg(dl: &mut DrawList, svg: &Svg, pos: Vec2, size: Vec2, params: &SvgDrawParams) {
    if svg.empty() || size.x <= 0.0 || size.y <= 0.0 { return; }
    let vb = svg.view_box;
    let (sx, sy) = (size.x / vb.z, size.y / vb.w);
    let s = if sx < sy { sx } else { sy };
    let mut o = Vec2::new(pos.x + (size.x - vb.z * s) * 0.5 - vb.x * s, pos.y + (size.y - vb.w * s) * 0.5 - vb.y * s);
    if params.pixel_snap {
        o.x = (o.x + 0.5).floor();
        o.y = (o.y + 0.5).floor();
    }
    let tint = |c: Color, current: bool| {
        let base = if current { params.current_color } else { c };
        let a = base.a() as f32 * (if current { c.a() as f32 / 255.0 } else { 1.0 }) * params.opacity;
        Color::rgba(base.r(), base.g(), base.b(), (if a < 0.0 { 0.0 } else if a > 255.0 { 255.0 } else { a + 0.5 }) as u8)
    };
    let mut pts: Vec<Vec2> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for sh in &svg.shapes {
        pts.clear();
        counts.clear();
        for c in sh.first_contour..sh.first_contour + sh.contour_count {
            let (s0, n) = (svg.contour_start[c as usize] as usize, svg.contour_size(c) as usize);
            counts.push(n);
            for i in 0..n { pts.push(Vec2::new(o.x + svg.points[s0 + i].x * s, o.y + svg.points[s0 + i].y * s)); }
        }
        let mut spans: Vec<&[Vec2]> = Vec::with_capacity(counts.len());
        let mut acc = 0;
        for &n in &counts {
            spans.push(&pts[acc..acc + n]);
            acc += n;
        }
        if sh.fill.a() != 0 { fill_contours(dl, &spans, tint(sh.fill, sh.fill_current), sh.fill_rule); }
        if sh.stroke.a() != 0 && sh.stroke_width > 0.0 {
            let mut st = Stroke::with(tint(sh.stroke, sh.stroke_current), sh.stroke_width * s * params.stroke_scale, sh.cap, sh.join);
            st.miter_limit = sh.miter_limit;
            st.trim_end = params.trim_end;
            for (c, span) in spans.iter().enumerate() {
                stroke_path(dl, span, &st, svg.contour_closed[sh.first_contour as usize + c] != 0);
            }
        }
    }
}

impl Context {
    /// Widget: reserve `size` at the cursor and draw the SVG tinted with
    /// `tint` (`Color(0)` = the current text colour).
    ///
    /// Uses `tint = Color(0)`; [`svg_image_with`](Self::svg_image_with) takes every argument.
    pub fn svg_image(&mut self, svg: &Svg, size: Vec2) { self.svg_image_with(svg, size, Color(0)) }
    /// [`svg_image`](Self::svg_image) with every argument.
    ///
    /// Widget: reserve `size` at the cursor and draw the SVG tinted with
    /// `tint` (`Color(0)` = the current text colour).
    pub fn svg_image_with(&mut self, svg: &Svg, size: Vec2, tint: Color) {
        let p = self.get_cursor_screen_pos();
        self.dummy(size);
        if !self.is_item_visible() { return; }
        let current_color = if tint.0 != 0 { tint } else { self.style_color(StyleColor::Text, 1.0) };
        let dp = SvgDrawParams { current_color, ..Default::default() };
        if let Some(dl) = self.window_draw_list() { draw_svg(dl, svg, p, size, &dp); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_icon_documents() {
        let doc = r##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <title>x</title><g transform="translate(1,1)"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.35-4.35"/></g>
            <rect x="2" y="2" width="10" height="6" rx="2" fill="#f00" stroke="none"/></svg>"##;
        let mut svg = Svg::default();
        assert!(parse_svg(doc, &mut svg));
        assert_eq!(svg.view_box, Vec4::new(0.0, 0.0, 24.0, 24.0));
        assert_eq!(svg.shapes.len(), 3);
        assert!(svg.shapes[0].stroke_current);
        assert_eq!(svg.shapes[0].fill.a(), 0);
        assert_eq!(svg.shapes[0].cap, VectorCap::Round);
        assert_eq!(svg.shapes[2].fill, Color::rgba(255, 0, 0, 255));
        // The group translation reached the circle.
        let c0 = svg.contour_start[0] as usize;
        assert!((svg.points[c0].x - 12.0).abs() < 1e-3);
        let mut dl = DrawList::new();
        dl.reset_for_new_frame();
        draw_svg(&mut dl, &svg, Vec2::ZERO, Vec2::new(48.0, 48.0), &SvgDrawParams::default());
        assert!(dl.vtx_count() > 0);
        assert!(!parse_svg("<svg><path d='M0 0", &mut svg));
        assert!(svg.empty());
    }

    #[test]
    fn path_data_with_arcs() {
        let mut p = VectorPath::new();
        assert!(append_svg_path("M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0z", &mut p));
        assert_eq!(p.contour_count(), 1);
        assert!(p.length() > 60.0);
        let mut svg = Svg::default();
        assert!(parse_svg_path("M0 0L10 10", &mut svg, &SvgShape::default(), Vec4::new(0.0, 0.0, 24.0, 24.0)));
        assert_eq!(svg.shapes.len(), 1);
    }
}
