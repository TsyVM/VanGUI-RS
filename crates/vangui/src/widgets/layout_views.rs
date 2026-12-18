//! Box layout, model views, validated forms, property rows, reorder helpers,
//! the wizard dialog and the 1.x widgets_ext / panels / datetime entry points
//! (port of `src/widgets/vg_layout_views.vg` and
//! `include/vangui/widgets/vg_layout_views.h`).
//!
//! ```ignore
//! ctx.begin_hbox("row");
//!     ctx.button("Open"); ctx.next_cell(); ctx.button("Save");
//!     ctx.stretch();                       // pushes what follows to the right
//!     ctx.button("Close");
//! ctx.end_box();
//! ```
//!
//! C++ → Rust: the function-pointer models (`VgListModel`, `VgTreeModel`)
//! are the traits [`ListModel`] and [`TreeModel`]; the RAII scopes
//! (`VgBoxScope`, `VgInvalidScope`) are [`Context::scoped_box`] and
//! [`Context::scoped_invalid`] (or plain begin / end calls);
//! `VgWizardDialog` is [`WizardDialog`], whose `begin` / `end` take the
//! context; the reorder helpers return `Option<(from, to)>`.

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, DragDropFlags, SelectableFlags, SliderFlags, TreeNodeFlags, WindowFlags};
use crate::core::helpers::ListClipper;
use crate::core::math::maxf;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Id, Vec2};
use crate::tables::{TableColumnFlags, TableFlags};
use crate::widgets::common::{cbuf, clampf_std, clampi};
use crate::widgets::forms::{Date, Time};
use crate::core::enhance::{ParityBox, PARITY_MAX_BOXES};
use crate::Cond;

// ---------------------------------------------------------------------------
// Model traits
// ---------------------------------------------------------------------------

/// A list for [`Context::begin_list_view`] (`VgListModel`).
pub trait ListModel {
    fn row_count(&mut self) -> i32;
    /// Draws a row's contents (the default prints the row number).
    fn draw_row(&mut self, ctx: &mut Context, row: i32, _selected: bool) { ctx.text(row.to_string()); }
}

/// A tree for [`Context::begin_tree_view`] (`VgTreeModel`): nodes are opaque
/// handles, -1 is the virtual root.
pub trait TreeModel {
    fn child_count(&mut self, node: i32) -> i32;
    fn child_at(&mut self, node: i32, index: i32) -> i32;
    /// Draws a node's contents (the default prints the node handle).
    fn draw_node(&mut self, ctx: &mut Context, node: i32, _selected: bool) { ctx.text(node.to_string()); }
    fn is_leaf(&mut self, _node: i32) -> bool { false }
}

/// A model that points back at itself must not overflow the stack.
const TREE_VIEW_MAX_DEPTH: i32 = 64;
const INVALID_FRAME: Color = Color::rgba(140, 46, 46, 140);
const INVALID_TEXT: Color = Color::rgba(235, 87, 77, 255);

/// Non-empty text (`valid_not_empty`).
pub fn valid_not_empty(s: &str) -> bool { !s.is_empty() }
/// `lo <= v <= hi` (`valid_in_range`, both overloads).
pub fn valid_in_range<T: PartialOrd>(v: T, lo: T, hi: T) -> bool { v >= lo && v <= hi }

/// Applies a move to a contiguous array (`reorder_apply`).
pub fn reorder_apply<T>(arr: &mut [T], from: i32, to: i32) {
    let count = arr.len() as i64;
    let (f, t) = (from as i64, to as i64);
    if f < 0 || t < 0 || f >= count || t >= count || from == to { return; }
    let (f, t) = (f as usize, t as usize);
    if f < t { arr[f..=t].rotate_left(1); } else { arr[t..=f].rotate_right(1); }
}

/// Days of `month` (1-12) in `year`; 0 for a month out of range.
pub fn days_in_month(year: i32, month: i32) -> i32 {
    if !(1..=12).contains(&month) { return 0; }
    const DAYS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    if month == 2 && leap { 29 } else { DAYS[(month - 1) as usize] }
}

/// 0 = Sunday .. 6 = Saturday (Sakamoto).
pub fn day_of_week(year: i32, month: i32, day: i32) -> i32 {
    if !(1..=12).contains(&month) { return 0; }
    const OFFSETS: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year as i64;
    if month < 3 { y -= 1; }
    let n = y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize] + day as i64;
    (((n % 7) + 7) % 7) as i32
}

/// The outcome of a [`WizardDialog`] (`VgWizardResult`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WizardResult {
    #[default]
    None,
    Cancelled,
    Finished,
}

/// Modal multi-step dialog that owns its step state (`VgWizardDialog`; the
/// inline caller-owned variant is [`Context::wizard_begin`]).
#[derive(Clone, Debug)]
pub struct WizardDialog {
    id: String,
    titles: Vec<String>,
    step: i32,
    open: bool,
    valid: bool,
    open_next_frame: bool,
    visible: bool,
}

impl WizardDialog {
    pub fn new(id: &str, titles: &[&str]) -> WizardDialog {
        let mut titles: Vec<String> = titles.iter().map(|t| t.to_string()).collect();
        if titles.is_empty() { titles.push(String::new()); }
        WizardDialog { id: id.to_owned(), titles, step: 0, open: false, valid: true, open_next_frame: false, visible: false }
    }
    pub fn open(&mut self) {
        self.open = true;
        self.step = 0;
        self.valid = true;
        self.open_next_frame = true;
    }
    pub fn is_open(&self) -> bool { self.open }
    pub fn current_step(&self) -> i32 { self.step }
    pub fn step_count(&self) -> i32 { self.titles.len() as i32 }
    /// Enables or disables Next / Finish for the current step.
    pub fn set_step_valid(&mut self, valid: bool) { self.valid = valid; }

