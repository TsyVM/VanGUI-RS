//! Viewports / platform windows (port of `src/core/vg_viewport.vg`, the 1.x
//! multi-viewport support).
//!
//! The main viewport is the application window; with
//! [`Context::enable_viewports`]`(true)`, a top-level window that leaves the
//! main viewport's rectangle (or every floating window, with
//! [`PlatformIO::config_no_auto_merge`]) gets a secondary viewport, which
//! [`Context::update_platform_windows`] turns into an OS window through the
//! [`PlatformIO`] callbacks.
//!
//! Coordinates: everything stays relative to the main viewport's client area.
//! A viewport at pos (x, y) is an OS window whose client origin is the main
//! client origin + (x, y); platform backends add `viewport.pos` to mouse
//! events coming from secondary windows. This keeps single-viewport code
//! unchanged.
//!
//! Per frame, with viewports on:
//!
//! ```ignore
//! ctx.new_frame(); /* ui */ ctx.render();
//! renderer.render_draw_data(&ctx.draw_data());
//! ctx.update_platform_windows();
//! ctx.render_platform_windows_default();
//! // before shutting the backends down:
//! ctx.destroy_platform_windows();
//! ```
//!
//! Self-protection: every callback is optional, at most [`MAX_VIEWPORTS`] OS
//! windows exist, positions / sizes from the OS are sanitised, and a viewport
//! whose window stopped being submitted is destroyed the next time
//! `update_platform_windows()` runs.
//!
//! C++ → Rust: the `VgPlatformIO` function pointers taking `VgViewport*` are
//! boxed closures taking `&mut Viewport`; the `void* render_arg` parameters are
//! gone (closures capture what they need); the render callbacks receive the
//! viewport's [`DrawData`]; `void*` handles are `usize` and user data is
//! `Option<Box<dyn Any>>`.

use std::any::Any;

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{BackendFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::types::{Id, Rect, Vec2};
use crate::core::window_state::{is_popup_kind, WindowKind};
use crate::draw::draw_list::{DrawData, DrawList};
use crate::text::layout::visible_label;
use crate::vg_flags;

/// At most this many viewports (the main one included) exist.
pub const MAX_VIEWPORTS: usize = 64;
/// ID of the main viewport.
pub const MAIN_VIEWPORT_ID: Id = Id(0x1111_1111);

vg_flags! {
    /// Viewport flags (`VgViewportFlags`). C++ test: `has`.
    pub struct ViewportFlags: u32 {
        const NONE = 0;
        const IS_PLATFORM_WINDOW = 1 << 0;
        const IS_PLATFORM_MONITOR = 1 << 1;
        /// Created / managed by the application (the main viewport).
        const OWNED_BY_APP = 1 << 2;
        /// No OS title bar / borders.
        const NO_DECORATION = 1 << 3;
        const NO_TASK_BAR_ICON = 1 << 4;
        const NO_FOCUS_ON_APPEARING = 1 << 5;
        const NO_FOCUS_ON_CLICK = 1 << 6;
        /// Mouse passes through (while dragging it).
        const NO_INPUTS = 1 << 7;
        const NO_RENDERER_CLEAR = 1 << 8;
        /// Never merge back into the main viewport.
        const NO_AUTO_MERGE = 1 << 9;
        /// Tooltips.
        const TOP_MOST = 1 << 10;
        const CAN_HOST_OTHER_WINDOWS = 1 << 11;
        /// Updated by `update_platform_windows()`.
        const IS_MINIMIZED = 1 << 12;
        const IS_FOCUSED = 1 << 13;
    }
}

/// A viewport: the main application window or a secondary OS window
/// (`VgViewport` + the internal `VgViewportP`).
pub struct Viewport {
    pub id: Id,
    pub flags: ViewportFlags,
    /// Main-viewport-relative coordinates.
    pub pos: Vec2,
    pub size: Vec2,
    /// Minus menu bars / task bars.
    pub work_pos: Vec2,
    pub work_size: Vec2,
    pub dpi_scale: f32,
    pub parent_viewport_id: Id,

    // Backend data
    pub renderer_user_data: Option<Box<dyn Any>>,
    pub platform_user_data: Option<Box<dyn Any>>,
    /// GLFWwindow*, SDL_Window*, HWND... (as an address).
    pub platform_handle: usize,
    /// HWND / NSWindow* when `platform_handle` is a wrapper.
    pub platform_handle_raw: usize,
    pub platform_window_created: bool,
    /// Set by the platform backend when the OS moved it.
    pub platform_request_move: bool,
    pub platform_request_resize: bool,
    pub platform_request_close: bool,

    // Internal (VgViewportP)
    /// Lists of this viewport's draw data (secondary viewports).
    pub(crate) draw_order: Vec<DrawTarget>,
    /// `draw_data != nullptr`.
    pub(crate) has_draw_data: bool,
    pub(crate) bg_list: Option<Box<DrawList>>,
    pub(crate) fg_list: Option<Box<DrawList>>,
    pub(crate) last_frame_active: u64,
    /// Window that owns this secondary viewport.
    pub(crate) window_id: Id,
    pub(crate) last_platform_pos: Vec2,
    pub(crate) last_platform_size: Vec2,
    pub(crate) last_title: String,
}

impl std::fmt::Debug for Viewport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Viewport")
            .field("id", &self.id)
            .field("flags", &self.flags)
            .field("pos", &self.pos)
            .field("size", &self.size)
            .field("work_pos", &self.work_pos)
            .field("work_size", &self.work_size)
            .field("dpi_scale", &self.dpi_scale)
            .field("platform_window_created", &self.platform_window_created)
            .finish()
    }
}

