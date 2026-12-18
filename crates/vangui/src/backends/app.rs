//! One-call applications: the window, the renderer, the font texture and the
//! frame loop in one function, so a program is its UI and nothing else.
//!
//! ```no_run
//! fn main() -> Result<(), String> {
//!     let mut volume = 0.5f32;
//!     vangui::run("Settings", move |ui| {
//!         ui.slider("Volume", &mut volume, 0.0, 1.0);
//!         if ui.button("Reset") { volume = 0.5; }
//!     })
//! }
//! ```
//!
//! [`App`] adds the window size and a setup step that runs once before the
//! first frame (fonts, theme):
//!
//! ```no_run
//! use vangui::style::presets::ThemeId;
//!
//! vangui::App::new("Inspector")
//!     .size(640, 480)
//!     .setup(|ui| ui.load_theme(ThemeId::Light))
//!     .run(|ui| {
//!         ui.text("Hello");
//!         if ui.button("Quit") { ui.close_app(); }
//!     })?;
//! # Ok::<(), String>(())
//! ```
//!
//! On Windows the window is a Win32 window drawn with Direct3D 11; nothing
//! needs to be installed. On macOS and Linux it is a GLFW window drawn with
//! OpenGL 3, using the GLFW 3.3+ library of the system (`brew install glfw`,
//! `apt install libglfw3`). Android and iOS start applications through their
//! own entry points; there the backends are used directly (see the Android
//! example).
//!
//! The closure draws into a window that fills the application window, like
//! the body of a page; `ui.window(...)` opens floating windows on top of it.
//! While nothing changes on screen the loop sleeps until the next input, so an
//! idle application uses no processor time ([`App::continuous`] redraws every
//! frame instead, for games). The application ends when its window is closed
//! or the UI calls `close_app()`. A program that keeps its own loop (a game,
//! an engine, a tool inside another window) uses the backends directly.
//! Rust addition: the C++ library has no runner.

use vangui::core::style_types::StyleVar;
use vangui::{Color, Cond, Context, Vec2, WindowFlags};

/// Opens a window titled `title` and calls `ui` once a frame until the window
/// closes (or `ui` calls [`Context::close_app`]). See [`App`] for the window
/// size and setup.
pub fn run(title: &str, ui: impl FnMut(&mut Context)) -> Result<(), String> { App::new(title).run(ui) }

/// The setup step of an [`App`].
type Setup<'a> = Box<dyn FnOnce(&mut Context) + 'a>;

/// An application window and its frame loop: [`run`] with a size or a setup step.
pub struct App<'a> {
    title: String,
    size: (u32, u32),
    continuous: bool,
    setup: Option<Setup<'a>>,
}

impl<'a> App<'a> {
    /// A 1280 x 800 window.
    pub fn new(title: &str) -> App<'a> { App { title: title.to_owned(), size: (1280, 800), continuous: false, setup: None } }
    /// The size of the window's drawing area, in pixels at 100% scale.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.size = (width.max(1), height.max(1));
        self
    }
    /// Runs once on the new context before the first frame: add fonts (the
    /// atlas is built after this), pick a theme, load settings.
    pub fn setup(mut self, f: impl FnOnce(&mut Context) + 'a) -> Self {
        self.setup = Some(Box::new(f));
        self
    }
    /// Redraws every frame instead of sleeping while nothing changes (games,
    /// live views). Default false.
    pub fn continuous(mut self, on: bool) -> Self {
        self.continuous = on;
        self
    }
    /// Opens the window and runs the frame loop until the application ends.
    /// Err when the window or the renderer cannot be created; the message
    /// says which part and why.
    pub fn run(self, mut ui: impl FnMut(&mut Context)) -> Result<(), String> {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            return Err("vangui::run: Android and iOS applications start from the platform's entry point; \
                        use the platform and renderer backends directly"
                .into());
        }
        if cfg!(windows) {
            win32_dx11::run(self, &mut ui, None)
        } else {
            glfw_opengl3::run(self, &mut ui, None)
        }
    }
}

/// Frame-loop limits for the backends' own tests (the public API ends a loop
/// with `close_app()`).
type FrameLimit = Option<u64>;

