//! Video (port of `src/video/vg_video.vg` and `include/vangui/video/vg_video.h`).
//!
//! Dependency-free playback of AVI files: uncompressed (BI_RGB, 24/32-bit)
//! and, a Rust addition, Motion-JPEG (each frame a baseline JPEG, decoded by
//! [`decode_jpeg`]), plus an optional PCM / ADPCM / G.711 audio track.
//! Frames are decoded to RGBA for a renderer upload; the player owns its
//! clock, seeking, looping and variable speed. No codec or multimedia
//! dependency. Malformed files are rejected with an error; dimensions are
//! capped ([`VIDEO_MAX_DIMENSION`]) and every chunk is bounds-checked, so a
//! hostile file cannot overflow or over-read.
//!
//! ```ignore
//! let mut player = VideoPlayer::new();
//! player.open_avi_file("clip.avi")?;
//! player.play();
//! player.update(dt);
//! let tex = texture.update(&mut renderer, &mut player); // re-uploads only on new frames
//! ctx.video_image_with(tex, &player, Vec2::new(320.0, 0.0));
//! ```
//!
//! Hardening: every chunk is bounds-checked against its parent, list nesting
//! is depth-limited, frame dimensions are capped before any size arithmetic
//! and only chunks of the selected streams are used.
//!
//! C++ → Rust: `bool open_avi(bytes, std::string* error)` →
//! `open_avi(bytes) -> Result<(), String>`; `VgVideoTexture<Renderer>` →
//! [`VideoTexture`] with methods generic over [`crate::platform::Renderer`].

use crate::audio::{audio_load_wav, AudioClip};
use crate::core::context::{Context, DrawTarget};
use crate::core::math::maxf;
use crate::core::types::{Color, TextureId, Vec2};
use crate::platform::Renderer;

mod gif;
mod jpeg;
pub use gif::decode_gif;
pub use jpeg::decode_jpeg;

/// A video decoded outside this crate, for [`VideoPlayer::open_source`]
/// (`vangui::backends::win32::MediaFoundationVideo` plays MP4 / H.264 through
/// Windows Media Foundation). The player keeps the clock and asks for frames
/// by index. Rust addition.
pub trait VideoSource: Send + std::fmt::Debug {
    /// Size, frame rate, frame count and duration of the stream.
    fn info(&self) -> VideoInfo;
    /// Decodes frame `index` into `out` (tightly packed RGBA); false when it cannot.
    fn decode(&mut self, index: u32, out: &mut VideoFrame) -> bool;
    /// The audio track, decoded (an empty clip when there is none).
    fn audio(&mut self) -> AudioClip;
}

pub const VIDEO_MAX_DIMENSION: u32 = 16384;
/// Per frame.
pub const VIDEO_MAX_PIXELS: u64 = 64 << 20;
pub const VIDEO_MAX_FILE_BYTES: u64 = 2048 << 20;

/// What the open file holds (`VgVideoInfo`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub frame_count: u32,
    pub duration: f64,
    pub has_audio: bool,
}

/// A decoded frame (`VgVideoFrame`): tightly packed RGBA8.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl VideoFrame {
    pub fn valid(&self) -> bool { self.width > 0 && self.height > 0 && self.rgba.len() == self.width as usize * self.height as usize * 4 }
}

fn vid_read_u16(p: &[u8]) -> u16 { p[0] as u16 | (p[1] as u16) << 8 }
fn vid_read_u32(p: &[u8]) -> u32 { p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | (p[3] as u32) << 24 }
fn put_u16(out: &mut Vec<u8>, v: u16) { out.extend_from_slice(&v.to_le_bytes()); }
fn put_u32(out: &mut Vec<u8>, v: u32) { out.extend_from_slice(&v.to_le_bytes()); }

/// "00dc" -> 0, or -1 when the first two characters are not decimal digits.
fn chunk_stream(id: &[u8]) -> i32 {
    if !id[0].is_ascii_digit() || !id[1].is_ascii_digit() { return -1; }
    (id[0] - b'0') as i32 * 10 + (id[1] - b'0') as i32
}

const MAX_LIST_DEPTH: i32 = 8;
/// ~4M chunk entries.
const MAX_FRAMES: u32 = 1 << 22;
const MAX_AUDIO_BYTES: usize = 512 << 20;

#[derive(Debug)]
struct VideoImpl {
    data: Vec<u8>,
    frame_offsets: Vec<usize>,
    frame_sizes: Vec<u32>,
    audio_offsets: Vec<usize>,
    audio_sizes: Vec<u32>,
    info: VideoInfo,
    bit_count: u32,
    top_down: bool,
    /// Motion-JPEG frames (Rust addition) instead of BI_RGB.
    mjpeg: bool,
    /// An animated GIF (Rust addition) and its compositor.
    gif: Option<(gif::Gif, gif::Compositor)>,
    /// A decoder outside this crate (Rust addition).
    source: Option<Box<dyn VideoSource>>,
    /// Start time of each frame when frames last different times (GIF).
    frame_starts: Vec<f64>,
    total_duration: f64,
    time: f64,
    speed: f32,
    playing: bool,
    looping: bool,
    index: u32,
    decoded_any: bool,
    frame: VideoFrame,
    changed: bool,
    // Audio track format (WAVEFORMATEX), valid when audio_format != 0.
    audio_format: u16,
    audio_channels: u16,
    audio_block_align: u16,
    audio_bits: u16,
    audio_rate: u32,
    audio_decoded: bool,
    audio: AudioClip,
}

