//! The Enhancement Suite in one import (port of `include/vangui/vg_modules.h`).
//!
//! Every module has its own path (`vangui::app::notify`, `vangui::widgets::gizmo`,
//! ...); `use vangui::modules::*;` brings the public types and free functions
//! of all of them into scope, in the order the C++ umbrella header includes
//! them. Most module functions are methods of [`Context`](crate::Context) and
//! need no import at all.
//!
//!   app/      command palette, console, banners, notifications, dialogs,
//!             shortcuts, perf HUD, inspector
//!   widgets/  property / data grids, node graph, curve editor, timeline, gizmo,
//!             hex editor, drop zones, forms, panels, charts, extras
//!   draw/     vector paths / SVG, the icon set, effects
//!   text/     markdown / rich text, i18n
//!   style/    themes, theme engine, style sheets, theme editor
//!   anim/     keyframe clips          util/   settings, signals, undo, threads
//!   vui/      declarative UI
//!
//! All module state is per context, never global. (`util::settings` and
//! `style::theme` only add `Context` methods, so they have nothing to import.)

#![allow(ambiguous_glob_reexports)]

pub use crate::anim::motion::*;
pub use crate::widgets::loading::*;
pub use crate::app::notify::*;
pub use crate::app::command_palette::*;
pub use crate::app::console::*;
pub use crate::widgets::property_grid::*;
pub use crate::widgets::data_grid::*;
pub use crate::widgets::node_graph::*;
pub use crate::widgets::curve_editor::*;
pub use crate::widgets::gizmo::*;
pub use crate::widgets::gizmo3d::*;
pub use crate::widgets::hex_editor::*;
pub use crate::app::banners::*;
pub use crate::util::signals::*;
pub use crate::widgets::dropzone::*;
pub use crate::widgets::forms::*;
pub use crate::text::markdown::*;
pub use crate::draw::vector::*;
pub use crate::draw::path::*;
pub use crate::effects::*;
pub use crate::style::engine::*;
pub use crate::widgets::panels::*;
pub use crate::text::i18n::*;
pub use crate::vui::*;
pub use crate::vui::doc::*;
pub use crate::anim::keyframes::*;
pub use crate::app::shortcuts::*;
pub use crate::app::perf_hud::*;
pub use crate::draw::svg::*;
pub use crate::draw::icons::*;
pub use crate::draw::icon_set::*;
pub use crate::widgets::plot::*;
pub use crate::app::shorthand::*;
pub use crate::widgets::touch::*;
pub use crate::widgets::extras_1x::*;
pub use crate::util::thread::*;
pub use crate::widgets::layout_views::*;
pub use crate::util::objects::*;
pub use crate::app::app_objects::*;
pub use crate::app::gallery::*;
pub use crate::oneliners::*;
