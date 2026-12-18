//! Transform gizmo, view cube, gizmo toolbar and matrix helpers (port of
//! `src/widgets/vg_gizmo3d.vg`, the 1.x vangui_gizmo).
//!
//! Conventions inside: points are row vectors, p' = p * M, so a matrix's
//! rows 0..2 are the object's axes in world space and row 3 its position.
//! Every direction the user sees (screen right, the side facing the camera,
//! which way a turn goes on screen) is measured by projecting through the
//! matrices given, so the scene's handedness does not matter.
//!
//! ```ignore
//! if ctx.gizmo("move", &view, &proj, &mut object) {
//!     apply_to_selection(&object);
//! }
//! ```
//!
//! The state (style, the one drag in progress, axis flips, view cubes) is
//! per context.

use std::collections::HashMap;

use crate::anim::motion::{AnimParams, Easing};
use crate::core::compat::MouseSource;
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, HoveredFlags};
use crate::core::input_types::{Key, ModFlags, MouseButton, MouseCursor};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::draw::icon_set::Icon;
use crate::draw::vector::{fill_path, mix_color_rgb, stroke_circle, stroke_line, stroke_path, Stroke};
use crate::effects::COLOR_AUTO;
use crate::util::objects::CommandStack;
use crate::widgets::common::cbuf_string;
use crate::widgets::gizmo::{GizmoFlags, GizmoOp, GizmoOptions, GizmoPart, GizmoSpace, GizmoStyle, GizmoTransform2D, ViewCubeFlags};
use crate::widgets::touch::CanvasView;

const GZ_F32_MAX: f32 = f32::MAX;
const GZ_PI: f32 = std::f32::consts::PI;
const GZ_MAX_RING: usize = 128;

// Parts as plain integers: the handle tables below index and step through them.
const PART_NONE: i32 = 0;
const PART_TRANSLATE_X: i32 = 1;
const PART_TRANSLATE_Z: i32 = 3;
const PART_TRANSLATE_YZ: i32 = 4;
const PART_TRANSLATE_XY: i32 = 6;
const PART_TRANSLATE_SCREEN: i32 = 7;
const PART_ROTATE_X: i32 = 8;
const PART_ROTATE_Z: i32 = 10;
const PART_ROTATE_SCREEN: i32 = 11;
const PART_ROTATE_FREE: i32 = 12;
const PART_SCALE_X: i32 = 13;
const PART_SCALE_Z: i32 = 15;
const PART_SCALE_UNIFORM: i32 = 16;
const PART_BOUNDS_CORNER: i32 = 17;
const PART_BOUNDS_EDGE: i32 = 18;

const OP_TRANSLATE_X: u32 = 1 << 0;
const OP_TRANSLATE_Y: u32 = 1 << 1;
const OP_TRANSLATE_XY: u32 = 1 << 5;
const OP_TRANSLATE_SCREEN: u32 = 1 << 6;
const OP_TRANSLATE_AXES: u32 = 0b111;
const OP_ROTATE_Z: u32 = 1 << 9;
const OP_ROTATE_SCREEN: u32 = 1 << 10;
const OP_ROTATE_FREE: u32 = 1 << 11;
const OP_ROTATE_AXES: u32 = (1 << 7) | (1 << 8) | (1 << 9);
const OP_SCALE_X: u32 = 1 << 12;
const OP_SCALE_Y: u32 = 1 << 13;
const OP_SCALE_UNIFORM: u32 = 1 << 15;
const OP_BOUNDS: u32 = 1 << 16;

const FLAG_NO_AXIS_FLIP: u32 = 1 << 0;
const FLAG_NO_READOUT: u32 = 1 << 1;
const FLAG_SNAP_RELATIVE: u32 = 1 << 2;
const FLAG_NO_SNAP_TOGGLE: u32 = 1 << 3;
const FLAG_HIDE_BACK: u32 = 1 << 4;
const FLAG_BACKGROUND: u32 = 1 << 5;

const CUBE_AXES: u32 = 1 << 0;
const CUBE_Z_UP: u32 = 1 << 1;
const CUBE_NO_DRAG: u32 = 1 << 2;

fn gz_clamp(v: f32, a: f32, b: f32) -> f32 { if v < a { a } else if v > b { b } else { v } }
fn gz_saturate(v: f32) -> f32 { gz_clamp(v, 0.0, 1.0) }
fn gz_smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = gz_saturate((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}
fn gz_sign(v: f32) -> f32 { if v < 0.0 { -1.0 } else { 1.0 } }
fn gz_wrap_pi(mut a: f32) -> f32 {
    while a > GZ_PI { a -= 2.0 * GZ_PI; }
    while a < -GZ_PI { a += 2.0 * GZ_PI; }
    a
}
fn gz_round_to(v: f32, step: f32) -> f32 { if step > 0.0 { (v / step + 0.5).floor() * step } else { v } }
fn gz_len2(v: Vec2) -> f32 { (v.x * v.x + v.y * v.y).sqrt() }
fn gz_dot2(a: Vec2, b: Vec2) -> f32 { a.x * b.x + a.y * b.y }

fn gz_alpha(c: Color, a: f32) -> Color {
    let ca = c.a() as f32 * gz_saturate(a);
    Color::rgba(c.r(), c.g(), c.b(), (ca + 0.5) as u8)
}

fn gz_dist_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let l2 = gz_dot2(ab, ab);
    let t = if l2 > 1e-9 { gz_saturate(gz_dot2(p - a, ab) / l2) } else { 0.0 };
    gz_len2(p - (a + ab * t))
}

/// Inside a convex polygon of either winding.
fn gz_in_convex(p: Vec2, q: &[Vec2]) -> bool {
    let n = q.len();
    let mut side = 0.0f32;
    for i in 0..n {
        let (a, b) = (q[i], q[(i + 1) % n]);
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c == 0.0 { continue; }
        if side == 0.0 {
            side = c;
        } else if (c > 0.0) != (side > 0.0) {
            return false;
        }
    }
    true
}

// ── 3-vectors and 4x4 matrices ───────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl V3 {
    const fn new(x: f32, y: f32, z: f32) -> V3 { V3 { x, y, z } }
    fn get(&self, i: usize) -> f32 { if i == 0 { self.x } else if i == 1 { self.y } else { self.z } }
    fn set(&mut self, i: usize, v: f32) {
        if i == 0 {
            self.x = v;
        } else if i == 1 {
            self.y = v;
        } else {
            self.z = v;
        }
    }
}

impl std::ops::Add for V3 {
    type Output = V3;
    fn add(self, b: V3) -> V3 { V3::new(self.x + b.x, self.y + b.y, self.z + b.z) }
}
impl std::ops::Sub for V3 {
    type Output = V3;
    fn sub(self, b: V3) -> V3 { V3::new(self.x - b.x, self.y - b.y, self.z - b.z) }
}
impl std::ops::Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 { V3::new(-self.x, -self.y, -self.z) }
}
impl std::ops::Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, s: f32) -> V3 { V3::new(self.x * s, self.y * s, self.z * s) }
}

fn gz_dot(a: V3, b: V3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
fn gz_cross(a: V3, b: V3) -> V3 { V3::new(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
fn gz_len(a: V3) -> f32 { gz_dot(a, a).sqrt() }
fn gz_norm_or(a: V3, fallback: V3) -> V3 {
    let l = gz_len(a);
    if l > 1e-12 { a * (1.0 / l) } else { fallback }
}
fn gz_norm(a: V3) -> V3 { gz_norm_or(a, V3::new(1.0, 0.0, 0.0)) }
fn gz_basis(i: usize) -> V3 { V3::new(if i == 0 { 1.0 } else { 0.0 }, if i == 1 { 1.0 } else { 0.0 }, if i == 2 { 1.0 } else { 0.0 }) }
/// `v` turned by `angle` radians about the unit axis `k` (Rodrigues).
fn gz_rotate(v: V3, k: V3, angle: f32) -> V3 {
    let (c, s) = (angle.cos(), angle.sin());
    v * c + gz_cross(k, v) * s + k * (gz_dot(k, v) * (1.0 - c))
}

fn gz_row(m: &[f32; 16], r: usize) -> V3 { V3::new(m[r * 4], m[r * 4 + 1], m[r * 4 + 2]) }
fn gz_set_row(m: &mut [f32; 16], r: usize, v: V3) {
    m[r * 4] = v.x;
    m[r * 4 + 1] = v.y;
    m[r * 4 + 2] = v.z;
}
const IDENTITY16: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
/// Bitwise equality (`memcmp`).
fn gz_same16(a: &[f32; 16], b: &[f32; 16]) -> bool { a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()) }

fn gz_mul16(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut r = [0.0f32; 16];
    for i in 0..4 {
        for j in 0..4 {
            r[i * 4 + j] = a[i * 4] * b[j] + a[i * 4 + 1] * b[4 + j] + a[i * 4 + 2] * b[8 + j] + a[i * 4 + 3] * b[12 + j];
        }
    }
    r
}

/// General inverse, in double: projections with a far plane thousands of
/// units out lose the digits a float cofactor expansion needs.
fn gz_invert16(s: &[f32; 16]) -> Option<[f32; 16]> {
    let mut m = [0.0f64; 16];
    for i in 0..16 { m[i] = s[i] as f64; }
    let mut inv = [0.0f64; 16];
    inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15] + m[9] * m[7] * m[14] + m[13] * m[6] * m[11] - m[13] * m[7] * m[10];
    inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15] - m[8] * m[7] * m[14] - m[12] * m[6] * m[11] + m[12] * m[7] * m[10];
    inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15] + m[8] * m[7] * m[13] + m[12] * m[5] * m[11] - m[12] * m[7] * m[9];
    inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14] - m[8] * m[6] * m[13] - m[12] * m[5] * m[10] + m[12] * m[6] * m[9];
    inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15] - m[9] * m[3] * m[14] - m[13] * m[2] * m[11] + m[13] * m[3] * m[10];
    inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15] + m[8] * m[3] * m[14] + m[12] * m[2] * m[11] - m[12] * m[3] * m[10];
    inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15] - m[8] * m[3] * m[13] - m[12] * m[1] * m[11] + m[12] * m[3] * m[9];
    inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14] + m[8] * m[2] * m[13] + m[12] * m[1] * m[10] - m[12] * m[2] * m[9];
    inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15] + m[5] * m[3] * m[14] + m[13] * m[2] * m[7] - m[13] * m[3] * m[6];
    inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15] - m[4] * m[3] * m[14] - m[12] * m[2] * m[7] + m[12] * m[3] * m[6];
    inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15] + m[4] * m[3] * m[13] + m[12] * m[1] * m[7] - m[12] * m[3] * m[5];
    inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14] - m[4] * m[2] * m[13] - m[12] * m[1] * m[6] + m[12] * m[2] * m[5];
    inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11] - m[5] * m[3] * m[10] - m[9] * m[2] * m[7] + m[9] * m[3] * m[6];
    inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11] + m[4] * m[3] * m[10] + m[8] * m[2] * m[7] - m[8] * m[3] * m[6];
    inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11] - m[4] * m[3] * m[9] - m[8] * m[1] * m[7] + m[8] * m[3] * m[5];
    inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10] + m[4] * m[2] * m[9] + m[8] * m[1] * m[6] - m[8] * m[2] * m[5];
    let det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
    if det == 0.0 || det.is_nan() { return None; }
    let k = 1.0 / det;
    let mut out = [0.0f32; 16];
    for i in 0..16 { out[i] = (inv[i] * k) as f32; }
    Some(out)
}

/// p (w = 1) through m: x, y, z, w.
fn gz_transform4(m: &[f32; 16], p: V3) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for j in 0..4 { out[j] = p.x * m[j] + p.y * m[4 + j] + p.z * m[8 + j] + m[12 + j]; }
    out
}
fn gz_transform_point(m: &[f32; 16], p: V3) -> V3 {
    let o = gz_transform4(m, p);
    let w = if o[3].abs() > 1e-12 { o[3] } else { 1.0 };
    V3::new(o[0] / w, o[1] / w, o[2] / w)
}

/// The view-space z sign of "in front of the camera": -1 for OpenGL-style
/// views, +1 for Direct3D-style ones.
fn gz_is_perspective(p: &[f32; 16]) -> bool { p[11].abs() > 1e-6 && p[15].abs() < 1e-6 }
fn gz_forward_sign(p: &[f32; 16]) -> f32 { if gz_is_perspective(p) { gz_sign(p[11]) } else { gz_sign(p[10]) } }

// ── The camera, as seen through the matrices ─────────────────────────────────

#[derive(Clone, Copy)]
struct GzCamera {
    vm: [f32; 16],
    pm: [f32; 16],
    vpm: [f32; 16],
    ivpm: [f32; 16],
    valid: bool,
    persp: bool,
    eye: V3,
    right: V3,
    up: V3,
    fwd: V3,
    screen_right: V3,
    screen_up: V3,
    min: Vec2,
    max: Vec2,
}

impl Default for GzCamera {
    fn default() -> Self {
        GzCamera { vm: [0.0; 16], pm: [0.0; 16], vpm: [0.0; 16], ivpm: [0.0; 16], valid: false, persp: true, eye: V3::default(), right: V3::default(),
                   up: V3::default(), fwd: V3::default(), screen_right: V3::default(), screen_up: V3::default(), min: Vec2::ZERO, max: Vec2::ZERO }
    }
}

impl GzCamera {
    fn setup(&mut self, view: &[f32; 16], proj: &[f32; 16], vmin: Vec2, vmax: Vec2) {
        self.vm = *view;
        self.pm = *proj;
        self.vpm = gz_mul16(&self.vm, &self.pm);
        self.min = vmin;
        self.max = vmax;
        let inv = gz_invert16(&self.vpm);
        if let Some(i) = inv { self.ivpm = i; }
        self.valid = inv.is_some() && vmax.x > vmin.x && vmax.y > vmin.y;
        self.persp = gz_is_perspective(&self.pm);
        let vm = &self.vm;
        self.right = gz_norm_or(V3::new(vm[0], vm[4], vm[8]), V3::new(1.0, 0.0, 0.0));
        self.up = gz_norm_or(V3::new(vm[1], vm[5], vm[9]), V3::new(0.0, 1.0, 0.0));
        self.fwd = gz_norm_or(V3::new(vm[2], vm[6], vm[10]), V3::new(0.0, 0.0, 1.0)) * gz_forward_sign(&self.pm);
        self.screen_right = self.right * gz_sign(self.pm[0]);
        self.screen_up = self.up * gz_sign(self.pm[5]);
        if let Some(iv) = gz_invert16(&self.vm) {
            self.eye = V3::new(iv[12], iv[13], iv[14]);
        }
    }

    /// Projects `p`; `s` (and `ndc_z`) are left untouched when it is behind the camera.
    fn project(&self, p: V3, s: &mut Vec2, ndc_z: Option<&mut f32>) -> bool {
        let c = gz_transform4(&self.vpm, p);
        if c[3].is_nan() || c[3] <= 1e-7 { return false; }
        let ix = c[0] / c[3];
        let iy = c[1] / c[3];
        s.x = self.min.x + (ix * 0.5 + 0.5) * (self.max.x - self.min.x);
        s.y = self.min.y + (0.5 - iy * 0.5) * (self.max.y - self.min.y);
        if let Some(z) = ndc_z { *z = c[2] / c[3]; }
        true
    }

    fn unproject(&self, s: Vec2, ndc_z: f32) -> V3 {
        let ix = (s.x - self.min.x) / (self.max.x - self.min.x) * 2.0 - 1.0;
        let iy = 1.0 - (s.y - self.min.y) / (self.max.y - self.min.y) * 2.0;
        gz_transform_point(&self.ivpm, V3::new(ix, iy, ndc_z))
    }

    fn ray(&self, s: Vec2, ndc_z: f32) -> (V3, V3) {
        let p = self.unproject(s, ndc_z);
        if self.persp { (self.eye, gz_norm_or(p - self.eye, self.fwd)) } else { (p, self.fwd) }
    }

