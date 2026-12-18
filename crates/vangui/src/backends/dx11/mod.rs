//! Direct3D 11 renderer backend (port of `backends/dx11/vg_renderer_dx11.vg`).
//!
//! Implements [`vangui::platform::Renderer`]. Two ways to use it:
//!
//! * Renderer-owned device (quick start): `set_hwnd(platform.hwnd())`,
//!   `init()` (device + swap chain: GPU, else WARP), `new_frame()` clears
//!   (`set_clear_color`), `render_draw_data()` draws and presents (`set_vsync`).
//! * Application-owned device (engines, tools; the 1.x model):
//!   `set_device(device, context)`, `init()`; bind your render target, draw
//!   your scene, then `render_draw_data()` draws into the bound target and
//!   restores the pipeline state; you present.
//!
//! Shaders are vs_4_0 / ps_4_0, so feature level 10.0 hardware and WARP work.
//!
//! C++ → Rust: the GPU state lives in an `Rc<RefCell<..>>` shared with the
//! multi-viewport callbacks ([`RendererDx11::install_viewport_callbacks`]);
//! the context's debug log is replaced by [`RendererDx11::take_log`].

pub mod blur;

use std::cell::RefCell;
use std::rc::Rc;

use core::ffi::c_void;

use vangui::core::viewport::{Viewport, ViewportFlags};
use vangui::draw::draw_list::{DrawCallback, DrawList, SamplerFilter};
use vangui::platform::Renderer;
use vangui::{Context, DrawData, DrawIdx, DrawVert, TextureId, Vec2};

use crate::com_call;
use crate::backends::sys::d3d::{compile, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
                      D3D_FEATURE_LEVEL_11_0};
use crate::backends::sys::d3d11::*;
use crate::backends::sys::dxgi::*;
use crate::backends::sys::win32::HWND;
use crate::backends::sys::{release, succeeded, vtbl, VoidPtr, GUID, HRESULT};

use blur::BlurDx11;

pub(crate) const VERTEX_SHADER_HLSL: &str = r#"
cbuffer VgConstants : register(b0) {
    float4x4 projection;
};

