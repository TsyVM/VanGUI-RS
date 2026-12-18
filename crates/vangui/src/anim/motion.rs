//! Animation & transition substrate (port of `src/anim/vg_anim.vg` and
//! `include/vangui/anim/vg_anim.h`, the 1.x `VanGui::Anim`): the single place
//! that turns "a target value" into "a value that moves toward the target over
//! time". Notifications, loading effects, dialogs, theme cross-fades and widget
//! motion are built on it.
//!
//! C++ `vg::anim::name(...)` → `ctx.anim().name(...)` (state lives in the
//! context, so several contexts animate side by side); the pure helpers
//! (`ease`, `mix_color`, `eval_keyframes`, ...) are free functions here.
//!
//! ```
//! # use vangui::{Context, Id};
//! # use vangui::anim::motion::AnimParams;
//! let mut ctx = Context::new();
//! ctx.set_fixed_delta_time(1.0 / 60.0);
//! ctx.new_frame();
//! let id = ctx.get_id("panel");
//! let a = ctx.anim().anim_bool(id, true, &AnimParams { duration: 0.18, ..Default::default() });
//! assert!((0.0..=1.0).contains(&a));
//! ctx.render();
//! ```

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use crate::core::context::Context;
use crate::core::input_types::MouseButton;
use crate::core::style::{color_convert_float4_to_u32, color_convert_u32_to_float4};
use crate::core::style_types::StyleVar;
use crate::core::types::{Color, Id, Vec2, Vec4};
use crate::core::window_state::WinIdx;

const PI: f32 = std::f32::consts::PI;

// ---------------------------------------------------------------------------
// Easing curves. The first twelve values are frozen (stored in .vss files and
// settings); new curves are appended — same numbering as 1.x VanEasing.
// ---------------------------------------------------------------------------

/// Easing curve (`anim::Easing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum Easing {
    Linear = 0,
    QuadIn, QuadOut, QuadInOut,
    CubicIn,
    #[default]
    CubicOut,
    CubicInOut,
    ExpoOut, CircOut,
    BackOut, ElasticOut, BounceOut,
    // --- appended ---
    SineIn, SineOut, SineInOut,
    QuartIn, QuartOut, QuartInOut,
    QuintIn, QuintOut, QuintInOut,
    ExpoIn, ExpoInOut,
    CircIn, CircInOut,
    BackIn, BackInOut,
    ElasticIn, ElasticInOut,
    BounceIn, BounceInOut,
    /// CSS cubic-bezier(x1, y1, x2, y2): `AnimParams::bezier`.
    CubicBezier,
    /// CSS steps(n, jump-end): `AnimParams::steps`.
    Steps,
}

/// Number of easing curves.
pub const EASING_COUNT: usize = 33;

impl Easing {
    /// The curve with this number, if it is one.
    pub fn from_i32(v: i32) -> Option<Easing> {
        if (0..EASING_COUNT as i32).contains(&v) {
            // SAFETY: repr(i32), variants 0..EASING_COUNT without gaps.
            Some(unsafe { core::mem::transmute::<i32, Easing>(v) })
        } else {
            None
        }
    }
}

/// How a tween interrupted mid-flight by a new target continues.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Retarget {
    /// The new segment runs duration scaled by how far it has to go.
    #[default]
    Proportional = 0,
    /// The new segment always runs the full duration.
    Restart,
}

/// The space colours are blended in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ColorSpace {
    #[default]
    SRgb = 0,
    Linear,
    OkLab,
}

/// How keyframe tracks and loop helpers behave past their end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Loop {
    #[default]
    None = 0,
    Repeat,
    PingPong,
}

pub fn ease_linear(t: f32) -> f32 { t }
pub fn ease_quad_in(t: f32) -> f32 { t * t }
pub fn ease_quad_out(t: f32) -> f32 { t * (2.0 - t) }
pub fn ease_cubic_in(t: f32) -> f32 { t * t * t }
pub fn ease_cubic_out(t: f32) -> f32 {
    let u = t - 1.0;
    u * u * u + 1.0
}
pub fn ease_quart_in(t: f32) -> f32 { t * t * t * t }
pub fn ease_quart_out(t: f32) -> f32 {
    let u = 1.0 - t;
    1.0 - u * u * u * u
}
pub fn ease_quint_in(t: f32) -> f32 { t * t * t * t * t }
pub fn ease_quint_out(t: f32) -> f32 {
    let u = 1.0 - t;
    1.0 - u * u * u * u * u
}

/// Tween parameters (`anim::AnimParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimParams {
    /// Seconds for a tween segment.
    pub duration: f32,
    pub easing: Easing,
    /// Seconds to wait before moving.
    pub delay: f32,
    /// Ignore MotionConfig scale / time_scale / reduce_motion.
    pub unscaled: bool,
    /// First call animates in from appear_from.
    pub animate_appear: bool,
    /// .x floats, .xy Vec2; anim_color: all zero = target at alpha 0.
    pub appear_from: Vec4,
    pub retarget: Retarget,
    /// anim_color blending space.
    pub color_space: ColorSpace,
    /// Easing::CubicBezier (CSS "ease").
    pub bezier: [f32; 4],
    /// Easing::Steps.
    pub steps: i32,
}

impl Default for AnimParams {
    fn default() -> Self {
        AnimParams {
            duration: 0.20,
            easing: Easing::CubicOut,
            delay: 0.0,
            unscaled: false,
            animate_appear: false,
            appear_from: Vec4::new(0.0, 0.0, 0.0, 0.0),
            retarget: Retarget::Proportional,
            color_space: ColorSpace::SRgb,
            bezier: [0.25, 0.10, 0.25, 1.0],
            steps: 4,
        }
    }
}

/// Spring parameters (`anim::SpringParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringParams {
    /// Higher = snappier.
    pub stiffness: f32,
    /// Higher = less overshoot.
    pub damping: f32,
    pub mass: f32,
    /// Settle threshold (value and velocity).
    pub eps: f32,
    pub unscaled: bool,
    pub animate_appear: bool,
    pub appear_from: Vec4,
}

impl Default for SpringParams {
    fn default() -> Self {
        SpringParams {
            stiffness: 170.0,
            damping: 26.0,
            mass: 1.0,
            eps: 0.001,
            unscaled: false,
            animate_appear: false,
            appear_from: Vec4::new(0.0, 0.0, 0.0, 0.0),
        }
    }
}

/// Built-in widget motion and the global knobs every animation honours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionConfig {
    // global
    /// Multiplies every duration; 0 = everything snaps.
    pub scale: f32,
    /// Speed of the animation clock (0.25 = slow motion, 0 = frozen).
    pub time_scale: f32,
    /// Accessibility: movement snaps, decorative loops hold, fades stay (shortened).
    pub reduce_motion: bool,
    // built-in durations (seconds)
    pub hover_in: f32,
    pub hover_out: f32,
    pub press: f32,
    pub window_appear: f32,
    pub window_disappear: f32,
    /// Pixels.
    pub popup_slide: f32,
    pub scroll_duration: f32,
    pub tree_reveal: f32,
    pub tab_slide: f32,
    pub check_mark: f32,
    pub dim_fade: f32,
    pub nav_glide: f32,
    pub tab_content: f32,
    /// Pixels.
    pub tab_content_slide: f32,
    /// 1 = off.
    pub press_scale: f32,
    pub smooth_scroll_to: bool,
    // touch scrolling
    pub touch_friction: f32,
    pub touch_bounce: f32,
    pub touch_overscroll: f32,
    // switches
    pub widgets: bool,
    pub windows: bool,
    pub scrolling: bool,
    pub trees: bool,
    pub tabs: bool,
    pub checks: bool,
    pub focus: bool,
    pub tab_contents: bool,
    pub touch_scroll: bool,
    pub drag_scroll_mouse: bool,
    /// Keep reduce_motion in step with the OS setting (Windows).
    pub follow_system: bool,
}

impl Default for MotionConfig {
    fn default() -> Self {
        MotionConfig {
            scale: 1.0,
            time_scale: 1.0,
            reduce_motion: false,
            hover_in: 0.08,
            hover_out: 0.16,
            press: 0.05,
            window_appear: 0.12,
            window_disappear: 0.10,
            popup_slide: 4.0,
            scroll_duration: 0.12,
            tree_reveal: 0.14,
            tab_slide: 0.16,
            check_mark: 0.12,
            dim_fade: 0.15,
            nav_glide: 0.10,
            tab_content: 0.16,
            tab_content_slide: 10.0,
            press_scale: 0.96,
            smooth_scroll_to: false,
            touch_friction: 3.5,
            touch_bounce: 0.30,
            touch_overscroll: 0.55,
            widgets: true,
            windows: true,
            scrolling: true,
            trees: true,
            tabs: true,
            checks: true,
            focus: true,
            tab_contents: true,
            touch_scroll: true,
            drag_scroll_mouse: false,
            follow_system: false,
        }
    }
}

