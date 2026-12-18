//! Headless interactive demo ("VanGUI Studio") — port of `examples/headless_demo.vg`.
//!
//! A small but real application (dock space, menu bar, sortable table, forms,
//! modal, toasts) driven by *scripted* mouse and keyboard input, rendered with
//! the CPU software renderer. Every interaction is checked against application
//! state, and PNG screenshots are written along the way.
//!
//! ```text
//! cargo run -p vangui --example headless_demo -- [output_dir]    exit code 0 = every check passed
//! ```
//!
//! This doubles as an end-to-end test (`tests/headless_demo.rs` runs [`run`],
//! as the C++ build registers it with CTest) and as a reference for driving
//! VanGUI without a window system.
//!
//! C++ → Rust: the C++ globals (`g_probe`) live in the harness; `build_ui`
//! takes the context and the probes explicitly.

#![allow(dead_code)] // `main` is unused when tests/headless_demo.rs includes this file

use std::collections::HashMap;

use vangui::tables::{SortDirection, TableColumnFlags, TableFlags};
use vangui::{Context, Cond, DockDir, Id, InputTextFlags, Key, MouseButton, Rect, SelectableFlags, SliderFlags, StyleColor, Vec2, WindowFlags};
use vangui::software::SoftwareRenderer;

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Item {
    name: String,
    qty: i32,
    price: f32,
}

struct App {
    items: Vec<Item>,
    add_clicks: i32,
    auto_save: bool,
    volume: f32,
    project: String,
    committed_name: String,
    quality: i32,
    show_demo: bool,
    deleted: bool,
    last_sort_dir: SortDirection,
    last_sort_col: i32,
    log: Vec<String>,
    layout_built: bool,
    center_node: Id,
}

impl Default for App {
    fn default() -> Self {
        let item = |name: &str, qty, price| Item { name: name.into(), qty, price };
        App {
            items: vec![
                item("Copper wire", 40, 3.25),
                item("Resistor 10k", 500, 0.02),
                item("Arduino Nano", 6, 21.90),
                item("OLED 0.96\"", 12, 7.40),
                item("Servo SG90", 18, 2.95),
                item("LiPo 1S", 9, 11.50),
            ],
            add_clicks: 0,
            auto_save: false,
            volume: 0.25,
            project: "untitled".into(),
            committed_name: String::new(),
            quality: 0,
            show_demo: false,
            deleted: false,
            last_sort_dir: SortDirection::None,
            last_sort_col: -1,
            log: Vec::new(),
            layout_built: false,
            center_node: Id::NONE,
        }
    }
}

/// Rectangles of interesting widgets, captured while the UI is built so the
/// script can aim the mouse at them.
type Probes = HashMap<String, Rect>;

fn probe(c: &Context, p: &mut Probes, name: &str) { p.insert(name.into(), Rect { min: c.get_item_rect_min(), max: c.get_item_rect_max() }); }

fn probe_window(c: &Context, p: &mut Probes, name: &str) {
    let pos = c.get_window_pos();
    p.insert(name.into(), Rect { min: pos, max: pos + c.get_window_size() });
}

