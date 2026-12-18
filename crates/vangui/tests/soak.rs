//! Port of `tests/test_soak.vg`: memory growth, leaks, frame cost, API misuse.
//!
//! Every allocation in this test process goes through the counting global
//! allocator below, so the numbers are the library's real heap use.
//!
//! 1. steady state — 3,000 frames of the demo, the tool windows, tables,
//!    popups, toasts and animated widgets under scripted mouse and keyboard
//!    input: live heap must stop growing.
//! 2. leaks — contexts created, used and dropped repeatedly: the live heap
//!    returns to where it started.
//! 3. changing ids — widgets whose ids change every frame: per-id state is
//!    collected, not kept forever.
//! 4. frame cost — average time and allocations per frame are printed and
//!    held under a generous ceiling (optimised builds).
//! 5. API misuse — unbalanced begin/end and push/pop, NaN and huge sizes,
//!    calls outside a frame: no crash, and the next frame still works.
//!    As in C++, debug builds assert on that misuse on purpose (to show the
//!    mistake where it is made), so this part runs only without
//!    `debug_assertions`: `cargo test --release -p vangui --test soak`.
//!
//! C++ → Rust: one `#[test]` runs the C++ `main()` in order (the allocator
//! counters are process-wide). Null-pointer arguments cannot be written in
//! Rust (the types rule them out); their places take the nearest hostile
//! values the types allow (empty slices, out-of-range indices). `&str` is
//! always UTF-8, so the C++ invalid-UTF-8 string arrives as its lossy decoding.
//! C++ `set_current_context` has no counterpart: contexts are separate values.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Instant;

use vangui::app::notify::ToastType;
use vangui::{
    ChildFlags, Color, Cond, Context, InputTextFlags, Key, MouseButton, SliderFlags, StyleColor, TextureId, TreeNodeFlags, Vec2, WindowFlags,
};
use vangui::tables::TableFlags;
use vangui::software::SoftwareRenderer;

// ---------------------------------------------------------------------------
// Counting allocator (whole process)
// ---------------------------------------------------------------------------

static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);
static LIVE_BLOCKS: AtomicI64 = AtomicI64::new(0);
static TOTAL_ALLOCS: AtomicI64 = AtomicI64::new(0);

struct Counting;

// SAFETY: forwards to the system allocator unchanged; only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout, forwarded.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as i64, Ordering::Relaxed);
            LIVE_BLOCKS.fetch_add(1, Ordering::Relaxed);
            TOTAL_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as above.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as i64, Ordering::Relaxed);
            LIVE_BLOCKS.fetch_add(1, Ordering::Relaxed);
            TOTAL_ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: a block this allocator returned, with its layout.
        unsafe { System.dealloc(ptr, layout) };
        LIVE_BYTES.fetch_sub(layout.size() as i64, Ordering::Relaxed);
        LIVE_BLOCKS.fetch_sub(1, Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as above.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            LIVE_BYTES.fetch_add(new_size as i64 - layout.size() as i64, Ordering::Relaxed);
            TOTAL_ALLOCS.fetch_add(1, Ordering::Relaxed); // C++: a new block
        }
        p
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn live_bytes() -> i64 { LIVE_BYTES.load(Ordering::Relaxed) }

/// `CHECK(cond)`: records the failure and goes on.
macro_rules! check {
    ($f:expr, $cond:expr) => {{
        let ok: bool = $cond;
        if !ok {
            let msg = format!("FAIL {}:{}: {}", file!(), line!(), stringify!($cond));
            println!("{msg}");
            $f.push(msg);
        }
    }};
}

struct AppState {
    demo: bool,
    metrics: bool,
    log: bool,
    ids: bool,
    hud: bool,
    check: bool,
    slider: f32,
    combo: i32,
    counter: i32,
    color: [f32; 4],
    text: String,
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            demo: true,
            metrics: true,
            log: true,
            ids: true,
            hud: true,
            check: false,
            slider: 0.3,
            combo: 0,
            counter: 0,
            color: [0.2, 0.5, 0.8, 1.0],
            text: "soak".into(),
        }
    }
}

