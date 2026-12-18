//! Node graphs (port of `src/widgets/vg_node_graph.vg`,
//! `src/widgets/vg_node_graph_im.vg` and `include/vangui/widgets/vg_node_graph.h`).
//!
//! Two editors:
//! * [`Context::node_graph`] edits a graph the caller keeps in a
//!   [`NodeGraphIO`] (nodes, links, pan / zoom).
//! * The immediate-mode graph (1.x `BeginNodeGraph` / `BeginNode` /
//!   `NodePin` / `NodeLink`): the caller submits nodes and links every frame;
//!   a [`NodeGraphHandle`] keeps only the view and the interaction state.
//!
//! ```ignore
//! let graph = ctx.create_node_graph_context().unwrap();     // once
//! if ctx.begin_node_graph(Some("##graph"), graph) {
//!     ctx.node_link(0, 1, 1, 0);
//!     ctx.begin_node(0, Some(pos0));
//!     ctx.node_title("Source");
//!     let _ = ctx.node_pin(1, true, "Out");
//!     if let Some(p) = ctx.end_node() { pos0 = p; }
//!     ctx.end_node_graph();
//! }
//! if let Some((fn_, fp, tn, tp)) = ctx.is_link_created() { add_link(fn_, fp, tn, tp); }
//! ```
//!
//! C++ → Rust: `VgNodeGraphContext*` → [`NodeGraphHandle`] (a pointer that is
//! not one of this context's graphs is refused in C++; an unknown handle is
//! here); `begin_node(id, VgVec2* inout_pos)` → `begin_node(id, Option<Vec2>)`
//! and [`Context::end_node`] returns the position after this frame's drag
//! ([`Context::node`] wraps both around a closure); the out-parameters of the
//! queries are return values.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, ChildFlags, HoveredFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::{Key, MouseButton, MouseCursor};
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{length_sq, Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::vg_flags;
use crate::widgets::common::clampf_std;

// ===========================================================================
// Retained node graph
// ===========================================================================

/// A node of a [`NodeGraphIO`] (`VgNodeInfo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeInfo {
    pub id: i32,
    pub title: String,
    /// Graph space.
    pub pos: Vec2,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub selected: bool,
}

/// A link from an output port to an input port (`VgNodeLinkInfo`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NodeLinkInfo {
    pub from_node: i32,
    pub from_output: i32,
    pub to_node: i32,
    pub to_input: i32,
}

/// The caller's graph (`VgNodeGraphIO`); the editor mutates node positions,
/// links and the pan / zoom.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeGraphIO {
    pub nodes: Vec<NodeInfo>,
    pub links: Vec<NodeLinkInfo>,
    pub pan: Vec2,
    pub zoom: f32,
    pub selected_node: i32,
    pub hovered_node: i32,
    pub changed: bool,
}

impl Default for NodeGraphIO {
    fn default() -> Self {
        NodeGraphIO { nodes: Vec::new(), links: Vec::new(), pan: Vec2::ZERO, zoom: 1.0, selected_node: 0, hovered_node: 0, changed: false }
    }
}

vg_flags! {
    /// Retained node graph options (`VgNodeGraphFlags`).
    pub struct NodeGraphFlags: u32 {
        const NONE = 0;
        const PAN_WITH_LEFT_DRAG = 1 << 0;
        const NO_ZOOM = 1 << 1;
        const READ_ONLY = 1 << 2;
    }
}

/// Per-id state of the retained editor (`VgNodeGraphState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct NodeGraphState {
    pub last_frame: u64,
    /// Node id, 0 = none.
    pub drag_node: i32,
    pub dragging: bool,
    pub panning: bool,
    pub linking: bool,
    pub link_node: i32,
    pub link_port: i32,
    pub link_from_output: bool,
    #[allow(dead_code)]
    pub frame: u64,
}

impl Default for NodeGraphState {
    fn default() -> Self {
        NodeGraphState { last_frame: 0, drag_node: 0, dragging: false, panning: false, linking: false, link_node: 0, link_port: -1, link_from_output: true, frame: 0 }
    }
}

impl crate::core::enhance::LastFrame for NodeGraphState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

const NG_HEADER: f32 = 26.0;
const NG_ROW: f32 = 18.0;
const NG_PAD: f32 = 10.0;
const NG_PORT_R: f32 = 4.5;

fn ng_find(io: &NodeGraphIO, id: i32) -> Option<usize> { io.nodes.iter().position(|n| n.id == id) }

impl Context {
    fn ng_node_width(&self, node: &NodeInfo) -> f32 {
        let mut w = self.calc_text_size(&node.title).x + 24.0;
        for s in &node.inputs { w = maxf(w, self.calc_text_size(s).x + 40.0); }
        for s in &node.outputs { w = maxf(w, self.calc_text_size(s).x + 40.0); }
        clampf_std(w, 140.0, 280.0)
    }

