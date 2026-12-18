//! 1.x theme presets and theme files (port of `src/style/vg_theme_presets.vg`).
//!
//! The Dracula, Nord, Monokai and Gruvbox Dark colour tables are the 1.x
//! ones, colour for colour. [`Context::load_theme_from_memory`] reads the 1.x
//! `[VanGuiStyle]` / `[VanGuiColors]` INI text, so theme files written by 1.x
//! still load; every number is range checked.

use crate::core::context::Context;
use crate::core::math::clampf;
use crate::core::number_format::{sprintf, Arg, Scalar};
use crate::core::style_types::{Style, StyleColor, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Vec2, Vec4};
use crate::style::engine::ThemeTokenSet;
use crate::style::STYLE_COLOR_NAMES;

/// A theme file is a few KiB; anything larger is refused.
const TP_MAX_FILE: usize = 1 << 20;

/// The 1.x presets (`VgThemeID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeId {
    Dark,
    Light,
    Classic,
    Dracula,
    Nord,
    Monokai,
    GruvboxDark,
}

const TP_NAMES: [(ThemeId, &str); 7] = [
    (ThemeId::Dark, "dark"),
    (ThemeId::Light, "light"),
    (ThemeId::Classic, "classic"),
    (ThemeId::Dracula, "dracula"),
    (ThemeId::Nord, "nord"),
    (ThemeId::Monokai, "monokai"),
    (ThemeId::GruvboxDark, "gruvbox_dark"),
];

fn tp_hex(hex: u32, a: f32) -> Vec4 {
    Vec4::new(((hex >> 16) & 0xFF) as f32 / 255.0, ((hex >> 8) & 0xFF) as f32 / 255.0, (hex & 0xFF) as f32 / 255.0, a)
}
/// a*(1-t) + b*t per channel; alpha stays a's (as in 1.x).
fn tp_blend(a: Vec4, b: Vec4, t: f32) -> Vec4 { Vec4::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t, a.w) }
fn tp_set(style: &mut Style, idx: StyleColor, c: Vec4) { style.colors[idx] = Color::from_float(c.x, c.y, c.z, c.w); }

fn tp_preset_dracula(style: &mut Style) {
    let bg = tp_hex(0x282a36, 1.0);
    let current_line = tp_hex(0x44475a, 1.0);
    let fg = tp_hex(0xf8f8f2, 1.0);
    let comment = tp_hex(0x6272a4, 1.0);
    let cyan = tp_hex(0x8be9fd, 1.0);
    let green = tp_hex(0x50fa7b, 1.0);
    let orange = tp_hex(0xffb86c, 1.0);
    let pink = tp_hex(0xff79c6, 1.0);
    let purple = tp_hex(0xbd93f9, 1.0);
    let yellow = tp_hex(0xf1fa8c, 1.0);
    let title_bg = tp_hex(0x21222c, 1.0);
    tp_set(style, StyleColor::Text, fg);
    tp_set(style, StyleColor::TextDisabled, comment);
    tp_set(style, StyleColor::WindowBg, bg);
    tp_set(style, StyleColor::ChildBg, tp_hex(0x21222c, 1.0));
    tp_set(style, StyleColor::PopupBg, tp_hex(0x21222c, 1.0));
    tp_set(style, StyleColor::Border, current_line);
    tp_set(style, StyleColor::BorderShadow, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::FrameBg, current_line);
    tp_set(style, StyleColor::FrameBgHovered, tp_blend(current_line, purple, 0.25));
    tp_set(style, StyleColor::FrameBgActive, tp_blend(current_line, purple, 0.50));
    tp_set(style, StyleColor::TitleBg, title_bg);
    tp_set(style, StyleColor::TitleBgActive, tp_hex(0x6272a4, 1.0));
    tp_set(style, StyleColor::TitleBgCollapsed, tp_hex(0x21222c, 0.75));
    tp_set(style, StyleColor::MenuBarBg, title_bg);
    tp_set(style, StyleColor::ScrollbarBg, tp_hex(0x21222c, 0.60));
    tp_set(style, StyleColor::ScrollbarGrab, comment);
    tp_set(style, StyleColor::ScrollbarGrabHovered, purple);
    tp_set(style, StyleColor::ScrollbarGrabActive, pink);
    tp_set(style, StyleColor::CheckMark, green);
    tp_set(style, StyleColor::SliderGrab, purple);
    tp_set(style, StyleColor::SliderGrabActive, pink);
    tp_set(style, StyleColor::Button, tp_blend(current_line, purple, 0.35));
    tp_set(style, StyleColor::ButtonHovered, tp_blend(current_line, pink, 0.55));
    tp_set(style, StyleColor::ButtonActive, pink);
    tp_set(style, StyleColor::Header, tp_blend(current_line, purple, 0.30));
    tp_set(style, StyleColor::HeaderHovered, tp_blend(current_line, purple, 0.55));
    tp_set(style, StyleColor::HeaderActive, purple);
    tp_set(style, StyleColor::Separator, comment);
    tp_set(style, StyleColor::SeparatorHovered, cyan);
    tp_set(style, StyleColor::SeparatorActive, cyan);
    tp_set(style, StyleColor::ResizeGrip, tp_hex(0xbd93f9, 0.25));
    tp_set(style, StyleColor::ResizeGripHovered, tp_hex(0xbd93f9, 0.67));
    tp_set(style, StyleColor::ResizeGripActive, pink);
    tp_set(style, StyleColor::TabHovered, tp_blend(current_line, purple, 0.50));
    tp_set(style, StyleColor::Tab, tp_blend(title_bg, purple, 0.15));
    tp_set(style, StyleColor::TabActive, tp_blend(current_line, purple, 0.35));
    tp_set(style, StyleColor::TabUnfocused, tp_hex(0x21222c, 0.90));
    tp_set(style, StyleColor::TabUnfocusedActive, tp_blend(title_bg, purple, 0.20));
    tp_set(style, StyleColor::PlotLines, cyan);
    tp_set(style, StyleColor::PlotLinesHovered, yellow);
    tp_set(style, StyleColor::PlotHistogram, orange);
    tp_set(style, StyleColor::PlotHistogramHovered, yellow);
    tp_set(style, StyleColor::TableHeaderBg, title_bg);
    tp_set(style, StyleColor::TableBorderStrong, current_line);
    tp_set(style, StyleColor::TableBorderLight, tp_hex(0x44475a, 0.60));
    tp_set(style, StyleColor::TableRowBg, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::TableRowBgAlt, tp_hex(0xf8f8f2, 0.04));
    tp_set(style, StyleColor::TextSelectedBg, tp_hex(0xbd93f9, 0.35));
    tp_set(style, StyleColor::DragDropTarget, yellow);
    tp_set(style, StyleColor::ModalWindowDimBg, tp_hex(0x44475a, 0.35));
    tp_set(style, StyleColor::DockingPreview, tp_hex(0xbd93f9, 0.70));
    tp_set(style, StyleColor::DockingEmptyBg, tp_hex(0x21222c, 1.0));
    tp_set(style, StyleColor::CheckboxSelectedBg, current_line);
    tp_set(style, StyleColor::InputTextCursor, fg);
    tp_set(style, StyleColor::TabSelectedOverline, purple);
    tp_set(style, StyleColor::TabDimmedSelectedOverline, comment);
    tp_set(style, StyleColor::TextLink, cyan);
    tp_set(style, StyleColor::TreeLines, comment);
    tp_set(style, StyleColor::DragDropTargetBg, tp_hex(0xf1fa8c, 0.15));
    tp_set(style, StyleColor::UnsavedMarker, orange);
    tp_set(style, StyleColor::NavCursor, purple);
    tp_set(style, StyleColor::NavWindowingHighlight, tp_hex(0xf8f8f2, 0.70));
    tp_set(style, StyleColor::NavWindowingDimBg, tp_hex(0x44475a, 0.20));
}

