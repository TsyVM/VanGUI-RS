//! Objective-C runtime (libobjc) for the Apple backends (macOS platform, Metal
//! renderer), written by hand: the C++ backends are Objective-C++ compiled
//! with ARC; here every message is an `objc_msgSend` cast to the method's C
//! signature ([`msg_send!`](crate::msg_send)), objects are retained / released
//! explicitly, classes the backends subclass are registered at run time, and
//! the one block the macOS backend hands AppKit is a hand-built block literal
//! ([`GlobalBlock`]).
//!
//! Struct returns: a method returning a struct larger than 16 bytes (`NSRect`)
//! goes through `objc_msgSend_stret` on x86-64 ([`msg_send_stret!`](crate::msg_send_stret));
//! arm64 has a single `objc_msgSend` for everything.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code)]

use core::ffi::{c_char, c_void, CStr};

/// `id`.
pub type Id = *mut c_void;
/// `Class`.
pub type Class = *mut c_void;
/// `SEL`.
pub type Sel = *const c_void;
/// `Ivar`.
pub type Ivar = *mut c_void;
/// `Protocol *`.
pub type Protocol = *mut c_void;
/// `IMP` (any method implementation, cast to its real signature).
pub type Imp = unsafe extern "C" fn();
pub type NSInteger = isize;
pub type NSUInteger = usize;
pub type CGFloat = f64;

/// `BOOL`: `bool` on arm64, `signed char` on x86-64.
#[cfg(target_arch = "aarch64")]
pub type BOOL = bool;
#[cfg(not(target_arch = "aarch64"))]
pub type BOOL = i8;

#[cfg(target_arch = "aarch64")]
pub const YES: BOOL = true;
#[cfg(target_arch = "aarch64")]
pub const NO: BOOL = false;
#[cfg(not(target_arch = "aarch64"))]
pub const YES: BOOL = 1;
#[cfg(not(target_arch = "aarch64"))]
pub const NO: BOOL = 0;

/// The type encoding of `BOOL` (for `class_addMethod` signatures).
#[cfg(target_arch = "aarch64")]
pub const BOOL_ENCODING: &str = "B";
#[cfg(not(target_arch = "aarch64"))]
pub const BOOL_ENCODING: &str = "c";

/// `BOOL` → `bool`.
#[cfg(target_arch = "aarch64")]
pub fn is_yes(b: BOOL) -> bool { b }
#[cfg(not(target_arch = "aarch64"))]
pub fn is_yes(b: BOOL) -> bool { b != 0 }

/// `bool` → `BOOL`.
pub fn to_bool(b: bool) -> BOOL { if b { YES } else { NO } }

/// `struct objc_super` (for `objc_msgSendSuper`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct objc_super {
    pub receiver: Id,
    pub super_class: Class,
}

#[link(name = "objc", kind = "dylib")]
extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Class;
    pub fn objc_getProtocol(name: *const c_char) -> Protocol;
    pub fn sel_registerName(name: *const c_char) -> Sel;
    /// Declared without a signature: always called through a cast ([`msg_send!`](crate::msg_send)).
    pub fn objc_msgSend();
    /// `objc_msgSendSuper(struct objc_super*, SEL, ...)`, called through a cast.
    pub fn objc_msgSendSuper();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_stret();
    pub fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra_bytes: usize) -> Class;
    pub fn objc_registerClassPair(cls: Class);
    pub fn class_addMethod(cls: Class, name: Sel, imp: Imp, types: *const c_char) -> BOOL;
    pub fn class_addProtocol(cls: Class, protocol: Protocol) -> BOOL;
    pub fn class_addIvar(cls: Class, name: *const c_char, size: usize, alignment: u8, types: *const c_char) -> BOOL;
    pub fn class_getInstanceVariable(cls: Class, name: *const c_char) -> Ivar;
    pub fn class_getSuperclass(cls: Class) -> Class;
    pub fn ivar_getOffset(v: Ivar) -> isize;
    pub fn object_getClass(obj: Id) -> Class;
    // Zeroing weak references (what ARC's __weak compiles to).
    pub fn objc_storeWeak(location: *mut Id, obj: Id) -> Id;
    pub fn objc_loadWeakRetained(location: *mut Id) -> Id;
    pub fn objc_destroyWeak(location: *mut Id);
    // @autoreleasepool.
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// `[obj sel]` with the method's C signature:
/// `msg_send!(obj, sel, arg: Type, ... => Ret)`.
///
/// The caller states the exact C types of the arguments and the result
/// (`BOOL`, `NSUInteger`, by-value structs...); the macro casts
/// `objc_msgSend` to that signature. Must be used inside `unsafe`.
#[macro_export]
macro_rules! msg_send {
    ($obj:expr, $sel:expr $(, $a:expr ; $t:ty)* => $r:ty) => {{
        let f: unsafe extern "C" fn($crate::backends::sys::objc::Id, $crate::backends::sys::objc::Sel $(, $t)*) -> $r =
            ::core::mem::transmute($crate::backends::sys::objc::objc_msgSend as unsafe extern "C" fn());
        f($obj as $crate::backends::sys::objc::Id, $sel $(, $a)*)
    }};
}

