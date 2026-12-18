//! Golden tests: the Rust port against the C++ VanGUI 2.0 library.
//!
//! the C++ reference program renders each scene below with the C++
//! library and its software renderer and writes `tests/golden/<scene>.png`
//! (the framebuffer) and `<scene>.vgdd` (the draw data). Each test builds the
//! same scene with the same calls in Rust and requires:
//!
//! * the draw data to be identical — every vertex position, UV and colour bit
//!   for bit, every index and every command;
//! * the software renderer's framebuffer to be identical, pixel for pixel.
//!
//! A scene added to the C++ reference needs its twin here.
//! Set `VANGUI_GOLDEN_OUT=<dir>` to write the Rust frames for inspection.

use std::path::PathBuf;
use vangui::testing::DrawDump;
use vangui::*;
use vangui::core::style_types::Dir;
use vangui::software::{compare_images, png, Image, SoftwareRenderer};

fn golden_dir() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden") }

fn read_golden_png(name: &str) -> Image {
    let path = golden_dir().join(format!("{name}.png"));
    png::read_png(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn read_golden_dump(name: &str) -> DrawDump {
    let path = golden_dir().join(format!("{name}.vgdd"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    DrawDump::parse(&bytes).unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
}

fn save_for_inspection(name: &str, img: &Image, dump: &DrawDump) {
    if let Ok(dir) = std::env::var("VANGUI_GOLDEN_OUT") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        let _ = png::write_png(dir.join(format!("{name}.png")), img);
        let _ = std::fs::write(dir.join(format!("{name}.vgdd")), dump.to_bytes());
    }
}

/// One scene: size, frame count (the last is captured), scripted input and UI.
struct Scene<'a> {
    name: &'a str,
    width: u32,
    height: u32,
    frames: i32,
    input: &'a mut dyn FnMut(&mut Context, i32),
    build: &'a mut dyn FnMut(&mut Context, i32),
}

/// Runs a scene exactly as `run_scene` in reference.cpp does and checks it.
fn run_and_compare(s: Scene<'_>) {
    let mut ctx = Context::new();
    ctx.set_fixed_delta_time(1.0 / 60.0);
    ctx.set_display_size(Vec2::new(s.width as f32, s.height as f32));
    let mut r = SoftwareRenderer::new();
    assert!(r.init());
    r.resize(s.width, s.height);
    r.upload_font_atlas(ctx.font_atlas_mut());
    for f in 0..s.frames {
        (s.input)(&mut ctx, f);
        ctx.new_frame();
        (s.build)(&mut ctx, f);
        ctx.render();
    }
    r.new_frame();
    let dd = ctx.draw_data();
    r.render_draw_data(&dd);
    let dump = DrawDump::from_draw_data(&dd);
    let img = r.to_image();
    save_for_inspection(s.name, &img, &dump);

    let golden_dump = read_golden_dump(s.name);
    if let Some(diff) = dump.first_difference(&golden_dump) {
        panic!("{}: draw data differs from C++ — {diff}", s.name);
    }
    let golden = read_golden_png(s.name);
    let d = compare_images(&img, &golden, 0);
    assert!(
        d.is_match(),
        "{}: {} pixels differ from C++ (max channel diff {}, first at {:?}: rust {:?} vs c++ {:?})",
        s.name,
        d.bad_pixels,
        d.max_diff,
        d.first_bad,
        d.first_bad.map(|(x, y)| img.at(x, y)),
        d.first_bad.map(|(x, y)| golden.at(x, y)),
    );
}

fn no_input(_: &mut Context, _: i32) {}

#[test]
fn atlas_matches_cpp() {
    let ctx = Context::new();
    let atlas = ctx.font_atlas();
    let img = Image { width: atlas.tex_width(), height: atlas.tex_height(), rgba: atlas.pixel_data().to_vec() };
    let golden = read_golden_png("atlas");
    assert_eq!((img.width, img.height), (golden.width, golden.height), "atlas size");
    let d = compare_images(&img, &golden, 0);
    assert!(d.is_match(), "atlas: {} pixels differ (first at {:?})", d.bad_pixels, d.first_bad);
}

#[test]
fn primitives_match_cpp() {
    let mut build = |ctx: &mut Context, _: i32| {
        let white = Color::rgba(255, 255, 255, 255);
        {
            let dl = ctx.background_draw_list();
            dl.add_rect_filled(Vec2::new(10.0, 10.0), Vec2::new(110.0, 60.0), Color::rgba(200, 60, 60, 255));
            dl.add_rect_filled_with(Vec2::new(120.0, 10.0), Vec2::new(220.0, 60.0), Color::rgba(60, 200, 60, 255), 8.0, DrawFlags::NONE);
            dl.add_rect_filled_with(Vec2::new(230.0, 10.0), Vec2::new(330.0, 60.0), Color::rgba(60, 60, 200, 200), 12.0,
                               DrawFlags::ROUND_CORNERS_TOP);
            dl.add_rect(Vec2::new(340.0, 10.0), Vec2::new(440.0, 60.0), white);
            dl.add_rect_with(Vec2::new(450.0, 10.0), Vec2::new(550.0, 60.0), Color::rgba(255, 200, 0, 255), 6.0, 3.0, DrawFlags::NONE);
            dl.add_line(Vec2::new(10.0, 80.0), Vec2::new(200.0, 80.0), white);
            dl.add_line(Vec2::new(10.0, 90.0), Vec2::new(200.0, 130.0), Color::rgba(0, 255, 255, 255));
            dl.add_line(Vec2::new(210.0, 80.0), Vec2::new(210.0, 140.0), Color::rgba(255, 0, 255, 255));
            dl.add_line_with(Vec2::new(230.0, 90.0), Vec2::new(400.0, 140.0), Color::rgba(255, 128, 0, 255), 4.0);
            dl.add_line_h(420.0, 600.0, 85.3, Color::rgba(180, 180, 180, 255));
            dl.add_line_v_with(610.0, 70.0, 140.0, Color::rgba(180, 180, 180, 255), 2.0);
            dl.add_circle_with(Vec2::new(50.0, 190.0), 30.0, white, 0, 2.0);
            dl.add_circle_filled(Vec2::new(130.0, 190.0), 30.0, Color::rgba(120, 200, 255, 255));
            dl.add_ngon_filled(Vec2::new(210.0, 190.0), 30.0, Color::rgba(255, 120, 200, 255), 6);
            dl.add_ngon_with(Vec2::new(290.0, 190.0), 30.0, Color::rgba(200, 255, 120, 255), 5, 1.5);
            dl.add_triangle_filled(Vec2::new(340.0, 220.0), Vec2::new(370.0, 160.0), Vec2::new(400.0, 220.0),
                                   Color::rgba(255, 255, 0, 255));
            dl.add_triangle_with(Vec2::new(410.0, 220.0), Vec2::new(440.0, 160.0), Vec2::new(470.0, 220.0), Color::rgba(0, 255, 0, 255), 2.0);
            dl.add_ellipse_filled_with(Vec2::new(540.0, 190.0), 50.0, 20.0, Color::rgba(160, 100, 255, 255), 0.5, 0);
            dl.add_bezier_cubic_with(Vec2::new(10.0, 300.0), Vec2::new(80.0, 230.0), Vec2::new(150.0, 370.0), Vec2::new(220.0, 300.0), white,
                                2.0, 0);
            dl.add_bezier_quadratic(Vec2::new(230.0, 300.0), Vec2::new(300.0, 240.0), Vec2::new(370.0, 300.0),
                                    Color::rgba(255, 100, 100, 255));
            let poly = [Vec2::new(400.0, 250.0), Vec2::new(460.0, 260.0), Vec2::new(450.0, 320.0), Vec2::new(420.0, 300.0),
                        Vec2::new(390.0, 330.0)];
            dl.add_polyline_with(&poly, Color::rgba(100, 255, 200, 255), true, 1.5);
            let arrow = [Vec2::new(480.0, 250.0), Vec2::new(560.0, 290.0), Vec2::new(480.0, 330.0), Vec2::new(500.0, 290.0)];
            dl.add_concave_poly_filled(&arrow, Color::rgba(255, 160, 60, 255));
            dl.add_rect_filled_multicolor(Vec2::new(570.0, 250.0), Vec2::new(630.0, 330.0), Color::rgba(255, 0, 0, 255),
                                          Color::rgba(0, 255, 0, 255), Color::rgba(0, 0, 255, 255), Color::rgba(255, 255, 255, 255));
        }
        ctx.background_text(Vec2::new(10.0, 345.0), Color::rgba(255, 255, 255, 255), "Hello, VanGUI 2.0! The quick brown fox jumps.", 0.0);
        ctx.background_text(Vec2::new(10.0, 365.0), Color::rgba(255, 220, 120, 255),
                            "Wrapped text flows onto the next line when it reaches the width.", 300.0);
        ctx.background_text(Vec2::new(330.0, 365.0), Color::rgba(180, 200, 255, 255), "UTF-8: caf\u{e9} na\u{ef}ve \u{a9} \u{df}", 0.0);
    };
    run_and_compare(Scene { name: "primitives", width: 640, height: 400, frames: 1, input: &mut no_input, build: &mut build });
}

#[test]
fn widgets_match_cpp() {
    let mut build = |ctx: &mut Context, _: i32| {
        ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(360.0, 420.0));
        if ctx.begin("Widgets") {
            ctx.text("Plain text in a window");
            ctx.text_colored(Color::rgba(255, 200, 80, 255), "Coloured text");
            ctx.text_disabled("Disabled text");
            let _ = ctx.button("Button");
            ctx.same_line();
            let _ = ctx.small_button("Small");
            ctx.same_line();
            let _ = ctx.button_with("Sized##b2", Vec2::new(90.0, 30.0));
            let (mut on, mut off) = (true, false);
            let _ = ctx.checkbox("Checked", &mut on);
            let _ = ctx.checkbox("Unchecked", &mut off);
            let _ = ctx.radio_button("Choice A", true);
            ctx.same_line();
            let _ = ctx.radio_button("Choice B", false);
            ctx.separator();
            ctx.bullet_text("A bullet point");
            ctx.bullet();
            ctx.text("after bullet()");
            ctx.progress_bar(0.42);
            ctx.progress_bar_with(0.8, Vec2::new(200.0, 0.0), "Loading");
            ctx.separator_text("Section");
            ctx.label_text("Label", "value");
            ctx.indent();
            ctx.text("Indented text");
            ctx.unindent();
            ctx.text_wrapped("Wrapped text in a window keeps to the content width and flows onto more lines.");
        }
        ctx.end();
        ctx.set_next_window_pos(Vec2::new(400.0, 40.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(200.0, 120.0));
        let mut open = true;
        if ctx.begin_with("Closable", Some(&mut open), WindowFlags::NONE) {
            ctx.text("Second window");
            let _ = ctx.button("OK");
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "widgets", width: 640, height: 480, frames: 2, input: &mut no_input, build: &mut build });
}

#[test]
fn interaction_matches_cpp() {
    // Click the checkbox (toggles it), then hover "Button" and hold it down.
    let mut input = |ctx: &mut Context, frame: i32| match frame {
        1 => ctx.feed_event(Event::make_mouse_move(42.0, 92.0)), // over the checkbox
        2 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true)),
        3 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false)),
        4 => ctx.feed_event(Event::make_mouse_move(54.0, 63.0)), // over the button
        5 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true)),
        _ => {}
    };
    let mut toggled = false;
    let mut clicks = 0;
    let mut build = |ctx: &mut Context, _: i32| {
        ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::FirstUseEver);
        ctx.set_next_window_size_with(Vec2::new(300.0, 200.0), Cond::FirstUseEver);
        if ctx.begin("Interaction") {
            if ctx.button("Button") {
                clicks += 1;
            }
            let _ = ctx.checkbox("Toggle me", &mut toggled);
            ctx.text(if toggled { "box: on" } else { "box: off" });
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "interaction", width: 400, height: 260, frames: 6, input: &mut input, build: &mut build });
    assert!(toggled, "the scripted click toggles the checkbox");
    assert_eq!(clicks, 0);
}

