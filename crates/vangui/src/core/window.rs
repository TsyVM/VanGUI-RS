//! Window system (port of `src/core/vg_window.vg` and the single-viewport
//! helpers of `vg_viewport.vg`).
//!
//! Root windows live in a z-ordered list (`windows_z`, back = top-most).
//! Child windows, popups, menus and tooltips are windows too, so they share
//! clipping, scrolling, layout and input rules. Windows not submitted for a
//! long time are collected; a named window's position is remembered.
//!
//! Multi-viewport (secondary OS windows) is not ported yet: every window
//! lives in the main viewport, which is exactly the C++ behaviour with
//! viewports disabled (the default).

use std::collections::HashSet;

use crate::core::context::{Context, SizeCallbackData};
use crate::core::flags::*;
use crate::core::id::hash_str;
use crate::core::input_types::{Key, MouseButton, MouseCursor};
use crate::core::math::{clampf, maxf, minf};
use crate::core::style_types::{Dir, StyleColor, StyleVar};
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::core::window_state::*;
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

impl Context {
    // -----------------------------------------------------------------------
    // Lookup / creation
    // -----------------------------------------------------------------------

    pub(crate) fn find_window_by_id(&self, id: Id) -> Option<WinIdx> { self.window_id_map.get(&id.0).copied() }
    pub(crate) fn find_window_by_name(&self, name: &str) -> Option<WinIdx> { self.find_window_by_id(hash_str(name, Id::NONE)) }

    /// Current window, unless it skips its items (collapsed / clipped).
    pub(crate) fn current_window_for_items(&self) -> Option<WinIdx> {
        let wi = self.current_window?;
        if self.win(wi).skip_items { None } else { Some(wi) }
    }

    fn font_line_height(&self) -> f32 {
        let lh = self.font_atlas.get_line_height(self.current_font_index);
        if lh > 0.0 { lh } else { self.style.font_size }
    }

    /// Releases draw-list memory of windows idle longer than `memory_compact_timer`.
    pub(crate) fn compact_idle_windows(&mut self) {
        let timer = self.config.memory_compact_timer;
        if timer < 0.0 || (self.frame_count & 31) != 0 { return; }
        let now = self.time;
        for &wi in &self.window_order {
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            if w.active || w.was_active || w.memory_compacted { continue; }
            if now - w.last_time_active < timer as f64 { continue; }
            w.draw_list.release_memory();
            w.memory_compacted = true;
        }
    }

    /// Drops windows not submitted for a long time (transient children and
    /// popups first), so changing names cannot grow memory forever.
    pub(crate) fn gc_stale_windows(&mut self) {
        if self.frame_active || self.window_order.len() <= WINDOW_GC_MIN_COUNT || (self.frame_count & 63) != 0 { return; }
        let stale = |ctx: &Context, w: &Window| {
            if w.active || w.was_active || w.viewport_owned { return false; }
            if w.kind == WindowKind::MainMenuBar || w.name == "Debug##Default" { return false; }
            let age = if w.kind == WindowKind::Regular { WINDOW_GC_AGE_REGULAR } else { WINDOW_GC_AGE_CHILD };
            ctx.frame_count > w.last_frame_active + age
        };
        let referenced = |ctx: &Context, wi: WinIdx| {
            let s = Some(wi);
            if s == ctx.current_window || s == ctx.hovered_window || s == ctx.hovered_root || s == ctx.focused_window
                || s == ctx.moving_window || s == ctx.wheel_window || s == ctx.menu_bar_window
                || s == ctx.item_state.active_id_window
            {
                return true;
            }
            if ctx.open_popup_stack.iter().chain(ctx.begin_popup_stack.iter()).any(|p| p.window == s || p.parent_window == s) {
                return true;
            }
            ctx.window_stack.contains(&wi) || ctx.dock_references_window(wi)
        };
        let mut doomed: HashSet<WinIdx> = HashSet::new();
        for &wi in &self.window_order {
            if stale(self, self.win(wi)) && !referenced(self, wi) { doomed.insert(wi); }
        }
        if doomed.is_empty() { return; }
        loop {
            let mut changed = false;
            for &wi in &self.window_order {
                if doomed.contains(&wi) { continue; }
                let w = self.win(wi);
                if let Some(p) = w.parent { if doomed.remove(&p) { changed = true; } }
                if let Some(r) = w.root { if r != wi && doomed.remove(&r) { changed = true; } }
            }
            if !changed { break; }
        }
        if doomed.is_empty() { return; }
        for &wi in &self.window_order {
            if !doomed.contains(&wi) { continue; }
            let w = self.windows[wi.get()].as_deref().expect("stale window index");
            self.window_id_map.remove(&w.id.0);
            let persist = w.kind == WindowKind::Regular && !w.flags.contains(WindowFlags::NO_SAVED_SETTINGS) && !w.name.starts_with("##");
            if persist && (self.pending_window_settings.len() < WINDOW_GC_SETTINGS_CAP || self.pending_window_settings.contains_key(&w.name)) {
                let st = WindowSettings { pos: w.pos, size: w.size, has_pos: true, has_size: true, collapsed: w.collapsed };
                let name = w.name.clone();
                self.pending_window_settings.insert(name, st);
            }
        }
        self.windows_z.retain(|w| !doomed.contains(w));
        for &wi in &self.window_order {
            if doomed.contains(&wi) { continue; }
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            w.children_this_frame.retain(|c| !doomed.contains(c));
            w.frozen_children.retain(|c| !doomed.contains(c));
        }
        if self.focused_leaf.is_some_and(|f| doomed.contains(&f)) { self.focused_leaf = None; }
        self.window_order.retain(|w| !doomed.contains(w));
        for wi in doomed {
            self.windows[wi.get()] = None;
            self.free_window_slots.push(wi.0);
        }
    }

    fn create_window(&mut self, name: &str, id: Id) -> WinIdx {
        let mut w = Box::new(Window::new(name, id));
        w.move_id = hash_str("#MOVE", id);
        let cascade = self.windows_z.iter().filter(|&&zw| {
            let n = self.win(zw).name.as_str();
            !(n.starts_with("##notify_") || n.starts_with("##van_overlay_") || n.starts_with("##van_splash_"))
        }).count();
        let offset = (cascade % 10) as f32 * 24.0;
        w.pos = Vec2::new(60.0 + offset, 60.0 + offset);
        if let Some(st) = self.pending_window_settings.get(name) {
            apply_window_settings(&mut w, st);
            w.loaded_from_settings = true;
        }
        let idx = match self.free_window_slots.pop() {
            Some(slot) => {
                self.windows[slot as usize] = Some(w);
                WinIdx(slot)
            }
            None => {
                self.windows.push(Some(w));
                WinIdx(self.windows.len() as u32 - 1)
            }
        };
        self.window_order.push(idx);
        self.window_id_map.insert(id.0, idx);
        idx
    }

