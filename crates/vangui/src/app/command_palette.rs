//! Command palette (port of `src/app/vg_command_palette.vg` and
//! `include/vangui/app/vg_command_palette.h`): a searchable command launcher
//! built on a real window and `input_text()`. Commands live in the context,
//! so several contexts have independent palettes. Fuzzy subsequence
//! matching, recent-command ranking, keyboard navigation and Ctrl+Shift+P by
//! default.
//!
//! C++ → Rust: `VgCommandFn = std::function<void()>` → [`CommandFn`], which
//! receives the context.

use std::rc::Rc;

use crate::core::context::Context;
use crate::core::flags::{SelectableFlags, WindowFlags};
use crate::core::input_types::{Key, ModFlags};
use crate::core::style_types::StyleColor;
use crate::core::types::{Id, Vec2};
use crate::Cond;

/// A palette command (`VgCommandFn`).
pub type CommandFn = Rc<dyn Fn(&mut Context)>;

/// A registered command (`VgCommandEntry`).
#[derive(Clone)]
pub(crate) struct CommandEntry {
    pub id: String,
    pub label: String,
    pub category: String,
    pub shortcut: String,
    /// Extra search terms (register_command).
    pub keywords: String,
    pub func: Option<CommandFn>,
    pub enabled: bool,
}

/// Palette state (`VgPaletteState`).
#[derive(Clone)]
pub(crate) struct PaletteState {
    pub commands: Vec<CommandEntry>,
    /// Command ids, most recent first.
    pub recent: Vec<String>,
    pub open: bool,
    pub focus_pending: bool,
    pub hotkey_enabled: bool,
    pub hotkey_mods: ModFlags,
    pub hotkey: Key,
    pub query: String,
    pub selected: i32,
    pub scroll: i32,
}

impl Default for PaletteState {
    fn default() -> Self {
        PaletteState {
            commands: Vec::new(),
            recent: Vec::new(),
            open: false,
            focus_pending: false,
            hotkey_enabled: true,
            hotkey_mods: ModFlags::CTRL | ModFlags::SHIFT,
            hotkey: Key::P,
            query: String::new(),
            selected: 0,
            scroll: 0,
        }
    }
}

const PALETTE_MAX_WIDTH: f32 = 620.0;
const PALETTE_MAX_HEIGHT: f32 = 460.0;
const PALETTE_MAX_RECENT: usize = 8;

fn lower_char(c: u8) -> u8 { c.to_ascii_lowercase() }

/// Fuzzy subsequence score; -1 when `needle` is not a subsequence of `text`.
pub(crate) fn fuzzy_score(text: &str, needle: &str) -> i32 {
    if needle.is_empty() { return 0; }
    let (t, n) = (text.as_bytes(), needle.as_bytes());
    let mut score = 0i32;
    let mut ti = 0usize;
    let mut streak = 0i32;
    for &nb in n {
        let nc = lower_char(nb);
        if nc == b' ' { continue; }
        let mut found = false;
        while ti < t.len() {
            let tc = lower_char(t[ti]);
            let word_start = ti == 0 || matches!(t[ti - 1], b' ' | b'_' | b'-' | b'/');
            ti += 1;
            if tc == nc {
                found = true;
                score += 10;
                if word_start { score += 18; }
                score += streak * 5;
                streak += 1;
                break;
            }
            streak = 0;
        }
        if !found { return -1; }
    }
    score -= (t.len().min(40) as i32) / 4;
    score
}

fn build_category_label(cmd: &CommandEntry) -> String {
    if cmd.category.is_empty() { cmd.label.clone() } else { format!("{}   {}", cmd.label, cmd.category) }
}

impl Context {
    pub(crate) fn palette(&mut self) -> &mut PaletteState { self.enh().modules.get::<PaletteState>("palette") }
    fn palette_if_any(&self) -> Option<&PaletteState> { self.enhancements.as_deref()?.modules.try_get::<PaletteState>("palette") }

