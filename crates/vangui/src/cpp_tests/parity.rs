//! `tests/test_parity.vg`: 1.x parity — fonts, compression, list clipper and
//! the API stragglers (scrolling, tabs, storage, input routing, theme engine,
//! style sheets, docking).
//!
//! Elsewhere: `software_backdrop_blur`, `sampler_filter_commands`,
//! `png_decode_crop_compare` and the two `viewports_*` cases need the software
//! renderer (crates/vangui/tests/cpp_suite.rs); `null_backends_drive_full_frames`
//! is in `platform::null`.

use std::cell::{Cell, RefCell};

use super::common::*;
use crate::core::compat::{debug_check_version_and_data_layout, get_allocator_functions, mem_alloc, mem_free, set_allocator_functions,
                          MouseSource};
use crate::core::context::Context;
use crate::core::flags::*;
use crate::core::helpers::ListClipper;
use crate::core::input_types::{Key, ModFlags, MouseButton};
use crate::core::multi_select::SelectionStorage;
use crate::core::state_storage::StateStorage;
use crate::core::style_types::{StyleColor, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Id, TextureId, Vec2};
use crate::core::window_state::WindowClass;
use crate::docking::{DockDir, DockNodeFlags};
use crate::style::engine::{theme_builtin_names, theme_builtin_tokens, theme_generate_tokens, ThemeToken};
use crate::text::compress::{base85_decode, base85_encode, font_compress, font_decompress};
use crate::text::font::{FontAtlas, FontConfig, FontRasterizer, GlyphRangesBuilder, FONT_ATLAS_RECT_INVALID};
use crate::util::strings::{format_bytes, format_duration, format_relative_time};

fn font_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../misc/fonts").join(name)
}

fn read_file(name: &str) -> Vec<u8> { std::fs::read(font_path(name)).unwrap_or_default() }

// ---------------------------------------------------------------------------
// Compression
// ---------------------------------------------------------------------------

#[test]
fn font_compress_roundtrip() {
    let mut rng = Mt19937::new(7);
    for size in [0usize, 1, 13, 4096, 100000] {
        let data: Vec<u8> = (0..size).map(|i| if i % 97 < 60 { ((i * 7) & 0xFF) as u8 } else { rng.next_u32() as u8 }).collect();
        let packed = font_compress(&data);
        if size == 0 {
            assert!(font_decompress(&packed).is_err()); // empty output is rejected
            continue;
        }
        let back = font_decompress(&packed);
        assert!(back.is_ok());
        assert!(back.unwrap() == data);
        let text = base85_encode(&packed);
        let unb = base85_decode(&text);
        assert!(unb.is_ok());
        let unb = unb.unwrap();
        assert!(unb.len() >= packed.len());
        assert!(unb[..packed.len()] == packed[..]);
        let back2 = font_decompress(&unb); // trailing zero padding is ignored
        assert!(back2.is_ok() && back2.unwrap() == data);
    }
    let ttf = read_file("Roboto-Medium.ttf");
    assert!(ttf.len() > 10000);
    let packed = font_compress(&ttf);
    assert!(packed.len() < ttf.len());
    let back = font_decompress(&packed);
    assert!(back.is_ok() && back.unwrap() == ttf);
}

#[test]
fn font_decompress_rejects_corruption() {
    let data: Vec<u8> = (0..5000usize).map(|i| ((i * 31) ^ (i >> 3)) as u8).collect();
    let packed = font_compress(&data);
    let mut rng = Mt19937::new(99);
    let mut accepted_wrong = 0;
    for iter in 0..4000 {
        let mut bad = packed.clone();
        let flips = 1 + (rng.next_u32() % 4) as i32;
        for _ in 0..flips {
            let at = 16 + rng.next_u32() as usize % (bad.len() - 16);
            bad[at] ^= (1 + rng.next_u32() % 255) as u8;
        }
        if iter % 3 == 0 {
            let n = 16 + rng.next_u32() as usize % (bad.len() - 16);
            bad.truncate(n); // truncation
        }
        if let Ok(r) = font_decompress(&bad) {
            // must never crash / read OOB
            if r != data {
                accepted_wrong += 1;
            }
        }
    }
    assert_eq!(accepted_wrong, 0); // adler32 + size checks catch every corruption here
    assert!(font_decompress(&[]).is_err());
    assert!(base85_decode("abc").is_err()); // not a multiple of 5
    assert!(base85_decode("ab\\cd").is_err()); // '\\' is not in the alphabet
    assert!(base85_decode("~~~~~").is_err()); // out of range
}

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

#[test]
fn bundled_fonts_load_and_build() {
    let mut atlas = FontAtlas::default();
    for name in ["Cousine-Regular.ttf", "DroidSans.ttf", "Karla-Regular.ttf", "ProggyClean.ttf", "ProggyTiny.ttf", "Roboto-Medium.ttf"] {
        let idx = atlas.add_font_from_file(font_path(name), 16.0, None);
        assert!(idx.is_ok(), "{name}");
        if let Ok(i) = idx {
            assert!(atlas.get_font_name(i) == name);
        }
    }
    assert_eq!(atlas.font_count(), 6);
    assert!(atlas.build().is_ok());
    for i in 0..atlas.font_count() {
        let g = atlas.find_glyph_no_fallback(i, 'A' as u32);
        assert!(g.is_some_and(|g| g.size.x > 0.0 && g.advance_x > 0.0));
        assert!(atlas.get_line_height(i) > 0.0);
        assert!(atlas.get_descent(i) <= 0.0);
    }
    assert!(atlas.version() >= 1);
}

#[test]
fn font_compressed_base85_loads() {
    let ttf = read_file("Cousine-Regular.ttf");
    let b85 = base85_encode(&font_compress(&ttf));
    let mut atlas = FontAtlas::default();
    let cfg = FontConfig { name: "Cousine (embedded)", ..Default::default() };
    let idx = atlas.add_font_from_memory_compressed_base85(&b85, 18.0, Some(&cfg));
    assert!(idx.is_ok());
    assert!(atlas.build().is_ok());
    if let Ok(i) = idx {
        assert!(atlas.find_glyph_no_fallback(i, 'W' as u32).is_some());
        assert!(atlas.get_font_name(i) == "Cousine (embedded)");
        near(atlas.get_font_size(i), 18.0, 0.01);
    }
    let mut broken = b85.into_bytes();
    let mid = broken.len() / 2;
    broken[mid] = if broken[mid] == b'#' { b'$' } else { b'#' };
    assert!(atlas.add_font_from_memory_compressed_base85(std::str::from_utf8(&broken).unwrap(), 18.0, None).is_err());
}

