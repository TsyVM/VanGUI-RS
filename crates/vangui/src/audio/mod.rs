//! Audio (port of `src/audio/vg_audio.vg`, `src/audio/vg_audio_state.h` and
//! `include/vangui/audio/vg_audio.h`).
//!
//! Dependency-free WAV I/O and a small software mixer. The library owns no
//! audio device; a backend calls [`Context::audio_mix`] (or, from its audio
//! thread, [`audio_mix_mixer`] with the handle of [`Context::audio_mixer`]).
//! Clips share their sample storage, so clones are cheap and voices stay valid.
//!
//! ```
//! use vangui::audio::{audio_make_clip, audio_mix_mixer};
//! let mut ctx = vangui::Context::new();
//! let clip = audio_make_clip(vec![0.5; 480], 1, 48000);
//! let voice = ctx.audio_play_with(&clip, 0.8, -0.2, false);
//! let mixer = ctx.audio_mixer();            // keep this on the audio thread
//! let mut buffer = vec![0.0f32; 64 * 2];
//! audio_mix_mixer(Some(&mixer), &mut buffer, 64, 2, 48000);
//! assert!(ctx.audio_is_playing(voice) && buffer[0] > 0.0);
//! ```
//!
//! Threading: play / stop / info run on the UI thread; the device callback
//! mixes through the [`AudioMixer`] handle, which is reference-counted and
//! locked, so the two sides never race and the mixer never dangles.
//!
//! C++ → Rust: `bool audio_load_wav(bytes, VgAudioClip* out, std::string*
//! error)` → `audio_load_wav(bytes) -> Result<AudioClip, String>`; the mixing
//! overload taking a handle is [`audio_mix_mixer`]; an output slice shorter
//! than `frames * channels` is left alone, like any other nonsense request.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::core::context::{Context, DrawTarget};
use crate::core::math::{maxf, minf};
use crate::core::style_types::StyleColor;
use crate::core::types::{Rect, Vec2};
use crate::draw::draw_list::DrawFlags;

mod flac;
mod mp3;
mod mp3_tables;
mod wav_codecs;

/// Interleaved float32 PCM in [-1, 1] (`VgAudioClip`). Clones share the sample buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub pcm: Option<Arc<Vec<f32>>>,
    pub sample_rate: u32,
    pub channels: u32,
    pub frames: u64,
}

impl Default for AudioClip {
    fn default() -> Self { AudioClip::EMPTY }
}

impl AudioClip {
    /// The default (empty) clip.
    pub const EMPTY: AudioClip = AudioClip { pcm: None, sample_rate: 44100, channels: 1, frames: 0 };

    /// Also checks that the buffer really holds frames * channels samples, so
    /// a hand-built clip with a wrong frame count can never be read past its end.
    pub fn valid(&self) -> bool {
        let Some(pcm) = &self.pcm else { return false };
        self.frames > 0 && self.channels > 0 && self.channels <= 64 && self.sample_rate > 0 && self.frames <= (pcm.len() / self.channels as usize) as u64
    }

    pub fn duration(&self) -> f64 { if self.sample_rate != 0 { self.frames as f64 / self.sample_rate as f64 } else { 0.0 } }
}

/// Builds a clip from interleaved samples (non-finite samples become 0).
pub fn audio_make_clip(mut interleaved: Vec<f32>, channels: u32, sample_rate: u32) -> AudioClip {
    let mut clip = AudioClip::default();
    if channels == 0 || channels > 64 || sample_rate == 0 || interleaved.len() < channels as usize { return clip; }
    for v in interleaved.iter_mut() { *v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }; }
    clip.frames = (interleaved.len() / channels as usize) as u64;
    interleaved.truncate(clip.frames as usize * channels as usize);
    clip.channels = channels;
    clip.sample_rate = sample_rate;
    clip.pcm = Some(Arc::new(interleaved));
    clip
}

/// Mixer counters (`VgAudioInfo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioInfo {
    pub active_voices: u32,
    pub mixed_frames: u64,
    pub master_gain: f32,
    pub peak: f32,
    pub muted: bool,
}

impl Default for AudioInfo {
    fn default() -> Self { AudioInfo { active_voices: 0, mixed_frames: 0, master_gain: 1.0, peak: 0.0, muted: false } }
}

/// Limits applied by the loaders (anything larger is rejected, not truncated).
pub const AUDIO_MAX_FILE_BYTES: u64 = 512 << 20;
/// 1 GiB of float32.
pub const AUDIO_MAX_SAMPLES: u64 = 256 << 20;
/// Hard cap on simultaneously playing voices. Starting another voice steals
/// the oldest non-looping one, so a game that spams sounds (or an app with no
/// audio device pulling the mixer) cannot grow memory without bound.
pub const AUDIO_MAX_VOICES: usize = 128;

