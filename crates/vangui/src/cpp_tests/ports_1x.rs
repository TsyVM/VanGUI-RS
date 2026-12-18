//! `tests/test_ports_1x.vg`: the 1.x modules ported in the final parity pass
//! — the 3D transform gizmo / view cube / matrix helpers, SVG import, the
//! icon set, the icon widgets and the icon font.
//!
//! C++ → Rust: the matrix helpers return their results instead of writing
//! out-parameters; checks that pass null pointers (`gizmo(.., nullptr, ..)`,
//! `draw_svg(nullptr, ..)`, `parse_svg(nullptr, ..)`, `draw_icon(nullptr, ..)`,
//! `icon_toggle_button(.., nullptr)`) have no Rust form; `gizmo_push_undo`
//! records into a [`CommandStack`] (the C++ test's ad-hoc `History` type);
//! drawing that C++ sends to a free-standing `VgDrawList` goes to the
//! context's background list when the Rust function takes a [`DrawTarget`].

use std::cell::RefCell;
use std::rc::Rc;

use super::common::*;
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::*;
use crate::core::input_types::{Key, MouseButton};
use crate::core::types::{Color, Vec2, Vec4};
use crate::draw::draw_list::DrawList;
use crate::draw::icon_set::{icon_utf8, Icon, IconMorph, IconMotion, IconParams, IconPen, IconStyle, ICON_COUNT, RADIUS};
use crate::draw::svg::{append_svg_path, draw_svg, parse_svg, parse_svg_path, Svg, SvgDrawParams, SvgShape};
use crate::draw::vector::{FillRule, Stroke, VectorCap, VectorJoin, VectorPath};
use crate::effects::COLOR_AUTO;
use crate::text::font::FontAtlas;
use crate::util::objects::CommandStack;
use crate::widgets::gizmo::{GizmoOp, GizmoOptions, GizmoPart, GizmoSpace, GizmoTransform2D, ViewCubeFlags};
use crate::widgets::gizmo3d::{
    gizmo_compose, gizmo_decompose, gizmo_identity, gizmo_inverse, gizmo_look_at, gizmo_multiply, gizmo_orthographic, gizmo_perspective,
    gizmo_world_to_screen,
};

/// `PortCtx`: a 900 x 700 display.
fn port_ctx() -> Context { sized_ctx(900.0, 700.0) }

/// `in_window`: a fixed, undecorated 600 x 500 window at (10, 10).
fn in_window(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) {
    c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
    c.set_next_window_size(Vec2::new(600.0, 500.0));
    if c.begin_with("ports", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_RESIZE) {
        ui(c);
    }
    c.end();
}

fn total_vertices(c: &Context) -> usize { c.draw_data().draw_lists.iter().map(|l| l.vertices().len()).sum() }

const K_NAN: f32 = f32::NAN;

fn near(a: f32, b: f32, eps: f32) -> bool { (a - b).abs() <= eps }
fn near3(a: f32, b: f32) -> bool { near(a, b, 1e-3) }
fn is_identity(m: &[f32; 16], eps: f32) -> bool { (0..16).all(|i| near(m[i], if i % 5 == 0 { 1.0 } else { 0.0 }, eps)) }

/// A camera 10 units back on +Z looking at the origin (right-handed, -1..1 depth).
struct Scene {
    view: [f32; 16],
    proj: [f32; 16],
    object: [f32; 16],
}

impl Scene {
    fn new() -> Scene {
        let view = gizmo_look_at(&[0.0, 0.0, 10.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], true);
        let proj = gizmo_perspective(45.0, 600.0 / 500.0, 0.1, 100.0, true, false);
        Scene { view, proj, object: gizmo_identity() }
    }
}

// The window in_window() makes covers (10,10)-(610,510): a gizmo at the origin sits at its centre.
const K_CENTRE: Vec2 = Vec2::new(310.0, 260.0);
const VP_MIN: Vec2 = Vec2::new(10.0, 10.0);
const VP_MAX: Vec2 = Vec2::new(610.0, 510.0);

// ---------------------------------------------------------------------------

#[test]
fn ports_gizmo_matrix_helpers_round_trip() {
    let id = gizmo_identity();
    assert!(is_identity(&id, 1e-4));

    let (t, r, s) = ([1.5f32, -2.0, 3.25], [20.0f32, -35.0, 60.0], [2.0f32, 0.5, 1.25]);
    let m = gizmo_compose(&t, &r, &s);
    let (t2, r2, s2) = gizmo_decompose(&m);
    for i in 0..3 {
        assert!(near3(t[i], t2[i]));
        assert!(near(r[i], r2[i], 1e-2));
        assert!(near3(s[i], s2[i]));
    }
    let inv = gizmo_inverse(&m);
    assert!(inv.is_some());
    let prod = gizmo_multiply(&m, &inv.unwrap());
    assert!(is_identity(&prod, 1e-3));

    // A singular matrix has no inverse and says so.
    assert!(gizmo_inverse(&[0.0; 16]).is_none());

    // The look-at target lands in the middle of the view; a point behind the camera does not project.
    let sc = Scene::new();
    let (origin, behind) = ([0.0f32, 0.0, 0.0], [0.0f32, 0.0, 20.0]);
    let at = gizmo_world_to_screen(&sc.view, &sc.proj, &origin, VP_MIN, VP_MAX);
    assert!(at.is_some_and(|a| near(a.x, K_CENTRE.x, 0.01) && near(a.y, K_CENTRE.y, 0.01)));
    let at = at.unwrap();
    assert!(gizmo_world_to_screen(&sc.view, &sc.proj, &behind, VP_MIN, VP_MAX).is_none());
    // +X is to the right, +Y is up (screen y grows downward).
    let (px, py) = ([1.0f32, 0.0, 0.0], [0.0f32, 1.0, 0.0]);
    let sx = gizmo_world_to_screen(&sc.view, &sc.proj, &px, VP_MIN, VP_MAX);
    let sy = gizmo_world_to_screen(&sc.view, &sc.proj, &py, VP_MIN, VP_MAX);
    assert!(sx.is_some() && sy.is_some());
    let (sx, sy) = (sx.unwrap(), sy.unwrap());
    assert!(sx.x > at.x && near(sx.y, at.y, 0.01));
    assert!(sy.y < at.y && near(sy.x, at.x, 0.01));

    // Left-handed and 0..1-depth projections are understood as well.
    let lh_view = gizmo_look_at(&[0.0, 0.0, -10.0], &[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0], false);
    let lh_proj = gizmo_perspective(45.0, 1.2, 0.1, 100.0, false, true);
    let at = gizmo_world_to_screen(&lh_view, &lh_proj, &origin, VP_MIN, VP_MAX);
    assert!(at.is_some_and(|a| near(a.x, K_CENTRE.x, 0.01) && near(a.y, K_CENTRE.y, 0.01)));
    let ortho = gizmo_orthographic(-6.0, 6.0, -5.0, 5.0, 0.1, 100.0, true, false);
    let sx = gizmo_world_to_screen(&sc.view, &ortho, &px, VP_MIN, VP_MAX);
    assert!(sx.is_some_and(|s| near(s.x, K_CENTRE.x + 50.0, 0.01)));
}

