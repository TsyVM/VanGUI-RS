//! Direct3D common declarations (d3dcommon.h, d3dcompiler.h) and the HLSL
//! compiler entry point (d3dcompiler_47.dll, present on every Windows 10+).

use core::ffi::{c_char, c_void};

use super::vtbl;
use super::{ComPtr, VoidPtr, HRESULT};

pub type D3D_FEATURE_LEVEL = u32;
pub const D3D_FEATURE_LEVEL_9_1: D3D_FEATURE_LEVEL = 0x9100;
pub const D3D_FEATURE_LEVEL_9_3: D3D_FEATURE_LEVEL = 0x9300;
pub const D3D_FEATURE_LEVEL_10_0: D3D_FEATURE_LEVEL = 0xA000;
pub const D3D_FEATURE_LEVEL_10_1: D3D_FEATURE_LEVEL = 0xA100;
pub const D3D_FEATURE_LEVEL_11_0: D3D_FEATURE_LEVEL = 0xB000;

pub type D3D_DRIVER_TYPE = u32;
pub const D3D_DRIVER_TYPE_UNKNOWN: D3D_DRIVER_TYPE = 0;
pub const D3D_DRIVER_TYPE_HARDWARE: D3D_DRIVER_TYPE = 1;
pub const D3D_DRIVER_TYPE_REFERENCE: D3D_DRIVER_TYPE = 2;
pub const D3D_DRIVER_TYPE_NULL: D3D_DRIVER_TYPE = 3;
pub const D3D_DRIVER_TYPE_SOFTWARE: D3D_DRIVER_TYPE = 4;
pub const D3D_DRIVER_TYPE_WARP: D3D_DRIVER_TYPE = 5;

pub const D3D_PRIMITIVE_TOPOLOGY_UNDEFINED: u32 = 0;
pub const D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

pub const D3D_SRV_DIMENSION_TEXTURE2D: u32 = 4;

pub const D3DCOMPILE_OPTIMIZATION_LEVEL3: u32 = 1 << 15;

#[repr(C)]
pub struct D3D_SHADER_MACRO {
    pub Name: *const c_char,
    pub Definition: *const c_char,
}

#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
extern "system" {
    pub fn D3DCompile(src: *const c_void, src_size: usize, source_name: *const c_char, defines: *const D3D_SHADER_MACRO,
                      include: VoidPtr, entry: *const c_char, target: *const c_char, flags1: u32, flags2: u32, code: *mut VoidPtr,
                      errors: *mut VoidPtr) -> HRESULT;
}

/// A compiled shader (`ID3DBlob` / `ID3D10Blob`).
pub struct Blob(pub ComPtr);

impl Blob {
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: GetBufferPointer / GetBufferSize describe the blob's live buffer.
        unsafe {
            let p = crate::com_call!(self.0.as_ptr(), vtbl::id3d10blob::GET_BUFFER_POINTER, fn() -> *mut c_void);
            let n = crate::com_call!(self.0.as_ptr(), vtbl::id3d10blob::GET_BUFFER_SIZE, fn() -> usize);
            if p.is_null() { &[] } else { core::slice::from_raw_parts(p as *const u8, n) }
        }
    }
}

/// Compiles HLSL `source` (`entry`, `profile`) at optimization level 3; the
/// error text on failure.
pub fn compile(source: &str, name: &str, entry: &str, profile: &str) -> Result<Blob, String> {
    compile_with(source, Some(name), entry, profile, D3DCOMPILE_OPTIMIZATION_LEVEL3)
}

/// [`compile`] with the compile `flags` and an optional source name, for C++
/// callers that pass their own flags (0 = the default optimization level) or
/// no name.
pub fn compile_with(source: &str, name: Option<&str>, entry: &str, profile: &str, flags: u32) -> Result<Blob, String> {
    let name = name.map(super::cstr);
    let (entry, profile) = (super::cstr(entry), super::cstr(profile));
    let mut code: VoidPtr = core::ptr::null_mut();
    let mut errors: VoidPtr = core::ptr::null_mut();
    // SAFETY: valid source buffer and C strings; out pointers receive owned blobs.
    let hr = unsafe {
        D3DCompile(source.as_ptr() as *const c_void, source.len(), name.as_ref().map_or(core::ptr::null(), |n| n.as_ptr()),
                   core::ptr::null(), core::ptr::null_mut(), entry.as_ptr(), profile.as_ptr(), flags, 0, &mut code, &mut errors)
    };
    // SAFETY: owned references from D3DCompile.
    let (code, errors) = unsafe { (ComPtr::from_raw(code), ComPtr::from_raw(errors)) };
    match (super::succeeded(hr), code) {
        (true, Some(c)) => Ok(Blob(c)),
        _ => Err(errors.map(|e| String::from_utf8_lossy(Blob(e).bytes()).trim_end_matches('\0').to_string())
            .unwrap_or_else(|| format!("D3DCompile failed (0x{hr:08X})"))),
    }
}
