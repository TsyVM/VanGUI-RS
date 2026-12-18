//! Screen and window capture, CPU rasterization of draw data, and PNG files
//! as textures (port of `backends/software/vg_image_tools.{h,vg}`: the 1.x
//! `CaptureScreen` / `CaptureWindow`, `RasterizeDrawData` and `ImageFile`).
//!
//! They use the PNG codec and rasterizer of this crate, and work whichever
//! renderer draws the application: the font atlas is registered under the id
//! the frame's lists use, and other textures come from a resolver.
//!
//! The C++ functions read the current context; here the context (or its
//! font atlas) is an argument.

use crate::software::image::Image;
use crate::software::png::{self, PngError};
use crate::software::renderer::SoftwareRenderer;
use std::collections::HashMap;
use std::path::Path;
use vangui::{Color, Context, DrawData, DrawList, FontAtlas, TextureId, Vec2};

const MAX_SIDE: f32 = 16384.0;

/// Looks up the pixels of a texture the UI drew with `image()` and friends,
/// so the CPU rasterizer can draw it too (`VgRasterTextureResolver`).
pub type TextureResolver<'a> = &'a dyn Fn(TextureId) -> Option<&'a Image>;

/// Options of the image-filling rasterize calls (1.x `VanRasterOptions`).
#[derive(Clone, Copy)]
pub struct RasterOptions<'a> {
    pub clear_color: Color,
    /// false: draw over what `out` already holds (when its size matches).
    pub clear: bool,
    pub resolve: Option<TextureResolver<'a>>,
}

impl Default for RasterOptions<'_> {
    fn default() -> Self { RasterOptions { clear_color: Color::rgba(0, 0, 0, 255), clear: true, resolve: None } }
}

fn frame_size(dd: &DrawData<'_>) -> Option<(u32, u32)> {
    let fw = dd.display_size.x * dd.framebuffer_scale.x;
    let fh = dd.display_size.y * dd.framebuffer_scale.y;
    if !(fw >= 1.0 && fh >= 1.0 && fw.is_finite() && fh.is_finite() && fw <= MAX_SIDE) || fh > MAX_SIDE {
        return None;
    }
    Some((fw as u32, fh as u32))
}

fn register_atlas(r: &mut SoftwareRenderer, atlas: Option<&FontAtlas>) -> TextureId {
    match atlas {
        Some(a) if a.is_built() && a.tex_id() != TextureId::NONE => {
            r.register_texture(a.tex_id(), a.tex_width(), a.tex_height(), a.pixel_data());
            a.tex_id()
        }
        _ => TextureId::NONE,
    }
}

/// Registers the textures the lists use that the resolver knows about.
fn resolve_textures(r: &mut SoftwareRenderer, dd: &DrawData<'_>, resolve: Option<TextureResolver<'_>>, font_tex: TextureId) {
    let Some(resolve) = resolve else { return };
    let mut seen: Vec<TextureId> = Vec::new();
    for list in &dd.draw_lists {
        for cmd in list.commands() {
            let id = cmd.texture_id;
            if id == TextureId::NONE || id == font_tex || seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if seen.len() > 4096 {
                return;
            }
            let Some(img) = resolve(id) else { continue };
            if img.is_empty() || img.width > 16384 || img.height > 16384 || !img.is_well_formed() {
                continue;
            }
            r.register_texture(id, img.width, img.height, &img.rgba);
        }
    }
}

/// Rasterizes draw data on the CPU. Text and shapes are drawn; images whose
/// textures belong to another renderer are left out (their pixels live on the
/// GPU). `background` fills what the UI leaves uncovered. Empty when the frame
/// is empty or larger than 16384 pixels on a side.
pub fn rasterize_draw_data(dd: &DrawData<'_>, atlas: Option<&FontAtlas>, background: Color) -> Image {
    let Some((w, h)) = frame_size(dd) else { return Image::default() };
    let mut r = SoftwareRenderer::new();
    r.resize(w, h);
    r.set_clear_color(background);
    // The lists were built for the application's renderer: give this one the
    // font atlas under the id those lists use.
    register_atlas(&mut r, atlas);
    r.new_frame();
    r.render_draw_data(dd);
    r.to_image()
}

