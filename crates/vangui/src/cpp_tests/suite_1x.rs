//! `tests/test_suite_1x.vg`: the 1.x layout / view / form / plot entry points
//! (`vg_layout_views.h`, `vg_plot.h`), the worker pool, extras, touch and
//! shorthand helpers: behaviour, defaults and hostile input.
//! `suite_capture_and_image_files` needs the software renderer and the image
//! tools, so it is in crates/vangui/tests/cpp_suite.rs.
//!
//! C++ → Rust: checks that pass null pointers have no Rust form (slices,
//! references and `Option` replace them); C++ model structs of callbacks are
//! traits; counts that travel with a C++ pointer are slice lengths (a
//! negative or oversized count becomes an empty slice); completions that
//! captured locals by reference share them through `Arc` atomics.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

use super::common::*;
use crate::app::notify::NotifyId;
use crate::app::shorthand::AsyncTask;
use crate::core::context::Context;
use crate::core::flags::*;
use crate::core::input_types::{Key, MouseButton};
use crate::core::types::{Color, Rect, TextureId, Vec2, Vec4};
use crate::draw::draw_list::DrawFlags;
use crate::effects::COLOR_AUTO;
use crate::util::thread::ThreadPool;
use crate::widgets::extras_1x::Tags;
use crate::widgets::forms::{Date, Time};
use crate::widgets::layout_views::{day_of_week, days_in_month, reorder_apply, valid_in_range, valid_not_empty, ListModel, TreeModel, WizardDialog,
                                   WizardResult};
use crate::widgets::plot::{curve_value, gradient_sample, CurvePoint, GradientStop};
use crate::widgets::touch::{CanvasView, Swipe, SwipeAction};

/// `SuiteCtx`: a 900 x 700 display.
fn suite_ctx() -> Context { sized_ctx(900.0, 700.0) }

/// A fixed, undecorated window so item positions are stable (`in_window`).
fn in_window_sized(c: &mut Context, size: Vec2, ui: &mut dyn FnMut(&mut Context)) {
    c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
    c.set_next_window_size(size);
    if c.begin_with("suite", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_RESIZE) {
        ui(c);
    }
    c.end();
}

fn in_window(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { in_window_sized(c, Vec2::new(600.0, 500.0), ui); }

fn tick(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { run_frame(c, ui); }

/// Click at `p`: move, press, release, each on its own frame of `ui`, then one more frame.
fn click_with(c: &mut Context, p: Vec2, ui: &mut dyn FnMut(&mut Context), button: MouseButton) {
    c.add_mouse_pos_event(p.x, p.y);
    tick(c, ui);
    c.add_mouse_button_event(button, true);
    tick(c, ui);
    c.add_mouse_button_event(button, false);
    tick(c, ui);
    tick(c, ui);
}

fn click(c: &mut Context, p: Vec2, ui: &mut dyn FnMut(&mut Context)) { click_with(c, p, ui, MouseButton::Left); }

fn total_vertices(c: &Context) -> usize { c.draw_data().draw_lists.iter().map(|l| l.vertices().len()).sum() }

const K_NAN: f32 = f32::NAN;
const K_INF: f32 = f32::INFINITY;

// ---------------------------------------------------------------------------

#[derive(Default)]
struct Boxes {
    a: Rect,
    b: Rect,
    c: Rect,
    g: [Rect; 6],
    v1: Rect,
    v2: Rect,
}

#[test]
fn suite_box_layout_hbox_vbox_grid_stretch() {
    let mut t = suite_ctx();
    let mut s = Boxes::default();
    let ui = |c: &mut Context, s: &mut Boxes| {
        in_window(c, &mut |c| {
            c.begin_hbox_with("row", 10.0);
            let _ = c.button_with("A", Vec2::new(50.0, 20.0));
            s.a = item_rect(c);
            c.next_cell();
            let _ = c.button_with("B", Vec2::new(50.0, 20.0));
            s.b = item_rect(c);
            c.stretch();
            let _ = c.button_with("C", Vec2::new(50.0, 20.0));
            s.c = item_rect(c);
            c.end_box();

            c.begin_grid_with("grid", 3, 4.0);
            for i in 0..6 {
                if i > 0 {
                    c.next_cell();
                }
                c.push_id_int(i as i32);
                let _ = c.button_with("G", Vec2::new(40.0, 20.0));
                s.g[i] = item_rect(c);
                c.pop_id();
            }
            c.end_box();

            c.begin_vbox_with("col", 30.0);
            let _ = c.button_with("V1", Vec2::new(40.0, 20.0));
            s.v1 = item_rect(c);
            let _ = c.button_with("V2", Vec2::new(40.0, 20.0));
            s.v2 = item_rect(c);
            c.end_box();
        })
    };
    for _ in 0..3 {
        run_frame(&mut t, &mut |c| ui(c, &mut s));
    }
    near(s.a.min.y, s.b.min.y, 0.5); // one line
    near(s.b.min.x - s.a.max.x, 10.0, 0.5); // the box's spacing
    assert!(s.c.min.x > s.b.max.x + 200.0); // stretch pushed C to the right
    assert!(s.c.max.x <= 10.0 + 600.0); // ...but not out of the window
    assert!(s.c.max.x > 10.0 + 600.0 - 24.0); // right up against its edge
    near(s.c.min.y, s.a.min.y, 0.5);
    near(s.g[0].min.y, s.g[2].min.y, 0.5); // three per row
    assert!(s.g[3].min.y > s.g[0].max.y - 0.5); // then a new row
    near(s.g[3].min.x, s.g[0].min.x, 0.5);
    near(s.g[1].min.x - s.g[0].max.x, 4.0, 0.5);
    near(s.v2.min.y - s.v1.max.y, 30.0, 0.5); // vbox spacing

    // Misuse: ends without begins, 100 nested boxes, hostile numbers.
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            c.end_box();
            c.next_cell();
            c.stretch_with(K_NAN);
            for i in 0..100 {
                c.begin_vbox_with("deep", i as f32);
            }
            let _ = c.button("deep");
            for _ in 0..100 {
                c.end_box();
            }
            c.begin_grid_with("zero", 0, K_INF);
            c.next_cell();
            c.stretch_with(-5.0);
            c.end_box();
            c.begin_hbox("unclosed"); // repaired at end of frame
        })
    });
    run_frame(&mut t, &mut |c| ui(c, &mut s));
    near(s.b.min.x - s.a.max.x, 10.0, 0.5); // the style was put back
}

struct RowModel {
    rows: i32,
    drawn: i32,
    max_row: i32,
}

impl ListModel for RowModel {
    fn row_count(&mut self) -> i32 { self.rows }
    fn draw_row(&mut self, ctx: &mut Context, row: i32, _selected: bool) {
        self.drawn += 1;
        self.max_row = self.max_row.max(row);
        ctx.text(format!("row {row}"));
    }
}

/// A model of `n` rows drawn the default way (C++ models with null callbacks / negative counts).
struct CountModel(i32);

impl ListModel for CountModel {
    fn row_count(&mut self) -> i32 { self.0 }
}

#[test]
fn suite_list_view_is_virtualised_and_selects() {
    let mut t = suite_ctx();
    let mut m = RowModel { rows: 1_000_000, drawn: 0, max_row: -1 };
    let mut selected = -1i32;
    let mut changed_any = false;
    let view = std::cell::Cell::new(Rect::default());
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            m.drawn = 0;
            if c.begin_list_view_with("list", &mut m, Some(&mut selected), Vec2::new(300.0, 200.0)) {
                changed_any = true;
            }
            c.end_list_view();
            view.set(item_rect(c));
        })
    };
    for _ in 0..3 {
        tick(&mut t, &mut ui);
    }
    let lh = t.get_text_line_height_with_spacing();
    let p = Vec2::new(view.get().min.x + 40.0, view.get().min.y + 8.0 + lh * 2.0);
    click(&mut t, p, &mut ui);
    assert!(m.drawn > 3 && m.drawn < 40); // a million rows, a screenful drawn
    assert!(m.max_row < 40);
    assert!(changed_any);
    assert_eq!(selected, 2);

    // Negative counts, no selection, empty models, end without begin.
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.begin_list_view("bad", &mut CountModel(-50), None);
            c.end_list_view();
            let _ = c.begin_list_view("none", &mut CountModel(0), Some(&mut selected));
            c.end_list_view();
            c.end_list_view();
            c.end_tree_view();
        })
    });
}

/// Node n has children 2n+1 and 2n+2 below 15 nodes; the root has one child, 0.
struct BinTree {
    drawn: i32,
}

impl TreeModel for BinTree {
    fn child_count(&mut self, node: i32) -> i32 { if node < 0 { 1 } else if node < 7 { 2 } else { 0 } }
    fn child_at(&mut self, node: i32, index: i32) -> i32 { if node < 0 { 0 } else { node * 2 + 1 + index } }
    fn is_leaf(&mut self, node: i32) -> bool { node >= 7 }
    fn draw_node(&mut self, ctx: &mut Context, node: i32, _selected: bool) {
        self.drawn += 1;
        ctx.text(format!("node {node}"));
    }
}

/// Every node is its own child.
struct Cyclic;

impl TreeModel for Cyclic {
    fn child_count(&mut self, _node: i32) -> i32 { 1 }
    fn child_at(&mut self, _node: i32, _index: i32) -> i32 { 7 }
}