struct VSInput {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

struct PSInput {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

PSInput VSMain(VSInput input) {
    PSInput output;
    output.pos = mul(projection, float4(input.pos, 0.0f, 1.0f));
    output.uv  = input.uv;
    output.col = input.col;
    return output;
}
"#;

pub(crate) const PIXEL_SHADER_HLSL: &str = r#"
Texture2D    tex0 : register(t0);
SamplerState samp0 : register(s0);

struct PSInput {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

float4 PSMain(PSInput input) : SV_TARGET {
    float4 tex_col = tex0.Sample(samp0, input.uv);
    return input.col * tex_col;
}
"#;

/// An application texture (the id carries the shader-resource view with the
/// top bit set; drawn as it is, never released here).
pub const EXTERNAL_TEXTURE_BIT: u64 = 1 << 63;

/// Orthographic projection mapping the display rectangle to clip space (the
/// constant buffer of the vertex shader, in the C++ memory order).
pub(crate) fn ortho_projection(display_pos: Vec2, display_size: Vec2) -> [[f32; 4]; 4] {
    let l = display_pos.x;
    let r = display_pos.x + display_size.x;
    let t = display_pos.y;
    let b = display_pos.y + display_size.y;
    [
        [2.0 / (r - l), 0.0, 0.0, 0.0],
        [0.0, 2.0 / (t - b), 0.0, 0.0],
        [0.0, 0.0, 0.5, 0.0],
        [(r + l) / (l - r), (t + b) / (b - t), 0.5, 1.0],
    ]
}

/// Everything setup_render_state() and the draw loop change, so an
/// application's own rendering is unaffected by a VanGUI pass.
struct StateBackup {
    scissor_count: u32,
    viewport_count: u32,
    scissors: [D3D11_RECT; D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
    viewports: [D3D11_VIEWPORT; D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
    rs: VoidPtr,
    blend: VoidPtr,
    blend_factor: [f32; 4],
    sample_mask: u32,
    dss: VoidPtr,
    stencil_ref: u32,
    ps_srv: VoidPtr,
    ps_sampler: VoidPtr,
    ps: VoidPtr,
    vs: VoidPtr,
    gs: VoidPtr,
    vs_cb: VoidPtr,
    topology: u32,
    ib: VoidPtr,
    ib_format: u32,
    ib_offset: u32,
    vb: VoidPtr,
    vb_stride: u32,
    vb_offset: u32,
    layout: VoidPtr,
}

impl StateBackup {
    fn capture(c: DeviceContext) -> StateBackup {
        let n = core::ptr::null_mut();
        let mut s = StateBackup {
            scissor_count: D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE as u32,
            viewport_count: D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE as u32,
            scissors: [D3D11_RECT::default(); D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
            viewports: [D3D11_VIEWPORT::default(); D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
            rs: n,
            blend: n,
            blend_factor: [0.0; 4],
            sample_mask: 0,
            dss: n,
            stencil_ref: 0,
            ps_srv: n,
            ps_sampler: n,
            ps: n,
            vs: n,
            gs: n,
            vs_cb: n,
            topology: 0,
            ib: n,
            ib_format: 0,
            ib_offset: 0,
            vb: n,
            vb_stride: 0,
            vb_offset: 0,
            layout: n,
        };
        // SAFETY: getters on a live context; every reference is released in restore().
        unsafe {
            c.rs_get_scissor_rects(&mut s.scissor_count, s.scissors.as_mut_ptr());
            c.rs_get_viewports(&mut s.viewport_count, s.viewports.as_mut_ptr());
            c.rs_get_state(&mut s.rs);
            c.om_get_blend_state(&mut s.blend, &mut s.blend_factor, &mut s.sample_mask);
            c.om_get_depth_stencil_state(&mut s.dss, &mut s.stencil_ref);
            c.ps_get_shader_resources(0, core::slice::from_mut(&mut s.ps_srv));
            c.ps_get_samplers(0, core::slice::from_mut(&mut s.ps_sampler));
            c.ps_get_shader(&mut s.ps);
            c.vs_get_shader(&mut s.vs);
            c.gs_get_shader(&mut s.gs);
            c.vs_get_constant_buffers(0, core::slice::from_mut(&mut s.vs_cb));
            c.ia_get_primitive_topology(&mut s.topology);
            c.ia_get_index_buffer(&mut s.ib, &mut s.ib_format, &mut s.ib_offset);
            c.ia_get_vertex_buffers(0, &mut s.vb, &mut s.vb_stride, &mut s.vb_offset);
            c.ia_get_input_layout(&mut s.layout);
        }
        s
    }

    fn restore(mut self, c: DeviceContext) {
        // SAFETY: setters on a live context with the captured (owned) references.
        unsafe {
            c.rs_set_scissor_rects(&self.scissors[..self.scissor_count as usize]);
            c.rs_set_viewports(&self.viewports[..self.viewport_count as usize]);
            c.rs_set_state(self.rs);
            release(&mut self.rs);
            c.om_set_blend_state(self.blend, Some(&self.blend_factor), self.sample_mask);
            release(&mut self.blend);
            c.om_set_depth_stencil_state(self.dss, self.stencil_ref);
            release(&mut self.dss);
            c.ps_set_shader_resources(0, &[self.ps_srv]);
            release(&mut self.ps_srv);
            c.ps_set_samplers(0, &[self.ps_sampler]);
            release(&mut self.ps_sampler);
            c.ps_set_shader(self.ps);
            release(&mut self.ps);
            c.vs_set_shader(self.vs);
            release(&mut self.vs);
            c.gs_set_shader(self.gs);
            release(&mut self.gs);
            c.vs_set_constant_buffers(0, &[self.vs_cb]);
            release(&mut self.vs_cb);
            c.ia_set_primitive_topology(self.topology);
            c.ia_set_index_buffer(self.ib, self.ib_format, self.ib_offset);
            release(&mut self.ib);
            c.ia_set_vertex_buffers(0, &[self.vb], &[self.vb_stride], &[self.vb_offset]);
            release(&mut self.vb);
            c.ia_set_input_layout(self.layout);
            release(&mut self.layout);
        }
    }
}

/// One swap chain per secondary OS window.
struct ViewportData {
    swap: VoidPtr,
    rtv: VoidPtr,
}

impl Drop for ViewportData {
    fn drop(&mut self) {
        // SAFETY: owned references (or null).
        unsafe {
            release(&mut self.rtv);
            release(&mut self.swap);
        }
    }
}

/// The GPU state, shared with the viewport callbacks.
pub(crate) struct Core {
    hwnd: HWND,
    pending_device: VoidPtr,
    pending_context: VoidPtr,
    owns_device: bool,
    software_device: bool,
    vsync: bool,
    clear_color: [f32; 4],
    device: VoidPtr,
    context: VoidPtr,
    swap_chain: VoidPtr,
    rtv: VoidPtr,
    vertex_shader: VoidPtr,
    pixel_shader: VoidPtr,
    input_layout: VoidPtr,
    const_buffer: VoidPtr,
    vtx_buffer: VoidPtr,
    idx_buffer: VoidPtr,
    sampler: VoidPtr,
    sampler_nearest: VoidPtr,
    nearest: bool,
    blend_state: VoidPtr,
    depth_stencil: VoidPtr,
    rasterizer_state: VoidPtr,
    vtx_buffer_size: u32,
    idx_buffer_size: u32,
    next_texture_id: u32,
    textures: Vec<(u32, VoidPtr)>,
    blur: BlurDx11,
    blur_enabled: bool,
    /// Target of the render_to() in progress.
    current_rtv: VoidPtr,
    log: Vec<String>,
}

impl Core {
    fn new() -> Core {
        let n = core::ptr::null_mut();
        Core {
            hwnd: n,
            pending_device: n,
            pending_context: n,
            owns_device: true,
            software_device: false,
            vsync: true,
            clear_color: [0.08, 0.08, 0.10, 1.0],
            device: n,
            context: n,
            swap_chain: n,
            rtv: n,
            vertex_shader: n,
            pixel_shader: n,
            input_layout: n,
            const_buffer: n,
            vtx_buffer: n,
            idx_buffer: n,
            sampler: n,
            sampler_nearest: n,
            nearest: false,
            blend_state: n,
            depth_stencil: n,
            rasterizer_state: n,
            vtx_buffer_size: 0,
            idx_buffer_size: 0,
            next_texture_id: 1,
            textures: Vec::new(),
            blur: BlurDx11::default(),
            blur_enabled: true,
            current_rtv: n,
            log: Vec::new(),
        }
    }

    fn dev(&self) -> Device { Device(self.device) }
    fn ctx(&self) -> DeviceContext { DeviceContext(self.context) }

    fn init(&mut self) -> bool {
        if !self.device.is_null() {
            return true; // already initialised
        }
        if !self.pending_device.is_null() && !self.pending_context.is_null() {
            self.device = self.pending_device;
            self.context = self.pending_context;
            // SAFETY: application-owned live interfaces; we keep one reference each.
            unsafe {
                com_call!(self.device, vtbl::iunknown::ADD_REF, fn() -> u32);
                com_call!(self.context, vtbl::iunknown::ADD_REF, fn() -> u32);
            }
            self.owns_device = false;
        } else {
            if self.hwnd.is_null() {
                return false;
            }
            self.owns_device = true;
            if !self.create_device_and_swap_chain() || !self.create_render_target() {
                self.shutdown();
                return false;
            }
        }
        if !self.create_shaders() || !self.create_pipeline_state() {
            self.shutdown();
            return false;
        }
        if !self.blur.init(self.device) {
            self.log.push("dx11: backdrop blur unavailable (panels show their tint only)".into());
        }
        true
    }

    fn shutdown(&mut self) {
        self.blur.shutdown();
        self.release_buffers();
        // SAFETY: owned references (or null).
        unsafe {
            for (_, srv) in self.textures.iter_mut() {
                release(srv); // no SRV leaks
            }
            self.textures.clear();
            for p in [&mut self.blend_state, &mut self.depth_stencil, &mut self.rasterizer_state, &mut self.sampler,
                      &mut self.sampler_nearest, &mut self.const_buffer, &mut self.input_layout, &mut self.pixel_shader,
                      &mut self.vertex_shader, &mut self.rtv, &mut self.swap_chain, &mut self.context, &mut self.device] {
                release(p);
            }
        }
        self.next_texture_id = 1;
        self.software_device = false;
    }

    fn create_device_and_swap_chain(&mut self) -> bool {
        let sd = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 1,
            BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: self.hwnd,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Windowed: 1,
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };
        // Try, in order: the GPU with the debug layer (debug builds), the GPU
        // without it (the debug layer needs the optional "Graphics Tools"
        // feature, and its absence must not stop a debug build from starting),
        // then WARP (remote sessions, VMs, machines without a usable GPU).
        let mut attempts: Vec<(u32, u32)> = Vec::new();
        if cfg!(debug_assertions) {
            attempts.push((D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_DEBUG));
        }
        attempts.push((D3D_DRIVER_TYPE_HARDWARE, 0));
        attempts.push((D3D_DRIVER_TYPE_WARP, 0));
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
        for (driver, flags) in attempts {
            let mut level = 0u32;
            // SAFETY: valid descriptions and out pointers.
            let hr = unsafe {
                D3D11CreateDeviceAndSwapChain(core::ptr::null_mut(), driver, core::ptr::null_mut(), flags, levels.as_ptr(), levels.len() as u32,
                                              D3D11_SDK_VERSION, &sd, &mut self.swap_chain, &mut self.device, &mut level,
                                              &mut self.context)
            };
            if succeeded(hr) && !self.swap_chain.is_null() && !self.device.is_null() && !self.context.is_null() {
                self.software_device = driver == D3D_DRIVER_TYPE_WARP;
                return true;
            }
            // SAFETY: owned references (or null).
            unsafe {
                release(&mut self.swap_chain);
                release(&mut self.context);
                release(&mut self.device);
            }
        }
        self.log.push("dx11: no Direct3D 11 device available (hardware and WARP both failed)".into());
        false
    }

    fn create_render_target(&mut self) -> bool {
        if self.swap_chain.is_null() || self.device.is_null() {
            return false;
        }
        let mut back: VoidPtr = core::ptr::null_mut();
        // SAFETY: live swap chain; the buffer reference is released below.
        unsafe {
            com_call!(self.swap_chain, vtbl::idxgiswapchain::GET_BUFFER, fn(u32, *const GUID, *mut VoidPtr) -> HRESULT, 0,
                      &vtbl::id3d11texture2d::IID, &mut back);
            if back.is_null() {
                return false;
            }
            let hr = self.dev().create_render_target_view(back, &mut self.rtv);
            release(&mut back);
            succeeded(hr)
        }
    }

    fn create_shaders(&mut self) -> bool {
        let vs = match compile(VERTEX_SHADER_HLSL, "vg_vs", "VSMain", "vs_4_0") {
            Ok(b) => b,
            Err(e) => {
                self.log.push(format!("dx11: {e}"));
                return false;
            }
        };
        let dev = self.dev();
        // SAFETY: creation calls on a live device with the compiled bytecode.
        unsafe {
            if !succeeded(dev.create_vertex_shader(vs.bytes(), &mut self.vertex_shader)) {
                return false;
            }
            // Input layout matching DrawVert
            let (pos, tex, col) = (crate::backends::sys::cstr("POSITION"), crate::backends::sys::cstr("TEXCOORD"), crate::backends::sys::cstr("COLOR"));
            let layout = [
                D3D11_INPUT_ELEMENT_DESC { SemanticName: pos.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R32G32_FLOAT, InputSlot: 0,
                                           AlignedByteOffset: 0, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 },
                D3D11_INPUT_ELEMENT_DESC { SemanticName: tex.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R32G32_FLOAT, InputSlot: 0,
                                           AlignedByteOffset: 8, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 },
                D3D11_INPUT_ELEMENT_DESC { SemanticName: col.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R8G8B8A8_UNORM, InputSlot: 0,
                                           AlignedByteOffset: 16, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 },
            ];
            if !succeeded(dev.create_input_layout(&layout, vs.bytes(), &mut self.input_layout)) {
                return false;
            }
        }
        let ps = match compile(PIXEL_SHADER_HLSL, "vg_ps", "PSMain", "ps_4_0") {
            Ok(b) => b,
            Err(e) => {
                self.log.push(format!("dx11: {e}"));
                return false;
            }
        };
        // SAFETY: as above.
        unsafe { succeeded(dev.create_pixel_shader(ps.bytes(), &mut self.pixel_shader)) }
    }

    fn create_pipeline_state(&mut self) -> bool {
        let dev = self.dev();
        // SAFETY: creation calls on a live device.
        unsafe {
            // Constant buffer for the projection matrix
            let cbd = D3D11_BUFFER_DESC { ByteWidth: 64, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER,
                                          CPUAccessFlags: D3D11_CPU_ACCESS_WRITE, ..Default::default() };
            if !succeeded(dev.create_buffer(&cbd, None, &mut self.const_buffer)) {
                return false;
            }
            let mut sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                ..Default::default()
            };
            if !succeeded(dev.create_sampler_state(&sd, &mut self.sampler)) {
                return false;
            }
            sd.Filter = D3D11_FILTER_MIN_MAG_MIP_POINT; // DrawList::add_sampler_filter(Nearest)
            if !succeeded(dev.create_sampler_state(&sd, &mut self.sampler_nearest)) {
                return false;
            }
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: 1,
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL,
            };
            if !succeeded(dev.create_blend_state(&bd, &mut self.blend_state)) {
                return false;
            }
            let dsd = D3D11_DEPTH_STENCIL_DESC { DepthEnable: 0, StencilEnable: 0, ..Default::default() };
            if !succeeded(dev.create_depth_stencil_state(&dsd, &mut self.depth_stencil)) {
                return false;
            }
            let rd = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: 1, DepthClipEnable: 1,
                                             ..Default::default() };
            succeeded(dev.create_rasterizer_state(&rd, &mut self.rasterizer_state))
        }
    }

