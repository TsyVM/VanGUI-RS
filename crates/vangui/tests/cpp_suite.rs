//! The cases of the C++ unit-test suite (`tests/*.vg`) that need the software
//! renderer or the image tools, so they cannot live in `vangui`'s own
//! `cpp_tests` (the renderer crate depends on the core crate). Same names,
//! same order, same checks as in C++.
//!
//! * `test_vangui.vg`: `software_renderer_pixels_and_png`
//! * `test_parity.vg`: `software_backdrop_blur`, `sampler_filter_commands`,
//!   `png_decode_crop_compare`, `viewports_create_move_merge_destroy`,
//!   `viewports_request_and_foreground_lists`
//! * `test_modules.vg`: `vector_strokes_fills_and_measuring`,
//!   `effects_groups_shadows_gradients_clips`
//! * `test_suite_1x.vg`: `suite_capture_and_image_files`
//! * `test_ports_1x_b.vg`: `portsb_raster_coverage_draw_list_and_capture`

use std::cell::RefCell;
use std::rc::Rc;

use vangui::effects::draw_glass_panel;
use vangui::*;
use vangui::software::png::{decode_png, read_png, write_png};
use vangui::software::{compare_images, crop_image, SoftwareRenderer};

/// `ParityContext` / `TestContext`: an 800 x 600 display, fixed 1/60 s frames.
fn parity_ctx() -> Context {
    let mut c = Context::new();
    c.set_display_size(Vec2::new(800.0, 600.0));
    c.set_fixed_delta_time(1.0 / 60.0);
    c
}

/// `std::mt19937` (32-bit Mersenne Twister), so the randomized cases flip the
/// same bits as in C++.
struct Mt19937 {
    mt: [u32; 624],
    idx: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Mt19937 {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1_812_433_253u32.wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Mt19937 { mt, idx: 624 }
    }

