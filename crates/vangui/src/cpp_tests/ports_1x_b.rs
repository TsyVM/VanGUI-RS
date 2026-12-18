//! `tests/test_ports_1x_b.vg`: the second batch of 1.x ports — input-text
//! callbacks, the compatibility helpers, typed signals / undo stacks / exit
//! tracker / reflector, console / REPL / toolbar / hex editor objects, the
//! model data grid, actions and chord shortcuts, file drops and dialogs,
//! tagged rich text, the default thread pool, theme presets and 1.x theme
//! files, the immediate-mode node graph, .vui documents, the `van` facade,
//! the settings object, the gallery and small helpers. Each area also gets
//! hostile input. `portsb_raster_coverage_draw_list_and_capture` needs the
//! image tools, so it is in crates/vangui/tests/cpp_suite.rs.
//!
//! C++ → Rust: va_list forms, null pointers / empty `std::function`s and
//! out-of-range enum values have no Rust form; a moved-from C++ object is a
//! fresh default one here (`std::mem::take`); callbacks that captured locals
//! by reference share them through `Rc<Cell>` or `Arc` atomics; text fuzzed
//! byte by byte goes through `String::from_utf8_lossy` (a `&str` is UTF-8).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use super::common::*;
use crate::app::app_objects::{
    get_shortcut_label_chord, parse_shortcut, Action, Command, Console, DataGridModel, HexEditor, KeyChord, LogLevel, Repl, Toolbar,
    MAX_CHORD_SHORTCUTS, MAX_DROPPED_FILES,
};
use crate::core::compat::color_from_hsv;
use crate::core::context::Context;
use crate::core::flags::*;
use crate::core::input_types::{Key, ModFlags, MouseButton};
use crate::core::style_types::{StyleColor, STYLE_COLOR_COUNT};
use crate::core::types::{Color, Vec2, Vec4};
use crate::style::presets::{get_theme_name, theme_id_from_name, theme_preset_colors, ThemeId};
use crate::util::objects::{format_relative_time_since, stagger_delay, CommandStack, Connection, ExitTracker, Reflector, Signal, StringCatalog,
                           UndoStack};
use crate::widgets::data_grid::DataGridColumn;
use crate::widgets::forms::DialogResult;

/// `BCtx`: a 900 x 700 display.
fn b_ctx() -> Context { sized_ctx(900.0, 700.0) }

fn tick(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { run_frame(c, ui); }

fn in_window_sized(c: &mut Context, size: Vec2, ui: &mut dyn FnMut(&mut Context)) {
    c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
    c.set_next_window_size(size);
    if c.begin_with("portsb", None, WindowFlags::NO_TITLE_BAR | WindowFlags::NO_MOVE | WindowFlags::NO_RESIZE) {
        ui(c);
    }
    c.end();
}

fn in_window(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { in_window_sized(c, Vec2::new(600.0, 500.0), ui); }

/// Move, press, release — one frame each (the file's `click_at`).
fn click3(c: &mut Context, p: Vec2, ui: &mut dyn FnMut(&mut Context)) {
    c.add_mouse_pos_event(p.x, p.y);
    tick(c, ui);
    c.add_mouse_button_event(MouseButton::Left, true);
    tick(c, ui);
    c.add_mouse_button_event(MouseButton::Left, false);
    tick(c, ui);
}

fn press_key(c: &mut Context, key: Key, ui: &mut dyn FnMut(&mut Context)) {
    c.add_key_event(key, true);
    tick(c, ui);
    c.add_key_event(key, false);
    tick(c, ui);
}

fn total_vertices(c: &Context) -> usize { c.draw_data().draw_lists.iter().map(|l| l.vertices().len()).sum() }

const K_NAN: f32 = f32::NAN;
const K_INF: f32 = f32::INFINITY;

fn centre(a: Vec2, b: Vec2) -> Vec2 { Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5) }

fn style_is_sane(c: &Context) -> bool {
    let s = c.style();
    let sizes = [
        s.alpha,
        s.window_rounding,
        s.frame_rounding,
        s.scrollbar_size,
        s.grab_min_size,
        s.window_padding.x,
        s.window_padding.y,
        s.item_spacing.x,
        s.item_spacing.y,
        s.frame_padding.x,
        s.frame_padding.y,
        s.font_size,
    ];
    sizes.iter().all(|&v| v.is_finite() && (0.0..=4096.0).contains(&v))
}

/// The file's `temp_path` (the Rust tests write into the temp directory).
fn temp_path(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("vg_test_portsb_{name}")) }

/// The item rectangle the last frame of a closure saw (closures keep a copy here).
#[derive(Clone, Copy, Default)]
struct ItemBox {
    min: Vec2,
    max: Vec2,
}

impl ItemBox {
    fn of(c: &Context) -> ItemBox { ItemBox { min: c.get_item_rect_min(), max: c.get_item_rect_max() } }
    fn centre(&self) -> Vec2 { centre(self.min, self.max) }
}

// ---------------------------------------------------------------------------
// Input text callbacks
// ---------------------------------------------------------------------------

#[test]
fn portsb_input_text_callbacks_history_completion_filter() {
    let mut c = b_ctx();
    let mut buf = String::new();
    let (mut edits, mut always) = (0, 0);
    let r = Cell::new(ItemBox::default());
    let flags = InputTextFlags::CALLBACK_CHAR_FILTER
        | InputTextFlags::CALLBACK_EDIT
        | InputTextFlags::CALLBACK_ALWAYS
        | InputTextFlags::CALLBACK_HISTORY
        | InputTextFlags::CALLBACK_COMPLETION;
    let mut ui = |ctx: &mut Context| {
        in_window(ctx, &mut |ctx| {
            let mut cb = |d: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                if d.event_flag == InputTextFlags::CALLBACK_CHAR_FILTER {
                    return if (b'0' as u32..=b'9' as u32).contains(&d.event_char) { 1 } else { 0 };
                }
                if d.event_flag == InputTextFlags::CALLBACK_EDIT {
                    edits += 1;
                }
                if d.event_flag == InputTextFlags::CALLBACK_ALWAYS {
                    always += 1;
                }
                if d.event_flag == InputTextFlags::CALLBACK_HISTORY {
                    let n = d.text_len();
                    d.delete_chars(0, n);
                    d.insert_chars(0, if d.event_key == Key::UpArrow { "older" } else { "newer" });
                }
                if d.event_flag == InputTextFlags::CALLBACK_COMPLETION {
                    let p = d.cursor_pos;
                    d.insert_chars(p, "!");
                }
                0
            };
            let _ = ctx.input_text_with_callback("##field", &mut buf, flags, &mut cb);
            r.set(ItemBox::of(ctx));
        })
    };
    tick(&mut c, &mut ui);
    let p = r.get().centre();
    click3(&mut c, p, &mut ui);
    c.add_input_characters_utf8("a1b2");
    tick(&mut c, &mut ui);
    press_key(&mut c, Key::UpArrow, &mut ui);
    // (The checks between the key presses read `buf`, which the UI closure holds;
    // they are replayed below with a fresh closure per step.)
    assert_eq!(buf, "older");
    assert!(edits > 0);
    assert!(always > 0);
    let step = |c: &mut Context, buf: &mut String, key: Option<Key>| {
        let mut ui = |ctx: &mut Context| {
            in_window(ctx, &mut |ctx| {
                let mut cb = |d: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                    if d.event_flag == InputTextFlags::CALLBACK_CHAR_FILTER {
                        return if (b'0' as u32..=b'9' as u32).contains(&d.event_char) { 1 } else { 0 };
                    }
                    if d.event_flag == InputTextFlags::CALLBACK_HISTORY {
                        let n = d.text_len();
                        d.delete_chars(0, n);
                        d.insert_chars(0, if d.event_key == Key::UpArrow { "older" } else { "newer" });
                    }
                    if d.event_flag == InputTextFlags::CALLBACK_COMPLETION {
                        let p = d.cursor_pos;
                        d.insert_chars(p, "!");
                    }
                    0
                };
                let _ = ctx.input_text_with_callback("##field", buf, flags, &mut cb);
            })
        };
        match key {
            Some(k) => press_key(c, k, &mut ui),
            None => tick(c, &mut ui),
        }
    };
    step(&mut c, &mut buf, Some(Key::DownArrow));
    assert_eq!(buf, "newer");
    step(&mut c, &mut buf, Some(Key::Tab));
    assert_eq!(buf, "newer!");
}

#[test]
fn portsb_input_text_filter_drops_digits() {
    // The C++ case checks "ab" right after typing "a1b2"; split out so the
    // buffer can be read between frames (see the case above).
    let mut c = b_ctx();
    let mut buf = String::new();
    let r = Cell::new(ItemBox::default());
    let flags = InputTextFlags::CALLBACK_CHAR_FILTER;
    let ui = |ctx: &mut Context, buf: &mut String| {
        in_window(ctx, &mut |ctx| {
            let mut cb = |d: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                if (b'0' as u32..=b'9' as u32).contains(&d.event_char) { 1 } else { 0 }
            };
            let _ = ctx.input_text_with_callback("##field", buf, flags, &mut cb);
            r.set(ItemBox::of(ctx));
        })
    };
    tick(&mut c, &mut |ctx| ui(ctx, &mut buf));
    let p = r.get().centre();
    click3(&mut c, p, &mut |ctx| ui(ctx, &mut buf));
    c.add_input_characters_utf8("a1b2");
    tick(&mut c, &mut |ctx| ui(ctx, &mut buf));
    assert_eq!(buf, "ab"); // the digits were filtered out
}

#[test]
fn portsb_input_text_callback_misuse_is_contained() {
    let mut c = b_ctx();
    let mut buf = String::from("hello");
    let r = Cell::new(ItemBox::default());
    let calls = Cell::new(0);
    let ui = |ctx: &mut Context, buf: &mut String| {
        in_window(ctx, &mut |ctx| {
            let mut hostile = |d: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                calls.set(calls.get() + 1);
                d.delete_chars(-5, 3);
                d.delete_chars(2, i32::MAX);
                d.delete_chars(1_000_000, 4);
                d.insert_chars(-100, "x");
                d.insert_chars(i32::MAX, "y");
                let copy = d.text().to_owned(); // C++ inserts the buffer into itself (aliasing)
                d.insert_chars(0, &copy);
                d.cursor_pos = i32::MAX;
                d.selection_start = -7;
                d.selection_end = i32::MAX;
                d.event_char = 0xD800; // a lone surrogate
                0
            };
            let _ = ctx.input_text_with_callback("##field", buf, InputTextFlags::CALLBACK_ALWAYS | InputTextFlags::CALLBACK_CHAR_FILTER,
                                                 &mut hostile);
            r.set(ItemBox::of(ctx));
        })
    };
    tick(&mut c, &mut |ctx| ui(ctx, &mut buf));
    let p = r.get().centre();
    click3(&mut c, p, &mut |ctx| ui(ctx, &mut buf));
    c.add_input_characters_utf8("zz");
    for _ in 0..6 {
        tick(&mut c, &mut |ctx| ui(ctx, &mut buf));
    }
    assert!(calls.get() > 0);
    assert!(buf.len() < 4096); // it doubles a few times at most, never runs away
    assert!(!buf.contains('\0'));

    // A read-only field keeps its text whatever the callback does.
    let mut fixed = String::from("fixed");
    let q = Cell::new(ItemBox::default());
    let ro = |ctx: &mut Context, fixed: &mut String| {
        in_window(ctx, &mut |ctx| {
            let mut writer = |d: &mut crate::widgets::input_text::InputTextCallbackData<'_>| -> i32 {
                d.insert_chars(0, "nope");
                d.delete_chars(0, 2);
                0
            };
            let _ = ctx.input_text_with_callback("##ro", fixed, InputTextFlags::READ_ONLY | InputTextFlags::CALLBACK_ALWAYS, &mut writer);
            q.set(ItemBox::of(ctx));
        })
    };
    tick(&mut c, &mut |ctx| ro(ctx, &mut fixed));
    let p = q.get().centre();
    click3(&mut c, p, &mut |ctx| ro(ctx, &mut fixed));
    for _ in 0..4 {
        tick(&mut c, &mut |ctx| ro(ctx, &mut fixed));
    }
    assert_eq!(fixed, "fixed");

    // (C++: an empty std::function callback behaves like no callback — the
    // Rust callback parameter cannot be empty; a field without one:)
    let mut plain = String::new();
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            let _ = ctx.input_text_with("##none", &mut plain, InputTextFlags::CALLBACK_ALWAYS);
        })
    });
}

