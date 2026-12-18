//! Theme engine: semantic tokens, transitions, scopes, hot reload and
//! CSS-like style sheets (port of `src/style/vg_theme_engine.vg`).
//!
//! Twelve token colours (background, surface, border, primary, secondary,
//! text, dim text, error, warning, success, info, overlay) drive every style
//! colour. Theme changes can animate (colours blend in OKLab; roundings,
//! borders and paddings morph); transitions advance in `new_frame()`.
//!
//! Style sheets:
//!
//! ```text
//! :root   { --accent: #5E81AC; primary: var(--accent); rounding: 6px; }
//! Window  { background: #2E3440; padding: 10px 8px; border-radius: 8px; }
//! Button:hover, Header:hover { background: lighten($accent, 10%); }
//! .danger Button { background: #BF616A; color: #FFFFFF; }
//! ```
//!
//! Values: `#RGB/#RGBA/#RRGGBB/#RRGGBBAA`, `rgb()/rgba()`, `$name` or
//! `var(--name)`, `lighten()/darken()/alpha()/mix()`, numbers with `px` or `%`,
//! two numbers for paddings / spacings. `:root` declares variables and tokens;
//! unscoped widget rules apply on load; `.class` rules apply inside
//! `push_style_sheet_scope(".class")`. Unknown selectors and properties are
//! ignored so sheets stay forward compatible; errors name the line.

use std::collections::HashMap;

use crate::core::context::Context;
use crate::core::math::{clampf, maxf, minf};
use crate::core::number_format::strtof;
use crate::core::style::style_derive_extra_colors;
use crate::core::style_types::{Style, StyleColor, StyleVar, STYLE_COLOR_COUNT, STYLE_VAR_COUNT};
use crate::core::types::{Color, Vec2};
use crate::style::{file_mtime, read_text_limited, style_var_from_index, trim};

const MAX_TOKEN_STACK: usize = 64;
const MAX_SCOPE_STACK: usize = 64;
const MAX_SHEET_BYTES: usize = 1 << 20;
const MAX_SHEET_VARS: usize = 256;
const MAX_SHEET_DECLS: usize = 4096;

/// The semantic colours (`VgThemeToken`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ThemeToken {
    Background,
    Surface,
    Border,
    Primary,
    Secondary,
    TextPrimary,
    TextDim,
    Error,
    Warning,
    Success,
    Info,
    Overlay,
}

/// Number of tokens.
pub const THEME_TOKEN_COUNT: usize = 12;

/// One colour per token (`VgThemeTokenSet`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThemeTokenSet {
    pub colors: [Color; THEME_TOKEN_COUNT],
}

impl core::ops::Index<ThemeToken> for ThemeTokenSet {
    type Output = Color;
    fn index(&self, t: ThemeToken) -> &Color { &self.colors[t as usize % THEME_TOKEN_COUNT] }
}
impl core::ops::IndexMut<ThemeToken> for ThemeTokenSet {
    fn index_mut(&mut self, t: ThemeToken) -> &mut Color { &mut self.colors[t as usize % THEME_TOKEN_COUNT] }
}

/// One style-sheet declaration resolved to a style colour or variable (`VgSheetDecl`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetDecl {
    is_color: bool,
    /// StyleColor or StyleVar index.
    index: u8,
    color: Color,
    value: Vec2,
}

#[derive(Clone, Copy, Debug, Default)]
struct TokenFrame {
    colors: i32,
    saved: ThemeTokenSet,
}

#[derive(Clone, Copy, Debug, Default)]
struct ScopeFrame {
    colors: i32,
    vars: i32,
}

/// Theme engine state of a context (`VgThemeEngineState`).
#[derive(Debug)]
pub(crate) struct ThemeEngineState {
    pub tokens: ThemeTokenSet,
    pub tokens_set: bool,
    pub transition_active: bool,
    transition_from: Style,
    transition_to: Style,
    transition_elapsed: f32,
    transition_duration: f32,
    transition_frame: u64,
    token_stack: Vec<TokenFrame>,
    sheet_scopes: HashMap<String, Vec<SheetDecl>>,
    scope_stack: Vec<ScopeFrame>,
    theme_watch_path: String,
    sheet_watch_path: String,
    theme_watch_mtime: i64,
    sheet_watch_mtime: i64,
}