    /// Draws and edits a node graph: drag nodes, pan (middle drag or empty
    /// space with PAN_WITH_LEFT_DRAG), zoom with the wheel, drag an output
    /// port onto an input to link, Delete to remove the selected node.
    /// Returns (and stores in `io.changed`) whether the graph changed.
    ///
    /// Uses `size = Vec2::ZERO`, `flags = NodeGraphFlags::NONE`; [`node_graph_with`](Self::node_graph_with) takes every argument.
    pub fn node_graph(&mut self, id: &str, io: &mut NodeGraphIO) -> bool { self.node_graph_with(id, io, Vec2::ZERO, NodeGraphFlags::NONE) }
    /// [`node_graph`](Self::node_graph) with every argument.
    ///
    /// Draws and edits a node graph: drag nodes, pan (middle drag or empty
    /// space with PAN_WITH_LEFT_DRAG), zoom with the wheel, drag an output
    /// port onto an input to link, Delete to remove the selected node.
    /// Returns (and stores in `io.changed`) whether the graph changed.
    pub fn node_graph_with(&mut self, id: &str, io: &mut NodeGraphIO, size: Vec2, flags: NodeGraphFlags) -> bool {
        let Some(win) = self.current_window_for_items() else { return false };
        let mut size = size;
        if size.x <= 0.0 { size.x = maxf(240.0, self.calc_item_width()); }
        if size.y <= 0.0 { size.y = 320.0; }
        let origin = self.win(win).cursor;
        let rect = Rect::new(origin, origin + size);
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let mut state = {
            let s = self.enh().node_graphs.entry(key).or_default();
            s.last_frame = frame;
            *s
        };
        self.item_size(size, -1.0);
        let seed = self.id_seed();
        let _ = self.item_add(hash_str("##ng_canvas", seed), rect);
        if self.is_clipped(rect) { return false; }

        io.zoom = clampf_std(io.zoom, 0.25, 2.5);
        let readonly = flags.intersects(NodeGraphFlags::READ_ONLY);
        let mouse = self.input.mouse_pos;
        let hovered = rect.contains(mouse) && self.hovered_window == Some(win);
        if hovered { self.mouse_cursor = MouseCursor::Arrow; }

        let to_screen = |pan: Vec2, zoom: f32, p: Vec2| Vec2::new(rect.min.x + (p.x + pan.x) * zoom, rect.min.y + (p.y + pan.y) * zoom);
        let to_graph = |pan: Vec2, zoom: f32, p: Vec2| Vec2::new((p.x - rect.min.x) / zoom - pan.x, (p.y - rect.min.y) / zoom - pan.y);
        let port_pos = |c: &Context, pan: Vec2, zoom: f32, node: &NodeInfo, output: bool, index: i32| {
            let w = c.ng_node_width(node);
            to_screen(pan, zoom, Vec2::new(node.pos.x + if output { w } else { 0.0 }, node.pos.y + NG_HEADER + NG_ROW * index as f32 + NG_ROW * 0.5))
        };

        // ---- Hit test ports ----
        let (mut hover_node, mut hover_port, mut hover_output) = (0i32, -1i32, false);
        if hovered {
            let mut best = NG_PORT_R * maxf(io.zoom, 0.6) + 3.0;
            best *= best;
            for node in &io.nodes {
                for i in 0..node.inputs.len() as i32 {
                    let d = length_sq(port_pos(self, io.pan, io.zoom, node, false, i) - mouse);
                    if d < best {
                        best = d;
                        hover_node = node.id;
                        hover_port = i;
                        hover_output = false;
                    }
                }
                for i in 0..node.outputs.len() as i32 {
                    let d = length_sq(port_pos(self, io.pan, io.zoom, node, true, i) - mouse);
                    if d < best {
                        best = d;
                        hover_node = node.id;
                        hover_port = i;
                        hover_output = true;
                    }
                }
            }
        }
        io.hovered_node = hover_node;

        // ---- Hit test nodes (top-most first) ----
        let mut hover_body = 0i32;
        if hovered {
            for node in io.nodes.iter().rev() {
                let w = self.ng_node_width(node);
                let n0 = to_screen(io.pan, io.zoom, node.pos);
                let rows = node.inputs.len().max(node.outputs.len());
                let nh = NG_HEADER + rows as f32 * NG_ROW + NG_PAD;
                let nr = Rect::new(n0, Vec2::new(n0.x + w * io.zoom, n0.y + nh * io.zoom));
                if nr.contains(mouse) {
                    hover_body = node.id;
                    break;
                }
            }
        }

        let lmb_clicked = self.input.is_mouse_clicked(MouseButton::Left);
        let lmb_down = self.input.is_mouse_down(MouseButton::Left);
        let lmb_released = self.input.is_mouse_released(MouseButton::Left);
        let mmb_clicked = self.input.is_mouse_clicked(MouseButton::Middle);
        let mmb_down = self.input.is_mouse_down(MouseButton::Middle);
        let mut changed = false;

        // ---- Zoom ----
        if hovered && !flags.intersects(NodeGraphFlags::NO_ZOOM) && self.input.scroll_delta.y != 0.0 {
            let before = to_graph(io.pan, io.zoom, mouse);
            io.zoom = clampf_std(io.zoom * 1.12f32.powf(self.input.scroll_delta.y), 0.25, 2.5);
            let after = to_graph(io.pan, io.zoom, mouse);
            io.pan += after - before;
        }

        // ---- Start interactions ----
        if !readonly {
            if hovered && lmb_clicked {
                if hover_node != 0 && hover_port >= 0 && hover_output {
                    state.linking = true;
                    state.link_node = hover_node;
                    state.link_port = hover_port;
                    state.link_from_output = true;
                } else if hover_body != 0 {
                    io.selected_node = hover_body;
                    state.drag_node = hover_body;
                    state.dragging = true;
                } else if flags.intersects(NodeGraphFlags::PAN_WITH_LEFT_DRAG) {
                    state.panning = true;
                } else {
                    io.selected_node = 0;
                }
            }
            if hovered && mmb_clicked { state.panning = true; }
        }

        // ---- Continue drags ----
        if state.panning {
            io.pan += self.input.mouse_delta / io.zoom;
            if !lmb_down && !mmb_down { state.panning = false; }
        }
        if state.dragging {
            if let Some(ni) = ng_find(io, state.drag_node) {
                if lmb_down {
                    let d = self.input.mouse_delta / io.zoom;
                    io.nodes[ni].pos += d;
                    changed = true;
                } else {
                    state.dragging = false;
                    state.drag_node = 0;
                }
            } else {
                state.dragging = false;
                state.drag_node = 0;
            }
        }

        // ---- Finish link ----
        if state.linking && lmb_released {
            if hover_node != 0 && hover_port >= 0 && !hover_output && (hover_node != state.link_node || hover_port != state.link_port) {
                let duplicate = io.links.iter().any(|l| {
                    l.from_node == state.link_node && l.from_output == state.link_port && l.to_node == hover_node && l.to_input == hover_port
                });
                if !duplicate {
                    io.links.push(NodeLinkInfo { from_node: state.link_node, from_output: state.link_port, to_node: hover_node, to_input: hover_port });
                    changed = true;
                }
            }
            state.linking = false;
            state.link_port = -1;
            state.link_node = 0;
        }
        if state.linking && !lmb_down {
            state.linking = false;
            state.link_port = -1;
            state.link_node = 0;
        }

        // ---- Delete selected node ----
        if !readonly && hovered && io.selected_node != 0 && (self.is_key_pressed(Key::Delete) || self.is_key_pressed(Key::Backspace)) {
            let doomed = io.selected_node;
            io.nodes.retain(|n| n.id != doomed);
            io.links.retain(|l| l.from_node != doomed && l.to_node != doomed);
            io.selected_node = 0;
            changed = true;
        }

        // Keep selection flags in sync for callers that only read them.
        let sel = io.selected_node;
        for n in &mut io.nodes { n.selected = n.id == sel; }

        // ---- Draw ----
        let t = DrawTarget::Window(win);
        let (wr, fs) = (self.style.window_rounding, self.style.font_size);
        let (child_bg, border, border_dot, link_col) = (
            self.style_color(StyleColor::ChildBg, 1.0),
            self.style_color(StyleColor::Border, 1.0),
            self.style_color(StyleColor::Border, 0.65),
            self.style_color(StyleColor::SliderGrab, 0.9),
        );
        {
            let dl = self.dl(t);
            dl.push_clip_rect(rect);
            dl.add_rect_filled_with(rect.min, rect.max, child_bg, wr, DrawFlags::NONE);
            dl.add_rect_with(rect.min, rect.max, border, wr, 1.0, DrawFlags::NONE);
            // Grid
            let step = 24.0 * io.zoom;
            if step >= 8.0 {
                let x0 = rect.min.x + (io.pan.x * io.zoom) % step;
                let y0 = rect.min.y + (io.pan.y * io.zoom) % step;
                let mut x = x0;
                while x < rect.max.x {
                    let mut y = y0;
                    while y < rect.max.y {
                        dl.add_circle_filled(Vec2::new(x, y), 1.0, border_dot);
                        y += step;
                    }
                    x += step;
                }
            }
        }

        // Links
        for link in &io.links {
            let a = io.nodes.iter().rfind(|n| n.id == link.from_node);
            let b = io.nodes.iter().rfind(|n| n.id == link.to_node);
            let (Some(a), Some(b)) = (a, b) else { continue };
            if link.from_output < 0 || link.from_output >= a.outputs.len() as i32 { continue; }
            if link.to_input < 0 || link.to_input >= b.inputs.len() as i32 { continue; }
            let p0 = port_pos(self, io.pan, io.zoom, a, true, link.from_output);
            let p1 = port_pos(self, io.pan, io.zoom, b, false, link.to_input);
            let bend = maxf((p1.x - p0.x).abs() * 0.5, 24.0);
            self.dl(t).add_bezier_cubic_with(p0, Vec2::new(p0.x + bend, p0.y), Vec2::new(p1.x - bend, p1.y), p1, link_col, 1.8, 0);
        }

        // Nodes
        let (popup_bg, tab_active, title_bg, grab_act, text, dis, grab) = (
            self.style_color(StyleColor::PopupBg, 1.0),
            self.style_color(StyleColor::TabActive, 1.0),
            self.style_color(StyleColor::TitleBg, 1.0),
            self.style_color(StyleColor::SliderGrabActive, 1.0),
            self.style_color(StyleColor::Text, 1.0),
            self.style_color(StyleColor::TextDisabled, 1.0),
            self.style_color(StyleColor::SliderGrab, 1.0),
        );
        for node in &io.nodes {
            let gw = self.ng_node_width(node);
            let rows = node.inputs.len().max(node.outputs.len());
            let gh = NG_HEADER + rows as f32 * NG_ROW + NG_PAD;
            let n0 = to_screen(io.pan, io.zoom, node.pos);
            let nr = Rect::new(n0, Vec2::new(n0.x + gw * io.zoom, n0.y + gh * io.zoom));
            if !nr.intersect(rect).is_empty() || nr.contains(rect.min) {
                {
                    let dl = self.dl(t);
                    dl.add_rect_filled_with(nr.min, nr.max, popup_bg, wr, DrawFlags::NONE);
                    dl.add_rect_filled_with(nr.min, Vec2::new(nr.max.x, nr.min.y + NG_HEADER * io.zoom), if node.selected { tab_active } else { title_bg }, wr,
                                       DrawFlags::ROUND_CORNERS_TOP);
                    dl.add_rect_with(nr.min, nr.max, if node.selected { grab_act } else { border }, wr, if node.selected { 2.0 } else { 1.0 }, DrawFlags::NONE);
                    dl.push_clip_rect(nr);
                }
                self.dl_text(t, Vec2::new(nr.min.x + 8.0, nr.min.y + 5.0), text, node.title.as_bytes(), 0.0);
                for (i, label) in node.inputs.iter().enumerate() {
                    let p = port_pos(self, io.pan, io.zoom, node, false, i as i32);
                    self.dl(t).add_circle_filled(p, NG_PORT_R * maxf(io.zoom, 0.6), grab);
                    self.dl_text(t, Vec2::new(p.x + 8.0, p.y - fs * 0.5), dis, label.as_bytes(), 0.0);
                }
                for (i, label) in node.outputs.iter().enumerate() {
                    let p = port_pos(self, io.pan, io.zoom, node, true, i as i32);
                    self.dl(t).add_circle_filled(p, NG_PORT_R * maxf(io.zoom, 0.6), grab);
                    let tw = self.calc_text_size(label).x;
                    self.dl_text(t, Vec2::new(p.x - tw - 8.0, p.y - fs * 0.5), dis, label.as_bytes(), 0.0);
                }
                self.dl(t).pop_clip_rect();
            }
        }

        // Temporary link
        if state.linking {
            if let Some(fi) = ng_find(io, state.link_node) {
                let from = &io.nodes[fi];
                if state.link_port >= 0 && state.link_port < from.outputs.len() as i32 {
                    let p0 = port_pos(self, io.pan, io.zoom, from, true, state.link_port);
                    let bend = maxf((mouse.x - p0.x).abs() * 0.5, 24.0);
                    self.dl(t).add_bezier_cubic_with(p0, Vec2::new(p0.x + bend, p0.y), Vec2::new(mouse.x - bend, mouse.y), mouse, grab_act, 2.0, 0);
                }
            }
        }

        if io.nodes.is_empty() {
            self.dl_text(t, Vec2::new(rect.min.x + 12.0, rect.min.y + 10.0), dis, b"Empty graph: add VgNodeInfo entries", 0.0);
        }
        self.dl(t).pop_clip_rect();
        state.frame = frame;
        *self.enh().node_graphs.entry(key).or_default() = state;
        io.changed = changed;
        changed
    }
}

