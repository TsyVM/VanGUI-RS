//! Console / REPL (port of `src/app/vg_console.vg` and
//! `include/vangui/app/vg_console.h`): a scrollable, coloured log plus a
//! command line with history, Tab completion and a registered command table,
//! built on the core widgets.
//!
//! C++ → Rust: `VgConsoleFn = std::function<void(std::string_view)>` →
//! [`ConsoleFn`], which also receives the context; the printf-style
//! `console_log(level, fmt, ...)` takes the formatted text (and keeps the
//! C++ 2047-byte limit).

use std::collections::VecDeque;
use std::rc::Rc;

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, InputTextFlags, WindowFlags};
use crate::core::input_types::Key;
use crate::core::types::{Color, Vec2};
use crate::effects::COLOR_AUTO;
use crate::widgets::common::cbuf;
use crate::Cond;

/// Severity / kind of a console line (`VgConsoleLevel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ConsoleLevel {
    Debug,
    #[default]
    Info,
    Warning,
    Error,
    Command,
}

/// A console command (`VgConsoleFn`): receives the argument text.
pub type ConsoleFn = Rc<dyn Fn(&mut Context, &str)>;

#[derive(Clone, Debug)]
pub(crate) struct ConsoleLine {
    pub level: ConsoleLevel,
    pub text: String,
}

#[derive(Clone)]
pub(crate) struct ConsoleEntry {
    pub name: String,
    pub help: String,
    pub func: Option<ConsoleFn>,
}

/// Console state (`VgConsoleState`).
#[derive(Clone)]
pub(crate) struct ConsoleState {
    pub lines: VecDeque<ConsoleLine>,
    pub commands: Vec<ConsoleEntry>,
    pub history: Vec<String>,
    pub history_pos: i32,
    pub max_lines: i32,
    pub open: bool,
    pub scroll_to_end: bool,
    pub draft: String,
}

impl Default for ConsoleState {
    fn default() -> Self {
        ConsoleState { lines: VecDeque::new(), commands: Vec::new(), history: Vec::new(), history_pos: -1, max_lines: 2000, open: false, scroll_to_end: true,
                       draft: String::new() }
    }
}

const CONSOLE_LOG_BUFFER: usize = 2048;

fn trim_view(s: &str) -> &str { s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n') }

fn level_color(level: ConsoleLevel) -> Color {
    match level {
        ConsoleLevel::Debug => Color::from_float(0.55, 0.60, 0.68, 1.0),
        ConsoleLevel::Info => COLOR_AUTO,
        ConsoleLevel::Warning => Color::from_float(0.95, 0.76, 0.19, 1.0),
        ConsoleLevel::Error => Color::from_float(0.94, 0.35, 0.30, 1.0),
        ConsoleLevel::Command => Color::from_float(0.45, 0.78, 1.00, 1.0),
    }
}

fn level_prefix(level: ConsoleLevel) -> &'static str {
    match level {
        ConsoleLevel::Debug => "[debug] ",
        ConsoleLevel::Info => "",
        ConsoleLevel::Warning => "[warn]  ",
        ConsoleLevel::Error => "[error] ",
        ConsoleLevel::Command => "> ",
    }
}

impl ConsoleState {
    fn push_line(&mut self, level: ConsoleLevel, text: &str) {
        self.lines.push_back(ConsoleLine { level, text: text.to_owned() });
        let cap = self.max_lines.max(16);
        while self.lines.len() as i32 > cap { self.lines.pop_front(); }
        self.scroll_to_end = true;
    }

    fn print_help(&mut self) {
        self.push_line(ConsoleLevel::Info, "Commands:");
        let lines: Vec<String> = self
            .commands
            .iter()
            .map(|c| {
                let mut line = format!("  {}", c.name);
                if !c.help.is_empty() {
                    line.push_str(" \u{2014} ");
                    line.push_str(&c.help);
                }
                line
            })
            .collect();
        for l in lines { self.push_line(ConsoleLevel::Info, &l); }
        self.push_line(ConsoleLevel::Info, "Built-in: help, clear, history, echo <text>");
    }
}

impl Context {
    pub(crate) fn console_state(&mut self) -> &mut ConsoleState { self.enh().modules.get::<ConsoleState>("console") }
    fn console_if_any(&self) -> Option<&ConsoleState> { self.enhancements.as_deref()?.modules.try_get::<ConsoleState>("console") }

    pub fn console_log_text(&mut self, level: ConsoleLevel, text: &str) { self.console_state().push_line(level, text); }

    /// A log line (C++ printf-style; the text is cut at 2047 bytes like the C++ buffer).
    pub fn console_log(&mut self, level: ConsoleLevel, text: &str) { self.console_log_text(level, cbuf(text, CONSOLE_LOG_BUFFER)); }

