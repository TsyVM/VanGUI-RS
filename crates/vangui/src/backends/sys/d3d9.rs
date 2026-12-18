//! Direct3D 9 declarations (d3d9.h, d3d9types.h, d3d9caps.h): structures,
//! constants, `Direct3DCreate9`, and typed wrappers over `IDirect3D9`,
//! `IDirect3DDevice9` and the resource interfaces the renderer uses.

use core::ffi::c_void;

use super::vtbl::idirect3ddevice9 as dev;
use super::win32::{BOOL, HWND, RECT};
use super::{VoidPtr, HRESULT};
use crate::com_call;

type P = VoidPtr;

pub type D3DCOLOR = u32;
pub type D3DFORMAT = u32;

pub const D3D_SDK_VERSION: u32 = 32;
pub const D3D_OK: HRESULT = 0;
pub const D3DADAPTER_DEFAULT: u32 = 0;

/// `MAKE_D3DHRESULT(code)`: facility 0x876, severity error.
pub const fn make_d3dhresult(code: u32) -> HRESULT { ((1u32 << 31) | (0x876 << 16) | code) as HRESULT }
pub const D3DERR_DEVICELOST: HRESULT = make_d3dhresult(2152);
pub const D3DERR_DEVICENOTRESET: HRESULT = make_d3dhresult(2153);
pub const D3DERR_INVALIDCALL: HRESULT = make_d3dhresult(2156);

// Device types / creation flags
pub const D3DDEVTYPE_HAL: u32 = 1;
pub const D3DDEVTYPE_REF: u32 = 2;
pub const D3DCREATE_FPU_PRESERVE: u32 = 0x2;
pub const D3DCREATE_MULTITHREADED: u32 = 0x4;
pub const D3DCREATE_SOFTWARE_VERTEXPROCESSING: u32 = 0x20;
pub const D3DCREATE_HARDWARE_VERTEXPROCESSING: u32 = 0x40;
pub const D3DDEVCAPS2_CAN_STRETCHRECT_FROM_TEXTURES: u32 = 0x10;

// Formats
pub const D3DFMT_UNKNOWN: D3DFORMAT = 0;
pub const D3DFMT_A8R8G8B8: D3DFORMAT = 21;
pub const D3DFMT_X8R8G8B8: D3DFORMAT = 22;
pub const D3DFMT_A8B8G8R8: D3DFORMAT = 32;
pub const D3DFMT_D24S8: D3DFORMAT = 75;
pub const D3DFMT_D16: D3DFORMAT = 80;
pub const D3DFMT_INDEX16: D3DFORMAT = 101;
pub const D3DFMT_INDEX32: D3DFORMAT = 102;

// Pools / usage / locking
pub const D3DPOOL_DEFAULT: u32 = 0;
pub const D3DPOOL_MANAGED: u32 = 1;
pub const D3DPOOL_SYSTEMMEM: u32 = 2;
pub const D3DUSAGE_RENDERTARGET: u32 = 0x1;
pub const D3DUSAGE_DEPTHSTENCIL: u32 = 0x2;
pub const D3DUSAGE_WRITEONLY: u32 = 0x8;
pub const D3DUSAGE_DYNAMIC: u32 = 0x200;
pub const D3DUSAGE_QUERY_FILTER: u32 = 0x0002_0000;
pub const D3DUSAGE_QUERY_POSTPIXELSHADER_BLENDING: u32 = 0x0008_0000;
pub const D3DLOCK_READONLY: u32 = 0x10;
pub const D3DLOCK_DISCARD: u32 = 0x2000;
pub const D3DRTYPE_TEXTURE: u32 = 3;
pub const D3DMULTISAMPLE_NONE: u32 = 0;

// Flexible vertex format
pub const D3DFVF_XYZ: u32 = 0x002;
pub const D3DFVF_XYZRHW: u32 = 0x004;
pub const D3DFVF_DIFFUSE: u32 = 0x040;
pub const D3DFVF_TEX1: u32 = 0x100;

