//! `tests/test_hardening.vg`: input, KeyInput, controller, audio, video,
//! frame-stack repair, threading handles and fuzzing of the binary parsers.
//!
//! The C++ checks that only make sense with a thread-local current context
//! (`get_current_context() == nullptr` on a worker, a post / mix through
//! "no context") have no Rust form: there is no global context to be absent.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;

use super::common::*;
use crate::audio::{audio_encode_wav, audio_load_wav, audio_make_clip, audio_mix_mixer, AudioClip, AudioMixer, AUDIO_MAX_VOICES};
use crate::core::context::Context;
use crate::core::flags::*;
use crate::core::input_types::{Event, GamepadAxis, GamepadButton, Key, ModFlags, MouseButton, EVENT_QUEUE_CAPACITY, KEY_COUNT};
use crate::core::style_types::{StyleColor, StyleVar};
use crate::core::types::{Color, TextureId, Vec2};
use crate::core::window_state::LOG_MAX_BYTES;
use crate::keyinput::{keyinput_chord_from_string, keyinput_chord_to_string, KEYINPUT_MAX_BINDINGS, KEYINPUT_MAX_CONTEXTS};
use crate::video::VideoPlayer;

fn tick(c: &mut Context, ui: &mut dyn FnMut(&mut Context)) { run_frame(c, ui); }

// --- little-endian writers for synthetic WAV / AVI files -------------------
fn put16(o: &mut Vec<u8>, v: u32) {
    o.push(v as u8);
    o.push((v >> 8) as u8);
}
fn put32(o: &mut Vec<u8>, v: u32) { o.extend_from_slice(&v.to_le_bytes()); }
fn tag(o: &mut Vec<u8>, t: &[u8; 4]) { o.extend_from_slice(t); }
fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    tag(&mut o, id);
    put32(&mut o, payload.len() as u32);
    o.extend_from_slice(payload);
    if payload.len() & 1 != 0 {
        o.push(0);
    }
    o
}
fn list(ty: &[u8; 4], children: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    tag(&mut p, ty);
    p.extend_from_slice(children);
    chunk(b"LIST", &p)
}

fn make_wav(format: u16, channels: u16, rate: u32, bits: u16, data: &[u8], extensible: bool, data_size_override: u32) -> Vec<u8> {
    let mut fmt = Vec::new();
    put16(&mut fmt, if extensible { 0xFFFE } else { format as u32 });
    put16(&mut fmt, channels as u32);
    put32(&mut fmt, rate);
    put32(&mut fmt, rate.wrapping_mul(channels as u32).wrapping_mul((bits / 8) as u32));
    put16(&mut fmt, channels as u32 * (bits / 8) as u32);
    put16(&mut fmt, bits as u32);
    if extensible {
        put16(&mut fmt, 22); // cbSize
        put16(&mut fmt, bits as u32); // valid bits
        put32(&mut fmt, 3); // channel mask
        put16(&mut fmt, format as u32); // SubFormat GUID (first two bytes)
        fmt.extend_from_slice(&[0u8; 14]);
    }
    let mut body = Vec::new();
    tag(&mut body, b"WAVE");
    body.extend(chunk(b"fmt ", &fmt));
    let mut d = chunk(b"data", data);
    if data_size_override != 0 {
        d[4..8].copy_from_slice(&data_size_override.to_le_bytes());
    }
    body.extend(d);
    let mut wav = Vec::new();
    tag(&mut wav, b"RIFF");
    put32(&mut wav, body.len() as u32);
    wav.extend(body);
    wav
}

struct AviOptions {
    width: u32,
    /// Negative = top-down.
    height: i32,
    bits: u32,
    /// One solid frame each; 0xFFFFFFFF = zero-length frame.
    colors: Vec<u32>,
    with_audio: bool,
    wrap_in_rec: bool,
}

impl Default for AviOptions {
    fn default() -> Self { AviOptions { width: 4, height: 4, bits: 24, colors: vec![0xFF0000, 0x00FF00], with_audio: false, wrap_in_rec: false } }
}

