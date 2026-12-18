//! WebGPU declarations (the standard `webgpu.h`, 2025+ names: `WGPUStringView`,
//! `WGPUShaderSourceWGSL`, `WGPUTexelCopyTextureInfo`), plus `wgpuDevicePoll`
//! from wgpu-native's `wgpu.h`: what the WebGPU renderer and its test use. The
//! implementation is opened at run time ([`WebGpu::open`]: wgpu-native's
//! wgpu_native.dll / libwgpu_native.so / .dylib, or any library exporting the
//! standard entry points), so a machine without one makes `init()` fail
//! instead of the build. Layouts and integer constants are checked against
//! wgpu-native v29's headers (`tools/check_ffi_layout.py`).
//!
//! The pre-2025 header names the C++ backend can also select
//! (`VG_WEBGPU_LEGACY_API`) belong to implementations that are no longer
//! shipped; the port declares the current API only.

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals)]

use core::ffi::{c_char, c_void};
use std::rc::Rc;

use super::Library;

/// Opaque WebGPU objects (reference counted by the implementation).
pub type WGPUInstance = *mut c_void;
pub type WGPUAdapter = *mut c_void;
pub type WGPUDevice = *mut c_void;
pub type WGPUQueue = *mut c_void;
pub type WGPUBuffer = *mut c_void;
pub type WGPUTexture = *mut c_void;
pub type WGPUTextureView = *mut c_void;
pub type WGPUSampler = *mut c_void;
pub type WGPUBindGroup = *mut c_void;
pub type WGPUBindGroupLayout = *mut c_void;
pub type WGPUPipelineLayout = *mut c_void;
pub type WGPURenderPipeline = *mut c_void;
pub type WGPUShaderModule = *mut c_void;
pub type WGPUCommandEncoder = *mut c_void;
pub type WGPUCommandBuffer = *mut c_void;
pub type WGPURenderPassEncoder = *mut c_void;
pub type WGPUSurface = *mut c_void;
pub type WGPUBool = u32;
pub type WGPUFlags = u64;

pub const WGPU_STRLEN: usize = usize::MAX;
pub const WGPU_WHOLE_SIZE: u64 = u64::MAX;
pub const WGPU_DEPTH_SLICE_UNDEFINED: u32 = u32::MAX;

