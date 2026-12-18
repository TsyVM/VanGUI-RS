//! Metal renderer backend — port of `backends/metal/vg_renderer_metal.vg`
//! (macOS / iOS).
//!
//! The application owns the device and the render pass. Each frame:
//!
//! ```ignore
//! renderer.render_encoder = encoder;            // from renderCommandEncoderWithDescriptor:
//! renderer.framebuffer_width  = drawable texture width;
//! renderer.framebuffer_height = drawable texture height;
//! renderer.new_frame();
//! renderer.render_draw_data(&ctx.draw_data());
//! ```
//!
//! Set `pixel_format` (and `depth_pixel_format` / `stencil_pixel_format` /
//! `sample_count` when the pass has those attachments) before `init()`: Metal
//! requires the pipeline to match the pass.
//!
//! Behaviour: draw callbacks run and the state is re-applied after each one;
//! `add_sampler_filter()` switches between a linear and a nearest sampler;
//! backdrop blur commands show their tint (or run the application's blur
//! handler: [`RendererMetal::render_draw_data_with_blur`], C++
//! `run_blur_handler`); scissors are clamped to the attachment (Metal aborts
//! on a scissor outside it); unknown texture ids are skipped; texture slots are
//! reused.
//!
//! C++ → Rust: Objective-C messages through `sys::objc` (ARC's retains and
//! releases are explicit; the objects the renderer creates are released by
//! `shutdown()` / drop). `device` and `render_encoder` are borrowed: the
//! application keeps them alive (C++ holds strong references). The draw walk
//! is a function over an `Encoder` trait, so it is unit-tested on every
//! platform. `create_texture` also refuses a pixel buffer shorter than
//! `width * height * 4`.

use core::mem::size_of;

use vangui::draw::draw_list::{DrawCallback, SamplerFilter};
use vangui::effects::draw::BlurHandler;
use vangui::{DrawData, DrawIdx};

/// The MSL program (byte for byte the C++ `g_metal_shader_source`).
pub const SHADER_SOURCE: &str = r#"
#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float4x4 projectionMatrix;
};

struct VertexIn {
    float2 position  [[attribute(0)]];
    float2 texcoord  [[attribute(1)]];
    uchar4 color     [[attribute(2)]];
};

struct VertexOut {
    float4 position [[position]];
    float2 texcoord;
    float4 color;
};

vertex VertexOut vertex_main(VertexIn in [[stage_in]],
                              constant Uniforms& uniforms [[buffer(1)]]) {
    VertexOut out;
    out.position = uniforms.projectionMatrix * float4(in.position, 0.0, 1.0);
    out.texcoord = in.texcoord;
    out.color    = float4(in.color) / float4(255.0);
    return out;
}

fragment float4 fragment_main(VertexOut in [[stage_in]],
                               texture2d<float> tex [[texture(0)]],
                               sampler samp [[sampler(0)]]) {
    return in.color * tex.sample(samp, in.texcoord);
}
"#;

const _: () = assert!(size_of::<DrawIdx>() == 4, "the Metal backend draws with MTLIndexTypeUInt32");

/// What the draw walk asks of the render encoder (the Metal messages, or a
/// recorder in the tests).
pub(crate) trait Encoder {
    /// The C++ `setup_state` lambda (cull mode, depth state, pipeline, vertex
    /// buffer, projection, sampler, viewport).
    fn setup_state(&mut self, nearest: bool);
    /// `setFragmentSamplerState:` (linear / nearest).
    fn set_sampler(&mut self, nearest: bool);
    /// `setScissorRect:`.
    fn set_scissor(&mut self, x: usize, y: usize, width: usize, height: usize);
    /// `setFragmentTexture:` of texture slot `slot`.
    fn set_texture(&mut self, slot: usize);
    /// `drawIndexedPrimitives:` (32-bit indices, one instance).
    fn draw(&mut self, index_count: u32, index_buffer_offset: usize, base_vertex: isize);
}

