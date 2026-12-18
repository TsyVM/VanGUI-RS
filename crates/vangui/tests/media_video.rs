//! The video decoders VanGUI-RS writes itself, against Windows. `tests/media`
//! holds JPEG stills, a Motion-JPEG AVI (one frame without its Huffman
//! tables, as Motion-JPEG cameras write them) and an animated GIF, all made
//! with WIC by the media reference tool, with WIC's decode of each JPEG and the
//! composited GIF frames (WIC's decode of every raw GIF frame was checked
//! against what was written when the file was made).

use std::path::PathBuf;

use vangui::video::{decode_gif, decode_jpeg, VideoPlayer};

fn media(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("media").join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The largest channel difference between two RGBA images.
fn largest_difference(ours: &[u8], theirs: &[u8]) -> u8 {
    assert_eq!(ours.len(), theirs.len());
    ours.iter().zip(theirs).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

#[test]
fn jpeg_stills_match_wic() {
    for name in ["jpeg_420", "jpeg_422", "jpeg_444", "jpeg_gray"] {
        let frame = decode_jpeg(&media(&format!("{name}.jpg"))).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((frame.width, frame.height), (70, 46), "{name}");
        assert!(frame.rgba.chunks_exact(4).all(|p| p[3] == 255));
        // Same IDCT, upsampling and colour conversion as WIC: bit for bit.
        assert_eq!(largest_difference(&frame.rgba, &media(&format!("{name}_windows.rgba"))), 0, "{name} differs from WIC");
    }
}

#[test]
fn mjpeg_avi_plays_with_its_audio() {
    let bytes = media("mjpeg_clip.avi");
    let reference = media("mjpeg_clip_windows.rgba");
    let mut p = VideoPlayer::new();
    p.open(&bytes).unwrap();
    let info = p.info();
    assert_eq!((info.width, info.height, info.frame_count, info.fps), (64, 48, 4, 10.0));
    assert!(info.has_audio);
    let frame_bytes = 64 * 48 * 4;
    for i in 0..4u32 {
        p.seek(i as f64 / 10.0 + 0.01);
        assert_eq!(p.frame_index(), i);
        let f = p.frame();
        assert_eq!((f.width, f.height), (64, 48));
        // Frame 1 has no DHT: the standard tables decode it exactly like WIC's own.
        let want = &reference[i as usize * frame_bytes..(i as usize + 1) * frame_bytes];
        assert_eq!(largest_difference(&f.rgba, want), 0, "frame {i} differs from WIC");
    }
    // The 22050 Hz PCM track, whole.
    let clip = p.audio_clip().clone();
    assert_eq!((clip.sample_rate, clip.channels, clip.frames), (22050, 1, 2205 * 4));
}

#[test]
fn animated_gif_composites_like_a_browser() {
    let frames = decode_gif(&media("gif_anim.gif")).unwrap();
    let reference = media("gif_anim_composited.rgba");
    assert_eq!(frames.len(), 4);
    let size = 48 * 40 * 4;
    let delays: Vec<f64> = frames.iter().map(|f| f.1).collect();
    assert_eq!(delays, vec![0.1, 0.2, 0.05, 0.1], "a 0 delay plays as 100 ms");
    for (i, (f, _)) in frames.iter().enumerate() {
        assert_eq!((f.width, f.height), (48, 40));
        assert!(f.rgba == reference[i * size..(i + 1) * size], "frame {i} differs from the composited reference");
    }
    // The player follows the per-frame delays.
    let mut p = VideoPlayer::new();
    p.open_file(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/media/gif_anim.gif")).unwrap();
    assert!((p.duration() - 0.45).abs() < 1e-9);
    for (t, want) in [(0.0, 0), (0.099, 0), (0.1, 1), (0.29, 1), (0.3, 2), (0.349, 2), (0.35, 3), (0.44, 3)] {
        p.seek(t);
        assert_eq!(p.frame_index(), want, "at {t} s");
        assert!(p.frame().rgba == reference[want as usize * size..(want as usize + 1) * size]);
    }
    // Seeking backwards recomposites from the start.
    p.seek(0.0);
    assert!(p.frame().rgba == reference[..size]);
}
