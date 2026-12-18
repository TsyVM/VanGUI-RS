//! Direct3D 9 renderer backend (port of `backends/dx9/vg_renderer_dx9.vg`,
//! the 1.x `vangui_impl_dx9`). Implements [`vangui::platform::Renderer`].
//!
//! The application owns the `IDirect3DDevice9` (as in 1.x): it calls
//! `BeginScene` / `EndScene` / `Present` itself, and `render_draw_data()`
//! draws into whatever render target is bound, restoring every piece of device
//! state it touches (a state block plus the transforms).
//!
//! ```ignore
//! let mut renderer = RendererDx9::default();
//! renderer.set_device(d3d_device);          // AddRef'd, released in shutdown()
//! renderer.init();
//! // per frame:
//! device.begin_scene();
//! renderer.render_draw_data(&ctx.draw_data());
//! device.end_scene(); device.present();
//! ```
//!
//! Device reset (window resize, `D3DERR_DEVICENOTRESET`):
//! `renderer.invalidate_device_objects(); device.reset(&mut pp); renderer.create_device_objects();`
//!
//! Textures go to `D3DPOOL_MANAGED` and survive a reset by themselves. On a
//! Direct3D9Ex device (no managed pool) they fall back to `D3DPOOL_DEFAULT`
//! with a CPU copy that `create_device_objects()` re-uploads.
//!
//! Extras over 1.x: 32-bit indices when the device supports them (16-bit
//! conversion otherwise; lists over 65536 vertices are then skipped, logged
//! once), framebuffer scale, backdrop blur through a `StretchRect` pyramid
//! (fixed function; saturation is not applied; needs
//! `D3DDEVCAPS2_CAN_STRETCHRECT_FROM_TEXTURES`), sampler-filter commands and
//! multi-viewport swap chains wrapped in their own `BeginScene` / `EndScene`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use core::ffi::c_void;

use vangui::core::viewport::{Viewport, ViewportFlags, MAIN_VIEWPORT_ID};
use vangui::draw::blur;
use vangui::draw::draw_list::{DrawCallback, DrawList, SamplerFilter};
use vangui::platform::Renderer;
use vangui::{BlurRequest, Context, DrawData, TextureId, Vec2};

use crate::backends::sys::d3d9::*;
use crate::backends::sys::win32::{HWND, RECT};
use crate::backends::sys::{release, succeeded, VoidPtr};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Vertex {
    pos: [f32; 3],
    col: D3DCOLOR,
    uv: [f32; 2],
}
const FVF: u32 = D3DFVF_XYZ | D3DFVF_DIFFUSE | D3DFVF_TEX1;

/// Pre-transformed vertex for the blur composite (framebuffer pixels).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ScreenVertex {
    pos: [f32; 4],
    col: D3DCOLOR,
    uv: [f32; 2],
}
const SCREEN_FVF: u32 = D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1;

/// `Color` is RGBA in memory (0xAABBGGRR); `D3DCOLOR` is 0xAARRGGBB.
#[inline]
pub fn to_argb(c: u32) -> D3DCOLOR { (c & 0xFF00_FF00) | ((c & 0x00FF_0000) >> 16) | ((c & 0x0000_00FF) << 16) }

/// Full size .. 1/64.
const BLUR_LEVELS: usize = 7;

/// `std::clamp` (never panics; NaN passes through).
#[inline]
fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if hi < v {
        hi
    } else {
        v
    }
}

/// Orthographic projection over the display rect, with Direct3D 9's
/// half-texel offset expressed in display units.
pub fn projection(display_pos: Vec2, display_size: Vec2, framebuffer_scale: Vec2) -> D3DMATRIX {
    let hx = 0.5 / framebuffer_scale.x.max(1e-6);
    let hy = 0.5 / framebuffer_scale.y.max(1e-6);
    let (l, r) = (display_pos.x + hx, display_pos.x + display_size.x + hx);
    let (t, b) = (display_pos.y + hy, display_pos.y + display_size.y + hy);
    D3DMATRIX {
        m: [
            [2.0 / (r - l), 0.0, 0.0, 0.0],
            [0.0, 2.0 / (t - b), 0.0, 0.0],
            [0.0, 0.0, 0.5, 0.0],
            [(l + r) / (l - r), (t + b) / (b - t), 0.5, 1.0],
        ],
    }
}

const IDENTITY: D3DMATRIX = D3DMATRIX { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };

struct TextureEntry {
    id: u64,
    tex: VoidPtr,
    w: u32,
    h: u32,
    default_pool: bool,
    /// RGBA copy, only for `D3DPOOL_DEFAULT` textures.
    pixels: Vec<u8>,
}

struct BlurLevel {
    tex: VoidPtr,
    surf: VoidPtr,
    w: u32,
    h: u32,
}

impl Default for BlurLevel {
    fn default() -> Self { BlurLevel { tex: core::ptr::null_mut(), surf: core::ptr::null_mut(), w: 0, h: 0 } }
}

/// A secondary viewport's swap chain. Shared between the viewport (its
/// `renderer_user_data`) and the renderer, which releases and re-creates it
/// around a device reset (the C++ walked the context's viewports instead).
struct VpState {
    swap: VoidPtr,
    hwnd: HWND,
    size: Vec2,
}

impl Drop for VpState {
    fn drop(&mut self) {
        // SAFETY: owned reference (or null).
        unsafe { release(&mut self.swap) };
    }
}

struct ViewportData(Rc<RefCell<VpState>>);

fn viewport_hwnd(vp: &Viewport) -> HWND { (if vp.platform_handle_raw != 0 { vp.platform_handle_raw } else { vp.platform_handle }) as HWND }