/// A detached viewport (C++ `VgViewport` is default-constructible; backend
/// tests hand one to a renderer's viewport callback).
impl Default for Viewport {
    fn default() -> Self { Viewport::new(Id::NONE) }
}

impl Viewport {
    fn new(id: Id) -> Viewport {
        Viewport {
            id,
            flags: ViewportFlags::NONE,
            pos: Vec2::ZERO,
            size: Vec2::ZERO,
            work_pos: Vec2::ZERO,
            work_size: Vec2::ZERO,
            dpi_scale: 1.0,
            parent_viewport_id: Id::NONE,
            renderer_user_data: None,
            platform_user_data: None,
            platform_handle: 0,
            platform_handle_raw: 0,
            platform_window_created: false,
            platform_request_move: false,
            platform_request_resize: false,
            platform_request_close: false,
            draw_order: Vec::new(),
            has_draw_data: false,
            bg_list: None,
            fg_list: None,
            last_frame_active: 0,
            window_id: Id::NONE,
            last_platform_pos: Vec2::new(-1.0e30, -1.0e30),
            last_platform_size: Vec2::ZERO,
            last_title: String::new(),
        }
    }
    /// Centre of the viewport.
    pub fn get_center(&self) -> Vec2 { Vec2::new(self.pos.x + self.size.x * 0.5, self.pos.y + self.size.y * 0.5) }
    /// Centre of the work area.
    pub fn get_work_center(&self) -> Vec2 {
        Vec2::new(self.work_pos.x + self.work_size.x * 0.5, self.work_pos.y + self.work_size.y * 0.5)
    }
    /// The window that owns this secondary viewport (`NONE` for the main one).
    pub fn window_id(&self) -> Id { self.window_id }
    fn rect(&self) -> Rect { Rect::new(self.pos, self.pos + self.size) }
}

/// A monitor (`VgPlatformMonitor`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformMonitor {
    /// Main-viewport-relative.
    pub main_pos: Vec2,
    pub main_size: Vec2,
    pub work_pos: Vec2,
    pub work_size: Vec2,
    /// 1 by default, as in C++.
    pub dpi_scale: f32,
    pub platform_handle: usize,
}

impl Default for PlatformMonitor {
    fn default() -> Self {
        PlatformMonitor { main_pos: Vec2::default(), main_size: Vec2::default(), work_pos: Vec2::default(), work_size: Vec2::default(),
                          dpi_scale: 1.0, platform_handle: 0 }
    }
}

