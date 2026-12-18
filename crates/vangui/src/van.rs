//! The fluent facade (port of `include/vangui/van.h`, the 1.x `van::` API):
//! one short module, RAII scopes, option structs and chaining on widget
//! results.
//!
//! ```
//! use vangui::van::{self, ButtonOpts, WindowOpts};
//! # use vangui::{Context, Vec2};
//! # let mut ctx = Context::new();
//! # ctx.set_display_size(Vec2::new(800.0, 600.0));
//! # ctx.new_frame();
//! # let (mut vsync, mut volume, mut open) = (true, 50.0f32, true);
//! {
//!     let mut w = van::window_with(&mut ctx, "Settings", WindowOpts { size: Vec2::new(420.0, 300.0), ..Default::default() });
//!     if w.is_open() {
//!         van::row(&mut w, |ctx| {
//!             van::button_with(ctx, "Save", ButtonOpts { primary: true, ..Default::default() }).on_click(|| { /* save() */ });
//!             van::button(ctx, "Cancel").on_click(|| open = false);
//!         });
//!         van::checkbox(&mut w, "V-Sync", &mut vsync);
//!         van::slider(&mut w, "Volume", &mut volume, 0.0, 100.0).tooltip(&mut w, "Master volume");
//!     }
//! } // end() runs here
//! # ctx.render();
//! ```
//!
//! C++ → Rust: every function takes the context first (there is no current
//! context); a `Scope` dereferences to the context, so nested calls pass the
//! scope (`&mut w`). [`Response`] is a plain value: its context-reading
//! helpers take the context (`.tooltip(ctx, "..")`, `.hovered(ctx)`).
//! Overloads become generic functions where the parameters agree
//! ([`slider`], [`drag`], [`input`], [`property`], [`style_color`],
//! [`style_var`], [`id`], [`color_edit`], [`range_slider`]) and suffixed
//! names where they do not (`selectable_value` / `selectable_toggle`,
//! `menu_item_toggle`, `combo_items` / `combo_zero_separated`, `table_col_index`,
//! `empty_state_icon`, `glide_int`, `load_theme_named`, `markdown_with_links`,
//! `async_run` / `async_then` / `async_with`, `slider_fmt`, `property_f32`,
//! `property_i32`). `begin_node(id, &pos)` writes the dragged position back
//! at `end_node()` in C++; here [`node_end`] returns it, or [`node`] wraps
//! both. The row / column cursor is thread-local, as in C++.

use std::cell::RefCell;

use crate::anim::motion::{PowerMode, Quality as AnimQuality, TransitionParams as AnimTransitionParams};
use crate::app::app_objects::{Console as AppConsole, DataGridModel as AppDataGridModel, HexEditor as AppHexEditor, LogLevel as AppLogLevel,
                              Repl as AppRepl, Toolbar as AppToolbar};
use crate::app::banners::BannerType as AppBannerType;
use crate::core::context::Context;
use crate::core::flags::{ChildFlags, ColorEditFlags, ComboFlags, Cond, InputTextFlags, SelectableFlags, TabBarFlags, TabItemFlags, WindowFlags};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color as VgColor, Id as VgId, TextureId, Vec2 as VgVec2, Vec4 as VgVec4};
use crate::draw::icon_set::{Icon, IconMorph, IconMotion, IconParams as VgIconParams, IconStyle as VgIconStyle};
use crate::oneliners::IdSource;
use crate::scope::{pop_style_color_1, pop_style_var_1, Scope};
use crate::style::presets::ThemeId as VgThemeId;
use crate::tables::{TableColumnFlags, TableFlags, TableRowFlags};
use crate::util::objects::{CommandStack as VgCommandStack, Connection as VgConnection, Describe, Reflector as VgReflector,
                           Settings as VgSettings, Signal as VgSignal, StringCatalog as VgStringCatalog, UndoStack as VgUndoStack};
use crate::util::thread::Future;
use crate::widgets::data_grid::DataGridColumn as VgDataGridColumn;
use crate::widgets::extras_1x::Tags as VgTags;
use crate::widgets::forms::{Date as VgDate, Time as VgTime};
use crate::widgets::gizmo::{GizmoOp as VgGizmoOp, GizmoOptions as VgGizmoOptions, GizmoPart as VgGizmoPart, GizmoSpace as VgGizmoSpace,
                            GizmoTransform2D, ViewCubeFlags};
use crate::widgets::layout_views::{ListModel as VgListModel, TreeModel as VgTreeModel};
use crate::widgets::loading::BusyState as VgBusyState;
use crate::widgets::node_graph::NodeGraphHandle;
use crate::widgets::plot::{CurvePoint as VgCurvePoint, GradientStop as VgGradientStop};
use crate::widgets::touch::{CanvasView as VgCanvasView, Swipe as VgSwipe, SwipeAction as VgSwipeAction};

pub type Vec2 = VgVec2;
pub type Vec4 = VgVec4;
pub type Color = VgColor;
pub type Id = VgId;

/// "Use the current theme" colour (`vg::k_color_auto`).
const AUTO: VgColor = VgColor(0);

// ---------------------------------------------------------------------------
// The row / column cursor (thread-local, like the C++ facade)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct LayFrame {
    row: bool,
    first: bool,
}

struct LayStack {
    frames: [LayFrame; 32],
    count: i32,
}

thread_local! {
    static LAY: RefCell<LayStack> = const { RefCell::new(LayStack { frames: [LayFrame { row: false, first: false }; 32], count: 0 }) };
}

pub(crate) fn lay_push(row: bool) {
    LAY.with(|s| {
        let mut s = s.borrow_mut();
        if s.count < 32 {
            let n = s.count as usize;
            s.frames[n] = LayFrame { row, first: true };
        }
        s.count += 1; // deeper levels are counted so pops stay balanced
    });
}

pub(crate) fn lay_pop() {
    LAY.with(|s| {
        let mut s = s.borrow_mut();
        if s.count > 0 {
            s.count -= 1;
        }
    });
}

/// Call before each item: inside [`row`] it puts the item on the same line.
fn lay_item(ctx: &mut Context) {
    let same_line = LAY.with(|s| {
        let mut s = s.borrow_mut();
        if s.count == 0 || s.count > 32 {
            return false;
        }
        let n = (s.count - 1) as usize;
        let f = &mut s.frames[n];
        let same = f.row && !f.first;
        f.first = false;
        same
    });
    if same_line {
        ctx.same_line();
    }
}

/// A `Vec4` (0..1 components; NaN becomes 0) as a colour.
fn to_color(c: VgVec4) -> VgColor {
    let unit = |v: f32| if v >= 0.0 { if v <= 1.0 { v } else { 1.0 } } else { 0.0 };
    VgColor::from_float(unit(c.x), unit(c.y), unit(c.z), unit(c.w))
}

/// A colour argument: a [`Color`] or a `Vec4` (0..1, clamped).
pub trait IntoColor {
    fn into_color(self) -> VgColor;
}
impl IntoColor for VgColor {
    fn into_color(self) -> VgColor { self }
}
impl IntoColor for VgVec4 {
    fn into_color(self) -> VgColor { to_color(self) }
}

// ---------------------------------------------------------------------------
// Scopes
// ---------------------------------------------------------------------------

/// Options of [`window`] (`WindowOpts`).
pub struct WindowOpts<'a> {
    pub size: Vec2,
    pub pos: Vec2,
    pub has_pos: bool,
    pub p_open: Option<&'a mut bool>,
    pub flags: WindowFlags,
    pub cond: Cond,
}
impl Default for WindowOpts<'_> {
    fn default() -> Self {
        WindowOpts { size: Vec2::ZERO, pos: Vec2::ZERO, has_pos: false, p_open: None, flags: WindowFlags::NONE, cond: Cond::FirstUseEver }
    }
}
/// A window; `end()` runs when the scope drops (always).
///
/// Uses `o = WindowOpts::default()`; [`window_with`] takes every argument.
pub fn window<'c>(ctx: &'c mut Context, title: &str) -> Scope<'c> { window_with(ctx, title, WindowOpts::default()) }
/// [`window`] with every argument.
///
/// A window; `end()` runs when the scope drops (always).
pub fn window_with<'c>(ctx: &'c mut Context, title: &str, o: WindowOpts<'_>) -> Scope<'c> {
    lay_item(ctx);
    if o.size.x != 0.0 || o.size.y != 0.0 {
        ctx.set_next_window_size_with(o.size, o.cond);
    }
    if o.has_pos {
        ctx.set_next_window_pos(o.pos, o.cond);
    }
    let open = ctx.begin_with(title, o.p_open, o.flags);
    Scope::new(ctx, open, Context::end, true)
}

/// Options of [`child`] (`ChildOpts`; border on by default).
#[derive(Clone, Copy, Debug)]
pub struct ChildOpts {
    pub size: Vec2,
    pub border: bool,
    pub window_flags: WindowFlags,
}
impl Default for ChildOpts {
    fn default() -> Self { ChildOpts { size: Vec2::ZERO, border: true, window_flags: WindowFlags::NONE } }
}
/// A child region (an empty id is "##child").
///
/// Uses `o = ChildOpts::default()`; [`child_with`] takes every argument.
pub fn child<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { child_with(ctx, id, ChildOpts::default()) }
/// [`child`] with every argument.
///
/// A child region (an empty id is "##child").
pub fn child_with<'c>(ctx: &'c mut Context, id: &str, o: ChildOpts) -> Scope<'c> {
    lay_item(ctx);
    let id = if id.is_empty() { "##child" } else { id };
    let open = ctx.begin_child_with(id, o.size, if o.border { ChildFlags::BORDERS } else { ChildFlags::NONE }, o.window_flags);
    Scope::new(ctx, open, Context::end_child, true)
}

pub fn group(ctx: &mut Context) -> Scope<'_> {
    lay_item(ctx);
    ctx.begin_group();
    Scope::new(ctx, true, Context::end_group, true)
}
/// `disabled` with the default arguments.
///
/// Uses `on = true`; [`disabled_with`] takes every argument.
pub fn disabled(ctx: &mut Context) -> Scope<'_> { disabled_with(ctx, true) }
/// [`disabled`] with every argument.
pub fn disabled_with(ctx: &mut Context, on: bool) -> Scope<'_> {
    ctx.begin_disabled_with(on);
    Scope::new(ctx, true, Context::end_disabled, true)
}
/// `popup` with the default arguments.
///
/// Uses `f = WindowFlags::NONE`; [`popup_with`] takes every argument.
pub fn popup<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { popup_with(ctx, id, WindowFlags::NONE) }
/// [`popup`] with every argument.
pub fn popup_with<'c>(ctx: &'c mut Context, id: &str, f: WindowFlags) -> Scope<'c> {
    let open = ctx.begin_popup_with(id, f);
    Scope::new(ctx, open, Context::end_popup, false)
}
/// `modal` with the default arguments.
///
/// Uses `p_open = None`, `f = WindowFlags::NONE`; [`modal_with`] takes every argument.
pub fn modal<'c>(ctx: &'c mut Context, title: &str) -> Scope<'c> { modal_with(ctx, title, None, WindowFlags::NONE) }
/// [`modal`] with every argument.
pub fn modal_with<'c>(ctx: &'c mut Context, title: &str, p_open: Option<&mut bool>, f: WindowFlags) -> Scope<'c> {
    let open = ctx.begin_popup_modal_with(title, p_open, f);
    Scope::new(ctx, open, Context::end_popup, false)
}
/// `menu` with the default arguments.
///
/// Uses `enabled = true`; [`menu_with`] takes every argument.
pub fn menu<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c> { menu_with(ctx, label, true) }
/// [`menu`] with every argument.
pub fn menu_with<'c>(ctx: &'c mut Context, label: &str, enabled: bool) -> Scope<'c> {
    let open = ctx.begin_menu_with(label, enabled);
    Scope::new(ctx, open, Context::end_menu, false)
}
pub fn menu_bar(ctx: &mut Context) -> Scope<'_> {
    let o = ctx.begin_menu_bar();
    Scope::new(ctx, o, Context::end_menu_bar, false)
}
pub fn main_menu_bar(ctx: &mut Context) -> Scope<'_> {
    let o = ctx.begin_main_menu_bar();
    Scope::new(ctx, o, Context::end_main_menu_bar, false)
}
/// `tab_bar` with the default arguments.
///
/// Uses `f = TabBarFlags::NONE`; [`tab_bar_with`] takes every argument.
pub fn tab_bar<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { tab_bar_with(ctx, id, TabBarFlags::NONE) }
/// [`tab_bar`] with every argument.
pub fn tab_bar_with<'c>(ctx: &'c mut Context, id: &str, f: TabBarFlags) -> Scope<'c> {
    let o = ctx.begin_tab_bar_with(id, f);
    Scope::new(ctx, o, Context::end_tab_bar, false)
}
/// `tab` with the default arguments.
///
/// Uses `p_open = None`, `f = TabItemFlags::NONE`; [`tab_with`] takes every argument.
pub fn tab<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c> { tab_with(ctx, label, None, TabItemFlags::NONE) }
/// [`tab`] with every argument.
pub fn tab_with<'c>(ctx: &'c mut Context, label: &str, p_open: Option<&mut bool>, f: TabItemFlags) -> Scope<'c> {
    let o = ctx.begin_tab_item_with(label, p_open, f);
    Scope::new(ctx, o, Context::end_tab_item, false)
}
pub fn tooltip(ctx: &mut Context) -> Scope<'_> {
    let o = ctx.begin_tooltip();
    Scope::new(ctx, o, Context::end_tooltip, false)
}
/// A combo popup scope (`combo(label, preview, flags)`).
///
/// Uses `f = ComboFlags::NONE`; [`combo_with`] takes every argument.
pub fn combo<'c>(ctx: &'c mut Context, label: &str, preview: &str) -> Scope<'c> { combo_with(ctx, label, preview, ComboFlags::NONE) }
/// [`combo`] with every argument.
///
/// A combo popup scope (`combo(label, preview, flags)`).
pub fn combo_with<'c>(ctx: &'c mut Context, label: &str, preview: &str, f: ComboFlags) -> Scope<'c> {
    let o = ctx.begin_combo_with(label, preview, f);
    Scope::new(ctx, o, Context::end_combo, false)
}
/// `list_box` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`list_box_with`] takes every argument.
pub fn list_box<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c> { list_box_with(ctx, label, Vec2::ZERO) }
/// [`list_box`] with every argument.
pub fn list_box_with<'c>(ctx: &'c mut Context, label: &str, size: Vec2) -> Scope<'c> {
    let o = ctx.begin_list_box_with(label, size);
    Scope::new(ctx, o, Context::end_list_box, false)
}

