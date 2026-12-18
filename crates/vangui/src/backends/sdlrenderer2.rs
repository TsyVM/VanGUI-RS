//! SDL_Renderer (SDL 2) renderer backend (port of
//! `backends/sdlrenderer2/vg_renderer_sdlrenderer2.vg`).
//!
//! Draws through SDL's 2D renderer (`SDL_RenderGeometryRaw`, SDL 2.0.18+), so
//! it runs wherever SDL_Renderer does: Direct3D, Metal, OpenGL or SDL's
//! software rasterizer. No shaders or graphics-API code of its own.
//!
//! ```ignore
//! let mut r = RendererSdlRenderer2::new(sdl.clone());
//! r.renderer = my_sdl_renderer;  r.init();
//! ... ctx.render(); r.render_draw_data(&ctx.draw_data()); SDL_RenderPresent(my_sdl_renderer);
//! ```
//!
//! Backdrop blur is not available through SDL_Renderer: blur commands show
//! their tint only, or run the application's blur handler
//! ([`RendererSdlRenderer2::render_draw_data_with_blur`], C++ `run_blur_handler`).
//!
//! C++ → Rust: `create_texture` also refuses a pixel buffer shorter than
//! `width * height * 4`; a command whose vertex offset is past its list is
//! skipped, as in C++.

use core::ffi::{c_int, c_void};
use core::mem::{offset_of, size_of};
use std::collections::HashSet;
use std::rc::Rc;

use vangui::draw::draw_list::{DrawCallback, SamplerFilter};
use vangui::effects::draw::BlurHandler;
use vangui::platform::Renderer;
use vangui::{DrawData, DrawIdx, DrawVert, TextureId, Vec2};

pub use crate::backends::sys::sdl2::Sdl2;
use crate::backends::sys::sdl2::*;

/// The SDL_Renderer 2 implementation of [`Renderer`] (`VgRendererSDLRenderer2`).
pub struct RendererSdlRenderer2 {
    /// The SDL renderer to draw with (`SDL_Renderer*` of the same SDL). Must be set before `init()`.
    pub renderer: SdlRenderer,
    sdl: Rc<Sdl2>,
    textures: HashSet<usize>,
    log: Vec<String>,
}