/// Rasterizes into `out` (resized to the frame). False when the frame is
/// empty or larger than 16384 pixels on a side.
pub fn rasterize_draw_data_into(dd: &DrawData<'_>, atlas: Option<&FontAtlas>, out: &mut Image, options: &RasterOptions<'_>) -> bool {
    let Some((w, h)) = frame_size(dd) else { return false };
    let bytes = w as usize * h as usize * 4;
    let over = !options.clear && out.width == w && out.height == h && out.rgba.len() >= bytes;

    let mut r = SoftwareRenderer::new();
    r.resize(w, h);
    r.set_clear_color(if over { Color::rgba(0, 0, 0, 0) } else { options.clear_color });
    let font_tex = register_atlas(&mut r, atlas);
    resolve_textures(&mut r, dd, options.resolve, font_tex);
    r.new_frame();
    r.render_draw_data(dd);
    let frame = r.to_image();
    if frame.width != w || frame.height != h || frame.rgba.len() < bytes {
        return false;
    }
    if !over {
        *out = frame;
        return true;
    }
    // Straight-alpha "over" onto what the caller already had.
    for (s, d) in frame.rgba[..bytes].chunks_exact(4).zip(out.rgba[..bytes].chunks_exact_mut(4)) {
        let sa = s[3] as u32;
        if sa == 0 {
            continue;
        }
        let da = d[3] as u32;
        let inv = 255 - sa;
        let oa = sa * 255 + da * inv; // result alpha * 255
        for c in 0..3 {
            let num = s[c] as u32 * sa * 255 + d[c] as u32 * da * inv;
            d[c] = if oa != 0 { ((num + oa / 2) / oa) as u8 } else { 0 };
        }
        d[3] = ((oa + 127) / 255) as u8;
    }
    true
}

/// One draw list into a `width` x `height` image: `origin` is the list
/// coordinate that lands on the image's top-left pixel, `scale` the pixels per
/// unit (1.x `RasterizeDrawList`).
pub fn rasterize_draw_list(list: &DrawList, atlas: Option<&FontAtlas>, out: &mut Image, width: u32, height: u32, origin: Vec2,
                           scale: f32, options: &RasterOptions<'_>) -> bool {
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return false;
    }
    if !scale.is_finite() || scale <= 0.0 || scale > 64.0 || !origin.is_finite() {
        return false;
    }
    let mut dd = DrawData {
        display_pos: origin,
        display_size: Vec2::new(width as f32 / scale, height as f32 / scale),
        framebuffer_scale: Vec2::new(scale, scale),
        ..Default::default()
    };
    dd.add_draw_list(list);
    let mut inner = *options;
    if !options.clear && (out.width != width || out.height != height) {
        inner.clear = true;
    }
    let mut frame = if inner.clear { Image::default() } else { out.clone() };
    if !rasterize_draw_data_into(&dd, atlas, &mut frame, &inner) {
        return false;
    }
    // display_size * scale can round a pixel short of the size asked for.
    if frame.width != width || frame.height != height {
        let mut sized = Image { width, height, rgba: vec![0u8; width as usize * height as usize * 4] };
        let cw = width.min(frame.width) as usize;
        let ch = height.min(frame.height);
        for y in 0..ch as usize {
            let src = y * frame.width as usize * 4;
            let dst = y * width as usize * 4;
            sized.rgba[dst..dst + cw * 4].copy_from_slice(&frame.rgba[src..src + cw * 4]);
        }
        frame = sized;
    }
    *out = frame;
    true
}

