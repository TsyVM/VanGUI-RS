//! Allegro 5 declarations (allegro5/allegro.h + allegro_primitives.h, 5.2+):
//! the constants, structures and functions the Allegro 5 backend and its test
//! use. The libraries are opened at run time ([`Allegro5::open`]: the core and
//! the primitives addon), so a machine without Allegro makes `init()` fail
//! instead of the build. Layouts and integer constants are checked against the
//! 5.2.11 headers (`tools/check_ffi_layout.py`, which writes
//! `layout_third_party.rs`).

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use core::ffi::{c_char, c_int, c_void};
use std::rc::Rc;

use super::Library;

/// Opaque Allegro objects.
pub type AlDisplay = *mut c_void;
pub type AlBitmap = *mut c_void;
pub type AlMouseCursor = *mut c_void;
pub type AlVertexDecl = *mut c_void;
pub type AlEventSource = *mut c_void;
pub type ALLEGRO_EVENT_TYPE = u32;

// ALLEGRO_EVENT_TYPE
pub const ALLEGRO_EVENT_KEY_DOWN: u32 = 10;
pub const ALLEGRO_EVENT_KEY_CHAR: u32 = 11;
pub const ALLEGRO_EVENT_KEY_UP: u32 = 12;
pub const ALLEGRO_EVENT_MOUSE_AXES: u32 = 20;
pub const ALLEGRO_EVENT_MOUSE_BUTTON_DOWN: u32 = 21;
pub const ALLEGRO_EVENT_MOUSE_BUTTON_UP: u32 = 22;
pub const ALLEGRO_EVENT_MOUSE_LEAVE_DISPLAY: u32 = 24;
pub const ALLEGRO_EVENT_DISPLAY_RESIZE: u32 = 41;
pub const ALLEGRO_EVENT_DISPLAY_CLOSE: u32 = 42;
pub const ALLEGRO_EVENT_DISPLAY_SWITCH_IN: u32 = 45;
pub const ALLEGRO_EVENT_DISPLAY_SWITCH_OUT: u32 = 46;
pub const ALLEGRO_EVENT_TOUCH_BEGIN: u32 = 50;
pub const ALLEGRO_EVENT_TOUCH_END: u32 = 51;
pub const ALLEGRO_EVENT_TOUCH_MOVE: u32 = 52;
pub const ALLEGRO_EVENT_TOUCH_CANCEL: u32 = 53;

// Key codes
pub const ALLEGRO_KEY_A: c_int = 1;
pub const ALLEGRO_KEY_S: c_int = 19;
pub const ALLEGRO_KEY_Z: c_int = 26;
pub const ALLEGRO_KEY_0: c_int = 27;
pub const ALLEGRO_KEY_9: c_int = 36;
pub const ALLEGRO_KEY_PAD_0: c_int = 37;
pub const ALLEGRO_KEY_PAD_9: c_int = 46;
pub const ALLEGRO_KEY_F1: c_int = 47;
pub const ALLEGRO_KEY_F12: c_int = 58;
pub const ALLEGRO_KEY_ESCAPE: c_int = 59;
pub const ALLEGRO_KEY_TILDE: c_int = 60;
pub const ALLEGRO_KEY_MINUS: c_int = 61;
pub const ALLEGRO_KEY_EQUALS: c_int = 62;
pub const ALLEGRO_KEY_BACKSPACE: c_int = 63;
pub const ALLEGRO_KEY_TAB: c_int = 64;
pub const ALLEGRO_KEY_OPENBRACE: c_int = 65;
pub const ALLEGRO_KEY_CLOSEBRACE: c_int = 66;
pub const ALLEGRO_KEY_ENTER: c_int = 67;
pub const ALLEGRO_KEY_SEMICOLON: c_int = 68;
pub const ALLEGRO_KEY_QUOTE: c_int = 69;
pub const ALLEGRO_KEY_BACKSLASH: c_int = 70;
pub const ALLEGRO_KEY_COMMA: c_int = 72;
pub const ALLEGRO_KEY_FULLSTOP: c_int = 73;
pub const ALLEGRO_KEY_SLASH: c_int = 74;
pub const ALLEGRO_KEY_SPACE: c_int = 75;
pub const ALLEGRO_KEY_INSERT: c_int = 76;
pub const ALLEGRO_KEY_DELETE: c_int = 77;
pub const ALLEGRO_KEY_HOME: c_int = 78;
pub const ALLEGRO_KEY_END: c_int = 79;
pub const ALLEGRO_KEY_PGUP: c_int = 80;
pub const ALLEGRO_KEY_PGDN: c_int = 81;
pub const ALLEGRO_KEY_LEFT: c_int = 82;
pub const ALLEGRO_KEY_RIGHT: c_int = 83;
pub const ALLEGRO_KEY_UP: c_int = 84;
pub const ALLEGRO_KEY_DOWN: c_int = 85;
pub const ALLEGRO_KEY_PAD_SLASH: c_int = 86;
pub const ALLEGRO_KEY_PAD_ASTERISK: c_int = 87;
pub const ALLEGRO_KEY_PAD_MINUS: c_int = 88;
pub const ALLEGRO_KEY_PAD_PLUS: c_int = 89;
pub const ALLEGRO_KEY_PAD_DELETE: c_int = 90;
pub const ALLEGRO_KEY_PAD_ENTER: c_int = 91;
pub const ALLEGRO_KEY_PRINTSCREEN: c_int = 92;
pub const ALLEGRO_KEY_PAUSE: c_int = 93;
pub const ALLEGRO_KEY_PAD_EQUALS: c_int = 103;
pub const ALLEGRO_KEY_LSHIFT: c_int = 215;
pub const ALLEGRO_KEY_RSHIFT: c_int = 216;
pub const ALLEGRO_KEY_LCTRL: c_int = 217;
pub const ALLEGRO_KEY_RCTRL: c_int = 218;
pub const ALLEGRO_KEY_ALT: c_int = 219;
pub const ALLEGRO_KEY_ALTGR: c_int = 220;
pub const ALLEGRO_KEY_LWIN: c_int = 221;
pub const ALLEGRO_KEY_RWIN: c_int = 222;
pub const ALLEGRO_KEY_MENU: c_int = 223;
pub const ALLEGRO_KEY_SCROLLLOCK: c_int = 224;
pub const ALLEGRO_KEY_NUMLOCK: c_int = 225;
pub const ALLEGRO_KEY_CAPSLOCK: c_int = 226;
pub const ALLEGRO_KEY_MAX: usize = 227;

