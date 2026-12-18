//! Tables (port of `src/tables/vg_table.vg` and the table declarations of
//! `vangui.h`).
//!
//! ```ignore
//! if ctx.begin_table_with("files", 3, TableFlags::BORDERS | TableFlags::ROW_BG | TableFlags::RESIZABLE | TableFlags::SORTABLE,
//!                    Vec2::ZERO, 0.0) {
//!     ctx.table_setup_column_with("Name", TableColumnFlags::WIDTH_STRETCH, 0.0, Id::NONE);
//!     ctx.table_setup_column_with("Size", TableColumnFlags::WIDTH_FIXED, 80.0, Id::NONE);
//!     ctx.table_headers_row();
//!     if let Some(specs) = ctx.table_get_sort_specs() { if specs.dirty { /* sort */ specs.dirty = false; } }
//!     for f in &files { ctx.table_next_row(); ctx.table_next_column(); /* ... */ }
//!     ctx.end_table();
//! }
//! ```
//!
//! Columns are fixed (a width) or stretch (a weight sharing what is left).
//! The user can resize (drag a border, double-click to fit), reorder (drag a
//! header), hide (right-click the header row) and sort (click a header; Shift
//! adds keys with SORT_MULTI). Widths, order, visibility and sort persist per
//! table ID and in the .ini file unless NO_SAVED_SETTINGS. With SCROLL_X /
//! SCROLL_Y the body lives in a child window and the header row stays visible
//! above it; `table_setup_scroll_freeze(n, ..)` keeps the first n columns in view.
//!
//! Rust layout: a table being built is moved out of the table map onto the
//! table stack and back into the map by `end_table()`.

use std::collections::HashMap;

use crate::core::context::Context;
use crate::core::flags::{ButtonFlags, ChildFlags, WindowFlags};
use crate::core::id::{hash_int, hash_str};
use crate::core::input_types::{MouseButton, MouseCursor};
use crate::core::math::{clampf, maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::core::window_state::{WinIdx, WindowKind};
use crate::text::layout::visible_label;
use crate::vg_flags;
use crate::core::context::DrawTarget;

/// Largest column count of a table.
pub const TABLE_MAX_COLUMNS: i32 = 512;
/// Frames a table may go unused before it can be collected (20 s at 60 Hz).
const STALE_STATE_AGE: u64 = 1200;

vg_flags! {
    /// Table options (`VgTableFlags`).
    pub struct TableFlags: u32 {
        const NONE = 0;
        const RESIZABLE = 1 << 0;
        const REORDERABLE = 1 << 1;
        const HIDEABLE = 1 << 2;
        const SORTABLE = 1 << 3;
        const NO_SAVED_SETTINGS = 1 << 4;
        const CONTEXT_MENU_IN_BODY = 1 << 5;
        const ROW_BG = 1 << 6;
        const BORDERS_INNER_H = 1 << 7;
        const BORDERS_OUTER_H = 1 << 8;
        const BORDERS_INNER_V = 1 << 9;
        const BORDERS_OUTER_V = 1 << 10;
        const BORDERS_H = (1 << 7) | (1 << 8);
        const BORDERS_V = (1 << 9) | (1 << 10);
        const BORDERS_INNER = (1 << 7) | (1 << 9);
        const BORDERS_OUTER = (1 << 8) | (1 << 10);
        const BORDERS = (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10);
        const NO_BORDERS_IN_BODY = 1 << 11;
        const SIZING_FIXED_FIT = 1 << 12;
        const SIZING_FIXED_SAME = 1 << 13;
        const SIZING_STRETCH_PROP = 1 << 14;
        const SIZING_STRETCH_SAME = 1 << 15;
        const SCROLL_X = 1 << 16;
        const SCROLL_Y = 1 << 17;
        /// Body column lines only while resizing.
        const NO_BORDERS_IN_BODY_UNTIL_RESIZE = 1 << 18;
        /// All-fixed table: as wide as its columns.
        const NO_HOST_EXTEND_X = 1 << 19;
        /// outer_size.y is the exact height (default: a minimum).
        const NO_HOST_EXTEND_Y = 1 << 20;
        const NO_KEEP_COLUMNS_VISIBLE = 1 << 21;
        /// Stretch widths are not rounded up to fill.
        const PRECISE_WIDTHS = 1 << 22;
        /// Cells may draw outside their column.
        const NO_CLIP = 1 << 23;
        /// Padding at the left / right table edges.
        const PAD_OUTER_X = 1 << 24;
        const NO_PAD_OUTER_X = 1 << 25;
        /// No padding between columns.
        const NO_PAD_INNER_X = 1 << 26;
        /// Shift+click adds sort keys.
        const SORT_MULTI = 1 << 27;
        /// Sorting can be switched off again.
        const SORT_TRISTATE = 1 << 28;
        const HIGHLIGHT_HOVERED_COLUMN = 1 << 29;
    }
}

vg_flags! {
    /// Column options and status (`VgTableColumnFlags`).
    pub struct TableColumnFlags: u32 {
        const NONE = 0;
        const DEFAULT_SORT = 1 << 0;
        const PREFER_SORT_ASC = 1 << 1;
        const PREFER_SORT_DESC = 1 << 2;
        const WIDTH_FIXED = 1 << 3;
        const WIDTH_STRETCH = 1 << 4;
        const NO_RESIZE = 1 << 5;
        const NO_SORT = 1 << 6;
        const NO_HIDE = 1 << 7;
        /// Never shown, not even in the context menu.
        const DISABLED = 1 << 8;
        /// Hidden until the user shows it.
        const DEFAULT_HIDE = 1 << 9;
        const NO_REORDER = 1 << 10;
        /// Cell content may draw outside the column.
        const NO_CLIP = 1 << 11;
        const NO_SORT_ASCENDING = 1 << 12;
        const NO_SORT_DESCENDING = 1 << 13;
        /// `table_headers_row()` leaves the label out.
        const NO_HEADER_LABEL = 1 << 14;
        /// The label does not count for auto-fit.
        const NO_HEADER_WIDTH = 1 << 15;
        /// Keep tree indentation in this column (default for column 0).
        const INDENT_ENABLE = 1 << 16;
        const INDENT_DISABLE = 1 << 17;
        /// Label drawn rotated by `table_angled_headers_row()`.
        const ANGLED_HEADER = 1 << 18;
        const PREFER_SORT_ASCENDING = 1 << 1;
        const PREFER_SORT_DESCENDING = 1 << 2;
        // Status, returned by table_get_column_flags():
        const IS_ENABLED = 1 << 24;
        const IS_VISIBLE = 1 << 25;
        const IS_SORTED = 1 << 26;
        const IS_HOVERED = 1 << 27;
    }
}

vg_flags! {
    /// Row options (`VgTableRowFlags`).
    pub struct TableRowFlags: u32 {
        const NONE = 0;
        /// Drawn like the header row (TableHeaderBg).
        const HEADERS = 1 << 0;
    }
}

/// Sort direction of a column (`VgSortDirection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortDirection {
    #[default]
    None,
    Ascending,
    Descending,
}

/// Which background `table_set_bg_color()` sets (`VgTableBgTarget`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableBgTarget {
    None,
    /// Replaces the RowBg alternating colour.
    RowBg0,
    /// Drawn over RowBg0 (e.g. selection).
    RowBg1,
    /// One cell.
    CellBg,
}

/// One sort key (`VgTableColumnSortSpec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableColumnSortSpec {
    pub column_index: i32,
    /// 0 = primary key, 1 = secondary...
    pub sort_order: i32,
    pub direction: SortDirection,
    /// From `table_setup_column()`.
    pub column_user_id: Id,
}

/// Returned by `table_get_sort_specs()`: when `dirty`, sort your data and
/// clear it (`VgTableSortSpecs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableSortSpecs {
    pub specs: Vec<TableColumnSortSpec>,
    pub dirty: bool,
}

impl TableSortSpecs {
    pub fn specs_count(&self) -> i32 { self.specs.len() as i32 }
}

#[derive(Clone, Copy, Debug)]
struct TableColumnSettings {
    width: f32,
    weight: f32,
    order: i32,
    sort_order: i32,
    sort_dir: u8,
    visible: bool,
}

impl Default for TableColumnSettings {
    fn default() -> Self { TableColumnSettings { width: -1.0, weight: -1.0, order: -1, sort_order: -1, sort_dir: 0, visible: true } }
}

#[derive(Clone, Debug)]
struct TableColumnState {
    name: String,
    flags: TableColumnFlags,
    /// Fixed width (content) or stretch weight from setup.
    init: f32,
    user_id: Id,
    /// Fixed: width chosen by resizing (< 0 = automatic).
    width_request: f32,
    /// Stretch: weight chosen by resizing (< 0 = automatic).
    stretch_weight: f32,
    /// Computed this frame (padding included).
    width: f32,
    min_x: f32,
    max_x: f32,
    pad_l: f32,
    pad_r: f32,
    content_w: f32,
    content_w_prev: f32,
    header_w: f32,
    enabled: bool,
    user_visible: bool,
    user_visible_init: bool,
    /// Enabled, visible, not DISABLED.
    active: bool,
    /// Active and inside the clip rect.
    visible: bool,
    fixed: bool,
    frozen: bool,
    sort_order: i32,
    sort_dir: SortDirection,
    /// Fit to content on the next layout.
    auto_fit: bool,
}

impl Default for TableColumnState {
    fn default() -> Self {
        TableColumnState {
            name: String::new(),
            flags: TableColumnFlags::NONE,
            init: 0.0,
            user_id: Id::NONE,
            width_request: -1.0,
            stretch_weight: -1.0,
            width: 0.0,
            min_x: 0.0,
            max_x: 0.0,
            pad_l: 0.0,
            pad_r: 0.0,
            content_w: 0.0,
            content_w_prev: 0.0,
            header_w: 0.0,
            enabled: true,
            user_visible: true,
            user_visible_init: false,
            active: true,
            visible: true,
            fixed: false,
            frozen: false,
            sort_order: -1,
            sort_dir: SortDirection::None,
            auto_fit: false,
        }
    }
}

impl TableColumnState {
    fn has(&self, f: TableColumnFlags) -> bool { self.flags.intersects(f) }
}

#[derive(Clone, Debug)]
pub(crate) struct TableState {
    id: Id,
    flags: TableFlags,
    columns_count: i32,
    columns: Vec<TableColumnState>,
    /// Display position -> column index.
    display: Vec<i32>,
    setup_count: i32,
    layout_done: bool,
    outer_window: Option<WinIdx>,
    inner_window: Option<WinIdx>,
    body_child_open: bool,
    wants_child: bool,
    outer_height: f32,
    inner_width: f32,
    outer_rect: Rect,
    /// Horizontal extent of the columns.
    work_rect: Rect,
    total_width: f32,
    frozen_right: f32,
    start_y: f32,
    row: i32,
    column: i32,
    row_y0: f32,
    row_y1: f32,
    row_min_h: f32,
    last_row_end_cursor: f32,
    row_is_header: bool,
    row_flags: TableRowFlags,
    freeze_rows: i32,
    freeze_cols: i32,
    specs: TableSortSpecs,
    saved_item_width: Vec<f32>,
    save_indent: f32,
    /// Carried by IndentEnable columns from row to row.
    row_indent: f32,
    save_cursor_max: Vec2,
    split_outer: bool,
    /// (colour, column) for the current row.
    pending_cell_bg: Vec<(Color, i32)>,
    row_bg0: Color,
    row_bg1: Color,
    has_row_bg0: bool,
    has_row_bg1: bool,
    sort_specs_valid: bool,
    /// GC of tables with changing IDs.
    last_frame: u64,
    /// Body scroll last frame (the header row follows it).
    scroll_x: f32,
    hovered_column: i32,
    hovered_row: i32,
    hovered_row_next: i32,
    resizing_column: i32,
    border_hovered: bool,
    context_column: i32,
    settings_applied: bool,
    settings_dirty: bool,
}