fn center(min: Vec2, max: Vec2) -> Vec2 { Vec2::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5) }

#[test]
fn controls_match_cpp() {
    use vangui::widgets::misc::PLOT_AUTO_SCALE;
    let mut build = |ctx: &mut Context, _: i32| {
        ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(420.0, 620.0));
        if ctx.begin("Controls") {
            let mut f = 0.35f32;
            let _ = ctx.slider_float("Float", &mut f, 0.0, 1.0);
            let mut i = 42;
            let _ = ctx.slider_int("Int", &mut i, 0, 100);
            let mut v3 = [0.1f32, 0.5, 0.9];
            let _ = ctx.slider_float3_with("Vec3", &mut v3, 0.0, 1.0, "%.2f", SliderFlags::NONE);
            let mut d = 12.5f32;
            let _ = ctx.drag_float_with("Drag", &mut d, 0.1, 0.0, 100.0, "%.1f", SliderFlags::NONE);
            let mut di = 7;
            let _ = ctx.drag_int_with("DragInt", &mut di, 1.0, 0, 10, "%d", SliderFlags::NONE);
            let mut ang = 1.0f32;
            let _ = ctx.slider_angle("Angle", &mut ang);
            let mut txt = String::from("Hello, input");
            let _ = ctx.input_text("Text", &mut txt);
            let mut empty = String::new();
            let _ = ctx.input_text_with_hint("Hint", "type here", &mut empty);
            let mut inf = 3.25f32;
            let _ = ctx.input_float_with("InFloat", &mut inf, 0.25, 1.0, "%.2f", InputTextFlags::NONE);
            let mut ini = 5;
            let _ = ctx.input_int("InInt", &mut ini);
            let mut cur = 1;
            let _ = ctx.combo("Combo", &mut cur, &["Alpha", "Beta", "Gamma"]);
            let _ = ctx.selectable_with("Selectable A", true, SelectableFlags::NONE, Vec2::ZERO);
            let _ = ctx.selectable("Selectable B");
            ctx.set_next_item_open(true, Cond::Always);
            if ctx.tree_node("Tree") {
                ctx.text("child");
                if ctx.tree_node_with("Leaf", TreeNodeFlags::LEAF) {
                    ctx.tree_pop();
                }
                ctx.tree_pop();
            }
            ctx.set_next_item_open(true, Cond::Always);
            if ctx.collapsing_header("Header") {
                ctx.text("inside header");
            }
            if ctx.begin_tab_bar("tabs") {
                if ctx.begin_tab_item("One") {
                    ctx.text("tab one");
                    ctx.end_tab_item();
                }
                if ctx.begin_tab_item("Two") {
                    ctx.end_tab_item();
                }
                ctx.end_tab_bar();
            }
            let _ = ctx.arrow_button("##l", Dir::Left);
            ctx.same_line();
            let _ = ctx.arrow_button("##r", Dir::Right);
            ctx.same_line();
            let mut tg = true;
            let _ = ctx.toggle("Toggle", &mut tg);
            let vals = [0.1f32, 0.6, 0.3, 0.9, 0.4, 0.7];
            ctx.plot_lines_with("Lines", &vals, 0, "", PLOT_AUTO_SCALE, PLOT_AUTO_SCALE, Vec2::ZERO);
            ctx.plot_histogram_with("Hist", &vals, 0, "", PLOT_AUTO_SCALE, PLOT_AUTO_SCALE, Vec2::ZERO);
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "controls", width: 440, height: 640, frames: 2, input: &mut no_input, build: &mut build });
}

