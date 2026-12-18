//! Value-type helpers ported from 1.x (port of `include/vangui/util/vg_objects.h`).
//!
//! * [`UndoStack`], [`CommandStack`] — 1.x vangui_undo
//! * [`Connection`], [`Signal`] — 1.x vangui_signals (typed signals)
//! * [`ExitTracker`], [`stagger_delay`] — 1.x vangui_anim
//! * [`StringCatalog`] — 1.x vangui_i18n
//! * [`Reflector`], [`Context::inspect`], [`vg_reflect!`](crate::vg_reflect!) — 1.x vangui_reflect
//! * [`format_relative_time_since`] — 1.x vangui_format
//! * [`Settings`] — 1.x vangui_settings (VanSettings)
//! * [`OnceUponAFrame`], [`TextBuffer`] — 1.x core helpers
//!
//! These objects are owned by the application, so they hold no context
//! state; the ones that need the context (animation clock, widgets) take it
//! as a parameter.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

use crate::core::context::Context;
use crate::core::number_format::{sprintf, Arg};
use crate::core::types::{Id, Vec4};
use crate::util::signals::TaskQueue;
use crate::util::strings::{format_relative_time, string_to_float, string_to_int};

// ---------------------------------------------------------------------------
// Undo / redo
// ---------------------------------------------------------------------------

/// Snapshot undo: record() the value before each edit, undo() / redo() swap
/// it with the current one. Bounded: the oldest snapshot is dropped at capacity.
#[derive(Clone, Debug)]
pub struct UndoStack<T> {
    past: Vec<T>,
    future: Vec<T>,
    cap: usize,
}

impl<T> UndoStack<T> {
    pub fn new(capacity: usize) -> UndoStack<T> { UndoStack { past: Vec::new(), future: Vec::new(), cap: capacity.max(1) } }
    pub fn record(&mut self, current: T) {
        self.past.push(current);
        if self.past.len() > self.cap { let _ = self.past.remove(0); }
        self.future.clear();
    }
    pub fn undo(&mut self, current: &mut T) -> bool {
        let Some(prev) = self.past.pop() else { return false };
        self.future.push(core::mem::replace(current, prev));
        if self.future.len() > self.cap { let _ = self.future.remove(0); }
        true
    }
    pub fn redo(&mut self, current: &mut T) -> bool {
        let Some(next) = self.future.pop() else { return false };
        self.past.push(core::mem::replace(current, next));
        if self.past.len() > self.cap { let _ = self.past.remove(0); }
        true
    }
    pub fn can_undo(&self) -> bool { !self.past.is_empty() }
    pub fn can_redo(&self) -> bool { !self.future.is_empty() }
    pub fn undo_count(&self) -> usize { self.past.len() }
    pub fn redo_count(&self) -> usize { self.future.len() }
    pub fn capacity(&self) -> usize { self.cap }
    pub fn clear(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}

impl<T> Default for UndoStack<T> {
    fn default() -> Self { UndoStack::new(128) }
}

type CmdFn = Box<dyn FnMut()>;

/// Command undo: perform(do, undo) runs `do` now and remembers both halves.
/// A command that calls back into the same stack while it runs is ignored.
pub struct CommandStack {
    past: Vec<(CmdFn, CmdFn)>,
    future: Vec<(CmdFn, CmdFn)>,
    cap: usize,
    busy: bool,
}

impl CommandStack {
    pub fn new(capacity: usize) -> CommandStack { CommandStack { past: Vec::new(), future: Vec::new(), cap: capacity.max(1), busy: false } }
    pub fn perform(&mut self, mut do_fn: CmdFn, undo_fn: CmdFn) {
        if self.busy { return; }
        self.busy = true;
        do_fn();
        self.busy = false;
        self.past.push((undo_fn, do_fn));
        if self.past.len() > self.cap { let _ = self.past.remove(0); }
        self.future.clear();
    }
    pub fn undo(&mut self) -> bool {
        if self.busy { return false; }
        let Some(mut c) = self.past.pop() else { return false };
        self.busy = true;
        (c.0)();
        self.busy = false;
        self.future.push(c);
        true
    }
    pub fn redo(&mut self) -> bool {
        if self.busy { return false; }
        let Some(mut c) = self.future.pop() else { return false };
        self.busy = true;
        (c.1)();
        self.busy = false;
        self.past.push(c);
        true
    }
    pub fn can_undo(&self) -> bool { !self.past.is_empty() }
    pub fn can_redo(&self) -> bool { !self.future.is_empty() }
    pub fn undo_count(&self) -> usize { self.past.len() }
    pub fn redo_count(&self) -> usize { self.future.len() }
    pub fn clear(&mut self) {
        if !self.busy {
            self.past.clear();
            self.future.clear();
        }
    }
}

impl Default for CommandStack {
    fn default() -> Self { CommandStack::new(256) }
}

// ---------------------------------------------------------------------------
// Typed signals
// ---------------------------------------------------------------------------

/// Handle of one slot: disconnects when dropped (`VgConnection`).
#[derive(Default)]
pub struct Connection {
    disc: Option<Box<dyn FnOnce() + Send>>,
}

impl Connection {
    fn new(f: Box<dyn FnOnce() + Send>) -> Connection { Connection { disc: Some(f) } }
    pub fn disconnect(&mut self) {
        if let Some(f) = self.disc.take() { f(); }
    }
    /// Keep the slot connected for the signal's lifetime (drop the handle).
    pub fn release(&mut self) { self.disc = None; }
    pub fn connected(&self) -> bool { self.disc.is_some() }
}

impl Drop for Connection {
    fn drop(&mut self) { self.disconnect(); }
}

thread_local! {
    /// How deep signal handlers are nested on this thread.
    static SIGNAL_EMIT_DEPTH: Cell<i32> = const { Cell::new(0) };
}
const SIGNAL_MAX_DEPTH: i32 = 32;

type SlotFn<A> = Arc<dyn Fn(A) + Send + Sync>;

struct SignalImpl<A> {
    slots: Vec<(u64, SlotFn<A>, bool)>,
    next: u64,
}

/// A thread-safe typed signal (`VgSignal<Args...>`). Slots run on the
/// emitting thread; [`Signal::connect_queued`] runs a slot on the UI thread at
/// the next `new_frame()`.
pub struct Signal<A: Clone + Send + 'static> {
    imp: Arc<Mutex<SignalImpl<A>>>,
}