/// How much the effects module may spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Quality {
    #[default]
    Full = 0,
    Reduced,
    Low,
}

impl Quality {
    fn from_i32(v: i32) -> Quality {
        match v {
            0 => Quality::Full,
            1 => Quality::Reduced,
            _ => Quality::Low,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum PowerMode {
    #[default]
    Auto = 0,
    Normal,
    Low,
}

/// Frame pacing, power and quality settings (`anim::PerfConfig`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerfConfig {
    pub max_idle_wait: f32,
    pub power: PowerMode,
    pub low_power_fps: f32,
    pub background_is_low_power: bool,
    pub auto_quality: bool,
    /// Fixed level / ceiling with auto_quality.
    pub quality: Quality,
    pub frame_budget: f32,
}

impl Default for PerfConfig {
    fn default() -> Self {
        PerfConfig {
            max_idle_wait: 1.0,
            power: PowerMode::Auto,
            low_power_fps: 20.0,
            background_is_low_power: true,
            auto_quality: true,
            quality: Quality::Full,
            frame_budget: 1.0 / 50.0,
        }
    }
}

/// Parameters of begin_appear / begin_transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionParams {
    pub duration: f32,
    pub easing: Easing,
    /// 0,0 = default: appear rises 8 px, transition slides 16 px.
    pub offset: Vec2,
    pub fade: bool,
}

impl Default for TransitionParams {
    fn default() -> Self { TransitionParams { duration: 0.20, easing: Easing::CubicOut, offset: Vec2::ZERO, fade: true } }
}

/// A key of a keyframe track.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Keyframe {
    pub time: f32,
    pub value: f32,
    /// Shapes the segment that starts here.
    pub easing: Easing,
}

impl Keyframe {
    pub fn new(time: f32, value: f32, easing: Easing) -> Keyframe { Keyframe { time, value, easing } }
}

/// Result of anim_presence: draw while `visible`, with `t` as the fade.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Presence {
    pub t: f32,
    pub visible: bool,
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Kind {
    #[default]
    Free,
    ScalarTween,
    ScalarSpring,
    ColorTween,
    VecTween,
    VecSpring,
    Clock,
}

#[derive(Clone, Copy, Debug, Default)]
struct ScalarSlot {
    key: Id,
    kind: Kind,
    frame: u64,
    delay: f32,
    elapsed: f32,
    start: f32,
    cur: f32,
    target: f32,
    /// Spring: velocity; tween: duration scale of the segment.
    vel: f32,
}

#[derive(Clone, Copy, Debug)]
struct VecSlot {
    key: Id,
    kind: Kind,
    frame: u64,
    delay: f32,
    elapsed: f32,
    scale: f32,
    start: [f32; 4],
    cur: [f32; 4],
    target: [f32; 4],
    vel: [f32; 4],
}

impl Default for VecSlot {
    fn default() -> Self {
        VecSlot { key: Id::NONE, kind: Kind::Free, frame: 0, delay: 0.0, elapsed: 0.0, scale: 1.0, start: [0.0; 4], cur: [0.0; 4],
                  target: [0.0; 4], vel: [0.0; 4] }
    }
}

#[derive(Clone, Copy, Debug)]
struct Ref {
    vec: bool,
    index: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct Memo {
    key: Id,
    frame: u64,
    a: f32,
    b: f32,
    i: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct ScopeFrame {
    list: Option<WinIdx>,
    vtx_start: u32,
    off_x: f32,
    off_y: f32,
    pushed_alpha: bool,
    kind: u8,
}

const MAX_SCOPES: i32 = 32;
const REARM_FRAMES: i32 = 30;
const MEMO_KEEP_FRAMES: i32 = 240;
const SCOPE_APPEAR: u8 = 1;
const SCOPE_TRANSITION: u8 = 2;
const SCOPE_GLIDE: u8 = 3;

/// Per-context state of the substrate (`VgMotionState`).
#[derive(Debug)]
pub(crate) struct MotionState {
    refs: HashMap<u64, Ref>,
    scalars: Vec<ScalarSlot>,
    scalar_free: Vec<usize>,
    vecs: Vec<VecSlot>,
    vec_free: Vec<usize>,
    memo_index: HashMap<u64, usize>,
    memos: Vec<Memo>,
    scopes: [ScopeFrame; MAX_SCOPES as usize],
    scope_depth: i32,
    frame: u64,
    evict_frames: i32,
    dt_override: f32,
    raw_dt: f32,
    clock_dt: f32,
    anim_time: f64,
    updated_ctx_frame: u64,
    any_active: bool,
    needs_refresh: bool,
    motion: MotionConfig,
    // perf / power
    perf: PerfConfig,
    quality: Quality,
    frame_ema: f32,
    over_budget: f32,
    under_budget: f32,
    reported_frame: f32,
    slept_before_frame: bool,
    last_frame_wall: f64,
    battery_pushed: i32,
    battery_cached: bool,
    battery_poll: f32,
    system_reduced_pushed: i32,
    system_poll: f32,
}

impl Default for MotionState {
    fn default() -> Self {
        MotionState {
            refs: HashMap::new(),
            scalars: Vec::new(),
            scalar_free: Vec::new(),
            vecs: Vec::new(),
            vec_free: Vec::new(),
            memo_index: HashMap::new(),
            memos: Vec::new(),
            scopes: [ScopeFrame::default(); MAX_SCOPES as usize],
            scope_depth: 0,
            frame: 1,
            evict_frames: 60,
            dt_override: -1.0,
            raw_dt: 0.0,
            clock_dt: 0.0,
            anim_time: 0.0,
            updated_ctx_frame: u64::MAX,
            any_active: false,
            needs_refresh: false,
            motion: MotionConfig::default(),
            perf: PerfConfig::default(),
            quality: Quality::Full,
            frame_ema: 0.0,
            over_budget: 0.0,
            under_budget: 0.0,
            reported_frame: -1.0,
            slept_before_frame: false,
            last_frame_wall: 0.0,
            battery_pushed: -1,
            battery_cached: false,
            battery_poll: 0.0,
            system_reduced_pushed: -1,
            system_poll: 0.0,
        }
    }
}

fn clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }

fn bounce_out(mut u: f32) -> f32 {
    let (n1, d1) = (7.5625f32, 2.75f32);
    if u < 1.0 / d1 { return n1 * u * u; }
    if u < 2.0 / d1 {
        u -= 1.5 / d1;
        return n1 * u * u + 0.75;
    }
    if u < 2.5 / d1 {
        u -= 2.25 / d1;
        return n1 * u * u + 0.9375;
    }
    u -= 2.625 / d1;
    n1 * u * u + 0.984375
}

fn is_stale(last: u64, now: u64, window: i32) -> bool { now.wrapping_sub(last) >= window as u64 }

fn wall_now() -> f64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let e = *EPOCH.get_or_init(Instant::now);
    // steady_clock::now().time_since_epoch(): never 0, so `since` starts large.
    1.0e6 + Instant::now().duration_since(e).as_secs_f64()
}

fn salt(id: Id, sv: u64) -> Id {
    let mut h = id.0 ^ sv.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    Id(if h != 0 { h } else { 1 })
}

fn srgb_to_linear(c: f32) -> f32 { if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } }

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0 { return 0.0; }
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

impl MotionState {
    fn mark_active(&mut self) { self.any_active = true; }

    fn segment_dt(&self, unscaled: bool) -> f32 { if unscaled { self.raw_dt } else { self.clock_dt } }

    fn effective_duration(&self, seconds: f32, unscaled: bool, fade: bool) -> f32 {
        if unscaled { return seconds; }
        if self.motion.scale <= 0.0 { return 0.0; }
        if self.motion.reduce_motion { return if fade { seconds * self.motion.scale * 0.5 } else { 0.0 }; }
        seconds * self.motion.scale
    }

    fn alloc_scalar(&mut self, id: Id, kind: Kind, init: f32) -> usize {
        let idx = match self.scalar_free.pop() {
            Some(i) => i,
            None => {
                self.scalars.push(ScalarSlot::default());
                self.scalars.len() - 1
            }
        };
        let frame = self.frame;
        let sl = &mut self.scalars[idx];
        *sl = ScalarSlot { key: id, kind, frame, start: init, cur: init, target: init, ..Default::default() };
        if kind == Kind::ScalarTween { sl.vel = 1.0; }
        self.refs.insert(id.0, Ref { vec: false, index: idx });
        idx
    }

    fn alloc_vec(&mut self, id: Id, kind: Kind, init: &[f32; 4]) -> usize {
        let idx = match self.vec_free.pop() {
            Some(i) => i,
            None => {
                self.vecs.push(VecSlot::default());
                self.vecs.len() - 1
            }
        };
        let frame = self.frame;
        self.vecs[idx] = VecSlot { key: id, kind, frame, start: *init, cur: *init, target: *init, ..Default::default() };
        self.refs.insert(id.0, Ref { vec: true, index: idx });
        idx
    }

