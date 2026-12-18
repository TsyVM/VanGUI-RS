//! WebGPU renderer backend (port of `backends/webgpu/vg_renderer_webgpu.vg`)
//! for the WebGPU C API (wgpu-native, Dawn).
//!
//! The application owns the device, the queue and the render pass. Each frame:
//!
//! ```ignore
//! renderer.pass_encoder = pass;       // inside wgpuCommandEncoderBeginRenderPass
//! renderer.new_frame();
//! renderer.render_draw_data(&ctx.draw_data());
//! ```
//!
//! Behaviour: draw callbacks run and the state is re-applied after each one;
//! `add_sampler_filter()` switches between a linear and a nearest sampler;
//! backdrop blur commands show their tint (or run the application's handler:
//! [`RendererWebGpu::render_draw_data_with_blur`], C++ `run_blur_handler`);
//! scissors are clamped to the target (WebGPU rejects anything outside it);
//! unknown texture ids are skipped; texture slots are reused. WebGPU objects
//! are reference counted, so a texture released while a pass still uses it
//! stays alive until that pass has been submitted.
//!
//! Limitation shared with 1.x: one projection uniform, so one
//! `render_draw_data()` per submitted command buffer (no multi-viewport).
//!
//! C++ → Rust: the implementation is loaded at run time ([`WebGpu`]); only the
//! current `webgpu.h` API is declared (the C++ `VG_WEBGPU_LEGACY_API` names
//! belong to implementations no longer shipped). `create_texture` also refuses
//! a pixel buffer shorter than `width * height * 4`.

use core::ffi::{c_void, CStr};
use core::mem::{offset_of, size_of};
use std::rc::Rc;

use vangui::draw::draw_list::{DrawCallback, SamplerFilter};
use vangui::effects::draw::BlurHandler;
use vangui::platform::Renderer;
use vangui::{DrawData, DrawIdx, DrawVert, TextureId};

pub use crate::backends::sys::webgpu::WebGpu;
use crate::backends::sys::webgpu::*;

