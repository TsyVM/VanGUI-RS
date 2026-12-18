//! Curve editor and keyframe timeline (port of `src/widgets/vg_curve_editor.vg`
//! and `include/vangui/widgets/vg_curve_editor.h`).

use std::cmp::Ordering;

use crate::core::context::{Context, DrawTarget};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::maxf;
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::StyleColor;
use crate::core::types::{length_sq, Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::effects::COLOR_AUTO;
use crate::vg_flags;
use crate::widgets::common::{cbuf, clampf_std};

/// Interpolation from a key to the next (`VgCurveInterp`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CurveInterp {
    Step,
    #[default]
    Linear,
    Smooth,
}

/// One key of a curve (`VgCurveKey`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CurveKey {
    pub time: f32,
    pub value: f32,
    pub interp: CurveInterp,
}

/// A named curve (`VgCurve`); `color` [`COLOR_AUTO`] = the plot-lines colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub name: String,
    pub keys: Vec<CurveKey>,
    pub color: Color,
}

impl Default for Curve {
    fn default() -> Self { Curve { name: String::new(), keys: Vec::new(), color: COLOR_AUTO } }
}

/// Visible time / value range (`VgCurveEditorRange`); an empty range grows to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveEditorRange {
    pub time_min: f32,
    pub time_max: f32,
    pub value_min: f32,
    pub value_max: f32,
}

impl Default for CurveEditorRange {
    fn default() -> Self { CurveEditorRange { time_min: 0.0, time_max: 1.0, value_min: 0.0, value_max: 1.0 } }
}

vg_flags! {
    /// Curve editor options (`VgCurveEditorFlags`).
    pub struct CurveEditorFlags: u32 {
        const NONE = 0;
        const SHOW_GRID = 1 << 0;
        const READ_ONLY = 1 << 1;
    }
}

/// One key of a timeline track (`VgTimelineKey`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimelineKey {
    pub time: f32,
    pub selected: bool,
}

/// A timeline track (`VgTimelineTrack`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimelineTrack {
    pub name: String,
    pub keys: Vec<TimelineKey>,
    pub muted: bool,
}

/// Timeline model (`VgTimeline`).
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub duration: f32,
    pub playhead: f32,
    pub playing: bool,
    pub tracks: Vec<TimelineTrack>,
}

impl Default for Timeline {
    fn default() -> Self { Timeline { duration: 10.0, playhead: 0.0, playing: false, tracks: Vec::new() } }
}

vg_flags! {
    /// Timeline options (`VgTimelineFlags`).
    pub struct TimelineFlags: u32 {
        const NONE = 0;
        const SHOW_TRACKS = 1 << 0;
    }
}

/// Per-id state of curve editors and timelines (`VgCurveState`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CurveState {
    pub last_frame: u64,
    pub drag_key: i32,
    pub dragging: bool,
    pub tl_track: i32,
    pub tl_key: i32,
    pub tl_drag: bool,
    pub scrubbing: bool,
}

impl Default for CurveState {
    fn default() -> Self { CurveState { last_frame: 0, drag_key: -1, dragging: false, tl_track: -1, tl_key: -1, tl_drag: false, scrubbing: false } }
}

impl crate::core::enhance::LastFrame for CurveState {
    fn last_frame(&self) -> u64 { self.last_frame }
}

fn normalize_range(mut r: CurveEditorRange) -> CurveEditorRange {
    if r.time_max.partial_cmp(&r.time_min) != Some(Ordering::Greater) { r.time_max = r.time_min + 1.0; }
    if r.value_max.partial_cmp(&r.value_min) != Some(Ordering::Greater) { r.value_max = r.value_min + 1.0; }
    r
}

/// `a.time < b.time` as a stable-sort comparator.
fn by_time(a: f32, b: f32) -> Ordering {
    if a < b { Ordering::Less } else if b < a { Ordering::Greater } else { Ordering::Equal }
}

fn sort_keys(curve: &mut Curve) { curve.keys.sort_by(|a, b| by_time(a.time, b.time)); }

