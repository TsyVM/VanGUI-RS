//! TrueType parser (port of `src/text/vg_truetype.vg`).
//!
//! What it does: reads the tables a rasterizer needs (head, hhea, maxp, cmap
//! format 4 / 12, loca, glyf, hmtx) and hands out glyph indices, horizontal
//! metrics and outlines (simple and compound glyphs).
//!
//! What it refuses: every read is bounds-checked against the font bytes, so a
//! truncated or hostile file yields an error or an empty outline, never an
//! out-of-range read. Offsets are computed in 64 bits (the C++ code wraps at
//! 32 bits on a hostile 4 GB offset; here such an offset is simply out of range).
//! Compound glyphs nest at most 8 levels and 64 parts; point matching is not
//! supported (the part is placed at the origin), as in C++.

use super::font::FontError;

/// Parsed font tables. Borrows the font bytes.
#[derive(Clone, Copy, Debug, Default)]
pub struct TtFontInfo<'a> {
    pub data: &'a [u8],
    pub head_offset: u32,
    pub hhea_offset: u32,
    pub maxp_offset: u32,
    pub cmap_offset: u32,
    pub loca_offset: u32,
    pub glyf_offset: u32,
    pub hmtx_offset: u32,
    pub units_per_em: u16,
    /// 0 = short (u16) loca, 1 = long (u32).
    pub index_to_loc_format: i16,
    pub num_h_metrics: u16,
    pub num_glyphs: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub cmap4_offset: u32,
    pub cmap12_offset: u32,
    pub valid: bool,
}

/// Advance width and left side bearing, in font units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphMetrics {
    pub advance_width: u16,
    pub lsb: i16,
}

/// One outline point, font units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlinePoint {
    pub x: f32,
    pub y: f32,
    pub on_curve: bool,
}

/// A glyph outline: points plus the inclusive index of each contour's last point.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphOutline {
    pub points: Vec<OutlinePoint>,
    pub contour_ends: Vec<u16>,
    pub x_min: i16,
    pub y_min: i16,
    pub x_max: i16,
    pub y_max: i16,
    pub valid: bool,
}

#[inline]
fn ru16(d: &[u8], off: u64) -> u16 {
    let len = d.len() as u64;
    if off > len || len - off < 2 { return 0; }
    let o = off as usize;
    ((d[o] as u16) << 8) | d[o + 1] as u16
}
#[inline]
fn ri16(d: &[u8], off: u64) -> i16 { ru16(d, off) as i16 }
#[inline]
fn ru32(d: &[u8], off: u64) -> u32 {
    let len = d.len() as u64;
    if off > len || len - off < 4 { return 0; }
    let o = off as usize;
    ((d[o] as u32) << 24) | ((d[o + 1] as u32) << 16) | ((d[o + 2] as u32) << 8) | d[o + 3] as u32
}
#[inline]
fn byte_at(d: &[u8], off: u64) -> Option<u8> { d.get(usize::try_from(off).ok()?).copied() }

const fn tag(s: &[u8; 4]) -> u32 { ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32 }

fn parse_tables(info: &mut TtFontInfo<'_>) -> bool {
    let d = info.data;
    if d.len() < 12 { return false; }
    let sf_version = ru32(d, 0);
    if sf_version != 0x0001_0000 && sf_version != tag(b"OTTO") { return false; }
    let num_tables = ru16(d, 4) as u64;
    if (d.len() as u64) < 12 + num_tables * 16 { return false; }
    for i in 0..num_tables {
        let t = ru32(d, 12 + i * 16);
        let offset = ru32(d, 12 + i * 16 + 8);
        match t {
            x if x == tag(b"head") => info.head_offset = offset,
            x if x == tag(b"hhea") => info.hhea_offset = offset,
            x if x == tag(b"maxp") => info.maxp_offset = offset,
            x if x == tag(b"cmap") => info.cmap_offset = offset,
            x if x == tag(b"loca") => info.loca_offset = offset,
            x if x == tag(b"glyf") => info.glyf_offset = offset,
            x if x == tag(b"hmtx") => info.hmtx_offset = offset,
            _ => {}
        }
    }
    info.head_offset != 0 && info.hhea_offset != 0 && info.maxp_offset != 0 && info.cmap_offset != 0
        && info.glyf_offset != 0 && info.hmtx_offset != 0
}