impl Default for VideoImpl {
    fn default() -> Self {
        VideoImpl {
            data: Vec::new(),
            frame_offsets: Vec::new(),
            frame_sizes: Vec::new(),
            audio_offsets: Vec::new(),
            audio_sizes: Vec::new(),
            info: VideoInfo::default(),
            bit_count: 0,
            top_down: false,
            mjpeg: false,
            gif: None,
            source: None,
            frame_starts: Vec::new(),
            total_duration: 0.0,
            time: 0.0,
            speed: 1.0,
            playing: false,
            looping: true,
            index: 0,
            decoded_any: false,
            frame: VideoFrame::default(),
            changed: false,
            audio_format: 0,
            audio_channels: 0,
            audio_block_align: 0,
            audio_bits: 0,
            audio_rate: 0,
            audio_decoded: false,
            audio: AudioClip::default(),
        }
    }
}

/// What the RIFF scan collects besides the chunk tables.
#[derive(Default)]
struct Scan {
    microsec: u32,
    avih_frames: u32,
    avih_width: u32,
    avih_height: u32,
    /// strl lists seen so far.
    stream_count: i32,
    /// Index of the strl being parsed.
    current_stream: i32,
    /// b'v' / b'a' for the current strl.
    current_type: u8,
    video_stream: i32,
    audio_stream: i32,
    vid_scale: u32,
    vid_rate: u32,
    signed_height: i32,
    width: u32,
    error: Option<&'static str>,
}

impl VideoImpl {
    fn duration(&self) -> f64 {
        if !self.frame_starts.is_empty() { return self.total_duration; }
        if self.info.fps > 0.0 { self.info.frame_count as f64 / self.info.fps as f64 } else { 0.0 }
    }

    fn frame_at(&self, seconds: f64) -> u32 {
        if self.info.frame_count == 0 { return 0; }
        if !self.frame_starts.is_empty() {
            if seconds.is_nan() { return 0; }
            let after = self.frame_starts.partition_point(|&t| t <= seconds);
            return (after.max(1) - 1).min(self.info.frame_count as usize - 1) as u32;
        }
        let position = (seconds * self.info.fps as f64).floor();
        if position.is_nan() || position <= 0.0 { return 0; }
        let last = (self.info.frame_count - 1) as f64;
        (if last < position { last } else { position }) as u32
    }