/// `fn(&mut Viewport)` callback.
pub type ViewportFn = Box<dyn FnMut(&mut Viewport)>;
/// `fn(&mut Viewport, Vec2)` callback.
pub type ViewportVec2Fn = Box<dyn FnMut(&mut Viewport, Vec2)>;
/// `fn(&mut Viewport) -> Vec2` callback.
pub type ViewportGetVec2Fn = Box<dyn FnMut(&mut Viewport) -> Vec2>;
/// `fn(&mut Viewport) -> bool` callback.
pub type ViewportGetBoolFn = Box<dyn FnMut(&mut Viewport) -> bool>;
/// Render callback: the viewport and its draw data.
pub type ViewportRenderFn = Box<dyn FnMut(&Viewport, &DrawData<'_>)>;
/// Swap-buffers callback.
pub type ViewportSwapFn = Box<dyn FnMut(&Viewport)>;
/// `fn(&mut Viewport, &str)` callback.
pub type ViewportStrFn = Box<dyn FnMut(&mut Viewport, &str)>;
/// `fn(&mut Viewport, f32)` callback.
pub type ViewportF32Fn = Box<dyn FnMut(&mut Viewport, f32)>;
/// `fn(&mut Viewport) -> f32` callback.
pub type ViewportGetF32Fn = Box<dyn FnMut(&mut Viewport) -> f32>;

/// Callbacks the backends install to drive secondary OS windows
/// (`VgPlatformIO`). Every one is optional except `platform_create_window` /
/// `platform_destroy_window`, which [`Context::enable_viewports`] requires.
pub struct PlatformIO {
    // Platform (window system)
    pub platform_create_window: Option<ViewportFn>,
    pub platform_destroy_window: Option<ViewportFn>,
    pub platform_show_window: Option<ViewportFn>,
    pub platform_set_window_pos: Option<ViewportVec2Fn>,
    pub platform_get_window_pos: Option<ViewportGetVec2Fn>,
    pub platform_set_window_size: Option<ViewportVec2Fn>,
    pub platform_get_window_size: Option<ViewportGetVec2Fn>,
    pub platform_set_window_focus: Option<ViewportFn>,
    pub platform_get_window_focus: Option<ViewportGetBoolFn>,
    pub platform_get_window_minimized: Option<ViewportGetBoolFn>,
    pub platform_set_window_title: Option<ViewportStrFn>,
    pub platform_set_window_alpha: Option<ViewportF32Fn>,
    pub platform_update_window: Option<ViewportFn>,
    pub platform_render_window: Option<ViewportRenderFn>,
    pub platform_swap_buffers: Option<ViewportSwapFn>,
    pub platform_get_window_dpi_scale: Option<ViewportGetF32Fn>,
    pub platform_on_changed_viewport: Option<ViewportFn>,
    pub platform_user_data: Option<Box<dyn Any>>,
    // Renderer
    pub renderer_create_window: Option<ViewportFn>,
    pub renderer_destroy_window: Option<ViewportFn>,
    pub renderer_set_window_size: Option<ViewportVec2Fn>,
    pub renderer_render_window: Option<ViewportRenderFn>,
    pub renderer_swap_buffers: Option<ViewportSwapFn>,
    pub renderer_user_data: Option<Box<dyn Any>>,

    /// Optional; popups are kept on a monitor.
    pub monitors: Vec<PlatformMonitor>,

    // Configuration (1.x ConfigViewports*)
    /// Every floating window gets its own viewport.
    pub config_no_auto_merge: bool,
    pub config_no_task_bar_icon: bool,
    pub config_no_decoration: bool,
    pub config_no_default_parent: bool,
}

impl Default for PlatformIO {
    fn default() -> Self {
        PlatformIO {
            platform_create_window: None,
            platform_destroy_window: None,
            platform_show_window: None,
            platform_set_window_pos: None,
            platform_get_window_pos: None,
            platform_set_window_size: None,
            platform_get_window_size: None,
            platform_set_window_focus: None,
            platform_get_window_focus: None,
            platform_get_window_minimized: None,
            platform_set_window_title: None,
            platform_set_window_alpha: None,
            platform_update_window: None,
            platform_render_window: None,
            platform_swap_buffers: None,
            platform_get_window_dpi_scale: None,
            platform_on_changed_viewport: None,
            platform_user_data: None,
            renderer_create_window: None,
            renderer_destroy_window: None,
            renderer_set_window_size: None,
            renderer_render_window: None,
            renderer_swap_buffers: None,
            renderer_user_data: None,
            monitors: Vec::new(),
            config_no_auto_merge: false,
            config_no_task_bar_icon: false,
            config_no_decoration: true,
            config_no_default_parent: false,
        }
    }
}

impl std::fmt::Debug for PlatformIO {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformIO")
            .field("can_create_windows", &(self.platform_create_window.is_some() && self.platform_destroy_window.is_some()))
            .field("monitors", &self.monitors)
            .field("config_no_auto_merge", &self.config_no_auto_merge)
            .field("config_no_task_bar_icon", &self.config_no_task_bar_icon)
            .field("config_no_decoration", &self.config_no_decoration)
            .field("config_no_default_parent", &self.config_no_default_parent)
            .finish()
    }
}

fn vp_finite2(v: Vec2) -> bool { v.x.is_finite() && v.y.is_finite() }

fn sanitize_pos(v: Vec2) -> Vec2 {
    if !vp_finite2(v) { return Vec2::ZERO; }
    Vec2::new(v.x.clamp(-1.0e6, 1.0e6), v.y.clamp(-1.0e6, 1.0e6))
}

fn sanitize_size(v: Vec2) -> Vec2 {
    if !vp_finite2(v) { return Vec2::new(1.0, 1.0); }
    Vec2::new(v.x.clamp(1.0, 65536.0), v.y.clamp(1.0, 65536.0))
}