    fn ensure_vertex_buffer(&mut self, count: u32) -> bool {
        if !self.vtx_buffer.is_null() && self.vtx_buffer_size >= count {
            return true;
        }
        // SAFETY: owned reference (or null).
        unsafe { release(&mut self.vtx_buffer) };
        self.vtx_buffer_size = count.max(self.vtx_buffer_size.saturating_mul(2)).max(4096);
        let bd = D3D11_BUFFER_DESC {
            ByteWidth: self.vtx_buffer_size * core::mem::size_of::<DrawVert>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_VERTEX_BUFFER,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE,
            ..Default::default()
        };
        // SAFETY: creation on a live device.
        if !succeeded(unsafe { self.dev().create_buffer(&bd, None, &mut self.vtx_buffer) }) {
            self.vtx_buffer = core::ptr::null_mut();
            self.vtx_buffer_size = 0;
            return false;
        }
        true
    }

    fn ensure_index_buffer(&mut self, count: u32) -> bool {
        if !self.idx_buffer.is_null() && self.idx_buffer_size >= count {
            return true;
        }
        // SAFETY: owned reference (or null).
        unsafe { release(&mut self.idx_buffer) };
        self.idx_buffer_size = count.max(self.idx_buffer_size.saturating_mul(2)).max(8192);
        let bd = D3D11_BUFFER_DESC {
            ByteWidth: self.idx_buffer_size * core::mem::size_of::<DrawIdx>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_INDEX_BUFFER,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE,
            ..Default::default()
        };
        // SAFETY: creation on a live device.
        if !succeeded(unsafe { self.dev().create_buffer(&bd, None, &mut self.idx_buffer) }) {
            self.idx_buffer = core::ptr::null_mut();
            self.idx_buffer_size = 0;
            return false;
        }
        true
    }