    fn next_u32(&mut self) -> u32 {
        if self.idx >= 624 {
            for i in 0..624 {
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
                let mut v = self.mt[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_b0df;
                }
                self.mt[i] = v;
            }
            self.idx = 0;
        }
        let mut y = self.mt[self.idx];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

// ---------------------------------------------------------------------------
// test_vangui.vg
// ---------------------------------------------------------------------------

#[test]
fn software_renderer_pixels_and_png() {
    let mut t = parity_ctx();
    let mut r = SoftwareRenderer::new();
    assert!(r.init());
    r.resize(64, 48);
    let _ = t.font_atlas_mut().build();
    r.upload_font_atlas(t.font_atlas_mut());
    t.set_display_size(Vec2::new(64.0, 48.0));
    t.new_frame();
    t.foreground_draw_list().add_rect_filled(Vec2::new(8.0, 8.0), Vec2::new(24.0, 24.0), Color::rgb(255, 0, 0));
    t.render();
    r.set_clear_color(Color::rgb(0, 0, 0));
    r.new_frame();
    r.render_draw_data(&t.draw_data());
    assert_eq!(r.pixel(16, 16), Color::rgb(255, 0, 0));
    assert_eq!(r.pixel(40, 40), Color::rgb(0, 0, 0));
    let png = r.encode_png();
    assert!(png.len() > 8 && png[0] == 0x89 && png[1] == b'P' && png[2] == b'N' && png[3] == b'G');
}

// ---------------------------------------------------------------------------
// test_parity.vg: software renderer
// ---------------------------------------------------------------------------

#[test]
fn software_backdrop_blur() {
    let mut t = parity_ctx();
    let mut sw = SoftwareRenderer::new();
    let _ = sw.init();
    sw.resize(320, 200);
    sw.set_clear_color(Color::rgba(0, 0, 0, 255));
    sw.upload_font_atlas(t.font_atlas_mut());
    let stripes = |dl: &mut DrawList| {
        for i in 0..32 {
            let x = i as f32 * 10.0;
            dl.add_rect_filled(Vec2::new(x, 0.0), Vec2::new(x + 5.0, 200.0), Color::rgba(255, 40, 40, 255));
        }
    };
    let draw = |t: &mut Context, sw: &mut SoftwareRenderer, extra: &dyn Fn(&mut DrawList)| {
        t.new_frame();
        let dl = t.background_draw_list();
        stripes(dl);
        extra(dl);
        t.render();
        sw.new_frame();
        sw.render_draw_data(&t.draw_data());
    };
    let r = |sw: &SoftwareRenderer, x: u32, y: u32| sw.pixel(x, y).r() as i32;
    let g = |sw: &SoftwareRenderer, x: u32, y: u32| sw.pixel(x, y).g() as i32;
    let clear = Color::rgba(0, 0, 0, 0);

    // Plain blur: stripes inside become an even mix, outside stay sharp.
    draw(&mut t, &mut sw, &|dl| dl.add_backdrop_blur_with(Vec2::new(60.0, 40.0), Vec2::new(260.0, 160.0), 16.0, 24.0, clear, 1.0));
    assert_eq!(sw.blurs_drawn(), 1);
    let (mut lo, mut hi) = (255, 0);
    for x in 100..220 {
        lo = lo.min(r(&sw, x, 100));
        hi = hi.max(r(&sw, x, 100));
    }
    assert!(hi - lo < 30);
    assert!((lo - 127).abs() < 30);
    assert!(r(&sw, 2, 100) == 255 && r(&sw, 7, 100) == 0); // outside: untouched
    assert!(r(&sw, 61, 41) == 255 || r(&sw, 61, 41) == 0); // rounded corner: untouched
    assert!(r(&sw, 62, 41) == 255 || r(&sw, 62, 41) == 0);

    // Saturation 0: greyscale inside.
    draw(&mut t, &mut sw, &|dl| dl.add_backdrop_blur_with(Vec2::new(60.0, 40.0), Vec2::new(260.0, 160.0), 16.0, 0.0, clear, 0.0));
    assert!((r(&sw, 160, 100) - g(&sw, 160, 100)).abs() <= 2);

    // Clip rect limits the blur.
    draw(&mut t, &mut sw, &|dl| {
        dl.push_clip_rect(Rect::new(Vec2::new(0.0, 0.0), Vec2::new(160.0, 200.0)));
        dl.add_backdrop_blur_with(Vec2::new(60.0, 40.0), Vec2::new(260.0, 160.0), 16.0, 0.0, clear, 1.0);
        dl.pop_clip_rect();
    });
    assert!((r(&sw, 120, 100) - 127).abs() < 40);
    assert!(r(&sw, 202, 100) == 255 && r(&sw, 207, 100) == 0); // right of the clip: sharp

    // Disabled / renderer without blur: only the tint.
    sw.set_blur_enabled(false);
    draw(&mut t, &mut sw, &|dl| {
        dl.add_backdrop_blur_with(Vec2::new(60.0, 40.0), Vec2::new(260.0, 160.0), 16.0, 0.0, Color::rgba(0, 0, 255, 255), 1.0)
    });
    assert!(sw.pixel(160, 100).b() == 255 && sw.pixel(160, 100).r() == 0);
    sw.set_blur_enabled(true);

    // Hostile parameters never crash.
    let tint = Color::rgba(255, 255, 255, 40); // the C++ default tint
    draw(&mut t, &mut sw, &|dl| {
        dl.add_backdrop_blur_with(Vec2::new(f32::NAN, 0.0), Vec2::new(100.0, 100.0), 10.0, 0.0, tint, 1.0);
        dl.add_backdrop_blur_with(Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0), f32::INFINITY, 0.0, tint, 1.0);
        dl.add_backdrop_blur_with(Vec2::new(-1e30, -1e30), Vec2::new(1e30, 1e30), 1e9, 1e9, clear, -5.0);
        dl.add_backdrop_blur_with(Vec2::new(50.0, 50.0), Vec2::new(40.0, 40.0), 10.0, 0.0, tint, 1.0); // inverted
    });

    // draw_glass_panel records a real blur.
    draw(&mut t, &mut sw, &|dl| {
        draw_glass_panel(dl, Vec2::new(60.0, 40.0), Vec2::new(260.0, 160.0), Color::rgba(255, 255, 255, 255), 8.0, 0.2, 14.0)
    });
    assert_eq!(sw.blurs_drawn(), 1);
}

#[test]
fn sampler_filter_commands() {
    let mut t = parity_ctx();
    let mut sw = SoftwareRenderer::new();
    let _ = sw.init();
    sw.resize(100, 20);
    sw.set_clear_color(Color::rgba(0, 0, 0, 255));
    let px: [u8; 8] = [0, 0, 0, 255, 255, 255, 255, 255]; // 2x1: black | white
    let tex = sw.create_texture(2, 1, &px);
    assert_ne!(tex, TextureId::NONE);
    let draw = |t: &mut Context, sw: &mut SoftwareRenderer, nearest: bool, reset: bool| {
        t.new_frame();
        let dl = t.background_draw_list();
        if nearest {
            dl.add_sampler_filter(SamplerFilter::Nearest);
        }
        dl.add_image(tex, Vec2::new(0.0, 0.0), Vec2::new(100.0, 10.0));
        if reset {
            dl.add_sampler_filter(SamplerFilter::Linear);
        }
        dl.add_image(tex, Vec2::new(0.0, 10.0), Vec2::new(100.0, 20.0));
        t.render();
        sw.new_frame();
        sw.render_draw_data(&t.draw_data());
    };
    let r = |sw: &SoftwareRenderer, x: u32, y: u32| sw.pixel(x, y).r() as i32;

    draw(&mut t, &mut sw, false, false); // linear: a ramp across the middle
    assert!(r(&sw, 50, 5) > 60 && r(&sw, 50, 5) < 200);
    draw(&mut t, &mut sw, true, false); // nearest: a hard edge
    assert!(r(&sw, 45, 5) == 0 && r(&sw, 55, 5) == 255);
    assert!(r(&sw, 45, 15) == 0 && r(&sw, 55, 15) == 255); // stays nearest for the rest of the list
    draw(&mut t, &mut sw, true, true); // switched back
    assert!(r(&sw, 45, 5) == 0 && r(&sw, 55, 5) == 255);
    assert!(r(&sw, 50, 15) > 60 && r(&sw, 50, 15) < 200);

    let mut probe = DrawList::new();
    probe.add_sampler_filter(SamplerFilter::Nearest);
    let mut seen = false;
    for cmd in probe.commands() {
        if let Some(f) = DrawList::sampler_command(cmd) {
            seen = f == SamplerFilter::Nearest;
        }
    }
    assert!(seen);
    sw.destroy_texture(tex);
}

#[test]
fn png_decode_crop_compare() {
    let mut t = parity_ctx();
    let mut sw = SoftwareRenderer::new();
    let _ = sw.init();
    sw.resize(64, 40);
    sw.set_clear_color(Color::rgba(10, 20, 30, 255));
    sw.upload_font_atlas(t.font_atlas_mut());
    t.new_frame();
    t.background_draw_list().add_rect_filled(Vec2::new(8.0, 8.0), Vec2::new(40.0, 30.0), Color::rgba(250, 100, 50, 200));
    t.background_draw_list().add_circle_filled(Vec2::new(50.0, 20.0), 9.0, Color::rgba(20, 220, 90, 255));
    t.render();
    sw.new_frame();
    sw.render_draw_data(&t.draw_data());
    let frame = sw.to_image();

    // Round trip through our encoder and decoder is lossless.
    let back = decode_png(&sw.encode_png());
    assert!(back.is_ok());
    let back = back.unwrap();
    let d = compare_images(&frame, &back, 0);
    assert_eq!(d.fraction, 0.0);
    assert_eq!(d.max_diff, 0);
    assert_eq!(back.at(20, 20), frame.at(20, 20));
    assert_eq!(back.at(1000, 0), Color::rgba(0, 0, 0, 0));

    // Crop and compare.
    let part = crop_image(&frame, 8, 8, 32, 22);
    assert!(part.width == 32 && part.height == 22);
    assert_eq!(part.at(0, 0), frame.at(8, 8));
    assert_eq!(crop_image(&frame, 60, 38, 100, 100).width, 4);
    assert!(crop_image(&frame, 100, 100, 5, 5).is_empty());
    assert_eq!(crop_image(&frame, -5, -5, 10, 10).width, 5);
    assert_eq!(compare_images(&frame, &part, 8).fraction, 1.0);
    let mut tweaked = frame.clone();
    tweaked.rgba[0] = tweaked.rgba[0].wrapping_add(50);
    assert!(compare_images(&frame, &tweaked, 8).fraction > 0.0);
    assert_eq!(compare_images(&frame, &tweaked, 60).fraction, 0.0);

    // File round trip.
    let path = std::env::temp_dir().join("vangui_png_roundtrip.png");
    assert!(write_png(&path, &frame).is_ok());
    let loaded = read_png(&path);
    assert!(loaded.is_ok());
    assert_eq!(compare_images(&frame, &loaded.unwrap(), 0).fraction, 0.0);
    let _ = std::fs::remove_file(&path);

    // A stored-block (uncompressed) palette PNG built by hand decodes.
    {
        let mut png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut chunk = |kind: &[u8; 4], body: &[u8]| {
            png.extend_from_slice(&(body.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(body);
            png.extend_from_slice(&[0, 0, 0, 0]); // CRC is not verified
        };
        chunk(b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 3, 0, 0, 0]);
        chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
        chunk(b"tRNS", &[255, 128]);
        let raw = [0u8, 0, 1]; // filter 0, indices 0 and 1
        let mut z: Vec<u8> = vec![0x78, 0x01, 0x01, 3, 0, 0xFC, 0xFF];
        z.extend_from_slice(&raw);
        z.extend_from_slice(&[0, 0, 0, 0]);
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        let pal = decode_png(&png);
        assert!(pal.is_ok());
        let pal = pal.unwrap();
        assert_eq!(pal.at(0, 0), Color::rgba(255, 0, 0, 255));
        assert_eq!(pal.at(1, 0), Color::rgba(0, 0, 255, 128));
    }

    // Hostile input: truncations and bit flips never crash or overrun.
    let good = sw.encode_png();
    let mut cut = 0;
    while cut < good.len() {
        let _ = decode_png(&good[..cut]);
        cut += 7;
    }
    let mut rng = Mt19937::new(11);
    for _ in 0..400 {
        let mut bad = good.clone();
        for _ in 0..4 {
            // C++ evaluates `bad[8 + rng() % n] ^= 1u << (rng() % 8)` right operand first (C++17).
            let bit = 1u8 << (rng.next_u32() % 8);
            let at = 8 + (rng.next_u32() as usize) % (bad.len() - 8);
            bad[at] ^= bit;
        }
        let _ = decode_png(&bad);
    }
    assert!(decode_png(&[]).is_err());
    assert!(read_png("/no/such/file.png").is_err());
}

// ---------------------------------------------------------------------------
// test_parity.vg: multi-viewport (mock platform backend + software renderer
// per OS window)
// ---------------------------------------------------------------------------

struct MockOsWindow {
    id: usize,
    pos: Vec2,
    size: Vec2,
    title: String,
    shown: bool,
    minimized: bool,
    fb: Option<SoftwareRenderer>,
    renders: i32,
    swaps: i32,
}

#[derive(Default)]
struct MockPlatform {
    windows: Vec<MockOsWindow>,
    created: i32,
    destroyed: i32,
    renderer_created: i32,
    renderer_destroyed: i32,
    next_id: usize,
}

type Mock = Rc<RefCell<MockPlatform>>;

/// The mock OS window of a viewport (`os(vp)`), through its user data.
fn os_id(vp: &Viewport) -> Option<usize> { vp.platform_user_data.as_ref().and_then(|d| d.downcast_ref::<usize>()).copied() }

impl MockPlatform {
    fn os(&mut self, vp: &Viewport) -> Option<&mut MockOsWindow> {
        let id = os_id(vp)?;
        self.windows.iter_mut().find(|w| w.id == id)
    }
}

/// Installs the mock (`install_mock_platform`). The C++ renderer callback
/// uploads the context's font atlas into each window's renderer, which sets
/// the atlas's texture id; a closure cannot reach the context, so the atlas
/// gets that id here and each window's renderer registers the pixels under it.
fn install_mock_platform(ctx: &mut Context, m: &Mock) {
    let atlas_id = TextureId(1);
    ctx.font_atlas_mut().set_tex_id(atlas_id);
    let atlas = ctx.font_atlas();
    let (aw, ah, apx) = (atlas.tex_width(), atlas.tex_height(), atlas.pixel_data().to_vec());
    let io = ctx.platform_io_mut();
    let mm = m.clone();
    io.platform_create_window = Some(Box::new(move |vp: &mut Viewport| {
        let mut g = mm.borrow_mut();
        g.next_id += 1;
        let id = g.next_id;
        g.windows.push(MockOsWindow {
            id,
            pos: vp.pos,
            size: vp.size,
            title: String::new(),
            shown: false,
            minimized: false,
            fb: None,
            renders: 0,
            swaps: 0,
        });
        vp.platform_user_data = Some(Box::new(id));
        vp.platform_handle = id;
        g.created += 1;
    }));
    let mm = m.clone();
    io.platform_destroy_window = Some(Box::new(move |vp: &mut Viewport| {
        let mut g = mm.borrow_mut();
        if let Some(id) = os_id(vp) {
            g.windows.retain(|w| w.id != id);
        }
        vp.platform_user_data = None;
        g.destroyed += 1;
    }));
    let mm = m.clone();
    io.platform_show_window = Some(Box::new(move |vp: &mut Viewport| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            w.shown = true;
        }
    }));
    let mm = m.clone();
    io.platform_set_window_pos = Some(Box::new(move |vp: &mut Viewport, p: Vec2| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            w.pos = p;
        }
    }));
    let mm = m.clone();
    io.platform_get_window_pos = Some(Box::new(move |vp: &mut Viewport| mm.borrow_mut().os(vp).map_or(Vec2::ZERO, |w| w.pos)));
    let mm = m.clone();
    io.platform_set_window_size = Some(Box::new(move |vp: &mut Viewport, s: Vec2| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            w.size = s;
        }
    }));
    let mm = m.clone();
    io.platform_get_window_size = Some(Box::new(move |vp: &mut Viewport| mm.borrow_mut().os(vp).map_or(Vec2::ZERO, |w| w.size)));
    let mm = m.clone();
    io.platform_set_window_title = Some(Box::new(move |vp: &mut Viewport, t: &str| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            w.title = t.to_string();
        }
    }));
    let mm = m.clone();
    io.platform_get_window_minimized = Some(Box::new(move |vp: &mut Viewport| mm.borrow_mut().os(vp).is_some_and(|w| w.minimized)));
    let mm = m.clone();
    io.renderer_create_window = Some(Box::new(move |vp: &mut Viewport| {
        let mut g = mm.borrow_mut();
        if let Some(w) = g.os(vp) {
            let mut fb = SoftwareRenderer::new();
            let _ = fb.init();
            fb.resize(vp.size.x as u32, vp.size.y as u32);
            let _ = fb.register_texture(atlas_id, aw, ah, &apx);
            w.fb = Some(fb);
        }
        g.renderer_created += 1;
    }));
    let mm = m.clone();
    io.renderer_destroy_window = Some(Box::new(move |vp: &mut Viewport| {
        let mut g = mm.borrow_mut();
        if let Some(w) = g.os(vp) {
            w.fb = None;
        }
        g.renderer_destroyed += 1;
    }));
    let mm = m.clone();
    io.renderer_set_window_size = Some(Box::new(move |vp: &mut Viewport, s: Vec2| {
        if let Some(fb) = mm.borrow_mut().os(vp).and_then(|w| w.fb.as_mut()) {
            fb.resize(s.x as u32, s.y as u32);
        }
    }));
    let mm = m.clone();
    io.renderer_render_window = Some(Box::new(move |vp: &Viewport, dd: &DrawData<'_>| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            if let Some(fb) = w.fb.as_mut() {
                fb.new_frame();
                fb.render_draw_data(dd);
            }
            w.renders += 1;
        }
    }));
    let mm = m.clone();
    io.renderer_swap_buffers = Some(Box::new(move |vp: &Viewport| {
        if let Some(w) = mm.borrow_mut().os(vp) {
            w.swaps += 1;
        }
    }));
}

