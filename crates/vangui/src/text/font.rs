//! Font atlas (port of `src/text/vg_font.vg` and `include/vangui/text/vg_font.h`).
//!
//! What it does: builds one RGBA atlas holding a white block (for solid
//! primitives), the embedded default font (Inter 14 px, 4 bpp), TrueType fonts
//! added at run time and user custom rectangles / custom glyphs. A font is a
//! list of sources: the first sets the metrics, later ones (merge mode) only
//! fill codepoints still missing. Glyph offsets are relative to the top of the
//! line box, so drawing adds them to the text position.
//!
//! How it is used: `add_*_font()`, then `build()`; a renderer uploads
//! `pixel_data()` and calls `set_tex_id()`. Lookups (`find_glyph`, metrics)
//! are scaled by `render_scale()`, which the context sets from the font scale
//! in effect.
//!
//! What it refuses: font data under 12 bytes or over 64 MB, sizes outside
//! (1, 512] px, non-finite options; custom rects over 2048 px or with pixels of
//! the wrong size. Fonts the built-in TrueType parser rejects (CFF-flavoured
//! OpenType) are accepted when FreeType can open them.
//!
//! Rust differences: the glyph lookups return glyphs by value (the C++ ring of
//! 32 scaled copies is not needed); a context owns its atlas (move one in with
//! `Context::with_font_atlas`) instead of pointing at a shared one. FreeType
//! is loaded at run time instead of linked ([`FontAtlas::freetype_available`],
//! [`FontAtlas::load_freetype_library`]): when no FreeType library is found,
//! `set_rasterizer(FontRasterizer::FreeType)`
//! returns false and CFF fonts are rejected, exactly as the C++ library built
//! without `VG_ENABLE_FREETYPE`.

use std::collections::HashMap;

use super::default_font_data::{DEFAULT_FONT_ASCENT, DEFAULT_FONT_BITS, DEFAULT_FONT_DESCENT, DEFAULT_FONT_SIZE, DEFAULT_GLYPHS};
use super::freetype;
use super::glyph_ranges_data::{CHINESE_SIMPLIFIED_COMMON_BASE, CHINESE_SIMPLIFIED_COMMON_OFFSETS, JAPANESE_BASE, JAPANESE_OFFSETS};
use super::rasterizer::{rasterize_glyph, AtlasPacker};
use super::truetype::{tt_find_glyph_index, tt_get_glyph_metrics, tt_get_glyph_outline, tt_init_font, tt_scale_for_pixel_height};
use crate::core::math::{clampf, maxf};
use crate::core::types::{TextureId, Vec2};
use crate::vg_flags;

/// One rendered character.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glyph {
    pub codepoint: u32,
    pub advance_x: f32,
    /// Top-left offset from the top of the line box.
    pub offset: Vec2,
    /// Bitmap size in pixels.
    pub size: Vec2,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

vg_flags! {
    /// Atlas build options (`VgFontAtlasFlags`). C++ test: any bit.
    pub struct FontAtlasFlags: u32 {
        const NONE = 0;
        /// Texture exactly as tall as its content (rounded up to 4).
        const NO_POWER_OF_TWO_HEIGHT = 1 << 0;
        /// Accepted: 2.0 never bakes cursor shapes.
        const NO_MOUSE_CURSORS = 1 << 1;
        /// Accepted: 2.0 never bakes line textures.
        const NO_BAKED_LINES = 1 << 2;
    }
}

vg_flags! {
    /// Per-source font options (`VgFontFlags`). C++ test: any bit.
    pub struct FontFlags: u32 {
        const NONE = 0;
        /// Accepted: adding a font never asserts, it returns an error.
        const NO_LOAD_ERROR = 1 << 0;
        /// Metrics only: no glyph of this source is rasterized.
        const NO_LOAD_GLYPHS = 1 << 1;
        /// Text in this font is never scaled away from its baked size.
        const LOCK_BAKED_SIZES = 1 << 2;
        /// Accepted: a font is baked at one size and scaled from it already.
        const IMPLICIT_REF_SIZE = 1 << 3;
    }
}

/// Pixel formats the atlas hands to a renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFormat {
    Rgba32,
    Alpha8,
}

/// What the renderer should do with the atlas texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureStatus {
    /// Uploaded and current.
    Ok,
    /// Nothing to show: not built, or released.
    Destroyed,
    /// Built but never uploaded.
    WantCreate,
    /// Rebuilt since the last upload.
    WantUpdates,
    /// `request_texture_destroy()` was called.
    WantDestroy,
}

/// Glyph rasterizer choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FontRasterizer {
    /// VanGUI's own TrueType parser and 4×4 supersampled rasterizer.
    #[default]
    Builtin,
    /// FreeType 2 (CFF / OpenType outlines, hinting): needs a FreeType library
    /// at run time ([`FontAtlas::freetype_available`]).
    FreeType,
}

/// Font errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    InvalidData,
    FileNotFound,
    NoGlyphsFound,
    AtlasFull,
    RasterizationFailed,
}

impl core::fmt::Display for FontError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            FontError::InvalidData => "invalid font data",
            FontError::FileNotFound => "font file not found",
            FontError::NoGlyphsFound => "no glyphs found",
            FontError::AtlasFull => "font atlas full",
            FontError::RasterizationFailed => "rasterization failed",
        })
    }
}

impl std::error::Error for FontError {}

/// Options for adding a font (`VgFontConfig`). The data is copied.
#[derive(Clone, Debug)]
pub struct FontConfig<'a> {
    /// TrueType (glyf) bytes.
    pub ttf_data: &'a [u8],
    pub flags: FontFlags,
    pub size_pixels: f32,
    pub pixel_snap: bool,
    /// Accepted for 1.x parity; the rasterizer always supersamples 4×4.
    pub oversample_h: f32,
    pub oversample_v: f32,
    /// Pairs of inclusive [first, last] codepoints (0 or the slice end
    /// terminates). `None` = Basic Latin + Latin-1.
    pub glyph_ranges: Option<&'a [u32]>,
    /// Ranges not to load from this source.
    pub glyph_exclude_ranges: Option<&'a [u32]>,
    /// Merge into the most recently added font.
    pub merge_mode: bool,
    pub glyph_offset: Vec2,
    pub glyph_min_advance_x: f32,
    pub glyph_max_advance_x: f32,
    pub glyph_extra_advance_x: f32,
    /// Brighten (> 1) / darken (< 1) glyph coverage.
    pub rasterizer_multiply: f32,
    /// FreeType hinting and style flags (`core::compat::FREETYPE_FLAGS_*`),
    /// used when this source is rasterized by FreeType; ignored by the
    /// built-in rasterizer.
    pub freetype_flags: u32,
    pub name: &'a str,
}

