//! SDL 2 platform backend (port of `backends/sdl2/vg_platform_sdl2.vg`, SDL 2.26+).
//!
//! ```ignore
//! let sdl = Sdl2::open().expect("SDL 2.26+");   // the same library the app makes its window with
//! let mut platform = PlatformSdl2::new(sdl.clone());
//! platform.window = my_sdl_window;              // you own the SDL_Window
//! platform.init();
//! while running {
//!     platform.new_frame();
//!     let events = platform.poll_events().to_vec();   // or process_event() from your own loop
//!     platform.sync_context(&mut ctx);
//!     ctx.set_display_size(platform.display_size());
//!     ctx.set_framebuffer_scale(platform.framebuffer_scale());
//!     ctx.feed_events(&events);
//!     ctx.new_frame();  /* ui */  ctx.render();
//!     platform.set_cursor(ctx.mouse_cursor());
//! }
//! ```
//!
//! Controllers: initialise SDL with `SDL_INIT_GAMECONTROLLER`; the first game
//! controller drives VanGUI's controller and `gamepad_rumble()` is forwarded.
//! Multi-viewport: [`PlatformSdl2::install_viewport_callbacks`] (OpenGL main
//! windows get a shared GL context per viewport).
//!
//! C++ → Rust: SDL is loaded at run time ([`Sdl2`]). What the C++ backend read
//! or wrote through the current context in `new_frame()` (rumble, the
//! navigation mouse warp, backend flags, `NoMouseCursorChange`) and in
//! `process_event()` (the OS move / resize / close of viewport windows) is done
//! by [`PlatformSdl2::sync_context`]; the viewport half of the C++
//! `shutdown()` is [`PlatformSdl2::shutdown_viewports`]. A window event of
//! another SDL window is ours when the backend created it (C++: when the
//! context has a viewport with that handle).
//!
//! Fix over C++: input can arrive between two frames (events an application's
//! own `SDL_PollEvent` loop hands to `process_event()`), and the C++
//! `new_frame()` cleared the queue, so everything gathered before it was lost.
//! Here `new_frame()` keeps the events and `poll_events()` hands over
//! everything gathered since the previous `poll_events()` (at most
//! `MAX_PENDING_EVENTS` wait), so both call orders work.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_int, CStr, CString};
use std::rc::Rc;

use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, EventType, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton, MouseCursor};
use vangui::core::viewport::{PlatformMonitor, Viewport, ViewportFlags, MAIN_VIEWPORT_ID};
use vangui::platform::Platform;
use vangui::{Context, Vec2};

pub use crate::backends::sys::sdl2::Sdl2;
use crate::backends::sys::sdl2::*;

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

/// The C++ mouse-leave position (`-3.4e38f`).
const MOUSE_GONE: f32 = -3.4e38;

/// OS requests of a viewport window, handed to the core by `sync_context()`.
#[derive(Clone, Copy, Default)]
struct VpRequests {
    moved: bool,
    resized: bool,
    close: bool,
}

/// `ViewportData`: a viewport's SDL window and GL context (in `Viewport::platform_user_data`).
struct ViewportData {
    window: SdlWindow,
    gl: SDL_GLContext,
}

/// State the viewport callbacks share with the backend (heap, stable address).
struct Shared {
    sdl: Rc<Sdl2>,
    window: Cell<SdlWindow>,
    gl_main: Cell<SDL_GLContext>,
    /// Viewport windows this backend created (by address) and their pending OS requests.
    vp_windows: RefCell<HashMap<usize, VpRequests>>,
    log: RefCell<Vec<String>>,
}

impl Shared {
    fn window_pos(&self, w: SdlWindow) -> (c_int, c_int) {
        let (mut x, mut y) = (0, 0);
        // SAFETY: a live window of this SDL.
        unsafe { (self.sdl.api.SDL_GetWindowPosition)(w, &mut x, &mut y) };
        (x, y)
    }
}

fn vd(vp: &Viewport) -> Option<&ViewportData> { vp.platform_user_data.as_ref().and_then(|d| d.downcast_ref::<ViewportData>()) }
fn win(vp: &Viewport) -> SdlWindow { vd(vp).map_or(core::ptr::null_mut(), |d| d.window) }

/// Marker stored in `PlatformIO::platform_user_data` by
/// [`PlatformSdl2::install_viewport_callbacks`].
pub struct Sdl2ViewportMarker(pub usize);

/// The SDL 2 implementation of [`Platform`] (`VgPlatformSDL2`).
pub struct PlatformSdl2 {
    /// The window to drive (`SDL_Window*` of the same SDL). Must be set before `init()`.
    pub window: SdlWindow,
    shared: Rc<Shared>,
    events: Vec<Event>,
    out_events: Vec<Event>,
    controller: SdlGameController,
    controller_id: SDL_JoystickID,
    rumble_low: f32,
    rumble_high: f32,
    cursors: [SdlCursor; CURSOR_COUNT],
    current_cursor: MouseCursor,
    may_change_cursor: bool,
    clipboard: String,
    tick_base: u64,
    tick_freq: u64,
    text_input_on: bool,
    main_window_id: u32,
    viewports_installed: bool,
}

