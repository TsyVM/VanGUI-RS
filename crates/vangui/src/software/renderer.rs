//! The CPU renderer (port of `backends/software/vg_renderer_software.{h,vg}`).
//!
//! Rasterizes [`DrawData`] into an RGBA8 framebuffer with no GPU and no
//! dependencies: edge functions with the top-left fill rule, sampling at pixel
//! centres, barycentric interpolation of UV and colour, bilinear (or nearest)
//! texture sampling and straight-alpha "over" blending — the same math as the
//! GPU backends. Backdrop-blur commands run the shared pipeline of
//! [`vangui::draw::blur`]. The arithmetic follows the C++ statement by
//! statement, so both produce the same pixels for the same draw data.
//!
//! ```
//! use vangui::{Context, Vec2};
//! use vangui::software::SoftwareRenderer;
//!
//! let mut ctx = Context::new();
//! ctx.set_display_size(Vec2::new(320.0, 200.0));
//! let mut r = SoftwareRenderer::new();
//! r.resize(320, 200);
//! r.upload_font_atlas(ctx.font_atlas_mut());
//! ctx.new_frame();
//! ctx.text("hello");
//! ctx.render();
//! r.new_frame();
//! r.render_draw_data(&ctx.draw_data());
//! assert!(r.triangles_drawn() > 0);
//! ```

use crate::software::image::Image;
use crate::software::png::{self, PngError};
use std::collections::HashMap;
use std::path::Path;
use vangui::draw::blur;
use vangui::platform::Renderer;
use vangui::{BlurRequest, Color, DrawCallback, DrawData, DrawList, DrawVert, FontAtlas, SamplerFilter, TextureId, Vec2};

/// Largest framebuffer or texture side.
pub const MAX_SIDE: u32 = 16384;

struct Texture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

#[inline]
fn texel(px: &[u8], w: u32, h: u32, x: i32, y: i32) -> Rgba {
    let x = x.clamp(0, w as i32 - 1);
    let y = y.clamp(0, h as i32 - 1);
    let i = (y as usize * w as usize + x as usize) * 4;
    let p = &px[i..i + 4];
    const K: f32 = 1.0 / 255.0;
    Rgba { r: p[0] as f32 * K, g: p[1] as f32 * K, b: p[2] as f32 * K, a: p[3] as f32 * K }
}

#[inline]
fn bilinear(px: &[u8], w: u32, h: u32, u: f32, v: f32) -> Rgba {
    let x = u * w as f32 - 0.5;
    let y = v * h as f32 - 0.5;
    let fx = x.floor();
    let fy = y.floor();
    let tx = x - fx;
    let ty = y - fy;
    let ix = fx as i32;
    let iy = fy as i32;
    let a = texel(px, w, h, ix, iy);
    let b = texel(px, w, h, ix + 1, iy);
    let c = texel(px, w, h, ix, iy + 1);
    let d = texel(px, w, h, ix + 1, iy + 1);
    let mix = |p: f32, q: f32, r: f32, s: f32| (p * (1.0 - tx) + q * tx) * (1.0 - ty) + (r * (1.0 - tx) + s * tx) * ty;
    Rgba { r: mix(a.r, b.r, c.r, d.r), g: mix(a.g, b.g, c.g, d.g), b: mix(a.b, b.b, c.b, d.b), a: mix(a.a, b.a, c.a, d.a) }
}

#[inline]
fn nearest(px: &[u8], w: u32, h: u32, u: f32, v: f32) -> Rgba {
    texel(px, w, h, (u * w as f32).floor() as i32, (v * h as f32).floor() as i32)
}

#[inline]
fn sample_tex(point: bool, t: &Texture, u: f32, v: f32) -> Rgba {
    if !u.is_finite() || !v.is_finite() {
        return texel(&t.rgba, t.w, t.h, 0, 0);
    }
    if point { nearest(&t.rgba, t.w, t.h, u, v) } else { bilinear(&t.rgba, t.w, t.h, u, v) }
}

#[inline]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 { (bx - ax) * (py - ay) - (by - ay) * (px - ax) }

#[inline]
fn min3(a: f32, b: f32, c: f32) -> f32 {
    let mut m = a;
    if b < m { m = b; }
    if c < m { m = c; }
    m
}

#[inline]
fn max3(a: f32, b: f32, c: f32) -> f32 {
    let mut m = a;
    if m < b { m = b; }
    if m < c { m = c; }
    m
}

