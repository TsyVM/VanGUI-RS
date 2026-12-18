//! Per-context translation catalogs with an English fallback, and tap / drag
//! / double-tap detection over a rectangle (port of `src/text/vg_i18n.vg` and
//! `include/vangui/text/vg_i18n.h`). When the platform feeds touch events,
//! two fingers produce a pinch scale relative to the previous frame.

use std::collections::HashMap;

use crate::core::context::Context;
use crate::core::enhance::LastFrame;
use crate::core::id::hash_str;
use crate::core::input_types::{MouseButton, TOUCH_COUNT};
use crate::core::types::{length_sq, Rect, Vec2};

/// `VgI18nState`.
pub(crate) struct I18nState {
    pub locale: String,
    pub catalogs: HashMap<String, HashMap<String, String>>,
}

impl Default for I18nState {
    fn default() -> Self { I18nState { locale: "en".into(), catalogs: HashMap::new() } }
}

/// `VgTouchTrack`: per-id touch state.
#[derive(Clone, Copy, Default)]
pub(crate) struct TouchTrack {
    /// Last frame the widget was submitted (GC).
    pub last_frame: u64,
    pub active: bool,
    pub moved: bool,
    pub start: Vec2,
}

impl LastFrame for TouchTrack {
    fn last_frame(&self) -> u64 { self.last_frame }
}

/// Result of [`Context::touch_poll`] (`VgTouchState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchState {
    pub pos: Vec2,
    pub delta: Vec2,
    /// Platform pinch events, 1.0 when unavailable.
    pub scale: f32,
    pub taps: i32,
    pub tapped: bool,
    pub double_tapped: bool,
    pub dragging: bool,
    pub released: bool,
}

impl Default for TouchState {
    fn default() -> Self {
        TouchState { pos: Vec2::ZERO, delta: Vec2::ZERO, scale: 1.0, taps: 0, tapped: false, double_tapped: false, dragging: false, released: false }
    }
}

impl Context {
    pub fn i18n_set_locale(&mut self, locale: &str) {
        let st = &mut self.enh().i18n;
        st.locale = locale.to_string();
        st.catalogs.entry(st.locale.clone()).or_default();
    }

    pub fn i18n_locale(&self) -> &str {
        match self.enhancements.as_deref() {
            Some(es) => &es.i18n.locale,
            None => "en",
        }
    }

    pub fn i18n_add(&mut self, locale: &str, key: &str, text: &str) {
        let st = &mut self.enh().i18n;
        st.catalogs.entry(locale.to_string()).or_default().insert(key.to_string(), text.to_string());
    }

    pub fn i18n_clear(&mut self) {
        let st = &mut self.enh().i18n;
        st.catalogs.clear();
        st.locale = "en".into();
        st.catalogs.entry(st.locale.clone()).or_default();
    }

    pub fn i18n_has(&self, key: &str) -> bool {
        let Some(es) = self.enhancements.as_deref() else { return false };
        let st = &es.i18n;
        st.catalogs.get(&st.locale).is_some_and(|c| c.contains_key(key))
    }

    /// Translated text for the current locale, falling back to English, then `key`.
    pub fn tr(&mut self, key: &str) -> String {
        let st = &self.enh().i18n;
        if let Some(text) = st.catalogs.get(&st.locale).and_then(|c| c.get(key)) { return text.clone(); }
        if let Some(text) = st.catalogs.get("en").and_then(|c| c.get(key)) { return text.clone(); }
        key.to_string()
    }

    pub fn i18n_language_count(&mut self) -> i32 { self.enh().i18n.catalogs.len() as i32 }