impl Default for ThemeEngineState {
    fn default() -> Self {
        ThemeEngineState {
            tokens: ThemeTokenSet::default(),
            tokens_set: false,
            transition_active: false,
            transition_from: Style::default(),
            transition_to: Style::default(),
            transition_elapsed: 0.0,
            transition_duration: 0.0,
            transition_frame: u64::MAX,
            token_stack: Vec::new(),
            sheet_scopes: HashMap::new(),
            scope_stack: Vec::new(),
            theme_watch_path: String::new(),
            sheet_watch_path: String::new(),
            theme_watch_mtime: 0,
            sheet_watch_mtime: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Colour helpers (float RGBA, OKLab, HSL)
// ---------------------------------------------------------------------------
#[derive(Clone, Copy)]
struct F4 {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

fn to_f4(c: Color) -> F4 { F4 { r: c.r() as f32 / 255.0, g: c.g() as f32 / 255.0, b: c.b() as f32 / 255.0, a: c.a() as f32 / 255.0 } }
fn to_u8(v: f32) -> u8 {
    if v.is_nan() || v <= 0.0 {
        return 0; // also NaN
    }
    (minf(v, 1.0) * 255.0 + 0.5) as u8
}
fn from_f4(c: F4) -> Color { Color::rgba(to_u8(c.r), to_u8(c.g), to_u8(c.b), to_u8(c.a)) }
fn clamp01(v: f32) -> f32 { if v > 0.0 { if v < 1.0 { v } else { 1.0 } } else { 0.0 } }

fn lerp(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (to_f4(a), to_f4(b));
    from_f4(F4 { r: x.r + (y.r - x.r) * t, g: x.g + (y.g - x.g) * t, b: x.b + (y.b - x.b) * t, a: x.a + (y.a - x.a) * t })
}
/// + lightens, - darkens (1.x Lighten / Darken).
fn shade(c: Color, amount: f32) -> Color {
    let x = to_f4(c);
    from_f4(F4 { r: clamp01(x.r + amount), g: clamp01(x.g + amount), b: clamp01(x.b + amount), a: x.a })
}
fn with_alpha(c: Color, a: f32) -> Color { Color::rgba(c.r(), c.g(), c.b(), to_u8(a)) }

fn srgb_to_linear(c: f32) -> f32 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }
fn linear_to_srgb(c: f32) -> f32 {
    let c = clamp01(c);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[derive(Clone, Copy)]
struct Lab {
    l: f32,
    a: f32,
    b: f32,
    alpha: f32,
}

fn to_oklab(c: Color) -> Lab {
    let f = to_f4(c);
    let (r, g, b) = (srgb_to_linear(f.r), srgb_to_linear(f.g), srgb_to_linear(f.b));
    // Same literals as the C++ (each rounds to the same f32).
    #[allow(clippy::excessive_precision)]
    let (l, m, s) = (
        (0.4122214708f32 * r + 0.5363325363f32 * g + 0.0514459929f32 * b).cbrt(),
        (0.2119034982f32 * r + 0.6806995451f32 * g + 0.1073969566f32 * b).cbrt(),
        (0.0883024619f32 * r + 0.2817188376f32 * g + 0.6299787005f32 * b).cbrt(),
    );
    #[allow(clippy::excessive_precision)]
    let lab = Lab {
        l: 0.2104542553f32 * l + 0.7936177850f32 * m - 0.0040720468f32 * s,
        a: 1.9779984951f32 * l - 2.4285922050f32 * m + 0.4505937099f32 * s,
        b: 0.0259040371f32 * l + 0.7827717662f32 * m - 0.8086757660f32 * s,
        alpha: f.a,
    };
    lab
}

#[allow(clippy::excessive_precision)]
fn from_oklab(c: Lab) -> Color {
    let l = c.l + 0.3963377774f32 * c.a + 0.2158037573f32 * c.b;
    let m = c.l - 0.1055613458f32 * c.a - 0.0638541728f32 * c.b;
    let s = c.l - 0.0894841775f32 * c.a - 1.2914855480f32 * c.b;
    let (l3, m3, s3) = (l * l * l, m * m * m, s * s * s);
    from_f4(F4 {
        r: linear_to_srgb(4.0767416621f32 * l3 - 3.3077115913f32 * m3 + 0.2309699292f32 * s3),
        g: linear_to_srgb(-1.2684380046f32 * l3 + 2.6097574011f32 * m3 - 0.3413193965f32 * s3),
        b: linear_to_srgb(-0.0041960863f32 * l3 - 0.7034186147f32 * m3 + 1.7076147010f32 * s3),
        a: c.alpha,
    })
}

/// Perceptual colour blend (OKLab).
pub fn mix_oklab(a: Color, b: Color, t: f32) -> Color {
    if a == b {
        return a;
    }
    let (x, y) = (to_oklab(a), to_oklab(b));
    from_oklab(Lab { l: x.l + (y.l - x.l) * t, a: x.a + (y.a - x.a) * t, b: x.b + (y.b - x.b) * t, alpha: x.alpha + (y.alpha - x.alpha) * t })
}

fn rgb_to_hsl(c: F4) -> (f32, f32, f32) {
    let mx = maxf(maxf(c.r, c.g), c.b);
    let mn = minf(minf(c.r, c.g), c.b);
    let l = (mx + mn) * 0.5;
    let d = mx - mn;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == c.r {
        (c.g - c.b) / d + if c.g < c.b { 6.0 } else { 0.0 }
    } else if mx == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    (h / 6.0, s, l)
}
fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}
fn hsl(h: f32, s: f32, l: f32, a: f32) -> Color {
    if s < 1e-6 {
        return from_f4(F4 { r: l, g: l, b: l, a });
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    from_f4(F4 { r: hue_to_rgb(p, q, h + 1.0 / 3.0), g: hue_to_rgb(p, q, h), b: hue_to_rgb(p, q, h - 1.0 / 3.0), a })
}
fn with_lightness(c: Color, l: f32) -> Color {
    let f = to_f4(c);
    let (h, s, _) = rgb_to_hsl(f);
    hsl(h, s, clamp01(l), f.a)
}
fn rgbf(r: f32, g: f32, b: f32, a: f32) -> Color { from_f4(F4 { r, g, b, a }) }

// ---------------------------------------------------------------------------
// Builtin token sets (values from 1.x GetBuiltinTokenSet)
// ---------------------------------------------------------------------------
type Rgba = [f32; 4];
const BUILTINS: [(&str, [Rgba; 12]); 7] = [
    ("dark", [[0.06, 0.06, 0.06, 1.0], [0.14, 0.14, 0.14, 1.0], [0.43, 0.43, 0.50, 0.50], [0.26, 0.59, 0.98, 1.0],
              [0.26, 0.59, 0.98, 0.67], [1.0, 1.0, 1.0, 1.0], [0.50, 0.50, 0.50, 1.0], [0.90, 0.20, 0.20, 1.0],
              [1.00, 0.70, 0.10, 1.0], [0.20, 0.80, 0.40, 1.0], [0.30, 0.80, 0.90, 1.0], [0.0, 0.0, 0.0, 1.0]]),
    ("light", [[0.94, 0.94, 0.94, 1.0], [1.0, 1.0, 1.0, 1.0], [0.60, 0.60, 0.60, 0.60], [0.26, 0.59, 0.98, 1.0],
               [0.26, 0.59, 0.98, 0.67], [0.0, 0.0, 0.0, 1.0], [0.60, 0.60, 0.60, 1.0], [0.85, 0.15, 0.15, 1.0],
               [0.90, 0.60, 0.05, 1.0], [0.10, 0.70, 0.30, 1.0], [0.10, 0.60, 0.80, 1.0], [0.20, 0.20, 0.20, 1.0]]),
    ("classic", [[0.20, 0.20, 0.20, 1.0], [0.29, 0.29, 0.29, 1.0], [0.50, 0.50, 0.50, 0.50], [0.40, 0.40, 0.80, 1.0],
                 [0.40, 0.40, 0.80, 0.67], [0.90, 0.90, 0.90, 1.0], [0.60, 0.60, 0.60, 1.0], [0.90, 0.20, 0.20, 1.0],
                 [1.00, 0.70, 0.10, 1.0], [0.20, 0.80, 0.40, 1.0], [0.30, 0.80, 0.90, 1.0], [0.0, 0.0, 0.0, 1.0]]),
    ("dracula", [[0.157, 0.165, 0.212, 1.0], [0.267, 0.278, 0.353, 1.0], [0.384, 0.447, 0.643, 0.50],
                 [0.741, 0.576, 0.976, 1.0], [1.000, 0.475, 0.776, 1.0], [0.973, 0.973, 0.949, 1.0],
                 [0.384, 0.447, 0.643, 1.0], [1.000, 0.333, 0.333, 1.0], [1.000, 0.722, 0.424, 1.0],
                 [0.314, 0.980, 0.482, 1.0], [0.545, 0.914, 0.992, 1.0], [0.0, 0.0, 0.0, 0.60]]),
    ("nord", [[0.180, 0.204, 0.251, 1.0], [0.231, 0.259, 0.322, 1.0], [0.263, 0.298, 0.369, 0.60],
              [0.369, 0.506, 0.675, 1.0], [0.506, 0.631, 0.757, 1.0], [0.925, 0.937, 0.957, 1.0],
              [0.298, 0.337, 0.416, 1.0], [0.749, 0.380, 0.416, 1.0], [0.816, 0.529, 0.439, 1.0],
              [0.639, 0.745, 0.549, 1.0], [0.533, 0.753, 0.816, 1.0], [0.263, 0.298, 0.369, 1.0]]),
    ("monokai", [[0.153, 0.157, 0.133, 1.0], [0.243, 0.239, 0.196, 1.0], [0.459, 0.443, 0.369, 0.60],
                 [0.682, 0.506, 1.000, 1.0], [0.976, 0.149, 0.447, 1.0], [0.973, 0.973, 0.949, 1.0],
                 [0.459, 0.443, 0.369, 1.0], [0.976, 0.149, 0.447, 1.0], [0.992, 0.592, 0.122, 1.0],
                 [0.651, 0.886, 0.180, 1.0], [0.400, 0.851, 0.910, 1.0], [0.243, 0.239, 0.196, 1.0]]),
    ("gruvbox_dark", [[0.157, 0.157, 0.157, 1.0], [0.235, 0.220, 0.212, 1.0], [0.314, 0.286, 0.271, 0.60],
                      [0.271, 0.522, 0.533, 1.0], [0.514, 0.647, 0.596, 1.0], [0.922, 0.859, 0.698, 1.0],
                      [0.659, 0.600, 0.518, 1.0], [0.984, 0.286, 0.204, 1.0], [0.980, 0.741, 0.184, 1.0],
                      [0.722, 0.733, 0.149, 1.0], [0.557, 0.753, 0.486, 1.0], [0.314, 0.286, 0.271, 1.0]]),
];

/// Case-insensitive, '-' = '_'.
fn equal_ci(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes().zip(b.bytes()).all(|(x, y)| {
            let n = |c: u8| if c == b'-' { b'_' } else { c.to_ascii_lowercase() };
            n(x) == n(y)
        })
}

/// A builtin token set by name: dark, light, classic, dracula, nord, monokai, gruvbox_dark.
pub fn theme_builtin_tokens(name: &str) -> Option<ThemeTokenSet> {
    let (_, c) = BUILTINS.iter().find(|b| equal_ci(name, b.0))?;
    let mut out = ThemeTokenSet::default();
    for (i, v) in c.iter().enumerate() {
        out.colors[i] = rgbf(v[0], v[1], v[2], v[3]);
    }
    Some(out)
}

pub fn theme_builtin_names() -> Vec<String> { BUILTINS.iter().map(|b| b.0.to_owned()).collect() }

/// A coherent token set from one accent colour (1.x GenerateTheme).
pub fn theme_generate_tokens(accent: Color, dark: bool) -> ThemeTokenSet {
    use ThemeToken as T;
    let (h, _s, l) = rgb_to_hsl(to_f4(accent));
    let mut t = ThemeTokenSet::default();
    let ink = if dark { rgbf(0.92, 0.93, 0.95, 1.0) } else { rgbf(0.10, 0.11, 0.13, 1.0) };
    let tint = hsl(h, 0.18, if dark { 0.10 } else { 0.96 }, 1.0);
    t[T::Background] = tint;
    t[T::Surface] = hsl(h, 0.14, if dark { 0.14 } else { 0.99 }, 1.0);
    t[T::Border] = hsl(h, 0.16, if dark { 0.28 } else { 0.80 }, 1.0);
    t[T::Primary] = accent;
    t[T::Secondary] = with_lightness(accent, if dark { l + 0.12 } else { l - 0.10 });
    t[T::TextPrimary] = ink;
    t[T::TextDim] = lerp(ink, tint, 0.55);
    t[T::Error] = rgbf(0.91, 0.30, 0.24, 1.0);
    t[T::Warning] = rgbf(0.98, 0.74, 0.02, 1.0);
    t[T::Success] = rgbf(0.20, 0.66, 0.33, 1.0);
    t[T::Info] = with_lightness(accent, 0.55);
    t[T::Overlay] = rgbf(0.0, 0.0, 0.0, if dark { 0.55 } else { 0.35 });
    t
}

/// Every style colour from the tokens.
fn derive(t: &ThemeTokenSet, s: &mut Style) {
    use StyleColor as C;
    use ThemeToken as T;
    let (bg, surf, border, prim) = (t[T::Background], t[T::Surface], t[T::Border], t[T::Primary]);
    let (sec, text, dim, warn, overlay) = (t[T::Secondary], t[T::TextPrimary], t[T::TextDim], t[T::Warning], t[T::Overlay]);
    let c = &mut s.colors;
    c[C::Text] = text;
    c[C::TextDisabled] = dim;
    c[C::TextSelectedBg] = with_alpha(prim, 0.35);
    c[C::WindowBg] = bg;
    c[C::ChildBg] = shade(surf, -0.04);
    c[C::PopupBg] = shade(surf, 0.04);
    c[C::Border] = border;
    c[C::BorderShadow] = with_alpha(border, 0.08);
    c[C::FrameBg] = lerp(bg, surf, 0.6);
    c[C::FrameBgHovered] = lerp(surf, sec, 0.3);
    c[C::FrameBgActive] = lerp(surf, prim, 0.4);
    c[C::TitleBg] = shade(bg, -0.15);
    c[C::TitleBgActive] = lerp(bg, prim, 0.25);
    c[C::TitleBgCollapsed] = with_alpha(bg, 0.75);
    c[C::MenuBarBg] = shade(bg, -0.15);
    c[C::ScrollbarBg] = bg;
    c[C::ScrollbarGrab] = border;
    c[C::ScrollbarGrabHovered] = sec;
    c[C::ScrollbarGrabActive] = prim;
    c[C::CheckMark] = prim;
    c[C::SliderGrab] = prim;
    c[C::SliderGrabActive] = shade(prim, 0.15);
    c[C::Button] = lerp(surf, prim, 0.35);
    c[C::ButtonHovered] = lerp(surf, sec, 0.5);
    c[C::ButtonActive] = prim;
    c[C::Header] = lerp(surf, prim, 0.2);
    c[C::HeaderHovered] = lerp(surf, sec, 0.35);
    c[C::HeaderActive] = lerp(surf, prim, 0.45);
    c[C::Separator] = border;
    c[C::SeparatorHovered] = sec;
    c[C::SeparatorActive] = prim;
    c[C::ResizeGrip] = with_alpha(border, 0.2);
    c[C::ResizeGripHovered] = sec;
    c[C::ResizeGripActive] = prim;
    c[C::Tab] = lerp(bg, surf, 0.5);
    c[C::TabHovered] = sec;
    c[C::TabActive] = prim;
    c[C::TabUnfocused] = shade(lerp(bg, surf, 0.5), -0.08);
    c[C::TabUnfocusedActive] = shade(lerp(bg, surf, 0.5), -0.04);
    c[C::DockingPreview] = with_alpha(prim, 0.7);
    c[C::DockingEmptyBg] = bg;
    c[C::PlotLines] = sec;
    c[C::PlotLinesHovered] = prim;
    c[C::PlotHistogram] = lerp(prim, sec, 0.5);
    c[C::PlotHistogramHovered] = prim;
    c[C::TableHeaderBg] = shade(surf, -0.1);
    c[C::TableBorderStrong] = border;
    c[C::TableBorderLight] = with_alpha(border, 0.5);
    c[C::TableRowBg] = with_alpha(bg, 0.0);
    c[C::TableRowBgAlt] = with_alpha(surf, 0.15);
    c[C::DragDropTarget] = warn;
    c[C::ModalWindowDimBg] = with_alpha(overlay, 0.35);
    style_derive_extra_colors(s, bg.r() as u32 + bg.g() as u32 + bg.b() as u32 > 384);
    let c = &mut s.colors;
    c[C::TextLink] = prim;
    c[C::NavCursor] = prim;
    c[C::TabSelectedOverline] = prim;
    c[C::UnsavedMarker] = warn;
}

/// The style colours `token` drives (the ones that change when it changes).
fn driven_colors(base: &ThemeTokenSet, token: ThemeToken) -> Vec<StyleColor> {
    let mut a = Style::default();
    let mut b = Style::default();
    let mut other = *base;
    let c = base[token];
    other[token] = Color::rgba(255 - c.r(), c.g() ^ 0x80, 255 - c.b(), if c.a() > 127 { 64 } else { 255 });
    derive(base, &mut a);
    derive(&other, &mut b);
    (0..STYLE_COLOR_COUNT).filter(|&i| a.colors.data[i] != b.colors.data[i]).filter_map(StyleColor::from_index).collect()
}

fn write_decl(s: &mut Style, d: &SheetDecl) {
    if d.is_color {
        if (d.index as usize) < STYLE_COLOR_COUNT {
            s.colors.data[d.index as usize] = d.color;
        }
        return;
    }
    let Some(var) = style_var_from_index(d.index as usize) else { return };
    let lim = 4096.0;
    if let Some(f) = s.var_f32_mut(var) {
        *f = if var == StyleVar::Alpha { clamp01(d.value.x) } else { clampf(d.value.x, 0.0, lim) };
    } else if let Some(v) = s.var_vec2_mut(var) {
        *v = Vec2::new(clampf(d.value.x, -lim, lim), clampf(d.value.y, -lim, lim));
    }
}

// ---------------------------------------------------------------------------
// Style-sheet parser
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum ValueKind {
    #[default]
    None,
    Color,
    Number,
}

#[derive(Clone, Copy, Debug, Default)]
struct Value {
    kind: ValueKind,
    color: Color,
    n: [f32; 2],
    /// Numbers given (1 or 2).
    count: i32,
    percent: bool,
}

use StyleColor as TC;
const COLOR_TARGETS: &[(&str, &str, &str, StyleColor)] = &[
    ("Window", "", "background", TC::WindowBg), ("Window", "", "border", TC::Border),
    ("Window", "", "color", TC::Text), ("Window", "", "shadow", TC::BorderShadow),
    ("Child", "", "background", TC::ChildBg), ("Child", "", "border", TC::Border),
    ("Popup", "", "background", TC::PopupBg), ("Popup", "", "border", TC::Border),
    ("Frame", "", "background", TC::FrameBg), ("Frame", "hover", "background", TC::FrameBgHovered),
    ("Frame", "active", "background", TC::FrameBgActive), ("Frame", "", "color", TC::Text),
    ("Button", "", "background", TC::Button), ("Button", "hover", "background", TC::ButtonHovered),
    ("Button", "active", "background", TC::ButtonActive), ("Button", "", "color", TC::Text),
    ("Header", "", "background", TC::Header), ("Header", "hover", "background", TC::HeaderHovered),
    ("Header", "active", "background", TC::HeaderActive), ("Header", "", "color", TC::Text),
    ("Tab", "", "background", TC::Tab), ("Tab", "hover", "background", TC::TabHovered),
    ("Tab", "active", "background", TC::TabActive), ("Tab", "unfocused", "background", TC::TabUnfocused),
    ("Tab", "unfocused-active", "background", TC::TabUnfocusedActive),
    ("Title", "", "background", TC::TitleBg), ("Title", "active", "background", TC::TitleBgActive),
    ("Title", "collapsed", "background", TC::TitleBgCollapsed),
    ("MenuBar", "", "background", TC::MenuBarBg),
    ("Scrollbar", "", "background", TC::ScrollbarBg), ("Scrollbar", "", "color", TC::ScrollbarGrab),
    ("Scrollbar", "hover", "color", TC::ScrollbarGrabHovered), ("Scrollbar", "active", "color", TC::ScrollbarGrabActive),
    ("Slider", "", "color", TC::SliderGrab), ("Slider", "active", "color", TC::SliderGrabActive),
    ("Slider", "", "background", TC::SliderGrab), ("Slider", "active", "background", TC::SliderGrabActive),
    ("Checkbox", "", "color", TC::CheckMark), ("Checkbox", "", "background", TC::FrameBg),
    ("Separator", "", "color", TC::Separator), ("Separator", "hover", "color", TC::SeparatorHovered),
    ("Separator", "active", "color", TC::SeparatorActive),
    ("Grip", "", "color", TC::ResizeGrip), ("Grip", "hover", "color", TC::ResizeGripHovered),
    ("Grip", "active", "color", TC::ResizeGripActive),
    ("Text", "", "color", TC::Text), ("Text", "disabled", "color", TC::TextDisabled),
    ("Text", "", "selection", TC::TextSelectedBg),
    ("Table", "", "header", TC::TableHeaderBg), ("Table", "", "border", TC::TableBorderStrong),
    ("Table", "", "border-light", TC::TableBorderLight), ("Table", "", "row", TC::TableRowBg),
    ("Table", "", "row-alt", TC::TableRowBgAlt),
    ("Plot", "", "color", TC::PlotLines), ("Plot", "hover", "color", TC::PlotLinesHovered),
    ("Plot", "", "histogram", TC::PlotHistogram), ("Plot", "hover", "histogram", TC::PlotHistogramHovered),
    ("Modal", "", "background", TC::ModalWindowDimBg),
    ("Docking", "", "preview", TC::DockingPreview), ("Docking", "", "background", TC::DockingEmptyBg),
    ("DragDrop", "", "color", TC::DragDropTarget),
];

use StyleVar as SV;
const VAR_TARGETS: &[(&str, &str, StyleVar)] = &[
    ("Window", "rounding", SV::WindowRounding), ("Window", "padding", SV::WindowPadding),
    ("Window", "border-width", SV::WindowBorderSize), ("Window", "min-size", SV::WindowMinSize),
    ("Window", "title-align", SV::WindowTitleAlign), ("Window", "alpha", SV::Alpha),
    ("Child", "rounding", SV::ChildRounding), ("Child", "border-width", SV::ChildBorderSize),
    ("Popup", "rounding", SV::PopupRounding), ("Popup", "border-width", SV::PopupBorderSize),
    ("Frame", "rounding", SV::FrameRounding), ("Frame", "padding", SV::FramePadding),
    ("Frame", "border-width", SV::FrameBorderSize),
    ("Button", "rounding", SV::FrameRounding), ("Button", "padding", SV::FramePadding),
    ("Button", "border-width", SV::FrameBorderSize), ("Button", "text-align", SV::ButtonTextAlign),
    ("Tab", "rounding", SV::TabRounding), ("Tab", "border-width", SV::TabBorderSize),
    ("Slider", "rounding", SV::GrabRounding), ("Slider", "min-size", SV::GrabMinSize),
    ("Scrollbar", "rounding", SV::ScrollbarRounding), ("Scrollbar", "size", SV::ScrollbarSize),
    ("Table", "padding", SV::CellPadding),
    ("Item", "spacing", SV::ItemSpacing), ("Item", "inner-spacing", SV::ItemInnerSpacing),
    ("Item", "indent", SV::IndentSpacing), ("Selectable", "text-align", SV::SelectableTextAlign),
];

const ROOT_VARS: &[(&str, StyleVar)] = &[
    ("alpha", SV::Alpha), ("window-rounding", SV::WindowRounding), ("window-border-size", SV::WindowBorderSize),
    ("child-rounding", SV::ChildRounding), ("child-border-size", SV::ChildBorderSize), ("popup-rounding", SV::PopupRounding),
    ("popup-border-size", SV::PopupBorderSize), ("frame-rounding", SV::FrameRounding), ("frame-border-size", SV::FrameBorderSize),
    ("indent-spacing", SV::IndentSpacing), ("scrollbar-size", SV::ScrollbarSize), ("scrollbar-rounding", SV::ScrollbarRounding),
    ("grab-min-size", SV::GrabMinSize), ("grab-rounding", SV::GrabRounding), ("tab-rounding", SV::TabRounding),
    ("tab-border-size", SV::TabBorderSize), ("window-padding", SV::WindowPadding), ("window-min-size", SV::WindowMinSize),
    ("window-title-align", SV::WindowTitleAlign), ("frame-padding", SV::FramePadding), ("item-spacing", SV::ItemSpacing),
    ("item-inner-spacing", SV::ItemInnerSpacing), ("cell-padding", SV::CellPadding), ("button-text-align", SV::ButtonTextAlign),
    ("selectable-text-align", SV::SelectableTextAlign),
];

use ThemeToken as Tok;
const TOKEN_NAMES: &[(&str, ThemeToken)] = &[
    ("background", Tok::Background), ("surface", Tok::Surface), ("border", Tok::Border), ("primary", Tok::Primary),
    ("secondary", Tok::Secondary), ("text", Tok::TextPrimary), ("text-primary", Tok::TextPrimary),
    ("text-dim", Tok::TextDim), ("error", Tok::Error), ("warning", Tok::Warning), ("success", Tok::Success),
    ("info", Tok::Info), ("overlay", Tok::Overlay),
];

fn canonical_prop(p: &str) -> &str {
    match p {
        "background-color" | "bg" => "background",
        "border-color" => "border",
        "border-radius" | "radius" => "rounding",
        "border-size" => "border-width",
        "text-color" => "color",
        _ => p,
    }
}

#[derive(Default)]
struct ParsedSheet {
    tokens: ThemeTokenSet,
    has_token: [bool; THEME_TOKEN_COUNT],
    global: Vec<SheetDecl>,
    scopes: HashMap<String, Vec<SheetDecl>>,
    decl_count: usize,
}

/// The first `n` bytes of `s` (cut back to a character boundary).
fn truncate_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut end = n;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn ident_char(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'_' || c == b'-' }
fn hexv(c: u8) -> Option<u8> { (c as char).to_digit(16).map(|d| d as u8) }
fn fraction(v: &Value) -> f32 { if v.percent { v.n[0] / 100.0 } else { v.n[0] } }
fn skip_spaces(t: &[u8], k: &mut usize) {
    while *k < t.len() && matches!(t[*k], b' ' | b'\t' | b'\r' | b'\n') {
        *k += 1;
    }
}

struct SheetParser<'a> {
    src: &'a str,
    out: ParsedSheet,
    i: usize,
    value_pos: usize,
    depth: i32,
    failed: bool,
    err: String,
    vars: HashMap<String, Value>,
}

impl<'a> SheetParser<'a> {
    fn new(src: &'a str) -> Self {
        SheetParser { src, out: ParsedSheet::default(), i: 0, value_pos: 0, depth: 0, failed: false, err: String::new(), vars: HashMap::new() }
    }
    fn b(&self) -> &'a [u8] { self.src.as_bytes() }
    fn at_end(&self) -> bool { self.i >= self.src.len() }

    fn fail(&mut self, msg: &str) {
        if self.failed {
            return;
        }
        self.failed = true;
        let line = 1 + self.b()[..self.i.min(self.src.len())].iter().filter(|&&c| c == b'\n').count();
        self.err = format!("line {line}: {msg}");
    }

    fn fail_value(&mut self, msg: &str) {
        let keep = self.i;
        self.i = self.value_pos;
        self.fail(msg);
        self.i = keep;
    }

    fn skip_ws(&mut self) {
        let b = self.b();
        while !self.at_end() {
            let c = b[self.i];
            if matches!(c, b' ' | b'\t' | b'\r' | b'\n') {
                self.i += 1;
                continue;
            }
            if c == b'/' && self.i + 1 < b.len() && b[self.i + 1] == b'*' {
                match self.src[self.i + 2..].find("*/") {
                    Some(p) => {
                        self.i = self.i + 2 + p + 2;
                        continue;
                    }
                    None => {
                        self.i = b.len();
                        self.fail("unterminated comment");
                        return;
                    }
                }
            }
            if c == b'/' && self.i + 1 < b.len() && b[self.i + 1] == b'/' {
                while !self.at_end() && b[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
    }

    fn run(&mut self) -> bool {
        let b = self.b();
        while !self.failed {
            self.skip_ws();
            if self.at_end() {
                break;
            }
            // Selector list up to '{'.
            let start = self.i;
            while !self.at_end() && !matches!(b[self.i], b'{' | b'}' | b';') {
                self.i += 1;
            }
            if self.at_end() || b[self.i] != b'{' {
                self.fail("expected '{' after a selector");
                break;
            }
            let selectors: Vec<String> =
                self.src[start..self.i].split(',').map(|p| trim(p).to_owned()).filter(|s| !s.is_empty()).collect();
            if selectors.is_empty() {
                self.fail("expected a selector");
                break;
            }
            self.i += 1; // '{'
            self.parse_block(&selectors);
        }
        !self.failed
    }

    fn parse_block(&mut self, selectors: &[String]) {
        let b = self.b();
        while !self.failed {
            self.skip_ws();
            if self.at_end() {
                self.fail("unterminated block");
                return;
            }
            if b[self.i] == b'}' {
                self.i += 1;
                return;
            }
            if b[self.i] == b';' {
                self.i += 1;
                continue;
            }
            let p0 = self.i;
            while !self.at_end() && ident_char(b[self.i]) {
                self.i += 1;
            }
            if self.i == p0 {
                self.fail("expected a property name");
                return;
            }
            let prop = self.src[p0..self.i].to_owned();
            self.skip_ws();
            if self.at_end() || b[self.i] != b':' {
                self.fail("expected ':' after a property");
                return;
            }
            self.i += 1;
            // Value text up to ';' or '}' (parentheses may hold commas, never these).
            let v0 = self.i;
            let mut depth = 0;
            while !self.at_end() {
                let c = b[self.i];
                if c == b'(' {
                    depth += 1;
                } else if c == b')' {
                    depth -= 1;
                } else if (c == b';' || c == b'}') && depth <= 0 {
                    break;
                }
                self.i += 1;
            }
            if self.at_end() {
                self.fail("unterminated declaration");
                return;
            }
            self.value_pos = v0;
            let Some(v) = self.parse_full_value(&self.src[v0..self.i]) else { return };
            for sel in selectors {
                self.apply(sel, &prop, &v);
            }
            if b[self.i] == b';' {
                self.i += 1;
            }
        }
    }

    fn parse_full_value(&mut self, text: &str) -> Option<Value> {
        let t = text.as_bytes();
        let mut k = 0usize;
        let mut first = self.parse_value(text, &mut k)?;
        skip_spaces(t, &mut k);
        if first.kind == ValueKind::Number && k < t.len() {
            // "10px 6px"
            let second = self.parse_value(text, &mut k)?;
            if second.kind != ValueKind::Number {
                self.fail_value("expected a second number");
                return None;
            }
            first.n[1] = second.n[0];
            first.count = 2;
            skip_spaces(t, &mut k);
        }
        if k < t.len() && t[k] == b'!' {
            k = t.len(); // tolerate "!important"
        }
        if k < t.len() {
            self.fail_value("unexpected text after the value");
            return None;
        }
        Some(first)
    }

    fn lookup_var(&mut self, name: &str) -> Option<Value> {
        let name = name.trim_start_matches('-');
        match self.vars.get(name) {
            Some(v) => Some(*v),
            None => {
                self.fail_value("unknown variable");
                None
            }
        }
    }

    fn parse_args(&mut self, text: &str, k: &mut usize, max_args: usize) -> Option<Vec<Value>> {
        let t = text.as_bytes();
        let mut args = Vec::new();
        skip_spaces(t, k);
        if *k >= t.len() || t[*k] != b'(' {
            self.fail_value("expected '('");
            return None;
        }
        *k += 1;
        loop {
            if args.len() >= max_args {
                self.fail_value("too many arguments");
                return None;
            }
            args.push(self.parse_value(text, k)?);
            skip_spaces(t, k);
            if *k < t.len() && t[*k] == b',' {
                *k += 1;
                continue;
            }
            if *k < t.len() && t[*k] == b')' {
                *k += 1;
                return Some(args);
            }
            self.fail_value("expected ',' or ')'");
            return None;
        }
    }

    fn parse_value(&mut self, text: &str, k: &mut usize) -> Option<Value> {
        self.depth += 1;
        let r = if self.depth > 16 {
            self.fail_value("value nested too deeply");
            None
        } else {
            self.parse_value_inner(text, k)
        };
        self.depth -= 1;
        r
    }

    fn parse_value_inner(&mut self, text: &str, k: &mut usize) -> Option<Value> {
        let t = text.as_bytes();
        skip_spaces(t, k);
        if *k >= t.len() {
            self.fail_value("expected a value");
            return None;
        }
        let mut v = Value::default();
        let c = t[*k];
        if c == b'#' {
            *k += 1;
            let h0 = *k;
            while *k < t.len() && hexv(t[*k]).is_some() {
                *k += 1;
            }
            let n = *k - h0;
            let mut d = [0u8; 8];
            for j in 0..n.min(8) {
                d[j] = hexv(t[h0 + j]).unwrap_or(0);
            }
            let two = |hi: u8, lo: u8| hi * 16 + lo;
            v.color = match n {
                3 | 4 => Color::rgba(two(d[0], d[0]), two(d[1], d[1]), two(d[2], d[2]), if n == 4 { two(d[3], d[3]) } else { 255 }),
                6 | 8 => Color::rgba(two(d[0], d[1]), two(d[2], d[3]), two(d[4], d[5]), if n == 8 { two(d[6], d[7]) } else { 255 }),
                _ => {
                    self.fail_value("invalid hex colour");
                    return None;
                }
            };
            v.kind = ValueKind::Color;
            return Some(v);
        }
        if c == b'$' {
            *k += 1;
            let n0 = *k;
            while *k < t.len() && ident_char(t[*k]) {
                *k += 1;
            }
            return self.lookup_var(&text[n0..*k]);
        }
        if c.is_ascii_alphabetic() {
            let n0 = *k;
            while *k < t.len() && ident_char(t[*k]) {
                *k += 1;
            }
            let func = &text[n0..*k];
            match func {
                "var" => {
                    skip_spaces(t, k);
                    if *k >= t.len() || t[*k] != b'(' {
                        self.fail_value("expected '(' after var");
                        return None;
                    }
                    *k += 1;
                    skip_spaces(t, k);
                    let v0 = *k;
                    while *k < t.len() && ident_char(t[*k]) {
                        *k += 1;
                    }
                    let name = &text[v0..*k];
                    skip_spaces(t, k);
                    if *k >= t.len() || t[*k] != b')' {
                        self.fail_value("expected ')' after var(--name");
                        return None;
                    }
                    *k += 1;
                    return self.lookup_var(name);
                }
                "rgb" | "rgba" => {
                    let a = self.parse_args(text, k, 4)?;
                    if a.len() < 3 {
                        self.fail_value("rgb() needs three components");
                        return None;
                    }
                    if a.iter().any(|x| x.kind != ValueKind::Number) {
                        self.fail_value("rgb() takes numbers");
                        return None;
                    }
                    let comp = |x: &Value| if x.percent { x.n[0] / 100.0 } else { x.n[0] / 255.0 };
                    v.color = from_f4(F4 {
                        r: clamp01(comp(&a[0])),
                        g: clamp01(comp(&a[1])),
                        b: clamp01(comp(&a[2])),
                        a: if a.len() == 4 { clamp01(fraction(&a[3])) } else { 1.0 },
                    });
                    v.kind = ValueKind::Color;
                    return Some(v);
                }
                "lighten" | "darken" | "alpha" => {
                    let a = self.parse_args(text, k, 2)?;
                    if a.len() != 2 || a[0].kind != ValueKind::Color || a[1].kind != ValueKind::Number {
                        self.fail_value("expected (colour, amount)");
                        return None;
                    }
                    let amount = fraction(&a[1]);
                    v.color = if func == "alpha" {
                        with_alpha(a[0].color, clamp01(amount))
                    } else {
                        shade(a[0].color, if func == "lighten" { amount } else { -amount })
                    };
                    v.kind = ValueKind::Color;
                    return Some(v);
                }
                "mix" => {
                    let a = self.parse_args(text, k, 3)?;
                    if a.len() < 2 || a[0].kind != ValueKind::Color || a[1].kind != ValueKind::Color || (a.len() == 3 && a[2].kind != ValueKind::Number) {
                        self.fail_value("expected mix(colour, colour[, amount])");
                        return None;
                    }
                    v.color = lerp(a[0].color, a[1].color, if a.len() == 3 { clamp01(fraction(&a[2])) } else { 0.5 });
                    v.kind = ValueKind::Color;
                    return Some(v);
                }
                "transparent" => return Some(Value { kind: ValueKind::Color, color: Color::rgba(0, 0, 0, 0), ..v }),
                "white" => return Some(Value { kind: ValueKind::Color, color: Color::rgba(255, 255, 255, 255), ..v }),
                "black" => return Some(Value { kind: ValueKind::Color, color: Color::rgba(0, 0, 0, 255), ..v }),
                _ => {
                    self.fail_value("unknown function or keyword");
                    return None;
                }
            }
        }
        // Number with optional px / %.
        let mut end = (*k + 48).min(t.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let num = &text[*k..end];
        let Some((x, used)) = strtof(num) else {
            self.fail_value("expected a value");
            return None;
        };
        if !x.is_finite() {
            self.fail_value("expected a value");
            return None;
        }
        *k += used;
        v.kind = ValueKind::Number;
        v.n = [x, x];
        v.count = 1;
        if *k < t.len() && t[*k] == b'%' {
            v.percent = true;
            *k += 1;
        } else if *k + 1 < t.len() && t[*k] == b'p' && t[*k + 1] == b'x' {
            *k += 2;
        }
        Some(v)
    }

    fn add(&mut self, scope: Option<&str>, d: SheetDecl) {
        if self.out.decl_count >= MAX_SHEET_DECLS {
            self.fail("too many declarations");
            return;
        }
        self.out.decl_count += 1;
        match scope {
            Some(s) => self.out.scopes.entry(s.to_owned()).or_default().push(d),
            None => self.out.global.push(d),
        }
    }

    fn resolve(widget: &str, state: &str, prop: &str, v: &Value) -> Option<SheetDecl> {
        let prop = canonical_prop(prop);
        if v.kind == ValueKind::Color {
            return COLOR_TARGETS
                .iter()
                .find(|m| widget == m.0 && state == m.1 && prop == m.2)
                .map(|m| SheetDecl { is_color: true, index: m.3 as u8, color: v.color, value: Vec2::ZERO });
        }
        if v.kind == ValueKind::Number && state.is_empty() {
            return VAR_TARGETS.iter().find(|m| widget == m.0 && prop == m.1).map(|m| SheetDecl {
                is_color: false,
                index: m.2 as u8,
                color: Color::default(),
                value: Vec2::new(v.n[0], if v.count == 2 { v.n[1] } else { v.n[0] }),
            });
        }
        None
    }

    fn apply(&mut self, selector: &str, prop: &str, v: &Value) {
        if selector == ":root" {
            self.apply_root(prop, v);
            return;
        }
        // [.class] [Widget[:state]]
        let mut sel = selector;
        let mut scope = String::new();
        if sel.starts_with('.') {
            let sp = sel.find([' ', '\t', '\r', '\n']);
            scope = sel[..sp.unwrap_or(sel.len())].to_owned();
            sel = match sp {
                Some(p) => sel[p..].trim_start_matches([' ', '\t', '\r', '\n']),
                None => "",
            };
        }
        let mut widget = if sel.is_empty() { "Window" } else { sel };
        let mut state = "";
        if let Some(colon) = widget.find(':') {
            state = &widget[colon + 1..];
            widget = &widget[..colon];
        }
        let Some(d) = Self::resolve(widget, state, prop, v) else { return }; // unknown: ignored
        if !scope.is_empty() {
            self.add(Some(&scope), d);
        } else {
            self.add(None, d);
            self.add(Some(widget), d); // 1.x push_style_sheet_scope("Button")
        }
    }

    fn apply_root(&mut self, prop: &str, v: &Value) {
        let name = prop.trim_start_matches('-');
        if self.vars.len() < MAX_SHEET_VARS || self.vars.contains_key(name) {
            self.vars.insert(name.to_owned(), *v);
        }
        if prop.starts_with("--") {
            return; // pure variable
        }
        if v.kind == ValueKind::Color {
            for t in TOKEN_NAMES {
                if name == t.0 {
                    self.out.tokens[t.1] = v.color;
                    self.out.has_token[t.1 as usize] = true;
                }
            }
            return;
        }
        if v.kind != ValueKind::Number {
            return;
        }
        let mut d = SheetDecl { is_color: false, index: 0, color: Color::default(), value: Vec2::new(v.n[0], if v.count == 2 { v.n[1] } else { v.n[0] }) };
        if name == "rounding" || name == "radius" {
            // 1.x: frame rounding.
            d.index = StyleVar::FrameRounding as u8;
            self.add(None, d);
            return;
        }
        if let Some(r) = ROOT_VARS.iter().find(|r| r.0 == name) {
            d.index = r.1 as u8;
            self.add(None, d);
        }
    }
}

impl Context {
    fn begin_transition(&mut self, from: Style, to: Style, duration_ms: f32) {
        let e = &mut self.theme.engine;
        if duration_ms.is_nan() || duration_ms <= 0.0 || !duration_ms.is_finite() {
            self.style = to;
            e.transition_active = false;
            return;
        }
        e.transition_from = from;
        e.transition_to = to;
        e.transition_elapsed = 0.0;
        e.transition_duration = minf(duration_ms, 60000.0) / 1000.0;
        e.transition_active = true;
        e.transition_frame = u64::MAX;
    }

    fn step_transition(&mut self) {
        let frame = self.frame_count;
        let dt = self.delta_time;
        let e = &mut self.theme.engine;
        if !e.transition_active || e.transition_frame == frame {
            return;
        }
        e.transition_frame = frame;
        e.transition_elapsed += if dt.is_finite() { clampf(dt, 0.0, 1.0) } else { 0.0 };
        let p = clampf(e.transition_elapsed / maxf(e.transition_duration, 1e-4), 0.0, 1.0);
        let s = &mut self.style;
        if p >= 1.0 {
            let font = s.font_size;
            *s = e.transition_to.clone();
            s.font_size = font;
            e.transition_active = false;
            return;
        }
        let t = if p < 0.5 { 4.0 * p * p * p } else { 1.0 - (-2.0 * p + 2.0).powf(3.0) * 0.5 }; // cubic in-out
        for i in 0..STYLE_COLOR_COUNT {
            s.colors.data[i] = mix_oklab(e.transition_from.colors.data[i], e.transition_to.colors.data[i], t);
        }
        for vi in 0..STYLE_VAR_COUNT {
            let var = style_var_from_index(vi).expect("style var");
            if var == StyleVar::FontSize {
                continue;
            }
            if let Some(a) = e.transition_from.var_f32_mut(var).map(|x| *x) {
                let b = *e.transition_to.var_f32_mut(var).expect("same kind");
                *s.var_f32_mut(var).expect("same kind") = a + (b - a) * t;
            } else if let Some(a) = e.transition_from.var_vec2_mut(var).map(|x| *x) {
                let b = *e.transition_to.var_vec2_mut(var).expect("same kind");
                *s.var_vec2_mut(var).expect("same kind") = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            }
        }
    }

    /// Per-frame hook: unwinds the token / sheet scopes (their colours were
    /// popped with the style stacks) and advances a transition.
    pub(crate) fn theme_engine_new_frame(&mut self) {
        let e = &mut self.theme.engine;
        if let Some(first) = e.token_stack.first() {
            e.tokens = first.saved;
        }
        e.token_stack.clear();
        e.scope_stack.clear();
        self.step_transition();
    }

    /// `base` with every colour derived from `tokens` (sizes are kept).
    pub fn theme_style_from_tokens(&self, tokens: &ThemeTokenSet, base: &Style) -> Style {
        let mut s = base.clone();
        derive(tokens, &mut s);
        s
    }

    /// Applies a token set to the live style.
    pub fn theme_apply_tokens(&mut self, tokens: &ThemeTokenSet) {
        derive(tokens, &mut self.style);
        let e = &mut self.theme.engine;
        e.tokens = *tokens;
        e.tokens_set = true;
        e.transition_active = false;
        self.theme.theme_name = "(tokens)".into();
    }

    /// Best-fit tokens read back from the live style (1.x ExtractTokenSet).
    pub fn theme_extract_tokens(&self) -> ThemeTokenSet {
        use StyleColor as C;
        use ThemeToken as T;
        let s = &self.style;
        let e = &self.theme.engine;
        if e.tokens_set {
            // Exact when the live colours still come from the stored tokens.
            let mut probe = s.clone();
            derive(&e.tokens, &mut probe);
            if probe.colors.data == s.colors.data {
                return e.tokens;
            }
        }
        let mut t = ThemeTokenSet::default();
        t[T::Background] = s.colors[C::WindowBg];
        t[T::Surface] = s.colors[C::PopupBg];
        t[T::Border] = s.colors[C::Border];
        t[T::Primary] = s.colors[C::ButtonActive];
        t[T::Secondary] = s.colors[C::ButtonHovered];
        t[T::TextPrimary] = s.colors[C::Text];
        t[T::TextDim] = s.colors[C::TextDisabled];
        t[T::Warning] = s.colors[C::DragDropTarget];
        t[T::Overlay] = rgbf(0.0, 0.0, 0.0, 1.0);
        t[T::Error] = if e.tokens_set { e.tokens[T::Error] } else { rgbf(0.9, 0.2, 0.2, 1.0) };
        t[T::Success] = if e.tokens_set { e.tokens[T::Success] } else { rgbf(0.2, 0.8, 0.4, 1.0) };
        t[T::Info] = if e.tokens_set { e.tokens[T::Info] } else { rgbf(0.3, 0.8, 0.9, 1.0) };
        t
    }

    /// The token set last applied (pushes are honoured), else the extracted one.
    pub fn theme_tokens(&self) -> ThemeTokenSet {
        if self.theme.engine.tokens_set { self.theme.engine.tokens } else { self.theme_extract_tokens() }
    }

    pub fn theme_token(&self, token: ThemeToken) -> Color { self.theme_tokens()[token] }

    /// Animates to a named theme (what `theme_apply_named` would give).
    ///
    /// Uses `duration_ms = 300.0`; [`theme_transition_to_with`](Self::theme_transition_to_with) takes every argument.
    pub fn theme_transition_to(&mut self, name: &str) -> bool { self.theme_transition_to_with(name, 300.0) }
    /// [`theme_transition_to`](Self::theme_transition_to) with every argument.
    ///
    /// Animates to a named theme (what `theme_apply_named` would give).
    pub fn theme_transition_to_with(&mut self, name: &str, duration_ms: f32) -> bool {
        let from = self.style.clone();
        if !self.theme_apply_named(name) {
            return false; // writes the live style
        }
        let target = core::mem::replace(&mut self.style, from.clone());
        self.begin_transition(from, target, duration_ms);
        true
    }

    /// `theme_transition_to_tokens` with the default arguments.
    ///
    /// Uses `duration_ms = 300.0`; [`theme_transition_to_tokens_with`](Self::theme_transition_to_tokens_with) takes every argument.
    pub fn theme_transition_to_tokens(&mut self, tokens: &ThemeTokenSet) { self.theme_transition_to_tokens_with(tokens, 300.0) }
    /// [`theme_transition_to_tokens`](Self::theme_transition_to_tokens) with every argument.
    pub fn theme_transition_to_tokens_with(&mut self, tokens: &ThemeTokenSet, duration_ms: f32) {
        let from = self.style.clone();
        let to = self.theme_style_from_tokens(tokens, &from);
        self.theme.engine.tokens = *tokens;
        self.theme.engine.tokens_set = true;
        self.begin_transition(from, to, duration_ms);
    }

    /// `theme_transition_to_style` with the default arguments.
    ///
    /// Uses `duration_ms = 300.0`; [`theme_transition_to_style_with`](Self::theme_transition_to_style_with) takes every argument.
    pub fn theme_transition_to_style(&mut self, target: &Style) { self.theme_transition_to_style_with(target, 300.0) }
    /// [`theme_transition_to_style`](Self::theme_transition_to_style) with every argument.
    pub fn theme_transition_to_style_with(&mut self, target: &Style, duration_ms: f32) {
        let from = self.style.clone();
        self.begin_transition(from, target.clone(), duration_ms);
    }

    pub fn theme_is_transitioning(&self) -> bool { self.theme.engine.transition_active }

    /// Advances the transition (`new_frame()` does it; a second call in one frame does nothing).
    pub fn theme_update_transition(&mut self) { self.step_transition(); }

    /// Pushes the style colours `token` drives, derived with `color` (popped
    /// by [`Context::pop_theme_token`] or at the end of the frame).
    pub fn push_theme_token(&mut self, token: ThemeToken, color: Color) {
        if self.theme.engine.token_stack.len() >= MAX_TOKEN_STACK {
            debug_assert!(false, "push_theme_token(): stack overflow");
            return;
        }
        let before = self.theme_tokens();
        let mut next = before;
        next[token] = color;
        let mut derived = self.style.clone();
        derive(&next, &mut derived);
        let mut pushed = 0;
        for c in driven_colors(&before, token) {
            self.push_style_color(c, derived.colors[c]);
            pushed += 1;
        }
        let e = &mut self.theme.engine;
        e.token_stack.push(TokenFrame { colors: pushed, saved: before });
        e.tokens = next;
        e.tokens_set = true;
    }

    /// `pop_theme_token` with the default arguments.
    ///
    /// Uses `count = 1`; [`pop_theme_token_with`](Self::pop_theme_token_with) takes every argument.
    pub fn pop_theme_token(&mut self) { self.pop_theme_token_with(1) }
    /// [`pop_theme_token`](Self::pop_theme_token) with every argument.
    pub fn pop_theme_token_with(&mut self, count: i32) {
        for _ in 0..count {
            let Some(f) = self.theme.engine.token_stack.pop() else {
                debug_assert!(false, "pop_theme_token(): too many pops");
                return;
            };
            self.pop_style_color_with(f.colors);
            self.theme.engine.tokens = f.saved;
        }
    }

    /// Pushes every style colour derived from `tokens`.
    pub fn push_theme_token_set(&mut self, tokens: &ThemeTokenSet) {
        if self.theme.engine.token_stack.len() >= MAX_TOKEN_STACK {
            debug_assert!(false, "push_theme_token_set(): stack overflow");
            return;
        }
        let before = self.theme_tokens();
        let mut derived = self.style.clone();
        derive(tokens, &mut derived);
        for i in 0..STYLE_COLOR_COUNT {
            let c = StyleColor::from_index(i).expect("colour");
            self.push_style_color(c, derived.colors.data[i]);
        }
        let e = &mut self.theme.engine;
        e.token_stack.push(TokenFrame { colors: STYLE_COLOR_COUNT as i32, saved: before });
        e.tokens = *tokens;
        e.tokens_set = true;
    }

    pub fn pop_theme_token_set(&mut self) { self.pop_theme_token(); }

    /// Writes the live style as `.vss`.
    pub fn theme_save_file(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> { std::fs::write(path, self.theme_to_vss()) }

    /// Loads a `.vss` file, animating over `transition_ms` (0 = at once).
    ///
    /// Uses `transition_ms = 0.0`; [`theme_load_file_with`](Self::theme_load_file_with) takes every argument.
    pub fn theme_load_file(&mut self, path: impl AsRef<std::path::Path>) -> bool { self.theme_load_file_with(path, 0.0) }
    /// [`theme_load_file`](Self::theme_load_file) with every argument.
    ///
    /// Loads a `.vss` file, animating over `transition_ms` (0 = at once).
    pub fn theme_load_file_with(&mut self, path: impl AsRef<std::path::Path>, transition_ms: f32) -> bool {
        let Some(text) = read_text_limited(path.as_ref(), MAX_SHEET_BYTES) else { return false };
        let before = self.style.clone();
        if !self.theme_from_vss(&text) {
            self.style = before;
            return false;
        }
        let loaded = core::mem::replace(&mut self.style, before.clone());
        self.theme.engine.tokens_set = false; // colours no longer come from a token set
        self.begin_transition(before, loaded, transition_ms);
        true
    }

    /// Watches a `.vss` file for [`Context::poll_theme_file_changes`] ("" stops).
    pub fn watch_theme_file(&mut self, path: &str) {
        let e = &mut self.theme.engine;
        e.theme_watch_path = truncate_bytes(path, 4096).to_owned();
        e.theme_watch_mtime = if e.theme_watch_path.is_empty() { 0 } else { file_mtime(&e.theme_watch_path) };
    }

    /// Reloads the watched theme when its modification time changed.
    ///
    /// Uses `transition_ms = 150.0`; [`poll_theme_file_changes_with`](Self::poll_theme_file_changes_with) takes every argument.
    pub fn poll_theme_file_changes(&mut self) -> bool { self.poll_theme_file_changes_with(150.0) }
    /// [`poll_theme_file_changes`](Self::poll_theme_file_changes) with every argument.
    ///
    /// Reloads the watched theme when its modification time changed.
    pub fn poll_theme_file_changes_with(&mut self, transition_ms: f32) -> bool {
        let e = &mut self.theme.engine;
        if e.theme_watch_path.is_empty() {
            return false;
        }
        let m = file_mtime(&e.theme_watch_path);
        if m == 0 || m == e.theme_watch_mtime {
            return false; // missing / mid-write, or unchanged
        }
        e.theme_watch_mtime = m;
        let path = e.theme_watch_path.clone();
        self.theme_load_file_with(&path, transition_ms)
    }

    /// Loads a style sheet from text; the error names the line.
    ///
    /// Uses `transition_ms = 0.0`; [`load_style_sheet_from_memory_with`](Self::load_style_sheet_from_memory_with) takes every argument.
    pub fn load_style_sheet_from_memory(&mut self, text: &str) -> Result<(), String> { self.load_style_sheet_from_memory_with(text, 0.0) }
    /// [`load_style_sheet_from_memory`](Self::load_style_sheet_from_memory) with every argument.
    ///
    /// Loads a style sheet from text; the error names the line.
    pub fn load_style_sheet_from_memory_with(&mut self, text: &str, transition_ms: f32) -> Result<(), String> {
        if text.len() > MAX_SHEET_BYTES {
            return Err("style sheet larger than 1 MiB".into());
        }
        let mut parser = SheetParser::new(text);
        if !parser.run() {
            return Err(parser.err);
        }
        let sheet = parser.out;
        let mut tokens = self.theme_tokens();
        let mut any_token = false;
        for i in 0..THEME_TOKEN_COUNT {
            if sheet.has_token[i] {
                tokens.colors[i] = sheet.tokens.colors[i];
                any_token = true;
            }
        }
        let from = self.style.clone();
        let mut target = from.clone();
        if any_token {
            derive(&tokens, &mut target);
        }
        for d in &sheet.global {
            write_decl(&mut target, d);
        }
        let e = &mut self.theme.engine;
        if any_token {
            e.tokens = tokens;
            e.tokens_set = true;
        }
        e.sheet_scopes = sheet.scopes;
        self.begin_transition(from, target, transition_ms);
        Ok(())
    }

    /// Loads a style sheet file (at most 1 MiB).
    ///
    /// Uses `transition_ms = 0.0`; [`load_style_sheet_with`](Self::load_style_sheet_with) takes every argument.
    pub fn load_style_sheet(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), String> { self.load_style_sheet_with(path, 0.0) }
    /// [`load_style_sheet`](Self::load_style_sheet) with every argument.
    ///
    /// Loads a style sheet file (at most 1 MiB).
    pub fn load_style_sheet_with(&mut self, path: impl AsRef<std::path::Path>, transition_ms: f32) -> Result<(), String> {
        let Some(text) = read_text_limited(path.as_ref(), MAX_SHEET_BYTES) else { return Err("could not read style sheet file".into()) };
        self.load_style_sheet_from_memory_with(&text, transition_ms)
    }

    /// Pushes the rules of `.class` (or of a widget selector) from the last
    /// loaded sheet; pair with [`Context::pop_style_sheet_scope`].
    pub fn push_style_sheet_scope(&mut self, selector: &str) {
        if self.theme.engine.scope_stack.len() >= MAX_SCOPE_STACK {
            debug_assert!(false, "push_style_sheet_scope(): stack overflow");
            return;
        }
        let decls = {
            let scopes = &self.theme.engine.sheet_scopes;
            scopes.get(selector).or_else(|| if selector.starts_with('.') { None } else { scopes.get(&format!(".{selector}")) }).cloned()
        };
        let mut frame = ScopeFrame::default();
        for d in decls.unwrap_or_default() {
            if d.is_color {
                if let Some(c) = StyleColor::from_index(d.index as usize) {
                    self.push_style_color(c, d.color);
                    frame.colors += 1;
                }
                continue;
            }
            let mut probe = self.style.clone();
            write_decl(&mut probe, &d);
            let Some(var) = style_var_from_index(d.index as usize) else { continue };
            if let Some(f) = probe.var_f32_mut(var).map(|x| *x) {
                self.push_style_var(var, f);
                frame.vars += 1;
            } else if let Some(v) = probe.var_vec2_mut(var).map(|x| *x) {
                self.push_style_var_vec2(var, v);
                frame.vars += 1;
            }
        }
        self.theme.engine.scope_stack.push(frame); // an unknown selector still needs its pop
    }

    pub fn pop_style_sheet_scope(&mut self) {
        let Some(f) = self.theme.engine.scope_stack.pop() else {
            debug_assert!(false, "pop_style_sheet_scope(): too many pops");
            return;
        };
        if f.vars > 0 {
            self.pop_style_var_with(f.vars);
        }
        if f.colors > 0 {
            self.pop_style_color_with(f.colors);
        }
    }

    /// Watches a style sheet for [`Context::poll_style_sheet_changes`] ("" stops).
    pub fn watch_style_sheet(&mut self, path: &str) {
        let e = &mut self.theme.engine;
        e.sheet_watch_path = truncate_bytes(path, 4096).to_owned();
        e.sheet_watch_mtime = if e.sheet_watch_path.is_empty() { 0 } else { file_mtime(&e.sheet_watch_path) };
    }

    /// Reloads the watched sheet when it changed (errors go to the debug log).
    ///
    /// Uses `transition_ms = 150.0`; [`poll_style_sheet_changes_with`](Self::poll_style_sheet_changes_with) takes every argument.
    pub fn poll_style_sheet_changes(&mut self) -> bool { self.poll_style_sheet_changes_with(150.0) }
    /// [`poll_style_sheet_changes`](Self::poll_style_sheet_changes) with every argument.
    ///
    /// Reloads the watched sheet when it changed (errors go to the debug log).
    pub fn poll_style_sheet_changes_with(&mut self, transition_ms: f32) -> bool {
        let e = &mut self.theme.engine;
        if e.sheet_watch_path.is_empty() {
            return false;
        }
        let m = file_mtime(&e.sheet_watch_path);
        if m == 0 || m == e.sheet_watch_mtime {
            return false;
        }
        e.sheet_watch_mtime = m;
        let path = e.sheet_watch_path.clone();
        match self.load_style_sheet_with(&path, transition_ms) {
            Ok(()) => true,
            Err(err) => {
                self.debug_log(format!("style sheet {path}: {err}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_drive_colours() {
        let t = theme_builtin_tokens("Gruvbox-Dark").expect("builtin");
        assert_eq!(theme_builtin_names().len(), 7);
        let mut ctx = Context::new();
        ctx.theme_apply_tokens(&t);
        assert_eq!(ctx.style().colors[StyleColor::CheckMark], t[ThemeToken::Primary]);
        assert_eq!(ctx.theme_extract_tokens(), t);
        assert_eq!(ctx.theme_current(), "(tokens)");
        let g = theme_generate_tokens(Color::rgb(200, 60, 60), true);
        assert_eq!(g[ThemeToken::Primary], Color::rgb(200, 60, 60));
        // OKLab round trip.
        for c in [Color::rgb(10, 200, 30), Color::rgba(250, 250, 250, 7), Color::rgb(0, 0, 0)] {
            let back = from_oklab(to_oklab(c));
            assert!((back.r() as i32 - c.r() as i32).abs() <= 1 && (back.g() as i32 - c.g() as i32).abs() <= 1, "{c:?} -> {back:?}");
        }
    }

    #[test]
    fn token_push_and_transition() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.theme_apply_tokens(&theme_builtin_tokens("dark").unwrap());
        let before = ctx.style().colors[StyleColor::CheckMark];
        ctx.new_frame();
        ctx.push_theme_token(ThemeToken::Primary, Color::rgb(255, 0, 0));
        assert_eq!(ctx.style().colors[StyleColor::CheckMark], Color::rgb(255, 0, 0));
        assert_eq!(ctx.theme_token(ThemeToken::Primary), Color::rgb(255, 0, 0));
        ctx.pop_theme_token();
        assert_eq!(ctx.style().colors[StyleColor::CheckMark], before);
        ctx.render();
        // A 200 ms transition reaches its target after two 0.1 s frames.
        assert!(ctx.theme_transition_to_with("light", 200.0));
        assert!(ctx.theme_is_transitioning());
        let target = ctx.theme_generate(Color::rgba(60, 120, 220, 255), false);
        ctx.new_frame();
        ctx.render();
        assert!(ctx.theme_is_transitioning());
        ctx.new_frame();
        ctx.render();
        assert!(!ctx.theme_is_transitioning());
        assert_eq!(ctx.style().colors.data, target.colors.data);
    }

    #[test]
    fn style_sheets() {
        let mut ctx = Context::new();
        let sheet = "/* theme */\n:root { --accent: #5E81AC; primary: var(--accent); rounding: 6px; }\n\
                     Window { background: #2E3440; padding: 10px 8px; }\n\
                     Button:hover, Header:hover { background: lighten($accent, 10%); }\n\
                     .danger Button { background: #BF616A; color: #FFF; }\n\
                     Mystery { wobble: 3px; }\n";
        ctx.load_style_sheet_from_memory(sheet).expect("parses");
        let s = ctx.style();
        assert_eq!(s.colors[StyleColor::WindowBg], Color::rgb(0x2E, 0x34, 0x40));
        assert_eq!(s.window_padding, Vec2::new(10.0, 8.0));
        assert_eq!(s.frame_rounding, 6.0);
        assert_eq!(s.colors[StyleColor::CheckMark], Color::rgb(0x5E, 0x81, 0xAC));
        let normal = s.colors[StyleColor::Button];
        ctx.new_frame();
        ctx.push_style_sheet_scope(".danger");
        assert_eq!(ctx.style().colors[StyleColor::Button], Color::rgb(0xBF, 0x61, 0x6A));
        ctx.pop_style_sheet_scope();
        assert_eq!(ctx.style().colors[StyleColor::Button], normal);
        ctx.render();
        // Errors name the line.
        let err = ctx.load_style_sheet_from_memory("Window {\n  background: #12;\n}").unwrap_err();
        assert_eq!(err, "line 2: invalid hex colour");
        let err = ctx.load_style_sheet_from_memory("Window { background: $nope; }").unwrap_err();
        assert!(err.contains("unknown variable"), "{err}");
        assert!(ctx.load_style_sheet_from_memory("Window { padding: 1px").is_err());
        let deep = format!("Window {{ background: {}#FFF{}; }}", "mix(".repeat(20), ", #000)".repeat(20));
        assert!(ctx.load_style_sheet_from_memory(&deep).unwrap_err().contains("nested too deeply"));
    }
}
