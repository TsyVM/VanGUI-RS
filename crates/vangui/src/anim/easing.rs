//! Easing curves and tweens (port of `src/anim/vg_easing.vg` and the
//! `VgTween` / `VgEaseType` declarations of `vangui.h`).
//!
//! Every tween lives in the context (no globals) and is advanced once per
//! frame by `new_frame()`. `anim_lerp` is frame-rate independent exponential
//! smoothing; `anim_tween` plays an eased curve with optional delay, loops and
//! ping-pong. Callbacks run after all tweens advanced, with the context, so
//! they may start or cancel tweens.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::core::context::Context;
use crate::core::id::hash_int;
use crate::core::math::{clampf, maxf, HALF_PI, PI, TWO_PI};
use crate::core::types::{Color, Id};

/// Easing curves (`VgEaseType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum EaseType {
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    #[default]
    OutCubic,
    InOutCubic,
    InQuart,
    OutQuart,
    InOutQuart,
    InQuint,
    OutQuint,
    InOutQuint,
    InSine,
    OutSine,
    InOutSine,
    InExpo,
    OutExpo,
    InOutExpo,
    InCirc,
    OutCirc,
    InOutCirc,
    InElastic,
    OutElastic,
    InOutElastic,
    InBack,
    OutBack,
    InOutBack,
    InBounce,
    OutBounce,
    InOutBounce,
    /// Damped oscillation settling at 1.
    Spring,
}

impl EaseType {
    /// Number of curves (`VgEaseType::COUNT`).
    pub const COUNT: usize = 32;
    /// Every curve, in declaration order.
    pub const ALL: [EaseType; EaseType::COUNT] = [
        EaseType::Linear, EaseType::InQuad, EaseType::OutQuad, EaseType::InOutQuad, EaseType::InCubic, EaseType::OutCubic,
        EaseType::InOutCubic, EaseType::InQuart, EaseType::OutQuart, EaseType::InOutQuart, EaseType::InQuint, EaseType::OutQuint,
        EaseType::InOutQuint, EaseType::InSine, EaseType::OutSine, EaseType::InOutSine, EaseType::InExpo, EaseType::OutExpo,
        EaseType::InOutExpo, EaseType::InCirc, EaseType::OutCirc, EaseType::InOutCirc, EaseType::InElastic, EaseType::OutElastic,
        EaseType::InOutElastic, EaseType::InBack, EaseType::OutBack, EaseType::InOutBack, EaseType::InBounce, EaseType::OutBounce,
        EaseType::InOutBounce, EaseType::Spring,
    ];
}

/// The curves, taking t in [0, 1] (`namespace ease`).
pub mod ease {
    use super::*;