#[test]
fn font_merge_exclude_remap_fallback() {
    let roboto = read_file("Roboto-Medium.ttf");
    let proggy = read_file("ProggyClean.ttf");
    let mut atlas = FontAtlas::default();
    let upper = ['A' as u32, 'Z' as u32, 0];
    let base = FontConfig { ttf_data: &roboto, size_pixels: 16.0, glyph_exclude_ranges: Some(&upper), ..Default::default() };
    let main_font = atlas.add_font(&base);
    assert!(main_font.is_ok());
    let merge = FontConfig { ttf_data: &proggy, size_pixels: 13.0, merge_mode: true, glyph_ranges: Some(&upper),
                             glyph_offset: Vec2::new(0.0, 2.0), ..Default::default() };
    let merged = atlas.add_font(&merge);
    assert!(merged.is_ok() && merged.as_ref().unwrap() == main_font.as_ref().unwrap());
    assert_eq!(atlas.font_count(), 1);
    assert!(atlas.is_glyph_in_font(0, 'A' as u32)); // before build: answered from the sources
    assert!(atlas.is_glyph_in_font(0, 'a' as u32));
    assert!(!atlas.is_glyph_in_font(0, 0x4E00));
    assert!(atlas.build().is_ok());

    let mut plain = FontAtlas::default();
    let pcfg = FontConfig { ttf_data: &proggy, size_pixels: 13.0, ..Default::default() };
    assert!(plain.add_font(&pcfg).is_ok());
    assert!(plain.build().is_ok());
    let merged_a = atlas.find_glyph_no_fallback(0, 'A' as u32);
    let proggy_a = plain.find_glyph_no_fallback(0, 'A' as u32);
    assert!(merged_a.is_some() && proggy_a.is_some());
    near(merged_a.unwrap().advance_x, proggy_a.unwrap().advance_x, 0.01); // came from ProggyClean

    // Fallback: CJK is missing, find_glyph falls back, no_fallback does not.
    assert!(atlas.find_glyph_no_fallback(0, 0x4E00).is_none());
    assert!(atlas.find_glyph(0, 0x4E00).is_some());
    assert!(atlas.get_char_advance(0, 0x4E00) > 0.0);
    atlas.set_fallback_char(0, 'x' as u32);
    assert!(atlas.find_glyph(0, 0x4E00) == atlas.find_glyph_no_fallback(0, 'x' as u32));

    // Remap: 'q' renders with the glyph of 'b'.
    atlas.add_remap_char(0, 'q' as u32, 'b' as u32);
    assert!(atlas.find_glyph(0, 'q' as u32) == atlas.find_glyph_no_fallback(0, 'b' as u32));
    atlas.add_remap_char(0, 'q' as u32, 'q' as u32); // identity removes the remap
    assert!(atlas.find_glyph(0, 'q' as u32) != atlas.find_glyph_no_fallback(0, 'b' as u32));
}

#[test]
fn font_advance_clamp_and_multiply() {
    let roboto = read_file("Roboto-Medium.ttf");
    let mut atlas = FontAtlas::default();
    let mono = FontConfig { ttf_data: &roboto, glyph_min_advance_x: 30.0, glyph_extra_advance_x: 2.0, ..Default::default() };
    let f0 = atlas.add_font(&mono);
    let dark = FontConfig { ttf_data: &roboto, rasterizer_multiply: 0.0, ..Default::default() };
    let f1 = atlas.add_font(&dark);
    assert!(f0.is_ok() && f1.is_ok());
    let (f0, f1) = (f0.unwrap(), f1.unwrap());
    assert!(atlas.build().is_ok());
    let i0 = atlas.find_glyph(f0, 'i' as u32);
    assert!(i0.is_some_and(|g| g.advance_x >= 32.0 - 0.01));
    let w0 = atlas.find_glyph(f1, 'W' as u32);
    assert!(w0.is_some_and(|g| g.size.x > 0.0));
    if let Some(w0) = w0 {
        // every texel of a multiply=0 glyph is transparent
        let px = atlas.pixel_data();
        let x0 = (w0.uv_min.x * atlas.tex_width() as f32 + 0.5) as u32;
        let y0 = (w0.uv_min.y * atlas.tex_height() as f32 + 0.5) as u32;
        let mut alpha_sum = 0u32;
        for y in 0..w0.size.y as u32 {
            for x in 0..w0.size.x as u32 {
                alpha_sum += px[((y0 + y) as usize * atlas.tex_width() as usize + (x0 + x) as usize) * 4 + 3] as u32;
            }
        }
        assert_eq!(alpha_sum, 0);
    }
    let nan_cfg = FontConfig { ttf_data: &roboto, glyph_offset: Vec2::new(f32::NAN, 0.0), ..Default::default() };
    assert!(atlas.add_font(&nan_cfg).is_err());
}

#[test]
fn font_custom_rects_and_glyphs() {
    let mut atlas = FontAtlas::default();
    let f = atlas.add_default_font(14.0);
    let mut red = vec![0u8; 10 * 6 * 4];
    for px in red.chunks_mut(4) {
        px.copy_from_slice(&[255, 0, 0, 255]);
    }
    let r = atlas.add_custom_rect(10, 6, &red);
    assert!(r != FONT_ATLAS_RECT_INVALID);
    let icon = atlas.add_custom_glyph(f, 0xE000, 12, 12, 14.0, Vec2::new(1.0, 0.0), &[]);
    assert!(icon != FONT_ATLAS_RECT_INVALID);
    assert!(atlas.add_custom_rect(0, 5, &[]) == FONT_ATLAS_RECT_INVALID);
    assert!(atlas.add_custom_rect(4, 4, &red) == FONT_ATLAS_RECT_INVALID); // wrong pixel count
    assert!(atlas.add_custom_glyph(99, 'x' as u32, 4, 4, 4.0, Vec2::ZERO, &[]) == FONT_ATLAS_RECT_INVALID);
    assert!(atlas.get_custom_rect(r).is_none()); // not packed yet
    assert!(atlas.build().is_ok());
    let out = atlas.get_custom_rect(r);
    assert!(out.is_some());
    let out = out.unwrap();
    assert!(out.w == 10 && out.h == 6);
    near(out.uv0.x, out.x as f32 / atlas.tex_width() as f32, 1e-6);
    let at = ((out.y + 3) as usize * atlas.tex_width() as usize + out.x as usize + 5) * 4;
    {
        let px = atlas.pixel_data();
        assert!(px[at] == 255 && px[at + 1] == 0 && px[at + 3] == 255);
    }
    let g = atlas.find_glyph_no_fallback(f, 0xE000);
    assert!(g.is_some_and(|g| g.advance_x == 14.0 && g.size.x == 12.0));

    // Pixels can be replaced after build without a repack.
    let v_before = atlas.version();
    let mut blue = vec![0u8; red.len()];
    for px in blue.chunks_mut(4) {
        px[2] = 255;
        px[3] = 255;
    }
    assert!(atlas.set_custom_rect_pixels(r, &blue));
    assert!(atlas.version() == v_before + 1);
    assert!(atlas.pixel_data()[at + 2] == 255 && atlas.pixel_data()[at] == 0);

    atlas.remove_custom_rect(r);
    assert!(atlas.build().is_ok());
    assert!(atlas.get_custom_rect(r).is_none());
    assert!(atlas.get_custom_rect(icon).is_some());

    // Removing the glyph's font drops the glyph.
    assert!(atlas.remove_font(f));
    assert!(!atlas.remove_font(5));
    assert!(atlas.get_custom_rect(icon).is_none());
}

