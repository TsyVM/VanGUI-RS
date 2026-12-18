//! List clipper and text filter (port of `src/core/vg_helpers.vg` and the
//! `VgListClipper` / `VgTextFilter` declarations of `vangui.h`).
//!
//! ```ignore
//! let mut clipper = ListClipper::default();
//! clipper.begin_with(&mut ctx, 100_000, -1.0);
//! while clipper.step(&mut ctx) {
//!     for i in clipper.display_start..clipper.display_end {
//!         ctx.text(format!("Row {i}"));
//!     }
//! }
//! ```
//!
//! The C++ clipper's destructor ends it; here `step()` returning false ends
//! it, and a loop left early must call [`ListClipper::end`].

use crate::core::context::Context;
use crate::core::math::maxf;
use crate::vg_flags;

vg_flags! {
    /// List clipper options (`VgListClipperFlags`).
    pub struct ListClipperFlags: u32 {
        const NONE = 0;
        /// Inside a table, leave `table_get_row_index()` alone when rows are skipped.
        const NO_SET_TABLE_ROW_COUNTERS = 1 << 0;
    }
}

/// Submits only the rows of a long list that are visible (`VgListClipper`).
#[derive(Clone, Debug)]
pub struct ListClipper {
    pub flags: ListClipperFlags,
    pub display_start: i32,
    pub display_end: i32,
    pub items_count: i32,
    pub items_height: f32,
    active: bool,
    start_y: f32,
    step_no: i32,
    force: i32,
    force_end: i32,
    ranges: [i32; 4],
    range_count: i32,
    range_next: i32,
}

impl Default for ListClipper {
    fn default() -> Self {
        ListClipper {
            flags: ListClipperFlags::NONE,
            display_start: 0,
            display_end: 0,
            items_count: 0,
            items_height: -1.0,
            active: false,
            start_y: 0.0,
            step_no: 0,
            force: -1,
            force_end: -1,
            ranges: [0; 4],
            range_count: 0,
            range_next: 0,
        }
    }
}

fn seek_cursor(ctx: &mut Context, y: f32) {
    let Some(wi) = ctx.current_window_for_items() else { return };
    let w = ctx.win_mut(wi);
    w.cursor.y = y;
    w.cursor_prev_line.y = y;
    w.cursor_max_y = maxf(w.cursor_max_y, y);
    w.prev_line_height = 0.0;
    w.curr_line_height = 0.0;
}

impl ListClipper {
    /// Starts clipping `count` rows of `item_height` (<= 0: measured from the first row).
    pub fn begin(&mut self, ctx: &mut Context, count: i32, item_height: f32) {
        let w = ctx.current_window_for_items();
        self.items_count = count.max(0);
        self.items_height = item_height;
        self.display_start = 0;
        self.display_end = 0;
        self.step_no = 0;
        self.active = w.is_some();
        self.start_y = w.map_or(0.0, |wi| ctx.win(wi).cursor.y);
    }