    pub fn linear(t: f32) -> f32 { t }
    pub fn in_quad(t: f32) -> f32 { t * t }
    pub fn out_quad(t: f32) -> f32 { t * (2.0 - t) }
    pub fn in_out_quad(t: f32) -> f32 { if t < 0.5 { 2.0 * t * t } else { -1.0 + (4.0 - 2.0 * t) * t } }
    pub fn in_cubic(t: f32) -> f32 { t * t * t }
    pub fn out_cubic(t: f32) -> f32 {
        let u = t - 1.0;
        u * u * u + 1.0
    }
    pub fn in_out_cubic(t: f32) -> f32 {
        if t < 0.5 { 4.0 * t * t * t } else { 1.0 + (t - 1.0) * (2.0 * t - 2.0) * (2.0 * t - 2.0) }
    }
    pub fn in_quart(t: f32) -> f32 { t * t * t * t }
    pub fn out_quart(t: f32) -> f32 {
        let u = t - 1.0;
        1.0 - u * u * u * u
    }
    pub fn in_out_quart(t: f32) -> f32 {
        let u = t - 1.0;
        if t < 0.5 { 8.0 * t * t * t * t } else { 1.0 - 8.0 * u * u * u * u }
    }
    pub fn in_quint(t: f32) -> f32 { t * t * t * t * t }
    pub fn out_quint(t: f32) -> f32 {
        let u = t - 1.0;
        1.0 + u * u * u * u * u
    }
    pub fn in_out_quint(t: f32) -> f32 {
        let u = t - 1.0;
        if t < 0.5 { 16.0 * t * t * t * t * t } else { 1.0 + 16.0 * u * u * u * u * u }
    }
    pub fn in_sine(t: f32) -> f32 { 1.0 - (t * HALF_PI).cos() }
    pub fn out_sine(t: f32) -> f32 { (t * HALF_PI).sin() }
    pub fn in_out_sine(t: f32) -> f32 { 0.5 * (1.0 - (PI * t).cos()) }
    pub fn in_expo(t: f32) -> f32 { if t == 0.0 { 0.0 } else { 2.0f32.powf(10.0 * (t - 1.0)) } }
    pub fn out_expo(t: f32) -> f32 { if t == 1.0 { 1.0 } else { 1.0 - 2.0f32.powf(-10.0 * t) } }
    pub fn in_out_expo(t: f32) -> f32 {
        if t == 0.0 {
            return 0.0;
        }
        if t == 1.0 {
            return 1.0;
        }
        if t < 0.5 { 0.5 * 2.0f32.powf(20.0 * t - 10.0) } else { 1.0 - 0.5 * 2.0f32.powf(-20.0 * t + 10.0) }
    }
    pub fn in_circ(t: f32) -> f32 { 1.0 - (1.0 - t * t).sqrt() }
    pub fn out_circ(t: f32) -> f32 {
        let u = t - 1.0;
        (1.0 - u * u).sqrt()
    }
    pub fn in_out_circ(t: f32) -> f32 {
        if t < 0.5 {
            return 0.5 * (1.0 - (1.0 - 4.0 * t * t).sqrt());
        }
        let u = 2.0 * t - 2.0;
        0.5 * ((1.0 - u * u).sqrt() + 1.0)
    }
    pub fn in_elastic(t: f32) -> f32 {
        if t == 0.0 || t == 1.0 {
            return t;
        }
        -2.0f32.powf(10.0 * t - 10.0) * ((t * 10.0 - 10.75) * TWO_PI / 3.0).sin()
    }
    pub fn out_elastic(t: f32) -> f32 {
        if t == 0.0 || t == 1.0 {
            return t;
        }
        2.0f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * TWO_PI / 3.0).sin() + 1.0
    }
    pub fn in_out_elastic(t: f32) -> f32 {
        if t == 0.0 || t == 1.0 {
            return t;
        }
        if t < 0.5 {
            return -0.5 * 2.0f32.powf(20.0 * t - 10.0) * ((20.0 * t - 11.125) * TWO_PI / 4.5).sin();
        }
        0.5 * 2.0f32.powf(-20.0 * t + 10.0) * ((20.0 * t - 11.125) * TWO_PI / 4.5).sin() + 1.0
    }
    pub fn in_back(t: f32) -> f32 {
        const S: f32 = 1.70158;
        t * t * ((S + 1.0) * t - S)
    }
    pub fn out_back(t: f32) -> f32 {
        const S: f32 = 1.70158;
        let u = t - 1.0;
        u * u * ((S + 1.0) * u + S) + 1.0
    }
    pub fn in_out_back(t: f32) -> f32 {
        const S: f32 = 1.70158 * 1.525;
        if t < 0.5 {
            let u = 2.0 * t;
            return 0.5 * u * u * ((S + 1.0) * u - S);
        }
        let u = 2.0 * t - 2.0;
        0.5 * (u * u * ((S + 1.0) * u + S) + 2.0)
    }
    fn bounce_out_impl(t: f32) -> f32 {
        if t < 1.0 / 2.75 {
            return 7.5625 * t * t;
        }
        if t < 2.0 / 2.75 {
            let u = t - 1.5 / 2.75;
            return 7.5625 * u * u + 0.75;
        }
        if t < 2.5 / 2.75 {
            let u = t - 2.25 / 2.75;
            return 7.5625 * u * u + 0.9375;
        }
        let u = t - 2.625 / 2.75;
        7.5625 * u * u + 0.984375
    }
    pub fn in_bounce(t: f32) -> f32 { 1.0 - bounce_out_impl(1.0 - t) }
    pub fn out_bounce(t: f32) -> f32 { bounce_out_impl(t) }
    pub fn in_out_bounce(t: f32) -> f32 {
        if t < 0.5 { 0.5 * (1.0 - bounce_out_impl(1.0 - 2.0 * t)) } else { 0.5 * bounce_out_impl(2.0 * t - 1.0) + 0.5 }
    }
    /// Damped oscillation.
    pub fn spring(t: f32, damping: f32, frequency: f32) -> f32 {
        let decay = (-damping * t).exp();
        1.0 - decay * (frequency * TWO_PI * t).cos()
    }
    pub fn spring_default(t: f32) -> f32 { if t >= 1.0 { 1.0 } else { spring(t, 6.0, 1.5) } }
}

