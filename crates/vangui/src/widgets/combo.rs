//! Combo boxes, list boxes and selectables (port of `src/widgets/vg_combo.vg`).

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, ChildFlags, ComboFlags, SelectableFlags, WindowFlags, ITEM_FLAG_AUTO_CLOSE_POPUPS};
use crate::core::helpers::ListClipper;
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::maxf;
use crate::core::style_types::{Dir, StyleColor, StyleVar};
use crate::core::types::{Rect, Vec2};
use crate::core::window_state::WindowKind;
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

impl Context {
    /// A full-width highlightable line; true when clicked. Inside a popup a
    /// click closes it (unless `DONT_CLOSE_POPUPS`).
    ///
    /// Uses `selected = false`, `flags = SelectableFlags::NONE`, `size = Vec2::ZERO`; [`selectable_with`](Self::selectable_with) takes every argument.
    pub fn selectable(&mut self, label: &str) -> bool { self.selectable_with(label, false, SelectableFlags::NONE, Vec2::ZERO) }
    /// [`selectable`](Self::selectable) with every argument.
    ///
    /// A full-width highlightable line; true when clicked. Inside a popup a
    /// click closes it (unless `DONT_CLOSE_POPUPS`).
    pub fn selectable_with(&mut self, label: &str, selected: bool, flags: SelectableFlags, size: Vec2) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let tsz = self.calc_text_size_with(vis, false, 0.0);
        let pos = self.win(wi).cursor;
        let h = if size.y > 0.0 { size.y } else { tsz.y };
        let min_w = if size.x > 0.0 { size.x } else { tsz.x };
        self.item_size(Vec2::new(min_w, h), -1.0);

        // The highlight spans the full content width and fills the item spacing gaps.
        let right = if size.x > 0.0 {
            pos.x + size.x
        } else {
            maxf(pos.x + min_w, if self.columns.is_active { self.get_content_region_avail().x + pos.x } else { self.line_max_x(wi) })
        };
        let hx = (self.style.item_spacing.x * 0.5).floor();
        let hy = (self.style.item_spacing.y * 0.5).floor();
        let span_x = size.x <= 0.0;
        let mut bb = Rect::from_coords(pos.x - if span_x { hx } else { 0.0 }, pos.y - hy, right + if span_x { hx } else { 0.0 }, pos.y + h + hy);
        let span_row = if flags.intersects(SelectableFlags::SPAN_ALL_COLUMNS) { self.table_span_row_push() } else { None };
        if let Some((x0, x1)) = span_row {
            bb.min.x = x0;
            bb.max.x = x1;
        }

        let disabled = flags.intersects(SelectableFlags::DISABLED);
        if disabled {
            self.begin_disabled();
        }
        self.item_add(id, bb);
        let mut bf = ButtonFlags::NONE;
        if flags.intersects(SelectableFlags::ALLOW_DOUBLE_CLICK) {
            bf |= ButtonFlags::PRESSED_ON_DOUBLE_CLICK;
        }
        let (mut pressed, mut hovered, held) = self.button_behavior(bb, id, bf);
        if flags.intersects(SelectableFlags::ALLOW_DOUBLE_CLICK) && !pressed && hovered && self.input.is_mouse_released(MouseButton::Left) {
            pressed = true;
        }
        if flags.intersects(SelectableFlags::SELECT_ON_NAV) && !disabled && self.nav_moved_this_frame && self.nav_focused_id == id {
            pressed = true;
        }
        if disabled {
            self.end_disabled();
        }
        if flags.intersects(SelectableFlags::HIGHLIGHT) {
            hovered = true;
        }

        if !self.is_clipped(bb) {
            let t = DrawTarget::Window(wi);
            if hovered || selected || held {
                let c = if held { StyleColor::HeaderActive } else if hovered { StyleColor::HeaderHovered } else { StyleColor::Header };
                let col = self.style_color(c, 1.0);
                let r = self.style.frame_rounding * 0.5;
                self.dl(t).add_rect_filled_with(bb.min, bb.max, col, r, DrawFlags::NONE);
            }
            let tc = self.style_color(if disabled { StyleColor::TextDisabled } else { StyleColor::Text }, 1.0);
            let al = self.style.selectable_text_align;
            let tp = Vec2::new(pos.x + maxf(0.0, (right - pos.x - tsz.x) * al.x), pos.y + (h - tsz.y) * if size.y > 0.0 { al.y } else { 0.5 });
            self.dl_text(t, tp, tc, vis.as_bytes(), 0.0);
        }
        if span_row.is_some() {
            self.table_span_row_pop();
        }