#[inline]
fn to_rgba(k: Color) -> Rgba {
    Rgba { r: k.r() as f32 / 255.0, g: k.g() as f32 / 255.0, b: k.b() as f32 / 255.0, a: k.a() as f32 / 255.0 }
}

/// The software renderer (`VgRendererSoftware`).
pub struct SoftwareRenderer {
    width: u32,
    height: u32,
    framebuffer: Vec<u8>,
    textures: HashMap<u64, Texture>,
    next_texture: u64,
    clear_color: Color,
    triangles: u64,
    blurs: u64,
    blur_enabled: bool,
    /// Current sampler filter (`DrawList::add_sampler_filter`).
    nearest: bool,
    blur_a: Vec<f32>,
    blur_b: Vec<f32>,
}

impl Default for SoftwareRenderer {
    fn default() -> Self { SoftwareRenderer::new() }
}

impl SoftwareRenderer {
    /// A renderer with no framebuffer yet (call [`resize`](Self::resize)).
    pub fn new() -> SoftwareRenderer {
        SoftwareRenderer {
            width: 0,
            height: 0,
            framebuffer: Vec::new(),
            textures: HashMap::new(),
            next_texture: 1,
            clear_color: Color::rgba(20, 22, 28, 255),
            triangles: 0,
            blurs: 0,
            blur_enabled: true,
            nearest: false,
            blur_a: Vec::new(),
            blur_b: Vec::new(),
        }
    }

    /// Always succeeds (nothing to acquire).
    pub fn init(&mut self) -> bool { true }

    /// Frees the textures and the framebuffer.
    pub fn shutdown(&mut self) {
        self.textures.clear();
        self.framebuffer.clear();
        self.width = 0;
        self.height = 0;
    }

    /// Sets the framebuffer size (clamped to [`MAX_SIDE`]) and clears it to transparent black.
    pub fn resize(&mut self, w: u32, h: u32) {
        self.width = w.min(MAX_SIDE);
        self.height = h.min(MAX_SIDE);
        self.framebuffer = vec![0u8; self.width as usize * self.height as usize * 4];
    }

    /// Clears the framebuffer to the clear colour and resets the counters.
    pub fn new_frame(&mut self) {
        self.triangles = 0;
        self.blurs = 0;
        let c = [self.clear_color.r(), self.clear_color.g(), self.clear_color.b(), self.clear_color.a()];
        for px in self.framebuffer.chunks_exact_mut(4) {
            px.copy_from_slice(&c);
        }
    }

    /// Creates a texture from RGBA8 pixels; [`TextureId::NONE`] when the
    /// arguments do not describe one.
    pub fn create_texture(&mut self, w: u32, h: u32, rgba: &[u8]) -> TextureId {
        let n = w as usize * h as usize * 4;
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || rgba.len() < n {
            return TextureId::NONE;
        }
        let id = self.next_texture;
        self.next_texture += 1;
        self.textures.insert(id, Texture { w, h, rgba: rgba[..n].to_vec() });
        TextureId(id)
    }

    /// Frees a texture (unknown ids are ignored).
    pub fn destroy_texture(&mut self, id: TextureId) { self.textures.remove(&id.0); }

    /// Stores pixels under an id chosen by the caller (replacing any texture
    /// with that id). Lets this renderer draw lists built for another
    /// renderer: register that renderer's font-atlas id here, then render.
    pub fn register_texture(&mut self, id: TextureId, w: u32, h: u32, rgba: &[u8]) -> bool {
        let n = w as usize * h as usize * 4;
        if id == TextureId::NONE || w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || rgba.len() < n {
            return false;
        }
        self.textures.insert(id.0, Texture { w, h, rgba: rgba[..n].to_vec() });
        true
    }

    /// Number of live textures.
    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// Colour [`new_frame`](Self::new_frame) clears to (default `(20, 22, 28, 255)`).
    pub fn set_clear_color(&mut self, c: Color) { self.clear_color = c; }