impl<A: Clone + Send + 'static> Default for Signal<A> {
    fn default() -> Self { Signal { imp: Arc::new(Mutex::new(SignalImpl { slots: Vec::new(), next: 1 })) } }
}

impl<A: Clone + Send + 'static> Signal<A> {
    pub const MAX_SLOTS: usize = 4096;

    pub fn new() -> Signal<A> { Signal::default() }

    /// A full signal gives a disconnected handle.
    pub fn connect(&self, slot: impl Fn(A) + Send + Sync + 'static) -> Connection {
        let id = {
            let mut g = self.imp.lock().unwrap_or_else(|e| e.into_inner());
            if g.slots.len() >= Self::MAX_SLOTS { return Connection::default(); }
            let id = g.next;
            g.next += 1;
            g.slots.push((id, Arc::new(slot), true));
            id
        };
        let weak: Weak<Mutex<SignalImpl<A>>> = Arc::downgrade(&self.imp);
        Connection::new(Box::new(move || {
            if let Some(s) = weak.upgrade() {
                let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(sl) = g.slots.iter_mut().find(|sl| sl.0 == id) { sl.2 = false; }
            }
        }))
    }

    /// The slot runs on the UI thread of the context owning `queue`, whichever thread emits.
    pub fn connect_queued(&self, queue: TaskQueue, slot: impl Fn(&mut Context, A) + Send + Sync + 'static) -> Connection {
        let slot = Arc::new(slot);
        self.connect(move |a: A| {
            let s = slot.clone();
            queue.post(Box::new(move |ctx: &mut Context| s(ctx, a)));
        })
    }

    pub fn emit(&self, a: A) {
        if SIGNAL_EMIT_DEPTH.with(|d| d.get()) >= SIGNAL_MAX_DEPTH { return; }
        let live: Vec<SlotFn<A>> = {
            let mut g = self.imp.lock().unwrap_or_else(|e| e.into_inner());
            let live = g.slots.iter().filter(|s| s.2).map(|s| s.1.clone()).collect();
            g.slots.retain(|s| s.2);
            live
        };
        SIGNAL_EMIT_DEPTH.with(|d| d.set(d.get() + 1));
        for f in live { f(a.clone()); }
        SIGNAL_EMIT_DEPTH.with(|d| d.set(d.get() - 1));
    }

    pub fn disconnect_all(&self) { self.imp.lock().unwrap_or_else(|e| e.into_inner()).slots.clear(); }

    pub fn slot_count(&self) -> usize { self.imp.lock().unwrap_or_else(|e| e.into_inner()).slots.iter().filter(|s| s.2).count() }
}

// ---------------------------------------------------------------------------
// Animation helpers
// ---------------------------------------------------------------------------

/// Delay of the `index`-th item of a staggered entrance: index * step, capped
/// so a long list never waits longer than `max_total` for its last row.
pub fn stagger_delay(index: i32, step: f32, max_total: f32) -> f32 {
    if index <= 0 || !(step > 0.0 && max_total > 0.0) { return 0.0; }
    let d = index as f32 * step;
    if d < max_total { d } else { max_total }
}