#[derive(Clone, Debug)]
struct AudioVoice {
    id: u64,
    pcm: Option<Arc<Vec<f32>>>,
    channels: u32,
    sample_rate: u32,
    frames: u64,
    position: f64,
    gain: f32,
    pan: f32,
    looping: bool,
    active: bool,
    paused: bool,
}

/// Everything behind the mixer lock.
#[derive(Debug)]
struct AudioInner {
    voices: Vec<AudioVoice>,
    next_id: u64,
    mixed_frames: u64,
    master_gain: f32,
    peak: f32,
    muted: bool,
}

impl Default for AudioInner {
    fn default() -> Self { AudioInner { voices: Vec::new(), next_id: 1, mixed_frames: 0, master_gain: 0.8, peak: 0.0, muted: false } }
}

/// Shared between the UI thread (play / stop / info) and the audio thread
/// (mixing) (`VgAudioState`). Every access goes through the lock; the mixer
/// never frees clip memory on the audio thread (finished voices are reclaimed
/// by [`Context::audio_update`], which new_frame() calls).
#[derive(Debug, Default)]
pub struct AudioState {
    inner: Mutex<AudioInner>,
}

impl AudioState {
    fn lock(&self) -> MutexGuard<'_, AudioInner> { self.inner.lock().unwrap_or_else(|e| e.into_inner()) }
}

/// The mixer of a context. An audio thread keeps this handle and mixes
/// through it, so it needs no context and stays valid even if the context is
/// dropped before the audio device is stopped (`VgAudioMixer`).
pub type AudioMixer = Arc<AudioState>;

fn read_u16(p: &[u8]) -> u16 { p[0] as u16 | (p[1] as u16) << 8 }
fn read_u32(p: &[u8]) -> u32 { p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | (p[3] as u32) << 24 }
fn read_f32(p: &[u8]) -> f32 { f32::from_bits(read_u32(p)) }
fn put_u16(out: &mut Vec<u8>, v: u16) { out.extend_from_slice(&v.to_le_bytes()); }
fn put_u32(out: &mut Vec<u8>, v: u32) { out.extend_from_slice(&v.to_le_bytes()); }

fn sanitize_gain(gain: f32, fallback: f32) -> f32 { if gain.is_finite() { gain.clamp(0.0, 4.0) } else { fallback } }
fn sanitize_pan(pan: f32) -> f32 { if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 } }

fn find_voice(st: &mut AudioInner, id: u64) -> Option<&mut AudioVoice> { st.voices.iter_mut().find(|v| v.id == id && v.active) }

