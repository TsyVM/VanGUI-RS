//! Direct3D 12 renderer backend (port of `backends/dx12/vg_renderer_dx12.vg`).
//!
//! Implements [`vangui::platform::Renderer`] for D3D12 applications. The
//! application owns the device, the queue, the command lists and the swap
//! chain; the renderer records into [`RendererDx12::cmd_list`] and keeps its
//! own root signature, pipeline state, descriptor heap and per-frame upload
//! buffers.
//!
//! ```ignore
//! let mut r = RendererDx12::new();
//! r.device = device;                              // ID3D12Device*
//! r.rtv_format = DXGI_FORMAT_R8G8B8A8_UNORM;
//! r.num_frames_in_flight = 2;
//! r.init();
//! // every frame, with the frame's command list open and the back buffer in RENDER_TARGET:
//! r.cmd_list = cmd_list;                          // ID3D12GraphicsCommandList*
//! r.set_render_target(back_buffer, rtv, None);    // where VanGUI draws (backdrop blur needs it)
//! r.new_frame();
//! r.sync_font_atlas(ctx.font_atlas_mut());
//! r.render_draw_data(&ctx.draw_data());
//! ```
//!
//! Textures and upload buffers the GPU may still read are released
//! `num_frames_in_flight + 1` frames after their last use (the application
//! waits for its frames in flight, as for its own resources); `shutdown()`
//! expects an idle GPU.
//!
//! Two descriptor models: by default the renderer has its own shader-visible
//! heap of 64 descriptors (slot 0 reserved). With [`RendererDx12::app_srv_heap`]
//! set before `init()` (the 1.x model), its textures take descriptors from the
//! application's heap through `app_alloc` / `app_free`, application textures
//! can be drawn through [`RendererDx12::external_texture`], and backdrop blur
//! is off.
//!
//! C++ → Rust: the C++ public members are public fields; `debug_log` becomes
//! [`RendererDx12::take_log`]. Where the C++ code has undefined behaviour or
//! leaks, the port differs (each place says so): frame resources are indexed
//! by their count, so `num_frames_in_flight` 0 or a change after `init()`
//! cannot index past them; `update_texture` refuses pixel data larger than the
//! texture or than the buffer given; `shutdown()` also drops queued uploads and
//! the descriptor bookkeeping and gives application descriptors back, so a
//! second `init()` starts clean; a queued upload holds a reference to its
//! texture; `sync_font_atlas` acknowledges a re-upload (the C++ one re-uploads
//! every frame once the atlas changed) and gives a rebuilt atlas of another
//! size a new texture.

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::null_mut;

use vangui::draw::blur::{self, MAX_TAPS};
use vangui::draw::draw_list::{DrawCallback, DrawList};
use vangui::platform::Renderer;
use vangui::{BlurRequest, DrawData, DrawIdx, DrawVert, FontAtlas, TextureId, TextureStatus};

use crate::backends::dx11::ortho_projection;
use crate::backends::sys::d3d::{compile, compile_with, Blob, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use crate::backends::sys::d3d12::*;
use crate::backends::sys::dxgi::*;
use crate::backends::sys::{cstr, failed, succeeded, ComPtr, VoidPtr};

// ---------------------------------------------------------------------------
// HLSL shaders (embedded; byte for byte the C++ sources)
// ---------------------------------------------------------------------------

const VS_HLSL: &str = r#"
cbuffer vertexBuffer : register(b0) {
    float4x4 ProjectionMatrix;
};
struct VS_INPUT {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};
struct PS_INPUT {
    float4 pos : SV_POSITION;
    float4 col : COLOR0;
    float2 uv  : TEXCOORD0;
};
PS_INPUT main(VS_INPUT input) {
    PS_INPUT output;
    output.pos = mul(ProjectionMatrix, float4(input.pos.xy, 0.0, 1.0));
    output.col = input.col;
    output.uv  = input.uv;
    return output;
}
"#;

const PS_HLSL: &str = r#"
struct PS_INPUT {
    float4 pos : SV_POSITION;
    float4 col : COLOR0;
    float2 uv  : TEXCOORD0;
};
SamplerState sampler0 : register(s0);
Texture2D texture0 : register(t0);
float4 main(PS_INPUT input) : SV_Target {
    float4 out_col = input.col * texture0.Sample(sampler0, input.uv);
    return out_col;
}
"#;

const BLUR_HLSL: &str = r#"
struct VSOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };
VSOut VS(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}
Texture2D    tex0  : register(t0);
SamplerState samp0 : register(s0);
cbuffer Params : register(b0) {
    float4 g_Step;
    float4 g_Scale;
    float4 g_Rect;
    float4 g_Region;
    float4 g_Misc;
    float4 g_Taps[6];
};
float4 Fetch(float2 uv) { return tex0.Sample(samp0, min(uv, g_Scale.zw)); }
float2 Tap(int k) { float4 t = g_Taps[k >> 1]; return (k & 1) ? t.zw : t.xy; }
float4 PSDown(VSOut i) : SV_TARGET {
    float2 uv = i.uv * g_Scale.xy, d = g_Step.zw;
    return 0.25 * (Fetch(uv + float2(-d.x, -d.y)) + Fetch(uv + float2(d.x, -d.y)) +
                   Fetch(uv + float2(-d.x,  d.y)) + Fetch(uv + float2(d.x,  d.y)));
}
float4 PSBlur(VSOut i) : SV_TARGET {
    float2 uv = i.uv * g_Scale.xy;
    float4 c = Fetch(uv) * Tap(0).y;
    int n = (int)g_Misc.z;
    [unroll] for (int k = 1; k < 12; ++k) {
        if (k < n) {
            float2 t = Tap(k);
            float2 o = g_Step.xy * t.x;
            c += (Fetch(uv + o) + Fetch(uv - o)) * t.y;
        }
    }
    return c;
}
float4 PSComposite(VSOut i) : SV_TARGET {
    float2 p  = i.pos.xy;
    float2 uv = (p - g_Region.xy) * g_Region.zw;
    float3 c  = Fetch(uv).rgb;
    float  l  = dot(c, float3(0.2126, 0.7152, 0.0722));
    c = saturate(lerp(float3(l, l, l), c, g_Misc.y));
    float2 halfsz = (g_Rect.zw - g_Rect.xy) * 0.5;
    float2 centre = (g_Rect.xy + g_Rect.zw) * 0.5;
    float  r = min(g_Misc.x, min(halfsz.x, halfsz.y));
    float2 q = abs(p - centre) - (halfsz - r);
    float  d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    return float4(c, saturate(0.5 - d));
}
"#;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// An application texture: the id carries its shader-visible GPU descriptor
/// (in [`RendererDx12::app_srv_heap`]) with the top bit set. Drawn as it is;
/// never freed here.
pub const EXTERNAL_TEXTURE_BIT: u64 = 1 << 63;

/// `app_alloc`: fills a CPU / GPU descriptor pair of the application's heap;
/// false when it has none to give.
pub type AppAlloc = Box<dyn FnMut(&mut D3D12_CPU_DESCRIPTOR_HANDLE, &mut D3D12_GPU_DESCRIPTOR_HANDLE) -> bool>;
/// `app_free`: takes back a pair `app_alloc` gave.
pub type AppFree = Box<dyn FnMut(D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE)>;

/// The upload buffers of one frame in flight (`VgDx12FrameResources`).
#[derive(Default)]
struct FrameResources {
    vtx_buffer: Option<ComPtr>,
    idx_buffer: Option<ComPtr>,
    vtx_buffer_size: i32,
    idx_buffer_size: i32,
}

/// A texture slot (`VgDx12Texture`).
#[derive(Default)]
struct Texture {
    resource: Option<ComPtr>,
    cpu_handle: D3D12_CPU_DESCRIPTOR_HANDLE,
    gpu_handle: D3D12_GPU_DESCRIPTOR_HANDLE,
    heap_index: u32,
    in_use: bool,
}

/// A resource the GPU may still read (upload buffers of new textures,
/// destroyed textures), released `num_frames_in_flight + 1` frames later
/// together with its descriptor slot.
struct Garbage {
    frame: u64,
    /// Held for its release when the entry is dropped.
    #[allow(dead_code)]
    resource: Option<ComPtr>,
    heap_index: u32,
}

/// A texture upload made before a command list was available: recorded at
/// the start of the first `render_draw_data()` that finds one.
struct PendingUpload {
    upload_buffer: Option<ComPtr>,
    /// The texture (C++: a raw pointer; Rust holds a reference, so a texture
    /// destroyed in between cannot leave the copy a dangling destination).
    dest_resource: Option<ComPtr>,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    /// The texture is already in the pixel-shader-resource state
    /// (`update_texture` before a command list existed), so the flush adds a
    /// SRV → COPY_DEST barrier before copying.
    needs_pre_barrier: bool,
}

/// A backdrop-blur intermediate.
#[derive(Default)]
struct BlurTex {
    res: Option<ComPtr>,
    heap_index: u32,
    srv_gpu: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// Fixed slot in the blur RTV heap (a and b).
    rtv: D3D12_CPU_DESCRIPTOR_HANDLE,
    state: u32,
    format: DXGI_FORMAT,
    w: i32,
    h: i32,
}

