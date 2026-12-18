//! Themes, style stacks, fonts and colour conversions (port of
//! `src/core/vg_style.vg`, plus `style_color` from `vg_text.vg`).
//!
//! Every theme assigns every colour slot; the slots past the first 52 are
//! derived from the base palette by [`style_derive_extra_colors`]. The style
//! variable stack restores exactly what was pushed; `Alpha` also updates the
//! current window's draw list.

use crate::core::context::Context;
use crate::core::math::{clampf, maxf, minf};
use crate::core::style_types::{Style, StyleColor, StyleVar, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Vec2, Vec4};
use crate::core::window_state::{StyleVarBackup, WinIdx, WindowKind};

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color { Color::rgba(r, g, b, a) }
const fn rgb(r: u8, g: u8, b: u8) -> Color { Color::rgba(r, g, b, 255) }

fn mix(a: Color, b: Color, t: f32) -> Color {
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t + 0.5) as u8;
    Color::rgba(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), ch(a.a(), b.a()))
}

/// Fills the colours past the first 52 from the base palette (every theme calls it).
pub fn style_derive_extra_colors(s: &mut Style, light: bool) {
    use StyleColor as C;
    let c = |s: &Style, i: StyleColor| s.colors[i];
    s.colors[C::CheckboxSelectedBg] = mix(c(s, C::FrameBg), c(s, C::FrameBgActive), 0.65);
    s.colors[C::InputTextCursor] = c(s, C::Text);
    s.colors[C::TabSelectedOverline] = c(s, C::HeaderActive);
    s.colors[C::TabDimmedSelectedOverline] = c(s, C::HeaderActive).with_alpha(0);
    s.colors[C::TextLink] = c(s, C::HeaderActive).with_alpha(255);
    s.colors[C::TreeLines] = c(s, C::Border);
    s.colors[C::DragDropTargetBg] = rgba(0, 0, 0, 0);
    s.colors[C::UnsavedMarker] = c(s, C::Text);
    s.colors[C::NavCursor] = c(s, C::HeaderHovered).with_alpha(255);
    s.colors[C::NavWindowingHighlight] = if light { rgba(178, 178, 178, 178) } else { rgba(255, 255, 255, 178) };
    s.colors[C::NavWindowingDimBg] = if light { rgba(51, 51, 51, 51) } else { rgba(204, 204, 204, 51) };
}

