//! GLUT / freeglut declarations (GL/freeglut_std.h, GL/freeglut_ext.h): what
//! the GLUT platform backend and its test use. The library is opened at run
//! time ([`Glut::open`]: freeglut.dll / libglut.so.3 / the macOS GLUT
//! framework); the freeglut extensions (wheel, entry, `glutMainLoopEvent`,
//! `glutGetProcAddress`) are optional, so classic GLUT loads too. Functions
//! are FGAPIENTRY (`__stdcall` on 32-bit Windows: "system"); callbacks are
//! plain C. Values checked against the freeglut 3.8.0 headers.

use core::ffi::{c_char, c_int, c_uint, c_void};
use std::rc::Rc;

use super::Library;

pub const GLUT_RGBA: c_uint = 0x0000;
pub const GLUT_DOUBLE: c_uint = 0x0002;

pub const GLUT_WINDOW_WIDTH: c_uint = 0x0066;
pub const GLUT_WINDOW_HEIGHT: c_uint = 0x0067;
pub const GLUT_ELAPSED_TIME: c_uint = 0x02BC;
/// freeglut extension.
pub const GLUT_VERSION: c_uint = 0x01FC;

pub const GLUT_LEFT_BUTTON: c_int = 0x0000;
pub const GLUT_MIDDLE_BUTTON: c_int = 0x0001;
pub const GLUT_RIGHT_BUTTON: c_int = 0x0002;
pub const GLUT_DOWN: c_int = 0x0000;
pub const GLUT_UP: c_int = 0x0001;
pub const GLUT_LEFT: c_int = 0x0000;
pub const GLUT_ENTERED: c_int = 0x0001;

pub const GLUT_ACTIVE_SHIFT: c_int = 0x0001;
pub const GLUT_ACTIVE_CTRL: c_int = 0x0002;
pub const GLUT_ACTIVE_ALT: c_int = 0x0004;

pub const GLUT_KEY_F1: c_int = 0x0001;
pub const GLUT_KEY_F12: c_int = 0x000C;
pub const GLUT_KEY_LEFT: c_int = 0x0064;
pub const GLUT_KEY_UP: c_int = 0x0065;
pub const GLUT_KEY_RIGHT: c_int = 0x0066;
pub const GLUT_KEY_DOWN: c_int = 0x0067;
pub const GLUT_KEY_PAGE_UP: c_int = 0x0068;
pub const GLUT_KEY_PAGE_DOWN: c_int = 0x0069;
pub const GLUT_KEY_HOME: c_int = 0x006A;
pub const GLUT_KEY_END: c_int = 0x006B;
pub const GLUT_KEY_INSERT: c_int = 0x006C;
// freeglut extensions
pub const GLUT_KEY_NUM_LOCK: c_int = 0x006D;
pub const GLUT_KEY_SHIFT_L: c_int = 0x0070;
pub const GLUT_KEY_SHIFT_R: c_int = 0x0071;
pub const GLUT_KEY_CTRL_L: c_int = 0x0072;
pub const GLUT_KEY_CTRL_R: c_int = 0x0073;
pub const GLUT_KEY_ALT_L: c_int = 0x0074;
pub const GLUT_KEY_ALT_R: c_int = 0x0075;

pub const GLUT_CURSOR_INFO: c_int = 0x0002;
pub const GLUT_CURSOR_DESTROY: c_int = 0x0003;
pub const GLUT_CURSOR_LEFT_ARROW: c_int = 0x0001;
pub const GLUT_CURSOR_WAIT: c_int = 0x0007;
pub const GLUT_CURSOR_TEXT: c_int = 0x0008;
pub const GLUT_CURSOR_CROSSHAIR: c_int = 0x0009;
pub const GLUT_CURSOR_UP_DOWN: c_int = 0x000A;
pub const GLUT_CURSOR_LEFT_RIGHT: c_int = 0x000B;
pub const GLUT_CURSOR_BOTTOM_RIGHT_CORNER: c_int = 0x0012;
pub const GLUT_CURSOR_BOTTOM_LEFT_CORNER: c_int = 0x0013;
pub const GLUT_CURSOR_NONE: c_int = 0x0065;

