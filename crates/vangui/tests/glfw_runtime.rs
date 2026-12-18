//! Port of `tests/test_backends_runtime.vg`, `VG_RT_GLFW`: [`PlatformGlfw`] +
//! [`RendererOpenGl3`] at run time.
//!
//! Opens a real window through GLFW (3.3 core context), drives VanGUI input
//! through the backend's own callbacks (GLFW cannot synthesise OS events, so
//! the test calls them as GLFW would: a click on a button must register, a
//! Ctrl+S chord must reach the key state), renders with the OpenGL 3 renderer,
//! reads the framebuffer back and compares it with the software renderer.
//! Skipped (passes with a SKIP line) when GLFW is not installed (see
//! third_party/README.md) or no window can be made.

mod common;

use std::ffi::{c_char, c_int, c_void, CStr};

use common::{build_backend_scene, check_pending_input, click_button_through, compare_backend, use_third_party_dlls, BackendReference,
             BackendScene, H, W};
use vangui::platform::{Platform, Renderer};
use vangui::{Context, Key, MouseCursor, TextureId, Vec2};
use vangui::backends::glfw::{Glfw, PlatformGlfw};
use vangui::backends::opengl3::loader::{GL_COLOR_BUFFER_BIT, GL_NO_ERROR, GL_PACK_ALIGNMENT};
use vangui::backends::opengl3::RendererOpenGl3;
use vangui::backends::sys::glfw::*;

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

unsafe extern "C" fn on_glfw_error(code: c_int, msg: *const c_char) {
    // SAFETY: GLFW passes a NUL-terminated message.
    let text = unsafe { if msg.is_null() { String::new() } else { CStr::from_ptr(msg).to_string_lossy().into_owned() } };
    println!("glfw error {code}: {text}");
}

/// One frame: the backend's new_frame, then `inject` (where GLFW would call
/// the callbacks: between new_frame and poll_events), then the context frame.
fn frame(ctx: &mut Context, platform: &mut PlatformGlfw, scene: &mut BackendScene, inject: impl FnOnce(&mut PlatformGlfw)) {
    platform.new_frame();
    inject(platform);
    let events = platform.poll_events().to_vec();
    platform.sync_context(ctx);
    ctx.feed_events(&events);
    ctx.set_display_size(platform.display_size());
    ctx.set_framebuffer_scale(platform.framebuffer_scale());
    ctx.new_frame();
    build_backend_scene(ctx, scene);
    ctx.render();
}

