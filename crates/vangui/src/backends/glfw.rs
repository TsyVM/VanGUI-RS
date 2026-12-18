//! GLFW platform backend (port of `backends/glfw/vg_platform_glfw.vg`).
//!
//! ```ignore
//! let glfw = Glfw::open().expect("GLFW 3.3+");      // the same library the app makes its window with
//! let mut platform = PlatformGlfw::new(glfw.clone());
//! platform.window = window;                          // you own the GLFWwindow
//! platform.init();
//! while !platform.should_close() {
//!     platform.new_frame();
//!     let events = platform.poll_events().to_vec();
//!     platform.sync_context(&mut ctx);
//!     ctx.set_display_size(platform.display_size());
//!     ctx.set_framebuffer_scale(platform.framebuffer_scale());
//!     ctx.feed_events(&events);
//!     ctx.new_frame();  /* ui */  ctx.render();
//!     platform.set_cursor(ctx.mouse_cursor());
//! }
//! ```
//!
//! Callbacks chain to any callbacks installed before `init()`, so VanGUI can
//! coexist with the application's own input handling. One `PlatformGlfw` per
//! GLFWwindow. Controllers: the first joystick with a gamepad mapping drives
//! VanGUI's controller (polled each frame with `glfwGetGamepadState`; GLFW has
//! no rumble).
//!
//! C++ → Rust: GLFW is loaded at run time ([`Glfw`]); the callbacks find the
//! backend through the window user pointer, which points at heap state shared
//! with the viewport callbacks, so the platform value may move. What the C++
//! backend read through the current context (backend flags,
//! `want_set_mouse_pos`, `NoMouseCursorChange`, the OS move / resize / close of
//! viewport windows) is applied by [`PlatformGlfw::sync_context`]; the
//! viewport half of the C++ `shutdown()` is [`PlatformGlfw::shutdown_viewports`].
//! The GLFW 3.4 features the C++ backend picks at compile time (cursor shapes,
//! mouse passthrough) are picked by the loaded library's version. `shutdown()`
//! before `init()` leaves the window's callbacks alone (the C++ one would
//! clear them).
//!
//! Fix over C++: input can arrive between two frames (callbacks run by an
//! application's own `glfwPollEvents` / `glfwWaitEvents`, or the `on_*` calls
//! of one that installs no callbacks), and the C++ `new_frame()` cleared the
//! queue, so everything gathered before it was lost. Here `new_frame()` keeps
//! the events and `poll_events()` hands over everything gathered since the
//! previous `poll_events()` (at most `MAX_PENDING_EVENTS` wait), so both call
//! orders work.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_int, c_void, CStr, CString};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, EventType, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton, MouseCursor, INVALID_POS};
use vangui::core::viewport::{PlatformMonitor, Viewport, ViewportFlags, MAIN_VIEWPORT_ID};
use vangui::platform::Platform;
use vangui::{Context, Vec2};

pub use crate::backends::sys::glfw::Glfw;
use crate::backends::sys::glfw::*;

const CURSOR_COUNT: usize = 12;
/// `MouseCursor` values in enum order (the cursor table's index).
const CURSORS: [MouseCursor; CURSOR_COUNT] = [
    MouseCursor::None,
    MouseCursor::Arrow,
    MouseCursor::TextInput,
    MouseCursor::ResizeNS,
    MouseCursor::ResizeEW,
    MouseCursor::ResizeNESW,
    MouseCursor::ResizeNWSE,
    MouseCursor::Move,
    MouseCursor::Hand,
    MouseCursor::NotAllowed,
    MouseCursor::Wait,
    MouseCursor::Progress,
];

/// `glfwGetWindowUserPointer`, for the C callbacks (one GLFW per process).
static GET_USER_POINTER: AtomicUsize = AtomicUsize::new(0);

/// The callbacks installed before `init()` (chained, and restored by `shutdown()`).
#[derive(Clone, Copy, Default)]
struct Prev {
    button: GLFWmousebuttonfun,
    pos: GLFWcursorposfun,
    scroll: GLFWscrollfun,
    key: GLFWkeyfun,
    chr: GLFWcharfun,
    focus: GLFWwindowfocusfun,
    size: GLFWwindowsizefun,
    enter: GLFWcursorenterfun,
}

/// OS requests of a viewport window, handed to the core by `sync_context()`.
#[derive(Clone, Copy, Default)]
struct VpRequests {
    moved: bool,
    resized: bool,
    close: bool,
}

/// State the GLFW callbacks and the viewport callbacks reach (heap, stable address).
struct Shared {
    glfw: Rc<Glfw>,
    window: Cell<GlfwWindow>,
    events: RefCell<Vec<Event>>,
    prev: Cell<Prev>,
    vp_requests: RefCell<HashMap<usize, VpRequests>>,
    may_change_cursor: Cell<bool>,
    log: RefCell<Vec<String>>,
}

impl Shared {
    fn push(&self, e: Event) {
        if let Ok(mut ev) = self.events.try_borrow_mut() {
            if ev.len() < crate::backends::MAX_PENDING_EVENTS {
                ev.push(e);
            }
        }
    }

    fn on_mouse_button(&self, button: c_int, action: c_int, mods: c_int) {
        if let Some(p) = self.prev.get().button {
            // SAFETY: the application's callback, with GLFW's own arguments.
            unsafe { p(self.window.get(), button, action, mods) };
        }
        if !(0..=4).contains(&button) || action == GLFW_REPEAT {
            return;
        }
        if let Some(b) = MouseButton::from_index(button as usize) {
            self.push(Event::make_mouse_button(b, action == GLFW_PRESS));
        }
    }

    fn on_cursor_pos(&self, x: f64, y: f64) {
        if let Some(p) = self.prev.get().pos {
            // SAFETY: as above.
            unsafe { p(self.window.get(), x, y) };
        }
        self.push(Event::make_mouse_move(x as f32, y as f32));
    }

