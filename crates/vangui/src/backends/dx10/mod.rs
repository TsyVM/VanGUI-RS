//! Direct3D 10 renderer backend (port of `backends/dx10/vg_renderer_dx10.vg`,
//! the 1.x `vangui_impl_dx10`). Implements [`vangui::platform::Renderer`].
//!
//! The application owns the `ID3D10Device` and its swap chain (as in 1.x):
//! `render_draw_data()` draws into the render target bound when it is called
//! and restores all pipeline state it touches. The application presents.
//!
//! ```ignore
//! let mut renderer = RendererDx10::default();
//! renderer.set_device(d3d10_device);        // AddRef'd, released in shutdown()
//! renderer.init();
//! // per frame: bind + clear your target, then
//! renderer.render_draw_data(&ctx.draw_data());
//! // present
//! ```
//!
//! Extras over 1.x: framebuffer scale, backdrop blur ([`blur::BlurDx10`],
//! same shaders as Direct3D 11 at feature level 10.0), sampler-filter
//! commands, unknown texture ids skipped, multi-viewport swap chains.

pub mod blur;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use core::ffi::c_void;

use vangui::core::viewport::{Viewport, ViewportFlags};
use vangui::draw::draw_list::{DrawCallback, DrawList, SamplerFilter};
use vangui::platform::Renderer;
use vangui::{Context, DrawData, DrawIdx, DrawVert, TextureId, Vec2};

use crate::com_call;
use crate::backends::sys::d3d::compile;
use crate::backends::sys::d3d10::*;
use crate::backends::sys::dxgi::*;
use crate::backends::sys::win32::HWND;
use crate::backends::sys::{release, succeeded, vtbl, VoidPtr, GUID, HRESULT};

use blur::BlurDx10;

const SHADERS: &str = r#"
cbuffer VgConstants : register(b0) { float4x4 projection; };
struct VSInput { float2 pos : POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };
struct PSInput { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; float4 col : COLOR0; };
PSInput VSMain(VSInput input) {
    PSInput o;
    o.pos = mul(projection, float4(input.pos, 0.0f, 1.0f));
    o.uv  = input.uv;
    o.col = input.col;
    return o;
}
Texture2D    tex0  : register(t0);
SamplerState samp0 : register(s0);
float4 PSMain(PSInput input) : SV_TARGET { return input.col * tex0.Sample(samp0, input.uv); }
"#;