fn tp_preset_nord(style: &mut Style) {
    let nord0 = tp_hex(0x2e3440, 1.0);
    let nord1 = tp_hex(0x3b4252, 1.0);
    let nord2 = tp_hex(0x434c5e, 1.0);
    let nord3 = tp_hex(0x4c566a, 1.0);
    let nord6 = tp_hex(0xeceff4, 1.0);
    let nord7 = tp_hex(0x8fbcbb, 1.0);
    let nord8 = tp_hex(0x88c0d0, 1.0);
    let nord9 = tp_hex(0x81a1c1, 1.0);
    let nord10 = tp_hex(0x5e81ac, 1.0);
    let aurora_orange = tp_hex(0xd08770, 1.0);
    let aurora_yellow = tp_hex(0xebcb8b, 1.0);
    let aurora_green = tp_hex(0xa3be8c, 1.0);
    tp_set(style, StyleColor::Text, nord6);
    tp_set(style, StyleColor::TextDisabled, nord3);
    tp_set(style, StyleColor::WindowBg, nord0);
    tp_set(style, StyleColor::ChildBg, tp_hex(0x2e3440, 0.0));
    tp_set(style, StyleColor::PopupBg, nord1);
    tp_set(style, StyleColor::Border, nord2);
    tp_set(style, StyleColor::BorderShadow, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::FrameBg, nord1);
    tp_set(style, StyleColor::FrameBgHovered, nord2);
    tp_set(style, StyleColor::FrameBgActive, nord3);
    tp_set(style, StyleColor::TitleBg, nord0);
    tp_set(style, StyleColor::TitleBgActive, nord10);
    tp_set(style, StyleColor::TitleBgCollapsed, tp_hex(0x2e3440, 0.75));
    tp_set(style, StyleColor::MenuBarBg, nord1);
    tp_set(style, StyleColor::ScrollbarBg, tp_hex(0x2e3440, 0.60));
    tp_set(style, StyleColor::ScrollbarGrab, nord3);
    tp_set(style, StyleColor::ScrollbarGrabHovered, nord9);
    tp_set(style, StyleColor::ScrollbarGrabActive, nord8);
    tp_set(style, StyleColor::CheckMark, aurora_green);
    tp_set(style, StyleColor::SliderGrab, nord9);
    tp_set(style, StyleColor::SliderGrabActive, nord8);
    tp_set(style, StyleColor::Button, nord10);
    tp_set(style, StyleColor::ButtonHovered, nord9);
    tp_set(style, StyleColor::ButtonActive, nord8);
    tp_set(style, StyleColor::Header, tp_hex(0x5e81ac, 0.31));
    tp_set(style, StyleColor::HeaderHovered, tp_hex(0x5e81ac, 0.80));
    tp_set(style, StyleColor::HeaderActive, nord10);
    tp_set(style, StyleColor::Separator, nord2);
    tp_set(style, StyleColor::SeparatorHovered, nord7);
    tp_set(style, StyleColor::SeparatorActive, nord8);
    tp_set(style, StyleColor::ResizeGrip, tp_hex(0x81a1c1, 0.20));
    tp_set(style, StyleColor::ResizeGripHovered, tp_hex(0x81a1c1, 0.67));
    tp_set(style, StyleColor::ResizeGripActive, nord8);
    tp_set(style, StyleColor::TabHovered, nord9);
    tp_set(style, StyleColor::Tab, nord1);
    tp_set(style, StyleColor::TabActive, nord10);
    tp_set(style, StyleColor::TabUnfocused, tp_hex(0x2e3440, 0.90));
    tp_set(style, StyleColor::TabUnfocusedActive, tp_hex(0x3b4252, 0.80));
    tp_set(style, StyleColor::PlotLines, nord7);
    tp_set(style, StyleColor::PlotLinesHovered, aurora_yellow);
    tp_set(style, StyleColor::PlotHistogram, aurora_orange);
    tp_set(style, StyleColor::PlotHistogramHovered, aurora_yellow);
    tp_set(style, StyleColor::TableHeaderBg, nord0);
    tp_set(style, StyleColor::TableBorderStrong, nord2);
    tp_set(style, StyleColor::TableBorderLight, tp_hex(0x434c5e, 0.60));
    tp_set(style, StyleColor::TableRowBg, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::TableRowBgAlt, tp_hex(0xeceff4, 0.04));
    tp_set(style, StyleColor::TextSelectedBg, tp_hex(0x5e81ac, 0.35));
    tp_set(style, StyleColor::DragDropTarget, aurora_yellow);
    tp_set(style, StyleColor::ModalWindowDimBg, tp_hex(0x434c5e, 0.35));
    tp_set(style, StyleColor::DockingPreview, tp_hex(0x81a1c1, 0.70));
    tp_set(style, StyleColor::DockingEmptyBg, nord0);
    tp_set(style, StyleColor::CheckboxSelectedBg, nord1);
    tp_set(style, StyleColor::InputTextCursor, nord6);
    tp_set(style, StyleColor::TabSelectedOverline, nord8);
    tp_set(style, StyleColor::TabDimmedSelectedOverline, nord3);
    tp_set(style, StyleColor::TextLink, nord8);
    tp_set(style, StyleColor::TreeLines, nord3);
    tp_set(style, StyleColor::DragDropTargetBg, tp_hex(0xebcb8b, 0.15));
    tp_set(style, StyleColor::UnsavedMarker, aurora_orange);
    tp_set(style, StyleColor::NavCursor, nord9);
    tp_set(style, StyleColor::NavWindowingHighlight, tp_hex(0xeceff4, 0.70));
    tp_set(style, StyleColor::NavWindowingDimBg, tp_hex(0x434c5e, 0.20));
}