    /// Next range of rows to submit; false (and the clipper ends) when done.
    pub fn step(&mut self, ctx: &mut Context) -> bool {
        let Some(wi) = ctx.current_window_for_items() else {
            self.end(ctx);
            return false;
        };
        if !self.active || self.items_count == 0 {
            self.end(ctx);
            return false;
        }
        if self.step_no == 0 {
            self.range_count = 0;
            self.range_next = 0;
            if self.items_height <= 0.0 {
                // Measure the first row.
                self.display_start = 0;
                self.display_end = 1;
                self.step_no = 1;
                return true;
            }
            self.step_no = 1;
        }
        if self.step_no == 1 {
            let measured = self.items_height <= 0.0;
            let (cursor_y, clip) = {
                let w = ctx.win(wi);
                (w.cursor.y, w.clip_rect)
            };
            if measured {
                self.items_height = maxf(cursor_y - self.start_y, 1.0);
            }
            let (top, bottom) = (clip.min.y, clip.max.y);
            // Computed in f64 and clamped before converting: a huge scroll
            // offset or a tiny row height never overflows the i32 cast.
            let fh = self.items_height as f64;
            let count = self.items_count;
            let to_index = |v: f64| -> i32 {
                let c = count as f64;
                (if v < 0.0 { 0.0 } else if c < v { c } else { v }) as i32
            };
            let mut first = to_index(((top - self.start_y) as f64 / fh).floor());
            let mut last = first.max(to_index(((bottom - self.start_y) as f64 / fh).ceil() + 1.0));
            let min_index = if measured { 1 } else { 0 }; // row 0 already submitted while measuring
            first = first.max(min_index);
            last = last.max(first);
            if first < last {
                self.ranges[0] = first;
                self.ranges[1] = last;
                self.range_count = 1;
            }
            if self.force >= 0 && self.force < count {
                let fb = self.force.max(min_index);
                let fe = (if self.force_end > self.force { self.force_end } else { self.force + 1 }).clamp(fb, count.max(fb));
                if fb < fe {
                    if self.range_count == 0 {
                        self.ranges[0] = fb;
                        self.ranges[1] = fe;
                        self.range_count = 1;
                    } else if fe >= self.ranges[0] && fb <= self.ranges[1] {
                        // Overlap / adjacent: merge.
                        self.ranges[0] = self.ranges[0].min(fb);
                        self.ranges[1] = self.ranges[1].max(fe);
                    } else if fb < self.ranges[0] {
                        // Forced range first.
                        self.ranges[2] = self.ranges[0];
                        self.ranges[3] = self.ranges[1];
                        self.ranges[0] = fb;
                        self.ranges[1] = fe;
                        self.range_count = 2;
                    } else {
                        self.ranges[2] = fb;
                        self.ranges[3] = fe;
                        self.range_count = 2;
                    }
                }
            }
            self.step_no = 2;
        }
        if self.range_next < self.range_count {
            self.display_start = self.ranges[(self.range_next * 2) as usize];
            self.display_end = self.ranges[(self.range_next * 2 + 1) as usize];
            self.range_next += 1;
            self.seek_cursor_for_item(ctx, self.display_start);
            // In a table, the next row gets the index of the first row shown,
            // so RowBg stripes and table_get_row_index() stay right.
            if !self.flags.intersects(ListClipperFlags::NO_SET_TABLE_ROW_COUNTERS) && ctx.tables_alive() && self.display_start > 0 {
                ctx.table_row_override = self.display_start;
            }
            return true;
        }
        self.end(ctx);
        false
    }

    /// Ends the clipper: reserves the space of every row (scrollbars stay right).
    pub fn end(&mut self, ctx: &mut Context) {
        if !self.active {
            return;
        }
        self.active = false;
        if ctx.current_window_for_items().is_some() && self.items_height > 0.0 {
            seek_cursor(ctx, self.start_y + self.items_count as f32 * self.items_height);
        }
        self.display_start = 0;
        self.display_end = 0;
        self.force = -1;
        self.force_end = -1;
        self.range_count = 0;
        self.range_next = 0;
    }

    /// Makes sure `item_index` is part of the submitted range (e.g. keyboard focus).
    pub fn include_item(&mut self, item_index: i32) {
        self.force = item_index;
        self.force_end = if item_index < i32::MAX { item_index + 1 } else { item_index };
    }

    /// Makes sure items [begin, end) are submitted.
    pub fn include_items_by_index(&mut self, item_begin: i32, item_end: i32) {
        if item_end > item_begin {
            self.force = item_begin;
            self.force_end = item_end;
        }
    }

    /// Moves the cursor to where item `item_index` starts.
    pub fn seek_cursor_for_item(&mut self, ctx: &mut Context, item_index: i32) {
        if ctx.current_window_for_items().is_none() || self.items_height <= 0.0 {
            return;
        }
        let i = item_index.clamp(0, self.items_count.max(0));
        seek_cursor(ctx, self.start_y + i as f32 * self.items_height);
    }

    /// True between `begin` and the end of the loop.
    pub fn is_active(&self) -> bool { self.active }
}

#[derive(Clone, Copy, Debug)]
struct FilterRange {
    begin: usize,
    end: usize,
    exclude: bool,
}

/// Comma-separated include / `-`exclude filter, case-insensitive (`VgTextFilter`).
#[derive(Clone, Debug, Default)]
pub struct TextFilter {
    input: String,
    ranges: Vec<FilterRange>,
    include_count: usize,
}