        if self.multi_select_active && self.next_item_selection_user_data >= 0 {
            // Inside a multi-select scope the item reports a change of selection.
            let idx = self.next_item_selection_user_data;
            pressed = !disabled && self.multi_select_item(idx, selected, bb, hovered, pressed);
            self.next_item_selection_user_data = -1;
        }
        if pressed {
            self.mark_item_edited(id);
            // Selecting inside a popup closes it (combo / context menu behaviour).
            let w = self.win(wi);
            let rk = w.root.map_or(w.kind, |r| self.win(r).kind);
            if !flags.intersects(SelectableFlags::DONT_CLOSE_POPUPS)
                && self.item_flags & ITEM_FLAG_AUTO_CLOSE_POPUPS != 0
                && !self.begin_popup_stack.is_empty()
                && rk != WindowKind::Regular
                && rk != WindowKind::Child
            {
                self.close_current_popup();
            }
        }
        pressed && !disabled
    }

    /// Selectable that toggles `*p_selected` when clicked.
    pub fn selectable_toggle(&mut self, label: &str, p_selected: &mut bool, flags: SelectableFlags, size: Vec2) -> bool {
        if self.selectable_with(label, *p_selected, flags, size) {
            *p_selected = !*p_selected;
            return true;
        }
        false
    }

    /// Combo frame showing `preview`; true while its popup is open (fill it,
    /// then call [`Context::end_combo`]).
    ///
    /// Uses `flags = ComboFlags::NONE`; [`begin_combo_with`](Self::begin_combo_with) takes every argument.
    pub fn begin_combo(&mut self, label: &str, preview: &str) -> bool { self.begin_combo_with(label, preview, ComboFlags::NONE) }
    /// [`begin_combo`](Self::begin_combo) with every argument.
    ///
    /// Combo frame showing `preview`; true while its popup is open (fill it,
    /// then call [`Context::end_combo`]).
    pub fn begin_combo_with(&mut self, label: &str, preview: &str, flags: ComboFlags) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let popup = hash_str("##ComboPopup", id);
        let vis = visible_label(label);
        let lw = self.calc_text_size_with(vis, false, 0.0).x;
        let fp = self.style.frame_padding;
        let frame_h = self.style.font_size + fp.y * 2.0;
        let arrow_w = if flags.intersects(ComboFlags::NO_ARROW_BUTTON) { 0.0 } else { frame_h };
        let width = if flags.intersects(ComboFlags::NO_PREVIEW) {
            arrow_w
        } else if flags.intersects(ComboFlags::WIDTH_FIT_PREVIEW) {
            self.calc_text_size_with(preview, true, 0.0).x + fp.x * 2.0 + arrow_w
        } else {
            self.calc_item_width()
        };
        let pos = self.win(wi).cursor;
        let frame = Rect::new(pos, Vec2::new(pos.x + width, pos.y + frame_h));
        let isp = self.style.item_inner_spacing.x;
        let total = Rect::new(pos, Vec2::new(frame.max.x + if lw > 0.0 { isp + lw } else { 0.0 }, frame.max.y));
        self.item_size_framed(total.size());
        self.item_add(id, frame);

        let (pressed, hovered, _held) = self.button_behavior(frame, id, ButtonFlags::PRESSED_ON_CLICK);
        let level = self.begin_popup_stack.len();
        let mut open = level < self.open_popup_stack.len() && self.open_popup_stack[level].id == popup;
        if pressed {
            if open {
                self.close_popups_over(level);
            } else {
                self.open_popup_ex(popup, false);
            }
            open = !open;
        }

        // Render.
        if !self.is_clipped(total) {
            let t = DrawTarget::Window(wi);
            let bg = self.style_color(if hovered || open { StyleColor::FrameBgHovered } else { StyleColor::FrameBg }, 1.0);
            let r = self.style.frame_rounding;
            if arrow_w < width {
                self.dl(t).add_rect_filled_with(frame.min, Vec2::new(frame.max.x - arrow_w, frame.max.y), bg, r, DrawFlags::ROUND_CORNERS_LEFT);
            }
            if arrow_w > 0.0 {
                let ac = self.style_color(if hovered || open { StyleColor::ButtonHovered } else { StyleColor::Button }, 1.0);
                let corners = if width <= arrow_w { DrawFlags::ROUND_CORNERS_ALL } else { DrawFlags::ROUND_CORNERS_RIGHT };
                self.dl(t).add_rect_filled_with(Vec2::new(frame.max.x - arrow_w, frame.min.y), frame.max, ac, r, corners);
                let tc = self.style_color(StyleColor::Text, 1.0);
                self.render_arrow(t, Vec2::new(frame.max.x - arrow_w + fp.y, frame.min.y + fp.y), tc, Dir::Down, 1.0);
            }
            let fbs = self.style.frame_border_size;
            if fbs > 0.0 {
                let bc = self.style_color(StyleColor::Border, 1.0);
                self.dl(t).add_rect_with(frame.min, frame.max, bc, r, fbs, DrawFlags::NONE);
            }
            if !preview.is_empty() && !flags.intersects(ComboFlags::NO_PREVIEW) {
                let clip = Rect::new(frame.min, Vec2::new(frame.max.x - arrow_w - fp.x * 0.5, frame.max.y));
                self.render_text_clipped(t, Vec2::new(frame.min.x + fp.x, frame.min.y + fp.y), clip.max, preview, Vec2::ZERO, Some(clip));
            }
            if lw > 0.0 {
                let tc = self.style_color(StyleColor::Text, 1.0);
                self.dl_text(t, Vec2::new(frame.max.x + isp, frame.min.y + fp.y), tc, vis.as_bytes(), 0.0);
            }
        }
        if !open {
            return false;
        }

        // Popup: below the frame, at least as wide, height limited by flags.
        let mut max_items = 8.0f32;
        if flags.intersects(ComboFlags::HEIGHT_SMALL) {
            max_items = 4.0;
        } else if flags.intersects(ComboFlags::HEIGHT_LARGE) {
            max_items = 20.0;
        } else if flags.intersects(ComboFlags::HEIGHT_LARGEST) {
            max_items = 1000.0;
        }
        if self.next_combo_max_items > 0 {
            max_items = self.next_combo_max_items as f32;
            self.next_combo_max_items = 0;
        }
        let st = &self.style;
        let max_h = (st.font_size + st.item_spacing.y) * max_items - st.item_spacing.y + st.window_padding.y * 2.0;
        self.set_next_window_pos(Vec2::new(frame.min.x, frame.max.y + 1.0), crate::core::flags::Cond::Always);
        self.set_next_window_size_constraints(Vec2::new(width, 0.0), Vec2::new(3.0e4, max_h));
        self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::ComboBox, None, None)
    }

    /// Ends the popup of a [`Context::begin_combo`] that returned true.
    pub fn end_combo(&mut self) { self.end_popup(); }

    /// Combo over a list of strings; true when the selection changed
    /// (`popup_max_height` = visible items, -1 = default).
    ///
    /// Uses `popup_max_height = -1`; [`combo_with`](Self::combo_with) takes every argument.
    pub fn combo(&mut self, label: &str, current_item: &mut i32, items: &[&str]) -> bool { self.combo_with(label, current_item, items, -1) }
    /// [`combo`](Self::combo) with every argument.
    ///
    /// Combo over a list of strings; true when the selection changed
    /// (`popup_max_height` = visible items, -1 = default).
    pub fn combo_with(&mut self, label: &str, current_item: &mut i32, items: &[&str], popup_max_height: i32) -> bool {
        if items.is_empty() {
            return false;
        }
        let cur = *current_item;
        let preview = if cur >= 0 && (cur as usize) < items.len() { items[cur as usize] } else { "" };
        if popup_max_height > 0 {
            self.next_combo_max_items = popup_max_height;
        }
        if !self.begin_combo(label, preview) {
            return false;
        }
        let mut changed = false;
        for (i, item) in items.iter().enumerate() {
            self.push_id_int(i as i32);
            let sel = i as i32 == cur;
            if self.selectable_with(item, sel, SelectableFlags::NONE, Vec2::ZERO) {
                *current_item = i as i32;
                changed = true;
            }
            if sel {
                self.set_item_default_focus();
            }
            self.pop_id();
        }
        self.end_combo();
        if changed {
            let id = self.item_state.last_item_id;
            self.mark_item_edited(id);
        }
        changed
    }

    /// Combo whose items come from a function (the C++ getter + user data);
    /// rows are clipped, so huge lists are cheap.
    pub fn combo_with_getter<'a>(&mut self, label: &str, current_item: &mut i32, getter: &dyn Fn(i32) -> Option<&'a str>, items_count: i32,
                                 popup_max_height: i32) -> bool {
        if items_count <= 0 {
            return false;
        }
        let cur = *current_item;
        let pv = if cur >= 0 && cur < items_count { getter(cur) } else { None };
        if popup_max_height > 0 {
            self.next_combo_max_items = popup_max_height;
        }
        if !self.begin_combo(label, pv.unwrap_or("")) {
            return false;
        }
        let mut changed = false;
        let mut clip = ListClipper::default();
        clip.begin(self, items_count, -1.0);
        while clip.step(self) {
            for i in clip.display_start..clip.display_end {
                self.push_id_int(i);
                let sel = i == cur;
                if self.selectable_with(getter(i).unwrap_or(""), sel, SelectableFlags::NONE, Vec2::ZERO) {
                    *current_item = i;
                    changed = true;
                }
                if sel {
                    self.set_item_default_focus();
                }
                self.pop_id();
            }
        }
        self.end_combo();
        if changed {
            let id = self.item_state.last_item_id;
            self.mark_item_edited(id);
        }
        changed
    }

    /// A framed scrolling region for selectables; call
    /// [`Context::end_list_box`] only when it returns true.
    ///
    /// Uses `size = Vec2::ZERO`; [`begin_list_box_with`](Self::begin_list_box_with) takes every argument.
    pub fn begin_list_box(&mut self, label: &str) -> bool { self.begin_list_box_with(label, Vec2::ZERO) }
    /// [`begin_list_box`](Self::begin_list_box) with every argument.
    ///
    /// A framed scrolling region for selectables; call
    /// [`Context::end_list_box`] only when it returns true.
    pub fn begin_list_box_with(&mut self, label: &str, size: Vec2) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let vis = visible_label(label);
        let lw = self.calc_text_size_with(vis, false, 0.0).x;
        let width = if size.x > 0.0 { size.x } else { self.calc_item_width() };
        let st = &self.style;
        let height = if size.y > 0.0 { size.y } else { ((st.font_size + st.item_spacing.y) * 7.25 + st.frame_padding.y * 2.0).floor() };
        let (isp, fp) = (st.item_inner_spacing.x, st.frame_padding);
        let pos = self.win(wi).cursor;
        if lw > 0.0 {
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(DrawTarget::Window(wi), Vec2::new(pos.x + width + isp, pos.y + fp.y), tc, vis.as_bytes(), 0.0);
        }
        let fbg = self.style_color(StyleColor::FrameBg, 1.0);
        self.push_style_color(StyleColor::ChildBg, fbg);
        self.push_style_var_vec2(StyleVar::WindowPadding, fp);
        let vis_child = self.begin_child_with(label, Vec2::new(width, height), ChildFlags::BORDERS, WindowFlags::NONE);
        self.pop_style_var();
        self.pop_style_color();
        self.list_box_label_w.push(if lw > 0.0 { lw + isp } else { 0.0 });
        // Contract: call end_list_box() only when this returns true.
        if !vis_child {
            self.end_list_box();
            return false;
        }
        true
    }

    pub fn end_list_box(&mut self) {
        self.end_child();
        if let Some(lw) = self.list_box_label_w.pop() {
            if let Some(w) = self.current_window {
                let r = self.item_state.last_item_rect.max.x + lw;
                let win = self.win_mut(w);
                win.cursor_max_x = maxf(win.cursor_max_x, r);
            }
        }
    }

    /// List box over a list of strings (`height_items` -1 = up to 7 rows).
    ///
    /// Uses `height_items = -1`; [`list_box_with`](Self::list_box_with) takes every argument.
    pub fn list_box(&mut self, label: &str, current_item: &mut i32, items: &[&str]) -> bool { self.list_box_with(label, current_item, items, -1) }
    /// [`list_box`](Self::list_box) with every argument.
    ///
    /// List box over a list of strings (`height_items` -1 = up to 7 rows).
    pub fn list_box_with(&mut self, label: &str, current_item: &mut i32, items: &[&str], height_items: i32) -> bool {
        let n = items.len() as i32;
        let rows = if height_items > 0 { height_items as f32 } else { (n as f32).min(7.0) + 0.25 };
        let st = &self.style;
        let h = ((st.font_size + st.item_spacing.y) * rows + st.frame_padding.y * 2.0).floor();
        if !self.begin_list_box_with(label, Vec2::new(0.0, h)) {
            return false;
        }
        let mut changed = false;
        for (i, item) in items.iter().enumerate() {
            self.push_id_int(i as i32);
            if self.selectable_with(item, i as i32 == *current_item, SelectableFlags::NONE, Vec2::ZERO) {
                *current_item = i as i32;
                changed = true;
            }
            self.pop_id();
        }
        self.end_list_box();
        changed
    }

    /// List box whose items come from a function; rows are clipped.
    pub fn list_box_with_getter<'a>(&mut self, label: &str, current_item: &mut i32, getter: &dyn Fn(i32) -> Option<&'a str>,
                                    items_count: i32, height_items: i32) -> bool {
        if items_count < 0 {
            return false;
        }
        let rows = if height_items > 0 { height_items as f32 } else { (items_count as f32).min(7.0) + 0.25 };
        let st = &self.style;
        let h = ((st.font_size + st.item_spacing.y) * rows + st.frame_padding.y * 2.0).floor();
        if !self.begin_list_box_with(label, Vec2::new(0.0, h)) {
            return false;
        }
        let mut changed = false;
        let mut clip = ListClipper::default();
        clip.begin(self, items_count, -1.0);
        while clip.step(self) {
            for i in clip.display_start..clip.display_end {
                self.push_id_int(i);
                if self.selectable_with(getter(i).unwrap_or(""), i == *current_item, SelectableFlags::NONE, Vec2::ZERO) {
                    *current_item = i;
                    changed = true;
                }
                self.pop_id();
            }
        }
        self.end_list_box();
        changed
    }
}
