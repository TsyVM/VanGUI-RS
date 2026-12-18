//! Visual effects (port of `src/effects/vg_effects.vg`, `vg_effects_state.h`
//! and `include/vangui/draw/vg_effects.h`): drop shadows, glows, gradients,
//! glass panels, ripples, badges and other polish; the draw-list effects
//! (opacity groups, transforms, Gaussian shadows, gradient fills, clip shapes,
//! shimmer, blur hooks) are in [`draw`].
//!
//! Functions that draw into a list the caller holds take `&mut DrawList`;
//! the ones that need the context (style colours for "auto" colours, the
//! current font, time, per-ID ripple state) are `Context` methods taking a
//! [`DrawTarget`]. A transparent colour means "auto" as in C++ (`k_color_auto`).

pub mod draw;

use std::collections::HashMap;

pub use draw::{
    draw_backdrop_blur_quality, draw_glow_rect, draw_inner_shadow_rect, draw_shadow_circle, draw_shadow_rect, fill_circle_gradient,
    fill_convex_gradient, fill_rect_gradient, gradient_color_at, scale_vertex_alpha, tint_vertices, transform_vertices, BlurHandler,
    FillStop, Gradient, GradientKind, Shadow, Transform,
};

use crate::anim::easing::{ease_value, EaseType};
use crate::core::context::{Context, DrawTarget};
use crate::core::math::{clampf, maxf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Vec2};
use crate::draw::draw_list::{DrawFlags, DrawList};

/// "Auto" colour: the function picks a style colour.
pub const COLOR_AUTO: Color = Color(0);

/// One material ripple (`VgRipple`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ripple {
    pub center: Vec2,
    pub radius: f32,
    pub max_radius: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub color: Color,
    pub active: bool,
    pub last_frame: u64,
}

/// Per-context state of the effects module (`VgEffectsState`).
#[derive(Default)]
pub(crate) struct EffectsState {
    pub ripples: HashMap<u64, Ripple>,
    pub groups: Vec<draw::EffectsGroup>,
    pub clips: Vec<draw::EffectsClip>,
    /// Groups/clips reset when a frame ends unbalanced.
    pub stack_frame: u64,
    pub blur_handler: Option<BlurHandler>,
}

/// Multi-layer soft drop shadow (a transparent `color` means black at 80).
pub fn draw_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, radius: f32, offset: Vec2, rounding: f32) {
    let color = if color.a() == 0 { Color::rgba(0, 0, 0, 80) } else { color };
    let radius = clampf(radius, 0.0, 256.0);
    // Multi-layer shadow for soft appearance
    let layers = core::cmp::max(1, (radius / 2.0) as i32);
    let step = radius / layers as f32;
    let mut i = layers;
    while i >= 1 {
        let expand = step * i as f32;
        let alpha_factor = 1.0 - i as f32 / (layers + 1) as f32;
        let layer_col = Color::rgba(color.r(), color.g(), color.b(), (color.a() as f32 * alpha_factor * alpha_factor) as u8);
        let smin = Vec2::new(min.x - expand + offset.x, min.y - expand + offset.y);
        let smax = Vec2::new(max.x + expand + offset.x, max.y + expand + offset.y);
        dl.add_rect_filled_with(smin, smax, layer_col, rounding + expand * 0.5, DrawFlags::NONE);
        i -= 1;
    }
}

/// Drop shadow with the default settings.
pub fn draw_drop_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32) {
    draw_shadow(dl, min, max, Color::rgba(0, 0, 0, 60), 12.0, Vec2::new(0.0, 4.0), rounding);
}

/// Inset shadow inside a rectangle (a transparent `color` means black at 90).
pub fn draw_inner_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32) {
    let color = if color.a() == 0 { Color::rgba(0, 0, 0, 90) } else { color };
    let thickness = clampf(thickness, 0.0, 128.0);
    let layers = core::cmp::max(1, (thickness / 2.0) as i32);
    for i in 0..layers {
        let inset = i as f32 * (thickness / layers as f32);
        let alpha_factor = 1.0 - i as f32 / layers as f32;
        let layer_col = Color::rgba(color.r(), color.g(), color.b(), (color.a() as f32 * alpha_factor) as u8);
        dl.add_rect_with(Vec2::new(min.x + inset, min.y + inset), Vec2::new(max.x - inset, max.y - inset), layer_col,
                    maxf(0.0, rounding - inset), 1.0, DrawFlags::NONE);
    }
}

