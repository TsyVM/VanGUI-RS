//! The Enhancement Suite gallery (port of `src/app/vg_gallery.vg` and
//! `include/vangui/app/vg_gallery.h`, the 1.x vangui_gallery): every loading
//! indicator, the motion helpers, the draw-list effects, the vector strokes,
//! the icon set, the feedback widgets, the everyday extras, the touch widgets
//! and the gizmos, live, next to the knobs that drive them. Each section
//! draws into the current window; [`Context::show_enhance_gallery`] puts them
//! all in one window with tabs. The gallery's own values are per context.

use crate::anim::motion::{ease, easing_name, AnimParams, Easing, Loop, SpringParams, TransitionParams};
use crate::app::banners::BannerType;
use crate::core::context::{Context, DrawTarget};
use crate::core::enhance::text_contains_ci;
use crate::core::flags::{ChildFlags, WindowFlags};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, TextureId, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::draw::icon_set::{Icon, IconMorph, IconMotion, IconParams, IconStyle};
use crate::draw::vector::{glow_path, stroke_dashed, stroke_fillet, stroke_path, Stroke, VectorCap, VectorJoin};
use crate::effects::draw::{fill_circle_gradient, fill_rect_gradient, Gradient, Shadow};
use crate::effects::COLOR_AUTO;
use crate::util::objects::stagger_delay;
use crate::widgets::extras_1x::Tags;
use crate::widgets::gizmo::{GizmoOp, GizmoOptions, GizmoSpace, GizmoTransform2D};
use crate::widgets::gizmo3d::{gizmo_identity, gizmo_look_at, gizmo_perspective};
use crate::widgets::loading::BusyState;
use crate::widgets::touch::{CanvasView, Swipe, SwipeAction};
use crate::Cond;

/// A gallery section (`VgGallerySection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GallerySection {
    /// Spinners, progress, status, skeletons, overlay.
    Loading = 0,
    /// Presence, springs, easing curves, transitions, stagger.
    Motion,
    /// Shadows, glow, gradients, opacity, clips, shimmer, backdrop blur.
    Effects,
    /// Caps and joins, fillets, dashes, draw-on, glow.
    Vector,
    /// The set, styles, buttons, morphs, motion.
    Icons,
    /// Toasts, snackbars, banners, toggles, ripples, reorder.
    Feedback,
    /// Small widgets, rolling numbers, cached regions.
    Everyday,
    /// Pull to refresh, swipe rows, long press, pan / zoom canvas.
    Touch,
    /// 3D and 2D transform handles, toolbar.
    Gizmo,
    Count,
}

const SECTIONS: [GallerySection; 9] = [
    GallerySection::Loading,
    GallerySection::Motion,
    GallerySection::Effects,
    GallerySection::Vector,
    GallerySection::Icons,
    GallerySection::Feedback,
    GallerySection::Everyday,
    GallerySection::Touch,
    GallerySection::Gizmo,
];
const NAMES: [&str; 9] = ["Loading", "Motion", "Effects", "Vector", "Icons", "Feedback", "Everyday", "Touch", "Gizmo"];

/// "" for an invalid section.
pub fn get_gallery_section_name(section: GallerySection) -> &'static str { NAMES.get(section as usize).copied().unwrap_or("") }

/// Every module is always compiled in, so true for every valid section.
pub fn is_gallery_section_available(section: GallerySection) -> bool { (section as usize) < GallerySection::Count as usize }