    /// kind: 0 = file, 1 = hdrl, 2 = movi / rec, 3 = strl.
    fn scan(&mut self, sc: &mut Scan, begin: usize, end: usize, kind: i32, depth: i32) -> bool {
        if depth > MAX_LIST_DEPTH {
            sc.error = Some("AVI: lists nested too deeply");
            return false;
        }
        let mut pos = begin;
        while pos + 8 <= end {
            let size = vid_read_u32(&self.data[pos + 4..]);
            let payload = pos + 8;
            if size as usize > end - payload {
                // A truncated final 'movi' list is common for interrupted
                // recordings: keep what was read. Anything else is corruption.
                if kind == 2 { break; }
                sc.error = Some("AVI: malformed chunk");
                return false;
            }
            let id: [u8; 4] = self.data[pos..pos + 4].try_into().expect("4 bytes");
            let size_us = size as usize;

            if &id == b"LIST" && size >= 4 {
                let ty: [u8; 4] = self.data[payload..payload + 4].try_into().expect("4 bytes");
                if &ty == b"hdrl" && kind == 0 {
                    if !self.scan(sc, payload + 4, payload + size_us, 1, depth + 1) { return false; }
                } else if (&ty == b"movi" && kind == 0) || (&ty == b"rec " && kind == 2) {
                    if !self.scan(sc, payload + 4, payload + size_us, 2, depth + 1) { return false; }
                } else if &ty == b"strl" && kind == 1 {
                    sc.current_stream = sc.stream_count;
                    sc.stream_count += 1;
                    sc.current_type = 0;
                    if !self.scan(sc, payload + 4, payload + size_us, 3, depth + 1) { return false; }
                }
            } else if kind == 1 && &id == b"avih" && size >= 40 {
                let p = &self.data[payload..];
                sc.microsec = vid_read_u32(p);
                sc.avih_frames = vid_read_u32(&p[16..]);
                sc.avih_width = vid_read_u32(&p[32..]);
                sc.avih_height = vid_read_u32(&p[36..]);
            } else if kind == 3 && &id == b"strh" && size >= 28 {
                let p = &self.data[payload..];
                if &p[..4] == b"vids" {
                    sc.current_type = b'v';
                    if sc.video_stream < 0 {
                        sc.video_stream = sc.current_stream;
                        sc.vid_scale = vid_read_u32(&p[20..]);
                        sc.vid_rate = vid_read_u32(&p[24..]);
                    }
                } else if &p[..4] == b"auds" {
                    sc.current_type = b'a';
                    self.info.has_audio = true;
                } else {
                    sc.current_type = 0;
                }
            } else if kind == 3 && &id == b"strf" {
                let p = &self.data[payload..payload + size_us];
                if sc.current_type == b'v' && sc.current_stream == sc.video_stream && size >= 40 {
                    let compression = vid_read_u32(&p[16..]);
                    if compression != 0 {
                        const MJPEG: [&[u8; 4]; 8] = [b"MJPG", b"mjpg", b"JPEG", b"jpeg", b"AVRn", b"AVDJ", b"dmb1", b"IJPG"];
                        if !MJPEG.iter().any(|f| u32::from_le_bytes(**f) == compression) {
                            sc.error = Some("AVI: compressed video is unsupported");
                            return false;
                        }
                        self.mjpeg = true;
                    }
                    sc.width = vid_read_u32(&p[4..]);
                    sc.signed_height = vid_read_u32(&p[8..]) as i32;
                    self.bit_count = vid_read_u16(&p[14..]) as u32;
                } else if sc.current_type == b'a' && sc.audio_stream < 0 && size >= 16 {
                    let mut format = vid_read_u16(p);
                    if format == 0xFFFE && size >= 26 { format = vid_read_u16(&p[24..]); }
                    if matches!(format, 1 | 2 | 3 | 6 | 7 | 0x11) {
                        sc.audio_stream = sc.current_stream;
                        self.audio_format = format;
                        self.audio_channels = vid_read_u16(&p[2..]);
                        self.audio_rate = vid_read_u32(&p[4..]);
                        self.audio_block_align = vid_read_u16(&p[12..]);
                        self.audio_bits = vid_read_u16(&p[14..]);
                    }
                }
            } else if kind == 2 {
                let stream = chunk_stream(&id);
                if stream >= 0 && stream == sc.video_stream && id[2] == b'd' && (id[3] == b'c' || id[3] == b'b') {
                    if self.frame_offsets.len() >= MAX_FRAMES as usize {
                        sc.error = Some("AVI: too many frames");
                        return false;
                    }
                    self.frame_offsets.push(payload);
                    self.frame_sizes.push(size);
                } else if stream >= 0 && stream == sc.audio_stream && id[2] == b'w' && id[3] == b'b' && size > 0 && self.audio_offsets.len() < MAX_FRAMES as usize {
                    self.audio_offsets.push(payload);
                    self.audio_sizes.push(size);
                }
            }

            let advance = size_us + (size & 1) as usize;
            if advance > end - payload { break; }
            pos = payload + advance;
        }
        true
    }

    fn parse(&mut self) -> Result<(), String> {
        let fail = |m: &str| Err(m.to_owned());
        if self.data.len() < 12 || &self.data[0..4] != b"RIFF" || &self.data[8..12] != b"AVI " { return fail("AVI: not a RIFF/AVI file"); }
        let mut sc = Scan { current_stream: -1, video_stream: -1, audio_stream: -1, ..Scan::default() };
        let len = self.data.len();
        if !self.scan(&mut sc, 12, len, 0, 0) { return fail(sc.error.unwrap_or("AVI: malformed chunk")); }
        if sc.video_stream < 0 || (self.bit_count == 0 && !self.mjpeg) { return fail("AVI: no uncompressed video stream"); }
        if !self.mjpeg && self.bit_count != 24 && self.bit_count != 32 { return fail("AVI: only 24/32-bit BI_RGB frames are supported"); }

        // INT_MIN has no positive counterpart; treat it as corrupt.
        if sc.signed_height == i32::MIN { return fail("AVI: invalid frame height"); }
        if sc.width == 0 || sc.signed_height == 0 {
            sc.width = sc.avih_width;
            sc.signed_height = sc.avih_height.min(0x7FFF_FFFF) as i32;
        }
        self.info.width = sc.width;
        self.info.height = sc.signed_height.unsigned_abs();
        self.top_down = sc.signed_height < 0;
        if self.info.width == 0 || self.info.height == 0 { return fail("AVI: missing frame dimensions"); }
        if self.info.width > VIDEO_MAX_DIMENSION || self.info.height > VIDEO_MAX_DIMENSION || self.info.width as u64 * self.info.height as u64 > VIDEO_MAX_PIXELS {
            return fail("AVI: frame dimensions too large");
        }
        if self.frame_offsets.is_empty() { return fail("AVI: no video frames"); }

        self.info.frame_count = self.frame_offsets.len() as u32;
        if sc.avih_frames > 0 && sc.avih_frames < self.info.frame_count { self.info.frame_count = sc.avih_frames; }
        if sc.vid_scale > 0 && sc.vid_rate > 0 {
            self.info.fps = (sc.vid_rate as f64 / sc.vid_scale as f64) as f32;
        } else if sc.microsec > 0 {
            self.info.fps = (1_000_000.0 / sc.microsec as f64) as f32;
        }
        if self.info.fps.is_nan() || self.info.fps <= 0.0 || self.info.fps > 1000.0 { self.info.fps = 25.0; }
        self.info.duration = self.duration();
        Ok(())
    }

