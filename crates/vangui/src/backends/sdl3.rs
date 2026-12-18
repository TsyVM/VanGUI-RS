//! SDL 3 platform backend and audio device (port of `backends/sdl3/vg_platform_sdl3.vg`).
//!
//! ```ignore
//! let sdl = Sdl3::open().expect("SDL 3.2+");   // the same library the app makes its window with
//! let mut platform = PlatformSdl3::new(sdl.clone());
//! platform.window = my_sdl_window;             // you own the SDL_Window
//! platform.init();
//! let mut running = true;
//! while running {
//!     platform.new_frame();
//!     let events = platform.poll_events().to_vec();   // or process_event() from your own loop
//!     running &= events.iter().all(|e| e.kind != EventType::Quit);
//!     platform.sync_context(&mut ctx);
//!     ctx.set_display_size(platform.display_size());
//!     ctx.set_framebuffer_scale(platform.framebuffer_scale());
//!     ctx.feed_events(&events);
//!     ctx.new_frame();  /* ui */  ctx.render();
//!     platform.set_cursor(ctx.mouse_cursor());
//! }
//! ```
//!
//! Controllers: initialise SDL with `SDL_INIT_GAMEPAD`; the first gamepad that
//! is connected drives VanGUI's controller (buttons, sticks, triggers,
//! hot-plug) and `gamepad_rumble()` requests are forwarded to it.
//!
//! Audio: [`AudioDeviceSdl3`] plays the VanGUI mixer through an SDL audio
//! stream (initialise SDL with `SDL_INIT_AUDIO`).
//!
//! C++ → Rust: SDL is loaded at run time ([`Sdl3`]). What the C++ backend read
//! or wrote through the current context in `new_frame()` (rumble, the
//! navigation mouse warp, backend flags, `NoMouseCursorChange`) and in
//! `process_event()` (the OS move / resize / close of viewport windows) is done
//! by [`PlatformSdl3::sync_context`]; the viewport half of the C++
//! `shutdown()` is [`PlatformSdl3::shutdown_viewports`]. A window event of
//! another SDL window is a viewport's when the backend created that window
//! (C++: when the context has a viewport with that handle).
//!
//! Fix over C++: input can arrive between two frames (events an application's
//! own `SDL_PollEvent` loop hands to `process_event()`), and the C++
//! `new_frame()` cleared the queue, so everything gathered before it was lost.
//! Here `new_frame()` keeps the events and `poll_events()` hands over
//! everything gathered since the previous `poll_events()` (at most
//! `MAX_PENDING_EVENTS` wait), so both call orders work.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_int, c_void, CStr, CString};
use std::rc::Rc;

use vangui::audio::{audio_mix_mixer, AudioMixer};
use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, EventType, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton, MouseCursor};
use vangui::core::viewport::{PlatformMonitor, Viewport, ViewportFlags, MAIN_VIEWPORT_ID};
use vangui::platform::Platform;
use vangui::{Context, Vec2};

pub use crate::backends::sys::sdl3::Sdl3;
use crate::backends::sys::sdl3::*;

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
    sdl: Rc<Sdl3>,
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
/// [`PlatformSdl3::install_viewport_callbacks`].
pub struct Sdl3ViewportMarker(pub usize);

/// The SDL 3 implementation of [`Platform`] (`VgPlatformSDL3`).
pub struct PlatformSdl3 {
    /// The window to drive (`SDL_Window*` of the same SDL). Must be set before `init()`.
    pub window: SdlWindow,
    shared: Rc<Shared>,
    events: Vec<Event>,
    out_events: Vec<Event>,
    gamepad: SdlGamepad,
    gamepad_id: SDL_JoystickID,
    rumble_low: f32,
    rumble_high: f32,
    cursors: [SdlCursor; CURSOR_COUNT],
    current_cursor: MouseCursor,
    may_change_cursor: bool,
    clipboard: String,
    tick_base: u64,
    tick_freq: u64,
    text_input_on: bool,
    viewports_installed: bool,
}

