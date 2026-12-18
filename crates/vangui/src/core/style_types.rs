//! Style types (port of `include/vangui/core/vg_style_types.h`).
//!
//! [`StyleColor`] and [`StyleVar`] index the colour table and the pushable
//! style variables; [`Style`] holds every size, behaviour setting and colour
//! with the C++ defaults. Colour lookups are bounds-safe.

use super::types::{Color, Vec2};

/// Style colour slots (same order and values as `VgStyleColor`).
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum StyleColor {
    Text, TextDisabled, WindowBg, ChildBg, PopupBg, Border, BorderShadow,
    FrameBg, FrameBgHovered, FrameBgActive,
    TitleBg, TitleBgActive, TitleBgCollapsed, MenuBarBg,
    ScrollbarBg, ScrollbarGrab, ScrollbarGrabHovered, ScrollbarGrabActive,
    CheckMark, SliderGrab, SliderGrabActive,
    Button, ButtonHovered, ButtonActive,
    Header, HeaderHovered, HeaderActive,
    Separator, SeparatorHovered, SeparatorActive,
    ResizeGrip, ResizeGripHovered, ResizeGripActive,
    Tab, TabHovered, TabActive, TabUnfocused, TabUnfocusedActive,
    DockingPreview, DockingEmptyBg,
    PlotLines, PlotLinesHovered, PlotHistogram, PlotHistogramHovered,
    TableHeaderBg, TableBorderStrong, TableBorderLight, TableRowBg, TableRowBgAlt,
    TextSelectedBg, DragDropTarget, ModalWindowDimBg,
    CheckboxSelectedBg, InputTextCursor, TabSelectedOverline, TabDimmedSelectedOverline,
    TextLink, TreeLines, DragDropTargetBg, UnsavedMarker, NavCursor,
    NavWindowingHighlight, NavWindowingDimBg,
}

/// Number of style colours.
pub const STYLE_COLOR_COUNT: usize = 63;

impl StyleColor {
    pub const TAB_SELECTED: StyleColor = StyleColor::TabActive;
    pub const TAB_DIMMED: StyleColor = StyleColor::TabUnfocused;
    pub const TAB_DIMMED_SELECTED: StyleColor = StyleColor::TabUnfocusedActive;
    #[inline]
    pub const fn index(self) -> usize { self as usize }
    /// The colour with this index, if any.
    pub fn from_index(i: usize) -> Option<StyleColor> {
        if i < STYLE_COLOR_COUNT {
            // SAFETY: repr(u8), variants 0..STYLE_COLOR_COUNT without gaps.
            Some(unsafe { core::mem::transmute::<u8, StyleColor>(i as u8) })
        } else {
            None
        }
    }
}

const _: () = assert!(StyleColor::NavWindowingDimBg as usize + 1 == STYLE_COLOR_COUNT);

/// Cardinal direction (arrows, title-bar button side, colour-button side).
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Dir {
    #[default]
    None = 0,
    Left = 1,
    Right = 2,
    Up = 3,
    Down = 4,
}

/// Pushable style variables (same order as `VgStyleVar`). The first group is
/// scalar, the second `Vec2`.
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum StyleVar {
    Alpha, WindowRounding, WindowBorderSize, ChildRounding, ChildBorderSize,
    PopupRounding, PopupBorderSize, FrameRounding, FrameBorderSize, IndentSpacing,
    ScrollbarSize, ScrollbarRounding, GrabMinSize, GrabRounding, TabRounding, TabBorderSize,
    FontSize, DisabledAlpha, ScrollbarPadding, ImageRounding, ImageBorderSize,
    TabMinWidthBase, TabMinWidthShrink, TabBarBorderSize, TabBarOverlineSize,
    TableAngledHeadersAngle, TreeLinesSize, TreeLinesRounding, DragDropTargetRounding,
    SeparatorSize, SeparatorTextBorderSize, InputTextCursorSize,
    // Vec2 vars
    WindowPadding, WindowMinSize, WindowTitleAlign, FramePadding, ItemSpacing,
    ItemInnerSpacing, CellPadding, ButtonTextAlign, SelectableTextAlign,
    TableAngledHeadersTextAlign, SeparatorTextAlign, SeparatorTextPadding,
}