    fn decode(&mut self, frame_index: u32) -> bool {
        if frame_index >= self.info.frame_count { return false; }
        if let Some((gif, comp)) = &mut self.gif {
            let shown = comp.next_index().checked_sub(1);
            if shown.is_some_and(|s| s as u32 > frame_index) { *comp = gif::Compositor::new(gif); }
            while comp.next_index() <= frame_index as usize { comp.step(gif); }
            self.frame = comp.frame(gif);
            return self.mark_decoded(frame_index);
        }
        if let Some(src) = &mut self.source {
            if !src.decode(frame_index, &mut self.frame) || !self.frame.valid() { return false; }
            return self.mark_decoded(frame_index);
        }
        let fi = frame_index as usize;
        if fi >= self.frame_offsets.len() { return false; }
        // A zero-length frame chunk means "repeat the previous frame".
        if self.frame_sizes[fi] == 0 {
            if !self.decoded_any {
                if let Some(i) = (0..fi).rev().find(|&i| self.frame_sizes[i] != 0) { let _ = self.decode(i as u32); }
            }
            self.index = frame_index;
            return self.decoded_any;
        }
        if self.mjpeg { return self.decode_mjpeg(fi); }
        let (width, height) = (self.info.width, self.info.height);
        let bytes_per_pixel = (self.bit_count / 8) as usize;
        // Dimensions are capped in parse(), so these products cannot overflow.
        let stride = (width as usize * self.bit_count as usize).div_ceil(32) * 4;
        if (self.frame_sizes[fi] as usize) < stride * height as usize { return false; }
        let offset = self.frame_offsets[fi];
        if offset > self.data.len() || stride * height as usize > self.data.len() - offset { return false; }

        self.frame.width = width;
        self.frame.height = height;
        self.frame.rgba.resize(width as usize * height as usize * 4, 0);
        let source = &self.data[offset..];
        for y in 0..height {
            let source_y = if self.top_down { y } else { height - 1 - y };
            let row = &source[source_y as usize * stride..];
            let dst = &mut self.frame.rgba[y as usize * width as usize * 4..(y as usize + 1) * width as usize * 4];
            for (x, d) in dst.chunks_exact_mut(4).enumerate() {
                let pixel = &row[x * bytes_per_pixel..];
                d[0] = pixel[2];
                d[1] = pixel[1];
                d[2] = pixel[0];
                d[3] = 255; // BI_RGB has no alpha: the 4th byte is padding
            }
        }
        self.index = frame_index;
        self.changed = true;
        self.decoded_any = true;
        true
    }

    fn mark_decoded(&mut self, frame_index: u32) -> bool {
        self.index = frame_index;
        self.changed = true;
        self.decoded_any = true;
        true
    }

    /// A Motion-JPEG frame: one JPEG, or two (the fields of an interlaced
    /// frame, each half the height) woven together.
    fn decode_mjpeg(&mut self, fi: usize) -> bool {
        let (offset, size) = (self.frame_offsets[fi], self.frame_sizes[fi] as usize);
        if offset > self.data.len() || size > self.data.len() - offset { return false; }
        let chunk = &self.data[offset..offset + size];
        let Ok(mut frame) = decode_jpeg(chunk) else { return false };
        let h = self.info.height;
        if frame.height > 0 && frame.height < h && (frame.height * 2).abs_diff(h) <= 1 {
            // Entropy-coded data never holds FF D8, so the next SOI starts the second field.
            let second = chunk[2..].windows(2).position(|w| w == [0xFF, 0xD8]).map(|p| p + 2);
            if let Some(Ok(f2)) = second.map(|at| decode_jpeg(&chunk[at..])) {
                if f2.width == frame.width {
                    let row = frame.width as usize * 4;
                    let rows = (frame.height + f2.height) as usize;
                    let mut woven = vec![0u8; row * rows];
                    for (y, dst) in woven.chunks_exact_mut(row).enumerate() {
                        let (src, sy) = if y % 2 == 0 { (&frame, y / 2) } else { (&f2, y / 2) };
                        if sy < src.height as usize { dst.copy_from_slice(&src.rgba[sy * row..(sy + 1) * row]); }
                    }
                    frame = VideoFrame { width: frame.width, height: rows as u32, rgba: woven };
                }
            }
        }
        self.frame = frame;
        self.mark_decoded(fi as u32)
    }
}

/// Plays an uncompressed AVI (`VgVideoPlayer`).
#[derive(Debug, Default)]
pub struct VideoPlayer {
    imp: VideoImpl,
}

impl VideoPlayer {
    pub fn new() -> VideoPlayer { VideoPlayer::default() }

    /// Opens an AVI or a GIF from memory, told apart by their signatures.
    /// Rust addition.
    pub fn open(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.starts_with(b"GIF8") { self.open_gif(bytes) } else { self.open_avi(bytes) }
    }

    /// [`open`](Self::open) on a file. A file that cannot be read leaves the
    /// current video open. Rust addition.
    pub fn open_file(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let bytes = read_capped(path.as_ref(), "video")?;
        self.open(&bytes)
    }

