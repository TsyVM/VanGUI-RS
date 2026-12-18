//! Data grid: a thin layer over the table system with typed cells and a
//! remembered sort (port of `src/widgets/vg_data_grid.vg` and
//! `include/vangui/widgets/vg_data_grid.h`).
//!
//! ```ignore
//! let cols = [DataGridColumn::new("Name", 0.0), DataGridColumn::new("Size", 80.0)];
//! if ctx.data_grid_begin("files", &cols) {
//!     for f in &files {
//!         ctx.data_grid_begin_row();
//!         ctx.data_grid_cell_text(&f.name);
//!         ctx.data_grid_cell_text(&f.size);
//!         ctx.data_grid_end_row();
//!     }
//!     ctx.data_grid_end();
//! }
//! ```

use crate::core::context::Context;
use crate::core::flags::SelectableFlags;
use crate::core::id::hash_str;
use crate::core::math::maxf;
use crate::core::types::{Color, Id, Vec2};
use crate::effects::COLOR_AUTO;
use crate::tables::{SortDirection, TableColumnFlags, TableFlags, TableRowFlags};
use crate::vg_flags;

vg_flags! {
    /// Data grid options (`VgDataGridFlags`).
    pub struct DataGridFlags: u32 {
        const NONE = 0;
        const RESIZABLE = 1 << 0;
        const STRIPED = 1 << 1;
        const SORTABLE = 1 << 2;
        const BORDERS = 1 << 3;
        const HIDE_HEADER = 1 << 4;
    }
}

/// One column (`VgDataGridColumn`).
#[derive(Clone, Debug, PartialEq)]
pub struct DataGridColumn {
    pub label: String,
    /// 0 = stretch to the available width.
    pub width: f32,
    pub sortable: bool,
}

impl DataGridColumn {
    pub fn new(label: &str, width: f32) -> DataGridColumn { DataGridColumn { label: label.to_owned(), width, sortable: true } }
}

impl Default for DataGridColumn {
    fn default() -> Self { DataGridColumn { label: String::new(), width: 0.0, sortable: true } }
}

/// The remembered sort of a grid (`VgDataGridSort`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataGridSort {
    pub column: i32,
    pub ascending: bool,
    /// True on the frame the user changed it.
    pub changed: bool,
}

impl Default for DataGridSort {
    fn default() -> Self { DataGridSort { column: -1, ascending: true, changed: false } }
}

/// Per-id grid state (`VgDataGridState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DataGridState {
    pub last_frame: u64,
    pub sort_column: i32,
    pub ascending: bool,
    pub sort_frame: u64,
    pub active: bool,
    pub row: i32,
    pub col: i32,
    pub rows_seen: i32,
}

impl Default for DataGridState {
    fn default() -> Self {
        DataGridState { last_frame: 0, sort_column: -1, ascending: true, sort_frame: 0, active: false, row: 0, col: 0, rows_seen: 0 }
    }
}

impl crate::core::enhance::LastFrame for DataGridState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

fn cell_label(row: i32, col: i32) -> String { format!("##dgcell_{row}_{col}") }

impl Context {
    /// Key of the first active grid (C++ walks the map for `active`).
    fn active_grid_key(&mut self) -> Option<u64> {
        self.enhancements.as_deref()?.data_grids.iter().find(|(_, s)| s.active).map(|(k, _)| *k)
    }

    fn grid_next_cell(&mut self, key: Option<u64>) -> Option<(i32, i32)> {
        let key = key?;
        let col = self.enh().data_grids.get(&key)?.col;
        let ok = if col == 0 { self.table_set_column_index(0) } else { self.table_next_column() };
        if !ok { return None; }
        let s = self.enh().data_grids.get_mut(&key)?;
        s.col += 1;
        Some((s.row, s.col))
    }