    /// Brings a root window to the top of the z-order and focuses it (`None` clears the focus).
    pub(crate) fn focus_window(&mut self, win: Option<WinIdx>) {
        let Some(win) = win else {
            self.focused_window = None;
            self.focused_leaf = None;
            return;
        };
        let root = self.win(win).root.unwrap_or(win);
        self.focused_window = Some(root);
        self.focused_leaf = Some(win);
        if self.win(root).flags.contains(WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS) { return; }
        if let Some(pos) = self.windows_z.iter().position(|&z| z == root) {
            if pos + 1 != self.windows_z.len() {
                self.windows_z.remove(pos);
                let mut ins = self.windows_z.len();
                if self.win(root).kind == WindowKind::Regular {
                    while ins > 0 {
                        let prev = self.win(self.windows_z[ins - 1]);
                        if prev.kind == WindowKind::Regular || !prev.was_active { break; }
                        ins -= 1;
                    }
                }
                self.windows_z.insert(ins, root);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Scrollbar
    // -----------------------------------------------------------------------

    fn scrollbar(&mut self, wi: WinIdx, vertical: bool) {
        let sz = self.style.scrollbar_size;
        let (bb, view_len, max_scroll, scroll_now, win_id) = {
            let w = self.win(wi);
            let bb = if vertical {
                Rect::from_coords(w.inner_rect.max.x, w.inner_rect.min.y, w.inner_rect.max.x + sz, w.inner_rect.max.y)
            } else {
                Rect::from_coords(w.inner_rect.min.x, w.inner_rect.max.y, w.inner_rect.max.x, w.inner_rect.max.y + sz)
            };
            let view_len = if vertical { w.inner_rect.height() } else { w.inner_rect.width() };
            let max_scroll = if vertical { w.scroll_max.y } else { w.scroll_max.x };
            (bb, view_len, max_scroll, if vertical { w.scroll.y } else { w.scroll.x }, w.id)
        };
        let track_len = if vertical { bb.height() } else { bb.width() };
        let content = view_len + max_scroll;
        if track_len <= 0.0 || content <= 0.0 { return; }
        let grab_len = clampf(track_len * view_len / content, minf(self.style.grab_min_size, track_len), track_len);
        let mut scroll = scroll_now;
        let t = if max_scroll > 0.0 { scroll / max_scroll } else { 0.0 };
        let grab_pos = (if vertical { bb.min.y } else { bb.min.x }) + (track_len - grab_len) * t;

        let id = hash_str(if vertical { "#SCROLLY" } else { "#SCROLLX" }, win_id);
        let hovered = self.hovered_window == Some(wi) && bb.contains(self.input.mouse_pos)
            && (self.item_state.active_id == Id::NONE || self.item_state.active_id == id);
        let mut paging = false;
        if hovered && self.input.is_mouse_clicked(MouseButton::Left) {
            self.set_active_id(id, Some(wi));
            let mp = if vertical { self.input.mouse_pos.y } else { self.input.mouse_pos.x };
            let on_grab = mp >= grab_pos && mp <= grab_pos + grab_len;
            let page = !on_grab && self.config.scrollbar_scroll_by_page && !self.input.key_shift();
            self.item_state.active_id_click_offset = Vec2::new(if on_grab { mp - grab_pos } else { grab_len * 0.5 }, if page { 1.0 } else { 0.0 });
        }
        let held = self.item_state.active_id == id;
        if held && self.item_state.active_id_click_offset.y > 0.5 {
            self.keep_alive_id(id);
            paging = true;
            if self.input.is_mouse_down(MouseButton::Left) {
                let mp = if vertical { self.input.mouse_pos.y } else { self.input.mouse_pos.x };
                if self.is_mouse_clicked_repeat(MouseButton::Left, true) {
                    if mp < grab_pos { scroll = maxf(scroll - view_len, 0.0); }
                    else if mp > grab_pos + grab_len { scroll = minf(scroll + view_len, max_scroll); }
                }
            } else {
                self.clear_active_id();
            }
        }
        if held && !paging {
            self.keep_alive_id(id);
            if self.input.is_mouse_down(MouseButton::Left) && track_len > grab_len {
                let mp = if vertical { self.input.mouse_pos.y } else { self.input.mouse_pos.x };
                let start = if vertical { bb.min.y } else { bb.min.x };
                let nt = clampf((mp - self.item_state.active_id_click_offset.x - start) / (track_len - grab_len), 0.0, 1.0);
                scroll = (nt * max_scroll).round();
            } else if !self.input.is_mouse_down(MouseButton::Left) {
                self.clear_active_id();
            }
        }
        {
            let w = self.win_mut(wi);
            if vertical { w.scroll.y = scroll } else { w.scroll.x = scroll }
        }

        let bg = self.style_color(StyleColor::ScrollbarBg, 1.0);
        let gc = if held { StyleColor::ScrollbarGrabActive } else if hovered { StyleColor::ScrollbarGrabHovered } else { StyleColor::ScrollbarGrab };
        let gcol = self.style_color(gc, 1.0);
        let pad = clampf(self.style.scrollbar_padding, 0.0, sz * 0.4);
        let rounding = self.style.scrollbar_rounding;
        let gpos = (if vertical { bb.min.y } else { bb.min.x }) + (track_len - grab_len) * (if max_scroll > 0.0 { scroll / max_scroll } else { 0.0 });
        let g = if vertical {
            Rect::from_coords(bb.min.x + pad, gpos + pad, bb.max.x - pad, gpos + grab_len - pad)
        } else {
            Rect::from_coords(gpos + pad, bb.min.y + pad, gpos + grab_len - pad, bb.max.y - pad)
        };
        let dl = &mut self.win_mut(wi).draw_list;
        dl.add_rect_filled(bb.min, bb.max, bg);
        dl.add_rect_filled_with(g.min, g.max, gcol, rounding, DrawFlags::NONE);
    }

    // -----------------------------------------------------------------------
    // begin_window_ex — shared by every window kind
    // -----------------------------------------------------------------------

    fn reset_next_window_overrides(&mut self) {
        self.next_window_pos_set = false;
        self.next_window_size_set = false;
        self.next_window_collapsed_set = false;
        self.next_window_pos_cond = Cond::Always;
        self.next_window_size_cond = Cond::Always;
        self.next_window_collapsed_cond = Cond::Always;
        self.next_window_bg_alpha_set = false;
        self.next_window_data = Default::default();
    }

    /// Begins a window of a given kind (popups, tooltips, menus use it too).
    /// `p_open`: Some = show a close button that clears it.
    pub(crate) fn begin_window_ex(&mut self, name: &str, mut p_open: Option<&mut bool>, flags: WindowFlags, kind: WindowKind) -> bool {
        debug_assert!(self.frame_active, "begin() called outside new_frame()/render().");
        let mut flags = flags;
        let parent = if kind == WindowKind::Regular || kind == WindowKind::MainMenuBar { None } else { self.current_window };
        let id = match (kind, parent) {
            (WindowKind::Child, Some(p)) => hash_str(name, self.win(p).id),
            _ => hash_str(name, Id::NONE),
        };
        let found = self.find_window_by_id(id);
        let newly_created = found.is_none();
        let wi = match found { Some(w) => w, None => self.create_window(name, id) };

        // Appending to a window already begun this frame.
        if self.win(wi).active {
            self.reset_next_window_overrides();
            self.next_window_focus = false;
            self.window_stack.push(wi);
            self.current_window = Some(wi);
            self.update_text_scale();
            let wid = self.win(wi).id;
            self.id_stack.push(wid);
            let w = self.win_mut(wi);
            let inner = w.inner_rect;
            w.draw_list.push_clip_rect_with(inner, false);
            return !w.skip_items;
        }

        // ----- Refresh when idle: replay last frame's drawing -----
        let want_idle = self.next_window_refresh_when_idle;
        self.next_window_refresh_when_idle = false;
        self.win_mut(wi).frozen = false;
        if want_idle { self.win_mut(wi).idle_capable = true; }
        {
            let w = self.win(wi);
            if want_idle && kind == WindowKind::Regular && !newly_created && w.was_active && w.has_drawn && !w.collapsed {
                let hovered = self.next_window_idle_on_hover && self.hovered_root == Some(wi);
                let focused = self.next_window_idle_on_focus && self.focused_window == Some(wi);
                let timed = self.next_window_idle_interval > 0.0 && self.time - w.idle_refresh_time >= self.next_window_idle_interval as f64;
                let busy = self.item_state.active_id != Id::NONE
                    && self.item_state.active_id_window.is_some_and(|aw| self.win(aw).root == Some(wi));
                let mut changed = self.next_window_collapsed_set || self.next_window_focus || w.close_requested
                    || p_open.as_deref().is_some_and(|o| !*o) || w.flags != flags;
                if self.next_window_pos_set && self.next_window_pos_cond == Cond::Always {
                    let target = self.next_window_pos - Vec2::new(self.next_window_pos_pivot.x * w.size.x, self.next_window_pos_pivot.y * w.size.y);
                    changed = changed || (target.x - w.pos.x).abs() > 0.5 || (target.y - w.pos.y).abs() > 0.5;
                }
                if self.next_window_size_set && self.next_window_size_cond == Cond::Always {
                    changed = changed || (self.next_window_size.x - w.size.x).abs() > 0.5 || (self.next_window_size.y - w.size.y).abs() > 0.5;
                }
                if !hovered && !focused && !timed && !busy && !changed {
                    self.reset_next_window_overrides();
                    let fc = self.frame_count;
                    {
                        let w = self.win_mut(wi);
                        w.frozen = true;
                        w.active = true;
                        w.appearing = false;
                        w.last_frame_active = fc;
                        w.skip_items = true;
                    }
                    self.revive_frozen(wi, 0);
                    self.window_stack.push(wi);
                    self.current_window = Some(wi);
                    self.update_text_scale();
                    let wid = self.win(wi).id;
                    self.id_stack.push(wid);
                    return false;
                }
            }
        }
        let (now, fc) = (self.time, self.frame_count);
        let (next_child_border, next_child_flags) = (self.next_child_border, self.next_child_flags);
        {
            let w = self.win_mut(wi);
            w.has_drawn = true;
            w.idle_refresh_time = now;
            w.flags = flags;
            w.kind = kind;
            w.parent = parent;
            if kind == WindowKind::Child {
                w.child_border = next_child_border;
                w.child_flags = next_child_flags;
            } else {
                w.child_flags = ChildFlags::NONE;
            }
        }
        self.update_text_scale_for(Some(wi));
        let root = match (kind, parent) { (WindowKind::Child, Some(p)) => self.win(p).root, _ => Some(wi) };
        {
            let w = self.win_mut(wi);
            w.root = root;
            w.active = true;
            w.appearing = !w.was_active;
            w.last_frame_active = fc;
            w.last_time_active = now;
            w.memory_compacted = false;
        }
        if let (Some(p), WindowKind::Child) = (parent, kind) { self.win_mut(p).children_this_frame.push(wi); }

        let auto_fit = flags.contains(WindowFlags::ALWAYS_AUTO_RESIZE) || (is_popup_kind(kind) && !self.next_window_size_set);
        {
            let w = self.win_mut(wi);
            if w.appearing && auto_fit && w.size_contents.x <= 0.0 && kind != WindowKind::Child { w.hidden_frames = 1; }
        }

        // Z-order registration for root-level windows.
        if kind != WindowKind::Child {
            if !self.windows_z.contains(&wi) { self.windows_z.push(wi); }
            if self.win(wi).appearing {
                let focus = !flags.contains(WindowFlags::NO_FOCUS_ON_APPEARING) && kind != WindowKind::Tooltip;
                if focus || is_popup_kind(kind) {
                    self.windows_z.retain(|&z| z != wi);
                    self.windows_z.push(wi);
                    if focus && kind != WindowKind::Tooltip { self.focused_window = Some(wi); }
                }
            }
            if kind == WindowKind::Tooltip {
                self.windows_z.retain(|&z| z != wi);
                self.windows_z.push(wi);
            }
        }

        // ----- Next-window overrides (honoring Cond) -----
        let cond_ok = |w: &mut Window, c: Cond, bit: u8| -> bool {
            match c {
                Cond::Once => {
                    if w.cond_once_done & bit != 0 { return false; }
                    w.cond_once_done |= bit;
                    true
                }
                Cond::FirstUseEver => newly_created && !w.loaded_from_settings,
                Cond::Appearing => w.appearing,
                Cond::Always => true,
            }
        };
        {
            let (pc, sc, cc) = (self.next_window_pos_cond, self.next_window_size_cond, self.next_window_collapsed_cond);
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            if self.next_window_pos_set && !cond_ok(w, pc, 1) { self.next_window_pos_set = false; }
            if self.next_window_size_set && !cond_ok(w, sc, 2) { self.next_window_size_set = false; }
            if self.next_window_collapsed_set && !cond_ok(w, cc, 4) { self.next_window_collapsed_set = false; }
        }
        self.next_window_pos_cond = Cond::Always;
        self.next_window_size_cond = Cond::Always;
        self.next_window_collapsed_cond = Cond::Always;
        if self.next_window_pos_set {
            let (np, pivot) = (self.next_window_pos, self.next_window_pos_pivot);
            let w = self.win_mut(wi);
            w.pos = np - Vec2::new(pivot.x * w.size.x, pivot.y * w.size.y);
            self.next_window_pos_set = false;
            self.next_window_pos_pivot = Vec2::ZERO;
        }
        if self.next_window_size_set {
            let ns = self.next_window_size;
            self.win_mut(wi).size = ns;
            self.next_window_size_set = false;
        }
        if self.next_window_collapsed_set {
            let c = self.next_window_collapsed;
            self.win_mut(wi).collapsed = c;
            self.next_window_collapsed_set = false;
        }
        if self.next_window_focus {
            self.focus_window(Some(wi));
            self.next_window_focus = false;
        }
        self.win_mut(wi).bg_alpha = -1.0;
        if self.next_window_bg_alpha_set {
            let a = self.next_window_bg_alpha;
            self.win_mut(wi).bg_alpha = a;
            self.next_window_bg_alpha_set = false;
        }
        if self.next_window_viewport_set {
            let v = self.next_window_viewport_id;
            self.win_mut(wi).viewport_request = v;
            self.next_window_viewport_set = false;
        } else if kind != WindowKind::Child {
            self.win_mut(wi).viewport_request = Id::NONE;
        }
        if self.next_window_class_set {
            let wc = self.next_window_class;
            let w = self.win_mut(wi);
            w.window_class = wc;
            w.class_id = wc.class_id.0 as u32;
            self.next_window_class_set = false;
        }
        if self.next_window_dock_set {
            let (dc, did) = (self.next_window_dock_cond, self.next_window_dock_id);
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            if cond_ok(w, dc, 8) && kind == WindowKind::Regular { w.dock_id_request = did; }
            self.next_window_dock_set = false;
            self.next_window_dock_cond = Cond::Always;
        }
        if self.win(wi).close_requested {
            self.win_mut(wi).close_requested = false;
            if let Some(o) = p_open.as_deref_mut() { *o = false; }
        }
        let mut nwd = core::mem::take(&mut self.next_window_data);
        if nwd.scroll_set {
            let w = self.win_mut(wi);
            w.scroll_target = nwd.scroll;
            w.scroll_target_ratio = Vec2::ZERO;
            nwd.scroll_set = false;
        }
        let ces = if nwd.content_size_set { nwd.content_size } else { Vec2::ZERO };
        self.win_mut(wi).content_size_explicit = ces;
        nwd.content_size_set = false;

        // ----- Docking: a docked window is positioned by its dock node -----
        let docked = kind == WindowKind::Regular && !flags.has(WindowFlags::NO_DOCKING) && self.dock_apply_to_window(wi);
        if docked { flags = self.win(wi).flags; }

        // ----- Decoration metrics -----
        let st_frame_padding = self.style.frame_padding;
        let st_window_padding = self.style.window_padding;
        let has_title = !flags.contains(WindowFlags::NO_TITLE_BAR) && (kind == WindowKind::Regular || kind == WindowKind::Modal);
        let line_h = self.font_line_height();
        {
            let w = self.win_mut(wi);
            w.title_bar_height = if has_title { line_h + st_frame_padding.y * 2.0 } else { 0.0 };
            w.menu_bar_height = if flags.contains(WindowFlags::MENU_BAR) { line_h + st_frame_padding.y * 2.0 } else { 0.0 };
            w.window_padding = match kind {
                WindowKind::Child => {
                    if w.child_border || w.child_flags.has(ChildFlags::ALWAYS_USE_WINDOW_PADDING) || w.child_flags.has(ChildFlags::FRAME_STYLE) {
                        st_window_padding
                    } else {
                        Vec2::ZERO
                    }
                }
                WindowKind::Tooltip => Vec2::new(st_window_padding.x, st_window_padding.y * 0.75),
                WindowKind::MainMenuBar => Vec2::new(st_window_padding.x, 0.0),
                _ => st_window_padding,
            };
            if flags.contains(WindowFlags::NO_COLLAPSE) || !has_title {
                w.collapsed = has_title && w.collapsed && !flags.contains(WindowFlags::NO_COLLAPSE);
            }
        }

        // ----- Collapse via double-click on the title bar -----
        let title_rect = {
            let w = self.win(wi);
            Rect::new(w.pos, Vec2::new(w.pos.x + w.size.x, w.pos.y + w.title_bar_height))
        };
        if has_title && !flags.contains(WindowFlags::NO_COLLAPSE) && self.hovered_window == Some(wi)
            && title_rect.contains(self.input.mouse_pos) && self.input.is_mouse_double_clicked(MouseButton::Left)
        {
            let w = self.win_mut(wi);
            w.collapsed = !w.collapsed;
        }

        // ----- Auto-fit -----
        let pad = self.win(wi).window_padding;
        let contents = {
            let w = self.win(wi);
            if w.content_size_explicit.x > 0.0 || w.content_size_explicit.y > 0.0 { w.content_size_explicit } else { w.size_contents }
        };
        if auto_fit && !self.win(wi).collapsed {
            let display = self.display_size;
            let w = self.win_mut(wi);
            let mut fit = Vec2::new(contents.x + pad.x * 2.0, contents.y + pad.y * 2.0 + w.title_bar_height + w.menu_bar_height);
            if is_popup_kind(kind) {
                fit.x = minf(fit.x, display.x);
                fit.y = minf(fit.y, display.y);
            }
            w.size = fit;
        }
        if nwd.size_constraints_set {
            let before = self.win(wi).size;
            {
                let w = self.win_mut(wi);
                if !(nwd.size_constraint_min.x < 0.0 && nwd.size_constraint_max.x < 0.0) {
                    w.size.x = clampf(w.size.x, nwd.size_constraint_min.x, maxf(nwd.size_constraint_min.x, nwd.size_constraint_max.x));
                }
                if !(nwd.size_constraint_min.y < 0.0 && nwd.size_constraint_max.y < 0.0) {
                    w.size.y = clampf(w.size.y, nwd.size_constraint_min.y, maxf(nwd.size_constraint_min.y, nwd.size_constraint_max.y));
                }
            }
            if let Some(mut cb) = nwd.size_callback.take() {
                let (pos, size) = { let w = self.win(wi); (w.pos, w.size) };
                let mut data = SizeCallbackData { pos, current_size: before, desired_size: size };
                cb(&mut data);
                if data.desired_size.x.is_finite() && data.desired_size.y.is_finite() {
                    self.win_mut(wi).size = Vec2::new(clampf(data.desired_size.x, 1.0, 65536.0), clampf(data.desired_size.y, 1.0, 65536.0));
                }
            }
            nwd.size_constraints_set = false;
        }
        if kind == WindowKind::Regular {
            let mn = self.style.window_min_size;
            let w = self.win_mut(wi);
            w.size.x = maxf(w.size.x, mn.x);
            w.size.y = maxf(w.size.y, mn.y);
        }

        // Keep popups / tooltips on screen; keep part of a regular window's title bar on screen.
        let keep = self.window_keep_rect(wi);
        if is_popup_kind(kind) && kind != WindowKind::Modal {
            let sa = self.style.display_safe_area_padding;
            let w = self.win_mut(wi);
            let mut safe = Rect::new(keep.min + sa, keep.max - sa);
            if safe.width() < w.size.x || safe.height() < w.size.y { safe = keep; }
            w.pos.x = clampf(w.pos.x, safe.min.x, maxf(safe.min.x, safe.max.x - w.size.x));
            w.pos.y = clampf(w.pos.y, safe.min.y, maxf(safe.min.y, safe.max.y - w.size.y));
        }
        if kind == WindowKind::Regular && !self.win(wi).appearing && !flags.contains(WindowFlags::NO_BRING_TO_DISPLAY_ON_FOCUS) {
            let dwp = self.style.display_window_padding;
            let keep_x = clampf(dwp.x, 4.0, 4096.0);
            let keep_y = clampf(dwp.y, 4.0, 4096.0);
            let w = self.win_mut(wi);
            let hi_x = maxf(keep.min.x, keep.max.x - keep_x);
            let lo_x = minf(keep.min.x + keep_x - w.size.x, hi_x);
            let hi_y = maxf(keep.min.y, keep.max.y - keep_y);
            let lo_y = minf(keep.min.y, hi_y);
            w.pos.x = clampf(w.pos.x, lo_x, hi_x);
            w.pos.y = clampf(w.pos.y, lo_y, hi_y);
        }

        // ----- Scrollbars & scrolling -----
        let scrollbar_size = self.style.scrollbar_size;
        let window_border_size = self.style.window_border_size;
        {
            let w = self.win_mut(wi);
            let full_h = if w.collapsed { w.title_bar_height } else { w.size.y };
            let allow_sb = !flags.contains(WindowFlags::NO_SCROLLBAR) && !w.collapsed;
            let avail_h = w.size.y - w.title_bar_height - w.menu_bar_height;
            w.scrollbar_y = allow_sb && (flags.contains(WindowFlags::ALWAYS_VERTICAL_SCROLLBAR) || contents.y + pad.y * 2.0 > avail_h + 0.5);
            w.scrollbar_x = allow_sb && (flags.contains(WindowFlags::ALWAYS_HORIZONTAL_SCROLLBAR)
                || (flags.contains(WindowFlags::HORIZONTAL_SCROLLBAR)
                    && contents.x + pad.x * 2.0 > w.size.x - if w.scrollbar_y { scrollbar_size } else { 0.0 } + 0.5));
            w.outer_rect = Rect::new(w.pos, Vec2::new(w.pos.x + w.size.x, w.pos.y + full_h));
            let border = if kind == WindowKind::Child { 0.0 } else { window_border_size };
            w.inner_rect = Rect::new(
                Vec2::new(w.pos.x + border, w.pos.y + w.title_bar_height + w.menu_bar_height),
                Vec2::new(w.pos.x + w.size.x - border - if w.scrollbar_y { scrollbar_size } else { 0.0 },
                          w.pos.y + full_h - border - if w.scrollbar_x { scrollbar_size } else { 0.0 }),
            );
            if w.collapsed { w.inner_rect.max.y = w.inner_rect.min.y; }
            w.scroll_max = Vec2::new(maxf(0.0, contents.x + pad.x * 2.0 - w.inner_rect.width()),
                                     maxf(0.0, contents.y + pad.y * 2.0 - w.inner_rect.height()));
            if !w.scrollbar_x && !flags.contains(WindowFlags::HORIZONTAL_SCROLLBAR) && !flags.contains(WindowFlags::ALWAYS_HORIZONTAL_SCROLLBAR) {
                w.scroll_max.x = 0.0;
            }
            if w.scroll_target.x >= 0.0 {
                w.scroll.x = w.scroll_target.x - w.scroll_target_ratio.x * w.inner_rect.width();
                w.scroll_target.x = -1.0;
            }
            if w.scroll_target.y >= 0.0 {
                w.scroll.y = w.scroll_target.y - w.scroll_target_ratio.y * w.inner_rect.height();
                w.scroll_target.y = -1.0;
            }
        }
        let wheel_here = self.wheel_window == Some(wi);
        let scroll_delta = self.input.scroll_delta;
        let shift = self.input.key_shift();
        let dt = self.delta_time;
        {
            let w = self.win_mut(wi);
            if wheel_here && scroll_delta.y != 0.0 {
                let step = maxf(line_h * 5.0, 1.0);
                if shift && w.scroll_max.x > 0.0 { w.scroll.x -= scroll_delta.y * step; } else { w.scroll.y -= scroll_delta.y * step; }
            }
            if wheel_here && scroll_delta.x != 0.0 { w.scroll.x -= scroll_delta.x * line_h * 5.0; }
            for axis in 0..2 {
                let target = if axis == 0 { w.scroll_smooth_target.x } else { w.scroll_smooth_target.y };
                if target < 0.0 { continue; }
                let limit = if axis == 0 { w.scroll_max.x } else { w.scroll_max.y };
                let goal = clampf(target, 0.0, limit);
                let value = if axis == 0 { &mut w.scroll.x } else { &mut w.scroll.y };
                *value += (goal - *value) * (1.0 - (-18.0 * maxf(dt, 0.0)).exp());
                if (goal - *value).abs() < 0.5 {
                    *value = goal;
                    if axis == 0 { w.scroll_smooth_target.x = -1.0 } else { w.scroll_smooth_target.y = -1.0 }
                }
            }
        }
        {
            let touch = self.mouse_source != 0 || self.input.touch_count > 0;
            let clicked = self.input.is_mouse_clicked(MouseButton::Left);
            let down = self.input.is_mouse_down(MouseButton::Left);
            let hovered_here = self.hovered_window == Some(wi);
            let hovered_prev_none = self.item_state.hovered_id_prev == Id::NONE;
            let mp = self.input.mouse_pos;
            let md = self.input.mouse_delta;
            let w = self.win_mut(wi);
            let can_scroll = w.scroll_max.x > 0.0 || w.scroll_max.y > 0.0;
            if touch && can_scroll && clicked && hovered_here && hovered_prev_none && w.inner_rect.contains(mp) { w.touch_scrolling = true; }
            if w.touch_scrolling && !down { w.touch_scrolling = false; }
            if w.touch_scrolling {
                w.scroll.x -= md.x;
                w.scroll.y -= md.y;
                let ox = if w.scroll.x < 0.0 { w.scroll.x } else if w.scroll.x > w.scroll_max.x { w.scroll.x - w.scroll_max.x } else { 0.0 };
                let oy = if w.scroll.y < 0.0 { w.scroll.y } else if w.scroll.y > w.scroll_max.y { w.scroll.y - w.scroll_max.y } else { 0.0 };
                w.overscroll = Vec2::new(clampf(w.overscroll.x + ox * 0.5, -120.0, 120.0), clampf(w.overscroll.y + oy * 0.5, -120.0, 120.0));
            } else {
                let k = (-14.0 * maxf(dt, 0.0)).exp();
                w.overscroll = Vec2::new(w.overscroll.x * k, w.overscroll.y * k);
                if w.overscroll.x.abs() < 0.25 { w.overscroll.x = 0.0; }
                if w.overscroll.y.abs() < 0.25 { w.overscroll.y = 0.0; }
            }
            if !w.overscroll.x.is_finite() || !w.overscroll.y.is_finite() { w.overscroll = Vec2::ZERO; }
            if !w.scroll.x.is_finite() { w.scroll.x = 0.0; }
            if !w.scroll.y.is_finite() { w.scroll.y = 0.0; }
            w.scroll.x = clampf(w.scroll.x, 0.0, w.scroll_max.x).round();
            w.scroll.y = clampf(w.scroll.y, 0.0, w.scroll_max.y).round();
        }
        let parent_clip = parent.map(|p| self.win(p).clip_rect);
        {
            let w = self.win_mut(wi);
            w.clip_rect = w.inner_rect;
            if let (Some(pc), WindowKind::Child) = (parent_clip, kind) { w.clip_rect = w.inner_rect.intersect(pc); }
            w.content_region = Rect::new(w.inner_rect.min + pad, w.inner_rect.max - pad);
            w.content_region.min.y = w.inner_rect.min.y + pad.y;
        }

        // ----- Push onto the stacks -----
        self.window_stack.push(wi);
        self.current_window = Some(wi);
        let wid = self.win(wi).id;
        self.id_stack.push(wid);

        // ----- Draw list setup -----
        let tex = self.font_atlas.tex_id();
        let white = self.font_atlas.white_pixel_uv();
        let alpha = self.style.alpha;
        let screen = self.window_screen_clip();
        {
            let st = &self.style;
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            w.draw_list.reset_for_new_frame();
            w.draw_list.set_default_texture(tex, white);
            w.draw_list.global_alpha = alpha;
            crate::core::context::latch_draw_list_flags(&mut w.draw_list, st);
            let first_clip = match (kind, parent_clip) { (WindowKind::Child, Some(pc)) => w.outer_rect.intersect(pc), _ => screen };
            w.draw_list.push_clip_rect_with(first_clip, false);
        }

        let focused = self.focused_window == self.win(wi).root;

        // Title-bar button boxes.
        let st = self.style.clone();
        let collapse_right = st.window_menu_button_position == Dir::Right;
        let show_collapse = has_title && !flags.contains(WindowFlags::NO_COLLAPSE)
            && (st.window_menu_button_position == Dir::Left || collapse_right);
        let tb_y = title_rect.min.y + st.frame_padding.y;
        let close_box = Rect::from_coords(title_rect.max.x - st.frame_padding.x - line_h, tb_y, title_rect.max.x - st.frame_padding.x, tb_y + line_h);
        let collapse_x = if collapse_right {
            if p_open.is_some() { close_box.min.x - st.item_inner_spacing.x - line_h } else { close_box.min.x }
        } else {
            title_rect.min.x + st.frame_padding.x * 0.5
        };
        let collapse_box = Rect::from_coords(collapse_x, tb_y, collapse_x + line_h, tb_y + line_h);

        // ----- Resize from the edges -----
        if kind == WindowKind::Regular && !flags.contains(WindowFlags::NO_RESIZE) && !auto_fit && !self.win(wi).collapsed
            && !docked && self.config.windows_resize_from_edges
        {
            let eid = hash_str("#RESIZE_EDGE", wid);
            let zone = clampf(st.window_border_hover_padding, 1.0, 12.0) * 0.75;
            let corner = maxf(line_h * 1.1, st.window_rounding + 4.0);
            let o = self.win(wi).outer_rect;
            let mp = self.input.mouse_pos;
            if self.item_state.active_id == Id::NONE && self.hovered_window == Some(wi) && o.contains(mp) {
                let edge: u8 = if mp.x < o.min.x + zone { 1 }
                    else if mp.x > o.max.x - zone && mp.y < o.max.y - corner { 2 }
                    else if mp.y < o.min.y + zone { 4 }
                    else if mp.y > o.max.y - zone && mp.x < o.max.x - corner { 8 }
                    else { 0 };
                if edge != 0 {
                    self.mouse_cursor = if edge & 3 != 0 { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS };
                    if self.input.is_mouse_clicked(MouseButton::Left) {
                        self.set_active_id(eid, Some(wi));
                        self.win_mut(wi).resize_edge = edge;
                        self.item_state.active_id_click_offset = Vec2::new(mp.x - if edge == 1 { o.min.x } else { o.max.x },
                                                                           mp.y - if edge == 4 { o.min.y } else { o.max.y });
                    }
                }
            }
            if self.item_state.active_id == eid {
                self.keep_alive_id(eid);
                let edge = self.win(wi).resize_edge;
                self.mouse_cursor = if edge & 3 != 0 { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS };
                if self.input.is_mouse_down(MouseButton::Left) {
                    let t = mp - self.item_state.active_id_click_offset;
                    let mn = st.window_min_size;
                    let w = self.win_mut(wi);
                    match edge {
                        1 => { let r = w.pos.x + w.size.x; let x = minf(t.x, r - mn.x); w.pos.x = x; w.size.x = r - x; }
                        2 => { w.size.x = maxf(t.x - w.pos.x, mn.x); }
                        4 => { let b = w.pos.y + w.size.y; let y = minf(t.y, b - mn.y); w.pos.y = y; w.size.y = b - y; }
                        8 => { w.size.y = maxf(t.y - w.pos.y, mn.y); }
                        _ => {}
                    }
                } else {
                    self.clear_active_id();
                    self.win_mut(wi).resize_edge = 0;
                }
            }
        }

        // ----- Move (title bar drag) -----
        if (kind == WindowKind::Regular || kind == WindowKind::Modal) && !flags.contains(WindowFlags::NO_MOVE) {
            let move_rect = if has_title { title_rect } else { self.win(wi).outer_rect };
            let mp = self.input.mouse_pos;
            let over_x = |b: &Rect| title_rect.contains(mp) && mp.x >= b.min.x - 2.0 && mp.x <= b.max.x + 2.0;
            let over_buttons = (show_collapse && over_x(&collapse_box)) || (p_open.is_some() && over_x(&close_box));
            let can_start = has_title && self.hovered_window == Some(wi) && move_rect.contains(mp) && !over_buttons
                && self.item_state.active_id == Id::NONE;
            let move_id = self.win(wi).move_id;
            if can_start && self.input.is_mouse_clicked(MouseButton::Left) { self.set_active_id(move_id, Some(wi)); }
            if self.item_state.active_id == move_id {
                self.keep_alive_id(move_id);
                if self.input.is_mouse_down(MouseButton::Left) {
                    let d = self.input.mouse_delta;
                    self.win_mut(wi).pos += d;
                    self.moving_window = Some(wi);
                } else {
                    self.clear_active_id();
                    self.moving_window = None;
                }
            }
        }

        // ----- Resize grip -----
        let mut grip_hovered = false;
        let mut grip_held = false;
        let mut grip_rect = Rect::default();
        if kind == WindowKind::Regular && !flags.contains(WindowFlags::NO_RESIZE) && !auto_fit && !self.win(wi).collapsed {
            let grip = maxf(line_h * 1.1, st.window_rounding + 4.0);
            let omax = self.win(wi).outer_rect.max;
            grip_rect = Rect::new(omax - Vec2::new(grip, grip), omax);
            let rid = hash_str("#RESIZE", wid);
            grip_hovered = self.hovered_window == Some(wi) && grip_rect.contains(self.input.mouse_pos)
                && (self.item_state.active_id == Id::NONE || self.item_state.active_id == rid);
            if grip_hovered && self.input.is_mouse_clicked(MouseButton::Left) {
                self.set_active_id(rid, Some(wi));
                self.item_state.active_id_click_offset = self.input.mouse_pos - omax;
            }
            if self.item_state.active_id == rid {
                self.keep_alive_id(rid);
                grip_held = true;
                if self.input.is_mouse_down(MouseButton::Left) {
                    let target = self.input.mouse_pos - self.item_state.active_id_click_offset;
                    let mn = st.window_min_size;
                    let w = self.win_mut(wi);
                    w.size.x = maxf(target.x - w.pos.x, mn.x);
                    w.size.y = maxf(target.y - w.pos.y, mn.y);
                } else {
                    self.clear_active_id();
                }
            }
            if grip_hovered || grip_held { self.mouse_cursor = MouseCursor::ResizeNWSE; }
        }

        // ----- Background -----
        if kind == WindowKind::Modal {
            let dim = self.style_color(StyleColor::ModalWindowDimBg, 1.0);
            let ds = self.display_size;
            self.win_mut(wi).draw_list.add_rect_filled(Vec2::ZERO, ds, dim);
        }
        let rounding = match kind {
            WindowKind::Child => st.child_rounding,
            k if is_popup_kind(k) => st.popup_rounding,
            WindowKind::MainMenuBar => 0.0,
            _ => st.window_rounding,
        };
        if !flags.contains(WindowFlags::NO_BACKGROUND) {
            let bgc = match kind {
                WindowKind::Child => StyleColor::ChildBg,
                k if is_popup_kind(k) => StyleColor::PopupBg,
                WindowKind::MainMenuBar => StyleColor::MenuBarBg,
                _ => StyleColor::WindowBg,
            };
            let mut bg = self.style_color(bgc, 1.0);
            let w = self.win_mut(wi);
            if w.bg_alpha >= 0.0 { bg = bg.with_alpha((clampf(w.bg_alpha, 0.0, 1.0) * 255.0) as u8); }
            if !w.collapsed {
                let o = w.outer_rect;
                if is_popup_kind(kind) && kind != WindowKind::Tooltip {
                    crate::effects::draw_shadow(&mut w.draw_list, o.min, o.max, Color::rgba(0, 0, 0, 90), 10.0, Vec2::new(0.0, 3.0), rounding);
                }
                w.draw_list.add_rect_filled_with(o.min, o.max, bg, rounding, DrawFlags::NONE);
            }
        }

        // ----- Title bar -----
        if has_title {
            let collapsed = self.win(wi).collapsed;
            let tc = if collapsed { StyleColor::TitleBgCollapsed } else if focused { StyleColor::TitleBgActive } else { StyleColor::TitleBg };
            let tcol = self.style_color(tc, 1.0);
            self.win_mut(wi).draw_list.add_rect_filled_with(title_rect.min, title_rect.max, tcol, rounding,
                if collapsed { DrawFlags::ROUND_CORNERS_ALL } else { DrawFlags::ROUND_CORNERS_TOP });
            let mut text_x = title_rect.min.x + st.frame_padding.x;
            let mut text_max_x = title_rect.max.x - st.frame_padding.x;
            let content_clip = self.win(wi).clip_rect;
            self.win_mut(wi).clip_rect = title_rect;
            if show_collapse {
                let bsz = line_h;
                let cb = collapse_box;
                let cid = hash_str("#COLLAPSE", wid);
                let (pressed, h, held) = self.button_behavior(cb, cid, ButtonFlags::NONE);
                if pressed {
                    let w = self.win_mut(wi);
                    w.collapsed = !w.collapsed;
                }
                if h || held {
                    let c = self.style_color(if held { StyleColor::ButtonActive } else { StyleColor::ButtonHovered }, 1.0);
                    self.win_mut(wi).draw_list.add_circle_filled(cb.center(), bsz * 0.5, c);
                }
                let tcol = self.style_color(StyleColor::Text, 1.0);
                let dir = if self.win(wi).collapsed { Dir::Right } else { Dir::Down };
                self.render_arrow(crate::core::context::DrawTarget::Window(wi), Vec2::new(cb.min.x + bsz * 0.2, cb.min.y + bsz * 0.15), tcol, dir, 0.75);
                if collapse_right { text_max_x = cb.min.x - st.item_inner_spacing.x; } else { text_x = cb.max.x + st.item_inner_spacing.x; }
            }
            if p_open.is_some() {
                let bsz = line_h;
                let xb = close_box;
                let xid = hash_str("#CLOSE", wid);
                let (pressed, h, held) = self.button_behavior(xb, xid, ButtonFlags::NONE);
                if pressed {
                    if let Some(o) = p_open { *o = false; }
                }
                if h || held {
                    let c = self.style_color(if held { StyleColor::ButtonActive } else { StyleColor::ButtonHovered }, 1.0);
                    self.win_mut(wi).draw_list.add_circle_filled(xb.center(), bsz * 0.5, c);
                }
                let c = bsz * 0.22;
                let m = xb.center();
                let xc = self.style_color(StyleColor::Text, 1.0);
                let dl = &mut self.win_mut(wi).draw_list;
                dl.add_line_with(Vec2::new(m.x - c, m.y - c), Vec2::new(m.x + c, m.y + c), xc, 1.25);
                dl.add_line_with(Vec2::new(m.x + c, m.y - c), Vec2::new(m.x - c, m.y + c), xc, 1.25);
                text_max_x = minf(text_max_x, xb.min.x - st.item_inner_spacing.x);
            }
            self.win_mut(wi).clip_rect = content_clip;
            let vis = visible_label(name);
            let unsaved = flags.contains(WindowFlags::UNSAVED_DOCUMENT);
            let marker_w = if unsaved { line_h * 0.5 + st.item_inner_spacing.x } else { 0.0 };
            let tr = Rect::from_coords(text_x, title_rect.min.y, maxf(text_x, text_max_x - marker_w), title_rect.max.y);
            let tw = self.calc_text_size_with(vis, false, 0.0).x;
            let tx = maxf(tr.min.x, tr.min.x + (tr.width() - tw) * st.window_title_align.x);
            let tcol = self.style_color(StyleColor::Text, 1.0);
            let th = self.win(wi).title_bar_height;
            self.win_mut(wi).draw_list.push_clip_rect(tr);
            self.dl_text(crate::core::context::DrawTarget::Window(wi),
                         Vec2::new(tx.round(), (title_rect.min.y + (th - line_h) * 0.5).round()), tcol, vis.as_bytes(), 0.0);
            self.win_mut(wi).draw_list.pop_clip_rect();
            if unsaved {
                let mc = self.style_color(StyleColor::UnsavedMarker, 1.0);
                self.win_mut(wi).draw_list.add_circle_filled(
                    Vec2::new(minf(tx + tw, tr.max.x) + st.item_inner_spacing.x + line_h * 0.2, title_rect.center().y), line_h * 0.2, mc);
            }
        }

        // ----- Menu bar background -----
        if self.win(wi).menu_bar_height > 0.0 && !self.win(wi).collapsed {
            let mbc = self.style_color(StyleColor::MenuBarBg, 1.0);
            let bc = self.style_color(StyleColor::Border, 1.0);
            let w = self.win_mut(wi);
            let mb = Rect::from_coords(w.pos.x, w.pos.y + w.title_bar_height, w.pos.x + w.size.x, w.pos.y + w.title_bar_height + w.menu_bar_height);
            w.draw_list.add_rect_filled(mb.min, mb.max, mbc);
            w.draw_list.add_line(Vec2::new(mb.min.x, mb.max.y - 0.5), Vec2::new(mb.max.x, mb.max.y - 0.5), bc);
        }

        // ----- Scrollbars, resize grip, border -----
        let border = if kind == WindowKind::Child { 0.0 } else { st.window_border_size };
        if !self.win(wi).collapsed {
            if self.win(wi).scrollbar_y { self.scrollbar(wi, true); }
            if self.win(wi).scrollbar_x { self.scrollbar(wi, false); }
            if grip_rect.width() > 0.0 {
                let gc = if grip_held { StyleColor::ResizeGripActive } else if grip_hovered { StyleColor::ResizeGripHovered } else { StyleColor::ResizeGrip };
                let gcol = self.style_color(gc, 1.0);
                let w = self.win_mut(wi);
                let br = w.outer_rect.max - Vec2::new(border + 1.0, border + 1.0);
                let g = grip_rect.width() * 0.75;
                w.draw_list.add_triangle_filled(Vec2::new(br.x - g, br.y), br, Vec2::new(br.x, br.y - g), gcol);
            }
        }
        let draw_border = if kind == WindowKind::Child { self.win(wi).child_border } else { st.window_border_size > 0.0 };
        if draw_border && !flags.contains(WindowFlags::NO_BACKGROUND) {
            let bc = self.style_color(StyleColor::Border, 1.0);
            let thickness = if kind == WindowKind::Child { maxf(1.0, st.child_border_size) } else { st.window_border_size };
            let w = self.win_mut(wi);
            let o = w.outer_rect;
            w.draw_list.add_rect_with(o.min, o.max, bc, rounding, thickness, DrawFlags::NONE);
        }

        // ----- Content clip + layout cursor -----
        let w = self.win_mut(wi);
        let clip = w.clip_rect;
        w.draw_list.push_clip_rect(clip);
        w.cursor_start = Vec2::new(w.content_region.min.x - w.scroll.x - w.overscroll.x, w.content_region.min.y - w.scroll.y - w.overscroll.y);
        w.cursor = w.cursor_start;
        w.cursor_prev_line = w.cursor;
        w.cursor_max_x = w.cursor_start.x;
        w.cursor_max_y = w.cursor_start.y;
        w.curr_line_height = 0.0;
        w.prev_line_height = 0.0;
        w.indent = 0.0;
        w.indent_level = 0;
        w.next_item_width = 0.0;
        w.same_line_active = false;
        w.content_max = w.content_region.max;
        w.skip_items = w.collapsed || w.dock_hidden;
        self.next_window_data = Default::default();
        !self.win(wi).skip_items
    }

    fn revive_frozen(&mut self, wi: WinIdx, depth: i32) {
        let fc = self.frame_count;
        let children = self.win(wi).frozen_children.clone();
        self.win_mut(wi).children_this_frame = children.clone();
        for c in children {
            {
                let cw = self.win_mut(c);
                cw.active = true;
                cw.last_frame_active = fc;
            }
            if depth < 64 { self.revive_frozen(c, depth + 1); }
        }
    }

    fn snapshot_children(&mut self, wi: WinIdx, depth: i32) {
        let children = self.win(wi).children_this_frame.clone();
        self.win_mut(wi).frozen_children = children.clone();
        if depth < 64 {
            for c in children { self.snapshot_children(c, depth + 1); }
        }
    }

    /// Begins a window. `p_open`: show a close button that sets it to false.
    /// Returns false when collapsed or clipped (call `end()` either way).
    ///
    /// Uses `p_open = None`, `flags = WindowFlags::NONE`; [`begin_with`](Self::begin_with) takes every argument.
    pub fn begin(&mut self, name: &str) -> bool { self.begin_with(name, None, WindowFlags::NONE) }
    /// [`begin`](Self::begin) with every argument.
    ///
    /// Begins a window. `p_open`: show a close button that sets it to false.
    /// Returns false when collapsed or clipped (call `end()` either way).
    pub fn begin_with(&mut self, name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> bool {
        let closed_by_caller = p_open.as_deref().is_some_and(|o| !*o);
        let mut p_open = p_open;
        let open = self.begin_window_ex(name, p_open.as_deref_mut(), flags, WindowKind::Regular);
        let Some(cw) = self.current_window else { return false };
        if closed_by_caller || p_open.as_deref().is_some_and(|o| !*o) {
            let w = self.win_mut(cw);
            w.skip_items = true;
            w.hidden_frames = w.hidden_frames.max(1);
            return false;
        }
        if self.config.debug_begin_return_value_once || self.config.debug_begin_return_value_loop {
            let call = self.debug_begin_calls;
            self.debug_begin_calls += 1;
            let once = self.config.debug_begin_return_value_once && !self.win(cw).debug_begin_false_done;
            let looping = self.config.debug_begin_return_value_loop && self.debug_begin_calls_prev > 0
                && call == self.debug_begin_loop_index % self.debug_begin_calls_prev;
            if (once || looping) && !self.win(cw).frozen {
                let w = self.win_mut(cw);
                w.debug_begin_false_done = true;
                w.skip_items = true;
                return false;
            }
        }
        if open && self.config.windows_copy_contents_with_ctrl_c && !self.log_active && self.focus_id == Id::NONE
            && self.focused_window == Some(cw) && self.input.key_ctrl() && self.input.is_key_pressed(Key::C)
        {
            self.log_to_clipboard(-1);
            self.win_mut(cw).copy_contents_log = true;
        }
        open
    }

    /// Ends the current window.
    pub fn end(&mut self) {
        debug_assert!(!self.window_stack.is_empty(), "end() called without a matching begin().");
        let Some(&wi) = self.window_stack.last() else { return };
        if self.win(wi).frozen {
            self.id_stack.pop();
            self.window_stack.pop();
            self.current_window = self.window_stack.last().copied();
            self.update_text_scale();
            return;
        }
        if self.columns.is_active { self.columns(); }
        if self.win(wi).copy_contents_log {
            self.win_mut(wi).copy_contents_log = false;
            self.log_finish();
        }
        self.win_mut(wi).draw_list.pop_clip_rect();
        self.id_stack.pop();
        if self.win(wi).idle_capable { self.snapshot_children(wi, 0); }
        {
            let w = self.win_mut(wi);
            if w.keep_contents_size {
                w.keep_contents_size = false;
            } else if !w.collapsed {
                w.size_contents = Vec2::new(maxf(0.0, (w.cursor_max_x - w.cursor_start.x).ceil()),
                                            maxf(0.0, (w.cursor_max_y - w.cursor_start.y).ceil()));
            }
            w.appearing = false;
        }
        self.window_stack.pop();
        self.current_window = self.window_stack.last().copied();
        self.update_text_scale();
    }

    // -----------------------------------------------------------------------
    // Child windows
    // -----------------------------------------------------------------------

    fn is_window_within(&self, mut w: Option<WinIdx>, ancestor: WinIdx) -> bool {
        let mut depth = 0;
        while let Some(wi) = w {
            if depth >= 64 { break; }
            if wi == ancestor { return true; }
            w = self.win(wi).parent;
            depth += 1;
        }
        false
    }

    fn child_resize_edge(&mut self, child: WinIdx, x_axis: bool) {
        let o = self.win(child).outer_rect;
        const ZONE: f32 = 4.0;
        let hit = if x_axis { Rect::new(Vec2::new(o.max.x - ZONE, o.min.y), o.max) } else { Rect::new(Vec2::new(o.min.x, o.max.y - ZONE), o.max) };
        let id = hash_str(if x_axis { "#CHILD_RESIZE_X" } else { "#CHILD_RESIZE_Y" }, self.win(child).id);
        let mp = self.input.mouse_pos;
        let hovered = self.item_state.active_id == Id::NONE && self.is_window_within(self.hovered_window, child) && hit.contains(mp);
        if hovered && self.input.is_mouse_clicked(MouseButton::Left) {
            self.set_active_id(id, Some(child));
            self.item_state.active_id_click_offset = mp - o.max;
        }
        let held = self.item_state.active_id == id;
        if held {
            self.keep_alive_id(id);
            if self.input.is_mouse_down(MouseButton::Left) {
                let t = mp - self.item_state.active_id_click_offset;
                let w = self.win_mut(child);
                if x_axis { w.child_user_size.x = clampf(t.x - o.min.x, 16.0, 65536.0) } else { w.child_user_size.y = clampf(t.y - o.min.y, 16.0, 65536.0) }
            } else {
                self.clear_active_id();
            }
        }
        if hovered || held {
            self.mouse_cursor = if x_axis { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS };
            let col = self.style_color(if held { StyleColor::SeparatorActive } else { StyleColor::SeparatorHovered }, 1.0);
            let dl = &mut self.win_mut(child).draw_list;
            dl.push_clip_rect_with(o, false);
            if x_axis {
                dl.add_line_with(Vec2::new(o.max.x - 1.0, o.min.y), Vec2::new(o.max.x - 1.0, o.max.y), col, 2.0);
            } else {
                dl.add_line_with(Vec2::new(o.min.x, o.max.y - 1.0), Vec2::new(o.max.x, o.max.y - 1.0), col, 2.0);
            }
            dl.pop_clip_rect();
        }
    }

    fn begin_child_ex(&mut self, id_part: &str, mut size: Vec2, cf: ChildFlags, flags: WindowFlags) -> bool {
        let Some(parent) = self.current_window else { return false };
        let st = self.style.clone();
        let truncated: String = {
            let mut s = id_part;
            if s.len() > 160 {
                let mut end = 160;
                while !s.is_char_boundary(end) { end -= 1; }
                s = &s[..end];
            }
            s.to_string()
        };
        let mut name = format!("{}/{}", self.win(parent).name, truncated);
        if name.len() > 255 {
            let mut end = 255;
            while !name.is_char_boundary(end) { end -= 1; }
            name.truncate(end);
        }
        let existing = self.find_window_by_id(hash_str(&name, self.win(parent).id));

        let frame = cf.has(ChildFlags::FRAME_STYLE);
        let border = cf.has(ChildFlags::BORDERS) || (frame && st.frame_border_size > 0.0);
        let padded = border || frame || cf.has(ChildFlags::ALWAYS_USE_WINDOW_PADDING);
        let pad = if !padded { Vec2::ZERO } else if frame { st.frame_padding } else { st.window_padding };
        let auto_x = cf.has(ChildFlags::AUTO_RESIZE_X);
        let auto_y = cf.has(ChildFlags::AUTO_RESIZE_Y);
        let resize_x = cf.has(ChildFlags::RESIZE_X) && !auto_x;
        let resize_y = cf.has(ChildFlags::RESIZE_Y) && !auto_y;

        let avail = self.get_content_region_avail();
        if let Some(e) = existing {
            let ew = self.win(e);
            if resize_x && ew.child_user_size.x > 0.0 { size.x = ew.child_user_size.x; }
            if resize_y && ew.child_user_size.y > 0.0 { size.y = ew.child_user_size.y; }
        }
        let ex = existing.map(|e| self.win(e));
        if auto_x {
            size.x = match ex { Some(e) if e.size_contents.x > 0.0 => e.size_contents.x + pad.x * 2.0 + if e.scrollbar_y { st.scrollbar_size } else { 0.0 }, _ => 4.0 };
        } else if size.x <= 0.0 {
            size.x = maxf(avail.x + size.x, 4.0);
        }
        if auto_y {
            size.y = match ex { Some(e) if e.size_contents.y > 0.0 => e.size_contents.y + pad.y * 2.0 + if e.scrollbar_x { st.scrollbar_size } else { 0.0 }, _ => 4.0 };
        } else if size.y <= 0.0 {
            size.y = maxf(avail.y + size.y, 4.0);
        }
        size = Vec2::new(size.x.floor(), size.y.floor());

        let pos = self.win(parent).cursor;
        self.next_window_pos = pos;
        self.next_window_pos_set = true;
        self.next_window_size = size;
        self.next_window_size_set = true;
        self.next_child_border = border;
        self.next_child_flags = cf;

        if frame {
            let fbg = st.colors[StyleColor::FrameBg];
            self.push_style_color(StyleColor::ChildBg, fbg);
            self.push_style_var(StyleVar::ChildRounding, st.frame_rounding);
            self.push_style_var(StyleVar::ChildBorderSize, st.frame_border_size);
            self.push_style_var_vec2(StyleVar::WindowPadding, st.frame_padding);
        }
        let vis = self.begin_window_ex(&name, None,
            flags | WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE | WindowFlags::NO_MOVE | WindowFlags::NO_COLLAPSE,
            WindowKind::Child);
        if frame {
            self.pop_style_var_with(3);
            self.pop_style_color();
        }
        let Some(child) = self.current_window else { return false };
        self.win_mut(child).child_pos_in_parent = pos;
        if (auto_x || auto_y) && existing.is_none() {
            let w = self.win_mut(child);
            w.hidden_frames = w.hidden_frames.max(1);
        }
        if resize_x { self.child_resize_edge(child, true); }
        if resize_y { self.child_resize_edge(child, false); }
        let outer = self.win(child).outer_rect;
        let on_screen = self.is_item_visible_rect(outer);
        let measure = (auto_x || auto_y) && cf.has(ChildFlags::ALWAYS_AUTO_RESIZE);
        let show = vis && (on_screen || measure);
        if !show { self.win_mut(child).keep_contents_size = true; }
        show
    }

    /// Child window (`size` 0 = fill available; negative = available minus).
    ///
    /// Uses `size = Vec2::ZERO`, `child_flags = ChildFlags::NONE`, `flags = WindowFlags::NONE`; [`begin_child_with`](Self::begin_child_with) takes every argument.
    pub fn begin_child(&mut self, str_id: &str) -> bool { self.begin_child_with(str_id, Vec2::ZERO, ChildFlags::NONE, WindowFlags::NONE) }
    /// [`begin_child`](Self::begin_child) with every argument.
    ///
    /// Child window (`size` 0 = fill available; negative = available minus).
    pub fn begin_child_with(&mut self, str_id: &str, size: Vec2, child_flags: ChildFlags, flags: WindowFlags) -> bool {
        self.begin_child_ex(if str_id.is_empty() { "##child" } else { str_id }, size, child_flags, flags)
    }

    /// Child window named by an ID.
    pub fn begin_child_id(&mut self, id: Id, size: Vec2, child_flags: ChildFlags, flags: WindowFlags) -> bool {
        let name = format!("##{:016X}", id.0);
        self.begin_child_ex(&name, size, child_flags, flags)
    }

    pub fn end_child(&mut self) {
        let Some(child) = self.current_window else { return };
        debug_assert!(self.win(child).kind == WindowKind::Child, "end_child() without begin_child().");
        if self.win(child).kind != WindowKind::Child { return; }
        let sz = self.win(child).size;
        let pos = self.win(child).child_pos_in_parent;
        let id = self.win(child).id;
        self.end();
        if let Some(parent) = self.current_window {
            self.win_mut(parent).cursor = pos;
            self.item_size(sz, -1.0);
            self.item_state.last_item_id = id;
            self.item_state.last_item_rect = Rect::new(pos, pos + sz);
            self.item_state.last_item_hovered = self.hovered_window == Some(child);
        }
    }

    /// True if the rect intersects the parent clip region of the current window.
    pub(crate) fn is_item_visible_rect(&self, r: Rect) -> bool {
        let Some(wi) = self.current_window else { return false };
        let c = match self.win(wi).parent { Some(p) => self.win(p).clip_rect, None => self.window_screen_clip() };
        r.max.x > c.min.x && r.min.x < c.max.x && r.max.y > c.min.y && r.min.y < c.max.y
    }

    // -----------------------------------------------------------------------
    // Window queries
    // -----------------------------------------------------------------------

    pub fn get_window_width(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).size.x) }
    pub fn get_window_height(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).size.y) }
    pub fn get_window_pos(&self) -> Vec2 { self.current_window.map_or(Vec2::ZERO, |w| self.win(w).pos) }
    pub fn get_window_size(&self) -> Vec2 { self.current_window.map_or(Vec2::ZERO, |w| self.win(w).size) }
    pub fn is_window_collapsed(&self) -> bool { self.current_window.is_some_and(|w| self.win(w).collapsed) }
    pub fn is_window_appearing(&self) -> bool { self.current_window.is_some_and(|w| self.win(w).appearing) }

