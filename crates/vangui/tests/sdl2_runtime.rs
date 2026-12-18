//! Port of `tests/test_backends_runtime.vg`, `VG_RT_SDL2`: [`PlatformSdl2`] +
//! [`RendererSdlRenderer2`] at run time.
//!
//! Opens a real (hidden) SDL window with SDL's software renderer, drives
//! VanGUI input through real SDL events (`SDL_PushEvent`, then the backend's
//! own `SDL_PollEvent` loop: a click on a button must register, typed text and
//! Backspace must reach the text field), renders with the SDL_Renderer
//! backend, reads the pixels back and compares them with the software
//! renderer. Skipped (passes with a SKIP line) when SDL 2 is not installed
//! (see third_party/README.md) or no window can be made.

mod common;

use std::ffi::{c_char, c_int, c_void, CStr};

use common::{build_backend_scene, check_pending_input, click_button_through, compare_backend, use_third_party_dlls, BackendReference,
             BackendScene, H, W};
use vangui::platform::{Platform, Renderer};
use vangui::{Context, MouseCursor, TextureId, Vec2};
use vangui::backends::sdl2::{PlatformSdl2, Sdl2};
use vangui::backends::sdlrenderer2::RendererSdlRenderer2;
use vangui::backends::sys::sdl2::*;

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

/// The C++ `frame` lambda.
fn frame(ctx: &mut Context, platform: &mut PlatformSdl2, scene: &mut BackendScene, failures: &mut Vec<String>) {
    platform.new_frame();
    let events = platform.poll_events().to_vec();
    platform.sync_context(ctx);
    ctx.feed_events(&events);
    let ds = platform.display_size();
    check!(failures, ds.x == W as f32 && ds.y == H as f32);
    ctx.new_frame();
    build_backend_scene(ctx, scene);
    ctx.render();
}

fn push(sdl: &Sdl2, mut ev: SDL_Event) {
    // SAFETY: SDL copies the event into its queue.
    unsafe { (sdl.api.SDL_PushEvent)(&mut ev) };
}

fn motion(window_id: u32, x: i32, y: i32) -> SDL_Event {
    let mut ev = SDL_Event::default();
    ev.motion = SDL_MouseMotionEvent { type_: SDL_MOUSEMOTION, windowID: window_id, x, y, ..Default::default() };
    ev
}

fn button(window_id: u32, down: bool, x: i32, y: i32) -> SDL_Event {
    let mut ev = SDL_Event::default();
    ev.button = SDL_MouseButtonEvent {
        type_: if down { SDL_MOUSEBUTTONDOWN } else { SDL_MOUSEBUTTONUP },
        windowID: window_id,
        button: SDL_BUTTON_LEFT,
        state: if down { SDL_PRESSED } else { SDL_RELEASED },
        x,
        y,
        ..Default::default()
    };
    ev
}