/// Number of style variables.
pub const STYLE_VAR_COUNT: usize = 44;

impl StyleVar {
    /// True for the `Vec2` variables.
    #[inline]
    pub const fn is_vec2(self) -> bool { (self as u8) >= (StyleVar::WindowPadding as u8) }
}

const _: () = assert!(StyleVar::SeparatorTextPadding as usize + 1 == STYLE_VAR_COUNT);

/// The colour table, indexable by [`StyleColor`] (always in range).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StyleColorTable {
    pub data: [Color; STYLE_COLOR_COUNT],
}

impl Default for StyleColorTable {
    fn default() -> Self { StyleColorTable { data: [Color::WHITE; STYLE_COLOR_COUNT] } }
}

impl core::ops::Index<StyleColor> for StyleColorTable {
    type Output = Color;
    fn index(&self, c: StyleColor) -> &Color { &self.data[c.index()] }
}
impl core::ops::IndexMut<StyleColor> for StyleColorTable {
    fn index_mut(&mut self, c: StyleColor) -> &mut Color { &mut self.data[c.index()] }
}

/// Sizes, behaviour settings and colours (`VgStyle`). Defaults match C++.
#[derive(Clone, Debug)]
pub struct Style {
    // Sizing
    pub alpha: f32,
    pub disabled_alpha: f32,
    pub window_padding: Vec2,
    pub window_rounding: f32,
    pub window_border_size: f32,
    pub window_min_size: Vec2,
    pub window_title_align: Vec2,
    pub button_text_align: Vec2,
    pub selectable_text_align: Vec2,
    pub child_rounding: f32,
    pub child_border_size: f32,
    pub popup_rounding: f32,
    pub popup_border_size: f32,
    pub frame_padding: Vec2,
    pub frame_rounding: f32,
    pub frame_border_size: f32,
    pub item_spacing: Vec2,
    pub item_inner_spacing: Vec2,
    pub cell_padding: Vec2,
    pub indent_spacing: f32,
    pub scrollbar_size: f32,
    pub scrollbar_rounding: f32,
    pub grab_min_size: f32,
    pub grab_rounding: f32,
    pub tab_rounding: f32,
    pub tab_border_size: f32,
    pub window_border_hover_padding: f32,
    pub window_menu_button_position: Dir,
    pub touch_extra_padding: Vec2,
    pub columns_min_spacing: f32,
    pub scrollbar_padding: f32,
    pub log_slider_deadzone: f32,
    pub image_rounding: f32,
    pub image_border_size: f32,
    pub tab_min_width_base: f32,
    pub tab_min_width_shrink: f32,
    pub tab_close_button_min_width_selected: f32,
    pub tab_close_button_min_width_unselected: f32,
    pub tab_bar_border_size: f32,
    pub tab_bar_overline_size: f32,
    pub table_angled_headers_angle: f32,
    pub table_angled_headers_text_align: Vec2,
    pub tree_lines_flags: u32,
    pub tree_lines_size: f32,
    pub tree_lines_rounding: f32,
    pub drag_drop_target_rounding: f32,
    pub drag_drop_target_border_size: f32,
    pub drag_drop_target_padding: f32,
    pub color_marker_size: f32,
    pub color_button_position: Dir,
    pub input_text_cursor_size: f32,
    pub separator_size: f32,
    pub separator_text_border_size: f32,
    pub separator_text_align: Vec2,
    pub separator_text_padding: Vec2,
    pub display_window_padding: Vec2,
    pub display_safe_area_padding: Vec2,
    pub mouse_cursor_scale: f32,
    pub anti_aliased_lines: bool,
    pub anti_aliased_lines_use_tex: bool,
    pub anti_aliased_fill: bool,
    pub curve_tessellation_tol: f32,
    pub circle_tessellation_max_error: f32,
    // Behaviour
    pub hover_stationary_delay: f32,
    pub hover_delay_short: f32,
    pub hover_delay_normal: f32,
    pub hover_flags_for_tooltip_mouse: u32,
    pub hover_flags_for_tooltip_nav: u32,
    // Font scaling: size = font_size_base * font_scale_main * font_scale_dpi.
    pub font_size_base: f32,
    pub font_scale_main: f32,
    pub font_scale_dpi: f32,
    // Font & frame
    pub font_size: f32,
    pub frame_height: f32,
    // Colours
    pub colors: StyleColorTable,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            alpha: 1.0,
            disabled_alpha: 0.6,
            window_padding: Vec2::new(8.0, 8.0),
            window_rounding: 6.0,
            window_border_size: 1.0,
            window_min_size: Vec2::new(32.0, 32.0),
            window_title_align: Vec2::new(0.0, 0.5),
            button_text_align: Vec2::new(0.5, 0.5),
            selectable_text_align: Vec2::new(0.0, 0.0),
            child_rounding: 0.0,
            child_border_size: 1.0,
            popup_rounding: 4.0,
            popup_border_size: 1.0,
            frame_padding: Vec2::new(4.0, 3.0),
            frame_rounding: 4.0,
            frame_border_size: 0.0,
            item_spacing: Vec2::new(8.0, 4.0),
            item_inner_spacing: Vec2::new(4.0, 4.0),
            cell_padding: Vec2::new(4.0, 2.0),
            indent_spacing: 21.0,
            scrollbar_size: 14.0,
            scrollbar_rounding: 9.0,
            grab_min_size: 12.0,
            grab_rounding: 4.0,
            tab_rounding: 4.0,
            tab_border_size: 0.0,
            window_border_hover_padding: 4.0,
            window_menu_button_position: Dir::Left,
            touch_extra_padding: Vec2::new(0.0, 0.0),
            columns_min_spacing: 6.0,
            scrollbar_padding: 2.0,
            log_slider_deadzone: 4.0,
            image_rounding: 0.0,
            image_border_size: 0.0,
            tab_min_width_base: 1.0,
            tab_min_width_shrink: 80.0,
            tab_close_button_min_width_selected: -1.0,
            tab_close_button_min_width_unselected: 0.0,
            tab_bar_border_size: 1.0,
            tab_bar_overline_size: 1.0,
            table_angled_headers_angle: 0.610_865_2,
            table_angled_headers_text_align: Vec2::new(0.5, 0.0),
            tree_lines_flags: 0,
            tree_lines_size: 1.0,
            tree_lines_rounding: 0.0,
            drag_drop_target_rounding: 0.0,
            drag_drop_target_border_size: 2.0,
            drag_drop_target_padding: 3.0,
            color_marker_size: 3.0,
            color_button_position: Dir::Right,
            input_text_cursor_size: 1.0,
            separator_size: 1.0,
            separator_text_border_size: 3.0,
            separator_text_align: Vec2::new(0.0, 0.5),
            separator_text_padding: Vec2::new(20.0, 3.0),
            display_window_padding: Vec2::new(19.0, 19.0),
            display_safe_area_padding: Vec2::new(3.0, 3.0),
            mouse_cursor_scale: 1.0,
            anti_aliased_lines: true,
            anti_aliased_lines_use_tex: true,
            anti_aliased_fill: true,
            curve_tessellation_tol: 1.25,
            circle_tessellation_max_error: 0.30,
            hover_stationary_delay: 0.15,
            hover_delay_short: 0.15,
            hover_delay_normal: 0.40,
            hover_flags_for_tooltip_mouse: 0,
            hover_flags_for_tooltip_nav: 0,
            font_size_base: 0.0,
            font_scale_main: 1.0,
            font_scale_dpi: 1.0,
            font_size: 14.0,
            frame_height: 0.0,
            colors: StyleColorTable::default(),
        }
    }
}