fn parse_head(info: &mut TtFontInfo<'_>) -> bool {
    let d = info.data;
    let off = info.head_offset as u64;
    if off + 54 > d.len() as u64 { return false; }
    info.units_per_em = ru16(d, off + 18);
    info.index_to_loc_format = ri16(d, off + 50);
    info.units_per_em > 0
}

fn parse_hhea(info: &mut TtFontInfo<'_>) -> bool {
    let d = info.data;
    let off = info.hhea_offset as u64;
    if off + 36 > d.len() as u64 { return false; }
    info.ascender = ri16(d, off + 4);
    info.descender = ri16(d, off + 6);
    info.line_gap = ri16(d, off + 8);
    info.num_h_metrics = ru16(d, off + 34);
    info.num_h_metrics > 0
}

fn parse_maxp(info: &mut TtFontInfo<'_>) -> bool {
    let d = info.data;
    let off = info.maxp_offset as u64;
    if off + 6 > d.len() as u64 { return false; }
    info.num_glyphs = ru16(d, off + 4);
    info.num_glyphs > 0
}

fn parse_cmap(info: &mut TtFontInfo<'_>) -> bool {
    let d = info.data;
    let off = info.cmap_offset as u64;
    if off + 4 > d.len() as u64 { return false; }
    let num_subtables = ru16(d, off + 2) as u64;
    for i in 0..num_subtables {
        let rec = off + 4 + i * 8;
        if rec + 8 > d.len() as u64 { break; }
        let platform_id = ru16(d, rec);
        let encoding_id = ru16(d, rec + 2);
        let subtable_off = ru32(d, rec + 4) as u64;
        let is_unicode = (platform_id == 0 && encoding_id <= 4) || (platform_id == 3 && encoding_id == 1);
        if !is_unicode { continue; }
        let st_off = off + subtable_off;
        if st_off + 2 > d.len() as u64 || st_off > u32::MAX as u64 { continue; }
        let format = ru16(d, st_off);
        if format == 4 && info.cmap4_offset == 0 { info.cmap4_offset = st_off as u32; }
        if format == 12 && info.cmap12_offset == 0 { info.cmap12_offset = st_off as u32; }
    }
    info.cmap4_offset != 0 || info.cmap12_offset != 0
}

fn cmap12_lookup(info: &TtFontInfo<'_>, codepoint: u32) -> u16 {
    let d = info.data;
    let off = info.cmap12_offset as u64;
    let n = ru32(d, off + 12);
    let (mut lo, mut hi) = (0u32, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let g = off + 16 + mid as u64 * 12;
        if g + 12 > d.len() as u64 { return 0; }
        let start = ru32(d, g);
        let end = ru32(d, g + 4);
        if codepoint < start { hi = mid; }
        else if codepoint > end { lo = mid + 1; }
        else { return ru32(d, g + 8).wrapping_add(codepoint - start) as u16; }
    }
    0
}

fn cmap4_lookup(info: &TtFontInfo<'_>, codepoint: u32) -> u16 {
    if info.cmap12_offset != 0 { return cmap12_lookup(info, codepoint); }
    if codepoint > 0xFFFF || info.cmap4_offset == 0 { return 0; }
    let d = info.data;
    let off = info.cmap4_offset as u64;
    if off + 14 > d.len() as u64 { return 0; }
    let seg_count_x2 = ru16(d, off + 6) as u64;
    let seg_count = seg_count_x2 / 2;
    let end_codes = off + 14;
    let start_codes = end_codes + seg_count_x2 + 2;
    let id_deltas = start_codes + seg_count_x2;
    let id_range_offs = id_deltas + seg_count_x2;
    for seg in 0..seg_count {
        let end_code = ru16(d, end_codes + seg * 2) as u32;
        let start_code = ru16(d, start_codes + seg * 2) as u32;
        if codepoint < start_code { break; }
        if codepoint > end_code { continue; }
        let id_delta = ru16(d, id_deltas + seg * 2) as u32;
        let id_range_off = ru16(d, id_range_offs + seg * 2) as u64;
        if id_range_off == 0 {
            return ((codepoint + id_delta) & 0xFFFF) as u16;
        }
        let ptr = id_range_offs + seg * 2 + id_range_off + 2 * (codepoint - start_code) as u64;
        if ptr + 2 > d.len() as u64 { return 0; }
        let glyph_id = ru16(d, ptr) as u32;
        if glyph_id == 0 { return 0; }
        return ((glyph_id + id_delta) & 0xFFFF) as u16;
    }
    0
}

