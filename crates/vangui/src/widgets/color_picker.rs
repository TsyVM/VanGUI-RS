//! Colour edit / colour picker / colour button (port of
//! `src/widgets/vg_color_picker.vg`).
//!
//! ```text
//! ctx.color_edit4("Tint", &mut rgba, ColorEditFlags::NONE);            // fields + swatch
//! ctx.color_edit3("Sky", &mut rgb, ColorEditFlags::DISPLAY_HEX);       // #RRGGBB field
//! ctx.color_picker4("Pick", &mut rgba, ColorEditFlags::PICKER_HUE_WHEEL, Some(&original));
//! ```
//!
//! Flags left unset in a group (display RGB/HSV/Hex, data Uint8/Float, picker
//! bar/wheel, input RGB/HSV) come from [`Context::set_color_edit_options`],
//! which the right-click options menu also changes. Colours are never
//! written outside [0, 1] unless HDR is set.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ButtonFlags, ColorEditFlags, DragDropFlags, HoveredFlags, InputTextFlags, SelectableFlags, SliderFlags, WindowFlags};
use crate::core::id::hash_str;
use crate::core::input_types::MouseButton;
use crate::core::math::{clampf, maxf, minf, TWO_PI};
use crate::core::style::{color_convert_hsv_to_rgb, color_convert_rgb_to_hsv};
use crate::core::style_types::{Dir, StyleColor};
use crate::core::types::{length_sq, Color, Id, Rect, Vec2};
use crate::core::window_state::WindowKind;
use crate::draw::draw_list::{DrawFlags, DrawList};
use crate::text::layout::visible_label;

const DISPLAY_MASK: ColorEditFlags =
    ColorEditFlags::DISPLAY_RGB.with(ColorEditFlags::DISPLAY_HSV).with(ColorEditFlags::DISPLAY_HEX);
const DATA_MASK: ColorEditFlags = ColorEditFlags::UINT8.with(ColorEditFlags::FLOAT);
const PICKER_MASK: ColorEditFlags = ColorEditFlags::PICKER_HUE_BAR.with(ColorEditFlags::PICKER_HUE_WHEEL);
const INPUT_MASK: ColorEditFlags = ColorEditFlags::INPUT_RGB.with(ColorEditFlags::INPUT_HSV);
const DEFAULTS: ColorEditFlags = ColorEditFlags::DISPLAY_RGB
    .with(ColorEditFlags::UINT8)
    .with(ColorEditFlags::PICKER_HUE_BAR)
    .with(ColorEditFlags::INPUT_RGB);

fn draw_checker(dl: &mut DrawList, bb: Rect, cell: f32) {
    dl.add_rect_filled(bb.min, bb.max, Color::rgba(204, 204, 204, 255));
    let cell = maxf(cell, 2.0);
    let mut y = bb.min.y;
    while y < bb.max.y {
        let odd = ((y - bb.min.y) / cell) as i32 % 2 != 0;
        let mut x = bb.min.x + if odd { cell } else { 0.0 };
        while x < bb.max.x {
            dl.add_rect_filled(
                Vec2::new(x, y),
                Vec2::new(minf(x + cell, bb.max.x), minf(y + cell, bb.max.y)),
                Color::rgba(140, 140, 140, 255),
            );
            x += cell * 2.0;
        }
        y += cell;
    }
}

/// A colour swatch with the alpha display the flags ask for.
fn draw_swatch(dl: &mut DrawList, bb: Rect, col: &[f32; 4], flags: ColorEditFlags, rounding: f32) {
    let show_alpha = !flags.intersects(ColorEditFlags::NO_ALPHA) && !flags.intersects(ColorEditFlags::ALPHA_OPAQUE);
    let a = if show_alpha { clampf(col[3], 0.0, 1.0) } else { 1.0 };
    let opaque = Color::from_float(col[0], col[1], col[2], 1.0);
    let c = Color::from_float(col[0], col[1], col[2], a);
    if a >= 1.0 {
        dl.add_rect_filled_with(bb.min, bb.max, opaque, rounding, DrawFlags::NONE);
        return;
    }
    if flags.intersects(ColorEditFlags::ALPHA_NO_BG) {
        dl.add_rect_filled_with(bb.min, bb.max, c, rounding, DrawFlags::NONE);
        return;
    }
    let cell = maxf(4.0, (bb.height() * 0.25).floor());
    if flags.intersects(ColorEditFlags::ALPHA_PREVIEW_HALF) {
        let mid = ((bb.min.x + bb.max.x) * 0.5).floor();
        dl.add_rect_filled_with(bb.min, Vec2::new(mid, bb.max.y), opaque, rounding, DrawFlags::ROUND_CORNERS_LEFT);
        let right = Rect::new(Vec2::new(mid, bb.min.y), bb.max);
        dl.push_clip_rect(right);
        draw_checker(dl, right, cell);
        dl.add_rect_filled(right.min, bb.max, c);
        dl.pop_clip_rect();
        return;
    }
    dl.push_clip_rect(bb);
    draw_checker(dl, bb, cell);
    dl.add_rect_filled(bb.min, bb.max, c);
    dl.pop_clip_rect();
}