/// Value of `curve` at `time`: the keys around it interpolated by the
/// earlier key's mode; outside the keys, the nearest key's value; 0 without keys.
pub fn curve_evaluate(curve: &Curve, time: f32) -> f32 {
    if curve.keys.is_empty() { return 0.0; }
    let mut prev: Option<usize> = None;
    let mut next: Option<usize> = None;
    for (i, k) in curve.keys.iter().enumerate() {
        if k.time <= time && prev.is_none_or(|p| k.time >= curve.keys[p].time) { prev = Some(i); }
        if k.time >= time && next.is_none_or(|n| k.time <= curve.keys[n].time) { next = Some(i); }
    }
    let (p, n) = match (prev, next) {
        (None, None) => return 0.0,
        (None, Some(n)) => return curve.keys[n].value,
        (Some(p), None) => return curve.keys[p].value,
        (Some(p), Some(n)) => (p, n),
    };
    if p == n { return curve.keys[p].value; }
    let (pk, nk) = (curve.keys[p], curve.keys[n]);
    let span = nk.time - pk.time;
    let mut u = if span > 1e-6 { (time - pk.time) / span } else { 0.0 };
    u = clampf_std(u, 0.0, 1.0);
    match pk.interp {
        CurveInterp::Step => return pk.value,
        CurveInterp::Smooth => u = u * u * (3.0 - 2.0 * u),
        CurveInterp::Linear => {}
    }
    pk.value + (nk.value - pk.value) * u
}

