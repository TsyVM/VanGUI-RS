//! Drop zone and drag-to-reorder list (port of `src/widgets/vg_dropzone.vg`
//! and `include/vangui/widgets/vg_dropzone.h`).

use crate::core::context::{Context, DrawTarget};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::maxf;
use crate::core::style_types::StyleColor;
use crate::core::types::{Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::widgets::common::{clampf_std, clampi};

/// What a [`Context::drop_zone`] accepted (`VgDropEvent`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DropEvent {
    /// Payload type that was accepted.
    pub ty: String,
    /// Copy of the payload bytes.
    pub data: Vec<u8>,
}

/// Per-id state of [`Context::reorder_list`] (`VgReorderState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReorderState {
    pub last_frame: u64,
    pub drag_from: i32,
    pub dragging: bool,
    pub start_y: f32,
    pub target: i32,
    pub scroll: f32,
}

impl Default for ReorderState {
    fn default() -> Self { ReorderState { last_frame: 0, drag_from: -1, dragging: false, start_y: 0.0, target: -1, scroll: 0.0 } }
}

impl crate::core::enhance::LastFrame for ReorderState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

impl Context {
    /// A drop area for drag-and-drop payloads of `payload_type` (None = any,
    /// labelled "drop"); the accepted payload is copied into `out`.
    /// Highlights while a compatible payload hovers over it. Size 0 = item
    /// width x 1.8 frame heights.
    ///
    /// Uses `out = None`; [`drop_zone_with`](Self::drop_zone_with) takes every argument.
    pub fn drop_zone(&mut self, id: &str, size: Vec2, payload_type: Option<&str>) -> bool { self.drop_zone_with(id, size, payload_type, None) }
    /// [`drop_zone`](Self::drop_zone) with every argument.
    ///
    /// A drop area for drag-and-drop payloads of `payload_type` (None = any,
    /// labelled "drop"); the accepted payload is copied into `out`.
    /// Highlights while a compatible payload hovers over it. Size 0 = item
    /// width x 1.8 frame heights.
    pub fn drop_zone_with(&mut self, id: &str, size: Vec2, payload_type: Option<&str>, mut out: Option<&mut DropEvent>) -> bool {
        if let Some(o) = out.as_deref_mut() { *o = DropEvent::default(); }
        let Some(w) = self.current_window_for_items() else { return false };
        let mut size = size;
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = self.get_frame_height() * 1.8; }
        let pos = self.win(w).cursor;
        let rect = Rect::new(pos, pos + size);
        let key = hash_str(id, self.id_seed());
        self.item_size(size, -1.0);
        let _ = self.item_add(hash_str("##dropzone", key), rect);
        if self.is_clipped(rect) { return false; }

        let compatible = self.is_drag_drop_active()
            && matches!((self.get_drag_drop_payload_type(), payload_type), (Some(a), Some(b)) if a == b);
        let hot = compatible && self.hovered_window == Some(w) && rect.contains(self.input.mouse_pos);

        let mut accepted = false;
        if self.begin_drag_drop_target() {
            if let Some(data) = self.accept_drag_drop_payload(payload_type) {
                if !data.is_empty() {
                    if let Some(o) = out {
                        o.ty = payload_type.unwrap_or("").to_owned();
                        o.data = data.to_vec();
                    }
                }
                accepted = true;
            }
            self.end_drag_drop_target();
        }