fn build_ui(c: &mut Context, app: &mut App, p: &mut Probes) {
    // -- Main menu bar ------------------------------------------------------
    if c.begin_main_menu_bar() {
        if c.begin_menu("File") {
            if c.menu_item_with("New project", "Ctrl+N", false, true) {
                app.project = "untitled".into();
                app.log.push("new project".into());
            }
            probe(c, p, "menu_new");
            if c.menu_item_toggle("Show VanGUI demo", "", &mut app.show_demo, true) {
                app.log.push("toggled demo".into());
            }
            probe(c, p, "menu_demo");
            c.end_menu();
        }
        probe(c, p, "menu_file");
        if c.begin_menu("Theme") {
            if c.menu_item("Dark") {
                c.style_colors_dark();
            }
            if c.menu_item("Light") {
                c.style_colors_light();
            }
            probe(c, p, "menu_light");
            c.end_menu();
        }
        probe(c, p, "menu_theme");
        c.end_main_menu_bar();
    }

    // -- Dock space with a code-built default layout -------------------------
    let root = c.dock_space_over_viewport();
    if !app.layout_built {
        app.layout_built = true;
        let (left, rest) = c.dock_builder_split(root, DockDir::Left, 0.30).unwrap_or_default();
        let (bottom, center) = c.dock_builder_split(rest, DockDir::Down, 0.30).unwrap_or_default();
        let _ = c.dock_window(Context::get_window_id("Controls"), left);
        let _ = c.dock_window(Context::get_window_id("Inventory"), center);
        let _ = c.dock_window(Context::get_window_id("Log"), bottom);
        app.center_node = center;
    }

    // -- Controls ---------------------------------------------------------
    if c.begin("Controls") {
        c.separator_text("Project");
        if c.input_text_with("Name", &mut app.project, InputTextFlags::ENTER_RETURNS_TRUE) {
            app.committed_name = app.project.clone();
            app.log.push(format!("renamed to {}", app.project));
            c.toast_success("Project renamed");
        }
        probe(c, p, "name_input");
        let _ = c.checkbox("Auto-save", &mut app.auto_save);
        probe(c, p, "autosave");
        let _ = c.slider_float_with("Volume", &mut app.volume, 0.0, 1.0, "%.2f", SliderFlags::NONE);
        probe(c, p, "volume");
        const QUALITIES: [&str; 4] = ["Draft", "Normal", "High", "Ultra"];
        if c.begin_combo("Quality", QUALITIES[app.quality as usize]) {
            for (i, q) in QUALITIES.iter().enumerate() {
                if c.selectable_with(q, i as i32 == app.quality, SelectableFlags::NONE, Vec2::ZERO) {
                    app.quality = i as i32;
                }
                probe(c, p, &format!("quality_{i}"));
            }
            c.end_combo();
            p.insert("quality_open".into(), Rect::default());
        } else {
            p.remove("quality_open");
        }
        probe(c, p, "quality");
        c.separator_text("Inventory");
        if c.button("Add item") {
            app.add_clicks += 1;
            let n = app.add_clicks;
            app.items.push(Item { name: format!("New part #{n}"), qty: n, price: 1.0 + n as f32 });
            app.log.push("added item".into());
        }
        probe(c, p, "add_button");
        c.same_line();
        if c.button("Delete all...") {
            c.open_popup("Confirm delete");
        }
        probe(c, p, "delete_button");
        if c.begin_popup_modal_with("Confirm delete", None, WindowFlags::ALWAYS_AUTO_RESIZE) {
            c.text(format!("Delete all {} items? This cannot be undone.", app.items.len()));
            if c.button_with("Delete", Vec2::new(120.0, 0.0)) {
                app.items.clear();
                app.deleted = true;
                c.close_current_popup();
                c.toast_warning("Inventory cleared");
            }
            probe(c, p, "modal_ok");
            c.same_line();
            if c.button_with("Cancel", Vec2::new(120.0, 0.0)) {
                c.close_current_popup();
            }
            c.end_popup();
        }
        c.progress_bar_with(app.volume, Vec2::new(-1.0, 0.0), "volume");
    }
    c.end();

    // -- Inventory (sortable table) --------------------------------------
    if c.begin("Inventory") {
        let tf = TableFlags::SORTABLE | TableFlags::ROW_BG | TableFlags::BORDERS | TableFlags::RESIZABLE;
        if c.begin_table_with("items", 3, tf, Vec2::ZERO, 0.0) {
            c.table_setup_column_with("Part", TableColumnFlags::WIDTH_STRETCH | TableColumnFlags::DEFAULT_SORT, 0.0, Id::NONE);
            c.table_setup_column_with("Qty", TableColumnFlags::WIDTH_FIXED, 60.0, Id::NONE);
            c.table_setup_column_with("Price", TableColumnFlags::WIDTH_FIXED, 80.0, Id::NONE);
            c.table_next_row();
            for col in 0..3 {
                let _ = c.table_set_column_index(col);
                let name = c.table_get_column_name_with(col).to_owned();
                c.table_header(&name);
                probe(c, p, &format!("header_{col}"));
            }
            if let Some(s) = c.table_get_sort_specs().filter(|s| s.dirty && s.specs_count() > 0) {
                let spec = s.specs[0];
                let asc = spec.direction != SortDirection::Descending;
                app.items.sort_by(|a, b| {
                    let o = match spec.column_index {
                        1 => a.qty.cmp(&b.qty),
                        2 => a.price.total_cmp(&b.price),
                        _ => a.name.cmp(&b.name),
                    };
                    if asc { o } else { o.reverse() }
                }); // stable, as std::ranges::stable_sort
                app.last_sort_col = spec.column_index;
                app.last_sort_dir = spec.direction;
                s.dirty = false;
            }
            for it in &app.items {
                c.table_next_row();
                let _ = c.table_next_column();
                c.text_unformatted(&it.name);
                let _ = c.table_next_column();
                c.text(format!("{}", it.qty));
                let _ = c.table_next_column();
                c.text(format!("${:.2}", f64::from(it.price)));
            }
            c.end_table();
        }
    }
    c.end();

    // -- Log -------------------------------------------------------------
    if c.begin("Log") {
        for line in &app.log {
            c.bullet_text(line);
        }
        if !app.log.is_empty() {
            c.set_scroll_here_y_with(1.0);
        }
    }
    c.end();

    // -- A floating window that the script docks and undocks ------------
    c.set_next_window_pos(Vec2::new(820.0, 120.0), Cond::FirstUseEver);
    c.set_next_window_size_with(Vec2::new(300.0, 200.0), Cond::FirstUseEver);
    if c.begin("Inspector") {
        probe_window(c, p, "inspector");
        c.text(format!("Selected: {}", app.project));
        const SAMPLES: [f32; 8] = [0.1, 0.5, 0.3, 0.9, 0.6, 0.8, 0.4, 0.7];
        c.plot_lines_with("##spark", &SAMPLES, 0, "", 0.0, 1.0, Vec2::new(-1.0, 60.0));
        c.spinner_ring("##busy");
        c.same_line();
        c.text_disabled("working...");
    }
    c.end();

    if app.show_demo {
        c.show_demo_window_with(Some(&mut app.show_demo));
    }
    c.render_toasts();
}