fn tp_preset_monokai(style: &mut Style) {
    let bg = tp_hex(0x272822, 1.0);
    let bg_light = tp_hex(0x3e3d32, 1.0);
    let bg_dark = tp_hex(0x1e1f1c, 1.0);
    let fg = tp_hex(0xf8f8f2, 1.0);
    let comment = tp_hex(0x75715e, 1.0);
    let green = tp_hex(0xa6e22e, 1.0);
    let pink = tp_hex(0xf92672, 1.0);
    let cyan = tp_hex(0x66d9e8, 1.0);
    let orange = tp_hex(0xfd971f, 1.0);
    let purple = tp_hex(0xae81ff, 1.0);
    let yellow = tp_hex(0xe6db74, 1.0);
    tp_set(style, StyleColor::Text, fg);
    tp_set(style, StyleColor::TextDisabled, comment);
    tp_set(style, StyleColor::WindowBg, bg);
    tp_set(style, StyleColor::ChildBg, tp_hex(0x272822, 0.0));
    tp_set(style, StyleColor::PopupBg, bg_dark);
    tp_set(style, StyleColor::Border, bg_light);
    tp_set(style, StyleColor::BorderShadow, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::FrameBg, bg_light);
    tp_set(style, StyleColor::FrameBgHovered, tp_blend(bg_light, purple, 0.25));
    tp_set(style, StyleColor::FrameBgActive, tp_blend(bg_light, purple, 0.50));
    tp_set(style, StyleColor::TitleBg, bg_dark);
    tp_set(style, StyleColor::TitleBgActive, tp_blend(bg_dark, pink, 0.40));
    tp_set(style, StyleColor::TitleBgCollapsed, tp_hex(0x272822, 0.75));
    tp_set(style, StyleColor::MenuBarBg, bg_dark);
    tp_set(style, StyleColor::ScrollbarBg, tp_hex(0x1e1f1c, 0.60));
    tp_set(style, StyleColor::ScrollbarGrab, comment);
    tp_set(style, StyleColor::ScrollbarGrabHovered, purple);
    tp_set(style, StyleColor::ScrollbarGrabActive, pink);
    tp_set(style, StyleColor::CheckMark, green);
    tp_set(style, StyleColor::SliderGrab, purple);
    tp_set(style, StyleColor::SliderGrabActive, pink);
    tp_set(style, StyleColor::Button, tp_blend(bg_light, purple, 0.30));
    tp_set(style, StyleColor::ButtonHovered, tp_blend(bg_light, pink, 0.55));
    tp_set(style, StyleColor::ButtonActive, pink);
    tp_set(style, StyleColor::Header, tp_blend(bg_light, purple, 0.25));
    tp_set(style, StyleColor::HeaderHovered, tp_blend(bg_light, purple, 0.55));
    tp_set(style, StyleColor::HeaderActive, purple);
    tp_set(style, StyleColor::Separator, comment);
    tp_set(style, StyleColor::SeparatorHovered, cyan);
    tp_set(style, StyleColor::SeparatorActive, cyan);
    tp_set(style, StyleColor::ResizeGrip, tp_hex(0xae81ff, 0.25));
    tp_set(style, StyleColor::ResizeGripHovered, tp_hex(0xae81ff, 0.67));
    tp_set(style, StyleColor::ResizeGripActive, pink);
    tp_set(style, StyleColor::TabHovered, tp_blend(bg_light, purple, 0.50));
    tp_set(style, StyleColor::Tab, tp_blend(bg_dark, purple, 0.15));
    tp_set(style, StyleColor::TabActive, tp_blend(bg_light, purple, 0.35));
    tp_set(style, StyleColor::TabUnfocused, tp_hex(0x1e1f1c, 0.90));
    tp_set(style, StyleColor::TabUnfocusedActive, tp_blend(bg_dark, purple, 0.20));
    tp_set(style, StyleColor::PlotLines, cyan);
    tp_set(style, StyleColor::PlotLinesHovered, yellow);
    tp_set(style, StyleColor::PlotHistogram, orange);
    tp_set(style, StyleColor::PlotHistogramHovered, yellow);
    tp_set(style, StyleColor::TableHeaderBg, bg_dark);
    tp_set(style, StyleColor::TableBorderStrong, bg_light);
    tp_set(style, StyleColor::TableBorderLight, tp_hex(0x3e3d32, 0.60));
    tp_set(style, StyleColor::TableRowBg, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::TableRowBgAlt, tp_hex(0xf8f8f2, 0.04));
    tp_set(style, StyleColor::TextSelectedBg, tp_hex(0xae81ff, 0.35));
    tp_set(style, StyleColor::DragDropTarget, yellow);
    tp_set(style, StyleColor::ModalWindowDimBg, tp_hex(0x3e3d32, 0.35));
    tp_set(style, StyleColor::DockingPreview, tp_hex(0xae81ff, 0.70));
    tp_set(style, StyleColor::DockingEmptyBg, bg_dark);
    tp_set(style, StyleColor::CheckboxSelectedBg, bg_light);
    tp_set(style, StyleColor::InputTextCursor, fg);
    tp_set(style, StyleColor::TabSelectedOverline, pink);
    tp_set(style, StyleColor::TabDimmedSelectedOverline, comment);
    tp_set(style, StyleColor::TextLink, cyan);
    tp_set(style, StyleColor::TreeLines, comment);
    tp_set(style, StyleColor::DragDropTargetBg, tp_hex(0xe6db74, 0.15));
    tp_set(style, StyleColor::UnsavedMarker, orange);
    tp_set(style, StyleColor::NavCursor, purple);
    tp_set(style, StyleColor::NavWindowingHighlight, tp_hex(0xf8f8f2, 0.70));
    tp_set(style, StyleColor::NavWindowingDimBg, tp_hex(0x3e3d32, 0.20));
}