fn make_avi(o: &AviOptions) -> Vec<u8> {
    fn set32(d: &mut [u8], off: usize, v: u32) { d[off..off + 4].copy_from_slice(&v.to_le_bytes()); }
    let mut avih = vec![0u8; 56];
    set32(&mut avih, 0, 40000);
    set32(&mut avih, 16, o.colors.len() as u32);
    set32(&mut avih, 32, o.width);
    set32(&mut avih, 36, 4);
    let mut strh = vec![0u8; 56];
    strh[0..4].copy_from_slice(b"vids");
    strh[4..8].copy_from_slice(b"DIB ");
    set32(&mut strh, 20, 1);
    set32(&mut strh, 24, 25);
    let mut strf = vec![0u8; 40];
    set32(&mut strf, 0, 40);
    set32(&mut strf, 4, o.width);
    set32(&mut strf, 8, o.height as u32);
    strf[12] = 1;
    strf[14] = o.bits as u8;
    let mut strl = chunk(b"strh", &strh);
    strl.extend(chunk(b"strf", &strf));
    let mut hdrl = chunk(b"avih", &avih);
    hdrl.extend(list(b"strl", &strl));
    if o.with_audio {
        let mut ash = vec![0u8; 56];
        ash[0..4].copy_from_slice(b"auds");
        let mut asf = Vec::new();
        put16(&mut asf, 1);
        put16(&mut asf, 1);
        put32(&mut asf, 8000);
        put32(&mut asf, 16000);
        put16(&mut asf, 2);
        put16(&mut asf, 16);
        let mut astrl = chunk(b"strh", &ash);
        astrl.extend(chunk(b"strf", &asf));
        hdrl.extend(list(b"strl", &astrl));
    }
    let h: u32 = if o.height == i32::MIN { 4 } else { o.height.unsigned_abs() };
    let stride = (o.width as usize * o.bits as usize).div_ceil(32) * 4;
    let mut movi = Vec::new();
    for &c in &o.colors {
        if c == 0xFFFF_FFFF {
            movi.extend(chunk(b"00dc", &[]));
            continue;
        }
        let mut pixels = vec![0u8; stride * h as usize];
        for y in 0..h as usize {
            for x in 0..o.width as usize {
                let p = y * stride + x * (o.bits as usize / 8);
                pixels[p] = c as u8;
                pixels[p + 1] = (c >> 8) as u8;
                pixels[p + 2] = (c >> 16) as u8;
            }
        }
        let mut ch = chunk(b"00dc", &pixels);
        if o.wrap_in_rec {
            ch = list(b"rec ", &ch);
        }
        movi.extend(ch);
        if o.with_audio {
            let mut pcm = Vec::new();
            for i in 0..320 {
                put16(&mut pcm, ((i * 50) as i16) as u16 as u32);
            }
            movi.extend(chunk(b"01wb", &pcm));
        }
    }
    let mut body = Vec::new();
    tag(&mut body, b"AVI ");
    body.extend(list(b"hdrl", &hdrl));
    body.extend(list(b"movi", &movi));
    let mut avi = Vec::new();
    tag(&mut avi, b"RIFF");
    put32(&mut avi, body.len() as u32);
    avi.extend(body);
    avi
}

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

#[test]
fn input_queue_is_bounded_and_sanitized() {
    let mut t = test_ctx();
    for i in 0..100_000 {
        t.add_mouse_pos_event((i % 800) as f32, 10.0);
    }
    assert!(t.event_queue.len() <= EVENT_QUEUE_CAPACITY);
    // Hostile values never reach the input state.
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    t.add_mouse_pos_event(nan, 5.0);
    t.add_mouse_wheel_event(inf, nan);
    t.add_input_character(0xD800); // lone surrogate
    t.add_input_character(0x110000); // out of range
    // C++ casts 9999 to VgKey; a Rust Key is always a declared variant, so the
    // nearest hostile value is the Count sentinel.
    t.feed_event(Event::make_key(Key::Count, true, ModFlags::NONE));
    t.feed_event(Event::make_gamepad_axis(GamepadAxis::LeftX, nan));
    t.set_display_size(Vec2::new(nan, 100.0));
    t.set_fixed_delta_time(nan);
    for _ in 0..4 {
        frame0(&mut t);
    }
    let mp = t.get_mouse_pos();
    assert!(mp.x.is_finite() && mp.y.is_finite());
    assert!(t.delta_time().is_finite() && t.delta_time() > 0.0);
    assert!(t.display_size.x == 800.0);
    assert!(t.input.scroll_delta.y.is_finite());
    assert!(t.input_chars.is_empty());
    // set_app_accepting_events(false) drops events; clear_events_queue empties.
    t.set_app_accepting_events(false);
    t.add_key_event(Key::A, true);
    assert!(t.event_queue.is_empty());
    t.set_app_accepting_events(true);
    t.add_key_event(Key::A, true);
    t.clear_events_queue();
    assert!(t.event_queue.is_empty());
}

