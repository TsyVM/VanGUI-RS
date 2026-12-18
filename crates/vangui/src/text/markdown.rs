//! Markdown and rich text (port of `src/text/vg_markdown.vg` and
//! `include/vangui/text/vg_markdown.h`).
//!
//! A small block / inline parser with its own word wrapping, because the font
//! atlas has a single weight: bold is shown with a lighter colour and italic is
//! drawn upright. Everything is laid out before drawing so the caller's layout
//! cursor only moves once.

use crate::core::context::{Context, DrawTarget};
use crate::core::input_types::{MouseButton, MouseCursor};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;

/// `k_color_auto`: use the style's text colour.
pub const COLOR_AUTO: Color = Color(0);

/// One styled span of [`Context::rich_text`] (`VgTextSpan`).
#[derive(Clone, Debug)]
pub struct TextSpan {
    pub text: String,
    /// [`COLOR_AUTO`] = the text colour.
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
}

impl Default for TextSpan {
    fn default() -> Self { TextSpan { text: String::new(), color: COLOR_AUTO, bold: false, italic: false, underline: false, code: false } }
}

#[derive(Clone)]
struct MdRun {
    text: String,
    color: Color,
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    underline: bool,
    /// Link target (bounded), handed to the link callback.
    url: String,
}

impl Default for MdRun {
    fn default() -> Self {
        MdRun { text: String::new(), color: COLOR_AUTO, bold: false, italic: false, code: false, link: false, underline: false, url: String::new() }
    }
}

#[derive(Default)]
struct MdLine {
    x: f32,
    y: f32,
    quote: bool,
    rule: bool,
    runs: Vec<MdRun>,
}

#[derive(Default)]
struct MdDoc {
    lines: Vec<MdLine>,
    width: f32,
    height: f32,
    line_h: f32,
}

/// `std::max` / `std::min` (first argument on ties and NaN).
fn maxf(a: f32, b: f32) -> f32 { if a < b { b } else { a } }
fn minf(a: f32, b: f32) -> f32 { if b < a { b } else { a } }

