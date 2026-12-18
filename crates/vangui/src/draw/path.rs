//! Vector paths + SVG documents (port of `src/draw/vg_vector.vg` and the
//! path / document half of `include/vangui/draw/vg_vector.h`).
//!
//! Parses the SVG path grammar into cubic / quadratic commands, flattens them
//! and emits them into the draw list. The SVG reader covers shapes, text,
//! linear gradients, linear transforms and a small CSS subset (tag / class /
//! id selectors; fill, stroke, stroke-width, font-size).

use crate::core::context::Context;
use crate::core::number_format::{atof, strtof};
use crate::core::style_types::StyleColor;
use crate::core::types::{dot, Color, Rect, Vec2};

/// Path command kind (`VgPathCommandType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PathCommandType {
    MoveTo,
    #[default]
    LineTo,
    CubicTo,
    QuadTo,
    Close,
}

/// One path command (`VgPathCommand`).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PathCommand {
    pub kind: PathCommandType,
    pub p1: Vec2,
    pub p2: Vec2,
    pub p3: Vec2,
}

/// A path with its paint (`VgPath`). A transparent `fill` / `stroke` means "none".
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub commands: Vec<PathCommand>,
    /// `Color(0)` = no fill.
    pub fill: Color,
    /// `Color(0)` = no stroke.
    pub stroke: Color,
    pub stroke_width: f32,
    /// Index into `SvgDocument::gradients`, -1 = solid.
    pub gradient: i32,
}

impl Default for Path {
    fn default() -> Self { Path { commands: Vec::new(), fill: Color(0), stroke: Color(0), stroke_width: 1.0, gradient: -1 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct SvgGradientStop {
    pub offset: f32,
    pub color: Color,
}

/// A linear gradient (`VgSvgGradient`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgGradient {
    pub id: String,
    /// objectBoundingBox units when both points are 0..1.
    pub p0: Vec2,
    pub p1: Vec2,
    pub stops: Vec<SvgGradientStop>,
}

impl Default for SvgGradient {
    fn default() -> Self { SvgGradient { id: String::new(), p0: Vec2::ZERO, p1: Vec2::new(1.0, 0.0), stops: Vec::new() } }
}

/// A text element (`VgSvgText`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgText {
    pub text: String,
    /// Baseline start, in SVG user units.
    pub pos: Vec2,
    pub size: f32,
    pub color: Color,
}

impl Default for SvgText {
    fn default() -> Self { SvgText { text: String::new(), pos: Vec2::ZERO, size: 16.0, color: Color::rgba(0, 0, 0, 255) } }
}

/// Flattened user-unit geometry for one path (`VgSvgPathCache`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SvgPathCache {
    pub points: Vec<Vec2>,
    pub closed: bool,
}

/// A parsed SVG document (`VgSvgDocument`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SvgDocument {
    pub width: f32,
    pub height: f32,
    pub paths: Vec<Path>,
    pub texts: Vec<SvgText>,
    pub gradients: Vec<SvgGradient>,
    /// One entry per path, in path order. Empty when the document was built by
    /// hand; svg_draw() then flattens on the fly.
    pub cached_geometry: Vec<SvgPathCache>,
}

#[inline]
fn is_space(c: u8) -> bool { matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) }

/// `std::strtof`-driven number scanner over a byte string.
struct NumberScanner<'a> {
    s: &'a str,
    p: usize,
}

impl<'a> NumberScanner<'a> {
    fn new(s: &'a str) -> Self { NumberScanner { s, p: 0 } }
    fn skip_sep(&mut self) {
        let b = self.s.as_bytes();
        while self.p < b.len() && (b[self.p] == b',' || is_space(b[self.p])) { self.p += 1; }
    }
    fn next(&mut self) -> Option<f32> {
        self.skip_sep();
        if self.p >= self.s.len() { return None; }
        let (v, used) = strtof(&self.s[self.p..])?;
        if used == 0 { return None; }
        self.p += used;
        Some(v)
    }
}

fn sample_cubic(a: Vec2, b: Vec2, c: Vec2, d: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
}

fn flatten_path(path: &Path, scale: f32, offset: Vec2) -> (Vec<Vec2>, bool) {
    let mut points = Vec::new();
    let (mut cur, mut start) = (Vec2::ZERO, Vec2::ZERO);
    let mut closed = false;
    let push = |points: &mut Vec<Vec2>, p: Vec2| points.push(p * scale + offset);
    for cmd in &path.commands {
        match cmd.kind {
            PathCommandType::MoveTo => {
                cur = cmd.p1;
                start = cur;
                push(&mut points, cur);
            }
            PathCommandType::LineTo => {
                cur = cmd.p1;
                push(&mut points, cur);
            }
            PathCommandType::CubicTo => {
                let (a, b, c, d) = (cur, cmd.p1, cmd.p2, cmd.p3);
                for s in 1..=16 { push(&mut points, sample_cubic(a, b, c, d, s as f32 / 16.0)); }
                cur = cmd.p3;
            }
            PathCommandType::QuadTo => {
                let (a, q, d) = (cur, cmd.p1, cmd.p2);
                let c1 = a + (q - a) * (2.0 / 3.0);
                let c2 = d + (q - d) * (2.0 / 3.0);
                for s in 1..=12 { push(&mut points, sample_cubic(a, c1, c2, d, s as f32 / 12.0)); }
                cur = d;
            }
            PathCommandType::Close => {
                closed = true;
                cur = start;
            }
        }
    }
    (points, closed)
}

fn attr(tag: &str, name: &str) -> String {
    let b = tag.as_bytes();
    let mut pos = 0usize;
    while let Some(found) = tag[pos..].find(name) {
        let at = pos + found;
        let boundary = at == 0 || (!b[at - 1].is_ascii_alphanumeric() && b[at - 1] != b'-' && b[at - 1] != b'_' && b[at - 1] != b':');
        let mut i = at + name.len();
        while i < b.len() && is_space(b[i]) { i += 1; }
        if boundary && i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && is_space(b[i]) { i += 1; }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let quote = b[i] as char;
                return match tag[i + 1..].find(quote) {
                    Some(e) => tag[i + 1..i + 1 + e].to_string(),
                    None => String::new(),
                };
            }
        }
        pos = at + name.len();
    }
    String::new()
}

