//! Extra widgets: breadcrumbs, pagination, avatar, card, accordion, badge —
//! the higher-level building blocks (port of `src/widgets/vg_extras.vg`).

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::{hash_int, hash_str};
use crate::core::math::maxf;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, TextureId, Vec2};
use crate::core::window_state::WinIdx;
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

/// An open begin_card() (`VgContext::CardFrame`; its `id` is only used by
/// `begin_card()` itself, so it is not kept).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CardFrame {
    pub start: Vec2,
    pub width: f32,
    pub window: Option<WinIdx>,
    /// The background goes into channel 0 under the contents (channel 1).
    pub split: bool,
}

impl Context {
    fn exw_text(&mut self, w: WinIdx, pos: Vec2, col: Color, text: &str) { self.dl_text(DrawTarget::Window(w), pos, col, text.as_bytes(), 0.0); }
    fn ex_text_w(&self, text: &str) -> f32 { self.calc_text_width(text) }

    /// Breadcrumb segment; returns true when clicked (never for the last one).
    ///
    /// Uses `is_last = false`; [`breadcrumb_item_with`](Self::breadcrumb_item_with) takes every argument.
    pub fn breadcrumb_item(&mut self, label: &str) -> bool { self.breadcrumb_item_with(label, false) }
    /// [`breadcrumb_item`](Self::breadcrumb_item) with every argument.
    ///
    /// Breadcrumb segment; returns true when clicked (never for the last one).
    pub fn breadcrumb_item_with(&mut self, label: &str, is_last: bool) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str(label, self.id_seed());
        let text_w = self.ex_text_w(label);
        let sep_w = if is_last { 0.0 } else { self.ex_text_w(" > ") + 4.0 };
        let h = self.style.font_size;
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, Vec2::new(pos.x + text_w, pos.y + h));
        let mut pressed = false;
        if !is_last {
            let (p, hovered, _held) = self.button_behavior(bb, id, ButtonFlags::NONE);
            pressed = p;
            let col = if hovered { self.style.colors[StyleColor::ButtonHovered] } else { Color::from_float(0.40, 0.65, 0.95, 1.0) };
            self.exw_text(w, pos, col, label);
        } else {
            // Current page: no click.
            let col = self.style.colors[StyleColor::Text];
            self.exw_text(w, pos, col, label);
        }
        self.win_mut(w).cursor.x = pos.x + text_w;
        if !is_last {
            let (cur, col) = (self.win(w).cursor, self.style.colors[StyleColor::TextDisabled]);
            self.exw_text(w, cur, col, " > ");
            self.win_mut(w).cursor.x += sep_w;
        }
        let cx = self.win(w).cursor.x;
        self.item_add(id, Rect::new(pos, Vec2::new(cx, pos.y + h)));
        pressed
    }

    /// Previous / page numbers / next; returns true when the page changed.
    ///
    /// Uses `visible_range = 5`; [`pagination_with`](Self::pagination_with) takes every argument.
    pub fn pagination(&mut self, current_page: &mut i32, total_pages: i32) -> bool { self.pagination_with(current_page, total_pages, 5) }
    /// [`pagination`](Self::pagination) with every argument.
    ///
    /// Previous / page numbers / next; returns true when the page changed.
    pub fn pagination_with(&mut self, current_page: &mut i32, total_pages: i32, visible_range: i32) -> bool {
        let Some(w) = self.current_window else { return false };
        if total_pages <= 1 { return false; }
        let mut changed = false;
        let btn_size = self.style.frame_height;
        let start_pos = self.win(w).cursor;
        let t = DrawTarget::Window(w);

        // Prev button
        {
            let id = hash_str("##pg_prev", self.id_seed());
            let pos = self.win(w).cursor;
            let bb = Rect::new(pos, Vec2::new(pos.x + btn_size, pos.y + btn_size));
            let (pressed, hovered, _) = self.button_behavior(bb, id, ButtonFlags::NONE);
            let bg = if hovered { self.style.colors[StyleColor::ButtonHovered] } else { self.style.colors[StyleColor::FrameBg] };
            let rounding = self.style.frame_rounding;
            self.dl(t).add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
            // Left arrow
            let cx = (bb.min.x + bb.max.x) * 0.5;
            let cy = (bb.min.y + bb.max.y) * 0.5;
            let ar = btn_size * 0.2;
            let col = if *current_page > 0 { self.style.colors[StyleColor::Text] } else { self.style.colors[StyleColor::TextDisabled] };
            self.dl(t).add_triangle_filled(Vec2::new(cx - ar, cy), Vec2::new(cx + ar * 0.5, cy - ar), Vec2::new(cx + ar * 0.5, cy + ar), col);
            if pressed && *current_page > 0 {
                *current_page -= 1;
                changed = true;
            }
            self.win_mut(w).cursor.x = bb.max.x + 4.0;
            self.item_add(id, bb);
        }

        // Page numbers
        let start = 0.max(*current_page - visible_range);
        let end = (total_pages - 1).min(*current_page + visible_range);

        if start > 0 {
            // "1 ..."
            let buf = "1";
            let tw = self.ex_text_w(buf);
            let pos = self.win(w).cursor;
            let dis = self.style.colors[StyleColor::TextDisabled];
            self.exw_text(w, pos, dis, buf);
            self.win_mut(w).cursor.x += tw + 4.0;
            let cur = self.win(w).cursor;
            self.exw_text(w, cur, dis, "...");
            let dw = self.ex_text_w("...");
            self.win_mut(w).cursor.x += dw + 4.0;
        }

        for i in start..=end {
            let buf = sprintf("%d", &[Arg::I((i + 1) as i64)]);
            let id = hash_str(&buf, hash_int(i, self.id_seed()));
            let tw = self.ex_text_w(&buf);
            let wd = maxf(btn_size, tw + 8.0);
            let pos = self.win(w).cursor;
            let bb = Rect::new(pos, Vec2::new(pos.x + wd, pos.y + btn_size));
            let (pressed, hovered, _) = self.button_behavior(bb, id, ButtonFlags::NONE);
            let is_current = i == *current_page;
            let bg = if is_current {
                self.style.colors[StyleColor::ButtonActive]
            } else if hovered {
                self.style.colors[StyleColor::ButtonHovered]
            } else {
                Color::rgba(0, 0, 0, 0)
            };
            if bg.0 & 0xFF00_0000 != 0 {
                let rounding = self.style.frame_rounding;
                self.dl(t).add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
            }
            let tx = pos.x + (wd - tw) * 0.5;
            let ty = pos.y + (btn_size - self.style.font_size) * 0.5;
            let col = if is_current { self.style.colors[StyleColor::Text] } else { self.style.colors[StyleColor::TextDisabled] };
            self.exw_text(w, Vec2::new(tx, ty), col, &buf);
            if pressed && !is_current {
                *current_page = i;
                changed = true;
            }
            self.win_mut(w).cursor.x = bb.max.x + 2.0;
            self.item_add(id, bb);
        }

        if end < total_pages - 1 {
            let buf = sprintf("...%d", &[Arg::I(total_pages as i64)]);
            let tw = self.ex_text_w(&buf);
            let (cur, dis) = (self.win(w).cursor, self.style.colors[StyleColor::TextDisabled]);
            self.exw_text(w, cur, dis, &buf);
            self.win_mut(w).cursor.x += tw + 4.0;
        }

        // Next button
        {
            let id = hash_str("##pg_next", self.id_seed());
            let pos = self.win(w).cursor;
            let bb = Rect::new(pos, Vec2::new(pos.x + btn_size, pos.y + btn_size));
            let (pressed, hovered, _) = self.button_behavior(bb, id, ButtonFlags::NONE);
            let bg = if hovered { self.style.colors[StyleColor::ButtonHovered] } else { self.style.colors[StyleColor::FrameBg] };
            let rounding = self.style.frame_rounding;
            self.dl(t).add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
            let cx = (bb.min.x + bb.max.x) * 0.5;
            let cy = (bb.min.y + bb.max.y) * 0.5;
            let ar = btn_size * 0.2;
            let col = if *current_page < total_pages - 1 { self.style.colors[StyleColor::Text] } else { self.style.colors[StyleColor::TextDisabled] };
            self.dl(t).add_triangle_filled(Vec2::new(cx + ar, cy), Vec2::new(cx - ar * 0.5, cy - ar), Vec2::new(cx - ar * 0.5, cy + ar), col);
            if pressed && *current_page < total_pages - 1 {
                *current_page += 1;
                changed = true;
            }
            self.win_mut(w).cursor.x = bb.max.x;
            self.item_add(id, bb);
        }

        // Move cursor to next line
        let spacing = self.style.item_spacing.y;
        self.win_mut(w).cursor = Vec2::new(start_pos.x, start_pos.y + btn_size + spacing);
        changed
    }

    /// Round avatar with initials (radius <= 0 = half the frame height; auto colour = blue).
    /// Empty `initials` draw no text (C++ null).
    ///
    /// Uses `radius = 16.0`, `bg_color = Color(0)`; [`avatar_with`](Self::avatar_with) takes every argument.
    pub fn avatar(&mut self, initials: &str) { self.avatar_with(initials, 16.0, Color(0)) }
    /// [`avatar`](Self::avatar) with every argument.
    ///
    /// Round avatar with initials (radius <= 0 = half the frame height; auto colour = blue).
    /// Empty `initials` draw no text (C++ null).
    pub fn avatar_with(&mut self, initials: &str, radius: f32, bg_color: Color) {
        let Some(w) = self.current_window else { return };
        let r = if radius > 0.0 { radius } else { self.style.frame_height * 0.5 };
        let pos = self.win(w).cursor;
        let center = Vec2::new(pos.x + r, pos.y + r);
        // Circle background
        let bg = if bg_color.0 != 0 { bg_color } else { Color::from_float(0.35, 0.55, 0.85, 1.0) };
        self.dl(DrawTarget::Window(w)).add_circle_filled(center, r, bg);
        // Initials
        if !initials.is_empty() {
            let tw = self.ex_text_w(initials);
            let fs = self.style.font_size;
            self.exw_text(w, Vec2::new(center.x - tw * 0.5, center.y - fs * 0.5), Color::rgba(255, 255, 255, 255), initials);
        }
        let size = Vec2::new(r * 2.0, r * 2.0);
        let bb = Rect::new(pos, Vec2::new(pos.x + size.x, pos.y + size.y));
        let id = hash_str(if initials.is_empty() { "##av" } else { initials }, self.id_seed());
        self.item_add(id, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
    }

    /// Image avatar with a circle border (a circular clip would need a stencil).
    ///
    /// Uses `radius = 16.0`; [`avatar_image_with`](Self::avatar_image_with) takes every argument.
    pub fn avatar_image(&mut self, tex: TextureId) { self.avatar_image_with(tex, 16.0) }
    /// [`avatar_image`](Self::avatar_image) with every argument.
    ///
    /// Image avatar with a circle border (a circular clip would need a stencil).
    pub fn avatar_image_with(&mut self, tex: TextureId, radius: f32) {
        let Some(w) = self.current_window else { return };
        let r = if radius > 0.0 { radius } else { self.style.frame_height * 0.5 };
        let pos = self.win(w).cursor;
        let t = DrawTarget::Window(w);
        self.dl(t).add_image(tex, pos, Vec2::new(pos.x + r * 2.0, pos.y + r * 2.0));
        let center = Vec2::new(pos.x + r, pos.y + r);
        self.dl(t).add_circle_with(center, r, Color::rgba(80, 80, 80, 255), 0, 1.5);
        let size = Vec2::new(r * 2.0, r * 2.0);
        let bb = Rect::new(pos, Vec2::new(pos.x + size.x, pos.y + size.y));
        let id = hash_str("##avimg", self.id_seed());
        self.item_add(id, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
    }

    /// Card with a rounded background sized to its contents (width <= 0 = the
    /// item width). A label starting with "##" draws no title. Pair with end_card().
    ///
    /// Uses `width = 0.0`; [`begin_card_with`](Self::begin_card_with) takes every argument.
    pub fn begin_card(&mut self, label: &str) -> bool { self.begin_card_with(label, 0.0) }
    /// [`begin_card`](Self::begin_card) with every argument.
    ///
    /// Card with a rounded background sized to its contents (width <= 0 = the
    /// item width). A label starting with "##" draws no title. Pair with end_card().
    pub fn begin_card_with(&mut self, label: &str, width: f32) -> bool {
        let Some(w) = self.current_window else { return false };
        let label = if label.is_empty() { "##card" } else { label };
        let start = self.win(w).cursor;
        let card_w = if width > 0.0 { width } else { self.calc_item_width() };
        let id = hash_str(label, self.id_seed());
        let t = DrawTarget::Window(w);
        // The background is only known at end_card(): content goes to channel 1
        // and the background is drawn into channel 0 underneath it. A card nested
        // in an already split draw list draws a border only.
        let split = self.dl(t).channels_count() == 1;
        if split {
            self.dl(t).channels_split(2);
            self.dl(t).channels_set_current(1);
        }
        self.card_stack.push(CardFrame { start, width: card_w, window: Some(w), split });

        self.dl(t).push_clip_rect(Rect::new(start, Vec2::new(start.x + card_w, start.y + 100000.0)));
        let (fp, fs, sp) = (self.style.frame_padding, self.style.font_size, self.style.item_spacing.y);
        self.win_mut(w).cursor.x += fp.x;
        self.win_mut(w).cursor.y += fp.y;
        if !label.starts_with("##") {
            let (cur, col) = (self.win(w).cursor, self.style.colors[StyleColor::Text]);
            self.exw_text(w, cur, col, visible_label(label));
            self.win_mut(w).cursor.y += fs + sp;
        }
        self.item_add(id, Rect::new(start, Vec2::new(start.x + card_w, start.y)));
        true
    }

    pub fn end_card(&mut self) {
        if self.current_window.is_none() { return; }
        debug_assert!(!self.card_stack.is_empty(), "end_card() without begin_card()");
        let Some(card) = self.card_stack.pop() else { return };
        let Some(w) = card.window else { return };
        if Some(w) != self.current_window { return; } // mismatched window: nothing safe to do
        let t = DrawTarget::Window(w);
        self.dl(t).pop_clip_rect();
        let h = maxf(self.win(w).cursor.y - card.start.y + self.style.frame_padding.y, 1.0);
        let bb = Rect::new(card.start, Vec2::new(card.start.x + card.width, card.start.y + h));
        let bg = self.style.colors[StyleColor::ChildBg];
        let bord = self.style.colors[StyleColor::Border];
        if card.split {
            let dl = self.dl(t);
            dl.channels_set_current(0);
            dl.add_rect_filled_with(Vec2::new(bb.min.x + 1.0, bb.min.y + 1.0), Vec2::new(bb.max.x + 3.0, bb.max.y + 3.0), Color::rgba(0, 0, 0, 30), 8.0, DrawFlags::NONE);
            dl.add_rect_filled_with(bb.min, bb.max, bg, 8.0, DrawFlags::NONE);
            dl.channels_merge();
        }
        self.dl(t).add_rect_with(bb.min, bb.max, bord, 8.0, 1.0, DrawFlags::NONE);
        let sp = self.style.item_spacing.y;
        self.win_mut(w).cursor = Vec2::new(card.start.x, bb.max.y + sp);
        self.item_state.last_item_rect = bb;
    }

    /// Collapsible header; toggles `open` when clicked and returns it.
    pub fn accordion(&mut self, label: &str, open: &mut bool) -> bool {
        let Some(w) = self.current_window else { return false };
        let id = hash_str(label, self.id_seed());
        let wd = self.calc_item_width();
        let h = self.style.frame_height;
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, Vec2::new(pos.x + wd, pos.y + h));
        let (pressed, hovered, _) = self.button_behavior(bb, id, ButtonFlags::NONE);
        if pressed { *open = !*open; }
        let t = DrawTarget::Window(w);
        // Header background
        let bg = if hovered { self.style.colors[StyleColor::HeaderHovered] } else { self.style.colors[StyleColor::Header] };
        let rounding = self.style.frame_rounding;
        self.dl(t).add_rect_filled_with(bb.min, bb.max, bg, rounding, DrawFlags::NONE);
        // Arrow indicator
        let arrow_sz = self.style.font_size * 0.4;
        let ax = pos.x + self.style.frame_padding.x + arrow_sz;
        let ay = pos.y + h * 0.5;
        let text = self.style.colors[StyleColor::Text];
        if *open {
            self.dl(t).add_triangle_filled(
                Vec2::new(ax - arrow_sz, ay - arrow_sz * 0.3),
                Vec2::new(ax + arrow_sz, ay - arrow_sz * 0.3),
                Vec2::new(ax, ay + arrow_sz * 0.7),
                text,
            );
        } else {
            self.dl(t).add_triangle_filled(
                Vec2::new(ax - arrow_sz * 0.3, ay - arrow_sz),
                Vec2::new(ax + arrow_sz * 0.7, ay),
                Vec2::new(ax - arrow_sz * 0.3, ay + arrow_sz),
                text,
            );
        }
        // Label
        let tx = pos.x + self.style.frame_padding.x + arrow_sz * 2.0 + 8.0;
        let ty = pos.y + (h - self.style.font_size) * 0.5;
        self.exw_text(w, Vec2::new(tx, ty), text, label);
        self.item_add(id, bb);
        self.item_size(Vec2::new(wd, h), -1.0);
        self.item_state.last_item_rect = bb;
        *open
    }

    /// Pill with text (auto colour = red).
    ///
    /// Uses `bg_color = Color(0)`; [`badge_with`](Self::badge_with) takes every argument.
    pub fn badge(&mut self, text: &str) { self.badge_with(text, Color(0)) }
    /// [`badge`](Self::badge) with every argument.
    ///
    /// Pill with text (auto colour = red).
    pub fn badge_with(&mut self, text: &str, bg_color: Color) {
        let Some(w) = self.current_window else { return };
        let text_w = self.ex_text_w(text);
        let pad_x = 6.0;
        let pad_y = 2.0;
        let h = self.style.font_size + pad_y * 2.0;
        let wd = text_w + pad_x * 2.0;
        let r = h * 0.5;
        let pos = self.win(w).cursor;
        let bb = Rect::new(pos, Vec2::new(pos.x + wd, pos.y + h));
        let bg = if bg_color.0 != 0 { bg_color } else { Color::from_float(0.90, 0.25, 0.20, 1.0) };
        self.dl(DrawTarget::Window(w)).add_rect_filled_with(bb.min, bb.max, bg, r, DrawFlags::NONE);
        self.exw_text(w, Vec2::new(pos.x + pad_x, pos.y + pad_y), Color::rgba(255, 255, 255, 255), text);
        let id = hash_str(text, self.id_seed());
        self.item_add(id, bb);
        self.item_size(Vec2::new(wd, h), -1.0);
        self.item_state.last_item_rect = bb;
    }

    /// Notification count over the previous item's top-right corner ("99+" past 99).
    pub fn badge_overlay(&mut self, count: i32) {
        if count <= 0 { return; }
        let Some(w) = self.current_window else { return };
        let mut buf = sprintf("%d", &[Arg::I(if count > 99 { 99 } else { count } as i64)]);
        if count > 99 { buf.push('+'); }
        let prev = self.item_state.last_item_rect;
        let tw = self.ex_text_w(&buf);
        let r = 8.0;
        let wd = maxf(tw + 6.0, r * 2.0);
        let bx = prev.max.x - wd * 0.5;
        let by = prev.min.y - r;
        let bg = Color::from_float(0.90, 0.20, 0.20, 1.0);
        self.dl(DrawTarget::Window(w)).add_rect_filled_with(Vec2::new(bx, by), Vec2::new(bx + wd, by + r * 2.0), bg, r, DrawFlags::NONE);
        let fs = self.style.font_size;
        self.exw_text(w, Vec2::new(bx + (wd - tw) * 0.5, by + (r * 2.0 - fs) * 0.5), Color::rgba(255, 255, 255, 255), &buf);
    }
}