/// A deliberately busy frame touching most subsystems.
fn busy_frame(c: &mut Context, s: &mut AppState, frame: i32) {
    c.show_demo_window_with(Some(&mut s.demo));
    c.show_metrics_window_with(Some(&mut s.metrics));
    c.show_debug_log_window_with(Some(&mut s.log));
    c.show_id_stack_tool_window_with(Some(&mut s.ids));
    c.perf_hud_with(Some(&mut s.hud));

    c.set_next_window_pos(Vec2::new(620.0, 20.0), Cond::FirstUseEver);
    c.set_next_window_size_with(Vec2::new(420.0, 520.0), Cond::FirstUseEver);
    if c.begin("Soak") {
        c.text(format!("frame {frame}"));
        let _ = c.checkbox("Check", &mut s.check);
        let _ = c.slider_float("Slider", &mut s.slider, 0.0, 1.0);
        let _ = c.input_text("Text", &mut s.text);
        let _ = c.color_edit4("Color", &mut s.color);
        let _ = c.combo("Combo", &mut s.combo, &["One", "Two", "Three", "Four"]);
        if c.button("Count") {
            s.counter += 1;
        }
        c.same_line();
        if c.button("Toast") {
            c.toast_with(ToastType::Info, Some("Soak"), Some("A toast from the soak test"), 0.5);
        }
        if c.collapsing_header_with("Tree", TreeNodeFlags::DEFAULT_OPEN) {
            for i in 0..4 {
                if c.tree_node(&format!("Node {i}")) {
                    c.text(format!("leaf {i}"));
                    c.tree_pop();
                }
            }
        }
        if c.begin_tab_bar("tabs") {
            if c.begin_tab_item("Table") {
                if c.begin_table_with("t", 3, TableFlags::BORDERS | TableFlags::ROW_BG | TableFlags::RESIZABLE | TableFlags::SORTABLE, Vec2::ZERO, 0.0) {
                    for name in ["A", "B", "C"] {
                        c.table_setup_column(name);
                    }
                    c.table_headers_row();
                    for r in 0..20 {
                        c.table_next_row();
                        for col in 0..3 {
                            let _ = c.table_next_column();
                            c.text(format!("{r},{}", col + frame % 7));
                        }
                    }
                    c.end_table();
                }
                c.end_tab_item();
            }
            if c.begin_tab_item("Plot") {
                let values: Vec<f32> = (0..64).map(|i| ((i + frame) as f32 * 0.1).sin()).collect();
                c.plot_lines("sin", &values);
                c.progress_bar((frame % 100) as f32 / 100.0);
                c.spinner("spin");
                c.end_tab_item();
            }
            c.end_tab_bar();
        }
        if frame % 120 == 10 {
            c.open_popup("pop");
        }
        if c.begin_popup("pop") {
            c.text("popup");
            if frame % 120 == 60 {
                c.close_current_popup();
            }
            c.end_popup();
        }
        if c.is_item_hovered() {
            c.set_tooltip(format!("tooltip {frame}"));
        }
    }
    c.end();
}

/// Scripted input: the mouse sweeps the screen, clicks now and then, scrolls,
/// and a few keys are pressed.
fn scripted_input(c: &mut Context, frame: i32) {
    let t = frame as f32 * 0.021;
    c.add_mouse_pos_event(640.0 + 560.0 * t.sin(), 380.0 + 330.0 * (t * 1.7).sin());
    if frame % 37 == 0 {
        c.add_mouse_button_event(MouseButton::Left, true);
    }
    if frame % 37 == 3 {
        c.add_mouse_button_event(MouseButton::Left, false);
    }
    if frame % 53 == 0 {
        c.add_mouse_wheel_event(0.0, if frame % 106 == 0 { 1.0 } else { -1.0 });
    }
    if frame % 71 == 0 {
        c.add_key_event(Key::Tab, true);
    }
    if frame % 71 == 1 {
        c.add_key_event(Key::Tab, false);
    }
    if frame % 97 == 0 {
        c.add_input_character(u32::from(b'a') + (frame % 26) as u32);
    }
}

