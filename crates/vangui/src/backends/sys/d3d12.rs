//! Direct3D 12 declarations (d3d12.h): the structures, constants and entry
//! points the D3D12 renderer, its blur and its tests use. Method slots: `sys::vtbl`.
//!
//! Methods that return a structure (`ID3D12Resource::GetDesc`,
//! `ID3D12DescriptorHeap::Get*DescriptorHandleForHeapStart`) take a hidden
//! result pointer after `this` in the MSVC C++ ABI, as the C declarations of
//! the Windows SDK spell out; the wrappers below call them that way.
//!
//! Unions are Rust `union`s in a field named `u` (the layout check skips that
//! name but still checks the size of the structure holding it); a union whose
//! largest member is the only one used here is that member, by its C name.

use core::ffi::{c_char, c_void};

use super::dxgi::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use super::vtbl::{id3d12commandallocator as alloc, id3d12commandqueue as queue, id3d12descriptorheap as heap, id3d12device as dev,
                  id3d12fence as fence, id3d12graphicscommandlist as cl, id3d12resource as res};
use super::win32::{BOOL, HANDLE, RECT};
use super::{vtbl, VoidPtr, GUID, HRESULT};
use crate::com_call;

pub const D3D12_COMMAND_LIST_TYPE_DIRECT: u32 = 0;
pub const D3D12_COMMAND_QUEUE_FLAG_NONE: u32 = 0;

pub const D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV: u32 = 0;
pub const D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER: u32 = 1;
pub const D3D12_DESCRIPTOR_HEAP_TYPE_RTV: u32 = 2;
pub const D3D12_DESCRIPTOR_HEAP_TYPE_DSV: u32 = 3;
pub const D3D12_DESCRIPTOR_HEAP_FLAG_NONE: u32 = 0;
pub const D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE: u32 = 1;

pub const D3D12_HEAP_TYPE_DEFAULT: u32 = 1;
pub const D3D12_HEAP_TYPE_UPLOAD: u32 = 2;
pub const D3D12_HEAP_TYPE_READBACK: u32 = 3;
pub const D3D12_HEAP_FLAG_NONE: u32 = 0;

pub const D3D12_RESOURCE_DIMENSION_UNKNOWN: u32 = 0;
pub const D3D12_RESOURCE_DIMENSION_BUFFER: u32 = 1;
pub const D3D12_RESOURCE_DIMENSION_TEXTURE2D: u32 = 3;
pub const D3D12_TEXTURE_LAYOUT_UNKNOWN: u32 = 0;
pub const D3D12_TEXTURE_LAYOUT_ROW_MAJOR: u32 = 1;
pub const D3D12_RESOURCE_FLAG_NONE: u32 = 0;
pub const D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET: u32 = 0x1;

pub const D3D12_RESOURCE_STATE_COMMON: u32 = 0;
pub const D3D12_RESOURCE_STATE_PRESENT: u32 = 0;
pub const D3D12_RESOURCE_STATE_RENDER_TARGET: u32 = 0x4;
pub const D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE: u32 = 0x80;
pub const D3D12_RESOURCE_STATE_COPY_DEST: u32 = 0x400;
pub const D3D12_RESOURCE_STATE_COPY_SOURCE: u32 = 0x800;
/// VERTEX_AND_CONSTANT_BUFFER | INDEX_BUFFER | NON_PIXEL_SHADER_RESOURCE | PIXEL_SHADER_RESOURCE | INDIRECT_ARGUMENT | COPY_SOURCE.
pub const D3D12_RESOURCE_STATE_GENERIC_READ: u32 = 0x1 | 0x2 | 0x40 | 0x80 | 0x200 | 0x800;

pub const D3D12_RESOURCE_BARRIER_TYPE_TRANSITION: u32 = 0;
pub const D3D12_RESOURCE_BARRIER_FLAG_NONE: u32 = 0;
pub const D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES: u32 = 0xffff_ffff;

pub const D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX: u32 = 0;
pub const D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT: u32 = 1;

pub const D3D12_DESCRIPTOR_RANGE_TYPE_SRV: u32 = 0;
pub const D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE: u32 = 0;
pub const D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS: u32 = 1;
pub const D3D12_SHADER_VISIBILITY_ALL: u32 = 0;
pub const D3D12_SHADER_VISIBILITY_VERTEX: u32 = 1;
pub const D3D12_SHADER_VISIBILITY_PIXEL: u32 = 5;

pub const D3D12_FILTER_MIN_MAG_MIP_LINEAR: u32 = 0x15;
pub const D3D12_TEXTURE_ADDRESS_MODE_WRAP: u32 = 1;
pub const D3D12_TEXTURE_ADDRESS_MODE_CLAMP: u32 = 3;
pub const D3D12_COMPARISON_FUNC_NEVER: u32 = 1;
pub const D3D12_COMPARISON_FUNC_ALWAYS: u32 = 8;
pub const D3D12_FLOAT32_MAX: f32 = 3.402_823_5e38;