// Primitives, state blocks, transforms
pub const D3DPT_TRIANGLELIST: u32 = 4;
pub const D3DPT_TRIANGLEFAN: u32 = 6;
pub const D3DSBT_ALL: u32 = 1;
pub const D3DTS_VIEW: u32 = 2;
pub const D3DTS_PROJECTION: u32 = 3;
/// `D3DTS_WORLDMATRIX(0)`.
pub const D3DTS_WORLD: u32 = 256;

// Render states
pub const D3DRS_ZENABLE: u32 = 7;
pub const D3DRS_FILLMODE: u32 = 8;
pub const D3DRS_SHADEMODE: u32 = 9;
pub const D3DRS_ZWRITEENABLE: u32 = 14;
pub const D3DRS_ALPHATESTENABLE: u32 = 15;
pub const D3DRS_SRCBLEND: u32 = 19;
pub const D3DRS_DESTBLEND: u32 = 20;
pub const D3DRS_CULLMODE: u32 = 22;
pub const D3DRS_ALPHABLENDENABLE: u32 = 27;
pub const D3DRS_FOGENABLE: u32 = 28;
pub const D3DRS_SPECULARENABLE: u32 = 29;
pub const D3DRS_RANGEFOGENABLE: u32 = 48;
pub const D3DRS_STENCILENABLE: u32 = 52;
pub const D3DRS_CLIPPING: u32 = 136;
pub const D3DRS_LIGHTING: u32 = 137;
pub const D3DRS_COLORWRITEENABLE: u32 = 168;
pub const D3DRS_BLENDOP: u32 = 171;
pub const D3DRS_SCISSORTESTENABLE: u32 = 174;
pub const D3DRS_SRGBWRITEENABLE: u32 = 194;
pub const D3DRS_SEPARATEALPHABLENDENABLE: u32 = 206;
pub const D3DRS_SRCBLENDALPHA: u32 = 207;
pub const D3DRS_DESTBLENDALPHA: u32 = 208;
pub const D3DRS_BLENDOPALPHA: u32 = 209;
pub const D3DFILL_WIREFRAME: u32 = 2;
pub const D3DFILL_SOLID: u32 = 3;
pub const D3DSHADE_GOURAUD: u32 = 2;
pub const D3DCULL_NONE: u32 = 1;
pub const D3DBLENDOP_ADD: u32 = 1;
pub const D3DBLEND_ZERO: u32 = 1;
pub const D3DBLEND_ONE: u32 = 2;
pub const D3DBLEND_SRCALPHA: u32 = 5;
pub const D3DBLEND_INVSRCALPHA: u32 = 6;

// Texture stages / samplers
pub const D3DTSS_COLOROP: u32 = 1;
pub const D3DTSS_COLORARG1: u32 = 2;
pub const D3DTSS_COLORARG2: u32 = 3;
pub const D3DTSS_ALPHAOP: u32 = 4;
pub const D3DTSS_ALPHAARG1: u32 = 5;
pub const D3DTSS_ALPHAARG2: u32 = 6;
pub const D3DTSS_TEXCOORDINDEX: u32 = 11;
pub const D3DTSS_TEXTURETRANSFORMFLAGS: u32 = 24;
pub const D3DTOP_DISABLE: u32 = 1;
pub const D3DTOP_SELECTARG1: u32 = 2;
pub const D3DTOP_MODULATE: u32 = 4;
pub const D3DTA_DIFFUSE: u32 = 0;
pub const D3DTA_CURRENT: u32 = 1;
pub const D3DTA_TEXTURE: u32 = 2;
pub const D3DTTFF_DISABLE: u32 = 0;
pub const D3DSAMP_ADDRESSU: u32 = 1;
pub const D3DSAMP_ADDRESSV: u32 = 2;
pub const D3DSAMP_MAGFILTER: u32 = 5;
pub const D3DSAMP_MINFILTER: u32 = 6;
pub const D3DSAMP_MIPFILTER: u32 = 7;
pub const D3DSAMP_SRGBTEXTURE: u32 = 11;
pub const D3DTEXF_NONE: u32 = 0;
pub const D3DTEXF_POINT: u32 = 1;
pub const D3DTEXF_LINEAR: u32 = 2;
pub const D3DTADDRESS_CLAMP: u32 = 3;

