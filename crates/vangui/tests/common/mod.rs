//! Shared by the runtime tests.
//!
//! * A GL context current on the calling thread, made without a windowing
//!   library (the OpenGL renderer tests): WGL on a hidden window on Windows
//!   (`GlContext::new(Some((3, 3)))` asks for a 3.3 core profile through
//!   WGL_ARB_create_context, as the C++ tests' EGL context; `None` the driver's
//!   default compatibility context), a surfaceless EGL context on Linux (Mesa
//!   llvmpipe works headless), as `tests/test_opengl3_egl.vg` /
//!   `test_opengl2_egl.vg` create it. Elsewhere the tests are skipped.
//! * The scene, software reference and comparison of
//!   `tests/test_backends_runtime.vg` (the SDL / GLFW / GLUT / Allegro tests),
//!   and [`use_third_party_dlls`], which puts `third_party/bin` (the libraries
//!   those backends load at run time; see third_party/README.md) on the DLL
//!   search path.

#![allow(dead_code)]

use std::ffi::c_void;

use vangui::platform::Platform;
use vangui::{Color, Cond, Context, Event, TextureId, Vec2};
use vangui::backends::MAX_PENDING_EVENTS;
use vangui::software::SoftwareRenderer;

/// Adds `third_party/bin` to the DLL search path (Windows), so the backends
/// find SDL / GLFW / freeglut / Allegro / wgpu-native there; elsewhere the
/// system's libraries are used. True when the folder exists.
pub fn use_third_party_dlls() -> bool {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("third_party").join("bin");
    let Ok(dir) = dir.canonicalize() else { return false };
    #[cfg(windows)]
    {
        #[link(name = "kernel32", kind = "raw-dylib")]
        extern "system" {
            fn SetDllDirectoryW(path: *const u16) -> i32;
        }
        // `canonicalize` gives a \\?\ path, which SetDllDirectoryW accepts.
        let w = vangui::backends::sys::wide(&dir.to_string_lossy());
        // SAFETY: a NUL-terminated UTF-16 path.
        unsafe { SetDllDirectoryW(w.as_ptr()) != 0 }
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        true
    }
}

// ---------------------------------------------------------------------------
// tests/test_backends_runtime.vg: scene, reference, comparison
// ---------------------------------------------------------------------------

pub const W: u32 = 400;
pub const H: u32 = 320;

/// The C++ test's globals (`g_clicks`, `g_typed`, the scene's `static bool flag`).
pub struct BackendScene {
    pub clicks: i32,
    pub typed: String,
    pub flag: bool,
}

impl Default for BackendScene {
    fn default() -> Self { BackendScene { clicks: 0, typed: String::new(), flag: true } }
}

pub fn build_backend_scene(ctx: &mut Context, s: &mut BackendScene) {
    ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
    ctx.set_next_window_size(Vec2::new(300.0, 260.0));
    if ctx.begin("Backend runtime") {
        ctx.text("Backend vs software");
        let _ = ctx.checkbox("Checkbox", &mut s.flag);
        let mut v = 0.25f32;
        let _ = ctx.slider_float("Slider", &mut v, 0.0, 1.0);
        if ctx.button_with("Click me", Vec2::new(120.0, 28.0)) {
            s.clicks += 1;
        }
        ctx.progress_bar(0.6);
        let _ = ctx.input_text("Name", &mut s.typed);
        for i in 0..8 {
            ctx.text(format!("Line {i} of clipped content"));
        }
    }
    ctx.end();
    ctx.foreground_draw_list().add_rect_filled(Vec2::new(300.0, 280.0), Vec2::new(390.0, 310.0), Color::rgba(200, 60, 60, 255));
}

/// The software renderer's picture of the same frame (`Reference`).
pub struct BackendReference {
    pub sw: SoftwareRenderer,
    pub sw_atlas: TextureId,
}

impl BackendReference {
    pub fn new(ctx: &mut Context) -> BackendReference {
        let mut sw = SoftwareRenderer::new();
        let _ = sw.init();
        sw.resize(W, H);
        sw.set_clear_color(Color::rgba(20, 22, 28, 255));
        sw.upload_font_atlas(ctx.font_atlas_mut());
        let sw_atlas = ctx.font_atlas().tex_id();
        BackendReference { sw, sw_atlas }
    }

    /// Renders the scene with the software renderer; top-down RGBA.
    pub fn render(&mut self, ctx: &mut Context, s: &mut BackendScene) -> Vec<u8> {
        ctx.font_atlas_mut().set_tex_id(self.sw_atlas);
        ctx.new_frame();
        build_backend_scene(ctx, s);
        ctx.render();
        self.sw.new_frame();
        self.sw.render_draw_data(&ctx.draw_data());
        self.sw.pixels().to_vec()
    }
}

