//! Internal window and item state (port of the structures in
//! `src/core/vg_internal.vg.h`).
//!
//! Ownership: the context owns every [`Window`] in a slot arena and refers to
//! them by [`WinIdx`] (the C++ code uses `VgWindow*`, valid for the context's
//! life). A window that stops being submitted is kept so its position, size
//! and scroll survive being hidden; long-unused ones are collected
//! (`gc_stale_windows`), and every index that pointed at them is cleared.

use crate::core::flags::{ChildFlags, WindowFlags};
use crate::core::types::{Id, Rect, Vec2};
use crate::draw::draw_list::DrawList;

/// Handle of a window in its context's arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WinIdx(pub u32);

impl WinIdx {
    #[inline]
    pub fn get(self) -> usize { self.0 as usize }
}

/// Window kind (internal, never exposed in [`WindowFlags`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WindowKind {
    #[default]
    Regular,
    Child,
    Popup,
    Modal,
    Tooltip,
    Menu,
    ComboBox,
    MainMenuBar,
}

/// Popups, modals, menus, combos and tooltips.
#[inline]
pub fn is_popup_kind(k: WindowKind) -> bool {
    matches!(k, WindowKind::Popup | WindowKind::Modal | WindowKind::Menu | WindowKind::ComboBox | WindowKind::Tooltip)
}

/// Class of a window (`VgWindowClass`): groups windows for docking and viewports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowClass {
    pub class_id: Id,
    /// Platform parent for its viewport (`NONE`: main).
    pub parent_viewport_id: Id,
    /// Viewport flags added to its viewport.
    pub viewport_flags_override_set: u32,
    /// Viewport flags removed from its viewport.
    pub viewport_flags_override_clear: u32,
    /// Dock node flags (`VgDockNodeFlags` bits).
    pub dock_node_flags_override_set: u32,
    /// Show a tab strip even for a single window.
    pub docking_always_tab_bar: bool,
    /// May also dock with class-0 windows.
    pub docking_allow_unclassed: bool,
}

impl Default for WindowClass {
    fn default() -> Self {
        WindowClass {
            class_id: Id::NONE, parent_viewport_id: Id::NONE, viewport_flags_override_set: 0,
            viewport_flags_override_clear: 0, dock_node_flags_override_set: 0,
            docking_always_tab_bar: false, docking_allow_unclassed: true,
        }
    }
}

/// One window, child window, popup, menu or tooltip (`VgWindow`).
#[derive(Debug)]
pub struct Window {
    pub name: String,
    pub id: Id,
    pub flags: WindowFlags,
    pub kind: WindowKind,
    pub parent: Option<WinIdx>,
    /// Top-most non-child ancestor (itself for roots).
    pub root: Option<WinIdx>,

    // Geometry (screen space)
    pub pos: Vec2,
    pub size: Vec2,
    pub size_contents: Vec2,
    pub content_size_explicit: Vec2,
    pub scroll: Vec2,
    pub scroll_max: Vec2,
    pub scroll_target: Vec2,
    pub scroll_target_ratio: Vec2,
    pub scroll_smooth_target: Vec2,
    pub overscroll: Vec2,
    pub touch_scrolling: bool,
    pub dock_id_request: Id,
    pub class_id: u32,
    pub window_class: WindowClass,
    pub viewport_id: Id,
    pub viewport_request: Id,
    pub viewport_owned: bool,
    pub close_requested: bool,
    pub scrollbar_x: bool,
    pub scrollbar_y: bool,
    pub title_bar_height: f32,
    pub menu_bar_height: f32,
    pub outer_rect: Rect,
    pub inner_rect: Rect,
    pub clip_rect: Rect,
    pub content_region: Rect,
    pub content_max: Vec2,

    // Layout cursor (screen space)
    pub cursor_start: Vec2,
    pub cursor: Vec2,
    pub cursor_prev_line: Vec2,
    pub cursor_max_x: f32,
    pub cursor_max_y: f32,
    pub curr_line_height: f32,
    pub prev_line_height: f32,
    pub curr_line_text_offset: f32,
    pub prev_line_text_offset: f32,
    pub clip_rect_stack: Vec<Rect>,
    pub indent: f32,
    pub indent_level: i32,
    pub next_item_width: f32,
    pub same_line_active: bool,
    pub same_line_offset: f32,
    pub same_line_spacing: f32,
    pub font_scale: f32,