fn frame_of(c: &mut Context, s: &mut AppState, f: i32) {
    c.new_frame();
    busy_frame(c, s, f);
    c.render();
}

fn test_steady_state_and_cost(failures: &mut Vec<String>) {
    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(1280.0, 760.0));
    ctx.set_fixed_delta_time(1.0 / 60.0);
    let mut renderer = SoftwareRenderer::new();
    let _ = renderer.init();
    renderer.resize(1280, 760);
    renderer.upload_font_atlas(ctx.font_atlas_mut());

    let mut state = AppState::default();
    const WARMUP: i32 = 600;
    const FRAMES: i32 = 3000;
    let (mut after_warmup, mut allocs_after_warmup, mut peak) = (0i64, 0i64, 0i64);
    let mut t0 = Instant::now();
    for f in 0..FRAMES {
        if f == WARMUP {
            after_warmup = live_bytes();
            allocs_after_warmup = TOTAL_ALLOCS.load(Ordering::Relaxed);
            t0 = Instant::now();
        }
        scripted_input(&mut ctx, f);
        frame_of(&mut ctx, &mut state, f);
        if f % 500 == 0 {
            // the renderer path too, now and then
            renderer.new_frame();
            renderer.render_draw_data(&ctx.draw_data());
        }
        if f >= WARMUP {
            peak = peak.max(live_bytes());
        }
    }
    let elapsed = t0.elapsed();
    let end_bytes = live_bytes();
    let measured = f64::from(FRAMES - WARMUP);
    let ms_per_frame = elapsed.as_secs_f64() * 1000.0 / measured;
    let allocs_per_frame = (TOTAL_ALLOCS.load(Ordering::Relaxed) - allocs_after_warmup) as f64 / measured;
    let vtx: usize = ctx.draw_data().draw_lists.iter().map(|l| l.vertices().len()).sum();
    println!("steady state: {:.1} KiB live after warm-up, {:.1} KiB at the end, peak {:.1} KiB ({:+.1} KiB over {} frames)",
             after_warmup as f64 / 1024.0, end_bytes as f64 / 1024.0, peak as f64 / 1024.0, (end_bytes - after_warmup) as f64 / 1024.0,
             FRAMES - WARMUP);
    println!("frame cost:   {ms_per_frame:.3} ms CPU per frame (UI build + draw lists, {vtx} vertices), {allocs_per_frame:.1} heap allocations per frame");
    // Growth: allow slack for hash-map rehashes and the debug log filling up,
    // but nothing proportional to the frame count (2,400 frames measured).
    check!(failures, end_bytes - after_warmup < 256 * 1024);
    check!(failures, peak - after_warmup < 2 * 1024 * 1024);
    if !cfg!(debug_assertions) {
        check!(failures, ms_per_frame < 8.0); // generous: half of a 60 Hz frame on a slow CI core
    }
    check!(failures, state.counter >= 0);
    renderer.shutdown();
}

