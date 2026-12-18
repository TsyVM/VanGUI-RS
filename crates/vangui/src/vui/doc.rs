//! `.vui` documents (port of `src/vui/vg_vui_doc.vg`; 1.x LoadVui /
//! RenderVui / WatchVui).
//!
//! A brace-structured file describing windows and widgets:
//!
//! ```text
//! Window "Settings" {
//!   Heading "Display"
//!   Row { Button#save "Save"  Button "Cancel" }
//!   Checkbox "V-Sync" bind=vsync
//!   Slider "Volume" bind=volume min=0 max=100
//! }
//! ```
//!
//! Grammar (whitespace-insensitive; `//` and `/* */` comments):
//! `Node := Type ['#' id] ['"' label '"'] {key '=' value} ['{' Node* '}']`,
//! `value := bareword | number | '"' string '"'`.
//!
//! Node types: Window, Child (height=), Row, Column, Group, Heading, Text,
//! Separator, Spacing, Button, Checkbox (bind=), Slider (bind= min= max=).
//! An unknown type acts as a plain container. The parser is bounded (1 MiB of
//! text, 64 levels, 65536 nodes) and reports the line of the first error; a
//! document that failed to parse renders nothing.
//!
//! ```
//! use std::{cell::Cell, rc::Rc};
//! use vangui::vui::{load_vui_from_memory, VuiContext, VuiDoc};
//! let mut doc = VuiDoc::new();
//! load_vui_from_memory("Window \"Settings\" { Checkbox \"V-Sync\" bind=vsync }", &mut doc).unwrap();
//! let vsync = Rc::new(Cell::new(true));
//! let mut ui = VuiContext::default();
//! ui.bind_bool("vsync", vsync.clone());
//! let mut ctx = vangui::Context::new();
//! ctx.set_display_size(vangui::Vec2::new(640.0, 480.0));
//! ctx.new_frame();
//! ctx.render_vui(&mut doc, &mut ui);   // each frame
//! ctx.render();
//! assert!(!ui.clicked("save"));
//! ```
//!
//! C++ → Rust: `VgVuiContext::bind(name, bool*)` and its overloads →
//! `bind_bool` / `bind_float` / `bind_int` with shared cells; the loaders
//! return `Result<(), String>` (the document keeps the error too); a file that
//! is not valid UTF-8 is read lossily.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use crate::core::context::Context;
use crate::core::flags::{ChildFlags, WindowFlags};
use crate::core::number_format::from_chars_f32_prefix;
use crate::core::types::Vec2;

const VD_MAX_BYTES: usize = 1 << 20;
const VD_MAX_DEPTH: i32 = 64;
const VD_MAX_NODES: usize = 65536;
const VD_MAX_TOKEN: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct VdNode {
    ty: String,
    id: String,
    label: String,
    attrs: Vec<(String, String)>,
    kids: Vec<VdNode>,
}

impl VdNode {
    fn attr(&self, key: &str) -> Option<&String> { self.attrs.iter().find(|a| a.0 == key).map(|a| &a.1) }

    /// `std::from_chars` (a prefix is enough); a non-finite or missing value gives the fallback.
    fn attr_f32(&self, key: &str, fallback: f32) -> f32 {
        let Some(v) = self.attr(key) else { return fallback };
        match from_chars_f32_prefix(v) {
            Some((out, _)) if out.is_finite() => out,
            _ => fallback,
        }
    }

    fn label(&self) -> &str { if self.label.is_empty() { &self.ty } else { &self.label } }
}

struct VdParser<'a> {
    s: &'a [u8],
    p: usize,
    line: i32,
    nodes: usize,
    error: String,
}

fn bytes_to_string(b: Vec<u8>) -> String { String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()) }

