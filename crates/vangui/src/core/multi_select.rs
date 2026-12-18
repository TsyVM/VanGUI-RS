//! Multi-select: click, Ctrl+click toggle, Shift+click range, Ctrl+A,
//! keyboard navigation, box-select, Escape / click-in-void to clear (port of
//! `src/core/vg_multi_select.vg`).
//!
//! ```ignore
//! let mut sel = SelectionStorage::default();              // your selection
//! let io = ctx.begin_multi_select_with(MultiSelectFlags::BOX_SELECT_1D, sel.size(), count).clone();
//! sel.apply_requests(&io, count);
//! for i in 0..count {
//!     ctx.set_next_item_selection_user_data(i as i64);
//!     ctx.selectable_with(names[i], sel.contains(i as i64), SelectableFlags::NONE, Vec2::ZERO);
//! }
//! let io = ctx.end_multi_select().clone();
//! sel.apply_requests(&io, count);
//! ```

use std::collections::HashSet;

use crate::core::context::Context;
use crate::core::input_types::{Key, MouseButton};
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Id, Rect, Vec2};
use crate::vg_flags;

vg_flags! {
    /// Multi-select behaviour (`VgMultiSelectFlags`).
    pub struct MultiSelectFlags: u32 {
        const NONE = 0;
        /// One item at a time (Ctrl / Shift / Ctrl+A / box off).
        const SINGLE_SELECT = 1 << 0;
        /// No Ctrl+A.
        const NO_SELECT_ALL = 1 << 1;
        /// No Shift+click ranges.
        const NO_RANGE_SELECT = 1 << 2;
        /// Keyboard focus moving does not select.
        const NO_AUTO_SELECT = 1 << 3;
        /// A click toggles the item, others stay (checkbox lists).
        const NO_AUTO_CLEAR = 1 << 4;
        /// Clicking a selected item keeps the others (drag them together).
        const NO_AUTO_CLEAR_ON_RESELECT = 1 << 5;
        /// Drag in the void to select rows.
        const BOX_SELECT_1D = 1 << 6;
        /// Drag a free rectangle (grids).
        const BOX_SELECT_2D = 1 << 7;
        /// The box does not scroll the window at its edges.
        const BOX_SELECT_NO_SCROLL = 1 << 8;
        const CLEAR_ON_ESCAPE = 1 << 9;
        /// Clicking where there is no item clears.
        const CLEAR_ON_CLICK_VOID = 1 << 10;
        /// Void clicks / box anywhere in the window (default).
        const SCOPE_WINDOW = 1 << 11;
        /// ...only inside the area the items cover.
        const SCOPE_RECT = 1 << 12;
        /// Press selects an unselected item, release a selected one (default).
        const SELECT_ON_AUTO = 1 << 13;
        /// Always on press.
        const SELECT_ON_CLICK_ALWAYS = 1 << 14;
        /// Always on release.
        const SELECT_ON_CLICK_RELEASE = 1 << 15;
        /// Left / Right wrap to the previous / next line.
        const NAV_WRAP_X = 1 << 16;
        /// Right-click does not select (default: it does, for context menus).
        const NO_SELECT_ON_RIGHT_CLICK = 1 << 17;
    }
}

/// Kind of a selection change (`VgSelectionRequestType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectionRequestType {
    #[default]
    None,
    SetAll,
    SetRange,
}

/// One selection change: `SetAll` (selected = select everything / clear) or
/// `SetRange` (items `range_first_item..=range_last_item` become `selected`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRequest {
    pub kind: SelectionRequestType,
    pub selected: bool,
    /// +1: first -> last was the click order, -1: reversed.
    pub range_direction: i8,
    pub range_first_item: i64,
    pub range_last_item: i64,
}

/// What a multi-select scope asks the application to change (`VgMultiSelectIO`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiSelectIO {
    /// Apply in order ([`SelectionStorage`] does).
    pub requests: Vec<SelectionRequest>,
    pub items_count: i32,
    /// Item keyboard focus is on (when it moved this frame).
    pub nav_id_item: i64,
    pub nav_id_selected: bool,
    pub range_src_reset: bool,
    // The same requests, flattened (the last range only):
    pub range_src_item_set: bool,
    pub range_src_item: i64,
    pub request_clear: bool,
    pub request_select_all: bool,
    pub request_set_range: bool,
    pub range_first_item: i64,
    pub range_last_item: i64,
    pub range_selected: bool,
}

