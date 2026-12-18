//! Application helpers ported from 1.x (port of `src/app/vg_app_objects.vg`,
//! `include/vangui/app/vg_app_objects.h` and `src/core/vg_ports_state.h`):
//!
//! * [`Console`] — 1.x VanConsole, a filterable log the app owns.
//! * [`Repl`] — 1.x VanRepl, a command line with history and completion.
//! * [`Toolbar`] — 1.x vgu::Toolbar, overflow menu when it does not fit.
//! * [`HexEditor`] — 1.x VanHexEditor, a memory-viewer object.
//! * [`Context::data_grid_model`] — 1.x DataGrid(model): filter, sort, select.
//! * Actions (`actions_*`), chord shortcuts, 1.x command registration.
//! * File drops, in-app file dialogs, tagged rich text.
//! * The default thread pool (1.x InitThreadPool / Async / PostToMainThread)
//!   and the 1.x vangui_enhance helpers.
//!
//! Every container is bounded; user callbacks run from a copy (a callback may
//! register, clear or re-enter); model callbacks are never a sort predicate;
//! text from a file system or a caller is data, never a format string.
//!
//! C++ → Rust: the objects' methods take the context (`&mut Context`) that
//! C++ reads from the current context; `std::function<void()>` callbacks
//! receive the context; `vg::expected<std::string, VgDialogResult>` →
//! `Result<String, DialogResult>`; printf-style adders take formatted text.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::core::context::{Context, DrawTarget};
use crate::core::enhance::{ENH_GC_AGE, ENH_GC_THRESHOLD};
use crate::core::flags::{ButtonFlags, ChildFlags, InputFlags, InputTextFlags, SelectableFlags, WindowFlags};
use crate::core::helpers::ListClipper;
use crate::core::input_types::{Key, ModFlags, KEY_COUNT};
use crate::core::number_format::from_chars_f64_prefix;
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, Id, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::effects::COLOR_AUTO;
use crate::tables::{SortDirection, TableColumnFlags, TableFlags};
use crate::text::layout::visible_label;
use crate::util::thread::{Future, ThreadPool};
use crate::widgets::data_grid::DataGridColumn;
use crate::widgets::forms::DialogResult;
use crate::widgets::hex_editor::{HexEditorOptions, HexEditorState};
use crate::Cond;

/// A callback that receives the context (`std::function<void()>` in C++).
pub type AppFn = Rc<dyn Fn(&mut Context)>;

const AO_MAX_FORMAT: usize = 64 * 1024;

/// Cuts at a UTF-8 character boundary so a truncated line still decodes.
fn ao_clip_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes { return s; }
    let mut n = max_bytes;
    while n > 0 && !s.is_char_boundary(n) { n -= 1; }
    &s[..n]
}

fn ao_iequals(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| x.eq_ignore_ascii_case(&y)) }

fn ao_trim(s: &str) -> &str { s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n') }

// ===========================================================================
// Ports state
// ===========================================================================

#[derive(Clone)]
struct ActionSlot {
    meta: Action,
    chord: KeyChord,
}

#[derive(Clone)]
struct ChordShortcut {
    chord: KeyChord,
    name: String,
    action: AppFn,
}

/// One in-app file dialog.
#[derive(Clone, Debug)]
struct FileDialog {
    active: bool,
    save_mode: bool,
    needs_refresh: bool,
    /// The modal has been on screen since it was opened.
    shown: bool,
    /// The folder has more entries than are listed.
    truncated: bool,
    cwd: String,
    /// ".txt"; empty = every file.
    filter_ext: String,
    name: String,
    dirs: Vec<String>,
    files: Vec<String>,
}

impl Default for FileDialog {
    fn default() -> Self {
        FileDialog { active: false, save_mode: false, needs_refresh: true, shown: false, truncated: false, cwd: String::new(), filter_ext: String::new(),
                     name: String::new(), dirs: Vec::new(), files: Vec::new() }
    }
}

/// Per-id state of a model data grid.
#[derive(Clone, Debug)]
struct ModelGrid {
    last_frame: u64,
    filter: String,
    last_filter: String,
    index: Vec<i32>,
    last_count: i32,
    sort_col: i32,
    last_sort_col: i32,
    sort_asc: bool,
    last_sort_asc: bool,
}

impl Default for ModelGrid {
    fn default() -> Self {
        ModelGrid {
            last_frame: 0,
            filter: String::new(),
            // impossible value: forces the first build
            last_filter: "\x01".into(),
            index: Vec::new(),
            last_count: -1,
            sort_col: -1,
            last_sort_col: -2,
            sort_asc: true,
            last_sort_asc: true,
        }
    }
}

/// Per-context state of the 1.x application helpers (`VgPortsState`).
#[derive(Default)]
pub(crate) struct PortsState {
    actions: Vec<ActionSlot>,
    chord_shortcuts: Vec<ChordShortcut>,
    dropped: Vec<String>,
    drop_pending: bool,
    open_dialog: FileDialog,
    save_dialog: FileDialog,
    model_grids: HashMap<u64, ModelGrid>,
    /// The default thread pool.
    pool: Option<ThreadPool>,
    /// Watched .vui document (`crate::vui::doc`).
    pub vui_watch_path: String,
    pub vui_watch_doc: std::rc::Weak<std::cell::RefCell<crate::vui::doc::VuiDocImpl>>,
    pub vui_watch_mtime: i64,
}

impl Context {
    pub(crate) fn ports(&mut self) -> &mut PortsState { self.enh().modules.get::<PortsState>("ports") }
    pub(crate) fn ports_if_any(&self) -> Option<&PortsState> { self.enhancements.as_deref()?.modules.try_get::<PortsState>("ports") }

    /// Collects per-id state that is no longer submitted (`ports_new_frame`).
    pub(crate) fn ports_new_frame(&mut self) {
        if self.ports_if_any().is_none() || self.frame_count % 256 != 0 { return; }
        let frame = self.frame_count;
        let ps = self.ports();
        if ps.model_grids.len() > ENH_GC_THRESHOLD { ps.model_grids.retain(|_, g| frame <= g.last_frame + ENH_GC_AGE); }
    }
}

// ===========================================================================
// Console
// ===========================================================================

/// Log level of a [`Console`] line (`VgLogLevel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogLevel {
    Trace = 0,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

/// `VgLogLevel::Count`.
pub const LOG_LEVEL_COUNT: usize = 5;

fn ao_level_tag(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "[trace]",
        LogLevel::Debug => "[debug]",
        LogLevel::Info => "[info ]",
        LogLevel::Warn => "[warn ]",
        LogLevel::Error => "[error]",
    }
}

/// A filterable log view (`VgConsole`). Lines are kept up to
/// [`MAX_LINES`](Self::MAX_LINES); the oldest go first. Log from the UI thread.
pub struct Console {
    pub auto_scroll: bool,
    pub show_level: [bool; LOG_LEVEL_COUNT],
    pub row_min_height: f32,
    lines: VecDeque<(LogLevel, String)>,
    filtered: Vec<usize>,
    search: String,
    dirty: bool,
    scroll_pending: bool,
    at_bottom: bool,
}

impl Default for Console {
    fn default() -> Self { Console::new() }
}

impl Console {
    pub const MAX_LINES: usize = 100_000;
    pub const MAX_LINE_BYTES: usize = 4096;

    pub fn new() -> Console {
        Console { auto_scroll: true, show_level: [true; LOG_LEVEL_COUNT], row_min_height: 0.0, lines: VecDeque::new(), filtered: Vec::new(), search: String::new(),
                  dirty: true, scroll_pending: false, at_bottom: true }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.filtered.clear();
        self.dirty = true;
    }

    /// A line (C++ `add_log(level, fmt, ...)`: pass the formatted text; cut at 64 KiB then 4 KiB).
    pub fn add_log(&mut self, level: LogLevel, text: &str) { self.add_log_text(level, ao_clip_utf8(text, AO_MAX_FORMAT)); }

    pub fn add_log_text(&mut self, level: LogLevel, line: &str) {
        if self.lines.len() >= Self::MAX_LINES { self.lines.pop_front(); }
        self.lines.push_back((level, ao_clip_utf8(line, Self::MAX_LINE_BYTES).to_owned()));
        self.dirty = true;
        if self.at_bottom { self.scroll_pending = true; }
    }

    pub fn line_count(&self) -> usize { self.lines.len() }

    /// A window with the console in it.
    pub fn draw(&mut self, ctx: &mut Context, title: &str, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        ctx.set_next_window_size_with(Vec2::new(640.0, 360.0), Cond::FirstUseEver);
        if ctx.begin_with(title, p_open, WindowFlags::NONE) { self.draw_contents(ctx); }
        ctx.end();
    }

