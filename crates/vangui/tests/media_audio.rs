//! The audio decoders VanGUI-RS writes itself, against the codecs that ship
//! with Windows. `tests/media` holds files the media reference tool made with the
//! ACM codecs and Media Foundation encoders, and `reference.txt` describes
//! Windows' decode of each: a hash of its 16-bit samples (IMA / MS ADPCM,
//! mu-law, A-law; FLAC, whose reference is the source itself) or, for MP3, a
//! float WAV of the MP3 Decoder MFT's output (MPEG-1 / 2 / 2.5, mono, stereo,
//! joint stereo with mid/side and intensity, short blocks).

use std::collections::HashMap;
use std::path::PathBuf;

use vangui::audio::{audio_load_wav, AudioClip};

fn media_dir() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("media") }

fn media(name: &str) -> Vec<u8> { std::fs::read(media_dir().join(name)).unwrap_or_else(|e| panic!("tests/media/{name}: {e}")) }

struct Reference {
    rate: u32,
    channels: u32,
    frames: u64,
    hash: String,
}

fn references() -> HashMap<String, Reference> {
    let text = String::from_utf8(media("reference.txt")).unwrap();
    // Audio lines: file rate channels frames hash (the video lines have other shapes).
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() != 5 { return None; }
            Some((f[0].to_string(), Reference { rate: f[1].parse().ok()?, channels: f[2].parse().ok()?, frames: f[3].parse().ok()?, hash: f[4].to_string() }))
        })
        .collect()
}