impl PlatformSdl2 {
    pub fn new(sdl: Rc<Sdl2>) -> PlatformSdl2 {
        PlatformSdl2 {
            window: core::ptr::null_mut(),
            shared: Rc::new(Shared {
                sdl,
                window: Cell::new(core::ptr::null_mut()),
                gl_main: Cell::new(core::ptr::null_mut()),
                vp_windows: RefCell::new(HashMap::new()),
                log: RefCell::new(Vec::new()),
            }),
            events: Vec::new(),
            out_events: Vec::new(),
            controller: core::ptr::null_mut(),
            controller_id: -1,
            rumble_low: 0.0,
            rumble_high: 0.0,
            cursors: [core::ptr::null_mut(); CURSOR_COUNT],
            current_cursor: MouseCursor::Arrow,
            may_change_cursor: true,
            clipboard: String::new(),
            tick_base: 0,
            tick_freq: 1,
            text_input_on: false,
            main_window_id: 0,
            viewports_installed: false,
        }
    }

    fn api(&self) -> &Sdl2Api { &self.shared.sdl.api }

    /// The SDL this backend was made with.
    pub fn sdl(&self) -> &Rc<Sdl2> { &self.shared.sdl }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut *self.shared.log.borrow_mut()) }

    /// The context-dependent half of a frame (the C++ `new_frame()` part that
    /// goes through the current context); call once a frame after
    /// `poll_events()` and before `ctx.new_frame()`: forwards rumble, moves the
    /// OS cursor when navigation asks, reports the backend's capabilities and
    /// hands OS move / resize / close of viewport windows to the core.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        self.update_rumble(ctx);
        // Navigation asked to move the OS cursor (Config::nav_move_set_mouse_pos).
        if ctx.want_set_mouse_pos() && !self.window.is_null() {
            let p = ctx.get_mouse_pos();
            // SAFETY: our window.
            unsafe { (self.api().SDL_WarpMouseInWindow)(self.window, p.x as c_int, p.y as c_int) };
        }
        // What this backend provides.
        ctx.config_mut().backend_flags |= BackendFlags::HAS_MOUSE_CURSORS | BackendFlags::HAS_GAMEPAD | BackendFlags::HAS_SET_MOUSE_POS;
        self.may_change_cursor = !ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE);
        let mut requests = self.shared.vp_windows.borrow_mut();
        if requests.values().any(|r| r.moved || r.resized || r.close) {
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

    /// Translates one SDL event (true if VanGUI used it). Applications with
    /// their own `SDL_PollEvent` loop call this for each event, then
    /// `poll_events()` (which collects them and pumps whatever SDL still has).
    pub fn process_event(&mut self, ev: &SDL_Event) -> bool {
        let used = self.translate(ev);
        self.events.truncate(crate::backends::MAX_PENDING_EVENTS);
        used
    }

    fn translate(&mut self, ev: &SDL_Event) -> bool {
        // SAFETY (block): each union member is read only for its event type.
        unsafe {
            match ev.type_ {
                SDL_MOUSEMOTION => {
                    let m = &ev.motion;
                    if m.which == SDL_TOUCH_MOUSEID {
                        return true; // the touch event already reported it
                    }
                    let o = self.window_offset(m.windowID);
                    self.events.push(Event::make_mouse_move(m.x as f32 + o.x, m.y as f32 + o.y));
                    true
                }
                SDL_MOUSEBUTTONDOWN | SDL_MOUSEBUTTONUP => {
                    let b = &ev.button;
                    let button = match b.button {
                        SDL_BUTTON_LEFT => MouseButton::Left,
                        SDL_BUTTON_RIGHT => MouseButton::Right,
                        SDL_BUTTON_MIDDLE => MouseButton::Middle,
                        SDL_BUTTON_X1 => MouseButton::X1,
                        SDL_BUTTON_X2 => MouseButton::X2,
                        _ => return false,
                    };
                    let o = self.window_offset(b.windowID);
                    self.events.push(Event::make_mouse_move(b.x as f32 + o.x, b.y as f32 + o.y));
                    self.events.push(Event::make_mouse_button(button, ev.type_ == SDL_MOUSEBUTTONDOWN));
                    true
                }
                SDL_MOUSEWHEEL => {
                    let w = &ev.wheel;
                    let (mut wx, mut wy) = (-w.preciseX, w.preciseY);
                    if w.direction == SDL_MOUSEWHEEL_FLIPPED {
                        wx = -wx;
                        wy = -wy;
                    }
                    self.events.push(Event::make_mouse_wheel(wx, wy)); // VanGUI: +x scrolls left
                    true
                }
                SDL_CONTROLLERDEVICEADDED => {
                    if self.controller.is_null() {
                        let api = &self.shared.sdl.api;
                        self.controller = (api.SDL_GameControllerOpen)(ev.cdevice.which); // device index
                        if !self.controller.is_null() {
                            self.controller_id = (api.SDL_JoystickInstanceID)((api.SDL_GameControllerGetJoystick)(self.controller));
                            self.events.push(Event::make_gamepad_connected(true, self.controller_id));
                        }
                    }
                    true
                }
                SDL_CONTROLLERDEVICEREMOVED => {
                    if !self.controller.is_null() && ev.cdevice.which == self.controller_id {
                        // instance id
                        (self.api().SDL_GameControllerClose)(self.controller);
                        self.controller = core::ptr::null_mut();
                        self.controller_id = -1;
                        self.rumble_low = 0.0;
                        self.rumble_high = 0.0;
                        self.events.push(Event::make_gamepad_connected(false, 0));
                    }
                    true
                }
                SDL_CONTROLLERBUTTONDOWN | SDL_CONTROLLERBUTTONUP => {
                    if self.controller.is_null() || ev.cbutton.which != self.controller_id {
                        return false;
                    }
                    let Some(b) = map_pad_button(ev.cbutton.button) else { return false };
                    self.events.push(Event::make_gamepad_button(b, ev.type_ == SDL_CONTROLLERBUTTONDOWN));
                    true
                }
                SDL_CONTROLLERAXISMOTION => {
                    if self.controller.is_null() || ev.caxis.which != self.controller_id {
                        return false;
                    }
                    let Some(a) = map_pad_axis(ev.caxis.axis) else { return false };
                    let v = (f32::from(ev.caxis.value) / 32767.0).clamp(-1.0, 1.0);
                    self.events.push(Event::make_gamepad_axis(a, v));
                    true
                }
                SDL_KEYDOWN | SDL_KEYUP => {
                    let k = &ev.key;
                    if k.repeat != 0 {
                        return true; // VanGUI generates its own repeat
                    }
                    let key = map_key(k.keysym.sym, k.keysym.scancode);
                    if key == Key::None {
                        return false;
                    }
                    self.events.push(Event::make_key(key, ev.type_ == SDL_KEYDOWN, map_mods(k.keysym.mod_)));
                    true
                }
                SDL_TEXTINPUT => {
                    let t = &ev.text.text;
                    #[allow(clippy::unnecessary_cast)] // c_char is i8 on most targets, u8 on ARM Linux / Android
                    let bytes: Vec<u8> = t.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
                    push_utf8(&mut self.events, &bytes);
                    true
                }
                SDL_WINDOWEVENT => self.process_window_event(&ev.window),
                SDL_QUIT => {
                    self.events.push(Event { kind: EventType::Quit, ..Default::default() });
                    true
                }
                _ => false,
            }
        }
    }

    /// Starts / stops OS text input (IME, on-screen keyboards) when VanGUI wants text.
    pub fn update_text_input(&mut self, want_text: bool) {
        if want_text == self.text_input_on {
            return;
        }
        self.text_input_on = want_text;
        // SAFETY: plain SDL calls.
        unsafe {
            if want_text {
                (self.api().SDL_StartTextInput)()
            } else {
                (self.api().SDL_StopTextInput)()
            }
        }
    }

    fn update_rumble(&mut self, ctx: &Context) {
        if self.controller.is_null() {
            return;
        }
        let gp = ctx.gamepad_state();
        if gp.rumble_low == self.rumble_low && gp.rumble_high == self.rumble_high {
            return;
        }
        self.rumble_low = gp.rumble_low;
        self.rumble_high = gp.rumble_high;
        let ms = (gp.rumble_time.clamp(0.0, 10.0) * 1000.0) as u32;
        // SAFETY: our open controller.
        let _ = unsafe {
            (self.api().SDL_GameControllerRumble)(self.controller, (self.rumble_low.clamp(0.0, 1.0) * 65535.0) as u16,
                                                  (self.rumble_high.clamp(0.0, 1.0) * 65535.0) as u16, ms)
        };
    }

    fn process_window_event(&mut self, we: &SDL_WindowEvent) -> bool {
        if self.viewports_installed && we.windowID != self.main_window_id {
            // SAFETY: SDL looks the id up (null when unknown).
            let w = unsafe { (self.api().SDL_GetWindowFromID)(we.windowID) };
            let mut map = self.shared.vp_windows.borrow_mut();
            let Some(r) = (!w.is_null()).then(|| map.get_mut(&(w as usize))).flatten() else { return false };
            match we.event {
                SDL_WINDOWEVENT_MOVED => r.moved = true,
                SDL_WINDOWEVENT_SIZE_CHANGED => r.resized = true,
                SDL_WINDOWEVENT_CLOSE => r.close = true,
                _ => {} // leave / focus between our windows: ignore
            }
            return true;
        }
        match we.event {
            SDL_WINDOWEVENT_LEAVE => self.events.push(Event::make_mouse_move(MOUSE_GONE, MOUSE_GONE)),
            SDL_WINDOWEVENT_FOCUS_GAINED => self.events.push(Event::make_focus(true)),
            SDL_WINDOWEVENT_FOCUS_LOST => self.events.push(Event::make_focus(false)),
            SDL_WINDOWEVENT_SIZE_CHANGED => self.events.push(Event::make_resize(we.data1 as f32, we.data2 as f32)),
            SDL_WINDOWEVENT_CLOSE => self.events.push(Event { kind: EventType::WindowClose, ..Default::default() }),
            _ => return false,
        }
        true
    }

    fn window_offset(&self, id: u32) -> Vec2 {
        if !self.viewports_installed || id == self.main_window_id {
            return Vec2::default();
        }
        // SAFETY: SDL looks the id up (null when unknown).
        let w = unsafe { (self.api().SDL_GetWindowFromID)(id) };
        if w.is_null() {
            return Vec2::default();
        }
        let ((x, y), (mx, my)) = (self.shared.window_pos(w), self.shared.window_pos(self.window));
        Vec2::new((x - mx) as f32, (y - my) as f32)
    }

    // -- Multi-viewport ------------------------------------------------------

    /// Installs the platform callbacks so windows dragged out of the main
    /// window become SDL windows. With an OpenGL main window (its context
    /// current), each viewport gets a GL context sharing objects with it; pair
    /// with the OpenGL 3 renderer's `install_viewport_callbacks`. Then
    /// `ctx.enable_viewports(true)`, and each frame after rendering:
    /// `ctx.update_platform_windows(); ctx.render_platform_windows_default();`
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.window.is_null() {
            return;
        }
        let api = self.api();
        // SAFETY: our window; the current GL context query.
        let gl_main = unsafe {
            if (api.SDL_GetWindowFlags)(self.window) & SDL_WINDOW_OPENGL != 0 { (api.SDL_GL_GetCurrentContext)() } else { core::ptr::null_mut() }
        };
        self.shared.gl_main.set(gl_main);
        self.shared.window.set(self.window);
        let io = ctx.platform_io_mut();
        io.platform_user_data = Some(Box::new(Sdl2ViewportMarker(Rc::as_ptr(&self.shared) as usize)));
        let sh = self.shared.clone();
        io.platform_create_window = Some(Box::new(move |vp: &mut Viewport| vp_create(&sh, vp)));
        let sh = self.shared.clone();
        io.platform_destroy_window = Some(Box::new(move |vp: &mut Viewport| vp_destroy(&sh, vp)));
        let sh = self.shared.clone();
        io.platform_show_window = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.sdl.api.SDL_ShowWindow)(w) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_set_window_pos = Some(Box::new(move |vp: &mut Viewport, pos: Vec2| {
            let w = win(vp);
            if w.is_null() || sh.window.get().is_null() {
                return;
            }
            let (mx, my) = sh.window_pos(sh.window.get());
            // SAFETY: our viewport window.
            unsafe { (sh.sdl.api.SDL_SetWindowPosition)(w, mx + pos.x as c_int, my + pos.y as c_int) };
        }));
        let sh = self.shared.clone();
        io.platform_get_window_pos = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            if w.is_null() || sh.window.get().is_null() {
                return vp.pos;
            }
            let ((x, y), (mx, my)) = (sh.window_pos(w), sh.window_pos(sh.window.get()));
            Vec2::new((x - mx) as f32, (y - my) as f32)
        }));
        let sh = self.shared.clone();
        io.platform_set_window_size = Some(Box::new(move |vp: &mut Viewport, s: Vec2| {
            let w = win(vp);
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.sdl.api.SDL_SetWindowSize)(w, s.x as c_int, s.y as c_int) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_get_window_size = Some(Box::new(move |vp: &mut Viewport| {
            let (mut w, mut h) = (0, 0);
            let sw = win(vp);
            if !sw.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.sdl.api.SDL_GetWindowSize)(sw, &mut w, &mut h) };
            }
            Vec2::new(w as f32, h as f32)
        }));
        let sh = self.shared.clone();
        io.platform_set_window_focus = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.sdl.api.SDL_RaiseWindow)(w) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_get_window_focus = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            // SAFETY: our viewport window.
            !w.is_null() && unsafe { (sh.sdl.api.SDL_GetWindowFlags)(w) } & SDL_WINDOW_INPUT_FOCUS != 0
        }));
        let sh = self.shared.clone();
        io.platform_get_window_minimized = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            // SAFETY: our viewport window.
            !w.is_null() && unsafe { (sh.sdl.api.SDL_GetWindowFlags)(w) } & SDL_WINDOW_MINIMIZED != 0
        }));
        let sh = self.shared.clone();
        io.platform_set_window_title = Some(Box::new(move |vp: &mut Viewport, title: &str| {
            let w = win(vp);
            let Ok(t) = CString::new(title) else { return };
            if !w.is_null() {
                // SAFETY: our viewport window; NUL-terminated title.
                unsafe { (sh.sdl.api.SDL_SetWindowTitle)(w, t.as_ptr()) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_set_window_alpha = Some(Box::new(move |vp: &mut Viewport, a: f32| {
            let w = win(vp);
            if !w.is_null() {
                // SAFETY: our viewport window.
                unsafe { (sh.sdl.api.SDL_SetWindowOpacity)(w, a.clamp(0.0, 1.0)) };
            }
        }));
        let sh = self.shared.clone();
        io.platform_update_window = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            if !w.is_null() {
                let api = &sh.sdl.api;
                // SAFETY: our viewport window.
                unsafe {
                    (api.SDL_SetWindowAlwaysOnTop)(w, if vp.flags.has(ViewportFlags::TOP_MOST) { SDL_TRUE } else { SDL_FALSE });
                    (api.SDL_SetWindowBordered)(w, if vp.flags.has(ViewportFlags::NO_DECORATION) { SDL_FALSE } else { SDL_TRUE });
                }
            }
        }));
        if !gl_main.is_null() {
            let sh = self.shared.clone();
            io.platform_render_window = Some(Box::new(move |vp: &Viewport, _dd: &vangui::DrawData<'_>| {
                if let Some(d) = vd(vp).filter(|d| !d.gl.is_null()) {
                    // SAFETY: our viewport window and its context.
                    unsafe { (sh.sdl.api.SDL_GL_MakeCurrent)(d.window, d.gl) };
                }
            }));
            let sh = self.shared.clone();
            io.platform_swap_buffers = Some(Box::new(move |vp: &Viewport| {
                let api = &sh.sdl.api;
                // SAFETY: our viewport window / context and the main ones.
                unsafe {
                    if let Some(d) = vd(vp).filter(|d| !d.gl.is_null()) {
                        (api.SDL_GL_MakeCurrent)(d.window, d.gl);
                        (api.SDL_GL_SwapWindow)(d.window);
                    }
                    if !sh.gl_main.get().is_null() {
                        (api.SDL_GL_MakeCurrent)(sh.window.get(), sh.gl_main.get());
                    }
                }
            }));
        }
        if let Some(main) = ctx.find_viewport_by_id_mut(MAIN_VIEWPORT_ID) {
            main.platform_handle = self.window as usize;
        }
        self.viewports_installed = true;
        self.update_monitors(ctx);
    }

    /// Destroys the viewport windows and removes the callbacks (the C++
    /// `shutdown()` does this through the current context); call before
    /// `shutdown()` when viewports were installed.
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().platform_user_data.as_ref().and_then(|d| d.downcast_ref::<Sdl2ViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.shared) as usize);
        if self.viewports_installed && ours {
            ctx.destroy_platform_windows();
            let io = ctx.platform_io_mut();
            io.platform_user_data = None;
            io.platform_create_window = None;
            io.platform_destroy_window = None;
        }
        self.viewports_installed = false;
    }

    /// Refreshes `PlatformIO::monitors` (relative to the main window's origin).
    pub fn update_monitors(&mut self, ctx: &mut Context) {
        if self.window.is_null() {
            return;
        }
        let api = self.api();
        let (ox, oy) = self.shared.window_pos(self.window);
        let mut list = Vec::new();
        // SAFETY (block): SDL display queries into local structs.
        unsafe {
            let count = (api.SDL_GetNumVideoDisplays)();
            let mut i = 0;
            while i < count && i < 32 {
                let (mut b, mut wk) = (SDL_Rect::default(), SDL_Rect::default());
                if (api.SDL_GetDisplayBounds)(i, &mut b) != 0 {
                    i += 1;
                    continue;
                }
                if (api.SDL_GetDisplayUsableBounds)(i, &mut wk) != 0 {
                    wk = b;
                }
                let mut m = PlatformMonitor {
                    main_pos: Vec2::new((b.x - ox) as f32, (b.y - oy) as f32),
                    main_size: Vec2::new(b.w as f32, b.h as f32),
                    work_pos: Vec2::new((wk.x - ox) as f32, (wk.y - oy) as f32),
                    work_size: Vec2::new(wk.w as f32, wk.h as f32),
                    ..Default::default()
                };
                let mut dpi = 0.0f32;
                if (api.SDL_GetDisplayDPI)(i, &mut dpi, core::ptr::null_mut(), core::ptr::null_mut()) == 0 && dpi > 0.0 {
                    m.dpi_scale = dpi / 96.0;
                }
                list.push(m);
                i += 1;
            }
        }
        ctx.platform_io_mut().monitors = list;
    }
}

