//! `tests/test_vangui.vg`: core, widgets driven by injected input,
//! persistence, animation, text, drawing and the Enhancement Suite modules.
//! (`software_renderer_pixels_and_png` is in crates/vangui/tests/cpp_suite.rs.)

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::common::*;
use crate::anim::easing::{ease_value, EaseType};
use crate::anim::keyframes::*;
use crate::app::banners::BannerType;
use crate::app::console::ConsoleLevel;
use crate::audio::{audio_encode_wav, audio_load_wav, AudioClip};
use crate::core::context::Context;
use crate::core::flags::*;
use crate::core::helpers::{ListClipper, TextFilter};
use crate::core::id::hash_str;
use crate::core::input_types::{Event, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::docking::DockDir;
use crate::draw::draw_list::DrawList;
use crate::draw::path::{path_bounds, path_parse_svg, svg_parse, Path, SvgDocument};
use crate::keyinput::{gamepad_button_from_string, gamepad_button_name, keyinput_chord_from_string, keyinput_chord_to_string};
use crate::oneliners::{load_wav, open_video};
use crate::tables::{SortDirection, TableFlags};
use crate::text::font::{FontAtlas, FontConfig};
use crate::text::layout::{utf8_decode, utf8_encode, visible_label};
use crate::text::markdown::markdown_to_plain;
use crate::util::strings::*;
use crate::video::VideoPlayer;
use crate::widgets::curve_editor::{curve_evaluate, Curve, CurveInterp, CurveKey, Timeline, TimelineKey, TimelineTrack};
use crate::widgets::data_grid::DataGridColumn;
use crate::widgets::forms::{Date, DialogButtons, Time, Wizard};
use crate::widgets::gizmo::GizmoMode;
use crate::widgets::node_graph::{NodeGraphIO, NodeInfo, NodeLinkInfo};
use crate::widgets::panels::GalleryItem;
use crate::widgets::property_grid::{PropData, Property};

fn hash_string(s: &str) -> Id { hash_str(s, Id::NONE) }

// ---------------------------------------------------------------------------
// Core: IDs, contexts
// ---------------------------------------------------------------------------

#[test]
fn ids_are_stable_and_scoped() {
    let mut t = test_ctx();
    let (mut a, mut b, mut a2, mut scoped) = (Id::NONE, Id::NONE, Id::NONE, Id::NONE);
    run_frame(&mut t, &mut |c| {
        c.begin("W");
        a = c.get_id("item");
        b = c.get_id("other");
        a2 = c.get_id("item");
        c.push_id_int(7);
        scoped = c.get_id("item");
        c.pop_id();
        c.end();
    });
    assert!(a == a2);
    assert!(a != b);
    assert!(a != scoped);
    // "##" suffix changes the ID but not the visible label; "###" keeps only the suffix ID.
    assert!(hash_string("Save##1") != hash_string("Save##2"));
    assert!(visible_label("Save##1") == "Save");
    assert!(hash_string("Title A###win") == hash_string("Title B###win"));
}

#[test]
fn contexts_are_isolated() {
    let mut c1 = Context::new();
    let mut c2 = Context::new();
    c1.set_display_size(Vec2::new(300.0, 200.0));
    c1.set_fixed_delta_time(0.016);
    run_frame(&mut c1, &mut |c| {
        c.begin("OnlyInOne");
        c.end();
    });
    c2.set_display_size(Vec2::new(300.0, 200.0));
    c2.set_fixed_delta_time(0.016);
    run_frame(&mut c2, &mut |_| {});
    assert!(c2.find_window_by_name("OnlyInOne").is_none());
    assert!(c1.find_window_by_name("OnlyInOne").is_some());
}

#[test]
fn fixed_delta_time_is_deterministic() {
    let mut t = test_ctx();
    for _ in 0..60 {
        frame0(&mut t);
    }
    near(t.time(), 1.0, 1e-4);
    assert!(t.frame_count() == 60);
}

// ---------------------------------------------------------------------------
// Widgets driven by injected input
// ---------------------------------------------------------------------------

#[test]
fn button_click_requires_press_and_release_inside() {
    let mut t = test_ctx();
    let clicks = Cell::new(0);
    let r = Cell::new(Rect::default());
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        c.begin("W");
        if c.button("Press me") {
            clicks.set(clicks.get() + 1);
        }
        r.set(item_rect(c));
        c.end();
    };
    run_frame(&mut t, &mut ui);
    click_at(&mut t, r.get().center(), &mut ui);
    assert_eq!(clicks.get(), 1);

    // Press inside, release outside: no click.
    let rr = r.get();
    t.add_mouse_pos_event(rr.center().x, rr.center().y);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut ui);
    t.add_mouse_pos_event(rr.max.x + 200.0, rr.max.y + 200.0);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut ui);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn checkbox_slider_and_drag() {
    let mut t = test_ctx();
    let flag = Cell::new(false);
    let v = Cell::new(0.5f32);
    let n = Cell::new(0i32);
    let (cb, sl, dr) = (Cell::new(Rect::default()), Cell::new(Rect::default()), Cell::new(Rect::default()));
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(400.0, 300.0));
        c.begin("W");
        let mut f = flag.get();
        c.checkbox("Flag", &mut f);
        flag.set(f);
        cb.set(item_rect(c));
        let mut vv = v.get();
        c.slider_float("Value", &mut vv, 0.0, 1.0);
        v.set(vv);
        sl.set(item_rect(c));
        let mut nn = n.get();
        c.drag_int_with("Count", &mut nn, 1.0, 0, 10, "%d", SliderFlags::NONE);
        n.set(nn);
        dr.set(item_rect(c));
        c.end();
    };
    run_frame(&mut t, &mut ui);
    click_at(&mut t, cb.get().center(), &mut ui);
    assert!(flag.get());
    click_at(&mut t, Vec2::new(sl.get().min.x + 2.0, sl.get().center().y), &mut ui);
    assert!(v.get() < 0.05);

    // Dragging an int far to the right saturates at its max.
    let d = dr.get();
    t.add_mouse_pos_event(d.center().x, d.center().y);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut ui);
    for i in 1..=10 {
        t.add_mouse_pos_event(d.center().x + 50.0 * i as f32, d.center().y);
        run_frame(&mut t, &mut ui);
    }
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut ui);
    assert_eq!(n.get(), 10);
}

#[test]
fn input_text_typing_editing_and_utf8() {
    let mut t = test_ctx();
    let s = RefCell::new(String::from("ab"));
    let r = Cell::new(Rect::default());
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.begin("W");
        c.input_text("Edit", &mut s.borrow_mut());
        r.set(item_rect(c));
        c.end();
    };
    run_frame(&mut t, &mut ui);
    click_at(&mut t, Vec2::new(r.get().min.x + 100.0, r.get().center().y), &mut ui); // focus, caret at end
    t.add_input_characters_utf8("cé€");
    run_frame(&mut t, &mut ui);
    assert_eq!(*s.borrow(), "abcé€");
    t.add_key_event(Key::Backspace, true);
    run_frame(&mut t, &mut ui);
    t.add_key_event(Key::Backspace, false);
    run_frame(&mut t, &mut ui);
    assert_eq!(*s.borrow(), "abcé"); // removes one whole code point
    t.add_key_event(Key::Home, true);
    run_frame(&mut t, &mut ui);
    t.add_key_event(Key::Home, false);
    run_frame(&mut t, &mut ui);
    t.add_input_characters_utf8(">");
    run_frame(&mut t, &mut ui);
    assert_eq!(*s.borrow(), ">abcé");
}

#[test]
fn input_text_flags_filter_characters() {
    let mut t = test_ctx();
    let dec = RefCell::new(String::new());
    let hex = RefCell::new(String::new());
    let (a, b) = (Cell::new(Rect::default()), Cell::new(Rect::default()));
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.begin("W");
        c.input_text_with("Dec", &mut dec.borrow_mut(), InputTextFlags::CHARS_DECIMAL);
        a.set(item_rect(c));
        c.input_text_with("Hex", &mut hex.borrow_mut(), InputTextFlags::CHARS_HEXADECIMAL | InputTextFlags::CHARS_UPPERCASE);
        b.set(item_rect(c));
        c.end();
    };
    run_frame(&mut t, &mut ui);
    click_at(&mut t, a.get().center(), &mut ui);
    t.add_input_characters_utf8("1x2.5e");
    run_frame(&mut t, &mut ui);
    assert_eq!(*dec.borrow(), "12.5e"); // decimal accepts scientific notation
    click_at(&mut t, b.get().center(), &mut ui);
    t.add_input_characters_utf8("ffz0");
    run_frame(&mut t, &mut ui);
    assert_eq!(*hex.borrow(), "FF0");
}

