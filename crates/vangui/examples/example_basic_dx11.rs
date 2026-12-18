//! Basic DX11 example — port of `examples/example_basic_dx11.vg`.
//!
//! A minimal complete application demonstrating VanGUI-RS with Win32 +
//! Direct3D 11: window creation, VanGUI-RS initialisation, the main loop, and
//! cleanup.
//!
//! ```text
//! cargo run -p vangui --example example_basic_dx11
//! ```
//!
//! Rust additions: with `VANGUI_EXAMPLE_FRAMES=<n>` set, the window closes by
//! itself after n frames (used to smoke-run the examples); the "Clear Color"
//! editor is fed to the renderer (in C++ it edits a value nothing reads).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use vangui::platform::{Platform, Renderer};
    use vangui::{Context, EventType};
    use vangui::backends::dx11::RendererDx11;
    use vangui::backends::win32::audio::AudioDeviceWin32;
    use vangui::backends::win32::PlatformWin32;

    let error = |text: &str| {
        let (t, c) = (vangui::backends::sys::wide(text), vangui::backends::sys::wide("VanGUI-RS Error"));
        // SAFETY: NUL-terminated UTF-16 strings.
        unsafe { vangui::backends::sys::win32::MessageBoxW(core::ptr::null_mut(), t.as_ptr(), c.as_ptr(), vangui::backends::sys::win32::MB_OK | vangui::backends::sys::win32::MB_ICONERROR) };
        std::process::ExitCode::from(1)
    };
    let frame_limit: Option<u64> = std::env::var("VANGUI_EXAMPLE_FRAMES").ok().and_then(|v| v.parse().ok());

    // -------------------------------------------------------------------------
    // 1. Create the platform and renderer backends
    // -------------------------------------------------------------------------
    let mut platform = PlatformWin32::new();
    let mut renderer = RendererDx11::new();
    if !platform.init() {
        return error("Failed to initialize Win32 platform.");
    }
    platform.set_title("VanGUI-RS — Basic Example (DX11)");
    renderer.set_hwnd(platform.hwnd());
    if !renderer.init() {
        platform.shutdown();
        return error("Failed to initialize Direct3D 11 renderer.");
    }

    // -------------------------------------------------------------------------
    // 2. Initialize the VanGUI-RS context (dark theme + embedded font included)
    // -------------------------------------------------------------------------
    let mut ctx = Context::new();
    if ctx.font_atlas_mut().build().is_err() {
        renderer.shutdown();
        platform.shutdown();
        return error("Failed to build font atlas.");
    }
    let font_tex = {
        let atlas = ctx.font_atlas();
        renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
    };
    ctx.font_atlas_mut().set_tex_id(font_tex);

    // Audio: the mixer plays through waveOut on its own thread.
    let mut audio = AudioDeviceWin32::default();
    let audio_ok = audio.open(ctx.audio_mixer(), 48000, 2, 1024);
    let n = 48000 / 4;
    let tone: Vec<f32> = (0..n)
        .map(|i| 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin() * (1.0 - i as f32 / n as f32))
        .collect();
    let beep = vangui::audio::audio_make_clip(tone, 1, 48000);

    // Controller: A presses the focused widget, the dpad / left stick move focus.
    ctx.nav_enable();

    // -------------------------------------------------------------------------
    // 3. Application state
    // -------------------------------------------------------------------------
    let mut show_demo = true;
    let mut show_metrics = false;
    let mut clear_color = [0.08f32, 0.08, 0.10];
    let mut slider_val = 0.5f32;
    let mut counter = 0;
    let mut checkbox_val = true;
    let mut name = String::from("Hello, VanGUI-RS!");

    // -------------------------------------------------------------------------
    // 4. Main loop
    // -------------------------------------------------------------------------
    let mut frames = 0u64;
    while !platform.should_close() && frame_limit.is_none_or(|l| frames < l) {
        frames += 1;
        platform.new_frame();
        let events = platform.poll_events().to_vec();
        for ev in &events {
            if ev.kind == EventType::WindowResize {
                renderer.handle_resize(ev.delta.x as u32, ev.delta.y as u32);
            }
        }
        renderer.set_clear_color(clear_color[0], clear_color[1], clear_color[2], 1.0);
        renderer.new_frame();
        platform.sync_context(&mut ctx);
        ctx.set_display_size(platform.display_size());
        ctx.set_framebuffer_scale(platform.framebuffer_scale());
        ctx.feed_events(&events);
        ctx.new_frame();

        if show_demo {
            ctx.show_demo_window_with(Some(&mut show_demo));
        }
        if show_metrics {
            ctx.show_metrics_window_with(Some(&mut show_metrics));
        }

        // The same UI written with the one-liner layer (see vangui::oneliners).
        let mut play = false;
        let mut rumble = false;
        ctx.window("VanGUI-RS Controls", |ctx| {
            ctx.text("Welcome to VanGUI-RS!");
            ctx.separator();
            ctx.button_then("Click Me", || counter += 1);
            ctx.same_line();
            ctx.text(format!("Count: {counter}"));
            ctx.slider("Slider", &mut slider_val, 0.0, 1.0);
            ctx.checkbox("Enable Feature", &mut checkbox_val);
            ctx.input_value("Name", &mut name);
            let _ = ctx.color_edit3("Clear Color", &mut clear_color);
            ctx.separator();
            ctx.separator();
            ctx.text(format!("Audio: {}", if audio_ok { "waveOut ready" } else { "unavailable" }));
            ctx.button_then("Play tone", || play = true);
            ctx.text(format!("Controller: {}", if ctx.gamepad_connected() { "connected" } else { "none" }));
            if ctx.gamepad_connected() {
                let stick = ctx.gamepad_stick();
                let rt = ctx.gamepad_trigger_with(true);
                ctx.text(format!("Left stick {:.2}, {:.2}  RT {:.2}", stick.x, stick.y, rt));
                ctx.button_then("Rumble", || rumble = true);
            }
            ctx.separator();
            ctx.checkbox("Show Demo Window", &mut show_demo);
            ctx.checkbox("Show Metrics", &mut show_metrics);
            ctx.text(format!("Frame time: {:.3} ms", f64::from(ctx.delta_time()) * 1000.0));
        });
        if play {
            let _ = ctx.audio_play_with(&beep, 0.8, 0.0, false);
        }
        if rumble {
            let _ = ctx.gamepad_rumble_with(0.6, 0.3, 0.3);
        }

        ctx.render();
        renderer.render_draw_data(&ctx.draw_data());
        platform.set_cursor(ctx.mouse_cursor());
    }

    // -------------------------------------------------------------------------
    // 5. Cleanup
    // -------------------------------------------------------------------------
    audio.close();
    renderer.destroy_texture(font_tex);
    drop(ctx);
    renderer.shutdown();
    platform.shutdown();
    println!("example_basic_dx11: {frames} frames");
    std::process::ExitCode::SUCCESS
}

#[cfg(not(windows))]
fn main() { eprintln!("example_basic_dx11 needs Windows (Win32 + Direct3D 11)."); }