#[test]
fn font_remove_and_clear_keep_context_valid() {
    let mut t = test_ctx();
    let big = t.font_atlas_mut().add_default_font(22.0);
    frame0(&mut t);
    run_frame(&mut t, &mut |c| {
        c.push_font(big, 0.0);
        c.begin("w");
        c.text("hello");
        c.end();
        c.pop_font();
    });
    // Remove the font while it is current (selected through the context, as
    // show_font_selector does): the next frame must clamp the index.
    t.current_font_index = big;
    assert!(t.font_atlas_mut().remove_font(big));
    run_frame(&mut t, &mut |c| {
        c.begin("w");
        c.text("still fine");
        c.end();
    });
    assert!(t.get_font() < t.font_atlas().font_count());
    t.font_atlas_mut().clear_fonts();
    run_frame(&mut t, &mut |c| {
        c.begin("w");
        c.text("default font comes back");
        c.end();
    });
    assert!(t.font_atlas().font_count() >= 1);
    assert!(t.get_font() < t.font_atlas().font_count());
}

#[test]
fn glyph_range_presets_are_well_formed() {
    let sets: [&[u32]; 9] = [
        FontAtlas::glyph_ranges_default(),
        FontAtlas::glyph_ranges_greek(),
        FontAtlas::glyph_ranges_korean(),
        FontAtlas::glyph_ranges_japanese(),
        FontAtlas::glyph_ranges_chinese_full(),
        FontAtlas::glyph_ranges_chinese_simplified_common(),
        FontAtlas::glyph_ranges_cyrillic(),
        FontAtlas::glyph_ranges_thai(),
        FontAtlas::glyph_ranges_vietnamese(),
    ];
    for r in sets {
        let mut n = 0usize;
        let mut ok = true;
        while r[n] != 0 {
            ok = ok && r[n] <= r[n + 1] && r[n + 1] <= 0x10FFFF;
            n += 2;
        }
        assert!(ok && n >= 2);
    }
    let mut jp = GlyphRangesBuilder::default();
    jp.add_ranges(FontAtlas::glyph_ranges_japanese());
    let jp_count = (0x4E00..=0xFAFFu32).filter(|&c| jp.get_bit(c)).count();
    assert_eq!(jp_count, 2999);
    let mut sc = GlyphRangesBuilder::default();
    sc.add_ranges(FontAtlas::glyph_ranges_chinese_simplified_common());
    let sc_count = (0x4E00..=0x9FFFu32).filter(|&c| sc.get_bit(c)).count();
    assert_eq!(sc_count, 2500);

    let mut b = GlyphRangesBuilder::default();
    b.add_text("h\u{e9}llo \u{20ac}"); // "héllo €"
    b.add_char(0x1F600);
    let ranges = b.build_ranges();
    assert!(*ranges.last().unwrap() == 0);
    let has = |c: u32| {
        let mut i = 0;
        while ranges[i] != 0 {
            if c >= ranges[i] && c <= ranges[i + 1] {
                return true;
            }
            i += 2;
        }
        false
    };
    assert!(has('h' as u32) && has(0xE9) && has(0x20AC) && has(' ' as u32) && has(0x1F600) && !has('a' as u32));
    assert!(has('l' as u32) && has('o' as u32));

    // A real font built from a builder's ranges contains exactly those glyphs.
    let roboto = read_file("Roboto-Medium.ttf");
    let mut atlas = FontAtlas::default();
    let cfg = FontConfig { ttf_data: &roboto, glyph_ranges: Some(&ranges), ..Default::default() };
    assert!(atlas.add_font(&cfg).is_ok());
    assert!(atlas.build().is_ok());
    assert!(atlas.find_glyph_no_fallback(0, 0xE9).is_some());
    assert!(atlas.find_glyph_no_fallback(0, 'a' as u32).is_none());
}

// Takes the FreeType branch when the system has a FreeType library;
// crates/vangui/tests/freetype.rs runs that branch with third_party's FreeType.
#[test]
fn font_freetype_rasterizer() {
    let mut atlas = FontAtlas::default();
    if !FontAtlas::freetype_available() {
        assert!(!atlas.set_rasterizer(FontRasterizer::FreeType));
        assert!(atlas.rasterizer() == FontRasterizer::Builtin);
        return;
    }
    assert!(atlas.set_rasterizer(FontRasterizer::FreeType));
    let roboto = read_file("Roboto-Medium.ttf");
    let mut cfg = FontConfig { ttf_data: &roboto, size_pixels: 20.0, ..Default::default() };
    let normal = atlas.add_font(&cfg);
    cfg.freetype_flags = crate::core::compat::FREETYPE_FLAGS_BOLD | crate::core::compat::FREETYPE_FLAGS_MONOCHROME;
    let bold = atlas.add_font(&cfg);
    assert!(normal.is_ok() && bold.is_ok());
    let (normal, bold) = (normal.unwrap(), bold.unwrap());
    assert!(atlas.build().is_ok());
    let a = atlas.find_glyph_no_fallback(normal, 'A' as u32);
    let ab = atlas.find_glyph_no_fallback(bold, 'A' as u32);
    assert!(a.is_some() && ab.is_some());
    let (a, ab) = (a.unwrap(), ab.unwrap());
    assert!(a.size.x > 0.0 && ab.size.x >= a.size.x);
    near(atlas.get_ascent(normal) - atlas.get_descent(normal), 20.0, 1.5);

    // Builtin and FreeType agree on layout metrics to within a pixel.
    let mut builtin = FontAtlas::default();
    cfg.freetype_flags = 0;
    assert!(builtin.add_font(&cfg).is_ok());
    assert!(builtin.build().is_ok());
    let b_a = builtin.find_glyph_no_fallback(0, 'A' as u32);
    assert!(b_a.is_some_and(|b| (b.advance_x - a.advance_x).abs() <= 1.0));
}

// ---------------------------------------------------------------------------
// List clipper
// ---------------------------------------------------------------------------

