//! `MediaFoundationVideo` (src/win32/media.rs) on the MP4 the media reference tool
//! made with Windows' H.264 and AAC encoders (tests/media/h264_aac.mp4):
//! 160 x 96, 15 fps, 30 frames of the synthetic pattern regenerated below,
//! and a stereo tone (440 Hz left, 660 Hz right). Skips when this Windows has
//! no Media Foundation.

#![cfg(windows)]

use vangui::video::{VideoPlayer, VideoSource};
use vangui::backends::win32::MediaFoundationVideo;

/// The frame `synth_frame()` of the media reference program encodes.
fn synth(w: u32, h: u32, t: u32) -> Vec<u8> {
    let mut o = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            o.extend_from_slice(&[((x * 2 + t * 6) & 255) as u8, ((y * 3 + t * 2) & 255) as u8, ((x + y + 64) & 255) as u8, 255]);
        }
    }
    o
}

/// Checks that `frame` is synthetic frame `t`: close to it (H.264 at 4:2:0
/// blurs the pattern's sharp wrap-around edges, so ~25-32 dB) and clearly
/// closer to it than to its neighbours, which identifies the frame.
fn assert_is_frame(frame: &[u8], t: u32, what: &str) {
    let own = psnr(frame, &synth(160, 96, t));
    assert!(own > 24.0, "{what}: {own:.1} dB against frame {t}");
    for other in [t.wrapping_sub(1), t + 1] {
        if other < 30 {
            let near = psnr(frame, &synth(160, 96, other));
            assert!(own > near + 3.0, "{what}: frame {t} {own:.1} dB, frame {other} {near:.1} dB");
        }
    }
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let (mut se, mut n) = (0f64, 0f64);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for k in 0..3 {
            let d = pa[k] as f64 - pb[k] as f64;
            se += d * d;
            n += 1.0;
        }
    }
    10.0 * (255.0 * 255.0 / (se / n).max(1e-9)).log10()
}

/// Energy of `freq` in a channel (Goertzel), relative to the channel's total.
fn tone_share(pcm: &[f32], channels: usize, channel: usize, rate: f64, freq: f64) -> f64 {
    let x: Vec<f64> = pcm.iter().skip(channel).step_by(channels).map(|&v| v as f64).collect();
    let w = 2.0 * std::f64::consts::PI * freq / rate;
    let (mut s1, mut s2) = (0.0, 0.0);
    for &v in &x {
        let s = v + 2.0 * w.cos() * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let power = s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2;
    let total: f64 = x.iter().map(|v| v * v).sum::<f64>() * x.len() as f64 / 2.0;
    power / total
}

#[test]
fn h264_mp4_plays_through_media_foundation() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/media/h264_aac.mp4");
    let source = match MediaFoundationVideo::open(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let info = source.info();
    assert_eq!((info.width, info.height, info.fps, info.frame_count), (160, 96, 15.0, 30));
    assert!(info.has_audio);

    let mut p = VideoPlayer::new();
    p.open_source(Box::new(source)).unwrap();
    assert!(p.is_open());
    for i in 0..30u32 {
        p.seek((i as f64 + 0.5) / 15.0);
        assert_eq!(p.frame_index(), i);
        assert_is_frame(&p.frame().rgba, i, "in order");
    }
    // Jumps back and forth land on the right frames (the reader repositions
    // before the key frame and decodes forward).
    for i in [20u32, 3, 29, 0, 15, 16, 2] {
        p.seek((i as f64 + 0.5) / 15.0);
        assert_eq!(p.frame_index(), i);
        assert_is_frame(&p.frame().rgba, i, "after a jump");
    }
    // Playing through the end loops.
    p.seek(0.0);
    p.play();
    for _ in 0..40 {
        p.update(1.0 / 15.0);
    }
    assert!(p.playing() && p.frame_index() < 30);

    let clip = p.audio_clip().clone();
    assert_eq!((clip.sample_rate, clip.channels), (44100, 2));
    assert!((clip.frames as i64 - 88200).abs() < 4096, "{} frames", clip.frames);
    let pcm = clip.pcm.as_deref().unwrap();
    let (l440, l660) = (tone_share(pcm, 2, 0, 44100.0, 440.0), tone_share(pcm, 2, 0, 44100.0, 660.0));
    let (r440, r660) = (tone_share(pcm, 2, 1, 44100.0, 440.0), tone_share(pcm, 2, 1, 44100.0, 660.0));
    assert!(l440 > 0.5 && l660 < 0.05, "left: 440 Hz {l440:.3}, 660 Hz {l660:.3}");
    assert!(r660 > 0.5 && r440 < 0.05, "right: 440 Hz {r440:.3}, 660 Hz {r660:.3}");
}

#[test]
fn missing_and_unreadable_files_are_errors() {
    assert!(MediaFoundationVideo::open("no such file.mp4").is_err());
    let not_video = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/media/reference.txt");
    assert!(MediaFoundationVideo::open(not_video).is_err());
}
