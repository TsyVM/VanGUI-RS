//! Null platform + renderer backends (port of `backends/null/vg_backend_null.h`,
//! the 1.x `vangui_impl_null`): a "blind" VanGUI with no window, no input and
//! no output. Useful for servers, unit tests, measuring layout cost, or running
//! UI logic on a thread with no graphics. The renderer still validates every
//! draw command (index ranges, texture ids) and counts what it would draw, so
//! it doubles as a cheap sanity checker for draw data.
//!
//! ```
//! use vangui::platform::null::{PlatformNull, RendererNull};
//! use vangui::platform::{Platform, Renderer};
//! use vangui::{Context, WindowFlags};
//!
//! let mut ctx = Context::new();
//! let (mut platform, mut renderer) = (PlatformNull::default(), RendererNull::default());
//! assert!(platform.init() && renderer.init());
//! platform.new_frame();
//! ctx.feed_events(platform.poll_events());
//! ctx.set_display_size(platform.display_size());
//! ctx.new_frame();
//! if ctx.begin("Null") { ctx.text("hello"); }
//! ctx.end();
//! ctx.render();
//! renderer.new_frame();
//! renderer.render_draw_data(&ctx.draw_data());
//! assert_eq!(renderer.invalid_commands(), 0);
//! ```
//!
//! C++ → Rust: the C++ renderer runs the context's blur handler for blur
//! commands (through the current context); the draw data borrows the context
//! here, so [`RendererNull::render_draw_data_with_blur`] takes the handler
//! (`Context::take_blur_handler` / `set_blur_handler` around the call).

use std::collections::HashSet;

use crate::core::input_types::{Event, MouseCursor};
use crate::core::types::{TextureId, Vec2};
use crate::draw::draw_list::{DrawCallback, DrawData, DrawList};
use crate::effects::draw::BlurHandler;
use crate::platform::{Platform, Renderer};

/// Scripted platform: no OS, simulated time (`VgPlatformNull`).
#[derive(Debug)]
pub struct PlatformNull {
    /// Reported display size (1.x default 1920 x 1080).
    pub display_size: Vec2,
    /// Simulated seconds per `new_frame()`.
    pub time_step: f64,
    events: Vec<Event>,
    clipboard: String,
    cursor: MouseCursor,
    time: f64,
}

impl Default for PlatformNull {
    fn default() -> Self {
        PlatformNull {
            display_size: Vec2::new(1920.0, 1080.0),
            time_step: 1.0 / 60.0,
            events: Vec::new(),
            clipboard: String::new(),
            cursor: MouseCursor::Arrow,
            time: 0.0,
        }
    }
}

impl PlatformNull {
    /// Scripted input: queued events are returned by the next `poll_events()` (at most 4096).
    pub fn push_event(&mut self, e: Event) {
        if self.events.len() < 4096 {
            self.events.push(e);
        }
    }
    /// The cursor last set by the application.
    pub fn cursor(&self) -> MouseCursor { self.cursor }
}

impl Platform for PlatformNull {
    fn init(&mut self) -> bool {
        self.time = 0.0;
        true
    }
    fn shutdown(&mut self) { self.events.clear(); }
    /// Note: like the C++ backend, this clears the queue: push scripted events
    /// after `new_frame()` and before `poll_events()`.
    fn new_frame(&mut self) {
        self.events.clear();
        self.time += self.time_step;
    }
    fn poll_events(&mut self) -> &[Event] { &self.events }
    fn display_size(&self) -> Vec2 { self.display_size }
    fn framebuffer_scale(&self) -> Vec2 { Vec2::new(1.0, 1.0) }
    fn time_seconds(&self) -> f64 { self.time }
    fn set_cursor(&mut self, cursor: MouseCursor) { self.cursor = cursor; }
    /// Keeps at most 16 MiB (cut at a character boundary).
    fn set_clipboard_text(&mut self, text: &str) {
        let mut n = text.len().min(1 << 24);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.clipboard.clear();
        self.clipboard.push_str(&text[..n]);
    }
    fn clipboard_text(&mut self) -> String { self.clipboard.clone() }
}

/// Validating, counting renderer that draws nothing (`VgRendererNull`).
#[derive(Debug)]
pub struct RendererNull {
    textures: HashSet<u64>,
    next: u64,
    triangles: u64,
    commands: u64,
    invalid: u64,
}

impl Default for RendererNull {
    fn default() -> Self { RendererNull { textures: HashSet::new(), next: 1, triangles: 0, commands: 0, invalid: 0 } }
}