/// What the translate-drag test's UI closure captured by reference.
struct DragState {
    sc: Scene,
    opt: GizmoOptions,
    changed: bool,
    started: bool,
    ended: bool,
    cancelled: bool,
}

fn drag_ui(c: &mut Context, st: &mut DragState) {
    in_window(c, &mut |c| {
        st.changed = c.gizmo_with("move", &st.sc.view, &st.sc.proj, &mut st.sc.object, GizmoOp::TRANSLATE, &st.opt);
        st.started |= c.is_gizmo_drag_started();
        st.ended |= c.is_gizmo_drag_ended();
        st.cancelled |= c.is_gizmo_cancelled();
    });
}

#[test]
fn ports_gizmo_translate_drag_snap_and_cancel() {
    let mut c = port_ctx();
    let mut st = DragState { sc: Scene::new(), opt: GizmoOptions::default(), changed: false, started: false, ended: false, cancelled: false };
    let tick = |c: &mut Context, st: &mut DragState| run_frame(c, &mut |c| drag_ui(c, st));
    for _ in 0..20 {
        tick(&mut c, &mut st); // let the appear animation finish
    }
    assert!(total_vertices(&c) > 100);
    assert!(!c.is_gizmo_over() && !c.is_gizmo_using());

    // The X arrow runs right from the centre for 6 font heights.
    let len = c.get_font_size() * 6.0;
    let on_arrow = Vec2::new(K_CENTRE.x + len * 0.75, K_CENTRE.y);
    c.add_mouse_pos_event(on_arrow.x, on_arrow.y);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    assert!(c.is_gizmo_over());
    assert_eq!(c.get_gizmo_part(), GizmoPart::TranslateX);

    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut st);
    assert!(st.started);
    assert!(c.is_gizmo_using());
    c.add_mouse_pos_event(on_arrow.x + 60.0, on_arrow.y + 25.0); // the sideways part of the move is ignored
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    assert!(st.sc.object[12] > 0.2);
    assert!(near3(st.sc.object[13], 0.0) && near3(st.sc.object[14], 0.0));
    let moved = st.sc.object[12];
    let _delta = c.get_gizmo_delta();
    let (before, after) = c.get_gizmo_drag_matrices();
    assert!(is_identity(&before, 1e-4));
    assert!(near3(after[12], moved));

    // Escape puts the matrix back and reports the change.
    c.add_key_event(Key::Escape, true);
    tick(&mut c, &mut st);
    c.add_key_event(Key::Escape, false);
    assert!(st.cancelled);
    assert!(is_identity(&st.sc.object, 1e-4));
    assert!(!c.is_gizmo_using());
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);

    // Again with snapping: the position lands on the grid, and release ends the drag.
    st.opt.snap = true;
    st.opt.snap_translate[0] = 0.5;
    st.started = false;
    st.ended = false;
    c.add_mouse_pos_event(on_arrow.x, on_arrow.y);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut st);
    c.add_mouse_pos_event(on_arrow.x + 70.0, on_arrow.y);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    assert!(st.sc.object[12] > 0.2);
    let rem = st.sc.object[12] % 0.5; // std::fmod
    assert!(near(rem, 0.0, 1e-4) || near(rem, 0.5, 1e-4));
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut st);
    assert!(st.started && st.ended);
    assert!(!c.is_gizmo_using());
    let mut history = CommandStack::new(16);
    let applied = Rc::new(RefCell::new([0.0f32; 16]));
    let a2 = applied.clone();
    // gizmo_push_undo records the finished drag (the drag-ended flag is still set this frame).
    assert!(c.gizmo_push_undo(&mut history, move |m: &[f32; 16]| *a2.borrow_mut() = *m));
    assert!(history.can_undo()); // one step
    assert!(near3(applied.borrow()[12], st.sc.object[12]));
    history.undo();
    assert!(is_identity(&applied.borrow(), 1e-4));
    let _ = st.changed;
}