fn num_attr(tag: &str, name: &str, fallback: f32) -> f32 {
    let v = attr(tag, name);
    if v.is_empty() { fallback } else { atof(&v) as f32 }
}

fn svg_hex_digit(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => 10 + (c - b'a') as i32,
        b'A'..=b'F' => 10 + (c - b'A') as i32,
        _ => -1,
    }
}

/// An SVG colour (#rgb, #rrggbb, #rrggbbaa, rgb(), a few names).
pub(crate) fn parse_color(s: &str) -> Option<Color> {
    if s.is_empty() || s == "none" || s == "transparent" { return None; }
    let b = s.as_bytes();
    if b[0] == b'#' {
        let h = &b[1..];
        if h.len() == 3 {
            let (r, g, bl) = (svg_hex_digit(h[0]), svg_hex_digit(h[1]), svg_hex_digit(h[2]));
            if r < 0 || g < 0 || bl < 0 { return None; }
            return Some(Color::rgba((r * 17) as u8, (g * 17) as u8, (bl * 17) as u8, 255));
        }
        if h.len() == 6 || h.len() == 8 {
            let mut v = [0i32; 8];
            for i in 0..h.len() {
                v[i] = svg_hex_digit(h[i]);
                if v[i] < 0 { return None; }
            }
            let a = if h.len() == 8 { (v[6] * 16 + v[7]) as u8 } else { 255 };
            return Some(Color::rgba((v[0] * 16 + v[1]) as u8, (v[2] * 16 + v[3]) as u8, (v[4] * 16 + v[5]) as u8, a));
        }
        return None;
    }
    if s.starts_with("rgb(") {
        let mut c = [0i32; 3];
        let mut i = 4usize;
        for ck in c.iter_mut() {
            while i < b.len() && (b[i] == b' ' || b[i] == b',') { i += 1; }
            let mut v = 0i32;
            let mut any = false;
            while i < b.len() && b[i].is_ascii_digit() {
                v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i32);
                i += 1;
                any = true;
            }
            *ck = if any { v.clamp(0, 255) } else { 0 };
        }
        return Some(Color::rgba(c[0] as u8, c[1] as u8, c[2] as u8, 255));
    }
    const NAMED: [(&str, u8, u8, u8); 10] = [
        ("black", 0, 0, 0), ("white", 255, 255, 255), ("red", 220, 50, 50), ("green", 60, 170, 90), ("blue", 60, 110, 220),
        ("gray", 128, 128, 128), ("grey", 128, 128, 128), ("orange", 230, 140, 40), ("purple", 150, 90, 200), ("yellow", 230, 210, 60),
    ];
    NAMED.iter().find(|n| n.0 == s).map(|n| Color::rgba(n.1, n.2, n.3, 255))
}

// -- CSS subset ----------------------------------------------------------------

fn trim_view(s: &str) -> &str {
    let b = s.as_bytes();
    let (mut a, mut e) = (0, b.len());
    while a < e && is_space(b[a]) { a += 1; }
    while e > a && is_space(b[e - 1]) { e -= 1; }
    &s[a..e]
}

fn class_list_has(classes: &str, name: &str) -> bool {
    let b = classes.as_bytes();
    let mut pos = 0;
    while pos < b.len() {
        while pos < b.len() && is_space(b[pos]) { pos += 1; }
        let start = pos;
        while pos < b.len() && !is_space(b[pos]) { pos += 1; }
        if pos > start && &classes[start..pos] == name { return true; }
    }
    false
}

#[derive(Clone, Debug, Default)]
struct CssDecl {
    has_fill: bool,
    has_stroke: bool,
    has_width: bool,
    has_font_size: bool,
    fill: String,
    stroke: String,
    width: f32,
    font_size: f32,
}

impl CssDecl {
    fn new() -> CssDecl { CssDecl { width: 1.0, font_size: 16.0, ..Default::default() } }
    fn set(&mut self, prop: &str, value: &str) {
        match prop {
            "fill" => {
                self.has_fill = true;
                self.fill = value.to_string();
            }
            "stroke" => {
                self.has_stroke = true;
                self.stroke = value.to_string();
            }
            "stroke-width" => {
                self.has_width = true;
                self.width = NumberScanner::new(value).next().unwrap_or(1.0);
            }
            "font-size" => {
                self.has_font_size = true;
                self.font_size = NumberScanner::new(value).next().unwrap_or(16.0);
            }
            _ => {}
        }
    }
}

fn merge_decl(dst: &mut CssDecl, src: &CssDecl) {
    if src.has_fill {
        dst.has_fill = true;
        dst.fill = src.fill.clone();
    }
    if src.has_stroke {
        dst.has_stroke = true;
        dst.stroke = src.stroke.clone();
    }
    if src.has_width {
        dst.has_width = true;
        dst.width = src.width;
    }
    if src.has_font_size {
        dst.has_font_size = true;
        dst.font_size = src.font_size;
    }
}

fn parse_declarations(mut text: &str, out: &mut CssDecl) {
    while !text.is_empty() {
        let semi = text.find(';');
        let decl = trim_view(match semi { Some(s) => &text[..s], None => text });
        if let Some(colon) = decl.find(':') {
            let prop = trim_view(&decl[..colon]).to_ascii_lowercase();
            out.set(&prop, trim_view(&decl[colon + 1..]));
        }
        match semi {
            None => break,
            Some(s) => text = &text[s + 1..],
        }
    }
}