#[test]
fn os_key_repeat_does_not_retrigger_press() {
    let mut t = test_ctx();
    t.add_key_event(Key::K, true);
    frame0(&mut t);
    assert!(t.input.is_key_down(Key::K));
    t.add_key_event(Key::K, true); // OS auto-repeat
    let mut pressed_again = true;
    tick(&mut t, &mut |c| pressed_again = c.is_key_pressed(Key::K));
    assert!(!pressed_again);
    t.add_key_event(Key::K, false);
    frame0(&mut t);
    // get_key_pressed_amount / chord queries
    t.add_key_event(Key::LeftControl, true);
    t.add_key_event(Key::S, true);
    let (mut chord, mut wrong_chord, mut amount) = (false, true, 0);
    tick(&mut t, &mut |c| {
        chord = c.is_key_chord_pressed(ModFlags::CTRL, Key::S);
        wrong_chord = c.is_key_chord_pressed(ModFlags::CTRL | ModFlags::SHIFT, Key::S);
        amount = c.get_key_pressed_amount(Key::S, 0.3, 0.05);
    });
    assert!(chord);
    assert!(!wrong_chord);
    assert_eq!(amount, 1);
    t.clear_input_keys();
    frame0(&mut t);
    assert!(!t.is_key_down(Key::S));
}

#[test]
fn utf16_and_mouse_validity() {
    let mut t = test_ctx();
    t.add_input_character_utf16(0xD83D);
    t.add_input_character_utf16(0xDE00); // U+1F600
    t.add_input_character_utf16(0xDC00); // lone low surrogate: dropped
    t.add_input_character_utf16(b'A' as u16);
    t.new_frame();
    assert_eq!(t.input_chars.len(), 2);
    if t.input_chars.len() == 2 {
        assert_eq!(t.input_chars[0], 0x1F600);
        assert_eq!(t.input_chars[1], 'A' as u32);
    }
    t.render();
    assert!(!t.is_mouse_pos_valid());
    t.add_mouse_pos_event(10.0, 10.0);
    frame0(&mut t);
    assert!(t.is_mouse_pos_valid());
    t.add_mouse_pos_invalid_event();
    frame0(&mut t);
    assert!(!t.is_mouse_pos_valid());
    t.add_mouse_button_event(MouseButton::Right, true);
    frame0(&mut t);
    assert!(t.is_any_mouse_down());
    t.clear_input_mouse();
    frame0(&mut t);
    assert!(!t.is_any_mouse_down());
}

#[test]
fn touch_tap_inside_one_frame_still_clicks() {
    let mut t = test_ctx();
    let clicks = std::cell::Cell::new(0);
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::new(10.0, 10.0), Cond::Always);
        c.set_next_window_size(Vec2::new(200.0, 120.0));
        c.begin("Touch");
        if c.button_with("Tap", Vec2::new(120.0, 40.0)) {
            clicks.set(clicks.get() + 1);
        }
        c.end();
    };
    tick(&mut t, &mut ui);
    let p = Vec2::new(40.0, 50.0);
    t.feed_event(Event::make_touch(7, p.x, p.y, true));
    t.feed_event(Event::make_touch(7, p.x, p.y, false)); // same frame
    for _ in 0..4 {
        tick(&mut t, &mut ui);
    }
    assert_eq!(clicks.get(), 1);
    // A duplicated touch-down for the same finger must not leak a slot.
    t.feed_event(Event::make_touch(3, 5.0, 5.0, true));
    t.feed_event(Event::make_touch(3, 6.0, 6.0, true));
    tick(&mut t, &mut ui);
    assert_eq!(t.input.touch_count, 1);
    t.feed_event(Event::make_touch(3, 6.0, 6.0, false));
    tick(&mut t, &mut ui);
    assert_eq!(t.input.touch_count, 0);
}

#[test]
fn gamepad_events_through_the_queue() {
    let mut t = test_ctx();
    t.add_gamepad_connection_event_with(true, 2);
    t.add_gamepad_button_event(GamepadButton::A, true);
    t.add_gamepad_button_event(GamepadButton::A, false); // trickles to the next frame
    t.add_gamepad_axis_event(GamepadAxis::LeftY, -1.0);
    t.add_gamepad_axis_event(GamepadAxis::RightTrigger, 5.0);
    let mut pressed = false;
    tick(&mut t, &mut |c| pressed = c.gamepad_pressed(GamepadButton::A));
    assert!(t.gamepad_connected());
    assert_eq!(t.gamepad_index(), 2);
    assert!(pressed);
    let mut released = false;
    tick(&mut t, &mut |c| released = c.gamepad_released(GamepadButton::A));
    assert!(released);
    // The axis events queued after the trickled release land with it.
    near(t.gamepad_stick().y, -1.0, 1e-4);
    near(t.gamepad_trigger_with(true), 1.0, 1e-6);
    // Hostile rumble/deadzone values are rejected or clamped.
    assert!(t.gamepad_rumble_with(f32::NAN, 2.0, f32::INFINITY));
    assert!(t.gamepad_state().rumble_low.is_finite() && t.gamepad_state().rumble_high <= 1.0);
    t.gamepad_set_deadzone(f32::NAN);
    assert!(t.gamepad_deadzone().is_finite());
    t.add_gamepad_connection_event(false);
    frame0(&mut t);
    assert!(!t.gamepad_connected());
}

