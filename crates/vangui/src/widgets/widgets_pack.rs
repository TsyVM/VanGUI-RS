//! The 2.0 widget pack: segmented control, star rating, stat card, key/value
//! row, empty state, chips and timeline items (port of
//! `src/widgets/vg_widgets_pack.vg` and `include/vangui/widgets/vg_widgets_pack.h`).
//!
//! C++ overloads that clash with the 1.x extras get their own names:
//! `stat_card(label, value, delta, positive)` → [`Context::stat_card_text`],
//! `key_value(key, value)` → [`Context::key_value_pair`],
//! `empty_state(title, message)` → [`Context::empty_state_message`].

use crate::core::context::{Context, DrawTarget};
use crate::core::flags::ButtonFlags;
use crate::core::id::hash_str;
use crate::core::math::maxf;
use crate::core::style_types::StyleColor;
use crate::core::types::{Color, Rect, Vec2};
use crate::draw::draw_list::DrawFlags;
use crate::draw::icons::icon_star;
use crate::widgets::common::{cbuf_string, clampi};

impl Context {
    /// Row of small buttons, one selected; true when the selection changed.
    pub fn segmented_control(&mut self, label: &str, current: &mut i32, items: &[&str]) -> bool {
        if items.is_empty() { return false; }
        let mut changed = false;
        self.push_id(label);
        self.begin_group();
        for (i, item) in items.iter().enumerate() {
            let i = i as i32;
            if i > 0 { self.same_line_with(0.0, 0.0); }
            let id = format!("##seg{i}");
            self.push_id(&id);
            let selected = *current == i;
            if selected {
                let c = self.style.colors[StyleColor::HeaderActive];
                self.push_style_color(StyleColor::Button, c);
            }
            if self.small_button(item) {
                *current = i;
                changed = true;
            }
            if selected { self.pop_style_color(); }
            self.pop_id();
        }
        self.end_group();
        self.pop_id();
        changed
    }

    /// Star rating 1..=max_value (max_value clamped to 1..=10); true when clicked.
    ///
    /// Uses `max_value = 5`; [`rating_with`](Self::rating_with) takes every argument.
    pub fn rating(&mut self, label: &str, value: &mut i32) -> bool { self.rating_with(label, value, 5) }
    /// [`rating`](Self::rating) with every argument.
    ///
    /// Star rating 1..=max_value (max_value clamped to 1..=10); true when clicked.
    pub fn rating_with(&mut self, label: &str, value: &mut i32, max_value: i32) -> bool {
        let Some(w) = self.current_window_for_items() else { return false };
        let max_value = clampi(max_value, 1, 10);
        let sz = self.style.font_size + 2.0;
        let gap = 4.0;
        let start = self.win(w).cursor;
        let total = max_value as f32 * sz + (max_value - 1) as f32 * gap;
        let clicked = self.invisible_button(label, Vec2::new(total, sz), ButtonFlags::NONE);
        if clicked {
            let offset = self.input.mouse_pos.x - start.x;
            let index = (offset / (sz + gap)) as i32 + 1;
            *value = clampi(index, 1, max_value);
        }
        let active = self.style.colors[StyleColor::SliderGrabActive];
        let dim = self.style.colors[StyleColor::TextDisabled];
        let dl = self.dl(DrawTarget::Window(w));
        for i in 0..max_value {
            let center = Vec2::new(start.x + i as f32 * (sz + gap) + sz * 0.5, start.y + sz * 0.5);
            icon_star(dl, center, sz, if i < *value { active } else { dim }, i < *value);
        }
        self.item_state.last_item_rect = Rect::new(start, Vec2::new(start.x + total, start.y + sz));
        clicked
    }

    /// Card (180 px) with a value and an optional coloured delta line (2.0
    /// `stat_card(label, value, delta, positive)`; empty delta = none).
    pub fn stat_card_text(&mut self, label: &str, value: &str, delta: &str, positive: bool) {
        if self.begin_card_with(label, 180.0) {
            self.text_unformatted(value);
            if !delta.is_empty() {
                let col = if positive { Color::rgba(96, 196, 128, 255) } else { Color::rgba(214, 96, 96, 255) };
                self.text_colored(col, delta);
            }
        }
        self.end_card();
    }