impl Default for MultiSelectIO {
    fn default() -> Self {
        MultiSelectIO {
            requests: Vec::new(),
            items_count: -1,
            nav_id_item: -1,
            nav_id_selected: false,
            range_src_reset: false,
            range_src_item_set: false,
            range_src_item: -1,
            request_clear: false,
            request_select_all: false,
            request_set_range: false,
            range_first_item: -1,
            range_last_item: -1,
            range_selected: false,
        }
    }
}

/// A scope never needs more; protects against runaway growth.
const MAX_REQUESTS: usize = 64;

fn push_request(io: &mut MultiSelectIO, kind: SelectionRequestType, selected: bool, first: i64, last: i64) {
    if io.requests.len() >= MAX_REQUESTS {
        return;
    }
    io.requests.push(SelectionRequest {
        kind,
        selected,
        range_direction: if first <= last { 1 } else { -1 },
        range_first_item: first.min(last),
        range_last_item: first.max(last),
    });
    // Older flat fields describe the same requests.
    if kind == SelectionRequestType::SetAll {
        if selected {
            io.request_select_all = true;
        } else {
            io.request_clear = true;
        }
    } else {
        io.request_set_range = true;
        io.range_first_item = first.min(last);
        io.range_last_item = first.max(last);
        io.range_selected = selected;
    }
}

fn clear_requests(io: &mut MultiSelectIO) {
    io.requests.clear();
    io.request_clear = false;
    io.request_select_all = false;
    io.request_set_range = false;
    io.range_first_item = -1;
    io.range_last_item = -1;
}

/// A ready-made selection container that applies [`MultiSelectIO`] requests
/// (`VgSelectionStorage`).
#[derive(Clone, Debug, Default)]
pub struct SelectionStorage {
    items: HashSet<i64>,
}

impl SelectionStorage {
    pub fn contains(&self, index: i64) -> bool { self.items.contains(&index) }
    pub fn size(&self) -> i32 { self.items.len() as i32 }
    pub fn clear(&mut self) { self.items.clear(); }
    pub fn set(&mut self, index: i64, selected: bool) {
        if selected {
            self.items.insert(index);
        } else {
            self.items.remove(&index);
        }
    }
    pub fn set_item_selected(&mut self, index: i64, selected: bool) { self.set(index, selected); }
    /// The selection, smallest index first.
    pub fn sorted(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self.items.iter().copied().collect();
        v.sort_unstable();
        v
    }
    /// Iterates the selection in order: start with `*it = 0`; false at the end.
    pub fn get_next_selected_item(&self, it: &mut usize, out_index: &mut i64) -> bool {
        let sorted = self.sorted();
        if *it >= sorted.len() {
            return false;
        }
        *out_index = sorted[*it];
        *it += 1;
        true
    }
    pub fn swap(&mut self, other: &mut SelectionStorage) { core::mem::swap(&mut self.items, &mut other.items); }

    /// Applies a scope's requests for a list of `items_count` items.
    pub fn apply_requests(&mut self, io: &MultiSelectIO, items_count: i32) {
        let count = items_count.max(0) as i64;
        if !io.requests.is_empty() {
            for r in &io.requests {
                match r.kind {
                    SelectionRequestType::SetAll => {
                        self.items.clear();
                        if r.selected {
                            self.items.extend(0..count);
                        }
                    }
                    SelectionRequestType::SetRange => {
                        let a = r.range_first_item.max(0);
                        let b = r.range_last_item.min(count - 1);
                        for i in a..=b {
                            self.set(i, r.selected);
                        }
                    }
                    SelectionRequestType::None => {}
                }
            }
            return;
        }
        // Requests filled in by hand through the flat fields.
        if io.request_clear {
            self.items.clear();
        }
        if io.request_select_all {
            self.items.extend(0..count);
        }
        if io.request_set_range && io.range_first_item >= 0 {
            let mut i = io.range_first_item;
            while i <= io.range_last_item && i < count {
                self.set(i, io.range_selected);
                i += 1;
            }
        }
    }
}