pub(crate) struct Core {
    pending_device: VoidPtr,
    device: VoidPtr,
    vb: VoidPtr,
    ib: VoidPtr,
    vb_size: u32,
    ib_size: u32,
    max_texture: u32,
    max_texture_h: u32,
    index32: bool,
    has_rgba: bool,
    managed_failed: bool,
    invalidated: bool,
    warned_16bit: bool,
    blur_supported: bool,
    blur_enabled: bool,
    blurs_drawn: u64,
    filter: SamplerFilter,
    next_id: u64,
    last_lookup: Cell<usize>,
    textures: Vec<TextureEntry>,
    blur: [BlurLevel; BLUR_LEVELS],
    blur_format: D3DFORMAT,
    viewports: Vec<Weak<RefCell<VpState>>>,
    log: Vec<String>,
}

impl Core {
    fn new() -> Core {
        Core {
            pending_device: core::ptr::null_mut(),
            device: core::ptr::null_mut(),
            vb: core::ptr::null_mut(),
            ib: core::ptr::null_mut(),
            vb_size: 0,
            ib_size: 0,
            max_texture: 4096,
            max_texture_h: 4096,
            index32: true,
            has_rgba: false,
            managed_failed: false,
            invalidated: false,
            warned_16bit: false,
            blur_supported: false,
            blur_enabled: true,
            blurs_drawn: 0,
            filter: SamplerFilter::Linear,
            next_id: 1,
            last_lookup: Cell::new(0),
            textures: Vec::new(),
            blur: Default::default(),
            blur_format: D3DFMT_UNKNOWN,
            viewports: Vec::new(),
            log: Vec::new(),
        }
    }

    fn dev(&self) -> Device { Device(self.device) }

    fn init(&mut self) -> bool {
        if !self.device.is_null() {
            return true;
        }
        if self.pending_device.is_null() {
            self.log.push("dx9: set_device() before init()".into());
            return false;
        }
        self.device = self.pending_device;
        let d = self.dev();
        let mut caps = D3DCAPS9::default();
        // SAFETY: application-owned live device; we keep one reference.
        unsafe {
            d.add_ref();
            if succeeded(d.get_device_caps(&mut caps)) {
                self.index32 = caps.MaxVertexIndex > 0xFFFF;
                self.blur_supported = (caps.DevCaps2 & D3DDEVCAPS2_CAN_STRETCHRECT_FROM_TEXTURES) != 0;
                self.max_texture = caps.MaxTextureWidth.max(1);
                self.max_texture_h = caps.MaxTextureHeight.max(1);
            }
        }
        self.has_rgba = self.check_format_support(D3DFMT_A8B8G8R8);
        true
    }

    fn shutdown(&mut self) {
        if self.device.is_null() {
            return;
        }
        // The C++ uninstall_viewport_callbacks() needs the context:
        // RendererDx9::shutdown_viewports(ctx) does that part.
        self.invalidate_device_objects();
        // SAFETY: owned references.
        unsafe {
            for t in self.textures.iter_mut() {
                release(&mut t.tex);
            }
            self.textures.clear();
            release(&mut self.device);
        }
        self.pending_device = core::ptr::null_mut();
    }

    // ---- Textures ----

    fn make_texture(&self, w: u32, h: u32, pool: u32, usage: u32) -> VoidPtr {
        let mut tex: VoidPtr = core::ptr::null_mut();
        let fmt = if self.has_rgba { D3DFMT_A8B8G8R8 } else { D3DFMT_A8R8G8B8 };
        // SAFETY: creation on a live device.
        if !succeeded(unsafe { self.dev().create_texture(w, h, 1, usage, fmt, pool, &mut tex) }) {
            return core::ptr::null_mut();
        }
        tex
    }

    fn fill(&self, tex: VoidPtr, w: u32, h: u32, rgba: &[u8]) -> bool {
        let mut lr = D3DLOCKED_RECT::default();
        let row = w as usize * 4;
        if tex.is_null() || rgba.len() < row * h as usize {
            return false;
        }
        // SAFETY: the level is locked for writing; `Pitch` bytes per row, `h` rows.
        unsafe {
            if !succeeded(texture_lock_rect(tex, 0, &mut lr, 0)) || lr.pBits.is_null() {
                return false;
            }
            for y in 0..h as usize {
                let src = &rgba[y * row..(y + 1) * row];
                let dst = (lr.pBits as *mut u8).add(y * lr.Pitch as usize);
                if self.has_rgba {
                    core::ptr::copy_nonoverlapping(src.as_ptr(), dst, row);
                } else {
                    // RGBA -> BGRA (D3DFMT_A8R8G8B8 in memory)
                    for x in 0..w as usize {
                        *dst.add(x * 4) = src[x * 4 + 2];
                        *dst.add(x * 4 + 1) = src[x * 4 + 1];
                        *dst.add(x * 4 + 2) = src[x * 4];
                        *dst.add(x * 4 + 3) = src[x * 4 + 3];
                    }
                }
            }
            texture_unlock_rect(tex, 0);
        }
        true
    }

    fn lookup(&self, id: TextureId) -> VoidPtr {
        let key = id.0;
        if key == 0 {
            return core::ptr::null_mut();
        }
        let last = self.last_lookup.get();
        if last < self.textures.len() && self.textures[last].id == key {
            return self.textures[last].tex;
        }
        for (i, t) in self.textures.iter().enumerate() {
            if t.id == key {
                self.last_lookup.set(i);
                return t.tex;
            }
        }
        core::ptr::null_mut()
    }