// Presentation / clearing
pub const D3DSWAPEFFECT_DISCARD: u32 = 1;
pub const D3DSWAPEFFECT_COPY: u32 = 3;
pub const D3DPRESENT_INTERVAL_DEFAULT: u32 = 0;
pub const D3DPRESENT_INTERVAL_ONE: u32 = 1;
pub const D3DPRESENT_INTERVAL_IMMEDIATE: u32 = 0x8000_0000;
pub const D3DPRESENTFLAG_LOCKABLE_BACKBUFFER: u32 = 0x1;
pub const D3DBACKBUFFER_TYPE_MONO: u32 = 0;
pub const D3DCLEAR_TARGET: u32 = 0x1;
pub const D3DCLEAR_ZBUFFER: u32 = 0x2;

/// `D3DCOLOR_ARGB`.
pub const fn d3dcolor_argb(a: u32, r: u32, g: u32, b: u32) -> D3DCOLOR {
    ((a & 0xff) << 24) | ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DVSHADERCAPS2_0 {
    pub Caps: u32,
    pub DynamicFlowControlDepth: i32,
    pub NumTemps: i32,
    pub StaticFlowControlDepth: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DPSHADERCAPS2_0 {
    pub Caps: u32,
    pub DynamicFlowControlDepth: i32,
    pub NumTemps: i32,
    pub StaticFlowControlDepth: i32,
    pub NumInstructionSlots: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DCAPS9 {
    pub DeviceType: u32,
    pub AdapterOrdinal: u32,
    pub Caps: u32,
    pub Caps2: u32,
    pub Caps3: u32,
    pub PresentationIntervals: u32,
    pub CursorCaps: u32,
    pub DevCaps: u32,
    pub PrimitiveMiscCaps: u32,
    pub RasterCaps: u32,
    pub ZCmpCaps: u32,
    pub SrcBlendCaps: u32,
    pub DestBlendCaps: u32,
    pub AlphaCmpCaps: u32,
    pub ShadeCaps: u32,
    pub TextureCaps: u32,
    pub TextureFilterCaps: u32,
    pub CubeTextureFilterCaps: u32,
    pub VolumeTextureFilterCaps: u32,
    pub TextureAddressCaps: u32,
    pub VolumeTextureAddressCaps: u32,
    pub LineCaps: u32,
    pub MaxTextureWidth: u32,
    pub MaxTextureHeight: u32,
    pub MaxVolumeExtent: u32,
    pub MaxTextureRepeat: u32,
    pub MaxTextureAspectRatio: u32,
    pub MaxAnisotropy: u32,
    pub MaxVertexW: f32,
    pub GuardBandLeft: f32,
    pub GuardBandTop: f32,
    pub GuardBandRight: f32,
    pub GuardBandBottom: f32,
    pub ExtentsAdjust: f32,
    pub StencilCaps: u32,
    pub FVFCaps: u32,
    pub TextureOpCaps: u32,
    pub MaxTextureBlendStages: u32,
    pub MaxSimultaneousTextures: u32,
    pub VertexProcessingCaps: u32,
    pub MaxActiveLights: u32,
    pub MaxUserClipPlanes: u32,
    pub MaxVertexBlendMatrices: u32,
    pub MaxVertexBlendMatrixIndex: u32,
    pub MaxPointSize: f32,
    pub MaxPrimitiveCount: u32,
    pub MaxVertexIndex: u32,
    pub MaxStreams: u32,
    pub MaxStreamStride: u32,
    pub VertexShaderVersion: u32,
    pub MaxVertexShaderConst: u32,
    pub PixelShaderVersion: u32,
    pub PixelShader1xMaxValue: f32,
    pub DevCaps2: u32,
    pub MaxNpatchTessellationLevel: f32,
    pub Reserved5: u32,
    pub MasterAdapterOrdinal: u32,
    pub AdapterOrdinalInGroup: u32,
    pub NumberOfAdaptersInGroup: u32,
    pub DeclTypes: u32,
    pub NumSimultaneousRTs: u32,
    pub StretchRectFilterCaps: u32,
    pub VS20Caps: D3DVSHADERCAPS2_0,
    pub PS20Caps: D3DPSHADERCAPS2_0,
    pub VertexTextureFilterCaps: u32,
    pub MaxVShaderInstructionsExecuted: u32,
    pub MaxPShaderInstructionsExecuted: u32,
    pub MaxVertexShader30InstructionSlots: u32,
    pub MaxPixelShader30InstructionSlots: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3DPRESENT_PARAMETERS {
    pub BackBufferWidth: u32,
    pub BackBufferHeight: u32,
    pub BackBufferFormat: D3DFORMAT,
    pub BackBufferCount: u32,
    pub MultiSampleType: u32,
    pub MultiSampleQuality: u32,
    pub SwapEffect: u32,
    pub hDeviceWindow: HWND,
    pub Windowed: BOOL,
    pub EnableAutoDepthStencil: BOOL,
    pub AutoDepthStencilFormat: D3DFORMAT,
    pub Flags: u32,
    pub FullScreen_RefreshRateInHz: u32,
    pub PresentationInterval: u32,
}

impl Default for D3DPRESENT_PARAMETERS {
    fn default() -> Self {
        D3DPRESENT_PARAMETERS {
            BackBufferWidth: 0,
            BackBufferHeight: 0,
            BackBufferFormat: 0,
            BackBufferCount: 0,
            MultiSampleType: 0,
            MultiSampleQuality: 0,
            SwapEffect: 0,
            hDeviceWindow: core::ptr::null_mut(),
            Windowed: 0,
            EnableAutoDepthStencil: 0,
            AutoDepthStencilFormat: 0,
            Flags: 0,
            FullScreen_RefreshRateInHz: 0,
            PresentationInterval: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DDISPLAYMODE {
    pub Width: u32,
    pub Height: u32,
    pub RefreshRate: u32,
    pub Format: D3DFORMAT,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3DDEVICE_CREATION_PARAMETERS {
    pub AdapterOrdinal: u32,
    pub DeviceType: u32,
    pub hFocusWindow: HWND,
    pub BehaviorFlags: u32,
}

impl Default for D3DDEVICE_CREATION_PARAMETERS {
    fn default() -> Self { D3DDEVICE_CREATION_PARAMETERS { AdapterOrdinal: 0, DeviceType: 0, hFocusWindow: core::ptr::null_mut(), BehaviorFlags: 0 } }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3DLOCKED_RECT {
    pub Pitch: i32,
    pub pBits: *mut c_void,
}

impl Default for D3DLOCKED_RECT {
    fn default() -> Self { D3DLOCKED_RECT { Pitch: 0, pBits: core::ptr::null_mut() } }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DSURFACE_DESC {
    pub Format: D3DFORMAT,
    pub Type: u32,
    pub Usage: u32,
    pub Pool: u32,
    pub MultiSampleType: u32,
    pub MultiSampleQuality: u32,
    pub Width: u32,
    pub Height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3DVIEWPORT9 {
    pub X: u32,
    pub Y: u32,
    pub Width: u32,
    pub Height: u32,
    pub MinZ: f32,
    pub MaxZ: f32,
}

/// `D3DMATRIX` (the `_11.._44` union view is `m[row][col]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3DMATRIX {
    pub m: [[f32; 4]; 4],
}

#[link(name = "d3d9", kind = "raw-dylib")]
extern "system" {
    /// Returns a new `IDirect3D9*` (null on failure).
    pub fn Direct3DCreate9(sdk_version: u32) -> VoidPtr;
}

/// A borrowed `IDirect3D9*`.
#[derive(Clone, Copy, Debug)]
pub struct Direct3D9(pub VoidPtr);

impl Direct3D9 {
    pub unsafe fn check_device_format(&self, adapter: u32, dev_type: u32, adapter_format: D3DFORMAT, usage: u32, rtype: u32,
                                      check_format: D3DFORMAT) -> HRESULT {
        unsafe {
            com_call!(self.0, super::vtbl::idirect3d9::CHECK_DEVICE_FORMAT, fn(u32, u32, u32, u32, u32, u32) -> HRESULT, adapter, dev_type,
                      adapter_format, usage, rtype, check_format)
        }
    }
    pub unsafe fn create_device(&self, adapter: u32, dev_type: u32, focus: HWND, flags: u32, pp: &mut D3DPRESENT_PARAMETERS,
                                out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, super::vtbl::idirect3d9::CREATE_DEVICE, fn(u32, u32, HWND, u32, *mut D3DPRESENT_PARAMETERS, *mut P) -> HRESULT,
                      adapter, dev_type, focus, flags, pp, out)
        }
    }
}

/// A borrowed `IDirect3DDevice9*`.
#[derive(Clone, Copy, Debug)]
pub struct Device(pub VoidPtr);

impl Device {
    pub unsafe fn add_ref(&self) -> u32 { unsafe { com_call!(self.0, dev::ADD_REF, fn() -> u32) } }
    pub unsafe fn release(&self) -> u32 { unsafe { com_call!(self.0, dev::RELEASE, fn() -> u32) } }
    pub unsafe fn get_back_buffer(&self, swap_chain: u32, index: u32, kind: u32, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_BACK_BUFFER, fn(u32, u32, u32, *mut P) -> HRESULT, swap_chain, index, kind, out) }
    }
    pub unsafe fn create_offscreen_plain_surface(&self, w: u32, h: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT {
        let shared: *mut VoidPtr = core::ptr::null_mut();
        unsafe {
            com_call!(self.0, dev::CREATE_OFFSCREEN_PLAIN_SURFACE, fn(u32, u32, D3DFORMAT, u32, *mut P, *mut VoidPtr) -> HRESULT, w, h, format,
                      pool, out, shared)
        }
    }
    pub unsafe fn get_render_target_data(&self, render_target: P, dst: P) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_RENDER_TARGET_DATA, fn(P, P) -> HRESULT, render_target, dst) }
    }
    pub unsafe fn get_render_state(&self, state: u32, value: &mut u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_RENDER_STATE, fn(u32, *mut u32) -> HRESULT, state, value) }
    }
    pub unsafe fn test_cooperative_level(&self) -> HRESULT { unsafe { com_call!(self.0, dev::TEST_COOPERATIVE_LEVEL, fn() -> HRESULT) } }
    pub unsafe fn get_direct3d(&self, out: *mut P) -> HRESULT { unsafe { com_call!(self.0, dev::GET_DIRECT_3D, fn(*mut P) -> HRESULT, out) } }
    pub unsafe fn get_device_caps(&self, caps: &mut D3DCAPS9) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_DEVICE_CAPS, fn(*mut D3DCAPS9) -> HRESULT, caps) }
    }
    pub unsafe fn get_display_mode(&self, swap_chain: u32, mode: &mut D3DDISPLAYMODE) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_DISPLAY_MODE, fn(u32, *mut D3DDISPLAYMODE) -> HRESULT, swap_chain, mode) }
    }
    pub unsafe fn get_creation_parameters(&self, p: &mut D3DDEVICE_CREATION_PARAMETERS) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_CREATION_PARAMETERS, fn(*mut D3DDEVICE_CREATION_PARAMETERS) -> HRESULT, p) }
    }
    pub unsafe fn create_additional_swap_chain(&self, pp: &mut D3DPRESENT_PARAMETERS, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_ADDITIONAL_SWAP_CHAIN, fn(*mut D3DPRESENT_PARAMETERS, *mut P) -> HRESULT, pp, out) }
    }
    pub unsafe fn reset(&self, pp: &mut D3DPRESENT_PARAMETERS) -> HRESULT {
        unsafe { com_call!(self.0, dev::RESET, fn(*mut D3DPRESENT_PARAMETERS) -> HRESULT, pp) }
    }
    pub unsafe fn present(&self) -> HRESULT {
        let n: *const c_void = core::ptr::null();
        unsafe { com_call!(self.0, dev::PRESENT, fn(*const c_void, *const c_void, HWND, *const c_void) -> HRESULT, n, n, core::ptr::null_mut(), n) }
    }
    pub unsafe fn create_texture(&self, w: u32, h: u32, levels: u32, usage: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_TEXTURE, fn(u32, u32, u32, u32, u32, u32, *mut P, *mut P) -> HRESULT, w, h, levels, usage, format,
                      pool, out, core::ptr::null_mut())
        }
    }
    pub unsafe fn create_vertex_buffer(&self, length: u32, usage: u32, fvf: u32, pool: u32, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_VERTEX_BUFFER, fn(u32, u32, u32, u32, *mut P, *mut P) -> HRESULT, length, usage, fvf, pool, out,
                      core::ptr::null_mut())
        }
    }
    pub unsafe fn create_index_buffer(&self, length: u32, usage: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_INDEX_BUFFER, fn(u32, u32, u32, u32, *mut P, *mut P) -> HRESULT, length, usage, format, pool, out,
                      core::ptr::null_mut())
        }
    }
    pub unsafe fn stretch_rect(&self, src: P, src_rect: *const RECT, dst: P, dst_rect: *const RECT, filter: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::STRETCH_RECT, fn(P, *const RECT, P, *const RECT, u32) -> HRESULT, src, src_rect, dst, dst_rect, filter) }
    }
    pub unsafe fn set_render_target(&self, index: u32, surface: P) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_RENDER_TARGET, fn(u32, P) -> HRESULT, index, surface) }
    }
    pub unsafe fn get_render_target(&self, index: u32, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_RENDER_TARGET, fn(u32, *mut P) -> HRESULT, index, out) }
    }
    pub unsafe fn set_depth_stencil_surface(&self, surface: P) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_DEPTH_STENCIL_SURFACE, fn(P) -> HRESULT, surface) }
    }
    pub unsafe fn get_depth_stencil_surface(&self, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_DEPTH_STENCIL_SURFACE, fn(*mut P) -> HRESULT, out) }
    }
    pub unsafe fn begin_scene(&self) -> HRESULT { unsafe { com_call!(self.0, dev::BEGIN_SCENE, fn() -> HRESULT) } }
    pub unsafe fn end_scene(&self) -> HRESULT { unsafe { com_call!(self.0, dev::END_SCENE, fn() -> HRESULT) } }
    pub unsafe fn clear(&self, flags: u32, color: D3DCOLOR, z: f32, stencil: u32) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CLEAR, fn(u32, *const c_void, u32, u32, f32, u32) -> HRESULT, 0, core::ptr::null(), flags, color, z, stencil)
        }
    }
    pub unsafe fn set_transform(&self, state: u32, m: &D3DMATRIX) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_TRANSFORM, fn(u32, *const D3DMATRIX) -> HRESULT, state, m) }
    }
    pub unsafe fn get_transform(&self, state: u32, m: &mut D3DMATRIX) -> HRESULT {
        unsafe { com_call!(self.0, dev::GET_TRANSFORM, fn(u32, *mut D3DMATRIX) -> HRESULT, state, m) }
    }
    pub unsafe fn set_viewport(&self, vp: &D3DVIEWPORT9) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_VIEWPORT, fn(*const D3DVIEWPORT9) -> HRESULT, vp) }
    }
    pub unsafe fn set_render_state(&self, state: u32, value: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_RENDER_STATE, fn(u32, u32) -> HRESULT, state, value) }
    }
    pub unsafe fn create_state_block(&self, kind: u32, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_STATE_BLOCK, fn(u32, *mut P) -> HRESULT, kind, out) }
    }
    pub unsafe fn set_texture(&self, stage: u32, tex: P) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_TEXTURE, fn(u32, P) -> HRESULT, stage, tex) }
    }
    pub unsafe fn set_texture_stage_state(&self, stage: u32, kind: u32, value: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_TEXTURE_STAGE_STATE, fn(u32, u32, u32) -> HRESULT, stage, kind, value) }
    }
    pub unsafe fn set_sampler_state(&self, sampler: u32, kind: u32, value: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_SAMPLER_STATE, fn(u32, u32, u32) -> HRESULT, sampler, kind, value) }
    }
    pub unsafe fn set_scissor_rect(&self, r: &RECT) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_SCISSOR_RECT, fn(*const RECT) -> HRESULT, r) }
    }
    pub unsafe fn draw_indexed_primitive(&self, kind: u32, base_vertex: i32, min_vertex: u32, num_vertices: u32, start_index: u32,
                                         prim_count: u32) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::DRAW_INDEXED_PRIMITIVE, fn(u32, i32, u32, u32, u32, u32) -> HRESULT, kind, base_vertex, min_vertex,
                      num_vertices, start_index, prim_count)
        }
    }
    pub unsafe fn draw_primitive_up(&self, kind: u32, prim_count: u32, data: *const c_void, stride: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::DRAW_PRIMITIVE_UP, fn(u32, u32, *const c_void, u32) -> HRESULT, kind, prim_count, data, stride) }
    }
    pub unsafe fn set_fvf(&self, fvf: u32) -> HRESULT { unsafe { com_call!(self.0, dev::SET_FVF, fn(u32) -> HRESULT, fvf) } }
    pub unsafe fn set_vertex_shader(&self, s: P) -> HRESULT { unsafe { com_call!(self.0, dev::SET_VERTEX_SHADER, fn(P) -> HRESULT, s) } }
    pub unsafe fn set_pixel_shader(&self, s: P) -> HRESULT { unsafe { com_call!(self.0, dev::SET_PIXEL_SHADER, fn(P) -> HRESULT, s) } }
    pub unsafe fn set_stream_source(&self, stream: u32, vb: P, offset: u32, stride: u32) -> HRESULT {
        unsafe { com_call!(self.0, dev::SET_STREAM_SOURCE, fn(u32, P, u32, u32) -> HRESULT, stream, vb, offset, stride) }
    }
    pub unsafe fn set_indices(&self, ib: P) -> HRESULT { unsafe { com_call!(self.0, dev::SET_INDICES, fn(P) -> HRESULT, ib) } }
}