#[test]
fn clicking_a_window_brings_it_to_front() {
    let mut t = test_ctx();
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::FirstUseEver);
        c.set_next_window_size_with(Vec2::new(200.0, 150.0), Cond::FirstUseEver);
        c.begin("Back");
        c.end();
        c.set_next_window_pos(Vec2::new(100.0, 60.0), Cond::FirstUseEver);
        c.set_next_window_size_with(Vec2::new(200.0, 150.0), Cond::FirstUseEver);
        c.begin("Front");
        c.end();
    };
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    let z = |c: &Context, n: &str| {
        let w = c.find_window_by_name(n).unwrap();
        c.windows_z.iter().position(|&x| x == w).unwrap()
    };
    assert!(z(&t, "Front") > z(&t, "Back"));
    click_at(&mut t, Vec2::new(30.0, 100.0), &mut ui); // only "Back" is under this point
    assert!(z(&t, "Back") > z(&t, "Front"));
}

#[test]
fn set_next_window_cond_semantics() {
    let mut t = test_ctx();
    let pos = Cell::new(Vec2::ZERO);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(50.0, 50.0), Cond::FirstUseEver);
        c.begin("Movable");
        pos.set(c.get_window_pos());
        c.end();
    };
    run_frame(&mut t, &mut ui);
    assert!(pos.get() == Vec2::new(50.0, 50.0));
    // Drag the title bar: FirstUseEver must not snap it back.
    t.add_mouse_pos_event(80.0, 60.0);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut ui);
    t.add_mouse_pos_event(180.0, 160.0);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    assert!(pos.get() == Vec2::new(150.0, 150.0));
}

#[test]
fn popup_opens_and_closes_on_outside_click() {
    let mut t = test_ctx();
    let open_now = Cell::new(false);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.begin("W");
        if c.button("Open") {
            c.open_popup("menu");
        }
        let o = c.begin_popup("menu");
        open_now.set(o);
        if o {
            c.text("inside");
            c.end_popup();
        }
        c.end();
    };
    let r = Cell::new(Rect::default());
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut |c| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.begin("W");
        c.button("Open");
        r.set(item_rect(c));
        c.end();
    });
    click_at(&mut t, r.get().center(), &mut ui);
    run_frame(&mut t, &mut ui);
    assert!(open_now.get());
    click_at(&mut t, Vec2::new(700.0, 550.0), &mut ui);
    run_frame(&mut t, &mut ui);
    assert!(!open_now.get());
}

#[test]
fn table_sort_specs_follow_header_clicks() {
    let mut t = test_ctx();
    let header = Cell::new(Rect::default());
    let col = Cell::new(-1i32);
    let dir = Cell::new(SortDirection::None);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(500.0, 300.0));
        c.begin("W");
        if c.begin_table_with("t", 2, TableFlags::SORTABLE, Vec2::ZERO, 0.0) {
            c.table_setup_column("A");
            c.table_setup_column("B");
            c.table_next_row();
            c.table_set_column_index(0);
            c.table_header("A");
            c.table_set_column_index(1);
            c.table_header("B");
            header.set(item_rect(c));
            if let Some(s) = c.table_get_sort_specs() {
                if s.dirty && !s.specs.is_empty() {
                    col.set(s.specs[0].column_index);
                    dir.set(s.specs[0].direction);
                    s.dirty = false;
                }
            }
            c.end_table();
        }
        c.end();
    };
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    click_at(&mut t, header.get().center(), &mut ui);
    assert_eq!(col.get(), 1);
    assert!(dir.get() == SortDirection::Ascending);
    click_at(&mut t, header.get().center(), &mut ui);
    assert!(dir.get() == SortDirection::Descending);
}

#[test]
fn list_clipper_submits_only_visible_rows() {
    let mut t = test_ctx();
    let mut submitted = 0;
    run_frame(&mut t, &mut |c| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("W");
        let mut clip = ListClipper::default();
        clip.begin(c, 1_000_000, -1.0);
        while clip.step(c) {
            for i in clip.display_start..clip.display_end {
                c.text(format!("Row {i}"));
                submitted += 1;
            }
        }
        c.end();
    });
    assert!(submitted > 0);
    assert!(submitted < 40);
}

#[test]
fn text_filter_include_exclude() {
    let f = TextFilter::new("apple,banana,-rotten");
    assert!(f.pass_filter("Green APPLE"));
    assert!(f.pass_filter("banana split"));
    assert!(!f.pass_filter("rotten apple"));
    assert!(!f.pass_filter("cherry"));
    let empty = TextFilter::default();
    assert!(empty.pass_filter("anything"));
}

// ---------------------------------------------------------------------------
// Persistence: INI settings, dock layouts
// ---------------------------------------------------------------------------

#[test]
fn ini_settings_roundtrip() {
    let ini;
    {
        let mut t = test_ctx();
        run_frame(&mut t, &mut |c| {
            c.set_next_window_pos(Vec2::new(123.0, 45.0), Cond::Always);
            c.set_next_window_size(Vec2::new(321.0, 210.0));
            c.begin("Saved");
            c.end();
        });
        let data = t.save_ini_settings_to_memory();
        assert!(!data.is_empty());
        ini = data;
    }
    {
        let mut t = test_ctx();
        assert!(t.load_ini_settings_from_memory(&ini));
        let (pos, size) = (Cell::new(Vec2::ZERO), Cell::new(Vec2::ZERO));
        run_frame(&mut t, &mut |c| {
            c.begin("Saved");
            pos.set(c.get_window_pos());
            size.set(c.get_window_size());
            c.end();
        });
        assert!(pos.get() == Vec2::new(123.0, 45.0));
        assert!(size.get() == Vec2::new(321.0, 210.0));
    }
    {
        let mut t = test_ctx(); // garbage must be rejected or ignored, never crash
        let junk = "[Window][x]\nPos=abc,1e999\nSize=-5,-5\n[[[\n\0\0Collapsed=7";
        let _ = t.load_ini_settings_from_memory(junk);
        run_frame(&mut t, &mut |c| {
            c.begin("x");
            c.end();
        });
    }
}

#[test]
fn dock_layout_roundtrip_and_docking() {
    let mut t = test_ctx();
    let (root, left, right) = (Cell::new(Id::NONE), Cell::new(Id::NONE), Cell::new(Id::NONE));
    let built = Cell::new(false);
    let mut ui = |c: &mut Context| {
        root.set(c.dock_space_over_viewport());
        if !built.get() {
            built.set(true);
            if let Some((l, r)) = c.dock_builder_split(root.get(), DockDir::Left, 0.25) {
                left.set(l);
                right.set(r);
            }
            c.dock_window_by_name("A", left.get(), DockDir::None);
            c.dock_window_by_name("B", right.get(), DockDir::None);
        }
        c.begin("A");
        c.end();
        c.begin("B");
        c.end();
    };
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    let wid = Context::get_window_id;
    assert!(t.is_window_docked(wid("A")));
    assert!(t.is_window_docked(wid("B")));
    let lr = t.get_dock_node_rect(left.get());
    near(lr.width(), 800.0 * 0.25, 4.0);

    let saved = t.dock_layout_to_string();
    assert!(!saved.is_empty());
    t.dock_builder_clear();
    run_frame(&mut t, &mut ui);
    assert!(!t.is_window_docked(wid("A")));
    t.dock_layout_from_string(&saved);
    run_frame(&mut t, &mut ui);
    assert!(t.is_window_docked(wid("A")));
    assert_eq!(t.dock_layout_to_string(), saved);

    assert!(t.undock_window(wid("B")));
    assert!(!t.is_window_docked(wid("B")));
    t.dock_layout_from_string("garbage ( ( ) 12 zz"); // must not crash or corrupt
    run_frame(&mut t, &mut ui);
}

// ---------------------------------------------------------------------------
// Animation
// ---------------------------------------------------------------------------