    /// The console into the current window.
    pub fn draw_contents(&mut self, ctx: &mut Context) {
        if ctx.current_window_for_items().is_none() { return; }
        if ctx.button("Clear") { self.clear(); }
        ctx.same_line();
        let copy = ctx.button("Copy");
        ctx.same_line();
        let _ = ctx.checkbox("Auto-scroll", &mut self.auto_scroll);
        ctx.same_line();
        ctx.set_next_item_width(-1.0);
        if ctx.input_text_with_hint("##search", "filter...", &mut self.search) {
            let n = ao_clip_utf8(&self.search, 256).len();
            self.search.truncate(n);
            self.dirty = true;
        }
        const NAMES: [&str; LOG_LEVEL_COUNT] = ["Trace", "Debug", "Info", "Warn", "Error"];
        for (i, name) in NAMES.iter().enumerate() {
            if i != 0 { ctx.same_line(); }
            ctx.push_id_int(i as i32);
            if ctx.checkbox(name, &mut self.show_level[i]) { self.dirty = true; }
            ctx.pop_id();
        }
        ctx.separator();

        if self.dirty {
            self.filtered.clear();
            for (i, (level, text)) in self.lines.iter().enumerate() {
                if !self.show_level[*level as usize] { continue; }
                if !self.search.is_empty() && !text.contains(self.search.as_str()) { continue; }
                self.filtered.push(i);
            }
            self.dirty = false;
        }

        if copy {
            let mut all = String::new();
            for &idx in &self.filtered {
                if all.len() > (4 << 20) { break; } // 4 MiB is plenty for a clipboard
                let (level, text) = &self.lines[idx];
                all.push_str(ao_level_tag(*level));
                all.push(' ');
                all.push_str(text);
                all.push('\n');
            }
            ctx.set_clipboard_text(&all);
        }

        if ctx.begin_child_with("##scroll", Vec2::ZERO, ChildFlags::BORDERS, WindowFlags::HORIZONTAL_SCROLLBAR) {
            ctx.push_style_var_vec2(StyleVar::ItemSpacing, Vec2::new(4.0, 1.0));
            let mut clipper = ListClipper::default();
            let row_h = if self.row_min_height.is_finite() && self.row_min_height > 0.0 {
                self.row_min_height.max(ctx.get_text_line_height_with_spacing())
            } else {
                -1.0
            };
            clipper.begin(ctx, self.filtered.len().min(0x7FFF_FFFF) as i32, row_h);
            while clipper.step(ctx) {
                for row in clipper.display_start..clipper.display_end {
                    let pos = row as usize;
                    if pos >= self.filtered.len() || self.filtered[pos] >= self.lines.len() { continue; }
                    let (level, text) = &self.lines[self.filtered[pos]];
                    let col = match level {
                        LogLevel::Trace => ctx.style_color(StyleColor::TextDisabled, 1.0),
                        LogLevel::Debug => Color::rgba(153, 191, 242, 255),
                        LogLevel::Warn => Color::rgba(250, 189, 5, 255),
                        LogLevel::Error => Color::rgba(242, 89, 77, 255),
                        LogLevel::Info => ctx.style_color(StyleColor::Text, 1.0),
                    };
                    let line = format!("{} {}", ao_level_tag(*level), text);
                    ctx.text_colored(col, &line);
                }
            }
            clipper.end(ctx);
            ctx.pop_style_var();
            self.at_bottom = ctx.get_scroll_y() >= ctx.get_scroll_max_y() - 1.0;
            if self.auto_scroll && (self.scroll_pending || self.at_bottom) { ctx.set_scroll_here_y_with(1.0); }
            self.scroll_pending = false;
        }
        ctx.end_child();
    }
}

// ===========================================================================
// REPL
// ===========================================================================

/// Scrolling output plus an input line with history (Up / Down) and Tab
/// completion (`VgRepl`). Output, history and the input line are bounded.
#[derive(Default)]
pub struct Repl {
    output: VecDeque<String>,
    history: Vec<String>,
    /// -1 = a new line.
    history_pos: i32,
    input: String,
    completions: Vec<String>,
    scroll_bottom: bool,
    reclaim_focus: bool,
}

impl Repl {
    pub const MAX_OUTPUT: usize = 10_000;
    pub const MAX_HISTORY: usize = 1000;
    pub const MAX_INPUT_BYTES: usize = 4096;

    pub fn new() -> Repl { Repl { history_pos: -1, ..Repl::default() } }

    fn emit(&mut self, line: String) {
        if self.output.len() >= Self::MAX_OUTPUT { self.output.pop_front(); }
        self.output.push_back(line);
        self.scroll_bottom = true;
    }

    /// A line of output (C++ `add_output(fmt, ...)`: pass the formatted text).
    pub fn add_output(&mut self, text: &str) { self.add_output_text(ao_clip_utf8(text, AO_MAX_FORMAT)); }
    pub fn add_output_text(&mut self, line: &str) { self.emit(ao_clip_utf8(line, Console::MAX_LINE_BYTES).to_owned()); }
    pub fn clear(&mut self) { self.output.clear(); }

    /// Words offered by Tab (copied; at most 4096, empty ones skipped).
    pub fn set_completions<S: AsRef<str>>(&mut self, words: &[S]) {
        self.completions.clear();
        for w in words {
            if self.completions.len() >= 4096 { break; }
            let w = w.as_ref();
            if !w.is_empty() { self.completions.push(w.to_owned()); }
        }
    }

    pub fn output_count(&self) -> usize { self.output.len() }
    pub fn history_count(&self) -> usize { self.history.len() }

    /// Draws the REPL; `on_exec` receives each line the user enters (with the
    /// REPL itself, so it can print the answer).
    pub fn draw(&mut self, ctx: &mut Context, id: &str, size: Vec2, on_exec: &mut dyn FnMut(&mut Repl, &mut Context, &str)) {
        if ctx.current_window_for_items().is_none() { return; }
        let mut size = size;
        if !size.x.is_finite() { size.x = 0.0; }
        if !size.y.is_finite() { size.y = 0.0; }
        ctx.push_id(id);
        let footer = ctx.get_frame_height_with_spacing();
        let child_h = if size.y > 0.0 { (size.y - footer).max(footer) } else { -footer };
        if ctx.begin_child_with("##out", Vec2::new(size.x, child_h), ChildFlags::BORDERS, WindowFlags::HORIZONTAL_SCROLLBAR) {
            ctx.push_style_var_vec2(StyleVar::ItemSpacing, Vec2::new(4.0, 1.0));
            let was_at_bottom = ctx.get_scroll_y() >= ctx.get_scroll_max_y() - 1.0;
            let mut clipper = ListClipper::default();
            clipper.begin(ctx, self.output.len() as i32, -1.0);
            while clipper.step(ctx) {
                for row in clipper.display_start..clipper.display_end {
                    if let Some(line) = self.output.get(row as usize) {
                        let line = line.clone();
                        ctx.text_unformatted(&line);
                    }
                }
            }
            clipper.end(ctx);
            if self.scroll_bottom || was_at_bottom { ctx.set_scroll_here_y_with(1.0); }
            self.scroll_bottom = false;
            ctx.pop_style_var();
        }
        ctx.end_child();

        let mut input = std::mem::take(&mut self.input);
        let enter = {
            let me = &mut *self;
            let mut callback = |data: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                if data.event_flag == InputTextFlags::CALLBACK_HISTORY {
                    let prev = me.history_pos;
                    let count = me.history.len() as i32;
                    if data.event_key == Key::UpArrow {
                        if me.history_pos == -1 {
                            me.history_pos = count - 1;
                        } else if me.history_pos > 0 {
                            me.history_pos -= 1;
                        }
                    } else if data.event_key == Key::DownArrow && me.history_pos != -1 {
                        me.history_pos += 1;
                        if me.history_pos >= count { me.history_pos = -1; }
                    }
                    if prev != me.history_pos {
                        let n = data.text_len();
                        data.delete_chars(0, n);
                        if me.history_pos >= 0 && me.history_pos < count {
                            let h = me.history[me.history_pos as usize].clone();
                            data.insert_chars(0, &h);
                        }
                    }
                } else if data.event_flag == InputTextFlags::CALLBACK_COMPLETION {
                    let all = data.text().to_owned();
                    let cursor = (data.cursor_pos.max(0) as usize).min(all.len());
                    let b = all.as_bytes();
                    let mut start = cursor;
                    while start > 0 && b[start - 1] != b' ' && b[start - 1] != b'\t' { start -= 1; }
                    let word = &all[start..cursor];
                    if word.is_empty() { return 0; }
                    let hits: Vec<String> = me.completions.iter().filter(|w| w.len() >= word.len() && w.starts_with(word)).cloned().collect();
                    if hits.len() == 1 {
                        data.delete_chars(start as i32, word.len() as i32);
                        let cp = data.cursor_pos;
                        data.insert_chars(cp, &hits[0]);
                        let cp = data.cursor_pos;
                        data.insert_chars(cp, " ");
                    } else if hits.len() > 1 {
                        let mut common = hits[0].clone(); // longest common prefix
                        for h in &hits[1..] {
                            let k = common.bytes().zip(h.bytes()).take_while(|(x, y)| x == y).count();
                            common.truncate(k);
                        }
                        if common.len() > word.len() {
                            data.delete_chars(start as i32, word.len() as i32);
                            let cp = data.cursor_pos;
                            data.insert_chars(cp, &common);
                        }
                        let mut listing = String::new();
                        for h in &hits {
                            if listing.len() > Console::MAX_LINE_BYTES {
                                listing.push_str("...");
                                break;
                            }
                            listing.push_str(h);
                            listing.push_str("  ");
                        }
                        me.emit(listing);
                    }
                }
                0
            };
            ctx.set_next_item_width(-1.0);
            let flags = InputTextFlags::ENTER_RETURNS_TRUE | InputTextFlags::CALLBACK_HISTORY | InputTextFlags::CALLBACK_COMPLETION;
            ctx.input_text_with_callback("##in", &mut input, flags, &mut callback)
        };
        if input.len() > Self::MAX_INPUT_BYTES {
            let n = ao_clip_utf8(&input, Self::MAX_INPUT_BYTES).len();
            input.truncate(n);
        }
        self.input = input;
        ctx.set_item_default_focus();
        if enter {
            if !self.input.is_empty() {
                // The line is moved out first: on_exec may call back into this REPL.
                let line = std::mem::take(&mut self.input);
                self.emit(format!("> {line}"));
                if self.history.len() >= Self::MAX_HISTORY { self.history.remove(0); }
                self.history.push(line.clone());
                on_exec(self, ctx, &line);
            }
            self.history_pos = -1;
            self.reclaim_focus = true;
        }
        if self.reclaim_focus {
            ctx.set_keyboard_focus_here_with(-1);
            self.reclaim_focus = false;
        }
        ctx.pop_id();
    }
}