#[test]
fn viewports_create_move_merge_destroy() {
    let mut t = parity_ctx();
    assert!(!t.enable_viewports(true)); // no platform callbacks yet
    let mock: Mock = Rc::new(RefCell::new(MockPlatform::default()));
    install_mock_platform(&mut t, &mock);
    assert!(t.enable_viewports(true));
    assert!(t.are_viewports_enabled());
    assert_eq!(t.get_main_viewport().size.x, 800.0);

    let mut pos = Vec2::new(100.0, 100.0);
    let mut open = true;
    let frame_ui = |t: &mut Context, pos: Vec2, open: &mut bool| {
        t.new_frame();
        t.set_next_window_pos(pos, Cond::Always);
        t.set_next_window_size(Vec2::new(200.0, 120.0));
        if *open {
            let _ = t.begin_with("Tool", Some(open), WindowFlags::NONE);
            t.text("outside the main window");
            t.end();
        }
        t.render();
        t.update_platform_windows();
        t.render_platform_windows_default();
    };
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, 0); // fully inside: main viewport
    assert_eq!(t.get_viewports().len(), 1);

    pos = Vec2::new(700.0, 520.0); // partly outside 800x600
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, 1);
    assert_eq!(mock.borrow().renderer_created, 1);
    assert_eq!(t.get_viewports().len(), 2);
    let (vp_id, vp_handle, vp_created, vp_flags) = {
        let vp = t.get_viewports()[1];
        (vp.id, vp.platform_handle, vp.platform_window_created, vp.flags)
    };
    assert!(vp_created);
    assert!(vp_flags.has(ViewportFlags::NO_DECORATION));
    {
        let m = mock.borrow();
        assert!(m.windows.len() == 1 && m.windows[0].shown);
        assert_eq!(m.windows[0].title, "Tool");
        assert!(m.windows[0].pos.x == 700.0 && m.windows[0].size.x == 200.0);
        assert_eq!(m.windows[0].renders, 1);
        assert_eq!(m.windows[0].swaps, 1);
    }
    // The window's pixels are in the secondary framebuffer, not the main draw data.
    let in_main = t.draw_data().draw_lists.iter().any(|dl| dl.vertices().iter().any(|v| v.pos.x > 790.0));
    assert!(!in_main);
    {
        let dd = t.viewport_draw_data(vp_id);
        assert!(dd.as_ref().is_some_and(|dd| dd.display_pos.x == 700.0 && !dd.draw_lists.is_empty()));
    }
    let c = mock.borrow().windows[0].fb.as_ref().map_or(Color::TRANSPARENT, |fb| fb.pixel(100, 60));
    assert!(c.r() != 0 || c.g() != 0 || c.b() != 0); // window background drawn
    assert_eq!(t.find_viewport_by_platform_handle(mock.borrow().windows[0].id).map(|v| v.id), Some(vp_id));
    assert_eq!(vp_handle, mock.borrow().windows[0].id);
    assert_eq!(t.find_viewport_by_id(vp_id).map(|v| v.id), Some(vp_id));

    // Moving the UI window moves the OS window.
    pos = Vec2::new(720.0, 530.0);
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, 1);
    assert_eq!(mock.borrow().windows[0].pos.x, 720.0);

    // The OS moved the window (user dragged the OS frame): the UI window follows.
    mock.borrow_mut().windows[0].pos = Vec2::new(650.0, 500.0);
    t.viewports_mut().nth(1).unwrap().platform_request_move = true;
    t.new_frame();
    let _ = t.begin_with("Tool", Some(&mut open), WindowFlags::NONE);
    t.end();
    t.render();
    let w = vangui::testing::window_pos(&t, "Tool");
    assert!(w.is_some_and(|p| p.x == 650.0));
    t.update_platform_windows();

    // OS close button closes the window through p_open.
    t.viewports_mut().nth(1).unwrap().platform_request_close = true;
    pos = Vec2::new(700.0, 520.0);
    frame_ui(&mut t, pos, &mut open); // close request processed, open -> false
    assert!(!open);
    frame_ui(&mut t, pos, &mut open); // not submitted: viewport destroyed
    assert_eq!(mock.borrow().destroyed, 1);
    assert_eq!(mock.borrow().renderer_destroyed, 1);
    assert_eq!(t.get_viewports().len(), 1);

    // Merge back: inside the main rect -> no secondary viewport.
    open = true;
    pos = Vec2::new(700.0, 520.0);
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, 2);
    pos = Vec2::new(100.0, 100.0);
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().destroyed, 2);
    // ...unless auto-merge is off.
    t.platform_io_mut().config_no_auto_merge = true;
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, 3);
    t.platform_io_mut().config_no_auto_merge = false;

    // Minimized viewports are not rendered.
    pos = Vec2::new(700.0, 520.0);
    frame_ui(&mut t, pos, &mut open);
    let renders = mock.borrow().windows[0].renders;
    mock.borrow_mut().windows[0].minimized = true;
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().windows[0].renders, renders);

    t.destroy_platform_windows();
    assert!(mock.borrow().windows.is_empty());
    assert_eq!(mock.borrow().created, mock.borrow().destroyed);
    t.enable_viewports(false);
    frame_ui(&mut t, pos, &mut open);
    assert_eq!(mock.borrow().created, mock.borrow().destroyed); // disabled: nothing recreated
    *t.platform_io_mut() = PlatformIO::default();
}

