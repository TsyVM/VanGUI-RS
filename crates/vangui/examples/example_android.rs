//! Android example (NativeActivity + EGL + OpenGL ES 3) — port of
//! `examples/example_android.vg`.
//!
//! Builds `libexample_android.so` (a `cdylib`; needs the NDK's linker for the
//! target, e.g. `[target.aarch64-linux-android] linker = ".../aarch64-linux-android24-clang"`):
//!
//! ```text
//! cargo build -p vangui --example example_android --target aarch64-linux-android
//! ```
//!
//! Package it as a NativeActivity APK whose manifest sets
//! `<meta-data android:name="android.app.lib_name" android:value="example_android"/>`.
//! Touch drives the UI (first finger = left button, drag scrolls). The UI is
//! scaled to the screen density.
//!
//! C++ → Rust: the C++ example links the NDK's `android_native_app_glue` (C);
//! this file carries the same protocol in Rust: `ANativeActivity_onCreate`
//! starts an app thread with an `ALooper`; the activity callbacks write
//! commands to a pipe the looper watches; window and input-queue changes wait
//! until the app thread has taken them (`APP_CMD_TERM_WINDOW` returns only once
//! the app has stopped drawing into the window). Saved instance state and the
//! activity-state handshakes are not used by the example and are not waited for.

#![cfg(target_os = "android")]
#![allow(non_snake_case)]

use core::ffi::{c_int, c_void};
use std::ffi::CString;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use vangui::platform::{Platform, Renderer};
use vangui::{Context, TextureId};
use vangui::backends::android::PlatformAndroid;
use vangui::backends::opengl3::loader::GL_COLOR_BUFFER_BIT;
use vangui::backends::opengl3::RendererOpenGl3;
use vangui::backends::sys::android::*;

extern "C" {
    fn pipe(fds: *mut c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

// android_native_app_glue.h
const LOOPER_ID_MAIN: c_int = 1;
const LOOPER_ID_INPUT: c_int = 2;
const APP_CMD_INPUT_CHANGED: i8 = 0;
const APP_CMD_INIT_WINDOW: i8 = 1;
const APP_CMD_TERM_WINDOW: i8 = 2;
const APP_CMD_GAINED_FOCUS: i8 = 6;
const APP_CMD_LOST_FOCUS: i8 = 7;
const APP_CMD_CONFIG_CHANGED: i8 = 8;
const APP_CMD_LOW_MEMORY: i8 = 9;
const APP_CMD_START: i8 = 10;
const APP_CMD_RESUME: i8 = 11;
const APP_CMD_PAUSE: i8 = 13;
const APP_CMD_STOP: i8 = 14;
const APP_CMD_DESTROY: i8 = 15;

fn log_error(text: &str) {
    let t = CString::new(text).unwrap_or_default();
    // SAFETY: NUL-terminated strings.
    unsafe { __android_log_write(ANDROID_LOG_ERROR, c"VanGUI-RS".as_ptr(), t.as_ptr()) };
}

// ---------------------------------------------------------------------------
// The native-activity glue (android_native_app_glue in Rust)
// ---------------------------------------------------------------------------

/// What the activity (main) thread and the app thread share.
struct Glue {
    activity: *mut ANativeActivity,
    msg_read: c_int,
    msg_write: c_int,
    state: Mutex<GlueState>,
    cond: Condvar,
}

// The raw pointers are only dereferenced on the thread that owns them; the
// window / queue hand-over goes through the mutex.
unsafe impl Send for Glue {}
unsafe impl Sync for Glue {}

#[derive(Default)]
struct GlueState {
    running: bool,
    destroyed: bool,
    /// `android_app::window` (as the app thread has taken it).
    window: usize,
    pending_window: usize,
    /// `android_app::inputQueue`.
    input_queue: usize,
    pending_input_queue: usize,
}

impl Glue {
    fn lock(&self) -> MutexGuard<'_, GlueState> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    fn wait<'a>(&self, g: MutexGuard<'a, GlueState>) -> MutexGuard<'a, GlueState> { self.cond.wait(g).unwrap_or_else(|e| e.into_inner()) }

    fn write_cmd(&self, cmd: i8) {
        // SAFETY: our pipe; one byte from a local.
        if unsafe { write(self.msg_write, &cmd as *const i8 as *const c_void, 1) } != 1 {
            log_error("Failure writing android_app cmd");
        }
    }
}

/// The `Glue` of an activity (its `instance`).
unsafe fn glue<'a>(activity: *mut ANativeActivity) -> &'a Glue {
    // SAFETY: `instance` is the Arc<Glue> leaked by ANativeActivity_onCreate,
    // alive until onDestroy takes it back.
    unsafe { &*((*activity).instance as *const Glue) }
}

unsafe extern "C" fn on_destroy(activity: *mut ANativeActivity) {
    // SAFETY: the activity's glue; the app thread acknowledges the destruction.
    unsafe {
        let instance = (*activity).instance as *const Glue;
        {
            let g = glue(activity);
            let mut st = g.lock();
            g.write_cmd(APP_CMD_DESTROY);
            while !st.destroyed {
                st = g.wait(st);
            }
            close(g.msg_read);
            close(g.msg_write);
        }
        drop(Arc::from_raw(instance));
        (*activity).instance = core::ptr::null_mut();
    }
}

unsafe extern "C" fn on_start(activity: *mut ANativeActivity) {
    // SAFETY: the activity's glue.
    unsafe { glue(activity).write_cmd(APP_CMD_START) };
}
unsafe extern "C" fn on_resume(activity: *mut ANativeActivity) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(APP_CMD_RESUME) };
}
unsafe extern "C" fn on_pause(activity: *mut ANativeActivity) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(APP_CMD_PAUSE) };
}
unsafe extern "C" fn on_stop(activity: *mut ANativeActivity) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(APP_CMD_STOP) };
}
unsafe extern "C" fn on_save_instance_state(_activity: *mut ANativeActivity, out_len: *mut usize) -> *mut c_void {
    // No saved state.
    // SAFETY: the system passes a valid length pointer.
    unsafe {
        if !out_len.is_null() {
            *out_len = 0;
        }
    }
    core::ptr::null_mut()
}
unsafe extern "C" fn on_configuration_changed(activity: *mut ANativeActivity) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(APP_CMD_CONFIG_CHANGED) };
}
unsafe extern "C" fn on_low_memory(activity: *mut ANativeActivity) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(APP_CMD_LOW_MEMORY) };
}
unsafe extern "C" fn on_window_focus_changed(activity: *mut ANativeActivity, focused: c_int) {
    // SAFETY: as above.
    unsafe { glue(activity).write_cmd(if focused != 0 { APP_CMD_GAINED_FOCUS } else { APP_CMD_LOST_FOCUS }) };
}

