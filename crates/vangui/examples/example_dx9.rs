//! Win32 + Direct3D 9 example — port of `examples/example_dx9.vg`.
//!
//! The application owns the device (as with 1.x): it creates it, calls
//! BeginScene / EndScene / Present, and handles device loss / resize with
//! `invalidate_device_objects()` → `Reset()` → `create_device_objects()`.
//!
//! ```text
//! cargo run -p vangui --example example_dx9
//! ```
//!
//! Rust addition: with `VANGUI_EXAMPLE_FRAMES=<n>` set, the window closes by
//! itself after n frames (used to smoke-run the examples).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use vangui::platform::{Platform, Renderer};
    use vangui::{Context, EventType};
    use vangui::backends::dx9::RendererDx9;
    use vangui::backends::sys::d3d9::*;
    use vangui::backends::sys::{release, succeeded, wide, VoidPtr};
    use vangui::backends::win32::PlatformWin32;

    let frame_limit: Option<u64> = std::env::var("VANGUI_EXAMPLE_FRAMES").ok().and_then(|v| v.parse().ok());

    let mut platform = PlatformWin32::new();
    if !platform.init() {
        return std::process::ExitCode::from(1);
    }
    platform.set_title("VanGUI-RS — Win32 + Direct3D 9");

    // create_device
    let mut pp = D3DPRESENT_PARAMETERS {
        Windowed: 1,
        SwapEffect: D3DSWAPEFFECT_DISCARD,
        BackBufferFormat: D3DFMT_UNKNOWN, // the desktop format
        EnableAutoDepthStencil: 1,
        AutoDepthStencilFormat: D3DFMT_D16,
        PresentationInterval: D3DPRESENT_INTERVAL_ONE, // vsync
        ..Default::default()
    };
    // SAFETY: plain creation call.
    let mut d3d: VoidPtr = unsafe { Direct3DCreate9(D3D_SDK_VERSION) };
    let mut device: VoidPtr = core::ptr::null_mut();
    if !d3d.is_null() {
        // SAFETY: live IDirect3D9 and window.
        let hr = unsafe {
            Direct3D9(d3d).create_device(D3DADAPTER_DEFAULT, D3DDEVTYPE_HAL, platform.hwnd(), D3DCREATE_HARDWARE_VERTEXPROCESSING, &mut pp, &mut device)
        };
        if !succeeded(hr) {
            device = core::ptr::null_mut();
            // SAFETY: our reference.
            unsafe { release(&mut d3d) };
        }
    }
    if device.is_null() {
        let (t, c) = (wide("Direct3D 9 is not available."), wide("VanGUI-RS"));
        // SAFETY: NUL-terminated UTF-16 strings.
        unsafe { vangui::backends::sys::win32::MessageBoxW(core::ptr::null_mut(), t.as_ptr(), c.as_ptr(), vangui::backends::sys::win32::MB_OK | vangui::backends::sys::win32::MB_ICONERROR) };
        platform.shutdown();
        return std::process::ExitCode::from(1);
    }
    let dev = Device(device);

    let mut renderer = RendererDx9::default();
    renderer.set_device(device);
    let _ = renderer.init();
    let reset_device = |renderer: &mut RendererDx9, pp: &mut D3DPRESENT_PARAMETERS| {
        renderer.invalidate_device_objects();
        // SAFETY: our device.
        if succeeded(unsafe { dev.reset(pp) }) {
            renderer.create_device_objects();
        }
    };

    let mut ctx = Context::new();
    let _ = ctx.font_atlas_mut().build();
    let tex = {
        let atlas = ctx.font_atlas();
        renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
    };
    ctx.font_atlas_mut().set_tex_id(tex);

    let mut show_demo = true;
    let mut clear = [0.10f32, 0.10, 0.12];
    let mut device_lost = false;
    let mut frames = 0u64;
    while !platform.should_close() && frame_limit.is_none_or(|l| frames < l) {
        frames += 1;
        platform.new_frame();
        let events = platform.poll_events().to_vec();
        for ev in &events {
            if ev.kind == EventType::WindowResize && ev.delta.x > 0.0 && ev.delta.y > 0.0 {
                pp.BackBufferWidth = ev.delta.x as u32;
                pp.BackBufferHeight = ev.delta.y as u32;
                reset_device(&mut renderer, &mut pp);
            }
        }

        // Device lost (lock screen, fullscreen app, driver reset): wait until it can be reset.
        if device_lost {
            // SAFETY: our device.
            let hr = unsafe { dev.test_cooperative_level() };
            if hr == D3DERR_DEVICELOST {
                // SAFETY: plain sleep.
                unsafe { vangui::backends::sys::win32::Sleep(10) };
                continue;
            }
            if hr == D3DERR_DEVICENOTRESET {
                reset_device(&mut renderer, &mut pp);
            }
            device_lost = false;
        }

        renderer.new_frame();
        platform.sync_context(&mut ctx);
        ctx.set_display_size(platform.display_size());
        ctx.set_framebuffer_scale(platform.framebuffer_scale());
        ctx.feed_events(&events);
        ctx.new_frame();

        if show_demo {
            ctx.show_demo_window_with(Some(&mut show_demo));
        }
        if ctx.begin("Direct3D 9") {
            ctx.text(format!("Blur: {}", if renderer.blur_supported() { "StretchRect pyramid" } else { "tint only" }));
            ctx.text(format!("Indices: {}", if renderer.uses_32bit_indices() { "32-bit" } else { "16-bit" }));
            let _ = ctx.color_edit3("Clear", &mut clear);
            let _ = ctx.checkbox("Demo window", &mut show_demo);
        }
        ctx.end();
        ctx.render();

        let argb = 0xFF00_0000 | (((clear[0] * 255.0) as u32) << 16) | (((clear[1] * 255.0) as u32) << 8) | ((clear[2] * 255.0) as u32);
        // SAFETY: our device.
        unsafe {
            dev.set_render_state(D3DRS_ZENABLE, 0);
            dev.clear(D3DCLEAR_TARGET | D3DCLEAR_ZBUFFER, argb, 1.0, 0);
            if succeeded(dev.begin_scene()) {
                renderer.render_draw_data(&ctx.draw_data());
                dev.end_scene();
            }
            if dev.present() == D3DERR_DEVICELOST {
                device_lost = true;
            }
        }
        platform.set_cursor(ctx.mouse_cursor());
    }

    renderer.destroy_texture(ctx.font_atlas().tex_id());
    drop(ctx);
    renderer.shutdown();
    // SAFETY: our references.
    unsafe {
        release(&mut device);
        release(&mut d3d);
    }
    platform.shutdown();
    println!("example_dx9: {frames} frames");
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() { eprintln!("example_dx9 needs Windows (Win32 + Direct3D 9)."); }
