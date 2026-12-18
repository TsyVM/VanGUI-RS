//! Direct3D 11 declarations (d3d11.h): the structures, constants and entry
//! points the D3D11 renderer and its blur use. Method slots: `sys::vtbl`.

use core::ffi::{c_char, c_void};

use super::dxgi::{DXGI_FORMAT, DXGI_SAMPLE_DESC, DXGI_SWAP_CHAIN_DESC};
use super::win32::{BOOL, HMODULE};
use super::{VoidPtr, HRESULT};

pub const D3D11_SDK_VERSION: u32 = 7;
pub const D3D11_CREATE_DEVICE_DEBUG: u32 = 0x2;
pub const D3D11_CREATE_DEVICE_BGRA_SUPPORT: u32 = 0x20;
pub const D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION: u32 = 16384;
pub const D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE: usize = 16;
pub const D3D11_FLOAT32_MAX: f32 = 3.402_823_5e38;

pub const D3D11_USAGE_DEFAULT: u32 = 0;
pub const D3D11_USAGE_IMMUTABLE: u32 = 1;
pub const D3D11_USAGE_DYNAMIC: u32 = 2;
pub const D3D11_USAGE_STAGING: u32 = 3;

pub const D3D11_BIND_VERTEX_BUFFER: u32 = 0x1;
pub const D3D11_BIND_INDEX_BUFFER: u32 = 0x2;
pub const D3D11_BIND_CONSTANT_BUFFER: u32 = 0x4;
pub const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
pub const D3D11_BIND_RENDER_TARGET: u32 = 0x20;

pub const D3D11_CPU_ACCESS_WRITE: u32 = 0x10000;
pub const D3D11_CPU_ACCESS_READ: u32 = 0x20000;
pub const D3D11_MAP_READ: u32 = 1;
pub const D3D11_MAP_WRITE_DISCARD: u32 = 4;

pub const D3D11_FILTER_MIN_MAG_MIP_POINT: u32 = 0;
pub const D3D11_FILTER_MIN_MAG_MIP_LINEAR: u32 = 0x15;
pub const D3D11_TEXTURE_ADDRESS_WRAP: u32 = 1;
pub const D3D11_TEXTURE_ADDRESS_CLAMP: u32 = 3;
pub const D3D11_COMPARISON_NEVER: u32 = 1;
pub const D3D11_COMPARISON_ALWAYS: u32 = 8;

pub const D3D11_BLEND_ZERO: u32 = 1;
pub const D3D11_BLEND_ONE: u32 = 2;
pub const D3D11_BLEND_SRC_ALPHA: u32 = 5;
pub const D3D11_BLEND_INV_SRC_ALPHA: u32 = 6;
pub const D3D11_BLEND_OP_ADD: u32 = 1;
pub const D3D11_COLOR_WRITE_ENABLE_ALL: u8 = 0xF;