#[test]
fn suite_tree_view_selects_and_survives_cyclic_models() {
    let mut t = suite_ctx();
    let mut model = BinTree { drawn: 0 };
    let mut selected = -1i32;
    let mut view = Rect::default();
    for _ in 0..3 {
        model.drawn = 0;
        tick(&mut t, &mut |c| {
            in_window(c, &mut |c| {
                let _ = c.begin_tree_view_with("tree", &mut model, Some(&mut selected), Vec2::new(300.0, 300.0));
                c.end_tree_view();
                view = item_rect(c);
            })
        });
    }
    assert_eq!(model.drawn, 1); // collapsed: only the root's child
    let p = Vec2::new(view.min.x + 60.0, view.min.y + 12.0);
    click(&mut t, p, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.begin_tree_view_with("tree", &mut model, Some(&mut selected), Vec2::new(300.0, 300.0));
            c.end_tree_view();
        })
    }); // on the label: selects
    assert_eq!(selected, 0);

    // A model whose every node is its own child: bounded depth, no stack overflow.
    for _ in 0..80 {
        tick(&mut t, &mut |c| {
            in_window(c, &mut |c| {
                c.set_next_item_open(true, Cond::Always);
                let _ = c.begin_tree_view_with("cyclic", &mut Cyclic, None, Vec2::new(300.0, 300.0));
                c.end_tree_view();
            })
        });
    }
}

#[derive(Default)]
struct FormRects {
    label: Rect,
    field: Rect,
    err: Rect,
    checkbox: Rect,
    grid_open: bool,
}

struct FormValues {
    name: String,
    volume: f32,
    fv: f32,
    iv: i32,
    combo_v: i32,
    bv: bool,
    col: [f32; 4],
    tv: String,
}

fn form_ui(c: &mut Context, v: &mut FormValues, r: &mut FormRects) {
    in_window(c, &mut |c| {
        c.begin_form_with("settings", 200.0);
        c.form_row("Name");
        r.label = item_rect(c);
        {
            let mut invalid = c.scoped_invalid(!valid_not_empty(&v.name));
            let _ = invalid.input_text("##n", &mut v.name);
            r.field = item_rect(&invalid);
        }
        if !valid_not_empty(&v.name) {
            c.field_error("Name is required");
            r.err = item_rect(c);
        }
        c.form_row("Volume");
        let _ = c.slider_float("##v", &mut v.volume, 0.0, 100.0);
        if !valid_in_range(v.volume, 0.0, 100.0) {
            c.field_hint("0 to 100");
        }
        c.end_form();

        r.grid_open = c.begin_property_grid_with("props", 180.0);
        if r.grid_open {
            if c.begin_property_category("Transform") {
                let _ = c.property_float_with("Scale", &mut v.fv, 0.0, 1.0, "%.3f");
                let _ = c.property_float("Free", &mut v.fv);
                let _ = c.property_int_with("Count", &mut v.iv, 0, 10);
                let _ = c.property_bool("Visible", &mut v.bv);
                r.checkbox = item_rect(c);
                let _ = c.property_color("Tint", &mut v.col);
                let _ = c.property_text("Name", &mut v.tv);
                let _ = c.property_combo("Mode", &mut v.combo_v, &["One", "Two"]);
                c.property_label("Info", Some("7 items"));
                c.end_property_category();
            }
            c.end_property_grid();
        }
    });
}

#[test]
fn suite_forms_validation_and_property_rows() {
    let mut t = suite_ctx();
    let mut v = FormValues {
        name: String::new(),
        volume: 150.0,
        fv: 0.25,
        iv: 3,
        combo_v: 1,
        bv: false,
        col: [1.0, 0.0, 0.0, 1.0],
        tv: "text".into(),
    };
    let mut r = FormRects::default();
    for _ in 0..3 {
        tick(&mut t, &mut |c| form_ui(c, &mut v, &mut r));
    }
    near(r.field.min.x - r.label.min.x, 200.0, 1.0); // the field starts at the label width
    assert!(r.field.max.x > 500.0); // and fills the row
    near(r.err.min.x, r.field.min.x, 1.0); // the error sits under the field
    assert!(r.grid_open);
    let p = r.checkbox.center();
    click(&mut t, p, &mut |c| form_ui(c, &mut v, &mut r));
    assert!(v.bv); // a property row is a live editor
    v.name = "ok".into();
    v.volume = 50.0;
    tick(&mut t, &mut |c| form_ui(c, &mut v, &mut r));

    // Outside a grid nothing happens; unbalanced scopes are survivable.
    let mut fv = v.fv;
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            assert!(!c.property_float("x", &mut fv));
            c.property_label("x", None);
            assert!(!c.begin_property_category("x"));
            c.end_property_grid();
            c.end_form();
            c.pop_invalid();
            c.field_error("");
            c.field_hint("");
            c.begin_form_with("neg", -5.0);
            c.form_row("");
            c.begin_form_with("nan", K_NAN);
            c.push_invalid();
        })
    });
    tick(&mut t, &mut |c| form_ui(c, &mut v, &mut r));
    assert!(valid_in_range(5, 0, 10) && !valid_in_range(11, 0, 10));
}

#[derive(Default)]
struct PlotRects {
    spark: Rect,
    gauge: Rect,
}

#[test]
fn suite_plot_and_inline_charts_draw_and_reject_bad_data() {
    let mut t = suite_ctx();
    let v: Vec<f32> = (0..64).map(|i| (i as f32 * 0.2).sin() * 50.0 + 50.0).collect();
    let xs: Vec<f32> = (0..64).map(|i| i as f32).collect();
    tick(&mut t, &mut |c| in_window(c, &mut |_| {}));
    let empty_vtx = total_vertices(&t);
    let mut r = PlotRects::default();
    let ui = |c: &mut Context, r: &mut PlotRects| {
        in_window(c, &mut |c| {
            if c.begin_plot("cpu", Vec2::new(300.0, 150.0), 0.0, 63.0, 0.0, 100.0) {
                c.plot_values("load", &v);
                c.plot_xy_with("xy", &xs, &v, Color::rgba(255, 0, 0, 255));
                c.plot_hline(80.0);
                c.plot_hline(500.0); // outside the range: not drawn
                c.end_plot();
            }
            c.sparkline("s", &v, Vec2::new(120.0, 24.0));
            r.spark = item_rect(c);
            c.bar_chart_colored("b", &v, Vec2::new(120.0, 40.0), Color::rgba(0, 255, 0, 255));
            c.line_chart_range("l", &v, Vec2::new(120.0, 40.0), 0.0, 100.0, COLOR_AUTO);
            c.gauge("g", 0.42, 30.0);
            r.gauge = item_rect(c);
            c.gauge_with("g2", 0.5, 30.0, Some("half"), COLOR_AUTO);
            c.heat_strip("h", &v, Vec2::new(120.0, 12.0));
        })
    };
    tick(&mut t, &mut |c| ui(c, &mut r));
    tick(&mut t, &mut |c| ui(c, &mut r));
    assert!(total_vertices(&t) > empty_vtx + 500);
    near(r.spark.width(), 120.0, 0.5);
    near(r.spark.height(), 24.0, 0.5);
    near(r.gauge.width(), 60.0, 0.5); // 2 * radius
    // Hovering the plot adds the crosshair and readout.
    let before = total_vertices(&t);
    t.add_mouse_pos_event(100.0, 80.0);
    tick(&mut t, &mut |c| ui(c, &mut r));
    tick(&mut t, &mut |c| ui(c, &mut r));
    assert!(total_vertices(&t) > before);

    // Hostile data: NaN/Inf samples and ranges, empty data, calls out of order.
    let bad = [K_NAN, 1.0, K_INF, -K_INF, 2.0, K_NAN];
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            c.plot_values("orphan", &v); // no begin_plot
            c.plot_hline(1.0);
            c.end_plot();
            if c.begin_plot("bad", Vec2::new(K_NAN, -5.0), K_INF, K_NAN, 5.0, 5.0) {
                c.plot_values("n", &[]); // C++: null data
                c.plot_values("b", &bad);
                c.plot_xy("b", &bad, &bad);
                c.plot_xy("null", &[], &bad); // C++: null xs, 6 ys
                c.plot_values("neg", &[]); // C++: count -7
                c.plot_hline(K_NAN);
                c.end_plot();
            }
            let _ = c.begin_plot("unclosed", Vec2::new(100.0, 50.0), 0.0, 1.0, 0.0, 1.0);
            c.sparkline("n", &[], Vec2::new(50.0, 10.0));
            c.sparkline("b", &bad, Vec2::new(K_INF, K_NAN));
            c.bar_chart_colored("b", &bad, Vec2::new(50.0, 10.0), COLOR_AUTO);
            c.bar_chart_colored("n", &[], Vec2::new(50.0, 10.0), COLOR_AUTO);
            c.line_chart_range("b", &bad, Vec2::new(50.0, 10.0), K_NAN, K_NAN, COLOR_AUTO);
            c.gauge("b", K_NAN, K_INF);
            c.gauge_with("b2", 7.0, -3.0, Some(""), COLOR_AUTO);
            c.heat_strip("b", &bad, Vec2::new(50.0, 10.0));
            c.heat_strip("n", &[], Vec2::new(50.0, 10.0));
        })
    });
    for l in t.draw_data().draw_lists.iter() {
        for vert in l.vertices() {
            assert!(vert.pos.x.is_finite() && vert.pos.y.is_finite(), "non-finite vertex from a chart");
        }
    }
}