    /// `is_window_focused` with the default arguments.
    ///
    /// Uses `flags = FocusedFlags::NONE`; [`is_window_focused_with`](Self::is_window_focused_with) takes every argument.
    pub fn is_window_focused(&self) -> bool { self.is_window_focused_with(FocusedFlags::NONE) }
    /// [`is_window_focused`](Self::is_window_focused) with every argument.
    pub fn is_window_focused_with(&self, flags: FocusedFlags) -> bool {
        if flags.intersects(FocusedFlags::ANY_WINDOW) { return self.focused_window.is_some(); }
        let (Some(w), Some(fw)) = (self.current_window, self.focused_window) else { return false };
        let leaf = match self.focused_leaf { Some(l) if self.win(l).root == Some(fw) => l, _ => fw };
        let refw = if flags.intersects(FocusedFlags::ROOT_WINDOW) { self.win(w).root.unwrap_or(w) } else { w };
        if flags.intersects(FocusedFlags::CHILD_WINDOWS) { return self.is_window_within(Some(leaf), refw); }
        leaf == refw
    }

    /// `is_window_hovered` with the default arguments.
    ///
    /// Uses `flags = HoveredFlags::NONE`; [`is_window_hovered_with`](Self::is_window_hovered_with) takes every argument.
    pub fn is_window_hovered(&self) -> bool { self.is_window_hovered_with(HoveredFlags::NONE) }
    /// [`is_window_hovered`](Self::is_window_hovered) with every argument.
    pub fn is_window_hovered_with(&self, flags: HoveredFlags) -> bool {
        if flags.intersects(HoveredFlags::ANY_WINDOW) { return self.hovered_window.is_some(); }
        let (Some(w), Some(_)) = (self.current_window, self.hovered_window) else { return false };
        if flags.intersects(HoveredFlags::ROOT_WINDOW) || flags.intersects(HoveredFlags::CHILD_WINDOWS) {
            if self.hovered_root != self.win(w).root { return false; }
        } else if self.hovered_window != Some(w) {
            return false;
        }
        if !flags.intersects(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) && self.item_state.active_id != Id::NONE
            && self.item_state.active_id_window != Some(w) && self.item_state.active_id != self.win(w).move_id
        {
            return false;
        }
        true
    }