impl Style {
    /// Recomputes `frame_height` (call after changing `font_size` or `frame_padding`).
    #[inline]
    pub fn update_derived(&mut self) { self.frame_height = self.font_size + self.frame_padding.y * 2.0; }

    /// Address of a scalar style variable (`None` for a `Vec2` one).
    pub fn var_f32_mut(&mut self, v: StyleVar) -> Option<&mut f32> {
        use StyleVar::*;
        Some(match v {
            Alpha => &mut self.alpha,
            WindowRounding => &mut self.window_rounding,
            WindowBorderSize => &mut self.window_border_size,
            ChildRounding => &mut self.child_rounding,
            ChildBorderSize => &mut self.child_border_size,
            PopupRounding => &mut self.popup_rounding,
            PopupBorderSize => &mut self.popup_border_size,
            FrameRounding => &mut self.frame_rounding,
            FrameBorderSize => &mut self.frame_border_size,
            IndentSpacing => &mut self.indent_spacing,
            ScrollbarSize => &mut self.scrollbar_size,
            ScrollbarRounding => &mut self.scrollbar_rounding,
            GrabMinSize => &mut self.grab_min_size,
            GrabRounding => &mut self.grab_rounding,
            TabRounding => &mut self.tab_rounding,
            TabBorderSize => &mut self.tab_border_size,
            FontSize => &mut self.font_size,
            DisabledAlpha => &mut self.disabled_alpha,
            ScrollbarPadding => &mut self.scrollbar_padding,
            ImageRounding => &mut self.image_rounding,
            ImageBorderSize => &mut self.image_border_size,
            TabMinWidthBase => &mut self.tab_min_width_base,
            TabMinWidthShrink => &mut self.tab_min_width_shrink,
            TabBarBorderSize => &mut self.tab_bar_border_size,
            TabBarOverlineSize => &mut self.tab_bar_overline_size,
            TableAngledHeadersAngle => &mut self.table_angled_headers_angle,
            TreeLinesSize => &mut self.tree_lines_size,
            TreeLinesRounding => &mut self.tree_lines_rounding,
            DragDropTargetRounding => &mut self.drag_drop_target_rounding,
            SeparatorSize => &mut self.separator_size,
            SeparatorTextBorderSize => &mut self.separator_text_border_size,
            InputTextCursorSize => &mut self.input_text_cursor_size,
            _ => return None,
        })
    }

