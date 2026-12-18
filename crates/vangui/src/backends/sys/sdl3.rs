//! SDL 3 declarations (SDL3/SDL.h, 3.2 or later): the constants, structures
//! and functions the SDL3 platform backend (+ audio device), the SDL_Renderer
//! 3 and SDL GPU renderers and their tests use. The library is opened at run
//! time ([`Sdl3::open`]: SDL3.dll / libSDL3.so.0 / libSDL3.0.dylib), so a
//! machine without SDL 3 makes `init()` fail instead of the build. Layouts and
//! integer constants are checked against the 3.4.22 headers
//! (`tools/check_ffi_layout.py`, which writes `layout_third_party.rs`).

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use core::ffi::{c_char, c_int, c_void, CStr};
use std::rc::Rc;

use super::Library;

/// Opaque SDL objects.
pub type SdlWindow = *mut c_void;
pub type SdlRenderer = *mut c_void;
pub type SdlTexture = *mut c_void;
pub type SdlCursor = *mut c_void;
pub type SdlGamepad = *mut c_void;
pub type SdlAudioStream = *mut c_void;
pub type SDL_GLContext = *mut c_void;
pub type SdlGpuDevice = *mut c_void;
pub type SdlGpuBuffer = *mut c_void;
pub type SdlGpuTransferBuffer = *mut c_void;
pub type SdlGpuTexture = *mut c_void;
pub type SdlGpuSampler = *mut c_void;
pub type SdlGpuShader = *mut c_void;
pub type SdlGpuGraphicsPipeline = *mut c_void;
pub type SdlGpuCommandBuffer = *mut c_void;
pub type SdlGpuRenderPass = *mut c_void;
pub type SdlGpuCopyPass = *mut c_void;
pub type SDL_WindowID = u32;
pub type SDL_DisplayID = u32;
pub type SDL_JoystickID = u32;
pub type SDL_KeyboardID = u32;
pub type SDL_MouseID = u32;
pub type SDL_AudioDeviceID = u32;
pub type SDL_PropertiesID = u32;
pub type SDL_Keycode = u32;
pub type SDL_Keymod = u16;
pub type SDL_WindowFlags = u64;
/// `SDL_Scancode` (an int-sized enum).
pub type SDL_Scancode = c_int;

pub const SDL_INIT_AUDIO: u32 = 0x0000_0010;
pub const SDL_INIT_VIDEO: u32 = 0x0000_0020;
pub const SDL_INIT_JOYSTICK: u32 = 0x0000_0200;
pub const SDL_INIT_GAMEPAD: u32 = 0x0000_2000;
pub const SDL_INIT_EVENTS: u32 = 0x0000_4000;

// SDL_EventType
pub const SDL_EVENT_QUIT: u32 = 0x100;
pub const SDL_EVENT_WINDOW_SHOWN: u32 = 0x202;
pub const SDL_EVENT_WINDOW_MOVED: u32 = 0x205;
pub const SDL_EVENT_WINDOW_RESIZED: u32 = 0x206;
pub const SDL_EVENT_WINDOW_MOUSE_ENTER: u32 = 0x20C;
pub const SDL_EVENT_WINDOW_MOUSE_LEAVE: u32 = 0x20D;
pub const SDL_EVENT_WINDOW_FOCUS_GAINED: u32 = 0x20E;
pub const SDL_EVENT_WINDOW_FOCUS_LOST: u32 = 0x20F;
pub const SDL_EVENT_WINDOW_CLOSE_REQUESTED: u32 = 0x210;
pub const SDL_EVENT_WINDOW_HDR_STATE_CHANGED: u32 = 0x21A;
pub const SDL_EVENT_WINDOW_FIRST: u32 = SDL_EVENT_WINDOW_SHOWN;
pub const SDL_EVENT_WINDOW_LAST: u32 = SDL_EVENT_WINDOW_HDR_STATE_CHANGED;
pub const SDL_EVENT_KEY_DOWN: u32 = 0x300;
pub const SDL_EVENT_KEY_UP: u32 = 0x301;
pub const SDL_EVENT_TEXT_INPUT: u32 = 0x303;
pub const SDL_EVENT_MOUSE_MOTION: u32 = 0x400;
pub const SDL_EVENT_MOUSE_BUTTON_DOWN: u32 = 0x401;
pub const SDL_EVENT_MOUSE_BUTTON_UP: u32 = 0x402;
pub const SDL_EVENT_MOUSE_WHEEL: u32 = 0x403;
pub const SDL_EVENT_GAMEPAD_AXIS_MOTION: u32 = 0x650;
pub const SDL_EVENT_GAMEPAD_BUTTON_DOWN: u32 = 0x651;
pub const SDL_EVENT_GAMEPAD_BUTTON_UP: u32 = 0x652;
pub const SDL_EVENT_GAMEPAD_ADDED: u32 = 0x653;
pub const SDL_EVENT_GAMEPAD_REMOVED: u32 = 0x654;

pub const SDL_BUTTON_LEFT: u8 = 1;
pub const SDL_BUTTON_MIDDLE: u8 = 2;
pub const SDL_BUTTON_RIGHT: u8 = 3;
pub const SDL_BUTTON_X1: u8 = 4;
pub const SDL_BUTTON_X2: u8 = 5;