// ===========================================================================
// Toolbar
// ===========================================================================

/// A toolbar button's action.
type ToolbarAction<'a> = Box<dyn FnMut(&mut Context) + 'a>;

enum ToolbarKind<'a> {
    Button(Option<ToolbarAction<'a>>),
    Toggle(Option<&'a mut bool>),
    Sep,
    Text,
}

struct ToolbarItem<'a> {
    kind: ToolbarKind<'a>,
    label: String,
    width: f32,
}

/// A row of buttons, toggles, labels and separators; what does not fit
/// moves into a ">>" overflow menu (`VgToolbar`). Build and render it each frame.
pub struct Toolbar<'a> {
    id: String,
    items: Vec<ToolbarItem<'a>>,
}

impl<'a> Toolbar<'a> {
    pub const MAX_ITEMS: usize = 256;

    pub fn new(id: &str) -> Toolbar<'a> { Toolbar { id: id.to_owned(), items: Vec::new() } }

    fn push(&mut self, kind: ToolbarKind<'a>, label: &str) {
        if self.items.len() < Self::MAX_ITEMS { self.items.push(ToolbarItem { kind, label: label.to_owned(), width: 0.0 }); }
    }
    pub fn button(&mut self, label: &str, run: impl FnMut(&mut Context) + 'a) { self.push(ToolbarKind::Button(Some(Box::new(run))), label); }
    pub fn toggle(&mut self, label: &str, value: &'a mut bool) { self.push(ToolbarKind::Toggle(Some(value)), label); }
    pub fn text(&mut self, text: &str) { self.push(ToolbarKind::Text, text); }
    pub fn sep(&mut self) { self.push(ToolbarKind::Sep, ""); }
    pub fn item_count(&self) -> usize { self.items.len() }

    fn draw_item(ctx: &mut Context, item: &mut ToolbarItem<'a>) {
        match &mut item.kind {
            ToolbarKind::Sep => ctx.text_disabled("|"),
            ToolbarKind::Text => {
                ctx.align_text_to_frame_padding();
                ctx.text_unformatted(&item.label);
            }
            ToolbarKind::Button(run) => {
                if ctx.button(&item.label) {
                    if let Some(r) = run.as_mut() { r(ctx); }
                }
            }
            ToolbarKind::Toggle(value) => {
                let on = value.as_deref().copied().unwrap_or(false);
                let c = ctx.style_color(if on { StyleColor::ButtonActive } else { StyleColor::Button }, 1.0);
                ctx.push_style_color(StyleColor::Button, c);
                if ctx.button(&item.label) {
                    if let Some(v) = value.as_deref_mut() { *v = !*v; }
                }
                ctx.pop_style_color();
            }
        }
    }

    pub fn render(&mut self, ctx: &mut Context) {
        if self.items.is_empty() || ctx.current_window_for_items().is_none() { return; }
        ctx.push_id(&self.id);
        let (fp, isp) = (ctx.style.frame_padding, ctx.style.item_spacing);
        let chevron_w = ctx.calc_text_size(">>").x + fp.x * 2.0 + 8.0;
        let avail_x = ctx.get_content_region_avail().x;
        let mut total = 0.0f32;
        for item in self.items.iter_mut() {
            let text_w = ctx.calc_text_size_with(visible_label(&item.label), false, -1.0).x;
            let w = match item.kind {
                ToolbarKind::Text => text_w + 8.0,
                ToolbarKind::Sep => 8.0,
                _ => text_w + fp.x * 2.0 + 8.0,
            };
            item.width = w + isp.x;
            total += item.width;
        }
        let mut drawn = 0usize;
        if total <= avail_x {
            while drawn < self.items.len() {
                if drawn > 0 { ctx.same_line(); }
                ctx.push_id_int(drawn as i32);
                Self::draw_item(ctx, &mut self.items[drawn]);
                ctx.pop_id();
                drawn += 1;
            }
            ctx.pop_id();
            return;
        }
        let cutoff = avail_x - chevron_w;
        let mut used = 0.0f32;
        while drawn < self.items.len() {
            if used + self.items[drawn].width > cutoff { break; }
            if drawn > 0 { ctx.same_line(); }
            ctx.push_id_int(drawn as i32);
            Self::draw_item(ctx, &mut self.items[drawn]);
            ctx.pop_id();
            used += self.items[drawn].width;
            drawn += 1;
        }
        if drawn > 0 { ctx.same_line(); }
        if ctx.button(">>") { ctx.open_popup("##vg_toolbar_more"); }
        if ctx.begin_popup("##vg_toolbar_more") {
            for i in drawn..self.items.len() {
                ctx.push_id_int(i as i32);
                let item = &mut self.items[i];
                match &mut item.kind {
                    ToolbarKind::Sep => ctx.separator(),
                    ToolbarKind::Text => ctx.text_unformatted(&item.label),
                    ToolbarKind::Button(run) => {
                        if ctx.menu_item(&item.label) {
                            if let Some(r) = run.as_mut() { r(ctx); }
                        }
                    }
                    ToolbarKind::Toggle(value) => {
                        let on = value.as_deref().copied().unwrap_or(false);
                        if ctx.menu_item_with(&item.label, "", on, true) {
                            if let Some(v) = value.as_deref_mut() { *v = !*v; }
                        }
                    }
                }
                ctx.pop_id();
            }
            ctx.end_popup();
        }
        ctx.pop_id();
    }
}

// ===========================================================================
// Hex editor object
// ===========================================================================

/// A memory-viewer object around [`Context::hex_editor`] (`VgHexEditor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexEditor {
    pub read_only: bool,
    pub cols: i32,
    pub show_ascii: bool,
    pub show_address: bool,
    /// [min, max) is tinted when max > min.
    pub highlight_min: usize,
    pub highlight_max: usize,
    /// Caret and selection.
    pub state: HexEditorState,
}

impl Default for HexEditor {
    fn default() -> Self {
        HexEditor { read_only: false, cols: 16, show_ascii: true, show_address: true, highlight_min: usize::MAX, highlight_max: usize::MAX, state: HexEditorState::default() }
    }
}

impl HexEditor {
    pub const NONE: usize = usize::MAX;

    /// The editor into the current window (fills the remaining space). True when a byte changed.
    pub fn draw_contents(&mut self, ctx: &mut Context, mem: &mut [u8], base_display_addr: usize) -> bool {
        let options = HexEditorOptions {
            bytes_per_row: self.cols,
            show_ascii: self.show_ascii,
            read_only: self.read_only,
            show_address: self.show_address,
            base_address: base_display_addr,
            highlight_min: self.highlight_min,
            highlight_max: self.highlight_max,
        };
        let mut avail = ctx.get_content_region_avail();
        avail.x = avail.x.max(64.0);
        avail.y = avail.y.max(64.0);
        ctx.push_id_ptr(self as *const HexEditor as usize);
        let changed = ctx.hex_editor_with("##vg_hex_editor", mem, avail, Some(&mut self.state), options);
        ctx.pop_id();
        changed
    }

