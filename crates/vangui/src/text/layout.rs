//! Text layout: UTF-8, word wrap, measuring and hit testing
//! (port of `src/text/vg_text_layout.vg` and `vg_text_internal.h`).
//!
//! What it does: decodes UTF-8 (invalid sequences become U+FFFD and advance one
//! byte, so malformed input never loops), measures text with the glyph
//! advances of a font, finds word-wrap break points and maps clicks to caret
//! byte offsets.
//!
//! All positions are byte offsets into the text. The functions work on bytes,
//! so they accept any byte string the C++ functions accept.

use super::font::FontAtlas;
use crate::core::math::maxf;
use crate::core::types::Vec2;

/// Decodes one codepoint at `*pos` and advances it. Invalid, truncated,
/// overlong and surrogate sequences yield U+FFFD.
pub fn utf8_decode(s: &[u8], pos: &mut usize) -> u32 {
    let end = s.len();
    if *pos >= end { return 0; }
    let c0 = s[*pos];
    if c0 < 0x80 {
        *pos += 1;
        return c0 as u32;
    }
    let (len, mut cp, min) = if c0 & 0xE0 == 0xC0 {
        (2usize, (c0 & 0x1F) as u32, 0x80u32)
    } else if c0 & 0xF0 == 0xE0 {
        (3, (c0 & 0x0F) as u32, 0x800)
    } else if c0 & 0xF8 == 0xF0 {
        (4, (c0 & 0x07) as u32, 0x10000)
    } else {
        *pos += 1;
        return 0xFFFD;
    };
    if end - *pos < len {
        *pos = end;
        return 0xFFFD;
    }
    for i in 1..len {
        let c = s[*pos + i];
        if c & 0xC0 != 0x80 {
            *pos += 1;
            return 0xFFFD;
        }
        cp = (cp << 6) | (c & 0x3F) as u32;
    }
    *pos += len;
    if cp < min || cp > 0x10FFFF || (0xD800..=0xDFFF).contains(&cp) { return 0xFFFD; }
    cp
}

/// Encodes a codepoint into `out` (at least 4 bytes); returns the length.
/// Codepoints past U+10FFFF become U+FFFD.
pub fn utf8_encode(cp: u32, out: &mut [u8; 4]) -> usize {
    if cp < 0x80 {
        out[0] = cp as u8;
        1
    } else if cp < 0x800 {
        out[0] = (0xC0 | (cp >> 6)) as u8;
        out[1] = (0x80 | (cp & 0x3F)) as u8;
        2
    } else if cp < 0x10000 {
        out[0] = (0xE0 | (cp >> 12)) as u8;
        out[1] = (0x80 | ((cp >> 6) & 0x3F)) as u8;
        out[2] = (0x80 | (cp & 0x3F)) as u8;
        3
    } else if cp <= 0x10FFFF {
        out[0] = (0xF0 | (cp >> 18)) as u8;
        out[1] = (0x80 | ((cp >> 12) & 0x3F)) as u8;
        out[2] = (0x80 | ((cp >> 6) & 0x3F)) as u8;
        out[3] = (0x80 | (cp & 0x3F)) as u8;
        4
    } else {
        utf8_encode(0xFFFD, out)
    }
}

/// Byte length of the sequence at `pos` (1..4).
pub fn utf8_seq_len(s: &[u8], pos: usize) -> usize {
    let mut p = pos;
    let _ = utf8_decode(s, &mut p);
    p - pos
}

/// Advance of a codepoint, falling back to '?' and then half the font size.
pub fn glyph_advance(atlas: &FontAtlas, font: usize, cp: u32) -> f32 {
    if let Some(g) = atlas.find_glyph(font, cp) { return g.advance_x; }
    if let Some(q) = atlas.find_glyph(font, '?' as u32) { return q.advance_x; }
    atlas.get_font_size(font) * 0.5
}