pub const D3D11_DEPTH_WRITE_MASK_ZERO: u32 = 0;
pub const D3D11_DEPTH_WRITE_MASK_ALL: u32 = 1;
pub const D3D11_STENCIL_OP_KEEP: u32 = 1;
pub const D3D11_FILL_SOLID: u32 = 3;
pub const D3D11_CULL_NONE: u32 = 1;
pub const D3D11_INPUT_PER_VERTEX_DATA: u32 = 0;
pub const D3D11_SRV_DIMENSION_TEXTURE2D: u32 = 4;
pub const D3D11_PRIMITIVE_TOPOLOGY_UNDEFINED: u32 = 0;
pub const D3D11_PRIMITIVE_TOPOLOGY_LINELIST: u32 = 2;
pub const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_TEXTURE2D_DESC {
    pub Width: u32,
    pub Height: u32,
    pub MipLevels: u32,
    pub ArraySize: u32,
    pub Format: DXGI_FORMAT,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub Usage: u32,
    pub BindFlags: u32,
    pub CPUAccessFlags: u32,
    pub MiscFlags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D11_SUBRESOURCE_DATA {
    pub pSysMem: *const c_void,
    pub SysMemPitch: u32,
    pub SysMemSlicePitch: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D11_INPUT_ELEMENT_DESC {
    pub SemanticName: *const c_char,
    pub SemanticIndex: u32,
    pub Format: DXGI_FORMAT,
    pub InputSlot: u32,
    pub AlignedByteOffset: u32,
    pub InputSlotClass: u32,
    pub InstanceDataStepRate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_BUFFER_DESC {
    pub ByteWidth: u32,
    pub Usage: u32,
    pub BindFlags: u32,
    pub CPUAccessFlags: u32,
    pub MiscFlags: u32,
    pub StructureByteStride: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_SAMPLER_DESC {
    pub Filter: u32,
    pub AddressU: u32,
    pub AddressV: u32,
    pub AddressW: u32,
    pub MipLODBias: f32,
    pub MaxAnisotropy: u32,
    pub ComparisonFunc: u32,
    pub BorderColor: [f32; 4],
    pub MinLOD: f32,
    pub MaxLOD: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_RENDER_TARGET_BLEND_DESC {
    pub BlendEnable: BOOL,
    pub SrcBlend: u32,
    pub DestBlend: u32,
    pub BlendOp: u32,
    pub SrcBlendAlpha: u32,
    pub DestBlendAlpha: u32,
    pub BlendOpAlpha: u32,
    pub RenderTargetWriteMask: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_BLEND_DESC {
    pub AlphaToCoverageEnable: BOOL,
    pub IndependentBlendEnable: BOOL,
    pub RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_DEPTH_STENCILOP_DESC {
    pub StencilFailOp: u32,
    pub StencilDepthFailOp: u32,
    pub StencilPassOp: u32,
    pub StencilFunc: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_DEPTH_STENCIL_DESC {
    pub DepthEnable: BOOL,
    pub DepthWriteMask: u32,
    pub DepthFunc: u32,
    pub StencilEnable: BOOL,
    pub StencilReadMask: u8,
    pub StencilWriteMask: u8,
    pub FrontFace: D3D11_DEPTH_STENCILOP_DESC,
    pub BackFace: D3D11_DEPTH_STENCILOP_DESC,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_RASTERIZER_DESC {
    pub FillMode: u32,
    pub CullMode: u32,
    pub FrontCounterClockwise: BOOL,
    pub DepthBias: i32,
    pub DepthBiasClamp: f32,
    pub SlopeScaledDepthBias: f32,
    pub DepthClipEnable: BOOL,
    pub ScissorEnable: BOOL,
    pub MultisampleEnable: BOOL,
    pub AntialiasedLineEnable: BOOL,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D11_MAPPED_SUBRESOURCE {
    pub pData: *mut c_void,
    pub RowPitch: u32,
    pub DepthPitch: u32,
}

impl Default for D3D11_MAPPED_SUBRESOURCE {
    fn default() -> Self { D3D11_MAPPED_SUBRESOURCE { pData: core::ptr::null_mut(), RowPitch: 0, DepthPitch: 0 } }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_VIEWPORT {
    pub TopLeftX: f32,
    pub TopLeftY: f32,
    pub Width: f32,
    pub Height: f32,
    pub MinDepth: f32,
    pub MaxDepth: f32,
}

pub type D3D11_RECT = super::win32::RECT;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_BOX {
    pub left: u32,
    pub top: u32,
    pub front: u32,
    pub right: u32,
    pub bottom: u32,
    pub back: u32,
}

/// `D3D11_RENDER_TARGET_VIEW_DESC` (the union is read as raw words).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_RENDER_TARGET_VIEW_DESC {
    pub Format: DXGI_FORMAT,
    pub ViewDimension: u32,
    pub u: [u32; 3],
}

/// `D3D11_SHADER_RESOURCE_VIEW_DESC`; for TEXTURE2D, `u[0]` = MostDetailedMip, `u[1]` = MipLevels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D11_SHADER_RESOURCE_VIEW_DESC {
    pub Format: DXGI_FORMAT,
    pub ViewDimension: u32,
    pub u: [u32; 4],
}

#[link(name = "d3d11", kind = "raw-dylib")]
extern "system" {
    pub fn D3D11CreateDeviceAndSwapChain(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, levels: *const u32,
                                         num_levels: u32, sdk_version: u32, swap_desc: *const DXGI_SWAP_CHAIN_DESC,
                                         swap_chain: *mut VoidPtr, device: *mut VoidPtr, level: *mut u32, context: *mut VoidPtr)
        -> HRESULT;
    pub fn D3D11CreateDevice(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, levels: *const u32, num_levels: u32,
                             sdk_version: u32, device: *mut VoidPtr, level: *mut u32, context: *mut VoidPtr) -> HRESULT;
}

// ---------------------------------------------------------------------------
// Typed method wrappers over borrowed interface pointers (slots from sys::vtbl)
// ---------------------------------------------------------------------------

use super::vtbl::{id3d11device as dev, id3d11devicecontext as dc};
use super::GUID;
use crate::com_call;

/// A borrowed `ID3D11Device*`.
#[derive(Clone, Copy, Debug)]
pub struct Device(pub VoidPtr);

/// A borrowed `ID3D11DeviceContext*`.
#[derive(Clone, Copy, Debug)]
pub struct DeviceContext(pub VoidPtr);

type P = VoidPtr;

impl Device {
    pub unsafe fn create_buffer(&self, d: &D3D11_BUFFER_DESC, init: Option<&D3D11_SUBRESOURCE_DATA>, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_BUFFER, fn(*const D3D11_BUFFER_DESC, *const D3D11_SUBRESOURCE_DATA, *mut P) -> HRESULT, d,
                      init.map_or(core::ptr::null(), |x| x as *const _), out)
        }
    }
    pub unsafe fn create_texture_2d(&self, d: &D3D11_TEXTURE2D_DESC, init: Option<&D3D11_SUBRESOURCE_DATA>, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_TEXTURE_2D, fn(*const D3D11_TEXTURE2D_DESC, *const D3D11_SUBRESOURCE_DATA, *mut P) -> HRESULT, d,
                      init.map_or(core::ptr::null(), |x| x as *const _), out)
        }
    }
    pub unsafe fn create_shader_resource_view(&self, res: P, d: Option<&D3D11_SHADER_RESOURCE_VIEW_DESC>, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_SHADER_RESOURCE_VIEW, fn(P, *const D3D11_SHADER_RESOURCE_VIEW_DESC, *mut P) -> HRESULT, res,
                      d.map_or(core::ptr::null(), |x| x as *const _), out)
        }
    }
    pub unsafe fn create_render_target_view(&self, res: P, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_RENDER_TARGET_VIEW, fn(P, *const c_void, *mut P) -> HRESULT, res, core::ptr::null(), out) }
    }
    pub unsafe fn create_input_layout(&self, e: &[D3D11_INPUT_ELEMENT_DESC], code: &[u8], out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_INPUT_LAYOUT, fn(*const D3D11_INPUT_ELEMENT_DESC, u32, *const c_void, usize, *mut P) -> HRESULT,
                      e.as_ptr(), e.len() as u32, code.as_ptr() as *const c_void, code.len(), out)
        }
    }
    pub unsafe fn create_vertex_shader(&self, code: &[u8], out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_VERTEX_SHADER, fn(*const c_void, usize, P, *mut P) -> HRESULT, code.as_ptr() as *const c_void,
                      code.len(), core::ptr::null_mut(), out)
        }
    }
    pub unsafe fn create_pixel_shader(&self, code: &[u8], out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_PIXEL_SHADER, fn(*const c_void, usize, P, *mut P) -> HRESULT, code.as_ptr() as *const c_void,
                      code.len(), core::ptr::null_mut(), out)
        }
    }
    pub unsafe fn create_blend_state(&self, d: &D3D11_BLEND_DESC, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_BLEND_STATE, fn(*const D3D11_BLEND_DESC, *mut P) -> HRESULT, d, out) }
    }
    pub unsafe fn create_depth_stencil_state(&self, d: &D3D11_DEPTH_STENCIL_DESC, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_DEPTH_STENCIL_STATE, fn(*const D3D11_DEPTH_STENCIL_DESC, *mut P) -> HRESULT, d, out) }
    }
    pub unsafe fn create_rasterizer_state(&self, d: &D3D11_RASTERIZER_DESC, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_RASTERIZER_STATE, fn(*const D3D11_RASTERIZER_DESC, *mut P) -> HRESULT, d, out) }
    }
    pub unsafe fn create_sampler_state(&self, d: &D3D11_SAMPLER_DESC, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::CREATE_SAMPLER_STATE, fn(*const D3D11_SAMPLER_DESC, *mut P) -> HRESULT, d, out) }
    }
    pub unsafe fn query_interface(&self, iid: &GUID, out: *mut P) -> HRESULT {
        unsafe { com_call!(self.0, dev::QUERY_INTERFACE, fn(*const GUID, *mut P) -> HRESULT, iid, out) }
    }
}

