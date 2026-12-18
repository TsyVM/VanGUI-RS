//! SDL 3 GPU API renderer backend (port of `backends/sdlgpu3/vg_renderer_sdlgpu3.vg`).
//!
//! Renders with the SDL_GPU API (Vulkan, Direct3D 12 or Metal underneath)
//! using the precompiled shaders in [`shaders`]. SDL_GPU forbids copies inside
//! a render pass, so a frame is two calls:
//!
//! ```ignore
//! let cmd = SDL_AcquireGPUCommandBuffer(device);
//! // ... acquire the swapchain texture ...
//! r.command_buffer = cmd;
//! r.prepare_draw_data(&ctx.draw_data());         // uploads (copy pass)
//! let pass = SDL_BeginGPURenderPass(cmd, &target, 1, null);
//! r.render_pass = pass;
//! r.render_draw_data(&ctx.draw_data());          // draws (Renderer)
//! SDL_EndGPURenderPass(pass); SDL_SubmitGPUCommandBuffer(cmd);
//! ```
//!
//! Backdrop blur is not implemented on SDL_GPU: blur commands show their tint,
//! or run the application's blur handler
//! ([`RendererSdlGpu3::render_draw_data_with_blur`], C++ `run_blur_handler`).
//! A sampler-filter command is a no-op callback in C++ (followed by the state
//! reset every callback gets); the port does the same.
//!
//! C++ → Rust: `create_texture` also refuses a pixel buffer shorter than
//! `width * height * 4`.

pub mod shaders;

use core::ffi::{c_int, c_void};
use core::mem::{offset_of, size_of};
use std::collections::HashSet;
use std::rc::Rc;

use vangui::draw::draw_list::DrawCallback;
use vangui::effects::draw::BlurHandler;
use vangui::platform::Renderer;
use vangui::{DrawData, DrawIdx, DrawVert, TextureId};

pub use crate::backends::sys::sdl3::Sdl3;
use crate::backends::sys::sdl3::*;

/// The SDL GPU implementation of [`Renderer`] (`VgRendererSDLGPU3`).
pub struct RendererSdlGpu3 {
    // -- Configuration (before init) --
    pub device: SdlGpuDevice,
    /// The swapchain's (or target's) format.
    pub color_target_format: c_int,
    pub msaa_samples: c_int,
    // -- Per frame --
    /// For `prepare_draw_data()` and `render_draw_data()`.
    pub command_buffer: SdlGpuCommandBuffer,
    /// For `render_draw_data()`.
    pub render_pass: SdlGpuRenderPass,
    sdl: Rc<Sdl3>,
    vs: SdlGpuShader,
    fs: SdlGpuShader,
    pipeline: SdlGpuGraphicsPipeline,
    sampler: SdlGpuSampler,
    vbuf: SdlGpuBuffer,
    ibuf: SdlGpuBuffer,
    vtrans: SdlGpuTransferBuffer,
    itrans: SdlGpuTransferBuffer,
    vbuf_size: u32,
    ibuf_size: u32,
    prepared: bool,
    failed_frames: u32,
    textures: HashSet<usize>,
    log: Vec<String>,
}

/// The vertex shader's uniform block.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Ubo {
    scale: [f32; 2],
    translate: [f32; 2],
}

impl RendererSdlGpu3 {
    pub fn new(sdl: Rc<Sdl3>) -> RendererSdlGpu3 {
        let null = core::ptr::null_mut();
        RendererSdlGpu3 {
            device: null,
            color_target_format: SDL_GPU_TEXTUREFORMAT_INVALID,
            msaa_samples: SDL_GPU_SAMPLECOUNT_1,
            command_buffer: null,
            render_pass: null,
            sdl,
            vs: null,
            fs: null,
            pipeline: null,
            sampler: null,
            vbuf: null,
            ibuf: null,
            vtrans: null,
            itrans: null,
            vbuf_size: 0,
            ibuf_size: 0,
            prepared: false,
            failed_frames: 0,
            textures: HashSet::new(),
            log: Vec::new(),
        }
    }