fn glyph_offset(info: &TtFontInfo<'_>, glyph_index: u16) -> u32 {
    if glyph_index >= info.num_glyphs { return 0; }
    let d = info.data;
    let off = info.loca_offset as u64;
    if info.index_to_loc_format == 0 {
        let pos = off + glyph_index as u64 * 2;
        if pos + 2 > d.len() as u64 { return 0; }
        ru16(d, pos) as u32 * 2
    } else {
        let pos = off + glyph_index as u64 * 4;
        if pos + 4 > d.len() as u64 { return 0; }
        ru32(d, pos)
    }
}

fn glyph_h_metrics(info: &TtFontInfo<'_>, glyph_index: u16) -> GlyphMetrics {
    let mut m = GlyphMetrics::default();
    let d = info.data;
    let len = d.len() as u64;
    if glyph_index < info.num_h_metrics {
        let pos = info.hmtx_offset as u64 + glyph_index as u64 * 4;
        if pos + 4 <= len {
            m.advance_width = ru16(d, pos);
            m.lsb = ri16(d, pos + 2);
        }
    } else {
        let pos = info.hmtx_offset as u64 + (info.num_h_metrics as u64 - 1) * 4;
        if pos + 2 <= len { m.advance_width = ru16(d, pos); }
        let lsb_off = info.hmtx_offset as u64 + info.num_h_metrics as u64 * 4
            + (glyph_index as u64 - info.num_h_metrics as u64) * 2;
        if lsb_off + 2 <= len { m.lsb = ri16(d, lsb_off); }
    }
    m
}

fn parse_simple_glyph(info: &TtFontInfo<'_>, glyf_off: u32) -> GlyphOutline {
    let mut out = GlyphOutline::default();
    let d = info.data;
    let len = d.len() as u64;
    let mut off = info.glyf_offset as u64 + glyf_off as u64;
    if off + 10 > len { return out; }
    let num_contours = ri16(d, off);
    if num_contours < 0 { return out; }
    out.x_min = ri16(d, off + 2);
    out.y_min = ri16(d, off + 4);
    out.x_max = ri16(d, off + 6);
    out.y_max = ri16(d, off + 8);
    off += 10;

    out.contour_ends.resize(num_contours as usize, 0);
    for i in 0..num_contours as usize {
        if off + 2 > len { return out; }
        out.contour_ends[i] = ru16(d, off);
        off += 2;
    }
    for i in 1..out.contour_ends.len() {
        if out.contour_ends[i] <= out.contour_ends[i - 1] { return out; }
    }
    let mut num_points: u16 = 0;
    if num_contours > 0 {
        let last = *out.contour_ends.last().unwrap_or(&0);
        if last == 0xFFFF { return out; }
        num_points = last + 1;
    }
    let np = num_points as usize;

    if off + 2 > len { return out; }
    let instruction_len = ru16(d, off) as u64;
    off += 2 + instruction_len;

    let mut flags = vec![0u8; np];
    let mut i = 0usize;
    while i < np {
        let Some(flag) = byte_at(d, off) else { return out };
        off += 1;
        flags[i] = flag;
        i += 1;
        if flag & 0x08 != 0 {
            let Some(repeat) = byte_at(d, off) else { return out };
            off += 1;
            let mut r = 0u8;
            while r < repeat && i < np {
                flags[i] = flag;
                i += 1;
                r += 1;
            }
        }
    }

    let mut x_coords = vec![0i16; np];
    let mut x: i16 = 0;
    for i in 0..np {
        let flag = flags[i];
        if flag & 0x02 != 0 {
            let Some(dx) = byte_at(d, off) else { return out };
            off += 1;
            let delta = if flag & 0x10 != 0 { dx as i32 } else { -(dx as i32) };
            x = (x as i32 + delta) as i16;
        } else if flag & 0x10 == 0 {
            if off + 2 > len { return out; }
            x = x.wrapping_add(ri16(d, off));
            off += 2;
        }
        x_coords[i] = x;
    }

    let mut y_coords = vec![0i16; np];
    let mut y: i16 = 0;
    for i in 0..np {
        let flag = flags[i];
        if flag & 0x04 != 0 {
            let Some(dy) = byte_at(d, off) else { return out };
            off += 1;
            let delta = if flag & 0x20 != 0 { dy as i32 } else { -(dy as i32) };
            y = (y as i32 + delta) as i16;
        } else if flag & 0x20 == 0 {
            if off + 2 > len { return out; }
            y = y.wrapping_add(ri16(d, off));
            off += 2;
        }
        y_coords[i] = y;
    }

    out.points = (0..np)
        .map(|i| OutlinePoint { x: x_coords[i] as f32, y: y_coords[i] as f32, on_curve: flags[i] & 0x01 != 0 })
        .collect();
    out.valid = true;
    out
}

