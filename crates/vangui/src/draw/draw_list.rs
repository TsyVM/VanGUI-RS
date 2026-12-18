//! Draw list and draw data (port of `src/draw/vg_draw_list.vg` and
//! `include/vangui/draw/vg_draw.h`).
//!
//! Renderer contract (what every backend does with [`DrawData`]):
//! for each list: upload `vertices()` / `indices()` (32-bit, absolute within
//! the list); for each [`DrawCmd`]: if it has a callback, run it (blur and
//! sampler markers are recognised by kind); otherwise set the scissor to
//! `clip_rect` (skip if empty), bind `texture_id` and draw `elem_count`
//! indices from `idx_offset`. Blending is straight alpha, `src*a +
//! dst*(1-a)`; colours are `0xAABBGGRR`. Solid shapes sample the atlas' white
//! pixel, so one texture covers almost every command.
//!
//! Rust differences: a command's callback is a typed [`DrawCallback`] (blur
//! marker, sampler marker or a user function) instead of a function pointer
//! told apart by address, so the C++ identical-code-folding hazard cannot
//! occur. Primitives are in `primitives.rs`.

use crate::core::types::{Color, DrawIdx, DrawVert, Rect, TextureId, Vec2};
use crate::core::math::clampf;
use crate::vg_flags;

vg_flags! {
    /// Per-list rendering options, latched from the style each frame. C++ test: any bit.
    pub struct DrawListFlags: u32 {
        const NONE = 0;
        /// 1 px fringe on strokes.
        const ANTI_ALIASED_LINES = 1 << 0;
        /// Accepted: 2.0 lines never sample the atlas.
        const ANTI_ALIASED_LINES_USE_TEX = 1 << 1;
        /// 1 px fringe on filled shapes.
        const ANTI_ALIASED_FILL = 1 << 2;
        /// Accepted: indices are 32-bit, vtx_offset is always 0.
        const ALLOW_VTX_OFFSET = 1 << 3;
    }
}

vg_flags! {
    /// Path closing and per-corner rounding. C++ test: any bit.
    pub struct DrawFlags: u32 {
        const NONE = 0;
        const CLOSED = 1 << 0;
        const ROUND_CORNERS_TOP_LEFT = 1 << 4;
        const ROUND_CORNERS_TOP_RIGHT = 1 << 5;
        const ROUND_CORNERS_BOTTOM_LEFT = 1 << 6;
        const ROUND_CORNERS_BOTTOM_RIGHT = 1 << 7;
        const ROUND_CORNERS_NONE = 1 << 8;
        const ROUND_CORNERS_TOP = (1 << 4) | (1 << 5);
        const ROUND_CORNERS_BOTTOM = (1 << 6) | (1 << 7);
        const ROUND_CORNERS_LEFT = (1 << 4) | (1 << 6);
        const ROUND_CORNERS_RIGHT = (1 << 5) | (1 << 7);
        const ROUND_CORNERS_ALL = (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7);
        const ROUND_CORNERS_MASK = (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8);
    }
}

/// Texture filtering for the commands that follow (`VgSamplerFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SamplerFilter {
    #[default]
    Linear,
    Nearest,
}

/// A user draw callback: a plain function plus a user value (the C++
/// function pointer + `void*`).
#[derive(Clone, Copy, Debug)]
pub struct UserCallback {
    pub func: fn(&DrawCmd, usize),
    pub user_data: usize,
}

/// Equal when both the function address and the user value are (the C++
/// pointer comparison). The compiler may merge identical functions or give
/// one function several addresses, so equality is a hint, not an identity.
impl PartialEq for UserCallback {
    fn eq(&self, o: &Self) -> bool { core::ptr::fn_addr_eq(self.func, o.func) && self.user_data == o.user_data }
}

impl Eq for UserCallback {}