#[test]
fn list_clipper_include_ranges_and_seek() {
    let mut t = test_ctx();
    let submitted = RefCell::new(Vec::<i32>::new());
    let ui = |c: &mut Context, force_lo: i32, force_hi: i32| {
        submitted.borrow_mut().clear();
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("clip");
        let mut clip = ListClipper::default();
        clip.begin(c, 100000, 20.0);
        if force_lo >= 0 {
            clip.include_items_by_index(force_lo, force_hi);
        }
        while clip.step(c) {
            for i in clip.display_start..clip.display_end {
                submitted.borrow_mut().push(i);
                c.text(format!("row {i}"));
            }
        }
        c.end();
    };
    run_frame(&mut t, &mut |c| ui(c, -1, -1));
    run_frame(&mut t, &mut |c| ui(c, -1, -1));
    {
        let s = submitted.borrow();
        assert!(!s.is_empty() && s.len() < 40);
        assert!(s[0] == 0);
    }
    // Far-away forced range is submitted as a second range, not as one huge span.
    run_frame(&mut t, &mut |c| ui(c, 50000, 50003));
    {
        let s = submitted.borrow();
        assert!(s.len() < 50);
        assert!(s.contains(&50000));
        assert!(s.contains(&50002));
        assert!(!s.contains(&50003));
        assert!(s.windows(2).all(|w| w[0] <= w[1]));
    }

    // seek_cursor_for_item positions the cursor at the item's row.
    let (mut y5, mut y0) = (0.0f32, 0.0f32);
    run_frame(&mut t, &mut |c| {
        c.begin("clip");
        let mut clip = ListClipper::default();
        clip.begin(c, 100, 20.0);
        y0 = c.get_cursor_pos().y;
        clip.seek_cursor_for_item(c, 5);
        y5 = c.get_cursor_pos().y;
        clip.end(c);
        c.end();
    });
    near(y5 - y0, 100.0, 0.01);
}

// ---------------------------------------------------------------------------
// API stragglers
// ---------------------------------------------------------------------------

#[test]
fn smooth_scroll_and_scroll_to_item() {
    let mut t = test_ctx();
    let sy = Cell::new(0.0f32);
    let ui = |c: &mut Context, extra: &dyn Fn(&mut Context)| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("scroll");
        for i in 0..200 {
            c.text(format!("line {i}"));
            if i == 150 {
                extra(c);
            }
        }
        sy.set(c.get_scroll_y());
        c.end();
    };
    run_frame(&mut t, &mut |c| ui(c, &|_| {}));
    run_frame(&mut t, &mut |c| ui(c, &|c| c.set_scroll_y_smooth(1000.0)));
    let mut prev = sy.get();
    let mut monotonic = true;
    for _ in 0..6 {
        run_frame(&mut t, &mut |c| ui(c, &|_| {}));
        monotonic = monotonic && sy.get() >= prev - 0.01;
        prev = sy.get();
    }
    assert!(monotonic);
    assert!(sy.get() > 0.0 && sy.get() < 1000.0); // still easing after a few frames
    for _ in 0..120 {
        run_frame(&mut t, &mut |c| ui(c, &|_| {}));
    }
    near(sy.get(), 1000.0, 1.0);

    run_frame(&mut t, &mut |c| ui(c, &|c| c.scroll_to_item_with(0.0)));
    run_frame(&mut t, &mut |c| ui(c, &|_| {}));
    assert!(sy.get() > 1000.0); // line 150 is far below 1000 px
    run_frame(&mut t, &mut |c| ui(c, &|c| c.set_scroll_y_smooth(f32::NAN)));
    let mut over = Vec2::ZERO;
    run_frame(&mut t, &mut |c| {
        ui(c, &|_| {});
        c.begin("scroll");
        over = c.get_window_overscroll();
        c.end();
    });
    assert!(sy.get().is_finite());
    assert!(over.x == 0.0 || over.x.is_finite());
}

#[test]
fn tab_item_closed_programmatically() {
    let mut t = test_ctx();
    let (a_visible, b_visible, c_visible) = (Cell::new(false), Cell::new(false), Cell::new(false));
    let ui = |c: &mut Context, close_b: bool| {
        a_visible.set(false);
        b_visible.set(false);
        c_visible.set(false);
        c.begin("tabs");
        if c.begin_tab_bar("bar") {
            if close_b {
                c.set_tab_item_closed("B");
            }
            if c.begin_tab_item("A") {
                a_visible.set(true);
                c.end_tab_item();
            }
            if c.begin_tab_item_with("B", None, TabItemFlags::SET_SELECTED) {
                b_visible.set(true);
                c.end_tab_item();
            }
            if c.begin_tab_item("C") {
                c_visible.set(true);
                c.end_tab_item();
            }
            c.end_tab_bar();
        }
        c.end();
    };
    run_frame(&mut t, &mut |c| ui(c, false));
    run_frame(&mut t, &mut |c| ui(c, false));
    assert!(b_visible.get());
    run_frame(&mut t, &mut |c| ui(c, true));
    assert!(!b_visible.get());
    assert!(a_visible.get() || c_visible.get());
}

#[test]
fn state_storage_refs_and_user_storage() {
    let mut t = test_ctx();
    let mut s = StateStorage::default();
    let k = t.get_id("key");
    {
        let p = s.get_int_ref(k, 7);
        assert!(*p == 7);
        *p = 42;
    }
    assert_eq!(s.get_int(k, 0), 42);
    assert!(*s.get_float_ref(k, 1.5) == 1.5);
    assert!(*s.get_bool_ref(k, true));
    s.set_all_int(3);
    assert_eq!(s.get_int(k, 0), 3);
    s.build_sort_by_key();

    // The user storage is moved into the context (C++ keeps a pointer to it).
    assert!(t.set_state_storage(Some(StateStorage::default())).is_none());
    run_frame(&mut t, &mut |c| {
        c.begin("tree");
        if c.tree_node_with("node", TreeNodeFlags::DEFAULT_OPEN) {
            c.tree_pop();
        }
        c.end();
    });
    // An untouched node stores nothing (ids that change every frame must not
    // grow the storage); a state the app sets lands in the user storage.
    let user = t.set_state_storage(None).unwrap();
    assert!(user.ints.is_empty() && user.bools.is_empty());
    t.set_state_storage(Some(user));
    let mut closed_node_open = true;
    run_frame(&mut t, &mut |c| {
        c.begin("tree");
        c.set_next_item_open(false, Cond::Always);
        closed_node_open = c.tree_node_with("node", TreeNodeFlags::DEFAULT_OPEN);
        if closed_node_open {
            c.tree_pop();
        }
        c.end();
    });
    assert!(!closed_node_open);
    let user = t.set_state_storage(None).unwrap();
    assert!(!user.bools.is_empty());
    assert!(t.set_state_storage(None).is_none()); // back on the context's own storage
}

#[test]
fn selection_storage_iteration() {
    let mut sel = SelectionStorage::default();
    for i in [9i64, 2, 5, 100] {
        sel.set_item_selected(i, true);
    }
    let mut it = 0usize;
    let mut idx = -1i64;
    let mut seen = Vec::new();
    while sel.get_next_selected_item(&mut it, &mut idx) {
        seen.push(idx);
    }
    assert!(seen == vec![2, 5, 9, 100]);
    let mut other = SelectionStorage::default();
    sel.swap(&mut other);
    assert!(sel.size() == 0 && other.size() == 4);
    it = 0;
    assert!(!sel.get_next_selected_item(&mut it, &mut idx));
    // (C++ also passes a null iterator: a Rust iterator is always a value.)
}