/// Options of [`table`] (`TableOpts`; borders and row backgrounds by default).
#[derive(Clone, Copy, Debug)]
pub struct TableOpts {
    pub flags: TableFlags,
    pub outer_size: Vec2,
}
impl Default for TableOpts {
    fn default() -> Self { TableOpts { flags: TableFlags::BORDERS | TableFlags::ROW_BG, outer_size: Vec2::ZERO } }
}
/// A table (open only when `columns > 0` and visible).
///
/// Uses `o = TableOpts::default()`; [`table_with`] takes every argument.
pub fn table<'c>(ctx: &'c mut Context, id: &str, columns: i32) -> Scope<'c> { table_with(ctx, id, columns, TableOpts::default()) }
/// [`table`] with every argument.
///
/// A table (open only when `columns > 0` and visible).
pub fn table_with<'c>(ctx: &'c mut Context, id: &str, columns: i32, o: TableOpts) -> Scope<'c> {
    lay_item(ctx);
    let open = columns > 0 && ctx.begin_table_with(id, columns, o.flags, o.outer_size, 0.0);
    Scope::new(ctx, open, Context::end_table, false)
}
/// `table_setup` with the default arguments.
///
/// Uses `f = TableColumnFlags::NONE`; [`table_setup_with`] takes every argument.
pub fn table_setup(ctx: &mut Context, label: &str) { table_setup_with(ctx, label, TableColumnFlags::NONE) }
/// [`table_setup`] with every argument.
pub fn table_setup_with(ctx: &mut Context, label: &str, f: TableColumnFlags) { ctx.table_setup_column_with(label, f, 0.0, VgId::NONE); }
pub fn table_headers(ctx: &mut Context) { ctx.table_headers_row(); }
/// `table_row` with the default arguments.
///
/// Uses `min_height = 0.0`; [`table_row_with`] takes every argument.
pub fn table_row(ctx: &mut Context) { table_row_with(ctx, 0.0) }
/// [`table_row`] with every argument.
pub fn table_row_with(ctx: &mut Context, min_height: f32) { ctx.table_next_row_with(TableRowFlags::NONE, min_height); }
pub fn table_col(ctx: &mut Context) -> bool { ctx.table_next_column() }
/// `table_col(int index)`.
pub fn table_col_index(ctx: &mut Context, index: i32) -> bool { ctx.table_set_column_index(index) }

pub fn tree<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c> {
    lay_item(ctx);
    let o = ctx.tree_node(label);
    Scope::new(ctx, o, Context::tree_pop, false)
}

pub fn style_color(ctx: &mut Context, idx: StyleColor, col: impl IntoColor) -> Scope<'_> {
    ctx.push_style_color(idx, col.into_color());
    Scope::new(ctx, true, pop_style_color_1, true)
}
/// A style variable value: `f32` or `Vec2`.
pub trait StyleVarValue {
    fn push(self, ctx: &mut Context, idx: StyleVar);
}
impl StyleVarValue for f32 {
    fn push(self, ctx: &mut Context, idx: StyleVar) { ctx.push_style_var(idx, self); }
}
impl StyleVarValue for VgVec2 {
    fn push(self, ctx: &mut Context, idx: StyleVar) { ctx.push_style_var_vec2(idx, self); }
}
pub fn style_var(ctx: &mut Context, idx: StyleVar, v: impl StyleVarValue) -> Scope<'_> {
    v.push(ctx, idx);
    Scope::new(ctx, true, pop_style_var_1, true)
}
/// A pushed ID: a string, an `i32` or a pointer.
pub fn id<'c, I: IdSource + ?Sized>(ctx: &'c mut Context, s: &I) -> Scope<'c> {
    s.push_onto(ctx);
    Scope::new(ctx, true, Context::pop_id, true)
}
pub fn item_width(ctx: &mut Context, w: f32) -> Scope<'_> {
    ctx.push_item_width(w);
    Scope::new(ctx, true, Context::pop_item_width, true)
}
pub fn indent(ctx: &mut Context) -> Scope<'_> {
    ctx.indent();
    Scope::with_arg(ctx, true, Context::unindent_with, 0.0, true)
}

// ---------------------------------------------------------------------------
// Response
// ---------------------------------------------------------------------------

/// What a widget returns: did it fire? Chains. The hover / tooltip helpers
/// describe the last item, so use them right away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct Response {
    fired: bool,
}

impl Response {
    pub fn new(fired: bool) -> Response { Response { fired } }
    pub fn clicked(&self) -> bool { self.fired }
    pub fn changed(&self) -> bool { self.fired }
    pub fn hovered(&self, ctx: &Context) -> bool { ctx.is_item_hovered() }
    pub fn active(&self, ctx: &Context) -> bool { ctx.is_item_active() }
    pub fn on_click(self, f: impl FnOnce()) -> Self {
        if self.fired {
            f();
        }
        self
    }
    pub fn on_change(self, f: impl FnOnce()) -> Self {
        if self.fired {
            f();
        }
        self
    }
    pub fn on_hover(self, ctx: &Context, f: impl FnOnce()) -> Self {
        if self.hovered(ctx) {
            f();
        }
        self
    }
    /// Tooltip for the item when hovered (an empty tip shows nothing).
    pub fn tooltip(self, ctx: &mut Context, tip: &str) -> Self {
        if !tip.is_empty() && ctx.is_item_hovered() {
            ctx.set_tooltip(tip);
        }
        self
    }
}

impl From<Response> for bool {
    fn from(r: Response) -> bool { r.fired }
}

// ---------------------------------------------------------------------------
// Buttons, toggles, selection
// ---------------------------------------------------------------------------

/// Options of [`button`] (`ButtonOpts`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ButtonOpts<'a> {
    pub size: Vec2,
    pub primary: bool,
    pub disabled: bool,
    pub tooltip: Option<&'a str>,
}
/// `button` with the default arguments.
///
/// Uses `o = ButtonOpts::default()`; [`button_with`] takes every argument.
pub fn button(ctx: &mut Context, label: &str) -> Response { button_with(ctx, label, ButtonOpts::default()) }
/// [`button`] with every argument.
pub fn button_with(ctx: &mut Context, label: &str, o: ButtonOpts<'_>) -> Response {
    lay_item(ctx);
    if o.disabled {
        ctx.begin_disabled();
    }
    if o.primary {
        let accent = ctx.style().colors[StyleColor::ButtonActive];
        ctx.push_style_color(StyleColor::Button, accent);
        ctx.push_style_color(StyleColor::ButtonHovered, accent);
        ctx.push_style_color(StyleColor::Text, VgColor::rgba(255, 255, 255, 255));
    }
    let c = ctx.button_with(label, o.size);
    if o.primary {
        ctx.pop_style_color_with(3);
    }
    if o.disabled {
        ctx.end_disabled();
    }
    let r = Response::new(c);
    match o.tooltip {
        Some(t) => r.tooltip(ctx, t),
        None => r,
    }
}
pub fn small_button(ctx: &mut Context, label: &str) -> Response {
    lay_item(ctx);
    Response::new(ctx.small_button(label))
}
pub fn checkbox(ctx: &mut Context, label: &str, v: &mut bool) -> Response {
    lay_item(ctx);
    Response::new(ctx.checkbox(label, v))
}
pub fn radio(ctx: &mut Context, label: &str, v: &mut i32, btn: i32) -> Response {
    lay_item(ctx);
    let c = ctx.radio_button(label, *v == btn);
    if c {
        *v = btn;
    }
    Response::new(c)
}
pub fn selectable(ctx: &mut Context, label: &str) -> Response {
    lay_item(ctx);
    Response::new(ctx.selectable(label))
}
/// Selected state by value (`selectable(label, bool&&, size)`).
pub fn selectable_value(ctx: &mut Context, label: &str, selected: bool, size: Vec2) -> Response {
    lay_item(ctx);
    Response::new(ctx.selectable_with(label, selected, SelectableFlags::NONE, size))
}
/// Toggles `selected` on click (`selectable(label, bool&)`).
pub fn selectable_toggle(ctx: &mut Context, label: &str, selected: &mut bool) -> Response {
    lay_item(ctx);
    Response::new(ctx.selectable_toggle(label, selected, SelectableFlags::NONE, Vec2::ZERO))
}