// ===========================================================================
// Immediate-mode node graph
// ===========================================================================

const NG_MAX_NODES: usize = 128;
/// Per side of a node.
const NG_MAX_PINS: usize = 16;
const NG_MAX_LINKS: usize = 512;
/// Graph contexts per context.
const NG_MAX_GRAPHS: usize = 256;
const NG_GRID_STEP: f32 = 32.0;
const NG_GRID_DOT_R: f32 = 1.5;
const NG_NODE_ROUNDING: f32 = 6.0;
const NG_TITLE_H: f32 = 22.0;
const NG_PIN_RADIUS: f32 = 5.0;
const NG_PIN_BTN_HALF: f32 = 6.0;
const NG_NODE_PAD_X: f32 = 10.0;
const NG_NODE_PAD_Y: f32 = 6.0;
const NG_LINK_THICKNESS: f32 = 2.0;
const NG_LINK_HIT_DIST: f32 = 8.0;
const NG_SHADOW_OFFSET: f32 = 4.0;
const NG_ZOOM_MIN: f32 = 0.1;
const NG_ZOOM_MAX: f32 = 4.0;
const NG_ZOOM_SPEED: f32 = 0.1;
/// Graph coordinates stay where f32 still has precision.
const NG_COORD_LIMIT: f32 = 1.0e7;

/// A graph of the immediate-mode editor (`VgNodeGraphContext*`): made by
/// [`Context::create_node_graph_context`], owned by that context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeGraphHandle(u64);

#[derive(Clone, Copy, Debug, Default)]
struct NgPin {
    id: i32,
    pos: Vec2,
}

#[derive(Clone, Debug)]
struct NgNode {
    id: i32,
    pos: Vec2,
    pins: [[NgPin; NG_MAX_PINS]; 2],
    pin_count: [usize; 2],
}

impl Default for NgNode {
    fn default() -> Self { NgNode { id: 0, pos: Vec2::ZERO, pins: [[NgPin::default(); NG_MAX_PINS]; 2], pin_count: [0, 0] } }
}

impl NgNode {
    fn find_pin(&self, side: usize, pin_id: i32) -> Option<NgPin> { self.pins[side][..self.pin_count[side]].iter().find(|p| p.id == pin_id).copied() }
}

#[derive(Clone, Copy, Debug)]
struct NgLink {
    from_node: i32,
    from_pin: i32,
    to_node: i32,
    to_pin: i32,
    color: Color,
}

/// One graph's view and interaction state (`VgNodeGraphContext`).
#[derive(Clone, Debug)]
struct NodeGraphContext {
    scrolling: Vec2,
    zoom: f32,
    zoom_target: f32,
    zoom_anchor_local: Vec2,
    zoom_anchor_graph: Vec2,
    zoom_easing: bool,
    pan_velocity: Vec2,
    middle_pan: bool,
    /// This frame's nodes, in submission order.
    nodes: Vec<NgNode>,
    links: Vec<NgLink>,
    hovered_node: i32,
    selected_node: i32,
    has_hover: bool,
    has_selection: bool,
    dragging_link: bool,
    drag_from_node: i32,
    drag_from_pin: i32,
    drag_from_output: bool,
    link_created: bool,
    link_deleted: bool,
    lc: [i32; 4],
    ld: [i32; 4],
    /// Index into nodes, -1 = no open node, -2 = a swallowed node.
    cur_node: i32,
    cur_max_label_w: f32,
    canvas_origin: Vec2,
    canvas_size: Vec2,
    /// Only valid between begin and end.
    draw_list: Option<DrawTarget>,
}

impl Default for NodeGraphContext {
    fn default() -> Self {
        NodeGraphContext {
            scrolling: Vec2::ZERO,
            zoom: 1.0,
            zoom_target: 1.0,
            zoom_anchor_local: Vec2::ZERO,
            zoom_anchor_graph: Vec2::ZERO,
            zoom_easing: false,
            pan_velocity: Vec2::ZERO,
            middle_pan: false,
            nodes: Vec::new(),
            links: Vec::new(),
            hovered_node: -1,
            selected_node: -1,
            has_hover: false,
            has_selection: false,
            dragging_link: false,
            drag_from_node: -1,
            drag_from_pin: -1,
            drag_from_output: false,
            link_created: false,
            link_deleted: false,
            lc: [0; 4],
            ld: [0; 4],
            cur_node: -1,
            cur_max_label_w: 80.0,
            canvas_origin: Vec2::ZERO,
            canvas_size: Vec2::ZERO,
            draw_list: None,
        }
    }
}