/// Glow layers around a rectangle in an explicit colour.
pub fn draw_glow_with(dl: &mut DrawList, min: Vec2, max: Vec2, glow_color: Color, intensity: f32, rounding: f32) {
    let layers = (intensity as i32).clamp(0, 64);
    let mut i = layers;
    while i >= 1 {
        let expand = i as f32 * 2.0;
        let alpha = glow_color.a() as f32 * (1.0 - i as f32 / (layers + 1) as f32) * 0.3;
        let col = Color::rgba(glow_color.r(), glow_color.g(), glow_color.b(), alpha as u8);
        dl.add_rect_filled_with(Vec2::new(min.x - expand, min.y - expand), Vec2::new(max.x + expand, max.y + expand), col,
                           rounding + expand * 0.3, DrawFlags::NONE);
        i -= 1;
    }
}

/// Vertical gradient.
pub fn draw_gradient_v(dl: &mut DrawList, min: Vec2, max: Vec2, top: Color, bottom: Color) {
    dl.add_rect_filled_multicolor(min, max, top, top, bottom, bottom);
}

/// Horizontal gradient.
pub fn draw_gradient_h(dl: &mut DrawList, min: Vec2, max: Vec2, left: Color, right: Color) {
    dl.add_rect_filled_multicolor(min, max, left, right, right, left);
}

/// Four-corner gradient.
pub fn draw_gradient_quad(dl: &mut DrawList, min: Vec2, max: Vec2, tl: Color, tr: Color, br: Color, bl: Color) {
    dl.add_rect_filled_multicolor(min, max, tl, tr, br, bl);
}

/// Blur what is already drawn behind [min, max] and tint it. Renderers without
/// blur support draw only the tint. (1.x DrawBackdropBlur.)
pub fn draw_backdrop_blur(dl: &mut DrawList, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32) {
    dl.add_backdrop_blur_with(min, max, radius, rounding, tint, saturation);
}

/// Frosted glass: blurs what is behind the panel and lays a translucent tint
/// and edge on top (a transparent `tint` means white).
pub fn draw_glass_panel(dl: &mut DrawList, min: Vec2, max: Vec2, tint: Color, rounding: f32, opacity: f32, blur_radius: f32) {
    let tint = if tint.a() == 0 { Color::rgba(255, 255, 255, 255) } else { tint };
    let opacity = if opacity.is_finite() { opacity.clamp(0.0, 1.0) } else { 0.35 };
    if blur_radius.is_finite() && blur_radius > 0.0 { dl.add_backdrop_blur_with(min, max, blur_radius, rounding, Color::rgba(0, 0, 0, 0), 1.0); }
    // Base glass fill (semi-transparent)
    let glass = Color::rgba(tint.r(), tint.g(), tint.b(), (opacity * 255.0) as u8);
    dl.add_rect_filled_with(min, max, glass, rounding, DrawFlags::NONE);
    // Top highlight edge
    let highlight = Color::rgba(255, 255, 255, (opacity * 40.0) as u8);
    dl.add_line(Vec2::new(min.x + rounding, min.y + 1.0), Vec2::new(max.x - rounding, min.y + 1.0), highlight);
    // Bottom edge shadow
    let edge_shadow = Color::rgba(0, 0, 0, (opacity * 30.0) as u8);
    dl.add_line(Vec2::new(min.x + rounding, max.y - 1.0), Vec2::new(max.x - rounding, max.y - 1.0), edge_shadow);
    // Border
    let border = Color::rgba(255, 255, 255, (opacity * 20.0) as u8);
    dl.add_rect_with(min, max, border, rounding, 1.0, DrawFlags::NONE);
}

/// Underline / highlight bar in an explicit colour.
pub fn draw_underline_with(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32) {
    let y = max.y - thickness;
    dl.add_rect_filled_with(Vec2::new(min.x, y), Vec2::new(max.x, max.y), color, rounding, DrawFlags::NONE);
}