impl PlatformSdl3 {
    pub fn new(sdl: Rc<Sdl3>) -> PlatformSdl3 {
        PlatformSdl3 {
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
            gamepad: core::ptr::null_mut(),
            gamepad_id: 0,
            rumble_low: 0.0,
            rumble_high: 0.0,
            cursors: [core::ptr::null_mut(); CURSOR_COUNT],
            current_cursor: MouseCursor::Arrow,
            may_change_cursor: true,
            clipboard: String::new(),
            tick_base: 0,
            tick_freq: 1,
            text_input_on: false,
            viewports_installed: false,
        }
    }

    fn api(&self) -> &Sdl3Api { &self.shared.sdl.api }

    /// The SDL this backend was made with.
    pub fn sdl(&self) -> &Rc<Sdl3> { &self.shared.sdl }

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
            unsafe { (self.api().SDL_WarpMouseInWindow)(self.window, p.x, p.y) };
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
        // SAFETY (block): each union member is read only for its event type;
        // a text event's string is SDL's, live until the next poll.
        unsafe {
            let ty = ev.type_;
            // Secondary viewport windows: OS-side move / resize / close become
            // requests; mouse positions are translated into main-window coordinates.
            if self.viewports_installed && (SDL_EVENT_WINDOW_FIRST..=SDL_EVENT_WINDOW_LAST).contains(&ty) {
                let w = (self.api().SDL_GetWindowFromID)(ev.window.windowID);
                if !w.is_null() && w != self.window {
                    let mut map = self.shared.vp_windows.borrow_mut();
                    if let Some(r) = map.get_mut(&(w as usize)) {
                        match ty {
                            SDL_EVENT_WINDOW_MOVED => r.moved = true,
                            SDL_EVENT_WINDOW_RESIZED => r.resized = true,
                            SDL_EVENT_WINDOW_CLOSE_REQUESTED => r.close = true,
                            // Moving between our windows is not leaving; focus between them is ignored.
                            SDL_EVENT_WINDOW_MOUSE_LEAVE | SDL_EVENT_WINDOW_FOCUS_GAINED | SDL_EVENT_WINDOW_FOCUS_LOST => {}
                            _ => return false,
                        }
                        return true;
                    }
                }
            }
            match ty {
                SDL_EVENT_MOUSE_MOTION => {
                    let m = &ev.motion;
                    let o = self.window_offset(m.windowID);
                    self.events.push(Event::make_mouse_move(m.x + o.x, m.y + o.y));
                    true
                }
                SDL_EVENT_MOUSE_BUTTON_DOWN | SDL_EVENT_MOUSE_BUTTON_UP => {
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
                    self.events.push(Event::make_mouse_move(b.x + o.x, b.y + o.y));
                    self.events.push(Event::make_mouse_button(button, ty == SDL_EVENT_MOUSE_BUTTON_DOWN));
                    true
                }
                SDL_EVENT_MOUSE_WHEEL => {
                    // SDL: +x scrolls right; VanGUI (like 1.x): +x scrolls left.
                    // (The OS "natural scrolling" setting is already applied by SDL.)
                    self.events.push(Event::make_mouse_wheel(-ev.wheel.x, ev.wheel.y));
                    true
                }
                SDL_EVENT_WINDOW_MOUSE_LEAVE => {
                    self.events.push(Event::make_mouse_move(MOUSE_GONE, MOUSE_GONE));
                    true
                }
                SDL_EVENT_GAMEPAD_ADDED => {
                    if self.gamepad.is_null() {
                        self.gamepad = (self.api().SDL_OpenGamepad)(ev.gdevice.which);
                        if !self.gamepad.is_null() {
                            self.gamepad_id = ev.gdevice.which;
                            self.events.push(Event::make_gamepad_connected(true, self.gamepad_id as i32));
                        }
                    }
                    true
                }
                SDL_EVENT_GAMEPAD_REMOVED => {
                    if !self.gamepad.is_null() && ev.gdevice.which == self.gamepad_id {
                        (self.api().SDL_CloseGamepad)(self.gamepad);
                        self.gamepad = core::ptr::null_mut();
                        self.gamepad_id = 0;
                        self.rumble_low = 0.0;
                        self.rumble_high = 0.0;
                        self.events.push(Event::make_gamepad_connected(false, 0));
                    }
                    true
                }
                SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                    if self.gamepad.is_null() || ev.gbutton.which != self.gamepad_id {
                        return false;
                    }
                    let Some(b) = map_pad_button(ev.gbutton.button) else { return false };
                    self.events.push(Event::make_gamepad_button(b, ty == SDL_EVENT_GAMEPAD_BUTTON_DOWN));
                    true
                }
                SDL_EVENT_GAMEPAD_AXIS_MOTION => {
                    if self.gamepad.is_null() || ev.gaxis.which != self.gamepad_id {
                        return false;
                    }
                    let Some(a) = map_pad_axis(ev.gaxis.axis) else { return false };
                    // Sticks -32768..32767 (+y down, like VanGUI); triggers 0..32767.
                    let v = (f32::from(ev.gaxis.value) / 32767.0).clamp(-1.0, 1.0);
                    self.events.push(Event::make_gamepad_axis(a, v));
                    true
                }
                SDL_EVENT_KEY_DOWN | SDL_EVENT_KEY_UP => {
                    let k = &ev.key;
                    if k.repeat {
                        return true; // VanGUI generates its own repeat
                    }
                    let key = map_key(k.key);
                    if key == Key::None {
                        return false;
                    }
                    self.events.push(Event::make_key(key, ty == SDL_EVENT_KEY_DOWN, map_mods(k.mod_)));
                    true
                }
                SDL_EVENT_TEXT_INPUT => {
                    if !ev.text.text.is_null() {
                        push_utf8(&mut self.events, CStr::from_ptr(ev.text.text).to_bytes());
                    }
                    true
                }
                SDL_EVENT_WINDOW_FOCUS_GAINED => {
                    self.events.push(Event::make_focus(true));
                    true
                }
                SDL_EVENT_WINDOW_FOCUS_LOST => {
                    self.events.push(Event::make_focus(false));
                    true
                }
                SDL_EVENT_WINDOW_RESIZED => {
                    self.events.push(Event::make_resize(ev.window.data1 as f32, ev.window.data2 as f32));
                    true
                }
                SDL_EVENT_WINDOW_CLOSE_REQUESTED => {
                    self.events.push(Event { kind: EventType::WindowClose, ..Default::default() });
                    true
                }
                SDL_EVENT_QUIT => {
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
        // SAFETY: SDL calls on our window.
        unsafe {
            if want_text {
                (self.api().SDL_StartTextInput)(self.window);
            } else {
                (self.api().SDL_StopTextInput)(self.window);
            }
        }
    }

    /// Forwards `gamepad_rumble()` requests to the open gamepad (`sync_context`
    /// calls this; call it yourself after `ctx.new_frame()` for lower latency).
    pub fn update_rumble(&mut self, ctx: &Context) {
        if self.gamepad.is_null() {
            return;
        }
        let gp = ctx.gamepad_state();
        if gp.rumble_low == self.rumble_low && gp.rumble_high == self.rumble_high {
            return;
        }
        self.rumble_low = gp.rumble_low;
        self.rumble_high = gp.rumble_high;
        let ms = (gp.rumble_time.clamp(0.0, 10.0) * 1000.0) as u32;
        // SAFETY: our open gamepad.
        let _ = unsafe {
            (self.api().SDL_RumbleGamepad)(self.gamepad, (self.rumble_low.clamp(0.0, 1.0) * 65535.0) as u16,
                                           (self.rumble_high.clamp(0.0, 1.0) * 65535.0) as u16, ms)
        };
    }

    /// Offset from a window's client origin to the main window's.
    fn window_offset(&self, id: SDL_WindowID) -> Vec2 {
        if !self.viewports_installed {
            return Vec2::default();
        }
        // SAFETY: SDL looks the id up (null when unknown).
        let w = unsafe { (self.api().SDL_GetWindowFromID)(id) };
        if w.is_null() || w == self.window {
            return Vec2::default();
        }
        let ((x, y), (mx, my)) = (self.shared.window_pos(w), self.shared.window_pos(self.window));
        Vec2::new((x - mx) as f32, (y - my) as f32)
    }

    // -- Multi-viewport ------------------------------------------------------

    /// Installs the platform callbacks so windows dragged out of the main
    /// window become SDL windows. With an OpenGL main window
    /// (`SDL_WINDOW_OPENGL`, its context current), each viewport gets a GL
    /// context sharing objects with it; pair with the OpenGL 3 renderer's
    /// `install_viewport_callbacks`. Then `ctx.enable_viewports(true)`, and each
    /// frame after rendering:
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
        io.platform_user_data = Some(Box::new(Sdl3ViewportMarker(Rc::as_ptr(&self.shared) as usize)));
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
        io.platform_set_window_pos = Some(Box::new(move |vp: &mut Viewport, pos: Vec2| vp_set_pos(&sh, vp, pos)));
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
                    (api.SDL_SetWindowAlwaysOnTop)(w, vp.flags.has(ViewportFlags::TOP_MOST));
                    (api.SDL_SetWindowBordered)(w, !vp.flags.has(ViewportFlags::NO_DECORATION));
                }
            }
        }));
        let sh = self.shared.clone();
        io.platform_get_window_dpi_scale = Some(Box::new(move |vp: &mut Viewport| {
            let w = win(vp);
            // SAFETY: our viewport window.
            if w.is_null() { 1.0 } else { unsafe { (sh.sdl.api.SDL_GetWindowDisplayScale)(w) } }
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
        let ours = ctx.platform_io().platform_user_data.as_ref().and_then(|d| d.downcast_ref::<Sdl3ViewportMarker>())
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

    /// Refreshes `PlatformIO::monitors` (relative to the main window's client origin).
    pub fn update_monitors(&mut self, ctx: &mut Context) {
        if self.window.is_null() {
            return;
        }
        let api = self.api();
        let (ox, oy) = self.shared.window_pos(self.window);
        let mut list = Vec::new();
        // SAFETY (block): SDL display queries; the id array is SDL's, freed with SDL_free.
        unsafe {
            let mut count: c_int = 0;
            let ids = (api.SDL_GetDisplays)(&mut count);
            let mut i = 0;
            while !ids.is_null() && i < count && i < 32 {
                let id = *ids.add(i as usize);
                i += 1;
                let (mut b, mut wk) = (SDL_Rect::default(), SDL_Rect::default());
                if !(api.SDL_GetDisplayBounds)(id, &mut b) {
                    continue;
                }
                if !(api.SDL_GetDisplayUsableBounds)(id, &mut wk) {
                    wk = b;
                }
                let sc = (api.SDL_GetDisplayContentScale)(id);
                list.push(PlatformMonitor {
                    main_pos: Vec2::new((b.x - ox) as f32, (b.y - oy) as f32),
                    main_size: Vec2::new(b.w as f32, b.h as f32),
                    work_pos: Vec2::new((wk.x - ox) as f32, (wk.y - oy) as f32),
                    work_size: Vec2::new(wk.w as f32, wk.h as f32),
                    dpi_scale: if sc > 0.0 { sc } else { 1.0 },
                    ..Default::default()
                });
            }
            (api.SDL_free)(ids as *mut c_void);
        }
        ctx.platform_io_mut().monitors = list;
    }
}

fn vp_set_pos(sh: &Shared, vp: &Viewport, pos: Vec2) {
    let w = win(vp);
    if w.is_null() || sh.window.get().is_null() {
        return;
    }
    let (mx, my) = sh.window_pos(sh.window.get());
    // SAFETY: our viewport window.
    unsafe { (sh.sdl.api.SDL_SetWindowPosition)(w, mx + pos.x as c_int, my + pos.y as c_int) };
}

fn vp_create(sh: &Rc<Shared>, vp: &mut Viewport) {
    let owner = sh.window.get();
    if owner.is_null() {
        return;
    }
    let api = &sh.sdl.api;
    let gl_main = sh.gl_main.get();
    let mut flags = SDL_WINDOW_HIDDEN;
    if !gl_main.is_null() {
        flags |= SDL_WINDOW_OPENGL;
    }
    if vp.flags.has(ViewportFlags::NO_DECORATION) {
        flags |= SDL_WINDOW_BORDERLESS;
    } else {
        flags |= SDL_WINDOW_RESIZABLE;
    }
    if vp.flags.has(ViewportFlags::NO_TASK_BAR_ICON) {
        flags |= SDL_WINDOW_UTILITY;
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
        d.window = (api.SDL_CreateWindow)(c"No Title Yet".as_ptr(), vp.size.x.max(1.0) as c_int, vp.size.y.max(1.0) as c_int, flags);
        if !d.window.is_null() && !gl_main.is_null() {
            d.gl = (api.SDL_GL_CreateContext)(d.window);
            (api.SDL_GL_SetSwapInterval)(0);
            (api.SDL_GL_MakeCurrent)(owner, gl_main);
        }
    }
    vp.platform_handle = d.window as usize;
    let created = !d.window.is_null();
    if created {
        sh.vp_windows.borrow_mut().insert(d.window as usize, VpRequests::default());
    }
    vp.platform_user_data = Some(Box::new(d));
    if !created {
        sh.log.borrow_mut().push(format!("sdl3: SDL_CreateWindow failed for a viewport: {}", sh.sdl.error()));
        return;
    }
    let pos = vp.pos;
    vp_set_pos(sh, vp, pos);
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
                (api.SDL_GL_DestroyContext)(d.gl);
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

/// Decodes UTF-8 into char events (C++ `push_utf8`: invalid bytes become
/// U+FFFD and skip one byte).
fn push_utf8(events: &mut Vec<Event>, s: &[u8]) {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let mut p = 0usize;
    while at(p) != 0 {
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
    if m & SDL_KMOD_SHIFT != 0 {
        f |= ModFlags::SHIFT;
    }
    if m & SDL_KMOD_CTRL != 0 {
        f |= ModFlags::CTRL;
    }
    if m & SDL_KMOD_ALT != 0 {
        f |= ModFlags::ALT;
    }
    if m & SDL_KMOD_GUI != 0 {
        f |= ModFlags::SUPER;
    }
    f
}

fn map_cursor(c: MouseCursor) -> c_int {
    match c {
        MouseCursor::TextInput => SDL_SYSTEM_CURSOR_TEXT,
        MouseCursor::ResizeNS => SDL_SYSTEM_CURSOR_NS_RESIZE,
        MouseCursor::ResizeEW => SDL_SYSTEM_CURSOR_EW_RESIZE,
        MouseCursor::ResizeNESW => SDL_SYSTEM_CURSOR_NESW_RESIZE,
        MouseCursor::ResizeNWSE => SDL_SYSTEM_CURSOR_NWSE_RESIZE,
        MouseCursor::Hand => SDL_SYSTEM_CURSOR_POINTER,
        MouseCursor::NotAllowed => SDL_SYSTEM_CURSOR_NOT_ALLOWED,
        MouseCursor::Move => SDL_SYSTEM_CURSOR_MOVE,
        MouseCursor::Wait => SDL_SYSTEM_CURSOR_WAIT,
        MouseCursor::Progress => SDL_SYSTEM_CURSOR_PROGRESS,
        _ => SDL_SYSTEM_CURSOR_DEFAULT,
    }
}

fn map_pad_button(b: u8) -> Option<GamepadButton> {
    Some(match b {
        SDL_GAMEPAD_BUTTON_SOUTH => GamepadButton::A,
        SDL_GAMEPAD_BUTTON_EAST => GamepadButton::B,
        SDL_GAMEPAD_BUTTON_WEST => GamepadButton::X,
        SDL_GAMEPAD_BUTTON_NORTH => GamepadButton::Y,
        SDL_GAMEPAD_BUTTON_BACK => GamepadButton::Back,
        SDL_GAMEPAD_BUTTON_GUIDE => GamepadButton::Guide,
        SDL_GAMEPAD_BUTTON_START => GamepadButton::Start,
        SDL_GAMEPAD_BUTTON_LEFT_STICK => GamepadButton::LeftStick,
        SDL_GAMEPAD_BUTTON_RIGHT_STICK => GamepadButton::RightStick,
        SDL_GAMEPAD_BUTTON_LEFT_SHOULDER => GamepadButton::LeftShoulder,
        SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER => GamepadButton::RightShoulder,
        SDL_GAMEPAD_BUTTON_DPAD_UP => GamepadButton::DPadUp,
        SDL_GAMEPAD_BUTTON_DPAD_DOWN => GamepadButton::DPadDown,
        SDL_GAMEPAD_BUTTON_DPAD_LEFT => GamepadButton::DPadLeft,
        SDL_GAMEPAD_BUTTON_DPAD_RIGHT => GamepadButton::DPadRight,
        _ => return None,
    })
}

fn map_pad_axis(a: u8) -> Option<GamepadAxis> {
    Some(match a {
        SDL_GAMEPAD_AXIS_LEFTX => GamepadAxis::LeftX,
        SDL_GAMEPAD_AXIS_LEFTY => GamepadAxis::LeftY,
        SDL_GAMEPAD_AXIS_RIGHTX => GamepadAxis::RightX,
        SDL_GAMEPAD_AXIS_RIGHTY => GamepadAxis::RightY,
        SDL_GAMEPAD_AXIS_LEFT_TRIGGER => GamepadAxis::LeftTrigger,
        SDL_GAMEPAD_AXIS_RIGHT_TRIGGER => GamepadAxis::RightTrigger,
        _ => return None,
    })
}

fn key_offset(base: Key, off: u32) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

fn map_key(key: SDL_Keycode) -> Key {
    // SDL3 keycodes for printables are their lowercase ASCII values.
    if (SDLK_A..=SDLK_Z).contains(&key) {
        return key_offset(Key::A, key - SDLK_A);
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
    if key == SDLK_AC_BACK {
        return Key::AppBack;
    }
    if key == SDLK_AC_FORWARD {
        return Key::AppForward;
    }
    if (SDLK_KP_1..=SDLK_KP_9).contains(&key) {
        return key_offset(Key::Kp1, key - SDLK_KP_1);
    }
    match key {
        SDLK_SPACE => Key::Space,
        SDLK_APOSTROPHE => Key::Apostrophe,
        SDLK_COMMA => Key::Comma,
        SDLK_MINUS => Key::Minus,
        SDLK_PERIOD => Key::Period,
        SDLK_SLASH => Key::Slash,
        SDLK_SEMICOLON => Key::Semicolon,
        SDLK_EQUALS => Key::Equal,
        SDLK_LEFTBRACKET => Key::LeftBracket,
        SDLK_BACKSLASH => Key::Backslash,
        SDLK_RIGHTBRACKET => Key::RightBracket,
        SDLK_GRAVE => Key::GraveAccent,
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
        SDLK_KP_0 => Key::Kp0,
        SDLK_KP_PERIOD => Key::KpDecimal,
        SDLK_KP_DIVIDE => Key::KpDivide,
        SDLK_KP_MULTIPLY => Key::KpMultiply,
        SDLK_KP_MINUS => Key::KpSubtract,
        SDLK_KP_PLUS => Key::KpAdd,
        SDLK_KP_ENTER => Key::KpEnter,
        SDLK_KP_EQUALS => Key::KpEqual,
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

impl Platform for PlatformSdl3 {
    fn init(&mut self) -> bool {
        if self.window.is_null() {
            return false;
        }
        self.shared.window.set(self.window);
        let sdl = self.shared.sdl.clone();
        let api = &sdl.api;
        // SAFETY (block): plain SDL calls.
        unsafe {
            for (c, &cursor) in self.cursors.iter_mut().zip(CURSORS.iter()) {
                *c = (api.SDL_CreateSystemCursor)(map_cursor(cursor));
            }
            self.tick_base = (api.SDL_GetPerformanceCounter)();
            self.tick_freq = (api.SDL_GetPerformanceFrequency)();
        }
        true
    }

    fn shutdown(&mut self) {
        self.viewports_installed = false;
        let sdl = self.shared.sdl.clone();
        let api = &sdl.api;
        // SAFETY (block): our cursors, gamepad and window.
        unsafe {
            for c in self.cursors.iter_mut() {
                if !c.is_null() {
                    (api.SDL_DestroyCursor)(*c);
                    *c = core::ptr::null_mut();
                }
            }
            if !self.gamepad.is_null() {
                (api.SDL_CloseGamepad)(self.gamepad);
                self.gamepad = core::ptr::null_mut();
            }
            if !self.window.is_null() {
                (api.SDL_StopTextInput)(self.window);
            }
        }
        // Rust: a later update_text_input(true) starts text input again.
        self.text_input_on = false;
    }

    /// Keeps the events gathered so far (the C++ cleared them: see the module notes).
    fn new_frame(&mut self) {}

    /// Pumps SDL's queue; the events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        let mut ev = SDL_Event::default();
        // SAFETY: SDL writes one event into `ev`.
        while unsafe { (self.api().SDL_PollEvent)(&mut ev) } {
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
            // SAFETY: our window.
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
                (api.SDL_HideCursor)();
                return;
            }
            (api.SDL_ShowCursor)();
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
            (self.api().SDL_free)(s as *mut c_void);
        }
        self.clipboard.clone()
    }
}

// ---------------------------------------------------------------------------
// AudioDeviceSdl3 — plays the VanGUI mixer through an SDL audio stream.
// SDL calls the callback on its audio thread; it mixes through the mixer
// handle, so no context is needed there.
// ---------------------------------------------------------------------------

const CHUNK_FRAMES: usize = 1024;

/// What the audio thread reads (boxed: SDL holds its address).
struct AudioShared {
    put: unsafe extern "C" fn(SdlAudioStream, *const c_void, c_int) -> bool,
    mixer: AudioMixer,
    channels: u32,
    sample_rate: u32,
    scratch: [f32; CHUNK_FRAMES * 2],
}

unsafe extern "C" fn audio_callback(user: *mut c_void, stream: SdlAudioStream, additional: c_int, _total: c_int) {
    if user.is_null() || additional <= 0 {
        return;
    }
    // SAFETY: `user` is the device's boxed state, which outlives the stream
    // (close() destroys the stream, which stops the callback, before freeing it);
    // SDL calls the callback on one thread at a time.
    let s = unsafe { &mut *(user as *mut AudioShared) };
    let frame_bytes = core::mem::size_of::<f32>() * s.channels as usize;
    let mut frames = additional as usize / frame_bytes;
    while frames > 0 {
        let chunk = frames.min(CHUNK_FRAMES) as u32;
        let n = chunk as usize * s.channels as usize;
        audio_mix_mixer(Some(&s.mixer), &mut s.scratch[..n], chunk, s.channels, s.sample_rate);
        // SAFETY: SDL copies `n` floats out of the scratch buffer.
        let _ = unsafe { (s.put)(stream, s.scratch.as_ptr() as *const c_void, (chunk as usize * frame_bytes) as c_int) };
        frames -= chunk as usize;
    }
}

/// Plays the VanGUI mixer through an SDL 3 audio stream (`VgAudioDeviceSDL3`).
pub struct AudioDeviceSdl3 {
    sdl: Rc<Sdl3>,
    stream: SdlAudioStream,
    state: Option<Box<AudioShared>>,
}

impl AudioDeviceSdl3 {
    pub fn new(sdl: Rc<Sdl3>) -> AudioDeviceSdl3 { AudioDeviceSdl3 { sdl, stream: core::ptr::null_mut(), state: None } }

    /// Opens the default playback device (float32, 1 or 2 channels, 8–192 kHz)
    /// and starts pulling from `mixer`.
    pub fn open(&mut self, mixer: AudioMixer, sample_rate: u32, channels: u32) -> bool {
        self.close();
        if channels == 0 || channels > 2 || !(8000..=192000).contains(&sample_rate) {
            return false;
        }
        let mut state = Box::new(AudioShared {
            put: self.sdl.api.SDL_PutAudioStreamData,
            mixer,
            channels,
            sample_rate,
            scratch: [0.0; CHUNK_FRAMES * 2],
        });
        let spec = SDL_AudioSpec { format: SDL_AUDIO_F32, channels: channels as c_int, freq: sample_rate as c_int };
        let user = &mut *state as *mut AudioShared as *mut c_void;
        // SAFETY: `user` stays valid while the stream exists (it is destroyed first in close()).
        let stream = unsafe { (self.sdl.api.SDL_OpenAudioDeviceStream)(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, &spec, Some(audio_callback), user) };
        if stream.is_null() {
            return false;
        }
        self.stream = stream;
        self.state = Some(state);
        // SAFETY: our stream.
        unsafe { (self.sdl.api.SDL_ResumeAudioStreamDevice)(stream) }
    }

    /// Stops the callback, then lets the mixer go.
    pub fn close(&mut self) {
        if !self.stream.is_null() {
            // SAFETY: our stream (destroying it stops the callback first).
            unsafe { (self.sdl.api.SDL_DestroyAudioStream)(self.stream) };
            self.stream = core::ptr::null_mut();
        }
        self.state = None;
    }

    pub fn is_open(&self) -> bool { !self.stream.is_null() }
}

impl Drop for AudioDeviceSdl3 {
    fn drop(&mut self) { self.close(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_like_the_cpp_backend() {
        assert_eq!(map_key(SDLK_A), Key::A);
        assert_eq!(map_key(SDLK_Z), Key::Z);
        assert_eq!(map_key(SDLK_0 + 7), Key::Num7);
        assert_eq!(map_key(SDLK_F12), Key::F12);
        assert_eq!(map_key(SDLK_F24), Key::F24);
        assert_eq!(map_key(SDLK_KP_9), Key::Kp9);
        assert_eq!(map_key(SDLK_KP_0), Key::Kp0);
        assert_eq!(map_key(SDLK_AC_FORWARD), Key::AppForward);
        assert_eq!(map_key(SDLK_APPLICATION), Key::Menu);
        assert_eq!(map_key(0x4000_0100), Key::None);
        assert_eq!(map_mods(SDL_KMOD_RCTRL | SDL_KMOD_LGUI), ModFlags::CTRL | ModFlags::SUPER);
        assert_eq!(map_pad_button(SDL_GAMEPAD_BUTTON_NORTH), Some(GamepadButton::Y));
        assert_eq!(map_pad_button(20), None);
        assert_eq!(map_pad_axis(SDL_GAMEPAD_AXIS_LEFT_TRIGGER), Some(GamepadAxis::LeftTrigger));
        assert_eq!(map_cursor(MouseCursor::Hand), SDL_SYSTEM_CURSOR_POINTER);
    }

    #[test]
    fn utf8_text_decodes_like_the_cpp_backend() {
        let mut ev = Vec::new();
        push_utf8(&mut ev, "a\u{e9}\u{20AC}\u{1F600}".as_bytes());
        push_utf8(&mut ev, &[0xC3, b'x']); // truncated sequence: U+FFFD, then go on
        let cps: Vec<u32> = ev.iter().map(|e| e.codepoint).collect();
        assert_eq!(cps, vec![b'a' as u32, 0xE9, 0x20AC, 0x1F600, 0xFFFD, b'x' as u32]);
    }
}