// ---------------------------------------------------------------------------
// Core compatibility layer
// ---------------------------------------------------------------------------

#[test]
fn portsb_core_va_list_variants_and_small_helpers() {
    let mut c = b_ctx();
    let mut opened = false;
    let (mut flags_inside, mut flags_outside) = (0u32, 1u32);
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            // (The C++ *_v forms take a va_list: Rust formats before the call.)
            ctx.text_disabled(format!("{} items", 3));
            ctx.text_wrapped("wrapped");
            ctx.bullet_text(format!("{} {}", "bullet", 7));
            ctx.text_wrapped("");
            ctx.set_next_item_open(true, Cond::Always);
            opened = ctx.tree_node_fmt("stable", &format!("Node {}", 1));
            if opened {
                ctx.tree_pop();
            }
            if ctx.tree_node_fmt("other", &format!("Count {}", 2)) {
                ctx.tree_pop();
            }
            if ctx.tree_node_ex_fmt("", TreeNodeFlags::NONE, "") {
                ctx.tree_pop();
            }
            ctx.push_tab_stop(false);
            flags_inside = ctx.get_item_flags();
            ctx.pop_tab_stop();
            flags_outside = ctx.get_item_flags();
        })
    });
    assert!(opened);
    assert_ne!(flags_inside & ITEM_FLAG_NO_TAB_STOP, 0);
    assert_eq!(flags_outside, ITEM_FLAGS_DEFAULT);
    assert!(total_vertices(&c) > 0);

    assert!(c.get_drag_drop_payload().is_none()); // (C++ also passes a null out-pointer)

    let red = color_from_hsv(0.0, 1.0, 1.0, 1.0);
    assert!(red.r() == 255 && red.g() == 0 && red.b() == 0 && red.a() == 255);
    let odd = color_from_hsv(K_NAN, K_INF, -3.0, K_NAN);
    assert_eq!(odd.a(), 0);
}

// ---------------------------------------------------------------------------
// Header-only objects
// ---------------------------------------------------------------------------

#[test]
fn portsb_undo_stacks() {
    let mut undo = UndoStack::<i32>::new(3);
    let mut v = 0;
    for i in 1..=5 {
        undo.record(v);
        v = i;
    }
    assert_eq!(undo.undo_count(), 3); // capacity holds the newest three
    assert!(undo.undo(&mut v) && v == 4);
    assert!(undo.redo(&mut v) && v == 5);
    assert!(!undo.redo(&mut v));
    undo.clear();
    assert!(!undo.can_undo() && !undo.undo(&mut v));
    let mut zero = UndoStack::<i32>::new(0);
    zero.record(1);
    assert_eq!(zero.capacity(), 1);

    let cmds = Rc::new(RefCell::new(CommandStack::new(2)));
    let x = Rc::new(Cell::new(0));
    for d in [1, 10, 100] {
        let (x1, x2) = (x.clone(), x.clone());
        cmds.borrow_mut().perform(Box::new(move || x1.set(x1.get() + d)), Box::new(move || x2.set(x2.get() - d)));
    }
    assert_eq!(x.get(), 111);
    assert_eq!(cmds.borrow().undo_count(), 2);
    assert!(cmds.borrow_mut().undo() && x.get() == 11);
    assert!(cmds.borrow_mut().redo() && x.get() == 111);
    // A command that drives the stack it is running on is ignored, not fatal
    // (in Rust the stack is already borrowed while it runs a command).
    {
        let (inner, x1) = (cmds.clone(), x.clone());
        cmds.borrow_mut().perform(
            Box::new(move || {
                if let Ok(mut s) = inner.try_borrow_mut() {
                    let _ = s.undo();
                    s.clear();
                    let x2 = x1.clone();
                    s.perform(Box::new(move || x2.set(-1)), Box::new(|| {}));
                }
            }),
            Box::new(|| {}),
        );
    }
    assert_eq!(x.get(), 111);
    cmds.borrow_mut().perform(Box::new(|| {}), Box::new(|| {}));
    assert!(cmds.borrow_mut().undo());
}

#[test]
fn portsb_typed_signals() {
    let mut c = b_ctx();
    let sig: Signal<(i32, String)> = Signal::new();
    let sum = Arc::new(AtomicI32::new(0));
    let last = Arc::new(Mutex::new(String::new()));
    let mut a = {
        let (sum, last) = (sum.clone(), last.clone());
        sig.connect(move |(n, s): (i32, String)| {
            sum.fetch_add(n, Ordering::SeqCst);
            *last.lock().unwrap() = s;
        })
    };
    {
        let s2 = sum.clone();
        let _scoped = sig.connect(move |(n, _): (i32, String)| {
            s2.fetch_add(n * 100, Ordering::SeqCst);
        });
        sig.emit((1, "one".into()));
        assert_eq!(sum.load(Ordering::SeqCst), 101);
        assert_eq!(sig.slot_count(), 2);
    }
    sig.emit((2, "two".into())); // the scoped slot is gone
    assert_eq!(sum.load(Ordering::SeqCst), 103);
    assert_eq!(*last.lock().unwrap(), "two");
    let mut moved: Connection = std::mem::take(&mut a);
    assert!(moved.connected() && !a.connected());
    moved.disconnect();
    moved.disconnect();
    sig.emit((5, "ignored".into()));
    assert_eq!(sum.load(Ordering::SeqCst), 103);
    // (C++ connecting an empty slot is refused: no Rust form.)

    // A slot that emits its own signal stops at the depth guard.
    let lp = Arc::new(Signal::<()>::new());
    let depth = Arc::new(AtomicI32::new(0));
    let _rec = {
        let (w, depth) = (Arc::downgrade(&lp), depth.clone());
        lp.connect(move |()| {
            depth.fetch_add(1, Ordering::SeqCst);
            if let Some(s) = w.upgrade() {
                s.emit(());
            }
        })
    };
    lp.emit(());
    let d = depth.load(Ordering::SeqCst);
    assert!(d > 0 && d <= 64);

    // A slot may disconnect itself or others while the signal is being emitted.
    let edit = Arc::new(Signal::<()>::new());
    let self_conn: Arc<Mutex<Option<Connection>>> = Arc::new(Mutex::new(None));
    let hits = Arc::new(AtomicI32::new(0));
    {
        let (w, sc, hits) = (Arc::downgrade(&edit), self_conn.clone(), hits.clone());
        let conn = edit.connect(move |()| {
            hits.fetch_add(1, Ordering::SeqCst);
            if let Some(mut own) = sc.lock().unwrap().take() {
                own.disconnect();
            }
            if let Some(s) = w.upgrade() {
                s.disconnect_all();
            }
        });
        *self_conn.lock().unwrap() = Some(conn);
    }
    edit.emit(());
    edit.emit(());
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Queued slots run on the UI thread at the next frame, even when emitted elsewhere.
    let queued = Signal::<i32>::new();
    let got = Arc::new(AtomicI32::new(0));
    let _q = {
        let got = got.clone();
        queued.connect_queued(c.thread_queue(), move |_c: &mut Context, n: i32| {
            got.fetch_add(n, Ordering::SeqCst);
        })
    };
    std::thread::scope(|s| {
        s.spawn(|| queued.emit(7));
    });
    assert_eq!(got.load(Ordering::SeqCst), 0);
    frame0(&mut c);
    assert_eq!(got.load(Ordering::SeqCst), 7);

    // A moved-from signal has no slots (C++ also refuses new connections on
    // it; a Rust signal left by `take` is a fresh one that accepts them).
    let mut src = Signal::<()>::new();
    let _keep = src.connect(|()| {});
    let dst = std::mem::take(&mut src);
    src.emit(());
    assert_eq!(src.slot_count(), 0);
    dst.emit(());
}

#[test]
fn portsb_exit_tracker_catalog_reflector() {
    let mut c = b_ctx();
    near(stagger_delay(3, 0.03, 0.35), 0.09, 1e-5);
    near(stagger_delay(1000, 0.03, 0.35), 0.35, 1e-5);
    near(stagger_delay(-4, 0.03, 0.35), 0.0, 1e-9);
    near(stagger_delay(5, K_NAN, K_NAN), 0.0, 1e-9);

    let mut exits = ExitTracker::<i32>::new(4);
    let mut exiting_seen = 0;
    let mut last_fade = 1.0f32;
    let mut frame = |c: &mut Context, exits: &mut ExitTracker<i32>, present: i32| {
        tick(c, &mut |ctx| {
            exits.begin();
            for i in 0..present {
                let id = ctx.get_id(&format!("row{i}"));
                exits.present(id, &i);
            }
            exits.for_each_exiting(ctx, |_c, _v, fade| {
                exiting_seen += 1;
                last_fade = fade;
            });
        })
    };
    frame(&mut c, &mut exits, 3);
    assert_eq!(exits.exiting_count(), 0);
    frame(&mut c, &mut exits, 1); // two rows went away: they fade
    for _ in 0..60 {
        frame(&mut c, &mut exits, 1);
    }
    assert_eq!(exits.size(), 1); // faded rows were dropped
    frame(&mut c, &mut exits, 40); // far over capacity: no overflow
    assert!(exits.size() <= 4);
    exits.duration = K_NAN;
    frame(&mut c, &mut exits, 0);
    frame(&mut c, &mut exits, 0);
    assert!(exiting_seen >= 2);
    let _ = last_fade;
    exits.clear();
    assert_eq!(exits.size(), 0);

    let mut cat = StringCatalog::default();
    assert_eq!(cat.load_from_memory("; comment\nhello = Bonjour \n# x\nbad line\n = nokey\nbye=Au revoir"), 2);
    assert_eq!(cat.tr("hello"), "Bonjour");
    assert_eq!(cat.tr("missing"), "missing");
    assert!(cat.has("bye") && !cat.has("bad line"));
    cat.set("hello", "Hola");
    assert_eq!(cat.tr("hello"), "Hola");
    assert_eq!(cat.size(), 2);
    assert_eq!(cat.load_from_memory("a\0=b\n\n\r\n=\n"), 1);
    cat.clear();
    assert_eq!(cat.size(), 0);

    assert!(!format_relative_time_since(1000, 1000 + 7200).is_empty());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    assert!(!format_relative_time_since(0, now).is_empty());

    struct Light {
        intensity: f32,
        samples: i32,
        on: bool,
        color: Vec4,
        name: String,
    }
    let mut light = Light { intensity: 1.0, samples: 4, on: true, color: Vec4::new(1.0, 1.0, 1.0, 1.0), name: "key".into() };
    let mut changed = true;
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            let mut r = Reflector::new(ctx);
            r.field_f32("Intensity", &mut light.intensity).range(0.0, 10.0).suffix(" lm").tooltip("lumens");
            r.field_f32("Bad suffix", &mut light.intensity).suffix("%s%n"); // '%' is refused, not used as a format
            r.field_i32("Samples", &mut light.samples).range(1, 64);
            r.field_bool("On", &mut light.on).read_only();
            r.field_color("Color", &mut light.color);
            r.field_string("Name", &mut light.name);
            r.field_i32("", &mut light.samples); // C++: a null label
            r.separator(Some("Group"));
            r.separator(None);
            changed = r.changed;
        })
    });
    assert!(!changed);
    assert!(total_vertices(&c) > 100);
}