/// `android_app_set_window`: hands the window over and waits until the app thread has it.
unsafe fn set_window(activity: *mut ANativeActivity, window: *mut ANativeWindow) {
    // SAFETY: the activity's glue.
    let g = unsafe { glue(activity) };
    let mut st = g.lock();
    if st.pending_window != 0 {
        g.write_cmd(APP_CMD_TERM_WINDOW);
    }
    st.pending_window = window as usize;
    if !window.is_null() {
        g.write_cmd(APP_CMD_INIT_WINDOW);
    }
    while st.window != st.pending_window {
        st = g.wait(st);
    }
}

unsafe extern "C" fn on_native_window_created(activity: *mut ANativeActivity, window: *mut ANativeWindow) {
    // SAFETY: the system's activity and window.
    unsafe { set_window(activity, window) };
}
unsafe extern "C" fn on_native_window_destroyed(activity: *mut ANativeActivity, _window: *mut ANativeWindow) {
    // SAFETY: as above.
    unsafe { set_window(activity, core::ptr::null_mut()) };
}

/// `android_app_set_input`.
unsafe fn set_input(activity: *mut ANativeActivity, queue: *mut AInputQueue) {
    // SAFETY: the activity's glue.
    let g = unsafe { glue(activity) };
    let mut st = g.lock();
    st.pending_input_queue = queue as usize;
    g.write_cmd(APP_CMD_INPUT_CHANGED);
    while st.input_queue != st.pending_input_queue {
        st = g.wait(st);
    }
}

unsafe extern "C" fn on_input_queue_created(activity: *mut ANativeActivity, queue: *mut AInputQueue) {
    // SAFETY: the system's activity and queue.
    unsafe { set_input(activity, queue) };
}
unsafe extern "C" fn on_input_queue_destroyed(activity: *mut ANativeActivity, _queue: *mut AInputQueue) {
    // SAFETY: as above.
    unsafe { set_input(activity, core::ptr::null_mut()) };
}