pub type GlutVoidFn = Option<unsafe extern "C" fn()>;
pub type GlutIntIntFn = Option<unsafe extern "C" fn(c_int, c_int)>;
pub type GlutIntFn = Option<unsafe extern "C" fn(c_int)>;
pub type GlutMouseFn = Option<unsafe extern "C" fn(c_int, c_int, c_int, c_int)>;
pub type GlutKeyFn = Option<unsafe extern "C" fn(u8, c_int, c_int)>;
pub type GlutSpecialFn = Option<unsafe extern "C" fn(c_int, c_int, c_int)>;

crate::dyn_api! {
    /// The GLUT functions every GLUT has.
    pub struct GlutApi: "system" {
        glutInit: fn(*mut c_int, *mut *mut c_char),
        glutInitDisplayMode: fn(c_uint),
        glutInitWindowSize: fn(c_int, c_int),
        glutCreateWindow: fn(*const c_char) -> c_int,
        glutDestroyWindow: fn(c_int),
        glutDisplayFunc: fn(GlutVoidFn),
        glutReshapeFunc: fn(GlutIntIntFn),
        glutMotionFunc: fn(GlutIntIntFn),
        glutPassiveMotionFunc: fn(GlutIntIntFn),
        glutMouseFunc: fn(GlutMouseFn),
        glutKeyboardFunc: fn(GlutKeyFn),
        glutKeyboardUpFunc: fn(GlutKeyFn),
        glutSpecialFunc: fn(GlutSpecialFn),
        glutSpecialUpFunc: fn(GlutSpecialFn),
        glutGet: fn(c_uint) -> c_int,
        glutSetCursor: fn(c_int),
        glutGetModifiers: fn() -> c_int,
        glutSwapBuffers: fn(),
    }
}

/// freeglut extensions (None on classic GLUT).
#[derive(Clone, Copy)]
pub struct GlutExt {
    pub glutMouseWheelFunc: Option<unsafe extern "system" fn(GlutMouseFn)>,
    pub glutEntryFunc: Option<unsafe extern "system" fn(GlutIntFn)>,
    pub glutMainLoopEvent: Option<unsafe extern "system" fn()>,
    pub glutGetProcAddress: Option<unsafe extern "system" fn(*const c_char) -> *const c_void>,
}

/// The loaded GLUT library (one per process: GLUT state is global).
pub struct Glut {
    lib: Library,
    pub api: GlutApi,
    pub ext: GlutExt,
}

impl Glut {
    /// Opens freeglut / GLUT by its usual file names; None when it is not installed.
    pub fn open() -> Option<Rc<Glut>> {
        let names: &[&str] = if cfg!(windows) {
            &["freeglut.dll", "glut32.dll"]
        } else if cfg!(target_os = "macos") {
            &["/System/Library/Frameworks/GLUT.framework/GLUT", "libglut.3.dylib"]
        } else {
            &["libglut.so.3", "libglut.so"]
        };
        Self::from_library(Library::open_any(names)?)
    }

    /// Uses a library the application opened (another path or name).
    pub fn from_library(lib: Library) -> Option<Rc<Glut>> {
        let api = GlutApi::load(&lib)?;
        // SAFETY: each symbol, when present, has the freeglut_ext.h signature.
        let ext = unsafe {
            GlutExt {
                glutMouseWheelFunc: lib.get("glutMouseWheelFunc"),
                glutEntryFunc: lib.get("glutEntryFunc"),
                glutMainLoopEvent: lib.get("glutMainLoopEvent"),
                glutGetProcAddress: lib.get("glutGetProcAddress"),
            }
        };
        Some(Rc::new(Glut { lib, api, ext }))
    }

    /// True for freeglut (it has the extensions VanGUI uses).
    pub fn is_freeglut(&self) -> bool { self.ext.glutMainLoopEvent.is_some() }

    /// The library handle (for symbols beyond these tables).
    pub fn library(&self) -> &Library { &self.lib }
}
