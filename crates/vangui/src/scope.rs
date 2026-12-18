//! RAII scopes over a context: the `VgScoped*` guards of `vg_oneliners.h` and
//! the `van::Scope` of `van.h`.
//!
//! A [`Scope`] borrows the context and dereferences to it, so the body of the
//! scope keeps calling widgets through it; the matching `end_*()` runs when
//! the scope is dropped (or [`Scope::close`]d), exactly when the C++
//! destructor would run it:
//!
//! ```
//! # use vangui::{Context, Vec2, WindowFlags};
//! # let mut ctx = Context::new();
//! # ctx.set_display_size(Vec2::new(800.0, 600.0));
//! # ctx.new_frame();
//! {
//!     let mut w = ctx.scoped_window("Stats");
//!     if w.is_open() {
//!         w.text("Hello");          // the scope derefs to the context
//!     }
//! }                                  // end() runs here
//! # ctx.render();
//! ```

use core::ops::{Deref, DerefMut};

use crate::core::context::Context;

enum End<'a> {
    Plain(fn(&mut Context)),
    WithArg(fn(&mut Context, f32), f32),
    Boxed(Box<dyn FnOnce(&mut Context) + 'a>),
}

/// A begin/end pair held open over a borrowed context.
pub struct Scope<'a> {
    ctx: &'a mut Context,
    end: Option<End<'a>>,
    open: bool,
    always_end: bool,
}

impl<'a> Scope<'a> {
    /// A scope whose `end` runs on close when the scope is `open`, or always
    /// when `always_end` (windows, children, groups and pushes end even when
    /// their contents are hidden; popups, menus and tabs only when open).
    pub fn new(ctx: &'a mut Context, open: bool, end: fn(&mut Context), always_end: bool) -> Scope<'a> {
        Scope { ctx, end: Some(End::Plain(end)), open, always_end }
    }

    /// Like [`Scope::new`] with an `f32` handed to the end function (an indent width).
    pub fn with_arg(ctx: &'a mut Context, open: bool, end: fn(&mut Context, f32), arg: f32, always_end: bool) -> Scope<'a> {
        Scope { ctx, end: Some(End::WithArg(end, arg)), open, always_end }
    }

    /// Like [`Scope::new`] with any closure as the end (it may capture data,
    /// such as the label `end_loading_overlay` takes).
    pub fn with_fn(ctx: &'a mut Context, open: bool, end: impl FnOnce(&mut Context) + 'a, always_end: bool) -> Scope<'a> {
        Scope { ctx, end: Some(End::Boxed(Box::new(end))), open, always_end }
    }

    /// A scope with nothing to end.
    pub fn none(ctx: &'a mut Context, open: bool) -> Scope<'a> { Scope { ctx, end: None, open, always_end: false } }

    /// Is the scope's content shown (the C++ `operator bool`)?
    #[inline]
    pub fn is_open(&self) -> bool { self.open }

    /// Runs `f` when the scope is open; chains (`van::Scope::then`).
    pub fn then(&mut self, f: impl FnOnce(&mut Context)) -> &mut Self {
        if self.open {
            f(self.ctx);
        }
        self
    }

    /// Ends the scope now (when that end is due); the drop then does nothing.
    pub fn close(&mut self) {
        if let Some(end) = self.end.take() {
            if self.open || self.always_end {
                match end {
                    End::Plain(f) => f(self.ctx),
                    End::WithArg(f, a) => f(self.ctx, a),
                    End::Boxed(f) => f(self.ctx),
                }
            }
        }
    }

    /// Drops the pending end without running it (the caller ended the scope itself).
    pub fn dismiss(&mut self) { self.end = None; }

    /// The borrowed context.
    #[inline]
    pub fn ctx(&mut self) -> &mut Context { self.ctx }
}

impl Deref for Scope<'_> {
    type Target = Context;
    #[inline]
    fn deref(&self) -> &Context { self.ctx }
}

impl DerefMut for Scope<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Context { self.ctx }
}

impl Drop for Scope<'_> {
    fn drop(&mut self) { self.close(); }
}

impl core::fmt::Debug for Scope<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Scope").field("open", &self.open).field("pending_end", &self.end.is_some()).finish()
    }
}

pub(crate) fn pop_style_color_1(c: &mut Context) { c.pop_style_color(); }
pub(crate) fn pop_style_var_1(c: &mut Context) { c.pop_style_var(); }