    fn on_scroll(&self, x: f64, y: f64) {
        if let Some(p) = self.prev.get().scroll {
            // SAFETY: as above.
            unsafe { p(self.window.get(), x, y) };
        }
        // GLFW's +x already means "scroll left", VanGUI's convention.
        self.push(Event::make_mouse_wheel(x as f32, y as f32));
    }

    fn on_key(&self, key: c_int, scancode: c_int, action: c_int, mods: c_int) {
        if let Some(p) = self.prev.get().key {
            // SAFETY: as above.
            unsafe { p(self.window.get(), key, scancode, action, mods) };
        }
        if action == GLFW_REPEAT {
            return; // VanGUI generates its own repeat
        }
        let k = map_key(key);
        if k != Key::None {
            self.push(Event::make_key(k, action == GLFW_PRESS, map_mods(mods)));
        }
    }

    fn on_char(&self, codepoint: u32) {
        if let Some(p) = self.prev.get().chr {
            // SAFETY: as above.
            unsafe { p(self.window.get(), codepoint) };
        }
        self.push(Event::make_char(codepoint));
    }

    fn on_focus(&self, focused: c_int) {
        if let Some(p) = self.prev.get().focus {
            // SAFETY: as above.
            unsafe { p(self.window.get(), focused) };
        }
        self.push(Event::make_focus(focused != 0));
    }

    fn on_cursor_enter(&self, entered: c_int) {
        if let Some(p) = self.prev.get().enter {
            // SAFETY: as above.
            unsafe { p(self.window.get(), entered) };
        }
        if entered == 0 {
            self.push(Event::make_mouse_move(INVALID_POS, INVALID_POS));
        }
    }

    fn on_size(&self, w: c_int, h: c_int) {
        if let Some(p) = self.prev.get().size {
            // SAFETY: as above.
            unsafe { p(self.window.get(), w, h) };
        }
        self.push(Event::make_resize(w as f32, h as f32));
    }

    fn request(&self, window: GlfwWindow, f: impl FnOnce(&mut VpRequests)) {
        if let Ok(mut map) = self.vp_requests.try_borrow_mut() {
            f(map.entry(window as usize).or_default());
        }
    }

    fn window_pos(&self, w: GlfwWindow) -> (c_int, c_int) {
        let (mut x, mut y) = (0, 0);
        // SAFETY: a live window of this GLFW.
        unsafe { (self.glfw.api.glfwGetWindowPos)(w, &mut x, &mut y) };
        (x, y)
    }
}

/// The backend state behind a GLFW window's user pointer.
fn shared_of<'a>(w: GlfwWindow) -> Option<&'a Shared> {
    let f = GET_USER_POINTER.load(Ordering::Relaxed);
    if f == 0 || w.is_null() {
        return None;
    }
    // SAFETY: `f` is glfwGetWindowUserPointer of the loaded GLFW; the pointer is
    // a live `Shared` (set by init() / a viewport window, cleared by shutdown()).
    unsafe {
        let get: unsafe extern "C" fn(GlfwWindow) -> *mut c_void = core::mem::transmute(f);
        (get(w) as *const Shared).as_ref()
    }
}

unsafe extern "C" fn cb_mouse_button(w: GlfwWindow, b: c_int, a: c_int, m: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.on_mouse_button(b, a, m);
    }
}
unsafe extern "C" fn cb_cursor_pos(w: GlfwWindow, x: f64, y: f64) {
    if let Some(sh) = shared_of(w) {
        sh.on_cursor_pos(x, y);
    }
}
unsafe extern "C" fn cb_scroll(w: GlfwWindow, x: f64, y: f64) {
    if let Some(sh) = shared_of(w) {
        sh.on_scroll(x, y);
    }
}
unsafe extern "C" fn cb_key(w: GlfwWindow, k: c_int, s: c_int, a: c_int, m: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.on_key(k, s, a, m);
    }
}
unsafe extern "C" fn cb_char(w: GlfwWindow, c: u32) {
    if let Some(sh) = shared_of(w) {
        sh.on_char(c);
    }
}
unsafe extern "C" fn cb_focus(w: GlfwWindow, f: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.on_focus(f);
    }
}
unsafe extern "C" fn cb_size(w: GlfwWindow, x: c_int, y: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.on_size(x, y);
    }
}
unsafe extern "C" fn cb_enter(w: GlfwWindow, e: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.on_cursor_enter(e);
    }
}

// Callbacks of the backend's own viewport windows.

unsafe extern "C" fn vp_cb_mouse_button(w: GlfwWindow, b: c_int, a: c_int, _m: c_int) {
    let Some(sh) = shared_of(w) else { return };
    if !(0..=4).contains(&b) || a == GLFW_REPEAT {
        return;
    }
    if let Some(b) = MouseButton::from_index(b as usize) {
        sh.push(Event::make_mouse_button(b, a == GLFW_PRESS));
    }
}
unsafe extern "C" fn vp_cb_cursor_pos(w: GlfwWindow, x: f64, y: f64) {
    let Some(sh) = shared_of(w) else { return };
    let (ox, oy) = sh.window_pos(w);
    let (mx, my) = sh.window_pos(sh.window.get());
    sh.push(Event::make_mouse_move((x + f64::from(ox) - f64::from(mx)) as f32, (y + f64::from(oy) - f64::from(my)) as f32));
}
unsafe extern "C" fn vp_cb_scroll(w: GlfwWindow, x: f64, y: f64) {
    if let Some(sh) = shared_of(w) {
        sh.push(Event::make_mouse_wheel(x as f32, y as f32));
    }
}
unsafe extern "C" fn vp_cb_key(w: GlfwWindow, k: c_int, _s: c_int, a: c_int, m: c_int) {
    let Some(sh) = shared_of(w) else { return };
    if a == GLFW_REPEAT {
        return;
    }
    let key = map_key(k);
    if key != Key::None {
        sh.push(Event::make_key(key, a == GLFW_PRESS, map_mods(m)));
    }
}
unsafe extern "C" fn vp_cb_char(w: GlfwWindow, c: u32) {
    if let Some(sh) = shared_of(w) {
        sh.push(Event::make_char(c));
    }
}
unsafe extern "C" fn vp_cb_pos(w: GlfwWindow, _x: c_int, _y: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.request(w, |r| r.moved = true);
    }
}
unsafe extern "C" fn vp_cb_size(w: GlfwWindow, _x: c_int, _y: c_int) {
    if let Some(sh) = shared_of(w) {
        sh.request(w, |r| r.resized = true);
    }
}
unsafe extern "C" fn vp_cb_close(w: GlfwWindow) {
    let Some(sh) = shared_of(w) else { return };
    // SAFETY: our viewport window.
    unsafe { (sh.glfw.api.glfwSetWindowShouldClose)(w, GLFW_FALSE) };
    sh.request(w, |r| r.close = true);
}