/// Options of [`menu_item`] (`MenuItemOpts`; enabled by default).
#[derive(Clone, Copy, Debug)]
pub struct MenuItemOpts<'a> {
    pub shortcut: Option<&'a str>,
    pub enabled: bool,
    pub selected: bool,
}
impl Default for MenuItemOpts<'_> {
    fn default() -> Self { MenuItemOpts { shortcut: None, enabled: true, selected: false } }
}
/// `menu_item` with the default arguments.
///
/// Uses `o = MenuItemOpts::default()`; [`menu_item_with`] takes every argument.
pub fn menu_item(ctx: &mut Context, label: &str) -> Response { menu_item_with(ctx, label, MenuItemOpts::default()) }
/// [`menu_item`] with every argument.
pub fn menu_item_with(ctx: &mut Context, label: &str, o: MenuItemOpts<'_>) -> Response {
    Response::new(ctx.menu_item_with(label, o.shortcut.unwrap_or(""), o.selected, o.enabled))
}
/// A menu item toggling `checked` (`menu_item(label, bool&, shortcut)`).
pub fn menu_item_toggle(ctx: &mut Context, label: &str, checked: &mut bool, shortcut: Option<&str>) -> Response {
    Response::new(ctx.menu_item_toggle(label, shortcut.unwrap_or(""), checked, true))
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// The numbers the generic value widgets take: `f32` and `i32` (the C++ overloads).
pub trait Number: Copy {
    fn slider(ctx: &mut Context, label: &str, v: &mut Self, mn: Self, mx: Self) -> bool;
    fn drag(ctx: &mut Context, label: &str, v: &mut Self, speed: f32, mn: Self, mx: Self) -> bool;
    fn input(ctx: &mut Context, label: &str, v: &mut Self) -> bool;
    fn property(ctx: &mut Context, label: &str, v: &mut Self, mn: Self, mx: Self) -> bool;
    fn range_slider(ctx: &mut Context, label: &str, lo: &mut Self, hi: &mut Self, mn: Self, mx: Self) -> bool;
    fn in_range(v: Self, lo: Self, hi: Self) -> bool;
    const ZERO: Self;
}
impl Number for f32 {
    fn slider(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32) -> bool {
        ctx.slider_float(label, v, mn, mx)
    }
    fn drag(ctx: &mut Context, label: &str, v: &mut f32, speed: f32, mn: f32, mx: f32) -> bool {
        ctx.drag_float_with(label, v, speed, mn, mx, "%.3f", crate::core::flags::SliderFlags::NONE)
    }
    fn input(ctx: &mut Context, label: &str, v: &mut f32) -> bool { ctx.input_float(label, v) }
    fn property(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32) -> bool { ctx.property_float_with(label, v, mn, mx, "%.3f") }
    fn range_slider(ctx: &mut Context, label: &str, lo: &mut f32, hi: &mut f32, mn: f32, mx: f32) -> bool {
        ctx.slider_range(label, lo, hi, mn, mx)
    }
    fn in_range(v: f32, lo: f32, hi: f32) -> bool { crate::widgets::layout_views::valid_in_range(v, lo, hi) }
    const ZERO: f32 = 0.0;
}
impl Number for i32 {
    fn slider(ctx: &mut Context, label: &str, v: &mut i32, mn: i32, mx: i32) -> bool {
        ctx.slider_int(label, v, mn, mx)
    }
    fn drag(ctx: &mut Context, label: &str, v: &mut i32, speed: f32, mn: i32, mx: i32) -> bool {
        ctx.drag_int_with(label, v, speed, mn, mx, "%d", crate::core::flags::SliderFlags::NONE)
    }
    fn input(ctx: &mut Context, label: &str, v: &mut i32) -> bool { ctx.input_int(label, v) }
    fn property(ctx: &mut Context, label: &str, v: &mut i32, mn: i32, mx: i32) -> bool { ctx.property_int_with(label, v, mn, mx) }
    fn range_slider(ctx: &mut Context, label: &str, lo: &mut i32, hi: &mut i32, mn: i32, mx: i32) -> bool {
        ctx.slider_range_int(label, lo, hi, mn, mx)
    }
    fn in_range(v: i32, lo: i32, hi: i32) -> bool { crate::widgets::layout_views::valid_in_range(v, lo, hi) }
    const ZERO: i32 = 0;
}

/// Slider (`slider(label, float&, mn, mx)` with "%.3f" / `slider(label, int&, mn, mx)`).
pub fn slider<T: Number>(ctx: &mut Context, label: &str, v: &mut T, mn: T, mx: T) -> Response {
    lay_item(ctx);
    Response::new(T::slider(ctx, label, v, mn, mx))
}
/// Float slider with a printf format (`slider(label, float&, mn, mx, fmt)`).
pub fn slider_fmt(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> Response {
    lay_item(ctx);
    Response::new(ctx.slider_float_with(label, v, mn, mx, fmt, crate::core::flags::SliderFlags::NONE))
}
/// Drag (C++ defaults: speed 1, no range).
pub fn drag<T: Number>(ctx: &mut Context, label: &str, v: &mut T, speed: f32, mn: T, mx: T) -> Response {
    lay_item(ctx);
    Response::new(T::drag(ctx, label, v, speed, mn, mx))
}
pub fn input<T: Number>(ctx: &mut Context, label: &str, v: &mut T) -> Response {
    lay_item(ctx);
    Response::new(T::input(ctx, label, v))
}
/// `input_text` with the default arguments.
///
/// Uses `f = InputTextFlags::NONE`; [`input_text_with`] takes every argument.
pub fn input_text(ctx: &mut Context, label: &str, s: &mut String) -> Response { input_text_with(ctx, label, s, InputTextFlags::NONE) }
/// [`input_text`] with every argument.
pub fn input_text_with(ctx: &mut Context, label: &str, s: &mut String, f: InputTextFlags) -> Response {
    lay_item(ctx);
    Response::new(ctx.input_text_with(label, s, f))
}
/// A colour [`color_edit`] edits: `Vec4` (0..1) or [`Color`].
pub trait ColorValue {
    fn edit(&mut self, ctx: &mut Context, label: &str, f: ColorEditFlags) -> bool;
}
impl ColorValue for VgVec4 {
    fn edit(&mut self, ctx: &mut Context, label: &str, f: ColorEditFlags) -> bool {
        let mut v = [self.x, self.y, self.z, self.w];
        let changed = ctx.color_edit4_with(label, &mut v, f);
        if changed {
            *self = VgVec4::new(v[0], v[1], v[2], v[3]);
        }
        changed
    }
}
impl ColorValue for VgColor {
    fn edit(&mut self, ctx: &mut Context, label: &str, f: ColorEditFlags) -> bool {
        let mut v = [self.r() as f32 / 255.0, self.g() as f32 / 255.0, self.b() as f32 / 255.0, self.a() as f32 / 255.0];
        let changed = ctx.color_edit4_with(label, &mut v, f);
        if changed {
            *self = VgColor::from_float(v[0], v[1], v[2], v[3]);
        }
        changed
    }
}
/// `color_edit` with the default arguments.
///
/// Uses `f = ColorEditFlags::NONE`; [`color_edit_with`] takes every argument.
pub fn color_edit(ctx: &mut Context, label: &str, c: &mut impl ColorValue) -> Response { color_edit_with(ctx, label, c, ColorEditFlags::NONE) }
/// [`color_edit`] with every argument.
pub fn color_edit_with(ctx: &mut Context, label: &str, c: &mut impl ColorValue, f: ColorEditFlags) -> Response {
    lay_item(ctx);
    Response::new(c.edit(ctx, label, f))
}
/// Combo over an item list (`combo(label, current, items, count)`).
pub fn combo_items(ctx: &mut Context, label: &str, current: &mut i32, items: &[&str]) -> Response {
    lay_item(ctx);
    Response::new(!items.is_empty() && ctx.combo(label, current, items))
}
/// Items separated by '\0', ended by an empty item: "One\0Two\0Three\0"
/// (`combo(label, current, zero_separated)`).
pub fn combo_zero_separated(ctx: &mut Context, label: &str, current: &mut i32, zero_separated: &str) -> Response {
    lay_item(ctx);
    let mut items: Vec<&str> = Vec::new();
    for item in zero_separated.split('\0') {
        if item.is_empty() || items.len() >= 4096 {
            break;
        }
        items.push(item);
    }
    Response::new(ctx.combo(label, current, &items))
}

// ---------------------------------------------------------------------------
// Text and layout
// ---------------------------------------------------------------------------

pub fn text(ctx: &mut Context, s: &str) {
    lay_item(ctx);
    ctx.text_unformatted(s);
}
pub fn text_colored(ctx: &mut Context, col: impl IntoColor, s: &str) {
    lay_item(ctx);
    ctx.push_style_color(StyleColor::Text, col.into_color());
    ctx.text_unformatted(s);
    ctx.pop_style_color();
}
pub fn text_disabled(ctx: &mut Context, s: &str) {
    lay_item(ctx);
    let c = ctx.style().colors[StyleColor::TextDisabled];
    ctx.push_style_color(StyleColor::Text, c);
    ctx.text_unformatted(s);
    ctx.pop_style_color();
}
pub fn heading(ctx: &mut Context, s: &str) {
    lay_item(ctx);
    ctx.separator_text(s);
}
pub fn bullet(ctx: &mut Context, s: &str) {
    lay_item(ctx);
    ctx.bullet();
    ctx.same_line();
    ctx.text_unformatted(s);
}
pub fn separator(ctx: &mut Context) { ctx.separator(); }
pub fn spacing(ctx: &mut Context) { ctx.spacing(); }
/// `same_line(off = 0, gap = -1)`.
///
/// Uses `off = 0.0`, `gap = -1.0`; [`same_line_with`] takes every argument.
pub fn same_line(ctx: &mut Context) { same_line_with(ctx, 0.0, -1.0) }
/// [`same_line`] with every argument.
///
/// `same_line(off = 0, gap = -1)`.
pub fn same_line_with(ctx: &mut Context, off: f32, gap: f32) { ctx.same_line_with(off, gap); }
pub fn new_line(ctx: &mut Context) { ctx.new_line(); }
pub fn dummy(ctx: &mut Context, size: Vec2) {
    lay_item(ctx);
    ctx.dummy(size);
}

fn end_lay_group(ctx: &mut Context) {
    lay_pop();
    ctx.end_group();
}
fn lay_group(ctx: &mut Context, row: bool) -> Scope<'_> {
    lay_item(ctx);
    ctx.begin_group();
    lay_push(row);
    // Pops the layout frame and ends the group even when the body panics.
    Scope::new(ctx, true, end_lay_group, true)
}
/// Everything submitted by `f` goes on one line.
pub fn row(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
    let mut g = lay_group(ctx, true);
    f(g.ctx());
}
/// Everything submitted by `f` is stacked (inside [`row`] for columns).
pub fn column(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
    let mut g = lay_group(ctx, false);
    f(g.ctx());
}
/// `f(ctx, i)` for i in 0..count, `columns` to a line.
pub fn grid(ctx: &mut Context, columns: i32, count: i32, mut f: impl FnMut(&mut Context, i32)) {
    let columns = columns.max(1);
    for i in 0..count {
        if i % columns != 0 {
            ctx.same_line();
        }
        f(ctx, i);
    }
}

// ---------------------------------------------------------------------------
// Result helpers (vg::expected)
// ---------------------------------------------------------------------------

pub fn on_value<T, E>(r: &Result<T, E>, f: impl FnOnce(&T)) -> &Result<T, E> {
    if let Ok(v) = r {
        f(v);
    }
    r
}
pub fn on_error<T, E>(r: &Result<T, E>, f: impl FnOnce(&E)) -> &Result<T, E> {
    if let Err(e) = r {
        f(e);
    }
    r
}
pub fn value_or<T: Clone, E>(r: &Result<T, E>, fallback: T) -> T {
    match r {
        Ok(v) => v.clone(),
        Err(_) => fallback,
    }
}

// ---------------------------------------------------------------------------
// Toasts and message boxes
// ---------------------------------------------------------------------------

pub fn toast_info(ctx: &mut Context, msg: &str) { let _ = ctx.notify_info(msg); }
pub fn toast_success(ctx: &mut Context, msg: &str) { let _ = ctx.notify_success(msg); }
pub fn toast_warning(ctx: &mut Context, msg: &str) { let _ = ctx.notify_warning(msg); }
pub fn toast_error(ctx: &mut Context, msg: &str) { let _ = ctx.notify_error(msg); }
/// An error toast when `r` failed (C++ default message "Operation failed").
///
/// Uses `msg = "Operation failed"`; [`toast_on_error_with`] takes every argument.
pub fn toast_on_error<'r, T, E>(ctx: &mut Context, r: &'r Result<T, E>) -> &'r Result<T, E> { toast_on_error_with(ctx, r, "Operation failed") }
/// [`toast_on_error`] with every argument.
///
/// An error toast when `r` failed (C++ default message "Operation failed").
pub fn toast_on_error_with<'r, T, E>(ctx: &mut Context, r: &'r Result<T, E>, msg: &str) -> &'r Result<T, E> {
    if r.is_err() {
        toast_error(ctx, msg);
    }
    r
}
pub fn confirm(ctx: &mut Context, title: &str) { ctx.open_message_box(title); }

// ---------------------------------------------------------------------------
// Small widgets
// ---------------------------------------------------------------------------

pub fn toggle(ctx: &mut Context, label: &str, v: &mut bool) -> Response {
    lay_item(ctx);
    Response::new(ctx.toggle(label, v))
}
pub fn segmented(ctx: &mut Context, id: &str, current: &mut i32, labels: &[&str]) -> Response {
    lay_item(ctx);
    Response::new(!labels.is_empty() && ctx.segmented_control(id, current, labels))
}
/// A removable chip: fires (and clears `*p_open`) when its close mark is clicked.
///
/// Uses `p_open = None`; [`chip_with`] takes every argument.
pub fn chip(ctx: &mut Context, label: &str) -> Response { chip_with(ctx, label, None) }
/// [`chip`] with every argument.
///
/// A removable chip: fires (and clears `*p_open`) when its close mark is clicked.
pub fn chip_with(ctx: &mut Context, label: &str, p_open: Option<&mut bool>) -> Response {
    lay_item(ctx);
    let mut removed = false;
    let has_close = p_open.is_some();
    ctx.chip_with(label, AUTO, if has_close { Some(&mut removed) } else { None });
    if removed {
        if let Some(p) = p_open {
            *p = false;
        }
    }
    Response::new(removed)
}
/// `badge` with the default arguments.
///
/// Uses `col = AUTO`; [`badge_with`] takes every argument.
pub fn badge(ctx: &mut Context, label: &str) { badge_with(ctx, label, AUTO) }
/// [`badge`] with every argument.
pub fn badge_with(ctx: &mut Context, label: &str, col: VgColor) {
    lay_item(ctx);
    ctx.badge_with(label, col);
}
/// The clicked item, or -1.
pub fn breadcrumb(ctx: &mut Context, items: &[&str]) -> i32 {
    lay_item(ctx);
    if items.is_empty() { -1 } else { ctx.breadcrumb(items) }
}
/// `stepper` with the default arguments.
///
/// Uses `step = 1`; [`stepper_with`] takes every argument.
pub fn stepper(ctx: &mut Context, label: &str, v: &mut i32) -> Response { stepper_with(ctx, label, v, 1) }
/// [`stepper`] with every argument.
pub fn stepper_with(ctx: &mut Context, label: &str, v: &mut i32, step: i32) -> Response {
    lay_item(ctx);
    Response::new(ctx.stepper_with(label, v, step, -2147483647, 2147483647))
}
/// Stars (an empty id is "##rating"; C++ default 5 stars).
///
/// Uses `max_stars = 5`; [`rating_with`] takes every argument.
pub fn rating(ctx: &mut Context, id: &str, stars: &mut i32) -> Response { rating_with(ctx, id, stars, 5) }
/// [`rating`] with every argument.
///
/// Stars (an empty id is "##rating"; C++ default 5 stars).
pub fn rating_with(ctx: &mut Context, id: &str, stars: &mut i32, max_stars: i32) -> Response {
    lay_item(ctx);
    Response::new(ctx.rating_with(if id.is_empty() { "##rating" } else { id }, stars, max_stars))
}
/// Search box (C++ defaults: hint "Search", width 0).
///
/// Uses `hint = "Search"`, `width = 0.0`; [`search_with`] takes every argument.
pub fn search(ctx: &mut Context, id: &str, query: &mut String) -> Response { search_with(ctx, id, query, "Search", 0.0) }
/// [`search`] with every argument.
///
/// Search box (C++ defaults: hint "Search", width 0).
pub fn search_with(ctx: &mut Context, id: &str, query: &mut String, hint: &str, width: f32) -> Response {
    lay_item(ctx);
    Response::new(ctx.search_box_with(id, query, hint, width))
}
/// An animated number (C++ default format "%.0f").
///
/// Uses `fmt = "%.0f"`; [`counter_with`] takes every argument.
pub fn counter(ctx: &mut Context, id: &str, value: f32) { counter_with(ctx, id, value, "%.0f") }
/// [`counter`] with every argument.
///
/// An animated number (C++ default format "%.0f").
pub fn counter_with(ctx: &mut Context, id: &str, value: f32, fmt: &str) {
    lay_item(ctx);
    ctx.animated_value_with(id, value, Some(fmt));
}
/// `ripple_button` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`ripple_button_with`] takes every argument.
pub fn ripple_button(ctx: &mut Context, label: &str) -> Response { ripple_button_with(ctx, label, Vec2::ZERO) }
/// [`ripple_button`] with every argument.
pub fn ripple_button_with(ctx: &mut Context, label: &str, size: Vec2) -> Response {
    lay_item(ctx);
    Response::new(ctx.ripple_button_with(label, size))
}
/// `elevated_button` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`elevated_button_with`] takes every argument.
pub fn elevated_button(ctx: &mut Context, label: &str) -> Response { elevated_button_with(ctx, label, Vec2::ZERO) }
/// [`elevated_button`] with every argument.
pub fn elevated_button_with(ctx: &mut Context, label: &str, size: Vec2) -> Response {
    lay_item(ctx);
    Response::new(ctx.elevated_button_with(label, size))
}
/// `sparkline` with the default arguments.
///
/// Uses `c = AUTO`; [`sparkline_with`] takes every argument.
pub fn sparkline(ctx: &mut Context, id: &str, v: &[f32], size: Vec2) { sparkline_with(ctx, id, v, size, AUTO) }
/// [`sparkline`] with every argument.
pub fn sparkline_with(ctx: &mut Context, id: &str, v: &[f32], size: Vec2, c: VgColor) {
    lay_item(ctx);
    if !v.is_empty() {
        ctx.sparkline_with(id, v, size, c);
    }
}
/// `bars` with the default arguments.
///
/// Uses `c = AUTO`; [`bars_with`] takes every argument.
pub fn bars(ctx: &mut Context, id: &str, v: &[f32], size: Vec2) { bars_with(ctx, id, v, size, AUTO) }
/// [`bars`] with every argument.
pub fn bars_with(ctx: &mut Context, id: &str, v: &[f32], size: Vec2, c: VgColor) {
    lay_item(ctx);
    if !v.is_empty() {
        ctx.bar_chart_colored(id, v, size, c);
    }
}
/// `gauge` with the default arguments.
///
/// Uses `label = None`; [`gauge_with`] takes every argument.
pub fn gauge(ctx: &mut Context, id: &str, frac: f32, radius: f32) { gauge_with(ctx, id, frac, radius, None) }
/// [`gauge`] with every argument.
pub fn gauge_with(ctx: &mut Context, id: &str, frac: f32, radius: f32, label: Option<&str>) {
    lay_item(ctx);
    ctx.gauge_with(id, frac, radius, label, AUTO);
}