/// The WGSL program (byte for byte the C++ `k_wgsl`).
pub const WGSL: &CStr = c"
struct Uniforms {
    scale: vec2<f32>,
    translate: vec2<f32>,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var tex_sampler: sampler;
@group(1) @binding(0) var tex: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = vec4<f32>(in.position * uniforms.scale + uniforms.translate, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color * textureSample(tex, tex_sampler, in.uv);
}
";

/// `VgWgpuFrameResources`.
#[derive(Clone, Copy)]
struct FrameResources {
    vtx_buffer: WGPUBuffer,
    idx_buffer: WGPUBuffer,
    /// Capacity in bytes.
    vtx_size: u64,
    idx_size: u64,
}

impl Default for FrameResources {
    fn default() -> Self { FrameResources { vtx_buffer: core::ptr::null_mut(), idx_buffer: core::ptr::null_mut(), vtx_size: 0, idx_size: 0 } }
}

/// `VgWgpuTexture`.
#[derive(Clone, Copy)]
struct WgpuTexture {
    texture: WGPUTexture,
    view: WGPUTextureView,
    /// Group 1: the texture.
    bind_group: WGPUBindGroup,
    in_use: bool,
}

impl Default for WgpuTexture {
    fn default() -> Self {
        WgpuTexture { texture: core::ptr::null_mut(), view: core::ptr::null_mut(), bind_group: core::ptr::null_mut(), in_use: false }
    }
}

const fn align4(n: u64) -> u64 { (n + 3) & !3 }

/// The WebGPU implementation of [`Renderer`] (`VgRendererWebGPU`).
pub struct RendererWebGpu {
    // Must be set before init()
    pub device: WGPUDevice,
    pub queue: WGPUQueue,
    /// Format of the pass's colour attachment.
    pub color_format: u32,
    /// Set when the pass has a depth attachment.
    pub depth_format: u32,
    /// MSAA sample count of the pass.
    pub sample_count: u32,
    pub frames_in_flight: u32,
    /// Set every frame, inside the render pass.
    pub pass_encoder: WGPURenderPassEncoder,
    /// Size of the pass's attachments in pixels; 0 = display_size * framebuffer_scale.
    pub framebuffer_width: u32,
    pub framebuffer_height: u32,
    wgpu: Rc<WebGpu>,
    pipeline: WGPURenderPipeline,
    shader_module: WGPUShaderModule,
    pipeline_layout: WGPUPipelineLayout,
    common_layout: WGPUBindGroupLayout,
    texture_layout: WGPUBindGroupLayout,
    common_linear: WGPUBindGroup,
    common_nearest: WGPUBindGroup,
    sampler_linear: WGPUSampler,
    sampler_nearest: WGPUSampler,
    uniform_buffer: WGPUBuffer,
    frame_resources: Vec<FrameResources>,
    frame_index: u64,
    textures: Vec<WgpuTexture>,
    free_slots: Vec<u32>,
    vtx_scratch: Vec<DrawVert>,
    idx_scratch: Vec<DrawIdx>,
    log: Vec<String>,
}

const _: () = assert!(size_of::<DrawVert>() % 4 == 0 && size_of::<DrawIdx>() % 4 == 0,
                      "vertex and index sizes must be multiples of 4 for wgpuQueueWriteBuffer");

/// The state `setup_state` re-applies (the C++ lambda's captures).
struct PassState {
    pass: WGPURenderPassEncoder,
    pipeline: WGPURenderPipeline,
    vtx: WGPUBuffer,
    idx: WGPUBuffer,
    vtx_bytes: u64,
    idx_bytes: u64,
    fb_w: u32,
    fb_h: u32,
    common_linear: WGPUBindGroup,
    common_nearest: WGPUBindGroup,
}

impl PassState {
    fn apply(&self, api: &WebGpuApi, nearest: bool) {
        let blend_constant = WGPUColor { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
        // SAFETY: the application's pass encoder and our objects.
        unsafe {
            (api.wgpuRenderPassEncoderSetPipeline)(self.pass, self.pipeline);
            (api.wgpuRenderPassEncoderSetVertexBuffer)(self.pass, 0, self.vtx, 0, self.vtx_bytes);
            (api.wgpuRenderPassEncoderSetIndexBuffer)(self.pass, self.idx, WGPUIndexFormat_Uint32, 0, self.idx_bytes);
            (api.wgpuRenderPassEncoderSetViewport)(self.pass, 0.0, 0.0, self.fb_w as f32, self.fb_h as f32, 0.0, 1.0);
            (api.wgpuRenderPassEncoderSetBlendConstant)(self.pass, &blend_constant);
            (api.wgpuRenderPassEncoderSetBindGroup)(self.pass, 0, if nearest { self.common_nearest } else { self.common_linear }, 0, core::ptr::null());
        }
    }
}

impl RendererWebGpu {
    pub const MAX_TEXTURES: u32 = 4096;
    /// WebGPU's guaranteed maxTextureDimension2D.
    pub const MAX_TEXTURE_SIZE: u32 = 8192;

    pub fn new(wgpu: Rc<WebGpu>) -> RendererWebGpu {
        let null = core::ptr::null_mut();
        RendererWebGpu {
            device: null,
            queue: null,
            color_format: WGPUTextureFormat_BGRA8Unorm,
            depth_format: WGPUTextureFormat_Undefined,
            sample_count: 1,
            frames_in_flight: 2,
            pass_encoder: null,
            framebuffer_width: 0,
            framebuffer_height: 0,
            wgpu,
            pipeline: null,
            shader_module: null,
            pipeline_layout: null,
            common_layout: null,
            texture_layout: null,
            common_linear: null,
            common_nearest: null,
            sampler_linear: null,
            sampler_nearest: null,
            uniform_buffer: null,
            frame_resources: Vec::new(),
            frame_index: 0,
            textures: Vec::new(),
            free_slots: Vec::new(),
            vtx_scratch: Vec::new(),
            idx_scratch: Vec::new(),
            log: Vec::new(),
        }
    }

