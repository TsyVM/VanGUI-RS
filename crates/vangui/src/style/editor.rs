//! Visual theme editor and presets (port of `src/style/vg_theme_editor.vg`).
//!
//! Edits the live style colour by colour, generates a full palette from one
//! accent colour, saves / loads named presets and copies the result as `.vss`.

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, ColorEditFlags, Cond, SelectableFlags, SliderFlags, WindowFlags};
use crate::core::style_types::{StyleColor, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Vec2};
use crate::style::{get_style_color_name, to_lower};

impl Context {
    /// Registers the live style as the theme `name` and makes it current.
    pub fn theme_preset_save(&mut self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        let style = self.style.clone();
        self.theme_register(name, &style);
        self.theme.theme_name = to_lower(name);
        self.theme.status = format!("saved {name}");
        true
    }

    /// Applies the theme `name` (see [`Context::theme_apply_named`]).
    pub fn theme_preset_load(&mut self, name: &str) -> bool {
        if !self.theme_apply_named(name) {
            return false;
        }
        self.theme.status = format!("loaded {name}");
        true
    }

    /// The theme editor window (`open` = `None`: no close button).
    ///
    /// Uses `open = None`; [`theme_editor_with`](Self::theme_editor_with) takes every argument.
    pub fn theme_editor(&mut self) { self.theme_editor_with(None) }
    /// [`theme_editor`](Self::theme_editor) with every argument.
    ///
    /// The theme editor window (`open` = `None`: no close button).
    pub fn theme_editor_with(&mut self, open: Option<&mut bool>) {
        if open.as_deref() == Some(&false) {
            return;
        }
        self.set_next_window_size_with(Vec2::new(440.0, 560.0), Cond::FirstUseEver);
        if !self.begin_with("Theme Editor##vg_theme_editor", open, WindowFlags::NONE) {
            self.end();
            return;
        }

        if !self.theme.editor_ready {
            self.theme.editor_accent = [0.34, 0.55, 1.00];
            self.theme.editor_ready = true;
        }
        let mut accent = self.theme.editor_accent;
        let _ = self.color_edit3_with("Accent", &mut accent, ColorEditFlags::NO_INPUTS);
        self.theme.editor_accent = accent;
        let mut dark = self.theme.editor_dark;
        let _ = self.checkbox("Dark base", &mut dark);
        self.theme.editor_dark = dark;
        let mut rounding = self.theme.editor_rounding;
        let _ = self.slider_float_with("Rounding", &mut rounding, 0.0, 12.0, "%.1f", SliderFlags::NONE);
        self.theme.editor_rounding = rounding;
        if self.button("Generate from accent") {
            let a = self.theme.editor_accent;
            let style = self.theme_generate_with(Color::from_float(a[0], a[1], a[2], 1.0), self.theme.editor_dark, self.theme.editor_rounding);
            self.theme_apply(&style);
            self.theme.status = "generated".into();
        }
        self.same_line();
        if self.button("Reset to dark") {
            self.theme_apply_named("dark");
            self.theme.status = "loaded dark".into();
        }

        self.separator();
        self.text_unformatted("Presets");
        let mut preset = core::mem::take(&mut self.theme.preset);
        let _ = self.input_text("Name", &mut preset);
        self.theme.preset = preset;
        self.same_line();
        if self.button("Save") {
            let preset = self.theme.preset.clone();
            let _ = self.theme_preset_save(&preset);
        }
        let names = self.theme_names();
        if self.begin_child_with("##presets", Vec2::new(0.0, 90.0), ChildFlags::BORDERS, WindowFlags::NONE) {
            for name in &names {
                let selected = *name == self.theme.theme_name;
                if self.selectable_with(name, selected, SelectableFlags::NONE, Vec2::ZERO) {
                    self.theme_preset_load(name);
                }
            }
            if names.is_empty() {
                self.text_disabled("No saved presets.");
            }
        }
        self.end_child();

        self.separator();
        self.text_unformatted("Colours");
        if self.begin_child_with("##colors", Vec2::ZERO, ChildFlags::BORDERS, WindowFlags::NONE) {
            for i in 0..STYLE_COLOR_COUNT {
                let current = self.style.colors.data[i];
                let mut col = [current.r() as f32 / 255.0, current.g() as f32 / 255.0, current.b() as f32 / 255.0, current.a() as f32 / 255.0];
                self.push_id(&format!("##c{i}"));
                if self.color_edit4_with("##swatch", &mut col, ColorEditFlags::NO_INPUTS | ColorEditFlags::NO_LABEL) {
                    self.style.colors.data[i] = Color::from_float(col[0], col[1], col[2], col[3]);
                    self.theme.theme_name = "(custom)".into();
                }
                self.same_line();
                self.text_unformatted(get_style_color_name(StyleColor::from_index(i).expect("colour index")));
                self.pop_id();
            }
        }
        self.end_child();

        self.separator();
        if self.button("Copy .vss to clipboard") {
            let vss = self.theme_to_vss();
            self.set_clipboard_text(&vss);
            self.theme.status = "copied .vss".into();
        }
        if !self.theme.status.is_empty() {
            self.same_line();
            let status = self.theme.status.clone();
            self.text_disabled(&status);
        }
        let current = format!("Current theme: {}", self.theme_current());
        self.text_disabled(&current);
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_editor_frame() {
        let mut ctx = Context::new();
        ctx.set_display_size(Vec2::new(800.0, 700.0));
        assert!(!ctx.theme_preset_save(""));
        ctx.style_mut().frame_rounding = 7.0;
        assert!(ctx.theme_preset_save("Mine"));
        assert_eq!(ctx.theme_current(), "mine");
        ctx.theme_apply_named("light");
        assert!(ctx.theme_preset_load("MINE"));
        assert_eq!(ctx.style().frame_rounding, 7.0);
        assert!(!ctx.theme_preset_load("nope"));
        // The editor runs a whole frame (63 colour rows, presets list, fields).
        let mut open = true;
        ctx.new_frame();
        ctx.theme_editor_with(Some(&mut open));
        ctx.render();
        assert!(open);
        assert!(ctx.draw_data().total_vtx_count > 0);
    }
}
