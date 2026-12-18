//! Checkbox and radio button (port of `src/widgets/vg_checkbox.vg`).
//!
//! The box is one frame-height square and the label sits on the frame text
//! baseline, so checkboxes line up with buttons and inputs on the same line.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::math::maxf;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Id, Rect, Vec2};
use crate::core::window_state::WinIdx;
use crate::text::layout::visible_label;

struct CheckLayout<'a> {
    wi: WinIdx,
    id: Id,
    box_: Rect,
    vis: &'a str,
    pressed: bool,
    hovered: bool,
    held: bool,
}

impl Context {
    fn check_layout<'a>(&mut self, label: &'a str) -> Option<CheckLayout<'a>> {
        let wi = self.current_window_for_items()?;
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let ts = self.calc_text_size_with(vis, true, 0.0);
        let sq = self.style.font_size + self.style.frame_padding.y * 2.0;
        let size = Vec2::new(sq + if ts.x > 0.0 { self.style.item_inner_spacing.x + ts.x } else { 0.0 }, sq);
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + size);
        let box_ = Rect::new(c, c + Vec2::new(sq, sq));
        self.item_size_framed(size);
        let hov = self.item_add(id, bb);
        if !hov && self.is_clipped(bb) && self.item_state.active_id != id { return None; }
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        Some(CheckLayout { wi, id, box_, vis, pressed, hovered, held })
    }

    fn check_frame_color(&self, l: &CheckLayout<'_>) -> Color {
        self.style_color(if l.held && l.hovered { StyleColor::FrameBgActive } else if l.hovered { StyleColor::FrameBgHovered } else { StyleColor::FrameBg }, 1.0)
    }

    fn check_draw_label(&mut self, l: &CheckLayout<'_>) {
        if l.vis.is_empty() { return; }
        let pos = Vec2::new(l.box_.max.x + self.style.item_inner_spacing.x, l.box_.min.y + self.style.frame_padding.y);
        let col = self.style_color(StyleColor::Text, 1.0);
        self.dl_text(DrawTarget::Window(l.wi), pos, col, l.vis.as_bytes(), 0.0);
    }

    /// Checkbox bound to `v`; returns true when toggled.
    pub fn checkbox(&mut self, label: &str, v: &mut bool) -> bool {
        let Some(l) = self.check_layout(label) else { return false };
        if l.pressed {
            *v = !*v;
            self.mark_item_edited(l.id);
        }
        let t = DrawTarget::Window(l.wi);
        let fc = self.check_frame_color(&l);
        self.render_frame(t, l.box_.min, l.box_.max, fc, true, -1.0);
        if *v {
            let sq = l.box_.width();
            let pad = maxf(1.0, (sq / 6.0).floor());
            let cm = self.style_color(StyleColor::CheckMark, 1.0);
            self.render_check_mark(t, l.box_.min + Vec2::new(pad, pad), cm, sq - pad * 2.0);
        }
        self.check_draw_label(&l);
        l.pressed
    }

    /// Checkbox for the bits `flags_value` of `flags` (all set = checked).
    pub fn checkbox_flags(&mut self, label: &str, flags: &mut u32, flags_value: u32) -> bool {
        let mut all_on = (*flags & flags_value) == flags_value;
        let pressed = self.checkbox(label, &mut all_on);
        if pressed { *flags = if all_on { *flags | flags_value } else { *flags & !flags_value }; }
        pressed
    }

    /// Radio button showing `active`; returns true when clicked.
    pub fn radio_button(&mut self, label: &str, active: bool) -> bool {
        let Some(l) = self.check_layout(label) else { return false };
        if l.pressed { self.mark_item_edited(l.id); }
        let t = DrawTarget::Window(l.wi);
        let r = l.box_.width() * 0.5 - 0.5;
        let c = l.box_.center();
        let fc = self.check_frame_color(&l);
        let fbs = self.style.frame_border_size;
        let bc = self.style_color(StyleColor::Border, 1.0);
        let cm = self.style_color(StyleColor::CheckMark, 1.0);
        let dl = self.dl(t);
        dl.add_circle_filled(c, r, fc);
        if fbs > 0.0 { dl.add_circle_with(c, r, bc, 0, fbs); }
        if active { dl.add_circle_filled(c, maxf(1.0, r * 0.45), cm); }
        self.check_draw_label(&l);
        l.pressed
    }

    /// Radio button that sets `*v = v_button` when clicked.
    pub fn radio_button_value(&mut self, label: &str, v: &mut i32, v_button: i32) -> bool {
        let pressed = self.radio_button(label, *v == v_button);
        if pressed { *v = v_button; }
        pressed
    }
}