impl VdParser<'_> {
    fn failed(&self) -> bool { !self.error.is_empty() }

    fn fail(&mut self, message: &str) {
        if !self.failed() { self.error = format!("line {}: {}", self.line, message); }
    }

    fn at(&self, i: usize) -> u8 { self.s[i] }

    fn skip(&mut self) {
        let end = self.s.len();
        while self.p < end {
            let c = self.at(self.p);
            if c == b'\n' {
                self.line += 1;
                self.p += 1;
            } else if c == b' ' || c == b'\t' || c == b'\r' {
                self.p += 1;
            } else if c == b'/' && self.p + 1 < end && self.at(self.p + 1) == b'/' {
                while self.p < end && self.at(self.p) != b'\n' { self.p += 1; }
            } else if c == b'/' && self.p + 1 < end && self.at(self.p + 1) == b'*' {
                self.p += 2;
                while self.p + 1 < end && !(self.at(self.p) == b'*' && self.at(self.p + 1) == b'/') {
                    if self.at(self.p) == b'\n' { self.line += 1; }
                    self.p += 1;
                }
                if self.p + 1 >= end {
                    self.p = end;
                    self.fail("unterminated comment");
                    return;
                }
                self.p += 2;
            } else {
                break;
            }
        }
    }

    fn is_ident(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' }

    fn read_ident(&mut self) -> String {
        let mut out = Vec::new();
        while self.p < self.s.len() && Self::is_ident(self.at(self.p)) {
            if out.len() >= VD_MAX_TOKEN {
                self.fail("name too long");
                break;
            }
            out.push(self.at(self.p));
            self.p += 1;
        }
        bytes_to_string(out)
    }

    fn read_string(&mut self) -> String {
        let mut out = Vec::new();
        self.p += 1; // opening quote
        while self.p < self.s.len() && self.at(self.p) != b'"' {
            if self.at(self.p) == b'\n' { self.line += 1; }
            if out.len() >= VD_MAX_TOKEN {
                self.fail("string too long");
                return bytes_to_string(out);
            }
            out.push(self.at(self.p));
            self.p += 1;
        }
        if self.p >= self.s.len() {
            self.fail("unterminated string");
            return bytes_to_string(out);
        }
        self.p += 1; // closing quote
        bytes_to_string(out)
    }

    fn read_value(&mut self) -> String {
        self.skip();
        if self.p < self.s.len() && self.at(self.p) == b'"' { return self.read_string(); }
        let mut out = Vec::new();
        while self.p < self.s.len() && (Self::is_ident(self.at(self.p)) || self.at(self.p) == b'%' || self.at(self.p) == b'#') {
            if out.len() >= VD_MAX_TOKEN {
                self.fail("value too long");
                break;
            }
            out.push(self.at(self.p));
            self.p += 1;
        }
        bytes_to_string(out)
    }

    fn parse_node(&mut self, node: &mut VdNode, depth: i32) -> bool {
        if depth > VD_MAX_DEPTH {
            self.fail("nested too deeply");
            return false;
        }
        self.nodes += 1;
        if self.nodes > VD_MAX_NODES {
            self.fail("too many nodes");
            return false;
        }
        self.skip();
        node.ty = self.read_ident();
        if node.ty.is_empty() {
            self.fail("expected a node type");
            return false;
        }
        if self.p < self.s.len() && self.at(self.p) == b'#' {
            self.p += 1;
            node.id = self.read_ident();
        }
        self.skip();
        if self.p < self.s.len() && self.at(self.p) == b'"' { node.label = self.read_string(); }
        // Attributes: key=value pairs. Looking ahead keeps the next sibling intact.
        while !self.failed() {
            self.skip();
            if self.p >= self.s.len() || self.at(self.p) == b'{' || self.at(self.p) == b'}' { break; }
            let (save, save_line) = (self.p, self.line);
            let key = self.read_ident();
            self.skip();
            if !key.is_empty() && self.p < self.s.len() && self.at(self.p) == b'=' {
                self.p += 1;
                let value = self.read_value();
                if node.attrs.len() < 64 { node.attrs.push((key, value)); }
            } else {
                self.p = save;
                self.line = save_line;
                break;
            }
        }
        self.skip();
        if !self.failed() && self.p < self.s.len() && self.at(self.p) == b'{' {
            self.p += 1;
            loop {
                self.skip();
                if self.failed() { break; }
                if self.p >= self.s.len() {
                    self.fail("unterminated '{'");
                    break;
                }
                if self.at(self.p) == b'}' {
                    self.p += 1;
                    break;
                }
                let mut child = VdNode::default();
                if !self.parse_node(&mut child, depth + 1) { break; }
                node.kids.push(child);
            }
        }
        !self.failed()
    }
}