fn vp_create(sh: &Rc<Shared>, vp: &mut Viewport) {
    let owner = sh.window.get();
    if owner.is_null() {
        return;
    }
    let api = &sh.sdl.api;
    let gl_main = sh.gl_main.get();
    let mut flags = SDL_WINDOW_HIDDEN | SDL_WINDOW_ALLOW_HIGHDPI;
    if !gl_main.is_null() {
        flags |= SDL_WINDOW_OPENGL;
    }
    if vp.flags.has(ViewportFlags::NO_DECORATION) {
        flags |= SDL_WINDOW_BORDERLESS;
    } else {
        flags |= SDL_WINDOW_RESIZABLE;
    }
    if vp.flags.has(ViewportFlags::NO_TASK_BAR_ICON) {
        flags |= SDL_WINDOW_SKIP_TASKBAR;
    }
    if vp.flags.has(ViewportFlags::TOP_MOST) {
        flags |= SDL_WINDOW_ALWAYS_ON_TOP;
    }
    let mut d = ViewportData { window: core::ptr::null_mut(), gl: core::ptr::null_mut() };
    // SAFETY (block): SDL window / GL context creation sharing the main context's objects.
    unsafe {
        if !gl_main.is_null() {
            (api.SDL_GL_MakeCurrent)(owner, gl_main);
            (api.SDL_GL_SetAttribute)(SDL_GL_SHARE_WITH_CURRENT_CONTEXT, 1);
        }
        let (mx, my) = sh.window_pos(owner);
        d.window = (api.SDL_CreateWindow)(c"No Title Yet".as_ptr(), mx + vp.pos.x as c_int, my + vp.pos.y as c_int, vp.size.x.max(1.0) as c_int,
                                          vp.size.y.max(1.0) as c_int, flags);
        if !d.window.is_null() && !gl_main.is_null() {
            d.gl = (api.SDL_GL_CreateContext)(d.window);
            (api.SDL_GL_SetSwapInterval)(0);
            (api.SDL_GL_MakeCurrent)(owner, gl_main);
        }
    }
    vp.platform_handle = d.window as usize;
    if d.window.is_null() {
        sh.log.borrow_mut().push(format!("sdl2: SDL_CreateWindow failed for a viewport: {}", sh.sdl.error()));
    } else {
        sh.vp_windows.borrow_mut().insert(d.window as usize, VpRequests::default());
    }
    vp.platform_user_data = Some(Box::new(d));
}