/// A context with the application's setup and a built font atlas.
fn new_context(setup: Option<Setup<'_>>) -> Result<Context, String> {
    let mut ctx = Context::new();
    if let Some(setup) = setup {
        setup(&mut ctx);
    }
    if !ctx.font_atlas().is_built() {
        ctx.font_atlas_mut().build().map_err(|e| format!("vangui::run: font atlas: {e}"))?;
    }
    Ok(ctx)
}

/// One frame of UI: the closure inside the window that fills the display.
fn draw(ctx: &mut Context, ui: &mut dyn FnMut(&mut Context)) {
    let size = ctx.display_size();
    ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
    ctx.set_next_window_size(size);
    ctx.push_style_var(StyleVar::WindowRounding, 0.0);
    ctx.push_style_var(StyleVar::WindowBorderSize, 0.0);
    let flags = WindowFlags::NO_TITLE_BAR
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_COLLAPSE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
        | WindowFlags::NO_DOCKING;
    ctx.begin_with("##vangui_app", None, flags);
    ctx.pop_style_var_with(2);
    ui(ctx);
    ctx.end();
}

/// Idle sleeping: after input a few frames run back to back so the UI settles
/// (a window that appears sizes itself on its second frame); then the loop
/// sleeps until input or the next animation step.
struct Pacing {
    continuous: bool,
    frames: u64,
    settle: u32,
}

impl Pacing {
    fn new(continuous: bool) -> Pacing { Pacing { continuous, frames: 0, settle: 3 } }
    /// Seconds to sleep before the next frame (0: draw now).
    fn idle_timeout(&mut self, ctx: &mut Context) -> f32 {
        if self.continuous || self.settle > 0 {
            self.settle = self.settle.saturating_sub(1);
            return 0.0;
        }
        let redraw = ctx.enhance_wants_redraw();
        ctx.anim().idle_wait_timeout(redraw)
    }
    fn after_frame(&mut self, had_events: bool) {
        self.frames += 1;
        if had_events {
            self.settle = 2;
        }
    }
    fn done(&self, limit: FrameLimit, ctx: &Context) -> bool { ctx.close_requested() || limit.is_some_and(|m| self.frames >= m) }
}

/// The colour behind the UI where nothing covers it (the dark theme's).
const CLEAR: Color = Color::rgb(20, 20, 26);

fn clear_f32() -> [f32; 4] { [CLEAR.r() as f32 / 255.0, CLEAR.g() as f32 / 255.0, CLEAR.b() as f32 / 255.0, 1.0] }

#[cfg(windows)]
mod win32_dx11 {
    use super::{clear_f32, draw, new_context, App, FrameLimit, Pacing};
    use crate::backends::dx11::RendererDx11;
    use crate::backends::win32::PlatformWin32;
    use vangui::platform::{Platform, Renderer};
    use vangui::{Context, EventType};

    pub(super) fn run(app: App<'_>, ui: &mut dyn FnMut(&mut Context), limit: FrameLimit) -> Result<(), String> {
        let mut platform = PlatformWin32::new();
        platform.title = app.title.clone();
        platform.initial_width = app.size.0.min(i32::MAX as u32) as i32;
        platform.initial_height = app.size.1.min(i32::MAX as u32) as i32;
        if !platform.init() {
            return Err("vangui::run: could not create the Win32 window".into());
        }
        let mut renderer = RendererDx11::new();
        renderer.set_hwnd(platform.hwnd());
        let [r, g, b, a] = clear_f32();
        renderer.set_clear_color(r, g, b, a);
        if !renderer.init() {
            platform.shutdown();
            return Err("vangui::run: Direct3D 11 could not be initialised".into());
        }
        let mut ctx = match new_context(app.setup) {
            Ok(ctx) => ctx,
            Err(e) => {
                renderer.shutdown();
                platform.shutdown();
                return Err(e);
            }
        };
        let font = {
            let atlas = ctx.font_atlas();
            renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
        };
        ctx.font_atlas_mut().set_tex_id(font);

        let mut pacing = Pacing::new(app.continuous);
        while !platform.should_close() && !pacing.done(limit, &ctx) {
            if pacing.idle_timeout(&mut ctx) > 0.0 {
                let redraw = ctx.enhance_wants_redraw();
                ctx.anim().wait_for_events(redraw);
            }
            platform.new_frame();
            renderer.new_frame();
            let events = platform.poll_events().to_vec();
            for ev in &events {
                if ev.kind == EventType::WindowResize {
                    renderer.handle_resize(ev.delta.x as u32, ev.delta.y as u32);
                }
            }
            platform.sync_context(&mut ctx);
            ctx.set_display_size(platform.display_size());
            ctx.set_framebuffer_scale(platform.framebuffer_scale());
            ctx.feed_events(&events);
            ctx.new_frame();
            draw(&mut ctx, ui);
            ctx.render();
            renderer.render_draw_data(&ctx.draw_data());
            platform.set_cursor(ctx.mouse_cursor());
            pacing.after_frame(!events.is_empty());
        }
        renderer.destroy_texture(font);
        drop(ctx);
        renderer.shutdown();
        platform.shutdown();
        Ok(())
    }
}