impl NodeGraphContext {
    fn to_screen(&self, g: Vec2) -> Vec2 {
        Vec2::new(self.canvas_origin.x + (g.x + self.scrolling.x) * self.zoom, self.canvas_origin.y + (g.y + self.scrolling.y) * self.zoom)
    }
    fn to_graph(&self, s: Vec2) -> Vec2 {
        Vec2::new((s.x - self.canvas_origin.x) / self.zoom - self.scrolling.x, (s.y - self.canvas_origin.y) / self.zoom - self.scrolling.y)
    }
    fn find(&self, id: i32) -> Option<&NgNode> { self.nodes.iter().find(|n| n.id == id) }
    fn stop_link_drag(&mut self) {
        self.dragging_link = false;
        self.drag_from_node = -1;
        self.drag_from_pin = -1;
    }
}

/// All immediate-mode graphs of a context (`VgNodeGraphImState`).
#[derive(Default)]
pub(crate) struct NodeGraphImState {
    graphs: Vec<(u64, Box<NodeGraphContext>)>,
    next_serial: u64,
    /// Between begin_node_graph and end_node_graph.
    current: Option<u64>,
    /// Answers the is_*() queries.
    last: Option<u64>,
}

impl NodeGraphImState {
    fn owns(&self, h: u64) -> bool { self.graphs.iter().any(|(s, _)| *s == h) }
    fn get(&self, h: u64) -> Option<&NodeGraphContext> { self.graphs.iter().find(|(s, _)| *s == h).map(|(_, g)| &**g) }
    fn get_mut(&mut self, h: u64) -> Option<&mut NodeGraphContext> { self.graphs.iter_mut().find(|(s, _)| *s == h).map(|(_, g)| &mut **g) }
}

fn ng_dist_sq_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = Vec2::new(b.x - a.x, b.y - a.y);
    let ap = Vec2::new(p.x - a.x, p.y - a.y);
    let len_sq = ab.x * ab.x + ab.y * ab.y;
    if len_sq < 1e-6 { return ap.x * ap.x + ap.y * ap.y; }
    let t = clampf_std((ap.x * ab.x + ap.y * ab.y) / len_sq, 0.0, 1.0);
    let dx = p.x - (a.x + ab.x * t);
    let dy = p.y - (a.y + ab.y * t);
    dx * dx + dy * dy
}

fn ng_bezier(p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    let uu = u * u;
    let uuu = uu * u;
    let tt = t * t;
    let ttt = tt * t;
    Vec2::new(uuu * p1.x + 3.0 * uu * t * p2.x + 3.0 * u * tt * p3.x + ttt * p4.x, uuu * p1.y + 3.0 * uu * t * p2.y + 3.0 * u * tt * p3.y + ttt * p4.y)
}

fn ng_bezier_dist_sq(p: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2) -> f32 {
    const STEPS: i32 = 20;
    let mut best = 1e30f32;
    let mut prev = p1;
    for i in 1..=STEPS {
        let cur = ng_bezier(p1, p2, p3, p4, i as f32 / STEPS as f32);
        best = minf(best, ng_dist_sq_segment(p, prev, cur));
        prev = cur;
    }
    best
}

fn ng_sane(v: Vec2) -> Vec2 {
    Vec2::new(
        if v.x.is_finite() { clampf_std(v.x, -NG_COORD_LIMIT, NG_COORD_LIMIT) } else { 0.0 },
        if v.y.is_finite() { clampf_std(v.y, -NG_COORD_LIMIT, NG_COORD_LIMIT) } else { 0.0 },
    )
}

impl Context {
    fn ng_im(&mut self) -> &mut NodeGraphImState { self.enh().modules.get::<NodeGraphImState>("node_graph_im") }
    /// The state if this context already has one (queries must not allocate).
    fn ng_im_if_any(&self) -> Option<&NodeGraphImState> { self.enhancements.as_deref()?.modules.try_get::<NodeGraphImState>("node_graph_im") }
    /// The open graph (between begin_node_graph and end_node_graph).
    fn ng_current(&mut self) -> Option<&mut NodeGraphContext> {
        let st = self.ng_im();
        let h = st.current?;
        st.get_mut(h)
    }

    // ---- Lifecycle ---------------------------------------------------------

    /// A new graph, owned by this context (None when 256 already exist).
    pub fn create_node_graph_context(&mut self) -> Option<NodeGraphHandle> {
        let st = self.ng_im();
        if st.graphs.len() >= NG_MAX_GRAPHS { return None; }
        st.next_serial += 1;
        let serial = st.next_serial;
        let mut g = Box::<NodeGraphContext>::default();
        g.nodes.reserve(16);
        st.graphs.push((serial, g));
        Some(NodeGraphHandle(serial))
    }

    /// Frees a graph; an unknown handle or a second call is ignored.
    pub fn destroy_node_graph_context(&mut self, graph: NodeGraphHandle) {
        if self.ng_im_if_any().is_none() { return; }
        if self.ng_im().current == Some(graph.0) {
            // Destroyed between begin and end: close the child window it opened.
            let dl = self.ng_im().get(graph.0).and_then(|g| g.draw_list);
            if let Some(t) = dl { self.dl(t).pop_clip_rect(); }
            self.end_child();
            self.ng_im().current = None;
        }
        let st = self.ng_im();
        if st.last == Some(graph.0) { st.last = None; }
        st.graphs.retain(|(s, _)| *s != graph.0);
    }

    // ---- Canvas ------------------------------------------------------------

