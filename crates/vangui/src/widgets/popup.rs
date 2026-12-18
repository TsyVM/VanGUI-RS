//! Popups, modals, context menus and tooltips (port of `src/widgets/vg_popup.vg`).
//!
//! Popups are top-level windows above regular windows in the z-order.
//! `open_popup()` records a request at the current nesting level;
//! `begin_popup()` only succeeds when that level's entry matches. A click
//! outside every open popup closes them (modals excepted).

use crate::core::context::Context;
use crate::core::flags::{HoveredFlags, PopupFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::types::{Id, Vec2};
use crate::core::window_state::{PopupData, WinIdx, WindowKind};
use crate::text::layout::visible_label;

impl Context {
    /// Closes the popups above `remaining`, restoring focus to the opener.
    pub(crate) fn close_popups_over(&mut self, remaining: usize) {
        if remaining >= self.open_popup_stack.len() { return; }
        let restore = self.open_popup_stack[remaining].parent_window;
        self.open_popup_stack.truncate(remaining);
        if let Some(r) = restore {
            let w = self.win(r);
            if w.kind != WindowKind::Tooltip { self.focused_window = Some(w.root.unwrap_or(r)); }
        }
    }

    pub fn is_any_popup_open(&self) -> bool { !self.open_popup_stack.is_empty() }

    /// Window of the top-most open modal that was shown last frame.
    pub(crate) fn get_top_most_modal(&self) -> Option<WinIdx> {
        for p in self.open_popup_stack.iter().rev() {
            if p.modal {
                if let Some(w) = p.window {
                    if self.win(w).was_active { return Some(w); }
                }
            }
        }
        None
    }

    fn popup_id(&self, str_id: &str) -> Id { hash_str(str_id, self.id_seed()) }

    pub(crate) fn open_popup_ex(&mut self, id: Id, modal: bool) {
        let level = self.begin_popup_stack.len();
        if level < self.open_popup_stack.len() && self.open_popup_stack[level].id == id
            && self.open_popup_stack[level].open_frame == self.frame_count
        {
            return;
        }
        let mut p = PopupData {
            id,
            parent_window: self.current_window,
            open_pos: if self.next_popup_pos_set { self.next_popup_pos } else { self.input.mouse_pos },
            open_mouse_pos: self.input.mouse_pos,
            open_frame: self.frame_count,
            modal,
            window: None,
        };
        self.next_popup_pos_set = false;
        if level < self.open_popup_stack.len() {
            if self.open_popup_stack[level].id == id { p.window = self.open_popup_stack[level].window; }
            self.open_popup_stack.truncate(level);
        }
        self.open_popup_stack.push(p);
    }

    /// Opens the popup `str_id` at the current level.
    pub fn open_popup(&mut self, str_id: &str) {
        let id = self.popup_id(str_id);
        self.open_popup_ex(id, false);
    }

    /// `open_popup` with `NO_REOPEN` / `NO_OPEN_OVER_EXISTING_POPUP`.
    pub fn open_popup_with_flags(&mut self, str_id: &str, flags: PopupFlags) {
        let id = self.popup_id(str_id);
        let level = self.begin_popup_stack.len();
        if flags.intersects(PopupFlags::NO_OPEN_OVER_EXISTING_POPUP) && level < self.open_popup_stack.len() { return; }
        if flags.intersects(PopupFlags::NO_REOPEN) && level < self.open_popup_stack.len() && self.open_popup_stack[level].id == id { return; }
        self.open_popup_ex(id, false);
    }

    pub fn open_popup_id(&mut self, id: Id) { self.open_popup_ex(id, false); }

    pub fn is_popup_open(&self, str_id: &str) -> bool {
        let id = self.popup_id(str_id);
        let level = self.begin_popup_stack.len();
        level < self.open_popup_stack.len() && self.open_popup_stack[level].id == id
    }

    /// `ANY_POPUP_ID`: any popup at this level; `ANY_POPUP_LEVEL`: at any level.
    pub fn is_popup_open_with_flags(&self, str_id: &str, flags: PopupFlags) -> bool {
        let any_id = flags.intersects(PopupFlags::ANY_POPUP_ID);
        let any_level = flags.intersects(PopupFlags::ANY_POPUP_LEVEL);
        if any_id && any_level { return !self.open_popup_stack.is_empty(); }
        let level = self.begin_popup_stack.len();
        if any_id { return level < self.open_popup_stack.len(); }
        let id = self.popup_id(str_id);
        if any_level { return self.open_popup_stack.iter().any(|p| p.id == id); }
        level < self.open_popup_stack.len() && self.open_popup_stack[level].id == id
    }

    /// Closes the popup being built and every popup above it.
    pub fn close_current_popup(&mut self) {
        let Some(top) = self.begin_popup_stack.last() else { return };
        let id = top.id;
        if let Some(i) = self.open_popup_stack.iter().position(|p| p.id == id) { self.close_popups_over(i); }
    }

    /// Begins the window of the popup at the current level if it is open.
    pub(crate) fn begin_popup_window(&mut self, id: Id, flags: WindowFlags, kind: WindowKind, title: Option<&str>, p_open: Option<&mut bool>) -> bool {
        let level = self.begin_popup_stack.len();
        if level >= self.open_popup_stack.len() || self.open_popup_stack[level].id != id {
            self.next_window_pos_set = false;
            self.next_window_size_set = false;
            self.next_window_data = Default::default();
            return false;
        }
        let pd = self.open_popup_stack[level];
        let mut name = match title {
            Some(t) => format!("{}##Popup_{:016x}", t, id.0),
            None => format!("##Popup_{:016x}", id.0),
        };
        if name.len() > 95 {
            let mut end = 95;
            while !name.is_char_boundary(end) { end -= 1; }
            name.truncate(end);
        }
        let existing = self.find_window_by_name(&name);
        let appearing = existing.is_none_or(|w| !self.win(w).was_active);
        if kind == WindowKind::Modal {
            if !self.next_window_pos_set {
                let c = Vec2::new(self.display_size.x * 0.5, self.display_size.y * 0.5);
                self.set_next_window_pos_with(c, crate::core::flags::Cond::Always, Vec2::new(0.5, 0.5));
            }
        } else if !self.next_window_pos_set && appearing {
            self.set_next_window_pos(pd.open_pos, crate::core::flags::Cond::Always);
        }
        let wf = flags | WindowFlags::NO_RESIZE | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_COLLAPSE | WindowFlags::NO_DOCKING
            | if kind == WindowKind::Modal { WindowFlags::NONE } else { WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE };
        self.begin_popup_stack.push(pd);
        let open = self.begin_window_ex(&name, p_open, wf, kind);
        let w = self.current_window;
        if let Some(wi) = w { self.win_mut(wi).popup_id = id; }
        if let Some(p) = self.open_popup_stack.iter_mut().find(|p| p.id == id) { p.window = w; }
        if let Some(top) = self.begin_popup_stack.last_mut() { top.window = w; }
        if !open {
            self.end();
            self.begin_popup_stack.pop();
            return false;
        }
        true
    }

    /// Begins the popup `str_id` if it is open (end it with `end_popup()`).
    ///
    /// Uses `flags = WindowFlags::NONE`; [`begin_popup_with`](Self::begin_popup_with) takes every argument.
    pub fn begin_popup(&mut self, str_id: &str) -> bool { self.begin_popup_with(str_id, WindowFlags::NONE) }
    /// [`begin_popup`](Self::begin_popup) with every argument.
    ///
    /// Begins the popup `str_id` if it is open (end it with `end_popup()`).
    pub fn begin_popup_with(&mut self, str_id: &str, flags: WindowFlags) -> bool {
        let id = self.popup_id(str_id);
        self.begin_popup_window(id, flags, WindowKind::Popup, None, None)
    }

    /// Modal popup with a title bar, centred unless positioned. `p_open`
    /// adds a close button; clearing it closes the modal.
    ///
    /// Uses `p_open = None`, `flags = WindowFlags::NONE`; [`begin_popup_modal_with`](Self::begin_popup_modal_with) takes every argument.
    pub fn begin_popup_modal(&mut self, name: &str) -> bool { self.begin_popup_modal_with(name, None, WindowFlags::NONE) }
    /// [`begin_popup_modal`](Self::begin_popup_modal) with every argument.
    ///
    /// Modal popup with a title bar, centred unless positioned. `p_open`
    /// adds a close button; clearing it closes the modal.
    pub fn begin_popup_modal_with(&mut self, name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> bool {
        let id = self.popup_id(name);
        let mut p_open = p_open;
        if p_open.as_deref().is_some_and(|o| !*o) {
            if let Some(i) = self.open_popup_stack.iter().position(|p| p.id == id) { self.close_popups_over(i); }
            return false;
        }
        let level = self.begin_popup_stack.len();
        if level < self.open_popup_stack.len() && self.open_popup_stack[level].id == id { self.open_popup_stack[level].modal = true; }
        let title = visible_label(name).to_string();
        let open = self.begin_popup_window(id, flags, WindowKind::Modal, Some(&title), p_open.as_deref_mut());
        if open && p_open.as_deref().is_some_and(|o| !*o) {
            self.end_popup();
            if let Some(i) = self.open_popup_stack.iter().position(|p| p.id == id) { self.close_popups_over(i); }
            return false;
        }
        open
    }

    pub fn end_popup(&mut self) {
        debug_assert!(!self.begin_popup_stack.is_empty(), "end_popup() without a successful begin_popup*()");
        if self.begin_popup_stack.is_empty() { return; }
        self.end();
        self.begin_popup_stack.pop();
    }

    /// Opens a popup when the last item is released with `mb`.
    ///
    /// Uses `str_id = None`, `mb = MouseButton::Right`; [`open_popup_on_item_click_with`](Self::open_popup_on_item_click_with) takes every argument.
    pub fn open_popup_on_item_click(&mut self) { self.open_popup_on_item_click_with(None, MouseButton::Right) }
    /// [`open_popup_on_item_click`](Self::open_popup_on_item_click) with every argument.
    ///
    /// Opens a popup when the last item is released with `mb`.
    pub fn open_popup_on_item_click_with(&mut self, str_id: Option<&str>, mb: MouseButton) {
        if self.is_item_hovered() && self.input.is_mouse_released(mb) {
            let id = match str_id { Some(s) => self.popup_id(s), None => self.item_state.last_item_id };
            if id != Id::NONE { self.open_popup_ex(id, false); }
        }
    }

    /// Context menu of the last item.
    ///
    /// Uses `str_id = None`, `mb = MouseButton::Right`; [`begin_popup_context_item_with`](Self::begin_popup_context_item_with) takes every argument.
    pub fn begin_popup_context_item(&mut self) -> bool { self.begin_popup_context_item_with(None, MouseButton::Right) }
    /// [`begin_popup_context_item`](Self::begin_popup_context_item) with every argument.
    ///
    /// Context menu of the last item.
    pub fn begin_popup_context_item_with(&mut self, str_id: Option<&str>, mb: MouseButton) -> bool {
        let id = match str_id { Some(s) => self.popup_id(s), None => self.item_state.last_item_id };
        debug_assert!(id != Id::NONE, "begin_popup_context_item(): previous item has no ID — pass a str_id");
        if id == Id::NONE { return false; }
        if self.is_item_hovered() && self.input.is_mouse_released(mb) { self.open_popup_ex(id, false); }
        self.begin_popup_window(id, WindowFlags::NONE, WindowKind::Popup, None, None)
    }

    /// Context menu of the current window's empty space.
    ///
    /// Uses `str_id = None`, `mb = MouseButton::Right`; [`begin_popup_context_window_with`](Self::begin_popup_context_window_with) takes every argument.
    pub fn begin_popup_context_window(&mut self) -> bool { self.begin_popup_context_window_with(None, MouseButton::Right) }
    /// [`begin_popup_context_window`](Self::begin_popup_context_window) with every argument.
    ///
    /// Context menu of the current window's empty space.
    pub fn begin_popup_context_window_with(&mut self, str_id: Option<&str>, mb: MouseButton) -> bool {
        let id = self.popup_id(str_id.unwrap_or("window_context"));
        if self.input.is_mouse_released(mb) && self.is_window_hovered() && !self.is_any_item_hovered() {
            self.open_popup_ex(id, false);
        }
        self.begin_popup_window(id, WindowFlags::NONE, WindowKind::Popup, None, None)
    }

    /// Context menu for clicks where no window is.
    ///
    /// Uses `str_id = None`, `mb = MouseButton::Right`; [`begin_popup_context_void_with`](Self::begin_popup_context_void_with) takes every argument.
    pub fn begin_popup_context_void(&mut self) -> bool { self.begin_popup_context_void_with(None, MouseButton::Right) }
    /// [`begin_popup_context_void`](Self::begin_popup_context_void) with every argument.
    ///
    /// Context menu for clicks where no window is.
    pub fn begin_popup_context_void_with(&mut self, str_id: Option<&str>, mb: MouseButton) -> bool {
        let id = self.popup_id(str_id.unwrap_or("void_context"));
        if self.input.is_mouse_released(mb) && self.hovered_root.is_none() && self.is_mouse_pos_valid() {
            self.open_popup_ex(id, false);
        }
        self.begin_popup_window(id, WindowFlags::NONE, WindowKind::Popup, None, None)
    }

    pub fn get_mouse_pos_on_opening_current_popup(&self) -> Vec2 {
        if let Some(p) = self.begin_popup_stack.last() { return p.open_mouse_pos; }
        if let Some(p) = self.open_popup_stack.last() { return p.open_mouse_pos; }
        self.input.mouse_pos
    }

    /// Position for the next `open_popup()` (default: the mouse).
    pub fn set_next_popup_pos(&mut self, pos: Vec2) {
        self.next_popup_pos = pos;
        self.next_popup_pos_set = true;
    }

    // -----------------------------------------------------------------------
    // Tooltips
    // -----------------------------------------------------------------------

    /// Tooltip window next to the mouse (end it with `end_tooltip()`).
    pub fn begin_tooltip(&mut self) -> bool {
        let mp = self.input.mouse_pos;
        self.set_next_window_pos(Vec2::new(mp.x + 16.0, mp.y + 18.0), crate::core::flags::Cond::Always);
        self.begin_window_ex("##Tooltip", None,
            WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_RESIZE | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_INPUTS,
            WindowKind::Tooltip)
    }

    pub fn end_tooltip(&mut self) {
        debug_assert!(self.current_window.is_some_and(|w| self.win(w).kind == WindowKind::Tooltip), "end_tooltip() mismatch");
        self.end();
    }

    /// Tooltip with one line of text (at most 1023 bytes, as the C++ buffer).
    pub fn set_tooltip(&mut self, text: impl AsRef<str>) {
        let t = truncate_utf8(text.as_ref(), 1023);
        if self.begin_tooltip() {
            self.text(t);
            self.end_tooltip();
        }
    }

    /// Tooltip of the last item, after the tooltip hover delay.
    pub fn begin_item_tooltip(&mut self) -> bool {
        if !self.is_item_hovered_with(HoveredFlags::FOR_TOOLTIP) { return false; }
        self.begin_tooltip()
    }

    pub fn set_item_tooltip(&mut self, text: &str) {
        if !self.is_item_hovered_with(HoveredFlags::FOR_TOOLTIP) { return; }
        self.set_tooltip(text);
    }
}

/// The longest prefix of at most `max` bytes ending on a character boundary.
pub(crate) fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max { return s; }
    let mut end = max;
    while !s.is_char_boundary(end) { end -= 1; }
    &s[..end]
}