impl RendererSdlRenderer2 {
    pub fn new(sdl: Rc<Sdl2>) -> RendererSdlRenderer2 {
        RendererSdlRenderer2 { renderer: core::ptr::null_mut(), sdl, textures: HashSet::new(), log: Vec::new() }
    }

    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    fn setup_render_state(&self) {
        // SAFETY: our renderer.
        unsafe {
            (self.sdl.api.SDL_RenderSetViewport)(self.renderer, core::ptr::null());
            (self.sdl.api.SDL_RenderSetClipRect)(self.renderer, core::ptr::null());
        }
    }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        if self.renderer.is_null() {
            return;
        }
        let api = &self.sdl.api;
        // A renderer with its own scale (SDL_RenderSetScale) already maps
        // window units to pixels; otherwise apply the framebuffer scale.
        let (mut rsx, mut rsy) = (1.0f32, 1.0f32);
        // SAFETY: our renderer.
        unsafe { (api.SDL_RenderGetScale)(self.renderer, &mut rsx, &mut rsy) };
        let scale = Vec2::new(if rsx == 1.0 { dd.framebuffer_scale.x } else { 1.0 }, if rsy == 1.0 { dd.framebuffer_scale.y } else { 1.0 });
        let fb_w = dd.display_size.x * scale.x;
        let fb_h = dd.display_size.y * scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }

        let (mut old_viewport, mut old_clip) = (SDL_Rect::default(), SDL_Rect::default());
        // SAFETY: our renderer; local rects.
        let clip_set = unsafe {
            let set = (api.SDL_RenderIsClipEnabled)(self.renderer) == SDL_TRUE;
            (api.SDL_RenderGetViewport)(self.renderer, &mut old_viewport);
            (api.SDL_RenderGetClipRect)(self.renderer, &mut old_clip);
            set
        };
        self.setup_render_state();

        let off = dd.display_pos;
        let stride = size_of::<DrawVert>() as c_int;
        for list in &dd.draw_lists {
            let (vtx, idx) = (list.vertices(), list.indices());
            if vtx.is_empty() || idx.is_empty() {
                continue;
            }
            let mut nearest = false; // DrawList::add_sampler_filter; every list starts linear
            for cmd in list.commands() {
                match cmd.callback {
                    Some(DrawCallback::Sampler(filter)) => {
                        nearest = filter == SamplerFilter::Nearest;
                        continue;
                    }
                    Some(DrawCallback::Blur(_)) => {
                        // Tint only, or the application's handler.
                        if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                            h(list, cmd, req);
                            self.setup_render_state();
                        }
                        continue;
                    }
                    Some(DrawCallback::User(u)) => {
                        (u.func)(cmd, u.user_data);
                        self.setup_render_state();
                        continue;
                    }
                    None => {}
                }
                if cmd.elem_count == 0 || cmd.idx_offset as usize + cmd.elem_count as usize > idx.len() {
                    continue;
                }
                if cmd.vtx_offset as usize >= vtx.len() {
                    continue;
                }
                let x0 = ((cmd.clip_rect.min.x - off.x) * scale.x).max(0.0);
                let y0 = ((cmd.clip_rect.min.y - off.y) * scale.y).max(0.0);
                let x1 = ((cmd.clip_rect.max.x - off.x) * scale.x).min(fb_w);
                let y1 = ((cmd.clip_rect.max.y - off.y) * scale.y).min(fb_h);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let r = SDL_Rect { x: x0 as c_int, y: y0 as c_int, w: (x1 - x0) as c_int, h: (y1 - y0) as c_int };
                let base = &vtx[cmd.vtx_offset as usize..];
                let bytes = base.as_ptr() as *const u8;
                let tex = cmd.texture_id.0 as usize as SdlTexture;
                // SAFETY (block): our renderer; the attribute pointers stride
                // through `base` (count vertices), and the index range was checked.
                unsafe {
                    (api.SDL_RenderSetClipRect)(self.renderer, &r);
                    if !tex.is_null() && nearest {
                        (api.SDL_SetTextureScaleMode)(tex, SDL_ScaleModeNearest); // our textures are linear
                    }
                    (api.SDL_RenderGeometryRaw)(self.renderer, tex, bytes.add(offset_of!(DrawVert, pos)) as *const f32, stride,
                                                bytes.add(offset_of!(DrawVert, col)) as *const SDL_Color, stride,
                                                bytes.add(offset_of!(DrawVert, uv)) as *const f32, stride, base.len() as c_int,
                                                idx.as_ptr().add(cmd.idx_offset as usize) as *const c_void, cmd.elem_count as c_int,
                                                size_of::<DrawIdx>() as c_int);
                    if !tex.is_null() && nearest {
                        (api.SDL_SetTextureScaleMode)(tex, SDL_ScaleModeLinear);
                    }
                }
            }
        }
        // SAFETY: our renderer; local rects.
        unsafe {
            (api.SDL_RenderSetViewport)(self.renderer, &old_viewport);
            (api.SDL_RenderSetClipRect)(self.renderer, if clip_set { &old_clip } else { core::ptr::null() });
        }
    }
}

impl Renderer for RendererSdlRenderer2 {
    fn init(&mut self) -> bool { !self.renderer.is_null() }

    fn shutdown(&mut self) {
        for &t in &self.textures {
            // SAFETY: a texture we created.
            unsafe { (self.sdl.api.SDL_DestroyTexture)(t as SdlTexture) };
        }
        self.textures.clear();
    }

    fn new_frame(&mut self) {}

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.renderer.is_null() || width == 0 || height == 0 || width > 16384 || height > 16384
            || pixels.len() < width as usize * height as usize * 4
        {
            return TextureId::NONE;
        }
        let api = &self.sdl.api;
        // SAFETY (block): our renderer; `pixels` holds width * height RGBA texels.
        unsafe {
            let t = (api.SDL_CreateTexture)(self.renderer, SDL_PIXELFORMAT_RGBA32, SDL_TEXTUREACCESS_STATIC, width as c_int, height as c_int);
            if t.is_null() {
                self.log.push(format!("sdlrenderer2: SDL_CreateTexture failed: {}", self.sdl.error()));
                return TextureId::NONE;
            }
            (api.SDL_UpdateTexture)(t, core::ptr::null(), pixels.as_ptr() as *const c_void, (width * 4) as c_int);
            (api.SDL_SetTextureBlendMode)(t, SDL_BLENDMODE_BLEND);
            (api.SDL_SetTextureScaleMode)(t, SDL_ScaleModeLinear); // SDL 2.0.12+
            self.textures.insert(t as usize);
            TextureId(t as usize as u64)
        }
    }

    fn destroy_texture(&mut self, id: TextureId) {
        let t = id.0 as usize;
        if t != 0 && self.textures.remove(&t) {
            // SAFETY: only ours, each once.
            unsafe { (self.sdl.api.SDL_DestroyTexture)(t as SdlTexture) };
        }
    }
}