impl Style {
    /// The dark theme (default).
    pub fn set_dark_theme(&mut self) {
        use StyleColor as C;
        let accent = rgb(76, 139, 245);
        let accent_hi = rgb(98, 158, 255);
        let accent_lo = rgb(58, 116, 220);
        let c = &mut self.colors;
        c[C::Text] = rgb(232, 234, 240); c[C::TextDisabled] = rgb(128, 132, 145);
        c[C::WindowBg] = rgba(22, 24, 30, 250); c[C::ChildBg] = rgba(0, 0, 0, 0);
        c[C::PopupBg] = rgba(28, 31, 38, 248); c[C::Border] = rgb(56, 60, 72);
        c[C::BorderShadow] = rgba(0, 0, 0, 0);
        c[C::FrameBg] = rgb(38, 42, 52); c[C::FrameBgHovered] = rgb(50, 55, 68);
        c[C::FrameBgActive] = rgb(60, 66, 82);
        c[C::TitleBg] = rgb(26, 28, 35); c[C::TitleBgActive] = rgb(34, 38, 48);
        c[C::TitleBgCollapsed] = rgba(26, 28, 35, 200); c[C::MenuBarBg] = rgb(28, 30, 38);
        c[C::ScrollbarBg] = rgba(22, 24, 30, 0); c[C::ScrollbarGrab] = rgb(62, 67, 80);
        c[C::ScrollbarGrabHovered] = rgb(80, 86, 102); c[C::ScrollbarGrabActive] = rgb(98, 104, 122);
        c[C::CheckMark] = accent_hi; c[C::SliderGrab] = accent;
        c[C::SliderGrabActive] = accent_hi;
        c[C::Button] = rgb(52, 58, 72); c[C::ButtonHovered] = accent_lo;
        c[C::ButtonActive] = accent;
        c[C::Header] = rgb(48, 54, 68); c[C::HeaderHovered] = rgba(58, 98, 170, 200);
        c[C::HeaderActive] = rgb(68, 118, 205);
        c[C::Separator] = rgb(50, 54, 66); c[C::SeparatorHovered] = accent_lo;
        c[C::SeparatorActive] = accent;
        c[C::ResizeGrip] = rgba(76, 139, 245, 40); c[C::ResizeGripHovered] = rgba(76, 139, 245, 160);
        c[C::ResizeGripActive] = rgba(76, 139, 245, 240);
        c[C::Tab] = rgb(34, 38, 48); c[C::TabHovered] = accent_lo;
        c[C::TabActive] = rgb(52, 92, 168); c[C::TabUnfocused] = rgb(30, 33, 42);
        c[C::TabUnfocusedActive] = rgb(42, 62, 104);
        c[C::DockingPreview] = rgba(76, 139, 245, 120); c[C::DockingEmptyBg] = rgb(18, 19, 24);
        c[C::PlotLines] = rgb(160, 200, 255); c[C::PlotLinesHovered] = rgb(255, 170, 90);
        c[C::PlotHistogram] = rgb(90, 170, 120); c[C::PlotHistogramHovered] = rgb(120, 210, 150);
        c[C::TableHeaderBg] = rgb(36, 40, 50); c[C::TableBorderStrong] = rgb(62, 66, 80);
        c[C::TableBorderLight] = rgb(44, 48, 58); c[C::TableRowBg] = rgba(0, 0, 0, 0);
        c[C::TableRowBgAlt] = rgba(255, 255, 255, 8);
        c[C::TextSelectedBg] = rgba(76, 139, 245, 90); c[C::DragDropTarget] = rgba(255, 200, 60, 230);
        c[C::ModalWindowDimBg] = rgba(8, 9, 12, 150);
        style_derive_extra_colors(self, false);
        const _: () = assert!(STYLE_COLOR_COUNT == 63, "update style_derive_extra_colors() when adding style colors");
    }

    /// The light theme.
    pub fn set_light_theme(&mut self) {
        use StyleColor as C;
        let accent = rgb(40, 110, 230);
        let accent_hi = rgb(60, 130, 245);
        let accent_lo = rgb(30, 95, 210);
        let c = &mut self.colors;
        c[C::Text] = rgb(24, 26, 32); c[C::TextDisabled] = rgb(140, 144, 152);
        c[C::WindowBg] = rgba(246, 247, 250, 252); c[C::ChildBg] = rgba(0, 0, 0, 0);
        c[C::PopupBg] = rgba(255, 255, 255, 250); c[C::Border] = rgb(200, 204, 214);
        c[C::BorderShadow] = rgba(0, 0, 0, 0);
        c[C::FrameBg] = rgb(230, 233, 240); c[C::FrameBgHovered] = rgb(214, 224, 244);
        c[C::FrameBgActive] = rgb(196, 212, 244);
        c[C::TitleBg] = rgb(226, 229, 236); c[C::TitleBgActive] = rgb(206, 216, 236);
        c[C::TitleBgCollapsed] = rgba(236, 238, 244, 210); c[C::MenuBarBg] = rgb(236, 238, 244);
        c[C::ScrollbarBg] = rgba(240, 242, 246, 0); c[C::ScrollbarGrab] = rgb(190, 194, 204);
        c[C::ScrollbarGrabHovered] = rgb(168, 172, 184); c[C::ScrollbarGrabActive] = rgb(146, 150, 164);
        c[C::CheckMark] = accent; c[C::SliderGrab] = accent;
        c[C::SliderGrabActive] = accent_hi;
        c[C::Button] = rgb(220, 224, 234); c[C::ButtonHovered] = rgb(186, 206, 246);
        c[C::ButtonActive] = rgb(160, 190, 246);
        c[C::Header] = rgb(218, 224, 238); c[C::HeaderHovered] = rgb(196, 212, 244);
        c[C::HeaderActive] = rgb(176, 200, 244);
        c[C::Separator] = rgb(206, 210, 220); c[C::SeparatorHovered] = accent_lo;
        c[C::SeparatorActive] = accent;
        c[C::ResizeGrip] = rgba(40, 110, 230, 40); c[C::ResizeGripHovered] = rgba(40, 110, 230, 150);
        c[C::ResizeGripActive] = rgba(40, 110, 230, 230);
        c[C::Tab] = rgb(226, 230, 238); c[C::TabHovered] = rgb(186, 206, 246);
        c[C::TabActive] = rgb(206, 220, 248); c[C::TabUnfocused] = rgb(232, 234, 240);
        c[C::TabUnfocusedActive] = rgb(214, 222, 240);
        c[C::DockingPreview] = rgba(40, 110, 230, 90); c[C::DockingEmptyBg] = rgb(226, 228, 234);
        c[C::PlotLines] = rgb(40, 90, 200); c[C::PlotLinesHovered] = rgb(230, 120, 40);
        c[C::PlotHistogram] = rgb(50, 150, 90); c[C::PlotHistogramHovered] = rgb(70, 180, 110);
        c[C::TableHeaderBg] = rgb(226, 230, 238); c[C::TableBorderStrong] = rgb(186, 190, 202);
        c[C::TableBorderLight] = rgb(214, 218, 226); c[C::TableRowBg] = rgba(0, 0, 0, 0);
        c[C::TableRowBgAlt] = rgba(0, 0, 0, 10);
        c[C::TextSelectedBg] = rgba(40, 110, 230, 70); c[C::DragDropTarget] = rgba(230, 150, 20, 230);
        c[C::ModalWindowDimBg] = rgba(30, 32, 40, 90);
        style_derive_extra_colors(self, true);
    }