/// The gallery's own values (`VgGalleryState`).
struct GalleryState {
    progress: f32,
    busy: i32,
    overlay: bool,
    present: bool,
    #[allow(dead_code)]
    motion_scale: f32,
    easing: i32,
    page: i32,
    shadow_blur: f32,
    blur_radius: f32,
    opacity: f32,
    thickness: f32,
    fillet: f32,
    dash: f32,
    cap: i32,
    join: i32,
    icon_size: f32,
    icon_style: i32,
    icon_filter: String,
    icon_toggle: bool,
    toggle_a: bool,
    banner_open: bool,
    segment: i32,
    stars: i32,
    step: i32,
    order: [i32; 4],
    number: f64,
    range_lo: f32,
    range_hi: f32,
    password: String,
    search: String,
    tags: Tags,
    tags_seeded: bool,
    refreshing: bool,
    refresh_timer: f32,
    canvas: CanvasView,
    swiped: i32,
    long_presses: i32,
    object: [f32; 16],
    ops: GizmoOp,
    space: GizmoSpace,
    snap: bool,
    transform2d: GizmoTransform2D,
}

impl Default for GalleryState {
    fn default() -> Self {
        GalleryState {
            progress: 0.35,
            busy: 1,
            overlay: false,
            present: true,
            motion_scale: 1.0,
            easing: Easing::CubicOut as i32,
            page: 0,
            shadow_blur: 12.0,
            blur_radius: 12.0,
            opacity: 1.0,
            thickness: 4.0,
            fillet: 14.0,
            dash: 10.0,
            cap: 1,
            join: 1,
            icon_size: 22.0,
            icon_style: 0,
            icon_filter: String::new(),
            icon_toggle: false,
            toggle_a: true,
            banner_open: true,
            segment: 0,
            stars: 3,
            step: 2,
            order: [0, 1, 2, 3],
            number: 1204.0,
            range_lo: 20.0,
            range_hi: 70.0,
            password: "hunter2".into(),
            search: "van".into(),
            tags: Tags::default(),
            tags_seeded: false,
            refreshing: false,
            refresh_timer: 0.0,
            canvas: CanvasView::default(),
            swiped: 0,
            long_presses: 0,
            object: gizmo_identity(),
            ops: GizmoOp::TRANSLATE,
            space: GizmoSpace::World,
            snap: false,
            transform2d: GizmoTransform2D::default(),
        }
    }
}

fn cut_utf8(s: &mut String, max: usize) {
    if s.len() > max {
        let mut n = max;
        while !s.is_char_boundary(n) { n -= 1; }
        s.truncate(n);
    }
}

impl Context {
    /// Reserves a block of the window for free drawing; returns its top-left and size.
    fn gl_area(&mut self, height: f32) -> (Vec2, Vec2) {
        let p = self.get_cursor_screen_pos();
        let size = Vec2::new(self.get_content_region_avail().x.max(64.0), height);
        self.dummy(size);
        (p, size)
    }

    fn gl_label(&mut self, t: DrawTarget, pos: Vec2, label: &str) {
        let c = self.style_color(StyleColor::TextDisabled, 1.0);
        self.dl_text(t, pos, c, label.as_bytes(), 0.0);
    }

    fn gl_loading(&mut self, g: &mut GalleryState) {
        self.separator_text("Spinners");
        self.spinner("##sp");
        self.same_line();
        self.spinner_comet("##comet");
        self.same_line();
        self.spinner_dots("##dots");
        self.same_line();
        self.spinner_bars("##bars");
        self.same_line();
        self.spinner_pulse("##pulse");
        self.same_line();
        self.spinner_orbit("##orbit");
        self.same_line();
        self.spinner_dual_ring("##dual");
        self.same_line();
        self.typing_dots("##typing");

        self.separator_text("Progress");
        let _ = self.slider_float("fraction", &mut g.progress, 0.0, 1.0);
        self.progress_bar_smooth_with("##smooth", g.progress, Vec2::new(-1.0, 0.0), None, COLOR_AUTO);
        self.progress_bar_buffered("##buffered", g.progress, (g.progress + 0.25).min(1.0));
        self.progress_segments("##segments", g.progress, 8);
        self.indeterminate_bar("##indeterminate");
        self.progress_ring("##ring", g.progress);
        self.same_line();
        self.countdown_ring("##countdown", (1.0 - g.progress) * 10.0, 10.0);

        self.separator_text("Status");
        let _ = self.combo("state", &mut g.busy, &["Idle", "Busy", "Success", "Error"]);
        g.busy = g.busy.clamp(0, 3);
        let state = match g.busy {
            1 => BusyState::Busy,
            2 => BusyState::Success,
            3 => BusyState::Error,
            _ => BusyState::Idle,
        };
        self.spinner_status("##status", state);
        self.same_line();
        let _ = self.busy_button("Submit", state);

        self.separator_text("Skeletons and overlay");
        let _ = self.checkbox("overlay busy", &mut g.overlay);
        if self.begin_loading_overlay("##overlay", g.overlay) {
            self.skeleton_with(Vec2::new(120.0, 14.0), 4.0);
            self.skeleton_text(3);
        }
        self.end_loading_overlay_with(Some("Loading..."));
    }