/// Coverage (0..255, vertex alpha only, 4 x 4 samples a pixel) of the list's
/// triangles from index `idx_begin` on, composited with "over" into a
/// `w` x `h` mask whose rows are `pitch` bytes apart (1.x
/// `RasterizeCoverage`). Nothing is written when the arguments do not
/// describe such a buffer.
pub fn rasterize_coverage(list: &DrawList, idx_begin: u32, dst: &mut [u8], w: i32, h: i32, pitch: i32, origin: Vec2, scale: f32) {
    if w <= 0 || h <= 0 || pitch < w || w > 16384 || h > 16384 {
        return;
    }
    if (dst.len() as u64) < h as u64 * pitch as u64 {
        return;
    }
    if !scale.is_finite() || scale <= 0.0 || !origin.is_finite() {
        return;
    }
    let vtx = list.vertices();
    let idx = list.indices();
    let (fw, fh) = (w as f32, h as f32);
    let mut t = idx_begin as usize;
    while t + 2 < idx.len() {
        let (ia, ib, ic) = (idx[t] as usize, idx[t + 1] as usize, idx[t + 2] as usize);
        t += 3;
        if ia >= vtx.len() || ib >= vtx.len() || ic >= vtx.len() {
            continue;
        }
        let (va, vb, vc) = (&vtx[ia], &vtx[ib], &vtx[ic]);
        let a = Vec2::new((va.pos.x - origin.x) * scale, (va.pos.y - origin.y) * scale);
        let b = Vec2::new((vb.pos.x - origin.x) * scale, (vb.pos.y - origin.y) * scale);
        let c = Vec2::new((vc.pos.x - origin.x) * scale, (vc.pos.y - origin.y) * scale);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.is_nan() || area.abs() <= 1e-9 {
            continue; // degenerate, or NaN
        }
        let inv = 1.0 / area;
        let fx0 = a.x.min(b.x).min(c.x);
        let fx1 = a.x.max(b.x).max(c.x);
        let fy0 = a.y.min(b.y).min(c.y);
        let fy1 = a.y.max(b.y).max(c.y);
        if !(fx1 >= 0.0 && fy1 >= 0.0 && fx0 <= fw && fy0 <= fh) {
            continue;
        }
        let x0 = fx0.max(0.0).floor() as i32;
        let x1 = fx1.min(fw).ceil() as i32;
        let y0 = fy0.max(0.0).floor() as i32;
        let y1 = fy1.min(fh).ceil() as i32;
        let (aa, ab, ac) = (va.col.a() as f32, vb.col.a() as f32, vc.col.a() as f32);
        if aa + ab + ac <= 0.0 {
            continue;
        }
        let mut y = y0;
        while y < y1 && y < h {
            let mut x = x0;
            while x < x1 && x < w {
                let mut sum = 0.0f32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                        let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                        let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
                        let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        sum += w0 * aa + w1 * ab + w2 * ac;
                    }
                }
                if sum > 0.0 {
                    let cov = (sum / (16.0 * 255.0)).clamp(0.0, 1.0);
                    let d = &mut dst[y as usize * pitch as usize + x as usize];
                    let blended = *d as f32 + (255.0 - *d as f32) * cov;
                    *d = if blended >= 255.0 { 255 } else { (blended + 0.5) as u8 };
                }
                x += 1;
            }
            y += 1;
        }
    }
}

/// After `render()`: the frame as an image (1.x `CaptureFrame`).
pub fn capture_frame(ctx: &Context, out: &mut Image, options: &RasterOptions<'_>) -> bool {
    rasterize_draw_data_into(&ctx.draw_data(), Some(ctx.font_atlas()), out, options)
}

/// After `render()`: the whole frame as a PNG file.
pub fn capture_screen(ctx: &Context, png_path: impl AsRef<Path>, background: Color) -> Result<(), PngError> {
    let img = rasterize_draw_data(&ctx.draw_data(), Some(ctx.font_atlas()), background);
    png::write_png(png_path, &img)
}