/// Share of pixels within 24 levels per channel: `reference` top-down RGBA,
/// `pixels` RGBA (bottom-up with `flip`, as OpenGL reads), both W x H.
pub fn compare_backend(reference: &[u8], pixels: &[u8], flip: bool) -> f64 {
    let (w, h) = (W as usize, H as usize);
    let (mut close, mut total) = (0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let a = (y * w + x) * 4;
            let b = ((if flip { h - 1 - y } else { y }) * w + x) * 4;
            let worst = (0..3).map(|c| (reference[a + c] as i32 - pixels[b + c] as i32).abs()).max().unwrap_or(0);
            if worst <= 24 {
                close += 1;
            }
            total += 1;
        }
    }
    close as f64 / total as f64
}

/// Finds the "Click me" button: the window is at (20,20) and the button is
/// the 4th row; probes down the left column until a press / release pair
/// raises the click count (`click_button_through`). `pump(x, y, down, up)`
/// runs one frame with that mouse input and returns the click count after
/// it (the count before a probe is the one after its first, move-only frame);
/// returns the point that clicked.
pub fn click_button_through(mut pump: impl FnMut(f32, f32, bool, bool) -> i32) -> Option<Vec2> {
    let mut y = 60.0f32;
    while y < 200.0 {
        let before = pump(60.0, y, false, false);
        pump(60.0, y, true, false);
        pump(60.0, y, false, true);
        if pump(60.0, y, false, false) > before {
            return Some(Vec2::new(60.0, y));
        }
        y += 6.0;
    }
    None
}

/// Fix over C++ (lost input), checked the same way for each platform backend.
/// `deliver(platform, x, y)` hands the platform a mouse move to (x, y) the way
/// an application does between frames (its own event loop, a forwarded window
/// message, or a callback the windowing library runs). A move delivered before
/// `new_frame()` (the documented C++ order, which lost it) must come out of the
/// next `poll_events()` exactly once and not again; and an application that
/// never polls keeps at most [`MAX_PENDING_EVENTS`] waiting, the oldest, in
/// order. Returns the failed checks.
pub fn check_pending_input<P: Platform>(platform: &mut P, mut deliver: impl FnMut(&mut P, f32, f32)) -> Vec<String> {
    let mut failures = Vec::new();
    let moves_to = |p: &mut P, x: f32, y: f32| p.poll_events().iter().filter(|e| **e == Event::make_mouse_move(x, y)).count();
    let _ = platform.poll_events(); // start from an empty queue
    deliver(platform, 123.0, 45.0);
    platform.new_frame();
    let n = moves_to(platform, 123.0, 45.0);
    if n != 1 {
        failures.push(format!("a move delivered before new_frame() came out of poll_events() {n} time(s), want 1"));
    }
    let n = moves_to(platform, 123.0, 45.0);
    if n != 0 {
        failures.push(format!("the next poll_events() handed the move over again ({n} time(s))"));
    }

    // Distinct positions, so the kept events can be told apart.
    let at = |i: usize| ((i % 256) as f32, 7.0 + (i / 256) as f32);
    for i in 0..MAX_PENDING_EVENTS + 100 {
        let (x, y) = at(i);
        deliver(platform, x, y);
    }
    platform.new_frame();
    let ev = platform.poll_events();
    if ev.len() != MAX_PENDING_EVENTS {
        failures.push(format!("{} events waited for poll_events(), want the cap {MAX_PENDING_EVENTS}", ev.len()));
    }
    let in_order = ev.iter().enumerate().all(|(i, e)| {
        let (x, y) = at(i);
        *e == Event::make_mouse_move(x, y)
    });
    if !in_order {
        failures.push("the events kept under the cap are not the oldest moves in order".to_string());
    }
    let dropped: Vec<Event> = (MAX_PENDING_EVENTS..MAX_PENDING_EVENTS + 100).map(|i| {
        let (x, y) = at(i);
        Event::make_mouse_move(x, y)
    }).collect();
    if platform.poll_events().iter().any(|e| dropped.contains(e)) {
        failures.push("moves dropped by the cap came out of a later poll_events()".to_string());
    }
    let failures: Vec<String> = failures.into_iter().map(|m| format!("FAIL pending input: {m}")).collect();
    for m in &failures {
        println!("{m}");
    }
    failures
}