/// The activity's entry point (what the glue's `ANativeActivity_onCreate` does).
///
/// # Safety
/// Called by the system with its live activity.
#[no_mangle]
pub unsafe extern "C" fn ANativeActivity_onCreate(activity: *mut ANativeActivity, _saved_state: *mut c_void, _saved_state_size: usize) {
    // SAFETY (block): the system's activity and its callback table.
    unsafe {
        let cb = &mut *(*activity).callbacks;
        cb.onDestroy = Some(on_destroy);
        cb.onStart = Some(on_start);
        cb.onResume = Some(on_resume);
        cb.onSaveInstanceState = Some(on_save_instance_state);
        cb.onPause = Some(on_pause);
        cb.onStop = Some(on_stop);
        cb.onConfigurationChanged = Some(on_configuration_changed);
        cb.onLowMemory = Some(on_low_memory);
        cb.onWindowFocusChanged = Some(on_window_focus_changed);
        cb.onNativeWindowCreated = Some(on_native_window_created);
        cb.onNativeWindowDestroyed = Some(on_native_window_destroyed);
        cb.onInputQueueCreated = Some(on_input_queue_created);
        cb.onInputQueueDestroyed = Some(on_input_queue_destroyed);

        let mut fds = [0 as c_int; 2];
        if pipe(fds.as_mut_ptr()) != 0 {
            log_error("could not create pipe");
            return;
        }
        let g = Arc::new(Glue { activity, msg_read: fds[0], msg_write: fds[1], state: Mutex::new(GlueState::default()), cond: Condvar::new() });
        (*activity).instance = Arc::into_raw(g.clone()) as *mut c_void;
        let thread_glue = g.clone();
        std::thread::spawn(move || app_thread(thread_glue));
        // Wait for the thread to start.
        let mut st = g.lock();
        while !st.running {
            st = g.wait(st);
        }
    }
}

fn app_thread(g: Arc<Glue>) {
    // SAFETY (block): NDK calls on this thread's looper and the activity's asset manager.
    unsafe {
        let config = AConfiguration_new();
        AConfiguration_fromAssetManager(config, (*g.activity).assetManager);
        let looper = ALooper_prepare(ALOOPER_PREPARE_ALLOW_NON_CALLBACKS);
        ALooper_addFd(looper, g.msg_read, LOOPER_ID_MAIN, ALOOPER_EVENT_INPUT, None, core::ptr::null_mut());
        {
            let mut st = g.lock();
            st.running = true;
            g.cond.notify_all();
        }
        let mut app = App::new(g.clone(), looper, config);
        android_main(&mut app);
        // android_app_destroy
        AConfiguration_delete(config);
        let mut st = g.lock();
        if !app.input_queue.is_null() {
            AInputQueue_detachLooper(app.input_queue);
        }
        st.destroyed = true;
        g.cond.notify_all();
    }
}

// ---------------------------------------------------------------------------
// The application (the C++ example's App)
// ---------------------------------------------------------------------------

struct App {
    glue: Arc<Glue>,
    looper: *mut ALooper,
    config: *mut AConfiguration,
    /// `android_app::window`: the window this thread draws into.
    window: *mut ANativeWindow,
    input_queue: *mut AInputQueue,
    destroy_requested: bool,
    display: EGLDisplay,
    surface: EGLSurface,
    context: EGLContext,
    platform: PlatformAndroid,
    renderer: RendererOpenGl3,
    ui: Option<Context>,
    font_tex: TextureId,
    ready: bool,
    show_demo: bool,
    counter: i32,
    slider: f32,
}

impl App {
    fn new(glue: Arc<Glue>, looper: *mut ALooper, config: *mut AConfiguration) -> App {
        let null = core::ptr::null_mut();
        App {
            glue,
            looper,
            config,
            window: null,
            input_queue: null,
            destroy_requested: false,
            display: null,
            surface: null,
            context: null,
            platform: PlatformAndroid::new(),
            renderer: RendererOpenGl3::new(),
            ui: None,
            font_tex: TextureId::NONE,
            ready: false,
            show_demo: true,
            counter: 0,
            slider: 0.5,
        }
    }
}

