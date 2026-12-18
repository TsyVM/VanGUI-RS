//! Public flag sets and small enums of the widget API (the enums declared in
//! `include/vangui/vangui.h`). Values are identical to C++.
//!
//! Each C++ `has_flag(flags, test)` overload is ported with the flag-set test
//! its header defines: "every bit" ([`WindowFlags::contains`]-style), "every
//! bit and non-empty" (`has`, the `VG_FLAGS_ENUM` macro) or "any bit"
//! (`intersects`). The doc comment of each set names the one to use.

use crate::vg_flags;

/// Item flags for `push_item_flag()` (the `k_item_flag_*` bits). Test with `has`.
pub const ITEM_FLAG_DISABLED: u32 = 1 << 0;
pub const ITEM_FLAG_NO_TAB_STOP: u32 = 1 << 1;
pub const ITEM_FLAG_NO_NAV: u32 = 1 << 2;
pub const ITEM_FLAG_NO_NAV_DEFAULT_FOCUS: u32 = 1 << 3;
pub const ITEM_FLAG_BUTTON_REPEAT: u32 = 1 << 4;
pub const ITEM_FLAG_AUTO_CLOSE_POPUPS: u32 = 1 << 5;
pub const ITEM_FLAG_ALLOW_DUPLICATE_ID: u32 = 1 << 6;
/// The bits in effect when nothing is pushed.
pub const ITEM_FLAGS_DEFAULT: u32 = ITEM_FLAG_AUTO_CLOSE_POPUPS;

vg_flags! {
    /// Typed item flags (`VgItemFlags`). C++ test: `has`.
    pub struct ItemFlags: u32 {
        const NONE = 0;
        const DISABLED = ITEM_FLAG_DISABLED;
        const NO_TAB_STOP = ITEM_FLAG_NO_TAB_STOP;
        const NO_NAV = ITEM_FLAG_NO_NAV;
        const NO_NAV_DEFAULT_FOCUS = ITEM_FLAG_NO_NAV_DEFAULT_FOCUS;
        const BUTTON_REPEAT = ITEM_FLAG_BUTTON_REPEAT;
        const AUTO_CLOSE_POPUPS = ITEM_FLAG_AUTO_CLOSE_POPUPS;
        const ALLOW_DUPLICATE_ID = ITEM_FLAG_ALLOW_DUPLICATE_ID;
    }
}

vg_flags! {
    /// Flags for `invisible_button()` / `button_behavior()`. C++ test: `has`.
    pub struct ButtonFlags: u32 {
        const NONE = 0;
        const MOUSE_BUTTON_RIGHT = 1 << 0;
        const MOUSE_BUTTON_MIDDLE = 1 << 1;
        const PRESSED_ON_CLICK = 1 << 2;
        const PRESSED_ON_DOUBLE_CLICK = 1 << 3;
        const REPEAT = 1 << 4;
        const NO_KEYBOARD_FOCUS = 1 << 5;
        const ALLOW_OVERLAP = 1 << 6;
        const FLATTEN_CHILDREN = 1 << 7;
        const MOUSE_BUTTON_LEFT = 1 << 8;
        const ENABLE_NAV = 1 << 9;
    }
}

vg_flags! {
    /// Runtime configuration flags (`VgConfigFlags`). C++ test: `has`.
    pub struct ConfigFlags: u32 {
        const NONE = 0;
        const NAV_ENABLE_KEYBOARD = 1 << 0;
        const NAV_ENABLE_GAMEPAD = 1 << 1;
        const NO_MOUSE = 1 << 5;
        const NO_MOUSE_CURSOR_CHANGE = 1 << 6;
        const NO_KEYBOARD = 1 << 7;
        const DOCKING_ENABLE = 1 << 8;
        const VIEWPORTS_ENABLE = 1 << 10;
        const IS_SRGB = 1 << 20;
        const IS_TOUCH_SCREEN = 1 << 21;
    }
}