        let t = DrawTarget::Window(w);
        let rounding = self.style.frame_rounding;
        let fill = self.style_color(if hot { StyleColor::Header } else { StyleColor::ChildBg }, 1.0);
        let border = self.style_color(if hot { StyleColor::SliderGrabActive } else { StyleColor::Border }, 1.0);
        self.dl(t).add_rect_filled_with(rect.min, rect.max, fill, rounding, DrawFlags::NONE);
        self.dl(t).add_rect_with(rect.min, rect.max, border, rounding, if hot { 2.0 } else { 1.0 }, DrawFlags::NONE);
        let label = payload_type.unwrap_or("drop");
        let text_size = self.calc_text_size(label);
        let c = rect.center();
        let text_col = self.style_color(if hot { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
        self.dl_text(t, Vec2::new(c.x - text_size.x * 0.5, c.y - text_size.y * 0.5), text_col, label.as_bytes(), 0.0);
        accepted
    }

    /// Framed list whose rows are dragged to reorder `items` (size 0 = item
    /// width x up to 8 rows). Returns true on the frame the order changed.
    ///
    /// Uses `selected = None`; [`reorder_list_with`](Self::reorder_list_with) takes every argument.
    pub fn reorder_list(&mut self, id: &str, items: &mut Vec<String>, size: Vec2) -> bool { self.reorder_list_with(id, items, size, None) }
    /// [`reorder_list`](Self::reorder_list) with every argument.
    ///
    /// Framed list whose rows are dragged to reorder `items` (size 0 = item
    /// width x up to 8 rows). Returns true on the frame the order changed.
    pub fn reorder_list_with(&mut self, id: &str, items: &mut Vec<String>, size: Vec2, mut selected: Option<&mut i32>) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let row_h = maxf(self.get_frame_height(), 18.0);
        let mut size = size;
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = row_h * items.len().min(8) as f32 + 4.0; }
        let origin = self.win(w).cursor;
        let rect = Rect::new(origin, origin + size);
        let key = hash_str(id, self.id_seed());
        let frame = self.frame_count;
        let mut state = {
            let s = self.enh().reorder_lists.entry(key.0).or_default();
            s.last_frame = frame;
            *s
        };
        self.item_size(size, -1.0);
        let seed = self.id_seed();
        let _ = self.item_add(hash_str("##reorder", seed), rect);
        if self.is_clipped(rect) { return false; }

        let mouse = self.input.mouse_pos;
        let hovered = rect.contains(mouse) && self.hovered_window == Some(w);
        let content_h = row_h * items.len() as f32;
        let max_scroll = maxf(0.0, content_h - size.y);
        if hovered && self.input.scroll_delta.y != 0.0 {
            state.scroll -= self.input.scroll_delta.y * row_h * 3.0;
        }
        state.scroll = clampf_std(state.scroll, 0.0, max_scroll);

        let lmb_clicked = self.input.is_mouse_clicked(MouseButton::Left);
        let lmb_down = self.input.is_mouse_down(MouseButton::Left);
        let lmb_released = self.input.is_mouse_released(MouseButton::Left);
        let mut changed = false;

        let mut hovered_row = -1i32;
        let t = DrawTarget::Window(w);
        let rounding = self.style.frame_rounding;
        let fs = self.style.font_size;
        self.dl(t).push_clip_rect(rect);
        let (bg, border) = (self.style_color(StyleColor::FrameBg, 1.0), self.style_color(StyleColor::Border, 1.0));
        self.dl(t).add_rect_filled_with(rect.min, rect.max, bg, rounding, DrawFlags::NONE);
        self.dl(t).add_rect_with(rect.min, rect.max, border, rounding, 1.0, DrawFlags::NONE);

