//! Port of `tests/test_opengl2_egl.vg`: the OpenGL 2 (fixed-function) renderer
//! at run time.
//!
//! Creates an OpenGL compatibility context (WGL on Windows, surfaceless EGL
//! 2.1 on Linux as the C++ test; see `common`), renders a busy VanGUI frame
//! into an FBO with [`RendererOpenGl2`] and compares it with the software
//! renderer; also checks texture churn and that the fixed-function state it
//! changes (matrices, client arrays, attributes) is restored. Beyond C++: the
//! blur command runs the application's handler and the state is set again.
//! Skipped (passes with a SKIP line) when no such context can be made.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use common::{compare_bottom_up, GlContext, TestGl, GL_COLOR_BUFFER_BIT, GL_FRAMEBUFFER};
use vangui::platform::Renderer;
use vangui::{BlurRequest, Color, Cond, Context, DrawCmd, DrawList, TextureId, Vec2};
use vangui::backends::opengl2::RendererOpenGl2;
use vangui::software::SoftwareRenderer;

const W: u32 = 400;
const H: u32 = 320;
const GL_VIEWPORT: u32 = 0x0BA2;
const GL_MATRIX_MODE: u32 = 0x0BA0;
const GL_MODELVIEW_STACK_DEPTH: u32 = 0x0BA3;
const GL_PROJECTION_STACK_DEPTH: u32 = 0x0BA4;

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
    if ctx.begin("GL2 parity") {
        ctx.text("OpenGL 2 vs software");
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
fn opengl2_runtime() {
    let _gl_context = match GlContext::new(None) {
        Ok(c) => c,
        Err(e) => {
            println!("SKIP: no EGL/OpenGL compatibility context available ({e})");
            return;
        }
    };
    let Some(tgl) = TestGl::load() else {
        println!("SKIP: framebuffer objects unavailable");
        return;
    };
    let mut failures: Vec<String> = Vec::new();

    let mut gl_renderer = RendererOpenGl2::new();
    gl_renderer.get_proc_address = Some(Box::new(GlContext::get_proc));
    if !gl_renderer.init() {
        panic!("FAIL: RendererOpenGl2::init(): {:?}", gl_renderer.take_log());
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
    for _ in 0..3 {
        ctx.new_frame();
        build_scene(&mut ctx, 0.25, &mut flag);
        ctx.render();
    }

    ctx.font_atlas_mut().set_tex_id(sw_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    red_marker(&mut ctx);
    ctx.render();
    sw.new_frame();
    sw.render_draw_data(&ctx.draw_data());
    let reference = sw.pixels().to_vec();

    ctx.font_atlas_mut().set_tex_id(gl_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    ctx.foreground_draw_list().add_callback(count_callback, 0);
    red_marker(&mut ctx);
    ctx.foreground_draw_list().add_backdrop_blur_with(Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0), 8.0, 0.0, Color::rgba(0, 0, 0, 0), 1.0); // ignored, no crash
    ctx.render();
    let (mut vp_before, mut mode_before) = ([0i32; 4], 0i32);
    // SAFETY (block): GL calls on the current context with out pointers to locals.
    unsafe {
        (tgl.clear_color)(20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0);
        (tgl.clear)(GL_COLOR_BUFFER_BIT);
        (tgl.get_integerv)(GL_VIEWPORT, vp_before.as_mut_ptr());
        (tgl.get_integerv)(GL_MATRIX_MODE, &mut mode_before);
    }
    gl_renderer.render_draw_data(&ctx.draw_data());
    let (mut vp_after, mut mode_after, mut proj_depth, mut mv_depth) = ([0i32; 4], 0i32, 0i32, 0i32);
    // SAFETY (block): as above.
    unsafe {
        check!(failures, (tgl.get_error)() == 0);
        (tgl.get_integerv)(GL_VIEWPORT, vp_after.as_mut_ptr());
        (tgl.get_integerv)(GL_MATRIX_MODE, &mut mode_after);
        (tgl.get_integerv)(GL_PROJECTION_STACK_DEPTH, &mut proj_depth);
        (tgl.get_integerv)(GL_MODELVIEW_STACK_DEPTH, &mut mv_depth);
    }
    check!(failures, CALLBACK_HITS.load(Ordering::Relaxed) == 1);
    check!(failures, vp_after[2] == vp_before[2] && vp_after[3] == vp_before[3]);
    check!(failures, mode_after == mode_before); // Rust: also the matrix mode (C++ reads it but does not check it)
    check!(failures, proj_depth == 1 && mv_depth == 1); // every push popped (callback re-ran setup)

    let gl_pixels = tgl.read(W as i32, H as i32);
    let (matched, _) = compare_bottom_up(&reference, &gl_pixels, W as usize, H as usize);
    println!("GL2 vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);
    {
        let b = ((H as usize - 1 - 295) * W as usize + 345) * 4;
        check!(failures, gl_pixels[b] > 180 && gl_pixels[b + 1] < 90);
    }

    // Beyond C++: the application's blur handler runs for the blur command
    // (C++ run_blur_handler), and the frame still matches afterwards.
    {
        let seen = Rc::new(Cell::new(0));
        let s = seen.clone();
        let mut handler: vangui::effects::draw::BlurHandler = Box::new(move |_l: &DrawList, _c: &DrawCmd, req: &BlurRequest| {
            assert!(req.rect.max.x > req.rect.min.x);
            s.set(s.get() + 1);
        });
        // SAFETY: GL call on the current context.
        unsafe { (tgl.clear)(GL_COLOR_BUFFER_BIT) };
        gl_renderer.render_draw_data_with_blur(&ctx.draw_data(), Some(&mut handler));
        check!(failures, seen.get() == 1);
        let again = tgl.read(W as i32, H as i32);
        let (m2, _) = compare_bottom_up(&reference, &again, W as usize, H as usize);
        check!(failures, (m2 - matched).abs() < 1e-9);
    }

    let rgba = vec![200u8; 64 * 64 * 4];
    for _ in 0..300 {
        let t = gl_renderer.create_texture(64, 64, &rgba);
        check!(failures, t != TextureId::NONE);
        gl_renderer.destroy_texture(t);
    }
    gl_renderer.destroy_texture(TextureId(999_999));
    check!(failures, gl_renderer.texture_count() == 1);
    // SAFETY: plain GL query.
    check!(failures, unsafe { (tgl.get_error)() } == 0);
    gl_renderer.shutdown();
    check!(failures, gl_renderer.texture_count() == 0 && !gl_renderer.ready());
    // SAFETY: back to the default framebuffer before the context goes.
    unsafe { (tgl.bind_framebuffer)(GL_FRAMEBUFFER, 0) };
    let _ = fbo;
    drop(ctx);
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("opengl2 runtime test passed");
}