    pub fn texture_count(&self) -> usize { self.textures.len() - self.free_slots.len() }
    pub fn ready(&self) -> bool { !self.pipeline.is_null() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        if self.pass_encoder.is_null() || self.pipeline.is_null() || self.queue.is_null() || self.frame_resources.is_empty() {
            return;
        }
        let fb_w_f = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h_f = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w_f >= 1.0 && fb_h_f >= 1.0 && fb_w_f.is_finite() && fb_h_f.is_finite()) {
            return;
        }
        let fb_w = if self.framebuffer_width != 0 { self.framebuffer_width } else { fb_w_f as u32 };
        let fb_h = if self.framebuffer_height != 0 { self.framebuffer_height } else { fb_h_f as u32 };

        // One vertex and one index buffer for the whole frame; indices are
        // rebased so every command draws with base vertex 0.
        self.vtx_scratch.clear();
        self.idx_scratch.clear();
        let mut base: DrawIdx = 0;
        for list in &dd.draw_lists {
            let v = list.vertices();
            self.vtx_scratch.extend_from_slice(v);
            self.idx_scratch.extend(list.indices().iter().map(|&i| i.wrapping_add(base)));
            base = base.wrapping_add(v.len() as DrawIdx);
        }
        if self.vtx_scratch.is_empty() || self.idx_scratch.is_empty() {
            return;
        }

        let fi = (self.frame_index % self.frame_resources.len() as u64) as usize;
        // wgpuQueueWriteBuffer needs sizes that are multiples of 4.
        let vtx_bytes = align4(self.vtx_scratch.len() as u64 * size_of::<DrawVert>() as u64);
        let idx_bytes = align4(self.idx_scratch.len() as u64 * size_of::<DrawIdx>() as u64);
        let mut fr = self.frame_resources[fi];
        let grown = self.grow(&mut fr.vtx_buffer, &mut fr.vtx_size, vtx_bytes, WGPUBufferUsage_Vertex)
            && self.grow(&mut fr.idx_buffer, &mut fr.idx_size, idx_bytes, WGPUBufferUsage_Index);
        self.frame_resources[fi] = fr;
        if !grown {
            return;
        }
        let api = &self.wgpu.api;
        // Clip space is y-up: flip here instead of in the shader.
        let uniforms: [f32; 4] = [
            2.0 / dd.display_size.x,
            -2.0 / dd.display_size.y,
            -1.0 - dd.display_pos.x * (2.0 / dd.display_size.x),
            1.0 + dd.display_pos.y * (2.0 / dd.display_size.y),
        ];
        // SAFETY: our queue and buffers; the byte counts are within the scratch
        // vectors' allocations rounded up to 4 (the element sizes are multiples
        // of 4, so the rounding adds nothing).
        unsafe {
            (api.wgpuQueueWriteBuffer)(self.queue, fr.vtx_buffer, 0, self.vtx_scratch.as_ptr() as *const c_void, vtx_bytes as usize);
            (api.wgpuQueueWriteBuffer)(self.queue, fr.idx_buffer, 0, self.idx_scratch.as_ptr() as *const c_void, idx_bytes as usize);
            (api.wgpuQueueWriteBuffer)(self.queue, self.uniform_buffer, 0, uniforms.as_ptr() as *const c_void, size_of::<[f32; 4]>());
        }

        let state = PassState {
            pass: self.pass_encoder,
            pipeline: self.pipeline,
            vtx: fr.vtx_buffer,
            idx: fr.idx_buffer,
            vtx_bytes,
            idx_bytes,
            fb_w,
            fb_h,
            common_linear: self.common_linear,
            common_nearest: self.common_nearest,
        };
        let mut nearest = false;
        state.apply(api, nearest);