    /// Call every frame. True while the modal is visible: draw the current
    /// step, then call [`end`](Self::end).
    pub fn begin(&mut self, ctx: &mut Context) -> bool {
        if self.open_next_frame {
            ctx.open_popup(&self.id);
            self.open_next_frame = false;
        }
        self.visible = false;
        if !self.open { return false; }
        ctx.set_next_window_size_with(Vec2::new(520.0, 380.0), Cond::Appearing);
        if !ctx.begin_popup_modal_with(&self.id, Some(&mut self.open), WindowFlags::NONE) { return false; }
        self.visible = true;
        self.step = clampi(self.step, 0, self.step_count() - 1);
        for i in 0..self.step_count() {
            let col = if i == self.step { StyleColor::Text } else if i < self.step { StyleColor::CheckMark } else { StyleColor::TextDisabled };
            let c = ctx.style_color(col, 1.0);
            ctx.push_style_color(StyleColor::Text, c);
            let num = cbuf(&sprintf("%d. ", &[Arg::I(i as i64 + 1)]), 16).to_owned();
            ctx.text_unformatted(&(num + &self.titles[i as usize]));
            ctx.pop_style_color();
            if i + 1 < self.step_count() {
                ctx.same_line();
                let d = ctx.style_color(StyleColor::TextDisabled, 1.0);
                ctx.push_style_color(StyleColor::Text, d);
                ctx.text_unformatted(" > ");
                ctx.pop_style_color();
                ctx.same_line();
            }
        }
        ctx.separator();
        self.valid = true; // each frame's step says otherwise through set_step_valid()
        true
    }

    /// Draws Cancel / Back / Next / Finish; returns the outcome on the frame it happens.
    pub fn end(&mut self, ctx: &mut Context) -> WizardResult {
        if !self.visible { return WizardResult::None; }
        self.visible = false;
        ctx.dummy(Vec2::new(1.0, 4.0));
        let mut result = WizardResult::None;
        ctx.separator();
        let at_first = self.step == 0;
        let at_last = self.step == self.step_count() - 1;
        if ctx.button("Cancel") {
            result = WizardResult::Cancelled;
            self.open = false;
            ctx.close_current_popup();
        }
        ctx.same_line();
        ctx.begin_disabled_with(at_first);
        if ctx.button("Back") && !at_first { self.step -= 1; }
        ctx.end_disabled();
        ctx.same_line();
        ctx.begin_disabled_with(!self.valid);
        if !at_last {
            if ctx.button("Next") && self.valid { self.step += 1; }
        } else if ctx.button("Finish") && self.valid {
            result = WizardResult::Finished;
            self.open = false;
            ctx.close_current_popup();
        }
        ctx.end_disabled();
        ctx.end_popup();
        result
    }
}

impl Context {
    // -----------------------------------------------------------------------
    // Box layout
    // -----------------------------------------------------------------------

    fn lv_push_box(&mut self, id: &str, kind: u8, spacing: f32, columns: i32) {
        self.push_id(id);
        let mut b = ParityBox { kind, columns, ..ParityBox::default() };
        let cur = self.style.item_spacing;
        if self.enh().parity.boxes.len() >= PARITY_MAX_BOXES {
            // Too deep: still a balanced scope, just without its own spacing.
            b.spacing = if kind == 0 { cur.y } else { cur.x };
        } else if spacing >= 0.0 && spacing.is_finite() {
            let mut sp = cur;
            if kind == 0 { sp.y = spacing; } else { sp.x = spacing; }
            self.push_style_var_vec2(StyleVar::ItemSpacing, sp);
            b.pushed_var = true;
            b.spacing = spacing;
        } else {
            b.spacing = if kind == 0 { cur.y } else { cur.x };
        }
        self.enh().parity.boxes.push(b);
        self.begin_group();
    }

    /// Vertical box (spacing < 0 = the style's item spacing). Boxes nest up to 32 deep.
    ///
    /// Uses `spacing = -1.0`; [`begin_vbox_with`](Self::begin_vbox_with) takes every argument.
    pub fn begin_vbox(&mut self, id: &str) { self.begin_vbox_with(id, -1.0) }
    /// [`begin_vbox`](Self::begin_vbox) with every argument.
    ///
    /// Vertical box (spacing < 0 = the style's item spacing). Boxes nest up to 32 deep.
    pub fn begin_vbox_with(&mut self, id: &str, spacing: f32) { self.lv_push_box(id, 0, spacing, 0); }
    /// Horizontal box.
    ///
    /// Uses `spacing = -1.0`; [`begin_hbox_with`](Self::begin_hbox_with) takes every argument.
    pub fn begin_hbox(&mut self, id: &str) { self.begin_hbox_with(id, -1.0) }
    /// [`begin_hbox`](Self::begin_hbox) with every argument.
    ///
    /// Horizontal box.
    pub fn begin_hbox_with(&mut self, id: &str, spacing: f32) { self.lv_push_box(id, 1, spacing, 0); }
    /// Grid box of `columns` cells per row.
    ///
    /// Uses `spacing = -1.0`; [`begin_grid_with`](Self::begin_grid_with) takes every argument.
    pub fn begin_grid(&mut self, id: &str, columns: i32) { self.begin_grid_with(id, columns, -1.0) }
    /// [`begin_grid`](Self::begin_grid) with every argument.
    ///
    /// Grid box of `columns` cells per row.
    pub fn begin_grid_with(&mut self, id: &str, columns: i32, spacing: f32) { self.lv_push_box(id, 2, spacing, columns.max(1)); }