fn rect_inside(outer: &Rect, r: &Rect) -> bool {
    r.min.x >= outer.min.x - 0.5 && r.min.y >= outer.min.y - 0.5 && r.max.x <= outer.max.x + 0.5 && r.max.y <= outer.max.y + 0.5
}

fn reset_viewport_list(l: &mut DrawList, tex: crate::core::types::TextureId, white_uv: Vec2, r: Rect) {
    l.reset_for_new_frame();
    l.set_default_texture(tex, white_uv);
    l.push_clip_rect_with(r, false);
}

impl Context {
    fn can_create_platform_windows(&self) -> bool {
        self.platform_io.platform_create_window.is_some() && self.platform_io.platform_destroy_window.is_some()
    }

    fn find_vp_index(&self, id: Id) -> Option<usize> { self.viewports.iter().position(|v| v.id == id) }

    fn destroy_platform_window_at(&mut self, i: usize) {
        let io = &mut self.platform_io;
        let vp = &mut self.viewports[i];
        if vp.platform_window_created {
            if let Some(f) = io.renderer_destroy_window.as_mut() { f(vp); }
            if let Some(f) = io.platform_destroy_window.as_mut() { f(vp); }
        }
        vp.platform_window_created = false;
        vp.renderer_user_data = None;
        vp.platform_user_data = None;
        vp.platform_handle = 0;
        vp.platform_handle_raw = 0;
    }

    /// The main viewport, created on first use and refreshed from the display
    /// size and the main menu bar (`main_viewport`).
    pub(crate) fn main_viewport_mut(&mut self) -> &mut Viewport {
        if self.viewports.is_empty() {
            let mut vp = Viewport::new(MAIN_VIEWPORT_ID);
            vp.flags = ViewportFlags::IS_PLATFORM_WINDOW | ViewportFlags::OWNED_BY_APP | ViewportFlags::CAN_HOST_OTHER_WINDOWS;
            vp.platform_window_created = true; // the application's own window
            self.viewports.push(vp);
        }
        let (ds, mbh) = (self.display_size, self.main_menu_bar_height);
        let m = &mut self.viewports[0];
        m.pos = Vec2::ZERO;
        m.size = ds;
        m.work_pos = Vec2::new(0.0, mbh);
        m.work_size = Vec2::new(ds.x, (ds.y - mbh).max(0.0));
        m.has_draw_data = true;
        m
    }

    /// Per-frame viewport upkeep (`viewports_new_frame`): applies what the OS
    /// did to secondary windows and resets their overlay lists.
    pub(crate) fn viewports_new_frame(&mut self) {
        let _ = self.main_viewport_mut();
        let tex = self.font_atlas.tex_id();
        let white = self.font_atlas.white_pixel_uv();
        for i in 1..self.viewports.len() {
            let wid = self.viewports[i].window_id;
            let w = self.find_window_by_id(wid);
            // The OS moved / resized / closed the window (user dragged its frame, Win+Arrow...).
            if self.viewports[i].platform_request_move {
                if let Some(f) = self.platform_io.platform_get_window_pos.as_mut() {
                    let vp = &mut self.viewports[i];
                    let p = sanitize_pos(f(vp));
                    vp.pos = p;
                    vp.last_platform_pos = p;
                    if let Some(w) = w { self.win_mut(w).pos = p; }
                }
            }
            if self.viewports[i].platform_request_resize {
                if let Some(f) = self.platform_io.platform_get_window_size.as_mut() {
                    let vp = &mut self.viewports[i];
                    let s = sanitize_size(f(vp));
                    vp.size = s;
                    vp.last_platform_size = s;
                    if let Some(w) = w {
                        let win = self.win_mut(w);
                        if !win.collapsed { win.size = s; }
                    }
                }
            }
            if self.viewports[i].platform_request_close {
                if let Some(w) = w { self.win_mut(w).close_requested = true; }
            }
            let vp = &mut self.viewports[i];
            vp.platform_request_move = false;
            vp.platform_request_resize = false;
            vp.platform_request_close = false;
            let r = vp.rect();
            if let Some(l) = vp.bg_list.as_deref_mut() { reset_viewport_list(l, tex, white, r); }
            if let Some(l) = vp.fg_list.as_deref_mut() { reset_viewport_list(l, tex, white, r); }
        }
    }

    /// Index of the viewport a window renders into (the main one by default).
    pub(crate) fn viewport_index_for_window(&self, wi: crate::core::window_state::WinIdx) -> usize {
        let w = self.win(wi);
        let vid = match w.root { Some(r) => self.win(r).viewport_id, None => w.viewport_id };
        self.find_vp_index(vid).unwrap_or(0)
    }