pub const WGPUSType_ShaderSourceWGSL: u32 = 0x0000_0002;
pub const WGPUTextureFormat_Undefined: u32 = 0x0000_0000;
pub const WGPUTextureFormat_RGBA8Unorm: u32 = 0x0000_0016;
pub const WGPUTextureFormat_BGRA8Unorm: u32 = 0x0000_001B;
pub const WGPUTextureDimension_2D: u32 = 0x0000_0002;
pub const WGPUTextureViewDimension_2D: u32 = 0x0000_0002;
pub const WGPUTextureAspect_All: u32 = 0x0000_0001;
pub const WGPUTextureUsage_CopySrc: u64 = 0x0000_0001;
pub const WGPUTextureUsage_CopyDst: u64 = 0x0000_0002;
pub const WGPUTextureUsage_TextureBinding: u64 = 0x0000_0004;
pub const WGPUTextureUsage_RenderAttachment: u64 = 0x0000_0010;
pub const WGPUBufferUsage_MapRead: u64 = 0x0000_0001;
pub const WGPUBufferUsage_CopySrc: u64 = 0x0000_0004;
pub const WGPUBufferUsage_CopyDst: u64 = 0x0000_0008;
pub const WGPUBufferUsage_Index: u64 = 0x0000_0010;
pub const WGPUBufferUsage_Vertex: u64 = 0x0000_0020;
pub const WGPUBufferUsage_Uniform: u64 = 0x0000_0040;
pub const WGPUShaderStage_Vertex: u64 = 0x0000_0001;
pub const WGPUShaderStage_Fragment: u64 = 0x0000_0002;
pub const WGPUBufferBindingType_Uniform: u32 = 0x0000_0002;
pub const WGPUSamplerBindingType_Filtering: u32 = 0x0000_0002;
pub const WGPUTextureSampleType_Float: u32 = 0x0000_0002;
pub const WGPUAddressMode_ClampToEdge: u32 = 0x0000_0001;
pub const WGPUFilterMode_Nearest: u32 = 0x0000_0001;
pub const WGPUFilterMode_Linear: u32 = 0x0000_0002;
pub const WGPUMipmapFilterMode_Nearest: u32 = 0x0000_0001;
pub const WGPUMipmapFilterMode_Linear: u32 = 0x0000_0002;
pub const WGPUVertexFormat_Float32x2: u32 = 0x0000_001D;
pub const WGPUVertexFormat_Unorm8x4: u32 = 0x0000_0009;
pub const WGPUVertexStepMode_Vertex: u32 = 0x0000_0001;
pub const WGPUBlendFactor_One: u32 = 0x0000_0002;
pub const WGPUBlendFactor_SrcAlpha: u32 = 0x0000_0005;
pub const WGPUBlendFactor_OneMinusSrcAlpha: u32 = 0x0000_0006;
pub const WGPUBlendOperation_Add: u32 = 0x0000_0001;
pub const WGPUColorWriteMask_All: u64 = 0x0000_000F;
pub const WGPUOptionalBool_False: u32 = 0x0000_0000;
pub const WGPUCompareFunction_Always: u32 = 0x0000_0008;
pub const WGPUStencilOperation_Keep: u32 = 0x0000_0001;
pub const WGPUPrimitiveTopology_TriangleList: u32 = 0x0000_0004;
pub const WGPUIndexFormat_Undefined: u32 = 0x0000_0000;
pub const WGPUIndexFormat_Uint32: u32 = 0x0000_0002;
pub const WGPUFrontFace_CW: u32 = 0x0000_0002;
pub const WGPUCullMode_None: u32 = 0x0000_0001;
pub const WGPULoadOp_Clear: u32 = 0x0000_0002;
pub const WGPUStoreOp_Store: u32 = 0x0000_0001;
pub const WGPUCallbackMode_WaitAnyOnly: u32 = 0x0000_0001;
pub const WGPUCallbackMode_AllowProcessEvents: u32 = 0x0000_0002;
pub const WGPUCallbackMode_AllowSpontaneous: u32 = 0x0000_0003;
pub const WGPURequestAdapterStatus_Success: u32 = 0x0000_0001;
pub const WGPURequestDeviceStatus_Success: u32 = 0x0000_0001;
pub const WGPUMapAsyncStatus_Success: u32 = 0x0000_0001;
pub const WGPUMapMode_Read: u64 = 0x0000_0001;
pub const WGPUPowerPreference_HighPerformance: u32 = 0x0000_0002;
pub const WGPUBackendType_Undefined: u32 = 0x0000_0000;
pub const WGPUBackendType_D3D12: u32 = 0x0000_0004;
pub const WGPUBackendType_Vulkan: u32 = 0x0000_0006;
pub const WGPUFeatureLevel_Core: u32 = 0x0000_0002;

macro_rules! zeroed_default {
    ($($t:ty),*) => { $(impl Default for $t {
        // SAFETY: a C struct of integers, floats and nullable pointers: all-zero
        // is valid (WebGPU's documented "unset" value for each field).
        fn default() -> Self { unsafe { core::mem::zeroed() } }
    })* };
}

/// `WGPUStringView`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUStringView {
    pub data: *const c_char,
    pub length: usize,
}

impl WGPUStringView {
    /// A view of a static string.
    pub fn of(s: &'static core::ffi::CStr) -> WGPUStringView { WGPUStringView { data: s.as_ptr(), length: s.count_bytes() } }
    /// The text (lossy), or "" for a null view.
    ///
    /// # Safety
    /// `data` must point at `length` bytes (or be NUL-terminated with `WGPU_STRLEN`).
    pub unsafe fn to_string_lossy(&self) -> String {
        if self.data.is_null() {
            return String::new();
        }
        // SAFETY: per the caller's contract.
        unsafe {
            let bytes = if self.length == WGPU_STRLEN {
                core::ffi::CStr::from_ptr(self.data).to_bytes()
            } else {
                core::slice::from_raw_parts(self.data.cast::<u8>(), self.length)
            };
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

/// `WGPUChainedStruct`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUChainedStruct {
    pub next: *mut WGPUChainedStruct,
    pub sType: u32,
}

/// `WGPUShaderSourceWGSL`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUShaderSourceWGSL {
    pub chain: WGPUChainedStruct,
    pub code: WGPUStringView,
}

/// `WGPUShaderModuleDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUShaderModuleDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}

/// `WGPUOrigin3D`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUOrigin3D {
    pub x: u32,
    pub y: u32,
    pub z: u32,
}

/// `WGPUExtent3D`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUExtent3D {
    pub width: u32,
    pub height: u32,
    pub depthOrArrayLayers: u32,
}

/// `WGPUTexelCopyTextureInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUTexelCopyTextureInfo {
    pub texture: WGPUTexture,
    pub mipLevel: u32,
    pub origin: WGPUOrigin3D,
    pub aspect: u32,
}

/// `WGPUTexelCopyBufferLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUTexelCopyBufferLayout {
    pub offset: u64,
    pub bytesPerRow: u32,
    pub rowsPerImage: u32,
}

/// `WGPUTexelCopyBufferInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUTexelCopyBufferInfo {
    pub layout: WGPUTexelCopyBufferLayout,
    pub buffer: WGPUBuffer,
}

/// `WGPUTextureDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUTextureDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub usage: WGPUFlags,
    pub dimension: u32,
    pub size: WGPUExtent3D,
    pub format: u32,
    pub mipLevelCount: u32,
    pub sampleCount: u32,
    pub viewFormatCount: usize,
    pub viewFormats: *const u32,
}

/// `WGPUTextureViewDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUTextureViewDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub format: u32,
    pub dimension: u32,
    pub baseMipLevel: u32,
    pub mipLevelCount: u32,
    pub baseArrayLayer: u32,
    pub arrayLayerCount: u32,
    pub aspect: u32,
    pub usage: WGPUFlags,
}

/// `WGPUBindGroupEntry`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBindGroupEntry {
    pub nextInChain: *mut WGPUChainedStruct,
    pub binding: u32,
    pub buffer: WGPUBuffer,
    pub offset: u64,
    pub size: u64,
    pub sampler: WGPUSampler,
    pub textureView: WGPUTextureView,
}

/// `WGPUBindGroupDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBindGroupDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub layout: WGPUBindGroupLayout,
    pub entryCount: usize,
    pub entries: *const WGPUBindGroupEntry,
}

/// `WGPUBufferDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBufferDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub usage: WGPUFlags,
    pub size: u64,
    pub mappedAtCreation: WGPUBool,
}

/// `WGPUColor`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// `WGPUSamplerDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUSamplerDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub addressModeU: u32,
    pub addressModeV: u32,
    pub addressModeW: u32,
    pub magFilter: u32,
    pub minFilter: u32,
    pub mipmapFilter: u32,
    pub lodMinClamp: f32,
    pub lodMaxClamp: f32,
    pub compare: u32,
    pub maxAnisotropy: u16,
}

/// `WGPUBufferBindingLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBufferBindingLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub type_: u32,
    pub hasDynamicOffset: WGPUBool,
    pub minBindingSize: u64,
}

/// `WGPUSamplerBindingLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUSamplerBindingLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub type_: u32,
}

/// `WGPUTextureBindingLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUTextureBindingLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub sampleType: u32,
    pub viewDimension: u32,
    pub multisampled: WGPUBool,
}

/// `WGPUStorageTextureBindingLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUStorageTextureBindingLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub access: u32,
    pub format: u32,
    pub viewDimension: u32,
}

/// `WGPUBindGroupLayoutEntry`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBindGroupLayoutEntry {
    pub nextInChain: *mut WGPUChainedStruct,
    pub binding: u32,
    pub visibility: WGPUFlags,
    pub bindingArraySize: u32,
    pub buffer: WGPUBufferBindingLayout,
    pub sampler: WGPUSamplerBindingLayout,
    pub texture: WGPUTextureBindingLayout,
    pub storageTexture: WGPUStorageTextureBindingLayout,
}

/// `WGPUBindGroupLayoutDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBindGroupLayoutDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub entryCount: usize,
    pub entries: *const WGPUBindGroupLayoutEntry,
}

/// `WGPUPipelineLayoutDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUPipelineLayoutDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub bindGroupLayoutCount: usize,
    pub bindGroupLayouts: *const WGPUBindGroupLayout,
    pub immediateSize: u32,
}