// ---------------------------------------------------------------------------
// Loading indicators
// ---------------------------------------------------------------------------

/// `spinner` with the default arguments.
///
/// Uses `radius = 0.0`, `thickness = 0.0`, `col = AUTO`, `speed = 1.0`; [`spinner_with`] takes every argument.
pub fn spinner(ctx: &mut Context, id: &str) { spinner_with(ctx, id, 0.0, 0.0, AUTO, 1.0) }
/// [`spinner`] with every argument.
pub fn spinner_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, speed: f32) {
    lay_item(ctx);
    ctx.spinner_with(id, radius, thickness, col, speed);
}
/// `spinner_dots` with the default arguments.
///
/// Uses `radius = 0.0`, `count = 8`, `col = AUTO`; [`spinner_dots_with`] takes every argument.
pub fn spinner_dots(ctx: &mut Context, id: &str) { spinner_dots_with(ctx, id, 0.0, 8, AUTO) }
/// [`spinner_dots`] with every argument.
pub fn spinner_dots_with(ctx: &mut Context, id: &str, radius: f32, count: i32, col: VgColor) {
    lay_item(ctx);
    ctx.spinner_dots_with(id, radius, count, col);
}
/// `spinner_bars` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `col = AUTO`; [`spinner_bars_with`] takes every argument.
pub fn spinner_bars(ctx: &mut Context, id: &str) { spinner_bars_with(ctx, id, Vec2::ZERO, AUTO) }
/// [`spinner_bars`] with every argument.
pub fn spinner_bars_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor) {
    lay_item(ctx);
    ctx.spinner_bars_with(id, size, col);
}
/// `indeterminate_bar` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `col = AUTO`; [`indeterminate_bar_with`] takes every argument.
pub fn indeterminate_bar(ctx: &mut Context, id: &str) { indeterminate_bar_with(ctx, id, Vec2::ZERO, AUTO) }
/// [`indeterminate_bar`] with every argument.
pub fn indeterminate_bar_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor) {
    lay_item(ctx);
    ctx.indeterminate_bar_with(id, size, col);
}
/// `progress_ring` with the default arguments.
///
/// Uses `radius = 0.0`, `thickness = 0.0`, `col = AUTO`; [`progress_ring_with`] takes every argument.
pub fn progress_ring(ctx: &mut Context, id: &str, fraction: f32) { progress_ring_with(ctx, id, fraction, 0.0, 0.0, AUTO) }
/// [`progress_ring`] with every argument.
pub fn progress_ring_with(ctx: &mut Context, id: &str, fraction: f32, radius: f32, thickness: f32, col: VgColor) {
    lay_item(ctx);
    ctx.progress_ring_with(id, fraction, radius, thickness, col);
}
/// A skeleton block (C++ default rounding 4).
///
/// Uses `rounding = 4.0`; [`skeleton_with`] takes every argument.
pub fn skeleton(ctx: &mut Context, size: Vec2) { skeleton_with(ctx, size, 4.0) }
/// [`skeleton`] with every argument.
///
/// A skeleton block (C++ default rounding 4).
pub fn skeleton_with(ctx: &mut Context, size: Vec2, rounding: f32) {
    lay_item(ctx);
    ctx.skeleton_with(size, rounding);
}
/// `skeleton_text` with the default arguments.
///
/// Uses `line_height = 0.0`; [`skeleton_text_with`] takes every argument.
pub fn skeleton_text(ctx: &mut Context, lines: i32) { skeleton_text_with(ctx, lines, 0.0) }
/// [`skeleton_text`] with every argument.
pub fn skeleton_text_with(ctx: &mut Context, lines: i32, line_height: f32) {
    lay_item(ctx);
    ctx.skeleton_text_with(lines, line_height);
}
/// `spinner_comet` with the default arguments.
///
/// Uses `radius = 0.0`, `thickness = 0.0`, `col = AUTO`, `speed = 1.0`; [`spinner_comet_with`] takes every argument.
pub fn spinner_comet(ctx: &mut Context, id: &str) { spinner_comet_with(ctx, id, 0.0, 0.0, AUTO, 1.0) }
/// [`spinner_comet`] with every argument.
pub fn spinner_comet_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, speed: f32) {
    lay_item(ctx);
    ctx.spinner_comet_with(id, radius, thickness, col, speed);
}
/// `spinner_pulse` with the default arguments.
///
/// Uses `radius = 0.0`, `col = AUTO`; [`spinner_pulse_with`] takes every argument.
pub fn spinner_pulse(ctx: &mut Context, id: &str) { spinner_pulse_with(ctx, id, 0.0, AUTO) }
/// [`spinner_pulse`] with every argument.
pub fn spinner_pulse_with(ctx: &mut Context, id: &str, radius: f32, col: VgColor) {
    lay_item(ctx);
    ctx.spinner_pulse_with(id, radius, col);
}
/// `typing_dots` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `col = AUTO`; [`typing_dots_with`] takes every argument.
pub fn typing_dots(ctx: &mut Context, id: &str) { typing_dots_with(ctx, id, Vec2::ZERO, AUTO) }
/// [`typing_dots`] with every argument.
pub fn typing_dots_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor) {
    lay_item(ctx);
    ctx.typing_dots_with(id, size, col);
}
/// `spinner_orbit` with the default arguments.
///
/// Uses `radius = 0.0`, `col = AUTO`, `col2 = AUTO`; [`spinner_orbit_with`] takes every argument.
pub fn spinner_orbit(ctx: &mut Context, id: &str) { spinner_orbit_with(ctx, id, 0.0, AUTO, AUTO) }
/// [`spinner_orbit`] with every argument.
pub fn spinner_orbit_with(ctx: &mut Context, id: &str, radius: f32, col: VgColor, col2: VgColor) {
    lay_item(ctx);
    ctx.spinner_orbit_with(id, radius, col, col2);
}
/// `spinner_dual_ring` with the default arguments.
///
/// Uses `radius = 0.0`, `thickness = 0.0`, `col = AUTO`, `col2 = AUTO`; [`spinner_dual_ring_with`] takes every argument.
pub fn spinner_dual_ring(ctx: &mut Context, id: &str) { spinner_dual_ring_with(ctx, id, 0.0, 0.0, AUTO, AUTO) }
/// [`spinner_dual_ring`] with every argument.
pub fn spinner_dual_ring_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, col2: VgColor) {
    lay_item(ctx);
    ctx.spinner_dual_ring_with(id, radius, thickness, col, col2);
}
/// `progress_bar` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `overlay = None`; [`progress_bar_with`] takes every argument.
pub fn progress_bar(ctx: &mut Context, id: &str, fraction: f32) { progress_bar_with(ctx, id, fraction, Vec2::ZERO, None) }
/// [`progress_bar`] with every argument.
pub fn progress_bar_with(ctx: &mut Context, id: &str, fraction: f32, size: Vec2, overlay: Option<&str>) {
    lay_item(ctx);
    ctx.progress_bar_smooth_with(id, fraction, size, overlay, AUTO);
}
/// `progress_buffered` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `col = AUTO`; [`progress_buffered_with`] takes every argument.
pub fn progress_buffered(ctx: &mut Context, id: &str, value: f32, buffer: f32) { progress_buffered_with(ctx, id, value, buffer, Vec2::ZERO, AUTO) }
/// [`progress_buffered`] with every argument.
pub fn progress_buffered_with(ctx: &mut Context, id: &str, value: f32, buffer: f32, size: Vec2, col: VgColor) {
    lay_item(ctx);
    ctx.progress_bar_buffered_with(id, value, buffer, size, col);
}
/// `progress_segments` with the default arguments.
///
/// Uses `size = Vec2::ZERO`, `col = AUTO`; [`progress_segments_with`] takes every argument.
pub fn progress_segments(ctx: &mut Context, id: &str, value: f32, segments: i32) { progress_segments_with(ctx, id, value, segments, Vec2::ZERO, AUTO) }
/// [`progress_segments`] with every argument.
pub fn progress_segments_with(ctx: &mut Context, id: &str, value: f32, segments: i32, size: Vec2, col: VgColor) {
    lay_item(ctx);
    ctx.progress_segments_with(id, value, segments, size, col);
}
/// `countdown_ring` with the default arguments.
///
/// Uses `radius = 0.0`, `thickness = 0.0`, `col = AUTO`; [`countdown_ring_with`] takes every argument.
pub fn countdown_ring(ctx: &mut Context, id: &str, remaining: f32, total: f32) { countdown_ring_with(ctx, id, remaining, total, 0.0, 0.0, AUTO) }
/// [`countdown_ring`] with every argument.
pub fn countdown_ring_with(ctx: &mut Context, id: &str, remaining: f32, total: f32, radius: f32, thickness: f32, col: VgColor) {
    lay_item(ctx);
    ctx.countdown_ring_with(id, remaining, total, radius, thickness, col);
}
pub type BusyState = VgBusyState;
/// `spinner_status` with the default arguments.
///
/// Uses `radius = 0.0`, `col = AUTO`; [`spinner_status_with`] takes every argument.
pub fn spinner_status(ctx: &mut Context, id: &str, state: BusyState) { spinner_status_with(ctx, id, state, 0.0, AUTO) }
/// [`spinner_status`] with every argument.
pub fn spinner_status_with(ctx: &mut Context, id: &str, state: BusyState, radius: f32, col: VgColor) {
    lay_item(ctx);
    ctx.spinner_status_with(id, state, radius, col);
}
/// `busy_button` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`busy_button_with`] takes every argument.
pub fn busy_button(ctx: &mut Context, label: &str, state: BusyState) -> bool { busy_button_with(ctx, label, state, Vec2::ZERO) }
/// [`busy_button`] with every argument.
pub fn busy_button_with(ctx: &mut Context, label: &str, state: BusyState, size: Vec2) -> bool {
    lay_item(ctx);
    ctx.busy_button_with(label, state, size)
}
fn end_loading_overlay_none(ctx: &mut Context) { ctx.end_loading_overlay(); }
pub fn loading_overlay<'c>(ctx: &'c mut Context, id: &str, busy: bool) -> Scope<'c> {
    let vis = ctx.begin_loading_overlay(id, busy);
    Scope::new(ctx, vis, end_loading_overlay_none, true)
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