// ---------------------------------------------------------------------------
// Console, REPL, toolbar, hex editor
// ---------------------------------------------------------------------------

#[test]
fn portsb_console_and_repl_objects() {
    let mut c = b_ctx();
    let mut console = Console::new();
    console.add_log(LogLevel::Info, &format!("started {}", 1));
    // (C++ also calls add_log(Error, nullptr), which is ignored: no Rust form.)
    console.add_log_text(LogLevel::Info, "bad level is filed as info"); // C++: level 200
    console.add_log_text(LogLevel::Warn, &"x".repeat(100_000)); // clipped to the line limit
    assert_eq!(console.line_count(), 3);
    for _ in 0..Console::MAX_LINES + 50 {
        console.add_log_text(LogLevel::Debug, "spam");
    }
    assert_eq!(console.line_count(), Console::MAX_LINES);
    console.row_min_height = K_NAN;
    let mut open = true;
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| console.draw(ctx, "Console", Some(&mut open)));
    }
    assert!(total_vertices(&c) > 100);
    console.clear();
    assert_eq!(console.line_count(), 0);
    let mut moved = std::mem::take(&mut console);
    console.add_log(LogLevel::Info, "into a moved-from console");
    console.clear();
    tick(&mut c, &mut |ctx| {
        console.draw(ctx, "Gone", None);
        in_window(ctx, &mut |ctx| {
            console.draw_contents(ctx);
            moved.draw_contents(ctx);
        })
    });

    let mut repl = Repl::new();
    repl.set_completions(&["help", "hello", "quit", "", ""]); // C++: {.., nullptr, ""}
    repl.add_output(&format!("ready {}", "now"));
    // (C++ also calls add_output(nullptr), which is ignored: no Rust form.)
    let mut executed: Vec<String> = Vec::new();
    let r = Cell::new(ItemBox::default());
    let ui = |ctx: &mut Context, repl: &mut Repl, executed: &mut Vec<String>| {
        in_window(ctx, &mut |ctx| {
            repl.draw(ctx, "repl", Vec2::new(0.0, 300.0), &mut |repl: &mut Repl, _ctx: &mut Context, line: &str| {
                executed.push(line.to_owned());
                repl.add_output_text("ran"); // re-entering the REPL from the handler
                repl.clear();
            });
            r.set(ItemBox::of(ctx));
        })
    };
    tick(&mut c, &mut |ctx| ui(ctx, &mut repl, &mut executed));
    let p = r.get().centre();
    click3(&mut c, p, &mut |ctx| ui(ctx, &mut repl, &mut executed));
    c.add_input_characters_utf8("qu");
    tick(&mut c, &mut |ctx| ui(ctx, &mut repl, &mut executed));
    press_key(&mut c, Key::Tab, &mut |ctx| ui(ctx, &mut repl, &mut executed)); // completes to "quit "
    press_key(&mut c, Key::Enter, &mut |ctx| ui(ctx, &mut repl, &mut executed));
    assert_eq!(executed.len(), 1);
    if !executed.is_empty() {
        assert_eq!(executed[0], "quit ");
    }
    assert_eq!(repl.history_count(), 1);
    for _ in 0..Repl::MAX_OUTPUT + 20 {
        repl.add_output_text("line");
    }
    assert_eq!(repl.output_count(), Repl::MAX_OUTPUT);
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| repl.draw(ctx, "repl", Vec2::new(K_NAN, K_INF), &mut |_, _, _| {}));
    });
    let _other = std::mem::take(&mut repl);
    repl.add_output("moved-from");
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| repl.draw(ctx, "x", Vec2::ZERO, &mut |_, _, line| executed.push(line.to_owned())));
    });
}

#[test]
fn portsb_toolbar_and_hex_editor_objects() {
    let mut c = b_ctx();
    let mut grid = false;
    let clicks = Cell::new(0);
    let build = |c: &mut Context, width: f32, grid: &mut bool| {
        tick(c, &mut |ctx| {
            in_window_sized(ctx, Vec2::new(width, 300.0), &mut |ctx| {
                let mut tb = Toolbar::new("main");
                tb.button("New", |_c| clicks.set(clicks.get() + 1));
                tb.button("No callback", |_c| {}); // C++: an empty std::function
                tb.toggle("Grid", grid);
                // (C++ also adds a toggle with a null flag: no Rust form.)
                tb.sep();
                tb.text("Zoom 100%");
                for _ in 0..400 {
                    tb.sep();
                }
                assert!(tb.item_count() <= Toolbar::MAX_ITEMS);
                tb.render(ctx);
                let mut empty = Toolbar::new("empty");
                empty.render(ctx);
            })
        })
    };
    build(&mut c, 900.0, &mut grid);
    build(&mut c, 60.0, &mut grid); // too narrow: the overflow menu takes over
    assert!(total_vertices(&c) > 0);

    let mut bytes: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut hex = HexEditor { highlight_min: 16, highlight_max: 32, ..HexEditor::default() };
    let mut changed = true;
    tick(&mut c, &mut |ctx| in_window(ctx, &mut |ctx| changed = hex.draw_contents(ctx, &mut bytes, 0x1000)));
    assert!(!changed);
    assert!(total_vertices(&c) > 200);
    let with_address = total_vertices(&c);
    hex.show_address = false;
    hex.show_ascii = false;
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            let _ = hex.draw_contents(ctx, &mut bytes, 0);
        })
    });
    assert!(total_vertices(&c) < with_address);
    hex.cols = -40;
    hex.highlight_min = 500;
    hex.highlight_max = 3;
    let mut open = true;
    tick(&mut c, &mut |ctx| {
        let _ = hex.draw(ctx, "Memory", &mut bytes, Some(&mut open), usize::MAX);
        in_window(ctx, &mut |ctx| {
            // (C++ also passes null memory: no Rust form.)
            let _ = hex.draw_contents(ctx, &mut bytes[..0], 0);
        })
    });
    assert_eq!(bytes[5], 5);
}

// ---------------------------------------------------------------------------
// Model data grid
// ---------------------------------------------------------------------------

struct RowsModel {
    rows: Cell<i32>,
    mode: Cell<i32>,
    rng: RefCell<Mt19937>,
}

impl DataGridModel for RowsModel {
    fn row_count(&self) -> i32 {
        match self.mode.get() {
            1 => 5000,
            2 => -50,
            _ => self.rows.get(),
        }
    }
    fn get_cell(&self, row: i32, col: i32, out: &mut String) {
        if self.mode.get() != 0 {
            let mut rng = self.rng.borrow_mut();
            *out = format!("{}{}", rng.next_u32() % 5, if rng.next_u32() % 2 != 0 { "x" } else { "" });
            return;
        }
        *out = match col {
            0 => format!("row {row}"),
            1 => (row * 3).to_string(),
            _ => "###id-like text %s".into(),
        };
    }
}

/// A model with no rows (C++: a model whose callbacks are empty).
struct NoRows;

impl DataGridModel for NoRows {
    fn row_count(&self) -> i32 { 0 }
    fn get_cell(&self, _row: i32, _col: i32, _out: &mut String) {}
}

#[test]
fn portsb_model_data_grid() {
    let mut c = b_ctx();
    let col = |label: &str, width: f32, sortable: bool| DataGridColumn { label: label.into(), width, sortable };
    let cols = [col("Name", 120.0, true), col("Value", 0.0, true), col("Note", K_NAN, false)];
    let model = RowsModel { rows: Cell::new(200), mode: Cell::new(0), rng: RefCell::new(Mt19937::new(7)) };
    let mut selected = -1i32;
    let mut result = 0;
    let mut ui = |ctx: &mut Context| {
        in_window(ctx, &mut |ctx| result = ctx.data_grid_model("grid", &cols, &model, Vec2::new(0.0, 300.0), Some(&mut selected)))
    };
    for _ in 0..3 {
        tick(&mut c, &mut ui);
    }
    assert_eq!(result, -1);
    assert!(total_vertices(&c) > 200);

    // A model that lies: a huge count, a negative count, inconsistent cells.
    let mut ui = |ctx: &mut Context| {
        in_window(ctx, &mut |ctx| result = ctx.data_grid_model("grid", &cols, &model, Vec2::new(0.0, 300.0), Some(&mut selected)))
    };
    model.rows.set(i32::MAX);
    model.mode.set(1);
    for _ in 0..2 {
        tick(&mut c, &mut ui);
    }
    model.mode.set(2);
    tick(&mut c, &mut ui);
    model.mode.set(0);
    model.rows.set(3);
    tick(&mut c, &mut ui);

    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            assert_eq!(ctx.data_grid_model("none", &cols, &NoRows, Vec2::ZERO, None), -1);
            assert_eq!(ctx.data_grid_model("nocols", &[], &model, Vec2::ZERO, None), -1);
        })
    });
}

// ---------------------------------------------------------------------------
// Chords, actions, shortcuts, palette commands
// ---------------------------------------------------------------------------