/// Marker stored in `PlatformIO::platform_user_data` by
/// [`PlatformGlfw::install_viewport_callbacks`].
pub struct GlfwViewportMarker(pub usize);

/// The GLFW implementation of [`Platform`] (`VgPlatformGLFW`).
pub struct PlatformGlfw {
    /// The window to drive (`GLFWwindow*` of the same GLFW). Must be set before `init()`.
    pub window: GlfwWindow,
    /// false: VanGUI installs no callbacks; forward events yourself with the `on_*` methods.
    pub install_callbacks: bool,
    shared: Rc<Shared>,
    initialized: bool,
    prev_owner: *mut c_void,
    out_events: Vec<Event>,
    cursors: [GlfwCursor; CURSOR_COUNT],
    current_cursor: MouseCursor,
    time_base: f64,
    pad_jid: c_int,
    pad_probe_frames: u32,
    pad_buttons: [bool; 15],
    pad_axes: [f32; 6],
}

impl PlatformGlfw {
    pub fn new(glfw: Rc<Glfw>) -> PlatformGlfw {
        PlatformGlfw {
            window: core::ptr::null_mut(),
            install_callbacks: true,
            shared: Rc::new(Shared {
                glfw,
                window: Cell::new(core::ptr::null_mut()),
                events: RefCell::new(Vec::new()),
                prev: Cell::new(Prev::default()),
                vp_requests: RefCell::new(HashMap::new()),
                may_change_cursor: Cell::new(true),
                log: RefCell::new(Vec::new()),
            }),
            initialized: false,
            prev_owner: core::ptr::null_mut(),
            out_events: Vec::new(),
            cursors: [core::ptr::null_mut(); CURSOR_COUNT],
            current_cursor: MouseCursor::Arrow,
            time_base: 0.0,
            pad_jid: -1,
            pad_probe_frames: 0,
            pad_buttons: [false; 15],
            pad_axes: [0.0; 6],
        }
    }

    fn api(&self) -> &GlfwApi { &self.shared.glfw.api }

    /// The GLFW this backend was made with.
    pub fn glfw(&self) -> &Rc<Glfw> { &self.shared.glfw }