fn vp_destroy(sh: &Shared, vp: &mut Viewport) {
    if let Some(d) = vp.platform_user_data.take().and_then(|b| b.downcast::<ViewportData>().ok()) {
        let api = &sh.sdl.api;
        // SAFETY: our viewport window and context; the main ones are live.
        unsafe {
            if !d.gl.is_null() {
                if !sh.gl_main.get().is_null() {
                    (api.SDL_GL_MakeCurrent)(sh.window.get(), sh.gl_main.get());
                }
                (api.SDL_GL_DeleteContext)(d.gl);
            }
            if !d.window.is_null() {
                sh.vp_windows.borrow_mut().remove(&(d.window as usize));
                (api.SDL_DestroyWindow)(d.window);
            }
        }
    }
    vp.platform_user_data = None;
    vp.platform_handle = 0;
}

/// Decodes SDL's UTF-8 text into char events (C++ `push_utf8`, same
/// decoding: a malformed lead byte is U+FFFD and skips one byte).
fn push_utf8(events: &mut Vec<Event>, s: &[u8]) {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut p = 0usize;
    let mut guard = 0usize;
    while at(p) != 0 && guard < 64 {
        guard += 1;
        let c = at(p);
        let (mut cp, mut n) = (0xFFFDu32, 1usize);
        if c < 0x80 {
            cp = u32::from(c);
        } else if c >> 5 == 0x6 && at(p + 1) & 0xC0 == 0x80 {
            cp = (u32::from(c & 0x1F) << 6) | u32::from(at(p + 1) & 0x3F);
            n = 2;
        } else if c >> 4 == 0xE && at(p + 1) & 0xC0 == 0x80 && at(p + 2) & 0xC0 == 0x80 {
            cp = (u32::from(c & 0x0F) << 12) | (u32::from(at(p + 1) & 0x3F) << 6) | u32::from(at(p + 2) & 0x3F);
            n = 3;
        } else if c >> 3 == 0x1E && at(p + 1) & 0xC0 == 0x80 && at(p + 2) & 0xC0 == 0x80 && at(p + 3) & 0xC0 == 0x80 {
            cp = (u32::from(c & 0x07) << 18) | (u32::from(at(p + 1) & 0x3F) << 12) | (u32::from(at(p + 2) & 0x3F) << 6) | u32::from(at(p + 3) & 0x3F);
            n = 4;
        }
        events.push(Event::make_char(cp));
        p += n;
    }
}