#[test]
fn sdl2_sdlrenderer2() {
    use_third_party_dlls();
    let Some(sdl) = Sdl2::open() else {
        println!("SKIP: no SDL 2.26+ library (SDL2.dll / libSDL2-2.0.so.0)");
        return;
    };
    let api = &sdl.api;
    // SAFETY (block): SDL setup on this thread; everything is destroyed at the end.
    let (window, sdl_renderer) = unsafe {
        if (api.SDL_Init)(SDL_INIT_VIDEO | SDL_INIT_EVENTS) != 0 {
            println!("SKIP: SDL_Init: {}", sdl.error());
            return;
        }
        let window = (api.SDL_CreateWindow)(c"vangui".as_ptr(), 0, 0, W as c_int, H as c_int, SDL_WINDOW_HIDDEN);
        if window.is_null() {
            println!("SKIP: SDL_CreateWindow: {}", sdl.error());
            (api.SDL_Quit)();
            return;
        }
        let r = (api.SDL_CreateRenderer)(window, -1, SDL_RENDERER_SOFTWARE);
        if r.is_null() {
            println!("SKIP: SDL_CreateRenderer: {}", sdl.error());
            (api.SDL_Quit)();
            return;
        }
        let driver = (api.SDL_GetCurrentVideoDriver)();
        let driver = if driver.is_null() { "?".into() } else { CStr::from_ptr(driver).to_string_lossy() };
        println!("SDL {}.{}.{}, video driver {}", sdl.version.0, sdl.version.1, sdl.version.2, driver);
        (window, r)
    };
    let mut failures: Vec<String> = Vec::new();

    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    ctx.set_fixed_delta_time(1.0 / 60.0);

    let mut platform = PlatformSdl2::new(sdl.clone());
    platform.window = window;
    check!(failures, platform.init());
    let mut renderer = RendererSdlRenderer2::new(sdl.clone());
    renderer.renderer = sdl_renderer;
    check!(failures, renderer.init());

    let mut scene = BackendScene::default();
    let mut reference = BackendReference::new(&mut ctx);
    let atlas = {
        let a = ctx.font_atlas();
        renderer.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, atlas != TextureId::NONE);
    ctx.font_atlas_mut().set_tex_id(atlas);

    // SAFETY: our window.
    let window_id = unsafe { (api.SDL_GetWindowID)(window) };
    for _ in 0..3 {
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    }

    // Input through real SDL events.
    let clicked = click_button_through(|x, y, down, up| {
        push(&sdl, motion(window_id, x as i32, y as i32));
        if down || up {
            push(&sdl, button(window_id, down, x as i32, y as i32));
        }
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        scene.clicks
    });
    check!(failures, clicked.is_some());
    let button_center = clicked.unwrap_or_default();

    // Keyboard + text through SDL: focus the text field, type, press Backspace.
    {
        let mut focus = SDL_Event::default();
        focus.window = SDL_WindowEvent { type_: SDL_WINDOWEVENT, windowID: window_id, event: SDL_WINDOWEVENT_FOCUS_GAINED, ..Default::default() };
        push(&sdl, focus);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        let mut focused = false;
        let mut y = button_center.y + 20.0;
        while y < 220.0 && !focused {
            for phase in 0..3 {
                push(&sdl, motion(window_id, 60, y as i32));
                if phase > 0 {
                    push(&sdl, button(window_id, phase == 1, 60, y as i32));
                }
                frame(&mut ctx, &mut platform, &mut scene, &mut failures);
            }
            focused = ctx.want_text_input();
            y += 6.0;
        }
        check!(failures, focused);
        let mut t = SDL_Event::default();
        let mut text = SDL_TextInputEvent { type_: SDL_TEXTINPUT, windowID: window_id, ..Default::default() };
        for (d, &b) in text.text.iter_mut().zip("Hi\u{e9}".as_bytes()) {
            *d = b as c_char;
        }
        t.text = text;
        push(&sdl, t);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        check!(failures, scene.typed == "Hi\u{e9}");
        for ty in [SDL_KEYDOWN, SDL_KEYUP] {
            let mut k = SDL_Event::default();
            k.key = SDL_KeyboardEvent {
                type_: ty,
                windowID: window_id,
                state: if ty == SDL_KEYDOWN { SDL_PRESSED } else { SDL_RELEASED },
                keysym: SDL_Keysym { sym: SDLK_BACKSPACE, scancode: SDL_SCANCODE_BACKSPACE, ..Default::default() },
                ..Default::default()
            };
            push(&sdl, k);
            frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        }
        check!(failures, scene.typed == "Hi");
        // Leave the field so both renderers draw the same (no caret blink).
        push(&sdl, motion(window_id, 380, 10));
        push(&sdl, button(window_id, true, 380, 10));
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        push(&sdl, button(window_id, false, 380, 10));
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    }
    // Fix over C++: events an application's own SDL_PollEvent loop hands to
    // process_event() before new_frame() are not lost.
    failures.extend(check_pending_input(&mut platform, |p, x, y| {
        let _ = p.process_event(&motion(window_id, x as i32, y as i32));
    }));

    // Picture.
    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    let mut pixels = vec![0u8; (W * H * 4) as usize];
    // SAFETY (block): our renderer; SDL writes W * H RGBA pixels with a W * 4 pitch.
    unsafe {
        (api.SDL_SetRenderDrawColor)(sdl_renderer, 20, 22, 28, 255);
        (api.SDL_RenderClear)(sdl_renderer);
        renderer.new_frame();
        renderer.render_draw_data(&ctx.draw_data());
        check!(failures, (api.SDL_RenderReadPixels)(sdl_renderer, core::ptr::null(), SDL_PIXELFORMAT_RGBA32, pixels.as_mut_ptr() as *mut c_void,
                                                    (W * 4) as c_int) == 0);
    }
    let matched = compare_backend(&reference_px, &pixels, false);
    println!("SDL_Renderer vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    // Texture churn and bad input.
    let rgba = vec![128u8; 32 * 32 * 4];
    for _ in 0..64 {
        let t = renderer.create_texture(32, 32, &rgba);
        check!(failures, t != TextureId::NONE);
        renderer.destroy_texture(t);
    }
    renderer.destroy_texture(TextureId(0xDEAD_BEEF));
    check!(failures, renderer.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(failures, renderer.create_texture(64, 64, &rgba) == TextureId::NONE); // Rust: short pixel buffer refused
    check!(failures, renderer.texture_count() == 1); // Rust: only the atlas is left
    platform.set_clipboard_text("vangui");
    check!(failures, platform.clipboard_text() == "vangui"); // Rust: the text comes back
    platform.set_cursor(MouseCursor::Hand);
    platform.update_monitors(&mut ctx);
    check!(failures, !ctx.platform_io().monitors.is_empty()); // Rust: at least one display
    platform.update_text_input(true);
    platform.update_text_input(false);

    renderer.shutdown();
    check!(failures, renderer.texture_count() == 0);
    platform.shutdown();
    drop(ctx);
    // SAFETY: our renderer and window; SDL is done.
    unsafe {
        (api.SDL_DestroyRenderer)(sdl_renderer);
        (api.SDL_DestroyWindow)(window);
        (api.SDL_Quit)();
    }
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("sdl2 runtime test passed");
}
