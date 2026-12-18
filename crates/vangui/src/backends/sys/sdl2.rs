//! SDL 2 declarations (SDL.h, 2.26 or later): the constants, structures and
//! functions the SDL2 platform backend, the SDL_Renderer 2 backend and their
//! tests use. The library is opened at run time ([`Sdl2::open`]: SDL2.dll /
//! libSDL2-2.0.so.0 / libSDL2-2.0.0.dylib), so a machine without SDL 2 makes
//! `init()` fail instead of the build. Layouts and integer constants are
//! checked against the 2.32.10 headers (`tools/check_ffi_layout.py`, which
//! writes `layout_third_party.rs`).

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use core::ffi::{c_char, c_int, c_void, CStr};
use std::rc::Rc;

use super::Library;

/// `SDL_Window*`, `SDL_Renderer*`, `SDL_Texture*`, `SDL_Cursor*`,
/// `SDL_GameController*`, `SDL_Joystick*` (opaque).
pub type SdlWindow = *mut c_void;
pub type SdlRenderer = *mut c_void;
pub type SdlTexture = *mut c_void;
pub type SdlCursor = *mut c_void;
pub type SdlGameController = *mut c_void;
pub type SdlJoystick = *mut c_void;
pub type SDL_GLContext = *mut c_void;
pub type SDL_JoystickID = i32;
/// `SDL_bool` (an int-sized enum: SDL_FALSE / SDL_TRUE).
pub type SDL_bool = c_int;
pub type SDL_Keycode = i32;
/// `SDL_Scancode` (an int-sized enum).
pub type SDL_Scancode = c_int;

pub const SDL_FALSE: c_int = 0;
pub const SDL_TRUE: c_int = 1;
pub const SDL_DISABLE: c_int = 0;
pub const SDL_ENABLE: c_int = 1;
pub const SDL_RELEASED: u8 = 0;
pub const SDL_PRESSED: u8 = 1;

pub const SDL_INIT_TIMER: u32 = 0x0000_0001;
pub const SDL_INIT_VIDEO: u32 = 0x0000_0020;
pub const SDL_INIT_JOYSTICK: u32 = 0x0000_0200;
pub const SDL_INIT_GAMECONTROLLER: u32 = 0x0000_2000;
pub const SDL_INIT_EVENTS: u32 = 0x0000_4000;

// SDL_EventType
pub const SDL_QUIT: u32 = 0x100;
pub const SDL_WINDOWEVENT: u32 = 0x200;
pub const SDL_KEYDOWN: u32 = 0x300;
pub const SDL_KEYUP: u32 = 0x301;
pub const SDL_TEXTINPUT: u32 = 0x303;
pub const SDL_MOUSEMOTION: u32 = 0x400;
pub const SDL_MOUSEBUTTONDOWN: u32 = 0x401;
pub const SDL_MOUSEBUTTONUP: u32 = 0x402;
pub const SDL_MOUSEWHEEL: u32 = 0x403;
pub const SDL_CONTROLLERAXISMOTION: u32 = 0x650;
pub const SDL_CONTROLLERBUTTONDOWN: u32 = 0x651;
pub const SDL_CONTROLLERBUTTONUP: u32 = 0x652;
pub const SDL_CONTROLLERDEVICEADDED: u32 = 0x653;
pub const SDL_CONTROLLERDEVICEREMOVED: u32 = 0x654;

// SDL_WindowEventID (SDL_WindowEvent::event)
pub const SDL_WINDOWEVENT_SHOWN: u8 = 1;
pub const SDL_WINDOWEVENT_HIDDEN: u8 = 2;
pub const SDL_WINDOWEVENT_EXPOSED: u8 = 3;
pub const SDL_WINDOWEVENT_MOVED: u8 = 4;
pub const SDL_WINDOWEVENT_RESIZED: u8 = 5;
pub const SDL_WINDOWEVENT_SIZE_CHANGED: u8 = 6;
pub const SDL_WINDOWEVENT_ENTER: u8 = 10;
pub const SDL_WINDOWEVENT_LEAVE: u8 = 11;
pub const SDL_WINDOWEVENT_FOCUS_GAINED: u8 = 12;
pub const SDL_WINDOWEVENT_FOCUS_LOST: u8 = 13;
pub const SDL_WINDOWEVENT_CLOSE: u8 = 14;