#[derive(Clone, Debug)]
struct ExitSlot<T> {
    key: Id,
    value: T,
    seen: u64,
    fade: f32,
}

/// Keeps drawing items after the caller stops submitting them, so a deleted
/// list row can fade out (`VgExitTracker<T, N>`). Fixed capacity: when full,
/// the oldest exiting item is recycled; if every slot is still present the
/// new item is simply not tracked.
#[derive(Clone, Debug)]
pub struct ExitTracker<T: Clone + Default> {
    pub duration: f32,
    slots: Vec<ExitSlot<T>>,
    capacity: usize,
    frame: u64,
}

impl<T: Clone + Default> ExitTracker<T> {
    pub fn new(capacity: usize) -> ExitTracker<T> { ExitTracker { duration: 0.18, slots: Vec::new(), capacity: capacity.max(1), frame: 0 } }
    pub fn begin(&mut self) { self.frame += 1; }
    pub fn present(&mut self, key: Id, value: &T) {
        let frame = self.frame;
        let idx = match self.slots.iter().position(|s| s.key == key) {
            Some(i) => Some(i),
            None => self.alloc(key),
        };
        if let Some(i) = idx {
            let s = &mut self.slots[i];
            s.value = value.clone();
            s.seen = frame;
            s.fade = 1.0;
        }
    }
    fn alloc(&mut self, key: Id) -> Option<usize> {
        if self.slots.len() < self.capacity {
            self.slots.push(ExitSlot { key, value: T::default(), seen: 0, fade: 1.0 });
            return Some(self.slots.len() - 1);
        }
        // Full: recycle the exiting item that has faded the most.
        let frame = self.frame;
        let mut victim: Option<usize> = None;
        for (i, s) in self.slots.iter().enumerate() {
            if s.seen != frame && victim.is_none_or(|v| s.fade < self.slots[v].fade) { victim = Some(i); }
        }
        if let Some(v) = victim { self.slots[v] = ExitSlot { key, value: T::default(), seen: 0, fade: 1.0 }; }
        victim
    }
    /// Calls `f` for every item no longer presented, with its fade (1 -> 0).
    pub fn for_each_exiting(&mut self, ctx: &mut Context, mut f: impl FnMut(&mut Context, &T, f32)) {
        let dt = ctx.anim().get_anim_delta_time();
        let dur = ctx.anim().scaled_fade_duration(self.duration, false);
        let mut i = 0;
        while i < self.slots.len() {
            if self.slots[i].seen != self.frame {
                let s = &mut self.slots[i];
                s.fade = if dur > 0.0 && dt >= 0.0 { s.fade - dt / dur } else { 0.0 };
                if s.fade.is_nan() || s.fade <= 0.0 {
                    // also catches NaN
                    self.slots.swap_remove(i);
                    continue;
                }
                ctx.anim().keep_animating();
                let (v, fade) = (self.slots[i].value.clone(), self.slots[i].fade);
                f(ctx, &v, fade);
            }
            i += 1;
        }
    }
    pub fn exiting_count(&self) -> i32 { self.slots.iter().filter(|s| s.seen != self.frame).count() as i32 }
    pub fn size(&self) -> i32 { self.slots.len() as i32 }
    pub fn clear(&mut self) { self.slots.clear(); }
}

// ---------------------------------------------------------------------------
// String catalog
// ---------------------------------------------------------------------------

fn trim_ws(s: &str) -> &str { s.trim_matches([' ', '\t', '\r', '\n']) }

/// An app-owned key -> text table (1.x VanStringCatalog). The per-context,
/// per-locale catalogs are `i18n_add()` / `tr()`.
#[derive(Clone, Debug, Default)]
pub struct StringCatalog {
    kv: Vec<(String, String)>,
}

impl StringCatalog {
    pub const MAX_ENTRIES: usize = 1 << 20;
    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(kv) = self.kv.iter_mut().find(|kv| kv.0 == key) {
            kv.1 = value.to_string();
            return;
        }
        if self.kv.len() < Self::MAX_ENTRIES { self.kv.push((key.to_string(), value.to_string())); }
    }
    /// The translation, or the key itself when there is none.
    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str { self.kv.iter().find(|kv| kv.0 == key).map_or(key, |kv| kv.1.as_str()) }
    pub fn has(&self, key: &str) -> bool { self.kv.iter().any(|kv| kv.0 == key) }
    pub fn size(&self) -> usize { self.kv.len() }
    pub fn clear(&mut self) { self.kv.clear(); }
    /// "key = value" lines; blank lines and lines starting with ';' or '#' are
    /// skipped. Returns how many entries were set.
    pub fn load_from_memory(&mut self, text: &str) -> i32 {
        let mut added = 0;
        for raw in text.split('\n') {
            let line = trim_ws(raw);
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') { continue; }
            let Some(eq) = line.find('=') else { continue };
            let key = trim_ws(&line[..eq]);
            if key.is_empty() { continue; }
            self.set(key, trim_ws(&line[eq + 1..]));
            added += 1;
        }
        added
    }
}