#[test]
fn portsb_shortcut_parsing_actions_and_dispatch() {
    let mut c = b_ctx();
    assert_eq!(parse_shortcut("Ctrl+S"), KeyChord::new(ModFlags::CTRL, Key::S));
    assert_eq!(parse_shortcut(" cmd + shift + p "), KeyChord::new(ModFlags::CTRL | ModFlags::SHIFT, Key::P));
    assert_eq!(parse_shortcut("Alt+F4"), KeyChord::new(ModFlags::ALT, Key::F4));
    assert_eq!(parse_shortcut("Win+PgUp"), KeyChord::new(ModFlags::SUPER, Key::PageUp));
    assert_eq!(parse_shortcut("7").key, Key::Num7);
    assert!(!parse_shortcut("Ctrl+").valid());
    assert!(!parse_shortcut("Ctrl+Nope").valid());
    assert!(!parse_shortcut("F99").valid());
    assert!(!parse_shortcut("").valid());
    assert!(!parse_shortcut(&"+".repeat(5000)).valid());
    assert_eq!(get_shortcut_label_chord(KeyChord::new(ModFlags::CTRL | ModFlags::SHIFT, Key::S)), "Ctrl+Shift+S");
    // (C++ also labels / tests a chord with key 60000: no Rust form.)
    assert!(!c.is_chord_pressed(KeyChord::default(), false));

    let saved = Rc::new(Cell::new(0));
    let opened = Rc::new(Cell::new(0));
    let action = |id: &str, label: &str, cat: &str, shortcut: &str, run: crate::app::app_objects::AppFn| Action {
        id: id.into(),
        label: label.into(),
        category: cat.into(),
        icon: String::new(),
        shortcut: shortcut.into(),
        run: Some(run),
        enabled: true,
    };
    {
        let s = saved.clone();
        assert!(c.actions_register(action("file.save", "Save", "File", "Ctrl+S", Rc::new(move |_c: &mut Context| s.set(s.get() + 1)))));
        let o = opened.clone();
        assert!(c.actions_register(action("file.open", "Open", "File", "Ctrl+O", Rc::new(move |c: &mut Context| {
            o.set(o.get() + 1);
            c.actions_clear();
        }))));
    }
    assert!(!c.actions_register(Action::default()));
    assert_eq!(c.actions_count(), 2);
    assert!(c.actions_find("file.save").is_some_and(|a| a.label == "Save"));
    assert!(c.actions_find("nope").is_none() && c.actions_at(-1).is_none() && c.actions_at(99).is_none());
    assert!(c.actions_invoke("file.save") && saved.get() == 1);
    c.actions_set_enabled("file.save", false);
    assert!(!c.actions_invoke("file.save") && !c.actions_invoke("nope"));
    c.actions_set_enabled("file.save", true);
    {
        let s = saved.clone();
        assert!(c.actions_register(action("file.save", "Save!", "", "garbage chord", Rc::new(move |_c: &mut Context| s.set(s.get() + 1))))); // replaced
    }
    assert_eq!(c.actions_count(), 2);

    let frame = |c: &mut Context| {
        tick(c, &mut |ctx| {
            ctx.actions_process_shortcuts();
            ctx.dispatch_shortcuts();
        })
    };
    c.add_key_event(Key::LeftControl, true);
    frame(&mut c);
    c.add_key_event(Key::S, true);
    frame(&mut c);
    assert_eq!(saved.get(), 1); // the replacement's chord did not parse: nothing runs
    c.add_key_event(Key::S, false);
    c.add_key_event(Key::O, true);
    frame(&mut c);
    assert_eq!(opened.get(), 1); // ...and its callback cleared the registry mid-dispatch
    assert_eq!(c.actions_count(), 0);
    c.add_key_event(Key::O, false);
    frame(&mut c);

    let palette_before = c.command_palette_count();
    let fired = Rc::new(Cell::new(0));
    {
        let f = fired.clone();
        assert!(c.register_shortcut(parse_shortcut("Ctrl+K"), "Do K", Rc::new(move |c: &mut Context| {
            f.set(f.get() + 1);
            c.clear_shortcuts();
        })));
    }
    assert!(!c.register_shortcut(KeyChord::default(), "invalid", Rc::new(|_c: &mut Context| {})));
    // (C++ also refuses an empty std::function: no Rust form.)
    assert_eq!(c.chord_shortcut_count(), 1);
    assert_eq!(c.command_palette_count(), palette_before + 1);
    c.add_key_event(Key::K, true);
    frame(&mut c);
    assert_eq!(fired.get(), 1);
    assert_eq!(c.chord_shortcut_count(), 0);
    assert_eq!(c.command_palette_count(), palette_before);
    c.add_key_event(Key::K, false);
    c.add_key_event(Key::LeftControl, false);
    frame(&mut c);
    for _ in 0..MAX_CHORD_SHORTCUTS + 10 {
        let _ = c.register_shortcut(parse_shortcut("Ctrl+L"), "", Rc::new(|_c: &mut Context| {}));
    }
    assert_eq!(c.chord_shortcut_count(), MAX_CHORD_SHORTCUTS as i32);
    c.clear_shortcuts();

    let cmd = |name: &str, kw: &str, action: Option<crate::app::app_objects::AppFn>| Command { name: name.into(), keywords: kw.into(), action };
    c.register_command(&cmd("Reticulate splines", "terrain mesh", Some(Rc::new(|_c: &mut Context| {}))));
    c.register_command(&cmd("", "x", Some(Rc::new(|_c: &mut Context| {}))));
    c.register_command(&cmd("No action", "x", None));
    assert_eq!(c.command_palette_count(), palette_before + 1);
    c.open_command_palette();
    assert!(c.is_command_palette_open());
    tick(&mut c, &mut |ctx| {
        ctx.render_command_palette();
        ctx.render_extras();
        ctx.new_frame_extras();
    });
    c.close_command_palette();
    c.clear_commands();
    assert_eq!(c.command_palette_count(), 0);
}

// ---------------------------------------------------------------------------
// File drops, file dialogs, tagged rich text
// ---------------------------------------------------------------------------

#[test]
fn portsb_file_drops_dialogs_and_rich_text() {
    let mut c = b_ctx();
    assert!(!c.has_pending_drop());
    // (C++ notify_files_dropped(nullptr, 5): no Rust form.)
    c.notify_files_dropped(&["C:/a.png", "", "", "C:/b.png"]); // C++: {.., nullptr, "", ..}
    assert!(c.has_pending_drop());
    let mut got: Vec<String> = Vec::new();
    let z = Cell::new(ItemBox::default());
    let mut fired = false;
    let ui = |ctx: &mut Context, got: &mut Vec<String>, fired: &mut bool| {
        in_window(ctx, &mut |ctx| {
            *fired = ctx.drop_zone_files_with("Drop files here##zone", got, Vec2::new(200.0, 80.0));
            z.set(ItemBox::of(ctx));
        })
    };
    c.add_mouse_pos_event(850.0, 650.0); // away from the zone: the drop waits
    tick(&mut c, &mut |ctx| ui(ctx, &mut got, &mut fired));
    assert!(!fired && c.has_pending_drop());
    let mid = z.get().centre();
    c.add_mouse_pos_event(mid.x, mid.y);
    tick(&mut c, &mut |ctx| ui(ctx, &mut got, &mut fired));
    tick(&mut c, &mut |ctx| ui(ctx, &mut got, &mut fired));
    assert!(!c.has_pending_drop());
    let mut many: Vec<&str> = vec!["C:/x"; 500];
    many.push("embedded\0nul");
    c.notify_files_dropped(&many);
    tick(&mut c, &mut |ctx| ui(ctx, &mut got, &mut fired));
    assert!(fired);
    assert_eq!(got.len(), MAX_DROPPED_FILES);
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            let _ = ctx.drop_zone_files_with("nan", &mut got, Vec2::new(K_NAN, -K_INF));
        })
    });

    // The dialogs stay open (None) until answered; hostile filters are harmless.
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| {
            let opened = ctx.get_open_file_name_with("*.txt");
            assert!(matches!(opened, Err(DialogResult::None)));
        });
    }
    // Opening the second dialog replaces the first on the popup stack.
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| {
            let saved = ctx.get_save_file_name_with("../../etc/passwd", &".".repeat(500));
            assert!(matches!(saved, Err(DialogResult::None)));
        });
    }
    assert!(total_vertices(&c) > 100);

    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            ctx.rich_text_tagged("plain <b>bold</b> <i>it</i> <u>under</u> <code>x = 1</code> <c=ff8800>orange</c> done");
            ctx.rich_text_tagged("<c=zzzzzz>bad colour</c> <unknown> <c=12> <<<>>> unterminated <b");
            ctx.rich_text_tagged("");
            ctx.rich_text_tagged(&"<".repeat(200_000));
        })
    });
    assert!(total_vertices(&c) > 100);
    let tagged = c.calc_rich_text_size("<b>Hello</b> <c=ff0000>World</c>");
    let plain = c.calc_text_size_with("Hello World", false, -1.0);
    near(tagged.x, plain.x, 0.01);
    near(c.calc_rich_text_size("").x, 0.0, 0.01);
}

// ---------------------------------------------------------------------------
// Default thread pool and the enhance helpers
// ---------------------------------------------------------------------------

#[test]
fn portsb_default_thread_pool() {
    let mut c = b_ctx();
    assert!(!c.thread_pool_running() && c.thread_pool().is_none());
    assert_eq!(c.thread_pool_size(), 0);
    c.thread_pool_shutdown(); // nothing to shut down yet
    // (C++ thread_async({}) with an empty function is refused: no Rust form.)

    let worked = Arc::new(AtomicI32::new(0));
    let completed = Arc::new(AtomicI32::new(0));
    let value = Arc::new(AtomicI32::new(0));
    {
        let (w, d) = (worked.clone(), completed.clone());
        assert!(c.thread_async_then(move || { w.fetch_add(1, Ordering::SeqCst); }, move |_c: &mut Context| { d.fetch_add(1, Ordering::SeqCst); }));
        let v = value.clone();
        assert!(c.thread_async_with(|| 42, move |_c: &mut Context, x: i32| v.store(x, Ordering::SeqCst)));
    }
    let future = c.thread_async_future(|| 9);
    assert!(c.thread_pool_running() && c.thread_pool_size() >= 1);
    c.thread_pool_init_with(3); // already running: unchanged
    let mut i = 0;
    while i < 400 && (completed.load(Ordering::SeqCst) == 0 || value.load(Ordering::SeqCst) == 0) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame0(&mut c);
        i += 1;
    }
    assert_eq!(worked.load(Ordering::SeqCst), 1);
    assert_eq!(completed.load(Ordering::SeqCst), 1);
    assert_eq!(value.load(Ordering::SeqCst), 42);
    assert_eq!(future.wait(), Ok(9));

    let posted = Arc::new(AtomicI32::new(0));
    {
        let p = posted.clone();
        c.post_to_main_thread(move |_c: &mut Context| {
            p.fetch_add(1, Ordering::SeqCst);
        });
    }
    assert_eq!(c.pending_main_thread_callbacks(), 1);
    assert!(c.enhance_wants_redraw());
    c.drain_main_thread_queue();
    assert_eq!(posted.load(Ordering::SeqCst), 1);
    let mut open = true;
    tick(&mut c, &mut |ctx| ctx.show_enhance_metrics_with(Some(&mut open)));
    assert!(total_vertices(&c) > 100);
    c.thread_pool_shutdown();
    assert!(!c.thread_pool_running());
    c.thread_pool_shutdown();
    assert!(c.thread_async(|| {})); // a new pool is started on demand
    let _ = AtomicBool::new(false);
}

// ---------------------------------------------------------------------------
// Theme presets and 1.x theme files
// ---------------------------------------------------------------------------