fn ease_func(ty: EaseType) -> fn(f32) -> f32 {
    use EaseType::*;
    match ty {
        Linear => ease::linear,
        InQuad => ease::in_quad,
        OutQuad => ease::out_quad,
        InOutQuad => ease::in_out_quad,
        InCubic => ease::in_cubic,
        OutCubic => ease::out_cubic,
        InOutCubic => ease::in_out_cubic,
        InQuart => ease::in_quart,
        OutQuart => ease::out_quart,
        InOutQuart => ease::in_out_quart,
        InQuint => ease::in_quint,
        OutQuint => ease::out_quint,
        InOutQuint => ease::in_out_quint,
        InSine => ease::in_sine,
        OutSine => ease::out_sine,
        InOutSine => ease::in_out_sine,
        InExpo => ease::in_expo,
        OutExpo => ease::out_expo,
        InOutExpo => ease::in_out_expo,
        InCirc => ease::in_circ,
        OutCirc => ease::out_circ,
        InOutCirc => ease::in_out_circ,
        InElastic => ease::in_elastic,
        OutElastic => ease::out_elastic,
        InOutElastic => ease::in_out_elastic,
        InBack => ease::in_back,
        OutBack => ease::out_back,
        InOutBack => ease::in_out_back,
        InBounce => ease::in_bounce,
        OutBounce => ease::out_bounce,
        InOutBounce => ease::in_out_bounce,
        Spring => ease::spring_default,
    }
}

/// Evaluates an easing curve at t (clamped to [0, 1]).
pub fn ease_value(ty: EaseType, t: f32) -> f32 { ease_func(ty)(clampf(t, 0.0, 1.0)) }

/// Called with the context and the tween's current value, after the frame's update.
pub type TweenUpdate = Rc<dyn Fn(&mut Context, f32)>;
/// Called with the context when a tween completes.
pub type TweenComplete = Rc<dyn Fn(&mut Context)>;

/// One animated value (`VgTween`). The reference [`Context::anim_tween`]
/// returns is valid until the next frame.
#[derive(Clone)]
pub struct Tween {
    pub id: Id,
    pub from: f32,
    pub to: f32,
    pub current: f32,
    /// Seconds.
    pub duration: f32,
    pub elapsed: f32,
    /// Seconds before start.
    pub delay: f32,
    pub ease_type: EaseType,
    pub active: bool,
    pub finished: bool,
    pub looping: bool,
    pub ping_pong: bool,
    pub reversed: bool,
    /// Internal: created by `anim_lerp()`.
    pub lerp_only: bool,
    /// 0 = infinite, > 0 = N times.
    pub loop_count: i32,
    pub last_frame: u64,
    pub on_update: Option<TweenUpdate>,
    pub on_complete: Option<TweenComplete>,
}

impl Default for Tween {
    fn default() -> Self {
        Tween {
            id: Id::NONE,
            from: 0.0,
            to: 0.0,
            current: 0.0,
            duration: 0.3,
            elapsed: 0.0,
            delay: 0.0,
            ease_type: EaseType::OutCubic,
            active: false,
            finished: false,
            looping: false,
            ping_pong: false,
            reversed: false,
            lerp_only: false,
            loop_count: 0,
            last_frame: 0,
            on_update: None,
            on_complete: None,
        }
    }
}

