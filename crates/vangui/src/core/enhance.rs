//! Enhancement Suite per-context state (port of `src/core/vg_enhancement_state.h`
//! and `src/core/vg_parity_state.h`).
//!
//! Every ported module keeps its state here, owned by the context and created
//! on first use. No module uses mutable globals, so several contexts remain
//! fully independent. Per-ID widget state is kept while a widget is in use; if
//! a map grows past [`ENH_GC_THRESHOLD`] entries (typically IDs built from
//! changing text), entries not submitted for [`ENH_GC_AGE`] frames are dropped
//! every 256 frames, so dynamic IDs cannot grow memory forever.

use std::collections::HashMap;

use crate::core::context::Context;
use crate::core::types::{DrawIdx, DrawVert, Rect, Vec2};

/// Maps of per-ID state are collected once they hold more than this many entries.
pub const ENH_GC_THRESHOLD: usize = 64;
/// Entries not submitted for this many frames are dropped.
pub const ENH_GC_AGE: u64 = 3600;

/// Per-ID state that records the last frame it was used.
pub(crate) trait LastFrame {
    fn last_frame(&self) -> u64;
}

/// Drops entries unused for ENH_GC_AGE frames when the map is over the threshold.
pub(crate) fn gc_map<K: Eq + std::hash::Hash, V: LastFrame>(map: &mut HashMap<K, V>, frame: u64) {
    if map.len() <= ENH_GC_THRESHOLD { return; }
    map.retain(|_, v| frame <= v.last_frame() + ENH_GC_AGE);
}

/// Small case-insensitive (ASCII) substring test shared by the modules.
pub fn text_contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() { return true; }
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.len() > h.len() { return false; }
    'outer: for i in 0..=h.len() - n.len() {
        for k in 0..n.len() {
            if !h[i + k].eq_ignore_ascii_case(&n[k]) { continue 'outer; }
        }
        return true;
    }
    false
}

/// begin_hbox / begin_vbox / begin_grid.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ParityBox {
    /// 0 vertical, 1 horizontal, 2 grid.
    pub kind: u8,
    pub spacing: f32,
    pub columns: i32,
    pub cell: i32,
    pub pushed_var: bool,
    /// Last stretch() of this box, and where it ended.
    pub stretch_key: u64,
    pub stretch_end: f32,
}

/// begin_plot ... end_plot (one active plot at a time, as in 1.x).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParityPlot {
    pub active: bool,
    pub p0: Vec2,
    pub p1: Vec2,
    pub xmin: f32,
    pub xmax: f32,
    pub ymin: f32,
    pub ymax: f32,
    pub hovered: bool,
    pub series: i32,
}

impl Default for ParityPlot {
    fn default() -> Self {
        ParityPlot { active: false, p0: Vec2::ZERO, p1: Vec2::ZERO, xmin: 0.0, xmax: 1.0, ymin: 0.0, ymax: 1.0, hovered: false, series: 0 }
    }
}

/// begin_timeline ... end_timeline. The current time is held here and copied
/// back to the caller by end_timeline (C++ keeps a pointer to it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParityTimeline {
    pub active: bool,
    pub p0: Vec2,
    pub p1: Vec2,
    pub t_min: f32,
    pub t_max: f32,
    pub current: Option<f32>,
    pub label_w: f32,
    pub row_y: f32,
    pub row_h: f32,
    pub track: i32,
    pub changed: bool,
}

impl Default for ParityTimeline {
    fn default() -> Self {
        ParityTimeline { active: false, p0: Vec2::ZERO, p1: Vec2::ZERO, t_min: 0.0, t_max: 1.0, current: None, label_w: 0.0, row_y: 0.0,
                         row_h: 0.0, track: 0, changed: false }
    }
}