pub type IconID = Icon;
pub type IconStyle = VgIconStyle;
pub type IconParams = VgIconParams;
/// `icon` with the default arguments.
///
/// Uses `size = 0.0`, `col = AUTO`; [`icon_with`] takes every argument.
pub fn icon(ctx: &mut Context, icon_id: Icon) { icon_with(ctx, icon_id, 0.0, AUTO) }
/// [`icon`] with every argument.
pub fn icon_with(ctx: &mut Context, icon_id: Icon, size: f32, col: VgColor) {
    lay_item(ctx);
    ctx.icon_with(icon_id, size, col);
}
/// `icon_button` with the default arguments.
///
/// Uses `size = 0.0`, `tooltip = None`; [`icon_button_with`] takes every argument.
pub fn icon_button(ctx: &mut Context, id: &str, icon_id: Icon) -> bool { icon_button_with(ctx, id, icon_id, 0.0, None) }
/// [`icon_button`] with every argument.
pub fn icon_button_with(ctx: &mut Context, id: &str, icon_id: Icon, size: f32, tooltip: Option<&str>) -> bool {
    lay_item(ctx);
    ctx.icon_button_ex(id, icon_id, size, tooltip)
}
/// `icon_label_button` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`icon_label_button_with`] takes every argument.
pub fn icon_label_button(ctx: &mut Context, icon_id: Icon, label: &str) -> bool { icon_label_button_with(ctx, icon_id, label, Vec2::ZERO) }
/// [`icon_label_button`] with every argument.
pub fn icon_label_button_with(ctx: &mut Context, icon_id: Icon, label: &str, size: Vec2) -> bool {
    lay_item(ctx);
    ctx.icon_label_button_with(icon_id, Some(label), size)
}
/// `icon_toggle` with the default arguments.
///
/// Uses `size = 0.0`; [`icon_toggle_with`] takes every argument.
pub fn icon_toggle(ctx: &mut Context, id: &str, morph: IconMorph, state: &mut bool) -> bool { icon_toggle_with(ctx, id, morph, state, 0.0) }
/// [`icon_toggle`] with every argument.
pub fn icon_toggle_with(ctx: &mut Context, id: &str, morph: IconMorph, state: &mut bool, size: f32) -> bool {
    lay_item(ctx);
    ctx.icon_toggle_button_with(id, morph, state, size)
}
/// `animated_icon` with the default arguments.
///
/// Uses `size = 0.0`, `col = AUTO`, `active = true`; [`animated_icon_with`] takes every argument.
pub fn animated_icon(ctx: &mut Context, id: &str, icon_id: Icon, motion: IconMotion) { animated_icon_with(ctx, id, icon_id, motion, 0.0, AUTO, true) }
/// [`animated_icon`] with every argument.
pub fn animated_icon_with(ctx: &mut Context, id: &str, icon_id: Icon, motion: IconMotion, size: f32, col: VgColor, active: bool) {
    lay_item(ctx);
    ctx.animated_icon_with(id, icon_id, motion, size, col, active);
}
pub fn find_icon(ctx: &mut Context, name: &str) -> Icon { ctx.find_icon(name) }
/// `gallery` with the default arguments.
///
/// Uses `open = None`; [`gallery_with`] takes every argument.
pub fn gallery(ctx: &mut Context) { gallery_with(ctx, None) }
/// [`gallery`] with every argument.
pub fn gallery_with(ctx: &mut Context, open: Option<&mut bool>) { ctx.show_enhance_gallery_with(open); }

// ---------------------------------------------------------------------------
// Motion
// ---------------------------------------------------------------------------

pub type TransitionParams = AnimTransitionParams;
fn end_appear(ctx: &mut Context) { ctx.anim().end_appear(); }
fn end_transition(ctx: &mut Context) { ctx.anim().end_transition(); }
fn end_glide(ctx: &mut Context) { ctx.anim().end_glide(); }
pub fn appear<'c>(ctx: &'c mut Context, id: &str, p: &TransitionParams) -> Scope<'c> {
    let h = ctx.get_id(id);
    ctx.anim().begin_appear(h, p);
    Scope::new(ctx, true, end_appear, true)
}
pub fn transition<'c>(ctx: &'c mut Context, id: &str, key: i32, p: &TransitionParams) -> Scope<'c> {
    let h = ctx.get_id(id);
    ctx.anim().begin_transition(h, key, p);
    Scope::new(ctx, true, end_transition, true)
}
/// Glide (C++ default duration 0.22 s).
///
/// Uses `duration = 0.22`; [`glide_with`] takes every argument.
pub fn glide<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { glide_with(ctx, id, 0.22) }
/// [`glide`] with every argument.
///
/// Glide (C++ default duration 0.22 s).
pub fn glide_with<'c>(ctx: &'c mut Context, id: &str, duration: f32) -> Scope<'c> {
    let h = ctx.get_id(id);
    ctx.anim().begin_glide(h, duration);
    Scope::new(ctx, true, end_glide, true)
}
/// `glide(int id, duration)`: keyed by "##glide" under the pushed integer.
pub fn glide_int(ctx: &mut Context, id: i32, duration: f32) -> Scope<'_> {
    ctx.push_id_int(id);
    let hashed = ctx.get_id("##glide");
    ctx.pop_id();
    ctx.anim().begin_glide(hashed, duration);
    Scope::new(ctx, true, end_glide, true)
}
/// `reduce_motion` with the default arguments.
///
/// Uses `on = true`; [`reduce_motion_with`] takes every argument.
pub fn reduce_motion(ctx: &mut Context) { reduce_motion_with(ctx, true) }
/// [`reduce_motion`] with every argument.
pub fn reduce_motion_with(ctx: &mut Context, on: bool) { ctx.anim().get_motion_config().reduce_motion = on; }
/// `follow_system_motion` with the default arguments.
///
/// Uses `on = true`; [`follow_system_motion_with`] takes every argument.
pub fn follow_system_motion(ctx: &mut Context) { follow_system_motion_with(ctx, true) }
/// [`follow_system_motion`] with every argument.
pub fn follow_system_motion_with(ctx: &mut Context, on: bool) { ctx.anim().get_motion_config().follow_system = on; }
pub fn system_prefers_reduced_motion(ctx: &mut Context) -> bool { ctx.anim().system_prefers_reduced_motion() }
/// True while something animates or a completion waits: draw another frame.
pub fn wants_redraw(ctx: &mut Context) -> bool { ctx.enhance_wants_redraw() }
pub fn wait_for_input(ctx: &mut Context) -> bool {
    let w = wants_redraw(ctx);
    ctx.anim().wait_for_events(w)
}
pub fn idle_timeout(ctx: &mut Context) -> f32 {
    let w = wants_redraw(ctx);
    ctx.anim().idle_wait_timeout(w)
}
pub fn low_power(ctx: &mut Context, on: bool) { ctx.anim().get_perf_config().power = if on { PowerMode::Low } else { PowerMode::Normal }; }
pub fn low_power_auto(ctx: &mut Context) { ctx.anim().get_perf_config().power = PowerMode::Auto; }
pub fn is_low_power(ctx: &mut Context) -> bool { ctx.anim().is_low_power() }
pub type Quality = AnimQuality;
pub fn quality(ctx: &mut Context) -> Quality { ctx.anim().get_quality() }

pub fn refresh_when_idle(ctx: &mut Context) { ctx.set_next_window_refresh_when_idle(0.0); }
pub fn scroll_y_smooth(ctx: &mut Context, y: f32) { ctx.set_scroll_y_smooth(y); }
/// C++ default ratio 0.5.
///
/// Uses `ratio = 0.5`; [`scroll_here_smooth_with`] takes every argument.
pub fn scroll_here_smooth(ctx: &mut Context) { scroll_here_smooth_with(ctx, 0.5) }
/// [`scroll_here_smooth`] with every argument.
///
/// C++ default ratio 0.5.
pub fn scroll_here_smooth_with(ctx: &mut Context, ratio: f32) { ctx.set_scroll_here_y_smooth_with(ratio); }
pub fn scroll_to_item_smooth(ctx: &mut Context) { ctx.scroll_to_item_smooth(); }

// ---------------------------------------------------------------------------
// Everyday extras
// ---------------------------------------------------------------------------

/// `copy_button` with the default arguments.
///
/// Uses `size = 0.0`; [`copy_button_with`] takes every argument.
pub fn copy_button(ctx: &mut Context, id: &str, what: &str) -> Response { copy_button_with(ctx, id, what, 0.0) }
/// [`copy_button`] with every argument.
pub fn copy_button_with(ctx: &mut Context, id: &str, what: &str, size: f32) -> Response {
    lay_item(ctx);
    Response::new(ctx.copy_button_with(id, what, size))
}
pub fn kbd(ctx: &mut Context, keys: &str) {
    lay_item(ctx);
    ctx.keycap(keys);
}
/// An avatar (C++ defaults: size 0, no image, transparent ring).
///
/// Uses `size = 0.0`, `image = TextureId::NONE`, `ring = AUTO`; [`avatar_with`] takes every argument.
pub fn avatar(ctx: &mut Context, name: &str) { avatar_with(ctx, name, 0.0, TextureId::NONE, AUTO) }
/// [`avatar`] with every argument.
///
/// An avatar (C++ defaults: size 0, no image, transparent ring).
pub fn avatar_with(ctx: &mut Context, name: &str, size: f32, image: TextureId, ring: VgColor) {
    lay_item(ctx);
    ctx.avatar_named_with(name, size, image, ring);
}
/// `empty_state` with the default arguments.
///
/// Uses `hint = ""`, `action = ""`; [`empty_state_with`] takes every argument.
pub fn empty_state(ctx: &mut Context, title: &str) -> Response { empty_state_with(ctx, title, "", "") }
/// [`empty_state`] with every argument.
pub fn empty_state_with(ctx: &mut Context, title: &str, hint: &str, action: &str) -> Response {
    lay_item(ctx);
    Response::new(ctx.empty_state_with(title, hint, action))
}
/// 1.x took an icon first; 2.0's empty state has no icon slot, so it is drawn above the text.
pub fn empty_state_icon(ctx: &mut Context, icon_id: Icon, title: &str, hint: &str, action: &str) -> Response {
    lay_item(ctx);
    let s = ctx.get_font_size() * 2.0;
    ctx.icon_with(icon_id, s, AUTO);
    Response::new(ctx.empty_state_with(title, hint, action))
}
/// `password_input` with the default arguments.
///
/// Uses `f = InputTextFlags::NONE`; [`password_input_with`] takes every argument.
pub fn password_input(ctx: &mut Context, label: &str, secret: &mut String) -> Response { password_input_with(ctx, label, secret, InputTextFlags::NONE) }
/// [`password_input`] with every argument.
pub fn password_input_with(ctx: &mut Context, label: &str, secret: &mut String, f: InputTextFlags) -> Response {
    lay_item(ctx);
    Response::new(ctx.password_input_with(label, secret, f))
}
/// `text_ellipsis` with the default arguments.
///
/// Uses `width = 0.0`; [`text_ellipsis_with`] takes every argument.
pub fn text_ellipsis(ctx: &mut Context, s: &str) { text_ellipsis_with(ctx, s, 0.0) }
/// [`text_ellipsis`] with every argument.
pub fn text_ellipsis_with(ctx: &mut Context, s: &str, width: f32) {
    lay_item(ctx);
    ctx.text_ellipsis_with(s, width);
}
/// `key_value` with the default arguments.
///
/// Uses `key_width = 0.0`; [`key_value_with`] takes every argument.
pub fn key_value(ctx: &mut Context, key: &str, value: &str) { key_value_with(ctx, key, value, 0.0) }
/// [`key_value`] with every argument.
pub fn key_value_with(ctx: &mut Context, key: &str, value: &str, key_width: f32) {
    lay_item(ctx);
    ctx.key_value_with(key, value, key_width);
}
pub fn divider_text(ctx: &mut Context, s: &str) {
    lay_item(ctx);
    ctx.divider_text(s);
}
/// `badge_dot` with the default arguments.
///
/// Uses `count = 0`, `col = AUTO`; [`badge_dot_with`] takes every argument.
pub fn badge_dot(ctx: &mut Context) { badge_dot_with(ctx, 0, AUTO) }
/// [`badge_dot`] with every argument.
pub fn badge_dot_with(ctx: &mut Context, count: i32, col: VgColor) { ctx.badge_dot_with(count, col); }
/// `rolling_number` with the default arguments.
///
/// Uses `decimals = 0`, `prefix = None`, `suffix = None`; [`rolling_number_with`] takes every argument.
pub fn rolling_number(ctx: &mut Context, id: &str, value: f64) { rolling_number_with(ctx, id, value, 0, None, None) }
/// [`rolling_number`] with every argument.
pub fn rolling_number_with(ctx: &mut Context, id: &str, value: f64, decimals: i32, prefix: Option<&str>, suffix: Option<&str>) {
    lay_item(ctx);
    ctx.rolling_number_with(id, value, decimals, prefix.unwrap_or(""), suffix.unwrap_or(""), 0.6);
}
/// Cached contents: live (re-recorded) only when `dirty` or first seen.
///
/// Uses `dirty = false`; [`cached_with`] takes every argument.
pub fn cached<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { cached_with(ctx, id, false) }
/// [`cached`] with every argument.
///
/// Cached contents: live (re-recorded) only when `dirty` or first seen.
pub fn cached_with<'c>(ctx: &'c mut Context, id: &str, dirty: bool) -> Scope<'c> {
    lay_item(ctx);
    let live = ctx.begin_cached_with(id, dirty);
    Scope::new(ctx, live, Context::end_cached, false)
}
pub fn virtual_list(ctx: &mut Context, count: i32, row_height: f32, draw_row: impl FnMut(&mut Context, i32)) {
    lay_item(ctx);
    ctx.virtual_list(count, row_height, draw_row);
}
/// `lazy` with the default arguments.
///
/// Uses `estimated_height = 0.0`; [`lazy_with`] takes every argument.
pub fn lazy<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { lazy_with(ctx, id, 0.0) }
/// [`lazy`] with every argument.
pub fn lazy_with<'c>(ctx: &'c mut Context, id: &str, estimated_height: f32) -> Scope<'c> {
    lay_item(ctx);
    let live = ctx.begin_lazy_with(id, estimated_height);
    Scope::new(ctx, live, Context::end_lazy, false)
}
/// Animated height (C++ default duration 0.18 s).
///
/// Uses `duration = 0.18`; [`auto_height_with`] takes every argument.
pub fn auto_height<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { auto_height_with(ctx, id, 0.18) }
/// [`auto_height`] with every argument.
///
/// Animated height (C++ default duration 0.18 s).
pub fn auto_height_with<'c>(ctx: &'c mut Context, id: &str, duration: f32) -> Scope<'c> {
    lay_item(ctx);
    ctx.begin_auto_height_with(id, duration);
    Scope::new(ctx, true, Context::end_auto_height, true)
}
/// Skeleton lines until `ready` (C++ default 3 lines).
///
/// Uses `skeleton_lines = 3`; [`loading_swap_with`] takes every argument.
pub fn loading_swap<'c>(ctx: &'c mut Context, id: &str, ready: bool) -> Scope<'c> { loading_swap_with(ctx, id, ready, 3) }
/// [`loading_swap`] with every argument.
///
/// Skeleton lines until `ready` (C++ default 3 lines).
pub fn loading_swap_with<'c>(ctx: &'c mut Context, id: &str, ready: bool, skeleton_lines: i32) -> Scope<'c> {
    lay_item(ctx);
    let show = ctx.begin_loading_swap_with(id, ready, skeleton_lines);
    Scope::new(ctx, show, Context::end_loading_swap, false)
}
pub fn prebake_glyphs(ctx: &mut Context, what: &str) -> i32 { ctx.prebake_glyphs(what) }
/// Two-handle range slider (float: format "%.2f").
pub fn range_slider<T: Number>(ctx: &mut Context, label: &str, lo: &mut T, hi: &mut T, mn: T, mx: T) -> Response {
    lay_item(ctx);
    Response::new(T::range_slider(ctx, label, lo, hi, mn, mx))
}
pub type Tags = VgTags;
/// Tag editor (C++ default hint "Add a tag").
///
/// Uses `hint = "Add a tag"`; [`tag_input_with`] takes every argument.
pub fn tag_input(ctx: &mut Context, id: &str, tags: &mut Tags) -> Response { tag_input_with(ctx, id, tags, "Add a tag") }
/// [`tag_input`] with every argument.
///
/// Tag editor (C++ default hint "Add a tag").
pub fn tag_input_with(ctx: &mut Context, id: &str, tags: &mut Tags, hint: &str) -> Response {
    lay_item(ctx);
    Response::new(ctx.tag_input_with(id, tags, hint))
}
/// `delta` is the change shown under the value (C++ defaults: suffix "%", up is good, width 0).
///
/// Uses `suffix = "%"`, `up_is_good = true`, `width = 0.0`; [`stat_card_with`] takes every argument.
pub fn stat_card(ctx: &mut Context, label: &str, value: &str, delta: f32) { stat_card_with(ctx, label, value, delta, "%", true, 0.0) }
/// [`stat_card`] with every argument.
///
/// `delta` is the change shown under the value (C++ defaults: suffix "%", up is good, width 0).
pub fn stat_card_with(ctx: &mut Context, label: &str, value: &str, delta: f32, suffix: &str, up_is_good: bool, width: f32) {
    lay_item(ctx);
    ctx.stat_card_with(label, value, delta, suffix, up_is_good, width);
}
pub fn highlight_match(ctx: &mut Context, what: &str, query: &str) -> bool {
    lay_item(ctx);
    ctx.text_highlight(what, query)
}