    /// A window with the editor in it.
    pub fn draw(&mut self, ctx: &mut Context, title: &str, mem: &mut [u8], p_open: Option<&mut bool>, base_display_addr: usize) -> bool {
        if p_open.as_deref() == Some(&false) { return false; }
        let mut changed = false;
        ctx.set_next_window_size_with(Vec2::new(560.0, 360.0), Cond::FirstUseEver);
        if ctx.begin_with(title, p_open, WindowFlags::NO_SCROLLBAR) { changed = self.draw_contents(ctx, mem, base_display_addr); }
        ctx.end();
        changed
    }
}

// ===========================================================================
// Model data grid
// ===========================================================================

/// The rows of a [`Context::data_grid_model`] (`VgDataGridModel`).
pub trait DataGridModel {
    fn row_count(&self) -> i32;
    /// Fill `out` with the text of one cell (it arrives empty).
    fn get_cell(&self, row: i32, column: i32, out: &mut String);
}

/// At most this many rows are shown (`k_data_grid_max_rows`).
pub const DATA_GRID_MAX_ROWS: i32 = 1 << 22;

fn ao_parse_number(s: &str) -> Option<f64> {
    let t = ao_trim(s);
    if t.is_empty() { return None; }
    let (v, n) = from_chars_f64_prefix(t)?;
    if n != t.len() || !v.is_finite() { return None; }
    Some(v)
}

impl Context {
    /// A read-only grid over a model (C++ `data_grid(id, columns, model, ...)`):
    /// a filter box, sortable columns (numbers sort as numbers when a whole
    /// column is numeric), row selection. Returns the model row clicked this frame, or -1.
    pub fn data_grid_model(&mut self, id: &str, cols: &[DataGridColumn], model: &dyn DataGridModel, size: Vec2, mut selected_row: Option<&mut i32>) -> i32 {
        if cols.is_empty() || cols.len() > 64 || self.current_window_for_items().is_none() { return -1; }
        let col_count = cols.len() as i32;
        let key = self.get_id(id).0;
        let frame = self.frame_count;
        let mut st = {
            let g = self.ports().model_grids.entry(key).or_default();
            g.last_frame = frame;
            std::mem::take(g)
        };
        st.last_frame = frame;
        let mut activated = -1;

        self.push_id(id);
        self.set_next_item_width(-1.0);
        let _ = self.input_text_with_hint("##filter", "filter...", &mut st.filter);
        if st.filter.len() > 256 {
            let n = ao_clip_utf8(&st.filter, 256).len();
            st.filter.truncate(n);
        }
        let mut size = size;
        if !size.x.is_finite() || size.x < 0.0 { size.x = 0.0; }
        if !size.y.is_finite() || size.y <= 0.0 { size.y = self.get_text_line_height_with_spacing() * 12.0; }
        let flags = TableFlags::RESIZABLE | TableFlags::REORDERABLE | TableFlags::SORTABLE | TableFlags::ROW_BG | TableFlags::BORDERS_INNER | TableFlags::SCROLL_Y
            | TableFlags::SCROLL_X;
        if !self.begin_table_with("##grid", col_count, flags, size, 0.0) {
            self.pop_id();
            *self.ports().model_grids.entry(key).or_default() = st;
            return -1;
        }
        for c in cols {
            let cf = if c.sortable { TableColumnFlags::NONE } else { TableColumnFlags::NO_SORT };
            if c.width > 0.0 && c.width.is_finite() {
                self.table_setup_column_with(&c.label, cf | TableColumnFlags::WIDTH_FIXED, c.width, Id::NONE);
            } else {
                self.table_setup_column_with(&c.label, cf, 0.0, Id::NONE);
            }
        }
        self.table_setup_scroll_freeze(0, 1);
        self.table_headers_row();
        if let Some(specs) = self.table_get_sort_specs() {
            if specs.dirty {
                if specs.specs_count() > 0 {
                    st.sort_col = specs.specs[0].column_index;
                    st.sort_asc = specs.specs[0].direction == SortDirection::Ascending;
                } else {
                    st.sort_col = -1;
                }
                specs.dirty = false;
            }
        }

        let rc = model.row_count().clamp(0, DATA_GRID_MAX_ROWS);
        let rebuild = rc != st.last_count || st.filter != st.last_filter || st.sort_col != st.last_sort_col || st.sort_asc != st.last_sort_asc;
        let mut cell = String::new();
        if rebuild {
            st.index.clear();
            st.index.reserve(rc as usize);
            let has_filter = !st.filter.is_empty();
            for r in 0..rc {
                if !has_filter {
                    st.index.push(r);
                    continue;
                }
                let mut matched = false;
                let mut c = 0;
                while c < col_count && !matched {
                    cell.clear();
                    model.get_cell(r, c, &mut cell);
                    matched = cell.contains(st.filter.as_str());
                    c += 1;
                }
                if matched { st.index.push(r); }
            }
            if st.sort_col >= 0 && st.sort_col < col_count && st.index.len() > 1 {
                // The model is asked for each key once; sorting on the stored
                // keys keeps the comparison a strict weak order.
                let mut all_numeric = true;
                let mut keys: Vec<(i32, f64, String)> = Vec::with_capacity(st.index.len());
                for &row in &st.index {
                    let mut s = String::new();
                    model.get_cell(row, st.sort_col, &mut s);
                    let mut number = 0.0;
                    if all_numeric {
                        match ao_parse_number(&s) {
                            Some(v) => number = v,
                            None => all_numeric = false,
                        }
                    }
                    keys.push((row, number, s));
                }
                let asc = st.sort_asc;
                keys.sort_by(|a, b| {
                    let less = |x: &(i32, f64, String), y: &(i32, f64, String)| {
                        if all_numeric { if asc { x.1 < y.1 } else { y.1 < x.1 } } else if asc { x.2 < y.2 } else { y.2 < x.2 }
                    };
                    if less(a, b) {
                        std::cmp::Ordering::Less
                    } else if less(b, a) {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                });
                for (i, k) in keys.iter().enumerate() { st.index[i] = k.0; }
            }
            st.last_count = rc;
            st.last_filter = st.filter.clone();
            st.last_sort_col = st.sort_col;
            st.last_sort_asc = st.sort_asc;
        }

        let mut clipper = ListClipper::default();
        clipper.begin(self, st.index.len() as i32, -1.0);
        while clipper.step(self) {
            for i in clipper.display_start..clipper.display_end {
                if i as usize >= st.index.len() { break; }
                let row = st.index[i as usize];
                self.table_next_row();
                for c in 0..col_count {
                    if !self.table_set_column_index(c) { continue; }
                    cell.clear();
                    model.get_cell(row, c, &mut cell);
                    if c == 0 {
                        self.push_id_int(row);
                        let sel = selected_row.as_deref().copied() == Some(row);
                        // "##" keeps cell text that happens to contain an id marker out of the id.
                        cell.push_str("##row");
                        if self.selectable_with(&cell, sel, SelectableFlags::SPAN_ALL_COLUMNS, Vec2::ZERO) {
                            if let Some(s) = selected_row.as_deref_mut() { *s = row; }
                            activated = row;
                        }
                        self.pop_id();
                    } else {
                        self.text_unformatted(&cell);
                    }
                }
            }
        }
        clipper.end(self);
        self.end_table();
        self.pop_id();
        *self.ports().model_grids.entry(key).or_default() = st;
        activated
    }
}

// ===========================================================================
// Key chords, actions and chord shortcuts
// ===========================================================================

/// Modifiers + a key (`VgKeyChord`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyChord {
    pub mods: ModFlags,
    pub key: Key,
}

impl KeyChord {
    pub const fn new(mods: ModFlags, key: Key) -> KeyChord { KeyChord { mods, key } }
    pub fn valid(&self) -> bool { self.key != Key::None }
    /// "Ctrl+Shift+S" for display (1.x GetShortcutLabel).
    pub fn label(&self) -> String { crate::core::compat::get_shortcut_label(self.mods, self.key) }
}

/// "Ctrl+Shift+S" for display (C++ `get_shortcut_label(VgKeyChord)`).
pub fn get_shortcut_label_chord(chord: KeyChord) -> String { chord.label() }

fn key_offset(base: Key, n: usize) -> Key { Key::from_index(base as usize + n).unwrap_or(Key::None) }

fn ao_parse_key_token(t: &str) -> Key {
    if t.is_empty() { return Key::None; }
    let b = t.as_bytes();
    if b.len() == 1 {
        let c = b[0].to_ascii_lowercase();
        if c.is_ascii_lowercase() { return key_offset(Key::A, (c - b'a') as usize); }
        if c.is_ascii_digit() { return key_offset(Key::Num0, (c - b'0') as usize); }
    }
    if b[0].eq_ignore_ascii_case(&b'f') && (2..=3).contains(&b.len()) && b[1..].iter().all(|c| c.is_ascii_digit()) {
        let n: usize = b[1..].iter().fold(0, |n, c| n * 10 + (c - b'0') as usize);
        if (1..=12).contains(&n) { return key_offset(Key::F1, n - 1); }
        if (13..=24).contains(&n) { return key_offset(Key::F13, n - 13); }
    }
    const NAMED: [(&str, Key); 36] = [
        ("Space", Key::Space),
        ("Enter", Key::Enter),
        ("Return", Key::Enter),
        ("Escape", Key::Escape),
        ("Esc", Key::Escape),
        ("Tab", Key::Tab),
        ("Backspace", Key::Backspace),
        ("Delete", Key::Delete),
        ("Del", Key::Delete),
        ("Insert", Key::Insert),
        ("Ins", Key::Insert),
        ("Home", Key::Home),
        ("End", Key::End),
        ("PageUp", Key::PageUp),
        ("PgUp", Key::PageUp),
        ("PageDown", Key::PageDown),
        ("PgDn", Key::PageDown),
        ("Left", Key::LeftArrow),
        ("Right", Key::RightArrow),
        ("Up", Key::UpArrow),
        ("Down", Key::DownArrow),
        ("Comma", Key::Comma),
        ("Period", Key::Period),
        ("Slash", Key::Slash),
        ("Backslash", Key::Backslash),
        ("Semicolon", Key::Semicolon),
        ("Apostrophe", Key::Apostrophe),
        ("Minus", Key::Minus),
        ("Equal", Key::Equal),
        ("LeftBracket", Key::LeftBracket),
        ("RightBracket", Key::RightBracket),
        ("GraveAccent", Key::GraveAccent),
        ("Tilde", Key::GraveAccent),
        ("AppBack", Key::AppBack),
        ("AppForward", Key::AppForward),
        ("Oem102", Key::Oem102),
    ];
    NAMED.iter().find(|(n, _)| ao_iequals(n, t)).map_or(Key::None, |(_, k)| *k)
}

/// "Ctrl+Shift+S", "Cmd+K", "Alt+F4", "Ctrl+PageUp" ... (case-insensitive).
/// An unknown token or a chord without a key gives an invalid chord.
pub fn parse_shortcut(text_value: &str) -> KeyChord {
    if text_value.len() > 128 { return KeyChord::default(); }
    let mut mods = ModFlags::NONE;
    let mut key = Key::None;
    for tok in text_value.split('+') {
        let tok = ao_trim(tok);
        if tok.is_empty() { continue; }
        if ao_iequals(tok, "Ctrl") || ao_iequals(tok, "Control") || ao_iequals(tok, "Cmd") || ao_iequals(tok, "Command") {
            mods |= ModFlags::CTRL;
        } else if ao_iequals(tok, "Shift") {
            mods |= ModFlags::SHIFT;
        } else if ao_iequals(tok, "Alt") || ao_iequals(tok, "Option") {
            mods |= ModFlags::ALT;
        } else if ao_iequals(tok, "Super") || ao_iequals(tok, "Win") || ao_iequals(tok, "Meta") {
            mods |= ModFlags::SUPER;
        } else {
            let k = ao_parse_key_token(tok);
            if k == Key::None { return KeyChord::default(); } // an unknown token makes the whole chord invalid
            key = k; // the last key wins
        }
    }
    if key == Key::None { return KeyChord::default(); }
    KeyChord { mods, key }
}

/// A registered action (`VgAction`).
#[derive(Clone)]
pub struct Action {
    /// Required, unique.
    pub id: String,
    pub label: String,
    pub category: String,
    pub icon: String,
    /// Parsed with [`parse_shortcut`].
    pub shortcut: String,
    pub run: Option<AppFn>,
    pub enabled: bool,
}

impl Default for Action {
    fn default() -> Self {
        Action { id: String::new(), label: String::new(), category: String::new(), icon: String::new(), shortcut: String::new(), run: None, enabled: true }
    }
}

/// `actions::k_max_actions`.
pub const MAX_ACTIONS: usize = 4096;
/// `k_max_chord_shortcuts`.
pub const MAX_CHORD_SHORTCUTS: usize = 256;
/// `k_max_dropped_files`.
pub const MAX_DROPPED_FILES: usize = 128;
/// `k_max_dropped_path_bytes`.
pub const MAX_DROPPED_PATH_BYTES: usize = 32768;

/// A palette command, 1.x spelling (`VgCommand`).
#[derive(Clone)]
pub struct Command {
    /// Shown and matched.
    pub name: String,
    /// Extra search terms.
    pub keywords: String,
    pub action: Option<AppFn>,
}

impl Context {
    /// A chord without Ctrl / Alt / Super is plain typing while a text field
    /// has the keyboard, so it must not fire a shortcut there.
    fn ao_chord_allowed(&self, chord: KeyChord) -> bool {
        if chord.mods.intersects(ModFlags::CTRL | ModFlags::ALT | ModFlags::SUPER) { return true; }
        !self.want_text_input()
    }