    /// Runs a command by id, closing the palette first (the callback may
    /// register new commands).
    fn run_command_by_id(&mut self, id: &str) -> bool {
        let st = self.palette();
        let Some(cmd) = st.commands.iter().find(|c| c.id == id).cloned() else {
            st.open = false;
            return false;
        };
        let Some(func) = cmd.func.filter(|_| cmd.enabled) else {
            st.open = false;
            return false;
        };
        st.open = false;
        st.query.clear();
        st.selected = 0;
        st.scroll = 0;
        st.recent.retain(|r| r != id);
        st.recent.insert(0, id.to_owned());
        st.recent.truncate(PALETTE_MAX_RECENT);
        self.focus_id = Id::NONE;
        func(self);
        true
    }

    /// Registers (or replaces, by id) a command shown by [`command_palette_draw`](Self::command_palette_draw).
    ///
    /// Uses `category = ""`, `shortcut = ""`; [`command_palette_register_with`](Self::command_palette_register_with) takes every argument.
    pub fn command_palette_register(&mut self, id: &str, label: &str, func: CommandFn) { self.command_palette_register_with(id, label, func, "", "") }
    /// [`command_palette_register`](Self::command_palette_register) with every argument.
    ///
    /// Registers (or replaces, by id) a command shown by [`command_palette_draw`](Self::command_palette_draw).
    pub fn command_palette_register_with(&mut self, id: &str, label: &str, func: CommandFn, category: &str, shortcut: &str) {
        if id.is_empty() { return; }
        let st = self.palette();
        if let Some(c) = st.commands.iter_mut().find(|c| c.id == id) {
            c.label = label.to_owned();
            c.category = category.to_owned();
            c.shortcut = shortcut.to_owned();
            c.func = Some(func);
            c.enabled = true;
            return;
        }
        st.commands.push(CommandEntry {
            id: id.to_owned(),
            label: label.to_owned(),
            category: category.to_owned(),
            shortcut: shortcut.to_owned(),
            keywords: String::new(),
            func: Some(func),
            enabled: true,
        });
    }

    pub fn command_palette_unregister(&mut self, id: &str) {
        let st = self.palette();
        st.commands.retain(|c| c.id != id);
        st.recent.retain(|r| r != id);
    }

    pub fn command_palette_clear(&mut self) {
        let st = self.palette();
        st.commands.clear();
        st.recent.clear();
        st.query.clear();
        st.selected = 0;
        st.scroll = 0;
    }

    pub fn command_palette_count(&self) -> i32 { self.palette_if_any().map_or(0, |s| s.commands.len() as i32) }

    /// `command_palette_open` with the default arguments.
    ///
    /// Uses `initial_query = ""`; [`command_palette_open_with`](Self::command_palette_open_with) takes every argument.
    pub fn command_palette_open(&mut self) { self.command_palette_open_with("") }
    /// [`command_palette_open`](Self::command_palette_open) with every argument.
    pub fn command_palette_open_with(&mut self, initial_query: &str) {
        let st = self.palette();
        st.open = true;
        st.query = initial_query.to_owned();
        st.selected = 0;
        st.scroll = 0;
        st.focus_pending = true;
    }

    pub fn command_palette_close(&mut self) {
        let st = self.palette();
        if !st.open { return; }
        st.open = false;
        st.query.clear();
        self.focus_id = Id::NONE;
    }

    pub fn command_palette_toggle(&mut self) {
        if self.command_palette_is_open() { self.command_palette_close(); } else { self.command_palette_open(); }
    }

    pub fn command_palette_is_open(&self) -> bool { self.palette_if_any().is_some_and(|s| s.open) }

    /// Ctrl+Shift+P by default; `Key::None` disables it.
    pub fn command_palette_set_hotkey(&mut self, mods: ModFlags, key: Key) {
        let st = self.palette();
        st.hotkey_mods = mods;
        st.hotkey = key;
        st.hotkey_enabled = key != Key::None;
    }

    pub fn command_palette_set_hotkey_enabled(&mut self, enabled: bool) { self.palette().hotkey_enabled = enabled; }