#[test]
fn tables_match_cpp() {
    use vangui::tables::{TableColumnFlags, TableFlags};
    let mut build = |ctx: &mut Context, _: i32| {
        ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(620.0, 460.0));
        if ctx.begin("Tables") {
            if ctx.begin_table_with("t1", 3, TableFlags::BORDERS | TableFlags::ROW_BG | TableFlags::RESIZABLE | TableFlags::SORTABLE, Vec2::ZERO, 0.0) {
                ctx.table_setup_column_with("Name", TableColumnFlags::WIDTH_STRETCH, 0.0, Id::NONE);
                ctx.table_setup_column_with("Size", TableColumnFlags::WIDTH_FIXED, 80.0, Id::NONE);
                ctx.table_setup_column("Kind");
                ctx.table_headers_row();
                let names = ["alpha.txt", "beta.png", "gamma.rs", "delta.cpp"];
                for (r, name) in names.iter().enumerate() {
                    ctx.table_next_row();
                    let _ = ctx.table_next_column();
                    ctx.text(name);
                    let _ = ctx.table_next_column();
                    ctx.text(format!("{} KB", (r + 1) * 12));
                    let _ = ctx.table_next_column();
                    let _ = ctx.selectable_with(if r % 2 == 1 { "file" } else { "doc" }, r == 2, SelectableFlags::SPAN_ALL_COLUMNS, Vec2::ZERO);
                }
                ctx.end_table();
            }
            if ctx.begin_table_with("t2", 2, TableFlags::BORDERS_OUTER | TableFlags::SCROLL_Y | TableFlags::SIZING_FIXED_FIT, Vec2::new(0.0, 120.0), 0.0) {
                ctx.table_setup_scroll_freeze(0, 1);
                ctx.table_setup_column("Key");
                ctx.table_setup_column("Value");
                ctx.table_headers_row();
                for r in 0..10 {
                    ctx.table_next_row();
                    let _ = ctx.table_next_column();
                    ctx.text(format!("key {r}"));
                    let _ = ctx.table_next_column();
                    ctx.text(format!("value {}", r * r));
                }
                ctx.end_table();
            }
            ctx.columns_with(2, Some("cols"), true);
            ctx.text("Column A");
            ctx.next_column();
            ctx.text("Column B");
            ctx.columns();
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "tables", width: 640, height: 480, frames: 2, input: &mut no_input, build: &mut build });
}