    fn gl_motion(&mut self, g: &mut GalleryState) {
        self.separator_text("Global");
        let mut reduce = self.anim().get_motion_config().reduce_motion;
        let _ = self.checkbox("reduce motion", &mut reduce);
        self.anim().get_motion_config().reduce_motion = reduce;
        let (a, c) = (self.anim().pool_active_count(), self.anim().pool_capacity());
        self.text_disabled(format!("{a} tweens active, pool {c}"));

        self.separator_text("Presence and springs");
        let _ = self.checkbox("present", &mut g.present);
        let (p, size) = self.gl_area(70.0);
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        let pid = self.get_id("##presence");
        let pr = self.anim().anim_presence(pid, g.present, &AnimParams::default());
        if pr.visible {
            let c = self.style_color(StyleColor::Button, pr.t);
            self.dl(t).add_rect_filled_with(Vec2::new(p.x, p.y + 6.0), Vec2::new(p.x + 120.0, p.y + 40.0), c, 6.0, DrawFlags::NONE);
        }
        let target = if g.present { size.x - 40.0 } else { 160.0 };
        let sid = self.get_id("##spring");
        let x = self.anim().spring_float(sid, target, &SpringParams::default());
        let cm = self.style_color(StyleColor::CheckMark, 1.0);
        self.dl(t).add_circle_filled(Vec2::new(p.x + x, p.y + 23.0), 12.0, cm);
        self.gl_label(t, Vec2::new(p.x, p.y + 48.0), "fade (presence) and a spring following the toggle");

        self.separator_text("Easing");
        let _ = self.slider_int("curve", &mut g.easing, 0, 30);
        let e = Easing::from_i32(g.easing.clamp(0, 30)).unwrap_or(Easing::Linear);
        self.text_unformatted(easing_name(e));
        let (q, _) = self.gl_area(90.0);
        let border = self.style_color(StyleColor::Border, 1.0);
        self.dl(t).add_rect(q, Vec2::new(q.x + 160.0, q.y + 90.0), border);
        let mut curve = [Vec2::ZERO; 49];
        for (i, c) in curve.iter_mut().enumerate() {
            let tt = i as f32 / 48.0;
            let v = ease(e, tt);
            *c = Vec2::new(q.x + tt * 160.0, q.y + 80.0 - if v.is_finite() { v.clamp(-0.2, 1.2) } else { 0.0 } * 70.0);
        }
        let pl = self.style_color(StyleColor::PlotLines, 1.0);
        self.dl(t).add_polyline_with(&curve, pl, false, 2.0);

        self.separator_text("Transition and stagger");
        let _ = self.slider_int("page", &mut g.page, 0, 3);
        let tid = self.get_id("##page");
        self.anim().begin_transition(tid, g.page, &TransitionParams::default());
        for i in 0..4 {
            self.push_id_int(i);
            let rid = self.get_id("##row");
            let shown = self.anim().anim_float(rid, 1.0, &AnimParams::default());
            self.pop_id();
            self.push_opacity(shown.clamp(0.0, 1.0));
            self.text(crate::core::number_format::sprintf("page %d, row %d (delay %.2fs)", &[
                crate::core::number_format::Arg::I(g.page as i64),
                crate::core::number_format::Arg::I(i as i64),
                crate::core::number_format::Arg::F(stagger_delay(i, 0.03, 0.35) as f64),
            ]));
            self.pop_opacity();
        }
        self.anim().end_transition();
    }