/// What a callback command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawCallback {
    /// Backdrop blur; the value is the 1-based index of its [`BlurRequest`].
    Blur(usize),
    /// Switches texture filtering for the following commands of the list.
    Sampler(SamplerFilter),
    /// Application callback.
    User(UserCallback),
}

/// One GPU draw call.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct DrawCmd {
    /// Scissor rectangle (screen space).
    pub clip_rect: Rect,
    pub texture_id: TextureId,
    pub elem_count: u32,
    pub idx_offset: u32,
    /// Always 0: indices are absolute.
    pub vtx_offset: u32,
    pub callback: Option<DrawCallback>,
}

/// A backdrop-blur request recorded in a draw list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurRequest {
    pub rect: Rect,
    pub clip_rect: Rect,
    /// Softness in pixels (about 2 sigma).
    pub radius: f32,
    pub rounding: f32,
    /// 0 = greyscale .. 1 = unchanged.
    pub saturation: f32,
}

impl Default for BlurRequest {
    fn default() -> Self {
        BlurRequest { rect: Rect::default(), clip_rect: Rect::default(), radius: 12.0, rounding: 0.0, saturation: 1.0 }
    }
}

/// Clip rect in effect when nothing is pushed.
pub(crate) const NO_CLIP: Rect = Rect::from_coords(-8192.0, -8192.0, 8192.0, 8192.0);

#[derive(Clone, Debug, Default)]
struct Channel {
    cmds: Vec<DrawCmd>,
    idx: Vec<DrawIdx>,
}

/// Vertex / index buffers and commands for one layer or window.
#[derive(Debug)]
pub struct DrawList {
    pub(crate) vtx_buffer: Vec<DrawVert>,
    pub(crate) idx_buffer: Vec<DrawIdx>,
    pub(crate) cmd_buffer: Vec<DrawCmd>,
    clip_rect_stack: Vec<Rect>,
    texture_stack: Vec<TextureId>,
    pub(crate) path: Vec<Vec2>,
    pub(crate) scratch: Vec<Vec2>,
    pub(crate) scratch_idx: Vec<u32>,
    channels: Vec<Channel>,
    channel_count: i32,
    channel_current: i32,
    default_tex: TextureId,
    pub(crate) white_uv: Vec2,
    blurs: Vec<BlurRequest>,
    pub(crate) vtx_write_pos: u32,
    pub(crate) idx_write_pos: u32,
    /// Multiplied into every vertex colour.
    pub global_alpha: f32,
    /// Master switch for the anti-aliasing fringe.
    pub anti_aliased: bool,
    pub draw_list_flags: DrawListFlags,
    /// 1 px fringe at framebuffer scale 1.
    pub fringe_scale: f32,
}

impl Default for DrawList {
    fn default() -> Self { DrawList::new() }
}

impl DrawList {
    pub fn new() -> DrawList {
        DrawList {
            vtx_buffer: Vec::new(),
            idx_buffer: Vec::new(),
            cmd_buffer: Vec::new(),
            clip_rect_stack: Vec::new(),
            texture_stack: Vec::new(),
            path: Vec::new(),
            scratch: Vec::new(),
            scratch_idx: Vec::new(),
            channels: Vec::new(),
            channel_count: 1,
            channel_current: 0,
            default_tex: TextureId::NONE,
            white_uv: Vec2::ZERO,
            blurs: Vec::new(),
            vtx_write_pos: 0,
            idx_write_pos: 0,
            global_alpha: 1.0,
            anti_aliased: true,
            draw_list_flags: DrawListFlags::ANTI_ALIASED_LINES | DrawListFlags::ANTI_ALIASED_FILL,
            fringe_scale: 1.0,
        }
    }