    /// Draws the palette (and handles its hotkey) when open. Call once per
    /// frame. True when a command was executed this frame.
    pub fn command_palette_draw(&mut self) -> bool {
        {
            let (enabled, open, hotkey, mods) = {
                let st = self.palette();
                (st.hotkey_enabled, st.open, st.hotkey, st.hotkey_mods)
            };
            if enabled && !open && hotkey != Key::None && self.input.mod_flags == mods && self.input.is_key_pressed(hotkey) {
                self.command_palette_open();
            }
        }
        if !self.palette().open { return false; }

        let (fs, fp) = (self.style.font_size, self.style.frame_padding);
        let row_h = fs + fp.y * 2.0;
        let width = PALETTE_MAX_WIDTH.min((self.display_size.x - 48.0).max(240.0));
        let height = PALETTE_MAX_HEIGHT.min((self.display_size.y - 96.0).max(180.0));

        // ---- Filter ----
        struct Hit {
            index: usize,
            score: i32,
        }
        let mut hits: Vec<Hit> = {
            let st = self.palette();
            let mut hits = Vec::with_capacity(st.commands.len());
            for (i, c) in st.commands.iter().enumerate() {
                if !c.enabled { continue; }
                let mut score = 0;
                if !st.query.is_empty() {
                    score = fuzzy_score(&c.label, &st.query);
                    if score < 0 { score = fuzzy_score(&c.category, &st.query); }
                    if score < 0 { score = fuzzy_score(&c.keywords, &st.query); }
                    if score < 0 { score = fuzzy_score(&c.id, &st.query); }
                    if score < 0 { continue; }
                }
                if let Some(r) = st.recent.iter().position(|r| *r == c.id) { score += 60 - 6 * r as i32; }
                hits.push(Hit { index: i, score });
            }
            let cmds = &st.commands;
            hits.sort_by(|a, b| {
                if a.score != b.score { return b.score.cmp(&a.score); }
                cmds[a.index].label.cmp(&cmds[b.index].label)
            });
            hits
        };
        const MAX_HITS: usize = 128;
        hits.truncate(MAX_HITS);
        let n_hits = hits.len() as i32;
        {
            let st = self.palette();
            st.selected = if hits.is_empty() { 0 } else { st.selected.clamp(0, n_hits - 1) };
        }

        // ---- Keyboard ----
        if !hits.is_empty() {
            let (down, up, pd, pu) = (
                self.is_key_pressed_repeat(Key::DownArrow),
                self.is_key_pressed_repeat(Key::UpArrow),
                self.is_key_pressed(Key::PageDown),
                self.is_key_pressed(Key::PageUp),
            );
            let st = self.palette();
            if down { st.selected = (st.selected + 1) % n_hits; }
            if up { st.selected = if st.selected <= 0 { n_hits - 1 } else { st.selected - 1 }; }
            if pd { st.selected = (st.selected + 5).min(n_hits - 1); }
            if pu { st.selected = (st.selected - 5).max(0); }
        }
        let escape = self.is_key_pressed(Key::Escape);
        let enter = self.is_key_pressed(Key::Enter) || self.is_key_pressed(Key::KpEnter);

        // ---- Layout ----
        let rows_top = 12.0f32;
        let list_h = (height - 76.0).max(row_h);
        let visible_rows = (((list_h - rows_top) / row_h) as i32).max(1);
        {
            let st = self.palette();
            if st.selected < st.scroll { st.scroll = st.selected; }
            if st.selected >= st.scroll + visible_rows { st.scroll = st.selected - visible_rows + 1; }
            st.scroll = st.scroll.min((n_hits - visible_rows).max(0)).max(0);
        }

        let ds = self.display_size;
        self.set_next_window_pos_with(Vec2::new(ds.x * 0.5, 56.0), Cond::Always, Vec2::new(0.5, 0.0));
        self.set_next_window_size(Vec2::new(width, height));
        let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_MOVE | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_SCROLLBAR | WindowFlags::NO_NAV_INPUTS;
        let mut ran = false;
        if self.begin_with("Command Palette###vg_command_palette", None, flags) {
            self.set_next_item_width(-1.0);
            let mut query = std::mem::take(&mut self.palette().query);
            let _ = self.input_text("##query", &mut query);
            self.palette().query = query;
            let query_id = self.get_item_id();
            if self.palette().focus_pending {
                self.focus_id = query_id;
                self.palette().focus_pending = false;
            }
            let total = self.command_palette_count();
            self.text_disabled(format!("{n_hits} of {total} commands"));
            self.separator();

            let full_w = self.get_content_region_avail().x.max(40.0);
            let (scroll, selected) = {
                let st = self.palette();
                (st.scroll, st.selected)
            };
            for row in 0..visible_rows {
                let hit_index = scroll + row;
                if hit_index >= n_hits { break; }
                let cmd = self.palette().commands[hits[hit_index as usize].index].clone();
                let is_selected = hit_index == selected;
                let label = format!("{}###{}", build_category_label(&cmd), cmd.id);
                let clicked = self.selectable_with(&label, is_selected, SelectableFlags::NONE, Vec2::new(full_w, row_h));
                if self.is_item_hovered() && !is_selected { self.palette().selected = hit_index; }
                let (imin, imax) = (self.get_item_rect_min(), self.get_item_rect_max());
                if let Some(win) = self.current_window_for_items() {
                    if !cmd.shortcut.is_empty() {
                        let sw = self.calc_text_size(&cmd.shortcut).x;
                        let c = self.style_color(StyleColor::TextDisabled, 1.0);
                        self.dl_text(crate::DrawTarget::Window(win), Vec2::new(imax.x - sw - 6.0, imin.y + fp.y), c, cmd.shortcut.as_bytes(), 0.0);
                    }
                }
                if clicked {
                    ran = self.run_command_by_id(&cmd.id);
                    break;
                }
            }
            if hits.is_empty() { self.text_disabled("No matching commands"); }
        }
        self.end();

        if !self.palette().open { return ran; }
        if escape {
            self.command_palette_close();
            return ran;
        }
        if enter && !hits.is_empty() {
            let sel = self.palette().selected as usize;
            let id = self.palette().commands[hits[sel].index].id.clone();
            return self.run_command_by_id(&id);
        }
        ran
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use std::cell::Cell;

    #[test]
    fn fuzzy_scores() {
        assert_eq!(fuzzy_score("Open File", ""), 0);
        assert!(fuzzy_score("Open File", "of") > 0);
        assert_eq!(fuzzy_score("Open File", "xyz"), -1);
        assert!(fuzzy_score("Open File", "file") > fuzzy_score("Profile", "file"), "word starts rank higher");
    }

    #[test]
    fn hotkey_filter_and_enter_runs_a_command() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(1000.0, 700.0));
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        ctx.command_palette_register_with("file.open", "Open File", Rc::new(move |_c: &mut Context| h.set(h.get() + 1)), "File", "Ctrl+O");
        ctx.command_palette_register_with("file.save", "Save File", Rc::new(|_c: &mut Context| {}), "File", "Ctrl+S");
        assert_eq!(ctx.command_palette_count(), 2);
        ctx.feed_event(Event::make_key(Key::P, true, ModFlags::CTRL | ModFlags::SHIFT));
        ctx.new_frame();
        assert!(!ctx.command_palette_draw());
        ctx.render();
        assert!(ctx.command_palette_is_open());
        ctx.feed_event(Event::make_key(Key::P, false, ModFlags::CTRL | ModFlags::SHIFT));
        for ch in "open".chars() { ctx.add_input_character(ch as u32); }
        ctx.new_frame();
        let _ = ctx.command_palette_draw();
        ctx.render();
        assert_eq!(ctx.palette().query, "open");
        ctx.feed_event(Event::make_key(Key::Enter, true, ModFlags::NONE));
        ctx.new_frame();
        assert!(ctx.command_palette_draw());
        ctx.render();
        assert_eq!(hits.get(), 1);
        assert!(!ctx.command_palette_is_open());
        assert_eq!(ctx.palette().recent, vec!["file.open".to_string()]);
    }
}
