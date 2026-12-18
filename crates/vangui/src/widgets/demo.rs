//! Demo window: a showcase of and reference for every widget (port of
//! `src/widgets/vg_demo.vg`). The demo's state (a `thread_local` in C++) is
//! kept per context.

use std::cmp::Ordering;

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, ColorEditFlags, InputTextFlags, SelectableFlags, SliderFlags, TabItemFlags, TreeNodeFlags, WindowFlags};
use crate::core::helpers::{ListClipper, TextFilter};
use crate::core::input_types::MouseButton;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::Dir;
use crate::core::types::{Color, Id, Vec2};
use crate::effects::COLOR_AUTO;
use crate::tables::{SortDirection, TableColumnFlags, TableFlags};

#[derive(Clone, Copy)]
struct Row {
    id: i32,
    name: &'static str,
    size: f32,
    kind: i32,
}

struct DemoState {
    clicks: i32,
    check: bool,
    check2: bool,
    toggle_on: bool,
    radio: i32,
    f: f32,
    angle: f32,
    vec3: [f32; 3],
    vs: f32,
    knob_v: f32,
    i: i32,
    drag_f: f32,
    range_lo: f32,
    range_hi: f32,
    drag_i: i32,
    dbl: f64,
    name: String,
    hint_buf: String,
    password: String,
    notes: String,
    col3: [f32; 3],
    col4: [f32; 4],
    combo_idx: i32,
    list_idx: i32,
    sel: [bool; 5],
    progress: f32,
    plot: [f32; 64],
    page: i32,
    tab_open: [bool; 3],
    dnd_slots: [i32; 5],
    filter: TextFilter,
    rows: Vec<Row>,
    show_grid: bool,
}

impl Default for DemoState {
    #[allow(clippy::approx_constant)] // demo values from the C++ (3.14159, not PI)
    fn default() -> Self {
        const NAMES: [&str; 16] = [
            "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet", "kilo", "lima", "mike", "november", "oscar",
            "papa",
        ];
        let rows = (0..200).map(|k| Row { id: k, name: NAMES[(k % 16) as usize], size: ((k * 7919) % 1000) as f32 * 0.37, kind: k % 3 }).collect();
        let mut plot = [0.0f32; 64];
        for (k, p) in plot.iter_mut().enumerate() {
            *p = (k as f32 * 0.2).sin() * 0.5 + (k as f32 * 0.05).sin() * 0.5;
        }
        DemoState {
            clicks: 0,
            check: true,
            check2: false,
            toggle_on: true,
            radio: 1,
            f: 0.42,
            angle: 0.6,
            vec3: [0.1, 0.5, 0.9],
            vs: 0.3,
            knob_v: 0.65,
            i: 42,
            drag_f: 1.25,
            range_lo: 20.0,
            range_hi: 80.0,
            drag_i: 7,
            dbl: 3.14159,
            name: "VanGUI-RS".into(),
            hint_buf: String::new(),
            password: "secret".into(),
            notes: "Multi-line text.\nUTF-8 aware: caf\u{e9}, na\u{ef}ve.\nSelect with mouse or Shift+arrows.".into(),
            col3: [0.30, 0.55, 0.95],
            col4: [0.95, 0.45, 0.30, 0.80],
            combo_idx: 2,
            list_idx: 1,
            sel: [false, true, false, false, false],
            progress: 0.0,
            plot,
            page: 2,
            tab_open: [true, true, true],
            dnd_slots: [1, 2, 3, 4, 5],
            filter: TextFilter::new(""),
            rows,
            show_grid: true,
        }
    }
}

const ITEMS: [&str; 7] = ["Apple", "Banana", "Cherry", "Dragonfruit", "Elderberry", "Fig", "Grape"];