    // -- Buffer access (renderer backends) --
    pub fn vertices(&self) -> &[DrawVert] { &self.vtx_buffer }
    /// Writable vertices, for post-transforms of what was just drawn. Never resize.
    pub fn vertices_mut(&mut self) -> &mut [DrawVert] { &mut self.vtx_buffer }
    pub fn indices(&self) -> &[DrawIdx] { &self.idx_buffer }
    pub fn commands(&self) -> &[DrawCmd] { &self.cmd_buffer }
    pub fn vtx_count(&self) -> u32 { self.vtx_buffer.len() as u32 }
    pub fn idx_count(&self) -> u32 { self.idx_buffer.len() as u32 }

    /// Texture used by solid primitives (the font atlas) and its white texel UV.
    pub fn set_default_texture(&mut self, tex: TextureId, white_uv: Vec2) {
        self.default_tex = tex;
        self.white_uv = white_uv;
    }
    pub fn white_uv(&self) -> Vec2 { self.white_uv }
    pub fn aa_lines(&self) -> bool { self.anti_aliased && self.draw_list_flags.intersects(DrawListFlags::ANTI_ALIASED_LINES) }
    pub fn aa_fill(&self) -> bool { self.anti_aliased && self.draw_list_flags.intersects(DrawListFlags::ANTI_ALIASED_FILL) }

    // -- Frame management --

    pub fn clear(&mut self) {
        self.vtx_buffer.clear();
        self.idx_buffer.clear();
        self.cmd_buffer.clear();
        self.clip_rect_stack.clear();
        self.texture_stack.clear();
        self.path.clear();
        self.blurs.clear();
        self.vtx_write_pos = 0;
        self.idx_write_pos = 0;
    }

    /// `clear()` and give the buffers' memory back (long-unused windows).
    pub fn release_memory(&mut self) {
        self.clear();
        self.vtx_buffer = Vec::new();
        self.idx_buffer = Vec::new();
        self.cmd_buffer = Vec::new();
        self.path = Vec::new();
    }

    /// Clears for the next frame, keeping capacity (steady frames allocate nothing).
    pub fn reset_for_new_frame(&mut self) {
        self.clear();
        self.channel_count = 1;
        self.channel_current = 0;
        for c in &mut self.channels {
            c.cmds.clear();
            c.idx.clear();
        }
        self.global_alpha = 1.0;
    }

    // -- Channels: record into separate layers, merged in channel order --

    pub fn channels_split(&mut self, count: i32) {
        debug_assert!(self.channel_count == 1, "channels_split(): already split");
        if self.channel_count != 1 || count <= 1 { return; }
        self.channel_count = count.min(64);
        self.channel_current = 0;
        self.channels.resize(self.channel_count as usize, Channel::default());
        for c in &mut self.channels {
            c.cmds.clear();
            c.idx.clear();
        }
    }

    pub fn channels_set_current(&mut self, index: i32) {
        if self.channel_count <= 1 || index < 0 || index >= self.channel_count || index == self.channel_current { return; }
        let cur = self.channel_current as usize;
        core::mem::swap(&mut self.cmd_buffer, &mut self.channels[cur].cmds);
        core::mem::swap(&mut self.idx_buffer, &mut self.channels[cur].idx);
        self.channel_current = index;
        let cur = index as usize;
        core::mem::swap(&mut self.cmd_buffer, &mut self.channels[cur].cmds);
        core::mem::swap(&mut self.idx_buffer, &mut self.channels[cur].idx);
        self.add_draw_cmd();
    }

    pub fn channels_merge(&mut self) {
        if self.channel_count <= 1 { return; }
        self.channels_set_current(0);
        for i in 1..self.channel_count as usize {
            let base = self.idx_buffer.len() as u32;
            let ch = core::mem::take(&mut self.channels[i]);
            for mut c in ch.cmds.iter().copied() {
                if c.elem_count == 0 && c.callback.is_none() { continue; }
                c.idx_offset += base;
                self.cmd_buffer.push(c);
            }
            self.idx_buffer.extend_from_slice(&ch.idx);
            // Keep the allocations for the next split.
            let mut ch = ch;
            ch.cmds.clear();
            ch.idx.clear();
            self.channels[i] = ch;
        }
        self.channel_count = 1;
        self.channel_current = 0;
        self.cmd_buffer.retain(|c| !(c.elem_count == 0 && c.callback.is_none()));
        self.add_draw_cmd();
    }

