//! RGBA8 images, cropping and comparison (port of `VgImage`, `crop_image`
//! and `compare_images` from `backends/software/vg_renderer_software.vg`).

use vangui::Color;

/// An RGBA8 image, row-major, straight alpha (the C++ `VgImage`, 1.x `VanImage`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl core::fmt::Debug for Image {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Image({}x{}, {} bytes)", self.width, self.height, self.rgba.len())
    }
}

impl Image {
    /// A `width` x `height` image filled with `fill`.
    pub fn new(width: u32, height: u32, fill: Color) -> Image {
        let n = width as usize * height as usize;
        let mut rgba = Vec::with_capacity(n * 4);
        for _ in 0..n {
            rgba.extend_from_slice(&[fill.r(), fill.g(), fill.b(), fill.a()]);
        }
        Image { width, height, rgba }
    }

    /// Wraps pixels; `None` when `rgba` is shorter than `width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Image> {
        (rgba.len() >= width as usize * height as usize * 4).then_some(Image { width, height, rgba })
    }

    /// True when either side is zero.
    pub fn is_empty(&self) -> bool { self.width == 0 || self.height == 0 }

    /// True when the pixel buffer covers the declared size.
    pub fn is_well_formed(&self) -> bool { self.rgba.len() >= self.width as usize * self.height as usize * 4 }

    /// The pixel at (x, y); transparent black outside the image.
    pub fn at(&self, x: u32, y: u32) -> Color {
        if x >= self.width || y >= self.height || !self.is_well_formed() {
            return Color::rgba(0, 0, 0, 0);
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Color::rgba(self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3])
    }

    /// Sets the pixel at (x, y); ignored outside the image.
    pub fn set(&mut self, x: u32, y: u32, c: Color) {
        if x >= self.width || y >= self.height || !self.is_well_formed() {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba[i..i + 4].copy_from_slice(&[c.r(), c.g(), c.b(), c.a()]);
    }
}

/// The part of `src` inside the rectangle (clipped; empty when outside).
pub fn crop_image(src: &Image, x: i32, y: i32, w: i32, h: i32) -> Image {
    let mut out = Image::default();
    if src.is_empty() || !src.is_well_formed() {
        return out;
    }
    let (sw, sh) = (src.width as i64, src.height as i64);
    let x0 = (x as i64).clamp(0, sw);
    let y0 = (y as i64).clamp(0, sh);
    let x1 = (x as i64 + w.max(0) as i64).clamp(0, sw);
    let y1 = (y as i64 + h.max(0) as i64).clamp(0, sh);
    if x1 <= x0 || y1 <= y0 {
        return out;
    }
    out.width = (x1 - x0) as u32;
    out.height = (y1 - y0) as u32;
    let row_bytes = out.width as usize * 4;
    out.rgba = Vec::with_capacity(row_bytes * out.height as usize);
    for row in 0..out.height as usize {
        let start = ((y0 as usize + row) * src.width as usize + x0 as usize) * 4;
        out.rgba.extend_from_slice(&src.rgba[start..start + row_bytes]);
    }
    out
}

/// Result of [`compare_images`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageDiff {
    /// Fraction of pixels whose largest channel difference exceeds the
    /// tolerance (1.0 when the sizes differ).
    pub fraction: f32,
    /// Largest channel difference over the whole image (255 when the sizes differ).
    pub max_diff: i32,
    /// Number of pixels over the tolerance.
    pub bad_pixels: usize,
    /// First pixel over the tolerance, if any.
    pub first_bad: Option<(u32, u32)>,
}

impl ImageDiff {
    /// True when no pixel is over the tolerance.
    pub fn is_match(&self) -> bool { self.bad_pixels == 0 && self.fraction == 0.0 }
}

/// Compares two images channel by channel (C++ `compare_images`, default tolerance 8).
pub fn compare_images(a: &Image, b: &Image, tolerance: i32) -> ImageDiff {
    let n = a.width as usize * a.height as usize * 4;
    if a.width != b.width || a.height != b.height || a.is_empty() || a.rgba.len() < n || b.rgba.len() < n {
        return ImageDiff { fraction: 1.0, max_diff: 255, bad_pixels: usize::MAX, first_bad: Some((0, 0)) };
    }
    let mut bad = 0usize;
    let mut maxd = 0i32;
    let mut first_bad = None;
    for (p, (pa, pb)) in a.rgba[..n].chunks_exact(4).zip(b.rgba[..n].chunks_exact(4)).enumerate() {
        let mut d = 0i32;
        for c in 0..4 {
            d = d.max((pa[c] as i32 - pb[c] as i32).abs());
        }
        maxd = maxd.max(d);
        if d > tolerance {
            if first_bad.is_none() {
                first_bad = Some(((p % a.width as usize) as u32, (p / a.width as usize) as u32));
            }
            bad += 1;
        }
    }
    ImageDiff { fraction: bad as f32 / (n / 4) as f32, max_diff: maxd, bad_pixels: bad, first_bad }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_set_and_bounds() {
        let mut img = Image::new(3, 2, Color::rgba(1, 2, 3, 4));
        assert_eq!(img.at(2, 1), Color::rgba(1, 2, 3, 4));
        assert_eq!(img.at(3, 0), Color::TRANSPARENT);
        img.set(1, 1, Color::rgb(9, 8, 7));
        assert_eq!(img.at(1, 1), Color::rgb(9, 8, 7));
        img.set(5, 5, Color::WHITE); // ignored
        assert!(Image::from_rgba(2, 2, vec![0; 15]).is_none());
        assert!(Image::default().is_empty());
    }

    #[test]
    fn crop_clips_to_the_source() {
        let mut img = Image::new(4, 4, Color::BLACK);
        img.set(2, 2, Color::WHITE);
        let c = crop_image(&img, 1, 1, 10, 10);
        assert_eq!((c.width, c.height), (3, 3));
        assert_eq!(c.at(1, 1), Color::WHITE);
        assert!(crop_image(&img, 10, 10, 2, 2).is_empty());
        assert!(crop_image(&img, -5, -5, 3, 3).is_empty());
        assert_eq!(crop_image(&img, -1, -1, 3, 3).width, 2);
        assert!(crop_image(&img, 0, 0, -3, 3).is_empty());
    }

    #[test]
    fn compare_counts_pixels_over_tolerance() {
        let a = Image::new(4, 1, Color::rgb(100, 100, 100));
        let mut b = a.clone();
        b.set(1, 0, Color::rgb(105, 100, 100));
        b.set(3, 0, Color::rgb(100, 100, 130));
        let d = compare_images(&a, &b, 8);
        assert_eq!((d.bad_pixels, d.max_diff, d.first_bad), (1, 30, Some((3, 0))));
        assert!((d.fraction - 0.25).abs() < 1e-6);
        assert!(compare_images(&a, &a, 0).is_match());
        let other = Image::new(2, 2, Color::BLACK);
        assert_eq!(compare_images(&a, &other, 8).fraction, 1.0);
    }
}