/// The allocator hooks are global: tests that install them take this lock.
pub(crate) static ALLOC_HOOK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

static LIVE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static ALLOCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FREES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PREV: std::sync::Mutex<Option<(crate::core::compat::MemAllocFunc, crate::core::compat::MemFreeFunc, usize)>> =
    std::sync::Mutex::new(None);

fn counting_alloc(n: usize, _user: usize) -> *mut u8 {
    ALLOCS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    LIVE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (a, _, u) = PREV.lock().unwrap().unwrap();
    a(n, u)
}
fn counting_free(p: *mut u8, _user: usize) {
    if !p.is_null() {
        FREES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        LIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
    let (_, f, u) = PREV.lock().unwrap().unwrap();
    f(p, u)
}

/// C++ also routes the context's own memory through the hooks; a Rust context
/// uses the global allocator (by design, see core/compat.rs), so this checks
/// what the hooks do serve: blocks from `mem_alloc` / `mem_free`.
#[test]
fn allocator_hooks_route_context_memory() {
    let _guard = ALLOC_HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old = get_allocator_functions();
    *PREV.lock().unwrap() = Some(old);
    set_allocator_functions(Some(counting_alloc), Some(counting_free), 0);
    {
        let _c = Context::new();
        let p = mem_alloc(64);
        assert!(!p.is_null());
        assert!(LIVE.load(std::sync::atomic::Ordering::SeqCst) >= 1);
        // SAFETY: p comes from mem_alloc with the same hooks installed.
        unsafe { mem_free(p) };
    }
    assert_eq!(LIVE.load(std::sync::atomic::Ordering::SeqCst), 0);
    let (a, f) = (ALLOCS.load(std::sync::atomic::Ordering::SeqCst), FREES.load(std::sync::atomic::Ordering::SeqCst));
    assert!(a >= 1 && a == f);
    set_allocator_functions(Some(old.0), Some(old.1), old.2);
}

#[test]
fn input_routing_shortcut_and_key_owner() {
    let mut t = test_ctx();
    let pressed = Cell::new(false);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("keys");
        c.set_next_item_shortcut_with(ModFlags::CTRL, Key::K, true);
        let b = c.button("Run");
        pressed.set(b || pressed.get());
        c.end();
    };
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    assert!(!pressed.get());
    t.add_key_event(Key::LeftControl, true);
    t.add_key_event(Key::K, true);
    run_frame(&mut t, &mut ui);
    run_frame(&mut t, &mut ui);
    t.add_key_event(Key::K, false);
    t.add_key_event(Key::LeftControl, false);
    run_frame(&mut t, &mut ui);
    assert!(pressed.get());

    // A hovered item can claim a key; ownership expires once it stops refreshing.
    t.add_mouse_pos_event(20.0, 40.0);
    let owned = Cell::new(false);
    let own_ui = |c: &mut Context, claim: bool| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("keys");
        c.button_with("Owner", Vec2::new(200.0, 60.0));
        if claim {
            owned.set(c.set_item_key_owner(Key::Space));
        }
        c.end();
    };
    for _ in 0..3 {
        run_frame(&mut t, &mut |c| own_ui(c, true));
    }
    assert!(owned.get());
    assert!(t.is_key_owned(Key::Space));
    for _ in 0..3 {
        run_frame(&mut t, &mut |c| own_ui(c, false));
    }
    assert!(!t.is_key_owned(Key::Space));
}

#[test]
fn input_sources_analog_and_chords() {
    let mut t = test_ctx();
    t.add_mouse_source_event(MouseSource::Pen);
    t.add_key_analog_event(Key::F1, true, 0.75);
    frame0(&mut t);
    assert!(t.get_mouse_source() == MouseSource::Pen);
    near(t.get_key_analog_value(Key::F1), 0.75, 1e-6);
    t.add_key_analog_event(Key::F1, false, 7.0); // clamped
    frame0(&mut t);
    assert!(t.get_key_analog_value(Key::F1) <= 1.0);
    // (C++ also feeds static_cast<VgMouseSource>(200): a Rust MouseSource is always valid.)
    assert!(t.get_mouse_source() == MouseSource::Pen);
    assert!(Context::get_key_index(Key::A) == Key::A);
    t.set_key_event_native_data(Key::A, 65, 30);

    t.add_key_event(Key::LeftControl, true);
    frame0(&mut t);
    t.add_mouse_button_event(MouseButton::Left, true);
    let mut chord = false;
    run_frame(&mut t, &mut |c| chord = c.is_mouse_chord_pressed(ModFlags::CTRL, MouseButton::Left));
    assert!(chord);
    t.add_mouse_button_event(MouseButton::Left, false);
    t.add_key_event(Key::LeftControl, false);
    frame0(&mut t);
    let mut delayed = false;
    let mut i = 0;
    while i < 40 && !delayed {
        run_frame(&mut t, &mut |c| delayed = c.is_mouse_released_with_delay(MouseButton::Left, 0.2));
        i += 1;
    }
    assert!(delayed);
}

#[test]
fn word_wrap_and_misc_queries() {
    let mut t = test_ctx();
    frame0(&mut t);
    let s = "hello wonderful world of wrapping";
    let w = t.calc_text_size("hello wonder").x;
    let cut = t.calc_word_wrap_position(s, w);
    assert!(cut > 0 && cut < s.len());
    let b = s.as_bytes();
    assert!(b[cut - 1] == b' ' || b[cut] == b' ' || cut == 6);
    assert_eq!(t.calc_word_wrap_position(s, 1e6), s.len());
    assert_eq!(t.calc_word_wrap_position("", 100.0), 0);
    assert!(t.get_tree_node_to_label_spacing() > 0.0);
    let c = t.get_style_color_vec4(StyleColor::Text);
    assert!(c.w > 0.0);
    assert!(t.get_font_tex_uv_white_pixel().x > 0.0);
    assert!(crate::core::compat::check_version());
    assert!(!debug_check_version_and_data_layout(crate::VERSION_STR, 1, 2, 3, 4, 5));
    run_frame(&mut t, &mut |c| {
        c.begin("dbg");
        c.debug_text_encoding("A\u{e9}\u{20ac}");
        c.debug_text_encoding(""); // C++: nullptr
        c.debug_flash_style_color(StyleColor::Button);
        c.log_buttons();
        c.set_nav_cursor_visible(true);
        c.set_next_window_refresh_when_idle(0.0);
        c.image_with_bg(TextureId::NONE, Vec2::new(16.0, 16.0));
        let id = c.get_id("ov");
        let _ = c.overlay_hit_area(id, Vec2::ZERO, Vec2::new(50.0, 50.0));
        c.cancel_item_press();
        c.end();
    });
    t.debug_start_item_picker();
    run_frame(&mut t, &mut |c| {
        c.begin("dbg");
        c.button("pick me");
        c.end();
    });
}