pub const SDL_TOUCH_MOUSEID: u32 = 0xFFFF_FFFF;
pub const SDL_BUTTON_LEFT: u8 = 1;
pub const SDL_BUTTON_MIDDLE: u8 = 2;
pub const SDL_BUTTON_RIGHT: u8 = 3;
pub const SDL_BUTTON_X1: u8 = 4;
pub const SDL_BUTTON_X2: u8 = 5;
pub const SDL_MOUSEWHEEL_NORMAL: u32 = 0;
pub const SDL_MOUSEWHEEL_FLIPPED: u32 = 1;
pub const SDL_TEXTINPUTEVENT_TEXT_SIZE: usize = 32;

// SDL_WindowFlags
pub const SDL_WINDOW_OPENGL: u32 = 0x0000_0002;
pub const SDL_WINDOW_SHOWN: u32 = 0x0000_0004;
pub const SDL_WINDOW_HIDDEN: u32 = 0x0000_0008;
pub const SDL_WINDOW_BORDERLESS: u32 = 0x0000_0010;
pub const SDL_WINDOW_RESIZABLE: u32 = 0x0000_0020;
pub const SDL_WINDOW_MINIMIZED: u32 = 0x0000_0040;
pub const SDL_WINDOW_INPUT_FOCUS: u32 = 0x0000_0200;
pub const SDL_WINDOW_ALLOW_HIGHDPI: u32 = 0x0000_2000;
pub const SDL_WINDOW_ALWAYS_ON_TOP: u32 = 0x0000_8000;
pub const SDL_WINDOW_SKIP_TASKBAR: u32 = 0x0001_0000;
pub const SDL_WINDOWPOS_UNDEFINED: c_int = 0x1FFF_0000;

// SDL_GLattr / SDL_GLprofile
pub const SDL_GL_DOUBLEBUFFER: c_int = 5;
pub const SDL_GL_CONTEXT_MAJOR_VERSION: c_int = 17;
pub const SDL_GL_CONTEXT_MINOR_VERSION: c_int = 18;
pub const SDL_GL_CONTEXT_PROFILE_MASK: c_int = 21;
pub const SDL_GL_SHARE_WITH_CURRENT_CONTEXT: c_int = 22;
pub const SDL_GL_CONTEXT_PROFILE_CORE: c_int = 0x0001;

// SDL_SystemCursor
pub const SDL_SYSTEM_CURSOR_ARROW: c_int = 0;
pub const SDL_SYSTEM_CURSOR_IBEAM: c_int = 1;
pub const SDL_SYSTEM_CURSOR_WAIT: c_int = 2;
pub const SDL_SYSTEM_CURSOR_CROSSHAIR: c_int = 3;
pub const SDL_SYSTEM_CURSOR_WAITARROW: c_int = 4;
pub const SDL_SYSTEM_CURSOR_SIZENWSE: c_int = 5;
pub const SDL_SYSTEM_CURSOR_SIZENESW: c_int = 6;
pub const SDL_SYSTEM_CURSOR_SIZEWE: c_int = 7;
pub const SDL_SYSTEM_CURSOR_SIZENS: c_int = 8;
pub const SDL_SYSTEM_CURSOR_SIZEALL: c_int = 9;
pub const SDL_SYSTEM_CURSOR_NO: c_int = 10;
pub const SDL_SYSTEM_CURSOR_HAND: c_int = 11;

