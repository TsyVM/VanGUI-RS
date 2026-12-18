//! Docking (port of `src/docking/vg_dock.vg`).
//!
//! A dock space is a binary tree of nodes: splits (two children + ratio) and
//! leaves (a tab strip of windows). Docked windows are regular windows whose
//! position / size are driven by their leaf; only the leaf's selected tab is
//! shown. A context holds any number of dock spaces, each keyed by an ID:
//!   * explicit ones, submitted every frame inside a host window
//!     ([`Context::dock_space`], [`Context::dock_space_over_viewport`]);
//!   * floating ones, created when one floating window is dropped onto
//!     another; their host window is managed here and they dissolve when a
//!     single window is left.
//!
//! The root leaf of an explicit dock space is its central node: it is never
//! merged away, so the space always has an area left for the application.
//!
//! Interaction:
//!   * drag a floating window's title bar over a dock space or another
//!     floating window → a compass of five drop targets appears (center = tab
//!     into the node, sides = split); release over a target to dock;
//!   * drag a tab out of its strip → the window undocks and follows the mouse;
//!   * drag the empty part of a floating node's tab strip → move the node;
//!   * drag the gap between two nodes → resize the split.
//!
//! Node flags ([`DockNodeFlags`]) and window classes ([`WindowClass`]) restrict
//! all of the above. Code-driven layouts: [`Context::dock_builder_split`] +
//! [`Context::dock_window`].
//!
//! Rust shape: the C++ tree of `unique_ptr` nodes with parent pointers is an
//! arena per dock space (indices instead of pointers); the C++ `void*
//! dock_state` is `Context::dock`, created on demand.

use crate::core::context::Context;
use crate::core::flags::{ButtonFlags, Cond, WindowFlags};
use crate::core::id::{hash_int, hash_str};
use crate::core::input_types::{MouseButton, MouseCursor};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Id, Rect, Vec2};
use crate::core::window_state::{WinIdx, WindowClass, WindowKind};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;
use crate::vg_flags;

/// Split / drop direction (`VgDockDir`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
#[repr(u8)]
pub enum DockDir {
    #[default]
    None = 0,
    Left = 1,
    Right = 2,
    Up = 3,
    Down = 4,
}

impl DockDir {
    fn from_u32(v: u32) -> DockDir {
        match v {
            1 => DockDir::Left,
            2 => DockDir::Right,
            3 => DockDir::Up,
            4 => DockDir::Down,
            _ => DockDir::None,
        }
    }
}

vg_flags! {
    /// Flags for `dock_space()` / `dock_space_over_viewport()` (`VgDockNodeFlags`). C++ test: `has`.
    pub struct DockNodeFlags: u32 {
        const NONE = 0;
        /// Don't display the dock space but keep it (and its windows) docked.
        const KEEP_ALIVE_ONLY = 1 << 0;
        /// The central node stays empty: no tab drop target there.
        const NO_DOCKING_OVER_CENTRAL_NODE = 1 << 2;
        /// Central node draws no background (see the 3D scene behind).
        const PASSTHRU_CENTRAL_NODE = 1 << 3;
        /// No split drop targets.
        const NO_DOCKING_SPLIT = 1 << 4;
        /// Splitters can't be dragged.
        const NO_RESIZE = 1 << 5;
        /// A node holding one window shows no tab strip.
        const AUTO_HIDE_TAB_BAR = 1 << 6;
        /// Tabs can't be dragged out.
        const NO_UNDOCKING = 1 << 7;
    }
}

#[derive(Clone, Debug)]
struct DockNode {
    id: Id,
    /// Left/Right = horizontal split, Up/Down = vertical.
    split: DockDir,
    ratio: f32,
    rect: Rect,
    /// Left / top child.
    a: Option<usize>,
    /// Right / bottom child.
    b: Option<usize>,
    /// Leaf only.
    windows: Vec<Id>,
    active: i32,
    /// The space's central node (never collapsed).
    central: bool,
    parent: Option<usize>,
}

impl DockNode {
    fn new(id: Id) -> DockNode {
        DockNode {
            id,
            split: DockDir::None,
            ratio: 0.5,
            rect: Rect::default(),
            a: None,
            b: None,
            windows: Vec::new(),
            active: 0,
            central: false,
            parent: None,
        }
    }
    fn leaf(&self) -> bool { self.a.is_none() && self.b.is_none() }
}

#[derive(Clone, Debug)]
struct DockSpace {
    id: Id,
    nodes: Vec<Option<DockNode>>,
    free: Vec<usize>,
    root: usize,
    host: Option<WinIdx>,
    host_frame: u64,
    flags: DockNodeFlags,
    cls: WindowClass,
    /// Created by dropping a window onto another.
    floating: bool,
    /// Floating: the managed host window.
    host_name: String,
    float_pos: Vec2,
    float_size: Vec2,
    /// Apply float_pos/size on the next begin.
    float_place: bool,
}