#[test]
fn viewports_request_and_foreground_lists() {
    let mut t = parity_ctx();
    let mock: Mock = Rc::new(RefCell::new(MockPlatform::default()));
    install_mock_platform(&mut t, &mock);
    assert!(t.enable_viewports(true));
    let mut tool_vp = Id::NONE;
    for _ in 0..3 {
        t.new_frame();
        t.set_next_window_pos(Vec2::new(900.0, 50.0), Cond::Always);
        let _ = t.begin("Far");
        tool_vp = t.get_window_viewport().id;
        t.end();
        // A second window asked to live in the main viewport, though it is outside.
        t.set_next_window_pos(Vec2::new(820.0, 300.0), Cond::Always);
        let main_id = t.get_main_viewport().id;
        t.set_next_window_viewport(main_id);
        let _ = t.begin("Pinned");
        t.end();
        t.render();
        t.update_platform_windows();
    }
    assert_ne!(tool_vp, t.get_main_viewport().id);
    assert_eq!(mock.borrow().created, 1);
    assert!(t.find_viewport_by_id(tool_vp).is_some());
    t.new_frame();
    t.set_next_window_pos(Vec2::new(900.0, 50.0), Cond::Always);
    let _ = t.begin("Far");
    t.end();
    t.get_foreground_draw_list_for(Some(tool_vp)).add_rect_filled(Vec2::new(905.0, 55.0), Vec2::new(915.0, 65.0), Color::rgba(255, 0, 0, 255));
    t.render();
    assert!(t.viewport_draw_data(tool_vp).is_some_and(|dd| dd.draw_lists.len() >= 2));
    t.update_platform_windows();
    t.destroy_platform_windows();
    *t.platform_io_mut() = PlatformIO::default();
}

