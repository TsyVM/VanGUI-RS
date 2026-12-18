//! The FreeType rasterizer (`crates/vangui/src/text/freetype.rs`) with a real
//! FreeType library: `third_party/bin/freetype.dll` (FreeType 2.15.0 built
//! from source, see third_party/README.md), else one the system provides.
//! Each test prints why and returns early when no FreeType library is found.
//!
//! - The C++ parity test's FreeType branch (`font_freetype_rasterizer` in
//!   tests/test_parity.vg; the unit-test port only takes it when the system
//!   has FreeType).
//! - Every atlas of `tests/golden/freetype.txt`, bit for bit: the C++ library
//!   built with VG_ENABLE_FREETYPE against the same FreeType wrote it
//!   (the C++ reference build); same cases, same text format.
//! - A CFF font, which only the FreeType path can open.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use vangui::core::compat::*;
use vangui::text::font::{FontAtlas, FontConfig, FontRasterizer};
use vangui::Vec2;

fn root() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..") }

fn read_font(name: &str) -> Vec<u8> {
    std::fs::read(root().join("misc").join("fonts").join(name)).expect("bundled font")
}

/// Loads the repository's FreeType build, or falls back on the system's.
fn freetype() -> bool {
    let dll = root().join("third_party").join("bin").join("freetype.dll");
    if (cfg!(windows) && FontAtlas::load_freetype_library(&dll)) || FontAtlas::freetype_available() {
        return true;
    }
    eprintln!("no FreeType library ({} or the system's): skipped", dll.display());
    false
}

#[test]
fn cpp_parity_freetype_rasterizer() {
    if !freetype() {
        return;
    }
    let mut atlas = FontAtlas::new();
    assert!(atlas.set_rasterizer(FontRasterizer::FreeType));
    let roboto = read_font("Roboto-Medium.ttf");
    let mut cfg = FontConfig { ttf_data: &roboto, size_pixels: 20.0, ..Default::default() };
    let normal = atlas.add_font(&cfg);
    cfg.freetype_flags = FREETYPE_FLAGS_BOLD | FREETYPE_FLAGS_MONOCHROME;
    let bold = atlas.add_font(&cfg);
    let (normal, bold) = (normal.unwrap(), bold.unwrap());
    atlas.build().unwrap();
    let a = atlas.find_glyph_no_fallback(normal, 'A' as u32).unwrap();
    let ab = atlas.find_glyph_no_fallback(bold, 'A' as u32).unwrap();
    assert!(a.size.x > 0.0 && ab.size.x >= a.size.x);
    assert!((atlas.get_ascent(normal) - atlas.get_descent(normal) - 20.0).abs() <= 1.5);

    // Builtin and FreeType agree on layout metrics to within a pixel.
    let mut builtin = FontAtlas::new();
    cfg.freetype_flags = 0;
    assert!(builtin.add_font(&cfg).is_ok());
    builtin.build().unwrap();
    let b_a = builtin.find_glyph_no_fallback(0, 'A' as u32).unwrap();
    assert!((b_a.advance_x - a.advance_x).abs() <= 1.0);
}

struct Source {
    file: &'static str,
    size: f32,
    flags: u32,
    merge: bool,
    ranges: &'static [u32],
}

struct Case {
    name: &'static str,
    sources: Vec<Source>,
    multiply: f32,
    pixel_snap: bool,
    offset: Vec2,
    extra_advance: f32,
}

impl Case {
    fn new(name: &'static str, sources: Vec<Source>) -> Case {
        Case { name, sources, multiply: 1.0, pixel_snap: true, offset: Vec2::ZERO, extra_advance: 0.0 }
    }
}

const ASCII: &[u32] = &[0x20, 0x7E, 0];

fn src(file: &'static str, size: f32, flags: u32, merge: bool, ranges: &'static [u32]) -> Source {
    Source { file, size, flags, merge, ranges }
}