#[test]
fn easing_endpoints() {
    for e in EaseType::ALL {
        near(ease_value(e, 0.0), 0.0, 1e-3);
        near(ease_value(e, 1.0), 1.0, 1e-3);
    }
}

#[test]
fn anim_lerp_converges() {
    let mut t = test_ctx();
    let mut v = 0.0f32;
    for _ in 0..240 {
        run_frame(&mut t, &mut |c| v = c.anim_lerp(hash_string("x"), 10.0, 8.0));
    }
    near(v, 10.0, 0.01);
}

// ---------------------------------------------------------------------------
// Text, fonts, drawing
// ---------------------------------------------------------------------------

#[test]
fn utf8_decode_encode_and_malformed() {
    let s: &[u8] = b"A\xC3\xA9\xE2\x82\xAC\xF0\x9F\x98\x80";
    let mut p = 0usize;
    assert_eq!(utf8_decode(s, &mut p), 0x41);
    assert_eq!(utf8_decode(s, &mut p), 0xE9);
    assert_eq!(utf8_decode(s, &mut p), 0x20AC);
    assert_eq!(utf8_decode(s, &mut p), 0x1F600);
    assert!(p == s.len());
    let mut buf = [0u8; 4];
    assert_eq!(utf8_encode(0x20AC, &mut buf), 3);
    assert!(buf[..3] == *b"\xE2\x82\xAC");
    // Truncated / invalid sequences decode to U+FFFD and always make progress.
    let bad: &[u8] = b"\xE2\x82\xC3\xFF\x80";
    let mut q = 0usize;
    let mut n = 0;
    while q < bad.len() && n < 10 {
        let _ = utf8_decode(bad, &mut q);
        n += 1;
    }
    assert!(q == bad.len());
    assert!(n <= 5);
}

#[test]
fn default_font_atlas() {
    let t = test_ctx();
    let atlas = t.font_atlas();
    assert!(atlas.font_count() >= 1);
    let a = t.calc_text_size("A");
    let ab = t.calc_text_size("AB");
    assert!(a.x > 0.0 && ab.x > a.x);
    near(a.y, t.get_text_line_height(), 0.5);
    assert!(t.calc_text_size("A##hidden").x == a.x);
}

#[test]
fn malformed_truetype_is_rejected_safely() {
    let mut atlas = FontAtlas::default();
    let mut mt = Mt19937::new(1234);
    let mut rng = || mt.next_u32();
    for iter in 0..3000 {
        let len = 12 + (rng() % 600) as usize;
        let mut data: Vec<u8> = (0..len).map(|_| rng() as u8).collect();
        // Make most of them look like a font so the table walker gets exercised.
        if iter % 4 != 0 {
            data[0] = 0;
            data[1] = 1;
            data[2] = 0;
            data[3] = 0;
            data[4] = 0;
            data[5] = (1 + rng() % 12) as u8;
        }
        let cfg = FontConfig { ttf_data: &data, size_pixels: 13.0, ..Default::default() };
        let _ = atlas.add_font(&cfg); // must return an error or a font — never crash or read OOB
    }
    let empty = FontConfig::default();
    assert!(atlas.add_font(&empty).is_err());
    assert!(atlas.add_font_from_file("/definitely/not/here.ttf", 13.0, None).is_err());
}

#[test]
fn draw_list_geometry_clip_and_channels() {
    let mut dl = DrawList::default();
    dl.reset_for_new_frame();
    dl.push_clip_rect_with(Rect::new(Vec2::ZERO, Vec2::new(100.0, 100.0)), false);
    dl.add_rect_filled(Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0), Color::rgba(255, 0, 0, 255));
    assert!(dl.vtx_count() > 0 && dl.idx_count() % 3 == 0);
    for &i in dl.indices() {
        assert!(i < dl.vtx_count());
    }

    // Nested clip rects intersect.
    dl.push_clip_rect(Rect::new(Vec2::new(50.0, 50.0), Vec2::new(200.0, 200.0)));
    assert!(dl.clip_rect() == Rect::new(Vec2::new(50.0, 50.0), Vec2::new(100.0, 100.0)));
    dl.pop_clip_rect();

    // Channels: content drawn into channel 1 first must still end up after channel 0.
    dl.channels_split(2);
    dl.channels_set_current(1);
    dl.add_rect_filled(Vec2::ZERO, Vec2::new(5.0, 5.0), Color::rgba(0, 255, 0, 255));
    dl.channels_set_current(0);
    dl.add_rect_filled(Vec2::ZERO, Vec2::new(5.0, 5.0), Color::rgba(0, 0, 255, 255));
    dl.channels_merge();
    let v = dl.vertices();
    assert!(!v.is_empty());
    // The last triangle drawn belongs to the green (channel 1) rectangle.
    let last = *dl.indices().last().unwrap() as usize;
    assert!(v[last].col.g() == 255);
    dl.pop_clip_rect();

    // Degenerate input is a no-op, not a crash.
    let before = dl.vtx_count();
    dl.add_polyline(&[], Color::rgba(255, 255, 255, 255), true);
    dl.add_concave_poly_filled(&[], Color::rgba(255, 255, 255, 255));
    dl.add_circle_filled(Vec2::ZERO, 0.0, Color::rgba(255, 255, 255, 255));
    assert_eq!(dl.vtx_count(), before);
}

// ---------------------------------------------------------------------------
// Enhancement Suite modules
// ---------------------------------------------------------------------------