impl Default for TableState {
    fn default() -> Self {
        TableState {
            id: Id::NONE,
            flags: TableFlags::NONE,
            columns_count: 0,
            columns: Vec::new(),
            display: Vec::new(),
            setup_count: 0,
            layout_done: false,
            outer_window: None,
            inner_window: None,
            body_child_open: false,
            wants_child: false,
            outer_height: 0.0,
            inner_width: 0.0,
            outer_rect: Rect::default(),
            work_rect: Rect::default(),
            total_width: 0.0,
            frozen_right: 0.0,
            start_y: 0.0,
            row: -1,
            column: -1,
            row_y0: 0.0,
            row_y1: 0.0,
            row_min_h: 0.0,
            last_row_end_cursor: 0.0,
            row_is_header: false,
            row_flags: TableRowFlags::NONE,
            freeze_rows: 0,
            freeze_cols: 0,
            specs: TableSortSpecs::default(),
            saved_item_width: Vec::new(),
            save_indent: 0.0,
            row_indent: 0.0,
            save_cursor_max: Vec2::ZERO,
            split_outer: false,
            pending_cell_bg: Vec::new(),
            row_bg0: Color(0),
            row_bg1: Color(0),
            has_row_bg0: false,
            has_row_bg1: false,
            sort_specs_valid: false,
            last_frame: 0,
            scroll_x: 0.0,
            hovered_column: -1,
            hovered_row: -1,
            hovered_row_next: -1,
            resizing_column: -1,
            border_hovered: false,
            context_column: -1,
            settings_applied: false,
            settings_dirty: false,
        }
    }
}

impl TableState {
    fn has(&self, f: TableFlags) -> bool { self.flags.intersects(f) }
}

/// Every table of a context (`VgTableContext`).
#[derive(Debug, Default)]
pub(crate) struct TableContext {
    tables: HashMap<u64, TableState>,
    /// Tables being built (moved out of `tables` meanwhile).
    stack: Vec<TableState>,
    /// Loaded from the .ini, not yet applied.
    pending: HashMap<u64, Vec<TableColumnSettings>>,
}

#[inline]
fn max3(a: f32, b: f32, c: f32) -> f32 { maxf(maxf(a, b), c) }

fn table_min_column_width(frame_padding_x: f32) -> f32 { maxf(1.0, frame_padding_x) }

/// Column x positions from an origin; frozen columns get `frozen_shift` (the
/// horizontal scroll) so they stay in view.
fn table_position_columns(t: &mut TableState, origin_x: f32, frozen_shift: f32) {
    let mut x = 0.0f32;
    let mut pos = 0;
    t.frozen_right = origin_x + frozen_shift;
    let scroll_x = t.has(TableFlags::SCROLL_X);
    for k in 0..t.display.len() {
        let ci = t.display[k] as usize;
        let freeze_cols = t.freeze_cols;
        let c = &mut t.columns[ci];
        if !c.active {
            c.min_x = origin_x + x;
            c.max_x = origin_x + x;
            continue;
        }
        c.frozen = pos < freeze_cols && scroll_x;
        let base = origin_x + if c.frozen { frozen_shift } else { 0.0 };
        c.min_x = base + x;
        c.max_x = c.min_x + c.width;
        if c.frozen {
            t.frozen_right = c.max_x;
        }
        x += c.width;
        pos += 1;
    }
    t.total_width = x;
}

fn table_can_sort(t: &TableState, c: &TableColumnState) -> bool { t.has(TableFlags::SORTABLE) && !c.has(TableColumnFlags::NO_SORT) }

fn table_first_direction(c: &TableColumnState) -> SortDirection {
    let no_asc = c.has(TableColumnFlags::NO_SORT_ASCENDING);
    let no_desc = c.has(TableColumnFlags::NO_SORT_DESCENDING);
    if c.has(TableColumnFlags::PREFER_SORT_DESC) && !no_desc {
        return SortDirection::Descending;
    }
    if !no_asc {
        return SortDirection::Ascending;
    }
    if no_desc { SortDirection::None } else { SortDirection::Descending }
}

fn table_next_direction(t: &TableState, c: &TableColumnState) -> SortDirection {
    let a = table_first_direction(c);
    let b = if a == SortDirection::Ascending { SortDirection::Descending } else { SortDirection::Ascending };
    let b_ok = !(if b == SortDirection::Ascending {
        c.has(TableColumnFlags::NO_SORT_ASCENDING)
    } else {
        c.has(TableColumnFlags::NO_SORT_DESCENDING)
    });
    let seq = [a, if b_ok { b } else { SortDirection::None }, SortDirection::None];
    let n = if t.has(TableFlags::SORT_TRISTATE) { if b_ok { 3 } else { 2 } } else if b_ok { 2 } else { 1 };
    if c.sort_dir == SortDirection::None {
        return a;
    }
    for i in 0..n {
        if seq[i] == c.sort_dir {
            return seq[(i + 1) % n];
        }
    }
    a
}

/// One key without SORT_MULTI; at least one key without SORT_TRISTATE.
fn table_sanitize_sort(t: &mut TableState) {
    if !t.has(TableFlags::SORTABLE) {
        return;
    }
    let (mut keys, mut best, mut best_order) = (0, -1i32, i32::MAX);
    for i in 0..t.columns_count as usize {
        let can = table_can_sort(t, &t.columns[i]);
        let c = &mut t.columns[i];
        if c.sort_dir == SortDirection::None || !can {
            c.sort_dir = SortDirection::None;
            c.sort_order = -1;
            continue;
        }
        keys += 1;
        if c.sort_order < best_order {
            best_order = c.sort_order;
            best = i as i32;
        }
    }
    if keys > 1 && !t.has(TableFlags::SORT_MULTI) {
        for i in 0..t.columns_count {
            if i != best {
                t.columns[i as usize].sort_dir = SortDirection::None;
                t.columns[i as usize].sort_order = -1;
            }
        }
        keys = 1;
    }
    if keys == 0 && !t.has(TableFlags::SORT_TRISTATE) {
        for i in 0..t.columns.len() {
            let ok = table_can_sort(t, &t.columns[i]) && table_first_direction(&t.columns[i]) != SortDirection::None;
            if ok {
                let d = table_first_direction(&t.columns[i]);
                t.columns[i].sort_dir = d;
                t.columns[i].sort_order = 0;
                t.specs.dirty = true;
                break;
            }
        }
    }
    // Compact the orders to 0..n-1.
    let mut ord: Vec<(i32, i32)> = (0..t.columns_count)
        .filter(|&i| t.columns[i as usize].sort_dir != SortDirection::None)
        .map(|i| (t.columns[i as usize].sort_order, i))
        .collect();
    ord.sort();
    for (k, &(_, i)) in ord.iter().enumerate() {
        t.columns[i as usize].sort_order = k as i32;
    }
}

fn rebuild_sort_specs(t: &mut TableState) {
    table_sanitize_sort(t);
    let mut specs: Vec<TableColumnSortSpec> = t
        .columns
        .iter()
        .enumerate()
        .filter(|(_, c)| c.sort_dir != SortDirection::None)
        .map(|(i, c)| TableColumnSortSpec { column_index: i as i32, sort_order: c.sort_order, direction: c.sort_dir, column_user_id: c.user_id })
        .collect();
    specs.sort_by_key(|s| s.sort_order);
    t.specs.specs = specs;
    t.sort_specs_valid = true;
}

fn table_click_sort(shift: bool, t: &mut TableState, ci: usize) {
    let append = t.has(TableFlags::SORT_MULTI) && shift;
    let next = table_next_direction(t, &t.columns[ci]);
    if !append {
        for (i, o) in t.columns.iter_mut().enumerate() {
            if i != ci {
                o.sort_dir = SortDirection::None;
                o.sort_order = -1;
            }
        }
    }
    if t.columns[ci].sort_order < 0 {
        let max_order = t.columns.iter().map(|o| o.sort_order).fold(-1, i32::max);
        t.columns[ci].sort_order = max_order + 1;
    }
    t.columns[ci].sort_dir = next;
    if next == SortDirection::None {
        t.columns[ci].sort_order = -1;
    }
    t.specs.dirty = true;
    t.sort_specs_valid = false;
    t.settings_dirty = true;
}

fn sort_dir_code(d: SortDirection) -> u8 {
    match d {
        SortDirection::Descending => 2,
        SortDirection::Ascending => 1,
        SortDirection::None => 0,
    }
}

fn settings_of(t: &TableState) -> Option<Vec<TableColumnSettings>> {
    if t.has(TableFlags::NO_SAVED_SETTINGS) || t.columns.is_empty() {
        return None;
    }
    let mut changed = t.columns.iter().any(|c| c.width_request > 0.0 || c.stretch_weight > 0.0 || !c.user_visible || c.sort_dir != SortDirection::None);
    changed |= t.display.iter().enumerate().any(|(i, &d)| d != i as i32);
    if !changed {
        return None;
    }
    Some(
        t.columns
            .iter()
            .enumerate()
            .map(|(i, c)| TableColumnSettings {
                width: c.width_request,
                weight: c.stretch_weight,
                order: t.display.iter().position(|&d| d == i as i32).map_or(i as i32, |p| p as i32),
                sort_order: c.sort_order,
                sort_dir: sort_dir_code(c.sort_dir),
                visible: c.user_visible,
            })
            .collect(),
    )
}

/// A table that is collected keeps what the user changed (as if loaded from
/// the .ini), so it comes back the same; bounded like the window settings.
fn table_keep_settings(tc_pending: &mut HashMap<u64, Vec<TableColumnSettings>>, key: u64, t: &TableState) {
    if tc_pending.len() >= 256 {
        return;
    }
    if let Some(cs) = settings_of(t) {
        tc_pending.insert(key, cs);
    }
}

fn table_indent_enabled(c: &TableColumnState, ci: i32) -> bool {
    if c.has(TableColumnFlags::INDENT_ENABLE) {
        return true;
    }
    if c.has(TableColumnFlags::INDENT_DISABLE) {
        return false;
    }
    ci == 0
}

fn table_auto_fit(t: &mut TableState, ci: i32) {
    for i in 0..t.columns_count {
        if ci < 0 || i == ci {
            t.columns[i as usize].auto_fit = true;
        }
    }
}

fn table_column_resizable(t: &TableState, ci: i32) -> bool {
    if !t.has(TableFlags::RESIZABLE) {
        return false;
    }
    let c = &t.columns[ci as usize];
    if !c.active || c.has(TableColumnFlags::NO_RESIZE) {
        return false;
    }
    // The last column can only be resized when something can absorb it.
    let mut has_next = false;
    let mut after = false;
    for &di in &t.display {
        if after && t.columns[di as usize].active {
            has_next = true;
            break;
        }
        if di == ci {
            after = true;
        }
    }
    has_next || t.has(TableFlags::SCROLL_X) || c.fixed
}

impl Context {
    fn tctx(&mut self) -> &mut TableContext { self.tables.get_or_insert_with(Box::default) }