// SDL_GameControllerButton / SDL_GameControllerAxis
pub const SDL_CONTROLLER_BUTTON_A: u8 = 0;
pub const SDL_CONTROLLER_BUTTON_B: u8 = 1;
pub const SDL_CONTROLLER_BUTTON_X: u8 = 2;
pub const SDL_CONTROLLER_BUTTON_Y: u8 = 3;
pub const SDL_CONTROLLER_BUTTON_BACK: u8 = 4;
pub const SDL_CONTROLLER_BUTTON_GUIDE: u8 = 5;
pub const SDL_CONTROLLER_BUTTON_START: u8 = 6;
pub const SDL_CONTROLLER_BUTTON_LEFTSTICK: u8 = 7;
pub const SDL_CONTROLLER_BUTTON_RIGHTSTICK: u8 = 8;
pub const SDL_CONTROLLER_BUTTON_LEFTSHOULDER: u8 = 9;
pub const SDL_CONTROLLER_BUTTON_RIGHTSHOULDER: u8 = 10;
pub const SDL_CONTROLLER_BUTTON_DPAD_UP: u8 = 11;
pub const SDL_CONTROLLER_BUTTON_DPAD_DOWN: u8 = 12;
pub const SDL_CONTROLLER_BUTTON_DPAD_LEFT: u8 = 13;
pub const SDL_CONTROLLER_BUTTON_DPAD_RIGHT: u8 = 14;
pub const SDL_CONTROLLER_AXIS_LEFTX: u8 = 0;
pub const SDL_CONTROLLER_AXIS_LEFTY: u8 = 1;
pub const SDL_CONTROLLER_AXIS_RIGHTX: u8 = 2;
pub const SDL_CONTROLLER_AXIS_RIGHTY: u8 = 3;
pub const SDL_CONTROLLER_AXIS_TRIGGERLEFT: u8 = 4;
pub const SDL_CONTROLLER_AXIS_TRIGGERRIGHT: u8 = 5;

// SDL_Keymod (SDL_Keysym::mod)
pub const KMOD_NONE: u16 = 0x0000;
pub const KMOD_LSHIFT: u16 = 0x0001;
pub const KMOD_RSHIFT: u16 = 0x0002;
pub const KMOD_LCTRL: u16 = 0x0040;
pub const KMOD_RCTRL: u16 = 0x0080;
pub const KMOD_LALT: u16 = 0x0100;
pub const KMOD_RALT: u16 = 0x0200;
pub const KMOD_LGUI: u16 = 0x0400;
pub const KMOD_RGUI: u16 = 0x0800;
pub const KMOD_SHIFT: u16 = 0x0003;
pub const KMOD_CTRL: u16 = 0x00C0;
pub const KMOD_ALT: u16 = 0x0300;
pub const KMOD_GUI: u16 = 0x0C00;

// SDL_Scancode (the ones the key map reads)
pub const SDL_SCANCODE_A: SDL_Scancode = 4;
pub const SDL_SCANCODE_BACKSPACE: SDL_Scancode = 42;
pub const SDL_SCANCODE_MINUS: SDL_Scancode = 45;
pub const SDL_SCANCODE_EQUALS: SDL_Scancode = 46;
pub const SDL_SCANCODE_LEFTBRACKET: SDL_Scancode = 47;
pub const SDL_SCANCODE_RIGHTBRACKET: SDL_Scancode = 48;
pub const SDL_SCANCODE_BACKSLASH: SDL_Scancode = 49;
pub const SDL_SCANCODE_SEMICOLON: SDL_Scancode = 51;
pub const SDL_SCANCODE_APOSTROPHE: SDL_Scancode = 52;
pub const SDL_SCANCODE_GRAVE: SDL_Scancode = 53;
pub const SDL_SCANCODE_COMMA: SDL_Scancode = 54;
pub const SDL_SCANCODE_PERIOD: SDL_Scancode = 55;
pub const SDL_SCANCODE_SLASH: SDL_Scancode = 56;
pub const SDL_SCANCODE_KP_DIVIDE: SDL_Scancode = 84;
pub const SDL_SCANCODE_KP_MULTIPLY: SDL_Scancode = 85;
pub const SDL_SCANCODE_KP_MINUS: SDL_Scancode = 86;
pub const SDL_SCANCODE_KP_PLUS: SDL_Scancode = 87;
pub const SDL_SCANCODE_KP_ENTER: SDL_Scancode = 88;
pub const SDL_SCANCODE_KP_1: SDL_Scancode = 89;
pub const SDL_SCANCODE_KP_2: SDL_Scancode = 90;
pub const SDL_SCANCODE_KP_3: SDL_Scancode = 91;
pub const SDL_SCANCODE_KP_4: SDL_Scancode = 92;
pub const SDL_SCANCODE_KP_5: SDL_Scancode = 93;
pub const SDL_SCANCODE_KP_6: SDL_Scancode = 94;
pub const SDL_SCANCODE_KP_7: SDL_Scancode = 95;
pub const SDL_SCANCODE_KP_8: SDL_Scancode = 96;
pub const SDL_SCANCODE_KP_9: SDL_Scancode = 97;
pub const SDL_SCANCODE_KP_0: SDL_Scancode = 98;
pub const SDL_SCANCODE_KP_PERIOD: SDL_Scancode = 99;
pub const SDL_SCANCODE_KP_EQUALS: SDL_Scancode = 103;