#[inline]
fn is_blank(c: u32) -> bool { c == ' ' as u32 || c == '\t' as u32 || c == 0x3000 }

/// Where a line starting at `start` must break to fit `wrap_width`: at the
/// last blank that fits, or inside a word wider than the line. Always makes
/// progress unless the line starts with a newline or blank.
pub fn calc_word_wrap_position(atlas: &FontAtlas, font: usize, text: &[u8], start: usize, wrap_width: f32) -> usize {
    let mut x = 0.0f32;
    let mut last_break: Option<usize> = None;
    let mut s = start;
    while s < text.len() {
        let mut next = s;
        let c = utf8_decode(text, &mut next);
        if c == '\n' as u32 { return s; }
        let adv = if c == '\r' as u32 { 0.0 } else { glyph_advance(atlas, font, c) };
        if is_blank(c) { last_break = Some(s); }
        if x + adv > wrap_width && s > start {
            if is_blank(c) { return s; }
            return match last_break { Some(b) if b > start => b, _ => s };
        }
        x += adv;
        s = next;
    }
    text.len()
}

fn measure_line(atlas: &FontAtlas, font: usize, text: &[u8], mut s: usize, e: usize) -> f32 {
    let mut x = 0.0f32;
    let t = &text[..e];
    while s < e {
        let c = utf8_decode(t, &mut s);
        if c != '\r' as u32 && c != '\n' as u32 { x += glyph_advance(atlas, font, c); }
    }
    x
}

/// Line height of a font, or 1.2 × its size when it has none.
pub fn line_height_of(atlas: &FontAtlas, font: usize) -> f32 {
    let lh = atlas.get_line_height(font);
    if lh <= 0.0 { atlas.get_font_size(font) * 1.2 } else { lh }
}

/// Size of the text, wrapped at `wrap_width` when it is > 0.
pub fn calc_text_size_bytes(atlas: &FontAtlas, font: usize, text: &[u8], wrap_width: f32) -> Vec2 {
    let line_h = line_height_of(atlas, font);
    if text.is_empty() { return Vec2::new(0.0, line_h); }
    let end = text.len();
    let mut max_w = 0.0f32;
    let mut lines = 0i32;
    let mut line = 0usize;
    while line < end {
        let line_end = if wrap_width > 0.0 {
            calc_word_wrap_position(atlas, font, text, line, wrap_width)
        } else {
            text[line..].iter().position(|&b| b == b'\n').map_or(end, |p| line + p)
        };
        max_w = maxf(max_w, measure_line(atlas, font, text, line, line_end));
        lines += 1;
        let mut s = line_end;
        if wrap_width > 0.0 {
            while s < end && (text[s] == b' ' || text[s] == b'\t') { s += 1; }
        }
        if s < end && text[s] == b'\n' { s += 1; }
        if s == line { s += 1; }
        line = s;
    }
    if text[end - 1] == b'\n' { lines += 1; }
    Vec2::new(max_w, line_h * (if lines > 1 { lines } else { 1 }) as f32)
}

/// Byte offset of the caret closest to `click` for text drawn at `text_pos`.
pub fn hit_test_text(atlas: &FontAtlas, font: usize, text_pos: Vec2, text: &[u8], click: Vec2) -> usize {
    let line_h = line_height_of(atlas, font);
    let end = text.len();
    let mut line = 0usize;
    let mut y = text_pos.y;
    while click.y >= y + line_h {
        match text[line..].iter().position(|&b| b == b'\n') {
            Some(p) => {
                line += p + 1;
                y += line_h;
            }
            None => break,
        }
    }
    let mut x = text_pos.x;
    let mut s = line;
    while s < end {
        let mut next = s;
        let c = utf8_decode(text, &mut next);
        if c == '\n' as u32 { return s; }
        let adv = glyph_advance(atlas, font, c);
        if click.x < x + adv * 0.5 { return s; }
        x += adv;
        s = next;
    }
    end
}

