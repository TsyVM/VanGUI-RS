//! `tests/test_modules.vg`: the Enhancement Suite modules one by one (anim,
//! loading, notify, feedback, banners). `vector_strokes_fills_and_measuring`
//! and `effects_groups_shadows_gradients_clips` draw through the software
//! renderer, so they are in crates/vangui/tests/cpp_suite.rs.

use super::common::*;
use crate::anim::motion::{
    color_from_space, color_to_space, ease, ease_bezier, ease_steps, easing_name, eval_keyframes, mix_color_vec4, AnimParams, ColorSpace,
    Easing, Keyframe, Loop, Presence, SpringParams, TransitionParams, EASING_COUNT,
};
use crate::app::banners::BannerType;
use crate::app::notify::{NotifyPos, ToastType, NOTIFY_ID_INVALID};
use crate::core::context::{Context, DrawTarget};
use crate::core::input_types::MouseButton;
use crate::core::types::{Color, Id, Vec2, Vec4};
use crate::draw::draw_list::DrawList;
use crate::effects::COLOR_AUTO;
use crate::widgets::loading::{BusyState, ProgressRingParams, SpinnerParams, SpinnerStyle, SplashParams};

fn near3(a: f32, b: f32) -> bool { (a - b).abs() <= 1e-3 }
fn nearf(a: f32, b: f32, eps: f32) -> bool { (a - b).abs() <= eps }

fn run_frames(t: &mut Context, n: i32) {
    for _ in 0..n {
        frame0(t);
    }
}

fn dur(d: f32) -> AnimParams { AnimParams { duration: d, ..AnimParams::default() } }

// ---------------------------------------------------------------------------
// anim (1.x vangui_anim)
// ---------------------------------------------------------------------------

#[test]
fn anim_easing_matches_1x() {
    for e in 0..EASING_COUNT as i32 {
        let e = Easing::from_i32(e).unwrap();
        assert_eq!(ease(e, 0.0), 0.0);
        assert_eq!(ease(e, 1.0), 1.0);
        assert_ne!(easing_name(e), "?");
        assert!(ease(e, 0.37).is_finite());
    }
    assert!(near3(ease(Easing::QuadOut, 0.5), 0.75));
    assert!(ease(Easing::BackOut, 0.6) > 1.0); // overshoot preserved
    assert!(near3(ease_steps(4, 0.3), 0.25));
    assert!(near3(ease_bezier(0.0, 0.0, 1.0, 1.0, 0.5), 0.5)); // linear bezier
    assert_eq!(ease(Easing::Linear, f32::NAN), 0.0);
    // C++: easing_name(static_cast<Easing>(999)) == "?". Rust cannot hold an
    // out-of-range Easing; the conversion refuses it instead.
    assert!(Easing::from_i32(999).is_none());
}

