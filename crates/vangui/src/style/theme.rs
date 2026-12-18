//! Theme generator, named themes and `.vss` style text (port of
//! `src/style/vg_theme.vg`).
//!
//! `.vss` text: `style <Name> = #RRGGBBAA` for every colour, `var <Name> = x`
//! or `x, y` for every size, and (read only) `color <index> = #RRGGBB`,
//! `rounding = <float>`.

use crate::core::context::Context;
use crate::core::math::{clampf, maxf};
use crate::core::number_format::{atof, atoi, sprintf, strtof, Arg};
use crate::core::style::style_derive_extra_colors;
use crate::core::style_types::{Style, StyleColor, StyleVar, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Vec2};
use crate::style::presets::{theme_id_from_name, theme_preset_colors};
use crate::style::{style_var_from_index, to_lower, trim, STYLE_COLOR_NAMES, STYLE_VAR_NAMES};

fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let ch = |x: u8, y: u8| clampf(x as f32 + (y as f32 - x as f32) * t, 0.0, 255.0) as u8;
    Color::rgba(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), ch(a.a(), b.a()))
}

fn to_vss_color(c: Color) -> String { format!("#{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a()) }

fn hex_digit(c: u8) -> Option<u8> { (c as char).to_digit(16).map(|d| d as u8) }

/// `#RRGGBB` or `#RRGGBBAA`.
pub(crate) fn parse_vss_color(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?.as_bytes();
    if h.len() != 6 && h.len() != 8 {
        return None;
    }
    let mut v = [0u8; 8];
    for (i, &c) in h.iter().enumerate() {
        v[i] = hex_digit(c)?;
    }
    Some(Color::rgba(v[0] * 16 + v[1], v[2] * 16 + v[3], v[4] * 16 + v[5], if h.len() == 8 { v[6] * 16 + v[7] } else { 255 }))
}

impl Context {
    /// A complete style (every colour) from one accent colour; sizes come
    /// from the current style.
    ///
    /// Uses `rounding = 4.0`; [`theme_generate_with`](Self::theme_generate_with) takes every argument.
    pub fn theme_generate(&self, accent: Color, dark: bool) -> Style { self.theme_generate_with(accent, dark, 4.0) }
    /// [`theme_generate`](Self::theme_generate) with every argument.
    ///
    /// A complete style (every colour) from one accent colour; sizes come
    /// from the current style.
    pub fn theme_generate_with(&self, accent: Color, dark: bool, rounding: f32) -> Style {
        let mut style = self.style.clone();
        let bg = if dark { Color::rgba(26, 28, 34, 255) } else { Color::rgba(246, 247, 249, 255) };
        let panel = if dark { Color::rgba(34, 37, 44, 255) } else { Color::rgba(255, 255, 255, 255) };
        let text = if dark { Color::rgba(230, 233, 239, 255) } else { Color::rgba(28, 30, 36, 255) };
        let dim = mix_color(text, bg, 0.45);
        let border = if dark { Color::rgba(58, 62, 72, 255) } else { Color::rgba(208, 211, 218, 255) };
        let field = if dark { Color::rgba(44, 48, 56, 255) } else { Color::rgba(234, 236, 240, 255) };
        use StyleColor as C;
        let c = &mut style.colors;
        c[C::WindowBg] = bg;
        c[C::ChildBg] = panel;
        c[C::PopupBg] = panel;
        c[C::Border] = border;
        c[C::BorderShadow] = Color::rgba(0, 0, 0, 0);
        c[C::Text] = text;
        c[C::TextDisabled] = dim;
        c[C::FrameBg] = field;
        c[C::FrameBgHovered] = mix_color(field, accent, 0.18);
        c[C::FrameBgActive] = mix_color(field, accent, 0.30);
        c[C::TitleBg] = panel;
        c[C::TitleBgActive] = mix_color(panel, accent, 0.35);
        c[C::TitleBgCollapsed] = panel;
        c[C::MenuBarBg] = panel;
        c[C::ScrollbarBg] = bg;
        c[C::ScrollbarGrab] = mix_color(bg, text, 0.30);
        c[C::ScrollbarGrabHovered] = mix_color(bg, text, 0.45);
        c[C::ScrollbarGrabActive] = accent;
        c[C::CheckMark] = accent;
        c[C::SliderGrab] = mix_color(panel, accent, 0.60);
        c[C::SliderGrabActive] = accent;
        c[C::Button] = if dark { Color::rgba(48, 52, 62, 255) } else { Color::rgba(232, 234, 239, 255) };
        c[C::ButtonHovered] = mix_color(panel, accent, 0.25);
        c[C::ButtonActive] = mix_color(panel, accent, 0.40);
        c[C::Header] = mix_color(panel, accent, 0.18);
        c[C::HeaderHovered] = mix_color(panel, accent, 0.28);
        c[C::HeaderActive] = mix_color(panel, accent, 0.38);
        c[C::Separator] = border;
        c[C::SeparatorHovered] = accent;
        c[C::SeparatorActive] = accent;
        c[C::ResizeGrip] = mix_color(bg, accent, 0.30);
        c[C::ResizeGripHovered] = mix_color(bg, accent, 0.55);
        c[C::ResizeGripActive] = accent;
        c[C::Tab] = panel;
        c[C::TabHovered] = mix_color(panel, accent, 0.20);
        c[C::TabActive] = mix_color(panel, accent, 0.35);
        c[C::TabUnfocused] = panel;
        c[C::TabUnfocusedActive] = mix_color(panel, accent, 0.18);
        c[C::DockingPreview] = mix_color(panel, accent, 0.55);
        c[C::DockingEmptyBg] = bg;
        c[C::PlotLines] = accent;
        c[C::PlotLinesHovered] = mix_color(accent, text, 0.25);
        c[C::PlotHistogram] = accent;
        c[C::PlotHistogramHovered] = mix_color(accent, text, 0.25);
        c[C::TableHeaderBg] = panel;
        c[C::TableBorderStrong] = border;
        c[C::TableBorderLight] = mix_color(border, bg, 0.5);
        c[C::TableRowBg] = Color::rgba(0, 0, 0, 0);
        c[C::TableRowBgAlt] = if dark { Color::rgba(255, 255, 255, 8) } else { Color::rgba(0, 0, 0, 8) };
        c[C::TextSelectedBg] = mix_color(panel, accent, 0.35);
        c[C::DragDropTarget] = accent;
        c[C::ModalWindowDimBg] = Color::rgba(0, 0, 0, 140);
        style_derive_extra_colors(&mut style, !dark);
        let c = &mut style.colors;
        c[C::TextLink] = accent;
        c[C::NavCursor] = accent;
        c[C::TabSelectedOverline] = accent;
        style.window_rounding = rounding;
        style.frame_rounding = maxf(0.0, rounding - 1.0);
        style.popup_rounding = rounding;
        style
    }

    /// Replaces the live style (stops a running transition).
    pub fn theme_apply(&mut self, style: &Style) {
        self.style = style.clone();
        self.theme.theme_name = "(custom)".into();
        self.theme.engine.transition_active = false; // an explicit theme wins over a running transition
        self.theme.engine.tokens_set = false;
    }

    /// A registered theme, or a builtin ("dark", "light", "classic", the 1.x
    /// presets, the token presets). False for an unknown name.
    pub fn theme_apply_named(&mut self, name: &str) -> bool {
        let key = to_lower(name);
        if let Some(s) = self.theme.themes.get(&key) {
            self.style = s.clone();
            self.theme.theme_name = key;
            return true;
        }
        let generated = match key.as_str() {
            "dark" => Some(self.theme_generate(Color::rgba(86, 140, 255, 255), true)),
            "light" => Some(self.theme_generate(Color::rgba(60, 120, 220, 255), false)),
            "classic" => Some(self.theme_generate_with(Color::rgba(90, 130, 200, 255), true, 0.0)),
            _ => None,
        };
        if let Some(s) = generated {
            self.theme_apply(&s);
            self.theme.theme_name = key;
            return true;
        }
        // 1.x presets (dracula, nord, monokai, gruvbox_dark): the exact 1.x colour tables.
        if let Some(preset) = theme_id_from_name(&key) {
            let mut style = self.style.clone();
            if theme_preset_colors(preset, &mut style) {
                self.theme_apply(&style);
                self.theme.theme_name = key;
                return true;
            }
        }
        if let Some(tokens) = crate::style::engine::theme_builtin_tokens(&key) {
            self.theme_apply_tokens(&tokens);
            self.theme.theme_name = key;
            return true;
        }
        false
    }

    /// Registers a named theme (names are case-insensitive).
    pub fn theme_register(&mut self, name: &str, style: &Style) { self.theme.themes.insert(to_lower(name), style.clone()); }
    pub fn theme_has(&self, name: &str) -> bool { self.theme.themes.contains_key(&to_lower(name)) }
    /// Registered theme names, sorted.
    pub fn theme_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.theme.themes.keys().cloned().collect();
        v.sort();
        v
    }
    /// Name of the theme last applied ("(custom)", "(tokens)" or a name).
    pub fn theme_current(&self) -> &str { &self.theme.theme_name }

    /// The live style as `.vss` text.
    pub fn theme_to_vss(&self) -> String {
        let mut out = String::new();
        for (i, name) in STYLE_COLOR_NAMES.iter().enumerate() {
            out.push_str("style ");
            out.push_str(name);
            out.push_str(" = ");
            out.push_str(&to_vss_color(self.style.colors.data[i]));
            out.push('\n');
        }
        let mut copy = self.style.clone();
        for (i, name) in STYLE_VAR_NAMES.iter().enumerate() {
            let var = style_var_from_index(i).expect("style var");
            if let Some(f) = copy.var_f32_mut(var) {
                out.push_str(&sprintf("var %s = %.3f\n", &[Arg::S(name), Arg::F(*f as f64)]));
            } else if let Some(v) = copy.var_vec2_mut(var) {
                out.push_str(&sprintf("var %s = %.3f, %.3f\n", &[Arg::S(name), Arg::F(v.x as f64), Arg::F(v.y as f64)]));
            }
        }
        out
    }

    /// Applies `.vss` text to the live style; true when anything was set.
    pub fn theme_from_vss(&mut self, text: &str) -> bool {
        let style = &mut self.style;
        let mut any = false;
        for raw in text.split('\n') {
            let line = trim(raw);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(eq) = line.find('=') else { continue };
            let key = trim(&line[..eq]);
            let value = trim(&line[eq + 1..]);
            if let Some(name) = key.strip_prefix("style ") {
                let name = trim(name);
                if let (Some(i), Some(col)) = (STYLE_COLOR_NAMES.iter().position(|&n| n == name), parse_vss_color(value)) {
                    style.colors.data[i] = col;
                    any = true;
                }
            } else if let Some(idx) = key.strip_prefix("color ") {
                let idx = atoi(idx);
                if idx >= 0 && (idx as usize) < STYLE_COLOR_COUNT {
                    if let Some(col) = parse_vss_color(value) {
                        style.colors.data[idx as usize] = col;
                        any = true;
                    }
                }
            } else if let Some(name) = key.strip_prefix("var ") {
                let name = trim(name);
                let Some(vi) = STYLE_VAR_NAMES.iter().position(|&n| n == name) else { continue };
                let var = style_var_from_index(vi).expect("style var");
                let Some((x, _)) = strtof(value) else { continue };
                if !x.is_finite() {
                    continue;
                }
                let mut y = x;
                if let Some(comma) = value.find(',') {
                    if let Some((p, _)) = strtof(&value[comma + 1..]) {
                        if p.is_finite() {
                            y = p;
                        }
                    }
                }
                let lim = 4096.0f32;
                if let Some(f) = style.var_f32_mut(var) {
                    *f = if var == StyleVar::Alpha { clampf(x, 0.0, 1.0) } else { clampf(x, 0.0, lim) };
                    any = true;
                } else if let Some(v) = style.var_vec2_mut(var) {
                    *v = Vec2::new(clampf(x, -lim, lim), clampf(y, -lim, lim));
                    any = true;
                }
            } else if key == "rounding" {
                let r = atof(value) as f32;
                style.window_rounding = maxf(0.0, r);
                style.frame_rounding = maxf(0.0, r - 1.0);
                style.popup_rounding = maxf(0.0, r);
                any = true;
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vss_round_trip_and_named_themes() {
        let mut ctx = Context::new();
        let gen = ctx.theme_generate_with(Color::rgb(200, 80, 40), true, 6.0);
        assert_eq!(gen.colors[StyleColor::CheckMark], Color::rgb(200, 80, 40));
        assert_eq!(gen.frame_rounding, 5.0);
        ctx.theme_apply(&gen);
        let vss = ctx.theme_to_vss();
        assert!(vss.contains("style CheckMark = #C85028FF"));
        assert!(vss.contains("var WindowPadding = "));
        let mut other = Context::new();
        assert!(other.theme_from_vss(&vss));
        assert_eq!(other.style().colors.data, ctx.style().colors.data);
        assert_eq!(other.style().frame_rounding, 5.0);
        // Hostile values are clamped / ignored.
        assert!(other.theme_from_vss("var Alpha = 7\nvar FramePadding = 1e9, -3\nstyle Nope = #FFF\ncolor 999 = #000000"));
        assert_eq!(other.style().alpha, 1.0);
        assert_eq!(other.style().frame_padding, Vec2::new(4096.0, -3.0));
        // Named themes.
        assert!(ctx.theme_apply_named("Nord"));
        assert_eq!(ctx.theme_current(), "nord");
        ctx.theme_register("Mine", &gen);
        assert!(ctx.theme_has("mine"));
        assert_eq!(ctx.theme_names(), vec!["mine".to_string()]);
        assert!(ctx.theme_apply_named("MINE"));
        assert!(!ctx.theme_apply_named("no such theme"));
        assert_eq!(parse_vss_color("#11223344"), Some(Color::rgba(0x11, 0x22, 0x33, 0x44)));
        assert_eq!(parse_vss_color("#1122"), None);
    }
}