// ---------------------------------------------------------------------------
// Reflection editor
// ---------------------------------------------------------------------------

/// What [`Context::inspect`] edits: describe each field to the reflector.
///
/// ```
/// use vangui::util::objects::{Describe, Reflector};
/// struct Light { intensity: f32, samples: i32, on: bool }
/// impl Describe for Light {
///     fn describe(&mut self, r: &mut Reflector<'_>) {
///         r.field_f32("Intensity", &mut self.intensity).range(0.0, 10.0).tooltip("lumens");
///         r.field_i32("Samples", &mut self.samples).range(1, 64);
///         r.field_bool("On", &mut self.on);
///     }
/// }
/// ```
pub trait Describe {
    fn describe(&mut self, r: &mut Reflector<'_>);
}

/// Builds field editors (1.x van::Reflector). Each `field_*` returns a
/// builder; the widget is drawn when the builder is dropped (the end of the statement).
pub struct Reflector<'c> {
    pub ctx: &'c mut Context,
    pub changed: bool,
}

/// Common builder state.
struct FieldCommon {
    label: String,
    tip: Option<String>,
    readonly: bool,
}

impl<'c> Reflector<'c> {
    pub fn new(ctx: &'c mut Context) -> Reflector<'c> { Reflector { ctx, changed: false } }

    fn begin_field(&mut self, c: &FieldCommon) {
        if c.readonly { self.ctx.begin_disabled(); }
    }
    fn end_field(&mut self, c: &FieldCommon, was_changed: bool) {
        if let Some(t) = c.tip.as_deref().filter(|t| !t.is_empty()) {
            if self.ctx.is_item_hovered() { self.ctx.set_tooltip(t); }
        }
        if c.readonly { self.ctx.end_disabled(); }
        if was_changed { self.changed = true; }
    }

    pub fn field_f32<'r, 'v>(&'r mut self, label: &str, v: &'v mut f32) -> FieldF<'r, 'c, 'v> {
        FieldF { r: self, c: FieldCommon { label: label.into(), tip: None, readonly: false }, v, mn: 0.0, mx: 0.0, spd: 1.0, fmt: "%.3f".into() }
    }
    pub fn field_i32<'r, 'v>(&'r mut self, label: &str, v: &'v mut i32) -> FieldI<'r, 'c, 'v> {
        FieldI { r: self, c: FieldCommon { label: label.into(), tip: None, readonly: false }, v, mn: 0, mx: 0, spd: 1.0 }
    }
    pub fn field_bool<'r, 'v>(&'r mut self, label: &str, v: &'v mut bool) -> FieldB<'r, 'c, 'v> {
        FieldB { r: self, c: FieldCommon { label: label.into(), tip: None, readonly: false }, v }
    }
    pub fn field_color<'r, 'v>(&'r mut self, label: &str, v: &'v mut Vec4) -> FieldC<'r, 'c, 'v> {
        FieldC { r: self, c: FieldCommon { label: label.into(), tip: None, readonly: false }, v }
    }
    pub fn field_string<'r, 'v>(&'r mut self, label: &str, v: &'v mut String) -> FieldS<'r, 'c, 'v> {
        FieldS { r: self, c: FieldCommon { label: label.into(), tip: None, readonly: false }, v }
    }
    /// A separator, with a heading when given.
    pub fn separator(&mut self, heading: Option<&str>) {
        match heading.filter(|h| !h.is_empty()) {
            Some(h) => self.ctx.separator_text(h),
            None => self.ctx.separator(),
        }
    }
}

macro_rules! field_common {
    () => {
        pub fn tooltip(mut self, t: &str) -> Self {
            self.c.tip = Some(t.to_string());
            self
        }
        pub fn read_only(mut self) -> Self {
            self.c.readonly = true;
            self
        }
    };
}

/// f32 field builder: a slider with a range, else a drag.
pub struct FieldF<'r, 'c, 'v> {
    r: &'r mut Reflector<'c>,
    c: FieldCommon,
    v: &'v mut f32,
    mn: f32,
    mx: f32,
    spd: f32,
    fmt: String,
}

impl FieldF<'_, '_, '_> {
    pub fn range(mut self, a: f32, b: f32) -> Self {
        self.mn = a;
        self.mx = b;
        self
    }
    pub fn speed(mut self, s: f32) -> Self {
        self.spd = s;
        self
    }
    /// Shown after the number, e.g. suffix(" ms"). '%' is not allowed in it.
    pub fn suffix(mut self, s: &str) -> Self {
        if !s.contains('%') { self.fmt = sprintf("%%.2f%.*s", &[Arg::I(16), Arg::S(s)]); }
        self
    }
    field_common!();
}