/// After `render()`: one window with its child windows as a PNG file. False
/// (`EmptyImage`) when the window was not drawn this frame.
pub fn capture_window(ctx: &Context, window_name: &str, png_path: impl AsRef<Path>, background: Color) -> Result<(), PngError> {
    let Some((dd, _rect)) = ctx.get_window_draw_data(window_name) else { return Err(PngError::EmptyImage) };
    let img = rasterize_draw_data(&dd, Some(ctx.font_atlas()), background);
    png::write_png(png_path, &img)
}

// ---------------------------------------------------------------------------
// Image cache
// ---------------------------------------------------------------------------

/// A picture loaded from a file. `texture` is valid once `ready`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImageFile {
    pub texture: TextureId,
    pub size: Vec2,
    pub ready: bool,
    /// Missing, unreadable, too large or not a PNG.
    pub failed: bool,
}

struct Entry {
    file: ImageFile,
    last_used: u64,
}

/// Creates a texture from RGBA8 pixels (the application's renderer).
pub type CreateTexture = Box<dyn FnMut(u32, u32, &[u8]) -> TextureId>;
/// Frees a texture made by the matching [`CreateTexture`].
pub type DestroyTexture = Box<dyn FnMut(TextureId)>;

/// PNG files as textures, loaded on first use and freed when not asked for in
/// about ten seconds. The textures are created through the functions given
/// here, so any renderer works. One cache per renderer; drop it (or call
/// [`clear`](Self::clear)) before the renderer shuts down.
pub struct ImageCache {
    entries: HashMap<String, Entry>,
    create: CreateTexture,
    destroy: DestroyTexture,
    frame: u64,
}

impl ImageCache {
    /// A larger file is refused, not read.
    pub const MAX_FILE_BYTES: usize = 64 << 20;
    pub const MAX_DIMENSION: u32 = 8192;
    pub const MAX_ENTRIES: usize = 1024;

    pub fn new(create: CreateTexture, destroy: DestroyTexture) -> ImageCache {
        ImageCache { entries: HashMap::new(), create, destroy, frame: 0 }
    }

    /// Frees every texture and forgets every file.
    pub fn clear(&mut self) {
        for e in self.entries.values() {
            if e.file.texture != TextureId::NONE {
                (self.destroy)(e.file.texture);
            }
        }
        self.entries.clear();
    }

    /// Call once per frame: frees images not asked for in `unused_frames`
    /// frames (600 in C++; checked every 64 frames).
    pub fn new_frame(&mut self, unused_frames: u64) {
        self.frame += 1;
        if self.frame & 63 != 0 {
            return;
        }
        let frame = self.frame;
        let destroy = &mut self.destroy;
        self.entries.retain(|_, e| {
            let keep = frame <= e.last_used + unused_frames;
            if !keep && e.file.texture != TextureId::NONE {
                destroy(e.file.texture);
            }
            keep
        });
    }

    /// The image for `path`, loading it on first use. Failures are remembered
    /// too, so a missing file is not retried every frame.
    pub fn get(&mut self, path: &str) -> ImageFile {
        let failed = ImageFile { failed: true, ..Default::default() };
        if path.is_empty() || path.len() > 4096 {
            return failed;
        }
        if let Some(e) = self.entries.get_mut(path) {
            e.last_used = self.frame;
            return e.file;
        }
        if self.entries.len() >= Self::MAX_ENTRIES {
            return failed; // a full cache refuses, it does not grow
        }
        let mut file = failed;
        // Read with a size limit, so a huge or endless file cannot take the memory.
        if let Ok(bytes) = png::read_file_limited(Path::new(path), Self::MAX_FILE_BYTES) {
            if let Ok(img) = png::decode_png(&bytes) {
                if !img.is_empty() && img.width <= Self::MAX_DIMENSION && img.height <= Self::MAX_DIMENSION && img.is_well_formed() {
                    let tex = (self.create)(img.width, img.height, &img.rgba);
                    if tex != TextureId::NONE {
                        file = ImageFile { texture: tex, size: Vec2::new(img.width as f32, img.height as f32), ready: true, failed: false };
                    }
                }
            }
        }
        self.entries.insert(path.to_owned(), Entry { file, last_used: self.frame });
        file
    }

