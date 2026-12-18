//! Panels, view tabs and the thumbnail gallery (port of
//! `src/widgets/vg_panels.vg` and `include/vangui/widgets/vg_panels.h`).
//!
//! C++ → Rust: `const char* const* names, i32 count` → `&[&str]`;
//! `const VgGalleryItem* items, i32 count` → `&[GalleryItem]`; the optional
//! `i32* current / selected` stay `Option<&mut i32>`.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, ChildFlags, WindowFlags};
use crate::core::math::maxf;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::effects::COLOR_AUTO;

/// One tile of [`Context::gallery`] (`VgGalleryItem`).
#[derive(Clone, Debug, PartialEq)]
pub struct GalleryItem {
    pub label: String,
    /// [`COLOR_AUTO`] = the header colour.
    pub color: Color,
    pub tooltip: String,
}

impl Default for GalleryItem {
    fn default() -> Self { GalleryItem { label: String::new(), color: COLOR_AUTO, tooltip: String::new() } }
}

impl GalleryItem {
    pub fn new(label: &str) -> GalleryItem { GalleryItem { label: label.to_owned(), ..Default::default() } }
}

impl Context {
    /// Framed, scrollable panel with a title row. `open` = Some(false) hides
    /// it. Pair with [`panel_end`](Self::panel_end) when it returns true.
    ///
    /// Uses `open = None`; [`panel_begin_with`](Self::panel_begin_with) takes every argument.
    pub fn panel_begin(&mut self, id: &str, title: &str, size: Vec2) -> bool { self.panel_begin_with(id, title, size, None) }
    /// [`panel_begin`](Self::panel_begin) with every argument.
    ///
    /// Framed, scrollable panel with a title row. `open` = Some(false) hides
    /// it. Pair with [`panel_end`](Self::panel_end) when it returns true.
    pub fn panel_begin_with(&mut self, id: &str, title: &str, size: Vec2, open: Option<&mut bool>) -> bool {
        if let Some(o) = open {
            if !*o { return false; }
        }
        let child_id = format!("{id}###panel");
        self.push_id(id);
        if !self.begin_child_with(&child_id, size, ChildFlags::BORDERS, WindowFlags::NONE) {
            self.pop_id();
            return false;
        }
        self.text_unformatted(title);
        self.separator();
        true
    }

    pub fn panel_end(&mut self) {
        self.end_child();
        self.pop_id();
    }

    /// Tab strip of buttons; returns the newly chosen index or -1 (and writes it to `current`).
    pub fn view_tabs(&mut self, id: &str, names: &[&str], current: Option<&mut i32>) -> i32 {
        if names.is_empty() { return -1; }
        let cur = current.as_deref().copied();
        self.push_id(id);
        let mut chosen = -1;
        for (i, name) in names.iter().enumerate() {
            let i = i as i32;
            if i != 0 { self.same_line(); }
            self.push_id_int(i);
            let active = cur == Some(i);
            if active {
                let c = self.style_color(StyleColor::TabActive, 1.0);
                self.push_style_color(StyleColor::Button, c);
            }
            if self.button(name) { chosen = i; }
            if active { self.pop_style_color(); }
            self.pop_id();
        }
        self.pop_id();
        if chosen >= 0 {
            if let Some(c) = current { *c = chosen; }
        }
        chosen
    }

