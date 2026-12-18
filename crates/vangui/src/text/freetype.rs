//! Optional FreeType rasterizer (port of `src/text/vg_freetype.vg`).
//!
//! What it does: opens a font with FreeType 2 and renders its glyphs, with
//! hinting, CFF / OpenType outlines, synthetic bold and oblique and
//! monochrome rendering (the `FREETYPE_FLAGS_*` bits of
//! `FontConfig::freetype_flags`). The atlas uses it for every source when
//! the rasterizer is `FontRasterizer::FreeType`, and for any source the
//! built-in TrueType parser rejects (CFF-flavoured OpenType).
//!
//! How it is used: `FontAtlas::build()`, `add_font()` and
//! `is_glyph_in_font()` open a face for the length of the call. Each face
//! owns its own `FT_Library`, so atlases on different threads never share
//! FreeType state.
//!
//! What it refuses: data under 12 bytes or over 2^31 - 1, sizes outside
//! (1, 512] px; glyph bitmaps over 2048 px come out blank; colour and LCD
//! bitmaps (never requested) fail the glyph.
//!
//! Rust differences: the C++ library links FreeType when built with
//! `VG_ENABLE_FREETYPE` and compiles stubs otherwise. VanGUI-RS has no
//! build-time dependency: FreeType 2 is loaded at run time the first time it
//! is needed (`freetype.dll`, `libfreetype-6.dll` or `freetype6.dll` on
//! Windows, `libfreetype.so.6` on Linux and Android, `libfreetype.6.dylib` on
//! Apple platforms), or from the file given to
//! `FontAtlas::load_freetype_library`. Without it every function reports
//! "unavailable", as the C++ stubs do.

use core::marker::PhantomData;
use core::ptr::null_mut;

use super::freetype_sys::*;
use super::rasterizer::RasterResult;
use crate::core::compat::{
    FREETYPE_FLAGS_BOLD, FREETYPE_FLAGS_FORCE_AUTO_HINT, FREETYPE_FLAGS_LIGHT_HINTING, FREETYPE_FLAGS_MONOCHROME,
    FREETYPE_FLAGS_MONO_HINTING, FREETYPE_FLAGS_NO_AUTO_HINT, FREETYPE_FLAGS_NO_HINTING, FREETYPE_FLAGS_OBLIQUE,
};
use crate::core::math::maxf;

/// One font opened with FreeType at one pixel size. FreeType reads the font
/// data in place, so the face borrows it.
pub(crate) struct FtFace<'a> {
    api: &'static FtApi,
    lib: FT_Library,
    face: FT_Face,
    flags: u32,
    load_flags: FT_Int32,
    _data: PhantomData<&'a [u8]>,
}

impl Drop for FtFace<'_> {
    fn drop(&mut self) {
        // SAFETY: `face` and `lib` were created by this value and are released once.
        unsafe {
            if !self.face.is_null() {
                (self.api.FT_Done_Face)(self.face);
            }
            if !self.lib.is_null() {
                (self.api.FT_Done_FreeType)(self.lib);
            }
        }
    }
}

/// True when a FreeType library is loaded (searched for on the first call).
pub(crate) fn available() -> bool { api().is_some() }

/// The loaded FreeType's version (major, minor, patch).
pub(crate) fn version() -> Option<(i32, i32, i32)> { api().map(|a| a.version) }

/// Opens `data` at `pixel_height` (ascender - descender, as the built-in
/// rasterizer) with the `FREETYPE_FLAGS_*` bits of `flags`.
pub(crate) fn open_face(data: &[u8], pixel_height: f32, flags: u32) -> Option<FtFace<'_>> {
    if data.len() < 12 || data.len() > 0x7FFF_FFFF || !(pixel_height > 1.0 && pixel_height <= 512.0) {
        return None;
    }
    let api = api()?;
    let mut f = FtFace { api, lib: null_mut(), face: null_mut(), flags: 0, load_flags: 0, _data: PhantomData };
    // SAFETY: FreeType calls on the library and face this value owns; `data`
    // outlives the face (the borrow above).
    unsafe {
        if (api.FT_Init_FreeType)(&mut f.lib) != 0 {
            f.lib = null_mut();
            return None;
        }
        if (api.FT_New_Memory_Face)(f.lib, data.as_ptr(), data.len() as FT_Long, 0, &mut f.face) != 0 {
            f.face = null_mut();
            return None;
        }
        if (api.FT_Select_Charmap)(f.face, FT_ENCODING_UNICODE) != 0 && (*f.face).num_charmaps == 0 {
            return None;
        }
        // REAL_DIM: ascender - descender == pixel_height (matches the built-in rasterizer).
        let mut req = FT_Size_RequestRec {
            type_: FT_SIZE_REQUEST_TYPE_REAL_DIM,
            width: 0,
            height: (pixel_height * 64.0) as FT_Long,
            horiResolution: 0,
            vertResolution: 0,
        };
        if (api.FT_Request_Size)(f.face, &mut req) != 0 {
            return None;
        }
    }
    f.flags = flags;
    let mut lf = FT_LOAD_NO_BITMAP;
    if flags & FREETYPE_FLAGS_NO_HINTING != 0 { lf |= FT_LOAD_NO_HINTING; }
    if flags & FREETYPE_FLAGS_NO_AUTO_HINT != 0 { lf |= FT_LOAD_NO_AUTOHINT; }
    if flags & FREETYPE_FLAGS_FORCE_AUTO_HINT != 0 { lf |= FT_LOAD_FORCE_AUTOHINT; }
    if flags & FREETYPE_FLAGS_LIGHT_HINTING != 0 {
        lf |= FT_LOAD_TARGET_LIGHT;
    } else if flags & FREETYPE_FLAGS_MONO_HINTING != 0 {
        lf |= FT_LOAD_TARGET_MONO;
    } else {
        lf |= FT_LOAD_TARGET_NORMAL;
    }
    f.load_flags = lf;
    Some(f)
}