    /// Tap / drag / double-tap derived from the pointer over `area`.
    pub fn touch_poll(&mut self, id: &str, area: Rect) -> TouchState {
        let mut out = TouchState::default();
        let Some(win) = self.current_window_for_items() else { return out };

        let key = hash_str(id, self.id_seed());
        let frame = self.frame_count;
        self.enh().touches.entry(key.0).or_default().last_frame = frame;
        let mut mouse = self.input.mouse_pos;
        for i in 0..TOUCH_COUNT {
            if self.input.touches[i].down {
                mouse = self.input.touches[i].pos;
                break;
            }
        }
        let inside = area.contains(mouse) && self.hovered_window == Some(win);
        out.pos = mouse;

        if self.input.touch_count >= 2 {
            let mut points = [Vec2::ZERO; 2];
            let mut found = 0;
            for i in 0..TOUCH_COUNT {
                if found >= 2 { break; }
                if self.input.touches[i].down {
                    points[found] = self.input.touches[i].pos;
                    found += 1;
                }
            }
            if found == 2 {
                let distance = length_sq(points[1] - points[0]).sqrt();
                if self.input.pinch_frame != frame {
                    self.input.pinch_frame = frame;
                    self.input.pinch_scale = if self.input.pinch_last_distance > 0.0 { distance / self.input.pinch_last_distance } else { 1.0 };
                    self.input.pinch_last_distance = distance;
                }
                out.scale = self.input.pinch_scale;
            }
        } else {
            self.input.pinch_last_distance = 0.0;
            self.input.pinch_scale = 1.0;
        }

        let clicked = self.input.is_mouse_clicked(MouseButton::Left);
        let double_clicked = self.input.is_mouse_double_clicked(MouseButton::Left);
        let down = self.input.is_mouse_down(MouseButton::Left);
        let released = self.input.is_mouse_released(MouseButton::Left);
        let track = self.enh().touches.entry(key.0).or_default();
        if inside && clicked {
            track.active = true;
            track.moved = false;
            track.start = mouse;
            out.taps = 1;
        }
        if inside && double_clicked {
            out.double_tapped = true;
            out.taps = 2;
        }
        if track.active && down {
            out.delta = mouse - track.start;
            if length_sq(out.delta) > 16.0 { track.moved = true; }
            out.dragging = track.moved;
        }
        if released && track.active {
            out.tapped = inside && !track.moved;
            out.released = true;
            track.active = false;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::core::context::Context;
    use crate::core::flags::WindowFlags;
    use crate::core::input_types::MouseButton;
    use crate::core::types::{Rect, Vec2};

    #[test]
    fn catalogs_fall_back_to_english() {
        let mut ctx = Context::new();
        assert_eq!(ctx.i18n_locale(), "en");
        assert!(!ctx.i18n_has("hello"));
        ctx.i18n_add("en", "hello", "Hello");
        ctx.i18n_add("de", "bye", "Tschüss");
        ctx.i18n_set_locale("de");
        assert_eq!(ctx.tr("hello"), "Hello");
        assert_eq!(ctx.tr("bye"), "Tschüss");
        assert_eq!(ctx.tr("none"), "none");
        assert!(ctx.i18n_has("bye"));
        assert_eq!(ctx.i18n_language_count(), 2);
        ctx.i18n_clear();
        assert_eq!(ctx.i18n_locale(), "en");
        assert_eq!(ctx.i18n_language_count(), 1);
    }

    #[test]
    fn tap_over_area() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 300.0));
        let area = Rect::new(Vec2::new(0.0, 0.0), Vec2::new(400.0, 300.0));
        let frame = |ctx: &mut Context, down: bool| {
            ctx.add_mouse_pos_event(50.0, 60.0);
            ctx.add_mouse_button_event(MouseButton::Left, down);
            ctx.new_frame();
            ctx.set_next_window_pos(Vec2::ZERO, crate::core::flags::Cond::Always);
            ctx.set_next_window_size(Vec2::new(400.0, 300.0));
            let _ = ctx.begin_with("touch", None, WindowFlags::NO_DECORATION);
            let t = ctx.touch_poll("pad", area);
            ctx.end();
            ctx.render();
            t
        };
        let _ = frame(&mut ctx, false);
        let _ = frame(&mut ctx, false);
        let t = frame(&mut ctx, true);
        assert_eq!(t.taps, 1);
        let t = frame(&mut ctx, false);
        assert!(t.tapped && t.released);
        assert_eq!(t.scale, 1.0);
    }
}
