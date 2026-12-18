//! Performance HUD (port of `src/app/vg_perf_hud.vg` and
//! `include/vangui/app/vg_perf_hud.h`): one frame-time sample per frame (a
//! 180-frame ring) and a small overlay with the current / average / min /
//! max frame time and a history graph.

use crate::core::context::Context;
use crate::core::flags::WindowFlags;
use crate::core::number_format::{sprintf, Arg};
use crate::core::types::Vec2;
use crate::Cond;

/// Frame-time statistics (`VgPerfStats`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerfStats {
    pub frame_ms: f32,
    pub average_ms: f32,
    pub min_ms: f32,
    pub max_ms: f32,
    pub fps: f32,
    pub frames: u64,
}

const SAMPLES: usize = 180;

/// The sample ring (`VgPerfHudState`).
#[derive(Clone, Debug)]
pub(crate) struct PerfHudState {
    samples: [f32; SAMPLES],
    head: usize,
    count: usize,
    last_frame: u64,
}

impl Default for PerfHudState {
    fn default() -> Self { PerfHudState { samples: [0.0; SAMPLES], head: 0, count: 0, last_frame: 0 } }
}

impl Context {
    fn perf(&mut self) -> &mut PerfHudState { self.enh().modules.get::<PerfHudState>("perf_hud") }

    fn sample_frame(&mut self) {
        let (frame, dt) = (self.frame_count, self.delta_time);
        let st = self.perf();
        if st.last_frame == frame { return; }
        st.last_frame = frame;
        let ms = (dt * 1000.0).clamp(0.0, 10000.0);
        st.samples[st.head] = ms;
        st.head = (st.head + 1) % SAMPLES;
        st.count = (st.count + 1).min(SAMPLES);
    }

    /// Frame-time statistics over the last 180 frames (samples this frame).
    pub fn perf_stats(&mut self) -> PerfStats {
        self.sample_frame();
        let frames = self.frame_count;
        let st = self.perf();
        let mut out = PerfStats { frames, ..PerfStats::default() };
        if st.count == 0 { return out; }
        let mut total = 0.0f32;
        let (mut lo, mut hi) = (st.samples[0], st.samples[0]);
        for &v in &st.samples[..st.count] {
            total += v;
            lo = lo.min(v);
            hi = hi.max(v);
        }
        out.frame_ms = st.samples[(st.head + SAMPLES - 1) % SAMPLES];
        out.average_ms = total / st.count as f32;
        out.min_ms = lo;
        out.max_ms = hi;
        out.fps = if out.average_ms > 0.0 { 1000.0 / out.average_ms } else { 0.0 };
        out
    }

    /// The HUD window (top-right; with `open`, a close button).
    ///
    /// Uses `open = None`; [`perf_hud_with`](Self::perf_hud_with) takes every argument.
    pub fn perf_hud(&mut self) { self.perf_hud_with(None) }
    /// [`perf_hud`](Self::perf_hud) with every argument.
    ///
    /// The HUD window (top-right; with `open`, a close button).
    pub fn perf_hud_with(&mut self, open: Option<&mut bool>) {
        if open.as_deref() == Some(&false) { return; }
        self.set_next_window_pos_with(Vec2::new(-12.0, 12.0), Cond::FirstUseEver, Vec2::new(1.0, 0.0));
        self.set_next_window_size_with(Vec2::new(250.0, 0.0), Cond::FirstUseEver);
        if self.begin_with("Performance##vg_perf_hud", open, WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS) {
            self.perf_hud_contents();
        }
        self.end();
    }

    /// The HUD's numbers and frame-time plot into the current window (1.x PerfHUDContents).
    pub fn perf_hud_contents(&mut self) {
        if self.current_window_for_items().is_none() { return; }
        let stats = self.perf_stats();
        self.text(sprintf("%.2f ms   %.0f FPS", &[Arg::F(stats.frame_ms as f64), Arg::F(stats.fps as f64)]));
        self.text_disabled(sprintf("avg %.2f  min %.2f  max %.2f  (%llu frames)", &[
            Arg::F(stats.average_ms as f64),
            Arg::F(stats.min_ms as f64),
            Arg::F(stats.max_ms as f64),
            Arg::U(stats.frames),
        ]));
        let (ordered, count) = {
            let st = self.perf();
            let mut ordered = [0.0f32; SAMPLES];
            for (i, o) in ordered.iter_mut().enumerate().take(st.count) {
                *o = st.samples[(st.head + SAMPLES - st.count + i) % SAMPLES];
            }
            (ordered, st.count)
        };
        let top = (stats.max_ms * 1.25).max(1.0);
        if count > 0 { self.plot_lines_with("##frametimes", &ordered[..count], 0, "frame ms", 0.0, top, Vec2::new(220.0, 64.0)); }
    }

    pub fn perf_hud_reset(&mut self) { *self.perf() = PerfHudState::default(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_over_the_ring() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.02);
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        for _ in 0..200 {
            ctx.new_frame();
            ctx.perf_hud();
            ctx.render();
        }
        let s = ctx.perf_stats();
        assert!((s.frame_ms - 20.0).abs() < 1e-3 && (s.average_ms - 20.0).abs() < 1e-3);
        assert!((s.fps - 50.0).abs() < 1e-2);
        assert_eq!(s.frames, 200);
        ctx.perf_hud_reset();
        assert_eq!(ctx.perf().count, 0);
    }
}
