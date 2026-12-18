//! GLFW 3 declarations (GLFW/glfw3.h, 3.3 or later): the constants,
//! structures and functions the GLFW platform backend and its tests use. The
//! library is opened at run time ([`Glfw::open`]: glfw3.dll / libglfw.so.3 /
//! libglfw.3.dylib), so a machine without GLFW makes `init()` fail instead of
//! the build. Values checked against the 3.5.1 header.

use core::ffi::{c_char, c_int, c_void};
use std::rc::Rc;

use super::Library;

/// `GLFWwindow*`, `GLFWmonitor*`, `GLFWcursor*` (opaque).
pub type GlfwWindow = *mut c_void;
pub type GlfwMonitor = *mut c_void;
pub type GlfwCursor = *mut c_void;

pub const GLFW_TRUE: c_int = 1;
pub const GLFW_FALSE: c_int = 0;
pub const GLFW_RELEASE: c_int = 0;
pub const GLFW_PRESS: c_int = 1;
pub const GLFW_REPEAT: c_int = 2;

pub const GLFW_MOD_SHIFT: c_int = 0x0001;
pub const GLFW_MOD_CONTROL: c_int = 0x0002;
pub const GLFW_MOD_ALT: c_int = 0x0004;
pub const GLFW_MOD_SUPER: c_int = 0x0008;

pub const GLFW_JOYSTICK_1: c_int = 0;
pub const GLFW_JOYSTICK_LAST: c_int = 15;
pub const GLFW_GAMEPAD_AXIS_LEFT_X: usize = 0;
pub const GLFW_GAMEPAD_AXIS_LEFT_Y: usize = 1;
pub const GLFW_GAMEPAD_AXIS_RIGHT_X: usize = 2;
pub const GLFW_GAMEPAD_AXIS_RIGHT_Y: usize = 3;
pub const GLFW_GAMEPAD_AXIS_LEFT_TRIGGER: usize = 4;
pub const GLFW_GAMEPAD_AXIS_RIGHT_TRIGGER: usize = 5;

pub const GLFW_FOCUSED: c_int = 0x0002_0001;
pub const GLFW_ICONIFIED: c_int = 0x0002_0002;
pub const GLFW_RESIZABLE: c_int = 0x0002_0003;
pub const GLFW_VISIBLE: c_int = 0x0002_0004;
pub const GLFW_DECORATED: c_int = 0x0002_0005;
pub const GLFW_FLOATING: c_int = 0x0002_0007;
pub const GLFW_FOCUS_ON_SHOW: c_int = 0x0002_000C;
/// GLFW 3.4+.
pub const GLFW_MOUSE_PASSTHROUGH: c_int = 0x0002_000D;
pub const GLFW_CONTEXT_VERSION_MAJOR: c_int = 0x0002_2002;
pub const GLFW_CONTEXT_VERSION_MINOR: c_int = 0x0002_2003;
pub const GLFW_OPENGL_FORWARD_COMPAT: c_int = 0x0002_2006;
pub const GLFW_OPENGL_PROFILE: c_int = 0x0002_2008;
pub const GLFW_OPENGL_CORE_PROFILE: c_int = 0x0003_2001;

pub const GLFW_CURSOR: c_int = 0x0003_3001;
pub const GLFW_CURSOR_NORMAL: c_int = 0x0003_4001;
pub const GLFW_CURSOR_HIDDEN: c_int = 0x0003_4002;

pub const GLFW_ARROW_CURSOR: c_int = 0x0003_6001;
pub const GLFW_IBEAM_CURSOR: c_int = 0x0003_6002;
pub const GLFW_CROSSHAIR_CURSOR: c_int = 0x0003_6003;
/// `GLFW_HAND_CURSOR` before 3.4.
pub const GLFW_POINTING_HAND_CURSOR: c_int = 0x0003_6004;
/// `GLFW_HRESIZE_CURSOR` before 3.4.
pub const GLFW_RESIZE_EW_CURSOR: c_int = 0x0003_6005;
/// `GLFW_VRESIZE_CURSOR` before 3.4.
pub const GLFW_RESIZE_NS_CURSOR: c_int = 0x0003_6006;
/// GLFW 3.4+ (with the three below).
pub const GLFW_RESIZE_NWSE_CURSOR: c_int = 0x0003_6007;
pub const GLFW_RESIZE_NESW_CURSOR: c_int = 0x0003_6008;
pub const GLFW_RESIZE_ALL_CURSOR: c_int = 0x0003_6009;
pub const GLFW_NOT_ALLOWED_CURSOR: c_int = 0x0003_600A;
pub const GLFW_HRESIZE_CURSOR: c_int = GLFW_RESIZE_EW_CURSOR;
pub const GLFW_VRESIZE_CURSOR: c_int = GLFW_RESIZE_NS_CURSOR;
pub const GLFW_HAND_CURSOR: c_int = GLFW_POINTING_HAND_CURSOR;