    /// The classic (1.x-like) theme: dark with blue-violet accents.
    pub fn set_classic_theme(&mut self) {
        use StyleColor as C;
        self.set_dark_theme();
        let c = &mut self.colors;
        c[C::WindowBg] = rgba(0, 0, 0, 216); c[C::PopupBg] = rgba(28, 28, 36, 235);
        c[C::Border] = rgba(127, 127, 127, 128); c[C::FrameBg] = rgba(110, 110, 110, 100);
        c[C::FrameBgHovered] = rgba(120, 120, 180, 102); c[C::FrameBgActive] = rgba(105, 100, 168, 176);
        c[C::TitleBg] = rgba(69, 69, 138, 212); c[C::TitleBgActive] = rgba(82, 82, 160, 222);
        c[C::TitleBgCollapsed] = rgba(102, 102, 204, 51); c[C::MenuBarBg] = rgba(102, 102, 140, 204);
        c[C::CheckMark] = rgba(230, 230, 230, 128); c[C::SliderGrab] = rgba(255, 255, 255, 77);
        c[C::SliderGrabActive] = rgba(105, 100, 168, 153);
        c[C::Button] = rgba(89, 102, 156, 158); c[C::ButtonHovered] = rgba(102, 122, 181, 201);
        c[C::ButtonActive] = rgb(117, 138, 204);
        c[C::Header] = rgba(102, 102, 230, 115); c[C::HeaderHovered] = rgba(115, 115, 230, 204);
        c[C::HeaderActive] = rgba(135, 135, 222, 204);
        c[C::Tab] = rgba(85, 85, 174, 201); c[C::TabActive] = rgba(103, 103, 185, 214);
        style_derive_extra_colors(self, false);
    }