    fn free_ref(&mut self, r: Ref) {
        if r.vec {
            self.vecs[r.index].kind = Kind::Free;
            self.vec_free.push(r.index);
        } else {
            self.scalars[r.index].kind = Kind::Free;
            self.scalar_free.push(r.index);
        }
    }

    fn find_ref(&self, id: Id) -> Option<Ref> { self.refs.get(&id.0).copied() }

    fn free_id(&mut self, id: Id) {
        if let Some(r) = self.refs.remove(&id.0) { self.free_ref(r); }
    }

    fn get_scalar(&mut self, id: Id, kind: Kind, init: f32) -> (usize, bool) {
        let mut r = self.find_ref(id);
        if r.is_some_and(|r| r.vec) {
            self.free_id(id);
            r = None;
        }
        let Some(r) = r else { return (self.alloc_scalar(id, kind, init), true) };
        let sl = &mut self.scalars[r.index];
        if sl.kind != kind {
            sl.kind = kind;
            sl.delay = 0.0;
            sl.elapsed = 0.0;
            sl.vel = if kind == Kind::ScalarTween { 1.0 } else { 0.0 };
            sl.start = sl.cur;
            sl.target = sl.cur;
        }
        (r.index, false)
    }

    fn get_vec(&mut self, id: Id, kind: Kind, init: &[f32; 4]) -> (usize, bool) {
        let mut r = self.find_ref(id);
        if r.is_some_and(|r| !r.vec) {
            self.free_id(id);
            r = None;
        }
        let Some(r) = r else { return (self.alloc_vec(id, kind, init), true) };
        let sl = &mut self.vecs[r.index];
        if sl.kind != kind {
            sl.kind = kind;
            sl.delay = 0.0;
            sl.elapsed = 0.0;
            sl.scale = 1.0;
            for c in 0..4 {
                sl.vel[c] = 0.0;
                sl.start[c] = sl.cur[c];
                sl.target[c] = sl.cur[c];
            }
        }
        (r.index, false)
    }

    fn advance_scalar_tween(&mut self, i: usize, target: f32, p: &AnimParams, eff_duration: f32, mut dt: f32) {
        let frame = self.frame;
        let sl = &mut self.scalars[i];
        if sl.frame == frame { return; }
        sl.kind = Kind::ScalarTween;
        sl.frame = frame;
        if target != sl.target {
            let in_flight = sl.cur != sl.target;
            let mut scale = 1.0f32;
            if in_flight && p.retarget == Retarget::Proportional {
                let prev_span = (sl.target - sl.start).abs();
                if prev_span > 1e-6 { scale = (target - sl.cur).abs() / prev_span; }
                scale = scale.clamp(0.2, 1.0);
            }
            sl.start = sl.cur;
            sl.target = target;
            sl.elapsed = 0.0;
            sl.vel = scale;
            sl.delay = if in_flight { 0.0 } else { p.delay }; // a reversal answers at once
        }
        if sl.delay > 0.0 {
            sl.delay -= dt;
            if sl.delay > 0.0 {
                self.mark_active();
                return;
            }
            dt = -sl.delay;
            sl.delay = 0.0;
        }
        let dur = eff_duration * sl.vel;
        sl.elapsed += dt;
        let mut t = if dur > 0.0 { sl.elapsed / dur } else { 1.0 };
        let done = t >= 1.0;
        if done { t = 1.0; }
        sl.cur = sl.start + (sl.target - sl.start) * ease_params(p, t);
        if done {
            sl.cur = sl.target;
        } else {
            self.mark_active();
        }
    }

    fn advance_vec_tween(&mut self, i: usize, kind: Kind, target: &[f32; 4], p: &AnimParams, eff_duration: f32, mut dt: f32,
                         space: ColorSpace) {
        let frame = self.frame;
        let sl = &mut self.vecs[i];
        if sl.frame == frame { return; }
        sl.kind = kind;
        sl.frame = frame;
        let changed = *target != sl.target; // any component differs (array `!=`)
        if changed {
            let in_flight = sl.cur != sl.target;
            let mut scale = 1.0f32;
            if in_flight && p.retarget == Retarget::Proportional {
                let (mut prev_span, mut new_span) = (0.0f32, 0.0f32);
                for (c, &tc) in target.iter().enumerate() {
                    prev_span = prev_span.max((sl.target[c] - sl.start[c]).abs());
                    new_span = new_span.max((tc - sl.cur[c]).abs());
                }
                if prev_span > 1e-6 { scale = new_span / prev_span; }
                scale = scale.clamp(0.2, 1.0);
            }
            sl.start = sl.cur;
            sl.target = *target;
            sl.elapsed = 0.0;
            sl.scale = scale;
            sl.delay = if in_flight { 0.0 } else { p.delay };
        }
        if sl.delay > 0.0 {
            sl.delay -= dt;
            if sl.delay > 0.0 {
                self.mark_active();
                return;
            }
            dt = -sl.delay;
            sl.delay = 0.0;
        }
        let dur = eff_duration * sl.scale;
        sl.elapsed += dt;
        let mut t = if dur > 0.0 { sl.elapsed / dur } else { 1.0 };
        let done = t >= 1.0;
        if done { t = 1.0; }
        let k = ease_params(p, t);
        if kind == Kind::ColorTween && space != ColorSpace::SRgb {
            let m = mix_color_vec4(Vec4::new(sl.start[0], sl.start[1], sl.start[2], sl.start[3]),
                                   Vec4::new(sl.target[0], sl.target[1], sl.target[2], sl.target[3]), k, space);
            sl.cur = [m.x, m.y, m.z, m.w];
        } else {
            for c in 0..4 { sl.cur[c] = sl.start[c] + (sl.target[c] - sl.start[c]) * k; }
        }
        if done {
            sl.cur = sl.target;
        } else {
            self.mark_active();
        }
    }

    fn tween_scalar(&mut self, id: Id, target: f32, p: &AnimParams, fade: bool) -> f32 {
        let (i, created) = self.get_scalar(id, Kind::ScalarTween, if p.animate_appear { p.appear_from.x } else { target });
        if created {
            if !p.animate_appear { return self.scalars[i].cur; }
            self.scalars[i].frame = self.frame - 1;
        }
        let eff = self.effective_duration(p.duration, p.unscaled, fade);
        let dt = self.segment_dt(p.unscaled);
        self.advance_scalar_tween(i, target, p, eff, dt);
        self.scalars[i].cur
    }

    fn tween_vec(&mut self, id: Id, kind: Kind, tg: &[f32; 4], from: &[f32; 4], p: &AnimParams, fade: bool, space: ColorSpace) -> Vec4 {
        let (i, created) = self.get_vec(id, kind, if p.animate_appear { from } else { tg });
        if created {
            if !p.animate_appear {
                let c = self.vecs[i].cur;
                return Vec4::new(c[0], c[1], c[2], c[3]);
            }
            self.vecs[i].frame = self.frame - 1;
        }
        let eff = self.effective_duration(p.duration, p.unscaled, fade);
        let dt = self.segment_dt(p.unscaled);
        self.advance_vec_tween(i, kind, tg, p, eff, dt, space);
        let c = self.vecs[i].cur;
        Vec4::new(c[0], c[1], c[2], c[3])
    }

    fn spring_dt(&self, p: &SpringParams) -> f32 {
        let dt = self.segment_dt(p.unscaled).min(0.1); // a long stall should not fling anything
        if p.unscaled { return dt; }
        if self.motion.scale <= 0.0 || self.motion.reduce_motion { return -1.0; }
        dt / self.motion.scale
    }

    fn get_memo(&mut self, key: Id) -> (usize, bool) {
        if let Some(&i) = self.memo_index.get(&key.0) { return (i, false); }
        self.memos.push(Memo { key, frame: self.frame, ..Default::default() });
        let i = self.memos.len() - 1;
        self.memo_index.insert(key.0, i);
        (i, true)
    }

    fn memo_age(&self, m: &Memo) -> i32 {
        let age = self.frame.wrapping_sub(m.frame);
        if age > 1_000_000 { 1_000_000 } else { age as i32 }
    }

    fn prune_memos(&mut self) {
        let mut i = 0;
        while i < self.memos.len() {
            if self.memo_age(&self.memos[i]) <= MEMO_KEEP_FRAMES {
                i += 1;
                continue;
            }
            self.memo_index.remove(&self.memos[i].key.0);
            if i + 1 != self.memos.len() {
                let last = *self.memos.last().expect("memo");
                self.memos[i] = last;
                self.memo_index.insert(last.key.0, i);
            }
            self.memos.pop();
        }
    }