/// Everything render_draw_data() changes, captured and put back (1.x BACKUP_DX10_STATE).
struct Backup {
    scissor_count: u32,
    viewport_count: u32,
    scissors: [D3D10_RECT; D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
    viewports: [D3D10_VIEWPORT; D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
    rs: VoidPtr,
    blend: VoidPtr,
    blend_factor: [f32; 4],
    sample_mask: u32,
    depth: VoidPtr,
    stencil_ref: u32,
    ps_srv: VoidPtr,
    ps_sampler: VoidPtr,
    ps: VoidPtr,
    vs: VoidPtr,
    gs: VoidPtr,
    vs_cb: VoidPtr,
    ps_cb: VoidPtr,
    topology: u32,
    ib: VoidPtr,
    ib_format: u32,
    ib_offset: u32,
    vb: VoidPtr,
    vb_stride: u32,
    vb_offset: u32,
    layout: VoidPtr,
    rtv: VoidPtr,
    dsv: VoidPtr,
}

impl Backup {
    fn capture(d: Device) -> Backup {
        let n = core::ptr::null_mut();
        let mut b = Backup {
            scissor_count: D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE as u32,
            viewport_count: D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE as u32,
            scissors: [D3D10_RECT::default(); D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
            viewports: [D3D10_VIEWPORT::default(); D3D10_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE],
            rs: n,
            blend: n,
            blend_factor: [0.0; 4],
            sample_mask: 0,
            depth: n,
            stencil_ref: 0,
            ps_srv: n,
            ps_sampler: n,
            ps: n,
            vs: n,
            gs: n,
            vs_cb: n,
            ps_cb: n,
            topology: 0,
            ib: n,
            ib_format: 0,
            ib_offset: 0,
            vb: n,
            vb_stride: 0,
            vb_offset: 0,
            layout: n,
            rtv: n,
            dsv: n,
        };
        // SAFETY: getters on a live device; references released in restore().
        unsafe {
            d.rs_get_scissor_rects(&mut b.scissor_count, b.scissors.as_mut_ptr());
            d.rs_get_viewports(&mut b.viewport_count, b.viewports.as_mut_ptr());
            d.rs_get_state(&mut b.rs);
            d.om_get_blend_state(&mut b.blend, &mut b.blend_factor, &mut b.sample_mask);
            d.om_get_depth_stencil_state(&mut b.depth, &mut b.stencil_ref);
            d.ps_get_shader_resources(0, &mut b.ps_srv);
            d.ps_get_samplers(0, &mut b.ps_sampler);
            d.ps_get_shader(&mut b.ps);
            d.vs_get_shader(&mut b.vs);
            d.gs_get_shader(&mut b.gs);
            d.vs_get_constant_buffers(0, &mut b.vs_cb);
            d.ps_get_constant_buffers(0, &mut b.ps_cb);
            d.ia_get_primitive_topology(&mut b.topology);
            d.ia_get_index_buffer(&mut b.ib, &mut b.ib_format, &mut b.ib_offset);
            d.ia_get_vertex_buffers(0, &mut b.vb, &mut b.vb_stride, &mut b.vb_offset);
            d.ia_get_input_layout(&mut b.layout);
            d.om_get_render_targets(&mut b.rtv, &mut b.dsv);
        }
        b
    }

    fn restore(mut self, d: Device) {
        // SAFETY: setters on a live device with the captured references, then released.
        unsafe {
            d.rs_set_scissor_rects(&self.scissors[..self.scissor_count as usize]);
            d.rs_set_viewports(&self.viewports[..self.viewport_count as usize]);
            d.rs_set_state(self.rs);
            d.om_set_blend_state(self.blend, &self.blend_factor, self.sample_mask);
            d.om_set_depth_stencil_state(self.depth, self.stencil_ref);
            d.ps_set_shader_resources(0, &[self.ps_srv]);
            d.ps_set_samplers(0, &[self.ps_sampler]);
            d.ps_set_shader(self.ps);
            d.vs_set_shader(self.vs);
            d.gs_set_shader(self.gs);
            d.vs_set_constant_buffers(0, &[self.vs_cb]);
            d.ps_set_constant_buffers(0, &[self.ps_cb]);
            d.ia_set_primitive_topology(self.topology);
            d.ia_set_index_buffer(self.ib, self.ib_format, self.ib_offset);
            d.ia_set_vertex_buffers(0, &[self.vb], &[self.vb_stride], &[self.vb_offset]);
            d.ia_set_input_layout(self.layout);
            d.om_set_render_targets(&[self.rtv], self.dsv);
            for p in [&mut self.rs, &mut self.blend, &mut self.depth, &mut self.ps_srv, &mut self.ps_sampler, &mut self.ps, &mut self.vs,
                      &mut self.gs, &mut self.vs_cb, &mut self.ps_cb, &mut self.ib, &mut self.vb, &mut self.layout, &mut self.rtv,
                      &mut self.dsv] {
                release(p);
            }
        }
    }
}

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

pub(crate) struct Core {
    pending_device: VoidPtr,
    device: VoidPtr,
    vb: VoidPtr,
    ib: VoidPtr,
    vb_size: u32,
    ib_size: u32,
    vs: VoidPtr,
    ps: VoidPtr,
    layout: VoidPtr,
    cb: VoidPtr,
    blend: VoidPtr,
    raster: VoidPtr,
    depth: VoidPtr,
    sampler_linear: VoidPtr,
    sampler_nearest: VoidPtr,
    filter: SamplerFilter,
    blur: BlurDx10,
    blur_enabled: bool,
    blurs_drawn: u64,
    next_id: u64,
    last_lookup: Cell<usize>,
    textures: Vec<(u64, VoidPtr)>,
    log: Vec<String>,
}

impl Core {
    fn new() -> Core {
        let n = core::ptr::null_mut();
        Core {
            pending_device: n,
            device: n,
            vb: n,
            ib: n,
            vb_size: 0,
            ib_size: 0,
            vs: n,
            ps: n,
            layout: n,
            cb: n,
            blend: n,
            raster: n,
            depth: n,
            sampler_linear: n,
            sampler_nearest: n,
            filter: SamplerFilter::Linear,
            blur: BlurDx10::default(),
            blur_enabled: true,
            blurs_drawn: 0,
            next_id: 1,
            last_lookup: Cell::new(0),
            textures: Vec::new(),
            log: Vec::new(),
        }
    }

    fn dev(&self) -> Device { Device(self.device) }

    fn init(&mut self) -> bool {
        if !self.device.is_null() {
            return true;
        }
        if self.pending_device.is_null() {
            self.log.push("dx10: set_device() before init()".into());
            return false;
        }
        self.device = self.pending_device;
        // SAFETY: application-owned live device; we keep one reference.
        unsafe { com_call!(self.device, vtbl::iunknown::ADD_REF, fn() -> u32) };
        if !self.create_device_objects() {
            self.shutdown();
            return false;
        }
        true
    }

    fn shutdown(&mut self) {
        if self.device.is_null() {
            return;
        }
        self.invalidate_device_objects();
        // SAFETY: owned references.
        unsafe {
            for (_, srv) in self.textures.iter_mut() {
                release(srv);
            }
            self.textures.clear();
            release(&mut self.device);
        }
        self.pending_device = core::ptr::null_mut();
    }

    fn create_device_objects(&mut self) -> bool {
        if self.device.is_null() {
            return false;
        }
        if !self.vs.is_null() {
            return true;
        }
        let dev = self.dev();
        let mut ok;
        // SAFETY (block): creation calls on a live device.
        unsafe {
            let vs_blob = compile(SHADERS, "vg_dx10", "VSMain", "vs_4_0");
            let ps_blob = compile(SHADERS, "vg_dx10", "PSMain", "ps_4_0");
            match (&vs_blob, &ps_blob) {
                (Ok(vsb), Ok(psb)) => {
                    ok = succeeded(dev.create_vertex_shader(vsb.bytes(), &mut self.vs))
                        && succeeded(dev.create_pixel_shader(psb.bytes(), &mut self.ps));
                    if ok {
                        let (pos, tex, col) = (crate::backends::sys::cstr("POSITION"), crate::backends::sys::cstr("TEXCOORD"), crate::backends::sys::cstr("COLOR"));
                        let layout = [
                            D3D10_INPUT_ELEMENT_DESC { SemanticName: pos.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R32G32_FLOAT,
                                                       InputSlot: 0, AlignedByteOffset: 0, InputSlotClass: D3D10_INPUT_PER_VERTEX_DATA,
                                                       InstanceDataStepRate: 0 },
                            D3D10_INPUT_ELEMENT_DESC { SemanticName: tex.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R32G32_FLOAT,
                                                       InputSlot: 0, AlignedByteOffset: 8, InputSlotClass: D3D10_INPUT_PER_VERTEX_DATA,
                                                       InstanceDataStepRate: 0 },
                            D3D10_INPUT_ELEMENT_DESC { SemanticName: col.as_ptr(), SemanticIndex: 0, Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                                                       InputSlot: 0, AlignedByteOffset: 16, InputSlotClass: D3D10_INPUT_PER_VERTEX_DATA,
                                                       InstanceDataStepRate: 0 },
                        ];
                        ok = succeeded(dev.create_input_layout(&layout, vsb.bytes(), &mut self.layout));
                    }
                }
                _ => {
                    for e in [vs_blob.err(), ps_blob.err()].into_iter().flatten() {
                        self.log.push(format!("dx10: {e}"));
                    }
                    ok = false;
                }
            }
            let cbd = D3D10_BUFFER_DESC { ByteWidth: 64, Usage: D3D10_USAGE_DYNAMIC, BindFlags: D3D10_BIND_CONSTANT_BUFFER,
                                          CPUAccessFlags: D3D10_CPU_ACCESS_WRITE, MiscFlags: 0 };
            ok = ok && succeeded(dev.create_buffer(&cbd, &mut self.cb));
            let mut bd = D3D10_BLEND_DESC {
                SrcBlend: D3D10_BLEND_SRC_ALPHA,
                DestBlend: D3D10_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D10_BLEND_OP_ADD,
                SrcBlendAlpha: D3D10_BLEND_ONE,
                DestBlendAlpha: D3D10_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D10_BLEND_OP_ADD,
                ..Default::default()
            };
            bd.BlendEnable[0] = 1;
            bd.RenderTargetWriteMask[0] = D3D10_COLOR_WRITE_ENABLE_ALL;
            ok = ok && succeeded(dev.create_blend_state(&bd, &mut self.blend));
            let rd = D3D10_RASTERIZER_DESC { FillMode: D3D10_FILL_SOLID, CullMode: D3D10_CULL_NONE, ScissorEnable: 1, DepthClipEnable: 1,
                                             ..Default::default() };
            ok = ok && succeeded(dev.create_rasterizer_state(&rd, &mut self.raster));
            let face = D3D10_DEPTH_STENCILOP_DESC { StencilFailOp: D3D10_STENCIL_OP_KEEP, StencilDepthFailOp: D3D10_STENCIL_OP_KEEP,
                                                    StencilPassOp: D3D10_STENCIL_OP_KEEP, StencilFunc: D3D10_COMPARISON_ALWAYS };
            let dsd = D3D10_DEPTH_STENCIL_DESC { DepthEnable: 0, DepthWriteMask: D3D10_DEPTH_WRITE_MASK_ALL, DepthFunc: D3D10_COMPARISON_ALWAYS,
                                                 StencilEnable: 0, FrontFace: face, BackFace: face, ..Default::default() };
            ok = ok && succeeded(dev.create_depth_stencil_state(&dsd, &mut self.depth));
            let mut sd = D3D10_SAMPLER_DESC {
                Filter: D3D10_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D10_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D10_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D10_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D10_COMPARISON_ALWAYS,
                ..Default::default()
            };
            ok = ok && succeeded(dev.create_sampler_state(&sd, &mut self.sampler_linear));
            sd.Filter = D3D10_FILTER_MIN_MAG_MIP_POINT;
            ok = ok && succeeded(dev.create_sampler_state(&sd, &mut self.sampler_nearest));
        }
        if !ok {
            self.log.push("dx10: failed to create device objects".into());
            self.invalidate_device_objects();
            return false;
        }
        if !self.blur.init(self.device) {
            self.log.push("dx10: backdrop blur unavailable (panels show their tint only)".into());
        }
        true
    }

    fn invalidate_device_objects(&mut self) {
        self.blur.shutdown();
        // SAFETY: owned references (or null).
        unsafe {
            for p in [&mut self.vb, &mut self.ib, &mut self.sampler_linear, &mut self.sampler_nearest, &mut self.depth, &mut self.raster,
                      &mut self.blend, &mut self.cb, &mut self.layout, &mut self.ps, &mut self.vs] {
                release(p);
            }
        }
        self.vb_size = 0;
        self.ib_size = 0;
    }

    fn ensure_buffers(&mut self, vtx: u32, idx: u32) -> bool {
        let dev = self.dev();
        // SAFETY: creation on a live device.
        unsafe {
            if self.vb.is_null() || self.vb_size < vtx {
                release(&mut self.vb);
                let d = D3D10_BUFFER_DESC { ByteWidth: (vtx + 5000) * core::mem::size_of::<DrawVert>() as u32, Usage: D3D10_USAGE_DYNAMIC,
                                            BindFlags: D3D10_BIND_VERTEX_BUFFER, CPUAccessFlags: D3D10_CPU_ACCESS_WRITE, MiscFlags: 0 };
                if !succeeded(dev.create_buffer(&d, &mut self.vb)) || self.vb.is_null() {
                    self.vb = core::ptr::null_mut();
                    self.vb_size = 0;
                    return false;
                }
                self.vb_size = vtx + 5000;
            }
            if self.ib.is_null() || self.ib_size < idx {
                release(&mut self.ib);
                let d = D3D10_BUFFER_DESC { ByteWidth: (idx + 10000) * core::mem::size_of::<DrawIdx>() as u32, Usage: D3D10_USAGE_DYNAMIC,
                                            BindFlags: D3D10_BIND_INDEX_BUFFER, CPUAccessFlags: D3D10_CPU_ACCESS_WRITE, MiscFlags: 0 };
                if !succeeded(dev.create_buffer(&d, &mut self.ib)) || self.ib.is_null() {
                    self.ib = core::ptr::null_mut();
                    self.ib_size = 0;
                    return false;
                }
                self.ib_size = idx + 10000;
            }
        }
        true
    }

    fn setup_render_state(&self, fb_w: f32, fb_h: f32) {
        let d = self.dev();
        // SAFETY: setters on a live device with our objects.
        unsafe {
            let vp = D3D10_VIEWPORT { Width: fb_w as u32, Height: fb_h as u32, MaxDepth: 1.0, ..Default::default() };
            d.rs_set_viewports(&[vp]);
            d.ia_set_input_layout(self.layout);
            d.ia_set_vertex_buffers(0, &[self.vb], &[core::mem::size_of::<DrawVert>() as u32], &[0]);
            let fmt = if core::mem::size_of::<DrawIdx>() == 2 { DXGI_FORMAT_R16_UINT } else { DXGI_FORMAT_R32_UINT };
            d.ia_set_index_buffer(self.ib, fmt, 0);
            d.ia_set_primitive_topology(D3D10_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            d.vs_set_shader(self.vs);
            d.vs_set_constant_buffers(0, &[self.cb]);
            d.ps_set_shader(self.ps);
            d.ps_set_samplers(0, &[self.sampler_linear]);
            d.gs_set_shader(core::ptr::null_mut());
            d.om_set_blend_state(self.blend, &[0.0; 4], 0xffff_ffff);
            d.om_set_depth_stencil_state(self.depth, 0);
            d.rs_set_state(self.raster);
        }
    }

    fn set_filter(&mut self, f: SamplerFilter) {
        self.filter = f;
        let s = if f == SamplerFilter::Nearest { self.sampler_nearest } else { self.sampler_linear };
        // SAFETY: live device and sampler.
        unsafe { self.dev().ps_set_samplers(0, &[s]) };
    }

    fn lookup(&self, id: TextureId) -> VoidPtr {
        let key = id.0;
        if key == 0 {
            return core::ptr::null_mut();
        }
        let last = self.last_lookup.get();
        if last < self.textures.len() && self.textures[last].0 == key {
            return self.textures[last].1;
        }
        for (i, t) in self.textures.iter().enumerate() {
            if t.0 == key {
                self.last_lookup.set(i);
                return t.1;
            }
        }
        core::ptr::null_mut()
    }

    fn render_draw_data(&mut self, dd: &DrawData<'_>) {
        if self.device.is_null() || self.vs.is_null() {
            return;
        }
        let fb_w = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }
        let total_vtx: usize = dd.draw_lists.iter().map(|l| l.vertices().len()).sum();
        let total_idx: usize = dd.draw_lists.iter().map(|l| l.indices().len()).sum();
        if total_vtx == 0 || total_idx == 0 || total_vtx > 0x7FF_FFFF || total_idx > 0x7FF_FFFF {
            return;
        }
        if !self.ensure_buffers(total_vtx as u32, total_idx as u32) {
            return;
        }
        let mut vp: VoidPtr = core::ptr::null_mut();
        let mut ip: VoidPtr = core::ptr::null_mut();
        // SAFETY: dynamic buffers sized for the totals.
        unsafe {
            if !succeeded(buffer_map(self.vb, D3D10_MAP_WRITE_DISCARD, &mut vp)) || vp.is_null() {
                return;
            }
            if !succeeded(buffer_map(self.ib, D3D10_MAP_WRITE_DISCARD, &mut ip)) || ip.is_null() {
                buffer_unmap(self.vb);
                return;
            }
            let mut vd = vp as *mut DrawVert;
            let mut id = ip as *mut DrawIdx;
            for list in &dd.draw_lists {
                let (v, i) = (list.vertices(), list.indices());
                core::ptr::copy_nonoverlapping(v.as_ptr(), vd, v.len());
                core::ptr::copy_nonoverlapping(i.as_ptr(), id, i.len());
                vd = vd.add(v.len());
                id = id.add(i.len());
            }
            buffer_unmap(self.vb);
            buffer_unmap(self.ib);
            // Projection over the display rect (no half-texel offset in Direct3D 10).
            let mut cp: VoidPtr = core::ptr::null_mut();
            if succeeded(buffer_map(self.cb, D3D10_MAP_WRITE_DISCARD, &mut cp)) && !cp.is_null() {
                let mvp = crate::backends::dx11::ortho_projection(dd.display_pos, dd.display_size);
                core::ptr::copy_nonoverlapping(mvp.as_ptr() as *const u8, cp as *mut u8, 64);
                buffer_unmap(self.cb);
            }
        }
        let backup = Backup::capture(self.dev());
        self.setup_render_state(fb_w, fb_h);
        let (off, sc) = (dd.display_pos, dd.framebuffer_scale);
        let (mut global_vtx, mut global_idx) = (0u32, 0u32);
        for list in &dd.draw_lists {
            let nv = list.vertices().len() as u32;
            let ni = list.indices().len() as u32;
            self.set_filter(SamplerFilter::Linear);
            for cmd in list.commands() {
                if let Some(filter) = DrawList::sampler_command(cmd) {
                    self.set_filter(filter);
                    continue;
                }
                if DrawList::is_blur_command(cmd) {
                    if let Some(req) = list.blur_request(cmd) {
                        if self.blur_enabled && self.blur.ready() && self.blur.apply(req, dd) {
                            self.blurs_drawn += 1;
                            self.setup_render_state(fb_w, fb_h);
                            let f = self.filter;
                            self.set_filter(f);
                        }
                    }
                    continue;
                }
                if let Some(DrawCallback::User(u)) = cmd.callback {
                    (u.func)(cmd, u.user_data);
                    self.setup_render_state(fb_w, fb_h);
                    let f = self.filter;
                    self.set_filter(f);
                    continue;
                }
                if cmd.elem_count == 0 || cmd.idx_offset as u64 + cmd.elem_count as u64 > ni as u64 || cmd.vtx_offset >= nv {
                    continue;
                }
                let x0 = ((cmd.clip_rect.min.x - off.x) * sc.x).clamp(0.0, fb_w);
                let y0 = ((cmd.clip_rect.min.y - off.y) * sc.y).clamp(0.0, fb_h);
                let x1 = ((cmd.clip_rect.max.x - off.x) * sc.x).clamp(0.0, fb_w);
                let y1 = ((cmd.clip_rect.max.y - off.y) * sc.y).clamp(0.0, fb_h);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let r = D3D10_RECT { left: x0 as i32, top: y0 as i32, right: x1 as i32, bottom: y1 as i32 };
                let d = self.dev();
                // SAFETY: live device.
                unsafe { d.rs_set_scissor_rects(&[r]) };
                let srv = self.lookup(cmd.texture_id);
                if srv.is_null() {
                    continue;
                }
                // SAFETY: live device; indices inside the uploaded buffers.
                unsafe {
                    d.ps_set_shader_resources(0, &[srv]);
                    d.draw_indexed(cmd.elem_count, global_idx + cmd.idx_offset, (global_vtx + cmd.vtx_offset) as i32);
                }
            }
            global_vtx += nv;
            global_idx += ni;
        }
        backup.restore(self.dev());
    }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || width == 0 || height == 0 || width > D3D10_REQ_TEXTURE2D_U_OR_V_DIMENSION
            || height > D3D10_REQ_TEXTURE2D_U_OR_V_DIMENSION || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        let desc = D3D10_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D10_USAGE_DEFAULT,
            BindFlags: D3D10_BIND_SHADER_RESOURCE,
            ..Default::default()
        };
        let init = D3D10_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const c_void, SysMemPitch: width * 4, SysMemSlicePitch: 0 };
        let mut tex: VoidPtr = core::ptr::null_mut();
        let mut srv: VoidPtr = core::ptr::null_mut();
        // SAFETY: creation on a live device; pixel buffer checked above.
        unsafe {
            if !succeeded(self.dev().create_texture_2d(&desc, Some(&init), &mut tex)) || tex.is_null() {
                return TextureId::NONE;
            }
            let mut sd = D3D10_SHADER_RESOURCE_VIEW_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ViewDimension: D3D10_SRV_DIMENSION_TEXTURE2D,
                                                           u: [0; 4] };
            sd.u[1] = 1;
            let hr = self.dev().create_shader_resource_view(tex, Some(&sd), &mut srv);
            release(&mut tex);
            if !succeeded(hr) || srv.is_null() {
                return TextureId::NONE;
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.textures.push((id, srv));
        TextureId(id)
    }

    fn destroy_texture(&mut self, tex_id: TextureId) {
        if let Some(i) = self.textures.iter().position(|e| e.0 == tex_id.0) {
            let (_, mut srv) = self.textures.remove(i);
            // SAFETY: owned reference.
            unsafe { release(&mut srv) };
        }
    }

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
        // SAFETY: COM calls on live objects; intermediates released.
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

    fn create_viewport_rtv(&self, d: &mut ViewportData) -> bool {
        let mut back: VoidPtr = core::ptr::null_mut();
        // SAFETY: live swap chain; buffer reference released.
        unsafe {
            if d.swap.is_null()
                || !succeeded(com_call!(d.swap, vtbl::idxgiswapchain::GET_BUFFER, fn(u32, *const GUID, *mut VoidPtr) -> HRESULT, 0,
                                        &vtbl::id3d10texture2d::IID, &mut back))
                || back.is_null()
            {
                return false;
            }
            let hr = self.dev().create_render_target_view(back, &mut d.rtv);
            release(&mut back);
            if !succeeded(hr) {
                d.rtv = core::ptr::null_mut();
                return false;
            }
        }
        true
    }

    fn vp_set_size(&mut self, vp: &mut Viewport, size: Vec2) {
        let Some(mut d) = vp.renderer_user_data.take() else { return };
        if let Some(vd) = d.downcast_mut::<ViewportData>() {
            if !vd.swap.is_null() {
                // SAFETY: live swap chain; the old view is released first.
                unsafe {
                    release(&mut vd.rtv);
                    if succeeded(com_call!(vd.swap, vtbl::idxgiswapchain::RESIZE_BUFFERS, fn(u32, u32, u32, u32, u32) -> HRESULT, 0,
                                           size.x.max(1.0) as u32, size.y.max(1.0) as u32, DXGI_FORMAT_UNKNOWN, 0))
                    {
                        self.create_viewport_rtv(vd);
                    }
                }
            }
        }
        vp.renderer_user_data = Some(d);
    }

    fn vp_render(&mut self, vp: &Viewport, dd: &DrawData<'_>) {
        let Some(d) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) else { return };
        if d.rtv.is_null() || self.device.is_null() {
            return;
        }
        let dev = self.dev();
        let (mut last_rtv, mut last_dsv): (VoidPtr, VoidPtr) = (core::ptr::null_mut(), core::ptr::null_mut());
        // SAFETY: live device; references released.
        unsafe {
            dev.om_get_render_targets(&mut last_rtv, &mut last_dsv);
            dev.om_set_render_targets(&[d.rtv], core::ptr::null_mut());
            if !vp.flags.has(ViewportFlags::NO_RENDERER_CLEAR) {
                dev.clear_render_target_view(d.rtv, &[0.0, 0.0, 0.0, 1.0]);
            }
        }
        self.render_draw_data(dd);
        // SAFETY: as above.
        unsafe {
            dev.om_set_render_targets(&[last_rtv], last_dsv);
            release(&mut last_rtv);
            release(&mut last_dsv);
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) { self.shutdown(); }
}

/// Marker stored in `PlatformIO::renderer_user_data` by
/// [`RendererDx10::install_viewport_callbacks`].
pub struct Dx10ViewportMarker(pub usize);

/// The Direct3D 10 implementation of [`Renderer`] (`VgRendererDX10`).
pub struct RendererDx10 {
    core: Rc<RefCell<Core>>,
}

impl Default for RendererDx10 {
    fn default() -> Self { RendererDx10 { core: Rc::new(RefCell::new(Core::new())) } }
}

impl RendererDx10 {
    /// The application's device (a borrowed `ID3D10Device*`); AddRef'd by `init()`, released by `shutdown()`.
    pub fn set_device(&mut self, device: VoidPtr) { self.core.borrow_mut().pending_device = device; }