vg_flags! {
    /// What the installed backends can do (`VgBackendFlags`). C++ test: `has`.
    pub struct BackendFlags: u32 {
        const NONE = 0;
        const HAS_GAMEPAD = 1 << 0;
        const HAS_MOUSE_CURSORS = 1 << 1;
        const HAS_SET_MOUSE_POS = 1 << 2;
        const RENDERER_HAS_VTX_OFFSET = 1 << 3;
        const RENDERER_HAS_TEXTURES = 1 << 4;
        const PLATFORM_HAS_VIEWPORTS = 1 << 10;
        const HAS_MOUSE_HOVERED_VIEWPORT = 1 << 11;
        const RENDERER_HAS_VIEWPORTS = 1 << 12;
    }
}

vg_flags! {
    /// Window flags (`VgWindowFlags`). C++ test: `contains` (every bit).
    pub struct WindowFlags: u32 {
        const NONE = 0;
        const NO_TITLE_BAR = 1 << 0;
        const NO_RESIZE = 1 << 1;
        const NO_MOVE = 1 << 2;
        const NO_SCROLLBAR = 1 << 3;
        const NO_COLLAPSE = 1 << 4;
        const ALWAYS_AUTO_RESIZE = 1 << 5;
        const NO_BACKGROUND = 1 << 6;
        const NO_SAVED_SETTINGS = 1 << 7;
        const MENU_BAR = 1 << 8;
        const HORIZONTAL_SCROLLBAR = 1 << 9;
        const NO_FOCUS_ON_APPEARING = 1 << 10;
        const NO_BRING_TO_FRONT_ON_FOCUS = 1 << 11;
        const NO_NAV_INPUTS = 1 << 12;
        const NO_NAV_FOCUS = 1 << 13;
        const NO_DOCKING = 1 << 14;
        const NO_SCROLL_WITH_MOUSE = 1 << 15;
        const NO_MOUSE_INPUTS = 1 << 16;
        const ALWAYS_VERTICAL_SCROLLBAR = 1 << 17;
        const ALWAYS_HORIZONTAL_SCROLLBAR = 1 << 18;
        const UNSAVED_DOCUMENT = 1 << 19;
        const NO_BRING_TO_DISPLAY_ON_FOCUS = 1 << 20;
        const NO_NAV = (1 << 12) | (1 << 13);
        const NO_DECORATION = (1 << 0) | (1 << 1) | (1 << 3) | (1 << 4);
        const NO_INPUTS = (1 << 16) | (1 << 12) | (1 << 13);
    }
}

vg_flags! {
    /// Child window flags (`VgChildFlags`). C++ test: `has`.
    pub struct ChildFlags: u32 {
        const NONE = 0;
        const BORDERS = 1 << 0;
        const ALWAYS_USE_WINDOW_PADDING = 1 << 1;
        const RESIZE_X = 1 << 2;
        const RESIZE_Y = 1 << 3;
        const AUTO_RESIZE_X = 1 << 4;
        const AUTO_RESIZE_Y = 1 << 5;
        const ALWAYS_AUTO_RESIZE = 1 << 6;
        const FRAME_STYLE = 1 << 7;
        const NAV_FLATTENED = 1 << 8;
    }
}

vg_flags! {
    /// `is_window_focused()` flags. C++ test: `intersects` (any bit).
    pub struct FocusedFlags: u32 {
        const NONE = 0;
        const CHILD_WINDOWS = 1 << 0;
        const ROOT_WINDOW = 1 << 1;
        const ANY_WINDOW = 1 << 2;
        const NO_POPUP_HIERARCHY = 1 << 3;
        const ROOT_AND_CHILD_WINDOWS = (1 << 1) | (1 << 0);
    }
}