#[test]
fn menus_match_cpp() {
    use std::cell::Cell;
    let file_pos = Cell::new(Vec2::ZERO);
    let recent_pos = Cell::new(Vec2::ZERO);
    let mut input = |ctx: &mut Context, frame: i32| match frame {
        1 => ctx.feed_event(Event::make_mouse_move(file_pos.get().x, file_pos.get().y)),
        2 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true)),
        3 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false)),
        4 => ctx.feed_event(Event::make_mouse_move(recent_pos.get().x, recent_pos.get().y)),
        _ => {}
    };
    let mut build = |ctx: &mut Context, frame: i32| {
        ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(300.0, 200.0));
        if ctx.begin_with("Menus", None, WindowFlags::MENU_BAR) {
            if ctx.begin_menu_bar() {
                let file_open = ctx.begin_menu("File");
                if frame == 0 {
                    file_pos.set(center(ctx.get_item_rect_min(), ctx.get_item_rect_max()));
                }
                if file_open {
                    let _ = ctx.menu_item_with("New", "Ctrl+N", false, true);
                    let _ = ctx.menu_item_with("Open", "Ctrl+O", false, true);
                    let mut chk = true;
                    let _ = ctx.menu_item_toggle("Autosave", "", &mut chk, true);
                    let recent_open = ctx.begin_menu("Recent");
                    if !recent_open {
                        recent_pos.set(center(ctx.get_item_rect_min(), ctx.get_item_rect_max()));
                    }
                    if recent_open {
                        let _ = ctx.menu_item("a.txt");
                        let _ = ctx.menu_item("b.txt");
                        ctx.end_menu();
                    }
                    ctx.separator();
                    let _ = ctx.menu_item_with("Quit", "", false, false);
                    ctx.end_menu();
                }
                if ctx.begin_menu("Edit") {
                    let _ = ctx.menu_item("Undo");
                    ctx.end_menu();
                }
                ctx.end_menu_bar();
            }
            ctx.text("Body text");
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "menus", width: 420, height: 300, frames: 6, input: &mut input, build: &mut build });
}