fn tp_preset_gruvbox_dark(style: &mut Style) {
    let bg0_hard = tp_hex(0x1d2021, 1.0);
    let bg0 = tp_hex(0x282828, 1.0);
    let bg0_soft = tp_hex(0x32302f, 1.0);
    let bg1 = tp_hex(0x3c3836, 1.0);
    let bg2 = tp_hex(0x504945, 1.0);
    let bg3 = tp_hex(0x665c54, 1.0);
    let fg1 = tp_hex(0xebdbb2, 1.0);
    let fg4 = tp_hex(0xa89984, 1.0);
    let bright_green = tp_hex(0xb8bb26, 1.0);
    let bright_yellow = tp_hex(0xfabd2f, 1.0);
    let bright_blue = tp_hex(0x83a598, 1.0);
    let bright_aqua = tp_hex(0x8ec07c, 1.0);
    let bright_orange = tp_hex(0xfe8019, 1.0);
    let norm_blue = tp_hex(0x458588, 1.0);
    tp_set(style, StyleColor::Text, fg1);
    tp_set(style, StyleColor::TextDisabled, fg4);
    tp_set(style, StyleColor::WindowBg, bg0);
    tp_set(style, StyleColor::ChildBg, tp_hex(0x282828, 0.0));
    tp_set(style, StyleColor::PopupBg, bg0_hard);
    tp_set(style, StyleColor::Border, bg2);
    tp_set(style, StyleColor::BorderShadow, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::FrameBg, bg1);
    tp_set(style, StyleColor::FrameBgHovered, bg2);
    tp_set(style, StyleColor::FrameBgActive, bg3);
    tp_set(style, StyleColor::TitleBg, bg0_hard);
    tp_set(style, StyleColor::TitleBgActive, norm_blue);
    tp_set(style, StyleColor::TitleBgCollapsed, tp_hex(0x1d2021, 0.75));
    tp_set(style, StyleColor::MenuBarBg, bg0_soft);
    tp_set(style, StyleColor::ScrollbarBg, tp_hex(0x1d2021, 0.60));
    tp_set(style, StyleColor::ScrollbarGrab, bg3);
    tp_set(style, StyleColor::ScrollbarGrabHovered, norm_blue);
    tp_set(style, StyleColor::ScrollbarGrabActive, bright_blue);
    tp_set(style, StyleColor::CheckMark, bright_green);
    tp_set(style, StyleColor::SliderGrab, norm_blue);
    tp_set(style, StyleColor::SliderGrabActive, bright_blue);
    tp_set(style, StyleColor::Button, tp_blend(bg1, norm_blue, 0.40));
    tp_set(style, StyleColor::ButtonHovered, norm_blue);
    tp_set(style, StyleColor::ButtonActive, bright_blue);
    tp_set(style, StyleColor::Header, tp_hex(0x458588, 0.31));
    tp_set(style, StyleColor::HeaderHovered, tp_hex(0x458588, 0.80));
    tp_set(style, StyleColor::HeaderActive, norm_blue);
    tp_set(style, StyleColor::Separator, bg3);
    tp_set(style, StyleColor::SeparatorHovered, bright_aqua);
    tp_set(style, StyleColor::SeparatorActive, bright_aqua);
    tp_set(style, StyleColor::ResizeGrip, tp_hex(0x458588, 0.20));
    tp_set(style, StyleColor::ResizeGripHovered, tp_hex(0x458588, 0.67));
    tp_set(style, StyleColor::ResizeGripActive, bright_blue);
    tp_set(style, StyleColor::TabHovered, norm_blue);
    tp_set(style, StyleColor::Tab, bg1);
    tp_set(style, StyleColor::TabActive, tp_blend(bg1, norm_blue, 0.50));
    tp_set(style, StyleColor::TabUnfocused, tp_hex(0x1d2021, 0.90));
    tp_set(style, StyleColor::TabUnfocusedActive, tp_hex(0x3c3836, 0.80));
    tp_set(style, StyleColor::PlotLines, bright_aqua);
    tp_set(style, StyleColor::PlotLinesHovered, bright_yellow);
    tp_set(style, StyleColor::PlotHistogram, bright_orange);
    tp_set(style, StyleColor::PlotHistogramHovered, bright_yellow);
    tp_set(style, StyleColor::TableHeaderBg, bg0_hard);
    tp_set(style, StyleColor::TableBorderStrong, bg2);
    tp_set(style, StyleColor::TableBorderLight, tp_hex(0x504945, 0.60));
    tp_set(style, StyleColor::TableRowBg, tp_hex(0x000000, 0.0));
    tp_set(style, StyleColor::TableRowBgAlt, tp_hex(0xfbf1c7, 0.04));
    tp_set(style, StyleColor::TextSelectedBg, tp_hex(0x458588, 0.35));
    tp_set(style, StyleColor::DragDropTarget, bright_yellow);
    tp_set(style, StyleColor::ModalWindowDimBg, tp_hex(0x504945, 0.35));
    tp_set(style, StyleColor::DockingPreview, tp_hex(0x83a598, 0.70));
    tp_set(style, StyleColor::DockingEmptyBg, bg0_hard);
    tp_set(style, StyleColor::CheckboxSelectedBg, bg1);
    tp_set(style, StyleColor::InputTextCursor, fg1);
    tp_set(style, StyleColor::TabSelectedOverline, bright_blue);
    tp_set(style, StyleColor::TabDimmedSelectedOverline, tp_hex(0x7c6f64, 1.0));
    tp_set(style, StyleColor::TextLink, bright_blue);
    tp_set(style, StyleColor::TreeLines, tp_hex(0x7c6f64, 1.0));
    tp_set(style, StyleColor::DragDropTargetBg, tp_hex(0xfabd2f, 0.15));
    tp_set(style, StyleColor::UnsavedMarker, tp_hex(0xd65d0e, 1.0));
    tp_set(style, StyleColor::NavCursor, bright_blue);
    tp_set(style, StyleColor::NavWindowingHighlight, tp_hex(0xebdbb2, 0.70));
    tp_set(style, StyleColor::NavWindowingDimBg, tp_hex(0x504945, 0.20));
}