    fn release_buffers(&mut self) {
        // SAFETY: owned references (or null).
        unsafe {
            release(&mut self.vtx_buffer);
            release(&mut self.idx_buffer);
        }
        self.vtx_buffer_size = 0;
        self.idx_buffer_size = 0;
    }

    fn setup_render_state(&mut self, dd: &DrawData<'_>) {
        let c = self.ctx();
        let rt = if self.current_rtv.is_null() { self.rtv } else { self.current_rtv };
        // SAFETY: setters on a live context with our live objects.
        unsafe {
            c.om_set_render_targets(&[rt], core::ptr::null_mut());
            let vp = D3D11_VIEWPORT { Width: dd.display_size.x * dd.framebuffer_scale.x, Height: dd.display_size.y * dd.framebuffer_scale.y,
                                      MaxDepth: 1.0, ..Default::default() };
            c.rs_set_viewports(&[vp]);
            c.om_set_blend_state(self.blend_state, None, 0xFFFF_FFFF);
            c.om_set_depth_stencil_state(self.depth_stencil, 0);
            c.rs_set_state(self.rasterizer_state);
            c.ia_set_input_layout(self.input_layout);
            c.ia_set_primitive_topology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.ia_set_vertex_buffers(0, &[self.vtx_buffer], &[core::mem::size_of::<DrawVert>() as u32], &[0]);
            c.ia_set_index_buffer(self.idx_buffer, DXGI_FORMAT_R32_UINT, 0);
            c.vs_set_shader(self.vertex_shader);
            c.gs_set_shader(core::ptr::null_mut()); // an application's leftover stages must not run on UI triangles
            c.hs_set_shader(core::ptr::null_mut());
            c.ds_set_shader(core::ptr::null_mut());
            c.vs_set_constant_buffers(0, &[self.const_buffer]);
            c.ps_set_shader(self.pixel_shader);
            let samp = if self.nearest && !self.sampler_nearest.is_null() { self.sampler_nearest } else { self.sampler };
            c.ps_set_samplers(0, &[samp]);
        }
    }