// ---------------------------------------------------------------------------
// test_modules.vg: vector and effects (drawn through a software canvas)
// ---------------------------------------------------------------------------

/// `Canvas`: a software framebuffer the frame's background list is drawn into.
struct Canvas {
    sw: SoftwareRenderer,
}

impl Canvas {
    fn new(t: &mut Context, w: u32, h: u32) -> Canvas {
        let mut sw = SoftwareRenderer::new();
        let _ = sw.init();
        sw.resize(w, h);
        sw.set_clear_color(Color::rgba(0, 0, 0, 255));
        sw.upload_font_atlas(t.font_atlas_mut());
        Canvas { sw }
    }
    /// One frame; `f` draws (the C++ lambda received the background list).
    fn draw(&mut self, t: &mut Context, f: &mut dyn FnMut(&mut Context)) {
        t.new_frame();
        f(t);
        t.render();
        self.sw.new_frame();
        self.sw.render_draw_data(&t.draw_data());
    }
    fn r(&self, x: u32, y: u32) -> i32 { self.sw.pixel(x, y).r() as i32 }
}

fn near3(a: f32, b: f32) -> bool { (a - b).abs() <= 1e-3 }

#[test]
fn vector_strokes_fills_and_measuring() {
    use vangui::draw::vector::*;
    let mut t = parity_ctx();
    let mut c = Canvas::new(&mut t, 64, 64);
    let white = Color::rgba(255, 255, 255, 255);
    // A donut: the hole stays empty, the ring is filled.
    let mut p = VectorPath::new();
    p.circle(Vec2::new(32.0, 32.0), 24.0).circle(Vec2::new(32.0, 32.0), 10.0);
    assert_eq!(p.contour_count(), 2);
    // Non-zero (SVG rule): both circles wind the same way, so the centre is filled.
    c.draw(&mut t, &mut |t| p.fill(t.background_draw_list(), white, FillRule::NonZero));
    assert!(c.r(32, 32) > 245);
    assert!(c.r(2, 2) < 10);
    // Even-odd: the inner circle is a hole.
    c.draw(&mut t, &mut |t| p.fill(t.background_draw_list(), white, FillRule::EvenOdd));
    assert!(c.r(32, 32) < 10);
    assert!(c.r(32, 14) > 245);
    // Non-zero with the inner contour reversed is a hole too.
    let mut rev = VectorPath::new();
    rev.circle(Vec2::new(32.0, 32.0), 24.0);
    rev.move_to(Vec2::new(32.0, 22.0)).arc_to(Vec2::new(32.0, 32.0), 10.0, -1.5707964, -1.5707964 - std::f32::consts::TAU).close();
    c.draw(&mut t, &mut |t| rev.fill(t.background_draw_list(), white, FillRule::NonZero));
    assert!(c.r(32, 32) < 10);
    // Round-capped stroke: a 50% alpha stroke is 50% at the corner too (no overdraw).
    let corner = [Vec2::new(10.0, 50.0), Vec2::new(32.0, 10.0), Vec2::new(54.0, 50.0)];
    c.draw(&mut t, &mut |t| stroke_path(t.background_draw_list(), &corner, &Stroke::new(Color::rgba(255, 255, 255, 128), 8.0), false));
    assert!((c.r(32, 13) - 128).abs() <= 3);
    assert!((c.r(21, 30) - 128).abs() <= 3);
    // Trimmed: only the first half is drawn.
    let mut half = Stroke::new(white, 4.0);
    half.trim_end = 0.5;
    let line = [Vec2::new(4.0, 32.0), Vec2::new(60.0, 32.0)];
    c.draw(&mut t, &mut |t| stroke_path(t.background_draw_list(), &line, &half, false));
    assert!(c.r(16, 32) > 245 && c.r(48, 32) < 10);
    // Dashes leave gaps.
    c.draw(&mut t, &mut |t| {
        stroke_dashed(t.background_draw_list(), &line, 6.0, 10.0, &Stroke::with(white, 2.0, VectorCap::Butt, VectorJoin::Miter), false, 0.0)
    });
    let lit = (4..60).filter(|&x| c.r(x, 32) > 128).count();
    assert!(lit > 10 && lit < 40);
    // Measuring.
    let square = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0), Vec2::new(0.0, 10.0)];
    assert!(near3(path_length(&square, true), 40.0));
    assert!(near3(path_length(&square, false), 30.0));
    let (mid, dir) = point_at_length(&square, 15.0, true);
    assert!(near3(mid.x, 10.0) && near3(mid.y, 5.0) && near3(dir.y, 1.0));
    let mut out = [Vec2::ZERO; 256];
    let n = fillet_points(&square, 3.0, true, &mut out);
    assert!(n > 8 && n <= 256);
    let mut q = VectorPath::new();
    q.rect(Vec2::new(0.0, 0.0), Vec2::new(20.0, 10.0), 3.0);
    assert!(q.length() > 50.0 && q.length() < 60.0);
    q.translate(Vec2::new(5.0, 5.0));
    assert!(near3(q.points[0].x, 8.0));
    // Hostile input never crashes or emits NaN geometry.
    let bad = [Vec2::new(f32::NAN, 1.0), Vec2::new(1e30, -1e30), Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)];
    c.draw(&mut t, &mut |t| {
        let dl = t.background_draw_list();
        stroke_path(dl, &bad, &Stroke::new(Color::rgba(255, 0, 0, 255), 3.0), false);
        fill_path(dl, &bad, Color::rgba(255, 0, 0, 255));
        stroke_path(dl, &[], &Stroke::default(), false);
        stroke_circle(dl, Vec2::new(10.0, 10.0), -5.0, &Stroke::default(), 0);
        glow_path(dl, &corner, &Stroke::default(), Color::rgba(0, 255, 0, 200), 6.0, 4, false);
    });
    assert!(t.breathe_with(1.0, 0.5) >= 0.5);
    assert_eq!(mix_color_rgb(Color::rgba(0, 0, 0, 255), Color::rgba(255, 255, 255, 255), 0.5).r(), 128);
}