/// `WGPUVertexAttribute`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUVertexAttribute {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: u32,
    pub offset: u64,
    pub shaderLocation: u32,
}

/// `WGPUVertexBufferLayout`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUVertexBufferLayout {
    pub nextInChain: *mut WGPUChainedStruct,
    pub stepMode: u32,
    pub arrayStride: u64,
    pub attributeCount: usize,
    pub attributes: *const WGPUVertexAttribute,
}

/// `WGPUBlendComponent`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUBlendComponent {
    pub operation: u32,
    pub srcFactor: u32,
    pub dstFactor: u32,
}

/// `WGPUBlendState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUBlendState {
    pub color: WGPUBlendComponent,
    pub alpha: WGPUBlendComponent,
}

/// `WGPUColorTargetState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUColorTargetState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: u32,
    pub blend: *const WGPUBlendState,
    pub writeMask: WGPUFlags,
}

/// `WGPUConstantEntry`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUConstantEntry {
    pub nextInChain: *mut WGPUChainedStruct,
    pub key: WGPUStringView,
    pub value: f64,
}

/// `WGPUFragmentState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUFragmentState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub module: WGPUShaderModule,
    pub entryPoint: WGPUStringView,
    pub constantCount: usize,
    pub constants: *const WGPUConstantEntry,
    pub targetCount: usize,
    pub targets: *const WGPUColorTargetState,
}

/// `WGPUStencilFaceState`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUStencilFaceState {
    pub compare: u32,
    pub failOp: u32,
    pub depthFailOp: u32,
    pub passOp: u32,
}

/// `WGPUDepthStencilState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUDepthStencilState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub format: u32,
    pub depthWriteEnabled: u32,
    pub depthCompare: u32,
    pub stencilFront: WGPUStencilFaceState,
    pub stencilBack: WGPUStencilFaceState,
    pub stencilReadMask: u32,
    pub stencilWriteMask: u32,
    pub depthBias: i32,
    pub depthBiasSlopeScale: f32,
    pub depthBiasClamp: f32,
}

/// `WGPUVertexState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUVertexState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub module: WGPUShaderModule,
    pub entryPoint: WGPUStringView,
    pub constantCount: usize,
    pub constants: *const WGPUConstantEntry,
    pub bufferCount: usize,
    pub buffers: *const WGPUVertexBufferLayout,
}

/// `WGPUPrimitiveState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUPrimitiveState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub topology: u32,
    pub stripIndexFormat: u32,
    pub frontFace: u32,
    pub cullMode: u32,
    pub unclippedDepth: WGPUBool,
}

/// `WGPUMultisampleState`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUMultisampleState {
    pub nextInChain: *mut WGPUChainedStruct,
    pub count: u32,
    pub mask: u32,
    pub alphaToCoverageEnabled: WGPUBool,
}

/// `WGPURenderPipelineDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURenderPipelineDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub layout: WGPUPipelineLayout,
    pub vertex: WGPUVertexState,
    pub primitive: WGPUPrimitiveState,
    pub depthStencil: *const WGPUDepthStencilState,
    pub multisample: WGPUMultisampleState,
    pub fragment: *const WGPUFragmentState,
}

/// `WGPUInstanceDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUInstanceDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub requiredFeatureCount: usize,
    pub requiredFeatures: *const u32,
    pub requiredLimits: *const c_void,
}

/// `WGPURequestAdapterOptions`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURequestAdapterOptions {
    pub nextInChain: *mut WGPUChainedStruct,
    pub featureLevel: u32,
    pub powerPreference: u32,
    pub forceFallbackAdapter: WGPUBool,
    pub backendType: u32,
    pub compatibleSurface: WGPUSurface,
}

