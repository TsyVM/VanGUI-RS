//! Text: font atlas, TrueType parser, rasterizer, layout, compression,
//! markdown and translation catalogs.
pub mod compress;
pub(crate) mod default_font_data;
pub mod font;
pub(crate) mod freetype;
mod freetype_sys;
#[cfg(test)]
mod freetype_layout;
pub mod i18n;
pub(crate) mod glyph_ranges_data;
pub mod layout;
pub mod markdown;
pub mod rasterizer;
pub mod truetype;
