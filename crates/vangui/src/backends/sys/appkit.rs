//! AppKit / Foundation / Carbon / GameController declarations for the macOS
//! platform backend: the geometry structs, the `NSEvent` type / mask / flag
//! values, the Carbon virtual key codes (`HIToolbox/Events.h`), the string
//! constants it reads, and the framework links. Values follow the macOS SDK
//! headers (not compiled against here: no macOS SDK on the porting machine;
//! the structs are pinned by the layout test below).
//!
//! The data part also compiles in other targets' unit-test builds, where the
//! macOS backend's platform-independent logic (key map, event decoding) is
//! tested; the framework links are macOS-only.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code)]

use core::ffi::c_void;

/// `id` (as `sys::objc::Id`).
pub type Id = *mut c_void;
pub type NSUInteger = usize;
pub type CGFloat = f64;

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
extern "C" {
    pub static NSPasteboardTypeString: Id;
    pub static NSApplicationDidBecomeActiveNotification: Id;
    pub static NSApplicationDidResignActiveNotification: Id;
}

#[cfg(target_os = "macos")]
#[link(name = "Foundation", kind = "framework")]
extern "C" {}

// Loaded for its classes (GCController...), looked up at run time.
#[cfg(target_os = "macos")]
#[link(name = "GameController", kind = "framework")]
extern "C" {}

/// `CGPoint` / `NSPoint`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: CGFloat,
    pub y: CGFloat,
}

/// `CGSize` / `NSSize`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGSize {
    pub width: CGFloat,
    pub height: CGFloat,
}

/// `CGRect` / `NSRect`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

/// `NSRange`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NSRange {
    pub location: NSUInteger,
    pub length: NSUInteger,
}

/// `NSNotFound` (`NSIntegerMax`).
pub const NSNotFound: NSUInteger = isize::MAX as NSUInteger;
pub const NSUTF8StringEncoding: NSUInteger = 4;

// NSEventType
pub const NSEventTypeLeftMouseDown: NSUInteger = 1;
pub const NSEventTypeLeftMouseUp: NSUInteger = 2;
pub const NSEventTypeRightMouseDown: NSUInteger = 3;
pub const NSEventTypeRightMouseUp: NSUInteger = 4;
pub const NSEventTypeMouseMoved: NSUInteger = 5;
pub const NSEventTypeLeftMouseDragged: NSUInteger = 6;
pub const NSEventTypeRightMouseDragged: NSUInteger = 7;
pub const NSEventTypeKeyDown: NSUInteger = 10;
pub const NSEventTypeKeyUp: NSUInteger = 11;
pub const NSEventTypeFlagsChanged: NSUInteger = 12;
pub const NSEventTypeScrollWheel: NSUInteger = 22;
pub const NSEventTypeOtherMouseDown: NSUInteger = 25;
pub const NSEventTypeOtherMouseUp: NSUInteger = 26;
pub const NSEventTypeOtherMouseDragged: NSUInteger = 27;

/// `NSEventMaskFromType(type)`.
pub const fn event_mask(t: NSUInteger) -> u64 { 1u64 << t }

// NSEventModifierFlags
pub const NSEventModifierFlagShift: NSUInteger = 1 << 17;
pub const NSEventModifierFlagControl: NSUInteger = 1 << 18;
pub const NSEventModifierFlagOption: NSUInteger = 1 << 19;
pub const NSEventModifierFlagCommand: NSUInteger = 1 << 20;

/// `NSEventPhaseCancelled`.
pub const NSEventPhaseCancelled: NSUInteger = 1 << 4;
/// `NSEventSubtypeTabletPoint` (`NSEventSubtype` is a `short`).
pub const NSEventSubtypeTabletPoint: i16 = 1;

