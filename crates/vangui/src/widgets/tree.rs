//! Tree nodes and collapsing headers (port of `src/widgets/vg_tree.vg`).
//!
//! Open state is stored per context in a [`StateStorage`] keyed by node ID
//! (or the storage set with [`Context::set_state_storage`]), so it survives
//! frames and can be saved / restored.

use crate::core::context::{Context, DrawTarget, TreeLevel};
use crate::core::flags::{ButtonFlags, Cond};
use crate::core::id::{hash_ptr, hash_str};
use crate::core::math::maxf;
use crate::core::state_storage::StateStorage;
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{Id, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::core::flags::TreeNodeFlags;
use crate::text::layout::visible_label;

/// Lines drawn for a level: explicit DRAW_LINES_* flags win over the style default.
fn tree_line_mode(style_tree_lines_flags: u32, flags: TreeNodeFlags) -> u32 {
    let mask = (TreeNodeFlags::DRAW_LINES_NONE | TreeNodeFlags::DRAW_LINES_FULL | TreeNodeFlags::DRAW_LINES_TO_NODES).bits();
    let f = flags.bits() & mask;
    let m = if f != 0 { f } else { style_tree_lines_flags & mask };
    if m & TreeNodeFlags::DRAW_LINES_NONE.bits() != 0 { 0 } else { m }
}

impl Context {
    fn open_storage(&mut self) -> &mut StateStorage {
        match self.user_state_storage.as_mut() {
            Some(s) => s,
            None => &mut self.state_storage,
        }
    }

    /// Redirects tree-node open state to `storage` (None = the context's own).
    /// The previous user storage, if any, is returned.
    pub fn set_state_storage(&mut self, storage: Option<StateStorage>) -> Option<StateStorage> {
        core::mem::replace(&mut self.user_state_storage, storage)
    }

    /// The storage tree nodes use (the user's one when set).
    pub fn get_state_storage(&mut self) -> &mut StateStorage { self.open_storage() }

    /// Uses `id` (instead of the node's own ID) as the open-state key of the next node.
    pub fn set_next_item_storage_id(&mut self, id: Id) { self.next_item_storage_id = id; }

    pub fn tree_node_get_open(&self, id: Id) -> bool {
        self.user_state_storage.as_ref().unwrap_or(&self.state_storage).get_bool(id, false)
    }
    pub fn tree_node_set_open(&mut self, id: Id, open: bool) { self.open_storage().set_bool(id, open); }

    /// Opens / closes the next tree node or collapsing header.
    pub fn set_next_item_open(&mut self, is_open: bool, cond: Cond) {
        self.next_item_open = is_open;
        self.next_item_open_set = true;
        self.next_item_open_cond = cond;
    }

    fn tree_push_level(&mut self, id: Id, line_flags: u32, x: f32, y0: f32) {
        let w = self.current_window;
        self.tree_stack.push(TreeLevel { id, line_flags, x, y0, last_child_y: y0, window: w });
    }

    /// Indents and pushes `str_id` (a tree level without a node).
    pub fn tree_push(&mut self, str_id: &str) {
        self.indent();
        self.push_id(str_id);
        self.tree_push_level(Id::NONE, 0, 0.0, 0.0);
    }

    fn tree_push_id_lines(&mut self, id: Id, line_flags: u32, x: f32, y0: f32) {
        self.indent();
        self.id_stack.push(id);
        self.tree_push_level(id, line_flags, x, y0);
    }

    pub fn tree_push_id(&mut self, id: Id) { self.tree_push_id_lines(id, 0, 0.0, 0.0); }

    /// Closes a level opened by a tree node (or `tree_push`), drawing its hierarchy line.
    pub fn tree_pop(&mut self) {
        if let Some(lv) = self.tree_stack.pop() {
            if let (true, Some(w)) = (lv.line_flags != 0, self.current_window) {
                if Some(w) == lv.window {
                    let full = lv.line_flags & TreeNodeFlags::DRAW_LINES_FULL.bits() != 0;
                    let y1 = if full { self.win(w).cursor.y - self.style.item_spacing.y } else { lv.last_child_y };
                    if y1 > lv.y0 {
                        let c = self.style_color(StyleColor::TreeLines, 1.0);
                        let th = self.style.tree_lines_size;
                        self.win_mut(w).draw_list.add_line_with(Vec2::new(lv.x, lv.y0), Vec2::new(lv.x, y1), c, th);
                    }
                }
            }
        }
        self.unindent();
        self.pop_id();
    }

    fn tree_node_behavior(&mut self, id: Id, label: &str, flags: TreeNodeFlags) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let framed = flags.intersects(TreeNodeFlags::FRAMED);
        let leaf = flags.intersects(TreeNodeFlags::LEAF);
        let vis = visible_label(label);
        let tsz = self.calc_text_size_with(vis, false, 0.0);
        let st = &self.style;
        let pad_y = if framed || flags.intersects(TreeNodeFlags::FRAME_PADDING) { st.frame_padding.y } else { (st.frame_padding.y * 0.5).floor() };
        let h = tsz.y + pad_y * 2.0;
        let arrow_w = st.font_size;
        let (fp, isx, wpx) = (st.frame_padding, st.item_inner_spacing.x, st.window_padding.x);
        let pos = self.win(wi).cursor;

        // Open state (persistent), with next-item / default-open overrides.
        let key = if self.next_item_storage_id != Id::NONE { self.next_item_storage_id } else { id };
        self.next_item_storage_id = Id::NONE;
        // Once / FirstUseEver only apply to a node with no stored state;
        // Appearing also when the node was not drawn last frame.
        let mut apply = self.next_item_open_set;
        if apply && (self.next_item_open_cond == Cond::Once || self.next_item_open_cond == Cond::FirstUseEver) {
            apply = !self.open_storage().has_bool(key);
        }
        if apply && self.next_item_open_cond == Cond::Appearing {
            // Only nodes that ask for Appearing are tracked, in a set rebuilt
            // every frame: changing IDs can never grow it.
            apply = !self.tree_appearing_prev.contains(&key.0);
            if self.tree_appearing_cur.len() < 4096 {
                self.tree_appearing_cur.insert(key.0);
            }
        }
        self.next_item_open_set = false;
        let mut open = if apply {
            let o = self.next_item_open;
            self.open_storage().set_bool(key, o);
            o
        } else {
            // Nothing is stored until the user (or the app) changes the state,
            // so trees whose ids change every frame do not grow the storage.
            let d = flags.intersects(TreeNodeFlags::DEFAULT_OPEN);
            self.open_storage().get_bool(key, d)
        };
        if leaf {
            open = true;
        }
        // Logging with an auto-open depth opens nodes down to that depth.
        if !open
            && self.log_active
            && self.log_auto_open_depth >= 0
            && !flags.intersects(TreeNodeFlags::NO_AUTO_OPEN_ON_LOG)
            && (self.tree_stack.len() as i32) < self.log_auto_open_depth
        {
            open = true;
        }

        // Frame / hit area: framed nodes and SPAN_FULL_WIDTH / SPAN_AVAIL_WIDTH
        // run to the right edge, SPAN_FULL_WIDTH also back over the indent; in
        // a table SPAN_ALL_COLUMNS covers the whole row.
        let span_full = flags.intersects(TreeNodeFlags::SPAN_FULL_WIDTH);
        let span = framed || span_full || flags.intersects(TreeNodeFlags::SPAN_AVAIL_WIDTH);
        let right = if span { maxf(self.line_max_x(wi), pos.x + arrow_w + tsz.x) } else { pos.x + arrow_w + isx + tsz.x + fp.x };
        let mut left = if framed { pos.x - wpx * 0.5 + 1.0 } else { pos.x };
        if span_full && !framed {
            let w = self.win(wi);
            left = crate::core::math::minf(left, if w.cell_min_x >= 0.0 { w.cell_min_x } else { w.content_region.min.x });
        }
        let mut frame = Rect::from_coords(left, pos.y, if framed { right + wpx * 0.5 - 1.0 } else { right }, pos.y + h);
        let span_row = if flags.intersects(TreeNodeFlags::SPAN_ALL_COLUMNS) || flags.intersects(TreeNodeFlags::LABEL_SPAN_ALL_COLUMNS) {
            self.table_span_row_push()
        } else {
            None
        };
        if let (Some((x0, x1)), true) = (span_row, flags.intersects(TreeNodeFlags::SPAN_ALL_COLUMNS)) {
            frame.min.x = x0;
            frame.max.x = x1;
        }
        self.item_size(Vec2::new(right - pos.x, h), -1.0);
        if flags.intersects(TreeNodeFlags::ALLOW_OVERLAP) {
            self.set_next_item_allow_overlap();
        }
        self.item_add(id, frame);

        // Hierarchy lines: a stub from the parent's line to this node.
        let mid_y = pos.y + h * 0.5;
        if let Some(parent) = self.tree_stack.last_mut() {
            if parent.window == Some(wi) && parent.line_flags & TreeNodeFlags::DRAW_LINES_TO_NODES.bits() != 0 {
                parent.last_child_y = mid_y;
                let px = parent.x;
                let c = self.style_color(StyleColor::TreeLines, 1.0);
                let th = self.style.tree_lines_size;
                self.win_mut(wi).draw_list.add_line_with(Vec2::new(px, mid_y), Vec2::new(pos.x - isx * 0.5, mid_y), c, th);
            }
        }

        let mut bf = if flags.intersects(TreeNodeFlags::ALLOW_OVERLAP) { ButtonFlags::ALLOW_OVERLAP } else { ButtonFlags::NONE };
        if flags.intersects(TreeNodeFlags::OPEN_ON_DOUBLE_CLICK) {
            bf |= ButtonFlags::PRESSED_ON_DOUBLE_CLICK;
        }
        let (mut pressed, hovered, held) = self.button_behavior(frame, id, bf);
        let arrow = Rect::new(frame.min, Vec2::new(pos.x + arrow_w + fp.x, frame.max.y));
        if self.multi_select_active && self.next_item_selection_user_data >= 0 {
            let on_arrow = arrow.contains(self.input.mouse_pos);
            let idx = self.next_item_selection_user_data;
            let _ = self.multi_select_item(idx, flags.intersects(TreeNodeFlags::SELECTED), frame, hovered && !on_arrow, pressed && !on_arrow);
            self.next_item_selection_user_data = -1;
            pressed = pressed && on_arrow; // only the arrow opens / closes
        }
        if flags.intersects(TreeNodeFlags::OPEN_ON_ARROW) && pressed && !arrow.contains(self.input.mouse_pos) {
            pressed = false;
        }
        // Dragging something over a closed node for a moment opens it.
        if !leaf && !open {
            let over = frame.intersect(self.win(wi).clip_rect).contains(self.input.mouse_pos) && self.hovered_window == Some(wi);
            if self.drag_drop_hold_to_open(id, over) {
                pressed = true;
            }
        }
        if pressed && !leaf {
            open = !open;
            self.open_storage().set_bool(key, open);
            self.item_state.toggled = true;
        }
        // Left on this node (closed, or a leaf) jumps to the parent node.
        if flags.intersects(TreeNodeFlags::NAV_LEFT_JUMPS_TO_PARENT) && (!open || leaf) && self.nav_items.last().is_some_and(|n| n.id == id) {
            if let Some(parent) = self.tree_stack.iter().rev().find(|l| l.id != Id::NONE).map(|l| l.id) {
                if let Some(n) = self.nav_items.last_mut() {
                    n.left_parent = parent;
                }
            }
        }

        // Render.
        if !self.is_clipped(frame) {
            let t = DrawTarget::Window(wi);
            let selected = flags.intersects(TreeNodeFlags::SELECTED);
            let c = if held { StyleColor::HeaderActive } else if hovered { StyleColor::HeaderHovered } else { StyleColor::Header };
            if framed {
                let col = self.style_color(c, 1.0);
                let r = self.style.frame_rounding;
                self.render_frame(t, frame.min, frame.max, col, true, r);
            } else if hovered || selected || held {
                let col = self.style_color(c, 1.0);
                let r = self.style.frame_rounding * 0.5;
                self.dl(t).add_rect_filled_with(frame.min, frame.max, col, r, DrawFlags::NONE);
            }
            let tc = self.style_color(StyleColor::Text, 1.0);
            let arrow_pos = Vec2::new(pos.x + if framed { fp.x * 0.25 } else { 0.0 }, pos.y + pad_y);
            if flags.intersects(TreeNodeFlags::BULLET) {
                self.dl(t).add_circle_filled(Vec2::new(arrow_pos.x + arrow_w * 0.5, arrow_pos.y + tsz.y * 0.5), arrow_w * 0.14, tc);
            } else if !leaf {
                self.render_arrow(t, arrow_pos, tc, if open { Dir::Down } else { Dir::Right }, 0.8);
            }
            let tx = pos.x + arrow_w + if framed { fp.x * 0.5 } else { isx * 0.5 };
            self.dl_text(t, Vec2::new(tx, pos.y + pad_y), tc, vis.as_bytes(), 0.0);
        }

        if span_row.is_some() {
            self.table_span_row_pop();
        }
        if open && !flags.intersects(TreeNodeFlags::NO_TREE_PUSH_ON_OPEN) {
            let lines = if leaf { 0 } else { tree_line_mode(self.style.tree_lines_flags, flags) };
            self.tree_push_id_lines(id, lines, pos.x + arrow_w * 0.5, pos.y + h);
        }
        open
    }

    /// A tree node; when it returns true, emit the children then call [`Context::tree_pop`].
    ///
    /// Uses `flags = TreeNodeFlags::NONE`; [`tree_node_with`](Self::tree_node_with) takes every argument.
    pub fn tree_node(&mut self, label: &str) -> bool { self.tree_node_with(label, TreeNodeFlags::NONE) }
    /// [`tree_node`](Self::tree_node) with every argument.
    ///
    /// A tree node; when it returns true, emit the children then call [`Context::tree_pop`].
    pub fn tree_node_with(&mut self, label: &str, flags: TreeNodeFlags) -> bool { self.tree_node_ex(label, flags) }

    /// Tree node showing `label` under the stable id `str_id` (`tree_node_fmt`,
    /// the 1.x printf form: the label becomes "label###str_id", so it can change
    /// without closing the node). Callers format the label with `format!`.
    pub fn tree_node_fmt(&mut self, str_id: &str, label: &str) -> bool { self.tree_node_ex_fmt(str_id, TreeNodeFlags::NONE, label) }
    /// [`Context::tree_node_fmt`] with flags (`tree_node_ex_fmt`).
    pub fn tree_node_ex_fmt(&mut self, str_id: &str, flags: TreeNodeFlags, label: &str) -> bool {
        let full = format!("{label}###{str_id}");
        self.tree_node_ex(&full, flags)
    }

    pub fn tree_node_ex(&mut self, label: &str, flags: TreeNodeFlags) -> bool {
        let id = hash_str(label, self.id_seed());
        self.tree_node_behavior(id, label, flags)
    }

    /// A tree node whose ID is `ptr_id` and whose shown text is `text`
    /// (the C++ `tree_node_ptr(ptr, fmt, ...)`; format with `format!`).
    pub fn tree_node_ptr(&mut self, ptr_id: usize, flags: TreeNodeFlags, text: &str) -> bool {
        // The label is what is shown; the pointer alone is the ID (C++ cuts it at 511 bytes).
        let mut end = text.len().min(511);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let label = format!("{}###", &text[..end]);
        let id = hash_ptr(ptr_id, self.id_seed());
        self.tree_node_behavior(id, &label, flags)
    }

    /// A framed node that does not push (no `tree_pop` needed).
    ///
    /// Uses `flags = TreeNodeFlags::NONE`; [`collapsing_header_with`](Self::collapsing_header_with) takes every argument.
    pub fn collapsing_header(&mut self, label: &str) -> bool { self.collapsing_header_with(label, TreeNodeFlags::NONE) }
    /// [`collapsing_header`](Self::collapsing_header) with every argument.
    ///
    /// A framed node that does not push (no `tree_pop` needed).
    pub fn collapsing_header_with(&mut self, label: &str, flags: TreeNodeFlags) -> bool {
        self.tree_node_ex(label, flags | TreeNodeFlags::COLLAPSING_HEADER)
    }

    /// A collapsing header with a close button that clears `*p_visible`.
    pub fn collapsing_header_closable(&mut self, label: &str, p_visible: &mut bool, flags: TreeNodeFlags) -> bool {
        if !*p_visible {
            return false;
        }
        let id = hash_str(label, self.id_seed());
        let open = self.tree_node_behavior(id, label, flags | TreeNodeFlags::COLLAPSING_HEADER);
        // Close button on the right of the header.
        let Some(w) = self.current_window else { return open };
        let r = self.item_state.last_item_rect;
        let sz = self.style.font_size;
        let fpx = self.style.frame_padding.x;
        let xb = Rect::from_coords(r.max.x - sz - fpx, r.min.y + (r.height() - sz) * 0.5, r.max.x - fpx, r.min.y + (r.height() + sz) * 0.5);
        let xid = hash_str("#CLOSE", id);
        self.set_next_item_allow_overlap();
        self.item_add(xid, xb);
        let (pressed, h, _held) = self.button_behavior(xb, xid, ButtonFlags::NONE);
        if pressed {
            *p_visible = false;
        }
        let m = xb.center();
        let c = sz * 0.22;
        let xc = self.style_color(if h { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
        let dl = &mut self.win_mut(w).draw_list;
        dl.add_line_with(Vec2::new(m.x - c, m.y - c), Vec2::new(m.x + c, m.y + c), xc, 1.25);
        dl.add_line_with(Vec2::new(m.x + c, m.y - c), Vec2::new(m.x - c, m.y + c), xc, 1.25);
        self.item_state.last_item_rect = r;
        open
    }
}