// ---------------------------------------------------------------------------
// Harness: runs frames, scripts input, checks results.
// ---------------------------------------------------------------------------

struct Harness {
    ctx: Context,
    app: App,
    probes: Probes,
    renderer: SoftwareRenderer,
    out_dir: std::path::PathBuf,
    checks: i32,
    failures: i32,
    shots: i32,
}

impl Harness {
    fn frame_n(&mut self, n: i32) {
        for _ in 0..n {
            self.ctx.new_frame();
            build_ui(&mut self.ctx, &mut self.app, &mut self.probes);
            self.ctx.render();
        }
    }
    fn frame(&mut self) { self.frame_n(1); }
    fn move_to(&mut self, p: Vec2) {
        self.ctx.add_mouse_pos_event(p.x, p.y);
        self.frame();
    }
    fn down(&mut self) {
        self.ctx.add_mouse_button_event(MouseButton::Left, true);
        self.frame();
    }
    fn up(&mut self) {
        self.ctx.add_mouse_button_event(MouseButton::Left, false);
        self.frame();
    }
    fn click_at(&mut self, p: Vec2) {
        self.move_to(p);
        self.down();
        self.up();
    }
    fn click(&mut self, probe_name: &str) {
        let c = self.rect(probe_name).center();
        self.click_at(c);
    }
    fn drag(&mut self, from: Vec2, to: Vec2, steps: i32) {
        self.move_to(from);
        self.down();
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            self.move_to(from + (to - from) * t);
        }
        self.up();
    }
    fn key(&mut self, k: Key) {
        self.ctx.add_key_event(k, true);
        self.frame();
        self.ctx.add_key_event(k, false);
        self.frame();
    }
    fn type_text(&mut self, s: &str) {
        self.ctx.add_input_characters_utf8(s);
        self.frame_n(2);
    }
    fn rect(&self, name: &str) -> Rect {
        self.probes.get(name).copied().unwrap_or_else(|| {
            println!("  !! no probe '{name}'");
            Rect::default()
        })
    }
    fn check(&mut self, ok: bool, what: &str) {
        self.checks += 1;
        if !ok {
            self.failures += 1;
        }
        println!("  [{}] {what}", if ok { "PASS" } else { "FAIL" });
    }
    fn screenshot(&mut self, name: &str) {
        self.renderer.new_frame();
        self.renderer.render_draw_data(&self.ctx.draw_data());
        let path = self.out_dir.join(name);
        let ok = self.renderer.write_png(&path).is_ok();
        if ok {
            self.shots += 1;
        } else {
            self.failures += 1; // a missing picture is a failed run, not a footnote
        }
        println!("  [shot] {} ({} triangles){}", path.display(), self.renderer.triangles_drawn(), if ok { "" } else { "  <write failed>" });
    }
}