    /// Address of a `Vec2` style variable (`None` for a scalar one).
    pub fn var_vec2_mut(&mut self, v: StyleVar) -> Option<&mut Vec2> {
        use StyleVar::*;
        Some(match v {
            WindowPadding => &mut self.window_padding,
            WindowMinSize => &mut self.window_min_size,
            WindowTitleAlign => &mut self.window_title_align,
            FramePadding => &mut self.frame_padding,
            ItemSpacing => &mut self.item_spacing,
            ItemInnerSpacing => &mut self.item_inner_spacing,
            CellPadding => &mut self.cell_padding,
            ButtonTextAlign => &mut self.button_text_align,
            SelectableTextAlign => &mut self.selectable_text_align,
            TableAngledHeadersTextAlign => &mut self.table_angled_headers_text_align,
            SeparatorTextAlign => &mut self.separator_text_align,
            SeparatorTextPadding => &mut self.separator_text_padding,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_match_cpp() {
        assert_eq!(StyleColor::ModalWindowDimBg as usize, 51);
        assert_eq!(StyleColor::CheckboxSelectedBg as usize, 52);
        assert_eq!(StyleVar::WindowPadding as usize, 32);
        assert!(StyleVar::SeparatorTextPadding.is_vec2());
        assert!(!StyleVar::InputTextCursorSize.is_vec2());
    }

    #[test]
    fn every_var_has_storage() {
        let mut s = Style::default();
        for i in 0..STYLE_VAR_COUNT {
            // SAFETY: repr(u8), variants 0..STYLE_VAR_COUNT without gaps.
            let v: StyleVar = unsafe { core::mem::transmute(i as u8) };
            assert_eq!(s.var_f32_mut(v).is_some(), !v.is_vec2(), "{v:?}");
            assert_eq!(s.var_vec2_mut(v).is_some(), v.is_vec2(), "{v:?}");
        }
    }
}