const COMBINATORS: [char; 7] = [' ', '\t', '\r', '\n', '>', '+', '~'];

fn find_first_of(s: &str, from: usize, set: &[u8]) -> Option<usize> {
    s.as_bytes()[from..].iter().position(|c| set.contains(c)).map(|p| p + from)
}

fn selector_specificity(selector: &str) -> i32 {
    let selector = trim_view(selector);
    if selector.is_empty() || selector.contains(COMBINATORS) { return -1; }
    let b = selector.as_bytes();
    let mut spec = 0;
    let mut i = 0usize;
    if b[0] == b'*' {
        i += 1;
    } else if b[0] != b'.' && b[0] != b'#' {
        let end = find_first_of(selector, 0, b".#").unwrap_or(selector.len());
        spec += 1;
        i = end;
    }
    while i < b.len() {
        let kind = b[i];
        i += 1;
        let end = find_first_of(selector, i, b".#").unwrap_or(selector.len());
        if end == i { return -1; }
        spec += if kind == b'#' { 100 } else if kind == b'.' { 10 } else { 0 };
        i = end;
    }
    spec
}

fn match_selector(selector: &str, tag: &str, id: &str, classes: &str) -> i32 {
    let selector = trim_view(selector);
    if selector.is_empty() || selector.contains(COMBINATORS) { return -1; }
    let b = selector.as_bytes();
    let mut spec = 0;
    let mut i = 0usize;
    if b[0] == b'*' {
        i += 1;
    } else if b[0] != b'.' && b[0] != b'#' {
        let end = find_first_of(selector, 0, b".#").unwrap_or(selector.len());
        if &selector[..end] != tag { return -1; }
        spec += 1;
        i = end;
    }
    while i < b.len() {
        let kind = b[i];
        i += 1;
        let end = find_first_of(selector, i, b".#").unwrap_or(selector.len());
        let name = &selector[i..end];
        if name.is_empty() { return -1; }
        match kind {
            b'.' => {
                if !class_list_has(classes, name) { return -1; }
                spec += 10;
            }
            b'#' => {
                if id != name { return -1; }
                spec += 100;
            }
            _ => return -1,
        }
        i = end;
    }
    spec
}

#[derive(Clone, Debug)]
struct CssRule {
    selector: String,
    specificity: i32,
    decl: CssDecl,
}

fn strip_css_comments(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            i = match text[i + 2..].find("*/") { Some(e) => i + 2 + e + 2, None => b.len() };
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_css(svg: &str, rules: &mut Vec<CssRule>) {
    let mut pos = 0usize;
    while let Some(f) = svg[pos..].find("<style") {
        let at = pos + f;
        let Some(gt) = svg[at..].find('>').map(|g| at + g) else { break };
        let Some(close) = svg[gt..].find("</style>").map(|c| gt + c) else { break };
        let body = strip_css_comments(&svg[gt + 1..close]);
        let mut cursor = 0usize;
        while let Some(open) = body[cursor..].find('{').map(|o| cursor + o) {
            let Some(end) = body[open..].find('}').map(|e| open + e) else { break };
            let mut decl = CssDecl::new();
            parse_declarations(&body[open + 1..end], &mut decl);
            let selectors = &body[cursor..open];
            let mut start = 0usize;
            while start <= selectors.len() {
                let comma = selectors[start..].find(',').map(|c| start + c);
                let selector = trim_view(match comma { Some(c) => &selectors[start..c], None => &selectors[start..] });
                let specificity = selector_specificity(selector);
                if specificity >= 0 { rules.push(CssRule { selector: selector.to_string(), specificity, decl: decl.clone() }); }
                match comma {
                    None => break,
                    Some(c) => start = c + 1,
                }
            }
            cursor = end + 1;
        }
        pos = close + 8;
    }
    rules.sort_by_key(|r| r.specificity); // stable
}

fn element_style(tag: &str, tag_name: &str, rules: &[CssRule]) -> CssDecl {
    let mut style = CssDecl::new();
    let (fill, stroke, width) = (attr(tag, "fill"), attr(tag, "stroke"), attr(tag, "stroke-width"));
    if !fill.is_empty() { style.set("fill", &fill); }
    if !stroke.is_empty() { style.set("stroke", &stroke); }
    if !width.is_empty() { style.set("stroke-width", &width); }
    let (id, classes) = (attr(tag, "id"), attr(tag, "class"));
    for rule in rules {
        if match_selector(&rule.selector, tag_name, &id, &classes) >= 0 { merge_decl(&mut style, &rule.decl); }
    }
    let inline_style = attr(tag, "style");
    if !inline_style.is_empty() { parse_declarations(&inline_style, &mut style); }
    style
}

fn gradient_index(document: &SvgDocument, id: &str) -> i32 { document.gradients.iter().position(|g| g.id == id).map_or(-1, |i| i as i32) }

/// (colour, gradient index) of a paint value; `None` when it paints nothing.
fn paint_value(value: &str, document: &SvgDocument) -> Option<(Color, i32)> {
    if value.is_empty() || value == "none" || value == "transparent" { return None; }
    if value.starts_with("url(") {
        let hash = value.find('#')?;
        let close = value[hash..].find(')').map(|c| hash + c)?;
        let g = gradient_index(document, &value[hash + 1..close]);
        return if g >= 0 { Some((Color::rgba(0, 0, 0, 255), g)) } else { None };
    }
    parse_color(value).map(|c| (c, -1))
}

fn add_command(path: &mut Path, kind: PathCommandType, p1: Vec2, p2: Vec2, p3: Vec2) { path.commands.push(PathCommand { kind, p1, p2, p3 }); }

fn rect_path(x: f32, y: f32, w: f32, h: f32) -> Path {
    let mut path = Path::default();
    let z = Vec2::ZERO;
    add_command(&mut path, PathCommandType::MoveTo, Vec2::new(x, y), z, z);
    add_command(&mut path, PathCommandType::LineTo, Vec2::new(x + w, y), z, z);
    add_command(&mut path, PathCommandType::LineTo, Vec2::new(x + w, y + h), z, z);
    add_command(&mut path, PathCommandType::LineTo, Vec2::new(x, y + h), z, z);
    add_command(&mut path, PathCommandType::Close, z, z, z);
    path
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    let k = 0.552_284_8_f32;
    let mut path = Path::default();
    let z = Vec2::ZERO;
    add_command(&mut path, PathCommandType::MoveTo, Vec2::new(cx + rx, cy), z, z);
    add_command(&mut path, PathCommandType::CubicTo, Vec2::new(cx + rx, cy + ry * k), Vec2::new(cx + rx * k, cy + ry), Vec2::new(cx, cy + ry));
    add_command(&mut path, PathCommandType::CubicTo, Vec2::new(cx - rx * k, cy + ry), Vec2::new(cx - rx, cy + ry * k), Vec2::new(cx - rx, cy));
    add_command(&mut path, PathCommandType::CubicTo, Vec2::new(cx - rx, cy - ry * k), Vec2::new(cx - rx * k, cy - ry), Vec2::new(cx, cy - ry));
    add_command(&mut path, PathCommandType::CubicTo, Vec2::new(cx + rx * k, cy - ry), Vec2::new(cx + rx, cy - ry * k), Vec2::new(cx + rx, cy));
    add_command(&mut path, PathCommandType::Close, z, z, z);
    path
}

fn points_path(points: &str, close: bool) -> Path {
    let mut path = Path::default();
    let mut scan = NumberScanner::new(points);
    let mut first = true;
    let z = Vec2::ZERO;
    while let Some(x) = scan.next() {
        let Some(y) = scan.next() else { break };
        add_command(&mut path, if first { PathCommandType::MoveTo } else { PathCommandType::LineTo }, Vec2::new(x, y), z, z);
        first = false;
    }
    if close { add_command(&mut path, PathCommandType::Close, z, z, z); }
    path
}

// -- SVG transforms ------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct SvgXf {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Default for SvgXf {
    fn default() -> Self { SvgXf { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 } }
}