/// `WGPURequestAdapterCallback`.
pub type WGPURequestAdapterCallback = Option<unsafe extern "C" fn(u32, WGPUAdapter, WGPUStringView, *mut c_void, *mut c_void)>;
/// `WGPURequestDeviceCallback`.
pub type WGPURequestDeviceCallback = Option<unsafe extern "C" fn(u32, WGPUDevice, WGPUStringView, *mut c_void, *mut c_void)>;
/// `WGPUBufferMapCallback`.
pub type WGPUBufferMapCallback = Option<unsafe extern "C" fn(u32, WGPUStringView, *mut c_void, *mut c_void)>;
/// `WGPUDeviceLostCallback`.
pub type WGPUDeviceLostCallback = Option<unsafe extern "C" fn(*const WGPUDevice, u32, WGPUStringView, *mut c_void, *mut c_void)>;
/// `WGPUUncapturedErrorCallback`.
pub type WGPUUncapturedErrorCallback = Option<unsafe extern "C" fn(*const WGPUDevice, u32, WGPUStringView, *mut c_void, *mut c_void)>;

/// `WGPURequestAdapterCallbackInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURequestAdapterCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: u32,
    pub callback: WGPURequestAdapterCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}

/// `WGPURequestDeviceCallbackInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURequestDeviceCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: u32,
    pub callback: WGPURequestDeviceCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}

/// `WGPUBufferMapCallbackInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUBufferMapCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: u32,
    pub callback: WGPUBufferMapCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}

/// `WGPUDeviceLostCallbackInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUDeviceLostCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub mode: u32,
    pub callback: WGPUDeviceLostCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}

/// `WGPUUncapturedErrorCallbackInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUUncapturedErrorCallbackInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub callback: WGPUUncapturedErrorCallback,
    pub userdata1: *mut c_void,
    pub userdata2: *mut c_void,
}

/// `WGPUQueueDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUQueueDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}

/// `WGPUDeviceDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUDeviceDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub requiredFeatureCount: usize,
    pub requiredFeatures: *const u32,
    pub requiredLimits: *const c_void,
    pub defaultQueue: WGPUQueueDescriptor,
    pub deviceLostCallbackInfo: WGPUDeviceLostCallbackInfo,
    pub uncapturedErrorCallbackInfo: WGPUUncapturedErrorCallbackInfo,
}

/// `WGPUFuture`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WGPUFuture {
    pub id: u64,
}

/// `WGPURenderPassColorAttachment`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURenderPassColorAttachment {
    pub nextInChain: *mut WGPUChainedStruct,
    pub view: WGPUTextureView,
    pub depthSlice: u32,
    pub resolveTarget: WGPUTextureView,
    pub loadOp: u32,
    pub storeOp: u32,
    pub clearValue: WGPUColor,
}

/// `WGPURenderPassDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPURenderPassDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
    pub colorAttachmentCount: usize,
    pub colorAttachments: *const WGPURenderPassColorAttachment,
    pub depthStencilAttachment: *const c_void,
    pub occlusionQuerySet: *mut c_void,
    pub timestampWrites: *const c_void,
}

/// `WGPUCommandEncoderDescriptor` / `WGPUCommandBufferDescriptor`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUCommandEncoderDescriptor {
    pub nextInChain: *mut WGPUChainedStruct,
    pub label: WGPUStringView,
}

/// `WGPUAdapterInfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WGPUAdapterInfo {
    pub nextInChain: *mut WGPUChainedStruct,
    pub vendor: WGPUStringView,
    pub architecture: WGPUStringView,
    pub device: WGPUStringView,
    pub description: WGPUStringView,
    pub backendType: u32,
    pub adapterType: u32,
    pub vendorID: u32,
    pub deviceID: u32,
    pub subgroupMinSize: u32,
    pub subgroupMaxSize: u32,
}

zeroed_default!(WGPUStringView, WGPUChainedStruct, WGPUShaderSourceWGSL, WGPUShaderModuleDescriptor, WGPUTexelCopyTextureInfo, WGPUTexelCopyBufferInfo,
                WGPUTextureDescriptor, WGPUTextureViewDescriptor, WGPUBindGroupEntry, WGPUBindGroupDescriptor, WGPUBufferDescriptor,
                WGPUSamplerDescriptor, WGPUBufferBindingLayout, WGPUSamplerBindingLayout, WGPUTextureBindingLayout, WGPUStorageTextureBindingLayout,
                WGPUBindGroupLayoutEntry, WGPUBindGroupLayoutDescriptor, WGPUPipelineLayoutDescriptor, WGPUVertexAttribute, WGPUVertexBufferLayout,
                WGPUColorTargetState, WGPUConstantEntry, WGPUFragmentState, WGPUDepthStencilState, WGPUVertexState, WGPUPrimitiveState,
                WGPUMultisampleState, WGPURenderPipelineDescriptor, WGPUInstanceDescriptor, WGPURequestAdapterOptions, WGPURequestAdapterCallbackInfo,
                WGPURequestDeviceCallbackInfo, WGPUBufferMapCallbackInfo, WGPUDeviceLostCallbackInfo, WGPUUncapturedErrorCallbackInfo,
                WGPUQueueDescriptor, WGPUDeviceDescriptor, WGPURenderPassColorAttachment, WGPURenderPassDescriptor, WGPUCommandEncoderDescriptor,
                WGPUAdapterInfo);