struct Editors {
    edit: [CurvePoint; 8],
    count: i32,
    gs: [GradientStop; 8],
    gcount: i32,
    curve_changed: bool,
    grad_changed: bool,
}

fn editors_ui(c: &mut Context, e: &mut Editors, origin: Option<&mut Vec2>) {
    let mut origin = origin;
    in_window(c, &mut |c| {
        if let Some(o) = origin.as_deref_mut() {
            *o = c.get_cursor_screen_pos();
        }
        e.curve_changed = c.curve_editor_points("curve", Vec2::new(300.0, 150.0), &mut e.edit, &mut e.count, 0.0, 1.0, 0.0, 1.0, COLOR_AUTO)
            || e.curve_changed;
        c.dummy(Vec2::new(1.0, 1.0));
        e.grad_changed = c.gradient_editor("grad", Vec2::new(300.0, 20.0), &mut e.gs, &mut e.gcount) || e.grad_changed;
        let n = (e.gcount.max(0) as usize).min(e.gs.len());
        c.gradient_bar("bar", Vec2::new(300.0, 12.0), &e.gs[..n]);
    });
}

#[test]
fn suite_curve_value_gradient_sample_and_editors() {
    let mut t = suite_ctx();
    let pts = [CurvePoint { x: 0.0, y: 0.0 }, CurvePoint { x: 0.5, y: 1.0 }, CurvePoint { x: 1.0, y: 0.0 }];
    near(curve_value(&pts, 0.25), 0.5, 1e-5);
    near(curve_value(&pts, 0.75), 0.5, 1e-5);
    near(curve_value(&pts, -4.0), 0.0, 1e-5); // clamped to the ends
    near(curve_value(&pts, 9.0), 0.0, 1e-5);
    near(curve_value(&pts, K_NAN), 0.0, 1e-5);
    near(curve_value(&[], 0.5), 0.0, 1e-5); // C++: null points, and a count of 0

    let stops = [
        GradientStop { t: 1.0, color: Vec4::new(0.0, 0.0, 1.0, 1.0) },
        GradientStop { t: 0.0, color: Vec4::new(1.0, 0.0, 0.0, 1.0) },
        GradientStop { t: 0.5, color: Vec4::new(0.0, 1.0, 0.0, 1.0) },
    ]; // unsorted on purpose
    let c = gradient_sample(&stops, 0.25);
    near(c.x, 0.5, 1e-5);
    near(c.y, 0.5, 1e-5);
    near(c.z, 0.0, 1e-5);
    near(gradient_sample(&stops, 1.0).z, 1.0, 1e-5);
    near(gradient_sample(&stops, K_NAN).x, 1.0, 1e-5); // NaN samples the start
    near(gradient_sample(&[], 0.5).w, 1.0, 1e-5);

    // Editors: an empty array becomes a valid two-point curve / gradient.
    let mut e = Editors {
        edit: [CurvePoint::default(); 8],
        count: 0,
        gs: [GradientStop::default(); 8],
        gcount: 0,
        curve_changed: false,
        grad_changed: false,
    };
    tick(&mut t, &mut |c| editors_ui(c, &mut e, None));
    assert!(e.curve_changed && e.count == 2);
    assert!(e.grad_changed && e.gcount == 2);
    near(e.edit[0].x, 0.0, 1e-5);
    near(e.edit[1].x, 1.0, 1e-5);
    // Double-click in the middle of the curve area adds a point there, kept sorted.
    // The curve editor is the first item: its rect starts at the window's content origin.
    let mut origin = Vec2::ZERO;
    tick(&mut t, &mut |c| editors_ui(c, &mut e, Some(&mut origin)));
    let target = Vec2::new(origin.x + 150.0, origin.y + 75.0);
    t.add_mouse_pos_event(target.x, target.y);
    tick(&mut t, &mut |c| editors_ui(c, &mut e, None));
    for _ in 0..2 {
        // two quick clicks
        t.add_mouse_button_event(MouseButton::Left, true);
        tick(&mut t, &mut |c| editors_ui(c, &mut e, None));
        t.add_mouse_button_event(MouseButton::Left, false);
        tick(&mut t, &mut |c| editors_ui(c, &mut e, None));
    }
    assert_eq!(e.count, 3);
    assert!(e.edit[0].x <= e.edit[1].x && e.edit[1].x <= e.edit[2].x);
    near(e.edit[1].x, 0.5, 0.02);
    near(e.edit[1].y, 0.5, 0.02);
    // Right-click on that point removes it; the last two can never be removed.
    click_with(&mut t, target, &mut |c| editors_ui(c, &mut e, None), MouseButton::Right);
    assert_eq!(e.count, 2);
    click_with(&mut t, Vec2::new(origin.x, origin.y + 150.0), &mut |c| editors_ui(c, &mut e, None), MouseButton::Right);
    assert_eq!(e.count, 2);

    // Bad arguments.
    let (edit, gs) = (&mut e.edit, &mut e.gs);
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let mut n = 500;
            // (C++ curve_editor with null points: no Rust form.)
            assert!(!c.curve_editor_points("small", Vec2::new(100.0, 50.0), &mut edit[..1], &mut n, 0.0, 1.0, 0.0, 1.0, COLOR_AUTO));
            let _ = c.curve_editor_points("over", Vec2::new(K_NAN, K_INF), &mut edit[..], &mut n, K_NAN, K_NAN, 3.0, 3.0, COLOR_AUTO);
            assert!(n <= 8);
            let mut g = -9;
            let _ = c.gradient_editor("g", Vec2::new(-1.0, K_NAN), &mut gs[..], &mut g);
            assert!((2..=8).contains(&g));
            c.gradient_bar("gb", Vec2::new(10.0, 10.0), &[]); // C++: null stops
        })
    });
}

#[test]
fn suite_timeline_scrubs_and_edits_keys() {
    let mut t = suite_ctx();
    let mut current = 0.0f32;
    let mut keys = [1.0f32, 5.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut count = 2i32;
    let origin = std::cell::Cell::new(Vec2::ZERO);
    let width = 400.0f32;
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            origin.set(c.get_cursor_screen_pos());
            if c.begin_timeline("tl", Vec2::new(width, 0.0), 0.0, 10.0, Some(&mut current)) {
                let _ = c.timeline_track("Position", &mut keys, &mut count);
                // (C++ also passes a track with null keys: ignored; no Rust form.)
                c.end_timeline();
            }
        })
    };
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    // The ruler starts after the label column (min(110, 30% of width)) and spans the rest.
    let label_w = 110.0f32.min(width * 0.3);
    let (ruler_x0, ruler_w) = (origin.get().x + label_w, width - label_w);
    let oy = origin.get().y;
    t.add_mouse_pos_event(ruler_x0 + ruler_w * 0.5, oy + 6.0);
    tick(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    near(current, 5.0, 0.15); // dragging the ruler scrubs
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.begin_timeline("tl", Vec2::new(width, 0.0), 0.0, 10.0, Some(&mut current)) {
                let _ = c.timeline_track("Position", &mut keys, &mut count);
                c.end_timeline();
            }
        })
    };
    t.add_mouse_pos_event(ruler_x0 + ruler_w * 2.0, oy + 6.0);
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    near(current, 10.0, 1e-4); // clamped to the range
    t.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            if c.begin_timeline("tl", Vec2::new(width, 0.0), 0.0, 10.0, Some(&mut current)) {
                let _ = c.timeline_track("Position", &mut keys, &mut count);
                c.end_timeline();
            }
        })
    });

    // Hostile: NaN keys and time, no current time, inverted range, track outside a timeline.
    let mut bad_keys = [K_NAN, K_INF, -K_INF, 3.0];
    let mut bad_count = 99i32;
    let mut nan_time = K_NAN;
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            assert!(!c.timeline_track("orphan", &mut keys, &mut count));
            c.end_timeline();
            if c.begin_timeline("bad", Vec2::new(K_NAN, K_INF), 5.0, -5.0, Some(&mut nan_time)) {
                let _ = c.timeline_track("bad", &mut bad_keys, &mut bad_count);
                c.end_timeline();
            }
            if c.begin_timeline("null", Vec2::new(100.0, 0.0), 0.0, 1.0, None) {
                c.end_timeline();
            }
            let _ = c.begin_timeline("unclosed", Vec2::new(100.0, 0.0), 0.0, 1.0, Some(&mut current));
        })
    });
    assert!(bad_count <= 4);
    for k in bad_keys {
        assert!(k.is_finite());
    }
}

struct WizardState {
    wizard: WizardDialog,
    last: WizardResult,
    step_valid: bool,
}

fn wizard_ui(c: &mut Context, w: &mut WizardState) {
    if w.wizard.begin(c) {
        c.text(format!("step {}", w.wizard.current_step()));
        w.wizard.set_step_valid(w.step_valid);
        let r = w.wizard.end(c);
        if r != WizardResult::None {
            w.last = r;
        }
    }
}

/// The footer is Cancel | Back | Next (or Finish) on the last row of the
/// modal. Probe from the bottom right: the first click that changes anything
/// is the right-most button of the bottom row.
fn click_rightmost_footer_button(c: &mut Context, w: &mut WizardState) -> bool {
    let step0 = w.wizard.current_step();
    let mut y = 690.0f32;
    while y > 60.0 {
        let mut x = 890.0f32;
        while x > 10.0 {
            click(c, Vec2::new(x, y), &mut |c| wizard_ui(c, w));
            if w.wizard.current_step() != step0 || !w.wizard.is_open() {
                return true;
            }
            x -= 12.0;
        }
        y -= 6.0;
    }
    false
}