    pub fn channels_count(&self) -> i32 { self.channel_count }

    // -- State --

    pub(crate) fn current_clip_rect(&self) -> Rect { self.clip_rect_stack.last().copied().unwrap_or(NO_CLIP) }
    pub(crate) fn current_texture(&self) -> TextureId { self.texture_stack.last().copied().unwrap_or(self.default_tex) }

    /// Clip rect in effect.
    pub fn clip_rect(&self) -> Rect { self.current_clip_rect() }

    #[inline]
    pub(crate) fn apply_alpha(&self, c: Color) -> Color {
        if self.global_alpha >= 1.0 { return c; }
        let a = c.a() as f32 * clampf(self.global_alpha, 0.0, 1.0);
        c.with_alpha((a + 0.5) as u8)
    }

    pub(crate) fn add_draw_cmd(&mut self) {
        let clip = self.current_clip_rect();
        let tex = self.current_texture();
        let idx_len = self.idx_buffer.len() as u32;
        if let Some(last) = self.cmd_buffer.last_mut() {
            if last.elem_count == 0 && last.callback.is_none() {
                last.clip_rect = clip;
                last.texture_id = tex;
                last.idx_offset = idx_len;
                return;
            }
        }
        self.cmd_buffer.push(DrawCmd { clip_rect: clip, texture_id: tex, idx_offset: idx_len, ..Default::default() });
    }

    /// Clip rect or texture changed: reuse an empty last command, merging it
    /// back into the previous one when their state matches.
    fn on_state_changed(&mut self) {
        let cr = self.current_clip_rect();
        let tex = self.current_texture();
        let n = self.cmd_buffer.len();
        if n == 0 {
            self.add_draw_cmd();
            return;
        }
        let last = self.cmd_buffer[n - 1];
        if last.callback.is_some() {
            self.add_draw_cmd();
            return;
        }
        if last.elem_count == 0 {
            {
                let l = &mut self.cmd_buffer[n - 1];
                l.clip_rect = cr;
                l.texture_id = tex;
            }
            if n >= 2 {
                let prev = self.cmd_buffer[n - 2];
                if prev.callback.is_none() && prev.texture_id == tex && prev.clip_rect == cr
                    && prev.idx_offset + prev.elem_count == self.cmd_buffer[n - 1].idx_offset
                {
                    self.cmd_buffer.pop();
                }
            }
            return;
        }
        if last.clip_rect != cr || last.texture_id != tex { self.add_draw_cmd(); }
    }

    // -- Clipping --

    /// Pushes a clip rect (intersected with the current one by default).
    ///
    /// Uses `intersect_with_current = true`; [`push_clip_rect_with`](Self::push_clip_rect_with) takes every argument.
    pub fn push_clip_rect(&mut self, rect: Rect) { self.push_clip_rect_with(rect, true) }
    /// [`push_clip_rect`](Self::push_clip_rect) with every argument.
    ///
    /// Pushes a clip rect (intersected with the current one by default).
    pub fn push_clip_rect_with(&mut self, mut rect: Rect, intersect_with_current: bool) {
        if intersect_with_current {
            if let Some(top) = self.clip_rect_stack.last() { rect = rect.intersect(*top); }
        }
        if rect.max.x < rect.min.x { rect.max.x = rect.min.x; }
        if rect.max.y < rect.min.y { rect.max.y = rect.min.y; }
        self.clip_rect_stack.push(rect);
        self.on_state_changed();
    }

    pub fn push_clip_rect_full_screen(&mut self) { self.push_clip_rect_with(NO_CLIP, false); }