vg_flags! {
    /// `is_item_hovered()` / `is_window_hovered()` flags. C++ test: `intersects`.
    pub struct HoveredFlags: u32 {
        const NONE = 0;
        const CHILD_WINDOWS = 1 << 0;
        const ROOT_WINDOW = 1 << 1;
        const ANY_WINDOW = 1 << 2;
        const NO_POPUP_HIERARCHY = 1 << 3;
        const ALLOW_WHEN_BLOCKED_BY_POPUP = 1 << 4;
        const ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM = 1 << 5;
        const ALLOW_WHEN_OVERLAPPED_BY_ITEM = 1 << 6;
        const ALLOW_WHEN_OVERLAPPED_BY_WINDOW = 1 << 7;
        const ALLOW_WHEN_DISABLED = 1 << 8;
        const NO_NAV_OVERRIDE = 1 << 9;
        const ALLOW_WHEN_OVERLAPPED = (1 << 6) | (1 << 7);
        const RECT_ONLY = (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7);
        const ROOT_AND_CHILD_WINDOWS = (1 << 1) | (1 << 0);
        const DELAY_NONE = 1 << 10;
        const DELAY_SHORT = 1 << 11;
        const DELAY_NORMAL = 1 << 12;
        const NO_SHARED_DELAY = 1 << 13;
        const FOR_TOOLTIP = 1 << 14;
        const STATIONARY = 1 << 15;
    }
}

/// When a `set_next_window_*()` / `set_window_*()` call takes effect.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(u8)]
pub enum Cond {
    /// Every frame.
    #[default]
    Always = 0,
    /// The first time per run.
    Once,
    /// Only when the window has no saved settings yet.
    FirstUseEver,
    /// Whenever the window becomes visible after being hidden.
    Appearing,
}

vg_flags! {
    /// Slider / drag flags (`VgSliderFlags`). C++ test: `intersects`.
    pub struct SliderFlags: u32 {
        const NONE = 0;
        const ALWAYS_CLAMP = 1 << 4;
        const LOGARITHMIC = 1 << 5;
        const NO_ROUND_TO_FORMAT = 1 << 6;
        const NO_INPUT = 1 << 7;
        const WRAP_AROUND = 1 << 8;
        const CLAMP_ON_INPUT = 1 << 9;
        const CLAMP_ZERO_RANGE = 1 << 10;
        const NO_SPEED_TWEAKS = 1 << 11;
        const COLOR_MARKERS = 1 << 12;
    }
}

vg_flags! {
    /// Text input flags (`VgInputTextFlags`). C++ test: `intersects`.
    pub struct InputTextFlags: u32 {
        const NONE = 0;
        const READ_ONLY = 1 << 0;
        const PASSWORD = 1 << 1;
        const ALLOW_TAB_INPUT = 1 << 2;
        const ENTER_RETURNS_TRUE = 1 << 3;
        const AUTO_SELECT_ALL = 1 << 4;
        const MULTILINE = 1 << 5;
        const CHARS_DECIMAL = 1 << 6;
        const CHARS_HEXADECIMAL = 1 << 7;
        const CHARS_UPPERCASE = 1 << 8;
        const CHARS_NO_BLANK = 1 << 9;
        const NO_UNDO_REDO = 1 << 10;
        const ESCAPE_CLEARS_ALL = 1 << 11;
        const CALLBACK_COMPLETION = 1 << 12;
        const CALLBACK_HISTORY = 1 << 13;
        const CALLBACK_ALWAYS = 1 << 14;
        const CALLBACK_CHAR_FILTER = 1 << 15;
        const CALLBACK_EDIT = 1 << 16;
        const CHARS_SCIENTIFIC = 1 << 17;
        const CTRL_ENTER_FOR_NEW_LINE = 1 << 18;
        const ALWAYS_OVERWRITE = 1 << 19;
        const PARSE_EMPTY_REF_VAL = 1 << 20;
        const DISPLAY_EMPTY_REF_VAL = 1 << 21;
        const NO_HORIZONTAL_SCROLL = 1 << 22;
        const ELIDE_LEFT = 1 << 23;
        const CALLBACK_RESIZE = 1 << 24;
        const WORD_WRAP = 1 << 25;
    }
}

vg_flags! {
    /// Combo flags (`VgComboFlags`). C++ test: `intersects`.
    pub struct ComboFlags: u32 {
        const NONE = 0;
        const POPUP_ALIGN_LEFT = 1 << 0;
        const HEIGHT_SMALL = 1 << 1;
        const HEIGHT_REGULAR = 1 << 2;
        const HEIGHT_LARGE = 1 << 3;
        const HEIGHT_LARGEST = 1 << 4;
        const NO_ARROW_BUTTON = 1 << 5;
        const NO_PREVIEW = 1 << 6;
        const WIDTH_FIT_PREVIEW = 1 << 7;
    }
}