impl DockSpace {
    fn with_root(id: Id, root: DockNode) -> DockSpace {
        DockSpace {
            id,
            nodes: vec![Some(root)],
            free: Vec::new(),
            root: 0,
            host: None,
            host_frame: 0,
            flags: DockNodeFlags::NONE,
            cls: WindowClass::default(),
            floating: false,
            host_name: String::new(),
            float_pos: Vec2::ZERO,
            float_size: Vec2::ZERO,
            float_place: false,
        }
    }
    #[inline]
    fn n(&self, i: usize) -> &DockNode { self.nodes[i].as_ref().expect("dead dock node") }
    #[inline]
    fn nm(&mut self, i: usize) -> &mut DockNode { self.nodes[i].as_mut().expect("dead dock node") }
    fn alloc(&mut self, node: DockNode) -> usize {
        match self.free.pop() {
            Some(i) => {
                self.nodes[i] = Some(node);
                i
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        }
    }
    fn release(&mut self, i: usize) {
        self.nodes[i] = None;
        self.free.push(i);
    }

    fn find_node(&self, n: Option<usize>, id: Id, depth: i32) -> Option<usize> {
        let n = n?;
        if depth > MAX_DEPTH { return None; }
        if self.n(n).id == id { return Some(n); }
        if let Some(f) = self.find_node(self.n(n).a, id, depth + 1) { return Some(f); }
        self.find_node(self.n(n).b, id, depth + 1)
    }
    fn find_leaf_of(&self, n: Option<usize>, window: Id, depth: i32) -> Option<usize> {
        let n = n?;
        if depth > MAX_DEPTH { return None; }
        let node = self.n(n);
        if node.leaf() { return if node.windows.contains(&window) { Some(n) } else { None }; }
        if let Some(f) = self.find_leaf_of(node.a, window, depth + 1) { return Some(f); }
        self.find_leaf_of(node.b, window, depth + 1)
    }
    fn leaf_at(&self, n: Option<usize>, p: Vec2, depth: i32) -> Option<usize> {
        let n = n?;
        let node = self.n(n);
        if depth > MAX_DEPTH || !node.rect.contains(p) { return None; }
        if node.leaf() { return Some(n); }
        if let Some(f) = self.leaf_at(node.a, p, depth + 1) { return Some(f); }
        self.leaf_at(node.b, p, depth + 1)
    }
    fn count_windows(&self, n: Option<usize>, depth: i32) -> usize {
        let Some(n) = n else { return 0 };
        if depth > MAX_DEPTH { return 0; }
        let node = self.n(n);
        if node.leaf() { return node.windows.len(); }
        self.count_windows(node.a, depth + 1) + self.count_windows(node.b, depth + 1)
    }
    fn collect_windows(&self, n: Option<usize>, out: &mut Vec<Id>, depth: i32) {
        let Some(n) = n else { return };
        if depth > MAX_DEPTH { return; }
        let node = self.n(n);
        if node.leaf() {
            out.extend_from_slice(&node.windows);
            return;
        }
        self.collect_windows(node.a, out, depth + 1);
        self.collect_windows(node.b, out, depth + 1);
    }

    fn layout(&mut self, n: usize, depth: i32) {
        if self.n(n).leaf() || depth > MAX_DEPTH { return; }
        let node = self.n(n);
        let r = node.rect;
        let t = node.ratio.clamp(0.05, 0.95);
        let (a, b) = (node.a.expect("split without a"), node.b.expect("split without b"));
        if horizontal(node.split) {
            let x = (r.min.x + r.width() * t).round();
            self.nm(a).rect = Rect::new(r.min, Vec2::new(x - SPLIT_GAP * 0.5, r.max.y));
            self.nm(b).rect = Rect::new(Vec2::new(x + SPLIT_GAP * 0.5, r.min.y), r.max);
        } else {
            let y = (r.min.y + r.height() * t).round();
            self.nm(a).rect = Rect::new(r.min, Vec2::new(r.max.x, y - SPLIT_GAP * 0.5));
            self.nm(b).rect = Rect::new(Vec2::new(r.min.x, y + SPLIT_GAP * 0.5), r.max);
        }
        self.layout(a, depth + 1);
        self.layout(b, depth + 1);
    }

    /// Merge a leaf that became empty into its sibling. The central node stays.
    fn collapse_empty(&mut self, leaf: usize) {
        let l = self.n(leaf);
        if !l.leaf() || !l.windows.is_empty() || l.central { return; }
        let Some(p) = l.parent else { return };
        let pn = self.n(p);
        let keep_ix = if pn.a == Some(leaf) { pn.b } else { pn.a };
        let Some(keep_ix) = keep_ix else { return };
        {
            let pm = self.nm(p);
            pm.a = None;
            pm.b = None;
        }
        self.release(leaf);
        let keep = self.nodes[keep_ix].take().expect("dead dock node");
        self.free.push(keep_ix);
        {
            let pm = self.nm(p);
            pm.split = keep.split;
            pm.ratio = keep.ratio;
            pm.windows = keep.windows;
            pm.active = keep.active;
            pm.central = pm.central || keep.central;
            pm.a = keep.a;
            pm.b = keep.b;
        }
        if let Some(a) = keep.a { self.nm(a).parent = Some(p); }
        if let Some(b) = keep.b { self.nm(b).parent = Some(p); }
        self.layout(p, 0);
    }

    /// Splits leaf `n`: the new leaf goes at `dir`; returns (new, old).
    fn split_leaf(&mut self, n: usize, old_id: Id, new_id: Id, dir: DockDir, ratio: f32) -> (usize, usize) {
        let mut old_leaf = DockNode::new(old_id);
        {
            let nn = self.nm(n);
            old_leaf.windows = core::mem::take(&mut nn.windows);
            old_leaf.active = nn.active;
            old_leaf.central = nn.central; // the existing area keeps the central role
            nn.central = false;
        }
        let mut new_leaf = DockNode::new(new_id);
        old_leaf.parent = Some(n);
        new_leaf.parent = Some(n);
        let new_first = dir == DockDir::Left || dir == DockDir::Up;
        let oi = self.alloc(old_leaf);
        let ni = self.alloc(new_leaf);
        {
            let nn = self.nm(n);
            nn.windows.clear();
            nn.split = dir;
            nn.ratio = if new_first { ratio } else { 1.0 - ratio };
            if new_first {
                nn.a = Some(ni);
                nn.b = Some(oi);
            } else {
                nn.a = Some(oi);
                nn.b = Some(ni);
            }
        }
        self.layout(n, 0);
        (ni, oi)
    }
}

/// Docking state of a context (`DockState`).
#[derive(Clone, Debug)]
pub(crate) struct DockState {
    spaces: Vec<DockSpace>,
    next_id: u64,
    /// A legacy (single-space) layout waiting for dock_space().
    pending_default: Id,
    // Drag & drop preview
    hover_node: Option<(usize, usize)>,
    hover_dir: DockDir,
    hover_center: bool,
}

impl Default for DockState {
    fn default() -> Self {
        DockState { spaces: Vec::new(), next_id: 1, pending_default: Id::NONE, hover_node: None, hover_dir: DockDir::None, hover_center: false }
    }
}

const SPLIT_GAP: f32 = 4.0;
const MAX_DEPTH: i32 = 32;
const MAX_SPACES: usize = 256;

impl DockState {
    fn find_node_any(&self, id: Id) -> Option<(usize, usize)> {
        for (si, sp) in self.spaces.iter().enumerate() {
            if let Some(n) = sp.find_node(Some(sp.root), id, 0) { return Some((si, n)); }
        }
        None
    }
    fn find_leaf_any(&self, window: Id) -> Option<(usize, usize)> {
        for (si, sp) in self.spaces.iter().enumerate() {
            if let Some(n) = sp.find_leaf_of(Some(sp.root), window, 0) { return Some((si, n)); }
        }
        None
    }
    fn find_space(&self, id: Id) -> Option<usize> { self.spaces.iter().position(|s| s.id == id) }

    fn new_id(&mut self) -> Id {
        let id = Id(0xD0C0_0000_0000_0000u64 | (self.next_id & 0x0FFF_FFFF_FFFF_FFFF));
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    fn create_space(&mut self, id: Id) -> usize {
        let mut root = DockNode::new(id);
        root.central = true;
        self.spaces.push(DockSpace::with_root(id, root));
        self.spaces.len() - 1
    }

    fn split_leaf(&mut self, si: usize, n: usize, dir: DockDir, ratio: f32) -> (usize, usize) {
        let old_id = self.new_id();
        let new_id = self.new_id();
        self.spaces[si].split_leaf(n, old_id, new_id, dir, ratio)
    }

    fn remove_window(&mut self, window: Id) {
        let Some((si, ni)) = self.find_leaf_any(window) else { return };
        let sp = &mut self.spaces[si];
        let node = sp.nm(ni);
        node.windows.retain(|&w| w != window);
        node.active = node.active.clamp(0, (node.windows.len() as i32 - 1).max(0));
        sp.collapse_empty(ni);
    }
}

fn horizontal(d: DockDir) -> bool { d == DockDir::Left || d == DockDir::Right }

/// Can a window of class `wc` dock into a space of class `sc`?
fn class_ok(wc: &WindowClass, sc: &WindowClass) -> bool {
    if wc.class_id == sc.class_id { return true; }
    if wc.class_id == Id::NONE { return sc.docking_allow_unclassed; }
    if sc.class_id == Id::NONE { return wc.docking_allow_unclassed; }
    false
}

// Drop targets: five small squares around the node center (like a compass).
// Docking only happens when released over one of them, so floating windows can
// still be moved freely across a dock space.
const TARGET_SIZE: f32 = 28.0;
const TARGET_GAP: f32 = 6.0;

fn target_rect(r: &Rect, d: DockDir) -> Rect {
    let c = r.center();
    let step = TARGET_SIZE + TARGET_GAP;
    let mut o = Vec2::new(0.0, 0.0);
    match d {
        DockDir::Left => o.x = -step,
        DockDir::Right => o.x = step,
        DockDir::Up => o.y = -step,
        DockDir::Down => o.y = step,
        DockDir::None => {}
    }
    let h = Vec2::new(TARGET_SIZE * 0.5, TARGET_SIZE * 0.5);
    Rect::new(c + o - h, c + o + h)
}

const TARGET_DIRS: [DockDir; 5] = [DockDir::None, DockDir::Left, DockDir::Right, DockDir::Up, DockDir::Down];

/// Which drop target (if any) is under `p`: (dir, center = dock as a tab).
fn target_at(r: &Rect, p: Vec2, allow_center: bool, allow_split: bool) -> Option<(DockDir, bool)> {
    for d in TARGET_DIRS {
        let is_center = d == DockDir::None;
        if (is_center && !allow_center) || (!is_center && !allow_split) { continue; }
        if target_rect(r, d).contains(p) { return Some((d, is_center)); }
    }
    None
}

fn preview_rect(r: &Rect, d: DockDir, center: bool) -> Rect {
    if center { return *r; }
    let mut p = *r;
    match d {
        DockDir::Left => p.max.x = r.min.x + r.width() * 0.5,
        DockDir::Right => p.min.x = r.max.x - r.width() * 0.5,
        DockDir::Up => p.max.y = r.min.y + r.height() * 0.5,
        DockDir::Down => p.min.y = r.max.y - r.height() * 0.5,
        DockDir::None => {}
    }
    p
}

fn floating_host_name(id: Id) -> String { sprintf("##DockFloat_%016llx", &[Arg::U(id.0)]) }

impl Context {
    fn draw_compass(&mut self, area: &Rect, allow_center: bool, allow_split: bool, over: bool, dir: DockDir, center: bool) {
        if over {
            let pr = preview_rect(area, dir, center);
            let c = self.style_color(StyleColor::DockingPreview, 1.0);
            self.fg_draw_list.add_rect_filled_with(pr.min, pr.max, c, 4.0, DrawFlags::NONE);
        }
        for d in TARGET_DIRS {
            let is_center = d == DockDir::None;
            if (is_center && !allow_center) || (!is_center && !allow_split) { continue; }
            let tr = target_rect(area, d);
            let hot = over && d == dir && center == is_center;
            let c_bg = self.style_color(if hot { StyleColor::ButtonActive } else { StyleColor::PopupBg }, 1.0);
            let c_grab = self.style_color(StyleColor::SliderGrabActive, 1.0);
            let fg = &mut self.fg_draw_list;
            fg.add_rect_filled_with(tr.min, tr.max, c_bg, 4.0, DrawFlags::NONE);
            fg.add_rect_with(tr.min, tr.max, c_grab, 4.0, 1.5, DrawFlags::NONE);
            let mut inner = tr;
            inner.expand(-6.0);
            if d == DockDir::Left { inner.max.x = inner.min.x + inner.width() * 0.5; }
            if d == DockDir::Right { inner.min.x = inner.max.x - inner.width() * 0.5; }
            if d == DockDir::Up { inner.max.y = inner.min.y + inner.height() * 0.5; }
            if d == DockDir::Down { inner.min.y = inner.max.y - inner.height() * 0.5; }
            fg.add_rect_filled_with(inner.min, inner.max, c_grab, 2.0, DrawFlags::NONE);
        }
    }