/// Lock-held mixing core shared by both mixing entry points.
fn mix_locked(state: &mut AudioInner, output: &mut [f32], frames: u32, channels: u32, sample_rate: u32) {
    let total = frames as usize * channels as usize;
    let output = &mut output[..total];
    output.fill(0.0);
    let master = if state.muted { 0.0 } else { state.master_gain };

    for voice in state.voices.iter_mut() {
        if !voice.active || voice.paused || voice.frames == 0 { continue; }
        let Some(pcm) = voice.pcm.as_deref() else { continue };
        // Defensive: the buffer must still cover every frame the voice reads.
        if voice.channels == 0 || voice.frames > (pcm.len() / voice.channels as usize) as u64 {
            voice.active = false;
            continue;
        }
        let step = voice.sample_rate as f64 / sample_rate as f64;
        let angle = (voice.pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let left_gain = angle.cos();
        let right_gain = angle.sin();
        let gain = voice.gain * master;
        let last = voice.frames - 1;

        for i in 0..frames as usize {
            if voice.position >= voice.frames as f64 {
                if voice.looping {
                    voice.position %= voice.frames as f64;
                } else {
                    voice.active = false;
                    break;
                }
            }
            let i0 = (voice.position as u64).min(last);
            // Looping voices interpolate into the start; one-shots hold the last frame.
            let i1 = if i0 < last { i0 + 1 } else if voice.looping { 0 } else { last };
            let frac = (voice.position - i0 as f64) as f32;
            let (left, right);
            if voice.channels == 1 {
                let (a, b) = (pcm[i0 as usize], pcm[i1 as usize]);
                left = a + (b - a) * frac;
                right = left;
            } else {
                let c = voice.channels as usize;
                let (l0, l1) = (pcm[i0 as usize * c], pcm[i1 as usize * c]);
                let (r0, r1) = (pcm[i0 as usize * c + 1], pcm[i1 as usize * c + 1]);
                left = l0 + (l1 - l0) * frac;
                right = r0 + (r1 - r0) * frac;
            }
            if gain > 0.0 {
                if channels == 1 {
                    output[i] += (left * left_gain + right * right_gain) * 0.5 * gain;
                } else {
                    output[i * channels as usize] += left * left_gain * gain;
                    output[i * channels as usize + 1] += right * right_gain * gain;
                }
            }
            voice.position += step;
        }
    }

    let mut peak = 0.0f32;
    for o in output.iter_mut() {
        let v = if o.is_finite() { *o } else { 0.0 };
        *o = v.clamp(-1.0, 1.0);
        peak = maxf(peak, o.abs());
    }
    state.peak = peak;
    state.mixed_frames += frames as u64;
}

/// Loads RIFF/WAVE PCM (8/16/24/32-bit) or IEEE float32/float64, including
/// WAVE_FORMAT_EXTENSIBLE; also (Rust addition) IMA ADPCM, Microsoft ADPCM,
/// G.711 mu-law and A-law, trimmed to the `fact` chunk's length, and MP3
/// data in a WAV (WAVE_FORMAT_MPEGLAYER3). Other formats and malformed input
/// are an error.
pub fn audio_load_wav(bytes: &[u8]) -> Result<AudioClip, String> {
    let fail = |m: &str| Err(m.to_owned());
    if bytes.len() < 12 { return fail("WAV: file too small"); }
    if bytes.len() as u64 > AUDIO_MAX_FILE_BYTES { return fail("WAV: file too large"); }
    let data = bytes;
    if &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" { return fail("WAV: not a RIFF/WAVE file"); }

    let (mut format, mut channels, mut bits, mut block_align) = (0u16, 0u16, 0u16, 0u16);
    let mut sample_rate = 0u32;
    let mut have_fmt = false;
    let mut samples: Option<usize> = None;
    let mut sample_bytes = 0usize;
    let mut fmt_ext: &[u8] = &[]; // the fmt chunk after its first 16 bytes (cbSize, extension)
    let mut fact_frames: Option<u32> = None;

    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let mut chunk_size = read_u32(&data[pos + 4..]);
        let payload = pos + 8;
        let remaining = bytes.len() - payload;
        let is_data = &data[pos..pos + 4] == b"data";
        if chunk_size as usize > remaining {
            // Streaming writers leave the data size at 0xFFFFFFFF (or too
            // large); every other oversized chunk is corruption.
            if !is_data { return fail("WAV: truncated chunk"); }
            chunk_size = remaining.min(0xFFFF_FFFF) as u32;
        }
        if &data[pos..pos + 4] == b"fmt " {
            if chunk_size < 16 { return fail("WAV: fmt chunk too small"); }
            format = read_u16(&data[payload..]);
            channels = read_u16(&data[payload + 2..]);
            sample_rate = read_u32(&data[payload + 4..]);
            block_align = read_u16(&data[payload + 12..]);
            bits = read_u16(&data[payload + 14..]);
            fmt_ext = &data[payload + 16..payload + chunk_size as usize];
            if format == 0xFFFE {
                if chunk_size < 26 { return fail("WAV: extensible fmt chunk too small"); }
                format = read_u16(&data[payload + 24..]); // SubFormat GUID, first two bytes
                fmt_ext = &[];
            }
            have_fmt = true;
        } else if &data[pos..pos + 4] == b"fact" && chunk_size >= 4 {
            fact_frames = Some(read_u32(&data[payload..]));
        } else if is_data && samples.is_none() {
            samples = Some(payload);
            sample_bytes = chunk_size as usize;
        }
        let advance = chunk_size as usize + (chunk_size & 1) as usize;
        if advance > bytes.len() - payload { break; }
        pos = payload + advance;
    }

    if !have_fmt { return fail("WAV: no fmt chunk"); }
    let Some(samples) = samples.filter(|_| sample_bytes != 0) else { return fail("WAV: no data chunk") };
    if channels == 0 || channels > 64 { return fail("WAV: unsupported channel count"); }
    if sample_rate == 0 || sample_rate > 1_536_000 { return fail("WAV: invalid sample rate"); }
    if format == 0x55 {
        // WAVE_FORMAT_MPEGLAYER3: the data chunk is an MP3 stream.
        let (pcm, rate, ch) = mp3::decode(&data[samples..samples + sample_bytes], AUDIO_MAX_SAMPLES)?;
        let _ = (sample_rate, channels);
        return clip_from_decoded(pcm, ch, rate);
    }
    if matches!(format, 2 | 6 | 7 | 0x11) {
        let coded = &data[samples..samples + sample_bytes];
        return load_wav_coded(format, coded, channels, sample_rate, block_align, bits, fmt_ext, fact_frames);
    }
    if format != 1 && format != 3 { return Err(format!("WAV: unsupported format (tag 0x{format:04X})")); }
    if format == 3 && bits != 32 && bits != 64 { return fail("WAV: unsupported float width"); }
    if format == 1 && bits != 8 && bits != 16 && bits != 24 && bits != 32 { return fail("WAV: unsupported PCM width"); }

    let bytes_per_sample = bits as u32 / 8;
    let mut frame_bytes = bytes_per_sample * channels as u32;
    // Honour a larger block alignment (padded frames) when the header has one.
    if block_align as u32 >= frame_bytes { frame_bytes = block_align as u32; }
    if frame_bytes == 0 { return fail("WAV: invalid frame size"); }
    let frames = (sample_bytes / frame_bytes as usize) as u64;
    if frames == 0 { return fail("WAV: empty data"); }
    if frames * channels as u64 > AUDIO_MAX_SAMPLES { return fail("WAV: clip too long"); }

    let ch = channels as usize;
    let mut pcm = vec![0.0f32; frames as usize * ch];
    for i in 0..frames as usize {
        for c in 0..ch {
            let p = &data[samples + i * frame_bytes as usize + c * bytes_per_sample as usize..];
            let mut value = if format == 3 && bits == 64 {
                let d = f64::from_bits(read_u32(p) as u64 | (read_u32(&p[4..]) as u64) << 32);
                (if d.is_finite() { d.clamp(-1.0, 1.0) } else { 0.0 }) as f32
            } else if format == 3 {
                read_f32(p)
            } else if bits == 8 {
                (p[0] as f32 - 128.0) / 128.0
            } else if bits == 16 {
                read_u16(p) as i16 as f32 / 32768.0
            } else if bits == 24 {
                let mut v = p[0] as i32 | (p[1] as i32) << 8 | (p[2] as i32) << 16;
                if v & 0x80_0000 != 0 { v |= !0xFF_FFFF; }
                v as f32 / 8_388_608.0
            } else {
                (read_u32(p) as i32 as f64 / 2_147_483_648.0) as f32
            };
            if !value.is_finite() { value = 0.0; } // NaN/Inf float samples
            pcm[i * ch + c] = value.clamp(-1.0, 1.0);
        }
    }
    Ok(AudioClip { pcm: Some(Arc::new(pcm)), sample_rate, channels: channels as u32, frames })
}