// SDL_WindowFlags
pub const SDL_WINDOW_OPENGL: u64 = 0x0000_0002;
pub const SDL_WINDOW_HIDDEN: u64 = 0x0000_0008;
pub const SDL_WINDOW_BORDERLESS: u64 = 0x0000_0010;
pub const SDL_WINDOW_RESIZABLE: u64 = 0x0000_0020;
pub const SDL_WINDOW_MINIMIZED: u64 = 0x0000_0040;
pub const SDL_WINDOW_INPUT_FOCUS: u64 = 0x0000_0200;
pub const SDL_WINDOW_HIGH_PIXEL_DENSITY: u64 = 0x0000_2000;
pub const SDL_WINDOW_ALWAYS_ON_TOP: u64 = 0x0001_0000;
pub const SDL_WINDOW_UTILITY: u64 = 0x0002_0000;

// SDL_GLAttr
pub const SDL_GL_DOUBLEBUFFER: c_int = 5;
pub const SDL_GL_CONTEXT_MAJOR_VERSION: c_int = 17;
pub const SDL_GL_CONTEXT_MINOR_VERSION: c_int = 18;
pub const SDL_GL_CONTEXT_PROFILE_MASK: c_int = 20;
pub const SDL_GL_SHARE_WITH_CURRENT_CONTEXT: c_int = 21;

// SDL_SystemCursor
pub const SDL_SYSTEM_CURSOR_DEFAULT: c_int = 0;
pub const SDL_SYSTEM_CURSOR_TEXT: c_int = 1;
pub const SDL_SYSTEM_CURSOR_WAIT: c_int = 2;
pub const SDL_SYSTEM_CURSOR_CROSSHAIR: c_int = 3;
pub const SDL_SYSTEM_CURSOR_PROGRESS: c_int = 4;
pub const SDL_SYSTEM_CURSOR_NWSE_RESIZE: c_int = 5;
pub const SDL_SYSTEM_CURSOR_NESW_RESIZE: c_int = 6;
pub const SDL_SYSTEM_CURSOR_EW_RESIZE: c_int = 7;
pub const SDL_SYSTEM_CURSOR_NS_RESIZE: c_int = 8;
pub const SDL_SYSTEM_CURSOR_MOVE: c_int = 9;
pub const SDL_SYSTEM_CURSOR_NOT_ALLOWED: c_int = 10;
pub const SDL_SYSTEM_CURSOR_POINTER: c_int = 11;

// SDL_GamepadButton / SDL_GamepadAxis
pub const SDL_GAMEPAD_BUTTON_SOUTH: u8 = 0;
pub const SDL_GAMEPAD_BUTTON_EAST: u8 = 1;
pub const SDL_GAMEPAD_BUTTON_WEST: u8 = 2;
pub const SDL_GAMEPAD_BUTTON_NORTH: u8 = 3;
pub const SDL_GAMEPAD_BUTTON_BACK: u8 = 4;
pub const SDL_GAMEPAD_BUTTON_GUIDE: u8 = 5;
pub const SDL_GAMEPAD_BUTTON_START: u8 = 6;
pub const SDL_GAMEPAD_BUTTON_LEFT_STICK: u8 = 7;
pub const SDL_GAMEPAD_BUTTON_RIGHT_STICK: u8 = 8;
pub const SDL_GAMEPAD_BUTTON_LEFT_SHOULDER: u8 = 9;
pub const SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER: u8 = 10;
pub const SDL_GAMEPAD_BUTTON_DPAD_UP: u8 = 11;
pub const SDL_GAMEPAD_BUTTON_DPAD_DOWN: u8 = 12;
pub const SDL_GAMEPAD_BUTTON_DPAD_LEFT: u8 = 13;
pub const SDL_GAMEPAD_BUTTON_DPAD_RIGHT: u8 = 14;
pub const SDL_GAMEPAD_AXIS_LEFTX: u8 = 0;
pub const SDL_GAMEPAD_AXIS_LEFTY: u8 = 1;
pub const SDL_GAMEPAD_AXIS_RIGHTX: u8 = 2;
pub const SDL_GAMEPAD_AXIS_RIGHTY: u8 = 3;
pub const SDL_GAMEPAD_AXIS_LEFT_TRIGGER: u8 = 4;
pub const SDL_GAMEPAD_AXIS_RIGHT_TRIGGER: u8 = 5;

// SDL_Keymod
pub const SDL_KMOD_LSHIFT: u16 = 0x0001;
pub const SDL_KMOD_RSHIFT: u16 = 0x0002;
pub const SDL_KMOD_LCTRL: u16 = 0x0040;
pub const SDL_KMOD_RCTRL: u16 = 0x0080;
pub const SDL_KMOD_LALT: u16 = 0x0100;
pub const SDL_KMOD_RALT: u16 = 0x0200;
pub const SDL_KMOD_LGUI: u16 = 0x0400;
pub const SDL_KMOD_RGUI: u16 = 0x0800;
pub const SDL_KMOD_SHIFT: u16 = 0x0003;
pub const SDL_KMOD_CTRL: u16 = 0x00C0;
pub const SDL_KMOD_ALT: u16 = 0x0300;
pub const SDL_KMOD_GUI: u16 = 0x0C00;

pub const SDL_SCANCODE_BACKSPACE: SDL_Scancode = 42;