#[derive(Clone, Copy)]
enum BlurSlot {
    Source,
    A,
    B,
}

/// Root constants of the blur passes: 44 of the 64 DWORDs; taps packed two to
/// a float4.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BlurParams {
    step: [f32; 4],
    scale: [f32; 4],
    rect: [f32; 4],
    region: [f32; 4],
    misc: [f32; 4],
    taps: [[f32; 4]; MAX_TAPS / 2],
}

const _: () = assert!(size_of::<BlurParams>() == 44 * 4, "blur root constants");

/// A swap-chain buffer is often typeless and viewed through the RTV format;
/// a copy of it keeps the typeless format, so its SRV needs the typed one
/// (`vg_dx12_blur_view_format`).
fn blur_view_format(resource: DXGI_FORMAT, rtv: DXGI_FORMAT) -> DXGI_FORMAT {
    match resource {
        DXGI_FORMAT_R8G8B8A8_TYPELESS
        | DXGI_FORMAT_B8G8R8A8_TYPELESS
        | DXGI_FORMAT_B8G8R8X8_TYPELESS
        | DXGI_FORMAT_R10G10B10A2_TYPELESS
        | DXGI_FORMAT_R16G16B16A16_TYPELESS
        | DXGI_FORMAT_R32G32B32A32_TYPELESS => rtv,
        _ => resource,
    }
}

// ---------------------------------------------------------------------------
// D3D12 helpers
// ---------------------------------------------------------------------------

/// The interface pointer of an optional owned reference (null for None).
fn raw(p: &Option<ComPtr>) -> VoidPtr { p.as_ref().map_or(null_mut(), ComPtr::as_ptr) }

/// Takes over the reference a creation call returned.
///
/// # Safety
/// `p` is null or a new reference handed over by a D3D12 / D3DCompile call.
unsafe fn owned(p: VoidPtr) -> Option<ComPtr> {
    // SAFETY: per the contract.
    unsafe { ComPtr::from_raw(p) }
}

/// An upload-heap buffer of `size` bytes in GENERIC_READ; None on failure.
///
/// # Safety
/// `device` is a live `ID3D12Device*`.
unsafe fn create_upload_buffer(device: Device, size: u64) -> Option<ComPtr> {
    let heap_props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut p: VoidPtr = null_mut();
    // SAFETY: live device; valid descriptions; `p` receives a new reference.
    unsafe {
        let hr = device.create_committed_resource(&heap_props, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut p);
        let buf = owned(p);
        if succeeded(hr) { buf } else { None }
    }
}

/// `D3D12SerializeRootSignature` (version 1) and `CreateRootSignature`; the
/// serializer's message on failure.
///
/// # Safety
/// `device` is a live `ID3D12Device*`; the pointers in `desc` are valid.
unsafe fn create_root_signature(device: Device, desc: &D3D12_ROOT_SIGNATURE_DESC) -> Result<ComPtr, String> {
    let mut blob: VoidPtr = null_mut();
    let mut error: VoidPtr = null_mut();
    // SAFETY: valid description; out pointers receive owned blobs.
    let (hr, blob, error) = unsafe {
        let hr = D3D12SerializeRootSignature(desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, &mut error);
        (hr, owned(blob), owned(error))
    };
    let Some(blob) = blob.filter(|_| succeeded(hr)) else {
        return Err(error.map(|e| String::from_utf8_lossy(Blob(e).bytes()).trim_end_matches('\0').to_string())
            .unwrap_or_else(|| format!("D3D12SerializeRootSignature failed (0x{hr:08X})")));
    };
    let blob = Blob(blob);
    let mut rs: VoidPtr = null_mut();
    // SAFETY: live device; the blob outlives the call.
    unsafe {
        let hr = device.create_root_signature(0, blob.bytes(), &mut rs);
        match owned(rs) {
            Some(rs) if succeeded(hr) => Ok(rs),
            _ => Err(format!("CreateRootSignature failed (0x{hr:08X})")),
        }
    }
}

/// A graphics pipeline state object; None on failure.
///
/// # Safety
/// `device` is a live `ID3D12Device*`; the pointers in `desc` are valid.
unsafe fn create_pipeline(device: Device, desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC) -> Option<ComPtr> {
    let mut p: VoidPtr = null_mut();
    // SAFETY: per the contract; `p` receives a new reference.
    unsafe {
        let hr = device.create_graphics_pipeline_state(desc, &mut p);
        let pso = owned(p);
        if succeeded(hr) { pso } else { None }
    }
}

/// A transition barrier of every subresource of `res`.
///
/// # Safety
/// `cl` is an open command list; `res` a live resource.
unsafe fn barrier(cl: GraphicsCommandList, res: VoidPtr, before: u32, after: u32) {
    // SAFETY: per the contract.
    unsafe { cl.resource_barrier(&[D3D12_RESOURCE_BARRIER::transition(res, before, after)]) }
}