        let (clip_off, clip_scale) = (dd.display_pos, dd.framebuffer_scale);
        let mut idx_base = 0u32;
        let mut bound: WGPUBindGroup = core::ptr::null_mut();
        let pass = self.pass_encoder;
        for list in &dd.draw_lists {
            if nearest {
                nearest = false; // every list starts linear
                state.apply(api, nearest);
            }
            for cmd in list.commands() {
                match cmd.callback {
                    Some(DrawCallback::Sampler(filter)) => {
                        nearest = filter == SamplerFilter::Nearest;
                        // SAFETY: the application's pass encoder; our bind groups.
                        unsafe {
                            (api.wgpuRenderPassEncoderSetBindGroup)(pass, 0, if nearest { self.common_nearest } else { self.common_linear }, 0,
                                                                    core::ptr::null())
                        };
                        continue;
                    }
                    Some(DrawCallback::Blur(_)) => {
                        // Tint only, or the application's handler.
                        if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                            h(list, cmd, req);
                        }
                        state.apply(api, nearest); // the callback may have changed any state
                        bound = core::ptr::null_mut();
                        continue;
                    }
                    Some(DrawCallback::User(u)) => {
                        (u.func)(cmd, u.user_data);
                        state.apply(api, nearest);
                        bound = core::ptr::null_mut();
                        continue;
                    }
                    None => {}
                }
                if cmd.elem_count == 0 {
                    continue;
                }
                // WebGPU validation rejects a scissor that leaves the attachment.
                let (w, h) = (fb_w as f32, fb_h as f32);
                let x0 = ((cmd.clip_rect.min.x - clip_off.x) * clip_scale.x).clamp(0.0, w);
                let y0 = ((cmd.clip_rect.min.y - clip_off.y) * clip_scale.y).clamp(0.0, h);
                let x1 = ((cmd.clip_rect.max.x - clip_off.x) * clip_scale.x).clamp(0.0, w);
                let y1 = ((cmd.clip_rect.max.y - clip_off.y) * clip_scale.y).clamp(0.0, h);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let (sx, sy) = (x0 as u32, y0 as u32);
                let (sw, sh) = ((x1 as u32).wrapping_sub(sx), (y1 as u32).wrapping_sub(sy));
                if sw == 0 || sh == 0 {
                    continue;
                }
                // SAFETY: the application's pass encoder.
                unsafe { (api.wgpuRenderPassEncoderSetScissorRect)(pass, sx, sy, sw, sh) };

                let tex = cmd.texture_id.0;
                if tex == 0 || tex > self.textures.len() as u64 || !self.textures[tex as usize - 1].in_use {
                    continue; // unknown texture: skip
                }
                let group = self.textures[tex as usize - 1].bind_group;
                // SAFETY: the application's pass encoder; our live bind group;
                // the index range lies in the frame's index buffer.
                unsafe {
                    if group != bound {
                        (api.wgpuRenderPassEncoderSetBindGroup)(pass, 1, group, 0, core::ptr::null());
                        bound = group;
                    }
                    (api.wgpuRenderPassEncoderDrawIndexed)(pass, cmd.elem_count, 1, cmd.idx_offset.wrapping_add(idx_base), cmd.vtx_offset as i32, 0);
                }
            }
            idx_base = idx_base.wrapping_add(list.indices().len() as u32);
        }
        // Leave a full-target scissor for whatever the application draws next.
        // SAFETY: the application's pass encoder.
        unsafe { (api.wgpuRenderPassEncoderSetScissorRect)(pass, 0, 0, fb_w, fb_h) };
    }

    fn grow(&self, buffer: &mut WGPUBuffer, capacity: &mut u64, needed: u64, usage: u64) -> bool {
        if !buffer.is_null() && *capacity >= needed {
            return true;
        }
        let api = &self.wgpu.api;
        if !buffer.is_null() {
            // SAFETY: our buffer (an encoded pass keeps its own reference).
            unsafe { (api.wgpuBufferRelease)(*buffer) };
            *buffer = core::ptr::null_mut();
        }
        *capacity = align4(needed + needed / 2 + 4096);
        let bd = WGPUBufferDescriptor { size: *capacity, usage: usage | WGPUBufferUsage_CopyDst, ..Default::default() };
        // SAFETY: our device.
        *buffer = unsafe { (api.wgpuDeviceCreateBuffer)(self.device, &bd) };
        if buffer.is_null() {
            *capacity = 0;
            return false;
        }
        true
    }