// SDL_Keycode (SDL3: printables are their lowercase ASCII values)
pub const SDLK_RETURN: SDL_Keycode = 0x0D;
pub const SDLK_ESCAPE: SDL_Keycode = 0x1B;
pub const SDLK_BACKSPACE: SDL_Keycode = 0x08;
pub const SDLK_TAB: SDL_Keycode = 0x09;
pub const SDLK_SPACE: SDL_Keycode = 0x20;
pub const SDLK_APOSTROPHE: SDL_Keycode = 0x27;
pub const SDLK_COMMA: SDL_Keycode = 0x2C;
pub const SDLK_MINUS: SDL_Keycode = 0x2D;
pub const SDLK_PERIOD: SDL_Keycode = 0x2E;
pub const SDLK_SLASH: SDL_Keycode = 0x2F;
pub const SDLK_0: SDL_Keycode = 0x30;
pub const SDLK_9: SDL_Keycode = 0x39;
pub const SDLK_SEMICOLON: SDL_Keycode = 0x3B;
pub const SDLK_EQUALS: SDL_Keycode = 0x3D;
pub const SDLK_LEFTBRACKET: SDL_Keycode = 0x5B;
pub const SDLK_BACKSLASH: SDL_Keycode = 0x5C;
pub const SDLK_RIGHTBRACKET: SDL_Keycode = 0x5D;
pub const SDLK_GRAVE: SDL_Keycode = 0x60;
pub const SDLK_A: SDL_Keycode = 0x61;
pub const SDLK_S: SDL_Keycode = 0x73;
pub const SDLK_Z: SDL_Keycode = 0x7A;
pub const SDLK_DELETE: SDL_Keycode = 0x7F;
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
pub const SDLK_KP_DIVIDE: SDL_Keycode = 0x4000_0054;
pub const SDLK_KP_MULTIPLY: SDL_Keycode = 0x4000_0055;
pub const SDLK_KP_MINUS: SDL_Keycode = 0x4000_0056;
pub const SDLK_KP_PLUS: SDL_Keycode = 0x4000_0057;
pub const SDLK_KP_ENTER: SDL_Keycode = 0x4000_0058;
pub const SDLK_KP_1: SDL_Keycode = 0x4000_0059;
pub const SDLK_KP_9: SDL_Keycode = 0x4000_0061;
pub const SDLK_KP_0: SDL_Keycode = 0x4000_0062;
pub const SDLK_KP_PERIOD: SDL_Keycode = 0x4000_0063;
pub const SDLK_APPLICATION: SDL_Keycode = 0x4000_0065;
pub const SDLK_KP_EQUALS: SDL_Keycode = 0x4000_0067;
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
pub const SDLK_AC_BACK: SDL_Keycode = 0x4000_011A;
pub const SDLK_AC_FORWARD: SDL_Keycode = 0x4000_011B;

// SDL_Renderer / surfaces
/// `SDL_PIXELFORMAT_RGBA32`: bytes R, G, B, A in memory (ABGR8888 on little-endian machines).
#[cfg(target_endian = "little")]
pub const SDL_PIXELFORMAT_RGBA32: u32 = 0x1676_2004;
#[cfg(target_endian = "big")]
pub const SDL_PIXELFORMAT_RGBA32: u32 = 0x1646_2004;
pub const SDL_PIXELFORMAT_ABGR8888: u32 = 0x1676_2004;
pub const SDL_TEXTUREACCESS_STATIC: c_int = 0;
pub const SDL_BLENDMODE_BLEND: u32 = 0x0000_0001;
pub const SDL_SCALEMODE_NEAREST: c_int = 0;
pub const SDL_SCALEMODE_LINEAR: c_int = 1;
pub const SDL_SOFTWARE_RENDERER: &CStr = c"software";

// Audio
pub const SDL_AUDIO_F32LE: c_int = 0x8120;
#[cfg(target_endian = "little")]
pub const SDL_AUDIO_F32: c_int = SDL_AUDIO_F32LE;
#[cfg(target_endian = "big")]
pub const SDL_AUDIO_F32: c_int = 0x9120;
pub const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: SDL_AudioDeviceID = 0xFFFF_FFFF;

