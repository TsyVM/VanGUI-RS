//! Menu bars, menus and menu items (port of `src/widgets/vg_menu.vg`).
//!
//! Menus are popups (`WindowKind::Menu`). In a menu bar, clicking a menu opens
//! it and hovering a sibling switches to it; inside a menu, hovering a
//! sub-menu opens it to the right. Activating a menu item closes the chain.

use crate::core::context::{Context, DrawTarget, MenuBarBackup};
use crate::core::flags::{ButtonFlags, Cond, WindowFlags, ITEM_FLAG_AUTO_CLOSE_POPUPS};
use crate::core::id::hash_str;
use crate::core::math::maxf;
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{Rect, Vec2};
use crate::core::window_state::{WinIdx, WindowKind};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

/// Shared horizontal (menu bar) / vertical (inside a menu) item layout.
struct MenuItemGeom {
    bb: Rect,
    highlight: Rect,
    text_pos: Vec2,
}

impl Context {
    fn in_menu_bar(&self) -> bool { self.current_window.is_some() && self.menu_bar_window == self.current_window }

    /// Starts the menu bar of a window created with `WindowFlags::MENU_BAR`.
    pub fn begin_menu_bar(&mut self) -> bool {
        let Some(wi) = self.current_window else { return false };
        let w = self.win(wi);
        if w.collapsed || !w.flags.intersects(WindowFlags::MENU_BAR) || w.menu_bar_height <= 0.0 {
            return false;
        }
        debug_assert!(self.menu_bar_window.is_none(), "nested begin_menu_bar()");
        let backup = MenuBarBackup {
            cursor: w.cursor,
            cursor_start: w.cursor_start,
            cursor_prev_line: w.cursor_prev_line,
            max_x: w.cursor_max_x,
            max_y: w.cursor_max_y,
            line_h: w.curr_line_height,
            prev_line_h: w.prev_line_height,
        };
        let bar = Rect::from_coords(w.pos.x, w.pos.y + w.title_bar_height, w.pos.x + w.size.x, w.pos.y + w.title_bar_height + w.menu_bar_height);
        self.menu_bar_backup = backup;
        let pad_x = self.style.window_padding.x * 0.5;
        let w = self.win_mut(wi);
        w.draw_list.push_clip_rect_with(bar, false);
        let old = w.clip_rect;
        w.clip_rect_stack.push(old);
        w.clip_rect = bar;
        w.cursor = Vec2::new(bar.min.x + pad_x, bar.min.y);
        self.menu_bar_window = Some(wi);
        self.menu_bar_rect = bar;
        true
    }

    pub fn end_menu_bar(&mut self) {
        let Some(wi) = self.current_window else { return };
        debug_assert!(self.menu_bar_window == Some(wi), "end_menu_bar() without begin_menu_bar()");
        if self.menu_bar_window != Some(wi) {
            return;
        }
        let b = self.menu_bar_backup;
        let w = self.win_mut(wi);
        w.draw_list.pop_clip_rect();
        if let Some(r) = w.clip_rect_stack.pop() {
            w.clip_rect = r;
        }
        w.cursor = b.cursor;
        w.cursor_start = b.cursor_start;
        w.cursor_prev_line = b.cursor_prev_line;
        w.cursor_max_x = b.max_x;
        w.cursor_max_y = b.max_y;
        w.curr_line_height = b.line_h;
        w.prev_line_height = b.prev_line_h;
        self.menu_bar_window = None;
    }

    /// A menu bar across the top of the display.
    pub fn begin_main_menu_bar(&mut self) -> bool {
        let h = self.style.font_size + self.style.frame_padding.y * 2.0;
        self.set_next_window_pos(Vec2::ZERO, Cond::Always);
        self.set_next_window_size(Vec2::new(self.display_size.x, h));
        let open = self.begin_window_ex(
            "##MainMenuBar",
            None,
            WindowFlags::NO_TITLE_BAR
                | WindowFlags::NO_RESIZE
                | WindowFlags::NO_MOVE
                | WindowFlags::NO_SCROLLBAR
                | WindowFlags::NO_SAVED_SETTINGS
                | WindowFlags::MENU_BAR
                | WindowFlags::NO_COLLAPSE
                | WindowFlags::NO_DOCKING,
            WindowKind::MainMenuBar,
        );
        self.main_menu_bar_height = h;
        if !open || !self.begin_menu_bar() {
            self.end();
            return false;
        }
        true
    }

