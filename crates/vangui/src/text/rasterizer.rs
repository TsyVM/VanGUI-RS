//! Glyph rasterizer and atlas shelf packer (port of `src/text/vg_rasterizer.vg`).
//!
//! What it does: flattens TrueType quadratic outlines into edges and fills them
//! with the non-zero winding rule at 4×4 samples per pixel (16 coverage
//! levels), producing an 8-bit coverage bitmap. [`AtlasPacker`] places bitmaps
//! on shelves with a one-pixel gutter.
//!
//! What it refuses: outlines with no points, a non-positive scale, or a glyph
//! larger than 1024×1024 pixels yield an empty result.

use super::truetype::GlyphOutline;
use crate::core::math::{clampi, length};
use crate::core::types::Vec2;

/// 8-bit coverage bitmap of one glyph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RasterResult {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Left edge of the bitmap relative to the pen position.
    pub x0: i32,
    /// Top edge relative to the baseline (negative = above).
    pub y0: i32,
}

#[derive(Clone, Copy)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dir: i32,
}

fn flatten_contour(o: &GlyphOutline, first: usize, last: usize, scale: f32, sx: f32, sy: f32, pts: &mut Vec<Vec2>) {
    let n = last - first + 1;
    if n < 2 { return; }
    let p = |i: usize| -> Vec2 {
        let q = &o.points[first + (i % n)];
        Vec2::new(q.x * scale + sx, -q.y * scale + sy)
    };
    let on = |i: usize| o.points[first + (i % n)].on_curve;

    let mut start = 0usize;
    let mut start_pt = Vec2::ZERO;
    let mut found = false;
    for i in 0..n {
        if on(i) {
            start = i;
            start_pt = p(i);
            found = true;
            break;
        }
    }
    if !found {
        start = 0;
        start_pt = (p(0) + p(1)) * 0.5;
    }

    pts.push(start_pt);
    let mut prev = start_pt;
    let mut k = 1usize;
    while k <= n {
        let i = start + k;
        if on(i) {
            let q = p(i);
            pts.push(q);
            prev = q;
            k += 1;
            continue;
        }
        let ctrl = p(i);
        let end = if on(i + 1) { p(i + 1) } else { (ctrl + p(i + 1)) * 0.5 };
        let len = length(ctrl - prev) + length(end - ctrl);
        let steps = clampi((len * 0.75) as i32, 2, 24);
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            pts.push(prev * (u * u) + ctrl * (2.0 * u * t) + end * (t * t));
        }
        prev = end;
        if on(i + 1) { k += 1; }
        k += 1;
    }
}

/// Rasterizes an outline (font units, y up) scaled by `scale` and shifted by
/// (`shift_x`, `shift_y`) pixels, with `padding` empty pixels around it.
pub fn rasterize_glyph(outline: &GlyphOutline, scale: f32, shift_x: f32, shift_y: f32, padding: i32) -> RasterResult {
    let mut r = RasterResult::default();
    if !outline.valid || outline.points.is_empty() || outline.contour_ends.is_empty() || scale.is_nan() || scale <= 0.0 { return r; }

    let mut edges: Vec<Edge> = Vec::new();
    let mut pts: Vec<Vec2> = Vec::new();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (1e30f32, 1e30f32, -1e30f32, -1e30f32);
    let mut first = 0usize;
    for &ce in &outline.contour_ends {
        let last = ce as usize;
        if last >= outline.points.len() || last < first { break; }
        pts.clear();
        flatten_contour(outline, first, last, scale, shift_x, shift_y, &mut pts);
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            min_x = if a.x < min_x { a.x } else { min_x };
            max_x = if max_x < a.x { a.x } else { max_x };
            min_y = if a.y < min_y { a.y } else { min_y };
            max_y = if max_y < a.y { a.y } else { max_y };
            if (a.y - b.y).abs() < 1e-4 { continue; }
            edges.push(if a.y < b.y {
                Edge { x0: a.x, y0: a.y, x1: b.x, y1: b.y, dir: 1 }
            } else {
                Edge { x0: b.x, y0: b.y, x1: a.x, y1: a.y, dir: -1 }
            });
        }
        first = last + 1;
    }
    if edges.is_empty() { return r; }

    let ix0 = min_x.floor() as i32 - padding;
    let iy0 = min_y.floor() as i32 - padding;
    let ix1 = max_x.ceil() as i32 + padding;
    let iy1 = max_y.ceil() as i32 + padding;
    if ix1 <= ix0 || iy1 <= iy0 || ix1 - ix0 > 1024 || iy1 - iy0 > 1024 { return r; }
    r.width = (ix1 - ix0) as u32;
    r.height = (iy1 - iy0) as u32;
    r.x0 = ix0;
    r.y0 = iy0;

    const SS: i32 = 4;
    let w = r.width as usize;
    let mut cover = vec![0u16; w * r.height as usize];
    let mut xs: Vec<(f32, i32)> = Vec::new();
    for row in 0..r.height as i32 {
        for sub in 0..SS {
            let y = (iy0 + row) as f32 + (sub as f32 + 0.5) / SS as f32;
            xs.clear();
            for e in &edges {
                if y < e.y0 || y >= e.y1 { continue; }
                let t = (y - e.y0) / (e.y1 - e.y0);
                xs.push((e.x0 + t * (e.x1 - e.x0), e.dir));
            }
            if xs.is_empty() { continue; }
            // std::sort on pairs: by x, then by direction.
            xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            let mut winding = 0i32;
            let mut ci = 0usize;
            let line = &mut cover[row as usize * w..(row as usize + 1) * w];
            for sx in 0..(r.width as i32 * SS) {
                let x = ix0 as f32 + (sx as f32 + 0.5) / SS as f32;
                while ci < xs.len() && xs[ci].0 <= x {
                    winding += xs[ci].1;
                    ci += 1;
                }
                if winding != 0 { line[(sx / SS) as usize] += 1; }
            }
        }
    }
    r.pixels = cover.iter().map(|&c| core::cmp::min(255u32, c as u32 * 255 / (SS * SS) as u32) as u8).collect();
    r
}