// SDL_GPU
pub const SDL_GPU_TEXTUREFORMAT_INVALID: c_int = 0;
pub const SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM: c_int = 4;
pub const SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM: c_int = 12;
pub const SDL_GPU_SAMPLECOUNT_1: c_int = 0;
pub const SDL_GPU_TEXTURETYPE_2D: c_int = 0;
pub const SDL_GPU_PRIMITIVETYPE_TRIANGLELIST: c_int = 0;
pub const SDL_GPU_LOADOP_CLEAR: c_int = 1;
pub const SDL_GPU_STOREOP_STORE: c_int = 0;
pub const SDL_GPU_INDEXELEMENTSIZE_16BIT: c_int = 0;
pub const SDL_GPU_INDEXELEMENTSIZE_32BIT: c_int = 1;
pub const SDL_GPU_SHADERSTAGE_VERTEX: c_int = 0;
pub const SDL_GPU_SHADERSTAGE_FRAGMENT: c_int = 1;
pub const SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2: c_int = 10;
pub const SDL_GPU_VERTEXELEMENTFORMAT_UBYTE4_NORM: c_int = 20;
pub const SDL_GPU_VERTEXINPUTRATE_VERTEX: c_int = 0;
pub const SDL_GPU_FILLMODE_FILL: c_int = 0;
pub const SDL_GPU_CULLMODE_NONE: c_int = 0;
pub const SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE: c_int = 0;
pub const SDL_GPU_BLENDOP_ADD: c_int = 1;
pub const SDL_GPU_BLENDFACTOR_ONE: c_int = 2;
pub const SDL_GPU_BLENDFACTOR_SRC_ALPHA: c_int = 7;
pub const SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA: c_int = 8;
pub const SDL_GPU_FILTER_NEAREST: c_int = 0;
pub const SDL_GPU_FILTER_LINEAR: c_int = 1;
pub const SDL_GPU_SAMPLERMIPMAPMODE_LINEAR: c_int = 1;
pub const SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE: c_int = 2;
pub const SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD: c_int = 0;
pub const SDL_GPU_TRANSFERBUFFERUSAGE_DOWNLOAD: c_int = 1;
pub const SDL_GPU_TEXTUREUSAGE_SAMPLER: u32 = 1 << 0;
pub const SDL_GPU_TEXTUREUSAGE_COLOR_TARGET: u32 = 1 << 1;
pub const SDL_GPU_BUFFERUSAGE_VERTEX: u32 = 1 << 0;
pub const SDL_GPU_BUFFERUSAGE_INDEX: u32 = 1 << 1;
pub const SDL_GPU_SHADERFORMAT_SPIRV: u32 = 1 << 1;
pub const SDL_GPU_SHADERFORMAT_DXBC: u32 = 1 << 2;
pub const SDL_GPU_SHADERFORMAT_DXIL: u32 = 1 << 3;
pub const SDL_GPU_SHADERFORMAT_MSL: u32 = 1 << 4;
pub const SDL_GPU_SHADERFORMAT_METALLIB: u32 = 1 << 5;
pub const SDL_GPU_COLORCOMPONENT_R: u8 = 1 << 0;
pub const SDL_GPU_COLORCOMPONENT_G: u8 = 1 << 1;
pub const SDL_GPU_COLORCOMPONENT_B: u8 = 1 << 2;
pub const SDL_GPU_COLORCOMPONENT_A: u8 = 1 << 3;

/// `SDL_Rect`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SDL_Rect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

/// `SDL_FColor`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SDL_FColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// `SDL_Surface` (the public fields).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_Surface {
    pub flags: u32,
    pub format: u32,
    pub w: c_int,
    pub h: c_int,
    pub pitch: c_int,
    pub pixels: *mut c_void,
    pub refcount: c_int,
    pub reserved: *mut c_void,
}

/// `SDL_AudioSpec`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_AudioSpec {
    pub format: c_int,
    pub channels: c_int,
    pub freq: c_int,
}

/// `SDL_AudioStreamCallback`.
pub type SDL_AudioStreamCallback = Option<unsafe extern "C" fn(*mut c_void, SdlAudioStream, c_int, c_int)>;

// --- Events ----------------------------------------------------------------

/// `SDL_CommonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_CommonEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
}

/// `SDL_WindowEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_WindowEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub data1: i32,
    pub data2: i32,
}

/// `SDL_KeyboardEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_KeyboardEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub which: SDL_KeyboardID,
    pub scancode: SDL_Scancode,
    pub key: SDL_Keycode,
    pub mod_: SDL_Keymod,
    pub raw: u16,
    pub down: bool,
    pub repeat: bool,
}

/// `SDL_TextInputEvent` (SDL 3: `text` points at SDL's copy of the string).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_TextInputEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub text: *const c_char,
}

/// `SDL_MouseMotionEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseMotionEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub which: SDL_MouseID,
    pub state: u32,
    pub x: f32,
    pub y: f32,
    pub xrel: f32,
    pub yrel: f32,
}

/// `SDL_MouseButtonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseButtonEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub which: SDL_MouseID,
    pub button: u8,
    pub down: bool,
    pub clicks: u8,
    pub padding: u8,
    pub x: f32,
    pub y: f32,
}

/// `SDL_MouseWheelEvent` (3.4 layout: integer_x / integer_y at the end).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_MouseWheelEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
    pub which: SDL_MouseID,
    pub x: f32,
    pub y: f32,
    pub direction: c_int,
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub integer_x: i32,
    pub integer_y: i32,
}

/// `SDL_GamepadDeviceEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GamepadDeviceEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub which: SDL_JoystickID,
}

/// `SDL_GamepadButtonEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GamepadButtonEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub which: SDL_JoystickID,
    pub button: u8,
    pub down: bool,
    pub padding1: u8,
    pub padding2: u8,
}

/// `SDL_GamepadAxisEvent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GamepadAxisEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub which: SDL_JoystickID,
    pub axis: u8,
    pub padding1: u8,
    pub padding2: u8,
    pub padding3: u8,
    pub value: i16,
    pub padding4: u16,
}

/// `SDL_UserEvent` (declared for the union's alignment).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_UserEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub windowID: SDL_WindowID,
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
    pub gdevice: SDL_GamepadDeviceEvent,
    pub gbutton: SDL_GamepadButtonEvent,
    pub gaxis: SDL_GamepadAxisEvent,
    pub user: SDL_UserEvent,
    pub padding: [u8; 128],
}