crate::dyn_api! {
    /// The WebGPU entry points the renderer and its test call.
    pub struct WebGpuApi: "C" {
        wgpuCreateInstance: fn(*const WGPUInstanceDescriptor) -> WGPUInstance,
        wgpuInstanceRelease: fn(WGPUInstance),
        wgpuInstanceRequestAdapter: fn(WGPUInstance, *const WGPURequestAdapterOptions, WGPURequestAdapterCallbackInfo) -> WGPUFuture,
        wgpuInstanceProcessEvents: fn(WGPUInstance),
        wgpuAdapterRequestDevice: fn(WGPUAdapter, *const WGPUDeviceDescriptor, WGPURequestDeviceCallbackInfo) -> WGPUFuture,
        wgpuAdapterGetInfo: fn(WGPUAdapter, *mut WGPUAdapterInfo) -> u32,
        wgpuAdapterInfoFreeMembers: fn(WGPUAdapterInfo),
        wgpuAdapterRelease: fn(WGPUAdapter),
        wgpuDeviceGetQueue: fn(WGPUDevice) -> WGPUQueue,
        wgpuDeviceRelease: fn(WGPUDevice),
        wgpuQueueRelease: fn(WGPUQueue),
        wgpuDeviceCreateShaderModule: fn(WGPUDevice, *const WGPUShaderModuleDescriptor) -> WGPUShaderModule,
        wgpuShaderModuleRelease: fn(WGPUShaderModule),
        wgpuDeviceCreateSampler: fn(WGPUDevice, *const WGPUSamplerDescriptor) -> WGPUSampler,
        wgpuSamplerRelease: fn(WGPUSampler),
        wgpuDeviceCreateBuffer: fn(WGPUDevice, *const WGPUBufferDescriptor) -> WGPUBuffer,
        wgpuBufferRelease: fn(WGPUBuffer),
        wgpuBufferMapAsync: fn(WGPUBuffer, WGPUFlags, usize, usize, WGPUBufferMapCallbackInfo) -> WGPUFuture,
        wgpuBufferGetConstMappedRange: fn(WGPUBuffer, usize, usize) -> *const c_void,
        wgpuBufferUnmap: fn(WGPUBuffer),
        wgpuDeviceCreateBindGroupLayout: fn(WGPUDevice, *const WGPUBindGroupLayoutDescriptor) -> WGPUBindGroupLayout,
        wgpuBindGroupLayoutRelease: fn(WGPUBindGroupLayout),
        wgpuDeviceCreatePipelineLayout: fn(WGPUDevice, *const WGPUPipelineLayoutDescriptor) -> WGPUPipelineLayout,
        wgpuPipelineLayoutRelease: fn(WGPUPipelineLayout),
        wgpuDeviceCreateBindGroup: fn(WGPUDevice, *const WGPUBindGroupDescriptor) -> WGPUBindGroup,
        wgpuBindGroupRelease: fn(WGPUBindGroup),
        wgpuDeviceCreateRenderPipeline: fn(WGPUDevice, *const WGPURenderPipelineDescriptor) -> WGPURenderPipeline,
        wgpuRenderPipelineRelease: fn(WGPURenderPipeline),
        wgpuDeviceCreateTexture: fn(WGPUDevice, *const WGPUTextureDescriptor) -> WGPUTexture,
        wgpuTextureRelease: fn(WGPUTexture),
        wgpuTextureCreateView: fn(WGPUTexture, *const WGPUTextureViewDescriptor) -> WGPUTextureView,
        wgpuTextureViewRelease: fn(WGPUTextureView),
        wgpuQueueWriteTexture: fn(WGPUQueue, *const WGPUTexelCopyTextureInfo, *const c_void, usize, *const WGPUTexelCopyBufferLayout, *const WGPUExtent3D),
        wgpuQueueWriteBuffer: fn(WGPUQueue, WGPUBuffer, u64, *const c_void, usize),
        wgpuQueueSubmit: fn(WGPUQueue, usize, *const WGPUCommandBuffer),
        wgpuDeviceCreateCommandEncoder: fn(WGPUDevice, *const WGPUCommandEncoderDescriptor) -> WGPUCommandEncoder,
        wgpuCommandEncoderBeginRenderPass: fn(WGPUCommandEncoder, *const WGPURenderPassDescriptor) -> WGPURenderPassEncoder,
        wgpuCommandEncoderCopyTextureToBuffer: fn(WGPUCommandEncoder, *const WGPUTexelCopyTextureInfo, *const WGPUTexelCopyBufferInfo, *const WGPUExtent3D),
        wgpuCommandEncoderFinish: fn(WGPUCommandEncoder, *const WGPUCommandEncoderDescriptor) -> WGPUCommandBuffer,
        wgpuCommandEncoderRelease: fn(WGPUCommandEncoder),
        wgpuCommandBufferRelease: fn(WGPUCommandBuffer),
        wgpuRenderPassEncoderSetPipeline: fn(WGPURenderPassEncoder, WGPURenderPipeline),
        wgpuRenderPassEncoderSetVertexBuffer: fn(WGPURenderPassEncoder, u32, WGPUBuffer, u64, u64),
        wgpuRenderPassEncoderSetIndexBuffer: fn(WGPURenderPassEncoder, WGPUBuffer, u32, u64, u64),
        wgpuRenderPassEncoderSetViewport: fn(WGPURenderPassEncoder, f32, f32, f32, f32, f32, f32),
        wgpuRenderPassEncoderSetBlendConstant: fn(WGPURenderPassEncoder, *const WGPUColor),
        wgpuRenderPassEncoderSetBindGroup: fn(WGPURenderPassEncoder, u32, WGPUBindGroup, usize, *const u32),
        wgpuRenderPassEncoderSetScissorRect: fn(WGPURenderPassEncoder, u32, u32, u32, u32),
        wgpuRenderPassEncoderDrawIndexed: fn(WGPURenderPassEncoder, u32, u32, u32, i32, u32),
        wgpuRenderPassEncoderEnd: fn(WGPURenderPassEncoder),
        wgpuRenderPassEncoderRelease: fn(WGPURenderPassEncoder),
    }
}