    fn release_texture(api: &WebGpuApi, tex: &mut WgpuTexture) {
        // SAFETY: our objects, each released once (the slot is cleared).
        unsafe {
            if !tex.bind_group.is_null() {
                (api.wgpuBindGroupRelease)(tex.bind_group);
            }
            if !tex.view.is_null() {
                (api.wgpuTextureViewRelease)(tex.view);
            }
            if !tex.texture.is_null() {
                (api.wgpuTextureRelease)(tex.texture);
            }
        }
        *tex = WgpuTexture::default();
    }

    fn make_common_group(&self, sampler: WGPUSampler) -> WGPUBindGroup {
        let mut entries = [WGPUBindGroupEntry::default(); 2];
        entries[0].binding = 0;
        entries[0].buffer = self.uniform_buffer;
        entries[0].offset = 0;
        entries[0].size = 16;
        entries[1].binding = 1;
        entries[1].sampler = sampler;
        let bd = WGPUBindGroupDescriptor { layout: self.common_layout, entryCount: 2, entries: entries.as_ptr(), ..Default::default() };
        // SAFETY: our device; the descriptor points at live locals.
        unsafe { (self.wgpu.api.wgpuDeviceCreateBindGroup)(self.device, &bd) }
    }

    fn create_device_objects(&mut self) -> bool {
        let wgpu = self.wgpu.clone();
        let api = &wgpu.api;
        // SAFETY (block): our device; every descriptor points at live locals or
        // static strings for the duration of its call.
        unsafe {
            let mut wgsl = WGPUShaderSourceWGSL { code: WGPUStringView::of(WGSL), ..Default::default() };
            wgsl.chain.sType = WGPUSType_ShaderSourceWGSL;
            let desc = WGPUShaderModuleDescriptor { nextInChain: &mut wgsl.chain, ..Default::default() };
            self.shader_module = (api.wgpuDeviceCreateShaderModule)(self.device, &desc);
            if self.shader_module.is_null() {
                return false;
            }

            let mut sd = WGPUSamplerDescriptor {
                addressModeU: WGPUAddressMode_ClampToEdge,
                addressModeV: WGPUAddressMode_ClampToEdge,
                addressModeW: WGPUAddressMode_ClampToEdge,
                minFilter: WGPUFilterMode_Linear,
                magFilter: WGPUFilterMode_Linear,
                mipmapFilter: WGPUMipmapFilterMode_Linear,
                lodMinClamp: 0.0,
                lodMaxClamp: 32.0,
                maxAnisotropy: 1,
                ..Default::default()
            };
            self.sampler_linear = (api.wgpuDeviceCreateSampler)(self.device, &sd);
            sd.minFilter = WGPUFilterMode_Nearest;
            sd.magFilter = WGPUFilterMode_Nearest;
            sd.mipmapFilter = WGPUMipmapFilterMode_Nearest;
            self.sampler_nearest = (api.wgpuDeviceCreateSampler)(self.device, &sd);

            // scale.xy, translate.xy
            let ub = WGPUBufferDescriptor { size: 16, usage: WGPUBufferUsage_Uniform | WGPUBufferUsage_CopyDst, ..Default::default() };
            self.uniform_buffer = (api.wgpuDeviceCreateBuffer)(self.device, &ub);
            if self.sampler_linear.is_null() || self.sampler_nearest.is_null() || self.uniform_buffer.is_null() {
                return false;
            }

            // Group 0: projection + sampler. Group 1: the texture.
            let mut common = [WGPUBindGroupLayoutEntry::default(); 2];
            common[0].binding = 0;
            common[0].visibility = WGPUShaderStage_Vertex;
            common[0].buffer.type_ = WGPUBufferBindingType_Uniform;
            common[0].buffer.minBindingSize = 16;
            common[1].binding = 1;
            common[1].visibility = WGPUShaderStage_Fragment;
            common[1].sampler.type_ = WGPUSamplerBindingType_Filtering;
            let cl = WGPUBindGroupLayoutDescriptor { entryCount: 2, entries: common.as_ptr(), ..Default::default() };
            self.common_layout = (api.wgpuDeviceCreateBindGroupLayout)(self.device, &cl);

            let mut texture = WGPUBindGroupLayoutEntry { binding: 0, visibility: WGPUShaderStage_Fragment, ..Default::default() };
            texture.texture.sampleType = WGPUTextureSampleType_Float;
            texture.texture.viewDimension = WGPUTextureViewDimension_2D;
            let tl = WGPUBindGroupLayoutDescriptor { entryCount: 1, entries: &texture, ..Default::default() };
            self.texture_layout = (api.wgpuDeviceCreateBindGroupLayout)(self.device, &tl);
            if self.common_layout.is_null() || self.texture_layout.is_null() {
                return false;
            }

            let layouts = [self.common_layout, self.texture_layout];
            let pl = WGPUPipelineLayoutDescriptor { bindGroupLayoutCount: 2, bindGroupLayouts: layouts.as_ptr(), ..Default::default() };
            self.pipeline_layout = (api.wgpuDeviceCreatePipelineLayout)(self.device, &pl);
            if self.pipeline_layout.is_null() {
                return false;
            }

            self.common_linear = self.make_common_group(self.sampler_linear);
            self.common_nearest = self.make_common_group(self.sampler_nearest);
            if self.common_linear.is_null() || self.common_nearest.is_null() {
                return false;
            }

            let mut attrs = [WGPUVertexAttribute::default(); 3];
            attrs[0].format = WGPUVertexFormat_Float32x2;
            attrs[0].offset = offset_of!(DrawVert, pos) as u64;
            attrs[0].shaderLocation = 0;
            attrs[1].format = WGPUVertexFormat_Float32x2;
            attrs[1].offset = offset_of!(DrawVert, uv) as u64;
            attrs[1].shaderLocation = 1;
            attrs[2].format = WGPUVertexFormat_Unorm8x4;
            attrs[2].offset = offset_of!(DrawVert, col) as u64;
            attrs[2].shaderLocation = 2;
            let vbl = WGPUVertexBufferLayout {
                arrayStride: size_of::<DrawVert>() as u64,
                stepMode: WGPUVertexStepMode_Vertex,
                attributeCount: 3,
                attributes: attrs.as_ptr(),
                ..Default::default()
            };

            let blend = WGPUBlendState {
                color: WGPUBlendComponent { srcFactor: WGPUBlendFactor_SrcAlpha, dstFactor: WGPUBlendFactor_OneMinusSrcAlpha, operation: WGPUBlendOperation_Add },
                alpha: WGPUBlendComponent { srcFactor: WGPUBlendFactor_One, dstFactor: WGPUBlendFactor_OneMinusSrcAlpha, operation: WGPUBlendOperation_Add },
            };
            let target = WGPUColorTargetState { format: self.color_format, blend: &blend, writeMask: WGPUColorWriteMask_All, ..Default::default() };
            let fragment = WGPUFragmentState {
                module: self.shader_module,
                entryPoint: WGPUStringView::of(c"fs_main"),
                targetCount: 1,
                targets: &target,
                ..Default::default()
            };

            // A pass with a depth attachment needs a matching (inert) depth state.
            let keep = WGPUStencilFaceState {
                compare: WGPUCompareFunction_Always,
                failOp: WGPUStencilOperation_Keep,
                depthFailOp: WGPUStencilOperation_Keep,
                passOp: WGPUStencilOperation_Keep,
            };
            let depth = WGPUDepthStencilState {
                format: self.depth_format,
                depthWriteEnabled: WGPUOptionalBool_False,
                depthCompare: WGPUCompareFunction_Always,
                stencilFront: keep,
                stencilBack: keep,
                ..Default::default()
            };

            let mut rp = WGPURenderPipelineDescriptor { layout: self.pipeline_layout, ..Default::default() };
            rp.vertex.module = self.shader_module;
            rp.vertex.entryPoint = WGPUStringView::of(c"vs_main");
            rp.vertex.bufferCount = 1;
            rp.vertex.buffers = &vbl;
            rp.primitive.topology = WGPUPrimitiveTopology_TriangleList;
            rp.primitive.stripIndexFormat = WGPUIndexFormat_Undefined;
            rp.primitive.frontFace = WGPUFrontFace_CW;
            rp.primitive.cullMode = WGPUCullMode_None;
            rp.depthStencil = if self.depth_format != WGPUTextureFormat_Undefined { &depth } else { core::ptr::null() };
            rp.multisample.count = self.sample_count.max(1);
            rp.multisample.mask = !0u32;
            rp.multisample.alphaToCoverageEnabled = 0;
            rp.fragment = &fragment;
            self.pipeline = (api.wgpuDeviceCreateRenderPipeline)(self.device, &rp);
        }
        if self.pipeline.is_null() {
            self.log.push("webgpu: wgpuDeviceCreateRenderPipeline failed".into());
        }
        !self.pipeline.is_null()
    }