    /// Starts a grid; returns false when it is not visible. Pair with
    /// [`data_grid_end`](Self::data_grid_end) when it returns true.
    ///
    /// Uses `size = Vec2::ZERO`, `flags = DataGridFlags::RESIZABLE | DataGridFlags::SORTABLE`; [`data_grid_begin_with`](Self::data_grid_begin_with) takes every argument.
    pub fn data_grid_begin(&mut self, id: &str, columns: &[DataGridColumn]) -> bool { self.data_grid_begin_with(id, columns, Vec2::ZERO, DataGridFlags::RESIZABLE | DataGridFlags::SORTABLE) }
    /// [`data_grid_begin`](Self::data_grid_begin) with every argument.
    ///
    /// Starts a grid; returns false when it is not visible. Pair with
    /// [`data_grid_end`](Self::data_grid_end) when it returns true.
    pub fn data_grid_begin_with(&mut self, id: &str, columns: &[DataGridColumn], size: Vec2, flags: DataGridFlags) -> bool {
        if columns.is_empty() { return false; }
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        {
            let s = self.enh().data_grids.entry(key).or_default();
            s.last_frame = frame;
            s.row = 0;
            s.col = 0;
            s.rows_seen = 0;
            s.active = false;
        }
        let mut table_flags = TableFlags::ROW_BG;
        if flags.intersects(DataGridFlags::RESIZABLE) { table_flags |= TableFlags::RESIZABLE; }
        if flags.intersects(DataGridFlags::SORTABLE) { table_flags |= TableFlags::SORTABLE; }
        if flags.intersects(DataGridFlags::BORDERS) { table_flags |= TableFlags::BORDERS; }
        if !self.begin_table_with(id, columns.len() as i32, table_flags, size, 0.0) { return false; }
        if let Some(s) = self.enh().data_grids.get_mut(&key) { s.active = true; }

        for c in columns {
            let mut cf = if c.width > 0.0 { TableColumnFlags::WIDTH_FIXED } else { TableColumnFlags::WIDTH_STRETCH };
            if !c.sortable { cf |= TableColumnFlags::NO_SORT; }
            self.table_setup_column_with(&c.label, cf, c.width, Id::NONE);
        }
        if !flags.intersects(DataGridFlags::HIDE_HEADER) {
            self.table_next_row();
            for (i, c) in columns.iter().enumerate() {
                let _ = self.table_set_column_index(i as i32);
                self.table_header(&c.label);
            }
        }
        let sorted = match self.table_get_sort_specs() {
            Some(specs) if specs.dirty && specs.specs_count() > 0 => {
                let first = specs.specs[0];
                specs.dirty = false;
                Some((first.column_index, first.direction == SortDirection::Ascending))
            }
            _ => None,
        };
        if let Some((column, ascending)) = sorted {
            if let Some(s) = self.enh().data_grids.get_mut(&key) {
                s.sort_column = column;
                s.ascending = ascending;
                s.sort_frame = frame;
            }
        }
        true
    }

    /// Starts a row (row_height 0 = the default). False outside a grid.
    ///
    /// Uses `row_height = 0.0`; [`data_grid_begin_row_with`](Self::data_grid_begin_row_with) takes every argument.
    pub fn data_grid_begin_row(&mut self) -> bool { self.data_grid_begin_row_with(0.0) }
    /// [`data_grid_begin_row`](Self::data_grid_begin_row) with every argument.
    ///
    /// Starts a row (row_height 0 = the default). False outside a grid.
    pub fn data_grid_begin_row_with(&mut self, row_height: f32) -> bool {
        if self.current_window.is_none() { return false; }
        let Some(key) = self.active_grid_key() else { return false };
        self.table_next_row_with(TableRowFlags::NONE, row_height);
        if let Some(s) = self.enh().data_grids.get_mut(&key) {
            s.row += 1;
            s.col = 0;
            s.rows_seen += 1;
        }
        true
    }