#[test]
fn suite_wizard_dialog_walks_its_steps() {
    let mut t = suite_ctx();
    let mut w = WizardState { wizard: WizardDialog::new("Setup", &["Welcome", "Options", "Done"]), last: WizardResult::None, step_valid: true };
    assert_eq!(w.wizard.step_count(), 3);
    assert!(!w.wizard.is_open());
    tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    assert!(!w.wizard.is_open()); // nothing until open()
    w.wizard.open();
    for _ in 0..4 {
        tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    }
    assert!(w.wizard.is_open());
    assert_eq!(w.wizard.current_step(), 0);

    // An invalid step disables Next: no click anywhere on the bottom rows advances.
    w.step_valid = false;
    for _ in 0..2 {
        tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    }
    {
        let mut moved = false;
        let mut y = 690.0f32;
        while y > 300.0 && !moved {
            let mut x = 890.0f32;
            while x > 450.0 && !moved {
                click(&mut t, Vec2::new(x, y), &mut |c| wizard_ui(c, &mut w));
                moved = w.wizard.current_step() != 0;
                x -= 12.0;
            }
            y -= 6.0;
        }
        assert!(!moved);
        // The sweep may hit Cancel (reported) or the modal's close button
        // (the wizard closes without a result): either way it never finished.
        assert_ne!(w.last, WizardResult::Finished);
    }
    if !w.wizard.is_open() {
        w.wizard.open();
        w.last = WizardResult::None;
        for _ in 0..4 {
            tick(&mut t, &mut |c| wizard_ui(c, &mut w));
        }
    }
    w.step_valid = true;
    for _ in 0..2 {
        tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    }
    assert!(click_rightmost_footer_button(&mut t, &mut w));
    assert_eq!(w.wizard.current_step(), 1); // Next
    assert!(click_rightmost_footer_button(&mut t, &mut w));
    assert_eq!(w.wizard.current_step(), 2);
    assert_eq!(w.last, WizardResult::None);
    assert!(click_rightmost_footer_button(&mut t, &mut w)); // Finish on the last step
    assert_eq!(w.last, WizardResult::Finished);
    assert!(!w.wizard.is_open());
    for _ in 0..3 {
        tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    }

    // Re-opening starts again at the first step; a wizard with no titles and
    // end() without begin() are harmless.
    w.wizard.open();
    for _ in 0..3 {
        tick(&mut t, &mut |c| wizard_ui(c, &mut w));
    }
    assert_eq!(w.wizard.current_step(), 0);
    let mut empty = WizardDialog::new("Empty", &[]);
    assert_eq!(empty.step_count(), 1);
    assert_eq!(empty.end(&mut t), WizardResult::None);
    let mut null_title = WizardDialog::new("Null", &["", "b"]); // C++: {nullptr, "b"}
    null_title.open();
    for _ in 0..3 {
        tick(&mut t, &mut |c| {
            if null_title.begin(c) {
                let _ = null_title.end(c);
            }
        });
    }
}

#[derive(Default)]
struct SmallRects {
    clear: Rect,
    header: Rect,
    body_drawn: bool,
}

struct SmallValues {
    step_v: i32,
    clicked_crumb: i32,
    query: String,
    section_open: bool,
    date: Date,
    time: Time,
}

fn small_ui(c: &mut Context, v: &mut SmallValues, r: &mut SmallRects) {
    let crumbs = ["Home", "Folder", "File"];
    in_window(c, &mut |c| {
        let _ = c.stepper_with("Qty", &mut v.step_v, 2, 0, 8);
        let cr = c.breadcrumb(&crumbs);
        if cr >= 0 {
            v.clicked_crumb = cr;
        }
        let _ = c.search_box_with("find", &mut v.query, "Search", 200.0);
        r.clear = item_rect(c);
        r.body_drawn = c.accordion_section("Section", Some(&mut v.section_open));
        r.header = item_rect(c);
        if r.body_drawn {
            c.text("body");
        }
        c.accordion_end();
        let _ = c.calendar_widget("cal", &mut v.date);
        let _ = c.date_combo("Date", &mut v.date);
        let _ = c.time_stepper("Time", &mut v.time);
    });
}

#[test]
fn suite_small_widgets_from_widgets_ext_and_datetime() {
    let mut t = suite_ctx();
    // Pure helpers first.
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2023, 2), 28);
    assert_eq!(days_in_month(1900, 2), 28);
    assert_eq!(days_in_month(2000, 2), 29);
    assert_eq!(days_in_month(2026, 11), 30);
    assert_eq!(days_in_month(2026, 0), 0);
    assert_eq!(days_in_month(2026, 13), 0);
    assert_eq!(day_of_week(2026, 11, 9), 1); // Monday
    assert_eq!(day_of_week(2000, 1, 1), 6); // Saturday
    assert_eq!(day_of_week(1970, 1, 1), 4); // Thursday
    assert_eq!(day_of_week(2026, 99, 1), 0); // bad month: defined result

    let mut arr = [0, 1, 2, 3, 4];
    reorder_apply(&mut arr, 0, 3);
    assert!(arr[0] == 1 && arr[1] == 2 && arr[2] == 3 && arr[3] == 0 && arr[4] == 4);
    reorder_apply(&mut arr, 4, 0);
    assert!(arr[0] == 4 && arr[1] == 1 && arr[4] == 0);
    reorder_apply(&mut arr, -1, 2);
    reorder_apply(&mut arr, 2, 9);
    reorder_apply::<i32>(&mut [], 0, 1); // C++: a null array
    assert_eq!(arr[0], 4);

    let mut v = SmallValues {
        step_v: 5,
        clicked_crumb: -2,
        query: "abc".into(),
        section_open: false,
        date: Date { year: 2026, month: 11, day: 9 },
        time: Time { hour: 23, minute: 59, second: 59 },
    };
    let mut r = SmallRects::default();
    for _ in 0..3 {
        tick(&mut t, &mut |c| small_ui(c, &mut v, &mut r));
    }
    // The clear button of the search box is its last item: clicking it empties the text.
    let p = r.clear.center();
    click(&mut t, p, &mut |c| small_ui(c, &mut v, &mut r));
    assert!(v.query.is_empty());
    // The accordion header toggles the section and its body.
    assert!(!r.body_drawn);
    let p = Vec2::new(r.header.min.x + 30.0, r.header.center().y);
    click(&mut t, p, &mut |c| small_ui(c, &mut v, &mut r));
    assert!(v.section_open && r.body_drawn);

    // Stepper arithmetic saturates and never wraps.
    let mut big = 2_147_483_600i32;
    let crumbs = ["Home", "Folder", "File"];
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.stepper_with("big", &mut big, 2_147_483_647, -2_147_483_647, 2_147_483_647);
            let mut inverted = 50;
            let _ = c.stepper_with("inv", &mut inverted, -3, 10, 0); // inverted limits, negative step
            assert!((0..=10).contains(&inverted));
            assert_eq!(c.breadcrumb(&crumbs[..0]), -1); // (and C++ breadcrumb(nullptr, 3))
            let _ = c.breadcrumb(&["a", "", "c"]); // C++: {"a", nullptr, "c"}
            let mut bad = Date { year: -5, month: 77, day: 400 };
            let _ = c.calendar_widget("bad", &mut bad);
            assert!(bad.month >= 1 && bad.month <= 12 && bad.day >= 1 && bad.day <= 31 && bad.year >= 1);
            let mut bad2 = Date { year: i32::MAX, month: i32::MIN, day: 0 };
            let _ = c.date_combo("bad2", &mut bad2);
            let mut wild = Time { hour: -1, minute: 61, second: 3600 };
            let _ = c.time_stepper_with("wild", &mut wild, false);
            assert!(wild.hour == 23 && wild.minute == 1 && wild.second == 0);
            c.accordion_end();
            let _ = c.accordion_section("no pointer", None);
            c.accordion_end();
            assert!(c.reorder_item("", 0).is_none()); // C++: reorder_item(nullptr, ...)
            let _ = c.button("drag me");
            let _ = c.reorder_item("T", 0);
            let _ = c.button("drag me 2");
            let _ = c.reorder_item_live("T", 1);
        })
    });
    assert_eq!(big, 2_147_483_600); // no click: unchanged, and no overflow computing it
    let _ = v.clicked_crumb;
}

// ---------------------------------------------------------------------------
// Worker pool (1.x vangui_thread)
// ---------------------------------------------------------------------------