/// Copies `upload` (laid out as `fp`) into subresource 0 of `dest`, then moves
/// `dest` from COPY_DEST to PIXEL_SHADER_RESOURCE.
///
/// # Safety
/// `cl` is an open command list; `dest` and `upload` live resources.
unsafe fn upload_texture_to(cl: GraphicsCommandList, dest: VoidPtr, upload: VoidPtr, fp: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> bool {
    let src_loc = D3D12_TEXTURE_COPY_LOCATION::placed(upload, *fp);
    let dst_loc = D3D12_TEXTURE_COPY_LOCATION::subresource(dest, 0);
    // SAFETY: per the contract.
    unsafe {
        cl.copy_texture_region(&dst_loc, 0, 0, 0, &src_loc, None);
        barrier(cl, dest, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
    }
    true
}

/// Writes `height` rows of `row_bytes` from `pixels` (tightly packed) into the
/// mapped `upload` buffer at `pitch` bytes per row.
///
/// # Safety
/// `upload` is a live upload-heap buffer of at least `pitch * (height - 1) +
/// row_bytes` bytes; `pixels` holds `row_bytes * height` bytes.
unsafe fn fill_upload(upload: VoidPtr, pixels: &[u8], row_bytes: usize, pitch: usize, height: usize) {
    let mut mapped: *mut c_void = null_mut();
    let range = D3D12_RANGE { Begin: 0, End: 0 };
    // SAFETY: per the contract; Map gives the buffer's CPU address.
    unsafe {
        let _ = resource_map(upload, 0, Some(&range), &mut mapped);
        if !mapped.is_null() {
            for y in 0..height {
                core::ptr::copy_nonoverlapping(pixels.as_ptr().add(y * row_bytes), (mapped as *mut u8).add(y * pitch), row_bytes);
            }
            resource_unmap(upload, 0, None);
        }
    }
}

/// Moves a blur intermediate to `to` (no barrier when it is there already).
///
/// # Safety
/// `cl` is an open command list; `t.res` is live.
unsafe fn blur_transition(cl: GraphicsCommandList, t: &mut BlurTex, to: u32) {
    if t.state == to {
        return;
    }
    // SAFETY: per the contract.
    unsafe { barrier(cl, raw(&t.res), t.state, to) };
    t.state = to;
}

/// One fullscreen-triangle pass of the blur into `rtv`, sampling `src`.
///
/// # Safety
/// `cl` is an open command list with the blur root signature and descriptor
/// heap set; `pso`, `rtv` and `src` are live.
unsafe fn blur_pass(cl: GraphicsCommandList, pso: VoidPtr, rtv: D3D12_CPU_DESCRIPTOR_HANDLE, src: D3D12_GPU_DESCRIPTOR_HANDLE, vw: f32, vh: f32,
                    scissor: &D3D12_RECT, p: &BlurParams) {
    // SAFETY: per the contract.
    unsafe {
        cl.set_pipeline_state(pso);
        cl.om_set_render_targets(&[rtv], false, None);
        let vp = D3D12_VIEWPORT { Width: vw, Height: vh, MaxDepth: 1.0, ..Default::default() };
        cl.rs_set_viewports(&[vp]);
        cl.rs_set_scissor_rects(&[*scissor]);
        cl.set_graphics_root_32bit_constants(0, (size_of::<BlurParams>() / 4) as u32, p as *const BlurParams as *const c_void, 0);
        cl.set_graphics_root_descriptor_table(1, src);
        cl.draw_instanced(3, 1, 0, 0);
    }
}

// ---------------------------------------------------------------------------
// The renderer
// ---------------------------------------------------------------------------

/// The Direct3D 12 implementation of [`Renderer`] (`VgRendererDx12`).
pub struct RendererDx12 {
    // Configuration — set before init()
    /// `ID3D12Device*` (borrowed, not AddRef'd).
    pub device: VoidPtr,
    /// `ID3D12GraphicsCommandList*` (borrowed), open while
    /// `render_draw_data()` records. May be null at `init()`: textures created
    /// meanwhile are uploaded by the first `render_draw_data()` that has one.
    pub cmd_list: VoidPtr,
    /// Format of the render target VanGUI draws into (the pipeline's RTV format).
    pub rtv_format: DXGI_FORMAT,
    /// Frames the application keeps in flight: one set of upload buffers per
    /// frame, and how long released resources are kept.
    pub num_frames_in_flight: u32,
    /// The application's shader-visible CBV/SRV/UAV heap (`ID3D12DescriptorHeap*`,
    /// borrowed). Set before `init()`: VanGUI's own textures take their
    /// descriptors from it through `app_alloc` / `app_free`, and
    /// `render_draw_data()` binds it (and `app_sampler_heap`, when given)
    /// instead of a heap of its own, so application textures can be drawn too
    /// ([`RendererDx12::external_texture`]). Backdrop blur is off in this mode.
    /// [found by SFL2.0, its Documents/16 §4]
    pub app_srv_heap: VoidPtr,
    /// The application's sampler heap, bound with `app_srv_heap` (optional).
    pub app_sampler_heap: VoidPtr,
    pub app_alloc: Option<AppAlloc>,
    pub app_free: Option<AppFree>,

    root_signature: Option<ComPtr>,
    pipeline_state: Option<ComPtr>,
    srv_heap: Option<ComPtr>,
    srv_heap_size: u32,
    srv_heap_used: Vec<bool>,
    /// App-heap mode: descriptor slot (1-based, the heap_index of a texture) →
    /// the application's descriptor.
    app_slots: Vec<(D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE)>,
    app_free_slots: Vec<u32>,

    frame_resources: Vec<FrameResources>,
    frame_index: u32,

    textures: Vec<Texture>,
    free_slots: Vec<u32>,

    garbage: Vec<Garbage>,
    frame_counter: u64,
    pending_uploads: Vec<PendingUpload>,

    // Backdrop blur (port of 1.x vangui_impl_dx12.cpp):
    //   target --copy--> source --down--> a --across--> b --down--> a --composite--> target
    blur_root: Option<ComPtr>,
    blur_down: Option<ComPtr>,
    blur_blur: Option<ComPtr>,
    blur_composite: Option<ComPtr>,
    blur_rtv_heap: Option<ComPtr>,
    blur_source: BlurTex,
    blur_a: BlurTex,
    blur_b: BlurTex,
    target: VoidPtr,
    target_rtv: D3D12_CPU_DESCRIPTOR_HANDLE,
    target_dsv: D3D12_CPU_DESCRIPTOR_HANDLE,
    has_target_dsv: bool,
    blur_enabled: bool,

    log: Vec<String>,
}

impl Default for RendererDx12 {
    fn default() -> Self {
        RendererDx12 {
            device: null_mut(),
            cmd_list: null_mut(),
            rtv_format: DXGI_FORMAT_R8G8B8A8_UNORM,
            num_frames_in_flight: 2,
            app_srv_heap: null_mut(),
            app_sampler_heap: null_mut(),
            app_alloc: None,
            app_free: None,
            root_signature: None,
            pipeline_state: None,
            srv_heap: None,
            srv_heap_size: 64,
            srv_heap_used: Vec::new(),
            app_slots: Vec::new(),
            app_free_slots: Vec::new(),
            frame_resources: Vec::new(),
            frame_index: 0,
            textures: Vec::new(),
            free_slots: Vec::new(),
            garbage: Vec::new(),
            frame_counter: 0,
            pending_uploads: Vec::new(),
            blur_root: None,
            blur_down: None,
            blur_blur: None,
            blur_composite: None,
            blur_rtv_heap: None,
            blur_source: BlurTex::default(),
            blur_a: BlurTex::default(),
            blur_b: BlurTex::default(),
            target: null_mut(),
            target_rtv: D3D12_CPU_DESCRIPTOR_HANDLE::default(),
            target_dsv: D3D12_CPU_DESCRIPTOR_HANDLE::default(),
            has_target_dsv: false,
            blur_enabled: true,
            log: Vec::new(),
        }
    }
}

impl RendererDx12 {
    pub fn new() -> RendererDx12 { RendererDx12::default() }

    fn dev(&self) -> Device { Device(self.device) }
    fn cl(&self) -> GraphicsCommandList { GraphicsCommandList(self.cmd_list) }

    /// Backdrop blur needs the render target VanGUI is drawn into, because
    /// D3D12 cannot be asked what is bound. Call every frame before
    /// `render_draw_data()` (the back buffer changes each frame). The target
    /// must be in D3D12_RESOURCE_STATE_RENDER_TARGET and single-sampled.
    /// Without a target, blur commands draw only their tint. The render target
    /// is also bound by `render_draw_data()`; without one, VanGUI draws into
    /// whatever the application bound (the 1.x model).
    pub fn set_render_target(&mut self, target: VoidPtr, rtv: D3D12_CPU_DESCRIPTOR_HANDLE, dsv: Option<D3D12_CPU_DESCRIPTOR_HANDLE>) {
        self.target = target;
        self.target_rtv = rtv;
        self.has_target_dsv = dsv.is_some();
        self.target_dsv = dsv.unwrap_or_default();
    }

    /// Backdrop blur on / off (on by default when the device supports it).
    pub fn set_blur_enabled(&mut self, on: bool) { self.blur_enabled = on; }

    /// An application texture: `gpu` is its shader-visible descriptor in
    /// `app_srv_heap`; drawn as it is, never freed here.
    pub fn external_texture(gpu: D3D12_GPU_DESCRIPTOR_HANDLE) -> TextureId {
        if gpu.ptr != 0 { TextureId(gpu.ptr | EXTERNAL_TEXTURE_BIT) } else { TextureId::NONE }
    }

    pub fn blur_supported(&self) -> bool { self.blur_composite.is_some() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    /// Textures created and not destroyed.
    pub fn texture_count(&self) -> usize { self.textures.iter().filter(|t| t.in_use).count() }

    /// Texture uploads waiting for a command list.
    pub fn pending_upload_count(&self) -> usize { self.pending_uploads.len() }

    /// Resources waiting until the GPU can no longer read them.
    pub fn deferred_release_count(&self) -> usize { self.garbage.len() }

    /// Syncs the font atlas texture: creates it on WantCreate, re-uploads on
    /// WantUpdates and destroys it on WantDestroy. Call once per `new_frame()`
    /// before `render_draw_data()`.
    pub fn sync_font_atlas(&mut self, font: &mut FontAtlas) {
        match font.tex_status() {
            TextureStatus::WantCreate => {
                let id = self.create_texture(font.tex_width(), font.tex_height(), font.pixel_data());
                font.set_tex_id(id);
            }
            TextureStatus::WantUpdates => {
                let id = font.tex_id();
                if self.texture_size(id) == Some((font.tex_width(), font.tex_height())) {
                    self.update_texture(id, font.tex_width(), font.tex_height(), font.pixel_data());
                    font.set_tex_id(id); // Rust: marks the upload done (C++ stays in WantUpdates and re-uploads every frame)
                } else {
                    // Rust: a rebuilt atlas of another size gets a new texture (C++ would copy past the old one).
                    self.destroy_texture(id);
                    let id = self.create_texture(font.tex_width(), font.tex_height(), font.pixel_data());
                    font.set_tex_id(id);
                }
            }
            TextureStatus::WantDestroy => {
                self.destroy_texture(font.tex_id());
                font.set_tex_id(TextureId::NONE);
            }
            _ => {}
        }
    }

    /// The size of a live texture of this renderer.
    fn texture_size(&self, id: TextureId) -> Option<(u32, u32)> {
        let idx = id.0.checked_sub(1)?;
        let tex = self.textures.get(usize::try_from(idx).ok()?).filter(|t| t.in_use)?;
        let res = tex.resource.as_ref()?;
        // SAFETY: live resource.
        let d = unsafe { resource_get_desc(res.as_ptr()) };
        Some((u32::try_from(d.Width).ok()?, d.Height))
    }

    /// Replaces the pixels of a texture (`width` x `height` RGBA, at most the
    /// texture's size). Recorded into `cmd_list`, or at the next
    /// `render_draw_data()` when there is none.
    pub fn update_texture(&mut self, tex_id: TextureId, width: u32, height: u32, pixels: &[u8]) {
        if tex_id == TextureId::NONE || self.device.is_null() || pixels.is_empty() {
            return;
        }
        let idx = tex_id.0 - 1;
        if idx >= self.textures.len() as u64 || !self.textures[idx as usize].in_use {
            return;
        }
        let Some(dest) = self.textures[idx as usize].resource.clone() else { return };
        let dev = self.dev();
        // SAFETY (block): calls on the live device and resources; the copy into
        // the upload buffer stays inside the footprint (checked below).
        unsafe {
            // Build an upload buffer for the new pixel data.
            let res_desc = resource_get_desc(dest.as_ptr());
            // Rust: the rows must fit the texture and the buffer given (C++ trusts the caller).
            if u64::from(width) > res_desc.Width || height > res_desc.Height || pixels.len() < width as usize * height as usize * 4 {
                return;
            }
            let mut upload_size = 0u64;
            let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            dev.get_copyable_footprints(&res_desc, 0, 1, 0, &mut footprint, null_mut(), null_mut(), &mut upload_size);
            let Some(upload) = create_upload_buffer(dev, upload_size) else { return };
            fill_upload(upload.as_ptr(), pixels, width as usize * 4, footprint.Footprint.RowPitch as usize, height as usize);

            // Transition to COPY_DEST, copy, transition back to SRV.
            if !self.cmd_list.is_null() {
                let cl = self.cl();
                barrier(cl, dest.as_ptr(), D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
                upload_texture_to(cl, dest.as_ptr(), upload.as_ptr(), &footprint);
                self.garbage.push(Garbage { frame: self.frame_counter, resource: Some(upload), heap_index: 0 });
            } else {
                // Queue for the next render_draw_data(). The texture is already
                // in SRV state (a previous upload succeeded), so the flush must
                // add a SRV → COPY_DEST barrier first.
                self.pending_uploads.push(PendingUpload {
                    upload_buffer: Some(upload),
                    dest_resource: Some(dest),
                    footprint,
                    needs_pre_barrier: true,
                });
            }
        }
    }

    // ---- Device objects ----

    fn collect_garbage(&mut self, everything: bool) {
        let keep = u64::from(self.num_frames_in_flight) + 1;
        for g in core::mem::take(&mut self.garbage) {
            if everything || self.frame_counter >= g.frame + keep {
                if g.heap_index != 0 {
                    self.free_descriptor(g.heap_index);
                }
                drop(g); // releases the resource
            } else {
                self.garbage.push(g);
            }
        }
    }

    fn create_root_signature(&mut self) -> bool {
        let desc_range = [D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        }];
        let params = [
            // [0] = root constants (projection matrix, float4x4)
            D3D12_ROOT_PARAMETER::constants(0, 16, D3D12_SHADER_VISIBILITY_VERTEX),
            // [1] = SRV descriptor table
            D3D12_ROOT_PARAMETER::table(&desc_range, D3D12_SHADER_VISIBILITY_PIXEL),
        ];
        let static_sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            ShaderRegister: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 2,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &static_sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
                | D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
                | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS
                | D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS,
        };
        // SAFETY: live device; `desc` points at locals that outlive the call.
        match unsafe { create_root_signature(self.dev(), &desc) } {
            Ok(rs) => {
                self.root_signature = Some(rs);
                true
            }
            Err(e) => {
                self.log.push(format!("dx12: {e}"));
                false
            }
        }
    }

    fn create_pipeline_state(&mut self) -> bool {
        let compile_flags = 0u32;
        let vs_blob = match compile_with(VS_HLSL, None, "main", "vs_5_0", compile_flags) {
            Ok(b) => b,
            Err(e) => {
                self.log.push(format!("dx12: {e}"));
                return false;
            }
        };
        let ps_blob = match compile_with(PS_HLSL, None, "main", "ps_5_0", compile_flags) {
            Ok(b) => b,
            Err(e) => {
                self.log.push(format!("dx12: {e}"));
                return false;
            }
        };

        // Input layout matching DrawVert
        let (pos, tex, col) = (cstr("POSITION"), cstr("TEXCOORD"), cstr("COLOR"));
        let element = |name: &std::ffi::CString, format: DXGI_FORMAT, offset: u32| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: name.as_ptr(),
            SemanticIndex: 0,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        };
        let input_layout = [element(&pos, DXGI_FORMAT_R32G32_FLOAT, 0), element(&tex, DXGI_FORMAT_R32G32_FLOAT, 8),
                            element(&col, DXGI_FORMAT_R8G8B8A8_UNORM, 16)];

        let mut pso_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: raw(&self.root_signature),
            VS: D3D12_SHADER_BYTECODE::of(vs_blob.bytes()),
            PS: D3D12_SHADER_BYTECODE::of(ps_blob.bytes()),
            InputLayout: D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: input_layout.as_ptr(), NumElements: 3 },
            NodeMask: 1,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            ..Default::default()
        };
        pso_desc.RTVFormats[0] = self.rtv_format;
        pso_desc.SampleDesc.Count = 1;
        pso_desc.Flags = D3D12_PIPELINE_STATE_FLAG_NONE;

        // Rasterizer
        pso_desc.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        pso_desc.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        pso_desc.RasterizerState.DepthClipEnable = 1;

        // Blend (alpha over; alpha accumulates as 1 - (1 - a)(1 - b))
        let rt_blend = &mut pso_desc.BlendState.RenderTarget[0];
        rt_blend.BlendEnable = 1;
        rt_blend.SrcBlend = D3D12_BLEND_SRC_ALPHA;
        rt_blend.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
        rt_blend.BlendOp = D3D12_BLEND_OP_ADD;
        rt_blend.SrcBlendAlpha = D3D12_BLEND_ONE;
        rt_blend.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
        rt_blend.BlendOpAlpha = D3D12_BLEND_OP_ADD;
        rt_blend.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;

        // Depth/stencil off
        pso_desc.DepthStencilState.DepthEnable = 0;
        pso_desc.DepthStencilState.StencilEnable = 0;

        pso_desc.SampleMask = u32::MAX;

        // SAFETY: live device; the description points at locals that outlive the call.
        self.pipeline_state = unsafe { create_pipeline(self.dev(), &pso_desc) };
        self.pipeline_state.is_some()
    }

    fn create_device_objects(&mut self) -> bool {
        if self.pipeline_state.is_some() {
            return true;
        }
        if self.device.is_null() {
            return false; // Rust: C++ calls through the null device (new_frame() before init())
        }
        if !self.app_srv_heap.is_null() {
            self.app_slots = vec![Default::default()]; // slot 0 unused, as the own heap's font slot
            self.app_free_slots.clear(); // Rust: C++ keeps stale indices past the new slot table
            if !self.create_root_signature() {
                return false;
            }
            return self.create_pipeline_state();
        }

        // Create SRV descriptor heap
        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: self.srv_heap_size,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        let mut heap: VoidPtr = null_mut();
        // SAFETY: live device; `heap` receives a new reference.
        let heap = unsafe {
            let hr = self.dev().create_descriptor_heap(&heap_desc, &mut heap);
            owned(heap).filter(|_| succeeded(hr))
        };
        if heap.is_none() {
            return false;
        }
        self.srv_heap = heap;

        self.srv_heap_used.resize(self.srv_heap_size as usize, false);
        self.srv_heap_used[0] = true; // reserved for font

        if !self.create_root_signature() {
            return false;
        }
        if !self.create_pipeline_state() {
            return false;
        }
        if !self.create_blur_objects() {
            self.log.push("dx12: backdrop blur unavailable (panels show their tint only)".into());
        }
        true
    }

    fn destroy_device_objects(&mut self) {
        self.destroy_blur_objects();
        self.pipeline_state = None;
        self.root_signature = None;
        self.srv_heap = None;
        for fr in &mut self.frame_resources {
            fr.vtx_buffer = None;
            fr.idx_buffer = None;
        }
        for tex in &mut self.textures {
            tex.resource = None;
        }
    }

    // ---- Descriptor allocation ----

    fn alloc_descriptor(&mut self) -> u32 {
        if !self.app_srv_heap.is_null() {
            let mut cpu = D3D12_CPU_DESCRIPTOR_HANDLE::default();
            let mut gpu = D3D12_GPU_DESCRIPTOR_HANDLE::default();
            let Some(alloc) = self.app_alloc.as_mut() else { return 0 };
            if !alloc(&mut cpu, &mut gpu) {
                return 0;
            }
            if let Some(i) = self.app_free_slots.pop() {
                self.app_slots[i as usize] = (cpu, gpu);
                return i;
            }
            self.app_slots.push((cpu, gpu));
            return (self.app_slots.len() - 1) as u32;
        }
        for i in 1..self.srv_heap_size as usize {
            if let Some(used) = self.srv_heap_used.get_mut(i) {
                if !*used {
                    *used = true;
                    return i as u32;
                }
            }
        }
        debug_assert!(false, "SRV descriptor heap exhausted");
        0
    }

    fn free_descriptor(&mut self, index: u32) {
        if !self.app_srv_heap.is_null() {
            let i = index as usize;
            if index > 0 && i < self.app_slots.len() && self.app_slots[i].0.ptr != 0 {
                let (cpu, gpu) = self.app_slots[i];
                if let Some(free) = self.app_free.as_mut() {
                    free(cpu, gpu);
                }
                self.app_slots[i] = Default::default();
                self.app_free_slots.push(index);
            }
            return;
        }
        if index > 0 && index < self.srv_heap_size {
            if let Some(used) = self.srv_heap_used.get_mut(index as usize) {
                *used = false;
            }
        }
    }

    // ---- Upload helpers ----

    fn flush_pending_uploads(&mut self) {
        if self.pending_uploads.is_empty() || self.cmd_list.is_null() {
            return;
        }
        let cl = self.cl();
        for pu in core::mem::take(&mut self.pending_uploads) {
            let (Some(dest), Some(upload)) = (pu.dest_resource, pu.upload_buffer) else { continue };
            // SAFETY: open command list; live resources.
            unsafe {
                if pu.needs_pre_barrier {
                    // Texture is in SRV state from a previous upload; move to COPY_DEST first.
                    barrier(cl, dest.as_ptr(), D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
                }
                upload_texture_to(cl, dest.as_ptr(), upload.as_ptr(), &pu.footprint);
            }
            self.garbage.push(Garbage { frame: self.frame_counter, resource: Some(upload), heap_index: 0 });
        }
    }

    // ---- Render state ----

    /// Binds the descriptor heap(s) of the active model.
    ///
    /// # Safety
    /// `cl` is an open command list.
    unsafe fn set_descriptor_heaps(&self, cl: GraphicsCommandList) {
        // SAFETY: per the contract; the heaps are live.
        unsafe {
            if !self.app_srv_heap.is_null() {
                let app_heaps = [self.app_srv_heap, self.app_sampler_heap];
                cl.set_descriptor_heaps(&app_heaps[..if self.app_sampler_heap.is_null() { 1 } else { 2 }]);
            } else {
                cl.set_descriptor_heaps(&[raw(&self.srv_heap)]);
            }
        }
    }

    fn setup_render_state(&self, dd: &DrawData<'_>, frame: usize) {
        // Projection matrix (orthographic)
        let mvp = ortho_projection(dd.display_pos, dd.display_size);
        let cl = self.cl();
        let fr = &self.frame_resources[frame];
        // SAFETY: open command list; the pipeline objects and the frame's buffers are live.
        unsafe {
            // Set descriptor heap
            self.set_descriptor_heaps(cl);

            cl.set_pipeline_state(raw(&self.pipeline_state));
            cl.set_graphics_root_signature(raw(&self.root_signature));
            cl.set_graphics_root_32bit_constants(0, 16, mvp.as_ptr() as *const c_void, 0);

            // Bind vertex/index buffers
            let vbv = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: resource_gpu_virtual_address(raw(&fr.vtx_buffer)),
                SizeInBytes: (fr.vtx_buffer_size as u32).wrapping_mul(size_of::<DrawVert>() as u32),
                StrideInBytes: size_of::<DrawVert>() as u32,
            };
            cl.ia_set_vertex_buffers(0, &[vbv]);

            let ibv = D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: resource_gpu_virtual_address(raw(&fr.idx_buffer)),
                SizeInBytes: (fr.idx_buffer_size as u32).wrapping_mul(size_of::<DrawIdx>() as u32),
                Format: if size_of::<DrawIdx>() == 2 { DXGI_FORMAT_R16_UINT } else { DXGI_FORMAT_R32_UINT },
            };
            cl.ia_set_index_buffer(&ibv);

            cl.ia_set_primitive_topology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            // Render target: the one set_render_target() named; with none, whatever the
            // application bound (the 1.x model). [found by SFL2.0, its Documents/16 §4:
            // binding the empty handle crashed the driver]
            if self.target_rtv.ptr != 0 {
                cl.om_set_render_targets(&[self.target_rtv], false, if self.has_target_dsv { Some(&self.target_dsv) } else { None });
            }

            // Blend factor
            cl.om_set_blend_factor(&[0.0, 0.0, 0.0, 0.0]);

            // Viewport
            let vp = D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: dd.display_size.x * dd.framebuffer_scale.x,
                Height: dd.display_size.y * dd.framebuffer_scale.y,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            cl.rs_set_viewports(&[vp]);
        }
    }

    // ---- Backdrop blur ----

    fn create_blur_objects(&mut self) -> bool {
        self.destroy_blur_objects();
        if self.device.is_null() {
            return false;
        }
        let dev = self.dev();
        let entries = ["VS", "PSDown", "PSBlur", "PSComposite"];
        let profiles = ["vs_5_0", "ps_5_0", "ps_5_0", "ps_5_0"];
        let mut blobs: Vec<Blob> = Vec::with_capacity(4);
        let mut ok = true;
        for (entry, profile) in entries.iter().zip(profiles) {
            match compile(BLUR_HLSL, "vg_blur", entry, profile) {
                Ok(b) => blobs.push(b),
                Err(e) => {
                    self.log.push(format!("dx12 blur: {e}"));
                    ok = false;
                    break;
                }
            }
        }

        // Root signature: params as constants at b0, one SRV at t0, a linear clamp sampler.
        if ok {
            let srv_range = [D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                ..Default::default()
            }];
            let params = [
                D3D12_ROOT_PARAMETER::constants(0, (size_of::<BlurParams>() / 4) as u32, D3D12_SHADER_VISIBILITY_PIXEL),
                D3D12_ROOT_PARAMETER::table(&srv_range, D3D12_SHADER_VISIBILITY_PIXEL),
            ];
            let sampler = D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
                MaxLOD: D3D12_FLOAT32_MAX,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                ..Default::default()
            };
            let rs = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: 2,
                pParameters: params.as_ptr(),
                NumStaticSamplers: 1,
                pStaticSamplers: &sampler,
                Flags: D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
                    | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS
                    | D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS,
            };
            // SAFETY: live device; `rs` points at locals that outlive the call.
            match unsafe { create_root_signature(dev, &rs) } {
                Ok(r) => self.blur_root = Some(r),
                Err(e) => {
                    self.log.push(format!("dx12 blur: {e}"));
                    ok = false;
                }
            }
        }

        // Three pipelines on one fullscreen triangle: the reductions write the
        // RGBA16F intermediates opaquely; the composite blends onto the target.
        if ok {
            let mut pso = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: raw(&self.blur_root),
                VS: D3D12_SHADER_BYTECODE::of(blobs[0].bytes()),
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                ..Default::default()
            };
            pso.SampleDesc.Count = 1;
            pso.SampleMask = 0xFFFF_FFFF;
            pso.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
            pso.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
            pso.RasterizerState.DepthClipEnable = 1;
            pso.DepthStencilState.DepthEnable = 0;
            pso.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
            pso.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
            pso.RTVFormats[0] = DXGI_FORMAT_R16G16B16A16_FLOAT;
            // SAFETY (block): live device; the descriptions point at blobs and locals that outlive the calls.
            unsafe {
                pso.PS = D3D12_SHADER_BYTECODE::of(blobs[1].bytes());
                self.blur_down = create_pipeline(dev, &pso);
                ok = self.blur_down.is_some();
                if ok {
                    pso.PS = D3D12_SHADER_BYTECODE::of(blobs[2].bytes());
                    self.blur_blur = create_pipeline(dev, &pso);
                    ok = self.blur_blur.is_some();
                }
                let over = &mut pso.BlendState.RenderTarget[0];
                over.BlendEnable = 1;
                over.SrcBlend = D3D12_BLEND_SRC_ALPHA;
                over.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
                over.BlendOp = D3D12_BLEND_OP_ADD;
                over.SrcBlendAlpha = D3D12_BLEND_ONE;
                over.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
                over.BlendOpAlpha = D3D12_BLEND_OP_ADD;
                pso.RTVFormats[0] = self.rtv_format;
                if ok {
                    pso.PS = D3D12_SHADER_BYTECODE::of(blobs[3].bytes());
                    self.blur_composite = create_pipeline(dev, &pso);
                    ok = self.blur_composite.is_some();
                }
            }
        }

        // Two RTV slots, for a and b; RTV descriptors are read at record time.
        if ok {
            let hd = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 2, ..Default::default() };
            let mut heap: VoidPtr = null_mut();
            // SAFETY: live device; `heap` receives a new reference.
            unsafe {
                let hr = dev.create_descriptor_heap(&hd, &mut heap);
                self.blur_rtv_heap = owned(heap).filter(|_| succeeded(hr));
                ok = self.blur_rtv_heap.is_some();
                if ok {
                    let inc = dev.get_descriptor_handle_increment_size(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
                    self.blur_a.rtv = heap_cpu_start(raw(&self.blur_rtv_heap));
                    self.blur_b.rtv = self.blur_a.rtv;
                    self.blur_b.rtv.ptr += inc as usize;
                }
            }
        }
        if !ok {
            self.destroy_blur_objects();
            return false;
        }
        true
    }

    fn destroy_blur_objects(&mut self) {
        self.drop_blur_tex(BlurSlot::Source, false);
        self.drop_blur_tex(BlurSlot::A, false);
        self.drop_blur_tex(BlurSlot::B, false);
        self.blur_a.rtv = D3D12_CPU_DESCRIPTOR_HANDLE::default();
        self.blur_b.rtv = D3D12_CPU_DESCRIPTOR_HANDLE::default();
        self.blur_composite = None;
        self.blur_blur = None;
        self.blur_down = None;
        self.blur_root = None;
        self.blur_rtv_heap = None;
    }

    fn blur_tex(&self, which: BlurSlot) -> &BlurTex {
        match which {
            BlurSlot::Source => &self.blur_source,
            BlurSlot::A => &self.blur_a,
            BlurSlot::B => &self.blur_b,
        }
    }

    fn blur_tex_mut(&mut self, which: BlurSlot) -> &mut BlurTex {
        match which {
            BlurSlot::Source => &mut self.blur_source,
            BlurSlot::A => &mut self.blur_a,
            BlurSlot::B => &mut self.blur_b,
        }
    }

    /// Releases a blur texture and its SRV slot: through the garbage ring while
    /// a command list may still name them, at once when the device is idle.
    fn drop_blur_tex(&mut self, which: BlurSlot, deferred: bool) {
        let t = core::mem::take(self.blur_tex_mut(which));
        if let Some(res) = t.res {
            if deferred {
                self.garbage.push(Garbage { frame: self.frame_counter, resource: Some(res), heap_index: t.heap_index });
            } else {
                drop(res);
                self.free_descriptor(t.heap_index);
            }
        }
        self.blur_tex_mut(which).rtv = t.rtv; // the RTV slot belongs to the heap and stays
    }

    /// Grows a blur texture to at least w x h. A grown texture gets a new SRV
    /// slot too: the old slot may be named by a command list still in flight.
    fn ensure_blur_tex(&mut self, which: BlurSlot, w: i32, h: i32, resource_format: DXGI_FORMAT, view_format: DXGI_FORMAT,
                       render_target: bool) -> bool {
        if w <= 0 || h <= 0 || w > 16384 || h > 16384 {
            return false;
        }
        let t = self.blur_tex(which);
        if t.res.is_some() && t.w >= w && t.h >= h && t.format == resource_format {
            return true;
        }
        let nw = if t.format == resource_format && t.w > w { t.w } else { w };
        let nh = if t.format == resource_format && t.h > h { t.h } else { h };
        self.drop_blur_tex(which, true);

        let slot = self.alloc_descriptor();
        if slot == 0 {
            return false; // heap exhausted: no blur this time
        }
        let srv_heap = raw(&self.srv_heap);
        if srv_heap.is_null() {
            self.free_descriptor(slot); // Rust: the application-heap model has no heap of its own (blur is off there)
            return false;
        }
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: nw as u64,
            Height: nh as u32,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: resource_format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: if render_target { D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET } else { D3D12_RESOURCE_FLAG_NONE },
            ..Default::default()
        };
        let initial = if render_target { D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE } else { D3D12_RESOURCE_STATE_COPY_DEST };
        let dev = self.dev();
        // SAFETY (block): live device and heap; the descriptor slot is ours.
        unsafe {
            let mut p: VoidPtr = null_mut();
            let hr = dev.create_committed_resource(&heap, D3D12_HEAP_FLAG_NONE, &desc, initial, None, &mut p);
            let Some(res) = owned(p).filter(|_| succeeded(hr)) else {
                self.free_descriptor(slot);
                return false;
            };
            let inc = dev.get_descriptor_handle_increment_size(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let mut cpu = heap_cpu_start(srv_heap);
            cpu.ptr += slot as usize * inc as usize;
            let mut srv_gpu = heap_gpu_start(srv_heap);
            srv_gpu.ptr += u64::from(slot) * u64::from(inc);
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC::texture2d(view_format, 1);
            dev.create_shader_resource_view(res.as_ptr(), Some(&srv), cpu);
            let t = self.blur_tex_mut(which);
            if render_target {
                dev.create_render_target_view(res.as_ptr(), t.rtv);
            }
            t.res = Some(res);
            t.srv_gpu = srv_gpu;
            t.heap_index = slot;
            t.state = initial;
            t.format = resource_format;
            t.w = nw;
            t.h = nh;
        }
        true
    }

    fn apply_blur(&mut self, req: &BlurRequest, dd: &DrawData<'_>) {
        let cl = self.cl();
        // SAFETY: live target resource.
        let td = unsafe { resource_get_desc(self.target) };
        if td.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || td.SampleDesc.Count != 1 {
            return;
        }
        let (fb_w, fb_h) = (td.Width as i32, td.Height as i32);
        let Some(pass) = blur::make_pass(req, dd.display_pos, dd.framebuffer_scale, fb_w, fb_h) else { return };
        let Some(rg) = blur::region_for(pass.x0, pass.y0, pass.x1, pass.y1, blur::margin(pass.sigma), fb_w, fb_h) else { return };
        let clip = D3D12_RECT {
            left: pass.cx0.max(pass.x0.floor()) as i32,
            top: pass.cy0.max(pass.y0.floor()) as i32,
            right: pass.cx1.min(pass.x1.ceil()) as i32,
            bottom: pass.cy1.min(pass.y1.ceil()) as i32,
        };
        if clip.right <= clip.left || clip.bottom <= clip.top {
            return;
        }

        let view_format = blur_view_format(td.Format, self.rtv_format);
        let (rw, rh) = (rg.x1 - rg.x0, rg.y1 - rg.y0);
        let f = blur::downsample(pass.sigma);
        let (dw, dh) = ((rw + f - 1) / f, (rh + f - 1) / f);
        if !self.ensure_blur_tex(BlurSlot::Source, rw, rh, td.Format, view_format, false)
            || !self.ensure_blur_tex(BlurSlot::A, dw, dh, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true)
            || !self.ensure_blur_tex(BlurSlot::B, dw, dh, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true)
        {
            return; // nothing recorded yet: the target is as we found it
        }

        // SAFETY (block): open command list; the target, the blur textures,
        // pipelines and heaps are live; the target is in RENDER_TARGET.
        unsafe {
            // Copy the region out.
            barrier(cl, self.target, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE);
            blur_transition(cl, &mut self.blur_source, D3D12_RESOURCE_STATE_COPY_DEST);
            {
                let from = D3D12_TEXTURE_COPY_LOCATION::subresource(self.target, 0);
                let to = D3D12_TEXTURE_COPY_LOCATION::subresource(raw(&self.blur_source.res), 0);
                let bx = D3D12_BOX { left: rg.x0 as u32, top: rg.y0 as u32, front: 0, right: rg.x1 as u32, bottom: rg.y1 as u32, back: 1 };
                cl.copy_texture_region(&to, 0, 0, 0, &from, Some(&bx));
            }
            barrier(cl, self.target, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET);
            blur_transition(cl, &mut self.blur_source, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);

            cl.set_graphics_root_signature(raw(&self.blur_root));
            self.set_descriptor_heaps(cl);
            cl.ia_set_primitive_topology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            let k = blur::make_kernel(pass.sigma / f as f32);
            let mut p = BlurParams::default();
            p.misc[0] = pass.rounding;
            p.misc[1] = pass.saturation;
            p.misc[2] = k.taps as f32;
            for i in 0..k.taps.max(0) as usize {
                p.taps[i >> 1][(i & 1) * 2] = k.offsets[i];
                p.taps[i >> 1][(i & 1) * 2 + 1] = k.weights[i];
            }
            let low = D3D12_RECT { left: 0, top: 0, right: dw, bottom: dh };
            let ff = f as f32;
            let (sw, sh) = (self.blur_source.w as f32, self.blur_source.h as f32);
            let (aw, ah) = (self.blur_a.w as f32, self.blur_a.h as f32);

            // Down: region → a at 1/f; each texel averages its f x f block.
            p.step[2] = if f > 1 { ff * 0.25 / sw } else { 0.0 };
            p.step[3] = if f > 1 { ff * 0.25 / sh } else { 0.0 };
            p.scale[0] = ff * dw as f32 / sw;
            p.scale[1] = ff * dh as f32 / sh;
            p.scale[2] = (rw as f32 - 0.5) / sw;
            p.scale[3] = (rh as f32 - 0.5) / sh;
            blur_transition(cl, &mut self.blur_a, D3D12_RESOURCE_STATE_RENDER_TARGET);
            blur_pass(cl, raw(&self.blur_down), self.blur_a.rtv, self.blur_source.srv_gpu, dw as f32, dh as f32, &low, &p);

            // Blur: a → b across, b → a down.
            p.step[2] = 0.0;
            p.step[3] = 0.0;
            p.scale[0] = dw as f32 / aw;
            p.scale[1] = dh as f32 / ah;
            p.scale[2] = (dw as f32 - 0.5) / aw;
            p.scale[3] = (dh as f32 - 0.5) / ah;
            p.step[0] = 1.0 / aw;
            p.step[1] = 0.0;
            blur_transition(cl, &mut self.blur_a, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
            blur_transition(cl, &mut self.blur_b, D3D12_RESOURCE_STATE_RENDER_TARGET);
            blur_pass(cl, raw(&self.blur_blur), self.blur_b.rtv, self.blur_a.srv_gpu, dw as f32, dh as f32, &low, &p);
            p.step[0] = 0.0;
            p.step[1] = 1.0 / ah;
            blur_transition(cl, &mut self.blur_b, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
            blur_transition(cl, &mut self.blur_a, D3D12_RESOURCE_STATE_RENDER_TARGET);
            blur_pass(cl, raw(&self.blur_blur), self.blur_a.rtv, self.blur_b.srv_gpu, dw as f32, dh as f32, &low, &p);
            blur_transition(cl, &mut self.blur_a, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);

            // Composite a inside the panel's rounded rectangle, on the original target.
            p.rect = [pass.x0, pass.y0, pass.x1, pass.y1];
            p.region[0] = rg.x0 as f32;
            p.region[1] = rg.y0 as f32;
            p.region[2] = 1.0 / (ff * aw);
            p.region[3] = 1.0 / (ff * ah);
            blur_pass(cl, raw(&self.blur_composite), self.target_rtv, self.blur_a.srv_gpu, fb_w as f32, fb_h as f32, &clip, &p);

            // Put the application's binding back, depth included when it named one.
            cl.om_set_render_targets(&[self.target_rtv], false, if self.has_target_dsv { Some(&self.target_dsv) } else { None });
        }
    }
}

impl Renderer for RendererDx12 {
    fn init(&mut self) -> bool {
        debug_assert!(!self.device.is_null(), "D3D12 device must be set before init");
        if self.device.is_null() {
            return false;
        }
        // Rust: at least one set (C++ indexes modulo num_frames_in_flight, dividing by zero at 0).
        self.frame_resources.resize_with(self.num_frames_in_flight.max(1) as usize, FrameResources::default);
        self.create_device_objects()
    }

    /// The caller must have waited for the GPU to go idle (as for any D3D12
    /// teardown) before `shutdown()`.
    fn shutdown(&mut self) {
        self.collect_garbage(true);
        // Rust: the descriptors of live textures go back too (C++ drops them with the
        // heap, leaking application descriptors in the app-heap model).
        let live: Vec<u32> = self.textures.iter().filter(|t| t.in_use && t.heap_index != 0).map(|t| t.heap_index).collect();
        for index in live {
            self.free_descriptor(index);
        }
        self.destroy_device_objects();
        self.frame_resources.clear();
        self.textures.clear();
        self.free_slots.clear();
        // Rust: C++ keeps these, so a second init() inherits stale slots and uploads into freed textures.
        self.pending_uploads.clear();
        self.srv_heap_used.clear();
        self.app_slots.clear();
        self.app_free_slots.clear();
    }

    fn new_frame(&mut self) {
        self.collect_garbage(false);
        if self.pipeline_state.is_none() {
            let _ = self.create_device_objects();
        }
    }

    fn render_draw_data(&mut self, dd: &DrawData<'_>) {
        if self.cmd_list.is_null() || self.pipeline_state.is_none() {
            return;
        }

        // Always advance counters so garbage collection and deferred uploads fire
        // correctly even when there is nothing to draw this frame.
        self.flush_pending_uploads();

        if self.frame_resources.is_empty() {
            // Rust: shutdown() then new_frame() rebuilt the device objects without init().
            self.frame_resources.resize_with(self.num_frames_in_flight.max(1) as usize, FrameResources::default);
        }
        let frame = self.frame_index as usize % self.frame_resources.len();

        // Grow vertex buffer if needed
        let vtx_data = dd.get_vtx_data();
        let idx_data = dd.get_idx_data();
        let vtx_count = vtx_data.len() as i32;
        let idx_count = idx_data.len() as i32;

        if vtx_count == 0 || idx_count == 0 {
            self.frame_index = self.frame_index.wrapping_add(1);
            self.frame_counter += 1;
            return;
        }

        let dev = self.dev();
        let fr = &mut self.frame_resources[frame];
        // SAFETY (block): live device; the upload buffers are sized for the data copied into them.
        unsafe {
            if fr.vtx_buffer.is_none() || fr.vtx_buffer_size < vtx_count {
                fr.vtx_buffer_size = vtx_count.saturating_add(5000);
                fr.vtx_buffer = None;
                fr.vtx_buffer = create_upload_buffer(dev, fr.vtx_buffer_size as u64 * size_of::<DrawVert>() as u64);
            }
            if fr.idx_buffer.is_none() || fr.idx_buffer_size < idx_count {
                fr.idx_buffer_size = idx_count.saturating_add(10000);
                fr.idx_buffer = None;
                fr.idx_buffer = create_upload_buffer(dev, fr.idx_buffer_size as u64 * size_of::<DrawIdx>() as u64);
            }

            // Upload vertex/index data
            let (vb, ib) = (raw(&fr.vtx_buffer), raw(&fr.idx_buffer));
            if vb.is_null() || ib.is_null() {
                return; // allocation failed: skip the frame
            }
            let range = D3D12_RANGE { Begin: 0, End: 0 };
            let mut vtx_mapped: *mut c_void = null_mut();
            let mut idx_mapped: *mut c_void = null_mut();
            if failed(resource_map(vb, 0, Some(&range), &mut vtx_mapped)) || vtx_mapped.is_null() {
                return;
            }
            if failed(resource_map(ib, 0, Some(&range), &mut idx_mapped)) || idx_mapped.is_null() {
                resource_unmap(vb, 0, None);
                return;
            }
            core::ptr::copy_nonoverlapping(vtx_data.as_ptr(), vtx_mapped as *mut DrawVert, vtx_data.len());
            core::ptr::copy_nonoverlapping(idx_data.as_ptr(), idx_mapped as *mut DrawIdx, idx_data.len());
            resource_unmap(vb, 0, None);
            resource_unmap(ib, 0, None);
        }

        // Set pipeline state
        self.setup_render_state(dd, frame);

        // Issue draw commands (indices were rebased into one flat buffer above,
        // so each list's commands are offset by the indices before it).
        let cl = self.cl();
        let mut global_idx_offset = 0u32;
        let clip_off = dd.display_pos;
        let clip_scale = dd.framebuffer_scale;
        for list in &dd.draw_lists {
            for cmd in list.commands() {
                if DrawList::is_blur_command(cmd) {
                    if let Some(req) = list.blur_request(cmd) {
                        if self.blur_enabled && self.blur_composite.is_some() && !self.target.is_null() {
                            self.apply_blur(req, dd);
                            self.setup_render_state(dd, frame);
                        }
                    }
                    continue;
                }
                match cmd.callback {
                    Some(DrawCallback::User(u)) => {
                        (u.func)(cmd, u.user_data);
                        self.setup_render_state(dd, frame); // the callback may have changed any state
                        continue;
                    }
                    Some(DrawCallback::Sampler(_)) | Some(DrawCallback::Blur(_)) => {
                        // C++: the sampler marker is a callback that does nothing (this
                        // renderer keeps its static linear sampler), then the state is set again.
                        self.setup_render_state(dd, frame);
                        continue;
                    }
                    None => {}
                }
                if cmd.elem_count == 0 {
                    continue;
                }
                let mut scissor = D3D12_RECT {
                    left: ((cmd.clip_rect.min.x - clip_off.x) * clip_scale.x) as i32,
                    top: ((cmd.clip_rect.min.y - clip_off.y) * clip_scale.y) as i32,
                    right: ((cmd.clip_rect.max.x - clip_off.x) * clip_scale.x) as i32,
                    bottom: ((cmd.clip_rect.max.y - clip_off.y) * clip_scale.y) as i32,
                };
                // Clamp to the framebuffer to avoid validation errors from negative
                // or out-of-range scissor coordinates.
                let fb_w = (dd.display_size.x * dd.framebuffer_scale.x) as i32;
                let fb_h = (dd.display_size.y * dd.framebuffer_scale.y) as i32;
                scissor.left = scissor.left.max(0);
                scissor.top = scissor.top.max(0);
                scissor.right = scissor.right.min(fb_w);
                scissor.bottom = scissor.bottom.min(fb_h);
                if scissor.right <= scissor.left || scissor.bottom <= scissor.top {
                    continue;
                }
                if u64::from(cmd.idx_offset) + u64::from(global_idx_offset) + u64::from(cmd.elem_count) > idx_count as u64 {
                    continue;
                }
                // SAFETY (block): open command list; the indices are inside the uploaded buffer.
                unsafe {
                    cl.rs_set_scissor_rects(&[scissor]);

                    // Unknown or destroyed ids are skipped, never drawn with a stale binding.
                    let tex_idx = cmd.texture_id.0;
                    if tex_idx & EXTERNAL_TEXTURE_BIT != 0 {
                        cl.set_graphics_root_descriptor_table(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: tex_idx & !EXTERNAL_TEXTURE_BIT });
                        cl.draw_indexed_instanced(cmd.elem_count, 1, cmd.idx_offset + global_idx_offset, 0, 0);
                        continue;
                    }
                    if tex_idx == 0 || tex_idx > self.textures.len() as u64 || !self.textures[(tex_idx - 1) as usize].in_use {
                        continue;
                    }
                    cl.set_graphics_root_descriptor_table(1, self.textures[(tex_idx - 1) as usize].gpu_handle);
                    cl.draw_indexed_instanced(cmd.elem_count, 1, cmd.idx_offset + global_idx_offset, 0, 0);
                }
            }
            global_idx_offset += list.indices().len() as u32;
        }

        self.frame_index = self.frame_index.wrapping_add(1);
        self.frame_counter += 1;
    }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null()
            || (self.srv_heap.is_none() && self.app_srv_heap.is_null())
            || width == 0
            || height == 0
            || width > D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION
            || height > D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION
            || pixels.len() < width as usize * height as usize * 4
        // C++: a null pointer; Rust also refuses a short buffer
        {
            return TextureId::NONE;
        }

        let mut tex = Texture { heap_index: self.alloc_descriptor(), ..Default::default() };
        if tex.heap_index == 0 {
            return TextureId::NONE; // heap full: never overwrite the font slot
        }
        tex.in_use = true;

        let dev = self.dev();
        // Create the texture resource
        let heap_props = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let res_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..Default::default()
        };
        // SAFETY (block): live device (and command list when set); the pixel
        // rows copied into the upload buffer stay inside its footprint.
        unsafe {
            let mut p: VoidPtr = null_mut();
            let hr = dev.create_committed_resource(&heap_props, D3D12_HEAP_FLAG_NONE, &res_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut p);
            tex.resource = owned(p).filter(|_| succeeded(hr));
            if tex.resource.is_none() {
                self.free_descriptor(tex.heap_index);
                return TextureId::NONE;
            }

            // Upload buffer
            let mut upload_size = 0u64;
            dev.get_copyable_footprints(&res_desc, 0, 1, 0, null_mut(), null_mut(), null_mut(), &mut upload_size);
            if let Some(upload_buffer) = create_upload_buffer(dev, upload_size) {
                // Get the exact row pitch from the driver — do NOT use a hand-computed
                // alignment; GetCopyableFootprints may choose a larger value.
                let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
                dev.get_copyable_footprints(&res_desc, 0, 1, 0, &mut footprint, null_mut(), null_mut(), null_mut());
                fill_upload(upload_buffer.as_ptr(), pixels, width as usize * 4, footprint.Footprint.RowPitch as usize, height as usize);

                if !self.cmd_list.is_null() {
                    upload_texture_to(self.cl(), raw(&tex.resource), upload_buffer.as_ptr(), &footprint);
                    // Keep the upload buffer alive until the GPU finishes.
                    self.garbage.push(Garbage { frame: self.frame_counter, resource: Some(upload_buffer), heap_index: 0 });
                } else {
                    // No command list yet — defer until render_draw_data() has one.
                    self.pending_uploads.push(PendingUpload {
                        upload_buffer: Some(upload_buffer),
                        dest_resource: tex.resource.clone(),
                        footprint,
                        needs_pre_barrier: false,
                    });
                }
            }

            // Create SRV
            let srv_desc = D3D12_SHADER_RESOURCE_VIEW_DESC::texture2d(DXGI_FORMAT_R8G8B8A8_UNORM, 1);
            let descriptor_size = dev.get_descriptor_handle_increment_size(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            if !self.app_srv_heap.is_null() {
                (tex.cpu_handle, tex.gpu_handle) = self.app_slots[tex.heap_index as usize];
            } else {
                let heap = raw(&self.srv_heap);
                tex.cpu_handle = heap_cpu_start(heap);
                tex.cpu_handle.ptr += tex.heap_index as usize * descriptor_size as usize;
                tex.gpu_handle = heap_gpu_start(heap);
                tex.gpu_handle.ptr += u64::from(tex.heap_index) * u64::from(descriptor_size);
            }
            dev.create_shader_resource_view(raw(&tex.resource), Some(&srv_desc), tex.cpu_handle);
        }

        // Store (reusing freed slots) and return
        let tex_idx = if let Some(i) = self.free_slots.pop() {
            self.textures[i as usize] = tex;
            u64::from(i)
        } else {
            self.textures.push(tex);
            (self.textures.len() - 1) as u64
        };
        TextureId(tex_idx + 1)
    }

    fn destroy_texture(&mut self, tex_id: TextureId) {
        if tex_id == TextureId::NONE {
            return;
        }
        let idx = tex_id.0 - 1;
        if idx >= self.textures.len() as u64 {
            return;
        }
        let frame = self.frame_counter;
        let tex = &mut self.textures[idx as usize];
        if tex.in_use {
            // In-flight command lists may still sample it: defer the release.
            let g = Garbage { frame, resource: tex.resource.take(), heap_index: tex.heap_index };
            *tex = Texture::default();
            self.garbage.push(g);
            self.free_slots.push(idx as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn external_texture_ids_round_trip() {
        let id = RendererDx12::external_texture(D3D12_GPU_DESCRIPTOR_HANDLE { ptr: 0x1234_5678 });
        assert_eq!(id.0, 0x1234_5678 | EXTERNAL_TEXTURE_BIT);
        assert_eq!(RendererDx12::external_texture(D3D12_GPU_DESCRIPTOR_HANDLE { ptr: 0 }), TextureId::NONE);
    }

    #[test]
    fn blur_params_match_the_root_constants() {
        assert_eq!(size_of::<BlurParams>(), 44 * 4);
        assert_eq!(core::mem::offset_of!(BlurParams, misc), 16 * 4);
        assert_eq!(core::mem::offset_of!(BlurParams, taps), 20 * 4);
    }

    #[test]
    fn typeless_targets_are_viewed_through_the_rtv_format() {
        assert_eq!(blur_view_format(DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM), DXGI_FORMAT_R8G8B8A8_UNORM);
        assert_eq!(blur_view_format(DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM), DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(blur_view_format(DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM), DXGI_FORMAT_R8G8B8A8_UNORM);
        assert_eq!(blur_view_format(DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM), DXGI_FORMAT_R16G16B16A16_FLOAT);
    }

    #[test]
    fn without_a_device_nothing_is_created() {
        let mut r = RendererDx12::new();
        assert_eq!(r.create_texture(4, 4, &[255; 64]), TextureId::NONE);
        r.update_texture(TextureId(1), 4, 4, &[255; 64]);
        r.destroy_texture(TextureId(1));
        r.destroy_texture(TextureId::NONE);
        r.new_frame(); // no device: nothing to build, no crash
        r.render_draw_data(&DrawData::default());
        assert!(!r.blur_supported());
        assert_eq!(r.texture_count(), 0);
        r.shutdown();
    }

    #[test]
    fn own_heap_slots_and_the_garbage_ring() {
        let mut r = RendererDx12::new();
        r.srv_heap_used = vec![false; r.srv_heap_size as usize];
        r.srv_heap_used[0] = true; // the font slot
        assert_eq!(r.alloc_descriptor(), 1);
        assert_eq!(r.alloc_descriptor(), 2);
        r.textures.push(Texture { heap_index: 1, in_use: true, ..Default::default() });
        r.textures.push(Texture { heap_index: 2, in_use: true, ..Default::default() });
        assert_eq!(r.texture_count(), 2);

        r.destroy_texture(TextureId(1));
        assert_eq!(r.texture_count(), 1);
        assert_eq!(r.free_slots, [0]);
        assert_eq!(r.deferred_release_count(), 1);
        r.destroy_texture(TextureId(1)); // already destroyed
        r.destroy_texture(TextureId(999));
        assert_eq!(r.deferred_release_count(), 1);

        // Kept for num_frames_in_flight + 1 frames, then its slot is free again.
        for frame in 0..3 {
            r.frame_counter = frame;
            r.collect_garbage(false);
            assert_eq!(r.deferred_release_count(), 1);
            assert!(r.srv_heap_used[1]);
        }
        r.frame_counter = 3;
        r.collect_garbage(false);
        assert_eq!(r.deferred_release_count(), 0);
        assert!(!r.srv_heap_used[1]);
        assert_eq!(r.alloc_descriptor(), 1);

        r.free_descriptor(0); // the font slot is never freed
        assert!(r.srv_heap_used[0]);
        r.free_descriptor(64); // out of range
    }

    #[test]
    fn app_heap_descriptors_come_from_the_application() {
        let next = Rc::new(RefCell::new(0usize));
        let freed: Rc<RefCell<Vec<usize>>> = Rc::default();
        let mut r = RendererDx12::new();
        r.app_srv_heap = 0x1000 as VoidPtr; // never dereferenced by the slot bookkeeping
        let n = next.clone();
        r.app_alloc = Some(Box::new(move |cpu, gpu| {
            let mut n = n.borrow_mut();
            if *n == 3 {
                return false; // the application's heap is full
            }
            *n += 1;
            cpu.ptr = 0x100 * *n;
            gpu.ptr = 0x1_0000_0000 + 0x100 * *n as u64;
            true
        }));
        let f = freed.clone();
        r.app_free = Some(Box::new(move |cpu, gpu| {
            assert_eq!(gpu.ptr, 0x1_0000_0000 + cpu.ptr as u64);
            f.borrow_mut().push(cpu.ptr);
        }));
        r.app_slots = vec![Default::default()]; // as create_device_objects() leaves it

        assert_eq!(r.alloc_descriptor(), 1);
        assert_eq!(r.alloc_descriptor(), 2);
        r.free_descriptor(1);
        assert_eq!(*freed.borrow(), [0x100]);
        r.free_descriptor(1); // already free: not given back twice
        r.free_descriptor(0);
        r.free_descriptor(9);
        assert_eq!(*freed.borrow(), [0x100]);
        assert_eq!(r.alloc_descriptor(), 1); // the slot is reused, with the application's new descriptor
        assert_eq!(r.app_slots[1].0.ptr, 0x300);
        assert_eq!(r.alloc_descriptor(), 0); // the application has none left
        assert_eq!(*next.borrow(), 3);
    }

    #[test]
    fn sync_font_atlas_without_a_device_leaves_the_atlas_alone() {
        let mut r = RendererDx12::new();
        let mut ctx = vangui::Context::new();
        let atlas = ctx.font_atlas_mut();
        assert_eq!(atlas.tex_status(), TextureStatus::WantCreate);
        r.sync_font_atlas(atlas);
        assert_eq!(atlas.tex_id(), TextureId::NONE);
        assert_eq!(atlas.tex_status(), TextureStatus::WantCreate);
    }
}