    fn update_projection(&mut self, display_pos: Vec2, display_size: Vec2) {
        let mvp = ortho_projection(display_pos, display_size);
        let c = self.ctx();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: dynamic 64-byte constant buffer.
        unsafe {
            if !succeeded(c.map(self.const_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mut mapped)) || mapped.pData.is_null() {
                return;
            }
            core::ptr::copy_nonoverlapping(mvp.as_ptr() as *const u8, mapped.pData as *mut u8, 64);
            c.unmap(self.const_buffer, 0);
        }
    }

    fn texture_to_srv(&self, tex_id: TextureId) -> VoidPtr {
        let raw = tex_id.0;
        if raw & EXTERNAL_TEXTURE_BIT != 0 {
            return (raw & !EXTERNAL_TEXTURE_BIT) as usize as VoidPtr;
        }
        let id = raw as u32;
        self.textures.iter().find(|e| e.0 == id).map_or(core::ptr::null_mut(), |e| e.1)
    }

    /// Renders draw data into any render target (no present).
    fn render_to(&mut self, target: VoidPtr, draw_data: &DrawData<'_>) {
        if draw_data.draw_lists.is_empty() || target.is_null() {
            return;
        }
        self.current_rtv = target;
        let total_vtx: u32 = draw_data.draw_lists.iter().map(|l| l.vertices().len() as u32).sum();
        let total_idx: u32 = draw_data.draw_lists.iter().map(|l| l.indices().len() as u32).sum();
        if total_vtx == 0 || total_idx == 0 || self.context.is_null() {
            return;
        }
        // Grow the buffers (a failed allocation skips the frame instead of writing through a null buffer).
        if !self.ensure_vertex_buffer(total_vtx) || !self.ensure_index_buffer(total_idx) {
            return;
        }
        let c = self.ctx();
        let mut vtx_map = D3D11_MAPPED_SUBRESOURCE::default();
        let mut idx_map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: dynamic buffers sized for total_vtx / total_idx.
        unsafe {
            if !succeeded(c.map(self.vtx_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mut vtx_map)) || vtx_map.pData.is_null() {
                return;
            }
            if !succeeded(c.map(self.idx_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &mut idx_map)) || idx_map.pData.is_null() {
                c.unmap(self.vtx_buffer, 0);
                return;
            }
            let mut vdst = vtx_map.pData as *mut DrawVert;
            let mut idst = idx_map.pData as *mut DrawIdx;
            for list in &draw_data.draw_lists {
                let (v, i) = (list.vertices(), list.indices());
                core::ptr::copy_nonoverlapping(v.as_ptr(), vdst, v.len());
                core::ptr::copy_nonoverlapping(i.as_ptr(), idst, i.len());
                vdst = vdst.add(v.len());
                idst = idst.add(i.len());
            }
            c.unmap(self.vtx_buffer, 0);
            c.unmap(self.idx_buffer, 0);
        }
        self.update_projection(draw_data.display_pos, draw_data.display_size);
        self.setup_render_state(draw_data);

        let mut global_vtx_offset = 0u32;
        let mut global_idx_offset = 0u32;
        for list in &draw_data.draw_lists {
            if self.nearest {
                // every list starts linear
                self.nearest = false;
                self.setup_render_state(draw_data);
            }
            for cmd in list.commands() {
                if let Some(filter) = DrawList::sampler_command(cmd) {
                    self.nearest = filter == SamplerFilter::Nearest;
                    let samp = if self.nearest && !self.sampler_nearest.is_null() { self.sampler_nearest } else { self.sampler };
                    // SAFETY: live context and sampler.
                    unsafe { c.ps_set_samplers(0, &[samp]) };
                    continue;
                }
                if DrawList::is_blur_command(cmd) {
                    if let Some(req) = list.blur_request(cmd) {
                        if self.blur_enabled && self.blur.ready() {
                            let ctx = self.context;
                            let _ = self.blur.apply(ctx, req, draw_data);
                            self.setup_render_state(draw_data);
                        }
                    }
                    continue;
                }
                if let Some(DrawCallback::User(u)) = cmd.callback {
                    (u.func)(cmd, u.user_data);
                    self.setup_render_state(draw_data);
                    continue;
                }
                if cmd.elem_count == 0 {
                    continue;
                }
                // Clip rect is in UI coordinates: offset by display_pos, scale to framebuffer pixels.
                let (off, sc) = (draw_data.display_pos, draw_data.framebuffer_scale);
                let scissor = D3D11_RECT {
                    left: ((cmd.clip_rect.min.x - off.x) * sc.x) as i32,
                    top: ((cmd.clip_rect.min.y - off.y) * sc.y) as i32,
                    right: ((cmd.clip_rect.max.x - off.x) * sc.x) as i32,
                    bottom: ((cmd.clip_rect.max.y - off.y) * sc.y) as i32,
                };
                if scissor.right <= scissor.left || scissor.bottom <= scissor.top {
                    continue;
                }
                // Unknown texture ids are skipped rather than drawn with whatever is bound.
                let srv = self.texture_to_srv(cmd.texture_id);
                if srv.is_null() {
                    continue;
                }
                // SAFETY: live context; indices are within the uploaded buffers.
                unsafe {
                    c.rs_set_scissor_rects(&[scissor]);
                    c.ps_set_shader_resources(0, &[srv]);
                    c.draw_indexed(cmd.elem_count, global_idx_offset + cmd.idx_offset, (global_vtx_offset + cmd.vtx_offset) as i32);
                }
            }
            global_vtx_offset += list.vertices().len() as u32;
            global_idx_offset += list.indices().len() as u32;
        }
    }

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) {
        if self.context.is_null() {
            return;
        }
        if self.owns_device {
            let rtv = self.rtv;
            self.render_to(rtv, draw_data);
            if !self.swap_chain.is_null() {
                // also when nothing was drawn: no frozen window
                // SAFETY: live swap chain.
                unsafe {
                    com_call!(self.swap_chain, vtbl::idxgiswapchain::PRESENT, fn(u32, u32) -> HRESULT, if self.vsync { 1 } else { 0 }, 0)
                };
            }
            return;
        }
        let c = self.ctx();
        let mut bound: VoidPtr = core::ptr::null_mut();
        let mut bound_dsv: VoidPtr = core::ptr::null_mut();
        // SAFETY: getters / setters on a live context; references released.
        unsafe {
            c.om_get_render_targets(&mut bound, &mut bound_dsv);
            if !bound.is_null() {
                let backup = StateBackup::capture(c);
                self.render_to(bound, draw_data);
                backup.restore(c);
                c.om_set_render_targets(&[bound], bound_dsv);
                release(&mut bound);
            }
            release(&mut bound_dsv);
        }
    }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || width == 0 || height == 0 || width > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION
            || height > D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE,
            ..Default::default()
        };
        let init = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const c_void, SysMemPitch: width * 4, SysMemSlicePitch: 0 };
        let mut tex: VoidPtr = core::ptr::null_mut();
        let mut srv: VoidPtr = core::ptr::null_mut();
        // SAFETY: creation on a live device; pixel buffer checked above.
        unsafe {
            if !succeeded(self.dev().create_texture_2d(&desc, Some(&init), &mut tex)) || tex.is_null() {
                return TextureId::NONE;
            }
            let hr = self.dev().create_shader_resource_view(tex, None, &mut srv);
            release(&mut tex);
            if !succeeded(hr) || srv.is_null() {
                return TextureId::NONE;
            }
        }
        let id = self.next_texture_id;
        self.next_texture_id += 1;
        self.textures.push((id, srv));
        TextureId(id as u64)
    }

    fn destroy_texture(&mut self, tex_id: TextureId) {
        let id = tex_id.0 as u32;
        if let Some(i) = self.textures.iter().position(|e| e.0 == id) {
            let (_, mut srv) = self.textures.remove(i);
            // SAFETY: owned reference.
            unsafe { release(&mut srv) };
        }
    }

    fn handle_resize(&mut self, width: u32, height: u32) {
        if self.swap_chain.is_null() || self.context.is_null() || width == 0 || height == 0 {
            return;
        }
        // ResizeBuffers fails while anything still references the back buffer.
        // SAFETY: live context / swap chain.
        unsafe {
            self.ctx().om_set_render_targets(&[], core::ptr::null_mut());
            release(&mut self.rtv);
            let hr = com_call!(self.swap_chain, vtbl::idxgiswapchain::RESIZE_BUFFERS, fn(u32, u32, u32, u32, u32) -> HRESULT, 0, width,
                               height, DXGI_FORMAT_UNKNOWN, 0);
            if !succeeded(hr) {
                self.log.push(format!("dx11: ResizeBuffers({width}, {height}) failed"));
            }
        }
        let _ = self.create_render_target();
    }

    // ---- Multi-viewport ----

    fn vp_create(&mut self, vp: &mut Viewport) {
        if self.device.is_null() {
            return;
        }
        let hwnd = (if vp.platform_handle_raw != 0 { vp.platform_handle_raw } else { vp.platform_handle }) as HWND;
        if hwnd.is_null() {
            return;
        }
        let mut d = ViewportData { swap: core::ptr::null_mut(), rtv: core::ptr::null_mut() };
        let (mut dxgi_device, mut adapter, mut factory): (VoidPtr, VoidPtr, VoidPtr) =
            (core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
        // SAFETY: COM calls on live objects; every intermediate reference is released.
        unsafe {
            if succeeded(self.dev().query_interface(&vtbl::idxgidevice::IID, &mut dxgi_device))
                && succeeded(com_call!(dxgi_device, vtbl::idxgidevice::GET_ADAPTER, fn(*mut VoidPtr) -> HRESULT, &mut adapter))
                && succeeded(com_call!(adapter, vtbl::idxgiobject::GET_PARENT, fn(*const GUID, *mut VoidPtr) -> HRESULT,
                                       &vtbl::idxgifactory::IID, &mut factory))
            {
                let sd = DXGI_SWAP_CHAIN_DESC {
                    BufferDesc: DXGI_MODE_DESC { Width: vp.size.x.max(1.0) as u32, Height: vp.size.y.max(1.0) as u32,
                                                 Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 1,
                    OutputWindow: hwnd,
                    Windowed: 1,
                    SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
                    Flags: 0,
                };
                if !succeeded(com_call!(factory, vtbl::idxgifactory::CREATE_SWAP_CHAIN,
                                        fn(VoidPtr, *const DXGI_SWAP_CHAIN_DESC, *mut VoidPtr) -> HRESULT, self.device, &sd, &mut d.swap))
                {
                    d.swap = core::ptr::null_mut();
                }
                if !d.swap.is_null() {
                    com_call!(factory, vtbl::idxgifactory::MAKE_WINDOW_ASSOCIATION, fn(HWND, u32) -> HRESULT, hwnd, DXGI_MWA_NO_ALT_ENTER);
                }
            }
            release(&mut factory);
            release(&mut adapter);
            release(&mut dxgi_device);
        }
        if !d.swap.is_null() {
            self.create_viewport_rtv(&mut d);
        }
        vp.renderer_user_data = Some(Box::new(d));
    }

    fn create_viewport_rtv(&self, d: &mut ViewportData) {
        let mut back: VoidPtr = core::ptr::null_mut();
        // SAFETY: live swap chain; the buffer reference is released.
        unsafe {
            if succeeded(com_call!(d.swap, vtbl::idxgiswapchain::GET_BUFFER, fn(u32, *const GUID, *mut VoidPtr) -> HRESULT, 0,
                                   &vtbl::id3d11texture2d::IID, &mut back))
                && !back.is_null()
            {
                if !succeeded(self.dev().create_render_target_view(back, &mut d.rtv)) {
                    d.rtv = core::ptr::null_mut();
                }
                release(&mut back);
            }
        }
    }

    fn vp_set_size(&mut self, vp: &mut Viewport, size: Vec2) {
        let Some(d) = vp.renderer_user_data.as_mut().and_then(|b| b.downcast_mut::<ViewportData>()) else { return };
        if d.swap.is_null() {
            return;
        }
        // SAFETY: live swap chain; the old view is released first.
        unsafe {
            release(&mut d.rtv);
            if succeeded(com_call!(d.swap, vtbl::idxgiswapchain::RESIZE_BUFFERS, fn(u32, u32, u32, u32, u32) -> HRESULT, 0,
                                   size.x.max(1.0) as u32, size.y.max(1.0) as u32, DXGI_FORMAT_UNKNOWN, 0))
            {
                let mut back: VoidPtr = core::ptr::null_mut();
                if succeeded(com_call!(d.swap, vtbl::idxgiswapchain::GET_BUFFER, fn(u32, *const GUID, *mut VoidPtr) -> HRESULT, 0,
                                       &vtbl::id3d11texture2d::IID, &mut back))
                    && !back.is_null()
                {
                    if !succeeded(Device(self.device).create_render_target_view(back, &mut d.rtv)) {
                        d.rtv = core::ptr::null_mut();
                    }
                    release(&mut back);
                }
            }
        }
    }

    fn vp_render(&mut self, vp: &Viewport, dd: &DrawData<'_>) {
        let Some(d) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) else { return };
        if d.rtv.is_null() || self.context.is_null() {
            return;
        }
        let rtv = d.rtv;
        if !vp.flags.has(ViewportFlags::NO_RENDERER_CLEAR) {
            // SAFETY: live context and view.
            unsafe { self.ctx().clear_render_target_view(rtv, &[0.0, 0.0, 0.0, 1.0]) };
        }
        self.render_to(rtv, dd);
        self.current_rtv = core::ptr::null_mut();
    }
}

