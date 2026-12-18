//! Port of `tests/test_opengl3_egl.vg`: the OpenGL 3 renderer at run time.
//!
//! Creates an OpenGL 3.3 core context (WGL on Windows, surfaceless EGL on
//! Linux as the C++ test; see `common`), renders a busy VanGUI frame into an
//! FBO with [`RendererOpenGl3`] and compares it with the software renderer.
//! Also exercises a draw callback, the backdrop blur against the software blur,
//! the secondary-viewport path (temporary VAO), texture churn and GL errors.
//! Skipped (passes with a SKIP line) when no such context can be made.

mod common;

use std::sync::atomic::{AtomicI32, Ordering};

use common::{compare_bottom_up, GlContext, TestGl, GL_COLOR_BUFFER_BIT, GL_FRAMEBUFFER};
use vangui::platform::Renderer;
use vangui::core::viewport::Viewport;
use vangui::{Color, Cond, Context, DrawCmd, TextureId, Vec2};
use vangui::backends::opengl3::RendererOpenGl3;
use vangui::software::SoftwareRenderer;

const W: u32 = 400;
const H: u32 = 320;

static CALLBACK_HITS: AtomicI32 = AtomicI32::new(0);

fn count_callback(_cmd: &DrawCmd, _user: usize) { CALLBACK_HITS.fetch_add(1, Ordering::Relaxed); }

/// `CHECK(cond)`: records the failure and goes on.
macro_rules! check {
    ($f:expr, $cond:expr) => {{
        let ok: bool = $cond;
        if !ok {
            let msg = format!("FAIL {}:{}: {}", file!(), line!(), stringify!($cond));
            println!("{msg}");
            $f.push(msg);
        }
    }};
}

fn build_scene(ctx: &mut Context, value: f32, flag: &mut bool) {
    ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
    ctx.set_next_window_size(Vec2::new(300.0, 260.0));
    if ctx.begin("GL parity") {
        ctx.text("OpenGL 3 vs software");
        let _ = ctx.checkbox("Checkbox", flag);
        let mut v = value;
        let _ = ctx.slider_float("Slider", &mut v, 0.0, 1.0);
        let _ = ctx.button("Button");
        ctx.progress_bar(0.6);
        ctx.separator();
        for i in 0..12 {
            ctx.text(format!("Line {i} of clipped content"));
        }
    }
    ctx.end();
}

fn red_marker(ctx: &mut Context) {
    ctx.foreground_draw_list().add_rect_filled(Vec2::new(300.0, 280.0), Vec2::new(390.0, 310.0), Color::rgba(200, 60, 60, 255));
}