impl FtFace<'_> {
    /// (ascent, descent (negative), line gap) in pixels.
    pub(crate) fn metrics(&self) -> (f32, f32, f32) {
        // SAFETY: an open face has a size object (FT_Request_Size succeeded).
        let m = unsafe { &(*(*self.face).size).metrics };
        let ascent = m.ascender as f32 / 64.0;
        let descent = m.descender as f32 / 64.0;
        let line_gap = maxf(0.0, m.height as f32 / 64.0 - (ascent - descent));
        (ascent, descent, line_gap)
    }

    pub(crate) fn has_glyph(&self, codepoint: u32) -> bool {
        // SAFETY: open face.
        unsafe { (self.api.FT_Get_Char_Index)(self.face, codepoint as FT_ULong) != 0 }
    }

    /// Renders `codepoint`: its coverage bitmap (empty for a blank glyph) and
    /// advance, or None when the font lacks it or FreeType fails.
    pub(crate) fn render_glyph(&mut self, codepoint: u32) -> Option<(RasterResult, f32)> {
        let api = self.api;
        // SAFETY: FreeType calls on the open face; the bitmap is read inside
        // the rows x |pitch| bytes FreeType rendered.
        unsafe {
            let gi = (api.FT_Get_Char_Index)(self.face, codepoint as FT_ULong);
            if gi == 0 && codepoint != ' ' as u32 {
                return None;
            }
            if (api.FT_Load_Glyph)(self.face, gi, self.load_flags) != 0 {
                return None;
            }
            let slot = (*self.face).glyph;
            if self.flags & FREETYPE_FLAGS_BOLD != 0 {
                (api.FT_GlyphSlot_Embolden)(slot);
            }
            if self.flags & FREETYPE_FLAGS_OBLIQUE != 0 {
                (api.FT_GlyphSlot_Oblique)(slot);
            }
            let mono = self.flags & FREETYPE_FLAGS_MONOCHROME != 0;
            if (api.FT_Render_Glyph)(slot, if mono { FT_RENDER_MODE_MONO } else { FT_RENDER_MODE_NORMAL }) != 0 {
                return None;
            }
            let advance_x = (*slot).advance.x as f32 / 64.0;

            let bm = &(*slot).bitmap;
            if bm.width == 0 || bm.rows == 0 || bm.width > 2048 || bm.rows > 2048 {
                return Some((RasterResult::default(), advance_x)); // blank (space) or absurd
            }
            let w = bm.width as usize;
            let mut out = RasterResult {
                pixels: vec![0u8; w * bm.rows as usize],
                width: bm.width,
                height: bm.rows,
                x0: (*slot).bitmap_left,
                y0: (*slot).bitmap_top.wrapping_neg(),
            };
            for y in 0..out.height as usize {
                let row = bm.buffer.offset(y as isize * bm.pitch as isize);
                let dst = &mut out.pixels[y * w..(y + 1) * w];
                if bm.pixel_mode == FT_PIXEL_MODE_MONO {
                    for (x, d) in dst.iter_mut().enumerate() {
                        *d = if *row.add(x >> 3) & (0x80u8 >> (x & 7)) != 0 { 255 } else { 0 };
                    }
                } else if bm.pixel_mode == FT_PIXEL_MODE_GRAY {
                    let src = core::slice::from_raw_parts(row, w);
                    if bm.num_grays == 256 {
                        dst.copy_from_slice(src);
                    } else {
                        let div = (bm.num_grays as u32).wrapping_sub(1).max(1);
                        for (d, &s) in dst.iter_mut().zip(src) {
                            *d = (s as u32 * 255 / div).min(255) as u8;
                        }
                    }
                } else {
                    return None; // colour / LCD bitmaps are not requested
                }
            }
            Some((out, advance_x))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_face_refuses_what_the_cpp_refuses() {
        // Checked before FreeType is even looked for, so these hold either way.
        assert!(open_face(&[0u8; 11], 16.0, 0).is_none());
        assert!(open_face(&[0u8; 64], 1.0, 0).is_none());
        assert!(open_face(&[0u8; 64], 512.5, 0).is_none());
        assert!(open_face(&[0u8; 64], f32::NAN, 0).is_none());
        // Not a font: FreeType (when present) rejects it too.
        assert!(open_face(&[0x55u8; 64], 16.0, 0).is_none());
    }

    #[test]
    fn version_is_reported_with_the_library() {
        assert_eq!(available(), version().is_some());
        if let Some((major, _, _)) = version() {
            assert_eq!(major, 2);
        }
    }
}