    fn destroy_device_objects(&mut self) {
        let wgpu = self.wgpu.clone();
        let api = &wgpu.api;
        let null = core::ptr::null_mut();
        // SAFETY (block): our objects, each released once and cleared.
        unsafe {
            if !self.pipeline.is_null() {
                (api.wgpuRenderPipelineRelease)(self.pipeline);
                self.pipeline = null;
            }
            if !self.common_linear.is_null() {
                (api.wgpuBindGroupRelease)(self.common_linear);
                self.common_linear = null;
            }
            if !self.common_nearest.is_null() {
                (api.wgpuBindGroupRelease)(self.common_nearest);
                self.common_nearest = null;
            }
            if !self.pipeline_layout.is_null() {
                (api.wgpuPipelineLayoutRelease)(self.pipeline_layout);
                self.pipeline_layout = null;
            }
            if !self.common_layout.is_null() {
                (api.wgpuBindGroupLayoutRelease)(self.common_layout);
                self.common_layout = null;
            }
            if !self.texture_layout.is_null() {
                (api.wgpuBindGroupLayoutRelease)(self.texture_layout);
                self.texture_layout = null;
            }
            if !self.shader_module.is_null() {
                (api.wgpuShaderModuleRelease)(self.shader_module);
                self.shader_module = null;
            }
            if !self.sampler_linear.is_null() {
                (api.wgpuSamplerRelease)(self.sampler_linear);
                self.sampler_linear = null;
            }
            if !self.sampler_nearest.is_null() {
                (api.wgpuSamplerRelease)(self.sampler_nearest);
                self.sampler_nearest = null;
            }
            if !self.uniform_buffer.is_null() {
                (api.wgpuBufferRelease)(self.uniform_buffer);
                self.uniform_buffer = null;
            }
        }
    }
}