fn to_rgb(input: &[f32], out: &mut [f32; 4], hsv: bool) {
    if hsv {
        (out[0], out[1], out[2]) = color_convert_hsv_to_rgb(input[0], input[1], input[2]);
    } else {
        out[..3].copy_from_slice(&input[..3]);
    }
}

fn parse_hex(buf: &str, out: &mut [f32; 4], alpha: bool) -> bool {
    let mut v = [0u32, 0, 0, 255];
    let b = buf.as_bytes();
    let mut p = if b.first() == Some(&b'#') { 1 } else { 0 };
    let mut got = 0;
    while got < 4 {
        let mut byte = 0u32;
        let mut digits = 0;
        while digits < 2 {
            let Some(nibble) = b.get(p + digits).and_then(|&ch| (ch as char).to_digit(16)) else { break };
            byte = (byte << 4) | nibble;
            digits += 1;
        }
        if digits != 2 {
            break;
        }
        v[got] = byte;
        p += 2;
        got += 1;
    }
    if got < 3 {
        return false;
    }
    for i in 0..3 {
        out[i] = v[i] as f32 / 255.0;
    }
    if alpha {
        out[3] = (if got >= 4 { v[3] } else { 255 }) as f32 / 255.0;
    }
    true
}

/// Corners of the SV triangle inside the hue ring: `[0]` = pure hue,
/// `[1]` = black, `[2]` = white.
fn wheel_triangle(center: Vec2, r: f32, hue: f32) -> [Vec2; 3] {
    let a = hue * TWO_PI;
    core::array::from_fn(|i| {
        let ang = a + i as f32 * (TWO_PI / 3.0);
        Vec2::new(center.x + ang.cos() * r, center.y + ang.sin() * r)
    })
}

fn f32s_to_bytes(v: &[f32]) -> Vec<u8> { v.iter().flat_map(|f| f.to_ne_bytes()).collect() }
fn bytes_to_f32(b: &[u8], i: usize) -> f32 { f32::from_ne_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]) }

impl Context {
    /// The flags the colour widgets use for groups the caller leaves empty.
    pub fn set_color_edit_options(&mut self, flags: ColorEditFlags) { self.color_edit_options = flags; }
    pub fn color_edit_options(&self) -> ColorEditFlags { self.color_edit_options }

    /// Fills every group the caller left empty from the options (then the defaults).
    fn ce_resolve_flags(&self, flags: ColorEditFlags) -> ColorEditFlags {
        let opts = self.color_edit_options;
        let mut f = flags;
        for mask in [DISPLAY_MASK, DATA_MASK, PICKER_MASK, INPUT_MASK] {
            if f.intersects(mask) {
                continue;
            }
            let from_opts = opts & mask;
            f |= if !from_opts.is_empty() { from_opts } else { DEFAULTS & mask };
        }
        f
    }

    /// Drag source for colours (types "_COL3F" / "_COL4F").
    fn ce_drag_source(&mut self, rgba: &[f32; 4], flags: ColorEditFlags) {
        if flags.intersects(ColorEditFlags::NO_DRAG_DROP) || !self.begin_drag_drop_source_with(DragDropFlags::SOURCE_NO_PREVIEW_TOOLTIP) {
            return;
        }
        let alpha = !flags.intersects(ColorEditFlags::NO_ALPHA);
        let n = if alpha { 4 } else { 3 };
        let _ = self.set_drag_drop_payload(if alpha { "_COL4F" } else { "_COL3F" }, &f32s_to_bytes(&rgba[..n]));
        self.end_drag_drop_source();
    }

    fn ce_drop_target(&mut self, rgba: &mut [f32; 4], alpha: bool, flags: ColorEditFlags) -> bool {
        if flags.intersects(ColorEditFlags::NO_DRAG_DROP) || !self.begin_drag_drop_target() {
            return false;
        }
        let mut got = false;
        if let Some(p) = self.accept_drag_drop_payload(Some("_COL4F")).filter(|p| p.len() >= 16) {
            for (i, v) in rgba.iter_mut().enumerate().take(if alpha { 4 } else { 3 }) {
                *v = bytes_to_f32(p, i);
            }
            got = true;
        } else if let Some(q) = self.accept_drag_drop_payload(Some("_COL3F")).filter(|q| q.len() >= 12) {
            for (i, v) in rgba.iter_mut().enumerate().take(3) {
                *v = bytes_to_f32(q, i);
            }
            got = true;
        }
        self.end_drag_drop_target();
        got
    }

