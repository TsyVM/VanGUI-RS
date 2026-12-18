//! Shared helpers of the ported C++ tests (`vg_test.h` and the per-file
//! `TestContext` / `run_frame` / `click_at` helpers).

use crate::core::context::Context;
use crate::core::input_types::MouseButton;
use crate::core::types::{Rect, Vec2};

/// A context with deterministic time and an 800 x 600 display (`TestContext`).
pub(crate) fn test_ctx() -> Context { sized_ctx(800.0, 600.0) }

/// A context with a fixed 1/60 s frame and the given display size.
pub(crate) fn sized_ctx(w: f32, h: f32) -> Context {
    let mut c = Context::new();
    c.set_display_size(Vec2::new(w, h));
    c.set_fixed_delta_time(1.0 / 60.0);
    c
}

/// One frame of `ui` (`run_frame`).
pub(crate) fn run_frame(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) {
    c.new_frame();
    ui(c);
    c.render();
}

/// An empty frame.
pub(crate) fn frame0(c: &mut Context) {
    c.new_frame();
    c.render();
}

/// Click at `p`: move, press, release — one frame each (`click_at`).
pub(crate) fn click_at(c: &mut Context, p: Vec2, ui: &mut dyn FnMut(&mut Context)) {
    c.add_mouse_pos_event(p.x, p.y);
    run_frame(c, ui);
    c.add_mouse_button_event(MouseButton::Left, true);
    run_frame(c, ui);
    c.add_mouse_button_event(MouseButton::Left, false);
    run_frame(c, ui);
}

/// `VG_CHECK_NEAR(a, b, eps)`.
#[track_caller]
pub(crate) fn near(a: impl Into<f64>, b: impl Into<f64>, eps: f64) {
    let (a, b) = (a.into(), b.into());
    assert!((a - b).abs() <= eps, "expected {a} ~= {b} (eps {eps})");
}

/// The last item's rectangle.
pub(crate) fn item_rect(c: &Context) -> Rect { Rect::new(c.get_item_rect_min(), c.get_item_rect_max()) }

/// `std::mt19937` (32-bit Mersenne Twister), so randomized C++ tests feed the
/// same bytes.
pub(crate) struct Mt19937 {
    mt: [u32; 624],
    idx: usize,
}

impl Mt19937 {
    pub(crate) fn new(seed: u32) -> Mt19937 {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1_812_433_253u32.wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Mt19937 { mt, idx: 624 }
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        if self.idx >= 624 {
            for i in 0..624 {
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7fff_ffff);
                let mut v = self.mt[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_b0df;
                }
                self.mt[i] = v;
            }
            self.idx = 0;
        }
        let mut y = self.mt[self.idx];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }
}

#[test]
fn mt19937_matches_the_standard() {
    // The 10000th output of a default-seeded (5489) mt19937 is 4123659995 (C++ [rand.predef]).
    let mut r = Mt19937::new(5489);
    let mut v = 0;
    for _ in 0..10000 {
        v = r.next_u32();
    }
    assert_eq!(v, 4_123_659_995);
}