#[test]
fn anim_tweens_springs_presence() {
    let mut t = test_ctx();
    let id = Id(42);
    let mut v = 0.0f32;
    run_frame(&mut t, &mut |c| v = c.anim().anim_bool(id, false, &AnimParams::default()));
    assert_eq!(v, 0.0);
    let mut n = 0;
    loop {
        run_frame(&mut t, &mut |c| v = c.anim().anim_bool(id, true, &dur(0.2)));
        if v.is_nan() || v >= 1.0 {
            break;
        }
        n += 1;
        if n >= 100 {
            break;
        }
    }
    assert!((10..=14).contains(&n)); // 0.2 s at 60 fps
    // Proportional retarget: half-way reversal takes about half the time.
    run_frame(&mut t, &mut |c| v = c.anim().anim_float(Id(7), 0.0, &dur(0.2)));
    for _ in 0..6 {
        run_frame(&mut t, &mut |c| v = c.anim().anim_float(Id(7), 1.0, &dur(0.2)));
    }
    assert!(v > 0.3 && v < 1.0);
    n = 0;
    loop {
        run_frame(&mut t, &mut |c| v = c.anim().anim_float(Id(7), 0.0, &dur(0.2)));
        if v.is_nan() || v <= 0.0 {
            break;
        }
        n += 1;
        if n >= 100 {
            break;
        }
    }
    assert!(n < 12);
    // Springs settle on target.
    let mut sv = 0.0f32;
    run_frame(&mut t, &mut |c| sv = c.anim().spring_float(Id(9), 0.0, &SpringParams::default()));
    for _ in 0..240 {
        run_frame(&mut t, &mut |c| sv = c.anim().spring_float(Id(9), 10.0, &SpringParams::default()));
    }
    assert_eq!(sv, 10.0);
    t.anim().spring_impulse(Id(9), 500.0);
    run_frame(&mut t, &mut |c| sv = c.anim().spring_float(Id(9), 10.0, &SpringParams::default()));
    assert!(sv > 10.0);
    t.anim().spring_impulse(Id(9), f32::NAN); // rejected
    run_frame(&mut t, &mut |c| sv = c.anim().spring_float(Id(9), 10.0, &SpringParams { stiffness: 1e30, ..SpringParams::default() }));
    assert!(sv.is_finite());
    // Presence stays visible through the exit fade, then frees itself.
    let mut pr = Presence::default();
    run_frame(&mut t, &mut |c| pr = c.anim().anim_presence(Id(11), true, &AnimParams::default()));
    assert!(pr.visible && pr.t < 1.0); // animates in
    run_frames(&mut t, 30);
    run_frame(&mut t, &mut |c| pr = c.anim().anim_presence(Id(11), false, &AnimParams::default()));
    assert!(pr.visible);
    let mut i = 0;
    while i < 30 && pr.visible {
        run_frame(&mut t, &mut |c| pr = c.anim().anim_presence(Id(11), false, &AnimParams::default()));
        i += 1;
    }
    assert!(!pr.visible);
    // Reduced motion snaps movement but keeps (shortened) fades.
    t.anim().get_motion_config().reduce_motion = true;
    run_frame(&mut t, &mut |c| v = c.anim().anim_float(Id(13), 0.0, &AnimParams::default()));
    run_frame(&mut t, &mut |c| v = c.anim().anim_float(Id(13), 5.0, &AnimParams::default()));
    assert_eq!(v, 5.0);
    assert!(t.anim().is_motion_reduced());
    assert_eq!(t.anim().phase(1.0, 0.25, true), 0.25); // decorative loops hold
    t.anim().get_motion_config().reduce_motion = false;
    // Stale slots are evicted.
    run_frames(&mut t, 70);
    assert_eq!(t.anim().pool_active_count(), 0);
}

#[test]
fn anim_clock_keyframes_colors_scopes() {
    let mut t = test_ctx();
    let keys = [Keyframe::new(0.0, 0.0, Easing::Linear), Keyframe::new(1.0, 10.0, Easing::Linear), Keyframe::new(2.0, 0.0, Easing::Linear)];
    assert!(near3(eval_keyframes(&keys, 0.5, Loop::None), 5.0));
    assert!(near3(eval_keyframes(&keys, 2.5, Loop::Repeat), 5.0));
    assert!(near3(eval_keyframes(&keys, 3.0, Loop::PingPong), 10.0));
    assert_eq!(eval_keyframes(&[], 1.0, Loop::None), 0.0);
    let mut kv = 0.0f32;
    for _ in 0..31 {
        run_frame(&mut t, &mut |c| kv = c.anim().anim_keyframes(Id(3), &keys, true, Loop::None));
    }
    assert!(nearf(kv, 5.0, 0.4));
    // OKLab mid-point of black and white is perceptual mid-grey, sRGB is 0.5.
    let (a, b) = (Vec4::new(0.0, 0.0, 0.0, 1.0), Vec4::new(1.0, 1.0, 1.0, 1.0));
    assert!(near3(mix_color_vec4(a, b, 0.5, ColorSpace::SRgb).x, 0.5));
    assert!(mix_color_vec4(a, b, 0.5, ColorSpace::OkLab).x > 0.35);
    let rt = color_from_space(color_to_space(Vec4::new(0.2, 0.4, 0.6, 1.0), ColorSpace::OkLab), ColorSpace::OkLab);
    assert!(near3(rt.x, 0.2) && near3(rt.y, 0.4) && near3(rt.z, 0.6));
    // Appear scope offsets the content it wraps and balances.
    let (mut first_y, mut settled_y) = (0.0f32, 0.0f32);
    let draw = |c: &mut Context, out_y: &mut f32| {
        let _ = c.begin("Appear");
        let id = c.get_id("box");
        c.anim().begin_appear(id, &TransitionParams::default());
        let before = c.window_draw_list().unwrap().vtx_count();
        c.window_draw_list().unwrap().add_rect_filled(Vec2::new(100.0, 100.0), Vec2::new(120.0, 120.0), Color::rgba(255, 255, 255, 255));
        c.anim().end_appear();
        *out_y = c.window_draw_list().unwrap().vertices()[before as usize].pos.y;
        c.end();
    };
    run_frame(&mut t, &mut |c| draw(c, &mut first_y));
    run_frames(&mut t, 0);
    for _ in 0..30 {
        run_frame(&mut t, &mut |c| draw(c, &mut settled_y));
    }
    assert!(first_y > settled_y);
    assert!(nearf(settled_y, 100.0, 1.0));
    // Clock pauses.
    let (mut c1, mut c2) = (0.0f32, 0.0f32);
    for _ in 0..10 {
        run_frame(&mut t, &mut |c| c1 = c.anim().anim_clock(Id(21), true, 1.0, false));
    }
    for _ in 0..10 {
        run_frame(&mut t, &mut |c| c2 = c.anim().anim_clock(Id(21), false, 1.0, false));
    }
    assert!(c1 > 0.1 && c1 == c2);
    assert!(t.anim().get_anim_time() > 0.0);
}