impl Drop for Core {
    fn drop(&mut self) { self.shutdown(); }
}

/// Marker stored in `PlatformIO::renderer_user_data` by
/// [`RendererDx11::install_viewport_callbacks`].
pub struct Dx11ViewportMarker(pub usize);

/// The Direct3D 11 implementation of [`Renderer`] (`VgRendererDX11`).
pub struct RendererDx11 {
    core: Rc<RefCell<Core>>,
}

impl Default for RendererDx11 {
    fn default() -> Self { RendererDx11::new() }
}

impl RendererDx11 {
    pub fn new() -> RendererDx11 { RendererDx11 { core: Rc::new(RefCell::new(Core::new())) } }

    /// Renderer-owned device: `init()` creates the device and a swap chain for
    /// this window; `new_frame()` clears and `render_draw_data()` presents.
    pub fn set_hwnd(&mut self, hwnd: HWND) { self.core.borrow_mut().hwnd = hwnd; }

    /// Application-owned device (the 1.x model): the renderer draws into
    /// whatever render target is bound when `render_draw_data()` runs, restores
    /// every piece of pipeline state it touched, and never clears or presents.
    /// The pointers are borrowed `ID3D11Device*` / `ID3D11DeviceContext*`.
    pub fn set_device(&mut self, device: VoidPtr, context: VoidPtr) {
        let mut c = self.core.borrow_mut();
        c.pending_device = device;
        c.pending_context = context;
    }