/// Dashed rectangle in an explicit colour.
pub fn draw_rect_dashed_with(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, dash_length: f32, gap_length: f32) {
    let dash_length = dash_length.max(0.5);
    let gap_length = gap_length.max(0.0);
    // Top edge
    let mut x = min.x;
    while x < max.x {
        let end_x = (x + dash_length).min(max.x);
        dl.add_line_with(Vec2::new(x, min.y), Vec2::new(end_x, min.y), color, thickness);
        x += dash_length + gap_length;
    }
    // Right edge
    let mut y = min.y;
    while y < max.y {
        let end_y = (y + dash_length).min(max.y);
        dl.add_line_with(Vec2::new(max.x, y), Vec2::new(max.x, end_y), color, thickness);
        y += dash_length + gap_length;
    }
    // Bottom edge
    let mut x = max.x;
    while x > min.x {
        let end_x = (x - dash_length).max(min.x);
        dl.add_line_with(Vec2::new(x, max.y), Vec2::new(end_x, max.y), color, thickness);
        x -= dash_length + gap_length;
    }
    // Left edge
    let mut y = max.y;
    while y > min.y {
        let end_y = (y - dash_length).max(min.y);
        dl.add_line_with(Vec2::new(min.x, y), Vec2::new(min.x, end_y), color, thickness);
        y -= dash_length + gap_length;
    }
}

impl Context {
    /// The effects state, created on first use; groups and clips left open
    /// by an earlier frame are dropped (`effects_state`).
    pub(crate) fn effects_state(&mut self) -> &mut EffectsState {
        let frame = self.frame_count;
        let st = self.effects.get_or_insert_with(|| Box::new(EffectsState { stack_frame: u64::MAX, ..Default::default() }));
        if st.stack_frame != frame {
            // pushes left open last frame point at reset lists
            st.stack_frame = frame;
            st.groups.clear();
            st.clips.clear();
        }
        st
    }