impl Default for SDL_Event {
    fn default() -> Self { SDL_Event { padding: [0; 128] } }
}

// --- SDL_GPU structures ----------------------------------------------------

macro_rules! zeroed_default {
    ($($t:ty),*) => { $(impl Default for $t {
        // SAFETY: a C struct of integers, floats, bools and pointers: all-zero is valid.
        fn default() -> Self { unsafe { core::mem::zeroed() } }
    })* };
}

/// `SDL_GPUViewport`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUViewport {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub min_depth: f32,
    pub max_depth: f32,
}

/// `SDL_GPUTransferBufferLocation`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUTransferBufferLocation {
    pub transfer_buffer: SdlGpuTransferBuffer,
    pub offset: u32,
}

/// `SDL_GPUTextureRegion`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUTextureRegion {
    pub texture: SdlGpuTexture,
    pub mip_level: u32,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub z: u32,
    pub w: u32,
    pub h: u32,
    pub d: u32,
}

/// `SDL_GPUBufferRegion`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUBufferRegion {
    pub buffer: SdlGpuBuffer,
    pub offset: u32,
    pub size: u32,
}

/// `SDL_GPUTextureTransferInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUTextureTransferInfo {
    pub transfer_buffer: SdlGpuTransferBuffer,
    pub offset: u32,
    pub pixels_per_row: u32,
    pub rows_per_layer: u32,
}

/// `SDL_GPUVertexBufferDescription`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUVertexBufferDescription {
    pub slot: u32,
    pub pitch: u32,
    pub input_rate: c_int,
    pub instance_step_rate: u32,
}

/// `SDL_GPUVertexAttribute`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUVertexAttribute {
    pub location: u32,
    pub buffer_slot: u32,
    pub format: c_int,
    pub offset: u32,
}

/// `SDL_GPUVertexInputState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUVertexInputState {
    pub vertex_buffer_descriptions: *const SDL_GPUVertexBufferDescription,
    pub num_vertex_buffers: u32,
    pub vertex_attributes: *const SDL_GPUVertexAttribute,
    pub num_vertex_attributes: u32,
}

/// `SDL_GPUStencilOpState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUStencilOpState {
    pub fail_op: c_int,
    pub pass_op: c_int,
    pub depth_fail_op: c_int,
    pub compare_op: c_int,
}

/// `SDL_GPUColorTargetBlendState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUColorTargetBlendState {
    pub src_color_blendfactor: c_int,
    pub dst_color_blendfactor: c_int,
    pub color_blend_op: c_int,
    pub src_alpha_blendfactor: c_int,
    pub dst_alpha_blendfactor: c_int,
    pub alpha_blend_op: c_int,
    pub color_write_mask: u8,
    pub enable_blend: bool,
    pub enable_color_write_mask: bool,
    pub padding1: u8,
    pub padding2: u8,
}

/// `SDL_GPUShaderCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUShaderCreateInfo {
    pub code_size: usize,
    pub code: *const u8,
    pub entrypoint: *const c_char,
    pub format: u32,
    pub stage: c_int,
    pub num_samplers: u32,
    pub num_storage_textures: u32,
    pub num_storage_buffers: u32,
    pub num_uniform_buffers: u32,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPUTextureCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUTextureCreateInfo {
    pub type_: c_int,
    pub format: c_int,
    pub usage: u32,
    pub width: u32,
    pub height: u32,
    pub layer_count_or_depth: u32,
    pub num_levels: u32,
    pub sample_count: c_int,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPUBufferCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUBufferCreateInfo {
    pub usage: u32,
    pub size: u32,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPUTransferBufferCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUTransferBufferCreateInfo {
    pub usage: c_int,
    pub size: u32,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPURasterizerState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPURasterizerState {
    pub fill_mode: c_int,
    pub cull_mode: c_int,
    pub front_face: c_int,
    pub depth_bias_constant_factor: f32,
    pub depth_bias_clamp: f32,
    pub depth_bias_slope_factor: f32,
    pub enable_depth_bias: bool,
    pub enable_depth_clip: bool,
    pub padding1: u8,
    pub padding2: u8,
}

/// `SDL_GPUMultisampleState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUMultisampleState {
    pub sample_count: c_int,
    pub sample_mask: u32,
    pub enable_mask: bool,
    pub enable_alpha_to_coverage: bool,
    pub padding2: u8,
    pub padding3: u8,
}

/// `SDL_GPUDepthStencilState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUDepthStencilState {
    pub compare_op: c_int,
    pub back_stencil_state: SDL_GPUStencilOpState,
    pub front_stencil_state: SDL_GPUStencilOpState,
    pub compare_mask: u8,
    pub write_mask: u8,
    pub enable_depth_test: bool,
    pub enable_depth_write: bool,
    pub enable_stencil_test: bool,
    pub padding1: u8,
    pub padding2: u8,
    pub padding3: u8,
}

/// `SDL_GPUColorTargetDescription`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUColorTargetDescription {
    pub format: c_int,
    pub blend_state: SDL_GPUColorTargetBlendState,
}

/// `SDL_GPUGraphicsPipelineTargetInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUGraphicsPipelineTargetInfo {
    pub color_target_descriptions: *const SDL_GPUColorTargetDescription,
    pub num_color_targets: u32,
    pub depth_stencil_format: c_int,
    pub has_depth_stencil_target: bool,
    pub padding1: u8,
    pub padding2: u8,
    pub padding3: u8,
}

/// `SDL_GPUGraphicsPipelineCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUGraphicsPipelineCreateInfo {
    pub vertex_shader: SdlGpuShader,
    pub fragment_shader: SdlGpuShader,
    pub vertex_input_state: SDL_GPUVertexInputState,
    pub primitive_type: c_int,
    pub rasterizer_state: SDL_GPURasterizerState,
    pub multisample_state: SDL_GPUMultisampleState,
    pub depth_stencil_state: SDL_GPUDepthStencilState,
    pub target_info: SDL_GPUGraphicsPipelineTargetInfo,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPUSamplerCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SDL_GPUSamplerCreateInfo {
    pub min_filter: c_int,
    pub mag_filter: c_int,
    pub mipmap_mode: c_int,
    pub address_mode_u: c_int,
    pub address_mode_v: c_int,
    pub address_mode_w: c_int,
    pub mip_lod_bias: f32,
    pub max_anisotropy: f32,
    pub compare_op: c_int,
    pub min_lod: f32,
    pub max_lod: f32,
    pub enable_anisotropy: bool,
    pub enable_compare: bool,
    pub padding1: u8,
    pub padding2: u8,
    pub props: SDL_PropertiesID,
}

/// `SDL_GPUColorTargetInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUColorTargetInfo {
    pub texture: SdlGpuTexture,
    pub mip_level: u32,
    pub layer_or_depth_plane: u32,
    pub clear_color: SDL_FColor,
    pub load_op: c_int,
    pub store_op: c_int,
    pub resolve_texture: SdlGpuTexture,
    pub resolve_mip_level: u32,
    pub resolve_layer: u32,
    pub cycle: bool,
    pub cycle_resolve_texture: bool,
    pub padding1: u8,
    pub padding2: u8,
}

/// `SDL_GPUBufferBinding`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUBufferBinding {
    pub buffer: SdlGpuBuffer,
    pub offset: u32,
}

/// `SDL_GPUTextureSamplerBinding`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SDL_GPUTextureSamplerBinding {
    pub texture: SdlGpuTexture,
    pub sampler: SdlGpuSampler,
}

zeroed_default!(SDL_GPUTransferBufferLocation, SDL_GPUTextureRegion, SDL_GPUBufferRegion, SDL_GPUTextureTransferInfo, SDL_GPUVertexInputState,
                SDL_GPUShaderCreateInfo, SDL_GPUGraphicsPipelineTargetInfo, SDL_GPUGraphicsPipelineCreateInfo, SDL_GPUColorTargetInfo);