    /// True when the canvas is visible: submit links and nodes, then call
    /// [`end_node_graph`](Self::end_node_graph) (not when it returns false).
    /// Size 0 fills the remaining content region.
    ///
    /// Uses `size = Vec2::ZERO`; [`begin_node_graph_with`](Self::begin_node_graph_with) takes every argument.
    pub fn begin_node_graph(&mut self, str_id: Option<&str>, graph: NodeGraphHandle) -> bool { self.begin_node_graph_with(str_id, graph, Vec2::ZERO) }
    /// [`begin_node_graph`](Self::begin_node_graph) with every argument.
    ///
    /// True when the canvas is visible: submit links and nodes, then call
    /// [`end_node_graph`](Self::end_node_graph) (not when it returns false).
    /// Size 0 fills the remaining content region.
    pub fn begin_node_graph_with(&mut self, str_id: Option<&str>, graph: NodeGraphHandle, size: Vec2) -> bool {
        debug_assert!(self.ng_im().current.is_none(), "begin_node_graph called without a matching end_node_graph");
        {
            let st = self.ng_im();
            if !st.owns(graph.0) || st.current.is_some() { return false; }
        }
        if self.current_window_for_items().is_none() { return false; }
        {
            let g = self.ng_im().get_mut(graph.0).expect("owned graph");
            g.nodes.clear();
            g.links.clear();
            g.link_created = false;
            g.link_deleted = false;
            g.cur_node = -1;
            g.has_hover = false;
            g.hovered_node = -1;
            if !g.zoom.is_finite() || g.zoom <= 0.0 { g.zoom = 1.0; }
            if !g.zoom_target.is_finite() || g.zoom_target <= 0.0 { g.zoom_target = g.zoom; }
            g.zoom = clampf_std(g.zoom, NG_ZOOM_MIN, NG_ZOOM_MAX);
            g.zoom_target = clampf_std(g.zoom_target, NG_ZOOM_MIN, NG_ZOOM_MAX);
            g.scrolling = ng_sane(g.scrolling);
        }
        let avail = self.get_content_region_avail();
        let mut size = size;
        if !size.x.is_finite() || size.x <= 0.0 { size.x = avail.x; }
        if !size.y.is_finite() || size.y <= 0.0 { size.y = avail.y; }
        size.x = clampf_std(size.x, 1.0, 16384.0);
        size.y = clampf_std(size.y, 1.0, 16384.0);

        if !self.begin_child_with(str_id.unwrap_or("##node_graph"), size, ChildFlags::NONE, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_MOVE) {
            self.end_child();
            return false;
        }
        self.ng_im().current = Some(graph.0);
        let canvas_origin = self.get_cursor_screen_pos();
        let Some(w) = self.current_window else { return false };
        let t = DrawTarget::Window(w);
        let dt = if self.delta_time.is_finite() && self.delta_time > 0.0 { minf(self.delta_time, 0.1) } else { 0.0 };
        let mut g = std::mem::take(self.ng_im().get_mut(graph.0).expect("owned graph"));
        g.canvas_origin = canvas_origin;
        g.canvas_size = size;
        g.draw_list = Some(t);
        let canvas_max = Vec2::new(g.canvas_origin.x + size.x, g.canvas_origin.y + size.y);

        // ---- Zoom about the pointer ----
        if self.is_window_hovered_with(HoveredFlags::CHILD_WINDOWS | HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) {
            let wheel = self.input.scroll_delta.y;
            if wheel != 0.0 && wheel.is_finite() {
                let m_screen = self.get_mouse_pos();
                let m_graph = g.to_graph(m_screen);
                g.zoom_target = clampf_std(g.zoom_target * (1.0 + clampf_std(wheel, -5.0, 5.0) * NG_ZOOM_SPEED), NG_ZOOM_MIN, NG_ZOOM_MAX);
                g.zoom_anchor_local = Vec2::new(m_screen.x - g.canvas_origin.x, m_screen.y - g.canvas_origin.y);
                g.zoom_anchor_graph = m_graph;
                g.zoom_easing = true;
                g.pan_velocity = Vec2::ZERO;
                self.input.scroll_delta.y = 0.0; // the canvas used the wheel: the parent must not scroll
            }
        }
        if g.zoom_easing {
            let dur = self.anim().scaled_duration(0.14, false);
            if dur <= 0.0 || dt <= 0.0 {
                g.zoom = g.zoom_target;
            } else {
                g.zoom += (g.zoom_target - g.zoom) * (1.0 - 0.002f32.powf(dt / dur));
            }
            if (g.zoom - g.zoom_target).abs() < 1e-4 * g.zoom_target {
                g.zoom = g.zoom_target;
                g.zoom_easing = false;
            } else {
                self.anim().keep_animating();
            }
            g.zoom = clampf_std(g.zoom, NG_ZOOM_MIN, NG_ZOOM_MAX);
            g.scrolling = ng_sane(Vec2::new(g.zoom_anchor_local.x / g.zoom - g.zoom_anchor_graph.x, g.zoom_anchor_local.y / g.zoom - g.zoom_anchor_graph.y));
        }

        // ---- Grid ----
        {
            let dot = Color::rgba(80, 80, 80, 200);
            let dl = self.dl(t);
            dl.push_clip_rect(Rect::new(g.canvas_origin, canvas_max));
            let step = NG_GRID_STEP * g.zoom;
            // Far zoomed out the dots would merge into a solid fill (and cost a
            // circle each): draw them only while they are a few pixels apart.
            if step >= 6.0 {
                let mut ox = g.canvas_origin.x + (g.scrolling.x * g.zoom) % step;
                let mut oy = g.canvas_origin.y + (g.scrolling.y * g.zoom) % step;
                if ox > g.canvas_origin.x { ox -= step; }
                if oy > g.canvas_origin.y { oy -= step; }
                let mut x = ox;
                while x < canvas_max.x + step {
                    let mut y = oy;
                    while y < canvas_max.y + step {
                        dl.add_circle_filled_with(Vec2::new(x, y), NG_GRID_DOT_R, dot, 6);
                        y += step;
                    }
                    x += step;
                }
            }
            dl.pop_clip_rect();
        }

        // ---- Background: pan and deselect ----
        {
            self.set_cursor_screen_pos(g.canvas_origin);
            self.set_next_item_allow_overlap(); // nodes and pins drawn on top stay clickable
            let _ = self.invisible_button("##canvas_bg", size, ButtonFlags::NONE);
            let bg_hovered = self.is_item_hovered();
            let bg_active = self.is_item_active();
            if bg_hovered && self.is_mouse_clicked(MouseButton::Middle) { g.middle_pan = true; }
            if !self.is_mouse_down(MouseButton::Middle) { g.middle_pan = false; }
            let panning = g.middle_pan || (bg_active && self.is_mouse_dragging(MouseButton::Left) && self.input.key_alt());
            if panning {
                let delta = self.input.mouse_delta;
                if delta.x.is_finite() && delta.y.is_finite() {
                    g.scrolling.x += delta.x / g.zoom;
                    g.scrolling.y += delta.y / g.zoom;
                    if dt > 0.0 {
                        g.pan_velocity = Vec2::new(g.pan_velocity.x * 0.6 + delta.x * 0.4 / dt, g.pan_velocity.y * 0.6 + delta.y * 0.4 / dt);
                    }
                }
                g.zoom_easing = false;
                g.zoom_target = g.zoom;
            } else if !self.anim().is_motion_reduced() && (g.pan_velocity.x.abs() > 5.0 || g.pan_velocity.y.abs() > 5.0) {
                g.scrolling.x += g.pan_velocity.x * dt / g.zoom;
                g.scrolling.y += g.pan_velocity.y * dt / g.zoom;
                let decay = 0.015f32.powf(dt);
                g.pan_velocity = Vec2::new(g.pan_velocity.x * decay, g.pan_velocity.y * decay);
                self.anim().keep_animating();
            } else {
                g.pan_velocity = Vec2::ZERO;
            }
            if !g.pan_velocity.x.is_finite() || !g.pan_velocity.y.is_finite() { g.pan_velocity = Vec2::ZERO; }
            g.scrolling = ng_sane(g.scrolling);
            if bg_active && self.is_item_activated() { g.pan_velocity = Vec2::ZERO; }
            if bg_hovered && self.is_mouse_clicked(MouseButton::Left) && !self.input.key_alt() {
                g.has_selection = false;
                g.selected_node = -1;
                g.stop_link_drag();
            }
        }
        // Everything drawn until end_node_graph() stays inside the canvas.
        self.dl(t).push_clip_rect(Rect::new(g.canvas_origin, canvas_max));
        let origin = g.canvas_origin;
        *self.ng_im().get_mut(graph.0).expect("owned graph") = g;
        self.set_cursor_screen_pos(origin);
        true
    }