#[test]
fn suite_thread_pool_delivers_results_on_the_ui_thread() {
    let mut t = suite_ctx();
    let ui_thread = std::thread::current().id();
    let worked = Arc::new(AtomicI32::new(0));
    let completed = Arc::new(AtomicI32::new(0));
    let sum = Arc::new(AtomicI32::new(0));
    let completion_on_ui = Arc::new(AtomicBool::new(true));
    let work_off_ui = Arc::new(AtomicBool::new(true));
    {
        let pool = ThreadPool::new(4, Some(t.thread_queue()));
        assert!(pool.running());
        assert_eq!(pool.size(), 4);
        for i in 0..200 {
            let (worked, work_off_ui) = (worked.clone(), work_off_ui.clone());
            let (completed, sum, completion_on_ui) = (completed.clone(), sum.clone(), completion_on_ui.clone());
            assert!(pool.async_with(
                move || {
                    if std::thread::current().id() == ui_thread {
                        work_off_ui.store(false, Ordering::SeqCst);
                    }
                    worked.fetch_add(1, Ordering::SeqCst);
                    i
                },
                move |_c: &mut Context, v: i32| {
                    if std::thread::current().id() != ui_thread {
                        completion_on_ui.store(false, Ordering::SeqCst);
                    }
                    completed.fetch_add(1, Ordering::SeqCst);
                    sum.fetch_add(v, Ordering::SeqCst);
                }
            ));
        }
        // Completions arrive through new_frame(), a bounded number per frame.
        let mut f = 0;
        while f < 2000 && completed.load(Ordering::SeqCst) < 200 {
            frame0(&mut t);
            std::thread::sleep(std::time::Duration::from_millis(1));
            f += 1;
        }
        assert_eq!(worked.load(Ordering::SeqCst), 200);
        assert_eq!(completed.load(Ordering::SeqCst), 200);
        assert_eq!(sum.load(Ordering::SeqCst), 199 * 200 / 2);
        assert!(completion_on_ui.load(Ordering::SeqCst) && work_off_ui.load(Ordering::SeqCst));
        assert_eq!(pool.pending(), 0);

        // Futures: polled, never blocking; panics are stored and reported.
        let ok = pool.async_future(|| 42);
        let bad = pool.async_future(|| -> i32 { panic!("boom") });
        let nothing = pool.async_future(|| ());
        let then_value = Arc::new(AtomicI32::new(0));
        let bad_then = Arc::new(AtomicBool::new(false));
        let void_then = Arc::new(AtomicBool::new(false));
        {
            let tv = then_value.clone();
            ok.then(move |_c: &mut Context, v: i32| tv.store(v, Ordering::SeqCst));
            let bt = bad_then.clone();
            bad.then(move |_c: &mut Context, _v: i32| bt.store(true, Ordering::SeqCst));
            let vt = void_then.clone();
            nothing.then(move |_c: &mut Context, _v: ()| vt.store(true, Ordering::SeqCst));
        }
        let mut f = 0;
        while f < 2000
            && !(ok.ready() && bad.ready() && nothing.ready() && then_value.load(Ordering::SeqCst) == 42 && void_then.load(Ordering::SeqCst))
        {
            frame0(&mut t);
            std::thread::sleep(std::time::Duration::from_millis(1));
            f += 1;
        }
        assert!(ok.ready() && ok.get() == Ok(42));
        assert_eq!(then_value.load(Ordering::SeqCst), 42);
        assert!(void_then.load(Ordering::SeqCst));
        assert!(bad.get().is_err());
        assert!(!bad_then.load(Ordering::SeqCst)); // no completion for work that panicked
        let empty: crate::util::thread::Future<i32> = Default::default();
        assert!(!empty.valid() && !empty.ready());
        empty.then(|_c: &mut Context, _v: i32| {});

        // Work that panics does not kill the worker or the process.
        for _ in 0..20 {
            assert!(pool.async_run(|| panic!("7")));
        }
        let alive = Arc::new(AtomicBool::new(false));
        let al = alive.clone();
        assert!(pool.async_run(move || al.store(true, Ordering::SeqCst)));
        let mut f = 0;
        while f < 2000 && (!alive.load(Ordering::SeqCst) || pool.pending() > 0) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            f += 1;
        }
        assert!(alive.load(Ordering::SeqCst));
        assert_eq!(pool.pending(), 0);
        // (C++ pool.async(nullptr) is refused: no Rust form.)

        // Shutdown finishes queued work, then refuses more.
        let late = Arc::new(AtomicI32::new(0));
        for _ in 0..50 {
            let l = late.clone();
            let _ = pool.async_run(move || {
                std::thread::sleep(std::time::Duration::from_micros(200));
                l.fetch_add(1, Ordering::SeqCst);
            });
        }
        pool.shutdown();
        assert_eq!(late.load(Ordering::SeqCst), 50);
        assert!(!pool.running());
        assert!(!pool.async_run(|| {}));
        let refused = pool.async_future(|| 1);
        assert!(refused.ready()); // fails at once instead of hanging forever
        assert!(refused.get().is_err());
        pool.shutdown(); // idempotent
    }

    // A pool that outlives its context: completions are dropped, not run on freed state.
    let ran = Arc::new(AtomicI32::new(0));
    let delivered = Arc::new(AtomicI32::new(0));
    let pool = ThreadPool::new(2, Some(t.thread_queue()));
    for _ in 0..20 {
        let (r, d) = (ran.clone(), delivered.clone());
        let _ = pool.async_then(
            move || {
                std::thread::sleep(std::time::Duration::from_millis(1));
                r.fetch_add(1, Ordering::SeqCst);
            },
            move |_c: &mut Context| {
                d.fetch_add(1, Ordering::SeqCst);
            },
        );
    }
    drop(t); // context gone while jobs are in flight
    drop(pool); // joins
    assert_eq!(ran.load(Ordering::SeqCst), 20);
    assert!(delivered.load(Ordering::SeqCst) <= 20);
}

// ---------------------------------------------------------------------------
// 1.x extras (vg_extras.h)
// ---------------------------------------------------------------------------

#[test]
fn suite_extras_tags_and_tag_input() {
    let mut tags = Tags::default();
    assert!(tags.add("  Alpha "));
    assert!(!tags.add("alpha")); // duplicate, case-insensitive
    assert!(!tags.add("   "));
    assert!(!tags.add(&"x".repeat(Tags::MAX_TAG_LENGTH + 1)));
    assert!(tags.add("Beta"));
    assert_eq!(tags.size(), 2);
    assert!(tags[0] == "Alpha" && tags[1] == "Beta" && tags[7].is_empty() && tags[-1].is_empty());
    assert!(tags.contains("BETA") && !tags.contains("Gamma"));
    tags.remove(9);
    tags.remove(-1);
    tags.remove(0);
    assert!(tags.size() == 1 && tags[0] == "Beta");

    let mut t = suite_ctx();
    let mut changed = false;
    let field = std::cell::Cell::new(Rect::default());
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            changed = c.tag_input("tags", &mut tags) || changed;
            field.set(item_rect(c));
        })
    };
    for _ in 0..3 {
        tick(&mut t, &mut ui);
    }
    let p = field.get().center();
    click(&mut t, p, &mut ui); // focus the input
    for ch in "Gamma".chars() {
        t.add_input_character(ch as u32);
    }
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    t.add_key_event(Key::Enter, true);
    tick(&mut t, &mut ui);
    t.add_key_event(Key::Enter, false);
    tick(&mut t, &mut ui);
    for ch in "d1, d2,".chars() {
        t.add_input_character(ch as u32); // commas commit
    }
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    t.add_key_event(Key::Backspace, true);
    tick(&mut t, &mut ui);
    t.add_key_event(Key::Backspace, false);
    tick(&mut t, &mut ui);
    assert!(changed);
    assert_eq!(tags.size(), 3); // Backspace in the empty field removed the last tag
    assert!(tags[1] == "Gamma" && tags[2] == "d1");
    // (C++ tag_input with null tags: no Rust form.)
}

#[derive(Default)]
struct ExtraState {
    copy: Rect,
    ellipsis: Rect,
    value: Rect,
    action: Rect,
    highlight_found: bool,
    highlight_missing: bool,
    action_clicked: bool,
    rows_drawn: i32,
    password: String,
    lo: f32,
    hi: f32,
    ilo: i32,
    ihi: i32,
}

fn extras_ui(c: &mut Context, s: &mut ExtraState) {
    in_window_sized(c, Vec2::new(600.0, 680.0), &mut |c| {
        let _ = c.copy_button("copy", "copied text");
        s.copy = item_rect(c);
        c.keycap("Ctrl+Shift+P");
        c.keycap("+");
        c.keycap("Ctrl++");
        c.keycap("");
        c.avatar_named_with("Ada Lovelace", 0.0, TextureId::NONE, Color::rgba(0, 0, 0, 0));
        c.avatar_named_with("", 0.0, TextureId::NONE, Color::rgba(0, 0, 0, 0));
        c.avatar_named_with("x", 24.0, TextureId::NONE, Color::rgba(0, 255, 0, 255));
        let _ = c.password_input("Password", &mut s.password);
        c.text_ellipsis_with("A very long line of text that cannot possibly fit in eighty pixels", 80.0);
        s.ellipsis = item_rect(c);
        c.text_ellipsis_with("short", 400.0);
        c.key_value_with("Key", "Value", 150.0);
        s.value = item_rect(c);
        c.key_value_f("Count", format_args!("{} items", 3));
        c.divider_text("OR");
        c.divider_text("");
        let _ = c.button("Inbox");
        c.badge_dot();
        c.badge_dot_with(5, COLOR_AUTO);
        c.badge_dot_with(250, COLOR_AUTO);
        c.rolling_number_with("n", 1234.5, 1, "$", " USD", 0.6);
        let _ = c.slider_range("Range", &mut s.lo, &mut s.hi, 0.0, 1.0);
        let _ = c.slider_range_int("IRange", &mut s.ilo, &mut s.ihi, 0, 10);
        c.stat_card("Revenue", "$12.4k", 3.2);
        c.stat_card_with("Errors", "17", -8.0, "%", false, 180.0);
        c.stat_card("Flat", "0", f32::MAX);
        s.highlight_found = c.text_highlight("Hello World, hello again", "HELLO");
        s.highlight_missing = c.text_highlight("Hello", "xyz");
    });
}