#[test]
fn ports_gizmo_rotate_scale_and_bounds_change_the_matrix() {
    let mut c = port_ctx();
    let mut sc = Scene::new();
    let mut ops = GizmoOp::ROTATE_SCREEN;
    let opt = GizmoOptions::default();
    let tick = |c: &mut Context, sc: &mut Scene, ops: GizmoOp| {
        run_frame(c, &mut |c| {
            in_window(c, &mut |c| {
                let _ = c.gizmo_with("g", &sc.view, &sc.proj, &mut sc.object, ops, &opt);
            })
        })
    };
    for _ in 0..20 {
        tick(&mut c, &mut sc, ops);
    }
    let len = c.get_font_size() * 6.0;

    // The view ring: grab it on the right, drag a quarter turn down.
    let ring = len * 1.18;
    c.add_mouse_pos_event(K_CENTRE.x + ring, K_CENTRE.y);
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    assert_eq!(c.get_gizmo_part(), GizmoPart::RotateScreen);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_pos_event(K_CENTRE.x, K_CENTRE.y + ring);
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut sc, ops);
    let (t, r, s) = gizmo_decompose(&sc.object);
    assert!(near(r[2].abs(), 90.0, 1.0));
    assert!(near3(s[0], 1.0) && near3(s[1], 1.0) && near3(s[2], 1.0));
    assert!(near3(t[0], 0.0) && near3(t[1], 0.0));

    // Uniform scale on its own is a disc at the centre: dragging right grows the object.
    sc.object = gizmo_identity();
    ops = GizmoOp::SCALE_UNIFORM;
    for _ in 0..3 {
        tick(&mut c, &mut sc, ops);
    }
    c.add_mouse_pos_event(K_CENTRE.x, K_CENTRE.y);
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    assert_eq!(c.get_gizmo_part(), GizmoPart::ScaleUniform);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_pos_event(K_CENTRE.x + len, K_CENTRE.y);
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut sc, ops);
    let (_, _, s) = gizmo_decompose(&sc.object);
    assert!(near(s[0], 2.0, 0.05) && near(s[1], 2.0, 0.05) && near(s[2], 2.0, 0.05));

    // Bounds: the right edge handle stretches X and keeps the left face where it was.
    sc.object = gizmo_identity();
    ops = GizmoOp::BOUNDS;
    for _ in 0..3 {
        tick(&mut c, &mut sc, ops);
    }
    let edge = gizmo_world_to_screen(&sc.view, &sc.proj, &[0.5, 0.0, 0.0], VP_MIN, VP_MAX);
    assert!(edge.is_some());
    let edge = edge.unwrap();
    c.add_mouse_pos_event(edge.x, edge.y);
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    assert_eq!(c.get_gizmo_part(), GizmoPart::BoundsEdge);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_pos_event(edge.x + (edge.x - K_CENTRE.x) * 2.0, edge.y); // three times as far from the centre
    tick(&mut c, &mut sc, ops);
    tick(&mut c, &mut sc, ops);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut sc, ops);
    let (t, _, s) = gizmo_decompose(&sc.object);
    assert!(near(s[0], 2.0, 0.05));
    assert!(near3(s[1], 1.0) && near3(s[2], 1.0));
    assert!(near(t[0], 0.5, 0.03)); // left face stays at x = -0.5
}

/// What the 2D / view-cube test's UI closure captured by reference.
struct ToolState {
    tr: GizmoTransform2D,
    ops: GizmoOp,
    space: GizmoSpace,
    snap: bool,
    sc: Scene,
    cube_changed: bool,
}

#[test]
fn ports_gizmo_2d_view_cube_toolbar_and_shortcuts() {
    let mut c = port_ctx();
    let mut st = ToolState {
        tr: GizmoTransform2D { position: Vec2::new(300.0, 250.0), ..GizmoTransform2D::default() },
        ops: GizmoOp::TRANSLATE,
        space: GizmoSpace::World,
        snap: false,
        sc: Scene::new(),
        cube_changed: false,
    };
    let tick = |c: &mut Context, st: &mut ToolState| {
        run_frame(c, &mut |c| {
            in_window(c, &mut |c| {
                let _ = c.gizmo_toolbar_with("tools", Some(&mut st.ops), Some(&mut st.space), Some(&mut st.snap), false);
                let _ = c.gizmo_shortcuts_with(Some(&mut st.ops), Some(&mut st.space));
                let _ = c.gizmo_2d("sprite", &mut st.tr);
                st.cube_changed |= c.view_cube_with("cube", &mut st.sc.view, &st.sc.proj, 10.0, Vec2::new(480.0, 380.0), 100.0, ViewCubeFlags::NONE);
            })
        })
    };
    for _ in 0..20 {
        tick(&mut c, &mut st);
    }
    assert!(!st.cube_changed);

    // 2D: the X arrow starts at the transform's position and runs right.
    let len = c.get_font_size() * 6.0;
    let (px, py) = (st.tr.position.x, st.tr.position.y);
    c.add_mouse_pos_event(px + len * 0.75, py);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut st);
    c.add_mouse_pos_event(px + len * 0.75 + 40.0, py);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c, &mut st);
    assert!(near(st.tr.position.x, 340.0, 0.5));
    assert!(near(st.tr.position.y, 250.0, 0.01));
    assert!(near3(st.tr.rotation, 0.0) && near3(st.tr.scale.x, 1.0) && near3(st.tr.scale.y, 1.0));

    // Shortcuts: E is rotate, X flips world / local.
    c.add_key_event(Key::E, true);
    tick(&mut c, &mut st);
    c.add_key_event(Key::E, false);
    tick(&mut c, &mut st);
    assert_eq!(st.ops, GizmoOp::ROTATE);
    c.add_key_event(Key::X, true);
    tick(&mut c, &mut st);
    c.add_key_event(Key::X, false);
    tick(&mut c, &mut st);
    assert_eq!(st.space, GizmoSpace::Local);

    // View cube: the camera looks down -Z, so the FRONT (+Z) face fills the cube. Its right
    // band stands for the front-right edge: clicking it swings the camera round to the right.
    let before_x = st.sc.view[0];
    c.add_mouse_pos_event(480.0 + 50.0 + 24.0, 380.0 + 50.0);
    tick(&mut c, &mut st);
    tick(&mut c, &mut st);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c, &mut st);
    c.add_mouse_button_event(MouseButton::Left, false);
    for _ in 0..40 {
        tick(&mut c, &mut st);
    }
    assert!(st.cube_changed);
    assert!(!near(st.sc.view[0], before_x, 0.05));
    // The camera kept its distance to the pivot.
    let inv = gizmo_inverse(&st.sc.view);
    assert!(inv.is_some());
    let inv = inv.unwrap();
    assert!(near((inv[12] * inv[12] + inv[13] * inv[13] + inv[14] * inv[14]).sqrt(), 10.0, 0.02));
}