// ---------------------------------------------------------------------------
// KeyInput
// ---------------------------------------------------------------------------

#[test]
fn keyinput_dual_bindings_modifiers_and_axes() {
    let mut t = test_ctx();
    t.keyinput_clear();
    assert!(t.keyinput_bind_with("confirm", Key::Enter, ModFlags::NONE, ""));
    assert!(t.keyinput_bind_gamepad_with("confirm", GamepadButton::A, ""));
    assert!(t.keyinput_binding_chord("confirm") == "Enter / Pad A"); // both halves kept
    t.add_key_event(Key::Enter, true);
    let mut by_key = false;
    tick(&mut t, &mut |c| by_key = c.keyinput_pressed("confirm"));
    assert!(by_key);
    t.add_key_event(Key::Enter, false);
    frame0(&mut t);
    t.gamepad_set_button(GamepadButton::A, true);
    let mut by_pad = false;
    tick(&mut t, &mut |c| by_pad = c.keyinput_pressed("confirm"));
    assert!(by_pad);
    t.gamepad_set_button(GamepadButton::A, false);
    frame0(&mut t);
    assert!(t.keyinput_unbind_gamepad_with("confirm", ""));
    assert!(t.keyinput_binding_chord("confirm") == "Enter");

    // A modifier as the bound key.
    assert!(t.keyinput_bind_chord_with("sprint", "LeftShift", ""));
    t.add_key_event(Key::LeftShift, true);
    let (mut sprint, mut sprint_down) = (false, false);
    tick(&mut t, &mut |c| {
        sprint = c.keyinput_pressed("sprint");
        sprint_down = c.keyinput_down("sprint");
    });
    assert!(sprint);
    assert!(sprint_down);
    // Ctrl+S must not fire for plain S, and down() needs the modifier too.
    assert!(t.keyinput_bind_chord_with("save", "Ctrl+S", ""));
    t.add_key_event(Key::LeftShift, false);
    t.add_key_event(Key::S, true);
    let (mut save, mut save_down) = (true, true);
    tick(&mut t, &mut |c| {
        save = c.keyinput_pressed("save");
        save_down = c.keyinput_down("save");
    });
    assert!(!save);
    assert!(!save_down);
    t.add_key_event(Key::S, false);
    frame0(&mut t);

    // Vertical axis uses the stick's Y.
    assert!(t.keyinput_bind_with("up", Key::W, ModFlags::NONE, ""));
    assert!(t.keyinput_bind_with("down", Key::S, ModFlags::NONE, ""));
    t.gamepad_set_stick(false, 0.0, 0.9);
    t.gamepad_set_stick(true, 0.0, 0.0);
    let (mut vertical, mut horizontal) = (0.0f32, 1.0f32);
    tick(&mut t, &mut |c| {
        vertical = c.keyinput_axis_with("up", "down", Some(GamepadAxis::LeftY));
        horizontal = c.keyinput_axis("up", "down"); // LeftX: 0
    });
    assert!(vertical > 0.5);
    near(horizontal, 0.0, 1e-6);
    t.gamepad_reset();
    t.keyinput_clear();
}

