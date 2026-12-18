//! Math utilities (port of `include/vangui/core/vg_math.h`).
//!
//! Scalar and vector helpers, HSV conversion and Bézier evaluation, with the
//! same operation order as the C++ header so results match bit for bit.

use super::types::{length_sq, Color, Vec2};

pub const PI: f32 = core::f32::consts::PI;
pub const TWO_PI: f32 = PI * 2.0;
pub const HALF_PI: f32 = PI * 0.5;
pub const INV_PI: f32 = 1.0 / PI;
pub const EPSILON: f32 = 1e-6;

/// `a + (b - a) * t`.
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
/// Clamp to 0..1 (NaN stays NaN, as in C++).
#[inline]
pub fn clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }
/// Maps `v` from [in_min, in_max] to [out_min, out_max].
#[inline]
pub fn remap(v: f32, in_min: f32, in_max: f32, out_min: f32, out_max: f32) -> f32 {
    let t = (v - in_min) / (in_max - in_min);
    lerp(out_min, out_max, t)
}
/// Rounds to the nearest multiple of `grid` (no-op for a non-positive grid).
#[inline]
pub fn snap(v: f32, grid: f32) -> f32 {
    if grid <= 0.0 { return v; }
    (v / grid + 0.5).floor() * grid
}
/// Component-wise lerp.
#[inline]
pub fn lerp2(a: Vec2, b: Vec2, t: f32) -> Vec2 { Vec2::new(lerp(a.x, b.x, t), lerp(a.y, b.y, t)) }
/// Component-wise minimum (`std::min` semantics: `b < a ? b : a`).
#[inline]
pub fn vmin(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(minf(a.x, b.x), minf(a.y, b.y)) }
/// Component-wise maximum (`std::max` semantics: `a < b ? b : a`).
#[inline]
pub fn vmax(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(maxf(a.x, b.x), maxf(a.y, b.y)) }
/// Euclidean length.
#[inline]
pub fn length(v: Vec2) -> f32 { length_sq(v).sqrt() }
/// Unit vector, or zero for a (near-)zero vector.
#[inline]
pub fn normalize(v: Vec2) -> Vec2 {
    let len = length(v);
    if len < EPSILON { return Vec2::ZERO; }
    v / len
}

/// `std::min(a, b)`: returns `a` unless `b < a` (so NaN handling matches C++).
#[inline]
pub fn minf(a: f32, b: f32) -> f32 { if b < a { b } else { a } }
/// `std::max(a, b)`: returns `a` unless `a < b`.
#[inline]
pub fn maxf(a: f32, b: f32) -> f32 { if a < b { b } else { a } }
/// `std::clamp(v, lo, hi)`: `v < lo ? lo : hi < v ? hi : v`.
#[inline]
pub fn clampf(v: f32, lo: f32, hi: f32) -> f32 { if v < lo { lo } else if hi < v { hi } else { v } }
/// Integer `std::clamp`.
#[inline]
pub fn clampi(v: i32, lo: i32, hi: i32) -> i32 { if v < lo { lo } else if hi < v { hi } else { v } }

/// HSV (all 0..1) to a packed colour.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32, a: f32) -> Color {
    if s <= 0.0 { return Color::from_float(v, v, v, a); }
    let mut h = h % 1.0;
    if h < 0.0 { h += 1.0; }
    h *= 6.0;
    let sector = h as i32;
    let frac = h - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * frac);
    let t = v * (1.0 - s * (1.0 - frac));
    match sector {
        0 => Color::from_float(v, t, p, a),
        1 => Color::from_float(q, v, p, a),
        2 => Color::from_float(p, v, t, a),
        3 => Color::from_float(p, q, v, a),
        4 => Color::from_float(t, p, v, a),
        _ => Color::from_float(v, p, q, a),
    }
}

/// Quadratic Bézier at `t`.
#[inline]
pub fn bezier_quadratic(p0: Vec2, p1: Vec2, p2: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    p0 * (u * u) + p1 * (2.0 * u * t) + p2 * (t * t)
}

/// Cubic Bézier at `t`.
#[inline]
pub fn bezier_cubic(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    p0 * (u2 * u) + p1 * (3.0 * u2 * t) + p2 * (3.0 * u * t2) + p3 * (t2 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std_min_max_semantics() {
        assert_eq!(minf(1.0, 2.0), 1.0);
        assert!(minf(f32::NAN, 1.0).is_nan());
        assert_eq!(minf(1.0, f32::NAN), 1.0);
        assert_eq!(clampf(5.0, 0.0, 1.0), 1.0);
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0, 1.0), Color::rgb(255, 0, 0));
        assert_eq!(hsv_to_rgb(1.0 / 3.0, 1.0, 1.0, 1.0), Color::rgb(0, 255, 0));
        assert_eq!(hsv_to_rgb(0.5, 0.0, 0.5, 1.0), Color::rgb(128, 128, 128));
    }

    #[test]
    fn bezier_endpoints() {
        let (a, b, c, d) = (Vec2::new(0.0, 0.0), Vec2::new(1.0, 2.0), Vec2::new(3.0, 2.0), Vec2::new(4.0, 0.0));
        assert_eq!(bezier_cubic(a, b, c, d, 0.0), a);
        assert_eq!(bezier_cubic(a, b, c, d, 1.0), d);
        assert_eq!(bezier_quadratic(a, b, d, 1.0), d);
    }
}
