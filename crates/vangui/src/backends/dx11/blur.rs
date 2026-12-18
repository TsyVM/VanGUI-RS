//! Direct3D 11 backdrop blur (port of `backends/dx11/vg_blur_dx11.h`, the 1.x
//! `vangui_impl_dx11_blur`). [`super::RendererDx11`] owns one and runs it for
//! every blur command; an application with its own D3D11 renderer can use it
//! directly:
//!
//! ```ignore
//! let mut blur = BlurDx11::default();
//! blur.init(device);
//! // in the draw loop:
//! if DrawList::is_blur_command(cmd) {
//!     if let Some(req) = list.blur_request(cmd) { blur.apply(context, req, &draw_data); }
//! }
//! // then restore your own pipeline state.
//! ```
//!
//! `apply()` copies the region behind the panel out of the bound render target
//! (resolving MSAA first), downsamples, blurs horizontally and vertically into
//! RGBA16F targets and composites back through a rounded-rect mask. It leaves
//! its own shaders / state bound but restores the render target it found.

use vangui::draw::blur::{self, MAX_TAPS};
use vangui::{BlurRequest, DrawData};

use crate::backends::sys::d3d::compile;
use crate::backends::sys::d3d11::*;
use crate::backends::sys::dxgi::*;
use crate::backends::sys::{release, succeeded, vtbl, VoidPtr};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Params {
    /// xy: one texel along the pass (uv); zw: down-pass tap offset (uv).
    step: [f32; 4],
    /// xy: output uv → source uv; zw: largest source uv to sample.
    scale: [f32; 4],
    /// Panel, framebuffer px (x0, y0, x1, y1).
    rect: [f32; 4],
    /// Copied region's origin (framebuffer px); zw: framebuffer px → blurred uv.
    region: [f32; 4],
    /// x: rounding px, y: saturation, z: taps.
    misc: [f32; 4],
    /// x: offset (texels), y: weight.
    taps: [[f32; 4]; MAX_TAPS],
}