    pub fn set_window_focus(&mut self) { let w = self.current_window; self.focus_window(w); }
    pub fn set_window_focus_by_name(&mut self, name: &str) { let w = self.find_window_by_name(name); self.focus_window(w); }

    fn window_cond(&mut self, wi: WinIdx, cond: Cond, bit: u8) -> bool {
        let w = self.win_mut(wi);
        match cond {
            Cond::Once => {
                if w.cond_set_done & bit != 0 { return false; }
                w.cond_set_done |= bit;
                true
            }
            Cond::FirstUseEver => {
                if w.cond_set_done & bit != 0 || w.loaded_from_settings { return false; }
                w.cond_set_done |= bit;
                true
            }
            Cond::Appearing => w.appearing || !w.was_active,
            Cond::Always => true,
        }
    }
    fn apply_window_pos(&mut self, wi: Option<WinIdx>, pos: Vec2, c: Cond) {
        let Some(wi) = wi else { return };
        if self.window_cond(wi, c, 1) && pos.is_finite() { self.win_mut(wi).pos = pos; }
    }
    fn apply_window_size(&mut self, wi: Option<WinIdx>, size: Vec2, c: Cond) {
        let Some(wi) = wi else { return };
        if self.window_cond(wi, c, 2) && size.is_finite() { self.win_mut(wi).size = Vec2::new(maxf(size.x, 0.0), maxf(size.y, 0.0)); }
    }
    fn apply_window_collapsed(&mut self, wi: Option<WinIdx>, collapsed: bool, c: Cond) {
        let Some(wi) = wi else { return };
        if self.window_cond(wi, c, 4) { self.win_mut(wi).collapsed = collapsed; }
    }
    /// `set_window_pos` with the default arguments.
    ///
    /// Uses `cond = Cond::Always`; [`set_window_pos_with`](Self::set_window_pos_with) takes every argument.
    pub fn set_window_pos(&mut self, pos: Vec2) { self.set_window_pos_with(pos, Cond::Always) }
    /// [`set_window_pos`](Self::set_window_pos) with every argument.
    pub fn set_window_pos_with(&mut self, pos: Vec2, cond: Cond) { let w = self.current_window; self.apply_window_pos(w, pos, cond); }
    /// `set_window_size` with the default arguments.
    ///
    /// Uses `cond = Cond::Always`; [`set_window_size_with`](Self::set_window_size_with) takes every argument.
    pub fn set_window_size(&mut self, size: Vec2) { self.set_window_size_with(size, Cond::Always) }
    /// [`set_window_size`](Self::set_window_size) with every argument.
    pub fn set_window_size_with(&mut self, size: Vec2, cond: Cond) { let w = self.current_window; self.apply_window_size(w, size, cond); }
    /// `set_window_collapsed` with the default arguments.
    ///
    /// Uses `cond = Cond::Always`; [`set_window_collapsed_with`](Self::set_window_collapsed_with) takes every argument.
    pub fn set_window_collapsed(&mut self, collapsed: bool) { self.set_window_collapsed_with(collapsed, Cond::Always) }
    /// [`set_window_collapsed`](Self::set_window_collapsed) with every argument.
    pub fn set_window_collapsed_with(&mut self, collapsed: bool, cond: Cond) { let w = self.current_window; self.apply_window_collapsed(w, collapsed, cond); }
    pub fn set_window_pos_by_name(&mut self, name: &str, pos: Vec2, cond: Cond) { let w = self.find_window_by_name(name); self.apply_window_pos(w, pos, cond); }
    pub fn set_window_size_by_name(&mut self, name: &str, size: Vec2, cond: Cond) { let w = self.find_window_by_name(name); self.apply_window_size(w, size, cond); }
    pub fn set_window_collapsed_by_name(&mut self, name: &str, collapsed: bool, cond: Cond) {
        let w = self.find_window_by_name(name);
        self.apply_window_collapsed(w, collapsed, cond);
    }
    /// Text scale of the current window (0.1..10).
    pub fn set_window_font_scale(&mut self, scale: f32) {
        if let Some(w) = self.current_window { self.set_window_text_scale(w, scale); }
    }

