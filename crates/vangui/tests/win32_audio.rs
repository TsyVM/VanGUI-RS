//! The waveOut audio device ([`AudioDeviceWin32`]) on the machine's default
//! output: the mixing thread must pull the context's mixer in real time. The
//! clip is silent, so nothing is heard. Skipped when there is no output device.
//! (The C++ tree has no test for `vg_audio_win32.h`; this one exercises every
//! public call of the port.)

#![cfg(windows)]

use std::thread::sleep;
use std::time::{Duration, Instant};

use vangui::audio::audio_make_clip;
use vangui::Context;
use vangui::backends::win32::audio::AudioDeviceWin32;

#[test]
fn waveout_device_plays_the_mixer() {
    let mut ctx = Context::new();
    let mut dev = AudioDeviceWin32::default();
    // Unusable formats are refused without touching the device.
    assert!(!dev.open(ctx.audio_mixer(), 48000, 0, 1024));
    assert!(!dev.open(ctx.audio_mixer(), 48000, 3, 1024));
    assert!(!dev.open(ctx.audio_mixer(), 4000, 2, 1024));
    assert!(!dev.open(ctx.audio_mixer(), 400_000, 2, 1024));
    assert!(!dev.is_open());
    if !dev.open(ctx.audio_mixer(), 48000, 2, 512) {
        println!("SKIP: no audio output device");
        return;
    }
    assert!(dev.is_open());
    assert_eq!(dev.sample_rate(), 48000);

    // 0.15 s of silence: the device thread mixes it to the end on its own.
    let clip = audio_make_clip(vec![0.0; 7200 * 2], 2, 48000);
    let voice = ctx.audio_play(&clip);
    assert!(ctx.audio_is_playing(voice));
    let start = Instant::now();
    let mut saw_progress = false;
    while ctx.audio_is_playing(voice) && start.elapsed() < Duration::from_secs(5) {
        saw_progress |= ctx.audio_voice_position(voice) > 0.0;
        sleep(Duration::from_millis(5));
    }
    assert!(!ctx.audio_is_playing(voice), "the device thread never played the voice to its end");
    assert!(saw_progress || start.elapsed() < Duration::from_millis(400), "the voice never advanced while playing");
    println!("waveOut: 0.15 s voice finished after {:.0} ms, {} underrun(s)", start.elapsed().as_secs_f64() * 1000.0, dev.underruns());

    // A looping voice keeps playing until stopped; closing stops the pull.
    let looped = ctx.audio_play_with(&clip, 1.0, 0.0, true);
    sleep(Duration::from_millis(300));
    assert!(ctx.audio_is_playing(looped));
    dev.close();
    assert!(!dev.is_open());
    let pos = ctx.audio_voice_position(looped);
    sleep(Duration::from_millis(100));
    assert_eq!(ctx.audio_voice_position(looped), pos, "a closed device still mixes");
    dev.close(); // idempotent

    // Reopen (other format), then drop while open: Drop closes.
    assert!(dev.open(ctx.audio_mixer(), 44100, 1, 256));
    assert_eq!(dev.sample_rate(), 44100);
    sleep(Duration::from_millis(50));
    ctx.audio_stop_all();
    drop(dev);
}
