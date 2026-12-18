//! Backend contracts (port of `include/vangui/platform/vg_renderer.h` and
//! `vg_platform.h`): the C++ concepts `VgRendererConcept` and
//! `VgPlatformConcept` become the traits [`Renderer`] and [`Platform`].
//!
//! A frame with both:
//!
//! ```ignore
//! platform.new_frame();
//! ctx.set_display_size(platform.display_size());
//! ctx.set_framebuffer_scale(platform.framebuffer_scale());
//! ctx.feed_events(platform.poll_events());
//! ctx.new_frame();
//! /* ... UI ... */
//! ctx.render();
//! renderer.new_frame();
//! renderer.render_draw_data(&ctx.draw_data());
//! platform.set_cursor(ctx.mouse_cursor());
//! ```

use crate::core::input_types::{Event, MouseCursor};
use crate::core::types::{TextureId, Vec2};
use crate::draw::draw_list::DrawData;

/// What every renderer backend provides (`VgRendererConcept`).
pub trait Renderer {
    /// Acquires the device resources; false when the backend cannot run.
    fn init(&mut self) -> bool;
    /// Releases everything `init` and the textures acquired.
    fn shutdown(&mut self);
    /// Starts a frame (clears the target).
    fn new_frame(&mut self);
    /// Draws a frame's lists (see the renderer contract in [`crate::draw::draw_list`]).
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>);
    /// Creates an RGBA8 texture; [`TextureId::NONE`] on failure.
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId;
    /// Frees a texture created by `create_texture`.
    fn destroy_texture(&mut self, id: TextureId);
}

/// What every platform backend provides (`VgPlatformConcept`).
pub trait Platform {
    fn init(&mut self) -> bool;
    fn shutdown(&mut self);
    /// Pumps the OS message queue and collects the frame's input.
    fn new_frame(&mut self);
    /// Events collected by the last `new_frame`.
    fn poll_events(&mut self) -> &[Event];
    fn display_size(&self) -> Vec2;
    fn framebuffer_scale(&self) -> Vec2;
    /// Monotonic time in seconds.
    fn time_seconds(&self) -> f64;
    fn set_cursor(&mut self, cursor: MouseCursor);
    fn set_clipboard_text(&mut self, text: &str);
    fn clipboard_text(&mut self) -> String;
}

pub mod null;