    /// Ends the graph begun by [`begin_node_graph`](Self::begin_node_graph):
    /// draws the links and the link being dragged.
    pub fn end_node_graph(&mut self) {
        let Some(h) = self.ng_im_if_any().and_then(|s| s.current) else {
            debug_assert!(false, "end_node_graph called without begin_node_graph");
            return;
        };
        let cur_open = self.ng_im().get(h).map_or(-1, |g| g.cur_node);
        debug_assert!(cur_open == -1, "end_node_graph called while a begin_node is still open");
        if cur_open != -1 { let _ = self.end_node(); }

        let mut g = std::mem::take(self.ng_im().get_mut(h).expect("current graph"));
        let t = g.draw_list.expect("open graph has a draw list");
        let mouse = self.get_mouse_pos();
        let canvas_hovered = self.is_window_hovered_with(HoveredFlags::CHILD_WINDOWS | HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM);
        let del_key = canvas_hovered && self.is_key_pressed(Key::Delete);
        let hit_sq = NG_LINK_HIT_DIST * NG_LINK_HIT_DIST;

        for li in 0..g.links.len() {
            let lr = g.links[li];
            let (Some(fnode), Some(tnode)) = (g.find(lr.from_node), g.find(lr.to_node)) else { continue };
            let (Some(a), Some(b)) = (fnode.find_pin(1, lr.from_pin), tnode.find_pin(0, lr.to_pin)) else { continue };
            let (p1, p4) = (a.pos, b.pos);
            let offset = maxf((p4.x - p1.x).abs() * 0.5, 50.0);
            let p2 = Vec2::new(p1.x + offset, p1.y);
            let p3 = Vec2::new(p4.x - offset, p4.y);
            let mut col = lr.color;
            let near_link = canvas_hovered && ng_bezier_dist_sq(mouse, p1, p2, p3, p4) < hit_sq;
            if del_key && near_link {
                if !g.link_deleted {
                    g.link_deleted = true;
                    g.ld = [lr.from_node, lr.from_pin, lr.to_node, lr.to_pin];
                }
                col = Color::rgba(255, 60, 60, 220);
            } else if near_link {
                let bright = |v: u8| ((v as i32 * 7 / 5).min(255)) as u8;
                col = Color::rgba(bright(col.r()), bright(col.g()), bright(col.b()), col.a());
            }
            self.dl(t).add_bezier_cubic_with(p1, p2, p3, p4, col, NG_LINK_THICKNESS, 0);
        }

        if g.dragging_link {
            let pin = g.find(g.drag_from_node).and_then(|n| n.find_pin(if g.drag_from_output { 1 } else { 0 }, g.drag_from_pin));
            if let Some(pin) = pin {
                let (p1, p4) = (pin.pos, mouse);
                let offset = maxf((p4.x - p1.x).abs() * 0.5, 50.0);
                let dir = if g.drag_from_output { 1.0 } else { -1.0 };
                self.dl(t).add_bezier_cubic_with(p1, Vec2::new(p1.x + offset * dir, p1.y), Vec2::new(p4.x - offset * dir, p4.y), p4,
                                            Color::rgba(200, 200, 200, 200), NG_LINK_THICKNESS, 0);
            }
            // Released on nothing, or the source node is no longer submitted.
            if !self.is_mouse_down(MouseButton::Left) || pin.is_none() { g.stop_link_drag(); }
        }

        self.dl(t).pop_clip_rect();
        g.draw_list = None;
        *self.ng_im().get_mut(h).expect("current graph") = g;
        self.end_child();
        let st = self.ng_im();
        st.last = st.current;
        st.current = None;
    }

    // ---- Nodes -------------------------------------------------------------

    /// Opens node `id` at `pos` (graph space; None = the origin). Ids must
    /// be unique within a graph. Pair with [`end_node`](Self::end_node).
    pub fn begin_node(&mut self, id: i32, pos: Option<Vec2>) {
        let has = self.ng_im_if_any().is_some_and(|s| s.current.is_some());
        debug_assert!(has, "begin_node called outside begin_node_graph / end_node_graph");
        if !has { return; }
        let open = self.ng_current().map_or(-1, |g| g.cur_node);
        debug_assert!(open == -1, "begin_node called while another node is still open");
        if open != -1 { let _ = self.end_node(); }
        let Some(g) = self.ng_current() else { return };
        debug_assert!(g.nodes.len() < NG_MAX_NODES, "node graph: more than 128 nodes");
        if g.nodes.len() >= NG_MAX_NODES || g.find(id).is_some() {
            g.cur_node = -2; // over the limit or a duplicate id: swallow its pins
            return;
        }
        g.nodes.push(NgNode { id, pos: pos.map_or(Vec2::ZERO, ng_sane), ..NgNode::default() });
        g.cur_node = g.nodes.len() as i32 - 1;
        g.cur_max_label_w = 80.0;
    }

    /// Closes the open node: draws its frame and handles the title-bar drag.
    /// Returns the node's position after this frame's drag (None outside a
    /// node or for a node that was over the limit or a duplicate).
    pub fn end_node(&mut self) -> Option<Vec2> {
        let has = self.ng_im_if_any().is_some_and(|s| s.current.is_some());
        debug_assert!(has, "end_node called outside a node graph");
        if !has { return None; }
        let cur = self.ng_current().map_or(-1, |g| g.cur_node);
        debug_assert!(cur != -1, "end_node called without begin_node");
        if cur < 0 {
            if let Some(g) = self.ng_current() { g.cur_node = -1; }
            return None;
        }
        let line_h = self.get_text_line_height() + NG_NODE_PAD_Y;
        let h = self.ng_im().current?;
        let mut g = std::mem::take(self.ng_im().get_mut(h)?);
        let t = g.draw_list.expect("open graph has a draw list");
        let zoom = g.zoom;
        let ci = cur as usize;
        let pin_circle_w = (NG_PIN_RADIUS * 2.0 + 8.0) * zoom;
        let node_w = g.cur_max_label_w + pin_circle_w * 2.0 + NG_NODE_PAD_X * 2.0;
        let total_pins = g.nodes[ci].pin_count[0].max(g.nodes[ci].pin_count[1]);
        let title_h = NG_TITLE_H * zoom;
        let node_h = title_h + total_pins as f32 * line_h + NG_NODE_PAD_Y;
        let tl = g.to_screen(g.nodes[ci].pos);
        let br = Vec2::new(tl.x + node_w, tl.y + node_h);
        let n_out = g.nodes[ci].pin_count[1];
        for p in &mut g.nodes[ci].pins[1][..n_out] { p.pos.x = br.x; } // outputs sit on the final right edge
        let node_id = g.nodes[ci].id;

        {
            let dl = self.dl(t);
            dl.add_rect_filled_with(Vec2::new(tl.x + NG_SHADOW_OFFSET, tl.y + NG_SHADOW_OFFSET), Vec2::new(br.x + NG_SHADOW_OFFSET, br.y + NG_SHADOW_OFFSET),
                               Color::rgba(0, 0, 0, 60), NG_NODE_ROUNDING, DrawFlags::NONE);
            if g.has_selection && g.selected_node == node_id {
                dl.add_rect_filled_with(Vec2::new(tl.x - 3.0, tl.y - 3.0), Vec2::new(br.x + 3.0, br.y + 3.0), Color::rgba(255, 180, 0, 200), NG_NODE_ROUNDING + 3.0,
                                   DrawFlags::NONE);
            }
            dl.add_rect_filled_with(tl, br, Color::rgba(40, 40, 40, 230), NG_NODE_ROUNDING, DrawFlags::NONE);
            let title_br = Vec2::new(br.x, tl.y + title_h);
            dl.add_rect_filled_with(tl, title_br, Color::rgba(60, 60, 80, 230), NG_NODE_ROUNDING, DrawFlags::NONE);
            if title_h > NG_NODE_ROUNDING {
                dl.add_rect_filled(Vec2::new(tl.x, tl.y + NG_NODE_ROUNDING), title_br, Color::rgba(60, 60, 80, 230));
            }
            let border = if g.has_hover && g.hovered_node == node_id { Color::rgba(140, 140, 160, 220) } else { Color::rgba(80, 80, 100, 160) };
            let r = NG_NODE_ROUNDING;
            dl.add_line(Vec2::new(tl.x + r, tl.y), Vec2::new(br.x - r, tl.y), border);
            dl.add_line(Vec2::new(br.x, tl.y + r), Vec2::new(br.x, br.y - r), border);
            dl.add_line(Vec2::new(br.x - r, br.y), Vec2::new(tl.x + r, br.y), border);
            dl.add_line(Vec2::new(tl.x, br.y - r), Vec2::new(tl.x, tl.y + r), border);
        }

        self.set_cursor_screen_pos(tl);
        self.set_next_item_allow_overlap();
        self.push_id_int(node_id);
        let _ = self.invisible_button("##node_drag", Vec2::new(maxf(node_w, 1.0), maxf(title_h, 1.0)), ButtonFlags::NONE);
        self.pop_id();
        let title_hov = self.is_item_hovered();
        let title_act = self.is_item_active();
        if title_hov {
            g.has_hover = true;
            g.hovered_node = node_id;
        }
        if title_hov && self.is_mouse_clicked(MouseButton::Left) {
            g.has_selection = true;
            g.selected_node = node_id;
        }
        if title_act && self.is_mouse_dragging(MouseButton::Left) && !g.dragging_link {
            let delta = self.input.mouse_delta;
            if delta.x.is_finite() && delta.y.is_finite() {
                let n = &mut g.nodes[ci];
                n.pos.x += delta.x / zoom;
                n.pos.y += delta.y / zoom;
                n.pos = ng_sane(n.pos);
            }
        }
        let pos = g.nodes[ci].pos;
        g.cur_node = -1;
        *self.ng_im().get_mut(h)? = g;
        Some(pos)
    }