    /// `glfwWindowShouldClose` of the window.
    pub fn should_close(&self) -> bool {
        // SAFETY: a live window of this GLFW (or null: false).
        !self.window.is_null() && unsafe { (self.api().glfwWindowShouldClose)(self.window) } != 0
    }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut *self.shared.log.borrow_mut()) }

    // -- Event handlers (public so applications with install_callbacks = false can forward) --
    pub fn on_mouse_button(&mut self, button: c_int, action: c_int, mods: c_int) { self.shared.on_mouse_button(button, action, mods); }
    pub fn on_cursor_pos(&mut self, x: f64, y: f64) { self.shared.on_cursor_pos(x, y); }
    pub fn on_scroll(&mut self, x: f64, y: f64) { self.shared.on_scroll(x, y); }
    pub fn on_key(&mut self, key: c_int, scancode: c_int, action: c_int, mods: c_int) { self.shared.on_key(key, scancode, action, mods); }
    pub fn on_char(&mut self, codepoint: u32) { self.shared.on_char(codepoint); }
    pub fn on_focus(&mut self, focused: c_int) { self.shared.on_focus(focused); }
    pub fn on_cursor_enter(&mut self, entered: c_int) { self.shared.on_cursor_enter(entered); }
    pub fn on_size(&mut self, w: c_int, h: c_int) { self.shared.on_size(w, h); }

    /// The context-dependent half of a frame; call once a frame after
    /// `poll_events()` and before `ctx.new_frame()`: reports the backend's
    /// capabilities, moves the OS cursor when navigation asks, and hands OS
    /// move / resize / close of viewport windows to the core.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        // Navigation asked to move the OS cursor (Config::nav_move_set_mouse_pos).
        if ctx.want_set_mouse_pos() && !self.window.is_null() {
            let p = ctx.get_mouse_pos();
            // SAFETY: our window.
            unsafe { (self.api().glfwSetCursorPos)(self.window, f64::from(p.x), f64::from(p.y)) };
        }
        // What this backend provides.
        ctx.config_mut().backend_flags |= BackendFlags::HAS_MOUSE_CURSORS | BackendFlags::HAS_GAMEPAD | BackendFlags::HAS_SET_MOUSE_POS;
        self.shared.may_change_cursor.set(!ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE));
        let mut requests = self.shared.vp_requests.borrow_mut();
        if !requests.is_empty() {
            for vp in ctx.viewports_mut() {
                if let Some(r) = requests.get_mut(&vp.platform_handle) {
                    vp.platform_request_move |= r.moved;
                    vp.platform_request_resize |= r.resized;
                    vp.platform_request_close |= r.close;
                    *r = VpRequests::default();
                }
            }
        }
    }

    // -- Multi-viewport ------------------------------------------------------

    /// Installs the platform callbacks so windows dragged out of the main window
    /// become GLFW windows sharing the main OpenGL context's objects. Call after
    /// `init()`; pair with the OpenGL 3 renderer's `install_viewport_callbacks`,
    /// then `ctx.enable_viewports(true)`. Each frame, after rendering the main
    /// window: `ctx.update_platform_windows(); ctx.render_platform_windows_default();`
    /// (the main window's context is current again afterwards).
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.window.is_null() {
            return;
        }
        let io = ctx.platform_io_mut();
        io.platform_user_data = Some(Box::new(GlfwViewportMarker(Rc::as_ptr(&self.shared) as usize)));
        let sh = self.shared.clone();
        io.platform_create_window = Some(Box::new(move |vp: &mut Viewport| vp_create(&sh, vp)));
        let sh = self.shared.clone();
        io.platform_destroy_window = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() {
                let api = &sh.glfw.api;
                // SAFETY: our viewport window; the main window is live.
                unsafe {
                    if (api.glfwGetCurrentContext)() == w && !sh.window.get().is_null() {
                        (api.glfwMakeContextCurrent)(sh.window.get());
                    }
                    (api.glfwDestroyWindow)(w);
                }
                sh.vp_requests.borrow_mut().remove(&(w as usize));
            }
            vp.platform_handle = 0;
        }));
        let sh = self.shared.clone();
        io.platform_show_window = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwShowWindow)(w) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_set_window_pos = Some(Box::new(move |vp: &mut Viewport, pos: Vec2| vp_set_pos(&sh, vp, pos)));
        let sh = self.shared.clone();
        io.platform_get_window_pos = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            if w.is_null() || sh.window.get().is_null() {
                return vp.pos;
            }
            let ((x, y), (mx, my)) = (sh.window_pos(w), sh.window_pos(sh.window.get()));
            Vec2::new((x - mx) as f32, (y - my) as f32)
        }));
        let sh = self.shared.clone();
        io.platform_set_window_size = Some(Box::new(move |vp: &mut Viewport, s: Vec2| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwSetWindowSize)(w, s.x as c_int, s.y as c_int) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_get_window_size = Some(Box::new(move |vp: &mut Viewport| {
            let (mut w, mut h) = (0, 0);
            let gw = vp.platform_handle as GlfwWindow;
            if !gw.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwGetWindowSize)(gw, &mut w, &mut h) };
            }
            Vec2::new(w as f32, h as f32)
        }));
        let sh = self.shared.clone();
        io.platform_set_window_focus = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwFocusWindow)(w) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_get_window_focus = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            // SAFETY: our viewport window.
            !w.is_null() && unsafe { (sh.glfw.api.glfwGetWindowAttrib)(w, GLFW_FOCUSED) } != 0
        }));
        let sh = self.shared.clone();
        io.platform_get_window_minimized = Some(Box::new(move |vp: &mut Viewport| {
            let w = vp.platform_handle as GlfwWindow;
            // SAFETY: our viewport window.
            !w.is_null() && unsafe { (sh.glfw.api.glfwGetWindowAttrib)(w, GLFW_ICONIFIED) } != 0
        }));
        let sh = self.shared.clone();
        io.platform_set_window_title = Some(Box::new(move |vp: &mut Viewport, title: &str| {
            let w = vp.platform_handle as GlfwWindow;
            let Ok(t) = CString::new(title) else { return };
            if !w.is_null() {
                // SAFETY: our viewport window; NUL-terminated title.
                unsafe { (sh.glfw.api.glfwSetWindowTitle)(w, t.as_ptr()) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_set_window_alpha = Some(Box::new(move |vp: &mut Viewport, a: f32| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() && !a.is_nan() {
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwSetWindowOpacity)(w, a.clamp(0.0, 1.0)) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_update_window = Some(Box::new(move |vp: &mut Viewport| {
            // Mouse passthrough while dragging, so the window below can receive the
            // drop (GLFW 3.4; older ones need a release first).
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() && sh.glfw.is_3_4_or_later() {
                let on = if vp.flags.has(ViewportFlags::NO_INPUTS) { GLFW_TRUE } else { GLFW_FALSE };
                // SAFETY: our viewport window.
                unsafe { (sh.glfw.api.glfwSetWindowAttrib)(w, GLFW_MOUSE_PASSTHROUGH, on) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_render_window = Some(Box::new(move |vp: &Viewport, _dd: &vangui::DrawData<'_>| {
            let w = vp.platform_handle as GlfwWindow;
            if !w.is_null() {
                // SAFETY: our viewport window (its context shares the main one's objects).
                unsafe { (sh.glfw.api.glfwMakeContextCurrent)(w) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_swap_buffers = Some(Box::new(move |vp: &Viewport| {
            let api = &sh.glfw.api;
            let w = vp.platform_handle as GlfwWindow;
            // SAFETY: our viewport window and the main window.
            unsafe {
                if !w.is_null() {
                    (api.glfwMakeContextCurrent)(w);
                    (api.glfwSwapBuffers)(w);
                }
                if !sh.window.get().is_null() {
                    (api.glfwMakeContextCurrent)(sh.window.get()); // back to the main context
                }
            }
        }));
        if let Some(main) = ctx.find_viewport_by_id_mut(MAIN_VIEWPORT_ID) {
            main.platform_handle = self.window as usize;
        }
        self.update_monitors(ctx);
    }

    /// Destroys the viewport windows and removes the callbacks (the C++
    /// `shutdown()` does this through the current context); call before
    /// `shutdown()` when viewports were installed.
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().platform_user_data.as_ref().and_then(|d| d.downcast_ref::<GlfwViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.shared) as usize);
        if !ours {
            return;
        }
        ctx.destroy_platform_windows(); // they use our callbacks and share our context
        let io = ctx.platform_io_mut();
        io.platform_user_data = None;
        io.platform_create_window = None;
        io.platform_destroy_window = None;
        io.platform_show_window = None;
        io.platform_set_window_pos = None;
        io.platform_get_window_pos = None;
        io.platform_set_window_size = None;
        io.platform_get_window_size = None;
        io.platform_set_window_focus = None;
        io.platform_get_window_focus = None;
        io.platform_get_window_minimized = None;
        io.platform_set_window_title = None;
        io.platform_set_window_alpha = None;
        io.platform_update_window = None;
        io.platform_render_window = None;
        io.platform_swap_buffers = None;
    }

    /// Refreshes `PlatformIO::monitors` (relative to the main window's client origin).
    pub fn update_monitors(&mut self, ctx: &mut Context) {
        if self.window.is_null() {
            return;
        }
        let api = self.api();
        let (ox, oy) = self.shared.window_pos(self.window);
        let mut list = Vec::new();
        let mut count: c_int = 0;
        // SAFETY (block): GLFW monitor queries; the array and video modes are GLFW's.
        unsafe {
            let mons = (api.glfwGetMonitors)(&mut count);
            for i in 0..count.clamp(0, 32) as usize {
                if mons.is_null() {
                    break;
                }
                let m = *mons.add(i);
                let (mut x, mut y, mut wx, mut wy, mut ww, mut wh) = (0, 0, 0, 0, 0, 0);
                (api.glfwGetMonitorPos)(m, &mut x, &mut y);
                let Some(mode) = (api.glfwGetVideoMode)(m).as_ref() else { continue };
                (api.glfwGetMonitorWorkarea)(m, &mut wx, &mut wy, &mut ww, &mut wh);
                let main_pos = Vec2::new((x - ox) as f32, (y - oy) as f32);
                let main_size = Vec2::new(mode.width as f32, mode.height as f32);
                let (work_pos, work_size) = if ww > 0 && wh > 0 {
                    (Vec2::new((wx - ox) as f32, (wy - oy) as f32), Vec2::new(ww as f32, wh as f32))
                } else {
                    (main_pos, main_size)
                };
                let (mut sx, mut sy) = (1.0f32, 1.0f32);
                (api.glfwGetMonitorContentScale)(m, &mut sx, &mut sy);
                list.push(PlatformMonitor { main_pos, main_size, work_pos, work_size, dpi_scale: sx, platform_handle: m as usize });
            }
        }
        ctx.platform_io_mut().monitors = list;
    }

    fn poll_gamepad(&mut self) {
        let api = &self.shared.glfw.api;
        if self.pad_jid < 0 {
            let probe = self.pad_probe_frames;
            self.pad_probe_frames = self.pad_probe_frames.wrapping_add(1);
            if probe % 30 != 0 {
                return;
            }
            // SAFETY: plain GLFW joystick queries.
            self.pad_jid = (GLFW_JOYSTICK_1..=GLFW_JOYSTICK_LAST).find(|&jid| unsafe { (api.glfwJoystickIsGamepad)(jid) } != 0).unwrap_or(-1);
            if self.pad_jid < 0 {
                return;
            }
            self.pad_buttons = [false; 15];
            self.pad_axes = [0.0; 6];
            self.shared.push(Event::make_gamepad_connected(true, self.pad_jid));
        }
        let mut st = GLFWgamepadstate::default();
        // SAFETY: a valid joystick id; `st` is GLFW's struct.
        if unsafe { (api.glfwGetGamepadState)(self.pad_jid, &mut st) } == 0 {
            self.pad_jid = -1;
            self.shared.push(Event::make_gamepad_connected(false, 0));
            return;
        }
        // GLFW gamepad button order -> GamepadButton.
        const MAP: [GamepadButton; 15] = [
            GamepadButton::A,
            GamepadButton::B,
            GamepadButton::X,
            GamepadButton::Y,
            GamepadButton::LeftShoulder,
            GamepadButton::RightShoulder,
            GamepadButton::Back,
            GamepadButton::Start,
            GamepadButton::Guide,
            GamepadButton::LeftStick,
            GamepadButton::RightStick,
            GamepadButton::DPadUp,
            GamepadButton::DPadRight,
            GamepadButton::DPadDown,
            GamepadButton::DPadLeft,
        ];
        for (i, &button) in MAP.iter().enumerate() {
            let down = c_int::from(st.buttons[i]) == GLFW_PRESS;
            let b = button as usize;
            if down == self.pad_buttons[b] {
                continue;
            }
            self.pad_buttons[b] = down;
            self.shared.push(Event::make_gamepad_button(button, down));
        }
        // Sticks are -1..1 with +y down already; triggers are -1..1 -> 0..1.
        let axes = [
            st.axes[GLFW_GAMEPAD_AXIS_LEFT_X],
            st.axes[GLFW_GAMEPAD_AXIS_LEFT_Y],
            st.axes[GLFW_GAMEPAD_AXIS_RIGHT_X],
            st.axes[GLFW_GAMEPAD_AXIS_RIGHT_Y],
            (st.axes[GLFW_GAMEPAD_AXIS_LEFT_TRIGGER] + 1.0) * 0.5,
            (st.axes[GLFW_GAMEPAD_AXIS_RIGHT_TRIGGER] + 1.0) * 0.5,
        ];
        const AXES: [GamepadAxis; 6] =
            [GamepadAxis::LeftX, GamepadAxis::LeftY, GamepadAxis::RightX, GamepadAxis::RightY, GamepadAxis::LeftTrigger, GamepadAxis::RightTrigger];
        for (i, &axis) in AXES.iter().enumerate() {
            if axes[i] == self.pad_axes[i] {
                continue;
            }
            self.pad_axes[i] = axes[i];
            self.shared.push(Event::make_gamepad_axis(axis, axes[i]));
        }
    }
}

fn vp_set_pos(sh: &Shared, vp: &mut Viewport, pos: Vec2) {
    let w = vp.platform_handle as GlfwWindow;
    if w.is_null() || sh.window.get().is_null() {
        return;
    }
    let (mx, my) = sh.window_pos(sh.window.get());
    // SAFETY: our viewport window.
    unsafe { (sh.glfw.api.glfwSetWindowPos)(w, mx + pos.x as c_int, my + pos.y as c_int) };
}

fn vp_create(sh: &Rc<Shared>, vp: &mut Viewport) {
    let api = &sh.glfw.api;
    let owner = sh.window.get();
    if owner.is_null() {
        return;
    }
    // SAFETY (block): GLFW window creation sharing the main window's GL objects;
    // the user pointer is the shared state, which the viewport closures keep alive.
    unsafe {
        (api.glfwWindowHint)(GLFW_VISIBLE, GLFW_FALSE);
        (api.glfwWindowHint)(GLFW_FOCUSED, GLFW_FALSE);
        (api.glfwWindowHint)(GLFW_FOCUS_ON_SHOW, GLFW_FALSE);
        (api.glfwWindowHint)(GLFW_DECORATED, if vp.flags.has(ViewportFlags::NO_DECORATION) { GLFW_FALSE } else { GLFW_TRUE });
        (api.glfwWindowHint)(GLFW_FLOATING, if vp.flags.has(ViewportFlags::TOP_MOST) { GLFW_TRUE } else { GLFW_FALSE });
        let w = (api.glfwCreateWindow)(vp.size.x.max(1.0) as c_int, vp.size.y.max(1.0) as c_int, c"No Title Yet".as_ptr(), core::ptr::null_mut(),
                                       owner); // share GL objects with the main context
        (api.glfwDefaultWindowHints)();
        vp.platform_handle = w as usize;
        if w.is_null() {
            sh.log.borrow_mut().push("glfw: glfwCreateWindow failed for a viewport".into());
            return;
        }
        (api.glfwSetWindowUserPointer)(w, Rc::as_ptr(sh) as *mut c_void);
        vp_set_pos(sh, vp, vp.pos);
        (api.glfwSetMouseButtonCallback)(w, Some(vp_cb_mouse_button));
        (api.glfwSetCursorPosCallback)(w, Some(vp_cb_cursor_pos));
        (api.glfwSetScrollCallback)(w, Some(vp_cb_scroll));
        (api.glfwSetKeyCallback)(w, Some(vp_cb_key));
        (api.glfwSetCharCallback)(w, Some(vp_cb_char));
        (api.glfwSetWindowPosCallback)(w, Some(vp_cb_pos));
        (api.glfwSetWindowSizeCallback)(w, Some(vp_cb_size));
        (api.glfwSetWindowCloseCallback)(w, Some(vp_cb_close));
    }
}

fn map_mods(m: c_int) -> ModFlags {
    let mut f = ModFlags::NONE;
    if m & GLFW_MOD_SHIFT != 0 {
        f |= ModFlags::SHIFT;
    }
    if m & GLFW_MOD_CONTROL != 0 {
        f |= ModFlags::CTRL;
    }
    if m & GLFW_MOD_ALT != 0 {
        f |= ModFlags::ALT;
    }
    if m & GLFW_MOD_SUPER != 0 {
        f |= ModFlags::SUPER;
    }
    f
}

/// The GLFW standard cursor for a VanGUI cursor (the 3.4 shapes when the loaded GLFW has them).
fn map_cursor(c: MouseCursor, glfw_3_4: bool) -> c_int {
    match c {
        MouseCursor::TextInput => GLFW_IBEAM_CURSOR,
        MouseCursor::ResizeNS => GLFW_VRESIZE_CURSOR,
        MouseCursor::ResizeEW => GLFW_HRESIZE_CURSOR,
        MouseCursor::ResizeNESW => if glfw_3_4 { GLFW_RESIZE_NESW_CURSOR } else { GLFW_CROSSHAIR_CURSOR },
        MouseCursor::ResizeNWSE => if glfw_3_4 { GLFW_RESIZE_NWSE_CURSOR } else { GLFW_CROSSHAIR_CURSOR },
        MouseCursor::Hand => if glfw_3_4 { GLFW_POINTING_HAND_CURSOR } else { GLFW_HAND_CURSOR },
        MouseCursor::NotAllowed => if glfw_3_4 { GLFW_NOT_ALLOWED_CURSOR } else { GLFW_ARROW_CURSOR },
        MouseCursor::Move => if glfw_3_4 { GLFW_RESIZE_ALL_CURSOR } else { GLFW_CROSSHAIR_CURSOR },
        _ => GLFW_ARROW_CURSOR,
    }
}

fn key_offset(base: Key, off: c_int) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

fn map_key(key: c_int) -> Key {
    // Contiguous ranges first (GLFW key codes are ASCII-like for printables).
    if (GLFW_KEY_A..=GLFW_KEY_Z).contains(&key) {
        return key_offset(Key::A, key - GLFW_KEY_A);
    }
    if (GLFW_KEY_0..=GLFW_KEY_9).contains(&key) {
        return key_offset(Key::Num0, key - GLFW_KEY_0);
    }
    if (GLFW_KEY_F1..=GLFW_KEY_F12).contains(&key) {
        return key_offset(Key::F1, key - GLFW_KEY_F1);
    }
    if (GLFW_KEY_F13..=GLFW_KEY_F24).contains(&key) {
        return key_offset(Key::F13, key - GLFW_KEY_F13);
    }
    if (GLFW_KEY_KP_0..=GLFW_KEY_KP_9).contains(&key) {
        return key_offset(Key::Kp0, key - GLFW_KEY_KP_0);
    }
    match key {
        GLFW_KEY_SPACE => Key::Space,
        GLFW_KEY_APOSTROPHE => Key::Apostrophe,
        GLFW_KEY_COMMA => Key::Comma,
        GLFW_KEY_MINUS => Key::Minus,
        GLFW_KEY_PERIOD => Key::Period,
        GLFW_KEY_SLASH => Key::Slash,
        GLFW_KEY_SEMICOLON => Key::Semicolon,
        GLFW_KEY_EQUAL => Key::Equal,
        GLFW_KEY_LEFT_BRACKET => Key::LeftBracket,
        GLFW_KEY_BACKSLASH => Key::Backslash,
        GLFW_KEY_RIGHT_BRACKET => Key::RightBracket,
        GLFW_KEY_GRAVE_ACCENT => Key::GraveAccent,
        GLFW_KEY_ESCAPE => Key::Escape,
        GLFW_KEY_ENTER => Key::Enter,
        GLFW_KEY_TAB => Key::Tab,
        GLFW_KEY_BACKSPACE => Key::Backspace,
        GLFW_KEY_INSERT => Key::Insert,
        GLFW_KEY_DELETE => Key::Delete,
        GLFW_KEY_RIGHT => Key::RightArrow,
        GLFW_KEY_LEFT => Key::LeftArrow,
        GLFW_KEY_DOWN => Key::DownArrow,
        GLFW_KEY_UP => Key::UpArrow,
        GLFW_KEY_PAGE_UP => Key::PageUp,
        GLFW_KEY_PAGE_DOWN => Key::PageDown,
        GLFW_KEY_HOME => Key::Home,
        GLFW_KEY_END => Key::End,
        GLFW_KEY_CAPS_LOCK => Key::CapsLock,
        GLFW_KEY_SCROLL_LOCK => Key::ScrollLock,
        GLFW_KEY_NUM_LOCK => Key::NumLock,
        GLFW_KEY_PRINT_SCREEN => Key::PrintScreen,
        GLFW_KEY_PAUSE => Key::Pause,
        GLFW_KEY_KP_DECIMAL => Key::KpDecimal,
        GLFW_KEY_KP_DIVIDE => Key::KpDivide,
        GLFW_KEY_KP_MULTIPLY => Key::KpMultiply,
        GLFW_KEY_KP_SUBTRACT => Key::KpSubtract,
        GLFW_KEY_KP_ADD => Key::KpAdd,
        GLFW_KEY_KP_ENTER => Key::KpEnter,
        GLFW_KEY_KP_EQUAL => Key::KpEqual,
        GLFW_KEY_LEFT_SHIFT => Key::LeftShift,
        GLFW_KEY_LEFT_CONTROL => Key::LeftControl,
        GLFW_KEY_LEFT_ALT => Key::LeftAlt,
        GLFW_KEY_LEFT_SUPER => Key::LeftSuper,
        GLFW_KEY_RIGHT_SHIFT => Key::RightShift,
        GLFW_KEY_RIGHT_CONTROL => Key::RightControl,
        GLFW_KEY_RIGHT_ALT => Key::RightAlt,
        GLFW_KEY_RIGHT_SUPER => Key::RightSuper,
        GLFW_KEY_MENU => Key::Menu,
        _ => Key::None,
    }
}

impl Platform for PlatformGlfw {
    fn init(&mut self) -> bool {
        if self.window.is_null() {
            return false;
        }
        let glfw = self.shared.glfw.clone();
        let (glfw_3_4, api) = (glfw.is_3_4_or_later(), &glfw.api);
        GET_USER_POINTER.store(api.glfwGetWindowUserPointer as usize, Ordering::Relaxed);
        self.shared.window.set(self.window);
        // SAFETY (block): GLFW calls on the application's live window; the user
        // pointer is our shared state (restored by shutdown()).
        unsafe {
            for (c, &cursor) in self.cursors.iter_mut().zip(CURSORS.iter()) {
                *c = (api.glfwCreateStandardCursor)(map_cursor(cursor, glfw_3_4));
            }
            if self.install_callbacks {
                let w = self.window;
                self.prev_owner = (api.glfwGetWindowUserPointer)(w);
                (api.glfwSetWindowUserPointer)(w, Rc::as_ptr(&self.shared) as *mut c_void);
                let prev = Prev {
                    button: (api.glfwSetMouseButtonCallback)(w, Some(cb_mouse_button)),
                    pos: (api.glfwSetCursorPosCallback)(w, Some(cb_cursor_pos)),
                    scroll: (api.glfwSetScrollCallback)(w, Some(cb_scroll)),
                    key: (api.glfwSetKeyCallback)(w, Some(cb_key)),
                    chr: (api.glfwSetCharCallback)(w, Some(cb_char)),
                    focus: (api.glfwSetWindowFocusCallback)(w, Some(cb_focus)),
                    size: (api.glfwSetWindowSizeCallback)(w, Some(cb_size)),
                    enter: (api.glfwSetCursorEnterCallback)(w, Some(cb_enter)),
                };
                self.shared.prev.set(prev);
            }
            self.time_base = (api.glfwGetTime)();
        }
        self.initialized = true;
        true
    }

    fn shutdown(&mut self) {
        if !self.initialized {
            return;
        }
        let glfw = self.shared.glfw.clone();
        let api = &glfw.api;
        // SAFETY (block): the application's window and our cursors.
        unsafe {
            if self.install_callbacks && !self.window.is_null() {
                let (w, prev) = (self.window, self.shared.prev.get());
                (api.glfwSetMouseButtonCallback)(w, prev.button);
                (api.glfwSetCursorPosCallback)(w, prev.pos);
                (api.glfwSetScrollCallback)(w, prev.scroll);
                (api.glfwSetKeyCallback)(w, prev.key);
                (api.glfwSetCharCallback)(w, prev.chr);
                (api.glfwSetWindowFocusCallback)(w, prev.focus);
                (api.glfwSetWindowSizeCallback)(w, prev.size);
                (api.glfwSetCursorEnterCallback)(w, prev.enter);
                (api.glfwSetWindowUserPointer)(w, self.prev_owner);
                self.shared.prev.set(Prev::default());
            }
            for c in self.cursors.iter_mut() {
                if !c.is_null() {
                    (api.glfwDestroyCursor)(*c);
                    *c = core::ptr::null_mut();
                }
            }
        }
        self.initialized = false;
    }

    /// Polls the gamepad; keeps the events gathered so far (the C++ cleared
    /// them: see the module notes).
    fn new_frame(&mut self) { self.poll_gamepad(); }

    /// Pumps GLFW's queue; the events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        // SAFETY: GLFW's event pump on the main thread.
        unsafe { (self.api().glfwPollEvents)() };
        if self.should_close() {
            self.shared.push(Event { kind: EventType::WindowClose, ..Default::default() });
        }
        self.out_events.clear();
        self.out_events.append(&mut self.shared.events.borrow_mut());
        &self.out_events
    }

    fn display_size(&self) -> Vec2 {
        let (mut w, mut h) = (0, 0);
        if !self.window.is_null() {
            // SAFETY: our window.
            unsafe { (self.api().glfwGetWindowSize)(self.window, &mut w, &mut h) };
        }
        Vec2::new(w as f32, h as f32)
    }

    /// Framebuffer pixels per window unit (2 on a Retina display, 1 on
    /// Windows / X11 where window coordinates are already pixels).
    fn framebuffer_scale(&self) -> Vec2 {
        let (mut w, mut h, mut fw, mut fh) = (0, 0, 0, 0);
        if !self.window.is_null() {
            // SAFETY: our window.
            unsafe {
                (self.api().glfwGetWindowSize)(self.window, &mut w, &mut h);
                (self.api().glfwGetFramebufferSize)(self.window, &mut fw, &mut fh);
            }
        }
        Vec2::new(if w > 0 { fw as f32 / w as f32 } else { 1.0 }, if h > 0 { fh as f32 / h as f32 } else { 1.0 })
    }

    fn time_seconds(&self) -> f64 {
        // SAFETY: plain GLFW timer.
        unsafe { (self.api().glfwGetTime)() - self.time_base }
    }

    fn set_cursor(&mut self, cursor: MouseCursor) {
        if !self.shared.may_change_cursor.get() || self.window.is_null() {
            return; // ConfigFlags::NO_MOUSE_CURSOR_CHANGE
        }
        if cursor == self.current_cursor {
            return;
        }
        self.current_cursor = cursor;
        let api = self.api();
        // SAFETY: our window and cursors.
        unsafe {
            if cursor == MouseCursor::None {
                (api.glfwSetInputMode)(self.window, GLFW_CURSOR, GLFW_CURSOR_HIDDEN);
                return;
            }
            (api.glfwSetInputMode)(self.window, GLFW_CURSOR, GLFW_CURSOR_NORMAL);
            let i = cursor as usize;
            (api.glfwSetCursor)(self.window, if i < CURSOR_COUNT { self.cursors[i] } else { core::ptr::null_mut() });
        }
    }

    fn set_clipboard_text(&mut self, text: &str) {
        // GLFW needs a NUL-terminated copy (an interior NUL cuts the text).
        let c = crate::backends::sys::cstr(text);
        if !self.window.is_null() {
            // SAFETY: our window; NUL-terminated text.
            unsafe { (self.api().glfwSetClipboardString)(self.window, c.as_ptr()) };
        }
    }

    fn clipboard_text(&mut self) -> String {
        if self.window.is_null() {
            return String::new();
        }
        // SAFETY: GLFW returns its own NUL-terminated string (or null).
        unsafe {
            let s = (self.api().glfwGetClipboardString)(self.window);
            if s.is_null() { String::new() } else { CStr::from_ptr(s).to_string_lossy().into_owned() }
        }
    }
}

impl Drop for PlatformGlfw {
    /// Restores the window's callbacks and user pointer, so no GLFW callback
    /// reaches freed state.
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_like_the_cpp_backend() {
        assert_eq!(map_key(GLFW_KEY_A), Key::A);
        assert_eq!(map_key(GLFW_KEY_Z), Key::Z);
        assert_eq!(map_key(GLFW_KEY_0 + 7), Key::Num7);
        assert_eq!(map_key(GLFW_KEY_F12), Key::F12);
        assert_eq!(map_key(GLFW_KEY_F24), Key::F24);
        assert_eq!(map_key(GLFW_KEY_KP_9), Key::Kp9);
        assert_eq!(map_key(GLFW_KEY_MENU), Key::Menu);
        assert_eq!(map_key(162), Key::None); // GLFW_KEY_WORLD_2
        assert_eq!(map_mods(GLFW_MOD_CONTROL | GLFW_MOD_SHIFT), ModFlags::CTRL | ModFlags::SHIFT);
    }

    #[test]
    fn cursors_follow_the_loaded_version() {
        assert_eq!(map_cursor(MouseCursor::Hand, true), GLFW_POINTING_HAND_CURSOR);
        assert_eq!(map_cursor(MouseCursor::NotAllowed, false), GLFW_ARROW_CURSOR);
        assert_eq!(map_cursor(MouseCursor::Move, true), GLFW_RESIZE_ALL_CURSOR);
        assert_eq!(map_cursor(MouseCursor::None, true), GLFW_ARROW_CURSOR);
    }
}