/// The compressed WAV formats: decoded to 16-bit samples, then to float.
#[allow(clippy::too_many_arguments)]
fn load_wav_coded(format: u16, coded: &[u8], channels: u16, sample_rate: u32, block_align: u16, bits: u16,
                  ext: &[u8], fact_frames: Option<u32>) -> Result<AudioClip, String> {
    let ch = channels as usize;
    let ext_u16 = |at: usize| (ext.len() >= at + 2).then(|| read_u16(&ext[at..]) as usize);
    // Every format yields at most two samples per byte, plus one per block.
    if (coded.len() as u64 + 1) * 2 > AUDIO_MAX_SAMPLES + block_align as u64 { return Err("WAV: clip too long".into()); }
    let pcm = match format {
        6 | 7 => {
            if bits != 8 { return Err("WAV: G.711 needs 8 bits per sample".into()); }
            let frame = (block_align as usize).max(ch);
            let mut out = Vec::with_capacity(coded.len());
            for f in coded.chunks_exact(frame) {
                for &b in &f[..ch] {
                    out.push(if format == 7 { wav_codecs::mulaw_to_linear(b) } else { wav_codecs::alaw_to_linear(b) });
                }
            }
            out
        }
        0x11 => {
            if bits != 4 { return Err("WAV: IMA ADPCM needs 4 bits per sample".into()); }
            let block = block_align as usize;
            let computed = if block > 4 * ch { (block - 4 * ch) * 2 / ch + 1 } else { 0 };
            wav_codecs::decode_ima_adpcm(coded, ch, block, ext_u16(2).unwrap_or(computed))?
        }
        _ => {
            if bits != 4 { return Err("WAV: MS ADPCM needs 4 bits per sample".into()); }
            let block = block_align as usize;
            let computed = if block >= 7 * ch { (block - 7 * ch) * 2 / ch + 2 } else { 0 };
            let count = ext_u16(4).unwrap_or(0);
            let coefs: Vec<(i32, i32)> = ext.get(6..).unwrap_or(&[]).chunks_exact(4).take(count)
                .map(|c| (read_u16(c) as i16 as i32, read_u16(&c[2..]) as i16 as i32))
                .collect();
            let coefs = if coefs.is_empty() { wav_codecs::MS_STANDARD_COEFS.to_vec() } else { coefs };
            wav_codecs::decode_ms_adpcm(coded, ch, block, ext_u16(2).unwrap_or(computed), &coefs)?
        }
    };
    let mut frames = (pcm.len() / ch) as u64;
    if let Some(n) = fact_frames.filter(|&n| n > 0) { frames = frames.min(n as u64); }
    if frames == 0 { return Err("WAV: empty data".into()); }
    let samples: Vec<f32> = pcm[..frames as usize * ch].iter().map(|&v| v as f32 / 32768.0).collect();
    Ok(AudioClip { pcm: Some(Arc::new(samples)), sample_rate, channels: channels as u32, frames })
}

/// Loads a FLAC stream (native FLAC, optionally behind an ID3v2 tag): every
/// subframe type, 4- to 32-bit samples, any channel count up to 8. A damaged
/// frame plays as silence. Rust addition.
pub fn audio_load_flac(bytes: &[u8]) -> Result<AudioClip, String> {
    if bytes.len() as u64 > AUDIO_MAX_FILE_BYTES { return Err("FLAC: file too large".into()); }
    let (pcm, sample_rate, channels) = flac::decode(bytes, AUDIO_MAX_SAMPLES)?;
    clip_from_decoded(pcm, channels, sample_rate)
}