impl Context {
    /// Curve editor: drag keys (time + value), double-click to add,
    /// right-click to delete. Size 0 = item width (min 220) x 160. Returns
    /// true when the curve changed.
    ///
    /// Uses `size = Vec2::ZERO`, `flags = CurveEditorFlags::SHOW_GRID`; [`curve_editor_with`](Self::curve_editor_with) takes every argument.
    pub fn curve_editor(&mut self, id: &str, curve: &mut Curve, range: CurveEditorRange) -> bool { self.curve_editor_with(id, curve, range, Vec2::ZERO, CurveEditorFlags::SHOW_GRID) }
    /// [`curve_editor`](Self::curve_editor) with every argument.
    ///
    /// Curve editor: drag keys (time + value), double-click to add,
    /// right-click to delete. Size 0 = item width (min 220) x 160. Returns
    /// true when the curve changed.
    pub fn curve_editor_with(&mut self, id: &str, curve: &mut Curve, range: CurveEditorRange, size: Vec2, flags: CurveEditorFlags) -> bool {
        let Some(win) = self.current_window_for_items() else { return false };
        let (rounding, fs) = (self.style.frame_rounding, self.style.font_size);
        let mut size = size;
        if size.x <= 0.0 { size.x = maxf(220.0, self.calc_item_width()); }
        if size.y <= 0.0 { size.y = 160.0; }
        let origin = self.win(win).cursor;
        let rect = Rect::new(origin, origin + size);
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let mut cs = {
            let s = self.enh().curves.entry(key).or_default();
            s.last_frame = frame;
            *s
        };
        let r = normalize_range(range);
        let readonly = flags.intersects(CurveEditorFlags::READ_ONLY);

        self.item_size(size, -1.0);
        let seed = self.id_seed();
        let _ = self.item_add(hash_str("##curve_canvas", seed), rect);
        if self.is_clipped(rect) { return false; }

        if !cs.dragging { sort_keys(curve); }

        let sx = |t: f32| rect.min.x + (t - r.time_min) / (r.time_max - r.time_min) * rect.width();
        let sy = |v: f32| rect.max.y - (v - r.value_min) / (r.value_max - r.value_min) * rect.height();
        let to_time = |x: f32| clampf_std(r.time_min + (x - rect.min.x) / maxf(rect.width(), 1.0) * (r.time_max - r.time_min), r.time_min, r.time_max);
        let to_value = |y: f32| clampf_std(r.value_min + (rect.max.y - y) / maxf(rect.height(), 1.0) * (r.value_max - r.value_min), r.value_min, r.value_max);

        let mouse = self.input.mouse_pos;
        let hovered = rect.contains(mouse) && self.hovered_window == Some(win);
        let mut changed = false;

        // Hit test keys.
        let mut hover_key = -1i32;
        if hovered && !readonly {
            let mut best = 64.0f32;
            for (i, k) in curve.keys.iter().enumerate() {
                let d = length_sq(Vec2::new(sx(k.time), sy(k.value)) - mouse);
                if d < best {
                    best = d;
                    hover_key = i as i32;
                }
            }
        }

        if hovered && !readonly {
            if self.input.is_mouse_clicked(MouseButton::Left) {
                if self.input.is_mouse_double_clicked(MouseButton::Left) {
                    let nk = CurveKey { time: to_time(mouse.x), value: to_value(mouse.y), interp: CurveInterp::Linear };
                    curve.keys.push(nk);
                    sort_keys(curve);
                    for (i, k) in curve.keys.iter().enumerate() {
                        if k.time == nk.time && k.value == nk.value { cs.drag_key = i as i32; }
                    }
                    cs.dragging = true;
                    changed = true;
                } else if hover_key >= 0 {
                    cs.drag_key = hover_key;
                    cs.dragging = true;
                }
            }
            if self.input.is_mouse_clicked(MouseButton::Right) && hover_key >= 0 {
                curve.keys.remove(hover_key as usize);
                cs.dragging = false;
                cs.drag_key = -1;
                changed = true;
            }
        }

        if cs.dragging {
            if !self.input.is_mouse_down(MouseButton::Left) {
                cs.dragging = false;
                cs.drag_key = -1;
                sort_keys(curve);
            } else if cs.drag_key >= 0 && (cs.drag_key as usize) < curve.keys.len() {
                let k = &mut curve.keys[cs.drag_key as usize];
                k.time = to_time(mouse.x);
                k.value = to_value(mouse.y);
                changed = true;
            }
        }

        // ---- Draw ----
        let t = DrawTarget::Window(win);
        let (bg, border, grid) = (self.style_color(StyleColor::FrameBg, 1.0), self.style_color(StyleColor::Border, 1.0), self.style_color(StyleColor::Border, 0.6));
        let (grab, grab_hot, text, dis) = (
            self.style_color(StyleColor::SliderGrab, 1.0),
            self.style_color(StyleColor::SliderGrabActive, 1.0),
            self.style_color(StyleColor::Text, 1.0),
            self.style_color(StyleColor::TextDisabled, 1.0),
        );
        let curve_col = if curve.color.0 == COLOR_AUTO.0 { self.style_color(StyleColor::PlotLines, 1.0) } else { curve.color };
        {
            let dl = self.dl(t);
            dl.push_clip_rect(rect);
            dl.add_rect_filled_with(rect.min, rect.max, bg, rounding, DrawFlags::NONE);
            dl.add_rect_with(rect.min, rect.max, border, rounding, 1.0, DrawFlags::NONE);
            if flags.intersects(CurveEditorFlags::SHOW_GRID) {
                for i in 1..4 {
                    let x = rect.min.x + rect.width() * i as f32 / 4.0;
                    let y = rect.min.y + rect.height() * i as f32 / 4.0;
                    dl.add_line(Vec2::new(x, rect.min.y), Vec2::new(x, rect.max.y), grid);
                    dl.add_line(Vec2::new(rect.min.x, y), Vec2::new(rect.max.x, y), grid);
                }
            }
            // Curve samples.
            dl.path_clear();
            let samples = 2.max((rect.width() / 2.0) as i32);
            for i in 0..=samples {
                let tt = r.time_min + (r.time_max - r.time_min) * i as f32 / samples as f32;
                dl.path_line_to(Vec2::new(sx(tt), sy(curve_evaluate(curve, tt))));
            }
            dl.path_stroke_with(curve_col, false, 1.8);
            // Keys.
            for (i, k) in curve.keys.iter().enumerate() {
                let p = Vec2::new(sx(k.time), sy(k.value));
                let hot = i as i32 == hover_key || (cs.dragging && i as i32 == cs.drag_key);
                dl.add_circle_filled(p, if hot { 6.0 } else { 4.5 }, if hot { grab_hot } else { grab });
                dl.add_circle(p, if hot { 6.0 } else { 4.5 }, text);
            }
        }
        if curve.keys.is_empty() {
            self.dl_text(t, Vec2::new(rect.min.x + 10.0, rect.min.y + 8.0), dis, b"Double-click to add a key", 0.0);
        }
        if !curve.name.is_empty() {
            self.dl_text(t, Vec2::new(rect.min.x + 10.0, rect.max.y - fs - 6.0), dis, curve.name.as_bytes(), 0.0);
        }
        self.dl(t).pop_clip_rect();
        *self.enh().curves.entry(key).or_default() = cs;
        changed
    }

