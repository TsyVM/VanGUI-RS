//! Shorthand helpers (port of `src/app/vg_shorthand.vg` and
//! `include/vangui/vg_shorthand.h`, the 1.x vangui_shorthand /
//! vangui_widgets_pack): key caps, spacers, badges, label + auto-picked
//! editor, ask / confirm message boxes, debounce / throttle gates and a
//! background-task helper with a busy overlay.
//!
//! ```ignore
//! if ctx.button("Delete") { ctx.ask_confirm("delete"); }
//! if ctx.confirm("delete", "Delete this item?") { do_delete(); }
//! ctx.kbd_combo(&["Ctrl", "Shift", "P"]);
//! ctx.property_range("Gain", &mut gain, 0.0, 2.0);
//! if ctx.debounced("search", 0.25, query_changed) { run_search(&query); }
//! ```
//!
//! C++ → Rust: the `property()` / `bind()` overloads are the generic
//! [`Context::property`] (over [`PropertyValue`]) and [`Context::property_range`];
//! `kbd(a, b[, c[, d]])` → [`Context::kbd_combo`]; `labeled(label, fn)` takes a
//! closure receiving the context; `ask_yes_no(id, message)` →
//! [`Context::ask_yes_no_confirm`]; `VgAsyncTask` → [`AsyncTask`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::app::notify::{NotifyId, NotifyType, NOTIFY_ID_INVALID};
use crate::core::context::{Context, DrawTarget};
use crate::core::flags::WindowFlags;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Vec2, Vec4};
use crate::draw::draw_list::DrawFlags;
use crate::util::thread::ThreadPool;
use crate::widgets::forms::{DialogButtons, DialogResult};

fn sh_key(key: &str, salt: u64) -> u64 {
    let mut h: u64 = 1_469_598_103_934_665_603 ^ salt;
    for &c in key.as_bytes() {
        h ^= c as u64;
        h = h.wrapping_mul(1_099_511_628_211);
    }
    if h != 0 { h } else { 1 }
}

/// A value [`Context::property`] can edit with an auto-picked widget.
pub trait PropertyValue {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool;
}

impl PropertyValue for bool {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.checkbox(label, self) }
}
impl PropertyValue for i32 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.drag_int(label, self) }
}
impl PropertyValue for f32 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.drag_float(label, self) }
}
impl PropertyValue for Vec4 {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool {
        let mut c = [self.x, self.y, self.z, self.w];
        let changed = ctx.color_edit4(label, &mut c);
        *self = Vec4::new(c[0], c[1], c[2], c[3]);
        changed
    }
}
impl PropertyValue for String {
    fn edit(&mut self, ctx: &mut Context, label: &str) -> bool { ctx.input_text(label, self) }
}

/// A value [`Context::property_range`] edits with a slider.
pub trait PropertyRangeValue: Sized {
    fn edit_range(&mut self, ctx: &mut Context, label: &str, mn: Self, mx: Self) -> bool;
}
impl PropertyRangeValue for i32 {
    fn edit_range(&mut self, ctx: &mut Context, label: &str, mn: i32, mx: i32) -> bool { ctx.slider_int(label, self, mn, mx) }
}
impl PropertyRangeValue for f32 {
    fn edit_range(&mut self, ctx: &mut Context, label: &str, mn: f32, mx: f32) -> bool { ctx.slider_float(label, self, mn, mx) }
}

impl Context {
    // ---- Text and spacing --------------------------------------------------