    fn gl_effects(&mut self, g: &mut GalleryState) {
        let _ = self.slider_float("shadow blur", &mut g.shadow_blur, 0.0, 40.0);
        let _ = self.slider_float("backdrop blur", &mut g.blur_radius, 0.0, 32.0);
        let _ = self.slider_float("opacity", &mut g.opacity, 0.0, 1.0);
        let (p, size) = self.gl_area(260.0);
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        let accent = self.style_color(StyleColor::ButtonActive, 1.0);
        let panel = self.style_color(StyleColor::FrameBg, 1.0);
        let hist = self.style_color(StyleColor::PlotHistogram, 1.0);
        let hovered_panel = self.style_color(StyleColor::FrameBgHovered, 1.0);

        self.push_opacity_with(g.opacity.clamp(0.0, 1.0), Some(t));
        let shadow = Shadow { blur: g.shadow_blur.clamp(0.0, 64.0), ..Shadow::default() };
        let mut a = Vec2::new(p.x + 16.0, p.y + 16.0);
        self.draw_shadow_rect_with(t, a, Vec2::new(a.x + 110.0, a.y + 70.0), 8.0, &shadow);
        self.dl(t).add_rect_filled_with(a, Vec2::new(a.x + 110.0, a.y + 70.0), panel, 8.0, DrawFlags::NONE);
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "shadow");