    /// Key, then the value at x = 140 (2.0 `key_value(key, value)`).
    pub fn key_value_pair(&mut self, key: &str, value: &str) {
        self.text_unformatted(key);
        self.same_line_with(140.0, -1.0);
        self.text_unformatted(value);
    }

    /// Centred title and dimmed message between spacings (2.0
    /// `empty_state(title, message)`; None = skip the line).
    pub fn empty_state_message(&mut self, title: Option<&str>, message: Option<&str>) {
        self.spacing();
        let width = self.get_window_width();
        if let Some(title) = title {
            let tw = self.calc_text_size(title).x;
            self.set_cursor_pos_x(maxf((width - tw) * 0.5, 0.0));
            self.text_unformatted(title);
        }
        if let Some(message) = message {
            let mw = self.calc_text_size(message).x;
            self.set_cursor_pos_x(maxf((width - mw) * 0.5, 0.0));
            self.text_disabled(message);
        }
        self.spacing();
    }

    /// Pill with text (`COLOR_AUTO`/transparent = the button colour); with
    /// `removed`, a small x that sets it when clicked.
    ///
    /// Uses `color = Color(0)`, `removed = None`; [`chip_with`](Self::chip_with) takes every argument.
    pub fn chip(&mut self, text: &str) { self.chip_with(text, Color(0), None) }
    /// [`chip`](Self::chip) with every argument.
    ///
    /// Pill with text (`COLOR_AUTO`/transparent = the button colour); with
    /// `removed`, a small x that sets it when clicked.
    pub fn chip_with(&mut self, text: &str, color: Color, removed: Option<&mut bool>) {
        let Some(w) = self.current_window_for_items() else { return };
        let tw = self.calc_text_size(text).x;
        let (fp, fs) = (self.style.frame_padding, self.style.font_size);
        let pad = fp.x;
        let h = fs + fp.y * 2.0;
        let close_w = if removed.is_some() { fs } else { 0.0 };
        let total = tw + pad * 2.0 + close_w;
        let start = self.win(w).cursor;
        self.dummy(Vec2::new(total, h));
        let t = DrawTarget::Window(w);
        let bg = if color.a() == 0 { self.style.colors[StyleColor::Button] } else { color };
        self.dl(t).add_rect_filled_with(start, Vec2::new(start.x + total, start.y + h), bg, h * 0.5, DrawFlags::NONE);
        let text_col = self.style.colors[StyleColor::Text];
        self.dl_text(t, Vec2::new(start.x + pad, start.y + fp.y), text_col, text.as_bytes(), 0.0);
        if let Some(removed) = removed {
            let id = cbuf_string(format!("##chipx_{text}"), 64);
            self.push_id(&id);
            let xb = Rect::new(Vec2::new(start.x + total - close_w, start.y), Vec2::new(start.x + total, start.y + h));
            let xid = hash_str(&id, self.id_seed());
            self.item_add(xid, xb);
            let (pressed, hovered, _) = self.button_behavior(xb, xid, ButtonFlags::NONE);
            if pressed { *removed = true; }
            let c = xb.center();
            let k = fs * 0.18;
            let xc = if hovered { self.style.colors[StyleColor::Text] } else { self.style.colors[StyleColor::TextDisabled] };
            self.dl(t).add_line_with(Vec2::new(c.x - k, c.y - k), Vec2::new(c.x + k, c.y + k), xc, 1.2);
            self.dl(t).add_line_with(Vec2::new(c.x + k, c.y - k), Vec2::new(c.x - k, c.y + k), xc, 1.2);
            self.pop_id();
        }
    }