/// `GL_*` values the tests use beyond the renderers' own lists.
pub const GL_RENDERBUFFER: u32 = 0x8D41;
pub const GL_FRAMEBUFFER: u32 = 0x8D40;
pub const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
pub const GL_RGBA8: u32 = 0x8058;
pub const GL_RGBA: u32 = 0x1908;
pub const GL_UNSIGNED_BYTE: u32 = 0x1401;
pub const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
pub const GL_PACK_ALIGNMENT: u32 = 0x0D05;
pub const GL_VERSION: u32 = 0x1F02;

/// The GL entry points the tests call themselves (render target, readback).
pub struct TestGl {
    pub gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
    pub bind_framebuffer: unsafe extern "system" fn(u32, u32),
    pub gen_renderbuffers: unsafe extern "system" fn(i32, *mut u32),
    pub bind_renderbuffer: unsafe extern "system" fn(u32, u32),
    pub renderbuffer_storage: unsafe extern "system" fn(u32, u32, i32, i32),
    pub framebuffer_renderbuffer: unsafe extern "system" fn(u32, u32, u32, u32),
    pub check_framebuffer_status: unsafe extern "system" fn(u32) -> u32,
    pub clear: unsafe extern "system" fn(u32),
    pub clear_color: unsafe extern "system" fn(f32, f32, f32, f32),
    pub read_pixels: unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut c_void),
    pub get_integerv: unsafe extern "system" fn(u32, *mut i32),
    pub get_error: unsafe extern "system" fn() -> u32,
    pub pixel_storei: unsafe extern "system" fn(u32, i32),
    pub viewport: unsafe extern "system" fn(i32, i32, i32, i32),
    pub get_string: unsafe extern "system" fn(u32) -> *const u8,
}

impl TestGl {
    /// None when any is missing ("framebuffer objects unavailable").
    pub fn load() -> Option<TestGl> {
        fn get<F: Copy>(name: &str) -> Option<F> {
            let p = GlContext::get_proc(name);
            // SAFETY: F is the fn-pointer type of the named GL entry point.
            if p.is_null() { None } else { Some(unsafe { std::mem::transmute_copy::<*const c_void, F>(&p) }) }
        }
        Some(TestGl {
            gen_framebuffers: get("glGenFramebuffers")?,
            bind_framebuffer: get("glBindFramebuffer")?,
            gen_renderbuffers: get("glGenRenderbuffers")?,
            bind_renderbuffer: get("glBindRenderbuffer")?,
            renderbuffer_storage: get("glRenderbufferStorage")?,
            framebuffer_renderbuffer: get("glFramebufferRenderbuffer")?,
            check_framebuffer_status: get("glCheckFramebufferStatus")?,
            clear: get("glClear")?,
            clear_color: get("glClearColor")?,
            read_pixels: get("glReadPixels")?,
            get_integerv: get("glGetIntegerv")?,
            get_error: get("glGetError")?,
            pixel_storei: get("glPixelStorei")?,
            viewport: get("glViewport")?,
            get_string: get("glGetString")?,
        })
    }

    /// An RGBA8 framebuffer object of w x h, bound; None when incomplete.
    pub fn make_target(&self, w: i32, h: i32) -> Option<u32> {
        let (mut fbo, mut rbo) = (0u32, 0u32);
        // SAFETY: GL calls on the current context with out pointers to locals.
        unsafe {
            (self.gen_framebuffers)(1, &mut fbo);
            (self.bind_framebuffer)(GL_FRAMEBUFFER, fbo);
            (self.gen_renderbuffers)(1, &mut rbo);
            (self.bind_renderbuffer)(GL_RENDERBUFFER, rbo);
            (self.renderbuffer_storage)(GL_RENDERBUFFER, GL_RGBA8, w, h);
            (self.framebuffer_renderbuffer)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, rbo);
            ((self.check_framebuffer_status)(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE).then_some(fbo)
        }
    }

    /// The bound framebuffer's w x h RGBA pixels, bottom-up (GL order).
    pub fn read(&self, w: i32, h: i32) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        // SAFETY: the buffer holds w * h tightly packed RGBA pixels.
        unsafe {
            (self.pixel_storei)(GL_PACK_ALIGNMENT, 1);
            (self.read_pixels)(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, px.as_mut_ptr() as *mut c_void);
        }
        px
    }

    pub fn version(&self) -> String {
        // SAFETY: glGetString returns a static NUL-terminated string (or null).
        unsafe {
            let p = (self.get_string)(GL_VERSION);
            if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p as *const std::ffi::c_char).to_string_lossy().into_owned() }
        }
    }
}