    /// Right-click menu that changes the options (display + data type).
    fn ce_options_popup(&mut self, popup: Id, flags: ColorEditFlags) {
        if flags.intersects(ColorEditFlags::NO_OPTIONS) {
            return;
        }
        if self.item_state.last_item_hovered && self.input.is_mouse_clicked(MouseButton::Right) {
            self.open_popup_ex(popup, false);
        }
        if !self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::Popup, None, None) {
            return;
        }
        let mut opts = self.ce_resolve_flags(ColorEditFlags::NONE);
        let mut pick = |ctx: &mut Context, name: &str, mask: ColorEditFlags, value: ColorEditFlags| {
            if ctx.selectable_with(name, opts.intersects(value), SelectableFlags::NONE, Vec2::ZERO) {
                opts = (opts & !mask) | value;
            }
        };
        pick(self, "RGB", DISPLAY_MASK, ColorEditFlags::DISPLAY_RGB);
        pick(self, "HSV", DISPLAY_MASK, ColorEditFlags::DISPLAY_HSV);
        pick(self, "Hex", DISPLAY_MASK, ColorEditFlags::DISPLAY_HEX);
        self.separator();
        pick(self, "0..255", DATA_MASK, ColorEditFlags::UINT8);
        pick(self, "0.00..1.00", DATA_MASK, ColorEditFlags::FLOAT);
        self.color_edit_options = opts;
        self.end_popup();
    }

    /// The edit fields alone (no swatch, no label). `rgb` is RGB(A) in/out.
    fn ce_fields(&mut self, rgb: &mut [f32; 4], alpha: bool, flags: ColorEditFlags, width: f32, base: Id) -> bool {
        let sp = self.style.item_inner_spacing.x;
        if flags.intersects(ColorEditFlags::DISPLAY_HEX) {
            let c = Color::from_float(rgb[0], rgb[1], rgb[2], if alpha { rgb[3] } else { 1.0 });
            let mut buf = if alpha {
                format!("#{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a())
            } else {
                format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
            };
            self.set_next_item_width(maxf(1.0, width));
            return self.input_text_with("##hex", &mut buf, InputTextFlags::CHARS_NO_BLANK | InputTextFlags::CHARS_UPPERCASE)
                && parse_hex(&buf, rgb, alpha);
        }
        // RGB or HSV fields. HSV keeps the hue/saturation of greys in storage.
        let hsv = flags.intersects(ColorEditFlags::DISPLAY_HSV);
        let as_float = flags.intersects(ColorEditFlags::FLOAT);
        let hdr = flags.intersects(ColorEditFlags::HDR);
        let mut v = [rgb[0], rgb[1], rgb[2], if alpha { rgb[3] } else { 1.0 }];
        let hue_key = hash_str("#fhue", base);
        let sat_key = hash_str("#fsat", base);
        if hsv {
            (v[0], v[1], v[2]) = color_convert_rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
            if v[1] <= 0.0001 || v[2] <= 0.0001 {
                v[0] = self.state_storage.get_float(hue_key, v[0]);
                if v[2] <= 0.0001 {
                    v[1] = self.state_storage.get_float(sat_key, v[1]);
                }
            }
        }
        let n = if alpha { 4 } else { 3 };
        let each = maxf(1.0, ((width - sp * (n - 1) as f32) / n as f32).floor());
        const IDS: [&str; 4] = ["##X", "##Y", "##Z", "##W"];
        const RGB_I: [&str; 4] = ["R:%3d", "G:%3d", "B:%3d", "A:%3d"];
        const HSV_I: [&str; 4] = ["H:%3d", "S:%3d", "V:%3d", "A:%3d"];
        const RGB_F: [&str; 4] = ["R:%0.3f", "G:%0.3f", "B:%0.3f", "A:%0.3f"];
        const HSV_F: [&str; 4] = ["H:%0.3f", "S:%0.3f", "V:%0.3f", "A:%0.3f"];
        let markers = if flags.intersects(ColorEditFlags::NO_COLOR_MARKERS) { SliderFlags::NONE } else { SliderFlags::COLOR_MARKERS };
        let mut edited = false;
        for i in 0..n {
            if i > 0 {
                self.same_line_with(0.0, sp);
            }
            self.set_next_item_width(if i == n - 1 { maxf(1.0, width - (each + sp) * (n - 1) as f32) } else { each });
            self.color_marker_index = if hsv && i < 3 { -1 } else { i as i32 };
            if as_float {
                let mx = if hdr && !hsv && i < 3 { f32::MAX } else { 1.0 };
                edited |= self.drag_float_with(IDS[i], &mut v[i], 1.0 / 255.0, 0.0, mx, if hsv { HSV_F[i] } else { RGB_F[i] }, markers);
            } else {
                let mut iv = (clampf(v[i], 0.0, 1.0) * 255.0).round() as i32;
                if self.drag_int_with(IDS[i], &mut iv, 1.0, 0, 255, if hsv { HSV_I[i] } else { RGB_I[i] }, markers) {
                    v[i] = iv.clamp(0, 255) as f32 / 255.0;
                    edited = true;
                }
            }
        }
        self.color_marker_index = -1;
        if !edited {
            return false;
        }
        if hsv {
            self.state_storage.set_float(hue_key, v[0]);
            self.state_storage.set_float(sat_key, v[1]);
            (rgb[0], rgb[1], rgb[2]) = color_convert_hsv_to_rgb(clampf(v[0], 0.0, 1.0), clampf(v[1], 0.0, 1.0), clampf(v[2], 0.0, 1.0));
        } else {
            rgb[..3].copy_from_slice(&v[..3]);
        }
        if alpha {
            rgb[3] = clampf(v[3], 0.0, 1.0);
        }
        true
    }

    /// A colour swatch button; true when clicked. `size` 0 = frame height.
    ///
    /// Uses `size = Vec2::ZERO`; [`color_button_with`](Self::color_button_with) takes every argument.
    pub fn color_button(&mut self, desc_id: &str, col: &[f32; 4], flags: ColorEditFlags) -> bool { self.color_button_with(desc_id, col, flags, Vec2::ZERO) }
    /// [`color_button`](Self::color_button) with every argument.
    ///
    /// A colour swatch button; true when clicked. `size` 0 = frame height.
    pub fn color_button_with(&mut self, desc_id: &str, col: &[f32; 4], flags: ColorEditFlags, mut size: Vec2) -> bool {
        let Some(wi) = self.current_window_for_items() else { return false };
        let def = self.style.font_size + self.style.frame_padding.y * 2.0;
        if size.x <= 0.0 {
            size.x = def;
        }
        if size.y <= 0.0 {
            size.y = def;
        }
        let id = hash_str(desc_id, self.id_seed());
        let c = self.win(wi).cursor;
        let bb = Rect::new(c, c + size);
        self.item_size(size, -1.0);
        self.item_add(id, bb);
        let (pressed, hovered, held) = self.button_behavior(bb, id, ButtonFlags::NONE);
        let r = minf(self.style.frame_rounding, size.y * 0.5);
        let t = DrawTarget::Window(wi);
        draw_swatch(self.dl(t), bb, col, flags, r);
        if !flags.intersects(ColorEditFlags::NO_BORDER) || hovered {
            let bc = self.style_color(if hovered { StyleColor::Text } else { StyleColor::Border }, if hovered { 0.6 } else { 1.0 });
            self.dl(t).add_rect_with(bb.min, bb.max, bc, r, 1.0, DrawFlags::NONE);
        }
        self.ce_drag_source(col, flags);
        if hovered && !held && !flags.intersects(ColorEditFlags::NO_TOOLTIP) && self.is_item_hovered_with(HoveredFlags::DELAY_NORMAL) && self.begin_tooltip() {
            let vis = visible_label(desc_id);
            if !vis.is_empty() {
                self.text_unformatted(vis);
            }
            let c = Color::from_float(col[0], col[1], col[2], col[3]);
            let s = if flags.intersects(ColorEditFlags::NO_ALPHA) {
                format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
            } else {
                format!("#{:02X}{:02X}{:02X}{:02X}", c.r(), c.g(), c.b(), c.a())
            };
            self.text(&s);
            self.end_tooltip();
        }
        pressed
    }

    /// Picker: SV square + hue bar, or hue wheel + SV triangle; alpha bar; side
    /// preview (current / original); edit fields underneath.
    fn color_picker_impl(&mut self, label: &str, col: &mut [f32], has_alpha: bool, flags: ColorEditFlags, ref_col: Option<&[f32; 4]>) -> bool {
        let flags = self.ce_resolve_flags(flags);
        let Some(wi) = self.current_window_for_items() else { return false };
        let input_hsv = flags.intersects(ColorEditFlags::INPUT_HSV);
        let alpha = has_alpha && !flags.intersects(ColorEditFlags::NO_ALPHA);
        let mut rgb = [0.0, 0.0, 0.0, if alpha { col[3] } else { 1.0 }];
        to_rgb(col, &mut rgb, input_hsv);
        self.push_id(label);
        let base = self.id_seed();

        // Hue/saturation are remembered so they survive greys and black.
        let (mut h, mut s, mut v) = color_convert_rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
        if input_hsv {
            (h, s, v) = (col[0], col[1], col[2]);
        }
        let hue_key = hash_str("#hue", base);
        let sat_key = hash_str("#sat", base);
        if s <= 0.0001 || v <= 0.0001 {
            h = self.state_storage.get_float(hue_key, h);
            if v <= 0.0001 {
                s = self.state_storage.get_float(sat_key, s);
            }
        }

        let wheel = flags.intersects(ColorEditFlags::PICKER_HUE_WHEEL);
        let side = !flags.intersects(ColorEditFlags::NO_SIDE_PREVIEW);
        let (font_size, fp, sp, frame_rounding) =
            (self.style.font_size, self.style.frame_padding, self.style.item_inner_spacing.x, self.style.frame_rounding);
        let frame_h = font_size + fp.y * 2.0;
        let sq = (maxf(self.calc_item_width(), 120.0) * 0.75).floor();
        let bar_w = (font_size * 1.1).floor();
        let o = self.win(wi).cursor;
        let sv_bb = Rect::new(o, o + Vec2::new(sq, sq));
        let bars_x = if wheel { sv_bb.max.x + sp } else { sv_bb.max.x + sp + bar_w + sp };
        let hue_bb = Rect::new(Vec2::new(sv_bb.max.x + sp, o.y), Vec2::new(sv_bb.max.x + sp + bar_w, o.y + sq));
        let alpha_bb = Rect::new(Vec2::new(bars_x, o.y), Vec2::new(bars_x + bar_w, o.y + sq));
        let side_x = (if alpha { alpha_bb.max.x } else if wheel { sv_bb.max.x } else { hue_bb.max.x }) + sp;
        let side_w = if side { frame_h * 2.0 } else { 0.0 };
        let total_w = side_x + side_w - o.x - if side { 0.0 } else { sp };
        self.item_size_framed(Vec2::new(total_w, sq));
        let mut changed = false;
        let mp = self.input.mouse_pos;
        let center = sv_bb.center();
        let ring_out = sq * 0.5;
        let ring_in = ring_out * 0.8;
        let tri_r = ring_in - 2.0;

        if wheel {
            // One hit area for the whole wheel; the press position decides ring vs triangle.
            let id = hash_str("#wheel", base);
            self.item_add(id, sv_bb);
            let (_, _, held) = self.button_behavior(sv_bb, id, ButtonFlags::NONE);
            let mode_key = hash_str("#wheel_mode", base);
            if held && self.input.is_mouse_clicked(MouseButton::Left) {
                let d = length_sq(mp - center).sqrt();
                self.state_storage.set_int(mode_key, if d >= ring_in { 1 } else { 2 });
            }
            let mode = if held { self.state_storage.get_int(mode_key, 0) } else { 0 };
            if mode == 1 {
                let mut a = (mp.y - center.y).atan2(mp.x - center.x) / TWO_PI;
                if a < 0.0 {
                    a += 1.0;
                }
                h = clampf(a, 0.0, 0.9999);
                changed = true;
            } else if mode == 2 {
                let t = wheel_triangle(center, tri_r, h);
                // Barycentric weights of the mouse, clamped into the triangle.
                let (v0, v1, v2) = (t[1] - t[0], t[2] - t[0], mp - t[0]);
                let den = v0.x * v1.y - v1.x * v0.y;
                let mut wb = if den != 0.0 { (v2.x * v1.y - v1.x * v2.y) / den } else { 0.0 }; // black
                let mut ww = if den != 0.0 { (v0.x * v2.y - v2.x * v0.y) / den } else { 0.0 }; // white
                wb = maxf(wb, 0.0);
                ww = maxf(ww, 0.0);
                if wb + ww > 1.0 {
                    let k = 1.0 / (wb + ww);
                    wb *= k;
                    ww *= k;
                }
                let wh = 1.0 - wb - ww; // hue
                v = clampf(wh + ww, 0.0, 1.0);
                s = if v > 0.0001 { clampf(wh / v, 0.0, 1.0) } else { 0.0 };
                changed = true;
            }
        } else {
            let id = hash_str("#sv", base);
            self.item_add(id, sv_bb);
            let (_, _, held) = self.button_behavior(sv_bb, id, ButtonFlags::NONE);
            if held {
                s = clampf((mp.x - sv_bb.min.x) / sq, 0.0, 1.0);
                v = 1.0 - clampf((mp.y - sv_bb.min.y) / sq, 0.0, 1.0);
                changed = true;
            }
            let id = hash_str("#hue_bar", base);
            self.item_add(id, hue_bb);
            let (_, _, held) = self.button_behavior(hue_bb, id, ButtonFlags::NONE);
            if held {
                h = clampf((mp.y - hue_bb.min.y) / sq, 0.0, 0.9999);
                changed = true;
            }
        }
        if changed {
            (rgb[0], rgb[1], rgb[2]) = color_convert_hsv_to_rgb(h, s, v);
        }
        if alpha {
            let id = hash_str("#alpha_bar", base);
            self.item_add(id, alpha_bb);
            let (_, _, held) = self.button_behavior(alpha_bb, id, ButtonFlags::NONE);
            if held {
                rgb[3] = 1.0 - clampf((mp.y - alpha_bb.min.y) / sq, 0.0, 1.0);
                changed = true;
            }
        }

        // --- Render ---
        let t = DrawTarget::Window(wi);
        let (hr, hg, hb) = color_convert_hsv_to_rgb(h, 1.0, 1.0);
        let hue_col = Color::from_float(hr, hg, hb, 1.0);
        let white = Color::rgba(255, 255, 255, 255);
        let black = Color::rgba(0, 0, 0, 255);
        let clear_black = Color::rgba(0, 0, 0, 0);
        let border = self.style_color(StyleColor::Border, 1.0);
        if wheel {
            let dl = self.dl(t);
            // Hue ring: quads with the hue at each edge.
            let segs = 32.max((ring_out * 0.6) as i32);
            for i in 0..segs {
                let a0 = TWO_PI * i as f32 / segs as f32;
                let a1 = TWO_PI * (i + 1) as f32 / segs as f32;
                let (r0, g0, b0) = color_convert_hsv_to_rgb(i as f32 / segs as f32, 1.0, 1.0);
                let c0 = Color::from_float(r0, g0, b0, 1.0);
                let p0 = Vec2::new(center.x + a0.cos() * ring_in, center.y + a0.sin() * ring_in);
                let p1 = Vec2::new(center.x + a0.cos() * ring_out, center.y + a0.sin() * ring_out);
                let p2 = Vec2::new(center.x + a1.cos() * ring_out, center.y + a1.sin() * ring_out);
                let p3 = Vec2::new(center.x + a1.cos() * ring_in, center.y + a1.sin() * ring_in);
                dl.add_quad_filled(p0, p1, p2, p3, c0);
            }
            let ha = h * TWO_PI;
            let hm = Vec2::new(center.x + ha.cos() * (ring_in + ring_out) * 0.5, center.y + ha.sin() * (ring_in + ring_out) * 0.5);
            dl.add_circle_with(hm, (ring_out - ring_in) * 0.5, white, 0, 1.5);
            let tri = wheel_triangle(center, tri_r, h);
            dl.add_triangle_filled_multicolor(tri[0], tri[1], tri[2], hue_col, black, white);
            dl.add_triangle(tri[0], tri[1], tri[2], border);
            // Marker: s,v back to barycentric (hue = s*v, white = v - s*v, black = 1 - v).
            let (wh, ww, wbk) = (s * v, v - s * v, 1.0 - v);
            let cur = Vec2::new(tri[0].x * wh + tri[2].x * ww + tri[1].x * wbk, tri[0].y * wh + tri[2].y * ww + tri[1].y * wbk);
            dl.add_circle_with(cur, 6.0, black, 0, 1.5);
            dl.add_circle_with(cur, 4.5, white, 0, 1.5);
        } else {
            let dl = self.dl(t);
            dl.add_rect_filled_multicolor(sv_bb.min, sv_bb.max, white, hue_col, hue_col, white);
            dl.add_rect_filled_multicolor(sv_bb.min, sv_bb.max, clear_black, clear_black, black, black);
            dl.add_rect(sv_bb.min, sv_bb.max, border);
            let cur = Vec2::new((sv_bb.min.x + s * sq).round(), (sv_bb.min.y + (1.0 - v) * sq).round());
            dl.add_circle_with(cur, 6.0, black, 0, 1.5);
            dl.add_circle_with(cur, 4.5, white, 0, 1.5);
            for i in 0..6 {
                let (r0, g0, b0) = color_convert_hsv_to_rgb(i as f32 / 6.0, 1.0, 1.0);
                let (r1, g1, b1) = color_convert_hsv_to_rgb((i + 1) as f32 / 6.0 - 0.0001, 1.0, 1.0);
                let c0 = Color::from_float(r0, g0, b0, 1.0);
                let c1 = Color::from_float(r1, g1, b1, 1.0);
                let y0 = hue_bb.min.y + sq * i as f32 / 6.0;
                let y1 = hue_bb.min.y + sq * (i + 1) as f32 / 6.0;
                dl.add_rect_filled_multicolor(Vec2::new(hue_bb.min.x, y0), Vec2::new(hue_bb.max.x, y1), c0, c0, c1, c1);
            }
            let hy = (hue_bb.min.y + h * sq).round();
            dl.add_rect_with(Vec2::new(hue_bb.min.x - 2.0, hy - 3.0), Vec2::new(hue_bb.max.x + 2.0, hy + 3.0), white, 2.0, 1.5, DrawFlags::NONE);
            dl.add_rect(hue_bb.min, hue_bb.max, border);
        }
        if alpha {
            let dl = self.dl(t);
            draw_checker(dl, alpha_bb, (bar_w * 0.5).floor());
            let opaque = Color::from_float(rgb[0], rgb[1], rgb[2], 1.0);
            dl.add_rect_filled_multicolor(alpha_bb.min, alpha_bb.max, opaque, opaque, opaque.with_alpha(0), opaque.with_alpha(0));
            let ay = (alpha_bb.min.y + (1.0 - rgb[3]) * sq).round();
            dl.add_rect_with(Vec2::new(alpha_bb.min.x - 2.0, ay - 3.0), Vec2::new(alpha_bb.max.x + 2.0, ay + 3.0), white, 2.0, 1.5, DrawFlags::NONE);
            dl.add_rect(alpha_bb.min, alpha_bb.max, border);
        }

        // --- Side preview: current, then the original (click it to go back) ---
        if side {
            let sf = flags | ColorEditFlags::NO_TOOLTIP | if alpha { ColorEditFlags::NONE } else { ColorEditFlags::NO_ALPHA };
            let cur_bb = Rect::new(Vec2::new(side_x, o.y), Vec2::new(side_x + side_w, o.y + frame_h * 1.5));
            let dl = self.dl(t);
            draw_swatch(dl, cur_bb, &rgb, sf, frame_rounding);
            dl.add_rect_with(cur_bb.min, cur_bb.max, border, frame_rounding, 1.0, DrawFlags::NONE);
            if let Some(ref_col) = ref_col {
                let mut ref_rgb = [0.0, 0.0, 0.0, if alpha { ref_col[3] } else { 1.0 }];
                to_rgb(ref_col, &mut ref_rgb, input_hsv);
                let ref_bb = Rect::new(Vec2::new(side_x, cur_bb.max.y + sp), Vec2::new(side_x + side_w, cur_bb.max.y + sp + frame_h * 1.5));
                let rid = hash_str("#original", base);
                self.item_add(rid, ref_bb);
                let (pressed, rh, _) = self.button_behavior(ref_bb, rid, ButtonFlags::NONE);
                if pressed {
                    let n = if alpha { 4 } else { 3 };
                    rgb[..n].copy_from_slice(&ref_rgb[..n]);
                    (h, s, v) = color_convert_rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
                    changed = true;
                }
                let rc = self.style_color(if rh { StyleColor::Text } else { StyleColor::Border }, 1.0);
                let dl = self.dl(t);
                draw_swatch(dl, ref_bb, &ref_rgb, sf, frame_rounding);
                dl.add_rect_with(ref_bb.min, ref_bb.max, rc, frame_rounding, 1.0, DrawFlags::NONE);
            }
        }
        // Remember hue / saturation only when edited (pickers with changing IDs
        // must not grow the storage).
        if changed {
            self.state_storage.set_float(hue_key, h);
            self.state_storage.set_float(sat_key, s);
        }

        // --- Edit fields under the picker ---
        if !flags.intersects(ColorEditFlags::NO_INPUTS) && self.ce_fields(&mut rgb, alpha, flags, total_w, base) {
            (h, s, v) = color_convert_rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
            changed = true;
        }
        self.pop_id();

        if changed {
            if input_hsv {
                (col[0], col[1], col[2]) = (h, s, v);
            } else {
                col[..3].copy_from_slice(&rgb[..3]);
            }
            if alpha {
                col[3] = rgb[3];
            }
            self.mark_item_edited(base);
        }

        let vis = visible_label(label);
        if !vis.is_empty() && !flags.intersects(ColorEditFlags::NO_LABEL) {
            self.same_line_with(0.0, sp);
            self.text_unformatted(vis);
        }
        changed
    }

    /// Full picker for RGBA; `ref_col` shows the original colour (click to restore).
    ///
    /// Uses `flags = ColorEditFlags::NONE`, `ref_col = None`; [`color_picker4_with`](Self::color_picker4_with) takes every argument.
    pub fn color_picker4(&mut self, label: &str, col: &mut [f32; 4]) -> bool { self.color_picker4_with(label, col, ColorEditFlags::NONE, None) }
    /// [`color_picker4`](Self::color_picker4) with every argument.
    ///
    /// Full picker for RGBA; `ref_col` shows the original colour (click to restore).
    pub fn color_picker4_with(&mut self, label: &str, col: &mut [f32; 4], flags: ColorEditFlags, ref_col: Option<&[f32; 4]>) -> bool {
        self.color_picker_impl(label, col, true, flags, ref_col)
    }

    /// Full picker for RGB.
    ///
    /// Uses `flags = ColorEditFlags::NONE`; [`color_picker3_with`](Self::color_picker3_with) takes every argument.
    pub fn color_picker3(&mut self, label: &str, col: &mut [f32; 3]) -> bool { self.color_picker3_with(label, col, ColorEditFlags::NONE) }
    /// [`color_picker3`](Self::color_picker3) with every argument.
    ///
    /// Full picker for RGB.
    pub fn color_picker3_with(&mut self, label: &str, col: &mut [f32; 3], flags: ColorEditFlags) -> bool {
        self.color_picker_impl(label, col, false, flags | ColorEditFlags::NO_ALPHA, None)
    }

    /// Fields + swatch (click the swatch for the picker, right-click for options).
    fn color_edit_impl(&mut self, label: &str, col: &mut [f32], components: usize, flags: ColorEditFlags) -> bool {
        let flags = self.ce_resolve_flags(flags);
        let Some(wi) = self.current_window_for_items() else { return false };
        let alpha = components == 4 && !flags.intersects(ColorEditFlags::NO_ALPHA);
        let input_hsv = flags.intersects(ColorEditFlags::INPUT_HSV);
        let frame_h = self.style.font_size + self.style.frame_padding.y * 2.0;
        let sp = self.style.item_inner_spacing.x;
        let full = self.calc_item_width();
        let swatch_on = !flags.intersects(ColorEditFlags::NO_SMALL_PREVIEW);
        let inputs_on = !flags.intersects(ColorEditFlags::NO_INPUTS);
        let swatch_left = self.style.color_button_position == Dir::Left;
        let mut changed = false;
        let mut rgb = [0.0, 0.0, 0.0, if alpha { col[3] } else { 1.0 }];
        to_rgb(col, &mut rgb, input_hsv);
        self.push_id(label);
        let base = self.id_seed();
        let popup = hash_str("#picker", base);
        let options = hash_str("#options", base);
        let start = self.win(wi).cursor;

        let swatch = |ctx: &mut Context, rgb: &[f32; 4], col: &[f32]| {
            let bf = flags | if alpha { ColorEditFlags::NONE } else { ColorEditFlags::NO_ALPHA };
            if ctx.color_button_with("##swatch", rgb, bf, Vec2::new(frame_h, frame_h)) && !flags.intersects(ColorEditFlags::NO_PICKER) {
                let r = ctx.item_state.last_item_rect;
                ctx.set_next_popup_pos(Vec2::new(r.min.x, r.max.y + 2.0));
                for i in 0..4 {
                    ctx.color_picker_ref[i] = col[if i < components { i } else { 0 }];
                }
                if !alpha {
                    ctx.color_picker_ref[3] = 1.0;
                }
                ctx.open_popup_ex(popup, false);
            }
            ctx.ce_options_popup(options, flags);
        };
        if swatch_on && swatch_left {
            swatch(self, &rgb, col);
            if inputs_on {
                self.same_line_with(0.0, sp);
            }
        }
        if inputs_on {
            let fw = maxf(1.0, full - if swatch_on { frame_h + sp } else { 0.0 });
            changed |= self.ce_fields(&mut rgb, alpha, flags, fw, base);
            self.ce_options_popup(options, flags);
        }
        if swatch_on && !swatch_left {
            if inputs_on {
                self.same_line_with(0.0, sp);
            }
            swatch(self, &rgb, col);
        }

        if self.begin_popup_window(popup, WindowFlags::NONE, WindowKind::Popup, None, None) {
            self.set_next_item_width(200.0);
            let mut tmp = rgb;
            let mut ref_rgb = [0.0, 0.0, 0.0, self.color_picker_ref[3]];
            let pref = self.color_picker_ref;
            to_rgb(&pref, &mut ref_rgb, input_hsv);
            let pf = flags.without(ColorEditFlags::INPUT_HSV | ColorEditFlags::NO_INPUTS | ColorEditFlags::INPUT_RGB)
                | ColorEditFlags::INPUT_RGB
                | ColorEditFlags::NO_LABEL
                | if alpha { ColorEditFlags::NONE } else { ColorEditFlags::NO_ALPHA };
            if self.color_picker_impl("##picker", &mut tmp, alpha, pf, Some(&ref_rgb)) {
                rgb = tmp;
                changed = true;
            }
            self.end_popup();
        }
        // The whole widget accepts a dropped colour.
        self.item_state.last_item_rect = Rect::new(start, Vec2::new(start.x + full, start.y + frame_h));
        self.item_state.last_item_id = base;
        if self.ce_drop_target(&mut rgb, alpha, flags) {
            changed = true;
        }
        self.pop_id();

        let vis = visible_label(label);
        if !vis.is_empty() && !flags.intersects(ColorEditFlags::NO_LABEL) {
            self.same_line_with(0.0, sp);
            let fpy = self.style.frame_padding.y;
            if let Some(cw) = self.current_window {
                self.win_mut(cw).curr_line_text_offset = fpy;
            }
            self.text_unformatted(vis);
        }
        if changed {
            if !flags.intersects(ColorEditFlags::HDR) {
                for c in rgb.iter_mut().take(3) {
                    *c = clampf(*c, 0.0, 1.0);
                }
            }
            if input_hsv {
                (col[0], col[1], col[2]) = color_convert_rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
            } else {
                col[..3].copy_from_slice(&rgb[..3]);
            }
            if alpha {
                col[3] = clampf(rgb[3], 0.0, 1.0);
            }
            self.mark_item_edited(base);
        }
        changed
    }

    /// RGB fields + swatch.
    ///
    /// Uses `flags = ColorEditFlags::NONE`; [`color_edit3_with`](Self::color_edit3_with) takes every argument.
    pub fn color_edit3(&mut self, label: &str, col: &mut [f32; 3]) -> bool { self.color_edit3_with(label, col, ColorEditFlags::NONE) }
    /// [`color_edit3`](Self::color_edit3) with every argument.
    ///
    /// RGB fields + swatch.
    pub fn color_edit3_with(&mut self, label: &str, col: &mut [f32; 3], flags: ColorEditFlags) -> bool { self.color_edit_impl(label, col, 3, flags) }

    /// RGBA fields + swatch.
    ///
    /// Uses `flags = ColorEditFlags::NONE`; [`color_edit4_with`](Self::color_edit4_with) takes every argument.
    pub fn color_edit4(&mut self, label: &str, col: &mut [f32; 4]) -> bool { self.color_edit4_with(label, col, ColorEditFlags::NONE) }
    /// [`color_edit4`](Self::color_edit4) with every argument.
    ///
    /// RGBA fields + swatch.
    pub fn color_edit4_with(&mut self, label: &str, col: &mut [f32; 4], flags: ColorEditFlags) -> bool { self.color_edit_impl(label, col, 4, flags) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing() {
        let mut c = [0.0f32; 4];
        assert!(parse_hex("#FF8000", &mut c, true));
        assert_eq!(c, [1.0, 128.0 / 255.0, 0.0, 1.0]);
        assert!(parse_hex("10203040", &mut c, true));
        assert_eq!(c[3], 64.0 / 255.0);
        assert!(!parse_hex("#12", &mut c, false));
        assert!(!parse_hex("#GG0000", &mut c, false));
        // Five digits: the last pair is incomplete, three bytes parsed.
        let mut d = [0.5f32; 4];
        assert!(parse_hex("#0102035", &mut d, false));
        assert_eq!(d[3], 0.5);
    }

    #[test]
    fn options_fill_empty_groups() {
        let mut ctx = Context::new();
        let f = ctx.ce_resolve_flags(ColorEditFlags::DISPLAY_HEX);
        assert!(f.contains(ColorEditFlags::DISPLAY_HEX | ColorEditFlags::UINT8 | ColorEditFlags::PICKER_HUE_BAR | ColorEditFlags::INPUT_RGB));
        assert!(!f.intersects(ColorEditFlags::DISPLAY_RGB));
        ctx.set_color_edit_options(ColorEditFlags::FLOAT | ColorEditFlags::PICKER_HUE_WHEEL);
        let f = ctx.ce_resolve_flags(ColorEditFlags::NONE);
        assert!(f.contains(ColorEditFlags::FLOAT | ColorEditFlags::PICKER_HUE_WHEEL | ColorEditFlags::DISPLAY_RGB));
    }
}