    pub fn pop_clip_rect(&mut self) {
        self.clip_rect_stack.pop();
        self.on_state_changed();
    }

    // -- Texture --

    pub fn push_texture(&mut self, id: TextureId) {
        self.texture_stack.push(id);
        self.on_state_changed();
    }

    pub fn pop_texture(&mut self) {
        self.texture_stack.pop();
        self.on_state_changed();
    }

    // -- Callbacks, blur, sampler --

    fn add_callback_raw(&mut self, cb: DrawCallback) {
        let cmd = DrawCmd {
            callback: Some(cb),
            clip_rect: self.current_clip_rect(),
            texture_id: self.current_texture(),
            idx_offset: self.idx_buffer.len() as u32,
            ..Default::default()
        };
        match self.cmd_buffer.last_mut() {
            Some(last) if last.elem_count == 0 && last.callback.is_none() => *last = cmd,
            _ => self.cmd_buffer.push(cmd),
        }
        self.add_draw_cmd();
    }

    /// Appends an application callback command.
    pub fn add_callback(&mut self, func: fn(&DrawCmd, usize), user_data: usize) {
        self.add_callback_raw(DrawCallback::User(UserCallback { func, user_data }));
    }

    /// Switches texture filtering for the following commands of this list.
    pub fn add_sampler_filter(&mut self, filter: SamplerFilter) { self.add_callback_raw(DrawCallback::Sampler(filter)); }

    /// True for a sampler-filter command; returns its filter.
    pub fn sampler_command(cmd: &DrawCmd) -> Option<SamplerFilter> {
        match cmd.callback { Some(DrawCallback::Sampler(f)) => Some(f), _ => None }
    }

    /// True for a backdrop-blur command.
    pub fn is_blur_command(cmd: &DrawCmd) -> bool { matches!(cmd.callback, Some(DrawCallback::Blur(_))) }

    /// The request of a blur command of this list.
    pub fn blur_request(&self, cmd: &DrawCmd) -> Option<&BlurRequest> {
        match cmd.callback {
            Some(DrawCallback::Blur(i)) if i >= 1 && i <= self.blurs.len() => Some(&self.blurs[i - 1]),
            _ => None,
        }
    }

    /// Blurs what is already drawn behind [min, max] (rounded), then fills the
    /// panel with `tint`. Renderers without blur support show the tint only.
    ///
    /// Uses `rounding = 0.0`, `tint = Color::rgba(255, 255, 255, 40)`, `saturation = 1.0`; [`add_backdrop_blur_with`](Self::add_backdrop_blur_with) takes every argument.
    pub fn add_backdrop_blur(&mut self, min: Vec2, max: Vec2, radius: f32) { self.add_backdrop_blur_with(min, max, radius, 0.0, Color::rgba(255, 255, 255, 40), 1.0) }
    /// [`add_backdrop_blur`](Self::add_backdrop_blur) with every argument.
    ///
    /// Blurs what is already drawn behind [min, max] (rounded), then fills the
    /// panel with `tint`. Renderers without blur support show the tint only.
    pub fn add_backdrop_blur_with(&mut self, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32) {
        if !(max.x > min.x && max.y > min.y && radius.is_finite()) { return; }
        if self.blurs.len() < 4096 {
            self.blurs.push(BlurRequest {
                rect: Rect::new(min, max),
                clip_rect: self.current_clip_rect(),
                radius: clampf(radius, 0.0, 256.0),
                rounding: if rounding.is_finite() { rounding.max(0.0) } else { 0.0 },
                saturation: if saturation.is_finite() { clampf(saturation, 0.0, 2.0) } else { 1.0 },
            });
            let n = self.blurs.len();
            self.add_callback_raw(DrawCallback::Blur(n));
        }
        if tint.a() > 0 { self.add_rect_filled_with(min, max, tint, rounding, DrawFlags::NONE); }
    }