#[cfg(not(windows))]
mod win32_dx11 {
    use super::{App, FrameLimit};
    use vangui::Context;

    pub(super) fn run(_app: App<'_>, _ui: &mut dyn FnMut(&mut Context), _limit: FrameLimit) -> Result<(), String> {
        Err("vangui::run: the Win32 + Direct3D 11 backend exists on Windows only".into())
    }
}

mod glfw_opengl3 {
    use core::ffi::c_int;
    use std::ffi::CString;

    use super::{clear_f32, draw, new_context, App, FrameLimit, Pacing};
    use crate::backends::glfw::PlatformGlfw;
    use crate::backends::opengl3::loader::GL_COLOR_BUFFER_BIT;
    use crate::backends::opengl3::RendererOpenGl3;
    use crate::backends::sys::glfw::*;
    use vangui::platform::{Platform, Renderer};
    use vangui::Context;

    pub(super) fn run(app: App<'_>, ui: &mut dyn FnMut(&mut Context), limit: FrameLimit) -> Result<(), String> {
        let Some(glfw) = Glfw::open() else {
            return Err("vangui::run: the GLFW 3.3+ library was not found (glfw3.dll, libglfw.3.dylib or libglfw.so.3)".into());
        };
        let api = &glfw.api;
        let title = CString::new(app.title.replace('\0', " ")).unwrap_or_default();
        // SAFETY: GLFW calls on the thread that initialised it; the window is
        // destroyed and GLFW terminated before this function returns.
        let window = unsafe {
            if (api.glfwInit)() == 0 {
                return Err("vangui::run: glfwInit failed".into());
            }
            (api.glfwDefaultWindowHints)();
            (api.glfwWindowHint)(GLFW_CONTEXT_VERSION_MAJOR, 3);
            (api.glfwWindowHint)(GLFW_CONTEXT_VERSION_MINOR, 3);
            (api.glfwWindowHint)(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
            (api.glfwWindowHint)(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE); // required on macOS, harmless elsewhere
            let w = app.size.0.min(c_int::MAX as u32) as c_int;
            let h = app.size.1.min(c_int::MAX as u32) as c_int;
            let window = (api.glfwCreateWindow)(w, h, title.as_ptr(), core::ptr::null_mut(), core::ptr::null_mut());
            if window.is_null() {
                (api.glfwTerminate)();
                return Err("vangui::run: could not create an OpenGL 3.3 window with GLFW".into());
            }
            (api.glfwMakeContextCurrent)(window);
            (api.glfwSwapInterval)(1);
            window
        };
        let close = |glfw: &Glfw| {
            // SAFETY: the window created above, on GLFW's thread.
            unsafe {
                (glfw.api.glfwDestroyWindow)(window);
                (glfw.api.glfwTerminate)();
            }
        };

        let mut platform = PlatformGlfw::new(glfw.clone());
        platform.window = window;
        if !platform.init() {
            close(&glfw);
            return Err("vangui::run: the GLFW platform backend could not start".into());
        }
        let mut renderer = RendererOpenGl3::new();
        let g = glfw.clone();
        renderer.get_proc_address = Some(Box::new(move |name| g.get_proc_address(name)));
        let gl = match (renderer.init(), renderer.functions()) {
            (true, Some(f)) => f.gl,
            _ => {
                platform.shutdown();
                close(&glfw);
                return Err("vangui::run: OpenGL 3.3 could not be initialised".into());
            }
        };
        let mut ctx = match new_context(app.setup) {
            Ok(ctx) => ctx,
            Err(e) => {
                renderer.shutdown();
                platform.shutdown();
                close(&glfw);
                return Err(e);
            }
        };
        let font = {
            let atlas = ctx.font_atlas();
            renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
        };
        ctx.font_atlas_mut().set_tex_id(font);

        let [r, g, b, a] = clear_f32();
        let mut pacing = Pacing::new(app.continuous);
        while !platform.should_close() && !pacing.done(limit, &ctx) {
            let wait = pacing.idle_timeout(&mut ctx);
            if wait > 0.0 {
                // SAFETY: GLFW's thread; the events land in the backend's queue.
                unsafe { (api.glfwWaitEventsTimeout)(f64::from(wait)) };
            }
            platform.new_frame();
            let events = platform.poll_events().to_vec();
            platform.sync_context(&mut ctx);
            ctx.set_display_size(platform.display_size());
            ctx.set_framebuffer_scale(platform.framebuffer_scale());
            ctx.feed_events(&events);
            ctx.new_frame();
            draw(&mut ctx, ui);
            ctx.render();
            let (mut fb_w, mut fb_h) = (0, 0);
            // SAFETY: the current context's default framebuffer.
            unsafe {
                (api.glfwGetFramebufferSize)(window, &mut fb_w, &mut fb_h);
                (gl.glViewport)(0, 0, fb_w, fb_h);
                (gl.glClearColor)(r, g, b, a);
                (gl.glClear)(GL_COLOR_BUFFER_BIT);
            }
            renderer.new_frame();
            renderer.render_draw_data(&ctx.draw_data());
            // SAFETY: the window created above.
            unsafe { (api.glfwSwapBuffers)(window) };
            platform.set_cursor(ctx.mouse_cursor());
            pacing.after_frame(!events.is_empty());
        }
        renderer.destroy_texture(font);
        drop(ctx);
        renderer.shutdown();
        platform.shutdown();
        close(&glfw);
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn widgets(ui: &mut Context, frames: &Cell<u32>, volume: &mut f32) {
        frames.set(frames.get() + 1);
        ui.text(format!("frame {}", frames.get()));
        ui.slider("Volume", volume, 0.0, 1.0);
        if ui.button("Reset") {
            *volume = 0.5;
        }
        ui.window("Floating", |ui| ui.text("on top"));
    }

    /// The Win32 + Direct3D 11 loop: it runs, and close_app() ends it after
    /// the frame that asked.
    #[test]
    fn win32_dx11_runs_and_closes() {
        let frames = Cell::new(0u32);
        let mut volume = 0.25f32;
        let setup_ran = Cell::new(false);
        let result = App::new("vangui::run test").size(320, 240).continuous(true).setup(|_| setup_ran.set(true)).run(|ui| {
            widgets(ui, &frames, &mut volume);
            if frames.get() == 5 {
                ui.close_app();
            }
        });
        assert_eq!(result, Ok(()));
        assert!(setup_ran.get());
        assert_eq!(frames.get(), 5);
    }

    /// The GLFW + OpenGL 3 loop (the macOS / Linux default) on this machine,
    /// with the GLFW library the runtime tests use; skipped without it.
    #[test]
    fn glfw_opengl3_runs() {
        #[link(name = "kernel32", kind = "raw-dylib")]
        extern "system" {
            fn SetDllDirectoryW(path: *const u16) -> i32;
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/bin");
        let Ok(dir) = dir.canonicalize() else {
            println!("SKIP: no third_party/bin");
            return;
        };
        if !dir.join("glfw3.dll").exists() {
            println!("SKIP: no third_party/bin/glfw3.dll");
            return;
        }
        // Glfw::open() looks for glfw3.dll on the DLL search path.
        let w = crate::backends::sys::wide(&dir.to_string_lossy());
        // SAFETY: a NUL-terminated UTF-16 path.
        assert!(unsafe { SetDllDirectoryW(w.as_ptr()) } != 0);
        let frames = Cell::new(0u32);
        let mut volume = 0.25f32;
        let result = glfw_opengl3::run(App::new("vangui::run GLFW test").size(320, 240), &mut |ui: &mut Context| widgets(ui, &frames, &mut volume), Some(6));
        assert_eq!(result, Ok(()));
        assert_eq!(frames.get(), 6);
    }
}