impl Drop for FieldF<'_, '_, '_> {
    fn drop(&mut self) {
        self.r.begin_field(&self.c);
        let ch = if self.mx > self.mn {
            self.r.ctx.slider_float_with(&self.c.label, self.v, self.mn, self.mx, &self.fmt, crate::core::flags::SliderFlags::NONE)
        } else {
            self.r.ctx.drag_float_with(&self.c.label, self.v, self.spd, 0.0, 0.0, &self.fmt, crate::core::flags::SliderFlags::NONE)
        };
        let c = core::mem::replace(&mut self.c, FieldCommon { label: String::new(), tip: None, readonly: false });
        self.r.end_field(&c, ch);
    }
}

/// i32 field builder.
pub struct FieldI<'r, 'c, 'v> {
    r: &'r mut Reflector<'c>,
    c: FieldCommon,
    v: &'v mut i32,
    mn: i32,
    mx: i32,
    spd: f32,
}

impl FieldI<'_, '_, '_> {
    pub fn range(mut self, a: i32, b: i32) -> Self {
        self.mn = a;
        self.mx = b;
        self
    }
    pub fn speed(mut self, s: f32) -> Self {
        self.spd = s;
        self
    }
    field_common!();
}

impl Drop for FieldI<'_, '_, '_> {
    fn drop(&mut self) {
        self.r.begin_field(&self.c);
        let ch = if self.mx > self.mn {
            self.r.ctx.slider_int(&self.c.label, self.v, self.mn, self.mx)
        } else {
            self.r.ctx.drag_int_with(&self.c.label, self.v, self.spd, 0, 0, "%d", crate::core::flags::SliderFlags::NONE)
        };
        let c = core::mem::replace(&mut self.c, FieldCommon { label: String::new(), tip: None, readonly: false });
        self.r.end_field(&c, ch);
    }
}

/// bool field builder.
pub struct FieldB<'r, 'c, 'v> {
    r: &'r mut Reflector<'c>,
    c: FieldCommon,
    v: &'v mut bool,
}

impl FieldB<'_, '_, '_> {
    field_common!();
}

impl Drop for FieldB<'_, '_, '_> {
    fn drop(&mut self) {
        self.r.begin_field(&self.c);
        let ch = self.r.ctx.checkbox(&self.c.label, self.v);
        let c = core::mem::replace(&mut self.c, FieldCommon { label: String::new(), tip: None, readonly: false });
        self.r.end_field(&c, ch);
    }
}

/// Colour field builder.
pub struct FieldC<'r, 'c, 'v> {
    r: &'r mut Reflector<'c>,
    c: FieldCommon,
    v: &'v mut Vec4,
}

impl FieldC<'_, '_, '_> {
    field_common!();
}

impl Drop for FieldC<'_, '_, '_> {
    fn drop(&mut self) {
        self.r.begin_field(&self.c);
        let mut col = [self.v.x, self.v.y, self.v.z, self.v.w];
        let ch = self.r.ctx.color_edit4(&self.c.label, &mut col);
        if ch { *self.v = Vec4::new(col[0], col[1], col[2], col[3]); }
        let c = core::mem::replace(&mut self.c, FieldCommon { label: String::new(), tip: None, readonly: false });
        self.r.end_field(&c, ch);
    }
}

/// String field builder.
pub struct FieldS<'r, 'c, 'v> {
    r: &'r mut Reflector<'c>,
    c: FieldCommon,
    v: &'v mut String,
}

impl FieldS<'_, '_, '_> {
    field_common!();
}

impl Drop for FieldS<'_, '_, '_> {
    fn drop(&mut self) {
        self.r.begin_field(&self.c);
        let ch = self.r.ctx.input_text(&self.c.label, self.v);
        let c = core::mem::replace(&mut self.c, FieldCommon { label: String::new(), tip: None, readonly: false });
        self.r.end_field(&c, ch);
    }
}

impl Context {
    /// Builds an editor for `obj` (see [`Describe`]). True when a field changed this frame.
    pub fn inspect(&mut self, title: &str, obj: &mut dyn Describe) -> bool {
        if !title.is_empty() { self.separator_text(title); }
        let mut r = Reflector::new(self);
        obj.describe(&mut r);
        r.changed
    }
}

