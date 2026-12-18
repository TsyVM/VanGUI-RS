//! Gizmo types and the screen-space 2D gizmo (port of `src/widgets/vg_gizmo.vg`
//! and `include/vangui/widgets/vg_gizmo.h`). The 3D transform gizmo, the view
//! cube, the toolbar and the matrix helpers are in [`crate::widgets::gizmo3d`].
//!
//! C++ → Rust: the mode-based overload `gizmo(id, VgGizmoMode, VgVec2*, ...)`
//! is [`Context::gizmo_screen`]; the matrix overload keeps the name
//! [`Context::gizmo`]. Matrices are `[f32; 16]` (translation in 12, 13, 14).
//! `VgGizmoOptions::draw_list` (a `VgDrawList*`) is an `Option<DrawTarget>`.

use crate::core::context::{Context, DrawTarget};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::maxf;
use crate::core::style_types::StyleColor;
use crate::core::types::{dot, length_sq, Color, Vec2};
use crate::effects::COLOR_AUTO;
use crate::vg_flags;
use crate::widgets::common::clampf_std;

/// What the screen gizmo edits (`VgGizmoMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GizmoMode {
    #[default]
    Translate,
    Rotate,
    Scale,
}

/// Axis of the screen gizmo (`VgGizmoAxis`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GizmoAxis {
    #[default]
    None,
    X,
    Y,
    Both,
}

impl GizmoAxis {
    fn from_i32(v: i32) -> GizmoAxis {
        match v {
            1 => GizmoAxis::X,
            2 => GizmoAxis::Y,
            3 => GizmoAxis::Both,
            _ => GizmoAxis::None,
        }
    }
}

/// Result of [`Context::gizmo_screen`] (`VgGizmoResult`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GizmoResult {
    pub hovered: bool,
    pub active: bool,
    pub changed: bool,
    pub axis: GizmoAxis,
}

/// Per-id screen gizmo state (`VgGizmoState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct GizmoState {
    pub last_frame: u64,
    /// 0 none, 1 X, 2 Y, 3 both.
    pub axis: i32,
    pub dragging: bool,
    pub start_mouse: Vec2,
    pub start_pos: Vec2,
    pub start_scale: Vec2,
    pub start_rot: f32,
    pub start_angle: f32,
    /// Kept from `VgGizmoState` (unused there too).
    #[allow(dead_code)]
    pub frame: u64,
}

impl Default for GizmoState {
    fn default() -> Self {
        GizmoState { last_frame: 0, axis: 0, dragging: false, start_mouse: Vec2::ZERO, start_pos: Vec2::ZERO, start_scale: Vec2::new(1.0, 1.0),
                     start_rot: 0.0, start_angle: 0.0, frame: 0 }
    }
}

impl crate::core::enhance::LastFrame for GizmoState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

vg_flags! {
    /// Which handles to show (`VgGizmoOp`). Combine freely.
    pub struct GizmoOp: u32 {
        const NONE = 0;
        const TRANSLATE_X = 1 << 0;
        const TRANSLATE_Y = 1 << 1;
        const TRANSLATE_Z = 1 << 2;
        /// The plane squares, named by the two axes they move along.
        const TRANSLATE_YZ = 1 << 3;
        const TRANSLATE_ZX = 1 << 4;
        const TRANSLATE_XY = 1 << 5;
        /// Centre dot: moves in the plane facing the camera.
        const TRANSLATE_SCREEN = 1 << 6;
        const ROTATE_X = 1 << 7;
        const ROTATE_Y = 1 << 8;
        const ROTATE_Z = 1 << 9;
        /// Outer ring: turns about the view direction.
        const ROTATE_SCREEN = 1 << 10;
        /// Inside the rings: a trackball.
        const ROTATE_FREE = 1 << 11;
        const SCALE_X = 1 << 12;
        const SCALE_Y = 1 << 13;
        const SCALE_Z = 1 << 14;
        const SCALE_UNIFORM = 1 << 15;
        /// Box handles; set [`GizmoOptions::bounds`].
        const BOUNDS = 1 << 16;
        const TRANSLATE_AXES = (1 << 0) | (1 << 1) | (1 << 2);
        const TRANSLATE_PLANES = (1 << 3) | (1 << 4) | (1 << 5);
        const TRANSLATE = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6);
        const ROTATE_AXES = (1 << 7) | (1 << 8) | (1 << 9);
        const ROTATE = (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11);
        const SCALE_AXES = (1 << 12) | (1 << 13) | (1 << 14);
        const SCALE = (1 << 12) | (1 << 13) | (1 << 14) | (1 << 15);
        const UNIVERSAL = 0xFFFF;
    }
}