    /// Deep copy of the recorded output (vertices, indices, commands, blurs).
    pub fn clone_output(&self) -> DrawList {
        let mut out = DrawList::new();
        out.vtx_buffer = self.vtx_buffer.clone();
        out.idx_buffer = self.idx_buffer.clone();
        out.cmd_buffer = self.cmd_buffer.clone();
        out.blurs = self.blurs.clone();
        out.default_tex = self.default_tex;
        out.white_uv = self.white_uv;
        out.vtx_write_pos = out.vtx_buffer.len() as u32;
        out.idx_write_pos = out.idx_buffer.len() as u32;
        out
    }

    /// Scales every command's clip rect (renderers working in framebuffer pixels).
    pub fn scale_clip_rects(&mut self, scale: Vec2) {
        for c in &mut self.cmd_buffer {
            c.clip_rect.min.x *= scale.x;
            c.clip_rect.min.y *= scale.y;
            c.clip_rect.max.x *= scale.x;
            c.clip_rect.max.y *= scale.y;
        }
        for b in &mut self.blurs {
            b.clip_rect.min.x *= scale.x;
            b.clip_rect.min.y *= scale.y;
            b.clip_rect.max.x *= scale.x;
            b.clip_rect.max.y *= scale.y;
        }
    }

    // -- Raw buffers (effects) --

    /// Direct access to the current channel's buffers. Call
    /// [`raw_buffers_changed`](Self::raw_buffers_changed) after changing sizes.
    pub fn raw_buffers(&mut self) -> (&mut Vec<DrawVert>, &mut Vec<DrawIdx>, &mut Vec<DrawCmd>) {
        (&mut self.vtx_buffer, &mut self.idx_buffer, &mut self.cmd_buffer)
    }
    pub fn raw_buffers_changed(&mut self) {
        self.vtx_write_pos = self.vtx_buffer.len() as u32;
        self.idx_write_pos = self.idx_buffer.len() as u32;
    }

    // -- Low-level emission --

    /// Reserves space; returns the base vertex index.
    pub fn prim_reserve(&mut self, vtx_count: u32, idx_count: u32) -> DrawIdx {
        if self.cmd_buffer.last().is_none_or(|c| c.callback.is_some()) { self.add_draw_cmd(); }
        if let Some(c) = self.cmd_buffer.last_mut() { c.elem_count += idx_count; }
        let vsz = self.vtx_buffer.len();
        let isz = self.idx_buffer.len();
        self.vtx_buffer.resize(vsz + vtx_count as usize, DrawVert::default());
        self.idx_buffer.resize(isz + idx_count as usize, 0);
        self.vtx_write_pos = vsz as u32;
        self.idx_write_pos = isz as u32;
        vsz as DrawIdx
    }

    /// Gives back the tail of the last reservation.
    pub fn prim_unreserve(&mut self, vtx_count: u32, idx_count: u32) {
        let Some(cmd) = self.cmd_buffer.last_mut() else { return };
        let idx_count = idx_count.min(cmd.elem_count);
        cmd.elem_count -= idx_count;
        let nv = self.vtx_buffer.len() - (vtx_count as usize).min(self.vtx_buffer.len());
        self.vtx_buffer.truncate(nv);
        let ni = self.idx_buffer.len() - (idx_count as usize).min(self.idx_buffer.len());
        self.idx_buffer.truncate(ni);
    }

    #[inline]
    pub fn prim_write_vtx(&mut self, pos: Vec2, uv: Vec2, col: Color) {
        let i = self.vtx_write_pos as usize;
        if i >= self.vtx_buffer.len() {
            debug_assert!(false, "prim_write_vtx overflow");
            return;
        }
        let col = self.apply_alpha(col);
        self.vtx_buffer[i] = DrawVert { pos, uv, col };
        self.vtx_write_pos += 1;
    }