#[test]
fn ports_gizmo_survives_hostile_input() {
    let mut c = port_ctx();
    let mut sc = Scene::new();
    let mut nan_m = [K_NAN; 16];
    let mut zero = [0.0f32; 16];
    let mut opt = GizmoOptions { size: K_NAN, snap: true, snap_rotate: K_NAN, ..GizmoOptions::default() };
    opt.snap_translate[0] = 0.0;
    let mut tr = GizmoTransform2D { scale: Vec2::new(0.0, 0.0), rotation: K_NAN, ..GizmoTransform2D::default() };
    let ops = GizmoOp::UNIVERSAL | GizmoOp::BOUNDS;
    let mut tick = |c: &mut Context| {
        run_frame(c, &mut |c| {
            in_window(c, &mut |c| {
                // (C++: gizmo / gizmo_2d / view_cube with null matrices return false: no Rust form.)
                let _ = c.gizmo_with("nan", &sc.view, &sc.proj, &mut nan_m, ops, &opt);
                let zp = zero;
                let _ = c.gizmo_with("zero-proj", &sc.view, &zp, &mut sc.object, ops, &opt);
                let _ = c.gizmo_with("zero-obj", &sc.view, &sc.proj, &mut zero, ops, &opt);
                let _ = c.gizmo_2d_with("bad2d", &mut tr, ops, None, &opt);
                let mut nan_view = nan_m;
                let _ = c.view_cube_with("nancube", &mut nan_view, &zp, K_NAN, Vec2::new(K_NAN, K_NAN), -5.0, ViewCubeFlags::AXES | ViewCubeFlags::Z_UP);
                assert!(!c.gizmo_toolbar("none", None));
                assert!(!c.gizmo_shortcuts(None));
            })
        })
    };
    for _ in 0..4 {
        tick(&mut c);
    }
    c.add_mouse_pos_event(K_CENTRE.x + 30.0, K_CENTRE.y);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut c);
    c.add_mouse_pos_event(K_CENTRE.x + 90.0, K_CENTRE.y + 40.0);
    tick(&mut c);
    tick(&mut c);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut c);
    let _ = c.get_gizmo_drag_matrices();
    let _ = c.get_gizmo_delta();
    assert_eq!(c.get_gizmo_style().ring_segments, 72);
    c.get_gizmo_style().ring_segments = 100000; // clamped where it is used
    tick(&mut c);
}

// ---------------------------------------------------------------------------
// SVG import (1.x vangui_svg)
// ---------------------------------------------------------------------------

#[test]
fn ports_svg_parses_documents_paths_and_styles() {
    let mut svg = Svg::default();
    let doc = "<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 48 24'>\
               <g fill='none' stroke='#ff0000' stroke-width='2' stroke-linecap='round' stroke-linejoin='round' transform='translate(2 0)'>\
               <path d='M2 2 L10 2 L10 10 Z'/>\
               <circle cx='20' cy='12' r='5' style='fill: rgb(0,128,255); stroke: none; fill-opacity: 0.5'/>\
               </g>\
               <rect x='30' y='4' width='10' height='10' rx='2' fill='currentColor'/>\
               <line x1='0' y1='0' x2='4' y2='4' stroke='blue'/>\
               <polygon points='40,2 46,2 46,8' fill='#0f08' fill-rule='evenodd'/>\
               </svg>";
    assert!(parse_svg(doc, &mut svg));
    assert!(near3(svg.view_box.z, 48.0) && near3(svg.view_box.w, 24.0));
    assert_eq!(svg.shapes.len(), 5);
    // The path: stroked red, 2 wide, round, closed, moved 2 right by the group.
    let path = svg.shapes[0];
    assert_eq!(path.fill.a(), 0);
    assert_eq!(path.stroke, Color::rgba(255, 0, 0, 255));
    assert!(near3(path.stroke_width, 2.0));
    assert!(path.cap == VectorCap::Round && path.join == VectorJoin::Round);
    assert_ne!(svg.contour_closed[path.first_contour as usize], 0);
    assert!(near3(svg.points[svg.contour_start[path.first_contour as usize] as usize].x, 4.0));
    // The circle: its style attribute wins over the group; fill-opacity lands in alpha.
    let circle = svg.shapes[1];
    assert_eq!(circle.stroke.a(), 0);
    assert!(circle.fill.r() == 0 && circle.fill.g() == 128 && circle.fill.b() == 255);
    assert!(circle.fill.a() >= 127 && circle.fill.a() <= 128);
    assert!(svg.shapes[2].fill_current);
    assert_eq!(svg.shapes[3].stroke, Color::rgba(0, 0, 255, 255));
    assert_eq!(svg.shapes[4].fill_rule, FillRule::EvenOdd);
    assert_eq!(svg.shapes[4].fill, Color::rgba(0, 255, 0, 136));

    // Bare path data, every command, relative and absolute.
    let mut p = Svg::default();
    let style = SvgShape { stroke: Color::rgba(255, 255, 255, 255), ..SvgShape::default() };
    assert!(parse_svg_path("M2 2 h4 v4 H2 Z m10 0 l4 4 c1 1 2 1 3 0 s2-1 3 0 q1 1 2 0 t2 0 a3 3 0 0 1 3 3", &mut p, &style,
                           Vec4::new(0.0, 0.0, 24.0, 24.0)));
    assert_eq!(p.shapes.len(), 1);
    assert_eq!(p.shapes[0].contour_count, 2);
    assert!(p.contour_closed[0] != 0 && p.contour_closed[1] == 0);
    let mut vp = VectorPath::new();
    assert!(append_svg_path("M0 0 L10 0 L10 10", &mut vp));
    assert_eq!(vp.points.len(), 3);

    // Malformed input: false and an empty result, never a crash.
    let mut bad = Svg::default();
    assert!(!parse_svg("", &mut bad));
    assert!(!parse_svg("not svg at all", &mut bad));
    assert!(bad.empty());
    let _ = parse_svg("<svg viewBox='0 0 0 0'><path d='M 1e99 nan L , , Z Q'/><rect width='-5' height='inf'/><g><g><g>", &mut bad);
    let default_box = Vec4::new(0.0, 0.0, 24.0, 24.0);
    let _ = parse_svg_path("M", &mut bad, &SvgShape::default(), default_box);
    let _ = parse_svg_path("L 5 5 A 0 0 0 9 9 1 1 Z Z Z M1,1", &mut bad, &SvgShape::default(), default_box);
    let deep = format!("<svg>{}<path d='M0 0 L1 1'/>", "<g transform='rotate(1)'>".repeat(5000));
    let _ = parse_svg(&deep, &mut bad);
    let mut junk = String::from("<svg><path d='");
    for i in 0..20000 {
        junk.push((33 + (i * 7919) % 90) as u8 as char);
    }
    let _ = parse_svg(&junk, &mut bad);
}