#[test]
fn opengl3_runtime() {
    let _gl_context = match GlContext::new(Some((3, 3))) {
        Ok(c) => c,
        Err(e) => {
            println!("SKIP: no EGL/OpenGL context available ({e})");
            return;
        }
    };
    let Some(tgl) = TestGl::load() else {
        println!("SKIP: framebuffer objects unavailable");
        return;
    };
    let mut failures: Vec<String> = Vec::new();

    let mut gl_renderer = RendererOpenGl3::new();
    gl_renderer.get_proc_address = Some(Box::new(GlContext::get_proc));
    if !gl_renderer.init() {
        panic!("FAIL: RendererOpenGl3::init(): {:?}", gl_renderer.take_log());
    }
    println!("GL: {}", tgl.version());
    let Some(fbo) = tgl.make_target(W as i32, H as i32) else { panic!("FAIL: incomplete framebuffer") };

    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    ctx.set_fixed_delta_time(1.0 / 60.0);
    let mut flag = true;

    let mut sw = SoftwareRenderer::new();
    let _ = sw.init();
    sw.resize(W, H);
    sw.set_clear_color(Color::rgba(20, 22, 28, 255));
    sw.upload_font_atlas(ctx.font_atlas_mut());
    let sw_atlas = ctx.font_atlas().tex_id();
    let gl_atlas = {
        let a = ctx.font_atlas();
        gl_renderer.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, gl_atlas != TextureId::NONE);

    // A few frames so layout settles; draw the last one with both renderers.
    for _ in 0..3 {
        ctx.new_frame();
        build_scene(&mut ctx, 0.25, &mut flag);
        ctx.render();
    }
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    // A draw callback in the middle must not break the GL state.
    ctx.foreground_draw_list().add_callback(count_callback, 0);
    red_marker(&mut ctx);
    ctx.render();

    // Software reference.
    ctx.font_atlas_mut().set_tex_id(sw_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    red_marker(&mut ctx);
    ctx.render();
    sw.new_frame();
    sw.render_draw_data(&ctx.draw_data());
    let reference = sw.pixels().to_vec();

    // GL.
    ctx.font_atlas_mut().set_tex_id(gl_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    ctx.foreground_draw_list().add_callback(count_callback, 0);
    red_marker(&mut ctx);
    ctx.render();
    // SAFETY (block): GL calls on the current context.
    unsafe {
        (tgl.viewport)(0, 0, W as i32, H as i32);
        (tgl.clear_color)(20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0);
        (tgl.clear)(GL_COLOR_BUFFER_BIT);
    }
    gl_renderer.render_draw_data(&ctx.draw_data());
    // SAFETY: plain GL query.
    check!(failures, unsafe { (tgl.get_error)() } == 0);
    check!(failures, CALLBACK_HITS.load(Ordering::Relaxed) == 1);

    // Compare (GL rows are bottom-up). Rasterisation rules differ slightly at
    // anti-aliased edges, so compare per pixel with a tolerance and require
    // the overwhelming majority to match.
    let mut gl_pixels = tgl.read(W as i32, H as i32);
    let (matched, mean) = compare_bottom_up(&reference, &gl_pixels, W as usize, H as usize);
    println!("GL vs software: {:.2}% pixels within tolerance, mean max-channel diff {:.2}", matched * 100.0, mean);
    check!(failures, matched > 0.97);
    // The red marker rectangle must be there in both.
    {
        let b = ((H as usize - 1 - 295) * W as usize + 345) * 4;
        check!(failures, gl_pixels[b] > 180 && gl_pixels[b + 1] < 90);
    }

    // Backdrop blur: hard black/white stripes under a blurred panel. GL and
    // the software renderer run the same pipeline, and both must smooth the
    // stripes inside the panel while leaving them sharp outside.
    {
        check!(failures, gl_renderer.blur_supported());
        let blur_scene = |ctx: &mut Context| {
            let dl = ctx.background_draw_list();
            for i in 0..40 {
                let x = i as f32 * 10.0;
                dl.add_rect_filled(Vec2::new(x, 0.0), Vec2::new(x + 5.0, H as f32), Color::rgba(255, 255, 255, 255));
            }
            dl.add_backdrop_blur_with(Vec2::new(100.0, 80.0), Vec2::new(300.0, 240.0), 16.0, 12.0, Color::rgba(0, 0, 0, 0), 1.0);
        };
        ctx.font_atlas_mut().set_tex_id(sw_atlas);
        ctx.new_frame();
        blur_scene(&mut ctx);
        ctx.render();
        sw.set_clear_color(Color::rgba(0, 0, 0, 255));
        sw.new_frame();
        sw.render_draw_data(&ctx.draw_data());
        check!(failures, sw.blurs_drawn() == 1);
        let sref = sw.pixels().to_vec();
        ctx.font_atlas_mut().set_tex_id(gl_atlas);
        ctx.new_frame();
        blur_scene(&mut ctx);
        ctx.render();
        // SAFETY: GL calls on the current context.
        unsafe {
            (tgl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (tgl.clear)(GL_COLOR_BUFFER_BIT);
        }
        gl_renderer.render_draw_data(&ctx.draw_data());
        // SAFETY: plain GL query.
        check!(failures, unsafe { (tgl.get_error)() } == 0);
        check!(failures, gl_renderer.blurs_drawn() == 1);
        gl_pixels = tgl.read(W as i32, H as i32);
        let gl_at = |px: &[u8], x: usize, y: usize| px[((H as usize - 1 - y) * W as usize + x) * 4] as i32;
        let sw_at = |x: usize, y: usize| sref[(y * W as usize + x) * 4] as i32;
        let (mut gl_min, mut gl_max, mut sw_min, mut sw_max, mut worst) = (255, 0, 255, 0, 0);
        for y in 120..200 {
            for x in 140..260 {
                let (g, s) = (gl_at(&gl_pixels, x, y), sw_at(x, y));
                gl_min = gl_min.min(g);
                gl_max = gl_max.max(g);
                sw_min = sw_min.min(s);
                sw_max = sw_max.max(s);
                worst = worst.max((g - s).abs());
            }
        }
        println!("blur: GL inside [{gl_min},{gl_max}], software inside [{sw_min},{sw_max}], max diff {worst}");
        check!(failures, gl_max - gl_min < 40); // stripes smoothed to ~50% grey
        check!(failures, sw_max - sw_min < 40);
        check!(failures, (gl_min - 127).abs() < 40);
        check!(failures, worst < 24); // the two pipelines agree
        check!(failures, gl_at(&gl_pixels, 7, 160) == 0 && gl_at(&gl_pixels, 2, 160) == 255); // outside the panel: untouched
        check!(failures, sw_at(7, 160) == 0 && sw_at(2, 160) == 255);
        // Disabled: only the tint remains (none here), stripes stay sharp.
        gl_renderer.set_blur_enabled(false);
        ctx.new_frame();
        blur_scene(&mut ctx);
        ctx.render();
        // SAFETY: GL call on the current context.
        unsafe { (tgl.clear)(GL_COLOR_BUFFER_BIT) };
        gl_renderer.render_draw_data(&ctx.draw_data());
        gl_pixels = tgl.read(W as i32, H as i32);
        check!(failures, gl_at(&gl_pixels, 157, 160) == 0 && gl_at(&gl_pixels, 152, 160) == 255);
        gl_renderer.set_blur_enabled(true);
    }

    // Secondary-viewport path (temporary VAO, as in another shared GL context)
    // must produce the same pixels as the main path.
    {
        ctx.font_atlas_mut().set_tex_id(gl_atlas);
        ctx.new_frame();
        build_scene(&mut ctx, 0.25, &mut flag);
        ctx.render();
        // SAFETY: GL calls on the current context.
        unsafe {
            (tgl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (tgl.clear)(GL_COLOR_BUFFER_BIT);
        }
        gl_renderer.render_draw_data(&ctx.draw_data());
        let main_px = tgl.read(W as i32, H as i32);
        gl_renderer.install_viewport_callbacks(&mut ctx);
        check!(failures, ctx.platform_io().renderer_render_window.is_some());
        let mut fake = Viewport::default();
        fake.size = Vec2::new(W as f32, H as f32);
        // The callback is taken out while the draw data borrows the context.
        if let Some(mut render_window) = ctx.platform_io_mut().renderer_render_window.take() {
            render_window(&fake, &ctx.draw_data()); // clears + renders
            ctx.platform_io_mut().renderer_render_window = Some(render_window);
        }
        // SAFETY: plain GL query.
        check!(failures, unsafe { (tgl.get_error)() } == 0);
        let vp_px = tgl.read(W as i32, H as i32);
        check!(failures, vp_px == main_px);
        gl_renderer.shutdown_viewports(&mut ctx);
        check!(failures, ctx.platform_io().renderer_render_window.is_none());
    }

    // Texture churn: creating and destroying many textures (e.g. video frames)
    // must not grow the renderer's bookkeeping.
    let rgba = vec![200u8; 64 * 64 * 4];
    for _ in 0..500 {
        let t = gl_renderer.create_texture(64, 64, &rgba);
        check!(failures, t != TextureId::NONE);
        gl_renderer.destroy_texture(t);
    }
    gl_renderer.destroy_texture(TextureId(999_999)); // unknown id: ignored
    check!(failures, gl_renderer.texture_count() == 1); // only the atlas left
    check!(failures, gl_renderer.create_texture(0, 0, &rgba) == TextureId::NONE);
    // SAFETY: plain GL query.
    check!(failures, unsafe { (tgl.get_error)() } == 0);

    gl_renderer.shutdown();
    check!(failures, gl_renderer.texture_count() == 0);
    // SAFETY: back to the default framebuffer before the context goes.
    unsafe { (tgl.bind_framebuffer)(GL_FRAMEBUFFER, 0) };
    let _ = fbo;
    drop(ctx);
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("opengl3 runtime test passed");
}