    /// The chord was pressed this frame (C++ `is_key_chord_pressed(VgKeyChord, repeat)`).
    pub fn is_chord_pressed(&self, chord: KeyChord, repeat: bool) -> bool {
        if !chord.valid() || chord.key.index() >= KEY_COUNT { return false; }
        self.is_key_chord_pressed_with(chord.mods, chord.key, repeat)
    }

    /// Routed shortcut from text: `if ctx.shortcut_str("Ctrl+S", InputFlags::NONE) { save(); }`.
    pub fn shortcut_str(&mut self, chord: &str, flags: InputFlags) -> bool {
        let c = parse_shortcut(chord);
        c.valid() && self.shortcut_with(c.mods, c.key, flags)
    }

    // ---- Actions (C++ namespace actions::) ----

    /// Adds the action, or replaces the one with the same id. False when the
    /// id is empty or the registry is full.
    pub fn actions_register(&mut self, action: Action) -> bool {
        if action.id.is_empty() { return false; }
        let chord = parse_shortcut(&action.shortcut);
        let ps = self.ports();
        if let Some(s) = ps.actions.iter_mut().find(|s| s.meta.id == action.id) {
            *s = ActionSlot { meta: action, chord };
            return true;
        }
        if ps.actions.len() >= MAX_ACTIONS { return false; }
        ps.actions.push(ActionSlot { meta: action, chord });
        true
    }

    /// Runs it. False when unknown, disabled or without a callback.
    pub fn actions_invoke(&mut self, id: &str) -> bool {
        let Some(s) = self.ports().actions.iter().find(|s| s.meta.id == id).map(|s| (s.meta.enabled, s.meta.run.clone())) else { return false };
        match s {
            (true, Some(run)) => {
                run(self); // run from a copy: the callback may change the registry
                true
            }
            _ => false,
        }
    }

    pub fn actions_set_enabled(&mut self, id: &str, enabled: bool) {
        if let Some(s) = self.ports().actions.iter_mut().find(|s| s.meta.id == id) { s.meta.enabled = enabled; }
    }

    /// A copy of the action.
    pub fn actions_find(&mut self, id: &str) -> Option<Action> { self.ports().actions.iter().find(|s| s.meta.id == id).map(|s| s.meta.clone()) }
    pub fn actions_count(&mut self) -> i32 { self.ports().actions.len() as i32 }
    pub fn actions_at(&mut self, index: i32) -> Option<Action> {
        if index < 0 { return None; }
        self.ports().actions.get(index as usize).map(|s| s.meta.clone())
    }
    pub fn actions_clear(&mut self) { self.ports().actions.clear(); }

    /// Runs every enabled action whose shortcut was pressed this frame. Call
    /// once a frame. Ignored while a text field has the keyboard.
    pub fn actions_process_shortcuts(&mut self) {
        let slots = self.ports().actions.clone();
        let pending: Vec<AppFn> = slots
            .iter()
            .filter(|s| s.meta.enabled && s.chord.valid() && self.ao_chord_allowed(s.chord) && self.is_chord_pressed(s.chord, false))
            .filter_map(|s| s.meta.run.clone())
            .collect();
        for run in pending { run(self); }
    }

    // ---- Chord shortcuts ----

    /// A chord bound to a callback; also listed in the command palette under
    /// `name`. False when the chord is invalid or the table is full.
    pub fn register_shortcut(&mut self, chord: KeyChord, name: &str, action: AppFn) -> bool {
        if !chord.valid() { return false; }
        if self.ports().chord_shortcuts.len() >= MAX_CHORD_SHORTCUTS { return false; }
        if !name.is_empty() { self.command_palette_register_with(name, name, action.clone(), "", &chord.label()); }
        self.ports().chord_shortcuts.push(ChordShortcut { chord, name: name.to_owned(), action });
        true
    }

    pub fn clear_shortcuts(&mut self) {
        let names: Vec<String> = self.ports().chord_shortcuts.iter().filter(|s| !s.name.is_empty()).map(|s| s.name.clone()).collect();
        for n in names { self.command_palette_unregister(&n); }
        self.ports().chord_shortcuts.clear();
    }

    /// Runs the callbacks of the chords pressed this frame. Call once a frame.
    pub fn dispatch_shortcuts(&mut self) {
        let list = self.ports().chord_shortcuts.clone();
        let pending: Vec<AppFn> =
            list.iter().filter(|s| self.ao_chord_allowed(s.chord) && self.is_chord_pressed(s.chord, false)).map(|s| s.action.clone()).collect();
        for run in pending { run(self); }
    }

    pub fn chord_shortcut_count(&mut self) -> i32 { self.ports().chord_shortcuts.len() as i32 }

    // ---- Command palette, 1.x spelling ----

    pub fn register_command(&mut self, command: &Command) {
        let Some(action) = command.action.clone() else { return };
        if command.name.is_empty() { return; }
        self.command_palette_register(&command.name, &command.name, action);
        if let Some(e) = self.palette().commands.iter_mut().find(|e| e.id == command.name) { e.keywords = command.keywords.clone(); }
    }
    pub fn clear_commands(&mut self) { self.command_palette_clear(); }
    pub fn open_command_palette(&mut self) { self.command_palette_open(); }
    pub fn close_command_palette(&mut self) { self.command_palette_close(); }
    pub fn is_command_palette_open(&self) -> bool { self.command_palette_is_open() }
    pub fn render_command_palette(&mut self) { let _ = self.command_palette_draw(); }

    // ---- Files dropped on the window ----

    /// Call from the platform's file-drop event with UTF-8 paths. Replaces an
    /// earlier pending drop (at most 128 paths of at most 32 KiB, no NULs).
    pub fn notify_files_dropped(&mut self, paths: &[&str]) {
        let ps = self.ports();
        ps.dropped.clear();
        for p in paths {
            if ps.dropped.len() >= MAX_DROPPED_FILES { break; }
            if p.is_empty() || p.len() > MAX_DROPPED_PATH_BYTES || p.contains('\0') { continue; }
            ps.dropped.push(p.to_string());
        }
        ps.drop_pending = !ps.dropped.is_empty();
    }

    pub fn has_pending_drop(&self) -> bool { self.ports_if_any().is_some_and(|p| p.drop_pending) }

