//! The context and the frame lifecycle (port of `src/core/vg_context.vg` and
//! the `VgContext` structure of `vg_internal.vg.h`).
//!
//! What it does: [`Context`] holds every piece of state of one VanGUI
//! instance — input, style, fonts, windows, ID stack, popups, per-frame
//! stacks. There is no global or thread-local state: the C++ free functions
//! (`vg::button(...)` on the current context) are methods here
//! (`ctx.button(...)`), so any number of contexts coexist.
//!
//! How it is used, once per frame:
//!
//! ```
//! let mut ctx = vangui::Context::new();
//! ctx.set_fixed_delta_time(1.0 / 60.0);
//! ctx.feed_event(vangui::Event::make_mouse_move(10.0, 10.0));
//! ctx.new_frame();
//! if ctx.begin("Hello") {
//!     ctx.text("World");
//! }
//! ctx.end();
//! ctx.render();
//! let dd = ctx.draw_data();
//! assert!(dd.is_valid());
//! ```
//!
//! What it refuses: events with non-finite positions, out-of-range keys or
//! surrogate codepoints are dropped; the event queue is bounded (mouse moves
//! coalesced first, then the oldest events dropped); push/pop stacks left
//! unbalanced at the end of a frame are reported in the debug log and
//! repaired.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::core::config::{Config, Metrics, VERSION_STR};
use crate::core::flags::*;
use crate::core::id::{hash_int, hash_ptr, hash_str};
use crate::core::input_types::*;
use crate::core::math::{clampf, maxf, minf};
use crate::core::state_storage::StateStorage;
use crate::core::style_types::{Style, StyleColor};
use crate::core::types::{length_sq, Color, Id, Rect, Vec2};
use crate::core::window_state::*;
use crate::draw::draw_list::{DrawData, DrawList, DrawListFlags};
use crate::text::font::FontAtlas;

/// Which draw list a drawing helper targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawTarget {
    /// The background overlay (drawn first).
    Background,
    /// The foreground overlay (drawn last).
    Foreground,
    /// A window's list.
    Window(WinIdx),
    /// The background list of a secondary viewport.
    ViewportBackground(Id),
    /// The foreground list of a secondary viewport.
    ViewportForeground(Id),
}

/// Group stack entry. (The C++ entry also saves `cursor_prev_line` and
/// `prev_line_height`, which `end_group()` never reads.)
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GroupData {
    pub cursor_start: Vec2,
    pub cursor_max_x: f32,
    pub cursor_max_y: f32,
    pub indent: f32,
    pub curr_line_height: f32,
}

/// Item-flag stack entry.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ItemFlagEntry {
    pub option: u32,
    pub enabled: bool,
}

/// set_next_window_size_constraints() callback data.
#[derive(Clone, Copy, Debug, Default)]
pub struct SizeCallbackData {
    /// Window position.
    pub pos: Vec2,
    /// Size before this frame's request.
    pub current_size: Vec2,
    /// Requested size, already clamped; write it to change the result.
    pub desired_size: Vec2,
}

/// Size-constraint callback.
pub type SizeCallback = Box<dyn FnMut(&mut SizeCallbackData)>;
/// A callback taking text: the clipboard setter, the URL opener.
pub type TextFn = Box<dyn FnMut(&str)>;
/// The clipboard getter (`None` = nothing to paste).
pub type ClipboardGetFn = Box<dyn FnMut() -> Option<String>>;

/// Overrides for the next window (`NextWindowData`).
#[derive(Default)]
pub(crate) struct NextWindowData {
    pub content_size: Vec2,
    pub content_size_set: bool,
    pub size_constraint_min: Vec2,
    pub size_constraint_max: Vec2,
    pub size_constraints_set: bool,
    pub size_callback: Option<SizeCallback>,
    pub scroll: Vec2,
    pub scroll_set: bool,
}

/// Menu bar layout backup.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MenuBarBackup {
    pub cursor: Vec2,
    pub cursor_start: Vec2,
    pub cursor_prev_line: Vec2,
    pub max_x: f32,
    pub max_y: f32,
    pub line_h: f32,
    pub prev_line_h: f32,
}

/// Open tree level (tree_push / tree_pop).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TreeLevel {
    pub id: Id,
    pub line_flags: u32,
    pub x: f32,
    pub y0: f32,
    pub last_child_y: f32,
    pub window: Option<WinIdx>,
}

/// One instance of VanGUI: all state, no globals.
pub struct Context {
    // Frame tracking
    pub(crate) frame_count: u64,
    pub(crate) time: f64,
    pub(crate) delta_time: f32,
    pub(crate) fixed_delta_time: f32,
    pub(crate) frame_active: bool,
    pub(crate) time_last: Instant,

    // Display
    pub(crate) display_size: Vec2,
    pub(crate) framebuffer_scale: Vec2,

    // Input
    pub(crate) input: InputState,
    pub(crate) event_queue: Vec<Event>,
    pub(crate) input_chars: Vec<u32>,
    pub(crate) mouse_cursor: MouseCursor,
    pub(crate) focus_request_offset: i32,
    pub(crate) focus_request_pending: bool,
    pub(crate) want_capture_mouse: bool,
    pub(crate) want_capture_keyboard: bool,
    pub(crate) want_text_input: bool,
    pub(crate) close_requested: bool,
    pub(crate) next_window_refresh_when_idle: bool,
    pub(crate) next_window_idle_interval: f32,
    pub(crate) next_window_idle_on_hover: bool,
    pub(crate) next_window_idle_on_focus: bool,
    pub(crate) next_child_border: bool,
    pub(crate) next_child_flags: ChildFlags,
    pub(crate) debug_begin_calls: u32,
    pub(crate) debug_begin_calls_prev: u32,
    pub(crate) debug_begin_loop_index: u32,
    pub(crate) settings_hash: u64,
    pub(crate) next_want_capture_mouse: i8,
    pub(crate) next_want_capture_keyboard: i8,
    pub(crate) accepting_events: bool,
    pub(crate) stack_leak_frames: u64,
    pub(crate) pending_high_surrogate: u16,

    // Runtime configuration and per-frame outputs
    pub(crate) config: Config,
    pub(crate) want_set_mouse_pos: bool,
    pub(crate) want_save_ini: bool,
    pub(crate) ini_loaded: bool,
    pub(crate) ini_dirty_timer: f32,
    pub(crate) framerate_dt: [f32; 60],
    pub(crate) framerate_idx: usize,
    pub(crate) framerate_count: usize,
    pub(crate) framerate_sum: f32,
    pub(crate) metrics: Metrics,
    pub(crate) mouse_stationary_timer: f32,
    pub(crate) hover_item_stationary: bool,
    pub(crate) hover_delay_timer: f32,
    pub(crate) hover_delay_clear_timer: f32,

    // Style
    pub(crate) style: Style,
    pub(crate) style_selector_index: i32,
    pub(crate) color_edit_options: ColorEditFlags,
    pub(crate) color_picker_ref: [f32; 4],
    pub(crate) mouse_source: i32,
    pub(crate) next_item_storage_id: Id,
    // Input routing (set_item_key_owner / shortcut)
    pub(crate) key_owner: [Id; KEY_COUNT],
    pub(crate) key_owner_frame: [u64; KEY_COUNT],
    pub(crate) routes_cur: Vec<crate::core::input::ShortcutRoute>,
    pub(crate) routes_prev: Vec<crate::core::input::ShortcutRoute>,

    // Font
    pub(crate) font_atlas: FontAtlas,
    pub(crate) current_font_index: usize,
    pub(crate) font_stack: Vec<usize>,
    pub(crate) font_size_stack: Vec<f32>,

    // Windows: arena + creation order + lookup + z-order (back = top-most)
    pub(crate) windows: Vec<Option<Box<Window>>>,
    pub(crate) free_window_slots: Vec<u32>,
    pub(crate) window_order: Vec<WinIdx>,
    pub(crate) window_id_map: HashMap<u64, WinIdx>,
    pub(crate) windows_z: Vec<WinIdx>,
    pub(crate) window_stack: Vec<WinIdx>,
    pub(crate) current_window: Option<WinIdx>,
    pub(crate) hovered_window: Option<WinIdx>,
    pub(crate) hovered_root: Option<WinIdx>,
    pub(crate) focused_window: Option<WinIdx>,
    pub(crate) focused_leaf: Option<WinIdx>,
    pub(crate) moving_window: Option<WinIdx>,
    pub(crate) wheel_window: Option<WinIdx>,

    // ID stack
    pub(crate) id_stack: Vec<Id>,

    // Keyboard focus
    pub(crate) focus_id: Id,

    // Item state
    pub(crate) item_state: ItemState,
    pub(crate) next_item_open: bool,
    pub(crate) next_item_open_set: bool,
    pub(crate) next_item_open_cond: Cond,
    pub(crate) log_auto_open_depth: i32,
    pub(crate) next_item_allow_overlap: bool,

    // Navigation (keyboard / gamepad focus; the nav module is not ported yet)
    pub(crate) nav_activate_id: Id,
    pub(crate) nav_enabled: bool,
    pub(crate) nav_focused_id: Id,
    pub(crate) nav_focus_visible: bool,
    pub(crate) tree_stack: Vec<TreeLevel>,
    pub(crate) error_tooltip_text: String,
    pub(crate) error_tooltip_until: f64,
    pub(crate) id_conflict_hovered: Id,
    pub(crate) id_conflict_hovered_count: u32,
    pub(crate) tree_appearing_cur: HashSet<u64>,
    pub(crate) tree_appearing_prev: HashSet<u64>,

    pub(crate) gamepad: GamepadState,
    pub(crate) gamepad_dir_time: f32,
    pub(crate) gamepad_dir_prev: i32,

    // Columns (legacy)
    pub(crate) columns: Columns,

    // Next-window overrides
    pub(crate) next_window_pos: Vec2,
    pub(crate) next_window_pos_pivot: Vec2,
    pub(crate) next_window_size: Vec2,
    pub(crate) next_window_pos_cond: Cond,
    pub(crate) next_window_size_cond: Cond,
    pub(crate) next_window_collapsed_cond: Cond,
    pub(crate) next_window_pos_set: bool,
    pub(crate) next_window_size_set: bool,
    pub(crate) next_window_collapsed: bool,
    pub(crate) next_window_collapsed_set: bool,
    pub(crate) next_window_focus: bool,
    pub(crate) next_window_bg_alpha: f32,
    pub(crate) next_window_bg_alpha_set: bool,
    pub(crate) next_window_data: NextWindowData,
    pub(crate) next_window_viewport_id: Id,
    pub(crate) next_window_viewport_set: bool,
    pub(crate) next_window_class: WindowClass,
    pub(crate) next_window_class_set: bool,
    pub(crate) next_window_dock_id: Id,
    pub(crate) next_window_dock_cond: Cond,
    pub(crate) next_window_dock_set: bool,
    pub(crate) viewports_enabled: bool,
    /// Viewports (index 0 = main). See `core::viewport`.
    pub(crate) viewports: Vec<crate::core::viewport::Viewport>,
    pub(crate) platform_io: crate::core::viewport::PlatformIO,
    pub(crate) mouse_viewport_id: Id,
    /// Docking state, created on demand (C++ `dock_state`).
    pub(crate) dock: Option<Box<crate::docking::DockState>>,
    pub(crate) docking_with_shift: bool,