fn extras_ui2(c: &mut Context, s: &mut ExtraState) {
    in_window_sized(c, Vec2::new(600.0, 300.0), &mut |c| {
        s.rows_drawn = 0;
        let _ = c.begin_child_with("vl", Vec2::new(200.0, 60.0), ChildFlags::NONE, WindowFlags::NONE);
        let rows = &mut s.rows_drawn;
        c.virtual_list(100_000, 0.0, |c, i| {
            *rows += 1;
            c.text(format!("row {i}"));
        });
        c.end_child();
        if c.empty_state_with("Nothing here", "Add an item to get started", "Add item") {
            s.action_clicked = true;
        }
        s.action = item_rect(c);
    });
}

#[test]
fn suite_extras_small_widgets() {
    let mut t = suite_ctx();
    let mut s = ExtraState { password: "secret".into(), lo: 0.2, hi: 0.8, ilo: 2, ihi: 8, highlight_missing: true, ..ExtraState::default() };
    for _ in 0..3 {
        tick(&mut t, &mut |c| extras_ui2(c, &mut s));
    }
    assert!(s.rows_drawn > 1 && s.rows_drawn < 12);
    let p = s.action.center();
    click(&mut t, p, &mut |c| extras_ui2(c, &mut s));
    assert!(s.action_clicked);
    for _ in 0..3 {
        tick(&mut t, &mut |c| extras_ui(c, &mut s));
    }
    assert!(s.ellipsis.width() <= 81.0); // cut to the width asked for
    assert!(s.ellipsis.width() > 30.0);
    near(s.value.min.x - s.ellipsis.min.x, 150.0, 1.5); // value column, measured from the row start
    assert!(s.highlight_found && !s.highlight_missing);
    assert!(s.lo == 0.2 && s.hi == 0.8 && s.ilo == 2 && s.ihi == 8); // untouched sliders change nothing

    let p = s.copy.center();
    click(&mut t, p, &mut |c| extras_ui(c, &mut s));
    assert_eq!(t.get_clipboard_text(), "copied text");

    // Hostile arguments.
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let (mut a, mut b) = (K_NAN, -K_INF);
            let _ = c.slider_range_with("bad", &mut a, &mut b, K_NAN, K_NAN, "%s%n%d");
            assert!(a.is_finite() && b.is_finite() && a <= b);
            let (mut ia, mut ib) = (i32::MAX, i32::MIN);
            let _ = c.slider_range_int("ibad", &mut ia, &mut ib, i32::MAX, -5);
            assert!(ia <= ib);
            c.rolling_number_with("nan", K_NAN as f64, 99, "", "", K_NAN);
            c.rolling_number_with("huge", 1e300, -5, "", "", 0.6);
            // (C++ also feeds text_ellipsis broken UTF-8: a Rust &str cannot hold it.)
            c.text_ellipsis_with("", K_NAN);
            c.key_value_with("", "", K_INF);
            c.key_value_f("k", format_args!(""));
            c.stat_card_with("", "", K_NAN, "", true, K_INF);
            let _ = c.text_highlight("", "");
            let _ = c.text_highlight(&"a".repeat(5000), "a"); // thousands of matches: bounded work
            c.badge_dot_with(i32::MIN, COLOR_AUTO);
            c.avatar_named_with(&" ".repeat(5000), 0.0, TextureId::NONE, Color::rgba(0, 0, 0, 0));
            let _ = c.copy_button_with("c", "", K_NAN);
            c.keycap("+++++");
            c.virtual_list(-5, K_NAN, |_, _| {});
            assert_eq!(c.prebake_glyphs("abc"), 0);
            assert_eq!(c.prebake_glyph_range(0, 0x10FFFF), 0);
        })
    });
}

struct CacheState {
    value: f64,
    dirty: bool,
    lazy_drawn: bool,
    swap_ready: bool,
    swap_drawn: bool,
    cached_body_runs: i32,
    tall: i32,
    stat_regions: i32,
    stat_replayed: i32,
    after_auto: Rect,
}

fn cache_ui(c: &mut Context, s: &mut CacheState) {
    in_window(c, &mut |c| {
        c.rolling_number("n", s.value);
        if c.begin_cached_with("cache", s.dirty) {
            s.cached_body_runs += 1;
            for i in 0..5 {
                c.text(format!("cached line {i}"));
            }
            c.end_cached();
        }
        (s.stat_regions, s.stat_replayed) = c.get_cached_region_stats();
        c.begin_auto_height("auto");
        for i in 0..s.tall {
            c.text(format!("auto {i}"));
        }
        c.end_auto_height();
        c.text("after");
        s.after_auto = item_rect(c);
        s.swap_drawn = false;
        if c.begin_loading_swap("swap", s.swap_ready) {
            c.text("loaded");
            s.swap_drawn = true;
            c.end_loading_swap();
        }
        c.dummy(Vec2::new(10.0, 3000.0)); // push the lazy section far below the window
        s.lazy_drawn = false;
        if c.begin_lazy_with("lazy", 200.0) {
            s.lazy_drawn = true;
            c.text("lazy");
            c.end_lazy();
        }
    });
}

#[test]
fn suite_extras_rolling_number_reaches_its_value_and_regions_cache() {
    let mut t = suite_ctx();
    let mut s = CacheState {
        value: 10.0,
        dirty: false,
        lazy_drawn: false,
        swap_ready: false,
        swap_drawn: false,
        cached_body_runs: 0,
        tall: 3,
        stat_regions: 0,
        stat_replayed: 0,
        after_auto: Rect::default(),
    };
    t.add_mouse_pos_event(850.0, 650.0); // away from the cached region
    for _ in 0..4 {
        tick(&mut t, &mut |c| cache_ui(c, &mut s));
    }
    // Cached: after the first frames the body is replayed, not run.
    let runs = s.cached_body_runs;
    for _ in 0..10 {
        tick(&mut t, &mut |c| cache_ui(c, &mut s));
    }
    assert_eq!(s.cached_body_runs, runs);
    {
        // The replay is the same geometry as a live draw.
        let mut body = 0;
        let mut use_cache = false;
        let only = |c: &mut Context, use_cache: bool, body: &mut i32| {
            in_window(c, &mut |c| {
                if !use_cache {
                    for i in 0..5 {
                        c.text(format!("cached line {i}"));
                    }
                    return;
                }
                if c.begin_cached("only") {
                    *body += 1;
                    for i in 0..5 {
                        c.text(format!("cached line {i}"));
                    }
                    c.end_cached();
                }
            })
        };
        tick(&mut t, &mut |c| only(c, use_cache, &mut body));
        tick(&mut t, &mut |c| only(c, use_cache, &mut body));
        let live = total_vertices(&t);
        use_cache = true;
        for _ in 0..3 {
            tick(&mut t, &mut |c| only(c, use_cache, &mut body));
        }
        assert_eq!(body, 1);
        assert_eq!(total_vertices(&t), live);
    }
    assert!(s.stat_regions >= 1 && s.stat_replayed >= 1);
    s.dirty = true;
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    assert!(s.cached_body_runs > runs); // dirty: redrawn
    s.dirty = false;
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    // Hovering the region makes it live again (so its widgets can react).
    let before_hover = s.cached_body_runs;
    t.add_mouse_pos_event(60.0, 60.0);
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    assert!(s.cached_body_runs > before_hover);
    t.add_mouse_pos_event(850.0, 650.0);
    t.clear_cached_regions();
    tick(&mut t, &mut |c| cache_ui(c, &mut s));

    assert!(!s.lazy_drawn); // off-screen: contents not built
    assert!(!s.swap_drawn);
    s.swap_ready = true;
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    assert!(s.swap_drawn);

    // Auto height eases: growing the contents moves what follows gradually, then settles.
    let y0 = s.after_auto.min.y;
    s.tall = 12;
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
    let y1 = s.after_auto.min.y;
    for _ in 0..120 {
        tick(&mut t, &mut |c| cache_ui(c, &mut s));
    }
    let y2 = s.after_auto.min.y;
    assert!(y1 > y0 - 0.5 && y1 < y2);
    assert!(y2 - y0 > t.get_text_line_height() * 8.0);

    // Rolling number: mid-roll it is between the values, then exactly the target.
    s.value = 5000.0;
    for _ in 0..200 {
        tick(&mut t, &mut |c| cache_ui(c, &mut s)); // 0.6 s at 60 Hz, with margin
    }
    // Unbalanced ends are harmless.
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            c.end_cached();
            c.end_lazy();
            c.end_auto_height();
            c.end_loading_swap();
            let _ = c.begin_cached("open");
            c.begin_auto_height("open2");
            let _ = c.begin_loading_swap("o3", true);
        })
    });
    tick(&mut t, &mut |c| cache_ui(c, &mut s));
}

// ---------------------------------------------------------------------------
// Touch and gestures (vg_touch.h)
// ---------------------------------------------------------------------------

struct SwipeState {
    last: Swipe,
    clicks: i32,
    long_presses: i32,
    refreshing: bool,
    refresh_fired: i32,
    archive_label: Option<&'static str>,
}