    // -----------------------------------------------------------------------
    // Next-window overrides
    // -----------------------------------------------------------------------

    /// Position of the next window; `pivot` (0.5, 0.5) centres it on `pos`.
    ///
    /// Uses `pivot = Vec2::ZERO`; [`set_next_window_pos_with`](Self::set_next_window_pos_with) takes every argument.
    pub fn set_next_window_pos(&mut self, pos: Vec2, cond: Cond) { self.set_next_window_pos_with(pos, cond, Vec2::ZERO) }
    /// [`set_next_window_pos`](Self::set_next_window_pos) with every argument.
    ///
    /// Position of the next window; `pivot` (0.5, 0.5) centres it on `pos`.
    pub fn set_next_window_pos_with(&mut self, pos: Vec2, cond: Cond, pivot: Vec2) {
        self.next_window_pos_cond = cond;
        self.next_window_pos = pos;
        self.next_window_pos_pivot = pivot;
        self.next_window_pos_set = true;
    }
    /// `set_next_window_size` with the default arguments.
    ///
    /// Uses `cond = Cond::Always`; [`set_next_window_size_with`](Self::set_next_window_size_with) takes every argument.
    pub fn set_next_window_size(&mut self, size: Vec2) { self.set_next_window_size_with(size, Cond::Always) }
    /// [`set_next_window_size`](Self::set_next_window_size) with every argument.
    pub fn set_next_window_size_with(&mut self, size: Vec2, cond: Cond) {
        self.next_window_size = size;
        self.next_window_size_set = true;
        self.next_window_size_cond = cond;
    }
    /// `set_next_window_collapsed` with the default arguments.
    ///
    /// Uses `cond = Cond::Always`; [`set_next_window_collapsed_with`](Self::set_next_window_collapsed_with) takes every argument.
    pub fn set_next_window_collapsed(&mut self, collapsed: bool) { self.set_next_window_collapsed_with(collapsed, Cond::Always) }
    /// [`set_next_window_collapsed`](Self::set_next_window_collapsed) with every argument.
    pub fn set_next_window_collapsed_with(&mut self, collapsed: bool, cond: Cond) {
        self.next_window_collapsed = collapsed;
        self.next_window_collapsed_set = true;
        self.next_window_collapsed_cond = cond;
    }
    pub fn set_next_window_focus(&mut self) { self.next_window_focus = true; }
    pub fn set_next_window_bg_alpha(&mut self, alpha: f32) {
        self.next_window_bg_alpha = alpha;
        self.next_window_bg_alpha_set = true;
    }
    pub fn set_next_window_content_size(&mut self, size: Vec2) {
        self.next_window_data.content_size = size;
        self.next_window_data.content_size_set = true;
    }
    /// Size limits (a negative min and max on an axis keeps the current size on it).
    ///
    /// Uses `callback = None`; [`set_next_window_size_constraints_with`](Self::set_next_window_size_constraints_with) takes every argument.
    pub fn set_next_window_size_constraints(&mut self, mn: Vec2, mx: Vec2) { self.set_next_window_size_constraints_with(mn, mx, None) }
    /// [`set_next_window_size_constraints`](Self::set_next_window_size_constraints) with every argument.
    ///
    /// Size limits (a negative min and max on an axis keeps the current size on it).
    pub fn set_next_window_size_constraints_with(&mut self, mn: Vec2, mx: Vec2, callback: Option<crate::core::context::SizeCallback>) {
        let n = &mut self.next_window_data;
        n.size_constraint_min = mn;
        n.size_constraint_max = mx;
        n.size_constraints_set = true;
        n.size_callback = callback;
    }
    pub fn set_next_window_scroll(&mut self, scroll: Vec2) {
        self.next_window_data.scroll = scroll;
        self.next_window_data.scroll_set = true;
    }
    /// Replays the window's last drawing while it is idle (not hovered, not
    /// focused, no `interval` elapsed), skipping its contents.
    /// `interval`: a non-finite or negative value means 0 (refresh only on input).
    ///
    /// Uses `on_hover = true`, `on_focus = true`; [`set_next_window_refresh_when_idle_with`](Self::set_next_window_refresh_when_idle_with) takes every argument.
    pub fn set_next_window_refresh_when_idle(&mut self, interval: f32) { self.set_next_window_refresh_when_idle_with(interval, true, true) }
    /// [`set_next_window_refresh_when_idle`](Self::set_next_window_refresh_when_idle) with every argument.
    ///
    /// Replays the window's last drawing while it is idle (not hovered, not
    /// focused, no `interval` elapsed), skipping its contents.
    /// `interval`: a non-finite or negative value means 0 (refresh only on input).
    pub fn set_next_window_refresh_when_idle_with(&mut self, interval: f32, on_hover: bool, on_focus: bool) {
        self.next_window_refresh_when_idle = true;
        // C++: std::isfinite(interval) ? std::max(interval, 0.0f) : 0.0f
        self.next_window_idle_interval = if interval.is_finite() { if interval < 0.0 { 0.0 } else { interval } } else { 0.0 };
        self.next_window_idle_on_hover = on_hover;
        self.next_window_idle_on_focus = on_focus;
    }