// Keys (US layout names; printable keys are their ASCII codes).
pub const GLFW_KEY_SPACE: c_int = 32;
pub const GLFW_KEY_APOSTROPHE: c_int = 39;
pub const GLFW_KEY_COMMA: c_int = 44;
pub const GLFW_KEY_MINUS: c_int = 45;
pub const GLFW_KEY_PERIOD: c_int = 46;
pub const GLFW_KEY_SLASH: c_int = 47;
pub const GLFW_KEY_0: c_int = 48;
pub const GLFW_KEY_9: c_int = 57;
pub const GLFW_KEY_SEMICOLON: c_int = 59;
pub const GLFW_KEY_EQUAL: c_int = 61;
pub const GLFW_KEY_A: c_int = 65;
pub const GLFW_KEY_S: c_int = 83;
pub const GLFW_KEY_Z: c_int = 90;
pub const GLFW_KEY_LEFT_BRACKET: c_int = 91;
pub const GLFW_KEY_BACKSLASH: c_int = 92;
pub const GLFW_KEY_RIGHT_BRACKET: c_int = 93;
pub const GLFW_KEY_GRAVE_ACCENT: c_int = 96;
pub const GLFW_KEY_ESCAPE: c_int = 256;
pub const GLFW_KEY_ENTER: c_int = 257;
pub const GLFW_KEY_TAB: c_int = 258;
pub const GLFW_KEY_BACKSPACE: c_int = 259;
pub const GLFW_KEY_INSERT: c_int = 260;
pub const GLFW_KEY_DELETE: c_int = 261;
pub const GLFW_KEY_RIGHT: c_int = 262;
pub const GLFW_KEY_LEFT: c_int = 263;
pub const GLFW_KEY_DOWN: c_int = 264;
pub const GLFW_KEY_UP: c_int = 265;
pub const GLFW_KEY_PAGE_UP: c_int = 266;
pub const GLFW_KEY_PAGE_DOWN: c_int = 267;
pub const GLFW_KEY_HOME: c_int = 268;
pub const GLFW_KEY_END: c_int = 269;
pub const GLFW_KEY_CAPS_LOCK: c_int = 280;
pub const GLFW_KEY_SCROLL_LOCK: c_int = 281;
pub const GLFW_KEY_NUM_LOCK: c_int = 282;
pub const GLFW_KEY_PRINT_SCREEN: c_int = 283;
pub const GLFW_KEY_PAUSE: c_int = 284;
pub const GLFW_KEY_F1: c_int = 290;
pub const GLFW_KEY_F12: c_int = 301;
pub const GLFW_KEY_F13: c_int = 302;
pub const GLFW_KEY_F24: c_int = 313;
pub const GLFW_KEY_KP_0: c_int = 320;
pub const GLFW_KEY_KP_9: c_int = 329;
pub const GLFW_KEY_KP_DECIMAL: c_int = 330;
pub const GLFW_KEY_KP_DIVIDE: c_int = 331;
pub const GLFW_KEY_KP_MULTIPLY: c_int = 332;
pub const GLFW_KEY_KP_SUBTRACT: c_int = 333;
pub const GLFW_KEY_KP_ADD: c_int = 334;
pub const GLFW_KEY_KP_ENTER: c_int = 335;
pub const GLFW_KEY_KP_EQUAL: c_int = 336;
pub const GLFW_KEY_LEFT_SHIFT: c_int = 340;
pub const GLFW_KEY_LEFT_CONTROL: c_int = 341;
pub const GLFW_KEY_LEFT_ALT: c_int = 342;
pub const GLFW_KEY_LEFT_SUPER: c_int = 343;
pub const GLFW_KEY_RIGHT_SHIFT: c_int = 344;
pub const GLFW_KEY_RIGHT_CONTROL: c_int = 345;
pub const GLFW_KEY_RIGHT_ALT: c_int = 346;
pub const GLFW_KEY_RIGHT_SUPER: c_int = 347;
pub const GLFW_KEY_MENU: c_int = 348;

pub const GLFW_MOUSE_BUTTON_LEFT: c_int = 0;