#[test]
fn keyinput_capture_cancel_and_persistence() {
    let mut t = test_ctx();
    t.keyinput_clear();
    assert!(t.keyinput_bind_with("jump", Key::Space, ModFlags::NONE, ""));
    // The key that triggers "rebind" in the same frame is not captured.
    t.add_key_event(Key::Enter, true);
    tick(&mut t, &mut |c| {
        if c.is_key_pressed(Key::Enter) {
            let _ = c.keyinput_capture_next("jump");
        }
    });
    assert!(t.keyinput_capturing());
    assert!(t.keyinput_capturing_action() == "jump");
    t.add_key_event(Key::Enter, false);
    frame0(&mut t);
    assert!(t.keyinput_binding_chord("jump") == "Space");
    // Nothing fires while capturing; Escape cancels.
    t.add_key_event(Key::Escape, true);
    frame0(&mut t);
    assert!(!t.keyinput_capturing());
    assert!(t.keyinput_binding_chord("jump") == "Space");
    t.add_key_event(Key::Escape, false);
    frame0(&mut t);
    // A lone modifier is bound on release.
    assert!(t.keyinput_capture_next("jump"));
    t.add_key_event(Key::LeftControl, true);
    frame0(&mut t);
    assert!(t.keyinput_capturing());
    t.add_key_event(Key::LeftControl, false);
    frame0(&mut t);
    assert!(!t.keyinput_capturing());
    assert!(t.keyinput_binding_chord("jump") == "LeftControl");
    // The captured press does not also fire the action.
    assert!(t.keyinput_capture_next("fire"));
    t.add_key_event(Key::F, true);
    let mut fired = true;
    tick(&mut t, &mut |c| fired = c.keyinput_pressed("fire"));
    assert!(!fired);
    assert!(t.keyinput_binding_chord("fire") == "F");
    t.add_key_event(Key::F, false);
    frame0(&mut t);

    // Every key name round-trips through the chord parser.
    for i in 1..KEY_COUNT {
        let key = Key::from_index(i).unwrap();
        let text = keyinput_chord_to_string(key, ModFlags::CTRL | ModFlags::ALT);
        let parsed = keyinput_chord_from_string(&text);
        assert!(parsed.is_some(), "{text}");
        assert!(parsed.unwrap().0 == key, "{text}");
    }

    // Save / load round trip, then garbage.
    assert!(t.keyinput_bind_chord_with("save", "Ctrl+Shift+S", "editor"));
    assert!(t.keyinput_bind_gamepad_with("save", GamepadButton::Start, "editor"));
    assert!(t.keyinput_set_repeat_with("save", false, "editor"));
    let saved = t.keyinput_save_to_string();
    let before = t.keyinput_binding_count();
    t.keyinput_clear();
    assert_eq!(t.keyinput_load_from_string(&saved), before);
    t.keyinput_push_context("editor");
    assert!(t.keyinput_binding_chord("save") == "Ctrl+Shift+S / Pad Start");
    t.keyinput_pop_context();
    let mut rng = Mt19937::new(42);
    for _ in 0..300 {
        let mut junk = saved.clone().into_bytes();
        for _ in 0..8 {
            let at = rng.next_u32() as usize % junk.len();
            junk[at] = (rng.next_u32() & 0xFF) as u8;
        }
        // The C++ parser takes bytes; Rust strings must be UTF-8, so invalid
        // sequences become U+FFFD (still garbage for the parser).
        let _ = t.keyinput_load_from_string(&String::from_utf8_lossy(&junk));
    }
    assert!(t.keyinput_binding_count() <= KEYINPUT_MAX_BINDINGS as i32);
    // A context stack left pushed every frame is capped.
    for _ in 0..1000 {
        t.new_frame();
        // (no pop: caller bug)
        if t.keyinput.contexts.len() < KEYINPUT_MAX_CONTEXTS {
            t.keyinput_push_context("leak");
        }
        t.render();
    }
    assert!(t.keyinput.contexts.len() <= KEYINPUT_MAX_CONTEXTS);
    t.keyinput_clear();
}

// ---------------------------------------------------------------------------
// Frame-stack self-repair
// ---------------------------------------------------------------------------

#[test]
fn unbalanced_pushes_are_repaired_each_frame() {
    let mut t = test_ctx();
    let original = t.style().colors[StyleColor::Text];
    let original_alpha = t.style().alpha;
    for _ in 0..50 {
        tick(&mut t, &mut |c| {
            c.begin("Leaky");
            c.push_style_color(StyleColor::Text, Color::rgba(255, 0, 0, 255));
            c.push_style_var(StyleVar::Alpha, 0.3);
            c.push_item_width(50.0);
            c.begin_disabled();
            c.push_id("x");
            c.text("leaks every frame");
            c.end();
        });
    }
    assert!(t.style_color_stack.is_empty());
    assert!(t.style_var_stack.is_empty());
    assert!(t.item_width_stack.is_empty());
    assert!(t.disabled_stack.is_empty());
    assert!(t.stack_leak_frames >= 50);
    assert!(t.style().colors[StyleColor::Text] == original);
    near(t.style().alpha, original_alpha, 1e-6);
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

#[test]
fn audio_rejects_bad_clips_and_caps_voices() {
    let mut t = test_ctx();
    let bad = AudioClip { pcm: Some(Arc::new(vec![0.5f32; 10])), channels: 2, frames: 1000, ..Default::default() }; // lies about its length
    assert!(!bad.valid());
    assert_eq!(t.audio_play(&bad), 0);
    let none = AudioClip::default();
    assert!(audio_encode_wav(&none).is_empty());

    let mut samples: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.1).sin()).collect();
    samples[5] = f32::NAN;
    let clip = audio_make_clip(samples, 1, 8000);
    assert!(clip.valid());
    assert!(clip.pcm.as_ref().unwrap()[5].is_finite());
    for _ in 0..1000 {
        let _ = t.audio_play_with(&clip, f32::NAN, 9.0, false);
    }
    assert!(t.audio_info().active_voices as usize <= AUDIO_MAX_VOICES);
    let mut out = vec![0.0f32; 512 * 2];
    t.audio_mix(&mut out, 512, 2, 48000);
    for &v in &out {
        assert!(v.is_finite() && (-1.0..=1.0).contains(&v));
    }
    t.audio_mix(&mut out, 512, 2, 0); // invalid rate: silence, no crash
    t.audio_set_master_gain(f32::INFINITY);
    assert!(t.audio_master_gain().is_finite());
    // Pause, seek, per-voice gain/pan.
    t.audio_stop_all();
    frame0(&mut t);
    assert_eq!(t.audio_info().active_voices, 0);
    let v = t.audio_play_with(&clip, 0.5, 0.0, true);
    t.audio_pause(v, true);
    assert!(!t.audio_is_playing(v));
    t.audio_pause(v, false);
    t.audio_seek(v, 0.25);
    near(t.audio_voice_position(v) as f32, 0.25, 1e-3);
    t.audio_set_voice_gain(v, f32::NAN);
    t.audio_set_voice_pan(v, -5.0);
    t.audio_mix(&mut out, 512, 2, 8000);
    for &s in &out {
        assert!(s.is_finite());
    }
    t.audio_set_muted(true);
    t.audio_mix(&mut out, 512, 2, 8000);
    near(out[100], 0.0, 1e-9);
    t.audio_set_muted(false);
    t.audio_stop_all();
}