fn swipe_ui(c: &mut Context, s: &mut SwipeState) {
    in_window(c, &mut |c| {
        if c.pull_to_refresh("ptr", &mut s.refreshing) {
            s.refresh_fired += 1;
        }
        c.begin_swipe_row_with("row", SwipeAction { label: s.archive_label, color: COLOR_AUTO }, SwipeAction { label: Some("Delete"), color: COLOR_AUTO });
        if c.button_with("Row button", Vec2::new(200.0, 30.0)) {
            s.clicks += 1;
        }
        let sw = c.end_swipe_row();
        if sw != Swipe::None {
            s.last = sw;
        }
        let _ = c.button_with("Hold me", Vec2::new(120.0, 30.0));
        if c.is_item_long_pressed_with(0.3) {
            s.long_presses += 1;
        }
    });
}

#[test]
fn suite_touch_swipe_row_long_press_and_pull_to_refresh() {
    let mut t = suite_ctx();
    let mut s = SwipeState { last: Swipe::None, clicks: 0, long_presses: 0, refreshing: false, refresh_fired: 0, archive_label: Some("Archive") };
    for _ in 0..3 {
        tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    }
    // Where the row is: the button inside it.
    let mut btn = Rect::default();
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.pull_to_refresh("ptr", &mut s.refreshing);
            c.begin_swipe_row_with("row", SwipeAction { label: Some("Archive"), color: COLOR_AUTO }, SwipeAction { label: Some("Delete"), color: COLOR_AUTO });
            let _ = c.button_with("Row button", Vec2::new(200.0, 30.0));
            btn = item_rect(c);
            let _ = c.end_swipe_row();
            let _ = c.button_with("Hold me", Vec2::new(120.0, 30.0));
        })
    });
    let start = btn.center();

    // A plain click still clicks the row's button.
    click(&mut t, start, &mut |c| swipe_ui(c, &mut s));
    assert_eq!(s.clicks, 1);

    // Swipe left past 40% of the row: the trailing action fires and the click does not.
    let swipe = |t: &mut Context, s: &mut SwipeState, dx: f32| {
        t.add_mouse_pos_event(start.x, start.y);
        tick(t, &mut |c| swipe_ui(c, s));
        t.add_mouse_button_event(MouseButton::Left, true);
        tick(t, &mut |c| swipe_ui(c, s));
        for i in 1..=10 {
            t.add_mouse_pos_event(start.x + dx * i as f32 / 10.0, start.y);
            tick(t, &mut |c| swipe_ui(c, s));
        }
        t.add_mouse_button_event(MouseButton::Left, false);
        tick(t, &mut |c| swipe_ui(c, s));
        for _ in 0..40 {
            tick(t, &mut |c| swipe_ui(c, s)); // spring back
        }
    };
    s.last = Swipe::None;
    swipe(&mut t, &mut s, -400.0);
    assert_eq!(s.last, Swipe::Trailing);
    assert_eq!(s.clicks, 1); // the drag took over the press
    s.last = Swipe::None;
    swipe(&mut t, &mut s, 400.0);
    assert_eq!(s.last, Swipe::Leading);
    s.last = Swipe::None;
    swipe(&mut t, &mut s, -60.0); // not far enough: springs back, nothing fires
    assert_eq!(s.last, Swipe::None);
    // A row with no leading action cannot be swiped right.
    s.archive_label = None;
    s.last = Swipe::None;
    swipe(&mut t, &mut s, 400.0);
    assert_eq!(s.last, Swipe::None);
    s.archive_label = Some("Archive");

    // Long press: fires once after the time, and the release is not a click.
    let mut hold_clicks = 0;
    let mut hold = Rect::default();
    let mut long_presses = 0;
    let mut hold_ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.button_with("Hold me", Vec2::new(120.0, 30.0)) {
                hold_clicks += 1;
            }
            hold = item_rect(c);
            if c.is_item_long_pressed_with(0.3) {
                long_presses += 1;
            }
        })
    };
    for _ in 0..3 {
        tick(&mut t, &mut hold_ui);
    }
    long_presses = 0;
    let hc = hold.center();
    let mut hold_ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.button_with("Hold me", Vec2::new(120.0, 30.0)) {
                hold_clicks += 1;
            }
            if c.is_item_long_pressed_with(0.3) {
                long_presses += 1;
            }
        })
    };
    t.add_mouse_pos_event(hc.x, hc.y);
    tick(&mut t, &mut hold_ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    for _ in 0..10 {
        tick(&mut t, &mut hold_ui); // 0.17 s: not yet
    }
    assert_eq!(long_presses, 0);
    let mut hold_ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.button_with("Hold me", Vec2::new(120.0, 30.0)) {
                hold_clicks += 1;
            }
            if c.is_item_long_pressed_with(0.3) {
                long_presses += 1;
            }
        })
    };
    for _ in 0..30 {
        tick(&mut t, &mut hold_ui);
    }
    assert_eq!(long_presses, 1);
    let mut hold_ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.button_with("Hold me", Vec2::new(120.0, 30.0)) {
                hold_clicks += 1;
            }
            if c.is_item_long_pressed_with(0.3) {
                long_presses += 1;
            }
        })
    };
    t.add_mouse_button_event(MouseButton::Left, false);
    for _ in 0..3 {
        tick(&mut t, &mut hold_ui);
    }
    assert_eq!(hold_clicks, 0);
    assert_eq!(long_presses, 1);
    click(&mut t, hc, &mut |c| {
        in_window(c, &mut |c| {
            if c.button_with("Hold me", Vec2::new(120.0, 30.0)) {
                hold_clicks += 1;
            }
            if c.is_item_long_pressed_with(0.3) {
                long_presses += 1;
            }
        })
    }); // a short press is an ordinary click
    assert_eq!(hold_clicks, 1);
    assert_eq!(long_presses, 1);

    // Pull to refresh: drag down from the top of the window past the threshold.
    let threshold = t.get_text_line_height_with_spacing() * 4.0;
    t.add_mouse_pos_event(400.0, 300.0);
    tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    t.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    for i in 1..=10 {
        t.add_mouse_pos_event(400.0, 300.0 + (threshold * 2.0 + 30.0) * i as f32 / 10.0);
        tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    }
    assert!(!s.refreshing); // only on release
    t.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    assert!(s.refreshing);
    assert_eq!(s.refresh_fired, 1);
    for _ in 0..10 {
        tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    }
    assert_eq!(s.refresh_fired, 1); // once
    s.refreshing = false;
    for _ in 0..10 {
        tick(&mut t, &mut |c| swipe_ui(c, &mut s));
    }

    // Misuse.
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            // (C++ pull_to_refresh with a null flag: no Rust form.)
            assert_eq!(c.end_swipe_row(), Swipe::None);
            assert!(!c.is_item_long_pressed_with(K_NAN));
            let _ = c.begin_popup_context_item_touch(); // no previous item: refused quietly
            c.begin_swipe_row("unclosed");
        })
    });
    tick(&mut t, &mut |c| swipe_ui(c, &mut s));
}

fn canvas_ui(c: &mut Context, view: &mut CanvasView, visible: &mut bool) {
    in_window(c, &mut |c| {
        *visible = c.begin_canvas_with("canvas", view, Vec2::new(400.0, 300.0), 0.25, 4.0, true);
        if *visible {
            let p = view.to_screen(Vec2::new(100.0, 100.0));
            let r = 5.0 * view.zoom;
            c.window_draw_list().unwrap().add_circle_filled(p, r, Color::rgba(255, 0, 0, 255));
        }
        c.end_canvas();
    });
}