pub const D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT: u32 = 0x1;
pub const D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS: u32 = 0x4;
pub const D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS: u32 = 0x8;
pub const D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS: u32 = 0x10;
pub const D3D_ROOT_SIGNATURE_VERSION_1: u32 = 0x1;

pub const D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA: u32 = 0;
pub const D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE: u32 = 3;
pub const D3D12_PIPELINE_STATE_FLAG_NONE: u32 = 0;
pub const D3D12_FILL_MODE_SOLID: u32 = 3;
pub const D3D12_CULL_MODE_NONE: u32 = 1;
pub const D3D12_BLEND_ZERO: u32 = 1;
pub const D3D12_BLEND_ONE: u32 = 2;
pub const D3D12_BLEND_SRC_ALPHA: u32 = 5;
pub const D3D12_BLEND_INV_SRC_ALPHA: u32 = 6;
pub const D3D12_BLEND_OP_ADD: u32 = 1;
pub const D3D12_COLOR_WRITE_ENABLE_ALL: u8 = 15;

pub const D3D12_SRV_DIMENSION_TEXTURE2D: u32 = 4;
/// `D3D12_ENCODE_SHADER_4_COMPONENT_MAPPING(0, 1, 2, 3)`.
pub const D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING: u32 = 0x1688;
pub const D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION: u32 = 16384;
pub const D3D12_FENCE_FLAG_NONE: u32 = 0;

// d3d12sdklayers.h (the debug layer's info queue)
pub const D3D12_MESSAGE_SEVERITY_CORRUPTION: u32 = 0;
pub const D3D12_MESSAGE_SEVERITY_ERROR: u32 = 1;
pub const D3D12_MESSAGE_SEVERITY_WARNING: u32 = 2;
pub const D3D12_MESSAGE_SEVERITY_INFO: u32 = 3;
pub const D3D12_MESSAGE_SEVERITY_MESSAGE: u32 = 4;