/// `wgpuDevicePoll` (wgpu-native's `wgpu.h`: waits for submitted work).
pub type WgpuDevicePoll = unsafe extern "C" fn(WGPUDevice, WGPUBool, *const u64) -> WGPUBool;

/// A loaded WebGPU implementation.
pub struct WebGpu {
    _lib: Library,
    pub api: WebGpuApi,
    /// wgpu-native's `wgpuDevicePoll`, when the library has it.
    pub device_poll: Option<WgpuDevicePoll>,
}

impl WebGpu {
    /// Opens wgpu-native by its usual file names; None when it is not installed.
    pub fn open() -> Option<Rc<WebGpu>> {
        let names: &[&str] = if cfg!(windows) {
            &["wgpu_native.dll"]
        } else if cfg!(target_os = "macos") {
            &["libwgpu_native.dylib"]
        } else {
            &["libwgpu_native.so"]
        };
        Self::from_library(Library::open_any(names)?)
    }

    /// Uses a library the application opened (Dawn's webgpu_dawn, another path).
    /// The library stays loaded for the rest of the process: its GPU worker
    /// threads can still run after the last object is released.
    pub fn from_library(mut lib: Library) -> Option<Rc<WebGpu>> {
        lib.keep_loaded();
        let api = WebGpuApi::load(&lib)?;
        // SAFETY: the documented signature of wgpu-native's extension.
        let device_poll = unsafe { lib.get::<WgpuDevicePoll>("wgpuDevicePoll") };
        Some(Rc::new(WebGpu { _lib: lib, api, device_poll }))
    }
}