    /// Text in the next cell (`COLOR_AUTO` = the text colour).
    ///
    /// Uses `color = Color(0)`; [`data_grid_cell_text_with`](Self::data_grid_cell_text_with) takes every argument.
    pub fn data_grid_cell_text(&mut self, text: &str) { self.data_grid_cell_text_with(text, Color(0)) }
    /// [`data_grid_cell_text`](Self::data_grid_cell_text) with every argument.
    ///
    /// Text in the next cell (`COLOR_AUTO` = the text colour).
    pub fn data_grid_cell_text_with(&mut self, text: &str, color: Color) {
        let key = self.active_grid_key();
        if self.grid_next_cell(key).is_none() { return; }
        if color.0 == COLOR_AUTO.0 { self.text_unformatted(text); } else { self.text_colored(color, text); }
    }

    /// Text field filling the next cell; true when edited.
    pub fn data_grid_cell_input(&mut self, text: &mut String) -> bool {
        let key = self.active_grid_key();
        let Some((row, col)) = self.grid_next_cell(key) else { return false };
        self.set_next_item_width(-1.0);
        self.input_text(&cell_label(row, col), text)
    }

    /// Checkbox in the next cell; true when toggled.
    pub fn data_grid_cell_checkbox(&mut self, value: &mut bool) -> bool {
        let key = self.active_grid_key();
        let Some((row, col)) = self.grid_next_cell(key) else { return false };
        self.checkbox(&cell_label(row, col), value)
    }

    /// Selectable filling the next cell; true when clicked.
    pub fn data_grid_cell_selectable(&mut self, text: &str, selected: bool) -> bool {
        let key = self.active_grid_key();
        if self.grid_next_cell(key).is_none() { return false; }
        let avail = self.get_content_region_avail();
        self.selectable_with(text, selected, SelectableFlags::NONE, Vec2::new(maxf(avail.x, 8.0), 0.0))
    }

    pub fn data_grid_end_row(&mut self) {
        if let Some(key) = self.active_grid_key() {
            if let Some(s) = self.enh().data_grids.get_mut(&key) { s.col = 0; }
        }
    }

    pub fn data_grid_end(&mut self) {
        if self.enhancements.is_none() { return; }
        let Some(key) = self.active_grid_key() else { return };
        if let Some(s) = self.enh().data_grids.get_mut(&key) { s.active = false; }
        self.end_table();
    }

    /// The sort the user chose for grid `id` (column -1 = none yet).
    pub fn data_grid_sort(&mut self, id: &str) -> DataGridSort {
        let mut out = DataGridSort::default();
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let Some(es) = self.enhancements.as_deref() else { return out };
        let Some(s) = es.data_grids.get(&key) else { return out };
        out.column = s.sort_column;
        out.ascending = s.ascending;
        out.changed = s.sort_frame == frame;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cond;

    #[test]
    fn grid_rows_cells_and_sort() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let cols = [DataGridColumn::new("Name", 0.0), DataGridColumn::new("On", 60.0), DataGridColumn { sortable: false, ..DataGridColumn::new("Note", 0.0) }];
        let mut on = [true, false];
        let mut notes = [String::from("x"), String::from("y")];
        for _ in 0..2 {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(500.0, 300.0));
            ctx.begin("grid");
            assert!(ctx.data_grid_begin_with("g", &cols, Vec2::ZERO, DataGridFlags::RESIZABLE | DataGridFlags::SORTABLE | DataGridFlags::BORDERS));
            for r in 0..2 {
                assert!(ctx.data_grid_begin_row());
                ctx.data_grid_cell_text(if r == 0 { "alpha" } else { "beta" });
                ctx.data_grid_cell_checkbox(&mut on[r]);
                ctx.data_grid_cell_input(&mut notes[r]);
                ctx.data_grid_end_row();
            }
            ctx.data_grid_end();
            assert!(!ctx.data_grid_begin_row(), "no grid is active after data_grid_end");
            let sort = ctx.data_grid_sort("g");
            assert!(sort.column >= -1);
            ctx.end();
            ctx.render();
        }
        let s = ctx.enh().data_grids.values().next().copied().unwrap();
        assert_eq!(s.rows_seen, 2);
        assert!(!s.active);
        assert_eq!(ctx.data_grid_sort("nope"), DataGridSort::default());
    }
}