/// The C++ `proj` matrix (column-major `float4x4`: four columns of four floats).
pub(crate) fn projection(dd: &DrawData<'_>) -> [[f32; 4]; 4] {
    let l = dd.display_pos.x;
    let r = dd.display_pos.x + dd.display_size.x;
    let t = dd.display_pos.y;
    let b = dd.display_pos.y + dd.display_size.y;
    [[2.0 / (r - l), 0.0, 0.0, 0.0], [0.0, 2.0 / (t - b), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [(r + l) / (l - r), (t + b) / (b - t), 0.0, 1.0]]
}

/// The command loop of the C++ `render_draw_data`: `slot_of(id)` is the
/// texture slot of a live texture id (None for 0, unknown or released ids).
pub(crate) fn encode_lists<E: Encoder>(dd: &DrawData<'_>, fb_w: u32, fb_h: u32, slot_of: impl Fn(u64) -> Option<usize>, enc: &mut E,
                                       mut blur: Option<&mut BlurHandler>) {
    let mut nearest = false;
    enc.setup_state(nearest);
    let (clip_off, clip_scale) = (dd.display_pos, dd.framebuffer_scale);
    let mut idx_base = 0u32;
    let mut bound: Option<usize> = None;
    for list in &dd.draw_lists {
        if nearest {
            nearest = false; // every list starts linear
            enc.setup_state(nearest);
        }
        for cmd in list.commands() {
            match cmd.callback {
                Some(DrawCallback::Sampler(filter)) => {
                    nearest = filter == SamplerFilter::Nearest;
                    enc.set_sampler(nearest);
                    continue;
                }
                Some(DrawCallback::Blur(_)) => {
                    // Tint only, or the application's handler.
                    if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                        h(list, cmd, req);
                    }
                    enc.setup_state(nearest); // the callback may have changed any state
                    bound = None;
                    continue;
                }
                Some(DrawCallback::User(u)) => {
                    (u.func)(cmd, u.user_data);
                    enc.setup_state(nearest);
                    bound = None;
                    continue;
                }
                None => {}
            }
            if cmd.elem_count == 0 {
                continue;
            }
            // Metal aborts on a scissor that leaves the attachment: clamp first.
            let (w, h) = (fb_w as f32, fb_h as f32);
            let x0 = ((cmd.clip_rect.min.x - clip_off.x) * clip_scale.x).clamp(0.0, w);
            let y0 = ((cmd.clip_rect.min.y - clip_off.y) * clip_scale.y).clamp(0.0, h);
            let x1 = ((cmd.clip_rect.max.x - clip_off.x) * clip_scale.x).clamp(0.0, w);
            let y1 = ((cmd.clip_rect.max.y - clip_off.y) * clip_scale.y).clamp(0.0, h);
            if !(x1 > x0 && y1 > y0) {
                continue;
            }
            let (sx, sy) = (x0 as usize, y0 as usize);
            let (sw, sh) = ((x1 as usize) - sx, (y1 as usize) - sy);
            if sw == 0 || sh == 0 {
                continue;
            }
            enc.set_scissor(sx, sy, sw, sh);

            let Some(slot) = slot_of(cmd.texture_id.0) else { continue }; // unknown texture: skip
            if bound != Some(slot) {
                enc.set_texture(slot);
                bound = Some(slot);
            }
            enc.draw(cmd.elem_count, cmd.idx_offset.wrapping_add(idx_base) as usize * size_of::<DrawIdx>(), cmd.vtx_offset as isize);
        }
        idx_base = idx_base.wrapping_add(list.indices().len() as u32);
    }
    // Leave a full-target scissor for whatever the application draws next.
    enc.set_scissor(0, 0, fb_w as usize, fb_h as usize);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::RendererMetal;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple {
    use core::ffi::c_void;
    use core::mem::{offset_of, size_of};

    use vangui::effects::draw::BlurHandler;
    use vangui::platform::Renderer;
    use vangui::{DrawData, DrawIdx, DrawVert, TextureId};

    use super::{encode_lists, projection, Encoder, SHADER_SOURCE};
    use crate::msg_send;
    use crate::backends::sys::metal::*;
    use crate::backends::sys::objc::{self, autoreleasepool, class, nsstring, sel, Id, NSInteger, NSUInteger, Sel, BOOL, NO, YES};

    /// `VgMetalFrameResources`.
    #[derive(Clone, Copy)]
    struct FrameResources {
        vtx_buffer: Id,
        idx_buffer: Id,
        /// Capacity in bytes.
        vtx_size: u64,
        idx_size: u64,
    }

    impl Default for FrameResources {
        fn default() -> Self { FrameResources { vtx_buffer: core::ptr::null_mut(), idx_buffer: core::ptr::null_mut(), vtx_size: 0, idx_size: 0 } }
    }

    /// `VgMetalTexture`.
    #[derive(Clone, Copy)]
    struct MetalTexture {
        texture: Id,
        in_use: bool,
    }

    /// The encoder selectors (registered once).
    struct Sels {
        set_cull_mode: Sel,
        set_depth_stencil_state: Sel,
        set_render_pipeline_state: Sel,
        set_vertex_buffer: Sel,
        set_vertex_bytes: Sel,
        set_fragment_sampler_state: Sel,
        set_viewport: Sel,
        set_scissor_rect: Sel,
        set_fragment_texture: Sel,
        draw_indexed_primitives: Sel,
    }

    impl Sels {
        fn new() -> Sels {
            Sels {
                set_cull_mode: sel(c"setCullMode:"),
                set_depth_stencil_state: sel(c"setDepthStencilState:"),
                set_render_pipeline_state: sel(c"setRenderPipelineState:"),
                set_vertex_buffer: sel(c"setVertexBuffer:offset:atIndex:"),
                set_vertex_bytes: sel(c"setVertexBytes:length:atIndex:"),
                set_fragment_sampler_state: sel(c"setFragmentSamplerState:atIndex:"),
                set_viewport: sel(c"setViewport:"),
                set_scissor_rect: sel(c"setScissorRect:"),
                set_fragment_texture: sel(c"setFragmentTexture:atIndex:"),
                draw_indexed_primitives: sel(c"drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:instanceCount:baseVertex:baseInstance:"),
            }
        }
    }

    /// The render encoder seen by the draw walk.
    struct MetalEncoder<'a> {
        enc: Id,
        s: &'a Sels,
        pipeline: Id,
        depth_stencil: Id,
        sampler: Id,
        sampler_nearest: Id,
        vtx_buffer: Id,
        idx_buffer: Id,
        proj: [[f32; 4]; 4],
        fb_w: u32,
        fb_h: u32,
        textures: &'a [MetalTexture],
    }

    impl Encoder for MetalEncoder<'_> {
        fn setup_state(&mut self, nearest: bool) {
            let (e, s) = (self.enc, self.s);
            // The viewport is in pixels, not points (2x on a Retina display).
            let viewport = MTLViewport { originX: 0.0, originY: 0.0, width: f64::from(self.fb_w), height: f64::from(self.fb_h), znear: 0.0, zfar: 1.0 };
            // SAFETY (block): the application's live render encoder and our live objects.
            unsafe {
                msg_send!(e, s.set_cull_mode, MTLCullModeNone; NSUInteger => ());
                msg_send!(e, s.set_depth_stencil_state, self.depth_stencil; Id => ());
                msg_send!(e, s.set_render_pipeline_state, self.pipeline; Id => ());
                msg_send!(e, s.set_vertex_buffer, self.vtx_buffer; Id, 0; NSUInteger, 0; NSUInteger => ());
                msg_send!(e, s.set_vertex_bytes, self.proj.as_ptr() as *const c_void; *const c_void, size_of::<[[f32; 4]; 4]>(); NSUInteger,
                          1; NSUInteger => ());
                msg_send!(e, s.set_fragment_sampler_state, if nearest { self.sampler_nearest } else { self.sampler }; Id, 0; NSUInteger => ());
                msg_send!(e, s.set_viewport, viewport; MTLViewport => ());
            }
        }

        fn set_sampler(&mut self, nearest: bool) {
            // SAFETY: the live encoder and samplers.
            unsafe {
                msg_send!(self.enc, self.s.set_fragment_sampler_state, if nearest { self.sampler_nearest } else { self.sampler }; Id, 0;
                          NSUInteger => ())
            };
        }

        fn set_scissor(&mut self, x: usize, y: usize, width: usize, height: usize) {
            let r = MTLScissorRect { x, y, width, height };
            // SAFETY: the live encoder; the rectangle lies inside the attachment.
            unsafe { msg_send!(self.enc, self.s.set_scissor_rect, r; MTLScissorRect => ()) };
        }

        fn set_texture(&mut self, slot: usize) {
            // SAFETY: the live encoder and a live texture of ours.
            unsafe { msg_send!(self.enc, self.s.set_fragment_texture, self.textures[slot].texture; Id, 0; NSUInteger => ()) };
        }

        fn draw(&mut self, index_count: u32, index_buffer_offset: usize, base_vertex: isize) {
            // SAFETY: the live encoder; the index range lies in this frame's index buffer.
            unsafe {
                msg_send!(self.enc, self.s.draw_indexed_primitives, MTLPrimitiveTypeTriangle; NSUInteger, index_count as NSUInteger; NSUInteger,
                          MTLIndexTypeUInt32; NSUInteger, self.idx_buffer; Id, index_buffer_offset; NSUInteger, 1; NSUInteger,
                          base_vertex as NSInteger; NSInteger, 0; NSUInteger => ())
            };
        }
    }

    /// The Metal implementation of [`Renderer`] (`VgRendererMetal`).
    pub struct RendererMetal {
        // Must be set before init()
        /// `id<MTLDevice>` (borrowed: the application keeps it alive).
        pub device: Id,
        /// Colour attachment format of the pass.
        pub pixel_format: MTLPixelFormat,
        /// Set when the pass has a depth attachment.
        pub depth_pixel_format: MTLPixelFormat,
        /// Set when the pass has a stencil attachment.
        pub stencil_pixel_format: MTLPixelFormat,
        /// MSAA sample count of the pass.
        pub sample_count: u32,
        pub frames_in_flight: u32,
        /// Kept for source compatibility with earlier 2.0 builds; not used.
        pub command_queue: Id,
        // Set every frame
        /// `id<MTLRenderCommandEncoder>` of the pass (borrowed).
        pub render_encoder: Id,
        /// Size of the pass's attachments in pixels; 0 = display_size * framebuffer_scale.
        pub framebuffer_width: u32,
        pub framebuffer_height: u32,
        sels: Sels,
        pipeline_state: Id,
        depth_stencil: Id,
        sampler: Id,
        sampler_nearest: Id,
        shader_library: Id,
        frame_resources: Vec<FrameResources>,
        frame_index: u64,
        textures: Vec<MetalTexture>,
        free_slots: Vec<u32>,
        vtx_scratch: Vec<DrawVert>,
        idx_scratch: Vec<DrawIdx>,
        log: Vec<String>,
    }

    impl Default for RendererMetal {
        fn default() -> Self { RendererMetal::new() }
    }

    impl RendererMetal {
        pub const MAX_TEXTURES: u32 = 4096;
        pub const MAX_TEXTURE_SIZE: u32 = 16384;

        pub fn new() -> RendererMetal {
            let null = core::ptr::null_mut();
            RendererMetal {
                device: null,
                pixel_format: MTLPixelFormatBGRA8Unorm,
                depth_pixel_format: MTLPixelFormatInvalid,
                stencil_pixel_format: MTLPixelFormatInvalid,
                sample_count: 1,
                frames_in_flight: 2,
                command_queue: null,
                render_encoder: null,
                framebuffer_width: 0,
                framebuffer_height: 0,
                sels: Sels::new(),
                pipeline_state: null,
                depth_stencil: null,
                sampler: null,
                sampler_nearest: null,
                shader_library: null,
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
        pub fn ready(&self) -> bool { !self.pipeline_state.is_null() }

        /// Messages the C++ backend wrote to the context's debug log.
        pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

        fn error_text(error: Id) -> String {
            if error.is_null() {
                return "?".into();
            }
            // SAFETY: a live NSError (autoreleased, read inside the caller's pool).
            unsafe { objc::nsstring_to_string(msg_send!(error, sel(c"localizedDescription") => Id)) }
        }

        fn create_device_objects(&mut self) -> bool {
            self.destroy_device_objects(); // C++: each assignment releases the previous object
            let device = self.device;
            autoreleasepool(|| {
                // SAFETY (block): Metal object creation on the application's
                // device; every +1 object is either kept (released by
                // destroy_device_objects) or released here.
                unsafe {
                    let mut error: Id = core::ptr::null_mut();
                    let source = nsstring(SHADER_SOURCE);
                    let options = msg_send!(msg_send!(class(c"MTLCompileOptions"), sel(c"alloc") => Id), sel(c"init") => Id);
                    msg_send!(options, sel(c"setLanguageVersion:"), MTLLanguageVersion2_0; NSUInteger => ());
                    self.shader_library =
                        msg_send!(device, sel(c"newLibraryWithSource:options:error:"), source; Id, options; Id, &mut error; *mut Id => Id);
                    objc::release(options);
                    if self.shader_library.is_null() {
                        self.log.push(format!("metal: shader compilation failed: {}", Self::error_text(error)));
                        return false;
                    }
                    let vert_fn = msg_send!(self.shader_library, sel(c"newFunctionWithName:"), nsstring("vertex_main"); Id => Id);
                    let frag_fn = msg_send!(self.shader_library, sel(c"newFunctionWithName:"), nsstring("fragment_main"); Id => Id);
                    if vert_fn.is_null() || frag_fn.is_null() {
                        objc::release(vert_fn);
                        objc::release(frag_fn);
                        return false;
                    }

                    // The colour is read as four unnormalised bytes and divided in the shader
                    // (UChar4 pairs with `uchar4` in MSL; a normalised format would need float4).
                    let vtx_desc = msg_send!(class(c"MTLVertexDescriptor"), sel(c"vertexDescriptor") => Id);
                    let attrs = msg_send!(vtx_desc, sel(c"attributes") => Id);
                    for (i, format, offset) in [(0usize, MTLVertexFormatFloat2, offset_of!(DrawVert, pos)), (1, MTLVertexFormatFloat2, offset_of!(DrawVert, uv)),
                                                (2, MTLVertexFormatUChar4, offset_of!(DrawVert, col))]
                    {
                        let a = msg_send!(attrs, sel(c"objectAtIndexedSubscript:"), i; NSUInteger => Id);
                        msg_send!(a, sel(c"setFormat:"), format; NSUInteger => ());
                        msg_send!(a, sel(c"setOffset:"), offset; NSUInteger => ());
                        msg_send!(a, sel(c"setBufferIndex:"), 0; NSUInteger => ());
                    }
                    let layout = msg_send!(msg_send!(vtx_desc, sel(c"layouts") => Id), sel(c"objectAtIndexedSubscript:"), 0; NSUInteger => Id);
                    msg_send!(layout, sel(c"setStride:"), size_of::<DrawVert>(); NSUInteger => ());
                    msg_send!(layout, sel(c"setStepRate:"), 1; NSUInteger => ());
                    msg_send!(layout, sel(c"setStepFunction:"), MTLVertexStepFunctionPerVertex; NSUInteger => ());

                    let pso = msg_send!(msg_send!(class(c"MTLRenderPipelineDescriptor"), sel(c"alloc") => Id), sel(c"init") => Id);
                    msg_send!(pso, sel(c"setVertexFunction:"), vert_fn; Id => ());
                    msg_send!(pso, sel(c"setFragmentFunction:"), frag_fn; Id => ());
                    msg_send!(pso, sel(c"setVertexDescriptor:"), vtx_desc; Id => ());
                    msg_send!(pso, sel(c"setRasterSampleCount:"), self.sample_count.max(1) as NSUInteger; NSUInteger => ());
                    let ca = msg_send!(msg_send!(pso, sel(c"colorAttachments") => Id), sel(c"objectAtIndexedSubscript:"), 0; NSUInteger => Id);
                    msg_send!(ca, sel(c"setPixelFormat:"), self.pixel_format; NSUInteger => ());
                    msg_send!(ca, sel(c"setBlendingEnabled:"), YES; BOOL => ());
                    msg_send!(ca, sel(c"setRgbBlendOperation:"), MTLBlendOperationAdd; NSUInteger => ());
                    msg_send!(ca, sel(c"setAlphaBlendOperation:"), MTLBlendOperationAdd; NSUInteger => ());
                    msg_send!(ca, sel(c"setSourceRGBBlendFactor:"), MTLBlendFactorSourceAlpha; NSUInteger => ());
                    msg_send!(ca, sel(c"setSourceAlphaBlendFactor:"), MTLBlendFactorOne; NSUInteger => ());
                    msg_send!(ca, sel(c"setDestinationRGBBlendFactor:"), MTLBlendFactorOneMinusSourceAlpha; NSUInteger => ());
                    msg_send!(ca, sel(c"setDestinationAlphaBlendFactor:"), MTLBlendFactorOneMinusSourceAlpha; NSUInteger => ());
                    msg_send!(pso, sel(c"setDepthAttachmentPixelFormat:"), self.depth_pixel_format; NSUInteger => ());
                    msg_send!(pso, sel(c"setStencilAttachmentPixelFormat:"), self.stencil_pixel_format; NSUInteger => ());

                    self.pipeline_state = msg_send!(device, sel(c"newRenderPipelineStateWithDescriptor:error:"), pso; Id, &mut error; *mut Id => Id);
                    objc::release(pso);
                    objc::release(vert_fn);
                    objc::release(frag_fn);
                    if self.pipeline_state.is_null() {
                        self.log.push(format!("metal: pipeline creation failed: {}", Self::error_text(error)));
                        return false;
                    }

                    let ds_desc = msg_send!(msg_send!(class(c"MTLDepthStencilDescriptor"), sel(c"alloc") => Id), sel(c"init") => Id);
                    msg_send!(ds_desc, sel(c"setDepthCompareFunction:"), MTLCompareFunctionAlways; NSUInteger => ());
                    msg_send!(ds_desc, sel(c"setDepthWriteEnabled:"), NO; BOOL => ());
                    self.depth_stencil = msg_send!(device, sel(c"newDepthStencilStateWithDescriptor:"), ds_desc; Id => Id);
                    objc::release(ds_desc);

                    let samp = msg_send!(msg_send!(class(c"MTLSamplerDescriptor"), sel(c"alloc") => Id), sel(c"init") => Id);
                    msg_send!(samp, sel(c"setMinFilter:"), MTLSamplerMinMagFilterLinear; NSUInteger => ());
                    msg_send!(samp, sel(c"setMagFilter:"), MTLSamplerMinMagFilterLinear; NSUInteger => ());
                    msg_send!(samp, sel(c"setMipFilter:"), MTLSamplerMipFilterNotMipmapped; NSUInteger => ());
                    msg_send!(samp, sel(c"setSAddressMode:"), MTLSamplerAddressModeClampToEdge; NSUInteger => ());
                    msg_send!(samp, sel(c"setTAddressMode:"), MTLSamplerAddressModeClampToEdge; NSUInteger => ());
                    self.sampler = msg_send!(device, sel(c"newSamplerStateWithDescriptor:"), samp; Id => Id);
                    // DrawList::add_sampler_filter(Nearest)
                    msg_send!(samp, sel(c"setMinFilter:"), MTLSamplerMinMagFilterNearest; NSUInteger => ());
                    msg_send!(samp, sel(c"setMagFilter:"), MTLSamplerMinMagFilterNearest; NSUInteger => ());
                    self.sampler_nearest = msg_send!(device, sel(c"newSamplerStateWithDescriptor:"), samp; Id => Id);
                    objc::release(samp);

                    !self.depth_stencil.is_null() && !self.sampler.is_null() && !self.sampler_nearest.is_null()
                }
            })
        }

        fn destroy_device_objects(&mut self) {
            // SAFETY: our objects, each released once and cleared.
            unsafe {
                objc::clear(&mut self.pipeline_state);
                objc::clear(&mut self.depth_stencil);
                objc::clear(&mut self.sampler);
                objc::clear(&mut self.sampler_nearest);
                objc::clear(&mut self.shader_library);
            }
        }

        /// [`Renderer::render_draw_data`] that runs `blur` (the application's
        /// handler, C++ `set_blur_handler`) for each backdrop-blur command;
        /// without one, blur commands show their tint only.
        pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, blur: Option<&mut BlurHandler>) {
            if self.render_encoder.is_null() || self.pipeline_state.is_null() || self.frame_resources.is_empty() {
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
            let vtx_bytes = (self.vtx_scratch.len() * size_of::<DrawVert>()) as u64;
            let idx_bytes = (self.idx_scratch.len() * size_of::<DrawIdx>()) as u64;
            let device = self.device;
            let fr = &mut self.frame_resources[fi];
            // SAFETY (block): buffers of the application's device; the copies stay
            // within each buffer's length (checked against the byte counts).
            unsafe {
                if fr.vtx_buffer.is_null() || fr.vtx_size < vtx_bytes {
                    objc::clear(&mut fr.vtx_buffer); // a command buffer that uses it keeps its own reference
                    fr.vtx_size = vtx_bytes + vtx_bytes / 2 + 4096;
                    fr.vtx_buffer = msg_send!(device, sel(c"newBufferWithLength:options:"), fr.vtx_size as NSUInteger; NSUInteger,
                                              MTLResourceStorageModeShared; NSUInteger => Id);
                    if fr.vtx_buffer.is_null() {
                        fr.vtx_size = 0;
                        return;
                    }
                }
                if fr.idx_buffer.is_null() || fr.idx_size < idx_bytes {
                    objc::clear(&mut fr.idx_buffer);
                    fr.idx_size = idx_bytes + idx_bytes / 2 + 4096;
                    fr.idx_buffer = msg_send!(device, sel(c"newBufferWithLength:options:"), fr.idx_size as NSUInteger; NSUInteger,
                                              MTLResourceStorageModeShared; NSUInteger => Id);
                    if fr.idx_buffer.is_null() {
                        fr.idx_size = 0;
                        return;
                    }
                }
                let vdst = msg_send!(fr.vtx_buffer, sel(c"contents") => *mut c_void) as *mut u8;
                let idst = msg_send!(fr.idx_buffer, sel(c"contents") => *mut c_void) as *mut u8;
                core::ptr::copy_nonoverlapping(self.vtx_scratch.as_ptr() as *const u8, vdst, vtx_bytes as usize);
                core::ptr::copy_nonoverlapping(self.idx_scratch.as_ptr() as *const u8, idst, idx_bytes as usize);
            }
            let fr = self.frame_resources[fi];
            let textures = &self.textures;
            let mut enc = MetalEncoder {
                enc: self.render_encoder,
                s: &self.sels,
                pipeline: self.pipeline_state,
                depth_stencil: self.depth_stencil,
                sampler: self.sampler,
                sampler_nearest: self.sampler_nearest,
                vtx_buffer: fr.vtx_buffer,
                idx_buffer: fr.idx_buffer,
                proj: projection(dd),
                fb_w,
                fb_h,
                textures,
            };
            let slot_of = |id: u64| -> Option<usize> {
                (id != 0 && id <= textures.len() as u64 && textures[id as usize - 1].in_use).then(|| id as usize - 1)
            };
            encode_lists(dd, fb_w, fb_h, slot_of, &mut enc, blur);
        }
    }

    impl Renderer for RendererMetal {
        fn init(&mut self) -> bool {
            if self.device.is_null() {
                return false;
            }
            if !self.pipeline_state.is_null() {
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
            for fr in self.frame_resources.iter_mut() {
                // SAFETY: our buffers.
                unsafe {
                    objc::clear(&mut fr.vtx_buffer);
                    objc::clear(&mut fr.idx_buffer);
                }
            }
            self.frame_resources.clear();
            for t in self.textures.iter_mut() {
                // SAFETY: our textures.
                unsafe { objc::clear(&mut t.texture) };
            }
            self.textures.clear();
            self.free_slots.clear();
            self.render_encoder = core::ptr::null_mut();
            self.frame_index = 0;
        }

        fn new_frame(&mut self) {
            if self.pipeline_state.is_null() && !self.device.is_null() && !self.frame_resources.is_empty() {
                let _ = self.create_device_objects();
            }
            self.frame_index = self.frame_index.wrapping_add(1);
        }

        fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

        fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
            if self.device.is_null() || width == 0 || height == 0 || width > Self::MAX_TEXTURE_SIZE || height > Self::MAX_TEXTURE_SIZE
                || pixels.len() < width as usize * height as usize * 4
            {
                return TextureId::NONE;
            }
            if self.free_slots.is_empty() && self.textures.len() >= Self::MAX_TEXTURES as usize {
                return TextureId::NONE;
            }
            let device = self.device;
            let tex = autoreleasepool(|| {
                // SAFETY (block): texture creation on the application's device;
                // replaceRegion reads width * height * 4 bytes of `pixels`.
                unsafe {
                    let desc = msg_send!(class(c"MTLTextureDescriptor"), sel(c"texture2DDescriptorWithPixelFormat:width:height:mipmapped:"),
                                         MTLPixelFormatRGBA8Unorm; NSUInteger, width as NSUInteger; NSUInteger, height as NSUInteger; NSUInteger,
                                         NO; BOOL => Id);
                    msg_send!(desc, sel(c"setUsage:"), MTLTextureUsageShaderRead; NSUInteger => ());
                    #[cfg(any(target_os = "macos", target_abi = "macabi"))]
                    msg_send!(desc, sel(c"setStorageMode:"), MTLStorageModeManaged; NSUInteger => ()); // Shared textures do not exist on Intel Macs
                    #[cfg(not(any(target_os = "macos", target_abi = "macabi")))]
                    msg_send!(desc, sel(c"setStorageMode:"), MTLStorageModeShared; NSUInteger => ());
                    let tex = msg_send!(device, sel(c"newTextureWithDescriptor:"), desc; Id => Id);
                    if !tex.is_null() {
                        msg_send!(tex, sel(c"replaceRegion:mipmapLevel:withBytes:bytesPerRow:"), region_2d(0, 0, width as usize, height as usize);
                                  MTLRegion, 0; NSUInteger, pixels.as_ptr() as *const c_void; *const c_void, (width * 4) as NSUInteger; NSUInteger => ());
                    }
                    tex
                }
            });
            if tex.is_null() {
                return TextureId::NONE;
            }
            let entry = MetalTexture { texture: tex, in_use: true };
            let slot = if let Some(s) = self.free_slots.pop() {
                self.textures[s as usize] = entry;
                s
            } else {
                self.textures.push(entry);
                (self.textures.len() - 1) as u32
            };
            TextureId(u64::from(slot) + 1)
        }

        fn destroy_texture(&mut self, id: TextureId) {
            let raw = id.0;
            if raw == 0 || raw > self.textures.len() as u64 {
                return;
            }
            let tex = &mut self.textures[raw as usize - 1];
            if !tex.in_use {
                return;
            }
            // SAFETY: our texture (a command buffer that already uses it keeps its own reference).
            unsafe { objc::clear(&mut tex.texture) };
            tex.in_use = false;
            self.free_slots.push((raw - 1) as u32);
        }
    }

    impl Drop for RendererMetal {
        /// Releases what the renderer created (C++: ARC on destruction).
        fn drop(&mut self) { self.shutdown(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangui::draw::draw_list::DrawCmd;
    use vangui::{Color, DrawList, Rect, TextureId, Vec2};

    #[derive(Debug, PartialEq)]
    enum Call {
        Setup(bool),
        Sampler(bool),
        Scissor(usize, usize, usize, usize),
        Texture(usize),
        Draw(u32, usize, isize),
    }

    #[derive(Default)]
    struct Recorder(Vec<Call>);

    impl Encoder for Recorder {
        fn setup_state(&mut self, nearest: bool) { self.0.push(Call::Setup(nearest)); }
        fn set_sampler(&mut self, nearest: bool) { self.0.push(Call::Sampler(nearest)); }
        fn set_scissor(&mut self, x: usize, y: usize, w: usize, h: usize) { self.0.push(Call::Scissor(x, y, w, h)); }
        fn set_texture(&mut self, slot: usize) { self.0.push(Call::Texture(slot)); }
        fn draw(&mut self, n: u32, off: usize, base: isize) { self.0.push(Call::Draw(n, off, base)); }
    }

    fn noop_callback(_: &DrawCmd, _: usize) {}

    #[test]
    fn walk_clamps_binds_and_offsets_like_cpp() {
        let white = Color::rgba(255, 255, 255, 255);
        // List 1: a textured rect, a nearest-filter switch, a rect clipped
        // beyond the target, an unknown texture, a callback, a textured rect.
        let mut a = DrawList::new();
        a.push_texture(TextureId(1));
        a.add_rect_filled(Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0), white);
        a.add_sampler_filter(SamplerFilter::Nearest);
        a.push_clip_rect_with(Rect { min: Vec2::new(-50.0, -50.0), max: Vec2::new(500.0, 500.0) }, false);
        a.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(5.0, 5.0), white);
        a.pop_clip_rect();
        a.push_texture(TextureId(9));
        a.add_rect_filled(Vec2::new(30.0, 30.0), Vec2::new(40.0, 40.0), white);
        a.pop_texture();
        a.add_callback(noop_callback, 0);
        a.add_rect_filled(Vec2::new(50.0, 50.0), Vec2::new(60.0, 60.0), white);
        // List 2 starts linear again and continues the index / vertex numbering.
        let mut b = DrawList::new();
        b.push_texture(TextureId(1));
        b.add_rect_filled(Vec2::new(70.0, 70.0), Vec2::new(80.0, 80.0), white);
        let dd = DrawData {
            draw_lists: vec![&a, &b],
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos: Vec2::ZERO,
            display_size: Vec2::new(100.0, 100.0),
            framebuffer_scale: Vec2::new(2.0, 2.0),
        };
        let mut rec = Recorder::default();
        encode_lists(&dd, 200, 200, |id| (id == 1).then_some(0), &mut rec, None);
        let calls = rec.0;
        // First and last calls: state setup, full-target scissor.
        assert_eq!(calls.first(), Some(&Call::Setup(false)));
        assert_eq!(calls.last(), Some(&Call::Scissor(0, 0, 200, 200)));
        // The texture is bound once, again after the callback (which resets the
        // binding), and stays bound into list 2 (C++ keeps `bound` across lists).
        let binds = calls.iter().filter(|c| matches!(c, Call::Texture(_))).count();
        assert_eq!(binds, 2, "{calls:?}");
        // The sampler switch, then a setup with nearest after the callback, then linear for list 2.
        assert!(calls.contains(&Call::Sampler(true)));
        assert!(calls.contains(&Call::Setup(true)));
        let setups: Vec<&Call> = calls.iter().filter(|c| matches!(c, Call::Setup(_))).collect();
        assert_eq!(setups.last(), Some(&&Call::Setup(false)));
        // Every scissor lies inside the 200x200 target (the out-of-range clip is clamped).
        for c in &calls {
            if let Call::Scissor(x, y, w, h) = *c {
                assert!(x + w <= 200 && y + h <= 200, "{c:?}");
            }
        }
        // The unknown texture (id 9) draws nothing: 4 draws (two before it, one
        // after the callback, one in list 2).
        let draws: Vec<&Call> = calls.iter().filter(|c| matches!(c, Call::Draw(..))).collect();
        assert_eq!(draws.len(), 4, "{calls:?}");
        // List 2's draw starts after list 1's indices (bytes = indices * 4), base vertex 0.
        let b_cmd = b.commands().iter().find(|c| c.elem_count > 0).unwrap();
        assert_eq!(*draws[3], Call::Draw(b_cmd.elem_count, a.indices().len() * 4, 0));
    }

    #[test]
    fn projection_matches_the_cpp_matrix() {
        let ctx_lists: Vec<&DrawList> = Vec::new();
        let dd = DrawData {
            draw_lists: ctx_lists,
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos: Vec2::new(10.0, 20.0),
            display_size: Vec2::new(100.0, 50.0),
            framebuffer_scale: Vec2::new(1.0, 1.0),
        };
        let p = projection(&dd);
        assert_eq!(p[0][0], 2.0 / 100.0);
        assert_eq!(p[1][1], 2.0 / (20.0 - 70.0));
        assert_eq!(p[3][0], (110.0 + 10.0) / (10.0 - 110.0));
        assert_eq!(p[3][1], (20.0 + 70.0) / (70.0 - 20.0));
        assert_eq!(p[2][2], 1.0);
        assert_eq!(p[3][3], 1.0);
        assert!(SHADER_SOURCE.starts_with("\n#include <metal_stdlib>"));
        assert!(SHADER_SOURCE.contains("fragment float4 fragment_main"));
    }
}