    /// Clip rect a top-level window's draw list starts with.
    pub(crate) fn window_screen_clip(&self) -> Rect {
        // The renderer clips per viewport.
        if self.viewports_enabled { return Rect::from_coords(-1.0e6, -1.0e6, 1.0e6, 1.0e6); }
        Rect::new(Vec2::ZERO, self.display_size)
    }

    /// Rectangle windows are kept on (the display, or the window's monitor with viewports).
    pub(crate) fn window_keep_rect(&self, wi: crate::core::window_state::WinIdx) -> Rect {
        let display = Rect::new(Vec2::ZERO, self.display_size);
        if !self.viewports_enabled { return display; }
        // With viewports, windows may leave the main window; keep them on a monitor.
        let w = self.win(wi);
        let c = w.pos + w.size * 0.5;
        let mons = &self.platform_io.monitors;
        if mons.is_empty() { return Rect::from_coords(-1.0e6, -1.0e6, 1.0e6, 1.0e6); }
        let mut best = &mons[0];
        let mut best_d = 3.4e38f32;
        for m in mons {
            let r = Rect::new(m.work_pos, m.work_pos + m.work_size);
            if r.contains(c) { return r; }
            let dx = (r.min.x - c.x).max(0.0).max(c.x - r.max.x);
            let dy = (r.min.y - c.y).max(0.0).max(c.y - r.max.y);
            if dx * dx + dy * dy < best_d {
                best_d = dx * dx + dy * dy;
                best = m;
            }
        }
        Rect::new(best.work_pos, best.work_pos + best.work_size)
    }

    /// End of frame: picks each root window's viewport (`viewports_assign`).
    pub(crate) fn viewports_assign(&mut self) {
        let frame = self.frame_count;
        let main_id;
        let main_rect;
        let main_dpi;
        {
            let main = self.main_viewport_mut();
            main.last_frame_active = frame;
            main_id = main.id;
            main_rect = main.rect();
            main_dpi = main.dpi_scale;
        }
        let enabled = self.viewports_enabled && self.can_create_platform_windows();
        let zs = self.windows_z.clone();
        for wi in zs {
            if self.win(wi).kind == WindowKind::Child { continue; }
            self.win_mut(wi).viewport_owned = false;
            if !self.win(wi).active || !enabled {
                self.win_mut(wi).viewport_id = main_id;
                continue;
            }
            let (wid, kind, flags, outer, request, parent, cls) = {
                let w = self.win(wi);
                (w.id, w.kind, w.flags, w.outer_rect, w.viewport_request, w.parent, w.window_class)
            };
            // Requested viewport (set_next_window_viewport), docking host, popup parent.
            let mut target: Option<usize> = None;
            if request != Id::NONE { target = self.find_vp_index(request); }
            if target.is_none() {
                if let Some(host) = self.dock_host_window_of(wid) {
                    if host != wi { target = self.find_vp_index(self.win(host).viewport_id); }
                }
            }
            let r = outer;
            if target.is_none() && is_popup_kind(kind) && kind != WindowKind::Modal {
                if let Some(proot) = parent.and_then(|p| self.win(p).root) {
                    if let Some(pv) = self.find_vp_index(self.win(proot).viewport_id) {
                        if rect_inside(&self.viewports[pv].rect(), &r) { target = Some(pv); }
                    }
                }
            }
            let cls_set = cls.viewport_flags_override_set;
            let no_merge = self.platform_io.config_no_auto_merge || (cls_set & ViewportFlags::NO_AUTO_MERGE.bits()) != 0;
            if target.is_none() && !no_merge && rect_inside(&main_rect, &r) { target = Some(0); }
            if target.is_none() && (kind == WindowKind::MainMenuBar || kind == WindowKind::Modal) { target = Some(0); }

            let target_id = match target {
                Some(t) => {
                    self.viewports[t].last_frame_active = frame;
                    self.viewports[t].id
                }
                None => {
                    // A viewport of its own.
                    let vid = hash_str("##Viewport", wid);
                    let vi = match self.find_vp_index(vid) {
                        Some(i) => i,
                        None => {
                            if self.viewports.len() >= MAX_VIEWPORTS {
                                self.win_mut(wi).viewport_id = main_id;
                                continue;
                            }
                            self.viewports.push(Viewport::new(vid));
                            self.viewports.len() - 1
                        }
                    };
                    let io = &self.platform_io;
                    let mut f = ViewportFlags::IS_PLATFORM_WINDOW;
                    if io.config_no_decoration { f |= ViewportFlags::NO_DECORATION; }
                    let popupish = is_popup_kind(kind) || kind == WindowKind::Tooltip;
                    if io.config_no_task_bar_icon || popupish { f |= ViewportFlags::NO_TASK_BAR_ICON; }
                    if popupish || flags.has(WindowFlags::NO_FOCUS_ON_APPEARING) { f |= ViewportFlags::NO_FOCUS_ON_APPEARING; }
                    if kind == WindowKind::Tooltip { f |= ViewportFlags::TOP_MOST | ViewportFlags::NO_INPUTS; }
                    if no_merge { f |= ViewportFlags::NO_AUTO_MERGE; }
                    if self.moving_window == Some(wi) { f |= ViewportFlags::NO_INPUTS; } // see through it while dragging (docking)
                    f = ViewportFlags((f.bits() | cls_set) & !cls.viewport_flags_override_clear);
                    let parent_vp = if cls.parent_viewport_id != Id::NONE {
                        cls.parent_viewport_id
                    } else if io.config_no_default_parent {
                        Id::NONE
                    } else {
                        main_id
                    };
                    let vp = &mut self.viewports[vi];
                    vp.window_id = wid;
                    vp.pos = sanitize_pos(r.min);
                    vp.size = sanitize_size(r.max - r.min);
                    vp.work_pos = vp.pos;
                    vp.work_size = vp.size;
                    // Keep the platform-maintained state bits.
                    vp.flags = f | (vp.flags & (ViewportFlags::IS_MINIMIZED | ViewportFlags::IS_FOCUSED));
                    vp.parent_viewport_id = parent_vp;
                    vp.dpi_scale = main_dpi;
                    vp.last_frame_active = frame;
                    let id = vp.id;
                    self.win_mut(wi).viewport_owned = true;
                    id
                }
            };
            self.win_mut(wi).viewport_id = target_id;
        }
        // A secondary viewport whose window was not submitted (or merged back) is
        // destroyed by update_platform_windows().
    }