    /// Opens an animated (or still) GIF from memory: frames are composited on
    /// demand (browser rules) and keep their own delays. Rust addition.
    pub fn open_gif(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.close();
        if bytes.len() as u64 > VIDEO_MAX_FILE_BYTES { return Err("GIF: file too large".into()); }
        let gif = gif::Gif::parse(bytes)?;
        let im = &mut self.imp;
        let n = gif.frame_count();
        im.frame_starts = (0..n).map(|i| gif.start(i)).collect();
        let t = gif.start(n);
        im.total_duration = t;
        im.info = VideoInfo {
            width: gif.width,
            height: gif.height,
            frame_count: gif.frame_count() as u32,
            fps: (gif.frame_count() as f64 / t) as f32,
            duration: t,
            has_audio: false,
        };
        let comp = gif::Compositor::new(&gif);
        im.gif = Some((gif, comp));
        if im.decode(0) { Ok(()) } else { self.close(); Err("GIF: first frame failed".into()) }
    }

    /// [`open_gif`](Self::open_gif) on a file. Rust addition.
    pub fn open_gif_file(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let bytes = read_capped(path.as_ref(), "GIF")?;
        self.open_gif(&bytes)
    }

    /// Plays frames another decoder delivers (see [`VideoSource`]). Rust addition.
    pub fn open_source(&mut self, source: Box<dyn VideoSource>) -> Result<(), String> {
        self.close();
        let info = source.info();
        if info.width == 0 || info.height == 0 || info.frame_count == 0 { return Err("video: empty source".into()); }
        let im = &mut self.imp;
        im.info = info;
        if !(im.info.fps > 0.0 && im.info.fps <= 1000.0) { im.info.fps = 25.0; }
        im.info.duration = im.duration();
        im.source = Some(source);
        if im.decode(0) { Ok(()) } else { self.close(); Err("video: first frame failed".into()) }
    }

    /// Parses an uncompressed AVI from memory. The bytes are copied.
    pub fn open_avi(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.close();
        if bytes.len() as u64 > VIDEO_MAX_FILE_BYTES { return Err("AVI: file too large".into()); }
        self.imp.data = bytes.to_vec();
        self.finish_open()
    }

    fn finish_open(&mut self) -> Result<(), String> {
        match self.imp.parse() {
            Ok(()) if self.imp.decode(0) => Ok(()),
            r => {
                self.close();
                Err(r.err().unwrap_or_else(|| "AVI: first frame is truncated".into()))
            }
        }
    }

    /// [`open_avi`](Self::open_avi) on a file. A file that cannot be opened
    /// (or has an invalid size) leaves the current video open, as in C++.
    pub fn open_avi_file(&mut self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        use std::io::Read;
        let Ok(mut file) = std::fs::File::open(path.as_ref()) else { return Err("AVI: cannot open file".into()) };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        if size == 0 || size > VIDEO_MAX_FILE_BYTES { return Err("AVI: invalid file size".into()); }
        self.close();
        self.imp.data = vec![0u8; size as usize]; // read once, no extra copy
        if file.read_exact(&mut self.imp.data).is_err() {
            self.close();
            return Err("AVI: read failed".into());
        }
        self.finish_open()
    }

    pub fn close(&mut self) { self.imp = VideoImpl::default(); }

    pub fn is_open(&self) -> bool {
        let im = &self.imp;
        im.info.frame_count > 0 && (!im.frame_offsets.is_empty() || im.gif.is_some() || im.source.is_some())
    }
    pub fn info(&self) -> VideoInfo { self.imp.info }
    pub fn frame(&self) -> &VideoFrame { &self.imp.frame }
    /// True once after each newly decoded frame.
    pub fn frame_changed(&mut self) -> bool { std::mem::take(&mut self.imp.changed) }
    pub fn frame_index(&self) -> u32 { self.imp.index }
    pub fn time(&self) -> f64 { self.imp.time }
    pub fn playing(&self) -> bool { self.imp.playing }
    pub fn looping(&self) -> bool { self.imp.looping }
    pub fn speed(&self) -> f32 { self.imp.speed }
    pub fn duration(&self) -> f64 { self.imp.duration() }