#[test]
fn editing_matches_cpp() {
    use std::cell::{Cell, RefCell};
    let edit_pos = Cell::new(Vec2::ZERO);
    let edit_text = RefCell::new(String::from("edit"));
    let mut input = |ctx: &mut Context, frame: i32| match frame {
        1 => ctx.feed_event(Event::make_mouse_move(edit_pos.get().x, edit_pos.get().y)),
        2 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true)),
        3 => {
            ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
            ctx.feed_event(Event::make_char('X' as u32));
            ctx.feed_event(Event::make_char('y' as u32));
        }
        4 => {
            ctx.feed_event(Event::make_key(Key::LeftShift, true, ModFlags::SHIFT));
            ctx.feed_event(Event::make_key(Key::LeftArrow, true, ModFlags::SHIFT));
        }
        _ => {}
    };
    let mut build = |ctx: &mut Context, frame: i32| {
        ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(360.0, 160.0));
        if ctx.begin("Editing") {
            let mut t = edit_text.borrow_mut();
            let _ = ctx.input_text("Field", &mut t);
            if frame == 0 {
                edit_pos.set(center(ctx.get_item_rect_min(), ctx.get_item_rect_max()));
            }
            ctx.text(t.as_str());
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "editing", width: 380, height: 180, frames: 6, input: &mut input, build: &mut build });
    assert_eq!(*edit_text.borrow(), "editXy");
}