fn xf_apply(m: &SvgXf, p: Vec2) -> Vec2 { Vec2::new(m.a * p.x + m.c * p.y + m.e, m.b * p.x + m.d * p.y + m.f) }

fn xf_mul(m: &SvgXf, n: &SvgXf) -> SvgXf {
    SvgXf {
        a: m.a * n.a + m.c * n.b,
        b: m.b * n.a + m.d * n.b,
        c: m.a * n.c + m.c * n.d,
        d: m.b * n.c + m.d * n.d,
        e: m.a * n.e + m.c * n.f + m.e,
        f: m.b * n.e + m.d * n.f + m.f,
    }
}

fn parse_transform(text: &str) -> SvgXf {
    let mut result = SvgXf::default();
    let b = text.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && (is_space(b[i]) || b[i] == b',') { i += 1; }
        let name_start = i;
        while i < b.len() && b[i].is_ascii_alphabetic() { i += 1; }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = &text[name_start..i];
        while i < b.len() && is_space(b[i]) { i += 1; }
        if i >= b.len() || b[i] != b'(' { continue; }
        let open = i + 1;
        let Some(close) = text[open..].find(')').map(|c| open + c) else { break };
        let mut scan = NumberScanner::new(&text[open..close]);
        let mut v = [0.0f32; 6];
        let mut count = 0usize;
        while count < 6 {
            match scan.next() {
                Some(x) => {
                    v[count] = x;
                    count += 1;
                }
                None => break,
            }
        }
        let mut op = SvgXf::default();
        match name {
            "translate" => {
                op.e = if count > 0 { v[0] } else { 0.0 };
                op.f = if count > 1 { v[1] } else { 0.0 };
            }
            "scale" => {
                op.a = if count > 0 { v[0] } else { 1.0 };
                op.d = if count > 1 { v[1] } else { op.a };
            }
            "rotate" => {
                let angle = (if count > 0 { v[0] } else { 0.0 }) * 0.017_453_292_f32;
                let (cs, sn) = (angle.cos(), angle.sin());
                op.a = cs;
                op.b = sn;
                op.c = -sn;
                op.d = cs;
                if count >= 3 {
                    let to_origin = SvgXf { e: -v[1], f: -v[2], ..Default::default() };
                    let back = SvgXf { e: v[1], f: v[2], ..Default::default() };
                    op = xf_mul(&xf_mul(&back, &op), &to_origin);
                }
            }
            _ => {}
        }
        result = xf_mul(&result, &op);
        i = close + 1;
    }
    result
}

fn transform_path(path: &mut Path, m: &SvgXf) {
    for cmd in &mut path.commands {
        cmd.p1 = xf_apply(m, cmd.p1);
        cmd.p2 = xf_apply(m, cmd.p2);
        cmd.p3 = xf_apply(m, cmd.p3);
    }
}

// -- Linear gradients ------------------------------------------------------------

fn parse_offset(text: &str) -> f32 {
    let mut r = atof(text) as f32;
    if text.contains('%') { r /= 100.0; }
    r.clamp(0.0, 1.0)
}