#[test]
fn ports_svg_draws_fitted_and_tinted() {
    let mut c = port_ctx();
    let mut svg = Svg::default();
    assert!(parse_svg("<svg viewBox='0 0 10 10'><rect x='0' y='0' width='10' height='10' fill='currentColor'/>\
                       <path d='M0 5 L10 5' stroke='#00ff00' stroke-width='1'/></svg>",
                      &mut svg));
    let mut dl = DrawList::new();
    dl.push_clip_rect_full_screen();
    let dp = SvgDrawParams { current_color: Color::rgba(10, 20, 30, 255), opacity: 0.5, ..SvgDrawParams::default() };
    draw_svg(&mut dl, &svg, Vec2::new(100.0, 100.0), Vec2::new(40.0, 20.0), &dp); // fitted: a 20 x 20 square centred in 40 x 20
    assert!(dl.vertices().len() > 4);
    let (mut x0, mut x1, mut y0, mut y1) = (1e9f32, -1e9f32, 1e9f32, -1e9f32);
    let (mut tinted, mut green) = (false, false);
    for v in dl.vertices() {
        x0 = x0.min(v.pos.x);
        x1 = x1.max(v.pos.x);
        y0 = y0.min(v.pos.y);
        y1 = y1.max(v.pos.y);
        let col = v.col;
        if col.r() == 10 && col.g() == 20 && col.b() == 30 && col.a() > 100 && col.a() <= 128 {
            tinted = true;
        }
        if col.g() == 255 && col.r() == 0 {
            green = true;
        }
    }
    assert!(tinted && green);
    assert!(x0 >= 108.0 && x1 <= 132.0 && y0 >= 98.0 && y1 <= 122.0);
    assert!(x1 - x0 >= 19.0);

    // Nothing is drawn for empty documents, empty rectangles or a null list.
    let before = dl.vertices().len();
    let dflt = SvgDrawParams::default();
    draw_svg(&mut dl, &Svg::default(), Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), &dflt);
    draw_svg(&mut dl, &svg, Vec2::new(0.0, 0.0), Vec2::new(0.0, 10.0), &dflt);
    draw_svg(&mut dl, &svg, Vec2::new(K_NAN, 0.0), Vec2::new(-4.0, K_NAN), &dflt);
    assert_eq!(dl.vertices().len(), before);

    // The widget takes its size at the cursor.
    let (mut item_min, mut item_max) = (Vec2::ZERO, Vec2::ZERO);
    run_frame(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.svg_image(&svg, Vec2::new(32.0, 32.0));
            item_min = c.get_item_rect_min();
            item_max = c.get_item_rect_max();
        })
    });
    assert!(near3(item_max.x - item_min.x, 32.0) && near3(item_max.y - item_min.y, 32.0));
    assert!(total_vertices(&c) > 8);
}

// ---------------------------------------------------------------------------
// The icon set (1.x vangui_icons)
// ---------------------------------------------------------------------------

/// The C++ tests draw icons into a free-standing list; here the background
/// list plays that part (`dl.clear(); dl.reset_for_new_frame(); ...`).
fn reset_list(c: &mut Context) {
    let dl = c.background_draw_list();
    dl.clear();
    dl.reset_for_new_frame();
    dl.push_clip_rect_full_screen();
}

fn bg_len(c: &mut Context) -> usize { c.background_draw_list().vertices().len() }

const BG: DrawTarget = DrawTarget::Background;

#[test]
fn ports_icons_every_builtin_draws_in_every_style() {
    let mut c = port_ctx();
    assert_eq!(ICON_COUNT, 256);
    assert_eq!(c.get_icon_count(), 256);
    c.new_frame();
    reset_list(&mut c);
    for i in 0..c.get_icon_count() {
        let id = c.get_icon_by_index(i);
        assert_ne!(id, Icon::NONE);
        let name = c.get_icon_name(id);
        assert!(!name.is_empty());
        assert_eq!(c.find_icon(&name), id);
        for style in [IconStyle::Outline, IconStyle::Duotone, IconStyle::Filled] {
            let before = bg_len(&mut c);
            let p = IconParams { style, ..IconParams::default() };
            c.draw_icon_ex(BG, id, Vec2::new(50.0, 50.0), 24.0, &p);
            assert!(bg_len(&mut c) > before, "icon {name} drew nothing");
            // Everything stays inside its 24 px square (a pixel of slack for the fringe).
            for v in &c.background_draw_list().vertices()[before..] {
                let q = v.pos;
                assert!(!(q.x < 37.0 || q.x > 63.0 || q.y < 37.0 || q.y > 63.0), "icon {name} leaves its box ({:.1}, {:.1})", q.x, q.y);
            }
        }
        reset_list(&mut c);
    }
    // Names match without case, '_' or '-', with or without the enum's prefix.
    assert_eq!(c.find_icon("house-plus"), Icon::HOUSE_PLUS);
    assert_eq!(c.find_icon("HOUSE_PLUS"), Icon::HOUSE_PLUS);
    assert_eq!(c.find_icon("VgIcon::Save"), Icon::SAVE);
    assert_eq!(c.find_icon("VanIcon_Save"), Icon::SAVE);
    assert_eq!(c.find_icon("no such icon"), Icon::NONE);
    assert_eq!(c.find_icon(""), Icon::NONE); // C++: find_icon(nullptr)
    assert_eq!(c.get_icon_name(Icon::NONE), "");
    assert!(c.get_icon_by_index(-1) == Icon::NONE && c.get_icon_by_index(100000) == Icon::NONE);
    c.render();
}