    /// The file's PCM audio track (empty clip when there is none or it is
    /// compressed). Decoded on first call and cached. Play it with
    /// [`Context::audio_play`] and keep it in sync with time() / seek().
    pub fn audio_clip(&mut self) -> &AudioClip {
        static EMPTY: AudioClip = AudioClip::EMPTY;
        if !self.is_open() { return &EMPTY; }
        let im = &mut self.imp;
        if im.audio_decoded { return &im.audio; }
        im.audio_decoded = true;
        if let Some(src) = &mut im.source {
            im.audio = src.audio();
            return &im.audio;
        }
        if im.audio_format == 0 || im.audio_offsets.is_empty() { return &im.audio; }

        // Re-wrap the track as an in-memory WAV and reuse the hardened decoder.
        let mut total = 0usize;
        for &size in &im.audio_sizes {
            if size as usize > MAX_AUDIO_BYTES - total {
                total = MAX_AUDIO_BYTES;
                break;
            }
            total += size as usize;
        }
        let mut wav = Vec::with_capacity(44 + total);
        wav.extend_from_slice(b"RIFF");
        put_u32(&mut wav, (36 + total).min(0xFFFF_FFFF) as u32);
        wav.extend_from_slice(b"WAVEfmt ");
        put_u32(&mut wav, 16);
        put_u16(&mut wav, im.audio_format);
        put_u16(&mut wav, im.audio_channels);
        put_u32(&mut wav, im.audio_rate);
        put_u32(&mut wav, im.audio_rate.wrapping_mul(im.audio_block_align as u32));
        put_u16(&mut wav, im.audio_block_align);
        put_u16(&mut wav, im.audio_bits);
        wav.extend_from_slice(b"data");
        put_u32(&mut wav, total.min(0xFFFF_FFFF) as u32);
        let mut written = 0usize;
        let mut i = 0;
        while i < im.audio_offsets.len() && written < total {
            let offset = im.audio_offsets[i];
            let size = (im.audio_sizes[i] as usize).min(total - written);
            if offset > im.data.len() || size > im.data.len() - offset { break; }
            wav.extend_from_slice(&im.data[offset..offset + size]);
            written += size;
            i += 1;
        }
        if let Ok(clip) = audio_load_wav(&wav) { im.audio = clip; }
        &im.audio
    }

    pub fn play(&mut self) {
        if !self.is_open() { return; }
        // Playing a finished, non-looping video restarts it.
        if !self.imp.looping && self.imp.time >= self.imp.duration() {
            self.imp.time = 0.0;
            let _ = self.imp.decode(0);
        }
        self.imp.playing = true;
    }

    pub fn pause(&mut self) { self.imp.playing = false; }

    pub fn stop(&mut self) {
        self.imp.playing = false;
        self.imp.time = 0.0;
        if self.is_open() { let _ = self.imp.decode(0); }
    }

    pub fn seek(&mut self, seconds: f64) {
        if !self.is_open() || !seconds.is_finite() { return; }
        let d = self.imp.duration();
        self.imp.time = if seconds < 0.0 { 0.0 } else if d < seconds { d } else { seconds };
        let target = self.imp.frame_at(self.imp.time);
        if target != self.imp.index || !self.imp.decoded_any { let _ = self.imp.decode(target); }
    }

    pub fn set_loop(&mut self, looping: bool) { self.imp.looping = looping; }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() { self.imp.speed = speed.clamp(0.05, 8.0); }
    }

    /// Advances the clock and decodes the new frame when the index changes.
    /// Non-finite or negative dt is ignored.
    pub fn update(&mut self, dt: f32) {
        if !self.is_open() || !self.imp.playing || !dt.is_finite() || dt <= 0.0 { return; }
        let dt = if 10.0 < dt { 10.0 } else { dt }; // a long stall must not jump over many loops
        self.imp.time += dt as f64 * self.imp.speed as f64;
        let end = self.imp.duration();
        if self.imp.looping {
            if end > 0.0 { self.imp.time %= end; }
        } else if self.imp.time >= end {
            self.imp.time = end;
            self.imp.playing = false;
        }
        let target = self.imp.frame_at(self.imp.time);
        if target != self.imp.index { let _ = self.imp.decode(target); }
    }
}

/// Reads a whole file under the video size cap.
fn read_capped(path: &std::path::Path, what: &str) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|_| format!("{what}: cannot open file"))?.len();
    if size == 0 || size > VIDEO_MAX_FILE_BYTES { return Err(format!("{what}: invalid file size")); }
    std::fs::read(path).map_err(|_| format!("{what}: read failed"))
}

/// Keeps one renderer texture in sync with a player: uploads only when a new
/// frame was decoded and frees the old texture (`VgVideoTexture`).
#[derive(Debug, Default)]
pub struct VideoTexture {
    texture: TextureId,
}

impl VideoTexture {
    pub fn new() -> VideoTexture { VideoTexture::default() }

    pub fn update<R: Renderer + ?Sized>(&mut self, renderer: &mut R, player: &mut VideoPlayer) -> TextureId {
        let changed = player.frame_changed();
        let frame = player.frame();
        if !frame.valid() {
            self.release(renderer);
            return TextureId::NONE;
        }
        if changed || self.texture == TextureId::NONE {
            let fresh = renderer.create_texture(frame.width, frame.height, &frame.rgba);
            if fresh != TextureId::NONE {
                self.release(renderer);
                self.texture = fresh;
            }
        }
        self.texture
    }

    pub fn release<R: Renderer + ?Sized>(&mut self, renderer: &mut R) {
        if self.texture != TextureId::NONE { renderer.destroy_texture(self.texture); }
        self.texture = TextureId::NONE;
    }

    pub fn texture(&self) -> TextureId { self.texture }
}