    /// One key cap.
    pub fn kbd(&mut self, key: &str) {
        let Some(w) = self.current_window_for_items() else { return };
        if key.is_empty() { return; }
        let ts = self.calc_text_size_with(key, false, -1.0);
        let h = self.get_text_line_height() + 2.0;
        let wd = (ts.x + 8.0).max(h);
        let p = self.get_cursor_screen_pos();
        let t = DrawTarget::Window(w);
        let (bg, border, text) = (self.style_color(StyleColor::FrameBg, 1.0), self.style_color(StyleColor::Border, 1.0), self.style_color(StyleColor::Text, 1.0));
        self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + wd, p.y + h), bg, 3.0, DrawFlags::NONE);
        self.dl(t).add_rect_with(p, Vec2::new(p.x + wd, p.y + h), border, 3.0, 1.0, DrawFlags::NONE);
        self.dl_text(t, Vec2::new(p.x + (wd - ts.x) * 0.5, p.y + 1.0), text, key.as_bytes(), 0.0);
        self.dummy(Vec2::new(wd, h));
    }

    /// Key caps joined by "+" (C++ `kbd(a, b[, c[, d]])`).
    pub fn kbd_combo(&mut self, keys: &[&str]) {
        for (i, k) in keys.iter().enumerate() {
            if i > 0 {
                self.same_line_with(0.0, 2.0);
                self.text_unformatted("+");
                self.same_line_with(0.0, 2.0);
            }
            self.kbd(k);
        }
    }

    /// Text centred in the space left on the line.
    pub fn centered_text(&mut self, text_value: &str) {
        if self.current_window_for_items().is_none() { return; }
        let avail = self.get_content_region_avail().x;
        let tw = self.calc_text_size_with(text_value, false, -1.0).x;
        if avail > tw {
            let cur = self.get_cursor_screen_pos();
            self.set_cursor_screen_pos(Vec2::new(cur.x + (avail - tw) * 0.5, cur.y));
        }
        self.text_unformatted(text_value);
    }

    /// Vertical gap (C++ default 4).
    ///
    /// Uses `height = 4.0`; [`spacer_with`](Self::spacer_with) takes every argument.
    pub fn spacer(&mut self) { self.spacer_with(4.0) }
    /// [`spacer`](Self::spacer) with every argument.
    ///
    /// Vertical gap (C++ default 4).
    pub fn spacer_with(&mut self, height: f32) { self.dummy(Vec2::new(1.0, height)); }

    /// Horizontal gap that keeps the line (C++ default 4).
    ///
    /// Uses `width = 4.0`; [`hspacer_with`](Self::hspacer_with) takes every argument.
    pub fn hspacer(&mut self) { self.hspacer_with(4.0) }
    /// [`hspacer`](Self::hspacer) with every argument.
    ///
    /// Horizontal gap that keeps the line (C++ default 4).
    pub fn hspacer_with(&mut self, width: f32) {
        self.dummy(Vec2::new(width, 1.0));
        self.same_line_with(0.0, 0.0);
    }

    /// Small coloured pill for status labels (C++ default colour (204, 127, 63)).
    ///
    /// Uses `bg = Color::rgba(204, 127, 63, 255)`; [`text_badge_with`](Self::text_badge_with) takes every argument.
    pub fn text_badge(&mut self, label: &str) { self.text_badge_with(label, Color::rgba(204, 127, 63, 255)) }
    /// [`text_badge`](Self::text_badge) with every argument.
    ///
    /// Small coloured pill for status labels (C++ default colour (204, 127, 63)).
    pub fn text_badge_with(&mut self, label: &str, bg: Color) {
        let Some(w) = self.current_window_for_items() else { return };
        let ts = self.calc_text_size_with(label, false, -1.0);
        let (h, wd) = (ts.y + 2.0, ts.x + 12.0);
        let p = self.get_cursor_screen_pos();
        let t = DrawTarget::Window(w);
        self.dl(t).add_rect_filled_with(p, Vec2::new(p.x + wd, p.y + h), bg, h * 0.5, DrawFlags::NONE);
        self.dl_text(t, Vec2::new(p.x + 6.0, p.y + 1.0), Color::rgba(255, 255, 255, 255), label.as_bytes(), 0.0);
        self.dummy(Vec2::new(wd, h));
    }

    /// A button that toggles `v` and looks pressed while it is true.
    ///
    /// Uses `size = Vec2::ZERO`; [`toggle_button_with`](Self::toggle_button_with) takes every argument.
    pub fn toggle_button(&mut self, label: &str, v: &mut bool) -> bool { self.toggle_button_with(label, v, Vec2::ZERO) }
    /// [`toggle_button`](Self::toggle_button) with every argument.
    ///
    /// A button that toggles `v` and looks pressed while it is true.
    pub fn toggle_button_with(&mut self, label: &str, v: &mut bool, size: Vec2) -> bool {
        let on = *v;
        if on {
            let c = self.style_color(StyleColor::ButtonActive, 1.0);
            self.push_style_color(StyleColor::Button, c);
            self.push_style_color(StyleColor::ButtonHovered, c);
        }
        let clicked = self.button_with(label, size);
        if on { self.pop_style_color_with(2); }
        if clicked { *v = !*v; }
        clicked
    }

    /// `Label   [widget]` on one line (label_width <= 0 = 120).
    ///
    /// Uses `label_width = 120.0`; [`labeled_with`](Self::labeled_with) takes every argument.
    pub fn labeled(&mut self, label: &str, draw_widget: impl FnOnce(&mut Context)) { self.labeled_with(label, draw_widget, 120.0) }
    /// [`labeled`](Self::labeled) with every argument.
    ///
    /// `Label   [widget]` on one line (label_width <= 0 = 120).
    pub fn labeled_with(&mut self, label: &str, draw_widget: impl FnOnce(&mut Context), label_width: f32) {
        let x0 = self.get_cursor_screen_pos().x;
        self.align_text_to_frame_padding();
        self.text_unformatted(label);
        self.same_line();
        let y = self.get_cursor_screen_pos().y;
        self.set_cursor_screen_pos(Vec2::new(x0 + if label_width > 0.0 { label_width } else { 120.0 }, y));
        draw_widget(self);
    }

    // ---- Label + auto-picked editor -----------------------------------------

    /// Checkbox, drag, colour edit or text field, picked by the value's type.
    pub fn property<T: PropertyValue>(&mut self, label: &str, v: &mut T) -> bool { v.edit(self, label) }
    /// A slider for an i32 / f32 within [mn, mx].
    pub fn property_range<T: PropertyRangeValue>(&mut self, label: &str, v: &mut T, mn: T, mx: T) -> bool { v.edit_range(self, label, mn, mx) }
    /// Synonym of [`property`](Self::property).
    pub fn bind_property<T: PropertyValue>(&mut self, label: &str, v: &mut T) -> bool { self.property(label, v) }

    // ---- Toast shortcuts ------------------------------------------------------

    /// Creates (id 0) or updates a persistent toast with a progress bar and
    /// returns its id. fraction < 0 (or not finite) hides the bar.
    pub fn toast_progress(&mut self, notify_id: NotifyId, fraction: f32, message: &str) -> NotifyId {
        let mut id = notify_id;
        if id == NOTIFY_ID_INVALID || !self.is_notification_active(id) {
            id = self.insert_notification(NotifyType::Info, 0.0, message); // as in C++: 0 ms means the default (3 s) lifetime
        }
        self.set_notification_progress(id, if fraction.is_finite() { fraction.min(1.0) } else { -1.0 });
        id
    }

    pub fn toast_dismiss(&mut self, notify_id: NotifyId) { self.dismiss_notification(notify_id); }

    // ---- Ask / confirm message boxes ------------------------------------------

    /// Opens the box drawn by confirm() / prompt() / alert() with the same id.
    pub fn open_message_box(&mut self, id: &str) {
        if id.is_empty() { return; }
        self.enh().parity.asks.insert(sh_key(id, 0xA5), 0);
    }
    pub fn ask_confirm(&mut self, id: &str) { self.open_message_box(id); }
    pub fn ask_yes_no(&mut self, id: &str) { self.open_message_box(id); }
    pub fn ask_prompt(&mut self, id: &str) { self.open_message_box(id); }

    /// Draws the box while it is open; returns the answer on the frame the
    /// user gives it, None otherwise.
    ///
    /// Uses `buttons = DialogButtons::Ok`; [`message_box_asked_with`](Self::message_box_asked_with) takes every argument.
    pub fn message_box_asked(&mut self, id: &str, message: &str) -> DialogResult { self.message_box_asked_with(id, message, DialogButtons::Ok) }
    /// [`message_box_asked`](Self::message_box_asked) with every argument.
    ///
    /// Draws the box while it is open; returns the answer on the frame the
    /// user gives it, None otherwise.
    pub fn message_box_asked_with(&mut self, id: &str, message: &str, buttons: DialogButtons) -> DialogResult {
        let key = sh_key(id, 0xA5);
        let frame = self.frame_count;
        match self.enh().parity.asks.get_mut(&key) {
            Some(f) => *f = frame,
            None => return DialogResult::None,
        }
        // The title is the id without its "##" suffix; the suffix keeps ids unique.
        let title = &id[..id.find("##").unwrap_or(id.len())];
        let r = self.message_box_with(id, if title.is_empty() { "Confirm" } else { title }, message, buttons);
        if r != DialogResult::None { self.enh().parity.asks.remove(&key); }
        r
    }

    /// Yes + No: true on the frame the user clicks Yes.
    pub fn confirm(&mut self, id: &str, message: &str) -> bool { self.message_box_asked_with(id, message, DialogButtons::YesNo) == DialogResult::Yes }
    /// C++ `ask_yes_no(id, message)`: = confirm().
    pub fn ask_yes_no_confirm(&mut self, id: &str, message: &str) -> bool { self.confirm(id, message) }
    /// Ok + Cancel: true on the frame the user clicks Ok.
    pub fn prompt(&mut self, id: &str, message: &str) -> bool { self.message_box_asked_with(id, message, DialogButtons::OkCancel) == DialogResult::Ok }
    /// Ok only: true on the frame it is dismissed with Ok.
    pub fn alert(&mut self, id: &str, message: &str) -> bool { self.message_box_asked(id, message) == DialogResult::Ok }

    // ---- Time gates -------------------------------------------------------------

    /// True once, after `delay_seconds` without another `changed_now == true` call.
    pub fn debounced(&mut self, key: &str, delay_seconds: f32, changed_now: bool) -> bool {
        let now = (self.time as f32) as f64;
        let frame = self.frame_count;
        let s = self.enh().parity.extra(sh_key(key, 0xDB), frame);
        // number = time of the last change (seconds); flag = a change is waiting.
        if changed_now {
            s.number = now;
            s.flag = true;
            return false;
        }
        if !s.flag { return false; }
        if delay_seconds.is_nan() || delay_seconds <= 0.0 || !delay_seconds.is_finite() || now - s.number >= delay_seconds as f64 {
            s.flag = false;
            return true;
        }
        false
    }

    /// True at most once per `interval_seconds`.
    pub fn throttled(&mut self, key: &str, interval_seconds: f32) -> bool {
        let now = (self.time as f32) as f64;
        let frame = self.frame_count;
        let s = self.enh().parity.extra(sh_key(key, 0x7E), frame);
        if !s.flag || interval_seconds.is_nan() || interval_seconds <= 0.0 || !interval_seconds.is_finite() || now - s.number >= interval_seconds as f64 {
            s.flag = true;
            s.number = now;
            return true;
        }
        false
    }

    /// Tray window for the live toasts: how many there are and "Dismiss all"
    /// (C++ default title "Notifications").
    ///
    /// Uses `title = "Notifications"`, `open = None`; [`notification_center_with`](Self::notification_center_with) takes every argument.
    pub fn notification_center(&mut self) { self.notification_center_with("Notifications", None) }
    /// [`notification_center`](Self::notification_center) with every argument.
    ///
    /// Tray window for the live toasts: how many there are and "Dismiss all"
    /// (C++ default title "Notifications").
    pub fn notification_center_with(&mut self, title: &str, open: Option<&mut bool>) {
        if self.begin_with(title, open, WindowFlags::NONE) {
            let live = self.get_notification_count();
            self.text(format!("{live} notification{} on screen", if live == 1 { "" } else { "s" }));
            self.begin_disabled_with(live == 0);
            if self.button("Dismiss all") { self.clear_notifications(); }
            self.end_disabled();
        }
        self.end();
    }
}