fn vd_parse(source: &str) -> Result<VdNode, String> {
    if source.len() > VD_MAX_BYTES { return Err("document larger than 1 MiB".into()); }
    let mut root = VdNode::default();
    let mut s = VdParser { s: source.as_bytes(), p: 0, line: 1, nodes: 0, error: String::new() };
    loop {
        s.skip();
        if s.failed() || s.p >= s.s.len() { break; }
        if s.at(s.p) == b'}' {
            s.fail("unexpected '}'");
            break;
        }
        let mut n = VdNode::default();
        if !s.parse_node(&mut n, 0) { break; }
        root.kids.push(n);
    }
    if s.failed() { Err(s.error) } else { Ok(root) }
}

/// The file's modification time as `std::filesystem::file_time_type` counts
/// it on Windows (100 ns since 1601); 0 when it cannot be read.
fn vd_mtime(path: &str) -> i64 {
    let Ok(t) = std::fs::metadata(path).and_then(|m| m.modified()) else { return 0 };
    const UNIX_TO_1601: i64 = 116_444_736_000_000_000;
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => UNIX_TO_1601 + (d.as_nanos() / 100) as i64,
        Err(e) => UNIX_TO_1601 - (e.duration().as_nanos() / 100) as i64,
    }
}

#[derive(Debug, Default)]
pub(crate) struct VuiDocImpl {
    root: VdNode,
    ok: bool,
    error: String,
}

/// A parsed `.vui` document (`VgVuiDoc`). The tree is shared, so a watched
/// document can be reloaded in place by [`Context::poll_vui_changes`].
#[derive(Debug, Default)]
pub struct VuiDoc {
    imp: Rc<RefCell<VuiDocImpl>>,
}

impl VuiDoc {
    pub fn new() -> VuiDoc { VuiDoc::default() }
    pub fn loaded(&self) -> bool { self.imp.borrow().ok }
    /// "line N: message" of the last failed load, or empty.
    pub fn error(&self) -> String { self.imp.borrow().error.clone() }
}

#[derive(Clone, Debug)]
enum VuiBinding {
    Bool(Rc<Cell<bool>>),
    Float(Rc<Cell<f32>>),
    Int(Rc<Cell<i32>>),
}

/// The application values a document's `bind=` attributes refer to, and the
/// buttons clicked in the last [`Context::render_vui`] (`VgVuiContext`).
#[derive(Clone, Debug, Default)]
pub struct VuiContext {
    bindings: Vec<(String, VuiBinding)>,
    clicked: Vec<String>,
}

impl VuiContext {
    pub const MAX_BINDINGS: usize = 4096;

    fn add(&mut self, name: &str, b: VuiBinding) {
        if name.is_empty() { return; }
        if let Some(slot) = self.bindings.iter_mut().find(|(n, x)| n == name && std::mem::discriminant(x) == std::mem::discriminant(&b)) {
            slot.1 = b;
            return;
        }
        if self.bindings.len() < Self::MAX_BINDINGS { self.bindings.push((name.to_owned(), b)); }
    }

    pub fn bind_bool(&mut self, name: &str, value: Rc<Cell<bool>>) { self.add(name, VuiBinding::Bool(value)); }
    pub fn bind_float(&mut self, name: &str, value: Rc<Cell<f32>>) { self.add(name, VuiBinding::Float(value)); }
    pub fn bind_int(&mut self, name: &str, value: Rc<Cell<i32>>) { self.add(name, VuiBinding::Int(value)); }
    pub fn clear_bindings(&mut self) { self.bindings.clear(); }

    /// True when the button with this #id was clicked in the last render_vui().
    pub fn clicked(&self, id: &str) -> bool { self.clicked.iter().any(|c| c == id) }

    pub fn find_bool(&self, name: &str) -> Option<Rc<Cell<bool>>> {
        self.bindings.iter().find_map(|(n, b)| match b {
            VuiBinding::Bool(v) if n == name => Some(v.clone()),
            _ => None,
        })
    }
    pub fn find_float(&self, name: &str) -> Option<Rc<Cell<f32>>> {
        self.bindings.iter().find_map(|(n, b)| match b {
            VuiBinding::Float(v) if n == name => Some(v.clone()),
            _ => None,
        })
    }
    pub fn find_int(&self, name: &str) -> Option<Rc<Cell<i32>>> {
        self.bindings.iter().find_map(|(n, b)| match b {
            VuiBinding::Int(v) if n == name => Some(v.clone()),
            _ => None,
        })
    }
}

