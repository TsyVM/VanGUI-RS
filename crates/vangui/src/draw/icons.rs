//! Built-in procedural icons (port of `src/draw/vg_icons.vg` and the icon
//! part of `include/vangui/vangui.h`): vector icons drawn directly with draw
//! list primitives — no font or texture atlas.
//!
//! Every icon draws into the square `[pos, pos + sz]`. In C++ `sz <= 0` means
//! "the current font size"; Rust has no current context, so the free
//! functions use [`ICON_FALLBACK_SIZE`] there and [`Context::icon_default_size`]
//! gives the font-sized default ([`Context::icon_button`] applies it).

use crate::core::context::Context;
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::math::{HALF_PI, TWO_PI};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::{DrawFlags, DrawList};

/// Size used for `sz <= 0` without a context (the C++ no-context fallback).
pub const ICON_FALLBACK_SIZE: f32 = 16.0;

/// Icon draw function type (`IconDrawFn`): list, position, size, colour, thickness.
pub type IconDrawFn = fn(&mut DrawList, Vec2, f32, Color, f32);

#[inline]
fn size_or_default(sz: f32) -> f32 { if sz <= 0.0 { ICON_FALLBACK_SIZE } else { sz } }

/// Maps [0,1] coordinates onto the icon bounding box.
#[derive(Clone, Copy)]
struct IconBounds {
    min: Vec2,
    size: f32,
}

impl IconBounds {
    #[inline]
    fn pt(&self, x: f32, y: f32) -> Vec2 { Vec2::new(self.min.x + x * self.size, self.min.y + y * self.size) }
}

// -- Arrows (filled triangles) -------------------------------------------------------

pub fn icon_arrow_right(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_triangle_filled(b.pt(0.2, 0.15), b.pt(0.2, 0.85), b.pt(0.8, 0.5), col);
}
pub fn icon_arrow_left(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_triangle_filled(b.pt(0.8, 0.15), b.pt(0.8, 0.85), b.pt(0.2, 0.5), col);
}
pub fn icon_arrow_up(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_triangle_filled(b.pt(0.15, 0.8), b.pt(0.85, 0.8), b.pt(0.5, 0.2), col);
}
pub fn icon_arrow_down(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_triangle_filled(b.pt(0.15, 0.2), b.pt(0.85, 0.2), b.pt(0.5, 0.8), col);
}

// -- Chevrons (stroked angle brackets) ----------------------------------------------

pub fn icon_chevron_right(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.35, 0.15), b.pt(0.65, 0.5), col, thickness);
    dl.add_line_with(b.pt(0.65, 0.5), b.pt(0.35, 0.85), col, thickness);
}
pub fn icon_chevron_left(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.65, 0.15), b.pt(0.35, 0.5), col, thickness);
    dl.add_line_with(b.pt(0.35, 0.5), b.pt(0.65, 0.85), col, thickness);
}
pub fn icon_chevron_up(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.15, 0.65), b.pt(0.5, 0.35), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.35), b.pt(0.85, 0.65), col, thickness);
}
pub fn icon_chevron_down(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.15, 0.35), b.pt(0.5, 0.65), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.65), b.pt(0.85, 0.35), col, thickness);
}

// -- Actions ---------------------------------------------------------------------