impl Default for FontConfig<'_> {
    fn default() -> Self {
        FontConfig {
            ttf_data: &[],
            flags: FontFlags::NONE,
            size_pixels: 16.0,
            pixel_snap: true,
            oversample_h: 2.0,
            oversample_v: 1.0,
            glyph_ranges: None,
            glyph_exclude_ranges: None,
            merge_mode: false,
            glyph_offset: Vec2::ZERO,
            glyph_min_advance_x: 0.0,
            glyph_max_advance_x: f32::MAX,
            glyph_extra_advance_x: 0.0,
            rasterizer_multiply: 1.0,
            freetype_flags: 0,
            name: "",
        }
    }
}

/// Custom rectangle id (`k_font_atlas_rect_invalid` = -1).
pub type FontAtlasRectId = i32;
/// The invalid custom rectangle id.
pub const FONT_ATLAS_RECT_INVALID: FontAtlasRectId = -1;

/// A packed custom rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontAtlasRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub uv0: Vec2,
    pub uv1: Vec2,
}

const DEFAULT_GLYPH_RANGES: [u32; 5] = [0x0020, 0x007E, 0x00A0, 0x00FF, 0];
const MAX_RANGE_ENTRIES: usize = 1 << 16;
const MAX_FONT_BYTES: usize = 64 << 20;

fn copy_ranges(r: Option<&[u32]>) -> Vec<u32> {
    let mut out = Vec::new();
    if let Some(r) = r {
        let mut i = 0usize;
        while i + 1 < r.len() && r[i] != 0 && i + 1 < MAX_RANGE_ENTRIES {
            let lo = r[i];
            let hi = r[i + 1].min(0x10FFFF);
            if lo <= hi {
                out.push(lo);
                out.push(hi);
            }
            i += 2;
        }
    }
    out.push(0);
    out
}

fn in_ranges(r: &[u32], cp: u32) -> bool {
    let mut i = 0usize;
    while i + 1 < r.len() && r[i] != 0 {
        if cp >= r[i] && cp <= r[i + 1] { return true; }
        i += 2;
    }
    false
}

fn default_font_has(cp: u32) -> bool { DEFAULT_GLYPHS.iter().any(|g| g.cp == cp) }

#[derive(Clone, Debug)]
struct SourceConfig {
    flags: FontFlags,
    size_pixels: f32,
    pixel_snap: bool,
    glyph_offset: Vec2,
    glyph_min_advance_x: f32,
    glyph_max_advance_x: f32,
    glyph_extra_advance_x: f32,
    rasterizer_multiply: f32,
    freetype_flags: u32,
}

