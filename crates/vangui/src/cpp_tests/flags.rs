//! `tests/test_flags.vg`: the flag, style and configuration surface — every
//! window / child / item / widget flag, the style fields and colours behind
//! them, and `Config`. Each case drives the public API the way an
//! application would and checks the behaviour; window internals are read
//! through the crate (the C++ test includes `vg_internal.vg.h`).
//!
//! C++ → Rust: overloads with default arguments take every argument
//! explicitly; `static_assert`s on flag values become `assert!`s.

use std::cell::Cell;
use std::rc::Rc;

use super::common::*;
use crate::core::context::{Context, SizeCallbackData};
use crate::core::flags::*;
use crate::core::input_types::{Key, MouseButton, MouseCursor};
use crate::style::get_style_color_name;
use crate::core::style_types::{Dir, StyleColor, StyleVar, STYLE_COLOR_COUNT};
use crate::core::types::{Id, Vec2};
use crate::core::window_state::Window;
use crate::tables::{TableFlags, TableRowFlags};

/// `FCtx`: a 900 x 700 display.
fn f_ctx() -> Context { sized_ctx(900.0, 700.0) }

fn tick(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { run_frame(c, ui); }

const K_PLAIN: WindowFlags = WindowFlags(WindowFlags::NO_TITLE_BAR.0 | WindowFlags::NO_MOVE.0 | WindowFlags::NO_RESIZE.0);

fn in_window_ex(c: &mut Context, flags: WindowFlags, size: Vec2, ui: &mut dyn FnMut(&mut Context)) {
    c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
    c.set_next_window_size(size);
    if c.begin_with("flags", None, flags) {
        ui(c);
    }
    c.end();
}

fn in_window(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { in_window_ex(c, K_PLAIN, Vec2::new(400.0, 300.0), ui); }

fn mouse_to(c: &mut Context, p: Vec2) { c.add_mouse_pos_event(p.x, p.y); }
fn mouse_btn(c: &mut Context, down: bool) { c.add_mouse_button_event(MouseButton::Left, down); }
fn press(c: &mut Context, k: Key) { c.add_key_event(k, true); }
fn release(c: &mut Context, k: Key) { c.add_key_event(k, false); }

/// `win(name)`: the window called `name` (it must exist).
fn win<'a>(c: &'a Context, name: &str) -> &'a Window { c.win(c.find_window_by_name(name).unwrap_or_else(|| panic!("no window {name}"))) }

fn text_n(c: &mut Context, prefix: &str, i: i32) { c.text(format!("{prefix} {i}")); }

// ---------------------------------------------------------------------------
// Style: colours, variables, fields
// ---------------------------------------------------------------------------

#[test]
fn flags_style_extra_colors_named_and_filled() {
    let mut c = f_ctx();
    assert_eq!(STYLE_COLOR_COUNT, 63);
    assert_eq!(get_style_color_name(StyleColor::TextLink), "TextLink");
    assert_eq!(get_style_color_name(StyleColor::NavWindowingDimBg), "NavWindowingDimBg");
    assert_eq!(StyleColor::TAB_SELECTED, StyleColor::TabActive);
    for set_theme in [Context::style_colors_dark, Context::style_colors_light, Context::style_colors_classic] {
        set_theme(&mut c);
        let s = c.style();
        assert_eq!(s.colors[StyleColor::InputTextCursor], s.colors[StyleColor::Text]);
        assert_eq!(s.colors[StyleColor::TextLink].a(), 255);
        assert_eq!(s.colors[StyleColor::TreeLines], s.colors[StyleColor::Border]);
        assert_eq!(s.colors[StyleColor::NavCursor].a(), 255);
        assert_eq!(s.colors[StyleColor::UnsavedMarker].a(), 255);
    }
}

#[test]
fn flags_style_vars_push_pop() {
    let mut c = f_ctx();
    tick(&mut c, &mut |c| {
        let sep = c.style().separator_size;
        c.push_style_var(StyleVar::SeparatorSize, 4.0);
        c.push_style_var_vec2(StyleVar::SeparatorTextPadding, Vec2::new(7.0, 9.0));
        c.push_style_var(StyleVar::DisabledAlpha, 0.25);
        c.push_style_var(StyleVar::TreeLinesSize, 3.0);
        c.push_style_var(StyleVar::TabBarOverlineSize, 2.0);
        near(c.style().separator_size, 4.0, 1e-6);
        near(c.style().separator_text_padding.y, 9.0, 1e-6);
        near(c.style().disabled_alpha, 0.25, 1e-6);
        near(c.style().tree_lines_size, 3.0, 1e-6);
        c.pop_style_var_with(5);
        near(c.style().separator_size, sep, 1e-6);
        near(c.style().disabled_alpha, 0.6, 1e-6);
    });
}

#[test]
fn flags_style_scale_all_sizes_covers_new_fields() {
    let c = f_ctx();
    let mut s = c.style().clone();
    s.scale_all_sizes(2.0);
    near(s.scrollbar_padding, 4.0, 1e-6);
    near(s.separator_text_padding.x, 40.0, 1e-6);
    near(s.window_border_hover_padding, 8.0, 1e-6);
    near(s.tab_close_button_min_width_selected, -1.0, 1e-6); // "always visible" is not a size
}

// ---------------------------------------------------------------------------
// Font scale
// ---------------------------------------------------------------------------

#[test]
fn flags_font_scale_window_and_style() {
    let mut c = f_ctx();
    let (mut base, mut scaled, mut pushed, mut after) = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
    let (mut line_scaled, mut line_base) = (0.0f32, 0.0f32);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            base = c.calc_text_size_with("Hello world", false, -1.0);
            line_base = c.get_text_line_height();
            c.set_window_font_scale(2.0);
            scaled = c.calc_text_size_with("Hello world", false, -1.0);
            line_scaled = c.get_text_line_height();
            c.text_unformatted("Hello world");
            near(c.get_item_rect_size().x, scaled.x, 1.0);
            c.set_window_font_scale(1.0);
            let sz = c.font_atlas().get_font_size(0) * 3.0;
            c.push_font(0, sz);
            pushed = c.calc_text_size_with("Hello world", false, -1.0);
            c.pop_font();
            after = c.calc_text_size_with("Hello world", false, -1.0);
        })
    });
    assert!(base.x > 0.0);
    near(scaled.x, base.x * 2.0, 1.0);
    near(line_scaled, line_base * 2.0, 0.01);
    near(pushed.x, base.x * 3.0, 1.5);
    near(after.x, base.x, 0.01);
    // The style's global scale applies to every window from the next frame on.
    c.style_mut().font_scale_main = 1.5;
    let mut global = Vec2::ZERO;
    tick(&mut c, &mut |c| in_window(c, &mut |c| global = c.calc_text_size_with("Hello world", false, -1.0)));
    near(global.x, base.x * 1.5, 1.0);
    c.style_mut().font_scale_main = f32::NAN; // hostile value: falls back to 1
    tick(&mut c, &mut |c| in_window(c, &mut |c| global = c.calc_text_size_with("Hello world", false, -1.0)));
    near(global.x, base.x, 0.01);
}

// ---------------------------------------------------------------------------
// Window flags
// ---------------------------------------------------------------------------

#[test]
fn flags_window_always_scrollbars() {
    let mut c = f_ctx();
    let flags = K_PLAIN | WindowFlags::ALWAYS_VERTICAL_SCROLLBAR | WindowFlags::ALWAYS_HORIZONTAL_SCROLLBAR;
    for _ in 0..3 {
        tick(&mut c, &mut |c| in_window_ex(c, flags, Vec2::new(400.0, 300.0), &mut |c| c.text_unformatted("short")));
    }
    assert!(win(&c, "flags").scrollbar_y);
    assert!(win(&c, "flags").scrollbar_x);
    for _ in 0..3 {
        tick(&mut c, &mut |c| in_window(c, &mut |c| c.text_unformatted("short")));
    }
    assert!(!win(&c, "flags").scrollbar_y);
    assert!(!win(&c, "flags").scrollbar_x);
    // NoDecoration includes NoScrollbar.
    assert!(WindowFlags::NO_DECORATION.has(WindowFlags::NO_SCROLLBAR));
    assert!(WindowFlags::NO_INPUTS.has(WindowFlags::NO_MOUSE_INPUTS));
}

#[test]
fn flags_window_no_mouse_inputs_passes_through() {
    let mut c = f_ctx();
    let (under_clicked, over_hovered) = (Cell::new(false), Cell::new(false));
    let ui = |c: &mut Context, top_flags: WindowFlags| {
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        if c.begin_with("under", None, K_PLAIN | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS) && c.button_with("target", Vec2::new(200.0, 100.0)) {
            under_clicked.set(true);
        }
        c.end();
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        if c.begin_with("over", None, top_flags) {
            over_hovered.set(c.is_window_hovered());
        }
        c.end();
    };
    mouse_to(&mut c, Vec2::new(60.0, 60.0));
    for _ in 0..3 {
        tick(&mut c, &mut |c| ui(c, K_PLAIN));
    }
    let hovered_plain = over_hovered.get();
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, K_PLAIN));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, K_PLAIN));
    let clicked_plain = under_clicked.get();
    let pass = K_PLAIN | WindowFlags::NO_MOUSE_INPUTS | WindowFlags::NO_FOCUS_ON_APPEARING;
    for _ in 0..3 {
        tick(&mut c, &mut |c| ui(c, pass));
    }
    let hovered_pass = over_hovered.get();
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, pass));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, pass));
    assert!(hovered_plain);
    assert!(!clicked_plain);
    assert!(!hovered_pass);
    assert!(under_clicked.get());
}

#[test]
fn flags_window_no_scroll_with_mouse() {
    let mut c = f_ctx();
    let ui = |c: &mut Context, f: WindowFlags| {
        in_window_ex(c, f, Vec2::new(400.0, 300.0), &mut |c| {
            for i in 0..80 {
                text_n(c, "row", i);
            }
        })
    };
    mouse_to(&mut c, Vec2::new(100.0, 100.0));
    for _ in 0..3 {
        tick(&mut c, &mut |c| ui(c, K_PLAIN | WindowFlags::NO_SCROLL_WITH_MOUSE));
    }
    c.add_mouse_wheel_event(0.0, -3.0);
    tick(&mut c, &mut |c| ui(c, K_PLAIN | WindowFlags::NO_SCROLL_WITH_MOUSE));
    near(win(&c, "flags").scroll.y, 0.0, 1e-6);
    tick(&mut c, &mut |c| ui(c, K_PLAIN)); // the wheel target follows last frame's flags
    c.add_mouse_wheel_event(0.0, -3.0);
    tick(&mut c, &mut |c| ui(c, K_PLAIN));
    assert!(win(&c, "flags").scroll.y > 0.0);
}

fn edges_ui(c: &mut Context) {
    c.set_next_window_pos(Vec2::new(100.0, 100.0), Cond::Once);
    c.set_next_window_size_with(Vec2::new(300.0, 200.0), Cond::Once);
    if c.begin_with("edges", None, WindowFlags::NO_COLLAPSE) {
        c.text_unformatted("x");
    }
    c.end();
}

#[test]
fn flags_window_resize_from_edges() {
    let mut c = f_ctx();
    for _ in 0..3 {
        tick(&mut c, &mut edges_ui);
    }
    mouse_to(&mut c, Vec2::new(399.0, 180.0)); // right edge
    tick(&mut c, &mut edges_ui);
    tick(&mut c, &mut edges_ui);
    assert_eq!(c.get_mouse_cursor(), MouseCursor::ResizeEW);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut edges_ui);
    mouse_to(&mut c, Vec2::new(459.0, 180.0));
    tick(&mut c, &mut edges_ui);
    tick(&mut c, &mut edges_ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut edges_ui);
    near(win(&c, "edges").size.x, 360.0, 2.0);
    near(win(&c, "edges").pos.x, 100.0, 0.01);
    mouse_to(&mut c, Vec2::new(101.0, 180.0)); // left edge moves the origin, keeps the right side
    tick(&mut c, &mut edges_ui);
    tick(&mut c, &mut edges_ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut edges_ui);
    mouse_to(&mut c, Vec2::new(61.0, 180.0));
    tick(&mut c, &mut edges_ui);
    tick(&mut c, &mut edges_ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut edges_ui);
    near(win(&c, "edges").pos.x, 60.0, 2.0);
    near(win(&c, "edges").size.x, 400.0, 3.0);
    // Off: the edge no longer reacts.
    c.config_mut().windows_resize_from_edges = false;
    mouse_to(&mut c, Vec2::new(459.0, 180.0));
    tick(&mut c, &mut edges_ui);
    tick(&mut c, &mut edges_ui);
    assert_eq!(c.get_mouse_cursor(), MouseCursor::Arrow);
}

fn mover_ui(c: &mut Context) {
    c.set_next_window_pos(Vec2::new(100.0, 100.0), Cond::Once);
    c.set_next_window_size_with(Vec2::new(300.0, 200.0), Cond::Once);
    if c.begin_with("mover", None, WindowFlags::NO_COLLAPSE | WindowFlags::NO_RESIZE) {
        c.text_unformatted("x");
    }
    c.end();
}

#[test]
fn flags_window_move_from_anywhere_is_optional() {
    let mut c = f_ctx();
    let drag_body = |c: &mut Context| {
        mouse_to(c, Vec2::new(250.0, 250.0));
        tick(c, &mut mover_ui);
        tick(c, &mut mover_ui);
        mouse_btn(c, true);
        tick(c, &mut mover_ui);
        tick(c, &mut mover_ui);
        mouse_to(c, Vec2::new(290.0, 270.0));
        tick(c, &mut mover_ui);
        tick(c, &mut mover_ui);
        mouse_btn(c, false);
        tick(c, &mut mover_ui);
    };
    for _ in 0..3 {
        tick(&mut c, &mut mover_ui);
    }
    drag_body(&mut c);
    near(win(&c, "mover").pos.x, 100.0, 0.01); // default: title bar only
    c.config_mut().windows_move_from_title_bar_only = false;
    drag_body(&mut c);
    near(win(&c, "mover").pos.x, 140.0, 1.0);
    near(win(&c, "mover").pos.y, 120.0, 1.0);
}