    /// `begin_node(id, pos)`, `body`, `end_node()`, writing the dragged
    /// position back to `pos` (the C++ `VgVec2* inout_pos`).
    pub fn node(&mut self, id: i32, pos: &mut Vec2, body: impl FnOnce(&mut Context)) {
        self.begin_node(id, Some(*pos));
        body(self);
        if let Some(p) = self.end_node() { *pos = p; }
    }

    /// Title bar text: once after begin_node, before the pins.
    pub fn node_title(&mut self, title: &str) {
        let ok = self.ng_im_if_any().and_then(|s| s.current.and_then(|h| s.get(h))).is_some_and(|g| g.cur_node >= 0);
        debug_assert!(self.ng_im_if_any().and_then(|s| s.current.and_then(|h| s.get(h))).is_some_and(|g| g.cur_node != -1),
                      "node_title called outside begin_node / end_node");
        if !ok { return; }
        let lh = self.get_text_line_height();
        let tw = minf(self.calc_text_size_with(title, false, -1.0).x, 4096.0);
        let Some(g) = self.ng_current() else { return };
        let tl = g.to_screen(g.nodes[g.cur_node as usize].pos);
        let title_h = NG_TITLE_H * g.zoom;
        let t = g.draw_list.expect("open graph has a draw list");
        g.cur_max_label_w = maxf(g.cur_max_label_w, tw);
        self.dl_text(t, Vec2::new(tl.x + NG_NODE_PAD_X, tl.y + (title_h - lh) * 0.5), Color::rgba(230, 230, 230, 255), title.as_bytes(), 0.0);
    }

    /// A pin on the left (input) or right (output) edge. True on the frame a
    /// link is completed on this pin (then also reported by is_link_created).
    ///
    /// Uses `color = Color::WHITE`; [`node_pin_with`](Self::node_pin_with) takes every argument.
    pub fn node_pin(&mut self, pin_id: i32, is_output: bool, label: &str) -> bool { self.node_pin_with(pin_id, is_output, label, Color::WHITE) }
    /// [`node_pin`](Self::node_pin) with every argument.
    ///
    /// A pin on the left (input) or right (output) edge. True on the frame a
    /// link is completed on this pin (then also reported by is_link_created).
    pub fn node_pin_with(&mut self, pin_id: i32, is_output: bool, label: &str, color: Color) -> bool {
        let ok = self.ng_im_if_any().and_then(|s| s.current.and_then(|h| s.get(h))).is_some_and(|g| g.cur_node >= 0);
        debug_assert!(self.ng_im_if_any().and_then(|s| s.current.and_then(|h| s.get(h))).is_some_and(|g| g.cur_node != -1),
                      "node_pin called outside begin_node / end_node");
        if !ok { return false; }
        let lh = self.get_text_line_height();
        let label_w = minf(self.calc_text_size_with(label, false, -1.0).x, 4096.0);
        let Some(h) = self.ng_im().current else { return false };
        let mut g = std::mem::take(self.ng_im().get_mut(h).expect("current graph"));
        let ci = g.cur_node as usize;
        let side = if is_output { 1 } else { 0 };
        let idx = g.nodes[ci].pin_count[side];
        debug_assert!(idx < NG_MAX_PINS, "node graph: more than 16 pins on one side of a node");
        if idx >= NG_MAX_PINS {
            *self.ng_im().get_mut(h).expect("current graph") = g;
            return false;
        }
        let t = g.draw_list.expect("open graph has a draw list");
        let zoom = g.zoom;
        let node_id = g.nodes[ci].id;
        let node_tl = g.to_screen(g.nodes[ci].pos);
        let line_h = lh + NG_NODE_PAD_Y;
        let pin_y = node_tl.y + NG_TITLE_H * zoom + NG_NODE_PAD_Y + idx as f32 * line_h + line_h * 0.5;
        let pin_area_w = (NG_PIN_RADIUS * 2.0 + 8.0) * zoom;
        let est_w = g.cur_max_label_w + pin_area_w * 2.0 + NG_NODE_PAD_X * 2.0;
        let pin_screen = Vec2::new(if is_output { node_tl.x + est_w } else { node_tl.x }, pin_y);
        g.nodes[ci].pins[side][idx] = NgPin { id: pin_id, pos: pin_screen };
        g.nodes[ci].pin_count[side] += 1;

        let is_src = g.dragging_link && g.drag_from_node == node_id && g.drag_from_pin == pin_id && g.drag_from_output == is_output;
        self.dl(t).add_circle_filled(pin_screen, NG_PIN_RADIUS * zoom, if is_src { Color::rgba(255, 255, 100, 255) } else { color });
        let label_x = if is_output { pin_screen.x - NG_PIN_RADIUS * zoom - 4.0 - label_w } else { pin_screen.x + NG_PIN_RADIUS * zoom + 4.0 };
        self.dl_text(t, Vec2::new(label_x, pin_y - lh * 0.5), Color::rgba(210, 210, 210, 255), label.as_bytes(), 0.0);
        g.cur_max_label_w = maxf(g.cur_max_label_w, label_w);

        let half = maxf(NG_PIN_BTN_HALF * zoom, 2.0);
        self.set_cursor_screen_pos(Vec2::new(pin_screen.x - half, pin_screen.y - half));
        self.set_next_item_allow_overlap();
        self.push_id_int(node_id);
        self.push_id_int(pin_id);
        let _ = self.invisible_button(if is_output { "##pin_out" } else { "##pin_in" }, Vec2::new(half * 2.0, half * 2.0), ButtonFlags::NONE);
        self.pop_id();
        self.pop_id();
        let pin_hov = self.is_item_hovered_with(HoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM);
        let pin_clicked = self.is_item_clicked();

        let mut result = false;
        if pin_clicked && !g.dragging_link {
            g.dragging_link = true;
            g.drag_from_node = node_id;
            g.drag_from_pin = pin_id;
            g.drag_from_output = is_output;
        } else if g.dragging_link && pin_hov && !self.is_mouse_down(MouseButton::Left) {
            // An output connects to an input of another node; anything else is dropped.
            if g.drag_from_output != is_output && g.drag_from_node != node_id {
                g.lc = if g.drag_from_output {
                    [g.drag_from_node, g.drag_from_pin, node_id, pin_id]
                } else {
                    [node_id, pin_id, g.drag_from_node, g.drag_from_pin]
                };
                g.link_created = true;
                result = true;
            }
            g.stop_link_drag();
        }
        *self.ng_im().get_mut(h).expect("current graph") = g;
        result
    }