#[test]
fn ports_icons_params_cache_morph_and_transition() {
    let mut c = port_ctx();
    c.new_frame();
    reset_list(&mut c);

    // Colour, alpha and the list's own alpha reach the vertices; the cached copy matches the first draw.
    assert_eq!(c.get_icon_cache_size(), 0);
    let col = Color::rgba(200, 100, 50, 255);
    c.draw_icon_with(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 32.0, col, 0.0);
    let n1 = bg_len(&mut c);
    assert!(n1 > 20);
    assert_eq!(c.get_icon_cache_size(), 1);
    let first: Vec<_> = c.background_draw_list().vertices().to_vec();
    c.draw_icon_with(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 32.0, col, 0.0);
    assert_eq!(bg_len(&mut c), n1 * 2);
    assert_eq!(c.get_icon_cache_size(), 1);
    let mut same = true;
    {
        let v = c.background_draw_list().vertices();
        for i in 0..n1 {
            let (a, b) = (first[i], v[n1 + i]);
            if !near3(a.pos.x, b.pos.x) || !near3(a.pos.y, b.pos.y) || a.col != b.col {
                same = false;
            }
            let ac = a.col;
            if ac.r() != 200 || ac.g() != 100 || ac.b() != 50 {
                same = false;
            }
        }
    }
    assert!(same);
    // Indices of the copy point at the copy.
    {
        let idx = c.background_draw_list().indices();
        for &i in &idx[idx.len() / 2..] {
            assert!((i as usize) >= n1 && (i as usize) < n1 * 2);
        }
    }

    // A different size or style is a different entry; rotation is not.
    let mut p = IconParams { rotation: 1.0, ..IconParams::default() };
    c.draw_icon_ex(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 32.0, &p);
    assert_eq!(c.get_icon_cache_size(), 1);
    c.draw_icon(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 48.0);
    p = IconParams { style: IconStyle::Filled, ..IconParams::default() };
    c.draw_icon_ex(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 32.0, &p);
    assert_eq!(c.get_icon_cache_size(), 3);
    c.clear_icon_cache();
    assert_eq!(c.get_icon_cache_size(), 0);
    c.set_icon_cache_enabled(false);
    c.draw_icon(BG, Icon::GEAR, Vec2::new(100.0, 100.0), 32.0);
    assert_eq!(c.get_icon_cache_size(), 0);
    c.set_icon_cache_enabled(true);

    // Alpha scales every vertex; trim 0.5 draws less than the whole icon; trim 0 draws nothing.
    reset_list(&mut c);
    p = IconParams { alpha: 0.5, color: Color::rgba(255, 255, 255, 255), ..IconParams::default() };
    c.draw_icon_ex(BG, Icon::CHECK, Vec2::new(50.0, 50.0), 24.0, &p);
    assert!(bg_len(&mut c) > 0);
    for v in c.background_draw_list().vertices() {
        assert!(v.col.a() <= 128);
    }
    reset_list(&mut c);
    p = IconParams { trim: 0.0, ..IconParams::default() };
    c.draw_icon_ex(BG, Icon::REFRESH, Vec2::new(50.0, 50.0), 24.0, &p);
    assert_eq!(bg_len(&mut c), 0);
    p.trim = 0.4;
    c.draw_icon_ex(BG, Icon::REFRESH, Vec2::new(50.0, 50.0), 24.0, &p);
    let part = bg_len(&mut c);
    reset_list(&mut c);
    c.draw_icon(BG, Icon::REFRESH, Vec2::new(50.0, 50.0), 24.0);
    assert!(part > 0 && part < bg_len(&mut c));

    // Morphs and transitions draw at every t, including out-of-range and NaN.
    let morphs = [
        IconMorph::MenuClose,
        IconMorph::PlayPause,
        IconMorph::PlusMinus,
        IconMorph::PlusClose,
        IconMorph::ChevronRightDown,
        IconMorph::ArrowLeftRight,
        IconMorph::CheckCross,
        IconMorph::EyeEyeOff,
        IconMorph::LockUnlock,
        IconMorph::MicMute,
    ];
    assert_eq!(morphs.len(), 10); // VgIconMorph::Count
    let dp = IconParams::default();
    for m in morphs {
        for t in [0.0f32, 0.3, 0.5, 1.0, -2.0, 7.0] {
            let before = bg_len(&mut c);
            c.draw_icon_morph_with(BG, m, t, Vec2::new(50.0, 50.0), 24.0, &dp);
            // (Half way, the tick has been undrawn and the cross has not started.)
            if !(m == IconMorph::CheckCross && t == 0.5) {
                assert!(bg_len(&mut c) > before, "morph {m:?} at {t} drew nothing");
            }
        }
    }
    // (C++ also draws VgIconMorph::Count, an out-of-range morph: not representable in Rust.)
    c.draw_icon_morph_with(BG, IconMorph::MenuClose, K_NAN, Vec2::new(50.0, 50.0), 24.0, &dp);
    for t in [0.0f32, 0.5, 1.0, K_NAN] {
        c.draw_icon_transition_with(BG, Icon::PLAY, Icon::PAUSE, t, Vec2::new(50.0, 50.0), 24.0, &dp);
    }

    // Hostile arguments draw nothing and do not crash.
    let before = bg_len(&mut c);
    c.draw_icon(BG, Icon::NONE, Vec2::new(0.0, 0.0), 24.0);
    c.draw_icon(BG, Icon(99999), Vec2::new(0.0, 0.0), 24.0);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(0.0, 0.0), 0.0);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(0.0, 0.0), K_NAN);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(K_NAN, K_NAN), 24.0);
    p = IconParams { scale: K_NAN, rotation: K_NAN, ..IconParams::default() };
    c.draw_icon_ex(BG, Icon::SAVE, Vec2::new(0.0, 0.0), 24.0, &p);
    assert_eq!(bg_len(&mut c), before);
    c.render();
}