// ---------------------------------------------------------------------------
// Touch
// ---------------------------------------------------------------------------

pub type SwipeAction<'a> = VgSwipeAction<'a>;
pub type Swipe = VgSwipe;
pub type CanvasView = VgCanvasView;
/// `pull_to_refresh` with the default arguments.
///
/// Uses `threshold = 0.0`; [`pull_to_refresh_with`] takes every argument.
pub fn pull_to_refresh(ctx: &mut Context, id: &str, refreshing: &mut bool) -> bool { pull_to_refresh_with(ctx, id, refreshing, 0.0) }
/// [`pull_to_refresh`] with every argument.
pub fn pull_to_refresh_with(ctx: &mut Context, id: &str, refreshing: &mut bool, threshold: f32) -> bool { ctx.pull_to_refresh_with(id, refreshing, threshold) }
fn end_swipe_row_discard(ctx: &mut Context) { let _ = ctx.end_swipe_row(); }
/// A swipeable row around `f`; the row ends even when `f` panics.
pub fn swipe_row(ctx: &mut Context, id: &str, leading: SwipeAction<'_>, trailing: SwipeAction<'_>, f: impl FnOnce(&mut Context)) -> Swipe {
    lay_item(ctx);
    ctx.begin_swipe_row_with(id, leading, trailing);
    let mut guard = Scope::new(ctx, true, end_swipe_row_discard, true);
    f(guard.ctx());
    // Normal path: end the row here to get its result; the guard then has nothing to do.
    let swipe = guard.ctx().end_swipe_row();
    guard.dismiss();
    swipe
}
/// C++ default 0.5 s.
///
/// Uses `seconds = 0.5`; [`long_pressed_with`] takes every argument.
pub fn long_pressed(ctx: &mut Context) -> bool { long_pressed_with(ctx, 0.5) }
/// [`long_pressed`] with every argument.
///
/// C++ default 0.5 s.
pub fn long_pressed_with(ctx: &mut Context, seconds: f32) -> bool { ctx.is_item_long_pressed_with(seconds) }
/// `context_menu` with the default arguments.
///
/// Uses `id = None`; [`context_menu_with`] takes every argument.
pub fn context_menu<'c>(ctx: &'c mut Context) -> Scope<'c> { context_menu_with(ctx, None) }
/// [`context_menu`] with every argument.
pub fn context_menu_with<'c>(ctx: &'c mut Context, id: Option<&str>) -> Scope<'c> {
    let o = ctx.begin_popup_context_item_touch_with(id);
    Scope::new(ctx, o, Context::end_popup, false)
}
/// `canvas` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`canvas_with`] takes every argument.
pub fn canvas<'c>(ctx: &'c mut Context, id: &str, view: &mut CanvasView) -> Scope<'c> { canvas_with(ctx, id, view, Vec2::ZERO) }
/// [`canvas`] with every argument.
pub fn canvas_with<'c>(ctx: &'c mut Context, id: &str, view: &mut CanvasView, size: Vec2) -> Scope<'c> {
    lay_item(ctx);
    let v = ctx.begin_canvas_with(id, view, size, 0.1, 8.0, true);
    Scope::new(ctx, v, Context::end_canvas, true)
}

// ---------------------------------------------------------------------------
// Gizmos
// ---------------------------------------------------------------------------

pub type GizmoOptions = VgGizmoOptions;
pub type GizmoSpace = VgGizmoSpace;
pub type GizmoPart = VgGizmoPart;
pub type GizmoOp = VgGizmoOp;
pub type Transform2D = GizmoTransform2D;
/// The operation sets of the C++ `van::Gizmo` namespace.
#[allow(non_snake_case)]
pub mod Gizmo {
    use super::GizmoOp;
    pub const TRANSLATE: GizmoOp = GizmoOp::TRANSLATE;
    pub const ROTATE: GizmoOp = GizmoOp::ROTATE;
    pub const SCALE: GizmoOp = GizmoOp::SCALE;
    pub const UNIVERSAL: GizmoOp = GizmoOp::UNIVERSAL;
    pub const BOUNDS: GizmoOp = GizmoOp::BOUNDS;
}
pub fn gizmo(ctx: &mut Context, id: &str, view: &[f32; 16], proj: &[f32; 16], matrix: &mut [f32; 16], ops: GizmoOp, o: &GizmoOptions) -> bool {
    ctx.gizmo_with(id, view, proj, matrix, ops, o)
}
pub fn gizmo_2d(ctx: &mut Context, id: &str, t: &mut Transform2D, ops: GizmoOp, view: Option<&CanvasView>, o: &GizmoOptions) -> bool {
    ctx.gizmo_2d_with(id, t, ops, view, o)
}
/// `view_cube` with the default arguments.
///
/// Uses `size = 0.0`, `flags = ViewCubeFlags::NONE`; [`view_cube_with`] takes every argument.
pub fn view_cube(ctx: &mut Context, id: &str, view: &mut [f32; 16], proj: &[f32; 16], pivot_distance: f32, pos: Vec2) -> bool { view_cube_with(ctx, id, view, proj, pivot_distance, pos, 0.0, ViewCubeFlags::NONE) }
/// [`view_cube`] with every argument.
pub fn view_cube_with(ctx: &mut Context, id: &str, view: &mut [f32; 16], proj: &[f32; 16], pivot_distance: f32, pos: Vec2, size: f32,
                 flags: ViewCubeFlags) -> bool {
    ctx.view_cube_with(id, view, proj, pivot_distance, pos, size, flags)
}
/// `gizmo_toolbar` with the default arguments.
///
/// Uses `space = None`, `snap = None`, `vertical = false`; [`gizmo_toolbar_with`] takes every argument.
pub fn gizmo_toolbar(ctx: &mut Context, id: &str, ops: &mut GizmoOp) -> bool { gizmo_toolbar_with(ctx, id, ops, None, None, false) }
/// [`gizmo_toolbar`] with every argument.
pub fn gizmo_toolbar_with(ctx: &mut Context, id: &str, ops: &mut GizmoOp, space: Option<&mut GizmoSpace>, snap: Option<&mut bool>, vertical: bool) -> bool {
    lay_item(ctx);
    ctx.gizmo_toolbar_with(id, Some(ops), space, snap, vertical)
}
pub fn gizmo_over(ctx: &mut Context) -> bool { ctx.is_gizmo_over() }
pub fn gizmo_using(ctx: &mut Context) -> bool { ctx.is_gizmo_using() }

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

/// C++ defaults: decimal units, 1 decimal.
///
/// Uses `binary = false`, `decimals = 1`; [`format_bytes_with`] takes every argument.
pub fn format_bytes(bytes: f64) -> String { format_bytes_with(bytes, false, 1) }
/// [`format_bytes`] with every argument.
///
/// C++ defaults: decimal units, 1 decimal.
pub fn format_bytes_with(bytes: f64, binary: bool, decimals: i32) -> String { crate::util::strings::format_bytes(bytes, binary, decimals) }
/// C++ default: 2 parts.
///
/// Uses `parts = 2`; [`format_duration_with`] takes every argument.
pub fn format_duration(seconds: f64) -> String { format_duration_with(seconds, 2) }
/// [`format_duration`] with every argument.
///
/// C++ default: 2 parts.
pub fn format_duration_with(seconds: f64, parts: i32) -> String { crate::util::strings::format_duration(seconds, parts) }
pub fn relative_time(seconds_ago: f64) -> String { crate::util::strings::format_relative_time(seconds_ago) }
/// "5 minutes ago" for a Unix time (`std::time_t`), measured against now.
pub fn relative_time_since(when: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    crate::util::objects::format_relative_time_since(when, now)
}

// ---------------------------------------------------------------------------
// Forms
// ---------------------------------------------------------------------------

/// `form` with the default arguments.
///
/// Uses `label_width = 0.0`; [`form_with`] takes every argument.
pub fn form<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { form_with(ctx, id, 0.0) }
/// [`form`] with every argument.
pub fn form_with<'c>(ctx: &'c mut Context, id: &str, label_width: f32) -> Scope<'c> {
    lay_item(ctx);
    ctx.begin_form_with(id, label_width);
    Scope::new(ctx, true, Context::end_form, true)
}
pub fn form_row(ctx: &mut Context, label: &str) { ctx.form_row(label); }
pub fn field_error(ctx: &mut Context, msg: &str) { ctx.field_error(msg); }
pub fn field_hint(ctx: &mut Context, msg: &str) { ctx.field_hint(msg); }
/// Marks the fields of the scope invalid when `invalid`.
pub fn invalid_if(ctx: &mut Context, invalid: bool) -> Scope<'_> {
    if invalid {
        ctx.push_invalid();
    }
    Scope::new(ctx, invalid, Context::pop_invalid, false)
}
pub fn valid_not_empty(s: &str) -> bool { crate::widgets::layout_views::valid_not_empty(s) }
pub fn valid_in_range<T: Number>(v: T, lo: T, hi: T) -> bool { T::in_range(v, lo, hi) }

// ---------------------------------------------------------------------------
// Panels
// ---------------------------------------------------------------------------

/// A splitter between two panes (C++ default minimums 24).
///
/// Uses `min_a = 24.0`, `min_b = 24.0`; [`splitter_with`] takes every argument.
pub fn splitter(ctx: &mut Context, id: &str, vertical: bool, thickness: f32, a: &mut f32, b: &mut f32) -> bool { splitter_with(ctx, id, vertical, thickness, a, b, 24.0, 24.0) }
/// [`splitter`] with every argument.
///
/// A splitter between two panes (C++ default minimums 24).
pub fn splitter_with(ctx: &mut Context, id: &str, vertical: bool, thickness: f32, a: &mut f32, b: &mut f32, min_a: f32, min_b: f32) -> bool {
    lay_item(ctx);
    ctx.push_id(id);
    let moved = ctx.splitter_with(vertical, thickness, a, b, min_a, min_b);
    ctx.pop_id();
    moved
}
pub fn accordion<'c>(ctx: &'c mut Context, label: &str, open: &mut bool) -> Scope<'c> {
    lay_item(ctx);
    let show = ctx.accordion_section(label, Some(open));
    Scope::new(ctx, show, Context::accordion_end, true)
}
pub fn status_bar(ctx: &mut Context) -> Scope<'_> {
    let o = ctx.begin_status_bar();
    Scope::new(ctx, o, Context::end_status_bar, true)
}
/// A toolbar (an empty id is "##toolbar").
///
/// Uses `height = 0.0`; [`toolbar_with`] takes every argument.
pub fn toolbar<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { toolbar_with(ctx, id, 0.0) }
/// [`toolbar`] with every argument.
///
/// A toolbar (an empty id is "##toolbar").
pub fn toolbar_with<'c>(ctx: &'c mut Context, id: &str, height: f32) -> Scope<'c> {
    let o = ctx.begin_toolbar_with(if id.is_empty() { "##toolbar" } else { id }, height);
    Scope::new(ctx, o, Context::end_toolbar, true)
}
pub fn toolbar_separator(ctx: &mut Context) { ctx.toolbar_separator(); }

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