    /// Clear colour of `new_frame()` (renderer-owned device only; C++ default alpha 1).
    pub fn set_clear_color(&mut self, r: f32, g: f32, b: f32, a: f32) { self.core.borrow_mut().clear_color = [r, g, b, a]; }
    /// Present with vsync (default) or immediately (renderer-owned device only).
    pub fn set_vsync(&mut self, on: bool) { self.core.borrow_mut().vsync = on; }

    pub fn device(&self) -> VoidPtr { self.core.borrow().device }
    pub fn device_context(&self) -> VoidPtr { self.core.borrow().context }
    pub fn swap_chain(&self) -> VoidPtr { self.core.borrow().swap_chain }
    pub fn render_target_view(&self) -> VoidPtr { self.core.borrow().rtv }
    pub fn owns_device(&self) -> bool { self.core.borrow().owns_device }
    /// True when the device is the WARP software rasterizer (no usable GPU).
    pub fn is_software_device(&self) -> bool { self.core.borrow().software_device }
    pub fn texture_count(&self) -> usize { self.core.borrow().textures.len() }

    /// An application texture: the id is the `ID3D11ShaderResourceView*` with
    /// the top bit set; drawn as it is and never released here.
    pub fn external_texture(srv: VoidPtr) -> TextureId {
        if srv.is_null() { TextureId::NONE } else { TextureId(srv as usize as u64 | EXTERNAL_TEXTURE_BIT) }
    }