#[test]
fn signals_undo_tasks_and_strings() {
    let mut t = test_ctx();
    let calls = Rc::new(Cell::new(0));
    let last = Rc::new(RefCell::new(String::new()));
    let (c2, l2) = (calls.clone(), last.clone());
    let id = t.signal_connect("ping", Rc::new(move |_: &mut Context, payload: &str| {
        c2.set(c2.get() + 1);
        *l2.borrow_mut() = payload.to_string();
    }));
    t.signal_emit_with("ping", "hello");
    assert_eq!(calls.get(), 1);
    assert!(*last.borrow() == "hello");
    t.signal_disconnect("ping", id);
    t.signal_emit_with("ping", "ignored");
    assert_eq!(calls.get(), 1);

    let value = Rc::new(Cell::new(1));
    let (v1, v2) = (value.clone(), value.clone());
    t.undo_push("set", Box::new(move |_: &mut Context| v1.set(0)), Box::new(move |_: &mut Context| v2.set(1)));
    assert!(t.undo_available());
    assert!(t.undo_step());
    assert_eq!(value.get(), 0);
    assert!(t.redo_step());
    assert_eq!(value.get(), 1);
    t.undo_clear();
    assert!(!t.undo_available());
    assert!(!t.redo_available());

    let ran = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
    let r2 = ran.clone();
    t.thread_post(Box::new(move |_| {
        r2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    assert_eq!(t.thread_pending(), 1);
    assert_eq!(t.thread_drain(), 1);
    assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);

    assert!(string_trim("  a b \t") == "a b");
    let parts = string_split("a,,b", ',');
    assert_eq!(parts.len(), 3);
    assert!(string_join(&parts, "-") == "a--b");
    assert!(string_starts_with("vangui", "van"));
    assert!(string_ends_with("vangui", "gui"));
    assert!(string_to_lower("AbC") == "abc");
    assert!(string_to_upper("AbC") == "ABC");
    assert_eq!(string_to_int(" -42 ", 7), -42);
    assert_eq!(string_to_int("42x", 7), 7);
    near(string_to_float(" 1.5 ", 0.0), 1.5, 1e-4);
    near(string_to_float("nan", 3.0), 3.0, 1e-4);
}

#[test]
fn dialogs_forms_and_reorder_run_headless() {
    let mut t = test_ctx();
    let mut wizard = Wizard { step_count: 3, ..Default::default() };
    let mut items: Vec<String> = vec!["one".into(), "two".into(), "three".into()];
    let mut selected = 0;
    let mut date = Date { year: 2026, month: 2, day: 28 };
    let mut time = Time { hour: 23, minute: 59, second: 58 };
    let mut name = String::from("edit me");
    let mut weight = 1.5f32;
    let mut enabled = true;
    let mut choice = 0;
    let choices = ["A", "B"];

    for _ in 0..4 {
        run_frame(&mut t, &mut |c| {
            c.set_next_window_pos(Vec2::ZERO, Cond::Always);
            c.set_next_window_size(Vec2::new(640.0, 520.0));
            c.begin("Tools2");
            c.message_box_with("confirm", "Remove?", "This cannot be undone.", DialogButtons::YesNo);
            c.form_begin_with("form", 0.0);
            c.form_input_text("Name", &mut name);
            c.form_input_float("Weight", &mut weight);
            c.form_checkbox("Enabled", &mut enabled);
            c.form_combo("Choice", &mut choice, &choices);
            c.form_end();
            if c.wizard_begin("wiz", &mut wizard) {
                c.text_unformatted("page content");
                c.wizard_end(&mut wizard);
            }
            c.date_picker("date", &mut date);
            c.time_picker("time", &mut time);
            c.drop_zone("dz", Vec2::new(160.0, 32.0), Some("text"));
            c.reorder_list_with("rl", &mut items, Vec2::new(220.0, 110.0), Some(&mut selected));
            c.end();
        });
    }
    assert!(t.message_box_is_open("confirm"));
    assert_eq!(wizard.step, 0);
    assert_eq!(date.month, 2);
    assert_eq!(date.day, 28);
    assert_eq!(time.hour, 23);
    assert_eq!(items.len(), 3);
    assert!(name == "edit me");
    assert!(t.draw_data().total_vtx_count > 500);
}

#[test]
fn curve_evaluate_interpolates() {
    let empty = Curve::default();
    assert_eq!(curve_evaluate(&empty, 0.5), 0.0);

    let key = |time: f32, value: f32| CurveKey { time, value, ..Default::default() };
    let linear = Curve { keys: vec![key(0.0, 0.0), key(1.0, 10.0)], ..Default::default() };
    near(curve_evaluate(&linear, 0.0), 0.0, 1e-4);
    near(curve_evaluate(&linear, 0.5), 5.0, 1e-4);
    near(curve_evaluate(&linear, 1.0), 10.0, 1e-4);
    near(curve_evaluate(&linear, -5.0), 0.0, 1e-4);
    near(curve_evaluate(&linear, 5.0), 10.0, 1e-4);

    let mut stepped = Curve { keys: vec![key(0.0, 0.0), key(1.0, 10.0)], ..Default::default() };
    stepped.keys[0].interp = CurveInterp::Step;
    near(curve_evaluate(&stepped, 0.5), 0.0, 1e-4);

    let mut smooth = Curve { keys: vec![key(0.0, 0.0), key(1.0, 10.0)], ..Default::default() };
    smooth.keys[0].interp = CurveInterp::Smooth;
    near(curve_evaluate(&smooth, 0.5), 5.0, 1e-4);
}

#[test]
fn enhancement_modules_run_headless() {
    let mut t = test_ctx();
    let runs = Rc::new(Cell::new(0));
    t.command_palette_clear();
    let r2 = runs.clone();
    t.command_palette_register("test.run", "Test Run", Rc::new(move |_: &mut Context| r2.set(r2.get() + 1)));
    t.console_add_command("echo", "echo text", Rc::new(|_: &mut Context, _: &str| {}));
    t.console_log_text(ConsoleLevel::Info, "hello");
    t.banner_show(BannerType::Info, "banner");

    let mut bytes: Vec<u8> = (0..64u8).collect();

    let mut graph = NodeGraphIO::default();
    graph.nodes.push(NodeInfo { id: 1, title: "A".into(), pos: Vec2::ZERO, inputs: vec!["in".into()], outputs: vec!["out".into()],
                                selected: false });
    graph.nodes.push(NodeInfo { id: 2, title: "B".into(), pos: Vec2::new(180.0, 40.0), inputs: vec!["in".into()],
                                outputs: vec!["out".into()], selected: false });
    graph.links.push(NodeLinkInfo { from_node: 1, from_output: 0, to_node: 2, to_input: 0 });

    let key = |time: f32, value: f32| CurveKey { time, value, ..Default::default() };
    let mut curve = Curve { keys: vec![key(0.0, 0.0), key(0.5, 0.8), key(1.0, 0.2)], ..Default::default() };
    let mut tl = Timeline::default();
    tl.tracks.push(TimelineTrack {
        name: "Track".into(),
        keys: vec![TimelineKey { time: 0.0, selected: false }, TimelineKey { time: 2.0, selected: false }],
        muted: false,
    });
    let mut position = Vec2::new(400.0, 300.0);
    let mut scale = Vec2::new(1.0, 1.0);
    let mut rotation = 0.0f32;

    let mut flag = true;
    let mut value = 0.5f32;
    let cols = [DataGridColumn::new("Name", 120.0), DataGridColumn::new("Count", 0.0), DataGridColumn::new("Flag", 60.0)];
    let mut cell_name = String::from("row");
    let mut cell_flag = false;
    let mut rows_drawn = 0;

    for _ in 0..4 {
        run_frame(&mut t, &mut |c| {
            c.set_next_window_pos(Vec2::ZERO, Cond::Always);
            c.set_next_window_size(Vec2::new(760.0, 560.0));
            c.begin("Enhancements");
            c.node_graph_with("ng", &mut graph, Vec2::new(320.0, 200.0), Default::default());
            c.curve_editor_with("ce", &mut curve, Default::default(), Vec2::new(320.0, 110.0), Default::default());
            c.timeline_with("tl", &mut tl, Vec2::new(320.0, 110.0), Default::default());
            c.gizmo_screen("gz", GizmoMode::Translate, &mut position, Some(&mut rotation), Some(&mut scale), 0.0, false);
            c.hex_editor_with("hex", &mut bytes, Vec2::new(420.0, 150.0), None, Default::default());
            {
                let mut props = [Property::new("Flag", PropData::Bool(&mut flag)),
                                 Property::new("Value", PropData::Float(&mut value)).range(0.0, 1.0)];
                c.property_grid("pg", &mut props);
            }
            if c.data_grid_begin_with("dg", &cols, Vec2::new(320.0, 100.0), Default::default()) {
                for _ in 0..3 {
                    c.data_grid_begin_row();
                    c.data_grid_cell_text("row");
                    c.data_grid_cell_input(&mut cell_name);
                    c.data_grid_cell_checkbox(&mut cell_flag);
                    c.data_grid_end_row();
                    rows_drawn += 1;
                }
                c.data_grid_end();
            }
            c.end();
            c.console_show();
            c.command_palette_open();
            c.command_palette_draw();
            c.banner_draw();
        });
    }
    assert!(t.command_palette_is_open());
    assert_eq!(t.command_palette_count(), 1);
    assert!(t.console_command_count() >= 1);
    assert_eq!(t.banner_count(), 1);
    assert!(rows_drawn > 0);
    assert!(t.draw_data().total_vtx_count > 1000);

    t.command_palette_close();
    t.command_palette_clear();
    t.console_clear();
    t.banner_clear();
    assert!(!t.command_palette_is_open());
    assert_eq!(t.banner_count(), 0);
    assert_eq!(runs.get(), 0); // opening the palette must not run anything by itself
}

#[test]
fn markdown_vector_and_theme_modules() {
    let mut t = test_ctx();
    assert!(!markdown_to_plain("# Title").contains('#'));
    assert!(!markdown_to_plain("Some **bold** and `code`").contains("**"));
    assert!(markdown_to_plain("- item").contains("item"));

    let mut path = Path::default();
    assert!(path_parse_svg("M 0 0 L 10 0 L 10 10 Z", &mut path));
    assert_eq!(path.commands.len(), 4);
    let bounds = path_bounds(&path);
    near(bounds.max.x, 10.0, 1e-3);
    near(bounds.max.y, 10.0, 1e-3);
    assert!(!path_parse_svg("nonsense", &mut path));

    let mut document = SvgDocument::default();
    let svg = "<svg width=\"40\" height=\"20\">\
               <rect x=\"0\" y=\"0\" width=\"10\" height=\"10\" fill=\"#ff0000\"/>\
               <circle cx=\"20\" cy=\"10\" r=\"5\" stroke=\"blue\"/>\
               <path d=\"M0 0 h10 v10 z\" fill=\"none\" stroke=\"#0f0\"/>\
               </svg>";
    assert!(svg_parse(svg, &mut document));
    assert_eq!(document.paths.len(), 3);
    near(document.width, 40.0, 1e-3);
    assert!(!svg_parse("<svg>", &mut document));

    let svg_depth = r##"<svg width="60" height="30">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#ff0000"/><stop offset="1" stop-color="#0000ff"/></linearGradient></defs>
<rect x="0" y="0" width="20" height="10" fill="url(#g)"/>
<text x="4" y="22" font-size="10" fill="#00ff00">Hi &amp; bye</text>
<circle cx="10" cy="10" r="4" transform="translate(30,0) scale(2)"/>
</svg>"##;
    assert!(svg_parse(svg_depth, &mut document));
    assert_eq!(document.gradients.len(), 1);
    assert_eq!(document.gradients[0].stops.len(), 2);
    assert_eq!(document.texts.len(), 1);
    assert!(document.texts[0].text == "Hi & bye");
    assert_eq!(document.paths[0].gradient, 0);
    run_frame(&mut t, &mut |c| c.svg_draw_with(&document, Vec2::new(120.0, 60.0)));
    assert!(t.draw_data().total_vtx_count > 0);

    let g = t.theme_generate_with(Color::rgba(200, 80, 120, 255), true, 6.0);
    t.theme_apply(&g);
    near(t.style().window_rounding, 6.0, 1e-3);
    let vss = t.theme_to_vss();
    assert!(vss.contains("style WindowBg"));
    t.style_mut().colors[StyleColor::WindowBg] = Color::rgba(1, 2, 3, 255);
    assert!(t.theme_from_vss(&vss));
    assert!(t.style().colors[StyleColor::WindowBg].r() != 1);
    assert!(!t.theme_from_vss("garbage without equals"));
    assert!(t.theme_apply_named("light"));
    assert!(t.theme_current() == "light");
    assert!(!t.theme_apply_named("nope"));
    let acme = t.theme_generate_with(Color::rgba(255, 180, 0, 255), true, 2.0);
    t.theme_register("acme", &acme);
    assert!(t.theme_has("acme"));
    assert!(t.theme_apply_named("ACME"));
    assert!(!t.theme_names().is_empty());
}

#[test]
fn panels_i18n_touch_and_vui_run_headless() {
    let mut t = test_ctx();
    t.i18n_clear();
    t.i18n_add("en", "save", "Save");
    t.i18n_add("fr", "save", "Enregistrer");
    t.i18n_add("fr", "only_fr", "Seulement");
    t.i18n_set_locale("fr");
    assert!(t.tr("save") == "Enregistrer");
    assert!(t.tr("missing") == "missing");
    assert!(t.i18n_has("only_fr"));
    assert_eq!(t.i18n_language_count(), 2);
    t.i18n_set_locale("en");
    assert!(t.tr("save") == "Save");

    let names = ["A", "B"];
    let current = Cell::new(0);
    let items = [GalleryItem::new("one"), GalleryItem::new("two"), GalleryItem::new("three")];
    let selected = Cell::new(-1);
    let area = Cell::new(Rect::default());
    let touch = Cell::new(Default::default());

    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(520.0, 430.0));
        c.begin("Layout");
        if c.panel_begin("p", "Panel", Vec2::new(240.0, 100.0)) {
            c.text_unformatted("inside");
            c.panel_end();
        }
        let mut cur = current.get();
        c.view_tabs("views", &names, Some(&mut cur));
        current.set(cur);
        let mut sel = selected.get();
        c.gallery_with("g", &items, Some(&mut sel), Vec2::new(64.0, 48.0), 300.0);
        selected.set(sel);
        let pos = c.get_cursor_screen_pos();
        area.set(Rect::new(pos, pos + Vec2::new(100.0, 40.0)));
        c.dummy(Vec2::new(100.0, 40.0));
        touch.set(c.touch_poll("touch", area.get()));
        c.end();
    };
    run_frame(&mut t, &mut ui);
    t.add_mouse_pos_event(area.get().center().x, area.get().center().y);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut ui);
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut ui);
    let ts: crate::text::i18n::TouchState = touch.get();
    assert!(ts.tapped);

    assert!(!t.vui_load("window \"Bad\" {\n  nonsense\n}"));
    assert!(!t.vui_error().is_empty());
    let source = "window \"Vui Demo\" {\n\
                  \x20 text \"hello\"\n\
                  \x20 separator\n\
                  \x20 button \"Run\" -> run\n\
                  \x20 checkbox \"Auto\" -> auto\n\
                  \x20 slider \"Volume\" 0 100 -> volume\n\
                  \x20 input \"Name\" -> name\n\
                  }\n";
    let runs = Rc::new(Cell::new(0));
    let r2 = runs.clone();
    t.vui_register("run", Rc::new(move |_: &mut Context| r2.set(r2.get() + 1)));
    assert!(t.vui_load(source));
    for _ in 0..3 {
        run_frame(&mut t, &mut |c| c.vui_draw());
    }
    assert!(t.vui_error().is_empty());
    assert!(t.draw_data().total_vtx_count > 0);
    t.vui_clear();
}

