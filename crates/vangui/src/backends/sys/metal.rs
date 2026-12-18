//! Metal declarations for the Metal renderer (macOS / iOS): the structures
//! passed by value, the enum values it uses, and the framework link. Values
//! follow the Metal headers of the Apple SDKs (not compiled against here: no
//! Apple SDK on the porting machine; the structs are pinned by the layout test).

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code)]

use super::objc::{Id, NSInteger, NSUInteger};

#[link(name = "Metal", kind = "framework")]
extern "C" {
    /// The system's default GPU (for applications; the renderer takes the device it is given).
    pub fn MTLCreateSystemDefaultDevice() -> Id;
}

#[link(name = "Foundation", kind = "framework")]
extern "C" {}

/// `MTLViewport`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MTLViewport {
    pub originX: f64,
    pub originY: f64,
    pub width: f64,
    pub height: f64,
    pub znear: f64,
    pub zfar: f64,
}

/// `MTLScissorRect`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MTLScissorRect {
    pub x: NSUInteger,
    pub y: NSUInteger,
    pub width: NSUInteger,
    pub height: NSUInteger,
}

/// `MTLOrigin`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MTLOrigin {
    pub x: NSUInteger,
    pub y: NSUInteger,
    pub z: NSUInteger,
}

/// `MTLSize`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MTLSize {
    pub width: NSUInteger,
    pub height: NSUInteger,
    pub depth: NSUInteger,
}

/// `MTLRegion`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MTLRegion {
    pub origin: MTLOrigin,
    pub size: MTLSize,
}

/// `MTLRegionMake2D`.
pub const fn region_2d(x: NSUInteger, y: NSUInteger, width: NSUInteger, height: NSUInteger) -> MTLRegion {
    MTLRegion { origin: MTLOrigin { x, y, z: 0 }, size: MTLSize { width, height, depth: 1 } }
}

pub type MTLPixelFormat = NSUInteger;
pub const MTLPixelFormatInvalid: MTLPixelFormat = 0;
pub const MTLPixelFormatRGBA8Unorm: MTLPixelFormat = 70;
pub const MTLPixelFormatBGRA8Unorm: MTLPixelFormat = 80;

/// `MTLLanguageVersion2_0` (`(2 << 16) + 0`).
pub const MTLLanguageVersion2_0: NSUInteger = 2 << 16;
pub const MTLVertexFormatUChar4: NSUInteger = 3;
pub const MTLVertexFormatFloat2: NSUInteger = 29;
pub const MTLVertexStepFunctionPerVertex: NSUInteger = 1;
pub const MTLBlendOperationAdd: NSUInteger = 0;
pub const MTLBlendFactorOne: NSUInteger = 1;
pub const MTLBlendFactorSourceAlpha: NSUInteger = 4;
pub const MTLBlendFactorOneMinusSourceAlpha: NSUInteger = 5;
pub const MTLCompareFunctionAlways: NSUInteger = 7;
pub const MTLSamplerMinMagFilterNearest: NSUInteger = 0;
pub const MTLSamplerMinMagFilterLinear: NSUInteger = 1;
pub const MTLSamplerMipFilterNotMipmapped: NSUInteger = 0;
pub const MTLSamplerAddressModeClampToEdge: NSUInteger = 0;
pub const MTLTextureUsageShaderRead: NSUInteger = 0x0001;
pub const MTLStorageModeShared: NSUInteger = 0;
pub const MTLStorageModeManaged: NSUInteger = 1;
/// `MTLResourceStorageModeShared` (`MTLStorageModeShared << MTLResourceStorageModeShift`).
pub const MTLResourceStorageModeShared: NSUInteger = 0;
pub const MTLCullModeNone: NSUInteger = 0;
pub const MTLPrimitiveTypeTriangle: NSUInteger = 3;
pub const MTLIndexTypeUInt32: NSUInteger = 1;

/// `NSInteger` for `baseVertex:`.
pub type BaseVertex = NSInteger;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts() {
        assert_eq!(core::mem::size_of::<MTLViewport>(), 48);
        assert_eq!(core::mem::size_of::<MTLScissorRect>(), 32);
        assert_eq!(core::mem::size_of::<MTLRegion>(), 48);
        assert_eq!(core::mem::offset_of!(MTLRegion, size), 24);
        assert_eq!(region_2d(1, 2, 3, 4), MTLRegion { origin: MTLOrigin { x: 1, y: 2, z: 0 }, size: MTLSize { width: 3, height: 4, depth: 1 } });
    }
}
