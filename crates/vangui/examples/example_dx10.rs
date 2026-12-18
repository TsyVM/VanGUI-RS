//! Win32 + Direct3D 10 example — port of `examples/example_dx10.vg`.
//!
//! The application owns the device and swap chain (as with 1.x).
//!
//! ```text
//! cargo run -p vangui --example example_dx10
//! ```
//!
//! Rust addition: with `VANGUI_EXAMPLE_FRAMES=<n>` set, the window closes by
//! itself after n frames (used to smoke-run the examples).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use vangui::platform::{Platform, Renderer};
    use vangui::{Context, EventType};
    use vangui::backends::dx10::RendererDx10;
    use vangui::backends::sys::d3d10::{self, D3D10CreateDeviceAndSwapChain, D3D10_DRIVER_TYPE_HARDWARE, D3D10_SDK_VERSION};
    use vangui::backends::sys::dxgi::*;
    use vangui::backends::sys::{release, succeeded, vtbl, wide, VoidPtr};
    use vangui::backends::win32::PlatformWin32;

    /// The application's D3D10 objects (the C++ globals).
    struct Gfx {
        device: VoidPtr,
        swap: VoidPtr,
        rtv: VoidPtr,
    }
    impl Gfx {
        fn create_rtv(&mut self) {
            let mut back: VoidPtr = core::ptr::null_mut();
            // SAFETY: live swap chain and device; the buffer reference is released.
            unsafe {
                if succeeded(swap_chain_get_buffer(self.swap, 0, &vtbl::id3d10texture2d::IID, &mut back)) && !back.is_null() {
                    if !succeeded(d3d10::Device(self.device).create_render_target_view(back, &mut self.rtv)) {
                        self.rtv = core::ptr::null_mut();
                    }
                    release(&mut back);
                }
            }
        }
    }
    let create_device = |hwnd| -> Option<Gfx> {
        let sd = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 2,
            BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: hwnd,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Windowed: 1,
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };
        let mut g = Gfx { device: core::ptr::null_mut(), swap: core::ptr::null_mut(), rtv: core::ptr::null_mut() };
        // SAFETY: plain creation call with a filled description.
        let hr = unsafe {
            D3D10CreateDeviceAndSwapChain(core::ptr::null_mut(), D3D10_DRIVER_TYPE_HARDWARE, core::ptr::null_mut(), 0, D3D10_SDK_VERSION, &sd,
                                          &mut g.swap, &mut g.device)
        };
        if !succeeded(hr) {
            return None;
        }
        g.create_rtv();
        if g.rtv.is_null() { None } else { Some(g) }
    };
    let frame_limit: Option<u64> = std::env::var("VANGUI_EXAMPLE_FRAMES").ok().and_then(|v| v.parse().ok());

    let mut platform = PlatformWin32::new();
    if !platform.init() {
        return std::process::ExitCode::from(1);
    }
    platform.set_title("VanGUI-RS — Win32 + Direct3D 10");
    let Some(mut g) = create_device(platform.hwnd()) else {
        let (t, c) = (wide("Direct3D 10 is not available."), wide("VanGUI-RS"));
        // SAFETY: NUL-terminated UTF-16 strings.
        unsafe { vangui::backends::sys::win32::MessageBoxW(core::ptr::null_mut(), t.as_ptr(), c.as_ptr(), vangui::backends::sys::win32::MB_OK | vangui::backends::sys::win32::MB_ICONERROR) };
        platform.shutdown();
        return std::process::ExitCode::from(1);
    };

    let mut renderer = RendererDx10::default();
    renderer.set_device(g.device);
    if !renderer.init() {
        platform.shutdown();
        return std::process::ExitCode::from(1);
    }

    let mut ctx = Context::new();
    let _ = ctx.font_atlas_mut().build();
    let tex = {
        let atlas = ctx.font_atlas();
        renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
    };
    ctx.font_atlas_mut().set_tex_id(tex);

    let mut show_demo = true;
    let mut clear = [0.10f32, 0.10, 0.12];
    let mut frames = 0u64;
    while !platform.should_close() && frame_limit.is_none_or(|l| frames < l) {
        frames += 1;
        platform.new_frame();
        let events = platform.poll_events().to_vec();
        for ev in &events {
            if ev.kind == EventType::WindowResize && ev.delta.x > 0.0 && ev.delta.y > 0.0 {
                // SAFETY: our view and swap chain.
                unsafe {
                    release(&mut g.rtv);
                    swap_chain_resize_buffers(g.swap, 0, ev.delta.x as u32, ev.delta.y as u32, DXGI_FORMAT_UNKNOWN, 0);
                }
                g.create_rtv();
            }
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
        if ctx.begin("Direct3D 10") {
            ctx.text(format!("Blur: {}", if renderer.blur_supported() { "shaders" } else { "tint only" }));
            let _ = ctx.color_edit3("Clear", &mut clear);
            let _ = ctx.checkbox("Demo window", &mut show_demo);
        }
        ctx.end();
        ctx.render();

        // SAFETY: our device, view and swap chain.
        unsafe {
            if !g.rtv.is_null() {
                let dev = d3d10::Device(g.device);
                dev.om_set_render_targets(&[g.rtv], core::ptr::null_mut());
                dev.clear_render_target_view(g.rtv, &[clear[0], clear[1], clear[2], 1.0]);
                renderer.render_draw_data(&ctx.draw_data());
            }
            swap_chain_present(g.swap, 1, 0);
        }
        platform.set_cursor(ctx.mouse_cursor());
    }

    renderer.destroy_texture(ctx.font_atlas().tex_id());
    drop(ctx);
    renderer.shutdown();
    // SAFETY: our references.
    unsafe {
        release(&mut g.rtv);
        release(&mut g.swap);
        release(&mut g.device);
    }
    platform.shutdown();
    println!("example_dx10: {frames} frames");
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() { eprintln!("example_dx10 needs Windows (Win32 + Direct3D 10)."); }