    // State
    pub visible: bool,
    pub collapsed: bool,
    pub appearing: bool,
    /// Submitted this frame.
    pub active: bool,
    /// Submitted last frame.
    pub was_active: bool,
    pub loaded_from_settings: bool,
    pub cond_once_done: u8,
    pub skip_items: bool,
    pub hidden_frames: i32,
    pub last_frame_active: u64,
    pub last_time_active: f64,
    pub memory_compacted: bool,
    pub copy_contents_log: bool,
    pub bg_alpha: f32,
    pub move_id: Id,
    pub popup_id: Id,

    pub window_padding: Vec2,
    pub dock_hidden: bool,
    pub cell_min_x: f32,
    pub cell_max_x: f32,
    pub child_border: bool,
    pub child_pos_in_parent: Vec2,
    pub child_flags: ChildFlags,
    pub child_user_size: Vec2,
    pub resize_edge: u8,
    pub idle_refresh_time: f64,
    pub frozen: bool,
    pub has_drawn: bool,
    pub idle_capable: bool,
    pub frozen_children: Vec<WinIdx>,
    pub keep_contents_size: bool,
    pub cond_set_done: u8,
    pub debug_begin_false_done: bool,

    pub draw_list: DrawList,
    pub children_this_frame: Vec<WinIdx>,
}

impl Window {
    pub(crate) fn new(name: &str, id: Id) -> Window {
        Window {
            name: name.to_string(),
            id,
            flags: WindowFlags::NONE,
            kind: WindowKind::Regular,
            parent: None,
            root: None,
            pos: Vec2::ZERO,
            size: Vec2::new(400.0, 300.0),
            size_contents: Vec2::ZERO,
            content_size_explicit: Vec2::ZERO,
            scroll: Vec2::ZERO,
            scroll_max: Vec2::ZERO,
            scroll_target: Vec2::new(-1.0, -1.0),
            scroll_target_ratio: Vec2::new(0.5, 0.5),
            scroll_smooth_target: Vec2::new(-1.0, -1.0),
            overscroll: Vec2::ZERO,
            touch_scrolling: false,
            dock_id_request: Id::NONE,
            class_id: 0,
            window_class: WindowClass::default(),
            viewport_id: Id::NONE,
            viewport_request: Id::NONE,
            viewport_owned: false,
            close_requested: false,
            scrollbar_x: false,
            scrollbar_y: false,
            title_bar_height: 0.0,
            menu_bar_height: 0.0,
            outer_rect: Rect::default(),
            inner_rect: Rect::default(),
            clip_rect: Rect::default(),
            content_region: Rect::default(),
            content_max: Vec2::ZERO,
            cursor_start: Vec2::ZERO,
            cursor: Vec2::ZERO,
            cursor_prev_line: Vec2::ZERO,
            cursor_max_x: 0.0,
            cursor_max_y: 0.0,
            curr_line_height: 0.0,
            prev_line_height: 0.0,
            curr_line_text_offset: 0.0,
            prev_line_text_offset: 0.0,
            clip_rect_stack: Vec::new(),
            indent: 0.0,
            indent_level: 0,
            next_item_width: 0.0,
            same_line_active: false,
            same_line_offset: 0.0,
            same_line_spacing: 0.0,
            font_scale: 1.0,
            visible: true,
            collapsed: false,
            appearing: false,
            active: false,
            was_active: false,
            loaded_from_settings: false,
            cond_once_done: 0,
            skip_items: false,
            hidden_frames: 0,
            last_frame_active: 0,
            last_time_active: 0.0,
            memory_compacted: false,
            copy_contents_log: false,
            bg_alpha: -1.0,
            move_id: Id::NONE,
            popup_id: Id::NONE,
            window_padding: Vec2::ZERO,
            dock_hidden: false,
            cell_min_x: -1.0,
            cell_max_x: -1.0,
            child_border: false,
            child_pos_in_parent: Vec2::ZERO,
            child_flags: ChildFlags::NONE,
            child_user_size: Vec2::ZERO,
            resize_edge: 0,
            idle_refresh_time: 0.0,
            frozen: false,
            has_drawn: false,
            idle_capable: false,
            frozen_children: Vec::new(),
            keep_contents_size: false,
            cond_set_done: 0,
            debug_begin_false_done: false,
            draw_list: DrawList::new(),
            children_this_frame: Vec::new(),
        }
    }
}