/// One task at a time on a [`ThreadPool`], with the state the UI needs (`VgAsyncTask`).
///
/// ```ignore
/// let load = AsyncTask::new(&pool);                // a member of your view
/// if ctx.button("Load") { load.run(|| expensive()); }
/// load.draw_overlay(&mut ctx, Some("Loading model..."));
/// if load.just_finished() { on_loaded(); }
/// ```
pub struct AsyncTask<'p> {
    pool: &'p ThreadPool,
    /// Shared with the worker: the task may outlive this object.
    state: Arc<AsyncState>,
}

#[derive(Default)]
struct AsyncState {
    running: AtomicBool,
    finished: AtomicBool,
}

impl<'p> AsyncTask<'p> {
    pub fn new(pool: &'p ThreadPool) -> AsyncTask<'p> { AsyncTask { pool, state: Arc::new(AsyncState::default()) } }

    /// Starts `work` on the pool. False (and nothing runs) while a task is
    /// still running or when the pool refuses it.
    pub fn run(&self, work: impl FnOnce() + Send + 'static) -> bool {
        if self.state.running.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() { return false; } // busy
        self.state.finished.store(false, Ordering::Release);
        let st = self.state.clone();
        let queued = self.pool.async_run(move || {
            // Whatever the work does (a panic included), the task must end up "not running".
            struct Done(Arc<AsyncState>);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.finished.store(true, Ordering::Release);
                    self.0.running.store(false, Ordering::Release);
                }
            }
            let _done = Done(st);
            work();
        });
        if !queued { self.state.running.store(false, Ordering::Release); }
        queued
    }

    pub fn is_running(&self) -> bool { self.state.running.load(Ordering::Acquire) }

    /// True on the one call following completion, then false again.
    pub fn just_finished(&self) -> bool { self.state.finished.swap(false, Ordering::AcqRel) }

    /// Dims the current window with a spinner and `label` while the task runs
    /// (C++ default "Working...").
    pub fn draw_overlay(&self, ctx: &mut Context, label: Option<&str>) { let _ = ctx.loading_overlay_with("##vg_async_overlay", self.is_running(), label); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, Key, ModFlags};
    use crate::Cond;

    #[test]
    fn gates_properties_and_ask() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut b = false;
        let mut i = 3;
        let mut f = 0.5f32;
        let mut c = Vec4::new(1.0, 0.0, 0.0, 1.0);
        let mut s = String::from("x");
        let mut on = false;
        let mut fired = Vec::new();
        let mut answered = None;
        for frame in 0..12 {
            if frame == 3 { ctx.feed_event(Event::make_key(Key::Escape, true, ModFlags::NONE)); }
            if frame == 4 { ctx.feed_event(Event::make_key(Key::Escape, false, ModFlags::NONE)); }
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(500.0, 500.0));
            ctx.begin("sh");
            ctx.kbd_combo(&["Ctrl", "Shift", "P"]);
            ctx.centered_text("centre");
            ctx.spacer();
            ctx.hspacer();
            ctx.text_badge("Beta");
            ctx.toggle_button("Grid", &mut on);
            ctx.labeled_with("Name", |c: &mut Context| { let _ = c.button("x"); }, 0.0);
            ctx.property("b", &mut b);
            ctx.property("i", &mut i);
            ctx.property("f", &mut f);
            ctx.property("c", &mut c);
            ctx.property("s", &mut s);
            ctx.property_range("r", &mut f, 0.0, 1.0);
            if frame == 0 { ctx.ask_confirm("del##1"); }
            if frame == 1 { assert!(!ctx.confirm("del##1", "Delete?")); }
            if frame >= 2 && answered.is_none() {
                let r = ctx.message_box_asked_with("del##1", "Delete?", DialogButtons::YesNo);
                if r != DialogResult::None { answered = Some(r); }
            }
            // A change at frame 0 and 2: fires once, 0.3 s after the last one.
            if ctx.debounced("q", 0.3, frame == 0 || frame == 2) { fired.push(frame); }
            ctx.end();
            ctx.render();
        }
        assert_eq!(fired, vec![5]);
        assert_eq!(answered, Some(DialogResult::No), "Escape answers No");
        assert!(ctx.throttled("t", 1.0));
        assert!(!ctx.throttled("t", 1.0));
        let id = ctx.toast_progress(0, 0.5, "Uploading");
        assert_eq!(ctx.toast_progress(id, 0.9, "Uploading"), id, "an active toast is updated");
        ctx.toast_dismiss(id);
    }

    #[test]
    fn async_task_runs_once_at_a_time() {
        let pool = ThreadPool::new(1, None);
        let task = AsyncTask::new(&pool);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        assert!(task.run(move || { let _ = rx.recv(); }));
        assert!(task.is_running());
        assert!(!task.run(|| {}), "busy");
        tx.send(()).unwrap();
        for _ in 0..500 {
            if !task.is_running() { break; }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!task.is_running());
        assert!(task.just_finished());
        assert!(!task.just_finished());
        pool.shutdown();
    }
}
