//! Toolbar and status bar (port of `src/widgets/vg_toolbar.vg`).

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;

impl Context {
    /// Horizontal toolbar strip across the space left (height <= 0 = frame
    /// height + padding). Pair with [`end_toolbar`](Self::end_toolbar).
    ///
    /// Uses `height = 0.0`; [`begin_toolbar_with`](Self::begin_toolbar_with) takes every argument.
    pub fn begin_toolbar(&mut self, label: &str) -> bool { self.begin_toolbar_with(label, 0.0) }
    /// [`begin_toolbar`](Self::begin_toolbar) with every argument.
    ///
    /// Horizontal toolbar strip across the space left (height <= 0 = frame
    /// height + padding). Pair with [`end_toolbar`](Self::end_toolbar).
    pub fn begin_toolbar_with(&mut self, label: &str, height: f32) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str(label, self.id_seed());
        let (fh, fp) = (self.style.frame_height, self.style.frame_padding);
        let h = if height > 0.0 { height } else { fh + fp.y * 2.0 };
        let pos = self.win(w).cursor;
        let width = self.get_content_region_avail().x;
        let bb = Rect::new(pos, Vec2::new(pos.x + width, pos.y + h));
        let t = DrawTarget::Window(w);
        let (bg, border) = (self.style.colors[StyleColor::MenuBarBg], self.style.colors[StyleColor::Border]);
        self.dl(t).add_rect_filled(bb.min, bb.max, bg);
        self.dl(t).add_line(Vec2::new(bb.min.x, bb.max.y), bb.max, border);
        // Move the cursor inside the toolbar region and clip its contents.
        self.win_mut(w).cursor = Vec2::new(pos.x + fp.x, pos.y + (h - fh) * 0.5);
        self.dl(t).push_clip_rect(bb);
        self.item_add(id, bb);
        true
    }

    pub fn end_toolbar(&mut self) {
        let Some(w) = self.current_window else { return };
        self.dl(DrawTarget::Window(w)).pop_clip_rect();
        // Advance past the toolbar (restored from the item rect).
        let last = self.item_state.last_item_rect;
        let sp = self.style.item_spacing.y;
        self.win_mut(w).cursor = Vec2::new(last.min.x, last.max.y + sp);
    }

    /// Compact toolbar button; `selected` keeps it highlighted.
    ///
    /// Uses `selected = false`; [`toolbar_button_with`](Self::toolbar_button_with) takes every argument.
    pub fn toolbar_button(&mut self, label: &str) -> bool { self.toolbar_button_with(label, false) }
    /// [`toolbar_button`](Self::toolbar_button) with every argument.
    ///
    /// Compact toolbar button; `selected` keeps it highlighted.
    pub fn toolbar_button_with(&mut self, label: &str, selected: bool) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str(label, self.id_seed());
        let text_w = self.calc_text_width(label);
        let (h, fp, rounding) = (self.style.frame_height, self.style.frame_padding, self.style.frame_rounding);
        let width = text_w + fp.x * 2.0;
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, Vec2::new(pos.x + width, pos.y + h));
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        let t = DrawTarget::Window(w);
        let mut bg = Color::rgba(0, 0, 0, 0); // transparent by default
        if selected || held {
            bg = self.style.colors[StyleColor::ButtonActive];
        } else if hovered {
            bg = self.style.colors[StyleColor::ButtonHovered];
        }
        if bg.0 & 0xFF00_0000 != 0 {
            self.dl(t).add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
        }
        let mut text_col = if selected { self.style.colors[StyleColor::Text] } else { self.style.colors[StyleColor::TextDisabled] };
        if hovered || held { text_col = self.style.colors[StyleColor::Text]; }
        let fs = self.style.font_size;
        self.dl_text(t, Vec2::new(pos.x + fp.x, pos.y + (h - fs) * 0.5), text_col, label.as_bytes(), 0.0);
        // Advance horizontally (a toolbar is horizontal).
        let iis = self.style.item_inner_spacing.x;
        self.win_mut(w).cursor.x = bb.max.x + iis;
        self.item_add(id, bb);
        self.item_state.last_item_rect = bb;
        pressed
    }

    /// Vertical separator line inside a toolbar or status bar.
    pub fn toolbar_separator(&mut self) {
        let Some(w) = self.current_window else { return };
        let h = self.style.frame_height;
        let pos = self.win(w).cursor;
        let x = pos.x + 4.0;
        let col = self.style.colors[StyleColor::Separator];
        self.dl(DrawTarget::Window(w)).add_line(Vec2::new(x, pos.y + 2.0), Vec2::new(x, pos.y + h - 2.0), col);
        self.win_mut(w).cursor.x = x + 8.0;
    }

    /// Status bar along the bottom edge of the current window (height <= 0 =
    /// font size + padding). Pair with [`end_status_bar`](Self::end_status_bar).
    ///
    /// Uses `height = 0.0`; [`begin_status_bar_with`](Self::begin_status_bar_with) takes every argument.
    pub fn begin_status_bar(&mut self) -> bool { self.begin_status_bar_with(0.0) }
    /// [`begin_status_bar`](Self::begin_status_bar) with every argument.
    ///
    /// Status bar along the bottom edge of the current window (height <= 0 =
    /// font size + padding). Pair with [`end_status_bar`](Self::end_status_bar).
    pub fn begin_status_bar_with(&mut self, height: f32) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str("##statusbar", self.id_seed());
        let (fs, fp) = (self.style.font_size, self.style.frame_padding);
        let h = if height > 0.0 { height } else { fs + fp.y * 2.0 };
        let display = self.win(w).size;
        let wpos = self.win(w).pos;
        let pos = Vec2::new(wpos.x, wpos.y + display.y - h);
        let bb = Rect::new(pos, Vec2::new(pos.x + display.x, pos.y + h));
        let t = DrawTarget::Window(w);
        let (bg, border) = (self.style.colors[StyleColor::MenuBarBg], self.style.colors[StyleColor::Border]);
        self.dl(t).add_rect_filled(bb.min, bb.max, bg);
        self.dl(t).add_line(bb.min, Vec2::new(bb.max.x, bb.min.y), border);
        self.win_mut(w).cursor = Vec2::new(pos.x + fp.x, pos.y + (h - fs) * 0.5);
        self.dl(t).push_clip_rect(bb);
        self.item_add(id, bb);
        true
    }

    pub fn end_status_bar(&mut self) {
        let Some(w) = self.current_window else { return };
        self.dl(DrawTarget::Window(w)).pop_clip_rect();
    }

    /// Text item of a status bar.
    pub fn status_bar_text(&mut self, text: &str) {
        let Some(w) = self.current_window else { return };
        let text_w = self.calc_text_width(text);
        let (cur, col, sp) = (self.win(w).cursor, self.style.colors[StyleColor::Text], self.style.item_spacing.x);
        self.dl_text(DrawTarget::Window(w), cur, col, text.as_bytes(), 0.0);
        self.win_mut(w).cursor.x += text_w + sp;
    }

    /// Separator of a status bar (same visual as the toolbar's).
    pub fn status_bar_separator(&mut self) { self.toolbar_separator(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cond;

    #[test]
    fn toolbar_and_status_bar_layout() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 300.0));
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(300.0, 200.0));
        ctx.begin("tb");
        let top = ctx.get_cursor_screen_pos();
        assert!(ctx.begin_toolbar("main"));
        assert!(!ctx.toolbar_button("Open"));
        let after_open = ctx.get_cursor_screen_pos().x;
        ctx.toolbar_separator();
        assert_eq!(ctx.get_cursor_screen_pos().x, after_open + 12.0);
        assert!(!ctx.toolbar_button_with("Save", true));
        let last_button = ctx.get_item_rect_max();
        ctx.end_toolbar();
        // As in C++, end_toolbar() continues below the last item drawn in the
        // toolbar (the last button), not below the strip.
        let h = ctx.style().frame_height + ctx.style().frame_padding.y * 2.0;
        assert_eq!(last_button.y, top.y + (h - ctx.style().frame_height) * 0.5 + ctx.style().frame_height);
        assert_eq!(ctx.get_cursor_screen_pos().y, last_button.y + ctx.style().item_spacing.y);
        assert!(ctx.begin_status_bar());
        ctx.status_bar_text("Ready");
        ctx.status_bar_separator();
        ctx.end_status_bar();
        ctx.end();
        ctx.render();
        assert!(ctx.draw_data().total_vtx_count > 0);
    }
}