crate::dyn_api! {
    /// The SDL 3 functions VanGUI and its tests call (all SDL 3.2+).
    pub struct Sdl3Api: "C" {
        SDL_Init: fn(u32) -> bool,
        SDL_Quit: fn(),
        SDL_GetVersion: fn() -> c_int,
        SDL_GetError: fn() -> *const c_char,
        SDL_free: fn(*mut c_void),
        SDL_GetPerformanceCounter: fn() -> u64,
        SDL_GetPerformanceFrequency: fn() -> u64,
        SDL_GetCurrentVideoDriver: fn() -> *const c_char,
        // Events
        SDL_PollEvent: fn(*mut SDL_Event) -> bool,
        SDL_PushEvent: fn(*mut SDL_Event) -> bool,
        // Windows
        SDL_CreateWindow: fn(*const c_char, c_int, c_int, SDL_WindowFlags) -> SdlWindow,
        SDL_DestroyWindow: fn(SdlWindow),
        SDL_GetWindowID: fn(SdlWindow) -> SDL_WindowID,
        SDL_GetWindowFromID: fn(SDL_WindowID) -> SdlWindow,
        SDL_GetWindowFlags: fn(SdlWindow) -> SDL_WindowFlags,
        SDL_GetWindowSize: fn(SdlWindow, *mut c_int, *mut c_int) -> bool,
        SDL_GetWindowSizeInPixels: fn(SdlWindow, *mut c_int, *mut c_int) -> bool,
        SDL_SetWindowSize: fn(SdlWindow, c_int, c_int) -> bool,
        SDL_GetWindowPosition: fn(SdlWindow, *mut c_int, *mut c_int) -> bool,
        SDL_SetWindowPosition: fn(SdlWindow, c_int, c_int) -> bool,
        SDL_SetWindowTitle: fn(SdlWindow, *const c_char) -> bool,
        SDL_SetWindowOpacity: fn(SdlWindow, f32) -> bool,
        SDL_SetWindowAlwaysOnTop: fn(SdlWindow, bool) -> bool,
        SDL_SetWindowBordered: fn(SdlWindow, bool) -> bool,
        SDL_ShowWindow: fn(SdlWindow) -> bool,
        SDL_RaiseWindow: fn(SdlWindow) -> bool,
        SDL_WarpMouseInWindow: fn(SdlWindow, f32, f32),
        SDL_GetWindowDisplayScale: fn(SdlWindow) -> f32,
        // Displays
        SDL_GetDisplays: fn(*mut c_int) -> *mut SDL_DisplayID,
        SDL_GetDisplayBounds: fn(SDL_DisplayID, *mut SDL_Rect) -> bool,
        SDL_GetDisplayUsableBounds: fn(SDL_DisplayID, *mut SDL_Rect) -> bool,
        SDL_GetDisplayContentScale: fn(SDL_DisplayID) -> f32,
        // Cursors, text input, clipboard
        SDL_CreateSystemCursor: fn(c_int) -> SdlCursor,
        SDL_DestroyCursor: fn(SdlCursor),
        SDL_SetCursor: fn(SdlCursor) -> bool,
        SDL_ShowCursor: fn() -> bool,
        SDL_HideCursor: fn() -> bool,
        SDL_StartTextInput: fn(SdlWindow) -> bool,
        SDL_StopTextInput: fn(SdlWindow) -> bool,
        SDL_SetClipboardText: fn(*const c_char) -> bool,
        SDL_GetClipboardText: fn() -> *mut c_char,
        // Gamepads
        SDL_OpenGamepad: fn(SDL_JoystickID) -> SdlGamepad,
        SDL_CloseGamepad: fn(SdlGamepad),
        SDL_RumbleGamepad: fn(SdlGamepad, u16, u16, u32) -> bool,
        // OpenGL
        SDL_GL_SetAttribute: fn(c_int, c_int) -> bool,
        SDL_GL_CreateContext: fn(SdlWindow) -> SDL_GLContext,
        SDL_GL_DestroyContext: fn(SDL_GLContext) -> bool,
        SDL_GL_MakeCurrent: fn(SdlWindow, SDL_GLContext) -> bool,
        SDL_GL_GetCurrentContext: fn() -> SDL_GLContext,
        SDL_GL_SwapWindow: fn(SdlWindow) -> bool,
        SDL_GL_SetSwapInterval: fn(c_int) -> bool,
        SDL_GL_GetProcAddress: fn(*const c_char) -> *mut c_void,
        // SDL_Renderer
        SDL_CreateRenderer: fn(SdlWindow, *const c_char) -> SdlRenderer,
        SDL_DestroyRenderer: fn(SdlRenderer),
        SDL_GetRendererName: fn(SdlRenderer) -> *const c_char,
        SDL_CreateTexture: fn(SdlRenderer, u32, c_int, c_int, c_int) -> SdlTexture,
        SDL_DestroyTexture: fn(SdlTexture),
        SDL_UpdateTexture: fn(SdlTexture, *const SDL_Rect, *const c_void, c_int) -> bool,
        SDL_SetTextureBlendMode: fn(SdlTexture, u32) -> bool,
        SDL_SetTextureScaleMode: fn(SdlTexture, c_int) -> bool,
        SDL_GetRenderScale: fn(SdlRenderer, *mut f32, *mut f32) -> bool,
        SDL_RenderViewportSet: fn(SdlRenderer) -> bool,
        SDL_RenderClipEnabled: fn(SdlRenderer) -> bool,
        SDL_GetRenderViewport: fn(SdlRenderer, *mut SDL_Rect) -> bool,
        SDL_SetRenderViewport: fn(SdlRenderer, *const SDL_Rect) -> bool,
        SDL_GetRenderClipRect: fn(SdlRenderer, *mut SDL_Rect) -> bool,
        SDL_SetRenderClipRect: fn(SdlRenderer, *const SDL_Rect) -> bool,
        SDL_RenderGeometryRaw: fn(SdlRenderer, SdlTexture, *const f32, c_int, *const SDL_FColor, c_int, *const f32, c_int, c_int,
                                  *const c_void, c_int, c_int) -> bool,
        SDL_SetRenderDrawColor: fn(SdlRenderer, u8, u8, u8, u8) -> bool,
        SDL_RenderClear: fn(SdlRenderer) -> bool,
        SDL_RenderReadPixels: fn(SdlRenderer, *const SDL_Rect) -> *mut SDL_Surface,
        SDL_ConvertSurface: fn(*mut SDL_Surface, u32) -> *mut SDL_Surface,
        SDL_DestroySurface: fn(*mut SDL_Surface),
        SDL_RenderPresent: fn(SdlRenderer) -> bool,
        // Audio streams
        SDL_OpenAudioDeviceStream: fn(SDL_AudioDeviceID, *const SDL_AudioSpec, SDL_AudioStreamCallback, *mut c_void) -> SdlAudioStream,
        SDL_ResumeAudioStreamDevice: fn(SdlAudioStream) -> bool,
        SDL_DestroyAudioStream: fn(SdlAudioStream),
        SDL_PutAudioStreamData: fn(SdlAudioStream, *const c_void, c_int) -> bool,
        // SDL_GPU
        SDL_CreateGPUDevice: fn(u32, bool, *const c_char) -> SdlGpuDevice,
        SDL_DestroyGPUDevice: fn(SdlGpuDevice),
        SDL_GetGPUDeviceDriver: fn(SdlGpuDevice) -> *const c_char,
        SDL_GetGPUShaderFormats: fn(SdlGpuDevice) -> u32,
        SDL_CreateGPUTexture: fn(SdlGpuDevice, *const SDL_GPUTextureCreateInfo) -> SdlGpuTexture,
        SDL_ReleaseGPUTexture: fn(SdlGpuDevice, SdlGpuTexture),
        SDL_CreateGPUBuffer: fn(SdlGpuDevice, *const SDL_GPUBufferCreateInfo) -> SdlGpuBuffer,
        SDL_ReleaseGPUBuffer: fn(SdlGpuDevice, SdlGpuBuffer),
        SDL_CreateGPUTransferBuffer: fn(SdlGpuDevice, *const SDL_GPUTransferBufferCreateInfo) -> SdlGpuTransferBuffer,
        SDL_ReleaseGPUTransferBuffer: fn(SdlGpuDevice, SdlGpuTransferBuffer),
        SDL_MapGPUTransferBuffer: fn(SdlGpuDevice, SdlGpuTransferBuffer, bool) -> *mut c_void,
        SDL_UnmapGPUTransferBuffer: fn(SdlGpuDevice, SdlGpuTransferBuffer),
        SDL_CreateGPUShader: fn(SdlGpuDevice, *const SDL_GPUShaderCreateInfo) -> SdlGpuShader,
        SDL_ReleaseGPUShader: fn(SdlGpuDevice, SdlGpuShader),
        SDL_CreateGPUGraphicsPipeline: fn(SdlGpuDevice, *const SDL_GPUGraphicsPipelineCreateInfo) -> SdlGpuGraphicsPipeline,
        SDL_ReleaseGPUGraphicsPipeline: fn(SdlGpuDevice, SdlGpuGraphicsPipeline),
        SDL_CreateGPUSampler: fn(SdlGpuDevice, *const SDL_GPUSamplerCreateInfo) -> SdlGpuSampler,
        SDL_ReleaseGPUSampler: fn(SdlGpuDevice, SdlGpuSampler),
        SDL_AcquireGPUCommandBuffer: fn(SdlGpuDevice) -> SdlGpuCommandBuffer,
        SDL_SubmitGPUCommandBuffer: fn(SdlGpuCommandBuffer) -> bool,
        SDL_WaitForGPUIdle: fn(SdlGpuDevice) -> bool,
        SDL_BeginGPUCopyPass: fn(SdlGpuCommandBuffer) -> SdlGpuCopyPass,
        SDL_UploadToGPUTexture: fn(SdlGpuCopyPass, *const SDL_GPUTextureTransferInfo, *const SDL_GPUTextureRegion, bool),
        SDL_UploadToGPUBuffer: fn(SdlGpuCopyPass, *const SDL_GPUTransferBufferLocation, *const SDL_GPUBufferRegion, bool),
        SDL_DownloadFromGPUTexture: fn(SdlGpuCopyPass, *const SDL_GPUTextureRegion, *const SDL_GPUTextureTransferInfo),
        SDL_EndGPUCopyPass: fn(SdlGpuCopyPass),
        SDL_BeginGPURenderPass: fn(SdlGpuCommandBuffer, *const SDL_GPUColorTargetInfo, u32, *const c_void) -> SdlGpuRenderPass,
        SDL_EndGPURenderPass: fn(SdlGpuRenderPass),
        SDL_BindGPUGraphicsPipeline: fn(SdlGpuRenderPass, SdlGpuGraphicsPipeline),
        SDL_BindGPUVertexBuffers: fn(SdlGpuRenderPass, u32, *const SDL_GPUBufferBinding, u32),
        SDL_BindGPUIndexBuffer: fn(SdlGpuRenderPass, *const SDL_GPUBufferBinding, c_int),
        SDL_BindGPUFragmentSamplers: fn(SdlGpuRenderPass, u32, *const SDL_GPUTextureSamplerBinding, u32),
        SDL_SetGPUViewport: fn(SdlGpuRenderPass, *const SDL_GPUViewport),
        SDL_SetGPUScissor: fn(SdlGpuRenderPass, *const SDL_Rect),
        SDL_PushGPUVertexUniformData: fn(SdlGpuCommandBuffer, u32, *const c_void, u32),
        SDL_DrawGPUIndexedPrimitives: fn(SdlGpuRenderPass, u32, u32, u32, i32, u32),
    }
}