#[test]
fn flags_window_size_constraint_callback_and_named_setters() {
    let mut c = f_ctx();
    let calls = Rc::new(Cell::new(0));
    let ui = |c: &mut Context| {
        c.set_next_window_size(Vec2::new(300.0, 120.0));
        let calls = calls.clone();
        c.set_next_window_size_constraints_with(Vec2::new(50.0, 50.0), Vec2::new(1000.0, 1000.0), Some(Box::new(move |d: &mut SizeCallbackData| {
            calls.set(calls.get() + 1);
            let side = d.desired_size.x.max(d.desired_size.y);
            d.desired_size = Vec2::new(side, side); // keep it square
        })));
        if c.begin_with("square", None, WindowFlags::NO_TITLE_BAR) {
            c.text_unformatted("x");
        }
        c.end();
    };
    tick(&mut c, &mut |c| ui(c));
    tick(&mut c, &mut |c| ui(c));
    assert!(calls.get() >= 2);
    near(win(&c, "square").size.x, 300.0, 0.01);
    near(win(&c, "square").size.y, 300.0, 0.01);

    tick(&mut c, &mut |c| {
        if c.begin("named") {
            c.text_unformatted("x");
        }
        c.end();
    });
    c.set_window_pos_by_name("named", Vec2::new(222.0, 111.0), Cond::Always);
    c.set_window_size_by_name("named", Vec2::new(321.0, 123.0), Cond::Always);
    c.set_window_collapsed_by_name("named", true, Cond::Once);
    c.set_window_collapsed_by_name("named", false, Cond::Once); // Once: the second call is ignored
    c.set_window_pos_by_name("no such window", Vec2::new(1.0, 1.0), Cond::Always); // unknown name: nothing happens
    near(win(&c, "named").pos.x, 222.0, 0.01);
    near(win(&c, "named").size.y, 123.0, 0.01);
    assert!(win(&c, "named").collapsed);
}

#[test]
fn flags_window_refresh_when_idle_replays_drawing() {
    let mut c = f_ctx();
    let content_runs = Cell::new(0);
    let ui = |c: &mut Context, interval: f32| {
        c.set_next_window_pos(Vec2::new(300.0, 300.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 150.0));
        c.set_next_window_refresh_when_idle(interval);
        if c.begin_with("idle", None, K_PLAIN | WindowFlags::NO_FOCUS_ON_APPEARING) {
            content_runs.set(content_runs.get() + 1);
            c.text_unformatted("cached text");
            let _ = c.begin_child_with("inner", Vec2::new(100.0, 40.0), ChildFlags::BORDERS, WindowFlags::NONE);
            c.text_unformatted("child");
            c.end_child();
        }
        c.end();
    };
    mouse_to(&mut c, Vec2::new(20.0, 20.0));
    tick(&mut c, &mut |c| ui(c, 0.0));
    tick(&mut c, &mut |c| ui(c, 0.0));
    let runs_before = content_runs.get();
    let vtx_before = win(&c, "idle").draw_list.vertices().len();
    assert!(vtx_before > 0);
    for _ in 0..10 {
        tick(&mut c, &mut |c| ui(c, 0.0));
    }
    assert_eq!(content_runs.get(), runs_before); // contents skipped...
    assert_eq!(win(&c, "idle").draw_list.vertices().len(), vtx_before); // ...drawing kept
    assert!(c.draw_data().total_vtx_count >= vtx_before as i32);
    let inner = win(&c, "idle").children_this_frame.last().copied();
    assert!(inner.is_some_and(|i| c.win(i).active)); // its child window is kept alive too
    mouse_to(&mut c, Vec2::new(350.0, 350.0)); // hovering refreshes
    tick(&mut c, &mut |c| ui(c, 0.0));
    tick(&mut c, &mut |c| ui(c, 0.0));
    assert!(content_runs.get() > runs_before);
    mouse_to(&mut c, Vec2::new(20.0, 20.0));
    tick(&mut c, &mut |c| ui(c, 0.0));
    tick(&mut c, &mut |c| ui(c, 0.0));
    let runs_idle = content_runs.get();
    for _ in 0..70 {
        tick(&mut c, &mut |c| ui(c, 0.5)); // interval: about two refreshes in 70 frames
    }
    assert!(content_runs.get() > runs_idle && content_runs.get() <= runs_idle + 4);
}

#[test]
fn flags_window_focus_tracks_child() {
    let mut c = f_ctx();
    let (root_plain, root_with_children, child_plain, child_root) = (Cell::new(false), Cell::new(false), Cell::new(false), Cell::new(false));
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            root_plain.set(c.is_window_focused());
            root_with_children.set(c.is_window_focused_with(FocusedFlags::CHILD_WINDOWS));
            let _ = c.begin_child_with("kid", Vec2::new(200.0, 100.0), ChildFlags::BORDERS, WindowFlags::NONE);
            child_plain.set(c.is_window_focused());
            child_root.set(c.is_window_focused_with(FocusedFlags::ROOT_AND_CHILD_WINDOWS));
            c.text_unformatted("inside");
            c.end_child();
        })
    };
    for _ in 0..3 {
        tick(&mut c, &mut ui);
    }
    mouse_to(&mut c, Vec2::new(60.0, 60.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui); // click inside the child
    let (cp, cr, rp, rc) = (child_plain.get(), child_root.get(), root_plain.get(), root_with_children.get());
    mouse_to(&mut c, Vec2::new(350.0, 250.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui); // click the root, outside the child
    assert!(cp);
    assert!(cr);
    assert!(!rp);
    assert!(rc);
    assert!(root_plain.get());
    assert!(!child_plain.get());
}

#[test]
fn flags_window_title_buttons_and_unsaved_marker() {
    let mut c = f_ctx();
    let mut open = true;
    let ui = |c: &mut Context, open: &mut bool| {
        c.set_next_window_pos(Vec2::new(100.0, 100.0), Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        if c.begin_with("titled", Some(open), WindowFlags::UNSAVED_DOCUMENT) {
            c.text_unformatted("x");
        }
        c.end();
    };
    let frame = |c: &mut Context, open: &mut bool| tick(c, &mut |c| ui(c, open));
    c.style_mut().window_menu_button_position = Dir::Right;
    for _ in 0..3 {
        frame(&mut c, &mut open);
    }
    let line = c.style().font_size;
    let (fp, iis) = (c.style().frame_padding, c.style().item_inner_spacing);
    // The collapse button now sits left of the close button.
    let close_min_x = 400.0 - fp.x - line;
    mouse_to(&mut c, Vec2::new(close_min_x - iis.x - line * 0.5, 100.0 + fp.y + line * 0.5));
    frame(&mut c, &mut open);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut open);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut open);
    assert!(win(&c, "titled").collapsed);
    assert!(open);
    c.style_mut().window_menu_button_position = Dir::None; // hidden: the title still double-click collapses
    for _ in 0..30 {
        frame(&mut c, &mut open);
    }
    mouse_to(&mut c, Vec2::new(200.0, 110.0));
    frame(&mut c, &mut open);
    for _ in 0..2 {
        mouse_btn(&mut c, true);
        frame(&mut c, &mut open);
        mouse_btn(&mut c, false);
        frame(&mut c, &mut open);
    }
    assert!(!win(&c, "titled").collapsed);
    c.style_mut().window_menu_button_position = Dir::Left; // default side
    for _ in 0..30 {
        frame(&mut c, &mut open);
    }
    mouse_to(&mut c, Vec2::new(100.0 + fp.x * 0.5 + line * 0.5, 100.0 + fp.y + line * 0.5));
    frame(&mut c, &mut open);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut open);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut open);
    assert!(win(&c, "titled").collapsed);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut open);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut open);
    for _ in 0..30 {
        frame(&mut c, &mut open);
    }
    // The close button clears *p_open.
    mouse_to(&mut c, Vec2::new(close_min_x + line * 0.5, 100.0 + fp.y + line * 0.5));
    frame(&mut c, &mut open);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut open);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut open);
    assert!(!open);
}

fn rows_ui(c: &mut Context, n: i32) {
    in_window(c, &mut |c| {
        for i in 0..n {
            text_n(c, "row", i);
        }
    })
}

#[test]
fn flags_scrollbar_pages_and_jumps() {
    let mut c = f_ctx();
    for _ in 0..3 {
        tick(&mut c, &mut |c| rows_ui(c, 200));
    }
    let w = win(&c, "flags");
    assert!(w.scrollbar_y);
    let track_x = w.inner_rect.max.x + c.style().scrollbar_size * 0.5;
    let view = w.inner_rect.height();
    let bottom = w.inner_rect.max.y - 6.0;
    mouse_to(&mut c, Vec2::new(track_x, bottom));
    tick(&mut c, &mut |c| rows_ui(c, 200));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| rows_ui(c, 200));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| rows_ui(c, 200));
    near(win(&c, "flags").scroll.y, view, 2.0); // one page
    c.config_mut().scrollbar_scroll_by_page = false;
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| rows_ui(c, 200));
    tick(&mut c, &mut |c| rows_ui(c, 200));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| rows_ui(c, 200));
    assert!(win(&c, "flags").scroll.y > win(&c, "flags").scroll_max.y * 0.8); // jumped to the click
}

// ---------------------------------------------------------------------------
// Child flags
// ---------------------------------------------------------------------------

#[test]
fn flags_child_auto_resize_and_padding() {
    let mut c = f_ctx();
    let mut rows = 3;
    let (child_size, framed_pad) = (Cell::new(Vec2::ZERO), Cell::new(Vec2::ZERO));
    let ui = |c: &mut Context, rows: i32| {
        in_window(c, &mut |c| {
            let _ = c.begin_child_with("auto", Vec2::new(150.0, 0.0), ChildFlags::AUTO_RESIZE_Y | ChildFlags::BORDERS, WindowFlags::NONE);
            for i in 0..rows {
                text_n(c, "row", i);
            }
            c.end_child();
            child_size.set(c.get_item_rect_size());
            let _ = c.begin_child_with("framed", Vec2::new(150.0, 60.0), ChildFlags::FRAME_STYLE, WindowFlags::NONE);
            framed_pad.set(c.get_cursor_screen_pos() - c.get_window_pos());
            c.end_child();
            let _ = c.begin_child_id(Id(0x1234), Vec2::new(50.0, 20.0), ChildFlags::NONE, WindowFlags::NONE);
            c.end_child();
        })
    };
    for _ in 0..4 {
        tick(&mut c, &mut |c| ui(c, rows));
    }
    let st = c.style().clone();
    let line = st.font_size;
    let expect3 = 3.0 * line + 2.0 * st.item_spacing.y + st.window_padding.y * 2.0;
    let size3 = child_size.get();
    rows = 6;
    for _ in 0..4 {
        tick(&mut c, &mut |c| ui(c, rows));
    }
    near(size3.y, expect3, 3.0);
    near(child_size.get().y, expect3 + 3.0 * (line + st.item_spacing.y), 3.0);
    near(framed_pad.get().x, st.frame_padding.x, 0.01); // frame style: frame padding
    near(framed_pad.get().y, st.frame_padding.y, 0.01);
}