    #[inline]
    pub fn prim_write_idx(&mut self, idx: DrawIdx) {
        let i = self.idx_write_pos as usize;
        if i >= self.idx_buffer.len() {
            debug_assert!(false, "prim_write_idx overflow");
            return;
        }
        self.idx_buffer[i] = idx;
        self.idx_write_pos += 1;
    }

    pub fn prim_rect(&mut self, a: Vec2, c: Vec2, col: Color) {
        let uv = self.white_uv;
        self.prim_rect_uv(a, c, uv, uv, col);
    }

    pub fn prim_rect_uv(&mut self, a: Vec2, c: Vec2, uv_a: Vec2, uv_c: Vec2, col: Color) {
        self.prim_quad_uv(a, Vec2::new(c.x, a.y), c, Vec2::new(a.x, c.y),
                          uv_a, Vec2::new(uv_c.x, uv_a.y), uv_c, Vec2::new(uv_a.x, uv_c.y), col);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prim_quad_uv(&mut self, a: Vec2, b: Vec2, c: Vec2, d: Vec2, uv_a: Vec2, uv_b: Vec2, uv_c: Vec2, uv_d: Vec2, col: Color) {
        let base = self.vtx_write_pos;
        self.prim_write_vtx(a, uv_a, col);
        self.prim_write_vtx(b, uv_b, col);
        self.prim_write_vtx(c, uv_c, col);
        self.prim_write_vtx(d, uv_d, col);
        self.prim_write_idx(base);
        self.prim_write_idx(base + 1);
        self.prim_write_idx(base + 2);
        self.prim_write_idx(base);
        self.prim_write_idx(base + 2);
        self.prim_write_idx(base + 3);
    }
}

/// Draw list splitter (the 1.x `VgDrawListSplitter`): records into channels
/// and merges them back. The channels live in the list; this type forwards to
/// [`DrawList::channels_split`] / [`DrawList::channels_set_current`] /
/// [`DrawList::channels_merge`] (a split into fewer than 2 channels does nothing).
#[derive(Clone, Copy, Debug, Default)]
pub struct DrawListSplitter;

impl DrawListSplitter {
    pub fn split(&mut self, list: &mut DrawList, count: i32) {
        if count > 1 {
            list.channels_split(count);
        }
    }
    pub fn set_current_channel(&mut self, list: &mut DrawList, index: i32) { list.channels_set_current(index); }
    pub fn merge(&mut self, list: &mut DrawList) { list.channels_merge(); }
    /// Nothing to free: the channels belong to the list.
    pub fn clear(&mut self) {}
}

/// The output of a frame, consumed by the renderer (`VgDrawData`). Lists are
/// borrowed from the context (and any overlay lists added by the application).
#[derive(Debug, Default)]
pub struct DrawData<'a> {
    pub draw_lists: Vec<&'a DrawList>,
    pub total_vtx_count: i32,
    pub total_idx_count: i32,
    pub display_pos: Vec2,
    pub display_size: Vec2,
    pub framebuffer_scale: Vec2,
}

impl<'a> DrawData<'a> {
    /// Something to draw on a non-empty display.
    pub fn is_valid(&self) -> bool { !self.draw_lists.is_empty() && self.display_size.x > 0.0 && self.display_size.y > 0.0 }

    /// Appends a list (e.g. an app-built overlay).
    pub fn add_draw_list(&mut self, list: &'a DrawList) {
        self.draw_lists.push(list);
        self.total_vtx_count += list.vertices().len() as i32;
        self.total_idx_count += list.indices().len() as i32;
    }

    /// Flattened vertices of every list.
    pub fn get_vtx_data(&self) -> Vec<DrawVert> {
        let mut out = Vec::with_capacity(self.total_vtx_count.max(0) as usize);
        for l in &self.draw_lists { out.extend_from_slice(l.vertices()); }
        out
    }