    fn update_quality_governor(&mut self, dt: f32) {
        let best = self.perf.quality;
        if !self.perf.auto_quality {
            self.quality = best;
            self.over_budget = 0.0;
            self.under_budget = 0.0;
            return;
        }
        if self.quality < best { self.quality = best; }
        if self.slept_before_frame && self.reported_frame < 0.0 { return; }
        let sample = if self.reported_frame >= 0.0 { self.reported_frame } else { dt };
        if sample <= 0.0 || sample > 0.5 || dt <= 0.0 { return; }
        let k = dt / 0.25;
        self.frame_ema = if self.frame_ema <= 0.0 { sample } else { self.frame_ema + (sample - self.frame_ema) * k.min(1.0) };
        let budget = self.perf.frame_budget.max(0.001);
        if self.frame_ema > budget {
            self.over_budget += dt;
            self.under_budget = 0.0;
            if self.over_budget >= 1.0 && self.quality < Quality::Low {
                self.quality = Quality::from_i32(self.quality as i32 + 1);
                self.over_budget = 0.0;
            }
        } else if self.frame_ema < budget * 0.6 {
            self.under_budget += dt;
            self.over_budget = 0.0;
            if self.under_budget >= 3.0 && self.quality > best {
                self.quality = Quality::from_i32(self.quality as i32 - 1);
                self.under_budget = 0.0;
            }
        } else {
            self.over_budget = 0.0;
            self.under_budget = 0.0;
        }
    }

    fn system_prefers_reduced_motion(&self) -> bool {
        if self.system_reduced_pushed >= 0 { return self.system_reduced_pushed != 0; }
        os::client_area_animations_off().unwrap_or(false)
    }

    fn system_on_battery(&self) -> bool {
        if self.battery_pushed >= 0 { return self.battery_pushed != 0; }
        os::on_battery().unwrap_or(false)
    }
}

// ===========================================================================
// Easing (pure)
// ===========================================================================

/// CSS cubic-bezier(x1, y1, x2, y2) at `t`.
pub fn ease_bezier(mut x1: f32, y1: f32, mut x2: f32, y2: f32, t: f32) -> f32 {
    if t.is_nan() || t <= 0.0 { return 0.0; }
    if t >= 1.0 { return 1.0; }
    x1 = clamp01(x1); // x must stay monotonic (CSS rule)
    x2 = clamp01(x2);
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let sample_x = |v: f32| ((ax * v + bx) * v + cx) * v;
    let slope_x = |v: f32| (3.0 * ax * v + 2.0 * bx) * v + cx;
    let mut sv = t;
    for _ in 0..8 {
        let err = sample_x(sv) - t;
        if err.abs() < 1e-5 { return ((ay * sv + by) * sv + cy) * sv; }
        let d = slope_x(sv);
        if d.abs() < 1e-6 { break; }
        sv -= err / d;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    sv = t;
    for _ in 0..32 {
        let x = sample_x(sv);
        if (x - t).abs() < 1e-5 { break; }
        if x < t { lo = sv; } else { hi = sv; }
        sv = (lo + hi) * 0.5;
    }
    ((ay * sv + by) * sv + cy) * sv
}

/// CSS steps(n, jump-end) at `t`.
pub fn ease_steps(steps: i32, t: f32) -> f32 {
    if t.is_nan() || t <= 0.0 { return 0.0; }
    if t >= 1.0 { return 1.0; }
    let steps = steps.max(1);
    (t * steps as f32).floor() / steps as f32
}

/// The curve `fn_` at `t` (clamped: 0 below 0, NaN included; 1 from 1 on).
pub fn ease(fn_: Easing, t: f32) -> f32 {
    if t.is_nan() || t <= 0.0 { return 0.0; } // also NaN
    if t >= 1.0 { return 1.0; }
    let c1 = 1.70158f32;
    let c2 = c1 * 1.525;
    let c3 = c1 + 1.0;
    let c4 = (2.0 * PI) / 3.0;
    let c5 = (2.0 * PI) / 4.5;
    match fn_ {
        Easing::Linear => t,
        Easing::QuadIn => ease_quad_in(t),
        Easing::QuadOut => ease_quad_out(t),
        Easing::QuadInOut => if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powf(2.0) * 0.5 },
        Easing::CubicIn => ease_cubic_in(t),
        Easing::CubicOut => ease_cubic_out(t),
        Easing::CubicInOut => if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powf(3.0) * 0.5 },
        Easing::ExpoOut => 1.0 - 2.0f32.powf(-10.0 * t),
        Easing::CircOut => {
            let u = t - 1.0;
            (1.0 - u * u).sqrt()
        }
        Easing::BackOut => {
            let u = t - 1.0;
            1.0 + c3 * u * u * u + c1 * u * u
        }
        Easing::ElasticOut => 2.0f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0,
        Easing::BounceOut => bounce_out(t),
        Easing::SineIn => 1.0 - (t * PI * 0.5).cos(),
        Easing::SineOut => (t * PI * 0.5).sin(),
        Easing::SineInOut => -((PI * t).cos() - 1.0) * 0.5,
        Easing::QuartIn => ease_quart_in(t),
        Easing::QuartOut => ease_quart_out(t),
        Easing::QuartInOut => if t < 0.5 { 8.0 * t * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powf(4.0) * 0.5 },
        Easing::QuintIn => ease_quint_in(t),
        Easing::QuintOut => ease_quint_out(t),
        Easing::QuintInOut => if t < 0.5 { 16.0 * t * t * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powf(5.0) * 0.5 },
        Easing::ExpoIn => 2.0f32.powf(10.0 * t - 10.0),
        Easing::ExpoInOut => {
            if t < 0.5 { 2.0f32.powf(20.0 * t - 10.0) * 0.5 } else { (2.0 - 2.0f32.powf(-20.0 * t + 10.0)) * 0.5 }
        }
        Easing::CircIn => 1.0 - (1.0 - t * t).sqrt(),
        Easing::CircInOut => {
            if t < 0.5 { (1.0 - (1.0 - 4.0 * t * t).sqrt()) * 0.5 } else { ((1.0 - (-2.0 * t + 2.0).powf(2.0)).sqrt() + 1.0) * 0.5 }
        }
        Easing::BackIn => c3 * t * t * t - c1 * t * t,
        Easing::BackInOut => {
            if t < 0.5 {
                ((2.0 * t).powf(2.0) * ((c2 + 1.0) * 2.0 * t - c2)) * 0.5
            } else {
                ((2.0 * t - 2.0).powf(2.0) * ((c2 + 1.0) * (t * 2.0 - 2.0) + c2) + 2.0) * 0.5
            }
        }
        Easing::ElasticIn => -(2.0f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * c4).sin(),
        Easing::ElasticInOut => {
            if t < 0.5 {
                -(2.0f32.powf(20.0 * t - 10.0) * ((20.0 * t - 11.125) * c5).sin()) * 0.5
            } else {
                (2.0f32.powf(-20.0 * t + 10.0) * ((20.0 * t - 11.125) * c5).sin()) * 0.5 + 1.0
            }
        }
        Easing::BounceIn => 1.0 - bounce_out(1.0 - t),
        Easing::BounceInOut => {
            if t < 0.5 { (1.0 - bounce_out(1.0 - 2.0 * t)) * 0.5 } else { (1.0 + bounce_out(2.0 * t - 1.0)) * 0.5 }
        }
        Easing::CubicBezier => ease_bezier(0.25, 0.10, 0.25, 1.0, t),
        Easing::Steps => ease_steps(4, t),
    }
}

/// `ease(p, t)`: honours `bezier` / `steps`.
pub fn ease_params(p: &AnimParams, t: f32) -> f32 {
    match p.easing {
        Easing::CubicBezier => ease_bezier(p.bezier[0], p.bezier[1], p.bezier[2], p.bezier[3], t),
        Easing::Steps => ease_steps(p.steps, t),
        e => ease(e, t),
    }
}

/// Name of a curve ("CubicOut", ...).
pub fn easing_name(fn_: Easing) -> &'static str {
    const NAMES: [&str; EASING_COUNT] = [
        "Linear", "QuadIn", "QuadOut", "QuadInOut", "CubicIn", "CubicOut", "CubicInOut", "ExpoOut", "CircOut", "BackOut",
        "ElasticOut", "BounceOut", "SineIn", "SineOut", "SineInOut", "QuartIn", "QuartOut", "QuartInOut", "QuintIn", "QuintOut",
        "QuintInOut", "ExpoIn", "ExpoInOut", "CircIn", "CircInOut", "BackIn", "BackInOut", "ElasticIn", "ElasticInOut",
        "BounceIn", "BounceInOut", "CubicBezier", "Steps",
    ];
    NAMES.get(fn_ as usize).copied().unwrap_or("?")
}

// ===========================================================================
// Colour (pure)
// ===========================================================================

/// sRGB floats into a blending space.
pub fn color_to_space(c: Vec4, space: ColorSpace) -> Vec4 {
    if space == ColorSpace::SRgb { return c; }
    let (r, g, b) = (srgb_to_linear(c.x), srgb_to_linear(c.y), srgb_to_linear(c.z));
    if space == ColorSpace::Linear { return Vec4::new(r, g, b, c.w); }
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    Vec4::new(
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        c.w,
    )
}