    /// A link from an output pin to an input pin, by node id and pin id;
    /// between begin_node_graph and end_node_graph, outside a node.
    ///
    /// Uses `color = Color::WHITE`; [`node_link_with`](Self::node_link_with) takes every argument.
    pub fn node_link(&mut self, from_node_id: i32, from_pin_id: i32, to_node_id: i32, to_pin_id: i32) { self.node_link_with(from_node_id, from_pin_id, to_node_id, to_pin_id, Color::WHITE) }
    /// [`node_link`](Self::node_link) with every argument.
    ///
    /// A link from an output pin to an input pin, by node id and pin id;
    /// between begin_node_graph and end_node_graph, outside a node.
    pub fn node_link_with(&mut self, from_node_id: i32, from_pin_id: i32, to_node_id: i32, to_pin_id: i32, color: Color) {
        let has = self.ng_im_if_any().is_some_and(|s| s.current.is_some());
        debug_assert!(has, "node_link called outside begin_node_graph / end_node_graph");
        if !has { return; }
        let Some(g) = self.ng_current() else { return };
        debug_assert!(g.links.len() < NG_MAX_LINKS, "node graph: more than 512 links");
        if g.links.len() >= NG_MAX_LINKS { return; }
        g.links.push(NgLink { from_node: from_node_id, from_pin: from_pin_id, to_node: to_node_id, to_pin: to_pin_id, color });
    }

    // ---- Queries (valid after end_node_graph, until the next begin) --------

    fn ng_last(&self) -> Option<&NodeGraphContext> {
        let st = self.ng_im_if_any()?;
        st.get(st.last?)
    }

    /// The link completed in the graph that ended last: (from node, from pin, to node, to pin).
    pub fn is_link_created(&self) -> Option<(i32, i32, i32, i32)> {
        let g = self.ng_last()?;
        if !g.link_created { return None; }
        Some((g.lc[0], g.lc[1], g.lc[2], g.lc[3]))
    }

    /// The link deleted (Delete over it) in the graph that ended last.
    pub fn is_link_deleted(&self) -> Option<(i32, i32, i32, i32)> {
        let g = self.ng_last()?;
        if !g.link_deleted { return None; }
        Some((g.ld[0], g.ld[1], g.ld[2], g.ld[3]))
    }

    pub fn is_node_selected(&self, node_id: i32) -> bool { self.ng_last().is_some_and(|g| g.has_selection && g.selected_node == node_id) }

    /// The view's scrolling, in graph units.
    pub fn node_graph_scrolling(&self, graph: NodeGraphHandle) -> Vec2 {
        self.ng_im_if_any().and_then(|s| s.get(graph.0)).map_or(Vec2::ZERO, |g| g.scrolling)
    }

    /// The view's zoom (0.1 .. 4).
    pub fn node_graph_zoom(&self, graph: NodeGraphHandle) -> f32 { self.ng_im_if_any().and_then(|s| s.get(graph.0)).map_or(1.0, |g| g.zoom) }

    pub fn node_graph_set_view(&mut self, graph: NodeGraphHandle, scrolling: Vec2, zoom: f32) {
        if self.ng_im_if_any().is_none() { return; }
        let Some(g) = self.ng_im().get_mut(graph.0) else { return };
        g.scrolling = ng_sane(scrolling);
        if zoom.is_finite() && zoom > 0.0 {
            g.zoom = clampf_std(zoom, NG_ZOOM_MIN, NG_ZOOM_MAX);
            g.zoom_target = g.zoom;
        }
        g.zoom_easing = false;
        g.pan_velocity = Vec2::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(600.0, 500.0));
        ctx.begin_with("ng", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE);
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn retained_graph_links_ports_and_deletes() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut io = NodeGraphIO {
            nodes: vec![
                NodeInfo { id: 1, title: "A".into(), pos: Vec2::new(10.0, 10.0), outputs: vec!["out".into()], ..Default::default() },
                NodeInfo { id: 2, title: "B".into(), pos: Vec2::new(300.0, 10.0), inputs: vec!["in".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        let mut origin = Vec2::ZERO;
        frame(&mut ctx, |c| {
            origin = c.get_cursor_screen_pos();
            assert!(!c.node_graph_with("g", &mut io, Vec2::new(560.0, 300.0), NodeGraphFlags::NONE));
        });
        // Port positions: output of A at x = 10 + width(A) (140), input of B at x = 300; y = 10 + 26 + 9.
        let out = origin + Vec2::new(10.0 + 140.0, 45.0);
        let inp = origin + Vec2::new(300.0, 45.0);
        let step = |ev: Event, ctx: &mut Context, io: &mut NodeGraphIO| -> bool {
            ctx.feed_event(ev);
            let mut ch = false;
            frame(ctx, |c| ch = c.node_graph_with("g", io, Vec2::new(560.0, 300.0), NodeGraphFlags::NONE));
            ch
        };
        step(Event::make_mouse_move(out.x, out.y), &mut ctx, &mut io);
        assert_eq!(io.hovered_node, 1);
        step(Event::make_mouse_button(MouseButton::Left, true), &mut ctx, &mut io);
        step(Event::make_mouse_move(inp.x, inp.y), &mut ctx, &mut io);
        assert!(step(Event::make_mouse_button(MouseButton::Left, false), &mut ctx, &mut io));
        assert_eq!(io.links, vec![NodeLinkInfo { from_node: 1, from_output: 0, to_node: 2, to_input: 0 }]);
        // Select B by its body and delete it: the link goes too.
        let body = origin + Vec2::new(350.0, 20.0);
        step(Event::make_mouse_move(body.x, body.y), &mut ctx, &mut io);
        step(Event::make_mouse_button(MouseButton::Left, true), &mut ctx, &mut io);
        step(Event::make_mouse_button(MouseButton::Left, false), &mut ctx, &mut io);
        assert_eq!(io.selected_node, 2);
        assert!(step(Event::make_key(Key::Delete, true, crate::ModFlags::NONE), &mut ctx, &mut io));
        assert_eq!(io.nodes.len(), 1);
        assert!(io.links.is_empty());
    }

    #[test]
    fn immediate_graph_creates_a_link_and_drags_nodes() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let graph = ctx.create_node_graph_context().unwrap();
        let mut pos = [Vec2::new(20.0, 20.0), Vec2::new(300.0, 40.0)];
        let mut pins = [Vec2::ZERO; 2];
        let submit = |ctx: &mut Context, pos: &mut [Vec2; 2], pins: &mut [Vec2; 2]| {
            frame(ctx, |c| {
                if c.begin_node_graph(Some("##graph"), graph) {
                    let mut p0 = pos[0];
                    c.node(0, &mut p0, |c| {
                        c.node_title("Source");
                        let _ = c.node_pin(1, true, "Out");
                    });
                    pos[0] = p0;
                    c.begin_node(1, Some(pos[1]));
                    c.node_title("Sink");
                    let _ = c.node_pin(7, false, "In");
                    if let Some(p) = c.end_node() { pos[1] = p; }
                    let g = c.ng_current().unwrap();
                    pins[0] = g.nodes[0].pins[1][0].pos;
                    pins[1] = g.nodes[1].pins[0][0].pos;
                    c.end_node_graph();
                }
            });
        };
        submit(&mut ctx, &mut pos, &mut pins);
        assert!(ctx.is_link_created().is_none());
        let (a, b) = (pins[0], pins[1]);
        for ev in [Event::make_mouse_move(a.x, a.y), Event::make_mouse_button(MouseButton::Left, true), Event::make_mouse_move(b.x, b.y)] {
            ctx.feed_event(ev);
            submit(&mut ctx, &mut pos, &mut pins);
        }
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        submit(&mut ctx, &mut pos, &mut pins);
        assert_eq!(ctx.is_link_created(), Some((0, 1, 1, 7)));
        assert_eq!(ctx.node_graph_zoom(graph), 1.0);
        ctx.node_graph_set_view(graph, Vec2::new(5.0, 6.0), 2.0);
        assert_eq!(ctx.node_graph_scrolling(graph), Vec2::new(5.0, 6.0));
        ctx.destroy_node_graph_context(graph);
        assert_eq!(ctx.node_graph_zoom(graph), 1.0, "unknown handle");
        assert!(!ctx.begin_node_graph(None, graph));
    }
}