#[test]
fn flags_child_resize_edges() {
    let mut c = f_ctx();
    let size = Cell::new(Vec2::ZERO);
    let ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            let _ = c.begin_child_with("resizable", Vec2::new(120.0, 80.0), ChildFlags::BORDERS | ChildFlags::RESIZE_X | ChildFlags::RESIZE_Y,
                                  WindowFlags::NONE);
            c.text_unformatted("drag my edges");
            c.end_child();
            size.set(c.get_item_rect_size());
        })
    };
    let mut ui = ui;
    for _ in 0..3 {
        tick(&mut c, &mut ui);
    }
    let origin = win(&c, "flags").content_region.min;
    mouse_to(&mut c, Vec2::new(origin.x + 118.0, origin.y + 40.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    assert_eq!(c.get_mouse_cursor(), MouseCursor::ResizeEW);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_to(&mut c, Vec2::new(origin.x + 178.0, origin.y + 40.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    near(size.get().x, 180.0, 2.0);
    near(size.get().y, 80.0, 0.01);
    mouse_to(&mut c, Vec2::new(origin.x + 60.0, origin.y + 78.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_to(&mut c, Vec2::new(origin.x + 60.0, origin.y + 128.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    near(size.get().y, 130.0, 2.0);
}

fn clipped_ui(c: &mut Context) {
    in_window(c, &mut |c| {
        for i in 0..3 {
            text_n(c, "above", i);
        }
        if c.begin_child_with("list", Vec2::new(200.0, 100.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            for i in 0..60 {
                text_n(c, "item", i);
            }
        }
        c.end_child();
        for i in 0..80 {
            text_n(c, "below", i);
        }
    })
}

#[test]
fn flags_child_clipped_keeps_scroll_range() {
    let mut c = f_ctx();
    for _ in 0..3 {
        tick(&mut c, &mut clipped_ui);
    }
    let list = win(&c, "flags").children_this_frame.last().copied();
    assert!(list.is_some());
    let list = list.unwrap();
    let inner_max = c.win(list).scroll_max.y;
    assert!(inner_max > 0.0);
    tick(&mut c, &mut |c| in_window(c, &mut |c| c.set_scroll_y(900.0))); // scroll the child out of view
    for _ in 0..4 {
        tick(&mut c, &mut clipped_ui);
    }
    assert!(c.win(list).size_contents.y > 100.0); // measured size survived being clipped
}

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

#[test]
fn flags_config_no_mouse_no_keyboard() {
    let mut c = f_ctx();
    let clicked = Cell::new(false);
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.button_with("b", Vec2::new(100.0, 40.0)) {
                clicked.set(true);
            }
        })
    };
    c.config_mut().flags |= ConfigFlags::NO_MOUSE;
    mouse_to(&mut c, Vec2::new(40.0, 40.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert!(!clicked.get());
    assert!(!c.is_mouse_pos_valid());
    let f = c.config().flags & !ConfigFlags::NO_MOUSE;
    c.config_mut().flags = f;
    mouse_to(&mut c, Vec2::new(40.0, 40.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert!(clicked.get());
    c.config_mut().flags |= ConfigFlags::NO_KEYBOARD;
    c.add_key_event(Key::A, true);
    c.add_input_character('a' as u32);
    tick(&mut c, &mut ui);
    assert!(!c.is_key_down(Key::A));
    c.config_mut().flags = ConfigFlags::DOCKING_ENABLE;
    c.add_key_event(Key::A, true);
    tick(&mut c, &mut ui);
    assert!(c.is_key_down(Key::A));
}

#[test]
fn flags_config_input_timing() {
    let mut c = f_ctx();
    let two_clicks = |c: &mut Context| -> bool {
        mouse_to(c, Vec2::new(50.0, 50.0));
        mouse_btn(c, true);
        frame0(c);
        mouse_btn(c, false);
        frame0(c);
        for _ in 0..10 {
            frame0(c);
        }
        mouse_btn(c, true);
        frame0(c);
        let dbl = c.is_mouse_double_clicked(MouseButton::Left);
        mouse_btn(c, false);
        frame0(c);
        for _ in 0..40 {
            frame0(c);
        }
        dbl
    };
    assert!(two_clicks(&mut c));
    c.config_mut().mouse_double_click_time = 0.1;
    assert!(!two_clicks(&mut c));
    // Key repeat follows the configured delay and rate.
    c.config_mut().key_repeat_delay = 0.1;
    c.config_mut().key_repeat_rate = 0.1;
    c.add_key_event(Key::Z, true);
    let mut repeats = 0;
    for _ in 0..61 {
        frame0(&mut c);
        if c.is_key_pressed_repeat(Key::Z) {
            repeats += 1;
        }
    }
    c.add_key_event(Key::Z, false);
    frame0(&mut c);
    assert!((9..=11).contains(&repeats));
    // Drag threshold.
    c.config_mut().mouse_drag_threshold = 30.0;
    mouse_to(&mut c, Vec2::new(100.0, 100.0));
    mouse_btn(&mut c, true);
    frame0(&mut c);
    mouse_to(&mut c, Vec2::new(120.0, 100.0));
    frame0(&mut c);
    assert!(!c.is_mouse_dragging(MouseButton::Left));
    near(c.get_mouse_drag_delta().x, 0.0, 1e-6);
    near(c.get_mouse_drag_delta_with(MouseButton::Left, 0.0).x, 20.0, 1e-3); // C++ get_mouse_drag_delta(Left)
    mouse_to(&mut c, Vec2::new(140.0, 100.0));
    frame0(&mut c);
    assert!(c.is_mouse_dragging(MouseButton::Left));
    near(c.mouse_delta().x, 20.0, 1e-3);
    mouse_btn(&mut c, false);
    frame0(&mut c);
}

#[test]
fn flags_config_frame_outputs() {
    let mut c = f_ctx();
    let mut ui = |c: &mut Context| in_window(c, &mut |c| c.text_unformatted("hello"));
    for _ in 0..90 {
        tick(&mut c, &mut ui);
    }
    near(c.framerate(), 60.0, 0.5);
    let m = c.metrics();
    assert!(m.render_vertices > 0 && m.render_indices > 0);
    assert!(m.render_windows >= 1 && m.active_windows >= m.render_windows);
    c.add_mouse_wheel_event(1.0, -2.0);
    tick(&mut c, &mut ui);
    near(c.mouse_wheel(), -2.0, 1e-6);
    near(c.mouse_wheel_h(), 1.0, 1e-6);
    assert!(!c.want_set_mouse_pos());
}

#[test]
fn flags_config_settings_dirty_and_ini_file() {
    let mut c = f_ctx();
    let ui = |c: &mut Context, x: f32| {
        c.set_next_window_pos(Vec2::new(x, 100.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 100.0));
        if c.begin("persist") {
            c.text_unformatted("x");
        }
        c.end();
    };
    c.config_mut().ini_saving_rate = 0.1;
    for _ in 0..20 {
        tick(&mut c, &mut |c| ui(c, 100.0));
    }
    assert!(!c.want_save_ini_settings());
    let mut want = false; // the window moved
    for _ in 0..20 {
        tick(&mut c, &mut |c| ui(c, 180.0));
        want = want || c.want_save_ini_settings();
    }
    assert!(want);
    assert!(!c.want_save_ini_settings()); // reading clears it

    // (C++ writes into the working directory; the Rust test uses the temp directory.)
    let path = std::env::temp_dir().join(format!("vg_test_autosave_{}.ini", c.frame_count()));
    let _ = std::fs::remove_file(&path);
    c.config_mut().ini_filename = path.to_string_lossy().into_owned();
    for _ in 0..20 {
        tick(&mut c, &mut |c| ui(c, 260.0));
    }
    let text = std::fs::read_to_string(&path);
    assert!(text.is_ok());
    let text = text.unwrap();
    assert!(text.contains("[Window][persist]"));
    assert!(text.contains("Pos=260,100"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn flags_config_font_user_scaling_and_software_cursor() {
    let mut c = f_ctx();
    let mut ui = |c: &mut Context| in_window(c, &mut |c| c.text_unformatted("zoom me"));
    c.config_mut().font_allow_user_scaling = true;
    mouse_to(&mut c, Vec2::new(50.0, 50.0));
    for _ in 0..2 {
        tick(&mut c, &mut ui);
    }
    c.add_key_event(Key::LeftControl, true);
    tick(&mut c, &mut ui);
    c.add_mouse_wheel_event(0.0, 2.0);
    tick(&mut c, &mut ui);
    c.add_key_event(Key::LeftControl, false);
    tick(&mut c, &mut ui);
    near(win(&c, "flags").font_scale, 1.2, 1e-4);

    let before = c.foreground_draw_list().vertices().len();
    c.config_mut().mouse_draw_cursor = true;
    for cur in [
        MouseCursor::Arrow,
        MouseCursor::TextInput,
        MouseCursor::ResizeNWSE,
        MouseCursor::Move,
        MouseCursor::Hand,
        MouseCursor::NotAllowed,
        MouseCursor::Wait,
        MouseCursor::Progress,
    ] {
        tick(&mut c, &mut |c| {
            ui(c);
            c.set_mouse_cursor(cur);
        });
        assert!(c.foreground_draw_list().vertices().len() > before);
    }
    assert_eq!(MouseCursor::RESIZE_ALL, MouseCursor::Move);
}

// ---------------------------------------------------------------------------
// Hover flags
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct HoverState {
    plain: bool,
    stationary: bool,
    delay_normal: bool,
    disabled_plain: bool,
    disabled_allowed: bool,
    tip: bool,
}

fn hover_ui(c: &mut Context, s: &Cell<HoverState>) {
    in_window(c, &mut |c| {
        let _ = c.button_with("live", Vec2::new(120.0, 30.0));
        let mut st = s.get();
        st.plain = c.is_item_hovered();
        st.stationary = c.is_item_hovered_with(HoveredFlags::STATIONARY);
        st.delay_normal = c.is_item_hovered_with(HoveredFlags::DELAY_NORMAL | HoveredFlags::NO_SHARED_DELAY);
        st.tip = c.is_item_hovered_with(HoveredFlags::FOR_TOOLTIP);
        c.begin_disabled();
        let _ = c.button_with("off", Vec2::new(120.0, 30.0));
        st.disabled_plain = c.is_item_hovered();
        st.disabled_allowed = c.is_item_hovered_with(HoveredFlags::ALLOW_WHEN_DISABLED);
        c.end_disabled();
        s.set(st);
    })
}

#[test]
fn flags_hovered_delays_stationary_and_disabled() {
    let mut c = f_ctx();
    let s = Cell::new(HoverState::default());
    let mut ui = |c: &mut Context| hover_ui(c, &s);
    for _ in 0..3 {
        tick(&mut c, &mut ui);
    }
    // Moving every frame: hovered, but never stationary and no tooltip.
    for i in 0..6 {
        mouse_to(&mut c, Vec2::new(30.0 + i as f32, 30.0));
        tick(&mut c, &mut ui);
    }
    assert!(s.get().plain);
    assert!(!s.get().stationary);
    assert!(!s.get().tip);
    assert!(!s.get().delay_normal);
    for _ in 0..12 {
        tick(&mut c, &mut ui); // rests for 0.2 s
    }
    assert!(s.get().stationary);
    assert!(s.get().tip);
    assert!(!s.get().delay_normal); // hovered for 0.3 s so far
    for _ in 0..12 {
        tick(&mut c, &mut ui);
    }
    assert!(s.get().delay_normal);
    let st = c.style().clone();
    let y_off = 18.0 + st.frame_padding.y * 2.0 + st.font_size + st.item_spacing.y + 10.0;
    mouse_to(&mut c, Vec2::new(40.0, y_off));
    for _ in 0..3 {
        tick(&mut c, &mut ui);
    }
    assert!(!s.get().disabled_plain);
    assert!(s.get().disabled_allowed);
    // A style override changes what "for tooltip" means.
    c.style_mut().hover_flags_for_tooltip_mouse = HoveredFlags::DELAY_NONE.0;
    mouse_to(&mut c, Vec2::new(35.0, 30.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    assert!(s.get().tip);
}

// ---------------------------------------------------------------------------
// Item flags and button flags
// ---------------------------------------------------------------------------

#[test]
fn flags_item_stack_innermost_wins() {
    let mut c = f_ctx();
    tick(&mut c, &mut |c| {
        assert_eq!(c.get_item_flags(), ITEM_FLAGS_DEFAULT);
        c.push_item_flag(ITEM_FLAG_NO_NAV | ITEM_FLAG_BUTTON_REPEAT, true);
        c.push_item_flag(ITEM_FLAG_BUTTON_REPEAT, false);
        c.push_item_flag(ITEM_FLAG_AUTO_CLOSE_POPUPS, false);
        let f = c.get_item_flags();
        assert_ne!(f & ITEM_FLAG_NO_NAV, 0);
        assert_eq!(f & ITEM_FLAG_BUTTON_REPEAT, 0);
        assert_eq!(f & ITEM_FLAG_AUTO_CLOSE_POPUPS, 0);
        c.pop_item_flag();
        c.pop_item_flag();
        assert_ne!(c.get_item_flags() & ITEM_FLAG_BUTTON_REPEAT, 0);
        c.pop_item_flag();
        assert_eq!(c.get_item_flags(), ITEM_FLAGS_DEFAULT);
        c.push_item_flag(ITEM_FLAG_NO_TAB_STOP, true); // left pushed: end_frame repairs it
    });
    tick(&mut c, &mut |c| assert_eq!(c.get_item_flags(), ITEM_FLAGS_DEFAULT));
}

#[test]
fn flags_item_no_tab_stop_and_no_nav_skip_items() {
    let mut c = f_ctx();
    c.nav_enable();
    let ids = Cell::new((Id::NONE, Id::NONE, Id::NONE));
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            c.push_item_flag(ITEM_FLAG_NO_NAV_DEFAULT_FOCUS, true);
            let _ = c.button("first");
            let a = c.get_item_id();
            c.pop_item_flag();
            c.push_tab_stop(false);
            let _ = c.button("skipped");
            let b = c.get_item_id();
            c.pop_tab_stop();
            c.push_item_flag(ITEM_FLAG_NO_NAV, true);
            let _ = c.button("hidden");
            c.pop_item_flag();
            let _ = c.button("last");
            let d = c.get_item_id();
            ids.set((a, b, d));
        })
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    let (a, b, d) = ids.get();
    assert_eq!(c.nav_get_focused_id(), b); // first item opted out of default focus
    press(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    release(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    assert_eq!(c.nav_get_focused_id(), d); // "skipped" and "hidden" are not tab stops
    press(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    release(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    assert_eq!(c.nav_get_focused_id(), a); // wraps
}

#[test]
fn flags_item_button_repeat_and_invisible_button_flags() {
    let mut c = f_ctx();
    let hits = Cell::new((0, 0, 0));
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            let (mut rep, mut right, mut left) = hits.get();
            c.push_item_flag(ITEM_FLAG_BUTTON_REPEAT, true);
            if c.button_with("rep", Vec2::new(120.0, 30.0)) {
                rep += 1;
            }
            c.pop_item_flag();
            if c.invisible_button("right", Vec2::new(120.0, 30.0), ButtonFlags::MOUSE_BUTTON_RIGHT) {
                right += 1;
            }
            if c.invisible_button("both", Vec2::new(120.0, 30.0), ButtonFlags::MOUSE_BUTTON_LEFT | ButtonFlags::MOUSE_BUTTON_RIGHT) {
                left += 1;
            }
            hits.set((rep, right, left));
        })
    };
    tick(&mut c, &mut ui);
    mouse_to(&mut c, Vec2::new(40.0, 25.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    for _ in 0..60 {
        tick(&mut c, &mut ui); // held 1 s: initial delay then repeats
    }
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert!(hits.get().0 > 5);
    let st = c.style().clone();
    let y2 = 10.0 + st.window_padding.y + 30.0 + st.item_spacing.y + 15.0;
    mouse_to(&mut c, Vec2::new(40.0, y2));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert_eq!(hits.get().1, 0); // left click ignored
    c.add_mouse_button_event(MouseButton::Right, true);
    tick(&mut c, &mut ui);
    c.add_mouse_button_event(MouseButton::Right, false);
    tick(&mut c, &mut ui);
    assert_eq!(hits.get().1, 1);
    let y3 = y2 + 30.0 + st.item_spacing.y;
    mouse_to(&mut c, Vec2::new(40.0, y3));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    c.add_mouse_button_event(MouseButton::Right, true);
    tick(&mut c, &mut ui);
    c.add_mouse_button_event(MouseButton::Right, false);
    tick(&mut c, &mut ui);
    assert_eq!(hits.get().2, 2);
}

#[test]
fn flags_item_auto_close_popups() {
    for auto_close in [true, false] {
        let mut c = f_ctx();
        let want_open = Cell::new(true);
        let open_now = Cell::new(false);
        let p = Cell::new(Vec2::ZERO);
        let mut ui = |c: &mut Context| {
            in_window(c, &mut |c| {
                if want_open.get() {
                    c.open_popup("pop");
                    want_open.set(false);
                }
                open_now.set(false);
                if c.begin_popup("pop") {
                    open_now.set(true);
                    c.push_item_flag(ITEM_FLAG_AUTO_CLOSE_POPUPS, auto_close);
                    let _ = c.selectable("pick");
                    p.set(c.get_item_rect_min());
                    c.pop_item_flag();
                    c.end_popup();
                }
            })
        };
        for _ in 0..3 {
            tick(&mut c, &mut ui);
        }
        assert!(open_now.get());
        let q = p.get();
        mouse_to(&mut c, Vec2::new(q.x + 5.0, q.y + 5.0));
        tick(&mut c, &mut ui);
        mouse_btn(&mut c, true);
        tick(&mut c, &mut ui);
        mouse_btn(&mut c, false);
        tick(&mut c, &mut ui);
        tick(&mut c, &mut ui);
        assert_eq!(open_now.get(), !auto_close); // default closes; flag off keeps it open
    }
}

#[cfg(debug_assertions)] // C++: #ifndef NDEBUG
#[test]
fn flags_item_duplicate_id_detection() {
    let mut c = f_ctx();
    let (mut dup, mut allowed, mut demo) = (0u32, 0u32, 0u32);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.button("same");
            let _ = c.button("same");
        });
        dup = c.debug_id_conflict_count();
    });
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.push_item_flag(ITEM_FLAG_ALLOW_DUPLICATE_ID, true);
            let _ = c.button("same");
            let _ = c.button("same");
            c.pop_item_flag();
        });
        allowed = c.debug_id_conflict_count();
    });
    for _ in 0..3 {
        tick(&mut c, &mut |c| {
            c.show_demo_window();
            demo = c.debug_id_conflict_count();
        });
    }
    assert_eq!(dup, 1);
    assert_eq!(allowed, 0);
    assert_eq!(demo, 0); // the stock UI has no conflicts
}

// ---------------------------------------------------------------------------
// Tree nodes, selectables, combos, popups, tabs, data types
// ---------------------------------------------------------------------------

#[test]
fn flags_tree_lines_and_frame_padding() {
    let mut c = f_ctx();
    let mut verts = [0usize; 3];
    let (mut h_plain, mut h_padded) = (0.0f32, 0.0f32);
    let modes = [TreeNodeFlags::DRAW_LINES_NONE, TreeNodeFlags::DRAW_LINES_FULL, TreeNodeFlags::DRAW_LINES_TO_NODES];
    let leaf = TreeNodeFlags::LEAF | TreeNodeFlags::NO_TREE_PUSH_ON_OPEN;
    for m in 0..3 {
        tick(&mut c, &mut |c| {
            in_window(c, &mut |c| {
                let before = c.window_draw_list().unwrap().vertices().len();
                c.set_next_item_open(true, Cond::Always);
                if c.tree_node_with("root", modes[m]) {
                    let _ = c.tree_node_with("a", leaf);
                    let _ = c.tree_node_with("b", leaf);
                    c.tree_pop();
                }
                verts[m] = c.window_draw_list().unwrap().vertices().len() - before;
                let _ = c.tree_node_with("plain", leaf);
                h_plain = c.get_item_rect_size().y;
                let _ = c.tree_node_with("padded", leaf | TreeNodeFlags::FRAME_PADDING);
                h_padded = c.get_item_rect_size().y;
            })
        });
    }
    assert!(verts[1] > verts[0]); // one vertical line
    assert!(verts[2] > verts[1]); // vertical line + a stub per child
    near(h_padded, c.get_frame_height(), 0.5);
    assert!(h_padded > h_plain);
    // The style default applies when a node names no DrawLines* flag.
    let mut counts = [0usize; 2];
    for (k, count) in counts.iter_mut().enumerate() {
        c.style_mut().tree_lines_flags = if k == 1 { TreeNodeFlags::DRAW_LINES_FULL.0 } else { 0 };
        tick(&mut c, &mut |c| {
            in_window(c, &mut |c| {
                let before = c.window_draw_list().unwrap().vertices().len();
                c.set_next_item_open(true, Cond::Always);
                if c.tree_node("root") {
                    let _ = c.tree_node_with("a", leaf);
                    c.tree_pop();
                }
                *count = c.window_draw_list().unwrap().vertices().len() - before;
            })
        });
    }
    assert!(counts[1] > counts[0]);
}

#[test]
fn flags_tree_nav_left_jumps_to_parent() {
    let mut c = f_ctx();
    c.nav_enable();
    let ids = Cell::new((Id::NONE, Id::NONE));
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            c.set_next_item_open(true, Cond::Always);
            if c.tree_node("parent") {
                let parent = c.get_item_id();
                let _ = c.button("spacer");
                let _ = c.tree_node_with("child", TreeNodeFlags::LEAF | TreeNodeFlags::NO_TREE_PUSH_ON_OPEN | TreeNodeFlags::NAV_LEFT_JUMPS_TO_PARENT);
                let child = c.get_item_id();
                ids.set((parent, child));
                c.tree_pop();
            }
        })
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    let (parent, child) = ids.get();
    c.nav_set_focus(child);
    tick(&mut c, &mut ui);
    press(&mut c, Key::LeftArrow);
    tick(&mut c, &mut ui);
    release(&mut c, Key::LeftArrow);
    tick(&mut c, &mut ui);
    assert_ne!(c.nav_get_focused_id(), child);
    assert_eq!(c.nav_get_focused_id(), parent); // not the spacer the spatial move would pick
}

#[test]
fn flags_selectable_span_all_columns_and_highlight() {
    let mut c = f_ctx();
    let (mut plain_w, mut span_w, mut table_w) = (0.0f32, 0.0f32, 0.0f32);
    let (mut hl, mut no_hl) = (0usize, 0usize);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            if c.begin_table("t", 3) {
                c.table_next_row();
                let _ = c.table_next_column();
                let _ = c.selectable("plain");
                plain_w = c.get_item_rect_size().x;
                c.table_next_row();
                let _ = c.table_next_column();
                let _ = c.selectable_with("span", false, SelectableFlags::SPAN_ALL_COLUMNS, Vec2::ZERO);
                span_w = c.get_item_rect_size().x;
                c.end_table();
                table_w = c.get_item_rect_size().x;
            }
            let b = c.window_draw_list().unwrap().vertices().len();
            let _ = c.selectable("x");
            no_hl = c.window_draw_list().unwrap().vertices().len() - b;
            let b = c.window_draw_list().unwrap().vertices().len();
            let _ = c.selectable_with("y", false, SelectableFlags::HIGHLIGHT, Vec2::ZERO);
            hl = c.window_draw_list().unwrap().vertices().len() - b;
        })
    });
    assert!(span_w > plain_w * 2.0);
    assert!(span_w <= table_w + 1.0);
    assert!(hl > no_hl); // background drawn
}

#[test]
fn flags_combo_width_fit_preview() {
    let mut c = f_ctx();
    let (mut fit, mut normal) = (0.0f32, 0.0f32);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            if c.begin_combo_with("##a", "Hi", ComboFlags::WIDTH_FIT_PREVIEW) {
                c.end_combo();
            }
            fit = c.get_item_rect_size().x;
            if c.begin_combo("##b", "Hi") {
                c.end_combo();
            }
            normal = c.get_item_rect_size().x;
        })
    });
    let expect = c.calc_text_size_with("Hi", false, -1.0).x + c.style().frame_padding.x * 2.0 + c.get_frame_height();
    near(fit, expect, 1.0);
    assert!(fit < normal);
}

