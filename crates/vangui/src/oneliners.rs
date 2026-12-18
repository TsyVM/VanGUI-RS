//! One-liners, RAII scopes and generic widgets (port of
//! `include/vangui/vg_oneliners.h`): zero-overhead sugar over the core API.
//!
//! ```
//! # use vangui::{Context, Vec2, WindowFlags, TreeNodeFlags};
//! # let mut ctx = Context::new();
//! # ctx.set_display_size(Vec2::new(800.0, 600.0));
//! let (mut volume, mut level, mut name) = (0.5f32, 3u8, String::from("Ada"));
//! ctx.frame(|ctx| {
//!     ctx.window("Stats", |ctx| {
//!         ctx.text_fmt(format_args!("{} fps", 60));
//!         if ctx.on_button("Save") { /* save() */ }
//!         ctx.slider("Volume", &mut volume, 0.0, 1.0);    // any scalar type
//!         ctx.slider("Level", &mut level, 1, 99);
//!         ctx.input_value("Name", &mut name);              // String or numbers
//!         ctx.tooltip("Saves the file");
//!         ctx.tree("Advanced", |ctx| ctx.text("..."));
//!     });
//! });
//! ```
//!
//! C++ → Rust: the `VgScoped*` guards are `ctx.scoped_*()` returning a
//! [`Scope`] that derefs to the context; the lambda forms take the closure
//! last and hand it the context (`vg::window(name, body)` →
//! `ctx.window(name, |ctx| ..)`, `ctx.window_with(name, p_open, flags, |ctx| ..)`
//! with every argument); `vg::input(label, v)` →
//! [`Context::input_value`] (`Context::input()` is the input state);
//! `vg::combo(label, i, range)` → [`Context::combo_range`];
//! `vg::button(label, action)` → [`Context::button_then`];
//! `vg_static_id` → [`static_id`] (a `const fn`); `text_fmt` & co. take
//! `format_args!`. `VgPlatformBackend` / `VgRendererBackend` are the traits
//! [`crate::platform::Platform`] / [`crate::platform::Renderer`].
//!
//! One C++ bug is not carried over: `VgScopedDisabled(false)` ended a
//! disabled scope it never began (popping an outer `begin_disabled`); here a
//! scope always begins what it ends (`begin_disabled_with(false)` is a no-op push).

use std::any::Any;

use crate::audio::{audio_load_wav_file, AudioClip};
use crate::core::context::Context;
use crate::core::flags::{
    ChildFlags, ColorEditFlags, ComboFlags, HoveredFlags, ItemFlags, SelectableFlags, SliderFlags,
    TabBarFlags, TabItemFlags, TreeNodeFlags, WindowFlags,
};
use crate::core::input_types::{Event, GamepadAxis, GamepadButton};
use crate::core::multi_select::{MultiSelectFlags, SelectionStorage};
use crate::core::number_format::Scalar;
use crate::core::style_types::{Style, StyleColor, StyleVar};
use crate::core::types::{Color, Id, Vec2};
use crate::draw::draw_list::DrawData;
use crate::scope::{pop_style_color_1, pop_style_var_1, Scope};
use crate::tables::{TableColumnFlags, TableFlags};
use crate::video::{VideoFrame, VideoPlayer};

// ---------------------------------------------------------------------------
// Helper traits
// ---------------------------------------------------------------------------

/// What [`Context::scoped_id`] and [`Context::with_id`] accept: a string, an
/// integer or a pointer (the three `push_id` overloads).
pub trait IdSource {
    fn push_onto(&self, ctx: &mut Context);
}
impl IdSource for str {
    fn push_onto(&self, ctx: &mut Context) { ctx.push_id(self); }
}
impl IdSource for &str {
    fn push_onto(&self, ctx: &mut Context) { ctx.push_id(self); }
}
impl IdSource for String {
    fn push_onto(&self, ctx: &mut Context) { ctx.push_id(self); }
}
impl IdSource for i32 {
    fn push_onto(&self, ctx: &mut Context) { ctx.push_id_int(*self); }
}
impl<T> IdSource for *const T {
    fn push_onto(&self, ctx: &mut Context) { ctx.push_id_ptr(*self as usize); }
}

/// An enum [`Context::enum_combo`] can edit: it maps to and from its index in
/// the names list (the C++ `static_cast<i32>` / `static_cast<E>`).
pub trait ComboEnum: Copy {
    fn to_index(self) -> i32;
    fn from_index(index: i32) -> Self;
}
impl ComboEnum for i32 {
    fn to_index(self) -> i32 { self }
    fn from_index(index: i32) -> Self { index }
}

/// A value [`Context::input_value`] edits: `String` or any scalar.
pub trait InputValue {
    fn input(&mut self, ctx: &mut Context, label: &str) -> bool;
}
impl InputValue for String {
    fn input(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.input_text(label, self) }
}
macro_rules! input_value_scalar {
    ($($t:ty),*) => {$(
        impl InputValue for $t {
            fn input(&mut self, ctx: &mut Context, label: &str) -> bool { input_scalar_default(ctx, label, self) }
        }
    )*};
}
input_value_scalar!(i8, u8, i16, u16, i32, u32, i64, u64, f32, f64);

// The C++ `if constexpr` dispatch: f32 -> input_float, f64 -> input_double,
// i32 -> input_int, anything else -> input_scalar with its defaults.
fn input_scalar_default<T: Scalar>(ctx: &mut Context, label: &str, v: &mut T) -> bool {
    let any = v as &mut dyn Any;
    if let Some(f) = any.downcast_mut::<f32>() {
        return ctx.input_float(label, f);
    }
    if let Some(d) = any.downcast_mut::<f64>() {
        return ctx.input_double(label, d);
    }
    if let Some(i) = any.downcast_mut::<i32>() {
        return ctx.input_int(label, i);
    }
    ctx.input_scalar(label, v)
}

#[inline]
fn as_f32<T: Scalar>(v: T) -> f32 { *(&v as &dyn Any).downcast_ref::<f32>().expect("f32") }
#[inline]
fn as_i32<T: Scalar>(v: T) -> i32 { *(&v as &dyn Any).downcast_ref::<i32>().expect("i32") }

/// How a [`ColumnDef`] draws one row's cell.
pub type ColumnRenderFn<'f, T> = Box<dyn Fn(&mut Context, &mut T) + 'f>;

/// One column of [`Context::table_of`]: a header and how a row's cell is drawn
/// (`VgColumnDef<T>`).
pub struct ColumnDef<'f, T> {
    pub header: &'f str,
    pub render: ColumnRenderFn<'f, T>,
    pub flags: TableColumnFlags,
}

impl<'f, T> ColumnDef<'f, T> {
    pub fn new(header: &'f str, render: impl Fn(&mut Context, &mut T) + 'f) -> Self {
        ColumnDef { header, render: Box::new(render), flags: TableColumnFlags::NONE }
    }
    pub fn with_flags(mut self, flags: TableColumnFlags) -> Self {
        self.flags = flags;
        self
    }
}