#[test]
fn effects_groups_shadows_gradients_clips() {
    use std::cell::Cell;
    use vangui::effects::draw::Shadow;
    use vangui::effects::{
        draw_backdrop_blur, fill_circle_gradient, fill_convex_gradient, fill_rect_gradient, gradient_color_at, Gradient, Transform,
    };
    let mut t = parity_ctx();
    let mut c = Canvas::new(&mut t, 64, 64);
    let white = Color::rgba(255, 255, 255, 255);
    let bg = Some(DrawTarget::Background);
    // Opacity group fades raw colours too.
    c.draw(&mut t, &mut |t| {
        t.push_opacity_with(0.5, bg);
        t.background_draw_list().add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(64.0, 64.0), white);
        t.pop_opacity();
    });
    assert!((c.r(32, 32) - 128).abs() <= 2);
    // Transform: a rect moved by translation.
    c.draw(&mut t, &mut |t| {
        t.push_transform_with(&Transform::translation(Vec2::new(32.0, 0.0)), bg);
        t.background_draw_list().add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(16.0, 16.0), white);
        t.pop_transform();
    });
    assert!(c.r(8, 8) < 10 && c.r(40, 8) > 245);
    let rot = Transform::rotation(1.5707964, Vec2::new(10.0, 10.0));
    assert!(near3(rot.apply(Vec2::new(20.0, 10.0)).x, 10.0) && near3(rot.apply(Vec2::new(20.0, 10.0)).y, 20.0));
    assert!(near3((Transform::translation(Vec2::new(1.0, 2.0)) * Transform::scaling(Vec2::new(2.0, 2.0), Vec2::ZERO)).apply(Vec2::new(3.0, 3.0)).x,
                  7.0));
    // Shadow falls off smoothly outside the shape.
    c.draw(&mut t, &mut |t| {
        let s = Shadow { color: white, offset: Vec2::new(0.0, 0.0), blur: 8.0, ..Shadow::default() };
        t.draw_shadow_rect_with(DrawTarget::Background, Vec2::new(20.0, 20.0), Vec2::new(44.0, 44.0), 4.0, &s);
    });
    assert!(c.r(32, 32) > 200);
    assert!(c.r(48, 32) > 10 && c.r(48, 32) < c.r(44, 32));
    assert!(c.r(60, 32) < c.r(50, 32));
    // Linear gradient: black -> white left to right.
    c.draw(&mut t, &mut |t| {
        fill_rect_gradient(t.background_draw_list(), Vec2::new(0.0, 0.0), Vec2::new(64.0, 64.0), 0.0,
                           &Gradient::linear(Vec2::new(0.0, 0.0), Vec2::new(64.0, 0.0), Color::rgba(0, 0, 0, 255), white))
    });
    assert!(c.r(4, 32) < 30 && c.r(60, 32) > 225 && (c.r(32, 32) - 128).abs() < 12);
    // Radial: bright centre, dark rim.
    c.draw(&mut t, &mut |t| {
        fill_circle_gradient(t.background_draw_list(), Vec2::new(32.0, 32.0), 30.0,
                             &Gradient::radial(Vec2::new(32.0, 32.0), 30.0, white, Color::rgba(0, 0, 0, 255)))
    });
    assert!(c.r(32, 32) > 230 && c.r(32, 4) < 40);
    assert!(gradient_color_at(&Gradient::conic(Vec2::new(0.0, 0.0), 0.0, Color::rgba(0, 0, 0, 255), white), Vec2::new(-1.0, 0.001)).r() > 100);
    // Circle clip: a full-size square only shows inside the circle.
    c.draw(&mut t, &mut |t| {
        t.push_clip_circle_with(Vec2::new(32.0, 32.0), 16.0, bg);
        t.background_draw_list().add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(64.0, 64.0), white);
        t.pop_clip_shape();
        t.background_draw_list().add_rect_filled(Vec2::new(0.0, 60.0), Vec2::new(4.0, 64.0), white); // after the pop: unclipped
    });
    assert!(c.r(32, 32) > 245 && c.r(4, 4) < 10 && c.r(32, 17) > 100 && c.r(2, 62) > 245);
    // Unbalanced pops are ignored in release (they assert in debug builds);
    // stacks reset across frames.
    if !cfg!(debug_assertions) {
        // C++: #ifdef NDEBUG
        t.pop_opacity();
        t.pop_transform();
        t.pop_clip_shape();
    }
    c.draw(&mut t, &mut |t| {
        t.push_opacity_with(0.2, bg);
        t.push_clip_circle_with(Vec2::new(0.0, 0.0), 1.0, bg);
    });
    c.draw(&mut t, &mut |t| t.background_draw_list().add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(64.0, 64.0), white));
    assert!(c.r(32, 32) > 245);
    // Custom blur handler runs for renderers without native blur.
    let calls = std::rc::Rc::new(Cell::new(0));
    let cc = calls.clone();
    t.set_blur_handler(Some(Box::new(move |_l: &DrawList, _c: &DrawCmd, req: &BlurRequest| {
        if req.radius > 0.0 {
            cc.set(cc.get() + 1);
        }
    })));
    assert!(t.has_blur_handler());
    t.new_frame();
    draw_backdrop_blur(t.background_draw_list(), Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), 8.0, 0.0, Color::rgba(255, 255, 255, 40), 1.0);
    t.render();
    let lists: Vec<DrawList> = t.draw_data().draw_lists.iter().map(|l| l.clone_output()).collect();
    for l in &lists {
        for cmd in l.commands() {
            if DrawList::is_blur_command(cmd) {
                let _ = t.run_blur_handler(l, cmd);
            }
        }
    }
    assert_eq!(calls.get(), 1);
    t.set_blur_handler(None);
    // Shimmer and hostile inputs.
    c.draw(&mut t, &mut |t| {
        t.draw_shimmer_rect(DrawTarget::Background, Vec2::new(0.0, 0.0), Vec2::new(64.0, 64.0), 4.0, Color::rgba(40, 40, 40, 255),
                            Color::rgba(255, 255, 255, 120));
        let s = Shadow { blur: f32::NAN, ..Shadow::default() };
        t.draw_shadow_rect_with(DrawTarget::Background, Vec2::new(0.0, 0.0), Vec2::new(1e30, 1e30), 1e30, &s);
        fill_circle_gradient(t.background_draw_list(), Vec2::new(0.0, 0.0), f32::NAN, &Gradient::default());
        let tri = [Vec2::new(0.0, 0.0), Vec2::new(f32::NAN, 1.0), Vec2::new(1.0, 1.0)];
        fill_convex_gradient(t.background_draw_list(), &tri,
                             &Gradient::linear(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0), Color::rgba(1, 2, 3, 4), Color::rgba(5, 6, 7, 8)));
        t.push_clip_convex_with(&tri, bg);
        t.pop_clip_shape();
    });
    assert!(c.r(32, 32) >= 40);
}