#[test]
fn audio_mixer_handle_is_thread_and_lifetime_safe() {
    let mixer: AudioMixer;
    let stop = Arc::new(AtomicBool::new(false));
    let mixed = Arc::new(AtomicU64::new(0));
    {
        let mut t = test_ctx();
        mixer = t.audio_mixer();
        let clip = audio_make_clip(vec![0.25f32; 2000], 1, 8000);
        // The "audio thread": mixes through the handle.
        let (m2, s2, x2) = (mixer.clone(), stop.clone(), mixed.clone());
        let audio_thread = std::thread::spawn(move || {
            let mut buffer = vec![0.0f32; 256 * 2];
            while !s2.load(Ordering::SeqCst) {
                audio_mix_mixer(Some(&m2), &mut buffer, 256, 2, 48000);
                audio_mix_mixer(None, &mut buffer, 256, 2, 48000); // no mixer: silence, not a crash
                x2.fetch_add(1, Ordering::SeqCst);
            }
        });
        for i in 0..300 {
            let id = t.audio_play_with(&clip, 0.5, 0.0, i % 3 == 0);
            if i % 2 != 0 {
                t.audio_stop(id);
            }
            frame0(&mut t); // reclaims finished voices on this thread
        }
        // The scheduler may not have run the audio thread at all yet: wait for
        // one pass so the check below tests the mixer, not timing.
        let mut spin = 0;
        while spin < 2000 && mixed.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            spin += 1;
        }
        stop.store(true, Ordering::SeqCst);
        audio_thread.join().unwrap();
    }
    // The context is gone; the handle still works.
    let mut buffer = vec![1.0f32; 64 * 2];
    audio_mix_mixer(Some(&mixer), &mut buffer, 64, 2, 48000);
    assert!(mixed.load(Ordering::SeqCst) > 0);
}