// ALLEGRO_SYSTEM_MOUSE_CURSOR
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_DEFAULT: c_int = 1;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_BUSY: c_int = 3;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_EDIT: c_int = 5;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_MOVE: c_int = 6;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_N: c_int = 7;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_E: c_int = 10;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_NW: c_int = 11;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_NE: c_int = 14;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_PROGRESS: c_int = 15;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_LINK: c_int = 17;
pub const ALLEGRO_SYSTEM_MOUSE_CURSOR_UNAVAILABLE: c_int = 19;

// Bitmaps, locking, blending
pub const ALLEGRO_MEMORY_BITMAP: c_int = 0x0001;
pub const ALLEGRO_MIN_LINEAR: c_int = 0x0040;
pub const ALLEGRO_MAG_LINEAR: c_int = 0x0080;
pub const ALLEGRO_VIDEO_BITMAP: c_int = 0x0400;
pub const ALLEGRO_PIXEL_FORMAT_ANY_32_WITH_ALPHA: c_int = 8;
pub const ALLEGRO_PIXEL_FORMAT_ABGR_8888_LE: c_int = 25;
pub const ALLEGRO_LOCK_READONLY: c_int = 1;
pub const ALLEGRO_LOCK_WRITEONLY: c_int = 2;
pub const ALLEGRO_ADD: c_int = 0;
pub const ALLEGRO_ONE: c_int = 1;
pub const ALLEGRO_ALPHA: c_int = 2;
pub const ALLEGRO_INVERSE_ALPHA: c_int = 3;

// Primitives addon
pub const ALLEGRO_PRIM_TRIANGLE_LIST: c_int = 3;
pub const ALLEGRO_PRIM_POSITION: c_int = 1;
pub const ALLEGRO_PRIM_COLOR_ATTR: c_int = 2;
pub const ALLEGRO_PRIM_TEX_COORD: c_int = 3;
pub const ALLEGRO_PRIM_FLOAT_2: c_int = 0;

/// `ALLEGRO_COLOR`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ALLEGRO_COLOR {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// `ALLEGRO_TRANSFORM`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ALLEGRO_TRANSFORM {
    pub m: [[f32; 4]; 4],
}

/// `ALLEGRO_LOCKED_REGION`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_LOCKED_REGION {
    pub data: *mut c_void,
    pub format: c_int,
    pub pitch: c_int,
    pub pixel_size: c_int,
}

/// `ALLEGRO_VERTEX_ELEMENT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ALLEGRO_VERTEX_ELEMENT {
    pub attribute: c_int,
    pub storage: c_int,
    pub offset: c_int,
}

/// `ALLEGRO_KEYBOARD_STATE`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_KEYBOARD_STATE {
    pub display: AlDisplay,
    pub __key_down__internal__: [u32; ALLEGRO_KEY_MAX.div_ceil(32)],
}

