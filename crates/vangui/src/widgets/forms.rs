//! Dialogs, forms, wizard and date / time pickers (port of
//! `src/app/vg_dialogs.vg` and `include/vangui/widgets/vg_forms.h`): the 1.x
//! dialogs / wizard / forms / datetime modules. The message box is a real
//! modal popup (centred by the popup layer), forms are label / editor rows,
//! and the pickers are plain in-window widgets with no hidden state.

use crate::core::context::Context;
use crate::core::flags::{SliderFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::Key;
use crate::core::number_format::{sprintf, Arg};
use crate::core::types::Vec2;
use crate::widgets::common::{cbuf, clampi};

/// Buttons of a [`Context::message_box`] (`VgDialogButtons`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DialogButtons {
    #[default]
    Ok,
    OkCancel,
    YesNo,
    YesNoCancel,
}

/// The answer of a message box (`VgDialogResult`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DialogResult {
    #[default]
    None,
    Ok,
    Cancel,
    Yes,
    No,
}

/// Per-id message box state (`VgDialogState`).
#[derive(Clone, Debug, Default)]
pub(crate) struct DialogState {
    pub last_frame: u64,
    pub name: String,
    pub open: bool,
    pub asked: bool,
    pub frames: i32,
    pub result: DialogResult,
}

impl crate::core::enhance::LastFrame for DialogState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

/// An open form (`VgFormFrame`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FormFrame {
    pub start_x: f32,
    pub label_width: f32,
    pub row: i32,
}

/// Inline wizard state, owned by the caller (`VgWizard`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wizard {
    pub step: i32,
    pub step_count: i32,
    pub finished: bool,
    pub cancelled: bool,
}

impl Default for Wizard {
    fn default() -> Self { Wizard { step: 0, step_count: 1, finished: false, cancelled: false } }
}

/// A calendar date (`VgDate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Date {
    pub year: i32,
    pub month: i32,
    pub day: i32,
}

impl Default for Date {
    fn default() -> Self { Date { year: 2026, month: 1, day: 1 } }
}

/// A time of day (`VgTime`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Time {
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