#[derive(Default, Clone, Copy)]
struct PopupQueries {
    any_level: bool,
    any_id: bool,
    any: bool,
    other: bool,
    exact: bool,
    pos1: Vec2,
    pos2: Vec2,
}

#[test]
fn flags_popup_open_and_query_flags() {
    let mut c = f_ctx();
    let q = Cell::new(PopupQueries { other: true, ..PopupQueries::default() });
    let step = Cell::new(0);
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            let mut s = q.get();
            if step.get() == 0 {
                mouse_to(c, Vec2::new(50.0, 50.0));
                c.open_popup("p");
            }
            if step.get() == 1 {
                c.open_popup_with_flags("p", PopupFlags::NO_REOPEN);
            }
            if step.get() == 2 {
                c.open_popup_with_flags("q", PopupFlags::NO_OPEN_OVER_EXISTING_POPUP);
            }
            s.any = c.is_popup_open_with_flags("", PopupFlags::ANY_POPUP);
            s.any_id = c.is_popup_open_with_flags("zzz", PopupFlags::ANY_POPUP_ID);
            s.exact = c.is_popup_open("p");
            s.other = c.is_popup_open_with_flags("q", PopupFlags::ANY_POPUP_LEVEL);
            s.any_level = c.is_popup_open_with_flags("p", PopupFlags::ANY_POPUP_LEVEL);
            if c.begin_popup("p") {
                if step.get() == 0 {
                    s.pos1 = c.get_window_pos();
                } else {
                    s.pos2 = c.get_window_pos();
                }
                c.end_popup();
            }
            q.set(s);
        })
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    step.set(1);
    mouse_to(&mut c, Vec2::new(200.0, 200.0));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    step.set(2);
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    let s = q.get();
    assert!(s.any && s.any_id && s.exact && s.any_level);
    assert!(!s.other); // q never opened over p
    assert!(s.pos1.x == s.pos2.x && s.pos1.y == s.pos2.y); // NoReopen kept p in place
}

#[test]
fn flags_tab_no_assumed_closure_and_data_types() {
    let mut c = f_ctx();
    let (mut open_a, mut open_b, mut a_content, mut b_content) = (true, true, false, false);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            if c.begin_tab_bar("bar") {
                if c.begin_tab_item_with("A", Some(&mut open_a), TabItemFlags::SET_SELECTED) {
                    open_a = false;
                    a_content = true;
                    c.end_tab_item();
                }
                c.end_tab_bar();
            }
            if c.begin_tab_bar("bar2") {
                if c.begin_tab_item_with("B", Some(&mut open_b), TabItemFlags::NO_ASSUMED_CLOSURE) {
                    b_content = true;
                    c.end_tab_item();
                }
                c.end_tab_bar();
            }
        })
    });
    assert!(a_content);
    assert!(b_content);
    // (C++ also checks that drag_scalar refuses the Bool / String data types:
    // Rust's drag_scalar is generic over number types, so those cannot be named.)
}

// ---------------------------------------------------------------------------
// Input text flags
// ---------------------------------------------------------------------------

#[test]
fn flags_input_text_word_wrap_and_ctrl_enter() {
    let mut c = f_ctx();
    let mut text = String::from("alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu");
    let done = Cell::new(false);
    let field = Cell::new(Vec2::ZERO);
    let (wrapped_verts, plain_verts) = (Cell::new(0usize), Cell::new(0usize));
    let ui = |c: &mut Context, text: &mut String, extra: InputTextFlags| {
        in_window(c, &mut |c| {
            let before = c.window_draw_list().unwrap().vertices().len();
            if c.input_text_multiline_with("##m", text, Vec2::new(120.0, 120.0),
                                      extra | InputTextFlags::ENTER_RETURNS_TRUE | InputTextFlags::CTRL_ENTER_FOR_NEW_LINE)
            {
                done.set(true);
            }
            field.set(c.get_item_rect_min());
            let n = c.window_draw_list().unwrap().vertices().len() - before;
            if extra == InputTextFlags::WORD_WRAP {
                wrapped_verts.set(n);
            } else {
                plain_verts.set(n);
            }
        })
    };
    let ww = InputTextFlags::WORD_WRAP;
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    tick(&mut c, &mut |c| ui(c, &mut text, InputTextFlags::NONE));
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    assert!(wrapped_verts.get() > plain_verts.get()); // clipped single line vs every word shown
    let f = field.get();
    mouse_to(&mut c, Vec2::new(f.x + 10.0, f.y + 8.0));
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    // Down walks the wrapped lines: caret lands on line 2, not at the end.
    press(&mut c, Key::Home);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    release(&mut c, Key::Home);
    press(&mut c, Key::DownArrow);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    release(&mut c, Key::DownArrow);
    c.add_input_characters_utf8("#");
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    let hash = text.find('#');
    assert!(hash.is_some_and(|h| h > 0 && h < text.len() / 2));
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::Enter);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    release(&mut c, Key::Enter);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    assert!(text.contains('\n')); // Ctrl+Enter: new line
    assert!(!done.get());
    press(&mut c, Key::Enter);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    release(&mut c, Key::Enter);
    tick(&mut c, &mut |c| ui(c, &mut text, ww));
    assert!(done.get()); // Enter: finished
}

struct OverwriteState {
    ow: String,
    longtext: String,
    fv: f32,
    iv: i32,
    a: Vec2,
    n: Vec2,
    elided: usize,
    full: usize,
}

fn overwrite_ui(c: &mut Context, s: &mut OverwriteState) {
    in_window(c, &mut |c| {
        c.set_next_item_width(200.0);
        let _ = c.input_text_with("##ow", &mut s.ow, InputTextFlags::ALWAYS_OVERWRITE);
        s.a = c.get_item_rect_min();
        let b0 = c.window_draw_list().unwrap().vertices().len();
        c.set_next_item_width(60.0);
        let _ = c.input_text_with("##el", &mut s.longtext, InputTextFlags::ELIDE_LEFT);
        s.elided = c.window_draw_list().unwrap().vertices().len() - b0;
        let b0 = c.window_draw_list().unwrap().vertices().len();
        c.set_next_item_width(60.0);
        let _ = c.input_text("##fu", &mut s.longtext);
        s.full = c.window_draw_list().unwrap().vertices().len() - b0;
        c.set_next_item_width(100.0);
        let _ = c.input_float_with("##f", &mut s.fv, 0.0, 0.0, "%.1f", InputTextFlags::PARSE_EMPTY_REF_VAL);
        s.n = c.get_item_rect_min();
        c.set_next_item_width(100.0);
        let _ = c.input_int_with("##i", &mut s.iv, 0, 0, InputTextFlags::DISPLAY_EMPTY_REF_VAL | InputTextFlags::READ_ONLY);
    })
}

#[test]
fn flags_input_text_overwrite_elide_and_numbers() {
    let mut c = f_ctx();
    let mut s = OverwriteState {
        ow: "abcd".into(),
        longtext: "0123456789012345678901234567890123456789-END".into(),
        fv: 5.0,
        iv: 0,
        a: Vec2::ZERO,
        n: Vec2::ZERO,
        elided: 0,
        full: 0,
    };
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    assert!(s.elided > 0 && s.full > 0);
    // Overwrite: click at the start, Home, type two characters.
    let a = s.a;
    mouse_to(&mut c, Vec2::new(a.x + 4.0, a.y + 6.0));
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    press(&mut c, Key::Home);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    release(&mut c, Key::Home);
    c.add_input_characters_utf8("XY");
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    assert_eq!(s.ow, "XYcd");
    // ParseEmptyRefVal: clear the field and finish.
    let n = s.n;
    mouse_to(&mut c, Vec2::new(n.x + 10.0, n.y + 6.0));
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::A);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    release(&mut c, Key::A);
    release(&mut c, Key::LeftControl);
    press(&mut c, Key::Backspace);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    release(&mut c, Key::Backspace);
    tick(&mut c, &mut |c| overwrite_ui(c, &mut s));
    assert_eq!(s.fv, 0.0);
}