/// Parses a document. On failure the document renders nothing and the error
/// says why. Input over 1 MiB, 64 nesting levels or 65536 nodes is refused.
pub fn load_vui_from_memory(source: &str, out: &mut VuiDoc) -> Result<(), String> {
    let mut d = out.imp.borrow_mut();
    match vd_parse(source) {
        Ok(root) => {
            d.root = root;
            d.ok = true;
            d.error.clear();
            Ok(())
        }
        Err(e) => {
            d.root = VdNode::default();
            d.ok = false;
            d.error = e.clone();
            Err(e)
        }
    }
}

/// [`load_vui_from_memory`] on a file.
pub fn load_vui(path: impl AsRef<std::path::Path>, out: &mut VuiDoc) -> Result<(), String> {
    use std::io::Read;
    let fail = |out: &mut VuiDoc, message: &str| {
        let mut d = out.imp.borrow_mut();
        d.ok = false;
        d.root = VdNode::default();
        d.error = message.to_owned();
        Err(message.to_owned())
    };
    let path = path.as_ref();
    if path.as_os_str().is_empty() { return fail(out, "no .vui file given"); }
    let Ok(file) = std::fs::File::open(path) else { return fail(out, "could not open .vui file") };
    let Ok(size) = file.metadata().map(|m| m.len()) else { return fail(out, "read error") };
    if size > VD_MAX_BYTES as u64 { return fail(out, "document larger than 1 MiB"); }
    let mut buf = Vec::with_capacity(size as usize);
    let _ = file.take(size).read_to_end(&mut buf); // a short read parses what arrived, as in C++
    let text = bytes_to_string(buf);
    load_vui_from_memory(&text, out)
}

impl Context {
    fn vd_render_children(&mut self, n: &VdNode, vc: &VuiContext, clicked: &mut Vec<String>, horizontal: bool) {
        for (i, kid) in n.kids.iter().enumerate() {
            if horizontal && i > 0 { self.same_line(); }
            self.push_id_int(i as i32);
            self.vd_render_node(kid, vc, clicked);
            self.pop_id();
        }
    }

    fn vd_render_node(&mut self, n: &VdNode, vc: &VuiContext, clicked: &mut Vec<String>) {
        let bind_name = n.attr("bind");
        match n.ty.as_str() {
            "Window" => {
                if self.begin(n.label()) { self.vd_render_children(n, vc, clicked, false); }
                self.end();
            }
            "Child" => {
                let h = n.attr_f32("height", 0.0).clamp(0.0, 16384.0);
                let child_id = if n.id.is_empty() { n.label() } else { n.id.as_str() };
                if self.begin_child_with(child_id, Vec2::new(0.0, h), ChildFlags::BORDERS, WindowFlags::NONE) { self.vd_render_children(n, vc, clicked, false); }
                self.end_child();
            }
            "Row" => {
                self.begin_group();
                self.vd_render_children(n, vc, clicked, true);
                self.end_group();
            }
            "Column" | "Group" => {
                self.begin_group();
                self.vd_render_children(n, vc, clicked, false);
                self.end_group();
            }
            "Heading" => self.separator_text(n.label()),
            "Text" => self.text_unformatted(n.label()),
            "Separator" => self.separator(),
            "Spacing" => self.spacing(),
            "Button" => {
                if self.button(n.label()) && !n.id.is_empty() && clicked.len() < 1024 { clicked.push(n.id.clone()); }
            }
            "Checkbox" => {
                let target = bind_name.and_then(|b| vc.find_bool(b));
                let mut v = target.as_ref().is_some_and(|c| c.get());
                let _ = self.checkbox(n.label(), &mut v);
                if let Some(c) = target { c.set(v); }
            }
            "Slider" => {
                let lo = n.attr_f32("min", 0.0);
                let mut hi = n.attr_f32("max", 1.0);
                if hi.partial_cmp(&lo) != Some(Ordering::Greater) { hi = lo + 1.0; }
                if let Some(pf) = bind_name.and_then(|b| vc.find_float(b)) {
                    let mut v = pf.get();
                    let _ = self.slider_float(n.label(), &mut v, lo, hi);
                    pf.set(v);
                } else if let Some(pi) = bind_name.and_then(|b| vc.find_int(b)) {
                    let lim = 2.0e9f32;
                    let mut v = pi.get();
                    let _ = self.slider_int(n.label(), &mut v, lo.clamp(-lim, lim) as i32, hi.clamp(-lim, lim) as i32);
                    pi.set(v);
                } else {
                    let mut unbound = lo;
                    let _ = self.slider_float(n.label(), &mut unbound, lo, hi);
                }
            }
            _ => self.vd_render_children(n, vc, clicked, false), // an unknown type is a plain container
        }
    }