    // Input routing (set_next_item_shortcut / analog and native key data)
    pub(crate) next_item_shortcut: crate::core::compat::ItemShortcut,
    pub(crate) next_item_shortcut_set: bool,
    pub(crate) next_item_shortcut_flags: InputFlags,
    pub(crate) key_analog: [f32; KEY_COUNT],
    pub(crate) key_native: [(i32, i32); KEY_COUNT],
    pub(crate) mouse_released_time: [f64; MOUSE_COUNT],
    pub(crate) mouse_release_reported: [bool; MOUSE_COUNT],
    // Debug tools
    pub(crate) debug_item_picker_active: bool,
    pub(crate) debug_item_picker_result: Id,
    pub(crate) debug_flash_color: Option<StyleColor>,
    pub(crate) debug_flash_timer: f32,
    pub(crate) debug_flash_backup: Color,
    /// Action bindings (`crate::keyinput`).
    pub(crate) keyinput: crate::keyinput::KeyInputState,

    // Overlay draw lists and the order of the last render()
    pub(crate) bg_draw_list: DrawList,
    pub(crate) fg_draw_list: DrawList,
    pub(crate) draw_order: Vec<DrawTarget>,
    pub(crate) draw_display_pos: Vec2,
    pub(crate) draw_display_size: Vec2,
    pub(crate) draw_framebuffer_scale: Vec2,

    // Style stacks
    pub(crate) style_color_stack: Vec<(StyleColor, Color)>,
    pub(crate) style_var_stack: Vec<StyleVarBackup>,
    pub(crate) item_width_stack: Vec<f32>,
    pub(crate) text_wrap_pos_stack: Vec<f32>,
    pub(crate) item_flags_stack: Vec<ItemFlagEntry>,
    pub(crate) item_flags: u32,
    pub(crate) frame_item_ids: HashMap<u64, Rect>,
    pub(crate) id_conflict_count: u32,
    pub(crate) active_mouse_button: MouseButton,
    pub(crate) button_repeat_stack: Vec<bool>,

    // Popups
    pub(crate) open_popup_stack: Vec<PopupData>,
    pub(crate) begin_popup_stack: Vec<PopupData>,

    // Menus
    pub(crate) menu_bar_window: Option<WinIdx>,
    pub(crate) menu_bar_rect: Rect,
    pub(crate) menu_bar_backup: MenuBarBackup,
    pub(crate) main_menu_bar_height: f32,
    pub(crate) next_combo_max_items: i32,
    pub(crate) list_box_label_w: Vec<f32>,
    pub(crate) next_popup_pos: Vec2,
    pub(crate) next_popup_pos_set: bool,

    // Slider / drag "type a value" mode and drag accumulation
    pub(crate) temp_input_id: Id,
    pub(crate) temp_input_first_frame: bool,
    pub(crate) temp_input_buf: String,
    pub(crate) drag_accum: f64,
    /// Component of a multi-field widget being drawn (`ColorMarkers`), or -1.
    pub(crate) color_marker_index: i32,
    /// Editor state of the focused text field.
    pub(crate) text_edit: crate::widgets::input_text::TextEditState,
    /// Where the platform should show the IME window.
    pub(crate) ime_pos: Vec2,

    // Subsystems (allocated lazily, owned here => no global state)
    pub(crate) anim: Option<Box<crate::anim::easing::AnimState>>,
    /// The `anim::` substrate (`crate::anim::motion`).
    pub(crate) motion: Option<Box<crate::anim::motion::MotionState>>,
    /// The audio mixer, shared with audio threads (`crate::audio`).
    pub(crate) audio: std::sync::Arc<crate::audio::AudioState>,
    /// Enhancement Suite module state (`crate::core::enhance`).
    pub(crate) enhancements: Option<Box<crate::core::enhance::EnhancementState>>,
    /// Effects state: ripples, opacity / transform groups, clip shapes, blur hook.
    pub(crate) effects: Option<Box<crate::effects::EffectsState>>,
    pub(crate) tables: Option<Box<crate::tables::TableContext>>,
    /// List clipper: index of the next table row.
    pub(crate) table_row_override: i32,
    pub(crate) user_state_storage: Option<StateStorage>,
    /// Themes, token engine, style sheets and the theme editor.
    pub(crate) theme: crate::style::ThemeState,

    // Tab bars
    pub(crate) tab_bars: HashMap<u64, crate::widgets::tabs::TabBarState>,
    pub(crate) tab_bar_stack: Vec<Id>,
    pub(crate) tab_item_pushed_id: Vec<bool>,

    // Drag and drop payload
    pub(crate) drag_drop_payload_type: String,
    pub(crate) drag_drop_payload_data: Vec<u8>,
    pub(crate) drag_drop_target_rect: Rect,
    pub(crate) drag_drop_tooltip_open: bool,
    pub(crate) drag_drop_delivered_payload: Vec<u8>,
    /// A target asked to hide the preview (ACCEPT_NO_PREVIEW_TOOLTIP).
    pub(crate) drag_drop_no_tooltip_frame: u64,
    pub(crate) drag_drop_hold_time: f32,

    // Multi-select
    pub(crate) multi_select_io: crate::core::multi_select::MultiSelectIO,
    pub(crate) multi_select_active: bool,
    pub(crate) next_item_selection_user_data: i64,
    pub(crate) multi_select_range_src: i64,
    pub(crate) multi_select_flags: crate::core::multi_select::MultiSelectFlags,
    pub(crate) multi_select_any_hovered: bool,
    pub(crate) multi_select_press_idx: i64,
    pub(crate) multi_select_press_selected: bool,
    pub(crate) multi_select_scope_min: Vec2,
    pub(crate) box_select_active: bool,
    pub(crate) box_select_ctrl: bool,
    pub(crate) box_select_window: Option<WinIdx>,
    pub(crate) box_select_start: Vec2,
    pub(crate) box_select_rect: Rect,
    /// NAV_WRAP_X asked for by the last multi-select.
    pub(crate) nav_wrap_x_until: u64,
    pub(crate) item_toggled_selection_frame: u64,
    pub(crate) item_toggled_selection_id: Id,

    // Navigation state
    pub(crate) nav_items: Vec<crate::nav::NavItem>,
    pub(crate) nav_focused_rect: Rect,
    pub(crate) nav_focus_ring_anim: f32,
    pub(crate) nav_moved_this_frame: bool,
    /// Escape cleared the focus: no auto-focus until a navigation key.
    pub(crate) nav_focus_dropped: bool,

    // State storage
    pub(crate) state_storage: StateStorage,

    // Group stack
    pub(crate) group_stack: Vec<GroupData>,
    /// Open begin_card() scopes.
    pub(crate) card_stack: Vec<crate::widgets::extras::CardFrame>,

    // Drag & drop (the module is not ported yet; the frame logic is)
    pub(crate) drag_drop_active: bool,
    pub(crate) drag_drop_accepted: bool,
    pub(crate) drag_drop_source_id: Id,
    pub(crate) drag_drop_frame: u64,
    pub(crate) drag_drop_source_flags: DragDropFlags,
    pub(crate) drag_drop_hold_id: Id,

    // Logging / capture
    pub(crate) log_active: bool,
    pub(crate) log_to_clipboard: bool,
    pub(crate) log_buffer: String,
    pub(crate) log_file_path: String,
    pub(crate) debug_log: DebugLog,

    // Disabled state
    pub(crate) disabled_count: i32,
    pub(crate) disabled_stack: Vec<bool>,
    pub(crate) want_text_input_this_frame: bool,

    // Clipboard (internal buffer; backends may install callbacks)
    pub(crate) clipboard_text: String,
    pub(crate) get_clipboard_fn: Option<Box<dyn FnMut() -> Option<String>>>,
    pub(crate) set_clipboard_fn: Option<TextFn>,
    pub(crate) open_url_fn: Option<TextFn>,

    // Settings
    pub(crate) pending_window_settings: HashMap<String, WindowSettings>,
}

impl Default for Context {
    fn default() -> Self { Context::new() }
}

/// Finite in both components.
#[inline]
fn finite2(v: Vec2) -> bool { v.x.is_finite() && v.y.is_finite() }

impl Context {
    /// A new context with the dark theme and the default font, its atlas built
    /// (so metrics are valid before the first frame).
    pub fn new() -> Context { Context::with_font_atlas(FontAtlas::new()) }