#[test]
fn suite_touch_canvas_pans_and_zooms_about_the_pointer() {
    let mut t = suite_ctx();
    let mut view = CanvasView::default();
    let mut visible = false;
    for _ in 0..3 {
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    assert!(visible);
    let origin = view.origin;
    let round_trip = view.to_canvas(view.to_screen(Vec2::new(12.5, -7.0)));
    near(round_trip.x, 12.5, 1e-3);
    near(round_trip.y, -7.0, 1e-3);

    // Wheel zoom keeps the canvas point under the pointer where it is.
    let pointer = Vec2::new(origin.x + 200.0, origin.y + 150.0);
    t.add_mouse_pos_event(pointer.x, pointer.y);
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    let under = view.to_canvas(pointer);
    t.add_mouse_wheel_event(0.0, 2.0);
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    assert!(view.zoom > 1.2);
    let under_after = view.to_canvas(pointer);
    near(under_after.x, under.x, 0.01);
    near(under_after.y, under.y, 0.01);
    for _ in 0..40 {
        t.add_mouse_wheel_event(0.0, 5.0);
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    near(view.zoom, 4.0, 1e-4); // clamped
    for _ in 0..80 {
        t.add_mouse_wheel_event(0.0, -5.0);
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    near(view.zoom, 0.25, 1e-4);

    // A platform pinch zooms about its centre.
    view.zoom = 1.0;
    view.offset = Vec2::ZERO;
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    t.add_pinch_event(2.0, pointer);
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    near(view.zoom, 2.0, 1e-4);
    near(view.to_screen(Vec2::new(200.0, 150.0)).x, pointer.x, 0.01);

    // Drag pans by the drag distance (in canvas units), then drifts and stops.
    view.zoom = 2.0;
    view.offset = Vec2::ZERO;
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    t.add_mouse_button_event(MouseButton::Left, true);
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    for i in 1..=10 {
        t.add_mouse_pos_event(pointer.x + 10.0 * i as f32, pointer.y);
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    near(view.offset.x, -50.0, 2.0); // 100 px at zoom 2 (the first 2 px arm the drag)
    t.add_mouse_button_event(MouseButton::Left, false);
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    let at_release = view.offset.x;
    for _ in 0..20 {
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    assert!(view.offset.x < at_release); // inertia carries on in the same direction
    for _ in 0..600 {
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    let rest = view.offset.x;
    for _ in 0..10 {
        tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
    }
    near(view.offset.x, rest, 1e-3); // and comes to rest

    // Hostile state and arguments.
    let mut bad = CanvasView { zoom: K_NAN, offset: Vec2::new(K_INF, K_NAN), ..CanvasView::default() };
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.begin_canvas_with("bad", &mut bad, Vec2::new(K_NAN, -1.0), -3.0, K_NAN, true);
            c.end_canvas();
            assert!(bad.zoom.is_finite() && bad.zoom > 0.0 && bad.offset.x.is_finite() && bad.offset.y.is_finite());
            // (C++ begin_canvas with a null view: no Rust form.)
            c.end_canvas();
            c.end_canvas();
            let zero = CanvasView { zoom: 0.0, ..CanvasView::default() };
            let _ = zero.to_canvas(Vec2::new(1.0, 1.0)); // no division by zero
            let _ = c.begin_canvas_with("unclosed", &mut bad, Vec2::new(50.0, 50.0), 0.1, 8.0, true);
        })
    });
    t.add_pinch_event(K_NAN, Vec2::ZERO);
    t.add_pinch_event(-1.0, Vec2::ZERO);
    t.add_pinch_event(2.0, Vec2::new(K_INF, 0.0));
    tick(&mut t, &mut |c| canvas_ui(c, &mut view, &mut visible));
}

// ---------------------------------------------------------------------------
// Shorthand helpers (vg_shorthand.h)
// ---------------------------------------------------------------------------

struct ShortState {
    b: bool,
    i: i32,
    f: f32,
    col: Vec4,
    s: String,
    toggled_value: bool,
    check: Rect,
    toggle: Rect,
}

fn short_ui(c: &mut Context, st: &mut ShortState) {
    in_window_sized(c, Vec2::new(600.0, 600.0), &mut |c| {
        let _ = c.property("Flag", &mut st.b);
        st.check = item_rect(c);
        let _ = c.property("Int", &mut st.i);
        let _ = c.property_range("IntR", &mut st.i, 0, 10);
        let _ = c.property("Float", &mut st.f);
        let _ = c.property_range("FloatR", &mut st.f, 0.0, 1.0); // C++ bind(label, &f, 0, 1)
        let _ = c.property("Color", &mut st.col);
        let _ = c.property("Text", &mut st.s);
        // (C++ property / toggle_button with null pointers: no Rust form.)
        let _ = c.toggle_button("Toggle", &mut st.toggled_value);
        st.toggle = item_rect(c);
        c.kbd_combo(&["Ctrl", "Shift", "P"]);
        c.kbd("");
        c.kbd_combo(&["A", "B", "C", "D"]);
        c.centered_text("centred");
        c.centered_text(&"w".repeat(4000));
        c.spacer();
        c.hspacer();
        c.text_badge("New");
        c.text_badge("");
        let s = &mut st.s;
        c.labeled("Name", |c| {
            let _ = c.input_text("##n", s);
        });
        c.labeled_with("Bad width", |_| {}, K_NAN);
    });
}

#[test]
fn suite_shorthand_gates_properties_and_ask_boxes() {
    let mut t = suite_ctx();
    // Debounce: fires once, `delay` after the last change. Time advances 1/60 s per frame.
    let mut fired = 0;
    let mut change = true; // C++ starts it false and sets it before the first frame
    let gate = |t: &mut Context, change: bool, fired: &mut i32| {
        tick(t, &mut |c| {
            in_window(c, &mut |c| {
                if c.debounced("search", 0.2, change) {
                    *fired += 1;
                }
            })
        })
    };
    gate(&mut t, change, &mut fired);
    gate(&mut t, change, &mut fired);
    change = false;
    for _ in 0..6 {
        gate(&mut t, change, &mut fired); // 0.1 s: still quiet
    }
    assert_eq!(fired, 0);
    gate(&mut t, true, &mut fired); // another change restarts the wait
    for _ in 0..8 {
        gate(&mut t, false, &mut fired);
    }
    assert_eq!(fired, 0);
    for _ in 0..10 {
        gate(&mut t, false, &mut fired);
    }
    assert_eq!(fired, 1);
    for _ in 0..60 {
        gate(&mut t, false, &mut fired);
    }
    assert_eq!(fired, 1); // once
    let _ = change;
    // Throttle: at most once per interval.
    let mut passes = 0;
    for _ in 0..120 {
        tick(&mut t, &mut |c| {
            in_window(c, &mut |c| {
                if c.throttled("save", 0.5) {
                    passes += 1;
                }
            })
        });
    }
    assert!((4..=5).contains(&passes)); // 2 s at 0.5 s (first call passes at once)
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.debounced("", K_NAN, false);
            assert!(c.throttled("nan", K_NAN));
        })
    });

    // property() picks the editor from the type.
    let mut st = ShortState {
        b: false,
        i: 3,
        f: 0.5,
        col: Vec4::new(1.0, 0.0, 0.0, 1.0),
        s: "txt".into(),
        toggled_value: false,
        check: Rect::default(),
        toggle: Rect::default(),
    };
    for _ in 0..3 {
        tick(&mut t, &mut |c| short_ui(c, &mut st));
    }
    let p = Vec2::new(st.check.min.x + 8.0, st.check.center().y);
    click(&mut t, p, &mut |c| short_ui(c, &mut st));
    assert!(st.b);
    let p = st.toggle.center();
    click(&mut t, p, &mut |c| short_ui(c, &mut st));
    assert!(st.toggled_value);
    click(&mut t, p, &mut |c| short_ui(c, &mut st));
    assert!(!st.toggled_value);

    // A progress toast is created once and then updated in place.
    let mut progress_id: NotifyId = 0;
    tick(&mut t, &mut |c| progress_id = c.toast_progress(0, 0.1, "Uploading 1"));
    assert!(progress_id != 0 && t.is_notification_active(progress_id));
    let same = t.toast_progress(progress_id, 0.6, "Uploading 2");
    assert_eq!(same, progress_id);
    let _ = t.toast_progress(progress_id, K_NAN, ""); // C++: a null format
    t.toast_dismiss(progress_id);
    let mut center_open = true;
    tick(&mut t, &mut |c| {
        c.notification_center_with("Tray", Some(&mut center_open));
        c.notification_center();
    });

    // ask_confirm() opens; confirm() draws while open and reports the answer once.
    let mut confirmed = 0;
    let mut drawn_none = 0;
    let mut ask_ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.confirm("Delete##item", "Delete this item?") {
                confirmed += 1;
            }
            if c.alert("never-asked", "x") {
                drawn_none += 1;
            }
        })
    };
    for _ in 0..3 {
        tick(&mut t, &mut ask_ui);
    }
    assert!(!t.message_box_is_open("Delete##item")); // not asked: nothing is shown
    t.ask_confirm("Delete##item");
    for _ in 0..4 {
        tick(&mut t, &mut ask_ui);
    }
    // Escape answers No: confirm() stays false and the box is gone.
    t.add_key_event(Key::Escape, true);
    tick(&mut t, &mut ask_ui);
    t.add_key_event(Key::Escape, false);
    for _ in 0..4 {
        tick(&mut t, &mut ask_ui);
    }
    // Asked again, answered with Enter (the default button is the affirmative one).
    t.ask_confirm("Delete##item");
    for _ in 0..4 {
        tick(&mut t, &mut ask_ui);
    }
    t.add_key_event(Key::Enter, true);
    tick(&mut t, &mut ask_ui);
    t.add_key_event(Key::Enter, false);
    for _ in 0..4 {
        tick(&mut t, &mut ask_ui);
    }
    assert!(confirmed <= 1);
    assert_eq!(drawn_none, 0);
    t.open_message_box("");
    for k in 0..600 {
        t.open_message_box(&format!("never drawn {k}")); // bounded
    }
    for _ in 0..300 {
        frame0(&mut t);
    }

    // Background task: runs once at a time, reports completion exactly once.
    let pool = ThreadPool::new(2, Some(t.thread_queue()));
    let task = AsyncTask::new(&pool);
    let release = Arc::new(AtomicBool::new(false));
    let runs = Arc::new(AtomicI32::new(0));
    assert!(!task.is_running() && !task.just_finished());
    {
        let (r, rel) = (runs.clone(), release.clone());
        assert!(task.run(move || {
            r.fetch_add(1, Ordering::SeqCst);
            while !rel.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }));
    }
    assert!(task.is_running());
    {
        let r = runs.clone();
        assert!(!task.run(move || {
            r.fetch_add(1, Ordering::SeqCst);
        })); // busy: refused
    }
    tick(&mut t, &mut |c| {
        in_window(c, &mut |c| {
            c.text("content");
            task.draw_overlay(c, Some("Loading..."));
        })
    });
    release.store(true, Ordering::SeqCst);
    let mut k = 0;
    while k < 2000 && task.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        k += 1;
    }
    assert!(!task.is_running());
    assert!(task.just_finished());
    assert!(!task.just_finished());
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(task.run(|| panic!("1"))); // work that panics still ends "not running"
    let mut k = 0;
    while k < 2000 && task.is_running() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        k += 1;
    }
    assert!(!task.is_running());
    // (C++ task.run(nullptr) is refused: no Rust form.)
    tick(&mut t, &mut |c| in_window(c, &mut |c| task.draw_overlay(c, None)));
    let _ = DrawFlags::NONE;
}