/// A colour override for [`Context::with_style`] (`VgStyleOverride`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleOverride {
    pub idx: StyleColor,
    pub col: Color,
}

/// Fluent style configuration (`VgStyleBuilder`): starts from the context's
/// style, then [`StyleBuilder::apply`] writes it back.
#[derive(Clone, Debug)]
pub struct StyleBuilder {
    pub style: Style,
}

impl StyleBuilder {
    /// A builder holding a copy of `ctx`'s style (`VgStyleBuilder{}`).
    pub fn new(ctx: &Context) -> StyleBuilder { StyleBuilder { style: ctx.style().clone() } }
    pub fn window_padding(mut self, pad: Vec2) -> Self { self.style.window_padding = pad; self }
    pub fn frame_padding(mut self, pad: Vec2) -> Self { self.style.frame_padding = pad; self }
    pub fn frame_rounding(mut self, r: f32) -> Self { self.style.frame_rounding = r; self }
    pub fn window_rounding(mut self, r: f32) -> Self { self.style.window_rounding = r; self }
    pub fn item_spacing(mut self, sp: Vec2) -> Self { self.style.item_spacing = sp; self }
    pub fn indent_spacing(mut self, sp: f32) -> Self { self.style.indent_spacing = sp; self }
    pub fn font_size(mut self, sz: f32) -> Self { self.style.font_size = sz; self }
    pub fn color(mut self, idx: StyleColor, col: Color) -> Self { self.style.colors[idx] = col; self }
    /// Writes the style into the context (`get_style() = style`).
    pub fn apply(self, ctx: &mut Context) { *ctx.style_mut() = self.style; }
}

/// Compile-time ID: FNV-1a over the bytes (`vg_static_id`). Bytes are widened
/// as MSVC's signed `char`, so non-ASCII text hashes like the C++ build.
pub const fn static_id(s: &str) -> Id {
    let b = s.as_bytes();
    let mut hash: u64 = 14695981039346656037;
    let mut i = 0;
    while i < b.len() {
        hash ^= b[i] as i8 as i64 as u64;
        hash = hash.wrapping_mul(1099511628211);
        i += 1;
    }
    Id(hash)
}

// ---------------------------------------------------------------------------
// Free one-liners (no context)
// ---------------------------------------------------------------------------

/// Loads a WAV file into `clip`; false (clip unchanged) on failure (`load_wav`).
pub fn load_wav(path: impl AsRef<std::path::Path>, clip: &mut AudioClip) -> bool {
    match audio_load_wav_file(path) {
        Ok(c) => {
            *clip = c;
            true
        }
        Err(_) => false,
    }
}

/// Opens an uncompressed AVI into `player` (`open_video`).
pub fn open_video(path: impl AsRef<std::path::Path>, player: &mut VideoPlayer) -> bool { player.open_avi_file(path).is_ok() }

/// The player's current frame (`video_frame`).
pub fn video_frame(player: &VideoPlayer) -> &VideoFrame { player.frame() }

impl Context {
    // -----------------------------------------------------------------------
    // Scoped RAII guards (VgScoped*)
    // -----------------------------------------------------------------------