// ---------------------------------------------------------------------------
// loading (1.x vangui_loading)
// ---------------------------------------------------------------------------

#[test]
fn loading_widgets_draw_and_track_state() {
    let mut t = test_ctx();
    let vtx_of = |t: &mut Context, body: &mut dyn FnMut(&mut Context)| -> u32 {
        let mut n = 0u32;
        run_frame(t, &mut |c| {
            let _ = c.begin("L");
            let before = c.window_draw_list().unwrap().vtx_count();
            body(c);
            n = c.window_draw_list().unwrap().vtx_count() - before;
            c.end();
        });
        n
    };
    run_frames(&mut t, 2);
    // Every spinner style paints something (after the appear fade starts).
    let styles = [
        SpinnerStyle::Arc,
        SpinnerStyle::Classic,
        SpinnerStyle::Comet,
        SpinnerStyle::Dots,
        SpinnerStyle::Bars,
        SpinnerStyle::Pulse,
        SpinnerStyle::Typing,
        SpinnerStyle::Orbit,
        SpinnerStyle::DualRing,
        SpinnerStyle::Ring,
    ];
    assert_eq!(styles.len(), SpinnerStyle::Count as usize);
    for s in styles {
        let p = SpinnerParams { style: s, ..SpinnerParams::default() };
        let mut n = 0u32;
        run_frame(&mut t, &mut |c| {
            let _ = c.begin("L");
            let w = DrawTarget::Window(c.current_window.unwrap());
            c.draw_spinner(w, Vec2::new(100.0, 100.0), &p);
            n = c.window_draw_list().unwrap().vtx_count();
            c.end();
        });
        assert!(n > 0);
    }
    let auto = COLOR_AUTO;
    for _ in 0..3 {
        vtx_of(&mut t, &mut |c| {
            c.spinner_with("##s", 0.0, 0.0, auto, 1.0);
            c.spinner_classic_with("##c", 0.0, 0.0, auto, 1.0);
            c.spinner_comet_with("##k", 0.0, 0.0, auto, 1.0);
            c.spinner_dots_with("##d", 0.0, 8, auto);
        });
    }
    assert!(vtx_of(&mut t, &mut |c| c.spinner_with("##s", 0.0, 0.0, auto, 1.0)) > 0);
    assert!(
        vtx_of(&mut t, &mut |c| {
            c.spinner_bars_with("##b", Vec2::new(40.0, 20.0), auto);
            c.typing_dots_with("##t", Vec2::ZERO, auto);
            c.spinner_pulse_with("##p", 0.0, auto);
            c.spinner_orbit_with("##o", 0.0, auto, auto);
            c.spinner_dual_ring_with("##dr", 0.0, 0.0, auto, auto);
        }) > 0
    );
    assert!(
        vtx_of(&mut t, &mut |c| {
            c.indeterminate_bar_with("##ib", Vec2::ZERO, auto);
            c.progress_ring_with("##pr", 0.5, 0.0, 0.0, auto);
            c.progress_bar_smooth_with("##ps", 0.4, Vec2::ZERO, Some("40%"), auto);
        }) > 0
    );
    assert!(
        vtx_of(&mut t, &mut |c| {
            c.progress_bar_buffered_with("##pb", 0.3, 0.6, Vec2::ZERO, auto);
            c.progress_segments_with("##sg", 2.5, 4, Vec2::ZERO, auto);
            c.countdown_ring_with("##cd", 75.0, 100.0, 0.0, 0.0, auto);
        }) > 0
    );
    assert!(
        vtx_of(&mut t, &mut |c| {
            c.skeleton();
            c.skeleton_text(3);
            c.skeleton_circle();
        }) > 0
    );
    // Progress ring with a centre label and gradient arc.
    let rp = ProgressRingParams { format: Some("%.0f%%".into()), color_end: Color::rgba(255, 0, 0, 255), ..ProgressRingParams::default() };
    assert!(vtx_of(&mut t, &mut |c| c.progress_ring_ex("##prf", 0.75, &rp)) > 0);
    // spinner_ex: hidden reserves space but returns false; busy returns true.
    let mut shown = true;
    let (mut y0, mut y1) = (0.0f32, 0.0f32);
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("L");
        y0 = c.get_cursor_screen_pos().y;
        shown = c.spinner_ex("##ex", false, &SpinnerParams::default());
        y1 = c.get_cursor_screen_pos().y;
        c.end();
    });
    assert!(!shown);
    assert!(y1 > y0);
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("L");
        shown = c.spinner_ex("##ex", true, &SpinnerParams::default());
        c.end();
    });
    assert!(shown);
    // busy_button: clicks only count while Idle; status animates to a tick.
    let mut clicked = false;
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("L");
        clicked = c.busy_button("Save", BusyState::Busy);
        c.end();
    });
    assert!(!clicked);
    for _ in 0..30 {
        run_frame(&mut t, &mut |c| {
            let _ = c.begin("L");
            let _ = c.busy_button("Save", BusyState::Success);
            c.spinner_status_with("##st", BusyState::Error, 0.0, auto);
            c.end();
        });
    }
    // Overlay stack stays balanced, including the RAII scope.
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("L");
        c.begin_loading_overlay("##ov", true);
        c.text("content");
        c.end_loading_overlay_with(Some("Loading##x"));
        {
            let mut scope = c.scoped_loading_overlay("##ov2", true, Some("Busy"));
            scope.text("more");
        }
        let _ = c.loading_overlay_with("##wov", true, Some("Please wait"));
        c.end();
    });
    // Splash: visible while shown, then fades out and reports false.
    let sp = SplashParams {
        title: Some("VanGUI".into()),
        subtitle: Some("2.0".into()),
        status: Some("Loading fonts".into()),
        progress: 0.5,
        draw_logo: Some(std::rc::Rc::new(|dl: &mut DrawList, mn: Vec2, mx: Vec2, _a: f32| {
            dl.add_rect_filled(mn, mx, Color::rgba(255, 0, 0, 255))
        })),
        ..SplashParams::default()
    };
    let mut vis = false;
    run_frame(&mut t, &mut |c| vis = c.splash_screen_with("##splash", true, &sp));
    assert!(vis);
    let mut n = 0;
    loop {
        run_frame(&mut t, &mut |c| vis = c.splash_screen_with("##splash", false, &sp));
        if !vis {
            break;
        }
        n += 1;
        if n >= 200 {
            break;
        }
    }
    assert!(!vis && n < 60);
    // Hostile inputs never crash or emit NaN geometry.
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("L");
        c.progress_ring_with("##nan", f32::NAN, 0.0, 0.0, auto);
        c.progress_segments_with("##neg", -5.0, -3, Vec2::ZERO, auto);
        c.countdown_ring_with("##cz", -1.0, 0.0, 0.0, 0.0, auto);
        c.progress_bar_smooth_with("##big", 1e30, Vec2::ZERO, None, auto);
        c.spinner_dots_with("##zero", 0.0, 0, auto);
        for v in c.window_draw_list().unwrap().vertices() {
            assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
        }
        c.end();
    });
    assert!(t.get_loading_style().overlay_dim > 0.0);
}