// ---------------------------------------------------------------------------
// test_suite_1x.vg: capture and image files (vg_image_tools.h)
// ---------------------------------------------------------------------------

#[test]
fn suite_capture_and_image_files() {
    use std::cell::Cell;
    use vangui::software::image_tools::{capture_screen, capture_window, ImageCache};
    let mut t = Context::new();
    t.set_display_size(Vec2::new(900.0, 700.0));
    t.set_fixed_delta_time(1.0 / 60.0);
    let sw = Rc::new(RefCell::new(SoftwareRenderer::new()));
    {
        let mut s = sw.borrow_mut();
        let _ = s.init();
        s.resize(900, 700);
        s.upload_font_atlas(t.font_atlas_mut());
    }
    let ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(40.0, 30.0), Cond::Always);
        c.set_next_window_size(Vec2::new(320.0, 200.0));
        if c.begin("Shot") {
            c.text("capture me");
            let _ = c.button("Button");
            let _ = c.begin_child_with("inner", Vec2::new(100.0, 60.0), ChildFlags::BORDERS, WindowFlags::NONE);
            c.text("child");
            c.end_child();
        }
        c.end();
    };
    for _ in 0..3 {
        t.new_frame();
        ui(&mut t);
        t.render();
    }

    // (C++ writes into the working directory; the Rust test uses the temp directory.)
    let dir = std::env::temp_dir();
    let screen_path = dir.join("vg_test_capture_screen.png");
    let window_path = dir.join("vg_test_capture_window.png");
    assert!(capture_screen(&t, &screen_path, Color::rgba(0, 0, 0, 255)).is_ok());
    assert!(capture_window(&t, "Shot", &window_path, Color::rgba(255, 0, 255, 255)).is_ok());
    assert!(capture_window(&t, "No such window", &window_path, Color::rgba(0, 0, 0, 0)).is_err());
    assert!(capture_screen(&t, "", Color::rgba(0, 0, 0, 255)).is_err()); // (and C++ capture_screen(nullptr))
    assert!(capture_screen(&t, "/nonexistent-dir-vangui/x.png", Color::rgba(0, 0, 0, 255)).is_err());

    let screen = read_png(&screen_path);
    let window = read_png(&window_path);
    assert!(screen.is_ok() && window.is_ok());
    let (screen, window) = (screen.unwrap(), window.unwrap());
    assert!(screen.width == 900 && screen.height == 700);
    assert!(window.width == 320 && window.height == 200);
    // The window capture is the same picture as that part of the screen.
    let cropped = crop_image(&screen, 40, 30, 320, 200);
    assert!(compare_images(&cropped, &window, 8).fraction < 0.02); // fraction of differing pixels (rounded corners)
    // And it has text in it: more than one colour.
    let varied = window.rgba.chunks_exact(4).skip(1).any(|p| p[0] != window.rgba[0]);
    assert!(varied);
    {
        let got = t.get_window_draw_data("Shot");
        assert!(got.is_some());
        let (dd, rect) = got.unwrap();
        assert_eq!(dd.draw_lists.len(), 2); // the window and its child
        assert!((rect.min.x - 40.0).abs() <= 0.01);
        // (C++ get_window_draw_data("Shot", nullptr) is refused: no Rust form.)
    }

    // Images from files, through any renderer's texture functions.
    let created = Rc::new(Cell::new(0));
    let destroyed = Rc::new(Cell::new(0));
    let window_str = window_path.to_string_lossy().into_owned();
    let not_png = dir.join("vg_test_not_a.png");
    let not_png_str = not_png.to_string_lossy().into_owned();
    {
        let (sw1, c1) = (sw.clone(), created.clone());
        let (sw2, d2) = (sw.clone(), destroyed.clone());
        let mut cache = ImageCache::new(
            Box::new(move |w: u32, h: u32, px: &[u8]| {
                c1.set(c1.get() + 1);
                sw1.borrow_mut().create_texture(w, h, px)
            }),
            Box::new(move |id: TextureId| {
                d2.set(d2.get() + 1);
                sw2.borrow_mut().destroy_texture(id)
            }),
        );
        let f = cache.get(&window_str);
        assert!(f.ready && !f.failed && f.texture != TextureId::NONE);
        assert!(f.size.x == 320.0 && f.size.y == 200.0);
        let _ = cache.get(&window_str);
        assert_eq!(created.get(), 1); // loaded once
        let missing = cache.get("no-such-file.png");
        assert!(missing.failed && !missing.ready);
        let _ = cache.get("no-such-file.png");
        assert!(cache.get("").failed);
        assert!(cache.get(&"a".repeat(10000)).failed);
        // A file that is not a PNG.
        let _ = std::fs::write(&not_png, "definitely not a png");
        assert!(cache.get(&not_png_str).failed);
        assert_eq!(cache.len(), 3);
        let mut shown = Rect::default();
        let mut showing = false;
        cache.new_frame(600);
        t.new_frame();
        t.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        t.set_next_window_size(Vec2::new(600.0, 500.0));
        if t.begin_with("suite", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_RESIZE) {
            showing = cache.image(&mut t, &window_str, Vec2::new(160.0, 0.0), 0.0);
            shown = Rect::new(t.get_item_rect_min(), t.get_item_rect_max());
            let _ = cache.image(&mut t, &window_str, Vec2::new(0.0, 0.0), 8.0);
            let _ = cache.image(&mut t, "no-such-file.png", Vec2::new(f32::NAN, -5.0), 0.0);
        }
        t.end();
        t.render();
        assert!(showing);
        assert!((shown.width() - 160.0).abs() <= 0.5);
        assert!((shown.height() - 100.0).abs() <= 0.5); // aspect kept
        // Unused for long enough: freed.
        for _ in 0..200 {
            cache.new_frame(60);
        }
        assert_eq!(cache.len(), 0);
        assert_eq!(destroyed.get(), 1);
        let _ = cache.get(&window_str);
    }
    assert_eq!(created.get(), 2);
    assert_eq!(destroyed.get(), 2); // dropping the cache frees what is left
    let _ = std::fs::remove_file(&screen_path);
    let _ = std::fs::remove_file(&window_path);
    let _ = std::fs::remove_file(&not_png);
    sw.borrow_mut().shutdown();
}

