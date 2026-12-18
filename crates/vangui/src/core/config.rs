//! Version constants and the per-context runtime configuration
//! (port of `include/vangui/core/vg_config.h` and `VgConfig` / `VgMetrics`
//! from `vangui.h`).
//!
//! Everything in [`Config`] is read by the core each frame, so a change takes
//! effect on the next frame. Defaults match the C++ library.

use super::flags::{BackendFlags, ConfigFlags};

/// The VanGUI-RS version (its own numbering; the C++ VanGUI it ports is 2.0.0).
pub const VERSION_MAJOR: u32 = 1;
pub const VERSION_MINOR: u32 = 0;
pub const VERSION_PATCH: u32 = 0;
/// `major * 10000 + minor * 100 + patch`.
pub const VERSION_NUM: u32 = 10000;
pub const VERSION_STR: &str = "1.0.0";

/// Runtime settings of one context (`VgConfig`).
#[derive(Clone, Debug)]
pub struct Config {
    pub flags: ConfigFlags,
    pub backend_flags: BackendFlags,
    pub backend_platform_name: String,
    pub backend_renderer_name: String,
    /// Application data (the C++ `void* user_data`).
    pub user_data: usize,

    /// Settings file: non-empty = loaded on the first frame and saved
    /// `ini_saving_rate` seconds after a window moved.
    pub ini_filename: String,
    pub ini_saving_rate: f32,
    pub log_filename: String,

    pub font_allow_user_scaling: bool,

    // Keyboard / gamepad navigation
    pub nav_swap_gamepad_buttons: bool,
    pub nav_move_set_mouse_pos: bool,
    pub nav_capture_keyboard: bool,
    pub nav_escape_clear_focus_item: bool,
    pub nav_escape_clear_focus_window: bool,
    pub nav_cursor_visible_auto: bool,
    pub nav_cursor_visible_always: bool,

    // Docking
    pub docking_no_split: bool,
    pub docking_with_shift: bool,
    pub docking_always_tab_bar: bool,
    pub docking_transparent_payload: bool,

    // Viewports
    pub dpi_scale_fonts: bool,
    pub dpi_scale_viewports: bool,

    // Behaviour
    pub mouse_draw_cursor: bool,
    pub mac_osx_behaviors: bool,
    pub input_trickle_event_queue: bool,
    pub input_text_cursor_blink: bool,
    pub input_text_enter_keep_active: bool,
    pub drag_click_to_input_text: bool,
    pub windows_resize_from_edges: bool,
    pub windows_move_from_title_bar_only: bool,
    pub windows_copy_contents_with_ctrl_c: bool,
    pub scrollbar_scroll_by_page: bool,
    pub memory_compact_timer: f32,

    // Input timing
    pub mouse_double_click_time: f32,
    pub mouse_double_click_max_dist: f32,
    pub mouse_drag_threshold: f32,
    pub key_repeat_delay: f32,
    pub key_repeat_rate: f32,

    // Error recovery
    pub error_recovery: bool,
    pub error_recovery_enable_assert: bool,
    pub error_recovery_enable_debug_log: bool,
    pub error_recovery_enable_tooltip: bool,

    // Debug
    pub debug_is_debugger_present: bool,
    pub debug_highlight_id_conflicts: bool,
    pub debug_highlight_id_conflicts_show_item_picker: bool,
    pub debug_begin_return_value_once: bool,
    pub debug_begin_return_value_loop: bool,
    pub debug_ignore_focus_loss: bool,
    pub debug_ini_settings: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            flags: ConfigFlags::DOCKING_ENABLE,
            backend_flags: BackendFlags::NONE,
            backend_platform_name: String::new(),
            backend_renderer_name: String::new(),
            user_data: 0,
            ini_filename: String::new(),
            ini_saving_rate: 5.0,
            log_filename: "vangui_log.txt".to_string(),
            font_allow_user_scaling: false,
            nav_swap_gamepad_buttons: false,
            nav_move_set_mouse_pos: false,
            nav_capture_keyboard: true,
            nav_escape_clear_focus_item: true,
            nav_escape_clear_focus_window: false,
            nav_cursor_visible_auto: true,
            nav_cursor_visible_always: false,
            docking_no_split: false,
            docking_with_shift: false,
            docking_always_tab_bar: false,
            docking_transparent_payload: false,
            dpi_scale_fonts: false,
            dpi_scale_viewports: false,
            mouse_draw_cursor: false,
            mac_osx_behaviors: cfg!(target_vendor = "apple"),
            input_trickle_event_queue: true,
            input_text_cursor_blink: true,
            input_text_enter_keep_active: false,
            drag_click_to_input_text: false,
            windows_resize_from_edges: true,
            windows_move_from_title_bar_only: true,
            windows_copy_contents_with_ctrl_c: false,
            scrollbar_scroll_by_page: true,
            memory_compact_timer: 60.0,
            mouse_double_click_time: 0.30,
            mouse_double_click_max_dist: 6.0,
            mouse_drag_threshold: 6.0,
            key_repeat_delay: 0.275,
            key_repeat_rate: 0.050,
            error_recovery: true,
            error_recovery_enable_assert: true,
            error_recovery_enable_debug_log: true,
            error_recovery_enable_tooltip: true,
            debug_is_debugger_present: false,
            debug_highlight_id_conflicts: true,
            debug_highlight_id_conflicts_show_item_picker: true,
            debug_begin_return_value_once: false,
            debug_begin_return_value_loop: false,
            debug_ignore_focus_loss: false,
            debug_ini_settings: false,
        }
    }
}

/// Counters of the last rendered frame (`VgMetrics`).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Metrics {
    pub render_vertices: i32,
    pub render_indices: i32,
    /// Windows with something to draw.
    pub render_windows: i32,
    /// Windows submitted.
    pub active_windows: i32,
}