        let sel_now = selected.as_deref().copied();
        for (i, item) in items.iter().enumerate() {
            let y = rect.min.y + i as f32 * row_h - state.scroll;
            if y + row_h < rect.min.y || y > rect.max.y { continue; }
            let row = Rect::new(Vec2::new(rect.min.x, y), Vec2::new(rect.max.x, y + row_h));
            if row.contains(mouse) { hovered_row = i as i32; }
            if sel_now == Some(i as i32) {
                let c = self.style_color(StyleColor::Header, 0.9);
                self.dl(t).add_rect_filled(row.min, row.max, c);
            } else if hovered_row == i as i32 {
                let c = self.style_color(StyleColor::Header, 0.4);
                self.dl(t).add_rect_filled(row.min, row.max, c);
            }
            let text = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(row.min.x + 10.0, y + (row_h - fs) * 0.5), text, item.as_bytes(), 0.0);
            // Grip dots on the right.
            let grip = self.style_color(StyleColor::TextDisabled, 1.0);
            for d in -1..=1 {
                self.dl(t).add_circle_filled(Vec2::new(row.max.x - 10.0, row.center().y + d as f32 * 3.0), 1.2, grip);
            }
        }

        if lmb_clicked && hovered_row >= 0 {
            if let Some(s) = selected.as_deref_mut() { *s = hovered_row; }
            state.drag_from = hovered_row;
            state.start_y = mouse.y;
            state.dragging = false;
            state.target = hovered_row;
        }
        if state.drag_from >= 0 && lmb_down && (mouse.y - state.start_y).abs() > 4.0 {
            state.dragging = true;
        }
        if state.dragging && state.drag_from < items.len() as i32 {
            let local = mouse.y - rect.min.y + state.scroll;
            state.target = clampi((local / row_h).floor() as i32, 0, items.len() as i32);
            let line_y = clampf_std(rect.min.y + state.target as f32 * row_h - state.scroll, rect.min.y, rect.max.y);
            let c = self.style_color(StyleColor::SliderGrabActive, 1.0);
            self.dl(t).add_line_with(Vec2::new(rect.min.x + 4.0, line_y), Vec2::new(rect.max.x - 4.0, line_y), c, 2.0);
        }
        if state.drag_from >= 0 && lmb_released {
            let from = state.drag_from;
            let to = state.target;
            if state.dragging && to != from && to != from + 1 && from >= 0 && from < items.len() as i32 {
                let insert_at = clampi(if to > from { to - 1 } else { to }, 0, items.len() as i32 - 1);
                let moved = items.remove(from as usize);
                items.insert(insert_at as usize, moved);
                if let Some(s) = selected { *s = insert_at; }
                changed = true;
            }
            state.drag_from = -1;
            state.dragging = false;
            state.target = -1;
        }

        if items.is_empty() {
            let c = self.style_color(StyleColor::TextDisabled, 1.0);
            self.dl_text(t, Vec2::new(rect.min.x + 10.0, rect.min.y + 6.0), c, b"empty", 0.0);
        }
        self.dl(t).pop_clip_rect();
        *self.enh().reorder_lists.entry(key.0).or_default() = state;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 400.0));
        ctx.begin("dz");
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn reorder_list_moves_a_row_down() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut items: Vec<String> = ["one", "two", "three"].iter().map(|s| s.to_string()).collect();
        let mut sel = -1;
        let mut origin = Vec2::ZERO;
        let mut ev = DropEvent::default();
        frame(&mut ctx, |c| {
            assert!(!c.drop_zone_with("drop", Vec2::ZERO, Some("FILE"), Some(&mut ev)));
            origin = c.get_cursor_screen_pos();
            assert!(!c.reorder_list_with("list", &mut items, Vec2::new(200.0, 0.0), Some(&mut sel)));
        });
        let row_h = maxf(ctx.get_frame_height(), 18.0);
        let p = origin + Vec2::new(20.0, row_h * 0.5);
        let mut step = |ctx: &mut Context, ev: Event| -> bool {
            ctx.feed_event(ev);
            let mut changed = false;
            frame(ctx, |c| {
                c.drop_zone("drop", Vec2::ZERO, Some("FILE"));
                changed = c.reorder_list_with("list", &mut items, Vec2::new(200.0, 0.0), Some(&mut sel));
            });
            changed
        };
        step(&mut ctx, Event::make_mouse_move(p.x, p.y));
        step(&mut ctx, Event::make_mouse_button(MouseButton::Left, true));
        let q = origin + Vec2::new(20.0, row_h * 3.05);
        step(&mut ctx, Event::make_mouse_move(q.x, q.y));
        assert!(step(&mut ctx, Event::make_mouse_button(MouseButton::Left, false)));
        assert_eq!(items, ["two", "three", "one"]);
        assert_eq!(sel, 2);
    }
}