    /// Draws the document. Top-level Window nodes open their own windows;
    /// other top-level nodes need a current window.
    pub fn render_vui(&mut self, doc: &mut VuiDoc, vc: &mut VuiContext) {
        vc.clicked.clear();
        // Hold the tree for the pass (no user code runs between widgets).
        let keep = doc.imp.clone();
        let d = keep.borrow();
        if !d.ok { return; }
        let mut clicked = Vec::new();
        for (i, top) in d.root.kids.iter().enumerate() {
            let is_window = top.ty == "Window";
            if !is_window && self.current_window_for_items().is_none() { continue; } // widgets need a window to live in
            self.push_id_int(i as i32);
            self.vd_render_node(top, vc, &mut clicked);
            self.pop_id();
        }
        vc.clicked = clicked;
    }

    /// Hot reload: [`poll_vui_changes`](Self::poll_vui_changes) once a frame
    /// reloads `doc` when the file's modification time changes (a file that
    /// no longer parses keeps the old tree). An empty path stops watching.
    /// One watch per context.
    pub fn watch_vui(&mut self, path: &str, doc: &VuiDoc) {
        let ps = self.ports();
        if path.is_empty() {
            ps.vui_watch_path.clear();
            ps.vui_watch_doc = std::rc::Weak::new();
            ps.vui_watch_mtime = 0;
            return;
        }
        ps.vui_watch_path = path.to_owned();
        ps.vui_watch_doc = Rc::downgrade(&doc.imp);
        ps.vui_watch_mtime = vd_mtime(path);
    }

    pub fn poll_vui_changes(&mut self) -> bool {
        if self.ports_if_any().is_none() { return false; }
        let ps = self.ports();
        if ps.vui_watch_path.is_empty() { return false; }
        let Some(alive) = ps.vui_watch_doc.upgrade() else {
            ps.vui_watch_path.clear(); // the document is gone: stop watching
            return false;
        };
        let m = vd_mtime(&ps.vui_watch_path);
        if m == 0 || m == ps.vui_watch_mtime { return false; }
        ps.vui_watch_mtime = m;
        let path = ps.vui_watch_path.clone();
        let mut fresh = VuiDoc::new();
        if load_vui(&path, &mut fresh).is_err() { return false; } // a half-saved file: keep the old tree
        let fresh = std::mem::take(&mut *fresh.imp.borrow_mut());
        *alive.borrow_mut() = fresh;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, MouseButton};
    use crate::Cond;