impl Context {
    fn scope_rect(&self) -> Rect {
        let Some(wi) = self.current_window else { return Rect::default() };
        let w = self.win(wi);
        if self.multi_select_flags.intersects(MultiSelectFlags::SCOPE_RECT) {
            let m = self.multi_select_scope_min;
            return Rect::new(m, Vec2::new(maxf(w.cursor_max_x, m.x), maxf(w.cursor_max_y, m.y)));
        }
        w.inner_rect
    }

    /// Opens a multi-select scope; returns the requests to apply now (Ctrl+A,
    /// Escape). `selection_size` / `items_count` -1 = unknown.
    ///
    /// Uses `selection_size = -1`, `items_count = -1`; [`begin_multi_select_with`](Self::begin_multi_select_with) takes every argument.
    pub fn begin_multi_select(&mut self, flags: MultiSelectFlags) -> &MultiSelectIO { self.begin_multi_select_with(flags, -1, -1) }
    /// [`begin_multi_select`](Self::begin_multi_select) with every argument.
    ///
    /// Opens a multi-select scope; returns the requests to apply now (Ctrl+A,
    /// Escape). `selection_size` / `items_count` -1 = unknown.
    pub fn begin_multi_select_with(&mut self, mut flags: MultiSelectFlags, selection_size: i32, items_count: i32) -> &MultiSelectIO {
        clear_requests(&mut self.multi_select_io);
        if flags.intersects(MultiSelectFlags::SINGLE_SELECT) {
            flags = flags | MultiSelectFlags::NO_SELECT_ALL | MultiSelectFlags::NO_RANGE_SELECT;
        }
        self.multi_select_flags = flags;
        self.multi_select_active = true;
        self.multi_select_any_hovered = false;
        let w = self.current_window;
        self.multi_select_scope_min = w.map_or(Vec2::ZERO, |wi| self.win(wi).cursor);
        self.multi_select_io.items_count = items_count;
        self.multi_select_io.range_src_item = self.multi_select_range_src;
        self.multi_select_io.range_src_item_set = self.multi_select_range_src >= 0;
        self.multi_select_io.nav_id_item = -1;
        self.multi_select_io.nav_id_selected = false;
        if flags.intersects(MultiSelectFlags::NAV_WRAP_X) {
            self.nav_wrap_x_until = self.frame_count + 1;
        }
        let scope_hovered = w.is_some_and(|wi| self.hovered_root == self.win(wi).root);
        // Ctrl+A selects everything.
        if scope_hovered
            && !flags.intersects(MultiSelectFlags::NO_SELECT_ALL)
            && self.input.key_ctrl()
            && self.input.is_key_pressed(Key::A)
            && self.focus_id == Id::NONE
        {
            push_request(&mut self.multi_select_io, SelectionRequestType::SetAll, true, 0, (items_count - 1).max(0) as i64);
        }
        // Escape clears.
        if scope_hovered
            && flags.intersects(MultiSelectFlags::CLEAR_ON_ESCAPE)
            && self.input.is_key_pressed(Key::Escape)
            && self.focus_id == Id::NONE
            && selection_size != 0
        {
            push_request(&mut self.multi_select_io, SelectionRequestType::SetAll, false, 0, 0);
        }
        // Box-select: the drag started last frame in the void; requests come from items.
        if self.box_select_active {
            if !self.input.is_mouse_down(MouseButton::Left) || self.box_select_window != w {
                self.box_select_active = false;
            } else {
                let (s, m) = (self.box_select_start, self.input.mouse_pos);
                self.box_select_rect = Rect::from_coords(minf(s.x, m.x), minf(s.y, m.y), maxf(s.x, m.x), maxf(s.y, m.y));
                if let Some(wi) = w {
                    if flags.intersects(MultiSelectFlags::BOX_SELECT_1D) {
                        // Whole rows.
                        let ir = self.win(wi).inner_rect;
                        self.box_select_rect.min.x = ir.min.x;
                        self.box_select_rect.max.x = ir.max.x;
                    }
                    // Scroll when the box reaches the window edge.
                    if !flags.intersects(MultiSelectFlags::BOX_SELECT_NO_SCROLL) {
                        let my = self.input.mouse_pos.y;
                        let edge = self.style.font_size;
                        let step = self.style.font_size * 20.0 * self.delta_time;
                        let ir = self.win(wi).inner_rect;
                        if my < ir.min.y + edge {
                            let y = self.get_scroll_y() - step;
                            self.set_scroll_y(y);
                        } else if my > ir.max.y - edge {
                            let y = self.get_scroll_y() + step;
                            self.set_scroll_y(y);
                        }
                    }
                }
            }
        }
        &self.multi_select_io
    }