impl DeviceContext {
    pub unsafe fn ps_set_shader_resources(&self, slot: u32, views: &[P]) {
        unsafe { com_call!(self.0, dc::PS_SET_SHADER_RESOURCES, fn(u32, u32, *const P), slot, views.len() as u32, views.as_ptr()) }
    }
    pub unsafe fn ps_set_shader(&self, ps: P) {
        unsafe { com_call!(self.0, dc::PS_SET_SHADER, fn(P, *const P, u32), ps, core::ptr::null(), 0) }
    }
    pub unsafe fn ps_set_samplers(&self, slot: u32, s: &[P]) {
        unsafe { com_call!(self.0, dc::PS_SET_SAMPLERS, fn(u32, u32, *const P), slot, s.len() as u32, s.as_ptr()) }
    }
    pub unsafe fn vs_set_shader(&self, vs: P) {
        unsafe { com_call!(self.0, dc::VS_SET_SHADER, fn(P, *const P, u32), vs, core::ptr::null(), 0) }
    }
    pub unsafe fn draw_indexed(&self, count: u32, start: u32, base: i32) {
        unsafe { com_call!(self.0, dc::DRAW_INDEXED, fn(u32, u32, i32), count, start, base) }
    }
    pub unsafe fn draw(&self, count: u32, start: u32) { unsafe { com_call!(self.0, dc::DRAW, fn(u32, u32), count, start) } }
    pub unsafe fn map(&self, res: P, sub: u32, kind: u32, flags: u32, out: &mut D3D11_MAPPED_SUBRESOURCE) -> HRESULT {
        unsafe { com_call!(self.0, dc::MAP, fn(P, u32, u32, u32, *mut D3D11_MAPPED_SUBRESOURCE) -> HRESULT, res, sub, kind, flags, out) }
    }
    pub unsafe fn unmap(&self, res: P, sub: u32) { unsafe { com_call!(self.0, dc::UNMAP, fn(P, u32), res, sub) } }
    pub unsafe fn ps_set_constant_buffers(&self, slot: u32, b: &[P]) {
        unsafe { com_call!(self.0, dc::PS_SET_CONSTANT_BUFFERS, fn(u32, u32, *const P), slot, b.len() as u32, b.as_ptr()) }
    }
    pub unsafe fn ia_set_input_layout(&self, l: P) { unsafe { com_call!(self.0, dc::IA_SET_INPUT_LAYOUT, fn(P), l) } }
    pub unsafe fn ia_set_vertex_buffers(&self, slot: u32, b: &[P], strides: &[u32], offsets: &[u32]) {
        unsafe {
            com_call!(self.0, dc::IA_SET_VERTEX_BUFFERS, fn(u32, u32, *const P, *const u32, *const u32), slot, b.len() as u32, b.as_ptr(),
                      strides.as_ptr(), offsets.as_ptr())
        }
    }
    pub unsafe fn ia_set_index_buffer(&self, b: P, format: DXGI_FORMAT, offset: u32) {
        unsafe { com_call!(self.0, dc::IA_SET_INDEX_BUFFER, fn(P, u32, u32), b, format, offset) }
    }
    pub unsafe fn gs_set_shader(&self, s: P) {
        unsafe { com_call!(self.0, dc::GS_SET_SHADER, fn(P, *const P, u32), s, core::ptr::null(), 0) }
    }
    pub unsafe fn ia_set_primitive_topology(&self, t: u32) { unsafe { com_call!(self.0, dc::IA_SET_PRIMITIVE_TOPOLOGY, fn(u32), t) } }
    pub unsafe fn vs_set_constant_buffers(&self, slot: u32, b: &[P]) {
        unsafe { com_call!(self.0, dc::VS_SET_CONSTANT_BUFFERS, fn(u32, u32, *const P), slot, b.len() as u32, b.as_ptr()) }
    }
    pub unsafe fn om_set_render_targets(&self, rtvs: &[P], dsv: P) {
        unsafe { com_call!(self.0, dc::OM_SET_RENDER_TARGETS, fn(u32, *const P, P), rtvs.len() as u32, rtvs.as_ptr(), dsv) }
    }
    pub unsafe fn om_set_blend_state(&self, s: P, factor: Option<&[f32; 4]>, mask: u32) {
        unsafe {
            com_call!(self.0, dc::OM_SET_BLEND_STATE, fn(P, *const f32, u32), s, factor.map_or(core::ptr::null(), |f| f.as_ptr()), mask)
        }
    }
    pub unsafe fn om_set_depth_stencil_state(&self, s: P, stencil_ref: u32) {
        unsafe { com_call!(self.0, dc::OM_SET_DEPTH_STENCIL_STATE, fn(P, u32), s, stencil_ref) }
    }
    pub unsafe fn rs_set_state(&self, s: P) { unsafe { com_call!(self.0, dc::RS_SET_STATE, fn(P), s) } }
    pub unsafe fn rs_set_viewports(&self, v: &[D3D11_VIEWPORT]) {
        unsafe { com_call!(self.0, dc::RS_SET_VIEWPORTS, fn(u32, *const D3D11_VIEWPORT), v.len() as u32, v.as_ptr()) }
    }
    pub unsafe fn rs_set_scissor_rects(&self, r: &[D3D11_RECT]) {
        unsafe { com_call!(self.0, dc::RS_SET_SCISSOR_RECTS, fn(u32, *const D3D11_RECT), r.len() as u32, r.as_ptr()) }
    }
    pub unsafe fn copy_subresource_region(&self, dst: P, dst_sub: u32, x: u32, y: u32, z: u32, src: P, src_sub: u32, b: &D3D11_BOX) {
        unsafe {
            com_call!(self.0, dc::COPY_SUBRESOURCE_REGION, fn(P, u32, u32, u32, u32, P, u32, *const D3D11_BOX), dst, dst_sub, x, y, z, src,
                      src_sub, b)
        }
    }
    pub unsafe fn clear_render_target_view(&self, rtv: P, color: &[f32; 4]) {
        unsafe { com_call!(self.0, dc::CLEAR_RENDER_TARGET_VIEW, fn(P, *const f32), rtv, color.as_ptr()) }
    }
    pub unsafe fn resolve_subresource(&self, dst: P, dst_sub: u32, src: P, src_sub: u32, format: DXGI_FORMAT) {
        unsafe { com_call!(self.0, dc::RESOLVE_SUBRESOURCE, fn(P, u32, P, u32, u32), dst, dst_sub, src, src_sub, format) }
    }
    pub unsafe fn hs_set_shader(&self, s: P) {
        unsafe { com_call!(self.0, dc::HS_SET_SHADER, fn(P, *const P, u32), s, core::ptr::null(), 0) }
    }
    pub unsafe fn ds_set_shader(&self, s: P) {
        unsafe { com_call!(self.0, dc::DS_SET_SHADER, fn(P, *const P, u32), s, core::ptr::null(), 0) }
    }
    pub unsafe fn ps_get_shader_resources(&self, slot: u32, out: &mut [P]) {
        unsafe { com_call!(self.0, dc::PS_GET_SHADER_RESOURCES, fn(u32, u32, *mut P), slot, out.len() as u32, out.as_mut_ptr()) }
    }
    pub unsafe fn ps_get_shader(&self, out: &mut P) {
        unsafe { com_call!(self.0, dc::PS_GET_SHADER, fn(*mut P, *mut P, *mut u32), out, core::ptr::null_mut(), core::ptr::null_mut()) }
    }
    pub unsafe fn ps_get_samplers(&self, slot: u32, out: &mut [P]) {
        unsafe { com_call!(self.0, dc::PS_GET_SAMPLERS, fn(u32, u32, *mut P), slot, out.len() as u32, out.as_mut_ptr()) }
    }
    pub unsafe fn vs_get_shader(&self, out: &mut P) {
        unsafe { com_call!(self.0, dc::VS_GET_SHADER, fn(*mut P, *mut P, *mut u32), out, core::ptr::null_mut(), core::ptr::null_mut()) }
    }
    pub unsafe fn vs_get_constant_buffers(&self, slot: u32, out: &mut [P]) {
        unsafe { com_call!(self.0, dc::VS_GET_CONSTANT_BUFFERS, fn(u32, u32, *mut P), slot, out.len() as u32, out.as_mut_ptr()) }
    }
    pub unsafe fn ia_get_input_layout(&self, out: &mut P) { unsafe { com_call!(self.0, dc::IA_GET_INPUT_LAYOUT, fn(*mut P), out) } }
    pub unsafe fn ia_get_vertex_buffers(&self, slot: u32, b: &mut P, stride: &mut u32, offset: &mut u32) {
        unsafe { com_call!(self.0, dc::IA_GET_VERTEX_BUFFERS, fn(u32, u32, *mut P, *mut u32, *mut u32), slot, 1, b, stride, offset) }
    }
    pub unsafe fn ia_get_index_buffer(&self, b: &mut P, format: &mut u32, offset: &mut u32) {
        unsafe { com_call!(self.0, dc::IA_GET_INDEX_BUFFER, fn(*mut P, *mut u32, *mut u32), b, format, offset) }
    }
    pub unsafe fn gs_get_shader(&self, out: &mut P) {
        unsafe { com_call!(self.0, dc::GS_GET_SHADER, fn(*mut P, *mut P, *mut u32), out, core::ptr::null_mut(), core::ptr::null_mut()) }
    }
    pub unsafe fn ia_get_primitive_topology(&self, out: &mut u32) {
        unsafe { com_call!(self.0, dc::IA_GET_PRIMITIVE_TOPOLOGY, fn(*mut u32), out) }
    }
    pub unsafe fn om_get_render_targets(&self, rtv: &mut P, dsv: &mut P) {
        unsafe { com_call!(self.0, dc::OM_GET_RENDER_TARGETS, fn(u32, *mut P, *mut P), 1, rtv, dsv) }
    }
    pub unsafe fn om_get_blend_state(&self, s: &mut P, factor: &mut [f32; 4], mask: &mut u32) {
        unsafe { com_call!(self.0, dc::OM_GET_BLEND_STATE, fn(*mut P, *mut f32, *mut u32), s, factor.as_mut_ptr(), mask) }
    }
    pub unsafe fn om_get_depth_stencil_state(&self, s: &mut P, stencil_ref: &mut u32) {
        unsafe { com_call!(self.0, dc::OM_GET_DEPTH_STENCIL_STATE, fn(*mut P, *mut u32), s, stencil_ref) }
    }
    pub unsafe fn rs_get_state(&self, out: &mut P) { unsafe { com_call!(self.0, dc::RS_GET_STATE, fn(*mut P), out) } }
    pub unsafe fn rs_get_viewports(&self, n: &mut u32, out: *mut D3D11_VIEWPORT) {
        unsafe { com_call!(self.0, dc::RS_GET_VIEWPORTS, fn(*mut u32, *mut D3D11_VIEWPORT), n, out) }
    }
    pub unsafe fn rs_get_scissor_rects(&self, n: &mut u32, out: *mut D3D11_RECT) {
        unsafe { com_call!(self.0, dc::RS_GET_SCISSOR_RECTS, fn(*mut u32, *mut D3D11_RECT), n, out) }
    }
    pub unsafe fn copy_resource(&self, dst: P, src: P) { unsafe { com_call!(self.0, dc::COPY_RESOURCE, fn(P, P), dst, src) } }
    pub unsafe fn clear_state(&self) { unsafe { com_call!(self.0, dc::CLEAR_STATE, fn()) } }
    pub unsafe fn flush(&self) { unsafe { com_call!(self.0, dc::FLUSH, fn()) } }
}

/// `ID3D11View::GetResource` (new reference).
pub unsafe fn view_get_resource(view: P) -> P {
    let mut r: P = core::ptr::null_mut();
    unsafe { com_call!(view, super::vtbl::id3d11view::GET_RESOURCE, fn(*mut P), &mut r) };
    r
}

/// `ID3D11RenderTargetView::GetDesc`.
pub unsafe fn rtv_get_desc(rtv: P) -> D3D11_RENDER_TARGET_VIEW_DESC {
    let mut d = D3D11_RENDER_TARGET_VIEW_DESC::default();
    unsafe { com_call!(rtv, super::vtbl::id3d11rendertargetview::GET_DESC, fn(*mut D3D11_RENDER_TARGET_VIEW_DESC), &mut d) };
    d
}

/// `ID3D11Texture2D::GetDesc`.
pub unsafe fn texture2d_get_desc(tex: P) -> D3D11_TEXTURE2D_DESC {
    let mut d = D3D11_TEXTURE2D_DESC::default();
    unsafe { com_call!(tex, super::vtbl::id3d11texture2d::GET_DESC, fn(*mut D3D11_TEXTURE2D_DESC), &mut d) };
    d
}