    fn check_format_support(&self, format: D3DFORMAT) -> bool {
        let d = self.dev();
        let mut d3d: VoidPtr = core::ptr::null_mut();
        // SAFETY: queries on a live device; the IDirect3D9 reference is released.
        unsafe {
            if !succeeded(d.get_direct3d(&mut d3d)) || d3d.is_null() {
                return false;
            }
            let mut param = D3DDEVICE_CREATION_PARAMETERS::default();
            let mut mode = D3DDISPLAYMODE::default();
            let mut ok = succeeded(d.get_creation_parameters(&mut param)) && succeeded(d.get_display_mode(0, &mut mode));
            ok = ok
                && Direct3D9(d3d).check_device_format(param.AdapterOrdinal, param.DeviceType, mode.Format,
                                                      D3DUSAGE_DYNAMIC | D3DUSAGE_QUERY_FILTER | D3DUSAGE_QUERY_POSTPIXELSHADER_BLENDING,
                                                      D3DRTYPE_TEXTURE, format)
                    == D3D_OK;
            release(&mut d3d);
            ok
        }
    }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || width == 0 || height == 0 || width > self.max_texture || height > self.max_texture_h || width > 16384
            || height > 16384 || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        let mut e = TextureEntry { id: self.next_id, tex: core::ptr::null_mut(), w: width, h: height, default_pool: false, pixels: Vec::new() };
        self.next_id += 1;
        if !self.managed_failed {
            e.tex = self.make_texture(width, height, D3DPOOL_MANAGED, 0);
            if e.tex.is_null() {
                self.managed_failed = true; // Direct3D9Ex: no managed pool
            }
        }
        if e.tex.is_null() {
            e.tex = self.make_texture(width, height, D3DPOOL_DEFAULT, D3DUSAGE_DYNAMIC);
            if e.tex.is_null() {
                return TextureId::NONE;
            }
            e.default_pool = true;
            e.pixels = pixels[..width as usize * height as usize * 4].to_vec();
        }
        if !self.fill(e.tex, width, height, pixels) {
            // SAFETY: owned reference.
            unsafe { release(&mut e.tex) };
            return TextureId::NONE;
        }
        let id = e.id;
        self.textures.push(e);
        TextureId(id)
    }

    fn destroy_texture(&mut self, id: TextureId) {
        if let Some(i) = self.textures.iter().position(|e| e.id == id.0) {
            let mut e = self.textures.remove(i);
            // SAFETY: owned reference.
            unsafe { release(&mut e.tex) };
        }
    }

    // ---- Device loss ----

    /// Releases every `D3DPOOL_DEFAULT` resource. Call before `IDirect3DDevice9::Reset()`.
    fn invalidate_device_objects(&mut self) {
        // SAFETY: owned references (or null).
        unsafe {
            release(&mut self.vb);
            release(&mut self.ib);
        }
        self.vb_size = 0;
        self.ib_size = 0;
        self.release_blur_targets();
        for t in self.textures.iter_mut().filter(|t| t.default_pool) {
            // SAFETY: owned reference.
            unsafe { release(&mut t.tex) };
        }
        self.viewports.retain(|w| w.strong_count() > 0);
        for s in self.viewports.iter().filter_map(Weak::upgrade) {
            // SAFETY: owned reference.
            unsafe { release(&mut s.borrow_mut().swap) };
        }
        self.invalidated = !self.device.is_null();
    }

    /// Recreates what `invalidate_device_objects()` released. Call after a successful `Reset()`.
    fn create_device_objects(&mut self) -> bool {
        if self.device.is_null() {
            return false;
        }
        let mut ok = true;
        for i in 0..self.textures.len() {
            if !self.textures[i].default_pool || !self.textures[i].tex.is_null() {
                continue;
            }
            let (w, h) = (self.textures[i].w, self.textures[i].h);
            let tex = self.make_texture(w, h, D3DPOOL_DEFAULT, D3DUSAGE_DYNAMIC);
            self.textures[i].tex = tex;
            ok = !tex.is_null() && self.fill(tex, w, h, &self.textures[i].pixels) && ok;
        }
        self.viewports.retain(|w| w.strong_count() > 0);
        for s in self.viewports.iter().filter_map(Weak::upgrade) {
            let mut s = s.borrow_mut();
            if s.swap.is_null() {
                self.make_swap_chain(&mut s);
            }
        }
        self.invalidated = false; // vertex/index buffers come back on the next render
        ok
    }

    // ---- Geometry ----

    fn ensure_buffers(&mut self, vtx: u32, idx: u32) -> bool {
        let d = self.dev();
        // SAFETY: creation on a live device.
        unsafe {
            if self.vb.is_null() || self.vb_size < vtx {
                release(&mut self.vb);
                self.vb_size = vtx + 5000;
                if !succeeded(d.create_vertex_buffer(self.vb_size * core::mem::size_of::<Vertex>() as u32, D3DUSAGE_DYNAMIC | D3DUSAGE_WRITEONLY,
                                                     FVF, D3DPOOL_DEFAULT, &mut self.vb))
                {
                    self.vb = core::ptr::null_mut();
                    self.vb_size = 0;
                    return false;
                }
            }
            if self.ib.is_null() || self.ib_size < idx {
                release(&mut self.ib);
                self.ib_size = idx + 10000;
                let stride = if self.index32 { 4 } else { 2 };
                let fmt = if self.index32 { D3DFMT_INDEX32 } else { D3DFMT_INDEX16 };
                if !succeeded(d.create_index_buffer(self.ib_size * stride, D3DUSAGE_DYNAMIC | D3DUSAGE_WRITEONLY, fmt, D3DPOOL_DEFAULT,
                                                    &mut self.ib))
                {
                    self.ib = core::ptr::null_mut();
                    self.ib_size = 0;
                    return false;
                }
            }
        }
        true
    }

    fn upload(&mut self, dd: &DrawData<'_>, total_vtx: u32, total_idx: u32) -> bool {
        let mut vp: VoidPtr = core::ptr::null_mut();
        let mut ip: VoidPtr = core::ptr::null_mut();
        let istride = if self.index32 { 4 } else { 2 };
        // SAFETY: the buffers hold at least the totals (ensure_buffers); lists
        // that are skipped below only make the written ranges shorter.
        unsafe {
            if !succeeded(vertex_buffer_lock(self.vb, 0, total_vtx * core::mem::size_of::<Vertex>() as u32, &mut vp, D3DLOCK_DISCARD))
                || vp.is_null()
            {
                return false;
            }
            if !succeeded(index_buffer_lock(self.ib, 0, total_idx * istride, &mut ip, D3DLOCK_DISCARD)) || ip.is_null() {
                vertex_buffer_unlock(self.vb);
                return false;
            }
            let mut vd = vp as *mut Vertex;
            let mut i32d = ip as *mut u32;
            let mut i16d = ip as *mut u16;
            for list in &dd.draw_lists {
                let (vtx, idx) = (list.vertices(), list.indices());
                if !self.index32 && vtx.len() > 0x10000 {
                    // cannot be addressed with 16-bit indices
                    if !self.warned_16bit {
                        self.log.push(format!("dx9: draw list with {} vertices skipped (device lacks 32-bit indices)", vtx.len()));
                        self.warned_16bit = true;
                    }
                    continue;
                }
                for v in vtx {
                    vd.write(Vertex { pos: [v.pos.x, v.pos.y, 0.0], col: to_argb(v.col.0), uv: [v.uv.x, v.uv.y] });
                    vd = vd.add(1);
                }
                if self.index32 {
                    core::ptr::copy_nonoverlapping(idx.as_ptr(), i32d, idx.len());
                    i32d = i32d.add(idx.len());
                } else {
                    for &i in idx {
                        i16d.write(i as u16);
                        i16d = i16d.add(1);
                    }
                }
            }
            vertex_buffer_unlock(self.vb);
            index_buffer_unlock(self.ib);
        }
        true
    }

    fn bind_buffers(&self) {
        let d = self.dev();
        // SAFETY: live device and buffers.
        unsafe {
            d.set_stream_source(0, self.vb, 0, core::mem::size_of::<Vertex>() as u32);
            d.set_indices(self.ib);
            d.set_fvf(FVF);
        }
    }

    fn set_filter(&mut self, f: SamplerFilter) {
        self.filter = f;
        let mode = if f == SamplerFilter::Nearest { D3DTEXF_POINT } else { D3DTEXF_LINEAR };
        let d = self.dev();
        // SAFETY: live device.
        unsafe {
            d.set_sampler_state(0, D3DSAMP_MINFILTER, mode);
            d.set_sampler_state(0, D3DSAMP_MAGFILTER, mode);
        }
    }

    fn setup_render_state(&self, dd: &DrawData<'_>, fb_w: f32, fb_h: f32) {
        let d = self.dev();
        let vp = D3DVIEWPORT9 { X: 0, Y: 0, Width: fb_w as u32, Height: fb_h as u32, MinZ: 0.0, MaxZ: 1.0 };
        // SAFETY: state setters on a live device.
        unsafe {
            d.set_viewport(&vp);
            d.set_pixel_shader(core::ptr::null_mut());
            d.set_vertex_shader(core::ptr::null_mut());
            for (state, value) in [
                (D3DRS_FILLMODE, D3DFILL_SOLID),
                (D3DRS_SHADEMODE, D3DSHADE_GOURAUD),
                (D3DRS_ZWRITEENABLE, 0),
                (D3DRS_ALPHATESTENABLE, 0),
                (D3DRS_CULLMODE, D3DCULL_NONE),
                (D3DRS_ZENABLE, 0),
                (D3DRS_ALPHABLENDENABLE, 1),
                (D3DRS_BLENDOP, D3DBLENDOP_ADD),
                (D3DRS_SRCBLEND, D3DBLEND_SRCALPHA),
                (D3DRS_DESTBLEND, D3DBLEND_INVSRCALPHA),
                (D3DRS_SEPARATEALPHABLENDENABLE, 1),
                (D3DRS_SRCBLENDALPHA, D3DBLEND_ONE),
                (D3DRS_DESTBLENDALPHA, D3DBLEND_INVSRCALPHA),
                (D3DRS_SCISSORTESTENABLE, 1),
                (D3DRS_FOGENABLE, 0),
                (D3DRS_RANGEFOGENABLE, 0),
                (D3DRS_SPECULARENABLE, 0),
                (D3DRS_STENCILENABLE, 0),
                (D3DRS_CLIPPING, 1),
                (D3DRS_LIGHTING, 0),
                (D3DRS_SRGBWRITEENABLE, 0),
            ] {
                d.set_render_state(state, value);
            }
            for (stage, kind, value) in [
                (0, D3DTSS_COLOROP, D3DTOP_MODULATE),
                (0, D3DTSS_COLORARG1, D3DTA_TEXTURE),
                (0, D3DTSS_COLORARG2, D3DTA_DIFFUSE),
                (0, D3DTSS_ALPHAOP, D3DTOP_MODULATE),
                (0, D3DTSS_ALPHAARG1, D3DTA_TEXTURE),
                (0, D3DTSS_ALPHAARG2, D3DTA_DIFFUSE),
                (0, D3DTSS_TEXCOORDINDEX, 0),
                (0, D3DTSS_TEXTURETRANSFORMFLAGS, D3DTTFF_DISABLE),
                (1, D3DTSS_COLOROP, D3DTOP_DISABLE),
                (1, D3DTSS_ALPHAOP, D3DTOP_DISABLE),
            ] {
                d.set_texture_stage_state(stage, kind, value);
            }
            for (kind, value) in [
                (D3DSAMP_MINFILTER, D3DTEXF_LINEAR),
                (D3DSAMP_MAGFILTER, D3DTEXF_LINEAR),
                (D3DSAMP_MIPFILTER, D3DTEXF_NONE),
                (D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP),
                (D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP),
                (D3DSAMP_SRGBTEXTURE, 0),
            ] {
                d.set_sampler_state(0, kind, value);
            }
            let proj = projection(dd.display_pos, dd.display_size, dd.framebuffer_scale);
            d.set_transform(D3DTS_WORLD, &IDENTITY);
            d.set_transform(D3DTS_VIEW, &IDENTITY);
            d.set_transform(D3DTS_PROJECTION, &proj);
        }
    }

    fn render_draw_data(&mut self, dd: &DrawData<'_>) {
        if self.device.is_null() || self.invalidated {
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
        let d = self.dev();
        // Back up everything (1.x did the same): a state block plus the
        // fixed-function transforms, which D3DSBT_ALL does not cover on every driver.
        let mut state_block: VoidPtr = core::ptr::null_mut();
        let (mut last_world, mut last_view, mut last_projection) = (D3DMATRIX::default(), D3DMATRIX::default(), D3DMATRIX::default());
        // SAFETY: live device; the state block reference is released below.
        unsafe {
            if !succeeded(d.create_state_block(D3DSBT_ALL, &mut state_block)) || state_block.is_null() {
                return;
            }
            if !succeeded(state_block_capture(state_block)) {
                release(&mut state_block);
                return;
            }
            d.get_transform(D3DTS_WORLD, &mut last_world);
            d.get_transform(D3DTS_VIEW, &mut last_view);
            d.get_transform(D3DTS_PROJECTION, &mut last_projection);
        }

        if self.upload(dd, total_vtx as u32, total_idx as u32) {
            self.bind_buffers();
            self.setup_render_state(dd, fb_w, fb_h);
            let (off, sc) = (dd.display_pos, dd.framebuffer_scale);
            let (mut global_vtx, mut global_idx) = (0u32, 0u32);
            for list in &dd.draw_lists {
                let nv = list.vertices().len() as u32;
                let ni = list.indices().len() as u32;
                let drawable = self.index32 || nv <= 0x10000;
                self.set_filter(SamplerFilter::Linear);
                for cmd in list.commands() {
                    if let Some(filter) = DrawList::sampler_command(cmd) {
                        self.set_filter(filter);
                        continue;
                    }
                    if DrawList::is_blur_command(cmd) {
                        if let Some(req) = list.blur_request(cmd) {
                            if self.blur_enabled && self.blur_supported && self.apply_blur(req, dd) {
                                self.blurs_drawn += 1;
                                self.bind_buffers();
                                self.setup_render_state(dd, fb_w, fb_h);
                                let f = self.filter;
                                self.set_filter(f);
                            }
                        }
                        continue;
                    }
                    if let Some(DrawCallback::User(u)) = cmd.callback {
                        (u.func)(cmd, u.user_data);
                        self.bind_buffers();
                        self.setup_render_state(dd, fb_w, fb_h);
                        let f = self.filter;
                        self.set_filter(f);
                        continue;
                    }
                    if !drawable || cmd.elem_count == 0 || cmd.vtx_offset >= nv || cmd.idx_offset as u64 + cmd.elem_count as u64 > ni as u64 {
                        continue;
                    }
                    let x0 = clampf((cmd.clip_rect.min.x - off.x) * sc.x, 0.0, fb_w);
                    let y0 = clampf((cmd.clip_rect.min.y - off.y) * sc.y, 0.0, fb_h);
                    let x1 = clampf((cmd.clip_rect.max.x - off.x) * sc.x, 0.0, fb_w);
                    let y1 = clampf((cmd.clip_rect.max.y - off.y) * sc.y, 0.0, fb_h);
                    if !(x1 > x0 && y1 > y0) {
                        continue;
                    }
                    let r = RECT { left: x0 as i32, top: y0 as i32, right: x1 as i32, bottom: y1 as i32 };
                    // SAFETY: live device.
                    unsafe { d.set_scissor_rect(&r) };
                    let tex = self.lookup(cmd.texture_id);
                    if tex.is_null() {
                        continue; // unknown ids are skipped, never drawn with a stale binding
                    }
                    // SAFETY: live device; indices inside the uploaded buffers.
                    unsafe {
                        d.set_texture(0, tex);
                        d.draw_indexed_primitive(D3DPT_TRIANGLELIST, (global_vtx + cmd.vtx_offset) as i32, 0, nv - cmd.vtx_offset,
                                                 global_idx + cmd.idx_offset, cmd.elem_count / 3);
                    }
                }
                if drawable {
                    global_vtx += nv;
                    global_idx += ni;
                }
            }
            // SAFETY: live device.
            unsafe { d.set_texture(0, core::ptr::null_mut()) };
        }

        // SAFETY: live device and state block (released here).
        unsafe {
            d.set_transform(D3DTS_WORLD, &last_world);
            d.set_transform(D3DTS_VIEW, &last_view);
            d.set_transform(D3DTS_PROJECTION, &last_projection);
            state_block_apply(state_block);
            release(&mut state_block);
        }
    }

    // ---- Backdrop blur: StretchRect pyramid ----

    fn release_blur_targets(&mut self) {
        for l in self.blur.iter_mut() {
            // SAFETY: owned references (or null).
            unsafe {
                release(&mut l.surf);
                release(&mut l.tex);
            }
            l.w = 0;
            l.h = 0;
        }
        self.blur_format = D3DFMT_UNKNOWN;
    }

    fn ensure_level(&mut self, i: usize, w: u32, h: u32, fmt: D3DFORMAT) -> bool {
        let same_format = self.blur_format == fmt;
        let d = self.dev();
        let l = &mut self.blur[i];
        if !l.tex.is_null() && l.w >= w && l.h >= h && same_format {
            return true;
        }
        // SAFETY: owned references; creation on a live device.
        unsafe {
            release(&mut l.surf);
            release(&mut l.tex);
            let (nw, nh) = (w.max(l.w), h.max(l.h));
            l.w = 0;
            l.h = 0;
            if !succeeded(d.create_texture(nw, nh, 1, D3DUSAGE_RENDERTARGET, fmt, D3DPOOL_DEFAULT, &mut l.tex)) || l.tex.is_null() {
                l.tex = core::ptr::null_mut();
                return false;
            }
            if !succeeded(texture_get_surface_level(l.tex, 0, &mut l.surf)) || l.surf.is_null() {
                l.surf = core::ptr::null_mut();
                release(&mut l.tex);
                return false;
            }
            l.w = nw;
            l.h = nh;
        }
        true
    }

    fn apply_blur(&mut self, req: &BlurRequest, dd: &DrawData<'_>) -> bool {
        let mut target: VoidPtr = core::ptr::null_mut();
        // SAFETY: live device; the render-target reference is released below.
        unsafe {
            if !succeeded(self.dev().get_render_target(0, &mut target)) || target.is_null() {
                return false;
            }
        }
        let ok = self.blur_into(target, req, dd);
        // SAFETY: owned reference.
        unsafe { release(&mut target) };
        ok
    }

    fn blur_into(&mut self, target: VoidPtr, req: &BlurRequest, dd: &DrawData<'_>) -> bool {
        let d = self.dev();
        let mut td = D3DSURFACE_DESC::default();
        // SAFETY: live surface.
        if !succeeded(unsafe { surface_get_desc(target, &mut td) }) {
            return false;
        }
        let (fb_w, fb_h) = (td.Width as i32, td.Height as i32);
        let Some(pass) = blur::make_pass(req, dd.display_pos, dd.framebuffer_scale, fb_w, fb_h) else { return false };
        if pass.sigma.is_nan() || pass.sigma < 0.5 {
            return false;
        }

        // A bilinear 2:1 pyramid of depth k blurs by roughly 2^k * 0.6 pixels.
        let mut depth = 1usize;
        while depth < BLUR_LEVELS - 1 && (1i32 << depth) as f32 * 0.6 < pass.sigma {
            depth += 1;
        }
        let Some(rg) = blur::region_for(pass.x0, pass.y0, pass.x1, pass.y1, (2i32 << depth) as f32, fb_w, fb_h) else { return false };
        if self.blur_format != td.Format {
            self.release_blur_targets();
        }

        let (rw, rh) = ((rg.x1 - rg.x0) as u32, (rg.y1 - rg.y0) as u32);
        let mut lw = [0u32; BLUR_LEVELS];
        let mut lh = [0u32; BLUR_LEVELS];
        for i in 0..=depth {
            lw[i] = ((rw + (1u32 << i) - 1) >> i).max(1);
            lh[i] = ((rh + (1u32 << i) - 1) >> i).max(1);
            if !self.ensure_level(i, lw[i], lh[i], td.Format) {
                return false;
            }
        }
        self.blur_format = td.Format;

        // Region out of the target (1:1, which also resolves MSAA), down the
        // pyramid and back up to level 1, all with bilinear filtering.
        let src = RECT { left: rg.x0, top: rg.y0, right: rg.x1, bottom: rg.y1 };
        let mut lr = [RECT::default(); BLUR_LEVELS];
        for i in 0..=depth {
            lr[i] = RECT { left: 0, top: 0, right: lw[i] as i32, bottom: lh[i] as i32 };
        }
        // SAFETY: live device and surfaces; rects inside each surface.
        unsafe {
            if !succeeded(d.stretch_rect(target, &src, self.blur[0].surf, &lr[0], D3DTEXF_NONE)) {
                return false;
            }
            for i in 1..=depth {
                if !succeeded(d.stretch_rect(self.blur[i - 1].surf, &lr[i - 1], self.blur[i].surf, &lr[i], D3DTEXF_LINEAR)) {
                    return false;
                }
            }
            for i in (1..depth).rev() {
                if !succeeded(d.stretch_rect(self.blur[i + 1].surf, &lr[i + 1], self.blur[i].surf, &lr[i], D3DTEXF_LINEAR)) {
                    return false;
                }
            }
        }

        let src_level = if depth >= 1 { 1 } else { 0 };
        let l = &self.blur[src_level];
        let su = lw[src_level] as f32 / (rw as f32 * l.w as f32);
        let sv = lh[src_level] as f32 / (rh as f32 * l.h as f32);
        let umax = (lw[src_level] as f32 - 0.5) / l.w as f32;
        let vmax = (lh[src_level] as f32 - 0.5) / l.h as f32;

        // Rounded-rect fan around the panel centre.
        let (x0, y0, x1, y1) = (pass.x0, pass.y0, pass.x1, pass.y1);
        let r = clampf(pass.rounding, 0.0, (x1 - x0).min(y1 - y0) * 0.5);
        const SEG: usize = 8;
        let (gx, gy) = (rg.x0 as f32, rg.y0 as f32);
        let vert = |x: f32, y: f32| ScreenVertex {
            pos: [x - 0.5, y - 0.5, 0.0, 1.0],
            col: 0xFFFF_FFFF,
            uv: [((x - gx) * su).min(umax), ((y - gy) * sv).min(vmax)],
        };
        let mut fan = [ScreenVertex::default(); 2 + 4 * (SEG + 1)];
        let mut n = 0usize;
        fan[n] = vert((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        n += 1;
        let cx = [x1 - r, x0 + r, x0 + r, x1 - r];
        let cy = [y1 - r, y1 - r, y0 + r, y0 + r];
        for c in 0..4 {
            for s in 0..=SEG {
                let a = (c as f32 + s as f32 / SEG as f32) * 1.570_796_4;
                fan[n] = vert(cx[c] + a.cos() * r, cy[c] + a.sin() * r);
                n += 1;
            }
        }
        fan[n] = fan[1];
        n += 1;

        let clip = RECT {
            left: pass.cx0.max(x0.floor()) as i32,
            top: pass.cy0.max(y0.floor()) as i32,
            right: pass.cx1.min(x1.ceil()) as i32,
            bottom: pass.cy1.min(y1.ceil()) as i32,
        };
        if !(clip.right > clip.left && clip.bottom > clip.top) {
            return false;
        }
        // SAFETY: live device; `fan` outlives the call (DrawPrimitiveUP copies it).
        unsafe {
            d.set_scissor_rect(&clip);
            d.set_fvf(SCREEN_FVF);
            d.set_texture(0, l.tex);
            d.set_sampler_state(0, D3DSAMP_MINFILTER, D3DTEXF_LINEAR);
            d.set_sampler_state(0, D3DSAMP_MAGFILTER, D3DTEXF_LINEAR);
            d.set_render_state(D3DRS_ALPHABLENDENABLE, 0); // the pyramid's alpha is the target's, not coverage
            let ok = succeeded(d.draw_primitive_up(D3DPT_TRIANGLEFAN, (n - 2) as u32, fan.as_ptr() as *const c_void,
                                                   core::mem::size_of::<ScreenVertex>() as u32));
            d.set_render_state(D3DRS_ALPHABLENDENABLE, 1);
            ok
        }
    }

    // ---- Viewports ----

    fn make_swap_chain(&self, s: &mut VpState) {
        if s.hwnd.is_null() || self.device.is_null() {
            return;
        }
        let mut pp = D3DPRESENT_PARAMETERS {
            Windowed: 1,
            SwapEffect: D3DSWAPEFFECT_DISCARD,
            BackBufferWidth: s.size.x.max(1.0) as u32,
            BackBufferHeight: s.size.y.max(1.0) as u32,
            BackBufferFormat: D3DFMT_UNKNOWN,
            hDeviceWindow: s.hwnd,
            EnableAutoDepthStencil: 0,
            PresentationInterval: D3DPRESENT_INTERVAL_IMMEDIATE,
            ..Default::default()
        };
        // SAFETY: live device.
        if !succeeded(unsafe { self.dev().create_additional_swap_chain(&mut pp, &mut s.swap) }) {
            s.swap = core::ptr::null_mut();
        }
    }

    fn vp_create(&mut self, vp: &mut Viewport) {
        if self.device.is_null() {
            return;
        }
        let state = Rc::new(RefCell::new(VpState { swap: core::ptr::null_mut(), hwnd: viewport_hwnd(vp), size: vp.size }));
        if !self.invalidated {
            self.make_swap_chain(&mut state.borrow_mut());
        }
        self.viewports.retain(|w| w.strong_count() > 0);
        self.viewports.push(Rc::downgrade(&state));
        vp.renderer_user_data = Some(Box::new(ViewportData(state)));
    }

    fn vp_set_size(&mut self, vp: &mut Viewport, size: Vec2) {
        let Some(d) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) else { return };
        let state = d.0.clone();
        let mut s = state.borrow_mut();
        // SAFETY: owned reference.
        unsafe { release(&mut s.swap) };
        s.size = size;
        s.hwnd = viewport_hwnd(vp);
        if !self.invalidated {
            self.make_swap_chain(&mut s);
        }
    }

    fn vp_render(&mut self, vp: &Viewport, dd: &DrawData<'_>) {
        let Some(vd) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) else { return };
        let swap = vd.0.borrow().swap;
        if swap.is_null() || self.device.is_null() || self.invalidated {
            return;
        }
        let dev = self.dev();
        let (mut rt, mut last_rt, mut last_ds): (VoidPtr, VoidPtr, VoidPtr) = (core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
        let own_scene;
        // SAFETY: live device and swap chain; references released below.
        unsafe {
            if !succeeded(swap_chain_get_back_buffer(swap, 0, D3DBACKBUFFER_TYPE_MONO, &mut rt)) || rt.is_null() {
                return;
            }
            dev.get_render_target(0, &mut last_rt);
            dev.get_depth_stencil_surface(&mut last_ds);
            dev.set_render_target(0, rt);
            dev.set_depth_stencil_surface(core::ptr::null_mut());
            // 1.x drew here without a scene; Direct3D 9 requires one.
            own_scene = succeeded(dev.begin_scene());
            if !vp.flags.has(ViewportFlags::NO_RENDERER_CLEAR) {
                dev.clear(D3DCLEAR_TARGET, d3dcolor_argb(255, 0, 0, 0), 1.0, 0);
            }
        }
        self.render_draw_data(dd);
        // SAFETY: as above.
        unsafe {
            if own_scene {
                dev.end_scene();
            }
            dev.set_render_target(0, last_rt);
            dev.set_depth_stencil_surface(last_ds);
            release(&mut rt);
            release(&mut last_rt);
            release(&mut last_ds);
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) { self.shutdown(); }
}

/// Marker stored in `PlatformIO::renderer_user_data` by
/// [`RendererDx9::install_viewport_callbacks`].
pub struct Dx9ViewportMarker(pub usize);

/// The Direct3D 9 implementation of [`Renderer`] (`VgRendererDX9`).
pub struct RendererDx9 {
    core: Rc<RefCell<Core>>,
}

impl Default for RendererDx9 {
    fn default() -> Self { RendererDx9 { core: Rc::new(RefCell::new(Core::new())) } }
}

impl RendererDx9 {
    /// The application's device (a borrowed `IDirect3DDevice9*`); AddRef'd by `init()`, released by `shutdown()`.
    pub fn set_device(&mut self, device: VoidPtr) { self.core.borrow_mut().pending_device = device; }

    /// Releases every `D3DPOOL_DEFAULT` resource. Call before `IDirect3DDevice9::Reset()`.
    pub fn invalidate_device_objects(&mut self) { self.core.borrow_mut().invalidate_device_objects(); }
    /// Recreates what `invalidate_device_objects()` released. Call after a successful `Reset()`.
    pub fn create_device_objects(&mut self) -> bool { self.core.borrow_mut().create_device_objects() }

    pub fn set_blur_enabled(&mut self, on: bool) { self.core.borrow_mut().blur_enabled = on; }
    pub fn blur_supported(&self) -> bool { self.core.borrow().blur_supported }
    pub fn blurs_drawn(&self) -> u64 { self.core.borrow().blurs_drawn }
    pub fn uses_32bit_indices(&self) -> bool { self.core.borrow().index32 }
    pub fn texture_count(&self) -> usize { self.core.borrow().textures.len() }
    pub fn device(&self) -> VoidPtr { self.core.borrow().device }
    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.core.borrow_mut().log) }

    /// One additional swap chain per OS window. Pair with the Win32 platform's
    /// `install_viewport_callbacks()`.
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.core.borrow().device.is_null() {
            return;
        }
        let io = ctx.platform_io_mut();
        io.renderer_user_data = Some(Box::new(Dx9ViewportMarker(Rc::as_ptr(&self.core) as usize)));
        let c = self.core.clone();
        io.renderer_create_window = Some(Box::new(move |vp: &mut Viewport| c.borrow_mut().vp_create(vp)));
        io.renderer_destroy_window = Some(Box::new(|vp: &mut Viewport| vp.renderer_user_data = None));
        let c = self.core.clone();
        io.renderer_set_window_size = Some(Box::new(move |vp: &mut Viewport, size: Vec2| c.borrow_mut().vp_set_size(vp, size)));
        let c = self.core.clone();
        io.renderer_render_window = Some(Box::new(move |vp: &Viewport, dd: &DrawData<'_>| c.borrow_mut().vp_render(vp, dd)));
        io.renderer_swap_buffers = Some(Box::new(|vp: &Viewport| {
            if let Some(d) = vp.renderer_user_data.as_ref().and_then(|b| b.downcast_ref::<ViewportData>()) {
                let swap = d.0.borrow().swap;
                if !swap.is_null() {
                    // SAFETY: live swap chain.
                    unsafe { swap_chain_present(swap, 0) };
                }
            }
        }));
    }

    /// Releases the viewport swap chains and removes the callbacks (the C++
    /// did this in `shutdown()` through the current context).
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().renderer_user_data.as_ref().and_then(|d| d.downcast_ref::<Dx9ViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.core) as usize);
        if !ours {
            return;
        }
        for vp in ctx.viewports_mut() {
            if vp.id != MAIN_VIEWPORT_ID {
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

impl Renderer for RendererDx9 {
    fn init(&mut self) -> bool { self.core.borrow_mut().init() }
    fn shutdown(&mut self) { self.core.borrow_mut().shutdown(); }
    /// Re-creates the device objects after `invalidate_device_objects()`.
    fn new_frame(&mut self) {
        let mut c = self.core.borrow_mut();
        if !c.device.is_null() && c.invalidated {
            let _ = c.create_device_objects();
        }
    }
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.core.borrow_mut().render_draw_data(draw_data); }
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId { self.core.borrow_mut().create_texture(width, height, rgba) }
    fn destroy_texture(&mut self, id: TextureId) { self.core.borrow_mut().destroy_texture(id); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_and_vertex_layout() {
        assert_eq!(to_argb(0x8040_2010), 0x8010_2040);
        assert_eq!(to_argb(0xFF00_00FF), 0xFFFF_0000);
        assert_eq!(core::mem::size_of::<Vertex>(), 24);
        assert_eq!(core::mem::size_of::<ScreenVertex>(), 28);
    }

    #[test]
    fn projection_has_half_texel_offset() {
        let m = projection(Vec2::new(0.0, 0.0), Vec2::new(100.0, 50.0), Vec2::new(1.0, 1.0));
        // x = 0.5 maps to -1, x = 100.5 to +1.
        assert!((0.5 * m.m[0][0] + m.m[3][0] + 1.0).abs() < 1e-6);
        assert!((100.5 * m.m[0][0] + m.m[3][0] - 1.0).abs() < 1e-6);
        // y = 0.5 maps to +1 (top), y = 50.5 to -1.
        assert!((0.5 * m.m[1][1] + m.m[3][1] - 1.0).abs() < 1e-6);
        assert!((50.5 * m.m[1][1] + m.m[3][1] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn renderer_without_device_is_inert() {
        let mut r = RendererDx9::default();
        assert!(!r.init());
        assert_eq!(r.take_log(), vec!["dx9: set_device() before init()".to_string()]);
        assert_eq!(r.create_texture(1, 1, &[0; 4]), TextureId::NONE);
        r.shutdown();
    }
}