    pub fn end_main_menu_bar(&mut self) {
        self.end_menu_bar();
        self.end();
    }

    fn menu_item_geom(&mut self, wi: WinIdx, label_w: f32, extra_w: f32) -> MenuItemGeom {
        let (isx, fs, fp, wp, isy) =
            (self.style.item_spacing.x, self.style.font_size, self.style.frame_padding, self.style.window_padding, self.style.item_spacing.y);
        if self.in_menu_bar() {
            let bw = label_w + isx * 2.0;
            let bar = self.menu_bar_rect;
            let w = self.win_mut(wi);
            let bb = Rect::new(w.cursor, Vec2::new(w.cursor.x + bw, bar.max.y));
            let text_pos = Vec2::new(w.cursor.x + isx, w.cursor.y + (bar.height() - fs) * 0.5);
            w.cursor.x += bw;
            w.cursor_max_x = maxf(w.cursor_max_x, w.cursor.x);
            return MenuItemGeom { bb, highlight: bb, text_pos };
        }
        let h = fs + fp.y;
        let min_w = label_w + extra_w;
        let pos = self.win(wi).cursor;
        self.item_size(Vec2::new(min_w, h), -1.0);
        let right = maxf(self.line_max_x(wi), pos.x + min_w);
        let bb = Rect::new(pos, Vec2::new(right, pos.y + h));
        let half = (isy * 0.5).floor();
        let highlight = Rect::from_coords(pos.x - wp.x * 0.5, pos.y - half, right + wp.x * 0.5, pos.y + h + half);
        MenuItemGeom { bb, highlight, text_pos: Vec2::new(pos.x, pos.y + fp.y * 0.5) }
    }

    /// A menu entry (in a menu bar or a menu); true while its menu is open
    /// (fill it, then call [`Context::end_menu`]).
    ///
    /// Uses `enabled = true`; [`begin_menu_with`](Self::begin_menu_with) takes every argument.
    pub fn begin_menu(&mut self, label: &str) -> bool { self.begin_menu_with(label, true) }
    /// [`begin_menu`](Self::begin_menu) with every argument.
    ///
    /// A menu entry (in a menu bar or a menu); true while its menu is open
    /// (fill it, then call [`Context::end_menu`]).
    pub fn begin_menu_with(&mut self, label: &str, enabled: bool) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let popup = hash_str("##Menu", id);
        let vis = visible_label(label);
        let label_w = self.calc_text_size_with(vis, false, 0.0).x;
        let bar = self.in_menu_bar();
        let extra = self.style.font_size * 1.5 + self.style.item_spacing.x;
        let g = self.menu_item_geom(wi, label_w, extra);

        if !enabled {
            self.begin_disabled();
        }
        self.item_add(id, g.highlight);
        let (pressed, hovered, _held) = self.button_behavior(g.highlight, id, ButtonFlags::PRESSED_ON_CLICK);
        if !enabled {
            self.end_disabled();
        }

        let level = self.begin_popup_stack.len();
        let open = level < self.open_popup_stack.len() && self.open_popup_stack[level].id == popup;
        let sibling_open = level < self.open_popup_stack.len() && !open;
        if enabled {
            if bar {
                if pressed {
                    if open {
                        self.close_popups_over(level);
                    } else {
                        self.set_next_popup_pos(Vec2::new(g.bb.min.x, g.bb.max.y));
                        self.open_popup_ex(popup, false);
                    }
                } else if hovered && sibling_open && self.open_popup_stack[level].parent_window == Some(wi) {
                    self.set_next_popup_pos(Vec2::new(g.bb.min.x, g.bb.max.y));
                    self.open_popup_ex(popup, false); // switch between menus by hovering
                }
            } else if (hovered || pressed) && !open {
                let wpy = self.style.window_padding.y;
                self.set_next_popup_pos(Vec2::new(g.highlight.max.x, g.highlight.min.y - wpy));
                self.open_popup_ex(popup, false);
            }
        }
        let open = level < self.open_popup_stack.len() && self.open_popup_stack[level].id == popup;