impl core::fmt::Debug for Tween {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Tween").field("id", &self.id).field("from", &self.from).field("to", &self.to).field("current", &self.current)
            .field("elapsed", &self.elapsed).field("finished", &self.finished).finish_non_exhaustive()
    }
}

/// Per-context tween registry (`VgAnimState`). Ordered by id so callbacks run
/// in a stable order.
#[derive(Debug)]
pub(crate) struct AnimState {
    pub tweens: BTreeMap<u64, Tween>,
    pub time_scale: f32,
    pub updated_frame: u64,
}

impl Default for AnimState {
    fn default() -> Self { AnimState { tweens: BTreeMap::new(), time_scale: 1.0, updated_frame: 0 } }
}

impl Context {
    fn anim_state(&mut self) -> &mut AnimState { self.anim.get_or_insert_with(Box::default) }

    /// Starts a tween, or retargets an existing one (from its current value).
    ///
    /// Uses `ease = EaseType::OutCubic`; [`anim_tween_with`](Self::anim_tween_with) takes every argument.
    pub fn anim_tween(&mut self, id: Id, from: f32, to: f32, duration: f32) -> &mut Tween { self.anim_tween_with(id, from, to, duration, EaseType::OutCubic) }
    /// [`anim_tween`](Self::anim_tween) with every argument.
    ///
    /// Starts a tween, or retargets an existing one (from its current value).
    pub fn anim_tween_with(&mut self, id: Id, from: f32, to: f32, duration: f32, ease: EaseType) -> &mut Tween {
        let st = self.anim_state();
        let tw = st.tweens.entry(id.0).or_insert_with(|| Tween {
            id,
            from,
            to,
            current: from,
            duration,
            ease_type: ease,
            active: true,
            finished: false,
            ..Default::default()
        });
        if tw.to != to || tw.from != from {
            tw.from = tw.current; // animate from the current position
            tw.to = to;
            tw.elapsed = 0.0;
            tw.finished = false;
            tw.active = true;
        }
        tw.duration = duration;
        tw.ease_type = ease;
        tw
    }

    /// Current animated value (`default_val` when there is no tween).
    ///
    /// Uses `default_val = 0.0`; [`anim_value_with`](Self::anim_value_with) takes every argument.
    pub fn anim_value(&self, id: Id) -> f32 { self.anim_value_with(id, 0.0) }
    /// [`anim_value`](Self::anim_value) with every argument.
    ///
    /// Current animated value (`default_val` when there is no tween).
    pub fn anim_value_with(&self, id: Id, default_val: f32) -> f32 {
        self.anim.as_ref().and_then(|a| a.tweens.get(&id.0)).map_or(default_val, |t| t.current)
    }

    /// Moves a value smoothly toward `target` (frame-rate independent
    /// exponential smoothing); the first call returns `target`.
    pub fn anim_lerp(&mut self, id: Id, target: f32, speed: f32) -> f32 {
        let frame = self.frame_count;
        let dt0 = self.delta_time;
        let st = self.anim_state();
        let scale = st.time_scale;
        match st.tweens.get_mut(&id.0) {
            None => {
                st.tweens.insert(id.0, Tween { id, current: target, to: target, active: false, lerp_only: true, last_frame: frame, ..Default::default() });
                target
            }
            Some(tw) => {
                let dt = dt0 * scale;
                tw.last_frame = frame;
                tw.current += (target - tw.current) * (1.0 - (-speed * dt).exp());
                tw.to = target;
                // Snap if close enough.
                if (tw.current - target).abs() < 0.001 {
                    tw.current = target;
                }
                tw.current
            }
        }
    }