    /// Backdrop blur on / off (on by default when the device supports it).
    pub fn set_blur_enabled(&mut self, on: bool) { self.core.borrow_mut().blur_enabled = on; }
    pub fn blur_supported(&self) -> bool { self.core.borrow().blur.ready() }

    /// Resizes the swap chain's buffers (on a `WindowResize` event).
    pub fn handle_resize(&mut self, width: u32, height: u32) { self.core.borrow_mut().handle_resize(width, height); }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.core.borrow_mut().log) }

    /// Renders into any render target view (no present).
    pub fn render_to(&mut self, target: VoidPtr, draw_data: &DrawData<'_>) { self.core.borrow_mut().render_to(target, draw_data); }

    /// Installs the renderer half of multi-viewport (one swap chain per OS
    /// window). Pair with the Win32 platform's `install_viewport_callbacks`.
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.core.borrow().device.is_null() {
            return;
        }
        let io = ctx.platform_io_mut();
        io.renderer_user_data = Some(Box::new(Dx11ViewportMarker(Rc::as_ptr(&self.core) as usize)));
        let c = self.core.clone();
        io.renderer_create_window = Some(Box::new(move |vp: &mut Viewport| c.borrow_mut().vp_create(vp)));
        io.renderer_destroy_window = Some(Box::new(|vp: &mut Viewport| vp.renderer_user_data = None));
        let c = self.core.clone();
        io.renderer_set_window_size = Some(Box::new(move |vp: &mut Viewport, size: Vec2| c.borrow_mut().vp_set_size(vp, size)));
        let c = self.core.clone();
        io.renderer_render_window = Some(Box::new(move |vp: &Viewport, dd: &DrawData<'_>| c.borrow_mut().vp_render(vp, dd)));
        io.renderer_swap_buffers = Some(Box::new(|vp: &Viewport| {
            if let Some(d) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) {
                if !d.swap.is_null() {
                    // the main window already waited for vsync
                    // SAFETY: live swap chain.
                    unsafe { com_call!(d.swap, vtbl::idxgiswapchain::PRESENT, fn(u32, u32) -> HRESULT, 0, 0) };
                }
            }
        }));
    }

    /// Releases the viewport swap chains and removes the callbacks (the C++
    /// `shutdown()` does this through the current context).
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().renderer_user_data.as_ref().and_then(|d| d.downcast_ref::<Dx11ViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.core) as usize);
        if !ours {
            return;
        }
        for vp in ctx.viewports_mut() {
            if vp.id != vangui::core::viewport::MAIN_VIEWPORT_ID {
                vp.renderer_user_data = None;
            }
        }
        let io = ctx.platform_io_mut();
        io.renderer_user_data = None;
        io.renderer_create_window = None;
        io.renderer_destroy_window = None;
        io.renderer_set_window_size = None;
        io.renderer_render_window = None;
        io.renderer_swap_buffers = None;
    }
}

impl Renderer for RendererDx11 {
    fn init(&mut self) -> bool { self.core.borrow_mut().init() }
    fn shutdown(&mut self) { self.core.borrow_mut().shutdown(); }
    /// Renderer-owned device: clears the back buffer (an application clears its own target).
    fn new_frame(&mut self) {
        let c = self.core.borrow();
        if !c.owns_device || c.context.is_null() || c.rtv.is_null() {
            return;
        }
        // SAFETY: live context and view.
        unsafe { c.ctx().clear_render_target_view(c.rtv, &c.clear_color) };
    }
    /// Renderer-owned device: renders into the back buffer and presents.
    /// Application device: renders into the bound render target and restores the pipeline state.
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.core.borrow_mut().render_draw_data(draw_data); }
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId { self.core.borrow_mut().create_texture(width, height, rgba) }
    fn destroy_texture(&mut self, id: TextureId) { self.core.borrow_mut().destroy_texture(id); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_maps_corners_to_clip_space() {
        let m = ortho_projection(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        // HLSL mul(projection, v) with column-major packing: clip = sum_i m[i] * v[i].
        let apply = |x: f32, y: f32| -> (f32, f32) {
            let v = [x, y, 0.0, 1.0];
            let mut out = [0.0f32; 4];
            for (i, vi) in v.iter().enumerate() {
                for (j, o) in out.iter_mut().enumerate() {
                    *o += m[i][j] * vi;
                }
            }
            (out[0], out[1])
        };
        assert_eq!(apply(0.0, 0.0), (-1.0, 1.0));
        assert_eq!(apply(800.0, 600.0), (1.0, -1.0));
    }

    #[test]
    fn external_texture_ids_round_trip() {
        let p = 0x1234_5678usize as VoidPtr;
        let id = RendererDx11::external_texture(p);
        assert_eq!(id.0 & EXTERNAL_TEXTURE_BIT, EXTERNAL_TEXTURE_BIT);
        let core = Core::new();
        assert_eq!(core.texture_to_srv(id), p);
        assert!(core.texture_to_srv(TextureId(7)).is_null());
        assert_eq!(RendererDx11::external_texture(core::ptr::null_mut()), TextureId::NONE);
    }
}