/// Shelf packer for the atlas (a value type, no global state).
#[derive(Clone, Debug, Default)]
pub struct AtlasPacker {
    width: u32,
    height: u32,
    shelves: Vec<Shelf>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

impl AtlasPacker {
    /// Starts packing into a `w` × `h` area.
    pub fn init(&mut self, w: u32, h: u32) {
        self.width = w;
        self.height = h;
        self.shelves.clear();
    }

    /// Bottom of the last shelf.
    pub fn used_height(&self) -> u32 { self.shelves.last().map_or(0, |s| s.y + s.height) }

    /// Places a `w` × `h` rectangle; `None` when it does not fit.
    pub fn pack(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 || w > self.width || h > self.height { return None; }
        let mut best: Option<usize> = None;
        let mut best_waste = u32::MAX;
        for (i, s) in self.shelves.iter().enumerate() {
            if s.cursor_x + w > self.width || s.height < h { continue; }
            let waste = s.height - h;
            if waste < best_waste {
                best_waste = waste;
                best = Some(i);
                if waste == 0 { break; }
            }
        }
        let idx = match best {
            Some(i) => i,
            None => {
                let y = self.used_height();
                if y + h > self.height { return None; }
                self.shelves.push(Shelf { y, height: h + 1, cursor_x: 0 });
                self.shelves.len() - 1
            }
        };
        let s = &mut self.shelves[idx];
        let out = (s.cursor_x, s.y);
        s.cursor_x += w + 1;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::truetype::{tt_get_glyph_outline, tt_init_font, tests::tiny_font};

    #[test]
    fn square_glyph_has_full_interior() {
        let bytes = tiny_font();
        let info = tt_init_font(&bytes).unwrap();
        let outline = tt_get_glyph_outline(&info, 1);
        let r = rasterize_glyph(&outline, 0.02, 0.0, 0.0, 1);
        assert!(r.width > 4 && r.height > 4);
        // Centre of the square is fully covered, the padding ring is empty.
        let cx = r.width as usize / 2;
        let cy = r.height as usize / 2;
        assert_eq!(r.pixels[cy * r.width as usize + cx], 255);
        assert_eq!(r.pixels[0], 0);
    }

    #[test]
    fn empty_or_bad_outline() {
        assert_eq!(rasterize_glyph(&GlyphOutline::default(), 1.0, 0.0, 0.0, 1), RasterResult::default());
        let bytes = tiny_font();
        let info = tt_init_font(&bytes).unwrap();
        let outline = tt_get_glyph_outline(&info, 1);
        assert_eq!(rasterize_glyph(&outline, 0.0, 0.0, 0.0, 1).width, 0);
        assert_eq!(rasterize_glyph(&outline, 100.0, 0.0, 0.0, 1).width, 0); // > 1024 px
    }

    #[test]
    fn packer_shelves_and_gutters() {
        let mut p = AtlasPacker::default();
        p.init(16, 16);
        assert_eq!(p.pack(3, 3), Some((0, 0)));
        assert_eq!(p.pack(4, 3), Some((4, 0)));
        assert_eq!(p.pack(4, 2), Some((9, 0)));
        assert_eq!(p.pack(10, 5), Some((0, 4)));
        assert_eq!(p.used_height(), 10);
        assert_eq!(p.pack(17, 1), None);
        assert_eq!(p.pack(10, 20), None);
    }
}