    /// Scales every size (padding, rounding, spacing...), truncating, e.g. for HiDPI.
    pub fn scale_all_sizes(&mut self, f: f32) {
        if f <= 0.0 { return; }
        let sc = |v: &mut f32| *v = (*v * f).trunc();
        let sv = |v: &mut Vec2| *v = Vec2::new((v.x * f).trunc(), (v.y * f).trunc());
        sv(&mut self.window_padding); sc(&mut self.window_rounding); sv(&mut self.window_min_size);
        sc(&mut self.child_rounding); sc(&mut self.popup_rounding);
        sv(&mut self.frame_padding); sc(&mut self.frame_rounding); sv(&mut self.item_spacing);
        sv(&mut self.item_inner_spacing); sv(&mut self.cell_padding);
        sc(&mut self.indent_spacing); sc(&mut self.scrollbar_size); sc(&mut self.scrollbar_rounding);
        sc(&mut self.grab_min_size); sc(&mut self.grab_rounding); sc(&mut self.tab_rounding);
        sc(&mut self.window_border_hover_padding); sv(&mut self.touch_extra_padding);
        sc(&mut self.columns_min_spacing); sc(&mut self.scrollbar_padding);
        sc(&mut self.log_slider_deadzone); sc(&mut self.image_rounding); sc(&mut self.tab_min_width_base);
        sc(&mut self.tab_min_width_shrink);
        if self.tab_close_button_min_width_selected > 0.0 && self.tab_close_button_min_width_selected < 1.0e30 {
            sc(&mut self.tab_close_button_min_width_selected);
        }
        if self.tab_close_button_min_width_unselected > 0.0 && self.tab_close_button_min_width_unselected < 1.0e30 {
            sc(&mut self.tab_close_button_min_width_unselected);
        }
        sc(&mut self.tab_bar_overline_size); sc(&mut self.tree_lines_rounding); sc(&mut self.drag_drop_target_rounding);
        sc(&mut self.drag_drop_target_padding); sc(&mut self.color_marker_size); sv(&mut self.separator_text_padding);
        sv(&mut self.display_window_padding); sv(&mut self.display_safe_area_padding); sc(&mut self.mouse_cursor_scale);
    }
}

/// RGB (0..1) to HSV (0..1).
pub fn color_convert_rgb_to_hsv(mut r: f32, mut g: f32, mut b: f32) -> (f32, f32, f32) {
    let mut k = 0.0f32;
    if g < b {
        core::mem::swap(&mut g, &mut b);
        k = -1.0;
    }
    if r < g {
        core::mem::swap(&mut r, &mut g);
        k = -2.0 / 6.0 - k;
    }
    let chroma = r - if g < b { g } else { b };
    let h = (k + (g - b) / (6.0 * chroma + 1e-20)).abs();
    let s = chroma / (r + 1e-20);
    (h, s, r)
}

/// HSV (0..1) to RGB (0..1).
pub fn color_convert_hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    if s <= 0.0 { return (v, v, v); }
    let h = (h % 1.0) / (60.0 / 360.0);
    let i = h as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// RGB (0..1, clamped) to HSL (0..1).
pub fn color_convert_rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (r, g, b) = (clampf(r, 0.0, 1.0), clampf(g, 0.0, 1.0), clampf(b, 0.0, 1.0));
    let mx = maxf(maxf(r, g), b);
    let mn = minf(minf(r, g), b);
    let d = mx - mn;
    let l = (mx + mn) * 0.5;
    if d <= 1e-6 { return (0.0, 0.0, l); }
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let mut h = if mx == r { (g - b) / d + if g < b { 6.0 } else { 0.0 } } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    h /= 6.0;
    (h, s, l)
}