fn test_context_lifecycle_leaks(failures: &mut Vec<String>) {
    // First round populates lazily created process-wide tables (if any).
    for _ in 0..2 {
        let mut ctx = Context::new();
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        let mut s = AppState::default();
        for f in 0..5 {
            frame_of(&mut ctx, &mut s, f);
        }
    }
    let before = live_bytes();
    let blocks_before = LIVE_BLOCKS.load(Ordering::Relaxed);
    for _ in 0..40 {
        let mut ctx = Context::new();
        ctx.set_display_size(Vec2::new(800.0, 600.0));
        ctx.set_fixed_delta_time(1.0 / 60.0);
        let mut s = AppState::default();
        for f in 0..30 {
            scripted_input(&mut ctx, f * 13);
            frame_of(&mut ctx, &mut s, f);
        }
    } // C++ ends half of them with destroy_context(): Rust has one way, the drop
    let after = live_bytes();
    let blocks = LIVE_BLOCKS.load(Ordering::Relaxed) - blocks_before;

    // Two contexts alive at once, used alternately, dropped in creation order.
    {
        let mut a = Context::new();
        a.set_display_size(Vec2::new(400.0, 300.0));
        let mut b = Context::new();
        b.set_display_size(Vec2::new(500.0, 300.0));
        let (mut sa, mut sb) = (AppState::default(), AppState::default());
        for f in 0..20 {
            frame_of(&mut a, &mut sa, f);
            frame_of(&mut b, &mut sb, f);
        }
        check!(failures, a.display_size().x == 400.0);
        drop(a);
        check!(failures, b.display_size().x == 500.0);
    }
    let after_both = live_bytes();
    // Printed only now: under `cargo test` the output is captured into a heap
    // buffer, which the counting allocator would see as growth.
    println!("leaks:        40 contexts created and destroyed: {:+} bytes, {:+} blocks", after - before, blocks);
    check!(failures, after - before <= 0);
    check!(failures, blocks <= 0);
    check!(failures, after_both - before <= 0);
}

fn test_changing_ids_are_collected(failures: &mut Vec<String>) {
    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(800.0, 600.0));
    ctx.set_fixed_delta_time(1.0 / 60.0);
    let frame = |c: &mut Context, f: i32| {
        c.new_frame();
        if c.begin("Churn") {
            for i in 0..8 {
                let label = format!("item {i}##{}", f * 8 + i); // a new id every frame
                let (mut b, mut v, mut s) = (false, 0.5f32, String::from("x"));
                let _ = c.checkbox(&label, &mut b);
                let _ = c.slider_float(&label, &mut v, 0.0, 1.0);
                let _ = c.input_text(&label, &mut s);
                if c.tree_node(&label) {
                    c.tree_pop();
                }
                let _ = c.collapsing_header(&label);
            }
            if c.begin_table(&format!("table{f}"), 2) {
                c.table_next_row();
                let _ = c.table_next_column();
                c.text("a");
                c.end_table();
            }
            if c.begin_tab_bar(&format!("tabs{f}")) {
                if c.begin_tab_item("T") {
                    c.end_tab_item();
                }
                c.end_tab_bar();
            }
        }
        c.end();
        if c.begin(&format!("Window {f}")) {
            // and windows that never come back
            c.text("transient");
        }
        c.end();
        c.render();
    };
    // Stale state is collected after up to 3,600 frames (a minute at 60 Hz),
    // so the plateau is only visible after more frames than that (and hash
    // tables stop rehashing a little later still).
    for f in 0..16000 {
        frame(&mut ctx, f);
    }
    let mid = live_bytes();
    for f in 16000..26000 {
        frame(&mut ctx, f);
    }
    let end_bytes = live_bytes();
    println!("changing ids: {:.1} KiB after 16,000 frames, {:.1} KiB after 26,000 ({:+.1} KiB)", mid as f64 / 1024.0,
             end_bytes as f64 / 1024.0, (end_bytes - mid) as f64 / 1024.0);
    check!(failures, end_bytes - mid < 512 * 1024);
}