pub fn icon_close(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.2, 0.2), b.pt(0.8, 0.8), col, thickness);
    dl.add_line_with(b.pt(0.8, 0.2), b.pt(0.2, 0.8), col, thickness);
}
pub fn icon_plus(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.5, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.15, 0.5), b.pt(0.85, 0.5), col, thickness);
}
pub fn icon_minus(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.15, 0.5), b.pt(0.85, 0.5), col, thickness);
}
pub fn icon_check(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.18, 0.52), b.pt(0.40, 0.75), col, thickness);
    dl.add_line_with(b.pt(0.40, 0.75), b.pt(0.82, 0.25), col, thickness);
}
pub fn icon_search(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let b = IconBounds { min: pos, size: sz };
    let (cx, cy, r) = (pos.x + sz * 0.42, pos.y + sz * 0.42, sz * 0.25);
    dl.add_circle_with(Vec2::new(cx, cy), r, col, 20, thickness);
    // Handle line
    let (hx, hy) = (cx + r * 0.707, cy + r * 0.707);
    dl.add_line_with(Vec2::new(hx, hy), b.pt(0.82, 0.82), col, thickness);
}
pub fn icon_gear(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let (cx, cy) = (pos.x + sz * 0.5, pos.y + sz * 0.5);
    let (outer, inner) = (sz * 0.42, sz * 0.28);
    // Gear teeth as short radial lines
    let teeth = 8;
    for i in 0..teeth {
        let angle = i as f32 * TWO_PI / teeth as f32;
        let (cos_a, sin_a) = (angle.cos(), angle.sin());
        dl.add_line_with(Vec2::new(cx + inner * cos_a, cy + inner * sin_a), Vec2::new(cx + outer * cos_a, cy + outer * sin_a), col, thickness * 1.5);
    }
    // Inner circle
    dl.add_circle_with(Vec2::new(cx, cy), inner * 0.65, col, 16, thickness);
}
pub fn icon_menu(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.15, 0.28), b.pt(0.85, 0.28), col, thickness);
    dl.add_line_with(b.pt(0.15, 0.50), b.pt(0.85, 0.50), col, thickness);
    dl.add_line_with(b.pt(0.15, 0.72), b.pt(0.85, 0.72), col, thickness);
}
pub fn icon_more_vert(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let sz = size_or_default(sz);
    let cx = pos.x + sz * 0.5;
    let dot_r = sz * 0.06;
    dl.add_circle_filled_with(Vec2::new(cx, pos.y + sz * 0.25), dot_r, col, 8);
    dl.add_circle_filled_with(Vec2::new(cx, pos.y + sz * 0.50), dot_r, col, 8);
    dl.add_circle_filled_with(Vec2::new(cx, pos.y + sz * 0.75), dot_r, col, 8);
}
pub fn icon_more_horiz(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color) {
    let sz = size_or_default(sz);
    let cy = pos.y + sz * 0.5;
    let dot_r = sz * 0.06;
    dl.add_circle_filled_with(Vec2::new(pos.x + sz * 0.25, cy), dot_r, col, 8);
    dl.add_circle_filled_with(Vec2::new(pos.x + sz * 0.50, cy), dot_r, col, 8);
    dl.add_circle_filled_with(Vec2::new(pos.x + sz * 0.75, cy), dot_r, col, 8);
}
pub fn icon_home(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    // Roof
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.15, 0.50), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.85, 0.50), col, thickness);
    // Walls
    dl.add_line_with(b.pt(0.22, 0.47), b.pt(0.22, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.78, 0.47), b.pt(0.78, 0.85), col, thickness);
    // Floor
    dl.add_line_with(b.pt(0.22, 0.85), b.pt(0.78, 0.85), col, thickness);
    // Door
    dl.add_line_with(b.pt(0.42, 0.85), b.pt(0.42, 0.62), col, thickness);
    dl.add_line_with(b.pt(0.58, 0.85), b.pt(0.58, 0.62), col, thickness);
    dl.add_line_with(b.pt(0.42, 0.62), b.pt(0.58, 0.62), col, thickness);
}
pub fn icon_star(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, filled: bool) {
    let sz = size_or_default(sz);
    let (cx, cy) = (pos.x + sz * 0.5, pos.y + sz * 0.5);
    let (outer_r, inner_r) = (sz * 0.42, sz * 0.18);
    let mut pts = [Vec2::ZERO; 10];
    for (i, p) in pts.iter_mut().enumerate() {
        let angle = i as f32 * TWO_PI / 10.0 - HALF_PI;
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        *p = Vec2::new(cx + r * angle.cos(), cy + r * angle.sin());
    }
    for i in 0..10 {
        let next = (i + 1) % 10;
        if filled {
            dl.add_triangle_filled(Vec2::new(cx, cy), pts[i], pts[next], col);
        } else {
            dl.add_line(pts[i], pts[next], col);
        }
    }
}
pub fn icon_heart(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, filled: bool) {
    let sz = size_or_default(sz);
    let cx = pos.x + sz * 0.5;
    let (top_y, bot_y, half) = (pos.y + sz * 0.28, pos.y + sz * 0.82, sz * 0.24);
    if filled {
        dl.add_circle_filled_with(Vec2::new(cx - half, top_y), half, col, 16);
        dl.add_circle_filled_with(Vec2::new(cx + half, top_y), half, col, 16);
        dl.add_triangle_filled(Vec2::new(cx - half * 2.0, top_y + half * 0.2), Vec2::new(cx + half * 2.0, top_y + half * 0.2), Vec2::new(cx, bot_y), col);
    } else {
        dl.add_circle_with(Vec2::new(cx - half, top_y), half, col, 16, 1.0);
        dl.add_circle_with(Vec2::new(cx + half, top_y), half, col, 16, 1.0);
        dl.add_line(Vec2::new(cx - half * 2.0, top_y + half * 0.3), Vec2::new(cx, bot_y), col);
        dl.add_line(Vec2::new(cx + half * 2.0, top_y + half * 0.3), Vec2::new(cx, bot_y), col);
    }
}
pub fn icon_eye(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let (cx, cy) = (pos.x + sz * 0.5, pos.y + sz * 0.5);
    // Outer eye shape: two arcs approximated with lines
    let segs = 12;
    for i in 0..segs {
        let t0 = i as f32 / segs as f32;
        let t1 = (i + 1) as f32 / segs as f32;
        let x0 = pos.x + sz * (0.08 + 0.84 * t0);
        let x1 = pos.x + sz * (0.08 + 0.84 * t1);
        let curve0 = 4.0 * t0 * (1.0 - t0);
        let curve1 = 4.0 * t1 * (1.0 - t1);
        dl.add_line_with(Vec2::new(x0, cy - curve0 * sz * 0.22), Vec2::new(x1, cy - curve1 * sz * 0.22), col, thickness);
        dl.add_line_with(Vec2::new(x0, cy + curve0 * sz * 0.22), Vec2::new(x1, cy + curve1 * sz * 0.22), col, thickness);
    }
    // Pupil
    dl.add_circle_filled_with(Vec2::new(cx, cy), sz * 0.09, col, 12);
    dl.add_circle_with(Vec2::new(cx, cy), sz * 0.15, col, 12, thickness);
}
pub fn icon_trash(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    // Lid
    dl.add_line_with(b.pt(0.18, 0.25), b.pt(0.82, 0.25), col, thickness);
    dl.add_line_with(b.pt(0.38, 0.25), b.pt(0.38, 0.15), col, thickness);
    dl.add_line_with(b.pt(0.62, 0.25), b.pt(0.62, 0.15), col, thickness);
    dl.add_line_with(b.pt(0.38, 0.15), b.pt(0.62, 0.15), col, thickness);
    // Body
    dl.add_line_with(b.pt(0.22, 0.25), b.pt(0.26, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.78, 0.25), b.pt(0.74, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.26, 0.85), b.pt(0.74, 0.85), col, thickness);
    // Lines inside
    dl.add_line_with(b.pt(0.40, 0.35), b.pt(0.41, 0.78), col, thickness * 0.7);
    dl.add_line_with(b.pt(0.50, 0.35), b.pt(0.50, 0.78), col, thickness * 0.7);
    dl.add_line_with(b.pt(0.60, 0.35), b.pt(0.59, 0.78), col, thickness * 0.7);
}
pub fn icon_edit(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.18, 0.82), b.pt(0.72, 0.28), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.82), b.pt(0.25, 0.72), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.82), b.pt(0.28, 0.78), col, thickness);
    dl.add_line_with(b.pt(0.72, 0.28), b.pt(0.82, 0.18), col, thickness * 1.5);
}
pub fn icon_copy(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_rect_with(b.pt(0.15, 0.15), b.pt(0.62, 0.62), col, 0.0, thickness, DrawFlags::NONE);
    dl.add_rect_with(b.pt(0.38, 0.38), b.pt(0.85, 0.85), col, 0.0, thickness, DrawFlags::NONE);
}
pub fn icon_lock(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let b = IconBounds { min: pos, size: sz };
    dl.add_rect_with(b.pt(0.22, 0.48), b.pt(0.78, 0.85), col, 2.0, thickness, DrawFlags::NONE);
    dl.add_line_with(b.pt(0.30, 0.48), b.pt(0.30, 0.32), col, thickness);
    dl.add_line_with(b.pt(0.70, 0.48), b.pt(0.70, 0.32), col, thickness);
    dl.add_line_with(b.pt(0.30, 0.32), b.pt(0.38, 0.18), col, thickness);
    dl.add_line_with(b.pt(0.70, 0.32), b.pt(0.62, 0.18), col, thickness);
    dl.add_line_with(b.pt(0.38, 0.18), b.pt(0.62, 0.18), col, thickness);
    dl.add_circle_filled_with(b.pt(0.5, 0.62), sz * 0.04, col, 8);
}
pub fn icon_unlock(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let b = IconBounds { min: pos, size: sz };
    dl.add_rect_with(b.pt(0.22, 0.48), b.pt(0.78, 0.85), col, 2.0, thickness, DrawFlags::NONE);
    dl.add_line_with(b.pt(0.30, 0.48), b.pt(0.30, 0.32), col, thickness);
    dl.add_line_with(b.pt(0.30, 0.32), b.pt(0.38, 0.18), col, thickness);
    dl.add_line_with(b.pt(0.38, 0.18), b.pt(0.62, 0.18), col, thickness);
    dl.add_line_with(b.pt(0.62, 0.18), b.pt(0.70, 0.25), col, thickness);
    dl.add_circle_filled_with(b.pt(0.5, 0.62), sz * 0.04, col, 8);
}
pub fn icon_warning(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let b = IconBounds { min: pos, size: sz };
    dl.add_line_with(b.pt(0.5, 0.12), b.pt(0.12, 0.88), col, thickness);
    dl.add_line_with(b.pt(0.12, 0.88), b.pt(0.88, 0.88), col, thickness);
    dl.add_line_with(b.pt(0.88, 0.88), b.pt(0.5, 0.12), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.38), b.pt(0.5, 0.62), col, thickness * 1.2);
    dl.add_circle_filled_with(b.pt(0.5, 0.74), sz * 0.03, col, 8);
}
pub fn icon_info(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let (cx, cy) = (pos.x + sz * 0.5, pos.y + sz * 0.5);
    dl.add_circle_with(Vec2::new(cx, cy), sz * 0.40, col, 20, thickness);
    dl.add_circle_filled_with(Vec2::new(cx, cy - sz * 0.15), sz * 0.035, col, 8);
    dl.add_line_with(Vec2::new(cx, cy - sz * 0.05), Vec2::new(cx, cy + sz * 0.22), col, thickness * 1.2);
}
pub fn icon_refresh(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let (cx, cy, r) = (pos.x + sz * 0.5, pos.y + sz * 0.5, sz * 0.32);
    // Three quarters of a circle
    let segs = 18;
    for i in 0..segs {
        let a0 = i as f32 * (TWO_PI * 0.75) / segs as f32 - HALF_PI;
        let a1 = (i + 1) as f32 * (TWO_PI * 0.75) / segs as f32 - HALF_PI;
        dl.add_line_with(Vec2::new(cx + r * a0.cos(), cy + r * a0.sin()), Vec2::new(cx + r * a1.cos(), cy + r * a1.sin()), col, thickness);
    }
    // Arrow head at the end
    let end_angle = TWO_PI * 0.75 - HALF_PI;
    let tip = Vec2::new(cx + r * end_angle.cos(), cy + r * end_angle.sin());
    let arr = sz * 0.10;
    dl.add_line_with(tip, Vec2::new(tip.x + arr, tip.y - arr * 0.5), col, thickness);
    dl.add_line_with(tip, Vec2::new(tip.x + arr * 0.5, tip.y + arr), col, thickness);
}
pub fn icon_download(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.5, 0.62), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.62), b.pt(0.32, 0.48), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.62), b.pt(0.68, 0.48), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.72), b.pt(0.18, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.85), b.pt(0.82, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.82, 0.85), b.pt(0.82, 0.72), col, thickness);
}
pub fn icon_upload(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.5, 0.62), b.pt(0.5, 0.15), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.32, 0.30), col, thickness);
    dl.add_line_with(b.pt(0.5, 0.15), b.pt(0.68, 0.30), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.72), b.pt(0.18, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.18, 0.85), b.pt(0.82, 0.85), col, thickness);
    dl.add_line_with(b.pt(0.82, 0.85), b.pt(0.82, 0.72), col, thickness);
}
pub fn icon_file(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.22, 0.10), b.pt(0.22, 0.90), col, thickness);
    dl.add_line_with(b.pt(0.22, 0.90), b.pt(0.78, 0.90), col, thickness);
    dl.add_line_with(b.pt(0.78, 0.90), b.pt(0.78, 0.30), col, thickness);
    dl.add_line_with(b.pt(0.78, 0.30), b.pt(0.58, 0.10), col, thickness);
    dl.add_line_with(b.pt(0.58, 0.10), b.pt(0.22, 0.10), col, thickness);
    // Dog-ear fold
    dl.add_line_with(b.pt(0.58, 0.10), b.pt(0.58, 0.30), col, thickness);
    dl.add_line_with(b.pt(0.58, 0.30), b.pt(0.78, 0.30), col, thickness);
}
pub fn icon_folder(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let b = IconBounds { min: pos, size: size_or_default(sz) };
    dl.add_line_with(b.pt(0.12, 0.22), b.pt(0.12, 0.82), col, thickness);
    dl.add_line_with(b.pt(0.12, 0.82), b.pt(0.88, 0.82), col, thickness);
    dl.add_line_with(b.pt(0.88, 0.82), b.pt(0.88, 0.32), col, thickness);
    dl.add_line_with(b.pt(0.88, 0.32), b.pt(0.48, 0.32), col, thickness);
    dl.add_line_with(b.pt(0.48, 0.32), b.pt(0.42, 0.22), col, thickness);
    dl.add_line_with(b.pt(0.42, 0.22), b.pt(0.12, 0.22), col, thickness);
}
pub fn icon_user(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let cx = pos.x + sz * 0.5;
    dl.add_circle_with(Vec2::new(cx, pos.y + sz * 0.30), sz * 0.15, col, 16, thickness);
    let b = IconBounds { min: pos, size: sz };
    dl.add_line_with(b.pt(0.20, 0.85), b.pt(0.28, 0.62), col, thickness);
    dl.add_line_with(b.pt(0.28, 0.62), b.pt(0.40, 0.55), col, thickness);
    dl.add_line_with(b.pt(0.40, 0.55), b.pt(0.60, 0.55), col, thickness);
    dl.add_line_with(b.pt(0.60, 0.55), b.pt(0.72, 0.62), col, thickness);
    dl.add_line_with(b.pt(0.72, 0.62), b.pt(0.80, 0.85), col, thickness);
}
pub fn icon_power(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32) {
    let sz = size_or_default(sz);
    let (cx, cy, r) = (pos.x + sz * 0.5, pos.y + sz * 0.52, sz * 0.32);
    // Three quarters of a circle, open at the top
    let segs = 16;
    let gap_half = 0.4f32;
    for i in 0..segs {
        let a0 = HALF_PI + gap_half + i as f32 * (TWO_PI - 2.0 * gap_half) / segs as f32;
        let a1 = HALF_PI + gap_half + (i + 1) as f32 * (TWO_PI - 2.0 * gap_half) / segs as f32;
        dl.add_line_with(Vec2::new(cx + r * a0.cos(), cy + r * a0.sin()), Vec2::new(cx + r * a1.cos(), cy + r * a1.sin()), col, thickness);
    }
    // Vertical line in the gap
    dl.add_line_with(Vec2::new(cx, cy - r - sz * 0.02), Vec2::new(cx, cy - sz * 0.02), col, thickness);
}

