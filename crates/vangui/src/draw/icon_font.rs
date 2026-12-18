//! Icon-font code-point table (port of `src/draw/vg_icon_font.vg` and
//! `include/vangui/draw/vg_icon_font.h`).
//!
//! Maps icon names to Unicode code points for icon fonts. The built-in table
//! covers the common editor glyphs; projects add their own with
//! [`Context::icon_font_add`]. The table belongs to the context.

use crate::core::context::Context;

const DEFAULTS: [(&str, u32); 26] = [
    ("check", 0x2713), ("close", 0x2715), ("plus", 0x002B), ("minus", 0x2212), ("arrow_left", 0x2190), ("arrow_right", 0x2192),
    ("arrow_up", 0x2191), ("arrow_down", 0x2193), ("chevron_left", 0x2039), ("chevron_right", 0x203A), ("star", 0x2605),
    ("heart", 0x2665), ("gear", 0x2699), ("search", 0x2315), ("warning", 0x26A0), ("info", 0x2139), ("home", 0x2302),
    ("refresh", 0x21BB), ("lock", 0x1F512), ("unlock", 0x1F513), ("trash", 0x1F5D1), ("file", 0x1F4C4), ("folder", 0x1F4C1),
    ("user", 0x1F464), ("download", 0x21E9), ("upload", 0x21E7),
];

/// UTF-8 of a code point, written the way the C++ `append_utf8` does (no
/// validation: surrogates and out-of-range values are encoded as-is).
pub(crate) fn append_utf8(out: &mut Vec<u8>, cp: u32) {
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.push((0xC0 | (cp >> 6)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else if cp < 0x10000 {
        out.push((0xE0 | (cp >> 12)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    } else {
        out.push((0xF0 | (cp >> 18)) as u8);
        out.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
        out.push((0x80 | (cp & 0x3F)) as u8);
    }
}

impl Context {
    fn icon_font_defaults(&mut self) {
        let st = self.enh();
        if !st.icon_glyphs.is_empty() { return; }
        for (name, cp) in DEFAULTS { st.icon_glyphs.insert(name.to_string(), cp); }
    }

    /// Adds (or replaces) a named glyph.
    pub fn icon_font_add(&mut self, name: &str, codepoint: u32) {
        if name.is_empty() || codepoint == 0 { return; }
        self.icon_font_defaults();
        self.enh().icon_glyphs.insert(name.to_string(), codepoint);
    }

    /// The code point of a named glyph.
    pub fn icon_font_lookup(&mut self, name: &str) -> Option<u32> {
        self.icon_font_defaults();
        self.enh().icon_glyphs.get(name).copied()
    }

    /// UTF-8 glyph for `name`, or an empty string when unknown.
    pub fn icon_glyph(&mut self, name: &str) -> String {
        let Some(cp) = self.icon_font_lookup(name) else { return String::new() };
        match char::from_u32(cp) {
            Some(c) => c.to_string(),
            None => {
                let mut v = Vec::new();
                append_utf8(&mut v, cp);
                String::from_utf8_lossy(&v).into_owned()
            }
        }
    }

    pub fn icon_font_count(&mut self) -> i32 {
        self.icon_font_defaults();
        self.enh().icon_glyphs.len() as i32
    }

    pub fn icon_font_clear(&mut self) { self.enh().icon_glyphs.clear(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_defaults_and_additions() {
        let mut ctx = Context::new();
        assert_eq!(ctx.icon_font_count(), 26);
        assert_eq!(ctx.icon_glyph("check"), "\u{2713}");
        assert_eq!(ctx.icon_glyph("lock"), "\u{1F512}");
        assert_eq!(ctx.icon_glyph("nope"), "");
        ctx.icon_font_add("play", 0xE001);
        assert_eq!(ctx.icon_font_lookup("play"), Some(0xE001));
        ctx.icon_font_clear();
        assert_eq!(ctx.icon_font_count(), 26); // defaults come back on first use
    }
}