    /// Records how much followed the box's last stretch(), for next frame.
    fn lv_close_stretch(&mut self, b: &ParityBox) {
        if b.stretch_key == 0 { return; }
        let cur = self.get_cursor_screen_pos();
        let Some(w) = self.current_window_for_items() else { return };
        // Horizontal: the furthest x anything reached on this line. Vertical: the cursor.
        let tail = if b.kind == 0 { cur.y - b.stretch_end } else { self.win(w).cursor_max_x - b.stretch_end };
        self.enh().parity.stretch_tail.insert(b.stretch_key, clampf_std(tail, 0.0, 16384.0));
    }

    pub fn end_box(&mut self) {
        let Some(b) = self.enh().parity.boxes.pop() else { return }; // end_box() without a begin: ignored
        self.lv_close_stretch(&b);
        self.end_group();
        if b.pushed_var { self.pop_style_var(); }
        self.pop_id();
    }

    /// Next grid cell (wraps every `columns` cells); in an hbox, stays on the line.
    pub fn next_cell(&mut self) {
        let Some(b) = self.enh().parity.boxes.last_mut() else { return };
        if b.kind == 2 {
            b.cell += 1;
            let (cell, columns, spacing) = (b.cell, b.columns, b.spacing);
            if cell % columns != 0 { self.same_line_with(0.0, spacing); }
        } else if b.kind == 1 {
            let spacing = b.spacing;
            self.same_line_with(0.0, spacing);
        }
    }

    /// Flexible spacer along the box axis: takes `weight` (0..1) of the remaining space.
    ///
    /// Uses `weight = 1.0`; [`stretch_with`](Self::stretch_with) takes every argument.
    pub fn stretch(&mut self) { self.stretch_with(1.0) }
    /// [`stretch`](Self::stretch) with every argument.
    ///
    /// Flexible spacer along the box axis: takes `weight` (0..1) of the remaining space.
    pub fn stretch_with(&mut self, weight: f32) {
        let Some(b) = self.enh().parity.boxes.last().copied() else { return };
        let mut weight = weight;
        if weight.is_nan() || weight <= 0.0 || !weight.is_finite() { weight = 0.0; }
        weight = weight.min(1.0);
        self.lv_close_stretch(&b); // an earlier stretch in the same box ends here
        // What came after this spacer last frame stays inside the box: the
        // spacer takes the rest. (First frame: nothing is known, so it takes it all.)
        let key = self.get_id(if b.stretch_key == 0 { "##stretch" } else { "##stretch+" }).0;
        let tail = self.enh().parity.stretch_tail.get(&key).copied().unwrap_or(0.0);
        let stretch_end;
        if b.kind == 0 {
            let avail = self.get_content_region_avail().y - tail;
            self.dummy(Vec2::new(0.0, if avail > 0.0 { avail * weight } else { 0.0 }));
            stretch_end = self.get_cursor_screen_pos().y;
        } else {
            self.same_line_with(0.0, b.spacing);
            let avail = self.get_content_region_avail().x - tail;
            self.dummy(Vec2::new(if avail > 0.0 { avail * weight } else { 0.0 }, 0.0));
            stretch_end = self.get_item_rect_max().x;
            self.same_line_with(0.0, b.spacing);
        }
        if let Some(bb) = self.enh().parity.boxes.last_mut() {
            bb.stretch_end = stretch_end;
            bb.stretch_key = key;
        }
    }

    // -----------------------------------------------------------------------
    // Model views
    // -----------------------------------------------------------------------

    /// Virtualised list: only visible rows are drawn. `selected` is the
    /// selected row (-1 none). Returns true when the selection changed.
    /// Always pair with [`end_list_view`](Self::end_list_view).
    ///
    /// Uses `size = Vec2::ZERO`; [`begin_list_view_with`](Self::begin_list_view_with) takes every argument.
    pub fn begin_list_view(&mut self, id: &str, model: &mut dyn ListModel, selected: Option<&mut i32>) -> bool { self.begin_list_view_with(id, model, selected, Vec2::ZERO) }
    /// [`begin_list_view`](Self::begin_list_view) with every argument.
    ///
    /// Virtualised list: only visible rows are drawn. `selected` is the
    /// selected row (-1 none). Returns true when the selection changed.
    /// Always pair with [`end_list_view`](Self::end_list_view).
    pub fn begin_list_view_with(&mut self, id: &str, model: &mut dyn ListModel, mut selected: Option<&mut i32>, size: Vec2) -> bool {
        let mut changed = false;
        let child = self.begin_child_with(id, size, ChildFlags::BORDERS, WindowFlags::NONE);
        self.enh().parity.list_depth += 1;
        if !child { return false; }
        let count = model.row_count().max(0);
        let mut clipper = ListClipper::default();
        let lh = self.get_text_line_height_with_spacing();
        clipper.begin(self, count, lh);
        while clipper.step(self) {
            for row in clipper.display_start..clipper.display_end {
                self.push_id_int(row);
                let is_selected = selected.as_deref().copied() == Some(row);
                if self.selectable_with("##row", is_selected, SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP, Vec2::ZERO) {
                    if let Some(s) = selected.as_deref_mut() {
                        if *s != row {
                            *s = row;
                            changed = true;
                        }
                    }
                }
                self.same_line_with(0.0, 0.0);
                model.draw_row(self, row, is_selected);
                self.pop_id();
            }
        }
        changed
    }