/// `list_view` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`list_view_with`] takes every argument.
pub fn list_view(ctx: &mut Context, id: &str, model: &mut dyn VgListModel, selected: &mut i32) -> bool { list_view_with(ctx, id, model, selected, Vec2::ZERO) }
/// [`list_view`] with every argument.
pub fn list_view_with(ctx: &mut Context, id: &str, model: &mut dyn VgListModel, selected: &mut i32, size: Vec2) -> bool {
    lay_item(ctx);
    let changed = ctx.begin_list_view_with(id, model, Some(selected), size);
    ctx.end_list_view();
    changed
}
/// `tree_view` with the default arguments.
///
/// Uses `size = Vec2::ZERO`; [`tree_view_with`] takes every argument.
pub fn tree_view(ctx: &mut Context, id: &str, model: &mut dyn VgTreeModel, selected: &mut i32) -> bool { tree_view_with(ctx, id, model, selected, Vec2::ZERO) }
/// [`tree_view`] with every argument.
pub fn tree_view_with(ctx: &mut Context, id: &str, model: &mut dyn VgTreeModel, selected: &mut i32, size: Vec2) -> bool {
    lay_item(ctx);
    let changed = ctx.begin_tree_view_with(id, model, Some(selected), size);
    ctx.end_tree_view();
    changed
}

// ---------------------------------------------------------------------------
// Themes
// ---------------------------------------------------------------------------

pub type ThemeID = VgThemeId;
pub fn load_theme(ctx: &mut Context, theme: ThemeID) { ctx.load_theme(theme); }
/// `load_theme(name)`: false for an unknown name.
pub fn load_theme_named(ctx: &mut Context, name: &str) -> bool { ctx.load_theme_named(name) }
pub fn theme_name(theme: ThemeID) -> &'static str { crate::style::presets::get_theme_name(theme) }
pub fn save_theme_to_file(ctx: &mut Context, path: &str) -> bool { ctx.save_theme_to_file(path).is_ok() }
pub fn load_theme_from_file(ctx: &mut Context, path: &str) -> bool { ctx.load_theme_from_file(path) }
/// `show_theme_editor` with the default arguments.
///
/// Uses `p_open = None`; [`show_theme_editor_with`] takes every argument.
pub fn show_theme_editor(ctx: &mut Context) { show_theme_editor_with(ctx, None) }
/// [`show_theme_editor`] with every argument.
pub fn show_theme_editor_with(ctx: &mut Context, p_open: Option<&mut bool>) { ctx.theme_editor_with(p_open); }
/// `show_theme_editor_window` with the default arguments.
///
/// Uses `p_open = None`; [`show_theme_editor_window_with`] takes every argument.
pub fn show_theme_editor_window(ctx: &mut Context) { show_theme_editor_window_with(ctx, None) }
/// [`show_theme_editor_window`] with every argument.
pub fn show_theme_editor_window_with(ctx: &mut Context, p_open: Option<&mut bool>) { ctx.theme_editor_with(p_open); }

// ---------------------------------------------------------------------------
// Node graph
// ---------------------------------------------------------------------------

pub type NodeGraphContext = NodeGraphHandle;
pub fn node_graph_context(ctx: &mut Context) -> Option<NodeGraphContext> { ctx.create_node_graph_context() }
pub fn destroy_node_graph_context(ctx: &mut Context, graph: NodeGraphContext) { ctx.destroy_node_graph_context(graph); }
/// Open only when the canvas is visible; `end_node_graph()` runs when it closes.
///
/// Uses `size = Vec2::ZERO`; [`node_graph_with`] takes every argument.
pub fn node_graph<'c>(ctx: &'c mut Context, id: &str, graph: NodeGraphContext) -> Scope<'c> { node_graph_with(ctx, id, graph, Vec2::ZERO) }
/// [`node_graph`] with every argument.
///
/// Open only when the canvas is visible; `end_node_graph()` runs when it closes.
pub fn node_graph_with<'c>(ctx: &'c mut Context, id: &str, graph: NodeGraphContext, size: Vec2) -> Scope<'c> {
    lay_item(ctx);
    let open = ctx.begin_node_graph_with(Some(id), graph, size);
    Scope::new(ctx, open, Context::end_node_graph, false)
}
pub fn node_begin(ctx: &mut Context, node_id: i32, pos: Vec2) { ctx.begin_node(node_id, Some(pos)); }
/// Ends the node; the dragged position (the C++ `begin_node` in/out position).
pub fn node_end(ctx: &mut Context) -> Option<Vec2> { ctx.end_node() }
/// `node_begin` + body + `node_end`, writing the dragged position back into `pos`.
pub fn node(ctx: &mut Context, node_id: i32, pos: &mut Vec2, body: impl FnOnce(&mut Context)) {
    ctx.begin_node(node_id, Some(*pos));
    body(ctx);
    if let Some(p) = ctx.end_node() {
        *pos = p;
    }
}
pub fn node_title(ctx: &mut Context, title: &str) { ctx.node_title(title); }
/// `node_pin` with the default arguments.
///
/// Uses `color = Vec4::new(1.0, 1.0, 1.0, 1.0)`; [`node_pin_with`] takes every argument.
pub fn node_pin(ctx: &mut Context, pin_id: i32, is_output: bool, label: &str) -> bool { node_pin_with(ctx, pin_id, is_output, label, Vec4::new(1.0, 1.0, 1.0, 1.0)) }
/// [`node_pin`] with every argument.
pub fn node_pin_with(ctx: &mut Context, pin_id: i32, is_output: bool, label: &str, color: Vec4) -> bool {
    ctx.node_pin_with(pin_id, is_output, label, to_color(color))
}
/// `node_link` with the default arguments.
///
/// Uses `color = Vec4::new(1.0, 1.0, 1.0, 1.0)`; [`node_link_with`] takes every argument.
pub fn node_link(ctx: &mut Context, from_node: i32, from_pin: i32, to_node: i32, to_pin: i32) { node_link_with(ctx, from_node, from_pin, to_node, to_pin, Vec4::new(1.0, 1.0, 1.0, 1.0)) }
/// [`node_link`] with every argument.
pub fn node_link_with(ctx: &mut Context, from_node: i32, from_pin: i32, to_node: i32, to_pin: i32, color: Vec4) {
    ctx.node_link_with(from_node, from_pin, to_node, to_pin, to_color(color));
}
/// (from_node, from_pin, to_node, to_pin) of a link made this frame.
pub fn is_link_created(ctx: &mut Context) -> Option<(i32, i32, i32, i32)> { ctx.is_link_created() }
pub fn is_link_deleted(ctx: &mut Context) -> Option<(i32, i32, i32, i32)> { ctx.is_link_deleted() }
pub fn is_node_selected(ctx: &mut Context, node_id: i32) -> bool { ctx.is_node_selected(node_id) }

// ---------------------------------------------------------------------------
// Threads
// ---------------------------------------------------------------------------

/// Starts the pool (0 = hardware threads).
pub fn init_threads(ctx: &mut Context, n: u32) { ctx.thread_pool_init_with(n); }
pub fn shutdown_threads(ctx: &mut Context) { ctx.thread_pool_shutdown(); }
/// Runs `f` on the UI thread at the next `new_frame()`.
pub fn post(ctx: &mut Context, f: impl FnOnce(&mut Context) + Send + 'static) { ctx.thread_post(Box::new(f)); }
/// `async(work)`.
pub fn async_run(ctx: &mut Context, work: impl FnOnce() + Send + 'static) -> bool { ctx.thread_async(work) }
/// `async(work, done)`: `done` runs on the UI thread.
pub fn async_then(ctx: &mut Context, work: impl FnOnce() + Send + 'static, done: impl FnOnce(&mut Context) + Send + 'static) -> bool {
    ctx.thread_async_then(work, done)
}
/// `async<T>(work, done)`: the result is handed to `done` on the UI thread.
pub fn async_with<T: Send + 'static>(ctx: &mut Context, work: impl FnOnce() -> T + Send + 'static,
                                     done: impl FnOnce(&mut Context, T) + Send + 'static) -> bool {
    ctx.thread_async_with(work, done)
}
pub fn async_future<T: Send + 'static>(ctx: &mut Context, work: impl FnOnce() -> T + Send + 'static) -> Future<T> { ctx.thread_async_future(work) }

// ---------------------------------------------------------------------------
// Objects
// ---------------------------------------------------------------------------

pub type Console = AppConsole;
pub type LogLevel = AppLogLevel;
pub type Repl = AppRepl;
pub type HexEditor = AppHexEditor;
pub type Toolbar<'a> = AppToolbar<'a>;
pub type Reflector<'a> = VgReflector<'a>;
pub type Settings = VgSettings;
pub type CommandStack = VgCommandStack;
pub type UndoStack<T> = VgUndoStack<T>;
pub type Signal<A> = VgSignal<A>;
pub type Connection = VgConnection;
pub fn inspect(ctx: &mut Context, title: &str, obj: &mut dyn Describe) -> bool { ctx.inspect(title, obj) }

// ---------------------------------------------------------------------------
// Property grid
// ---------------------------------------------------------------------------