    /// `VgScopedWindow`: `begin()` now, `end()` when the scope drops (always).
    ///
    /// Uses `p_open = None`, `flags = WindowFlags::NONE`; [`scoped_window_with`](Self::scoped_window_with) takes every argument.
    pub fn scoped_window(&mut self, name: &str) -> Scope<'_> { self.scoped_window_with(name, None, WindowFlags::NONE) }
    /// [`scoped_window`](Self::scoped_window) with every argument.
    ///
    /// `VgScopedWindow`: `begin()` now, `end()` when the scope drops (always).
    pub fn scoped_window_with(&mut self, name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> Scope<'_> {
        let visible = self.begin_with(name, p_open, flags);
        Scope::new(self, visible, Context::end, true)
    }
    /// `VgScopedChild` (the `bool border` overload of `begin_child`); `end_child()` always.
    ///
    /// Uses `size = Vec2::ZERO`, `border = false`, `flags = WindowFlags::NONE`; [`scoped_child_with`](Self::scoped_child_with) takes every argument.
    pub fn scoped_child(&mut self, id: &str) -> Scope<'_> { self.scoped_child_with(id, Vec2::ZERO, false, WindowFlags::NONE) }
    /// [`scoped_child`](Self::scoped_child) with every argument.
    ///
    /// `VgScopedChild` (the `bool border` overload of `begin_child`); `end_child()` always.
    pub fn scoped_child_with(&mut self, id: &str, size: Vec2, border: bool, flags: WindowFlags) -> Scope<'_> {
        let visible = self.begin_child_with(id, size, if border { ChildFlags::BORDERS } else { ChildFlags::NONE }, flags);
        Scope::new(self, visible, Context::end_child, true)
    }
    /// `VgScopedColor`.
    pub fn scoped_color(&mut self, idx: StyleColor, col: Color) -> Scope<'_> {
        self.push_style_color(idx, col);
        Scope::new(self, true, pop_style_color_1, true)
    }
    /// `VgScopedStyleVar` (float).
    pub fn scoped_style_var(&mut self, var: StyleVar, val: f32) -> Scope<'_> {
        self.push_style_var(var, val);
        Scope::new(self, true, pop_style_var_1, true)
    }
    /// `VgScopedStyleVar` (vector).
    pub fn scoped_style_var_vec2(&mut self, var: StyleVar, val: Vec2) -> Scope<'_> {
        self.push_style_var_vec2(var, val);
        Scope::new(self, true, pop_style_var_1, true)
    }
    /// `VgScopedID` (string, integer or pointer).
    pub fn scoped_id<I: IdSource + ?Sized>(&mut self, id: &I) -> Scope<'_> {
        id.push_onto(self);
        Scope::new(self, true, Context::pop_id, true)
    }
    /// `VgScopedDisabled`.
    ///
    /// Uses `disabled = true`; [`scoped_disabled_with`](Self::scoped_disabled_with) takes every argument.
    pub fn scoped_disabled(&mut self) -> Scope<'_> { self.scoped_disabled_with(true) }
    /// [`scoped_disabled`](Self::scoped_disabled) with every argument.
    ///
    /// `VgScopedDisabled`.
    pub fn scoped_disabled_with(&mut self, disabled: bool) -> Scope<'_> {
        self.begin_disabled_with(disabled);
        Scope::new(self, true, Context::end_disabled, true)
    }
    /// `VgScopedGroup`.
    pub fn scoped_group(&mut self) -> Scope<'_> {
        self.begin_group();
        Scope::new(self, true, Context::end_group, true)
    }
    /// `VgScopedTabBar`: `end_tab_bar()` only when visible.
    ///
    /// Uses `flags = TabBarFlags::NONE`; [`scoped_tab_bar_with`](Self::scoped_tab_bar_with) takes every argument.
    pub fn scoped_tab_bar(&mut self, id: &str) -> Scope<'_> { self.scoped_tab_bar_with(id, TabBarFlags::NONE) }
    /// [`scoped_tab_bar`](Self::scoped_tab_bar) with every argument.
    ///
    /// `VgScopedTabBar`: `end_tab_bar()` only when visible.
    pub fn scoped_tab_bar_with(&mut self, id: &str, flags: TabBarFlags) -> Scope<'_> {
        let visible = self.begin_tab_bar_with(id, flags);
        Scope::new(self, visible, Context::end_tab_bar, false)
    }
    /// `VgScopedPopup`: `end_popup()` only when visible.
    ///
    /// Uses `flags = WindowFlags::NONE`; [`scoped_popup_with`](Self::scoped_popup_with) takes every argument.
    pub fn scoped_popup(&mut self, id: &str) -> Scope<'_> { self.scoped_popup_with(id, WindowFlags::NONE) }
    /// [`scoped_popup`](Self::scoped_popup) with every argument.
    ///
    /// `VgScopedPopup`: `end_popup()` only when visible.
    pub fn scoped_popup_with(&mut self, id: &str, flags: WindowFlags) -> Scope<'_> {
        let visible = self.begin_popup_with(id, flags);
        Scope::new(self, visible, Context::end_popup, false)
    }
    /// `VgScopedTreeNode`: `tree_pop()` only when open.
    ///
    /// Uses `flags = TreeNodeFlags::NONE`; [`scoped_tree_node_with`](Self::scoped_tree_node_with) takes every argument.
    pub fn scoped_tree_node(&mut self, label: &str) -> Scope<'_> { self.scoped_tree_node_with(label, TreeNodeFlags::NONE) }
    /// [`scoped_tree_node`](Self::scoped_tree_node) with every argument.
    ///
    /// `VgScopedTreeNode`: `tree_pop()` only when open.
    pub fn scoped_tree_node_with(&mut self, label: &str, flags: TreeNodeFlags) -> Scope<'_> {
        let open = self.tree_node_with(label, flags);
        Scope::new(self, open, Context::tree_pop, false)
    }
    /// `VgScopedMenuBar`.
    pub fn scoped_menu_bar(&mut self) -> Scope<'_> {
        let open = self.begin_menu_bar();
        Scope::new(self, open, Context::end_menu_bar, false)
    }
    /// `VgScopedMenu`.
    ///
    /// Uses `enabled = true`; [`scoped_menu_with`](Self::scoped_menu_with) takes every argument.
    pub fn scoped_menu(&mut self, label: &str) -> Scope<'_> { self.scoped_menu_with(label, true) }
    /// [`scoped_menu`](Self::scoped_menu) with every argument.
    ///
    /// `VgScopedMenu`.
    pub fn scoped_menu_with(&mut self, label: &str, enabled: bool) -> Scope<'_> {
        let open = self.begin_menu_with(label, enabled);
        Scope::new(self, open, Context::end_menu, false)
    }
    /// `VgScopedCombo`.
    ///
    /// Uses `flags = ComboFlags::NONE`; [`scoped_combo_with`](Self::scoped_combo_with) takes every argument.
    pub fn scoped_combo(&mut self, label: &str, preview: &str) -> Scope<'_> { self.scoped_combo_with(label, preview, ComboFlags::NONE) }
    /// [`scoped_combo`](Self::scoped_combo) with every argument.
    ///
    /// `VgScopedCombo`.
    pub fn scoped_combo_with(&mut self, label: &str, preview: &str, flags: ComboFlags) -> Scope<'_> {
        let open = self.begin_combo_with(label, preview, flags);
        Scope::new(self, open, Context::end_combo, false)
    }
    /// `VgScopedTable`.
    ///
    /// Uses `flags = TableFlags::NONE`, `size = Vec2::ZERO`; [`scoped_table_with`](Self::scoped_table_with) takes every argument.
    pub fn scoped_table(&mut self, id: &str, columns: i32) -> Scope<'_> { self.scoped_table_with(id, columns, TableFlags::NONE, Vec2::ZERO) }
    /// [`scoped_table`](Self::scoped_table) with every argument.
    ///
    /// `VgScopedTable`.
    pub fn scoped_table_with(&mut self, id: &str, columns: i32, flags: TableFlags, size: Vec2) -> Scope<'_> {
        let open = self.begin_table_with(id, columns, flags, size, 0.0);
        Scope::new(self, open, Context::end_table, false)
    }
    /// `VgScopedTabItem`.
    ///
    /// Uses `p_open = None`, `flags = TabItemFlags::NONE`; [`scoped_tab_item_with`](Self::scoped_tab_item_with) takes every argument.
    pub fn scoped_tab_item(&mut self, label: &str) -> Scope<'_> { self.scoped_tab_item_with(label, None, TabItemFlags::NONE) }
    /// [`scoped_tab_item`](Self::scoped_tab_item) with every argument.
    ///
    /// `VgScopedTabItem`.
    pub fn scoped_tab_item_with(&mut self, label: &str, p_open: Option<&mut bool>, flags: TabItemFlags) -> Scope<'_> {
        let open = self.begin_tab_item_with(label, p_open, flags);
        Scope::new(self, open, Context::end_tab_item, false)
    }
    /// `VgScopedTooltip`.
    pub fn scoped_tooltip(&mut self) -> Scope<'_> {
        let open = self.begin_tooltip();
        Scope::new(self, open, Context::end_tooltip, false)
    }
    /// `VgScopedItemWidth`.
    pub fn scoped_item_width(&mut self, w: f32) -> Scope<'_> {
        self.push_item_width(w);
        Scope::new(self, true, Context::pop_item_width, true)
    }
    /// `VgScopedIndent` (0 = the style's indent spacing).
    ///
    /// Uses `width = 0.0`; [`scoped_indent_with`](Self::scoped_indent_with) takes every argument.
    pub fn scoped_indent(&mut self) -> Scope<'_> { self.scoped_indent_with(0.0) }
    /// [`scoped_indent`](Self::scoped_indent) with every argument.
    ///
    /// `VgScopedIndent` (0 = the style's indent spacing).
    pub fn scoped_indent_with(&mut self, width: f32) -> Scope<'_> {
        self.indent_with(width);
        Scope::with_arg(self, true, Context::unindent_with, width, true)
    }
    /// `VgScopedFont` (the font at its native size).
    pub fn scoped_font(&mut self, font_index: usize) -> Scope<'_> {
        self.push_font(font_index, 0.0);
        Scope::new(self, true, Context::pop_font, true)
    }

    // -----------------------------------------------------------------------
    // The RAII scopes of the module headers (VgOpacityScope, VgTransformScope,
    // VgStyleSheetScope, VgBoxScope, VgInvalidScope, VgLoadingOverlayScope)
    // -----------------------------------------------------------------------

    /// `VgOpacityScope`: `push_opacity` now, `pop_opacity` on drop (`None` = the current window's list).
    ///
    /// Uses `target = None`; [`scoped_opacity_with`](Self::scoped_opacity_with) takes every argument.
    pub fn scoped_opacity(&mut self, alpha: f32) -> Scope<'_> { self.scoped_opacity_with(alpha, None) }
    /// [`scoped_opacity`](Self::scoped_opacity) with every argument.
    ///
    /// `VgOpacityScope`: `push_opacity` now, `pop_opacity` on drop (`None` = the current window's list).
    pub fn scoped_opacity_with(&mut self, alpha: f32, target: Option<crate::core::context::DrawTarget>) -> Scope<'_> {
        self.push_opacity_with(alpha, target);
        Scope::new(self, true, Context::pop_opacity, true)
    }
    /// `VgTransformScope`.
    ///
    /// Uses `target = None`; [`scoped_transform_with`](Self::scoped_transform_with) takes every argument.
    pub fn scoped_transform(&mut self, m: &crate::effects::draw::Transform) -> Scope<'_> { self.scoped_transform_with(m, None) }
    /// [`scoped_transform`](Self::scoped_transform) with every argument.
    ///
    /// `VgTransformScope`.
    pub fn scoped_transform_with(&mut self, m: &crate::effects::draw::Transform, target: Option<crate::core::context::DrawTarget>) -> Scope<'_> {
        self.push_transform_with(m, target);
        Scope::new(self, true, Context::pop_transform, true)
    }
    /// `VgStyleSheetScope` (the leading dot of the selector is optional).
    pub fn scoped_style_sheet(&mut self, selector: &str) -> Scope<'_> {
        self.push_style_sheet_scope(selector);
        Scope::new(self, true, Context::pop_style_sheet_scope, true)
    }
    /// `VgBoxScope`: ends the box begun by `begin_hbox` / `begin_vbox` / `begin_grid` on drop.
    pub fn scoped_box(&mut self) -> Scope<'_> { Scope::new(self, true, Context::end_box, true) }
    /// `VgInvalidScope`: the fields of the scope are tinted invalid when `invalid`.
    pub fn scoped_invalid(&mut self, invalid: bool) -> Scope<'_> {
        if invalid {
            self.push_invalid();
        }
        Scope::new(self, invalid, Context::pop_invalid, false)
    }
    /// `VgLoadingOverlayScope`: open when the overlay is visible;
    /// `end_loading_overlay_with(label)` always runs on drop.
    pub fn scoped_loading_overlay<'s>(&'s mut self, id: &str, busy: bool, label: Option<&'s str>) -> Scope<'s> {
        let visible = self.begin_loading_overlay(id, busy);
        Scope::with_fn(self, visible, move |c| c.end_loading_overlay_with(label), true)
    }

    // -----------------------------------------------------------------------
    // Enum combo, table_of, list_of, prop, with_style
    // -----------------------------------------------------------------------

    /// Combo over an enum's values named by `names[index]` (`enum_combo`).
    pub fn enum_combo<E: ComboEnum>(&mut self, label: &str, value: &mut E, names: &[&str]) -> bool {
        let current = value.to_index();
        let count = names.len() as i32;
        let mut changed = false;
        let preview = if current >= 0 && current < count { names[current as usize] } else { "???" };
        if self.begin_combo(label, preview) {
            for i in 0..count {
                let selected = i == current;
                if self.selectable_with(names[i as usize], selected, SelectableFlags::NONE, Vec2::ZERO) {
                    *value = E::from_index(i);
                    changed = true;
                }
            }
            self.end_combo();
        }
        changed
    }

    /// A table of `items`, one row each, with a header row (`table_of`);
    /// false when the table is not visible.
    ///
    /// Uses `flags = TableFlags::NONE`; [`table_of_with`](Self::table_of_with) takes every argument.
    pub fn table_of<T>(&mut self, label: &str, items: &mut [T], columns: &[ColumnDef<'_, T>]) -> bool { self.table_of_with(label, items, columns, TableFlags::NONE) }
    /// [`table_of`](Self::table_of) with every argument.
    ///
    /// A table of `items`, one row each, with a header row (`table_of`);
    /// false when the table is not visible.
    pub fn table_of_with<T>(&mut self, label: &str, items: &mut [T], columns: &[ColumnDef<'_, T>], flags: TableFlags) -> bool {
        let col_count = columns.len() as i32;
        if !self.begin_table_with(label, col_count, flags, Vec2::ZERO, 0.0) {
            return false;
        }
        for col in columns {
            self.table_setup_column_with(col.header, col.flags, 0.0, Id::NONE);
        }
        self.table_headers_row();
        for item in items.iter_mut() {
            self.table_next_row();
            for col in columns {
                let _ = self.table_next_column();
                (col.render)(self, item);
            }
        }
        self.end_table();
        true
    }

    /// A list box of `items` labelled by `label_fn`; clicking selects (`list_of`).
    ///
    /// Uses `size = Vec2::ZERO`; [`list_of_with`](Self::list_of_with) takes every argument.
    pub fn list_of<T, S: AsRef<str>>(&mut self, label: &str, items: &[T], selected: &mut i32, label_fn: impl FnMut(&T) -> S) -> bool { self.list_of_with(label, items, selected, label_fn, Vec2::ZERO) }
    /// [`list_of`](Self::list_of) with every argument.
    ///
    /// A list box of `items` labelled by `label_fn`; clicking selects (`list_of`).
    pub fn list_of_with<T, S: AsRef<str>>(&mut self, label: &str, items: &[T], selected: &mut i32, mut label_fn: impl FnMut(&T) -> S,
                                     size: Vec2) -> bool {
        let mut changed = false;
        if self.begin_list_box_with(label, size) {
            for (idx, item) in items.iter().enumerate() {
                let idx = idx as i32;
                let is_sel = idx == *selected;
                let item_label = label_fn(item);
                if self.selectable_with(item_label.as_ref(), is_sel, SelectableFlags::NONE, Vec2::ZERO) {
                    *selected = idx;
                    changed = true;
                }
            }
            self.end_list_box();
        }
        changed
    }

    /// Labeled property row: the label, then the widget at x = 140 filling the
    /// rest of the line (`prop`).
    pub fn prop<R>(&mut self, label: &str, widget_fn: impl FnOnce(&mut Context) -> R) -> R {
        self.text(label);
        self.same_line_with(140.0, -1.0);
        self.push_item_width(-1.0);
        let result = widget_fn(self);
        self.pop_item_width();
        result
    }

    /// Colour overrides for the duration of `f` (`with_style`).
    pub fn with_style(&mut self, overrides: &[StyleOverride], f: impl FnOnce(&mut Context)) {
        for o in overrides {
            self.push_style_color(o.idx, o.col);
        }
        f(self);
        for _ in overrides {
            self.pop_style_color();
        }
    }

    /// A [`StyleBuilder`] starting from this context's style.
    pub fn style_builder(&self) -> StyleBuilder { StyleBuilder::new(self) }

    // -----------------------------------------------------------------------
    // Type-safe formatted text
    // -----------------------------------------------------------------------

    /// `text_fmt("{} fps", fps)` → `ctx.text_fmt(format_args!("{} fps", fps))`.
    pub fn text_fmt(&mut self, args: core::fmt::Arguments<'_>) {
        let s = args.to_string();
        self.text_unformatted(&s);
    }
    /// Coloured formatted text (`text_colored_fmt`).
    pub fn text_colored_fmt(&mut self, col: Color, args: core::fmt::Arguments<'_>) {
        let s = args.to_string();
        self.push_style_color(StyleColor::Text, col);
        self.text_unformatted(&s);
        self.pop_style_color();
    }
    /// Bullet + formatted text (`bullet_fmt`).
    pub fn bullet_fmt(&mut self, args: core::fmt::Arguments<'_>) {
        let s = args.to_string();
        self.bullet_text(&s);
    }

    // -----------------------------------------------------------------------
    // Closure-scoped containers: the end call can never be forgotten
    // -----------------------------------------------------------------------

    /// A window whose body runs when visible (`window(name, body)`); true when visible.
    ///
    /// Uses `p_open = None`, `flags = WindowFlags::NONE`; [`window_with`](Self::window_with) takes every argument.
    pub fn window(&mut self, name: &str, body: impl FnOnce(&mut Context)) -> bool { self.window_with(name, None, WindowFlags::NONE, body) }
    /// [`window`](Self::window) with every argument.
    ///
    /// A window whose body runs when visible (`window(name, body)`); true when visible.
    pub fn window_with(&mut self, name: &str, p_open: Option<&mut bool>, flags: WindowFlags, body: impl FnOnce(&mut Context)) -> bool {
        let mut w = self.scoped_window_with(name, p_open, flags);
        if w.is_open() {
            body(w.ctx());
        }
        w.is_open()
    }
    /// A child region (`child(id, size, body, border)`).
    ///
    /// Uses `border = false`; [`child_with`](Self::child_with) takes every argument.
    pub fn child(&mut self, id: &str, size: Vec2, body: impl FnOnce(&mut Context)) -> bool { self.child_with(id, size, false, body) }
    /// [`child`](Self::child) with every argument.
    ///
    /// A child region (`child(id, size, body, border)`).
    pub fn child_with(&mut self, id: &str, size: Vec2, border: bool, body: impl FnOnce(&mut Context)) -> bool {
        let mut c = self.scoped_child_with(id, size, border, WindowFlags::NONE);
        if c.is_open() {
            body(c.ctx());
        }
        c.is_open()
    }
    /// A tree node popped after the body (`tree(label, body, flags)`).
    ///
    /// Uses `flags = TreeNodeFlags::NONE`; [`tree_with`](Self::tree_with) takes every argument.
    pub fn tree(&mut self, label: &str, body: impl FnOnce(&mut Context)) -> bool { self.tree_with(label, TreeNodeFlags::NONE, body) }
    /// [`tree`](Self::tree) with every argument.
    ///
    /// A tree node popped after the body (`tree(label, body, flags)`).
    pub fn tree_with(&mut self, label: &str, flags: TreeNodeFlags, body: impl FnOnce(&mut Context)) -> bool {
        let mut t = self.scoped_tree_node_with(label, flags);
        if t.is_open() {
            body(t.ctx());
        }
        t.is_open()
    }
    /// A collapsing header whose body runs when open (`section`).
    ///
    /// Uses `flags = TreeNodeFlags::NONE`; [`section_with`](Self::section_with) takes every argument.
    pub fn section(&mut self, label: &str, body: impl FnOnce(&mut Context)) -> bool { self.section_with(label, TreeNodeFlags::NONE, body) }
    /// [`section`](Self::section) with every argument.
    ///
    /// A collapsing header whose body runs when open (`section`).
    pub fn section_with(&mut self, label: &str, flags: TreeNodeFlags, body: impl FnOnce(&mut Context)) -> bool {
        let open = self.collapsing_header_with(label, flags);
        if open {
            body(self);
        }
        open
    }
    /// A menu (`menu(label, body, enabled)`).
    ///
    /// Uses `enabled = true`; [`menu_with`](Self::menu_with) takes every argument.
    pub fn menu(&mut self, label: &str, body: impl FnOnce(&mut Context)) -> bool { self.menu_with(label, true, body) }
    /// [`menu`](Self::menu) with every argument.
    ///
    /// A menu (`menu(label, body, enabled)`).
    pub fn menu_with(&mut self, label: &str, enabled: bool, body: impl FnOnce(&mut Context)) -> bool {
        let mut m = self.scoped_menu_with(label, enabled);
        if m.is_open() {
            body(m.ctx());
        }
        m.is_open()
    }
    /// A popup (`popup(id, body)`).
    pub fn popup(&mut self, id: &str, body: impl FnOnce(&mut Context)) -> bool {
        let mut p = self.scoped_popup(id);
        if p.is_open() {
            body(p.ctx());
        }
        p.is_open()
    }
    /// A tab item (`tab(label, body, p_open)`).
    ///
    /// Uses `p_open = None`; [`tab_with`](Self::tab_with) takes every argument.
    pub fn tab(&mut self, label: &str, body: impl FnOnce(&mut Context)) -> bool { self.tab_with(label, None, body) }
    /// [`tab`](Self::tab) with every argument.
    ///
    /// A tab item (`tab(label, body, p_open)`).
    pub fn tab_with(&mut self, label: &str, p_open: Option<&mut bool>, body: impl FnOnce(&mut Context)) -> bool {
        let mut t = self.scoped_tab_item_with(label, p_open, TabItemFlags::NONE);
        if t.is_open() {
            body(t.ctx());
        }
        t.is_open()
    }
    /// A group (`group(body)`).
    pub fn group(&mut self, body: impl FnOnce(&mut Context)) {
        let mut g = self.scoped_group();
        body(g.ctx());
    }
    /// Disabled items when `is_disabled` (`disabled(is_disabled, body)`).
    pub fn disabled(&mut self, is_disabled: bool, body: impl FnOnce(&mut Context)) {
        let mut d = self.scoped_disabled_with(is_disabled);
        body(d.ctx());
    }
    /// Indented items (`indented(body, width)`).
    ///
    /// Uses `width = 0.0`; [`indented_with`](Self::indented_with) takes every argument.
    pub fn indented(&mut self, body: impl FnOnce(&mut Context)) { self.indented_with(0.0, body) }
    /// [`indented`](Self::indented) with every argument.
    ///
    /// Indented items (`indented(body, width)`).
    pub fn indented_with(&mut self, width: f32, body: impl FnOnce(&mut Context)) {
        let mut i = self.scoped_indent_with(width);
        body(i.ctx());
    }
    /// Items under a pushed ID (`with_id(id, body)`).
    pub fn with_id<I: IdSource + ?Sized>(&mut self, id: &I, body: impl FnOnce(&mut Context)) {
        let mut s = self.scoped_id(id);
        body(s.ctx());
    }

    // -----------------------------------------------------------------------
    // Widget one-liners
    // -----------------------------------------------------------------------

    /// Same as `button()`: reads as `if ctx.on_button("Save") { save() }`.
    ///
    /// Uses `size = Vec2::ZERO`; [`on_button_with`](Self::on_button_with) takes every argument.
    pub fn on_button(&mut self, label: &str) -> bool { self.on_button_with(label, Vec2::ZERO) }
    /// [`on_button`](Self::on_button) with every argument.
    ///
    /// Same as `button()`: reads as `if ctx.on_button("Save") { save() }`.
    pub fn on_button_with(&mut self, label: &str, size: Vec2) -> bool { self.button_with(label, size) }
    /// A button that runs `action` when clicked (`button(label, action)`).
    pub fn button_then(&mut self, label: &str, action: impl FnOnce()) -> bool {
        let clicked = self.button(label);
        if clicked {
            action();
        }
        clicked
    }
    /// Tooltip text for the last item, after a short hover delay (`tooltip`).
    pub fn tooltip(&mut self, s: impl AsRef<str>) {
        if self.is_item_hovered_with(HoveredFlags::DELAY_SHORT) && self.begin_tooltip() {
            self.text_unformatted(s.as_ref());
            self.end_tooltip();
        }
    }
    /// "(?)" marker showing `s` when hovered (`help_marker`).
    pub fn help_marker(&mut self, s: &str) {
        self.same_line();
        self.text_disabled("(?)");
        if self.is_item_hovered() && self.begin_tooltip() {
            let w = self.get_font_size() * 30.0;
            self.push_text_wrap_pos_with(w);
            self.text_unformatted(s);
            self.pop_text_wrap_pos();
            self.end_tooltip();
        }
    }

    /// Slider for any scalar type (`slider<T>`): `ctx.slider("Level", &mut level, 1, 99)`.
    pub fn slider<T: Scalar>(&mut self, label: &str, v: &mut T, v_min: T, v_max: T) -> bool {
        // slider_float ("%.3f") / slider_int ("%d") / slider_scalar (default format)
        let any = v as &mut dyn Any;
        if let Some(f) = any.downcast_mut::<f32>() {
            return self.slider_float(label, f, as_f32(v_min), as_f32(v_max));
        }
        if let Some(i) = any.downcast_mut::<i32>() {
            return self.slider_int(label, i, as_i32(v_min), as_i32(v_max));
        }
        self.slider_scalar(label, v, v_min, v_max)
    }
    /// Drag for any scalar type (`drag<T>`); for types other than f32 / i32,
    /// `v_min >= v_max` means no range.
    ///
    /// Uses `speed = 1.0`, `v_min = T::default()`, `v_max = T::default()`; [`drag_with`](Self::drag_with) takes every argument.
    pub fn drag<T: Scalar>(&mut self, label: &str, v: &mut T) -> bool { self.drag_with(label, v, 1.0, T::default(), T::default()) }
    /// [`drag`](Self::drag) with every argument.
    ///
    /// Drag for any scalar type (`drag<T>`); for types other than f32 / i32,
    /// `v_min >= v_max` means no range.
    pub fn drag_with<T: Scalar>(&mut self, label: &str, v: &mut T, speed: f32, v_min: T, v_max: T) -> bool {
        let any = v as &mut dyn Any;
        if let Some(f) = any.downcast_mut::<f32>() {
            return self.drag_float_with(label, f, speed, as_f32(v_min), as_f32(v_max), "%.3f", SliderFlags::NONE);
        }
        if let Some(i) = any.downcast_mut::<i32>() {
            return self.drag_int_with(label, i, speed, as_i32(v_min), as_i32(v_max), "%d", SliderFlags::NONE);
        }
        let ranged = v_min < v_max;
        self.drag_scalar_with(label, v, speed, if ranged { Some(v_min) } else { None }, if ranged { Some(v_max) } else { None }, "",
                         SliderFlags::NONE)
    }
    /// Text or numeric input (`input(label, v)`): `String` or any scalar.
    pub fn input_value<T: InputValue + ?Sized>(&mut self, label: &str, v: &mut T) -> bool { v.input(self, label) }
    /// Combo over any list of strings (`combo(label, current, range)`).
    pub fn combo_range<S: AsRef<str>>(&mut self, label: &str, current: &mut i32, items: &[S]) -> bool {
        let n = items.len() as i32;
        let preview = if *current >= 0 && *current < n { items[*current as usize].as_ref() } else { "" };
        let mut changed = false;
        if self.begin_combo(label, preview) {
            for i in 0..n {
                self.push_id_int(i);
                if self.selectable_with(items[i as usize].as_ref(), i == *current, SelectableFlags::NONE, Vec2::ZERO) {
                    *current = i;
                    changed = true;
                }
                self.pop_id();
            }
            self.end_combo();
        }
        changed
    }
    /// Colour editor for a [`Color`] (`color(label, c, flags)`).
    ///
    /// Uses `flags = ColorEditFlags::NONE`; [`color_with`](Self::color_with) takes every argument.
    pub fn color(&mut self, label: &str, c: &mut Color) -> bool { self.color_with(label, c, ColorEditFlags::NONE) }
    /// [`color`](Self::color) with every argument.
    ///
    /// Colour editor for a [`Color`] (`color(label, c, flags)`).
    pub fn color_with(&mut self, label: &str, c: &mut Color, flags: ColorEditFlags) -> bool {
        let mut v = [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0];
        if !self.color_edit4_with(label, &mut v, flags) {
            return false;
        }
        *c = Color::from_float(v[0], v[1], v[2], v[3]);
        true
    }
    /// A tab bar around `body` (`tab_bar(id, body, flags)`).
    ///
    /// Uses `flags = TabBarFlags::NONE`; [`tab_bar_with`](Self::tab_bar_with) takes every argument.
    pub fn tab_bar(&mut self, id: &str, body: impl FnOnce(&mut Context)) -> bool { self.tab_bar_with(id, TabBarFlags::NONE, body) }
    /// [`tab_bar`](Self::tab_bar) with every argument.
    ///
    /// A tab bar around `body` (`tab_bar(id, body, flags)`).
    pub fn tab_bar_with(&mut self, id: &str, flags: TabBarFlags, body: impl FnOnce(&mut Context)) -> bool {
        let mut b = self.scoped_tab_bar_with(id, flags);
        if b.is_open() {
            body(b.ctx());
        }
        b.is_open()
    }
    /// Items of `body` get an item flag (`item_flag(flag, enabled, body)`).
    pub fn item_flag(&mut self, flag: ItemFlags, enabled: bool, body: impl FnOnce(&mut Context)) {
        self.push_item_flag(flag.bits(), enabled);
        body(self);
        self.pop_item_flag();
    }
    /// A whole multi-select list in one call (Ctrl/Shift-click, Ctrl+A,
    /// box-select, Escape) (`select_list`); true when the selection changed.
    ///
    /// Uses `flags = MultiSelectFlags::BOX_SELECT_1D | MultiSelectFlags::CLEAR_ON_ESCAPE`; [`select_list_with`](Self::select_list_with) takes every argument.
    pub fn select_list<S: AsRef<str>>(&mut self, sel: &mut SelectionStorage, items: &[S]) -> bool { self.select_list_with(sel, items, MultiSelectFlags::BOX_SELECT_1D | MultiSelectFlags::CLEAR_ON_ESCAPE) }
    /// [`select_list`](Self::select_list) with every argument.
    ///
    /// A whole multi-select list in one call (Ctrl/Shift-click, Ctrl+A,
    /// box-select, Escape) (`select_list`); true when the selection changed.
    pub fn select_list_with<S: AsRef<str>>(&mut self, sel: &mut SelectionStorage, items: &[S], flags: MultiSelectFlags) -> bool {
        let n = items.len() as i32;
        let before = sel.size();
        let mut changed = false;
        {
            let io = self.begin_multi_select_with(flags, sel.size(), n);
            changed |= !io.requests.is_empty();
            sel.apply_requests(io, n);
        }
        for i in 0..n {
            self.push_id_int(i);
            self.set_next_item_selection_user_data(i as i64);
            let _ = self.selectable_with(items[i as usize].as_ref(), sel.contains(i as i64), SelectableFlags::NONE, Vec2::ZERO);
            self.pop_id();
        }
        {
            let io = self.end_multi_select();
            changed |= !io.requests.is_empty();
            sel.apply_requests(io, n);
        }
        changed || sel.size() != before
    }
    /// The default flags of `select_list` (BoxSelect1d | ClearOnEscape).
    pub const SELECT_LIST_DEFAULT_FLAGS: MultiSelectFlags =
        MultiSelectFlags::from_bits(MultiSelectFlags::BOX_SELECT_1D.bits() | MultiSelectFlags::CLEAR_ON_ESCAPE.bits());
    /// Labeled value row: the key dimmed, the value at 9 em (`kv`).
    pub fn kv<T: core::fmt::Display + ?Sized>(&mut self, key: &str, value: &T) {
        self.text_disabled(key);
        let x = self.get_font_size() * 9.0;
        self.same_line_with(x, -1.0);
        self.text_fmt(format_args!("{value}"));
    }

    // -----------------------------------------------------------------------
    // Headless helper
    // -----------------------------------------------------------------------

    /// One whole frame: feeds `events`, runs `ui` between `new_frame()` and
    /// `render()`, returns the draw data (`frame(ui, events)`).
    ///
    /// Uses `events = &[]`; [`frame_with`](Self::frame_with) takes every argument.
    pub fn frame(&mut self, ui: impl FnOnce(&mut Context)) -> DrawData<'_> { self.frame_with(&[], ui) }
    /// [`frame`](Self::frame) with every argument.
    ///
    /// One whole frame: feeds `events`, runs `ui` between `new_frame()` and
    /// `render()`, returns the draw data (`frame(ui, events)`).
    pub fn frame_with(&mut self, events: &[Event], ui: impl FnOnce(&mut Context)) -> DrawData<'_> {
        if !events.is_empty() {
            self.feed_events(events);
        }
        self.new_frame();
        ui(self);
        self.render();
        self.draw_data()
    }

    // -----------------------------------------------------------------------
    // Subsystem one-liners: controller, actions, audio
    // -----------------------------------------------------------------------

    pub fn pad(&self, button: GamepadButton) -> bool { self.gamepad_down(button) }
    pub fn on_pad(&self, button: GamepadButton) -> bool { self.gamepad_pressed(button) }
    pub fn pad_axis(&self, axis: GamepadAxis) -> f32 { self.gamepad_axis(axis) }
    /// `pad_stick` with the default arguments.
    ///
    /// Uses `right = false`; [`pad_stick_with`](Self::pad_stick_with) takes every argument.
    pub fn pad_stick(&self) -> Vec2 { self.pad_stick_with(false) }
    /// [`pad_stick`](Self::pad_stick) with every argument.
    pub fn pad_stick_with(&self, right: bool) -> Vec2 { self.gamepad_stick_with(right) }
    /// `pad_trigger` with the default arguments.
    ///
    /// Uses `right = false`; [`pad_trigger_with`](Self::pad_trigger_with) takes every argument.
    pub fn pad_trigger(&self) -> f32 { self.pad_trigger_with(false) }
    /// [`pad_trigger`](Self::pad_trigger) with every argument.
    pub fn pad_trigger_with(&self, right: bool) -> f32 { self.gamepad_trigger_with(right) }
    /// Rumble (C++ default duration 0.2 s).
    ///
    /// Uses `seconds = 0.2`; [`pad_rumble_with`](Self::pad_rumble_with) takes every argument.
    pub fn pad_rumble(&mut self, low: f32, high: f32) -> bool { self.pad_rumble_with(low, high, 0.2) }
    /// [`pad_rumble`](Self::pad_rumble) with every argument.
    ///
    /// Rumble (C++ default duration 0.2 s).
    pub fn pad_rumble_with(&mut self, low: f32, high: f32, seconds: f32) -> bool { self.gamepad_rumble_with(low, high, seconds) }

    pub fn fire(&self, action: &str) -> bool { self.keyinput_pressed(action) }
    pub fn fire_down(&self, action: &str) -> bool { self.keyinput_down(action) }
    /// Axis from two actions or a stick (C++ default stick: LeftX).
    ///
    /// Uses `stick = GamepadAxis::LeftX`; [`move_axis_with`](Self::move_axis_with) takes every argument.
    pub fn move_axis(&self, negative: &str, positive: &str) -> f32 { self.move_axis_with(negative, positive, GamepadAxis::LeftX) }
    /// [`move_axis`](Self::move_axis) with every argument.
    ///
    /// Axis from two actions or a stick (C++ default stick: LeftX).
    pub fn move_axis_with(&self, negative: &str, positive: &str, stick: GamepadAxis) -> f32 { self.keyinput_axis_with(negative, positive, Some(stick)) }

    /// Plays a clip on the context's mixer; true when a voice started (`play_audio`).
    ///
    /// Uses `gain = 1.0`, `pan = 0.0`, `looping = false`; [`play_audio_with`](Self::play_audio_with) takes every argument.
    pub fn play_audio(&mut self, clip: &AudioClip) -> bool { self.play_audio_with(clip, 1.0, 0.0, false) }
    /// [`play_audio`](Self::play_audio) with every argument.
    ///
    /// Plays a clip on the context's mixer; true when a voice started (`play_audio`).
    pub fn play_audio_with(&mut self, clip: &AudioClip, gain: f32, pan: f32, looping: bool) -> bool { self.audio_play_with(clip, gain, pan, looping) != 0 }
}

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
    fn static_id_is_fnv1a_with_signed_chars() {
        // ASCII: plain FNV-1a.
        let mut h: u64 = 14695981039346656037;
        for &b in b"MyWidget" {
            h ^= b as u64;
            h = h.wrapping_mul(1099511628211);
        }
        assert_eq!(static_id("MyWidget"), Id(h));
        // A byte >= 0x80 is widened as a signed char.
        let mut h2: u64 = 14695981039346656037;
        for &b in "é".as_bytes() {
            h2 ^= (b as i8) as i64 as u64;
            h2 = h2.wrapping_mul(1099511628211);
        }
        assert_eq!(static_id("é"), Id(h2));
        const ID: Id = static_id("compile-time");
        assert_ne!(ID, Id::NONE);
    }

    #[test]
    fn scopes_end_what_they_begin() {
        let mut c = ctx();
        c.new_frame();
        {
            let mut w = c.scoped_window("W");
            assert!(w.is_open());
            {
                let _col = w.scoped_color(StyleColor::Text, Color::rgba(255, 0, 0, 255));
            }
            {
                let mut d = w.scoped_disabled_with(false); // must not pop anything it did not push
                d.text("enabled");
            }
            {
                let _i = w.scoped_indent_with(10.0);
            }
            {
                let _id = w.scoped_id("row");
            }
            {
                let _id = w.scoped_id(&5i32);
            }
            w.text("after");
        }
        assert!(c.style_color_stack.is_empty());
        assert!(c.disabled_stack.is_empty());
        c.render();
    }

    #[test]
    fn disabled_false_inside_disabled_true_keeps_outer() {
        let mut c = ctx();
        c.new_frame();
        c.window("W", |c| {
            c.disabled(true, |c| {
                c.disabled(false, |c| c.text("inner"));
                // still inside the outer disabled scope
                assert_eq!(c.disabled_stack.len(), 1);
                assert!(c.disabled_count > 0);
            });
            assert!(c.disabled_stack.is_empty());
        });
        c.render();
    }

    #[test]
    fn closures_run_only_when_visible() {
        let mut c = ctx();
        let mut ran = Vec::new();
        c.frame( |c| {
            c.window("W", |c| {
                ran.push("window");
                c.tree("Closed", |_| ran.push("tree"));
                c.section_with("Open", TreeNodeFlags::DEFAULT_OPEN, |_| ran.push("section"));
                c.group(|_| ran.push("group"));
                c.popup("never", |_| ran.push("popup"));
                c.with_id("x", |_| ran.push("with_id"));
                c.indented(|_| ran.push("indented"));
            });
        });
        assert_eq!(ran, ["window", "section", "group", "with_id", "indented"]);
    }

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Dir4 { North, South, East, West }
    impl ComboEnum for Dir4 {
        fn to_index(self) -> i32 { self as i32 }
        fn from_index(i: i32) -> Self { [Dir4::North, Dir4::South, Dir4::East, Dir4::West][i.clamp(0, 3) as usize] }
    }

    #[test]
    fn generic_widgets_compile_for_every_scalar() {
        let mut c = ctx();
        let (mut a, mut b, mut d, mut e, mut s) = (0.5f32, 3i32, 7u8, 2.0f64, String::from("x"));
        let mut col = Color::rgba(10, 20, 30, 255);
        let mut dir = Dir4::East;
        let mut idx = 1;
        let mut sel = SelectionStorage::default();
        c.frame( |c| {
            c.window("W", |c| {
                c.slider("f", &mut a, 0.0, 1.0);
                c.slider("i", &mut b, 0, 10);
                c.slider("u8", &mut d, 0, 200);
                c.drag_with("d", &mut e, 0.1, 0.0, 0.0);
                c.drag_with("u8d", &mut d, 1.0, 5, 1);
                c.input_value("s", &mut s);
                c.input_value("n", &mut b);
                c.input_value("e", &mut e);
                c.color("c", &mut col);
                c.enum_combo("Dir", &mut dir, &["North", "South", "East", "West"]);
                c.combo_range("Mode", &mut idx, &["A", "B", "C"]);
                c.select_list_with(&mut sel, &["one", "two"], Context::SELECT_LIST_DEFAULT_FLAGS);
                c.kv("FPS", &60);
                c.help_marker("help");
                let r = c.prop("Prop", |c| c.button("x"));
                assert!(!r);
                c.with_style(&[StyleOverride { idx: StyleColor::Button, col: Color::rgba(200, 50, 50, 255) }], |c| {
                    c.button("Delete");
                });
                let mut rows = vec![(1, "a"), (2, "b")];
                let cols = [ColumnDef::new("N", |c: &mut Context, r: &mut (i32, &str)| c.text_fmt(format_args!("{}", r.0))),
                            ColumnDef::new("S", |c: &mut Context, r: &mut (i32, &str)| c.text(r.1))];
                assert!(c.table_of("T", &mut rows, &cols));
                let mut pick = 0;
                c.list_of("L", &rows, &mut pick, |r| r.1);
            });
        });
        assert_eq!(dir, Dir4::East);
        assert!(c.style_color_stack.is_empty());
    }

    #[test]
    fn style_builder_applies() {
        let mut c = ctx();
        let b = c.style_builder().frame_rounding(6.0).item_spacing(Vec2::new(3.0, 4.0)).color(StyleColor::WindowBg, Color::rgba(30, 30, 30, 240));
        b.apply(&mut c);
        assert_eq!(c.style().frame_rounding, 6.0);
        assert_eq!(c.style().item_spacing, Vec2::new(3.0, 4.0));
        assert_eq!(c.style().colors[StyleColor::WindowBg], Color::rgba(30, 30, 30, 240));
    }

    #[test]
    fn frame_returns_draw_data_and_one_liners_route() {
        let mut c = ctx();
        let n = c.frame(|c| { c.window("W", |c| c.text("hi")); }).total_vtx_count;
        assert!(n > 0);
        c.nav_set_gamepad(0.5, 0.0, true, false, false, false, false, false);
        assert!(c.pad(GamepadButton::A));
        assert!(c.pad_axis(GamepadAxis::LeftX) > 0.0); // dead zone applied: 0.5 reads ~0.33
        assert!(!c.fire("nothing bound"));
        let mut clip = AudioClip::default();
        assert!(!load_wav("definitely/not/here.wav", &mut clip));
        let mut player = VideoPlayer::default();
        assert!(!open_video("definitely/not/here.avi", &mut player));
        let _ = video_frame(&player);
    }
}