const THEMES: [ThemeId; 7] =
    [ThemeId::Dark, ThemeId::Light, ThemeId::Classic, ThemeId::Dracula, ThemeId::Nord, ThemeId::Monokai, ThemeId::GruvboxDark];

#[test]
fn portsb_theme_presets_match_1x_and_files_round_trip() {
    let mut c = b_ctx();
    for id in THEMES {
        assert_eq!(theme_id_from_name(get_theme_name(id)), Some(id));
        c.load_theme(id);
        assert!(style_is_sane(&c));
        assert_eq!(c.theme_current(), get_theme_name(id));
        let _ = c.get_builtin_token_set(id);
    }
    c.load_theme(ThemeId::Dracula);
    {
        let s = c.style();
        assert_eq!(s.colors[StyleColor::WindowBg], Color::rgba(0x28, 0x2a, 0x36, 255));
        assert_eq!(s.colors[StyleColor::Text], Color::rgba(0xf8, 0xf8, 0xf2, 255));
        assert_eq!(s.colors[StyleColor::CheckMark], Color::rgba(0x50, 0xfa, 0x7b, 255));
        assert_eq!(s.colors[StyleColor::ButtonActive], Color::rgba(0xff, 0x79, 0xc6, 255));
    }
    c.load_theme(ThemeId::Nord);
    assert_eq!(c.style().colors[StyleColor::WindowBg], Color::rgba(0x2e, 0x34, 0x40, 255));
    c.load_theme(ThemeId::GruvboxDark);
    assert_eq!(c.style().colors[StyleColor::WindowBg], Color::rgba(0x28, 0x28, 0x28, 255));
    let gruv_text = c.style().colors[StyleColor::Text];
    assert!(c.theme_apply_named("gruvbox_dark")); // the named theme is the same exact table
    assert_eq!(c.style().colors[StyleColor::Text], gruv_text);

    assert!(!c.load_theme_named("no-such-theme")); // unknown name: dark, as in 1.x
    assert_eq!(c.theme_current(), "dark");
    // (C++ also loads / names out-of-range theme ids: no Rust form.)
    let mut scratch = c.style().clone();
    assert!(!theme_preset_colors(ThemeId::Dark, &mut scratch));

    c.load_theme(ThemeId::Monokai);
    c.style_mut().frame_rounding = 7.0;
    let before = c.style().clone();
    let saved = c.save_theme_to_memory();
    assert!(saved.contains("[VanGuiStyle]") && saved.contains("[VanGuiColors]"));
    c.load_theme(ThemeId::Light);
    c.style_mut().frame_rounding = 0.0;
    assert!(c.load_theme_from_memory(&saved));
    near(c.style().frame_rounding, 7.0, 1e-4);
    for i in 0..STYLE_COLOR_COUNT {
        assert_eq!(c.style().colors.data[i], before.colors.data[i]);
    }

    let path = temp_path("theme.ini");
    assert!(c.save_theme_to_file(&path).is_ok());
    c.load_theme(ThemeId::Light);
    assert!(c.load_theme_from_file(&path));
    assert_eq!(c.style().colors[StyleColor::WindowBg], before.colors[StyleColor::WindowBg]);
    let _ = std::fs::remove_file(&path);
    assert!(!c.load_theme_from_file(&path));
    assert!(c.save_theme_to_file("").is_err() && c.save_theme_to_file("/no-such-dir-vangui/t.ini").is_err());

    // A 1.x file with the old tab names and keys 2.0 does not have.
    assert!(c.load_theme_from_memory("[VanGuiStyle]\r\nTabBarOverlineSize=2\r\nWindowPadding=11,12\r\n[VanGuiColors]\r\n\
                                      TabSelected=1,0,0,1\r\nNavCursor=0,1,0,1\r\n"));
    assert_eq!(c.style().colors[StyleColor::TabActive], Color::rgba(255, 0, 0, 255));
    near(c.style().window_padding.x, 11.0, 1e-4);

    c.transition_to_theme_with(ThemeId::Nord, 50.0);
    c.transition_to_theme_with(ThemeId::Dark, K_NAN); // (C++: an invalid id and a NaN duration)
    for _ in 0..30 {
        frame0(&mut c);
    }
    assert!(style_is_sane(&c));
}

#[test]
fn portsb_theme_files_survive_hostile_input() {
    let mut c = b_ctx();
    c.load_theme(ThemeId::Dark);
    let before = c.style().clone();
    assert!(!c.load_theme_from_memory(""));
    assert!(!c.load_theme_from_memory("just some text\nwith=values\n"));
    assert!(!c.load_theme_from_memory(&"a".repeat((1 << 20) + 1)));
    assert_eq!(c.style().colors[StyleColor::Text], before.colors[StyleColor::Text]);

    assert!(c.load_theme_from_memory("[VanGuiStyle]\nAlpha=nan\nFrameRounding=inf\nScrollbarSize=-1e30\nGrabMinSize=1e30\n\
                                      WindowPadding=nan,nan\nItemSpacing=5\nFramePadding=,,,\nWindowRounding=1e\n=3\nAlpha\n\
                                      [VanGuiColors]\nText=2,-3,nan,1\nWindowBg=9e99,9e99,9e99,9e99\nButton=1,1,1\nBorder=a,b,c,d\n\
                                      [Other]\nAlpha=0\n"));
    assert!(style_is_sane(&c));
    assert!(c.style().scrollbar_size >= 1.0 && c.style().grab_min_size <= 64.0);
    assert_eq!(c.style().alpha, before.alpha); // NaN was not applied

    let mut rng = Mt19937::new(1234);
    let seed = c.save_theme_to_memory().into_bytes();
    let junk = b"=,[]-e9.\n";
    for _ in 0..1500 {
        let mut m = seed.clone();
        let edits = 1 + (rng.next_u32() % 8) as i32;
        let mut e = 0;
        while e < edits && !m.is_empty() {
            let at = rng.next_u32() as usize % m.len();
            match rng.next_u32() % 4 {
                0 => m[at] = (rng.next_u32() & 0xFF) as u8,
                1 => {
                    let n = (rng.next_u32() % 16) as usize;
                    let end = (at + n).min(m.len());
                    m.drain(at..end);
                }
                2 => {
                    // C++ evaluates the std::string(count, ch) arguments in an
                    // unspecified order; the count is drawn first here.
                    let n = (rng.next_u32() % 12) as usize;
                    let ch = junk[(rng.next_u32() % 9) as usize];
                    m.splice(at..at, std::iter::repeat_n(ch, n));
                }
                _ => m.truncate(at),
            }
            e += 1;
        }
        let _ = c.load_theme_from_memory(&String::from_utf8_lossy(&m));
        assert!(style_is_sane(&c));
    }
    tick(&mut c, &mut |ctx| ctx.show_demo_window());
    assert!(total_vertices(&c) > 0);
}

// ---------------------------------------------------------------------------
// Immediate-mode node graph
// ---------------------------------------------------------------------------

const AUTO: Color = Color(0);

struct GraphUi {
    pos0: Vec2,
    pos1: Vec2,
    links: Vec<(i32, i32, i32, i32)>,
    origin: Vec2,
    pin_fired: bool,
}

fn graph_ui(ctx: &mut Context, g: crate::widgets::node_graph::NodeGraphHandle, s: &mut GraphUi) {
    in_window(ctx, &mut |ctx| {
        s.origin = ctx.get_cursor_screen_pos();
        if ctx.begin_node_graph_with(Some("##graph"), g, Vec2::new(560.0, 420.0)) {
            for &(fnode, fp, tn, tp) in &s.links {
                ctx.node_link_with(fnode, fp, tn, tp, AUTO);
            }
            ctx.begin_node(0, Some(s.pos0));
            ctx.node_title("Source");
            let _ = ctx.node_pin_with(1, true, "Out", AUTO);
            if let Some(p) = ctx.end_node() {
                s.pos0 = p;
            }
            ctx.begin_node(1, Some(s.pos1));
            ctx.node_title("Sink");
            s.pin_fired |= ctx.node_pin_with(0, false, "In", AUTO);
            if let Some(p) = ctx.end_node() {
                s.pos1 = p;
            }
            ctx.end_node_graph();
        }
    });
}

#[test]
fn portsb_node_graph_links_drag_and_queries() {
    let mut c = b_ctx();
    let graph = c.create_node_graph_context();
    assert!(graph.is_some());
    let graph = graph.unwrap();
    let mut s = GraphUi { pos0: Vec2::new(40.0, 40.0), pos1: Vec2::new(320.0, 60.0), links: Vec::new(), origin: Vec2::ZERO, pin_fired: false };
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| graph_ui(ctx, graph, &mut s));
    }
    assert!(total_vertices(&c) > 200);
    assert!(c.is_link_created().is_none());
    assert!(!c.is_node_selected(0));

    // Pin geometry at zoom 1: a node is 80 (label) + 2*18 (pins) + 2*10 (padding) wide.
    let line_h = c.get_text_line_height() + 6.0;
    let pin_dy = 22.0 + 6.0 + line_h * 0.5;
    let out_pin = Vec2::new(s.origin.x + s.pos0.x + 136.0, s.origin.y + s.pos0.y + pin_dy);
    let in_pin = Vec2::new(s.origin.x + s.pos1.x, s.origin.y + s.pos1.y + pin_dy);
    let step = |c: &mut Context, s: &mut GraphUi| tick(c, &mut |ctx| graph_ui(ctx, graph, s));
    c.add_mouse_pos_event(out_pin.x, out_pin.y);
    step(&mut c, &mut s);
    c.add_mouse_button_event(MouseButton::Left, true);
    step(&mut c, &mut s);
    c.add_mouse_pos_event((out_pin.x + in_pin.x) * 0.5, out_pin.y + 30.0);
    step(&mut c, &mut s);
    c.add_mouse_pos_event(in_pin.x, in_pin.y);
    step(&mut c, &mut s);
    c.add_mouse_button_event(MouseButton::Left, false);
    step(&mut c, &mut s);
    let created = c.is_link_created();
    assert!(created.is_some());
    assert!(s.pin_fired);
    let (fnode, fp, tn, tp) = created.unwrap();
    assert!(fnode == 0 && fp == 1 && tn == 1 && tp == 0);
    s.links.push((fnode, fp, tn, tp));
    step(&mut c, &mut s);
    assert!(c.is_link_created().is_none()); // reported for one frame only

    // Delete with the pointer on the link reports it.
    let on_link = Vec2::new((out_pin.x + in_pin.x) * 0.5, (out_pin.y + in_pin.y) * 0.5);
    c.add_mouse_pos_event(on_link.x, on_link.y);
    step(&mut c, &mut s);
    c.add_key_event(Key::Delete, true);
    step(&mut c, &mut s);
    let deleted = c.is_link_deleted();
    assert!(deleted.is_some_and(|(f, _, _, t)| f == 0 && t == 0));
    c.add_key_event(Key::Delete, false);
    step(&mut c, &mut s);

    // Dragging the title bar moves the node and selects it.
    let title = Vec2::new(s.origin.x + s.pos1.x + 30.0, s.origin.y + s.pos1.y + 10.0);
    let start = s.pos1;
    c.add_mouse_pos_event(title.x, title.y);
    step(&mut c, &mut s);
    c.add_mouse_button_event(MouseButton::Left, true);
    step(&mut c, &mut s);
    c.add_mouse_pos_event(title.x + 25.0, title.y + 15.0);
    step(&mut c, &mut s);
    step(&mut c, &mut s);
    c.add_mouse_button_event(MouseButton::Left, false);
    step(&mut c, &mut s);
    assert!(s.pos1.x > start.x + 5.0 && s.pos1.y > start.y + 5.0);
    assert!(c.is_node_selected(1) && !c.is_node_selected(0));

    // The wheel zooms (and the view can be set directly).
    c.add_mouse_pos_event(s.origin.x + 200.0, s.origin.y + 300.0);
    c.add_mouse_wheel_event(0.0, 2.0);
    for _ in 0..30 {
        step(&mut c, &mut s);
    }
    assert!(c.node_graph_zoom(graph) > 1.05);
    c.node_graph_set_view(graph, Vec2::new(K_NAN, 5.0), 1000.0);
    near(c.node_graph_zoom(graph), 4.0, 1e-4);
    near(c.node_graph_scrolling(graph).x, 0.0, 1e-4);
    c.destroy_node_graph_context(graph);
    c.destroy_node_graph_context(graph); // a second call is ignored
    assert!(!c.is_node_selected(1));
}

