//! Built-in tool windows: metrics, about, style editor, debug log, ID stack
//! tool and the user guide (port of `src/widgets/vg_debug_windows.vg`).
//!
//! C++ → Rust: `bool* p_open` → `Option<&mut bool>`; the style editor's
//! saved style (a `thread_local` in C++) is kept per context.

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, ColorEditFlags, SliderFlags, WindowFlags};
use crate::core::helpers::ListClipper;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style::color_convert_u32_to_float4;
use crate::core::style_types::{Style, StyleColor};
use crate::core::types::{Color, Vec2};
use crate::style::get_style_color_name;

/// The style editor's "Revert" snapshot (C++ `static thread_local VgStyle saved`).
#[derive(Default)]
struct StyleEditorSaved(Option<Box<Style>>);

impl Context {
    /// Frame time, draw-data sizes, windows, the hovered / focused / active
    /// items and the open popups.
    ///
    /// Uses `p_open = None`; [`show_metrics_window_with`](Self::show_metrics_window_with) takes every argument.
    pub fn show_metrics_window(&mut self) { self.show_metrics_window_with(None) }
    /// [`show_metrics_window`](Self::show_metrics_window) with every argument.
    ///
    /// Frame time, draw-data sizes, windows, the hovered / focused / active
    /// items and the open popups.
    pub fn show_metrics_window_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        self.set_next_window_size(Vec2::new(380.0, 300.0));
        if self.begin_with("VanGUI-RS Metrics", p_open, WindowFlags::NONE) {
            self.text(format!("VanGUI-RS {}", Context::version()));
            let dt = self.delta_time;
            self.text(sprintf("%.1f FPS (%.2f ms/frame)", &[Arg::F((1.0 / dt.max(1e-6)) as f64), Arg::F((dt * 1000.0) as f64)]));
            let (tv, ti) = (self.metrics.render_vertices, self.metrics.render_indices);
            self.text(sprintf("%d vertices, %d indices (%d triangles)", &[Arg::I(tv as i64), Arg::I(ti as i64), Arg::I((ti / 3) as i64)]));
            let (lists, cmds) = {
                let dd = self.draw_data();
                (dd.draw_lists.len(), dd.draw_lists.iter().map(|l| l.commands().len()).sum::<usize>())
            };
            self.text(format!("{lists} draw lists, {cmds} draw commands"));
            let total = self.windows.iter().filter(|w| w.is_some()).count();
            let active = self.windows.iter().flatten().filter(|w| w.was_active).count();
            self.text(format!("{total} windows ({active} active)"));
            self.separator();
            let hovered = self.hovered_window.map_or("<none>".to_owned(), |w| self.win(w).name.clone());
            let focused = self.focused_window.map_or("<none>".to_owned(), |w| self.win(w).name.clone());
            self.text(format!("Hovered window: {hovered}"));
            self.text(format!("Focused window: {focused}"));
            self.text(format!("Active ID: 0x{:016X}", self.item_state.active_id.0));
            self.text(format!("Hovered ID: 0x{:016X}", self.item_state.hovered_id_prev.0));
            self.text(format!("Open popups: {}", self.open_popup_stack.len()));
            if self.tree_node("Windows (z-order, top last)") {
                let zs = self.windows_z.clone();
                for w in zs {
                    let (name, was_active, pos, size) = {
                        let win = self.win(w);
                        (win.name.clone(), win.was_active, win.pos, win.size)
                    };
                    let line = sprintf("%s%s  pos(%.0f,%.0f) size(%.0f,%.0f)", &[
                        Arg::S(&name),
                        Arg::S(if was_active { "" } else { " (inactive)" }),
                        Arg::F(pos.x as f64),
                        Arg::F(pos.y as f64),
                        Arg::F(size.x as f64),
                        Arg::F(size.y as f64),
                    ]);
                    self.bullet_text(&line);
                }
                self.tree_pop();
            }
        }
        self.end();
    }

    /// `show_about_window` with the default arguments.
    ///
    /// Uses `p_open = None`; [`show_about_window_with`](Self::show_about_window_with) takes every argument.
    pub fn show_about_window(&mut self) { self.show_about_window_with(None) }
    /// [`show_about_window`](Self::show_about_window) with every argument.
    pub fn show_about_window_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        if self.begin_with("About VanGUI-RS", p_open, WindowFlags::ALWAYS_AUTO_RESIZE) {
            self.text(format!("VanGUI-RS {}", Context::version()));
            self.text_disabled("by TeamVanilla");
            self.separator();
            self.text("An immediate-mode GUI framework in Rust, ported from VanGUI 2.0 (C++23).");
            self.text("Default font: Inter (SIL Open Font License 1.1).");
            self.text("MIT licensed. No third-party GUI code.");
        }
        self.end();
    }

    /// The basic controls, as bullet points.
    pub fn show_user_guide(&mut self) {
        self.bullet_text("Double-click a title bar to collapse the window.");
        self.bullet_text("Drag the bottom-right corner to resize a window.");
        self.bullet_text("Drag a title bar to move the window.");
        self.bullet_text("Mouse wheel scrolls; Shift+wheel scrolls horizontally.");
        self.bullet_text("Ctrl+click a slider or drag to type a value.");
        self.bullet_text("In text fields: Ctrl+A/C/X/V/Z, Home/End, Shift+arrows.");
    }

    /// Theme buttons, size sliders and a colour editor for the current style.
    /// "Revert" restores `reference` (None = the style when the editor first showed).
    ///
    /// Uses `reference = None`; [`show_style_editor_with`](Self::show_style_editor_with) takes every argument.
    pub fn show_style_editor(&mut self) { self.show_style_editor_with(None) }
    /// [`show_style_editor`](Self::show_style_editor) with every argument.
    ///
    /// Theme buttons, size sliders and a colour editor for the current style.
    /// "Revert" restores `reference` (None = the style when the editor first showed).
    pub fn show_style_editor_with(&mut self, reference: Option<&Style>) {
        {
            let style = self.style.clone();
            let saved = self.enh().modules.get::<StyleEditorSaved>("style_editor_saved");
            if saved.0.is_none() { saved.0 = Some(Box::new(style)); }
        }
        if self.button("Dark") { self.style_colors_dark(); }
        self.same_line();
        if self.button("Light") { self.style_colors_light(); }
        self.same_line();
        if self.button("Classic") { self.style_colors_classic(); }
        self.same_line();
        if self.button("Revert") {
            let s = match reference {
                Some(r) => r.clone(),
                None => self.enh().modules.get::<StyleEditorSaved>("style_editor_saved").0.as_deref().cloned().unwrap_or_default(),
            };
            self.style = s;
        }
        self.separator_text("Sizes");
        let mut s = self.style.clone();
        let _ = self.slider_float_with("Frame rounding", &mut s.frame_rounding, 0.0, 12.0, "%.0f", SliderFlags::NONE);
        let _ = self.slider_float_with("Window rounding", &mut s.window_rounding, 0.0, 14.0, "%.0f", SliderFlags::NONE);
        let _ = self.slider_float_with("Popup rounding", &mut s.popup_rounding, 0.0, 12.0, "%.0f", SliderFlags::NONE);
        let _ = self.slider_float_with("Grab rounding", &mut s.grab_rounding, 0.0, 12.0, "%.0f", SliderFlags::NONE);
        let _ = self.slider_float_with("Scrollbar size", &mut s.scrollbar_size, 6.0, 20.0, "%.0f", SliderFlags::NONE);
        let _ = self.slider_float_with("Indent spacing", &mut s.indent_spacing, 0.0, 30.0, "%.0f", SliderFlags::NONE);
        let mut v = [s.item_spacing.x, s.item_spacing.y];
        let _ = self.slider_float2_with("Item spacing", &mut v, 0.0, 20.0, "%.0f", SliderFlags::NONE);
        s.item_spacing = Vec2::new(v[0], v[1]);
        let mut v = [s.frame_padding.x, s.frame_padding.y];
        let _ = self.slider_float2_with("Frame padding", &mut v, 0.0, 20.0, "%.0f", SliderFlags::NONE);
        s.frame_padding = Vec2::new(v[0], v[1]);
        let mut v = [s.button_text_align.x, s.button_text_align.y];
        let _ = self.slider_float2_with("Button text align", &mut v, 0.0, 1.0, "%.2f", SliderFlags::NONE);
        s.button_text_align = Vec2::new(v[0], v[1]);
        let mut v = [s.selectable_text_align.x, s.selectable_text_align.y];
        let _ = self.slider_float2_with("Selectable text align", &mut v, 0.0, 1.0, "%.2f", SliderFlags::NONE);
        s.selectable_text_align = Vec2::new(v[0], v[1]);
        let _ = self.slider_float_with("Frame border", &mut s.frame_border_size, 0.0, 1.0, "%.0f", SliderFlags::NONE);
        // The sliders edited a copy (the style is borrowed by the widgets): apply what changed.
        let st = &mut self.style;
        st.frame_rounding = s.frame_rounding;
        st.window_rounding = s.window_rounding;
        st.popup_rounding = s.popup_rounding;
        st.grab_rounding = s.grab_rounding;
        st.scrollbar_size = s.scrollbar_size;
        st.indent_spacing = s.indent_spacing;
        st.item_spacing = s.item_spacing;
        st.frame_padding = s.frame_padding;
        st.button_text_align = s.button_text_align;
        st.selectable_text_align = s.selectable_text_align;
        st.frame_border_size = s.frame_border_size;
        self.separator_text("Colors");
        if self.begin_child_with("##colors", Vec2::new(0.0, 240.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            for i in 0..crate::core::style_types::STYLE_COLOR_COUNT {
                let Some(idx) = StyleColor::from_index(i) else { continue };
                self.push_id_int(i as i32);
                let c = color_convert_u32_to_float4(self.style.colors[idx].0);
                let mut col = [c.x, c.y, c.z, c.w];
                if self.color_edit4_with(get_style_color_name(idx), &mut col, ColorEditFlags::ALPHA_BAR) {
                    self.style.colors[idx] = Color::from_float(col[0], col[1], col[2], col[3]);
                }
                self.pop_id();
            }
        }
        self.end_child();
    }

    /// The context's debug log, newest at the bottom.
    ///
    /// Uses `p_open = None`; [`show_debug_log_window_with`](Self::show_debug_log_window_with) takes every argument.
    pub fn show_debug_log_window(&mut self) { self.show_debug_log_window_with(None) }
    /// [`show_debug_log_window`](Self::show_debug_log_window) with every argument.
    ///
    /// The context's debug log, newest at the bottom.
    pub fn show_debug_log_window_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        self.set_next_window_size(Vec2::new(480.0, 260.0));
        if self.begin_with("Debug Log", p_open, WindowFlags::NONE) {
            if self.small_button("Clear") { self.debug_log.lines.clear(); }
            self.same_line();
            if self.small_button("Copy") {
                let mut all = String::new();
                for l in &self.debug_log.lines {
                    all.push_str(l);
                    all.push('\n');
                }
                self.set_clipboard_text(&all);
            }
            self.separator();
            if self.begin_child_with("##log", Vec2::ZERO, ChildFlags::NONE, WindowFlags::HORIZONTAL_SCROLLBAR) {
                let mut clipper = ListClipper::default();
                let n = self.debug_log.lines.len() as i32;
                clipper.begin(self, n, -1.0);
                while clipper.step(self) {
                    for i in clipper.display_start..clipper.display_end {
                        let line = self.debug_log.lines[i as usize].clone();
                        self.text_unformatted(&line);
                    }
                }
                if self.get_scroll_y() >= self.get_scroll_max_y() - 1.0 { self.set_scroll_here_y_with(1.0); }
            }
            self.end_child();
        }
        self.end();
    }

    /// The hovered and active item ids and the ID stack at this window.
    ///
    /// Uses `p_open = None`; [`show_id_stack_tool_window_with`](Self::show_id_stack_tool_window_with) takes every argument.
    pub fn show_id_stack_tool_window(&mut self) { self.show_id_stack_tool_window_with(None) }
    /// [`show_id_stack_tool_window`](Self::show_id_stack_tool_window) with every argument.
    ///
    /// The hovered and active item ids and the ID stack at this window.
    pub fn show_id_stack_tool_window_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        if self.begin_with("ID Stack Tool", p_open, WindowFlags::ALWAYS_AUTO_RESIZE) {
            self.text(format!("Hovered item: 0x{:016X}", self.item_state.hovered_id_prev.0));
            self.text(format!("Active item:  0x{:016X}", self.item_state.active_id.0));
            self.text(format!("ID stack depth at this window: {}", self.id_stack.len()));
            let stack = self.id_stack.clone();
            for (i, id) in stack.iter().enumerate() { self.bullet_text(format!("[{i}] 0x{:016X}", id.0)); }
        }
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_windows_draw() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1280.0, 900.0));
        ctx.debug_log("hello".into());
        let mut open = true;
        for _ in 0..2 {
            ctx.new_frame();
            ctx.show_metrics_window_with(Some(&mut open));
            ctx.show_about_window();
            ctx.show_debug_log_window();
            ctx.show_id_stack_tool_window();
            ctx.begin("style");
            ctx.show_style_editor();
            ctx.show_user_guide();
            ctx.end();
            ctx.render();
        }
        assert!(ctx.draw_data().total_vtx_count > 0);
        assert!(open);
        // A closed window draws nothing.
        let mut closed = false;
        ctx.new_frame();
        ctx.show_metrics_window_with(Some(&mut closed));
        ctx.render();
        assert_eq!(ctx.draw_data().total_vtx_count, 0);
    }
}