    /// A new context using `atlas` (fonts added and possibly built already).
    /// The Rust form of the C++ `create_context(shared_font_atlas)`: the atlas
    /// is moved in (take it back with [`Context::take_font_atlas`]).
    pub fn with_font_atlas(atlas: FontAtlas) -> Context {
        let mut ctx = Context {
            frame_count: 0,
            time: 0.0,
            delta_time: 1.0 / 60.0,
            fixed_delta_time: 0.0,
            frame_active: false,
            time_last: Instant::now(),
            display_size: Vec2::new(1280.0, 720.0),
            framebuffer_scale: Vec2::new(1.0, 1.0),
            input: InputState::default(),
            event_queue: Vec::new(),
            input_chars: Vec::new(),
            mouse_cursor: MouseCursor::Arrow,
            focus_request_offset: 0,
            focus_request_pending: false,
            want_capture_mouse: false,
            want_capture_keyboard: false,
            want_text_input: false,
            close_requested: false,
            next_window_refresh_when_idle: false,
            next_window_idle_interval: 0.0,
            next_window_idle_on_hover: true,
            next_window_idle_on_focus: true,
            next_child_border: false,
            next_child_flags: ChildFlags::NONE,
            debug_begin_calls: 0,
            debug_begin_calls_prev: 0,
            debug_begin_loop_index: 0,
            settings_hash: 0,
            next_want_capture_mouse: -1,
            next_want_capture_keyboard: -1,
            accepting_events: true,
            stack_leak_frames: 0,
            pending_high_surrogate: 0,
            config: Config::default(),
            want_set_mouse_pos: false,
            want_save_ini: false,
            ini_loaded: false,
            ini_dirty_timer: 0.0,
            framerate_dt: [0.0; 60],
            framerate_idx: 0,
            framerate_count: 0,
            framerate_sum: 0.0,
            metrics: Metrics::default(),
            mouse_stationary_timer: 0.0,
            hover_item_stationary: false,
            hover_delay_timer: 0.0,
            hover_delay_clear_timer: 0.0,
            style: Style::default(),
            style_selector_index: 0,
            color_edit_options: ColorEditFlags::NONE,
            color_picker_ref: [0.0, 0.0, 0.0, 1.0],
            mouse_source: 0,
            next_item_storage_id: Id::NONE,
            key_owner: [Id::NONE; KEY_COUNT],
            key_owner_frame: [0; KEY_COUNT],
            routes_cur: Vec::new(),
            routes_prev: Vec::new(),
            font_atlas: atlas,
            current_font_index: 0,
            font_stack: Vec::new(),
            font_size_stack: Vec::new(),
            windows: Vec::new(),
            free_window_slots: Vec::new(),
            window_order: Vec::new(),
            window_id_map: HashMap::new(),
            windows_z: Vec::new(),
            window_stack: Vec::new(),
            current_window: None,
            hovered_window: None,
            hovered_root: None,
            focused_window: None,
            focused_leaf: None,
            moving_window: None,
            wheel_window: None,
            id_stack: Vec::new(),
            focus_id: Id::NONE,
            item_state: ItemState::default(),
            next_item_open: false,
            next_item_open_set: false,
            next_item_open_cond: Cond::Always,
            log_auto_open_depth: -1,
            next_item_allow_overlap: false,
            nav_activate_id: Id::NONE,
            nav_enabled: false,
            nav_focused_id: Id::NONE,
            nav_focus_visible: false,
            tree_stack: Vec::new(),
            error_tooltip_text: String::new(),
            error_tooltip_until: 0.0,
            id_conflict_hovered: Id::NONE,
            id_conflict_hovered_count: 0,
            tree_appearing_cur: HashSet::new(),
            tree_appearing_prev: HashSet::new(),
            gamepad: GamepadState::default(),
            gamepad_dir_time: -1.0,
            gamepad_dir_prev: 0,
            columns: Columns::default(),
            next_window_pos: Vec2::ZERO,
            next_window_pos_pivot: Vec2::ZERO,
            next_window_size: Vec2::ZERO,
            next_window_pos_cond: Cond::Always,
            next_window_size_cond: Cond::Always,
            next_window_collapsed_cond: Cond::Always,
            next_window_pos_set: false,
            next_window_size_set: false,
            next_window_collapsed: false,
            next_window_collapsed_set: false,
            next_window_focus: false,
            next_window_bg_alpha: -1.0,
            next_window_bg_alpha_set: false,
            next_window_data: NextWindowData::default(),
            next_window_viewport_id: Id::NONE,
            next_window_viewport_set: false,
            next_window_class: WindowClass::default(),
            next_window_class_set: false,
            next_window_dock_id: Id::NONE,
            next_window_dock_cond: Cond::Always,
            next_window_dock_set: false,
            viewports_enabled: false,
            viewports: Vec::new(),
            platform_io: Default::default(),
            mouse_viewport_id: Id::NONE,
            dock: None,
            docking_with_shift: false,
            next_item_shortcut: Default::default(),
            next_item_shortcut_set: false,
            next_item_shortcut_flags: InputFlags::NONE,
            key_analog: [0.0; KEY_COUNT],
            key_native: [(0, 0); KEY_COUNT],
            mouse_released_time: [0.0; MOUSE_COUNT],
            mouse_release_reported: [false; MOUSE_COUNT],
            debug_item_picker_active: false,
            debug_item_picker_result: Id::NONE,
            debug_flash_color: None,
            debug_flash_timer: 0.0,
            debug_flash_backup: Color::default(),
            keyinput: Default::default(),
            bg_draw_list: DrawList::new(),
            fg_draw_list: DrawList::new(),
            draw_order: Vec::new(),
            draw_display_pos: Vec2::ZERO,
            draw_display_size: Vec2::ZERO,
            draw_framebuffer_scale: Vec2::new(1.0, 1.0),
            style_color_stack: Vec::new(),
            style_var_stack: Vec::new(),
            item_width_stack: Vec::new(),
            text_wrap_pos_stack: Vec::new(),
            item_flags_stack: Vec::new(),
            item_flags: ITEM_FLAGS_DEFAULT,
            frame_item_ids: HashMap::new(),
            id_conflict_count: 0,
            active_mouse_button: MouseButton::Left,
            button_repeat_stack: Vec::new(),
            open_popup_stack: Vec::new(),
            begin_popup_stack: Vec::new(),
            menu_bar_window: None,
            menu_bar_rect: Rect::default(),
            menu_bar_backup: MenuBarBackup::default(),
            main_menu_bar_height: 0.0,
            next_combo_max_items: 0,
            list_box_label_w: Vec::new(),
            next_popup_pos: Vec2::ZERO,
            next_popup_pos_set: false,
            temp_input_id: Id::NONE,
            temp_input_first_frame: false,
            temp_input_buf: String::new(),
            drag_accum: 0.0,
            color_marker_index: -1,
            text_edit: Default::default(),
            ime_pos: Vec2::ZERO,
            anim: None,
            motion: None,
            audio: Default::default(),
            enhancements: None,
            effects: None,
            tables: None,
            table_row_override: -1,
            user_state_storage: None,
            theme: crate::style::ThemeState::new(),
            tab_bars: HashMap::new(),
            tab_bar_stack: Vec::new(),
            tab_item_pushed_id: Vec::new(),
            drag_drop_payload_type: String::new(),
            drag_drop_payload_data: Vec::new(),
            drag_drop_target_rect: Rect::default(),
            drag_drop_tooltip_open: false,
            drag_drop_delivered_payload: Vec::new(),
            drag_drop_no_tooltip_frame: 0,
            drag_drop_hold_time: 0.0,
            multi_select_io: Default::default(),
            multi_select_active: false,
            next_item_selection_user_data: -1,
            multi_select_range_src: -1,
            multi_select_flags: crate::core::multi_select::MultiSelectFlags::NONE,
            multi_select_any_hovered: false,
            multi_select_press_idx: -1,
            multi_select_press_selected: false,
            multi_select_scope_min: Vec2::ZERO,
            box_select_active: false,
            box_select_ctrl: false,
            box_select_window: None,
            box_select_start: Vec2::ZERO,
            box_select_rect: Rect::default(),
            nav_wrap_x_until: 0,
            item_toggled_selection_frame: 0,
            item_toggled_selection_id: Id::NONE,
            nav_items: Vec::new(),
            nav_focused_rect: Rect::default(),
            nav_focus_ring_anim: 0.0,
            nav_moved_this_frame: false,
            nav_focus_dropped: false,
            state_storage: StateStorage::default(),
            group_stack: Vec::new(),
            card_stack: Vec::new(),
            drag_drop_active: false,
            drag_drop_accepted: false,
            drag_drop_source_id: Id::NONE,
            drag_drop_frame: 0,
            drag_drop_source_flags: DragDropFlags::NONE,
            drag_drop_hold_id: Id::NONE,
            log_active: false,
            log_to_clipboard: false,
            log_buffer: String::new(),
            log_file_path: String::new(),
            debug_log: DebugLog::default(),
            disabled_count: 0,
            disabled_stack: Vec::new(),
            want_text_input_this_frame: false,
            clipboard_text: String::new(),
            get_clipboard_fn: None,
            set_clipboard_fn: None,
            open_url_fn: None,
            pending_window_settings: HashMap::new(),
        };
        ctx.style.set_dark_theme();
        if ctx.font_atlas.font_count() == 0 { ctx.font_atlas.add_default_font(14.0); }
        if ctx.font_atlas.is_built() || ctx.font_atlas.build().is_ok() {
            ctx.style.font_size = ctx.font_atlas.get_line_height(0);
        }
        ctx.style.update_derived();
        ctx
    }

    /// Takes the font atlas out (leaving an empty one that builds the default font).
    pub fn take_font_atlas(&mut self) -> FontAtlas { core::mem::take(&mut self.font_atlas) }

    // -----------------------------------------------------------------------
    // Window arena
    // -----------------------------------------------------------------------

    #[inline]
    pub(crate) fn win(&self, i: WinIdx) -> &Window {
        self.windows[i.get()].as_deref().expect("stale window index")
    }
    #[inline]
    pub(crate) fn win_mut(&mut self, i: WinIdx) -> &mut Window {
        self.windows[i.get()].as_deref_mut().expect("stale window index")
    }
    /// The draw list of a target.
    pub(crate) fn dl(&mut self, t: DrawTarget) -> &mut DrawList {
        match t {
            DrawTarget::Background => &mut self.bg_draw_list,
            DrawTarget::Foreground => &mut self.fg_draw_list,
            DrawTarget::Window(i) => &mut self.windows[i.get()].as_deref_mut().expect("stale window index").draw_list,
            DrawTarget::ViewportBackground(id) => self.get_background_draw_list_for(Some(id)),
            DrawTarget::ViewportForeground(id) => self.get_foreground_draw_list_for(Some(id)),
        }
    }
    /// Draws text into a target with the current font.
    pub(crate) fn dl_text(&mut self, t: DrawTarget, pos: Vec2, col: Color, text: &[u8], wrap_width: f32) {
        if matches!(t, DrawTarget::ViewportBackground(_) | DrawTarget::ViewportForeground(_)) {
            let _ = self.dl(t); // creates the list on first use
        }
        let font = self.current_font_index;
        let atlas = &self.font_atlas;
        let dl = match t {
            DrawTarget::Background => &mut self.bg_draw_list,
            DrawTarget::Foreground => &mut self.fg_draw_list,
            DrawTarget::Window(i) => &mut self.windows[i.get()].as_deref_mut().expect("stale window index").draw_list,
            DrawTarget::ViewportBackground(id) | DrawTarget::ViewportForeground(id) => {
                let fg = matches!(t, DrawTarget::ViewportForeground(_));
                match self.viewports.iter_mut().find(|v| v.id == id).and_then(|v| if fg { v.fg_list.as_deref_mut() } else { v.bg_list.as_deref_mut() }) {
                    Some(l) => l,
                    None => if fg { &mut self.fg_draw_list } else { &mut self.bg_draw_list },
                }
            }
        };
        dl.add_text_font(atlas, font, pos, col, text, wrap_width);
    }

    // -----------------------------------------------------------------------
    // Event feeding
    // -----------------------------------------------------------------------

    fn event_is_sane(ev: &Event) -> bool {
        match ev.kind {
            EventType::KeyDown | EventType::KeyUp => ev.key.index() < KEY_COUNT,
            EventType::TextInput => ev.codepoint != 0 && ev.codepoint <= 0x10FFFF && !(0xD800..=0xDFFF).contains(&ev.codepoint),
            EventType::MouseMove | EventType::TouchDown | EventType::TouchUp | EventType::TouchMove => finite2(ev.pos),
            EventType::MouseDown | EventType::MouseUp => ev.button.index() < MOUSE_COUNT && finite2(ev.pos),
            EventType::MouseWheel | EventType::WindowResize => finite2(ev.delta),
            EventType::GamepadButtonDown | EventType::GamepadButtonUp => ev.pad_button.is_some(),
            EventType::GamepadAxis => ev.pad_axis.is_some() && ev.value.is_finite(),
            _ => true,
        }
    }

    fn enforce_queue_capacity(&mut self) {
        let q = &mut self.event_queue;
        if q.len() < EVENT_QUEUE_CAPACITY { return; }
        let mut out = 0usize;
        for i in 0..q.len() {
            let mv = q[i].kind == EventType::MouseMove;
            if mv && i + 1 < q.len() && q[i + 1].kind == EventType::MouseMove { continue; }
            q[out] = q[i];
            out += 1;
        }
        q.truncate(out);
        if q.len() >= EVENT_QUEUE_CAPACITY {
            let drop = q.len() - EVENT_QUEUE_CAPACITY / 2;
            q.drain(..drop);
            self.debug_log(format!("input: event queue overflow, dropped {drop} events"));
        }
    }