// ---------------------------------------------------------------------------
// notify (1.x vangui_notify) + 2.0 toast wrappers
// ---------------------------------------------------------------------------

#[test]
fn notify_ring_ids_limits_and_lifetime() {
    let mut t = test_ctx();
    run_frames(&mut t, 1);
    let a = t.notify_info("hello 1");
    let b = t.notify_success_for(100.0, "quick");
    assert_eq!(a, 1);
    assert_eq!(b, 2);
    assert!(t.is_notification_active(a));
    assert_eq!(t.get_notification_count(), 2);
    // A 100 ms toast is gone after its lifetime plus the fade-out.
    run_frames(&mut t, 40);
    assert!(!t.is_notification_active(b));
    assert_eq!(t.get_notification_count(), 1);
    // Progress + dismiss.
    t.set_notification_progress(a, 0.5);
    run_frames(&mut t, 2);
    t.dismiss_notification(a);
    assert!(!t.is_notification_active(a));
    run_frames(&mut t, 30);
    assert_eq!(t.get_notification_count(), 0);
    // Max live count: older ones start leaving.
    t.set_notifications_max_count(3);
    assert_eq!(t.get_notifications_max_count(), 3);
    let ids: Vec<_> = (0..5).map(|_| t.notify_warning("w")).collect();
    let live = ids.iter().filter(|&&id| t.is_notification_active(id)).count();
    assert_eq!(live, 3);
    assert!(!t.is_notification_active(ids[0]) && t.is_notification_active(ids[4]));
    // Flood: the ring never exceeds 64 entries.
    t.set_notifications_max_count(1000);
    assert_eq!(t.get_notifications_max_count(), 64);
    for i in 0..500 {
        let _ = t.notify_error(&format!("flood {i}"));
    }
    assert!(t.get_notification_count() <= 64);
    for p in [NotifyPos::TopLeft, NotifyPos::TopRight, NotifyPos::BottomLeft, NotifyPos::BottomRight] {
        t.set_notifications_pos(p);
        assert_eq!(t.get_notifications_pos(), p);
        run_frames(&mut t, 2);
    }
    // Rendering twice in a frame is a no-op the second time; windows exist.
    run_frame(&mut t, &mut |c| {
        c.render_notifications();
        c.render_notifications();
    });
    t.clear_notifications();
    assert_eq!(t.get_notification_count(), 0);
    // Toast wrappers feed the same ring (seconds -> ms); long messages truncate safely.
    let longmsg = "x".repeat(5000);
    t.toast_with(ToastType::Error, Some("Title"), Some(&longmsg), 1.0);
    t.toast_info("i");
    t.toast_success("s");
    t.toast_with(ToastType::Warning, None, None, 5.0); // C++ toast_warning(nullptr)
    assert_eq!(t.get_notification_count(), 4);
    run_frames(&mut t, 2);
    t.clear_toasts();
    assert_eq!(t.get_notification_count(), 0);
    assert!(!t.is_notification_active(NOTIFY_ID_INVALID));
    t.dismiss_notification(12345); // unknown id: ignored
}