    /// Timeline entry: a dot on a vertical line, the title, the time on the
    /// right and an optional wrapped body. (`last` is accepted for 1.x
    /// source compatibility and changes nothing, as in C++.)
    ///
    /// Uses `_last = false`; [`timeline_item_with`](Self::timeline_item_with) takes every argument.
    pub fn timeline_item(&mut self, title: &str, time: &str, body: &str) { self.timeline_item_with(title, time, body, false) }
    /// [`timeline_item`](Self::timeline_item) with every argument.
    ///
    /// Timeline entry: a dot on a vertical line, the title, the time on the
    /// right and an optional wrapped body. (`last` is accepted for 1.x
    /// source compatibility and changes nothing, as in C++.)
    pub fn timeline_item_with(&mut self, title: &str, time: &str, body: &str, _last: bool) {
        let Some(w) = self.current_window_for_items() else { return };
        let (fs, isp) = (self.style.font_size, self.style.item_spacing);
        let start = self.win(w).cursor;
        let body_h = if !body.is_empty() {
            let wrap = self.get_content_region_avail().x - 24.0;
            self.calc_text_size_with(body, true, wrap).y
        } else {
            0.0
        };
        let height = fs + if body_h > 0.0 { body_h + isp.y } else { 0.0 };
        self.dummy(Vec2::new(0.0, maxf(height, fs)));
        let t = DrawTarget::Window(w);
        let x = start.x + 6.0;
        let (dot, sep) = (self.style.colors[StyleColor::SliderGrabActive], self.style.colors[StyleColor::Separator]);
        self.dl(t).add_line(Vec2::new(x, start.y), Vec2::new(x, start.y + maxf(height, fs) + 4.0), sep);
        self.dl(t).add_circle_filled(Vec2::new(x, start.y + fs * 0.5), 3.0, dot);
        let tx = start.x + 20.0;
        let text = self.style.colors[StyleColor::Text];
        self.dl_text(t, Vec2::new(tx, start.y), text, title.as_bytes(), 0.0);
        if !time.is_empty() {
            let tw = self.calc_text_size(time).x;
            let avail = self.get_content_region_avail().x;
            let dis = self.style.colors[StyleColor::TextDisabled];
            self.dl_text(t, Vec2::new(maxf(start.x + avail - tw, tx), start.y), dis, time.as_bytes(), 0.0);
        }
        if !body.is_empty() {
            self.set_cursor_pos(Vec2::new(tx, start.y + fs + isp.y));
            self.text_wrapped(body);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::input_types::{Event, MouseButton};
    use crate::Cond;

    fn frame(ctx: &mut Context, f: impl FnOnce(&mut Context)) {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::Always);
        ctx.set_next_window_size(Vec2::new(400.0, 400.0));
        ctx.begin("pack");
        f(ctx);
        ctx.end();
        ctx.render();
    }

    #[test]
    fn pack_widgets_draw_and_click() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(640.0, 480.0));
        let mut seg = 0;
        let mut stars = 2;
        let mut gone = false;
        fn body(c: &mut Context, seg: &mut i32, stars: &mut i32, gone: &mut bool) -> (bool, Vec2) {
            assert!(!c.segmented_control("seg", seg, &["A", "B", "C"]));
            let star_origin = c.get_cursor_screen_pos();
            let clicked = c.rating("stars", stars);
            c.stat_card_text("Users", "1,024", "+4%", true);
            c.key_value_pair("Key", "Value");
            c.empty_state_message(Some("Nothing"), Some("Add something"));
            c.chip_with("tag", Color(0), Some(gone));
            c.timeline_item("Deployed", "2 h", "The release went out.");
            (clicked, star_origin)
        }
        let mut star_origin = Vec2::ZERO;
        frame(&mut ctx, |c| { let (k, o) = body(c, &mut seg, &mut stars, &mut gone); assert!(!k); star_origin = o; });
        // Click the fourth star.
        let sz = ctx.style().font_size + 2.0;
        let p = star_origin + Vec2::new(3.0 * (sz + 4.0) + 2.0, 2.0);
        ctx.feed_event(Event::make_mouse_move(p.x, p.y));
        frame(&mut ctx, |c| { body(c, &mut seg, &mut stars, &mut gone); });
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, true));
        frame(&mut ctx, |c| { body(c, &mut seg, &mut stars, &mut gone); });
        ctx.feed_event(Event::make_mouse_button(MouseButton::Left, false));
        let mut clicked = false;
        frame(&mut ctx, |c| { clicked = body(c, &mut seg, &mut stars, &mut gone).0; });
        assert!(clicked);
        assert_eq!(stars, 4);
        assert!(!gone);
    }
}