impl Context {
    /// Draws the current frame of `player` using `texture`, fitted into
    /// `size` with the video's aspect ratio (size.y <= 0 derives the height
    /// from the width; both <= 0 uses the native size). C++ default `size = {}`.
    ///
    /// Uses `size = Vec2::ZERO`; [`video_image_with`](Self::video_image_with) takes every argument.
    pub fn video_image(&mut self, texture: TextureId, player: &VideoPlayer) { self.video_image_with(texture, player, Vec2::ZERO) }
    /// [`video_image`](Self::video_image) with every argument.
    ///
    /// Draws the current frame of `player` using `texture`, fitted into
    /// `size` with the video's aspect ratio (size.y <= 0 derives the height
    /// from the width; both <= 0 uses the native size). C++ default `size = {}`.
    pub fn video_image_with(&mut self, texture: TextureId, player: &VideoPlayer, size: Vec2) {
        let Some(wi) = self.current_window else { return };
        let info = player.info();
        let mut size = size;
        if info.width == 0 || info.height == 0 {
            self.dummy(Vec2::new(maxf(size.x, 1.0), maxf(size.y, 1.0)));
            return;
        }
        let aspect = info.width as f32 / info.height as f32;
        if !size.x.is_finite() || !size.y.is_finite() { size = Vec2::ZERO; }
        if size.x <= 0.0 && size.y <= 0.0 {
            size = Vec2::new(info.width as f32, info.height as f32);
        } else if size.y <= 0.0 {
            size.y = size.x / aspect;
        } else if size.x <= 0.0 {
            size.x = size.y * aspect;
        }

        // Letterbox inside the requested box.
        let mut fit = size;
        if fit.x / fit.y > aspect { fit.x = fit.y * aspect; } else { fit.y = fit.x / aspect; }
        let origin = self.win(wi).cursor;
        let offset = Vec2::new((size.x - fit.x) * 0.5, (size.y - fit.y) * 0.5);
        let t = DrawTarget::Window(wi);
        self.dl(t).add_rect_filled(origin, origin + size, Color::rgba(0, 0, 0, 255));
        if texture != TextureId::NONE {
            self.dl(t).add_image(texture, origin + offset, origin + offset + fit);
        }
        self.dummy(size);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal uncompressed AVI: `frames` w*h frames (24-bit, bottom-up),
    /// optionally a mono 16-bit PCM track of `audio_samples` samples.
    pub(crate) fn make_avi(w: u32, h: u32, frames: u32, fps: u32, audio_samples: u32) -> Vec<u8> {
        fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut c = id.to_vec();
            put_u32(&mut c, body.len() as u32);
            c.extend_from_slice(body);
            if body.len() & 1 == 1 { c.push(0); }
            c
        }
        fn list(ty: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut b = ty.to_vec();
            b.extend_from_slice(body);
            chunk(b"LIST", &b)
        }
        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&(1_000_000 / fps).to_le_bytes());
        avih[16..20].copy_from_slice(&frames.to_le_bytes());
        avih[32..36].copy_from_slice(&w.to_le_bytes());
        avih[36..40].copy_from_slice(&h.to_le_bytes());
        let mut strh = vec![0u8; 56];
        strh[0..4].copy_from_slice(b"vids");
        strh[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh[24..28].copy_from_slice(&fps.to_le_bytes());
        let mut strf = vec![0u8; 40];
        strf[0..4].copy_from_slice(&40u32.to_le_bytes());
        strf[4..8].copy_from_slice(&w.to_le_bytes());
        strf[8..12].copy_from_slice(&(h as i32).to_le_bytes());
        strf[12..14].copy_from_slice(&1u16.to_le_bytes());
        strf[14..16].copy_from_slice(&24u16.to_le_bytes());
        let mut hdrl = chunk(b"avih", &avih);
        hdrl.extend(list(b"strl", &[chunk(b"strh", &strh), chunk(b"strf", &strf)].concat()));
        if audio_samples > 0 {
            let mut ash = vec![0u8; 56];
            ash[0..4].copy_from_slice(b"auds");
            let mut wf = Vec::new();
            put_u16(&mut wf, 1);
            put_u16(&mut wf, 1);
            put_u32(&mut wf, 8000);
            put_u32(&mut wf, 16000);
            put_u16(&mut wf, 2);
            put_u16(&mut wf, 16);
            hdrl.extend(list(b"strl", &[chunk(b"strh", &ash), chunk(b"strf", &wf)].concat()));
        }
        let stride = ((w * 24).div_ceil(32) * 4) as usize;
        let mut movi = Vec::new();
        for f in 0..frames {
            let mut px = vec![0u8; stride * h as usize];
            for y in 0..h as usize {
                for x in 0..w as usize {
                    // bottom-up BGR: the first stored row is the bottom one
                    px[y * stride + x * 3] = f as u8; // B
                    px[y * stride + x * 3 + 1] = y as u8; // G
                    px[y * stride + x * 3 + 2] = x as u8; // R
                }
            }
            movi.extend(chunk(b"00dc", &px));
        }
        if audio_samples > 0 {
            let pcm: Vec<u8> = (0..audio_samples).flat_map(|i| ((i as i16) * 100).to_le_bytes()).collect();
            movi.extend(chunk(b"01wb", &pcm));
        }
        let mut riff = b"AVI ".to_vec();
        riff.extend(list(b"hdrl", &hdrl));
        riff.extend(list(b"movi", &movi));
        chunk(b"RIFF", &riff)
    }