fn map_mods(m: u16) -> ModFlags {
    let mut f = ModFlags::NONE;
    if m & KMOD_SHIFT != 0 {
        f |= ModFlags::SHIFT;
    }
    if m & KMOD_CTRL != 0 {
        f |= ModFlags::CTRL;
    }
    if m & KMOD_ALT != 0 {
        f |= ModFlags::ALT;
    }
    if m & KMOD_GUI != 0 {
        f |= ModFlags::SUPER;
    }
    f
}

fn map_cursor(c: MouseCursor) -> c_int {
    match c {
        MouseCursor::TextInput => SDL_SYSTEM_CURSOR_IBEAM,
        MouseCursor::ResizeNS => SDL_SYSTEM_CURSOR_SIZENS,
        MouseCursor::ResizeEW => SDL_SYSTEM_CURSOR_SIZEWE,
        MouseCursor::ResizeNESW => SDL_SYSTEM_CURSOR_SIZENESW,
        MouseCursor::ResizeNWSE => SDL_SYSTEM_CURSOR_SIZENWSE,
        MouseCursor::Hand => SDL_SYSTEM_CURSOR_HAND,
        MouseCursor::NotAllowed => SDL_SYSTEM_CURSOR_NO,
        MouseCursor::Move => SDL_SYSTEM_CURSOR_SIZEALL,
        MouseCursor::Wait => SDL_SYSTEM_CURSOR_WAIT,
        MouseCursor::Progress => SDL_SYSTEM_CURSOR_WAITARROW,
        _ => SDL_SYSTEM_CURSOR_ARROW,
    }
}