    /// Unit direction from `p` toward the viewer.
    fn to_camera(self, p: V3) -> V3 { if self.persp { gz_norm_or(self.eye - p, -self.fwd) } else { -self.fwd } }

    /// Where the pointer's ray meets the plane through `p0` with normal `n`.
    fn hit_plane(&self, mouse: Vec2, ndc_z: f32, p0: V3, n: V3) -> Option<V3> {
        let (o, d) = self.ray(mouse, ndc_z);
        let den = gz_dot(d, n);
        if den.abs() < 1e-6 { return None; }
        let t = gz_dot(p0 - o, n) / den;
        if self.persp && t < 0.0 { return None; }
        Some(o + d * t)
    }
}

// ── Style, per-gizmo memory, the drag ────────────────────────────────────────

fn gz_key(id: Id, salt: u32) -> Id { Id(id.0 ^ 0x9E37_79B1u64.wrapping_mul(salt as u64 + 1)) }

/// The one drag in progress, across every gizmo.
#[derive(Clone)]
struct GzDrag {
    id: Id,
    part: i32,
    /// Last frame the dragging gizmo was drawn.
    frame: i64,
    /// Background mode: held by polling the mouse.
    raw: bool,
    /// Axis, or bounds handle.
    index: i32,
    start: [f32; 16],
    end: [f32; 16],
    pivot: V3,
    axis: V3,
    normal: V3,
    hit0: V3,
    /// The gizmo's axes at the start.
    axes: [V3; 3],
    /// The matrix rows' lengths at the start.
    row_len: [f32; 3],
    mouse0: Vec2,
    size_px: f32,
    size_world: f32,
    /// The start ray met the drag plane.
    plane_ok: bool,
    angle: f32,
    prev_angle: f32,
    shown: f32,
    angle_sign: f32,
    tangent_screen: Vec2,
    ball: V3,
    /// Trackball: where the turn so far takes each world axis.
    acc: [V3; 3],
    ba: usize,
    bb: usize,
    bc: usize,
    side_a: f32,
    side_b: f32,
    handle_l: V3,
    hit0_l: V3,
    inv0: [f32; 16],
    snap_key: [f32; 3],
    snap_key_set: bool,
    pulse_time: f64,
    pulse_on_pivot: bool,
    pulse_at: Vec2,
    readout: String,
}

