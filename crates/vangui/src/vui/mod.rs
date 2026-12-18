//! Declarative UI (port of `src/vui/vg_vui.vg` and `include/vangui/vui/vg_vui.h`;
//! the 1.x `.vui` documents are in [`doc`]).
//!
//! A deliberately small line-based language:
//!
//! ```text
//! window "Tools" {
//!   text "Hello"
//!   separator
//!   spacing 8
//!   button "Save" -> save
//!   checkbox "Auto-save" -> auto
//!   slider "Volume" 0 100 -> volume
//!   input "Name" -> name
//!   list "Mode" "One" "Two" "Three" -> mode
//!   columns 2
//!   text "left"
//!   next
//!   text "right"
//!   modal "Confirm" -> confirm {
//!     text "Are you sure?"
//!     button "Close" -> close
//!   }
//! }
//! ```
//!
//! Values persist per id; callbacks and application-state bindings are
//! registered from code. `include "name"` expands a source registered with
//! [`Context::vui_define`]; no file-system access is performed.
//!
//! C++ → Rust: `VgVuiAction` (`std::function<void()>`) → [`VuiAction`],
//! which receives the context; a bound `bool*` / `f32*` / `i32*` /
//! `std::string*` → a shared `Rc<Cell<_>>` / `Rc<RefCell<String>>` the
//! application keeps a clone of (`None` removes the binding, as nullptr did).

pub mod doc;

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

pub use doc::{load_vui, load_vui_from_memory, VuiContext, VuiDoc};

use crate::core::context::Context;
use crate::core::math::maxf;
use crate::core::number_format::strtof;
use crate::core::types::Vec2;

/// An action bound with [`Context::vui_register`] (`VgVuiAction`).
pub type VuiAction = Rc<dyn Fn(&mut Context)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VuiKind {
    Text,
    Separator,
    Spacing,
    Button,
    Checkbox,
    Slider,
    Input,
    List,
    Columns,
    NextColumn,
    Modal,
}

#[derive(Clone, Debug)]
struct VuiNode {
    kind: VuiKind,
    text: String,
    action: String,
    spacing: f32,
    min_value: f32,
    max_value: f32,
    count: i32,
    options: Vec<String>,
    children: Vec<VuiNode>,
}

impl Default for VuiNode {
    fn default() -> Self {
        VuiNode { kind: VuiKind::Text, text: String::new(), action: String::new(), spacing: 8.0, min_value: 0.0, max_value: 1.0, count: 0, options: Vec::new(), children: Vec::new() }
    }
}

#[derive(Clone, Debug, Default)]
struct VuiWindow {
    title: String,
    nodes: Vec<VuiNode>,
}

/// Per-context state of the vui language (`VgVuiState`).
#[derive(Default)]
pub(crate) struct VuiState {
    windows: Vec<VuiWindow>,
    /// Bumped by every load / clear, so a draw does not put back a stale tree.
    windows_gen: u64,
    actions: HashMap<String, VuiAction>,
    bools: HashMap<String, bool>,
    floats: HashMap<String, f32>,
    ints: HashMap<String, i32>,
    strings: HashMap<String, String>,
    bound_bools: HashMap<String, Rc<Cell<bool>>>,
    bound_floats: HashMap<String, Rc<Cell<f32>>>,
    bound_ints: HashMap<String, Rc<Cell<i32>>>,
    bound_strings: HashMap<String, Rc<RefCell<String>>>,
    includes: HashMap<String, String>,
    modal_titles: HashMap<String, String>,
    pending_modal: String,
    pending_close: String,
    error: String,
}

fn trim_line(s: &str) -> &str { s.trim_matches(|c| c == ' ' || c == '\t' || c == '\r') }