/// X offset of byte position `pos` on its line, and the line index (as `y`).
pub fn text_offset_of(atlas: &FontAtlas, font: usize, text: &[u8], pos: usize) -> Vec2 {
    let target = pos.min(text.len());
    let (mut x, mut line) = (0.0f32, 0.0f32);
    let mut s = 0usize;
    while s < target {
        let mut next = s;
        let c = utf8_decode(text, &mut next);
        if c == '\n' as u32 {
            x = 0.0;
            line += 1.0;
        } else if c != '\r' as u32 {
            x += glyph_advance(atlas, font, c);
        }
        s = next;
    }
    Vec2::new(x, line)
}

/// End of the visible part of a label: the position of the first "##", or the end.
pub fn find_label_end(text: &[u8]) -> usize {
    if text.len() < 2 { return text.len(); }
    for i in 0..text.len() - 1 {
        if text[i] == b'#' && text[i + 1] == b'#' { return i; }
    }
    text.len()
}

/// The visible part of a label ("Name##hidden" → "Name").
pub fn visible_label(label: &str) -> &str {
    // "##" is ASCII, so the cut is always on a character boundary.
    &label[..find_label_end(label.as_bytes())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_round_trip_and_errors() {
        let mut buf = [0u8; 4];
        for cp in [0x41u32, 0xE9, 0x20AC, 0x1F600] {
            let n = utf8_encode(cp, &mut buf);
            let mut p = 0;
            assert_eq!(utf8_decode(&buf[..n], &mut p), cp);
            assert_eq!(p, n);
        }
        let mut p = 0;
        assert_eq!(utf8_decode(&[0xC0, 0x80], &mut p), 0xFFFD); // overlong
        assert_eq!(p, 2);
        p = 0;
        assert_eq!(utf8_decode(&[0xED, 0xA0, 0x80], &mut p), 0xFFFD); // surrogate
        p = 0;
        assert_eq!(utf8_decode(&[0xE2, 0x82], &mut p), 0xFFFD); // truncated
        assert_eq!(p, 2);
        p = 0;
        assert_eq!(utf8_decode(&[0xE2, 0x41, 0x41], &mut p), 0xFFFD); // bad continuation
        assert_eq!(p, 1);
        p = 0;
        assert_eq!(utf8_decode(&[0xFF], &mut p), 0xFFFD);
        assert_eq!(utf8_encode(0x110000, &mut buf), 3);
    }

    #[test]
    fn labels() {
        assert_eq!(visible_label("Save##btn"), "Save");
        assert_eq!(visible_label("Plain"), "Plain");
        assert_eq!(visible_label("#"), "#");
        assert_eq!(visible_label("##hidden"), "");
    }

    #[test]
    fn measuring_with_default_font() {
        let mut atlas = FontAtlas::new();
        atlas.add_default_font(14.0);
        atlas.build().unwrap();
        let one = calc_text_size_bytes(&atlas, 0, b"Hello", 0.0);
        assert_eq!(one.y, 18.0);
        let two = calc_text_size_bytes(&atlas, 0, b"Hello\nWorld", 0.0);
        assert_eq!(two.y, 36.0);
        let trailing = calc_text_size_bytes(&atlas, 0, b"Hi\n", 0.0);
        assert_eq!(trailing.y, 36.0);
        let wrapped = calc_text_size_bytes(&atlas, 0, b"aaa bbb ccc ddd", one.x);
        assert!(wrapped.y > one.y && wrapped.x <= one.x);
        let caret = hit_test_text(&atlas, 0, Vec2::ZERO, b"Hello", Vec2::new(1000.0, 0.0));
        assert_eq!(caret, 5);
        assert_eq!(hit_test_text(&atlas, 0, Vec2::ZERO, b"Hello", Vec2::new(-5.0, 0.0)), 0);
        assert_eq!(text_offset_of(&atlas, 0, b"ab\ncd", 4).y, 1.0);
    }
}