// SDL_KeyCode
pub const SDLK_BACKSPACE: SDL_Keycode = 8;
pub const SDLK_TAB: SDL_Keycode = 9;
pub const SDLK_RETURN: SDL_Keycode = 13;
pub const SDLK_ESCAPE: SDL_Keycode = 27;
pub const SDLK_SPACE: SDL_Keycode = 32;
pub const SDLK_0: SDL_Keycode = 48;
pub const SDLK_9: SDL_Keycode = 57;
pub const SDLK_a: SDL_Keycode = 97;
pub const SDLK_z: SDL_Keycode = 122;
pub const SDLK_DELETE: SDL_Keycode = 127;
pub const SDLK_CAPSLOCK: SDL_Keycode = 0x4000_0039;
pub const SDLK_F1: SDL_Keycode = 0x4000_003A;
pub const SDLK_F12: SDL_Keycode = 0x4000_0045;
pub const SDLK_PRINTSCREEN: SDL_Keycode = 0x4000_0046;
pub const SDLK_SCROLLLOCK: SDL_Keycode = 0x4000_0047;
pub const SDLK_PAUSE: SDL_Keycode = 0x4000_0048;
pub const SDLK_INSERT: SDL_Keycode = 0x4000_0049;
pub const SDLK_HOME: SDL_Keycode = 0x4000_004A;
pub const SDLK_PAGEUP: SDL_Keycode = 0x4000_004B;
pub const SDLK_END: SDL_Keycode = 0x4000_004D;
pub const SDLK_PAGEDOWN: SDL_Keycode = 0x4000_004E;
pub const SDLK_RIGHT: SDL_Keycode = 0x4000_004F;
pub const SDLK_LEFT: SDL_Keycode = 0x4000_0050;
pub const SDLK_DOWN: SDL_Keycode = 0x4000_0051;
pub const SDLK_UP: SDL_Keycode = 0x4000_0052;
pub const SDLK_NUMLOCKCLEAR: SDL_Keycode = 0x4000_0053;
pub const SDLK_APPLICATION: SDL_Keycode = 0x4000_0065;
pub const SDLK_F13: SDL_Keycode = 0x4000_0068;
pub const SDLK_F24: SDL_Keycode = 0x4000_0073;
pub const SDLK_LCTRL: SDL_Keycode = 0x4000_00E0;
pub const SDLK_LSHIFT: SDL_Keycode = 0x4000_00E1;
pub const SDLK_LALT: SDL_Keycode = 0x4000_00E2;
pub const SDLK_LGUI: SDL_Keycode = 0x4000_00E3;
pub const SDLK_RCTRL: SDL_Keycode = 0x4000_00E4;
pub const SDLK_RSHIFT: SDL_Keycode = 0x4000_00E5;
pub const SDLK_RALT: SDL_Keycode = 0x4000_00E6;
pub const SDLK_RGUI: SDL_Keycode = 0x4000_00E7;
pub const SDLK_AC_BACK: SDL_Keycode = 0x4000_010E;
pub const SDLK_AC_FORWARD: SDL_Keycode = 0x4000_010F;