    /// Moves a colour smoothly toward `target` (one smoothing per channel).
    pub fn anim_color(&mut self, id: Id, target: Color, speed: f32) -> Color {
        let r = self.anim_lerp(hash_int(0, id), target.r() as f32 / 255.0, speed) * 255.0;
        let g = self.anim_lerp(hash_int(1, id), target.g() as f32 / 255.0, speed) * 255.0;
        let b = self.anim_lerp(hash_int(2, id), target.b() as f32 / 255.0, speed) * 255.0;
        let a = self.anim_lerp(hash_int(3, id), target.a() as f32 / 255.0, speed) * 255.0;
        Color::rgba(clampf(r, 0.0, 255.0) as u8, clampf(g, 0.0, 255.0) as u8, clampf(b, 0.0, 255.0) as u8, clampf(a, 0.0, 255.0) as u8)
    }

    /// Stops and forgets a tween.
    pub fn anim_cancel(&mut self, id: Id) {
        if let Some(a) = self.anim.as_mut() {
            a.tweens.remove(&id.0);
        }
    }

    /// Global animation speed (0.5 = half speed, 2 = double speed).
    pub fn anim_set_time_scale(&mut self, scale: f32) { self.anim_state().time_scale = maxf(0.0, scale); }

    /// Advances every tween by `dt_in` (once per frame; `new_frame()` calls it).
    pub fn anim_update(&mut self, dt_in: f32) {
        let frame = self.frame_count;
        let st = self.anim_state();
        if st.updated_frame == frame {
            return; // already advanced this frame
        }
        st.updated_frame = frame;
        let dt = if dt_in.is_finite() { maxf(dt_in, 0.0) * st.time_scale } else { 0.0 };
        // Callbacks run after the loop (and after GC), with the context, in
        // the order they fired.
        enum Deferred {
            Update(TweenUpdate, f32),
            Complete(TweenComplete),
        }
        let mut deferred: Vec<Deferred> = Vec::new();
        for tw in st.tweens.values_mut() {
            if !tw.active || tw.finished {
                continue;
            }
            // Handle the delay (per tween; the overflow only applies to this tween).
            let mut step = dt;
            if tw.delay > 0.0 {
                tw.delay -= dt;
                if tw.delay > 0.0 {
                    continue;
                }
                step = -tw.delay;
                tw.delay = 0.0;
            }
            tw.elapsed += step;
            let mut t = clampf(tw.elapsed / maxf(tw.duration, 0.001), 0.0, 1.0);
            if tw.reversed {
                t = 1.0 - t;
            }
            let eased = ease_func(tw.ease_type)(t);
            tw.current = tw.from + (tw.to - tw.from) * eased;
            if let Some(f) = &tw.on_update {
                deferred.push(Deferred::Update(f.clone(), tw.current));
            }
            if tw.elapsed >= tw.duration {
                if tw.looping || tw.ping_pong {
                    if tw.ping_pong {
                        tw.reversed = !tw.reversed;
                    }
                    tw.elapsed = 0.0;
                    if tw.loop_count > 0 {
                        tw.loop_count -= 1;
                        if tw.loop_count == 0 {
                            tw.finished = true;
                            tw.current = if tw.reversed { tw.from } else { tw.to };
                            if let Some(f) = &tw.on_complete {
                                deferred.push(Deferred::Complete(f.clone()));
                            }
                        }
                    }
                } else {
                    tw.finished = true;
                    tw.current = tw.to;
                    if let Some(f) = &tw.on_complete {
                        deferred.push(Deferred::Complete(f.clone()));
                    }
                }
            }
        }
        // Garbage-collect: finished tweens after 2 s, smoothing entries unused for 300 frames.
        st.tweens.retain(|_, tw| {
            let stale_lerp = tw.lerp_only && frame > tw.last_frame + 300;
            let done = tw.finished && !tw.looping && !tw.ping_pong && tw.elapsed > tw.duration + 2.0;
            !(stale_lerp || done)
        });
        for d in deferred {
            match d {
                Deferred::Update(f, v) => f(self, v),
                Deferred::Complete(f) => f(self),
            }
        }
    }