pub(crate) const SHADERS: &str = r#"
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
    float4 g_Taps[12];
};
float4 Fetch(float2 uv) { return tex0.Sample(samp0, min(uv, g_Scale.zw)); }
float4 PSDown(VSOut i) : SV_TARGET {
    float2 uv = i.uv * g_Scale.xy, d = g_Step.zw;
    return 0.25 * (Fetch(uv + float2(-d.x, -d.y)) + Fetch(uv + float2(d.x, -d.y)) +
                   Fetch(uv + float2(-d.x,  d.y)) + Fetch(uv + float2(d.x,  d.y)));
}
float4 PSBlur(VSOut i) : SV_TARGET {
    float2 uv = i.uv * g_Scale.xy;
    float4 c = Fetch(uv) * g_Taps[0].y;
    int n = (int)g_Misc.z;
    [unroll] for (int k = 1; k < 12; ++k) {
        if (k < n) {
            float2 o = g_Step.xy * g_Taps[k].x;
            c += (Fetch(uv + o) + Fetch(uv - o)) * g_Taps[k].y;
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

struct Target {
    tex: VoidPtr,
    srv: VoidPtr,
    rtv: VoidPtr,
    w: i32,
    h: i32,
    format: DXGI_FORMAT,
}

impl Target {
    fn release(&mut self) {
        // SAFETY: owned references (or null).
        unsafe {
            release(&mut self.rtv);
            release(&mut self.srv);
            release(&mut self.tex);
        }
        self.w = 0;
        self.h = 0;
        self.format = DXGI_FORMAT_UNKNOWN;
    }
}

impl Default for Target {
    fn default() -> Self {
        Target { tex: core::ptr::null_mut(), srv: core::ptr::null_mut(), rtv: core::ptr::null_mut(), w: 0, h: 0, format: 0 }
    }
}

/// Typeless back buffers are viewed through the RTV's typed format.
fn typed_format(resource: DXGI_FORMAT, view: DXGI_FORMAT) -> DXGI_FORMAT { if view != DXGI_FORMAT_UNKNOWN { view } else { resource } }

/// Backdrop blur for a D3D11 device (`VgBlurDX11`).
pub struct BlurDx11 {
    device: VoidPtr,
    vs: VoidPtr,
    ps_down: VoidPtr,
    ps_blur: VoidPtr,
    ps_composite: VoidPtr,
    cb: VoidPtr,
    sampler: VoidPtr,
    blend_opaque: VoidPtr,
    blend_over: VoidPtr,
    raster: VoidPtr,
    no_depth: VoidPtr,
    source: Target,
    resolve: Target,
    a: Target,
    b: Target,
    /// Compiler errors of the last `init()`.
    pub last_error: String,
}

impl Default for BlurDx11 {
    fn default() -> Self {
        let n = core::ptr::null_mut();
        BlurDx11 {
            device: n,
            vs: n,
            ps_down: n,
            ps_blur: n,
            ps_composite: n,
            cb: n,
            sampler: n,
            blend_opaque: n,
            blend_over: n,
            raster: n,
            no_depth: n,
            source: Target::default(),
            resolve: Target::default(),
            a: Target::default(),
            b: Target::default(),
            last_error: String::new(),
        }
    }
}

impl BlurDx11 {
    /// Creates the shaders and states on `device` (a borrowed `ID3D11Device*`).
    pub fn init(&mut self, device: VoidPtr) -> bool {
        self.shutdown();
        if device.is_null() {
            return false;
        }
        self.device = device;
        // SAFETY: live device; AddRef for the reference we keep.
        unsafe { crate::com_call!(device, vtbl::iunknown::ADD_REF, fn() -> u32) };
        let dev = Device(device);
        let mut ok = true;
        // SAFETY (block): creation calls on a live device with valid descriptions.
        unsafe {
            match compile(SHADERS, "vg_blur", "VS", "vs_4_0") {
                Ok(vs) => ok &= succeeded(dev.create_vertex_shader(vs.bytes(), &mut self.vs)),
                Err(e) => {
                    self.last_error = e;
                    ok = false;
                }
            }
            for (entry, out) in [("PSDown", &mut self.ps_down), ("PSBlur", &mut self.ps_blur), ("PSComposite", &mut self.ps_composite)] {
                if !ok {
                    break;
                }
                match compile(SHADERS, "vg_blur", entry, "ps_4_0") {
                    Ok(ps) => ok &= succeeded(dev.create_pixel_shader(ps.bytes(), out)),
                    Err(e) => {
                        self.last_error = e;
                        ok = false;
                    }
                }
            }
            let cb = D3D11_BUFFER_DESC {
                ByteWidth: ((core::mem::size_of::<Params>() + 15) & !15) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE,
                ..Default::default()
            };
            ok = ok && succeeded(dev.create_buffer(&cb, None, &mut self.cb));
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..Default::default()
            };
            ok = ok && succeeded(dev.create_sampler_state(&sd, &mut self.sampler));
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
            ok = ok && succeeded(dev.create_blend_state(&bd, &mut self.blend_opaque));
            bd.RenderTarget[0].BlendEnable = 1;
            bd.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
            bd.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
            bd.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
            bd.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
            bd.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
            bd.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
            ok = ok && succeeded(dev.create_blend_state(&bd, &mut self.blend_over));
            let rd = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: 1, DepthClipEnable: 1,
                                             ..Default::default() };
            ok = ok && succeeded(dev.create_rasterizer_state(&rd, &mut self.raster));
            let dsd = D3D11_DEPTH_STENCIL_DESC { DepthEnable: 0, DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL,
                                                 DepthFunc: D3D11_COMPARISON_ALWAYS, ..Default::default() };
            ok = ok && succeeded(dev.create_depth_stencil_state(&dsd, &mut self.no_depth));
        }
        if !ok {
            self.shutdown();
            return false;
        }
        true
    }

    pub fn shutdown(&mut self) {
        self.source.release();
        self.resolve.release();
        self.a.release();
        self.b.release();
        // SAFETY: owned references (or null).
        unsafe {
            for p in [&mut self.vs, &mut self.ps_down, &mut self.ps_blur, &mut self.ps_composite, &mut self.cb, &mut self.sampler,
                      &mut self.blend_opaque, &mut self.blend_over, &mut self.raster, &mut self.no_depth, &mut self.device] {
                release(p);
            }
        }
    }

    pub fn ready(&self) -> bool { !self.device.is_null() && !self.vs.is_null() }

    /// Blurs the region behind `req` in the render target bound on `ctx` (a
    /// borrowed `ID3D11DeviceContext*`). True when it drew; the caller
    /// re-applies its own pipeline state.
    pub fn apply(&mut self, ctx: VoidPtr, req: &BlurRequest, dd: &DrawData<'_>) -> bool {
        if !self.ready() || ctx.is_null() {
            return false;
        }
        let c = DeviceContext(ctx);
        let mut rtv: VoidPtr = core::ptr::null_mut();
        let mut dsv: VoidPtr = core::ptr::null_mut();
        // SAFETY (block): calls on a live context; every reference obtained is released below.
        unsafe {
            c.om_get_render_targets(&mut rtv, &mut dsv);
            if rtv.is_null() {
                release(&mut dsv);
                return false;
            }
            let mut res = view_get_resource(rtv);
            let rtv_desc = rtv_get_desc(rtv);
            let mut target: VoidPtr = core::ptr::null_mut();
            if !res.is_null() {
                crate::com_call!(res, vtbl::iunknown::QUERY_INTERFACE, fn(*const crate::backends::sys::GUID, *mut VoidPtr) -> crate::backends::sys::HRESULT,
                                 &vtbl::id3d11texture2d::IID, &mut target);
            }
            release(&mut res);

            let mut ok = !target.is_null();
            let td = if ok { texture2d_get_desc(target) } else { D3D11_TEXTURE2D_DESC::default() };
            let pass = if ok { blur::make_pass(req, dd.display_pos, dd.framebuffer_scale, td.Width as i32, td.Height as i32) } else { None };
            ok = ok && pass.is_some();
            let pass = pass.unwrap_or_default();
            let rg = if ok {
                blur::region_for(pass.x0, pass.y0, pass.x1, pass.y1, blur::margin(pass.sigma), td.Width as i32, td.Height as i32)
            } else {
                None
            };
            ok = ok && rg.is_some();
            let rg = rg.unwrap_or_default();
            let mut clip = D3D11_RECT::default();
            if ok {
                clip.left = pass.cx0.max(pass.x0.floor()) as i32;
                clip.top = pass.cy0.max(pass.y0.floor()) as i32;
                clip.right = pass.cx1.min(pass.x1.ceil()) as i32;
                clip.bottom = pass.cy1.min(pass.y1.ceil()) as i32;
                ok = clip.right > clip.left && clip.bottom > clip.top;
            }
            let view_format = typed_format(td.Format, rtv_desc.Format);
            let (rw, rh) = if ok { (rg.x1 - rg.x0, rg.y1 - rg.y0) } else { (0, 0) };
            let f = blur::downsample(pass.sigma);
            let (dw, dh) = ((rw + f - 1) / f, (rh + f - 1) / f);
            ok = ok
                && ensure(self.device, &mut self.source, rw, rh, td.Format, view_format, false)
                && ensure(self.device, &mut self.a, dw, dh, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true)
                && ensure(self.device, &mut self.b, dw, dh, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, true);
            if ok && td.SampleDesc.Count > 1 {
                ok = ensure(self.device, &mut self.resolve, td.Width as i32, td.Height as i32, td.Format, view_format, false);
            }

            if ok {
                // Copy the region out (resolving a multisampled target first).
                let mut from = target;
                if td.SampleDesc.Count > 1 {
                    c.resolve_subresource(self.resolve.tex, 0, target, 0, view_format);
                    from = self.resolve.tex;
                }
                let bx = D3D11_BOX { left: rg.x0 as u32, top: rg.y0 as u32, front: 0, right: rg.x1 as u32, bottom: rg.y1 as u32, back: 1 };
                c.copy_subresource_region(self.source.tex, 0, 0, 0, 0, from, 0, &bx);

                c.ia_set_input_layout(core::ptr::null_mut());
                c.ia_set_primitive_topology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.vs_set_shader(self.vs);
                c.gs_set_shader(core::ptr::null_mut());
                c.ps_set_constant_buffers(0, &[self.cb]);
                c.ps_set_samplers(0, &[self.sampler]);
                c.rs_set_state(self.raster);
                c.om_set_depth_stencil_state(self.no_depth, 0);
                let blend_factor = [0.0f32; 4];
                c.om_set_blend_state(self.blend_opaque, Some(&blend_factor), 0xffff_ffff);

                let k = blur::make_kernel(pass.sigma / f as f32);
                let mut p = Params::default();
                p.misc[0] = pass.rounding;
                p.misc[1] = pass.saturation;
                p.misc[2] = k.taps as f32;
                for i in 0..k.taps as usize {
                    p.taps[i][0] = k.offsets[i];
                    p.taps[i][1] = k.weights[i];
                }
                let low = D3D11_RECT { left: 0, top: 0, right: dw, bottom: dh };
                let ff = f as f32;
                let (sw, sh) = (self.source.w as f32, self.source.h as f32);
                let (aw, ah) = (self.a.w as f32, self.a.h as f32);

                // Down: region → A at 1/f; each A texel averages its f x f block.
                p.step[2] = if f > 1 { ff * 0.25 / sw } else { 0.0 };
                p.step[3] = if f > 1 { ff * 0.25 / sh } else { 0.0 };
                p.scale[0] = ff * dw as f32 / sw;
                p.scale[1] = ff * dh as f32 / sh;
                p.scale[2] = (rw as f32 - 0.5) / sw;
                p.scale[3] = (rh as f32 - 0.5) / sh;
                self.upload(c, &p);
                run_pass(c, self.a.rtv, self.source.srv, self.ps_down, dw as f32, dh as f32, &low);

                // Blur: A → B across, B → A down.
                p.step[2] = 0.0;
                p.step[3] = 0.0;
                p.scale[0] = dw as f32 / aw;
                p.scale[1] = dh as f32 / ah;
                p.scale[2] = (dw as f32 - 0.5) / aw;
                p.scale[3] = (dh as f32 - 0.5) / ah;
                p.step[0] = 1.0 / aw;
                p.step[1] = 0.0;
                self.upload(c, &p);
                run_pass(c, self.b.rtv, self.a.srv, self.ps_blur, dw as f32, dh as f32, &low);
                p.step[0] = 0.0;
                p.step[1] = 1.0 / ah;
                self.upload(c, &p);
                run_pass(c, self.a.rtv, self.b.srv, self.ps_blur, dw as f32, dh as f32, &low);

                // Composite A inside the panel's rounded rectangle, on the original target.
                p.rect = [pass.x0, pass.y0, pass.x1, pass.y1];
                p.region[0] = rg.x0 as f32;
                p.region[1] = rg.y0 as f32;
                p.region[2] = 1.0 / (ff * aw);
                p.region[3] = 1.0 / (ff * ah);
                self.upload(c, &p);
                c.om_set_blend_state(self.blend_over, Some(&blend_factor), 0xffff_ffff);
                run_pass(c, rtv, self.a.srv, self.ps_composite, td.Width as f32, td.Height as f32, &clip);
                c.ps_set_shader_resources(0, &[core::ptr::null_mut()]);
            }

            c.om_set_render_targets(&[rtv], dsv);
            release(&mut rtv);
            release(&mut dsv);
            release(&mut target);
            ok
        }
    }

    fn upload(&self, c: DeviceContext, p: &Params) {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: dynamic constant buffer large enough for Params.
        unsafe {
            if succeeded(c.map(self.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &mut m)) && !m.pData.is_null() {
                core::ptr::copy_nonoverlapping(p as *const Params as *const u8, m.pData as *mut u8, core::mem::size_of::<Params>());
                c.unmap(self.cb, 0);
            }
        }
    }
}

/// Grow `t` to at least w x h (never shrinks, so a steady UI stops allocating).
fn ensure(device: VoidPtr, t: &mut Target, w: i32, h: i32, resource_format: DXGI_FORMAT, view_format: DXGI_FORMAT, render_target: bool) -> bool {
    if w <= 0 || h <= 0 || w > 16384 || h > 16384 {
        return false;
    }
    if !t.tex.is_null() && t.w >= w && t.h >= h && t.format == resource_format {
        return true;
    }
    let nw = if t.format == resource_format && t.w > w { t.w } else { w };
    let nh = if t.format == resource_format && t.h > h { t.h } else { h };
    t.release();
    let dev = Device(device);
    let desc = D3D11_TEXTURE2D_DESC {
        Width: nw as u32,
        Height: nh as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: resource_format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE | if render_target { D3D11_BIND_RENDER_TARGET } else { 0 },
        ..Default::default()
    };
    // SAFETY: creation calls on a live device.
    unsafe {
        if !succeeded(dev.create_texture_2d(&desc, None, &mut t.tex)) {
            t.tex = core::ptr::null_mut();
            return false;
        }
        let mut srv = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: view_format, ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D, u: [0; 4] };
        srv.u[1] = 1; // Texture2D.MipLevels
        if !succeeded(dev.create_shader_resource_view(t.tex, Some(&srv), &mut t.srv)) {
            t.srv = core::ptr::null_mut();
            t.release();
            return false;
        }
        if render_target && !succeeded(dev.create_render_target_view(t.tex, &mut t.rtv)) {
            t.rtv = core::ptr::null_mut();
            t.release();
            return false;
        }
    }
    t.w = nw;
    t.h = nh;
    t.format = resource_format;
    true
}

fn run_pass(c: DeviceContext, rtv: VoidPtr, src: VoidPtr, ps: VoidPtr, vw: f32, vh: f32, scissor: &D3D11_RECT) {
    // SAFETY: calls on a live context with live views.
    unsafe {
        c.ps_set_shader_resources(0, &[core::ptr::null_mut()]); // the source may have been this pass's target a moment ago
        c.om_set_render_targets(&[rtv], core::ptr::null_mut());
        let vp = D3D11_VIEWPORT { Width: vw, Height: vh, MaxDepth: 1.0, ..Default::default() };
        c.rs_set_viewports(&[vp]);
        c.rs_set_scissor_rects(&[*scissor]);
        c.ps_set_shader(ps);
        c.ps_set_shader_resources(0, &[src]);
        c.draw(3, 0);
    }
}

impl Drop for BlurDx11 {
    fn drop(&mut self) { self.shutdown(); }
}