    const DOC: &str = r#"
// settings
Window "Settings" {
  Heading "Display"
  Row { Button#save "Save"  Button "Cancel" }
  Checkbox "V-Sync" bind=vsync
  Slider "Volume" bind=volume min=0 max=100
  Slider "Count" bind=count min=1 max=9
  /* a child area */
  Child#area height=60px { Text "inside" Spacing Separator Mystery { Text "nested" } }
}
"#;

    #[test]
    fn parse_tree_and_errors() {
        let root = vd_parse(DOC).expect("parses");
        let w = &root.kids[0];
        assert_eq!((w.ty.as_str(), w.label.as_str(), w.kids.len()), ("Window", "Settings", 6));
        let row = &w.kids[1];
        assert_eq!(row.kids[0].id, "save");
        assert_eq!(w.kids[3].attr_f32("max", 1.0), 100.0);
        assert_eq!(w.kids[5].attr_f32("height", 0.0), 60.0, "from_chars reads the number prefix");
        assert_eq!(w.kids[5].kids[3].ty, "Mystery");
        assert_eq!(vd_parse("Window {").unwrap_err(), "line 1: unterminated '{'");
        assert_eq!(vd_parse("}").unwrap_err(), "line 1: unexpected '}'");
        assert_eq!(vd_parse("A\n\"x\n").unwrap_err(), "line 3: unterminated string");
        assert_eq!(vd_parse("/* x").unwrap_err(), "line 1: unterminated comment");
        assert_eq!(vd_parse("A { = }").unwrap_err(), "line 1: expected a node type");
        let deep = "A{".repeat(70) + &"}".repeat(70);
        assert_eq!(vd_parse(&deep).unwrap_err(), "line 1: nested too deeply");
        let mut doc = VuiDoc::new();
        assert!(load_vui_from_memory("}", &mut doc).is_err() && !doc.loaded() && doc.error() == "line 1: unexpected '}'");
        assert_eq!(load_vui("", &mut doc).unwrap_err(), "no .vui file given");
        assert_eq!(load_vui("definitely/not/here.vui", &mut doc).unwrap_err(), "could not open .vui file");
    }

    #[test]
    fn render_binds_clicks_and_hot_reload() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut doc = VuiDoc::new();
        load_vui_from_memory(DOC, &mut doc).unwrap();
        let mut ui = VuiContext::default();
        let vsync = Rc::new(Cell::new(true));
        let volume = Rc::new(Cell::new(150.0f32));
        let count = Rc::new(Cell::new(4));
        ui.bind_bool("vsync", vsync.clone());
        ui.bind_float("volume", volume.clone());
        ui.bind_int("count", count.clone());
        ui.bind_int("count", count.clone()); // replaces, does not duplicate
        assert_eq!(ui.bindings.len(), 3);
        let frame = |ctx: &mut Context, doc: &mut VuiDoc, ui: &mut VuiContext| {
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
            ctx.set_next_window_size(Vec2::new(400.0, 400.0));
            ctx.render_vui(doc, ui);
            ctx.render();
        };
        frame(&mut ctx, &mut doc, &mut ui);
        assert!(vsync.get() && count.get() == 4);
        assert_eq!(volume.get(), 150.0, "a bound value is not clamped until edited");

        // Click a button with an #id (first in its window, so its place is known).
        let mut clicks = VuiDoc::new();
        load_vui_from_memory("Window \"Clicks\" { Row { Button#save \"Save\" Button \"Cancel\" } }", &mut clicks).unwrap();
        frame(&mut ctx, &mut clicks, &mut ui);
        let w = ctx.find_window_by_name("Clicks").expect("window");
        let p = ctx.win(w).cursor_start + Vec2::new(6.0, 6.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, &mut clicks, &mut ui);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, &mut clicks, &mut ui);
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        frame(&mut ctx, &mut clicks, &mut ui);
        assert!(ui.clicked("save"), "Save was clicked");
        frame(&mut ctx, &mut clicks, &mut ui);
        assert!(!ui.clicked("save"), "clicks last one render");

        // Hot reload from a file.
        let dir = std::env::temp_dir().join(format!("vangui_vui_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.vui");
        std::fs::write(&path, "Window \"A\" { Text \"one\" }").unwrap();
        let ps = path.to_string_lossy().into_owned();
        load_vui(&ps, &mut doc).unwrap();
        ctx.watch_vui(&ps, &doc);
        assert!(!ctx.poll_vui_changes(), "unchanged");
        std::fs::write(&path, "Window \"B\" { Text \"two\" }").unwrap();
        ctx.ports().vui_watch_mtime -= 1; // the file system may keep the old time stamp within its resolution
        assert!(ctx.poll_vui_changes());
        assert_eq!(doc.imp.borrow().root.kids[0].label, "B");
        std::fs::write(&path, "Window \"C\" {").unwrap();
        ctx.ports().vui_watch_mtime -= 1;
        assert!(!ctx.poll_vui_changes(), "a broken file keeps the old tree");
        assert!(doc.loaded() && doc.imp.borrow().root.kids[0].label == "B");
        drop(doc);
        ctx.ports().vui_watch_mtime -= 1;
        assert!(!ctx.poll_vui_changes() && ctx.ports().vui_watch_path.is_empty(), "a dropped document stops the watch");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