    fn tab_height(&self) -> f32 { self.style.font_size + self.style.frame_padding.y * 2.0 }

    /// Tab strip height of a leaf (0 when AUTO_HIDE_TAB_BAR hides it).
    fn leaf_tab_height(&self, sp: &DockSpace, n: &DockNode) -> f32 {
        if sp.flags.has(DockNodeFlags::AUTO_HIDE_TAB_BAR) && n.windows.len() <= 1 && !sp.cls.docking_always_tab_bar {
            return 0.0;
        }
        self.tab_height()
    }

    fn host_recent(&self, sp: &DockSpace) -> bool { sp.host_frame + 1 >= self.frame_count }

    /// Creates a floating dock space hosting `target_window` at its current rect.
    fn make_floating_space(&self, s: &mut DockState, target_window: WinIdx) -> Option<usize> {
        if s.spaces.len() >= MAX_SPACES { return None; }
        let id = s.new_id();
        let si = s.create_space(id);
        let tw = self.win(target_window);
        let sp = &mut s.spaces[si];
        sp.floating = true;
        sp.host_name = floating_host_name(sp.id);
        sp.float_pos = tw.pos;
        sp.float_size = Vec2::new(tw.size.x.max(120.0), tw.size.y.max(80.0));
        sp.float_place = true;
        sp.cls = tw.window_class;
        let root = sp.root;
        sp.nm(root).central = false; // floating nodes have no central node
        sp.nm(root).windows.push(tw.id);
        Some(si)
    }

    // -----------------------------------------------------------------------
    // Frame hooks
    // -----------------------------------------------------------------------

    /// True when a dock space is hosted by the window or the window is docked.
    pub(crate) fn dock_references_window(&self, wi: WinIdx) -> bool {
        let Some(s) = self.dock.as_deref() else { return false };
        if s.spaces.iter().any(|sp| sp.host == Some(wi)) { return true; } // a dock space lives in it
        s.find_leaf_any(self.win(wi).id).is_some() // it is docked somewhere
    }

    /// Host window of the dock space a window is docked in.
    pub(crate) fn dock_host_window_of(&self, window_id: Id) -> Option<WinIdx> {
        let s = self.dock.as_deref()?;
        let (si, _) = s.find_leaf_any(window_id)?;
        s.spaces[si].host
    }

    /// Per-frame docking upkeep and interactive docking (`dock_new_frame`).
    pub(crate) fn dock_new_frame(&mut self) {
        // Dragging a window can dock it onto another floating window even before
        // any dock space exists, so the state is created on demand.
        if self.moving_window.is_some() && self.dock.is_none() { self.dock = Some(Box::default()); }
        let Some(mut s) = self.dock.take() else { return };
        self.dock_new_frame_impl(&mut s);
        self.dock = Some(s);
    }

    fn dock_new_frame_impl(&mut self, s: &mut DockState) {
        s.hover_node = None;
        s.hover_dir = DockDir::None;

        // Floating spaces left with one window (or none) dissolve back into a plain window.
        let mut i = 0;
        while i < s.spaces.len() {
            let sp = &s.spaces[i];
            if sp.floating && sp.count_windows(Some(sp.root), 0) <= 1 {
                let mut left = Vec::new();
                sp.collect_windows(Some(sp.root), &mut left, 0);
                if let Some(h) = sp.host {
                    let (hp, hs) = (self.win(h).pos, self.win(h).size);
                    for wid in left {
                        if let Some(w) = self.find_window_by_id(wid) {
                            let w = self.win_mut(w);
                            w.pos = hp;
                            w.size = hs;
                        }
                    }
                }
                s.spaces.remove(i);
                continue;
            }
            i += 1;
        }

        // Interactive docking: a window being dragged by its title bar.
        let Some(mv) = self.moving_window else { return };
        {
            let m = self.win(mv);
            if m.flags.has(WindowFlags::NO_DOCKING) || m.kind != WindowKind::Regular { return; }
        }
        let mv_id = self.win(mv).id;
        if s.find_leaf_any(mv_id).is_some() { return; } // already docked (tab drag handles it)
        if s.spaces.iter().any(|sp| sp.floating && sp.host == Some(mv)) { return; } // moving a floating node
        if self.docking_with_shift && !self.input.key_shift() { return; }
        let mouse = self.input.mouse_pos;

        // Top-most window under the mouse, other than the one being dragged.
        let mut under: Option<WinIdx> = None;
        for &w in self.windows_z.iter().rev() {
            let wr = self.win(w);
            if w == mv || !wr.was_active || wr.dock_hidden || wr.kind == WindowKind::Child { continue; }
            if wr.outer_rect.contains(mouse) {
                under = Some(w);
                break;
            }
        }

        // Target: a leaf of a dock space under the mouse, or a floating window.
        let mut space: Option<usize> = None;
        let mut leaf: Option<usize> = None;
        for (si, sp) in s.spaces.iter().enumerate() {
            if !self.host_recent(sp) || sp.flags.has(DockNodeFlags::KEEP_ALIVE_ONLY) { continue; }
            if let Some(u) = under {
                if sp.host != Some(u) && sp.find_leaf_of(Some(sp.root), self.win(u).id, 0).is_none() { continue; } // occluded
            }
            if let Some(l) = sp.leaf_at(Some(sp.root), mouse, 0) {
                space = Some(si);
                leaf = Some(l);
                break;
            }
        }
        let mut float_target: Option<WinIdx> = None;
        if leaf.is_none() {
            if let Some(u) = under {
                let uw = self.win(u);
                if uw.kind == WindowKind::Regular && !uw.flags.has(WindowFlags::NO_DOCKING) && s.find_leaf_any(uw.id).is_none()
                    && class_ok(&self.win(mv).window_class, &uw.window_class)
                {
                    let is_host = s.spaces.iter().any(|sp| sp.host == Some(u));
                    if !is_host { float_target = Some(u); }
                }
            }
        }
        if leaf.is_none() && float_target.is_none() { return; }
        if let (Some(si), Some(_)) = (space, leaf) {
            if !class_ok(&self.win(mv).window_class, &s.spaces[si].cls) { return; }
        }

        let area = match (space, leaf) {
            (Some(si), Some(l)) => s.spaces[si].n(l).rect,
            _ => self.win(float_target.expect("float target")).outer_rect,
        };
        let allow_split = !space.is_some_and(|si| s.spaces[si].flags.has(DockNodeFlags::NO_DOCKING_SPLIT)) && !self.config.docking_no_split;
        let allow_center = !match (space, leaf) {
            (Some(si), Some(l)) => s.spaces[si].n(l).central && s.spaces[si].flags.has(DockNodeFlags::NO_DOCKING_OVER_CENTRAL_NODE),
            _ => false,
        };
        let hit = target_at(&area, mouse, allow_center, allow_split);
        let over = hit.is_some();
        let (dir, center) = hit.unwrap_or((DockDir::None, false));
        if self.input.is_mouse_down(MouseButton::Left) {
            if over {
                if let (Some(si), Some(l)) = (space, leaf) {
                    s.hover_node = Some((si, l));
                    s.hover_dir = dir;
                    s.hover_center = center;
                }
            }
            self.draw_compass(&area, allow_center, allow_split, over, dir, center);
            // docking_transparent_payload: the dragged window fades over a target.
            if over && self.config.docking_transparent_payload {
                for v in self.win_mut(mv).draw_list.vertices_mut() {
                    v.col = v.col.with_alpha(v.col.a() / 2);
                }
            }
        } else if over {
            // Released over a drop target: dock it.
            let d = if center { DockDir::None } else { dir };
            if let Some(ft) = float_target {
                if let Some(si) = self.make_floating_space(s, ft) {
                    let root_id = s.spaces[si].n(s.spaces[si].root).id;
                    let _ = self.dock_window_impl(s, mv_id, root_id, d);
                }
            } else if let (Some(si), Some(l)) = (space, leaf) {
                let lid = s.spaces[si].n(l).id;
                let _ = self.dock_window_impl(s, mv_id, lid, d);
            }
            self.moving_window = None;
            self.clear_active_id();
        }
    }