#[cfg(windows)]
pub use wgl::GlContext;
#[cfg(target_os = "linux")]
pub use egl::GlContext;

#[cfg(windows)]
mod wgl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};

    use vangui::backends::sys::wide;
    use vangui::backends::sys::win32::*;

    const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
    const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
    const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
    const WGL_CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x1;

    /// A WGL context on a hidden window, current on this thread until dropped.
    pub struct GlContext {
        hwnd: HWND,
        dc: HDC,
        rc: HGLRC,
    }

    impl GlContext {
        pub fn new(core: Option<(i32, i32)>) -> Result<GlContext, String> {
            let class = wide("vangui_gl_test");
            // SAFETY (block): plain Win32 / WGL calls; every handle made is released on the error paths or in Drop.
            unsafe {
                let inst = GetModuleHandleW(null());
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: CS_OWNDC,
                    lpfnWndProc: Some(DefWindowProcW),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: inst,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null(),
                    lpszClassName: class.as_ptr(),
                    hIconSm: null_mut(),
                };
                RegisterClassExW(&wc); // fails harmlessly when a previous test registered it
                let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 64, 64, null_mut(), null_mut(), inst, null_mut());
                if hwnd.is_null() {
                    return Err("no window station (CreateWindowExW failed)".into());
                }
                let mut ctx = GlContext { hwnd, dc: GetDC(hwnd), rc: null_mut() };
                let pfd = PIXELFORMATDESCRIPTOR {
                    nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                    nVersion: 1,
                    dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                    iPixelType: PFD_TYPE_RGBA,
                    cColorBits: 32,
                    cAlphaBits: 8,
                    iLayerType: PFD_MAIN_PLANE,
                    ..Default::default()
                };
                let format = ChoosePixelFormat(ctx.dc, &pfd);
                if format == 0 || SetPixelFormat(ctx.dc, format, &pfd) == 0 {
                    return Err("no OpenGL pixel format".into());
                }
                ctx.rc = wglCreateContext(ctx.dc);
                if ctx.rc.is_null() || wglMakeCurrent(ctx.dc, ctx.rc) == 0 {
                    return Err("wglCreateContext failed".into());
                }
                if let Some((major, minor)) = core {
                    let p = wglGetProcAddress(c"wglCreateContextAttribsARB".as_ptr());
                    if p.is_null() {
                        return Err("no WGL_ARB_create_context (OpenGL 1.1 driver)".into());
                    }
                    let create: unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC = std::mem::transmute(p);
                    let attribs = [WGL_CONTEXT_MAJOR_VERSION_ARB, major, WGL_CONTEXT_MINOR_VERSION_ARB, minor, WGL_CONTEXT_PROFILE_MASK_ARB,
                                   WGL_CONTEXT_CORE_PROFILE_BIT_ARB, 0];
                    let core_rc = create(ctx.dc, null_mut(), attribs.as_ptr());
                    wglMakeCurrent(null_mut(), null_mut());
                    wglDeleteContext(ctx.rc);
                    ctx.rc = core_rc;
                    if core_rc.is_null() || wglMakeCurrent(ctx.dc, core_rc) == 0 {
                        return Err(format!("no OpenGL {major}.{minor} core context"));
                    }
                }
                Ok(ctx)
            }
        }

        /// The entry point of the current context (wglGetProcAddress, then opengl32.dll).
        pub fn get_proc(name: &str) -> *const c_void { vangui::backends::opengl2::win32_get_proc_address(name) }
    }

    impl Drop for GlContext {
        fn drop(&mut self) {
            // SAFETY: our own handles.
            unsafe {
                wglMakeCurrent(null_mut(), null_mut());
                if !self.rc.is_null() {
                    wglDeleteContext(self.rc);
                }
                ReleaseDC(self.hwnd, self.dc);
                DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod egl {
    use std::ffi::{c_char, c_void, CString};
    use std::sync::OnceLock;

    use vangui::backends::sys::Library;

    type GetProc = unsafe extern "C" fn(*const c_char) -> *mut c_void;

    static EGL: OnceLock<Option<(Library, Option<GetProc>)>> = OnceLock::new();

    fn egl() -> Option<&'static (Library, Option<GetProc>)> {
        EGL.get_or_init(|| {
            let lib = Library::open("libEGL.so.1")?;
            // SAFETY: eglGetProcAddress has this signature.
            let get = unsafe { lib.get::<GetProc>("eglGetProcAddress") };
            Some((lib, get))
        })
        .as_ref()
    }

    /// A surfaceless EGL context (`create_gl_context` of the C++ tests).
    pub struct GlContext;

    impl GlContext {
        /// `core`: Some((3, 3)) a core profile of that version, None OpenGL 2.1 compatibility.
        pub fn new(core: Option<(i32, i32)>) -> Result<GlContext, String> {
            let (lib, _) = egl().ok_or("no libEGL.so.1")?;
            type GetPlatformDisplay = unsafe extern "C" fn(u32, *mut c_void, *const isize) -> *mut c_void;
            type Initialize = unsafe extern "C" fn(*mut c_void, *mut i32, *mut i32) -> u32;
            type BindApi = unsafe extern "C" fn(u32) -> u32;
            type CreateContext = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const i32) -> *mut c_void;
            type MakeCurrent = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
            let p = Self::get_proc("eglGetPlatformDisplay");
            // SAFETY: each symbol has the EGL signature named by its type.
            unsafe {
                let (Some(initialize), Some(bind_api), Some(create_context), Some(make_current)) = (
                    lib.get::<Initialize>("eglInitialize"),
                    lib.get::<BindApi>("eglBindAPI"),
                    lib.get::<CreateContext>("eglCreateContext"),
                    lib.get::<MakeCurrent>("eglMakeCurrent"),
                ) else {
                    return Err("EGL entry points missing".into());
                };
                if p.is_null() {
                    return Err("no eglGetPlatformDisplay".into());
                }
                let get_platform_display: GetPlatformDisplay = std::mem::transmute(p);
                const PLATFORM_SURFACELESS_MESA: u32 = 0x31DD;
                let display = get_platform_display(PLATFORM_SURFACELESS_MESA, std::ptr::null_mut(), std::ptr::null());
                let (mut major, mut minor) = (0, 0);
                if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
                    return Err("eglInitialize failed".into());
                }
                if bind_api(0x30A2) == 0 {
                    return Err("eglBindAPI(EGL_OPENGL_API) failed".into()); // EGL_OPENGL_API
                }
                let attribs = match core {
                    Some((ma, mi)) => [0x3098, ma, 0x30FB, mi, 0x30FD, 1, 0x3038], // core profile
                    None => [0x3098, 2, 0x30FB, 1, 0x30FD, 2, 0x3038],           // 2.1 compatibility
                };
                let context = create_context(display, std::ptr::null_mut(), std::ptr::null_mut(), attribs.as_ptr());
                if context.is_null() || make_current(display, std::ptr::null_mut(), std::ptr::null_mut(), context) == 0 {
                    return Err("no EGL OpenGL context".into());
                }
            }
            Ok(GlContext)
        }

        /// eglGetProcAddress, then the library's exports.
        pub fn get_proc(name: &str) -> *const c_void {
            let Some((lib, get)) = egl() else { return std::ptr::null() };
            let Ok(c) = CString::new(name) else { return std::ptr::null() };
            // SAFETY: eglGetProcAddress takes a NUL-terminated name.
            let p = get.map_or(std::ptr::null_mut(), |g| unsafe { g(c.as_ptr()) });
            if p.is_null() { lib.symbol(name) as *const c_void } else { p as *const c_void }
        }
    }
}