#[test]
fn glfw_opengl3() {
    use_third_party_dlls();
    let Some(glfw) = Glfw::open() else {
        println!("SKIP: no GLFW 3.3+ library (glfw3.dll / libglfw.so.3)");
        return;
    };
    let api = &glfw.api;
    // SAFETY (block): GLFW setup on this thread; the window is destroyed at the end.
    let window = unsafe {
        (api.glfwSetErrorCallback)(Some(on_glfw_error));
        if (api.glfwInit)() == 0 {
            println!("SKIP: glfwInit failed (no display)");
            return;
        }
        (api.glfwWindowHint)(GLFW_CONTEXT_VERSION_MAJOR, 3);
        (api.glfwWindowHint)(GLFW_CONTEXT_VERSION_MINOR, 3);
        (api.glfwWindowHint)(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
        (api.glfwWindowHint)(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);
        (api.glfwWindowHint)(GLFW_RESIZABLE, GLFW_FALSE);
        let window = (api.glfwCreateWindow)(W as c_int, H as c_int, c"vangui".as_ptr(), core::ptr::null_mut(), core::ptr::null_mut());
        if window.is_null() {
            println!("SKIP: glfwCreateWindow failed");
            (api.glfwTerminate)();
            return;
        }
        (api.glfwMakeContextCurrent)(window);
        println!("GLFW {}", CStr::from_ptr((api.glfwGetVersionString)()).to_string_lossy());
        window
    };
    let mut failures: Vec<String> = Vec::new();

    let mut ctx = Context::new();
    ctx.set_fixed_delta_time(1.0 / 60.0);

    let mut platform = PlatformGlfw::new(glfw.clone());
    platform.window = window;
    check!(failures, platform.init());
    let mut renderer = RendererOpenGl3::new();
    let g = glfw.clone();
    renderer.get_proc_address = Some(Box::new(move |name| g.get_proc_address(name)));
    check!(failures, renderer.init());

    let mut scene = BackendScene::default();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    let mut reference = BackendReference::new(&mut ctx);
    let atlas = {
        let a = ctx.font_atlas();
        renderer.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, atlas != TextureId::NONE);
    ctx.font_atlas_mut().set_tex_id(atlas);

    for _ in 0..3 {
        frame(&mut ctx, &mut platform, &mut scene, |_| {});
    }
    let ds = platform.display_size();
    check!(failures, ds.x == W as f32 && ds.y == H as f32);
    check!(failures, platform.time_seconds() >= 0.0);

    // Input through the backend's GLFW callbacks (GLFW cannot synthesise OS events).
    frame(&mut ctx, &mut platform, &mut scene, |p| {
        p.on_focus(GLFW_TRUE);
        p.on_cursor_enter(GLFW_TRUE);
    });
    let clicked = click_button_through(|x, y, down, up| {
        frame(&mut ctx, &mut platform, &mut scene, |p| {
            p.on_cursor_pos(f64::from(x), f64::from(y));
            if down {
                p.on_mouse_button(GLFW_MOUSE_BUTTON_LEFT, GLFW_PRESS, 0);
            }
            if up {
                p.on_mouse_button(GLFW_MOUSE_BUTTON_LEFT, GLFW_RELEASE, 0);
            }
        });
        scene.clicks
    });
    check!(failures, clicked.is_some());
    // A Ctrl+S chord reaches the key state with its modifier.
    frame(&mut ctx, &mut platform, &mut scene, |p| {
        p.on_key(GLFW_KEY_LEFT_CONTROL, 0, GLFW_PRESS, GLFW_MOD_CONTROL);
        p.on_key(GLFW_KEY_S, 0, GLFW_PRESS, GLFW_MOD_CONTROL);
    });
    frame(&mut ctx, &mut platform, &mut scene, |_| {});
    check!(failures, ctx.is_key_down(Key::S));
    check!(failures, ctx.is_key_down(Key::LeftControl));
    frame(&mut ctx, &mut platform, &mut scene, |p| {
        p.on_key(GLFW_KEY_S, 0, GLFW_RELEASE, GLFW_MOD_CONTROL);
        p.on_key(GLFW_KEY_LEFT_CONTROL, 0, GLFW_RELEASE, 0);
    });
    frame(&mut ctx, &mut platform, &mut scene, |_| {});
    check!(failures, !ctx.is_key_down(Key::S));
    frame(&mut ctx, &mut platform, &mut scene, |p| {
        p.on_scroll(0.0, 1.0);
        p.on_cursor_pos(390.0, 5.0);
    });
    // Fix over C++: callbacks run before new_frame() (an application's own
    // glfwPollEvents) are not lost.
    failures.extend(check_pending_input(&mut platform, |p, x, y| p.on_cursor_pos(f64::from(x), f64::from(y))));

    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    let (mut fbw, mut fbh) = (0, 0);
    let gl = renderer.functions().map(|f| f.gl);
    let mut pixels = vec![0u8; (W * H * 4) as usize];
    // SAFETY (block): GL calls on the window's current context; glReadPixels
    // writes W * H tightly packed RGBA pixels into `pixels`.
    unsafe {
        (api.glfwGetFramebufferSize)(window, &mut fbw, &mut fbh);
        if let Some(gl) = gl {
            (gl.glViewport)(0, 0, fbw, fbh);
            (gl.glClearColor)(20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0);
            (gl.glClear)(GL_COLOR_BUFFER_BIT);
        }
        renderer.new_frame();
        renderer.render_draw_data(&ctx.draw_data());
        if let Some(gl) = gl {
            check!(failures, (gl.glGetError)() == GL_NO_ERROR);
            (gl.glPixelStorei)(GL_PACK_ALIGNMENT, 1);
        }
        let read = glfw.get_proc_address("glReadPixels");
        check!(failures, !read.is_null());
        if !read.is_null() {
            let read_pixels: unsafe extern "system" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void) = core::mem::transmute(read);
            read_pixels(0, 0, W as c_int, H as c_int, 0x1908 /* GL_RGBA */, 0x1401 /* GL_UNSIGNED_BYTE */, pixels.as_mut_ptr() as *mut c_void);
        }
        (api.glfwSwapBuffers)(window);
    }
    let matched = compare_backend(&reference_px, &pixels, true);
    println!("GLFW + OpenGL 3 vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    platform.set_clipboard_text("vangui");
    check!(failures, platform.clipboard_text() == "vangui"); // Rust: the text comes back
    for c in [MouseCursor::None, MouseCursor::Arrow, MouseCursor::TextInput, MouseCursor::ResizeNS, MouseCursor::ResizeEW, MouseCursor::ResizeNESW,
              MouseCursor::ResizeNWSE, MouseCursor::Move, MouseCursor::Hand, MouseCursor::NotAllowed]
    {
        platform.set_cursor(c);
    }
    platform.update_monitors(&mut ctx);
    check!(failures, !ctx.platform_io().monitors.is_empty()); // Rust: at least the monitor the window is on

    renderer.shutdown();
    platform.shutdown();
    drop(ctx);
    drop(platform);
    // SAFETY: our window; GLFW is done.
    unsafe {
        (api.glfwDestroyWindow)(window);
        (api.glfwTerminate)();
    }
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("glfw runtime test passed");
}
