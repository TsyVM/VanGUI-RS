//! Inspector window (port of `src/app/vg_inspector.vg` and
//! `include/vangui/app/vg_inspector.h`): display and frame timing, draw
//! lists / commands / vertices, open windows, the current ID stack and the
//! navigation focus. Read-only apart from the style-editor link.

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, WindowFlags};
use crate::core::types::Vec2;
use crate::core::window_state::WindowKind;
use crate::Cond;

impl Context {
    /// The inspector window (with `open`, a close button).
    ///
    /// Uses `open = None`; [`inspector_with`](Self::inspector_with) takes every argument.
    pub fn inspector(&mut self) { self.inspector_with(None) }
    /// [`inspector`](Self::inspector) with every argument.
    ///
    /// The inspector window (with `open`, a close button).
    pub fn inspector_with(&mut self, open: Option<&mut bool>) {
        if open.as_deref() == Some(&false) { return; }
        self.set_next_window_pos(Vec2::new(420.0, 80.0), Cond::FirstUseEver);
        self.set_next_window_size_with(Vec2::new(380.0, 480.0), Cond::FirstUseEver);
        if !self.begin_with("Inspector##vg_inspector", open, WindowFlags::NONE) {
            self.end();
            return;
        }
        let (ds, fb) = (self.display_size, self.framebuffer_scale);
        self.text(format!("Display: {:.0} x {:.0}", ds.x, ds.y));
        self.text(format!("Framebuffer scale: {:.2} x {:.2}", fb.x, fb.y));
        self.text(format!("Frame {}   {:.2} ms", self.frame_count, self.delta_time as f64 * 1000.0));

        self.separator_text("Draw data");
        let (lists, commands, verts, idx) = {
            let dd = self.draw_data();
            (dd.draw_lists.len() as i32, dd.draw_lists.iter().map(|l| l.commands().len() as i32).sum::<i32>(), dd.total_vtx_count, dd.total_idx_count)
        };
        self.text(format!("{lists} lists, {commands} commands"));
        self.text(format!("{verts} vertices, {idx} indices"));

        self.separator_text("Windows");
        if self.begin_child_with("##windows", Vec2::new(0.0, 140.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            let rows: Vec<String> = self
                .windows
                .iter()
                .flatten()
                .filter(|w| w.parent.is_none())
                .map(|w| format!("{}  [{:.0} x {:.0}]  {}", w.name, w.size.x, w.size.y, if w.kind == WindowKind::Popup { "popup" } else { "window" }))
                .collect();
            for r in rows { self.text(&r); }
        }
        self.end_child();

        self.separator_text("ID stack");
        if self.begin_child_with("##ids", Vec2::new(0.0, 110.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            if self.id_stack.is_empty() { self.text_disabled("(empty)"); }
            let ids = self.id_stack.clone();
            for id in ids { self.text(format!("0x{:X}", id.0)); }
        }
        self.end_child();

        self.separator_text("Focus");
        self.text(format!("Nav focused: 0x{:X}", self.nav_focused_id.0));
        self.text(format!("Keyboard focus: 0x{:X}", self.focus_id.0));
        let hovered = self.hovered_window.map_or("-".to_owned(), |w| self.win(w).name.clone());
        self.text(format!("Hovered: {hovered}"));

        self.separator();
        if self.button("Style editor") { self.show_style_editor(); }
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_draws() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1000.0, 800.0));
        for _ in 0..2 {
            ctx.new_frame();
            ctx.inspector();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 0);
        let mut closed = false;
        ctx.new_frame();
        ctx.inspector_with(Some(&mut closed));
        ctx.render();
        assert_eq!(ctx.draw_data().total_vtx_count, 0);
    }
}