fn map_pad_button(b: u8) -> Option<GamepadButton> {
    Some(match b {
        SDL_CONTROLLER_BUTTON_A => GamepadButton::A,
        SDL_CONTROLLER_BUTTON_B => GamepadButton::B,
        SDL_CONTROLLER_BUTTON_X => GamepadButton::X,
        SDL_CONTROLLER_BUTTON_Y => GamepadButton::Y,
        SDL_CONTROLLER_BUTTON_BACK => GamepadButton::Back,
        SDL_CONTROLLER_BUTTON_GUIDE => GamepadButton::Guide,
        SDL_CONTROLLER_BUTTON_START => GamepadButton::Start,
        SDL_CONTROLLER_BUTTON_LEFTSTICK => GamepadButton::LeftStick,
        SDL_CONTROLLER_BUTTON_RIGHTSTICK => GamepadButton::RightStick,
        SDL_CONTROLLER_BUTTON_LEFTSHOULDER => GamepadButton::LeftShoulder,
        SDL_CONTROLLER_BUTTON_RIGHTSHOULDER => GamepadButton::RightShoulder,
        SDL_CONTROLLER_BUTTON_DPAD_UP => GamepadButton::DPadUp,
        SDL_CONTROLLER_BUTTON_DPAD_DOWN => GamepadButton::DPadDown,
        SDL_CONTROLLER_BUTTON_DPAD_LEFT => GamepadButton::DPadLeft,
        SDL_CONTROLLER_BUTTON_DPAD_RIGHT => GamepadButton::DPadRight,
        _ => return None,
    })
}

fn map_pad_axis(a: u8) -> Option<GamepadAxis> {
    Some(match a {
        SDL_CONTROLLER_AXIS_LEFTX => GamepadAxis::LeftX,
        SDL_CONTROLLER_AXIS_LEFTY => GamepadAxis::LeftY,
        SDL_CONTROLLER_AXIS_RIGHTX => GamepadAxis::RightX,
        SDL_CONTROLLER_AXIS_RIGHTY => GamepadAxis::RightY,
        SDL_CONTROLLER_AXIS_TRIGGERLEFT => GamepadAxis::LeftTrigger,
        SDL_CONTROLLER_AXIS_TRIGGERRIGHT => GamepadAxis::RightTrigger,
        _ => return None,
    })
}

fn key_offset(base: Key, off: i32) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