#[test]
fn notify_state_is_per_context() {
    let mut c1 = Context::new();
    c1.set_display_size(Vec2::new(800.0, 600.0));
    let _ = c1.notify_info("one");
    let mut c2 = Context::new();
    c2.set_display_size(Vec2::new(800.0, 600.0));
    assert_eq!(c2.get_notification_count(), 0);
    assert_eq!(c2.notify_info("two"), 1);
    assert_eq!(c1.get_notification_count(), 1);
    drop(c2);
    drop(c1);
}

// ---------------------------------------------------------------------------
// feedback (1.x vangui_feedback)
// ---------------------------------------------------------------------------

#[test]
fn feedback_widgets() {
    let mut t = test_ctx();
    run_frames(&mut t, 1);
    // animated_value eases toward the target (C++ i_dummy_zero(): +2.5 a call).
    let mut dummy = 0.0f32;
    for _ in 0..40 {
        run_frame(&mut t, &mut |c| {
            let _ = c.begin("F");
            dummy += 2.5;
            c.animated_value("##v", dummy);
            c.end();
        });
    }
    // ripple / elevated buttons return clicks like a button.
    let mut bpos = Vec2::ZERO;
    let mut buttons = |c: &mut Context| {
        let _ = c.begin("F");
        let _ = c.ripple_button("Ripple");
        let _ = c.elevated_button("Lift");
        c.end();
    };
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("F");
        let _ = c.ripple_button("Ripple");
        bpos = (c.get_item_rect_min() + c.get_item_rect_max()) * 0.5;
        let _ = c.elevated_button("Lift");
        c.end();
    });
    t.add_mouse_pos_event(bpos.x, bpos.y);
    run_frame(&mut t, &mut buttons);
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut buttons);
    t.add_mouse_button_event(MouseButton::Left, false);
    let mut clicked = false;
    let mut vtx = 0u32;
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("F");
        let before = c.window_draw_list().unwrap().vtx_count();
        clicked = c.ripple_button("Ripple");
        vtx = c.window_draw_list().unwrap().vtx_count() - before;
        let _ = c.elevated_button("Lift");
        c.end();
    });
    assert!(clicked);
    assert!(vtx > 8); // button + ripple circle
    // reorderable_list: drag the first row to the bottom.
    let labels = ["alpha", "beta", "gamma"];
    let mut order = [0i32, 1, 2];
    let mut origin = Vec2::ZERO;
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("F");
        origin = c.get_cursor_screen_pos();
        let _ = c.reorderable_list("##ro", &labels, &mut order);
        c.end();
    });
    let list = |c: &mut Context, order: &mut [i32; 3]| -> bool {
        let _ = c.begin("F");
        let r = c.reorderable_list("##ro", &labels, order);
        c.end();
        r
    };
    t.add_mouse_pos_event(origin.x + 10.0, origin.y + 5.0);
    run_frame(&mut t, &mut |c| {
        list(c, &mut order);
    });
    t.add_mouse_button_event(MouseButton::Left, true);
    run_frame(&mut t, &mut |c| {
        list(c, &mut order);
    });
    let mut changed = false;
    for i in 1..=8 {
        t.add_mouse_pos_event(origin.x + 10.0, origin.y + 5.0 + i as f32 * 20.0);
        run_frame(&mut t, &mut |c| changed |= list(c, &mut order));
    }
    t.add_mouse_button_event(MouseButton::Left, false);
    run_frame(&mut t, &mut |c| {
        list(c, &mut order);
    });
    assert!(changed);
    assert_eq!(order[2], 0);
    assert!(order[0] == 1 && order[1] == 2);
    // Corrupt permutations and empty lists are rejected without touching memory.
    let mut bad = [0i32, 7, 1];
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("F");
        assert!(!c.reorderable_list("##bad", &labels, &mut bad));
        assert!(!c.reorderable_list("##e", &labels[..0], &mut order[..0]));
        c.end();
    });
}