    pub fn console_clear(&mut self) { self.console_state().lines.clear(); }

    /// At least 16.
    pub fn console_set_max_lines(&mut self, max_lines: i32) {
        let st = self.console_state();
        st.max_lines = max_lines.max(16);
        while st.lines.len() as i32 > st.max_lines { st.lines.pop_front(); }
    }

    /// Registers (or replaces) a console command; `help` is shown by `help`.
    pub fn console_add_command(&mut self, name: &str, help: &str, func: ConsoleFn) {
        if name.is_empty() { return; }
        let st = self.console_state();
        if let Some(c) = st.commands.iter_mut().find(|c| c.name == name) {
            c.help = help.to_owned();
            c.func = Some(func);
            return;
        }
        st.commands.push(ConsoleEntry { name: name.to_owned(), help: help.to_owned(), func: Some(func) });
    }

    pub fn console_command_count(&self) -> i32 { self.console_if_any().map_or(0, |s| s.commands.len() as i32) }

    /// Runs a command line exactly as if typed (false for unknown commands).
    pub fn console_execute(&mut self, line: &str) -> bool {
        let trimmed = trim_view(line);
        if trimmed.is_empty() { return false; }
        self.console_state().push_line(ConsoleLevel::Command, trimmed);
        let split = trimmed.find([' ', '\t']);
        let name = &trimmed[..split.unwrap_or(trimmed.len())];
        let args = split.map_or("", |s| trim_view(&trimmed[s + 1..]));
        match name {
            "help" => {
                self.console_state().print_help();
                return true;
            }
            "clear" => {
                self.console_state().lines.clear();
                return true;
            }
            "echo" => {
                self.console_state().push_line(ConsoleLevel::Info, args);
                return true;
            }
            "history" => {
                let st = self.console_state();
                let lines: Vec<String> = st.history.iter().enumerate().map(|(i, h)| format!("{}: {}", i + 1, h)).collect();
                for l in lines { st.push_line(ConsoleLevel::Info, &l); }
                return true;
            }
            _ => {}
        }
        let found = self.console_state().commands.iter().find(|c| c.name == name).map(|c| c.func.clone());
        if let Some(func) = found {
            if let Some(f) = func { f(self, args); }
            return true;
        }
        self.console_state().push_line(ConsoleLevel::Error, &format!("Unknown command: {name} (try 'help')"));
        false
    }

    pub fn console_is_open(&self) -> bool { self.console_if_any().is_some_and(|s| s.open) }