impl Default for GzDrag {
    fn default() -> Self {
        GzDrag {
            id: Id::NONE,
            part: PART_NONE,
            frame: -1,
            raw: false,
            index: 0,
            start: [0.0; 16],
            end: [0.0; 16],
            pivot: V3::default(),
            axis: V3::default(),
            normal: V3::default(),
            hit0: V3::default(),
            axes: [V3::default(); 3],
            row_len: [0.0; 3],
            mouse0: Vec2::ZERO,
            size_px: 1.0,
            size_world: 1.0,
            plane_ok: true,
            angle: 0.0,
            prev_angle: 0.0,
            shown: 0.0,
            angle_sign: 1.0,
            tangent_screen: Vec2::ZERO,
            ball: V3::default(),
            acc: [V3::default(); 3],
            ba: 0,
            bb: 1,
            bc: 2,
            side_a: 0.0,
            side_b: 0.0,
            handle_l: V3::default(),
            hit0_l: V3::default(),
            inv0: [0.0; 16],
            snap_key: [0.0; 3],
            snap_key_set: false,
            pulse_time: -1.0,
            pulse_on_pivot: true,
            pulse_at: Vec2::ZERO,
            readout: String::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct GzLastCall {
    /// The gizmo of the last call (recorded, as in C++, for debugging).
    #[allow(dead_code)]
    id: Id,
    part: i32,
    started: bool,
    ended: bool,
    cancelled: bool,
    delta: [f32; 16],
}

impl Default for GzLastCall {
    fn default() -> Self { GzLastCall { id: Id::NONE, part: PART_NONE, started: false, ended: false, cancelled: false, delta: IDENTITY16 } }
}

#[derive(Clone, Copy, Debug)]
struct GzQuat {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

impl Default for GzQuat {
    fn default() -> Self { GzQuat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 } }
}

#[derive(Clone, Copy)]
struct GzCubeState {
    id: Id,
    frame: i64,
    swinging: bool,
    q0: GzQuat,
    q1: GzQuat,
    t0: f64,
    duration: f32,
    pivot: V3,
    dist: f32,
    pressed: bool,
    orbiting: bool,
    press_hit: bool,
    press_dir: V3,
}

impl Default for GzCubeState {
    fn default() -> Self {
        GzCubeState { id: Id::NONE, frame: -1, swinging: false, q0: GzQuat::default(), q1: GzQuat::default(), t0: 0.0, duration: 0.0,
                      pivot: V3::default(), dist: 1.0, pressed: false, orbiting: false, press_hit: false, press_dir: V3::default() }
    }
}

/// Per-context gizmo state (`gz_State`).
#[derive(Clone)]
pub(crate) struct GzState {
    style: GizmoStyle,
    /// Axis flips, keyed by gizmo id.
    flips: HashMap<u64, i32>,
    /// The one drag in progress, across every gizmo.
    drag: GzDrag,
    last: GzLastCall,
    before: [f32; 16],
    after: [f32; 16],
    over_frame: i64,
    over_now: bool,
    over_before: bool,
    cubes: [GzCubeState; 8],
}

impl Default for GzState {
    fn default() -> Self {
        GzState {
            style: GizmoStyle::default(),
            flips: HashMap::new(),
            drag: GzDrag::default(),
            last: GzLastCall::default(),
            before: IDENTITY16,
            after: IDENTITY16,
            over_frame: -1,
            over_now: false,
            over_before: false,
            cubes: [GzCubeState::default(); 8],
        }
    }
}

fn gz_part_on(ops: u32, part: i32) -> bool {
    if (PART_TRANSLATE_X..=PART_SCALE_UNIFORM).contains(&part) { return (ops & (1 << (part - 1))) != 0; }
    if part == PART_BOUNDS_CORNER || part == PART_BOUNDS_EDGE { return (ops & OP_BOUNDS) != 0; }
    false
}

fn gz_is_translate(p: i32) -> bool { (PART_TRANSLATE_X..=PART_TRANSLATE_SCREEN).contains(&p) }

fn gz_axis_name(i: usize) -> &'static str { if i == 0 { "X" } else if i == 1 { "Y" } else { "Z" } }

// ── Where every handle is this frame ─────────────────────────────────────────

#[derive(Clone)]
struct GzLayout {
    ok: bool,
    pivot: V3,
    to_cam: V3,
    c: Vec2,
    ndc_z: f32,
    s: f32,
    sw: f32,
    dot: f32,
    space: [V3; 3],
    local: [V3; 3],
    t_sign: [f32; 3],
    s_sign: [f32; 3],
    axis_vis: [f32; 3],
    scale_vis: [f32; 3],
    plane_vis: [f32; 3],
    arrow_len: f32,
    box_at: f32,
    t_base: [Vec2; 3],
    t_tip: [Vec2; 3],
    t_quad: [[Vec2; 4]; 3],
    s_base: [Vec2; 3],
    s_end: [Vec2; 3],
    ring_u: [V3; 3],
    ring_v: [V3; 3],
    ring: [[Vec2; GZ_MAX_RING + 1]; 3],
    ring_front: [[bool; GZ_MAX_RING + 1]; 3],
    ring_ok: [[bool; GZ_MAX_RING + 1]; 3],
    ring_n: usize,
    view_r: f32,
    ball_r: f32,
    uniform_r: f32,
    has_bounds: bool,
    ba: usize,
    bb: usize,
    bc: usize,
    box_corner: [Vec2; 8],
    box_ok: bool,
    b_handle: [Vec2; 8],
    b_handle_l: [V3; 8],
    b_side_a: [f32; 8],
    b_side_b: [f32; 8],
    mid: [Vec2; 4],
}

impl Default for GzLayout {
    fn default() -> Self {
        GzLayout {
            ok: false,
            pivot: V3::default(),
            to_cam: V3::default(),
            c: Vec2::ZERO,
            ndc_z: 0.0,
            s: 1.0,
            sw: 1.0,
            dot: 6.0,
            space: [V3::default(); 3],
            local: [V3::default(); 3],
            t_sign: [0.0; 3],
            s_sign: [0.0; 3],
            axis_vis: [0.0; 3],
            scale_vis: [0.0; 3],
            plane_vis: [0.0; 3],
            arrow_len: 1.0,
            box_at: 1.0,
            t_base: [Vec2::ZERO; 3],
            t_tip: [Vec2::ZERO; 3],
            t_quad: [[Vec2::ZERO; 4]; 3],
            s_base: [Vec2::ZERO; 3],
            s_end: [Vec2::ZERO; 3],
            ring_u: [V3::default(); 3],
            ring_v: [V3::default(); 3],
            ring: [[Vec2::ZERO; GZ_MAX_RING + 1]; 3],
            ring_front: [[false; GZ_MAX_RING + 1]; 3],
            ring_ok: [[false; GZ_MAX_RING + 1]; 3],
            ring_n: 64,
            view_r: 1.0,
            ball_r: 1.0,
            uniform_r: 1.0,
            has_bounds: false,
            ba: 0,
            bb: 1,
            bc: 2,
            box_corner: [Vec2::ZERO; 8],
            box_ok: false,
            b_handle: [Vec2::ZERO; 8],
            b_handle_l: [V3::default(); 8],
            b_side_a: [0.0; 8],
            b_side_b: [0.0; 8],
            mid: [Vec2::ZERO; 4],
        }
    }
}

#[derive(Clone, Copy)]
struct GzHit {
    part: i32,
    index: i32,
    tier: i32,
    dist: f32,
    /// On a ring: the point grabbed.
    world: V3,
}

impl Default for GzHit {
    fn default() -> Self { GzHit { part: PART_NONE, index: 0, tier: 99, dist: GZ_F32_MAX, world: V3::default() } }
}

fn gz_consider(h: &mut GzHit, tier: i32, part: i32, index: i32, d: f32, limit: f32) -> bool {
    if d > limit || !(tier < h.tier || (tier == h.tier && d < h.dist)) { return false; }
    h.part = part;
    h.index = index;
    h.tier = tier;
    h.dist = d;
    true
}

#[allow(clippy::too_many_arguments)]
fn gz_build_layout(g: &mut GzState, l: &mut GzLayout, cam: &GzCamera, m: &[f32; 16], ops: u32, opt: &GizmoOptions, id: Id, is2d: bool,
                   touch: bool, frozen: bool, appear: f32, font_size: f32) {
    let st = g.style;
    l.ok = false;
    l.pivot = gz_row(m, 3);
    {
        let (mut c, mut z) = (l.c, l.ndc_z);
        if !cam.project(l.pivot, &mut c, Some(&mut z)) {
            l.c = c;
            l.ndc_z = z;
            return;
        }
        l.c = c;
        l.ndc_z = z;
    }
    l.ok = true;
    l.to_cam = cam.to_camera(l.pivot);

    let mut s = if opt.size > 0.0 { opt.size } else if st.size > 0.0 { st.size } else { font_size * 6.0 };
    if touch { s *= st.touch_scale; }
    l.s = s * (0.82 + 0.18 * appear);
    let mut r = Vec2::ZERO;
    let mut px = 0.0f32;
    if cam.project(l.pivot + cam.right, &mut r, None) { px = gz_len2(r - l.c); }
    l.sw = if px > 1e-9 { l.s / px } else { l.s };
    l.dot = st.dot_radius * if touch { st.touch_scale } else { 1.0 };

    for i in 0..3 {
        l.local[i] = gz_norm_or(gz_row(m, i), gz_basis(i));
        l.space[i] = if opt.space == GizmoSpace::Local { l.local[i] } else { gz_basis(i) };
    }

    // Arrows that point away from the camera swap to the other side (with
    // some hysteresis, and never mid-drag).
    let can_flip = (opt.flags.0 & FLAG_NO_AXIS_FLIP) == 0 && !is2d;
    for i in 0..3 {
        for set in 0..2 {
            let a = if set == 0 { l.space[i] } else { l.local[i] };
            let k = gz_key(id, 10 + (set * 3 + i) as u32);
            let flip = g.flips.entry(k.0).or_insert(0);
            let mut f = if can_flip { *flip } else { 0 };
            if can_flip && !frozen {
                let d = gz_dot(a, l.to_cam);
                if f == 0 && d < -0.1 {
                    f = 1;
                } else if f != 0 && d > 0.1 {
                    f = 0;
                }
            }
            *flip = f;
            let v = if f != 0 { -1.0 } else { 1.0 };
            if set == 0 { l.t_sign[i] = v; } else { l.s_sign[i] = v; }
        }
    }

    // An axis seen end-on shrinks to nothing on screen: fade it out. A plane
    // seen edge-on does the same.
    for i in 0..3 {
        let mut e = Vec2::ZERO;
        l.axis_vis[i] = if cam.project(l.pivot + l.space[i] * l.sw, &mut e, None) { gz_smoothstep(0.1, 0.28, gz_len2(e - l.c) / l.s) } else { 0.0 };
        l.scale_vis[i] = if cam.project(l.pivot + l.local[i] * l.sw, &mut e, None) { gz_smoothstep(0.1, 0.28, gz_len2(e - l.c) / l.s) } else { 0.0 };
        l.plane_vis[i] = gz_smoothstep(0.12, 0.3, gz_dot(l.space[i], l.to_cam).abs());
    }

    let has_t = (ops & OP_TRANSLATE_AXES) != 0;
    let has_r = (ops & (OP_ROTATE_AXES | OP_ROTATE_FREE)) != 0;
    l.arrow_len = if has_r { 1.32 } else { 1.0 };
    l.box_at = if has_t { 0.62 } else { 1.0 };
    let inner = 0.16f32;
    for i in 0..3 {
        let a = l.space[i] * (l.t_sign[i] * l.sw);
        let b = l.local[i] * (l.s_sign[i] * l.sw);
        if !cam.project(l.pivot + a * inner, &mut l.t_base[i], None) || !cam.project(l.pivot + a * l.arrow_len, &mut l.t_tip[i], None) {
            l.axis_vis[i] = 0.0;
        }
        if !cam.project(l.pivot + b * inner, &mut l.s_base[i], None) || !cam.project(l.pivot + b * l.box_at, &mut l.s_end[i], None) {
            l.scale_vis[i] = 0.0;
        }
    }
    for k in 0..3 {
        let (a1, a2) = ((k + 1) % 3, (k + 2) % 3);
        let u = l.space[a1] * (l.t_sign[a1] * l.sw);
        let v = l.space[a2] * (l.t_sign[a2] * l.sw);
        let (o1, o2) = (0.26f32, 0.5f32);
        let q = [l.pivot + u * o1 + v * o1, l.pivot + u * o2 + v * o1, l.pivot + u * o2 + v * o2, l.pivot + u * o1 + v * o2];
        for (j, &qj) in q.iter().enumerate() {
            if !cam.project(qj, &mut l.t_quad[k][j], None) { l.plane_vis[k] = 0.0; }
        }
    }

    l.ring_n = gz_clamp(st.ring_segments as f32, 16.0, GZ_MAX_RING as f32) as usize;
    for i in 0..3 {
        let a = l.space[i];
        let u = gz_norm(gz_cross(a, if a.x.abs() < 0.9 { V3::new(1.0, 0.0, 0.0) } else { V3::new(0.0, 1.0, 0.0) }));
        let v = gz_cross(a, u);
        l.ring_u[i] = u;
        l.ring_v[i] = v;
        for j in 0..=l.ring_n {
            let t = 2.0 * GZ_PI * j as f32 / l.ring_n as f32;
            let d = u * t.cos() + v * t.sin();
            l.ring_ok[i][j] = cam.project(l.pivot + d * l.sw, &mut l.ring[i][j], None);
            l.ring_front[i][j] = l.ring_ok[i][j] && gz_dot(d, l.to_cam) >= -0.02;
        }
    }
    l.view_r = l.s * if has_t && has_r { 1.5 } else { 1.18 };
    l.ball_r = l.s;
    l.uniform_r = l.dot * 2.3;

    // Bounds: handles on the box's middle slice across the face that looks most at the camera.
    l.has_bounds = (ops & OP_BOUNDS) != 0;
    if l.has_bounds {
        let bmin = V3::new(opt.bounds[0], opt.bounds[1], opt.bounds[2]);
        let bmax = V3::new(opt.bounds[3], opt.bounds[4], opt.bounds[5]);
        let ctr = (bmin + bmax) * 0.5;
        let mut c = 0usize;
        let mut best = -1.0f32;
        for k in 0..3 {
            let f = gz_dot(l.local[k], l.to_cam).abs();
            if f > best {
                best = f;
                c = k;
            }
        }
        l.bc = c;
        l.ba = (c + 1) % 3;
        l.bb = (c + 2) % 3;
        if l.ba > l.bb { std::mem::swap(&mut l.ba, &mut l.bb); }
        l.box_ok = true;
        for j in 0..8 {
            let q = V3::new(if j & 1 != 0 { bmax.x } else { bmin.x }, if j & 2 != 0 { bmax.y } else { bmin.y }, if j & 4 != 0 { bmax.z } else { bmin.z });
            l.box_ok &= cam.project(gz_transform_point(m, q), &mut l.box_corner[j], None);
        }
        const SIDES: [[f32; 2]; 8] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];
        for (j, side) in SIDES.iter().enumerate() {
            let mut q = ctr;
            let (sa, sb) = (side[0], side[1]);
            q.set(l.ba, if sa < 0.0 { bmin.get(l.ba) } else if sa > 0.0 { bmax.get(l.ba) } else { ctr.get(l.ba) });
            q.set(l.bb, if sb < 0.0 { bmin.get(l.bb) } else if sb > 0.0 { bmax.get(l.bb) } else { ctr.get(l.bb) });
            l.b_handle_l[j] = q;
            l.b_side_a[j] = sa;
            l.b_side_b[j] = sb;
            if !cam.project(gz_transform_point(m, q), &mut l.b_handle[j], None) { l.has_bounds = false; }
        }
        for j in 0..4 { l.mid[j] = l.b_handle[j]; }
    }
}

fn gz_hit_test(st: &GizmoStyle, l: &GzLayout, ops: u32, mouse: Vec2, hit: f32) -> GzHit {
    let mut h = GzHit::default();
    let dc = gz_len2(mouse - l.c);

    if l.has_bounds {
        for j in 0..8 {
            gz_consider(&mut h, 0, if j < 4 { PART_BOUNDS_CORNER } else { PART_BOUNDS_EDGE }, j as i32, gz_len2(mouse - l.b_handle[j]), st.box_size * 0.8 + hit * 0.6);
        }
    }

    let screen_t = (ops & OP_TRANSLATE_SCREEN) != 0;
    if screen_t { gz_consider(&mut h, 1, PART_TRANSLATE_SCREEN, 0, dc, l.dot + hit * 0.5); }
    if ops & OP_SCALE_UNIFORM != 0 {
        if screen_t {
            gz_consider(&mut h, 2, PART_SCALE_UNIFORM, 0, (dc - l.uniform_r).abs(), hit * 0.8);
        } else {
            gz_consider(&mut h, 1, PART_SCALE_UNIFORM, 0, dc, l.dot * 1.3 + hit * 0.5);
        }
    }

    for i in 0..3 {
        let ii = i as i32;
        if gz_part_on(ops, PART_SCALE_X + ii) && l.scale_vis[i] > 0.25 {
            gz_consider(&mut h, 3, PART_SCALE_X + ii, ii, gz_len2(mouse - l.s_end[i]), st.box_size * 0.75 + hit * 0.5);
            gz_consider(&mut h, 5, PART_SCALE_X + ii, ii, gz_dist_to_segment(mouse, l.s_base[i], l.s_end[i]), hit);
        }
        if gz_part_on(ops, PART_TRANSLATE_X + ii) && l.axis_vis[i] > 0.25 {
            let dir = (l.t_tip[i] - l.t_base[i]) * (1.0 / (gz_len2(l.t_tip[i] - l.t_base[i]) + 1e-6));
            gz_consider(&mut h, 3, PART_TRANSLATE_X + ii, ii, gz_len2(mouse - (l.t_tip[i] - dir * (st.arrow_size * 0.5))), st.arrow_size * 0.6 + hit * 0.5);
            gz_consider(&mut h, 5, PART_TRANSLATE_X + ii, ii, gz_dist_to_segment(mouse, l.t_base[i], l.t_tip[i]), hit);
        }
        if gz_part_on(ops, PART_TRANSLATE_YZ + ii) && l.plane_vis[i] > 0.25 {
            if gz_in_convex(mouse, &l.t_quad[i]) {
                gz_consider(&mut h, 4, PART_TRANSLATE_YZ + ii, ii, 0.0, 0.0);
            } else {
                let mut d = GZ_F32_MAX;
                for j in 0..4 { d = d.min(gz_dist_to_segment(mouse, l.t_quad[i][j], l.t_quad[i][(j + 1) % 4])); }
                gz_consider(&mut h, 4, PART_TRANSLATE_YZ + ii, ii, d, hit * 0.4);
            }
        }
        if gz_part_on(ops, PART_ROTATE_X + ii) {
            let mut best = GZ_F32_MAX;
            let mut at = 0usize;
            for j in 0..l.ring_n {
                if !(l.ring_front[i][j] || l.ring_front[i][j + 1]) || !l.ring_ok[i][j] || !l.ring_ok[i][j + 1] { continue; }
                let d = gz_dist_to_segment(mouse, l.ring[i][j], l.ring[i][j + 1]);
                if d < best {
                    best = d;
                    at = j;
                }
            }
            if gz_consider(&mut h, 6, PART_ROTATE_X + ii, ii, best, hit) {
                let t = 2.0 * GZ_PI * (at as f32 + 0.5) / l.ring_n as f32;
                h.world = l.pivot + (l.ring_u[i] * t.cos() + l.ring_v[i] * t.sin()) * l.sw;
            }
        }
    }
    if ops & OP_ROTATE_SCREEN != 0 { gz_consider(&mut h, 7, PART_ROTATE_SCREEN, 0, (dc - l.view_r).abs(), hit); }
    if ops & OP_ROTATE_FREE != 0 { gz_consider(&mut h, 8, PART_ROTATE_FREE, 0, dc, l.ball_r); }
    h
}

// ── The drag ─────────────────────────────────────────────────────────────────

fn gz_axis_plane_normal(a: V3, to_cam: V3, cam: &GzCamera) -> V3 {
    let mut n = to_cam - a * gz_dot(to_cam, a);
    if gz_len(n) < 1e-4 { n = gz_cross(a, cam.up); }
    gz_norm_or(n, gz_cross(a, V3::new(0.0, 0.0, 1.0)))
}

fn gz_ball_point(cam: &GzCamera, l: &GzLayout, mouse: Vec2) -> V3 {
    let r = if l.ball_r > 1.0 { l.ball_r } else { 1.0 };
    let dx = (mouse.x - l.c.x) / r;
    let dy = (mouse.y - l.c.y) / r;
    let r2 = dx * dx + dy * dy;
    let z = if r2 <= 0.5 { (1.0 - r2).sqrt() } else { 0.5 / r2.sqrt() };
    gz_norm(cam.screen_right * dx + cam.screen_up * (-dy) + l.to_cam * z)
}

fn gz_orthonormalize(e: &mut [V3; 3]) {
    e[0] = gz_norm(e[0]);
    e[1] = gz_norm(e[1] - e[0] * gz_dot(e[0], e[1]));
    e[2] = gz_cross(e[0], e[1]) * gz_sign(gz_dot(gz_cross(e[0], e[1]), e[2]));
}

#[allow(clippy::too_many_arguments)]
fn gz_begin_drag(g: &mut GzState, id: Id, h: &GzHit, l: &GzLayout, cam: &GzCamera, m: &[f32; 16], raw: bool, frame: i64, mouse: Vec2) {
    g.drag = GzDrag::default();
    let d = &mut g.drag;
    d.id = id;
    d.part = h.part;
    d.index = h.index;
    d.frame = frame;
    d.raw = raw;
    d.start = *m;
    d.end = *m;
    d.pivot = l.pivot;
    d.mouse0 = mouse;
    d.size_px = l.s;
    d.size_world = l.sw;
    d.readout.clear();
    for i in 0..3 {
        d.axes[i] = l.space[i];
        d.row_len[i] = gz_len(gz_row(m, i));
        d.acc[i] = gz_basis(i);
    }
    let to_cam = l.to_cam;
    let p = h.part;
    let hi = h.index as usize;
    let mut plane_at = d.pivot;
    if (PART_TRANSLATE_X..=PART_TRANSLATE_Z).contains(&p) {
        d.axis = l.space[hi];
        d.normal = gz_axis_plane_normal(d.axis, to_cam, cam);
    } else if (PART_SCALE_X..=PART_SCALE_Z).contains(&p) {
        d.axis = l.local[hi];
        d.normal = gz_axis_plane_normal(d.axis, to_cam, cam);
    } else if (PART_TRANSLATE_YZ..=PART_TRANSLATE_XY).contains(&p) {
        d.normal = l.space[hi];
    } else if p == PART_TRANSLATE_SCREEN {
        d.normal = to_cam;
    } else if (PART_ROTATE_X..=PART_ROTATE_Z).contains(&p) {
        d.axis = l.space[hi];
        d.normal = d.axis;
        // A ring seen nearly edge-on can't be followed through its plane: drag
        // along its tangent on screen instead (a ring's worth of pixels = one radian).
        let grab = h.world;
        let v0 = gz_norm_or(grab - d.pivot, l.ring_u[hi]);
        let tangent = gz_cross(d.axis, v0);
        let (mut a, mut b) = (Vec2::ZERO, Vec2::ZERO);
        if cam.project(grab, &mut a, None) && cam.project(grab + tangent * (l.sw * 0.05), &mut b, None) {
            d.tangent_screen = (b - a) * (1.0 / (gz_len2(b - a) + 1e-6));
        }
        d.plane_ok = gz_dot(d.axis, to_cam).abs() > 0.22;
        d.hit0 = grab;
    } else if p == PART_ROTATE_SCREEN {
        d.axis = -to_cam;
        d.prev_angle = (d.mouse0.y - l.c.y).atan2(d.mouse0.x - l.c.x);
        // Which way a turn about the view axis goes on screen, measured.
        let (mut s0, mut s1) = (Vec2::ZERO, Vec2::ZERO);
        let probe = cam.screen_right * l.sw;
        if cam.project(d.pivot + probe, &mut s0, None) && cam.project(d.pivot + gz_rotate(probe, d.axis, 0.1), &mut s1, None) {
            let a0 = (s0.y - l.c.y).atan2(s0.x - l.c.x);
            let a1 = (s1.y - l.c.y).atan2(s1.x - l.c.x);
            d.angle_sign = if gz_wrap_pi(a1 - a0) >= 0.0 { 1.0 } else { -1.0 };
        }
    } else if p == PART_ROTATE_FREE {
        d.ball = gz_ball_point(cam, l, d.mouse0);
    } else if p == PART_BOUNDS_CORNER || p == PART_BOUNDS_EDGE {
        d.ba = l.ba;
        d.bb = l.bb;
        d.bc = l.bc;
        d.side_a = l.b_side_a[hi];
        d.side_b = l.b_side_b[hi];
        d.handle_l = l.b_handle_l[hi];
        d.normal = l.local[l.bc];
        plane_at = gz_transform_point(m, d.handle_l);
        d.inv0 = gz_invert16(m).unwrap_or(IDENTITY16);
    }

    if p != PART_ROTATE_SCREEN && p != PART_ROTATE_FREE && p != PART_SCALE_UNIFORM && (!(PART_ROTATE_X..=PART_ROTATE_Z).contains(&p) || d.plane_ok) {
        if let Some(hit0) = cam.hit_plane(d.mouse0, l.ndc_z, plane_at, d.normal) {
            d.hit0 = hit0;
        } else if (PART_ROTATE_X..=PART_ROTATE_Z).contains(&p) {
            d.plane_ok = false;
        } else {
            d.hit0 = plane_at;
        }
    }
    if p == PART_BOUNDS_CORNER || p == PART_BOUNDS_EDGE { d.hit0_l = gz_transform_point(&d.inv0, d.hit0); }
}

fn gz_note_snap(d: &mut GzDrag, key: &[f32], snapping: bool, on_pivot: bool, now: f64, mouse: Vec2) {
    if !snapping {
        d.snap_key_set = false;
        return;
    }
    let mut moved = false;
    for (i, k) in key.iter().enumerate() {
        if !d.snap_key_set || (k - d.snap_key[i]).abs() > 1e-5 { moved = true; }
    }
    if moved && d.snap_key_set {
        d.pulse_time = now;
        d.pulse_on_pivot = on_pivot;
        d.pulse_at = mouse;
    }
    for (i, k) in key.iter().enumerate() { d.snap_key[i] = *k; }
    d.snap_key_set = true;
}

/// Moves the pointer's position along the axis `a` onto the snap grid.
fn gz_snap_along(p: V3, a: V3, step: f32) -> V3 {
    let c = gz_dot(p, a);
    p + a * (gz_round_to(c, step) - c)
}

/// Works out the matrix for where the pointer is now, from the one the drag began with.
fn gz_update_drag(d: &mut GzDrag, cam: &GzCamera, l: &GzLayout, opt: &GizmoOptions, snap: bool, mouse: Vec2, now: f64) -> [f32; 16] {
    let relative = (opt.flags.0 & FLAG_SNAP_RELATIVE) != 0;
    let p = d.part;
    let p0 = d.pivot;
    let mut out = d.start;
    let cut = |s: String| cbuf_string(s, 128);
    let idx = d.index as usize;

    if (PART_TRANSLATE_X..=PART_TRANSLATE_SCREEN).contains(&p) {
        let Some(h) = cam.hit_plane(mouse, l.ndc_z, p0, d.normal) else { return d.end };
        let mut pos;
        if p <= PART_TRANSLATE_Z {
            let dist = gz_dot(h - d.hit0, d.axis);
            pos = p0 + d.axis * dist;
            if snap {
                pos = if relative { p0 + d.axis * gz_round_to(dist, opt.snap_translate[idx]) } else { gz_snap_along(pos, d.axis, opt.snap_translate[idx]) };
            }
            d.readout = cut(sprintf("%s  %+.3f", &[Arg::S(gz_axis_name(idx)), Arg::F(gz_dot(pos - p0, d.axis) as f64)]));
        } else {
            pos = p0 + (h - d.hit0);
            let mut axes = [0usize; 3];
            let n;
            if p == PART_TRANSLATE_SCREEN {
                axes = [0, 1, 2];
                n = 3;
            } else {
                let (u, v) = ((idx + 1) % 3, (idx + 2) % 3);
                axes[0] = u.min(v);
                axes[1] = u.max(v);
                n = 2;
            }
            if snap {
                let moved = pos - p0;
                let mut q = if relative { p0 } else { pos };
                for &ak in axes.iter().take(n) {
                    let a = d.axes[ak];
                    let step = opt.snap_translate[ak];
                    q = if relative { q + a * gz_round_to(gz_dot(moved, a), step) } else { gz_snap_along(q, a, step) };
                }
                pos = q;
            }
            let mut ro = String::new();
            for (k, &ak) in axes.iter().take(n).enumerate() {
                if ro.len() >= 128 { break; }
                ro.push_str(&sprintf("%s%s %+.3f", &[Arg::S(if k != 0 { "   " } else { "" }), Arg::S(gz_axis_name(ak)), Arg::F(gz_dot(pos - p0, d.axes[ak]) as f64)]));
            }
            d.readout = cut(ro);
        }
        gz_set_row(&mut out, 3, pos);
        gz_note_snap(d, &[pos.x, pos.y, pos.z], snap, true, now, mouse);
    } else if (PART_ROTATE_X..=PART_ROTATE_SCREEN).contains(&p) {
        if p == PART_ROTATE_SCREEN {
            let a = (mouse.y - l.c.y).atan2(mouse.x - l.c.x);
            d.angle += gz_wrap_pi(a - d.prev_angle);
            d.prev_angle = a;
        } else if d.plane_ok {
            if let Some(h) = cam.hit_plane(mouse, l.ndc_z, p0, d.axis) {
                let v0 = d.hit0 - p0;
                let v = h - p0;
                let a = gz_dot(gz_cross(v0, v), d.axis).atan2(gz_dot(v0, v));
                d.angle += gz_wrap_pi(a - d.prev_angle);
                d.prev_angle = a;
            }
        } else {
            d.angle = gz_dot2(mouse - d.mouse0, d.tangent_screen) / if d.size_px > 1.0 { d.size_px } else { 1.0 };
        }
        let mut turn = if p == PART_ROTATE_SCREEN { d.angle * d.angle_sign } else { d.angle };
        if snap { turn = gz_round_to(turn, opt.snap_rotate * GZ_PI / 180.0); }
        d.shown = turn;
        for i in 0..3 { gz_set_row(&mut out, i, gz_rotate(gz_row(&d.start, i), d.axis, turn)); }
        d.readout = cut(sprintf("%s  %.1f\u{B0}", &[Arg::S(if p == PART_ROTATE_SCREEN { "View" } else { gz_axis_name(idx) }), Arg::F((turn * 180.0 / GZ_PI) as f64)]));
        gz_note_snap(d, &[turn], snap, false, now, mouse);
    } else if p == PART_ROTATE_FREE {
        let b = gz_ball_point(cam, l, mouse);
        let axis = gz_cross(d.ball, b);
        let s = gz_len(axis);
        if s > 1e-7 {
            let angle = s.atan2(gz_dot(d.ball, b));
            for i in 0..3 { d.acc[i] = gz_rotate(d.acc[i], axis * (1.0 / s), angle); }
            gz_orthonormalize(&mut d.acc);
        }
        d.ball = b;
        for i in 0..3 {
            let r = gz_row(&d.start, i);
            gz_set_row(&mut out, i, d.acc[0] * r.x + d.acc[1] * r.y + d.acc[2] * r.z);
        }
        let c = gz_clamp((d.acc[0].x + d.acc[1].y + d.acc[2].z - 1.0) * 0.5, -1.0, 1.0);
        d.readout = cut(sprintf("%.1f\u{B0}", &[Arg::F((c.acos() * 180.0 / GZ_PI) as f64)]));
    } else if (PART_SCALE_X..=PART_SCALE_Z).contains(&p) {
        let den = gz_dot(d.hit0 - p0, d.axis);
        let h = match cam.hit_plane(mouse, l.ndc_z, p0, d.normal) {
            Some(h) if den.abs() >= 1e-9 => h,
            _ => return d.end,
        };
        let len0 = if d.row_len[idx] > 1e-9 { d.row_len[idx] } else { 1.0 };
        let mut s = gz_dot(h - p0, d.axis) / den;
        if snap { s = if relative { gz_round_to(s, opt.snap_scale) } else { gz_round_to(s * len0, opt.snap_scale) / len0 }; }
        let min_s = if 1e-3 / len0 > 1e-4 { 1e-3 / len0 } else { 1e-4 };
        if s < min_s { s = min_s; }
        gz_set_row(&mut out, idx, gz_row(&d.start, idx) * s);
        d.readout = cut(sprintf("%s  \u{D7}%.3f", &[Arg::S(gz_axis_name(idx)), Arg::F(s as f64)]));
        gz_note_snap(d, &[s], snap, false, now, mouse);
    } else if p == PART_SCALE_UNIFORM {
        let moved = (mouse.x - d.mouse0.x) - (mouse.y - d.mouse0.y);
        let mut s = 1.0 + moved / if d.size_px > 1.0 { d.size_px } else { 1.0 };
        if snap { s = gz_round_to(s, opt.snap_scale); }
        if s < 0.01 { s = 0.01; }
        for i in 0..3 { gz_set_row(&mut out, i, gz_row(&d.start, i) * s); }
        d.readout = cut(sprintf("\u{D7}%.3f", &[Arg::F(s as f64)]));
        gz_note_snap(d, &[s], snap, false, now, mouse);
    } else if p == PART_BOUNDS_CORNER || p == PART_BOUNDS_EDGE {
        let Some(h) = cam.hit_plane(mouse, l.ndc_z, d.hit0, d.normal) else { return d.end };
        let local = gz_transform_point(&d.inv0, h);
        let handle = d.handle_l + (local - d.hit0_l);
        let bmin = V3::new(opt.bounds[0], opt.bounds[1], opt.bounds[2]);
        let bmax = V3::new(opt.bounds[3], opt.bounds[4], opt.bounds[5]);
        let mut anchor = (bmin + bmax) * 0.5;
        let mut s = [1.0f32; 3];
        let axes = [d.ba, d.bb];
        let sides = [d.side_a, d.side_b];
        for k in 0..2 {
            let a = axes[k];
            if sides[k] == 0.0 { continue; }
            anchor.set(a, if sides[k] > 0.0 { bmin.get(a) } else { bmax.get(a) });
            let ext0 = d.handle_l.get(a) - anchor.get(a);
            if ext0.abs() < 1e-9 { continue; }
            let mut f = (handle.get(a) - anchor.get(a)) / ext0;
            let world0 = ext0.abs() * if d.row_len[a] > 1e-9 { d.row_len[a] } else { 1.0 };
            if snap {
                let step = if opt.snap_bounds[a] > 0.0 { opt.snap_bounds[a] } else { 0.0 };
                if step > 0.0 {
                    let w = if relative { world0 + gz_round_to(world0 * (f - 1.0), step) } else { gz_round_to(world0 * f, step) };
                    f = (if w < step { step } else { w }) / world0;
                }
            }
            s[a] = if f < 1e-3 { 1e-3 } else { f };
        }
        let mut t = gz_row(&d.start, 3);
        for (i, &si) in s.iter().enumerate() {
            let r = gz_row(&d.start, i);
            gz_set_row(&mut out, i, r * si);
            t = t + r * (anchor.get(i) * (1.0 - si));
        }
        gz_set_row(&mut out, 3, t);
        d.readout = cut(sprintf(
            "%s %.3f  \u{D7}  %s %.3f",
            &[
                Arg::S(gz_axis_name(d.ba)),
                Arg::F(((bmax.get(d.ba) - bmin.get(d.ba)) * d.row_len[d.ba] * s[d.ba]) as f64),
                Arg::S(gz_axis_name(d.bb)),
                Arg::F(((bmax.get(d.bb) - bmin.get(d.bb)) * d.row_len[d.bb] * s[d.bb]) as f64),
            ],
        ));
        let key = [s[d.ba], s[d.bb]];
        gz_note_snap(d, &key, snap, false, now, mouse);
    }
    out
}

// ── Drawing ──────────────────────────────────────────────────────────────────

struct GzPainter {
    dl: DrawTarget,
    id: Id,
    appear: f32,
    /// This gizmo is being dragged.
    dragging: bool,
    hovered: i32,
    hovered_index: i32,
}

impl GzPainter {
    /// How lit a part is: eased toward 1 while hovered, 1 while dragged.
    fn lit(&self, ctx: &mut Context, g: &GzState, part: i32, index: i32) -> f32 {
        if self.dragging && g.drag.part == part && g.drag.index == index { return 1.0; }
        let on = !self.dragging && self.hovered == part && self.hovered_index == index;
        let dur = ctx.anim().scaled_fade_duration(0.09, false);
        ctx.anim().state_float(gz_key(self.id, 100 + part as u32 * 16 + index as u32), if on { 1.0 } else { 0.0 }, 0.0, dur, Easing::CubicOut)
    }
    /// Everything but the dragged part steps back while dragging.
    fn fade(&self, g: &GzState, part: i32, index: i32) -> f32 {
        if !self.dragging { return self.appear; }
        if g.drag.part == part && g.drag.index == index { self.appear } else { self.appear * 0.2 }
    }
    fn tint(&self, g: &GzState, base: Color, lit: f32) -> Color {
        if lit >= 1.0 { g.style.active_color } else { mix_color_rgb(base, g.style.active_color, lit * 0.6) }
    }
    fn weight(&self, g: &GzState, lit: f32) -> f32 { g.style.thickness + g.style.hover_thickness * lit }
}

fn gz_draw_arrow_head(dl: &mut crate::DrawList, base: Vec2, tip: Vec2, length: f32, col: Color) {
    let d = tip - base;
    let l = gz_len2(d);
    if l < 1e-3 { return; }
    let dir = d * (1.0 / l);
    let n = Vec2::new(-dir.y, dir.x);
    let w = length * 0.42;
    let back = tip - dir * length;
    fill_path(dl, &[tip, back + n * w, back - n * w], col);
}

fn gz_draw_box(dl: &mut crate::DrawList, c: Vec2, along: Vec2, half: f32, col: Color) {
    let l = gz_len2(along);
    let dir = if l > 1e-3 { along * (1.0 / l) } else { Vec2::new(1.0, 0.0) };
    let n = Vec2::new(-dir.y, dir.x);
    fill_path(dl, &[c + (dir + n) * half, c + (dir - n) * half, c - (dir + n) * half, c - (dir - n) * half], col);
}

/// One ring, its back half dimmed (or hidden) and its front half on top, drawn as runs.
fn gz_draw_ring(dl: &mut crate::DrawList, st: &GizmoStyle, l: &GzLayout, i: usize, col: Color, weight: f32, front_pass: bool, hide_back: bool) {
    let mut run = [Vec2::ZERO; GZ_MAX_RING + 1];
    let mut n = 0usize;
    let all = (0..=l.ring_n).all(|j| l.ring_front[i][j]);
    if all {
        if front_pass { stroke_path(dl, &l.ring[i][..l.ring_n], &Stroke::new(col, weight), true); }
        return;
    }
    if !front_pass && hide_back { return; }
    let c = if front_pass { col } else { gz_alpha(col, st.hidden_alpha) };
    let w = if front_pass { weight } else { weight * 0.7 };
    for j in 0..=l.ring_n {
        let inside = l.ring_ok[i][j] && (l.ring_front[i][j] == front_pass || (front_pass && j > 0 && l.ring_front[i][j - 1]));
        if inside {
            run[n] = l.ring[i][j];
            n += 1;
        }
        if (!inside || j == l.ring_n) && n > 0 {
            if n > 1 { stroke_path(dl, &run[..n], &Stroke::new(c, w), false); }
            n = 0;
            if inside && j < l.ring_n {
                run[n] = l.ring[i][j];
                n += 1;
            }
        }
    }
}

/// The swept angle as a pie, for ring drags.
fn gz_draw_pie(dl: &mut crate::DrawList, d: &GzDrag, cam: &GzCamera, l: &GzLayout, col: Color) {
    let mut pts: Vec<Vec2> = Vec::with_capacity(70);
    pts.push(l.c);
    let turn = d.shown;
    let span = if turn.abs() >= 2.0 * GZ_PI { 2.0 * GZ_PI * gz_sign(turn) } else { turn };
    let steps = gz_clamp(span.abs() / (2.0 * GZ_PI) * 64.0, 4.0, 64.0) as i32;
    if d.part == PART_ROTATE_SCREEN {
        let a0 = (d.mouse0.y - l.c.y).atan2(d.mouse0.x - l.c.x);
        for k in 0..=steps {
            let a = a0 + span * d.angle_sign * k as f32 / steps as f32;
            pts.push(l.c + Vec2::new(a.cos(), a.sin()) * l.view_r);
        }
    } else {
        let v0 = gz_norm_or(d.hit0 - d.pivot, l.ring_u[d.index as usize]);
        for k in 0..=steps {
            let mut s = Vec2::ZERO;
            if cam.project(l.pivot + gz_rotate(v0, d.axis, span * k as f32 / steps as f32) * l.sw, &mut s, None) { pts.push(s); }
        }
    }
    let n = pts.len();
    if n < 3 { return; }
    fill_path(dl, &pts, gz_alpha(col, 0.22));
    stroke_line(dl, l.c, pts[1], &Stroke::new(gz_alpha(col, 0.8), 1.25));
    stroke_line(dl, l.c, pts[n - 1], &Stroke::new(gz_alpha(col, 0.8), 1.25));
}

impl Context {
    /// The gizmo state of this context, taken out for a call (put back with `gz_put`).
    fn gz_take(&mut self) -> GzState { std::mem::take(self.enh().modules.get::<GzState>("gizmo3d")) }
    fn gz_put(&mut self, g: GzState) { *self.enh().modules.get::<GzState>("gizmo3d") = g; }
    fn gz_state(&mut self) -> &mut GzState { self.enh().modules.get::<GzState>("gizmo3d") }

    fn gz_touch_frame(&mut self, g: &mut GzState) {
        let f = self.frame_count as i64;
        if g.over_frame != f {
            g.over_before = (g.over_frame == f - 1) && g.over_now;
            g.over_now = false;
            g.over_frame = f;
        }
        // A gizmo that stopped being drawn mid-drag gives the drag up.
        if g.drag.id != Id::NONE && f - g.drag.frame > 1 { g.drag = GzDrag::default(); }
    }

    fn gz_draw_readout(&mut self, g: &GzState, t: DrawTarget, vmin: Vec2, vmax: Vec2, text: &str) {
        if text.is_empty() { return; }
        let st = &g.style;
        let ts = self.calc_text_size(text);
        let pad = Vec2::new(6.0, 3.0);
        let m = self.get_mouse_pos();
        let mut at = m + Vec2::new(18.0, 20.0);
        if at.x + ts.x + pad.x * 2.0 > vmax.x { at.x = m.x - 12.0 - ts.x - pad.x * 2.0; }
        if at.y + ts.y + pad.y * 2.0 > vmax.y { at.y = m.y - 12.0 - ts.y - pad.y * 2.0; }
        at.x = gz_clamp(at.x, vmin.x, vmax.x - ts.x - pad.x * 2.0).floor();
        at.y = gz_clamp(at.y, vmin.y, vmax.y - ts.y - pad.y * 2.0).floor();
        self.dl(t).add_rect_filled_with(at, at + ts + pad * 2.0, st.readout_bg, 4.0, DrawFlags::NONE);
        self.dl_text(t, at + pad, st.readout_text, text.as_bytes(), 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn gz_draw_gizmo(&mut self, g: &GzState, pt: &GzPainter, cam: &GzCamera, l: &GzLayout, ops: u32, opt: &GizmoOptions, touch: bool) {
        let st = g.style;
        // The neutral handles follow the theme unless given a colour: light on dark, dark on light.
        let screen_col = if st.screen_color != COLOR_AUTO { st.screen_color } else { self.style_color(StyleColor::Text, 1.0) };
        let bounds_col = if st.bounds_color != COLOR_AUTO { st.bounds_color } else { self.style_color(StyleColor::Text, 1.0) };
        let t = pt.dl;
        let hide_back = (opt.flags.0 & FLAG_HIDE_BACK) != 0;
        let d = &g.drag;

        // Guides under everything while dragging: the line an axis drag runs
        // along, where it started, the angle swept.
        if pt.dragging {
            let p = d.part;
            let on_axis = (PART_TRANSLATE_X..=PART_TRANSLATE_Z).contains(&p) || (PART_SCALE_X..=PART_SCALE_Z).contains(&p);
            if on_axis {
                let (mut s0, mut s1) = (Vec2::ZERO, Vec2::ZERO);
                if cam.project(d.pivot, &mut s0, None) && cam.project(d.pivot + d.axis * l.sw, &mut s1, None) {
                    let dir = (s1 - s0) * (1.0 / (gz_len2(s1 - s0) + 1e-6));
                    let axis = if p >= PART_SCALE_X { p - PART_SCALE_X } else { p - PART_TRANSLATE_X } as usize;
                    stroke_line(self.dl(t), s0 - dir * 4000.0, s0 + dir * 4000.0, &Stroke::new(gz_alpha(st.axis_color[axis], 0.45), 1.25));
                }
            }
            if gz_is_translate(p) || p == PART_BOUNDS_CORNER || p == PART_BOUNDS_EDGE {
                let mut s0 = Vec2::ZERO;
                if cam.project(gz_row(&d.start, 3), &mut s0, None) {
                    self.dl(t).add_circle_with(s0, l.dot * 0.7, gz_alpha(screen_col, 0.5), 0, 1.25);
                }
            }
            if (PART_ROTATE_X..=PART_ROTATE_SCREEN).contains(&p) {
                let col = if p == PART_ROTATE_SCREEN { screen_col } else { st.axis_color[d.index as usize] };
                gz_draw_pie(self.dl(t), d, cam, l, col);
            }
        }

        // Back halves of the rings.
        for i in 0..3 {
            let part = PART_ROTATE_X + i as i32;
            if !gz_part_on(ops, part) { continue; }
            let lit = pt.lit(self, g, part, i as i32);
            let col = gz_alpha(pt.tint(g, st.axis_color[i], lit), pt.fade(g, part, i as i32));
            let w = pt.weight(g, lit);
            gz_draw_ring(self.dl(t), &st, l, i, col, w, false, hide_back);
        }

        // The trackball's sphere, when it is under the pointer or turning.
        if ops & OP_ROTATE_FREE != 0 {
            let lit = pt.lit(self, g, PART_ROTATE_FREE, 0);
            if lit > 0.01 {
                let col = gz_alpha(screen_col, 0.08 * lit * pt.fade(g, PART_ROTATE_FREE, 0));
                self.dl(t).add_circle_filled_with(l.c, l.ball_r, col, 48);
            }
        }

        // The bounding box: all twelve edges faint, the handled slice solid.
        if l.has_bounds {
            let fade = if pt.dragging && !(d.part == PART_BOUNDS_CORNER || d.part == PART_BOUNDS_EDGE) { 0.2 } else { 1.0 };
            let faint = gz_alpha(bounds_col, 0.35 * pt.appear * fade);
            {
                let dl = self.dl(t);
                if l.box_ok {
                    for j in 0..8 {
                        for b in 0..3 {
                            if j & (1 << b) == 0 { stroke_line(dl, l.box_corner[j], l.box_corner[j | (1 << b)], &Stroke::new(faint, 1.0)); }
                        }
                    }
                }
                stroke_path(dl, &l.mid, &Stroke::new(gz_alpha(bounds_col, 0.85 * pt.appear * fade), 1.5), true);
            }
            for j in 0..8 {
                let part = if j < 4 { PART_BOUNDS_CORNER } else { PART_BOUNDS_EDGE };
                let lit = pt.lit(self, g, part, j as i32);
                let col = gz_alpha(pt.tint(g, bounds_col, lit), pt.fade(g, part, j as i32));
                let half = st.box_size * 0.5 * if touch { st.touch_scale } else { 1.0 } * (1.0 + 0.25 * lit);
                if j < 4 {
                    self.dl(t).add_rect_filled_with(l.b_handle[j] - Vec2::new(half, half), l.b_handle[j] + Vec2::new(half, half), col, 1.5, DrawFlags::NONE);
                } else {
                    self.dl(t).add_circle_filled_with(l.b_handle[j], half * 0.95, col, 16);
                }
            }
        }

        // Front halves of the rings, and the view ring.
        for i in 0..3 {
            let part = PART_ROTATE_X + i as i32;
            if !gz_part_on(ops, part) { continue; }
            let lit = pt.lit(self, g, part, i as i32);
            let col = gz_alpha(pt.tint(g, st.axis_color[i], lit), pt.fade(g, part, i as i32));
            let w = pt.weight(g, lit);
            gz_draw_ring(self.dl(t), &st, l, i, col, w, true, hide_back);
        }
        if ops & OP_ROTATE_SCREEN != 0 {
            let lit = pt.lit(self, g, PART_ROTATE_SCREEN, 0);
            let s = Stroke::new(gz_alpha(pt.tint(g, screen_col, lit), 0.85 * pt.fade(g, PART_ROTATE_SCREEN, 0)), pt.weight(g, lit) * 0.85);
            stroke_circle(self.dl(t), l.c, l.view_r, &s, 96);
        }

        // Plane squares, then the arrows and scale boxes, farthest first.
        for k in 0..3 {
            let part = PART_TRANSLATE_YZ + k as i32;
            if !gz_part_on(ops, part) || l.plane_vis[k] <= 0.01 { continue; }
            let lit = pt.lit(self, g, part, k as i32);
            let a = l.plane_vis[k] * pt.fade(g, part, k as i32);
            let col = pt.tint(g, st.axis_color[k], lit);
            let dl = self.dl(t);
            fill_path(dl, &l.t_quad[k], gz_alpha(col, (st.plane_alpha + 0.3 * lit) * a));
            stroke_path(dl, &l.t_quad[k], &Stroke::new(gz_alpha(col, 0.9 * a), 1.25 + lit), true);
        }
        let mut order = [0usize, 1, 2];
        let mut depth = [0.0f32; 3];
        for (i, d) in depth.iter_mut().enumerate() { *d = gz_dot(l.space[i] * l.t_sign[i], l.to_cam); }
        for a in 0..2 {
            for b in a + 1..3 {
                if depth[order[b]] < depth[order[a]] { order.swap(a, b); }
            }
        }
        let head = st.arrow_size * if touch { st.touch_scale } else { 1.0 };
        let bx = st.box_size * 0.5 * if touch { st.touch_scale } else { 1.0 };
        for &i in &order {
            let tp = PART_TRANSLATE_X + i as i32;
            let sp = PART_SCALE_X + i as i32;
            if gz_part_on(ops, sp) && l.scale_vis[i] > 0.01 {
                let lit = pt.lit(self, g, sp, i as i32);
                let col = gz_alpha(pt.tint(g, st.axis_color[i], lit), l.scale_vis[i] * pt.fade(g, sp, i as i32));
                let w = pt.weight(g, lit);
                let dl = self.dl(t);
                if !gz_part_on(ops, tp) { stroke_line(dl, l.s_base[i], l.s_end[i], &Stroke::new(col, w)); }
                gz_draw_box(dl, l.s_end[i], l.s_end[i] - l.s_base[i], bx * (1.0 + 0.2 * lit), col);
            }
            if gz_part_on(ops, tp) && l.axis_vis[i] > 0.01 {
                let lit = pt.lit(self, g, tp, i as i32);
                let col = gz_alpha(pt.tint(g, st.axis_color[i], lit), l.axis_vis[i] * pt.fade(g, tp, i as i32));
                let dir = (l.t_tip[i] - l.t_base[i]) * (1.0 / (gz_len2(l.t_tip[i] - l.t_base[i]) + 1e-6));
                let w = pt.weight(g, lit);
                let dl = self.dl(t);
                stroke_line(dl, l.t_base[i], l.t_tip[i] - dir * (head * 0.8), &Stroke::new(col, w));
                gz_draw_arrow_head(dl, l.t_base[i], l.t_tip[i], head * (1.0 + 0.15 * lit), col);
            }
        }

        // The centre: free move dot, uniform scale ring (or disc when it is on its own).
        if ops & OP_SCALE_UNIFORM != 0 {
            let lit = pt.lit(self, g, PART_SCALE_UNIFORM, 0);
            let col = gz_alpha(pt.tint(g, screen_col, lit), 0.9 * pt.fade(g, PART_SCALE_UNIFORM, 0));
            let dl = self.dl(t);
            if ops & OP_TRANSLATE_SCREEN != 0 {
                stroke_circle(dl, l.c, l.uniform_r, &Stroke::new(col, 1.5 + lit), 32);
            } else {
                gz_draw_box(dl, l.c, Vec2::new(1.0, 0.0), l.dot * (1.0 + 0.2 * lit), col);
            }
        }
        if ops & OP_TRANSLATE_SCREEN != 0 {
            let lit = pt.lit(self, g, PART_TRANSLATE_SCREEN, 0);
            let fade = pt.fade(g, PART_TRANSLATE_SCREEN, 0);
            let tint = pt.tint(g, screen_col, lit);
            let dl = self.dl(t);
            dl.add_circle_filled_with(l.c, l.dot * (1.0 + 0.15 * lit), gz_alpha(tint, 0.35 * fade + 0.4 * lit * fade), 24);
            stroke_circle(dl, l.c, l.dot * (1.0 + 0.15 * lit), &Stroke::new(gz_alpha(tint, 0.95 * fade), 1.5 + lit), 24);
        }

        // A snap landing: a ring that widens and fades (only fades with reduced motion).
        if pt.dragging && d.pulse_time >= 0.0 {
            let dur = self.anim().scaled_fade_duration(0.28, false).max(1e-3);
            let age = (self.anim().get_anim_time() - d.pulse_time) as f32;
            if age >= 0.0 && age < dur && self.anim().scaled_fade_duration(0.28, false) > 0.0 {
                let k = age / dur;
                let grow = if self.anim().is_motion_reduced() { 0.0 } else { 1.6 * k };
                let at = if d.pulse_on_pivot { l.c } else { d.pulse_at };
                stroke_circle(self.dl(t), at, l.dot * (1.2 + grow), &Stroke::new(gz_alpha(st.active_color, 1.0 - k), 2.0), 32);
                self.anim().keep_animating();
            }
        }
    }

    /// Shared entry of `gizmo` and `gizmo_2d`.
    #[allow(clippy::too_many_arguments)]
    fn gz_gizmo_impl(&mut self, g: &mut GzState, id: Id, view: &[f32; 16], proj: &[f32; 16], matrix: &mut [f32; 16], ops: u32, opt: &GizmoOptions,
                     is2d: bool) -> bool {
        self.gz_touch_frame(g);
        g.last = GzLastCall { id, ..GzLastCall::default() };
        let st = g.style;
        let background = (opt.flags.0 & FLAG_BACKGROUND) != 0;
        let (mut vmin, mut vmax) = (opt.viewport_min, opt.viewport_max);
        if !(vmax.x > vmin.x && vmax.y > vmin.y) {
            if background {
                let (p, s) = {
                    let vp = self.get_main_viewport();
                    (vp.pos, vp.size)
                };
                vmin = p;
                vmax = vmin + s;
            } else {
                vmin = self.get_window_pos();
                vmax = vmin + self.get_window_size();
            }
        }
        let dl = match opt.draw_list {
            Some(t) => t,
            None if background => DrawTarget::Background,
            None => match self.current_window {
                Some(w) => DrawTarget::Window(w),
                None => return false, // no window to draw into (C++ would dereference null)
            },
        };

        let mut cam = GzCamera::default();
        cam.setup(view, proj, vmin, vmax);
        let frame = self.frame_count as i64;
        let mut mine = g.drag.id == id;
        if mine { g.drag.frame = frame; }
        if !cam.valid { return false; }

        let touch = self.get_mouse_source() == MouseSource::TouchScreen;
        let hit_radius = st.hit_radius * if touch { st.touch_hit_scale } else { 1.0 };
        let ap = AnimParams { duration: 0.16, animate_appear: true, ..AnimParams::default() };
        let appear = self.anim().anim_float(gz_key(id, 1), 1.0, &ap);
        let font_size = self.get_font_size();

        let mut l = Box::<GzLayout>::default();
        gz_build_layout(g, &mut l, &cam, matrix, ops, opt, id, is2d, touch, mine, appear, font_size);

        // What the pointer is on. Nothing is picked up while another drag runs,
        // while something else in the window is held (a view being orbited),
        // or through a window or popup lying over this one.
        let any_drag = g.drag.id != Id::NONE;
        let allow = if background {
            !any_drag
                && !self.is_window_hovered_with(HoveredFlags::ANY_WINDOW | HoveredFlags::ALLOW_WHEN_BLOCKED_BY_POPUP | HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                && !self.is_any_item_active()
                && self.is_mouse_hovering_rect(vmin, vmax, true)
        } else {
            !any_drag
                && self.is_window_hovered_with(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                && self.is_mouse_hovering_rect(vmin, vmax, true)
                && (!self.is_any_item_active() || self.is_mouse_clicked(MouseButton::Left))
        };
        let mouse = self.get_mouse_pos();
        let mut hov = GzHit::default();
        if allow && l.ok { hov = gz_hit_test(&st, &l, ops, mouse, hit_radius); }

        let (mut pressed, mut held) = (false, false);
        if background {
            pressed = hov.part != PART_NONE && self.is_mouse_clicked(MouseButton::Left);
            held = mine && self.is_mouse_down(MouseButton::Left);
        } else if hov.part != PART_NONE || mine {
            let (p, hovered, h) = self.overlay_hit_area(id, vmin, vmax);
            pressed = p;
            held = h;
            if !hovered && !mine {
                hov = GzHit::default();
                pressed = false;
            }
        }

        let mut changed = false;
        let before = *matrix;
        let snap = if (opt.flags.0 & FLAG_NO_SNAP_TOGGLE) != 0 { opt.snap } else { opt.snap != self.input.key_ctrl() };

        if pressed && hov.part != PART_NONE && !any_drag && l.ok {
            gz_begin_drag(g, id, &hov, &l, &cam, matrix, background, frame, mouse);
            g.last.started = true;
            mine = true;
        } else if mine && held {
            if self.is_key_pressed(Key::Escape) {
                *matrix = g.drag.start;
                g.before = g.drag.start;
                g.after = g.drag.start;
                changed = !gz_same16(&before, matrix);
                g.last.cancelled = true;
                g.last.part = g.drag.part;
                if !background { self.cancel_item_press(); }
                g.drag = GzDrag::default();
                mine = false;
            } else if l.ok {
                let now = self.anim().get_anim_time();
                let next = gz_update_drag(&mut g.drag, &cam, &l, opt, snap, mouse, now);
                if !gz_same16(&next, matrix) {
                    *matrix = next;
                    changed = true;
                }
                g.drag.end = *matrix;
            }
        } else if mine && !held {
            g.before = g.drag.start;
            g.after = *matrix;
            g.last.ended = true;
            g.last.part = g.drag.part;
            g.drag = GzDrag::default();
            mine = false;
        }
        if mine {
            g.before = g.drag.start;
            g.after = *matrix;
        }

        if changed {
            if let Some(inv) = gz_invert16(&before) { g.last.delta = gz_mul16(&inv, matrix); }
            gz_build_layout(g, &mut l, &cam, matrix, ops, opt, id, is2d, touch, mine, appear, font_size);
        }

        let over = hov.part != PART_NONE || mine;
        g.over_now |= over;
        if mine {
            g.last.part = g.drag.part;
        } else if !g.last.ended && !g.last.cancelled {
            g.last.part = hov.part;
        }
        if over {
            self.set_next_frame_want_capture_mouse(true);
            let p = if mine { g.drag.part } else { hov.part };
            self.set_mouse_cursor(if gz_is_translate(p) { MouseCursor::Move } else { MouseCursor::Hand });
        }

        if l.ok {
            let pt = GzPainter { dl, id, appear, dragging: mine, hovered: hov.part, hovered_index: hov.index };
            self.dl(dl).push_clip_rect(Rect::new(vmin, vmax));
            self.gz_draw_gizmo(g, &pt, &cam, &l, ops, opt, touch);
            if mine && (opt.flags.0 & FLAG_NO_READOUT) == 0 {
                let ro = g.drag.readout.clone();
                self.gz_draw_readout(g, dl, vmin, vmax, &ro);
            }
            self.dl(dl).pop_clip_rect();
        }
        changed
    }

    // ── Public: the gizmo ────────────────────────────────────────────────────

    /// Draws the handles for `ops` at `matrix` (the object's) and edits it
    /// while one is dragged. Returns true on every frame the matrix changed,
    /// including the frame Escape put it back.
    ///
    /// Uses `ops = GizmoOp::TRANSLATE`, `options = &GizmoOptions::default()`; [`gizmo_with`](Self::gizmo_with) takes every argument.
    pub fn gizmo(&mut self, id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16]) -> bool { self.gizmo_with(id, view, projection, matrix, GizmoOp::TRANSLATE, &GizmoOptions::default()) }
    /// [`gizmo`](Self::gizmo) with every argument.
    ///
    /// Draws the handles for `ops` at `matrix` (the object's) and edits it
    /// while one is dragged. Returns true on every frame the matrix changed,
    /// including the frame Escape put it back.
    pub fn gizmo_with(&mut self, id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16], ops: GizmoOp, options: &GizmoOptions) -> bool {
        let key = self.get_id(id);
        let mut g = self.gz_take();
        let r = self.gz_gizmo_impl(&mut g, key, view, projection, matrix, ops.0, options, false);
        self.gz_put(g);
        r
    }

    /// The same handles for a flat transform on a canvas (None = canvas units
    /// are screen pixels): the X, Y and XY translate handles, the Z (or
    /// screen) ring, the X / Y / uniform scale handles and the bounds box.
    ///
    /// Uses `ops_in = GizmoOp::TRANSLATE`, `canvas = None`, `options = &GizmoOptions::default()`; [`gizmo_2d_with`](Self::gizmo_2d_with) takes every argument.
    pub fn gizmo_2d(&mut self, str_id: &str, t: &mut GizmoTransform2D) -> bool { self.gizmo_2d_with(str_id, t, GizmoOp::TRANSLATE, None, &GizmoOptions::default()) }
    /// [`gizmo_2d`](Self::gizmo_2d) with every argument.
    ///
    /// The same handles for a flat transform on a canvas (None = canvas units
    /// are screen pixels): the X, Y and XY translate handles, the Z (or
    /// screen) ring, the X / Y / uniform scale handles and the bounds box.
    pub fn gizmo_2d_with(&mut self, str_id: &str, t: &mut GizmoTransform2D, ops_in: GizmoOp, canvas: Option<&CanvasView>, options: &GizmoOptions) -> bool {
        let ops = ops_in.0;
        // The flat handles: X/Y arrows and planes, the ring about Z, X/Y/uniform scale, the box.
        let mut flat = ops
            & (OP_TRANSLATE_X | OP_TRANSLATE_Y | OP_TRANSLATE_XY | OP_TRANSLATE_SCREEN | OP_ROTATE_Z | OP_SCALE_X | OP_SCALE_Y | OP_SCALE_UNIFORM | OP_BOUNDS);
        if ops & OP_ROTATE_SCREEN != 0 { flat |= OP_ROTATE_Z; }

        let mut o = *options;
        o.flags |= GizmoFlags::NO_AXIS_FLIP;
        let (mut vmin, mut vmax) = (o.viewport_min, o.viewport_max);
        if !(vmax.x > vmin.x && vmax.y > vmin.y) {
            vmin = self.get_window_pos();
            vmax = vmin + self.get_window_size();
            o.set_viewport(vmin, vmax);
        }
        let origin = canvas.map_or(Vec2::ZERO, |c| c.origin);
        let offset = canvas.map_or(Vec2::ZERO, |c| c.offset);
        let zoom = match canvas {
            Some(c) if c.zoom > 0.0 => c.zoom,
            _ => 1.0,
        };
        let (vw, vh) = (vmax.x - vmin.x, vmax.y - vmin.y);

        // Canvas units to the view rectangle: screen = origin + (p - offset) * zoom.
        let view = IDENTITY16;
        let mut proj = IDENTITY16;
        proj[0] = 2.0 * zoom / vw;
        proj[5] = -2.0 * zoom / vh;
        proj[12] = (origin.x - offset.x * zoom - vmin.x) * 2.0 / vw - 1.0;
        proj[13] = 1.0 - (origin.y - offset.y * zoom - vmin.y) * 2.0 / vh;

        let (c, s) = (t.rotation.cos(), t.rotation.sin());
        let mut m = IDENTITY16;
        m[0] = c * t.scale.x;
        m[1] = s * t.scale.x;
        m[4] = -s * t.scale.y;
        m[5] = c * t.scale.y;
        m[12] = t.position.x;
        m[13] = t.position.y;

        self.push_id(str_id);
        let id = self.get_id("##gizmo2d");
        self.pop_id();
        let mut g = self.gz_take();
        let changed = self.gz_gizmo_impl(&mut g, id, &view, &proj, &mut m, flat, &o, true);
        self.gz_put(g);
        if !changed { return false; }
        t.position = Vec2::new(m[12], m[13]);
        t.rotation = m[1].atan2(m[0]);
        let det = m[0] * m[5] - m[1] * m[4];
        t.scale = Vec2::new((m[0] * m[0] + m[1] * m[1]).sqrt(), (m[4] * m[4] + m[5] * m[5]).sqrt() * gz_sign(det));
        true
    }

    /// The pointer is on a handle of any gizmo (this frame or the last).
    pub fn is_gizmo_over(&mut self) -> bool {
        let f = self.frame_count as i64;
        let g = self.gz_state();
        if g.over_frame == f { return g.over_now || g.over_before; }
        g.over_frame == f - 1 && g.over_now
    }

    /// A handle of any gizmo is being dragged.
    pub fn is_gizmo_using(&mut self) -> bool {
        let f = self.frame_count as i64;
        let g = self.gz_state();
        if g.drag.id != Id::NONE && f - g.drag.frame > 1 { g.drag = GzDrag::default(); }
        g.drag.id != Id::NONE
    }

    /// Hovered or dragged part of the last gizmo call.
    pub fn get_gizmo_part(&mut self) -> GizmoPart { GizmoPart::from_i32(self.gz_state().last.part) }
    /// This frame a drag began (take an undo snapshot here).
    pub fn is_gizmo_drag_started(&mut self) -> bool { self.gz_state().last.started }
    /// This frame a drag was let go: the change is final.
    pub fn is_gizmo_drag_ended(&mut self) -> bool { self.gz_state().last.ended }
    /// This frame Escape ended a drag and the matrix went back.
    pub fn is_gizmo_cancelled(&mut self) -> bool { self.gz_state().last.cancelled }
    /// Start and end of the current or last drag.
    pub fn get_gizmo_drag_matrices(&mut self) -> ([f32; 16], [f32; 16]) {
        let g = self.gz_state();
        (g.before, g.after)
    }
    /// This frame's change: new = old * delta.
    pub fn get_gizmo_delta(&mut self) -> [f32; 16] { self.gz_state().last.delta }
    /// The context's gizmo colours and sizes.
    pub fn get_gizmo_style(&mut self) -> &mut GizmoStyle { &mut self.gz_state().style }

    /// One undo step per drag: when a drag ends, calls `stack.perform(redo, undo)`
    /// with closures that hand `apply` the matrix after and before the drag.
    pub fn gizmo_push_undo<F: Fn(&[f32; 16]) + Clone + 'static>(&mut self, stack: &mut CommandStack, apply: F) -> bool {
        if !self.is_gizmo_drag_ended() { return false; }
        let (before, after) = self.get_gizmo_drag_matrices();
        let (a1, a2) = (apply.clone(), apply);
        stack.perform(Box::new(move || a1(&after)), Box::new(move || a2(&before)));
        true
    }

    /// Text at a given pixel size: the window's font scale is set for the call.
    fn gz_with_text_px<R>(&mut self, px: f32, f: impl FnOnce(&mut Context) -> R) -> R {
        let win = self.current_window_for_items();
        let base = self.get_font_size();
        let saved = win.map_or(1.0, |w| self.win(w).font_scale);
        if let Some(w) = win {
            if base > 0.0 && px > 0.0 { self.set_window_text_scale(w, saved * px / base); }
        }
        let r = f(self);
        if let Some(w) = win { self.set_window_text_scale(w, saved); }
        r
    }

    // ── Public: view cube ────────────────────────────────────────────────────

    /// A cube (or axis compass) turned like the camera. Click a face, edge or
    /// corner to swing the camera round to look from that side; drag it to
    /// orbit. The camera turns about the point `pivot_distance` in front of
    /// it. `pos` is the top-left corner, `size` the box (0 = 7 font heights).
    /// Returns true on every frame it changed `view`.
    ///
    /// Uses `size = 0.0`, `flags_in = ViewCubeFlags::NONE`; [`view_cube_with`](Self::view_cube_with) takes every argument.
    pub fn view_cube(&mut self, str_id: &str, view: &mut [f32; 16], projection: &[f32; 16], pivot_distance: f32, pos: Vec2) -> bool { self.view_cube_with(str_id, view, projection, pivot_distance, pos, 0.0, ViewCubeFlags::NONE) }
    /// [`view_cube`](Self::view_cube) with every argument.
    ///
    /// A cube (or axis compass) turned like the camera. Click a face, edge or
    /// corner to swing the camera round to look from that side; drag it to
    /// orbit. The camera turns about the point `pivot_distance` in front of
    /// it. `pos` is the top-left corner, `size` the box (0 = 7 font heights).
    /// Returns true on every frame it changed `view`.
    pub fn view_cube_with(&mut self, str_id: &str, view: &mut [f32; 16], projection: &[f32; 16], pivot_distance: f32, pos: Vec2, size: f32,
                     flags_in: ViewCubeFlags) -> bool {
        let flags = flags_in.0;
        let id = self.get_id(str_id);
        let size = if size <= 0.0 { (self.get_font_size() * 7.0).floor() } else { size };
        let mut g = self.gz_take();
        let frame = self.frame_count as i64;
        let ci = {
            let mut oldest = 0usize;
            let mut found = None;
            for i in 0..8 {
                if g.cubes[i].id == id {
                    found = Some(i);
                    break;
                }
                if g.cubes[i].frame < g.cubes[oldest].frame { oldest = i; }
            }
            match found {
                Some(i) => i,
                None => {
                    g.cubes[oldest] = GzCubeState { id, ..GzCubeState::default() };
                    oldest
                }
            }
        };
        let mut cs = g.cubes[ci];
        cs.frame = frame;
        let st = g.style;
        let r = self.view_cube_impl(&st, &mut cs, id, view, projection, pivot_distance, pos, size, flags);
        g.cubes[ci] = cs;
        self.gz_put(g);
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn view_cube_impl(&mut self, st: &GizmoStyle, cs: &mut GzCubeState, id: Id, view: &mut [f32; 16], projection: &[f32; 16], pivot_distance: f32,
                      pos: Vec2, size: f32, flags: u32) -> bool {
        let fwd = gz_forward_sign(projection);
        let sx = gz_sign(projection[0]);
        let sy = gz_sign(projection[5]);
        let world_up = if flags & CUBE_Z_UP != 0 { V3::new(0.0, 0.0, 1.0) } else { V3::new(0.0, 1.0, 0.0) };
        let dist = if pivot_distance > 1e-6 { pivot_distance } else { 1.0 };
        let mut changed = false;
        let mut f = gz_frame_from_view(view);

        // A swing in progress: turn about the pivot it started from.
        if cs.swinging {
            let tnow = self.anim().get_anim_time();
            let t = if cs.duration > 0.0 { gz_saturate(((tnow - cs.t0) / cs.duration as f64) as f32) } else { 1.0 };
            let e = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
            let (r, u, z) = gz_quat_to_rows(&gz_slerp(cs.q0, cs.q1, e));
            f.r = r;
            f.u = u;
            f.z = z;
            f.eye = cs.pivot - f.z * (fwd * cs.dist);
            gz_view_from_frame(&f, view);
            changed = true;
            if t >= 1.0 { cs.swinging = false; } else { self.anim().keep_animating(); }
        }

        let ff = f.z * fwd;
        let to_viewer = -ff;
        let srv = f.r * sx;
        let suv = f.u * sy;
        let c = pos + Vec2::new(size * 0.5, size * 0.5);
        let axes = (flags & CUBE_AXES) != 0;
        let h = size * if axes { 0.36 } else { 0.29 };
        let to_screen = |w: V3| Vec2::new(c.x + gz_dot(w, srv) * h, c.y - gz_dot(w, suv) * h);

        // What is under the pointer: a face region (face, edge or corner) or an axis ball.
        let mouse = self.get_mouse_pos();
        let inside = mouse.x >= pos.x && mouse.y >= pos.y && mouse.x < pos.x + size && mouse.y < pos.y + size;
        let can_hover = inside
            && self.is_window_hovered_with(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
            && (!self.is_any_item_active() || cs.pressed || self.is_mouse_clicked(MouseButton::Left));
        #[derive(Clone, Copy, Default)]
        struct Face {
            n: V3,
            u: V3,
            v: V3,
            facing: f32,
            o: Vec2,
            us: Vec2,
            vs: Vec2,
        }
        let mut faces = [Face::default(); 6];
        for (k, fc) in faces.iter_mut().enumerate() {
            let axis = k >> 1;
            fc.n = gz_basis(axis) * if k & 1 != 0 { -1.0 } else { 1.0 };
            fc.u = gz_basis((axis + 1) % 3);
            fc.v = gz_basis((axis + 2) % 3);
            fc.facing = gz_dot(fc.n, to_viewer);
            fc.o = to_screen(fc.n);
            fc.us = to_screen(fc.n + fc.u) - fc.o;
            fc.vs = to_screen(fc.n + fc.v) - fc.o;
        }
        let ball_r = size * 0.075;
        let mut hit = false;
        let mut hit_dir = V3::default();
        let mut hit_face = -1i32;
        let mut hit_ball = -1i32;
        let mut region = [Vec2::ZERO; 4];
        if can_hover {
            if axes {
                let mut best = GZ_F32_MAX;
                for k in 0..6 {
                    let d = gz_len2(mouse - faces[k].o);
                    // `faces[hit_ball]` with hit_ball -1 is read only when |d - best| <= 0.5, which needs best finite (hit_ball set).
                    if d <= ball_r + 3.0 && (d < best - 0.5 || ((d - best).abs() <= 0.5 && faces[k].facing > faces[hit_ball.max(0) as usize].facing)) {
                        best = d;
                        hit_ball = k as i32;
                    }
                }
                if hit_ball >= 0 {
                    hit = true;
                    hit_dir = faces[hit_ball as usize].n;
                }
            } else {
                for (k, fc) in faces.iter().enumerate() {
                    if hit { break; }
                    if fc.facing <= 0.02 { continue; }
                    let det = fc.us.x * fc.vs.y - fc.us.y * fc.vs.x;
                    if det.abs() < 1e-3 { continue; }
                    let q = mouse - fc.o;
                    let a = (q.x * fc.vs.y - q.y * fc.vs.x) / det;
                    let b = (fc.us.x * q.y - fc.us.y * q.x) / det;
                    if a.abs() > 1.0 || b.abs() > 1.0 { continue; }
                    // The outer band of a face stands for the edge (or corner) it borders.
                    let band = 0.45f32;
                    let ra = if a > band { 1 } else if a < -band { -1 } else { 0 };
                    let rb = if b > band { 1 } else if b < -band { -1 } else { 0 };
                    hit = true;
                    hit_face = k as i32;
                    hit_dir = gz_norm(fc.n + fc.u * ra as f32 + fc.v * rb as f32);
                    let a0 = if ra == 0 { -band } else if ra > 0 { band } else { -1.0 };
                    let a1 = if ra == 0 { band } else if ra > 0 { 1.0 } else { -band };
                    let b0 = if rb == 0 { -band } else if rb > 0 { band } else { -1.0 };
                    let b1 = if rb == 0 { band } else if rb > 0 { 1.0 } else { -band };
                    region[0] = fc.o + fc.us * a0 + fc.vs * b0;
                    region[1] = fc.o + fc.us * a1 + fc.vs * b0;
                    region[2] = fc.o + fc.us * a1 + fc.vs * b1;
                    region[3] = fc.o + fc.us * a0 + fc.vs * b1;
                }
            }
        }

        // Input: click a region to swing there, drag to orbit.
        let (mut held, mut hovered, mut pressed) = (false, false, false);
        if hit || cs.pressed {
            let (p, hv, hd) = self.overlay_hit_area(id, pos, pos + Vec2::new(size, size));
            pressed = p;
            hovered = hv;
            held = hd;
        }
        if !hovered && !cs.pressed { hit = false; }
        if pressed {
            cs.pressed = true;
            cs.orbiting = false;
            cs.press_hit = hit;
            cs.press_dir = hit_dir;
        }
        if cs.pressed && held {
            if flags & CUBE_NO_DRAG == 0 && self.is_mouse_dragging_with(MouseButton::Left, 3.0) {
                cs.orbiting = true;
                cs.swinging = false;
            }
            let md = self.input.mouse_delta;
            if cs.orbiting && (md.x != 0.0 || md.y != 0.0) {
                // Turntable: yaw about the world's up, pitch about the camera's
                // right, the side of the cube facing you following the pointer.
                let pivot = f.eye + ff * dist;
                let k = 2.0 * GZ_PI / (size * 2.5);
                let mut probe = to_viewer - world_up * gz_dot(to_viewer, world_up);
                if gz_len(probe) < 0.2 { probe = -f.u - world_up * gz_dot(-f.u, world_up); }
                probe = gz_norm_or(probe, f.r);
                let x0 = gz_dot(probe, srv);
                let x1 = gz_dot(probe, gz_rotate(f.r, world_up, 0.01) * sx);
                let yaw = md.x * k * if x1 > x0 { 1.0 } else { -1.0 };
                f.r = gz_rotate(f.r, world_up, yaw);
                f.u = gz_rotate(f.u, world_up, yaw);
                f.z = gz_rotate(f.z, world_up, yaw);
                let front = -f.z * fwd;
                let y0 = -gz_dot(front, f.u * sy);
                let y1 = -gz_dot(front, gz_rotate(f.u, f.r, 0.01) * sy);
                let pitch = md.y * k * if y1 > y0 { 1.0 } else { -1.0 };
                let u2 = gz_rotate(f.u, f.r, pitch);
                let z2 = gz_rotate(f.z, f.r, pitch);
                if gz_dot(u2, world_up) >= -1e-3 {
                    f.u = u2;
                    f.z = z2;
                }
                f.eye = pivot - f.z * (fwd * dist);
                gz_view_from_frame(&f, view);
                changed = true;
            }
        }
        if cs.pressed && !held {
            if !cs.orbiting && cs.press_hit && inside {
                // Swing round to look from the region clicked, about the point in front.
                let pivot = f.eye + (f.z * fwd) * dist;
                let to = gz_look_from(cs.press_dir, world_up, &f, fwd);
                cs.q0 = gz_quat_from_rows(f.r, f.u, f.z);
                cs.q1 = gz_quat_from_rows(to.r, to.u, to.z);
                cs.pivot = pivot;
                cs.dist = dist;
                cs.t0 = self.anim().get_anim_time();
                cs.duration = self.anim().scaled_duration(0.3, false);
                cs.swinging = true;
                if cs.duration <= 0.0 {
                    f.r = to.r;
                    f.u = to.u;
                    f.z = to.z;
                    f.eye = pivot - f.z * (fwd * dist);
                    gz_view_from_frame(&f, view);
                    cs.swinging = false;
                } else {
                    self.anim().keep_animating();
                }
                changed = true;
            }
            cs.pressed = false;
            cs.orbiting = false;
        }

        // Draw with the frame as it now stands.
        let f2 = f.z * fwd;
        let viewer2 = -f2;
        let sr2 = f.r * sx;
        let su2 = f.u * sy;
        let screen2 = |w: V3| Vec2::new(c.x + gz_dot(w, sr2) * h, c.y - gz_dot(w, su2) * h);
        let Some(win) = self.current_window else { return changed };
        let t = DrawTarget::Window(win);
        let fade = self.anim().scaled_fade_duration(0.12, false);
        let lit = self.anim().state_float(gz_key(id, 3), if hit || cs.pressed { 1.0 } else { 0.0 }, 0.0, fade, Easing::CubicOut);
        let text_col = self.style_color(StyleColor::Text, 1.0);
        if axes {
            let bg = self.style_color(StyleColor::FrameBg, 0.35 + 0.4 * lit);
            self.dl(t).add_circle_filled_with(c, size * 0.48, bg, 48);
            let mut order = [0usize, 1, 2, 3, 4, 5];
            let mut depth = [0.0f32; 6];
            for k in 0..6 { depth[k] = gz_dot(faces[k].n, viewer2); }
            for a in 0..5 {
                for b in a + 1..6 {
                    if depth[order[b]] < depth[order[a]] { order.swap(a, b); }
                }
            }
            for &k in &order {
                let axis = k >> 1;
                let positive = (k & 1) == 0;
                let p = screen2(faces[k].n);
                let col = st.axis_color[axis];
                let shade = 0.55 + 0.45 * gz_saturate(depth[k] * 0.5 + 0.5);
                if positive { stroke_line(self.dl(t), c, p, &Stroke::new(gz_alpha(col, shade), 2.0)); }
                let on = hit_ball == k as i32;
                let r = ball_r * if on { 1.18 } else { 1.0 };
                if positive {
                    let fill = if on { st.active_color } else { mix_color_rgb(Color::rgba(20, 20, 24, 255), col, shade) };
                    self.dl(t).add_circle_filled_with(p, r, fill, 24);
                    let name = gz_axis_name(axis);
                    let fs = self.get_font_size().min(r * 1.5);
                    let ts = self.gz_with_text_px(fs, |c| c.calc_text_size(name));
                    let at = Vec2::new((p.x - ts.x * 0.5 + 0.5).floor(), (p.y - ts.y * 0.5 + 0.5).floor());
                    self.gz_with_text_px(fs, |c| c.dl_text(t, at, Color::rgba(16, 16, 20, 255), name.as_bytes(), 0.0));
                } else {
                    let dl = self.dl(t);
                    dl.add_circle_filled_with(p, r * 0.8, gz_alpha(if on { st.active_color } else { col }, 0.35 * shade + if on { 0.5 } else { 0.0 }), 24);
                    dl.add_circle_with(p, r * 0.8, gz_alpha(col, shade), 24, 1.5);
                }
            }
        } else {
            const Y_UP: [&str; 6] = ["RIGHT", "LEFT", "TOP", "BOTTOM", "FRONT", "BACK"];
            const Z_UP: [&str; 6] = ["RIGHT", "LEFT", "BACK", "FRONT", "TOP", "BOTTOM"];
            let names = if flags & CUBE_Z_UP != 0 { &Z_UP } else { &Y_UP };
            let base = self.style_color(StyleColor::FrameBg, 1.0);
            let edge = self.style_color(StyleColor::Border, 1.0);
            for k in 0..6 {
                let facing = gz_dot(faces[k].n, viewer2);
                if facing <= 0.02 { continue; }
                let o = screen2(faces[k].n);
                let us = screen2(faces[k].n + faces[k].u) - o;
                let vs = screen2(faces[k].n + faces[k].v) - o;
                let q = [o - us - vs, o + us - vs, o + us + vs, o - us + vs];
                let mut fill = mix_color_rgb(base, st.axis_color[k >> 1], 0.2);
                fill = mix_color_rgb(fill, Color::rgba(0, 0, 0, 255), (1.0 - facing) * 0.35);
                {
                    let dl = self.dl(t);
                    fill_path(dl, &q, gz_alpha(fill, 0.94));
                    stroke_path(dl, &q, &Stroke::new(edge, 1.25), true);
                    if hit_face == k as i32 && hit { fill_path(dl, &region, gz_alpha(st.active_color, 0.6)); }
                }
                let label_alpha = gz_smoothstep(0.12, 0.45, facing);
                if label_alpha > 0.01 {
                    let name = names[k];
                    let mut fs = self.get_font_size().min(size * 0.13);
                    let mut ts = self.gz_with_text_px(fs, |c| c.calc_text_size(name));
                    let room = gz_len2(us).min(gz_len2(vs)) * 1.8;
                    if ts.x > room && ts.x > 0.0 {
                        fs *= room / ts.x;
                        ts = self.gz_with_text_px(fs, |c| c.calc_text_size(name));
                    }
                    let at = Vec2::new((o.x - ts.x * 0.5 + 0.5).floor(), (o.y - ts.y * 0.5 + 0.5).floor());
                    let col = gz_alpha(text_col, label_alpha);
                    self.gz_with_text_px(fs, |c| c.dl_text(t, at, col, name.as_bytes(), 0.0));
                }
            }
        }
        if hit || cs.pressed || cs.orbiting { self.set_mouse_cursor(if cs.orbiting { MouseCursor::Move } else { MouseCursor::Hand }); }
        if hit { self.set_next_frame_want_capture_mouse(true); }
        changed
    }

    // ── Public: toolbar and shortcuts ────────────────────────────────────────

    fn gz_tool_button(&mut self, id: &str, icon: Icon, tip: &str, selected: bool) -> bool {
        let h = self.get_frame_height();
        let rounding = self.style.frame_rounding;
        let pressed = self.invisible_button(id, Vec2::new(h, h), ButtonFlags::NONE);
        let hovered = self.is_item_hovered();
        let active = self.is_item_active();
        let (a, b) = (self.get_item_rect_min(), self.get_item_rect_max());
        let fade = self.anim().scaled_fade_duration(0.12, false);
        let item = self.get_item_id();
        let on = self.anim().state_float(item, if selected { 1.0 } else { 0.0 }, 0.0, fade, Easing::CubicOut);
        let mut bg = mix_color_rgb(self.style_color(StyleColor::Button, 1.0), self.style_color(StyleColor::ButtonActive, 1.0), on);
        if hovered || active {
            bg = mix_color_rgb(bg, self.style_color(if active { StyleColor::ButtonActive } else { StyleColor::ButtonHovered }, 1.0), 0.6);
        }
        let Some(w) = self.current_window else { return pressed };
        let t = DrawTarget::Window(w);
        self.dl(t).add_rect_filled_with(a, b, bg, rounding, DrawFlags::NONE);
        let text = self.style_color(StyleColor::Text, 1.0);
        self.draw_icon_with(t, icon, (a + b) * 0.5, h * 0.68, text, 0.0);
        if !tip.is_empty() { self.set_item_tooltip(tip); }
        pressed
    }

    /// Mode buttons (move / rotate / scale / universal / bounds), world /
    /// local and snap toggles; None leaves a group out. True when anything changed.
    ///
    /// Uses `space = None`, `snap = None`, `vertical = false`; [`gizmo_toolbar_with`](Self::gizmo_toolbar_with) takes every argument.
    pub fn gizmo_toolbar(&mut self, str_id: &str, ops: Option<&mut GizmoOp>) -> bool { self.gizmo_toolbar_with(str_id, ops, None, None, false) }
    /// [`gizmo_toolbar`](Self::gizmo_toolbar) with every argument.
    ///
    /// Mode buttons (move / rotate / scale / universal / bounds), world /
    /// local and snap toggles; None leaves a group out. True when anything changed.
    pub fn gizmo_toolbar_with(&mut self, str_id: &str, ops: Option<&mut GizmoOp>, space: Option<&mut GizmoSpace>, snap: Option<&mut bool>, vertical: bool) -> bool {
        self.push_id(str_id);
        let mut changed = false;
        let mut first = true;
        let next = |c: &mut Context, first: &mut bool| {
            if !*first && !vertical {
                let s = c.style.item_inner_spacing.x;
                c.same_line_with(0.0, s);
            }
            *first = false;
        };
        let has_ops = ops.is_some();
        if let Some(ops) = ops {
            let modes: [(GizmoOp, Icon, &str); 5] = [
                (GizmoOp::TRANSLATE, Icon::MOVE, "Move (W)"),
                (GizmoOp::ROTATE, Icon::ROTATE, "Rotate (E)"),
                (GizmoOp::SCALE, Icon::SCALE, "Scale (R)"),
                (GizmoOp::UNIVERSAL, Icon::FOCUS, "Move, rotate and scale"),
                (GizmoOp::BOUNDS, Icon::CROP, "Bounding box (T)"),
            ];
            for (i, (op, icon, tip)) in modes.iter().enumerate() {
                next(self, &mut first);
                self.push_id_int(i as i32);
                if self.gz_tool_button("##mode", *icon, tip, *ops == *op) && *ops != *op {
                    *ops = *op;
                    changed = true;
                }
                self.pop_id();
            }
        }
        if let Some(space) = space {
            next(self, &mut first);
            if !vertical && has_ops {
                let (isx, fh, iis) = (self.style.item_spacing.x, self.get_frame_height(), self.style.item_inner_spacing.x);
                self.dummy(Vec2::new(isx * 0.5, fh));
                self.same_line_with(0.0, iis);
            }
            let local = *space == GizmoSpace::Local;
            if self.gz_tool_button("##space", if local { Icon::CUBE } else { Icon::GLOBE }, if local { "Local axes (X)" } else { "World axes (X)" }, false) {
                *space = if local { GizmoSpace::World } else { GizmoSpace::Local };
                changed = true;
            }
        }
        if let Some(snap) = snap {
            next(self, &mut first);
            let tip = if *snap { "Snapping on (Ctrl flips it while dragging)" } else { "Snapping off (Ctrl flips it while dragging)" };
            if self.gz_tool_button("##snap", Icon::MAGNET, tip, *snap) {
                *snap = !*snap;
                changed = true;
            }
        }
        self.pop_id();
        changed
    }

    /// W move, E rotate, R scale, T bounds, X world/local; ignored while
    /// typing or with Ctrl / Alt / Super held. True when anything changed.
    ///
    /// Uses `space = None`; [`gizmo_shortcuts_with`](Self::gizmo_shortcuts_with) takes every argument.
    pub fn gizmo_shortcuts(&mut self, ops: Option<&mut GizmoOp>) -> bool { self.gizmo_shortcuts_with(ops, None) }
    /// [`gizmo_shortcuts`](Self::gizmo_shortcuts) with every argument.
    ///
    /// W move, E rotate, R scale, T bounds, X world/local; ignored while
    /// typing or with Ctrl / Alt / Super held. True when anything changed.
    pub fn gizmo_shortcuts_with(&mut self, ops: Option<&mut GizmoOp>, space: Option<&mut GizmoSpace>) -> bool {
        if self.want_text_input() || self.input.key_ctrl() || self.input.key_alt() || self.get_key_mods().has(ModFlags::SUPER) || self.is_gizmo_using() {
            return false;
        }
        let mut changed = false;
        if let Some(ops) = ops {
            let keys = [Key::W, Key::E, Key::R, Key::T];
            let modes = [GizmoOp::TRANSLATE, GizmoOp::ROTATE, GizmoOp::SCALE, GizmoOp::BOUNDS];
            for i in 0..4 {
                if self.is_key_pressed(keys[i]) && *ops != modes[i] {
                    *ops = modes[i];
                    changed = true;
                }
            }
        }
        if let Some(space) = space {
            if self.is_key_pressed(Key::X) {
                *space = if *space == GizmoSpace::Local { GizmoSpace::World } else { GizmoSpace::Local };
                changed = true;
            }
        }
        changed
    }
}

// ── View cube math ───────────────────────────────────────────────────────────

fn gz_quat_from_rows(r0: V3, r1: V3, r2: V3) -> GzQuat {
    let (m00, m01, m02, m10, m11, m12, m20, m21, m22) = (r0.x, r0.y, r0.z, r1.x, r1.y, r1.z, r2.x, r2.y, r2.z);
    let mut q = GzQuat::default();
    let tr = m00 + m11 + m22;
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        q.w = 0.25 * s;
        q.x = (m21 - m12) / s;
        q.y = (m02 - m20) / s;
        q.z = (m10 - m01) / s;
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        q.w = (m21 - m12) / s;
        q.x = 0.25 * s;
        q.y = (m01 + m10) / s;
        q.z = (m02 + m20) / s;
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        q.w = (m02 - m20) / s;
        q.x = (m01 + m10) / s;
        q.y = 0.25 * s;
        q.z = (m12 + m21) / s;
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        q.w = (m10 - m01) / s;
        q.x = (m02 + m20) / s;
        q.y = (m12 + m21) / s;
        q.z = 0.25 * s;
    }
    q
}

fn gz_quat_to_rows(q: &GzQuat) -> (V3, V3, V3) {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    (
        V3::new(1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)),
        V3::new(2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)),
        V3::new(2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)),
    )
}

fn gz_slerp(a: GzQuat, mut b: GzQuat, t: f32) -> GzQuat {
    let mut c = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
    if c < 0.0 {
        b = GzQuat { x: -b.x, y: -b.y, z: -b.z, w: -b.w };
        c = -c;
    }
    let (mut ka, mut kb) = (1.0 - t, t);
    if c < 0.9995 {
        let th = c.acos();
        let s = th.sin();
        ka = ((1.0 - t) * th).sin() / s;
        kb = (t * th).sin() / s;
    }
    let mut q = GzQuat { x: a.x * ka + b.x * kb, y: a.y * ka + b.y * kb, z: a.z * ka + b.z * kb, w: a.w * ka + b.w * kb };
    let l = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
    if l > 1e-9 {
        q.x /= l;
        q.y /= l;
        q.z /= l;
        q.w /= l;
    }
    q
}

/// A view matrix as the camera's three axes (the view's x, y and z in world space) and eye.
#[derive(Clone, Copy, Default)]
struct GzFrame {
    r: V3,
    u: V3,
    z: V3,
    eye: V3,
}

fn gz_frame_from_view(v: &[f32; 16]) -> GzFrame {
    let r = gz_norm_or(V3::new(v[0], v[4], v[8]), V3::new(1.0, 0.0, 0.0));
    let u = gz_norm_or(V3::new(v[1], v[5], v[9]), V3::new(0.0, 1.0, 0.0));
    let z = gz_norm_or(V3::new(v[2], v[6], v[10]), V3::new(0.0, 0.0, 1.0));
    let eye = -(r * v[12] + u * v[13] + z * v[14]);
    GzFrame { r, u, z, eye }
}

fn gz_view_from_frame(f: &GzFrame, v: &mut [f32; 16]) {
    for i in 0..3 {
        v[i * 4] = f.r.get(i);
        v[i * 4 + 1] = f.u.get(i);
        v[i * 4 + 2] = f.z.get(i);
        v[i * 4 + 3] = 0.0;
    }
    v[12] = -gz_dot(f.eye, f.r);
    v[13] = -gz_dot(f.eye, f.u);
    v[14] = -gz_dot(f.eye, f.z);
    v[15] = 1.0;
}

/// The frame that looks from `from` (a unit direction out of the pivot) back
/// at the pivot, with `up` kept upright (or, looking straight along it, the
/// world axis nearest the camera's current up).
fn gz_look_from(from: V3, world_up: V3, now: &GzFrame, fwd_sign: f32) -> GzFrame {
    let f = -from;
    let mut up = world_up;
    if gz_dot(from, world_up).abs() > 0.99 {
        let mut best = -2.0f32;
        for k in 0..3 {
            for s in [-1.0f32, 1.0] {
                let a = gz_basis(k) * s;
                if gz_dot(a, world_up).abs() > 0.5 { continue; }
                let d = gz_dot(a, now.u);
                if d > best {
                    best = d;
                    up = a;
                }
            }
        }
    }
    let z = f * fwd_sign;
    let u = gz_norm(up - f * gz_dot(up, f));
    GzFrame { r: gz_cross(u, z), u, z, eye: V3::default() }
}

// ── Public: matrix helpers ───────────────────────────────────────────────────

/// The identity matrix.
pub fn gizmo_identity() -> [f32; 16] { IDENTITY16 }
/// `a` first, then `b`.
pub fn gizmo_multiply(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] { gz_mul16(a, b) }
/// The inverse (computed in double), or None when singular.
pub fn gizmo_inverse(m: &[f32; 16]) -> Option<[f32; 16]> { gz_invert16(m) }

/// Translation, rotation (degrees; X, then Y, then Z) and scale to a matrix.
pub fn gizmo_compose(t: &[f32; 3], r_deg: &[f32; 3], s: &[f32; 3]) -> [f32; 16] {
    let mut out = IDENTITY16;
    let k = GZ_PI / 180.0;
    for (i, &si) in s.iter().enumerate() {
        // Each basis vector turned about X, then Y, then Z.
        let mut e = gz_basis(i);
        e = gz_rotate(e, V3::new(1.0, 0.0, 0.0), r_deg[0] * k);
        e = gz_rotate(e, V3::new(0.0, 1.0, 0.0), r_deg[1] * k);
        e = gz_rotate(e, V3::new(0.0, 0.0, 1.0), r_deg[2] * k);
        gz_set_row(&mut out, i, e * si);
    }
    gz_set_row(&mut out, 3, V3::new(t[0], t[1], t[2]));
    out
}

/// A matrix back to (translation, rotation in degrees, scale); a mirrored
/// matrix carries the mirror on X.
pub fn gizmo_decompose(m: &[f32; 16]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let mut r = [gz_row(m, 0), gz_row(m, 1), gz_row(m, 2)];
    let mut sc = [gz_len(r[0]), gz_len(r[1]), gz_len(r[2])];
    if gz_dot(gz_cross(r[0], r[1]), r[2]) < 0.0 { sc[0] = -sc[0]; } // mirrored: carry it on X
    for i in 0..3 { r[i] = if sc[i].abs() > 1e-12 { r[i] * (1.0 / sc[i]) } else { gz_basis(i) }; }
    // Rows are the turned basis vectors (X, then Y, then Z): r0.z = -sin(ry).
    let k = 180.0 / GZ_PI;
    let sy = gz_clamp(-r[0].z, -1.0, 1.0);
    let ry = sy.asin();
    let (rx, rz) = if sy.abs() < 0.99999 { (r[1].z.atan2(r[2].z), r[0].y.atan2(r[0].x)) } else { (0.0, (-r[1].x).atan2(r[1].y)) };
    // (+ 0.0 turns -0 into 0, so a readout never shows "-0.0".)
    let t = [m[12] + 0.0, m[13] + 0.0, m[14] + 0.0];
    (t, [rx * k + 0.0, ry * k + 0.0, rz * k + 0.0], sc)
}

/// A view matrix looking from `eye` at `target`.
pub fn gizmo_look_at(eye: &[f32; 3], target: &[f32; 3], up: &[f32; 3], right_handed: bool) -> [f32; 16] {
    let e = V3::new(eye[0], eye[1], eye[2]);
    let f = gz_norm_or(V3::new(target[0], target[1], target[2]) - e, V3::new(0.0, 0.0, -1.0));
    let u0 = V3::new(up[0], up[1], up[2]);
    let s = if right_handed { gz_norm(gz_cross(f, u0)) } else { gz_norm(gz_cross(u0, f)) };
    let u = if right_handed { gz_cross(s, f) } else { gz_cross(f, s) };
    let z = if right_handed { -f } else { f };
    let mut out = [0.0f32; 16];
    for i in 0..3 {
        out[i * 4] = s.get(i);
        out[i * 4 + 1] = u.get(i);
        out[i * 4 + 2] = z.get(i);
        out[i * 4 + 3] = 0.0;
    }
    out[12] = -gz_dot(s, e);
    out[13] = -gz_dot(u, e);
    out[14] = -gz_dot(z, e);
    out[15] = 1.0;
    out
}

/// A perspective projection (`zero_to_one_depth`: Direct3D / Vulkan depth range).
pub fn gizmo_perspective(fov_y_deg: f32, aspect: f32, n: f32, f: f32, right_handed: bool, zero_to_one: bool) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    let t = (fov_y_deg * GZ_PI / 360.0).tan();
    let sign = if right_handed { -1.0 } else { 1.0 };
    out[0] = 1.0 / (aspect * t);
    out[5] = 1.0 / t;
    out[11] = sign;
    if zero_to_one {
        out[10] = if right_handed { f / (n - f) } else { f / (f - n) };
        out[14] = -(f * n) / (f - n);
    } else {
        out[10] = if right_handed { -(f + n) / (f - n) } else { (f + n) / (f - n) };
        out[14] = -(2.0 * f * n) / (f - n);
    }
    out
}