/// `IDirect3DTexture9::LockRect` over the whole level.
pub unsafe fn texture_lock_rect(tex: P, level: u32, out: &mut D3DLOCKED_RECT, flags: u32) -> HRESULT {
    unsafe {
        com_call!(tex, super::vtbl::idirect3dtexture9::LOCK_RECT, fn(u32, *mut D3DLOCKED_RECT, *const RECT, u32) -> HRESULT, level, out,
                  core::ptr::null(), flags)
    }
}
/// `IDirect3DTexture9::UnlockRect`.
pub unsafe fn texture_unlock_rect(tex: P, level: u32) -> HRESULT {
    unsafe { com_call!(tex, super::vtbl::idirect3dtexture9::UNLOCK_RECT, fn(u32) -> HRESULT, level) }
}
/// `IDirect3DTexture9::GetSurfaceLevel` (new reference).
pub unsafe fn texture_get_surface_level(tex: P, level: u32, out: *mut P) -> HRESULT {
    unsafe { com_call!(tex, super::vtbl::idirect3dtexture9::GET_SURFACE_LEVEL, fn(u32, *mut P) -> HRESULT, level, out) }
}
/// `IDirect3DVertexBuffer9::Lock`.
pub unsafe fn vertex_buffer_lock(vb: P, offset: u32, size: u32, out: *mut P, flags: u32) -> HRESULT {
    unsafe { com_call!(vb, super::vtbl::idirect3dvertexbuffer9::LOCK, fn(u32, u32, *mut P, u32) -> HRESULT, offset, size, out, flags) }
}
/// `IDirect3DVertexBuffer9::Unlock`.
pub unsafe fn vertex_buffer_unlock(vb: P) -> HRESULT { unsafe { com_call!(vb, super::vtbl::idirect3dvertexbuffer9::UNLOCK, fn() -> HRESULT) } }
/// `IDirect3DIndexBuffer9::Lock`.
pub unsafe fn index_buffer_lock(ib: P, offset: u32, size: u32, out: *mut P, flags: u32) -> HRESULT {
    unsafe { com_call!(ib, super::vtbl::idirect3dindexbuffer9::LOCK, fn(u32, u32, *mut P, u32) -> HRESULT, offset, size, out, flags) }
}
/// `IDirect3DIndexBuffer9::Unlock`.
pub unsafe fn index_buffer_unlock(ib: P) -> HRESULT { unsafe { com_call!(ib, super::vtbl::idirect3dindexbuffer9::UNLOCK, fn() -> HRESULT) } }
/// `IDirect3DSurface9::LockRect` (whole surface when `rect` is null).
pub unsafe fn surface_lock_rect(surface: P, out: &mut D3DLOCKED_RECT, rect: *const RECT, flags: u32) -> HRESULT {
    unsafe { com_call!(surface, super::vtbl::idirect3dsurface9::LOCK_RECT, fn(*mut D3DLOCKED_RECT, *const RECT, u32) -> HRESULT, out, rect, flags) }
}
/// `IDirect3DSurface9::UnlockRect`.
pub unsafe fn surface_unlock_rect(surface: P) -> HRESULT {
    unsafe { com_call!(surface, super::vtbl::idirect3dsurface9::UNLOCK_RECT, fn() -> HRESULT) }
}
/// `IDirect3DSurface9::GetDesc`.
pub unsafe fn surface_get_desc(surface: P, out: &mut D3DSURFACE_DESC) -> HRESULT {
    unsafe { com_call!(surface, super::vtbl::idirect3dsurface9::GET_DESC, fn(*mut D3DSURFACE_DESC) -> HRESULT, out) }
}
/// `IDirect3DStateBlock9::Capture`.
pub unsafe fn state_block_capture(sb: P) -> HRESULT { unsafe { com_call!(sb, super::vtbl::idirect3dstateblock9::CAPTURE, fn() -> HRESULT) } }
/// `IDirect3DStateBlock9::Apply`.
pub unsafe fn state_block_apply(sb: P) -> HRESULT { unsafe { com_call!(sb, super::vtbl::idirect3dstateblock9::APPLY, fn() -> HRESULT) } }
/// `IDirect3DSwapChain9::GetBackBuffer` (new reference).
pub unsafe fn swap_chain_get_back_buffer(sc: P, index: u32, kind: u32, out: *mut P) -> HRESULT {
    unsafe { com_call!(sc, super::vtbl::idirect3dswapchain9::GET_BACK_BUFFER, fn(u32, u32, *mut P) -> HRESULT, index, kind, out) }
}
/// `IDirect3DSwapChain9::Present` of the whole back buffer.
pub unsafe fn swap_chain_present(sc: P, flags: u32) -> HRESULT {
    let n: *const c_void = core::ptr::null();
    unsafe {
        com_call!(sc, super::vtbl::idirect3dswapchain9::PRESENT, fn(*const c_void, *const c_void, HWND, *const c_void, u32) -> HRESULT, n, n,
                  core::ptr::null_mut(), n, flags)
    }
}