#[test]
fn portsb_node_graph_survives_misuse() {
    let mut c = b_ctx();
    let graph = c.create_node_graph_context().unwrap();
    // A stale handle stands in for the C++ bogus pointer: never dereferenced.
    let bogus = c.create_node_graph_context().unwrap();
    c.destroy_node_graph_context(bogus);
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            // (C++ begin_node_graph with a null graph: no Rust form.)
            assert!(!ctx.begin_node_graph(Some("##bogus"), bogus));
        })
    });
    near(c.node_graph_zoom(bogus), 1.0, 1e-6);
    c.node_graph_set_view(bogus, Vec2::new(1.0, 1.0), 2.0);
    c.destroy_node_graph_context(bogus);

    let mut wild = Vec2::new(K_NAN, K_INF);
    let same = Vec2::new(10.0, 10.0);
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| {
            in_window(ctx, &mut |ctx| {
                if ctx.begin_node_graph_with(None, graph, Vec2::new(K_NAN, -5.0)) {
                    ctx.node_link_with(5, 5, 6, 6, AUTO); // nodes that do not exist
                    ctx.node_link_with(1, 99, 2, 99, AUTO); // pins that do not exist
                    ctx.begin_node(1, Some(wild));
                    ctx.node_title(&"W".repeat(5000));
                    let _ = ctx.node_pin_with(0, true, "", AUTO);
                    if let Some(p) = ctx.end_node() {
                        wild = p;
                    }
                    ctx.begin_node(1, Some(same)); // a duplicate id is skipped with its pins
                    let _ = ctx.node_pin_with(0, false, "dup", AUTO);
                    ctx.node_title("dup");
                    let moved = ctx.end_node();
                    assert!(moved.is_none_or(|p| p == same));
                    ctx.begin_node(2, None); // no position storage
                    let _ = ctx.node_pin_with(7, false, "in", AUTO);
                    let _ = ctx.end_node();
                    ctx.end_node_graph();
                }
            })
        });
    }
    assert!(wild.x.is_finite() && wild.y.is_finite());
    near(same.x, 10.0, 1e-6);

    // A graph belongs to its context: another context refuses it.
    {
        let mut other = b_ctx();
        tick(&mut other, &mut |ctx| in_window(ctx, &mut |ctx| assert!(!ctx.begin_node_graph(Some("##foreign"), graph))));
        let made: Vec<_> = (0..300).map(|_| other.create_node_graph_context()).collect();
        assert!(made.first().unwrap().is_some() && made.last().unwrap().is_none()); // capped; freed with the context
    }
    tick(&mut c, &mut |ctx| {
        in_window(ctx, &mut |ctx| {
            if ctx.begin_node_graph(Some("##again"), graph) {
                ctx.end_node_graph();
            }
        })
    });
}

// ---------------------------------------------------------------------------
// .vui documents
// ---------------------------------------------------------------------------

#[test]
fn portsb_vui_documents_parse_render_and_bind() {
    use crate::vui::doc::{load_vui, load_vui_from_memory, VuiContext, VuiDoc};
    let mut c = b_ctx();
    let k_doc = "// settings\n\
                 Window \"Settings\" {\n\
                 \x20 Heading \"Display\"\n\
                 \x20 Row { Button#save \"Save\"  Button \"Cancel\" }\n\
                 \x20 Checkbox \"V-Sync\" bind=vsync\n\
                 \x20 Slider \"Volume\" bind=volume min=0 max=100 /* percent */\n\
                 \x20 Slider \"Count\" bind=count min=1 max=9\n\
                 \x20 Child#list \"List\" height=80 { Text \"inside\" Separator Spacing Mystery { Text \"nested\" } }\n\
                 }\n";
    let mut doc = VuiDoc::new();
    let r = load_vui_from_memory(k_doc, &mut doc);
    assert!(r.is_ok());
    assert!(doc.loaded() && doc.error().is_empty());
    let vsync = Rc::new(Cell::new(false));
    let volume = Rc::new(Cell::new(30.0f32));
    let count = Rc::new(Cell::new(3i32));
    let mut ui = VuiContext::default();
    ui.bind_bool("vsync", vsync.clone());
    ui.bind_float("volume", volume.clone());
    ui.bind_int("count", count.clone());
    ui.bind_bool("", vsync.clone());
    // (C++ also binds a null pointer: no Rust form.)
    assert!(ui.find_bool("vsync").is_some_and(|v| Rc::ptr_eq(&v, &vsync)));
    assert!(ui.find_float("volume").is_some_and(|v| Rc::ptr_eq(&v, &volume)));
    assert!(ui.find_int("count").is_some_and(|v| Rc::ptr_eq(&v, &count)));
    assert!(ui.find_bool("volume").is_none() && ui.find_bool("null").is_none());
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| ctx.render_vui(&mut doc, &mut ui));
    }
    assert!(total_vertices(&c) > 200);
    assert!(!ui.clicked("save"));

    // A top-level button inside a window of ours: click it.
    let mut small = VuiDoc::new();
    assert!(load_vui_from_memory("Button#go \"Go\"  Checkbox \"Flag\" bind=vsync", &mut small).is_ok());
    let at = Cell::new(Vec2::ZERO);
    let frame = |c: &mut Context, small: &mut VuiDoc, ui: &mut VuiContext| {
        tick(c, &mut |ctx| {
            in_window(ctx, &mut |ctx| {
                at.set(ctx.get_cursor_screen_pos());
                ctx.render_vui(small, ui);
            })
        })
    };
    frame(&mut c, &mut small, &mut ui);
    let p = at.get();
    c.add_mouse_pos_event(p.x + 6.0, p.y + 6.0);
    frame(&mut c, &mut small, &mut ui);
    c.add_mouse_button_event(MouseButton::Left, true);
    frame(&mut c, &mut small, &mut ui);
    c.add_mouse_button_event(MouseButton::Left, false);
    frame(&mut c, &mut small, &mut ui);
    assert!(ui.clicked("go"));
    frame(&mut c, &mut small, &mut ui);
    assert!(!ui.clicked("go"));
    tick(&mut c, &mut |ctx| ctx.render_vui(&mut small, &mut ui)); // no window: the widgets are skipped

    // Errors carry a line number; a failed document renders nothing.
    let mut bad = VuiDoc::new();
    let e = load_vui_from_memory("Window \"A\" {\n  Text \"x\"\n", &mut bad);
    assert!(!bad.loaded() && e.as_ref().is_err_and(|m| m.starts_with("line ")));
    assert!(load_vui_from_memory("Text \"never closed", &mut bad).is_err());
    assert!(load_vui_from_memory("}", &mut bad).is_err());
    assert!(load_vui_from_memory("/* open comment", &mut bad).is_err());
    assert!(load_vui_from_memory(&"G {".repeat(200), &mut bad).is_err());
    assert!(load_vui_from_memory(&" ".repeat((1 << 20) + 5), &mut bad).is_err());
    assert!(load_vui_from_memory(&"T ".repeat(70000), &mut bad).is_err());
    tick(&mut c, &mut |ctx| in_window(ctx, &mut |ctx| ctx.render_vui(&mut bad, &mut ui)));
    assert!(load_vui_from_memory("", &mut bad).is_ok() && bad.loaded());
    let mut moved = std::mem::take(&mut doc);
    tick(&mut c, &mut |ctx| {
        ctx.render_vui(&mut doc, &mut ui);
        ctx.render_vui(&mut moved, &mut ui);
    });
    assert!(!doc.loaded());
    assert!(load_vui_from_memory("Text \"again\"", &mut doc).is_ok());

    // Hot reload from a file.
    let path = temp_path("doc.vui");
    let path_s = path.to_string_lossy().into_owned();
    std::fs::write(&path, "Text \"one\"").unwrap();
    let mut watched = VuiDoc::new();
    assert!(load_vui(&path, &mut watched).is_ok());
    c.watch_vui(&path_s, &watched);
    assert!(!c.poll_vui_changes());
    let mut reloaded = false;
    let mut attempt = 0;
    while attempt < 40 && !reloaded {
        std::thread::sleep(std::time::Duration::from_millis(25));
        std::fs::write(&path, format!("Text \"two\" Text \"three {attempt}\"")).unwrap();
        reloaded = c.poll_vui_changes();
        attempt += 1;
    }
    assert!(reloaded && watched.loaded());
    {
        let temporary = VuiDoc::new();
        c.watch_vui(&path_s, &temporary);
    }
    assert!(!c.poll_vui_changes()); // the watched document is gone: the watch ends
    c.watch_vui("", &watched); // (C++: a null path)
    let _ = std::fs::remove_file(&path);
    assert!(load_vui(&path, &mut watched).is_err() && !watched.loaded());
}

#[test]
fn portsb_vui_parser_fuzz() {
    use crate::vui::doc::{load_vui_from_memory, VuiContext, VuiDoc};
    let mut c = b_ctx();
    let seed = b"Window \"S\" { Row { Button#a \"A\" Button \"B\" } Checkbox \"C\" bind=x Slider \"V\" bind=y min=0 max=10 \
                 Child#k \"K\" height=40 { Text \"t\" } }"
        .to_vec();
    let mut rng = Mt19937::new(99);
    let flag = Rc::new(Cell::new(false));
    let value = Rc::new(Cell::new(1.0f32));
    let mut ui = VuiContext::default();
    ui.bind_bool("x", flag.clone());
    ui.bind_float("y", value.clone());
    let mut doc = VuiDoc::new();
    let junk = b"{}\"#=/*";
    for n in 0..2000 {
        let mut m = seed.clone();
        let edits = 1 + (rng.next_u32() % 6) as i32;
        let mut e = 0;
        while e < edits && !m.is_empty() {
            let at = rng.next_u32() as usize % m.len();
            match rng.next_u32() % 4 {
                0 => m[at] = (rng.next_u32() & 0xFF) as u8,
                1 => {
                    let k = (rng.next_u32() % 12) as usize;
                    let end = (at + k).min(m.len());
                    m.drain(at..end);
                }
                2 => {
                    let k = (rng.next_u32() % 6) as usize;
                    let ch = junk[(rng.next_u32() % 7) as usize];
                    m.splice(at..at, std::iter::repeat_n(ch, k));
                }
                _ => {
                    m.splice(at..at, b"min=nan max=-inf height=1e39 ".iter().copied());
                }
            }
            e += 1;
        }
        let ok = load_vui_from_memory(&String::from_utf8_lossy(&m), &mut doc).is_ok();
        assert_eq!(ok, doc.loaded());
        if ok && n % 20 == 0 {
            tick(&mut c, &mut |ctx| in_window(ctx, &mut |ctx| ctx.render_vui(&mut doc, &mut ui)));
        }
    }
    assert!(value.get().is_finite());
}