/// Per-id state of the 1.x extras (vg_extras_1x), collected when unused.
#[derive(Clone, Debug)]
pub(crate) struct ExtraSlot {
    pub last_frame: u64,
    // rolling_number
    pub number: f64,
    pub number_from: f64,
    pub number_to: f64,
    pub number_t: f32,
    pub number_init: bool,
    // lazy / auto-height
    pub height: f32,
    pub shown_height: f32,
    /// copy_button feedback.
    pub timer: f32,
    /// Password reveal.
    pub flag: bool,
    /// slider_range handle.
    pub grab: i32,
    /// tag_input buffer.
    pub text: String,
    /// Touch: velocity / press position.
    pub vec: Vec2,
    /// Touch: offsets and timers.
    pub f1: f32,
    pub f2: f32,
    pub b2: bool,
    pub b3: bool,
    // cached region
    pub vtx: Vec<DrawVert>,
    pub idx: Vec<DrawIdx>,
    pub origin: Vec2,
    pub size: Vec2,
    pub clip: Rect,
    pub style_stamp: u64,
    pub cache_valid: bool,
}

impl Default for ExtraSlot {
    fn default() -> Self {
        ExtraSlot {
            last_frame: 0,
            number: 0.0,
            number_from: 0.0,
            number_to: 0.0,
            number_t: 1.0,
            number_init: false,
            height: 0.0,
            shown_height: -1.0,
            timer: 0.0,
            flag: false,
            grab: -1,
            text: String::new(),
            vec: Vec2::ZERO,
            f1: 0.0,
            f2: 0.0,
            b2: false,
            b3: false,
            vtx: Vec::new(),
            idx: Vec::new(),
            origin: Vec2::ZERO,
            size: Vec2::ZERO,
            clip: Rect::default(),
            style_stamp: 0,
            cache_valid: false,
        }
    }
}

/// An open cached / lazy / auto-height scope.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OpenScope {
    pub key: u64,
    pub vtx0: u32,
    pub idx0: u32,
    pub cmd0: usize,
    pub origin: Vec2,
    pub start_y: f32,
    pub clip: bool,
}

/// An open swipe-actions row (vg_touch).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SwipeScope {
    pub key: u64,
    pub origin: Vec2,
    pub width: f32,
    pub lead_col: u32,
    pub trail_col: u32,
    pub has_lead: bool,
    pub has_trail: bool,
}

/// Per-context state of the 1.x-compatible layout / view / plot helpers
/// (`VgParityState`).
#[derive(Clone, Debug)]
pub(crate) struct ParityState {
    /// What followed a stretch() last frame (width or height).
    pub stretch_tail: HashMap<u64, f32>,
    pub boxes: Vec<ParityBox>,
    pub plot: ParityPlot,
    pub timeline: ParityTimeline,
    /// begin_form / form_row (1.x label-width form).
    pub form_label_w: Vec<f32>,
    /// begin_list_view / begin_tree_view nesting.
    pub list_depth: i32,
    pub tree_depth: i32,
    /// begin_property_grid.
    pub grid_label_w: Vec<f32>,
    /// accordion_section: was the indent pushed for the open section.
    pub accordion_open: Vec<bool>,
    /// gradient_editor: which stop's colour picker is open (per editor id).
    pub gradient_owner: u64,
    pub gradient_stop: i32,
    /// push_invalid depth.
    pub invalid_depth: i32,
    pub extras: HashMap<u64, ExtraSlot>,
    pub cached_stack: Vec<OpenScope>,
    pub lazy_stack: Vec<OpenScope>,
    pub auto_stack: Vec<OpenScope>,
    pub swap_depth: i32,
    pub swipe_stack: Vec<SwipeScope>,
    /// Canvas scopes: was a clip rect pushed.
    pub canvas_stack: Vec<bool>,
    /// shorthand: message boxes asked for with ask_*() and not answered yet
    /// (id -> frame it was last drawn, 0 = just asked).
    pub asks: HashMap<u64, u64>,
    /// add_pinch_event(): consumed by the hovered canvas next frame.
    pub pinch_scale: f32,
    pub pinch_centre: Vec2,
    pub pinch_pending: bool,
    pub cached_replayed: i32,
}