fn fnv1a64(d: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in d {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn hex(v: f32) -> String { format!("{:08x}", v.to_bits()) }

/// The text `write_freetype()` of the C++ reference program writes.
fn reference_text(version: (i32, i32, i32)) -> String {
    let mut karla = Case::new("karla_noautohint_shaded", vec![src("Karla-Regular.ttf", 16.0, FREETYPE_FLAGS_NO_AUTO_HINT, false, ASCII)]);
    karla.multiply = 1.6;
    karla.pixel_snap = false;
    karla.offset = Vec2::new(0.5, -1.25);
    karla.extra_advance = 0.75;
    let cases = vec![
        Case::new("roboto_normal", vec![src("Roboto-Medium.ttf", 20.0, FREETYPE_FLAGS_NONE, false, ASCII)]),
        Case::new("roboto_bold_mono", vec![src("Roboto-Medium.ttf", 20.0, FREETYPE_FLAGS_BOLD | FREETYPE_FLAGS_MONOCHROME, false, ASCII)]),
        Case::new("roboto_light_latin1", vec![src("Roboto-Medium.ttf", 20.0, FREETYPE_FLAGS_LIGHT_HINTING, false, &[])]),
        Case::new("roboto_nohint_oblique", vec![src("Roboto-Medium.ttf", 24.0, FREETYPE_FLAGS_NO_HINTING | FREETYPE_FLAGS_OBLIQUE, false, ASCII)]),
        Case::new("cousine_force_autohint", vec![src("Cousine-Regular.ttf", 15.0, FREETYPE_FLAGS_FORCE_AUTO_HINT, false, ASCII)]),
        Case::new("droid_monohint_mono", vec![src("DroidSans.ttf", 18.0, FREETYPE_FLAGS_MONO_HINTING | FREETYPE_FLAGS_MONOCHROME, false, ASCII)]),
        karla,
        Case::new("merged_fonts", vec![
            src("Cousine-Regular.ttf", 16.0, FREETYPE_FLAGS_NONE, false, ASCII),
            src("DroidSans.ttf", 16.0, FREETYPE_FLAGS_BOLD, true, &[0xA0, 0x17F, 0]),
            src("ProggyClean.ttf", 13.0, FREETYPE_FLAGS_NO_HINTING, false, ASCII),
        ]),
    ];
    let mut out = String::from(
        "# FreeType rasterizer reference: C++ VanGUI 2.0 font atlases\n\
         # built with VG_ENABLE_FREETYPE. Floats are f32 bit patterns; pixels an FNV-1a 64 hash.\n\
         # glyph line: codepoint advance_x offset.x offset.y size.x size.y uv_min.x uv_min.y uv_max.x uv_max.y\n",
    );
    let _ = writeln!(out, "freetype {}.{}.{}", version.0, version.1, version.2);
    for c in &cases {
        let mut atlas = FontAtlas::new();
        assert!(atlas.set_rasterizer(FontRasterizer::FreeType));
        for s in &c.sources {
            let bytes = read_font(s.file);
            let cfg = FontConfig {
                ttf_data: &bytes,
                size_pixels: s.size,
                freetype_flags: s.flags,
                merge_mode: s.merge,
                glyph_ranges: if s.ranges.is_empty() { None } else { Some(s.ranges) },
                rasterizer_multiply: c.multiply,
                pixel_snap: c.pixel_snap,
                glyph_offset: c.offset,
                glyph_extra_advance_x: c.extra_advance,
                ..Default::default()
            };
            assert!(atlas.add_font(&cfg).is_ok(), "{}: {}", c.name, s.file);
        }
        atlas.build().unwrap();
        let _ = write!(out, "case {}\natlas {} {} {:016x}\n", c.name, atlas.tex_width(), atlas.tex_height(), fnv1a64(atlas.pixel_data()));
        for fi in 0..atlas.font_count() {
            let _ = writeln!(out, "font {fi} {} {} {} {}", hex(atlas.get_ascent(fi)), hex(atlas.get_descent(fi)),
                             hex(atlas.get_line_height(fi)), atlas.glyph_count(fi));
            for cp in 0..=0x24Fu32 {
                let Some(g) = atlas.find_glyph_no_fallback(fi, cp) else { continue };
                let _ = writeln!(out, "{cp:04x} {} {} {} {} {} {} {} {} {}", hex(g.advance_x), hex(g.offset.x), hex(g.offset.y),
                                 hex(g.size.x), hex(g.size.y), hex(g.uv_min.x), hex(g.uv_min.y), hex(g.uv_max.x), hex(g.uv_max.y));
            }
        }
    }
    out
}

#[test]
fn freetype_atlases_match_the_cpp_library() {
    if !freetype() {
        return;
    }
    let version = FontAtlas::freetype_version().expect("loaded");
    let golden = std::fs::read_to_string(root().join("tests").join("golden").join("freetype.txt")).expect("tests/golden/freetype.txt");
    let ours = reference_text(version);
    let wanted = golden.lines().find(|l| l.starts_with("freetype ")).unwrap_or("");
    let loaded = format!("freetype {}.{}.{}", version.0, version.1, version.2);
    if wanted != loaded {
        eprintln!("golden made with {wanted}, {loaded} loaded (rendering differs between versions): comparison skipped");
        return;
    }
    let (g, o): (Vec<&str>, Vec<&str>) = (golden.lines().collect(), ours.lines().collect());
    let mut case = "";
    for (i, (a, b)) in g.iter().zip(&o).enumerate() {
        if let Some(name) = a.strip_prefix("case ") {
            case = name;
        }
        assert_eq!(b, a, "freetype.txt line {} (case {case}): Rust (left) differs from C++ (right)", i + 1);
    }
    assert_eq!(o.len(), g.len(), "line count");
}

#[test]
fn cff_fonts_go_through_freetype() {
    if !freetype() {
        return;
    }
    let cff = vangui::testing::cff_test_font();
    assert!(vangui::text::truetype::tt_init_font(&cff).is_err(), "the built-in parser rejects CFF");
    // The default (built-in) rasterizer still renders it: FreeType is the only way in.
    let mut atlas = FontAtlas::new();
    assert_eq!(atlas.rasterizer(), FontRasterizer::Builtin);
    let cfg = FontConfig { ttf_data: &cff, size_pixels: 20.0, ..Default::default() };
    let font = atlas.add_font(&cfg).expect("FreeType opens CFF");
    assert!(atlas.is_glyph_in_font(font, 'A' as u32), "FreeType cmap before build");
    assert!(!atlas.is_glyph_in_font(font, 'B' as u32));
    atlas.build().unwrap();
    // 1000 units per em, bbox -200..800: 20 px puts 16 above the baseline and 4 below.
    assert_eq!(atlas.get_ascent(font), 16.0);
    assert_eq!(atlas.get_descent(font), -4.0);
    let g = atlas.find_glyph_no_fallback(font, 'A' as u32).expect("A");
    assert_eq!(g.advance_x, 12.0);
    assert_eq!((g.size.x, g.size.y), (8.0, 14.0));
    assert_eq!((g.offset.x, g.offset.y), (2.0, 16.0 - 14.0));
    // The box lands on whole pixels: every pixel of it is fully covered.
    let (w, px) = (atlas.tex_width() as usize, atlas.pixel_data());
    let (x0, y0) = ((g.uv_min.x * w as f32).round() as usize, (g.uv_min.y * atlas.tex_height() as f32).round() as usize);
    for y in y0..y0 + 14 {
        for x in x0..x0 + 8 {
            assert_eq!(px[(y * w + x) * 4 + 3], 255, "alpha at ({x}, {y})");
        }
    }
    assert!(atlas.find_glyph_no_fallback(font, 'B' as u32).is_none());
}

#[test]
fn every_flag_changes_what_it_should() {
    if !freetype() {
        return;
    }
    let roboto = read_font("Roboto-Medium.ttf");
    let glyph = |flags: u32| {
        let mut atlas = FontAtlas::new();
        assert!(atlas.set_rasterizer(FontRasterizer::FreeType));
        let ranges = [0x52u32, 0x52, 0];
        atlas.add_font(&FontConfig { ttf_data: &roboto, size_pixels: 32.0, freetype_flags: flags, glyph_ranges: Some(&ranges), ..Default::default() }).unwrap();
        atlas.build().unwrap();
        let g = atlas.find_glyph_no_fallback(0, 'R' as u32).unwrap();
        let (w, tw, th) = (g.size.x as usize, atlas.tex_width() as f32, atlas.tex_height() as f32);
        let (x0, y0) = ((g.uv_min.x * tw).round() as usize, (g.uv_min.y * th).round() as usize);
        let mut alpha = Vec::new();
        for y in y0..y0 + g.size.y as usize {
            for x in x0..x0 + w {
                alpha.push(atlas.pixel_data()[(y * atlas.tex_width() as usize + x) * 4 + 3]);
            }
        }
        (g, alpha)
    };
    let (plain, plain_a) = glyph(FREETYPE_FLAGS_NONE);
    let (bold, _) = glyph(FREETYPE_FLAGS_BOLD);
    assert!(bold.size.x > plain.size.x && bold.advance_x > plain.advance_x, "bold is wider");
    let (oblique, _) = glyph(FREETYPE_FLAGS_OBLIQUE);
    assert!(oblique.size.x > plain.size.x && oblique.advance_x == plain.advance_x, "oblique slants, same advance");
    let (_, mono_a) = glyph(FREETYPE_FLAGS_MONOCHROME);
    assert!(mono_a.iter().all(|&a| a == 0 || a == 255), "monochrome: no grey");
    assert!(plain_a.iter().any(|&a| a != 0 && a != 255), "anti-aliased: grey edges");
    let (_, unhinted_a) = glyph(FREETYPE_FLAGS_NO_HINTING);
    assert_ne!(unhinted_a, plain_a, "hinting moves the outline");
}