    /// Builds the atlas if needed, uploads it and assigns its texture id.
    pub fn upload_font_atlas(&mut self, atlas: &mut FontAtlas) {
        if !atlas.is_built() {
            let _ = atlas.build();
        }
        if atlas.tex_id() != TextureId::NONE {
            self.destroy_texture(atlas.tex_id());
        }
        let id = self.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data());
        atlas.set_tex_id(id);
    }

    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    /// The framebuffer: RGBA8, row-major.
    pub fn pixels(&self) -> &[u8] { &self.framebuffer }

    /// One framebuffer pixel (transparent black outside).
    pub fn pixel(&self, x: u32, y: u32) -> Color {
        if x >= self.width || y >= self.height {
            return Color(0);
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let f = &self.framebuffer;
        Color::rgba(f[i], f[i + 1], f[i + 2], f[i + 3])
    }

    /// Triangles with a non-empty bounding box drawn since `new_frame`.
    pub fn triangles_drawn(&self) -> u64 { self.triangles }
    /// Backdrop blurs applied since `new_frame`.
    pub fn blurs_drawn(&self) -> u64 { self.blurs }
    /// Backdrop blur is on by default; turn it off to get the tint-only look.
    pub fn set_blur_enabled(&mut self, on: bool) { self.blur_enabled = on; }

    /// The framebuffer as PNG bytes.
    pub fn encode_png(&self) -> Vec<u8> { png::encode_png_rgba(&self.framebuffer, self.width, self.height) }

    /// Writes the framebuffer as a PNG file.
    pub fn write_png(&self, path: impl AsRef<Path>) -> Result<(), PngError> {
        if self.framebuffer.is_empty() {
            return Err(PngError::EmptyImage);
        }
        std::fs::write(path, self.encode_png())?;
        Ok(())
    }

    /// A copy of the framebuffer (1.x `CaptureFrame` / `RasterizeDrawData` result).
    pub fn to_image(&self) -> Image { Image { width: self.width, height: self.height, rgba: self.framebuffer.clone() } }

    // -----------------------------------------------------------------------
    // Rasterization
    // -----------------------------------------------------------------------

    /// Rasterizes one triangle into `fb` (`width` pixels a row); false when
    /// it covers no pixel box (it is then not counted).
    fn draw_triangle(fb: &mut [u8], width: u32, point: bool, v0: &DrawVert, v1: &DrawVert, v2: &DrawVert, tex: Option<&Texture>,
                     cx0: i32, cy0: i32, cx1: i32, cy1: i32) -> bool {
        let mut area = edge(v0.pos.x, v0.pos.y, v1.pos.x, v1.pos.y, v2.pos.x, v2.pos.y);
        // `!(>=)` also drops NaN geometry, which C++ rasterizes as garbage.
        if area.is_nan() || area.abs() < 1e-8 {
            return false;
        }
        let a = v0;
        let (mut b, mut c) = (v1, v2);
        if area < 0.0 {
            core::mem::swap(&mut b, &mut c); // normalize winding
            area = -area;
        }

        let x0 = cx0.max(min3(a.pos.x, b.pos.x, c.pos.x).floor() as i32);
        let y0 = cy0.max(min3(a.pos.y, b.pos.y, c.pos.y).floor() as i32);
        let x1 = cx1.min(max3(a.pos.x, b.pos.x, c.pos.x).ceil() as i32);
        let y1 = cy1.min(max3(a.pos.y, b.pos.y, c.pos.y).ceil() as i32);
        if x0 >= x1 || y0 >= y1 {
            return false;
        }

        let inv = 1.0 / area;
        let (ca, cb, cc) = (to_rgba(a.col), to_rgba(b.col), to_rgba(c.col));
        let flat = a.col == b.col && b.col == c.col;
        let uv_const = a.uv == b.uv && b.uv == c.uv;
        let mut tconst = Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
        if let Some(t) = tex {
            if uv_const {
                tconst = sample_tex(point, t, a.uv.x, a.uv.y);
            }
        }

        // Top-left rule bias: pixels exactly on a right/bottom edge are excluded.
        let bias = |p: Vec2, q: Vec2| -> f32 {
            let dy = q.y - p.y;
            let dx = q.x - p.x;
            let top_left = dy > 0.0 || (dy == 0.0 && dx < 0.0);
            if top_left { 0.0 } else { -1e-6 }
        };
        let b0 = bias(b.pos, c.pos);
        let b1 = bias(c.pos, a.pos);
        let b2 = bias(a.pos, b.pos);

        let stride = width as usize * 4;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = &mut fb[y as usize * stride..(y as usize + 1) * stride];
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let w0 = edge(b.pos.x, b.pos.y, c.pos.x, c.pos.y, px, py);
                let w1 = edge(c.pos.x, c.pos.y, a.pos.x, a.pos.y, px, py);
                let w2 = edge(a.pos.x, a.pos.y, b.pos.x, b.pos.y, px, py);
                if w0 + b0 < 0.0 || w1 + b1 < 0.0 || w2 + b2 < 0.0 {
                    continue;
                }
                let (l0, l1, l2) = (w0 * inv, w1 * inv, w2 * inv);
                let mut s = if flat {
                    ca
                } else {
                    Rgba {
                        r: ca.r * l0 + cb.r * l1 + cc.r * l2,
                        g: ca.g * l0 + cb.g * l1 + cc.g * l2,
                        b: ca.b * l0 + cb.b * l1 + cc.b * l2,
                        a: ca.a * l0 + cb.a * l1 + cc.a * l2,
                    }
                };
                if let Some(t) = tex {
                    let tv = if uv_const {
                        tconst
                    } else {
                        sample_tex(point, t, a.uv.x * l0 + b.uv.x * l1 + c.uv.x * l2, a.uv.y * l0 + b.uv.y * l1 + c.uv.y * l2)
                    };
                    s = Rgba { r: s.r * tv.r, g: s.g * tv.g, b: s.b * tv.b, a: s.a * tv.a };
                }
                if s.a <= 0.0 {
                    continue;
                }
                let d = &mut row[x as usize * 4..x as usize * 4 + 4];
                let ia = 1.0 - s.a;
                d[0] = (s.r * s.a * 255.0 + d[0] as f32 * ia + 0.5).clamp(0.0, 255.0) as u8;
                d[1] = (s.g * s.a * 255.0 + d[1] as f32 * ia + 0.5).clamp(0.0, 255.0) as u8;
                d[2] = (s.b * s.a * 255.0 + d[2] as f32 * ia + 0.5).clamp(0.0, 255.0) as u8;
                d[3] = (s.a * 255.0 + d[3] as f32 * ia + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
        true
    }

    /// Draws a frame's lists into the framebuffer (call
    /// [`new_frame`](Self::new_frame) first to clear it). Clip-rect
    /// coordinates past the `i32` range saturate (C++ takes them as
    /// `INT_MIN`).
    pub fn render_draw_data(&mut self, dd: &DrawData<'_>) {
        if self.framebuffer.is_empty() {
            return;
        }
        let scale = dd.framebuffer_scale;
        let off = dd.display_pos;
        for list in &dd.draw_lists {
            self.render_list(list, off, scale);
        }
    }

    fn render_list(&mut self, list: &DrawList, off: Vec2, scale: Vec2) {
        let vtx = list.vertices();
        let idx = list.indices();
        self.nearest = false; // every list starts linear
        for cmd in list.commands() {
            if let Some(filter) = DrawList::sampler_command(cmd) {
                self.nearest = filter == SamplerFilter::Nearest;
                continue;
            }
            if DrawList::is_blur_command(cmd) {
                if let Some(req) = list.blur_request(cmd) {
                    if self.blur_enabled {
                        self.apply_blur(req, off, scale);
                    }
                }
                continue;
            }
            if let Some(DrawCallback::User(cb)) = cmd.callback {
                (cb.func)(cmd, cb.user_data);
                continue;
            }
            if cmd.elem_count == 0 {
                continue;
            }
            let cx0 = 0.max(((cmd.clip_rect.min.x - off.x) * scale.x) as i32);
            let cy0 = 0.max(((cmd.clip_rect.min.y - off.y) * scale.y) as i32);
            let cx1 = (self.width as i32).min(((cmd.clip_rect.max.x - off.x) * scale.x).ceil() as i32);
            let cy1 = (self.height as i32).min(((cmd.clip_rect.max.y - off.y) * scale.y).ceil() as i32);
            if cx0 >= cx1 || cy0 >= cy1 {
                continue;
            }
            let tex = self.textures.get(&cmd.texture_id.0);
            let end = core::cmp::min(cmd.idx_offset as usize + cmd.elem_count as usize, idx.len());
            let vo = cmd.vtx_offset as usize;
            let mut i = cmd.idx_offset as usize;
            while i + 2 < end {
                let (i0, i1, i2) = (idx[i] as usize + vo, idx[i + 1] as usize + vo, idx[i + 2] as usize + vo);
                i += 3;
                if i0 >= vtx.len() || i1 >= vtx.len() || i2 >= vtx.len() {
                    continue; // defensive
                }
                let mut a = vtx[i0];
                let mut b = vtx[i1];
                let mut c = vtx[i2];
                for v in [&mut a, &mut b, &mut c] {
                    v.pos = Vec2::new((v.pos.x - off.x) * scale.x, (v.pos.y - off.y) * scale.y);
                }
                if Self::draw_triangle(&mut self.framebuffer, self.width, self.nearest, &a, &b, &c, tex, cx0, cy0, cx1, cy1) {
                    self.triangles += 1;
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Backdrop blur — the same pipeline as the GPU backends (`vg_blur.h`):
    // copy the region behind the panel, box-downsample by a power of two,
    // separable Gaussian, then composite back through the rounded-rect mask
    // with bilinear upsampling and saturation.
    // -----------------------------------------------------------------------
    fn apply_blur(&mut self, req: &BlurRequest, display_pos: Vec2, scale: Vec2) {
        let (fb_w, fb_h) = (self.width as i32, self.height as i32);
        let Some(pass) = blur::make_pass(req, display_pos, scale, fb_w, fb_h) else { return };
        if pass.sigma < 0.3 && pass.saturation == 1.0 {
            return; // nothing visible to do
        }
        let Some(reg) = blur::region_for(pass.x0, pass.y0, pass.x1, pass.y1, blur::margin(pass.sigma), fb_w, fb_h) else {
            return;
        };
        let f = blur::downsample(pass.sigma);
        let (rw, rh) = (reg.x1 - reg.x0, reg.y1 - reg.y0);
        let sw = 1.max((rw + f - 1) / f);
        let sh = 1.max((rh + f - 1) / f);
        let n = sw as usize * sh as usize * 4;
        self.blur_a.clear();
        self.blur_a.resize(n, 0.0);
        self.blur_b.clear();
        self.blur_b.resize(n, 0.0);
        let width = self.width as usize;

        // 1. Copy + box-downsample (straight RGBA, 0..1).
        for y in 0..sh {
            for x in 0..sw {
                let mut acc = [0.0f32; 4];
                let mut cnt = 0i32;
                'rows: for dy in 0..f {
                    let py = reg.y0 + y * f + dy;
                    if py >= reg.y1 {
                        break 'rows;
                    }
                    for dx in 0..f {
                        let px = reg.x0 + x * f + dx;
                        if px >= reg.x1 {
                            break;
                        }
                        let s = (py as usize * width + px as usize) * 4;
                        for (a, &v) in acc.iter_mut().zip(&self.framebuffer[s..s + 4]) {
                            *a += v as f32;
                        }
                        cnt += 1;
                    }
                }
                let d = (y as usize * sw as usize + x as usize) * 4;
                for (o, &a) in self.blur_a[d..d + 4].iter_mut().zip(&acc) {
                    *o = a / (255.0 * cnt.max(1) as f32);
                }
            }
        }

        // 2. Separable Gaussian at sigma / f (clamp-to-edge).
        let s = pass.sigma / f as f32;
        if s >= 0.3 {
            let reach = ((s * 3.0).ceil() as i32).min(63);
            let mut w = [0.0f32; 64];
            let mut sum = 0.0f32;
            for i in 0..=reach {
                w[i as usize] = (-0.5 * (i * i) as f32 / (s * s)).exp();
                sum += if i == 0 { w[i as usize] } else { 2.0 * w[i as usize] };
            }
            for i in 0..=reach {
                w[i as usize] /= sum;
            }
            let pass1d = |src: &[f32], dst: &mut [f32], horizontal: bool| {
                for y in 0..sh {
                    for x in 0..sw {
                        let mut acc = [0.0f32; 4];
                        for k in -reach..=reach {
                            let sx = if horizontal { (x + k).clamp(0, sw - 1) } else { x };
                            let sy = if horizontal { y } else { (y + k).clamp(0, sh - 1) };
                            let p = (sy as usize * sw as usize + sx as usize) * 4;
                            let wk = w[k.unsigned_abs() as usize];
                            for c in 0..4 {
                                acc[c] += src[p + c] * wk;
                            }
                        }
                        let d = (y as usize * sw as usize + x as usize) * 4;
                        dst[d..d + 4].copy_from_slice(&acc);
                    }
                }
            };
            pass1d(&self.blur_a, &mut self.blur_b, true);
            pass1d(&self.blur_b, &mut self.blur_a, false);
        }

        // 3. Composite inside the rounded rect (1 px anti-aliased edge), clipped.
        let x0 = reg.x0.max(pass.x0.max(pass.cx0).floor() as i32);
        let y0 = reg.y0.max(pass.y0.max(pass.cy0).floor() as i32);
        let x1 = reg.x1.min(pass.x1.min(pass.cx1).ceil() as i32);
        let y1 = reg.y1.min(pass.y1.min(pass.cy1).ceil() as i32);
        let small = &self.blur_a;
        let sample = |u: f32, v: f32, c: usize| -> f32 {
            // Bilinear in the small buffer.
            let u = u.clamp(0.0, (sw - 1) as f32);
            let v = v.clamp(0.0, (sh - 1) as f32);
            let (ix, iy) = (u as i32, v as i32);
            let (jx, jy) = ((ix + 1).min(sw - 1), (iy + 1).min(sh - 1));
            let (fx, fy) = (u - ix as f32, v - iy as f32);
            let at = |xx: i32, yy: i32| small[(yy as usize * sw as usize + xx as usize) * 4 + c];
            (at(ix, iy) * (1.0 - fx) + at(jx, iy) * fx) * (1.0 - fy) + (at(ix, jy) * (1.0 - fx) + at(jx, jy) * fx) * fy
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if fx < pass.cx0 || fx >= pass.cx1 || fy < pass.cy0 || fy >= pass.cy1 {
                    continue;
                }
                let cov =
                    (0.5 - blur::rounded_rect_sdf(fx, fy, pass.x0, pass.y0, pass.x1, pass.y1, pass.rounding)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let u = (fx - reg.x0 as f32) / f as f32 - 0.5;
                let v = (fy - reg.y0 as f32) / f as f32 - 0.5;
                let mut rgb = [sample(u, v, 0), sample(u, v, 1), sample(u, v, 2)];
                let a = sample(u, v, 3);
                let lum = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
                for ch in &mut rgb {
                    *ch = (lum + (*ch - lum) * pass.saturation).clamp(0.0, 1.0);
                }
                let di = (y as usize * width + x as usize) * 4;
                let d = &mut self.framebuffer[di..di + 4];
                for c in 0..3 {
                    d[c] = (d[c] as f32 * (1.0 - cov) + rgb[c] * 255.0 * cov + 0.5).clamp(0.0, 255.0) as u8;
                }
                d[3] = (d[3] as f32 * (1.0 - cov) + a * 255.0 * cov + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
        self.blurs += 1;
    }
}

impl Renderer for SoftwareRenderer {
    fn init(&mut self) -> bool { SoftwareRenderer::init(self) }
    fn shutdown(&mut self) { SoftwareRenderer::shutdown(self) }
    fn new_frame(&mut self) { SoftwareRenderer::new_frame(self) }
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { SoftwareRenderer::render_draw_data(self, draw_data) }
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId {
        SoftwareRenderer::create_texture(self, width, height, rgba)
    }
    fn destroy_texture(&mut self, id: TextureId) { SoftwareRenderer::destroy_texture(self, id) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangui::Rect;

    fn render_list(list: &DrawList, w: u32, h: u32) -> SoftwareRenderer {
        let mut r = SoftwareRenderer::new();
        r.resize(w, h);
        r.set_clear_color(Color::rgba(0, 0, 0, 255));
        r.new_frame();
        let mut dd = DrawData {
            draw_lists: Vec::new(),
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos: Vec2::ZERO,
            display_size: Vec2::new(w as f32, h as f32),
            framebuffer_scale: Vec2::new(1.0, 1.0),
        };
        dd.add_draw_list(list);
        r.render_draw_data(&dd);
        r
    }

    #[test]
    fn solid_rect_fills_exactly_its_pixels() {
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_rect_filled(Vec2::new(2.0, 3.0), Vec2::new(6.0, 5.0), Color::rgb(255, 0, 0));
        let r = render_list(&dl, 8, 8);
        for y in 0..8 {
            for x in 0..8 {
                let inside = (2..6).contains(&x) && (3..5).contains(&y);
                assert_eq!(r.pixel(x, y), if inside { Color::rgb(255, 0, 0) } else { Color::rgb(0, 0, 0) }, "({x},{y})");
            }
        }
        assert_eq!(r.triangles_drawn(), 2);
    }

    #[test]
    fn shared_edges_are_not_drawn_twice() {
        // Two half-transparent triangles of one quad: the diagonal must not
        // be blended twice (top-left rule).
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(16.0, 16.0), Color::rgba(255, 255, 255, 128));
        let r = render_list(&dl, 16, 16);
        let first = r.pixel(0, 0);
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(r.pixel(x, y), first, "({x},{y})");
            }
        }
    }

    #[test]
    fn clip_rect_limits_drawing() {
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.push_clip_rect_with(Rect::from_coords(0.0, 0.0, 4.0, 4.0), false);
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(8.0, 8.0), Color::rgb(0, 255, 0));
        dl.pop_clip_rect();
        let r = render_list(&dl, 8, 8);
        assert_eq!(r.pixel(3, 3), Color::rgb(0, 255, 0));
        assert_eq!(r.pixel(4, 4), Color::rgb(0, 0, 0));
    }

    #[test]
    fn textures_and_samplers() {
        let mut r = SoftwareRenderer::new();
        // 2x1 texture: red, blue.
        let id = r.create_texture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
        assert_ne!(id, TextureId::NONE);
        assert_eq!(r.create_texture(0, 1, &[]), TextureId::NONE);
        assert!(!r.register_texture(TextureId::NONE, 1, 1, &[0; 4]));
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_sampler_filter(SamplerFilter::Nearest);
        dl.add_image(id, Vec2::new(0.0, 0.0), Vec2::new(4.0, 1.0));
        let mut out = SoftwareRenderer::new();
        out.resize(4, 1);
        out.register_texture(id, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
        out.new_frame();
        let mut dd = DrawData {
            draw_lists: Vec::new(),
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos: Vec2::ZERO,
            display_size: Vec2::new(4.0, 1.0),
            framebuffer_scale: Vec2::new(1.0, 1.0),
        };
        dd.add_draw_list(&dl);
        out.render_draw_data(&dd);
        assert_eq!(out.pixel(0, 0), Color::rgb(255, 0, 0));
        assert_eq!(out.pixel(1, 0), Color::rgb(255, 0, 0));
        assert_eq!(out.pixel(2, 0), Color::rgb(0, 0, 255));
        assert_eq!(out.pixel(3, 0), Color::rgb(0, 0, 255));
        r.destroy_texture(id);
        assert_eq!(r.texture_count(), 0);
    }

    #[test]
    fn backdrop_blur_smooths_an_edge() {
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(32.0, 64.0), Color::rgb(255, 255, 255));
        dl.add_backdrop_blur_with(Vec2::new(8.0, 8.0), Vec2::new(56.0, 56.0), 8.0, 0.0, Color::TRANSPARENT, 1.0);
        let r = render_list(&dl, 64, 64);
        assert_eq!(r.blurs_drawn(), 1);
        let edge_px = r.pixel(32, 32);
        assert!(edge_px.r() > 20 && edge_px.r() < 235, "blurred edge {:?}", edge_px);
        // Outside the panel nothing changes.
        assert_eq!(r.pixel(60, 2), Color::rgb(0, 0, 0));
        let mut off = SoftwareRenderer::new();
        off.set_blur_enabled(false);
        off.resize(64, 64);
        off.new_frame();
        let mut dd = DrawData {
            draw_lists: Vec::new(),
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos: Vec2::ZERO,
            display_size: Vec2::new(64.0, 64.0),
            framebuffer_scale: Vec2::new(1.0, 1.0),
        };
        dd.add_draw_list(&dl);
        off.render_draw_data(&dd);
        assert_eq!(off.blurs_drawn(), 0);
    }

    #[test]
    fn degenerate_and_nan_triangles_are_skipped() {
        let mut fb = vec![0u8; 4 * 4 * 4];
        let v = |x: f32, y: f32| DrawVert { pos: Vec2::new(x, y), uv: Vec2::ZERO, col: Color::WHITE };
        assert!(!SoftwareRenderer::draw_triangle(&mut fb, 4, false, &v(0.0, 0.0), &v(1.0, 1.0), &v(2.0, 2.0), None, 0, 0, 4, 4));
        assert!(!SoftwareRenderer::draw_triangle(&mut fb, 4, false, &v(f32::NAN, 0.0), &v(4.0, 0.0), &v(0.0, 4.0), None, 0, 0, 4, 4));
        assert!(fb.iter().all(|&b| b == 0));
        assert!(SoftwareRenderer::draw_triangle(&mut fb, 4, false, &v(0.0, 0.0), &v(4.0, 0.0), &v(0.0, 4.0), None, 0, 0, 4, 4));
    }
}