/// One handle: what is under the pointer, or what is being dragged (`VgGizmoPart`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum GizmoPart {
    #[default]
    None = 0,
    TranslateX,
    TranslateY,
    TranslateZ,
    TranslateYZ,
    TranslateZX,
    TranslateXY,
    TranslateScreen,
    RotateX,
    RotateY,
    RotateZ,
    RotateScreen,
    RotateFree,
    ScaleX,
    ScaleY,
    ScaleZ,
    ScaleUniform,
    /// A corner of the box: scales along both of the face's axes.
    BoundsCorner,
    /// The middle of an edge: scales along one axis.
    BoundsEdge,
    Count,
}

impl GizmoPart {
    pub fn from_i32(v: i32) -> GizmoPart {
        const ALL: [GizmoPart; 20] = [
            GizmoPart::None, GizmoPart::TranslateX, GizmoPart::TranslateY, GizmoPart::TranslateZ, GizmoPart::TranslateYZ,
            GizmoPart::TranslateZX, GizmoPart::TranslateXY, GizmoPart::TranslateScreen, GizmoPart::RotateX, GizmoPart::RotateY,
            GizmoPart::RotateZ, GizmoPart::RotateScreen, GizmoPart::RotateFree, GizmoPart::ScaleX, GizmoPart::ScaleY,
            GizmoPart::ScaleZ, GizmoPart::ScaleUniform, GizmoPart::BoundsCorner, GizmoPart::BoundsEdge, GizmoPart::Count,
        ];
        if (0..20).contains(&v) { ALL[v as usize] } else { GizmoPart::None }
    }
}

/// Handle orientation (`VgGizmoSpace`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GizmoSpace {
    /// Handles line up with the world axes.
    #[default]
    World,
    /// Handles line up with the object's own axes (scaling always does).
    Local,
}

vg_flags! {
    /// Gizmo options (`VgGizmoFlags`).
    pub struct GizmoFlags: u32 {
        const NONE = 0;
        /// Arrows keep pointing along +axis even when it faces away.
        const NO_AXIS_FLIP = 1 << 0;
        /// No value label beside the pointer while dragging.
        const NO_READOUT = 1 << 1;
        /// Snap the change (distance, factor) instead of the result.
        const SNAP_RELATIVE = 1 << 2;
        /// Holding Ctrl doesn't flip snapping.
        const NO_SNAP_TOGGLE = 1 << 3;
        /// Hide the back halves of the rings rather than dim them.
        const HIDE_BACK = 1 << 4;
        /// The scene is drawn behind every window: draw into the background
        /// list and take the mouse only where no window is.
        const BACKGROUND = 1 << 5;
    }
}

/// Per-call settings (`VgGizmoOptions`). Defaults: world space, no
/// snapping, the current window's rectangle as the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoOptions {
    pub space: GizmoSpace,
    pub flags: GizmoFlags,
    /// Ctrl held flips this for the drag.
    pub snap: bool,
    /// Grid step per axis.
    pub snap_translate: [f32; 3],
    /// Degrees.
    pub snap_rotate: f32,
    /// Axis length (the matrix row's length) steps.
    pub snap_scale: f32,
    /// Box size steps, in world units.
    pub snap_bounds: [f32; 3],
    /// Local box for [`GizmoOp::BOUNDS`]: min xyz, max xyz.
    pub bounds: [f32; 6],
    /// Where the scene is on screen; min == max = the current window (or the display with BACKGROUND).
    pub viewport_min: Vec2,
    pub viewport_max: Vec2,
    /// Handle length in pixels (0 = style).
    pub size: f32,
    /// None = the window's list (the background list with BACKGROUND).
    pub draw_list: Option<DrawTarget>,
}

impl Default for GizmoOptions {
    fn default() -> Self {
        GizmoOptions {
            space: GizmoSpace::World,
            flags: GizmoFlags::NONE,
            snap: false,
            snap_translate: [1.0; 3],
            snap_rotate: 15.0,
            snap_scale: 0.1,
            snap_bounds: [1.0; 3],
            bounds: [-0.5, -0.5, -0.5, 0.5, 0.5, 0.5],
            viewport_min: Vec2::ZERO,
            viewport_max: Vec2::ZERO,
            size: 0.0,
            draw_list: None,
        }
    }
}