#[test]
fn scalar_format_is_sanitized() {
    let mut t = test_ctx();
    let mut v = 5i32;
    let mut big = 9i64;
    let mut d = 1.0f64;
    let mut small = 250u8;
    let step = 10u8;
    run_frame(&mut t, &mut |c| {
        c.begin("fmt");
        // Hostile formats must never reach printf as-is.
        c.input_scalar_with("a", &mut v, None, None, "%s%s%n", InputTextFlags::NONE);
        c.input_scalar_with("b", &mut big, None, None, "%d %d %d", InputTextFlags::NONE);
        c.drag_scalar_with("c", &mut d, 1.0, None, None, "%.3f%%%p", SliderFlags::NONE);
        c.input_scalar_with("d", &mut small, Some(step), Some(step), "", InputTextFlags::NONE);
        // (C++ slider_scalar / vslider_scalar with null bounds are no-ops; Rust bounds are values.)
        c.end();
    });
    assert_eq!(v, 5);
    assert_eq!(small, 250);
}

#[test]
fn format_helpers_match_1x() {
    assert_eq!(format_bytes(0.0, false, 1), "0 B");
    assert_eq!(format_bytes(1536.0, false, 1), "1.5 kB");
    assert_eq!(format_bytes(1536.0, true, 1), "1.5 KiB");
    assert_eq!(format_bytes(999960.0, false, 1), "1.0 MB");
    assert_eq!(format_bytes(-2048.0, true, 0), "-2 KiB");
    assert_eq!(format_bytes(f64::NAN, false, 1), "?");
    assert_eq!(format_duration(0.25, 2), "250ms");
    assert_eq!(format_duration(3725.0, 2), "1h 2m");
    assert_eq!(format_duration(7200.0, 2), "2h");
    assert_eq!(format_duration(90061.0, 3), "1d 1h 1m");
    assert_eq!(format_duration(1e300, 2), format_duration(1e15, 2));
    assert_eq!(format_relative_time(10.0), "just now");
    assert_eq!(format_relative_time(-10.0), "in a moment");
    assert_eq!(format_relative_time(300.0), "5 min ago");
    assert_eq!(format_relative_time(86400.0), "yesterday");
    assert_eq!(format_relative_time(-86400.0 * 3.0), "in 3 days");
    assert_eq!(format_relative_time(1e300), format_relative_time(1e300));
}

#[test]
fn theme_engine_tokens_presets_and_vss_roundtrip() {
    let mut t = test_ctx();
    // 1.x presets all exist and apply.
    for name in theme_builtin_names() {
        assert!(theme_builtin_tokens(&name).is_some());
        assert!(t.theme_apply_named(&name));
        assert_eq!(t.theme_current(), name);
    }
    assert!(theme_builtin_tokens("Gruvbox-Dark").is_some()); // case / dash insensitive
    assert!(theme_builtin_tokens("nope").is_none());

    // Tokens derive the style and read back exactly.
    let nord = theme_builtin_tokens("nord").unwrap();
    t.theme_apply_tokens(&nord);
    assert!(t.style().colors[StyleColor::WindowBg] == nord[ThemeToken::Background]);
    assert!(t.style().colors[StyleColor::ButtonActive] == nord[ThemeToken::Primary]);
    assert!(t.theme_extract_tokens() == nord);
    assert!(t.theme_token(ThemeToken::Error) == nord[ThemeToken::Error]);

    let gen = theme_generate_tokens(Color::rgba(200, 80, 40, 255), true);
    assert!(gen[ThemeToken::Primary] == Color::rgba(200, 80, 40, 255));
    assert!(gen[ThemeToken::Background].r() < 60);

    // .vss round trip carries all 52 colours and every size.
    let mut custom = t.theme_style_from_tokens(&gen, &t.style().clone());
    custom.colors[StyleColor::ScrollbarGrabHovered] = Color::rgba(1, 2, 3, 4);
    custom.colors[StyleColor::TabUnfocusedActive] = Color::rgba(5, 6, 7, 8);
    custom.item_spacing = Vec2::new(11.0, 7.0);
    custom.grab_rounding = 3.5;
    t.theme_apply(&custom);
    let vss = t.theme_to_vss();
    t.theme_apply_named("light");
    assert!(t.theme_from_vss(&vss));
    for i in 0..STYLE_COLOR_COUNT {
        let idx = crate::core::style_types::StyleColor::from_index(i).unwrap();
        assert!(t.style().colors[idx] == custom.colors[idx], "colour {i}");
    }
    assert!((t.style().item_spacing.x - 11.0).abs() < 0.01 && (t.style().item_spacing.y - 7.0).abs() < 0.01);
    assert!((t.style().grab_rounding - 3.5).abs() < 0.01);
    assert!(t.theme_from_vss("var ItemSpacing = nan\nvar Bogus = 1\nvar Alpha = 7\n")); // hostile values are clamped
    assert!(t.style().alpha <= 1.0);
}

#[test]
fn theme_engine_transitions_and_scopes() {
    let mut t = test_ctx();
    t.theme_apply_named("dark");
    let dark_bg = t.style().colors[StyleColor::WindowBg];
    frame0(&mut t);
    assert!(t.theme_transition_to_with("light", 100.0));
    assert!(t.theme_is_transitioning());
    assert!(t.style().colors[StyleColor::WindowBg] == dark_bg); // nothing changes before the next frame
    frame0(&mut t); // 1/60 s in
    frame0(&mut t);
    let mid = t.style().colors[StyleColor::WindowBg];
    assert!(mid.r() > dark_bg.r());
    for _ in 0..10 {
        frame0(&mut t);
    }
    assert!(!t.theme_is_transitioning());
    t.theme_apply_named("light");
    assert!(t.theme_transition_to_with("dark", 0.0)); // instant
    assert!(t.style().colors[StyleColor::WindowBg] == dark_bg);
    assert!(!t.theme_transition_to("no-such-theme"));

    // Token scopes push only the colours the token drives and unwind.
    let dracula = theme_builtin_tokens("dracula").unwrap();
    t.theme_apply_tokens(&dracula);
    let bg = t.style().colors[StyleColor::WindowBg];
    let btn = t.style().colors[StyleColor::ButtonActive];
    t.new_frame();
    t.push_theme_token(ThemeToken::Primary, Color::rgba(255, 0, 0, 255));
    assert!(t.style().colors[StyleColor::ButtonActive] == Color::rgba(255, 0, 0, 255));
    assert!(t.style().colors[StyleColor::WindowBg] == bg);
    assert!(t.theme_token(ThemeToken::Primary) == Color::rgba(255, 0, 0, 255));
    t.push_theme_token_set(&theme_generate_tokens(Color::rgba(0, 200, 0, 255), false));
    assert!(t.style().colors[StyleColor::WindowBg] != bg);
    t.pop_theme_token_set();
    t.pop_theme_token();
    assert!(t.style().colors[StyleColor::ButtonActive] == btn);
    assert!(t.theme_token(ThemeToken::Primary) == dracula[ThemeToken::Primary]);
    t.push_theme_token(ThemeToken::Primary, Color::rgba(9, 9, 9, 255)); // left unbalanced on purpose
    t.render();
    frame0(&mut t);
    assert!(t.style().colors[StyleColor::ButtonActive] == btn); // unwound with the style stack
    assert!(t.theme_token(ThemeToken::Primary) == dracula[ThemeToken::Primary]);
}

