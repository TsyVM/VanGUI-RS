//! Port of `tests/test_backends_runtime.vg`, `VG_RT_GLUT`: [`PlatformGlut`] +
//! [`RendererOpenGl2`] at run time.
//!
//! Opens a real window through freeglut, drives VanGUI input through the
//! backend's GLUT callbacks (called as GLUT would: a click on a button must
//! register, a key must reach the key state), renders with the OpenGL 2
//! renderer, reads the framebuffer back and compares it with the software
//! renderer. Skipped (passes with a SKIP line) when freeglut is not installed
//! (see third_party/README.md) or no window can be made.

mod common;

use std::ffi::{c_char, c_int, CString};

use common::{build_backend_scene, check_pending_input, click_button_through, compare_backend, use_third_party_dlls, BackendReference,
             BackendScene, GlContext, TestGl, GL_COLOR_BUFFER_BIT, H, W};
use vangui::platform::{Platform, Renderer};
use vangui::{Context, Key, TextureId, Vec2};
use vangui::backends::glut::{Glut, PlatformGlut};
use vangui::backends::opengl2::RendererOpenGl2;
use vangui::backends::sys::glut::*;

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

unsafe extern "C" fn display() {}

/// One frame: GLUT delivers the input, VanGUI gets it, then the context frame.
fn frame(glut: &Glut, ctx: &mut Context, platform: &mut PlatformGlut, scene: &mut BackendScene) {
    if let Some(main_loop_event) = glut.ext.glutMainLoopEvent {
        // SAFETY: freeglut's event pump on the window's thread.
        unsafe { main_loop_event() };
    }
    let events = platform.poll_events().to_vec();
    ctx.feed_events(&events);
    platform.new_frame();
    platform.sync_context(ctx);
    ctx.set_display_size(platform.display_size());
    ctx.new_frame();
    build_backend_scene(ctx, scene);
    ctx.render();
}

#[test]
fn glut_opengl2() {
    use_third_party_dlls();
    let Some(glut) = Glut::open() else {
        println!("SKIP: no GLUT library (freeglut.dll / libglut.so.3)");
        return;
    };
    if !glut.is_freeglut() {
        println!("SKIP: classic GLUT (the test pumps events with freeglut's glutMainLoopEvent)");
        return;
    }
    let api = &glut.api;
    let arg0 = CString::new("glut_runtime").unwrap();
    let mut argv: [*mut c_char; 2] = [arg0.as_ptr() as *mut c_char, core::ptr::null_mut()];
    let mut argc: c_int = 1;
    // SAFETY (block): GLUT setup on this thread; argv outlives glutInit.
    let win = unsafe {
        (api.glutInit)(&mut argc, argv.as_mut_ptr());
        (api.glutInitDisplayMode)(GLUT_RGBA | GLUT_DOUBLE);
        (api.glutInitWindowSize)(W as c_int, H as c_int);
        let win = (api.glutCreateWindow)(c"vangui".as_ptr());
        if win <= 0 {
            println!("SKIP: glutCreateWindow failed");
            return;
        }
        (api.glutDisplayFunc)(Some(display));
        for _ in 0..5 {
            (glut.ext.glutMainLoopEvent.unwrap())();
        }
        println!("freeglut {}", (api.glutGet)(GLUT_VERSION));
        win
    };
    let mut failures: Vec<String> = Vec::new();

    let mut ctx = Context::new();
    ctx.set_fixed_delta_time(1.0 / 60.0);

    let mut platform = PlatformGlut::new(glut.clone());
    check!(failures, platform.init());
    let mut second = PlatformGlut::new(glut.clone());
    check!(failures, !second.init()); // GLUT state is global: one instance at a time
    let mut renderer = RendererOpenGl2::new();
    renderer.get_proc_address = Some(Box::new(GlContext::get_proc));
    check!(failures, renderer.init());
    let Some(tgl) = TestGl::load() else { panic!("FAIL: GL entry points for the read-back missing") };

    let mut scene = BackendScene::default();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    let mut reference = BackendReference::new(&mut ctx);
    let atlas = {
        let a = ctx.font_atlas();
        renderer.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, atlas != TextureId::NONE);
    ctx.font_atlas_mut().set_tex_id(atlas);

    platform.on_reshape(W as c_int, H as c_int);
    for _ in 0..3 {
        frame(&glut, &mut ctx, &mut platform, &mut scene);
    }
    check!(failures, platform.display_size().x == W as f32);
    check!(failures, platform.time_seconds() >= 0.0);

    let clicked = click_button_through(|x, y, down, up| {
        if down {
            platform.on_mouse(GLUT_LEFT_BUTTON, GLUT_DOWN, x as c_int, y as c_int);
        } else if up {
            platform.on_mouse(GLUT_LEFT_BUTTON, GLUT_UP, x as c_int, y as c_int);
        } else {
            platform.on_mouse(-1, GLUT_UP, x as c_int, y as c_int); // unknown button: position only
        }
        frame(&glut, &mut ctx, &mut platform, &mut scene);
        scene.clicks
    });
    check!(failures, clicked.is_some());
    platform.on_keyboard(b'a', 0, 0);
    frame(&glut, &mut ctx, &mut platform, &mut scene);
    frame(&glut, &mut ctx, &mut platform, &mut scene);
    check!(failures, ctx.is_key_down(Key::A));
    platform.on_keyboard_up(b'a', 0, 0);
    frame(&glut, &mut ctx, &mut platform, &mut scene);
    frame(&glut, &mut ctx, &mut platform, &mut scene);
    check!(failures, !ctx.is_key_down(Key::A));
    platform.on_mouse(-1, GLUT_UP, 390, 5);
    frame(&glut, &mut ctx, &mut platform, &mut scene);
    // Fix over C++: callbacks run before new_frame() (the documented C++
    // display-callback order) are not lost.
    failures.extend(check_pending_input(&mut platform, |p, x, y| p.on_motion(x as c_int, y as c_int)));

    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    // SAFETY (block): GL calls on the window's current context.
    unsafe {
        (tgl.viewport)(0, 0, W as i32, H as i32);
        (tgl.clear_color)(20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0);
        (tgl.clear)(GL_COLOR_BUFFER_BIT);
    }
    renderer.new_frame();
    renderer.render_draw_data(&ctx.draw_data());
    // SAFETY: plain GL query.
    check!(failures, unsafe { (tgl.get_error)() } == 0);
    let pixels = tgl.read(W as i32, H as i32);
    // SAFETY: GLUT's current window.
    unsafe { (api.glutSwapBuffers)() };
    let matched = compare_backend(&reference_px, &pixels, true);
    println!("GLUT + OpenGL 2 vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    renderer.shutdown();
    platform.shutdown();
    check!(failures, second.init()); // Rust: the slot is free again once the first shut down
    second.shutdown();
    drop(ctx);
    // SAFETY: our window.
    unsafe { (api.glutDestroyWindow)(win) };
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("glut runtime test passed");
}