/// A blending-space colour back to sRGB floats (clamped).
pub fn color_from_space(c: Vec4, space: ColorSpace) -> Vec4 {
    if space == ColorSpace::SRgb { return c; }
    let (r, g, b);
    if space == ColorSpace::Linear {
        r = c.x;
        g = c.y;
        b = c.z;
    } else {
        let l_ = c.x + 0.396_337_78 * c.y + 0.215_803_76 * c.z;
        let m_ = c.x - 0.105_561_346 * c.y - 0.063_854_17 * c.z;
        let s_ = c.x - 0.089_484_18 * c.y - 1.291_485_5 * c.z;
        let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
        r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
        g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
        b = -0.0041960863 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    }
    Vec4::new(clamp01(linear_to_srgb(r)), clamp01(linear_to_srgb(g)), clamp01(linear_to_srgb(b)), c.w)
}

/// Blends two sRGB float colours in `space` (fading from / to clear keeps the hue).
pub fn mix_color_vec4(a_in: Vec4, b_in: Vec4, t: f32, space: ColorSpace) -> Vec4 {
    if t.is_nan() || t <= 0.0 { return a_in; }
    if t >= 1.0 { return b_in; }
    let (mut a, mut b) = (a_in, b_in);
    if a.w <= 0.0 {
        a.x = b.x;
        a.y = b.y;
        a.z = b.z;
    }
    if b.w <= 0.0 {
        b.x = a.x;
        b.y = a.y;
        b.z = a.z;
    }
    let (sa, sb) = (color_to_space(a, space), color_to_space(b, space));
    color_from_space(Vec4::new(sa.x + (sb.x - sa.x) * t, sa.y + (sb.y - sa.y) * t, sa.z + (sb.z - sa.z) * t, sa.w + (sb.w - sa.w) * t),
                     space)
}

/// Blends two packed colours in `space`.
pub fn mix_color(a: Color, b: Color, t: f32, space: ColorSpace) -> Color {
    Color(color_convert_float4_to_u32(mix_color_vec4(color_convert_u32_to_float4(a.0), color_convert_u32_to_float4(b.0), t, space)))
}

/// Samples a keyframe track at `time` (keys sorted by time).
pub fn eval_keyframes(keys: &[Keyframe], time: f32, loop_mode: Loop) -> f32 {
    let count = keys.len();
    if count == 0 { return 0.0; }
    if count == 1 { return keys[0].value; }
    let (t0, t1) = (keys[0].time, keys[count - 1].time);
    let span = t1 - t0;
    let mut t = if time.is_finite() { time } else { t0 };
    if span > 0.0 && loop_mode != Loop::None && t > t0 {
        let mut local = (t - t0) % if loop_mode == Loop::PingPong { span * 2.0 } else { span };
        if loop_mode == Loop::PingPong && local > span { local = span * 2.0 - local; }
        t = t0 + local;
    }
    if t <= t0 { return keys[0].value; }
    if t >= t1 { return keys[count - 1].value; }
    let mut i = 0usize;
    while i < count - 2 && t >= keys[i + 1].time { i += 1; }
    let (a, b) = (&keys[i], &keys[i + 1]);
    let seg = b.time - a.time;
    let u = if seg > 0.0 { (t - a.time) / seg } else { 1.0 };
    a.value + (b.value - a.value) * ease(a.easing, u)
}

/// OS queries (reduced motion, battery, idle wait).
mod os {
    #[cfg(windows)]
    mod sys {
        #[repr(C)]
        #[derive(Default)]
        pub struct SystemPowerStatus {
            pub ac: u8,
            pub flag: u8,
            pub percent: u8,
            pub status: u8,
            pub life: u32,
            pub full: u32,
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            pub fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
            pub fn MsgWaitForMultipleObjectsEx(count: u32, handles: *const core::ffi::c_void, ms: u32, wake_mask: u32, flags: u32) -> u32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            pub fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
        }
    }

    /// SPI_GETCLIENTAREAANIMATION off?
    pub fn client_area_animations_off() -> Option<bool> {
        #[cfg(windows)]
        {
            let mut on: i32 = 1;
            // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to pv.
            let ok = unsafe { sys::SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0) };
            if ok != 0 { return Some(on == 0); }
        }
        None
    }

    /// Running on battery?
    pub fn on_battery() -> Option<bool> {
        #[cfg(windows)]
        {
            let mut ps = sys::SystemPowerStatus::default();
            // SAFETY: ps is a valid SYSTEM_POWER_STATUS.
            if unsafe { sys::GetSystemPowerStatus(&mut ps) } != 0 { return Some(ps.ac == 0); } // 1 = mains, 255 = unknown
        }
        None
    }

    /// Sleeps in the message queue up to `seconds`; Some(true) when input arrived.
    pub fn wait_messages(seconds: f32) -> Option<bool> {
        #[cfg(windows)]
        {
            // SAFETY: no handles; QS_ALLINPUT | MWMO_INPUTAVAILABLE.
            let r = unsafe { sys::MsgWaitForMultipleObjectsEx(0, core::ptr::null(), (seconds * 1000.0 + 0.5) as u32, 0x04FF, 0x0004) };
            return Some(r == 0);
        }
        #[allow(unreachable_code)]
        {
            let _ = seconds;
            None
        }
    }
}

// ===========================================================================
// Stateful API: ctx.anim().*
// ===========================================================================

/// The `vg::anim::` functions bound to a context (`ctx.anim()`).
pub struct Anim<'a> {
    ctx: &'a mut Context,
}

impl Context {
    /// The animation substrate of this context (C++ `vg::anim::`).
    pub fn anim(&mut self) -> Anim<'_> { Anim { ctx: self } }

    pub(crate) fn motion_state(&mut self) -> &mut MotionState { self.motion.get_or_insert_with(Box::default) }

    /// new_frame() hook (`anim::new_frame_update`).
    pub(crate) fn motion_new_frame(&mut self) { self.anim().new_frame_update(); }

    /// Effects quality (`anim::get_quality`), Full when the substrate is unused.
    pub fn anim_quality(&self) -> Quality { self.motion.as_ref().map_or(Quality::Full, |m| m.quality) }
}