impl Renderer for RendererWebGpu {
    fn init(&mut self) -> bool {
        if self.device.is_null() || self.queue.is_null() {
            return false;
        }
        if !self.pipeline.is_null() {
            return true;
        }
        self.frame_resources = vec![FrameResources::default(); self.frames_in_flight.max(1) as usize];
        if !self.create_device_objects() {
            self.shutdown();
            return false;
        }
        true
    }

    fn shutdown(&mut self) {
        self.destroy_device_objects();
        let wgpu = self.wgpu.clone();
        let api = &wgpu.api;
        for fr in &self.frame_resources {
            // SAFETY: our buffers.
            unsafe {
                if !fr.vtx_buffer.is_null() {
                    (api.wgpuBufferRelease)(fr.vtx_buffer);
                }
                if !fr.idx_buffer.is_null() {
                    (api.wgpuBufferRelease)(fr.idx_buffer);
                }
            }
        }
        self.frame_resources.clear();
        for t in self.textures.iter_mut() {
            Self::release_texture(api, t);
        }
        self.textures.clear();
        self.free_slots.clear();
        self.frame_index = 0;
    }

    fn new_frame(&mut self) {
        if self.pipeline.is_null() && !self.device.is_null() && !self.queue.is_null() && !self.frame_resources.is_empty() {
            let _ = self.create_device_objects();
        }
        self.frame_index = self.frame_index.wrapping_add(1);
    }

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || self.queue.is_null() || self.texture_layout.is_null() || width == 0 || height == 0
            || width > Self::MAX_TEXTURE_SIZE || height > Self::MAX_TEXTURE_SIZE
            || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        if self.free_slots.is_empty() && self.textures.len() >= Self::MAX_TEXTURES as usize {
            return TextureId::NONE;
        }
        let wgpu = self.wgpu.clone();
        let api = &wgpu.api;
        let mut tex = WgpuTexture::default();
        // SAFETY (block): our device / queue; the upload reads width * height * 4
        // bytes of `pixels` (checked above); descriptors point at live locals.
        unsafe {
            let td = WGPUTextureDescriptor {
                size: WGPUExtent3D { width, height, depthOrArrayLayers: 1 },
                mipLevelCount: 1,
                sampleCount: 1,
                dimension: WGPUTextureDimension_2D,
                format: WGPUTextureFormat_RGBA8Unorm,
                usage: WGPUTextureUsage_TextureBinding | WGPUTextureUsage_CopyDst,
                ..Default::default()
            };
            tex.texture = (api.wgpuDeviceCreateTexture)(self.device, &td);
            if tex.texture.is_null() {
                return TextureId::NONE;
            }

            let dst = WGPUTexelCopyTextureInfo { texture: tex.texture, mipLevel: 0, aspect: WGPUTextureAspect_All, ..Default::default() };
            let layout = WGPUTexelCopyBufferLayout { offset: 0, bytesPerRow: width * 4, rowsPerImage: height };
            let extent = WGPUExtent3D { width, height, depthOrArrayLayers: 1 };
            (api.wgpuQueueWriteTexture)(self.queue, &dst, pixels.as_ptr() as *const c_void, width as usize * height as usize * 4, &layout, &extent);

            let vd = WGPUTextureViewDescriptor {
                format: WGPUTextureFormat_RGBA8Unorm,
                dimension: WGPUTextureViewDimension_2D,
                baseMipLevel: 0,
                mipLevelCount: 1,
                baseArrayLayer: 0,
                arrayLayerCount: 1,
                aspect: WGPUTextureAspect_All,
                ..Default::default()
            };
            tex.view = (api.wgpuTextureCreateView)(tex.texture, &vd);

            let entry = WGPUBindGroupEntry { binding: 0, textureView: tex.view, ..Default::default() };
            let bd = WGPUBindGroupDescriptor { layout: self.texture_layout, entryCount: 1, entries: &entry, ..Default::default() };
            tex.bind_group = if tex.view.is_null() { core::ptr::null_mut() } else { (api.wgpuDeviceCreateBindGroup)(self.device, &bd) };
        }
        if tex.view.is_null() || tex.bind_group.is_null() {
            Self::release_texture(api, &mut tex);
            return TextureId::NONE;
        }
        tex.in_use = true;
        let slot = if let Some(s) = self.free_slots.pop() {
            self.textures[s as usize] = tex;
            s
        } else {
            self.textures.push(tex);
            (self.textures.len() - 1) as u32
        };
        TextureId(u64::from(slot) + 1)
    }

    fn destroy_texture(&mut self, id: TextureId) {
        let raw = id.0;
        if raw == 0 || raw > self.textures.len() as u64 {
            return;
        }
        let wgpu = self.wgpu.clone();
        let tex = &mut self.textures[raw as usize - 1];
        if !tex.in_use {
            return;
        }
        Self::release_texture(&wgpu.api, tex); // a pass that already references it keeps it alive
        self.free_slots.push((raw - 1) as u32);
    }
}

impl Drop for RendererWebGpu {
    /// C++ `~VgRendererWebGPU() { shutdown(); }` (WebGPU objects are reference
    /// counted: releasing them here is safe while the library is loaded, which
    /// the held [`WebGpu`] guarantees).
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_matches_the_cpp_program_and_helpers() {
        let s = WGSL.to_str().unwrap();
        assert!(s.starts_with("\nstruct Uniforms {\n    scale: vec2<f32>,"));
        assert!(s.ends_with("return in.color * textureSample(tex, tex_sampler, in.uv);\n}\n"));
        assert_eq!(align4(0), 0);
        assert_eq!(align4(5), 8);
        assert_eq!(align4(20), 20);
    }
}