        // Render.
        let t = DrawTarget::Window(wi);
        if open || hovered {
            let hc = self.style_color(if open { StyleColor::HeaderActive } else { StyleColor::HeaderHovered }, 1.0);
            let r = if bar { self.style.frame_rounding } else { self.style.frame_rounding * 0.5 };
            self.dl(t).add_rect_filled_with(g.highlight.min, g.highlight.max, hc, r, DrawFlags::NONE);
        }
        let tc = self.style_color(if enabled { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
        self.dl_text(t, g.text_pos, tc, vis.as_bytes(), 0.0);
        if !bar {
            let (fs, fpy) = (self.style.font_size, self.style.frame_padding.y);
            self.render_arrow(t, Vec2::new(g.bb.max.x - fs * 0.9, g.bb.min.y + fpy * 0.5), tc, Dir::Right, 0.7);
        }
        if !open {
            return false;
        }
        self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::Menu, None, None)
    }

    /// Ends a menu whose [`Context::begin_menu`] returned true.
    pub fn end_menu(&mut self) { self.end_popup(); }

    fn menu_item_impl(&mut self, label: &str, shortcut: &str, p_selected: Option<&mut bool>, enabled: bool) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let label_w = self.calc_text_size_with(vis, false, 0.0).x;
        let sc_w = if shortcut.is_empty() { 0.0 } else { self.calc_text_size_with(shortcut, false, 0.0).x };
        let bar = self.in_menu_bar();
        let fs = self.style.font_size;
        let isx = self.style.item_spacing.x;
        let check_w = if bar { 0.0 } else { fs };
        let g = self.menu_item_geom(wi, label_w, check_w + if sc_w > 0.0 { sc_w + isx * 3.0 } else { isx });

        if !enabled {
            self.begin_disabled();
        }
        self.item_add(id, g.highlight);
        let (pressed, hovered, held) = self.button_behavior(g.highlight, id, ButtonFlags::NONE);
        if !enabled {
            self.end_disabled();
        }

        // Hovering a plain item closes sibling sub-menus opened from this menu.
        let level = self.begin_popup_stack.len();
        if hovered && !bar && level < self.open_popup_stack.len() && self.open_popup_stack[level].parent_window == Some(wi) {
            self.close_popups_over(level);
        }

        let t = DrawTarget::Window(wi);
        if hovered || held {
            let c = self.style_color(if held { StyleColor::HeaderActive } else { StyleColor::HeaderHovered }, 1.0);
            let r = self.style.frame_rounding * 0.5;
            self.dl(t).add_rect_filled_with(g.highlight.min, g.highlight.max, c, r, DrawFlags::NONE);
        }
        let tc = self.style_color(if enabled { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
        let checked = p_selected.as_deref().copied().unwrap_or(false);
        if checked && !bar {
            let cm = self.style_color(StyleColor::CheckMark, 1.0);
            self.render_check_mark(t, Vec2::new(g.text_pos.x, g.text_pos.y + fs * 0.15), cm, fs * 0.7);
        }
        self.dl_text(t, Vec2::new(g.text_pos.x + check_w, g.text_pos.y), tc, vis.as_bytes(), 0.0);
        if sc_w > 0.0 {
            let dc = self.style_color(StyleColor::TextDisabled, 1.0);
            self.dl_text(t, Vec2::new(g.bb.max.x - sc_w, g.text_pos.y), dc, shortcut.as_bytes(), 0.0);
        }

        if pressed && enabled {
            if let Some(p) = p_selected {
                *p = !*p;
            }
            self.mark_item_edited(id);
            if self.item_flags & ITEM_FLAG_AUTO_CLOSE_POPUPS != 0 {
                self.close_popups_over(0);
            }
            return true;
        }
        false
    }

    /// A menu item (with a check mark when `selected`); true when activated.
    ///
    /// Uses `shortcut = ""`, `selected = false`, `enabled = true`; [`menu_item_with`](Self::menu_item_with) takes every argument.
    pub fn menu_item(&mut self, label: &str) -> bool { self.menu_item_with(label, "", false, true) }
    /// [`menu_item`](Self::menu_item) with every argument.
    ///
    /// A menu item (with a check mark when `selected`); true when activated.
    pub fn menu_item_with(&mut self, label: &str, shortcut: &str, selected: bool, enabled: bool) -> bool {
        let mut s = selected;
        self.menu_item_impl(label, shortcut, if selected { Some(&mut s) } else { None }, enabled)
    }

    /// A menu item that toggles `*p_selected` (shown as a check mark).
    pub fn menu_item_toggle(&mut self, label: &str, shortcut: &str, p_selected: &mut bool, enabled: bool) -> bool {
        self.menu_item_impl(label, shortcut, Some(p_selected), enabled)
    }
}