impl Anim<'_> {
    fn st(&mut self) -> &mut MotionState { self.ctx.motion_state() }

    // --- Animated values, keyed by ID ---------------------------------------

    pub fn anim_float(&mut self, id: Id, target: f32, p: &AnimParams) -> f32 { self.st().tween_scalar(id, target, p, false) }

    pub fn anim_bool(&mut self, id: Id, open: bool, p: &AnimParams) -> f32 {
        clamp01(self.st().tween_scalar(id, if open { 1.0 } else { 0.0 }, p, true))
    }

    /// Like anim_bool, animates in on first appearance and stays visible until
    /// the exit fade ends.
    pub fn anim_presence(&mut self, id: Id, present: bool, p_in: &AnimParams) -> Presence {
        let s = self.st();
        let mut r = Presence::default();
        if !present && s.find_ref(id).is_none() { return r; } // never shown, or already gone
        let mut p = *p_in;
        p.animate_appear = true;
        p.appear_from.x = 0.0;
        r.t = clamp01(s.tween_scalar(id, if present { 1.0 } else { 0.0 }, &p, true));
        r.visible = present || r.t > 0.0;
        if !r.visible { s.free_id(id); } // the next appearance animates in again
        r
    }

    pub fn anim_vec2(&mut self, id: Id, target: Vec2, p: &AnimParams) -> Vec2 {
        let tg = [target.x, target.y, 0.0, 0.0];
        let from = [p.appear_from.x, p.appear_from.y, 0.0, 0.0];
        let v = self.st().tween_vec(id, Kind::VecTween, &tg, &from, p, false, ColorSpace::SRgb);
        Vec2::new(v.x, v.y)
    }

    pub fn anim_vec4(&mut self, id: Id, target: Vec4, p: &AnimParams) -> Vec4 {
        let tg = [target.x, target.y, target.z, target.w];
        let from = [p.appear_from.x, p.appear_from.y, p.appear_from.z, p.appear_from.w];
        self.st().tween_vec(id, Kind::VecTween, &tg, &from, p, false, ColorSpace::SRgb)
    }

    /// Colour tween (floats, clamped 0..1).
    pub fn anim_color_vec4(&mut self, id: Id, target: Vec4, p: &AnimParams) -> Vec4 {
        let tg = [target.x, target.y, target.z, target.w];
        let af = p.appear_from;
        let from_clear = af.x == 0.0 && af.y == 0.0 && af.z == 0.0 && af.w == 0.0;
        let from = [
            if from_clear { target.x } else { af.x },
            if from_clear { target.y } else { af.y },
            if from_clear { target.z } else { af.z },
            if from_clear { 0.0 } else { af.w },
        ];
        let v = self.st().tween_vec(id, Kind::ColorTween, &tg, &from, p, true, p.color_space);
        Vec4::new(clamp01(v.x), clamp01(v.y), clamp01(v.z), clamp01(v.w))
    }

    /// Colour tween (packed).
    pub fn anim_color(&mut self, id: Id, target: Color, p: &AnimParams) -> Color {
        Color(color_convert_float4_to_u32(self.anim_color_vec4(id, color_convert_u32_to_float4(target.0), p)))
    }

    /// Spring (fixed 1/240 s sub-steps: stable at any frame rate).
    pub fn spring_float(&mut self, id: Id, target: f32, p: &SpringParams) -> f32 {
        let s = self.st();
        let (i, created) = s.get_scalar(id, Kind::ScalarSpring, if p.animate_appear { p.appear_from.x } else { target });
        if created && p.animate_appear { s.scalars[i].frame = s.frame - 1; }
        if s.scalars[i].frame == s.frame { return s.scalars[i].cur; }
        let dt = s.spring_dt(p);
        let frame = s.frame;
        let sl = &mut s.scalars[i];
        sl.frame = frame;
        sl.target = target;
        if dt < 0.0 {
            sl.cur = target;
            sl.vel = 0.0;
            return sl.cur;
        }
        let (mut x, mut v) = (sl.cur, sl.vel);
        integrate_spring(&mut x, &mut v, target, p, dt);
        sl.vel = v;
        sl.cur = x;
        if (x - target).abs() < p.eps && v.abs() < p.eps {
            sl.cur = target;
            sl.vel = 0.0;
        } else {
            s.mark_active();
        }
        s.scalars[i].cur
    }

    pub fn spring_vec2(&mut self, id: Id, target: Vec2, p: &SpringParams) -> Vec2 {
        let s = self.st();
        let init = [if p.animate_appear { p.appear_from.x } else { target.x }, if p.animate_appear { p.appear_from.y } else { target.y }, 0.0, 0.0];
        let (i, created) = s.get_vec(id, Kind::VecSpring, &init);
        if created && p.animate_appear { s.vecs[i].frame = s.frame - 1; }
        if s.vecs[i].frame == s.frame { return Vec2::new(s.vecs[i].cur[0], s.vecs[i].cur[1]); }
        let dt = s.spring_dt(p);
        let frame = s.frame;
        let sl = &mut s.vecs[i];
        sl.frame = frame;
        sl.target[0] = target.x;
        sl.target[1] = target.y;
        if dt < 0.0 {
            sl.cur[0] = target.x;
            sl.cur[1] = target.y;
            sl.vel[0] = 0.0;
            sl.vel[1] = 0.0;
            return target;
        }
        let mut settled = true;
        for c in 0..2 {
            let tgt = sl.target[c];
            integrate_spring(&mut sl.cur[c], &mut sl.vel[c], tgt, p, dt);
            if (sl.cur[c] - sl.target[c]).abs() < p.eps && sl.vel[c].abs() < p.eps {
                sl.cur[c] = sl.target[c];
                sl.vel[c] = 0.0;
            } else {
                settled = false;
            }
        }
        let out = Vec2::new(sl.cur[0], sl.cur[1]);
        if !settled { s.mark_active(); }
        out
    }

    pub fn spring_impulse(&mut self, id: Id, velocity: f32) {
        let s = self.st();
        let Some(r) = s.find_ref(id) else { return };
        if !velocity.is_finite() { return; }
        if r.vec {
            let sl = &mut s.vecs[r.index];
            if sl.kind == Kind::VecSpring { sl.vel[0] += velocity; }
        } else {
            let sl = &mut s.scalars[r.index];
            if sl.kind == Kind::ScalarSpring { sl.vel += velocity; }
        }
        s.mark_active();
    }

    pub fn spring_impulse_vec2(&mut self, id: Id, velocity: Vec2) {
        let s = self.st();
        let Some(r) = s.find_ref(id) else { return };
        if !velocity.x.is_finite() || !velocity.y.is_finite() { return; }
        if r.vec {
            let sl = &mut s.vecs[r.index];
            if sl.kind == Kind::VecSpring {
                sl.vel[0] += velocity.x;
                sl.vel[1] += velocity.y;
            }
        } else {
            let sl = &mut s.scalars[r.index];
            if sl.kind == Kind::ScalarSpring { sl.vel += velocity.x; }
        }
        s.mark_active();
    }

    pub fn spring_velocity(&mut self, id: Id) -> f32 {
        let s = self.st();
        let Some(r) = s.find_ref(id) else { return 0.0 };
        if r.vec {
            let sl = &s.vecs[r.index];
            return if sl.kind == Kind::VecSpring { sl.vel[0] } else { 0.0 };
        }
        let sl = &s.scalars[r.index];
        if sl.kind == Kind::ScalarSpring { sl.vel } else { 0.0 }
    }

    // --- Clocks, loops and keyframes ----------------------------------------

    pub fn get_anim_time(&mut self) -> f64 { self.st().anim_time }
    pub fn get_anim_delta_time(&mut self) -> f32 { self.st().clock_dt }

    /// 0..1 within a repeating cycle of `period` seconds. Decorative loops hold under reduce_motion.
    pub fn phase(&mut self, period: f32, offset: f32, decorative: bool) -> f32 {
        let s = self.st();
        if period.is_nan() || period <= 0.0 || !offset.is_finite() { return 0.0; }
        if decorative && (s.motion.reduce_motion || s.motion.scale <= 0.0) { return offset - offset.floor(); }
        if s.motion.time_scale > 0.0 { s.mark_active(); }
        let c = s.anim_time / period as f64 + offset as f64;
        (c - c.floor()) as f32
    }

    pub fn loop_(&mut self, period: f32, mode: Loop, e: Easing, decorative: bool) -> f32 {
        let p = self.phase(period, 0.0, decorative);
        let u = if mode == Loop::PingPong { if p < 0.5 { p * 2.0 } else { 2.0 - p * 2.0 } } else { p };
        ease(e, u)
    }

    pub fn anim_clock(&mut self, id: Id, playing: bool, rate: f32, restart: bool) -> f32 {
        let s = self.st();
        let (i, created) = s.get_scalar(id, Kind::Clock, 0.0);
        if restart { s.scalars[i].cur = 0.0; }
        if s.scalars[i].frame == s.frame && !created { return s.scalars[i].cur; }
        let (frame, cdt) = (s.frame, s.clock_dt);
        let sl = &mut s.scalars[i];
        sl.frame = frame;
        if playing {
            if !created && rate.is_finite() { sl.cur += cdt * rate; }
            s.mark_active();
        }
        s.scalars[i].cur
    }

    pub fn keyframes_playing(&mut self, id: Id, keys: &[Keyframe]) -> bool {
        let s = self.st();
        let Some(last) = keys.last() else { return false };
        match s.find_ref(id) {
            Some(r) if !r.vec => s.scalars[r.index].cur < last.time,
            _ => true, // not started yet counts as pending
        }
    }

    pub fn anim_keyframes(&mut self, id: Id, keys: &[Keyframe], playing: bool, loop_mode: Loop) -> f32 {
        if keys.is_empty() { return 0.0; }
        let has = self.st().find_ref(id).is_some();
        let finished = loop_mode == Loop::None && has && !self.keyframes_playing(id, keys);
        let t = self.anim_clock(id, playing && !finished, 1.0, false);
        eval_keyframes(keys, t, loop_mode)
    }

    // --- Widget motion --------------------------------------------------------

    pub fn get_motion_config(&mut self) -> &mut MotionConfig { &mut self.st().motion }
    pub fn scaled_duration(&mut self, seconds: f32, unscaled: bool) -> f32 { self.st().effective_duration(seconds, unscaled, false) }
    pub fn scaled_fade_duration(&mut self, seconds: f32, unscaled: bool) -> f32 { self.st().effective_duration(seconds, unscaled, true) }
    pub fn is_motion_reduced(&mut self) -> bool {
        let s = self.st();
        s.motion.reduce_motion || s.motion.scale <= 0.0
    }

    /// Rest-aware colour easing for elements drawn every frame (no slot held at rest).
    pub fn state_color(&mut self, key: Id, target: Vec4, rest: Vec4, duration: f32) -> Vec4 {
        let s = self.st();
        let r = s.find_ref(key);
        let at_rest = target == rest;
        if duration.is_nan() || duration <= 0.0 {
            if r.is_some() { s.free_id(key); }
            return target;
        }
        let i = match r {
            Some(r) if r.vec => r.index,
            _ => {
                if r.is_some() { s.free_id(key); }
                if at_rest { return target; }
                let from = [rest.x, rest.y, rest.z, rest.w];
                let i = s.alloc_vec(key, Kind::ColorTween, &from);
                s.vecs[i].frame = s.frame - 1;
                i
            }
        };
        let p = AnimParams { duration, ..Default::default() };
        let tg = [target.x, target.y, target.z, target.w];
        let cdt = s.clock_dt;
        s.advance_vec_tween(i, Kind::ColorTween, &tg, &p, duration, cdt, ColorSpace::SRgb);
        let c = s.vecs[i].cur;
        let out = Vec4::new(clamp01(c[0]), clamp01(c[1]), clamp01(c[2]), clamp01(c[3]));
        let settled = c == tg;
        if settled && at_rest { s.free_id(key); }
        out
    }

    pub fn state_float(&mut self, key: Id, target: f32, rest: f32, duration: f32, easing: Easing) -> f32 {
        let s = self.st();
        state_float_impl(s, key, target, rest, duration, easing)
    }

    /// Mark this frame as animating without a pooled tween.
    pub fn keep_animating(&mut self) { self.st().mark_active(); }

    pub fn system_prefers_reduced_motion(&mut self) -> bool { self.st().system_prefers_reduced_motion() }

    pub fn set_system_reduced_motion(&mut self, reduced: bool) {
        let s = self.st();
        s.system_reduced_pushed = if reduced { 1 } else { 0 };
        s.system_poll = 0.0; // follow_system picks it up next frame
    }

    // --- Transitions ----------------------------------------------------------

    fn push_scope(&mut self, kind: u8, fade_t: f32, off_x: f32, off_y: f32, fade: bool) {
        let list = self.ctx.current_window;
        let vtx = list.map_or(0, |w| self.ctx.win(w).draw_list.vtx_count());
        let alpha = self.ctx.style.alpha;
        let s = self.st();
        let depth = s.scope_depth;
        s.scope_depth += 1;
        if depth >= MAX_SCOPES { return; } // too deep: drawn plainly, End still balances
        let f = &mut s.scopes[depth as usize];
        f.kind = kind;
        f.list = list;
        f.vtx_start = vtx;
        f.off_x = (off_x + 0.5).floor();
        f.off_y = (off_y + 0.5).floor();
        f.pushed_alpha = fade && fade_t < 1.0;
        let (pushed, moved) = (f.pushed_alpha, f.off_x != 0.0 || f.off_y != 0.0);
        if pushed || moved { s.mark_active(); }
        if pushed { self.ctx.push_style_var(StyleVar::Alpha, alpha * clamp01(fade_t)); }
    }

    fn pop_scope(&mut self, kind: u8) {
        let s = self.st();
        debug_assert!(s.scope_depth > 0, "end_appear/end_transition/end_glide without a begin");
        if s.scope_depth <= 0 { return; }
        s.scope_depth -= 1;
        let depth = s.scope_depth;
        if depth >= MAX_SCOPES { return; }
        let f = s.scopes[depth as usize];
        debug_assert!(f.kind == kind, "mismatched begin/end transition pair");
        if f.pushed_alpha { self.ctx.pop_style_var(); }
        let moved = f.off_x != 0.0 || f.off_y != 0.0;
        if let Some(w) = f.list.filter(|&w| moved && Some(w) == self.ctx.current_window) {
            let v = self.ctx.win_mut(w).draw_list.vertices_mut();
            for vert in v.iter_mut().skip(f.vtx_start as usize) {
                vert.pos.x += f.off_x;
                vert.pos.y += f.off_y;
            }
        }
    }

    /// Fades / rises the contents in the first time `id` is drawn (again after a pause).
    pub fn begin_appear(&mut self, id: Id, p: &TransitionParams) {
        let (t, reduced) = {
            let s = self.st();
            let (mi, created) = s.get_memo(salt(id, 0x4150_5052));
            let fresh = created || s.memo_age(&s.memos[mi]) > REARM_FRAMES;
            s.memos[mi].frame = s.frame;
            let key = salt(id, 0x4150_5054);
            if fresh { s.free_id(key); }
            let dur = s.effective_duration(p.duration, false, true);
            let t = state_float_impl(s, key, 1.0, if fresh { 0.0 } else { 1.0 }, dur, p.easing);
            (t, s.motion.reduce_motion || s.motion.scale <= 0.0)
        };
        let def = p.offset.x == 0.0 && p.offset.y == 0.0;
        let k = if reduced { 0.0 } else { 1.0 - t };
        self.push_scope(SCOPE_APPEAR, t, (if def { 0.0 } else { p.offset.x }) * k, (if def { 8.0 } else { p.offset.y }) * k, p.fade);
    }
    pub fn end_appear(&mut self) { self.pop_scope(SCOPE_APPEAR); }

    /// Slides / fades between contents keyed by `key_value` (tab pages, wizard steps).
    pub fn begin_transition(&mut self, id: Id, key_value: i32, p: &TransitionParams) {
        let (t, a, reduced) = {
            let s = self.st();
            let (mi, created) = s.get_memo(salt(id, 0x5452_4E53));
            let key = salt(id, 0x5452_4E54);
            let dur = s.effective_duration(p.duration, false, true);
            let t;
            if created || s.memo_age(&s.memos[mi]) > REARM_FRAMES {
                s.memos[mi].i = key_value;
                s.memos[mi].a = 0.0;
                s.free_id(key);
                t = 1.0;
            } else if s.memos[mi].i != key_value {
                s.memos[mi].a = if key_value > s.memos[mi].i { 1.0 } else { -1.0 };
                s.memos[mi].i = key_value;
                s.free_id(key);
                t = state_float_impl(s, key, 1.0, 0.0, dur, p.easing);
            } else {
                t = state_float_impl(s, key, 1.0, 1.0, dur, p.easing);
            }
            s.memos[mi].frame = s.frame;
            (t, s.memos[mi].a, s.motion.reduce_motion || s.motion.scale <= 0.0)
        };
        let def = p.offset.x == 0.0 && p.offset.y == 0.0;
        let k = if reduced { 0.0 } else { (1.0 - t) * a };
        self.push_scope(SCOPE_TRANSITION, t, (if def { 16.0 } else { p.offset.x }) * k, (if def { 0.0 } else { p.offset.y }) * k, p.fade);
    }
    pub fn end_transition(&mut self) { self.pop_scope(SCOPE_TRANSITION); }

    /// Glides the contents from where they were last frame to their new place.
    pub fn begin_glide(&mut self, id: Id, duration: f32) {
        let pos = self.ctx.get_cursor_pos(); // content space: scrolling is not a move
        let (cur_x, cur_y) = {
            let s = self.st();
            let (mi, created) = s.get_memo(salt(id, 0x474C_444D));
            let seen = !created && s.memo_age(&s.memos[mi]) <= 2;
            let key = salt(id, 0x474C_4454);
            let dur = s.effective_duration(duration, false, false);
            let (mut cur_x, mut cur_y) = (pos.x, pos.y);
            let mut sl = match s.find_ref(key) { Some(r) if r.vec => Some(r.index), _ => None };
            let m = s.memos[mi];
            if sl.is_none() && seen && dur > 0.0 && ((pos.x - m.a).abs() > 0.5 || (pos.y - m.b).abs() > 0.5) {
                let from = [m.a, m.b, 0.0, 0.0];
                let i = s.alloc_vec(key, Kind::VecTween, &from);
                s.vecs[i].frame = s.frame - 1;
                sl = Some(i);
            }
            if sl.is_some() && (!seen || dur <= 0.0) {
                s.free_id(key);
                sl = None;
            }
            if let Some(i) = sl {
                let ap = AnimParams::default();
                let tg = [pos.x, pos.y, 0.0, 0.0];
                let cdt = s.clock_dt;
                s.advance_vec_tween(i, Kind::VecTween, &tg, &ap, dur, cdt, ColorSpace::SRgb);
                cur_x = s.vecs[i].cur[0];
                cur_y = s.vecs[i].cur[1];
                if s.vecs[i].cur[0] == tg[0] && s.vecs[i].cur[1] == tg[1] { s.free_id(key); }
            }
            s.memos[mi].a = pos.x;
            s.memos[mi].b = pos.y;
            s.memos[mi].frame = s.frame;
            (cur_x, cur_y)
        };
        self.push_scope(SCOPE_GLIDE, 1.0, cur_x - pos.x, cur_y - pos.y, false);
    }
    pub fn end_glide(&mut self) { self.pop_scope(SCOPE_GLIDE); }

    // --- Frame pacing, power and quality --------------------------------------

    pub fn get_perf_config(&mut self) -> &mut PerfConfig { &mut self.st().perf }

    pub fn system_on_battery(&mut self) -> bool { self.st().system_on_battery() }

    pub fn set_system_on_battery(&mut self, on_battery: bool) {
        let s = self.st();
        s.battery_pushed = if on_battery { 1 } else { 0 };
        s.battery_cached = on_battery;
    }

    pub fn is_low_power(&mut self) -> bool {
        let focused = self.ctx.is_app_focused();
        let s = self.st();
        match s.perf.power {
            PowerMode::Low => true,
            PowerMode::Normal => false,
            PowerMode::Auto => s.battery_cached || (s.perf.background_is_low_power && !focused),
        }
    }

    pub fn get_quality(&mut self) -> Quality { self.st().quality }

    pub fn report_frame_time(&mut self, seconds: f32) {
        if seconds.is_finite() { self.st().reported_frame = seconds; }
    }

    /// How long the application may sleep before the next frame.
    pub fn idle_wait_timeout(&mut self, wants_redraw: bool) -> f32 {
        let low_power = self.is_low_power();
        let text = self.ctx.want_text_input();
        let hovered = self.ctx.is_any_item_hovered();
        let any_down = (0..5).any(|b| MouseButton::from_index(b).is_some_and(|mb| self.ctx.is_mouse_down(mb)));
        let s = self.st();
        let since = (wall_now() - s.last_frame_wall) as f32;
        if wants_redraw {
            if !low_power { return 0.0; }
            let frame = 1.0 / s.perf.low_power_fps.max(1.0);
            return if frame > since { frame - since } else { 0.0 };
        }
        let mut t = s.perf.max_idle_wait.max(0.0);
        if text { t = t.min(0.25); } // the caret blinks
        if hovered { t = t.min(0.1); } // tooltip delays
        if any_down { t = t.min(1.0 / 30.0); }
        if t > since { t - since } else { 0.0 }
    }

    /// Windows: sleeps in the message queue up to idle_wait_timeout(); true when input arrived.
    pub fn wait_for_events(&mut self, wants_redraw: bool) -> bool {
        let t = self.idle_wait_timeout(wants_redraw);
        if t <= 0.0 { return false; }
        match os::wait_messages(t) {
            Some(r) => {
                self.st().slept_before_frame = true;
                r
            }
            None => false,
        }
    }

    // --- Lifecycle / queries --------------------------------------------------

    /// new_frame() calls this; call it yourself only when driving the substrate without a frame.
    pub fn new_frame_update(&mut self) {
        let ctx_frame = self.ctx.frame_count;
        let ctx_dt = self.ctx.delta_time;
        let s = self.st();
        if s.updated_ctx_frame == ctx_frame && ctx_frame != 0 { return; } // once per frame
        s.updated_ctx_frame = ctx_frame;
        s.needs_refresh = s.any_active;
        s.any_active = false;
        s.frame += 1;
        let mut dt = s.dt_override;
        if dt < 0.0 { dt = ctx_dt.max(0.0); }
        if !dt.is_finite() { dt = 0.0; }
        let ts = if s.motion.time_scale > 0.0 && s.motion.time_scale.is_finite() { s.motion.time_scale } else { 0.0 };
        s.raw_dt = dt;
        s.clock_dt = dt * ts;
        s.anim_time += s.clock_dt as f64;
        debug_assert!(s.scope_depth == 0, "begin_appear/begin_transition/begin_glide missing its end");
        s.scope_depth = 0;
        if s.motion.follow_system {
            s.system_poll -= dt;
            if s.system_poll <= 0.0 {
                s.system_poll = 1.0;
                s.motion.reduce_motion = s.system_prefers_reduced_motion();
            }
        } else {
            s.system_poll = 0.0;
        }
        if (s.frame & 63) == 0 && !s.memos.is_empty() { s.prune_memos(); }
        if s.perf.power == PowerMode::Auto {
            s.battery_poll -= dt;
            if s.battery_poll <= 0.0 {
                s.battery_poll = 2.0;
                s.battery_cached = s.system_on_battery();
            }
        }
        s.update_quality_governor(dt);
        s.slept_before_frame = false;
        s.reported_frame = -1.0;
        s.last_frame_wall = wall_now();
        let (frame, evict) = (s.frame, s.evict_frames);
        for i in 0..s.scalars.len() {
            let sl = s.scalars[i];
            if sl.kind == Kind::Free || !is_stale(sl.frame, frame, evict) { continue; }
            s.refs.remove(&sl.key.0);
            s.scalars[i].kind = Kind::Free;
            s.scalar_free.push(i);
        }
        for i in 0..s.vecs.len() {
            let sl = s.vecs[i];
            if sl.kind == Kind::Free || !is_stale(sl.frame, frame, evict) { continue; }
            s.refs.remove(&sl.key.0);
            s.vecs[i].kind = Kind::Free;
            s.vec_free.push(i);
        }
    }

    pub fn is_animating(&mut self) -> bool {
        let s = self.st();
        s.any_active || s.needs_refresh
    }

    pub fn reset(&mut self, id: Id) { self.st().free_id(id); }

    pub fn shutdown(&mut self) { self.ctx.motion = None; }

    pub fn set_eviction_frames(&mut self, frames: i32) { self.st().evict_frames = frames.max(1); }

    pub fn set_delta_time_override_for_testing(&mut self, dt: f32) { self.st().dt_override = dt; }

    pub fn pool_active_count(&mut self) -> i32 {
        let s = self.st();
        (s.scalars.iter().filter(|sl| sl.kind != Kind::Free).count() + s.vecs.iter().filter(|sl| sl.kind != Kind::Free).count()) as i32
    }

    pub fn pool_capacity(&mut self) -> i32 {
        let s = self.st();
        (s.scalars.len() + s.vecs.len()) as i32
    }
}