    /// Flattened indices, rebased into the flattened vertex buffer.
    pub fn get_idx_data(&self) -> Vec<DrawIdx> {
        let mut out = Vec::with_capacity(self.total_idx_count.max(0) as usize);
        let mut base: DrawIdx = 0;
        for l in &self.draw_lists {
            out.extend(l.indices().iter().map(|i| i + base));
            base += l.vertices().len() as DrawIdx;
        }
        out
    }

    /// Flattened commands (idx_offset rebased).
    pub fn get_cmd_data(&self) -> Vec<DrawCmd> {
        let mut out = Vec::new();
        let mut idx_base = 0u32;
        for l in &self.draw_lists {
            for c in l.commands() {
                let mut c = *c;
                c.idx_offset += idx_base;
                out.push(c);
            }
            idx_base += l.indices().len() as u32;
        }
        out
    }

    /// Vertices expanded per index (renderers without index buffers).
    pub fn get_deindexed_vtx_data(&self) -> Vec<DrawVert> {
        let mut out = Vec::with_capacity(self.total_idx_count.max(0) as usize);
        for l in &self.draw_lists {
            let v = l.vertices();
            out.extend(l.indices().iter().map(|&i| v.get(i as usize).copied().unwrap_or_default()));
        }
        out
    }

    pub fn clear(&mut self) {
        self.draw_lists.clear();
        self.total_vtx_count = 0;
        self.total_idx_count = 0;
        self.display_pos = Vec2::ZERO;
        self.display_size = Vec2::ZERO;
        self.framebuffer_scale = Vec2::new(1.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_merge_on_state_changes() {
        let mut dl = DrawList::new();
        dl.push_clip_rect_with(Rect::from_coords(0.0, 0.0, 100.0, 100.0), false);
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), Color::WHITE);
        dl.push_clip_rect(Rect::from_coords(0.0, 0.0, 50.0, 50.0));
        dl.pop_clip_rect();   // nothing drawn under the inner clip: merged back
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), Color::WHITE);
        let drawn: Vec<_> = dl.commands().iter().filter(|c| c.elem_count > 0).collect();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].elem_count, 12);
    }

    #[test]
    fn channels_reorder_output() {
        let mut dl = DrawList::new();
        dl.channels_split(2);
        dl.channels_set_current(1);
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), Color::rgb(1, 0, 0));
        dl.channels_set_current(0);
        dl.add_rect_filled(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), Color::rgb(2, 0, 0));
        dl.channels_merge();
        // Channel 0's quad (vertices 4..8) is drawn first.
        assert_eq!(dl.indices()[0], 4);
        assert_eq!(dl.indices()[6], 0);
        assert_eq!(dl.channels_count(), 1);
    }

    #[test]
    fn blur_and_sampler_markers() {
        let mut dl = DrawList::new();
        dl.add_sampler_filter(SamplerFilter::Nearest);
        dl.add_backdrop_blur_with(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0), 8.0, 2.0, Color::rgba(255, 255, 255, 40), 1.0);
        let cmds = dl.commands();
        assert_eq!(DrawList::sampler_command(&cmds[0]), Some(SamplerFilter::Nearest));
        assert!(DrawList::is_blur_command(&cmds[1]));
        assert_eq!(dl.blur_request(&cmds[1]).unwrap().radius, 8.0);
        assert!(cmds.iter().any(|c| c.elem_count > 0));
    }

    #[test]
    fn unreserve_and_global_alpha() {
        let mut dl = DrawList::new();
        dl.global_alpha = 0.5;
        dl.prim_reserve(8, 12);
        dl.prim_rect(Vec2::ZERO, Vec2::new(1.0, 1.0), Color::rgba(0, 0, 0, 200));
        dl.prim_unreserve(4, 6);
        assert_eq!(dl.vtx_count(), 4);
        assert_eq!(dl.idx_count(), 6);
        assert_eq!(dl.vertices()[0].col.a(), 100);
        assert_eq!(dl.commands()[0].elem_count, 6);
    }
}