/// Per-frame item interaction state (`VgItemState`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemState {
    pub active_id: Id,
    pub active_id_prev: Id,
    pub active_id_alive: Id,
    pub active_id_just_activated: bool,
    pub active_id_window: Option<WinIdx>,
    pub active_id_click_offset: Vec2,

    pub hovered_id: Id,
    pub hovered_id_prev: Id,
    pub hovered_id_timer: f32,

    pub last_item_id: Id,
    pub last_item_rect: Rect,
    pub last_item_hovered: bool,
    pub last_item_disabled: bool,
    pub last_item_allow_overlap: bool,
    pub active_id_allow_overlap: bool,
    pub last_item_active: bool,

    pub hovered: bool,
    pub activated: bool,
    pub deactivated: bool,
    pub edited: bool,
    pub toggled: bool,
    pub clicked: bool,
    pub edited_since_activation: bool,

    pub group_start: Vec2,
}

/// Backup entry of the style-variable stack.
#[derive(Clone, Copy, Debug)]
pub struct StyleVarBackup {
    pub var: crate::core::style_types::StyleVar,
    pub is_vec2: bool,
    /// `x` holds the value of scalar variables.
    pub value: Vec2,
}

/// Legacy columns state (`VgColumns`).
#[derive(Clone, Debug)]
pub struct Columns {
    pub count: i32,
    pub id: Id,
    pub is_active: bool,
    pub border: bool,
    pub start_x: f32,
    pub max_x: f32,
    pub current: i32,
    pub line_start_y: f32,
    pub line_max_y: f32,
    pub start_y: f32,
    pub widths: [f32; Columns::MAX],
    pub offsets: [f32; Columns::MAX + 1],
    pub min_column_width: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Columns {
            count: 1, id: Id::NONE, is_active: false, border: true, start_x: 0.0, max_x: 0.0, current: 0,
            line_start_y: 0.0, line_max_y: 0.0, start_y: 0.0, widths: [0.0; Columns::MAX],
            offsets: [0.0; Columns::MAX + 1], min_column_width: 4.0,
        }
    }
}

impl Columns {
    pub const MAX: usize = 64;
    pub fn setup(&mut self, n: i32, x_start: f32, x_end: f32, show_border: bool) {
        self.count = n.clamp(1, Self::MAX as i32);
        self.current = 0;
        self.start_x = x_start;
        self.max_x = x_end;
        self.border = show_border;
        self.is_active = self.count > 1;
        let total = x_end - x_start;
        for i in 0..=self.count as usize {
            self.offsets[i] = x_start + total * (i as f32 / self.count as f32);
        }
        for i in 0..self.count as usize {
            self.widths[i] = self.offsets[i + 1] - self.offsets[i];
        }
    }
}

/// Popup bookkeeping (`VgPopupData`).
#[derive(Clone, Copy, Debug, Default)]
pub struct PopupData {
    pub id: Id,
    pub window: Option<WinIdx>,
    pub parent_window: Option<WinIdx>,
    pub open_pos: Vec2,
    pub open_mouse_pos: Vec2,
    pub open_frame: u64,
    pub modal: bool,
}

/// Persisted window settings (`VgWindowSettings`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowSettings {
    pub pos: Vec2,
    pub size: Vec2,
    pub has_pos: bool,
    pub has_size: bool,
    pub collapsed: bool,
}

/// Applies saved settings to a window.
pub fn apply_window_settings(w: &mut Window, s: &WindowSettings) {
    if s.has_pos { w.pos = s.pos; }
    if s.has_size { w.size = Vec2::new(crate::core::math::maxf(s.size.x, 16.0), crate::core::math::maxf(s.size.y, 16.0)); }
    w.collapsed = s.collapsed;
}

/// Timed debug log (`show_debug_log_window`).
#[derive(Clone, Debug, Default)]
pub struct DebugLog {
    pub lines: std::collections::VecDeque<String>,
}

impl DebugLog {
    pub const MAX_LINES: usize = 512;
    pub fn add(&mut self, line: String) {
        if self.lines.len() >= Self::MAX_LINES { self.lines.pop_front(); }
        self.lines.push_back(line);
    }
}

/// Upper bound on text captured by `log_to_*()`.
pub const LOG_MAX_BYTES: usize = 8 << 20;
/// Nothing is collected below this many windows.
pub const WINDOW_GC_MIN_COUNT: usize = 96;
/// Frames before child windows, popups, menus and tooltips are collected.
pub const WINDOW_GC_AGE_CHILD: u64 = 600;
/// Frames before named top-level windows are collected (their position is kept).
pub const WINDOW_GC_AGE_REGULAR: u64 = 1200;
/// Frames before tables / tab bars not submitted are dropped.
pub const STALE_STATE_AGE: u64 = 1200;
/// Remembered positions of collected windows.
pub const WINDOW_GC_SETTINGS_CAP: usize = 2048;