/// Loads an MP3 (MPEG-1 / 2 / 2.5 audio Layer III; ID3v2 tags skipped,
/// LAME gapless trimming applied). Rust addition.
pub fn audio_load_mp3(bytes: &[u8]) -> Result<AudioClip, String> {
    if bytes.len() as u64 > AUDIO_MAX_FILE_BYTES { return Err("MP3: file too large".into()); }
    let (pcm, sample_rate, channels) = mp3::decode(bytes, AUDIO_MAX_SAMPLES)?;
    clip_from_decoded(pcm, channels, sample_rate)
}

/// Loads WAV, FLAC or MP3, told apart by their content. Rust addition.
pub fn audio_load(bytes: &[u8]) -> Result<AudioClip, String> {
    let id3 = bytes.starts_with(b"ID3");
    let flac_after_id3 = id3 && bytes.len() >= 10 && {
        let size = bytes[6..10].iter().fold(0usize, |a, &b| a << 7 | (b & 0x7F) as usize);
        bytes.get(10 + size..14 + size) == Some(b"fLaC")
    };
    if bytes.starts_with(b"RIFF") {
        audio_load_wav(bytes)
    } else if bytes.starts_with(b"fLaC") || flac_after_id3 {
        audio_load_flac(bytes)
    } else {
        audio_load_mp3(bytes)
    }
}

/// [`audio_load`] on a file. Rust addition.
pub fn audio_load_file(path: impl AsRef<std::path::Path>) -> Result<AudioClip, String> {
    let path = path.as_ref();
    let size = std::fs::metadata(path).map_err(|_| "audio: cannot open file".to_string())?.len();
    if size == 0 || size > AUDIO_MAX_FILE_BYTES { return Err("audio: invalid file size".into()); }
    let bytes = std::fs::read(path).map_err(|_| "audio: read failed".to_string())?;
    audio_load(&bytes)
}

/// Wraps decoder output (interleaved, already in [-1, 1]) as a clip.
fn clip_from_decoded(pcm: Vec<f32>, channels: u32, sample_rate: u32) -> Result<AudioClip, String> {
    if channels == 0 || channels > 64 || sample_rate == 0 { return Err("audio: invalid format".into()); }
    let frames = (pcm.len() / channels as usize) as u64;
    if frames == 0 { return Err("audio: empty".into()); }
    let mut pcm = pcm;
    pcm.truncate(frames as usize * channels as usize);
    Ok(AudioClip { pcm: Some(Arc::new(pcm)), sample_rate, channels, frames })
}

/// [`audio_load_wav`] on a file.
pub fn audio_load_wav_file(path: impl AsRef<std::path::Path>) -> Result<AudioClip, String> {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path.as_ref()) else { return Err("WAV: cannot open file".into()) };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    if size == 0 || size > AUDIO_MAX_FILE_BYTES { return Err("WAV: invalid file size".into()); }
    let mut bytes = vec![0u8; size as usize];
    if file.read_exact(&mut bytes).is_err() { return Err("WAV: read failed".into()); }
    audio_load_wav(&bytes)
}

/// Encodes 16-bit PCM WAV, useful for saving clips and for tests. Empty for
/// clips a WAV header cannot describe (> 4 GiB of data).
pub fn audio_encode_wav(clip: &AudioClip) -> Vec<u8> {
    let mut out = Vec::new();
    if !clip.valid() || clip.channels > 0xFFFF / 2 { return out; }
    let data_size64 = clip.frames * clip.channels as u64 * 2;
    let byte_rate64 = clip.sample_rate as u64 * clip.channels as u64 * 2;
    if data_size64 > 0xFFFF_FFFF - 36 || byte_rate64 > 0xFFFF_FFFF { return out; }
    let data_size = data_size64 as u32;
    out.reserve(44 + data_size as usize);
    out.extend_from_slice(b"RIFF");
    put_u32(&mut out, 36 + data_size);
    out.extend_from_slice(b"WAVEfmt ");
    put_u32(&mut out, 16);
    put_u16(&mut out, 1);
    put_u16(&mut out, clip.channels as u16);
    put_u32(&mut out, clip.sample_rate);
    put_u32(&mut out, byte_rate64 as u32);
    put_u16(&mut out, (clip.channels * 2) as u16);
    put_u16(&mut out, 16);
    out.extend_from_slice(b"data");
    put_u32(&mut out, data_size);
    let samples = clip.pcm.as_deref().map_or(&[][..], |v| &v[..]);
    for &raw in &samples[..(clip.frames * clip.channels as u64) as usize] {
        let value = if raw.is_finite() { raw.clamp(-1.0, 1.0) } else { 0.0 };
        // std::lround: half away from zero.
        let pcm = (value * 32767.0).round() as i16;
        put_u16(&mut out, pcm as u16);
    }
    out
}