/// `property_grid` with the default arguments.
///
/// Uses `label_width = 0.0`; [`property_grid_with`] takes every argument.
pub fn property_grid<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c> { property_grid_with(ctx, id, 0.0) }
/// [`property_grid`] with every argument.
pub fn property_grid_with<'c>(ctx: &'c mut Context, id: &str, label_width: f32) -> Scope<'c> {
    lay_item(ctx);
    let o = ctx.begin_property_grid_with(id, label_width);
    Scope::new(ctx, o, Context::end_property_grid, false)
}
/// C++ default: open.
///
/// Uses `default_open = true`; [`property_category_with`] takes every argument.
pub fn property_category<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c> { property_category_with(ctx, label, true) }
/// [`property_category`] with every argument.
///
/// C++ default: open.
pub fn property_category_with<'c>(ctx: &'c mut Context, label: &str, default_open: bool) -> Scope<'c> {
    let o = ctx.begin_property_category_with(label, default_open);
    Scope::new(ctx, o, Context::end_property_category, false)
}
/// What [`property`] edits: `f32` / `i32` (no range), `bool`, `Vec4` colour, `String`.
pub trait PropertyValue {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool;
}
impl PropertyValue for f32 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.property_float(label, self) }
}
impl PropertyValue for i32 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.property_int(label, self) }
}
impl PropertyValue for bool {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.property_bool(label, self) }
}
impl PropertyValue for VgVec4 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool {
        let mut c = [self.x, self.y, self.z, self.w];
        let changed = ctx.property_color(label, &mut c);
        if changed {
            *self = VgVec4::new(c[0], c[1], c[2], c[3]);
        }
        changed
    }
}
impl PropertyValue for String {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.property_text(label, self) }
}
pub fn property(ctx: &mut Context, label: &str, v: &mut impl PropertyValue) -> Response { Response::new(v.edit(ctx, label)) }
/// `property(label, float&, mn, mx, fmt)`.
pub fn property_f32(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> Response {
    Response::new(ctx.property_float_with(label, v, mn, mx, fmt))
}
/// `property(label, int&, mn, mx)`.
pub fn property_i32(ctx: &mut Context, label: &str, v: &mut i32, mn: i32, mx: i32) -> Response { Response::new(Number::property(ctx, label, v, mn, mx)) }
pub fn property_combo(ctx: &mut Context, label: &str, current: &mut i32, items: &[&str]) -> Response {
    Response::new(!items.is_empty() && ctx.property_combo(label, current, items))
}

// ---------------------------------------------------------------------------
// Curves and gradients
// ---------------------------------------------------------------------------

pub type CurvePoint = VgCurvePoint;
pub type GradientStop = VgGradientStop;
/// Edits `pts[..count]`; up to `pts.len()` points (C++ defaults: 0..1 both axes, theme colour).
///
/// Uses `x0 = 0.0`, `x1 = 1.0`, `y0 = 0.0`, `y1 = 1.0`, `col = AUTO`; [`curve_editor_with`] takes every argument.
pub fn curve_editor(ctx: &mut Context, id: &str, size: Vec2, pts: &mut [CurvePoint], count: &mut i32) -> Response { curve_editor_with(ctx, id, size, pts, count, 0.0, 1.0, 0.0, 1.0, AUTO) }
/// [`curve_editor`] with every argument.
///
/// Edits `pts[..count]`; up to `pts.len()` points (C++ defaults: 0..1 both axes, theme colour).
pub fn curve_editor_with(ctx: &mut Context, id: &str, size: Vec2, pts: &mut [CurvePoint], count: &mut i32, x0: f32, x1: f32, y0: f32, y1: f32,
                    col: VgColor) -> Response {
    lay_item(ctx);
    Response::new(ctx.curve_editor_points(id, size, pts, count, x0, x1, y0, y1, col))
}
pub fn curve_value(pts: &[CurvePoint], x: f32) -> f32 { crate::widgets::plot::curve_value(pts, x) }
pub fn gradient_editor(ctx: &mut Context, id: &str, size: Vec2, stops: &mut [GradientStop], count: &mut i32) -> Response {
    lay_item(ctx);
    Response::new(ctx.gradient_editor(id, size, stops, count))
}
pub fn gradient_bar(ctx: &mut Context, id: &str, size: Vec2, stops: &[GradientStop]) {
    lay_item(ctx);
    ctx.gradient_bar(id, size, stops);
}
pub fn gradient_sample(stops: &[GradientStop], t: f32) -> Vec4 { crate::widgets::plot::gradient_sample(stops, t) }

// ---------------------------------------------------------------------------
// Date and time
// ---------------------------------------------------------------------------

pub type Date = VgDate;
pub type Time = VgTime;
pub fn calendar(ctx: &mut Context, id: &str, d: &mut Date) -> Response {
    lay_item(ctx);
    Response::new(ctx.calendar_widget(id, d))
}
pub fn date_picker(ctx: &mut Context, label: &str, d: &mut Date) -> Response {
    lay_item(ctx);
    Response::new(ctx.date_combo(label, d))
}
/// C++ default: with seconds.
///
/// Uses `with_seconds = true`; [`time_picker_with`] takes every argument.
pub fn time_picker(ctx: &mut Context, label: &str, t: &mut Time) -> Response { time_picker_with(ctx, label, t, true) }
/// [`time_picker`] with every argument.
///
/// C++ default: with seconds.
pub fn time_picker_with(ctx: &mut Context, label: &str, t: &mut Time, with_seconds: bool) -> Response {
    lay_item(ctx);
    Response::new(ctx.time_stepper_with(label, t, with_seconds))
}

// ---------------------------------------------------------------------------
// Text documents
// ---------------------------------------------------------------------------

pub fn markdown(ctx: &mut Context, source: &str) {
    lay_item(ctx);
    ctx.markdown(source);
}
/// `markdown(source, on_link)`.
pub fn markdown_with_links(ctx: &mut Context, source: &str, on_link: &mut dyn FnMut(&mut Context, &str)) {
    lay_item(ctx);
    ctx.markdown_with_links(source, on_link, 0.0);
}
pub fn rich_text(ctx: &mut Context, tagged: &str) {
    lay_item(ctx);
    ctx.rich_text_tagged(tagged);
}
pub fn calc_rich_text_size(ctx: &Context, tagged: &str) -> Vec2 { ctx.calc_rich_text_size(tagged) }

// ---------------------------------------------------------------------------
// Plots and timelines
// ---------------------------------------------------------------------------

pub fn plot<'c>(ctx: &'c mut Context, id: &str, size: Vec2, x0: f32, x1: f32, y0: f32, y1: f32) -> Scope<'c> {
    lay_item(ctx);
    let o = ctx.begin_plot(id, size, x0, x1, y0, y1);
    Scope::new(ctx, o, Context::end_plot, false)
}
/// `plot_values` with the default arguments.
///
/// Uses `col = AUTO`; [`plot_values_with`] takes every argument.
pub fn plot_values(ctx: &mut Context, label: &str, v: &[f32]) { plot_values_with(ctx, label, v, AUTO) }
/// [`plot_values`] with every argument.
pub fn plot_values_with(ctx: &mut Context, label: &str, v: &[f32], col: VgColor) {
    if !v.is_empty() {
        ctx.plot_values_with(label, v, col);
    }
}
/// `plot_xy` with the default arguments.
///
/// Uses `col = AUTO`; [`plot_xy_with`] takes every argument.
pub fn plot_xy(ctx: &mut Context, label: &str, xs: &[f32], ys: &[f32]) { plot_xy_with(ctx, label, xs, ys, AUTO) }
/// [`plot_xy`] with every argument.
pub fn plot_xy_with(ctx: &mut Context, label: &str, xs: &[f32], ys: &[f32], col: VgColor) {
    if !xs.is_empty() && !ys.is_empty() {
        ctx.plot_xy_with(label, xs, ys, col);
    }
}
/// `plot_hline` with the default arguments.
///
/// Uses `col = AUTO`; [`plot_hline_with`] takes every argument.
pub fn plot_hline(ctx: &mut Context, y: f32) { plot_hline_with(ctx, y, AUTO) }
/// [`plot_hline`] with every argument.
pub fn plot_hline_with(ctx: &mut Context, y: f32, col: VgColor) { ctx.plot_hline_with(y, col); }
/// Open when the timeline is visible; submit tracks only then.
pub fn timeline<'c>(ctx: &'c mut Context, id: &str, size: Vec2, t0: f32, t1: f32, current: &mut f32) -> Scope<'c> {
    lay_item(ctx);
    let o = ctx.begin_timeline(id, size, t0, t1, Some(current));
    Scope::new(ctx, o, Context::end_timeline, true)
}
/// Keys `keys[..count]`, up to `keys.len()`.
pub fn timeline_track(ctx: &mut Context, name: &str, keys: &mut [f32], count: &mut i32) -> Response {
    Response::new(ctx.timeline_track(name, keys, count))
}

// ---------------------------------------------------------------------------
// Data grid
// ---------------------------------------------------------------------------

pub type DataGridColumn = VgDataGridColumn;
pub use crate::app::app_objects::DataGridModel;
/// The clicked row, or -1.
///
/// Uses `size = Vec2::ZERO`, `selected = None`; [`data_grid_with`] takes every argument.
pub fn data_grid(ctx: &mut Context, id: &str, cols: &[DataGridColumn], model: &dyn AppDataGridModel) -> i32 { data_grid_with(ctx, id, cols, model, Vec2::ZERO, None) }
/// [`data_grid`] with every argument.
///
/// The clicked row, or -1.
pub fn data_grid_with(ctx: &mut Context, id: &str, cols: &[DataGridColumn], model: &dyn AppDataGridModel, size: Vec2, selected: Option<&mut i32>) -> i32 {
    lay_item(ctx);
    ctx.data_grid_model(id, cols, model, size, selected)
}

// ---------------------------------------------------------------------------
// Banners
// ---------------------------------------------------------------------------

pub type BannerType = AppBannerType;
/// `banner` with the default arguments.
///
/// Uses `action = None`, `p_open = None`; [`banner_with`] takes every argument.
pub fn banner(ctx: &mut Context, id: &str, kind: BannerType, message: &str) -> bool { banner_with(ctx, id, kind, message, None, None) }
/// [`banner`] with every argument.
pub fn banner_with(ctx: &mut Context, id: &str, kind: BannerType, message: &str, action: Option<&str>, p_open: Option<&mut bool>) -> bool {
    lay_item(ctx);
    ctx.banner_with_action(id, kind, Some(message), action, p_open)
}
/// A snackbar (C++ default duration 4 s).
///
/// Uses `action = None`, `duration = 4.0`; [`snackbar_with`] takes every argument.
pub fn snackbar(ctx: &mut Context, message: &str) { snackbar_with(ctx, message, None, 4.0) }
/// [`snackbar`] with every argument.
///
/// A snackbar (C++ default duration 4 s).
pub fn snackbar_with(ctx: &mut Context, message: &str, action: Option<&str>, duration: f32) { let _ = ctx.snackbar_with(message, action, duration); }
pub fn render_snackbars(ctx: &mut Context) -> i32 { ctx.render_snackbars() }

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

/// `perf_hud` with the default arguments.
///
/// Uses `p_open = None`; [`perf_hud_with`] takes every argument.
pub fn perf_hud(ctx: &mut Context) { perf_hud_with(ctx, None) }
/// [`perf_hud`] with every argument.
pub fn perf_hud_with(ctx: &mut Context, p_open: Option<&mut bool>) { ctx.perf_hud_with(p_open); }
pub fn perf_hud_contents(ctx: &mut Context) { ctx.perf_hud_contents(); }
/// (from, to) when an item was dropped on item `index`.
pub fn reorder_item(ctx: &mut Context, payload_type: &str, index: i32) -> Option<(i32, i32)> { ctx.reorder_item(payload_type, index) }
pub fn reorder_apply<T>(arr: &mut [T], from: i32, to: i32) { crate::widgets::layout_views::reorder_apply(arr, from, to); }

// ---------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------

pub type StringCatalog = VgStringCatalog;
/// The context's catalog entry for the current locale (`i18n_add` fills it).
pub fn tr(ctx: &mut Context, key: &str) -> String { ctx.tr(key) }

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        let mut c = Context::new();
        c.set_fixed_delta_time(1.0 / 60.0);
        c.set_display_size(Vec2::new(800.0, 600.0));
        c
    }

    #[test]
    fn row_puts_items_on_one_line_and_balances() {
        let mut c = ctx();
        c.new_frame();
        let mut ys = Vec::new();
        {
            let mut w = window_with(&mut c, "W", WindowOpts { size: Vec2::new(400.0, 300.0), ..Default::default() });
            assert!(w.is_open());
            row(&mut w, |c| {
                let _ = button(c, "A");
                ys.push(c.get_item_rect_min().y);
                let _ = button_with(c, "B", ButtonOpts { primary: true, ..Default::default() });
                ys.push(c.get_item_rect_min().y);
                column(c, |c| {
                    text(c, "one");
                    text(c, "two");
                });
            });
            text(&mut w, "below");
        }
        assert_eq!(ys[0], ys[1]);
        assert_eq!(LAY.with(|s| s.borrow().count), 0);
        assert!(c.style_color_stack.is_empty());
        c.render();
    }

    #[test]
    fn scopes_and_widgets_route() {
        let mut c = ctx();
        c.new_frame();
        let (mut v, mut i, mut b, mut s) = (0.5f32, 2i32, false, String::new());
        let mut col4 = Vec4::new(1.0, 0.0, 0.0, 1.0);
        let mut colc = Color::rgba(0, 255, 0, 255);
        {
            let mut w = window(&mut c, "W");
            let _ = slider(&mut w, "f", &mut v, 0.0, 1.0).tooltip(&mut Context::new(), "unused");
            let _ = slider(&mut w, "i", &mut i, 0, 10);
            let _ = drag(&mut w, "d", &mut v, 1.0, 0.0, 0.0);
            let _ = input(&mut w, "n", &mut i);
            let _ = input_text(&mut w, "s", &mut s);
            let _ = checkbox(&mut w, "b", &mut b);
            let _ = color_edit(&mut w, "c4", &mut col4);
            let _ = color_edit(&mut w, "cc", &mut colc);
            let mut cur = 0;
            let _ = combo_zero_separated(&mut w, "z", &mut cur, "One\0Two\0Three\0");
            let _ = combo_items(&mut w, "ci", &mut cur, &[]);
            {
                let mut t = table(&mut w, "T", 0);
                assert!(!t.is_open(), "no columns: not open");
                t.text("still usable");
            }
            {
                let _sc = style_color(&mut w, StyleColor::Text, Vec4::new(2.0, f32::NAN, 0.5, 1.0));
            }
            {
                let mut sv = style_var(&mut w, StyleVar::Alpha, 0.5);
                let _sv2 = style_var(&mut sv, StyleVar::FramePadding, Vec2::new(1.0, 1.0)); // nests through the outer scope
            }
            {
                let mut i1 = id(&mut w, "x");
                let mut i2 = id(&mut i1, &3i32);
                text(&mut i2, "inside two ids");
            }
            let mut open = true;
            let r = chip_with(&mut w, "tag", Some(&mut open));
            assert!(!r.clicked());
            assert_eq!(breadcrumb(&mut w, &[]), -1);
            let _ = rating(&mut w, "", &mut i);
            let _ = stepper(&mut w, "st", &mut i);
            let mut p = 0.0f32;
            let _ = property(&mut w, "p", &mut p);
        }
        assert!(c.style_color_stack.is_empty());
        assert!(c.style_var_stack.is_empty());
        c.render();
    }

    #[test]
    fn colors_clamp_like_cpp() {
        assert_eq!(to_color(Vec4::new(2.0, f32::NAN, -1.0, 0.5)), Color::from_float(1.0, 0.0, 0.0, 0.5));
        let r = Response::new(true).on_click(|| {}).on_change(|| {});
        assert!(bool::from(r));
        assert_eq!(value_or(&Err::<i32, ()>(()), 7), 7);
        assert_eq!(value_or(&Ok::<i32, ()>(3), 7), 3);
        let mut seen = 0;
        let _ = on_value(&Ok::<i32, ()>(5), |v| seen = *v);
        assert_eq!(seen, 5);
        assert!(valid_in_range(5, 1, 10));
        assert!(!valid_in_range(0.5f32, 1.0, 2.0));
        assert_eq!(Gizmo::TRANSLATE, GizmoOp::TRANSLATE);
    }

    #[test]
    fn swipe_row_ends_the_row() {
        let mut c = ctx();
        c.new_frame();
        {
            let mut w = window(&mut c, "W");
            let s = swipe_row(&mut w, "row", SwipeAction::default(), SwipeAction::default(), |c| text(c, "content"));
            assert_eq!(s, Swipe::None);
        }
        c.render();
    }
}