    /// True once any table was used (the C++ `ctx.tables` pointer is set).
    pub(crate) fn tables_alive(&self) -> bool { self.tables.is_some() }

    fn table_take(&mut self) -> Option<TableState> { self.tables.as_mut()?.stack.pop() }
    fn table_put(&mut self, t: TableState) { self.tctx().stack.push(t); }

    fn table_layout(&mut self, t: &mut TableState) {
        if t.layout_done {
            return;
        }
        t.layout_done = true;
        while (t.columns.len() as i32) < t.columns_count {
            t.columns.push(TableColumnState::default());
        }
        if t.display.len() as i32 != t.columns_count {
            t.display = (0..t.columns_count).collect();
        }
        // Saved settings (from the .ini) apply once, now that the columns are set up.
        if !t.settings_applied {
            t.settings_applied = true;
            let pend = self.tctx().pending.remove(&t.id.0);
            if let Some(cs) = pend {
                if t.has(TableFlags::NO_SAVED_SETTINGS) {
                    self.tctx().pending.insert(t.id.0, cs);
                } else {
                    let mut orders: Vec<(i32, i32)> = Vec::new();
                    let hideable = t.has(TableFlags::HIDEABLE);
                    for (i, &s) in cs.iter().enumerate().take(t.columns_count as usize) {
                        let c = &mut t.columns[i];
                        if s.width > 0.0 {
                            c.width_request = s.width;
                        }
                        if s.weight > 0.0 {
                            c.stretch_weight = s.weight;
                        }
                        if hideable {
                            c.user_visible = s.visible;
                            c.user_visible_init = true;
                        }
                        if s.sort_order >= 0 && s.sort_dir != 0 {
                            c.sort_order = s.sort_order;
                            c.sort_dir = if s.sort_dir == 2 { SortDirection::Descending } else { SortDirection::Ascending };
                            t.sort_specs_valid = false;
                            t.specs.dirty = true;
                        }
                        orders.push((if s.order >= 0 { s.order } else { i as i32 }, i as i32));
                    }
                    if t.has(TableFlags::REORDERABLE) && orders.len() as i32 == t.columns_count {
                        orders.sort_by_key(|o| o.0); // stable
                        for (i, o) in orders.iter().enumerate() {
                            t.display[i] = o.1;
                        }
                    }
                }
            }
        }

        // Sizing policy of the table; each column may override it.
        let sizing_bits = t.flags.bits()
            & (TableFlags::SIZING_FIXED_FIT | TableFlags::SIZING_FIXED_SAME | TableFlags::SIZING_STRETCH_PROP | TableFlags::SIZING_STRETCH_SAME)
                .bits();
        let sizing = if sizing_bits == 0 {
            if t.has(TableFlags::SCROLL_X) { TableFlags::SIZING_FIXED_FIT } else { TableFlags::SIZING_STRETCH_SAME }
        } else {
            TableFlags::from_bits(sizing_bits)
        };
        let default_fixed = sizing.intersects(TableFlags::SIZING_FIXED_FIT) || sizing.intersects(TableFlags::SIZING_FIXED_SAME);

        // Padding: inner on both sides of every column, outer at the table edges.
        let pad = self.style.cell_padding.x;
        let pad_outer = t.has(TableFlags::PAD_OUTER_X) || (t.has(TableFlags::BORDERS_OUTER_V) && !t.has(TableFlags::NO_PAD_OUTER_X));
        let pad_in = if t.has(TableFlags::NO_PAD_INNER_X) { 0.0 } else { pad };
        let pad_out = if pad_outer { pad } else { 0.0 };
        let (mut first, mut last) = (-1i32, -1i32);
        let hideable = t.has(TableFlags::HIDEABLE);
        for k in 0..t.display.len() {
            let ci = t.display[k];
            let c = &mut t.columns[ci as usize];
            if !c.user_visible_init {
                c.user_visible = !c.has(TableColumnFlags::DEFAULT_HIDE);
                c.user_visible_init = true;
            }
            if !hideable || c.has(TableColumnFlags::NO_HIDE) {
                c.user_visible = c.user_visible || c.has(TableColumnFlags::NO_HIDE);
            }
            c.active = c.enabled && c.user_visible && !c.has(TableColumnFlags::DISABLED);
            if !c.active {
                continue;
            }
            if first < 0 {
                first = ci;
            }
            last = ci;
        }

        let min_w = table_min_column_width(self.style.frame_padding.x);
        let (mut fixed_total, mut weight_total, mut same_w) = (0.0f32, 0.0f32, 0.0f32);
        let mut stretch_count = 0;
        for (i, c) in t.columns.iter_mut().enumerate() {
            if !c.active {
                continue;
            }
            c.pad_l = if i as i32 == first { pad_out } else { pad_in };
            c.pad_r = if i as i32 == last { pad_out } else { pad_in };
            c.fixed = c.has(TableColumnFlags::WIDTH_FIXED) || (default_fixed && !c.has(TableColumnFlags::WIDTH_STRETCH));
            let head = if c.has(TableColumnFlags::NO_HEADER_WIDTH) { 0.0 } else { c.header_w };
            let auto_w = max3(c.content_w_prev, head, min_w);
            if c.auto_fit {
                c.width_request = -1.0;
                c.stretch_weight = -1.0;
                c.auto_fit = false;
                t.settings_dirty = true;
            }
            if c.fixed {
                c.width = if c.width_request > 0.0 { c.width_request } else { (if c.init > 0.0 { c.init } else { auto_w }) + c.pad_l + c.pad_r };
                if c.width_request <= 0.0 && c.init <= 0.0 && sizing.intersects(TableFlags::SIZING_FIXED_SAME) {
                    same_w = maxf(same_w, c.width);
                }
            } else {
                stretch_count += 1;
                let wgt = if c.stretch_weight > 0.0 {
                    c.stretch_weight
                } else if c.init > 0.0 {
                    c.init
                } else if sizing.intersects(TableFlags::SIZING_STRETCH_PROP) {
                    auto_w
                } else {
                    1.0
                };
                c.width = -wgt; // weight, resolved below
                weight_total += wgt;
            }
        }
        for c in t.columns.iter_mut() {
            if !c.active || !c.fixed {
                continue;
            }
            if same_w > 0.0 && c.width_request <= 0.0 && c.init <= 0.0 {
                c.width = same_w;
            }
            c.width = maxf(c.width, min_w + c.pad_l + c.pad_r);
            fixed_total += c.width;
        }

        // Width the columns share.
        let scroll_x = t.has(TableFlags::SCROLL_X);
        let outer_w = t.work_rect.width();
        let mut avail = if scroll_x { maxf(if t.inner_width > 0.0 { t.inner_width } else { outer_w }, fixed_total) } else { outer_w };
        if scroll_x && t.wants_child {
            avail = maxf(avail - if t.outer_height > 0.0 { self.style.scrollbar_size } else { 0.0 }, 1.0);
        }
        // Without SCROLL_X every column stays at least minimally visible.
        if !scroll_x && !t.has(TableFlags::NO_KEEP_COLUMNS_VISIBLE) && fixed_total > avail && fixed_total > 0.0 {
            let reserve = stretch_count as f32 * min_w;
            let k = maxf(0.0, avail - reserve) / fixed_total;
            fixed_total = 0.0;
            for c in t.columns.iter_mut() {
                if !c.active || !c.fixed {
                    continue;
                }
                c.width = maxf(min_w, (c.width * k).floor());
                fixed_total += c.width;
            }
        }
        let remain = maxf(0.0, avail - fixed_total);
        let mut used = 0.0f32;
        let mut any_stretch = false;
        for k in 0..t.display.len() {
            let c = &mut t.columns[t.display[k] as usize];
            if !c.active || c.fixed {
                continue;
            }
            let wgt = -c.width;
            c.width = maxf(min_w + c.pad_l + c.pad_r, if weight_total > 0.0 { (remain * wgt / weight_total).floor() } else { min_w });
            used += c.width;
            any_stretch = true;
        }
        // Give the rounding remainder back (PRECISE_WIDTHS keeps the exact floor).
        if any_stretch && !t.has(TableFlags::PRECISE_WIDTHS) {
            let mut left = remain - used;
            for k in 0..t.display.len() {
                if left < 1.0 {
                    break;
                }
                let c = &mut t.columns[t.display[k] as usize];
                if !c.active || c.fixed {
                    continue;
                }
                c.width += 1.0;
                left -= 1.0;
            }
        }
        // All-fixed table without host extension: the table is as wide as its columns.
        if stretch_count == 0 && t.has(TableFlags::NO_HOST_EXTEND_X) && !scroll_x && !t.has(TableFlags::SCROLL_Y) {
            t.outer_rect.max.x = t.outer_rect.min.x + fixed_total;
            t.work_rect.max.x = t.outer_rect.max.x;
        }
        let origin = t.work_rect.min.x - if scroll_x { t.scroll_x } else { 0.0 };
        let shift = if scroll_x { t.scroll_x } else { 0.0 };
        table_position_columns(t, origin, shift);

        // Hovered column (for HIGHLIGHT_HOVERED_COLUMN and table_get_hovered_column).
        t.hovered_column = -1;
        if let Some(hw) = self.hovered_window {
            let w = self.win(hw);
            let over = Some(hw) == t.outer_window || (w.parent == t.outer_window && w.name.contains("##table_body"));
            if over {
                let mx = self.input.mouse_pos.x;
                if self.input.mouse_pos.y >= t.start_y {
                    for i in 0..t.columns_count as usize {
                        let c = &t.columns[i];
                        if c.active && mx >= c.min_x && mx < c.max_x {
                            t.hovered_column = i as i32;
                            break;
                        }
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // begin / end
    // -----------------------------------------------------------------------

    /// Starts a table of `column_count` columns (1..=512). `outer_size` 0 =
    /// the available width / grows with the rows (negative x = available minus
    /// that much); `inner_width` with SCROLL_X: the width the columns share (0
    /// = the visible width). Call [`Context::end_table`] only when it returns true.
    ///
    /// Uses `flags = TableFlags::NONE`, `outer_size = Vec2::ZERO`, `inner_width = 0.0`; [`begin_table_with`](Self::begin_table_with) takes every argument.
    pub fn begin_table(&mut self, str_id: &str, column_count: i32) -> bool { self.begin_table_with(str_id, column_count, TableFlags::NONE, Vec2::ZERO, 0.0) }
    /// [`begin_table`](Self::begin_table) with every argument.
    ///
    /// Starts a table of `column_count` columns (1..=512). `outer_size` 0 =
    /// the available width / grows with the rows (negative x = available minus
    /// that much); `inner_width` with SCROLL_X: the width the columns share (0
    /// = the visible width). Call [`Context::end_table`] only when it returns true.
    pub fn begin_table_with(&mut self, str_id: &str, column_count: i32, flags: TableFlags, outer_size: Vec2, inner_width: f32) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        if column_count <= 0 || column_count > TABLE_MAX_COLUMNS {
            return false;
        }
        if !outer_size.is_finite() || !inner_width.is_finite() {
            return false;
        }
        let frame = self.frame_count;
        if self.tctx().stack.len() >= 16 {
            debug_assert!(false, "tables nested too deeply");
            return false;
        }
        let id = hash_str(str_id, self.id_seed());
        // Tables whose IDs change every frame would otherwise accumulate
        // forever: drop long-unused ones once the map is big.
        {
            let tc = self.tctx();
            if tc.tables.len() > 128 && frame % 256 == 0 && tc.stack.is_empty() {
                let stale: Vec<u64> = tc.tables.iter().filter(|(_, t)| frame > t.last_frame + STALE_STATE_AGE).map(|(k, _)| *k).collect();
                for k in stale {
                    if let Some(t) = tc.tables.remove(&k) {
                        table_keep_settings(&mut tc.pending, k, &t); // widths / order / sort survive collection
                    }
                }
            }
        }
        // The same table begun twice in one frame (or nested in itself) would share state.
        if self.tctx().stack.iter().any(|t| t.id == id) {
            debug_assert!(false, "table begun inside itself");
            return false;
        }
        let mut t = self.tctx().tables.remove(&id.0).unwrap_or_default();
        if t.columns_count != column_count {
            t = TableState::default();
        }
        t.last_frame = frame;
        t.id = id;
        t.flags = flags;
        t.columns_count = column_count;
        t.setup_count = 0;
        t.layout_done = false;
        t.outer_window = Some(wi);
        t.inner_window = Some(wi);
        t.body_child_open = false;
        t.row = -1;
        t.column = -1;
        t.row_is_header = false;
        t.row_flags = TableRowFlags::NONE;
        t.freeze_rows = 0;
        t.freeze_cols = 0;
        t.row_indent = 0.0;
        t.inner_width = inner_width;
        t.hovered_row = t.hovered_row_next;
        t.hovered_row_next = -1;
        for c in t.columns.iter_mut() {
            c.content_w_prev = c.content_w;
            c.content_w = 0.0;
        }
        let avail = self.get_content_region_avail();
        let width = if outer_size.x > 0.0 { outer_size.x } else { maxf(1.0, avail.x + outer_size.x) };
        let scrolling = flags.intersects(TableFlags::SCROLL_X) || flags.intersects(TableFlags::SCROLL_Y);
        t.wants_child = scrolling;
        t.outer_height = outer_size.y;
        if t.wants_child && t.outer_height <= 0.0 {
            t.outer_height = maxf(avail.y, self.style.font_size * 6.0);
        }
        let w = self.win(wi);
        let cursor = w.cursor;
        t.outer_rect = Rect::new(cursor, Vec2::new(cursor.x + width, cursor.y + maxf(t.outer_height, 0.0)));
        t.work_rect = t.outer_rect;
        t.start_y = cursor.y;
        t.row_y1 = cursor.y;
        t.last_row_end_cursor = cursor.y;
        t.save_indent = w.indent;
        t.save_cursor_max = Vec2::new(w.cursor_max_x, w.cursor_max_y);
        t.split_outer = w.draw_list.channels_count() == 1;
        if t.split_outer {
            let dl = &mut self.win_mut(wi).draw_list;
            dl.channels_split(2);
            dl.channels_set_current(1);
        }
        self.table_put(t);
        self.push_id(str_id);
        true
    }

    fn table_open_body_child(&mut self, t: &mut TableState) {
        if !t.wants_child || t.body_child_open {
            return;
        }
        let Some(ow) = t.outer_window else { return };
        let used = self.win(ow).cursor.y - t.start_y;
        self.win_mut(ow).cursor.x = t.outer_rect.min.x;
        let mut wf = WindowFlags::NONE;
        if t.has(TableFlags::SCROLL_X) {
            wf |= WindowFlags::HORIZONTAL_SCROLLBAR;
        }
        let fs = self.style.font_size;
        let _ = self.begin_child_with("##table_body", Vec2::new(t.outer_rect.width(), maxf(t.outer_height - used, fs)), ChildFlags::NONE, wf);
        t.inner_window = self.current_window;
        t.body_child_open = true;
        // The body has its own (possibly narrower, due to the scrollbar) extent and scroll.
        let Some(iw) = t.inner_window else { return };
        let (icursor, iscroll, icr) = {
            let w = self.win(iw);
            (w.cursor, w.scroll, w.content_region)
        };
        t.work_rect = Rect::from_coords(icursor.x + iscroll.x, icursor.y, icr.max.x, icursor.y);
        table_position_columns(t, icursor.x, iscroll.x);
        if !t.has(TableFlags::SCROLL_X) {
            // Without SCROLL_X the last column ends at the (scrollbar-narrowed) edge.
            for k in (0..t.display.len()).rev() {
                let wr = t.work_rect.max.x;
                let c = &mut t.columns[t.display[k] as usize];
                if c.active {
                    c.max_x = minf(c.max_x, wr);
                    c.width = c.max_x - c.min_x;
                    break;
                }
            }
        }
        t.row_y1 = icursor.y;
        t.last_row_end_cursor = icursor.y;
        let dl = &mut self.win_mut(iw).draw_list;
        dl.channels_split(2);
        dl.channels_set_current(1);
    }

    /// Drags a column's right border to x.
    fn table_resize_column(&mut self, t: &mut TableState, ci: usize, x: f32) {
        let mcw = table_min_column_width(self.style.frame_padding.x);
        let min_w = mcw + t.columns[ci].pad_l + t.columns[ci].pad_r;
        // Next active column in display order.
        let mut n: Option<usize> = None;
        let mut after = false;
        for &di in &t.display {
            if after && t.columns[di as usize].active {
                n = Some(di as usize);
                break;
            }
            if di as usize == ci {
                after = true;
            }
        }
        let mut new_w = maxf(min_w, x - t.columns[ci].min_x);
        if t.columns[ci].fixed {
            if let Some(n) = n {
                if !t.columns[n].fixed && !t.has(TableFlags::SCROLL_X) {
                    let nn = &t.columns[n];
                    new_w = minf(new_w, t.columns[ci].width + nn.width - (mcw + nn.pad_l + nn.pad_r));
                }
            }
            t.columns[ci].width_request = new_w.floor();
        } else if let Some(n) = n {
            // Weights become pixel widths so that moving one border only moves that border.
            for o in t.columns.iter_mut() {
                if o.active && !o.fixed {
                    o.stretch_weight = maxf(1.0, o.width);
                }
            }
            let pair = t.columns[ci].width + t.columns[n].width;
            let n_min = mcw + t.columns[n].pad_l + t.columns[n].pad_r;
            new_w = clampf(new_w, min_w, maxf(min_w, pair - n_min));
            if t.columns[n].fixed {
                t.columns[n].width_request = (pair - new_w).floor();
            } else {
                t.columns[n].stretch_weight = pair - new_w;
            }
            t.columns[ci].stretch_weight = new_w;
        }
        t.settings_dirty = true;
    }

    /// A border handle (thin vertical hit area) for column ci over [y0, y1].
    fn table_border_handle(&mut self, t: &mut TableState, w: WinIdx, ci: usize, y0: f32, y1: f32, tag: &str) {
        let c = &t.columns[ci];
        if !c.active || c.has(TableColumnFlags::NO_RESIZE) || y1 <= y0 {
            return;
        }
        let max_x = c.max_x;
        let hb = Rect::from_coords(max_x - 4.0, y0, max_x + 4.0, y1);
        let rid = hash_str(tag, hash_int(ci as i32, t.id));
        self.set_next_item_allow_overlap();
        self.item_add(rid, hb);
        let (_, rh, rheld) = self.button_behavior(hb, rid, ButtonFlags::NONE);
        if rh && self.input.is_mouse_double_clicked(MouseButton::Left) {
            table_auto_fit(t, ci as i32);
        }
        if rh || rheld {
            self.mouse_cursor = MouseCursor::ResizeEW;
            t.border_hovered = true;
            let col = self.style_color(if rheld { StyleColor::SeparatorActive } else { StyleColor::SeparatorHovered }, 1.0);
            self.win_mut(w).draw_list.add_line_with(Vec2::new(max_x, y0), Vec2::new(max_x, y1), col, 2.0);
        }
        if rheld {
            t.resizing_column = ci as i32;
            let mx = self.input.mouse_pos.x;
            self.table_resize_column(t, ci, mx);
        }
    }

    fn table_context_menu(&mut self, t: &mut TableState) {
        let popup = hash_str("#TableContext", t.id);
        if !self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::Popup, None, None) {
            return;
        }
        let mut any = false;
        if t.has(TableFlags::RESIZABLE) {
            if t.context_column >= 0 {
                let cc = t.context_column;
                let enabled = table_column_resizable(t, cc) || t.columns[cc as usize].fixed;
                if self.menu_item_with("Size column to fit", "", false, enabled) {
                    table_auto_fit(t, cc);
                }
            }
            if self.menu_item("Size all columns to fit") {
                table_auto_fit(t, -1);
            }
            any = true;
        }
        if t.has(TableFlags::REORDERABLE) {
            if self.menu_item("Reset order") {
                t.display = (0..t.columns_count).collect();
                t.settings_dirty = true;
            }
            any = true;
        }
        if t.has(TableFlags::HIDEABLE) {
            if any {
                self.separator();
            }
            let shown = t.columns.iter().filter(|c| c.user_visible && !c.has(TableColumnFlags::DISABLED)).count();
            for i in 0..t.columns_count as usize {
                if t.columns[i].has(TableColumnFlags::DISABLED) {
                    continue;
                }
                self.push_id_int(i as i32);
                // The last visible column cannot be hidden.
                let can_toggle = !(t.columns[i].has(TableColumnFlags::NO_HIDE) || (t.columns[i].user_visible && shown <= 1));
                let mut v = t.columns[i].user_visible;
                let label = if t.columns[i].name.is_empty() { "(unnamed)".to_owned() } else { visible_label(&t.columns[i].name).to_owned() };
                if self.menu_item_toggle(&label, "", &mut v, can_toggle) {
                    t.columns[i].user_visible = v;
                    t.settings_dirty = true;
                }
                self.pop_id();
            }
        }
        self.end_popup();
    }

    /// Ends the table begun by a successful [`Context::begin_table`].
    pub fn end_table(&mut self) {
        let Some(mut t) = self.table_take() else {
            debug_assert!(false, "end_table() without begin_table()");
            return;
        };
        self.table_layout(&mut t);
        if t.row >= 0 || (t.row_is_header && t.column >= 0) {
            self.table_end_row(&mut t);
        }
        let iw = t.inner_window;
        let y_end = t.row_y1;
        let strong = self.style_color(StyleColor::TableBorderStrong, 1.0);
        let light = self.style_color(StyleColor::TableBorderLight, 1.0);
        t.border_hovered = false;

        if let (Some(iw), false) = (iw, t.columns.is_empty()) {
            let (ir, clip) = {
                let w = self.win(iw);
                (w.inner_rect, w.clip_rect)
            };
            let top = if t.body_child_open { ir.min.y } else { t.start_y };
            let bottom = if t.body_child_open { minf(maxf(ir.max.y, y_end), clip.max.y) } else { y_end };
            // Inner vertical borders: in the body unless NO_BORDERS_IN_BODY (or
            // only while resizing with NO_BORDERS_IN_BODY_UNTIL_RESIZE).
            let body_lines = t.has(TableFlags::BORDERS_INNER_V)
                && !t.has(TableFlags::NO_BORDERS_IN_BODY)
                && (!t.has(TableFlags::NO_BORDERS_IN_BODY_UNTIL_RESIZE) || t.resizing_column >= 0);
            let active_count = t.columns.iter().filter(|c| c.active).count();
            let mut seen = 0;
            for &ci in &t.display {
                let c = &t.columns[ci as usize];
                if !c.active {
                    continue;
                }
                seen += 1;
                if seen < active_count && body_lines {
                    self.win_mut(iw).draw_list.add_line(Vec2::new(c.max_x - 0.5, top), Vec2::new(c.max_x - 0.5, bottom), light);
                }
            }
            // Resize handles along the body (the header row has its own).
            t.resizing_column = -1;
            if t.has(TableFlags::RESIZABLE) {
                for ci in 0..t.columns_count {
                    if table_column_resizable(&t, ci) {
                        self.table_border_handle(&mut t, iw, ci as usize, top, bottom, "#rb");
                    }
                }
            }
            if t.has(TableFlags::BORDERS_OUTER_V) {
                let right = minf(t.work_rect.min.x + t.total_width, t.work_rect.max.x);
                let rx = maxf(right, t.work_rect.max.x) - 0.5;
                let dl = &mut self.win_mut(iw).draw_list;
                dl.add_line(Vec2::new(t.work_rect.min.x + 0.5, top), Vec2::new(t.work_rect.min.x + 0.5, y_end), strong);
                dl.add_line(Vec2::new(rx, top), Vec2::new(rx, y_end), strong);
            }
            if t.has(TableFlags::BORDERS_OUTER_H) {
                self.win_mut(iw).draw_list.add_line(Vec2::new(t.work_rect.min.x, y_end - 0.5), Vec2::new(t.work_rect.max.x, y_end - 0.5), strong);
            }
            // Context menu over the body (CONTEXT_MENU_IN_BODY).
            let m = self.input.mouse_pos;
            if t.has(TableFlags::CONTEXT_MENU_IN_BODY)
                && self.hovered_window == Some(iw)
                && self.input.is_mouse_clicked(MouseButton::Right)
                && m.y >= top
                && m.y < y_end
                && m.x >= t.work_rect.min.x
                && m.x < t.work_rect.max.x
            {
                t.context_column = t.hovered_column;
                self.open_popup_ex(hash_str("#TableContext", t.id), false);
            }
        }
        self.table_context_menu(&mut t);

        // Close the body child and advance the outer layout.
        let ow = t.outer_window;
        if let (true, Some(iw)) = (t.body_child_open, iw) {
            let w = self.win_mut(iw);
            t.scroll_x = w.scroll.x;
            // SCROLL_X: the child needs the full column width as content.
            w.cursor_max_x = maxf(w.cursor_max_x, t.work_rect.min.x - w.scroll.x + t.total_width);
            w.draw_list.channels_merge();
        }
        if let (true, Some(ow)) = (t.split_outer, ow) {
            self.win_mut(ow).draw_list.channels_merge();
        }
        if let (true, Some(iw)) = (t.body_child_open, iw) {
            let w = self.win_mut(iw);
            w.cursor.y = y_end;
            w.cursor_max_y = maxf(w.cursor_max_y, y_end);
            w.indent = 0.0;
            w.cell_min_x = -1.0;
            w.cell_max_x = -1.0;
            self.end_child();
        } else if let Some(ow) = ow {
            let w = self.win_mut(ow);
            w.cell_min_x = -1.0;
            w.cell_max_x = -1.0;
            w.indent = t.save_indent;
            w.cursor = Vec2::new(t.outer_rect.min.x, t.start_y);
            w.curr_line_height = 0.0;
            // outer_size.y is a minimum height (NO_HOST_EXTEND_Y: exactly that height).
            let mut h = maxf(y_end - t.start_y, 0.0);
            if t.outer_height > 0.0 {
                h = if t.has(TableFlags::NO_HOST_EXTEND_Y) { t.outer_height } else { maxf(h, t.outer_height) };
            }
            self.item_size(Vec2::new(t.outer_rect.width(), h), -1.0);
        }
        if let Some(ow) = ow {
            let w = self.win_mut(ow);
            w.indent = t.save_indent;
            w.cursor_max_x = maxf(t.save_cursor_max.x, t.outer_rect.max.x);
            self.item_state.last_item_rect = Rect::from_coords(t.outer_rect.min.x, t.start_y, t.outer_rect.max.x, maxf(y_end, t.start_y));
        }
        if t.settings_dirty && !t.has(TableFlags::NO_SAVED_SETTINGS) {
            self.mark_ini_settings_dirty();
            t.settings_dirty = false;
        }
        self.pop_id();
        let key = t.id.0;
        self.tctx().tables.insert(key, t);
    }

    // -----------------------------------------------------------------------
    // Columns setup
    // -----------------------------------------------------------------------

    /// Declares the next column: `init_width_or_weight` is a fixed width or a
    /// stretch weight (0 = automatic); `user_id` is reported in the sort specs.
    ///
    /// Uses `flags = TableColumnFlags::NONE`, `init_width_or_weight = 0.0`, `user_id = Id::NONE`; [`table_setup_column_with`](Self::table_setup_column_with) takes every argument.
    pub fn table_setup_column(&mut self, label: &str) { self.table_setup_column_with(label, TableColumnFlags::NONE, 0.0, Id::NONE) }
    /// [`table_setup_column`](Self::table_setup_column) with every argument.
    ///
    /// Declares the next column: `init_width_or_weight` is a fixed width or a
    /// stretch weight (0 = automatic); `user_id` is reported in the sort specs.
    pub fn table_setup_column_with(&mut self, label: &str, flags: TableColumnFlags, init_width_or_weight: f32, user_id: Id) {
        let Some(t) = self.tables.as_mut().and_then(|tc| tc.stack.last_mut()) else { return };
        if t.setup_count >= t.columns_count {
            return;
        }
        if (t.columns.len() as i32) < t.columns_count {
            t.columns.resize(t.columns_count as usize, TableColumnState::default());
        }
        let sort_specs_valid = t.sort_specs_valid;
        let max_order = t.columns.iter().map(|o| o.sort_order).fold(-1, i32::max);
        let c = &mut t.columns[t.setup_count as usize];
        if c.name != label {
            c.name.clear();
            c.name.push_str(label);
        }
        // Status bits are outputs only.
        let status = TableColumnFlags::IS_ENABLED | TableColumnFlags::IS_VISIBLE | TableColumnFlags::IS_SORTED | TableColumnFlags::IS_HOVERED;
        c.flags = flags.without(status);
        c.init = if init_width_or_weight.is_finite() { maxf(0.0, init_width_or_weight) } else { 0.0 };
        c.user_id = user_id;
        let mut dirty = false;
        if flags.intersects(TableColumnFlags::DEFAULT_SORT) && !sort_specs_valid && c.sort_dir == SortDirection::None {
            c.sort_dir = table_first_direction(c);
            c.sort_order = max_order + 1;
            dirty = true;
        }
        if dirty {
            t.specs.dirty = true;
        }
        t.setup_count += 1;
    }

    /// Keeps the first `cols` columns (with SCROLL_X) and `rows` rows in view.
    pub fn table_setup_scroll_freeze(&mut self, cols: i32, rows: i32) {
        if let Some(t) = self.tables.as_mut().and_then(|tc| tc.stack.last_mut()) {
            t.freeze_cols = cols.clamp(0, t.columns_count);
            t.freeze_rows = rows.clamp(0, 128);
        }
    }

    /// Shows / hides a column by code (`column_n` < 0 = the current one).
    pub fn table_set_column_enabled(&mut self, column_n: i32, enabled: bool) {
        let Some(t) = self.tables.as_mut().and_then(|tc| tc.stack.last_mut()) else { return };
        if (t.columns.len() as i32) < t.columns_count {
            t.columns.resize(t.columns_count as usize, TableColumnState::default());
        }
        let n = if column_n < 0 { t.column } else { column_n };
        if n >= 0 && n < t.columns_count {
            t.columns[n as usize].enabled = enabled;
        }
    }

    // -----------------------------------------------------------------------
    // Rows / cells
    // -----------------------------------------------------------------------

    fn table_end_cell(&mut self, t: &mut TableState) {
        if t.column < 0 {
            return;
        }
        let Some(w) = t.inner_window else { return };
        // The tallest content in the row decides the row height.
        let (clh, sla) = {
            let win = self.win(w);
            (win.curr_line_height, win.same_line_active)
        };
        if clh > 0.0 || sla {
            // item_size() acts on the current window: the inner window is current while cells run.
            self.item_size(Vec2::ZERO, -1.0);
        }
        let cpy = self.style.cell_padding.y;
        let win = self.win(w);
        t.row_y1 = maxf(t.row_y1, win.cursor_max_y + cpy);
        let ci = t.column as usize;
        let (cmx, ind) = (win.cursor_max_x, win.indent);
        let c = &mut t.columns[ci];
        if !t.row_is_header {
            c.content_w = maxf(c.content_w, cmx - (c.min_x + c.pad_l));
        }
        if table_indent_enabled(c, t.column) {
            t.row_indent = ind;
        }
        let win = self.win_mut(w);
        win.draw_list.pop_clip_rect();
        if let Some(r) = win.clip_rect_stack.pop() {
            win.clip_rect = r;
        }
        if t.saved_item_width.pop().is_some() {
            self.item_width_stack.pop();
        }
        t.column = -1;
    }

    fn table_end_row(&mut self, t: &mut TableState) {
        self.table_end_cell(t);
        let Some(w) = t.inner_window else { return };
        t.row_y1 = maxf(t.row_y1, t.row_y0 + t.row_min_h);
        let row_rect = Rect::from_coords(t.work_rect.min.x, t.row_y0, maxf(t.work_rect.max.x, t.work_rect.min.x + t.total_width), t.row_y1);
        let header = t.row_is_header || t.row_flags.intersects(TableRowFlags::HEADERS);
        let header_bg = self.style_color(StyleColor::TableHeaderBg, 1.0);
        let row_bg = self.style_color(if t.row % 2 == 1 { StyleColor::TableRowBgAlt } else { StyleColor::TableRowBg }, 1.0);
        let hover_col = self.style_color(StyleColor::HeaderHovered, 0.6);
        let line_col = self.style_color(if header { StyleColor::TableBorderStrong } else { StyleColor::TableBorderLight }, 1.0);
        let strong = self.style_color(StyleColor::TableBorderStrong, 1.0);
        // Backgrounds go on channel 0, below the cell content.
        let dl = &mut self.win_mut(w).draw_list;
        let split = dl.channels_count() > 1;
        if split {
            dl.channels_set_current(0);
        }
        if header {
            dl.add_rect_filled(row_rect.min, row_rect.max, header_bg);
        } else {
            if t.has_row_bg0 {
                dl.add_rect_filled(row_rect.min, row_rect.max, t.row_bg0);
            } else if t.has(TableFlags::ROW_BG) {
                dl.add_rect_filled(row_rect.min, row_rect.max, row_bg);
            }
            if t.has_row_bg1 {
                dl.add_rect_filled(row_rect.min, row_rect.max, t.row_bg1);
            }
        }
        for &(col, ci) in &t.pending_cell_bg {
            if ci < 0 || ci >= t.columns_count {
                continue;
            }
            let c = &t.columns[ci as usize];
            if c.active {
                dl.add_rect_filled(Vec2::new(c.min_x, t.row_y0), Vec2::new(c.max_x, t.row_y1), col);
            }
        }
        // Hovered column highlight on the header row.
        if header && t.has(TableFlags::HIGHLIGHT_HOVERED_COLUMN) && t.hovered_column >= 0 {
            let c = &t.columns[t.hovered_column as usize];
            dl.add_rect_filled(Vec2::new(c.min_x, t.row_y0), Vec2::new(c.max_x, t.row_y1), hover_col);
        }
        if t.has(TableFlags::BORDERS_INNER_H) || header {
            dl.add_line(Vec2::new(row_rect.min.x, t.row_y1 - 0.5), Vec2::new(row_rect.max.x, t.row_y1 - 0.5), line_col);
        }
        if t.has(TableFlags::BORDERS_OUTER_H) && t.row_y0 <= t.start_y + 0.5 {
            dl.add_line(Vec2::new(row_rect.min.x, t.row_y0 + 0.5), Vec2::new(row_rect.max.x, t.row_y0 + 0.5), strong);
        }
        if split {
            dl.channels_set_current(1);
        }
        // Hovered row (reported next frame by table_get_hovered_row()).
        let m = self.input.mouse_pos;
        if !header && self.hovered_window == Some(w) && m.y >= t.row_y0 && m.y < t.row_y1 && m.x >= row_rect.min.x && m.x < row_rect.max.x {
            t.hovered_row_next = t.row;
        }
        t.pending_cell_bg.clear();
        t.has_row_bg0 = false;
        t.has_row_bg1 = false;
        let win = self.win_mut(w);
        win.cursor = Vec2::new(t.work_rect.min.x, t.row_y1);
        win.cursor_max_y = maxf(win.cursor_max_y, t.row_y1);
        win.curr_line_height = 0.0;
        win.prev_line_height = 0.0;
        t.last_row_end_cursor = t.row_y1;
        win.cell_min_x = -1.0;
        win.cell_max_x = -1.0;
    }

    fn table_next_row_impl(&mut self, t: &mut TableState, row_flags: TableRowFlags, min_row_height: f32) {
        self.table_layout(t);
        let was_header = t.row_is_header;
        if t.row >= 0 || (was_header && t.column >= 0) {
            self.table_end_row(t);
        }
        if was_header || (!t.row_is_header && t.row < 0) {
            self.table_open_body_child(t);
        }
        let Some(w) = t.inner_window else { return };
        // A list clipper may have moved the cursor to skip invisible rows.
        let cy = self.win(w).cursor.y;
        let y = if cy != t.last_row_end_cursor { cy } else { t.row_y1 };
        t.row = if was_header { 0 } else { t.row + 1 };
        if self.table_row_override >= 0 {
            t.row = self.table_row_override;
            self.table_row_override = -1;
        }
        t.row_is_header = false;
        t.row_flags = row_flags;
        t.row_y0 = y;
        t.row_y1 = y;
        t.row_min_h = maxf(if min_row_height.is_finite() { min_row_height } else { 0.0 }, self.style.font_size + self.style.cell_padding.y * 2.0);
        t.column = -1;
    }

    /// Starts a new row (`min_row_height` 0 = one line).
    ///
    /// Uses `row_flags = TableRowFlags::NONE`, `min_row_height = 0.0`; [`table_next_row_with`](Self::table_next_row_with) takes every argument.
    pub fn table_next_row(&mut self) { self.table_next_row_with(TableRowFlags::NONE, 0.0) }
    /// [`table_next_row`](Self::table_next_row) with every argument.
    ///
    /// Starts a new row (`min_row_height` 0 = one line).
    pub fn table_next_row_with(&mut self, row_flags: TableRowFlags, min_row_height: f32) {
        let Some(mut t) = self.table_take() else { return };
        self.table_next_row_impl(&mut t, row_flags, min_row_height);
        self.table_put(t);
    }

    fn table_set_column_index_impl(&mut self, t: &mut TableState, column_n: i32) -> bool {
        if column_n < 0 || column_n >= t.columns_count {
            return false;
        }
        if t.row < 0 && !t.row_is_header {
            self.table_next_row_impl(t, TableRowFlags::NONE, 0.0);
        }
        self.table_end_cell(t);
        let Some(w) = t.inner_window else { return false };
        let pad = self.style.cell_padding;
        let ci = column_n as usize;
        t.column = column_n;
        let (c_min_x, c_max_x, c_pad_l, c_pad_r, c_frozen, c_active) = {
            let c = &t.columns[ci];
            (c.min_x, c.max_x, c.pad_l, c.pad_r, c.frozen, c.active)
        };
        let indent_on = table_indent_enabled(&t.columns[ci], column_n);
        let no_clip = t.has(TableFlags::NO_CLIP) || t.columns[ci].has(TableColumnFlags::NO_CLIP);
        let mut cx0 = if no_clip { t.work_rect.min.x } else { c_min_x };
        let cx1 = if no_clip { maxf(t.work_rect.max.x, t.work_rect.min.x + t.total_width) } else { c_max_x };
        if !c_frozen && t.freeze_cols > 0 {
            cx0 = maxf(cx0, t.frozen_right);
        }
        let row_indent = t.row_indent;
        let row_y0 = t.row_y0;
        let win = self.win_mut(w);
        win.cell_min_x = c_min_x + c_pad_l;
        win.cell_max_x = maxf(win.cell_min_x, c_max_x - c_pad_r);
        win.indent = if indent_on { row_indent } else { 0.0 };
        win.cursor = Vec2::new(win.cell_min_x + win.indent, row_y0 + pad.y);
        win.cursor_max_x = win.cursor.x;
        win.cursor_max_y = maxf(win.cursor_max_y, win.cursor.y);
        win.curr_line_height = 0.0;
        win.prev_line_height = 0.0;
        win.same_line_active = false;
        // Clip to the column (NO_CLIP: to the table); scrolled columns never
        // draw over the frozen ones.
        let clip = Rect::from_coords(cx0, maxf(row_y0, win.clip_rect.min.y - 100000.0), maxf(cx0, cx1), win.clip_rect.max.y + 100000.0);
        win.draw_list.push_clip_rect(clip);
        let old = win.clip_rect;
        win.clip_rect_stack.push(old);
        win.clip_rect = clip.intersect(old);
        let item_w = maxf(1.0, win.cell_max_x - win.cell_min_x - win.indent);
        let visible = c_active && win.clip_rect.max.x > win.clip_rect.min.x;
        let clip_max_y = win.clip_rect.max.y;
        self.item_width_stack.push(item_w);
        t.saved_item_width.push(0.0);
        t.columns[ci].visible = visible;
        visible && row_y0 < clip_max_y + 1.0
    }

    /// Moves to column `column_n` of the current row; true when it is visible.
    pub fn table_set_column_index(&mut self, column_n: i32) -> bool {
        let Some(mut t) = self.table_take() else { return false };
        let r = self.table_set_column_index_impl(&mut t, column_n);
        self.table_put(t);
        r
    }

    /// Moves to the next column (a new row after the last); true when visible.
    pub fn table_next_column(&mut self) -> bool {
        let Some(mut t) = self.table_take() else { return false };
        if t.row < 0 && !t.row_is_header {
            self.table_next_row_impl(&mut t, TableRowFlags::NONE, 0.0);
        }
        let mut next = t.column + 1;
        if next >= t.columns_count {
            self.table_next_row_impl(&mut t, TableRowFlags::NONE, 0.0);
            next = 0;
        }
        let r = self.table_set_column_index_impl(&mut t, next);
        self.table_put(t);
        r
    }

    /// In a table cell: widens the clip rect to the whole row and returns its x
    /// range (SPAN_ALL_COLUMNS). Pair with `table_span_row_pop()` when it returns Some.
    pub(crate) fn table_span_row_push(&mut self) -> Option<(f32, f32)> {
        let t = self.tables.as_ref()?.stack.last()?;
        if t.column < 0 {
            return None;
        }
        let w = t.inner_window?;
        let (x0, x1) = (t.work_rect.min.x, maxf(t.work_rect.max.x, t.work_rect.min.x + t.total_width));
        let win = self.win_mut(w);
        let outer = *win.clip_rect_stack.last()?; // clip before the cell narrowed it
        let clip = Rect::from_coords(x0, win.clip_rect.min.y, x1, win.clip_rect.max.y).intersect(outer);
        win.draw_list.push_clip_rect_with(clip, false);
        let old = win.clip_rect;
        win.clip_rect_stack.push(old);
        win.clip_rect = clip;
        Some((x0, x1))
    }

    pub(crate) fn table_span_row_pop(&mut self) {
        let Some(w) = self.tables.as_ref().and_then(|tc| tc.stack.last()).and_then(|t| t.inner_window) else { return };
        let win = self.win_mut(w);
        if let Some(r) = win.clip_rect_stack.pop() {
            win.draw_list.pop_clip_rect();
            win.clip_rect = r;
        }
    }

    // -----------------------------------------------------------------------
    // Headers
    // -----------------------------------------------------------------------

    fn table_header_impl(&mut self, t: &mut TableState, label: &str) {
        let Some(w) = t.inner_window else { return };
        let ci = t.column as usize;
        let id = hash_str(label, self.id_seed());
        let cell_pad = self.style.cell_padding;
        let fs = self.style.font_size;
        let h = maxf(t.row_min_h, fs + cell_pad.y * 2.0);
        let (c_min_x, c_max_x, c_pad_l, c_pad_r) = (t.columns[ci].min_x, t.columns[ci].max_x, t.columns[ci].pad_l, t.columns[ci].pad_r);
        let cell = Rect::from_coords(c_min_x, t.row_y0, c_max_x, t.row_y0 + h);
        let vis: String = if t.columns[ci].has(TableColumnFlags::NO_HEADER_LABEL) { String::new() } else { visible_label(label).to_owned() };
        let tsz = self.calc_text_size_with(&vis, false, 0.0);
        let sortable = table_can_sort(t, &t.columns[ci]);
        let arrow_w = if sortable { fs * 0.6 + self.style.item_inner_spacing.x } else { 0.0 };
        t.columns[ci].header_w = tsz.x + arrow_w;
        self.item_size(Vec2::new(tsz.x, tsz.y), -1.0);
        self.item_add(id, cell);
        let (pressed, hovered, held) = self.button_behavior(cell, id, ButtonFlags::NONE);
        // Dragging a header past its neighbour's middle swaps them (REORDERABLE).
        let drag_key = hash_str("#hdrag", t.id);
        let id_tag = (id.0 & 0x7FFF_FFFF) as i32;
        let mut dragged = self.state_storage.get_int(drag_key, 0) == id_tag;
        if held && t.has(TableFlags::REORDERABLE) && !t.columns[ci].has(TableColumnFlags::NO_REORDER) && !t.columns[ci].frozen {
            let mx = self.input.mouse_pos.x;
            if let Some(pos) = t.display.iter().position(|&d| d == ci as i32) {
                let movable = |o: &TableColumnState| o.active && !o.has(TableColumnFlags::NO_REORDER) && !o.frozen;
                if mx < c_min_x && pos > 0 {
                    let mut prev = pos - 1;
                    while prev > 0 && !t.columns[t.display[prev] as usize].active {
                        prev -= 1;
                    }
                    let p = &t.columns[t.display[prev] as usize];
                    if p.active && mx < (p.min_x + p.max_x) * 0.5 && movable(p) {
                        t.display.swap(pos, prev);
                        dragged = true;
                        t.settings_dirty = true;
                    }
                } else if mx > c_max_x && pos + 1 < t.display.len() {
                    let mut nxt = pos + 1;
                    while nxt + 1 < t.display.len() && !t.columns[t.display[nxt] as usize].active {
                        nxt += 1;
                    }
                    let n = &t.columns[t.display[nxt] as usize];
                    if n.active && mx > (n.min_x + n.max_x) * 0.5 && movable(n) {
                        t.display.swap(pos, nxt);
                        dragged = true;
                        t.settings_dirty = true;
                    }
                }
            }
            if dragged {
                self.state_storage.set_int(drag_key, id_tag);
            }
        }
        if !held && !pressed {
            if dragged {
                self.state_storage.set_int(drag_key, 0);
            }
            dragged = false;
        }

        let dt = DrawTarget::Window(w);
        let highlight = t.has(TableFlags::HIGHLIGHT_HOVERED_COLUMN) && t.hovered_column == ci as i32;
        if hovered || held || highlight {
            let c = self.style_color(if held { StyleColor::HeaderActive } else { StyleColor::HeaderHovered }, 1.0);
            self.dl(dt).add_rect_filled(cell.min, cell.max, c);
        }
        if !vis.is_empty() {
            let tclip = Rect::from_coords(c_min_x + c_pad_l, cell.min.y, maxf(c_min_x + c_pad_l, c_max_x - c_pad_r - arrow_w), cell.max.y);
            self.render_text_clipped(dt, Vec2::new(tclip.min.x, t.row_y0 + cell_pad.y), tclip.max, &vis, Vec2::ZERO, Some(tclip));
        }
        if sortable && pressed && !dragged {
            let shift = self.input.key_shift();
            table_click_sort(shift, t, ci);
        }
        if dragged && !held {
            self.state_storage.set_int(drag_key, 0);
        }
        if sortable && t.columns[ci].sort_dir != SortDirection::None {
            let a = fs * 0.6;
            let tc = self.style_color(StyleColor::Text, 1.0);
            let dir = if t.columns[ci].sort_dir == SortDirection::Ascending { Dir::Up } else { Dir::Down };
            self.render_arrow(dt, Vec2::new(c_max_x - c_pad_r - a - 1.0, t.row_y0 + cell_pad.y + 1.0), tc, dir, 0.6);
            // With several keys, the key's rank is shown next to the arrow.
            if t.specs.specs_count() > 1 || t.has(TableFlags::SORT_MULTI) {
                let keys = t.columns.iter().filter(|o| o.sort_dir != SortDirection::None).count();
                if keys > 1 {
                    let n = sprintf("%d", &[Arg::I(t.columns[ci].sort_order as i64 + 1)]);
                    let nw = self.calc_text_size_with(&n, false, 0.0).x;
                    let td = self.style_color(StyleColor::TextDisabled, 1.0);
                    self.dl_text(dt, Vec2::new(c_max_x - c_pad_r - a - 2.0 - nw, t.row_y0 + cell_pad.y), td, n.as_bytes(), 0.0);
                }
            }
        }
        // Right-click: the table's context menu for this column.
        if hovered
            && self.input.is_mouse_clicked(MouseButton::Right)
            && (t.has(TableFlags::RESIZABLE) || t.has(TableFlags::REORDERABLE) || t.has(TableFlags::HIDEABLE))
        {
            t.context_column = ci as i32;
            self.open_popup_ex(hash_str("#TableContext", t.id), false);
        }
        // Resize handle on the right border of the header. The header stays the
        // "last item" for get_item_rect_*() / is_item_hovered().
        if table_column_resizable(t, ci as i32) {
            let (last_id, last_rect, last_hovered) = (self.item_state.last_item_id, self.item_state.last_item_rect, self.item_state.last_item_hovered);
            self.table_border_handle(t, w, ci, cell.min.y, cell.max.y, "#rh");
            self.item_state.last_item_id = last_id;
            self.item_state.last_item_rect = last_rect;
            self.item_state.last_item_hovered = last_hovered;
        }
    }

    /// A header cell (sortable, reorderable, with the context menu); outside a
    /// table cell it is plain text.
    pub fn table_header(&mut self, label: &str) {
        let Some(mut t) = self.table_take() else {
            self.text_unformatted(label);
            return;
        };
        if t.column < 0 {
            self.table_put(t);
            self.text_unformatted(label);
            return;
        }
        self.table_header_impl(&mut t, label);
        self.table_put(t);
    }

    /// One header cell per active column, with the names given to `table_setup_column`.
    pub fn table_headers_row(&mut self) {
        let Some(mut t) = self.table_take() else { return };
        self.table_layout(&mut t);
        if t.row >= 0 {
            self.table_end_row(&mut t);
        }
        let Some(w) = t.inner_window else {
            self.table_put(t);
            return;
        };
        t.row_is_header = true;
        t.row_flags = TableRowFlags::HEADERS;
        t.row = -1;
        let cy = self.win(w).cursor.y;
        let y = if cy != t.last_row_end_cursor { cy } else { t.row_y1 };
        t.row_y0 = y;
        t.row_y1 = y;
        t.row_min_h = self.style.font_size + self.style.cell_padding.y * 2.0;
        for i in 0..t.columns_count {
            if !t.columns[i as usize].active {
                continue;
            }
            if !self.table_set_column_index_impl(&mut t, i) {
                continue;
            }
            let name = t.columns[i as usize].name.clone();
            self.push_id_int(i);
            self.table_header_impl(&mut t, if name.is_empty() { "##col" } else { &name });
            self.pop_id();
        }
        self.table_end_row(&mut t);
        t.row_is_header = true; // the next table_next_row() opens the body (and resets the row index)
        t.row = -1;
        if t.specs.dirty || !t.sort_specs_valid {
            rebuild_sort_specs(&mut t);
        }
        self.table_put(t);
    }

    /// Angled headers: labels of ANGLED_HEADER columns drawn rotated in their own row.
    pub fn table_angled_headers_row(&mut self) {
        let Some(mut t) = self.table_take() else { return };
        self.table_layout(&mut t);
        let ang = clampf(self.style.table_angled_headers_angle, -0.8727, 0.8727); // +-50 degrees
        let (ca, sa) = (ang.cos(), ang.sin());
        let mut max_w = 0.0f32;
        let mut any = false;
        for c in &t.columns {
            if !c.active || !c.has(TableColumnFlags::ANGLED_HEADER) {
                continue;
            }
            any = true;
            max_w = maxf(max_w, self.calc_text_size_with(visible_label(&c.name), false, 0.0).x);
        }
        if !any {
            self.table_put(t);
            return;
        }
        let cp = self.style.cell_padding;
        let fs = self.style.font_size;
        let line_h = fs + cp.y * 2.0;
        let row_h = sa.abs() * (max_w + cp.x * 2.0) + ca.abs() * line_h;
        self.table_next_row_impl(&mut t, TableRowFlags::HEADERS, row_h);
        let Some(w) = t.inner_window else {
            self.table_put(t);
            return;
        };
        let align_x = self.style.table_angled_headers_text_align.x;
        let tc = self.style_color(StyleColor::Text, 1.0);
        for i in 0..t.columns_count {
            let iu = i as usize;
            if !t.columns[iu].active || !t.columns[iu].has(TableColumnFlags::ANGLED_HEADER) {
                continue;
            }
            if !self.table_set_column_index_impl(&mut t, i) {
                continue;
            }
            let vis = visible_label(&t.columns[iu].name).to_owned();
            // Rotate the label about the bottom of its cell: emit, then turn the new vertices in place.
            let pivot = Vec2::new(t.columns[iu].min_x + t.columns[iu].width * 0.5, t.row_y0 + row_h - cp.y);
            let tw = self.calc_text_size_with(&vis, false, 0.0).x;
            let off = (max_w - tw) * align_x;
            let v0 = self.win(w).draw_list.vertices().len();
            // Draw unclipped in a temporary full rect.
            self.win_mut(w).draw_list.push_clip_rect_full_screen();
            self.dl_text(DrawTarget::Window(w), Vec2::new(pivot.x + cp.x + off, pivot.y - fs * 0.5), tc, vis.as_bytes(), 0.0);
            let dl = &mut self.win_mut(w).draw_list;
            dl.pop_clip_rect();
            for v in &mut dl.vertices_mut()[v0..] {
                let d = v.pos - pivot;
                v.pos = Vec2::new(pivot.x + d.x * ca + d.y * sa, pivot.y - d.x * sa + d.y * ca);
            }
            t.columns[iu].header_w = maxf(t.columns[iu].header_w, 0.0);
        }
        self.table_end_row(&mut t);
        t.row_is_header = true;
        t.row = -1;
        self.table_put(t);
    }

    // -----------------------------------------------------------------------
    // Sort specs / queries / backgrounds
    // -----------------------------------------------------------------------

    /// The sort keys of a SORTABLE table (sort when `dirty`, then clear it).
    pub fn table_get_sort_specs(&mut self) -> Option<&mut TableSortSpecs> {
        let t = self.tables.as_mut()?.stack.last_mut()?;
        if !t.has(TableFlags::SORTABLE) {
            return None;
        }
        if !t.sort_specs_valid || t.specs.dirty {
            rebuild_sort_specs(t);
        }
        Some(&mut t.specs)
    }

    /// True when the sort keys changed since the data was last sorted.
    pub fn table_needs_sort(&mut self) -> bool { self.table_get_sort_specs().is_some_and(|s| s.dirty) }

    fn cur_table_ref(&self) -> Option<&TableState> { self.tables.as_ref()?.stack.last() }

    pub fn table_get_column_count(&self) -> i32 { self.cur_table_ref().map_or(0, |t| t.columns_count) }
    pub fn table_get_column_index(&self) -> i32 { self.cur_table_ref().map_or(0, |t| t.column) }
    pub fn table_get_row_index(&self) -> i32 { self.cur_table_ref().map_or(0, |t| t.row) }

    /// The column's flags plus its status bits (`column_n` < 0 = current).
    ///
    /// Uses `column_n = -1`; [`table_get_column_flags_with`](Self::table_get_column_flags_with) takes every argument.
    pub fn table_get_column_flags(&self) -> TableColumnFlags { self.table_get_column_flags_with(-1) }
    /// [`table_get_column_flags`](Self::table_get_column_flags) with every argument.
    ///
    /// The column's flags plus its status bits (`column_n` < 0 = current).
    pub fn table_get_column_flags_with(&self, column_n: i32) -> TableColumnFlags {
        let Some(t) = self.cur_table_ref() else { return TableColumnFlags::NONE };
        let n = if column_n < 0 { t.column } else { column_n };
        if n < 0 || n as usize >= t.columns.len() {
            return TableColumnFlags::NONE;
        }
        let c = &t.columns[n as usize];
        let mut f = c.flags;
        if c.active {
            f |= TableColumnFlags::IS_ENABLED;
        }
        if c.active && c.visible {
            f |= TableColumnFlags::IS_VISIBLE;
        }
        if c.sort_dir != SortDirection::None {
            f |= TableColumnFlags::IS_SORTED;
        }
        if t.hovered_column == n {
            f |= TableColumnFlags::IS_HOVERED;
        }
        f
    }

    /// `table_get_column_name` with the default arguments.
    ///
    /// Uses `column_n = -1`; [`table_get_column_name_with`](Self::table_get_column_name_with) takes every argument.
    pub fn table_get_column_name(&self) -> &str { self.table_get_column_name_with(-1) }
    /// [`table_get_column_name`](Self::table_get_column_name) with every argument.
    pub fn table_get_column_name_with(&self, column_n: i32) -> &str {
        let Some(t) = self.cur_table_ref() else { return "" };
        let n = if column_n < 0 { t.column } else { column_n };
        if n < 0 || n as usize >= t.columns.len() {
            return "";
        }
        &t.columns[n as usize].name
    }

    pub fn table_get_hovered_column(&self) -> i32 { self.cur_table_ref().map_or(-1, |t| t.hovered_column) }
    pub fn table_get_hovered_row(&self) -> i32 { self.cur_table_ref().map_or(-1, |t| t.hovered_row) }

    /// Row / cell background colours (`column_n` < 0 = the current column).
    ///
    /// Uses `column_n = -1`; [`table_set_bg_color_with`](Self::table_set_bg_color_with) takes every argument.
    pub fn table_set_bg_color(&mut self, target: TableBgTarget, color: Color) { self.table_set_bg_color_with(target, color, -1) }
    /// [`table_set_bg_color`](Self::table_set_bg_color) with every argument.
    ///
    /// Row / cell background colours (`column_n` < 0 = the current column).
    pub fn table_set_bg_color_with(&mut self, target: TableBgTarget, color: Color, column_n: i32) {
        let Some(t) = self.tables.as_mut().and_then(|tc| tc.stack.last_mut()) else { return };
        match target {
            TableBgTarget::RowBg0 => {
                t.row_bg0 = color;
                t.has_row_bg0 = color.a() > 0;
            }
            TableBgTarget::RowBg1 => {
                t.row_bg1 = color;
                t.has_row_bg1 = color.a() > 0;
            }
            TableBgTarget::CellBg => {
                let ci = if column_n < 0 { t.column } else { column_n };
                if ci >= 0 && ci < t.columns_count && t.pending_cell_bg.len() < 4096 {
                    t.pending_cell_bg.push((color, ci));
                }
            }
            TableBgTarget::None => {}
        }
    }

    /// Older integer form: 0 / 1 = row colour, 2 = row overlay, 3 (or anything else) = cell.
    pub fn table_set_bg_color_i(&mut self, target: i32, color: Color, column_n: i32) {
        let t = if target <= 1 { TableBgTarget::RowBg0 } else if target == 2 { TableBgTarget::RowBg1 } else { TableBgTarget::CellBg };
        self.table_set_bg_color_with(t, color, column_n);
    }

    // -----------------------------------------------------------------------
    // .ini: [Table][0xID,columns]  Column N Width=.. Weight=.. Visible=.. Order=.. Sort=..
    // -----------------------------------------------------------------------

    /// Appends the `[Table]` sections (tables in id order, then loaded but unused ones).
    pub(crate) fn tables_save_settings(&self, out: &mut String) {
        let Some(tc) = self.tables.as_ref() else { return };
        let mut keys: Vec<&u64> = tc.tables.keys().collect();
        keys.sort();
        let col_line = |i: usize, s: &TableColumnSettings| -> String {
            sprintf(
                "Column %d Width=%d Weight=%.4f Visible=%d Order=%d Sort=%d%c\n",
                &[
                    Arg::I(i as i64),
                    Arg::I(s.width as i32 as i64),
                    Arg::F(s.weight as f64),
                    Arg::I(s.visible as i64),
                    Arg::I(s.order as i64),
                    Arg::I(s.sort_order as i64),
                    Arg::I(match s.sort_dir {
                        2 => 'v' as i64,
                        1 => '^' as i64,
                        _ => '-' as i64,
                    }),
                ],
            )
        };
        for key in keys {
            let t = &tc.tables[key];
            let Some(cs) = settings_of(t) else { continue };
            out.push_str(&sprintf("[Table][0x%016llX,%d]\n", &[Arg::U(*key), Arg::I(t.columns_count as i64)]));
            for (i, s) in cs.iter().enumerate() {
                out.push_str(&col_line(i, s));
            }
            out.push('\n');
        }
        // Loaded but unused tables keep their settings.
        let mut pend: Vec<(&u64, &Vec<TableColumnSettings>)> = tc.pending.iter().filter(|(k, _)| !tc.tables.contains_key(k)).collect();
        pend.sort_by_key(|p| *p.0);
        for (key, cols) in pend {
            out.push_str(&sprintf("[Table][0x%016llX,%d]\n", &[Arg::U(*key), Arg::I(cols.len() as i64)]));
            for (i, s) in cols.iter().enumerate() {
                out.push_str(&col_line(i, s));
            }
            out.push('\n');
        }
    }

    /// One line of a `[Table][section]` (section = what follows "[Table][" up to "]").
    pub(crate) fn tables_load_settings_line(&mut self, section: &str, line: &str) {
        let Some(hex) = section.strip_prefix("0x").or_else(|| section.strip_prefix("0X")) else { return };
        let Some(comma) = hex.find(',') else { return };
        let Ok(key) = u64::from_str_radix(&hex[..comma], 16) else { return };
        let Some(count) = crate::core::number_format::from_chars_int(&hex[comma + 1..]).and_then(|v| i32::try_from(v).ok()) else { return };
        if !hex[comma + 1..].bytes().all(|b| b.is_ascii_digit() || b == b'-') || count <= 0 || count > TABLE_MAX_COLUMNS {
            return;
        }
        let Some(rest) = line.strip_prefix("Column ") else { return };
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit() || *b == b'-').count();
        let Some(n) = crate::core::number_format::from_chars_int(&rest[..digits]).and_then(|v| i32::try_from(v).ok()) else { return };
        if n < 0 || n >= count {
            return;
        }
        let cols = self.tctx().pending.entry(key).or_default();
        if (cols.len() as i32) < count {
            cols.resize(count as usize, TableColumnSettings::default());
        }
        let s = &mut cols[n as usize];
        for tok in rest[digits..].split(' ').filter(|t| !t.is_empty()) {
            let Some(eq) = tok.find('=') else { continue };
            let (k, v) = (&tok[..eq], &tok[eq + 1..]);
            match k {
                "Width" => {
                    if let Some(x) = crate::core::number_format::from_chars_int(v).and_then(|x| i32::try_from(x).ok()) {
                        s.width = x.clamp(-1, 100_000) as f32;
                    }
                }
                "Weight" => {
                    use crate::core::number_format::Scalar;
                    if let Some(x) = f32::from_chars(v) {
                        if x.is_finite() {
                            s.weight = clampf(x, -1.0, 1.0e6);
                        }
                    }
                }
                "Visible" => s.visible = v != "0",
                "Order" => {
                    if let Some(x) = crate::core::number_format::from_chars_int(v).and_then(|x| i32::try_from(x).ok()) {
                        s.order = x.clamp(-1, TABLE_MAX_COLUMNS);
                    }
                }
                "Sort" => {
                    let nd = v.bytes().take_while(|b| b.is_ascii_digit() || *b == b'-').count();
                    if let Some(x) = crate::core::number_format::from_chars_int(&v[..nd]).and_then(|x| i32::try_from(x).ok()) {
                        if nd < v.len() {
                            s.sort_order = x.clamp(-1, TABLE_MAX_COLUMNS);
                            s.sort_dir = match v.as_bytes()[nd] {
                                b'v' => 2,
                                b'^' => 1,
                                _ => 0,
                            };
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::flags::Cond;
    use crate::core::input_types::Event;

    fn run(ctx: &mut Context, events: &[Event], f: &mut dyn FnMut(&mut Context)) {
        ctx.feed_events(events);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 300.0));
        if ctx.begin("T") {
            f(ctx);
        }
        ctx.end();
        ctx.render();
    }

    #[test]
    fn layout_rows_and_sorting() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut header_rect = Rect::default();
        let mut cells: Vec<Rect> = Vec::new();
        let mut specs: Option<TableSortSpecs> = None;
        let body = |c: &mut Context, header_rect: &mut Rect, cells: &mut Vec<Rect>, specs: &mut Option<TableSortSpecs>| {
            if c.begin_table_with("tbl", 3, TableFlags::BORDERS | TableFlags::ROW_BG | TableFlags::SORTABLE | TableFlags::RESIZABLE, Vec2::ZERO, 0.0) {
                c.table_setup_column_with("Name", TableColumnFlags::WIDTH_STRETCH, 0.0, Id(1));
                c.table_setup_column_with("Size", TableColumnFlags::WIDTH_FIXED, 80.0, Id(2));
                c.table_setup_column_with("Kind", TableColumnFlags::NONE, 0.0, Id(3));
                c.table_headers_row();
                *header_rect = c.item_state.last_item_rect;
                *specs = c.table_get_sort_specs().cloned();
                cells.clear();
                for r in 0..3 {
                    c.table_next_row();
                    for col in 0..3 {
                        assert!(c.table_next_column());
                        c.text(format!("{r},{col}"));
                        cells.push(c.item_state.last_item_rect);
                    }
                }
                assert_eq!(c.table_get_row_index(), 2);
                assert_eq!(c.table_get_column_count(), 3);
                c.end_table();
            }
        };
        run(&mut ctx, &[], &mut |c| body(c, &mut header_rect, &mut cells, &mut specs));
        run(&mut ctx, &[], &mut |c| body(c, &mut header_rect, &mut cells, &mut specs));
        // Column 1 is 80 + padding wide; the stretch columns share the rest.
        let x0 = cells[0].min.x;
        let x1 = cells[1].min.x;
        let x2 = cells[2].min.x;
        assert!(x1 > x0 && x2 > x1);
        let pad = ctx.style.cell_padding.x;
        assert!((x2 - x1 - (80.0 + 2.0 * pad)).abs() < 1.01, "fixed column width {}", x2 - x1);
        // Rows go down.
        assert!(cells[3].min.y > cells[0].min.y);
        // A sortable table always has one key (first column ascending).
        let s = specs.clone().expect("sort specs");
        assert_eq!(s.specs.len(), 1);
        assert_eq!(s.specs[0].column_index, 0);
        assert_eq!(s.specs[0].direction, SortDirection::Ascending);
        // Click the "Size" header: it becomes the sort key.
        let p = Vec2::new(x1 + 5.0, header_rect.min.y + 3.0);
        run(&mut ctx, &[Event::make_mouse_move(p.x, p.y), Event::make_mouse_button(MouseButton::Left, true)], &mut |c| {
            body(c, &mut header_rect, &mut cells, &mut specs)
        });
        run(&mut ctx, &[Event::make_mouse_button(MouseButton::Left, false)], &mut |c| body(c, &mut header_rect, &mut cells, &mut specs));
        run(&mut ctx, &[], &mut |c| body(c, &mut header_rect, &mut cells, &mut specs));
        let s = specs.clone().expect("sort specs");
        assert_eq!(s.specs[0].column_user_id, Id(2), "{s:?}");
        // The change is remembered in the .ini text and reloads.
        let ini = ctx.save_ini_settings_to_memory();
        assert!(ini.contains("[Table][0x"), "{ini}");
        assert!(ini.contains("Sort=0^"), "{ini}");
        let mut ctx2 = Context::new();
        ctx2.load_ini_settings_from_memory(&ini);
        let key = hash_str("tbl", hash_str("T", Id::NONE)).0;
        assert_eq!(ctx2.tables.as_ref().unwrap().pending[&key][1].sort_dir, 1);
    }

    #[test]
    fn ini_lines_are_validated() {
        let mut ctx = Context::new();
        ctx.tables_load_settings_line("0x00000000000000AB,2", "Column 1 Width=50 Weight=-1.0000 Visible=0 Order=0 Sort=-1-");
        ctx.tables_load_settings_line("0x00000000000000AB,2", "Column 9 Width=50");
        ctx.tables_load_settings_line("nothex,2", "Column 0 Width=50");
        ctx.tables_load_settings_line("0xAB,9999", "Column 0 Width=50");
        let p = &ctx.tables.as_ref().unwrap().pending;
        assert_eq!(p.len(), 1);
        let cols = &p[&0xAB];
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[1].width, 50.0);
        assert!(!cols[1].visible);
        assert_eq!(cols[1].order, 0);
    }
}