/// Mixes through a mixer handle: this is the call for an audio thread.
/// `output` is interleaved float32 with `channels` channels (1 = mono, 2+ =
/// stereo in the first two, the rest silent); sample-rate conversion is
/// linear. No mixer (or a zero rate) gives silence.
pub fn audio_mix_mixer(mixer: Option<&AudioMixer>, output: &mut [f32], frames: u32, channels: u32, sample_rate: u32) {
    if frames == 0 || channels == 0 { return; }
    if channels > 64 || frames > (1 << 20) { return; } // nonsense request: leave the buffer alone
    let total = frames as usize * channels as usize;
    if output.len() < total { return; }
    match mixer {
        Some(m) if sample_rate != 0 => mix_locked(&mut m.lock(), output, frames, channels, sample_rate),
        _ => output[..total].fill(0.0),
    }
}

impl Context {
    /// Starts a voice; returns its id (0 on an invalid clip). Gain is clamped
    /// to [0, 4], pan to [-1, 1]; NaN becomes the default.
    ///
    /// Uses `gain = 1.0`, `pan = 0.0`, `looping = false`; [`audio_play_with`](Self::audio_play_with) takes every argument.
    pub fn audio_play(&mut self, clip: &AudioClip) -> u64 { self.audio_play_with(clip, 1.0, 0.0, false) }
    /// [`audio_play`](Self::audio_play) with every argument.
    ///
    /// Starts a voice; returns its id (0 on an invalid clip). Gain is clamped
    /// to [0, 4], pan to [-1, 1]; NaN becomes the default.
    pub fn audio_play_with(&mut self, clip: &AudioClip, gain: f32, pan: f32, looping: bool) -> u64 {
        if !clip.valid() { return 0; }
        let mut st = self.audio.lock();
        // Reclaim finished voices first, then steal the oldest voice at the cap
        // (one-shots before loops).
        st.voices.retain(|v| v.active);
        if st.voices.len() >= AUDIO_MAX_VOICES {
            let victim = st.voices.iter().position(|v| !v.looping).unwrap_or(0);
            st.voices.remove(victim);
        }
        let id = st.next_id;
        st.next_id += 1;
        st.voices.push(AudioVoice {
            id,
            pcm: clip.pcm.clone(),
            channels: clip.channels,
            sample_rate: clip.sample_rate,
            frames: clip.frames,
            position: 0.0,
            gain: sanitize_gain(gain, 1.0),
            pan: sanitize_pan(pan),
            looping,
            active: true,
            paused: false,
        });
        id
    }

    pub fn audio_stop(&mut self, voice: u64) {
        if let Some(v) = find_voice(&mut self.audio.lock(), voice) { v.active = false; }
    }

    pub fn audio_stop_all(&mut self) {
        for v in self.audio.lock().voices.iter_mut() { v.active = false; }
    }

    pub fn audio_is_playing(&self, voice: u64) -> bool { find_voice(&mut self.audio.lock(), voice).is_some_and(|v| !v.paused) }

    pub fn audio_pause(&mut self, voice: u64, paused: bool) {
        if let Some(v) = find_voice(&mut self.audio.lock(), voice) { v.paused = paused; }
    }

    pub fn audio_set_voice_gain(&mut self, voice: u64, gain: f32) {
        if let Some(v) = find_voice(&mut self.audio.lock(), voice) { v.gain = sanitize_gain(gain, v.gain); }
    }

    pub fn audio_set_voice_pan(&mut self, voice: u64, pan: f32) {
        if let Some(v) = find_voice(&mut self.audio.lock(), voice) { v.pan = sanitize_pan(pan); }
    }

    /// Playback position of a voice in seconds (0 when the voice is gone).
    pub fn audio_voice_position(&self, voice: u64) -> f64 {
        match find_voice(&mut self.audio.lock(), voice) {
            Some(v) if v.sample_rate != 0 => v.position / v.sample_rate as f64,
            _ => 0.0,
        }
    }

    pub fn audio_seek(&mut self, voice: u64, seconds: f64) {
        if !seconds.is_finite() { return; }
        if let Some(v) = find_voice(&mut self.audio.lock(), voice) {
            let frame = seconds.max(0.0) * v.sample_rate as f64;
            v.position = frame.min(v.frames as f64);
        }
    }

    pub fn audio_set_master_gain(&mut self, gain: f32) {
        if !gain.is_finite() { return; }
        self.audio.lock().master_gain = gain.clamp(0.0, 2.0);
    }

    pub fn audio_master_gain(&self) -> f32 { self.audio.lock().master_gain }

    pub fn audio_set_muted(&mut self, muted: bool) { self.audio.lock().muted = muted; }

    /// The handle an audio thread mixes through.
    pub fn audio_mixer(&self) -> AudioMixer { self.audio.clone() }