    /// A dashed target area. True on the frame files were dropped while the
    /// mouse was over it; `out_paths` then holds them and the drop is consumed.
    ///
    /// Uses `size = Vec2::ZERO`; [`drop_zone_files_with`](Self::drop_zone_files_with) takes every argument.
    pub fn drop_zone_files(&mut self, label: &str, out_paths: &mut Vec<String>) -> bool { self.drop_zone_files_with(label, out_paths, Vec2::ZERO) }
    /// [`drop_zone_files`](Self::drop_zone_files) with every argument.
    ///
    /// A dashed target area. True on the frame files were dropped while the
    /// mouse was over it; `out_paths` then holds them and the drop is consumed.
    pub fn drop_zone_files_with(&mut self, label: &str, out_paths: &mut Vec<String>, size: Vec2) -> bool {
        out_paths.clear();
        let Some(w) = self.current_window_for_items() else { return false };
        let avail = self.get_content_region_avail();
        let mut size = size;
        if !size.x.is_finite() || size.x <= 0.0 { size.x = avail.x.max(16.0); }
        if !size.y.is_finite() || size.y <= 0.0 { size.y = 80.0; }
        size.x = size.x.min(16384.0);
        size.y = size.y.min(16384.0);
        let pos = self.get_cursor_screen_pos();
        self.push_id(label);
        let _ = self.invisible_button("##drop", size, ButtonFlags::NONE);
        self.pop_id();
        let hover = self.is_item_hovered();
        let end_pos = Vec2::new(pos.x + size.x, pos.y + size.y);
        let pending = self.ports().drop_pending;
        let t = DrawTarget::Window(w);
        let border = self.style_color(if hover || pending { StyleColor::ButtonHovered } else { StyleColor::Border }, 1.0);
        self.dl(t).add_rect_with(pos, end_pos, border, 6.0, 1.5, DrawFlags::NONE);
        let shown = visible_label(label);
        let ts = self.calc_text_size_with(shown, false, -1.0);
        let dis = self.style_color(StyleColor::TextDisabled, 1.0);
        self.dl(t).push_clip_rect(crate::core::types::Rect::new(pos, end_pos));
        self.dl_text(t, Vec2::new(pos.x + (size.x - ts.x) * 0.5, pos.y + (size.y - ts.y) * 0.5), dis, shown.as_bytes(), 0.0);
        self.dl(t).pop_clip_rect();
        if !pending { return false; }
        // The OS reports a drop without a hovered item, so the test is on the rectangle, as in 1.x.
        if !self.is_mouse_hovering_rect(pos, end_pos, true) { return false; }
        let ps = self.ports();
        *out_paths = std::mem::take(&mut ps.dropped);
        ps.drop_pending = false;
        !out_paths.is_empty()
    }
}

// ===========================================================================
// File dialogs
// ===========================================================================

const FD_MAX_ENTRIES: usize = 10000;

fn fd_utf8(p: &Path) -> String { p.to_string_lossy().into_owned() }

fn fd_parse_filter(filters: &str) -> String {
    let filters = ao_trim(filters);
    if filters.is_empty() || filters.len() > 64 { return String::new(); }
    let mut out = String::new();
    match filters.rfind('.') {
        Some(dot) if dot + 1 < filters.len() => out = filters[dot..].to_owned(),
        None if !filters.starts_with('*') => out = format!(".{filters}"),
        _ => {}
    }
    if out.contains(['*', '?', '/', '\\']) { out.clear(); } // "*.*": every file
    out
}

fn fd_refresh(st: &mut FileDialog) {
    st.dirs.clear();
    st.files.clear();
    st.truncated = false;
    let mut dir = PathBuf::from(&st.cwd);
    if st.cwd.is_empty() || !dir.is_dir() {
        dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        st.cwd = fd_utf8(&dir);
    }
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd {
            let Ok(e) = e else { break }; // an iteration error ends the listing, as in C++
            if st.dirs.len() + st.files.len() >= FD_MAX_ENTRIES {
                st.truncated = true;
                break;
            }
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.is_empty() { continue; }
            let Ok(md) = std::fs::metadata(&path) else { continue };
            if md.is_dir() {
                st.dirs.push(name);
            } else if md.is_file() {
                let ext = path.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default();
                if st.filter_ext.is_empty() || ao_iequals(&ext, &st.filter_ext) { st.files.push(name); }
            }
        }
    }
    st.dirs.sort();
    st.files.sort();
    st.needs_refresh = false;
}

/// A file name typed by the user: no path separators, no "..", nothing empty.
fn fd_valid_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name == "." || name == ".." { return false; }
    !name.contains(['/', '\\', '\0'])
}

impl Context {
    fn fd_render(&mut self, st: &mut FileDialog, title: &str, out: &mut String) -> DialogResult {
        if !st.active {
            st.active = true;
            st.shown = false;
            st.needs_refresh = true;
            self.open_popup(title);
        }
        if st.needs_refresh { fd_refresh(st); }
        let mut res = DialogResult::None;
        self.set_next_window_size_with(Vec2::new(560.0, 420.0), Cond::FirstUseEver);
        if self.begin_popup_modal_with(title, None, WindowFlags::NO_SAVED_SETTINGS) {
            st.shown = true;
            self.text_unformatted(&st.cwd.clone());
            self.separator();
            if self.begin_child_with("##entries", Vec2::new(0.0, -64.0), ChildFlags::BORDERS, WindowFlags::NONE) {
                if self.button("..") {
                    if let Some(parent) = Path::new(&st.cwd).parent() {
                        if !parent.as_os_str().is_empty() { st.cwd = fd_utf8(parent); }
                    }
                    st.needs_refresh = true;
                }
                // Selecting an entry changes the lists, so the loops stop there.
                let c = self.style_color(StyleColor::CheckMark, 1.0);
                self.push_style_color(StyleColor::Text, c);
                let mut i = 0;
                while i < st.dirs.len() && !st.needs_refresh {
                    self.push_id_int(i as i32);
                    if self.selectable(&format!("[DIR] {}##d", st.dirs[i])) {
                        st.cwd = fd_utf8(&Path::new(&st.cwd).join(&st.dirs[i]));
                        st.needs_refresh = true;
                    }
                    self.pop_id();
                    i += 1;
                }
                self.pop_style_color();
                let mut i = 0;
                while i < st.files.len() && !st.needs_refresh {
                    self.push_id_int((i + st.dirs.len()) as i32);
                    let sel = st.files[i] == st.name;
                    if self.selectable_with(&format!("{}##f", st.files[i]), sel, SelectableFlags::NONE, Vec2::ZERO) { st.name = st.files[i].clone(); }
                    self.pop_id();
                    i += 1;
                }
                if st.truncated { self.text_disabled(format!("(only the first {FD_MAX_ENTRIES} entries are listed)")); }
            }
            self.end_child();
            self.set_next_item_width(-120.0);
            let _ = self.input_text("##name", &mut st.name);
            if st.name.len() > 255 {
                let n = ao_clip_utf8(&st.name, 255).len();
                st.name.truncate(n);
            }
            self.same_line();
            if self.button_with(if st.save_mode { "Save" } else { "Open" }, Vec2::new(54.0, 0.0)) && fd_valid_name(&st.name) {
                *out = fd_utf8(&Path::new(&st.cwd).join(&st.name));
                res = DialogResult::Ok;
                self.close_current_popup();
            }
            self.same_line();
            if self.button_with("Cancel", Vec2::new(54.0, 0.0)) {
                res = DialogResult::Cancel;
                self.close_current_popup();
            }
            self.end_popup();
        } else if st.shown {
            res = DialogResult::Cancel; // it was up and is gone: closed from outside (Escape)
        }
        if res != DialogResult::None { st.active = false; }
        res
    }

    /// An in-app open-file browser (no OS dialog). Call every frame while it
    /// should be up: Ok(path) once the user confirms, Err(None) while open,
    /// Err(Cancel) when cancelled. `filters` names one extension.
    ///
    /// Uses `filters = ""`; [`get_open_file_name_with`](Self::get_open_file_name_with) takes every argument.
    pub fn get_open_file_name(&mut self) -> Result<String, DialogResult> { self.get_open_file_name_with("") }
    /// [`get_open_file_name`](Self::get_open_file_name) with every argument.
    ///
    /// An in-app open-file browser (no OS dialog). Call every frame while it
    /// should be up: Ok(path) once the user confirms, Err(None) while open,
    /// Err(Cancel) when cancelled. `filters` names one extension.
    pub fn get_open_file_name_with(&mut self, filters: &str) -> Result<String, DialogResult> {
        let mut st = std::mem::take(&mut self.ports().open_dialog);
        if !st.active {
            st.save_mode = false;
            st.filter_ext = fd_parse_filter(filters);
        }
        let mut out = String::new();
        let r = self.fd_render(&mut st, "Open File##vg_file_dialog", &mut out);
        self.ports().open_dialog = st;
        if r == DialogResult::Ok { Ok(out) } else { Err(r) }
    }

    /// An in-app save-file browser (see [`get_open_file_name`](Self::get_open_file_name)).
    ///
    /// Uses `default_name = ""`, `filters = ""`; [`get_save_file_name_with`](Self::get_save_file_name_with) takes every argument.
    pub fn get_save_file_name(&mut self) -> Result<String, DialogResult> { self.get_save_file_name_with("", "") }
    /// [`get_save_file_name`](Self::get_save_file_name) with every argument.
    ///
    /// An in-app save-file browser (see [`get_open_file_name`](Self::get_open_file_name)).
    pub fn get_save_file_name_with(&mut self, default_name: &str, filters: &str) -> Result<String, DialogResult> {
        let mut st = std::mem::take(&mut self.ports().save_dialog);
        if !st.active {
            st.save_mode = true;
            st.filter_ext = fd_parse_filter(filters);
            if fd_valid_name(default_name) { st.name = default_name.to_owned(); }
        }
        let mut out = String::new();
        let r = self.fd_render(&mut st, "Save File##vg_file_dialog", &mut out);
        self.ports().save_dialog = st;
        if r == DialogResult::Ok { Ok(out) } else { Err(r) }
    }
}

// ===========================================================================
// Tagged rich text
// ===========================================================================

