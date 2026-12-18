//! Backdrop blur: shared math for every renderer (port of
//! `include/vangui/draw/vg_blur.h`).
//!
//! The region behind a panel, grown by three sigma, is copied out of the
//! render target, reduced by a power of two until sigma is at most
//! [`MAX_SIGMA`] texels, blurred horizontally then vertically, and drawn back
//! inside the panel's rounded rectangle. Renderers recognise blur commands
//! with [`DrawList::is_blur_command`](super::draw_list::DrawList::is_blur_command)
//! and read the parameters with `blur_request`. No graphics API calls here.

use super::draw_list::BlurRequest;
use crate::core::math::{clampf, maxf, minf};
use crate::core::types::Vec2;

/// Texels after downsampling.
pub const MAX_SIGMA: f32 = 4.0;
/// Bilinear taps per side, centre included.
pub const MAX_TAPS: usize = 12;

/// Sigma in framebuffer pixels for a requested blur radius.
#[inline]
pub fn sigma_for(radius: f32) -> f32 { maxf(radius, 0.0) * 0.5 }

/// Power of two the region is reduced by (sigma / factor <= MAX_SIGMA, at most 8).
pub fn downsample(sigma: f32) -> i32 {
    let mut f = 1;
    while f < 8 && sigma / f as f32 > MAX_SIGMA { f *= 2; }
    f
}

/// How far outside the panel the copy reaches.
#[inline]
pub fn margin(sigma: f32) -> f32 { (sigma * 3.0).ceil() + 2.0 }

/// A symmetric Gaussian as bilinear taps (for GPU shaders).
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    pub taps: i32,
    pub offsets: [f32; MAX_TAPS],
    pub weights: [f32; MAX_TAPS],
}

/// Gaussian kernel for `sigma` (a single tap below 0.3).
pub fn make_kernel(sigma: f32) -> Kernel {
    let mut k = Kernel { taps: 1, offsets: [0.0; MAX_TAPS], weights: [0.0; MAX_TAPS] };
    if sigma.is_nan() || sigma < 0.3 {
        k.weights[0] = 1.0;
        return k;
    }
    let reach = (sigma * 3.0).ceil() as i32;
    let n = reach.min(63);
    let mut w = [0.0f32; 64];
    let mut sum = 0.0f32;
    for i in 0..=n {
        w[i as usize] = (-0.5 * (i * i) as f32 / (sigma * sigma)).exp();
        sum += if i == 0 { w[i as usize] } else { 2.0 * w[i as usize] };
    }
    for i in 0..=n { w[i as usize] /= sum; }
    k.offsets[0] = 0.0;
    k.weights[0] = w[0];
    let mut t = 1usize;
    let mut i = 1;
    while i <= n && t < MAX_TAPS {
        let a = w[i as usize];
        let b = if i < n { w[i as usize + 1] } else { 0.0 };
        k.weights[t] = a + b;
        k.offsets[t] = if a + b > 0.0 { (i as f32 * a + (i + 1) as f32 * b) / (a + b) } else { i as f32 };
        i += 2;
        t += 1;
    }
    k.taps = t as i32;
    k
}

/// Pixel rectangle to copy for a panel (clipped to the framebuffer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// The panel grown by `m`, clipped; `None` when less than 2×2 is on screen.
pub fn region_for(x0: f32, y0: f32, x1: f32, y1: f32, m: f32, fb_w: i32, fb_h: i32) -> Option<Region> {
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() { return None; }
    let lim = 1.0e7f32;
    let ax = (clampf(x0 - m, -lim, lim).floor() as i32).max(0);
    let ay = (clampf(y0 - m, -lim, lim).floor() as i32).max(0);
    let bx = (clampf(x1 + m, -lim, lim).ceil() as i32).min(fb_w);
    let by = (clampf(y1 + m, -lim, lim).ceil() as i32).min(fb_h);
    if bx - ax < 2 || by - ay < 2 { return None; }
    Some(Region { x0: ax, y0: ay, x1: bx, y1: by })
}

/// Signed distance from (px, py) to a rounded rectangle (negative inside).
pub fn rounded_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let r = clampf(r, 0.0, minf(hx, hy));
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let ox = maxf(qx, 0.0);
    let oy = maxf(qy, 0.0);
    (ox * ox + oy * oy).sqrt() + minf(maxf(qx, qy), 0.0) - r
}

/// A blur request mapped into framebuffer pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pass {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub cx0: f32,
    pub cy0: f32,
    pub cx1: f32,
    pub cy1: f32,
    pub rounding: f32,
    pub sigma: f32,
    pub saturation: f32,
}

/// Maps a request into framebuffer pixels; `None` when nothing is visible.
pub fn make_pass(req: &BlurRequest, display_pos: Vec2, scale: Vec2, fb_w: i32, fb_h: i32) -> Option<Pass> {
    let p = Pass {
        x0: (req.rect.min.x - display_pos.x) * scale.x,
        y0: (req.rect.min.y - display_pos.y) * scale.y,
        x1: (req.rect.max.x - display_pos.x) * scale.x,
        y1: (req.rect.max.y - display_pos.y) * scale.y,
        cx0: maxf(0.0, (req.clip_rect.min.x - display_pos.x) * scale.x),
        cy0: maxf(0.0, (req.clip_rect.min.y - display_pos.y) * scale.y),
        cx1: minf(fb_w as f32, (req.clip_rect.max.x - display_pos.x) * scale.x),
        cy1: minf(fb_h as f32, (req.clip_rect.max.y - display_pos.y) * scale.y),
        rounding: req.rounding * minf(scale.x, scale.y),
        sigma: sigma_for(req.radius * maxf(scale.x, scale.y)),
        saturation: req.saturation,
    };
    if !(p.x1 > p.x0 && p.y1 > p.y0 && p.cx1 > p.cx0 && p.cy1 > p.cy0) { return None; }
    if maxf(p.x0, p.cx0) >= minf(p.x1, p.cx1) || maxf(p.y0, p.cy0) >= minf(p.y1, p.cy1) { return None; }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::Rect;

    #[test]
    fn kernel_weights_sum_to_one() {
        for s in [0.5f32, 1.0, 2.5, 4.0] {
            let k = make_kernel(s);
            let total: f32 = k.weights[0] + 2.0 * k.weights[1..k.taps as usize].iter().sum::<f32>();
            assert!((total - 1.0).abs() < 1e-4, "{s}: {total}");
        }
        assert_eq!(make_kernel(0.1).taps, 1);
    }

    #[test]
    fn downsample_and_regions() {
        assert_eq!(downsample(3.0), 1);
        assert_eq!(downsample(10.0), 4);
        assert_eq!(downsample(1000.0), 8);
        assert_eq!(region_for(10.0, 10.0, 20.0, 20.0, 5.0, 100, 100), Some(Region { x0: 5, y0: 5, x1: 25, y1: 25 }));
        assert_eq!(region_for(-50.0, -50.0, -40.0, -40.0, 1.0, 100, 100), None);
        assert!(rounded_rect_sdf(15.0, 15.0, 10.0, 10.0, 20.0, 20.0, 2.0) < 0.0);
        let req = BlurRequest { rect: Rect::from_coords(0.0, 0.0, 10.0, 10.0), clip_rect: Rect::from_coords(0.0, 0.0, 100.0, 100.0), ..Default::default() };
        assert!(make_pass(&req, Vec2::ZERO, Vec2::new(1.0, 1.0), 64, 64).is_some());
    }
}