    /// Pulls the mixer of this context (see [`audio_mix_mixer`]).
    pub fn audio_mix(&mut self, output: &mut [f32], frames: u32, channels: u32, sample_rate: u32) {
        let mixer = self.audio.clone();
        audio_mix_mixer(Some(&mixer), output, frames, channels, sample_rate);
    }

    /// Reclaims finished voices (new_frame() calls it; safe to call any time).
    pub fn audio_update(&mut self) {
        // Move finished voices out under the lock and release their clip
        // memory after unlocking, so the audio thread never waits on a deallocation.
        let finished: Vec<AudioVoice> = {
            let mut st = self.audio.lock();
            let (active, finished): (Vec<AudioVoice>, Vec<AudioVoice>) = std::mem::take(&mut st.voices).into_iter().partition(|v| v.active);
            st.voices = active;
            finished
        };
        drop(finished);
    }

    pub fn audio_info(&self) -> AudioInfo {
        let st = self.audio.lock();
        AudioInfo {
            active_voices: st.voices.iter().filter(|v| v.active).count() as u32,
            mixed_frames: st.mixed_frames,
            master_gain: st.master_gain,
            peak: st.peak,
            muted: st.muted,
        }
    }

    /// Waveform preview (mono mix, min/max per column) in a framed area
    /// (C++ default size `{0, 80}`).
    ///
    /// Uses `size = Vec2::new(0.0, 80.0)`; [`audio_waveform_with`](Self::audio_waveform_with) takes every argument.
    pub fn audio_waveform(&mut self, clip: &AudioClip) { self.audio_waveform_with(clip, Vec2::new(0.0, 80.0)) }
    /// [`audio_waveform`](Self::audio_waveform) with every argument.
    ///
    /// Waveform preview (mono mix, min/max per column) in a framed area
    /// (C++ default size `{0, 80}`).
    pub fn audio_waveform_with(&mut self, clip: &AudioClip, size: Vec2) {
        let Some(wi) = self.current_window_for_items() else { return };
        let mut size = size;
        if size.x <= 0.0 { size.x = self.calc_item_width(); }
        if size.y <= 0.0 { size.y = 80.0; }
        let origin = self.win(wi).cursor;
        let area = Rect::new(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        self.dummy(size);
        if !(clip.valid() && area.width() > 2.0 && area.height() > 2.0) { return; }

        let t = DrawTarget::Window(wi);
        let (bg, sep, lines, rounding) =
            (self.style_color(StyleColor::ChildBg, 1.0), self.style_color(StyleColor::Separator, 1.0), self.style_color(StyleColor::PlotLines, 1.0), self.style.child_rounding);
        self.dl(t).add_rect_filled_with(area.min, area.max, bg, rounding, DrawFlags::NONE);
        self.dl(t).add_line(Vec2::new(area.min.x, area.center().y), Vec2::new(area.max.x, area.center().y), sep);

        let Some(samples) = clip.pcm.as_deref() else { return };
        let frames = clip.frames;
        let columns = ((area.width() as i32) - 2).clamp(1, 8192);
        let mid = area.center().y;
        let half = maxf(area.height() * 0.5 - 2.0, 1.0);
        let ch = clip.channels as u64;
        for column in 0..columns {
            let begin = (frames as f64 * column as f64 / columns as f64) as u64;
            let end = (begin + 1).max((frames as f64 * (column + 1) as f64 / columns as f64) as u64);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            // At most ~256 samples per column: long clips stay cheap to preview.
            let stride = ((end - begin) / 256).max(1);
            let mut frame = begin;
            while frame < end && frame < frames {
                let mut value = 0.0f32;
                for c in 0..ch { value += samples[(frame * ch + c) as usize]; }
                value /= clip.channels as f32;
                lo = minf(lo, value);
                hi = maxf(hi, value);
                frame += stride;
            }
            let x = area.min.x + 1.0 + column as f32;
            self.dl(t).add_line(Vec2::new(x, mid - hi * half), Vec2::new(x, mid - lo * half), lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frames: usize, channels: u32) -> AudioClip {
        let mut v = Vec::with_capacity(frames * channels as usize);
        for i in 0..frames {
            for c in 0..channels { v.push(((i as f32) * 0.05 + c as f32).sin() * 0.5); }
        }
        audio_make_clip(v, channels, 22050)
    }

    #[test]
    fn wav_round_trip_and_rejects() {
        let clip = sine(1000, 2);
        assert!(clip.valid() && clip.frames == 1000);
        let wav = audio_encode_wav(&clip);
        assert_eq!(wav.len(), 44 + 1000 * 2 * 2);
        let back = audio_load_wav(&wav).expect("round trip");
        assert_eq!((back.frames, back.channels, back.sample_rate), (1000, 2, 22050));
        let (a, b) = (clip.pcm.as_deref().unwrap(), back.pcm.as_deref().unwrap());
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0 / 16000.0));
        assert_eq!(audio_load_wav(b"RIFF").unwrap_err(), "WAV: file too small");
        assert_eq!(audio_load_wav(b"RIFX\0\0\0\0WAVEjunk").unwrap_err(), "WAV: not a RIFF/WAVE file");
        let mut bad = wav.clone();
        bad[20] = 0x31; // GSM 6.10
        assert_eq!(audio_load_wav(&bad).unwrap_err(), "WAV: unsupported format (tag 0x0031)");
        bad[20] = 2; // MS ADPCM with a 16-bit PCM header
        assert_eq!(audio_load_wav(&bad).unwrap_err(), "WAV: MS ADPCM needs 4 bits per sample");
        // A streaming writer's 0xFFFFFFFF data size is clamped to what is there.
        let mut stream = wav.clone();
        stream[40..44].copy_from_slice(&[0xFF; 4]);
        assert_eq!(audio_load_wav(&stream).unwrap().frames, 1000);
        // 24-bit and 8-bit PCM decode with sign handling.
        let mut w24 = Vec::new();
        w24.extend_from_slice(b"RIFF");
        put_u32(&mut w24, 36 + 6);
        w24.extend_from_slice(b"WAVEfmt ");
        put_u32(&mut w24, 16);
        put_u16(&mut w24, 1);
        put_u16(&mut w24, 1);
        put_u32(&mut w24, 8000);
        put_u32(&mut w24, 24000);
        put_u16(&mut w24, 3);
        put_u16(&mut w24, 24);
        w24.extend_from_slice(b"data");
        put_u32(&mut w24, 6);
        w24.extend_from_slice(&[0x00, 0x00, 0x80, 0xFF, 0xFF, 0x7F]);
        let c24 = audio_load_wav(&w24).unwrap();
        assert_eq!(c24.pcm.as_deref().unwrap()[..], [-1.0, 8_388_607.0 / 8_388_608.0]);
        assert_eq!(audio_make_clip(vec![f32::NAN, 2.0, -3.0], 1, 100).pcm.as_deref().unwrap()[..], [0.0, 1.0, -1.0]);
        assert!(!audio_make_clip(vec![0.0], 2, 100).valid());
    }

    #[test]
    fn mixer_voices_and_threads() {
        let mut ctx = Context::new();
        let clip = audio_make_clip(vec![1.0; 100], 1, 100);
        let v = ctx.audio_play(&clip);
        assert!(v != 0 && ctx.audio_is_playing(v));
        assert_eq!(ctx.audio_play(&AudioClip::default()), 0);
        assert_eq!(ctx.audio_master_gain(), 0.8);
        let mut out = vec![0.0f32; 2 * 50];
        ctx.audio_mix(&mut out, 50, 2, 100);
        let lg = std::f32::consts::FRAC_PI_4.cos() * 0.8;
        assert_eq!(out[0], lg);
        assert_eq!(ctx.audio_info().mixed_frames, 50);
        assert!((ctx.audio_voice_position(v) - 0.5).abs() < 1e-9);
        ctx.audio_pause(v, true);
        assert!(!ctx.audio_is_playing(v));
        ctx.audio_pause(v, false);
        // A mixer handle works from another thread.
        let mixer = ctx.audio_mixer();
        let peak = std::thread::spawn(move || {
            let mut buf = vec![0.0f32; 2 * 80];
            audio_mix_mixer(Some(&mixer), &mut buf, 80, 2, 100);
            buf.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        })
        .join()
        .unwrap();
        assert!(peak > 0.0);
        assert!(!ctx.audio_is_playing(v), "the one-shot finished");
        assert_eq!(ctx.audio_info().active_voices, 0);
        ctx.audio_update();
        // Voices are capped; loops survive the steal.
        let lp = ctx.audio_play_with(&clip, 1.0, 0.0, true);
        for _ in 0..AUDIO_MAX_VOICES + 5 { ctx.audio_play(&clip); }
        assert!(ctx.audio_is_playing(lp));
        assert_eq!(ctx.audio_info().active_voices as usize, AUDIO_MAX_VOICES);
        ctx.audio_seek(lp, 0.25);
        assert!((ctx.audio_voice_position(lp) - 0.25).abs() < 1e-9);
        ctx.audio_set_muted(true);
        let mut out = vec![1.0f32; 4];
        ctx.audio_mix(&mut out, 4, 1, 100);
        assert_eq!(out, vec![0.0; 4]);
        ctx.audio_stop_all();
        assert_eq!(ctx.audio_info().active_voices, 0);
        let mut short = vec![7.0f32; 3];
        audio_mix_mixer(None, &mut short, 4, 1, 100);
        assert_eq!(short, vec![7.0; 3], "a short buffer is left alone");
        // The waveform draws one line per column.
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 300.0));
        ctx.new_frame();
        ctx.begin("w");
        ctx.audio_waveform_with(&clip, Vec2::new(100.0, 40.0));
        ctx.end();
        ctx.render();
    }
}