/// Runs the whole script; true when every check passed and every screenshot was written.
pub fn run(out_dir: &std::path::Path) -> bool {
    let _ = std::fs::create_dir_all(out_dir); // the output folder may not exist yet
    let mut h = Harness {
        ctx: Context::new(),
        app: App::default(),
        probes: Probes::new(),
        renderer: SoftwareRenderer::new(),
        out_dir: out_dir.to_path_buf(),
        checks: 0,
        failures: 0,
        shots: 0,
    };
    h.ctx.set_display_size(Vec2::new(1280.0, 760.0));
    h.ctx.set_fixed_delta_time(1.0 / 60.0);
    let _ = h.renderer.init();
    h.renderer.resize(1280, 760);
    let _ = h.ctx.font_atlas_mut().build();
    h.renderer.upload_font_atlas(h.ctx.font_atlas_mut());

    println!("VanGUI {} headless demo", Context::version());
    h.move_to(Vec2::new(640.0, 400.0));
    h.frame_n(3);
    h.screenshot("scene_01_studio.png");

    println!("Widgets");
    h.click("add_button");
    h.click("add_button");
    let ok = h.app.add_clicks == 2 && h.app.items.len() == 8;
    h.check(ok, "button: two clicks add two inventory rows");

    h.click("autosave");
    let ok = h.app.auto_save;
    h.check(ok, "checkbox: click toggles Auto-save on");

    {
        let r = h.rect("volume");
        h.drag(Vec2::new(r.min.x + 20.0, r.center().y), Vec2::new(r.max.x + 200.0, r.center().y), 6);
        let ok = h.app.volume == 1.0;
        h.check(ok, "slider: dragging past the end clamps to max (1.0)");
    }

    h.click("name_input");
    for _ in 0..12 {
        h.key(Key::Backspace);
    }
    h.type_text("Rover v2");
    h.key(Key::Enter);
    let ok = h.app.committed_name == "Rover v2";
    h.check(ok, "input_text: typed text is committed with Enter");

    h.click("quality");
    h.frame();
    h.screenshot("scene_02_combo_open.png");
    h.click("quality_2");
    h.frame();
    let ok = h.app.quality == 2 && !h.probes.contains_key("quality_open");
    h.check(ok, "combo: picking 'High' selects it and closes the list");

    println!("Table");
    h.click("header_2");
    h.frame();
    let asc = h.app.items.windows(2).all(|w| w[0].price <= w[1].price);
    let ok = h.app.last_sort_col == 2 && asc;
    h.check(ok, "table: clicking 'Price' sorts ascending");
    h.click("header_2");
    h.frame();
    let desc = h.app.items.windows(2).all(|w| w[0].price >= w[1].price);
    let ok = h.app.last_sort_dir == SortDirection::Descending && desc;
    h.check(ok, "table: clicking again sorts descending");
    h.screenshot("scene_03_sorted.png");

    println!("Windows & docking");
    {
        let before = h.rect("inspector");
        let grab = Vec2::new(before.min.x + 60.0, before.min.y + 10.0);
        h.drag(grab, grab + Vec2::new(-200.0, 60.0), 6);
        let after = h.rect("inspector");
        let ok = (after.min.x - (before.min.x - 200.0)).abs() < 1.0 && (after.min.y - (before.min.y + 60.0)).abs() < 1.0;
        h.check(ok, "window: dragging the title bar moves it by the same delta");
        let ok = !h.ctx.is_window_docked(Context::get_window_id("Inspector"));
        h.check(ok, "docking: window dropped away from targets stays floating");
    }
    {
        // Drag the Inspector title bar onto the compass "right" target of the
        // Inventory node: it splits that node and docks there.
        let ins = h.rect("inspector");
        let grab = Vec2::new(ins.min.x + 60.0, ins.min.y + 10.0);
        h.move_to(grab);
        h.down();
        h.move_to(grab + Vec2::new(10.0, 10.0));
        let target = h.ctx.get_dock_node_rect(h.app.center_node).center() + Vec2::new(34.0, 0.0);
        for i in 1..=6 {
            h.move_to(grab + (target - grab) * (i as f32 / 6.0));
        }
        h.screenshot("scene_04_dock_targets.png");
        h.up();
        h.frame_n(2);
        let ok = h.ctx.is_window_docked(Context::get_window_id("Inspector"));
        h.check(ok, "docking: releasing over a drop target docks the window");
        h.screenshot("scene_05_docked.png");
    }

    println!("Menus, modal, themes");
    h.click("menu_file");
    h.frame();
    h.click("menu_demo");
    h.frame_n(2);
    let ok = h.app.show_demo;
    h.check(ok, "menu: File > Show VanGUI demo opens the demo window");
    h.screenshot("scene_06_demo_window.png");

    h.click("delete_button");
    h.frame_n(2);
    h.screenshot("scene_07_modal.png");
    h.click("modal_ok");
    h.frame();
    let ok = h.app.deleted && h.app.items.is_empty();
    h.check(ok, "modal: confirming 'Delete' clears the inventory");

    h.click("menu_theme");
    h.frame();
    h.click("menu_light");
    h.frame_n(3);
    let ok = h.ctx.style().colors[StyleColor::WindowBg].r() > 200;
    h.check(ok, "theme: Theme > Light switches to the light palette");
    h.screenshot("scene_08_light_theme.png");

    println!("\n{}/{} checks passed, {} screenshots written to {}", h.checks - h.failures, h.checks, h.shots, h.out_dir.display());
    h.failures == 0
}

fn main() -> std::process::ExitCode {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    std::process::ExitCode::from(if run(std::path::Path::new(&out)) { 0 } else { 1 })
}