    /// Queues one event (validated; ignored while not accepting events).
    pub fn feed_event(&mut self, ev: Event) {
        if !Self::event_is_sane(&ev) || !self.accepting_events { return; }
        self.enforce_queue_capacity();
        self.event_queue.push(ev);
    }
    /// Queues a batch of events.
    pub fn feed_events(&mut self, events: &[Event]) { for e in events { self.feed_event(*e); } }
    pub fn add_mouse_pos_event(&mut self, x: f32, y: f32) { self.feed_event(Event::make_mouse_move(x, y)); }
    pub fn add_mouse_button_event(&mut self, b: MouseButton, down: bool) { self.feed_event(Event::make_mouse_button(b, down)); }
    pub fn add_mouse_wheel_event(&mut self, wx: f32, wy: f32) { self.feed_event(Event::make_mouse_wheel(wx, wy)); }
    pub fn add_key_event(&mut self, key: Key, down: bool) { self.feed_event(Event::make_key(key, down, ModFlags::NONE)); }
    pub fn add_input_character(&mut self, cp: u32) { if cp != 0 { self.feed_event(Event::make_char(cp)); } }
    pub fn add_focus_event(&mut self, focused: bool) { self.feed_event(Event::make_focus(focused)); }
    /// Marks the mouse as outside every window.
    pub fn add_mouse_pos_invalid_event(&mut self) { self.feed_event(Event::make_mouse_move(INVALID_POS, INVALID_POS)); }
    pub fn add_gamepad_button_event(&mut self, b: GamepadButton, down: bool) { self.feed_event(Event::make_gamepad_button(b, down)); }
    pub fn add_gamepad_axis_event(&mut self, a: GamepadAxis, v: f32) { self.feed_event(Event::make_gamepad_axis(a, v)); }
    /// `add_gamepad_connection_event` with the default arguments.
    ///
    /// Uses `index = 0`; [`add_gamepad_connection_event_with`](Self::add_gamepad_connection_event_with) takes every argument.
    pub fn add_gamepad_connection_event(&mut self, connected: bool) { self.add_gamepad_connection_event_with(connected, 0) }
    /// [`add_gamepad_connection_event`](Self::add_gamepad_connection_event) with every argument.
    pub fn add_gamepad_connection_event_with(&mut self, connected: bool, index: i32) { self.feed_event(Event::make_gamepad_connected(connected, index)); }