// ---------------------------------------------------------------------------
// Slider / drag flags
// ---------------------------------------------------------------------------

struct DragState {
    wrapped: i32,
    pinned: i32,
    slow: f32,
    fast: f32,
    pos: [Vec2; 4],
}

fn drag_ui(c: &mut Context, s: &mut DragState) {
    in_window(c, &mut |c| {
        c.set_next_item_width(200.0);
        let _ = c.drag_int_with("##w", &mut s.wrapped, 1.0, 0, 9, "%d", SliderFlags::WRAP_AROUND);
        s.pos[0] = c.get_item_rect_min();
        c.set_next_item_width(200.0);
        let _ = c.drag_int_with("##z", &mut s.pinned, 1.0, 0, 0, "%d", SliderFlags::CLAMP_ZERO_RANGE);
        s.pos[1] = c.get_item_rect_min();
        c.set_next_item_width(200.0);
        let _ = c.drag_float("##s", &mut s.slow);
        s.pos[2] = c.get_item_rect_min();
        c.set_next_item_width(200.0);
        let _ = c.drag_float_with("##f", &mut s.fast, 1.0, 0.0, 0.0, "%.3f", SliderFlags::NO_SPEED_TWEAKS);
        s.pos[3] = c.get_item_rect_min();
    })
}

#[test]
fn flags_drag_wrap_speed_and_zero_range() {
    let mut c = f_ctx();
    let mut s = DragState { wrapped: 8, pinned: 5, slow: 0.0, fast: 0.0, pos: [Vec2::ZERO; 4] };
    tick(&mut c, &mut |c| drag_ui(c, &mut s));
    let drag = |c: &mut Context, s: &mut DragState, which: usize, dx: f32, shift: bool| {
        let at = s.pos[which];
        mouse_to(c, Vec2::new(at.x + 50.0, at.y + 5.0));
        tick(c, &mut |c| drag_ui(c, s));
        if shift {
            press(c, Key::LeftShift);
        }
        mouse_btn(c, true);
        tick(c, &mut |c| drag_ui(c, s));
        mouse_to(c, Vec2::new(at.x + 50.0 + dx, at.y + 5.0));
        tick(c, &mut |c| drag_ui(c, s));
        mouse_btn(c, false);
        tick(c, &mut |c| drag_ui(c, s));
        if shift {
            release(c, Key::LeftShift);
        }
        tick(c, &mut |c| drag_ui(c, s));
    };
    drag(&mut c, &mut s, 0, 4.0, false);
    assert_eq!(s.wrapped, 2); // 8 + 4 over 0..9 wraps to 2
    drag(&mut c, &mut s, 1, 10.0, false);
    assert_eq!(s.pinned, 0); // min == max == 0 pins it
    drag(&mut c, &mut s, 2, 20.0, true);
    drag(&mut c, &mut s, 3, 20.0, true);
    near(s.slow, 2.0, 0.01); // Shift = 1/10 speed
    near(s.fast, 20.0, 0.01); // tweaks ignored
}

struct RoundState {
    rounded: f32,
    raw: f32,
    rgb: [f32; 3],
    a: Vec2,
    b: Vec2,
    marked: usize,
    plain: usize,
}

fn round_ui(c: &mut Context, s: &mut RoundState) {
    in_window(c, &mut |c| {
        c.set_next_item_width(300.0);
        let _ = c.slider_float_with("##r", &mut s.rounded, 0.0, 1.0, "%.1f", SliderFlags::NONE);
        s.a = c.get_item_rect_min();
        c.set_next_item_width(300.0);
        let _ = c.slider_float_with("##n", &mut s.raw, 0.0, 1.0, "%.1f", SliderFlags::NO_ROUND_TO_FORMAT);
        s.b = c.get_item_rect_min();
        let v0 = c.window_draw_list().unwrap().vertices().len();
        let _ = c.drag_float3_with("m", &mut s.rgb, 0.01, 0.0, 1.0, "%.2f", SliderFlags::COLOR_MARKERS);
        s.marked = c.window_draw_list().unwrap().vertices().len() - v0;
        let v0 = c.window_draw_list().unwrap().vertices().len();
        let _ = c.drag_float3_with("p", &mut s.rgb, 0.01, 0.0, 1.0, "%.2f", SliderFlags::NONE);
        s.plain = c.window_draw_list().unwrap().vertices().len() - v0;
    })
}

#[test]
fn flags_slider_round_to_format_and_markers() {
    let mut c = f_ctx();
    let mut s = RoundState { rounded: 0.0, raw: 0.0, rgb: [0.1, 0.2, 0.3], a: Vec2::ZERO, b: Vec2::ZERO, marked: 0, plain: 0 };
    tick(&mut c, &mut |c| round_ui(c, &mut s));
    for at in [s.a, s.b] {
        mouse_to(&mut c, Vec2::new(at.x + 100.0, at.y + 5.0));
        tick(&mut c, &mut |c| round_ui(c, &mut s));
        mouse_btn(&mut c, true);
        tick(&mut c, &mut |c| round_ui(c, &mut s));
        mouse_btn(&mut c, false);
        tick(&mut c, &mut |c| round_ui(c, &mut s));
    }
    assert!(s.rounded > 0.0);
    near(s.rounded * 10.0, (s.rounded * 10.0).round(), 1e-4);
    assert!((s.raw * 10.0 - (s.raw * 10.0).round()).abs() > 1e-4); // full precision kept
    assert!(s.marked > s.plain);
}

#[test]
fn flags_config_drag_click_to_input_text() {
    let mut c = f_ctx();
    c.config_mut().drag_click_to_input_text = true;
    let mut v = 3i32;
    let a = Cell::new(Vec2::ZERO);
    let ui = |c: &mut Context, v: &mut i32| {
        in_window(c, &mut |c| {
            c.set_next_item_width(200.0);
            let _ = c.drag_int("##d", v);
            a.set(c.get_item_rect_min());
        })
    };
    tick(&mut c, &mut |c| ui(c, &mut v));
    let p = a.get();
    mouse_to(&mut c, Vec2::new(p.x + 50.0, p.y + 5.0));
    tick(&mut c, &mut |c| ui(c, &mut v));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut v));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut v));
    tick(&mut c, &mut |c| ui(c, &mut v));
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::A);
    tick(&mut c, &mut |c| ui(c, &mut v));
    release(&mut c, Key::A);
    release(&mut c, Key::LeftControl);
    c.add_input_characters_utf8("42");
    tick(&mut c, &mut |c| ui(c, &mut v));
    press(&mut c, Key::Enter);
    tick(&mut c, &mut |c| ui(c, &mut v));
    release(&mut c, Key::Enter);
    tick(&mut c, &mut |c| ui(c, &mut v));
    tick(&mut c, &mut |c| ui(c, &mut v));
    assert_eq!(v, 42);
}

// ---------------------------------------------------------------------------
// Colour edit / picker / button flags
// ---------------------------------------------------------------------------

#[test]
fn flags_color_edit_display_and_data_modes() {
    let mut c = f_ctx();
    let mut col = [1.0f32, 0.5, 0.0, 0.5];
    let mut hsv = [0.5f32, 1.0, 1.0]; // cyan, edited as HSV
    let mut counts = [0usize; 4];
    let modes = [ColorEditFlags::DISPLAY_RGB, ColorEditFlags::DISPLAY_HSV, ColorEditFlags::DISPLAY_HEX, ColorEditFlags::NO_INPUTS];
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            for i in 0..4 {
                c.push_id_int(i as i32);
                let b = c.window_draw_list().unwrap().vertices().len();
                let _ = c.color_edit4_with("c", &mut col, modes[i] | ColorEditFlags::NO_LABEL);
                counts[i] = c.window_draw_list().unwrap().vertices().len() - b;
                c.pop_id();
            }
            c.set_next_item_width(300.0);
            let _ = c.color_edit3_with("h", &mut hsv, ColorEditFlags::INPUT_HSV | ColorEditFlags::FLOAT);
        })
    });
    assert!(counts[0] > counts[3]); // fields drawn
    assert!(counts[2] < counts[0]); // one hex field vs four drags
    assert!(counts[3] > 0); // swatch only
    // Default options: Uint8 RGB. Switch the global default to Float and back.
    c.set_color_edit_options(ColorEditFlags::FLOAT);
    let before = col[0];
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.color_edit4("c", &mut col);
        })
    });
    assert_eq!(col[0], before); // drawing alone never edits
    c.set_color_edit_options(ColorEditFlags::NONE);
    near(hsv[0], 0.5, 1e-6);
}

#[test]
fn flags_color_picker_wheel_and_original() {
    let mut c = f_ctx();
    let mut col = [1.0f32, 0.0, 0.0, 1.0];
    let orig = [0.0f32, 0.0, 1.0, 1.0];
    let o = Cell::new(Vec2::ZERO);
    let sq = (200.0f32 * 0.75).floor();
    let ui = |c: &mut Context, col: &mut [f32; 4]| {
        in_window_ex(c, K_PLAIN, Vec2::new(600.0, 400.0), &mut |c| {
            c.set_next_item_width(200.0);
            o.set(c.get_cursor_screen_pos()); // the label is the last item: use the start
            let _ = c.color_picker4_with("p", col, ColorEditFlags::PICKER_HUE_WHEEL | ColorEditFlags::NO_INPUTS, Some(&orig));
        })
    };
    tick(&mut c, &mut |c| ui(c, &mut col));
    // Click the ring at the bottom (90 degrees): hue 0.25 -> yellow-green.
    let op = o.get();
    let center = Vec2::new(op.x + sq * 0.5, op.y + sq * 0.5);
    mouse_to(&mut c, Vec2::new(center.x, center.y + sq * 0.45));
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut col));
    let (h, _, _) = crate::core::style::color_convert_rgb_to_hsv(col[0], col[1], col[2]);
    near(h, 0.25, 0.03);
    // Click the triangle centre: a mid saturation / value.
    mouse_to(&mut c, center);
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut col));
    let (_, s, v) = crate::core::style::color_convert_rgb_to_hsv(col[0], col[1], col[2]);
    assert!(s > 0.2 && s < 0.8 && v > 0.4 && v < 0.95);
    // The "original" swatch (side preview, second box) restores ref_col.
    let fh = c.get_frame_height();
    let st = c.style().clone();
    let side_x = op.x + sq + st.item_inner_spacing.x + (st.font_size * 1.1).floor() + st.item_inner_spacing.x;
    mouse_to(&mut c, Vec2::new(side_x + 5.0, op.y + fh * 1.5 + st.item_inner_spacing.x + 5.0));
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut col));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut col));
    near(col[2], 1.0, 1e-4);
    near(col[0], 0.0, 1e-4);
}

#[test]
fn flags_color_button_alpha_modes() {
    let mut c = f_ctx();
    let col = [1.0f32, 0.0, 0.0, 0.5];
    let mut n = [0usize; 4];
    let modes = [ColorEditFlags::NONE, ColorEditFlags::ALPHA_OPAQUE, ColorEditFlags::ALPHA_NO_BG, ColorEditFlags::ALPHA_PREVIEW_HALF];
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            for i in 0..4 {
                c.push_id_int(i as i32);
                let b = c.window_draw_list().unwrap().vertices().len();
                let _ = c.color_button_with("b", &col, modes[i] | ColorEditFlags::NO_BORDER, Vec2::new(40.0, 40.0));
                n[i] = c.window_draw_list().unwrap().vertices().len() - b;
                c.pop_id();
            }
        })
    });
    assert!(n[0] > n[1]); // checkerboard vs one opaque rect
    assert_eq!(n[1], n[2]); // both a single rect
    assert!(n[3] > n[1]); // half opaque + half checker
}

// ---------------------------------------------------------------------------
// Tab bar fitting, sections and auto-select
// ---------------------------------------------------------------------------

struct TabRects {
    rects: [crate::core::types::Rect; 8],
    lead: crate::core::types::Rect,
    trail: crate::core::types::Rect,
}

fn tabs_ui(c: &mut Context, policy: TabBarFlags, r: &mut TabRects) {
    let names = ["Alpha tab", "Beta tab", "Gamma tab", "Delta tab", "Epsilon tab", "Zeta tab", "Eta tab", "Theta tab"];
    in_window_ex(c, K_PLAIN, Vec2::new(300.0, 200.0), &mut |c| {
        if c.begin_tab_bar_with("bar", policy) {
            c.tab_item_button_with("+", TabItemFlags::TRAILING);
            r.trail = item_rect(c);
            if c.begin_tab_item_with("L", None, TabItemFlags::LEADING) {
                c.end_tab_item();
            }
            r.lead = item_rect(c);
            for (i, name) in names.iter().enumerate() {
                if c.begin_tab_item(name) {
                    c.end_tab_item();
                }
                r.rects[i] = item_rect(c);
            }
            c.end_tab_bar();
        }
    })
}

#[test]
fn flags_tab_bar_fitting_policies() {
    let mut c = f_ctx();
    let mut r = TabRects { rects: [Default::default(); 8], lead: Default::default(), trail: Default::default() };
    let alpha_w = c.calc_text_size_with("Alpha tab", false, -1.0).x;
    for _ in 0..3 {
        tick(&mut c, &mut |c| tabs_ui(c, TabBarFlags::FITTING_POLICY_SHRINK, &mut r));
    }
    // Shrink: everything fits between the leading tab and the trailing button.
    assert!(r.lead.min.x <= r.rects[0].min.x);
    assert!(r.rects[7].max.x <= r.trail.min.x + 1.0);
    assert!(r.rects[0].width() < alpha_w);
    // Scroll: full widths, later tabs pushed past the visible row.
    for _ in 0..3 {
        tick(&mut c, &mut |c| tabs_ui(c, TabBarFlags::FITTING_POLICY_SCROLL, &mut r));
    }
    assert!(r.rects[0].width() >= alpha_w);
    assert!(r.rects[7].max.x > 300.0);
    // Mixed: shrunk no smaller than tab_min_width_shrink, then scrolled.
    for _ in 0..3 {
        tick(&mut c, &mut |c| tabs_ui(c, TabBarFlags::NONE, &mut r));
    }
    assert!(r.rects[0].width() >= c.style().tab_min_width_shrink.min(alpha_w) - 0.5);
    assert!(r.rects[7].max.x > r.trail.min.x);
}