    /// render(): resets the secondary viewports' draw data (`viewports_build_draw_data`).
    pub(crate) fn viewports_build_draw_data(&mut self) {
        let frame = self.frame_count;
        for vp in self.viewports.iter_mut().skip(1) {
            vp.draw_order.clear();
            vp.has_draw_data = vp.last_frame_active == frame;
            if vp.bg_list.as_deref().is_some_and(|l| !l.commands().is_empty()) {
                vp.draw_order.push(DrawTarget::ViewportBackground(vp.id));
            }
        }
    }

    // -----------------------------------------------------------------------
    // Public API
    // -----------------------------------------------------------------------

    /// The backend callbacks and monitors (`get_platform_io`).
    pub fn platform_io(&self) -> &PlatformIO { &self.platform_io }
    /// The backend callbacks and monitors, to install them (`get_platform_io`).
    pub fn platform_io_mut(&mut self) -> &mut PlatformIO { &mut self.platform_io }

    /// Turns multi-viewport on/off. Returns false (and stays off) when the
    /// platform backend installed no `platform_create_window` /
    /// `platform_destroy_window`.
    pub fn enable_viewports(&mut self, on: bool) -> bool {
        if on && !self.can_create_platform_windows() {
            self.debug_log("enable_viewports: the platform backend installed no platform_create_window/destroy_window".into());
            self.viewports_enabled = false;
            return false;
        }
        self.viewports_enabled = on;
        true
    }

    /// Multi-viewport on?
    pub fn are_viewports_enabled(&self) -> bool { self.viewports_enabled }

    /// The main viewport (the application window).
    pub fn get_main_viewport(&mut self) -> &Viewport { self.main_viewport_mut() }

    /// The viewport under the mouse: what the backend reported with
    /// [`Context::add_mouse_viewport_event`] (`BackendFlags::HAS_MOUSE_HOVERED_VIEWPORT`),
    /// else the top-most viewport whose rectangle contains the mouse.
    pub fn get_mouse_viewport(&mut self) -> &Viewport {
        let _ = self.main_viewport_mut();
        if self.mouse_viewport_id != Id::NONE && self.config.backend_flags.has(BackendFlags::HAS_MOUSE_HOVERED_VIEWPORT) {
            if let Some(i) = self.find_vp_index(self.mouse_viewport_id) { return &self.viewports[i]; }
        }
        let m = self.input.mouse_pos;
        for i in (0..self.viewports.len()).rev() {
            let vp = &self.viewports[i];
            if m.x >= vp.pos.x && m.y >= vp.pos.y && m.x < vp.pos.x + vp.size.x && m.y < vp.pos.y + vp.size.y {
                return &self.viewports[i];
            }
        }
        &self.viewports[0]
    }

    /// The viewport of the current window (the main one outside a window).
    pub fn get_window_viewport(&mut self) -> &Viewport {
        let _ = self.main_viewport_mut();
        let i = match self.current_window { Some(w) => self.viewport_index_for_window(w), None => 0 };
        &self.viewports[i]
    }