    pub fn ready(&self) -> bool { !self.pipeline.is_null() }
    pub fn pipeline(&self) -> SdlGpuGraphicsPipeline { self.pipeline }
    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    /// Uploads vertices / indices with a copy pass on `command_buffer`. Call
    /// before beginning the render pass.
    pub fn prepare_draw_data(&mut self, dd: &DrawData<'_>) {
        self.prepared = false;
        if self.device.is_null() || self.command_buffer.is_null() || self.pipeline.is_null() {
            return;
        }
        if dd.total_vtx_count <= 0 || dd.total_idx_count <= 0 {
            return;
        }
        let vsize64 = dd.total_vtx_count as u64 * size_of::<DrawVert>() as u64;
        let isize64 = dd.total_idx_count as u64 * size_of::<DrawIdx>() as u64;
        if vsize64 > 0x7FFF_FFFF || isize64 > 0x7FFF_FFFF {
            return;
        }
        let (vsize, isize) = (vsize64 as u32, isize64 as u32);
        if (self.vbuf.is_null() || self.vbuf_size < vsize)
            && !self.resize(false, vsize as usize + 5000 * size_of::<DrawVert>(), SDL_GPU_BUFFERUSAGE_VERTEX)
        {
            return;
        }
        if (self.ibuf.is_null() || self.ibuf_size < isize)
            && !self.resize(true, isize as usize + 10000 * size_of::<DrawIdx>(), SDL_GPU_BUFFERUSAGE_INDEX)
        {
            return;
        }
        let api = &self.sdl.api;
        // SAFETY (block): our device and transfer buffers; the copies stay
        // within the mapped sizes (checked against vsize / isize).
        unsafe {
            let vdst = (api.SDL_MapGPUTransferBuffer)(self.device, self.vtrans, true) as *mut DrawVert;
            let idst = (api.SDL_MapGPUTransferBuffer)(self.device, self.itrans, true) as *mut DrawIdx;
            if vdst.is_null() || idst.is_null() {
                if !vdst.is_null() {
                    (api.SDL_UnmapGPUTransferBuffer)(self.device, self.vtrans);
                }
                if !idst.is_null() {
                    (api.SDL_UnmapGPUTransferBuffer)(self.device, self.itrans);
                }
                return;
            }
            let (mut vcount, mut icount) = (0usize, 0usize);
            for list in &dd.draw_lists {
                let (v, i) = (list.vertices(), list.indices());
                if (vcount + v.len()) * size_of::<DrawVert>() > vsize as usize || (icount + i.len()) * size_of::<DrawIdx>() > isize as usize {
                    break; // totals were stale
                }
                core::ptr::copy_nonoverlapping(v.as_ptr(), vdst.add(vcount), v.len());
                core::ptr::copy_nonoverlapping(i.as_ptr(), idst.add(icount), i.len());
                vcount += v.len();
                icount += i.len();
            }
            (api.SDL_UnmapGPUTransferBuffer)(self.device, self.vtrans);
            (api.SDL_UnmapGPUTransferBuffer)(self.device, self.itrans);
            let vloc = SDL_GPUTransferBufferLocation { transfer_buffer: self.vtrans, offset: 0 };
            let iloc = SDL_GPUTransferBufferLocation { transfer_buffer: self.itrans, offset: 0 };
            let vreg = SDL_GPUBufferRegion { buffer: self.vbuf, offset: 0, size: vsize };
            let ireg = SDL_GPUBufferRegion { buffer: self.ibuf, offset: 0, size: isize };
            let copy = (api.SDL_BeginGPUCopyPass)(self.command_buffer);
            if copy.is_null() {
                return;
            }
            (api.SDL_UploadToGPUBuffer)(copy, &vloc, &vreg, true);
            (api.SDL_UploadToGPUBuffer)(copy, &iloc, &ireg, true);
            (api.SDL_EndGPUCopyPass)(copy);
        }
        self.prepared = true;
    }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only. `prepare_draw_data()` must
    /// have run this frame.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        if self.device.is_null() || self.command_buffer.is_null() || self.render_pass.is_null() || self.pipeline.is_null() || !self.prepared {
            return;
        }
        self.prepared = false;
        let fb_w = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }
        self.setup_render_state(dd, fb_w, fb_h);
        let (off, sc) = (dd.display_pos, dd.framebuffer_scale);
        let api = &self.sdl.api;
        let (mut global_idx, mut global_vtx) = (0u32, 0u32);
        for list in &dd.draw_lists {
            let nidx = list.indices().len();
            for cmd in list.commands() {
                match cmd.callback {
                    Some(DrawCallback::Blur(_)) => {
                        // Tint only, or the application's handler.
                        if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                            h(list, cmd, req);
                            self.setup_render_state(dd, fb_w, fb_h);
                        }
                        continue;
                    }
                    Some(DrawCallback::Sampler(_)) => {
                        // C++: a no-op callback, then the state reset.
                        self.setup_render_state(dd, fb_w, fb_h);
                        continue;
                    }
                    Some(DrawCallback::User(u)) => {
                        (u.func)(cmd, u.user_data);
                        self.setup_render_state(dd, fb_w, fb_h);
                        continue;
                    }
                    None => {}
                }
                if cmd.elem_count == 0 || cmd.idx_offset as usize + cmd.elem_count as usize > nidx {
                    continue;
                }
                let x0 = ((cmd.clip_rect.min.x - off.x) * sc.x).max(0.0);
                let y0 = ((cmd.clip_rect.min.y - off.y) * sc.y).max(0.0);
                let x1 = ((cmd.clip_rect.max.x - off.x) * sc.x).min(fb_w);
                let y1 = ((cmd.clip_rect.max.y - off.y) * sc.y).min(fb_h);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let tex = cmd.texture_id.0 as usize;
                if tex == 0 || !self.textures.contains(&tex) {
                    continue; // unknown ids are never bound
                }
                let scissor = SDL_Rect { x: x0 as c_int, y: y0 as c_int, w: (x1 - x0) as c_int, h: (y1 - y0) as c_int };
                let binding = SDL_GPUTextureSamplerBinding { texture: tex as SdlGpuTexture, sampler: self.sampler };
                // SAFETY: our render pass; the texture is ours and live.
                unsafe {
                    (api.SDL_SetGPUScissor)(self.render_pass, &scissor);
                    (api.SDL_BindGPUFragmentSamplers)(self.render_pass, 0, &binding, 1);
                    (api.SDL_DrawGPUIndexedPrimitives)(self.render_pass, cmd.elem_count, 1, cmd.idx_offset.wrapping_add(global_idx),
                                                       cmd.vtx_offset.wrapping_add(global_vtx) as i32, 0);
                }
            }
            global_idx = global_idx.wrapping_add(nidx as u32);
            global_vtx = global_vtx.wrapping_add(list.vertices().len() as u32);
        }
        let full = SDL_Rect { x: 0, y: 0, w: fb_w as c_int, h: fb_h as c_int };
        // SAFETY: our render pass.
        unsafe { (api.SDL_SetGPUScissor)(self.render_pass, &full) };
    }

    /// `which`: false = the vertex buffer pair, true = the index buffer pair.
    fn resize(&mut self, which: bool, want: usize, usage: u32) -> bool {
        if want > 0x7FFF_FFFF {
            return false;
        }
        let api = &self.sdl.api;
        let (buf, trans, cur) =
            if which { (&mut self.ibuf, &mut self.itrans, &mut self.ibuf_size) } else { (&mut self.vbuf, &mut self.vtrans, &mut self.vbuf_size) };
        // SAFETY (block): our device and buffers.
        unsafe {
            if !buf.is_null() {
                (api.SDL_ReleaseGPUBuffer)(self.device, *buf);
            }
            if !trans.is_null() {
                (api.SDL_ReleaseGPUTransferBuffer)(self.device, *trans);
            }
            *buf = core::ptr::null_mut();
            *trans = core::ptr::null_mut();
            *cur = 0;
            let bi = SDL_GPUBufferCreateInfo { usage, size: want as u32, props: 0 };
            *buf = (api.SDL_CreateGPUBuffer)(self.device, &bi);
            let ti = SDL_GPUTransferBufferCreateInfo { usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD, size: want as u32, props: 0 };
            *trans = (api.SDL_CreateGPUTransferBuffer)(self.device, &ti);
            if buf.is_null() || trans.is_null() {
                if !buf.is_null() {
                    (api.SDL_ReleaseGPUBuffer)(self.device, *buf);
                }
                if !trans.is_null() {
                    (api.SDL_ReleaseGPUTransferBuffer)(self.device, *trans);
                }
                *buf = core::ptr::null_mut();
                *trans = core::ptr::null_mut();
                self.log.push(format!("sdlgpu3: buffer allocation failed: {}", self.sdl.error()));
                return false;
            }
        }
        *cur = want as u32;
        true
    }

    fn setup_render_state(&self, dd: &DrawData<'_>, fb_w: f32, fb_h: f32) {
        let api = &self.sdl.api;
        let vb = SDL_GPUBufferBinding { buffer: self.vbuf, offset: 0 };
        let ib = SDL_GPUBufferBinding { buffer: self.ibuf, offset: 0 };
        let vp = SDL_GPUViewport { w: fb_w, h: fb_h, max_depth: 1.0, ..Default::default() };
        let mut ubo = Ubo::default();
        ubo.scale[0] = 2.0 / dd.display_size.x;
        ubo.scale[1] = 2.0 / dd.display_size.y;
        ubo.translate[0] = -1.0 - dd.display_pos.x * ubo.scale[0];
        ubo.translate[1] = -1.0 - dd.display_pos.y * ubo.scale[1];
        // SAFETY: our render pass, pipeline, buffers and command buffer.
        unsafe {
            (api.SDL_BindGPUGraphicsPipeline)(self.render_pass, self.pipeline);
            (api.SDL_BindGPUVertexBuffers)(self.render_pass, 0, &vb, 1);
            (api.SDL_BindGPUIndexBuffer)(self.render_pass, &ib,
                                         if size_of::<DrawIdx>() == 2 { SDL_GPU_INDEXELEMENTSIZE_16BIT } else { SDL_GPU_INDEXELEMENTSIZE_32BIT });
            (api.SDL_SetGPUViewport)(self.render_pass, &vp);
            (api.SDL_PushGPUVertexUniformData)(self.command_buffer, 0, &ubo as *const Ubo as *const c_void, size_of::<Ubo>() as u32);
        }
    }

    fn create_device_objects(&mut self) -> bool {
        self.destroy_device_objects();
        let api = &self.sdl.api;
        let mut vsi = SDL_GPUShaderCreateInfo { entrypoint: c"main".as_ptr(), stage: SDL_GPU_SHADERSTAGE_VERTEX, num_uniform_buffers: 1, ..Default::default() };
        let mut fsi = SDL_GPUShaderCreateInfo { entrypoint: c"main".as_ptr(), stage: SDL_GPU_SHADERSTAGE_FRAGMENT, num_samplers: 1, ..Default::default() };
        // SAFETY: our device.
        let formats = unsafe { (api.SDL_GetGPUShaderFormats)(self.device) };
        let set = |i: &mut SDL_GPUShaderCreateInfo, format: u32, code: &'static [u8]| {
            i.format = format;
            i.code = code.as_ptr();
            i.code_size = code.len();
        };
        if formats & SDL_GPU_SHADERFORMAT_SPIRV != 0 {
            set(&mut vsi, SDL_GPU_SHADERFORMAT_SPIRV, &shaders::SPIRV_VERTEX);
            set(&mut fsi, SDL_GPU_SHADERFORMAT_SPIRV, &shaders::SPIRV_FRAGMENT);
        } else if formats & SDL_GPU_SHADERFORMAT_DXBC != 0 {
            set(&mut vsi, SDL_GPU_SHADERFORMAT_DXBC, &shaders::DXBC_VERTEX);
            set(&mut fsi, SDL_GPU_SHADERFORMAT_DXBC, &shaders::DXBC_FRAGMENT);
        } else if !Self::apple_shaders(formats, &mut vsi, &mut fsi) {
            self.log.push("sdlgpu3: the device accepts none of the bundled shader formats".into());
            return false;
        }
        // SAFETY (block): our device; every create-info points at live locals
        // or static shader bytes for the duration of its call.
        unsafe {
            self.vs = (api.SDL_CreateGPUShader)(self.device, &vsi);
            self.fs = (api.SDL_CreateGPUShader)(self.device, &fsi);
            if self.vs.is_null() || self.fs.is_null() {
                self.log.push(format!("sdlgpu3: shader creation failed: {}", self.sdl.error()));
                self.destroy_device_objects();
                return false;
            }

            let vbd = SDL_GPUVertexBufferDescription {
                slot: 0,
                input_rate: SDL_GPU_VERTEXINPUTRATE_VERTEX,
                pitch: size_of::<DrawVert>() as u32,
                ..Default::default()
            };
            let attrs = [
                SDL_GPUVertexAttribute { location: 0, buffer_slot: 0, format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2, offset: offset_of!(DrawVert, pos) as u32 },
                SDL_GPUVertexAttribute { location: 1, buffer_slot: 0, format: SDL_GPU_VERTEXELEMENTFORMAT_FLOAT2, offset: offset_of!(DrawVert, uv) as u32 },
                SDL_GPUVertexAttribute {
                    location: 2,
                    buffer_slot: 0,
                    format: SDL_GPU_VERTEXELEMENTFORMAT_UBYTE4_NORM,
                    offset: offset_of!(DrawVert, col) as u32,
                },
            ];
            let blend = SDL_GPUColorTargetBlendState {
                enable_blend: true,
                src_color_blendfactor: SDL_GPU_BLENDFACTOR_SRC_ALPHA,
                dst_color_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
                color_blend_op: SDL_GPU_BLENDOP_ADD,
                src_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE,
                dst_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
                alpha_blend_op: SDL_GPU_BLENDOP_ADD,
                color_write_mask: SDL_GPU_COLORCOMPONENT_R | SDL_GPU_COLORCOMPONENT_G | SDL_GPU_COLORCOMPONENT_B | SDL_GPU_COLORCOMPONENT_A,
                ..Default::default()
            };
            let ctd = SDL_GPUColorTargetDescription { format: self.color_target_format, blend_state: blend };
            let mut pi = SDL_GPUGraphicsPipelineCreateInfo { vertex_shader: self.vs, fragment_shader: self.fs, ..Default::default() };
            pi.vertex_input_state.vertex_buffer_descriptions = &vbd;
            pi.vertex_input_state.num_vertex_buffers = 1;
            pi.vertex_input_state.vertex_attributes = attrs.as_ptr();
            pi.vertex_input_state.num_vertex_attributes = 3;
            pi.primitive_type = SDL_GPU_PRIMITIVETYPE_TRIANGLELIST;
            pi.rasterizer_state.fill_mode = SDL_GPU_FILLMODE_FILL;
            pi.rasterizer_state.cull_mode = SDL_GPU_CULLMODE_NONE;
            pi.rasterizer_state.front_face = SDL_GPU_FRONTFACE_COUNTER_CLOCKWISE;
            pi.multisample_state.sample_count = self.msaa_samples;
            pi.target_info.color_target_descriptions = &ctd;
            pi.target_info.num_color_targets = 1;
            self.pipeline = (api.SDL_CreateGPUGraphicsPipeline)(self.device, &pi);
            if self.pipeline.is_null() {
                self.log.push(format!("sdlgpu3: pipeline creation failed: {}", self.sdl.error()));
                self.destroy_device_objects();
                return false;
            }

            let si = SDL_GPUSamplerCreateInfo {
                min_filter: SDL_GPU_FILTER_LINEAR,
                mag_filter: SDL_GPU_FILTER_LINEAR,
                mipmap_mode: SDL_GPU_SAMPLERMIPMAPMODE_LINEAR,
                address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                min_lod: -1000.0,
                max_lod: 1000.0,
                ..Default::default()
            };
            self.sampler = (api.SDL_CreateGPUSampler)(self.device, &si);
            if self.sampler.is_null() {
                self.destroy_device_objects();
                return false;
            }
        }
        self.failed_frames = 0;
        true
    }

    /// The metallib / MSL builds (Apple only, as in C++).
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn apple_shaders(formats: u32, vsi: &mut SDL_GPUShaderCreateInfo, fsi: &mut SDL_GPUShaderCreateInfo) -> bool {
        let (v, f, fmt): (&'static [u8], &'static [u8], u32) = if formats & SDL_GPU_SHADERFORMAT_METALLIB != 0 {
            (&shaders::METALLIB_VERTEX, &shaders::METALLIB_FRAGMENT, SDL_GPU_SHADERFORMAT_METALLIB)
        } else {
            // MSL source only on macOS (as in C++); iOS needs the metallib.
            #[cfg(target_os = "macos")]
            {
                if formats & SDL_GPU_SHADERFORMAT_MSL == 0 {
                    return false;
                }
                (&shaders::MSL_VERTEX, &shaders::MSL_FRAGMENT, SDL_GPU_SHADERFORMAT_MSL)
            }
            #[cfg(not(target_os = "macos"))]
            {
                return false;
            }
        };
        for (i, code) in [(vsi, v), (fsi, f)] {
            i.entrypoint = c"main0".as_ptr();
            i.format = fmt;
            i.code = code.as_ptr();
            i.code_size = code.len();
        }
        true
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn apple_shaders(_formats: u32, _vsi: &mut SDL_GPUShaderCreateInfo, _fsi: &mut SDL_GPUShaderCreateInfo) -> bool { false }

    fn destroy_device_objects(&mut self) {
        if self.device.is_null() {
            return;
        }
        let api = &self.sdl.api;
        let d = self.device;
        // SAFETY (block): our device's objects, each released once.
        unsafe {
            if !self.vbuf.is_null() {
                (api.SDL_ReleaseGPUBuffer)(d, self.vbuf);
            }
            if !self.ibuf.is_null() {
                (api.SDL_ReleaseGPUBuffer)(d, self.ibuf);
            }
            if !self.vtrans.is_null() {
                (api.SDL_ReleaseGPUTransferBuffer)(d, self.vtrans);
            }
            if !self.itrans.is_null() {
                (api.SDL_ReleaseGPUTransferBuffer)(d, self.itrans);
            }
            if !self.sampler.is_null() {
                (api.SDL_ReleaseGPUSampler)(d, self.sampler);
            }
            if !self.pipeline.is_null() {
                (api.SDL_ReleaseGPUGraphicsPipeline)(d, self.pipeline);
            }
            if !self.vs.is_null() {
                (api.SDL_ReleaseGPUShader)(d, self.vs);
            }
            if !self.fs.is_null() {
                (api.SDL_ReleaseGPUShader)(d, self.fs);
            }
        }
        let null = core::ptr::null_mut();
        (self.vbuf, self.ibuf, self.vtrans, self.itrans) = (null, null, null, null);
        (self.sampler, self.pipeline, self.vs, self.fs) = (null, null, null, null);
        (self.vbuf_size, self.ibuf_size) = (0, 0);
    }
}

