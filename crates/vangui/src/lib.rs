//! # VanGUI-RS
//!
//! An immediate-mode GUI with no global state and no dependencies: an embedded
//! font, the application layer, 22 platform and renderer backends
//! ([`backends`]) and a CPU renderer ([`software`]) in one crate, ported from
//! the C++ VanGUI 2.0 library. Output is bit-compatible: for the same calls
//! the draw lists hold the same vertices, and the software renderer produces
//! the same pixels (proven by the golden tests against the C++ library).
//!
//! A whole program is one call ([`run`]; [`App`] sets the size and a setup
//! step):
//!
//! ```no_run
//! fn main() -> Result<(), String> {
//!     let mut name = String::from("Ada");
//!     vangui::run("Hello", move |ui| {
//!         ui.text(format!("Hello, {name}!"));
//!         ui.input_text("Name", &mut name);
//!         if ui.button("Quit") { ui.close_app(); }
//!     })
//! }
//! ```
//!
//! A program with its own loop drives a [`Context`] directly:
//!
//! ```
//! use vangui::{Context, Vec2, Cond};
//!
//! let mut ctx = Context::new();
//! ctx.set_fixed_delta_time(1.0 / 60.0);
//! ctx.set_display_size(Vec2::new(800.0, 600.0));
//! let mut vsync = true;
//! ctx.new_frame();
//! ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::FirstUseEver);
//! if ctx.begin("Settings") {
//!     ctx.checkbox("VSync", &mut vsync);
//!     if ctx.button("Reset") { vsync = true; }
//! }
//! ctx.end();
//! ctx.render();
//! let draw_data = ctx.draw_data();
//! assert!(draw_data.total_vtx_count > 0);
//! ```
//!
//! Mapping from C++: `vg::create_context()` → [`Context::new`]; every free
//! function `vg::name(...)` acting on the current context → the method
//! `ctx.name(...)`; `VgVec2` → [`Vec2`], `VgColor` → [`Color`], `VgDrawList`
//! → [`DrawList`]; flag enums → bit-flag structs with SCREAMING_CASE
//! constants (`VgWindowFlags::NoTitleBar` → [`WindowFlags::NO_TITLE_BAR`]).
//! C++ default arguments: the method of the C++ name takes only the required
//! arguments (`ctx.button("Save")`) and `name_with` takes every argument in
//! the C++ order (`ctx.button_with("Save", Vec2::new(120.0, 0.0))`).
//! The README maps every C++ file to its Rust module.

#![forbid(unsafe_op_in_unsafe_fn)]
#![allow(clippy::too_many_arguments, clippy::new_without_default)]

// The backends and the CPU renderer name the core by its crate name, as an
// application does: `vangui::...` paths work inside the crate too.
extern crate self as vangui;

pub mod anim;
pub mod app;
pub mod audio;
pub mod backends;
pub mod core;
pub mod docking;
pub mod draw;
pub mod effects;
pub mod keyinput;
pub mod modules;
pub mod nav;
pub mod oneliners;
pub mod platform;
pub mod scope;
pub mod software;
pub mod style;
pub mod tables;
pub mod testing;
pub mod text;
pub mod util;
pub mod van;
pub mod van_kit;
pub mod video;
pub mod vui;
pub mod widgets;

pub use crate::core::config::{Config, Metrics, VERSION_MAJOR, VERSION_MINOR, VERSION_NUM, VERSION_PATCH, VERSION_STR};
pub use crate::core::context::{ClipboardGetFn, Context, DrawTarget, SizeCallback, SizeCallbackData, TextFn};
pub use crate::core::flags::*;
pub use crate::core::id::{hash_bytes, hash_int, hash_ptr, hash_str};
pub use crate::core::input::get_key_name;
pub use crate::core::input_types::{
    Event, EventType, GamepadAxis, GamepadButton, GamepadState, InputState, Key, ModFlags, MouseButton, MouseCursor,
    TouchPoint, INVALID_POS,
};
pub use crate::core::math::*;
pub use crate::core::state_storage::StateStorage;
pub use crate::core::style::{
    color_convert_float4_to_u32, color_convert_hsl_to_rgb, color_convert_hsv_to_rgb, color_convert_rgb_to_hsl,
    color_convert_rgb_to_hsv, color_convert_u32_to_float4, style_derive_extra_colors,
};
pub use crate::core::style_types::{Dir, Style, StyleColor, StyleColorTable, StyleVar};
pub use crate::core::types::{dot, length_sq, vec2, Color, DrawIdx, DrawVert, Id, Rect, TextureId, Vec2, Vec4};
pub use crate::core::viewport::{PlatformIO, PlatformMonitor, Viewport, ViewportFlags, MAIN_VIEWPORT_ID};
pub use crate::core::window_state::WindowClass;
pub use crate::docking::{DockDir, DockNodeFlags};
pub use crate::core::compat::{color_from_hsv, get_shortcut_label, MouseSource, Payload};
pub use crate::keyinput::{gamepad_button_from_string, gamepad_button_name, keyinput_chord_from_string, keyinput_chord_to_string, KeyInputBinding};
pub use crate::core::window_state::WinIdx;
pub use crate::oneliners::{load_wav, open_video, static_id, video_frame, ColumnDef, ColumnRenderFn, ComboEnum, IdSource, InputValue, StyleBuilder, StyleOverride};
pub use crate::scope::Scope;
pub use crate::backends::app::{run, App};
pub use crate::draw::draw_list::{BlurRequest, DrawCallback, DrawCmd, DrawData, DrawFlags, DrawList, DrawListFlags, DrawListSplitter, SamplerFilter, UserCallback};
pub use crate::text::font::{
    FontAtlas, FontAtlasFlags, FontAtlasRect, FontAtlasRectId, FontConfig, FontError, FontFlags, FontRasterizer, Glyph,
    GlyphRangesBuilder, TextureFormat, TextureStatus, FONT_ATLAS_RECT_INVALID,
};

#[cfg(test)]
mod cpp_tests;
