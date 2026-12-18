//! Property grid: labelled editors for reflected values (port of the grid
//! half of `src/widgets/vg_property_grid.vg` and of
//! `include/vangui/widgets/vg_property_grid.h`; the settings store of the
//! same C++ file lives in `crate::util::settings`).
//!
//! C++ → Rust: `VgProperty` holds a `VgPropType` and a `void*`; here the
//! bound value is a typed reference ([`PropData`]), whose variant is the
//! type. `PropData::Null(ty)` is the C++ null pointer (the row is skipped,
//! except String rows, which C++ keeps). The custom editor receives the
//! context.

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::{ColorEditFlags, HoveredFlags, SliderFlags};
use crate::core::math::{maxf, minf};
use crate::core::number_format::{sprintf, Arg};
use crate::core::types::{Rect, Vec2};
use crate::widgets::common::clampi;

/// Property kinds (`VgPropType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropType {
    Bool,
    Int,
    Float,
    Double,
    String,
    Color3,
    Color4,
    Vec2,
    Vec3,
    Enum,
}

/// The bound value of a property.
pub enum PropData<'a> {
    Bool(&'a mut bool),
    Int(&'a mut i32),
    Float(&'a mut f32),
    Double(&'a mut f64),
    String(&'a mut String),
    Color3(&'a mut [f32; 3]),
    Color4(&'a mut [f32; 4]),
    Vec2(&'a mut [f32; 2]),
    Vec3(&'a mut [f32; 3]),
    /// Index into [`Property::items`].
    Enum(&'a mut i32),
    /// No value bound (C++ `data == nullptr`).
    Null(PropType),
}

impl PropData<'_> {
    pub fn prop_type(&self) -> PropType {
        match self {
            PropData::Bool(_) => PropType::Bool,
            PropData::Int(_) => PropType::Int,
            PropData::Float(_) => PropType::Float,
            PropData::Double(_) => PropType::Double,
            PropData::String(_) => PropType::String,
            PropData::Color3(_) => PropType::Color3,
            PropData::Color4(_) => PropType::Color4,
            PropData::Vec2(_) => PropType::Vec2,
            PropData::Vec3(_) => PropType::Vec3,
            PropData::Enum(_) => PropType::Enum,
            PropData::Null(t) => *t,
        }
    }
    pub fn is_null(&self) -> bool { matches!(self, PropData::Null(_)) }
}

/// Custom editor: draws an editor for the row and returns true when it changed the value.
pub type PropEditor<'a> = Box<dyn FnMut(&mut Context) -> bool + 'a>;

/// One reflected property (`VgProperty`). `v_max > v_min` turns a numeric
/// editor into a slider.
pub struct Property<'a> {
    pub label: String,
    pub data: PropData<'a>,
    pub v_min: f32,
    pub v_max: f32,
    pub speed: f32,
    /// Enum labels.
    pub items: &'a [&'a str],
    pub tooltip: String,
    pub read_only: bool,
    pub custom: Option<PropEditor<'a>>,
}

impl<'a> Property<'a> {
    pub fn new(label: &str, data: PropData<'a>) -> Property<'a> {
        Property { label: label.to_owned(), data, v_min: 0.0, v_max: 0.0, speed: 1.0, items: &[], tooltip: String::new(), read_only: false, custom: None }
    }
    pub fn range(mut self, v_min: f32, v_max: f32) -> Self {
        self.v_min = v_min;
        self.v_max = v_max;
        self
    }
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }
    pub fn items(mut self, items: &'a [&'a str]) -> Self {
        self.items = items;
        self
    }
    pub fn tooltip(mut self, tooltip: &str) -> Self {
        self.tooltip = tooltip.to_owned();
        self
    }
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }
    pub fn custom(mut self, editor: PropEditor<'a>) -> Self {
        self.custom = Some(editor);
        self
    }
}

/// The value as text (read-only rows).
fn format_value(p: &Property<'_>) -> String {
    let cut = |s: String| crate::widgets::common::cbuf_string(s, 128);
    match &p.data {
        PropData::Bool(b) => if **b { "true" } else { "false" }.to_owned(),
        PropData::Int(v) => cut(sprintf("%d", &[Arg::I(**v as i64)])),
        PropData::Float(v) => cut(sprintf("%.3f", &[Arg::F(**v as f64)])),
        PropData::Double(v) => cut(sprintf("%.6f", &[Arg::F(**v)])),
        PropData::String(s) => (**s).clone(),
        PropData::Color3(c) => cut(sprintf("%.2f, %.2f, %.2f", &[Arg::F(c[0] as f64), Arg::F(c[1] as f64), Arg::F(c[2] as f64)])),
        PropData::Color4(c) => cut(sprintf("%.2f, %.2f, %.2f", &[Arg::F(c[0] as f64), Arg::F(c[1] as f64), Arg::F(c[2] as f64)])),
        PropData::Vec2(v) => cut(sprintf("%.2f, %.2f", &[Arg::F(v[0] as f64), Arg::F(v[1] as f64)])),
        PropData::Vec3(v) => cut(sprintf("%.2f, %.2f, %.2f", &[Arg::F(v[0] as f64), Arg::F(v[1] as f64), Arg::F(v[2] as f64)])),
        PropData::Enum(i) => {
            let idx = **i;
            if idx >= 0 && (idx as usize) < p.items.len() { p.items[idx as usize].to_owned() } else { String::new() }
        }
        PropData::Null(PropType::Bool) => "false".to_owned(),
        PropData::Null(PropType::Int) => "0".to_owned(),
        PropData::Null(PropType::Float) => "0.000".to_owned(),
        PropData::Null(PropType::Double) => "0.000000".to_owned(),
        // C++ reads index 0 when the pointer is null.
        PropData::Null(PropType::Enum) => p.items.first().map(|s| s.to_string()).unwrap_or_default(),
        PropData::Null(_) => String::new(),
    }
}

impl Context {
    /// Two-column property grid: labels on the left (label_width 0 = up to
    /// 180 px / 45%), editors on the right. Returns true when any value changed.
    ///
    /// Uses `label_width = 0.0`; [`property_grid_with`](Self::property_grid_with) takes every argument.
    pub fn property_grid(&mut self, id: &str, properties: &mut [Property<'_>]) -> bool { self.property_grid_with(id, properties, 0.0) }
    /// [`property_grid`](Self::property_grid) with every argument.
    ///
    /// Two-column property grid: labels on the left (label_width 0 = up to
    /// 180 px / 45%), editors on the right. Returns true when any value changed.
    pub fn property_grid_with(&mut self, id: &str, properties: &mut [Property<'_>], label_width: f32) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        if properties.is_empty() { return false; }
        let (fh, fp, cp, isp) = (self.style.frame_height, self.style.frame_padding, self.style.cell_padding, self.style.item_spacing);

        self.push_id(id);
        let avail = maxf(60.0, self.line_max_x(w) - self.win(w).cursor.x);
        let lw = if label_width > 0.0 { minf(label_width, avail * 0.75) } else { minf(180.0, avail * 0.45) };
        let editor_w = maxf(24.0, avail - lw);
        let mut changed = false;

        for (i, p) in properties.iter_mut().enumerate() {
            if p.data.is_null() && p.data.prop_type() != PropType::String { continue; }
            let row = self.win(w).cursor;
            let label_bb = Rect::new(row, Vec2::new(row.x + lw, row.y + fh));
            if !self.is_clipped(label_bb) {
                self.render_text_clipped(DrawTarget::Window(w), Vec2::new(row.x, row.y + fp.y), Vec2::new(row.x + maxf(lw - cp.x, 8.0), row.y + fh),
                                         &p.label, Vec2::new(0.0, 0.0), Some(label_bb));
            }
            self.win_mut(w).cursor.x = row.x + lw;

            self.push_id_int(i as i32);
            let label = "##prop";
            self.set_next_item_width(editor_w);
            let mut edited = false;

            if p.read_only {
                let text = format_value(p);
                self.text_disabled(&text);
            } else if let Some(custom) = p.custom.as_mut() {
                edited = custom(self);
            } else {
                let (v_min, v_max, speed) = (p.v_min, p.v_max, p.speed);
                match &mut p.data {
                    PropData::Bool(v) => edited = self.checkbox(label, v),
                    PropData::Int(v) => {
                        edited = if v_max > v_min {
                            self.slider_int(label, v, v_min as i32, v_max as i32)
                        } else {
                            self.drag_int_with(label, v, speed, v_min as i32, v_max as i32, "%d", SliderFlags::NONE)
                        };
                    }
                    PropData::Float(v) => {
                        edited = if v_max > v_min {
                            self.slider_float(label, v, v_min, v_max)
                        } else {
                            self.drag_float_with(label, v, speed, v_min, v_max, "%.3f", SliderFlags::NONE)
                        };
                    }
                    PropData::Double(v) => edited = self.drag_double_with(label, v, speed, v_min as f64, v_max as f64, "%.6f", SliderFlags::NONE),
                    PropData::String(s) => edited = self.input_text(label, s),
                    PropData::Color3(c) => edited = self.color_edit3_with(label, c, ColorEditFlags::NO_ALPHA),
                    PropData::Color4(c) => edited = self.color_edit4(label, c),
                    PropData::Vec2(v) => edited = self.drag_float2_with(label, v, speed, v_min, v_max, "%.3f", SliderFlags::NONE),
                    PropData::Vec3(v) => edited = self.drag_float3_with(label, v, speed, v_min, v_max, "%.3f", SliderFlags::NONE),
                    PropData::Enum(idx) => {
                        if !p.items.is_empty() {
                            **idx = clampi(**idx, 0, p.items.len() as i32 - 1);
                            edited = self.combo(label, idx, p.items);
                        }
                    }
                    // A String row with no value: C++ would dereference null here; draw nothing.
                    PropData::Null(_) => {}
                }
            }
            self.pop_id();

            if !p.tooltip.is_empty() && self.is_item_hovered_with(HoveredFlags::DELAY_NORMAL) && self.begin_tooltip() {
                self.text_unformatted(&p.tooltip);
                self.end_tooltip();
            }
            if edited { changed = true; }

            // Rows are at least one frame tall even when the editor is plain text.
            let min_bottom = row.y + fh + isp.y;
            let win = self.win_mut(w);
            if win.cursor.y < min_bottom {
                win.cursor.y = min_bottom;
                win.cursor_max_y = maxf(win.cursor_max_y, min_bottom);
            }
            win.cursor.x = row.x;
            win.cursor_max_x = maxf(win.cursor_max_x, row.x + avail);
        }
        self.pop_id();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cond;

    #[test]
    fn grid_rows_and_read_only_text() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut on = true;
        let mut count = 3;
        let mut speed = 0.5f32;
        let mut name = String::from("box");
        let mut tint = [1.0f32, 0.5, 0.25];
        let mut mode = 7;
        let modes = ["Fast", "Slow"];
        let mut custom_calls = 0;
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(500.0, 400.0));
        ctx.begin("props");
        let y0 = ctx.get_cursor_screen_pos().y;
        {
            let mut props = vec![
                Property::new("On", PropData::Bool(&mut on)),
                Property::new("Count", PropData::Int(&mut count)).range(0.0, 10.0),
                Property::new("Speed", PropData::Float(&mut speed)).read_only(true),
                Property::new("Name", PropData::String(&mut name)).tooltip("the name"),
                Property::new("Tint", PropData::Color3(&mut tint)),
                Property::new("Mode", PropData::Enum(&mut mode)).items(&modes),
                Property::new("Skipped", PropData::Null(PropType::Float)),
                Property::new("Custom", PropData::Null(PropType::String)).custom(Box::new(|c: &mut Context| {
                    custom_calls += 1;
                    c.text("custom editor");
                    false
                })),
            ];
            assert!(!ctx.property_grid("grid", &mut props));
        }
        let rows = (ctx.get_cursor_screen_pos().y - y0) / (ctx.style().frame_height + ctx.style().item_spacing.y);
        ctx.end();
        ctx.render();
        assert_eq!(custom_calls, 1);
        assert_eq!(mode, 1, "the enum index is clamped into the item range");
        assert!(rows >= 7.0, "rows = {rows}");
        let mut v2 = [0.5f32, 1.0];
        let p = Property::new("x", PropData::Vec2(&mut v2));
        assert_eq!(format_value(&p), "0.50, 1.00");
    }
}