impl Context {
    fn demo_widgets(&mut self, d: &mut DemoState) {
        self.separator_text("Buttons");
        if self.button("Click me") { d.clicks += 1; }
        self.same_line();
        self.text(sprintf("clicked %d time%s", &[Arg::I(d.clicks as i64), Arg::S(if d.clicks == 1 { "" } else { "s" })]));
        if self.small_button("small") { d.clicks += 1; }
        self.same_line();
        if self.arrow_button("##left", Dir::Left) { d.clicks -= 1; }
        self.same_line_with(0.0, 2.0);
        if self.arrow_button("##right", Dir::Right) { d.clicks += 1; }
        self.same_line();
        self.push_button_repeat(true);
        if self.button("Hold to repeat") { d.clicks += 1; }
        self.pop_button_repeat();

        self.separator_text("Toggles");
        let _ = self.checkbox("Checkbox", &mut d.check);
        self.same_line();
        let _ = self.checkbox("Another", &mut d.check2);
        self.same_line();
        let _ = self.toggle("Toggle", &mut d.toggle_on);
        let _ = self.radio_button_value("Small", &mut d.radio, 0);
        self.same_line();
        let _ = self.radio_button_value("Medium", &mut d.radio, 1);
        self.same_line();
        let _ = self.radio_button_value("Large", &mut d.radio, 2);

        self.separator_text("Sliders & drags");
        let _ = self.slider_float("slider float", &mut d.f, 0.0, 1.0);
        let _ = self.slider_int("slider int", &mut d.i, 0, 100);
        let _ = self.slider_angle("slider angle", &mut d.angle);
        let _ = self.slider_float3_with("slider float3", &mut d.vec3, 0.0, 1.0, "%.2f", SliderFlags::NONE);
        let _ = self.drag_float_with("drag float", &mut d.drag_f, 0.01, 0.0, 10.0, "%.2f", SliderFlags::NONE);
        let _ = self.drag_int_with("drag int", &mut d.drag_i, 0.2, 0, 100, "%d", SliderFlags::NONE);
        let _ = self.drag_float_range2_with("range", &mut d.range_lo, &mut d.range_hi, 0.5, 0.0, 100.0, "%.3f", "", SliderFlags::NONE);
        let _ = self.knob_with("knob", &mut d.knob_v, 0.0, 1.0, 22.0);
        self.same_line();
        let _ = self.vslider_float_with("##vs", Vec2::new(22.0, 70.0), &mut d.vs, 0.0, 1.0, "%.2f", SliderFlags::NONE);

        self.separator_text("Text input");
        let _ = self.input_text("name", &mut d.name);
        let _ = self.input_text_with_hint("search", "type to search...", &mut d.hint_buf);
        let _ = self.input_text_with("password", &mut d.password, InputTextFlags::PASSWORD);
        let _ = self.input_float_with("input float", &mut d.f, 0.01, 0.1, "%.3f", InputTextFlags::NONE);
        let _ = self.input_int("input int", &mut d.i);
        let _ = self.input_double_with("input double", &mut d.dbl, 0.0, 0.0, "%.5f", InputTextFlags::NONE);
        let h = self.get_text_line_height() * 4.0 + 8.0;
        let _ = self.input_text_multiline_with("notes", &mut d.notes, Vec2::new(0.0, h), InputTextFlags::NONE);

        self.separator_text("Combos & lists");
        let _ = self.combo("combo", &mut d.combo_idx, &ITEMS);
        let _ = self.list_box_with("list box", &mut d.list_idx, &ITEMS, 4);
        for k in 0..5 {
            let lbl = format!("Selectable {k}");
            let _ = self.selectable_toggle(&lbl, &mut d.sel[k], SelectableFlags::NONE, Vec2::ZERO);
        }

        self.separator_text("Color");
        let _ = self.color_edit3("color 3", &mut d.col3);
        let _ = self.color_edit4_with("color 4", &mut d.col4, ColorEditFlags::DISPLAY_HEX);
        self.set_next_item_width(160.0);
        let _ = self.color_picker4("picker", &mut d.col4);

        self.separator_text("Feedback");
        d.progress += self.delta_time * 0.2;
        if d.progress > 1.0 { d.progress = 0.0; }
        self.progress_bar(d.progress);
        self.spinner_with("##spin", 9.0, 2.5, COLOR_AUTO, 1.0);
        self.same_line();
        self.spinner_dots("##dots");
        self.same_line();
        self.circular_progress_with("##cp", d.progress, 10.0, 3.0, COLOR_AUTO, COLOR_AUTO);
        self.same_line();
        self.text("Loading...");
        self.plot_lines_with("lines", &d.plot, 0, "", -1.0, 1.0, Vec2::new(0.0, 60.0));
        self.plot_histogram_with("histogram", &d.plot[..32], 0, "", -1.0, 1.0, Vec2::new(0.0, 60.0));
    }