impl GizmoOptions {
    pub fn set_viewport(&mut self, min: Vec2, max: Vec2) {
        self.viewport_min = min;
        self.viewport_max = max;
    }
    pub fn set_bounds(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.bounds[..3].copy_from_slice(&min);
        self.bounds[3..].copy_from_slice(&max);
    }
}

/// Colours and sizes shared by every gizmo of a context (`VgGizmoStyle`);
/// [`Context::get_gizmo_style`] to change them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoStyle {
    pub axis_color: [Color; 3],
    /// Centre dot, view ring, trackball ([`COLOR_AUTO`] = the text colour).
    pub screen_color: Color,
    /// The handle being dragged (hover eases toward it).
    pub active_color: Color,
    /// The bounds box ([`COLOR_AUTO`] = the text colour).
    pub bounds_color: Color,
    pub readout_text: Color,
    pub readout_bg: Color,
    /// Handle length in pixels; 0 = 6 font heights.
    pub size: f32,
    /// Lines and rings.
    pub thickness: f32,
    /// Added to the hovered handle.
    pub hover_thickness: f32,
    /// Arrow head length in pixels (width 0.8 of it).
    pub arrow_size: f32,
    /// Scale handle box.
    pub box_size: f32,
    /// Centre dot.
    pub dot_radius: f32,
    /// How far from a line or ring still grabs it.
    pub hit_radius: f32,
    /// Handles grow by this for touch input ...
    pub touch_scale: f32,
    /// ... and their hit areas by this.
    pub touch_hit_scale: f32,
    /// Plane squares' fill.
    pub plane_alpha: f32,
    /// Back halves of rings.
    pub hidden_alpha: f32,
    pub ring_segments: i32,
}

impl Default for GizmoStyle {
    fn default() -> Self {
        GizmoStyle {
            axis_color: [Color::rgba(232, 64, 84, 255), Color::rgba(128, 204, 48, 255), Color::rgba(52, 132, 244, 255)],
            screen_color: COLOR_AUTO,
            active_color: Color::rgba(255, 204, 48, 255),
            bounds_color: COLOR_AUTO,
            readout_text: Color::rgba(255, 255, 255, 255),
            readout_bg: Color::rgba(16, 18, 24, 216),
            size: 0.0,
            thickness: 2.5,
            hover_thickness: 1.5,
            arrow_size: 11.0,
            box_size: 9.0,
            dot_radius: 6.5,
            hit_radius: 7.0,
            touch_scale: 1.3,
            touch_hit_scale: 2.2,
            plane_alpha: 0.35,
            hidden_alpha: 0.28,
            ring_segments: 72,
        }
    }
}

/// A matrix as a value, for capturing in closures and storing in undo steps (`VgGizmoMatrix`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoMatrix {
    pub m: [f32; 16],
}

impl Default for GizmoMatrix {
    fn default() -> Self { GizmoMatrix { m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] } }
}

/// A 2D transform for sprites, UV islands and shapes on a canvas (`VgGizmoTransform2D`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoTransform2D {
    pub position: Vec2,
    /// Radians, clockwise from +X (y down), like the draw list's arcs.
    pub rotation: f32,
    pub scale: Vec2,
}

impl Default for GizmoTransform2D {
    fn default() -> Self { GizmoTransform2D { position: Vec2::ZERO, rotation: 0.0, scale: Vec2::new(1.0, 1.0) } }
}

vg_flags! {
    /// View cube options (`VgViewCubeFlags`).
    pub struct ViewCubeFlags: u32 {
        const NONE = 0;
        /// An axis compass (a ball per axis end) instead of a cube.
        const AXES = 1 << 0;
        /// Z is up (Y is up otherwise): which faces read TOP and FRONT.
        const Z_UP = 1 << 1;
        /// Dragging the cube doesn't orbit.
        const NO_DRAG = 1 << 2;
    }
}

const GIZMO_PI: f32 = std::f32::consts::PI;

fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = length_sq(ab);
    if len2 <= 1e-6 { return length_sq(p - a).sqrt(); }
    let t = clampf_std(dot(p - a, ab) / len2, 0.0, 1.0);
    length_sq(p - (a + ab * t)).sqrt()
}