// SDL_Renderer
pub const SDL_RENDERER_SOFTWARE: u32 = 0x0000_0001;
pub const SDL_RENDERER_ACCELERATED: u32 = 0x0000_0002;
/// `SDL_PIXELFORMAT_RGBA32`: bytes R, G, B, A in memory (ABGR8888 on little-endian machines).
#[cfg(target_endian = "little")]
pub const SDL_PIXELFORMAT_RGBA32: u32 = 0x1676_2004;
#[cfg(target_endian = "big")]
pub const SDL_PIXELFORMAT_RGBA32: u32 = 0x1646_2004;
pub const SDL_TEXTUREACCESS_STATIC: c_int = 0;
pub const SDL_BLENDMODE_BLEND: c_int = 0x0000_0001;
pub const SDL_ScaleModeNearest: c_int = 0;
pub const SDL_ScaleModeLinear: c_int = 1;

pub const SDL_HINT_MOUSE_FOCUS_CLICKTHROUGH: &CStr = c"SDL_MOUSE_FOCUS_CLICKTHROUGH";

/// `SDL_Rect`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SDL_Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

/// `SDL_Color`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SDL_Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// `SDL_version`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SDL_version {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

/// `SDL_Keysym`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_Keysym {
    pub scancode: SDL_Scancode,
    pub sym: SDL_Keycode,
    pub mod_: u16,
    pub unused: u32,
}

/// `SDL_CommonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_CommonEvent {
    pub type_: u32,
    pub timestamp: u32,
}

/// `SDL_WindowEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_WindowEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub event: u8,
    pub padding1: u8,
    pub padding2: u8,
    pub padding3: u8,
    pub data1: i32,
    pub data2: i32,
}

/// `SDL_KeyboardEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_KeyboardEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub state: u8,
    pub repeat: u8,
    pub padding2: u8,
    pub padding3: u8,
    pub keysym: SDL_Keysym,
}

/// `SDL_TextInputEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_TextInputEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub text: [c_char; SDL_TEXTINPUTEVENT_TEXT_SIZE],
}

/// `SDL_MouseMotionEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseMotionEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub which: u32,
    pub state: u32,
    pub x: i32,
    pub y: i32,
    pub xrel: i32,
    pub yrel: i32,
}

/// `SDL_MouseButtonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseButtonEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub which: u32,
    pub button: u8,
    pub state: u8,
    pub clicks: u8,
    pub padding1: u8,
    pub x: i32,
    pub y: i32,
}

/// `SDL_MouseWheelEvent` (2.26 layout: precise and mouse position fields).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseWheelEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub which: u32,
    pub x: i32,
    pub y: i32,
    pub direction: u32,
    pub preciseX: f32,
    pub preciseY: f32,
    pub mouseX: i32,
    pub mouseY: i32,
}

/// `SDL_ControllerAxisEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_ControllerAxisEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub which: SDL_JoystickID,
    pub axis: u8,
    pub padding1: u8,
    pub padding2: u8,
    pub padding3: u8,
    pub value: i16,
    pub padding4: u16,
}

/// `SDL_ControllerButtonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_ControllerButtonEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub which: SDL_JoystickID,
    pub button: u8,
    pub state: u8,
    pub padding1: u8,
    pub padding2: u8,
}

/// `SDL_ControllerDeviceEvent` (`which`: the device index when added, the instance id when removed).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_ControllerDeviceEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub which: i32,
}

/// `SDL_QuitEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_QuitEvent {
    pub type_: u32,
    pub timestamp: u32,
}

/// `SDL_UserEvent` (declared for the union's size and alignment).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_UserEvent {
    pub type_: u32,
    pub timestamp: u32,
    pub windowID: u32,
    pub code: i32,
    pub data1: *mut c_void,
    pub data2: *mut c_void,
}

/// `SDL_Event` (the members VanGUI reads; `padding` is the whole union).
#[repr(C)]
#[derive(Clone, Copy)]
pub union SDL_Event {
    pub type_: u32,
    pub common: SDL_CommonEvent,
    pub window: SDL_WindowEvent,
    pub key: SDL_KeyboardEvent,
    pub text: SDL_TextInputEvent,
    pub motion: SDL_MouseMotionEvent,
    pub button: SDL_MouseButtonEvent,
    pub wheel: SDL_MouseWheelEvent,
    pub caxis: SDL_ControllerAxisEvent,
    pub cbutton: SDL_ControllerButtonEvent,
    pub cdevice: SDL_ControllerDeviceEvent,
    pub quit: SDL_QuitEvent,
    pub user: SDL_UserEvent,
    pub padding: [u8; 56],
}