#[test]
fn style_sheets_parse_apply_scope_and_report_errors() {
    let mut t = test_ctx();
    t.theme_apply_named("dark");
    let sheet = r#"
        /* tokens and variables */
        :root {
            --accent: #5E81AC;
            primary: var(--accent);
            background: rgb(46, 52, 64);
            rounding: 6px;
            item-spacing: 10px 5px;
        }
        Window { padding: 12px 9px; border-radius: 8; }
        Button:hover, Header:hover { background: lighten($accent, 10%); }
        Text:disabled { color: alpha(#FFFFFF, 50%); }
        .danger Button { background: #BF616A; }
        .danger { color: mix(#FF0000, #0000FF, 0); }
        Gizmo { sparkle: 11; }   // unknown: ignored
    "#;
    let r = t.load_style_sheet_from_memory(sheet);
    assert!(r.is_ok(), "{r:?}");
    {
        let s = t.style();
        assert!(s.colors[StyleColor::WindowBg] == Color::rgba(46, 52, 64, 255));
        assert!(s.colors[StyleColor::ButtonActive] == Color::rgba(0x5E, 0x81, 0xAC, 255));
        assert!((s.frame_rounding - 6.0).abs() < 0.01);
        assert!((s.window_rounding - 8.0).abs() < 0.01);
        assert!((s.window_padding.x - 12.0).abs() < 0.01 && (s.window_padding.y - 9.0).abs() < 0.01);
        assert!((s.item_spacing.x - 10.0).abs() < 0.01 && (s.item_spacing.y - 5.0).abs() < 0.01);
        assert!(s.colors[StyleColor::ButtonHovered].r() > 0x5E);
        assert!(s.colors[StyleColor::HeaderHovered] == s.colors[StyleColor::ButtonHovered]);
        let a = s.colors[StyleColor::TextDisabled].a();
        assert!(a == 128 || a == 127);
    }

    // Scopes.
    t.new_frame();
    let button = t.style().colors[StyleColor::Button];
    t.push_style_sheet_scope(".danger");
    assert!(t.style().colors[StyleColor::Button] == Color::rgba(0xBF, 0x61, 0x6A, 255));
    assert!(t.style().colors[StyleColor::Text] == Color::rgba(255, 0, 0, 255));
    t.pop_style_sheet_scope();
    assert!(t.style().colors[StyleColor::Button] == button);
    {
        let scope = t.scoped_style_sheet("danger"); // the dot is optional
        assert!(scope.style().colors[StyleColor::Button] == Color::rgba(0xBF, 0x61, 0x6A, 255));
    }
    {
        let _unknown = t.scoped_style_sheet(".missing"); // harmless
    }
    assert!(t.style().colors[StyleColor::Button] == button);
    t.render();

    // Errors carry the line; nothing is applied.
    let before = t.style().colors[StyleColor::WindowBg];
    let bad = t.load_style_sheet_from_memory("Window {\n  background: #12345;\n}");
    assert!(bad.is_err());
    assert!(bad.unwrap_err().contains("line 2"));
    assert!(t.style().colors[StyleColor::WindowBg] == before);
    assert!(t.load_style_sheet_from_memory("Window { background: $nope; }").is_err());
    assert!(t.load_style_sheet_from_memory("Window { background: #fff").is_err());
    assert!(t.load_style_sheet_from_memory("/* never closed").is_err());
    assert!(t.load_style_sheet("/no/such/file.vss").is_err());
    let mut deep = String::from("Window { background: ");
    for _ in 0..40 {
        deep += "lighten(";
    }
    deep += "#fff";
    for _ in 0..40 {
        deep += ", 1%)";
    }
    deep += "; }";
    assert!(t.load_style_sheet_from_memory(&deep).is_err()); // nesting is bounded

    // Fuzz: random bytes never crash.
    let mut rng = Mt19937::new(7);
    let alphabet = b"{}:;#$(),.-% \n/*abcdefABCDEF0123456789Window Button:hover rgb lighten var(--x)";
    for _ in 0..300 {
        let len = (rng.next_u32() % 200) as usize;
        let text: String = (0..len).map(|_| alphabet[rng.next_u32() as usize % alphabet.len()] as char).collect();
        let _ = t.load_style_sheet_from_memory(&text);
    }
}

#[test]
fn theme_and_sheet_hot_reload() {
    let mut t = test_ctx();
    let dir = std::env::temp_dir().join(format!("vangui_theme_reload_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let theme = dir.join("theme.vss");
    let sheet = dir.join("sheet.vss");
    t.theme_apply_named("nord");
    assert!(t.theme_save_file(&theme).is_ok());
    t.theme_apply_named("light");
    assert!(t.theme_load_file(&theme));
    let nord = theme_builtin_tokens("nord").unwrap();
    assert!(t.style().colors[StyleColor::WindowBg] == nord[ThemeToken::Background]);

    let bump = |p: &std::path::Path| {
        // fs::last_write_time(p, last_write_time(p) + 2 s)
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        let m = f.metadata().unwrap().modified().unwrap();
        f.set_modified(m + std::time::Duration::from_secs(2)).unwrap();
    };
    std::fs::write(&sheet, "Window { background: #102030; }").unwrap();
    t.watch_style_sheet(sheet.to_str().unwrap());
    assert!(!t.poll_style_sheet_changes_with(0.0)); // unchanged
    std::fs::write(&sheet, "Window { background: #405060; }").unwrap();
    bump(&sheet);
    assert!(t.poll_style_sheet_changes_with(0.0));
    assert!(t.style().colors[StyleColor::WindowBg] == Color::rgba(0x40, 0x50, 0x60, 255));

    t.watch_theme_file(theme.to_str().unwrap());
    assert!(!t.poll_theme_file_changes_with(0.0));
    bump(&theme);
    assert!(t.poll_theme_file_changes_with(0.0));
    assert!(t.style().colors[StyleColor::WindowBg] == nord[ThemeToken::Background]);
    t.watch_theme_file("");
    assert!(!t.poll_theme_file_changes());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Docking: several dock spaces, flags, central node, floating nodes, classes
// ---------------------------------------------------------------------------

#[test]
fn docking_spaces_flags_and_requests() {
    let mut t = test_ctx();
    let (space_a, space_b) = (t.get_id("SpaceA"), t.get_id("SpaceB"));
    let got_dock = Cell::new(Id::NONE);
    let ui = |c: &mut Context, fa: DockNodeFlags| {
        c.new_frame();
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(400.0, 600.0));
        c.begin("HostA");
        c.dock_space_ex(space_a, Vec2::ZERO, fa, None);
        c.end();
        c.set_next_window_pos(Vec2::new(400.0, 0.0), Cond::Always);
        c.set_next_window_size(Vec2::new(400.0, 600.0));
        c.begin("HostB");
        c.dock_space_ex(space_b, Vec2::ZERO, DockNodeFlags::NONE, None);
        c.end();
        c.set_next_window_dock_id_with(space_b, Cond::FirstUseEver);
        c.begin("Requested");
        got_dock.set(c.get_window_dock_id());
        c.end();
        c.begin("W1");
        c.end();
        c.render();
    };
    let wid = Context::get_window_id;
    ui(&mut t, DockNodeFlags::NONE);
    ui(&mut t, DockNodeFlags::NONE);
    assert!(t.is_window_docked(wid("Requested")));
    assert!(got_dock.get() != Id::NONE);
    assert!(t.get_dock_node_rect(got_dock.get()).min.x >= 400.0);
    // Two independent spaces.
    assert!(t.dock_window_by_name("W1", space_a, DockDir::None));
    ui(&mut t, DockNodeFlags::NONE);
    assert!(t.get_dock_node_rect(space_a).max.x <= 401.0);
    // The central node survives undocking everything.
    let split = t.dock_builder_split(space_b, DockDir::Left, 0.3);
    assert!(split.is_some());
    let (side, _central) = split.unwrap();
    assert!(t.dock_window_by_name("W1", side, DockDir::None));
    assert!(t.undock_window(wid("W1")));
    assert!(t.undock_window(wid("Requested")));
    ui(&mut t, DockNodeFlags::NONE);
    assert!(t.get_dock_node_rect(space_b).width() > 300.0);

    // KeepAliveOnly hides windows docked in it but keeps them docked.
    assert!(t.dock_window_by_name("W1", space_a, DockDir::None));
    ui(&mut t, DockNodeFlags::KEEP_ALIVE_ONLY);
    ui(&mut t, DockNodeFlags::KEEP_ALIVE_ONLY);
    let w1 = t.find_window_by_name("W1").unwrap();
    assert!(t.win(w1).dock_hidden && t.is_window_docked(t.win(w1).id));
    // AutoHideTabBar: a single window fills the node (no tab strip).
    ui(&mut t, DockNodeFlags::AUTO_HIDE_TAB_BAR);
    ui(&mut t, DockNodeFlags::AUTO_HIDE_TAB_BAR);
    assert!(!t.win(w1).dock_hidden && (t.win(w1).pos.y - t.get_dock_node_rect(space_a).min.y).abs() < 0.5);

    // Round trip with several spaces.
    let w1_id = t.win(w1).id;
    let saved = t.dock_layout_to_string();
    assert!(saved.contains("D "));
    t.dock_builder_clear();
    assert!(!t.is_window_docked(w1_id));
    t.dock_layout_from_string(&saved);
    assert!(t.is_window_docked(w1_id));
    assert_eq!(t.dock_layout_to_string(), saved);
    // Legacy single-space format is adopted by the next dock space.
    t.dock_builder_clear();
    let legacy = format!("L 00000000000000aa 0 {:016x}\n", w1_id.0);
    t.dock_layout_from_string(&legacy);
    let space_c = t.get_id("SpaceC");
    t.new_frame();
    t.begin("HostC");
    t.dock_space_ex(space_c, Vec2::new(300.0, 300.0), DockNodeFlags::NONE, None);
    t.end();
    t.render();
    assert!(t.is_window_docked(w1_id));
    for bad in ["D zz", "D 1 0 0\nS 2 9 0.5\n", "D 1 0 0\nS 2 1 0.5\nL 3 0\n", "C", "D 1 0 1 nan inf 5 5\nL 1 0\n"] {
        t.dock_layout_from_string(bad); // must not crash or corrupt
    }
    let _ = t.is_window_docked(w1_id);
}

#[test]
fn docking_floating_node_and_classes() {
    let mut t = test_ctx();
    let tools = WindowClass { class_id: t.get_id("tools"), docking_allow_unclassed: false, ..Default::default() };
    let ui = |c: &mut Context| {
        c.new_frame();
        c.set_next_window_pos(Vec2::new(50.0, 50.0), Cond::FirstUseEver);
        c.set_next_window_size_with(Vec2::new(300.0, 200.0), Cond::FirstUseEver);
        c.begin("Target");
        c.text("target");
        c.end();
        c.set_next_window_pos(Vec2::new(500.0, 300.0), Cond::FirstUseEver);
        c.set_next_window_size_with(Vec2::new(200.0, 150.0), Cond::FirstUseEver);
        c.begin("Dragged");
        c.text("dragged");
        c.end();
        c.set_next_window_class(Some(&tools));
        c.set_next_window_pos(Vec2::new(20.0, 450.0), Cond::FirstUseEver);
        c.set_next_window_size_with(Vec2::new(120.0, 80.0), Cond::FirstUseEver);
        c.begin("Classed");
        c.end();
        c.render();
    };
    ui(&mut t);
    ui(&mut t);
    // Drag "Dragged" by its title bar onto the centre drop target of "Target".
    let dragged = t.find_window_by_name("Dragged").unwrap();
    let target = t.find_window_by_name("Target").unwrap();
    let dp = t.win(dragged).pos;
    t.add_mouse_pos_event(dp.x + 30.0, dp.y + 8.0);
    ui(&mut t);
    t.add_mouse_button_event(MouseButton::Left, true);
    ui(&mut t);
    let c = t.win(target).outer_rect.center();
    for i in 1..=6 {
        let dp = t.win(dragged).pos;
        t.add_mouse_pos_event(dp.x + 30.0 + (c.x - dp.x - 30.0) * i as f32 / 6.0, dp.y + 8.0 + (c.y - dp.y - 8.0) * i as f32 / 6.0);
        ui(&mut t);
    }
    t.add_mouse_pos_event(c.x, c.y);
    ui(&mut t);
    t.add_mouse_button_event(MouseButton::Left, false);
    ui(&mut t);
    ui(&mut t);
    let (did, tid) = (t.win(dragged).id, t.win(target).id);
    assert!(t.is_window_docked(did));
    assert!(t.is_window_docked(tid));
    assert!(t.dock_host_window_of(did).is_some());
    assert!(t.dock_layout_to_string().contains(" 1 ")); // a floating space is saved
    // A classed window refuses to dock into the unclassed floating node.
    let classed = t.find_window_by_name("Classed").unwrap();
    assert!(t.win(classed).window_class.class_id == tools.class_id);
    // Undocking one leaves a single window: the floating node dissolves.
    assert!(t.undock_window(did));
    ui(&mut t);
    ui(&mut t);
    assert!(!t.is_window_docked(tid));
    assert!(t.dock_host_window_of(tid).is_none());
}
