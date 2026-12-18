//! Port of `tests/test_backends_runtime.vg`, `VG_RT_ALLEGRO5`:
//! [`PlatformAllegro5`] + [`RendererAllegro5`] at run time.
//!
//! Opens a real Allegro display, drives VanGUI input through
//! `ALLEGRO_EVENT`s handed to `process_event()` (as an application's event
//! loop does: a click on a button must register), renders with the Allegro
//! renderer, locks the back buffer and compares it with the software
//! renderer. Skipped (passes with a SKIP line) when Allegro 5 is not installed
//! (see third_party/README.md) or no display can be made.

mod common;

use std::ffi::c_int;

use common::{build_backend_scene, check_pending_input, click_button_through, compare_backend, use_third_party_dlls, BackendReference,
             BackendScene, H, W};
use vangui::platform::{Platform, Renderer};
use vangui::{Context, Key, MouseCursor, TextureId, Vec2};
use vangui::backends::allegro5::{Allegro5, PlatformAllegro5, RendererAllegro5};
use vangui::backends::sys::allegro5::*;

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

/// The C++ `frame` lambda: the events collected so far, then the backend's frame.
fn frame(ctx: &mut Context, platform: &mut PlatformAllegro5, scene: &mut BackendScene) {
    let events = platform.poll_events().to_vec();
    ctx.feed_events(&events);
    platform.new_frame();
    platform.sync_context(ctx);
    ctx.new_frame();
    build_backend_scene(ctx, scene);
    ctx.render();
}

fn mouse(ty: u32, display: AlDisplay, x: i32, y: i32, button: u32) -> ALLEGRO_EVENT {
    let mut ev = ALLEGRO_EVENT::default();
    ev.mouse = ALLEGRO_MOUSE_EVENT {
        type_: ty,
        source: core::ptr::null_mut(),
        timestamp: 0.0,
        display,
        x,
        y,
        z: 0,
        w: 0,
        dx: 0,
        dy: 0,
        dz: 0,
        dw: 0,
        button,
        pressure: 0.0,
    };
    ev
}