/// `std::isspace` in the C locale.
fn is_c_space(c: u8) -> bool { matches!(c, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') }

fn keyword(line: &str, word: &str) -> bool {
    if !line.starts_with(word) { return false; }
    if line.len() == word.len() { return true; }
    let c = line.as_bytes()[word.len()];
    is_c_space(c) || c == b'{'
}

fn quoted_args(line: &str, mut offset: usize) -> Vec<String> {
    let mut args = Vec::new();
    while offset < line.len() {
        let Some(first) = line[offset..].find('"').map(|f| f + offset) else { break };
        let Some(second) = line[first + 1..].find('"').map(|f| f + first + 1) else { break };
        args.push(line[first + 1..second].to_owned());
        offset = second + 1;
    }
    args
}

fn quoted_arg(line: &str, offset: usize) -> Option<String> { quoted_args(line, offset).into_iter().next() }

fn parse_error(error: &mut String, line: i32, message: &str) -> bool {
    *error = format!("line {line}: {message}");
    false
}

/// The two numbers after the quoted label (`strtof`).
fn parse_slider_range(line: &str) -> Option<(f32, f32)> {
    let first = line.find('"')?;
    let second = line[first + 1..].find('"')? + first + 1;
    let b = line.as_bytes();
    let mut p = second + 1;
    let mut next = || -> Option<f32> {
        while p < b.len() && (b[p] == b' ' || b[p] == b'\t') { p += 1; }
        if p >= b.len() { return None; }
        let (v, n) = strtof(&line[p..])?;
        p += n;
        Some(v)
    };
    let lo = next()?;
    let mut hi = next()?;
    if hi.partial_cmp(&lo) != Some(Ordering::Greater) { hi = lo + 1.0; }
    Some((lo, hi))
}

/// `strtol(.., 10)` with MSVC's 32-bit `long` (out-of-range values saturate).
fn parse_i32_after(line: &str, offset: usize) -> Option<i32> {
    if offset >= line.len() { return None; }
    let b = &line.as_bytes()[offset..];
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) { i += 1; }
    let neg = b.get(i) == Some(&b'-');
    if matches!(b.get(i), Some(b'+' | b'-')) { i += 1; }
    let start = i;
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = (v * 10 + (b[i] - b'0') as i64).min(1 << 40);
        i += 1;
    }
    if i == start { return None; }
    let v = if neg { -v } else { v };
    Some(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

fn parse_f32_after(line: &str, offset: usize, fallback: f32) -> f32 {
    if offset >= line.len() { return fallback; }
    strtof(&line[offset..]).map_or(fallback, |(v, _)| v)
}

fn expand_includes(source: &str, defines: &HashMap<String, String>, stack: &mut Vec<String>, out: &mut String, error: &mut String) -> bool {
    for raw in source.split('\n') {
        let line = trim_line(raw);
        if !keyword(line, "include") {
            out.push_str(raw);
            out.push('\n');
            continue;
        }
        let Some(name) = quoted_arg(line, 7) else {
            *error = "include needs a quoted name".into();
            return false;
        };
        if stack.contains(&name) {
            *error = format!("include cycle: {name}");
            return false;
        }
        let Some(body) = defines.get(&name) else {
            *error = format!("unknown include '{name}'");
            return false;
        };
        if stack.len() >= 16 {
            *error = "include depth exceeded".into();
            return false;
        }
        stack.push(name);
        if !expand_includes(body, defines, stack, out, error) { return false; }
        stack.pop();
    }
    true
}

fn strip_trailing_brace(text: &mut String) {
    while let Some(&c) = text.as_bytes().last() {
        if c == b'{' || is_c_space(c) { text.pop(); } else { break; }
    }
}

fn parse_body(lines: &[&str], index: &mut usize, nodes: &mut Vec<VuiNode>, modal_titles: &mut HashMap<String, String>, error: &mut String, depth: i32) -> bool {
    if depth > 8 { return parse_error(error, *index as i32 + 1, "blocks nested too deeply"); }
    while *index < lines.len() {
        let ln = *index as i32 + 1;
        let mut line = trim_line(lines[*index]);
        if line.is_empty() || line.starts_with('#') {
            *index += 1;
            continue;
        }
        if line == "}" {
            *index += 1;
            return true;
        }
        if keyword(line, "window") { return parse_error(error, ln, "nested window"); }

        let mut node = VuiNode::default();
        if let Some(arrow) = line.find("->") {
            let mut action = trim_line(&line[arrow + 2..]).to_owned();
            strip_trailing_brace(&mut action);
            node.action = action;
            line = trim_line(&line[..arrow]);
        }

        if keyword(line, "modal") {
            let Some(title) = quoted_arg(line, 5) else { return parse_error(error, ln, "modal needs a quoted title") };
            node.text = title;
            if node.action.is_empty() { return parse_error(error, ln, "modal needs -> id"); }
            if !trim_line(lines[*index]).ends_with('{') { return parse_error(error, ln, "modal needs a '{' block"); }
            node.kind = VuiKind::Modal;
            modal_titles.insert(node.action.clone(), node.text.clone());
            nodes.push(node);
            *index += 1;
            let last = nodes.last_mut().expect("just pushed");
            if !parse_body(lines, index, &mut last.children, modal_titles, error, depth + 1) { return false; }
            continue; // parse_body stopped after the '}' line
        }

        if line == "separator" {
            node.kind = VuiKind::Separator;
        } else if keyword(line, "spacing") {
            node.kind = VuiKind::Spacing;
            node.spacing = maxf(0.0, parse_f32_after(line, 7, 8.0));
        } else if keyword(line, "text") {
            node.kind = VuiKind::Text;
            let Some(t) = quoted_arg(line, 4) else { return parse_error(error, ln, "text needs a quoted string") };
            node.text = t;
        } else if keyword(line, "button") {
            node.kind = VuiKind::Button;
            let Some(t) = quoted_arg(line, 6) else { return parse_error(error, ln, "button needs a quoted label") };
            node.text = t;
            if node.action.is_empty() { return parse_error(error, ln, "button needs -> action"); }
        } else if keyword(line, "checkbox") {
            node.kind = VuiKind::Checkbox;
            let Some(t) = quoted_arg(line, 8) else { return parse_error(error, ln, "checkbox needs a quoted label") };
            node.text = t;
            if node.action.is_empty() { return parse_error(error, ln, "checkbox needs -> id"); }
        } else if keyword(line, "slider") {
            node.kind = VuiKind::Slider;
            let Some(t) = quoted_arg(line, 6) else { return parse_error(error, ln, "slider needs a quoted label") };
            node.text = t;
            let Some((lo, hi)) = parse_slider_range(line) else { return parse_error(error, ln, "slider needs min and max numbers") };
            node.min_value = lo;
            node.max_value = hi;
            if node.action.is_empty() { return parse_error(error, ln, "slider needs -> id"); }
        } else if keyword(line, "input") {
            node.kind = VuiKind::Input;
            let Some(t) = quoted_arg(line, 5) else { return parse_error(error, ln, "input needs a quoted label") };
            node.text = t;
            if node.action.is_empty() { return parse_error(error, ln, "input needs -> id"); }
        } else if keyword(line, "list") {
            node.kind = VuiKind::List;
            let mut args = quoted_args(line, 4);
            if args.len() < 2 { return parse_error(error, ln, "list needs a label and options"); }
            if node.action.is_empty() { return parse_error(error, ln, "list needs -> id"); }
            node.text = args.remove(0);
            node.options = args;
        } else if keyword(line, "columns") {
            node.kind = VuiKind::Columns;
            match parse_i32_after(line, 7) {
                Some(n) if (2..=16).contains(&n) => node.count = n,
                _ => return parse_error(error, ln, "columns needs a count between 2 and 16"),
            }
        } else if line == "next" {
            node.kind = VuiKind::NextColumn;
        } else {
            return parse_error(error, ln, "unknown statement");
        }
        nodes.push(node);
        *index += 1;
    }
    parse_error(error, lines.len() as i32, "missing '}'")
}

impl Context {
    pub(crate) fn vui(&mut self) -> &mut VuiState { self.enh().modules.get::<VuiState>("vui") }
    fn vui_if_any(&self) -> Option<&VuiState> { self.enhancements.as_deref()?.modules.try_get::<VuiState>("vui") }

    /// Binds an action id used by `button "Label" -> id` and friends.
    pub fn vui_register(&mut self, id: &str, action: VuiAction) { self.vui().actions.insert(id.to_owned(), action); }

    /// Binds a value id to application state (`None` removes the binding).
    /// Without a binding the value is stored in the vui state and is still
    /// readable through `vui_get_*`.
    pub fn vui_bind_bool(&mut self, id: &str, value: Option<Rc<Cell<bool>>>) { bind_value(&mut self.vui().bound_bools, id, value); }
    pub fn vui_bind_float(&mut self, id: &str, value: Option<Rc<Cell<f32>>>) { bind_value(&mut self.vui().bound_floats, id, value); }
    pub fn vui_bind_int(&mut self, id: &str, value: Option<Rc<Cell<i32>>>) { bind_value(&mut self.vui().bound_ints, id, value); }
    pub fn vui_bind_string(&mut self, id: &str, value: Option<Rc<RefCell<String>>>) { bind_value(&mut self.vui().bound_strings, id, value); }

    /// Named source used by `include "name"`; evaluated recursively with a
    /// depth and cycle check. Sources are kept until vui_clear().
    pub fn vui_define(&mut self, name: &str, source: &str) { self.vui().includes.insert(name.to_owned(), source.to_owned()); }

    /// Opens the modal whose `-> id` is given.
    pub fn vui_open(&mut self, id: &str) {
        let st = self.vui();
        if let Some(t) = st.modal_titles.get(id) { st.pending_modal = t.clone(); }
    }

    /// Closes the modal with that id, or every popup when `id` is empty.
    ///
    /// Uses `id = ""`; [`vui_close_with`](Self::vui_close_with) takes every argument.
    pub fn vui_close(&mut self) { self.vui_close_with("") }
    /// [`vui_close`](Self::vui_close) with every argument.
    ///
    /// Closes the modal with that id, or every popup when `id` is empty.
    pub fn vui_close_with(&mut self, id: &str) {
        let st = self.vui();
        if id.is_empty() {
            st.pending_close = "*".into();
            return;
        }
        if let Some(t) = st.modal_titles.get(id) { st.pending_close = t.clone(); }
    }

    /// Reads the current value, whether bound or vui-owned.
    ///
    /// Uses `fallback = false`; [`vui_get_bool_with`](Self::vui_get_bool_with) takes every argument.
    pub fn vui_get_bool(&self, id: &str) -> bool { self.vui_get_bool_with(id, false) }
    /// [`vui_get_bool`](Self::vui_get_bool) with every argument.
    ///
    /// Reads the current value, whether bound or vui-owned.
    pub fn vui_get_bool_with(&self, id: &str, fallback: bool) -> bool {
        let Some(st) = self.vui_if_any() else { return fallback };
        if let Some(b) = st.bound_bools.get(id) { return b.get(); }
        st.bools.get(id).copied().unwrap_or(fallback)
    }
    /// `vui_get_float` with the default arguments.
    ///
    /// Uses `fallback = 0.0`; [`vui_get_float_with`](Self::vui_get_float_with) takes every argument.
    pub fn vui_get_float(&self, id: &str) -> f32 { self.vui_get_float_with(id, 0.0) }
    /// [`vui_get_float`](Self::vui_get_float) with every argument.
    pub fn vui_get_float_with(&self, id: &str, fallback: f32) -> f32 {
        let Some(st) = self.vui_if_any() else { return fallback };
        if let Some(b) = st.bound_floats.get(id) { return b.get(); }
        st.floats.get(id).copied().unwrap_or(fallback)
    }
    /// `vui_get_int` with the default arguments.
    ///
    /// Uses `fallback = 0`; [`vui_get_int_with`](Self::vui_get_int_with) takes every argument.
    pub fn vui_get_int(&self, id: &str) -> i32 { self.vui_get_int_with(id, 0) }
    /// [`vui_get_int`](Self::vui_get_int) with every argument.
    pub fn vui_get_int_with(&self, id: &str, fallback: i32) -> i32 {
        let Some(st) = self.vui_if_any() else { return fallback };
        if let Some(b) = st.bound_ints.get(id) { return b.get(); }
        st.ints.get(id).copied().unwrap_or(fallback)
    }
    /// `vui_get_string` with the default arguments.
    ///
    /// Uses `fallback = ""`; [`vui_get_string_with`](Self::vui_get_string_with) takes every argument.
    pub fn vui_get_string(&self, id: &str) -> String { self.vui_get_string_with(id, "") }
    /// [`vui_get_string`](Self::vui_get_string) with every argument.
    pub fn vui_get_string_with(&self, id: &str, fallback: &str) -> String {
        let Some(st) = self.vui_if_any() else { return fallback.to_owned() };
        if let Some(b) = st.bound_strings.get(id) { return b.borrow().clone(); }
        st.strings.get(id).cloned().unwrap_or_else(|| fallback.to_owned())
    }

    pub fn vui_clear(&mut self) {
        let st = self.vui();
        let generation = st.windows_gen + 1;
        *st = VuiState { windows_gen: generation, ..VuiState::default() };
    }

    /// Loads the small vui language; false leaves the previous tree untouched
    /// (see [`vui_error`](Self::vui_error)).
    pub fn vui_load(&mut self, source: &str) -> bool {
        let st = self.vui();
        let mut expanded = String::new();
        let mut include_error = String::new();
        let mut stack = Vec::new();
        if !expand_includes(source, &st.includes, &mut stack, &mut expanded, &mut include_error) {
            st.error = include_error;
            return false;
        }
        let lines: Vec<&str> = expanded.split('\n').collect();
        let mut windows: Vec<VuiWindow> = Vec::new();
        let mut modal_titles = HashMap::new();
        let mut error = String::new();
        let mut index = 0usize;
        while index < lines.len() {
            let line = trim_line(lines[index]);
            if line.is_empty() || line.starts_with('#') {
                index += 1;
                continue;
            }
            let ln = index as i32 + 1;
            if !keyword(line, "window") {
                parse_error(&mut st.error, ln, "expected a window block");
                return false;
            }
            let Some(title) = quoted_arg(line, 6) else {
                parse_error(&mut st.error, ln, "window needs a quoted title");
                return false;
            };
            windows.push(VuiWindow { title, nodes: Vec::new() });
            index += 1;
            let w = windows.last_mut().expect("just pushed");
            if !parse_body(&lines, &mut index, &mut w.nodes, &mut modal_titles, &mut error, 0) {
                st.error = error;
                return false;
            }
        }
        if windows.is_empty() {
            parse_error(&mut st.error, 0, "no window block");
            return false;
        }
        st.windows = windows;
        st.windows_gen += 1;
        st.modal_titles = modal_titles;
        st.error.clear();
        true
    }

    /// "line N: message" of the last failed load, or empty.
    pub fn vui_error(&self) -> String { self.vui_if_any().map_or_else(String::new, |s| s.error.clone()) }

    /// Draws the loaded window (the first, or the one titled `id`); call once per frame.
    ///
    /// Uses `id = ""`; [`vui_draw_with`](Self::vui_draw_with) takes every argument.
    pub fn vui_draw(&mut self) { self.vui_draw_with("") }
    /// [`vui_draw`](Self::vui_draw) with every argument.
    ///
    /// Draws the loaded window (the first, or the one titled `id`); call once per frame.
    pub fn vui_draw_with(&mut self, id: &str) {
        let st = self.vui();
        if st.windows.is_empty() { return; }
        let index = if id.is_empty() {
            0
        } else {
            match st.windows.iter().position(|w| w.title == id) {
                Some(i) => i,
                None => return,
            }
        };
        // The tree is lent out for the pass: actions may load, clear or
        // re-enter, and a stale tree is never put back over a new one.
        let generation = st.windows_gen;
        let windows = std::mem::take(&mut st.windows);
        let target = &windows[index];

        let _ = self.begin(&target.title);
        let pending_close = std::mem::take(&mut self.vui().pending_close);
        if !pending_close.is_empty() {
            if pending_close == "*" {
                self.close_popups_over(0);
            } else {
                let popup = self.get_id(&pending_close);
                if let Some(i) = self.open_popup_stack.iter().position(|p| p.id == popup) { self.close_popups_over(i); }
            }
        }
        let pending_modal = std::mem::take(&mut self.vui().pending_modal);
        if !pending_modal.is_empty() { self.open_popup(&pending_modal); }
        self.vui_draw_nodes(&target.nodes);
        self.end();

        let st = self.vui();
        if st.windows_gen == generation && st.windows.is_empty() { st.windows = windows; }
    }

    fn vui_draw_nodes(&mut self, nodes: &[VuiNode]) {
        for node in nodes {
            match node.kind {
                VuiKind::Text => self.text_unformatted(&node.text),
                VuiKind::Separator => self.separator(),
                VuiKind::Spacing => self.dummy(Vec2::new(0.0, node.spacing)),
                VuiKind::Button => {
                    if self.button(&node.text) {
                        match self.vui().actions.get(&node.action).cloned() {
                            Some(action) => action(self),
                            None if node.action == "close" => self.close_current_popup(),
                            None => {}
                        }
                    }
                }
                VuiKind::Checkbox => {
                    let bound = self.vui().bound_bools.get(&node.action).cloned();
                    let mut v = match &bound {
                        Some(b) => b.get(),
                        None => *self.vui().bools.entry(node.action.clone()).or_insert(false),
                    };
                    let _ = self.checkbox(&node.text, &mut v);
                    match bound {
                        Some(b) => b.set(v),
                        None => { self.vui().bools.insert(node.action.clone(), v); }
                    }
                }
                VuiKind::Slider => {
                    let bound = self.vui().bound_floats.get(&node.action).cloned();
                    let mut v = match &bound {
                        Some(b) => b.get(),
                        None => *self.vui().floats.entry(node.action.clone()).or_insert(0.0),
                    };
                    let _ = self.slider_float(&node.text, &mut v, node.min_value, node.max_value);
                    match bound {
                        Some(b) => b.set(v),
                        None => { self.vui().floats.insert(node.action.clone(), v); }
                    }
                }
                VuiKind::Input => {
                    let bound = self.vui().bound_strings.get(&node.action).cloned();
                    let mut v = match &bound {
                        Some(b) => b.borrow().clone(),
                        None => self.vui().strings.entry(node.action.clone()).or_default().clone(),
                    };
                    let _ = self.input_text(&node.text, &mut v);
                    match bound {
                        Some(b) => *b.borrow_mut() = v,
                        None => { self.vui().strings.insert(node.action.clone(), v); }
                    }
                }
                VuiKind::List => {
                    let bound = self.vui().bound_ints.get(&node.action).cloned();
                    let mut v = match &bound {
                        Some(b) => b.get(),
                        None => *self.vui().ints.entry(node.action.clone()).or_insert(0),
                    };
                    let items: Vec<&str> = node.options.iter().map(String::as_str).collect();
                    let _ = self.combo(&node.text, &mut v, &items);
                    match bound {
                        Some(b) => b.set(v),
                        None => { self.vui().ints.insert(node.action.clone(), v); }
                    }
                }
                VuiKind::Columns => self.columns_with(node.count, None, false),
                VuiKind::NextColumn => self.next_column(),
                VuiKind::Modal => {
                    self.columns();
                    if self.begin_popup_modal(&node.text) {
                        self.vui_draw_nodes(&node.children);
                        self.end_popup();
                    }
                }
            }
        }
        self.columns();
    }
}

fn bind_value<T>(map: &mut HashMap<String, T>, id: &str, value: Option<T>) {
    match value {
        Some(v) => {
            map.insert(id.to_owned(), v);
        }
        None => {
            map.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cond;

    const SRC: &str = r#"
# a comment
window "Tools" {
  text "Hello"
  separator
  spacing 4
  button "Save" -> save
  checkbox "Auto-save" -> auto
  slider "Volume" 0 100 -> volume
  input "Name" -> name
  list "Mode" "One" "Two" "Three" -> mode
  columns 2
  text "left"
  next
  include "footer"
  modal "Confirm" -> confirm {
    text "Are you sure?"
    button "Close" -> close
  }
}
window "Second" {
  text "x"
}
"#;

    fn frame(ctx: &mut Context, id: &str) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 400.0));
        ctx.vui_draw_with(id);
        ctx.render();
    }

    #[test]
    fn parse_errors_name_the_line() {
        let mut ctx = Context::new();
        assert!(!ctx.vui_load("text \"x\""));
        assert_eq!(ctx.vui_error(), "line 1: expected a window block");
        assert!(!ctx.vui_load("window \"A\" {\n  button \"B\"\n}"));
        assert_eq!(ctx.vui_error(), "line 2: button needs -> action");
        assert!(!ctx.vui_load("window \"A\" {\n  text \"B\""));
        assert_eq!(ctx.vui_error(), "line 3: missing '}'", "includes expansion ends every line with a newline");
        assert!(!ctx.vui_load("window \"A\" {\n  columns 99\n}"));
        assert_eq!(ctx.vui_error(), "line 2: columns needs a count between 2 and 16");
        assert!(!ctx.vui_load("window \"A\" {\n  include \"nope\"\n}"));
        assert_eq!(ctx.vui_error(), "unknown include 'nope'");
        ctx.vui_define("a", "include \"b\"");
        ctx.vui_define("b", "include \"a\"");
        assert!(!ctx.vui_load("window \"A\" {\n include \"a\"\n}"));
        assert_eq!(ctx.vui_error(), "include cycle: a");
        assert!(!ctx.vui_load("\n\n"));
        assert_eq!(ctx.vui_error(), "line 0: no window block");
        assert!(!ctx.vui_load("window \"A\" {\n  modal \"M\" -> m\n  }\n}"));
        assert_eq!(ctx.vui_error(), "line 2: modal needs a '{' block");
        assert_eq!(parse_slider_range("slider \"V\" 5 2"), Some((5.0, 6.0)));
        assert_eq!(parse_i32_after("columns 99999999999", 7), Some(i32::MAX));
        assert_eq!(parse_i32_after("columns x", 7), None);
    }

    #[test]
    fn load_bind_draw_and_modal() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        ctx.vui_define("footer", "text \"right\"");
        assert!(ctx.vui_load(SRC), "{}", ctx.vui_error());
        assert_eq!(ctx.vui_error(), "");
        let saved = Rc::new(Cell::new(0));
        let s = saved.clone();
        ctx.vui_register("save", Rc::new(move |_c: &mut Context| s.set(s.get() + 1)));
        let volume = Rc::new(Cell::new(25.0f32));
        ctx.vui_bind_float("volume", Some(volume.clone()));
        let name = Rc::new(RefCell::new("Ada".to_owned()));
        ctx.vui_bind_string("name", Some(name.clone()));
        for _ in 0..2 { frame(&mut ctx, ""); }
        assert_eq!(ctx.vui_get_float_with("volume", -1.0), 25.0);
        assert_eq!(ctx.vui_get_string("name"), "Ada");
        assert!(!ctx.vui_get_bool_with("auto", true), "unbound values are created on first draw");
        assert_eq!(ctx.vui_get_int_with("mode", 7), 0);
        assert_eq!(ctx.vui_get_int_with("never", 7), 7);
        ctx.vui_bind_float("volume", None);
        assert_eq!(ctx.vui_get_float_with("volume", -1.0), -1.0, "an unbound, never drawn value reads the fallback");

        ctx.vui_open("confirm");
        frame(&mut ctx, "");
        assert!(ctx.open_popup_stack.len() == 1, "vui_open opened the modal");
        ctx.vui_close_with("confirm");
        frame(&mut ctx, "");
        assert!(ctx.open_popup_stack.is_empty(), "vui_close closed it");
        ctx.vui_open("confirm");
        frame(&mut ctx, "");
        ctx.vui_close();
        frame(&mut ctx, "");
        assert!(ctx.open_popup_stack.is_empty(), "an empty id closes every popup");
        frame(&mut ctx, "Second");
        frame(&mut ctx, "Missing");
        assert_eq!(saved.get(), 0);
        ctx.vui_clear();
        assert_eq!(ctx.vui_get_float_with("volume", -2.0), -2.0);
        assert_eq!(ctx.vui_get_string_with("name", "-"), "-");
    }

    #[test]
    fn button_actions_run_and_may_reload() {
        use crate::core::input_types::{Event, MouseButton};
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        assert!(ctx.vui_load("window \"Only\" {\n  button \"Go\" -> go\n}"));
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        // The action replaces the tree while it is being drawn.
        ctx.vui_register("go", Rc::new(move |c: &mut Context| {
            h.set(h.get() + 1);
            assert!(c.vui_load("window \"Next\" {\n  text \"n\"\n}"));
        }));
        frame(&mut ctx, "");
        let w = ctx.find_window_by_name("Only").expect("window");
        let p = ctx.win(w).cursor_start + Vec2::new(5.0, 5.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, "");
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, "");
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        frame(&mut ctx, "");
        assert_eq!(hits.get(), 1, "the button ran its action");
        assert_eq!(ctx.vui().windows.len(), 1);
        assert_eq!(ctx.vui().windows[0].title, "Next", "the old tree was not put back");
        frame(&mut ctx, "");
        assert!(ctx.find_window_by_name("Next").is_some());
    }
}