impl Context {
    /// Icon size for `sz <= 0`: the current font size.
    pub fn icon_default_size(&self) -> f32 { self.style.font_size }

    /// Icon button: draws an icon as a clickable button (`sz <= 0`: font size).
    ///
    /// Uses `sz = 0.0`; [`icon_button_with`](Self::icon_button_with) takes every argument.
    pub fn icon_button(&mut self, label: &str, draw_fn: IconDrawFn) -> bool { self.icon_button_with(label, draw_fn, 0.0) }
    /// [`icon_button`](Self::icon_button) with every argument.
    ///
    /// Icon button: draws an icon as a clickable button (`sz <= 0`: font size).
    pub fn icon_button_with(&mut self, label: &str, draw_fn: IconDrawFn, sz: f32) -> bool {
        let Some(w) = self.current_window else { return false };
        let sz = if sz <= 0.0 { self.icon_default_size() } else { sz };
        let padding = self.style.frame_padding.x;
        let total_size = Vec2::new(sz + padding * 2.0, sz + padding * 2.0);
        let id = hash_str(label, self.id_seed());
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, pos + total_size);
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        self.item_add(id, bb);
        let style = &self.style;
        let bg = if held {
            style.colors[StyleColor::ButtonActive]
        } else if hovered {
            style.colors[StyleColor::ButtonHovered]
        } else {
            Color::rgba(0, 0, 0, 0)
        };
        let rounding = style.frame_rounding;
        let icon_col = style.colors[StyleColor::Text];
        let dl = &mut self.win_mut(w).draw_list;
        if bg.a() > 0 { dl.add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE); }
        draw_fn(dl, Vec2::new(pos.x + padding, pos.y + padding), sz, icon_col, 1.5);
        self.item_size(total_size, -1.0);
        self.item_state.last_item_rect = bb;
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws() {
        let mut dl = DrawList::new();
        dl.reset_for_new_frame();
        let fns: [IconDrawFn; 22] = [
            icon_chevron_right, icon_chevron_left, icon_chevron_up, icon_chevron_down, icon_close, icon_plus, icon_minus, icon_check,
            icon_search, icon_gear, icon_menu, icon_home, icon_eye, icon_trash, icon_edit, icon_copy, icon_lock, icon_unlock, icon_warning,
            icon_info, icon_refresh, icon_power,
        ];
        let white = Color::rgba(255, 255, 255, 255);
        for f in fns {
            let before = dl.vtx_count();
            f(&mut dl, Vec2::ZERO, 24.0, white, 1.5);
            assert!(dl.vtx_count() > before);
        }
        for f in [icon_download, icon_upload, icon_file, icon_folder, icon_user] { f(&mut dl, Vec2::ZERO, 0.0, white, 1.0); }
        icon_arrow_right(&mut dl, Vec2::ZERO, 16.0, white);
        icon_star(&mut dl, Vec2::ZERO, 16.0, white, true);
        icon_heart(&mut dl, Vec2::ZERO, 16.0, white, false);
        icon_more_vert(&mut dl, Vec2::ZERO, 16.0, white);
    }
}