fn parse_compound_glyph(info: &TtFontInfo<'_>, glyf_off: u32, depth: i32) -> GlyphOutline {
    let mut out = GlyphOutline::default();
    let d = info.data;
    let len = d.len() as u64;
    let mut off = info.glyf_offset as u64 + glyf_off as u64;
    out.x_min = ri16(d, off + 2);
    out.y_min = ri16(d, off + 4);
    out.x_max = ri16(d, off + 6);
    out.y_max = ri16(d, off + 8);
    off += 10;
    const ARG_WORDS: u16 = 0x0001;
    const ARGS_XY: u16 = 0x0002;
    const HAVE_SCALE: u16 = 0x0008;
    const MORE: u16 = 0x0020;
    const XY_SCALE: u16 = 0x0040;
    const TWO_BY_TWO: u16 = 0x0080;
    let f2dot14 = |o: u64| ri16(d, o) as f32 / 16384.0;
    for _guard in 0..64 {
        if off + 4 > len { return out; }
        let flags = ru16(d, off);
        let gi = ru16(d, off + 2);
        off += 4;
        let (mut dx, mut dy);
        if flags & ARG_WORDS != 0 {
            dx = ri16(d, off) as f32;
            dy = ri16(d, off + 2) as f32;
            off += 4;
        } else {
            dx = byte_at(d, off).unwrap_or(0) as i8 as f32;
            dy = byte_at(d, off + 1).unwrap_or(0) as i8 as f32;
            off += 2;
        }
        if flags & ARGS_XY == 0 { dx = 0.0; dy = 0.0; }
        let (mut a, mut b, mut c, mut e) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
        if flags & HAVE_SCALE != 0 {
            a = f2dot14(off);
            e = a;
            off += 2;
        } else if flags & XY_SCALE != 0 {
            a = f2dot14(off);
            e = f2dot14(off + 2);
            off += 4;
        } else if flags & TWO_BY_TWO != 0 {
            a = f2dot14(off);
            b = f2dot14(off + 2);
            c = f2dot14(off + 4);
            e = f2dot14(off + 6);
            off += 8;
        }
        let comp = get_outline_rec(info, gi, depth + 1);
        if comp.valid && !comp.points.is_empty() {
            let base = out.points.len() as u16;
            if out.points.len() + comp.points.len() >= 0xFFFF { return out; }
            for p in &comp.points {
                out.points.push(OutlinePoint { x: p.x * a + p.y * c + dx, y: p.x * b + p.y * e + dy, on_curve: p.on_curve });
            }
            for &ce in &comp.contour_ends { out.contour_ends.push(ce.wrapping_add(base)); }
        }
        if flags & MORE == 0 { break; }
    }
    out.valid = true;
    out
}