#[test]
fn allegro5_platform_and_renderer() {
    use_third_party_dlls();
    let Some(al) = Allegro5::open() else {
        println!("SKIP: no Allegro 5.2 library (allegro-5.2.dll + allegro_primitives-5.2.dll)");
        return;
    };
    let api = &al.api;
    if !al.init() {
        println!("SKIP: al_init failed");
        return;
    }
    // SAFETY (block): Allegro setup on this thread; the display is destroyed at the end.
    let display = unsafe {
        (api.al_install_keyboard)();
        (api.al_install_mouse)();
        (al.prim.al_init_primitives_addon)();
        let d = (api.al_create_display)(W as c_int, H as c_int);
        if d.is_null() {
            println!("SKIP: al_create_display failed (no display)");
            (api.al_uninstall_system)();
            return;
        }
        d
    };
    println!("Allegro {}.{}.{} (release {})", al.version.0, al.version.1, al.version.2, al.version.3);
    let mut failures: Vec<String> = Vec::new();

    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    ctx.set_fixed_delta_time(1.0 / 60.0);

    let mut platform = PlatformAllegro5::new(al.clone());
    platform.display = display;
    check!(failures, platform.init());
    let mut renderer = RendererAllegro5::new(al.clone());
    check!(failures, renderer.init());

    let mut scene = BackendScene::default();
    let mut reference = BackendReference::new(&mut ctx);
    let atlas = {
        let a = ctx.font_atlas();
        renderer.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, atlas != TextureId::NONE);
    ctx.font_atlas_mut().set_tex_id(atlas);

    for _ in 0..3 {
        frame(&mut ctx, &mut platform, &mut scene);
    }
    let ds = platform.display_size();
    check!(failures, ds.x == W as f32 && ds.y == H as f32);

    // Input through ALLEGRO_EVENTs handed to process_event(), as an app's event loop does.
    let clicked = click_button_through(|x, y, down, up| {
        let _ = platform.process_event(&mouse(ALLEGRO_EVENT_MOUSE_AXES, display, x as i32, y as i32, 0));
        if down || up {
            let ty = if down { ALLEGRO_EVENT_MOUSE_BUTTON_DOWN } else { ALLEGRO_EVENT_MOUSE_BUTTON_UP };
            let _ = platform.process_event(&mouse(ty, display, x as i32, y as i32, 1));
        }
        frame(&mut ctx, &mut platform, &mut scene);
        scene.clicks
    });
    check!(failures, clicked.is_some());
    {
        let _ = platform.process_event(&mouse(ALLEGRO_EVENT_MOUSE_AXES, display, 390, 5, 0));
        frame(&mut ctx, &mut platform, &mut scene);
    }
    // Rust: events of another display are not ours; a key reaches the key state;
    // button 6 is refused; a character event types nothing outside a text field.
    check!(failures, !platform.process_event(&mouse(ALLEGRO_EVENT_MOUSE_AXES, core::ptr::null_mut(), 1, 1, 0)));
    check!(failures, !platform.process_event(&mouse(ALLEGRO_EVENT_MOUSE_BUTTON_DOWN, display, 1, 1, 6)));
    let mut kb = ALLEGRO_KEYBOARD_EVENT {
        type_: ALLEGRO_EVENT_KEY_DOWN,
        source: core::ptr::null_mut(),
        timestamp: 0.0,
        display,
        keycode: ALLEGRO_KEY_S,
        unichar: 0,
        modifiers: 0,
        repeat: false,
    };
    let mut k = ALLEGRO_EVENT { keyboard: kb };
    check!(failures, platform.process_event(&k));
    frame(&mut ctx, &mut platform, &mut scene);
    frame(&mut ctx, &mut platform, &mut scene);
    check!(failures, ctx.is_key_down(Key::S));
    kb.type_ = ALLEGRO_EVENT_KEY_UP;
    k.keyboard = kb;
    check!(failures, platform.process_event(&k));
    frame(&mut ctx, &mut platform, &mut scene);
    frame(&mut ctx, &mut platform, &mut scene);
    check!(failures, !ctx.is_key_down(Key::S));
    // Fix over C++: events handed to process_event() before new_frame() (the
    // documented C++ order) are not lost.
    failures.extend(check_pending_input(&mut platform, |p, x, y| {
        let _ = p.process_event(&mouse(ALLEGRO_EVENT_MOUSE_AXES, display, x as i32, y as i32, 0));
    }));

    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    let mut pixels = vec![0u8; (W * H * 4) as usize];
    // SAFETY (block): Allegro drawing on the display's back buffer; the lock
    // is read row by row within its pitch.
    unsafe {
        (api.al_set_target_backbuffer)(display);
        (api.al_clear_to_color)((api.al_map_rgb)(20, 22, 28));
        renderer.new_frame();
        renderer.render_draw_data(&ctx.draw_data());
        let bb = (api.al_get_backbuffer)(display);
        let lock = (api.al_lock_bitmap)(bb, ALLEGRO_PIXEL_FORMAT_ABGR_8888_LE, ALLEGRO_LOCK_READONLY);
        check!(failures, !lock.is_null());
        if let Some(l) = lock.as_ref() {
            for y in 0..H as usize {
                let src = (l.data as *const u8).offset(y as isize * l.pitch as isize);
                core::ptr::copy_nonoverlapping(src, pixels.as_mut_ptr().add(y * W as usize * 4), W as usize * 4);
            }
            (api.al_unlock_bitmap)(bb);
        }
        (api.al_flip_display)();
    }
    let matched = compare_backend(&reference_px, &pixels, false);
    println!("Allegro 5 vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    let rgba = vec![128u8; 32 * 32 * 4];
    for _ in 0..64 {
        let t = renderer.create_texture(32, 32, &rgba);
        check!(failures, t != TextureId::NONE);
        renderer.destroy_texture(t);
    }
    renderer.destroy_texture(TextureId(0xDEAD_BEEF));
    check!(failures, renderer.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(failures, renderer.create_texture(64, 64, &rgba) == TextureId::NONE); // Rust: short pixel buffer refused
    check!(failures, renderer.texture_count() == 1);
    platform.set_cursor(MouseCursor::Hand);
    platform.set_cursor(MouseCursor::None);
    platform.set_clipboard_text("vangui");
    check!(failures, platform.clipboard_text() == "vangui"); // Rust: the text comes back

    renderer.shutdown();
    check!(failures, renderer.texture_count() == 0);
    platform.shutdown();
    drop(ctx);
    // SAFETY: our display; Allegro is done.
    unsafe {
        (api.al_destroy_display)(display);
        (al.prim.al_shutdown_primitives_addon)();
        (api.al_uninstall_system)();
    }
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("allegro5 runtime test passed");
}