vg_flags! {
    /// Selectable flags (`VgSelectableFlags`). C++ test: `intersects`.
    pub struct SelectableFlags: u32 {
        const NONE = 0;
        const DONT_CLOSE_POPUPS = 1 << 0;
        const SPAN_ALL_COLUMNS = 1 << 1;
        const ALLOW_DOUBLE_CLICK = 1 << 2;
        const DISABLED = 1 << 3;
        const ALLOW_OVERLAP = 1 << 4;
        const HIGHLIGHT = 1 << 5;
        const SELECT_ON_NAV = 1 << 6;
        const NO_AUTO_CLOSE_POPUPS = 1 << 0;
    }
}

vg_flags! {
    /// Tree node flags (`VgTreeNodeFlags`). C++ test: `intersects`.
    pub struct TreeNodeFlags: u32 {
        const NONE = 0;
        const SELECTED = 1 << 0;
        const FRAMED = 1 << 1;
        const DEFAULT_OPEN = 1 << 2;
        const OPEN_ON_DOUBLE_CLICK = 1 << 3;
        const OPEN_ON_ARROW = 1 << 4;
        const LEAF = 1 << 5;
        const BULLET = 1 << 6;
        const SPAN_FULL_WIDTH = 1 << 7;
        const NO_TREE_PUSH_ON_OPEN = 1 << 8;
        const NO_AUTO_OPEN_ON_LOG = 1 << 9;
        const ALLOW_OVERLAP = 1 << 10;
        const FRAME_PADDING = 1 << 11;
        const SPAN_AVAIL_WIDTH = 1 << 12;
        const SPAN_LABEL_WIDTH = 1 << 13;
        const SPAN_ALL_COLUMNS = 1 << 14;
        const LABEL_SPAN_ALL_COLUMNS = 1 << 15;
        const NAV_LEFT_JUMPS_TO_PARENT = 1 << 16;
        const DRAW_LINES_NONE = 1 << 17;
        const DRAW_LINES_FULL = 1 << 18;
        const DRAW_LINES_TO_NODES = 1 << 19;
        const COLLAPSING_HEADER = (1 << 1) | (1 << 8) | (1 << 9);
    }
}

vg_flags! {
    /// Tab bar flags (`VgTabBarFlags`). C++ test: `intersects`.
    pub struct TabBarFlags: u32 {
        const NONE = 0;
        const REORDERABLE = 1 << 0;
        const AUTO_SELECT_NEW_TABS = 1 << 1;
        const TAB_LIST_POPUP_BUTTON = 1 << 2;
        const NO_CLOSE_WITH_MIDDLE_MOUSE_BUTTON = 1 << 3;
        const NO_TAB_LIST_SCROLLING_BUTTONS = 1 << 4;
        const FITTING_POLICY_RESIZE_DOWN = 1 << 5;
        const FITTING_POLICY_SCROLL = 1 << 6;
        const FITTING_POLICY_MIXED = 1 << 7;
        const FITTING_POLICY_SHRINK = 1 << 8;
        const DRAW_SELECTED_OVERLINE = 1 << 9;
        const NO_TOOLTIP = 1 << 10;
    }
}

vg_flags! {
    /// Tab item flags (`VgTabItemFlags`). C++ test: `intersects`.
    pub struct TabItemFlags: u32 {
        const NONE = 0;
        const UNSAVED_DOCUMENT = 1 << 0;
        const SET_SELECTED = 1 << 1;
        const NO_CLOSE_WITH_MIDDLE_MOUSE_BUTTON = 1 << 2;
        const NO_PUSH_ID = 1 << 3;
        const NO_TOOLTIP = 1 << 4;
        const NO_REORDER = 1 << 5;
        const LEADING = 1 << 6;
        const TRAILING = 1 << 7;
        const NO_ASSUMED_CLOSURE = 1 << 8;
    }
}