// ---------------------------------------------------------------------------
// test_ports_1x_b.vg: raster additions (vg_image_tools.h)
// ---------------------------------------------------------------------------

#[test]
fn portsb_raster_coverage_draw_list_and_capture() {
    use std::cell::Cell;
    use vangui::software::image_tools::{capture_frame, rasterize_coverage, rasterize_draw_data_into, rasterize_draw_list, RasterOptions};
    let mut t = Context::new();
    t.set_display_size(Vec2::new(900.0, 700.0));
    t.set_fixed_delta_time(1.0 / 60.0);
    t.new_frame(); // builds the font atlas (the white pixel)
    t.render();
    let mut dl = DrawList::new();
    dl.set_default_texture(t.font_atlas().tex_id(), t.get_font_tex_uv_white_pixel());
    dl.push_clip_rect_full_screen();
    dl.push_texture(t.font_atlas().tex_id());
    dl.anti_aliased = false;
    let red = Color::rgba(255, 0, 0, 255);
    dl.add_rect_filled(Vec2::new(10.0, 10.0), Vec2::new(30.0, 30.0), red);

    let mut mask = vec![0u8; 40 * 48]; // 40 x 40 with a pitch of 48
    rasterize_coverage(&dl, 0, &mut mask, 40, 40, 48, Vec2::ZERO, 1.0);
    assert_eq!(mask[15 * 48 + 25], 255); // off the diagonal the two triangles share
    assert_eq!(mask[2 * 48 + 2], 0);
    assert_eq!(mask[20 * 48 + 44], 0); // the padding between rows is untouched
    let mut shifted = vec![0u8; 40 * 40];
    rasterize_coverage(&dl, 0, &mut shifted, 40, 40, 40, Vec2::new(10.0, 10.0), 2.0);
    assert_eq!(shifted[5 * 40 + 30], 255);
    // Arguments that do not describe a buffer write nothing.
    rasterize_coverage(&dl, 0, &mut [], 40, 40, 40, Vec2::ZERO, 1.0); // C++: a null buffer
    rasterize_coverage(&dl, 0, &mut mask, 40, 40, 8, Vec2::ZERO, 1.0);
    rasterize_coverage(&dl, 0, &mut mask, -1, 40, 40, Vec2::ZERO, 1.0);
    rasterize_coverage(&dl, 0, &mut mask, 40, 40, 48, Vec2::new(f32::NAN, 0.0), f32::INFINITY);
    rasterize_coverage(&dl, 4_000_000_000, &mut mask, 40, 40, 48, Vec2::ZERO, 1.0);

    let atlas = Some(t.font_atlas());
    let mut img = vangui::software::Image::default();
    assert!(rasterize_draw_list(&dl, atlas, &mut img, 40, 40, Vec2::ZERO, 1.0, &RasterOptions::default()));
    assert!(img.width == 40 && img.height == 40);
    assert_eq!(img.at(20, 20), red);
    assert_eq!(img.at(2, 2), Color::rgba(0, 0, 0, 255));
    let over = RasterOptions { clear: false, ..RasterOptions::default() };
    let mut base = vangui::software::Image::new(40, 40, Color::rgba(255, 255, 255, 255)); // opaque white
    assert!(rasterize_draw_list(&dl, atlas, &mut base, 40, 40, Vec2::ZERO, 1.0, &over));
    assert_eq!(base.at(20, 20), red);
    assert_eq!(base.at(2, 2), Color::rgba(255, 255, 255, 255)); // what was there is kept
    assert!(!rasterize_draw_list(&dl, atlas, &mut img, 0, 40, Vec2::ZERO, 1.0, &RasterOptions::default()));
    assert!(!rasterize_draw_list(&dl, atlas, &mut img, 40, 40, Vec2::ZERO, f32::NAN, &RasterOptions::default()));
    assert!(!rasterize_draw_list(&dl, atlas, &mut img, 100_000, 40, Vec2::ZERO, 1.0, &RasterOptions::default()));

    t.new_frame();
    t.show_demo_window();
    t.render();
    let mut frame = vangui::software::Image::default();
    let resolved = Cell::new(0);
    let resolver = |_id: TextureId| -> Option<&vangui::software::Image> {
        resolved.set(resolved.get() + 1);
        None
    };
    let opt = RasterOptions { clear_color: Color::rgba(10, 20, 30, 255), resolve: Some(&resolver), ..RasterOptions::default() };
    assert!(capture_frame(&t, &mut frame, &opt));
    assert!(frame.width == 900 && frame.height == 700);
    let mut empty = DrawData {
        draw_lists: Vec::new(),
        total_vtx_count: 0,
        total_idx_count: 0,
        display_pos: Vec2::ZERO,
        display_size: Vec2::ZERO,
        framebuffer_scale: Vec2::new(1.0, 1.0),
    };
    assert!(!rasterize_draw_data_into(&empty, Some(t.font_atlas()), &mut frame, &opt));
    empty.display_size = Vec2::new(f32::NAN, 1e9);
    assert!(!rasterize_draw_data_into(&empty, Some(t.font_atlas()), &mut frame, &opt));
    let _ = resolved.get();
}