fn icontains(hay: &str, needle: &str) -> bool {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    (0..=h.len() - n.len()).any(|i| h[i..i + n.len()].iter().zip(n).all(|(a, b)| a.eq_ignore_ascii_case(b)))
}

impl TextFilter {
    pub fn new(default_filter: &str) -> TextFilter {
        let mut f = TextFilter { input: default_filter.to_owned(), ..Default::default() };
        f.build();
        f
    }

    /// The filter text being edited.
    pub fn input(&self) -> &str { &self.input }
    pub fn set_input(&mut self, s: &str) {
        self.input = s.to_owned();
        self.build();
    }

    /// Re-parses the filter text into its ranges.
    pub fn build(&mut self) {
        self.ranges.clear();
        self.include_count = 0;
        let b = self.input.as_bytes();
        let mut i = 0usize;
        while i <= b.len() {
            let j = b[i..].iter().position(|&c| c == b',').map_or(b.len(), |p| i + p);
            let (mut s, mut e) = (i, j);
            while s < e && b[s].is_ascii_whitespace() {
                s += 1;
            }
            while e > s && b[e - 1].is_ascii_whitespace() {
                e -= 1;
            }
            if s < e {
                let exclude = b[s] == b'-';
                if exclude {
                    s += 1;
                }
                if s < e {
                    self.ranges.push(FilterRange { begin: s, end: e, exclude });
                    if !exclude {
                        self.include_count += 1;
                    }
                }
            }
            i = j + 1;
        }
    }

    /// True when `text` passes: no exclude term matches and, if there are
    /// include terms, one of them matches.
    pub fn pass_filter(&self, text: &str) -> bool {
        if self.ranges.is_empty() {
            return true;
        }
        let term = |r: &FilterRange| &self.input[r.begin..r.end];
        if self.ranges.iter().any(|r| r.exclude && icontains(text, term(r))) {
            return false;
        }
        if self.include_count == 0 {
            return true;
        }
        self.ranges.iter().any(|r| !r.exclude && icontains(text, term(r)))
    }

    pub fn is_active(&self) -> bool { !self.ranges.is_empty() }

    pub fn clear(&mut self) {
        self.input.clear();
        self.build();
    }

    /// The filter's text field (width 0 = item width); true when it changed.
    pub fn draw(&mut self, ctx: &mut Context, label: &str, width: f32) -> bool {
        if width != 0.0 {
            ctx.set_next_item_width(width);
        }
        let changed = ctx.input_text(label, &mut self.input);
        if changed {
            self.build();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::flags::Cond;
    use crate::core::types::Vec2;

    #[test]
    fn filter_terms() {
        let f = TextFilter::new(" apple , -Pie,  ");
        assert!(f.pass_filter("Green APPLE"));
        assert!(!f.pass_filter("apple pie"));
        assert!(!f.pass_filter("banana"));
        let only_ex = TextFilter::new("-x");
        assert!(only_ex.pass_filter("abc"));
        assert!(!only_ex.pass_filter("xyz"));
        assert!(TextFilter::new("").pass_filter("anything"));
        assert!(!TextFilter::new("").is_active());
    }

    #[test]
    fn clipper_submits_visible_rows_only() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 300.0));
        let mut submitted = Vec::new();
        for _ in 0..2 {
            submitted.clear();
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(200.0, 200.0));
            if ctx.begin("L") {
                let mut c = ListClipper::default();
                c.include_item(5000);
                c.begin(&mut ctx, 10_000, -1.0);
                while c.step(&mut ctx) {
                    for i in c.display_start..c.display_end {
                        ctx.text(format!("row {i}"));
                        submitted.push(i);
                    }
                }
                assert!(!c.is_active());
            }
            ctx.end();
            ctx.render();
        }
        assert!(submitted.len() < 40, "{} rows submitted", submitted.len());
        assert_eq!(submitted[0], 0);
        assert!(submitted.contains(&5000));
        // The window's content covers every row.
        assert!(ctx.windows.iter().flatten().any(|w| w.name == "L" && w.size_contents.y > 10_000.0 * 10.0));
    }
}