    /// A viewport by ID.
    pub fn find_viewport_by_id(&mut self, id: Id) -> Option<&Viewport> {
        let _ = self.main_viewport_mut();
        let i = self.find_vp_index(id)?;
        Some(&self.viewports[i])
    }

    /// A viewport by ID, mutable (backends write the platform fields).
    pub fn find_viewport_by_id_mut(&mut self, id: Id) -> Option<&mut Viewport> {
        let _ = self.main_viewport_mut();
        let i = self.find_vp_index(id)?;
        Some(&mut self.viewports[i])
    }

    /// The viewport whose platform handle (or raw handle) is `handle`.
    pub fn find_viewport_by_platform_handle(&mut self, handle: usize) -> Option<&Viewport> {
        if handle == 0 { return None; }
        let _ = self.main_viewport_mut();
        self.viewports.iter().find(|vp| vp.platform_handle == handle || vp.platform_handle_raw == handle)
    }

    /// Every viewport, the main one first.
    pub fn get_viewports(&mut self) -> Vec<&Viewport> {
        let _ = self.main_viewport_mut();
        self.viewports.iter().collect()
    }

    /// Every viewport, mutable (backends write the platform request flags).
    pub fn viewports_mut(&mut self) -> impl Iterator<Item = &mut Viewport> {
        let _ = self.main_viewport_mut();
        self.viewports.iter_mut()
    }

    /// Renders the next window into the viewport `viewport_id`.
    pub fn set_next_window_viewport(&mut self, viewport_id: Id) {
        self.next_window_viewport_id = viewport_id;
        self.next_window_viewport_set = true;
    }

    fn viewport_list(&mut self, viewport_id: Option<Id>, foreground: bool) -> &mut DrawList {
        let _ = self.main_viewport_mut();
        let idx = match viewport_id { None => Some(0), Some(id) => self.find_vp_index(id) };
        match idx {
            Some(0) | None => if foreground { &mut self.fg_draw_list } else { &mut self.bg_draw_list },
            Some(i) => {
                let tex = self.font_atlas.tex_id();
                let white = self.font_atlas.white_pixel_uv();
                let vp = &mut self.viewports[i];
                let r = vp.rect();
                let slot = if foreground { &mut vp.fg_list } else { &mut vp.bg_list };
                slot.get_or_insert_with(|| {
                    let mut l = Box::new(DrawList::new());
                    reset_viewport_list(&mut l, tex, white, r);
                    l
                })
            }
        }
    }

    /// Background draw list of a viewport (`None` = main).
    pub fn get_background_draw_list_for(&mut self, viewport_id: Option<Id>) -> &mut DrawList { self.viewport_list(viewport_id, false) }
    /// Foreground draw list of a viewport (`None` = main).
    pub fn get_foreground_draw_list_for(&mut self, viewport_id: Option<Id>) -> &mut DrawList { self.viewport_list(viewport_id, true) }

    /// The platform backend reports which viewport the mouse is over (`NONE` = unknown).
    pub fn add_mouse_viewport_event(&mut self, viewport_id: Id) { self.mouse_viewport_id = viewport_id; }