        a.x += 140.0;
        self.draw_glow_rect(t, a, Vec2::new(a.x + 110.0, a.y + 70.0), 8.0, accent, 14.0);
        self.dl(t).add_rect_filled_with(a, Vec2::new(a.x + 110.0, a.y + 70.0), panel, 8.0, DrawFlags::NONE);
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "glow");

        a.x += 140.0;
        let lin = Gradient::linear(a, Vec2::new(a.x + 110.0, a.y + 70.0), accent, hist);
        fill_rect_gradient(self.dl(t), a, Vec2::new(a.x + 110.0, a.y + 70.0), 8.0, &lin);
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "linear gradient");

        a = Vec2::new(p.x + 16.0, p.y + 130.0);
        let rad = Gradient::radial(Vec2::new(a.x + 35.0, a.y + 35.0), 35.0, Color::rgba(255, 255, 255, 255), accent);
        fill_circle_gradient(self.dl(t), Vec2::new(a.x + 35.0, a.y + 35.0), 35.0, &rad);
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "radial");

        a.x += 140.0;
        self.draw_shimmer_rect(t, a, Vec2::new(a.x + 110.0, a.y + 70.0), 8.0, panel, hovered_panel);
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "shimmer");

        a.x += 140.0;
        self.push_clip_circle_with(Vec2::new(a.x + 35.0, a.y + 35.0), 35.0, Some(t));
        for i in 0..12 {
            self.dl(t).add_rect_filled(Vec2::new(a.x + i as f32 * 10.0, a.y), Vec2::new(a.x + i as f32 * 10.0 + 5.0, a.y + 70.0), accent);
        }
        self.pop_clip_shape();
        self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "circle clip");

        a.x += 140.0;
        if a.x + 110.0 < p.x + size.x {
            for i in 0..6 {
                self.dl(t).add_rect_filled(Vec2::new(a.x + i as f32 * 20.0, a.y), Vec2::new(a.x + i as f32 * 20.0 + 10.0, a.y + 70.0), accent);
            }
            self.draw_backdrop_blur_q(t, Vec2::new(a.x + 10.0, a.y + 14.0), Vec2::new(a.x + 100.0, a.y + 56.0), g.blur_radius.clamp(0.0, 64.0), 8.0,
                                      Color::rgba(255, 255, 255, 40), 1.0);
            self.gl_label(t, Vec2::new(a.x, a.y + 78.0), "backdrop blur");
        }
        self.pop_opacity();
    }

    fn gl_vector(&mut self, g: &mut GalleryState) {
        let _ = self.slider_float("thickness", &mut g.thickness, 1.0, 16.0);
        let _ = self.slider_float("fillet", &mut g.fillet, 0.0, 40.0);
        let _ = self.slider_float("dash", &mut g.dash, 2.0, 30.0);
        let _ = self.combo("cap", &mut g.cap, &["Butt", "Round", "Square"]);
        let _ = self.combo("join", &mut g.join, &["Miter", "Round", "Bevel"]);
        let (p, _) = self.gl_area(230.0);
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        let cap = [VectorCap::Butt, VectorCap::Round, VectorCap::Square][g.cap.clamp(0, 2) as usize];
        let join = [VectorJoin::Miter, VectorJoin::Round, VectorJoin::Bevel][g.join.clamp(0, 2) as usize];
        let pl = self.style_color(StyleColor::PlotLines, 1.0);
        let s = Stroke::with(pl, g.thickness.clamp(0.5, 32.0), cap, join);
        let zig = [
            Vec2::new(p.x + 16.0, p.y + 70.0),
            Vec2::new(p.x + 56.0, p.y + 20.0),
            Vec2::new(p.x + 96.0, p.y + 70.0),
            Vec2::new(p.x + 136.0, p.y + 20.0),
            Vec2::new(p.x + 176.0, p.y + 70.0),
        ];
        stroke_path(self.dl(t), &zig, &s, false);
        self.gl_label(t, Vec2::new(p.x + 16.0, p.y + 82.0), "caps and joins");

        let zig2 = zig.map(|v| Vec2::new(v.x + 200.0, v.y));
        stroke_fillet(self.dl(t), &zig2, g.fillet.clamp(0.0, 64.0), &s, false);
        self.gl_label(t, Vec2::new(p.x + 216.0, p.y + 82.0), "fillet");

        let zig3 = zig.map(|v| Vec2::new(v.x, v.y + 110.0));
        let dash = g.dash.clamp(1.0, 64.0);
        stroke_dashed(self.dl(t), &zig3, dash, dash * 0.6, &s, false, 0.0);
        self.gl_label(t, Vec2::new(p.x + 16.0, p.y + 192.0), "dashes");

        let zig4 = zig2.map(|v| Vec2::new(v.x, v.y + 110.0));
        let mut draw_on = s;
        draw_on.color_end = self.style_color(StyleColor::PlotHistogram, 1.0);
        draw_on.trim_end = self.anim().loop_(2.4, Loop::PingPong, Easing::SineInOut, true);
        let glow = self.style_color(StyleColor::PlotLines, 0.5);
        stroke_path(self.dl(t), &zig4, &draw_on, false);
        glow_path(self.dl(t), &zig4, &draw_on, glow, 8.0, 4, false);
        self.gl_label(t, Vec2::new(p.x + 216.0, p.y + 192.0), "draw-on, gradient and glow");
    }

    fn gl_icons(&mut self, g: &mut GalleryState) {
        let _ = self.slider_float("size", &mut g.icon_size, 12.0, 48.0);
        let _ = self.combo("style", &mut g.icon_style, &["Outline", "Filled", "Duotone"]);
        let _ = self.input_text_with_hint("##filter", "filter by name", &mut g.icon_filter);
        cut_utf8(&mut g.icon_filter, 64);
        let size = g.icon_size.clamp(8.0, 96.0);
        // As in C++, the combo index is cast to the style (0 Outline, 1 Duotone, 2 Filled).
        let style = [IconStyle::Outline, IconStyle::Duotone, IconStyle::Filled][g.icon_style.clamp(0, 2) as usize];
        let params = IconParams { style, ..IconParams::default() };

        self.separator_text("Buttons and motion");
        let gear = self.find_icon("gear");
        let check = self.find_icon("check");
        let _ = self.icon_button_ex("##ib", gear, size, Some("icon_button"));
        self.same_line();
        let _ = self.icon_label_button(check, Some("Apply"));
        self.same_line();
        let _ = self.icon_toggle_button_with("##morph", IconMorph::MenuClose, &mut g.icon_toggle, size);
        self.same_line();
        self.animated_icon_with("##spin", gear, IconMotion::None, size, COLOR_AUTO, true);

        self.separator_text("The set");
        let total = self.get_icon_count();
        let cell = size + self.style.item_spacing.x;
        let per_row = 1.max((self.get_content_region_avail().x / cell) as i32);
        let mut shown = 0;
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        // Built-in ids are consecutive from 0; registered ones start at USER_FIRST.
        for pass in 0..2 {
            let first = if pass == 0 { 0 } else { Icon::USER_FIRST.0 };
            let last = if pass == 0 { total.min(Icon::USER_FIRST.0) } else { first + total.clamp(0, 4096) };
            for i in first..last {
                let id = Icon(i as _);
                let name = self.get_icon_name(id);
                if name.is_empty() {
                    if pass == 1 { break; }
                    continue;
                }
                if !g.icon_filter.is_empty() && !text_contains_ci(&name, &g.icon_filter) { continue; }
                if shown % per_row != 0 { self.same_line(); }
                self.dummy(Vec2::new(size, size));
                let lo = self.get_item_rect_min();
                if self.is_rect_visible_rect(lo, Vec2::new(lo.x + size, lo.y + size)) {
                    self.draw_icon_ex(t, id, Vec2::new(lo.x + size * 0.5, lo.y + size * 0.5), size, &params);
                }
                if self.is_item_hovered() { self.set_tooltip(&name); }
                shown += 1;
            }
        }
        let cached = self.get_icon_cache_size();
        self.text_disabled(format!("{shown} of {total} icons, {cached} cached meshes"));
    }

    fn gl_feedback(&mut self, g: &mut GalleryState) {
        self.separator_text("Toasts and snackbars");
        if self.button("Info") { let _ = self.notify_info(&format!("Saved {} files", 3)); }
        self.same_line();
        if self.button("Success") { let _ = self.notify_success("Build finished"); }
        self.same_line();
        if self.button("Warning") { let _ = self.notify_warning("Disk almost full"); }
        self.same_line();
        if self.button("Error") { let _ = self.notify_error("Connection lost"); }
        self.same_line();
        if self.button("Snackbar") { let _ = self.snackbar_with("Message archived", Some("Undo"), 4.0); }

        self.separator_text("Banner");
        if !g.banner_open && self.small_button("show banner again") { g.banner_open = true; }
        let _ = self.banner_with_action("##gallery_banner", BannerType::Info, Some("A new version is ready to install."), Some("Restart"), Some(&mut g.banner_open));

        self.separator_text("Controls");
        let _ = self.toggle("toggle", &mut g.toggle_a);
        let _ = self.segmented_control("##segment", &mut g.segment, &["Day", "Week", "Month"]);
        let _ = self.rating("rating", &mut g.stars);
        let _ = self.stepper("stepper", &mut g.step);
        let _ = self.ripple_button("Ripple");
        self.same_line();
        let _ = self.elevated_button("Elevated");
        self.same_line();
        self.animated_value_with("##animated", (g.stars * 250) as f32, None);

        self.separator_text("Reorder");
        let _ = self.reorderable_list("##reorder", &["Alpha", "Bravo", "Charlie", "Delta"], &mut g.order);
    }

    fn gl_everyday(&mut self, g: &mut GalleryState) {
        if !g.tags_seeded { g.tags_seeded = true; }
        self.separator_text("Text");
        self.keycap("Ctrl+Shift+P");
        self.same_line();
        let _ = self.copy_button("##copy", "copied from the gallery");
        self.text_ellipsis_with("A long line of text that is cut with an ellipsis when it does not fit the width it was given.", 220.0);
        let _ = self.input_text("highlight", &mut g.search);
        cut_utf8(&mut g.search, 64);
        let _ = self.text_highlight("VanGUI draws every van in the vanguard.", &g.search.clone());
        self.key_value_with("Version", Context::version(), 90.0);
        self.divider_text("divider");

        self.separator_text("Inputs");
        let _ = self.password_input("password", &mut g.password);
        cut_utf8(&mut g.password, 256);
        let _ = self.slider_range("range", &mut g.range_lo, &mut g.range_hi, 0.0, 100.0);
        let _ = self.tag_input("##tags", &mut g.tags);

        self.separator_text("Numbers and cards");
        if self.button("+ 137") { g.number += 137.0; }
        self.same_line();
        self.rolling_number("##rolling", g.number);
        self.stat_card("Active users", "1,204", 3.5);
        self.same_line();
        self.avatar_named_with("Ada Lovelace", 36.0, TextureId::NONE, Color(0));

        self.separator_text("Cached and lazy regions");
        if self.begin_cached("##cached") {
            for i in 0..4 { self.text(format!("cached row {i}")); }
            self.end_cached();
        }
        let (regions, replayed) = self.get_cached_region_stats();
        self.text_disabled(format!("{regions} cached regions, {replayed} replayed this frame"));
        if self.empty_state_with("Nothing selected", "Pick an item to see its details", "Pick one") { g.number = 0.0; }
    }

    fn gl_touch(&mut self, g: &mut GalleryState) {
        self.separator_text("Pull to refresh, swipe rows, long press");
        if self.begin_child_with("##touch_list", Vec2::new(0.0, 150.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            if self.pull_to_refresh("##pull", &mut g.refreshing) { g.refresh_timer = 1.2; }
            if g.refreshing {
                g.refresh_timer -= self.delta_time.clamp(0.0, 0.1);
                if g.refresh_timer <= 0.0 { g.refreshing = false; }
            }
            for i in 0..6 {
                self.push_id_int(i);
                self.begin_swipe_row_with("##row", SwipeAction::new("Keep"), SwipeAction::new("Delete"));
                self.text(format!("Row {i}: drag sideways"));
                if self.end_swipe_row() != Swipe::None { g.swiped += 1; }
                self.pop_id();
            }
        }
        self.end_child();
        let _ = self.button("Hold me");
        if self.is_item_long_pressed() { g.long_presses += 1; }
        self.same_line();
        self.text_disabled(format!("{} swipes, {} long presses", g.swiped, g.long_presses));

        self.separator_text("Canvas: drag to pan, wheel to zoom");
        if self.begin_canvas_with("##canvas", &mut g.canvas, Vec2::new(0.0, 160.0), 0.1, 8.0, true) {
            if let Some(w) = self.current_window {
                let col = self.style_color(StyleColor::Button, 1.0);
                for i in 0..5 {
                    let c = g.canvas.to_screen(Vec2::new(60.0 + i as f32 * 70.0, 70.0));
                    self.dl(DrawTarget::Window(w)).add_circle_filled(c, 18.0 * g.canvas.zoom, col);
                }
            }
        }
        self.end_canvas();
    }

    fn gl_gizmo(&mut self, g: &mut GalleryState) {
        let _ = self.gizmo_toolbar_with("##gizmo_toolbar", Some(&mut g.ops), Some(&mut g.space), Some(&mut g.snap), false);
        let (p, size) = self.gl_area(240.0);
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        let bg = self.style_color(StyleColor::FrameBg, 1.0);
        self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + size.x, p.y + size.y), bg, 4.0, DrawFlags::NONE);
        let view = gizmo_look_at(&[6.0, 5.0, 8.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], true);
        let proj = gizmo_perspective(45.0, size.x / size.y.max(1.0), 0.1, 100.0, true, false);
        let mut options = GizmoOptions::default();
        options.set_viewport(p, Vec2::new(p.x + size.x, p.y + size.y));
        let _ = self.gizmo_with("##gizmo3d", &view, &proj, &mut g.object, g.ops, &options);
        let using = self.is_gizmo_using();
        self.text_disabled(crate::core::number_format::sprintf("position %.2f %.2f %.2f%s", &[
            crate::core::number_format::Arg::F(g.object[12] as f64),
            crate::core::number_format::Arg::F(g.object[13] as f64),
            crate::core::number_format::Arg::F(g.object[14] as f64),
            crate::core::number_format::Arg::S(if using { "  (dragging)" } else { "" }),
        ]));
        if self.small_button("reset") { g.object = gizmo_identity(); }

        self.separator_text("2D");
        let (q, size2) = self.gl_area(150.0);
        self.dl(t).add_rect_filled_with(q, Vec2::new(q.x + size2.x, q.y + size2.y), bg, 4.0, DrawFlags::NONE);
        if g.transform2d.position.x == 0.0 && g.transform2d.position.y == 0.0 {
            g.transform2d.position = Vec2::new(q.x + size2.x * 0.5, q.y + size2.y * 0.5);
        }
        let _ = self.gizmo_2d_with("##gizmo2d", &mut g.transform2d, g.ops, None, &GizmoOptions::default());
    }

    /// One section into the current window. False for an invalid section.
    pub fn show_gallery_section(&mut self, section: GallerySection) -> bool {
        if !is_gallery_section_available(section) || self.current_window_for_items().is_none() { return false; }
        let mut g = std::mem::take(self.enh().modules.get::<Option<Box<GalleryState>>>("gallery")).unwrap_or_default();
        self.push_id_int(section as i32);
        match section {
            GallerySection::Loading => self.gl_loading(&mut g),
            GallerySection::Motion => self.gl_motion(&mut g),
            GallerySection::Effects => self.gl_effects(&mut g),
            GallerySection::Vector => self.gl_vector(&mut g),
            GallerySection::Icons => self.gl_icons(&mut g),
            GallerySection::Feedback => self.gl_feedback(&mut g),
            GallerySection::Everyday => self.gl_everyday(&mut g),
            GallerySection::Touch => self.gl_touch(&mut g),
            GallerySection::Gizmo => self.gl_gizmo(&mut g),
            GallerySection::Count => {}
        }
        self.pop_id();
        *self.enh().modules.get::<Option<Box<GalleryState>>>("gallery") = Some(g);
        true
    }

    /// All sections in one window with a tab per section.
    ///
    /// Uses `p_open = None`; [`show_enhance_gallery_with`](Self::show_enhance_gallery_with) takes every argument.
    pub fn show_enhance_gallery(&mut self) { self.show_enhance_gallery_with(None) }
    /// [`show_enhance_gallery`](Self::show_enhance_gallery) with every argument.
    ///
    /// All sections in one window with a tab per section.
    pub fn show_enhance_gallery_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        self.set_next_window_size_with(Vec2::new(720.0, 620.0), Cond::FirstUseEver);
        if self.begin_with("VanGUI-RS Gallery", p_open, WindowFlags::NONE) && self.begin_tab_bar("##gallery_tabs") {
            for section in SECTIONS {
                if self.begin_tab_item(get_gallery_section_name(section)) {
                    if self.begin_child("##gallery_body") { let _ = self.show_gallery_section(section); }
                    self.end_child();
                    self.end_tab_item();
                }
            }
            self.end_tab_bar();
        }
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_draws() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1400.0, 4000.0));
        for _ in 0..2 {
            ctx.new_frame();
            ctx.show_enhance_gallery();
            ctx.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
            ctx.set_next_window_size(Vec2::new(900.0, 3900.0));
            ctx.begin("all sections");
            for s in SECTIONS { assert!(ctx.show_gallery_section(s)); }
            assert!(!ctx.show_gallery_section(GallerySection::Count));
            ctx.end();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 10_000);
        assert_eq!(get_gallery_section_name(GallerySection::Gizmo), "Gizmo");
        assert_eq!(get_gallery_section_name(GallerySection::Count), "");
    }
}