    /// UTF-16 code unit (Win32 `WM_CHAR`): pairs are combined, lone surrogates dropped.
    pub fn add_input_character_utf16(&mut self, unit: u16) {
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high_surrogate = unit;
            return;
        }
        let mut cp = unit as u32;
        if (0xDC00..=0xDFFF).contains(&unit) {
            if self.pending_high_surrogate == 0 { return; }
            cp = 0x10000 + ((self.pending_high_surrogate as u32 - 0xD800) << 10) + (unit as u32 - 0xDC00);
        }
        self.pending_high_surrogate = 0;
        self.add_input_character(cp);
    }

    /// Every character of a UTF-8 string (invalid bytes skipped).
    pub fn add_input_characters_utf8(&mut self, utf8: &str) {
        for c in utf8.chars() { self.add_input_character(c as u32); }
    }

    /// Drops every queued event.
    pub fn clear_events_queue(&mut self) { self.event_queue.clear(); }

    /// Releases every key (no stuck keys after an OS dialog).
    pub fn clear_input_keys(&mut self) {
        self.input.keys_down.reset();
        for d in &mut self.input.key_down_duration { *d = -1.0; }
        self.input.mod_flags = ModFlags::NONE;
        self.event_queue.retain(|e| !matches!(e.kind, EventType::KeyDown | EventType::KeyUp | EventType::TextInput));
        self.input_chars.clear();
    }

    /// Releases every mouse button.
    pub fn clear_input_mouse(&mut self) {
        self.input.mouse_down.reset();
        self.event_queue.retain(|e| !matches!(e.kind, EventType::MouseDown | EventType::MouseUp | EventType::MouseWheel));
    }

    /// While false, fed events are ignored.
    pub fn set_app_accepting_events(&mut self, accepting: bool) { self.accepting_events = accepting; }
    pub fn is_app_focused(&self) -> bool { self.input.has_focus }
    pub fn set_next_frame_want_capture_mouse(&mut self, want: bool) { self.next_want_capture_mouse = want as i8; }
    pub fn set_next_frame_want_capture_keyboard(&mut self, want: bool) { self.next_want_capture_keyboard = want as i8; }

    /// Display size in pixels (NaN/Inf ignored, clamped to 0..65536).
    pub fn set_display_size(&mut self, size: Vec2) {
        if !finite2(size) { return; }
        self.display_size = Vec2::new(clampf(size.x, 0.0, 65536.0), clampf(size.y, 0.0, 65536.0));
    }
    pub fn display_size(&self) -> Vec2 { self.display_size }
    /// Framebuffer pixels per display unit (2 on Retina).
    pub fn set_framebuffer_scale(&mut self, scale: Vec2) {
        if !(finite2(scale) && scale.x > 0.0 && scale.y > 0.0) { return; }
        self.framebuffer_scale = Vec2::new(minf(scale.x, 16.0), minf(scale.y, 16.0));
    }
    pub fn framebuffer_scale(&self) -> Vec2 { self.framebuffer_scale }
    /// > 0: every frame advances time by exactly `dt` (tests, replays).
    pub fn set_fixed_delta_time(&mut self, dt: f32) {
        self.fixed_delta_time = if dt.is_finite() { clampf(dt, 0.0, 1.0) } else { 0.0 };
    }
    pub fn want_capture_mouse(&self) -> bool { self.want_capture_mouse }
    pub fn want_capture_keyboard(&self) -> bool { self.want_capture_keyboard }
    pub fn want_text_input(&self) -> bool { self.want_text_input }
    /// Asks the application to close, as its window's close button does
    /// (`if ui.menu_item("Quit") { ui.close_app(); }`). The runner of
    /// `vangui::run` stops after this frame; a program with its own
    /// loop reads [`Context::close_requested`]. Rust addition.
    pub fn close_app(&mut self) { self.close_requested = true; }
    /// True once [`Context::close_app`] was called (until
    /// [`Context::cancel_close`]). Rust addition.
    pub fn close_requested(&self) -> bool { self.close_requested }
    /// Withdraws a [`Context::close_app`] request ("Save changes?" answered
    /// with Cancel). Rust addition.
    pub fn cancel_close(&mut self) { self.close_requested = false; }

    // -----------------------------------------------------------------------
    // Input processing (trickling: a key or button that changes twice in one
    // frame keeps the second change for the next frame)
    // -----------------------------------------------------------------------

    fn update_modifiers(input: &mut InputState) {
        let mut m = ModFlags::NONE;
        if input.is_key_down(Key::LeftShift) || input.is_key_down(Key::RightShift) { m |= ModFlags::SHIFT; }
        if input.is_key_down(Key::LeftControl) || input.is_key_down(Key::RightControl) { m |= ModFlags::CTRL; }
        if input.is_key_down(Key::LeftAlt) || input.is_key_down(Key::RightAlt) { m |= ModFlags::ALT; }
        if input.is_key_down(Key::LeftSuper) || input.is_key_down(Key::RightSuper) { m |= ModFlags::SUPER; }
        input.mod_flags = m;
    }

    fn process_events(&mut self) {
        let mut mouse_changed = SmallBits::new();
        let mut key_changed = KeyBits::new();
        let mut pad_changed = SmallBits::new();
        let mut explicit_mods = ModFlags::NONE;
        let mut have_explicit_mods = false;
        let no_mouse = self.config.flags.has(ConfigFlags::NO_MOUSE);
        let no_keyboard = self.config.flags.has(ConfigFlags::NO_KEYBOARD);
        let trickle = self.config.input_trickle_event_queue;

        let mut consumed = 0usize;
        while consumed < self.event_queue.len() {
            let ev = self.event_queue[consumed];
            let mut stop = false;
            let input = &mut self.input;
            match ev.kind {
                EventType::KeyDown | EventType::KeyUp => {
                    let k = ev.key.index();
                    if !(k == 0 || k >= KEY_COUNT || no_keyboard) {
                        let down = ev.kind == EventType::KeyDown;
                        if trickle && key_changed.get(k) && input.keys_down.get(k) != down {
                            stop = true;
                        } else {
                            if input.keys_down.get(k) != down {
                                key_changed.set(k, true);
                                if down { input.keys_pressed.set(k, true) } else { input.keys_released.set(k, true) }
                            }
                            input.keys_down.set(k, down);
                            if ev.mods != ModFlags::NONE {
                                explicit_mods = ev.mods;
                                have_explicit_mods = true;
                            }
                        }
                    }
                }
                EventType::TextInput => {
                    if self.input_chars.len() >= 4096 {
                        stop = true;
                    } else if !no_keyboard && ev.codepoint != 0 && ev.codepoint <= 0x10FFFF {
                        self.input_chars.push(ev.codepoint);
                    }
                }
                EventType::MouseMove => {
                    if !no_mouse { input.mouse_pos = ev.pos; }
                }
                EventType::MouseDown | EventType::MouseUp => {
                    let b = ev.button.index();
                    if !(b >= MOUSE_COUNT || no_mouse) {
                        let down = ev.kind == EventType::MouseDown;
                        if trickle && mouse_changed.get(b) && input.mouse_down.get(b) != down {
                            stop = true;
                        } else {
                            if ev.pos.x > -1e38 { input.mouse_pos = ev.pos; }
                            if input.mouse_down.get(b) != down { mouse_changed.set(b, true); }
                            input.mouse_down.set(b, down);
                        }
                    }
                }
                EventType::MouseWheel => {
                    if !no_mouse {
                        input.scroll_delta += ev.delta;
                        input.scroll_delta.x = clampf(input.scroll_delta.x, -1000.0, 1000.0);
                        input.scroll_delta.y = clampf(input.scroll_delta.y, -1000.0, 1000.0);
                    }
                }
                EventType::FocusGained => input.has_focus = true,
                EventType::FocusLost => {
                    input.has_focus = false;
                    if !self.config.debug_ignore_focus_loss {
                        input.keys_down.reset();
                        input.mouse_down.reset();
                        for t in &mut input.touches {
                            t.down = false;
                            t.finger = -1;
                        }
                        input.touch_count = 0;
                        input.pinch_last_distance = 0.0;
                        input.pinch_scale = 1.0;
                    }
                }
                EventType::WindowResize => {
                    if ev.delta.x > 0.0 && ev.delta.y > 0.0 {
                        self.display_size = Vec2::new(minf(ev.delta.x, 65536.0), minf(ev.delta.y, 65536.0));
                    }
                }
                EventType::TouchDown => {
                    if !no_mouse {
                        let mut slot: i32 = -1;
                        for (i, t) in input.touches.iter().enumerate() {
                            if t.down && t.finger == ev.finger {
                                slot = i as i32;
                                break;
                            }
                        }
                        if slot >= 0 {
                            input.touches[slot as usize].pos = ev.pos;
                        } else {
                            slot = input.touches.iter().position(|t| !t.down).map_or(-1, |p| p as i32);
                            if slot >= 0 {
                                if input.touch_count == 0 && mouse_changed.get(0) && !input.mouse_down.get(0) {
                                    stop = true;
                                } else {
                                    input.touches[slot as usize] = TouchPoint { pos: ev.pos, finger: ev.finger, down: true };
                                    input.touch_count += 1;
                                    if input.touch_count == 1 {
                                        input.mouse_pos = ev.pos;
                                        if !input.mouse_down.get(0) { mouse_changed.set(0, true); }
                                        input.mouse_down.set(0, true);
                                    }
                                }
                            }
                        }
                    }
                }
                EventType::TouchUp => {
                    for i in 0..TOUCH_COUNT {
                        if !input.touches[i].down || input.touches[i].finger != ev.finger { continue; }
                        if input.touch_count == 1 && mouse_changed.get(0) && input.mouse_down.get(0) {
                            stop = true;
                            break;
                        }
                        input.touches[i].down = false;
                        input.touches[i].finger = -1;
                        input.touches[i].pos = ev.pos;
                        if input.touch_count > 0 { input.touch_count -= 1; }
                        if input.touch_count == 0 {
                            if input.mouse_down.get(0) { mouse_changed.set(0, true); }
                            input.mouse_down.set(0, false);
                            input.mouse_pos = ev.pos;
                        }
                        break;
                    }
                }
                EventType::TouchMove => {
                    for i in 0..TOUCH_COUNT {
                        if !input.touches[i].down || input.touches[i].finger != ev.finger { continue; }
                        input.touches[i].pos = ev.pos;
                        if input.touch_count == 1 || i == 0 { input.mouse_pos = ev.pos; }
                        break;
                    }
                }
                EventType::GamepadConnected => self.gamepad_connect_with(ev.finger),
                EventType::GamepadDisconnected => self.gamepad_disconnect(),
                EventType::GamepadButtonDown | EventType::GamepadButtonUp => {
                    if let Some(pb) = ev.pad_button {
                        let b = pb.index();
                        let down = ev.kind == EventType::GamepadButtonDown;
                        if pad_changed.get(b) && self.gamepad.down.get(b) != down {
                            stop = true;
                        } else {
                            if self.gamepad.down.get(b) != down { pad_changed.set(b, true); }
                            self.gamepad_set_button(pb, down);
                        }
                    }
                }
                EventType::GamepadAxis => {
                    if let Some(a) = ev.pad_axis { self.gamepad_set_axis(a, ev.value); }
                }
                _ => {}
            }
            if stop { break; }
            consumed += 1;
        }
        self.event_queue.drain(..consumed);
        let input = &mut self.input;
        if no_mouse {
            input.mouse_pos = Vec2::new(INVALID_POS, INVALID_POS);
            input.mouse_down.reset();
            input.scroll_delta = Vec2::ZERO;
        }
        if no_keyboard {
            input.keys_down.reset();
            input.keys_pressed.reset();
            self.input_chars.clear();
        }
        Self::update_modifiers(input);
        if have_explicit_mods { input.mod_flags |= explicit_mods; }
        if self.config.mac_osx_behaviors {
            let c = input.mod_flags.has(ModFlags::CTRL);
            let s = input.mod_flags.has(ModFlags::SUPER);
            input.mod_flags = input.mod_flags.without(ModFlags::CTRL | ModFlags::SUPER)
                | if s { ModFlags::CTRL } else { ModFlags::NONE }
                | if c { ModFlags::SUPER } else { ModFlags::NONE };
        }
    }

    fn update_mouse_state(&mut self) {
        let dt = self.delta_time;
        let time = self.time;
        let dc_time = if self.config.mouse_double_click_time.is_finite() { clampf(self.config.mouse_double_click_time, 0.0, 10.0) } else { 0.30 };
        let dc_dist = if self.config.mouse_double_click_max_dist.is_finite() { clampf(self.config.mouse_double_click_max_dist, 0.0, 4096.0) } else { 6.0 };
        let input = &mut self.input;
        let valid_now = input.mouse_pos.x > -1e38;
        let valid_prev = input.mouse_pos_prev.x > -1e38;
        input.mouse_delta = if valid_now && valid_prev { input.mouse_pos - input.mouse_pos_prev } else { Vec2::ZERO };
        self.mouse_stationary_timer = if input.mouse_delta.x == 0.0 && input.mouse_delta.y == 0.0 { self.mouse_stationary_timer + dt } else { 0.0 };
        for b in 0..MOUSE_COUNT {
            let down = input.mouse_down.get(b);
            let prev_dur = input.mouse_down_duration[b];
            input.mouse_clicked.set(b, down && prev_dur < 0.0);
            input.mouse_released.set(b, !down && prev_dur >= 0.0);
            input.mouse_double_clicked.set(b, false);
            input.mouse_down_duration[b] = if down { if prev_dur < 0.0 { 0.0 } else { prev_dur + dt } } else { -1.0 };
            if input.mouse_clicked.get(b) {
                let d = input.mouse_pos - input.mouse_clicked_pos[b];
                let close = length_sq(d) < dc_dist * dc_dist;
                if time - input.mouse_clicked_time[b] < dc_time as f64 && close {
                    input.mouse_double_clicked.set(b, true);
                    input.mouse_clicked_count[b] += 1;
                    input.mouse_clicked_time[b] = -1e9;
                } else {
                    input.mouse_clicked_count[b] = 1;
                    input.mouse_clicked_time[b] = time;
                }
                input.mouse_clicked_pos[b] = input.mouse_pos;
            }
        }
        for k in 0..KEY_COUNT {
            input.key_down_duration[k] = if input.keys_down.get(k) {
                if input.keys_down_prev.get(k) { input.key_down_duration[k] + dt } else { 0.0 }
            } else {
                -1.0
            };
        }
    }

    // -----------------------------------------------------------------------
    // Hovered window resolution (last frame's rects, top-most first)
    // -----------------------------------------------------------------------

    fn find_hovered_in(&self, win: WinIdx, mp: Vec2) -> WinIdx {
        let w = self.win(win);
        for &c in w.children_this_frame.iter().rev() {
            let cw = self.win(c);
            if !cw.was_active || cw.hidden_frames > 0 { continue; }
            if cw.kind != WindowKind::Child { continue; }
            if cw.flags.contains(WindowFlags::NO_MOUSE_INPUTS) { continue; }
            if cw.outer_rect.intersect(w.inner_rect).contains(mp) {
                return self.find_hovered_in(c, mp);
            }
        }
        win
    }

    fn update_hovered_window(&mut self) {
        self.hovered_window = None;
        self.hovered_root = None;
        self.wheel_window = None;
        let mp = self.input.mouse_pos;
        if mp.x <= -1e38 { return; }
        let modal = self.get_top_most_modal();
        for &wi in self.windows_z.iter().rev() {
            let w = self.win(wi);
            if !w.was_active || w.hidden_frames > 0 || w.dock_hidden { continue; }
            if w.kind == WindowKind::Tooltip { continue; }
            if w.flags.contains(WindowFlags::NO_MOUSE_INPUTS) { continue; }
            if !w.outer_rect.contains(mp) { continue; }
            self.hovered_root = Some(wi);
            self.hovered_window = Some(self.find_hovered_in(wi, mp));
            break;
        }
        self.wheel_window = self.hovered_window;
        while let Some(ww) = self.wheel_window {
            let w = self.win(ww);
            if w.kind != WindowKind::Child { break; }
            let Some(parent) = w.parent else { break };
            let no_wheel = w.flags.contains(WindowFlags::NO_SCROLL_WITH_MOUSE);
            if no_wheel && w.flags.contains(WindowFlags::NO_SCROLLBAR) { break; }
            if !no_wheel && (w.scroll_max.y > 0.0 || w.scroll_max.x > 0.0) { break; }
            self.wheel_window = Some(parent);
        }
        if let Some(ww) = self.wheel_window {
            if self.win(ww).flags.contains(WindowFlags::NO_SCROLL_WITH_MOUSE) { self.wheel_window = None; }
        }
        if let (Some(modal), Some(root)) = (modal, self.hovered_root) {
            let pos_of = |w: WinIdx| self.windows_z.iter().position(|&z| z == w).unwrap_or(self.windows_z.len());
            if pos_of(root) < pos_of(modal) {
                self.hovered_root = None;
                self.hovered_window = None;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Frame lifecycle
    // -----------------------------------------------------------------------

    /// Starts a frame: time, fonts, input, hover / focus, per-frame resets,
    /// and the implicit "Debug##Default" window that catches stray widgets.
    pub fn new_frame(&mut self) {
        debug_assert!(!self.frame_active, "new_frame() called twice without render()/end_frame().");
        if self.frame_active { self.end_frame(); }
        self.gc_stale_windows();
        self.compact_idle_windows();

        // --- Time ---
        let now = Instant::now();
        if self.fixed_delta_time > 0.0 {
            self.delta_time = self.fixed_delta_time;
        } else {
            let dt = now.duration_since(self.time_last).as_secs_f64();
            self.delta_time = dt.clamp(1e-5, 0.25) as f32;
        }
        self.time_last = now;
        self.time += self.delta_time as f64;
        self.frame_count += 1;
        {
            let slot = self.framerate_dt[self.framerate_idx];
            self.framerate_sum += self.delta_time - slot;
            self.framerate_dt[self.framerate_idx] = self.delta_time;
            self.framerate_idx = (self.framerate_idx + 1) % self.framerate_dt.len();
            self.framerate_count = (self.framerate_count + 1).min(self.framerate_dt.len());
        }
        self.want_set_mouse_pos = false;
        if !self.ini_loaded && !self.config.ini_filename.is_empty() {
            self.ini_loaded = true;
            let path = self.config.ini_filename.clone();
            let _ = self.load_ini_settings_from_disk(&path);
        }
        self.debug_begin_calls_prev = self.debug_begin_calls;
        self.debug_begin_calls = 0;
        self.debug_begin_loop_index = self.debug_begin_loop_index.wrapping_add(1);

        // --- Fonts ---
        if !self.font_atlas.is_built() { let _ = self.font_atlas.build(); }
        {
            let nfonts = self.font_atlas.font_count();
            if self.current_font_index >= nfonts { self.current_font_index = 0; }
            for f in &mut self.font_stack {
                if *f >= nfonts { *f = 0; }
            }
        }
        self.current_window = None;
        // dpi_scale_fonts: text follows the DPI of the main viewport's monitor.
        if self.config.dpi_scale_fonts {
            let d = self.main_viewport_mut().dpi_scale;
            if d > 0.1 && d < 16.0 { self.style.font_scale_dpi = d; }
        }
        self.update_text_scale();

        // --- Input ---
        self.input.keys_down_prev = self.input.keys_down;
        self.input.keys_pressed.reset();
        self.input.keys_released.reset();
        self.input.scroll_delta = Vec2::ZERO;
        self.input.mouse_pos_prev = self.input.mouse_pos;
        self.input_chars.clear();
        self.process_events();
        self.viewports_new_frame(); // OS moved/resized/closed secondary windows
        self.update_mouse_state();
        self.update_gamepad_state();
        self.keyinput_new_frame();

        // --- Active item liveness ---
        let is = &mut self.item_state;
        if is.active_id != Id::NONE && is.active_id_alive != is.active_id && !is.active_id_just_activated {
            self.clear_active_id();
        }
        let dt = self.delta_time;
        let is = &mut self.item_state;
        is.active_id_alive = Id::NONE;
        is.active_id_just_activated = false;
        is.active_id_prev = is.active_id;
        if is.hovered_id != Id::NONE && is.hovered_id == is.hovered_id_prev {
            is.hovered_id_timer += dt;
        } else {
            is.hovered_id_timer = 0.0;
            self.hover_item_stationary = false;
        }
        let is = &mut self.item_state;
        if is.hovered_id != Id::NONE {
            if self.mouse_stationary_timer >= self.style.hover_stationary_delay { self.hover_item_stationary = true; }
            self.hover_delay_timer += dt;
            self.hover_delay_clear_timer = 0.0;
        } else {
            self.hover_delay_clear_timer += dt;
            if self.hover_delay_clear_timer >= maxf(0.25, dt * 2.0) { self.hover_delay_timer = 0.0; }
        }
        let is = &mut self.item_state;
        is.hovered_id_prev = is.hovered_id;
        is.hovered_id = Id::NONE;
        is.last_item_id = Id::NONE;
        self.frame_item_ids.clear();
        core::mem::swap(&mut self.routes_prev, &mut self.routes_cur);
        self.routes_cur.clear();
        self.tree_stack.clear();
        core::mem::swap(&mut self.tree_appearing_prev, &mut self.tree_appearing_cur);
        self.tree_appearing_cur.clear();
        self.id_conflict_count = 0;
        self.item_state.last_item_rect = Rect::default();

        // --- Windows: last-frame activity, hover, click-to-focus ---
        for &wi in &self.window_order {
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            w.was_active = w.active;
            w.active = false;
            if w.hidden_frames > 0 && !w.was_active { w.hidden_frames = 0; }
        }
        self.update_hovered_window();

        if self.input.is_mouse_clicked(MouseButton::Left) || self.input.is_mouse_clicked(MouseButton::Right) {
            if !self.open_popup_stack.is_empty() {
                let mut keep = 0usize;
                if let Some(hr) = self.hovered_root {
                    for (i, p) in self.open_popup_stack.iter().enumerate() {
                        if p.window == Some(hr) { keep = i + 1; }
                    }
                }
                let top_modal = self.open_popup_stack.last().is_some_and(|p| p.modal);
                if keep < self.open_popup_stack.len() && !(top_modal && keep == 0 && self.hovered_root.is_none()) {
                    let first_modal = self.open_popup_stack[keep..].iter().position(|p| p.modal).map_or(self.open_popup_stack.len(), |p| p + keep);
                    if first_modal == self.open_popup_stack.len() { self.close_popups_over(keep); }
                }
            }
            if self.input.is_mouse_clicked(MouseButton::Left) {
                if let Some(hr) = self.hovered_root {
                    self.focus_window(Some(hr));
                    self.focused_leaf = self.hovered_window;
                } else if self.item_state.active_id == Id::NONE {
                    self.focused_window = None;
                    self.focused_leaf = None;
                }
            }
        }
        if self.config.font_allow_user_scaling && self.input.key_ctrl() && self.input.scroll_delta.y != 0.0 {
            if let Some(r) = self.hovered_root {
                let d = self.input.scroll_delta.y;
                let w = self.win_mut(r);
                w.font_scale = clampf(w.font_scale + d * 0.10, 0.50, 2.50);
                self.input.scroll_delta = Vec2::ZERO;
            }
        }
        if self.input.is_mouse_clicked(MouseButton::Left) && self.hovered_root.is_none() { self.focus_id = Id::NONE; }

        // --- Per-frame state reset ---
        self.current_window = None;
        self.window_stack.clear();
        self.begin_popup_stack.clear();
        self.mouse_cursor = MouseCursor::Arrow;
        self.id_stack.clear();
        self.group_stack.clear();
        self.columns = Columns::default();
        self.drag_drop_accepted = false;
        let extern_src = self.drag_drop_source_flags.contains(DragDropFlags::SOURCE_EXTERN);
        if self.drag_drop_active && !extern_src && !self.input.is_mouse_down(MouseButton::Left)
            && !self.input.is_mouse_released(MouseButton::Left)
        {
            self.drag_drop_active = false;
            self.drag_drop_source_id = Id::NONE;
        }
        if self.drag_drop_active
            && (extern_src || self.drag_drop_source_flags.contains(DragDropFlags::SOURCE_AUTO_EXPIRE_PAYLOAD))
            && self.drag_drop_frame + 1 < self.frame_count
        {
            self.drag_drop_active = false;
            self.drag_drop_source_id = Id::NONE;
        }
        if !self.drag_drop_active {
            self.drag_drop_hold_id = Id::NONE;
            self.drag_drop_source_flags = DragDropFlags::NONE;
        }
        for &wi in &self.window_order {
            self.windows[wi.get()].as_deref_mut().expect("stale window index").children_this_frame.clear();
        }

        // --- Draw lists ---
        let atlas_tex = self.font_atlas.tex_id();
        let white_uv = self.font_atlas.white_pixel_uv();
        let display = self.display_size;
        for dl in [&mut self.bg_draw_list, &mut self.fg_draw_list] {
            dl.reset_for_new_frame();
            dl.set_default_texture(atlas_tex, white_uv);
            latch_draw_list_flags(dl, &self.style);
            dl.push_clip_rect_with(Rect::new(Vec2::ZERO, display), false);
        }

        self.nav_new_frame();
        self.anim_new_frame();
        self.motion_new_frame(); // anim:: substrate
        self.audio_update(); // reclaim finished voices on the UI thread
        self.enhancements_new_frame();
        self.dock_new_frame();

        self.frame_active = true;
        self.dock_begin_floating_hosts(); // floating dock nodes own their host windows

        // An implicit "Debug" window catches widgets emitted outside begin()/end().
        self.set_next_window_size(Vec2::new(400.0, 400.0));
        let _ = self.begin_window_ex("Debug##Default", None, WindowFlags::NO_FOCUS_ON_APPEARING, WindowKind::Regular);
    }

    /// Per-frame upkeep of the optional subsystems (C++ `enhancements_new_frame`):
    /// theme transitions and theme / style-sheet scopes.
    pub(crate) fn enhancements_new_frame(&mut self) {
        self.theme_engine_new_frame();
        self.enhancements_modules_new_frame();
    }

    /// Restores every per-frame stack to empty (push without pop is reported and repaired).
    fn unwind_frame_stacks(&mut self) {
        let mut leaked = false;
        let mut note = |ctx: &mut Context, what: &str, n: usize| {
            if n == 0 { return; }
            leaked = true;
            if ctx.config.error_recovery_enable_debug_log {
                let plural = if n == 1 { "y" } else { "ies" };
                ctx.debug_log(format!("end_frame: {n} unpopped {what} entr{plural} repaired"));
            }
            if ctx.config.error_recovery_enable_tooltip {
                ctx.error_tooltip_text = format!("Unbalanced {what} (repaired; see the debug log)");
                ctx.error_tooltip_until = ctx.time + 3.0;
            }
            if !ctx.config.error_recovery && ctx.config.error_recovery_enable_assert {
                debug_assert!(false, "Unbalanced push/pop (error_recovery is off)");
            }
        };
        let n = self.item_flags_stack.len();
        note(self, "push_item_flag", n);
        while !self.item_flags_stack.is_empty() { self.pop_item_flag(); }
        self.item_flags = ITEM_FLAGS_DEFAULT;
        let n = self.disabled_stack.len();
        note(self, "begin_disabled", n);
        while !self.disabled_stack.is_empty() { self.end_disabled(); }
        self.disabled_count = 0;
        let n = self.style_var_stack.len();
        note(self, "push_style_var", n);
        self.pop_style_var_with(n as i32);
        let n = self.style_color_stack.len();
        note(self, "push_style_color", n);
        self.pop_style_color_with(n as i32);
        let n = self.font_stack.len();
        note(self, "push_font", n);
        while !self.font_stack.is_empty() { self.pop_font(); }
        let n = self.item_width_stack.len();
        note(self, "push_item_width", n);
        self.item_width_stack.clear();
        let n = self.text_wrap_pos_stack.len();
        note(self, "push_text_wrap_pos", n);
        self.text_wrap_pos_stack.clear();
        let n = self.button_repeat_stack.len();
        note(self, "push_button_repeat", n);
        self.button_repeat_stack.clear();
        let n = self.tab_bar_stack.len();
        note(self, "begin_tab_bar", n);
        self.tab_bar_stack.clear();
        let n = self.tab_item_pushed_id.len();
        note(self, "begin_tab_item", n);
        self.tab_item_pushed_id.clear();
        let n = self.id_stack.len();
        note(self, "push_id", n);
        self.id_stack.clear();
        let n = self.group_stack.len();
        note(self, "begin_group", n);
        self.group_stack.clear();
        let n = self.card_stack.len();
        note(self, "begin_card", n);
        for card in core::mem::take(&mut self.card_stack) {
            if let (true, Some(w)) = (card.split, card.window) {
                if let Some(win) = self.windows.get_mut(w.get()).and_then(|x| x.as_deref_mut()) { win.draw_list.channels_merge(); }
            }
        }
        if self.keyinput.contexts.len() > crate::keyinput::KEYINPUT_MAX_CONTEXTS {
            let n = self.keyinput.contexts.len() - crate::keyinput::KEYINPUT_MAX_CONTEXTS;
            note(self, "keyinput_push_context", n);
            self.keyinput.contexts.truncate(crate::keyinput::KEYINPUT_MAX_CONTEXTS);
        }
        if leaked { self.stack_leak_frames += 1; }
    }

    /// Ends the frame (called by `render()` when needed): closes stray windows,
    /// settles settings, capture flags and popups.
    pub fn end_frame(&mut self) {
        if !self.frame_active { return; }
        debug_assert!(self.window_stack.len() <= 1, "Mismatched begin()/end() calls.");
        while self.window_stack.len() > 1 { self.end(); }
        // Notifications are windows: submit them (once per frame) before the frame closes.
        self.render_notifications();
        let _ = self.render_snackbars();
        if !self.window_stack.is_empty() { self.end(); }

        if let Some(dbg) = self.find_window_by_name("Debug##Default") {
            let w = self.win_mut(dbg);
            if w.size_contents.x <= 0.0 && w.size_contents.y <= 0.0 { w.active = false; }
        }

        // Dragging empty window space moves the window (windows_move_from_title_bar_only = false).
        if !self.config.windows_move_from_title_bar_only && self.input.is_mouse_clicked(MouseButton::Left)
            && self.item_state.active_id == Id::NONE && self.item_state.hovered_id == Id::NONE && self.mouse_source == 0
            && self.input.touch_count == 0 && !self.drag_drop_active
        {
            if let Some(r) = self.hovered_root {
                let w = self.win(r);
                if w.kind == WindowKind::Regular && !w.flags.contains(WindowFlags::NO_MOVE) && !w.touch_scrolling && !self.is_window_docked(w.id) {
                    let mid = w.move_id;
                    self.set_active_id(mid, Some(r));
                }
            }
        }

        // Settings: a moved, resized or collapsed window marks them dirty.
        {
            let mut h: u64 = 1_469_598_103_934_665_603;
            let mut mix = |v: u64| h = (h ^ v).wrapping_mul(1_099_511_628_211);
            for &wi in &self.window_order {
                let w = self.win(wi);
                if w.kind != WindowKind::Regular || w.flags.contains(WindowFlags::NO_SAVED_SETTINGS) || !w.active { continue; }
                mix(w.id.0);
                mix((w.pos.x as i64 as u64) ^ ((w.pos.y as i64 as u64) << 20));
                mix((w.size.x as i64 as u64) ^ ((w.size.y as i64 as u64) << 20) ^ if w.collapsed { 1u64 << 60 } else { 0 });
            }
            if self.settings_hash != 0 && h != self.settings_hash && self.ini_dirty_timer <= 0.0 {
                self.ini_dirty_timer = maxf(self.config.ini_saving_rate, 0.001);
            }
            self.settings_hash = h;
            if self.ini_dirty_timer > 0.0 {
                self.ini_dirty_timer -= self.delta_time;
                if self.ini_dirty_timer <= 0.0 {
                    self.ini_dirty_timer = 0.0;
                    if !self.config.ini_filename.is_empty() {
                        let path = self.config.ini_filename.clone();
                        let _ = self.save_ini_settings_to_disk(&path);
                    } else {
                        self.want_save_ini = true;
                    }
                }
            }
        }

        self.want_capture_mouse = self.hovered_root.is_some() || self.item_state.active_id != Id::NONE;
        self.want_capture_keyboard = self.focus_id != Id::NONE || (self.nav_enabled && self.config.nav_capture_keyboard);
        self.want_text_input = self.focus_id != Id::NONE;
        if self.next_want_capture_mouse >= 0 { self.want_capture_mouse = self.next_want_capture_mouse != 0; }
        if self.next_want_capture_keyboard >= 0 { self.want_capture_keyboard = self.next_want_capture_keyboard != 0; }
        self.next_want_capture_mouse = -1;
        self.next_want_capture_keyboard = -1;

        self.unwind_frame_stacks();

        // Collect popups whose window was not submitted this frame.
        for i in 0..self.open_popup_stack.len() {
            let p = self.open_popup_stack[i];
            let alive = p.window.is_some_and(|w| self.win(w).active);
            if p.open_frame + 1 < self.frame_count && !alive {
                self.close_popups_over(i);
                break;
            }
        }

        // Error-recovery tooltip on the foreground list.
        if !self.error_tooltip_text.is_empty() && self.time < self.error_tooltip_until && self.input.mouse_pos.x > -1e38 {
            let p = self.input.mouse_pos + Vec2::new(16.0, 16.0);
            let text = self.error_tooltip_text.clone();
            let sz = self.calc_text_size_with(&text, false, 0.0);
            self.fg_draw_list.add_rect_filled_with(p, p + sz + Vec2::new(8.0, 6.0), Color::rgba(120, 20, 20, 230), 3.0, crate::draw::draw_list::DrawFlags::NONE);
            self.dl_text(DrawTarget::Foreground, p + Vec2::new(4.0, 3.0), Color::rgba(255, 255, 255, 255), text.as_bytes(), 0.0);
        } else if self.time >= self.error_tooltip_until {
            self.error_tooltip_text.clear();
        }
        if self.id_conflict_hovered != Id::NONE && self.input.mouse_pos.x > -1e38 {
            let msg = format!("ID conflict: 0x{:016X} is used by {} items", self.id_conflict_hovered.0, self.id_conflict_hovered_count + 1);
            let p = self.input.mouse_pos + Vec2::new(16.0, -24.0);
            let sz = self.calc_text_size_with(&msg, false, 0.0);
            self.fg_draw_list.add_rect_filled_with(p, p + sz + Vec2::new(8.0, 6.0), Color::rgba(160, 0, 0, 230), 3.0, crate::draw::draw_list::DrawFlags::NONE);
            self.dl_text(DrawTarget::Foreground, p + Vec2::new(4.0, 3.0), Color::rgba(255, 255, 255, 255), msg.as_bytes(), 0.0);
        }
        self.id_conflict_hovered = Id::NONE;
        self.id_conflict_hovered_count = 0;
        self.debug_tools_end_frame();
        self.viewports_assign();
        self.frame_active = false;
    }

    /// Software cursor (Config::mouse_draw_cursor) on the foreground list.
    fn render_mouse_cursor(&mut self) {
        #[allow(clippy::approx_constant)] // the C++ literal 0.7071f: not FRAC_1_SQRT_2's bits
        const DIAG: f32 = 0.7071;
        use crate::draw::draw_list::DrawFlags;
        let p = self.input.mouse_pos;
        if p.x <= -1e38 || self.mouse_cursor == MouseCursor::None { return; }
        let s = clampf(self.style.mouse_cursor_scale, 0.1, 16.0);
        let time = self.time;
        let cursor = self.mouse_cursor;
        let dl = &mut self.fg_draw_list;
        let fill = Color::rgba(255, 255, 255, 255);
        let edge = Color::rgba(0, 0, 0, 255);
        let arrow_head = |dl: &mut DrawList, tip: Vec2, dir: Vec2, len: f32| {
            let n = Vec2::new(-dir.y, dir.x);
            let b = tip - dir * len;
            dl.add_triangle_filled(tip, b + n * (len * 0.6), b - n * (len * 0.6), fill);
            dl.add_triangle(tip, b + n * (len * 0.6), b - n * (len * 0.6), edge);
        };
        let double_arrow = |dl: &mut DrawList, dir: Vec2| {
            let half = 9.0 * s;
            dl.add_line_with(p - dir * half, p + dir * half, edge, 3.0 * s);
            dl.add_line_with(p - dir * half, p + dir * half, fill, 1.5 * s);
            arrow_head(dl, p + dir * (half + 2.0 * s), dir, 5.0 * s);
            arrow_head(dl, p - dir * (half + 2.0 * s), dir * -1.0, 5.0 * s);
        };
        let arrow = |dl: &mut DrawList| {
            let pts = [p, Vec2::new(p.x, p.y + 16.0 * s), Vec2::new(p.x + 4.0 * s, p.y + 12.5 * s), Vec2::new(p.x + 7.0 * s, p.y + 18.5 * s),
                       Vec2::new(p.x + 9.5 * s, p.y + 17.5 * s), Vec2::new(p.x + 6.5 * s, p.y + 11.5 * s), Vec2::new(p.x + 11.5 * s, p.y + 11.5 * s)];
            dl.add_concave_poly_filled(&pts, fill);
            dl.add_polyline(&pts, edge, true);
        };
        match cursor {
            MouseCursor::TextInput => {
                dl.add_line_with(Vec2::new(p.x, p.y - 8.0 * s), Vec2::new(p.x, p.y + 8.0 * s), edge, 3.0 * s);
                dl.add_line_with(Vec2::new(p.x, p.y - 8.0 * s), Vec2::new(p.x, p.y + 8.0 * s), fill, 1.0 * s);
                dl.add_line_with(Vec2::new(p.x - 3.0 * s, p.y - 8.0 * s), Vec2::new(p.x + 3.0 * s, p.y - 8.0 * s), fill, 1.0 * s);
                dl.add_line_with(Vec2::new(p.x - 3.0 * s, p.y + 8.0 * s), Vec2::new(p.x + 3.0 * s, p.y + 8.0 * s), fill, 1.0 * s);
            }
            MouseCursor::ResizeNS => double_arrow(dl, Vec2::new(0.0, 1.0)),
            MouseCursor::ResizeEW => double_arrow(dl, Vec2::new(1.0, 0.0)),
            MouseCursor::ResizeNESW => double_arrow(dl, Vec2::new(DIAG, -DIAG)),
            MouseCursor::ResizeNWSE => double_arrow(dl, Vec2::new(DIAG, DIAG)),
            MouseCursor::Move => {
                double_arrow(dl, Vec2::new(1.0, 0.0));
                double_arrow(dl, Vec2::new(0.0, 1.0));
            }
            MouseCursor::Hand => {
                dl.add_circle_filled(p, 6.0 * s, fill);
                dl.add_circle_with(p, 6.0 * s, edge, 0, 1.5 * s);
                dl.add_circle_filled(p, 1.5 * s, edge);
            }
            MouseCursor::NotAllowed => {
                dl.add_circle_with(p, 8.0 * s, edge, 0, 4.0 * s);
                dl.add_circle_with(p, 8.0 * s, Color::rgba(230, 60, 60, 255), 0, 2.0 * s);
                dl.add_line_with(Vec2::new(p.x - 5.5 * s, p.y + 5.5 * s), Vec2::new(p.x + 5.5 * s, p.y - 5.5 * s), Color::rgba(230, 60, 60, 255), 2.0 * s);
            }
            MouseCursor::Wait | MouseCursor::Progress => {
                let a = time as f32 * 6.0;
                dl.add_circle_with(p, 7.0 * s, Color::rgba(0, 0, 0, 120), 0, 3.0 * s);
                dl.path_arc_to(p, 7.0 * s, a, a + 2.2);
                dl.path_stroke_with(fill, false, 2.0 * s);
                if cursor == MouseCursor::Progress { arrow(dl); }
            }
            _ => arrow(dl),
        }
        let _ = DrawFlags::NONE;
    }

    fn append_window_draw_lists(&self, out: &mut Vec<DrawTarget>, w: WinIdx, depth: i32) {
        let win = self.win(w);
        if !win.active || win.hidden_frames > 0 || win.dock_hidden || depth > 64 { return; }
        if !win.draw_list.commands().is_empty() { out.push(DrawTarget::Window(w)); }
        for &c in &win.children_this_frame {
            if self.win(c).kind == WindowKind::Child { self.append_window_draw_lists(out, c, depth + 1); }
        }
    }

    /// Ends the frame if needed and assembles the draw data (read it with
    /// [`Context::draw_data`]).
    pub fn render(&mut self) {
        if self.frame_active { self.end_frame(); }
        for &wi in &self.window_order {
            let w = self.windows[wi.get()].as_deref_mut().expect("stale window index");
            if w.hidden_frames > 0 && w.active { w.hidden_frames -= 1; }
        }
        self.nav_render_focus_ring();
        if self.config.mouse_draw_cursor { self.render_mouse_cursor(); }

        let mut order = core::mem::take(&mut self.draw_order);
        order.clear();
        let _ = self.main_viewport_mut();
        self.viewports_build_draw_data();
        if !self.bg_draw_list.commands().is_empty() { order.push(DrawTarget::Background); }
        let zs = core::mem::take(&mut self.windows_z);
        for &w in &zs {
            let vi = self.viewport_index_for_window(w);
            if vi == 0 || !self.viewports[vi].has_draw_data {
                self.append_window_draw_lists(&mut order, w, 0);
            } else {
                let mut vorder = core::mem::take(&mut self.viewports[vi].draw_order);
                self.append_window_draw_lists(&mut vorder, w, 0);
                self.viewports[vi].draw_order = vorder;
            }
        }
        self.windows_z = zs;
        if !self.fg_draw_list.commands().is_empty() { order.push(DrawTarget::Foreground); }
        self.draw_order = order;
        for vp in self.viewports.iter_mut().skip(1) {
            if vp.fg_list.as_deref().is_some_and(|l| !l.commands().is_empty()) { vp.draw_order.push(DrawTarget::ViewportForeground(vp.id)); }
        }
        self.draw_display_pos = Vec2::ZERO;
        self.draw_display_size = self.display_size;
        self.draw_framebuffer_scale = self.framebuffer_scale;

        let dd = self.draw_data();
        let (tv, ti) = (dd.total_vtx_count, dd.total_idx_count);
        self.metrics = Metrics { render_vertices: tv, render_indices: ti, render_windows: 0, active_windows: 0 };
        let (mut active, mut rendered) = (0, 0);
        for &wi in &self.window_order {
            let w = self.win(wi);
            if !w.active { continue; }
            active += 1;
            if w.hidden_frames <= 0 && !w.dock_hidden && !w.draw_list.commands().is_empty() { rendered += 1; }
        }
        self.metrics.active_windows = active;
        self.metrics.render_windows = rendered;
    }

    /// The draw data of the last `render()` (main viewport), borrowing the context's lists.
    pub fn draw_data(&self) -> DrawData<'_> {
        self.assemble_draw_data(&self.draw_order, self.draw_display_pos, self.draw_display_size, self.draw_framebuffer_scale)
    }

    /// Draw data from a list of targets.
    pub(crate) fn assemble_draw_data(&self, order: &[DrawTarget], display_pos: Vec2, display_size: Vec2, fb_scale: Vec2) -> DrawData<'_> {
        let mut dd = DrawData {
            draw_lists: Vec::with_capacity(order.len()),
            total_vtx_count: 0,
            total_idx_count: 0,
            display_pos,
            display_size,
            framebuffer_scale: fb_scale,
        };
        for &t in order {
            let list = match t {
                DrawTarget::Background => &self.bg_draw_list,
                DrawTarget::Foreground => &self.fg_draw_list,
                DrawTarget::Window(w) => match self.windows.get(w.get()).and_then(|s| s.as_deref()) {
                    Some(win) => &win.draw_list,
                    None => continue,
                },
                DrawTarget::ViewportBackground(id) | DrawTarget::ViewportForeground(id) => {
                    let fg = matches!(t, DrawTarget::ViewportForeground(_));
                    match self.viewports.iter().find(|v| v.id == id).and_then(|v| if fg { v.fg_list.as_deref() } else { v.bg_list.as_deref() }) {
                        Some(l) => l,
                        None => continue,
                    }
                }
            };
            dd.add_draw_list(list);
        }
        dd
    }

    // -----------------------------------------------------------------------
    // Accessors and per-frame outputs
    // -----------------------------------------------------------------------

    pub fn config(&self) -> &Config { &self.config }
    pub fn config_mut(&mut self) -> &mut Config { &mut self.config }
    pub fn style(&self) -> &Style { &self.style }
    pub fn style_mut(&mut self) -> &mut Style { &mut self.style }
    pub fn font_atlas(&self) -> &FontAtlas { &self.font_atlas }
    pub fn font_atlas_mut(&mut self) -> &mut FontAtlas { &mut self.font_atlas }
    pub fn input(&self) -> &InputState { &self.input }
    pub fn want_set_mouse_pos(&self) -> bool { self.want_set_mouse_pos }
    /// True once after the settings changed when no ini file is set (reading clears it).
    pub fn want_save_ini_settings(&mut self) -> bool { core::mem::take(&mut self.want_save_ini) }
    /// want_capture_mouse(), but false for a click that only closes a popup.
    pub fn want_capture_mouse_unless_popup_close(&self) -> bool {
        if !self.want_capture_mouse { return false; }
        if let Some(top) = self.open_popup_stack.last() {
            if !top.modal {
                let over = self.open_popup_stack.iter().any(|p| p.window.is_some() && p.window == self.hovered_root);
                if !over && self.item_state.active_id == Id::NONE { return false; }
            }
        }
        true
    }
    pub fn is_nav_active(&self) -> bool { self.nav_enabled && self.nav_focused_id != Id::NONE }
    pub fn is_nav_visible(&self) -> bool { self.is_nav_active() && self.nav_focus_visible }
    /// Frames per second averaged over the last 60 frames.
    pub fn framerate(&self) -> f32 {
        if self.framerate_count > 0 && self.framerate_sum > 0.0 { self.framerate_count as f32 / self.framerate_sum } else { 0.0 }
    }
    pub fn mouse_delta(&self) -> Vec2 { self.input.mouse_delta }
    pub fn mouse_wheel(&self) -> f32 { self.input.scroll_delta.y }
    pub fn mouse_wheel_h(&self) -> f32 { self.input.scroll_delta.x }
    pub fn metrics(&self) -> Metrics { self.metrics }
    pub fn frame_count(&self) -> u64 { self.frame_count }
    pub fn time(&self) -> f64 { self.time }
    pub fn delta_time(&self) -> f32 { self.delta_time }
    pub fn mouse_cursor(&self) -> MouseCursor { self.mouse_cursor }
    pub fn set_mouse_cursor(&mut self, c: MouseCursor) { self.mouse_cursor = c; }
    pub fn version() -> &'static str { VERSION_STR }
    /// Frames whose push/pop stacks had to be repaired.
    pub fn stack_leak_frames(&self) -> u64 { self.stack_leak_frames }

    /// The background overlay list (drawn behind every window).
    pub fn background_draw_list(&mut self) -> &mut DrawList { &mut self.bg_draw_list }
    /// The foreground overlay list (drawn over every window).
    pub fn foreground_draw_list(&mut self) -> &mut DrawList { &mut self.fg_draw_list }
    /// The current window's draw list.
    pub fn window_draw_list(&mut self) -> Option<&mut DrawList> {
        let w = self.current_window?;
        Some(&mut self.win_mut(w).draw_list)
    }
    /// Text into the background list with the current font.
    pub fn background_text(&mut self, pos: Vec2, col: Color, text: &str, wrap_width: f32) {
        self.dl_text(DrawTarget::Background, pos, col, text.as_bytes(), wrap_width);
    }
    /// Text into the foreground list with the current font.
    pub fn foreground_text(&mut self, pos: Vec2, col: Color, text: &str, wrap_width: f32) {
        self.dl_text(DrawTarget::Foreground, pos, col, text.as_bytes(), wrap_width);
    }
    /// Text into the current window's list with the current font.
    pub fn window_text(&mut self, pos: Vec2, col: Color, text: &str, wrap_width: f32) {
        if let Some(w) = self.current_window { self.dl_text(DrawTarget::Window(w), pos, col, text.as_bytes(), wrap_width); }
    }

    // -----------------------------------------------------------------------
    // Debug log
    // -----------------------------------------------------------------------

    pub fn debug_log(&mut self, line: String) { self.debug_log.add(line); }
    pub fn debug_log_lines(&self) -> impl Iterator<Item = &str> { self.debug_log.lines.iter().map(|s| s.as_str()) }

    // -----------------------------------------------------------------------
    // ID stack (vg_id.vg)
    // -----------------------------------------------------------------------

    /// Top of the ID stack (`NONE` if empty).
    pub fn id_seed(&self) -> Id { self.id_stack.last().copied().unwrap_or(Id::NONE) }
    pub fn push_id(&mut self, str_id: &str) {
        let id = hash_str(str_id, self.id_seed());
        self.id_stack.push(id);
    }
    pub fn push_id_int(&mut self, int_id: i32) {
        let id = hash_int(int_id, self.id_seed());
        self.id_stack.push(id);
    }
    /// Pushes an address-derived ID (pass e.g. `ptr as *const T as usize`).
    pub fn push_id_ptr(&mut self, ptr: usize) {
        let id = hash_ptr(ptr, self.id_seed());
        self.id_stack.push(id);
    }
    pub fn pop_id(&mut self) {
        debug_assert!(!self.id_stack.is_empty(), "pop_id() called with empty ID stack");
        self.id_stack.pop();
    }
    pub fn get_id(&self, str_id: &str) -> Id { hash_str(str_id, self.id_seed()) }
    pub fn get_id_int(&self, int_id: i32) -> Id { hash_int(int_id, self.id_seed()) }
    pub fn get_id_ptr(&self, ptr: usize) -> Id { hash_ptr(ptr, self.id_seed()) }

    // -----------------------------------------------------------------------
    // Gamepad (vg_controller.vg: state edges and connection)
    // -----------------------------------------------------------------------

    /// Recomputes pressed / released edges and decays rumble.
    pub(crate) fn update_gamepad_state(&mut self) {
        let dt = self.delta_time;
        let gp = &mut self.gamepad;
        gp.pressed.reset();
        gp.released.reset();
        for i in 0..GAMEPAD_BUTTON_COUNT {
            let down = gp.down.get(i);
            let was = gp.prev.get(i);
            if down && !was { gp.pressed.set(i, true); } else if !down && was { gp.released.set(i, true); }
        }
        gp.prev = gp.down;
        if gp.rumble_time > 0.0 {
            gp.rumble_time -= maxf(dt, 0.0);
            if gp.rumble_time <= 0.0 {
                gp.rumble_time = 0.0;
                gp.rumble_low = 0.0;
                gp.rumble_high = 0.0;
            }
        }
    }

    /// `gamepad_connect` with the default arguments.
    ///
    /// Uses `index = 0`; [`gamepad_connect_with`](Self::gamepad_connect_with) takes every argument.
    pub fn gamepad_connect(&mut self) { self.gamepad_connect_with(0) }
    /// [`gamepad_connect`](Self::gamepad_connect) with every argument.
    pub fn gamepad_connect_with(&mut self, index: i32) {
        if !self.gamepad.connected {
            let dz = self.gamepad.deadzone;
            self.gamepad = GamepadState { deadzone: dz, ..Default::default() };
            self.gamepad_dir_time = -1.0;
            self.gamepad_dir_prev = 0;
        }
        self.gamepad.connected = true;
        self.gamepad.index = index.max(0);
    }

    pub fn gamepad_disconnect(&mut self) { self.gamepad_reset(); }

    pub fn gamepad_reset(&mut self) {
        let dz = self.gamepad.deadzone;
        self.gamepad = GamepadState { deadzone: dz, ..Default::default() };
        self.gamepad_dir_time = -1.0;
        self.gamepad_dir_prev = 0;
    }

    pub fn gamepad_set_button(&mut self, b: GamepadButton, down: bool) {
        self.gamepad.connected = true;
        self.gamepad.down.set(b.index(), down);
    }

    /// Sticks are clamped to -1..1, triggers to 0..1; non-finite values are ignored.
    pub fn gamepad_set_axis(&mut self, a: GamepadAxis, v: f32) {
        if !v.is_finite() { return; }
        self.gamepad.connected = true;
        let trigger = matches!(a, GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger);
        self.gamepad.axes[a.index()] = if trigger { clampf(v, 0.0, 1.0) } else { clampf(v, -1.0, 1.0) };
    }

    pub fn gamepad_set_stick(&mut self, right: bool, x: f32, y: f32) {
        self.gamepad_set_axis(if right { GamepadAxis::RightX } else { GamepadAxis::LeftX }, x);
        self.gamepad_set_axis(if right { GamepadAxis::RightY } else { GamepadAxis::LeftY }, y);
    }

    pub fn gamepad_set_trigger(&mut self, right: bool, v: f32) {
        self.gamepad_set_axis(if right { GamepadAxis::RightTrigger } else { GamepadAxis::LeftTrigger }, v);
    }

    /// Legacy shorthand over the controller API (`nav_set_gamepad`): the left
    /// stick and the A / B / shoulder / Start / Back buttons in one call.
    pub fn nav_set_gamepad(&mut self, lx: f32, ly: f32, a: bool, b: bool, lb: bool, rb: bool, start: bool, back: bool) {
        self.gamepad_set_stick(false, lx, ly);
        self.gamepad_set_button(GamepadButton::A, a);
        self.gamepad_set_button(GamepadButton::B, b);
        self.gamepad_set_button(GamepadButton::LeftShoulder, lb);
        self.gamepad_set_button(GamepadButton::RightShoulder, rb);
        self.gamepad_set_button(GamepadButton::Start, start);
        self.gamepad_set_button(GamepadButton::Back, back);
    }

    pub fn gamepad_connected(&self) -> bool { self.gamepad.connected }
    pub fn gamepad_down(&self, b: GamepadButton) -> bool { self.gamepad.connected && self.gamepad.is_down(b) }
    pub fn gamepad_pressed(&self, b: GamepadButton) -> bool { self.gamepad.connected && self.gamepad.is_pressed(b) }
    pub fn gamepad_released(&self, b: GamepadButton) -> bool { self.gamepad.connected && self.gamepad.is_released(b) }

    pub fn gamepad(&self) -> &GamepadState { &self.gamepad }
}

/// Style anti-aliasing switches → draw-list flags (each frame, per list).
pub(crate) fn latch_draw_list_flags(dl: &mut DrawList, st: &Style) {
    let mut f = DrawListFlags::ALLOW_VTX_OFFSET;
    if st.anti_aliased_lines { f |= DrawListFlags::ANTI_ALIASED_LINES; }
    if st.anti_aliased_lines_use_tex { f |= DrawListFlags::ANTI_ALIASED_LINES_USE_TEX; }
    if st.anti_aliased_fill { f |= DrawListFlags::ANTI_ALIASED_FILL; }
    dl.draw_list_flags = f;
}