/// Keycodes first (layout-aware shortcuts), scancodes for the keypad and keys
/// whose keycode depends on the layout's punctuation.
fn map_key(key: SDL_Keycode, sc: SDL_Scancode) -> Key {
    let by_scancode = match sc {
        SDL_SCANCODE_KP_0 => Key::Kp0,
        SDL_SCANCODE_KP_1 => Key::Kp1,
        SDL_SCANCODE_KP_2 => Key::Kp2,
        SDL_SCANCODE_KP_3 => Key::Kp3,
        SDL_SCANCODE_KP_4 => Key::Kp4,
        SDL_SCANCODE_KP_5 => Key::Kp5,
        SDL_SCANCODE_KP_6 => Key::Kp6,
        SDL_SCANCODE_KP_7 => Key::Kp7,
        SDL_SCANCODE_KP_8 => Key::Kp8,
        SDL_SCANCODE_KP_9 => Key::Kp9,
        SDL_SCANCODE_KP_PERIOD => Key::KpDecimal,
        SDL_SCANCODE_KP_DIVIDE => Key::KpDivide,
        SDL_SCANCODE_KP_MULTIPLY => Key::KpMultiply,
        SDL_SCANCODE_KP_MINUS => Key::KpSubtract,
        SDL_SCANCODE_KP_PLUS => Key::KpAdd,
        SDL_SCANCODE_KP_ENTER => Key::KpEnter,
        SDL_SCANCODE_KP_EQUALS => Key::KpEqual,
        SDL_SCANCODE_GRAVE => Key::GraveAccent,
        SDL_SCANCODE_MINUS => Key::Minus,
        SDL_SCANCODE_EQUALS => Key::Equal,
        SDL_SCANCODE_LEFTBRACKET => Key::LeftBracket,
        SDL_SCANCODE_RIGHTBRACKET => Key::RightBracket,
        SDL_SCANCODE_BACKSLASH => Key::Backslash,
        SDL_SCANCODE_SEMICOLON => Key::Semicolon,
        SDL_SCANCODE_APOSTROPHE => Key::Apostrophe,
        SDL_SCANCODE_COMMA => Key::Comma,
        SDL_SCANCODE_PERIOD => Key::Period,
        SDL_SCANCODE_SLASH => Key::Slash,
        _ => Key::None,
    };
    if by_scancode != Key::None {
        return by_scancode;
    }
    if (SDLK_a..=SDLK_z).contains(&key) {
        return key_offset(Key::A, key - SDLK_a);
    }
    if (SDLK_0..=SDLK_9).contains(&key) {
        return key_offset(Key::Num0, key - SDLK_0);
    }
    if (SDLK_F1..=SDLK_F12).contains(&key) {
        return key_offset(Key::F1, key - SDLK_F1);
    }
    if (SDLK_F13..=SDLK_F24).contains(&key) {
        return key_offset(Key::F13, key - SDLK_F13);
    }
    match key {
        SDLK_AC_BACK => Key::AppBack,
        SDLK_AC_FORWARD => Key::AppForward,
        SDLK_SPACE => Key::Space,
        SDLK_ESCAPE => Key::Escape,
        SDLK_RETURN => Key::Enter,
        SDLK_TAB => Key::Tab,
        SDLK_BACKSPACE => Key::Backspace,
        SDLK_INSERT => Key::Insert,
        SDLK_DELETE => Key::Delete,
        SDLK_RIGHT => Key::RightArrow,
        SDLK_LEFT => Key::LeftArrow,
        SDLK_DOWN => Key::DownArrow,
        SDLK_UP => Key::UpArrow,
        SDLK_PAGEUP => Key::PageUp,
        SDLK_PAGEDOWN => Key::PageDown,
        SDLK_HOME => Key::Home,
        SDLK_END => Key::End,
        SDLK_CAPSLOCK => Key::CapsLock,
        SDLK_SCROLLLOCK => Key::ScrollLock,
        SDLK_NUMLOCKCLEAR => Key::NumLock,
        SDLK_PRINTSCREEN => Key::PrintScreen,
        SDLK_PAUSE => Key::Pause,
        SDLK_LSHIFT => Key::LeftShift,
        SDLK_LCTRL => Key::LeftControl,
        SDLK_LALT => Key::LeftAlt,
        SDLK_LGUI => Key::LeftSuper,
        SDLK_RSHIFT => Key::RightShift,
        SDLK_RCTRL => Key::RightControl,
        SDLK_RALT => Key::RightAlt,
        SDLK_RGUI => Key::RightSuper,
        SDLK_APPLICATION => Key::Menu,
        _ => Key::None,
    }
}

impl Platform for PlatformSdl2 {
    fn init(&mut self) -> bool {
        if self.window.is_null() {
            return false;
        }
        self.shared.window.set(self.window);
        let sdl = self.shared.sdl.clone();
        let api = &sdl.api;
        // SAFETY (block): SDL calls on the application's live window.
        unsafe {
            for (c, &cursor) in self.cursors.iter_mut().zip(CURSORS.iter()) {
                *c = (api.SDL_CreateSystemCursor)(map_cursor(cursor));
            }
            self.tick_base = (api.SDL_GetPerformanceCounter)();
            self.tick_freq = (api.SDL_GetPerformanceFrequency)();
            self.main_window_id = (api.SDL_GetWindowID)(self.window);
            // First click on an unfocused window reaches VanGUI.
            (api.SDL_SetHint)(SDL_HINT_MOUSE_FOCUS_CLICKTHROUGH.as_ptr(), c"1".as_ptr());
        }
        true
    }

    fn shutdown(&mut self) {
        self.viewports_installed = false;
        let sdl = self.shared.sdl.clone();
        let api = &sdl.api;
        // SAFETY (block): our cursors, controller and text-input state.
        unsafe {
            for c in self.cursors.iter_mut() {
                if !c.is_null() {
                    (api.SDL_FreeCursor)(*c);
                    *c = core::ptr::null_mut();
                }
            }
            if !self.controller.is_null() {
                (api.SDL_GameControllerClose)(self.controller);
                self.controller = core::ptr::null_mut();
            }
            if self.text_input_on {
                (api.SDL_StopTextInput)();
                self.text_input_on = false;
            }
        }
    }

    /// Keeps the events gathered so far (the C++ cleared them: see the module notes).
    fn new_frame(&mut self) {}