    pub fn end_list_view(&mut self) {
        let st = &mut self.enh().parity;
        if st.list_depth <= 0 { return; }
        st.list_depth -= 1;
        self.end_child();
    }

    fn lv_draw_tree_node(&mut self, model: &mut dyn TreeModel, node: i32, selected: &mut Option<&mut i32>, changed: &mut bool, depth: i32) {
        let leaf = model.is_leaf(node) || depth >= TREE_VIEW_MAX_DEPTH;
        let is_selected = selected.as_deref().copied() == Some(node);
        let mut flags = TreeNodeFlags::OPEN_ON_ARROW | TreeNodeFlags::SPAN_FULL_WIDTH;
        if is_selected { flags |= TreeNodeFlags::SELECTED; }
        if leaf { flags = flags | TreeNodeFlags::LEAF | TreeNodeFlags::NO_TREE_PUSH_ON_OPEN; }
        self.push_id_int(node);
        let open = self.tree_node_ex("##node", flags);
        if self.is_item_clicked() {
            if let Some(s) = selected.as_deref_mut() {
                if *s != node {
                    *s = node;
                    *changed = true;
                }
            }
        }
        self.same_line();
        model.draw_node(self, node, is_selected);
        if open && !leaf {
            let n = model.child_count(node).max(0);
            for i in 0..n {
                let child = model.child_at(node, i);
                self.lv_draw_tree_node(model, child, selected, changed, depth + 1);
            }
            self.tree_pop();
        }
        self.pop_id();
    }

    /// Tree over the model (depth-limited against cyclic models). Returns
    /// true when the selection changed. Always pair with [`end_tree_view`](Self::end_tree_view).
    ///
    /// Uses `size = Vec2::ZERO`; [`begin_tree_view_with`](Self::begin_tree_view_with) takes every argument.
    pub fn begin_tree_view(&mut self, id: &str, model: &mut dyn TreeModel, selected: Option<&mut i32>) -> bool { self.begin_tree_view_with(id, model, selected, Vec2::ZERO) }
    /// [`begin_tree_view`](Self::begin_tree_view) with every argument.
    ///
    /// Tree over the model (depth-limited against cyclic models). Returns
    /// true when the selection changed. Always pair with [`end_tree_view`](Self::end_tree_view).
    pub fn begin_tree_view_with(&mut self, id: &str, model: &mut dyn TreeModel, selected: Option<&mut i32>, size: Vec2) -> bool {
        let mut changed = false;
        let child = self.begin_child_with(id, size, ChildFlags::BORDERS, WindowFlags::NONE);
        self.enh().parity.tree_depth += 1;
        if !child { return false; }
        let mut selected = selected;
        let roots = model.child_count(-1).max(0);
        for i in 0..roots {
            let node = model.child_at(-1, i);
            self.lv_draw_tree_node(model, node, &mut selected, &mut changed, 0);
        }
        changed
    }

    pub fn end_tree_view(&mut self) {
        let st = &mut self.enh().parity;
        if st.tree_depth <= 0 { return; }
        st.tree_depth -= 1;
        self.end_child();
    }

    // -----------------------------------------------------------------------
    // Forms with validation
    // -----------------------------------------------------------------------

    fn lv_form_label_w(&mut self) -> f32 { self.enh().parity.form_label_w.last().copied().unwrap_or(120.0) }

    /// Validated form (label_width <= 0 = 35% of the available width).
    ///
    /// Uses `label_width = 0.0`; [`begin_form_with`](Self::begin_form_with) takes every argument.
    pub fn begin_form(&mut self, id: &str) { self.begin_form_with(id, 0.0) }
    /// [`begin_form`](Self::begin_form) with every argument.
    ///
    /// Validated form (label_width <= 0 = 35% of the available width).
    pub fn begin_form_with(&mut self, id: &str, label_width: f32) {
        self.push_id(id);
        let mut label_width = label_width;
        if label_width.is_nan() || label_width <= 0.0 || !label_width.is_finite() { label_width = self.get_content_region_avail().x * 0.35; }
        self.enh().parity.form_label_w.push(maxf(label_width, 1.0));
    }

    /// Draws the label; the next item fills the rest of the row.
    pub fn form_row(&mut self, label: &str) {
        self.align_text_to_frame_padding();
        self.text_unformatted(label);
        let w = self.lv_form_label_w();
        self.same_line_with(w, -1.0);
        self.set_next_item_width(-1.0);
    }

    pub fn end_form(&mut self) {
        if self.enh().parity.form_label_w.pop().is_none() { return; }
        self.pop_id();
    }

    /// Message under the current field, indented to the field column (red).
    pub fn field_error(&mut self, message: &str) {
        let indent_w = self.lv_form_label_w();
        self.dummy(Vec2::new(indent_w, 0.0));
        self.same_line_with(indent_w, -1.0);
        self.push_style_color(StyleColor::Text, INVALID_TEXT);
        self.text_unformatted(message);
        self.pop_style_color();
    }