#[test]
#[allow(clippy::approx_constant)] // the C++ test's 3.14, not PI
fn ports_icons_registry_overrides_and_svg_icons() {
    let mut c = port_ctx();
    c.new_frame();
    let calls = Rc::new(std::cell::Cell::new(0));
    let user_hits = Rc::new(std::cell::Cell::new(0));
    let make_box = |user: Option<Rc<std::cell::Cell<i32>>>| -> crate::draw::icon_set::IconDrawFn {
        let calls = calls.clone();
        Rc::new(move |pen: &IconPen<'_, '_>| {
            calls.set(calls.get() + 1);
            pen.rect(4.0, 4.0, 20.0, 20.0, RADIUS);
            pen.line(4.0, 12.0, 20.0, 12.0);
            pen.dot(12.0, 8.0, 1.0);
            if let Some(u) = &user {
                u.set(u.get() + 1);
            }
        })
    };
    let mine = c.register_icon("my-box", Some(make_box(Some(user_hits.clone()))));
    assert_eq!(mine, Icon::USER_FIRST);
    assert_eq!(c.get_icon_count(), 257);
    assert_eq!(c.find_icon("MyBox"), mine);
    assert_eq!(c.get_icon_name(mine), "my-box");
    assert_eq!(c.get_icon_by_index(256), mine);
    assert_eq!(c.get_icon_codepoint(mine), 0xE000 + 1024);
    assert_eq!(c.get_icon_utf8(mine).len(), 3);
    assert_eq!(c.get_icon_utf8(Icon::SAVE), icon_utf8::SAVE);
    assert_eq!(c.get_icon_codepoint(Icon::NONE), 0);

    reset_list(&mut c);
    c.draw_icon(BG, mine, Vec2::new(50.0, 50.0), 24.0);
    assert!(bg_len(&mut c) > 8);
    assert_eq!(calls.get(), 1);
    assert_eq!(user_hits.get(), 1);
    c.draw_icon(BG, mine, Vec2::new(50.0, 50.0), 24.0); // from the cache: the callback is not run again
    assert_eq!(calls.get(), 1);

    // Registering a built-in's name redraws that built-in; None gives it its own drawing back.
    reset_list(&mut c);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(50.0, 50.0), 24.0);
    let original = bg_len(&mut c);
    assert_eq!(c.register_icon("save", Some(make_box(None))), Icon::SAVE);
    reset_list(&mut c);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(50.0, 50.0), 24.0);
    assert_eq!(calls.get(), 2);
    let replaced = bg_len(&mut c);
    assert_eq!(c.register_icon("Save", None), Icon::SAVE);
    reset_list(&mut c);
    c.draw_icon(BG, Icon::SAVE, Vec2::new(50.0, 50.0), 24.0);
    assert_eq!(bg_len(&mut c), original);
    assert_ne!(replaced, original);
    assert_eq!(c.get_icon_count(), 257);

    // SVG icons: a document or bare path data on the 24 grid.
    let tri = c.register_icon_svg("tri", "M4 20 L12 4 L20 20 Z");
    let doc = c.register_icon_svg("doc", "<svg viewBox='0 0 24 24'><circle cx='12' cy='12' r='8' fill='currentColor'/></svg>");
    assert!(tri != Icon::NONE && doc != Icon::NONE && tri != doc);
    for id in [tri, doc] {
        let before = bg_len(&mut c);
        c.draw_icon_with(BG, id, Vec2::new(50.0, 50.0), 24.0, Color::rgba(1, 2, 3, 255), 0.0);
        assert!(bg_len(&mut c) > before);
        let last = c.background_draw_list().vertices().last().unwrap().col;
        assert!(last.r() == 1 && last.g() == 2);
    }
    assert_eq!(c.register_icon_svg("bad", ""), Icon::NONE);
    assert_eq!(c.register_icon_svg("bad", "<svg><nothing/></svg>"), Icon::NONE);
    assert_eq!(c.register_icon_svg("", "M0 0 L1 1"), Icon::NONE); // C++: a null name
    assert_eq!(c.register_icon("", Some(make_box(None))), Icon::NONE); // C++: a null name
    assert_eq!(c.register_icon("never-registered", None), Icon::NONE);
    assert_eq!(c.get_icon_count(), 259);
    c.render();

    // The registry belongs to the context: a second context starts with the built-in set only.
    {
        let mut other = Context::new();
        assert_eq!(other.get_icon_count(), 256);
        assert_eq!(other.find_icon("my-box"), Icon::NONE);
    }
    assert_eq!(c.get_icon_count(), 259);

    // A hand-made pen (no recorder) draws straight away.
    let mut direct = DrawList::new();
    direct.push_clip_rect_full_screen();
    crate::draw::icon_set::with_icon_pen(&mut direct, Vec2::new(10.0, 10.0), 2.0, Stroke::new(Color::rgba(255, 0, 0, 255), 3.0), |pen| {
        pen.line(2.0, 2.0, 22.0, 22.0);
        pen.circle(12.0, 12.0, 6.0);
        pen.path(&[2.0, 2.0, 22.0, 2.0, 22.0, 22.0], true, RADIUS);
        pen.arrow(4.0, 12.0, 20.0, 12.0, 4.0);
        pen.star(12.0, 12.0, 8.0, true);
        pen.begin();
        pen.to(2.0, 2.0);
        pen.arc_to(12.0, 12.0, 6.0, 0.0, 3.14);
        pen.curve_to(1.0, 1.0, 2.0, 2.0, 3.0, 3.0);
        pen.end(true, 1.0);
        pen.scaled(0.5).plus(12.0, 12.0, 6.0);
    });
    assert!(direct.vertices().len() > 50);
}