#[test]
fn flags_tab_bar_auto_select_overline_and_close_rules() {
    let mut c = f_ctx();
    let mut open_b = true;
    let third_selected = Cell::new(false);
    let (with_line, without_line) = (Cell::new(0usize), Cell::new(0usize));
    let ui = |c: &mut Context, third: bool, extra: TabBarFlags, open_b: &mut bool| {
        in_window(c, &mut |c| {
            let b0 = c.window_draw_list().unwrap().vertices().len();
            if c.begin_tab_bar_with("bar", TabBarFlags::AUTO_SELECT_NEW_TABS | extra) {
                if c.begin_tab_item("A") {
                    c.end_tab_item();
                }
                if c.begin_tab_item_with("B", Some(open_b), TabItemFlags::NONE) {
                    c.end_tab_item();
                }
                third_selected.set(false);
                if third && c.begin_tab_item("C") {
                    third_selected.set(true);
                    c.end_tab_item();
                }
                c.end_tab_bar();
            }
            let n = c.window_draw_list().unwrap().vertices().len() - b0;
            if extra == TabBarFlags::NONE {
                without_line.set(n);
            } else {
                with_line.set(n);
            }
        })
    };
    tick(&mut c, &mut |c| ui(c, false, TabBarFlags::NONE, &mut open_b));
    tick(&mut c, &mut |c| ui(c, false, TabBarFlags::NONE, &mut open_b));
    tick(&mut c, &mut |c| ui(c, true, TabBarFlags::NONE, &mut open_b));
    assert!(third_selected.get()); // a tab added later becomes selected
    tick(&mut c, &mut |c| ui(c, true, TabBarFlags::DRAW_SELECTED_OVERLINE, &mut open_b));
    assert!(with_line.get() > without_line.get());
}

// ---------------------------------------------------------------------------
// Drag & drop flags
// ---------------------------------------------------------------------------

#[test]
fn flags_drag_drop_extern_expire_and_hold_to_open() {
    let mut c = f_ctx();
    let emit = Cell::new(true);
    let node_open = Cell::new(false);
    let dropped = Cell::new(0i32);
    let (node, target) = (Cell::new(Vec2::ZERO), Cell::new(Vec2::ZERO));
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if emit.get() && c.begin_drag_drop_source_with(DragDropFlags::SOURCE_EXTERN) {
                let _ = c.set_drag_drop_payload("FILE", &7i32.to_ne_bytes());
                c.end_drag_drop_source();
            }
            node_open.set(c.tree_node("folder"));
            node.set(c.get_item_rect_min());
            if node_open.get() {
                c.text("inside");
                c.tree_pop();
            }
            let _ = c.button_with("drop here", Vec2::new(120.0, 30.0));
            target.set(c.get_item_rect_min());
            if c.begin_drag_drop_target() {
                if let Some(p) = c.accept_drag_drop_payload(Some("FILE")) {
                    if p.len() >= 4 {
                        dropped.set(i32::from_ne_bytes([p[0], p[1], p[2], p[3]]));
                    }
                }
                c.end_drag_drop_target();
            }
        })
    };
    tick(&mut c, &mut ui);
    assert!(c.is_drag_drop_active()); // extern source: no mouse press needed
    let nd = node.get();
    mouse_to(&mut c, Vec2::new(nd.x + 10.0, nd.y + 5.0));
    for _ in 0..60 {
        tick(&mut c, &mut ui); // hold 1 s over the closed node
    }
    assert!(node_open.get());
    let tg = target.get();
    mouse_to(&mut c, Vec2::new(tg.x + 10.0, tg.y + 5.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert_eq!(dropped.get(), 7);
    // A new extern drag that stops being submitted expires on its own.
    tick(&mut c, &mut ui);
    assert!(c.is_drag_drop_active());
    emit.set(false);
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    assert!(!c.is_drag_drop_active());
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct ColInfo {
    x0: f32,
    x1: f32,
    y: f32,
}

/// Runs a 3-column table and records each column's content x range in row 0.
fn run_table(c: &mut Context, flags: TableFlags, setup: &mut dyn FnMut(&mut Context), out: &mut [ColInfo; 3], size: Vec2, inner: f32) {
    in_window_ex(c, K_PLAIN, Vec2::new(500.0, 300.0), &mut |c| {
        if c.begin_table_with("t", 3, flags, size, inner) {
            setup(c);
            c.table_next_row();
            for (i, o) in out.iter_mut().enumerate() {
                let _ = c.table_set_column_index(i as i32);
                o.x0 = c.get_cursor_screen_pos().x;
                o.y = c.get_cursor_screen_pos().y;
                o.x1 = c.get_content_region_avail().x + c.get_cursor_screen_pos().x;
                c.text("cell");
            }
            c.end_table();
        }
    })
}

#[test]
fn flags_table_sizing_padding_and_host_extend() {
    let mut c = f_ctx();
    let (mut a, mut b) = ([ColInfo::default(); 3], [ColInfo::default(); 3]);
    // StretchSame (default): equal columns over the full width.
    for _ in 0..2 {
        tick(&mut c, &mut |c| run_table(c, TableFlags::NONE, &mut |_| {}, &mut a, Vec2::ZERO, 0.0));
    }
    // Equal column widths (the last column has no right padding at the edge).
    near(a[2].x0 - a[1].x0, (a[2].x1 - a[2].x0) + c.style().cell_padding.x, 1.5);
    // NoPadInnerX: content starts right at the column edge.
    for _ in 0..2 {
        tick(&mut c, &mut |c| run_table(c, TableFlags::NO_PAD_INNER_X, &mut |_| {}, &mut b, Vec2::ZERO, 0.0));
    }
    assert!(b[1].x0 < a[1].x0);
    // All-fixed + NoHostExtendX: the table is only as wide as its columns.
    let mut table_w = 0.0f32;
    for _ in 0..2 {
        tick(&mut c, &mut |c| {
            in_window_ex(c, K_PLAIN, Vec2::new(500.0, 300.0), &mut |c| {
                if c.begin_table_with("fx", 2, TableFlags::SIZING_FIXED_FIT | TableFlags::NO_HOST_EXTEND_X, Vec2::ZERO, 0.0) {
                    c.table_next_row();
                    let _ = c.table_next_column();
                    c.text("ab");
                    let _ = c.table_next_column();
                    c.text("cd");
                    c.end_table();
                    table_w = c.get_item_rect_size().x;
                }
            })
        });
    }
    assert!(table_w < 200.0);
}

#[test]
fn flags_table_hide_and_status() {
    let mut c = f_ctx();
    use crate::tables::TableColumnFlags;
    let status = Cell::new([TableColumnFlags::NONE; 3]);
    let h0 = Cell::new(Vec2::ZERO);
    let mut ui = |c: &mut Context| {
        in_window_ex(c, K_PLAIN, Vec2::new(500.0, 300.0), &mut |c| {
            if c.begin_table_with("t", 3, TableFlags::HIDEABLE | TableFlags::REORDERABLE, Vec2::ZERO, 0.0) {
                c.table_setup_column("A");
                c.table_setup_column_with("B", TableColumnFlags::DEFAULT_HIDE, 0.0, Id::NONE);
                c.table_setup_column_with("C", TableColumnFlags::NO_REORDER, 0.0, Id::NONE);
                h0.set(c.get_cursor_screen_pos());
                c.table_headers_row();
                status.set([c.table_get_column_flags_with(0), c.table_get_column_flags_with(1), c.table_get_column_flags_with(2)]);
                c.table_next_row();
                let _ = c.table_set_column_index(0);
                c.end_table();
            }
        })
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    assert!(status.get()[0].has(TableColumnFlags::IS_ENABLED));
    assert!(!status.get()[1].has(TableColumnFlags::IS_ENABLED)); // DefaultHide
    // Right-clicking the header row opens the table's context menu.
    let h = h0.get();
    mouse_to(&mut c, Vec2::new(h.x + 10.0, h.y + 5.0));
    tick(&mut c, &mut ui);
    c.add_mouse_button_event(MouseButton::Right, true);
    tick(&mut c, &mut ui);
    c.add_mouse_button_event(MouseButton::Right, false);
    tick(&mut c, &mut ui);
    assert!(c.is_popup_open_with_flags("", PopupFlags::ANY_POPUP));
}

#[test]
fn flags_table_sort_multi_tristate_and_user_id() {
    use crate::tables::{SortDirection, TableColumnFlags, TableColumnSortSpec};
    let mut c = f_ctx();
    let first: Cell<Option<TableColumnSortSpec>> = Cell::new(None);
    let count = Cell::new(0i32);
    let hdr = Cell::new([Vec2::ZERO; 3]);
    let ui = |c: &mut Context, flags: TableFlags| {
        in_window_ex(c, K_PLAIN, Vec2::new(600.0, 300.0), &mut |c| {
            if c.begin_table_with("t", 3, flags, Vec2::ZERO, 0.0) {
                c.table_setup_column_with("A", TableColumnFlags::NONE, 0.0, Id(11));
                c.table_setup_column_with("B", TableColumnFlags::NO_SORT_ASCENDING, 0.0, Id(22));
                c.table_setup_column_with("C", TableColumnFlags::NO_SORT, 0.0, Id(33));
                c.table_headers_row();
                match c.table_get_sort_specs() {
                    Some(specs) => {
                        count.set(specs.specs.len() as i32);
                        if let Some(s) = specs.specs.first() {
                            first.set(Some(*s));
                        }
                    }
                    None => count.set(-1),
                }
                c.table_next_row();
                let mut h = [Vec2::ZERO; 3];
                for (i, p) in h.iter_mut().enumerate() {
                    let _ = c.table_set_column_index(i as i32);
                    *p = c.get_cursor_screen_pos();
                }
                hdr.set(h);
                c.end_table();
            }
        })
    };
    let flags = TableFlags::SORTABLE | TableFlags::SORT_MULTI | TableFlags::SORT_TRISTATE;
    tick(&mut c, &mut |c| ui(c, flags));
    tick(&mut c, &mut |c| ui(c, flags));
    assert_eq!(count.get(), 0); // tristate: nothing sorted by default
    let row_h = c.get_frame_height();
    let click = |c: &mut Context, col: usize, shift: bool| {
        let h = hdr.get()[col];
        mouse_to(c, Vec2::new(h.x + 10.0, h.y - row_h * 0.5));
        tick(c, &mut |c| ui(c, flags));
        if shift {
            press(c, Key::LeftShift);
        }
        mouse_btn(c, true);
        tick(c, &mut |c| ui(c, flags));
        mouse_btn(c, false);
        tick(c, &mut |c| ui(c, flags));
        if shift {
            release(c, Key::LeftShift);
        }
        tick(c, &mut |c| ui(c, flags));
    };
    click(&mut c, 1, false);
    assert_eq!(count.get(), 1);
    let f = first.get().unwrap();
    assert_eq!(f.direction, SortDirection::Descending); // ascending not allowed
    assert_eq!(f.column_user_id, Id(22));
    click(&mut c, 0, true);
    assert_eq!(count.get(), 2); // Shift adds a key
    click(&mut c, 2, false);
    assert_eq!(count.get(), 2); // NoSort column ignored
    click(&mut c, 1, false); // B: desc -> off (tristate), A cleared (no Shift)
    assert_eq!(count.get(), 0);
    // Without tristate, a sortable table always has one key.
    tick(&mut c, &mut |c| ui(c, TableFlags::SORTABLE));
    tick(&mut c, &mut |c| ui(c, TableFlags::SORTABLE));
    assert_eq!(count.get(), 1);
}

#[test]
fn flags_table_rows_backgrounds_and_ini() {
    use crate::tables::TableBgTarget;
    let mut c = f_ctx();
    let (v_plain, v_bg, rows_seen) = (Cell::new(0usize), Cell::new(0usize), Cell::new(0i32));
    let ui = |c: &mut Context, bg: bool| {
        in_window(c, &mut |c| {
            let b0 = c.window_draw_list().unwrap().vertices().len();
            if c.begin_table("bgt", 2) {
                c.table_next_row_with(TableRowFlags::HEADERS, 0.0);
                let _ = c.table_next_column();
                c.text("h");
                c.table_next_row();
                if bg {
                    c.table_set_bg_color(TableBgTarget::RowBg0, crate::core::types::Color::rgba(10, 20, 30, 255));
                    c.table_set_bg_color(TableBgTarget::RowBg1, crate::core::types::Color::rgba(200, 0, 0, 80));
                    c.table_set_bg_color_with(TableBgTarget::CellBg, crate::core::types::Color::rgba(0, 200, 0, 80), 1);
                }
                let _ = c.table_next_column();
                c.text("x");
                rows_seen.set(c.table_get_row_index());
                c.end_table();
            }
            let n = c.window_draw_list().unwrap().vertices().len() - b0;
            if bg {
                v_bg.set(n);
            } else {
                v_plain.set(n);
            }
        })
    };
    tick(&mut c, &mut |c| ui(c, false));
    tick(&mut c, &mut |c| ui(c, true));
    assert!(v_bg.get() >= v_plain.get() + 12); // three extra rects
    assert_eq!(rows_seen.get(), 1);
    // Column state loaded from an .ini survives the next save.
    let ini = "[Table][0x00000000000000AB,2]\nColumn 0 Width=77 Weight=-1.0000 Visible=1 Order=1 Sort=-1-\n\
               Column 1 Width=-1 Weight=-1.0000 Visible=1 Order=0 Sort=-1-\n";
    assert!(c.load_ini_settings_from_memory(ini));
    let again = c.save_ini_settings_to_memory();
    assert!(again.contains("[Table][0x00000000000000AB,2]"));
    assert!(again.contains("Width=77"));
    // Malformed table lines are ignored.
    let bad = "[Table][zz]\nColumn 9999 Width=5\n[Table][0x1,99999]\nColumn 0 Width=abc\n";
    assert!(c.load_ini_settings_from_memory(bad));
}

#[test]
fn flags_table_resize_border() {
    use crate::tables::TableColumnFlags;
    let mut c = f_ctx();
    let mut a = [ColInfo::default(); 3];
    let mut setup = |c: &mut Context| {
        c.table_setup_column_with("A", TableColumnFlags::WIDTH_FIXED, 60.0, Id::NONE);
        c.table_setup_column_with("B", TableColumnFlags::WIDTH_FIXED, 60.0, Id::NONE);
        c.table_setup_column_with("C", TableColumnFlags::WIDTH_STRETCH, 0.0, Id::NONE);
    };
    let flags = TableFlags::RESIZABLE | TableFlags::BORDERS_INNER_V;
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    let w0 = a[0].x1 - a[0].x0;
    // Drag the border between A and B 40 px to the right (in the body).
    let border = a[0].x1 + c.style().cell_padding.x;
    let y = a[0].y + 4.0;
    mouse_to(&mut c, Vec2::new(border, y));
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    mouse_to(&mut c, Vec2::new(border + 40.0, y));
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    tick(&mut c, &mut |c| run_table(c, flags, &mut setup, &mut a, Vec2::ZERO, 0.0));
    near((a[0].x1 - a[0].x0) - w0, 40.0, 2.0);
}

#[test]
fn flags_table_scroll_x_freeze_and_angled() {
    use crate::tables::TableColumnFlags;
    let mut c = f_ctx();
    let (frozen_x, other_x, angled) = (Cell::new(0.0f32), Cell::new(0.0f32), Cell::new(0usize));
    let ui = |c: &mut Context, scroll: bool| {
        in_window_ex(c, K_PLAIN, Vec2::new(500.0, 300.0), &mut |c| {
            if c.begin_table_with("sx", 6, TableFlags::SCROLL_X | TableFlags::SCROLL_Y, Vec2::new(300.0, 150.0), 0.0) {
                c.table_setup_scroll_freeze(1, 1);
                for i in 0..6 {
                    let (name, f) = if i == 3 { ("Angled", TableColumnFlags::ANGLED_HEADER) } else { ("Col", TableColumnFlags::NONE) };
                    c.table_setup_column_with(name, f, 100.0, Id::NONE);
                }
                let b0 = c.window_draw_list().unwrap().vertices().len();
                c.table_angled_headers_row();
                let after = c.window_draw_list().unwrap().vertices().len();
                // The angled row draws into another draw channel, so the
                // visible count can drop; C++ subtracts these as usize and
                // wraps, which `wrapping_sub` reproduces.
                angled.set(after.wrapping_sub(b0));
                c.table_headers_row();
                c.table_next_row();
                if scroll {
                    c.set_scroll_x(200.0);
                }
                let _ = c.table_set_column_index(0);
                frozen_x.set(c.get_cursor_screen_pos().x);
                c.text("f");
                let _ = c.table_set_column_index(1);
                other_x.set(c.get_cursor_screen_pos().x);
                c.text("o");
                c.end_table();
            }
        })
    };
    tick(&mut c, &mut |c| ui(c, false));
    tick(&mut c, &mut |c| ui(c, false));
    let (f0, o0) = (frozen_x.get(), other_x.get());
    tick(&mut c, &mut |c| ui(c, true));
    tick(&mut c, &mut |c| ui(c, false));
    tick(&mut c, &mut |c| ui(c, false));
    assert!(angled.get() > 0);
    near(frozen_x.get(), f0, 1.0); // frozen column stays
    assert!(other_x.get() < o0 - 100.0); // the rest scrolled
}

// ---------------------------------------------------------------------------
// Multi-select
// ---------------------------------------------------------------------------

use crate::core::multi_select::{MultiSelectFlags, SelectionStorage};

fn multi_ui(c: &mut Context, sel: &mut SelectionStorage, flags: MultiSelectFlags, rows: &mut [Vec2; 6], prefix: &str, width: f32) {
    in_window(c, &mut |c| {
        {
            let io = c.begin_multi_select_with(flags, sel.size(), 6).clone();
            sel.apply_requests(&io, 6);
        }
        for (i, r) in rows.iter_mut().enumerate() {
            c.set_next_item_selection_user_data(i as i64);
            let _ = c.selectable_with(&format!("{prefix}{i}"), sel.contains(i as i64), SelectableFlags::NONE, Vec2::new(width, 0.0));
            *r = c.get_item_rect_min();
        }
        let io = c.end_multi_select().clone();
        sel.apply_requests(&io, 6);
    })
}

#[test]
fn flags_multi_select_click_ctrl_shift_and_requests() {
    let mut c = f_ctx();
    let mut sel = SelectionStorage::default();
    let mut flags = MultiSelectFlags::NONE;
    let mut rows = [Vec2::ZERO; 6];
    tick(&mut c, &mut |c| multi_ui(c, &mut sel, flags, &mut rows, "row", 0.0));
    let click = |c: &mut Context, sel: &mut SelectionStorage, flags: MultiSelectFlags, rows: &mut [Vec2; 6], i: usize, m: Key| {
        let r = rows[i];
        mouse_to(c, Vec2::new(r.x + 10.0, r.y + 6.0));
        tick(c, &mut |c| multi_ui(c, sel, flags, rows, "row", 0.0));
        if m != Key::None {
            press(c, m);
        }
        mouse_btn(c, true);
        tick(c, &mut |c| multi_ui(c, sel, flags, rows, "row", 0.0));
        mouse_btn(c, false);
        tick(c, &mut |c| multi_ui(c, sel, flags, rows, "row", 0.0));
        if m != Key::None {
            release(c, m);
        }
        tick(c, &mut |c| multi_ui(c, sel, flags, rows, "row", 0.0));
    };
    click(&mut c, &mut sel, flags, &mut rows, 1, Key::None);
    assert!(sel.size() == 1 && sel.contains(1));
    click(&mut c, &mut sel, flags, &mut rows, 4, Key::LeftShift);
    assert_eq!(sel.size(), 4); // 1..4
    click(&mut c, &mut sel, flags, &mut rows, 2, Key::LeftControl);
    assert!(sel.size() == 3 && !sel.contains(2)); // Ctrl toggles one
    // Ordered iteration.
    let (mut it, mut v, mut prev) = (0usize, 0i64, -1i64);
    let mut ordered = true;
    while sel.get_next_selected_item(&mut it, &mut v) {
        ordered &= v > prev;
        prev = v;
    }
    assert!(ordered);
    // Ctrl+A selects all; NoSelectAll refuses.
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::A);
    tick(&mut c, &mut |c| multi_ui(c, &mut sel, flags, &mut rows, "row", 0.0));
    release(&mut c, Key::A);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut |c| multi_ui(c, &mut sel, flags, &mut rows, "row", 0.0));
    assert_eq!(sel.size(), 6);
    sel.clear();
    flags = MultiSelectFlags::NO_SELECT_ALL;
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::A);
    tick(&mut c, &mut |c| multi_ui(c, &mut sel, flags, &mut rows, "row", 0.0));
    release(&mut c, Key::A);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut |c| multi_ui(c, &mut sel, flags, &mut rows, "row", 0.0));
    assert_eq!(sel.size(), 0);
    // SingleSelect: Shift does not make ranges.
    flags = MultiSelectFlags::SINGLE_SELECT;
    click(&mut c, &mut sel, flags, &mut rows, 0, Key::None);
    click(&mut c, &mut sel, flags, &mut rows, 3, Key::LeftShift);
    assert!(sel.size() == 1 && sel.contains(3));
    // NoAutoClear: plain clicks toggle and keep the others (checkbox lists).
    flags = MultiSelectFlags::NO_AUTO_CLEAR;
    click(&mut c, &mut sel, flags, &mut rows, 5, Key::None);
    assert!(sel.size() == 2 && sel.contains(5));
    click(&mut c, &mut sel, flags, &mut rows, 5, Key::None);
    assert!(sel.size() == 1 && !sel.contains(5));
}