fn parse_linear_gradients(svg: &str, out: &mut SvgDocument) {
    let mut pos = 0usize;
    while let Some(f) = svg[pos..].find("<linearGradient") {
        let at = pos + f;
        let Some(gt) = svg[at..].find('>').map(|g| at + g) else { break };
        let tag = &svg[at + 1..gt];
        let mut gradient = SvgGradient {
            id: attr(tag, "id"),
            p0: Vec2::new(num_attr(tag, "x1", 0.0), num_attr(tag, "y1", 0.0)),
            p1: Vec2::new(num_attr(tag, "x2", 1.0), num_attr(tag, "y2", 0.0)),
            stops: Vec::new(),
        };
        let close = svg[gt..].find("</linearGradient>").map(|c| gt + c);
        let end = close.unwrap_or(gt + 1);
        let body = &svg[gt + 1..end];
        let mut stop_pos = 0usize;
        while let Some(sf) = body[stop_pos..].find("<stop") {
            let sat = stop_pos + sf;
            let Some(stop_gt) = body[sat..].find('>').map(|g| sat + g) else { break };
            let stop = &body[sat + 1..stop_gt];
            let offset = parse_offset(&attr(stop, "offset"));
            let mut color = parse_color(&attr(stop, "stop-color")).unwrap_or(Color::rgba(0, 0, 0, 255));
            let opacity = attr(stop, "stop-opacity");
            if !opacity.is_empty() {
                let alpha = (atof(&opacity) as f32).clamp(0.0, 1.0);
                color = Color::rgba(color.r(), color.g(), color.b(), (alpha * 255.0).round() as u8);
            }
            gradient.stops.push(SvgGradientStop { offset, color });
            stop_pos = stop_gt + 1;
        }
        gradient.stops.sort_by(|a, b| a.offset.partial_cmp(&b.offset).unwrap_or(std::cmp::Ordering::Equal));
        if !gradient.id.is_empty() { out.gradients.push(gradient); }
        pos = match close { None => end, Some(_) => end + 17 };
    }
}