#[test]
fn demo_and_tools_windows_run_without_errors() {
    let mut t = test_ctx();
    let (mut demo, mut metrics, mut style) = (true, true, true);
    for _ in 0..5 {
        run_frame(&mut t, &mut |c| {
            c.show_demo_window_with(Some(&mut demo));
            c.show_metrics_window_with(Some(&mut metrics));
            if c.begin_with("Style", Some(&mut style), WindowFlags::NONE) {
                c.show_style_editor();
            }
            c.end();
        });
    }
    assert!(t.draw_data().total_vtx_count > 1000);
}

#[test]
fn svg_css_cache_and_vui_bindings_lists_columns_modals() {
    let mut t = test_ctx();

    let mut document = SvgDocument::default();
    let svg = "<svg width=\"120\" height=\"40\">\
               <style>\
               /* comments are ignored */\
               .base { fill: #ff0000; stroke-width: 2; }\
               rect { fill: #00ff00; }\
               #special { fill: #0000ff; }\
               .none { fill: none; }\
               text { font-size: 9; }\
               </style>\
               <rect id=\"special\" class=\"base\" width=\"10\" height=\"10\"/>\
               <rect x=\"12\" fill=\"#123456\" class=\"base\" width=\"10\" height=\"10\"/>\
               <rect x=\"24\" class=\"base\" style=\"fill:#abcdef;stroke:#010203\" width=\"10\" height=\"10\"/>\
               <rect x=\"36\" class=\"none\" width=\"10\" height=\"10\"/>\
               <text x=\"0\" y=\"30\" class=\"base\">Hi</text>\
               </svg>";
    assert!(svg_parse(svg, &mut document));
    assert_eq!(document.paths.len(), 4);
    assert_eq!(document.texts.len(), 1);
    // ID beats class, class beats the presentation attribute, inline beats all.
    assert_eq!(document.paths[0].fill.r(), 0);
    assert_eq!(document.paths[0].fill.b(), 255);
    near(document.paths[0].stroke_width, 2.0, 1e-3);
    assert_eq!(document.paths[1].fill.r(), 255);
    assert_eq!(document.paths[1].fill.g(), 0);
    assert_eq!(document.paths[2].fill.r(), 0xab);
    assert_eq!(document.paths[2].fill.g(), 0xcd);
    assert_eq!(document.paths[2].stroke.b(), 3);
    assert_eq!(document.paths[3].fill.0, 0);
    near(document.texts[0].size, 9.0, 1e-3);
    assert_eq!(document.texts[0].color.r(), 255);
    assert_eq!(document.cached_geometry.len(), document.paths.len());
    assert!(document.cached_geometry[0].points.len() >= 4);

    run_frame(&mut t, &mut |c| c.svg_draw_with(&document, Vec2::new(240.0, 80.0)));
    let first_vertices = t.draw_data().total_vtx_count;
    assert!(first_vertices > 0);
    run_frame(&mut t, &mut |c| c.svg_draw_with(&document, Vec2::new(240.0, 80.0)));
    assert!(t.draw_data().total_vtx_count == first_vertices);

    // A hand-built document has no cache; svg_draw must fall back to flattening.
    let mut manual = SvgDocument::default();
    let mut manual_path = Path::default();
    assert!(path_parse_svg("M0 0 L10 0 L10 10 Z", &mut manual_path));
    manual_path.fill = Color::rgba(20, 30, 40, 255);
    manual.paths.push(manual_path);
    manual.width = 10.0;
    manual.height = 10.0;
    run_frame(&mut t, &mut |c| c.svg_draw_with(&manual, Vec2::new(20.0, 20.0)));
    assert!(t.draw_data().total_vtx_count > 0);

    t.vui_clear();
    t.vui_define("common", "button \"Included\" -> included\n");
    let auto_save = Rc::new(Cell::new(false));
    let volume = Rc::new(Cell::new(0.25f32));
    let mode = Rc::new(Cell::new(1i32));
    let name = Rc::new(RefCell::new(String::from("Ada")));
    t.vui_bind_bool("auto", Some(auto_save.clone()));
    t.vui_bind_float("volume", Some(volume.clone()));
    t.vui_bind_int("mode", Some(mode.clone()));
    t.vui_bind_string("name", Some(name.clone()));

    let source = "window \"Vui Tools\" {\n\
                  \x20 include \"common\"\n\
                  \x20 columns 2\n\
                  \x20 text \"left\"\n\
                  \x20 next\n\
                  \x20 text \"right\"\n\
                  \x20 checkbox \"Auto\" -> auto\n\
                  \x20 slider \"Volume\" 0 100 -> volume\n\
                  \x20 input \"Name\" -> name\n\
                  \x20 list \"Mode\" \"One\" \"Two\" \"Three\" -> mode\n\
                  \x20 button \"Open\" -> open\n\
                  \x20 modal \"Confirm\" -> confirm {\n\
                  \x20   text \"Sure?\"\n\
                  \x20   button \"Close\" -> close\n\
                  \x20 }\n\
                  }\n";
    assert!(t.vui_load(source));
    assert!(t.vui_error().is_empty());
    assert!(!t.vui_get_bool("auto"));
    near(t.vui_get_float("volume"), 0.25, 1e-4);
    assert_eq!(t.vui_get_int("mode"), 1);
    assert!(t.vui_get_string("name") == "Ada");

    for _ in 0..3 {
        run_frame(&mut t, &mut |c| c.vui_draw());
    }
    assert!(t.draw_data().total_vtx_count > 0);

    t.vui_open("confirm");
    for _ in 0..2 {
        run_frame(&mut t, &mut |c| c.vui_draw());
    }
    assert!(t.is_any_popup_open());
    t.vui_close_with("confirm");
    run_frame(&mut t, &mut |c| c.vui_draw());
    assert!(!t.is_any_popup_open());

    auto_save.set(true);
    volume.set(0.75);
    mode.set(2);
    *name.borrow_mut() = "Grace".into();
    assert!(t.vui_get_bool("auto"));
    near(t.vui_get_float("volume"), 0.75, 1e-4);
    assert_eq!(t.vui_get_int("mode"), 2);
    assert!(t.vui_get_string("name") == "Grace");
    t.vui_bind_bool("auto", None);
    assert!(!t.vui_get_bool("auto"));

    t.vui_clear();
    t.vui_define("a", "include \"b\"\n");
    t.vui_define("b", "include \"a\"\n");
    assert!(!t.vui_load("include \"a\"\n"));
    assert!(t.vui_error().contains("cycle"));
    t.vui_clear();
}