    /// Submitted from new_frame() once the frame is open: floating dock nodes
    /// own their host windows, so they exist even when the application submits
    /// none (`dock_begin_floating_hosts`).
    pub(crate) fn dock_begin_floating_hosts(&mut self) {
        let ids: Vec<Id> = match self.dock.as_deref() {
            Some(s) => s.spaces.iter().filter(|sp| sp.floating).map(|sp| sp.id).collect(),
            None => return,
        };
        for id in ids {
            let (place, pos, size, name) = {
                let Some(s) = self.dock.as_deref_mut() else { return };
                let Some(si) = s.find_space(id) else { continue };
                let sp = &mut s.spaces[si];
                let r = (sp.float_place, sp.float_pos, sp.float_size, sp.host_name.clone());
                sp.float_place = false;
                r
            };
            if place {
                self.set_next_window_pos(pos, Cond::Always);
                self.set_next_window_size(size);
            }
            self.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(0.0, 0.0));
            let _ = self.begin_with(&name, None,
                WindowFlags::NO_TITLE_BAR | WindowFlags::NO_COLLAPSE | WindowFlags::NO_SCROLLBAR
                    | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_DOCKING);
            self.pop_style_var();
            let _ = self.dock_space_ex(id, Vec2::ZERO, DockNodeFlags::NONE, None);
            self.end();
        }
    }

    /// Called by begin_window_ex for every regular window (`dock_apply_to_window`).
    /// Returns true when the window is docked (its rect comes from its leaf).
    pub(crate) fn dock_apply_to_window(&mut self, wi: WinIdx) -> bool {
        self.win_mut(wi).dock_hidden = false;
        if self.win(wi).kind != WindowKind::Regular { return false; }
        if self.win(wi).dock_id_request != Id::NONE {
            // set_next_window_dock_id()
            let req = self.win(wi).dock_id_request;
            self.win_mut(wi).dock_id_request = Id::NONE;
            let mut s = self.dock.take().unwrap_or_default();
            let wid = self.win(wi).id;
            if s.find_node_any(req).is_some() {
                let _ = self.dock_window_impl(&mut s, wid, req, DockDir::None);
            } else if let Some(si) = s.find_space(req) {
                let root_id = s.spaces[si].n(s.spaces[si].root).id;
                let _ = self.dock_window_impl(&mut s, wid, root_id, DockDir::None);
            }
            self.dock = Some(s);
        }
        let Some(s) = self.dock.as_deref() else { return false };
        let Some((si, ni)) = s.find_leaf_any(self.win(wi).id) else { return false };
        let sp = &s.spaces[si];
        if !self.host_recent(sp) || sp.flags.has(DockNodeFlags::KEEP_ALIVE_ONLY) {
            self.win_mut(wi).dock_hidden = true;
            return true;
        }
        let leaf = sp.n(ni);
        let th = self.leaf_tab_height(sp, leaf);
        let lrect = leaf.rect;
        let wid = self.win(wi).id;
        let idx = leaf.windows.iter().position(|&w| w == wid).map_or(leaf.windows.len() as i32, |p| p as i32);
        let hidden = idx != leaf.active;
        let host = sp.host;
        {
            let w = self.win_mut(wi);
            w.pos = Vec2::new(lrect.min.x, lrect.min.y + th);
            w.size = Vec2::new(lrect.width().max(16.0), (lrect.height() - th).max(16.0));
            w.flags = w.flags | WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE | WindowFlags::NO_MOVE
                | WindowFlags::NO_COLLAPSE | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS;
            w.collapsed = false;
            w.dock_hidden = hidden;
        }
        // Docked windows render right above their host (also in its viewport).
        if let Some(h) = host {
            let z = &mut self.windows_z;
            let hit = z.iter().position(|&x| x == h);
            let wit = z.iter().position(|&x| x == wi);
            if let (Some(hp), Some(wp)) = (hit, wit) {
                if wp < hp {
                    z.remove(wp);
                    let hp = z.iter().position(|&x| x == h).expect("host in z-order");
                    z.insert(hp + 1, wi);
                }
            }
        }
        true
    }

    // -----------------------------------------------------------------------
    // Dock space
    // -----------------------------------------------------------------------