fn axis_color(axis: GizmoAxis, hot: bool) -> Color {
    if hot { return Color::from_float(0.98, 0.82, 0.25, 1.0); }
    if axis == GizmoAxis::Y { Color::from_float(0.36, 0.80, 0.42, 1.0) } else { Color::from_float(0.91, 0.32, 0.27, 1.0) }
}

impl Context {
    /// Screen-space gizmo at `position` (C++ `gizmo(id, VgGizmoMode, ...)`):
    /// X red, Y green. Shift drags finely; `snap` uses an 8 px grid, 15° and
    /// 0.1 scale steps. size < 24 is raised to 24 (C++ default 84).
    pub fn gizmo_screen(&mut self, id: &str, mode: GizmoMode, position: &mut Vec2, rotation: Option<&mut f32>, scale: Option<&mut Vec2>,
                        size: f32, snap: bool) -> GizmoResult {
        let mut result = GizmoResult::default();
        let Some(win) = self.current_window_for_items() else { return result };
        let size = maxf(size, 24.0);
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let mut state = {
            let s = self.enh().gizmos.entry(key).or_default();
            s.last_frame = frame;
            *s
        };
        let mouse = self.input.mouse_pos;
        let center = *position;
        let hovered_window = self.hovered_window == Some(win);

        let mut hover_axis = GizmoAxis::None;
        if hovered_window && length_sq(mouse - center) <= (size * 1.5) * (size * 1.5) {
            if mode == GizmoMode::Rotate {
                let r = length_sq(mouse - center).sqrt();
                if (r - size).abs() <= 7.0 { hover_axis = GizmoAxis::Both; }
            } else {
                let hx = distance_to_segment(mouse, center, center + Vec2::new(size, 0.0)) <= 7.0;
                let hy = distance_to_segment(mouse, center, center + Vec2::new(0.0, -size)) <= 7.0;
                if hx && hy {
                    hover_axis = if length_sq(mouse - center) < 100.0 { GizmoAxis::Both } else { GizmoAxis::X };
                } else if hx {
                    hover_axis = GizmoAxis::X;
                } else if hy {
                    hover_axis = GizmoAxis::Y;
                }
            }
        }
        result.hovered = hover_axis != GizmoAxis::None;

        let lmb_clicked = self.input.is_mouse_clicked(MouseButton::Left);
        let lmb_down = self.input.is_mouse_down(MouseButton::Left);
        if lmb_clicked && result.hovered {
            state.dragging = true;
            state.axis = hover_axis as i32;
            state.start_mouse = mouse;
            state.start_pos = *position;
            if let Some(s) = scale.as_deref() { state.start_scale = *s; }
            if let Some(r) = rotation.as_deref() { state.start_rot = *r; }
            state.start_angle = (mouse.y - center.y).atan2(mouse.x - center.x);
        }
        if state.dragging && !lmb_down {
            state.dragging = false;
            state.axis = 0;
        }

        let mut changed = false;
        let mut rotation = rotation;
        if state.dragging {
            let axis = GizmoAxis::from_i32(state.axis);
            let delta = mouse - state.start_mouse;
            let fine = if self.input.key_shift() { 0.1 } else { 1.0 };
            match mode {
                GizmoMode::Translate => {
                    let mut pos = state.start_pos;
                    if axis == GizmoAxis::X || axis == GizmoAxis::Both { pos.x += delta.x * fine; }
                    if axis == GizmoAxis::Y || axis == GizmoAxis::Both { pos.y += delta.y * fine; }
                    if snap {
                        pos.x = (pos.x / 8.0).round() * 8.0;
                        pos.y = (pos.y / 8.0).round() * 8.0;
                    }
                    if pos != *position {
                        *position = pos;
                        changed = true;
                    }
                }
                GizmoMode::Rotate => {
                    if let Some(r) = rotation.as_deref_mut() {
                        let angle = (mouse.y - center.y).atan2(mouse.x - center.x);
                        let mut rot = state.start_rot + (angle - state.start_angle) * fine;
                        if snap { rot = (rot / (GIZMO_PI / 12.0)).round() * (GIZMO_PI / 12.0); }
                        if rot != *r {
                            *r = rot;
                            changed = true;
                        }
                    }
                }
                GizmoMode::Scale => {
                    if let Some(sc) = scale {
                        let mut s = state.start_scale;
                        if axis == GizmoAxis::X || axis == GizmoAxis::Both { s.x = maxf(0.01, state.start_scale.x * (1.0 + (delta.x * fine) / size)); }
                        if axis == GizmoAxis::Y || axis == GizmoAxis::Both { s.y = maxf(0.01, state.start_scale.y * (1.0 + (delta.y * fine) / size)); }
                        if snap {
                            s.x = (s.x * 10.0).round() / 10.0;
                            s.y = (s.y * 10.0).round() / 10.0;
                        }
                        if s != *sc {
                            *sc = s;
                            changed = true;
                        }
                    }
                }
            }
        }

        result.active = state.dragging;
        result.changed = changed;
        result.axis = if state.dragging { GizmoAxis::from_i32(state.axis) } else { hover_axis };
        *self.enh().gizmos.entry(key).or_default() = state;

        // ---- Draw ----
        let t = DrawTarget::Window(win);
        let hot_x = result.axis == GizmoAxis::X || result.axis == GizmoAxis::Both;
        let hot_y = result.axis == GizmoAxis::Y || result.axis == GizmoAxis::Both;
        let radius = maxf(3.0, self.style.frame_height * 0.12);
        let grab = self.style_color(StyleColor::SliderGrab, 0.95);
        let text = self.style_color(StyleColor::Text, 1.0);
        let gold = Color::from_float(0.98, 0.82, 0.25, 1.0);
        let dl = self.dl(t);
        dl.push_clip_rect_full_screen();
        if mode == GizmoMode::Rotate {
            let ring = if state.dragging { gold } else { grab };
            dl.add_circle_with(center, size, ring, 0, if state.dragging { 3.0 } else { 2.0 });
            if let Some(r) = rotation.as_deref() {
                let a = *r;
                dl.add_line_with(center, center + Vec2::new(a.cos(), a.sin()) * size, ring, 2.0);
                dl.add_circle_filled(center + Vec2::new(a.cos(), a.sin()) * size, radius, gold);
            }
            dl.add_circle_filled(center, radius * 0.8, text);
        } else {
            let ex = center + Vec2::new(size, 0.0);
            let ey = center + Vec2::new(0.0, -size);
            dl.add_line_with(center, ex, axis_color(GizmoAxis::X, hot_x && result.active), 2.5);
            dl.add_line_with(center, ey, axis_color(GizmoAxis::Y, hot_y && result.active), 2.5);
            if mode == GizmoMode::Translate {
                dl.add_triangle_filled(ex, ex - Vec2::new(10.0, 6.0), ex - Vec2::new(10.0, -6.0), axis_color(GizmoAxis::X, hot_x));
                dl.add_triangle_filled(ey, ey + Vec2::new(6.0, 10.0), ey + Vec2::new(-6.0, 10.0), axis_color(GizmoAxis::Y, hot_y));
            } else {
                dl.add_rect_filled(ex - Vec2::new(6.0, 6.0), ex + Vec2::new(6.0, 6.0), axis_color(GizmoAxis::X, hot_x));
                dl.add_rect_filled(ey - Vec2::new(6.0, 6.0), ey + Vec2::new(6.0, 6.0), axis_color(GizmoAxis::Y, hot_y));
            }
            dl.add_circle_filled(center, radius, text);
        }
        dl.pop_clip_rect();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    fn frame(ctx: &mut Context, pos: &mut Vec2) -> GizmoResult {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 400.0));
        ctx.begin("g2");
        let r = ctx.gizmo_screen("move", GizmoMode::Translate, pos, None, None, 84.0, false);
        ctx.end();
        ctx.render();
        r
    }

    #[test]
    fn screen_gizmo_drags_along_x() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut pos = Vec2::new(150.0, 200.0);
        frame(&mut ctx, &mut pos);
        ctx.feed_event(Event::make_mouse_move(200.0, 200.0));
        assert_eq!(frame(&mut ctx, &mut pos).axis, GizmoAxis::X);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, &mut pos);
        ctx.feed_event(Event::make_mouse_move(230.0, 260.0));
        let r = frame(&mut ctx, &mut pos);
        assert!(r.active && r.changed);
        assert_eq!(pos, Vec2::new(180.0, 200.0), "only X moves");
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        assert!(!frame(&mut ctx, &mut pos).active);
        assert_eq!(GizmoPart::from_i32(17), GizmoPart::BoundsCorner);
        assert_eq!(GizmoOp::UNIVERSAL, GizmoOp::TRANSLATE | GizmoOp::ROTATE | GizmoOp::SCALE);
    }
}