    fn demo_layout(&mut self) {
        self.separator_text("Groups & same_line");
        self.begin_group();
        let _ = self.button("AAA");
        let _ = self.button("BBB");
        self.end_group();
        self.same_line();
        self.begin_group();
        let _ = self.button("CCC");
        let _ = self.button("DDD");
        self.end_group();
        self.same_line();
        let h = self.get_item_rect_size().y;
        let _ = self.button_with("Tall\nbutton", Vec2::new(0.0, h));

        self.separator_text("Columns");
        self.columns_with(3, Some("cols"), true);
        for k in 0..6 {
            self.text(format!("Cell {k}"));
            self.next_column();
        }
        self.columns();

        self.separator_text("Scrolling child");
        if self.begin_child_with("scroll", Vec2::new(0.0, 110.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            for k in 0..40 { self.text(sprintf("Line %02d  \u{2014} scroll me with the wheel or the scrollbar", &[Arg::I(k)])); }
        }
        self.end_child();

        self.separator_text("Tree");
        if self.tree_node_with("Root", TreeNodeFlags::DEFAULT_OPEN) {
            if self.tree_node("Child A") {
                self.bullet_text("leaf 1");
                self.bullet_text("leaf 2");
                self.tree_pop();
            }
            if self.tree_node_with("Child B", TreeNodeFlags::DEFAULT_OPEN) {
                let _ = self.tree_node_with("Leaf", TreeNodeFlags::LEAF | TreeNodeFlags::NO_TREE_PUSH_ON_OPEN);
                self.tree_pop();
            }
            self.tree_pop();
        }
    }

    fn demo_tables(&mut self, d: &mut DemoState) {
        d.filter.draw(self, "filter", 180.0);
        let tf = TableFlags::BORDERS | TableFlags::ROW_BG | TableFlags::RESIZABLE | TableFlags::SORTABLE | TableFlags::SCROLL_Y;
        if self.begin_table_with("rows", 4, tf, Vec2::new(0.0, 220.0), 0.0) {
            self.table_setup_column_with("ID", TableColumnFlags::WIDTH_FIXED | TableColumnFlags::DEFAULT_SORT, 50.0, Id::NONE);
            self.table_setup_column_with("Name", TableColumnFlags::WIDTH_STRETCH, 0.0, Id::NONE);
            self.table_setup_column_with("Size", TableColumnFlags::WIDTH_FIXED, 80.0, Id::NONE);
            self.table_setup_column_with("Kind", TableColumnFlags::WIDTH_FIXED, 70.0, Id::NONE);
            self.table_headers_row();
            let spec = match self.table_get_sort_specs() {
                Some(specs) if specs.dirty && specs.specs_count() > 0 => {
                    specs.dirty = false;
                    Some(specs.specs[0])
                }
                _ => None,
            };
            if let Some(s) = spec {
                let cmp = |a: &Row, b: &Row| -> i32 {
                    match s.column_index {
                        0 => (a.id > b.id) as i32 - (a.id < b.id) as i32,
                        1 => match a.name.as_bytes().cmp(b.name.as_bytes()) {
                            Ordering::Less => -1,
                            Ordering::Equal => 0,
                            Ordering::Greater => 1,
                        },
                        2 => (a.size > b.size) as i32 - (a.size < b.size) as i32,
                        _ => (a.kind > b.kind) as i32 - (a.kind < b.kind) as i32,
                    }
                };
                let less = |a: &Row, b: &Row| if s.direction == SortDirection::Ascending { cmp(a, b) < 0 } else { cmp(a, b) > 0 };
                d.rows.sort_by(|a, b| if less(a, b) { Ordering::Less } else if less(b, a) { Ordering::Greater } else { Ordering::Equal });
            }
            let visible: Vec<Row> = d.rows.iter().filter(|r| d.filter.pass_filter(r.name)).copied().collect();
            const KINDS: [&str; 3] = ["file", "folder", "link"];
            let mut clip = ListClipper::default();
            let ih = self.get_text_line_height() + self.style.cell_padding.y * 2.0;
            clip.begin(self, visible.len() as i32, ih);
            while clip.step(self) {
                for k in clip.display_start..clip.display_end {
                    let r = visible[k as usize];
                    self.table_next_row();
                    let _ = self.table_next_column();
                    self.text(r.id.to_string());
                    let _ = self.table_next_column();
                    self.text_unformatted(r.name);
                    let _ = self.table_next_column();
                    self.text(sprintf("%.1f KB", &[Arg::F(r.size as f64)]));
                    let _ = self.table_next_column();
                    self.text_unformatted(KINDS[r.kind as usize]);
                }
            }
            self.end_table();
        }
    }

    fn demo_popups(&mut self, d: &mut DemoState) {
        if self.button("Open popup") { self.open_popup("my_popup"); }
        if self.begin_popup("my_popup") {
            self.text("I am a popup.");
            let _ = self.selectable("Close me");
            self.end_popup();
        }
        self.same_line();
        if self.button("Open modal") { self.open_popup("Confirm##modal"); }
        if self.begin_popup_modal_with("Confirm##modal", None, WindowFlags::ALWAYS_AUTO_RESIZE) {
            self.text("Delete all the things?");
            if self.button_with("OK", Vec2::new(90.0, 0.0)) { self.close_current_popup(); }
            self.same_line();
            if self.button_with("Cancel", Vec2::new(90.0, 0.0)) { self.close_current_popup(); }
            self.end_popup();
        }
        self.same_line();
        let _ = self.button("Right-click me");
        if self.begin_popup_context_item_with(Some("ctx"), MouseButton::Right) {
            let _ = self.menu_item_with("Copy", "Ctrl+C", false, true);
            let _ = self.menu_item_with("Paste", "Ctrl+V", false, true);
            if self.begin_menu("More") {
                let _ = self.menu_item("Nested");
                self.end_menu();
            }
            self.end_popup();
        }
        let _ = self.button("Hover for tooltip");
        self.set_item_tooltip("Tooltips appear after a short delay.");

        self.separator_text("Tabs");
        if self.begin_tab_bar("tabs") {
            const NAMES: [&str; 3] = ["General", "Advanced", "About"];
            for (k, name) in NAMES.iter().enumerate() {
                if self.begin_tab_item_with(name, Some(&mut d.tab_open[k]), TabItemFlags::NONE) {
                    self.text(format!("Content of the {name} tab."));
                    self.end_tab_item();
                }
            }
            if self.tab_item_button("+") {
                for o in d.tab_open.iter_mut() { *o = true; }
            }
            self.end_tab_bar();
        }

        self.separator_text("Drag & drop (reorder)");
        for k in 0..5 {
            self.push_id_int(k);
            if k > 0 { self.same_line(); }
            let lbl = format!("Item {}", d.dnd_slots[k as usize]);
            let _ = self.button_with(&lbl, Vec2::new(64.0, 0.0));
            if self.begin_drag_drop_source() {
                let _ = self.set_drag_drop_payload("SLOT", &k.to_le_bytes());
                self.text(format!("Moving {lbl}"));
                self.end_drag_drop_source();
            }
            if self.begin_drag_drop_target() {
                let from = self.accept_drag_drop_payload(Some("SLOT")).filter(|p| p.len() >= 4).map(|p| i32::from_le_bytes([p[0], p[1], p[2], p[3]]));
                if let Some(from) = from {
                    if (0..5).contains(&from) { d.dnd_slots.swap(from as usize, k as usize); }
                }
                self.end_drag_drop_target();
            }
            self.pop_id();
        }

        self.separator_text("Notifications & extras");
        if self.button("Info toast") { self.toast_info("Saved to disk."); }
        self.same_line();
        if self.button("Error toast") { self.toast_error("Something went wrong."); }
        let _ = self.pagination_with(&mut d.page, 12, 2);
        self.avatar_with("TV", 14.0, Color::rgba(76, 139, 245, 255));
        self.same_line();
        self.avatar_with("AB", 14.0, Color::rgba(230, 120, 60, 255));
        self.same_line();
        self.badge_with("NEW", Color::rgba(60, 170, 90, 255));
    }

    /// The demo window: every widget, with a menu bar, tables, popups, tabs,
    /// drag and drop, toasts and the style editor.
    ///
    /// Uses `p_open = None`; [`show_demo_window_with`](Self::show_demo_window_with) takes every argument.
    pub fn show_demo_window(&mut self) { self.show_demo_window_with(None) }
    /// [`show_demo_window`](Self::show_demo_window) with every argument.
    ///
    /// The demo window: every widget, with a menu bar, tables, popups, tabs,
    /// drag and drop, toasts and the style editor.
    pub fn show_demo_window_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        let mut d = std::mem::take(self.enh().modules.get::<Option<Box<DemoState>>>("demo")).unwrap_or_default();
        self.set_next_window_size(Vec2::new(560.0, 680.0));
        if !self.begin_with("VanGUI-RS Demo", p_open, WindowFlags::MENU_BAR) {
            self.end();
            *self.enh().modules.get::<Option<Box<DemoState>>>("demo") = Some(d);
            return;
        }
        if self.begin_menu_bar() {
            if self.begin_menu("File") {
                let _ = self.menu_item_with("New", "Ctrl+N", false, true);
                let _ = self.menu_item_with("Open...", "Ctrl+O", false, true);
                let _ = self.menu_item_with("Save", "Ctrl+S", false, false);
                self.end_menu();
            }
            if self.begin_menu("View") {
                let _ = self.menu_item_toggle("Grid", "", &mut d.show_grid, true);
                if self.begin_menu("Theme") {
                    if self.menu_item("Dark") { self.style_colors_dark(); }
                    if self.menu_item("Light") { self.style_colors_light(); }
                    if self.menu_item("Classic") { self.style_colors_classic(); }
                    self.end_menu();
                }
                self.end_menu();
            }
            self.end_menu_bar();
        }
        self.text(format!("VanGUI-RS {} \u{2014} immediate-mode GUI in Rust", Context::version()));
        let fps = 1.0 / self.delta_time.max(1e-4);
        let verts = self.metrics.render_vertices;
        self.text_disabled(sprintf("%.0f FPS  |  %d vertices", &[Arg::F(fps as f64), Arg::I(verts as i64)]));
        if self.collapsing_header_with("Widgets", TreeNodeFlags::DEFAULT_OPEN) { self.demo_widgets(&mut d); }
        if self.collapsing_header("Layout") { self.demo_layout(); }
        if self.collapsing_header("Tables") { self.demo_tables(&mut d); }
        if self.collapsing_header("Popups, tabs & drag-drop") { self.demo_popups(&mut d); }
        if self.collapsing_header("Style") { self.show_style_editor(); }
        if self.collapsing_header("Help") { self.show_user_guide(); }
        self.end();
        *self.enh().modules.get::<Option<Box<DemoState>>>("demo") = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cond;

    #[test]
    fn demo_window_and_every_section_run() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1280.0, 2400.0));
        let mut open = true;
        let mut d = DemoState::default();
        for _ in 0..3 {
            ctx.new_frame();
            ctx.show_demo_window_with(Some(&mut open));
            // The collapsed sections, drawn directly.
            ctx.set_next_window_pos(Vec2::new(600.0, 0.0), Cond::Always);
            ctx.set_next_window_size(Vec2::new(600.0, 2300.0));
            ctx.begin("sections");
            ctx.demo_layout();
            ctx.demo_tables(&mut d);
            ctx.demo_popups(&mut d);
            ctx.end();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 1000);
        let rows = ctx.enh().modules.try_get::<Option<Box<DemoState>>>("demo").and_then(|d| d.as_ref()).map(|d| d.rows.len());
        assert_eq!(rows, Some(200));
        assert!(d.progress == 0.0, "the progress bar lives in the widgets section only");
    }
}
