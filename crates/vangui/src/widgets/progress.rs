//! Progress bar (port of `src/widgets/vg_progress.vg`).

use crate::core::context::{Context, DrawTarget};
use crate::core::math::{clampf, lerp};
use crate::core::style_types::StyleColor;
use crate::core::types::{Id, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;

impl Context {
    /// Progress bar; `size.x` < 0 = available width, `size.y` <= 0 = default
    /// height; an empty overlay shows the percentage.
    ///
    /// Uses `size = Vec2::new(-1.0, 0.0)`, `overlay = ""`; [`progress_bar_with`](Self::progress_bar_with) takes every argument.
    pub fn progress_bar(&mut self, fraction: f32) { self.progress_bar_with(fraction, Vec2::new(-1.0, 0.0), "") }
    /// [`progress_bar`](Self::progress_bar) with every argument.
    ///
    /// Progress bar; `size.x` < 0 = available width, `size.y` <= 0 = default
    /// height; an empty overlay shows the percentage.
    pub fn progress_bar_with(&mut self, fraction: f32, size: Vec2, overlay: &str) {
        let Some(wi) = self.current_window else { return };
        let mut size = size;
        if size.x < 0.0 { size.x = self.get_content_region_avail().x; }
        if size.y <= 0.0 { size.y = 14.0 + self.style.frame_padding.y * 2.0; }
        let pos = self.win(wi).cursor;
        let bb = Rect::new(pos, pos + size);
        let clamped = clampf(fraction, 0.0, 1.0);
        let st = &self.style;
        let (fbg, ph, bc, tc) = (st.colors[StyleColor::FrameBg], st.colors[StyleColor::PlotHistogram], st.colors[StyleColor::Border], st.colors[StyleColor::Text]);
        let (rounding, fbs) = (st.frame_rounding, st.frame_border_size);
        let t = DrawTarget::Window(wi);
        {
            let dl = self.dl(t);
            dl.add_rect_filled_with(bb.min, bb.max, fbg, rounding, DrawFlags::NONE);
            if clamped > 0.0 {
                let fill_max = Vec2::new(lerp(bb.min.x, bb.max.x, clamped), bb.max.y);
                dl.add_rect_filled_with(bb.min, fill_max, ph, rounding, DrawFlags::NONE);
            }
            if fbs > 0.0 { dl.add_rect_with(bb.min, bb.max, bc, rounding, fbs, DrawFlags::NONE); }
        }
        let percent;
        let display = if overlay.is_empty() {
            percent = format!("{}%", (clamped * 100.0 + 0.5) as i32);
            percent.as_str()
        } else {
            overlay
        };
        let ts = self.calc_text_size_with(display, true, 0.0);
        let text_pos = Vec2::new(bb.min.x + (size.x - ts.x) * 0.5, bb.min.y + (size.y - ts.y) * 0.5);
        self.dl_text(t, text_pos, tc, display.as_bytes(), 0.0);
        let _ = self.item_add(Id::NONE, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
    }
}