impl Default for ALLEGRO_KEYBOARD_STATE {
    fn default() -> Self { ALLEGRO_KEYBOARD_STATE { display: core::ptr::null_mut(), __key_down__internal__: [0; ALLEGRO_KEY_MAX.div_ceil(32)] } }
}

/// `ALLEGRO_ANY_EVENT` (the event header).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_ANY_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: AlEventSource,
    pub timestamp: f64,
}

/// `ALLEGRO_DISPLAY_EVENT`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_DISPLAY_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: AlDisplay,
    pub timestamp: f64,
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub orientation: c_int,
}

/// `ALLEGRO_KEYBOARD_EVENT`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_KEYBOARD_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: *mut c_void,
    pub timestamp: f64,
    pub display: AlDisplay,
    pub keycode: c_int,
    pub unichar: c_int,
    pub modifiers: u32,
    pub repeat: bool,
}

/// `ALLEGRO_MOUSE_EVENT`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_MOUSE_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: *mut c_void,
    pub timestamp: f64,
    pub display: AlDisplay,
    pub x: c_int,
    pub y: c_int,
    pub z: c_int,
    pub w: c_int,
    pub dx: c_int,
    pub dy: c_int,
    pub dz: c_int,
    pub dw: c_int,
    pub button: u32,
    pub pressure: f32,
}

/// `ALLEGRO_TOUCH_EVENT`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_TOUCH_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: *mut c_void,
    pub timestamp: f64,
    pub display: AlDisplay,
    pub id: c_int,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub primary: bool,
}

/// `ALLEGRO_USER_EVENT` (declared for the union's size).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ALLEGRO_USER_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub source: AlEventSource,
    pub timestamp: f64,
    pub __internal__descr: *mut c_void,
    pub data1: isize,
    pub data2: isize,
    pub data3: isize,
    pub data4: isize,
}

/// `ALLEGRO_EVENT` (the members VanGUI reads; `_padding` is the whole union).
#[repr(C)]
#[derive(Clone, Copy)]
pub union ALLEGRO_EVENT {
    pub type_: ALLEGRO_EVENT_TYPE,
    pub any: ALLEGRO_ANY_EVENT,
    pub display: ALLEGRO_DISPLAY_EVENT,
    pub keyboard: ALLEGRO_KEYBOARD_EVENT,
    pub mouse: ALLEGRO_MOUSE_EVENT,
    pub touch: ALLEGRO_TOUCH_EVENT,
    pub user: ALLEGRO_USER_EVENT,
    pub _padding: [u8; 64],
}

impl Default for ALLEGRO_EVENT {
    fn default() -> Self { ALLEGRO_EVENT { _padding: [0; 64] } }
}

crate::dyn_api! {
    /// The Allegro 5 core functions VanGUI and its test call.
    pub struct Allegro5Api: "C" {
        al_install_system: fn(c_int, Option<unsafe extern "C" fn(Option<unsafe extern "C" fn()>) -> c_int>) -> bool,
        al_uninstall_system: fn(),
        al_get_allegro_version: fn() -> u32,
        al_install_keyboard: fn() -> bool,
        al_install_mouse: fn() -> bool,
        al_create_display: fn(c_int, c_int) -> AlDisplay,
        al_destroy_display: fn(AlDisplay),
        al_get_display_width: fn(AlDisplay) -> c_int,
        al_get_display_height: fn(AlDisplay) -> c_int,
        al_acknowledge_resize: fn(AlDisplay) -> bool,
        al_flip_display: fn(),
        al_get_time: fn() -> f64,
        al_create_bitmap: fn(c_int, c_int) -> AlBitmap,
        al_destroy_bitmap: fn(AlBitmap),
        al_clone_bitmap: fn(AlBitmap) -> AlBitmap,
        al_lock_bitmap: fn(AlBitmap, c_int, c_int) -> *mut ALLEGRO_LOCKED_REGION,
        al_unlock_bitmap: fn(AlBitmap),
        al_get_bitmap_format: fn(AlBitmap) -> c_int,
        al_get_new_bitmap_flags: fn() -> c_int,
        al_get_new_bitmap_format: fn() -> c_int,
        al_set_new_bitmap_flags: fn(c_int),
        al_set_new_bitmap_format: fn(c_int),
        al_set_target_backbuffer: fn(AlDisplay),
        al_get_backbuffer: fn(AlDisplay) -> AlBitmap,
        al_clear_to_color: fn(ALLEGRO_COLOR),
        al_map_rgb: fn(u8, u8, u8) -> ALLEGRO_COLOR,
        al_map_rgba: fn(u8, u8, u8, u8) -> ALLEGRO_COLOR,
        al_create_mouse_cursor: fn(AlBitmap, c_int, c_int) -> AlMouseCursor,
        al_destroy_mouse_cursor: fn(AlMouseCursor),
        al_set_mouse_cursor: fn(AlDisplay, AlMouseCursor) -> bool,
        al_set_system_mouse_cursor: fn(AlDisplay, c_int) -> bool,
        al_set_clipboard_text: fn(AlDisplay, *const c_char) -> bool,
        al_get_clipboard_text: fn(AlDisplay) -> *mut c_char,
        al_free_with_context: fn(*mut c_void, c_int, *const c_char, *const c_char),
        al_get_keyboard_state: fn(*mut ALLEGRO_KEYBOARD_STATE),
        al_key_down: fn(*const ALLEGRO_KEYBOARD_STATE, c_int) -> bool,
        al_get_current_transform: fn() -> *const ALLEGRO_TRANSFORM,
        al_get_current_projection_transform: fn() -> *const ALLEGRO_TRANSFORM,
        al_identity_transform: fn(*mut ALLEGRO_TRANSFORM),
        al_orthographic_transform: fn(*mut ALLEGRO_TRANSFORM, f32, f32, f32, f32, f32, f32),
        al_use_transform: fn(*const ALLEGRO_TRANSFORM),
        al_use_projection_transform: fn(*const ALLEGRO_TRANSFORM),
        al_get_clipping_rectangle: fn(*mut c_int, *mut c_int, *mut c_int, *mut c_int),
        al_set_clipping_rectangle: fn(c_int, c_int, c_int, c_int),
        al_get_blender: fn(*mut c_int, *mut c_int, *mut c_int),
        al_set_blender: fn(c_int, c_int, c_int),
        al_set_separate_blender: fn(c_int, c_int, c_int, c_int, c_int, c_int),
    }
}