const RT_MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
struct RtStyle {
    color: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    code: bool,
}

impl Default for RtStyle {
    fn default() -> Self { RtStyle { color: COLOR_AUTO, bold: false, italic: false, underline: false, code: false } }
}

fn rt_hex6(p: &str) -> Option<Color> {
    let b = p.as_bytes();
    if b.len() < 6 { return None; }
    let mut v = 0u32;
    for &c in &b[..6] {
        let n = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => return None,
        } as u32;
        v = (v << 4) | n;
    }
    Some(Color::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 255))
}

fn rt_apply_tag(t: &str, st: &mut RtStyle) {
    match t {
        "b" => st.bold = true,
        "i" => st.italic = true,
        "u" => st.underline = true,
        "/b" => st.bold = false,
        "/i" => st.italic = false,
        "/u" => st.underline = false,
        "code" => st.code = true,
        "/code" => st.code = false,
        "/c" => st.color = COLOR_AUTO,
        _ => {
            if t.len() >= 8 && t.starts_with("c=") {
                if let Some(c) = rt_hex6(&t[2..]) { st.color = c; }
            }
        }
    }
}

impl Context {
    fn rt_emit(&mut self, run: &str, st: &RtStyle, first: &mut bool) {
        if run.is_empty() { return; }
        if !*first { self.same_line_with(0.0, 0.0); }
        *first = false;
        let sz = self.calc_text_size_with(run, false, -1.0);
        let lh = self.get_text_line_height();
        self.dummy(Vec2::new(sz.x.max(1.0), lh));
        let p = self.get_item_rect_min();
        let Some(w) = self.current_window else { return };
        let t = DrawTarget::Window(w);
        let mut col = if st.color != COLOR_AUTO { st.color } else { self.style_color(if st.italic { StyleColor::TextDisabled } else { StyleColor::Text }, 1.0) };
        if st.code {
            let bg = self.style_color(StyleColor::FrameBg, 1.0);
            self.dl(t).add_rect_filled_with(Vec2::new(p.x - 2.0, p.y - 1.0), Vec2::new(p.x + sz.x + 2.0, p.y + sz.y + 1.0), bg, 2.0, DrawFlags::NONE);
            if st.color == COLOR_AUTO { col = Color::rgba(230, 179, 115, 255); }
        }
        self.dl_text(t, p, col, run.as_bytes(), 0.0);
        if st.bold { self.dl_text(t, Vec2::new(p.x + 0.6, p.y), col, run.as_bytes(), 0.0); }
        if st.underline { self.dl(t).add_line(Vec2::new(p.x, p.y + sz.y), Vec2::new(p.x + sz.x, p.y + sz.y), col); }
    }

    /// One line of text with inline tags: `<b> <i> <u> <code> <c=RRGGBB>` and
    /// their closing forms (`</c>` restores the colour). Unknown tags are skipped.
    pub fn rich_text_tagged(&mut self, tagged: &str) {
        if self.current_window_for_items().is_none() { return; }
        let tagged = ao_clip_utf8(tagged, RT_MAX_BYTES);
        let mut st = RtStyle::default();
        let mut first = true;
        let mut pos = 0;
        while pos < tagged.len() {
            if tagged.as_bytes()[pos] == b'<' {
                let Some(close) = tagged[pos..].find('>').map(|c| c + pos) else {
                    self.rt_emit(&tagged[pos..], &st, &mut first);
                    break;
                };
                rt_apply_tag(&tagged[pos + 1..close], &mut st);
                pos = close + 1;
                continue;
            }
            let next = tagged[pos..].find('<').map_or(tagged.len(), |n| n + pos);
            self.rt_emit(&tagged[pos..next], &st, &mut first);
            pos = next;
        }
    }

    /// Size of the text with the tags removed.
    pub fn calc_rich_text_size(&self, tagged: &str) -> Vec2 {
        let tagged = ao_clip_utf8(tagged, RT_MAX_BYTES);
        let mut plain = String::with_capacity(tagged.len());
        let mut pos = 0;
        while pos < tagged.len() {
            if tagged.as_bytes()[pos] == b'<' {
                match tagged[pos..].find('>') {
                    Some(c) => {
                        pos += c + 1;
                        continue;
                    }
                    None => {
                        plain.push_str(&tagged[pos..]); // drawn as text
                        break;
                    }
                }
            }
            let next = tagged[pos..].find('<').map_or(tagged.len(), |n| n + pos);
            plain.push_str(&tagged[pos..next]);
            pos = next;
        }
        self.calc_text_size_with(&plain, false, -1.0)
    }
}

// ===========================================================================
// Default thread pool
// ===========================================================================

impl Context {
    /// Starts the context's default pool (threads 0 = one per hardware
    /// thread). Calling it again while one is running does nothing.
    ///
    /// Uses `threads = 0`; [`thread_pool_init_with`](Self::thread_pool_init_with) takes every argument.
    pub fn thread_pool_init(&mut self) { self.thread_pool_init_with(0) }
    /// [`thread_pool_init`](Self::thread_pool_init) with every argument.
    ///
    /// Starts the context's default pool (threads 0 = one per hardware
    /// thread). Calling it again while one is running does nothing.
    pub fn thread_pool_init_with(&mut self, threads: u32) {
        if self.ports().pool.as_ref().is_some_and(|p| p.running()) { return; }
        let q = self.thread_queue();
        self.ports().pool = Some(ThreadPool::new(threads, Some(q)));
    }

    pub fn thread_pool_shutdown(&mut self) {
        if self.ports_if_any().is_none() { return; }
        if let Some(p) = self.ports().pool.as_ref() { p.shutdown(); }
    }

    /// The default pool, or None before thread_pool_init().
    pub fn thread_pool(&self) -> Option<&ThreadPool> { self.ports_if_any()?.pool.as_ref() }
    pub fn thread_pool_running(&self) -> bool { self.thread_pool().is_some_and(|p| p.running()) }
    pub fn thread_pool_size(&self) -> i32 { self.thread_pool().map_or(0, |p| p.size()) }
    /// Jobs waiting or running on the default pool.
    pub fn thread_pool_pending(&self) -> i32 { self.thread_pool().map_or(0, |p| p.pending()) }

    /// Work on the default pool (started on first use). The work must not touch the context.
    pub fn thread_async(&mut self, work: impl FnOnce() + Send + 'static) -> bool {
        self.thread_pool_init();
        self.thread_pool().is_some_and(|p| p.async_run(work))
    }

    /// Work, then `on_complete` on the UI thread at a later new_frame().
    pub fn thread_async_then(&mut self, work: impl FnOnce() + Send + 'static, on_complete: impl FnOnce(&mut Context) + Send + 'static) -> bool {
        self.thread_pool_init();
        self.thread_pool().is_some_and(|p| p.async_then(work, on_complete))
    }