#[test]
fn keyframes_charts_shortcuts_and_hud() {
    let mut t = test_ctx();
    let mut clip = AnimClip { duration: 2.0, ..Default::default() };
    anim_clip_add_key(&mut clip, "x", 0.0, 0.0, EaseType::Linear);
    anim_clip_add_key(&mut clip, "x", 2.0, 100.0, EaseType::Linear);
    anim_clip_add_key(&mut clip, "x", 2.0, 100.0, EaseType::default());
    near(anim_clip_value(&clip, "x", 0.0), 0.0, 1e-3);
    anim_clip_set_time(&mut clip, 1.0);
    near(anim_clip_value(&clip, "x", 0.0), 50.0, 1e-2);
    clip.playing = true;
    anim_clip_update(&mut clip, 0.5);
    near(clip.time, 1.5, 1e-3);
    near(anim_clip_value(&clip, "x", 0.0), 75.0, 1e-2);
    clip.loop_ = false;
    anim_clip_update(&mut clip, 10.0);
    assert!(anim_clip_finished(&clip));
    near(anim_clip_value(&clip, "missing", -7.0), -7.0, 1e-6);

    assert!(t.shortcut_register("save", "Save", ModFlags::CTRL, Key::S));
    assert_eq!(t.shortcut_count(), 1);
    assert!(t.shortcut_display("save") == "Ctrl+S");
    assert!(t.shortcut_conflict("save").is_empty());
    assert!(t.shortcut_register("save_as", "Save As", ModFlags::CTRL, Key::S));
    assert!(t.shortcut_conflict("save") == "save_as");
    assert!(t.shortcut_unregister("save_as"));
    assert!(!t.shortcut_triggered("save"));
    assert!(!t.shortcut_triggered("missing"));
    assert!(t.shortcut_unregister("save"));

    t.icon_font_add("dot", 0x25CF);
    assert_eq!(t.icon_font_lookup("dot"), Some(0x25CF));
    assert_eq!(t.icon_glyph("dot").len(), 3);
    assert!(t.icon_glyph("missing").is_empty());
    assert!(t.icon_font_count() > 10);

    t.perf_hud_reset();
    let stats = t.perf_stats();
    assert_eq!(stats.frames, 0); // no frame has run in this context yet

    let values = [3.0f32, 6.0, 2.0, 8.0];
    let points = [Vec2::new(0.1, 2.0), Vec2::new(0.5, 4.0), Vec2::new(0.9, 8.0)];
    let mut segment = 1;
    let mut stars = 2;
    let mut chip_gone = false;
    let modes = ["One", "Two", "Three"];
    for _ in 0..3 {
        run_frame(&mut t, &mut |c| {
            c.set_next_window_pos(Vec2::ZERO, Cond::Always);
            c.set_next_window_size(Vec2::new(620.0, 720.0));
            c.begin("Modules");
            c.bar_chart_with("bars", &values, Vec2::ZERO, 0.0);
            c.pie_chart_with("pie", &values, Vec2::ZERO);
            c.scatter_chart_with("scatter", &points, Vec2::ZERO, 0.0, 0.0);
            c.anim_clip_draw_with(&clip, Vec2::ZERO);
            c.segmented_control("seg", &mut segment, &modes);
            c.rating("rate", &mut stars);
            c.stat_card_text("Users", "1,204", "+12%", true);
            c.key_value_pair("Engine", "VanGUI");
            c.empty_state_message(Some("Nothing here"), Some("Add an item to begin."));
            c.chip_with("tag", Color(0), Some(&mut chip_gone));
            c.timeline_item_with("Created", "10:42", "Initial commit", true);
            c.end();
        });
    }
    assert!(t.draw_data().total_vtx_count > 100);
    let after = t.perf_stats();
    assert!(after.frames >= 1);
    assert!(after.average_ms >= 0.0);

    let (mut editor_open, mut hud_open) = (true, true);
    for _ in 0..2 {
        run_frame(&mut t, &mut |c| {
            c.theme_editor_with(Some(&mut editor_open));
            c.perf_hud_with(Some(&mut hud_open));
        });
    }
    assert!(t.theme_preset_save("zz_test"));
    assert!(t.theme_has("zz_test"));
    assert!(t.theme_preset_load("zz_test"));
}