crate::dyn_api! {
    /// The primitives addon functions VanGUI calls.
    pub struct AllegroPrimitivesApi: "C" {
        al_init_primitives_addon: fn() -> bool,
        al_shutdown_primitives_addon: fn(),
        al_create_vertex_decl: fn(*const ALLEGRO_VERTEX_ELEMENT, c_int) -> AlVertexDecl,
        al_destroy_vertex_decl: fn(AlVertexDecl),
        al_draw_indexed_prim: fn(*const c_void, AlVertexDecl, AlBitmap, *const c_int, c_int, c_int) -> c_int,
    }
}

/// The loaded Allegro 5 core and primitives addon (shared by the backends and
/// the application, which must use the same Allegro).
pub struct Allegro5 {
    _core: Library,
    _prim: Library,
    pub api: Allegro5Api,
    pub prim: AllegroPrimitivesApi,
    /// Major, minor, revision, release of the loaded library.
    pub version: (u32, u32, u32, u32),
}

impl Allegro5 {
    /// Opens Allegro 5.2 by its usual file names; None when it is not installed.
    pub fn open() -> Option<Rc<Allegro5>> {
        let (core, prim): (&[&str], &[&str]) = if cfg!(windows) {
            (&["allegro-5.2.dll", "allegro_monolith-5.2.dll"], &["allegro_primitives-5.2.dll", "allegro_monolith-5.2.dll"])
        } else if cfg!(target_os = "macos") {
            (&["liballegro.5.2.dylib"], &["liballegro_primitives.5.2.dylib"])
        } else {
            (&["liballegro.so.5.2"], &["liballegro_primitives.so.5.2"])
        };
        Self::from_libraries(Library::open_any(core)?, Library::open_any(prim)?)
    }

    /// Uses libraries the application opened.
    pub fn from_libraries(core: Library, prim: Library) -> Option<Rc<Allegro5>> {
        let api = Allegro5Api::load(&core)?;
        let prim_api = AllegroPrimitivesApi::load(&prim)?;
        // SAFETY: al_get_allegro_version may be called before al_install_system.
        let v = unsafe { (api.al_get_allegro_version)() };
        Some(Rc::new(Allegro5 { _core: core, _prim: prim, api, prim: prim_api, version: (v >> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255) }))
    }

    /// `al_init()` (a macro in C: `al_install_system(ALLEGRO_VERSION_INT, atexit)`),
    /// with the loaded library's own version and no atexit hook.
    pub fn init(&self) -> bool {
        // SAFETY: Allegro accepts a null atexit pointer.
        unsafe { (self.api.al_install_system)((self.api.al_get_allegro_version)() as c_int, None) }
    }

    /// `al_free()` (a macro in C over `al_free_with_context`).
    ///
    /// # Safety
    /// `p` must come from Allegro's allocator (or be null).
    pub unsafe fn free(&self, p: *mut c_void) {
        // SAFETY: the caller's pointer; the context strings are static.
        unsafe { (self.api.al_free_with_context)(p, line!() as c_int, c"allegro5.rs".as_ptr(), c"free".as_ptr()) }
    }
}