impl Default for SDL_Event {
    fn default() -> Self { SDL_Event { padding: [0; 56] } }
}

crate::dyn_api! {
    /// The SDL 2 functions VanGUI and its tests call (all SDL 2.26+).
    pub struct Sdl2Api: "C" {
        SDL_Init: fn(u32) -> c_int,
        SDL_Quit: fn(),
        SDL_GetVersion: fn(*mut SDL_version),
        SDL_GetError: fn() -> *const c_char,
        SDL_SetHint: fn(*const c_char, *const c_char) -> SDL_bool,
        SDL_free: fn(*mut c_void),
        SDL_GetPerformanceCounter: fn() -> u64,
        SDL_GetPerformanceFrequency: fn() -> u64,
        SDL_GetCurrentVideoDriver: fn() -> *const c_char,
        // Events
        SDL_PollEvent: fn(*mut SDL_Event) -> c_int,
        SDL_PushEvent: fn(*mut SDL_Event) -> c_int,
        // Windows
        SDL_CreateWindow: fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> SdlWindow,
        SDL_DestroyWindow: fn(SdlWindow),
        SDL_GetWindowID: fn(SdlWindow) -> u32,
        SDL_GetWindowFromID: fn(u32) -> SdlWindow,
        SDL_GetWindowFlags: fn(SdlWindow) -> u32,
        SDL_GetWindowSize: fn(SdlWindow, *mut c_int, *mut c_int),
        SDL_GetWindowSizeInPixels: fn(SdlWindow, *mut c_int, *mut c_int),
        SDL_SetWindowSize: fn(SdlWindow, c_int, c_int),
        SDL_GetWindowPosition: fn(SdlWindow, *mut c_int, *mut c_int),
        SDL_SetWindowPosition: fn(SdlWindow, c_int, c_int),
        SDL_SetWindowTitle: fn(SdlWindow, *const c_char),
        SDL_SetWindowOpacity: fn(SdlWindow, f32) -> c_int,
        SDL_SetWindowAlwaysOnTop: fn(SdlWindow, SDL_bool),
        SDL_SetWindowBordered: fn(SdlWindow, SDL_bool),
        SDL_ShowWindow: fn(SdlWindow),
        SDL_RaiseWindow: fn(SdlWindow),
        SDL_WarpMouseInWindow: fn(SdlWindow, c_int, c_int),
        // Displays
        SDL_GetNumVideoDisplays: fn() -> c_int,
        SDL_GetDisplayBounds: fn(c_int, *mut SDL_Rect) -> c_int,
        SDL_GetDisplayUsableBounds: fn(c_int, *mut SDL_Rect) -> c_int,
        SDL_GetDisplayDPI: fn(c_int, *mut f32, *mut f32, *mut f32) -> c_int,
        // Cursors, text input, clipboard
        SDL_CreateSystemCursor: fn(c_int) -> SdlCursor,
        SDL_FreeCursor: fn(SdlCursor),
        SDL_SetCursor: fn(SdlCursor),
        SDL_ShowCursor: fn(c_int) -> c_int,
        SDL_StartTextInput: fn(),
        SDL_StopTextInput: fn(),
        SDL_SetClipboardText: fn(*const c_char) -> c_int,
        SDL_GetClipboardText: fn() -> *mut c_char,
        // Game controllers
        SDL_GameControllerOpen: fn(c_int) -> SdlGameController,
        SDL_GameControllerClose: fn(SdlGameController),
        SDL_GameControllerGetJoystick: fn(SdlGameController) -> SdlJoystick,
        SDL_GameControllerRumble: fn(SdlGameController, u16, u16, u32) -> c_int,
        SDL_JoystickInstanceID: fn(SdlJoystick) -> SDL_JoystickID,
        // OpenGL
        SDL_GL_SetAttribute: fn(c_int, c_int) -> c_int,
        SDL_GL_CreateContext: fn(SdlWindow) -> SDL_GLContext,
        SDL_GL_DeleteContext: fn(SDL_GLContext),
        SDL_GL_MakeCurrent: fn(SdlWindow, SDL_GLContext) -> c_int,
        SDL_GL_GetCurrentContext: fn() -> SDL_GLContext,
        SDL_GL_SwapWindow: fn(SdlWindow),
        SDL_GL_SetSwapInterval: fn(c_int) -> c_int,
        SDL_GL_GetProcAddress: fn(*const c_char) -> *mut c_void,
        // SDL_Renderer
        SDL_CreateRenderer: fn(SdlWindow, c_int, u32) -> SdlRenderer,
        SDL_DestroyRenderer: fn(SdlRenderer),
        SDL_CreateTexture: fn(SdlRenderer, u32, c_int, c_int, c_int) -> SdlTexture,
        SDL_DestroyTexture: fn(SdlTexture),
        SDL_UpdateTexture: fn(SdlTexture, *const SDL_Rect, *const c_void, c_int) -> c_int,
        SDL_SetTextureBlendMode: fn(SdlTexture, c_int) -> c_int,
        SDL_SetTextureScaleMode: fn(SdlTexture, c_int) -> c_int,
        SDL_RenderGetScale: fn(SdlRenderer, *mut f32, *mut f32),
        SDL_RenderIsClipEnabled: fn(SdlRenderer) -> SDL_bool,
        SDL_RenderGetViewport: fn(SdlRenderer, *mut SDL_Rect),
        SDL_RenderSetViewport: fn(SdlRenderer, *const SDL_Rect) -> c_int,
        SDL_RenderGetClipRect: fn(SdlRenderer, *mut SDL_Rect),
        SDL_RenderSetClipRect: fn(SdlRenderer, *const SDL_Rect) -> c_int,
        SDL_RenderGeometryRaw: fn(SdlRenderer, SdlTexture, *const f32, c_int, *const SDL_Color, c_int, *const f32, c_int, c_int,
                                  *const c_void, c_int, c_int) -> c_int,
        SDL_SetRenderDrawColor: fn(SdlRenderer, u8, u8, u8, u8) -> c_int,
        SDL_RenderClear: fn(SdlRenderer) -> c_int,
        SDL_RenderReadPixels: fn(SdlRenderer, *const SDL_Rect, u32, *mut c_void, c_int) -> c_int,
        SDL_RenderPresent: fn(SdlRenderer),
    }
}