/// `GLFWvidmode`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GLFWvidmode {
    pub width: c_int,
    pub height: c_int,
    pub redBits: c_int,
    pub greenBits: c_int,
    pub blueBits: c_int,
    pub refreshRate: c_int,
}

/// `GLFWgamepadstate`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GLFWgamepadstate {
    pub buttons: [u8; 15],
    pub axes: [f32; 6],
}

pub type GLFWerrorfun = Option<unsafe extern "C" fn(c_int, *const c_char)>;
pub type GLFWmousebuttonfun = Option<unsafe extern "C" fn(GlfwWindow, c_int, c_int, c_int)>;
pub type GLFWcursorposfun = Option<unsafe extern "C" fn(GlfwWindow, f64, f64)>;
pub type GLFWscrollfun = Option<unsafe extern "C" fn(GlfwWindow, f64, f64)>;
pub type GLFWkeyfun = Option<unsafe extern "C" fn(GlfwWindow, c_int, c_int, c_int, c_int)>;
pub type GLFWcharfun = Option<unsafe extern "C" fn(GlfwWindow, u32)>;
pub type GLFWwindowfocusfun = Option<unsafe extern "C" fn(GlfwWindow, c_int)>;
pub type GLFWwindowsizefun = Option<unsafe extern "C" fn(GlfwWindow, c_int, c_int)>;
pub type GLFWwindowposfun = Option<unsafe extern "C" fn(GlfwWindow, c_int, c_int)>;
pub type GLFWcursorenterfun = Option<unsafe extern "C" fn(GlfwWindow, c_int)>;
pub type GLFWwindowclosefun = Option<unsafe extern "C" fn(GlfwWindow)>;

crate::dyn_api! {
    /// The GLFW functions VanGUI and its tests call (all GLFW 3.3+).
    pub struct GlfwApi: "C" {
        glfwInit: fn() -> c_int,
        glfwTerminate: fn(),
        glfwGetVersion: fn(*mut c_int, *mut c_int, *mut c_int),
        glfwGetVersionString: fn() -> *const c_char,
        glfwSetErrorCallback: fn(GLFWerrorfun) -> GLFWerrorfun,
        glfwWindowHint: fn(c_int, c_int),
        glfwDefaultWindowHints: fn(),
        glfwCreateWindow: fn(c_int, c_int, *const c_char, GlfwMonitor, GlfwWindow) -> GlfwWindow,
        glfwDestroyWindow: fn(GlfwWindow),
        glfwWindowShouldClose: fn(GlfwWindow) -> c_int,
        glfwSetWindowShouldClose: fn(GlfwWindow, c_int),
        glfwSetWindowTitle: fn(GlfwWindow, *const c_char),
        glfwGetWindowPos: fn(GlfwWindow, *mut c_int, *mut c_int),
        glfwSetWindowPos: fn(GlfwWindow, c_int, c_int),
        glfwGetWindowSize: fn(GlfwWindow, *mut c_int, *mut c_int),
        glfwSetWindowSize: fn(GlfwWindow, c_int, c_int),
        glfwGetFramebufferSize: fn(GlfwWindow, *mut c_int, *mut c_int),
        glfwSetWindowOpacity: fn(GlfwWindow, f32),
        glfwShowWindow: fn(GlfwWindow),
        glfwFocusWindow: fn(GlfwWindow),
        glfwGetWindowAttrib: fn(GlfwWindow, c_int) -> c_int,
        glfwSetWindowAttrib: fn(GlfwWindow, c_int, c_int),
        glfwSetWindowUserPointer: fn(GlfwWindow, *mut c_void),
        glfwGetWindowUserPointer: fn(GlfwWindow) -> *mut c_void,
        glfwSetWindowPosCallback: fn(GlfwWindow, GLFWwindowposfun) -> GLFWwindowposfun,
        glfwSetWindowSizeCallback: fn(GlfwWindow, GLFWwindowsizefun) -> GLFWwindowsizefun,
        glfwSetWindowCloseCallback: fn(GlfwWindow, GLFWwindowclosefun) -> GLFWwindowclosefun,
        glfwSetWindowFocusCallback: fn(GlfwWindow, GLFWwindowfocusfun) -> GLFWwindowfocusfun,
        glfwPollEvents: fn(),
        glfwWaitEventsTimeout: fn(f64),
        glfwSetInputMode: fn(GlfwWindow, c_int, c_int),
        glfwSetCursorPos: fn(GlfwWindow, f64, f64),
        glfwCreateStandardCursor: fn(c_int) -> GlfwCursor,
        glfwDestroyCursor: fn(GlfwCursor),
        glfwSetCursor: fn(GlfwWindow, GlfwCursor),
        glfwSetKeyCallback: fn(GlfwWindow, GLFWkeyfun) -> GLFWkeyfun,
        glfwSetCharCallback: fn(GlfwWindow, GLFWcharfun) -> GLFWcharfun,
        glfwSetMouseButtonCallback: fn(GlfwWindow, GLFWmousebuttonfun) -> GLFWmousebuttonfun,
        glfwSetCursorPosCallback: fn(GlfwWindow, GLFWcursorposfun) -> GLFWcursorposfun,
        glfwSetCursorEnterCallback: fn(GlfwWindow, GLFWcursorenterfun) -> GLFWcursorenterfun,
        glfwSetScrollCallback: fn(GlfwWindow, GLFWscrollfun) -> GLFWscrollfun,
        glfwJoystickIsGamepad: fn(c_int) -> c_int,
        glfwGetGamepadState: fn(c_int, *mut GLFWgamepadstate) -> c_int,
        glfwSetClipboardString: fn(GlfwWindow, *const c_char),
        glfwGetClipboardString: fn(GlfwWindow) -> *const c_char,
        glfwGetTime: fn() -> f64,
        glfwMakeContextCurrent: fn(GlfwWindow),
        glfwGetCurrentContext: fn() -> GlfwWindow,
        glfwSwapBuffers: fn(GlfwWindow),
        glfwSwapInterval: fn(c_int),
        glfwGetProcAddress: fn(*const c_char) -> *const c_void,
        glfwGetMonitors: fn(*mut c_int) -> *mut GlfwMonitor,
        glfwGetMonitorPos: fn(GlfwMonitor, *mut c_int, *mut c_int),
        glfwGetMonitorWorkarea: fn(GlfwMonitor, *mut c_int, *mut c_int, *mut c_int, *mut c_int),
        glfwGetMonitorContentScale: fn(GlfwMonitor, *mut f32, *mut f32),
        glfwGetVideoMode: fn(GlfwMonitor) -> *const GLFWvidmode,
    }
}