    /// Draws a node and handles its splitter / tabs. Children are re-read after
    /// each recursion: a tab dragged out restructures the tree.
    fn draw_node(&mut self, s: &mut DockState, si: usize, n: Option<usize>, host: WinIdx, depth: i32) {
        let Some(n) = n else { return };
        if depth > MAX_DEPTH { return; }
        if s.spaces.get(si).is_none_or(|sp| sp.nodes.get(n).is_none_or(|x| x.is_none())) { return; }
        let st_frame_padding = self.style.frame_padding;
        let st_tab_rounding = self.style.tab_rounding;
        if !s.spaces[si].n(n).leaf() {
            // Splitter between the two children.
            let (gap, h, nid, nrect) = {
                let sp = &s.spaces[si];
                let node = sp.n(n);
                let (a, b) = (sp.n(node.a.expect("a")), sp.n(node.b.expect("b")));
                let h = horizontal(node.split);
                let gap = if h {
                    Rect::new(Vec2::new(a.rect.max.x, node.rect.min.y), Vec2::new(b.rect.min.x, node.rect.max.y))
                } else {
                    Rect::new(Vec2::new(node.rect.min.x, a.rect.max.y), Vec2::new(node.rect.max.x, b.rect.min.y))
                };
                (gap, h, node.id, node.rect)
            };
            if !s.spaces[si].flags.has(DockNodeFlags::NO_RESIZE) {
                let mut hit = gap;
                hit.expand(2.0);
                let sid = hash_str("#split", nid);
                self.item_add(sid, hit);
                let (_, hov, held) = self.button_behavior(hit, sid, ButtonFlags::NONE);
                if hov || held { self.mouse_cursor = if h { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS }; }
                if held {
                    let t = if h {
                        (self.input.mouse_pos.x - nrect.min.x) / nrect.width().max(1.0)
                    } else {
                        (self.input.mouse_pos.y - nrect.min.y) / nrect.height().max(1.0)
                    };
                    let sp = &mut s.spaces[si];
                    sp.nm(n).ratio = t.clamp(0.05, 0.95);
                    sp.layout(n, 0);
                }
                if hov || held {
                    let c = self.style_color(if held { StyleColor::SeparatorActive } else { StyleColor::SeparatorHovered }, 1.0);
                    self.win_mut(host).draw_list.add_rect_filled(gap.min, gap.max, c);
                }
            }
            let a = s.spaces[si].n(n).a;
            self.draw_node(s, si, a, host, depth + 1);
            // The tree may have changed (a tab dragged out): re-read the node.
            if s.spaces.get(si).is_none_or(|sp| sp.nodes.get(n).is_none_or(|x| x.is_none())) { return; }
            let b = s.spaces[si].n(n).b;
            self.draw_node(s, si, b, host, depth + 1);
            return;
        }
        // Leaf: background + tab strip.
        let (passthru, nrect, nid) = {
            let sp = &s.spaces[si];
            let node = sp.n(n);
            (node.central && sp.flags.has(DockNodeFlags::PASSTHRU_CENTRAL_NODE), node.rect, node.id)
        };
        if !passthru {
            let c = self.style_color(StyleColor::DockingEmptyBg, 1.0);
            self.win_mut(host).draw_list.add_rect_filled(nrect.min, nrect.max, c);
        }
        if s.spaces[si].n(n).windows.is_empty() { return; }
        let th = self.leaf_tab_height(&s.spaces[si], s.spaces[si].n(n));
        {
            let node = s.spaces[si].nm(n);
            node.active = node.active.clamp(0, node.windows.len() as i32 - 1);
        }
        if th <= 0.0 { return; }
        let strip = Rect::new(nrect.min, Vec2::new(nrect.max.x, nrect.min.y + th));
        let c = self.style_color(StyleColor::TitleBg, 1.0);
        self.win_mut(host).draw_list.add_rect_filled(strip.min, strip.max, c);
        let mut x = strip.min.x;
        let count = s.spaces[si].n(n).windows.len() as i32;
        let floating = s.spaces[si].floating;
        let sp_host = s.spaces[si].host;
        let no_undock = s.spaces[si].flags.has(DockNodeFlags::NO_UNDOCKING);
        for i in 0..count {
            let wid = s.spaces[si].n(n).windows[i as usize];
            let w = self.find_window_by_id(wid);
            let label: String = match w { Some(w) => visible_label(&self.win(w).name).to_string(), None => "?".to_string() };
            let tw = self.calc_text_size_with(&label, false, 0.0).x + st_frame_padding.x * 2.0;
            let tab = Rect::new(Vec2::new(x, strip.min.y + 2.0), Vec2::new((x + tw).min(strip.max.x), strip.max.y));
            x += tw + 1.0;
            let tid = hash_int(i, hash_str("#tab", nid));
            self.item_add(tid, tab);
            let (pressed, hov, held) = self.button_behavior(tab, tid, ButtonFlags::PRESSED_ON_CLICK);
            if pressed {
                s.spaces[si].nm(n).active = i;
                if let Some(w) = w { self.focus_window(Some(w)); }
            }
            // Dragging a tab away undocks the window and starts moving it.
            if held && !no_undock && (self.input.mouse_pos.y - strip.center().y).abs() > th * 1.5 {
                if let Some(w) = w {
                    s.remove_window(wid);
                    let mp = self.input.mouse_pos;
                    let mid = {
                        let win = self.win_mut(w);
                        win.pos = mp - Vec2::new(tw * 0.5, th * 0.5);
                        win.size = Vec2::new(win.size.x.max(240.0), win.size.y.max(160.0));
                        win.move_id
                    };
                    self.set_active_id(mid, Some(w));
                    self.moving_window = Some(w);
                    self.focus_window(Some(w));
                    return; // tree changed: stop drawing this leaf
                }
            }
            let active = s.spaces[si].n(n).active;
            let sel = i == active;
            let c = if sel { StyleColor::TabActive } else if hov { StyleColor::TabHovered } else { StyleColor::Tab };
            let col = self.style_color(c, 1.0);
            let tcol = self.style_color(if sel { StyleColor::Text } else { StyleColor::TextDisabled }, 1.0);
            let font = self.current_font_index;
            let atlas = &self.font_atlas;
            let dl = &mut self.windows[host.get()].as_deref_mut().expect("stale window index").draw_list;
            dl.add_rect_filled_with(tab.min, tab.max, col, st_tab_rounding, DrawFlags::ROUND_CORNERS_TOP);
            dl.push_clip_rect(tab);
            dl.add_text_font(atlas, font, Vec2::new(tab.min.x + st_frame_padding.x, tab.min.y + st_frame_padding.y - 1.0), tcol,
                label.as_bytes(), 0.0);
            dl.pop_clip_rect();
        }
        // Floating node: the empty part of the strip moves the whole node.
        if floating && x < strip.max.x {
            if let Some(sh) = sp_host {
                let grab = Rect::new(Vec2::new(x, strip.min.y), strip.max);
                let gid = hash_str("#move", nid);
                self.item_add(gid, grab);
                let (_, _hov, held) = self.button_behavior(grab, gid, ButtonFlags::PRESSED_ON_CLICK);
                if held && self.moving_window != Some(sh) {
                    let mid = self.win(sh).move_id;
                    self.set_active_id(mid, Some(sh));
                    self.moving_window = Some(sh);
                    self.focus_window(Some(sh));
                }
            }
        }
    }

    /// Dock space with an explicit ID (several per context), flags and class.
    /// Returns the root node ID (`NONE` outside a window).
    pub fn dock_space_ex(&mut self, dockspace_id: Id, size: Vec2, flags: DockNodeFlags, window_class: Option<&WindowClass>) -> Id {
        let Some(w) = self.current_window_for_items() else { return Id::NONE };
        if dockspace_id == Id::NONE { return Id::NONE; }
        let mut s = self.dock.take().unwrap_or_default();
        let r = self.dock_space_impl(&mut s, w, dockspace_id, size, flags, window_class);
        self.dock = Some(s);
        r
    }

    fn dock_space_impl(&mut self, s: &mut DockState, w: WinIdx, dockspace_id: Id, size: Vec2, flags: DockNodeFlags,
                       window_class: Option<&WindowClass>) -> Id {
        let si = match s.find_space(dockspace_id) {
            Some(si) => si,
            None => {
                if s.spaces.len() >= MAX_SPACES { return Id::NONE; }
                // A legacy single-space layout loaded before this space existed is adopted here.
                let mut found = None;
                if s.pending_default != Id::NONE {
                    found = s.find_space(s.pending_default);
                    if let Some(si) = found {
                        let sp = &mut s.spaces[si];
                        sp.id = dockspace_id;
                        let root = sp.root;
                        sp.nm(root).id = dockspace_id;
                    }
                    s.pending_default = Id::NONE;
                }
                match found {
                    Some(si) => si,
                    None => s.create_space(dockspace_id),
                }
            }
        };
        {
            let sp = &mut s.spaces[si];
            if !sp.floating { sp.flags = flags; }
            if let Some(wc) = window_class { sp.cls = *wc; }
            if sp.cls.dock_node_flags_override_set != 0 { sp.flags |= DockNodeFlags(sp.cls.dock_node_flags_override_set); }
        }
        let avail = self.get_content_region_avail();
        let sz = Vec2::new(if size.x > 0.0 { size.x } else { avail.x.max(32.0) }, if size.y > 0.0 { size.y } else { avail.y.max(32.0) });
        let cursor = self.win(w).cursor;
        let r = Rect::new(cursor, cursor + sz);
        self.item_size(sz, -1.0);
        let frame = self.frame_count;
        let (root_id, keep_alive) = {
            let sp = &mut s.spaces[si];
            let root = sp.root;
            sp.nm(root).rect = r;
            sp.host = Some(w);
            sp.host_frame = frame;
            (sp.n(root).id, sp.flags.has(DockNodeFlags::KEEP_ALIVE_ONLY))
        };
        if keep_alive { return root_id; }
        self.win_mut(w).flags |= WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS; // docked windows stay above the host
        let root = s.spaces[si].root;
        s.spaces[si].layout(root, 0);
        if !s.spaces[si].n(root).leaf() && !s.spaces[si].flags.has(DockNodeFlags::PASSTHRU_CENTRAL_NODE) {
            let c = self.style_color(StyleColor::DockingEmptyBg, 1.0);
            self.win_mut(w).draw_list.add_rect_filled(r.min, r.max, c);
        }
        self.draw_node(s, si, Some(root), w, 0);
        root_id
    }