impl RendererNull {
    /// Triangles the last frames' commands would have drawn (since `new_frame`).
    pub fn triangles(&self) -> u64 { self.triangles }
    /// Draw commands seen (callbacks excluded).
    pub fn commands(&self) -> u64 { self.commands }
    /// Draw commands that referenced bad indices / vertices / textures.
    pub fn invalid_commands(&self) -> u64 { self.invalid }
    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// [`Renderer::render_draw_data`] that also runs `blur` for each blur
    /// command (the C++ `run_blur_handler`).
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        for list in &dd.draw_lists {
            self.check_list(list, &mut blur);
        }
    }

    fn check_list(&mut self, list: &DrawList, blur: &mut Option<&mut BlurHandler>) {
        let nv = list.vertices().len();
        let idx = list.indices();
        let ni = idx.len();
        for cmd in list.commands() {
            if let Some(cb) = cmd.callback {
                match cb {
                    DrawCallback::Blur(_) => {
                        if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                            h(list, cmd, req);
                        }
                    }
                    // The sampler marker does nothing when called.
                    DrawCallback::Sampler(_) => {}
                    DrawCallback::User(u) => (u.func)(cmd, u.user_data),
                }
                continue;
            }
            self.commands += 1;
            let (off, count) = (cmd.idx_offset as usize, cmd.elem_count as usize);
            if off + count > ni {
                self.invalid += 1;
                continue;
            }
            for &i in &idx[off..off + count] {
                if i as usize + cmd.vtx_offset as usize >= nv {
                    self.invalid += 1;
                    break;
                }
            }
            if cmd.texture_id != TextureId::NONE && !self.textures.contains(&cmd.texture_id.0) {
                self.invalid += 1;
            }
            self.triangles += (cmd.elem_count / 3) as u64;
        }
    }
}

impl Renderer for RendererNull {
    fn init(&mut self) -> bool { true }
    fn shutdown(&mut self) { self.textures.clear(); }
    fn new_frame(&mut self) {
        self.triangles = 0;
        self.commands = 0;
        self.invalid = 0;
    }
    fn render_draw_data(&mut self, dd: &DrawData<'_>) { self.render_draw_data_with_blur(dd, None); }
    /// Refuses empty or over-16384 sizes and missing pixels.
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId {
        if rgba.is_empty() || width == 0 || height == 0 || width > 16384 || height > 16384 {
            return TextureId::NONE;
        }
        let id = self.next;
        self.next += 1;
        self.textures.insert(id);
        TextureId(id)
    }
    fn destroy_texture(&mut self, id: TextureId) { self.textures.remove(&id.0); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::context::Context;
    use crate::core::flags::WindowFlags;
    use crate::draw::draw_list::SamplerFilter;

    /// `null_backends_drive_full_frames` (tests/test_parity.vg).
    #[test]
    fn null_backends_drive_full_frames() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        let mut platform = PlatformNull::default();
        let mut renderer = RendererNull::default();
        assert!(platform.init() && renderer.init());
        let (w, h) = (ctx.font_atlas().tex_width(), ctx.font_atlas().tex_height());
        let px = ctx.font_atlas().pixel_data().to_vec();
        let tex = renderer.create_texture(w, h, &px);
        ctx.font_atlas_mut().set_tex_id(tex);
        assert_ne!(ctx.font_atlas().tex_id(), TextureId::NONE);
        let mut open = true;
        let mut value = 0.5f32;
        let blurs = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = blurs.clone();
        ctx.set_blur_handler(Some(Box::new(move |_, _, _| seen.set(seen.get() + 1))));
        for frame in 0..10 {
            platform.new_frame();
            platform.push_event(Event::make_mouse_move(100.0 + frame as f32, 120.0));
            ctx.feed_events(platform.poll_events());
            ctx.set_display_size(platform.display_size());
            ctx.new_frame();
            if ctx.begin_with("Null", Some(&mut open), WindowFlags::NONE) {
                ctx.text(format!("frame {frame}"));
                ctx.slider_float("value", &mut value, 0.0, 1.0);
                ctx.button("ok");
            }
            ctx.end();
            ctx.foreground_draw_list().add_sampler_filter(SamplerFilter::Nearest);
            ctx.foreground_draw_list().add_backdrop_blur(Vec2::new(10.0, 10.0), Vec2::new(50.0, 50.0), 8.0);
            ctx.render();
            renderer.new_frame();
            let mut handler = ctx.take_blur_handler();
            renderer.render_draw_data_with_blur(&ctx.draw_data(), handler.as_mut());
            ctx.set_blur_handler(handler);
            assert_eq!(renderer.invalid_commands(), 0);
            assert!(renderer.triangles() > 0);
        }
        assert_eq!(blurs.get(), 10);
        let id = ctx.font_atlas().tex_id();
        renderer.destroy_texture(id);
        assert_eq!(renderer.texture_count(), 0);
        renderer.shutdown();
        platform.shutdown();
    }

    #[test]
    fn renderer_flags_bad_commands_and_textures() {
        let mut r = RendererNull::default();
        assert_eq!(r.create_texture(0, 4, &[0; 16]), TextureId::NONE);
        assert_eq!(r.create_texture(4, 4, &[]), TextureId::NONE);
        assert_eq!(r.create_texture(20000, 4, &[0; 16]), TextureId::NONE);
        let t = r.create_texture(1, 1, &[255; 4]);
        assert_eq!(t, TextureId(1));
        let mut p = PlatformNull::default();
        p.set_clipboard_text("héllo");
        assert_eq!(p.clipboard_text(), "héllo");
        p.set_cursor(MouseCursor::Hand);
        assert_eq!(p.cursor(), MouseCursor::Hand);
        assert!(p.init());
        p.new_frame();
        p.new_frame();
        assert!((p.time_seconds() - 2.0 / 60.0).abs() < 1e-12);
    }
}