/// The loaded SDL 2 library: shared by the backends and the application
/// (all must use the same SDL, which owns the windows and the event queue).
pub struct Sdl2 {
    _lib: Library,
    pub api: Sdl2Api,
    /// Major, minor, patch of the loaded library.
    pub version: (u8, u8, u8),
}

impl Sdl2 {
    /// Opens SDL 2 by its usual file names; None when it is not installed (or
    /// older than 2.26: an entry point is missing).
    pub fn open() -> Option<Rc<Sdl2>> {
        let names: &[&str] = if cfg!(windows) {
            &["SDL2.dll"]
        } else if cfg!(target_os = "macos") {
            &["libSDL2-2.0.0.dylib", "libSDL2.dylib"]
        } else {
            &["libSDL2-2.0.so.0", "libSDL2.so"]
        };
        Self::from_library(Library::open_any(names)?)
    }

    /// Uses a library the application opened (another path or name).
    pub fn from_library(lib: Library) -> Option<Rc<Sdl2>> {
        let api = Sdl2Api::load(&lib)?;
        let mut v = SDL_version::default();
        // SAFETY: SDL_GetVersion may be called before SDL_Init.
        unsafe { (api.SDL_GetVersion)(&mut v) };
        Some(Rc::new(Sdl2 { _lib: lib, api, version: (v.major, v.minor, v.patch) }))
    }

    /// `SDL_GetError()` as a string.
    pub fn error(&self) -> String {
        // SAFETY: SDL returns its own NUL-terminated message (never null in practice).
        unsafe {
            let s = (self.api.SDL_GetError)();
            if s.is_null() { String::new() } else { CStr::from_ptr(s).to_string_lossy().into_owned() }
        }
    }
}
