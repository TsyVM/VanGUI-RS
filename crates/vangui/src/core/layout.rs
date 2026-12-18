//! Layout and item interaction core (port of `src/core/vg_layout.vg`).
//!
//! Layout model: a screen-space cursor with line-height tracking. Every widget
//! (1) reads the window cursor as its top-left, (2) calls [`Context::item_add`]
//! to register for hover, (3) calls [`Context::item_size`] to advance the
//! cursor. `same_line()` rewinds to the end of the previous item on the line,
//! and the next line advances by the tallest item of the line.

use crate::core::context::{Context, DrawTarget, GroupData, ItemFlagEntry};
use crate::core::flags::*;
use crate::core::id::{hash_int, hash_str};
use crate::core::input_types::{Key, MouseButton, MouseCursor};
use crate::core::math::{clampf, maxf, minf};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Id, Rect, Vec2};
use crate::core::window_state::{WinIdx, WindowKind};
use crate::text::layout::{calc_text_size_bytes, find_label_end};

impl Context {
    // -----------------------------------------------------------------------
    // Active-ID management
    // -----------------------------------------------------------------------

    /// Makes `id` the active item (or clears it with `Id::NONE`).
    pub fn set_active_id(&mut self, id: Id, win: Option<WinIdx>) {
        let is = &mut self.item_state;
        if is.active_id != id { is.active_id_just_activated = id != Id::NONE; }
        is.active_id = id;
        is.active_id_allow_overlap = id != Id::NONE && is.last_item_id == id && is.last_item_allow_overlap;
        is.active_id_window = if id != Id::NONE { win } else { None };
        if id != Id::NONE { is.active_id_alive = id; }
    }
    pub fn clear_active_id(&mut self) { self.set_active_id(Id::NONE, None); }
    /// Marks the active item as still alive this frame.
    pub fn keep_alive_id(&mut self, id: Id) {
        if self.item_state.active_id == id { self.item_state.active_id_alive = id; }
    }
    /// Flags that the last item changed its value this frame.
    pub fn mark_item_edited(&mut self, _id: Id) { self.item_state.edited = true; }
    pub fn active_id(&self) -> Id { self.item_state.active_id }
    pub fn hovered_id(&self) -> Id { self.item_state.hovered_id }

    // -----------------------------------------------------------------------
    // Content region
    // -----------------------------------------------------------------------

    pub(crate) fn line_start_x(&self, wi: WinIdx) -> f32 {
        let w = self.win(wi);
        if w.cell_min_x >= 0.0 { return w.cell_min_x + w.indent; }
        if self.columns.is_active {
            return self.columns.offsets[self.columns.current as usize] + w.indent + self.style.item_spacing.x * 0.5;
        }
        w.cursor_start.x + w.indent
    }

    pub(crate) fn content_max_x(&self, wi: WinIdx) -> f32 {
        let w = self.win(wi);
        if w.cell_max_x >= 0.0 { return w.cell_max_x; }
        if self.columns.is_active {
            return self.columns.offsets[self.columns.current as usize + 1] - self.style.item_spacing.x * 0.5;
        }
        w.content_region.max.x
    }

    /// Right edge of the current line (table cell / column / content region).
    pub(crate) fn line_max_x(&self, wi: WinIdx) -> f32 { self.content_max_x(wi) }

    pub fn get_content_region_avail(&self) -> Vec2 {
        let Some(wi) = self.current_window else { return Vec2::ZERO };
        let w = self.win(wi);
        Vec2::new(maxf(0.0, self.content_max_x(wi) - w.cursor.x), maxf(0.0, w.content_region.max.y - w.cursor.y))
    }
    pub fn get_content_region_max(&self) -> Vec2 {
        let Some(wi) = self.current_window else { return Vec2::ZERO };
        let w = self.win(wi);
        Vec2::new(self.content_max_x(wi) - w.pos.x, w.content_region.max.y - w.pos.y)
    }
    pub fn get_window_content_region_min(&self) -> Vec2 {
        self.current_window.map_or(Vec2::ZERO, |wi| { let w = self.win(wi); w.content_region.min - w.pos })
    }
    pub fn get_window_content_region_max(&self) -> Vec2 {
        self.current_window.map_or(Vec2::ZERO, |wi| { let w = self.win(wi); w.content_region.max - w.pos })
    }

    // -----------------------------------------------------------------------
    // Cursor (window-local coordinates are relative to the window position)
    // -----------------------------------------------------------------------

    pub fn get_cursor_pos(&self) -> Vec2 {
        self.current_window.map_or(Vec2::ZERO, |wi| { let w = self.win(wi); w.cursor - w.pos + w.scroll })
    }
    pub fn get_cursor_pos_x(&self) -> f32 { self.get_cursor_pos().x }
    pub fn get_cursor_pos_y(&self) -> f32 { self.get_cursor_pos().y }
    pub fn get_cursor_start_pos(&self) -> Vec2 {
        self.current_window.map_or(Vec2::ZERO, |wi| { let w = self.win(wi); w.cursor_start - w.pos + w.scroll })
    }
    pub fn get_cursor_screen_pos(&self) -> Vec2 { self.current_window.map_or(Vec2::ZERO, |wi| self.win(wi).cursor) }