impl Renderer for RendererSdlGpu3 {
    fn init(&mut self) -> bool {
        if self.device.is_null() || self.color_target_format == SDL_GPU_TEXTUREFORMAT_INVALID {
            return false;
        }
        self.create_device_objects()
    }

    fn shutdown(&mut self) {
        if self.device.is_null() {
            return;
        }
        for &t in &self.textures {
            // SAFETY: a texture we created.
            unsafe { (self.sdl.api.SDL_ReleaseGPUTexture)(self.device, t as SdlGpuTexture) };
        }
        self.textures.clear();
        self.destroy_device_objects();
    }

    fn new_frame(&mut self) {
        if self.pipeline.is_null() && !self.device.is_null() {
            let n = self.failed_frames;
            self.failed_frames = self.failed_frames.wrapping_add(1);
            if n % 60 == 0 {
                let _ = self.create_device_objects();
            }
        }
    }

    /// Draws into `render_pass` (`prepare_draw_data()` must have run this frame).
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || width == 0 || height == 0 || width > 16384 || height > 16384
            || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        let api = &self.sdl.api;
        let ti = SDL_GPUTextureCreateInfo {
            type_: SDL_GPU_TEXTURETYPE_2D,
            format: SDL_GPU_TEXTUREFORMAT_R8G8B8A8_UNORM,
            usage: SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width,
            height,
            layer_count_or_depth: 1,
            num_levels: 1,
            sample_count: SDL_GPU_SAMPLECOUNT_1,
            props: 0,
        };
        // SAFETY (block): our device; the copy writes `size` bytes into the
        // mapped transfer buffer of that size, from `pixels` (checked above).
        unsafe {
            let tex = (api.SDL_CreateGPUTexture)(self.device, &ti);
            if tex.is_null() {
                self.log.push(format!("sdlgpu3: SDL_CreateGPUTexture failed: {}", self.sdl.error()));
                return TextureId::NONE;
            }
            let size = width * height * 4;
            let tbi = SDL_GPUTransferBufferCreateInfo { usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD, size, props: 0 };
            let tb = (api.SDL_CreateGPUTransferBuffer)(self.device, &tbi);
            let dst = if tb.is_null() { core::ptr::null_mut() } else { (api.SDL_MapGPUTransferBuffer)(self.device, tb, false) };
            if dst.is_null() {
                if !tb.is_null() {
                    (api.SDL_ReleaseGPUTransferBuffer)(self.device, tb);
                }
                (api.SDL_ReleaseGPUTexture)(self.device, tex);
                return TextureId::NONE;
            }
            core::ptr::copy_nonoverlapping(pixels.as_ptr(), dst as *mut u8, size as usize);
            (api.SDL_UnmapGPUTransferBuffer)(self.device, tb);
            let src = SDL_GPUTextureTransferInfo { transfer_buffer: tb, ..Default::default() };
            let region = SDL_GPUTextureRegion { texture: tex, w: width, h: height, d: 1, ..Default::default() };
            let cmd = (api.SDL_AcquireGPUCommandBuffer)(self.device);
            if !cmd.is_null() {
                let copy = (api.SDL_BeginGPUCopyPass)(cmd);
                if !copy.is_null() {
                    (api.SDL_UploadToGPUTexture)(copy, &src, &region, false);
                    (api.SDL_EndGPUCopyPass)(copy);
                }
                (api.SDL_SubmitGPUCommandBuffer)(cmd);
            }
            (api.SDL_ReleaseGPUTransferBuffer)(self.device, tb); // SDL keeps it alive until the upload completes
            self.textures.insert(tex as usize);
            TextureId(tex as usize as u64)
        }
    }

    fn destroy_texture(&mut self, id: TextureId) {
        let t = id.0 as usize;
        if t != 0 && !self.device.is_null() && self.textures.remove(&t) {
            // SAFETY: ours, once; SDL defers the release until the GPU is done with it.
            unsafe { (self.sdl.api.SDL_ReleaseGPUTexture)(self.device, t as SdlGpuTexture) };
        }
    }
}