    /// Creates the shaders, buffers and states (1.x CreateDeviceObjects).
    pub fn create_device_objects(&mut self) -> bool { self.core.borrow_mut().create_device_objects() }
    /// Releases them (1.x InvalidateDeviceObjects; e.g. before a device reset).
    pub fn invalidate_device_objects(&mut self) { self.core.borrow_mut().invalidate_device_objects(); }

    pub fn set_blur_enabled(&mut self, on: bool) { self.core.borrow_mut().blur_enabled = on; }
    pub fn blur_supported(&self) -> bool { self.core.borrow().blur.ready() }
    pub fn blurs_drawn(&self) -> u64 { self.core.borrow().blurs_drawn }
    pub fn texture_count(&self) -> usize { self.core.borrow().textures.len() }
    pub fn device(&self) -> VoidPtr { self.core.borrow().device }
    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.core.borrow_mut().log) }

    /// Pair with the Win32 platform's `install_viewport_callbacks()`.
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.core.borrow().device.is_null() {
            return;
        }
        let io = ctx.platform_io_mut();
        io.renderer_user_data = Some(Box::new(Dx10ViewportMarker(Rc::as_ptr(&self.core) as usize)));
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
                    // SAFETY: live swap chain.
                    unsafe { com_call!(d.swap, vtbl::idxgiswapchain::PRESENT, fn(u32, u32) -> HRESULT, 0, 0) };
                }
            }
        }));
    }

    /// Releases the viewport swap chains and removes the callbacks.
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().renderer_user_data.as_ref().and_then(|d| d.downcast_ref::<Dx10ViewportMarker>())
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

impl Renderer for RendererDx10 {
    fn init(&mut self) -> bool { self.core.borrow_mut().init() }
    fn shutdown(&mut self) { self.core.borrow_mut().shutdown(); }
    /// Re-creates the device objects after `invalidate_device_objects()`.
    fn new_frame(&mut self) {
        let mut c = self.core.borrow_mut();
        if !c.device.is_null() && c.vs.is_null() {
            let _ = c.create_device_objects();
        }
    }
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.core.borrow_mut().render_draw_data(draw_data); }
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId { self.core.borrow_mut().create_texture(width, height, rgba) }
    fn destroy_texture(&mut self, id: TextureId) { self.core.borrow_mut().destroy_texture(id); }
}