    #[test]
    fn avi_open_decode_play_and_reject() {
        let avi = make_avi(3, 2, 4, 10, 80);
        let mut p = VideoPlayer::new();
        p.open_avi(&avi).expect("open");
        let info = p.info();
        assert_eq!((info.width, info.height, info.frame_count, info.fps), (3, 2, 4, 10.0));
        assert!(info.has_audio && (info.duration - 0.4).abs() < 1e-9);
        assert!(p.frame().valid() && p.frame_changed() && !p.frame_changed());
        // Bottom-up: display row 0 is the last stored row (G = 1); R = x.
        assert_eq!(&p.frame().rgba[..8], &[0, 1, 0, 255, 1, 1, 0, 255]);
        p.play();
        p.update(0.15);
        assert_eq!(p.frame_index(), 1);
        assert_eq!(p.frame().rgba[2], 1, "B carried the frame number");
        p.update(0.3);
        assert!(p.playing() && p.frame_index() == 0, "looping wraps 0.45 s to frame 0");
        p.set_loop(false);
        p.update(1.0);
        assert!(!p.playing() && p.time() == p.duration() && p.frame_index() == 3);
        p.play();
        assert!(p.playing() && p.time() == 0.0 && p.frame_index() == 0, "play restarts a finished video");
        p.seek(0.25);
        assert_eq!(p.frame_index(), 2);
        p.set_speed(100.0);
        assert_eq!(p.speed(), 8.0);
        let clip = p.audio_clip().clone();
        assert_eq!((clip.frames, clip.channels, clip.sample_rate), (80, 1, 8000));
        assert_eq!(clip.pcm.as_deref().unwrap()[1], 100.0 / 32768.0);
        p.stop();
        assert!(!p.playing() && p.frame_index() == 0);

        assert_eq!(VideoPlayer::new().open_avi(b"RIFF\0\0\0\0WAVE").unwrap_err(), "AVI: not a RIFF/AVI file");
        let mut bad = avi.clone();
        let at = bad.windows(4).position(|w| w == b"strf").unwrap() + 8 + 16;
        bad[at] = 1; // BI_RLE8
        let mut q = VideoPlayer::new();
        assert_eq!(q.open_avi(&bad).unwrap_err(), "AVI: compressed video is unsupported");
        assert!(!q.is_open() && q.audio_clip().pcm.is_none());
        // A cut file: the movi list now claims more than the file holds ...
        let mut cut = avi[..avi.len() - 190].to_vec();
        assert_eq!(VideoPlayer::new().open_avi(&cut).unwrap_err(), "AVI: malformed chunk");
        // ... but a list that fits, ending in a partial chunk, keeps the frames read.
        let m = cut.windows(4).position(|w| w == b"movi").unwrap();
        let movi_size = (cut.len() - m) as u32;
        cut[m - 4..m].copy_from_slice(&movi_size.to_le_bytes());
        let mut r = VideoPlayer::new();
        r.open_avi(&cut).expect("a truncated movi list keeps what was read");
        assert_eq!(r.info().frame_count, 3);
        assert!(r.audio_clip().pcm.is_none(), "the audio chunk was cut off");
    }

    struct Fake {
        next: u64,
        live: Vec<u64>,
    }
    impl Renderer for Fake {
        fn init(&mut self) -> bool { true }
        fn shutdown(&mut self) {}
        fn new_frame(&mut self) {}
        fn render_draw_data(&mut self, _: &crate::draw::draw_list::DrawData<'_>) {}
        fn create_texture(&mut self, _w: u32, _h: u32, _rgba: &[u8]) -> TextureId {
            self.next += 1;
            self.live.push(self.next);
            TextureId(self.next)
        }
        fn destroy_texture(&mut self, id: TextureId) { self.live.retain(|&t| t != id.0); }
    }

    #[test]
    fn texture_follows_frames_and_image_letterboxes() {
        let mut p = VideoPlayer::new();
        p.open_avi(&make_avi(4, 2, 3, 10, 0)).unwrap();
        let mut r = Fake { next: 0, live: Vec::new() };
        let mut tex = VideoTexture::new();
        let a = tex.update(&mut r, &mut p);
        assert_eq!(tex.update(&mut r, &mut p), a, "no new frame: no upload");
        p.play();
        p.update(0.1);
        let b = tex.update(&mut r, &mut p);
        assert!(b != a && r.live == vec![b.0], "the old texture is freed");
        let mut ctx = Context::new();
        ctx.set_fixed_delta_time(1.0 / 60.0);
        ctx.set_display_size(Vec2::new(400.0, 300.0));
        ctx.new_frame();
        ctx.begin("v");
        let before = ctx.get_cursor_screen_pos();
        ctx.video_image_with(b, &p, Vec2::new(100.0, 100.0));
        assert_eq!(ctx.get_item_rect_size(), Vec2::new(100.0, 100.0));
        ctx.video_image_with(b, &p, Vec2::new(80.0, 0.0));
        assert_eq!(ctx.get_item_rect_size(), Vec2::new(80.0, 40.0), "height from the aspect");
        let _ = before;
        ctx.end();
        ctx.render();
        tex.release(&mut r);
        assert!(r.live.is_empty() && tex.texture() == TextureId::NONE);
        p.close();
        assert_eq!(tex.update(&mut r, &mut p), TextureId::NONE);
    }
}