    /// Dock space inside the current window. Returns the root node ID.
    ///
    /// Uses `size = Vec2::ZERO`; [`dock_space_with`](Self::dock_space_with) takes every argument.
    pub fn dock_space(&mut self) -> Id { self.dock_space_with(Vec2::ZERO) }
    /// [`dock_space`](Self::dock_space) with every argument.
    ///
    /// Dock space inside the current window. Returns the root node ID.
    pub fn dock_space_with(&mut self, size: Vec2) -> Id {
        let Some(w) = self.current_window_for_items() else { return Id::NONE };
        let id = hash_str("##DockSpace", self.win(w).id);
        self.dock_space_ex(id, size, DockNodeFlags::NONE, None)
    }

    /// Dock space covering a viewport (`None`: the main viewport).
    pub fn dock_space_over_viewport_ex(&mut self, dockspace_id: Id, viewport_id: Option<Id>, flags: DockNodeFlags,
                                       window_class: Option<&WindowClass>) -> Id {
        let vp = match viewport_id {
            Some(id) => self.find_viewport_by_id(id).map(|v| (v.id, v.work_pos, v.work_size)),
            None => {
                let v = self.get_main_viewport();
                Some((v.id, v.work_pos, v.work_size))
            }
        };
        match vp {
            Some((_, wp, ws)) if ws.x > 0.0 && ws.y > 0.0 => {
                self.set_next_window_pos(wp, Cond::Always);
                self.set_next_window_size(ws);
            }
            _ => {
                let top = self.main_menu_bar_height;
                self.set_next_window_pos(Vec2::new(0.0, top), Cond::Always);
                self.set_next_window_size(Vec2::new(self.display_size.x, self.display_size.y - top));
            }
        }
        if let Some((vid, _, _)) = vp { self.set_next_window_viewport(vid); }
        self.push_style_var_vec2(StyleVar::WindowPadding, Vec2::new(0.0, 0.0));
        let _ = self.begin_with("##DockSpaceViewport", None,
            WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE | WindowFlags::NO_MOVE | WindowFlags::NO_COLLAPSE
                | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_DOCKING
                | WindowFlags::NO_SCROLLBAR | WindowFlags::NO_BACKGROUND);
        self.pop_style_var();
        let host = self.current_window_for_items();
        let id = if dockspace_id != Id::NONE {
            dockspace_id
        } else {
            match host {
                Some(h) => hash_str("##DockSpace", self.win(h).id),
                None => hash_str("##DockSpaceViewport", Id::NONE),
            }
        };
        let root = self.dock_space_ex(id, Vec2::ZERO, flags, window_class);
        self.end();
        // Keep the viewport host at the very bottom of the z-order.
        if let Some(h) = self.find_window_by_name("##DockSpaceViewport") {
            if let Some(p) = self.windows_z.iter().position(|&x| x == h) {
                if p != 0 {
                    self.windows_z.remove(p);
                    self.windows_z.insert(0, h);
                }
            }
        }
        root
    }

    /// Dock space over the main viewport with an ID, flags and class.
    pub fn dock_space_over_viewport_with(&mut self, dockspace_id: Id, flags: DockNodeFlags, window_class: Option<&WindowClass>) -> Id {
        self.dock_space_over_viewport_ex(dockspace_id, None, flags, window_class)
    }

    /// Full-screen dock space below the main menu bar (one-liner).
    pub fn dock_space_over_viewport(&mut self) -> Id { self.dock_space_over_viewport_with(Id::NONE, DockNodeFlags::NONE, None) }

    // -----------------------------------------------------------------------
    // Programmatic API
    // -----------------------------------------------------------------------

    /// ID used by docking for a window name (same as the window's own ID).
    pub fn get_window_id(window_name: &str) -> Id { hash_str(window_name, Id::NONE) }

    fn dock_window_impl(&mut self, s: &mut DockState, window_id: Id, node_id: Id, dir: DockDir) -> bool {
        if window_id == Id::NONE { return false; }
        let Some((tsi, tni)) = s.find_node_any(node_id) else { return false };
        // A host can't dock into itself.
        for sp in &s.spaces {
            if sp.floating {
                if let Some(h) = sp.host {
                    if self.win(h).id == window_id { return false; }
                }
            }
        }
        // Docking into a split node targets its first leaf.
        let mut target = tni;
        while !s.spaces[tsi].n(target).leaf() { target = s.spaces[tsi].n(target).a.expect("a"); }
        if s.spaces[tsi].find_leaf_of(Some(s.spaces[tsi].root), window_id, 0) == Some(target) && dir == DockDir::None { return true; }
        let target_id = s.spaces[tsi].n(target).id;
        s.remove_window(window_id);
        // The tree may have been restructured.
        let t = s.find_node_any(target_id).or_else(|| s.find_node_any(node_id));
        let Some((tsi, tni)) = t else { return false };
        let mut target = tni;
        while !s.spaces[tsi].n(target).leaf() { target = s.spaces[tsi].n(target).a.expect("a"); }
        let tn = s.spaces[tsi].n(target);
        if dir == DockDir::None || (tn.windows.is_empty() && !tn.central) {
            let tn = s.spaces[tsi].nm(target);
            tn.windows.push(window_id);
            tn.active = tn.windows.len() as i32 - 1;
        } else {
            let (nl, _) = s.split_leaf(tsi, target, if dir == DockDir::None { DockDir::Right } else { dir }, 0.5);
            s.spaces[tsi].nm(nl).windows.push(window_id);
        }
        if let Some(w) = self.find_window_by_id(window_id) { self.focus_window(Some(w)); }
        true
    }

    /// Dock a window into `node_id` (dir `None` = as a tab, otherwise split that way).
    ///
    /// Uses `dir = DockDir::None`; [`dock_window_with`](Self::dock_window_with) takes every argument.
    pub fn dock_window(&mut self, window_id: Id, node_id: Id) -> bool { self.dock_window_with(window_id, node_id, DockDir::None) }
    /// [`dock_window`](Self::dock_window) with every argument.
    ///
    /// Dock a window into `node_id` (dir `None` = as a tab, otherwise split that way).
    pub fn dock_window_with(&mut self, window_id: Id, node_id: Id, dir: DockDir) -> bool {
        let mut s = self.dock.take().unwrap_or_default();
        let r = self.dock_window_impl(&mut s, window_id, node_id, dir);
        self.dock = Some(s);
        r
    }

    /// Dock a window, by name, into `node_id`.
    pub fn dock_window_by_name(&mut self, window_name: &str, node_id: Id, dir: DockDir) -> bool {
        self.dock_window_with(Context::get_window_id(window_name), node_id, dir)
    }

    /// Takes a window out of its dock node.
    pub fn undock_window(&mut self, window_id: Id) -> bool {
        let Some(s) = self.dock.as_deref_mut() else { return false };
        if s.find_leaf_any(window_id).is_none() { return false; }
        s.remove_window(window_id);
        true
    }

    /// Is the window docked somewhere?
    pub fn is_window_docked(&self, window_id: Id) -> bool {
        self.dock.as_deref().is_some_and(|s| s.find_leaf_any(window_id).is_some())
    }

    /// Rectangle of a dock node (empty when unknown).
    pub fn get_dock_node_rect(&self, node_id: Id) -> Rect {
        let Some(s) = self.dock.as_deref() else { return Rect::default() };
        match s.find_node_any(node_id) {
            Some((si, ni)) => s.spaces[si].n(ni).rect,
            None => Rect::default(),
        }
    }

    /// Sets the ratio of a split node (clamped to 0.05..0.95).
    pub fn dock_set_split_ratio(&mut self, node_id: Id, ratio: f32) {
        let Some(s) = self.dock.as_deref_mut() else { return };
        if let Some((si, ni)) = s.find_node_any(node_id) {
            let sp = &mut s.spaces[si];
            if !sp.n(ni).leaf() && ratio.is_finite() {
                sp.nm(ni).ratio = ratio.clamp(0.05, 0.95);
                sp.layout(ni, 0);
            }
        }
    }

