//! Buttons (port of `src/widgets/vg_button.vg`).
//!
//! `button`, `small_button` and `invisible_button` share one code path, so
//! "##hidden" suffixes, button repeat, disabled blocks, clipping and baseline
//! alignment behave the same everywhere.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Rect, Vec2};
use crate::text::layout::visible_label;

impl Context {
    fn button_ex(&mut self, label: &str, size_arg: Vec2, pad_y: f32, framed: bool) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let ts = self.calc_text_size_with(vis, true, 0.0);
        let fp = self.style.frame_padding;
        let size = Vec2::new(if size_arg.x > 0.0 { size_arg.x } else { ts.x + fp.x * 2.0 },
                             if size_arg.y > 0.0 { size_arg.y } else { ts.y + pad_y * 2.0 });
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + size);
        if framed { self.item_size_framed(size) } else { self.item_size(size, pad_y) }
        let hovered_now = self.item_add(id, bb);
        if !hovered_now && self.is_clipped(bb) && self.item_state.active_id != id { return false; }
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        let c = if held && hovered { StyleColor::ButtonActive } else if hovered { StyleColor::ButtonHovered } else { StyleColor::Button };
        let col = self.style_color(c, 1.0);
        let rounding = if framed { -1.0 } else { minf(self.style.frame_rounding, size.y * 0.5) };
        let t = DrawTarget::Window(wi);
        self.render_frame(t, bb.min, bb.max, col, true, rounding);
        let align = self.style.button_text_align;
        self.render_text_clipped(t, Vec2::new(bb.min.x + fp.x, bb.min.y + pad_y), Vec2::new(bb.max.x - fp.x, bb.max.y - pad_y), vis, align, Some(bb));
        pressed
    }

    /// Button; `size` 0 on an axis = fit the label. Returns true when clicked.
    ///
    /// Uses `size = Vec2::ZERO`; [`button_with`](Self::button_with) takes every argument.
    pub fn button(&mut self, label: &str) -> bool { self.button_with(label, Vec2::ZERO) }
    /// [`button`](Self::button) with every argument.
    ///
    /// Button; `size` 0 on an axis = fit the label. Returns true when clicked.
    pub fn button_with(&mut self, label: &str, size: Vec2) -> bool {
        let pad = self.style.frame_padding.y;
        self.button_ex(label, size, pad, true)
    }

    /// Button without vertical padding (fits in text lines).
    pub fn small_button(&mut self, label: &str) -> bool { self.button_ex(label, Vec2::ZERO, 0.0, false) }

    /// Invisible hit area (at least 1×1).
    pub fn invisible_button(&mut self, str_id: &str, size: Vec2, flags: ButtonFlags) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let size = Vec2::new(maxf(size.x, 1.0), maxf(size.y, 1.0));
        let id = hash_str(str_id, self.id_seed());
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + size);
        self.item_size(size, -1.0);
        let _ = self.item_add(id, bb);
        self.button_behavior(bb, id, flags).0
    }
}