pub(crate) const PARITY_MAX_BOXES: usize = 32;
pub(crate) const PARITY_MAX_CACHED_VERTICES: usize = 1 << 20;

impl Default for ParityState {
    fn default() -> Self {
        ParityState {
            stretch_tail: HashMap::new(),
            boxes: Vec::new(),
            plot: ParityPlot::default(),
            timeline: ParityTimeline::default(),
            form_label_w: Vec::new(),
            list_depth: 0,
            tree_depth: 0,
            grid_label_w: Vec::new(),
            accordion_open: Vec::new(),
            gradient_owner: 0,
            gradient_stop: -1,
            invalid_depth: 0,
            extras: HashMap::new(),
            cached_stack: Vec::new(),
            lazy_stack: Vec::new(),
            auto_stack: Vec::new(),
            swap_depth: 0,
            swipe_stack: Vec::new(),
            canvas_stack: Vec::new(),
            asks: HashMap::new(),
            pinch_scale: 1.0,
            pinch_centre: Vec2::ZERO,
            pinch_pending: false,
            cached_replayed: 0,
        }
    }
}

impl ParityState {
    pub fn extra(&mut self, key: u64, frame: u64) -> &mut ExtraSlot {
        let e = self.extras.entry(key).or_default();
        e.last_frame = frame;
        e
    }

    /// Unbalanced scopes are dropped at the start of a frame.
    pub fn new_frame(&mut self, frame: u64) {
        self.cached_stack.clear();
        self.lazy_stack.clear();
        self.auto_stack.clear();
        self.swipe_stack.clear();
        self.canvas_stack.clear();
        self.swap_depth = 0;
        self.cached_replayed = 0;
        if (frame & 255) == 0 && self.asks.len() > 256 { self.asks.clear(); } // asked for and never drawn
        if (frame & 255) == 0 && !self.extras.is_empty() {
            self.extras.retain(|_, e| frame <= e.last_frame + 600);
        }
        self.boxes.clear();
        if self.stretch_tail.len() > 1024 { self.stretch_tail.clear(); } // ids that keep changing: start over
        self.plot.active = false;
        self.timeline.active = false;
        self.timeline.current = None;
        self.form_label_w.clear();
        self.grid_label_w.clear();
        self.accordion_open.clear();
        self.list_depth = 0;
        self.tree_depth = 0;
        self.invalid_depth = 0;
    }
}

/// Keyframe editor state (`VgKeyframeEditState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyframeEditState {
    pub last_frame: u64,
    pub track: i32,
    pub key: i32,
    pub dragging: bool,
}

impl Default for KeyframeEditState {
    fn default() -> Self { KeyframeEditState { last_frame: 0, track: -1, key: -1, dragging: false } }
}

impl LastFrame for KeyframeEditState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

/// Animated chart values (`VgChartTweenState`).
#[derive(Clone, Debug, Default)]
pub(crate) struct ChartTweenState {
    pub shown: Vec<f32>,
    pub last_frame: u64,
}

impl LastFrame for ChartTweenState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