    /// Split a leaf node; returns (new node at `dir`, remaining node).
    pub fn dock_builder_split(&mut self, node_id: Id, dir: DockDir, ratio: f32) -> Option<(Id, Id)> {
        let s = self.dock.get_or_insert_with(Box::default);
        let (si, ni) = s.find_node_any(node_id)?;
        if !s.spaces[si].n(ni).leaf() || dir == DockDir::None || !ratio.is_finite() { return None; }
        let (nl, ol) = s.split_leaf(si, ni, dir, ratio.clamp(0.05, 0.95));
        Some((s.spaces[si].n(nl).id, s.spaces[si].n(ol).id))
    }

    /// Clears every dock space (windows float again); floating spaces go away.
    pub fn dock_builder_clear(&mut self) {
        let s = self.dock.get_or_insert_with(Box::default);
        for sp in &mut s.spaces {
            let r = sp.n(sp.root).rect;
            let mut root = DockNode::new(sp.id);
            root.central = !sp.floating;
            root.rect = r;
            sp.nodes = vec![Some(root)];
            sp.free.clear();
            sp.root = 0;
        }
        s.spaces.retain(|sp| !sp.floating);
    }

    /// Drops the docking state.
    pub fn dock_shutdown(&mut self) { self.dock = None; }

    /// Dock the next window into a node (cond: Always / Once / FirstUseEver / Appearing).
    ///
    /// Uses `cond = Cond::Always`; [`set_next_window_dock_id_with`](Self::set_next_window_dock_id_with) takes every argument.
    pub fn set_next_window_dock_id(&mut self, dock_id: Id) { self.set_next_window_dock_id_with(dock_id, Cond::Always) }
    /// [`set_next_window_dock_id`](Self::set_next_window_dock_id) with every argument.
    ///
    /// Dock the next window into a node (cond: Always / Once / FirstUseEver / Appearing).
    pub fn set_next_window_dock_id_with(&mut self, dock_id: Id, cond: Cond) {
        self.next_window_dock_id = dock_id;
        self.next_window_dock_cond = cond;
        self.next_window_dock_set = dock_id != Id::NONE;
    }

    /// Class of the next window (`None`: the default class).
    pub fn set_next_window_class(&mut self, window_class: Option<&WindowClass>) {
        self.next_window_class = window_class.copied().unwrap_or_default();
        self.next_window_class_set = true;
    }

    /// Leaf node the current window is docked in (`NONE` when floating).
    pub fn get_window_dock_id(&self) -> Id {
        let (Some(s), Some(cw)) = (self.dock.as_deref(), self.current_window) else { return Id::NONE };
        let w = self.win(cw);
        let id = match w.root { Some(r) => self.win(r).id, None => w.id };
        match s.find_leaf_any(id) {
            Some((si, ni)) => s.spaces[si].n(ni).id,
            None => Id::NONE,
        }
    }

    /// Is the current window the host of a floating dock node?
    pub fn is_window_dock_floating_host(&self) -> bool {
        let (Some(s), Some(cw)) = (self.dock.as_deref(), self.current_window) else { return false };
        s.spaces.iter().any(|sp| sp.floating && sp.host == Some(cw))
    }

    /// Docking only while Shift is held (1.x ConfigDockingWithShift).
    pub fn set_docking_with_shift(&mut self, on: bool) { self.docking_with_shift = on; }

    // -----------------------------------------------------------------------
    // Serialization: one line per node, depth-first, 64-bit IDs in hex.
    //   D <space-id> <flags-hex> <floating 0/1> [<x> <y> <w> <h>]   starts a dock space
    //   S <node-id> <dir> <ratio>                                   split
    //   L <node-id> <active> <window-id> ...                        leaf
    //   C <node-id> <active> <window-id> ...                        central leaf
    // A layout without D lines (single-space format of earlier 2.0 builds) is
    // adopted by the next dock_space() that has no stored layout.
    // Parsing is iterative and bounded (depth <= 32, <= 4096 nodes, <= 256 spaces).
    // -----------------------------------------------------------------------

    /// The dock layout as text (also written to the ini file).
    pub fn dock_layout_to_string(&self) -> String {
        let mut out = String::new();
        let Some(s) = self.dock.as_deref() else { return out };
        for sp in &s.spaces {
            if sp.floating {
                let (p, z) = match sp.host {
                    Some(h) => (self.win(h).pos, self.win(h).size),
                    None => (sp.float_pos, sp.float_size),
                };
                out += &sprintf("D %016llx %x 1 %.1f %.1f %.1f %.1f\n", &[
                    Arg::U(sp.id.0), Arg::U(sp.flags.bits() as u64), Arg::F(p.x as f64), Arg::F(p.y as f64),
                    Arg::F(z.x as f64), Arg::F(z.y as f64),
                ]);
            } else {
                out += &sprintf("D %016llx %x 0\n", &[Arg::U(sp.id.0), Arg::U(sp.flags.bits() as u64)]);
            }
            serialize(sp, sp.root, &mut out, 0);
        }
        out
    }

    /// Restores a layout written by [`Context::dock_layout_to_string`]; malformed
    /// text keeps the current layout.
    pub fn dock_layout_from_string(&mut self, text: &str) {
        let s = self.dock.get_or_insert_with(Box::default);
        let Some(lines) = parse_layout_lines(text) else { return };
        if lines.is_empty() { return; }

        // Build every space first; only replace the current layout if all parse.
        let mut built: Vec<DockSpace> = Vec::new();
        let mut max_id = 0u64;
        let mut idx = 0usize;
        let legacy = lines[0].kind != b'D';
        while idx < lines.len() {
            let mut sp = DockSpace::with_root(Id::NONE, DockNode::new(Id::NONE));
            sp.nodes.clear();
            if !legacy {
                let d = &lines[idx];
                idx += 1;
                if d.kind != b'D' || built.len() >= MAX_SPACES { return; }
                sp.id = Id(d.id);
                sp.flags = DockNodeFlags(d.flags);
                sp.floating = d.floating;
                if sp.floating {
                    sp.host_name = floating_host_name(Id(d.id));
                    sp.float_pos = Vec2::new(d.geo[0], d.geo[1]);
                    sp.float_size = Vec2::new(d.geo[2].clamp(32.0, 16384.0), d.geo[3].clamp(32.0, 16384.0));
                    sp.float_place = true;
                }
                max_id = max_id.max(d.id & 0x0FFF_FFFF_FFFF_FFFF);
            } else {
                sp.id = Id(lines[0].id); // adopted by the next dock_space()
            }
            // One tree, iteratively with an explicit stack.
            let mut stack: Vec<(usize, i32)> = Vec::new();
            let mut root: Option<usize> = None;
            while idx < lines.len() {
                let ln = &lines[idx];
                if ln.kind == b'D' {
                    if root.is_none() || !stack.is_empty() { return; }
                    break;
                }
                idx += 1;
                let mut n = DockNode::new(Id(ln.id));
                max_id = max_id.max(ln.id & 0x0FFF_FFFF_FFFF_FFFF);
                if ln.kind == b'S' {
                    n.split = DockDir::from_u32(ln.dir);
                    n.ratio = ln.ratio;
                } else {
                    n.windows = ln.wins.iter().map(|&w| Id(w)).collect();
                    n.active = ln.active;
                    n.central = ln.kind == b'C';
                }
                let raw;
                if root.is_none() {
                    raw = sp.alloc(n);
                    root = Some(raw);
                } else {
                    let Some(&(parent, filled)) = stack.last() else { return }; // a second root without a D line
                    n.parent = Some(parent);
                    raw = sp.alloc(n);
                    if filled == 0 { sp.nm(parent).a = Some(raw); } else { sp.nm(parent).b = Some(raw); }
                    let top = stack.last_mut().expect("stack");
                    top.1 += 1;
                    if top.1 == 2 { stack.pop(); }
                }
                if ln.kind == b'S' {
                    if stack.len() >= MAX_DEPTH as usize { return; }
                    stack.push((raw, 0));
                }
                if stack.is_empty() { break; }
            }
            let Some(root) = root else { return };
            if !stack.is_empty() { return; } // truncated input: keep current layout
            if legacy && idx < lines.len() { return; }
            sp.root = root;
            built.push(sp);
        }

        // Keep the rects / hosts of spaces that survive so the next frame is stable.
        for nsp in &mut built {
            if let Some(oi) = s.find_space(nsp.id) {
                let old = &s.spaces[oi];
                let r = old.n(old.root).rect;
                let root = nsp.root;
                nsp.nm(root).rect = r;
                if !nsp.floating {
                    nsp.host = old.host;
                    nsp.host_frame = old.host_frame;
                }
                nsp.cls = old.cls;
            }
            let root = nsp.root;
            nsp.layout(root, 0);
        }
        s.spaces = built;
        s.pending_default = if legacy { s.spaces[0].id } else { Id::NONE };
        s.next_id = s.next_id.max(max_id + 1);
    }
}

fn serialize(sp: &DockSpace, n: usize, out: &mut String, depth: i32) {
    if depth > MAX_DEPTH { return; }
    let node = sp.n(n);
    if !node.leaf() {
        out.push_str(&sprintf("S %016llx %u %.4f\n", &[Arg::U(node.id.0), Arg::U(node.split as u64), Arg::F(node.ratio as f64)]));
        serialize(sp, node.a.expect("a"), out, depth + 1);
        serialize(sp, node.b.expect("b"), out, depth + 1);
        return;
    }
    out.push(if node.central { 'C' } else { 'L' });
    out.push_str(&sprintf(" %016llx %d", &[Arg::U(node.id.0), Arg::I(node.active as i64)]));
    for w in &node.windows {
        out.push_str(&sprintf(" %016llx", &[Arg::U(w.0)]));
    }
    out.push('\n');
}

struct LayoutLine {
    kind: u8,
    id: u64,
    dir: u32,
    ratio: f32,
    active: i32,
    wins: Vec<u64>,
    flags: u32,
    floating: bool,
    geo: [f32; 4],
}

/// `std::from_chars` for an unsigned integer in `base` at the start of `s`:
/// (value, bytes used); None when no digit (or overflow).
fn from_chars_u64(s: &[u8], base: u32) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    let mut n = 0;
    while n < s.len() {
        let Some(d) = (s[n] as char).to_digit(base) else { break };
        v = v.checked_mul(base as u64)?.checked_add(d as u64)?;
        n += 1;
    }
    if n == 0 { None } else { Some((v, n)) }
}

