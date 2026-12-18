//! [`PlatformSdl3`] + [`RendererSdlRenderer3`], [`RendererSdlGpu3`] and
//! [`AudioDeviceSdl3`] at run time. The C++ tree has no SDL 3 runtime test;
//! this one follows `tests/test_backends_runtime.vg` (`VG_RT_SDL2`) check for
//! check with SDL 3's events, then renders the same frame with the SDL GPU
//! renderer into an offscreen texture.
//!
//! Real (hidden) SDL window with SDL's software renderer, input through real
//! SDL events (`SDL_PushEvent`, then the backend's own `SDL_PollEvent` loop),
//! pixels read back and compared with the software renderer. Skipped (passes
//! with a SKIP line) when SDL 3 is not installed (see third_party/README.md)
//! or no window / GPU device / audio device can be made.

mod common;

use std::ffi::{c_int, CStr};
use std::rc::Rc;

use common::{build_backend_scene, check_pending_input, click_button_through, compare_backend, use_third_party_dlls, BackendReference,
             BackendScene, H, W};
use vangui::platform::{Platform, Renderer};
use vangui::{Context, Key, MouseCursor, TextureId, Vec2};
use vangui::backends::sdl3::{AudioDeviceSdl3, PlatformSdl3, Sdl3};
use vangui::backends::sdlgpu3::RendererSdlGpu3;
use vangui::backends::sdlrenderer3::RendererSdlRenderer3;
use vangui::backends::sys::sdl3::*;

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