    /// Glow around a rectangle (`COLOR_AUTO` = the hovered-button colour).
    ///
    /// Uses `color = Color(0)`, `intensity = 8.0`, `rounding = 0.0`; [`draw_glow_with`](Self::draw_glow_with) takes every argument.
    pub fn draw_glow(&mut self, target: DrawTarget, min: Vec2, max: Vec2) { self.draw_glow_with(target, min, max, Color(0), 8.0, 0.0) }
    /// [`draw_glow`](Self::draw_glow) with every argument.
    ///
    /// Glow around a rectangle (`COLOR_AUTO` = the hovered-button colour).
    pub fn draw_glow_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, color: Color, intensity: f32, rounding: f32) {
        let c = if color.a() == 0 { self.style_color(StyleColor::ButtonHovered, 1.0) } else { color };
        draw_glow_with(self.dl(target), min, max, c, intensity, rounding);
    }

    /// Starts a ripple for `id` (material design style).
    ///
    /// Uses `duration = 0.4`; [`trigger_ripple_with`](Self::trigger_ripple_with) takes every argument.
    pub fn trigger_ripple(&mut self, id: Id, center: Vec2, max_radius: f32, color: Color) { self.trigger_ripple_with(id, center, max_radius, color, 0.4) }
    /// [`trigger_ripple`](Self::trigger_ripple) with every argument.
    ///
    /// Starts a ripple for `id` (material design style).
    pub fn trigger_ripple_with(&mut self, id: Id, center: Vec2, max_radius: f32, color: Color, duration: f32) {
        let rip = Ripple { center, radius: 0.0, max_radius, elapsed: 0.0, duration: duration.max(0.001), color, active: true, last_frame: u64::MAX };
        self.effects_state().ripples.insert(id.0, rip);
    }

    /// Draws (and advances, once per frame) the ripple of `id`.
    pub fn draw_ripple(&mut self, target: DrawTarget, id: Id) {
        let (frame, dt) = (self.frame_count, self.delta_time);
        let st = self.effects_state();
        let Some(rip) = st.ripples.get_mut(&id.0) else { return };
        if !rip.active { return; }
        // Advance once per frame even if drawn several times in a frame.
        if rip.last_frame != frame {
            rip.last_frame = frame;
            rip.elapsed += dt;
        }
        let t = clampf(rip.elapsed / rip.duration, 0.0, 1.0);
        let eased_t = ease_value(EaseType::OutCubic, t);
        rip.radius = rip.max_radius * eased_t;
        let alpha_factor = 1.0 - t; // fade out as it expands
        let col = Color::rgba(rip.color.r(), rip.color.g(), rip.color.b(), (rip.color.a() as f32 * alpha_factor) as u8);
        let (c, r) = (rip.center, rip.radius);
        if t >= 1.0 {
            rip.active = false;
            st.ripples.remove(&id.0);
        }
        self.dl(target).add_circle_filled_with(c, r, col, 32);
    }

    /// Pulsing value between `min_val` and `max_val`, `speed` cycles per second.
    ///
    /// Uses `speed = 1.0`, `min_val = 0.0`, `max_val = 1.0`; [`pulse_with`](Self::pulse_with) takes every argument.
    pub fn pulse(&self) -> f32 { self.pulse_with(1.0, 0.0, 1.0) }
    /// [`pulse`](Self::pulse) with every argument.
    ///
    /// Pulsing value between `min_val` and `max_val`, `speed` cycles per second.
    pub fn pulse_with(&self, speed: f32, min_val: f32, max_val: f32) -> f32 {
        let time = self.time as f32;
        let t = 0.5 + 0.5 * (time * speed * crate::core::math::TWO_PI).sin();
        min_val + t * (max_val - min_val)
    }

    /// Badge / notification dot with optional centred text (`COLOR_AUTO` = red).
    ///
    /// Uses `text = None`; [`draw_badge_with`](Self::draw_badge_with) takes every argument.
    pub fn draw_badge(&mut self, target: DrawTarget, pos: Vec2, size: f32, color: Color) { self.draw_badge_with(target, pos, size, color, None) }
    /// [`draw_badge`](Self::draw_badge) with every argument.
    ///
    /// Badge / notification dot with optional centred text (`COLOR_AUTO` = red).
    pub fn draw_badge_with(&mut self, target: DrawTarget, pos: Vec2, size: f32, color: Color, text: Option<&str>) {
        let color = if color.a() == 0 { Color::rgba(220, 60, 60, 255) } else { color };
        let radius = (size * 0.5).max(1.0);
        self.dl(target).add_circle_filled(pos, radius, color);
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            let ts = self.calc_text_size_with(text, false, 0.0);
            self.dl_text(target, Vec2::new(pos.x - ts.x * 0.5, pos.y - ts.y * 0.5), Color::rgba(255, 255, 255, 255), text.as_bytes(), 0.0);
        }
    }

    /// Underline / highlight bar (`COLOR_AUTO` = the check-mark colour).
    ///
    /// Uses `color = Color(0)`, `thickness = 2.0`, `rounding = 0.0`; [`draw_underline_with`](Self::draw_underline_with) takes every argument.
    pub fn draw_underline(&mut self, target: DrawTarget, min: Vec2, max: Vec2) { self.draw_underline_with(target, min, max, Color(0), 2.0, 0.0) }
    /// [`draw_underline`](Self::draw_underline) with every argument.
    ///
    /// Underline / highlight bar (`COLOR_AUTO` = the check-mark colour).
    pub fn draw_underline_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32) {
        let c = if color.a() == 0 { self.style_color(StyleColor::CheckMark, 1.0) } else { color };
        draw_underline_with(self.dl(target), min, max, c, thickness, rounding);
    }

    /// Dashed rectangle (`COLOR_AUTO` = the border colour).
    ///
    /// Uses `color = Color(0)`, `thickness = 1.0`, `dash_length = 4.0`, `gap_length = 3.0`; [`draw_rect_dashed_with`](Self::draw_rect_dashed_with) takes every argument.
    pub fn draw_rect_dashed(&mut self, target: DrawTarget, min: Vec2, max: Vec2) { self.draw_rect_dashed_with(target, min, max, Color(0), 1.0, 4.0, 3.0) }
    /// [`draw_rect_dashed`](Self::draw_rect_dashed) with every argument.
    ///
    /// Dashed rectangle (`COLOR_AUTO` = the border colour).
    pub fn draw_rect_dashed_with(&mut self, target: DrawTarget, min: Vec2, max: Vec2, color: Color, thickness: f32, dash_length: f32, gap_length: f32) {
        let c = if color.a() == 0 { self.style_color(StyleColor::Border, 1.0) } else { color };
        draw_rect_dashed_with(self.dl(target), min, max, c, thickness, dash_length, gap_length);
    }

    /// Drops every ripple.
    pub fn effects_clear_all(&mut self) { self.effects_state().ripples.clear(); }
}