// ---------------------------------------------------------------------------
// banners (1.x Banner / Snackbar)
// ---------------------------------------------------------------------------

#[test]
fn banners_inline_and_snackbars() {
    let mut t = test_ctx();
    run_frames(&mut t, 1);
    let mut open = true;
    let mut h = 0.0f32;
    run_frame(&mut t, &mut |c| {
        let _ = c.begin("B");
        let y0 = c.get_cursor_screen_pos().y;
        for ty in [BannerType::Info, BannerType::Success, BannerType::Warning, BannerType::Error] {
            let _ = c.banner_with_action("##b", ty, Some("Something happened"), Some("Undo"), Some(&mut open));
        }
        h = c.get_cursor_screen_pos().y - y0;
        c.end();
    });
    assert!(h > 4.0 * t.get_frame_height());
    assert!(open);
    let a = t.snackbar_with("Saved", Some("Undo"), 0.1);
    let b = t.snackbar("Copied");
    assert!(a == 1 && b == 2);
    assert_eq!(t.snackbar_count(), 2);
    run_frames(&mut t, 40);
    assert_eq!(t.snackbar_count(), 1); // the 0.1 s one is gone
    t.dismiss_snackbar(b);
    run_frames(&mut t, 30);
    assert_eq!(t.snackbar_count(), 0);
    for _ in 0..20 {
        let _ = t.snackbar("flood");
    }
    assert_eq!(t.snackbar_count(), 6);
    run_frame(&mut t, &mut |c| {
        assert_eq!(c.render_snackbars(), -1);
        assert_eq!(c.render_snackbars(), -1);
    });
}