    /// Transport (play / pause / stop), a draggable playhead on a ruler and
    /// per-track keys (double-click adds, right-click deletes, drag changes
    /// the time). Returns true when the model changed.
    ///
    /// Uses `size = Vec2::ZERO`, `flags = TimelineFlags::SHOW_TRACKS`; [`timeline_with`](Self::timeline_with) takes every argument.
    pub fn timeline(&mut self, id: &str, tl: &mut Timeline) -> bool { self.timeline_with(id, tl, Vec2::ZERO, TimelineFlags::SHOW_TRACKS) }
    /// [`timeline`](Self::timeline) with every argument.
    ///
    /// Transport (play / pause / stop), a draggable playhead on a ruler and
    /// per-track keys (double-click adds, right-click deletes, drag changes
    /// the time). Returns true when the model changed.
    pub fn timeline_with(&mut self, id: &str, tl: &mut Timeline, size: Vec2, flags: TimelineFlags) -> bool {
        let Some(win) = self.current_window_for_items() else { return false };
        let rounding = self.style.frame_rounding;
        let show_tracks = flags.intersects(TimelineFlags::SHOW_TRACKS);
        tl.duration = maxf(tl.duration, 0.1);
        let mut changed = false;

        // ---- Transport ----
        self.push_id(id);
        if self.button(if tl.playing { "Pause" } else { "Play" }) {
            tl.playing = !tl.playing;
            changed = true;
        }
        self.same_line();
        if self.button("Stop") {
            tl.playing = false;
            tl.playhead = 0.0;
            changed = true;
        }
        self.same_line();
        let info = sprintf("%.2f / %.2f s", &[Arg::F(tl.playhead as f64), Arg::F(tl.duration as f64)]);
        self.text_disabled(cbuf(&info, 64));
        if tl.playing {
            tl.playhead += self.delta_time;
            if tl.playhead > tl.duration { tl.playhead %= tl.duration; }
        }

        let mut size = size;
        if size.x <= 0.0 { size.x = maxf(240.0, self.calc_item_width()); }
        let track_h = 22.0f32;
        let ruler_h = 22.0f32;
        let track_count = if show_tracks { tl.tracks.len() as i32 } else { 0 };
        if size.y <= 0.0 { size.y = ruler_h + track_count as f32 * track_h + 8.0; }
        let origin = self.win(win).cursor;
        let rect = Rect::new(origin, origin + size);
        let key = hash_str(id, self.id_seed()).0;
        let frame = self.frame_count;
        let mut ts = {
            let s = self.enh().curves.entry(key).or_default();
            s.last_frame = frame;
            *s
        };
        self.item_size(size, -1.0);
        let seed = self.id_seed();
        let _ = self.item_add(hash_str("##timeline_canvas", seed), rect);
        // As in C++, a clipped timeline returns with `id` still pushed (end_frame repairs the stack).
        if self.is_clipped(rect) { return false; }
        self.pop_id();

        let ruler = Rect::new(rect.min, Vec2::new(rect.max.x, rect.min.y + ruler_h));
        let lane_x0 = rect.min.x + 8.0;
        let lane_w = maxf(rect.width() - 16.0, 20.0);
        let duration = tl.duration;
        let tx = |t: f32| lane_x0 + clampf_std(t / duration, 0.0, 1.0) * lane_w;
        let to_time = |x: f32| clampf_std((x - lane_x0) / lane_w * duration, 0.0, duration);
        let lane_of = |t: i32| {
            Rect::new(Vec2::new(rect.min.x, rect.min.y + ruler_h + t as f32 * track_h), Vec2::new(rect.max.x, rect.min.y + ruler_h + (t + 1) as f32 * track_h))
        };

        let mouse = self.input.mouse_pos;
        let hovered = rect.contains(mouse) && self.hovered_window == Some(win);

        // ---- Ruler scrubbing ----
        if hovered && ruler.contains(mouse) && self.input.is_mouse_clicked(MouseButton::Left) {
            ts.scrubbing = true;
        }
        if ts.scrubbing {
            if self.input.is_mouse_down(MouseButton::Left) {
                tl.playhead = to_time(mouse.x);
                changed = true;
            } else {
                ts.scrubbing = false;
            }
        }

        // ---- Track keys ----
        let (mut hover_track, mut hover_key) = (-1i32, -1i32);
        if hovered && show_tracks {
            for (ti, track) in tl.tracks.iter().enumerate() {
                let lane = lane_of(ti as i32);
                if !lane.contains(mouse) { continue; }
                hover_track = ti as i32;
                let mut best = 64.0f32;
                for (k, key) in track.keys.iter().enumerate() {
                    let p = Vec2::new(tx(key.time), lane.center().y);
                    let d = length_sq(p - mouse);
                    if d < best {
                        best = d;
                        hover_key = k as i32;
                    }
                }
            }
        }
        if hover_track >= 0 {
            let dbl = self.input.is_mouse_double_clicked(MouseButton::Left);
            let clk = self.input.is_mouse_clicked(MouseButton::Left);
            let rclk = self.input.is_mouse_clicked(MouseButton::Right);
            let track = &mut tl.tracks[hover_track as usize];
            if dbl {
                track.keys.push(TimelineKey { time: to_time(mouse.x), selected: false });
                changed = true;
            } else if clk {
                ts.tl_track = hover_track;
                ts.tl_key = hover_key;
                ts.tl_drag = hover_key >= 0;
            } else if rclk && hover_key >= 0 {
                track.keys.remove(hover_key as usize);
                changed = true;
            }
        }
        if ts.tl_drag && ts.tl_track >= 0 && (ts.tl_track as usize) < tl.tracks.len() {
            let down = self.input.is_mouse_down(MouseButton::Left);
            let keys = &mut tl.tracks[ts.tl_track as usize].keys;
            if down && ts.tl_key >= 0 && (ts.tl_key as usize) < keys.len() {
                keys[ts.tl_key as usize].time = to_time(mouse.x);
                changed = true;
            } else {
                ts.tl_drag = false;
                ts.tl_key = -1;
                keys.sort_by(|a, b| by_time(a.time, b.time));
            }
        }

        // ---- Draw ----
        let t = DrawTarget::Window(win);
        let (bg, border, title_bg, tick_col, grid) = (
            self.style_color(StyleColor::FrameBg, 1.0),
            self.style_color(StyleColor::Border, 1.0),
            self.style_color(StyleColor::TitleBg, 1.0),
            self.style_color(StyleColor::TextDisabled, 0.8),
            self.style_color(StyleColor::Border, 0.35),
        );
        let (hdr, text, dis, grab, grab_act) = (
            self.style_color(StyleColor::Header, 0.5),
            self.style_color(StyleColor::Text, 1.0),
            self.style_color(StyleColor::TextDisabled, 1.0),
            self.style_color(StyleColor::SliderGrab, 1.0),
            self.style_color(StyleColor::SliderGrabActive, 1.0),
        );
        {
            let dl = self.dl(t);
            dl.push_clip_rect(rect);
            dl.add_rect_filled_with(rect.min, rect.max, bg, rounding, DrawFlags::NONE);
            dl.add_rect_with(rect.min, rect.max, border, rounding, 1.0, DrawFlags::NONE);
            dl.add_rect_filled(ruler.min, ruler.max, title_bg);
            // Ticks.
            for i in 0..=10 {
                let x = lane_x0 + lane_w * i as f32 / 10.0;
                dl.add_line(Vec2::new(x, ruler.max.y - 6.0), Vec2::new(x, ruler.max.y), tick_col);
                dl.add_line(Vec2::new(x, ruler.max.y), Vec2::new(x, rect.max.y), grid);
            }
        }
        // Track rows + keys.
        if show_tracks {
            for (ti, track) in tl.tracks.iter().enumerate() {
                let lane = lane_of(ti as i32);
                if ti as i32 == hover_track { self.dl(t).add_rect_filled(lane.min, lane.max, hdr); }
                self.dl_text(t, Vec2::new(lane.min.x + 6.0, lane.min.y + 3.0), if track.muted { dis } else { text }, track.name.as_bytes(), 0.0);
                let dl = self.dl(t);
                for k in &track.keys {
                    let p = Vec2::new(tx(k.time), lane.center().y);
                    let c = if k.selected { grab_act } else { grab };
                    dl.add_quad_filled(Vec2::new(p.x, p.y - 5.0), Vec2::new(p.x + 5.0, p.y), Vec2::new(p.x, p.y + 5.0), Vec2::new(p.x - 5.0, p.y), c);
                }
            }
        }
        // Playhead.
        let px = tx(tl.playhead);
        let dl = self.dl(t);
        dl.add_line_with(Vec2::new(px, ruler.min.y), Vec2::new(px, rect.max.y), grab_act, 2.0);
        dl.add_triangle_filled(Vec2::new(px - 5.0, ruler.min.y), Vec2::new(px + 5.0, ruler.min.y), Vec2::new(px, ruler.min.y + 7.0), grab_act);
        dl.pop_clip_rect();
        *self.enh().curves.entry(key).or_default() = ts;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::Event;
    use crate::Cond;

    #[test]
    fn evaluate_modes_and_edges() {
        let mut c = Curve::default();
        assert_eq!(curve_evaluate(&c, 0.5), 0.0);
        c.keys = vec![
            CurveKey { time: 0.0, value: 0.0, interp: CurveInterp::Linear },
            CurveKey { time: 1.0, value: 1.0, interp: CurveInterp::Smooth },
            CurveKey { time: 2.0, value: 3.0, interp: CurveInterp::Step },
            CurveKey { time: 3.0, value: 5.0, interp: CurveInterp::Linear },
        ];
        assert_eq!(curve_evaluate(&c, -1.0), 0.0);
        assert_eq!(curve_evaluate(&c, 0.25), 0.25);
        assert_eq!(curve_evaluate(&c, 1.5), 1.0 + 2.0 * 0.5);
        assert_eq!(curve_evaluate(&c, 2.5), 3.0);
        assert_eq!(curve_evaluate(&c, 9.0), 5.0);
        assert_eq!(curve_evaluate(&c, 1.0), 1.0);
    }

    fn frame(ctx: &mut Context, curve: &mut Curve, tl: &mut Timeline) -> (bool, bool, Vec2) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(500.0, 500.0));
        ctx.begin("curves");
        let origin = ctx.get_cursor_screen_pos();
        let a = ctx.curve_editor_with("c", curve, CurveEditorRange::default(), Vec2::new(200.0, 100.0), CurveEditorFlags::SHOW_GRID);
        let b = ctx.timeline("t", tl);
        ctx.end();
        ctx.render();
        (a, b, origin)
    }

    #[test]
    fn double_click_adds_a_key_and_play_advances() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut curve = Curve { name: "gain".into(), ..Curve::default() };
        let mut tl = Timeline { tracks: vec![TimelineTrack { name: "pos".into(), ..Default::default() }], ..Default::default() };
        let (_, _, origin) = frame(&mut ctx, &mut curve, &mut tl);
        let p = origin + Vec2::new(50.0, 50.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, &mut curve, &mut tl);
        for _ in 0..2 {
            ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
            frame(&mut ctx, &mut curve, &mut tl);
            ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
            frame(&mut ctx, &mut curve, &mut tl);
        }
        assert_eq!(curve.keys.len(), 1);
        assert!((curve.keys[0].time - 0.25).abs() < 1e-5 && (curve.keys[0].value - 0.5).abs() < 1e-5, "{:?}", curve.keys[0]);
        tl.playing = true;
        frame(&mut ctx, &mut curve, &mut tl);
        assert!((tl.playhead - 0.1).abs() < 1e-6);
    }
}