#[test]
fn tabs_reorder_touch_pinch_and_inspector() {
    let mut t = test_ctx();
    let first_tab_content = Cell::new(false);
    let tab_centers = Cell::new([Vec2::ZERO; 3]);

    let mut tabs_ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(600.0, 300.0));
        c.begin("Tabs");
        if c.begin_tab_bar_with("bar", TabBarFlags::REORDERABLE) {
            for i in 0..3 {
                let label = format!("Tab{i}");
                let selected = c.begin_tab_item(&label);
                let mut tc = tab_centers.get();
                tc[i] = item_rect(c).center();
                tab_centers.set(tc);
                if selected {
                    if i == 0 {
                        first_tab_content.set(true);
                    }
                    c.text("content");
                    c.end_tab_item();
                }
            }
            c.end_tab_bar();
        }
        c.end();
    };

    run_frame(&mut t, &mut tabs_ui);
    let tc = tab_centers.get();
    t.add_mouse_pos_event(tc[0].x, tc[0].y);
    run_frame(&mut t, &mut tabs_ui);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut tabs_ui);
    t.add_mouse_pos_event(tc[2].x, tc[2].y);
    run_frame(&mut t, &mut tabs_ui);
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut tabs_ui);
    assert!(first_tab_content.get()); // dragging does not change the selection
    assert!(t.draw_data().total_vtx_count > 0);

    let touch = Cell::new(crate::text::i18n::TouchState::default());
    let mut touch_ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(400.0, 300.0));
        c.begin("Touch");
        let p = c.get_cursor_screen_pos();
        let area = Rect::new(p, p + Vec2::new(220.0, 120.0));
        c.dummy(Vec2::new(220.0, 120.0));
        touch.set(c.touch_poll("touch", area));
        c.end();
    };

    t.feed_event(Event::make_touch(0, 20.0, 20.0, true));
    t.feed_event(Event::make_touch(1, 120.0, 20.0, true));
    run_frame(&mut t, &mut touch_ui);
    t.feed_event(Event::make_touch_move(1, 170.0, 20.0));
    run_frame(&mut t, &mut touch_ui);
    near(touch.get().scale, 1.5, 0.05);
    t.feed_event(Event::make_touch(0, 20.0, 20.0, false));
    t.feed_event(Event::make_touch(1, 170.0, 20.0, false));
    run_frame(&mut t, &mut touch_ui);

    let mut inspector_open = true;
    run_frame(&mut t, &mut |c| c.inspector_with(Some(&mut inspector_open)));
    assert!(t.draw_data().total_vtx_count > 0);
}

#[test]
fn nav_crosses_windows_spatially() {
    let mut t = test_ctx();
    t.nav_enable();
    let (left, right) = (Cell::new(Id::NONE), Cell::new(Id::NONE));
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(180.0, 120.0));
        c.begin("NavLeft");
        c.button("L");
        left.set(c.get_item_id());
        c.end();

        c.set_next_window_pos(Vec2::new(320.0, 0.0), Cond::Always);
        c.set_next_window_size(Vec2::new(180.0, 120.0));
        c.begin("NavRight");
        c.button("R");
        right.set(c.get_item_id());
        c.end();
    };
    run_frame(&mut t, &mut ui);
    t.nav_set_focus(left.get());
    t.add_key_event(Key::RightArrow, true);
    run_frame(&mut t, &mut ui);
    t.add_key_event(Key::RightArrow, false);
    run_frame(&mut t, &mut ui);
    assert!(right.get() != Id::NONE);
    assert!(t.nav_get_focused_id() == right.get());
    t.nav_disable();
}

/// The two-frame 4x4 uncompressed AVI the C++ test builds byte by byte.
pub(crate) fn tiny_avi() -> Vec<u8> {
    fn put32(out: &mut Vec<u8>, v: u32) { out.extend_from_slice(&v.to_le_bytes()); }
    fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        put32(&mut out, payload.len() as u32);
        out.extend_from_slice(payload);
        if payload.len() & 1 != 0 {
            out.push(0);
        }
        out
    }
    fn list(ty: &[u8; 4], children: &[u8]) -> Vec<u8> {
        let mut payload = ty.to_vec();
        payload.extend_from_slice(children);
        chunk(b"LIST", &payload)
    }
    fn set32(d: &mut [u8], o: usize, v: u32) { d[o..o + 4].copy_from_slice(&v.to_le_bytes()); }
    fn set16(d: &mut [u8], o: usize, v: u16) { d[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
    let mut avih = vec![0u8; 56];
    set32(&mut avih, 0, 40000);
    set32(&mut avih, 16, 2);
    set32(&mut avih, 32, 4);
    set32(&mut avih, 36, 4);
    let mut strh = vec![0u8; 56];
    strh[0..4].copy_from_slice(b"vids");
    strh[4..8].copy_from_slice(b"DIB ");
    set32(&mut strh, 20, 1);
    set32(&mut strh, 24, 25);
    set32(&mut strh, 32, 2);
    let mut strf = vec![0u8; 40];
    set32(&mut strf, 0, 40);
    set32(&mut strf, 4, 4);
    set32(&mut strf, 8, 4);
    set16(&mut strf, 12, 1);
    set16(&mut strf, 14, 24);
    set32(&mut strf, 20, 48);
    let frame_bytes = |r: u8, g: u8, b: u8| {
        let mut f = vec![0u8; 48];
        for y in 0..4 {
            for x in 0..4 {
                f[y * 12 + x * 3] = b;
                f[y * 12 + x * 3 + 1] = g;
                f[y * 12 + x * 3 + 2] = r;
            }
        }
        f
    };
    let mut strl_children = chunk(b"strh", &strh);
    strl_children.extend(chunk(b"strf", &strf));
    let mut hdrl_children = chunk(b"avih", &avih);
    hdrl_children.extend(list(b"strl", &strl_children));
    let mut movi_children = chunk(b"00dc", &frame_bytes(255, 0, 0));
    movi_children.extend(chunk(b"00dc", &frame_bytes(0, 255, 0)));
    let mut avi_payload = b"AVI ".to_vec();
    avi_payload.extend(list(b"hdrl", &hdrl_children));
    avi_payload.extend(list(b"movi", &movi_children));
    let mut avi = b"RIFF".to_vec();
    put32(&mut avi, avi_payload.len() as u32);
    avi.extend(avi_payload);
    avi
}

#[test]
fn keyinput_audio_video_and_depth_modules() {
    let mut t = test_ctx();

    // KeyInput: chords, context scoping, conflicts and capture.
    t.keyinput_clear();
    assert!(t.keyinput_bind_with("save", Key::S, ModFlags::CTRL, ""));
    assert!(t.keyinput_bind_chord_with("other", "Ctrl+S", ""));
    assert!(t.keyinput_conflict("save") == "other");
    let (parsed_key, parsed_mods) = keyinput_chord_from_string("Ctrl+Shift+S").expect("chord parses");
    assert!(parsed_key == Key::S);
    assert!(parsed_mods == (ModFlags::CTRL | ModFlags::SHIFT));
    assert!(keyinput_chord_to_string(parsed_key, parsed_mods) == "Ctrl+Shift+S");

    t.add_key_event(Key::LeftControl, true);
    t.add_key_event(Key::S, true);
    t.new_frame();
    assert!(t.keyinput_pressed("save"));
    t.render();
    t.add_key_event(Key::S, false);
    t.add_key_event(Key::LeftControl, false);
    frame0(&mut t);

    t.keyinput_bind_with("jump", Key::Space, ModFlags::NONE, "game");
    t.keyinput_push_context("game");
    t.add_key_event(Key::Space, true);
    t.new_frame();
    assert!(t.keyinput_pressed("jump"));
    t.render();
    t.add_key_event(Key::Space, false);
    frame0(&mut t);
    t.keyinput_pop_context();
    assert!(t.keyinput_capture_next("jump"));
    t.add_key_event(Key::G, true);
    t.new_frame();
    let _ = t.keyinput_pressed("jump");
    t.render();
    t.add_key_event(Key::G, false);
    frame0(&mut t);
    assert!(t.keyinput_binding_chord("jump") == "G");
    t.keyinput_clear();

    // Audio: WAV round-trip, stereo mixing and waveform drawing.
    let mut pcm = Vec::new();
    for i in 0..800 {
        let value = (i as f32 * 0.05).sin() * 0.25;
        pcm.push(value);
        pcm.push(value * 0.5);
    }
    let source = AudioClip { pcm: Some(std::sync::Arc::new(pcm)), sample_rate: 8000, channels: 2, frames: 800 };
    let wav = audio_encode_wav(&source);
    assert!(wav.len() > 44);
    let decoded = audio_load_wav(&wav).expect("wav decodes");
    assert!(decoded.valid());
    assert_eq!(decoded.sample_rate, 8000);
    assert_eq!(decoded.channels, 2);
    assert_eq!(decoded.frames, 800);
    near(decoded.pcm.as_ref().unwrap()[2], source.pcm.as_ref().unwrap()[2], 1e-3);

    let voice = t.audio_play_with(&decoded, 0.8, 0.0, false);
    assert!(voice != 0);
    let mut mixed = [0.0f32; 512];
    t.audio_mix(&mut mixed, 256, 2, 8000);
    let peak = mixed.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.001);
    assert!(t.audio_info().active_voices == 1);
    run_frame(&mut t, &mut |c| {
        c.set_next_window_size(Vec2::new(320.0, 220.0));
        c.begin("Audio");
        c.audio_waveform_with(&decoded, Vec2::new(280.0, 80.0));
        c.end();
    });
    assert!(t.draw_data().total_vtx_count > 0);
    t.audio_stop_all();
    t.audio_update();
    assert_eq!(t.audio_info().active_voices, 0);

    // Video: a two-frame 4x4 uncompressed AVI.
    let avi = tiny_avi();
    let mut player = VideoPlayer::default();
    assert!(player.open_avi(&avi).is_ok());
    assert!(player.is_open());
    assert_eq!(player.info().width, 4);
    assert_eq!(player.info().frame_count, 2);
    assert!(player.frame().valid());
    assert_eq!(player.frame().rgba[0], 255);
    assert_eq!(player.frame().rgba[1], 0);
    player.seek(0.04);
    assert_eq!(player.frame_index(), 1);
    assert_eq!(player.frame().rgba[1], 255);
    player.play();
    player.update(0.04);
    assert!(player.frame_index() <= 1);
    let mut invalid = VideoPlayer::default();
    assert!(invalid.open_avi(b"not an avi").is_err());

    // Fonts at multiple embedded sizes, keyframe editor and animated chart.
    let atlas = t.font_atlas_mut();
    let font_10 = atlas.add_default_font(10.0);
    let font_24 = atlas.add_default_font(24.0);
    near(atlas.get_font_size(font_10), 10.0, 0.01);
    near(atlas.get_font_size(font_24), 24.0, 0.01);
    let _ = atlas.build();
    assert!(atlas.find_glyph(font_10, 'A' as u32).is_some());
    assert!(atlas.find_glyph(font_24, 'A' as u32).is_some());

    let mut clip = AnimClip { duration: 1.0, ..Default::default() };
    anim_clip_add_key(&mut clip, "x", 0.0, 0.0, EaseType::default());
    anim_clip_add_key(&mut clip, "x", 1.0, 10.0, EaseType::default());
    let chart_values = [1.0f32, 3.0, 2.0, 6.0, 4.0, 8.0, 5.0, 9.0];
    run_frame(&mut t, &mut |c| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(620.0, 420.0));
        c.begin("Depth");
        c.anim_clip_editor_with(&mut clip, Vec2::new(560.0, 180.0));
        c.line_chart_with("line", &chart_values, Vec2::new(560.0, 150.0), true);
        c.end();
    });
    assert!(t.draw_data().total_vtx_count > 0);
}