    /// Message under the current field, indented to the field column (dimmed).
    pub fn field_hint(&mut self, message: &str) {
        let indent_w = self.lv_form_label_w();
        self.dummy(Vec2::new(indent_w, 0.0));
        self.same_line_with(indent_w, -1.0);
        let c = self.style_color(StyleColor::TextDisabled, 1.0);
        self.push_style_color(StyleColor::Text, c);
        self.text_unformatted(message);
        self.pop_style_color();
    }

    /// Tints the following fields as invalid (red frame and border).
    pub fn push_invalid(&mut self) {
        self.push_style_color(StyleColor::FrameBg, INVALID_FRAME);
        self.push_style_color(StyleColor::FrameBgHovered, INVALID_FRAME);
        self.push_style_color(StyleColor::Border, INVALID_TEXT);
        self.enh().parity.invalid_depth += 1;
    }

    pub fn pop_invalid(&mut self) {
        let st = &mut self.enh().parity;
        if st.invalid_depth <= 0 { return; }
        st.invalid_depth -= 1;
        self.pop_style_color_with(3);
    }

    // -----------------------------------------------------------------------
    // Property rows
    // -----------------------------------------------------------------------

    /// Two-column label / editor grid (label_width <= 0 = 40%). Emit rows
    /// and call [`end_property_grid`](Self::end_property_grid) only when it returns true.
    ///
    /// Uses `label_width = 0.0`; [`begin_property_grid_with`](Self::begin_property_grid_with) takes every argument.
    pub fn begin_property_grid(&mut self, id: &str) -> bool { self.begin_property_grid_with(id, 0.0) }
    /// [`begin_property_grid`](Self::begin_property_grid) with every argument.
    ///
    /// Two-column label / editor grid (label_width <= 0 = 40%). Emit rows
    /// and call [`end_property_grid`](Self::end_property_grid) only when it returns true.
    pub fn begin_property_grid_with(&mut self, id: &str, label_width: f32) -> bool {
        if !self.begin_table_with(id, 2, TableFlags::BORDERS_INNER_V | TableFlags::RESIZABLE | TableFlags::ROW_BG, Vec2::ZERO, 0.0) { return false; }
        let mut label_width = label_width;
        if label_width.is_nan() || label_width <= 0.0 || !label_width.is_finite() { label_width = self.get_content_region_avail().x * 0.4; }
        self.table_setup_column_with("Property", TableColumnFlags::WIDTH_FIXED, maxf(label_width, 1.0), Id::NONE);
        self.table_setup_column_with("Value", TableColumnFlags::WIDTH_STRETCH, 0.0, Id::NONE);
        self.enh().parity.grid_label_w.push(label_width);
        true
    }

    pub fn end_property_grid(&mut self) {
        if self.enh().parity.grid_label_w.pop().is_none() { return; }
        self.end_table();
    }

    /// Collapsible group header spanning both columns; emit rows when it returns true.
    ///
    /// Uses `default_open = true`; [`begin_property_category_with`](Self::begin_property_category_with) takes every argument.
    pub fn begin_property_category(&mut self, label: &str) -> bool { self.begin_property_category_with(label, true) }
    /// [`begin_property_category`](Self::begin_property_category) with every argument.
    ///
    /// Collapsible group header spanning both columns; emit rows when it returns true.
    pub fn begin_property_category_with(&mut self, label: &str, default_open: bool) -> bool {
        if self.enh().parity.grid_label_w.is_empty() { return false; }
        self.table_next_row();
        let _ = self.table_set_column_index(0);
        self.collapsing_header_with(label, if default_open { TreeNodeFlags::DEFAULT_OPEN } else { TreeNodeFlags::NONE })
    }

    pub fn end_property_category(&mut self) {}

    /// Label in column 0, editor (full width) in column 1. False outside a grid.
    fn lv_property_row(&mut self, label: &str) -> bool {
        if self.enh().parity.grid_label_w.is_empty() { return false; }
        self.table_next_row();
        let _ = self.table_set_column_index(0);
        self.align_text_to_frame_padding();
        self.text_unformatted(label);
        let _ = self.table_set_column_index(1);
        self.set_next_item_width(-1.0);
        self.push_id(label);
        true
    }