fn is_leap(year: i32) -> bool { (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 }

fn dlg_days_in_month(year: i32, month: i32) -> i32 {
    match month {
        2 => if is_leap(year) { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0 = Monday ... 6 = Sunday (Sakamoto).
fn first_weekday_monday(year: i32, month: i32) -> i32 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    if month < 3 { y -= 1; }
    let sunday_based = (y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize] + 1) % 7;
    (sunday_based + 6) % 7
}

fn cancel_or_no(buttons: DialogButtons) -> DialogResult {
    if buttons == DialogButtons::Ok || buttons == DialogButtons::OkCancel { DialogResult::Cancel } else { DialogResult::No }
}

impl Context {
    // -----------------------------------------------------------------------
    // Message box
    // -----------------------------------------------------------------------

    /// Modal message box. Call once per frame from inside a window; the
    /// result is None until the user answers. Escape counts as Cancel (or No).
    ///
    /// Uses `buttons = DialogButtons::Ok`; [`message_box_with`](Self::message_box_with) takes every argument.
    pub fn message_box(&mut self, id: &str, title: &str, message: &str) -> DialogResult { self.message_box_with(id, title, message, DialogButtons::Ok) }
    /// [`message_box`](Self::message_box) with every argument.
    ///
    /// Modal message box. Call once per frame from inside a window; the
    /// result is None until the user answers. Escape counts as Cancel (or No).
    pub fn message_box_with(&mut self, id: &str, title: &str, message: &str, buttons: DialogButtons) -> DialogResult {
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let popup_name = format!("{title}###vdlg_{id}");
        let mut dlg = {
            let d = self.enh().dialogs.entry(key).or_default();
            d.last_frame = frame;
            d.clone()
        };
        if !dlg.asked {
            dlg.asked = true;
            dlg.name = id.to_owned();
            dlg.open = true;
            dlg.frames = 0;
            dlg.result = DialogResult::None;
            *self.enh().dialogs.entry(key).or_default() = dlg;
            self.open_popup(&popup_name);
            return DialogResult::None;
        }
        if !dlg.open { return DialogResult::None; }

        let mut result = DialogResult::None;
        if self.begin_popup_modal_with(&popup_name, None, WindowFlags::ALWAYS_AUTO_RESIZE) {
            self.text_unformatted(message);
            self.separator();
            let ok_button = buttons == DialogButtons::Ok || buttons == DialogButtons::OkCancel;
            let yes_button = buttons == DialogButtons::YesNo || buttons == DialogButtons::YesNoCancel;
            let no_button = yes_button;
            let cancel_button = buttons != DialogButtons::Ok && buttons != DialogButtons::YesNo;
            if ok_button && self.button_with("OK", Vec2::new(90.0, 0.0)) {
                result = DialogResult::Ok;
                self.close_current_popup();
            }
            if yes_button && self.button_with("Yes", Vec2::new(90.0, 0.0)) {
                result = DialogResult::Yes;
                self.close_current_popup();
            }
            if no_button {
                if cancel_button { self.same_line(); }
                if self.button_with("No", Vec2::new(90.0, 0.0)) {
                    result = DialogResult::No;
                    self.close_current_popup();
                }
            }
            if cancel_button {
                if ok_button || yes_button { self.same_line(); }
                if self.button_with("Cancel", Vec2::new(90.0, 0.0)) {
                    result = DialogResult::Cancel;
                    self.close_current_popup();
                }
            }
            if result == DialogResult::None && self.is_key_pressed(Key::Escape) {
                result = cancel_or_no(buttons);
                self.close_current_popup();
            }
            self.end_popup();
        }
        if dlg.open && !self.is_popup_open(&popup_name) {
            if result == DialogResult::None { result = cancel_or_no(buttons); }
            dlg.open = false;
            dlg.result = result;
        }
        dlg.frames += 1;
        *self.enh().dialogs.entry(key).or_default() = dlg;
        result
    }

    /// The message box `id` is showing (matched by its name: the popup id
    /// depends on the window id seed).
    pub fn message_box_is_open(&self, id: &str) -> bool {
        self.enhancements.as_deref().is_some_and(|es| es.dialogs.values().any(|d| d.open && d.name == id))
    }

    // -----------------------------------------------------------------------
    // Forms
    // -----------------------------------------------------------------------

    /// Unique item id per form row so two rows never share an editor id.
    fn form_item_id(&mut self) -> String {
        let Some(f) = self.enh().forms.last_mut() else { return "##v".to_owned() };
        let id = format!("##v{}", f.row);
        f.row += 1;
        cbuf(&id, 32).to_owned()
    }

    fn form_label(&mut self, label: &str) {
        let Some(f) = self.enh().forms.last().copied() else {
            self.text_unformatted(label);
            return;
        };
        let row_y = self.get_cursor_pos_y();
        self.text_unformatted(label);
        self.set_cursor_pos(Vec2::new(f.start_x + f.label_width, row_y));
    }

    /// Two-column form: label on the left, editor at `label_width` (<= 0 = 120).
    ///
    /// Uses `label_width = 120.0`; [`form_begin_with`](Self::form_begin_with) takes every argument.
    pub fn form_begin(&mut self, id: &str) { self.form_begin_with(id, 120.0) }
    /// [`form_begin`](Self::form_begin) with every argument.
    ///
    /// Two-column form: label on the left, editor at `label_width` (<= 0 = 120).
    pub fn form_begin_with(&mut self, id: &str, label_width: f32) {
        let frame = FormFrame { start_x: self.get_cursor_pos_x(), label_width: if label_width > 0.0 { label_width } else { 120.0 }, row: 0 };
        self.enh().forms.push(frame);
        self.push_id(id);
    }

    pub fn form_end(&mut self) {
        self.enh().forms.pop();
        self.pop_id();
    }

    pub fn form_input_text(&mut self, label: &str, value: &mut String) -> bool {
        self.form_label(label);
        let id = self.form_item_id();
        self.input_text(&id, value)
    }

    /// `form_input_int` with the default arguments.
    ///
    /// Uses `step = 1`; [`form_input_int_with`](Self::form_input_int_with) takes every argument.
    pub fn form_input_int(&mut self, label: &str, value: &mut i32) -> bool { self.form_input_int_with(label, value, 1) }
    /// [`form_input_int`](Self::form_input_int) with every argument.
    pub fn form_input_int_with(&mut self, label: &str, value: &mut i32, step: i32) -> bool {
        self.form_label(label);
        let id = self.form_item_id();
        self.drag_int_with(&id, value, step as f32, 0, 0, "%d", SliderFlags::NONE)
    }

    /// `form_input_float` with the default arguments.
    ///
    /// Uses `step = 0.1`; [`form_input_float_with`](Self::form_input_float_with) takes every argument.
    pub fn form_input_float(&mut self, label: &str, value: &mut f32) -> bool { self.form_input_float_with(label, value, 0.1) }
    /// [`form_input_float`](Self::form_input_float) with every argument.
    pub fn form_input_float_with(&mut self, label: &str, value: &mut f32, step: f32) -> bool {
        self.form_label(label);
        let id = self.form_item_id();
        self.drag_float_with(&id, value, step, 0.0, 0.0, "%.3f", SliderFlags::NONE)
    }

    pub fn form_checkbox(&mut self, label: &str, value: &mut bool) -> bool {
        self.form_label(label);
        let id = self.form_item_id();
        self.checkbox(&id, value)
    }

    pub fn form_combo(&mut self, label: &str, current: &mut i32, items: &[&str]) -> bool {
        self.form_label(label);
        let id = self.form_item_id();
        self.combo(&id, current, items)
    }

    // -----------------------------------------------------------------------
    // Wizard
    // -----------------------------------------------------------------------

    /// Draws the step header; draw the page, then call [`wizard_end`](Self::wizard_end).
    pub fn wizard_begin(&mut self, id: &str, wizard: &mut Wizard) -> bool {
        self.push_id(id);
        wizard.step_count = wizard.step_count.max(1);
        wizard.step = clampi(wizard.step, 0, wizard.step_count - 1);
        let s = sprintf("Step %d of %d", &[Arg::I(wizard.step as i64 + 1), Arg::I(wizard.step_count as i64)]);
        self.text(&s);
        self.separator();
        true
    }

    /// Draws Back / Next / Finish / Cancel; true when the wizard closed.
    pub fn wizard_end(&mut self, wizard: &mut Wizard) -> bool {
        self.separator();
        let mut closed = false;
        if self.small_button("Back") && wizard.step > 0 { wizard.step -= 1; }
        self.same_line();
        if wizard.step + 1 < wizard.step_count {
            if self.button_with("Next", Vec2::new(90.0, 0.0)) && wizard.step + 1 < wizard.step_count { wizard.step += 1; }
        } else if self.button_with("Finish", Vec2::new(90.0, 0.0)) {
            wizard.finished = true;
            closed = true;
        }
        self.same_line();
        if self.small_button("Cancel") {
            wizard.cancelled = true;
            closed = true;
        }
        self.pop_id();
        closed
    }

    // -----------------------------------------------------------------------
    // Date / time
    // -----------------------------------------------------------------------

    /// Month calendar with < / > navigation (Monday first). True on change.
    pub fn date_picker(&mut self, id: &str, date: &mut Date) -> bool {
        let d = date;
        let mut changed = false;
        // A date from a file or the network can hold anything: bring it into
        // range before it indexes the month tables.
        if d.month < 1 || d.month > 12 {
            d.month = clampi(d.month, 1, 12);
            changed = true;
        }
        if d.year < 1 || d.year > 9999 {
            d.year = clampi(d.year, 1, 9999);
            changed = true;
        }
        self.push_id(id);
        let day_w = (self.get_frame_height() * 1.35).max(28.0);
        if self.small_button("<") {
            d.month -= 1;
            if d.month < 1 {
                d.month = 12;
                d.year -= 1;
            }
            changed = true;
        }
        self.same_line();
        let ym = sprintf("%04d-%02d", &[Arg::I(d.year as i64), Arg::I(d.month as i64)]);
        self.text(&ym);
        self.same_line();
        if self.small_button(">") {
            d.month += 1;
            if d.month > 12 {
                d.month = 1;
                d.year += 1;
            }
            changed = true;
        }

        let dim = dlg_days_in_month(d.year, d.month);
        if d.day < 1 {
            d.day = 1;
            changed = true;
        }
        if d.day > dim {
            d.day = dim;
            changed = true;
        }

        const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        for (i, w) in WEEKDAYS.iter().enumerate() {
            if i != 0 { self.same_line_with(0.0, 4.0); }
            self.text_disabled(w);
        }
        self.new_line();

        let lead = first_weekday_monday(d.year, d.month);
        let mut column = 0;
        for _ in 0..lead {
            if column != 0 { self.same_line_with(0.0, 4.0); }
            let fh = self.get_frame_height();
            self.dummy(Vec2::new(day_w, fh));
            column += 1;
        }
        for day in 1..=dim {
            if column != 0 { self.same_line_with(0.0, 4.0); }
            if day == d.day {
                let _ = self.button_with(&format!("[{day}]"), Vec2::new(day_w, 0.0));
            } else if self.button_with(&day.to_string(), Vec2::new(day_w, 0.0)) {
                d.day = day;
                changed = true;
            }
            column += 1;
            if column == 7 {
                self.new_line();
                column = 0;
            }
        }
        if column != 0 { self.new_line(); }
        self.pop_id();
        changed
    }

    /// Hour / minute / second drag fields, wrapped into range.
    pub fn time_picker(&mut self, id: &str, time: &mut Time) -> bool {
        let mut changed = false;
        self.push_id(id);
        changed |= self.drag_int_with("##hour", &mut time.hour, 1.0, 0, 23, "%02d", SliderFlags::NONE);
        self.same_line();
        self.text(":");
        self.same_line();
        changed |= self.drag_int_with("##minute", &mut time.minute, 1.0, 0, 59, "%02d", SliderFlags::NONE);
        self.same_line();
        self.text(":");
        self.same_line();
        changed |= self.drag_int_with("##second", &mut time.second, 1.0, 0, 59, "%02d", SliderFlags::NONE);
        self.pop_id();
        changed
    }

    pub fn datetime_picker(&mut self, id: &str, date: &mut Date, time: &mut Time) -> bool {
        let mut changed = self.date_picker(id, date);
        self.spacing();
        changed = self.time_picker(id, time) || changed;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, ModFlags};
    use crate::Cond;

    #[test]
    fn calendar_math() {
        assert_eq!(dlg_days_in_month(2024, 2), 29);
        assert_eq!(dlg_days_in_month(2100, 2), 28);
        assert_eq!(dlg_days_in_month(2026, 4), 30);
        // 2026-12-01 is a Tuesday (Monday-based 1).
        assert_eq!(first_weekday_monday(2026, 12), 1);
        assert_eq!(first_weekday_monday(2024, 1), 0); // Monday
    }

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(500.0, 500.0));
        ctx.begin("forms");
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn message_box_escape_and_forms() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        struct S {
            name: String,
            n: i32,
            on: bool,
            mode: i32,
            wiz: Wizard,
            date: Date,
            time: Time,
        }
        let mut s = S { name: "x".into(), n: 3, on: false, mode: 0, wiz: Wizard { step_count: 3, ..Default::default() },
                        date: Date { year: 2026, month: 13, day: 40 }, time: Time::default() };
        fn body(c: &mut Context, s: &mut S) -> DialogResult {
            let r = c.message_box_with("confirm", "Delete?", "Really delete it?", DialogButtons::YesNo);
            c.form_begin_with("f", 100.0);
            c.form_input_text("Name", &mut s.name);
            c.form_input_int("Count", &mut s.n);
            c.form_checkbox("On", &mut s.on);
            c.form_combo("Mode", &mut s.mode, &["A", "B"]);
            c.form_end();
            c.wizard_begin("wz", &mut s.wiz);
            c.wizard_end(&mut s.wiz);
            c.datetime_picker("dt", &mut s.date, &mut s.time);
            r
        }
        let mut r = DialogResult::None;
        frame(&mut ctx, |c| r = body(c, &mut s));
        assert_eq!(r, DialogResult::None);
        assert!(ctx.message_box_is_open("confirm"));
        frame(&mut ctx, |c| r = body(c, &mut s));
        assert_eq!(s.date, Date { year: 2026, month: 12, day: 31 }, "clamped into range");
        ctx.feed_event(Event::make_key(Key::Escape, true, ModFlags::NONE));
        frame(&mut ctx, |c| r = body(c, &mut s));
        assert_eq!(r, DialogResult::No, "Escape on Yes/No answers No");
        assert!(!ctx.message_box_is_open("confirm"));
        assert_eq!(ctx.enh().forms.len(), 0);
    }
}