fn start_graphics(a: &mut App) -> bool {
    // SAFETY (block): EGL setup on this thread for the app's live window.
    unsafe {
        a.display = eglGetDisplay(core::ptr::null_mut()); // EGL_DEFAULT_DISPLAY
        if a.display.is_null() || eglInitialize(a.display, core::ptr::null_mut(), core::ptr::null_mut()) == 0 {
            return false;
        }
        let config_attrs = [EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT, EGL_SURFACE_TYPE, EGL_WINDOW_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8,
                            EGL_BLUE_SIZE, 8, EGL_NONE];
        let mut config: EGLConfig = core::ptr::null_mut();
        let mut count: EGLint = 0;
        if eglChooseConfig(a.display, config_attrs.as_ptr(), &mut config, 1, &mut count) == 0 || count < 1 {
            return false;
        }
        a.surface = eglCreateWindowSurface(a.display, config, a.window, core::ptr::null());
        let context_attrs = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
        a.context = eglCreateContext(a.display, config, core::ptr::null_mut(), context_attrs.as_ptr());
        if a.surface.is_null() || a.context.is_null() {
            return false;
        }
        if eglMakeCurrent(a.display, a.surface, a.surface, a.context) == 0 {
            return false;
        }
    }

    a.platform.window = a.window;
    a.platform.init();
    a.renderer.get_proc_address = Some(Box::new(|name: &str| {
        let c = CString::new(name).unwrap_or_default();
        // SAFETY: a NUL-terminated entry-point name.
        unsafe { eglGetProcAddress(c.as_ptr()) as *const c_void }
    }));
    a.renderer.use_es3 = true;
    if !a.renderer.init() {
        return false;
    }

    if a.ui.is_none() {
        let mut ui = Context::new();
        // Android's baseline density is 160 dpi.
        // SAFETY: the app thread's configuration.
        let density = unsafe { AConfiguration_getDensity(a.config) };
        let scale = if density > 0 { density as f32 / 160.0 } else { 1.0 };
        ui.style_mut().scale_all_sizes(scale);
        ui.style_mut().font_scale_dpi = scale;
        a.ui = Some(ui);
    }
    let Some(ui) = a.ui.as_mut() else { return false };
    if ui.font_atlas_mut().build().is_err() {
        return false;
    }
    a.font_tex = {
        let atlas = ui.font_atlas();
        a.renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
    };
    ui.font_atlas_mut().set_tex_id(a.font_tex);
    a.ready = true;
    true
}