fn svg_mix_color(a: Color, b: Color, t: f32) -> Color {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color::rgba(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

fn gradient_sample(gradient: &SvgGradient, t: f32) -> Color {
    let (Some(first), Some(last)) = (gradient.stops.first(), gradient.stops.last()) else { return Color::rgba(0, 0, 0, 255) };
    let t = t.clamp(0.0, 1.0);
    if t <= first.offset { return first.color; }
    for i in 1..gradient.stops.len() {
        let hi = &gradient.stops[i];
        if t > hi.offset { continue; }
        let lo = &gradient.stops[i - 1];
        let span = hi.offset - lo.offset;
        return svg_mix_color(lo.color, hi.color, if span > 0.0001 { (t - lo.offset) / span } else { 1.0 });
    }
    last.color
}

fn draw_gradient_poly(dl: &mut crate::draw::draw_list::DrawList, points: &[Vec2], gradient: &SvgGradient, offset: Vec2, scale: f32) {
    if points.len() < 3 || gradient.stops.len() < 2 { return; }
    let mut bounds = Rect::new(points[0], points[0]);
    for p in points {
        bounds.min.x = bounds.min.x.min(p.x);
        bounds.min.y = bounds.min.y.min(p.y);
        bounds.max.x = bounds.max.x.max(p.x);
        bounds.max.y = bounds.max.y.max(p.y);
    }
    let width = bounds.max.x - bounds.min.x;
    let height = bounds.max.y - bounds.min.y;
    if width <= 0.0 || height <= 0.0 { return; }
    let object_box = gradient.p0.x.abs() <= 1.0 && gradient.p0.y.abs() <= 1.0 && gradient.p1.x.abs() <= 1.0 && gradient.p1.y.abs() <= 1.0;
    let a = if object_box {
        Vec2::new(bounds.min.x + gradient.p0.x * width, bounds.min.y + gradient.p0.y * height)
    } else {
        offset + gradient.p0 * scale
    };
    let b = if object_box {
        Vec2::new(bounds.min.x + gradient.p1.x * width, bounds.min.y + gradient.p1.y * height)
    } else {
        offset + gradient.p1 * scale
    };
    let dir = b - a;
    let denom = dot(dir, dir);
    let fallback_dir = Vec2::new(width, 0.0);
    let sample = |p: Vec2| {
        let t = if denom > 0.0001 { dot(p - a, dir) / denom } else { dot(p - bounds.min, fallback_dir) / (width * width) };
        gradient_sample(gradient, t)
    };
    const BANDS: i32 = 40;
    let mut crossings: Vec<f32> = Vec::with_capacity(points.len());
    for band in 0..BANDS {
        let y0 = bounds.min.y + height * band as f32 / BANDS as f32;
        let y1 = bounds.min.y + height * (band + 1) as f32 / BANDS as f32;
        let ym = (y0 + y1) * 0.5;
        crossings.clear();
        for i in 0..points.len() {
            let (p, q) = (points[i], points[(i + 1) % points.len()]);
            if (p.y <= ym) == (q.y <= ym) { continue; }
            crossings.push(p.x + (ym - p.y) * (q.x - p.x) / (q.y - p.y));
        }
        crossings.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut i = 0;
        while i + 1 < crossings.len() {
            let (x0, x1) = (crossings[i], crossings[i + 1]);
            if x1 - x0 > 0.01 {
                dl.add_rect_filled_multicolor(Vec2::new(x0, y0), Vec2::new(x1, y1), sample(Vec2::new(x0, y0)), sample(Vec2::new(x1, y0)),
                                              sample(Vec2::new(x1, y1)), sample(Vec2::new(x0, y1)));
            }
            i += 2;
        }
    }
}

fn decode_entities(text: &str) -> String {
    let b = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'&' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let semi = text[i..].find(';').map(|s| i + s);
        match semi {
            Some(s) if s - i <= 8 => {
                match &text[i + 1..s] {
                    "amp" => out.push(b'&'),
                    "lt" => out.push(b'<'),
                    "gt" => out.push(b'>'),
                    "quot" => out.push(b'"'),
                    "apos" => out.push(b'\''),
                    _ => out.extend_from_slice(&b[i..=s]),
                }
                i = s + 1;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses an SVG path `d` string (M L H V C S Q T Z, absolute and relative).
pub fn path_parse_svg(d: &str, out: &mut Path) -> bool {
    out.commands.clear();
    let mut scan = NumberScanner::new(d);
    let b = d.as_bytes();
    let (mut cur, mut start, mut ctrl) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
    let mut cmd = 0u8;
    let mut prev = 0u8;
    let z = Vec2::ZERO;
    loop {
        scan.skip_sep();
        if scan.p >= b.len() { break; }
        if b[scan.p].is_ascii_alphabetic() {
            cmd = b[scan.p];
            scan.p += 1;
        } else if cmd == 0 {
            return false;
        }
        let rel = cmd.is_ascii_lowercase();
        let up = cmd.to_ascii_uppercase();
        macro_rules! num {
            () => {
                match scan.next() {
                    Some(v) => v,
                    None => return false,
                }
            };
        }
        match up {
            b'M' => {
                let (a, bb) = (num!(), num!());
                let mut p = Vec2::new(a, bb);
                if rel { p += cur; }
                add_command(out, PathCommandType::MoveTo, p, z, z);
                cur = p;
                start = p;
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let (a, bb) = (num!(), num!());
                let mut p = Vec2::new(a, bb);
                if rel { p += cur; }
                add_command(out, PathCommandType::LineTo, p, z, z);
                cur = p;
            }
            b'H' => {
                let a = num!();
                cur.x = if rel { cur.x + a } else { a };
                add_command(out, PathCommandType::LineTo, cur, z, z);
            }
            b'V' => {
                let bb = num!();
                cur.y = if rel { cur.y + bb } else { bb };
                add_command(out, PathCommandType::LineTo, cur, z, z);
            }
            b'C' => {
                let (a, bb, c, e, f, g) = (num!(), num!(), num!(), num!(), num!(), num!());
                let (mut p1, mut p2, mut p3) = (Vec2::new(a, bb), Vec2::new(c, e), Vec2::new(f, g));
                if rel {
                    p1 += cur;
                    p2 += cur;
                    p3 += cur;
                }
                add_command(out, PathCommandType::CubicTo, p1, p2, p3);
                ctrl = p2;
                cur = p3;
            }
            b'S' => {
                let (a, bb, c, e) = (num!(), num!(), num!(), num!());
                let p1 = if prev == b'C' || prev == b'S' { cur * 2.0 - ctrl } else { cur };
                let (mut p2, mut p3) = (Vec2::new(a, bb), Vec2::new(c, e));
                if rel {
                    p2 += cur;
                    p3 += cur;
                }
                add_command(out, PathCommandType::CubicTo, p1, p2, p3);
                ctrl = p2;
                cur = p3;
            }
            b'Q' => {
                let (a, bb, c, e) = (num!(), num!(), num!(), num!());
                let (mut p1, mut p2) = (Vec2::new(a, bb), Vec2::new(c, e));
                if rel {
                    p1 += cur;
                    p2 += cur;
                }
                add_command(out, PathCommandType::QuadTo, p1, p2, z);
                ctrl = p1;
                cur = p2;
            }
            b'T' => {
                let (a, bb) = (num!(), num!());
                let p1 = if prev == b'Q' || prev == b'T' { cur * 2.0 - ctrl } else { cur };
                let mut p2 = Vec2::new(a, bb);
                if rel { p2 += cur; }
                add_command(out, PathCommandType::QuadTo, p1, p2, z);
                ctrl = p1;
                cur = p2;
            }
            b'Z' => {
                add_command(out, PathCommandType::Close, z, z, z);
                cur = start;
            }
            _ => return false,
        }
        prev = up;
    }
    !out.commands.is_empty()
}

/// Bounds of a path's flattened points.
pub fn path_bounds(path: &Path) -> Rect {
    let (points, _) = flatten_path(path, 1.0, Vec2::ZERO);
    let Some(&p0) = points.first() else { return Rect::default() };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (p0.x, p0.x, p0.y, p0.y);
    for p in &points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    Rect::new(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
}

/// Parses a small SVG subset: svg, path, rect, circle, ellipse, line,
/// polyline, polygon and text, with fill / stroke / stroke-width, linear
/// gradients and translate / scale / rotate transforms. A `<style>` block
/// supports simple tag / class / id selectors; inline style attributes
/// override them. Nested groups are not supported.
pub fn svg_parse(svg: &str, out: &mut SvgDocument) -> bool {
    *out = SvgDocument::default();
    parse_linear_gradients(svg, out);
    let mut css_rules = Vec::new();
    parse_css(svg, &mut css_rules);
    let Some(root_end) = svg.find('>') else { return false };
    let root = &svg[..root_end];
    out.width = num_attr(root, "width", 0.0);
    out.height = num_attr(root, "height", 0.0);
    let z = Vec2::ZERO;
    let mut pos = root_end + 1;
    while pos < svg.len() {
        let Some(lt) = svg[pos..].find('<').map(|l| pos + l) else { break };
        let Some(gt) = svg[lt + 1..].find('>').map(|g| lt + 1 + g) else { break };
        let tag = &svg[lt + 1..gt];
        pos = gt + 1;
        if tag.is_empty() || matches!(tag.as_bytes()[0], b'/' | b'!' | b'?') { continue; }
        let name_end = find_first_of(tag, 0, b" \t\r\n/").unwrap_or(tag.len());
        let name = &tag[..name_end];

        if name == "text" {
            let Some(close) = svg[pos..].find("</text>").map(|c| pos + c) else { break };
            let body = &svg[pos..close];
            let mut content: Vec<u8> = Vec::new();
            let mut inside_tag = false;
            for &c in body.as_bytes() {
                if c == b'<' {
                    inside_tag = true;
                    continue;
                }
                if c == b'>' {
                    inside_tag = false;
                    continue;
                }
                if !inside_tag { content.push(c); }
            }
            let content = decode_entities(&String::from_utf8_lossy(&content));
            let content = trim_view(&content).to_string();
            if !content.is_empty() {
                let mut t = SvgText { text: content, pos: Vec2::new(num_attr(tag, "x", 0.0), num_attr(tag, "y", 0.0)), ..Default::default() };
                let ts = element_style(tag, "text", &css_rules);
                t.size = if ts.has_font_size { ts.font_size } else { 16.0 };
                let mut color = Color::rgba(0, 0, 0, 255);
                if ts.has_fill {
                    match paint_value(&ts.fill, out) {
                        Some((c, g)) if g < 0 => color = c,
                        _ => {
                            if ts.fill == "none" || ts.fill == "transparent" { color = Color::rgba(0, 0, 0, 0); }
                        }
                    }
                }
                t.color = color;
                let xf = parse_transform(&attr(tag, "transform"));
                t.pos = xf_apply(&xf, t.pos);
                let det = (xf.a * xf.d - xf.b * xf.c).abs();
                if det > 0.0001 { t.size *= det.sqrt(); }
                out.texts.push(t);
            }
            pos = close + 7;
            continue;
        }

        let mut path = Path::default();
        let ok = match name {
            "path" => {
                let d = attr(tag, "d");
                !d.is_empty() && path_parse_svg(&d, &mut path)
            }
            "rect" => {
                path = rect_path(num_attr(tag, "x", 0.0), num_attr(tag, "y", 0.0), num_attr(tag, "width", 0.0), num_attr(tag, "height", 0.0));
                true
            }
            "circle" => {
                let r = num_attr(tag, "r", 0.0);
                path = ellipse_path(num_attr(tag, "cx", 0.0), num_attr(tag, "cy", 0.0), r, r);
                r > 0.0
            }
            "ellipse" => {
                path = ellipse_path(num_attr(tag, "cx", 0.0), num_attr(tag, "cy", 0.0), num_attr(tag, "rx", 0.0), num_attr(tag, "ry", 0.0));
                true
            }
            "line" => {
                add_command(&mut path, PathCommandType::MoveTo, Vec2::new(num_attr(tag, "x1", 0.0), num_attr(tag, "y1", 0.0)), z, z);
                add_command(&mut path, PathCommandType::LineTo, Vec2::new(num_attr(tag, "x2", 0.0), num_attr(tag, "y2", 0.0)), z, z);
                true
            }
            "polyline" | "polygon" => {
                path = points_path(&attr(tag, "points"), name == "polygon");
                !path.commands.is_empty()
            }
            _ => false,
        };
        if !ok { continue; }
        transform_path(&mut path, &parse_transform(&attr(tag, "transform")));
        let ss = element_style(tag, name, &css_rules);
        if ss.has_fill {
            match paint_value(&ss.fill, out) {
                Some((c, g)) => {
                    if g >= 0 {
                        path.gradient = g;
                        path.fill = Color(0);
                    } else {
                        path.fill = c;
                    }
                }
                None => path.fill = if ss.fill.starts_with("url(") { Color::rgba(0, 0, 0, 255) } else { Color(0) },
            }
        } else {
            path.fill = if name == "line" || name == "polyline" { Color(0) } else { Color::rgba(0, 0, 0, 255) };
        }
        if ss.has_stroke {
            if ss.stroke.is_empty() || ss.stroke == "none" || ss.stroke == "transparent" {
                path.stroke = Color(0);
            } else if let Some(c) = parse_color(&ss.stroke) {
                path.stroke = c;
            }
        }
        path.stroke_width = if ss.has_width { ss.width.max(0.0) } else { 1.0 };
        out.paths.push(path);
    }
    out.cached_geometry = out
        .paths
        .iter()
        .map(|p| {
            let (points, closed) = flatten_path(p, 1.0, Vec2::ZERO);
            SvgPathCache { points, closed }
        })
        .collect();
    if out.width <= 0.0 || out.height <= 0.0 {
        let mut bounds = Rect::default();
        let mut first = true;
        for p in &out.paths {
            let b = path_bounds(p);
            if first {
                bounds = b;
                first = false;
            } else {
                bounds = Rect::new(Vec2::new(bounds.min.x.min(b.min.x), bounds.min.y.min(b.min.y)), Vec2::new(bounds.max.x.max(b.max.x), bounds.max.y.max(b.max.y)));
            }
        }
        if !first {
            if out.width <= 0.0 { out.width = bounds.max.x.max(1.0); }
            if out.height <= 0.0 { out.height = bounds.max.y.max(1.0); }
        }
    }
    out.width = out.width.max(1.0);
    out.height = out.height.max(1.0);
    !out.paths.is_empty() || !out.texts.is_empty()
}

impl Context {
    /// Draws a path at the current cursor without advancing layout.
    ///
    /// Uses `scale = 1.0`; [`path_draw_with`](Self::path_draw_with) takes every argument.
    pub fn path_draw(&mut self, path: &Path) { self.path_draw_with(path, 1.0) }
    /// [`path_draw`](Self::path_draw) with every argument.
    ///
    /// Draws a path at the current cursor without advancing layout.
    pub fn path_draw_with(&mut self, path: &Path, scale: f32) {
        let Some(w) = self.current_window_for_items() else { return };
        if path.commands.is_empty() { return; }
        let cursor = self.win(w).cursor;
        let (points, _) = flatten_path(path, scale, cursor);
        if points.len() < 2 { return; }
        let text_col = self.style_color(StyleColor::Text, 1.0);
        let dl = &mut self.win_mut(w).draw_list;
        if path.fill.0 != 0 { dl.add_concave_poly_filled(&points, path.fill); }
        if path.stroke.0 != 0 { dl.add_polyline_with(&points, path.stroke, false, (path.stroke_width * scale).max(0.5)); }
        if path.fill.0 == 0 && path.stroke.0 == 0 { dl.add_polyline(&points, text_col, false); }
    }

    /// Draws the document scaled into `size`, advancing the layout by that size.
    ///
    /// Uses `size = Vec2::ZERO`; [`svg_draw_with`](Self::svg_draw_with) takes every argument.
    pub fn svg_draw(&mut self, document: &SvgDocument) { self.svg_draw_with(document, Vec2::ZERO) }
    /// [`svg_draw`](Self::svg_draw) with every argument.
    ///
    /// Draws the document scaled into `size`, advancing the layout by that size.
    pub fn svg_draw_with(&mut self, document: &SvgDocument, size: Vec2) {
        if document.paths.is_empty() && document.texts.is_empty() { return; }
        let Some(w) = self.current_window_for_items() else { return };
        let width = if size.x > 0.0 { size.x } else { document.width.max(1.0) };
        let height = if size.y > 0.0 { size.y } else { document.height.max(1.0) };
        let origin = self.win(w).cursor;
        self.dummy(Vec2::new(width, height));
        let scale = (width / document.width.max(1.0)).min(height / document.height.max(1.0));
        let offset = Vec2::new(origin.x + (width - document.width * scale) * 0.5, origin.y + (height - document.height * scale) * 0.5);
        self.win_mut(w).draw_list.push_clip_rect(Rect::new(origin, origin + Vec2::new(width, height)));
        let has_cache = document.cached_geometry.len() == document.paths.len();
        let mut pts = core::mem::take(&mut self.enh().svg_points);
        for (pi, path) in document.paths.iter().enumerate() {
            let fallback;
            let source: &[Vec2] = if has_cache && !document.cached_geometry[pi].points.is_empty() {
                &document.cached_geometry[pi].points
            } else {
                fallback = flatten_path(path, 1.0, Vec2::ZERO).0;
                &fallback
            };
            pts.clear();
            pts.extend(source.iter().map(|&p| p * scale + offset));
            if pts.len() < 2 { continue; }
            let dl = &mut self.win_mut(w).draw_list;
            if path.gradient >= 0 && (path.gradient as usize) < document.gradients.len() {
                draw_gradient_poly(dl, &pts, &document.gradients[path.gradient as usize], offset, scale);
            } else if path.fill.0 != 0 {
                dl.add_concave_poly_filled(&pts, path.fill);
            }
            if path.stroke.0 != 0 { dl.add_polyline_with(&pts, path.stroke, false, (path.stroke_width * scale).max(0.5)); }
        }
        self.enh().svg_points = pts;
        let base_size = self.style.font_size.max(1.0);
        let saved_scale = self.win(w).font_scale;
        for text in &document.texts {
            self.set_window_text_scale(w, saved_scale * (text.size * scale / base_size).max(0.1));
            let pos = Vec2::new(offset.x + text.pos.x * scale, offset.y + text.pos.y * scale - text.size * scale * 0.8);
            self.dl_text(crate::core::context::DrawTarget::Window(w), pos, text.color, text.text.as_bytes(), 0.0);
        }
        self.set_window_text_scale(w, saved_scale);
        self.win_mut(w).draw_list.pop_clip_rect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_path_grammar() {
        let mut p = Path::default();
        assert!(path_parse_svg("M10 10 h 20 v20 H10 Z m5,5 c1 1 2 2 3 3 s 4 4 5 5 q1 1 2 2 t3 3", &mut p));
        assert_eq!(p.commands[0].kind, PathCommandType::MoveTo);
        assert_eq!(p.commands[1].p1, Vec2::new(30.0, 10.0));
        assert_eq!(p.commands[4].kind, PathCommandType::Close);
        assert_eq!(p.commands[5].p1, Vec2::new(15.0, 15.0));
        let b = path_bounds(&p);
        assert!(b.max.x >= 30.0);
        assert!(!path_parse_svg("10 10", &mut p));
    }

    #[test]
    fn parses_documents_with_css_and_gradients() {
        let svg = r##"<svg width="100" height="50"><style>.a{fill:#ff0000} #b{stroke: blue; stroke-width: 3}</style>
            <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0"><stop offset="0%" stop-color="#000"/><stop offset="100%" stop-color="#fff" stop-opacity="0.5"/></linearGradient></defs>
            <rect class="a" x="0" y="0" width="10" height="10"/>
            <circle id="b" cx="20" cy="20" r="5" fill="none"/>
            <polygon points="0,0 10,0 5,8" fill="url(#g)"/>
            <text x="1" y="40" style="font-size: 12px" fill="green">Hi &amp; bye</text></svg>"##;
        let mut doc = SvgDocument::default();
        assert!(svg_parse(svg, &mut doc));
        assert_eq!(doc.width, 100.0);
        assert_eq!(doc.paths.len(), 3);
        assert_eq!(doc.paths[0].fill, Color::rgba(255, 0, 0, 255));
        assert_eq!(doc.paths[1].fill, Color(0));
        assert_eq!(doc.paths[1].stroke, Color::rgba(60, 110, 220, 255));
        assert_eq!(doc.paths[1].stroke_width, 3.0);
        assert_eq!(doc.paths[2].gradient, 0);
        assert_eq!(doc.gradients[0].stops[1].color.a(), 128);
        assert_eq!(doc.texts[0].text, "Hi & bye");
        assert_eq!(doc.texts[0].size, 12.0);
        assert_eq!(doc.texts[0].color, Color::rgba(60, 170, 90, 255));
        assert_eq!(doc.cached_geometry.len(), 3);
    }
}