    /// mn == mx: unbounded drag; otherwise a slider.
    ///
    /// Uses `mn = 0.0`, `mx = 0.0`, `fmt = "%.3f"`; [`property_float_with`](Self::property_float_with) takes every argument.
    pub fn property_float(&mut self, label: &str, v: &mut f32) -> bool { self.property_float_with(label, v, 0.0, 0.0, "%.3f") }
    /// [`property_float`](Self::property_float) with every argument.
    ///
    /// mn == mx: unbounded drag; otherwise a slider.
    pub fn property_float_with(&mut self, label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> bool {
        if !self.lv_property_row(label) { return false; }
        let changed = if mx > mn {
            self.slider_float_with("##v", v, mn, mx, fmt, SliderFlags::NONE)
        } else {
            self.drag_float_with("##v", v, 0.01, 0.0, 0.0, fmt, SliderFlags::NONE)
        };
        self.pop_id();
        changed
    }

    /// `property_int` with the default arguments.
    ///
    /// Uses `mn = 0`, `mx = 0`; [`property_int_with`](Self::property_int_with) takes every argument.
    pub fn property_int(&mut self, label: &str, v: &mut i32) -> bool { self.property_int_with(label, v, 0, 0) }
    /// [`property_int`](Self::property_int) with every argument.
    pub fn property_int_with(&mut self, label: &str, v: &mut i32, mn: i32, mx: i32) -> bool {
        if !self.lv_property_row(label) { return false; }
        let changed = if mx > mn {
            self.slider_int("##v", v, mn, mx)
        } else {
            self.drag_int("##v", v)
        };
        self.pop_id();
        changed
    }

    pub fn property_bool(&mut self, label: &str, v: &mut bool) -> bool {
        if !self.lv_property_row(label) { return false; }
        let changed = self.checkbox("##v", v);
        self.pop_id();
        changed
    }

    pub fn property_color(&mut self, label: &str, col: &mut [f32; 4]) -> bool {
        if !self.lv_property_row(label) { return false; }
        let changed = self.color_edit4("##v", col);
        self.pop_id();
        changed
    }

    pub fn property_text(&mut self, label: &str, value: &mut String) -> bool {
        if !self.lv_property_row(label) { return false; }
        let changed = self.input_text("##v", value);
        self.pop_id();
        changed
    }

    pub fn property_combo(&mut self, label: &str, current: &mut i32, items: &[&str]) -> bool {
        if items.is_empty() || !self.lv_property_row(label) { return false; }
        let changed = self.combo("##v", current, items);
        self.pop_id();
        changed
    }

    /// A read-only row (C++ takes a printf format; format the text first). None = an empty value.
    pub fn property_label(&mut self, label: &str, value: Option<&str>) {
        if !self.lv_property_row(label) { return; }
        if let Some(v) = value { self.text(v); }
        self.pop_id();
    }

    // -----------------------------------------------------------------------
    // Reorder
    // -----------------------------------------------------------------------

    /// Call right after submitting item `index`: Some((from, to)) when a drop happens.
    pub fn reorder_item(&mut self, payload_type: &str, index: i32) -> Option<(i32, i32)> {
        let mut moved = None;
        if self.begin_drag_drop_source() {
            let _ = self.set_drag_drop_payload(payload_type, &index.to_le_bytes());
            self.text_unformatted("...");
            self.end_drag_drop_source();
        }
        if self.begin_drag_drop_target() {
            if let Some(data) = self.accept_drag_drop_payload(Some(payload_type)) {
                if data.len() == 4 {
                    let from = i32::from_le_bytes([data[0], data[1], data[2], data[3]]);
                    if from != index { moved = Some((from, index)); }
                }
            }
            self.end_drag_drop_target();
        }
        moved
    }

    /// As [`reorder_item`](Self::reorder_item), but reports the move while
    /// dragging, so the list makes room. Give rows stable ids (not their
    /// index) and apply each move at once.
    pub fn reorder_item_live(&mut self, payload_type: &str, index: i32) -> Option<(i32, i32)> {
        let mut moved = None;
        if self.begin_drag_drop_source_with(DragDropFlags::SOURCE_NO_PREVIEW_TOOLTIP) {
            let _ = self.set_drag_drop_payload(payload_type, &index.to_le_bytes()); // every frame: the index follows the item
            self.end_drag_drop_source();
        }
        if self.begin_drag_drop_target() {
            let got = self
                .accept_drag_drop_payload_with(Some(payload_type), DragDropFlags::ACCEPT_BEFORE_DELIVERY | DragDropFlags::ACCEPT_NO_DRAW_DEFAULT_RECT)
                .filter(|d| d.len() == 4)
                .map(|d| i32::from_le_bytes([d[0], d[1], d[2], d[3]]));
            if let Some(from) = got {
                if from != index {
                    moved = Some((from, index));
                    // The dragged item now sits at `index`; rows later this frame must see that.
                    let _ = self.set_drag_drop_payload(payload_type, &index.to_le_bytes());
                }
            }
            self.end_drag_drop_target();
        }
        moved
    }

    // -----------------------------------------------------------------------
    // Widgets from widgets_ext / panels / datetime
    // -----------------------------------------------------------------------

    /// "Home / Folder / File": returns the index clicked, else -1.
    pub fn breadcrumb(&mut self, items: &[&str]) -> i32 {
        if items.is_empty() { return -1; }
        let count = items.len() as i32;
        let mut clicked = -1;
        self.push_id("##breadcrumb");
        for (i, item) in items.iter().enumerate() {
            let i = i as i32;
            self.push_id_int(i);
            if i > 0 {
                self.same_line();
                let c = self.style_color(StyleColor::TextDisabled, 1.0);
                self.push_style_color(StyleColor::Text, c);
                self.text_unformatted("/");
                self.pop_style_color();
                self.same_line();
            }
            if i == count - 1 {
                self.text_unformatted(item); // where you are: not a link
            } else {
                self.push_style_color(StyleColor::Button, Color::rgba(0, 0, 0, 0));
                if self.small_button(item) { clicked = i; }
                self.pop_style_color();
            }
            self.pop_id();
        }
        self.pop_id();
        clicked
    }

    /// [-] value [+]; the result saturates at the limits. True on change.
    ///
    /// Uses `step = 1`, `v_min = -2147483647`, `v_max = 2147483647`; [`stepper_with`](Self::stepper_with) takes every argument.
    pub fn stepper(&mut self, label: &str, v: &mut i32) -> bool { self.stepper_with(label, v, 1, -2147483647, 2147483647) }
    /// [`stepper`](Self::stepper) with every argument.
    ///
    /// [-] value [+]; the result saturates at the limits. True on change.
    pub fn stepper_with(&mut self, label: &str, v: &mut i32, step: i32, v_min: i32, v_max: i32) -> bool {
        let (mut v_min, mut v_max) = (v_min, v_max);
        if v_min > v_max { std::mem::swap(&mut v_min, &mut v_max); }
        let step = if step < 0 { if step == i32::MIN { i32::MAX } else { -step } } else { step };
        let before = *v;
        let mut value = (*v as i64).clamp(v_min as i64, v_max as i64);
        self.push_id(label);
        self.begin_group();
        let h = self.get_frame_height();
        self.push_button_repeat(true);
        if self.button_with("-", Vec2::new(h, h)) { value -= step as i64; }
        self.same_line_with(0.0, 2.0);
        let buf = cbuf(&sprintf("%lld", &[Arg::I(value.clamp(v_min as i64, v_max as i64))]), 24).to_owned();
        let tw = maxf(self.calc_text_size_with(&buf, false, -1.0).x + self.style.frame_padding.x * 2.0, h * 1.6);
        self.begin_disabled();
        let _ = self.button_with(&buf, Vec2::new(tw, h));
        self.end_disabled();
        self.same_line_with(0.0, 2.0);
        if self.button_with("+", Vec2::new(h, h)) { value += step as i64; }
        self.pop_button_repeat();
        let shown = &label[..label.find("##").unwrap_or(label.len())];
        if !shown.is_empty() {
            self.same_line();
            self.text_unformatted(shown);
        }
        self.end_group();
        self.pop_id();
        *v = value.clamp(v_min as i64, v_max as i64) as i32; // saturates: never wraps
        *v != before
    }

    /// Search field with hint text and a clear button. True when the text changed.
    ///
    /// Uses `hint = "Search"`, `width = 0.0`; [`search_box_with`](Self::search_box_with) takes every argument.
    pub fn search_box(&mut self, id: &str, text_value: &mut String) -> bool { self.search_box_with(id, text_value, "Search", 0.0) }
    /// [`search_box`](Self::search_box) with every argument.
    ///
    /// Search field with hint text and a clear button. True when the text changed.
    pub fn search_box_with(&mut self, id: &str, text_value: &mut String, hint: &str, width: f32) -> bool {
        self.push_id(id);
        let h = self.get_frame_height();
        let total = if width > 0.0 && width.is_finite() { width } else { self.calc_item_width() };
        let has_text = !text_value.is_empty();
        self.set_next_item_width(maxf(total - if has_text { h + 2.0 } else { 0.0 }, h));
        let mut changed = self.input_text_with_hint("##search", hint, text_value);
        if has_text {
            self.same_line_with(0.0, 2.0);
            if self.button_with("x", Vec2::new(h, h)) {
                text_value.clear();
                changed = true;
            }
        }
        self.pop_id();
        changed
    }

    /// Collapsible section with an indented body. Draw the body when it
    /// returns true, and ALWAYS call [`accordion_end`](Self::accordion_end) afterwards.
    pub fn accordion_section(&mut self, label: &str, open: Option<&mut bool>) -> bool {
        let is_open = open.as_deref().copied().unwrap_or(true);
        self.set_next_item_open(is_open, Cond::Always);
        let now = self.collapsing_header(label);
        if let Some(o) = open { *o = now; }
        self.enh().parity.accordion_open.push(now);
        if now { self.indent(); }
        now
    }

    pub fn accordion_end(&mut self) {
        let Some(was_open) = self.enh().parity.accordion_open.pop() else { return };
        if was_open { self.unindent(); }
    }

    /// Inline month grid (1.x CalendarWidget).
    pub fn calendar_widget(&mut self, id: &str, date: &mut Date) -> bool { self.date_picker(id, date) }

    /// Button showing the date that opens the calendar in a popup (1.x DatePicker).
    pub fn date_combo(&mut self, label: &str, date: &mut Date) -> bool {
        let mut changed = false;
        self.push_id(label);
        let buf = sprintf("%04d-%02d-%02d", &[
            Arg::I(clampi(date.year, 0, 9999) as i64),
            Arg::I(clampi(date.month, 0, 99) as i64),
            Arg::I(clampi(date.day, 0, 99) as i64),
        ]);
        if self.button(cbuf(&buf, 32)) { self.open_popup("##calendar"); }
        let shown = &label[..label.find("##").unwrap_or(label.len())];
        if !shown.is_empty() {
            self.same_line();
            self.text_unformatted(shown);
        }
        if self.begin_popup("##calendar") {
            changed = self.date_picker("##grid", date);
            self.end_popup();
        }
        self.pop_id();
        changed
    }

    /// Hour / minute (/ second) steppers that wrap around (1.x TimePicker).
    ///
    /// Uses `with_seconds = true`; [`time_stepper_with`](Self::time_stepper_with) takes every argument.
    pub fn time_stepper(&mut self, label: &str, time: &mut Time) -> bool { self.time_stepper_with(label, time, true) }
    /// [`time_stepper`](Self::time_stepper) with every argument.
    ///
    /// Hour / minute (/ second) steppers that wrap around (1.x TimePicker).
    pub fn time_stepper_with(&mut self, label: &str, time: &mut Time, with_seconds: bool) -> bool {
        let before = *time;
        let wrap = |v: i32, n: i32| ((v % n) + n) % n;
        time.hour = wrap(time.hour, 24);
        time.minute = wrap(time.minute, 60);
        time.second = wrap(time.second, 60);
        self.push_id(label);
        self.begin_group();
        // One past each end, so stepping over it wraps round instead of stopping.
        let (mut h, mut m, mut s) = (time.hour, time.minute, time.second);
        let _ = self.stepper_with("##h", &mut h, 1, -1, 24);
        self.same_line();
        self.text_unformatted(":");
        self.same_line();
        let _ = self.stepper_with("##m", &mut m, 1, -1, 60);
        if with_seconds {
            self.same_line();
            self.text_unformatted(":");
            self.same_line();
            let _ = self.stepper_with("##s", &mut s, 1, -1, 60);
        }
        time.hour = wrap(h, 24);
        time.minute = wrap(m, 60);
        time.second = wrap(s, 60);
        let shown = &label[..label.find("##").unwrap_or(label.len())];
        if !shown.is_empty() {
            self.same_line();
            self.text_unformatted(shown);
        }
        self.end_group();
        self.pop_id();
        *time != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;

    struct Rows(i32);
    impl ListModel for Rows {
        fn row_count(&mut self) -> i32 { self.0 }
    }
    struct Tree;
    impl TreeModel for Tree {
        fn child_count(&mut self, node: i32) -> i32 { if node < 0 { 2 } else { 0 } }
        fn child_at(&mut self, _node: i32, index: i32) -> i32 { index + 10 }
        fn is_leaf(&mut self, node: i32) -> bool { node >= 0 }
    }

    #[test]
    fn helpers() {
        let mut a = [0, 1, 2, 3, 4];
        reorder_apply(&mut a, 1, 3);
        assert_eq!(a, [0, 2, 3, 1, 4]);
        reorder_apply(&mut a, 3, 0);
        assert_eq!(a, [1, 0, 2, 3, 4]);
        reorder_apply(&mut a, 9, 0);
        assert_eq!(a, [1, 0, 2, 3, 4]);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 13), 0);
        assert_eq!(day_of_week(2026, 12, 17), 4, "a Thursday");
        assert!(valid_in_range(3, 1, 5) && !valid_in_range(6.0, 1.0, 5.0));
        assert!(valid_not_empty("a") && !valid_not_empty(""));
    }