vg_flags! {
    /// Popup flags (`VgPopupFlags`); the low bits name a mouse button. C++ test: `intersects`.
    pub struct PopupFlags: u32 {
        const NONE = 0;
        const MOUSE_BUTTON_LEFT = 0;
        const MOUSE_BUTTON_RIGHT = 1;
        const MOUSE_BUTTON_MIDDLE = 2;
        const NO_REOPEN = 1 << 4;
        const NO_OPEN_OVER_EXISTING_POPUP = 1 << 5;
        const NO_OPEN_OVER_ITEMS = 1 << 6;
        const ANY_POPUP_ID = 1 << 7;
        const ANY_POPUP_LEVEL = 1 << 8;
        const ANY_POPUP = (1 << 7) | (1 << 8);
    }
}

vg_flags! {
    /// Colour edit / picker flags (`VgColorEditFlags`). C++ test: `intersects`.
    pub struct ColorEditFlags: u32 {
        const NONE = 0;
        const NO_ALPHA = 1 << 0;
        const NO_PICKER = 1 << 1;
        const NO_OPTIONS = 1 << 2;
        const NO_SMALL_PREVIEW = 1 << 3;
        const NO_INPUTS = 1 << 4;
        const NO_TOOLTIP = 1 << 5;
        const NO_LABEL = 1 << 6;
        const NO_SIDE_PREVIEW = 1 << 7;
        const NO_DRAG_DROP = 1 << 8;
        const NO_BORDER = 1 << 9;
        const DISPLAY_RGB = 1 << 10;
        const DISPLAY_HSV = 1 << 11;
        const DISPLAY_HEX = 1 << 12;
        const INPUT_RGB = 1 << 13;
        const INPUT_HSV = 1 << 14;
        const FLOAT = 1 << 15;
        const PICKER_HUE_BAR = 1 << 16;
        const PICKER_HUE_WHEEL = 1 << 17;
        const ALPHA_BAR = 1 << 18;
        const ALPHA_PREVIEW = 1 << 19;
        const ALPHA_PREVIEW_HALF = 1 << 20;
        const NO_COLOR_MARKERS = 1 << 21;
        const ALPHA_OPAQUE = 1 << 22;
        const ALPHA_NO_BG = 1 << 23;
        const HDR = 1 << 24;
        const UINT8 = 1 << 25;
    }
}

vg_flags! {
    /// Drag & drop flags (`VgDragDropFlags`). C++ test: `contains`.
    pub struct DragDropFlags: u32 {
        const NONE = 0;
        const SOURCE_NO_PREVIEW_TOOLTIP = 1 << 0;
        const SOURCE_NO_DISABLE_HOVER = 1 << 1;
        const SOURCE_NO_HOLD_TO_OPEN_OTHERS = 1 << 2;
        const SOURCE_ALLOW_NULL_ID = 1 << 3;
        const SOURCE_EXTERN = 1 << 4;
        const SOURCE_AUTO_EXPIRE_PAYLOAD = 1 << 5;
        const PAYLOAD_AUTO_EXPIRE = 1 << 5;
        const PAYLOAD_NO_CROSS_CONTEXT = 1 << 6;
        const PAYLOAD_NO_CROSS_PROCESS = 1 << 7;
        const ACCEPT_BEFORE_DELIVERY = 1 << 10;
        const ACCEPT_NO_DRAW_DEFAULT_RECT = 1 << 11;
        const ACCEPT_NO_PREVIEW_TOOLTIP = 1 << 12;
        const ACCEPT_DRAW_AS_HOVERED = 1 << 13;
        const ACCEPT_PEEK_ONLY = (1 << 10) | (1 << 11);
    }
}

vg_flags! {
    /// Shortcut routing flags (`VgInputFlags`). C++ test: `has`.
    pub struct InputFlags: u32 {
        const NONE = 0;
        const REPEAT = 1 << 0;
        const ROUTE_ACTIVE = 1 << 10;
        const ROUTE_FOCUSED = 1 << 11;
        const ROUTE_GLOBAL = 1 << 12;
        const ROUTE_ALWAYS = 1 << 13;
        const ROUTE_OVER_FOCUSED = 1 << 14;
        const ROUTE_OVER_ACTIVE = 1 << 15;
        const ROUTE_UNLESS_BG_FOCUSED = 1 << 16;
        const ROUTE_FROM_ROOT_WINDOW = 1 << 17;
        const TOOLTIP = 1 << 18;
    }
}