/// What the icon-widget test's UI closure captured by reference.
#[derive(Default)]
struct IconUi {
    clicked: bool,
    toggled: bool,
    state: bool,
    label_clicked: bool,
    btn: Vec2,
    tog: Vec2,
    lab: Vec2,
    icon_w: f32,
}

#[test]
fn ports_icon_widgets_and_icon_font() {
    let mut c = port_ctx();
    let mut s = IconUi::default();
    let centre = |c: &Context| (c.get_item_rect_min() + c.get_item_rect_max()) * 0.5;
    let tick = |c: &mut Context, s: &mut IconUi| {
        run_frame(c, &mut |c| {
            in_window(c, &mut |c| {
                c.icon(Icon::HOME);
                s.icon_w = c.get_item_rect_max().x - c.get_item_rect_min().x;
                c.icon_with(Icon::HOME, 40.0, Color::rgba(255, 0, 0, 255));
                s.clicked |= c.icon_button_ex("save", Icon::SAVE, 0.0, Some("Save the file"));
                s.btn = centre(c);
                s.toggled |= c.icon_toggle_button("menu", IconMorph::MenuClose, &mut s.state);
                s.tog = centre(c);
                s.label_clicked |= c.icon_label_button(Icon::FOLDER, Some("Open##hidden"));
                s.lab = centre(c);
                c.icon_text(Icon::INFO, "3 items");
                let motions = [
                    IconMotion::None,
                    IconMotion::Spin,
                    IconMotion::Pulse,
                    IconMotion::Shake,
                    IconMotion::Pop,
                    IconMotion::Bounce,
                    IconMotion::DrawOn,
                    IconMotion::Wiggle,
                    IconMotion::Blink,
                ];
                for (m, motion) in motions.into_iter().enumerate() {
                    c.push_id_int(m as i32);
                    let active = (c.frame_count() & 8) != 0;
                    c.animated_icon_with("anim", Icon::BELL, motion, 0.0, COLOR_AUTO, active);
                    c.pop_id();
                    c.same_line();
                }
                c.new_line();
                // Hostile: unknown ids, null text, NaN sizes.
                c.icon(Icon::NONE);
                c.icon_with(Icon(4242), K_NAN, COLOR_AUTO);
                let _ = c.icon_button_ex("x", Icon::NONE, -5.0, None);
                let _ = c.icon_label_button_with(Icon::SAVE, None, Vec2::new(K_NAN, -1e9));
                // (C++ passes VgIconMorph::Count and a null state here: neither has a Rust form.)
                let mut dummy = false;
                let _ = c.icon_toggle_button_with("t", IconMorph::MenuClose, &mut dummy, K_NAN);
                c.icon_text(Icon::SAVE, "");
            })
        })
    };
    for _ in 0..30 {
        tick(&mut c, &mut s);
    }
    assert!(near3(s.icon_w, c.get_font_size()));
    assert!(total_vertices(&c) > 400);
    let click = |c: &mut Context, s: &mut IconUi, p: Vec2| {
        c.add_mouse_pos_event(p.x, p.y);
        tick(c, s);
        c.add_mouse_button_event(MouseButton::Left, true);
        tick(c, s);
        c.add_mouse_button_event(MouseButton::Left, false);
        tick(c, s);
        tick(c, s);
    };
    let btn = s.btn;
    click(&mut c, &mut s, btn);
    assert!(s.clicked);
    let tog = s.tog;
    click(&mut c, &mut s, tog);
    assert!(s.toggled && s.state);
    let tog = s.tog;
    click(&mut c, &mut s, tog);
    assert!(!s.state);
    let lab = s.lab;
    click(&mut c, &mut s, lab);
    assert!(s.label_clicked);

    // The icon font: one glyph per icon at U+E000 + id, sized like the font, with real coverage.
    let mut atlas = FontAtlas::new();
    assert_eq!(c.add_icon_font_to(&mut atlas, 0.0, None, IconStyle::Outline), 0); // no font to add to
    let font = atlas.add_default_font(16.0);
    assert_eq!(c.add_icon_font_to(&mut atlas, 0.0, Some(99), IconStyle::Outline), 0);
    let mine = c.register_icon_svg("font-tri", "M4 20 L12 4 L20 20 Z");
    assert_eq!(c.add_icon_font_to(&mut atlas, 0.0, None, IconStyle::Outline), 257);
    assert!(atlas.build().is_ok());
    for id in [Icon::PEOPLE, Icon::SAVE, Icon::FLASK, mine] {
        let g = atlas.find_glyph_no_fallback(font, c.get_icon_codepoint(id));
        assert!(g.is_some());
        let g = g.unwrap();
        assert!(near3(g.advance_x, 16.0));
        // Centred on the line: the 18 px bitmap (16 + a pixel of margin) starts within a few pixels of its top.
        assert!(g.offset.y >= -2.0 && g.offset.y <= 4.0);
    }
    // The Stop icon is a filled-looking square outline: its bitmap has both ink and empty texels.
    let stop = atlas.find_glyph_no_fallback(font, c.get_icon_codepoint(Icon::STOP));
    assert!(stop.is_some());
    let stop = stop.unwrap();
    let px = atlas.pixel_data();
    let (tw, th) = (atlas.tex_width(), atlas.tex_height());
    let gx0 = (stop.uv_min.x * tw as f32 + 0.5) as u32;
    let gy0 = (stop.uv_min.y * th as f32 + 0.5) as u32;
    let gx1 = (stop.uv_max.x * tw as f32 + 0.5) as u32;
    let gy1 = (stop.uv_max.y * th as f32 + 0.5) as u32;
    let (mut solid, mut empty) = (0, 0);
    let mut y = gy0;
    while y < gy1 && y < th {
        let mut x = gx0;
        while x < gx1 && x < tw {
            let a = px[(y as usize * tw as usize + x as usize) * 4 + 3];
            if a > 100 {
                solid += 1;
            }
            if a == 0 {
                empty += 1;
            }
            x += 1;
        }
        y += 1;
    }
    assert!(solid > 20);
    assert!(empty > 20);
}