    /// Closes the scope; returns the requests to apply (void clicks, box start).
    pub fn end_multi_select(&mut self) -> &MultiSelectIO {
        let flags = self.multi_select_flags;
        if let (true, Some(wi)) = (self.multi_select_active, self.current_window) {
            let scope = self.scope_rect();
            let in_scope = self.hovered_window == Some(wi) && scope.contains(self.input.mouse_pos);
            let void_click = in_scope
                && !self.multi_select_any_hovered
                && self.input.is_mouse_clicked(MouseButton::Left)
                && self.item_state.hovered_id == Id::NONE
                && self.item_state.active_id == Id::NONE;
            let boxed = flags.intersects(MultiSelectFlags::BOX_SELECT_1D) || flags.intersects(MultiSelectFlags::BOX_SELECT_2D);
            if void_click && boxed && !flags.intersects(MultiSelectFlags::SINGLE_SELECT) {
                self.box_select_active = true;
                self.box_select_window = Some(wi);
                self.box_select_start = self.input.mouse_pos;
                self.box_select_rect = Rect::new(self.input.mouse_pos, self.input.mouse_pos);
                self.box_select_ctrl = self.input.key_ctrl() || self.input.key_shift();
                if !self.box_select_ctrl {
                    push_request(&mut self.multi_select_io, SelectionRequestType::SetAll, false, 0, 0);
                }
            } else if void_click && flags.intersects(MultiSelectFlags::CLEAR_ON_CLICK_VOID) {
                push_request(&mut self.multi_select_io, SelectionRequestType::SetAll, false, 0, 0);
            }
            if self.box_select_active && self.box_select_window == Some(wi) {
                let r = self.box_select_rect;
                let fill = self.style_color(StyleColor::SeparatorHovered, 0.3);
                let border = self.style_color(StyleColor::SeparatorHovered, 1.0);
                let dl = &mut self.win_mut(wi).draw_list;
                dl.add_rect_filled(r.min, r.max, fill);
                dl.add_rect(r.min, r.max, border);
            }
        }
        self.multi_select_active = false;
        self.next_item_selection_user_data = -1;
        &self.multi_select_io
    }

    /// The index the next selectable / tree node reports to the scope.
    pub fn set_next_item_selection_user_data(&mut self, selection_user_data: i64) {
        self.next_item_selection_user_data = selection_user_data;
    }