    /// Thumbnail grid (tile minimum 24 x 24; width 0 = the item width).
    /// Returns true when the selection changed.
    ///
    /// Uses `tile = Vec2::new(96.0, 72.0)`, `width = 0.0`; [`gallery_with`](Self::gallery_with) takes every argument.
    pub fn gallery(&mut self, id: &str, items: &[GalleryItem], selected: Option<&mut i32>) -> bool { self.gallery_with(id, items, selected, Vec2::new(96.0, 72.0), 0.0) }
    /// [`gallery`](Self::gallery) with every argument.
    ///
    /// Thumbnail grid (tile minimum 24 x 24; width 0 = the item width).
    /// Returns true when the selection changed.
    pub fn gallery_with(&mut self, id: &str, items: &[GalleryItem], mut selected: Option<&mut i32>, tile: Vec2, width: f32) -> bool {
        if items.is_empty() { return false; }
        let Some(w) = self.current_window_for_items() else { return false };
        let tile = Vec2::new(maxf(tile.x, 24.0), maxf(tile.y, 24.0));
        let avail = if width > 0.0 { width } else { self.calc_item_width() };
        let spacing = maxf(self.style.item_spacing.x, 1.0);
        let per_row = 1.max(((avail + spacing) / (tile.x + spacing)).floor() as i32);
        let previous = selected.as_deref().copied().unwrap_or(-1);
        let mut dirty = false;
        let t = DrawTarget::Window(w);

        self.push_id(id);
        for (i, item) in items.iter().enumerate() {
            let i = i as i32;
            if i % per_row != 0 { self.same_line(); }
            let pos = self.get_cursor_screen_pos();
            let item_id = format!("##tile{i}");
            if self.invisible_button(&item_id, tile, ButtonFlags::NONE) {
                if let Some(s) = selected.as_deref_mut() { *s = i; }
                dirty = true;
            }
            let rect = Rect::new(pos, pos + tile);
            let swatch = if item.color.0 == COLOR_AUTO.0 { self.style_color(StyleColor::Header, 1.0) } else { item.color };
            let is_sel = selected.as_deref().copied() == Some(i);
            let (veil, text, border) = (
                self.style_color(StyleColor::WindowBg, 0.72),
                self.style_color(StyleColor::Text, 1.0),
                self.style_color(if is_sel { StyleColor::SliderGrabActive } else { StyleColor::Border }, 1.0),
            );
            self.dl(t).add_rect_filled_with(rect.min, rect.max, swatch, 4.0, DrawFlags::NONE);
            self.dl(t).add_rect_filled_with(Vec2::new(rect.min.x, rect.max.y - 20.0), rect.max, veil, 4.0, DrawFlags::NONE);
            self.dl_text(t, Vec2::new(rect.min.x + 6.0, rect.max.y - 18.0), text, item.label.as_bytes(), 0.0);
            self.dl(t).add_rect_with(rect.min, rect.max, border, 4.0, if is_sel { 2.0 } else { 1.0 }, DrawFlags::NONE);
            if self.is_item_hovered() && !item.tooltip.is_empty() && self.begin_tooltip() {
                self.text_unformatted(&item.tooltip);
                self.end_tooltip();
            }
        }
        self.pop_id();
        dirty && selected.is_none_or(|s| previous != *s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, MouseButton};

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(0.0, 0.0), crate::Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 300.0));
        ctx.begin("panels");
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn panel_tabs_and_gallery() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut hidden = false;
        let mut tab = 1;
        let mut sel = -1;
        let items = vec![GalleryItem::new("A"), GalleryItem { color: Color::rgb(200, 0, 0), tooltip: "red".into(), ..GalleryItem::new("B") }];
        let mut tile_pos = Vec2::ZERO;
        frame(&mut ctx, |c| {
            assert!(!c.panel_begin_with("p0", "Hidden", Vec2::new(100.0, 50.0), Some(&mut hidden)));
            assert!(c.panel_begin("p1", "Shown", Vec2::new(200.0, 60.0)));
            c.panel_end();
            assert_eq!(c.view_tabs("tabs", &["One", "Two"], Some(&mut tab)), -1);
            tile_pos = c.get_cursor_screen_pos();
            assert!(!c.gallery_with("g", &items, Some(&mut sel), Vec2::new(40.0, 30.0), 0.0));
        });
        // Click the second tile (same row: 40 + spacing).
        let p = tile_pos + Vec2::new(40.0 + ctx.style().item_spacing.x + 5.0, 5.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, |c| {
            c.panel_begin("p1", "Shown", Vec2::new(200.0, 60.0));
            c.panel_end();
            c.view_tabs("tabs", &["One", "Two"], Some(&mut tab));
            c.gallery_with("g", &items, Some(&mut sel), Vec2::new(40.0, 30.0), 0.0);
        });
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, |c| {
            c.panel_begin("p1", "Shown", Vec2::new(200.0, 60.0));
            c.panel_end();
            c.view_tabs("tabs", &["One", "Two"], Some(&mut tab));
            c.gallery_with("g", &items, Some(&mut sel), Vec2::new(40.0, 30.0), 0.0);
        });
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        let mut changed = false;
        frame(&mut ctx, |c| {
            c.panel_begin("p1", "Shown", Vec2::new(200.0, 60.0));
            c.panel_end();
            c.view_tabs("tabs", &["One", "Two"], Some(&mut tab));
            changed = c.gallery_with("g", &items, Some(&mut sel), Vec2::new(40.0, 30.0), 0.0);
        });
        assert!(changed);
        assert_eq!(sel, 1);
        assert_eq!(tab, 1);
    }
}