/// HSL (0..1) to RGB (0..1); non-finite inputs are treated as 0.
pub fn color_convert_hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let mut h = if h.is_finite() { h } else { 0.0 };
    h -= h.floor();
    let s = clampf(if s.is_finite() { s } else { 0.0 }, 0.0, 1.0);
    let l = clampf(if l.is_finite() { l } else { 0.0 }, 0.0, 1.0);
    if s <= 0.0 { return (l, l, l); }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |mut t: f32| {
        if t < 0.0 { t += 1.0; }
        if t > 1.0 { t -= 1.0; }
        if t < 1.0 / 6.0 { return p + (q - p) * 6.0 * t; }
        if t < 0.5 { return q; }
        if t < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - t) * 6.0; }
        p
    };
    (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

/// Packed colour to floats.
pub fn color_convert_u32_to_float4(c: u32) -> Vec4 { Color(c).to_float4() }
/// Floats to a packed colour.
pub fn color_convert_float4_to_u32(v: Vec4) -> u32 { Color::from_float(v.x, v.y, v.z, v.w).0 }

impl Context {
    /// Style colour with `alpha_mul` (< 1) applied to its alpha (the internal
    /// `style_color()` every widget uses; global alpha is applied by the draw list).
    pub fn style_color(&self, idx: StyleColor, alpha_mul: f32) -> Color {
        let c = self.style.colors[idx];
        if alpha_mul < 1.0 { c.with_alpha((c.a() as f32 * clampf(alpha_mul, 0.0, 1.0)) as u8) } else { c }
    }

    /// Style colour with `alpha_mul` and the global alpha applied (`get_color_u32`).
    ///
    /// Uses `alpha_mul = 1.0`; [`get_color_u32_with`](Self::get_color_u32_with) takes every argument.
    pub fn get_color_u32(&self, idx: StyleColor) -> u32 { self.get_color_u32_with(idx, 1.0) }
    /// [`get_color_u32`](Self::get_color_u32) with every argument.
    ///
    /// Style colour with `alpha_mul` and the global alpha applied (`get_color_u32`).
    pub fn get_color_u32_with(&self, idx: StyleColor, alpha_mul: f32) -> u32 {
        let c = self.style.colors[idx];
        let a = c.a() as f32 * clampf(alpha_mul * self.style.alpha, 0.0, 1.0);
        c.with_alpha((a + 0.5) as u8).0
    }

    pub fn style_colors_dark(&mut self) { self.style.set_dark_theme(); }
    pub fn style_colors_light(&mut self) { self.style.set_light_theme(); }
    pub fn style_colors_classic(&mut self) { self.style.set_classic_theme(); }

    /// Combo that switches between the built-in Dark / Light / Classic colours
    /// (`show_style_selector`); true when the selection changed.
    pub fn show_style_selector(&mut self, label: &str) -> bool {
        const NAMES: [&str; 3] = ["Dark", "Light", "Classic"];
        let mut current = self.style_selector_index;
        if !self.combo(label, &mut current, &NAMES) {
            return false;
        }
        self.style_selector_index = current.clamp(0, 2);
        match self.style_selector_index {
            0 => self.style_colors_dark(),
            1 => self.style_colors_light(),
            _ => self.style_colors_classic(),
        }
        true
    }

    /// Combo listing the fonts of the atlas ("Name (16 px)"); picking one makes
    /// it the default font (`show_font_selector`). The pick is ignored while a
    /// font is pushed.
    pub fn show_font_selector(&mut self, label: &str) {
        use crate::core::number_format::{sprintf, Arg};
        use crate::widgets::common::cbuf_string;
        let count = self.font_atlas.font_count();
        if count == 0 {
            return;
        }
        // C++: "%.*s (%.0f px)[##font%zu]" with the name cut to 64 bytes, into char[112].
        let describe = |atlas: &crate::text::font::FontAtlas, i: usize, with_id: bool| -> String {
            let fname = crate::widgets::common::cbuf(atlas.get_font_name(i), 65);
            let px = sprintf("%.0f", &[Arg::F(atlas.get_font_size(i) as f64)]);
            let s = match (fname.is_empty(), with_id) {
                (false, true) => format!("{fname} ({px} px)##font{i}"),
                (false, false) => format!("{fname} ({px} px)"),
                (true, true) => format!("Font {i} ({px} px)##font{i}"),
                (true, false) => format!("Font {i} ({px} px)"),
            };
            cbuf_string(s, 112)
        };
        let preview = describe(&self.font_atlas, self.current_font_index, false);
        if !self.begin_combo(label, &preview) {
            return;
        }
        let mut i = 0usize;
        while i < count && i < 256 {
            let name = describe(&self.font_atlas, i, true);
            let selected = i == self.current_font_index;
            if self.selectable_with(&name, selected, crate::core::flags::SelectableFlags::NONE, Vec2::ZERO) && self.font_stack.is_empty() {
                self.current_font_index = i;
                self.update_text_scale();
            }
            i += 1;
        }
        self.end_combo();
    }

    // -----------------------------------------------------------------------
    // Style colour / variable stacks
    // -----------------------------------------------------------------------

    pub fn push_style_color(&mut self, idx: StyleColor, col: Color) {
        self.style_color_stack.push((idx, self.style.colors[idx]));
        self.style.colors[idx] = col;
    }

    /// `pop_style_color` with the default arguments.
    ///
    /// Uses `count = 1`; [`pop_style_color_with`](Self::pop_style_color_with) takes every argument.
    pub fn pop_style_color(&mut self) { self.pop_style_color_with(1) }
    /// [`pop_style_color`](Self::pop_style_color) with every argument.
    pub fn pop_style_color_with(&mut self, count: i32) {
        debug_assert!(count as usize <= self.style_color_stack.len(), "pop_style_color(): too many pops");
        for _ in 0..count {
            let Some((idx, value)) = self.style_color_stack.pop() else { break };
            self.style.colors[idx] = value;
        }
    }

    fn sync_alpha(&mut self) {
        let a = self.style.alpha;
        if let Some(wi) = self.current_window { self.win_mut(wi).draw_list.global_alpha = a; }
    }

    /// Pushes a scalar style variable (ignored for a `Vec2` one).
    pub fn push_style_var(&mut self, idx: StyleVar, val: f32) {
        let Some(p) = self.style.var_f32_mut(idx) else {
            debug_assert!(false, "push_style_var(f32) used with a Vec2 style var");
            return;
        };
        let old = *p;
        *p = val;
        self.style_var_stack.push(StyleVarBackup { var: idx, is_vec2: false, value: Vec2::new(old, 0.0) });
        if idx == StyleVar::Alpha { self.sync_alpha(); }
    }

    /// Pushes a `Vec2` style variable (ignored for a scalar one).
    pub fn push_style_var_vec2(&mut self, idx: StyleVar, val: Vec2) {
        let Some(p) = self.style.var_vec2_mut(idx) else {
            debug_assert!(false, "push_style_var(Vec2) used with a scalar style var");
            return;
        };
        let old = *p;
        *p = val;
        self.style_var_stack.push(StyleVarBackup { var: idx, is_vec2: true, value: old });
    }

    pub fn push_style_var_x(&mut self, idx: StyleVar, val: f32) {
        if let Some(p) = self.style.var_vec2_mut(idx) {
            let y = p.y;
            self.push_style_var_vec2(idx, Vec2::new(val, y));
        }
    }
    pub fn push_style_var_y(&mut self, idx: StyleVar, val: f32) {
        if let Some(p) = self.style.var_vec2_mut(idx) {
            let x = p.x;
            self.push_style_var_vec2(idx, Vec2::new(x, val));
        }
    }

    /// `pop_style_var` with the default arguments.
    ///
    /// Uses `count = 1`; [`pop_style_var_with`](Self::pop_style_var_with) takes every argument.
    pub fn pop_style_var(&mut self) { self.pop_style_var_with(1) }
    /// [`pop_style_var`](Self::pop_style_var) with every argument.
    pub fn pop_style_var_with(&mut self, count: i32) {
        debug_assert!(count as usize <= self.style_var_stack.len(), "pop_style_var(): too many pops");
        for _ in 0..count {
            let Some(b) = self.style_var_stack.pop() else { break };
            if b.is_vec2 {
                if let Some(p) = self.style.var_vec2_mut(b.var) { *p = b.value; }
            } else if let Some(p) = self.style.var_f32_mut(b.var) {
                *p = b.value.x;
                if b.var == StyleVar::Alpha { self.sync_alpha(); }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Fonts and text scale
    // -----------------------------------------------------------------------

    /// Recomputes the text scale in effect for the current window.
    pub(crate) fn update_text_scale(&mut self) {
        let w = self.current_window;
        self.update_text_scale_for(w);
    }

    /// Text scale for a window about to become current (children inherit their parents' scale).
    pub(crate) fn update_text_scale_for(&mut self, win: Option<WinIdx>) {
        let mut scale = self.style.font_scale_main * self.style.font_scale_dpi;
        let mut w = win;
        let mut depth = 0;
        while let Some(wi) = w {
            if depth >= 64 { break; }
            let ww = self.win(wi);
            scale *= ww.font_scale;
            w = if ww.kind == WindowKind::Child { ww.parent } else { None };
            depth += 1;
        }
        if self.style.font_size_base > 0.0 {
            self.font_atlas.set_render_scale(1.0);
            let native = self.font_atlas.get_font_size(self.current_font_index);
            if native > 0.0 { scale *= self.style.font_size_base / native; }
        }
        self.font_atlas.set_render_scale(scale);
        if self.font_atlas.is_built() {
            self.style.font_size = self.font_atlas.get_line_height(self.current_font_index);
            self.style.update_derived();
        }
    }

    /// Sets a window's text scale (0.1..10) and applies it when current.
    pub(crate) fn set_window_text_scale(&mut self, wi: WinIdx, scale: f32) {
        self.win_mut(wi).font_scale = if scale.is_finite() && scale > 0.0 { clampf(scale, 0.1, 10.0) } else { 1.0 };
        if Some(wi) == self.current_window { self.update_text_scale(); }
    }

    /// Switches font; `size_pixels` > 0 also sets the size (`font_size_base`).
    pub fn push_font(&mut self, font_index: usize, size_pixels: f32) {
        self.font_stack.push(self.current_font_index);
        self.font_size_stack.push(self.style.font_size_base);
        if font_index < self.font_atlas.font_count() { self.current_font_index = font_index; }
        if size_pixels.is_finite() && size_pixels > 0.0 { self.style.font_size_base = minf(size_pixels, 1024.0); }
        self.update_text_scale();
    }

    pub fn pop_font(&mut self) {
        debug_assert!(!self.font_stack.is_empty(), "pop_font(): stack underflow");
        let Some(f) = self.font_stack.pop() else { return };
        self.current_font_index = f;
        if let Some(sz) = self.font_size_stack.pop() { self.style.font_size_base = sz; }
        self.update_text_scale();
    }

    /// Line height of the font in effect.
    pub fn get_font_size(&self) -> f32 { self.style.font_size }
    /// Index of the font in effect.
    pub fn current_font(&self) -> usize { self.current_font_index }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_fill_every_slot_and_differ() {
        let mut d = Style::default();
        d.set_dark_theme();
        let mut l = Style::default();
        l.set_light_theme();
        assert_ne!(d.colors[StyleColor::Text], l.colors[StyleColor::Text]);
        assert_eq!(d.colors[StyleColor::CheckboxSelectedBg], Color::rgb(52, 58, 72));
        assert_eq!(d.colors[StyleColor::NavWindowingHighlight], Color::rgba(255, 255, 255, 178));
    }

    #[test]
    fn hsv_round_trip() {
        for &(r, g, b) in &[(1.0, 0.0, 0.0), (0.2, 0.4, 0.6), (0.5, 0.5, 0.5)] {
            let (h, s, v) = color_convert_rgb_to_hsv(r, g, b);
            let (r2, g2, b2) = color_convert_hsv_to_rgb(h, s, v);
            assert!((r - r2).abs() < 1e-5 && (g - g2).abs() < 1e-5 && (b - b2).abs() < 1e-5);
            let (h, s, l) = color_convert_rgb_to_hsl(r, g, b);
            let (r3, g3, b3) = color_convert_hsl_to_rgb(h, s, l);
            assert!((r - r3).abs() < 1e-5 && (g - g3).abs() < 1e-5 && (b - b3).abs() < 1e-5);
        }
    }

    #[test]
    fn style_var_stack_restores() {
        let mut ctx = Context::new();
        let before = ctx.style.frame_padding;
        ctx.push_style_var_vec2(StyleVar::FramePadding, Vec2::new(1.0, 2.0));
        ctx.push_style_var(StyleVar::FrameRounding, 9.0);
        assert_eq!(ctx.style.frame_padding, Vec2::new(1.0, 2.0));
        ctx.pop_style_var_with(2);
        assert_eq!(ctx.style.frame_padding, before);
        assert_eq!(ctx.style.frame_rounding, 4.0);
    }
}