/// All module state, allocated lazily on first use (`VgEnhancementState`).
/// Modules add their state here as they are ported; the theme part lives in
/// `Context::theme`.
#[derive(Default)]
pub(crate) struct EnhancementState {
    /// 1.x-compatible layout / view / plot helpers.
    pub parity: ParityState,
    pub key_editors: HashMap<u64, KeyframeEditState>,
    pub chart_tweens: HashMap<String, ChartTweenState>,
    /// Scratch for cached SVG geometry.
    pub svg_points: Vec<Vec2>,
    /// Icon-font glyphs by name.
    pub icon_glyphs: HashMap<String, u32>,
    /// The drawn icon set: registry, overrides and cache.
    pub icons: Option<Box<crate::draw::icon_set::IconState>>,
    /// Translation catalogs (vg_i18n.vg).
    pub i18n: crate::text::i18n::I18nState,
    /// touch_poll() tracks by id.
    pub touches: HashMap<u64, crate::text::i18n::TouchTrack>,
    /// reorder_list() per id (vg_dropzone).
    pub reorder_lists: HashMap<u64, crate::widgets::dropzone::ReorderState>,
    /// data_grid_begin() per id (vg_data_grid).
    pub data_grids: HashMap<u64, crate::widgets::data_grid::DataGridState>,
    /// hex_editor() per id (vg_hex_editor).
    pub hex_editors: HashMap<u64, crate::widgets::hex_editor::HexState>,
    /// curve_editor() / timeline() per id (vg_curve_editor).
    pub curves: HashMap<u64, crate::widgets::curve_editor::CurveState>,
    /// gizmo_screen() per id (vg_gizmo).
    pub gizmos: HashMap<u64, crate::widgets::gizmo::GizmoState>,
    /// node_graph() per id (vg_node_graph).
    pub node_graphs: HashMap<u64, crate::widgets::node_graph::NodeGraphState>,
    /// message_box() per id (vg_dialogs).
    pub dialogs: HashMap<u64, crate::widgets::forms::DialogState>,
    /// form_begin() stack (vg_dialogs).
    pub forms: Vec<crate::widgets::forms::FormFrame>,
    /// Per-module state that has no field yet (module name → state).
    pub modules: crate::core::enhance::ModuleSlots,
}

/// Type-erased per-module state for modules that own their state type.
#[derive(Default)]
pub(crate) struct ModuleSlots {
    slots: HashMap<&'static str, Box<dyn std::any::Any>>,
}

impl ModuleSlots {
    /// The state of module `name`, created with `Default` on first use.
    pub fn get<T: Default + 'static>(&mut self, name: &'static str) -> &mut T {
        let slot = self.slots.entry(name).or_insert_with(|| Box::new(T::default()));
        if !slot.is::<T>() { *slot = Box::new(T::default()); }
        slot.downcast_mut::<T>().expect("module state type")
    }
    /// The state of module `name` if it exists.
    pub fn try_get<T: 'static>(&self, name: &'static str) -> Option<&T> { self.slots.get(name)?.downcast_ref::<T>() }
}

impl Context {
    /// The module state of this context, created on first use (`enhancement_state`).
    pub(crate) fn enh(&mut self) -> &mut EnhancementState { self.enhancements.get_or_insert_with(Box::default) }

    /// Per-frame upkeep of the module state (the module half of
    /// `enhancements_new_frame`; the theme engine runs first, always).
    pub(crate) fn enhancements_modules_new_frame(&mut self) {
        let frame = self.frame_count;
        let Some(es) = self.enhancements.as_deref_mut() else { return };
        es.parity.new_frame(frame);
        self.thread_drain_with(1024);
        self.ports_new_frame();
        if frame % 256 != 0 { return; }
        let Some(es) = self.enhancements.as_deref_mut() else { return };
        gc_map(&mut es.data_grids, frame);
        gc_map(&mut es.node_graphs, frame);
        gc_map(&mut es.dialogs, frame);
        gc_map(&mut es.curves, frame);
        gc_map(&mut es.gizmos, frame);
        gc_map(&mut es.hex_editors, frame);
        gc_map(&mut es.reorder_lists, frame);
        gc_map(&mut es.touches, frame);
        gc_map(&mut es.key_editors, frame);
        gc_map(&mut es.chart_tweens, frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_ci() {
        assert!(text_contains_ci("Open File", "file"));
        assert!(text_contains_ci("abc", ""));
        assert!(!text_contains_ci("ab", "abc"));
        assert!(!text_contains_ci("Save", "load"));
    }
}
