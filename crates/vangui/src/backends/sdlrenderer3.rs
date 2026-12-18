//! SDL_Renderer (SDL 3) renderer backend (port of
//! `backends/sdlrenderer3/vg_renderer_sdlrenderer3.vg`).
//!
//! Draws through SDL3's 2D renderer (`SDL_RenderGeometryRaw`), so it runs
//! wherever SDL_Renderer does: Direct3D, Metal, OpenGL, Vulkan, the SDL GPU API
//! or SDL's software rasterizer. No shaders or graphics-API code of its own.
//! SDL 3 takes float colours: each command's vertex colours are converted
//! once into a reused buffer.
//!
//! ```ignore
//! let mut r = RendererSdlRenderer3::new(sdl.clone());
//! r.renderer = my_sdl_renderer;  r.init();
//! ... ctx.render(); r.render_draw_data(&ctx.draw_data()); SDL_RenderPresent(my_sdl_renderer);
//! ```
//!
//! Backdrop blur is not available through SDL_Renderer: blur commands show
//! their tint only, or run the application's blur handler
//! ([`RendererSdlRenderer3::render_draw_data_with_blur`], C++ `run_blur_handler`).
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

pub use crate::backends::sys::sdl3::Sdl3;
use crate::backends::sys::sdl3::*;

/// The SDL_Renderer 2 implementation of [`Renderer`] (`VgRendererSDLRenderer3`).
pub struct RendererSdlRenderer3 {
    /// The SDL renderer to draw with (`SDL_Renderer*` of the same SDL). Must be set before `init()`.
    pub renderer: SdlRenderer,
    sdl: Rc<Sdl3>,
    textures: HashSet<usize>,
    colors: Vec<SDL_FColor>,
    log: Vec<String>,
}

impl RendererSdlRenderer3 {
    pub fn new(sdl: Rc<Sdl3>) -> RendererSdlRenderer3 {
        RendererSdlRenderer3 { renderer: core::ptr::null_mut(), sdl, textures: HashSet::new(), colors: Vec::new(), log: Vec::new() }
    }

    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    fn setup_render_state(&self) {
        // SAFETY: our renderer.
        unsafe {
            (self.sdl.api.SDL_SetRenderViewport)(self.renderer, core::ptr::null());
            (self.sdl.api.SDL_SetRenderClipRect)(self.renderer, core::ptr::null());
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
        // A renderer with its own scale (SDL_SetRenderScale) already maps
        // window units to pixels; otherwise apply the framebuffer scale.
        let (mut rsx, mut rsy) = (1.0f32, 1.0f32);
        // SAFETY: our renderer.
        unsafe { (api.SDL_GetRenderScale)(self.renderer, &mut rsx, &mut rsy) };
        let scale = Vec2::new(if rsx == 1.0 { dd.framebuffer_scale.x } else { 1.0 }, if rsy == 1.0 { dd.framebuffer_scale.y } else { 1.0 });
        let fb_w = dd.display_size.x * scale.x;
        let fb_h = dd.display_size.y * scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }

        let (mut old_viewport, mut old_clip) = (SDL_Rect::default(), SDL_Rect::default());
        // SAFETY: our renderer; local rects.
        let (viewport_set, clip_set) = unsafe {
            let vs = (api.SDL_RenderViewportSet)(self.renderer);
            let cs = (api.SDL_RenderClipEnabled)(self.renderer);
            (api.SDL_GetRenderViewport)(self.renderer, &mut old_viewport);
            (api.SDL_GetRenderClipRect)(self.renderer, &mut old_clip);
            (vs, cs)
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
                // SDL3 takes float colours: convert this command's vertices once.
                self.colors.clear();
                self.colors.extend(base.iter().map(|v| {
                    // SAFETY: the colour's 4 bytes as they lie in memory (what C++ reads).
                    let c: [u8; 4] = unsafe { (&v.col as *const vangui::Color as *const [u8; 4]).read_unaligned() };
                    SDL_FColor { r: f32::from(c[0]) / 255.0, g: f32::from(c[1]) / 255.0, b: f32::from(c[2]) / 255.0, a: f32::from(c[3]) / 255.0 }
                }));
                // SAFETY (block): our renderer; the attribute pointers stride
                // through `base` (count vertices), and the index range was checked.
                unsafe {
                    (api.SDL_SetRenderClipRect)(self.renderer, &r);
                    if !tex.is_null() && nearest {
                        (api.SDL_SetTextureScaleMode)(tex, SDL_SCALEMODE_NEAREST); // our textures are linear
                    }
                    (api.SDL_RenderGeometryRaw)(self.renderer, tex, bytes.add(offset_of!(DrawVert, pos)) as *const f32, stride,
                                                self.colors.as_ptr(), size_of::<SDL_FColor>() as c_int,
                                                bytes.add(offset_of!(DrawVert, uv)) as *const f32, stride, base.len() as c_int,
                                                idx.as_ptr().add(cmd.idx_offset as usize) as *const c_void, cmd.elem_count as c_int,
                                                size_of::<DrawIdx>() as c_int);
                    if !tex.is_null() && nearest {
                        (api.SDL_SetTextureScaleMode)(tex, SDL_SCALEMODE_LINEAR);
                    }
                }
            }
        }
        // SAFETY: our renderer; local rects.
        unsafe {
            (api.SDL_SetRenderViewport)(self.renderer, if viewport_set { &old_viewport } else { core::ptr::null() });
            (api.SDL_SetRenderClipRect)(self.renderer, if clip_set { &old_clip } else { core::ptr::null() });
        }
    }
}

impl Renderer for RendererSdlRenderer3 {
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
                self.log.push(format!("sdlrenderer3: SDL_CreateTexture failed: {}", self.sdl.error()));
                return TextureId::NONE;
            }
            (api.SDL_UpdateTexture)(t, core::ptr::null(), pixels.as_ptr() as *const c_void, (width * 4) as c_int);
            (api.SDL_SetTextureBlendMode)(t, SDL_BLENDMODE_BLEND);
            (api.SDL_SetTextureScaleMode)(t, SDL_SCALEMODE_LINEAR); 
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