    /// Draws the image at `path` at the cursor of the current window of `ctx`
    /// (a size component of 0 keeps the aspect ratio; both 0 = natural size),
    /// clipped to `rounding`, or a shimmering skeleton placeholder while it
    /// could not be loaded. True when the image is showing.
    pub fn image(&mut self, ctx: &mut Context, path: &str, size: Vec2, rounding: f32) -> bool {
        let f = self.get(path);
        let mut size = size;
        if !size.x.is_finite() || size.x < 0.0 {
            size.x = 0.0;
        }
        if !size.y.is_finite() || size.y < 0.0 {
            size.y = 0.0;
        }
        if !f.ready {
            let ph = Vec2::new(if size.x > 0.0 { size.x } else { 64.0 }, if size.y > 0.0 { size.y } else { 64.0 });
            ctx.skeleton_with(ph, rounding.max(0.0));
            return false;
        }
        if size.x == 0.0 && size.y == 0.0 {
            size = f.size;
        } else if size.x == 0.0 {
            size.x = size.y * f.size.x / f.size.y;
        } else if size.y == 0.0 {
            size.y = size.x * f.size.y / f.size.x;
        }
        if rounding > 0.0 && rounding.is_finite() {
            let p = ctx.get_cursor_screen_pos();
            if let Some(dl) = ctx.window_draw_list() {
                dl.add_image_rounded(f.texture, p, Vec2::new(p.x + size.x, p.y + size.y), Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0),
                                     Color::rgba(255, 255, 255, 255), rounding);
            }
            ctx.dummy(size);
        } else {
            ctx.image_with(f.texture, size, Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), Color(0));
        }
        true
    }

    /// Number of cached files (loaded or failed).
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
}