    /// The draw data of a viewport after `render()` (the main one: [`Context::draw_data`]).
    /// `None` when the viewport does not exist or was not used this frame.
    pub fn viewport_draw_data(&self, viewport_id: Id) -> Option<DrawData<'_>> {
        let i = self.find_vp_index(viewport_id)?;
        if i == 0 { return Some(self.draw_data()); }
        let vp = &self.viewports[i];
        if !vp.has_draw_data { return None; }
        Some(self.assemble_draw_data(&vp.draw_order, vp.pos, vp.size, self.draw_framebuffer_scale))
    }

    /// Creates, moves, resizes and destroys the OS windows (call after `render()`).
    pub fn update_platform_windows(&mut self) {
        let _ = self.main_viewport_mut();
        if self.viewports[0].platform_handle != 0 {
            if let Some(f) = self.platform_io.platform_get_window_minimized.as_mut() {
                let main = &mut self.viewports[0];
                let mini = f(main);
                main.flags.set(ViewportFlags::IS_MINIMIZED, mini);
            }
        }

        // Destroy viewports that were not used this frame (window closed, merged
        // back into the main viewport, or viewports turned off).
        let mut i = 1;
        while i < self.viewports.len() {
            let alive = self.viewports_enabled && self.viewports[i].last_frame_active == self.frame_count;
            if alive {
                i += 1;
                continue;
            }
            self.destroy_platform_window_at(i);
            self.viewports.remove(i);
        }
        if !self.viewports_enabled || !self.can_create_platform_windows() { return; }

        for i in 1..self.viewports.len() {
            let w = self.find_window_by_id(self.viewports[i].window_id);
            {
                let io = &mut self.platform_io;
                let vp = &mut self.viewports[i];
                if !vp.platform_window_created {
                    if let Some(f) = io.platform_create_window.as_mut() { f(vp); }
                    if let Some(f) = io.renderer_create_window.as_mut() { f(vp); }
                    vp.platform_window_created = true;
                    vp.last_platform_pos = vp.pos;
                    vp.last_platform_size = vp.size;
                    if let Some(f) = io.platform_show_window.as_mut() { f(vp); }
                } else {
                    if vp.pos.x != vp.last_platform_pos.x || vp.pos.y != vp.last_platform_pos.y {
                        let p = vp.pos;
                        if let Some(f) = io.platform_set_window_pos.as_mut() { f(vp, p); }
                        vp.last_platform_pos = vp.pos;
                    }
                    if vp.size.x != vp.last_platform_size.x || vp.size.y != vp.last_platform_size.y {
                        let s = vp.size;
                        if let Some(f) = io.platform_set_window_size.as_mut() { f(vp, s); }
                        if let Some(f) = io.renderer_set_window_size.as_mut() { f(vp, s); }
                        vp.last_platform_size = vp.size;
                    }
                }
            }
            if let Some(w) = w {
                let label = visible_label(&self.win(w).name);
                if label != self.viewports[i].last_title {
                    let mut end = label.len().min(256);
                    while !label.is_char_boundary(end) { end -= 1; }
                    let title = label[..end].to_string();
                    let vp = &mut self.viewports[i];
                    vp.last_title = title;
                    if let Some(f) = self.platform_io.platform_set_window_title.as_mut() {
                        let t = vp.last_title.clone();
                        f(vp, &t);
                    }
                }
            }
            let io = &mut self.platform_io;
            let vp = &mut self.viewports[i];
            if let Some(f) = io.platform_update_window.as_mut() { f(vp); }
            if let Some(f) = io.platform_get_window_minimized.as_mut() {
                let mini = f(vp);
                vp.flags.set(ViewportFlags::IS_MINIMIZED, mini);
            }
            if let Some(f) = io.platform_get_window_focus.as_mut() {
                let foc = f(vp);
                vp.flags.set(ViewportFlags::IS_FOCUSED, foc);
            }
            let dpi = io.platform_get_window_dpi_scale.as_mut().map(|f| f(vp));
            if let Some(d) = dpi {
                if d.is_finite() && d > 0.1 && d < 16.0 {
                    // dpi_scale_viewports: windows on a viewport whose monitor DPI
                    // changed keep their physical size.
                    let (vid, old) = (self.viewports[i].id, self.viewports[i].dpi_scale);
                    if self.config.dpi_scale_viewports && old > 0.1 && (d - old).abs() > 0.001 {
                        let k = d / old;
                        for slot in self.windows.iter_mut().flatten() {
                            if slot.viewport_id == vid && slot.kind == WindowKind::Regular { slot.size *= k; }
                        }
                    }
                    self.viewports[i].dpi_scale = d;
                }
            }
        }
    }

    /// Renders every visible secondary viewport through the callbacks.
    pub fn render_platform_windows_default(&mut self) {
        if !self.viewports_enabled { return; }
        let mut prw = self.platform_io.platform_render_window.take();
        let mut rrw = self.platform_io.renderer_render_window.take();
        for i in 1..self.viewports.len() {
            let vp = &self.viewports[i];
            if !vp.platform_window_created || vp.flags.has(ViewportFlags::IS_MINIMIZED) || !vp.has_draw_data { continue; }
            let dd = self.assemble_draw_data(&vp.draw_order, vp.pos, vp.size, self.draw_framebuffer_scale);
            if let Some(f) = prw.as_mut() { f(vp, &dd); }
            if let Some(f) = rrw.as_mut() { f(vp, &dd); }
        }
        self.platform_io.platform_render_window = prw;
        self.platform_io.renderer_render_window = rrw;
        let io = &mut self.platform_io;
        for vp in self.viewports.iter().skip(1) {
            if !vp.platform_window_created || vp.flags.has(ViewportFlags::IS_MINIMIZED) || !vp.has_draw_data { continue; }
            if let Some(f) = io.platform_swap_buffers.as_mut() { f(vp); }
            if let Some(f) = io.renderer_swap_buffers.as_mut() { f(vp); }
        }
    }

    /// Destroys every secondary OS window (call before shutting the backends down).
    pub fn destroy_platform_windows(&mut self) {
        for i in 1..self.viewports.len() { self.destroy_platform_window_at(i); }
        if self.viewports.len() > 1 { self.viewports.truncate(1); }
    }
}