// ---------------------------------------------------------------------------
// van facade, van_kit and the settings object
// ---------------------------------------------------------------------------

#[test]
fn portsb_van_facade_scopes_responses_and_layout() {
    
    use crate::van::{self, ButtonOpts, WindowOpts};
    use crate::widgets::extras_1x::Tags;
    use crate::widgets::touch::SwipeAction;
    let mut c = b_ctx();
    let (mut vsync, mut flag, mut open_acc, mut refreshing) = (false, true, true, false);
    let (mut volume, mut lo, mut hi, mut split_a, mut split_b) = (30.0f32, 1.0f32, 2.0f32, 100.0f32, 100.0f32);
    let (mut count, mut choice, mut stars, mut radio_value) = (2i32, 0i32, 3i32, 0i32);
    let clicks = Cell::new(0);
    let mut name = String::from("van");
    let mut query = String::new();
    let mut tint = Vec4::new(1.0, 0.5, 0.25, 1.0);
    let mut solid = Color::rgba(10, 20, 30, 255);
    let mut tags = Tags::default();
    let items = ["One", "Two", "Three"];
    let auto = AUTO;
    let mut ui = |c: &mut Context| {
        {
            let mut w = van::window_with(c, "Facade", WindowOpts { size: Vec2::new(700.0, 600.0), pos: Vec2::new(5.0, 5.0), has_pos: true, cond: Cond::Always,
                                                              ..WindowOpts::default() });
            if w.is_open() {
                let c: &mut Context = &mut w;
                van::heading(c, "Basics");
                van::row(c, |c| {
                    let _ = van::button_with(c, "Save", ButtonOpts { primary: true, tooltip: Some("Save it"), ..ButtonOpts::default() })
                        .on_click(|| clicks.set(clicks.get() + 1));
                    let _ = van::button_with(c, "Off", ButtonOpts { disabled: true, ..ButtonOpts::default() });
                    let _ = van::small_button(c, "s").on_hover(c, || {});
                    van::column(c, |c| {
                        van::text(c, "a");
                        van::text_disabled(c, "b");
                        van::bullet(c, "c");
                    });
                });
                let _ = van::checkbox(c, "V-Sync", &mut vsync);
                let _ = van::slider(c, "Volume", &mut volume, 0.0, 100.0).on_change(|| {});
                let _ = van::slider(c, "Count", &mut count, 0, 10);
                let _ = van::drag(c, "Drag", &mut volume, 1.0, 0.0, 0.0);
                let _ = van::drag(c, "DragI", &mut count, 1.0, 0, 0);
                let _ = van::input(c, "In", &mut volume);
                let _ = van::input(c, "InI", &mut count);
                let _ = van::input_text(c, "Name", &mut name);
                let _ = van::color_edit(c, "Tint", &mut tint);
                let _ = van::color_edit(c, "Solid", &mut solid);
                let _ = van::combo_items(c, "Items", &mut choice, &items);
                let _ = van::combo_zero_separated(c, "Zero", &mut choice, "A\0B\0C\0");
                let _ = van::combo_zero_separated(c, "Null", &mut choice, ""); // C++: a null list
                let _ = van::radio(c, "R0", &mut radio_value, 0);
                let _ = van::selectable(c, "Sel");
                let _ = van::selectable_toggle(c, "Sel2", &mut flag);
                van::text_colored(c, tint, "tinted");
                van::grid(c, 3, 7, |c, i| {
                    let mut pushed = van::id(c, &i);
                    let _ = van::small_button(&mut pushed, "g");
                });
                {
                    let mut t = van::tree(c, "Tree");
                    if t.is_open() {
                        van::text(&mut t, "leaf");
                    }
                }
                {
                    let mut tabs = van::tab_bar(c, "tabs");
                    if tabs.is_open() {
                        let mut one = van::tab(&mut tabs, "One");
                        if one.is_open() {
                            van::text(&mut one, "tab body");
                        }
                    }
                }
                {
                    let mut tb = van::table(c, "tbl", 2);
                    if tb.is_open() {
                        let c: &mut Context = &mut tb;
                        van::table_setup(c, "A");
                        van::table_setup(c, "B");
                        van::table_headers(c);
                        van::table_row(c);
                        if van::table_col(c) {
                            van::text(c, "1");
                        }
                        if van::table_col_index(c, 1) {
                            van::text(c, "2");
                        }
                    }
                }
                {
                    let _zero = van::table(c, "zero", 0); // no columns: closed, nothing to end
                }
                {
                    let mut col = van::style_color(c, StyleColor::Text, tint);
                    let mut var = van::style_var(&mut col, crate::core::style_types::StyleVar::ItemSpacing, Vec2::new(4.0, 4.0));
                    let mut wid = van::item_width(&mut var, 120.0);
                    let mut ind = van::indent(&mut wid);
                    let mut dis = van::disabled(&mut ind);
                    let mut grp = van::group(&mut dis);
                    van::text(&mut grp, "scoped");
                }
                let _ = van::toggle(c, "Toggle", &mut flag);
                let _ = van::segmented(c, "seg", &mut choice, &items);
                let _ = van::chip_with(c, "chip", Some(&mut flag));
                van::badge_with(c, "new", auto);
                let _ = van::breadcrumb(c, &items);
                let _ = van::stepper(c, "Step", &mut count);
                let _ = van::rating(c, "stars", &mut stars);
                let _ = van::search(c, "search", &mut query);
                van::counter(c, "counter", 12.0);
                let _ = van::ripple_button(c, "Ripple");
                let _ = van::elevated_button(c, "Raised");
                let series = [1.0f32, 3.0, 2.0, 5.0, 4.0];
                van::sparkline_with(c, "spark", &series, Vec2::new(80.0, 20.0), auto);
                van::bars_with(c, "bars", &series, Vec2::new(80.0, 30.0), auto);
                van::gauge(c, "gauge", 0.4, 18.0);
                van::spinner(c, "sp");
                van::spinner_dots_with(c, "sd", 0.0, 8, auto);
                van::progress_bar_with(c, "pb", 0.5, Vec2::new(-1.0, 0.0), None);
                van::skeleton(c, Vec2::new(60.0, 10.0));
                let check = van::find_icon(c, "check");
                van::icon_with(c, check, 0.0, auto);
                let close = van::find_icon(c, "close");
                let _ = van::icon_button(c, "ib", close);
                let _ = van::copy_button(c, "copy", "text");
                van::kbd(c, "Ctrl+S");
                van::avatar_with(c, "Ada Lovelace", 0.0, crate::core::types::TextureId::NONE, Color::rgba(0, 0, 0, 0));
                let _ = van::empty_state_with(c, "Nothing here", "Add an item", "Add");
                let _ = van::password_input(c, "Secret", &mut query);
                van::key_value_with(c, "Key", "Value", 80.0);
                van::divider_text(c, "Divider");
                van::rolling_number(c, "roll", 123.0);
                let _ = van::range_slider(c, "Range", &mut lo, &mut hi, 0.0, 10.0);
                let _ = van::tag_input(c, "tags", &mut tags);
                van::stat_card(c, "Users", "1,204", 3.5);
                let _ = van::highlight_match(c, "needle in hay", "needle");
                {
                    let mut cached = van::cached(c, "cache");
                    if cached.is_open() {
                        van::text(&mut cached, "cached");
                    }
                }
                {
                    let mut lazy = van::lazy_with(c, "lazy", 40.0);
                    if lazy.is_open() {
                        van::text(&mut lazy, "lazy");
                    }
                }
                {
                    let mut ah = van::auto_height(c, "auto");
                    van::text(&mut ah, "auto height");
                }
                {
                    let mut swap = van::loading_swap(c, "swap", true);
                    if swap.is_open() {
                        van::text(&mut swap, "ready");
                    }
                }
                van::virtual_list(c, 1000, 18.0, |c, i| c.text(format!("row {i}")));
                {
                    let mut a = van::appear(c, "appear", &crate::anim::motion::TransitionParams::default());
                    let mut g = van::glide_with(&mut a, "3", 0.2);
                    van::text(&mut g, "moving");
                }
                let _ = van::pull_to_refresh(c, "pull", &mut refreshing);
                let _ = van::swipe_row(c, "swipe", SwipeAction::default(), SwipeAction::default(), |c| van::text(c, "row"));
                let _ = van::long_pressed(c);
                {
                    let mut f = van::form_with(c, "form", 100.0);
                    if f.is_open() {
                        van::form_row(&mut f, "Field");
                        let invalid = !van::valid_not_empty(&name);
                        let mut bad = van::invalid_if(&mut f, invalid);
                        let _ = van::input_text(&mut bad, "##f", &mut name);
                        van::field_hint(&mut bad, "hint");
                    }
                }
                let _ = van::splitter_with(c, "split", true, 6.0, &mut split_a, &mut split_b, 0.0, 0.0);
                {
                    let mut acc = van::accordion(c, "More", &mut open_acc);
                    if acc.is_open() {
                        van::text(&mut acc, "inside");
                    }
                }
                {
                    let mut pg = van::property_grid(c, "props");
                    if pg.is_open() {
                        let c: &mut Context = &mut pg;
                        let _ = van::property(c, "Float", &mut volume);
                        let _ = van::property(c, "Int", &mut count);
                        let _ = van::property(c, "Bool", &mut vsync);
                        let _ = van::property(c, "Color", &mut tint);
                        let _ = van::property(c, "Text", &mut name);
                        let _ = van::property_combo(c, "Combo", &mut choice, &items);
                    }
                }
                van::markdown(c, "# Title\nSome *text*");
                van::rich_text(c, "<b>bold</b> plain");
                {
                    let mut p = van::plot(c, "plot", Vec2::new(160.0, 60.0), 0.0, 4.0, 0.0, 6.0);
                    if p.is_open() {
                        van::plot_values_with(&mut p, "v", &series, auto);
                        van::plot_hline_with(&mut p, 3.0, auto);
                    }
                }
                van::perf_hud_contents(c);
                assert!(!van::format_bytes_with(2048.0, true, 1).is_empty() && !van::relative_time(90.0).is_empty());
            }
        }
        {
            let _ = van::menu(c, "outside a menu bar"); // closed scopes end nothing
        }
        {
            let _ = van::popup(c, "no such popup");
        }
        {
            let _ = van::modal(c, "no such modal");
        }
        {
            let _ = van::tab(c, "outside a tab bar");
        }
        van::toast_info(c, "hello");
        van::toast_error(c, ""); // C++: a null message
    };
    for _ in 0..4 {
        tick(&mut c, &mut ui);
    }
    assert!(total_vertices(&c) > 500);
    assert_eq!(clicks.get(), 0);
    assert_eq!(van::value_or(&Ok::<i32, String>(7), 0), 7);
    let mut seen = 0;
    let _ = van::on_value(&Ok::<i32, String>(5), |v| seen = *v);
    assert_eq!(seen, 5);

    // A row left open by a panic still unwinds its layout frame and group.
    tick(&mut c, &mut |ctx| {
        let mut w = van::window(ctx, "Throws");
        if w.is_open() {
            let c: &mut Context = &mut w;
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                van::row(c, |c| {
                    van::text(c, "before");
                    std::panic::panic_any(1);
                });
            }));
            assert!(r.is_err());
            for _ in 0..40 {
                van::lay_push(true); // deeper than the stack: counted, not written
            }
            for _ in 0..45 {
                van::lay_pop();
            }
            van::text(c, "after");
        }
    });
    assert!(total_vertices(&c) > 0);
}