/// The loaded GLFW library: shared by the platform backend and the
/// application (both must use the same GLFW, which owns the windows).
pub struct Glfw {
    _lib: Library,
    pub api: GlfwApi,
    /// Major, minor, revision of the loaded library.
    pub version: (i32, i32, i32),
}

impl Glfw {
    /// Opens GLFW by its usual file names; None when it is not installed
    /// (or older than 3.3: an entry point is missing).
    pub fn open() -> Option<Rc<Glfw>> {
        let names: &[&str] = if cfg!(windows) {
            &["glfw3.dll", "glfw.dll"]
        } else if cfg!(target_os = "macos") {
            &["libglfw.3.dylib", "libglfw.dylib"]
        } else {
            &["libglfw.so.3", "libglfw.so"]
        };
        Self::from_library(Library::open_any(names)?)
    }

    /// Uses a library the application opened (another path or name).
    pub fn from_library(lib: Library) -> Option<Rc<Glfw>> {
        let api = GlfwApi::load(&lib)?;
        let (mut major, mut minor, mut rev) = (0, 0, 0);
        // SAFETY: glfwGetVersion may be called before glfwInit.
        unsafe { (api.glfwGetVersion)(&mut major, &mut minor, &mut rev) };
        Some(Rc::new(Glfw { _lib: lib, api, version: (major, minor, rev) }))
    }

    /// True for GLFW 3.4 or later (the newer cursor shapes and mouse passthrough).
    pub fn is_3_4_or_later(&self) -> bool { self.version >= (3, 4, 0) }

    /// `glfwGetProcAddress` for the current context (an OpenGL renderer's loader).
    pub fn get_proc_address(&self, name: &str) -> *const c_void {
        let Ok(c) = std::ffi::CString::new(name) else { return core::ptr::null() };
        // SAFETY: a NUL-terminated name; GLFW returns null without a current context.
        unsafe { (self.api.glfwGetProcAddress)(c.as_ptr()) }
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod layout_tests {
    use core::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn glfw_layouts_match_glfw3_h() {
        assert_eq!(size_of::<GLFWvidmode>(), 24);
        assert_eq!(size_of::<GLFWgamepadstate>(), 40);
        assert_eq!(offset_of!(GLFWgamepadstate, axes), 16);
    }
}