    /// Pumps SDL's queue; the events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        let mut ev = SDL_Event::default();
        // SAFETY: SDL writes one event into `ev`.
        while unsafe { (self.api().SDL_PollEvent)(&mut ev) } != 0 {
            self.process_event(&ev);
        }
        self.out_events.clear();
        self.out_events.append(&mut self.events);
        &self.out_events
    }

    fn display_size(&self) -> Vec2 {
        let (mut w, mut h) = (0, 0);
        if !self.window.is_null() {
            // SAFETY: our window.
            unsafe { (self.api().SDL_GetWindowSize)(self.window, &mut w, &mut h) };
        }
        Vec2::new(w as f32, h as f32)
    }

    fn framebuffer_scale(&self) -> Vec2 {
        let (mut pw, mut ph, mut w, mut h) = (0, 0, 0, 0);
        if !self.window.is_null() {
            // SAFETY: our window (SDL 2.26+).
            unsafe {
                (self.api().SDL_GetWindowSizeInPixels)(self.window, &mut pw, &mut ph);
                (self.api().SDL_GetWindowSize)(self.window, &mut w, &mut h);
            }
        }
        Vec2::new(if w > 0 { pw as f32 / w as f32 } else { 1.0 }, if h > 0 { ph as f32 / h as f32 } else { 1.0 })
    }

    fn time_seconds(&self) -> f64 {
        // SAFETY: plain SDL timer.
        let now = unsafe { (self.api().SDL_GetPerformanceCounter)() };
        now.wrapping_sub(self.tick_base) as f64 / (if self.tick_freq != 0 { self.tick_freq } else { 1 }) as f64
    }

    fn set_cursor(&mut self, cursor: MouseCursor) {
        if !self.may_change_cursor {
            return; // ConfigFlags::NO_MOUSE_CURSOR_CHANGE
        }
        if cursor == self.current_cursor {
            return;
        }
        self.current_cursor = cursor;
        let api = self.api();
        // SAFETY: our cursors.
        unsafe {
            if cursor == MouseCursor::None {
                (api.SDL_ShowCursor)(SDL_DISABLE);
                return;
            }
            (api.SDL_ShowCursor)(SDL_ENABLE);
            let i = cursor as usize;
            if i < CURSOR_COUNT && !self.cursors[i].is_null() {
                (api.SDL_SetCursor)(self.cursors[i]);
            }
        }
    }

    fn set_clipboard_text(&mut self, text: &str) {
        self.clipboard = text.to_owned();
        let c = crate::backends::sys::cstr(text);
        // SAFETY: NUL-terminated text.
        unsafe { (self.api().SDL_SetClipboardText)(c.as_ptr()) };
    }

    fn clipboard_text(&mut self) -> String {
        // SAFETY: SDL returns an allocated NUL-terminated string (or null), freed with SDL_free.
        unsafe {
            let s = (self.api().SDL_GetClipboardText)();
            self.clipboard = if s.is_null() { String::new() } else { CStr::from_ptr(s).to_string_lossy().into_owned() };
            (self.api().SDL_free)(s as *mut core::ffi::c_void);
        }
        self.clipboard.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_like_the_cpp_backend() {
        assert_eq!(map_key(SDLK_a, 4), Key::A);
        assert_eq!(map_key(SDLK_z, 29), Key::Z);
        assert_eq!(map_key(SDLK_0 + 7, 36), Key::Num7);
        assert_eq!(map_key(SDLK_F12, 69), Key::F12);
        assert_eq!(map_key(SDLK_F24, 115), Key::F24);
        // The keypad and punctuation go by scancode whatever the keycode.
        assert_eq!(map_key(SDLK_9, SDL_SCANCODE_KP_9), Key::Kp9);
        assert_eq!(map_key(0, SDL_SCANCODE_SEMICOLON), Key::Semicolon);
        assert_eq!(map_key(SDLK_APPLICATION, 101), Key::Menu);
        assert_eq!(map_key(SDLK_AC_BACK, 270), Key::AppBack);
        assert_eq!(map_key(0x4000_0100, 0), Key::None);
        assert_eq!(map_mods(KMOD_LCTRL | KMOD_RSHIFT), ModFlags::CTRL | ModFlags::SHIFT);
        assert_eq!(map_pad_button(SDL_CONTROLLER_BUTTON_DPAD_RIGHT), Some(GamepadButton::DPadRight));
        assert_eq!(map_pad_button(15), None);
        assert_eq!(map_pad_axis(SDL_CONTROLLER_AXIS_TRIGGERRIGHT), Some(GamepadAxis::RightTrigger));
    }

    #[test]
    fn utf8_text_decodes_like_the_cpp_backend() {
        let mut ev = Vec::new();
        push_utf8(&mut ev, "Hi\u{e9}\u{1F600}".as_bytes());
        push_utf8(&mut ev, &[0xFF, b'a']); // a bad lead byte: U+FFFD, then go on
        let cps: Vec<u32> = ev.iter().map(|e| e.codepoint).collect();
        assert_eq!(cps, vec![b'H' as u32, b'i' as u32, 0xE9, 0x1F600, 0xFFFD, b'a' as u32]);
    }

    #[test]
    fn cursors_map_like_the_cpp_backend() {
        assert_eq!(map_cursor(MouseCursor::Hand), SDL_SYSTEM_CURSOR_HAND);
        assert_eq!(map_cursor(MouseCursor::Progress), SDL_SYSTEM_CURSOR_WAITARROW);
        assert_eq!(map_cursor(MouseCursor::None), SDL_SYSTEM_CURSOR_ARROW);
    }
}