impl Default for SourceConfig {
    fn default() -> Self {
        let c = FontConfig::default();
        SourceConfig {
            flags: c.flags, size_pixels: c.size_pixels, pixel_snap: c.pixel_snap,
            glyph_offset: c.glyph_offset, glyph_min_advance_x: c.glyph_min_advance_x,
            glyph_max_advance_x: c.glyph_max_advance_x, glyph_extra_advance_x: c.glyph_extra_advance_x,
            rasterizer_multiply: c.rasterizer_multiply, freetype_flags: c.freetype_flags,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct FontSource {
    is_default: bool,
    data: Vec<u8>,
    config: SourceConfig,
    ranges: Vec<u32>,
    exclude: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
struct FontEntry {
    sources: Vec<FontSource>,
    name: String,
    glyph_map: HashMap<u32, Glyph>,
    remap: HashMap<u32, u32>,
    fallback_char: u32,
    fallback: Option<u32>,
    font_size: f32,
    line_height: f32,
    ascent: f32,
    descent: f32,
}

#[derive(Clone, Debug, Default)]
struct CustomRect {
    alive: bool,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    is_glyph: bool,
    font: usize,
    codepoint: u32,
    advance_x: f32,
    offset: Vec2,
    line_centered: bool,
    packed: bool,
    x: u32,
    y: u32,
}

struct PendingBitmap {
    w: u32,
    h: u32,
    alpha: Vec<u8>,
    /// Custom rect pixels: index of the rect whose `rgba` to copy.
    rgba_rect: Option<usize>,
    font: usize,
    codepoint: u32,
    rect: Option<usize>,
    x: u32,
    y: u32,
}

/// All loaded fonts and the shared glyph texture (`VgFontAtlas`).
#[derive(Clone, Debug)]
pub struct FontAtlas {
    /// Read by `build()`.
    pub flags: FontAtlasFlags,
    fonts: Vec<FontEntry>,
    rects: Vec<CustomRect>,
    pixel_data: Vec<u8>,
    tex_width: u32,
    tex_height: u32,
    tex_id: TextureId,
    white_uv: Vec2,
    built: bool,
    version: u32,
    uploaded_version: u32,
    want_destroy: bool,
    destroyed: bool,
    rasterizer: FontRasterizer,
    render_scale: f32,
}

impl Default for FontAtlas {
    fn default() -> Self { FontAtlas::new() }
}

impl FontAtlas {
    /// An empty atlas (`build()` adds the default font when none was added).
    pub fn new() -> FontAtlas {
        FontAtlas {
            flags: FontAtlasFlags::NONE,
            fonts: Vec::new(),
            rects: Vec::new(),
            pixel_data: Vec::new(),
            tex_width: 0,
            tex_height: 0,
            tex_id: TextureId::NONE,
            white_uv: Vec2::ZERO,
            built: false,
            version: 0,
            uploaded_version: 0,
            want_destroy: false,
            destroyed: false,
            rasterizer: FontRasterizer::Builtin,
            render_scale: 1.0,
        }
    }

    fn scale_for(&self, font: usize) -> f32 {
        if let Some(f) = self.fonts.get(font) {
            if let Some(s) = f.sources.first() {
                if s.config.flags.intersects(FontFlags::LOCK_BAKED_SIZES) { return 1.0; }
            }
        }
        self.render_scale
    }

    fn scaled(g: Glyph, k: f32) -> Glyph {
        if k == 1.0 { return g; }
        let mut out = g;
        out.advance_x *= k;
        out.offset = Vec2::new(g.offset.x * k, g.offset.y * k);
        out.size = Vec2::new(g.size.x * k, g.size.y * k);
        out
    }

    // -----------------------------------------------------------------------
    // Adding / removing fonts
    // -----------------------------------------------------------------------

    /// Adds a TrueType font (or merges it into the last one). Returns the font index.
    pub fn add_font(&mut self, config: &FontConfig<'_>) -> Result<usize, FontError> {
        if config.ttf_data.len() < 12 || config.ttf_data.len() > MAX_FONT_BYTES { return Err(FontError::InvalidData); }
        if !(config.size_pixels > 1.0 && config.size_pixels <= 512.0) { return Err(FontError::InvalidData); }
        if !config.glyph_offset.x.is_finite() || !config.glyph_offset.y.is_finite()
            || !config.glyph_extra_advance_x.is_finite() || !config.glyph_min_advance_x.is_finite()
            || config.glyph_max_advance_x.is_nan() || !config.rasterizer_multiply.is_finite()
        {
            return Err(FontError::InvalidData);
        }
        let no_glyphs = [0u32];
        let ranges = if config.flags.intersects(FontFlags::NO_LOAD_GLYPHS) {
            copy_ranges(Some(&no_glyphs))
        } else {
            copy_ranges(Some(config.glyph_ranges.unwrap_or(&DEFAULT_GLYPH_RANGES)))
        };
        let src = FontSource {
            is_default: false,
            data: config.ttf_data.to_vec(),
            config: SourceConfig {
                flags: config.flags,
                size_pixels: config.size_pixels,
                pixel_snap: config.pixel_snap,
                glyph_offset: config.glyph_offset,
                glyph_min_advance_x: config.glyph_min_advance_x,
                glyph_max_advance_x: config.glyph_max_advance_x,
                glyph_extra_advance_x: config.glyph_extra_advance_x,
                rasterizer_multiply: clampf(config.rasterizer_multiply, 0.0, 16.0),
                freetype_flags: config.freetype_flags,
            },
            ranges,
            exclude: copy_ranges(config.glyph_exclude_ranges),
        };
        // Validate eagerly so errors surface at the call site, not at build().
        // OpenType/CFF fonts are accepted when FreeType can open them.
        let tt_ok = tt_init_font(&src.data).is_ok();
        if !tt_ok && freetype::open_face(&src.data, config.size_pixels, config.freetype_flags).is_none() {
            return Err(FontError::InvalidData);
        }
        self.built = false;
        if config.merge_mode && !self.fonts.is_empty() {
            let last = self.fonts.len() - 1;
            self.fonts[last].sources.push(src);
            return Ok(last);
        }
        let name: String = config.name.chars().take(128).collect();
        self.fonts.push(FontEntry { font_size: config.size_pixels, name, sources: vec![src], ..Default::default() });
        Ok(self.fonts.len() - 1)
    }

    /// Loads a font file (64 MB cap). The file name becomes the font name when
    /// the config names none.
    pub fn add_font_from_file(&mut self, path: impl AsRef<std::path::Path>, size_pixels: f32,
                              config: Option<&FontConfig<'_>>) -> Result<usize, FontError> {
        let path = path.as_ref();
        let bytes = crate::core::file::read_file_capped(path, MAX_FONT_BYTES).map_err(|e| match e {
            crate::core::file::ReadError::TooLarge => FontError::InvalidData,
            _ => FontError::FileNotFound,
        })?;
        let mut cfg = config.cloned().unwrap_or_default();
        cfg.ttf_data = &bytes;
        cfg.size_pixels = size_pixels;
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if cfg.name.is_empty() { cfg.name = &file_name; }
        self.add_font(&cfg)
    }

    /// Adds a font compressed with the stb_compress format (`binary_to_compressed`).
    pub fn add_font_from_memory_compressed(&mut self, compressed: &[u8], size_pixels: f32,
                                           config: Option<&FontConfig<'_>>) -> Result<usize, FontError> {
        let raw = super::compress::font_decompress(compressed)?;
        let mut cfg = config.cloned().unwrap_or_default();
        cfg.ttf_data = &raw;
        cfg.size_pixels = size_pixels;
        self.add_font(&cfg)
    }

    /// Same, from the base85 text form.
    pub fn add_font_from_memory_compressed_base85(&mut self, base85: &str, size_pixels: f32,
                                                  config: Option<&FontConfig<'_>>) -> Result<usize, FontError> {
        let packed = super::compress::base85_decode(base85)?;
        self.add_font_from_memory_compressed(&packed, size_pixels, config)
    }

    /// Adds the embedded default font (Inter, baked at 14 px; other sizes are
    /// scaled from it). Idempotent per size.
    pub fn add_default_font(&mut self, size_pixels: f32) -> usize {
        let size_pixels = if size_pixels > 1.0 && size_pixels <= 512.0 { size_pixels } else { DEFAULT_FONT_SIZE };
        for (i, f) in self.fonts.iter().enumerate() {
            if f.sources.len() == 1 && f.sources[0].is_default && (f.font_size - size_pixels).abs() < 0.01 { return i; }
        }
        let src = FontSource {
            is_default: true,
            config: SourceConfig { size_pixels, ..Default::default() },
            ..Default::default()
        };
        self.fonts.push(FontEntry {
            font_size: size_pixels,
            name: "Inter (default)".to_string(),
            sources: vec![src],
            ..Default::default()
        });
        self.built = false;
        self.fonts.len() - 1
    }

    /// Removes one font; later fonts shift down by one index.
    pub fn remove_font(&mut self, font_index: usize) -> bool {
        if font_index >= self.fonts.len() { return false; }
        self.fonts.remove(font_index);
        for r in &mut self.rects {
            if !r.alive || !r.is_glyph { continue; }
            if r.font == font_index { *r = CustomRect::default(); } else if r.font > font_index { r.font -= 1; }
        }
        self.built = false;
        true
    }

    /// Removes every font but keeps custom rectangles and the rasterizer choice.
    pub fn clear_fonts(&mut self) {
        self.fonts.clear();
        for r in &mut self.rects {
            if r.is_glyph { *r = CustomRect::default(); }
        }
        self.built = false;
    }

    /// Chooses the glyph rasterizer. Returns false (and keeps the current one)
    /// when FreeType is requested but no FreeType library can be loaded.
    pub fn set_rasterizer(&mut self, r: FontRasterizer) -> bool {
        if r == FontRasterizer::FreeType && !freetype::available() { return false; }
        if self.rasterizer != r {
            self.rasterizer = r;
            self.built = false;
        }
        true
    }
    pub fn rasterizer(&self) -> FontRasterizer { self.rasterizer }
    /// True when FreeType can be used. The first call looks for the library
    /// (`freetype.dll`, `libfreetype-6.dll` or `freetype6.dll` on Windows,
    /// `libfreetype.so.6` on Linux and Android, `libfreetype.6.dylib` on Apple
    /// platforms) where the operating system searches for libraries.
    pub fn freetype_available() -> bool { freetype::available() }

    /// Loads FreeType from a file (a library shipped beside the application,
    /// say) unless a FreeType library is already in use; true when FreeType is
    /// available afterwards. Rust addition: the C++ library links FreeType at
    /// build time.
    pub fn load_freetype_library(path: impl AsRef<std::path::Path>) -> bool {
        super::freetype_sys::load_library(path.as_ref().as_os_str())
    }

    /// The version (major, minor, patch) of the FreeType library in use, or
    /// None when FreeType is unavailable. Rust addition.
    pub fn freetype_version() -> Option<(i32, i32, i32)> { freetype::version() }

    // -----------------------------------------------------------------------
    // Custom rectangles
    // -----------------------------------------------------------------------

    /// Reserves a rectangle in the atlas, optionally with RGBA pixels (w*h*4)
    /// copied on every build.
    pub fn add_custom_rect(&mut self, width: u32, height: u32, rgba: &[u8]) -> FontAtlasRectId {
        if width == 0 || height == 0 || width > 2048 || height > 2048 { return FONT_ATLAS_RECT_INVALID; }
        if !rgba.is_empty() && rgba.len() != width as usize * height as usize * 4 { return FONT_ATLAS_RECT_INVALID; }
        let slot = match self.rects.iter().position(|r| !r.alive) {
            Some(s) => s,
            None => {
                if self.rects.len() >= 65536 { return FONT_ATLAS_RECT_INVALID; }
                self.rects.push(CustomRect::default());
                self.rects.len() - 1
            }
        };
        self.rects[slot] = CustomRect { alive: true, w: width, h: height, rgba: rgba.to_vec(), ..Default::default() };
        self.built = false;
        slot as FontAtlasRectId
    }

    pub fn remove_custom_rect(&mut self, id: FontAtlasRectId) {
        if id < 0 || id as usize >= self.rects.len() { return; }
        self.rects[id as usize] = CustomRect::default();
        self.built = false;
    }

    /// Position and UVs of a packed custom rectangle.
    pub fn get_custom_rect(&self, id: FontAtlasRectId) -> Option<FontAtlasRect> {
        if id < 0 || id as usize >= self.rects.len() { return None; }
        let r = &self.rects[id as usize];
        if !r.alive || !r.packed || self.tex_width == 0 { return None; }
        let tw = self.tex_width as f32;
        let th = self.tex_height as f32;
        Some(FontAtlasRect {
            x: r.x, y: r.y, w: r.w, h: r.h,
            uv0: Vec2::new(r.x as f32 / tw, r.y as f32 / th),
            uv1: Vec2::new((r.x + r.w) as f32 / tw, (r.y + r.h) as f32 / th),
        })
    }

    /// Replaces a custom rectangle's pixels (in place when already packed).
    pub fn set_custom_rect_pixels(&mut self, id: FontAtlasRectId, rgba: &[u8]) -> bool {
        if id < 0 || id as usize >= self.rects.len() { return false; }
        let built = self.built;
        let tw = self.tex_width as usize;
        let r = &mut self.rects[id as usize];
        if !r.alive || rgba.len() != r.w as usize * r.h as usize * 4 { return false; }
        r.rgba = rgba.to_vec();
        if r.packed && built {
            for row in 0..r.h as usize {
                let dst = ((r.y as usize + row) * tw + r.x as usize) * 4;
                let src = row * r.w as usize * 4;
                self.pixel_data[dst..dst + r.w as usize * 4].copy_from_slice(&r.rgba[src..src + r.w as usize * 4]);
            }
            self.version += 1;
        }
        true
    }

    /// A custom rect that is also a glyph of `font_index` (e.g. an icon at U+E000).
    #[allow(clippy::too_many_arguments)]
    pub fn add_custom_glyph(&mut self, font_index: usize, codepoint: u32, width: u32, height: u32, advance_x: f32,
                            offset: Vec2, rgba: &[u8]) -> FontAtlasRectId {
        if font_index >= self.fonts.len() || codepoint == 0 || codepoint > 0x10FFFF || !advance_x.is_finite()
            || !offset.x.is_finite() || !offset.y.is_finite()
        {
            return FONT_ATLAS_RECT_INVALID;
        }
        let id = self.add_custom_rect(width, height, rgba);
        if id == FONT_ATLAS_RECT_INVALID { return id; }
        let r = &mut self.rects[id as usize];
        r.is_glyph = true;
        r.font = font_index;
        r.codepoint = codepoint;
        r.advance_x = advance_x;
        r.offset = offset;
        id
    }

    /// Centres a custom glyph on its font's line box (applied at build time).
    pub fn set_custom_glyph_line_centered(&mut self, id: FontAtlasRectId, centered: bool) -> bool {
        if id < 0 || id as usize >= self.rects.len() { return false; }
        let r = &mut self.rects[id as usize];
        if !r.alive || !r.is_glyph { return false; }
        r.line_centered = centered;
        true
    }

    // -----------------------------------------------------------------------
    // Build
    // -----------------------------------------------------------------------

    fn finish_glyph(g: &mut Glyph, cfg: &SourceConfig, advance: f32, mut x0: f32) {
        let original = advance;
        let mut advance = clampf(advance, cfg.glyph_min_advance_x, maxf(cfg.glyph_min_advance_x, cfg.glyph_max_advance_x));
        if advance != original {
            let shift = (advance - original) * 0.5;
            x0 += if cfg.pixel_snap { shift.floor() } else { shift };
        }
        advance += cfg.glyph_extra_advance_x;
        g.advance_x = advance;
        g.offset.x = x0 + if cfg.pixel_snap { cfg.glyph_offset.x.round() } else { cfg.glyph_offset.x };
    }

    /// Rasterizes every glyph once and packs everything tallest-first into the
    /// smallest atlas (256 to 4096 rows) that fits.
    pub fn build(&mut self) -> Result<(), FontError> {
        if self.fonts.is_empty() { self.add_default_font(DEFAULT_FONT_SIZE); }
        let use_ft = self.rasterizer == FontRasterizer::FreeType && freetype::available();

        // ---- Phase 1: rasterize every glyph once
        let mut pending: Vec<PendingBitmap> = Vec::new();
        for fi in 0..self.fonts.len() {
            let font = &mut self.fonts[fi];
            font.glyph_map.clear();
            font.fallback = None;
            for si in 0..font.sources.len() {
                let first = si == 0;
                let src = &font.sources[si];
                let cfg = src.config.clone();
                let mul = cfg.rasterizer_multiply;
                let shade = |a: u8| -> u8 {
                    if mul == 1.0 { a } else { (255.0f32.min(a as f32 * mul + 0.5)) as u8 }
                };
                let off_y = if cfg.pixel_snap { cfg.glyph_offset.y.round() } else { cfg.glyph_offset.y };

                if src.is_default {
                    let scale = font.font_size / DEFAULT_FONT_SIZE;
                    if first {
                        font.ascent = (DEFAULT_FONT_ASCENT * scale).ceil();
                        font.descent = -(DEFAULT_FONT_DESCENT * scale).ceil();
                        font.line_height = ((DEFAULT_FONT_ASCENT + DEFAULT_FONT_DESCENT) * scale).ceil();
                    }
                    for dg in DEFAULT_GLYPHS.iter() {
                        if font.glyph_map.contains_key(&dg.cp) { continue; }
                        let mut g = Glyph { codepoint: dg.cp, ..Default::default() };
                        Self::finish_glyph(&mut g, &cfg, (dg.advance * scale).round(), dg.x_off as f32 * scale);
                        g.offset.y = dg.y_off as f32 * scale + font.ascent + off_y;
                        let (mut gw, mut gh) = (0u32, 0u32);
                        if dg.w > 0 && dg.h > 0 {
                            gw = core::cmp::max(1, (dg.w as f32 * scale).round() as i64 as u32);
                            gh = core::cmp::max(1, (dg.h as f32 * scale).round() as i64 as u32);
                        }
                        if gw > 0 && gh > 0 {
                            let mut alpha = vec![0u8; gw as usize * gh as usize];
                            for r in 0..gh {
                                for c in 0..gw {
                                    let sx = core::cmp::min(dg.w as u32 - 1, (c as f32 / scale) as u32);
                                    let sy = core::cmp::min(dg.h as u32 - 1, (r as f32 / scale) as u32);
                                    let bit = dg.bit_offset as usize + sy as usize * dg.w as usize + sx as usize;
                                    let byte = DEFAULT_FONT_BITS[bit / 2];
                                    let v = if bit & 1 != 0 { byte >> 4 } else { byte & 0x0F };
                                    alpha[r as usize * gw as usize + c as usize] = shade(v * 17);
                                }
                            }
                            g.size = Vec2::new(gw as f32, gh as f32);
                            pending.push(PendingBitmap { w: gw, h: gh, alpha, rgba_rect: None, font: fi, codepoint: dg.cp, rect: None, x: 0, y: 0 });
                        }
                        font.glyph_map.insert(dg.cp, g);
                    }
                    continue;
                }

                // FreeType path (also the only path for CFF fonts the built-in parser rejects).
                let info_r = tt_init_font(&src.data);
                let face = if use_ft || info_r.is_err() {
                    freetype::open_face(&src.data, cfg.size_pixels, cfg.freetype_flags)
                } else {
                    None
                };
                if let Some(mut face) = face {
                    let (asc, desc, gap) = face.metrics();
                    if first {
                        font.ascent = asc.round();
                        font.descent = desc.round();
                        font.line_height = (asc - desc + gap).ceil();
                    }
                    let ascent = font.ascent;
                    let mut ri = 0usize;
                    while ri + 1 < src.ranges.len() && src.ranges[ri] != 0 {
                        let (lo, hi) = (src.ranges[ri], src.ranges[ri + 1]);
                        let mut cp = lo;
                        while cp <= hi {
                            let wanted = !font.glyph_map.contains_key(&cp) && !in_ranges(&src.exclude, cp);
                            if wanted {
                                if let Some((ras, adv)) = face.render_glyph(cp) {
                                    let mut g = Glyph { codepoint: cp, ..Default::default() };
                                    Self::finish_glyph(&mut g, &cfg, if cfg.pixel_snap { adv.round() } else { adv }, ras.x0 as f32);
                                    g.offset.y = ras.y0 as f32 + ascent + off_y;
                                    if ras.width > 0 && ras.height > 0 {
                                        let alpha = ras.pixels.iter().map(|&a| shade(a)).collect();
                                        g.size = Vec2::new(ras.width as f32, ras.height as f32);
                                        pending.push(PendingBitmap { w: ras.width, h: ras.height, alpha, rgba_rect: None, font: fi, codepoint: cp, rect: None, x: 0, y: 0 });
                                    }
                                    font.glyph_map.insert(cp, g);
                                }
                            }
                            if cp == u32::MAX { break; }
                            cp += 1;
                        }
                        ri += 2;
                    }
                    continue;
                }
                let Ok(info) = info_r else { continue }; // unreadable source: skip it rather than fail the whole atlas
                let scale = tt_scale_for_pixel_height(&info, cfg.size_pixels);
                if first {
                    font.ascent = (info.ascender as f32 * scale).round();
                    font.descent = (info.descender as f32 * scale).round();
                    font.line_height = ((info.ascender as i32 - info.descender as i32 + info.line_gap as i32) as f32 * scale).ceil();
                }
                let ascent = font.ascent;
                let mut ri = 0usize;
                while ri + 1 < src.ranges.len() && src.ranges[ri] != 0 {
                    let (lo, hi) = (src.ranges[ri], src.ranges[ri + 1]);
                    let mut cp = lo;
                    loop {
                        if cp > hi { break; }
                        let wanted = !font.glyph_map.contains_key(&cp) && !in_ranges(&src.exclude, cp);
                        if wanted {
                            let gi = tt_find_glyph_index(&info, cp);
                            if gi != 0 || cp == ' ' as u32 {
                                let mut g = Glyph { codepoint: cp, ..Default::default() };
                                let adv = tt_get_glyph_metrics(&info, gi).advance_width as f32 * scale;
                                let outline = tt_get_glyph_outline(&info, gi);
                                let ras = rasterize_glyph(&outline, scale, 0.0, 0.0, 1);
                                Self::finish_glyph(&mut g, &cfg, if cfg.pixel_snap { adv.round() } else { adv }, ras.x0 as f32);
                                g.offset.y = ras.y0 as f32 + ascent + off_y;
                                if ras.width > 0 && ras.height > 0 {
                                    let alpha = ras.pixels.iter().map(|&a| shade(a)).collect();
                                    g.size = Vec2::new(ras.width as f32, ras.height as f32);
                                    pending.push(PendingBitmap { w: ras.width, h: ras.height, alpha, rgba_rect: None, font: fi, codepoint: cp, rect: None, x: 0, y: 0 });
                                }
                                font.glyph_map.insert(cp, g);
                            }
                        }
                        if cp == u32::MAX { break; }
                        cp += 1;
                    }
                    ri += 2;
                }
            }
        }

        // Custom rects / glyphs
        for (i, r) in self.rects.iter_mut().enumerate() {
            r.packed = false;
            if !r.alive { continue; }
            pending.push(PendingBitmap {
                w: r.w, h: r.h, alpha: Vec::new(),
                rgba_rect: if r.rgba.is_empty() { None } else { Some(i) },
                font: 0, codepoint: 0, rect: Some(i), x: 0, y: 0,
            });
        }

        // ---- Phase 2: pack tallest-first (stable) into the smallest atlas that fits
        let mut order: Vec<usize> = (0..pending.len()).collect();
        order.sort_by(|&a, &b| {
            let (pa, pb) = (&pending[a], &pending[b]);
            if pa.h != pb.h { pb.h.cmp(&pa.h) } else { pb.w.cmp(&pa.w) }
        });

        let mut atlas_h = 256u32;
        while atlas_h <= 4096 {
            let atlas_w = if atlas_h <= 512 { 512 } else { atlas_h };
            let mut packer = AtlasPacker::default();
            packer.init(atlas_w, atlas_h);
            let Some((wx, wy)) = packer.pack(3, 3) else { atlas_h *= 2; continue };
            let mut full = false;
            for &idx in &order {
                let pb = &mut pending[idx];
                match packer.pack(pb.w, pb.h) {
                    Some((x, y)) => { pb.x = x; pb.y = y; }
                    None => { full = true; break; }
                }
            }
            if full { atlas_h *= 2; continue; }

            // ---- Phase 3: blit and assign UVs
            let out_h = if self.flags.intersects(FontAtlasFlags::NO_POWER_OF_TWO_HEIGHT) {
                atlas_h.min(core::cmp::max(4, (packer.used_height() + 3) & !3u32))
            } else {
                atlas_h
            };
            self.tex_width = atlas_w;
            self.tex_height = out_h;
            self.pixel_data.clear();
            self.pixel_data.resize(atlas_w as usize * out_h as usize * 4, 0);
            let tw = atlas_w as f32;
            let th = out_h as f32;
            for r in 0..3u32 {
                for c in 0..3u32 {
                    let p = (((wy + r) as usize) * atlas_w as usize + (wx + c) as usize) * 4;
                    self.pixel_data[p..p + 4].copy_from_slice(&[255, 255, 255, 255]);
                }
            }
            self.white_uv = Vec2::new((wx as f32 + 1.5) / tw, (wy as f32 + 1.5) / th);

            for pb in &pending {
                for r in 0..pb.h {
                    for c in 0..pb.w {
                        let p = (((pb.y + r) as usize) * atlas_w as usize + (pb.x + c) as usize) * 4;
                        if pb.rect.is_some() {
                            if let Some(ri) = pb.rgba_rect {
                                let s = ((r as usize) * pb.w as usize + c as usize) * 4;
                                self.pixel_data[p..p + 4].copy_from_slice(&self.rects[ri].rgba[s..s + 4]);
                            }
                        } else {
                            self.pixel_data[p] = 255;
                            self.pixel_data[p + 1] = 255;
                            self.pixel_data[p + 2] = 255;
                            self.pixel_data[p + 3] = pb.alpha[r as usize * pb.w as usize + c as usize];
                        }
                    }
                }
                let uv0 = Vec2::new(pb.x as f32 / tw, pb.y as f32 / th);
                let uv1 = Vec2::new((pb.x + pb.w) as f32 / tw, (pb.y + pb.h) as f32 / th);
                if let Some(ri) = pb.rect {
                    let cr = &mut self.rects[ri];
                    cr.packed = true;
                    cr.x = pb.x;
                    cr.y = pb.y;
                    if cr.is_glyph && cr.font < self.fonts.len() {
                        let fd = &self.fonts[cr.font];
                        let offset = if cr.line_centered {
                            Vec2::new(cr.offset.x, ((fd.line_height - cr.h as f32) * 0.5 + cr.offset.y).floor())
                        } else {
                            Vec2::new(cr.offset.x, cr.offset.y + fd.ascent)
                        };
                        let g = Glyph {
                            codepoint: cr.codepoint, advance_x: cr.advance_x, offset,
                            size: Vec2::new(cr.w as f32, cr.h as f32), uv_min: uv0, uv_max: uv1,
                        };
                        let (font, cp) = (cr.font, cr.codepoint);
                        self.fonts[font].glyph_map.insert(cp, g);
                    }
                } else if let Some(g) = self.fonts[pb.font].glyph_map.get_mut(&pb.codepoint) {
                    g.uv_min = uv0;
                    g.uv_max = uv1;
                }
            }

            for font in &mut self.fonts {
                font.fallback = None;
                for cp in [font.fallback_char, 0xFFFD, '?' as u32, ' ' as u32] {
                    if cp == 0 { continue; }
                    if font.glyph_map.contains_key(&cp) {
                        font.fallback = Some(cp);
                        break;
                    }
                }
            }
            self.built = true;
            self.version += 1;
            self.destroyed = false;
            return Ok(());
        }
        Err(FontError::AtlasFull)
    }

    // -----------------------------------------------------------------------
    // Queries
    // -----------------------------------------------------------------------

    /// Atlas texture, RGBA8.
    pub fn pixel_data(&self) -> &[u8] { &self.pixel_data }
    /// Writable pixels (re-upload afterwards).
    pub fn pixel_data_mut(&mut self) -> &mut [u8] { &mut self.pixel_data }
    pub fn tex_width(&self) -> u32 { self.tex_width }
    pub fn tex_height(&self) -> u32 { self.tex_height }
    pub fn tex_id(&self) -> TextureId { self.tex_id }

    /// The renderer's texture for the atlas (or `NONE` after releasing it).
    pub fn set_tex_id(&mut self, id: TextureId) {
        self.tex_id = id;
        if id != TextureId::NONE {
            self.uploaded_version = self.version;
        } else if self.want_destroy {
            self.want_destroy = false;
            self.destroyed = true;
        }
    }

    /// Texture life cycle for renderers.
    pub fn tex_status(&self) -> TextureStatus {
        if self.want_destroy && self.tex_id != TextureId::NONE { return TextureStatus::WantDestroy; }
        if !self.built || self.destroyed { return TextureStatus::Destroyed; }
        if self.tex_id == TextureId::NONE {
            return if self.want_destroy { TextureStatus::Destroyed } else { TextureStatus::WantCreate };
        }
        if self.uploaded_version != self.version { TextureStatus::WantUpdates } else { TextureStatus::Ok }
    }

    /// Asks the renderer to release the texture.
    pub fn request_texture_destroy(&mut self) { self.want_destroy = true; }

    /// The texture in another format (Alpha8: one byte per pixel).
    pub fn pixel_data_as(&self, format: TextureFormat, out: &mut Vec<u8>) {
        match format {
            TextureFormat::Rgba32 => {
                out.clear();
                out.extend_from_slice(&self.pixel_data);
            }
            TextureFormat::Alpha8 => {
                out.clear();
                out.extend(self.pixel_data.chunks_exact(4).map(|p| p[3]));
            }
        }
    }

    /// Incremented by every successful build.
    pub fn version(&self) -> u32 { self.version }
    /// UV of a fully white texel (used by every solid primitive).
    pub fn white_pixel_uv(&self) -> Vec2 { self.white_uv }
    pub fn font_count(&self) -> usize { self.fonts.len() }
    pub fn is_built(&self) -> bool { self.built }

    fn raw_glyph(&self, font_index: usize, mut codepoint: u32) -> Option<&Glyph> {
        let f = self.fonts.get(font_index)?;
        if let Some(&to) = f.remap.get(&codepoint) { codepoint = to; }
        f.glyph_map.get(&codepoint)
    }

    /// Glyph without falling back, scaled by the render scale.
    pub fn find_glyph_no_fallback(&self, font_index: usize, codepoint: u32) -> Option<Glyph> {
        self.raw_glyph(font_index, codepoint).map(|g| Self::scaled(*g, self.scale_for(font_index)))
    }

    /// Glyph with remaps applied, falling back to the font's fallback
    /// character (its own, U+FFFD, '?', ' '), scaled by the render scale.
    pub fn find_glyph(&self, font_index: usize, codepoint: u32) -> Option<Glyph> {
        if let Some(g) = self.raw_glyph(font_index, codepoint) { return Some(Self::scaled(*g, self.scale_for(font_index))); }
        let f = self.fonts.get(font_index)?;
        let fb = f.fallback?;
        f.glyph_map.get(&fb).map(|g| Self::scaled(*g, self.scale_for(font_index)))
    }

    /// Scales every metric and glyph handed out (1 = baked size). Non-finite or
    /// non-positive becomes 1; the rest is clamped to 0.05..32.
    pub fn set_render_scale(&mut self, scale: f32) {
        self.render_scale = if scale.is_finite() && scale > 0.0 { clampf(scale, 0.05, 32.0) } else { 1.0 };
    }
    pub fn render_scale(&self) -> f32 { self.render_scale }

    /// True if the font's sources provide this codepoint (works before build()).
    pub fn is_glyph_in_font(&self, font_index: usize, codepoint: u32) -> bool {
        let Some(f) = self.fonts.get(font_index) else { return false };
        if self.built { return f.glyph_map.contains_key(&codepoint); }
        if self.rects.iter().any(|r| r.alive && r.is_glyph && r.font == font_index && r.codepoint == codepoint) { return true; }
        for src in &f.sources {
            if src.is_default {
                if default_font_has(codepoint) { return true; }
                continue;
            }
            if !in_ranges(&src.ranges, codepoint) || in_ranges(&src.exclude, codepoint) { continue; }
            if let Ok(info) = tt_init_font(&src.data) {
                if tt_find_glyph_index(&info, codepoint) != 0 { return true; }
            } else if let Some(face) = freetype::open_face(&src.data, src.config.size_pixels, 0) {
                if face.has_glyph(codepoint) { return true; }
            }
        }
        false
    }

    pub fn get_char_advance(&self, font_index: usize, codepoint: u32) -> f32 {
        self.find_glyph(font_index, codepoint).map_or(0.0, |g| g.advance_x)
    }

    /// Display `from` with the glyph of `to` (from == to removes the remap).
    pub fn add_remap_char(&mut self, font_index: usize, from: u32, to: u32) {
        if font_index >= self.fonts.len() || from > 0x10FFFF || to > 0x10FFFF { return; }
        let remap = &mut self.fonts[font_index].remap;
        if from == to {
            remap.remove(&from);
            return;
        }
        if remap.len() >= 4096 && !remap.contains_key(&from) { return; }
        remap.insert(from, to);
    }

    pub fn set_fallback_char(&mut self, font_index: usize, codepoint: u32) {
        if font_index >= self.fonts.len() || codepoint > 0x10FFFF { return; }
        let f = &mut self.fonts[font_index];
        f.fallback_char = codepoint;
        if f.glyph_map.contains_key(&codepoint) { f.fallback = Some(codepoint); }
    }

    pub fn get_font_size(&self, i: usize) -> f32 { self.fonts.get(i).map_or(0.0, |f| f.font_size * self.scale_for(i)) }
    pub fn get_line_height(&self, i: usize) -> f32 { self.fonts.get(i).map_or(0.0, |f| f.line_height * self.scale_for(i)) }
    pub fn get_ascent(&self, i: usize) -> f32 { self.fonts.get(i).map_or(0.0, |f| f.ascent * self.scale_for(i)) }
    pub fn get_descent(&self, i: usize) -> f32 { self.fonts.get(i).map_or(0.0, |f| f.descent * self.scale_for(i)) }
    pub fn get_font_name(&self, i: usize) -> &str { self.fonts.get(i).map_or("", |f| f.name.as_str()) }
    pub fn glyph_count(&self, i: usize) -> usize { self.fonts.get(i).map_or(0, |f| f.glyph_map.len()) }

    /// Clears fonts, custom rects and texture data.
    pub fn clear(&mut self) {
        self.fonts.clear();
        self.rects.clear();
        self.pixel_data.clear();
        self.tex_width = 0;
        self.tex_height = 0;
        self.tex_id = TextureId::NONE;
        self.built = false;
    }

    // -----------------------------------------------------------------------
    // Glyph range presets (0-terminated pairs)
    // -----------------------------------------------------------------------

    pub fn glyph_ranges_default() -> &'static [u32] { &[0x0020, 0x00FF, 0] }
    pub fn glyph_ranges_greek() -> &'static [u32] { &[0x0020, 0x00FF, 0x0370, 0x03FF, 0] }
    pub fn glyph_ranges_korean() -> &'static [u32] { &[0x0020, 0x00FF, 0x3131, 0x3163, 0xAC00, 0xD7A3, 0xFFFD, 0xFFFD, 0] }
    pub fn glyph_ranges_chinese_full() -> &'static [u32] {
        &[0x0020, 0x00FF, 0x2000, 0x206F, 0x3000, 0x30FF, 0x31F0, 0x31FF, 0xFF00, 0xFFEF, 0xFFFD, 0xFFFD, 0x4E00, 0x9FAF, 0]
    }
    pub fn glyph_ranges_chinese_simplified_common() -> &'static [u32] {
        static R: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
        R.get_or_init(|| unpack_cjk(&CHINESE_SIMPLIFIED_COMMON_BASE, &CHINESE_SIMPLIFIED_COMMON_OFFSETS))
    }
    pub fn glyph_ranges_japanese() -> &'static [u32] {
        static R: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
        R.get_or_init(|| unpack_cjk(&JAPANESE_BASE, &JAPANESE_OFFSETS))
    }
    pub fn glyph_ranges_cyrillic() -> &'static [u32] { &[0x0020, 0x00FF, 0x0400, 0x052F, 0x2DE0, 0x2DFF, 0xA640, 0xA69F, 0] }
    pub fn glyph_ranges_thai() -> &'static [u32] { &[0x0020, 0x00FF, 0x2010, 0x205E, 0x0E00, 0x0E7F, 0] }
    pub fn glyph_ranges_vietnamese() -> &'static [u32] {
        &[0x0020, 0x00FF, 0x0102, 0x0103, 0x0110, 0x0111, 0x0128, 0x0129, 0x0168, 0x0169,
          0x01A0, 0x01A1, 0x01AF, 0x01B0, 0x1EA0, 0x1EF9, 0]
    }
}