fn stop_graphics(a: &mut App) {
    if a.ready {
        a.renderer.destroy_texture(a.font_tex);
        a.renderer.shutdown();
        a.platform.shutdown();
    }
    a.ready = false;
    // SAFETY (block): our EGL objects, each destroyed once.
    unsafe {
        if !a.display.is_null() {
            eglMakeCurrent(a.display, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
            if !a.context.is_null() {
                eglDestroyContext(a.display, a.context);
            }
            if !a.surface.is_null() {
                eglDestroySurface(a.display, a.surface);
            }
            eglTerminate(a.display);
        }
    }
    a.display = core::ptr::null_mut();
    a.surface = core::ptr::null_mut();
    a.context = core::ptr::null_mut();
}

fn draw_frame(a: &mut App) {
    if !a.ready {
        return;
    }
    let App { ui, platform, renderer, window, show_demo, counter, slider, display, surface, .. } = a;
    let Some(ui) = ui.as_mut() else { return };
    platform.window = *window;
    platform.new_frame();
    renderer.new_frame();
    ui.set_display_size(platform.display_size());
    ui.set_framebuffer_scale(platform.framebuffer_scale());
    let events = platform.poll_events().to_vec();
    platform.sync_context(ui);
    ui.feed_events(&events);
    ui.new_frame();

    ui.window("VanGUI-RS on Android", |ctx| {
        ctx.text("Hello from VanGUI-RS");
        ctx.button_then("Tap me", || *counter += 1);
        ctx.same_line();
        ctx.text(format!("Taps: {counter}"));
        ctx.slider("Slider", slider, 0.0, 1.0);
        ctx.checkbox("Show demo window", show_demo);
    });
    if *show_demo {
        ui.show_demo_window_with(Some(show_demo));
    }

    ui.render();
    let size = platform.display_size();
    if let Some(f) = renderer.functions() {
        let gl = f.gl;
        // SAFETY: GL calls on this thread's current ES 3 context.
        unsafe {
            (gl.glViewport)(0, 0, size.x as i32, size.y as i32);
            (gl.glClearColor)(0.10, 0.10, 0.12, 1.0);
            (gl.glClear)(GL_COLOR_BUFFER_BIT);
        }
    }
    renderer.render_draw_data(&ui.draw_data());
    // SAFETY: our display and surface.
    unsafe { eglSwapBuffers(*display, *surface) };
}

fn on_cmd(a: &mut App, cmd: i8) {
    match cmd {
        APP_CMD_INIT_WINDOW => {
            if !a.window.is_null() && !start_graphics(a) {
                log_error("graphics start failed");
                stop_graphics(a);
            }
        }
        APP_CMD_TERM_WINDOW => stop_graphics(a),
        _ => {}
    }
}

fn on_input(a: &mut App, event: *mut AInputEvent) -> bool {
    // SAFETY: a live event from the input queue.
    unsafe { a.platform.process_event(event) }
}

/// One command from the activity thread (the glue's `process_cmd`: pre-exec,
/// the application's handler, post-exec).
fn process_cmd(a: &mut App) {
    let mut cmd: i8 = 0;
    // SAFETY: our pipe; one byte into a local.
    if unsafe { read(a.glue.msg_read, &mut cmd as *mut i8 as *mut c_void, 1) } != 1 {
        log_error("No data on command pipe!");
        return;
    }
    let g = a.glue.clone();
    match cmd {
        APP_CMD_INPUT_CHANGED => {
            let mut st = g.lock();
            // SAFETY (block): the old queue is detached before the new one is attached to our looper.
            unsafe {
                if !a.input_queue.is_null() {
                    AInputQueue_detachLooper(a.input_queue);
                }
                a.input_queue = st.pending_input_queue as *mut AInputQueue;
                if !a.input_queue.is_null() {
                    AInputQueue_attachLooper(a.input_queue, a.looper, LOOPER_ID_INPUT, None, core::ptr::null_mut());
                }
            }
            st.input_queue = a.input_queue as usize;
            g.cond.notify_all();
        }
        APP_CMD_INIT_WINDOW => {
            let mut st = g.lock();
            a.window = st.pending_window as *mut ANativeWindow;
            st.window = st.pending_window;
            g.cond.notify_all();
        }
        APP_CMD_TERM_WINDOW => g.cond.notify_all(),
        APP_CMD_CONFIG_CHANGED => {
            // SAFETY: the app's configuration and the activity's asset manager.
            unsafe { AConfiguration_fromAssetManager(a.config, (*g.activity).assetManager) };
        }
        APP_CMD_DESTROY => a.destroy_requested = true,
        _ => {}
    }
    on_cmd(a, cmd);
    if cmd == APP_CMD_TERM_WINDOW {
        let mut st = g.lock();
        a.window = core::ptr::null_mut();
        st.window = 0;
        g.cond.notify_all();
    }
}

/// The pending input events (the glue's `process_input`).
fn process_input(a: &mut App) {
    if a.input_queue.is_null() {
        return;
    }
    let mut event: *mut AInputEvent = core::ptr::null_mut();
    // SAFETY (block): our attached input queue; each event is finished once.
    unsafe {
        while AInputQueue_getEvent(a.input_queue, &mut event) >= 0 {
            if AInputQueue_preDispatchEvent(a.input_queue, event) != 0 {
                continue;
            }
            let handled = on_input(a, event);
            AInputQueue_finishEvent(a.input_queue, event, c_int::from(handled));
        }
    }
}

/// The C++ `android_main`.
fn android_main(a: &mut App) {
    while !a.destroy_requested {
        // Block while there is no window; otherwise draw as fast as vsync allows.
        loop {
            let (mut events, mut data): (c_int, *mut c_void) = (0, core::ptr::null_mut());
            // SAFETY: this thread's looper.
            let ident = unsafe { ALooper_pollOnce(if a.ready { 0 } else { -1 }, core::ptr::null_mut(), &mut events, &mut data) };
            if ident < 0 {
                break;
            }
            match ident {
                LOOPER_ID_MAIN => process_cmd(a),
                LOOPER_ID_INPUT => process_input(a),
                _ => {}
            }
            if a.destroy_requested {
                break;
            }
        }
        draw_frame(a);
    }
    stop_graphics(a);
    a.ui = None;
}