    /// Draws the console window (with `p_open`, a close button).
    ///
    /// Uses `p_open = None`; [`console_show_with`](Self::console_show_with) takes every argument.
    pub fn console_show(&mut self) { self.console_show_with(None) }
    /// [`console_show`](Self::console_show) with every argument.
    ///
    /// Draws the console window (with `p_open`, a close button).
    pub fn console_show_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) {
            self.console_state().open = false;
            return;
        }
        self.console_state().open = true;
        let (fs, fp, isp) = (self.style.font_size, self.style.frame_padding, self.style.item_spacing);
        self.set_next_window_pos(Vec2::new(60.0, 80.0), Cond::FirstUseEver);
        self.set_next_window_size_with(Vec2::new(720.0, 380.0), Cond::FirstUseEver);
        if self.begin_with("Console", p_open, WindowFlags::NONE) {
            let input_h = fs + fp.y * 2.0;
            let footer_h = input_h + isp.y + fp.y * 2.0;
            // As in C++, end_child() is only called when the log child is visible.
            if self.begin_child_with("##console_log", Vec2::new(0.0, -footer_h), ChildFlags::BORDERS, WindowFlags::NONE) {
                let lines: Vec<ConsoleLine> = self.console_state().lines.iter().cloned().collect();
                for line in &lines {
                    let text = format!("{}{}", level_prefix(line.level), line.text);
                    let col = level_color(line.level);
                    if col.0 == COLOR_AUTO.0 { self.text_unformatted(&text); } else { self.text_colored(col, &text); }
                }
                if lines.is_empty() { self.text_disabled("Console ready. Type 'help' for the command list."); }
                if self.console_state().scroll_to_end {
                    let m = self.get_scroll_max_y();
                    self.set_scroll_y(m);
                    self.console_state().scroll_to_end = false;
                }
                self.end_child();
            }

            // ---- Command line ----
            if self.button("Clear") { self.console_state().lines.clear(); }
            self.same_line();
            if self.button("Copy") {
                let mut all = String::new();
                for l in &self.console_state().lines {
                    all.push_str(&l.text);
                    all.push('\n');
                }
                self.set_clipboard_text(&all);
            }
            self.same_line();
            let n = self.console_state().lines.len();
            self.text_disabled(format!("{n} lines"));

            self.set_next_item_width(-1.0);
            let mut draft = std::mem::take(&mut self.console_state().draft);
            let submitted = self.input_text_with("##console_input", &mut draft, InputTextFlags::ENTER_RETURNS_TRUE);
            self.console_state().draft = draft;
            let input_id = self.get_item_id();
            let focused = self.focus_id == input_id;

            // History and completion (only while the field owns the keyboard).
            if focused {
                let (up, down, tab) = (self.is_key_pressed(Key::UpArrow), self.is_key_pressed(Key::DownArrow), self.is_key_pressed(Key::Tab));
                let st = self.console_state();
                if up && !st.history.is_empty() {
                    st.history_pos = if st.history_pos < 0 { st.history.len() as i32 - 1 } else { (st.history_pos - 1).max(0) };
                    st.draft = st.history[st.history_pos as usize].clone();
                }
                if down && st.history_pos >= 0 {
                    st.history_pos += 1;
                    if st.history_pos >= st.history.len() as i32 {
                        st.history_pos = -1;
                        st.draft.clear();
                    } else {
                        st.draft = st.history[st.history_pos as usize].clone();
                    }
                }
                if tab && !st.draft.is_empty() && !st.draft.contains(' ') {
                    if let Some(c) = st.commands.iter().find(|c| c.name.len() > st.draft.len() && c.name.starts_with(st.draft.as_str())) {
                        st.draft = c.name.clone();
                    }
                }
            }

            if submitted {
                let line = {
                    let st = self.console_state();
                    let line = st.draft.clone();
                    if !trim_view(&line).is_empty() {
                        st.history.push(line.clone());
                        if st.history.len() > 200 { st.history.remove(0); }
                    }
                    st.history_pos = -1;
                    st.draft.clear();
                    line
                };
                let _ = self.console_execute(&line);
                self.console_state().scroll_to_end = true;
            }
        }
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, ModFlags};
    use std::cell::RefCell;

    #[test]
    fn builtins_commands_and_typing() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1000.0, 700.0));
        let got = Rc::new(RefCell::new(String::new()));
        let g = got.clone();
        ctx.console_add_command("greet", "say hello", Rc::new(move |c: &mut Context, args: &str| {
            *g.borrow_mut() = args.to_owned();
            c.console_log_text(ConsoleLevel::Info, "hello");
        }));
        assert!(ctx.console_execute("  greet   world  "));
        assert_eq!(*got.borrow(), "world");
        assert!(ctx.console_execute("echo hi"));
        assert!(!ctx.console_execute("nope"));
        assert!(!ctx.console_execute("   "));
        let lines: Vec<String> = ctx.console_state().lines.iter().map(|l| l.text.clone()).collect();
        assert_eq!(lines, ["greet   world", "hello", "echo hi", "hi", "nope", "Unknown command: nope (try 'help')"]);
        assert!(ctx.console_execute("help"));
        for i in 0..20 { ctx.console_log(ConsoleLevel::Debug, &format!("line {i}")); }
        ctx.console_set_max_lines(3);
        assert_eq!(ctx.console_state().lines.len(), 16, "at least 16 lines are kept");

        // Typing a command into the window.
        let mut open = true;
        let run = |ctx: &mut Context, open: &mut bool| {
            ctx.new_frame();
            ctx.console_show_with(Some(open));
            ctx.render();
        };
        run(&mut ctx, &mut open);
        assert!(ctx.console_is_open());
        let id = ctx.console_state().draft.clone();
        assert!(id.is_empty());
        // Focus the input by clicking it: find it through the window layout.
        let w = ctx.find_window_by_name("Console").unwrap();
        let (pos, size) = (ctx.win(w).pos, ctx.win(w).size);
        let p = Vec2::new(pos.x + size.x * 0.5, pos.y + size.y - 6.0); // the input row overflows the window bottom a little
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        run(&mut ctx, &mut open);
        ctx.feed_event(Event::make_mouse_button(crate::MouseButton::Left, true));
        run(&mut ctx, &mut open);
        ctx.feed_event(Event::make_mouse_button(crate::MouseButton::Left, false));
        run(&mut ctx, &mut open);
        for ch in "echo typed".chars() { ctx.add_input_character(ch as u32); }
        run(&mut ctx, &mut open);
        ctx.feed_event(Event::make_key(Key::Enter, true, ModFlags::NONE));
        run(&mut ctx, &mut open);
        assert_eq!(ctx.console_state().lines.back().map(|l| l.text.clone()), Some("typed".to_string()));
        assert_eq!(ctx.console_state().history, vec!["echo typed".to_string()]);
    }
}