/// Zero is a valid value of every field (null pointers, zero numbers).
macro_rules! zeroed_default {
    ($($t:ty),* $(,)?) => {$(
        impl Default for $t {
            // SAFETY: plain C data; all-zero bytes are a valid value of every field.
            fn default() -> Self { unsafe { core::mem::zeroed() } }
        }
    )*};
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct D3D12_CPU_DESCRIPTOR_HANDLE {
    pub ptr: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct D3D12_GPU_DESCRIPTOR_HANDLE {
    pub ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_COMMAND_QUEUE_DESC {
    pub Type: u32,
    pub Priority: i32,
    pub Flags: u32,
    pub NodeMask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_DESCRIPTOR_HEAP_DESC {
    pub Type: u32,
    pub NumDescriptors: u32,
    pub Flags: u32,
    pub NodeMask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_HEAP_PROPERTIES {
    pub Type: u32,
    pub CPUPageProperty: u32,
    pub MemoryPoolPreference: u32,
    pub CreationNodeMask: u32,
    pub VisibleNodeMask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_RESOURCE_DESC {
    pub Dimension: u32,
    pub Alignment: u64,
    pub Width: u64,
    pub Height: u32,
    pub DepthOrArraySize: u16,
    pub MipLevels: u16,
    pub Format: DXGI_FORMAT,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub Layout: u32,
    pub Flags: u32,
}

/// `D3D12_CLEAR_VALUE` (its anonymous union read as the colour).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_CLEAR_VALUE {
    pub Format: DXGI_FORMAT,
    pub Color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_RANGE {
    pub Begin: usize,
    pub End: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_SUBRESOURCE_FOOTPRINT {
    pub Format: DXGI_FORMAT,
    pub Width: u32,
    pub Height: u32,
    pub Depth: u32,
    pub RowPitch: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    pub Offset: u64,
    pub Footprint: D3D12_SUBRESOURCE_FOOTPRINT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union D3D12_TEXTURE_COPY_LOCATION_U {
    pub PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    pub SubresourceIndex: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct D3D12_TEXTURE_COPY_LOCATION {
    pub pResource: VoidPtr,
    pub Type: u32,
    pub u: D3D12_TEXTURE_COPY_LOCATION_U,
}

impl D3D12_TEXTURE_COPY_LOCATION {
    /// Subresource `index` of `resource`.
    pub fn subresource(resource: VoidPtr, index: u32) -> Self {
        let mut u = D3D12_TEXTURE_COPY_LOCATION_U { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default() };
        u.SubresourceIndex = index;
        D3D12_TEXTURE_COPY_LOCATION { pResource: resource, Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, u }
    }
    /// A buffer `resource` laid out as `footprint`.
    pub fn placed(resource: VoidPtr, footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> Self {
        D3D12_TEXTURE_COPY_LOCATION {
            pResource: resource,
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            u: D3D12_TEXTURE_COPY_LOCATION_U { PlacedFootprint: footprint },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_RESOURCE_TRANSITION_BARRIER {
    pub pResource: VoidPtr,
    pub Subresource: u32,
    pub StateBefore: u32,
    pub StateAfter: u32,
}

/// `D3D12_RESOURCE_BARRIER`; the union is its largest member, the transition.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_RESOURCE_BARRIER {
    pub Type: u32,
    pub Flags: u32,
    pub Transition: D3D12_RESOURCE_TRANSITION_BARRIER,
}

impl D3D12_RESOURCE_BARRIER {
    /// Every subresource of `resource` from `before` to `after`.
    pub fn transition(resource: VoidPtr, before: u32, after: u32) -> Self {
        D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Transition: D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: resource,
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_DESCRIPTOR_RANGE {
    pub RangeType: u32,
    pub NumDescriptors: u32,
    pub BaseShaderRegister: u32,
    pub RegisterSpace: u32,
    pub OffsetInDescriptorsFromTableStart: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_ROOT_DESCRIPTOR_TABLE {
    pub NumDescriptorRanges: u32,
    pub pDescriptorRanges: *const D3D12_DESCRIPTOR_RANGE,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_ROOT_CONSTANTS {
    pub ShaderRegister: u32,
    pub RegisterSpace: u32,
    pub Num32BitValues: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_ROOT_DESCRIPTOR {
    pub ShaderRegister: u32,
    pub RegisterSpace: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union D3D12_ROOT_PARAMETER_U {
    pub DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE,
    pub Constants: D3D12_ROOT_CONSTANTS,
    pub Descriptor: D3D12_ROOT_DESCRIPTOR,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct D3D12_ROOT_PARAMETER {
    pub ParameterType: u32,
    pub u: D3D12_ROOT_PARAMETER_U,
    pub ShaderVisibility: u32,
}

impl D3D12_ROOT_PARAMETER {
    fn zeroed_union() -> D3D12_ROOT_PARAMETER_U {
        D3D12_ROOT_PARAMETER_U { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 0, pDescriptorRanges: core::ptr::null() } }
    }
    /// `count` 32-bit root constants at register b`register` (space 0).
    pub fn constants(register: u32, count: u32, visibility: u32) -> Self {
        let mut u = Self::zeroed_union();
        u.Constants = D3D12_ROOT_CONSTANTS { ShaderRegister: register, RegisterSpace: 0, Num32BitValues: count };
        D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, u, ShaderVisibility: visibility }
    }
    /// A descriptor table of `ranges` (which must outlive the serialization).
    pub fn table(ranges: &[D3D12_DESCRIPTOR_RANGE], visibility: u32) -> Self {
        let mut u = Self::zeroed_union();
        u.DescriptorTable = D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: ranges.len() as u32, pDescriptorRanges: ranges.as_ptr() };
        D3D12_ROOT_PARAMETER { ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, u, ShaderVisibility: visibility }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_STATIC_SAMPLER_DESC {
    pub Filter: u32,
    pub AddressU: u32,
    pub AddressV: u32,
    pub AddressW: u32,
    pub MipLODBias: f32,
    pub MaxAnisotropy: u32,
    pub ComparisonFunc: u32,
    pub BorderColor: u32,
    pub MinLOD: f32,
    pub MaxLOD: f32,
    pub ShaderRegister: u32,
    pub RegisterSpace: u32,
    pub ShaderVisibility: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_ROOT_SIGNATURE_DESC {
    pub NumParameters: u32,
    pub pParameters: *const D3D12_ROOT_PARAMETER,
    pub NumStaticSamplers: u32,
    pub pStaticSamplers: *const D3D12_STATIC_SAMPLER_DESC,
    pub Flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_SHADER_BYTECODE {
    pub pShaderBytecode: *const c_void,
    pub BytecodeLength: usize,
}

impl D3D12_SHADER_BYTECODE {
    /// Borrows compiled shader bytes (which must outlive the pipeline creation).
    pub fn of(code: &[u8]) -> Self { D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr() as *const c_void, BytecodeLength: code.len() } }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_STREAM_OUTPUT_DESC {
    pub pSODeclaration: *const c_void,
    pub NumEntries: u32,
    pub pBufferStrides: *const u32,
    pub NumStrides: u32,
    pub RasterizedStream: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_RENDER_TARGET_BLEND_DESC {
    pub BlendEnable: BOOL,
    pub LogicOpEnable: BOOL,
    pub SrcBlend: u32,
    pub DestBlend: u32,
    pub BlendOp: u32,
    pub SrcBlendAlpha: u32,
    pub DestBlendAlpha: u32,
    pub BlendOpAlpha: u32,
    pub LogicOp: u32,
    pub RenderTargetWriteMask: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_BLEND_DESC {
    pub AlphaToCoverageEnable: BOOL,
    pub IndependentBlendEnable: BOOL,
    pub RenderTarget: [D3D12_RENDER_TARGET_BLEND_DESC; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_RASTERIZER_DESC {
    pub FillMode: u32,
    pub CullMode: u32,
    pub FrontCounterClockwise: BOOL,
    pub DepthBias: i32,
    pub DepthBiasClamp: f32,
    pub SlopeScaledDepthBias: f32,
    pub DepthClipEnable: BOOL,
    pub MultisampleEnable: BOOL,
    pub AntialiasedLineEnable: BOOL,
    pub ForcedSampleCount: u32,
    pub ConservativeRaster: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_DEPTH_STENCILOP_DESC {
    pub StencilFailOp: u32,
    pub StencilDepthFailOp: u32,
    pub StencilPassOp: u32,
    pub StencilFunc: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_DEPTH_STENCIL_DESC {
    pub DepthEnable: BOOL,
    pub DepthWriteMask: u32,
    pub DepthFunc: u32,
    pub StencilEnable: BOOL,
    pub StencilReadMask: u8,
    pub StencilWriteMask: u8,
    pub FrontFace: D3D12_DEPTH_STENCILOP_DESC,
    pub BackFace: D3D12_DEPTH_STENCILOP_DESC,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_INPUT_ELEMENT_DESC {
    pub SemanticName: *const c_char,
    pub SemanticIndex: u32,
    pub Format: DXGI_FORMAT,
    pub InputSlot: u32,
    pub AlignedByteOffset: u32,
    pub InputSlotClass: u32,
    pub InstanceDataStepRate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_INPUT_LAYOUT_DESC {
    pub pInputElementDescs: *const D3D12_INPUT_ELEMENT_DESC,
    pub NumElements: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_CACHED_PIPELINE_STATE {
    pub pCachedBlob: *const c_void,
    pub CachedBlobSizeInBytes: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_GRAPHICS_PIPELINE_STATE_DESC {
    pub pRootSignature: VoidPtr,
    pub VS: D3D12_SHADER_BYTECODE,
    pub PS: D3D12_SHADER_BYTECODE,
    pub DS: D3D12_SHADER_BYTECODE,
    pub HS: D3D12_SHADER_BYTECODE,
    pub GS: D3D12_SHADER_BYTECODE,
    pub StreamOutput: D3D12_STREAM_OUTPUT_DESC,
    pub BlendState: D3D12_BLEND_DESC,
    pub SampleMask: u32,
    pub RasterizerState: D3D12_RASTERIZER_DESC,
    pub DepthStencilState: D3D12_DEPTH_STENCIL_DESC,
    pub InputLayout: D3D12_INPUT_LAYOUT_DESC,
    pub IBStripCutValue: u32,
    pub PrimitiveTopologyType: u32,
    pub NumRenderTargets: u32,
    pub RTVFormats: [DXGI_FORMAT; 8],
    pub DSVFormat: DXGI_FORMAT,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub NodeMask: u32,
    pub CachedPSO: D3D12_CACHED_PIPELINE_STATE,
    pub Flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_VERTEX_BUFFER_VIEW {
    pub BufferLocation: u64,
    pub SizeInBytes: u32,
    pub StrideInBytes: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_INDEX_BUFFER_VIEW {
    pub BufferLocation: u64,
    pub SizeInBytes: u32,
    pub Format: DXGI_FORMAT,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_VIEWPORT {
    pub TopLeftX: f32,
    pub TopLeftY: f32,
    pub Width: f32,
    pub Height: f32,
    pub MinDepth: f32,
    pub MaxDepth: f32,
}

pub type D3D12_RECT = RECT;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_BOX {
    pub left: u32,
    pub top: u32,
    pub front: u32,
    pub right: u32,
    pub bottom: u32,
    pub back: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_BUFFER_SRV {
    pub FirstElement: u64,
    pub NumElements: u32,
    pub StructureByteStride: u32,
    pub Flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct D3D12_TEX2D_SRV {
    pub MostDetailedMip: u32,
    pub MipLevels: u32,
    pub PlaneSlice: u32,
    pub ResourceMinLODClamp: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union D3D12_SHADER_RESOURCE_VIEW_DESC_U {
    pub Buffer: D3D12_BUFFER_SRV,
    pub Texture2D: D3D12_TEX2D_SRV,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct D3D12_SHADER_RESOURCE_VIEW_DESC {
    pub Format: DXGI_FORMAT,
    pub ViewDimension: u32,
    pub Shader4ComponentMapping: u32,
    pub u: D3D12_SHADER_RESOURCE_VIEW_DESC_U,
}

impl D3D12_SHADER_RESOURCE_VIEW_DESC {
    /// A 2D texture view of `mip_levels` levels, default component mapping.
    pub fn texture2d(format: DXGI_FORMAT, mip_levels: u32) -> Self {
        let mut u = D3D12_SHADER_RESOURCE_VIEW_DESC_U { Buffer: D3D12_BUFFER_SRV::default() };
        u.Texture2D = D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: mip_levels, PlaneSlice: 0, ResourceMinLODClamp: 0.0 };
        D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            u,
        }
    }
}

/// One message of the debug layer's info queue (`D3D12_MESSAGE`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct D3D12_MESSAGE {
    pub Category: u32,
    pub Severity: u32,
    pub ID: u32,
    pub pDescription: *const c_char,
    pub DescriptionByteLength: usize,
}

zeroed_default!(D3D12_MESSAGE, D3D12_ROOT_DESCRIPTOR_TABLE, D3D12_SHADER_BYTECODE, D3D12_STREAM_OUTPUT_DESC, D3D12_INPUT_LAYOUT_DESC,
                D3D12_CACHED_PIPELINE_STATE, D3D12_GRAPHICS_PIPELINE_STATE_DESC, D3D12_ROOT_SIGNATURE_DESC);

#[link(name = "d3d12", kind = "raw-dylib")]
extern "system" {
    pub fn D3D12CreateDevice(adapter: VoidPtr, minimum_feature_level: u32, riid: *const GUID, device: *mut VoidPtr) -> HRESULT;
    pub fn D3D12SerializeRootSignature(desc: *const D3D12_ROOT_SIGNATURE_DESC, version: u32, blob: *mut VoidPtr, error_blob: *mut VoidPtr)
        -> HRESULT;
    pub fn D3D12GetDebugInterface(riid: *const GUID, debug: *mut VoidPtr) -> HRESULT;
}

// ---------------------------------------------------------------------------
// Typed method wrappers over borrowed interface pointers (slots from sys::vtbl)
// ---------------------------------------------------------------------------

type P = VoidPtr;

/// A borrowed `ID3D12Device*`.
#[derive(Clone, Copy, Debug)]
pub struct Device(pub VoidPtr);

/// A borrowed `ID3D12GraphicsCommandList*`.
#[derive(Clone, Copy, Debug)]
pub struct GraphicsCommandList(pub VoidPtr);

/// A borrowed `ID3D12CommandQueue*`.
#[derive(Clone, Copy, Debug)]
pub struct CommandQueue(pub VoidPtr);

impl Device {
    pub unsafe fn create_command_queue(&self, d: &D3D12_COMMAND_QUEUE_DESC, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_COMMAND_QUEUE, fn(*const D3D12_COMMAND_QUEUE_DESC, *const GUID, *mut P) -> HRESULT, d,
                      &vtbl::id3d12commandqueue::IID, out)
        }
    }
    pub unsafe fn create_command_allocator(&self, kind: u32, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_COMMAND_ALLOCATOR, fn(u32, *const GUID, *mut P) -> HRESULT, kind,
                      &vtbl::id3d12commandallocator::IID, out)
        }
    }
    pub unsafe fn create_graphics_pipeline_state(&self, d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_GRAPHICS_PIPELINE_STATE, fn(*const D3D12_GRAPHICS_PIPELINE_STATE_DESC, *const GUID, *mut P) -> HRESULT,
                      d, &vtbl::id3d12pipelinestate::IID, out)
        }
    }
    /// An `ID3D12GraphicsCommandList`, open for recording.
    pub unsafe fn create_command_list(&self, node_mask: u32, kind: u32, allocator: P, initial: P, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_COMMAND_LIST, fn(u32, u32, P, P, *const GUID, *mut P) -> HRESULT, node_mask, kind, allocator, initial,
                      &vtbl::id3d12graphicscommandlist::IID, out)
        }
    }
    pub unsafe fn create_descriptor_heap(&self, d: &D3D12_DESCRIPTOR_HEAP_DESC, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_DESCRIPTOR_HEAP, fn(*const D3D12_DESCRIPTOR_HEAP_DESC, *const GUID, *mut P) -> HRESULT, d,
                      &vtbl::id3d12descriptorheap::IID, out)
        }
    }
    pub unsafe fn get_descriptor_handle_increment_size(&self, kind: u32) -> u32 {
        unsafe { com_call!(self.0, dev::GET_DESCRIPTOR_HANDLE_INCREMENT_SIZE, fn(u32) -> u32, kind) }
    }
    pub unsafe fn create_root_signature(&self, node_mask: u32, blob: &[u8], out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_ROOT_SIGNATURE, fn(u32, *const c_void, usize, *const GUID, *mut P) -> HRESULT, node_mask,
                      blob.as_ptr() as *const c_void, blob.len(), &vtbl::id3d12rootsignature::IID, out)
        }
    }
    pub unsafe fn create_shader_resource_view(&self, resource: P, d: Option<&D3D12_SHADER_RESOURCE_VIEW_DESC>,
                                              dest: D3D12_CPU_DESCRIPTOR_HANDLE) {
        unsafe {
            com_call!(self.0, dev::CREATE_SHADER_RESOURCE_VIEW, fn(P, *const D3D12_SHADER_RESOURCE_VIEW_DESC, D3D12_CPU_DESCRIPTOR_HANDLE),
                      resource, d.map_or(core::ptr::null(), |x| x as *const _), dest)
        }
    }
    /// A render-target view of the resource's own format (no view description).
    pub unsafe fn create_render_target_view(&self, resource: P, dest: D3D12_CPU_DESCRIPTOR_HANDLE) {
        unsafe {
            com_call!(self.0, dev::CREATE_RENDER_TARGET_VIEW, fn(P, *const c_void, D3D12_CPU_DESCRIPTOR_HANDLE), resource, core::ptr::null(),
                      dest)
        }
    }
    pub unsafe fn create_committed_resource(&self, heap_props: &D3D12_HEAP_PROPERTIES, heap_flags: u32, d: &D3D12_RESOURCE_DESC,
                                            state: u32, clear: Option<&D3D12_CLEAR_VALUE>, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_COMMITTED_RESOURCE,
                      fn(*const D3D12_HEAP_PROPERTIES, u32, *const D3D12_RESOURCE_DESC, u32, *const D3D12_CLEAR_VALUE, *const GUID, *mut P)
                          -> HRESULT,
                      heap_props, heap_flags, d, state, clear.map_or(core::ptr::null(), |x| x as *const _), &vtbl::id3d12resource::IID, out)
        }
    }
    pub unsafe fn create_fence(&self, initial: u64, flags: u32, out: *mut P) -> HRESULT {
        unsafe {
            com_call!(self.0, dev::CREATE_FENCE, fn(u64, u32, *const GUID, *mut P) -> HRESULT, initial, flags, &vtbl::id3d12fence::IID, out)
        }
    }
    pub unsafe fn get_device_removed_reason(&self) -> HRESULT { unsafe { com_call!(self.0, dev::GET_DEVICE_REMOVED_REASON, fn() -> HRESULT) } }
    /// Any of the out pointers may be null.
    pub unsafe fn get_copyable_footprints(&self, d: &D3D12_RESOURCE_DESC, first: u32, count: u32, base_offset: u64,
                                          layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, num_rows: *mut u32, row_sizes: *mut u64,
                                          total_bytes: *mut u64) {
        unsafe {
            com_call!(self.0, dev::GET_COPYABLE_FOOTPRINTS,
                      fn(*const D3D12_RESOURCE_DESC, u32, u32, u64, *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, *mut u32, *mut u64, *mut u64),
                      d, first, count, base_offset, layouts, num_rows, row_sizes, total_bytes)
        }
    }
}

impl GraphicsCommandList {
    pub unsafe fn close(&self) -> HRESULT { unsafe { com_call!(self.0, cl::CLOSE, fn() -> HRESULT) } }
    pub unsafe fn reset(&self, allocator: P, initial: P) -> HRESULT {
        unsafe { com_call!(self.0, cl::RESET, fn(P, P) -> HRESULT, allocator, initial) }
    }
    pub unsafe fn draw_instanced(&self, vertices: u32, instances: u32, start_vertex: u32, start_instance: u32) {
        unsafe { com_call!(self.0, cl::DRAW_INSTANCED, fn(u32, u32, u32, u32), vertices, instances, start_vertex, start_instance) }
    }
    pub unsafe fn draw_indexed_instanced(&self, indices: u32, instances: u32, start_index: u32, base_vertex: i32, start_instance: u32) {
        unsafe {
            com_call!(self.0, cl::DRAW_INDEXED_INSTANCED, fn(u32, u32, u32, i32, u32), indices, instances, start_index, base_vertex,
                      start_instance)
        }
    }
    pub unsafe fn copy_texture_region(&self, dst: &D3D12_TEXTURE_COPY_LOCATION, x: u32, y: u32, z: u32, src: &D3D12_TEXTURE_COPY_LOCATION,
                                      src_box: Option<&D3D12_BOX>) {
        unsafe {
            com_call!(self.0, cl::COPY_TEXTURE_REGION,
                      fn(*const D3D12_TEXTURE_COPY_LOCATION, u32, u32, u32, *const D3D12_TEXTURE_COPY_LOCATION, *const D3D12_BOX), dst, x, y, z,
                      src, src_box.map_or(core::ptr::null(), |b| b as *const _))
        }
    }
    pub unsafe fn ia_set_primitive_topology(&self, t: u32) { unsafe { com_call!(self.0, cl::IA_SET_PRIMITIVE_TOPOLOGY, fn(u32), t) } }
    pub unsafe fn rs_set_viewports(&self, v: &[D3D12_VIEWPORT]) {
        unsafe { com_call!(self.0, cl::RS_SET_VIEWPORTS, fn(u32, *const D3D12_VIEWPORT), v.len() as u32, v.as_ptr()) }
    }
    pub unsafe fn rs_set_scissor_rects(&self, r: &[D3D12_RECT]) {
        unsafe { com_call!(self.0, cl::RS_SET_SCISSOR_RECTS, fn(u32, *const D3D12_RECT), r.len() as u32, r.as_ptr()) }
    }
    pub unsafe fn om_set_blend_factor(&self, factor: &[f32; 4]) {
        unsafe { com_call!(self.0, cl::OM_SET_BLEND_FACTOR, fn(*const f32), factor.as_ptr()) }
    }
    pub unsafe fn set_pipeline_state(&self, pso: P) { unsafe { com_call!(self.0, cl::SET_PIPELINE_STATE, fn(P), pso) } }
    pub unsafe fn resource_barrier(&self, b: &[D3D12_RESOURCE_BARRIER]) {
        unsafe { com_call!(self.0, cl::RESOURCE_BARRIER, fn(u32, *const D3D12_RESOURCE_BARRIER), b.len() as u32, b.as_ptr()) }
    }
    pub unsafe fn set_descriptor_heaps(&self, heaps: &[P]) {
        unsafe { com_call!(self.0, cl::SET_DESCRIPTOR_HEAPS, fn(u32, *const P), heaps.len() as u32, heaps.as_ptr()) }
    }
    pub unsafe fn set_graphics_root_signature(&self, rs: P) { unsafe { com_call!(self.0, cl::SET_GRAPHICS_ROOT_SIGNATURE, fn(P), rs) } }
    pub unsafe fn set_graphics_root_descriptor_table(&self, index: u32, base: D3D12_GPU_DESCRIPTOR_HANDLE) {
        unsafe { com_call!(self.0, cl::SET_GRAPHICS_ROOT_DESCRIPTOR_TABLE, fn(u32, D3D12_GPU_DESCRIPTOR_HANDLE), index, base) }
    }
    /// `count` 32-bit values from `data` into root parameter `index`.
    pub unsafe fn set_graphics_root_32bit_constants(&self, index: u32, count: u32, data: *const c_void, dest_offset: u32) {
        unsafe {
            com_call!(self.0, cl::SET_GRAPHICS_ROOT_32_BIT_CONSTANTS, fn(u32, u32, *const c_void, u32), index, count, data, dest_offset)
        }
    }
    pub unsafe fn ia_set_index_buffer(&self, v: &D3D12_INDEX_BUFFER_VIEW) {
        unsafe { com_call!(self.0, cl::IA_SET_INDEX_BUFFER, fn(*const D3D12_INDEX_BUFFER_VIEW), v) }
    }
    pub unsafe fn ia_set_vertex_buffers(&self, start_slot: u32, v: &[D3D12_VERTEX_BUFFER_VIEW]) {
        unsafe {
            com_call!(self.0, cl::IA_SET_VERTEX_BUFFERS, fn(u32, u32, *const D3D12_VERTEX_BUFFER_VIEW), start_slot, v.len() as u32, v.as_ptr())
        }
    }
    pub unsafe fn om_set_render_targets(&self, rtvs: &[D3D12_CPU_DESCRIPTOR_HANDLE], single_range: bool,
                                        dsv: Option<&D3D12_CPU_DESCRIPTOR_HANDLE>) {
        unsafe {
            com_call!(self.0, cl::OM_SET_RENDER_TARGETS,
                      fn(u32, *const D3D12_CPU_DESCRIPTOR_HANDLE, BOOL, *const D3D12_CPU_DESCRIPTOR_HANDLE), rtvs.len() as u32, rtvs.as_ptr(),
                      single_range as BOOL, dsv.map_or(core::ptr::null(), |d| d as *const _))
        }
    }
    pub unsafe fn clear_render_target_view(&self, rtv: D3D12_CPU_DESCRIPTOR_HANDLE, color: &[f32; 4], rects: &[D3D12_RECT]) {
        unsafe {
            com_call!(self.0, cl::CLEAR_RENDER_TARGET_VIEW, fn(D3D12_CPU_DESCRIPTOR_HANDLE, *const f32, u32, *const D3D12_RECT), rtv,
                      color.as_ptr(), rects.len() as u32, if rects.is_empty() { core::ptr::null() } else { rects.as_ptr() })
        }
    }
}

impl CommandQueue {
    pub unsafe fn execute_command_lists(&self, lists: &[P]) {
        unsafe { com_call!(self.0, queue::EXECUTE_COMMAND_LISTS, fn(u32, *const P), lists.len() as u32, lists.as_ptr()) }
    }
    pub unsafe fn signal(&self, fence: P, value: u64) -> HRESULT { unsafe { com_call!(self.0, queue::SIGNAL, fn(P, u64) -> HRESULT, fence, value) } }
}

/// `ID3D12CommandAllocator::Reset`.
pub unsafe fn command_allocator_reset(allocator: P) -> HRESULT { unsafe { com_call!(allocator, alloc::RESET, fn() -> HRESULT) } }

/// `ID3D12Resource::Map` (`read_range` None: the whole resource may be read).
pub unsafe fn resource_map(resource: P, subresource: u32, read_range: Option<&D3D12_RANGE>, out: *mut *mut c_void) -> HRESULT {
    unsafe {
        com_call!(resource, res::MAP, fn(u32, *const D3D12_RANGE, *mut *mut c_void) -> HRESULT, subresource,
                  read_range.map_or(core::ptr::null(), |r| r as *const _), out)
    }
}

/// `ID3D12Resource::Unmap` (`written_range` None: all of it may have been written).
pub unsafe fn resource_unmap(resource: P, subresource: u32, written_range: Option<&D3D12_RANGE>) {
    unsafe {
        com_call!(resource, res::UNMAP, fn(u32, *const D3D12_RANGE), subresource, written_range.map_or(core::ptr::null(), |r| r as *const _))
    }
}

/// `ID3D12Resource::GetDesc` (structure result through the hidden pointer).
pub unsafe fn resource_get_desc(resource: P) -> D3D12_RESOURCE_DESC {
    let mut d = D3D12_RESOURCE_DESC::default();
    unsafe { com_call!(resource, res::GET_DESC, fn(*mut D3D12_RESOURCE_DESC) -> *mut D3D12_RESOURCE_DESC, &mut d) };
    d
}

/// `ID3D12Resource::GetGPUVirtualAddress`.
pub unsafe fn resource_gpu_virtual_address(resource: P) -> u64 { unsafe { com_call!(resource, res::GET_GPU_VIRTUAL_ADDRESS, fn() -> u64) } }

/// `ID3D12DescriptorHeap::GetCPUDescriptorHandleForHeapStart`.
pub unsafe fn heap_cpu_start(h: P) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    let mut out = D3D12_CPU_DESCRIPTOR_HANDLE::default();
    unsafe {
        com_call!(h, heap::GET_CPU_DESCRIPTOR_HANDLE_FOR_HEAP_START, fn(*mut D3D12_CPU_DESCRIPTOR_HANDLE) -> *mut D3D12_CPU_DESCRIPTOR_HANDLE,
                  &mut out)
    };
    out
}

/// `ID3D12DescriptorHeap::GetGPUDescriptorHandleForHeapStart`.
pub unsafe fn heap_gpu_start(h: P) -> D3D12_GPU_DESCRIPTOR_HANDLE {
    let mut out = D3D12_GPU_DESCRIPTOR_HANDLE::default();
    unsafe {
        com_call!(h, heap::GET_GPU_DESCRIPTOR_HANDLE_FOR_HEAP_START, fn(*mut D3D12_GPU_DESCRIPTOR_HANDLE) -> *mut D3D12_GPU_DESCRIPTOR_HANDLE,
                  &mut out)
    };
    out
}

/// `ID3D12Fence::GetCompletedValue`.
pub unsafe fn fence_completed_value(f: P) -> u64 { unsafe { com_call!(f, fence::GET_COMPLETED_VALUE, fn() -> u64) } }

/// `ID3D12Fence::SetEventOnCompletion`.
pub unsafe fn fence_set_event_on_completion(f: P, value: u64, event: HANDLE) -> HRESULT {
    unsafe { com_call!(f, fence::SET_EVENT_ON_COMPLETION, fn(u64, HANDLE) -> HRESULT, value, event) }
}

/// `ID3D12Debug::EnableDebugLayer` (affects devices created afterwards).
pub unsafe fn debug_enable_debug_layer(debug: P) { unsafe { com_call!(debug, vtbl::id3d12debug::ENABLE_DEBUG_LAYER, fn()) } }

/// The messages stored in an `ID3D12InfoQueue` as (severity, message id,
/// text), oldest first; the queue is cleared.
pub unsafe fn info_queue_take_messages(queue: P) -> Vec<(u32, u32, String)> {
    use vtbl::id3d12infoqueue as iq;
    let mut out = Vec::new();
    // SAFETY: live info queue; GetMessage writes at most the length it reported into a buffer of that size.
    unsafe {
        let n = com_call!(queue, iq::GET_NUM_STORED_MESSAGES, fn() -> u64);
        for i in 0..n {
            let mut len = 0usize;
            let hr = com_call!(queue, iq::GET_MESSAGE, fn(u64, *mut D3D12_MESSAGE, *mut usize) -> HRESULT, i, core::ptr::null_mut(), &mut len);
            if hr < 0 || len < core::mem::size_of::<D3D12_MESSAGE>() {
                continue;
            }
            let mut buf = vec![0u64; len.div_ceil(8)]; // 8-byte aligned, as D3D12_MESSAGE needs
            let m = buf.as_mut_ptr() as *mut D3D12_MESSAGE;
            if com_call!(queue, iq::GET_MESSAGE, fn(u64, *mut D3D12_MESSAGE, *mut usize) -> HRESULT, i, m, &mut len) >= 0 {
                let m = *m;
                out.push((m.Severity, m.ID, super::from_cstr(m.pDescription)));
            }
        }
        com_call!(queue, iq::CLEAR_STORED_MESSAGES, fn());
    }
    out
}