    // -----------------------------------------------------------------------
    // Scrolling
    // -----------------------------------------------------------------------

    pub fn get_scroll_x(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).scroll.x) }
    pub fn get_scroll_y(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).scroll.y) }
    pub fn get_scroll_max_x(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).scroll_max.x) }
    pub fn get_scroll_max_y(&self) -> f32 { self.current_window.map_or(0.0, |w| self.win(w).scroll_max.y) }
    pub fn set_scroll_x(&mut self, x: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.scroll_target.x = maxf(0.0, x);
            w.scroll_target_ratio.x = 0.0;
        }
    }
    pub fn set_scroll_y(&mut self, y: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.scroll_target.y = maxf(0.0, y);
            w.scroll_target_ratio.y = 0.0;
        }
    }
    /// `set_scroll_from_pos_x` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`set_scroll_from_pos_x_with`](Self::set_scroll_from_pos_x_with) takes every argument.
    pub fn set_scroll_from_pos_x(&mut self, local_x: f32) { self.set_scroll_from_pos_x_with(local_x, 0.5) }
    /// [`set_scroll_from_pos_x`](Self::set_scroll_from_pos_x) with every argument.
    pub fn set_scroll_from_pos_x_with(&mut self, local_x: f32, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.scroll_target.x = maxf(0.0, local_x + w.scroll.x);
            w.scroll_target_ratio.x = clampf(center_ratio, 0.0, 1.0);
        }
    }
    /// `set_scroll_from_pos_y` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`set_scroll_from_pos_y_with`](Self::set_scroll_from_pos_y_with) takes every argument.
    pub fn set_scroll_from_pos_y(&mut self, local_y: f32) { self.set_scroll_from_pos_y_with(local_y, 0.5) }
    /// [`set_scroll_from_pos_y`](Self::set_scroll_from_pos_y) with every argument.
    pub fn set_scroll_from_pos_y_with(&mut self, local_y: f32, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win_mut(wi);
            w.scroll_target.y = maxf(0.0, local_y + w.scroll.y);
            w.scroll_target_ratio.y = clampf(center_ratio, 0.0, 1.0);
        }
    }
    /// `set_scroll_here_x` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`set_scroll_here_x_with`](Self::set_scroll_here_x_with) takes every argument.
    pub fn set_scroll_here_x(&mut self) { self.set_scroll_here_x_with(0.5) }
    /// [`set_scroll_here_x`](Self::set_scroll_here_x) with every argument.
    pub fn set_scroll_here_x_with(&mut self, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let r = self.item_state.last_item_rect;
            let x = r.min.x + (r.max.x - r.min.x) * center_ratio - self.win(wi).inner_rect.min.x;
            self.set_scroll_from_pos_x_with(x, center_ratio);
        }
    }
    /// `set_scroll_here_y` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`set_scroll_here_y_with`](Self::set_scroll_here_y_with) takes every argument.
    pub fn set_scroll_here_y(&mut self) { self.set_scroll_here_y_with(0.5) }
    /// [`set_scroll_here_y`](Self::set_scroll_here_y) with every argument.
    pub fn set_scroll_here_y_with(&mut self, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let w = self.win(wi);
            let y = w.cursor_prev_line.y + w.prev_line_height * center_ratio - w.inner_rect.min.y;
            self.set_scroll_from_pos_y_with(y, center_ratio);
        }
    }
    pub fn set_scroll_x_smooth(&mut self, x: f32) {
        if let Some(wi) = self.current_window { if x.is_finite() { self.win_mut(wi).scroll_smooth_target.x = maxf(0.0, x); } }
    }
    pub fn set_scroll_y_smooth(&mut self, y: f32) {
        if let Some(wi) = self.current_window { if y.is_finite() { self.win_mut(wi).scroll_smooth_target.y = maxf(0.0, y); } }
    }
    /// `set_scroll_here_y_smooth` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`set_scroll_here_y_smooth_with`](Self::set_scroll_here_y_smooth_with) takes every argument.
    pub fn set_scroll_here_y_smooth(&mut self) { self.set_scroll_here_y_smooth_with(0.5) }
    /// [`set_scroll_here_y_smooth`](Self::set_scroll_here_y_smooth) with every argument.
    pub fn set_scroll_here_y_smooth_with(&mut self, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let cr = clampf(center_ratio, 0.0, 1.0);
            let w = self.win_mut(wi);
            let y = w.cursor_prev_line.y + w.prev_line_height * cr - w.inner_rect.min.y;
            w.scroll_smooth_target.y = maxf(0.0, y + w.scroll.y - cr * w.inner_rect.height());
        }
    }
    fn item_scroll_target_y(&self, wi: WinIdx, r: Rect, center_ratio: f32) -> f32 {
        let cr = clampf(center_ratio, 0.0, 1.0);
        let w = self.win(wi);
        let y = r.min.y + (r.max.y - r.min.y) * cr - w.inner_rect.min.y;
        maxf(0.0, y + w.scroll.y - cr * w.inner_rect.height())
    }
    /// `scroll_to_item` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`scroll_to_item_with`](Self::scroll_to_item_with) takes every argument.
    pub fn scroll_to_item(&mut self) { self.scroll_to_item_with(0.5) }
    /// [`scroll_to_item`](Self::scroll_to_item) with every argument.
    pub fn scroll_to_item_with(&mut self, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let t = self.item_scroll_target_y(wi, self.item_state.last_item_rect, center_ratio);
            let w = self.win_mut(wi);
            w.scroll_target.y = t;
            w.scroll_target_ratio.y = 0.0;
        }
    }
    /// `scroll_to_item_smooth` with the default arguments.
    ///
    /// Uses `center_ratio = 0.5`; [`scroll_to_item_smooth_with`](Self::scroll_to_item_smooth_with) takes every argument.
    pub fn scroll_to_item_smooth(&mut self) { self.scroll_to_item_smooth_with(0.5) }
    /// [`scroll_to_item_smooth`](Self::scroll_to_item_smooth) with every argument.
    pub fn scroll_to_item_smooth_with(&mut self, center_ratio: f32) {
        if let Some(wi) = self.current_window {
            let t = self.item_scroll_target_y(wi, self.item_state.last_item_rect, center_ratio);
            self.win_mut(wi).scroll_smooth_target.y = t;
        }
    }
    /// Touch rubber-band offset of the current window.
    pub fn get_window_overscroll(&self) -> Vec2 { self.current_window.map_or(Vec2::ZERO, |w| self.win(w).overscroll) }
}
