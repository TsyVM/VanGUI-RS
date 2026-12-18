//! Arrow buttons, line / histogram plots (port of `src/widgets/vg_misc.vg`),
//! images and image buttons (`vg_image.vg`), the splitter (`vg_splitter.vg`)
//! and the toggle switch (`vg_toggle.vg`).

use std::cmp::Ordering;

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::{hash_int, hash_str};
use crate::core::input_types::MouseCursor;
use crate::core::math::{clampf, maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{Color, Rect, TextureId, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::text::layout::visible_label;

/// "Use the data's own min / max" for a plot scale (`FLT_MAX` in C++).
pub const PLOT_AUTO_SCALE: f32 = 3.4e38;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlotType {
    Lines,
    Histogram,
}

impl Context {
    /// A square button with an arrow; true when clicked.
    pub fn arrow_button(&mut self, str_id: &str, dir: Dir) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let fp = self.style.frame_padding;
        let sz = self.style.font_size + fp.y * 2.0;
        let id = hash_str(if str_id.is_empty() { "##arrow" } else { str_id }, self.id_seed());
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + Vec2::new(sz, sz));
        self.item_size(Vec2::new(sz, sz), -1.0);
        self.item_add(id, bb);
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        let col = self.style_color(if held { StyleColor::ButtonActive } else if hovered { StyleColor::ButtonHovered } else { StyleColor::Button }, 1.0);
        let t = DrawTarget::Window(wi);
        self.render_frame(t, bb.min, bb.max, col, true, -1.0);
        let tc = self.style_color(StyleColor::Text, 1.0);
        self.render_arrow(t, Vec2::new(bb.min.x + fp.y, bb.min.y + fp.y), tc, dir, 1.0);
        pressed
    }

    fn plot_ex(&mut self, kind: PlotType, label: &str, values: &[f32], offset: i32, overlay: &str, mut scale_min: f32, mut scale_max: f32,
               mut graph_size: Vec2) {
        let Some(wi) = self.current_window_for_items() else { return };
        let fp = self.style.frame_padding;
        let isx = self.style.item_inner_spacing.x;
        if graph_size.x <= 0.0 {
            graph_size.x = self.calc_item_width();
        }
        if graph_size.y <= 0.0 {
            graph_size.y = self.style.font_size * 3.0 + fp.y * 2.0;
        }
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let lw = self.calc_text_size_with(vis, false, 0.0).x;
        let c = self.win(wi).cursor;
        let frame = Rect::new(c, c + graph_size);
        self.item_size(Vec2::new(graph_size.x + if lw > 0.0 { isx + lw } else { 0.0 }, graph_size.y), -1.0);
        let hovered = self.item_add(id, frame);
        if self.is_clipped(frame) {
            return;
        }
        let t = DrawTarget::Window(wi);
        let fbg = self.style_color(StyleColor::FrameBg, 1.0);
        self.render_frame(t, frame.min, frame.max, fbg, true, -1.0);
        if lw > 0.0 {
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(frame.max.x + isx, frame.min.y + fp.y), tc, vis.as_bytes(), 0.0);
        }
        let count = values.len() as i32;
        if count <= 0 {
            return;
        }
        let at = |i: i32| values[(((i + offset) % count + count) % count) as usize];
        if scale_min == PLOT_AUTO_SCALE || scale_max == PLOT_AUTO_SCALE {
            let (mut mn, mut mx) = (3.4e38f32, -3.4e38f32);
            for i in 0..count {
                let v = at(i);
                if v.is_finite() {
                    mn = minf(mn, v);
                    mx = maxf(mx, v);
                }
            }
            if scale_min == PLOT_AUTO_SCALE {
                scale_min = mn;
            }
            if scale_max == PLOT_AUTO_SCALE {
                scale_max = mx;
            }
        }
        if scale_max.partial_cmp(&scale_min) != Some(Ordering::Greater) {
            scale_max = scale_min + 1.0;
        }
        let inner = Rect::new(frame.min + fp, frame.max - fp);
        let range = scale_max - scale_min;
        let y_of = |v: f32| inner.max.y - clampf((v - scale_min) / range, 0.0, 1.0) * inner.height();

        let mut hovered_idx = -1i32;
        if hovered && inner.contains(self.input.mouse_pos) {
            let tt = (self.input.mouse_pos.x - inner.min.x) / maxf(inner.width(), 1.0);
            let n = if kind == PlotType::Lines { count - 1 } else { count };
            hovered_idx = ((tt * n as f32 + if kind == PlotType::Lines { 0.5 } else { 0.0 }) as i32).clamp(0, count - 1);
        }
        self.dl(t).push_clip_rect(inner);
        if kind == PlotType::Lines {
            let lc = self.style_color(StyleColor::PlotLines, 1.0);
            let hc = self.style_color(StyleColor::PlotLinesHovered, 1.0);
            let x_of = |i: i32| inner.min.x + inner.width() * if count > 1 { i as f32 / (count - 1) as f32 } else { 0.5 };
            let dl = self.dl(t);
            dl.path_clear();
            for i in 0..count {
                dl.path_line_to(Vec2::new(x_of(i), y_of(at(i))));
            }
            dl.path_stroke_with(lc, false, 1.5);
            if hovered_idx >= 0 {
                dl.add_circle_filled(Vec2::new(x_of(hovered_idx), y_of(at(hovered_idx))), 3.0, hc);
            }
        } else {
            let bw = inner.width() / count as f32;
            let y0 = y_of(clampf(0.0, scale_min, scale_max));
            let (hc, nc) = (self.style_color(StyleColor::PlotHistogramHovered, 1.0), self.style_color(StyleColor::PlotHistogram, 1.0));
            let dl = self.dl(t);
            for i in 0..count {
                let x = inner.min.x + bw * i as f32;
                let y = y_of(at(i));
                let c = if i == hovered_idx { hc } else { nc };
                dl.add_rect_filled(Vec2::new(x + 1.0, minf(y, y0)), Vec2::new(x + maxf(bw - 1.0, 1.0), maxf(y, y0)), c);
            }
        }
        self.dl(t).pop_clip_rect();
        if !overlay.is_empty() {
            let ow = self.calc_text_size_with(overlay, false, 0.0).x;
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(frame.min.x + (graph_size.x - ow) * 0.5, frame.min.y + fp.y), tc, overlay.as_bytes(), 0.0);
        }
        if hovered_idx >= 0 && self.begin_tooltip() {
            let s = sprintf("%d: %.3f", &[Arg::I(hovered_idx as i64), Arg::F(at(hovered_idx) as f64)]);
            self.text(&s);
            self.end_tooltip();
        }
    }

    /// A line graph of `values` starting at `values_offset` (scales
    /// [`PLOT_AUTO_SCALE`] = from the data; size 0 = item width x 3 lines).
    ///
    /// Uses `values_offset = 0`, `overlay = ""`, `scale_min = f32::MAX`, `scale_max = f32::MAX`, `graph_size = Vec2::ZERO`; [`plot_lines_with`](Self::plot_lines_with) takes every argument.
    pub fn plot_lines(&mut self, label: &str, values: &[f32]) { self.plot_lines_with(label, values, 0, "", f32::MAX, f32::MAX, Vec2::ZERO) }
    /// [`plot_lines`](Self::plot_lines) with every argument.
    ///
    /// A line graph of `values` starting at `values_offset` (scales
    /// [`PLOT_AUTO_SCALE`] = from the data; size 0 = item width x 3 lines).
    pub fn plot_lines_with(&mut self, label: &str, values: &[f32], values_offset: i32, overlay: &str, scale_min: f32, scale_max: f32,
                      graph_size: Vec2) {
        self.plot_ex(PlotType::Lines, label, values, values_offset, overlay, scale_min, scale_max, graph_size);
    }

    /// A histogram of `values` (see [`Context::plot_lines`]).
    ///
    /// Uses `values_offset = 0`, `overlay = ""`, `scale_min = f32::MAX`, `scale_max = f32::MAX`, `graph_size = Vec2::ZERO`; [`plot_histogram_with`](Self::plot_histogram_with) takes every argument.
    pub fn plot_histogram(&mut self, label: &str, values: &[f32]) { self.plot_histogram_with(label, values, 0, "", f32::MAX, f32::MAX, Vec2::ZERO) }
    /// [`plot_histogram`](Self::plot_histogram) with every argument.
    ///
    /// A histogram of `values` (see [`Context::plot_lines`]).
    pub fn plot_histogram_with(&mut self, label: &str, values: &[f32], values_offset: i32, overlay: &str, scale_min: f32, scale_max: f32,
                          graph_size: Vec2) {
        self.plot_ex(PlotType::Histogram, label, values, values_offset, overlay, scale_min, scale_max, graph_size);
    }

    /// A textured rectangle at the cursor (`tint` with zero alpha = white).
    ///
    /// Uses `uv0 = Vec2::ZERO`, `uv1 = Vec2::new(1.0, 1.0)`, `tint = Color::WHITE`; [`image_with`](Self::image_with) takes every argument.
    pub fn image(&mut self, tex: TextureId, size: Vec2) { self.image_with(tex, size, Vec2::ZERO, Vec2::new(1.0, 1.0), Color::WHITE) }
    /// [`image`](Self::image) with every argument.
    ///
    /// A textured rectangle at the cursor (`tint` with zero alpha = white).
    pub fn image_with(&mut self, tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2, tint: Color) {
        let Some(wi) = self.current_window else { return };
        let pos = self.win(wi).cursor;
        let bb = Rect::new(pos, pos + size);
        let col = if tint.a() > 0 { tint } else { Color::rgb(255, 255, 255) };
        self.win_mut(wi).draw_list.add_image_with(tex, pos, pos + size, uv0, uv1, col);
        // ID from the texture handle itself.
        let id = hash_int((tex.0 ^ (tex.0 >> 32)) as i32, self.id_seed());
        self.item_add(id, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
    }

    /// An image inside a button frame; true when clicked.
    ///
    /// Uses `uv0 = Vec2::ZERO`, `uv1 = Vec2::new(1.0, 1.0)`; [`image_button_with`](Self::image_button_with) takes every argument.
    pub fn image_button(&mut self, str_id: &str, tex: TextureId, size: Vec2) -> bool { self.image_button_with(str_id, tex, size, Vec2::ZERO, Vec2::new(1.0, 1.0)) }
    /// [`image_button`](Self::image_button) with every argument.
    ///
    /// An image inside a button frame; true when clicked.
    pub fn image_button_with(&mut self, str_id: &str, tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2) -> bool {
        let Some(wi) = self.current_window else { return false };
        let fp = self.style.frame_padding;
        let id = hash_str(str_id, self.id_seed());
        let padded = Vec2::new(size.x + fp.x * 2.0, size.y + fp.y * 2.0);
        let pos = self.win(wi).cursor;
        let bb = Rect::new(pos, pos + padded);
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        self.item_add(id, bb);
        let bg = self.style.colors[if held { StyleColor::ButtonActive } else if hovered { StyleColor::ButtonHovered } else { StyleColor::Button }];
        let r = self.style.frame_rounding;
        let dl = &mut self.win_mut(wi).draw_list;
        dl.add_rect_filled_with(bb.min, bb.max, bg, r, DrawFlags::NONE);
        let img_min = Vec2::new(pos.x + fp.x, pos.y + fp.y);
        dl.add_image_with(tex, img_min, img_min + size, uv0, uv1, Color::rgba(255, 255, 255, 255));
        self.item_size(padded, -1.0);
        pressed
    }

    /// A draggable bar between two regions whose sizes it trades; true when they changed.
    ///
    /// Uses `min_a = 10.0`, `min_b = 10.0`; [`splitter_with`](Self::splitter_with) takes every argument.
    pub fn splitter(&mut self, vertical: bool, thickness: f32, size_a: &mut f32, size_b: &mut f32) -> bool { self.splitter_with(vertical, thickness, size_a, size_b, 10.0, 10.0) }
    /// [`splitter`](Self::splitter) with every argument.
    ///
    /// A draggable bar between two regions whose sizes it trades; true when they changed.
    pub fn splitter_with(&mut self, vertical: bool, thickness: f32, size_a: &mut f32, size_b: &mut f32, min_a: f32, min_b: f32) -> bool {
        let Some(wi) = self.current_window else { return false };
        let id = hash_str(if vertical { "##vsplit" } else { "##hsplit" }, self.id_seed());
        let pos = self.win(wi).cursor;
        let avail = self.get_content_region_avail();
        let size = if vertical { Vec2::new(thickness, avail.y) } else { Vec2::new(avail.x, thickness) };
        let bb = Rect::new(pos, pos + size);
        self.item_add(id, bb);
        let (_, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);

        let mut changed = false;
        if held {
            let delta = if vertical { self.input.mouse_pos.x - self.input.mouse_pos_prev.x } else { self.input.mouse_pos.y - self.input.mouse_pos_prev.y };
            if delta != 0.0 {
                let new_a = *size_a + delta;
                let new_b = *size_b - delta;
                if new_a >= min_a && new_b >= min_b {
                    *size_a = new_a;
                    *size_b = new_b;
                } else if new_a < min_a {
                    let diff = min_a - *size_a;
                    *size_a = min_a;
                    *size_b = maxf(min_b, *size_b - diff);
                } else {
                    let diff = min_b - *size_b;
                    *size_b = min_b;
                    *size_a = maxf(min_a, *size_a - diff);
                }
                changed = true;
            }
        }
        // Visual.
        let col = self.style.colors[if held { StyleColor::SeparatorActive } else if hovered { StyleColor::SeparatorHovered } else { StyleColor::Separator }];
        let center = Vec2::new((bb.min.x + bb.max.x) * 0.5, (bb.min.y + bb.max.y) * 0.5);
        let grip = Color::rgba(200, 200, 200, 180);
        let (dot_r, gap) = (1.5f32, 6.0f32);
        let dl = &mut self.win_mut(wi).draw_list;
        dl.add_rect_filled(bb.min, bb.max, col);
        if vertical {
            dl.add_circle_filled(Vec2::new(center.x, center.y - gap), dot_r, grip);
            dl.add_circle_filled(center, dot_r, grip);
            dl.add_circle_filled(Vec2::new(center.x, center.y + gap), dot_r, grip);
        } else {
            dl.add_circle_filled(Vec2::new(center.x - gap, center.y), dot_r, grip);
            dl.add_circle_filled(center, dot_r, grip);
            dl.add_circle_filled(Vec2::new(center.x + gap, center.y), dot_r, grip);
        }
        // Cursor hint.
        if hovered || held {
            self.mouse_cursor = if vertical { MouseCursor::ResizeEW } else { MouseCursor::ResizeNS };
        }
        self.item_add(id, bb);
        self.item_size(size, -1.0);
        self.item_state.last_item_rect = bb;
        changed
    }

    fn toggle_impl(&mut self, label: &str, value: &mut bool, description: Option<&str>) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let id = hash_str(label, self.id_seed());
        let vis = visible_label(label);
        let st = &self.style;
        let (fs, fp, isx) = (st.font_size, st.frame_padding, st.item_inner_spacing.x);
        let h = fs + fp.y * 2.0;
        let tw = h * 1.8;
        let label_w = if vis.is_empty() { 0.0 } else { isx + self.calc_text_size_with(vis, true, 0.0).x };
        let desc_w = description.map_or(0.0, |d| self.calc_text_size_with(d, true, 0.0).x + isx);
        let desc_h = if description.is_some() { fs + 2.0 } else { 0.0 };
        let pos = self.win(wi).cursor;
        let size = Vec2::new(tw + maxf(label_w, desc_w), h + desc_h);
        let bb = Rect::new(pos, pos + size);
        let track = Rect::new(pos, pos + Vec2::new(tw, h));

        self.item_size_framed(size);
        let hov = self.item_add(id, bb);
        if !hov && self.is_clipped(bb) && self.item_state.active_id != id {
            return false;
        }
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        if pressed {
            *value = !*value;
            self.mark_item_edited(id);
        }

        let tt = self.anim_lerp(id, if *value { 1.0 } else { 0.0 }, 12.0);
        let off = self.style_color(if hovered { StyleColor::FrameBgHovered } else { StyleColor::FrameBg }, 1.0);
        let on = self.style_color(StyleColor::CheckMark, 1.0);
        let track_col = off.blend(on, clampf(tt, 0.0, 1.0));
        let r = h * 0.5;
        let t = DrawTarget::Window(wi);
        self.dl(t).add_rect_filled_with(track.min, track.max, track_col, r, DrawFlags::NONE);
        let knob_r = r - 2.0;
        let knob = Vec2::new(track.min.x + r + tt * (tw - h), track.min.y + r);
        let dl = self.dl(t);
        dl.add_circle_filled(Vec2::new(knob.x, knob.y + 1.0), knob_r + 1.0, Color::rgba(0, 0, 0, 50));
        dl.add_circle_filled(knob, knob_r, if held { Color::rgb(225, 225, 225) } else { Color::rgb(255, 255, 255) });

        let tx = track.max.x + isx;
        if !vis.is_empty() {
            let tc = self.style_color(StyleColor::Text, 1.0);
            self.dl_text(t, Vec2::new(tx, pos.y + fp.y), tc, vis.as_bytes(), 0.0);
        }
        if let Some(d) = description {
            let dc = self.style_color(StyleColor::TextDisabled, 1.0);
            self.dl_text(t, Vec2::new(tx, pos.y + h), dc, d.as_bytes(), 0.0);
        }
        pressed
    }

    /// An animated on / off switch; true when flipped.
    pub fn toggle(&mut self, label: &str, value: &mut bool) -> bool { self.toggle_impl(label, value, None) }

    /// A switch with a greyed description line under its label.
    pub fn toggle_ex(&mut self, label: &str, value: &mut bool, description: &str) -> bool {
        self.toggle_impl(label, value, Some(description))
    }
}