#[test]
fn themes_match_cpp() {
    use std::cell::{Cell, RefCell};
    use vangui::core::number_format::{sprintf, Arg};
    use vangui::style::engine::{theme_builtin_tokens, ThemeToken};
    const SHEET: &str = ":root { --accent: #5E81AC; primary: var(--accent); rounding: 6px; }\n\
                         Window { background: #2E3440; padding: 10px 8px; border-radius: 5px; }\n\
                         Button:hover, Header:hover { background: lighten($accent, 10%); }\n\
                         .danger Button { background: #BF616A; color: #FFF; rounding: 2px; }\n\
                         Frame { background: mix(#3B4252, #434C5E, 25%); }\n\
                         Slider { color: rgba(136, 192, 208, 0.9); }\n";
    let origin = Cell::new(Vec2::ZERO);
    let check = Cell::new(true);
    let level = Cell::new(0.35f32);
    let tint = RefCell::new([0.9f32, 0.4, 0.2, 0.6]);
    let tint2 = RefCell::new([0.25f32, 0.5, 0.75, 1.0]);
    let rgb = RefCell::new([0.2f32, 0.7, 0.3]);
    let reference = [0.1f32, 0.2, 0.9, 1.0];
    let mut input = |ctx: &mut Context, frame: i32| {
        let p = origin.get();
        match frame {
            3 => ctx.feed_event(Event::make_mouse_move(p.x + 100.0, p.y + 40.0)),
            4 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true)),
            5 => ctx.feed_event(Event::make_mouse_move(p.x + 60.0, p.y + 90.0)),
            6 => ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false)),
            _ => {}
        }
    };
    let mut build = |ctx: &mut Context, frame: i32| {
        if frame == 0 {
            let t = theme_builtin_tokens("nord").expect("builtin");
            ctx.theme_apply_tokens(&t);
            ctx.load_style_sheet_from_memory(SHEET).expect("sheet parses");
        }
        if frame == 2 {
            assert!(ctx.theme_transition_to_with("dracula", 150.0));
        }
        ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 300.0));
        if ctx.begin("Themes") {
            let name = format!("Theme: {}", ctx.theme_current());
            ctx.text(&name);
            let _ = ctx.button("Normal");
            ctx.push_theme_token(ThemeToken::Primary, Color::rgba(220, 60, 60, 255));
            let mut c = check.get();
            let _ = ctx.checkbox("Token", &mut c);
            check.set(c);
            let mut l = level.get();
            let _ = ctx.slider_float("Level", &mut l, 0.0, 1.0);
            level.set(l);
            ctx.pop_theme_token();
            ctx.push_style_sheet_scope(".danger");
            let _ = ctx.button("Delete");
            ctx.pop_style_sheet_scope();
            ctx.push_style_sheet_scope("Button");
            let _ = ctx.button("Scoped");
            ctx.pop_style_sheet_scope();
            let _ = ctx.collapsing_header("Header");
        }
        ctx.end();
        ctx.set_next_window_pos(Vec2::new(420.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(410.0, 580.0));
        if ctx.begin("Pickers") {
            let mut t = tint.borrow_mut();
            let mut t2 = tint2.borrow_mut();
            let _ = ctx.color_edit4("Tint", &mut t);
            let _ = ctx.color_edit3_with("Hex", &mut rgb.borrow_mut(), ColorEditFlags::DISPLAY_HEX);
            let _ = ctx.color_edit4_with("HSV", &mut t2, ColorEditFlags::DISPLAY_HSV | ColorEditFlags::FLOAT);
            let _ = ctx.color_button_with("Swatch", &t, ColorEditFlags::ALPHA_PREVIEW_HALF, Vec2::new(40.0, 20.0));
            ctx.same_line();
            let _ = ctx.color_button("Opaque", &t, ColorEditFlags::NO_ALPHA);
            ctx.set_next_item_width(180.0);
            if frame == 0 {
                origin.set(ctx.get_cursor_screen_pos());
            }
            let _ = ctx.color_picker4_with("Bar", &mut t, ColorEditFlags::NONE, Some(&reference));
            ctx.set_next_item_width(160.0);
            let _ = ctx.color_picker4_with("Wheel", &mut t2, ColorEditFlags::PICKER_HUE_WHEEL | ColorEditFlags::NO_INPUTS, None);
            let s = sprintf("%.3f %.3f %.3f %.3f", &[Arg::F(t[0] as f64), Arg::F(t[1] as f64), Arg::F(t[2] as f64), Arg::F(t[3] as f64)]);
            ctx.text(&s);
        }
        ctx.end();
    };
    run_and_compare(Scene { name: "themes", width: 840, height: 600, frames: 8, input: &mut input, build: &mut build });
    assert_ne!(*tint.borrow(), [0.9f32, 0.4, 0.2, 0.6], "the drag in the SV square edits the colour");
}