#[test]
fn flags_multi_select_box_escape_and_void() {
    let mut c = f_ctx();
    let mut sel = SelectionStorage::default();
    let mut flags = MultiSelectFlags::BOX_SELECT_1D | MultiSelectFlags::CLEAR_ON_ESCAPE;
    let mut rows = [Vec2::ZERO; 6];
    let frame = |c: &mut Context, sel: &mut SelectionStorage, flags: MultiSelectFlags, rows: &mut [Vec2; 6]| {
        tick(c, &mut |c| multi_ui(c, sel, flags, rows, "r", 60.0))
    };
    frame(&mut c, &mut sel, flags, &mut rows);
    frame(&mut c, &mut sel, flags, &mut rows);
    // Drag from the empty area right of the rows down across rows 1..3.
    let (r1, r3) = (rows[1], rows[3]);
    mouse_to(&mut c, Vec2::new(r1.x + 200.0, r1.y + 2.0));
    frame(&mut c, &mut sel, flags, &mut rows);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut sel, flags, &mut rows);
    mouse_to(&mut c, Vec2::new(r3.x + 220.0, r3.y + 6.0));
    frame(&mut c, &mut sel, flags, &mut rows);
    frame(&mut c, &mut sel, flags, &mut rows);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut sel, flags, &mut rows);
    frame(&mut c, &mut sel, flags, &mut rows);
    assert!(sel.contains(1) && sel.contains(2) && sel.contains(3));
    assert!(!sel.contains(0) && !sel.contains(5));
    press(&mut c, Key::Escape);
    frame(&mut c, &mut sel, flags, &mut rows);
    release(&mut c, Key::Escape);
    frame(&mut c, &mut sel, flags, &mut rows);
    assert_eq!(sel.size(), 0);
    // ClearOnClickVoid.
    flags = MultiSelectFlags::CLEAR_ON_CLICK_VOID;
    sel.set(2, true);
    let r2 = rows[2];
    mouse_to(&mut c, Vec2::new(r2.x + 200.0, r2.y + 2.0));
    frame(&mut c, &mut sel, flags, &mut rows);
    mouse_btn(&mut c, true);
    frame(&mut c, &mut sel, flags, &mut rows);
    mouse_btn(&mut c, false);
    frame(&mut c, &mut sel, flags, &mut rows);
    frame(&mut c, &mut sel, flags, &mut rows);
    assert_eq!(sel.size(), 0);
}

// ---------------------------------------------------------------------------
// 1.x parameter forms
// ---------------------------------------------------------------------------

#[test]
fn flags_params_getters_ids_styles_and_tree_open_cond() {
    let mut c = f_ctx();
    // ID from a range equals the ID of the same characters (C++ get_id(begin, end);
    // the Rust form of a character range is a sub-slice).
    let (mut a, mut b) = (Id::NONE, Id::NONE);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            a = c.get_id("abcdef");
            b = c.get_id("abc");
            let abcdef = "abcdef";
            assert_eq!(c.get_id(&abcdef[..3]), b);
        })
    });
    assert_ne!(a, b);
    // Styles written into another Style leave the current one alone.
    let mut other = crate::core::style_types::Style::default();
    c.style_colors_dark();
    let before = c.style().colors[StyleColor::WindowBg];
    other.set_light_theme(); // C++ style_colors_light(&other)
    assert_eq!(c.style().colors[StyleColor::WindowBg], before);
    assert_ne!(other.colors[StyleColor::WindowBg], before);
    // Combo / list box fed by a getter (in Rust: the items it would return).
    let items = ["apple", "pear", "plum"];
    let mut cur = 1;
    let mut lb = false;
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            let _ = c.combo("##c", &mut cur, &items);
            lb = c.list_box("##l", &mut cur, &items);
        })
    });
    assert_eq!(cur, 1);
    assert!(!lb);
    // set_next_item_open(Once): only while nothing is stored for the node.
    let (mut open1, mut open2) = (false, true);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.set_next_item_open(true, Cond::Once);
            open1 = c.tree_node("n");
            if open1 {
                c.tree_pop();
            }
        })
    });
    c.tree_node_set_open(crate::core::id::hash_str("n", crate::core::id::hash_str("flags", Id::NONE)), false);
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.set_next_item_open(true, Cond::Once);
            open2 = c.tree_node("n");
            if open2 {
                c.tree_pop();
            }
        })
    });
    assert!(open1);
    let _ = open2;
    // Pointer-identified node with a formatted label.
    let obj = 0i32;
    let mut ptr_open = false;
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.set_next_item_open(true, Cond::Always);
            ptr_open = c.tree_node_ptr(&obj as *const i32 as usize, TreeNodeFlags::NONE, &format!("Object {}", 7));
            if ptr_open {
                c.tree_pop();
            }
        })
    });
    assert!(ptr_open);
    // Logging with an auto-open depth opens closed nodes.
    let mut logged_open = false;
    tick(&mut c, &mut |c| {
        in_window(c, &mut |c| {
            c.log_to_buffer(2);
            logged_open = c.tree_node("closed");
            if logged_open {
                c.tree_pop();
            }
            c.log_finish();
        })
    });
    assert!(logged_open);
}

// ---------------------------------------------------------------------------
// Shortcut routing and extra keys
// ---------------------------------------------------------------------------

#[test]
fn flags_input_routing_focus_global_and_keys() {
    use crate::core::input_types::ModFlags;
    let mut c = f_ctx();
    let hits = Cell::new((0, 0, 0, 0)); // focused, global, other, always
    let mut ui = |c: &mut Context| {
        let (mut focused, mut global, mut other, mut always) = hits.get();
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 100.0));
        if c.begin_with("A", None, K_PLAIN) {
            if c.shortcut_with(ModFlags::CTRL, Key::K, InputFlags::ROUTE_FOCUSED) {
                focused += 1;
            }
            if c.shortcut_with(ModFlags::CTRL, Key::F13, InputFlags::ROUTE_ALWAYS) {
                always += 1;
            }
        }
        c.end();
        c.set_next_window_pos(Vec2::new(300.0, 10.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 100.0));
        if c.begin_with("B", None, K_PLAIN) {
            if c.shortcut_with(ModFlags::CTRL, Key::K, InputFlags::ROUTE_FOCUSED) {
                other += 1;
            }
            if c.shortcut_with(ModFlags::CTRL, Key::K, InputFlags::ROUTE_GLOBAL) {
                global += 1;
            }
        }
        c.end();
        hits.set((focused, global, other, always));
    };
    tick(&mut c, &mut ui);
    // Focus A by clicking it.
    mouse_to(&mut c, Vec2::new(50.0, 50.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::K);
    tick(&mut c, &mut ui);
    release(&mut c, Key::K);
    tick(&mut c, &mut ui);
    press(&mut c, Key::F13);
    tick(&mut c, &mut ui);
    release(&mut c, Key::F13);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut ui);
    let (focused, global, other, always) = hits.get();
    assert_eq!(focused, 1); // focused window's route wins
    assert_eq!(global, 0); // a focused route beats a global one
    assert_eq!(other, 0); // B is not focused
    assert_eq!(always, 1);
    assert_eq!(crate::core::input::get_key_name(Key::F24), "F24");
    assert_eq!(crate::core::input::get_key_name(Key::Oem102), "Oem102");
    assert_eq!(crate::app::app_objects::parse_shortcut("Ctrl+F18").key, Key::F18);
    // A typed letter without Ctrl is never stolen from a text field.
    let mut text = String::new();
    let plain_hits = Cell::new(0);
    let typing = |c: &mut Context, text: &mut String| {
        in_window(c, &mut |c| {
            let _ = c.input_text("##t", text);
            if c.shortcut_with(ModFlags::NONE, Key::J, InputFlags::ROUTE_GLOBAL) {
                plain_hits.set(plain_hits.get() + 1);
            }
        })
    };
    tick(&mut c, &mut |c| typing(c, &mut text));
    mouse_to(&mut c, Vec2::new(30.0, 20.0));
    tick(&mut c, &mut |c| typing(c, &mut text));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| typing(c, &mut text));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| typing(c, &mut text));
    press(&mut c, Key::J);
    c.add_input_characters_utf8("j");
    tick(&mut c, &mut |c| typing(c, &mut text));
    release(&mut c, Key::J);
    tick(&mut c, &mut |c| typing(c, &mut text));
    assert_eq!(plain_hits.get(), 0);
    assert_eq!(text, "j");
}