#[test]
fn portsb_settings_object_and_kit() {
    use crate::util::objects::{Settings, SettingsBinding};
    let mut cfg = Settings::default();
    assert!(cfg.parse("; comment\nname = Ada\n[audio]\nvolume = 0.75\nmuted=yes\n[video]\nwidth=1920\ntint = 1, 0.5 ,0.25,1\n\
                       bad line\n=novalue\nnan=nan\n"));
    assert_eq!(cfg.get("name", ""), "Ada");
    near(cfg.get_float("audio.volume", 0.0), 0.75, 1e-6);
    assert!(cfg.get_bool("audio.muted", false) && !cfg.get_bool("missing", false) && cfg.get_bool("missing", true));
    assert_eq!(cfg.get_int("video.width", 0), 1920);
    assert_eq!(cfg.get_int("name", 5), 5); // not a number: the default
    near(cfg.get_float("nan", 2.0), 2.0, 1e-6);
    let tint = cfg.get_color("video.tint", Vec4::new(0.0, 0.0, 0.0, 0.0));
    near(tint.y, 0.5, 1e-6);
    near(cfg.get_color("name", Vec4::new(9.0, 9.0, 9.0, 9.0)).x, 9.0, 1e-6);

    let width = Rc::new(Cell::new(0i32));
    let volume = Rc::new(Cell::new(0.0f32));
    let muted = Rc::new(Cell::new(false));
    let untouched = Rc::new(Cell::new(true));
    let color = Rc::new(Cell::new(Vec4::new(0.0, 0.0, 0.0, 0.0)));
    cfg.bind("video.width", SettingsBinding::Int(width.clone()));
    cfg.bind("audio.volume", SettingsBinding::Float(volume.clone()));
    cfg.bind("audio.muted", SettingsBinding::Bool(muted.clone()));
    cfg.bind("video.tint", SettingsBinding::Color(color.clone()));
    cfg.bind("not.in.file", SettingsBinding::Bool(untouched.clone()));
    cfg.bind("", SettingsBinding::Int(width.clone()));
    // (C++ also binds a null pointer: no Rust form.)
    cfg.pull();
    assert!(width.get() == 1920 && muted.get() && untouched.get());
    near(volume.get(), 0.75, 1e-6);
    near(color.get().z, 0.25, 1e-6);
    width.set(1280);
    volume.set(K_NAN);
    cfg.push();
    assert_eq!(cfg.get_int("video.width", 0), 1280);
    near(cfg.get_float("audio.volume", 0.5), 0.5, 1e-6); // NaN never comes back out

    let path = temp_path("settings.ini");
    assert!(cfg.save(&path));
    let mut loaded = Settings::default();
    assert!(loaded.load(&path));
    assert_eq!(loaded.get_int("video.width", 0), 1280);
    assert_eq!(loaded.size(), cfg.size());
    let _ = std::fs::remove_file(&path);
    assert!(!loaded.load(&path) && !cfg.save("") && !cfg.save("/no-such-dir-vangui/s.ini"));
    assert!(!cfg.parse(&"x".repeat(Settings::MAX_BYTES + 1)));
    assert_eq!(cfg.get_int("video.width", 0), 1280); // a refused parse leaves the store alone

    let mut rng = Mt19937::new(5);
    let seed = format!("{}[sec]\nk=v\n", cfg.dump()).into_bytes();
    let junk = b"[]=\n,;";
    for _ in 0..1000 {
        let mut m = seed.clone();
        let mut e = 0;
        while e < 4 && !m.is_empty() {
            let at = rng.next_u32() as usize % m.len();
            if rng.next_u32() % 2 != 0 {
                m[at] = (rng.next_u32() & 0xFF) as u8;
            } else {
                let k = (rng.next_u32() % 8) as usize;
                let ch = junk[(rng.next_u32() % 6) as usize];
                m.splice(at..at, std::iter::repeat_n(ch, k));
            }
            e += 1;
        }
        let mut fuzz = Settings::default();
        let _ = fuzz.parse(&String::from_utf8_lossy(&m));
        fuzz.bind("video.width", SettingsBinding::Int(width.clone()));
        fuzz.bind("video.tint", SettingsBinding::Color(color.clone()));
        fuzz.pull();
        assert!(color.get().x.is_finite() && color.get().w.is_finite());
    }

    use crate::style::engine::{theme_generate_tokens, ThemeToken};
    let a = crate::van_kit::generate_theme(Color::rgba(86, 140, 255, 255), true);
    let b = theme_generate_tokens(Color::rgba(86, 140, 255, 255), true);
    assert!(a[ThemeToken::Primary] == b[ThemeToken::Primary] && a[ThemeToken::Background] == b[ThemeToken::Background]);
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

#[test]
fn portsb_gallery_every_section_draws() {
    use crate::app::gallery::{get_gallery_section_name, is_gallery_section_available, GallerySection};
    let mut c = b_ctx();
    let sections = [
        GallerySection::Loading,
        GallerySection::Motion,
        GallerySection::Effects,
        GallerySection::Vector,
        GallerySection::Icons,
        GallerySection::Feedback,
        GallerySection::Everyday,
        GallerySection::Touch,
        GallerySection::Gizmo,
    ];
    assert_eq!(sections.len(), GallerySection::Count as usize);
    for section in sections {
        assert!(is_gallery_section_available(section));
        assert!(!get_gallery_section_name(section).is_empty());
        let mut drawn = false;
        for _ in 0..4 {
            tick(&mut c, &mut |ctx| in_window_sized(ctx, Vec2::new(760.0, 640.0), &mut |ctx| drawn = ctx.show_gallery_section(section)));
        }
        assert!(drawn);
        assert!(total_vertices(&c) > 100);
    }
    // (C++ also tries sections 99 and -1; Count is the one out-of-range value Rust can hold.)
    let bad = GallerySection::Count;
    assert!(!is_gallery_section_available(bad) && get_gallery_section_name(bad).is_empty());
    tick(&mut c, &mut |ctx| {
        let _ = ctx.show_gallery_section(GallerySection::Icons); // outside begin/end: the fallback window takes it
        in_window(ctx, &mut |ctx| assert!(!ctx.show_gallery_section(bad)));
    });
    let mut open = true;
    for _ in 0..6 {
        tick(&mut c, &mut |ctx| {
            ctx.show_enhance_gallery_with(Some(&mut open));
            crate::van::gallery_with(ctx, Some(&mut open));
        });
    }
    assert!(total_vertices(&c) > 200);
    open = false;
    tick(&mut c, &mut |ctx| ctx.show_enhance_gallery_with(Some(&mut open)));
    c.clear_notifications();
}

#[test]
fn portsb_small_core_helpers() {
    use crate::util::objects::{OnceUponAFrame, TextBuffer};
    let mut c = b_ctx();
    let once = OnceUponAFrame::new();
    let mut hits = 0;
    let mut ft_flags = 0u32;
    let mut edited = true;
    for _ in 0..3 {
        tick(&mut c, &mut |ctx| {
            for _ in 0..5 {
                if once.test(ctx) {
                    hits += 1;
                }
            }
            in_window(ctx, &mut |ctx| edited = ctx.debug_edit_font_loader_flags(&mut ft_flags));
        });
    }
    assert_eq!(hits, 3); // once per frame
    assert!(!edited && ft_flags == 0);

    let mut buf = TextBuffer::default();
    assert!(buf.empty());
    buf.appendf(format_args!("{}-{}", 7, "seven"));
    buf.append("!");
    // (C++ also calls appendf(nullptr): no Rust form.)
    assert_eq!(buf.view(), "7-seven!");
    buf.appendf(format_args!("{}", "x".repeat(5000))); // longer than any stack buffer
    assert_eq!(buf.size(), 5008);
    buf.clear();
    assert_eq!(buf.size(), 0);
}

#[test]
fn portsb_markdown_links_are_clickable() {
    let mut c = b_ctx();
    let mut opened: Vec<String> = Vec::new();
    let at = Cell::new(Vec2::ZERO);
    let doc = "[docs](https://example.com/docs) and plain text";
    let ui = |ctx: &mut Context, opened: &mut Vec<String>| {
        in_window(ctx, &mut |ctx| {
            at.set(ctx.get_cursor_screen_pos());
            ctx.markdown_with_links(doc, &mut |_c: &mut Context, url: &str| opened.push(url.to_owned()), 0.0);
        })
    };
    tick(&mut c, &mut |ctx| ui(ctx, &mut opened));
    let p = at.get();
    click3(&mut c, Vec2::new(p.x + 6.0, p.y + 6.0), &mut |ctx| ui(ctx, &mut opened)); // on the word "docs"
    assert_eq!(opened.len(), 1);
    if !opened.is_empty() {
        assert_eq!(opened[0], "https://example.com/docs");
    }
    click3(&mut c, Vec2::new(p.x + 300.0, p.y + 6.0), &mut |ctx| ui(ctx, &mut opened)); // on nothing
    assert_eq!(opened.len(), 1);

    // Hostile targets are passed through as bounded data.
    let huge = format!("[x]({}) [y]() [z](%s%n) [unclosed](", "u".repeat(100_000));
    let mut longest = 0usize;
    let hostile = |ctx: &mut Context, longest: &mut usize| {
        in_window(ctx, &mut |ctx| {
            at.set(ctx.get_cursor_screen_pos());
            ctx.markdown_with_links(&huge, &mut |_c: &mut Context, url: &str| *longest = (*longest).max(url.len()), 0.0);
            ctx.markdown(&huge); // (C++: an empty link callback)
        })
    };
    tick(&mut c, &mut |ctx| hostile(ctx, &mut longest));
    let p = at.get();
    click3(&mut c, Vec2::new(p.x + 3.0, p.y + 6.0), &mut |ctx| hostile(ctx, &mut longest));
    assert!(longest <= 2048);
}