fn md_mix_color(a: Color, b: Color, t: f32) -> Color {
    let mix = |x: u8, y: u8| {
        let v = x as f32 + (y as f32 - x as f32) * t;
        v.clamp(0.0, 255.0) as u8
    };
    Color::rgba(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

/// Trims C `isspace` characters.
fn md_trim_view(s: &str) -> &str { s.trim_matches([' ', '\t', '\n', '\x0B', '\x0C', '\r']) }

fn split_lines(text: &str) -> Vec<&str> { text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect() }

fn is_rule(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 3 { return false; }
    let c = b[0];
    if c != b'-' && c != b'*' && c != b'_' { return false; }
    b.iter().all(|&ch| ch == c || ch == b' ')
}

fn is_list_item(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() >= 2 && (b[0] == b'-' || b[0] == b'*' || b[0] == b'+') && b[1] == b' ' { return true; }
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_digit() { i += 1; }
    i > 0 && i + 1 < b.len() && b[i] == b'.' && b[i + 1] == b' '
}

fn starts_block(s: &str) -> bool {
    s.starts_with("```") || s.starts_with('#') || s.starts_with('>') || is_rule(s) || is_list_item(s)
}

fn find_byte(s: &[u8], c: u8, from: usize) -> Option<usize> { s.get(from..)?.iter().position(|&x| x == c).map(|p| p + from) }

fn find_pair(s: &[u8], c: u8, from: usize) -> Option<usize> {
    let mut i = from;
    while i + 1 < s.len() {
        if s[i] == c && s[i + 1] == c { return Some(i); }
        i += 1;
    }
    None
}

fn to_string(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

fn inline_runs(text: &str) -> Vec<MdRun> {
    let s = text.as_bytes();
    let mut runs = Vec::new();
    let mut plain: Vec<u8> = Vec::new();
    let flush = |plain: &mut Vec<u8>, runs: &mut Vec<MdRun>| {
        if !plain.is_empty() {
            runs.push(MdRun { text: to_string(plain), ..MdRun::default() });
            plain.clear();
        }
    };
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'\\' && i + 1 < s.len() {
            plain.push(s[i + 1]);
            i += 2;
            continue;
        }
        if c == b'`' {
            if let Some(end) = find_byte(s, b'`', i + 1) {
                flush(&mut plain, &mut runs);
                runs.push(MdRun { text: to_string(&s[i + 1..end]), code: true, ..MdRun::default() });
                i = end + 1;
                continue;
            }
        }
        if c == b'*' && i + 1 < s.len() && s[i + 1] == b'*' {
            if let Some(end) = find_pair(s, b'*', i + 2) {
                flush(&mut plain, &mut runs);
                runs.push(MdRun { text: to_string(&s[i + 2..end]), bold: true, ..MdRun::default() });
                i = end + 2;
                continue;
            }
        }
        if c == b'*' || c == b'_' {
            if let Some(end) = find_byte(s, c, i + 1).filter(|&e| e > i + 1) {
                flush(&mut plain, &mut runs);
                runs.push(MdRun { text: to_string(&s[i + 1..end]), italic: true, ..MdRun::default() });
                i = end + 1;
                continue;
            }
        }
        if c == b'[' {
            if let Some(close) = find_byte(s, b']', i + 1) {
                if close + 1 < s.len() && s[close + 1] == b'(' {
                    if let Some(paren) = find_byte(s, b')', close + 2) {
                        flush(&mut plain, &mut runs);
                        // The target is data for the application's callback, never opened or
                        // interpreted here. Capped so one line cannot carry megabytes around.
                        let mut n = (paren - close - 2).min(2048);
                        while !text.is_char_boundary(close + 2 + n) { n -= 1; }
                        runs.push(MdRun {
                            text: to_string(&s[i + 1..close]),
                            link: true,
                            url: text[close + 2..close + 2 + n].to_string(),
                            ..MdRun::default()
                        });
                        i = paren + 1;
                        continue;
                    }
                }
            }
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut plain, &mut runs);
    runs
}

fn text_w(ctx: &Context, s: &str) -> f32 { ctx.calc_text_size_with(s, false, -1.0).x }

fn emit_runs(ctx: &Context, doc: &mut MdDoc, runs: &[MdRun], indent: f32, wrap: f32, quote: bool, prefix: Option<&str>) {
    let line_h = doc.line_h;
    let mut hang = 0.0f32;
    let mut line = MdLine { x: indent, quote, ..MdLine::default() };
    let mut pen = indent;
    let mut any = false;

    let push_line = |doc: &mut MdDoc, line: &mut MdLine, pen: &mut f32, any: &mut bool, hang: f32| {
        if !*any { return; }
        line.y = doc.height;
        doc.height += line_h;
        doc.width = maxf(doc.width, *pen);
        doc.lines.push(core::mem::take(line));
        line.x = indent + hang;
        line.quote = quote;
        *pen = line.x;
        *any = false;
    };

    if let Some(p) = prefix.filter(|p| !p.is_empty()) {
        hang = text_w(ctx, p);
        pen += hang;
        line.runs.push(MdRun { text: p.to_string(), ..MdRun::default() });
        any = true;
    }

    for run in runs {
        let t = run.text.as_bytes();
        let mut start = 0;
        while start < t.len() {
            let end = find_byte(t, b' ', start).unwrap_or(t.len());
            let mut word = t[start..end].to_vec();
            if end < t.len() { word.push(b' '); }
            let word = to_string(&word);
            let w = text_w(ctx, &word);
            if pen + w > wrap && pen > line.x && any { push_line(doc, &mut line, &mut pen, &mut any, hang); }
            if !word.is_empty() {
                let mut piece = run.clone();
                piece.text = word;
                line.runs.push(piece);
                pen += w;
                any = true;
            }
            start = end + 1;
        }
    }
    push_line(doc, &mut line, &mut pen, &mut any, hang);
}

fn build_markdown(ctx: &Context, text: &str, wrap: f32, doc: &mut MdDoc) {
    let lines = split_lines(text);
    let mut i = 0;
    while i < lines.len() {
        let line = md_trim_view(lines[i]);
        if line.is_empty() {
            i += 1;
            continue;
        }

        if line.starts_with("```") {
            i += 1;
            while i < lines.len() && !md_trim_view(lines[i]).starts_with("```") {
                let r = MdRun { text: lines[i].to_string(), code: true, ..MdRun::default() };
                doc.width = maxf(doc.width, text_w(ctx, &r.text) + 16.0);
                let code_line = MdLine { y: doc.height, x: 8.0, runs: vec![r], ..MdLine::default() };
                doc.height += doc.line_h;
                doc.lines.push(code_line);
                i += 1;
            }
            if i < lines.len() { i += 1; }
            doc.height += 4.0;
            continue;
        }

        let lb = line.as_bytes();
        if lb[0] == b'#' {
            let mut level = 0;
            while level < lb.len() && lb[level] == b'#' { level += 1; }
            let body = md_trim_view(&line[level.min(line.len())..]);
            emit_runs(ctx, doc, &inline_runs(body), 0.0, wrap, false, None);
            doc.height += if level <= 2 { 6.0 } else { 2.0 };
            i += 1;
            continue;
        }

        if is_rule(line) {
            doc.lines.push(MdLine { rule: true, y: doc.height, ..MdLine::default() });
            doc.height += 10.0;
            i += 1;
            continue;
        }

        if lb[0] == b'>' {
            let mut body = &line[1..];
            if body.starts_with(' ') { body = &body[1..]; }
            emit_runs(ctx, doc, &inline_runs(body), 14.0, wrap, true, None);
            i += 1;
            continue;
        }

        if is_list_item(line) {
            let mut prefix = String::from("\u{2022}  "); // bullet
            let mut skip = 2;
            let mut digits = 0;
            while digits < lb.len() && lb[digits].is_ascii_digit() { digits += 1; }
            if digits > 0 && digits < lb.len() && lb[digits] == b'.' {
                prefix = format!("{}. ", &line[..digits]);
                skip = digits + 2;
            }
            let body = &line[skip.min(line.len())..];
            emit_runs(ctx, doc, &inline_runs(body), 12.0, wrap, false, Some(&prefix));
            i += 1;
            continue;
        }

        let mut runs: Vec<MdRun> = Vec::new();
        while i < lines.len() {
            let l = md_trim_view(lines[i]);
            if l.is_empty() || starts_block(l) { break; }
            let part = inline_runs(l);
            if !runs.is_empty() { runs.push(MdRun { text: " ".into(), ..MdRun::default() }); }
            runs.extend(part);
            i += 1;
        }
        emit_runs(ctx, doc, &runs, 0.0, wrap, false, None);
        doc.height += 2.0;
    }
    if doc.lines.is_empty() { doc.height = doc.line_h; }
}

fn run_color(ctx: &Context, run: &MdRun, base: Color) -> Color {
    let mut col = if run.color.0 == COLOR_AUTO.0 { base } else { run.color };
    if run.code { col = md_mix_color(col, ctx.style_color(StyleColor::PlotLines, 1.0), 0.55); }
    if run.link { col = ctx.style_color(StyleColor::SliderGrabActive, 1.0); }
    if run.bold { col = md_mix_color(col, Color::rgba(255, 255, 255, 255), 0.35); }
    if run.italic { col = md_mix_color(col, base, 0.2); }
    col
}

/// The link callback of [`Context::markdown_with_links`]: gets the context and the link's target.
pub type MarkdownLinkFn<'a> = &'a mut dyn FnMut(&mut Context, &str);

impl Context {
    fn md_draw_doc(&mut self, doc: &MdDoc, origin: Vec2, wrap: f32, on_link: Option<MarkdownLinkFn<'_>>) {
        let Some(win) = self.current_window_for_items() else { return };
        let target = DrawTarget::Window(win);
        let base = self.style_color(StyleColor::Text, 1.0);
        let links_live = on_link.is_some() && self.is_window_hovered();
        let mouse = self.get_mouse_pos();
        let mut clicked_url: Option<String> = None;
        let border = self.style_color(StyleColor::Border, 1.0);
        let frame_bg = self.style_color(StyleColor::FrameBg, 1.0);
        self.dl(target).push_clip_rect(Rect::new(origin, origin + Vec2::new(wrap, maxf(doc.height, doc.line_h))));
        for line in &doc.lines {
            if line.rule {
                self.dl(target).add_line(
                    Vec2::new(origin.x, origin.y + line.y + 4.0),
                    Vec2::new(origin.x + wrap, origin.y + line.y + 4.0),
                    border,
                );
                continue;
            }
            if line.quote {
                self.dl(target).add_rect_filled(
                    Vec2::new(origin.x + 2.0, origin.y + line.y),
                    Vec2::new(origin.x + 4.0, origin.y + line.y + doc.line_h),
                    border,
                );
            }
            let mut pen = origin.x + line.x;
            for run in &line.runs {
                let col = run_color(self, run, base);
                let w = text_w(self, &run.text);
                if run.code {
                    self.dl(target).add_rect_filled_with(
                        Vec2::new(pen - 1.0, origin.y + line.y - 1.0),
                        Vec2::new(pen + w + 1.0, origin.y + line.y + doc.line_h - 1.0),
                        frame_bg,
                        2.0,
                        DrawFlags::NONE,
                    );
                }
                self.dl_text(target, Vec2::new(pen, origin.y + line.y), col, run.text.as_bytes(), 0.0);
                if run.link || run.underline {
                    self.dl(target).add_line(
                        Vec2::new(pen, origin.y + line.y + doc.line_h - 2.0),
                        Vec2::new(pen + w, origin.y + line.y + doc.line_h - 2.0),
                        col,
                    );
                }
                if links_live
                    && run.link
                    && mouse.x >= pen
                    && mouse.x < pen + w
                    && mouse.y >= origin.y + line.y
                    && mouse.y < origin.y + line.y + doc.line_h
                {
                    self.set_mouse_cursor(MouseCursor::Hand);
                    if self.is_mouse_clicked(MouseButton::Left) { clicked_url = Some(run.url.clone()); }
                }
                pen += w;
            }
        }
        self.dl(target).pop_clip_rect();
        // Called last: the handler may redraw or free the document's text.
        if let (Some(url), Some(f)) = (clicked_url, on_link) { f(self, &url); }
    }

    /// Word-wrapped run of styled spans (0 = the item width). The atlas has one
    /// weight, so bold is rendered with a lighter colour and italic is left upright.
    ///
    /// Uses `wrap_width = 0.0`; [`rich_text_with`](Self::rich_text_with) takes every argument.
    pub fn rich_text(&mut self, spans: &[TextSpan]) { self.rich_text_with(spans, 0.0) }
    /// [`rich_text`](Self::rich_text) with every argument.
    ///
    /// Word-wrapped run of styled spans (0 = the item width). The atlas has one
    /// weight, so bold is rendered with a lighter colour and italic is left upright.
    pub fn rich_text_with(&mut self, spans: &[TextSpan], wrap_width: f32) {
        if spans.is_empty() { return; }
        let Some(win) = self.current_window_for_items() else { return };
        let wrap = if wrap_width > 0.0 { wrap_width } else { self.calc_item_width() };
        let mut doc = MdDoc { line_h: self.get_text_line_height(), ..MdDoc::default() };
        let runs: Vec<MdRun> = spans
            .iter()
            .map(|s| MdRun {
                text: s.text.clone(),
                color: s.color,
                bold: s.bold,
                italic: s.italic,
                underline: s.underline,
                code: s.code,
                ..MdRun::default()
            })
            .collect();
        emit_runs(self, &mut doc, &runs, 0.0, wrap, false, None);
        let origin = self.win(win).cursor;
        self.dummy(Vec2::new(minf(wrap, maxf(doc.width, 1.0)), maxf(doc.height, doc.line_h)));
        self.md_draw_doc(&doc, origin, wrap, None);
    }

    /// GitHub-flavoured subset: headings, paragraphs, lists, quotes, fenced
    /// code, rules and inline **bold**, *italic*, `code`, `[links](url)`.
    ///
    /// Uses `wrap_width = 0.0`; [`markdown_with`](Self::markdown_with) takes every argument.
    pub fn markdown(&mut self, text: &str) { self.markdown_with(text, 0.0) }
    /// [`markdown`](Self::markdown) with every argument.
    ///
    /// GitHub-flavoured subset: headings, paragraphs, lists, quotes, fenced
    /// code, rules and inline **bold**, *italic*, `code`, `[links](url)`.
    pub fn markdown_with(&mut self, text: &str, wrap_width: f32) { self.markdown_impl(text, None, wrap_width); }

    /// As [`Context::markdown`], with clickable links (1.x `Markdown(text, on_link)`):
    /// `on_link` gets the link's target when it is clicked. The target is passed
    /// on as written, at most 2048 bytes of it; nothing is opened by the library.
    pub fn markdown_with_links(&mut self, text: &str, on_link: MarkdownLinkFn<'_>, wrap_width: f32) {
        self.markdown_impl(text, Some(on_link), wrap_width);
    }

    fn markdown_impl(&mut self, text: &str, on_link: Option<MarkdownLinkFn<'_>>, wrap_width: f32) {
        let Some(win) = self.current_window_for_items() else { return };
        let wrap = if wrap_width > 0.0 { wrap_width } else { self.calc_item_width() };
        let mut doc = MdDoc { line_h: self.get_text_line_height(), ..MdDoc::default() };
        build_markdown(self, text, wrap, &mut doc);
        let origin = self.win(win).cursor;
        self.dummy(Vec2::new(minf(wrap, maxf(doc.width, 1.0)), maxf(doc.height, doc.line_h)));
        self.md_draw_doc(&doc, origin, wrap, on_link);
    }
}

/// Strips block and inline markers (useful for search and accessibility).
pub fn markdown_to_plain(text: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for raw in split_lines(text) {
        let mut line = md_trim_view(raw);
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out += raw;
            out.push('\n');
            continue;
        }
        if line.is_empty() { continue; }
        while line.starts_with('#') || line.starts_with('>') { line = &line[1..]; }
        line = md_trim_view(line);
        if is_list_item(line) {
            let lb = line.as_bytes();
            let mut skip = 2;
            let mut digits = 0;
            while digits < lb.len() && lb[digits].is_ascii_digit() { digits += 1; }
            if digits > 0 && digits < lb.len() && lb[digits] == b'.' { skip = digits + 2; }
            line = &line[skip.min(line.len())..];
        }
        for run in inline_runs(line) { out += &run.text; }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::flags::{Cond, WindowFlags};

    #[test]
    fn plain_text_strips_markers() {
        let md = "# Title\n\nSome **bold** and *it* with `code` and [a link](http://x).\n- item\n1. first\n> quote\n```\nraw *text*\n```\n";
        assert_eq!(markdown_to_plain(md), "Title\nSome bold and it with code and a link.\nitem\nfirst\nquote\nraw *text*\n");
        assert_eq!(markdown_to_plain("a \\*b\\* c"), "a *b* c\n");
    }

    #[test]
    fn markdown_lays_out_and_reports_links() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut clicked = String::new();
        for f in 0..4 {
            ctx.add_mouse_pos_event(30.0, 14.0);
            ctx.add_mouse_button_event(MouseButton::Left, f == 2);
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(400.0, 300.0));
            let _ = ctx.begin_with("md", None, WindowFlags::NO_DECORATION);
            let mut on_link = |_: &mut Context, url: &str| clicked = url.to_string();
            ctx.markdown_with_links("[docs](https://example.org/docs) and more words to wrap around the line", &mut on_link, 0.0);
            ctx.markdown("## Heading\n\n---\n- one\n- two\n\n```\ncode\n```");
            ctx.rich_text(&[TextSpan { text: "bold".into(), bold: true, ..TextSpan::default() }]);
            ctx.end();
            ctx.render();
        }
        assert_eq!(clicked, "https://example.org/docs");
        assert!(ctx.draw_data().total_vtx_count > 0);
    }
}