    /// Work producing a T, delivered to `on_complete` on the UI thread.
    pub fn thread_async_with<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static,
                                                on_complete: impl FnOnce(&mut Context, T) + Send + 'static) -> bool {
        self.thread_pool_init();
        self.thread_pool().is_some_and(|p| p.async_with(work, on_complete))
    }

    /// Work whose result is polled through a [`Future`] (an empty one when
    /// no pool could be started).
    pub fn thread_async_future<T: Send + 'static>(&mut self, work: impl FnOnce() -> T + Send + 'static) -> Future<T> {
        self.thread_pool_init();
        self.thread_pool().map_or_else(Future::default, |p| p.async_future(work))
    }

    /// 1.x spelling of `thread_post`.
    pub fn post_to_main_thread(&mut self, f: impl FnOnce(&mut Context) + Send + 'static) { self.thread_post(Box::new(f)); }
    /// 1.x spelling of `thread_drain`.
    pub fn drain_main_thread_queue(&mut self) { let _ = self.thread_drain(); }
    /// 1.x spelling of `thread_pending`.
    pub fn pending_main_thread_callbacks(&self) -> i32 { self.thread_pending() }

    // ---- 1.x vangui_enhance.h ----

    /// 2.0 drains the task queue and advances theme transitions in
    /// new_frame(); what is left of the 1.x call is the file polling.
    pub fn new_frame_extras(&mut self) {
        let _ = self.poll_theme_file_changes();
        let _ = self.poll_style_sheet_changes();
    }

    /// 2.0 draws toasts and snackbars itself at end_frame(); this draws the command palette.
    pub fn render_extras(&mut self) { let _ = self.command_palette_draw(); }

    /// Tween pool, icon cache and thread-pool counters.
    ///
    /// Uses `p_open = None`; [`show_enhance_metrics_with`](Self::show_enhance_metrics_with) takes every argument.
    pub fn show_enhance_metrics(&mut self) { self.show_enhance_metrics_with(None) }
    /// [`show_enhance_metrics`](Self::show_enhance_metrics) with every argument.
    ///
    /// Tween pool, icon cache and thread-pool counters.
    pub fn show_enhance_metrics_with(&mut self, p_open: Option<&mut bool>) {
        if p_open.as_deref() == Some(&false) { return; }
        if self.begin_with("VanGUI-RS Enhance Metrics", p_open, WindowFlags::NONE) {
            let (active, cap, animating) = (self.anim().pool_active_count(), self.anim().pool_capacity(), self.anim().is_animating());
            self.text(format!("Active tweens : {active}"));
            self.text(format!("Pool capacity : {cap}"));
            self.text(format!("Animating     : {}", if animating { "yes" } else { "no" }));
            self.separator();
            let icons = self.get_icon_cache_size();
            self.text(format!("Icon meshes   : {icons} cached"));
            self.separator();
            self.text(format!("Thread pool   : {} ({} threads)", if self.thread_pool_running() { "running" } else { "stopped" }, self.thread_pool_size()));
            self.text(format!("Worker tasks  : {} pending", self.thread_pool_pending()));
            self.text(format!("Main callbacks: {} pending", self.thread_pending()));
            self.separator();
            self.text_disabled("A backend may sleep while nothing animates and no work is pending.");
        }
        self.end();
    }

    /// True while an animation runs or a completion is waiting: a backend
    /// that sleeps between events should draw another frame.
    pub fn enhance_wants_redraw(&mut self) -> bool { self.anim().is_animating() || self.thread_pending() > 0 || self.thread_pool_pending() > 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use std::cell::Cell;

    #[test]
    fn chords_parse_and_label() {
        let c = parse_shortcut("ctrl+shift+s");
        assert_eq!(c, KeyChord::new(ModFlags::CTRL | ModFlags::SHIFT, Key::S));
        assert_eq!(c.label(), "Ctrl+Shift+S");
        assert_eq!(parse_shortcut("Alt+F4").key, Key::F4);
        assert_eq!(parse_shortcut("F13").key, Key::F13);
        assert_eq!(parse_shortcut("Cmd+PgUp"), KeyChord::new(ModFlags::CTRL, Key::PageUp));
        assert!(!parse_shortcut("Ctrl+Bogus").valid());
        assert!(!parse_shortcut("Ctrl+Shift").valid());
        assert_eq!(fd_parse_filter("*.txt"), ".txt");
        assert_eq!(fd_parse_filter("txt"), ".txt");
        assert_eq!(fd_parse_filter("*.*"), "");
        assert!(fd_valid_name("a.txt") && !fd_valid_name("../a") && !fd_valid_name(".."));
        assert_eq!(rt_hex6("FF8000"), Some(Color::rgba(255, 128, 0, 255)));
    }

    struct Grid(Vec<(String, String)>);
    impl DataGridModel for Grid {
        fn row_count(&self) -> i32 { self.0.len() as i32 }
        fn get_cell(&self, row: i32, column: i32, out: &mut String) {
            let r = &self.0[row as usize];
            out.push_str(if column == 0 { &r.0 } else { &r.1 });
        }
    }

    #[test]
    fn objects_actions_drops_and_rich_text() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1200.0, 900.0));
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        assert!(ctx.actions_register(Action { id: "save".into(), shortcut: "Ctrl+S".into(), run: Some(Rc::new(move |_c: &mut Context| h.set(h.get() + 1))), ..Action::default() }));
        assert!(!ctx.actions_register(Action::default()));
        assert!(ctx.actions_invoke("save"));
        assert_eq!(hits.get(), 1);
        ctx.actions_set_enabled("save", false);
        assert!(!ctx.actions_invoke("save"), "a disabled action does not run");
        ctx.actions_set_enabled("save", true);
        assert_eq!(ctx.actions_count(), 1);
        assert_eq!(ctx.actions_at(0).map(|a| a.id), Some("save".to_owned()));
        let h2 = hits.clone();
        assert!(ctx.register_shortcut(parse_shortcut("Ctrl+K"), "Palette thing", Rc::new(move |_c: &mut Context| h2.set(h2.get() + 10))));
        assert!(!ctx.register_shortcut(KeyChord::default(), "bad", Rc::new(|_c: &mut Context| {})));
        assert_eq!(ctx.command_palette_count(), 1, "the chord is listed in the palette");
        assert_eq!(ctx.chord_shortcut_count(), 1);

        let mut console = Console::new();
        for i in 0..5 { console.add_log(if i % 2 == 0 { LogLevel::Info } else { LogLevel::Error }, &format!("line {i}")); }
        console.add_log_text(LogLevel::Warn, &"x".repeat(Console::MAX_LINE_BYTES + 10));
        let mut repl = Repl::new();
        repl.set_completions(&["help", "hello", "quit"]);
        repl.set_completions(&["help".to_owned(), String::new(), "quit".to_owned()]);
        assert_eq!(repl.completions.len(), 2, "empty words are skipped");
        repl.add_output("ready");
        let mut tb_grid = false;
        let mut hex = HexEditor::default();
        let mut mem = [0u8; 64];
        let grid = Grid(vec![("c".into(), "10".into()), ("b".into(), "9".into()), ("a".into(), "100".into())]);
        let mut sel = -1;
        let mut dropped = Vec::new();
        ctx.notify_files_dropped(&["C:/x.txt", "", "C:/y.png"]);
        assert!(ctx.has_pending_drop());
        let frame = |ctx: &mut Context, console: &mut Console, repl: &mut Repl, tb_grid: &mut bool, hex: &mut HexEditor, mem: &mut [u8], sel: &mut i32,
                     dropped: &mut Vec<String>, keys: bool| {
            if keys {
                ctx.feed_event(Event::make_key(Key::LeftControl, true, ModFlags::CTRL));
                ctx.feed_event(Event::make_key(Key::S, true, ModFlags::CTRL));
                ctx.feed_event(Event::make_key(Key::K, true, ModFlags::CTRL));
            }
            ctx.new_frame();
            ctx.actions_process_shortcuts();
            ctx.dispatch_shortcuts();
            ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
            ctx.set_next_window_size(Vec2::new(1100.0, 880.0));
            ctx.begin("objects");
            console.draw_contents(ctx);
            repl.draw(ctx, "repl", Vec2::new(0.0, 120.0), &mut |r: &mut Repl, _c: &mut Context, line: &str| r.add_output(&format!("ran {line}")));
            let mut tb = Toolbar::new("tb");
            tb.button("New", |_c: &mut Context| {});
            tb.toggle("Grid", tb_grid);
            tb.sep();
            tb.text("Zoom 100%");
            assert_eq!(tb.item_count(), 4);
            tb.render(ctx);
            hex.draw_contents(ctx, mem, 0x1000);
            ctx.data_grid_model("grid", &[DataGridColumn::new("Name", 0.0), DataGridColumn::new("Size", 80.0)], &grid, Vec2::new(0.0, 120.0), Some(sel));
            ctx.rich_text_tagged("<b>bold</b> <c=FF0000>red</c> <code>x</code> <u>under</u> <unknown>");
            let _ = ctx.drop_zone_files_with("Drop files", dropped, Vec2::new(200.0, 60.0));
            ctx.end();
            ctx.render();
        };
        for f in 0..3 { frame(&mut ctx, &mut console, &mut repl, &mut tb_grid, &mut hex, &mut mem, &mut sel, &mut dropped, f == 1); }
        assert_eq!(hits.get(), 12, "Ctrl+S ran the action and Ctrl+K the chord");
        assert_eq!(console.line_count(), 6);
        assert_eq!(console.lines.back().map(|l| l.1.len()), Some(Console::MAX_LINE_BYTES), "lines are cut at 4 KiB");
        assert_eq!(console.filtered.len(), 6);
        assert!(repl.output_count() >= 1);

        // The model grid: a sortable table starts sorted on its first column.
        let grid_state = |ctx: &mut Context| ctx.ports().model_grids.values().next().cloned().expect("grid state");
        let st = grid_state(&mut ctx);
        assert_eq!(st.last_count, 3);
        if st.sort_col == 0 { assert_eq!(st.index, vec![2, 1, 0], "by name"); } else { assert_eq!(st.index, vec![0, 1, 2]); }
        // A numeric column sorts as numbers, not as text ("10" < "100" < "9").
        ctx.ports().model_grids.values_mut().for_each(|g| {
            g.sort_col = 1;
            g.sort_asc = true;
        });
        frame(&mut ctx, &mut console, &mut repl, &mut tb_grid, &mut hex, &mut mem, &mut sel, &mut dropped, false);
        assert_eq!(grid_state(&mut ctx).index, vec![1, 0, 2]);
        ctx.ports().model_grids.values_mut().for_each(|g| g.filter = "a".into());
        frame(&mut ctx, &mut console, &mut repl, &mut tb_grid, &mut hex, &mut mem, &mut sel, &mut dropped, false);
        assert_eq!(grid_state(&mut ctx).index, vec![2], "the filter matches any column");

        assert_eq!(ctx.calc_rich_text_size("<b>ab</b>"), ctx.calc_text_size_with("ab", false, -1.0));
        assert_eq!(ctx.calc_rich_text_size("a<b"), ctx.calc_text_size_with("a<b", false, -1.0), "an unclosed tag is text");

        // The in-app file dialog stays open (Err(None)) until the user answers.
        for _ in 0..2 {
            ctx.new_frame();
            assert_eq!(ctx.get_open_file_name_with("*.*"), Err(DialogResult::None));
            ctx.render();
        }
        assert!(ctx.ports().open_dialog.shown && !ctx.ports().open_dialog.cwd.is_empty());

        ctx.clear_shortcuts();
        assert_eq!(ctx.chord_shortcut_count(), 0);
        assert_eq!(ctx.command_palette_count(), 0, "clearing the chords removes their palette entries");

        assert!(ctx.thread_async(|| {}));
        assert!(ctx.thread_pool_running());
        let fut = ctx.thread_async_future(|| 6 * 7);
        assert_eq!(fut.wait().ok(), Some(42));
        ctx.thread_pool_shutdown();
        assert!(!ctx.thread_pool_running());
    }
}