/// One `field_*` per listed member (no ranges or tooltips: implement
/// [`Describe`] by hand for those). `VG_REFLECT_BEGIN / VG_FIELD / VG_GROUP / VG_REFLECT_END`:
///
/// ```
/// struct Cfg { speed: f32, on: bool }
/// vangui::vg_reflect!(Cfg { group "Motion", speed: f32 => "Speed", on: bool => "Enabled" });
/// ```
#[macro_export]
macro_rules! vg_reflect {
    ($t:ty { $($item:tt)* }) => {
        impl $crate::util::objects::Describe for $t {
            fn describe(&mut self, r: &mut $crate::util::objects::Reflector<'_>) {
                $crate::vg_reflect!(@items self, r, $($item)*);
            }
        }
    };
    (@items $s:ident, $r:ident, ) => {};
    (@items $s:ident, $r:ident, group $label:literal $(, $($rest:tt)*)?) => {
        $r.separator(Some($label));
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
    (@items $s:ident, $r:ident, $m:ident : f32 => $label:literal $(, $($rest:tt)*)?) => {
        let _ = $r.field_f32($label, &mut $s.$m);
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
    (@items $s:ident, $r:ident, $m:ident : i32 => $label:literal $(, $($rest:tt)*)?) => {
        let _ = $r.field_i32($label, &mut $s.$m);
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
    (@items $s:ident, $r:ident, $m:ident : bool => $label:literal $(, $($rest:tt)*)?) => {
        let _ = $r.field_bool($label, &mut $s.$m);
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
    (@items $s:ident, $r:ident, $m:ident : color => $label:literal $(, $($rest:tt)*)?) => {
        let _ = $r.field_color($label, &mut $s.$m);
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
    (@items $s:ident, $r:ident, $m:ident : String => $label:literal $(, $($rest:tt)*)?) => {
        let _ = $r.field_string($label, &mut $s.$m);
        $crate::vg_reflect!(@items $s, $r, $($($rest)*)?);
    };
}

// ---------------------------------------------------------------------------
// Settings object
// ---------------------------------------------------------------------------

/// A variable bound to a settings key.
#[derive(Clone, Debug)]
pub enum SettingsBinding {
    Int(Rc<Cell<i32>>),
    Float(Rc<Cell<f32>>),
    Bool(Rc<Cell<bool>>),
    Color(Rc<Cell<Vec4>>),
}

/// An app-owned key / value store with typed accessors, INI text and optional
/// two-way binding to variables (1.x VanSettings, `VgSettings`). `[section]`
/// headers prefix the keys that follow with "section.". Parsing is bounded
/// (1 MiB, 65536 keys); numbers that do not parse fall back to the default.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    kv: Vec<(String, String)>,
    binds: Vec<(String, SettingsBinding)>,
}

impl Settings {
    pub const MAX_BYTES: usize = 1 << 20;
    pub const MAX_ENTRIES: usize = 65536;
    pub const MAX_BINDINGS: usize = 4096;

    pub fn set(&mut self, key: &str, value: &str) {
        if key.is_empty() { return; }
        if let Some(kv) = self.kv.iter_mut().find(|kv| kv.0 == key) {
            kv.1 = value.to_string();
            return;
        }
        if self.kv.len() < Self::MAX_ENTRIES { self.kv.push((key.to_string(), value.to_string())); }
    }
    pub fn get<'a>(&'a self, key: &str, fallback: &'a str) -> &'a str { self.kv.iter().find(|kv| kv.0 == key).map_or(fallback, |kv| kv.1.as_str()) }
    pub fn has(&self, key: &str) -> bool { self.kv.iter().any(|kv| kv.0 == key) }
    pub fn size(&self) -> usize { self.kv.len() }
    pub fn clear(&mut self) { self.kv.clear(); }

    pub fn set_int(&mut self, key: &str, v: i32) { self.set(key, &v.to_string()); }
    pub fn set_float(&mut self, key: &str, v: f32) { self.set(key, &sprintf("%g", &[Arg::F(v as f64)])); }
    pub fn set_bool(&mut self, key: &str, v: bool) { self.set(key, if v { "true" } else { "false" }); }
    pub fn set_color(&mut self, key: &str, c: Vec4) {
        self.set(key, &sprintf("%g,%g,%g,%g", &[Arg::F(c.x as f64), Arg::F(c.y as f64), Arg::F(c.z as f64), Arg::F(c.w as f64)]));
    }
    pub fn get_int(&self, key: &str, fallback: i32) -> i32 { if self.has(key) { string_to_int(self.get(key, ""), fallback) } else { fallback } }
    pub fn get_float(&self, key: &str, fallback: f32) -> f32 {
        if !self.has(key) { return fallback; }
        let v = string_to_float(self.get(key, ""), fallback);
        if v.is_nan() { fallback } else { v } // NaN in the file: keep the default
    }
    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        if !self.has(key) { return fallback; }
        let v = self.get(key, "");
        matches!(v.as_bytes().first(), Some(b'1' | b't' | b'T' | b'y' | b'Y'))
    }
    pub fn get_color(&self, key: &str, fallback: Vec4) -> Vec4 {
        if !self.has(key) { return fallback; }
        let mut out = [fallback.x, fallback.y, fallback.z, fallback.w];
        let mut rest = self.get(key, "");
        for o in out.iter_mut() {
            if rest.is_empty() { break; }
            let comma = rest.find(',');
            let v = string_to_float(trim_ws(match comma { Some(c) => &rest[..c], None => rest }), *o);
            if !v.is_nan() { *o = v; }
            match comma {
                None => break,
                Some(c) => rest = &rest[c + 1..],
            }
        }
        Vec4::new(out[0], out[1], out[2], out[3])
    }

    /// Replaces the store with the INI text. False (store unchanged) when the
    /// text is larger than MAX_BYTES.
    pub fn parse(&mut self, text: &str) -> bool {
        if text.len() > Self::MAX_BYTES { return false; }
        self.kv.clear();
        let mut section = String::new();
        for raw in text.split('\n') {
            let line = trim_ws(raw);
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') { continue; }
            if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
                section = line[1..line.len() - 1].to_string();
                continue;
            }
            let Some(eq) = line.find('=') else { continue };
            let key = trim_ws(&line[..eq]);
            if key.is_empty() { continue; }
            let value = trim_ws(&line[eq + 1..]);
            if section.is_empty() { self.set(key, value); } else { self.set(&format!("{section}.{key}"), value); }
        }
        true
    }
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for (k, v) in &self.kv { out += &format!("{k} = {v}\n"); }
        out
    }
    pub fn load(&mut self, path: impl AsRef<std::path::Path>) -> bool {
        let Ok(meta) = std::fs::metadata(path.as_ref()) else { return false };
        if meta.len() > Self::MAX_BYTES as u64 { return false; }
        let Ok(bytes) = std::fs::read(path.as_ref()) else { return false };
        self.parse(&String::from_utf8_lossy(&bytes))
    }
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> bool { std::fs::write(path.as_ref(), self.dump()).is_ok() }

    /// Binds a shared variable to a key (see pull / push).
    pub fn bind(&mut self, key: &str, binding: SettingsBinding) {
        if key.is_empty() || self.binds.len() >= Self::MAX_BINDINGS { return; }
        self.binds.push((key.to_string(), binding));
    }
    pub fn clear_bindings(&mut self) { self.binds.clear(); }
    /// Store -> variables (a key that is missing leaves its variable alone).
    pub fn pull(&self) {
        for (k, b) in &self.binds {
            match b {
                SettingsBinding::Int(c) => c.set(self.get_int(k, c.get())),
                SettingsBinding::Float(c) => c.set(self.get_float(k, c.get())),
                SettingsBinding::Bool(c) => c.set(self.get_bool(k, c.get())),
                SettingsBinding::Color(c) => c.set(self.get_color(k, c.get())),
            }
        }
    }
    /// Variables -> store.
    pub fn push(&mut self) {
        let binds = self.binds.clone();
        for (k, b) in &binds {
            match b {
                SettingsBinding::Int(c) => self.set_int(k, c.get()),
                SettingsBinding::Float(c) => self.set_float(k, c.get()),
                SettingsBinding::Bool(c) => self.set_bool(k, c.get()),
                SettingsBinding::Color(c) => self.set_color(k, c.get()),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Small 1.x helpers
// ---------------------------------------------------------------------------

/// True the first time it is tested in a frame, false for the rest of it
/// (1.x VanGuiOnceUponAFrame).
#[derive(Debug, Default)]
pub struct OnceUponAFrame {
    frame: Cell<u64>,
    seen: Cell<bool>,
}

impl OnceUponAFrame {
    pub fn new() -> OnceUponAFrame { OnceUponAFrame::default() }
    pub fn test(&self, ctx: &Context) -> bool {
        let frame = ctx.frame_count();
        if self.seen.get() && self.frame.get() == frame { return false; }
        self.seen.set(true);
        self.frame.set(frame);
        true
    }
}

/// A growable text buffer (1.x VanGuiTextBuffer). Appends stop at MAX_BYTES,
/// so a log that is never cleared stays bounded.
#[derive(Clone, Debug, Default)]
pub struct TextBuffer {
    buf: String,
}

impl TextBuffer {
    pub const MAX_BYTES: usize = 64 << 20;
    pub fn view(&self) -> &str { &self.buf }
    pub fn size(&self) -> usize { self.buf.len() }
    pub fn empty(&self) -> bool { self.buf.is_empty() }
    pub fn clear(&mut self) { self.buf.clear(); }
    pub fn reserve(&mut self, capacity: usize) { self.buf.reserve(capacity.min(Self::MAX_BYTES)); }
    pub fn append(&mut self, text: &str) {
        if self.buf.len() >= Self::MAX_BYTES { return; }
        let mut n = text.len().min(Self::MAX_BYTES - self.buf.len());
        while !text.is_char_boundary(n) { n -= 1; }
        self.buf.push_str(&text[..n]);
    }
    /// `appendf`: append formatted text (`buf.appendf(format_args!(...))`).
    pub fn appendf(&mut self, args: std::fmt::Arguments<'_>) { self.append(&std::fmt::format(args)); }
}

/// format_relative_time() of a wall-clock time (seconds since the epoch)
/// against `now`: "5 min ago", "yesterday", "in 3 days".
pub fn format_relative_time_since(when: i64, now: i64) -> String { format_relative_time((now - when) as f64) }

/// The current wall-clock time in seconds since the epoch (`std::time(nullptr)`).
pub fn time_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_commands() {
        let mut u = UndoStack::new(2);
        let mut v = 0;
        u.record(v);
        v = 1;
        u.record(v);
        v = 2;
        assert!(u.undo(&mut v));
        assert_eq!(v, 1);
        assert!(u.redo(&mut v));
        assert_eq!(v, 2);
        let cell = Rc::new(Cell::new(0));
        let (a, b) = (cell.clone(), cell.clone());
        let mut cs = CommandStack::default();
        cs.perform(Box::new(move || a.set(a.get() + 1)), Box::new(move || b.set(b.get() - 1)));
        assert_eq!(cell.get(), 1);
        assert!(cs.undo());
        assert_eq!(cell.get(), 0);
        assert!(cs.redo());
        assert_eq!(cell.get(), 1);
    }

    #[test]
    fn typed_signals_disconnect_on_drop() {
        let s: Signal<i32> = Signal::new();
        let hits = Arc::new(Mutex::new(0));
        let h = hits.clone();
        let mut c = s.connect(move |v| *h.lock().unwrap() += v);
        s.emit(2);
        assert_eq!(s.slot_count(), 1);
        c.disconnect();
        s.emit(5);
        assert_eq!(*hits.lock().unwrap(), 2);
        assert_eq!(s.slot_count(), 0);
        let mut ctx = Context::new();
        let _q = s.connect_queued(ctx.thread_queue(), |c: &mut Context, v: i32| c.debug_log(format!("{v}")));
        s.emit(3);
        assert_eq!(ctx.thread_drain(), 1);
    }

    #[test]
    fn settings_object() {
        let mut s = Settings::default();
        assert!(s.parse("[audio]\nvolume = 0.5\n; c\nmute=yes\n[video]\nsize = 3\ncolor = 1,0.5,0,1\n"));
        assert_eq!(s.get_float("audio.volume", 0.0), 0.5);
        assert!(s.get_bool("audio.mute", false));
        assert_eq!(s.get_int("video.size", 0), 3);
        assert_eq!(s.get_color("video.color", Vec4::new(0.0, 0.0, 0.0, 1.0)), Vec4::new(1.0, 0.5, 0.0, 1.0));
        let vol = Rc::new(Cell::new(0.0f32));
        s.bind("audio.volume", SettingsBinding::Float(vol.clone()));
        s.pull();
        assert_eq!(vol.get(), 0.5);
        vol.set(0.25);
        s.push();
        assert_eq!(s.get("audio.volume", ""), "0.25");
        let mut cat = StringCatalog::default();
        assert_eq!(cat.load_from_memory("hello = Hallo\n#x\nbad\n"), 1);
        assert_eq!(cat.tr("hello"), "Hallo");
        assert_eq!(cat.tr("bye"), "bye");
        assert_eq!(stagger_delay(20, 0.03, 0.35), 0.35);
        let mut tb = TextBuffer::default();
        tb.appendf(format_args!("{}-{}", 1, 2));
        assert_eq!(tb.view(), "1-2");
        assert_eq!(format_relative_time_since(0, 300), "5 min ago");
    }

    #[test]
    fn reflector_draws_fields() {
        struct Light {
            intensity: f32,
            samples: i32,
            on: bool,
        }
        impl Describe for Light {
            fn describe(&mut self, r: &mut Reflector<'_>) {
                r.field_f32("Intensity", &mut self.intensity).range(0.0, 10.0).tooltip("lumens");
                r.field_i32("Samples", &mut self.samples).range(1, 64);
                r.field_bool("On", &mut self.on).read_only();
            }
        }
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.new_frame();
        let mut l = Light { intensity: 1.0, samples: 4, on: true };
        let _ = ctx.begin("Inspector");
        assert!(!ctx.inspect("Light", &mut l));
        ctx.end();
        ctx.render();
    }
}