/// [`msg_send!`] for methods returning a struct larger than 16 bytes (`NSRect`):
/// `objc_msgSend_stret` on x86-64, `objc_msgSend` on arm64.
#[macro_export]
macro_rules! msg_send_stret {
    ($obj:expr, $sel:expr $(, $a:expr ; $t:ty)* => $r:ty) => {{
        #[cfg(target_arch = "x86_64")]
        let f: unsafe extern "C" fn($crate::backends::sys::objc::Id, $crate::backends::sys::objc::Sel $(, $t)*) -> $r =
            ::core::mem::transmute($crate::backends::sys::objc::objc_msgSend_stret as unsafe extern "C" fn());
        #[cfg(not(target_arch = "x86_64"))]
        let f: unsafe extern "C" fn($crate::backends::sys::objc::Id, $crate::backends::sys::objc::Sel $(, $t)*) -> $r =
            ::core::mem::transmute($crate::backends::sys::objc::objc_msgSend as unsafe extern "C" fn());
        f($obj as $crate::backends::sys::objc::Id, $sel $(, $a)*)
    }};
}

/// `[super sel ...]` from a method of class `cls` on `obj`.
#[macro_export]
macro_rules! msg_send_super {
    ($obj:expr, $cls:expr, $sel:expr $(, $a:expr ; $t:ty)* => $r:ty) => {{
        let sup = $crate::backends::sys::objc::objc_super { receiver: $obj, super_class: $crate::backends::sys::objc::class_getSuperclass($cls) };
        let f: unsafe extern "C" fn(*const $crate::backends::sys::objc::objc_super, $crate::backends::sys::objc::Sel $(, $t)*) -> $r =
            ::core::mem::transmute($crate::backends::sys::objc::objc_msgSendSuper as unsafe extern "C" fn());
        f(&sup, $sel $(, $a)*)
    }};
}

/// `@selector(name)`.
pub fn sel(name: &CStr) -> Sel {
    // SAFETY: a NUL-terminated selector name.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// `objc_getClass(name)` (null when the class is not loaded).
pub fn class(name: &CStr) -> Class {
    // SAFETY: a NUL-terminated class name.
    unsafe { objc_getClass(name.as_ptr()) }
}

/// `[obj retain]` (null-safe).
///
/// # Safety
/// `obj` is a live object or null.
pub unsafe fn retain(obj: Id) -> Id {
    if obj.is_null() {
        return obj;
    }
    // SAFETY: per the caller's contract.
    unsafe { msg_send!(obj, sel(c"retain") => Id) }
}

/// `[obj release]` (null-safe).
///
/// # Safety
/// `obj` is an object the caller owns a reference to, or null.
pub unsafe fn release(obj: Id) {
    if !obj.is_null() {
        // SAFETY: per the caller's contract.
        unsafe { msg_send!(obj, sel(c"release") => ()) };
    }
}

/// Releases `*obj` and clears it (`obj = nil` under ARC).
///
/// # Safety
/// `*obj` is an owned reference or null.
pub unsafe fn clear(obj: &mut Id) {
    // SAFETY: per the caller's contract.
    unsafe { release(*obj) };
    *obj = core::ptr::null_mut();
}

/// `@autoreleasepool { f() }`.
pub fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: a push / pop pair around `f` on this thread.
    let pool = unsafe { objc_autoreleasePoolPush() };
    let r = f();
    // SAFETY: the pool pushed above.
    unsafe { objc_autoreleasePoolPop(pool) };
    r
}

