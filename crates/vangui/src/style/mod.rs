//! Style system: theme generator, named themes and `.vss` files
//! ([`theme`]), the 1.x presets and theme files ([`presets`]), semantic
//! tokens, transitions and CSS-like style sheets ([`engine`]) and the theme
//! editor window ([`editor`]).

pub mod editor;
pub mod engine;
pub mod presets;
pub mod theme;

use std::collections::HashMap;

use crate::core::style_types::{Style, StyleVar, STYLE_COLOR_COUNT, STYLE_VAR_COUNT};

/// Name of every style colour, in `StyleColor` order (`get_style_color_name`).
pub const STYLE_COLOR_NAMES: [&str; STYLE_COLOR_COUNT] = [
    "Text", "TextDisabled", "WindowBg", "ChildBg", "PopupBg", "Border", "BorderShadow", "FrameBg",
    "FrameBgHovered", "FrameBgActive", "TitleBg", "TitleBgActive", "TitleBgCollapsed", "MenuBarBg",
    "ScrollbarBg", "ScrollbarGrab", "ScrollbarGrabHovered", "ScrollbarGrabActive", "CheckMark",
    "SliderGrab", "SliderGrabActive", "Button", "ButtonHovered", "ButtonActive", "Header",
    "HeaderHovered", "HeaderActive", "Separator", "SeparatorHovered", "SeparatorActive", "ResizeGrip",
    "ResizeGripHovered", "ResizeGripActive", "Tab", "TabHovered", "TabActive", "TabUnfocused",
    "TabUnfocusedActive", "DockingPreview", "DockingEmptyBg", "PlotLines", "PlotLinesHovered",
    "PlotHistogram", "PlotHistogramHovered", "TableHeaderBg", "TableBorderStrong", "TableBorderLight",
    "TableRowBg", "TableRowBgAlt", "TextSelectedBg", "DragDropTarget", "ModalWindowDimBg",
    "CheckboxSelectedBg", "InputTextCursor", "TabSelectedOverline", "TabDimmedSelectedOverline", "TextLink",
    "TreeLines", "DragDropTargetBg", "UnsavedMarker", "NavCursor", "NavWindowingHighlight", "NavWindowingDimBg",
];

/// The name of a style colour (`get_style_color_name`).
pub fn get_style_color_name(c: crate::core::style_types::StyleColor) -> &'static str { STYLE_COLOR_NAMES[c as usize] }

/// Name of every style variable, in `StyleVar` order (the `.vss` names).
pub const STYLE_VAR_NAMES: [&str; STYLE_VAR_COUNT] = [
    "Alpha", "WindowRounding", "WindowBorderSize", "ChildRounding", "ChildBorderSize", "PopupRounding",
    "PopupBorderSize", "FrameRounding", "FrameBorderSize", "IndentSpacing", "ScrollbarSize", "ScrollbarRounding",
    "GrabMinSize", "GrabRounding", "TabRounding", "TabBorderSize", "FontSize", "DisabledAlpha", "ScrollbarPadding",
    "ImageRounding", "ImageBorderSize", "TabMinWidthBase", "TabMinWidthShrink", "TabBarBorderSize",
    "TabBarOverlineSize", "TableAngledHeadersAngle", "TreeLinesSize", "TreeLinesRounding", "DragDropTargetRounding",
    "SeparatorSize", "SeparatorTextBorderSize", "InputTextCursorSize", "WindowPadding", "WindowMinSize",
    "WindowTitleAlign", "FramePadding", "ItemSpacing", "ItemInnerSpacing", "CellPadding", "ButtonTextAlign",
    "SelectableTextAlign", "TableAngledHeadersTextAlign", "SeparatorTextAlign", "SeparatorTextPadding",
];

/// Every style variable, in order.
pub fn style_var_from_index(i: usize) -> Option<StyleVar> {
    use StyleVar::*;
    const ALL: [StyleVar; STYLE_VAR_COUNT] = [
        Alpha, WindowRounding, WindowBorderSize, ChildRounding, ChildBorderSize, PopupRounding, PopupBorderSize,
        FrameRounding, FrameBorderSize, IndentSpacing, ScrollbarSize, ScrollbarRounding, GrabMinSize, GrabRounding,
        TabRounding, TabBorderSize, FontSize, DisabledAlpha, ScrollbarPadding, ImageRounding, ImageBorderSize,
        TabMinWidthBase, TabMinWidthShrink, TabBarBorderSize, TabBarOverlineSize, TableAngledHeadersAngle,
        TreeLinesSize, TreeLinesRounding, DragDropTargetRounding, SeparatorSize, SeparatorTextBorderSize,
        InputTextCursorSize, WindowPadding, WindowMinSize, WindowTitleAlign, FramePadding, ItemSpacing,
        ItemInnerSpacing, CellPadding, ButtonTextAlign, SelectableTextAlign, TableAngledHeadersTextAlign,
        SeparatorTextAlign, SeparatorTextPadding,
    ];
    ALL.get(i).copied()
}

/// Per-context theme state (the theme part of `VgEnhancementState`).
#[derive(Debug, Default)]
pub(crate) struct ThemeState {
    /// Registered themes, keyed by lower-case name.
    pub themes: HashMap<String, Style>,
    pub theme_name: String,
    pub engine: engine::ThemeEngineState,
    // Theme editor
    pub editor_ready: bool,
    pub editor_accent: [f32; 3],
    pub editor_dark: bool,
    pub editor_rounding: f32,
    pub preset: String,
    pub status: String,
}

impl ThemeState {
    pub fn new() -> ThemeState {
        ThemeState {
            editor_accent: [0.34, 0.55, 1.0],
            editor_dark: true,
            editor_rounding: 4.0,
            preset: "custom".into(),
            ..Default::default()
        }
    }
}

/// `string_to_lower` (ASCII).
pub(crate) fn to_lower(s: &str) -> String { s.to_ascii_lowercase() }

/// `string_trim`: spaces, tabs, CR, LF, VT, FF.
pub(crate) fn trim(s: &str) -> &str { s.trim_matches([' ', '\t', '\r', '\n', '\u{0B}', '\u{0C}']) }

/// A text file of at most `limit` bytes (lossy UTF-8).
pub(crate) fn read_text_limited(path: &std::path::Path, limit: usize) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > limit as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > limit {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Modification time of a file as a number (0 when it cannot be read).
pub(crate) fn file_mtime(path: &str) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64)
}