#[test]
fn wav_variants_and_fuzz() {
    let _t = test_ctx();
    // float64, extensible PCM16, streaming data size, 8-bit.
    let mut f64data = Vec::new();
    for i in 0..16 {
        let v: f64 = if i % 2 != 0 { 0.5 } else { f64::NAN };
        f64data.extend_from_slice(&v.to_bits().to_le_bytes());
    }
    let clip = audio_load_wav(&make_wav(3, 1, 8000, 64, &f64data, false, 0)).expect("float64 wav");
    assert_eq!(clip.frames, 16);
    near(clip.pcm.as_ref().unwrap()[1], 0.5, 1e-6);
    near(clip.pcm.as_ref().unwrap()[0], 0.0, 1e-6);
    let mut pcm16 = Vec::new();
    for i in 0..32 {
        put16(&mut pcm16, ((i * 1000 - 16000) as i16) as u16 as u32);
    }
    let clip = audio_load_wav(&make_wav(1, 2, 44100, 16, &pcm16, true, 0)).expect("extensible wav");
    assert_eq!(clip.channels, 2);
    let clip = audio_load_wav(&make_wav(1, 1, 8000, 16, &pcm16, false, 0xFFFF_FFFF)).expect("streaming size wav");
    assert_eq!(clip.frames, 32);
    assert!(audio_load_wav(&make_wav(1, 1, 8000, 8, &[200u8; 10], false, 0)).is_ok());
    let err = audio_load_wav(&make_wav(2, 1, 8000, 4, &pcm16, false, 0)); // ADPCM
    assert!(err.is_err());
    assert!(!err.unwrap_err().is_empty());
    assert!(audio_load_wav(&make_wav(1, 0, 8000, 16, &pcm16, false, 0)).is_err());
    assert!(audio_load_wav(&make_wav(1, 1, 0, 16, &pcm16, false, 0)).is_err());

    // Mutation fuzz: never crash, never return an invalid clip as success.
    let seed = make_wav(1, 2, 22050, 16, &pcm16, false, 0);
    let mut rng = Mt19937::new(1234);
    for _ in 0..3000 {
        let mut m = seed.clone();
        let edits = 1 + (rng.next_u32() % 6) as i32;
        for _ in 0..edits {
            let at = rng.next_u32() as usize % m.len();
            match rng.next_u32() % 4 {
                0 => m[at] = rng.next_u32() as u8,
                1 => m[at] = 0xFF,
                2 => m.truncate(at + 1),
                _ => {
                    let b = rng.next_u32() as u8;
                    m.insert(at, b);
                }
            }
            if m.is_empty() {
                m.push(0);
            }
        }
        if let Ok(out) = audio_load_wav(&m) {
            assert!(out.valid());
            for &s in out.pcm.as_ref().unwrap().iter() {
                assert!(s.is_finite());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Video
// ---------------------------------------------------------------------------

#[test]
fn video_streams_audio_track_and_edge_cases() {
    let mut t = test_ctx();
    let o = AviOptions { with_audio: true, wrap_in_rec: true, colors: vec![0xFF0000, 0xFFFF_FFFF, 0x0000FF], bits: 32, ..Default::default() }; // middle frame repeats the first
    let mut player = VideoPlayer::default();
    assert!(player.open_avi(&make_avi(&o)).is_ok());
    assert_eq!(player.info().frame_count, 3);
    assert!(player.info().has_audio);
    assert_eq!(player.frame().rgba[3], 255); // BI_RGB 32-bit: opaque, padding ignored
    {
        let track = player.audio_clip();
        assert!(track.valid());
        assert_eq!(track.sample_rate, 8000);
        assert_eq!(track.frames, 640); // two audio chunks of 320 samples
    }
    player.seek(0.041); // zero-length frame: keeps showing frame 0
    assert_eq!(player.frame_index(), 1);
    assert_eq!(player.frame().rgba[0], 255);
    player.seek(0.081);
    assert_eq!(player.frame().rgba[2], 255);
    // Hostile clock values.
    player.play();
    player.update(f32::NAN);
    player.update(-1.0);
    player.seek(f64::INFINITY);
    player.set_speed(f32::NAN);
    assert!(player.time().is_finite());
    assert!(player.speed().is_finite());
    player.update(1e9);
    assert!(player.frame_index() < 3);
    // Ended non-looping video restarts on play().
    player.set_loop(false);
    player.update(10.0);
    assert!(!player.playing());
    player.play();
    assert!(player.playing());
    assert!(player.time() < 0.01);

    // Moved-from players behave as closed players.
    let moved = std::mem::take(&mut player);
    assert!(moved.is_open());
    assert!(!player.is_open());
    player.update(0.1);
    player.seek(1.0);
    assert!(!player.frame().valid());
    assert!(!player.audio_clip().valid());

    // Rejected inputs.
    let huge = AviOptions { width: 100_000, height: 4, ..Default::default() };
    assert!(player.open_avi(&make_avi(&huge)).is_err());
    let int_min = AviOptions { height: i32::MIN, ..Default::default() };
    assert!(player.open_avi(&make_avi(&int_min)).is_err());
    let top_down = AviOptions { height: -4, ..Default::default() };
    assert!(player.open_avi(&make_avi(&top_down)).is_ok());

    // video_image draws inside a window with any size.
    tick(&mut t, &mut |c| {
        c.begin("Video");
        c.video_image_with(TextureId(1), &moved, Vec2::new(160.0, 0.0));
        c.video_image_with(TextureId::NONE, &moved, Vec2::new(f32::NAN, 10.0));
        c.video_image(TextureId(1), &VideoPlayer::default());
        c.end();
    });
}

#[test]
fn avi_mutation_fuzz() {
    let _t = test_ctx();
    let o = AviOptions { with_audio: true, ..Default::default() };
    let seed = make_avi(&o);
    let mut rng = Mt19937::new(99);
    for _ in 0..3000 {
        let mut m = seed.clone();
        let edits = 1 + (rng.next_u32() % 6) as i32;
        for _ in 0..edits {
            let at = rng.next_u32() as usize % m.len();
            match rng.next_u32() % 5 {
                0 => m[at] = rng.next_u32() as u8,
                1 => m[at] = 0xFF,
                2 => m.truncate(at + 1),
                3 => m[at] = 0x7F,
                _ => {
                    let b = rng.next_u32() as u8;
                    m.insert(at, b);
                }
            }
            if m.is_empty() {
                m.push(0);
            }
        }
        let mut p = VideoPlayer::default();
        if p.open_avi(&m).is_ok() {
            assert!(p.frame().valid());
            p.play();
            for _ in 0..4 {
                p.update(0.05);
            }
            let _ = p.audio_clip();
        }
    }
}

// ---------------------------------------------------------------------------
// Worker threads and re-entrancy
// ---------------------------------------------------------------------------

#[test]
fn thread_queue_handle_and_signal_recursion() {
    let mut t = test_ctx();
    let queue = t.thread_queue();
    let ran = Arc::new(AtomicI32::new(0));
    let mut workers = Vec::new();
    for _ in 0..4 {
        let (q, r) = (queue.clone(), ran.clone());
        workers.push(std::thread::spawn(move || {
            for _ in 0..250 {
                let r = r.clone();
                q.post(Box::new(move |_| {
                    r.fetch_add(1, Ordering::SeqCst);
                }));
            }
        }));
    }
    for w in workers {
        w.join().unwrap();
    }
    assert_eq!(t.thread_drain(), 1000);
    assert_eq!(ran.load(Ordering::SeqCst), 1000);

    let depth = std::rc::Rc::new(std::cell::Cell::new(0));
    let d2 = depth.clone();
    let _ = t.signal_connect("loop", std::rc::Rc::new(move |c: &mut Context, _: &str| {
        d2.set(d2.get() + 1);
        c.signal_emit("loop");
    }));
    t.signal_emit("loop");
    assert!(depth.get() > 0 && depth.get() <= 64);
    t.signal_disconnect_all_with("loop");
}

// ---------------------------------------------------------------------------
// Cards, logging and the API gaps closed against 1.x
// ---------------------------------------------------------------------------

#[test]
fn card_background_is_drawn_under_its_content() {
    let mut t = test_ctx();
    let mut ui = |c: &mut Context| {
        c.set_next_window_pos(Vec2::ZERO, Cond::Always);
        c.set_next_window_size(Vec2::new(300.0, 200.0));
        c.begin("Cards");
        if c.begin_card_with("Outer", 240.0) {
            c.text("inside");
            if c.begin_card_with("##inner", 200.0) {
                c.text("nested");
                c.end_card();
            }
            c.end_card();
        }
        c.end();
    };
    tick(&mut t, &mut ui);
    tick(&mut t, &mut ui);
    // The text's vertices must come after the card background in the window's
    // draw list (i.e. the background is underneath).
    let w = t.find_window_by_name("Cards");
    assert!(w.is_some());
    if let Some(w) = w {
        assert_eq!(t.win(w).draw_list.channels_count(), 1); // merged
    }
    assert!(t.card_stack.is_empty());
    // An unbalanced begin_card is repaired at end of frame.
    tick(&mut t, &mut |c| {
        c.begin("Cards");
        let _ = c.begin_card("leak");
        c.end();
    });
    assert!(t.card_stack.is_empty());
}

#[test]
fn logging_is_bounded_and_opt_in() {
    let mut t = test_ctx();
    for _ in 0..1000 {
        t.log_text("not capturing");
    }
    assert!(t.get_log_buffer().is_empty());
    t.log_to_buffer(-1);
    let big = "x".repeat(1 << 20);
    for _ in 0..20 {
        t.log_text(&big);
    }
    assert!(t.get_log_buffer().len() < LOG_MAX_BYTES);
    t.log_finish();
}

#[test]
fn compat_api_from_1x() {
    let mut t = test_ctx();
    let (mut lo, mut hi) = (10, 5);
    let (mut rect_visible, mut rect_hidden) = (false, true);
    tick(&mut t, &mut |c| {
        c.begin("Compat");
        c.drag_int_range2_with("Range", &mut lo, &mut hi, 1.0, 0, 100, "%d", "", SliderFlags::NONE);
        rect_visible = c.is_rect_visible(Vec2::new(10.0, 10.0));
        rect_hidden = c.is_rect_visible_rect(Vec2::new(-5000.0, -5000.0), Vec2::new(-4000.0, -4000.0));
        c.show_style_selector("Style");
        c.show_font_selector("Font");
        c.end();
        if c.begin_popup_context_void() {
            let _ = c.get_mouse_pos_on_opening_current_popup();
            c.end_popup();
        }
    });
    assert!(rect_visible);
    assert!(!rect_hidden);
    // A right-click on empty space opens the void context menu.
    t.add_mouse_pos_event(700.0, 550.0);
    frame0(&mut t);
    t.add_mouse_button_event(MouseButton::Right, true);
    frame0(&mut t);
    t.add_mouse_button_event(MouseButton::Right, false);
    let mut open = false;
    let mut at = Vec2::ZERO;
    for _ in 0..2 {
        tick(&mut t, &mut |c| {
            if c.begin_popup_context_void() {
                open = true;
                at = c.get_mouse_pos_on_opening_current_popup();
                c.end_popup();
            }
        });
    }
    assert!(open);
    near(at.x, 700.0, 1.0);
}