fn get_outline_rec(info: &TtFontInfo<'_>, glyph_index: u16, depth: i32) -> GlyphOutline {
    if depth > 8 || glyph_index >= info.num_glyphs { return GlyphOutline::default(); }
    let off = glyph_offset(info, glyph_index);
    let off_next = glyph_offset(info, glyph_index.wrapping_add(1));
    if off == off_next { return GlyphOutline { valid: true, ..Default::default() }; }
    if ri16(info.data, info.glyf_offset as u64 + off as u64) < 0 { return parse_compound_glyph(info, off, depth); }
    parse_simple_glyph(info, off)
}

/// Parses the table directory and the header tables.
pub fn tt_init_font(data: &[u8]) -> Result<TtFontInfo<'_>, FontError> {
    let mut info = TtFontInfo { data, ..Default::default() };
    if !parse_tables(&mut info) || !parse_head(&mut info) || !parse_hhea(&mut info) || !parse_maxp(&mut info)
        || !parse_cmap(&mut info)
    {
        return Err(FontError::InvalidData);
    }
    info.valid = true;
    Ok(info)
}

/// Glyph index of a codepoint (0 = missing).
pub fn tt_find_glyph_index(info: &TtFontInfo<'_>, codepoint: u32) -> u16 { cmap4_lookup(info, codepoint) }

/// Horizontal metrics of a glyph.
pub fn tt_get_glyph_metrics(info: &TtFontInfo<'_>, glyph_index: u16) -> GlyphMetrics { glyph_h_metrics(info, glyph_index) }

/// Outline of a glyph (compound glyphs flattened).
pub fn tt_get_glyph_outline(info: &TtFontInfo<'_>, glyph_index: u16) -> GlyphOutline { get_outline_rec(info, glyph_index, 0) }

/// Scale so ascender − descender spans `pixel_height` (falls back to units per em).
pub fn tt_scale_for_pixel_height(info: &TtFontInfo<'_>, pixel_height: f32) -> f32 {
    let extent = info.ascender as i32 - info.descender as i32;
    if extent > 0 { return pixel_height / extent as f32; }
    if info.units_per_em == 0 { return 0.0; }
    pixel_height / info.units_per_em as f32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tiny but valid TrueType font: glyph 0 an empty header, glyph 1 a
    /// square mapped to 'A', glyph 2 empty (the C++ parser, like this port,
    /// treats the last glyph as empty because loca[num_glyphs] reads as 0).
    pub(crate) fn tiny_font() -> Vec<u8> {
        fn be16(v: &mut Vec<u8>, x: u16) { v.extend_from_slice(&x.to_be_bytes()); }
        fn be32(v: &mut Vec<u8>, x: u32) { v.extend_from_slice(&x.to_be_bytes()); }
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // units per em
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // short loca
        let mut hhea = vec![0u8; 36];
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        let mut maxp = vec![0u8; 6];
        maxp[4..6].copy_from_slice(&3u16.to_be_bytes());
        let mut hmtx = Vec::new();
        be16(&mut hmtx, 500); be16(&mut hmtx, 0); be16(&mut hmtx, 600); be16(&mut hmtx, 50);
        let mut glyf = vec![0u8; 10]; // glyph 0: zero contours
        let g1 = glyf.len();
        be16(&mut glyf, 1); be16(&mut glyf, 50); be16(&mut glyf, 0); be16(&mut glyf, 550); be16(&mut glyf, 700);
        be16(&mut glyf, 3); // contour end
        be16(&mut glyf, 0); // instructions
        glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]); // flags: on-curve, 2-byte x/y
        for x in [50i16, 500, 0, -500] { be16(&mut glyf, x as u16); }
        for y in [0i16, 0, 700, 0] { be16(&mut glyf, y as u16); }
        while glyf.len() % 2 != 0 { glyf.push(0); }
        let mut loca = Vec::new();
        be16(&mut loca, 0); be16(&mut loca, (g1 / 2) as u16); be16(&mut loca, (glyf.len() / 2) as u16); be16(&mut loca, (glyf.len() / 2) as u16);
        // cmap format 4: [0x20]->0 (delta -0x20), [0x41]->1, [0xFFFF]
        let mut cmap = Vec::new();
        be16(&mut cmap, 0); be16(&mut cmap, 1);
        be16(&mut cmap, 3); be16(&mut cmap, 1); be32(&mut cmap, 12);
        let seg = 3u16;
        be16(&mut cmap, 4); be16(&mut cmap, 16 + seg * 8); be16(&mut cmap, 0);
        be16(&mut cmap, seg * 2); be16(&mut cmap, 0); be16(&mut cmap, 0); be16(&mut cmap, 0);
        for e in [0x20u16, 0x41, 0xFFFF] { be16(&mut cmap, e); }
        be16(&mut cmap, 0);
        for s in [0x20u16, 0x41, 0xFFFF] { be16(&mut cmap, s); }
        for dlt in [(0u16).wrapping_sub(0x20), (1u16).wrapping_sub(0x41), 1] { be16(&mut cmap, dlt); }
        for _ in 0..3 { be16(&mut cmap, 0); }

        let tables: [(&[u8; 4], &Vec<u8>); 7] = [
            (b"cmap", &cmap), (b"glyf", &glyf), (b"head", &head), (b"hhea", &hhea),
            (b"hmtx", &hmtx), (b"loca", &loca), (b"maxp", &maxp),
        ];
        let mut out = Vec::new();
        be32(&mut out, 0x0001_0000);
        be16(&mut out, tables.len() as u16);
        be16(&mut out, 0); be16(&mut out, 0); be16(&mut out, 0);
        let mut offset = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (t, data) in &tables {
            out.extend_from_slice(&t[..]);
            be32(&mut out, 0);
            be32(&mut out, offset as u32);
            be32(&mut out, data.len() as u32);
            body.extend_from_slice(data);
            while body.len() % 4 != 0 { body.push(0); }
            offset = 12 + tables.len() * 16 + body.len();
        }
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn parses_tiny_font() {
        let bytes = tiny_font();
        let info = tt_init_font(&bytes).expect("valid font");
        assert_eq!(info.units_per_em, 1000);
        assert_eq!((info.ascender, info.descender), (800, -200));
        assert_eq!(tt_find_glyph_index(&info, 'A' as u32), 1);
        assert_eq!(tt_find_glyph_index(&info, ' ' as u32), 0);
        assert_eq!(tt_find_glyph_index(&info, 'B' as u32), 0);
        assert_eq!(tt_get_glyph_metrics(&info, 1), GlyphMetrics { advance_width: 600, lsb: 50 });
        let o = tt_get_glyph_outline(&info, 1);
        assert!(o.valid);
        assert_eq!(o.contour_ends, vec![3]);
        assert_eq!(o.points.len(), 4);
        assert_eq!((o.points[2].x, o.points[2].y), (550.0, 700.0));
        assert!(tt_get_glyph_outline(&info, 0).valid);
        // The last glyph reads as empty (C++ quirk kept).
        assert!(tt_get_glyph_outline(&info, 2).points.is_empty());
        assert_eq!(tt_scale_for_pixel_height(&info, 10.0), 0.01);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert!(tt_init_font(&[]).is_err());
        assert!(tt_init_font(&[0u8; 64]).is_err());
        let bytes = tiny_font();
        for cut in (0..bytes.len()).step_by(7) {
            if let Ok(info) = tt_init_font(&bytes[..cut]) {
                for g in 0..4 { let _ = tt_get_glyph_outline(&info, g); let _ = tt_get_glyph_metrics(&info, g); }
                for cp in [0x20, 0x41, 0x10FFFF] { let _ = tt_find_glyph_index(&info, cp); }
            }
        }
    }

    #[test]
    fn mutation_fuzz_never_panics() {
        let base = tiny_font();
        let mut seed = 0x1234_5678_u32;
        for _ in 0..2000 {
            let mut b = base.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed as usize >> 8) % b.len();
                b[i] = (seed >> 24) as u8;
            }
            if let Ok(info) = tt_init_font(&b) {
                for g in 0..3 { let _ = tt_get_glyph_outline(&info, g); }
                let _ = tt_find_glyph_index(&info, 0x41);
            }
        }
    }
}