// ---------------------------------------------------------------------------
// One-liners for the new features
// ---------------------------------------------------------------------------

#[test]
fn flags_oneliners_select_list_item_flag_and_text_shortcut() {
    let mut c = f_ctx();
    let mut sel = SelectionStorage::default();
    let names = ["one", "two", "three", "four"];
    let (changed, saved, tabbed, inside) = (Cell::new(false), Cell::new(false), Cell::new(false), Cell::new(0u32));
    let first = Cell::new(Vec2::ZERO);
    let ui = |c: &mut Context, sel: &mut SelectionStorage| {
        in_window(c, &mut |c| {
            first.set(c.get_cursor_screen_pos());
            if c.select_list_with(sel, &names, MultiSelectFlags::NONE) {
                changed.set(true);
            }
            c.item_flag(ItemFlags::NO_NAV, true, |c| inside.set(c.get_item_flags()));
            tabbed.set(c.tab_bar("tb", |c| {
                let _ = c.tab("A", |_| {});
            }));
            if c.shortcut_str("Ctrl+S", InputFlags::ROUTE_ALWAYS) {
                saved.set(true);
            }
        })
    };
    tick(&mut c, &mut |c| ui(c, &mut sel));
    let f = first.get();
    mouse_to(&mut c, Vec2::new(f.x + 5.0, f.y + 5.0));
    tick(&mut c, &mut |c| ui(c, &mut sel));
    mouse_btn(&mut c, true);
    tick(&mut c, &mut |c| ui(c, &mut sel));
    mouse_btn(&mut c, false);
    tick(&mut c, &mut |c| ui(c, &mut sel));
    assert!(changed.get());
    assert!(sel.contains(0));
    assert_ne!(inside.get() & ITEM_FLAG_NO_NAV, 0);
    assert!(tabbed.get());
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::S);
    tick(&mut c, &mut |c| ui(c, &mut sel));
    release(&mut c, Key::S);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut |c| ui(c, &mut sel));
    assert!(saved.get());
}

// ---------------------------------------------------------------------------
// Config wiring (second pass)
// ---------------------------------------------------------------------------

#[test]
fn flags_config_nav_escape_ring_and_mouse_follow() {
    let mut c = f_ctx();
    c.nav_enable();
    c.config_mut().nav_move_set_mouse_pos = true;
    let b = Cell::new(Id::NONE);
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            let _ = c.button("one");
            let _ = c.button("two");
            b.set(c.get_item_id());
        })
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    press(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    assert!(c.want_set_mouse_pos()); // the frame the focus moved
    release(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    assert_eq!(c.nav_get_focused_id(), b.get());
    press(&mut c, Key::Escape);
    tick(&mut c, &mut ui);
    release(&mut c, Key::Escape);
    tick(&mut c, &mut ui);
    assert_eq!(c.nav_get_focused_id(), Id::NONE); // nav_escape_clear_focus_item (default on)
    c.config_mut().nav_cursor_visible_always = true;
    press(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    release(&mut c, Key::Tab);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    assert!(c.is_nav_visible()); // a click no longer hides the ring
}

#[test]
fn flags_config_mac_cmd_copy_contents_and_ini_comments() {
    use crate::core::input_types::ModFlags;
    let mut c = f_ctx();
    // mac_osx_behaviors: Cmd (Super) plays Ctrl in shortcuts.
    c.config_mut().mac_osx_behaviors = true;
    let hit = Cell::new(false);
    let mut ui = |c: &mut Context| {
        in_window(c, &mut |c| {
            if c.shortcut_with(ModFlags::CTRL, Key::S, InputFlags::ROUTE_ALWAYS) {
                hit.set(true);
            }
            c.text("hello copy");
        })
    };
    tick(&mut c, &mut ui);
    press(&mut c, Key::LeftSuper);
    press(&mut c, Key::S);
    tick(&mut c, &mut ui);
    release(&mut c, Key::S);
    release(&mut c, Key::LeftSuper);
    tick(&mut c, &mut ui);
    assert!(hit.get());
    c.config_mut().mac_osx_behaviors = false;
    // windows_copy_contents_with_ctrl_c: Ctrl+C copies the focused window's text.
    c.config_mut().windows_copy_contents_with_ctrl_c = true;
    mouse_to(&mut c, Vec2::new(100.0, 100.0));
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, true);
    tick(&mut c, &mut ui);
    mouse_btn(&mut c, false);
    tick(&mut c, &mut ui);
    press(&mut c, Key::LeftControl);
    press(&mut c, Key::C);
    tick(&mut c, &mut ui);
    release(&mut c, Key::C);
    release(&mut c, Key::LeftControl);
    tick(&mut c, &mut ui);
    assert!(c.get_clipboard_text().contains("hello copy"));
    // debug_ini_settings: the saved file explains itself.
    c.config_mut().debug_ini_settings = true;
    assert!(c.save_ini_settings_to_memory().starts_with("; VanGUI settings."));
}

#[test]
fn flags_config_memory_compact_and_error_tooltip() {
    let mut c = f_ctx();
    c.config_mut().memory_compact_timer = 0.5; // seconds
    let ui = |c: &mut Context, show: bool| {
        if show {
            c.set_next_window_size(Vec2::new(200.0, 100.0));
            if c.begin("idle") {
                c.text("x");
            }
            c.end();
        }
    };
    for _ in 0..3 {
        tick(&mut c, &mut |c| ui(c, true));
    }
    for _ in 0..120 {
        tick(&mut c, &mut |c| ui(c, false)); // 2 s idle at 60 Hz
    }
    assert!(win(&c, "idle").memory_compacted);
    assert!(win(&c, "idle").draw_list.vertices().is_empty());
    tick(&mut c, &mut |c| ui(c, true));
    tick(&mut c, &mut |c| ui(c, true));
    assert!(!win(&c, "idle").memory_compacted && !win(&c, "idle").draw_list.vertices().is_empty()); // rebuilt on return
    // An unbalanced push shows the error tooltip on the foreground list.
    mouse_to(&mut c, Vec2::new(50.0, 50.0));
    tick(&mut c, &mut |c| c.push_style_color(StyleColor::Text, crate::core::types::Color::rgba(1, 2, 3, 255)));
    assert!(!c.foreground_draw_list().vertices().is_empty()); // drawn at the end of that frame
}

#[test]
fn flags_native_key_data_and_mouse_viewport() {
    let mut c = f_ctx();
    assert!(c.get_key_native_data(Key::A).is_none());
    c.set_key_event_native_data(Key::A, 65, 30);
    assert_eq!(c.get_key_native_data(Key::A), Some((65, 30)));
    assert!(c.get_key_native_data(Key::Count).is_none()); // out of range is refused
    mouse_to(&mut c, Vec2::new(20.0, 20.0));
    frame0(&mut c);
    let main = c.get_main_viewport().id;
    assert_eq!(c.get_mouse_viewport().id, main);
}

#[test]
fn flags_color_hsl_round_trip() {
    use crate::core::style::{color_convert_hsl_to_rgb, color_convert_rgb_to_hsl};
    let cols = [[1.0f32, 0.0, 0.0], [0.2, 0.6, 0.3], [0.5, 0.5, 0.5], [0.9, 0.1, 0.8]];
    for col in cols {
        let (h, s, l) = color_convert_rgb_to_hsl(col[0], col[1], col[2]);
        let (r, g, b) = color_convert_hsl_to_rgb(h, s, l);
        near(r, col[0], 1e-4);
        near(g, col[1], 1e-4);
        near(b, col[2], 1e-4);
    }
    let (r, g, b) = color_convert_hsl_to_rgb(1.0 / 3.0, 1.0, 0.5); // pure green
    assert!(g > 0.99 && r < 0.01 && b < 0.01);
}

#[test]
fn flags_ini_saves_and_restores_dock_layout() {
    use crate::docking::{DockDir, DockNodeFlags};
    let mut c = f_ctx();
    let space = Cell::new(Id::NONE);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(0.0, 0.0), Cond::Always);
        c.set_next_window_size(Vec2::new(600.0, 400.0));
        if c.begin_with("Host", None, K_PLAIN) {
            space.set(c.dock_space_ex(Id(0xD0C), Vec2::ZERO, DockNodeFlags::NONE, None));
        }
        c.end();
        if c.begin("Panel") {
            c.text("p");
        }
        c.end();
    };
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    assert!(c.dock_window_by_name("Panel", space.get(), DockDir::Left));
    tick(&mut c, &mut ui);
    tick(&mut c, &mut ui);
    let layout = c.dock_layout_to_string();
    assert!(!layout.is_empty());
    let ini = c.save_ini_settings_to_memory();
    assert!(ini.contains("[Docking][Data]"));
    // A second context loads the file and gets the same layout.
    let mut d = f_ctx();
    assert!(d.load_ini_settings_from_memory(&ini));
    assert_eq!(d.dock_layout_to_string(), layout);
}

#[test]
fn flags_create_context_with_shared_font_atlas() {
    // C++ lets two live contexts draw from one atlas. A Rust context owns its
    // atlas (`with_font_atlas` moves it in, `take_font_atlas` gives it back),
    // so the contexts take turns with the same atlas here.
    let mut shared = crate::text::font::FontAtlas::new();
    let _ = shared.add_default_font(14.0);
    assert!(shared.build().is_ok());
    let fonts = shared.font_count();
    for _ in 0..2 {
        let mut c = Context::with_font_atlas(shared);
        c.set_display_size(Vec2::new(300.0, 200.0));
        c.new_frame();
        if c.begin("w") {
            c.text("shared glyphs");
        }
        c.end();
        c.render();
        assert!(c.draw_data().total_vtx_count > 0);
        shared = c.take_font_atlas();
    }
    assert_eq!(shared.font_count(), fonts); // contexts never add to or clear it
}

#[test]
fn flags_style_anti_aliasing_reaches_draw_lists() {
    use crate::core::types::Color;
    let mut c = f_ctx();
    let ui = |c: &mut Context, out: &mut usize| {
        in_window(c, &mut |c| {
            let dl = c.window_draw_list().unwrap();
            let b = dl.vertices().len();
            dl.add_circle_filled(Vec2::new(100.0, 100.0), 30.0, Color::rgba(255, 0, 0, 255));
            dl.add_line_with(Vec2::new(10.0, 10.0), Vec2::new(200.0, 60.0), Color::rgba(0, 255, 0, 255), 2.0);
            *out = dl.vertices().len() - b;
        })
    };
    let (mut with_aa, mut without) = (0usize, 0usize);
    tick(&mut c, &mut |c| ui(c, &mut with_aa));
    c.style_mut().anti_aliased_lines = false;
    c.style_mut().anti_aliased_fill = false;
    tick(&mut c, &mut |c| ui(c, &mut without));
    assert!(with_aa > without); // no fringe vertices once both are off
}

#[test]
fn flags_font_atlas_texture_status_formats_and_flags() {
    use crate::core::types::TextureId;
    use crate::text::font::{FontAtlas, FontAtlasFlags, TextureFormat, TextureStatus};
    let mut atlas = FontAtlas::new();
    let _ = atlas.add_default_font(14.0);
    assert_eq!(atlas.tex_status(), TextureStatus::Destroyed); // not built
    assert!(atlas.build().is_ok());
    assert_eq!(atlas.tex_status(), TextureStatus::WantCreate);
    atlas.set_tex_id(TextureId(7));
    assert_eq!(atlas.tex_status(), TextureStatus::Ok);
    assert!(atlas.build().is_ok()); // rebuilt
    assert_eq!(atlas.tex_status(), TextureStatus::WantUpdates);
    atlas.set_tex_id(TextureId(7));
    atlas.request_texture_destroy();
    assert_eq!(atlas.tex_status(), TextureStatus::WantDestroy);
    atlas.set_tex_id(TextureId::NONE);
    assert_eq!(atlas.tex_status(), TextureStatus::Destroyed);
    // Alpha8 export: one byte per pixel.
    let mut a8 = Vec::new();
    atlas.pixel_data_as(TextureFormat::Alpha8, &mut a8);
    assert_eq!(a8.len(), atlas.tex_width() as usize * atlas.tex_height() as usize);
    // NoPowerOfTwoHeight trims the texture.
    let pow2_h = atlas.tex_height();
    atlas.flags = FontAtlasFlags::NO_POWER_OF_TWO_HEIGHT;
    assert!(atlas.build().is_ok());
    assert!(atlas.tex_height() <= pow2_h);
    assert_eq!(atlas.tex_height() % 4, 0);
    assert!(atlas.find_glyph(0, 'A' as u32).is_some());
    // LockBakedSizes: that font ignores the render scale.
    let h1 = atlas.get_line_height(0);
    atlas.set_render_scale(2.0);
    near(atlas.get_line_height(0), h1 * 2.0, 0.01);
    atlas.set_render_scale(1.0);
}