    /// 0 -> 1 while hovered, smoothed (speed <= 0 = 8).
    ///
    /// Uses `speed = 8.0`; [`anim_hover_with`](Self::anim_hover_with) takes every argument.
    pub fn anim_hover(&mut self, id: Id, is_hovered: bool) -> f32 { self.anim_hover_with(id, is_hovered, 8.0) }
    /// [`anim_hover`](Self::anim_hover) with every argument.
    ///
    /// 0 -> 1 while hovered, smoothed (speed <= 0 = 8).
    pub fn anim_hover_with(&mut self, id: Id, is_hovered: bool, speed: f32) -> f32 {
        self.anim_lerp(id, if is_hovered { 1.0 } else { 0.0 }, if speed > 0.0 { speed } else { 8.0 })
    }
    /// 0 -> 1 while active, smoothed (speed <= 0 = 12).
    ///
    /// Uses `speed = 8.0`; [`anim_active_with`](Self::anim_active_with) takes every argument.
    pub fn anim_active(&mut self, id: Id, is_active: bool) -> f32 { self.anim_active_with(id, is_active, 8.0) }
    /// [`anim_active`](Self::anim_active) with every argument.
    ///
    /// 0 -> 1 while active, smoothed (speed <= 0 = 12).
    pub fn anim_active_with(&mut self, id: Id, is_active: bool, speed: f32) -> f32 {
        self.anim_lerp(id, if is_active { 1.0 } else { 0.0 }, if speed > 0.0 { speed } else { 12.0 })
    }

    /// Forgets every tween and resets the time scale.
    pub fn anim_clear_all(&mut self) {
        if let Some(a) = self.anim.as_mut() {
            a.tweens.clear();
            a.time_scale = 1.0;
        }
    }

    /// Per-frame hook (`anim_new_frame`): keeps GC running for finished tweens.
    pub(crate) fn anim_new_frame(&mut self) {
        let dt = self.delta_time;
        let Some(a) = self.anim.as_mut() else { return };
        for tw in a.tweens.values_mut() {
            if tw.finished {
                tw.elapsed += dt;
            }
        }
        self.anim_update(dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn curves_hit_their_ends() {
        use EaseType::*;
        for ty in [Linear, InQuad, OutQuad, InOutQuad, InCubic, OutCubic, InOutCubic, InQuart, OutQuart, InOutQuart, InQuint, OutQuint,
                   InOutQuint, InSine, OutSine, InOutSine, InExpo, OutExpo, InOutExpo, InCirc, OutCirc, InOutCirc, InElastic, OutElastic,
                   InOutElastic, InBack, OutBack, InOutBack, InBounce, OutBounce, InOutBounce, Spring] {
            assert!(ease_value(ty, 0.0).abs() < 1e-3, "{ty:?} at 0");
            assert!((ease_value(ty, 1.0) - 1.0).abs() < 1e-3, "{ty:?} at 1");
        }
        assert_eq!(ease_value(Linear, 2.0), 1.0);
    }

    #[test]
    fn lerp_and_tweens_advance_with_frames() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.1);
        let id = Id(42);
        assert_eq!(ctx.anim_lerp(id, 1.0, 10.0), 1.0);
        ctx.new_frame();
        let v = ctx.anim_lerp(id, 0.0, 10.0);
        assert!((v - (-1.0f32).exp()).abs() < 1e-5, "{v}");
        ctx.render();

        let done = Rc::new(Cell::new(0));
        let d2 = done.clone();
        ctx.anim_tween_with(Id(7), 0.0, 10.0, 0.2, EaseType::Linear).on_complete = Some(Rc::new(move |_| d2.set(d2.get() + 1)));
        for _ in 0..3 {
            ctx.new_frame();
            ctx.render();
        }
        assert_eq!(ctx.anim_value_with(Id(7), -1.0), 10.0);
        assert_eq!(done.get(), 1);
        // Finished tweens are collected 2 s later.
        for _ in 0..30 {
            ctx.new_frame();
            ctx.render();
        }
        assert_eq!(ctx.anim_value_with(Id(7), -1.0), -1.0);
        ctx.anim_set_time_scale(-3.0);
        assert_eq!(ctx.anim.as_ref().unwrap().time_scale, 0.0);
        ctx.anim_clear_all();
        assert_eq!(ctx.anim.as_ref().unwrap().time_scale, 1.0);
    }
}