/// An orthographic projection.
#[allow(clippy::too_many_arguments)]
pub fn gizmo_orthographic(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32, right_handed: bool, zero_to_one: bool) -> [f32; 16] {
    let mut out = IDENTITY16;
    out[0] = 2.0 / (r - l);
    out[5] = 2.0 / (t - b);
    out[12] = -(r + l) / (r - l);
    out[13] = -(t + b) / (t - b);
    let sign = if right_handed { -1.0 } else { 1.0 };
    if zero_to_one {
        out[10] = sign / (f - n);
        out[14] = -n / (f - n);
    } else {
        out[10] = sign * 2.0 / (f - n);
        out[14] = -(f + n) / (f - n);
    }
    out
}

/// Where a world point lands in a view rectangle; None when it is behind the camera.
pub fn gizmo_world_to_screen(view: &[f32; 16], projection: &[f32; 16], world: &[f32; 3], viewport_min: Vec2, viewport_max: Vec2) -> Option<Vec2> {
    let mut cam = GzCamera::default();
    cam.setup(view, projection, viewport_min, viewport_max);
    let mut s = Vec2::ZERO;
    if !cam.project(V3::new(world[0], world[1], world[2]), &mut s, None) { return None; }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::{Cond, WindowFlags};

    fn approx(a: f32, b: f32) -> bool { (a - b).abs() < 1e-3 }

    #[test]
    fn compose_decompose_round_trip() {
        let m = gizmo_compose(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0], &[2.0, 3.0, 4.0]);
        let (t, r, s) = gizmo_decompose(&m);
        assert!(approx(t[0], 1.0) && approx(t[1], 2.0) && approx(t[2], 3.0));
        assert!(approx(r[0], 10.0) && approx(r[1], 20.0) && approx(r[2], 30.0), "{r:?}");
        assert!(approx(s[0], 2.0) && approx(s[1], 3.0) && approx(s[2], 4.0));
        let inv = gizmo_inverse(&m).unwrap();
        let id = gizmo_multiply(&m, &inv);
        for i in 0..16 { assert!(approx(id[i], IDENTITY16[i]), "{id:?}"); }
        assert!(gizmo_inverse(&[0.0; 16]).is_none());
    }

    #[test]
    fn projection_and_world_to_screen() {
        let view = gizmo_look_at(&[0.0, 0.0, 5.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], true);
        let proj = gizmo_perspective(60.0, 1.0, 0.1, 100.0, true, false);
        let c = gizmo_world_to_screen(&view, &proj, &[0.0, 0.0, 0.0], Vec2::ZERO, Vec2::new(200.0, 200.0)).unwrap();
        assert!(approx(c.x, 100.0) && approx(c.y, 100.0), "{c:?}");
        let right = gizmo_world_to_screen(&view, &proj, &[1.0, 0.0, 0.0], Vec2::ZERO, Vec2::new(200.0, 200.0)).unwrap();
        assert!(right.x > 100.0);
        let up = gizmo_world_to_screen(&view, &proj, &[0.0, 1.0, 0.0], Vec2::ZERO, Vec2::new(200.0, 200.0)).unwrap();
        assert!(up.y < 100.0);
        assert!(gizmo_world_to_screen(&view, &proj, &[0.0, 0.0, 10.0], Vec2::ZERO, Vec2::new(200.0, 200.0)).is_none(), "behind the camera");
        let ortho = gizmo_orthographic(-1.0, 1.0, -1.0, 1.0, 0.1, 10.0, true, true);
        assert_eq!(ortho[0], 1.0);
    }

    #[test]
    fn dragging_the_x_arrow_moves_the_object() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let view = gizmo_look_at(&[0.0, 0.0, 10.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], true);
        let proj = gizmo_perspective(45.0, 1.0, 0.1, 100.0, true, false);
        let mut m = gizmo_identity();
        let opts = GizmoOptions { viewport_min: Vec2::new(0.0, 0.0), viewport_max: Vec2::new(400.0, 400.0), ..GizmoOptions::default() };
        let run = |ctx: &mut Context, m: &mut [f32; 16]| -> bool {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(400.0, 400.0));
            ctx.begin_with("scene", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE);
            let c = ctx.gizmo_with("obj", &view, &proj, m, GizmoOp::TRANSLATE_X, &opts);
            ctx.end();
            ctx.render();
            c
        };
        run(&mut ctx, &mut m);
        // A point on the X arrow's shaft, half-way along it.
        let base = gizmo_world_to_screen(&view, &proj, &[0.0, 0.0, 0.0], opts.viewport_min, opts.viewport_max).unwrap();
        let s = ctx.get_font_size() * 6.0;
        let grab = base + Vec2::new(s * 0.5, 0.0);
        ctx.feed_event(Event::make_mouse_move(grab.x, grab.y));
        run(&mut ctx, &mut m);
        assert!(ctx.is_gizmo_over());
        assert_eq!(ctx.get_gizmo_part(), GizmoPart::TranslateX);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        run(&mut ctx, &mut m);
        assert!(ctx.is_gizmo_drag_started() || ctx.is_gizmo_using());
        ctx.feed_event(Event::make_mouse_move(grab.x + 40.0, grab.y + 15.0));
        assert!(run(&mut ctx, &mut m));
        assert!(m[12] > 0.1, "moved along +X: {}", m[12]);
        assert_eq!(m[13], 0.0, "not along Y");
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        run(&mut ctx, &mut m);
        assert!(ctx.is_gizmo_drag_ended());
        let (before, after) = ctx.get_gizmo_drag_matrices();
        assert_eq!(before, IDENTITY16);
        assert_eq!(after, m);
    }

    #[test]
    fn toolbar_shortcuts_and_view_cube() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut ops = GizmoOp::TRANSLATE;
        let mut space = GizmoSpace::World;
        let mut snap = false;
        let mut view = gizmo_look_at(&[0.0, 0.0, 10.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], true);
        let proj = gizmo_perspective(45.0, 1.0, 0.1, 100.0, true, false);
        ctx.feed_event(Event::make_key(Key::E, true, ModFlags::NONE));
        ctx.new_frame();
        ctx.begin("tools");
        assert!(ctx.gizmo_shortcuts_with(Some(&mut ops), Some(&mut space)));
        assert_eq!(ops, GizmoOp::ROTATE);
        assert!(!ctx.gizmo_toolbar_with("tb", Some(&mut ops), Some(&mut space), Some(&mut snap), false));
        assert!(!ctx.view_cube("cube", &mut view, &proj, 10.0, Vec2::new(10.0, 300.0)));
        assert!(!ctx.view_cube_with("axes", &mut view, &proj, 10.0, Vec2::new(200.0, 300.0), 0.0, ViewCubeFlags::AXES));
        ctx.end();
        ctx.render();
        let q = gz_quat_from_rows(V3::new(1.0, 0.0, 0.0), V3::new(0.0, 1.0, 0.0), V3::new(0.0, 0.0, 1.0));
        let (r0, _, r2) = gz_quat_to_rows(&q);
        assert_eq!(r0, V3::new(1.0, 0.0, 0.0));
        assert_eq!(r2, V3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn gizmo_2d_on_a_canvas_moves_in_canvas_units() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut t = GizmoTransform2D { position: Vec2::new(100.0, 100.0), ..Default::default() };
        let canvas = CanvasView { offset: Vec2::ZERO, zoom: 2.0, origin: Vec2::new(0.0, 0.0) };
        let opts = GizmoOptions { viewport_min: Vec2::ZERO, viewport_max: Vec2::new(600.0, 500.0), ..GizmoOptions::default() };
        let run = |ctx: &mut Context, t: &mut GizmoTransform2D| -> bool {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(600.0, 500.0));
            ctx.begin_with("canvas2d", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE);
            let c = ctx.gizmo_2d_with("sprite", t, GizmoOp::TRANSLATE, Some(&canvas), &opts);
            ctx.end();
            ctx.render();
            c
        };
        run(&mut ctx, &mut t);
        // The centre dot at screen (200, 200): drag it by (20, 10) px = (10, 5) canvas units.
        ctx.feed_event(Event::make_mouse_move(200.0, 200.0));
        run(&mut ctx, &mut t);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        run(&mut ctx, &mut t);
        ctx.feed_event(Event::make_mouse_move(220.0, 210.0));
        assert!(run(&mut ctx, &mut t));
        assert!(approx(t.position.x, 110.0) && approx(t.position.y, 105.0), "{:?}", t.position);
        assert!(approx(t.scale.x, 1.0) && approx(t.scale.y, 1.0));
    }
}