/// The loaded SDL 3 library: shared by the backends and the application
/// (all must use the same SDL, which owns the windows and the event queue).
pub struct Sdl3 {
    _lib: Library,
    pub api: Sdl3Api,
    /// Major, minor, micro of the loaded library.
    pub version: (i32, i32, i32),
}

// The function table is plain code addresses: usable from SDL's audio thread.
unsafe impl Send for Sdl3 {}
unsafe impl Sync for Sdl3 {}

impl Sdl3 {
    /// Opens SDL 3 by its usual file names; None when it is not installed (or
    /// too old: an entry point is missing).
    pub fn open() -> Option<Rc<Sdl3>> {
        let names: &[&str] = if cfg!(windows) {
            &["SDL3.dll"]
        } else if cfg!(target_os = "macos") {
            &["libSDL3.0.dylib", "libSDL3.dylib"]
        } else {
            &["libSDL3.so.0", "libSDL3.so"]
        };
        Self::from_library(Library::open_any(names)?)
    }

    /// Uses a library the application opened (another path or name).
    pub fn from_library(lib: Library) -> Option<Rc<Sdl3>> {
        let api = Sdl3Api::load(&lib)?;
        // SAFETY: SDL_GetVersion may be called before SDL_Init.
        let v = unsafe { (api.SDL_GetVersion)() };
        Some(Rc::new(Sdl3 { _lib: lib, api, version: (v / 1_000_000, (v / 1000) % 1000, v % 1000) }))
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