fn unpack_cjk(base: &[u32], offsets: &[u16]) -> Vec<u32> {
    let mut r: Vec<u32> = base.to_vec();
    r.reserve(offsets.len() * 2 + 1);
    let mut cp = 0x4E00u32;
    for &off in offsets {
        cp += off as u32;
        r.push(cp);
        r.push(cp);
    }
    r.push(0);
    r
}

/// Collects codepoints and turns them into a range list (`VgGlyphRangesBuilder`).
#[derive(Clone, Debug, Default)]
pub struct GlyphRangesBuilder {
    used: Vec<u64>,
}

impl GlyphRangesBuilder {
    pub fn clear(&mut self) { self.used.clear(); }
    pub fn get_bit(&self, c: u32) -> bool {
        let w = (c / 64) as usize;
        w < self.used.len() && (self.used[w] >> (c % 64)) & 1 != 0
    }
    pub fn set_bit(&mut self, c: u32) {
        if c == 0 || c > 0x10FFFF { return; }
        let w = (c / 64) as usize;
        if w >= self.used.len() { self.used.resize(w + 1, 0); }
        self.used[w] |= 1u64 << (c % 64);
    }
    pub fn add_char(&mut self, c: u32) { self.set_bit(c); }
    pub fn add_text(&mut self, utf8: &str) {
        let b = utf8.as_bytes();
        let mut p = 0;
        while p < b.len() {
            let cp = super::layout::utf8_decode(b, &mut p);
            self.set_bit(cp);
        }
    }
    pub fn add_ranges(&mut self, ranges: &[u32]) {
        let mut i = 0usize;
        while i + 1 < ranges.len() && ranges[i] != 0 && i + 1 < MAX_RANGE_ENTRIES {
            let mut c = ranges[i];
            while c <= ranges[i + 1] && c <= 0x10FFFF {
                self.set_bit(c);
                c += 1;
            }
            i += 2;
        }
    }
    /// Ranges terminated by 0 (pairs of inclusive [first, last]).
    pub fn build_ranges(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let limit = (self.used.len() * 64) as u32;
        let mut c = 1u32;
        while c < limit {
            if !self.get_bit(c) {
                c += 1;
                continue;
            }
            let start = c;
            while c + 1 < limit && self.get_bit(c + 1) { c += 1; }
            out.push(start);
            out.push(c);
            c += 1;
        }
        out.push(0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::truetype::tests::tiny_font;

    #[test]
    fn default_font_builds() {
        let mut a = FontAtlas::new();
        assert_eq!(a.tex_status(), TextureStatus::Destroyed);
        a.build().unwrap();
        assert_eq!((a.tex_width(), a.tex_height()), (512, 256));
        assert_eq!(a.font_count(), 1);
        assert_eq!(a.get_line_height(0), 18.0);
        assert_eq!(a.get_ascent(0), 14.0);
        let g = a.find_glyph(0, 'A' as u32).unwrap();
        assert!(g.size.x > 0.0 && g.uv_max.x > g.uv_min.x);
        // Missing glyph falls back to '?'.
        assert_eq!(a.find_glyph(0, 0x4E00).unwrap().codepoint, '?' as u32);
        assert!(a.find_glyph_no_fallback(0, 0x4E00).is_none());
        assert_eq!(a.tex_status(), TextureStatus::WantCreate);
        a.set_tex_id(TextureId(1));
        assert_eq!(a.tex_status(), TextureStatus::Ok);
        a.request_texture_destroy();
        assert_eq!(a.tex_status(), TextureStatus::WantDestroy);
        a.set_tex_id(TextureId::NONE);
        assert_eq!(a.tex_status(), TextureStatus::Destroyed);
    }

    #[test]
    fn render_scale_and_lock() {
        let mut a = FontAtlas::new();
        a.build().unwrap();
        let base = a.find_glyph(0, 'W' as u32).unwrap();
        a.set_render_scale(2.0);
        assert_eq!(a.find_glyph(0, 'W' as u32).unwrap().advance_x, base.advance_x * 2.0);
        assert_eq!(a.get_line_height(0), 36.0);
        a.set_render_scale(f32::NAN);
        assert_eq!(a.render_scale(), 1.0);
    }

    #[test]
    fn ttf_font_and_custom_glyph() {
        let bytes = tiny_font();
        let mut a = FontAtlas::new();
        a.add_default_font(14.0);
        let cfg = FontConfig { ttf_data: &bytes, size_pixels: 20.0, name: "tiny", ..Default::default() };
        let fi = a.add_font(&cfg).unwrap();
        assert_eq!(fi, 1);
        assert!(a.is_glyph_in_font(1, 'A' as u32));
        assert!(!a.is_glyph_in_font(1, 'B' as u32));
        let px = vec![200u8; 4 * 4 * 4];
        let id = a.add_custom_glyph(1, 0xE000, 4, 4, 6.0, Vec2::ZERO, &px);
        assert!(id >= 0);
        a.build().unwrap();
        let g = a.find_glyph(1, 'A' as u32).unwrap();
        assert_eq!(g.advance_x, 12.0);
        let icon = a.find_glyph(1, 0xE000).unwrap();
        assert_eq!(icon.size, Vec2::new(4.0, 4.0));
        let r = a.get_custom_rect(id).unwrap();
        let p = ((r.y as usize) * a.tex_width() as usize + r.x as usize) * 4;
        assert_eq!(&a.pixel_data()[p..p + 4], &[200, 200, 200, 200]);
        assert_eq!(a.get_font_name(1), "tiny");
        assert!(a.remove_font(0));
        assert_eq!(a.font_count(), 1);
    }

    #[test]
    fn rejects_bad_configs() {
        let mut a = FontAtlas::new();
        assert_eq!(a.add_font(&FontConfig::default()), Err(FontError::InvalidData));
        let bytes = tiny_font();
        let bad = FontConfig { ttf_data: &bytes, size_pixels: 0.5, ..Default::default() };
        assert_eq!(a.add_font(&bad), Err(FontError::InvalidData));
        let nan = FontConfig { ttf_data: &bytes, glyph_offset: Vec2::new(f32::NAN, 0.0), ..Default::default() };
        assert_eq!(a.add_font(&nan), Err(FontError::InvalidData));
        assert_eq!(a.add_custom_rect(0, 4, &[]), FONT_ATLAS_RECT_INVALID);
        assert_eq!(a.add_custom_rect(2, 2, &[0; 3]), FONT_ATLAS_RECT_INVALID);
        // FreeType only when a FreeType library is found; the choice is kept otherwise.
        if a.set_rasterizer(FontRasterizer::FreeType) {
            assert!(FontAtlas::freetype_available());
            assert_eq!(a.rasterizer(), FontRasterizer::FreeType);
        } else {
            assert_eq!(a.rasterizer(), FontRasterizer::Builtin);
        }
    }

    #[test]
    fn cff_fonts_need_freetype() {
        // The built-in parser rejects CFF outlines; FreeType (when found) opens them.
        let cff = crate::testing::cff_test_font();
        let mut a = FontAtlas::new();
        let r = a.add_font(&FontConfig { ttf_data: &cff, size_pixels: 20.0, ..Default::default() });
        if FontAtlas::freetype_available() {
            assert_eq!(r, Ok(0));
            assert!(a.is_glyph_in_font(0, 'A' as u32) && !a.is_glyph_in_font(0, 'B' as u32));
        } else {
            assert_eq!(r, Err(FontError::InvalidData));
        }
    }

    #[test]
    fn ranges_builder() {
        let mut b = GlyphRangesBuilder::default();
        b.add_text("abcx");
        b.add_char(0x4E00);
        assert_eq!(b.build_ranges(), vec![0x61, 0x63, 0x78, 0x78, 0x4E00, 0x4E00, 0]);
        let jp = FontAtlas::glyph_ranges_japanese();
        assert_eq!(*jp.last().unwrap(), 0);
        assert_eq!(jp.len(), 10 + 2999 * 2 + 1);
    }
}