/// No GL context on this OS: the tests skip.
#[cfg(not(any(windows, target_os = "linux")))]
pub struct GlContext;

#[cfg(not(any(windows, target_os = "linux")))]
impl GlContext {
    pub fn new(_core: Option<(i32, i32)>) -> Result<GlContext, String> { Err("no OpenGL context provider on this OS".into()) }
    pub fn get_proc(_name: &str) -> *const c_void { std::ptr::null() }
}

/// Share of pixels within 24 levels per channel: `reference` top-down RGBA,
/// `gl` bottom-up RGBA (both w x h); also the mean of the worst channel
/// difference per pixel.
pub fn compare_bottom_up(reference: &[u8], gl: &[u8], w: usize, h: usize) -> (f64, f64) {
    let (mut close, mut total, mut sum) = (0usize, 0usize, 0f64);
    for y in 0..h {
        for x in 0..w {
            let a = (y * w + x) * 4;
            let b = ((h - 1 - y) * w + x) * 4;
            let worst = (0..3).map(|c| (reference[a + c] as i32 - gl[b + c] as i32).abs()).max().unwrap_or(0);
            sum += worst as f64;
            if worst <= 24 {
                close += 1;
            }
            total += 1;
        }
    }
    (close as f64 / total as f64, sum / total as f64)
}