fn integrate_spring(x: &mut f32, v: &mut f32, target: f32, p: &SpringParams, dt: f32) {
    let m = if p.mass > 1e-4 { p.mass } else { 1e-4 };
    let h_max = 1.0f32 / 240.0;
    let n = ((dt / h_max).ceil() as i32).clamp(1, 64);
    let h = dt / n as f32;
    for _ in 0..n {
        let a = (-p.stiffness * (*x - target) - p.damping * *v) / m;
        *v += a * h;
        *x += *v * h;
    }
    if !x.is_finite() || !v.is_finite() {
        // hostile parameters
        *x = target;
        *v = 0.0;
    }
}

fn state_float_impl(s: &mut MotionState, key: Id, target: f32, rest: f32, duration: f32, easing: Easing) -> f32 {
    let r = s.find_ref(key);
    let at_rest = target == rest;
    if duration.is_nan() || duration <= 0.0 {
        if r.is_some() { s.free_id(key); }
        return target;
    }
    let i = match r {
        Some(r) if !r.vec && s.scalars[r.index].kind == Kind::ScalarTween => r.index,
        _ => {
            if r.is_some() { s.free_id(key); }
            if at_rest { return target; }
            let i = s.alloc_scalar(key, Kind::ScalarTween, rest);
            s.scalars[i].frame = s.frame - 1;
            i
        }
    };
    let p = AnimParams { duration, easing, ..Default::default() };
    let cdt = s.clock_dt;
    s.advance_scalar_tween(i, target, &p, duration, cdt);
    let out = s.scalars[i].cur;
    if s.scalars[i].cur == target && at_rest { s.free_id(key); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_endpoints_and_names() {
        for i in 0..EASING_COUNT as i32 {
            let e = Easing::from_i32(i).unwrap();
            assert_eq!(ease(e, 0.0), 0.0);
            assert_eq!(ease(e, 1.0), 1.0);
            assert_ne!(easing_name(e), "?");
        }
        assert_eq!(ease(Easing::Linear, f32::NAN), 0.0);
        assert_eq!(ease_steps(4, 0.3), 0.25);
        assert!((ease_bezier(0.0, 0.0, 1.0, 1.0, 0.5) - 0.5).abs() < 1e-3);
        let mid = mix_color_vec4(Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 0.0, 1.0, 1.0), 0.5, ColorSpace::OkLab);
        assert!(mid.x > 0.0 && mid.z > 0.0);
    }

    #[test]
    fn tween_reaches_target_and_evicts() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(0.05);
        let id = Id(42);
        let p = AnimParams { duration: 0.2, ..Default::default() };
        ctx.new_frame();
        assert_eq!(ctx.anim().anim_float(id, 0.0, &p), 0.0);
        ctx.render();
        let mut last = 0.0;
        for _ in 0..6 {
            ctx.new_frame();
            last = ctx.anim().anim_float(id, 1.0, &p);
            ctx.render();
        }
        assert_eq!(last, 1.0);
        assert_eq!(ctx.anim().pool_active_count(), 1);
        ctx.anim().set_eviction_frames(2);
        for _ in 0..3 {
            ctx.new_frame();
            ctx.render();
        }
        assert_eq!(ctx.anim().pool_active_count(), 0);
    }

    #[test]
    fn spring_settles_and_keyframes_eval() {
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        let id = Id(7);
        let mut v = 0.0;
        for i in 0..240 {
            ctx.new_frame();
            v = ctx.anim().spring_float(id, if i == 0 { 0.0 } else { 10.0 }, &SpringParams::default());
            ctx.render();
        }
        assert_eq!(v, 10.0);
        let keys = [Keyframe::new(0.0, 0.0, Easing::Linear), Keyframe::new(1.0, 10.0, Easing::Linear)];
        assert_eq!(eval_keyframes(&keys, 0.5, Loop::None), 5.0);
        assert_eq!(eval_keyframes(&keys, 1.5, Loop::PingPong), 5.0);
        assert_eq!(eval_keyframes(&keys, 2.0, Loop::None), 10.0);
    }
}