fn from_chars_i32(s: &[u8]) -> Option<(i32, usize)> {
    let (neg, start) = if s.first() == Some(&b'-') { (true, 1) } else { (false, 0) };
    let (v, n) = from_chars_u64(&s[start..], 10)?;
    let v = if neg { -(v as i64) } else { v as i64 };
    if v < i32::MIN as i64 || v > i32::MAX as i64 { return None; }
    Some((v as i32, start + n))
}

fn from_chars_f64(s: &[u8]) -> Option<(f64, usize)> {
    crate::core::number_format::from_chars_f64_prefix(std::str::from_utf8(s).ok()?)
}

/// Splits and parses the layout text; `None` when malformed (keep the current layout).
fn parse_layout_lines(text: &str) -> Option<Vec<LayoutLine>> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() && lines.len() < 4096 {
        let eol = bytes[pos..].iter().position(|&c| c == b'\n').map_or(bytes.len(), |e| pos + e);
        let l = &bytes[pos..eol];
        pos = eol + 1;
        if l.len() < 3 { continue; }
        let mut ln = LayoutLine { kind: l[0], id: 0, dir: 0, ratio: 0.5, active: 0, wins: Vec::new(), flags: 0, floating: false, geo: [0.0; 4] };
        let e = l.len();
        let mut p = 2usize;
        let skip = |p: &mut usize| { while *p < e && l[*p] == b' ' { *p += 1; } };
        let next = |p: &mut usize| {
            while *p < e && l[*p] != b' ' { *p += 1; }
            while *p < e && l[*p] == b' ' { *p += 1; }
        };
        let (id, _) = from_chars_u64(&l[p..], 16)?; // malformed: keep current layout
        ln.id = id;
        next(&mut p);
        match ln.kind {
            b'D' => {
                let (fl, _) = from_chars_u64(&l[p..], 16)?;
                if fl > u32::MAX as u64 { return None; }
                ln.flags = fl as u32;
                next(&mut p);
                let fl = from_chars_u64(&l[p..], 10).filter(|&(v, _)| v <= u32::MAX as u64).map_or(0, |(v, _)| v);
                ln.floating = fl != 0;
                for g in ln.geo.iter_mut() {
                    next(&mut p);
                    let mut v = match from_chars_f64(&l[p..]) { Some((v, _)) if v.is_finite() => v, _ => 0.0 };
                    v = v.clamp(-1.0e6, 1.0e6);
                    *g = v as f32;
                }
            }
            b'S' => {
                ln.dir = from_chars_u64(&l[p..], 10).filter(|&(v, _)| v <= u32::MAX as u64).map_or(0, |(v, _)| v as u32);
                next(&mut p);
                let mut r = from_chars_f64(&l[p..]).map_or(0.5, |(v, _)| v);
                if !r.is_finite() { r = 0.5; }
                ln.ratio = r.clamp(0.05, 0.95) as f32;
                if ln.dir < 1 || ln.dir > 4 { return None; }
            }
            b'L' | b'C' => {
                ln.active = from_chars_i32(&l[p..]).map_or(0, |(v, _)| v);
                while p < e && l[p] != b' ' { p += 1; }
                while p < e && ln.wins.len() < 256 {
                    skip(&mut p);
                    match from_chars_u64(&l[p..], 16) {
                        Some((w, used)) => {
                            ln.wins.push(w);
                            p += used;
                        }
                        None => break,
                    }
                }
            }
            _ => return None,
        }
        lines.push(ln);
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        f(ctx);
        ctx.render();
    }

    #[test]
    fn builder_split_and_dock() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut root = Id::NONE;
        frame(&mut ctx, |c| { root = c.dock_space_over_viewport(); });
        assert!(root.is_valid());
        let (left, right) = ctx.dock_builder_split(root, DockDir::Left, 0.25).expect("split");
        assert!(ctx.dock_window_by_name("Tools", left, DockDir::None));
        assert!(ctx.dock_window_by_name("Scene", right, DockDir::None));
        for _ in 0..2 {
            frame(&mut ctx, |c| {
                c.dock_space_over_viewport();
                c.begin("Tools");
                c.text("tools");
                c.end();
                c.begin("Scene");
                c.text("scene");
                c.end();
            });
        }
        assert!(ctx.is_window_docked(Context::get_window_id("Tools")));
        let lr = ctx.get_dock_node_rect(left);
        let rr = ctx.get_dock_node_rect(right);
        assert!(lr.width() > 0.0 && rr.width() > lr.width());
        assert!(lr.min.x >= 0.0 && lr.min.x <= 1.0, "left node starts at the host's content edge");
        // The layout round-trips through text.
        let text = ctx.dock_layout_to_string();
        assert!(text.starts_with("D "));
        ctx.dock_layout_from_string(&text);
        assert_eq!(ctx.dock_layout_to_string(), text);
        assert!(ctx.undock_window(Context::get_window_id("Tools")));
        assert!(!ctx.is_window_docked(Context::get_window_id("Tools")));
    }

    #[test]
    fn malformed_layout_is_ignored() {
        let mut ctx = Context::new();
        ctx.dock_layout_from_string("D 00000000000000aa 0 0\nS 0000000000000001 9 0.5\n");
        assert_eq!(ctx.dock_layout_to_string(), "");
        ctx.dock_layout_from_string("X nonsense\n");
        assert_eq!(ctx.dock_layout_to_string(), "");
        let good = "D 00000000000000aa 0 0\nS 0000000000000001 1 0.2500\nL 0000000000000002 0 0000000000000010\nC 0000000000000003 0\n";
        ctx.dock_layout_from_string(good);
        assert_eq!(ctx.dock_layout_to_string(), good);
        // Truncated: keeps the good one.
        ctx.dock_layout_from_string("D 00000000000000bb 0 0\nS 0000000000000004 1 0.5\n");
        assert_eq!(ctx.dock_layout_to_string(), good);
    }
}