/// `[NSString stringWithUTF8String:]` (autoreleased; null for an interior NUL
/// or invalid input).
///
/// # Safety
/// Foundation is loaded; call inside an autorelease pool.
pub unsafe fn nsstring(s: &str) -> Id {
    let c = crate::backends::sys::cstr(s);
    // SAFETY: per the caller's contract; NUL-terminated UTF-8.
    unsafe { msg_send!(class(c"NSString"), sel(c"stringWithUTF8String:"), c.as_ptr(); *const c_char => Id) }
}

/// The UTF-8 text of an `NSString` (empty for nil).
///
/// # Safety
/// `s` is a live `NSString` or nil; call inside an autorelease pool.
pub unsafe fn nsstring_to_string(s: Id) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: per the caller's contract; UTF8String is NUL-terminated (or null).
    unsafe {
        let p = msg_send!(s, sel(c"UTF8String") => *const c_char);
        if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

/// A class registered at run time: `objc_allocateClassPair` + methods +
/// protocols + ivars + `objc_registerClassPair`, or the existing class of that
/// name (a second backend instance reuses it).
pub struct ClassBuilder {
    cls: Class,
}

impl ClassBuilder {
    /// None when the class already exists (use [`class`]) or `superclass` is not loaded.
    ///
    /// # Safety
    /// `superclass` is null or a class object of the Objective-C runtime (from [`class`]).
    pub unsafe fn new(name: &CStr, superclass: Class) -> Option<ClassBuilder> {
        if superclass.is_null() || !class(name).is_null() {
            return None;
        }
        // SAFETY: a loaded superclass and a NUL-terminated name.
        let cls = unsafe { objc_allocateClassPair(superclass, name.as_ptr(), 0) };
        if cls.is_null() { None } else { Some(ClassBuilder { cls }) }
    }

    /// `class_addMethod`: `imp` must have the C signature `types` describes
    /// (`self`, `_cmd`, then the arguments).
    ///
    /// # Safety
    /// `imp`'s real signature matches `types` and the selector's callers.
    pub unsafe fn method(&mut self, name: &CStr, imp: Imp, types: &CStr) -> &mut Self {
        // SAFETY: a class being built; per the caller's contract.
        unsafe { class_addMethod(self.cls, sel(name), imp, types.as_ptr()) };
        self
    }

    /// `class_addProtocol` (skipped when the protocol is not loaded).
    pub fn protocol(&mut self, name: &CStr) -> &mut Self {
        // SAFETY: a class being built; a NUL-terminated protocol name.
        unsafe {
            let p = objc_getProtocol(name.as_ptr());
            if !p.is_null() {
                class_addProtocol(self.cls, p);
            }
        }
        self
    }

    /// A pointer-sized instance variable (`void*`).
    pub fn pointer_ivar(&mut self, name: &CStr) -> &mut Self {
        // SAFETY: a class being built (ivars must be added before registration).
        unsafe {
            class_addIvar(self.cls, name.as_ptr(), core::mem::size_of::<*mut c_void>(), core::mem::align_of::<*mut c_void>().trailing_zeros() as u8,
                          c"^v".as_ptr())
        };
        self
    }

    /// `objc_registerClassPair`.
    pub fn register(self) -> Class {
        // SAFETY: a fully built class pair.
        unsafe { objc_registerClassPair(self.cls) };
        self.cls
    }
}

/// The address of instance variable `name` of `obj` (a `void*` slot).
///
/// # Safety
/// `obj` is a live instance of a class that has the ivar `name` of pointer size.
pub unsafe fn ivar_slot(obj: Id, name: &CStr) -> *mut *mut c_void {
    // SAFETY: per the caller's contract.
    unsafe {
        let v = class_getInstanceVariable(object_getClass(obj), name.as_ptr());
        if v.is_null() {
            return core::ptr::null_mut();
        }
        (obj as *mut u8).offset(ivar_getOffset(v)) as *mut *mut c_void
    }
}

/// A zeroing weak reference (`__weak id`), heap-allocated so the runtime can
/// clear it when the object goes away.
pub struct WeakRef {
    slot: Box<core::cell::UnsafeCell<Id>>,
}

impl WeakRef {
    pub fn new() -> WeakRef { WeakRef { slot: Box::new(core::cell::UnsafeCell::new(core::ptr::null_mut())) } }

    /// `slot = obj`.
    ///
    /// # Safety
    /// `obj` is a live object or null.
    pub unsafe fn set(&self, obj: Id) {
        // SAFETY: the slot is a stable heap address owned by this value.
        unsafe { objc_storeWeak(self.slot.get(), obj) };
    }

    /// A new (+1) reference to the object, or null when it is gone: release it.
    pub fn load_retained(&self) -> Id {
        // SAFETY: the slot was initialised by `new` / `set`.
        unsafe { objc_loadWeakRetained(self.slot.get()) }
    }
}

impl Default for WeakRef {
    fn default() -> Self { WeakRef::new() }
}

impl Drop for WeakRef {
    fn drop(&mut self) {
        // SAFETY: the slot was initialised by `new` / `set`.
        unsafe { objc_destroyWeak(self.slot.get()) };
    }
}

// ---------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------

#[link(name = "System", kind = "dylib")]
extern "C" {
    /// The isa of a global block (libclosure).
    static _NSConcreteGlobalBlock: [usize; 32];
}

const BLOCK_IS_GLOBAL: i32 = 1 << 28;
const BLOCK_HAS_SIGNATURE: i32 = 1 << 30;

/// `struct Block_descriptor_1` + signature (no copy / dispose helpers).
#[repr(C)]
pub struct BlockDescriptor {
    reserved: usize,
    size: usize,
    signature: *const c_char,
}

/// A block literal with extra captured data after the standard header,
/// flagged *global*: `Block_copy` returns it unchanged and `Block_release`
/// ignores it, so its memory is the owner's (keep it alive, at a stable
/// address, until whoever holds the block has let it go).
#[repr(C)]
pub struct GlobalBlock<T> {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: Imp,
    descriptor: *const BlockDescriptor,
    /// Captured data, read by `invoke` through its first argument.
    pub context: T,
}

impl<T> GlobalBlock<T> {
    /// `invoke` receives `*mut GlobalBlock<T>` first, then the block's
    /// arguments; `descriptor` gives the size and the Objective-C type
    /// signature (e.g. `@16@?0@8` for `id (^)(id)`).
    ///
    /// # Safety
    /// `invoke`'s real signature matches the block type the receiver expects.
    pub unsafe fn new(invoke: Imp, descriptor: &'static BlockDescriptor, context: T) -> Box<GlobalBlock<T>> {
        Box::new(GlobalBlock {
            // The address of the runtime's global-block isa (taking it is safe).
            isa: core::ptr::addr_of!(_NSConcreteGlobalBlock) as *const c_void,
            flags: BLOCK_IS_GLOBAL | BLOCK_HAS_SIGNATURE,
            reserved: 0,
            invoke,
            descriptor,
            context,
        })
    }

    /// The block as an object pointer (what a `^(...)` parameter takes).
    pub fn as_id(&self) -> Id { self as *const GlobalBlock<T> as Id }
}

impl BlockDescriptor {
    /// A descriptor for a `GlobalBlock<T>` with Objective-C type signature `signature`.
    pub const fn new<T>(signature: &'static CStr) -> BlockDescriptor {
        BlockDescriptor { reserved: 0, size: core::mem::size_of::<GlobalBlock<T>>(), signature: signature.as_ptr() }
    }
}

// SAFETY: the descriptor is immutable static data.
unsafe impl Sync for BlockDescriptor {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_and_super_layouts() {
        // Block_layout: isa, flags, reserved, invoke, descriptor, then captures.
        assert_eq!(core::mem::offset_of!(GlobalBlock<usize>, invoke), 16);
        assert_eq!(core::mem::offset_of!(GlobalBlock<usize>, descriptor), 24);
        assert_eq!(core::mem::offset_of!(GlobalBlock<usize>, context), 32);
        assert_eq!(core::mem::size_of::<BlockDescriptor>(), 24);
        assert_eq!(core::mem::size_of::<objc_super>(), 16);
    }
}