#[test]
fn controller_edges_bindings_and_navigation() {
    let mut t = test_ctx();

    assert!(!t.gamepad_connected());
    t.gamepad_connect_with(1);
    assert!(t.gamepad_connected());
    assert_eq!(t.gamepad_index(), 1);

    // Deadzone, stick, trigger clamping.
    t.gamepad_set_deadzone(0.25);
    near(t.gamepad_deadzone(), 0.25, 1e-6);
    t.gamepad_set_stick(false, 0.1, 0.0);
    frame0(&mut t);
    near(t.gamepad_axis(GamepadAxis::LeftX), 0.0, 1e-6);
    t.gamepad_set_stick(false, 1.0, 0.0);
    frame0(&mut t);
    near(t.gamepad_axis(GamepadAxis::LeftX), 1.0, 1e-5);
    near(t.gamepad_stick().x, 1.0, 1e-5);
    t.gamepad_set_trigger(true, 1.5);
    near(t.gamepad_trigger_with(true), 1.0, 1e-6);
    near(t.gamepad_state().raw_axis(GamepadAxis::RightTrigger), 1.0, 1e-6);

    // Button edges: press, hold, release.
    t.gamepad_set_button(GamepadButton::A, true);
    frame0(&mut t);
    assert!(t.gamepad_down(GamepadButton::A));
    assert!(t.gamepad_pressed(GamepadButton::A));
    frame0(&mut t);
    assert!(t.gamepad_down(GamepadButton::A));
    assert!(!t.gamepad_pressed(GamepadButton::A));
    t.gamepad_set_button(GamepadButton::A, false);
    frame0(&mut t);
    assert!(t.gamepad_released(GamepadButton::A));
    assert!(!t.gamepad_down(GamepadButton::A));

    assert!(gamepad_button_name(GamepadButton::LeftShoulder) == "LeftShoulder");
    assert!(gamepad_button_from_string("lb") == Some(GamepadButton::LeftShoulder));
    assert!(gamepad_button_from_string("DPad Up") == Some(GamepadButton::DPadUp));
    assert!(gamepad_button_from_string("nope").is_none());

    // Rumble is a request the backend polls; it expires on the frame clock.
    assert!(t.gamepad_rumble_with(0.6, 0.2, 0.01));
    assert!(t.gamepad_state().rumble_low > 0.5);
    frame0(&mut t);
    near(t.gamepad_state().rumble_low, 0.0, 1e-6);

    // KeyInput: pad bindings share the action API and chord display.
    t.keyinput_clear();
    assert!(t.keyinput_bind_gamepad_with("jump", GamepadButton::A, ""));
    assert!(t.keyinput_binding_chord("jump") == "Pad A");
    assert!(t.keyinput_bind_chord_with("dash", "Pad B", ""));
    assert!(t.keyinput_binding_chord("dash") == "Pad B");
    t.gamepad_set_button(GamepadButton::A, true);
    frame0(&mut t);
    assert!(t.keyinput_pressed("jump"));
    assert!(t.keyinput_down("jump"));
    t.gamepad_set_button(GamepadButton::A, false);
    frame0(&mut t);
    assert!(t.keyinput_released("jump"));

    // Rebinding capture accepts the next pad press too.
    assert!(t.keyinput_capture_next("jump"));
    t.gamepad_set_button(GamepadButton::X, true);
    run_frame(&mut t, &mut |c| {
        let _ = c.keyinput_pressed("jump");
    });
    assert!(t.keyinput_binding_chord("jump") == "Pad X");
    t.gamepad_set_button(GamepadButton::X, false);
    frame0(&mut t);
    t.keyinput_clear();

    // One-liners.
    t.gamepad_set_button(GamepadButton::Y, true);
    frame0(&mut t);
    assert!(t.pad(GamepadButton::Y));
    assert!(t.on_pad(GamepadButton::Y));
    assert!(!t.on_pad(GamepadButton::A));
    let mut empty_clip = AudioClip::default();
    assert!(!t.play_audio(&empty_clip));
    assert!(!load_wav("vg_missing_audio_file.wav", &mut empty_clip));
    let mut missing_video = VideoPlayer::default();
    assert!(!open_video("vg_missing_video_file.avi", &mut missing_video));
    t.gamepad_set_button(GamepadButton::Y, false);
    frame0(&mut t);

    // Navigation: dpad moves focus, A activates, B drops focus.
    t.gamepad_reset();
    t.gamepad_connect();
    t.nav_enable();
    let (left, right) = (Cell::new(Id::NONE), Cell::new(Id::NONE));
    let right_pressed = Cell::new(false);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 100.0));
        c.begin("PadLeft");
        c.button("L");
        left.set(c.get_item_id());
        c.end();

        c.set_next_window_pos(Vec2::new(320.0, 0.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 100.0));
        c.begin("PadRight");
        if c.button("R") {
            right_pressed.set(true);
        }
        right.set(c.get_item_id());
        c.end();
    };
    run_frame(&mut t, &mut ui);
    t.nav_set_focus(left.get());
    right_pressed.set(false);
    t.gamepad_set_button(GamepadButton::DPadRight, true);
    run_frame(&mut t, &mut ui);
    assert!(t.nav_get_focused_id() == right.get());
    t.gamepad_set_button(GamepadButton::DPadRight, false);
    run_frame(&mut t, &mut ui);

    right_pressed.set(false);
    t.gamepad_set_button(GamepadButton::A, true);
    run_frame(&mut t, &mut ui);
    assert!(right_pressed.get());
    t.gamepad_set_button(GamepadButton::A, false);
    run_frame(&mut t, &mut ui);

    t.gamepad_set_button(GamepadButton::B, true);
    run_frame(&mut t, &mut ui);
    assert!(t.nav_get_focused_id() == Id::NONE);
    assert!(!t.nav_wants_capture_keyboard());
    t.gamepad_set_button(GamepadButton::B, false);
    run_frame(&mut t, &mut ui);
    t.nav_disable();
}