// Carbon virtual key codes (HIToolbox/Events.h)
pub const kVK_ANSI_A: u16 = 0x00;
pub const kVK_ANSI_S: u16 = 0x01;
pub const kVK_ANSI_D: u16 = 0x02;
pub const kVK_ANSI_F: u16 = 0x03;
pub const kVK_ANSI_H: u16 = 0x04;
pub const kVK_ANSI_G: u16 = 0x05;
pub const kVK_ANSI_Z: u16 = 0x06;
pub const kVK_ANSI_X: u16 = 0x07;
pub const kVK_ANSI_C: u16 = 0x08;
pub const kVK_ANSI_V: u16 = 0x09;
pub const kVK_ISO_Section: u16 = 0x0A;
pub const kVK_ANSI_B: u16 = 0x0B;
pub const kVK_ANSI_Q: u16 = 0x0C;
pub const kVK_ANSI_W: u16 = 0x0D;
pub const kVK_ANSI_E: u16 = 0x0E;
pub const kVK_ANSI_R: u16 = 0x0F;
pub const kVK_ANSI_Y: u16 = 0x10;
pub const kVK_ANSI_T: u16 = 0x11;
pub const kVK_ANSI_1: u16 = 0x12;
pub const kVK_ANSI_2: u16 = 0x13;
pub const kVK_ANSI_3: u16 = 0x14;
pub const kVK_ANSI_4: u16 = 0x15;
pub const kVK_ANSI_6: u16 = 0x16;
pub const kVK_ANSI_5: u16 = 0x17;
pub const kVK_ANSI_Equal: u16 = 0x18;
pub const kVK_ANSI_9: u16 = 0x19;
pub const kVK_ANSI_7: u16 = 0x1A;
pub const kVK_ANSI_Minus: u16 = 0x1B;
pub const kVK_ANSI_8: u16 = 0x1C;
pub const kVK_ANSI_0: u16 = 0x1D;
pub const kVK_ANSI_RightBracket: u16 = 0x1E;
pub const kVK_ANSI_O: u16 = 0x1F;
pub const kVK_ANSI_U: u16 = 0x20;
pub const kVK_ANSI_LeftBracket: u16 = 0x21;
pub const kVK_ANSI_I: u16 = 0x22;
pub const kVK_ANSI_P: u16 = 0x23;
pub const kVK_Return: u16 = 0x24;
pub const kVK_ANSI_L: u16 = 0x25;
pub const kVK_ANSI_J: u16 = 0x26;
pub const kVK_ANSI_Quote: u16 = 0x27;
pub const kVK_ANSI_K: u16 = 0x28;
pub const kVK_ANSI_Semicolon: u16 = 0x29;
pub const kVK_ANSI_Backslash: u16 = 0x2A;
pub const kVK_ANSI_Comma: u16 = 0x2B;
pub const kVK_ANSI_Slash: u16 = 0x2C;
pub const kVK_ANSI_N: u16 = 0x2D;
pub const kVK_ANSI_M: u16 = 0x2E;
pub const kVK_ANSI_Period: u16 = 0x2F;
pub const kVK_Tab: u16 = 0x30;
pub const kVK_Space: u16 = 0x31;
pub const kVK_ANSI_Grave: u16 = 0x32;
pub const kVK_Delete: u16 = 0x33;
pub const kVK_Escape: u16 = 0x35;
pub const kVK_RightCommand: u16 = 0x36;
pub const kVK_Command: u16 = 0x37;
pub const kVK_Shift: u16 = 0x38;
pub const kVK_CapsLock: u16 = 0x39;
pub const kVK_Option: u16 = 0x3A;
pub const kVK_Control: u16 = 0x3B;
pub const kVK_RightShift: u16 = 0x3C;
pub const kVK_RightOption: u16 = 0x3D;
pub const kVK_RightControl: u16 = 0x3E;
pub const kVK_F17: u16 = 0x40;
pub const kVK_ANSI_KeypadDecimal: u16 = 0x41;
pub const kVK_ANSI_KeypadMultiply: u16 = 0x43;
pub const kVK_ANSI_KeypadPlus: u16 = 0x45;
pub const kVK_ANSI_KeypadClear: u16 = 0x47;
pub const kVK_ANSI_KeypadDivide: u16 = 0x4B;
pub const kVK_ANSI_KeypadEnter: u16 = 0x4C;
pub const kVK_ANSI_KeypadMinus: u16 = 0x4E;
pub const kVK_F18: u16 = 0x4F;
pub const kVK_F19: u16 = 0x50;
pub const kVK_ANSI_KeypadEquals: u16 = 0x51;
pub const kVK_ANSI_Keypad0: u16 = 0x52;
pub const kVK_ANSI_Keypad1: u16 = 0x53;
pub const kVK_ANSI_Keypad2: u16 = 0x54;
pub const kVK_ANSI_Keypad3: u16 = 0x55;
pub const kVK_ANSI_Keypad4: u16 = 0x56;
pub const kVK_ANSI_Keypad5: u16 = 0x57;
pub const kVK_ANSI_Keypad6: u16 = 0x58;
pub const kVK_ANSI_Keypad7: u16 = 0x59;
pub const kVK_F20: u16 = 0x5A;
pub const kVK_ANSI_Keypad8: u16 = 0x5B;
pub const kVK_ANSI_Keypad9: u16 = 0x5C;
pub const kVK_F5: u16 = 0x60;
pub const kVK_F6: u16 = 0x61;
pub const kVK_F7: u16 = 0x62;
pub const kVK_F3: u16 = 0x63;
pub const kVK_F8: u16 = 0x64;
pub const kVK_F9: u16 = 0x65;
pub const kVK_F11: u16 = 0x67;
pub const kVK_F13: u16 = 0x69;
pub const kVK_F16: u16 = 0x6A;
pub const kVK_F14: u16 = 0x6B;
pub const kVK_F10: u16 = 0x6D;
pub const kVK_F12: u16 = 0x6F;
pub const kVK_F15: u16 = 0x71;
pub const kVK_Help: u16 = 0x72;
pub const kVK_Home: u16 = 0x73;
pub const kVK_PageUp: u16 = 0x74;
pub const kVK_ForwardDelete: u16 = 0x75;
pub const kVK_F4: u16 = 0x76;
pub const kVK_End: u16 = 0x77;
pub const kVK_F2: u16 = 0x78;
pub const kVK_PageDown: u16 = 0x79;
pub const kVK_F1: u16 = 0x7A;
pub const kVK_LeftArrow: u16 = 0x7B;
pub const kVK_RightArrow: u16 = 0x7C;
pub const kVK_DownArrow: u16 = 0x7D;
pub const kVK_UpArrow: u16 = 0x7E;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_layouts() {
        assert_eq!(core::mem::size_of::<CGRect>(), 32);
        assert_eq!(core::mem::offset_of!(CGRect, size), 16);
        assert_eq!(core::mem::size_of::<NSRange>(), 16);
    }
}