fn frame(ctx: &mut Context, platform: &mut PlatformSdl3, scene: &mut BackendScene, failures: &mut Vec<String>) {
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

fn push(sdl: &Sdl3, mut ev: SDL_Event) {
    // SAFETY: SDL copies the event into its queue.
    unsafe { (sdl.api.SDL_PushEvent)(&mut ev) };
}

fn motion(window_id: u32, x: f32, y: f32) -> SDL_Event {
    let mut ev = SDL_Event::default();
    ev.motion = SDL_MouseMotionEvent { type_: SDL_EVENT_MOUSE_MOTION, windowID: window_id, x, y, ..Default::default() };
    ev
}

fn button(window_id: u32, down: bool, x: f32, y: f32) -> SDL_Event {
    let mut ev = SDL_Event::default();
    ev.button = SDL_MouseButtonEvent {
        type_: if down { SDL_EVENT_MOUSE_BUTTON_DOWN } else { SDL_EVENT_MOUSE_BUTTON_UP },
        windowID: window_id,
        button: SDL_BUTTON_LEFT,
        down,
        x,
        y,
        ..Default::default()
    };
    ev
}

fn key(window_id: u32, down: bool, k: SDL_Keycode, m: u16) -> SDL_Event {
    let mut ev = SDL_Event::default();
    ev.key = SDL_KeyboardEvent {
        type_: if down { SDL_EVENT_KEY_DOWN } else { SDL_EVENT_KEY_UP },
        windowID: window_id,
        key: k,
        mod_: m,
        down,
        ..Default::default()
    };
    ev
}

/// The SDL_Renderer's pixels as tightly packed top-down RGBA.
fn read_renderer(sdl: &Sdl3, r: SdlRenderer) -> Option<Vec<u8>> {
    let api = &sdl.api;
    // SAFETY (block): SDL surfaces we own; rows are read within each surface's pitch.
    unsafe {
        let s = (api.SDL_RenderReadPixels)(r, core::ptr::null());
        if s.is_null() {
            return None;
        }
        let c = (api.SDL_ConvertSurface)(s, SDL_PIXELFORMAT_RGBA32);
        (api.SDL_DestroySurface)(s);
        if c.is_null() {
            return None;
        }
        let cs = &*c;
        let mut out = vec![0u8; (W * H * 4) as usize];
        if cs.w as u32 >= W && cs.h as u32 >= H {
            for y in 0..H as usize {
                let src = (cs.pixels as *const u8).add(y * cs.pitch as usize);
                core::ptr::copy_nonoverlapping(src, out.as_mut_ptr().add(y * W as usize * 4), W as usize * 4);
            }
        }
        (api.SDL_DestroySurface)(c);
        Some(out)
    }
}

/// Renders `ctx`'s current frame with the SDL GPU renderer into an offscreen
/// RGBA texture and reads it back; None (with the reason printed) when the
/// machine has no SDL GPU device.
fn render_sdlgpu(sdl: &Rc<Sdl3>, driver: Option<&CStr>, ctx: &mut Context, scene: &mut BackendScene, failures: &mut Vec<String>) -> Option<Vec<u8>> {
    let api = &sdl.api;
    // SAFETY (block): SDL GPU calls on a device made here and destroyed at the
    // end; every create-info / region points at live locals; the download is
    // read within the transfer buffer's W * H * 4 bytes.
    unsafe {
        let device = (api.SDL_CreateGPUDevice)(SDL_GPU_SHADERFORMAT_SPIRV | SDL_GPU_SHADERFORMAT_DXBC, false, driver.map_or(core::ptr::null(), |d| d.as_ptr()));
        if device.is_null() {
            println!("SKIP SDL GPU ({driver:?}): SDL_CreateGPUDevice: {}", sdl.error());
            return None;
        }
        let driver = (api.SDL_GetGPUDeviceDriver)(device);
        println!("SDL GPU driver {}", if driver.is_null() { "?".into() } else { CStr::from_ptr(driver).to_string_lossy() });
        let mut r = RendererSdlGpu3::new(sdl.clone());
        check!(failures, !r.init()); // no device yet
        r.device = device;
        check!(failures, !r.init()); // no target format yet
        r.color_target_format = SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM;
        check!(failures, r.init());
        check!(failures, r.ready());
        for l in r.take_log() {
            println!("sdlgpu3: {l}");
        }
        let atlas = {
            let a = ctx.font_atlas();
            r.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
        };
        check!(failures, atlas != TextureId::NONE);
        ctx.font_atlas_mut().set_tex_id(atlas);
        ctx.new_frame();
        build_backend_scene(ctx, scene);
        ctx.render();

        let ti = SDL_GPUTextureCreateInfo {
            type_: SDL_GPU_TEXTURETYPE_2D,
            format: SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM,
            usage: SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width: W,
            height: H,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            props: 0,
        };
        let target = (api.SDL_CreateGPUTexture)(device, &ti);
        let tbi = SDL_GPUTransferBufferCreateInfo { usage: SDL_GPU_TRANSFERBUFFERUSAGE_DOWNLOAD, size: W * H * 4, props: 0 };
        let download = (api.SDL_CreateGPUTransferBuffer)(device, &tbi);
        check!(failures, !target.is_null() && !download.is_null());
        let mut out = None;
        if !target.is_null() && !download.is_null() {
            let cmd = (api.SDL_AcquireGPUCommandBuffer)(device);
            r.command_buffer = cmd;
            r.new_frame();
            {
                let dd = ctx.draw_data();
                r.prepare_draw_data(&dd);
                let mut cti: SDL_GPUColorTargetInfo = SDL_GPUColorTargetInfo { texture: target, ..Default::default() };
                cti.clear_color = SDL_FColor { r: 20.0 / 255.0, g: 22.0 / 255.0, b: 28.0 / 255.0, a: 1.0 };
                cti.load_op = SDL_GPU_LOADOP_CLEAR;
                cti.store_op = SDL_GPU_STOREOP_STORE;
                let pass = (api.SDL_BeginGPURenderPass)(cmd, &cti, 1, core::ptr::null());
                r.render_pass = pass;
                r.render_draw_data(&dd);
                (api.SDL_EndGPURenderPass)(pass);
                r.render_pass = core::ptr::null_mut();
                // Drawing again without a new prepare_draw_data() does nothing (C++: prepared_ is spent).
            }
            let copy = (api.SDL_BeginGPUCopyPass)(cmd);
            let region = SDL_GPUTextureRegion { texture: target, w: W, h: H, d: 1, ..Default::default() };
            let dst = SDL_GPUTextureTransferInfo { transfer_buffer: download, ..Default::default() };
            (api.SDL_DownloadFromGPUTexture)(copy, &region, &dst);
            (api.SDL_EndGPUCopyPass)(copy);
            check!(failures, (api.SDL_SubmitGPUCommandBuffer)(cmd));
            r.command_buffer = core::ptr::null_mut();
            check!(failures, (api.SDL_WaitForGPUIdle)(device));
            let p = (api.SDL_MapGPUTransferBuffer)(device, download, false) as *const u8;
            check!(failures, !p.is_null());
            if !p.is_null() {
                out = Some(core::slice::from_raw_parts(p, (W * H * 4) as usize).to_vec());
                (api.SDL_UnmapGPUTransferBuffer)(device, download);
            }
        }
        // Texture churn, bad ids.
        let rgba = vec![200u8; 16 * 16 * 4];
        for _ in 0..32 {
            let t = r.create_texture(16, 16, &rgba);
            check!(failures, t != TextureId::NONE);
            r.destroy_texture(t);
        }
        r.destroy_texture(TextureId(0xDEAD_BEEF));
        check!(failures, r.texture_count() == 1);
        r.shutdown();
        check!(failures, r.texture_count() == 0 && !r.ready());
        r.shutdown(); // twice is harmless
        if !target.is_null() {
            (api.SDL_ReleaseGPUTexture)(device, target);
        }
        if !download.is_null() {
            (api.SDL_ReleaseGPUTransferBuffer)(device, download);
        }
        for l in r.take_log() {
            println!("sdlgpu3: {l}");
        }
        (api.SDL_DestroyGPUDevice)(device);
        out
    }
}

#[test]
fn sdl3_platform_and_renderers() {
    use_third_party_dlls();
    let Some(sdl) = Sdl3::open() else {
        println!("SKIP: no SDL 3 library (SDL3.dll / libSDL3.so.0)");
        return;
    };
    let api = &sdl.api;
    // SAFETY (block): SDL setup on this thread; everything is destroyed at the end.
    let (window, sdl_renderer) = unsafe {
        if !(api.SDL_Init)(SDL_INIT_VIDEO | SDL_INIT_EVENTS) {
            println!("SKIP: SDL_Init: {}", sdl.error());
            return;
        }
        let window = (api.SDL_CreateWindow)(c"vangui".as_ptr(), W as c_int, H as c_int, SDL_WINDOW_HIDDEN);
        if window.is_null() {
            println!("SKIP: SDL_CreateWindow: {}", sdl.error());
            (api.SDL_Quit)();
            return;
        }
        let r = (api.SDL_CreateRenderer)(window, SDL_SOFTWARE_RENDERER.as_ptr());
        if r.is_null() {
            println!("SKIP: SDL_CreateRenderer: {}", sdl.error());
            (api.SDL_DestroyWindow)(window);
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

    let mut platform = PlatformSdl3::new(sdl.clone());
    platform.window = window;
    check!(failures, platform.init());
    let mut renderer = RendererSdlRenderer3::new(sdl.clone());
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
        push(&sdl, motion(window_id, x, y));
        if down || up {
            push(&sdl, button(window_id, down, x, y));
        }
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        scene.clicks
    });
    check!(failures, clicked.is_some());
    let button_center = clicked.unwrap_or_default();

    // Keyboard + text: focus the text field, type, press Backspace.
    {
        let mut focus = SDL_Event::default();
        focus.window = SDL_WindowEvent { type_: SDL_EVENT_WINDOW_FOCUS_GAINED, windowID: window_id, ..Default::default() };
        push(&sdl, focus);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        let mut focused = false;
        let mut y = button_center.y + 20.0;
        while y < 220.0 && !focused {
            for phase in 0..3 {
                push(&sdl, motion(window_id, 60.0, y));
                if phase > 0 {
                    push(&sdl, button(window_id, phase == 1, 60.0, y));
                }
                frame(&mut ctx, &mut platform, &mut scene, &mut failures);
            }
            focused = ctx.want_text_input();
            y += 6.0;
        }
        check!(failures, focused);
        platform.update_text_input(focused);
        // SDL 3 text events carry a pointer: the string must outlive the poll.
        let text = c"Hi\u{e9}";
        let mut t = SDL_Event::default();
        t.text = SDL_TextInputEvent { type_: SDL_EVENT_TEXT_INPUT, reserved: 0, timestamp: 0, windowID: window_id, text: text.as_ptr() };
        push(&sdl, t);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        check!(failures, scene.typed == "Hi\u{e9}");
        for down in [true, false] {
            let mut k = key(window_id, down, SDLK_BACKSPACE, 0);
            k.key.scancode = SDL_SCANCODE_BACKSPACE;
            push(&sdl, k);
            frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        }
        check!(failures, scene.typed == "Hi");
        platform.update_text_input(false);
        // Leave the field so both renderers draw the same (no caret blink).
        push(&sdl, motion(window_id, 380.0, 10.0));
        push(&sdl, button(window_id, true, 380.0, 10.0));
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        push(&sdl, button(window_id, false, 380.0, 10.0));
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
        frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    }
    // A Ctrl+S chord reaches the key state with its modifier; key repeats are dropped.
    push(&sdl, key(window_id, true, SDLK_LCTRL, SDL_KMOD_LCTRL));
    push(&sdl, key(window_id, true, SDLK_S, SDL_KMOD_LCTRL));
    frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    check!(failures, ctx.is_key_down(Key::S) && ctx.is_key_down(Key::LeftControl));
    let mut repeat_up = key(window_id, false, SDLK_S, SDL_KMOD_LCTRL);
    repeat_up.key.repeat = true;
    push(&sdl, repeat_up);
    frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    check!(failures, ctx.is_key_down(Key::S));
    push(&sdl, key(window_id, false, SDLK_S, SDL_KMOD_LCTRL));
    push(&sdl, key(window_id, false, SDLK_LCTRL, 0));
    frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    check!(failures, !ctx.is_key_down(Key::S));
    // Mouse leave moves the mouse off every window.
    let mut leave = SDL_Event::default();
    leave.window = SDL_WindowEvent { type_: SDL_EVENT_WINDOW_MOUSE_LEAVE, windowID: window_id, ..Default::default() };
    push(&sdl, leave);
    frame(&mut ctx, &mut platform, &mut scene, &mut failures);
    check!(failures, ctx.get_mouse_pos().x < -1.0e30);
    // Fix over C++: events an application's own SDL_PollEvent loop hands to
    // process_event() before new_frame() are not lost.
    failures.extend(check_pending_input(&mut platform, |p, x, y| {
        let _ = p.process_event(&motion(window_id, x, y));
    }));

    // Picture: SDL_Renderer.
    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    // SAFETY: our renderer.
    unsafe {
        (api.SDL_SetRenderDrawColor)(sdl_renderer, 20, 22, 28, 255);
        (api.SDL_RenderClear)(sdl_renderer);
    }
    renderer.new_frame();
    renderer.render_draw_data(&ctx.draw_data());
    let pixels = read_renderer(&sdl, sdl_renderer);
    check!(failures, pixels.is_some());
    let matched = pixels.map_or(0.0, |p| compare_backend(&reference_px, &p, false));
    println!("SDL_Renderer 3 vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    // Picture: SDL GPU, same frame.
    // The default driver (Direct3D 12 here: DXBC shaders), then Vulkan (SPIR-V) where SDL has it.
    for driver in [None, Some(c"vulkan")] {
        if let Some(gpu_px) = render_sdlgpu(&sdl, driver, &mut ctx, &mut scene, &mut failures) {
            let matched = compare_backend(&reference_px, &gpu_px, false);
            println!("SDL GPU ({}) vs software: {:.2}% pixels within tolerance", driver.map_or("default".into(), |d| d.to_string_lossy()), matched * 100.0);
            check!(failures, matched > 0.97);
        }
    }
    ctx.font_atlas_mut().set_tex_id(atlas);

    // Texture churn and bad input.
    let rgba = vec![128u8; 32 * 32 * 4];
    for _ in 0..64 {
        let t = renderer.create_texture(32, 32, &rgba);
        check!(failures, t != TextureId::NONE);
        renderer.destroy_texture(t);
    }
    renderer.destroy_texture(TextureId(0xDEAD_BEEF));
    check!(failures, renderer.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(failures, renderer.create_texture(64, 64, &rgba) == TextureId::NONE);
    check!(failures, renderer.texture_count() == 1);
    platform.set_clipboard_text("vangui");
    check!(failures, platform.clipboard_text() == "vangui");
    for c in [MouseCursor::None, MouseCursor::Arrow, MouseCursor::Hand, MouseCursor::NotAllowed, MouseCursor::Progress] {
        platform.set_cursor(c);
    }
    platform.update_monitors(&mut ctx);
    check!(failures, !ctx.platform_io().monitors.is_empty());
    check!(failures, ctx.platform_io().monitors.iter().all(|m| m.dpi_scale > 0.0));

    // Audio: the mixer through an SDL audio stream (skipped without a device).
    // SAFETY: SDL subsystem init on this thread.
    if unsafe { (api.SDL_Init)(SDL_INIT_AUDIO) } {
        let mut audio = AudioDeviceSdl3::new(sdl.clone());
        check!(failures, !audio.open(ctx.audio_mixer(), 48000, 3)); // 3 channels refused
        check!(failures, !audio.open(ctx.audio_mixer(), 4000, 2)); // rate refused
        if audio.open(ctx.audio_mixer(), 48000, 2) {
            check!(failures, audio.is_open());
            std::thread::sleep(std::time::Duration::from_millis(100)); // the callback runs
            audio.close();
            check!(failures, !audio.is_open());
            println!("SDL audio stream opened, played and closed");
        } else {
            println!("SKIP audio: no playback device ({})", sdl.error());
        }
    } else {
        println!("SKIP audio: SDL_Init(AUDIO): {}", sdl.error());
    }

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
    println!("sdl3 runtime test passed");
}