// ---- theme file keys ------------------------------------------------------
type FloatField = fn(&mut Style) -> &mut f32;
type Vec2Field = fn(&mut Style) -> &mut Vec2;

macro_rules! fkey {
    ($k:expr, $f:ident, $lo:expr, $hi:expr) => {
        ($k, (|s: &mut Style| &mut s.$f) as FloatField, $lo, $hi)
    };
}
macro_rules! vkey {
    ($k:expr, $f:ident, $lo:expr, $hi:expr) => {
        ($k, (|s: &mut Style| &mut s.$f) as Vec2Field, $lo, $hi)
    };
}

fn tp_floats() -> [(&'static str, FloatField, f32, f32); 46] {
    [
        fkey!("Alpha", alpha, 0.0, 1.0),
        fkey!("DisabledAlpha", disabled_alpha, 0.0, 1.0),
        fkey!("WindowRounding", window_rounding, 0.0, 64.0),
        fkey!("WindowBorderSize", window_border_size, 0.0, 16.0),
        fkey!("ChildRounding", child_rounding, 0.0, 64.0),
        fkey!("ChildBorderSize", child_border_size, 0.0, 16.0),
        fkey!("PopupRounding", popup_rounding, 0.0, 64.0),
        fkey!("PopupBorderSize", popup_border_size, 0.0, 16.0),
        fkey!("FrameRounding", frame_rounding, 0.0, 64.0),
        fkey!("FrameBorderSize", frame_border_size, 0.0, 16.0),
        fkey!("IndentSpacing", indent_spacing, 0.0, 256.0),
        fkey!("ScrollbarSize", scrollbar_size, 1.0, 64.0),
        fkey!("ScrollbarRounding", scrollbar_rounding, 0.0, 64.0),
        fkey!("GrabMinSize", grab_min_size, 1.0, 64.0),
        fkey!("GrabRounding", grab_rounding, 0.0, 64.0),
        fkey!("TabRounding", tab_rounding, 0.0, 64.0),
        fkey!("TabBorderSize", tab_border_size, 0.0, 16.0),
        fkey!("DisabledAlpha", disabled_alpha, 0.0, 1.0),
        fkey!("WindowBorderHoverPadding", window_border_hover_padding, 0.0, 64.0),
        fkey!("ColumnsMinSpacing", columns_min_spacing, 0.0, 256.0),
        fkey!("ScrollbarPadding", scrollbar_padding, 0.0, 32.0),
        fkey!("LogSliderDeadzone", log_slider_deadzone, 0.0, 64.0),
        fkey!("ImageRounding", image_rounding, 0.0, 64.0),
        fkey!("ImageBorderSize", image_border_size, 0.0, 16.0),
        fkey!("TabMinWidthBase", tab_min_width_base, 1.0, 4096.0),
        fkey!("TabMinWidthShrink", tab_min_width_shrink, 1.0, 4096.0),
        fkey!("TabCloseButtonMinWidthSelected", tab_close_button_min_width_selected, -1.0, 3.0e38),
        fkey!("TabCloseButtonMinWidthUnselected", tab_close_button_min_width_unselected, -1.0, 3.0e38),
        fkey!("TabBarBorderSize", tab_bar_border_size, 0.0, 16.0),
        fkey!("TabBarOverlineSize", tab_bar_overline_size, 0.0, 16.0),
        fkey!("TableAngledHeadersAngle", table_angled_headers_angle, -0.8726646, 0.8726646),
        fkey!("TreeLinesSize", tree_lines_size, 0.0, 16.0),
        fkey!("TreeLinesRounding", tree_lines_rounding, 0.0, 64.0),
        fkey!("DragDropTargetRounding", drag_drop_target_rounding, -1.0, 64.0),
        fkey!("DragDropTargetBorderSize", drag_drop_target_border_size, 0.0, 16.0),
        fkey!("DragDropTargetPadding", drag_drop_target_padding, 0.0, 64.0),
        fkey!("ColorMarkerSize", color_marker_size, 0.0, 32.0),
        fkey!("InputTextCursorSize", input_text_cursor_size, 1.0, 16.0),
        fkey!("SeparatorSize", separator_size, 1.0, 16.0),
        fkey!("SeparatorTextBorderSize", separator_text_border_size, 0.0, 16.0),
        fkey!("MouseCursorScale", mouse_cursor_scale, 0.1, 16.0),
        fkey!("CurveTessellationTol", curve_tessellation_tol, 0.1, 10.0),
        fkey!("CircleTessellationMaxError", circle_tessellation_max_error, 0.1, 5.0),
        fkey!("HoverStationaryDelay", hover_stationary_delay, 0.0, 10.0),
        fkey!("HoverDelayShort", hover_delay_short, 0.0, 10.0),
        fkey!("HoverDelayNormal", hover_delay_normal, 0.0, 10.0),
    ]
}

fn tp_vec2s() -> [(&'static str, Vec2Field, f32, f32); 15] {
    [
        vkey!("WindowPadding", window_padding, 0.0, 256.0),
        vkey!("WindowMinSize", window_min_size, 1.0, 4096.0),
        vkey!("WindowTitleAlign", window_title_align, 0.0, 1.0),
        vkey!("ButtonTextAlign", button_text_align, 0.0, 1.0),
        vkey!("SelectableTextAlign", selectable_text_align, 0.0, 1.0),
        vkey!("FramePadding", frame_padding, 0.0, 256.0),
        vkey!("ItemSpacing", item_spacing, 0.0, 256.0),
        vkey!("ItemInnerSpacing", item_inner_spacing, 0.0, 256.0),
        vkey!("CellPadding", cell_padding, 0.0, 256.0),
        vkey!("TouchExtraPadding", touch_extra_padding, 0.0, 64.0),
        vkey!("TableAngledHeadersTextAlign", table_angled_headers_text_align, 0.0, 1.0),
        vkey!("SeparatorTextAlign", separator_text_align, 0.0, 1.0),
        vkey!("SeparatorTextPadding", separator_text_padding, 0.0, 256.0),
        vkey!("DisplayWindowPadding", display_window_padding, 0.0, 4096.0),
        vkey!("DisplaySafeAreaPadding", display_safe_area_padding, 0.0, 4096.0),
    ]
}

/// 1.x colour names that were renamed in 2.0.
const TP_ALIASES: [(&str, StyleColor); 3] =
    [("TabSelected", StyleColor::TabActive), ("TabDimmed", StyleColor::TabUnfocused), ("TabDimmedSelected", StyleColor::TabUnfocusedActive)];

fn tp_trim(s: &str) -> &str { s.trim_matches([' ', '\t', '\r', '\n']) }

/// Up to `max` comma-separated floats; a value that is not a finite number stops the parse.
fn tp_parse_floats(mut text: &str, out: &mut [f32], max: usize) -> usize {
    let mut n = 0;
    while n < max && !text.is_empty() {
        let comma = text.find(',');
        let part = tp_trim(&text[..comma.unwrap_or(text.len())]);
        // from_chars semantics: a numeric prefix of the trimmed part.
        let Some(value) = f32::from_chars(part) else { break };
        if !value.is_finite() {
            break;
        }
        out[n] = value;
        n += 1;
        let Some(c) = comma else { break };
        text = &text[c + 1..];
    }
    n
}

fn tp_color_index(key: &str) -> Option<StyleColor> {
    if let Some(i) = STYLE_COLOR_NAMES.iter().position(|&n| n == key) {
        return StyleColor::from_index(i);
    }
    TP_ALIASES.iter().find(|a| a.0 == key).map(|a| a.1)
}

/// Writes a preset's colours into `style`; false for dark / light / classic
/// (those are the `style_colors_*` functions).
pub fn theme_preset_colors(theme: ThemeId, style: &mut Style) -> bool {
    match theme {
        ThemeId::Dracula => tp_preset_dracula(style),
        ThemeId::Nord => tp_preset_nord(style),
        ThemeId::Monokai => tp_preset_monokai(style),
        ThemeId::GruvboxDark => tp_preset_gruvbox_dark(style),
        ThemeId::Dark | ThemeId::Light | ThemeId::Classic => return false,
    }
    true
}

/// The preset with this name ("dark", "light", "classic", "dracula", "nord", "monokai", "gruvbox_dark").
pub fn theme_id_from_name(name: &str) -> Option<ThemeId> { TP_NAMES.iter().find(|e| e.1 == name).map(|e| e.0) }

pub fn get_theme_name(theme: ThemeId) -> &'static str { TP_NAMES.iter().find(|e| e.0 == theme).map_or("unknown", |e| e.1) }

impl Context {
    /// Applies a preset's colours (sizes are left alone).
    pub fn load_theme(&mut self, theme: ThemeId) {
        match theme {
            ThemeId::Light => self.style_colors_light(),
            ThemeId::Classic => self.style_colors_classic(),
            ThemeId::Dark => self.style_colors_dark(),
            _ => {
                let _ = theme_preset_colors(theme, &mut self.style);
            }
        }
        self.theme.theme_name = get_theme_name(theme).to_owned();
        self.theme.engine.transition_active = false;
        self.theme.engine.tokens_set = false;
    }

    /// By preset name; an unknown name loads dark and returns false (as in 1.x).
    pub fn load_theme_named(&mut self, name: &str) -> bool {
        let id = theme_id_from_name(name);
        self.load_theme(id.unwrap_or(ThemeId::Dark));
        id.is_some()
    }

    /// The builtin token set of a preset (dark for an unknown one).
    pub fn get_builtin_token_set(&self, theme: ThemeId) -> ThemeTokenSet {
        crate::style::engine::theme_builtin_tokens(get_theme_name(theme))
            .unwrap_or_else(|| crate::style::engine::theme_builtin_tokens("dark").expect("builtin dark"))
    }

    /// Animates to a preset's colours.
    ///
    /// Uses `duration_ms = 300.0`; [`transition_to_theme_with`](Self::transition_to_theme_with) takes every argument.
    pub fn transition_to_theme(&mut self, theme: ThemeId) { self.transition_to_theme_with(theme, 300.0) }
    /// [`transition_to_theme`](Self::transition_to_theme) with every argument.
    ///
    /// Animates to a preset's colours.
    pub fn transition_to_theme_with(&mut self, theme: ThemeId, duration_ms: f32) {
        let mut target = self.style.clone();
        if !theme_preset_colors(theme, &mut target) {
            // dark / light / classic: the colours the style functions produce.
            let saved = self.style.clone();
            match theme {
                ThemeId::Light => self.style_colors_light(),
                ThemeId::Classic => self.style_colors_classic(),
                _ => self.style_colors_dark(),
            }
            target = core::mem::replace(&mut self.style, saved);
        }
        self.theme_transition_to_style_with(&target, duration_ms);
    }

    /// The 1.x theme text (`[VanGuiStyle]` sizes, `[VanGuiColors]` colours).
    pub fn save_theme_to_memory(&self) -> String {
        let mut style = self.style.clone();
        let mut out = String::with_capacity(4096);
        out.push_str("[VanGuiStyle]\n");
        for (k, f, _, _) in tp_floats() {
            out.push_str(&sprintf("%s=%f\n", &[Arg::S(k), Arg::F(*f(&mut style) as f64)]));
        }
        for (k, f, _, _) in tp_vec2s() {
            let v = *f(&mut style);
            out.push_str(&sprintf("%s=%f,%f\n", &[Arg::S(k), Arg::F(v.x as f64), Arg::F(v.y as f64)]));
        }
        out.push_str("\n[VanGuiColors]\n");
        for (i, name) in STYLE_COLOR_NAMES.iter().enumerate() {
            let c = style.colors.data[i].to_float4();
            out.push_str(&sprintf("%s=%f,%f,%f,%f\n", &[Arg::S(name), Arg::F(c.x as f64), Arg::F(c.y as f64), Arg::F(c.z as f64), Arg::F(c.w as f64)]));
        }
        out
    }

    /// Reads 1.x theme text: unknown keys are ignored, every value is clamped,
    /// input over 1 MiB is refused. False when the text has neither section.
    pub fn load_theme_from_memory(&mut self, data: &str) -> bool {
        if data.len() > TP_MAX_FILE {
            return false;
        }
        #[derive(PartialEq)]
        enum Section {
            None,
            Style,
            Colors,
        }
        let mut style = self.style.clone(); // applied only when something valid was read
        let mut section = Section::None;
        let mut saw_section = false;
        let mut applied = 0;
        let floats = tp_floats();
        let vec2s = tp_vec2s();
        for raw in data.split(['\r', '\n']) {
            let line = tp_trim(raw);
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                section = match line {
                    "[VanGuiStyle]" => Section::Style,
                    "[VanGuiColors]" => Section::Colors,
                    _ => Section::None,
                };
                saw_section |= section != Section::None;
                continue;
            }
            if section == Section::None {
                continue;
            }
            let Some(eq) = line.find('=') else { continue };
            if eq == 0 {
                continue;
            }
            let key = tp_trim(&line[..eq]);
            let val = tp_trim(&line[eq + 1..]);
            let mut v = [0.0f32; 4];
            if section == Section::Style {
                let n = tp_parse_floats(val, &mut v, 2);
                for (k, f, lo, hi) in &floats {
                    if n >= 1 && key == *k {
                        *f(&mut style) = clampf(v[0], *lo, *hi);
                        applied += 1;
                    }
                }
                for (k, f, lo, hi) in &vec2s {
                    if n >= 2 && key == *k {
                        *f(&mut style) = Vec2::new(clampf(v[0], *lo, *hi), clampf(v[1], *lo, *hi));
                        applied += 1;
                    }
                }
            } else if tp_parse_floats(val, &mut v, 4) == 4 {
                if let Some(idx) = tp_color_index(key) {
                    style.colors[idx] =
                        Color::from_float(clampf(v[0], 0.0, 1.0), clampf(v[1], 0.0, 1.0), clampf(v[2], 0.0, 1.0), clampf(v[3], 0.0, 1.0));
                    applied += 1;
                }
            }
        }
        if !saw_section {
            return false;
        }
        if applied > 0 {
            style.update_derived();
            self.style = style;
            self.theme.theme_name = "(custom)".into();
            self.theme.engine.transition_active = false;
            self.theme.engine.tokens_set = false;
        }
        true
    }

    pub fn save_theme_to_file(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        std::fs::write(path, self.save_theme_to_memory())
    }

    /// Reads a 1.x theme file (at most 1 MiB).
    pub fn load_theme_from_file(&mut self, path: impl AsRef<std::path::Path>) -> bool {
        match crate::style::read_text_limited(path.as_ref(), TP_MAX_FILE) {
            Some(text) => self.load_theme_from_memory(&text),
            None => false,
        }
    }
}

const _: () = assert!(STYLE_COLOR_COUNT == 63);