    fn touch_max(&mut self, wi: WinIdx) {
        let w = self.win_mut(wi);
        w.cursor_max_x = maxf(w.cursor_max_x, w.cursor.x);
        w.cursor_max_y = maxf(w.cursor_max_y, w.cursor.y);
    }
    pub fn set_cursor_pos(&mut self, pos: Vec2) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.cursor = w.pos - w.scroll + pos;
            self.touch_max(wi);
        }
    }
    pub fn set_cursor_pos_x(&mut self, x: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.cursor.x = w.pos.x - w.scroll.x + x;
            self.touch_max(wi);
        }
    }
    pub fn set_cursor_pos_y(&mut self, y: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.cursor.y = w.pos.y - w.scroll.y + y;
            self.touch_max(wi);
        }
    }
    pub fn set_cursor_screen_pos(&mut self, pos: Vec2) {
        if let Some(wi) = self.current_window {
            self.win_mut(wi).cursor = pos;
            self.touch_max(wi);
        }
    }

    // -----------------------------------------------------------------------
    // Item width
    // -----------------------------------------------------------------------

    pub fn set_next_item_width(&mut self, width: f32) {
        if let Some(wi) = self.current_window { self.win_mut(wi).next_item_width = width; }
    }
    pub fn push_item_width(&mut self, w: f32) { self.item_width_stack.push(w); }
    pub fn pop_item_width(&mut self) {
        debug_assert!(!self.item_width_stack.is_empty(), "pop_item_width(): stack underflow");
        self.item_width_stack.pop();
    }

    /// Width of the next item (consumes `set_next_item_width`).
    pub fn calc_item_width(&mut self) -> f32 {
        let Some(wi) = self.current_window else { return 100.0 };
        let mut width;
        let nw = self.win(wi).next_item_width;
        if nw != 0.0 {
            width = nw;
            self.win_mut(wi).next_item_width = 0.0;
        } else if let Some(&top) = self.item_width_stack.last() {
            width = top;
        } else {
            width = maxf(1.0, (self.content_max_x(wi) - self.line_start_x(wi)) * 0.65);
        }
        if width < 0.0 { width = maxf(1.0, self.content_max_x(wi) - self.win(wi).cursor.x + width); }
        maxf(width, 1.0).floor()
    }

    /// Text size with the current font; `hide_after_double_hash` cuts "##..."
    /// and the width is rounded up.
    ///
    /// Uses `hide_after_double_hash = true`, `wrap_width = -1.0`; [`calc_text_size_with`](Self::calc_text_size_with) takes every argument.
    pub fn calc_text_size(&self, text: &str) -> Vec2 { self.calc_text_size_with(text, true, -1.0) }
    /// [`calc_text_size`](Self::calc_text_size) with every argument.
    ///
    /// Text size with the current font; `hide_after_double_hash` cuts "##..."
    /// and the width is rounded up.
    pub fn calc_text_size_with(&self, text: &str, hide_after_double_hash: bool, wrap_width: f32) -> Vec2 {
        let b = text.as_bytes();
        let end = if hide_after_double_hash { find_label_end(b) } else { b.len() };
        let mut sz = calc_text_size_bytes(&self.font_atlas, self.current_font_index, &b[..end], wrap_width);
        sz.x = sz.x.ceil();
        sz
    }

    /// Width of `text` as C++ `calc_text_width` measures it: the "##..."
    /// suffix is not measured (the `const char*` overload of calc_text_size).
    pub(crate) fn calc_text_width(&self, text: &str) -> f32 { self.calc_text_size(text).x }

    /// Unrounded size (internal measuring, like the C++ atlas overload).
    pub(crate) fn text_size_raw(&self, text: &[u8], wrap_width: f32) -> Vec2 {
        calc_text_size_bytes(&self.font_atlas, self.current_font_index, text, wrap_width)
    }

    // -----------------------------------------------------------------------
    // item_size — advances the cursor
    // -----------------------------------------------------------------------

    /// Registers an item's size and advances the layout cursor.
    pub fn item_size(&mut self, size: Vec2, text_baseline_y: f32) {
        let Some(wi) = self.current_window else { return };
        let item_spacing_y = self.style.item_spacing.y;
        let line_start = {
            let w = self.win_mut(wi);
            if text_baseline_y >= 0.0 { w.curr_line_text_offset = maxf(w.curr_line_text_offset, text_baseline_y); }
            0.0
        };
        let _ = line_start;
        let pos = self.win(wi).cursor;
        let line_h = maxf(self.win(wi).curr_line_height, size.y);
        self.item_state.last_item_rect = Rect::new(pos, pos + size);
        let lsx = {
            // line_start_x reads the window and columns; compute before the mutable borrow.
            let w = self.win(wi);
            if w.cell_min_x >= 0.0 { w.cell_min_x + w.indent }
            else if self.columns.is_active { self.columns.offsets[self.columns.current as usize] + w.indent + self.style.item_spacing.x * 0.5 }
            else { w.cursor_start.x + w.indent }
        };
        let w = self.win_mut(wi);
        w.cursor_prev_line = Vec2::new(pos.x + size.x, pos.y);
        w.cursor_max_x = maxf(w.cursor_max_x, pos.x + size.x);
        w.cursor_max_y = maxf(w.cursor_max_y, pos.y + line_h);
        w.cursor.x = lsx;
        w.cursor.y = pos.y + line_h + item_spacing_y;
        w.prev_line_height = line_h;
        w.curr_line_height = 0.0;
        w.prev_line_text_offset = w.curr_line_text_offset;
        w.curr_line_text_offset = 0.0;
        w.same_line_active = false;
        let cy = w.cursor.y;
        if self.columns.is_active { self.columns.line_max_y = maxf(self.columns.line_max_y, cy); }
    }

    /// `item_size` for framed widgets: text on the same line aligns with the frame's label.
    pub fn item_size_framed(&mut self, size: Vec2) {
        let pad = self.style.frame_padding.y;
        self.item_size(size, pad);
    }

    /// Next item on the same line (offset from the line start, or after the
    /// previous item with `spacing`; negative spacing = style item spacing).
    ///
    /// Uses `offset_from_start = 0.0`, `spacing_w = -1.0`; [`same_line_with`](Self::same_line_with) takes every argument.
    pub fn same_line(&mut self) { self.same_line_with(0.0, -1.0) }
    /// [`same_line`](Self::same_line) with every argument.
    ///
    /// Next item on the same line (offset from the line start, or after the
    /// previous item with `spacing`; negative spacing = style item spacing).
    pub fn same_line_with(&mut self, offset_from_start: f32, mut spacing_w: f32) {
        let Some(wi) = self.current_window else { return };
        if self.win(wi).skip_items { return; }
        let x = if offset_from_start != 0.0 {
            if spacing_w < 0.0 { spacing_w = 0.0; }
            self.line_start_x(wi) - self.win(wi).indent + offset_from_start + spacing_w
        } else {
            if spacing_w < 0.0 { spacing_w = self.style.item_spacing.x; }
            self.win(wi).cursor_prev_line.x + spacing_w
        };
        let w = self.win_mut(wi);
        w.cursor.x = x;
        w.cursor.y = w.cursor_prev_line.y;
        w.curr_line_height = w.prev_line_height;
        w.curr_line_text_offset = w.prev_line_text_offset;
        w.same_line_active = true;
    }


    pub fn new_line(&mut self) {
        let Some(wi) = self.current_window else { return };
        if self.win(wi).skip_items { return; }
        if self.win(wi).curr_line_height > 0.0 {
            self.item_size(Vec2::ZERO, -1.0);
        } else {
            let fs = self.style.font_size;
            self.item_size(Vec2::new(0.0, fs), -1.0);
        }
    }

    pub fn spacing(&mut self) {
        if self.current_window_for_items().is_some() { self.item_size(Vec2::ZERO, -1.0); }
    }

    pub fn dummy(&mut self, size: Vec2) {
        let Some(wi) = self.current_window_for_items() else { return };
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + size);
        self.item_size(size, -1.0);
        let _ = self.item_add(Id::NONE, bb);
    }

    pub fn align_text_to_frame_padding(&mut self) {
        let Some(wi) = self.current_window_for_items() else { return };
        let h = self.style.font_size + self.style.frame_padding.y * 2.0;
        let pad = self.style.frame_padding.y;
        let w = self.win_mut(wi);
        w.curr_line_height = maxf(w.curr_line_height, h);
        w.curr_line_text_offset = maxf(w.curr_line_text_offset, pad);
    }

    /// Indents by `indent_w` (0 = style.indent_spacing).
    ///
    /// Uses `indent_w = 0.0`; [`indent_with`](Self::indent_with) takes every argument.
    pub fn indent(&mut self) { self.indent_with(0.0) }
    /// [`indent`](Self::indent) with every argument.
    ///
    /// Indents by `indent_w` (0 = style.indent_spacing).
    pub fn indent_with(&mut self, indent_w: f32) {
        let Some(wi) = self.current_window else { return };
        let a = if indent_w != 0.0 { indent_w } else { self.style.indent_spacing };
        {
            let w = self.win_mut(wi);
            w.indent += a;
            w.indent_level += 1;
        }
        let x = self.line_start_x(wi);
        self.win_mut(wi).cursor.x = x;
    }

    /// `unindent` with the default arguments.
    ///
    /// Uses `indent_w = 0.0`; [`unindent_with`](Self::unindent_with) takes every argument.
    pub fn unindent(&mut self) { self.unindent_with(0.0) }
    /// [`unindent`](Self::unindent) with every argument.
    pub fn unindent_with(&mut self, indent_w: f32) {
        let Some(wi) = self.current_window else { return };
        let a = if indent_w != 0.0 { indent_w } else { self.style.indent_spacing };
        {
            let w = self.win_mut(wi);
            w.indent -= a;
            w.indent_level -= 1;
        }
        let x = self.line_start_x(wi);
        self.win_mut(wi).cursor.x = x;
    }

    // -----------------------------------------------------------------------
    // Separator
    // -----------------------------------------------------------------------

    pub fn separator(&mut self) {
        let Some(wi) = self.current_window_for_items() else { return };
        let col = self.style_color(StyleColor::Separator, 1.0);
        let (x1, x2) = {
            let w = self.win(wi);
            let x1 = if self.columns.is_active { self.line_start_x(wi) }
                     else { w.pos.x + if w.kind == WindowKind::Child { 0.0 } else { w.window_padding.x * 0.5 } };
            let x2 = if self.columns.is_active { self.content_max_x(wi) }
                     else {
                         w.outer_rect.max.x - if w.scrollbar_y { self.style.scrollbar_size } else { 0.0 }
                             - if w.kind == WindowKind::Child { 0.0 } else { w.window_padding.x * 0.5 }
                     };
            (x1, x2)
        };
        let y = self.win(wi).cursor.y;
        if self.win(wi).same_line_active {
            let h = maxf(self.win(wi).prev_line_height, self.style.font_size);
            let cx = self.win(wi).cursor.x;
            self.win_mut(wi).draw_list.add_line(Vec2::new(cx, y), Vec2::new(cx, y + h), col);
            self.item_size(Vec2::new(1.0, 0.0), -1.0);
            return;
        }
        self.win_mut(wi).draw_list.add_line(Vec2::new(x1, y + 0.5), Vec2::new(x2, y + 0.5), col);
        self.win_mut(wi).cursor.x = x1;
        let save_x = self.win(wi).cursor_max_x;
        self.item_size(Vec2::new(0.0, 1.0), -1.0);
        self.win_mut(wi).cursor_max_x = save_x;
        let _ = self.item_add(Id::NONE, Rect::from_coords(x1, y, x2, y + 1.0));
    }

    // -----------------------------------------------------------------------
    // Groups
    // -----------------------------------------------------------------------

    pub fn begin_group(&mut self) {
        let Some(wi) = self.current_window else { return };
        let w = self.win(wi);
        self.group_stack.push(GroupData {
            cursor_start: w.cursor, cursor_max_x: w.cursor_max_x, cursor_max_y: w.cursor_max_y, indent: w.indent,
            curr_line_height: w.curr_line_height,
        });
        let w = self.win_mut(wi);
        w.indent = w.cursor.x - w.cursor_start.x;
        w.cursor_max_x = w.cursor.x;
        w.cursor_max_y = w.cursor.y;
        w.curr_line_height = 0.0;
        let c = w.cursor;
        self.item_state.group_start = c;
    }

    pub fn end_group(&mut self) {
        debug_assert!(!self.group_stack.is_empty(), "end_group() without begin_group()");
        let Some(wi) = self.current_window else { return };
        let Some(g) = self.group_stack.pop() else { return };
        let bb = {
            let w = self.win(wi);
            Rect::new(g.cursor_start, Vec2::new(maxf(w.cursor_max_x, g.cursor_start.x), maxf(w.cursor_max_y, g.cursor_start.y)))
        };
        {
            let w = self.win_mut(wi);
            w.indent = g.indent;
            w.cursor = g.cursor_start;
            w.cursor_max_x = maxf(g.cursor_max_x, bb.max.x);
            w.cursor_max_y = maxf(g.cursor_max_y, bb.max.y);
            w.curr_line_height = g.curr_line_height;
        }
        self.item_size(bb.size(), -1.0);
        self.item_state.last_item_rect = bb;
        self.item_state.last_item_hovered = self.item_hoverable(bb, Id::NONE);
    }

    // -----------------------------------------------------------------------
    // Interaction primitives
    // -----------------------------------------------------------------------

    /// True if the rectangle is fully outside the current window's clip rect.
    pub fn is_clipped(&self, bb: Rect) -> bool {
        let Some(wi) = self.current_window else { return true };
        let c = self.win(wi).clip_rect;
        bb.max.y < c.min.y || bb.min.y > c.max.y || bb.max.x < c.min.x || bb.min.x > c.max.x
    }

    /// True if the item can be hovered under the current window / active-item rules.
    pub(crate) fn item_hoverable(&self, bb: Rect, id: Id) -> bool {
        let Some(wi) = self.current_window else { return false };
        if self.disabled_count > 0 { return false; }
        if self.hovered_window != Some(wi) { return false; }
        let is = &self.item_state;
        if is.active_id != Id::NONE && is.active_id != id && !self.next_item_allow_overlap
            && !(is.last_item_id == id && is.last_item_allow_overlap) && !is.active_id_allow_overlap
        {
            return false;
        }
        let mut clipped = bb.intersect(self.win(wi).clip_rect);
        let touch = self.style.touch_extra_padding;
        if touch.x > 0.0 || touch.y > 0.0 {
            clipped.min -= touch;
            clipped.max += touch;
        }
        clipped.contains(self.input.mouse_pos)
    }

    /// Registers an item for interaction; returns true if it is hovered.
    pub fn item_add(&mut self, id: Id, bb: Rect) -> bool {
        {
            let allow = self.next_item_allow_overlap;
            let is = &mut self.item_state;
            is.last_item_id = id;
            is.last_item_allow_overlap = allow;
            is.last_item_rect = bb;
            is.edited = false;
            is.activated = false;
            is.deactivated = false;
            is.toggled = false;
            is.clicked = false;
            if id != Id::NONE && id == is.active_id { is.active_id_alive = id; }
        }
        let hovered = self.item_hoverable(bb, id);
        let disabled = self.disabled_count > 0;
        {
            let is = &mut self.item_state;
            if hovered && id != Id::NONE { is.hovered_id = id; }
            is.last_item_hovered = hovered;
            is.last_item_disabled = disabled;
            is.hovered = hovered;
            is.last_item_active = id != Id::NONE && is.active_id == id;
        }
        self.next_item_allow_overlap = false;
        if self.next_item_shortcut_set { self.apply_next_item_shortcut(id); }
        if self.nav_enabled && id != Id::NONE && self.item_flags & crate::core::flags::ITEM_FLAG_NO_NAV == 0 {
            self.nav_register_item(id, bb);
        }
        // ID conflicts: debug builds only, like the C++ #ifndef NDEBUG block.
        if cfg!(debug_assertions) && id != Id::NONE && self.config.debug_highlight_id_conflicts
            && self.item_flags & ITEM_FLAG_ALLOW_DUPLICATE_ID == 0
        {
            match self.frame_item_ids.get(&id.0) {
                None => { self.frame_item_ids.insert(id.0, bb); }
                Some(prev) => {
                    let overlap = prev.min.x < bb.max.x && bb.min.x < prev.max.x && prev.min.y < bb.max.y && bb.min.y < prev.max.y;
                    if !overlap {
                        self.id_conflict_count += 1;
                        if hovered {
                            if let Some(wi) = self.current_window {
                                self.win_mut(wi).draw_list.add_rect_with(bb.min, bb.max, crate::core::types::Color::rgba(255, 0, 0, 255), 0.0, 2.0,
                                                                     crate::draw::draw_list::DrawFlags::NONE);
                                if self.config.debug_highlight_id_conflicts_show_item_picker {
                                    self.id_conflict_hovered = id;
                                    self.id_conflict_hovered_count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        if self.focus_request_pending && id != Id::NONE {
            if self.focus_request_offset <= 0 {
                self.focus_id = id;
                self.focus_request_pending = false;
            } else {
                self.focus_request_offset -= 1;
            }
        }
        hovered
    }

    /// Number of ID conflicts seen this frame (debug builds).
    pub fn id_conflict_count(&self) -> u32 { self.id_conflict_count }

    /// Standard button behaviour. Returns (pressed, hovered, held).
    pub fn button_behavior(&mut self, bb: Rect, id: Id, flags: ButtonFlags) -> (bool, bool, bool) {
        let w = self.current_window;
        let want_l = flags.has(ButtonFlags::MOUSE_BUTTON_LEFT);
        let want_r = flags.has(ButtonFlags::MOUSE_BUTTON_RIGHT);
        let want_m = flags.has(ButtonFlags::MOUSE_BUTTON_MIDDLE);
        let any_named = want_l || want_r || want_m;
        let mut mb = MouseButton::Left;
        if self.item_state.active_id == id && self.item_state.active_id != Id::NONE {
            mb = self.active_mouse_button;
        } else if any_named {
            mb = if want_l { MouseButton::Left } else if want_r { MouseButton::Right } else { MouseButton::Middle };
            if want_l && self.input.is_mouse_clicked(MouseButton::Left) { mb = MouseButton::Left; }
            else if want_r && self.input.is_mouse_clicked(MouseButton::Right) { mb = MouseButton::Right; }
            else if want_m && self.input.is_mouse_clicked(MouseButton::Middle) { mb = MouseButton::Middle; }
        }
        let repeat = flags.has(ButtonFlags::REPEAT) || self.item_flags & ITEM_FLAG_BUTTON_REPEAT != 0
            || self.button_repeat_stack.last().copied().unwrap_or(false);

        if id == self.item_state.active_id { self.item_state.active_id_alive = id; }
        let mut hovered = self.item_hoverable(bb, id);
        let mut pressed = false;

        if hovered && self.input.is_mouse_clicked(mb) {
            self.active_mouse_button = mb;
            if flags.has(ButtonFlags::PRESSED_ON_CLICK) {
                pressed = true;
                self.set_active_id(id, w);
                self.item_state.activated = true;
            } else if flags.has(ButtonFlags::PRESSED_ON_DOUBLE_CLICK) {
                if self.input.is_mouse_double_clicked(mb) { pressed = true; }
                self.set_active_id(id, w);
            } else {
                self.set_active_id(id, w);
                self.item_state.activated = true;
            }
            self.item_state.active_id_click_offset = self.input.mouse_pos - bb.min;
            if w.is_some() && !flags.has(ButtonFlags::NO_KEYBOARD_FOCUS) { self.focus_window(w); }
        }

        let mut held = false;
        if self.item_state.active_id == id {
            if self.input.is_mouse_down(mb) {
                held = true;
                let dur = self.input.mouse_down_duration[mb.index()];
                if repeat && dur > 0.35 && hovered {
                    let d = dur - 0.35;
                    let prev = d - self.delta_time;
                    if (d / 0.05).floor() != (prev / 0.05).floor() { pressed = true; }
                }
            } else {
                let release_in = hovered || bb.contains(self.input.mouse_pos);
                if release_in && !flags.has(ButtonFlags::PRESSED_ON_CLICK) && !flags.has(ButtonFlags::PRESSED_ON_DOUBLE_CLICK) {
                    pressed = true;
                }
                self.clear_active_id();
                self.item_state.deactivated = true;
            }
            hovered = hovered || (held && bb.contains(self.input.mouse_pos));
        }

        if self.nav_activate_id == id {
            pressed = true;
            self.nav_activate_id = Id::NONE;
        }
        if self.focus_id == id && w.is_some() && (self.input.is_key_pressed(Key::Enter) || self.input.is_key_pressed(Key::Space))
            && !self.want_text_input_this_frame
        {
            pressed = true;
        }

        let is = &mut self.item_state;
        if hovered && id != Id::NONE { is.hovered_id = id; }
        is.last_item_hovered = hovered;
        is.last_item_active = held;
        if pressed { is.clicked = true; }
        (pressed, hovered, held)
    }

    // -----------------------------------------------------------------------
    // Legacy columns
    // -----------------------------------------------------------------------

    /// Starts (count > 1) or ends (count <= 1) a legacy column set.
    ///
    /// Uses `count = 1`, `id = None`, `border = true`; [`columns_with`](Self::columns_with) takes every argument.
    pub fn columns(&mut self) { self.columns_with(1, None, true) }
    /// [`columns`](Self::columns) with every argument.
    ///
    /// Starts (count > 1) or ends (count <= 1) a legacy column set.
    pub fn columns_with(&mut self, count: i32, id: Option<&str>, border: bool) {
        let Some(wi) = self.current_window else { return };
        if self.columns.is_active {
            let end_y = maxf(self.columns.line_max_y, self.win(wi).cursor.y);
            if self.columns.border {
                let col = self.style_color(StyleColor::Border, 1.0);
                let spacing = self.style.item_spacing.y;
                for i in 1..self.columns.count as usize {
                    let x = self.columns.offsets[i].round();
                    let sy = self.columns.start_y;
                    self.win_mut(wi).draw_list.add_line(Vec2::new(x, sy), Vec2::new(x, end_y - spacing), col);
                }
            }
            self.columns.is_active = false;
            self.columns.count = 1;
            let x = self.line_start_x(wi);
            let w = self.win_mut(wi);
            w.cursor.x = x;
            w.cursor.y = end_y;
            w.curr_line_height = 0.0;
        }
        if count <= 1 { return; }

        let (x0, x1) = {
            let w = self.win(wi);
            (w.cursor_start.x + w.indent - (w.window_padding.x * 0.5) + 0.0, w.content_region.max.x + w.window_padding.x * 0.5)
        };
        let seed = self.id_seed();
        self.columns.id = match id { Some(s) => hash_str(s, seed), None => seed };
        let store_key = hash_int(count, self.columns.id);
        self.columns.setup(count, x0, x1, border);
        for i in 1..self.columns.count {
            let saved = self.state_storage.get_float(hash_int(i, store_key), -1.0);
            if saved > 0.0 { self.columns.offsets[i as usize] = x0 + saved * (x1 - x0); }
        }
        for i in 0..self.columns.count as usize {
            self.columns.widths[i] = self.columns.offsets[i + 1] - self.columns.offsets[i];
        }
        let cy = self.win(wi).cursor.y;
        self.columns.start_y = cy;
        self.columns.line_start_y = cy;
        self.columns.line_max_y = cy;
        let x = self.line_start_x(wi);
        self.win_mut(wi).cursor.x = x;

        if border {
            for i in 1..self.columns.count {
                let x = self.columns.offsets[i as usize];
                let bid = hash_int(i, store_key);
                let h = maxf(self.win(wi).content_region.height(), 20.0);
                let hb = Rect::from_coords(x - 3.0, self.columns.start_y, x + 3.0, self.columns.start_y + h);
                let (_, hov, held) = self.button_behavior(hb, bid, ButtonFlags::NONE);
                if hov || held { self.mouse_cursor = MouseCursor::ResizeEW; }
                if held {
                    let c = &mut self.columns;
                    let lo = c.offsets[i as usize - 1] + c.min_column_width;
                    let hi = c.offsets[i as usize + 1] - c.min_column_width;
                    let nx = if hi > lo { clampf(self.input.mouse_pos.x, lo, hi) } else { lo };
                    c.offsets[i as usize] = nx;
                    self.state_storage.set_float(bid, (nx - x0) / maxf(1.0, x1 - x0));
                }
            }
            for i in 0..self.columns.count as usize {
                self.columns.widths[i] = self.columns.offsets[i + 1] - self.columns.offsets[i];
            }
        }
    }

    pub fn next_column(&mut self) {
        let Some(wi) = self.current_window else { return };
        if !self.columns.is_active { return; }
        if self.win(wi).curr_line_height > 0.0 || self.win(wi).same_line_active { self.item_size(Vec2::ZERO, -1.0); }
        self.columns.line_max_y = maxf(self.columns.line_max_y, self.win(wi).cursor.y);
        self.columns.current += 1;
        if self.columns.current >= self.columns.count {
            self.columns.current = 0;
            self.columns.line_start_y = self.columns.line_max_y;
            if self.columns.border {
                let col = self.style_color(StyleColor::Separator, 1.0);
                let y = self.columns.line_start_y - self.style.item_spacing.y * 0.5;
                let (a, b) = (self.columns.offsets[0], self.columns.offsets[self.columns.count as usize]);
                self.win_mut(wi).draw_list.add_line(Vec2::new(a, y), Vec2::new(b, y), col);
            }
        }
        let x = self.line_start_x(wi);
        let ly = self.columns.line_start_y;
        let w = self.win_mut(wi);
        w.cursor.x = x;
        w.cursor.y = ly;
        w.curr_line_height = 0.0;
    }

    pub fn get_columns_count(&self) -> i32 { self.columns.count }
    pub fn get_column_index(&self) -> i32 { self.columns.current }
    /// `get_column_width` with the default arguments.
    ///
    /// Uses `column_index = -1`; [`get_column_width_with`](Self::get_column_width_with) takes every argument.
    pub fn get_column_width(&self) -> f32 { self.get_column_width_with(-1) }
    /// [`get_column_width`](Self::get_column_width) with every argument.
    pub fn get_column_width_with(&self, column_index: i32) -> f32 {
        if !self.columns.is_active { return self.get_content_region_avail().x; }
        let col = if column_index < 0 { self.columns.current } else { column_index };
        if col < 0 || col >= self.columns.count { return 0.0; }
        self.columns.widths[col as usize]
    }
    pub fn set_column_width(&mut self, column_index: i32, width: f32) {
        if !self.columns.is_active { return; }
        let c = &mut self.columns;
        let col = if column_index < 0 { c.current } else { column_index };
        if col < 0 || col >= c.count - 1 { return; }
        let lo = c.offsets[col as usize] + c.min_column_width;
        let hi = c.offsets[col as usize + 2] - c.min_column_width;
        c.offsets[col as usize + 1] = clampf(c.offsets[col as usize] + width, lo, maxf(lo, hi));
        for i in 0..c.count as usize { c.widths[i] = c.offsets[i + 1] - c.offsets[i]; }
    }
    /// `get_column_offset` with the default arguments.
    ///
    /// Uses `column_index = -1`; [`get_column_offset_with`](Self::get_column_offset_with) takes every argument.
    pub fn get_column_offset(&self) -> f32 { self.get_column_offset_with(-1) }
    /// [`get_column_offset`](Self::get_column_offset) with every argument.
    pub fn get_column_offset_with(&self, column_index: i32) -> f32 {
        if !self.columns.is_active { return 0.0; }
        let col = if column_index < 0 { self.columns.current } else { column_index };
        if col < 0 || col > self.columns.count { return 0.0; }
        self.columns.offsets[col as usize] - self.columns.start_x
    }
    pub fn set_column_offset(&mut self, column_index: i32, offset_x: f32) {
        if !self.columns.is_active { return; }
        let c = &mut self.columns;
        let col = if column_index < 0 { c.current } else { column_index };
        if col < 1 || col >= c.count { return; }
        let lo = c.offsets[col as usize - 1] + c.min_column_width;
        let hi = c.offsets[col as usize + 1] - c.min_column_width;
        c.offsets[col as usize] = clampf(c.start_x + offset_x, lo, maxf(lo, hi));
        for i in 0..c.count as usize { c.widths[i] = c.offsets[i + 1] - c.offsets[i]; }
    }

    // -----------------------------------------------------------------------
    // Clip rects
    // -----------------------------------------------------------------------

    /// `push_clip_rect` with the default arguments.
    ///
    /// Uses `intersect_with_current = true`; [`push_clip_rect_with`](Self::push_clip_rect_with) takes every argument.
    pub fn push_clip_rect(&mut self, clip_min: Vec2, clip_max: Vec2) { self.push_clip_rect_with(clip_min, clip_max, true) }
    /// [`push_clip_rect`](Self::push_clip_rect) with every argument.
    pub fn push_clip_rect_with(&mut self, clip_min: Vec2, clip_max: Vec2, intersect_with_current: bool) {
        let Some(wi) = self.current_window else { return };
        let w = self.win_mut(wi);
        w.draw_list.push_clip_rect_with(Rect::new(clip_min, clip_max), intersect_with_current);
        let prev = w.clip_rect;
        w.clip_rect_stack.push(prev);
        w.clip_rect = if intersect_with_current { Rect::new(clip_min, clip_max).intersect(prev) } else { Rect::new(clip_min, clip_max) };
    }

    pub fn pop_clip_rect(&mut self) {
        let Some(wi) = self.current_window else { return };
        let w = self.win_mut(wi);
        w.draw_list.pop_clip_rect();
        if let Some(c) = w.clip_rect_stack.pop() { w.clip_rect = c; }
    }

    // -----------------------------------------------------------------------
    // Text wrap / item flags / disabled / button repeat stacks
    // -----------------------------------------------------------------------

    /// Wrap text at `wrap_pos_x` (window-local; 0 = content edge, < 0 = off).
    ///
    /// Uses `wrap_pos_x = 0.0`; [`push_text_wrap_pos_with`](Self::push_text_wrap_pos_with) takes every argument.
    pub fn push_text_wrap_pos(&mut self) { self.push_text_wrap_pos_with(0.0) }
    /// [`push_text_wrap_pos`](Self::push_text_wrap_pos) with every argument.
    ///
    /// Wrap text at `wrap_pos_x` (window-local; 0 = content edge, < 0 = off).
    pub fn push_text_wrap_pos_with(&mut self, wrap_pos_x: f32) { self.text_wrap_pos_stack.push(wrap_pos_x); }
    pub fn pop_text_wrap_pos(&mut self) {
        debug_assert!(!self.text_wrap_pos_stack.is_empty(), "pop_text_wrap_pos(): stack underflow");
        self.text_wrap_pos_stack.pop();
    }

    fn refresh_item_flags(&mut self) {
        let mut flags = ITEM_FLAGS_DEFAULT;
        let mut decided = 0u32;
        for e in self.item_flags_stack.iter().rev() {
            let bits = e.option & !decided;
            decided |= e.option;
            flags = if e.enabled { flags | bits } else { flags & !bits };
        }
        self.item_flags = flags;
    }

    /// Pushes an item flag (`ITEM_FLAG_*`); the innermost push of a bit wins.
    pub fn push_item_flag(&mut self, option: u32, enabled: bool) {
        self.item_flags_stack.push(ItemFlagEntry { option, enabled });
        self.refresh_item_flags();
        if option & ITEM_FLAG_DISABLED != 0 && enabled { self.begin_disabled(); }
    }

    pub fn pop_item_flag(&mut self) {
        debug_assert!(!self.item_flags_stack.is_empty(), "pop_item_flag(): stack underflow");
        let Some(e) = self.item_flags_stack.pop() else { return };
        self.refresh_item_flags();
        if e.option & ITEM_FLAG_DISABLED != 0 && e.enabled { self.end_disabled(); }
    }

    /// Items until `end_disabled()` are greyed out and ignore input.
    ///
    /// Uses `disabled = true`; [`begin_disabled_with`](Self::begin_disabled_with) takes every argument.
    pub fn begin_disabled(&mut self) { self.begin_disabled_with(true) }
    /// [`begin_disabled`](Self::begin_disabled) with every argument.
    ///
    /// Items until `end_disabled()` are greyed out and ignore input.
    pub fn begin_disabled_with(&mut self, disabled: bool) {
        self.disabled_stack.push(disabled);
        if disabled {
            self.disabled_count += 1;
            let a = self.style.alpha * self.style.disabled_alpha;
            self.push_style_var(StyleVar::Alpha, a);
        }
    }

    pub fn end_disabled(&mut self) {
        debug_assert!(!self.disabled_stack.is_empty(), "end_disabled() without begin_disabled()");
        let Some(was) = self.disabled_stack.pop() else { return };
        if was {
            self.disabled_count -= 1;
            self.pop_style_var();
        }
    }

    pub fn push_button_repeat(&mut self, repeat: bool) { self.button_repeat_stack.push(repeat); }
    pub fn pop_button_repeat(&mut self) {
        debug_assert!(!self.button_repeat_stack.is_empty(), "pop_button_repeat(): stack underflow");
        self.button_repeat_stack.pop();
    }

    // -----------------------------------------------------------------------
    // Metrics
    // -----------------------------------------------------------------------

    pub fn get_text_line_height(&self) -> f32 { self.style.font_size }
    pub fn get_text_line_height_with_spacing(&self) -> f32 { self.style.font_size + self.style.item_spacing.y }
    pub fn get_frame_height(&self) -> f32 { self.style.font_size + self.style.frame_padding.y * 2.0 }
    pub fn get_frame_height_with_spacing(&self) -> f32 { self.get_frame_height() + self.style.item_spacing.y }

    /// Internal: draw a line in the current window (used by helpers).
    #[allow(dead_code)]
    pub(crate) fn window_line(&mut self, wi: WinIdx, a: Vec2, b: Vec2, col: crate::core::types::Color, thickness: f32) {
        self.dl(DrawTarget::Window(wi)).add_line_with(a, b, col, thickness);
    }
}

#[allow(dead_code)]
fn _unused(_: f32) -> f32 { minf(0.0, 0.0) }