#[cfg_attr(debug_assertions, allow(dead_code))]
fn test_api_misuse_is_survivable(failures: &mut Vec<String>) {
    let mut c = Context::new();
    c.set_display_size(Vec2::new(800.0, 600.0));
    c.set_fixed_delta_time(1.0 / 60.0);
    let (nan, inf) = (f32::NAN, f32::INFINITY);
    let white = Color::rgba(255, 255, 255, 255);

    // Calls outside a frame.
    c.render();
    c.end_frame();
    let _ = c.draw_data();

    for _ in 0..3 {
        c.new_frame();
        // Unbalanced begin / push.
        let _ = c.begin("Never ended");
        let _ = c.begin_child_with("child never ended", Vec2::new(100.0, 100.0), ChildFlags::NONE, WindowFlags::NONE);
        c.push_id("unpopped");
        c.push_style_color(StyleColor::Text, Color::rgba(255, 0, 0, 255));
        c.push_item_width(123.0);
        c.begin_group();
        c.begin_disabled();
        let _ = c.tree_node("unpopped tree");
        let _ = c.begin_tab_bar("unended tabs");
        let _ = c.begin_table("unended table", 3);
        // Extra pops / ends.
        c.end_frame();
        c.new_frame();
        c.end();
        c.end_child();
        c.pop_id();
        c.pop_style_color();
        c.pop_item_width();
        c.end_group();
        c.end_disabled();
        c.tree_pop();
        c.end_tab_bar();
        c.end_tab_item();
        c.end_table();
        c.end_popup();
        c.end_menu();
        c.end_menu_bar();
        c.end_combo();
        c.end_list_box();
        c.end_tooltip();
        // Hostile arguments (C++ null pointers: the nearest values Rust's types allow).
        if c.begin("Hostile") {
            let mut current = 99;
            let _ = c.combo_with("empty items", &mut current, &[], 5);
            let mut current = -3;
            let _ = c.combo_with("bad index", &mut current, &["a"], -3);
            let _ = c.radio_button("radio", false);
            let mut v = nan;
            let _ = c.slider_float("nan value", &mut v, 0.0, 1.0);
            let _ = c.slider_float("nan range", &mut v, nan, inf);
            let _ = c.slider_float("inverted", &mut v, 1.0, -1.0);
            let _ = c.drag_float_with("inf speed", &mut v, inf, -inf, inf, "%.3f", SliderFlags::NONE);
            let mut i = i32::MIN;
            let _ = c.slider_int("min int", &mut i, i32::MIN, i32::MAX);
            let _ = c.input_int_with("min int", &mut i, i32::MAX, i32::MIN, InputTextFlags::NONE);
            let mut fv = inf;
            let _ = c.input_float_with("inf", &mut fv, nan, inf, "%.3f", InputTextFlags::NONE);
            let mut col = [nan, inf, -inf, 2.0];
            let _ = c.color_edit4("hostile colour", &mut col);
            let mut w = 0.5f32;
            let _ = c.slider_float_with("format injection", &mut w, 0.0, 1.0, "%s%s%s%n%1000000d", SliderFlags::NONE);
            c.text_unformatted("");
            let _ = c.button_with("", Vec2::new(nan, inf));
            let _ = c.button_with("huge", Vec2::new(1e30, 1e30));
            let _ = c.button_with("negative", Vec2::new(-1e30, -1e30));
            c.dummy(Vec2::new(nan, nan));
            c.same_line_with(nan, inf);
            c.indent_with(inf);
            c.unindent_with(inf);
            c.set_cursor_pos(Vec2::new(nan, inf));
            c.set_cursor_pos(Vec2::new(10.0, 10.0));
            c.progress_bar(nan);
            c.progress_bar_with(-inf, Vec2::new(inf, nan), "");
            c.plot_lines("empty plot", &[]);
            c.plot_lines_with("negative offset", &[1.0], -5, "", f32::MAX, f32::MAX, Vec2::ZERO);
            c.image_with(TextureId(0xFFFF_FFFF), Vec2::new(nan, 50.0), Vec2::ZERO, Vec2::new(1.0, 1.0), white);
            let _ = c.begin_table("zero columns", 0);
            let _ = c.begin_table("too many columns", 100000);
            c.columns_with(-4, None, true);
            c.columns();
            c.set_scroll_y(nan);
            c.set_scroll_here_y_with(inf);
            let mut big = "x".repeat(200_000);
            c.text_unformatted(&big);
            let _ = c.input_text("big", &mut big);
            // The C++ string "\xFF\xFE\xC0\xAF\xED\xA0\x80 trailing \xF4", as UTF-8 can hold it.
            let bad_utf8 = String::from_utf8_lossy(b"\xFF\xFE\xC0\xAF\xED\xA0\x80 trailing \xF4").into_owned();
            c.text_unformatted(&bad_utf8);
            let _ = c.button(&bad_utf8);
            c.window_text(Vec2::new(nan, nan), white, &bad_utf8, 0.0);
            if let Some(dl) = c.window_draw_list() {
                dl.add_line_with(Vec2::new(nan, 0.0), Vec2::new(inf, 10.0), white, nan);
                dl.add_rect_filled_with(Vec2::new(-inf, -inf), Vec2::new(inf, inf), white, 1e30, vangui::DrawFlags::NONE);
                dl.add_circle_filled_with(Vec2::new(100.0, 100.0), -5.0, white, 1_000_000);
                dl.add_circle_with(Vec2::new(100.0, 100.0), 1e20, white, -3, 1.0);
                dl.push_clip_rect_with(vangui::Rect { min: Vec2::new(inf, inf), max: Vec2::new(-inf, -inf) }, false);
                dl.pop_clip_rect();
                dl.pop_clip_rect(); // one too many
            }
        }
        c.end();
        c.set_next_window_pos(Vec2::new(nan, inf), Cond::Always);
        c.set_next_window_size(Vec2::new(-1e30, nan));
        let _ = c.begin("Bad geometry");
        c.end();
        c.set_display_size(Vec2::new(nan, -5.0));
        c.set_display_size(Vec2::new(0.0, 0.0));
        c.set_framebuffer_scale(Vec2::new(nan, 0.0));
        c.add_mouse_pos_event(nan, inf);
        c.add_mouse_wheel_event(inf, nan);
        c.add_input_character(0xFFFF_FFFF);
        c.add_input_character(0xD800);
        // C++ also feeds Key 60000 / MouseButton 200: Rust enums cannot hold them.
        c.render();
        c.set_display_size(Vec2::new(800.0, 600.0));
        c.set_framebuffer_scale(Vec2::new(1.0, 1.0));
    }

    // Everything above must leave a context that still produces a sane frame.
    let mut clicked = false;
    c.add_mouse_pos_event(60.0, 60.0);
    for f in 0..6 {
        if f == 2 {
            c.add_mouse_button_event(MouseButton::Left, true);
        }
        if f == 3 {
            c.add_mouse_button_event(MouseButton::Left, false);
        }
        c.new_frame();
        c.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 120.0));
        if c.begin_with("Recovered", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE) && c.button_with("OK", Vec2::new(160.0, 60.0)) {
            clicked = true;
        }
        c.end();
        c.render();
    }
    check!(failures, clicked);
    let dd = c.draw_data();
    check!(failures, !dd.draw_lists.is_empty());
    for l in &dd.draw_lists {
        let finite = l.vertices().iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite());
        check!(failures, finite); // no non-finite vertex reaches the renderer
        let n = l.vertices().len();
        let in_range = l.indices().iter().all(|&i| (i as usize) < n);
        check!(failures, in_range); // no index out of range
    }
    println!("api misuse:   survived, the next frame renders and takes input");
}

#[test]
fn soak() {
    let mut failures: Vec<String> = Vec::new();
    let start = live_bytes();
    test_steady_state_and_cost(&mut failures);
    test_context_lifecycle_leaks(&mut failures);
    test_changing_ids_are_collected(&mut failures);
    if cfg!(debug_assertions) {
        // Debug builds assert on unbalanced begin/end and push/pop on purpose, to
        // show the mistake where it is made; the repair path is a release feature.
        println!("api misuse:   not run (debug build: misuse asserts instead of being repaired; run with --release)");
    } else {
        test_api_misuse_is_survivable(&mut failures);
    }
    let leaked = live_bytes() - start;
    println!("process:      {leaked:+} bytes live at exit relative to start");
    check!(failures, leaked <= 64 * 1024); // process-wide lazily created tables (and captured output) only
    println!("{}", if failures.is_empty() { "soak test passed" } else { "soak test FAILED" });
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
}