fn fnv1a64(d: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in d {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The hash of a clip's samples as 16-bit little-endian integers (exact for
/// decoders whose output is 16-bit: sample * 32768 is an integer).
fn int16_hash(clip: &AudioClip) -> String {
    let pcm = clip.pcm.as_deref().unwrap();
    let bytes: Vec<u8> = pcm.iter().flat_map(|&v| {
        let i = v * 32768.0;
        assert_eq!(i.fract(), 0.0, "16-bit decoder output");
        (i as i16).to_le_bytes()
    }).collect();
    format!("{:016x}", fnv1a64(&bytes))
}

fn check_exact(name: &str, clip: &AudioClip, refs: &HashMap<String, Reference>) {
    let r = &refs[name];
    assert_eq!((clip.sample_rate, clip.channels, clip.frames), (r.rate, r.channels, r.frames), "{name}: format / length");
    assert_eq!(int16_hash(clip), r.hash, "{name}: samples differ from Windows' decode");
}

#[test]
fn wav_codecs_match_the_windows_acm() {
    let refs = references();
    for name in ["ima_adpcm_stereo.wav", "ima_adpcm_mono.wav", "ms_adpcm_stereo.wav", "ms_adpcm_mono.wav", "mulaw_mono.wav", "alaw_stereo.wav"] {
        let clip = audio_load_wav(&media(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        check_exact(name, &clip, &refs);
    }
}

#[test]
fn coded_wav_damage_is_an_error_or_shorter_never_a_panic() {
    for name in ["ima_adpcm_stereo.wav", "ms_adpcm_mono.wav", "mulaw_mono.wav"] {
        let bytes = media(name);
        let full = audio_load_wav(&bytes).unwrap().frames;
        for cut in (0..bytes.len()).step_by(97) {
            if let Ok(c) = audio_load_wav(&bytes[..cut]) {
                assert!(c.valid() && c.frames <= full);
            }
        }
        let mut flipped = bytes.clone();
        for i in (60..flipped.len()).step_by(13) {
            flipped[i] ^= 0xA5;
        }
        if let Ok(c) = audio_load_wav(&flipped) {
            assert!(c.valid());
        }
    }
}

#[test]
fn flac_decodes_the_windows_encoder_output_bit_for_bit() {
    use vangui::audio::audio_load_flac;
    let refs = references();
    for name in ["flac_stereo.flac", "flac_mono.flac"] {
        let clip = audio_load_flac(&media(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        check_exact(name, &clip, &refs);
        // ... and equals the source WAV it was encoded from.
        let source = audio_load_wav(&media(&name.replace(".flac", "_source.wav"))).unwrap();
        assert_eq!(clip.pcm, source.pcm, "{name}");
    }
}

#[test]
fn flac_damage_is_an_error_or_silence_never_a_panic() {
    use vangui::audio::audio_load_flac;
    let bytes = media("flac_mono.flac");
    let full = audio_load_flac(&bytes).unwrap();
    for cut in (0..bytes.len()).step_by(61) {
        if let Ok(c) = audio_load_flac(&bytes[..cut]) {
            assert!(c.valid() && c.frames <= full.frames);
        }
    }
    let mut flipped = bytes.clone();
    for i in (200..flipped.len()).step_by(997) {
        flipped[i] ^= 0x5A;
    }
    let c = audio_load_flac(&flipped).unwrap();
    assert_eq!(c.frames, full.frames, "damaged frames keep their length as silence");
}

/// (largest difference, RMS difference, RMS of the reference) between our
/// decode from `offset` and Windows' decode.
fn mp3_error(ours: &[f32], theirs: &[f32], channels: usize, offset: usize) -> (f32, f64, f64) {
    let n = theirs.len().min(ours.len().saturating_sub(offset * channels));
    let (mut max, mut se, mut sr) = (0f32, 0f64, 0f64);
    for i in 0..n {
        let d = ours[offset * channels + i] - theirs[i];
        max = max.max(d.abs());
        se += (d as f64) * (d as f64);
        sr += (theirs[i] as f64) * (theirs[i] as f64);
    }
    (max, (se / n.max(1) as f64).sqrt(), (sr / n.max(1) as f64).sqrt())
}

#[test]
fn mp3_matches_the_windows_decoder() {
    use vangui::audio::audio_load_mp3;
    let refs = media_text_refs();
    for name in ["mp3_stereo_128k.mp3", "mp3_mono_lsf_32k.mp3", "mp3_stereo_48k_160k.mp3", "mp3_mono_32k_48k.mp3", "mp3_mono_8k.mp3",
                 "mp3_joint_44k_96k.mp3", "mp3_joint_lsf_32k.mp3", "mp3_joint_8k_24k.mp3"] {
        let clip = audio_load_mp3(&media(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let win = audio_load_wav(&media(&name.replace(".mp3", "_windows.wav"))).unwrap();
        let (rate, channels, frames) = refs[name];
        assert_eq!((clip.sample_rate, clip.channels, win.frames), (rate, channels, frames), "{name}");
        let ch = channels as usize;
        let (ours, theirs) = (clip.pcm.as_deref().unwrap(), win.pcm.as_deref().unwrap());
        let best = (0..1200).min_by(|&a, &b| {
            let (ea, eb) = (mp3_error(ours, &theirs[..4000.min(theirs.len())], ch, a).1, mp3_error(ours, &theirs[..4000.min(theirs.len())], ch, b).1);
            ea.partial_cmp(&eb).unwrap()
        }).unwrap();
        let (max, rms, level) = mp3_error(ours, theirs, ch, best);
        eprintln!("{name}: {} frames (Windows {}), offset {best}, largest difference {max:.2e}, RMS {rms:.2e} (signal RMS {level:.3})", clip.frames, win.frames);
        // Windows' decoder leaves out the first 528 samples, and its float output
        // is rounded to 16 bits: within one step of it is as close as it can tell.
        assert_eq!(best, 528, "{name}: alignment");
        assert_eq!(clip.frames, win.frames + 528, "{name}: length");
        assert!(max < 3.2e-5 && rms < 2e-5, "{name}: largest difference {max:.2e}, RMS {rms:.2e}");
        assert!(level > 0.1, "{name}: the reference is not silent");
    }
}

/// rate, channels, frames of each MP3 line in reference.txt.
fn media_text_refs() -> HashMap<String, (u32, u32, u64)> {
    let text = String::from_utf8(media("reference.txt")).unwrap();
    text.lines()
        .filter(|l| l.ends_with("windows-float"))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f[0].to_string(), (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap()))
        })
        .collect()
}

#[test]
fn mp3_damage_and_other_containers() {
    use vangui::audio::{audio_load, audio_load_mp3};
    let bytes = media("mp3_joint_44k_96k.mp3");
    let full = audio_load_mp3(&bytes).unwrap();
    // Cut anywhere: an error or fewer frames, never a panic.
    for cut in (0..bytes.len()).step_by(173) {
        if let Ok(c) = audio_load_mp3(&bytes[..cut]) {
            assert!(c.valid() && c.frames <= full.frames);
        }
    }
    // Flipped bytes inside frames: decoding goes on.
    let mut flipped = bytes.clone();
    for i in (600..flipped.len()).step_by(211) {
        flipped[i] ^= 0x3C;
    }
    let _ = audio_load_mp3(&flipped);
    // audio_load tells the formats apart.
    assert_eq!(audio_load(&bytes).unwrap().frames, full.frames);
    assert_eq!(audio_load(&media("flac_mono.flac")).unwrap().frames, 13230);
    assert_eq!(audio_load(&media("ima_adpcm_mono.wav")).unwrap().frames, 13230);
    // MP3 inside a WAV (WAVE_FORMAT_MPEGLAYER3).
    let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    wav.extend_from_slice(&30u32.to_le_bytes());
    for v in [0x55u16, 2] { wav.extend_from_slice(&v.to_le_bytes()); }
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&12000u32.to_le_bytes());
    // WAVEFORMATEX tail (block align, bits, cbSize 12), then wID, fdwFlags,
    // nBlockSize, nFramesPerBlock, nCodecDelay: 30 bytes in all.
    for v in [1u16, 0, 12, 1] { wav.extend_from_slice(&v.to_le_bytes()); }
    wav.extend_from_slice(&[0u8; 10]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    wav.extend_from_slice(&bytes);
    let n = wav.len() as u32 - 8;
    wav[4..8].copy_from_slice(&n.to_le_bytes());
    let in_wav = audio_load_wav(&wav).unwrap();
    assert_eq!(in_wav.pcm, full.pcm);
}