    #[test]
    fn boxes_views_forms_and_steppers() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(900.0, 900.0));
        let mut sel = -1;
        let mut tsel = -1;
        let mut v = 2147483646;
        let mut text = String::from("abc");
        let mut open = true;
        let mut date = Date::default();
        let mut time = Time { hour: 23, minute: 59, second: 0 };
        let mut f = 0.5f32;
        let mut close_x = 0.0;
        let mut wiz = WizardDialog::new("Setup", &["One", "Two"]);
        wiz.open();
        for _ in 0..3 {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(600.0, 880.0));
            ctx.begin("lv");
            ctx.begin_hbox("row");
            let _ = ctx.button("Open");
            ctx.next_cell();
            let _ = ctx.button("Save");
            ctx.stretch();
            let _ = ctx.button("Close");
            close_x = ctx.get_item_rect_max().x;
            ctx.end_box();
            ctx.begin_grid_with("grid", 2, 4.0);
            for i in 0..4 {
                if i > 0 { ctx.next_cell(); }
                let _ = ctx.button_with(&format!("G{i}"), Vec2::new(40.0, 0.0));
            }
            ctx.end_box();
            ctx.begin_list_view_with("list", &mut Rows(1000), Some(&mut sel), Vec2::new(0.0, 100.0));
            ctx.end_list_view();
            ctx.begin_tree_view_with("tree", &mut Tree, Some(&mut tsel), Vec2::new(0.0, 80.0));
            ctx.end_tree_view();
            ctx.begin_form("form");
            ctx.form_row("Name");
            ctx.push_invalid();
            ctx.input_text("##name", &mut text);
            ctx.pop_invalid();
            ctx.field_error("Required");
            ctx.field_hint("hint");
            ctx.end_form();
            if ctx.begin_property_grid("props") {
                if ctx.begin_property_category("General") {
                    ctx.property_float_with("F", &mut f, 0.0, 1.0, "%.2f");
                    ctx.property_label("L", Some("value"));
                }
                ctx.end_property_category();
                ctx.end_property_grid();
            }
            assert!(!ctx.stepper_with("Big", &mut v, 5, i32::MIN, i32::MAX));
            ctx.search_box("s", &mut text);
            if ctx.accordion_section("More", Some(&mut open)) { ctx.text("inside"); }
            ctx.accordion_end();
            ctx.date_combo("Date", &mut date);
            ctx.time_stepper("Time", &mut time);
            ctx.breadcrumb(&["Home", "Docs", "File"]);
            if wiz.begin(&mut ctx) {
                ctx.text("page");
                let _ = wiz.end(&mut ctx);
            }
            ctx.end();
            ctx.render();
        }
        // The stretch pushes "Close" against the right edge of the content region.
        let right = ctx.style().window_padding.x;
        assert!(close_x > 600.0 - right - 2.0 && close_x <= 600.0 - right + 0.5, "close_x = {close_x}");
        assert!(wiz.is_open());
        let p = &ctx.enh().parity;
        assert!(p.boxes.is_empty() && p.form_label_w.is_empty() && p.accordion_open.is_empty() && p.grid_label_w.is_empty());
        let _ = Event::make_mouse_move(0.0, 0.0);
    }
}