    /// Called by selectables / tree nodes with selection data: decides whether
    /// this frame's input selects the item and emits the requests. True when
    /// the item's selection changed.
    pub(crate) fn multi_select_item(&mut self, idx: i64, selected: bool, bb: Rect, hovered: bool, pressed_on_release: bool) -> bool {
        if !self.multi_select_active || idx < 0 {
            return false;
        }
        let flags = self.multi_select_flags;
        if hovered {
            self.multi_select_any_hovered = true;
        }
        let ctrl = self.input.key_ctrl() && !flags.intersects(MultiSelectFlags::SINGLE_SELECT);
        let shift = self.input.key_shift() && !flags.intersects(MultiSelectFlags::NO_RANGE_SELECT);

        // Box-select: items inside the box are selected, the rest (of a fresh box) unselected.
        if self.box_select_active && self.box_select_window == self.current_window && self.frame_count > 0 {
            let r = self.box_select_rect;
            let inside = r.max.x - r.min.x > 1.0
                && r.max.y - r.min.y > 1.0
                && bb.min.x < r.max.x
                && bb.max.x > r.min.x
                && bb.min.y < r.max.y
                && bb.max.y > r.min.y;
            if inside != selected && (inside || !self.box_select_ctrl) {
                push_request(&mut self.multi_select_io, SelectionRequestType::SetRange, inside, idx, idx);
                return true;
            }
            return false;
        }

        // When does a click count: press, release, or (default) press for an
        // unselected item and release for a selected one (so a selection can be dragged).
        let clicked = hovered && self.input.is_mouse_clicked(MouseButton::Left);
        // Remember how the item was at press time: the release only counts for
        // an item that was already selected then (never twice for one click).
        if clicked {
            self.multi_select_press_idx = idx;
            self.multi_select_press_selected = selected;
        }
        let press_was_selected = self.multi_select_press_idx == idx && self.multi_select_press_selected;
        let mut fire = if flags.intersects(MultiSelectFlags::SELECT_ON_CLICK_ALWAYS) {
            clicked
        } else if flags.intersects(MultiSelectFlags::SELECT_ON_CLICK_RELEASE) {
            pressed_on_release
        } else if selected {
            pressed_on_release && press_was_selected
        } else {
            clicked
        };
        if pressed_on_release {
            self.multi_select_press_idx = -1;
        }
        // A right-click on an unselected item selects it (for context menus).
        if !fire && hovered && !selected && self.input.is_mouse_clicked(MouseButton::Right)
            && !flags.intersects(MultiSelectFlags::NO_SELECT_ON_RIGHT_CLICK)
        {
            fire = true;
        }
        // Keyboard / gamepad focus landing on the item selects it (NO_AUTO_SELECT: only with Space).
        let last = self.item_state.last_item_id;
        let nav_here = self.nav_moved_this_frame && self.nav_focused_id == last && last != Id::NONE;
        if nav_here {
            self.multi_select_io.nav_id_item = idx;
            self.multi_select_io.nav_id_selected = selected;
        }
        let nav_fire = nav_here && !flags.intersects(MultiSelectFlags::NO_AUTO_SELECT) && !ctrl;
        if !fire && !nav_fire {
            return false;
        }

        self.item_toggled_selection_frame = self.frame_count;
        self.item_toggled_selection_id = last;
        let keep_others =
            flags.intersects(MultiSelectFlags::NO_AUTO_CLEAR) || (selected && flags.intersects(MultiSelectFlags::NO_AUTO_CLEAR_ON_RESELECT));
        let io = &mut self.multi_select_io;
        if shift && self.multi_select_range_src >= 0 {
            if !ctrl && !keep_others {
                push_request(io, SelectionRequestType::SetAll, false, 0, 0);
            }
            push_request(io, SelectionRequestType::SetRange, true, self.multi_select_range_src, idx);
            return true;
        }
        if !ctrl && !keep_others {
            push_request(io, SelectionRequestType::SetAll, false, 0, 0);
        }
        let new_sel = if ctrl || flags.intersects(MultiSelectFlags::NO_AUTO_CLEAR) { !selected } else { true };
        push_request(io, SelectionRequestType::SetRange, new_sel, idx, idx);
        self.multi_select_range_src = idx;
        io.range_src_item = idx;
        io.range_src_item_set = true;
        true
    }

    /// Older entry point: a click (on release) on an item with selection data.
    pub fn multi_select_item_clicked(&mut self, idx: i64, was_selected: bool) {
        let r = self.item_state.last_item_rect;
        let _ = self.multi_select_item(idx, was_selected, r, true, true);
    }

    /// True when the last item's selection was toggled this frame.
    pub fn is_item_toggled_selection(&self) -> bool {
        self.item_toggled_selection_frame == self.frame_count
            && self.item_toggled_selection_id == self.item_state.last_item_id
            && self.item_toggled_selection_id != Id::NONE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_applies_requests_in_order() {
        let mut io = MultiSelectIO::default();
        push_request(&mut io, SelectionRequestType::SetAll, true, 0, 9);
        push_request(&mut io, SelectionRequestType::SetRange, false, 6, 2);
        assert_eq!(io.requests[1].range_direction, -1);
        let mut s = SelectionStorage::default();
        s.apply_requests(&io, 10);
        assert_eq!(s.sorted(), vec![0, 1, 7, 8, 9]);
        let (mut it, mut v, mut seen) = (0usize, 0i64, Vec::new());
        while s.get_next_selected_item(&mut it, &mut v) {
            seen.push(v);
        }
        assert_eq!(seen, vec![0, 1, 7, 8, 9]);
        // Flat fields when there are no requests.
        let flat = MultiSelectIO { request_set_range: true, range_first_item: 1, range_last_item: 3, range_selected: true, ..Default::default() };
        let mut s2 = SelectionStorage::default();
        s2.apply_requests(&flat, 2);
        assert_eq!(s2.sorted(), vec![1]);
        // Bounded.
        let mut big = MultiSelectIO::default();
        for i in 0..100 {
            push_request(&mut big, SelectionRequestType::SetRange, true, i, i);
        }
        assert_eq!(big.requests.len(), MAX_REQUESTS);
    }
}