impl Drop for ImageCache {
    fn drop(&mut self) { self.clear(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    

    #[test]
    fn coverage_of_a_square() {
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_rect_filled(Vec2::new(1.0, 1.0), Vec2::new(3.0, 3.0), Color::WHITE);
        let mut mask = vec![0u8; 4 * 4];
        rasterize_coverage(&dl, 0, &mut mask, 4, 4, 4, Vec2::ZERO, 1.0);
        assert_eq!(mask[0], 0);
        assert_eq!(mask[15], 0);
        // Pixels inside one triangle of the quad are fully covered.
        assert_eq!(mask[6], 255);
        assert_eq!(mask[9], 255);
        // On the shared diagonal, samples count for both triangles and the two
        // coverages compose with "over" (10/16 each: 159, then 219), as in C++.
        assert_eq!(mask[5], 219);
        assert_eq!(mask[10], 219);
        // A buffer too small for the pitch is not written.
        let mut small = vec![0u8; 8];
        rasterize_coverage(&dl, 0, &mut small, 4, 4, 4, Vec2::ZERO, 1.0);
        assert!(small.iter().all(|&b| b == 0));
    }

    #[test]
    fn draw_list_into_an_image_and_over() {
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_rect_filled(Vec2::new(10.0, 10.0), Vec2::new(12.0, 12.0), Color::rgba(255, 0, 0, 255));
        let mut img = Image::default();
        assert!(rasterize_draw_list(&dl, None, &mut img, 4, 4, Vec2::new(10.0, 10.0), 1.0, &RasterOptions::default()));
        assert_eq!((img.width, img.height), (4, 4));
        assert_eq!(img.at(0, 0), Color::rgb(255, 0, 0));
        assert_eq!(img.at(3, 3), Color::rgb(0, 0, 0));
        // Drawing over a transparent canvas keeps what is not covered.
        let mut canvas = Image::new(4, 4, Color::rgba(0, 0, 255, 255));
        let opts = RasterOptions { clear: false, ..Default::default() };
        assert!(rasterize_draw_list(&dl, None, &mut canvas, 4, 4, Vec2::new(10.0, 10.0), 1.0, &opts));
        assert_eq!(canvas.at(0, 0), Color::rgb(255, 0, 0));
        assert_eq!(canvas.at(3, 3), Color::rgb(0, 0, 255));
        assert!(!rasterize_draw_list(&dl, None, &mut img, 0, 4, Vec2::ZERO, 1.0, &RasterOptions::default()));
        assert!(!rasterize_draw_list(&dl, None, &mut img, 4, 4, Vec2::ZERO, f32::NAN, &RasterOptions::default()));
    }

    #[test]
    fn resolver_supplies_foreign_textures() {
        let pixels = Image::new(2, 2, Color::rgb(0, 200, 0));
        let mut dl = DrawList::new();
        dl.anti_aliased = false;
        dl.reset_for_new_frame();
        dl.add_image(TextureId(77), Vec2::ZERO, Vec2::new(4.0, 4.0));
        let resolve = |id: TextureId| if id == TextureId(77) { Some(&pixels) } else { None };
        let opts = RasterOptions { resolve: Some(&resolve), ..Default::default() };
        let mut img = Image::default();
        assert!(rasterize_draw_list(&dl, None, &mut img, 4, 4, Vec2::ZERO, 1.0, &opts));
        assert_eq!(img.at(2, 2), Color::rgb(0, 200, 0));
    }

    #[test]
    fn image_cache_loads_remembers_and_evicts() {
        let dir = std::env::temp_dir().join(format!("vangui_cache_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pic.png");
        png::write_png(&path, &Image::new(3, 2, Color::rgb(1, 2, 3))).unwrap();
        let live: Rc<RefCell<Vec<TextureId>>> = Rc::default();
        let (l1, l2) = (live.clone(), live.clone());
        let mut next = 0u64;
        let mut cache = ImageCache::new(
            Box::new(move |_, _, _| {
                next += 1;
                l1.borrow_mut().push(TextureId(next));
                TextureId(next)
            }),
            Box::new(move |id| l2.borrow_mut().retain(|&t| t != id)),
        );
        let p = path.to_str().unwrap();
        let f = cache.get(p);
        assert!(f.ready && !f.failed);
        assert_eq!(f.size, Vec2::new(3.0, 2.0));
        assert_eq!(cache.get(p), f); // cached: no second texture
        assert_eq!(live.borrow().len(), 1);
        let missing = cache.get(dir.join("nope.png").to_str().unwrap());
        assert!(missing.failed && !missing.ready);
        assert_eq!(cache.len(), 2);
        // image(): the picture at its natural / aspect-kept size, a skeleton when missing.
        {
            let mut ctx = Context::new();
            ctx.set_fixed_delta_time(1.0 / 60.0);
            ctx.set_display_size(Vec2::new(320.0, 240.0));
            ctx.new_frame();
            ctx.begin("img");
            assert!(cache.image(&mut ctx, p, Vec2::new(0.0, 8.0), 0.0));
            assert_eq!(ctx.get_item_rect_size(), Vec2::new(12.0, 8.0));
            assert!(cache.image(&mut ctx, p, Vec2::new(0.0, 0.0), 2.0));
            assert_eq!(ctx.get_item_rect_size(), Vec2::new(3.0, 2.0));
            assert!(!cache.image(&mut ctx, dir.join("nope.png").to_str().unwrap(), Vec2::ZERO, 0.0));
            ctx.end();
            ctx.render();
            assert_eq!(live.borrow().len(), 1);
        }
        // Unused for long enough: freed.
        for _ in 0..128 {
            cache.new_frame(10);
        }
        assert!(cache.is_empty());
        assert!(live.borrow().is_empty());
        let _ = cache.get(p);
        drop(cache);
        assert!(live.borrow().is_empty(), "drop frees the textures");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
