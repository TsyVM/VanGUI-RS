//! MP4 / H.264 playback through Windows Media Foundation (Rust addition: the
//! C++ player reads only uncompressed AVI). [`MediaFoundationVideo`] is a
//! [`VideoSource`] for [`vangui::video::VideoPlayer::open_source`]: Windows' own decoders
//! do the work, so anything Media Foundation reads plays — MP4 / MOV with
//! H.264, HEVC (with the extension) or MPEG-4, WMV / ASF, AVI with a codec
//! Windows has — with its first audio track (AAC, MP3, ...) as a clip.
//!
//! ```ignore
//! let mut player = VideoPlayer::new();
//! player.open_source(Box::new(MediaFoundationVideo::open("clip.mp4")?))?;
//! ```
//!
//! How it works: a source reader with video processing on converts frames
//! to RGB32; frames are read in order, and a jump (seek, loop) repositions
//! the reader before the target and decodes forward to it. The audio track
//! is read by a second reader, as float, the first time it is asked for.
//! Media Foundation is loaded at run time: on a Windows without it (N
//! editions lacking the Media Feature Pack) `open` says so.

use std::ffi::OsStr;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use vangui::audio::{audio_make_clip, AudioClip};
use vangui::video::{VideoFrame, VideoInfo, VideoSource};

use crate::com_call;
use crate::backends::sys::mf::*;
use crate::backends::sys::vtbl::{imfmediabuffer as buf, imfmediatype as mt, imfsample as smp, imfsourcereader as rd};
use crate::backends::sys::{failed, ComPtr, VoidPtr, GUID, HRESULT};

/// A video file decoded by Media Foundation.
#[derive(Debug)]
pub struct MediaFoundationVideo {
    /// Released by Drop before Media Foundation's shutdown.
    reader: ManuallyDrop<ComPtr>,
    path: Vec<u16>,
    info: VideoInfo,
    stride: i32,
    frame_rate: (u32, u32),
    /// The frame the next ReadSample delivers.
    next_index: u32,
    started: bool,
}

// SAFETY: the source reader is a free-threaded (MTA) object; every call
// enters the multithreaded apartment first, and `&mut self` serialises them.
unsafe impl Send for MediaFoundationVideo {}

fn enter_mta(api: &MfApi) {
    // S_OK, S_FALSE (already) or RPC_E_CHANGED_MODE (an STA thread: Media
    // Foundation objects are agile, so the calls still work).
    // SAFETY: plain COM initialisation of the calling thread.
    unsafe { (api.ole.CoInitializeEx)(core::ptr::null_mut(), COINIT_MULTITHREADED) };
}

fn hr_err(what: &str, hr: HRESULT) -> String { format!("Media Foundation: {what} failed (0x{:08X})", hr as u32) }

/// A new media type with major type and subtype set.
fn media_type(api: &MfApi, major: &GUID, sub: &GUID) -> Result<ComPtr, String> {
    let mut p: VoidPtr = core::ptr::null_mut();
    // SAFETY: MFCreateMediaType writes a new IMFMediaType reference.
    let hr = unsafe { (api.plat.MFCreateMediaType)(&mut p) };
    // SAFETY: on success `p` is a new reference.
    let t = unsafe { ComPtr::from_raw(p) }.filter(|_| !failed(hr)).ok_or_else(|| hr_err("MFCreateMediaType", hr))?;
    // SAFETY: SetGUID(REFGUID, REFGUID) on a live IMFMediaType.
    unsafe {
        com_call!(t.as_ptr(), mt::SET_GUID, fn(*const GUID, *const GUID) -> HRESULT, &MF_MT_MAJOR_TYPE, major);
        com_call!(t.as_ptr(), mt::SET_GUID, fn(*const GUID, *const GUID) -> HRESULT, &MF_MT_SUBTYPE, sub);
    }
    Ok(t)
}

fn get_u64(t: &ComPtr, key: &GUID) -> Option<u64> {
    let mut v = 0u64;
    // SAFETY: GetUINT64(REFGUID, UINT64*) on a live IMFAttributes.
    let hr = unsafe { com_call!(t.as_ptr(), mt::GET_UINT_64, fn(*const GUID, *mut u64) -> HRESULT, key, &mut v) };
    (!failed(hr)).then_some(v)
}

fn get_u32(t: &ComPtr, key: &GUID) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: GetUINT32(REFGUID, UINT32*) on a live IMFAttributes.
    let hr = unsafe { com_call!(t.as_ptr(), mt::GET_UINT_32, fn(*const GUID, *mut u32) -> HRESULT, key, &mut v) };
    (!failed(hr)).then_some(v)
}

/// A source reader for `path` (video processing on: YUV to RGB32).
fn open_reader(api: &MfApi, path: &[u16]) -> Result<ComPtr, String> {
    let mut attrs: VoidPtr = core::ptr::null_mut();
    // SAFETY: MFCreateAttributes writes a new IMFAttributes reference.
    let hr = unsafe { (api.plat.MFCreateAttributes)(&mut attrs, 1) };
    // SAFETY: on success `attrs` is a new reference.
    let attrs = unsafe { ComPtr::from_raw(attrs) }.filter(|_| !failed(hr)).ok_or_else(|| hr_err("MFCreateAttributes", hr))?;
    // SAFETY: SetUINT32(REFGUID, UINT32) on a live IMFAttributes.
    unsafe {
        com_call!(attrs.as_ptr(), mt::SET_UINT_32, fn(*const GUID, u32) -> HRESULT, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
    };
    let mut reader: VoidPtr = core::ptr::null_mut();
    // SAFETY: NUL-terminated path; the call writes a new IMFSourceReader reference.
    let hr = unsafe { (api.rw.MFCreateSourceReaderFromURL)(path.as_ptr(), attrs.as_ptr(), &mut reader) };
    // SAFETY: on success `reader` is a new reference.
    unsafe { ComPtr::from_raw(reader) }.filter(|_| !failed(hr)).ok_or_else(|| hr_err("opening the file", hr))
}

impl MediaFoundationVideo {
    /// Opens a video file; its first video stream plays, decoded to RGBA.
    pub fn open(path: impl AsRef<Path>) -> Result<MediaFoundationVideo, String> {
        let api = mf_api().ok_or("Media Foundation is not available on this Windows")?;
        enter_mta(api);
        // SAFETY: MFStartup is reference-counted; Drop balances it.
        let hr = unsafe { (api.plat.MFStartup)(MF_VERSION, MFSTARTUP_FULL) };
        if failed(hr) {
            return Err(hr_err("MFStartup", hr));
        }
        let path: Vec<u16> = OsStr::new(path.as_ref()).encode_wide().chain(Some(0)).collect();
        let reader = match open_reader(api, &path) {
            Ok(r) => r,
            Err(e) => {
                // SAFETY: balances the MFStartup above.
                unsafe { (api.plat.MFShutdown)() };
                return Err(e);
            }
        };
        let mut v = MediaFoundationVideo {
            reader: ManuallyDrop::new(reader),
            path,
            info: VideoInfo::default(),
            stride: 0,
            frame_rate: (0, 1),
            next_index: 0,
            started: false,
        };
        v.configure(api)?;
        Ok(v)
    }

    /// Selects the first video stream as RGB32 and reads size, rate and length.
    fn configure(&mut self, api: &MfApi) -> Result<(), String> {
        let r = self.reader.as_ptr();
        let rgb = media_type(api, &MFMediaType_Video, &MFVideoFormat_RGB32)?;
        // SAFETY: IMFSourceReader calls with live interface pointers and valid out-pointers.
        unsafe {
            com_call!(r, rd::SET_STREAM_SELECTION, fn(u32, i32) -> HRESULT, MF_SOURCE_READER_ALL_STREAMS, 0);
            let hr = com_call!(r, rd::SET_STREAM_SELECTION, fn(u32, i32) -> HRESULT, MF_SOURCE_READER_FIRST_VIDEO_STREAM, 1);
            if failed(hr) {
                return Err("Media Foundation: the file has no video stream".into());
            }
            let hr = com_call!(r, rd::SET_CURRENT_MEDIA_TYPE, fn(u32, *mut u32, VoidPtr) -> HRESULT,
                               MF_SOURCE_READER_FIRST_VIDEO_STREAM, core::ptr::null_mut(), rgb.as_ptr());
            if failed(hr) {
                return Err(hr_err("choosing RGB32 output", hr));
            }
        }
        self.read_format()?;
        let mut duration = PROPVARIANT::default();
        // SAFETY: GetPresentationAttribute writes a PROPVARIANT; PropVariantClear frees it.
        let hr = unsafe {
            let hr = com_call!(r, rd::GET_PRESENTATION_ATTRIBUTE, fn(u32, *const GUID, *mut PROPVARIANT) -> HRESULT,
                               MF_SOURCE_READER_MEDIASOURCE, &MF_PD_DURATION, &mut duration);
            if !failed(hr) && duration.vt != VT_UI8 {
                (api.ole.PropVariantClear)(&mut duration);
            }
            hr
        };
        let seconds = if !failed(hr) && duration.vt == VT_UI8 { duration.u[0] as f64 / 1e7 } else { 0.0 };
        let (num, den) = self.frame_rate;
        let fps = if num > 0 && den > 0 { num as f64 / den as f64 } else { 25.0 };
        self.info.fps = fps as f32;
        self.info.frame_count = ((seconds * fps).round() as u32).max(1);
        self.info.duration = self.info.frame_count as f64 / fps;
        // An audio stream exists when it can be selected.
        let mut selected = 0i32;
        // SAFETY: GetStreamSelection(DWORD, BOOL*).
        let hr = unsafe { com_call!(r, rd::GET_STREAM_SELECTION, fn(u32, *mut i32) -> HRESULT, MF_SOURCE_READER_FIRST_AUDIO_STREAM, &mut selected) };
        self.info.has_audio = !failed(hr);
        Ok(())
    }

    /// Frame size, stride and rate of the current output type.
    fn read_format(&mut self) -> Result<(), String> {
        let mut t: VoidPtr = core::ptr::null_mut();
        // SAFETY: GetCurrentMediaType writes a new IMFMediaType reference.
        let hr = unsafe {
            com_call!(self.reader.as_ptr(), rd::GET_CURRENT_MEDIA_TYPE, fn(u32, *mut VoidPtr) -> HRESULT, MF_SOURCE_READER_FIRST_VIDEO_STREAM, &mut t)
        };
        // SAFETY: on success `t` is a new reference.
        let t = unsafe { ComPtr::from_raw(t) }.filter(|_| !failed(hr)).ok_or_else(|| hr_err("reading the video format", hr))?;
        let size = get_u64(&t, &MF_MT_FRAME_SIZE).ok_or("Media Foundation: no frame size")?;
        let (w, h) = ((size >> 32) as u32, size as u32);
        if w == 0 || h == 0 || w > vangui::video::VIDEO_MAX_DIMENSION || h > vangui::video::VIDEO_MAX_DIMENSION {
            return Err("Media Foundation: invalid frame size".into());
        }
        self.info.width = w;
        self.info.height = h;
        // RGB32 strides are top-down when positive; absent means tightly packed top-down.
        self.stride = get_u32(&t, &MF_MT_DEFAULT_STRIDE).map_or((w * 4) as i32, |s| s as i32);
        if let Some(r) = get_u64(&t, &MF_MT_FRAME_RATE) {
            self.frame_rate = ((r >> 32) as u32, r as u32);
        }
        Ok(())
    }

    /// 100-ns time of frame `index`.
    fn time_of(&self, index: u32) -> i64 {
        let (num, den) = self.frame_rate;
        if num == 0 || den == 0 {
            return (index as f64 / self.info.fps as f64 * 1e7) as i64;
        }
        (index as i64 * den as i64 * 10_000_000) / num as i64
    }

    /// Frame index of a 100-ns time.
    fn index_of(&self, time: i64) -> u32 {
        let fps = self.info.fps as f64;
        ((time as f64 / 1e7) * fps).round().max(0.0) as u32
    }

    fn copy_sample(&self, sample: &ComPtr, out: &mut VideoFrame) -> bool {
        let mut b: VoidPtr = core::ptr::null_mut();
        // SAFETY: ConvertToContiguousBuffer writes a new IMFMediaBuffer reference.
        let hr = unsafe { com_call!(sample.as_ptr(), smp::CONVERT_TO_CONTIGUOUS_BUFFER, fn(*mut VoidPtr) -> HRESULT, &mut b) };
        // SAFETY: on success `b` is a new reference.
        let Some(b) = (unsafe { ComPtr::from_raw(b) }).filter(|_| !failed(hr)) else { return false };
        let (w, h) = (self.info.width as usize, self.info.height as usize);
        let pitch = self.stride.unsigned_abs() as usize;
        let mut data: *mut u8 = core::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: Lock(BYTE**, DWORD* max, DWORD* current) / Unlock on a live buffer;
        // rows are read only inside the `len` bytes it reports.
        unsafe {
            if failed(com_call!(b.as_ptr(), buf::LOCK, fn(*mut *mut u8, *mut u32, *mut u32) -> HRESULT, &mut data, core::ptr::null_mut(), &mut len)) {
                return false;
            }
            let ok = pitch >= w * 4 && (len as usize) >= pitch * (h - 1) + w * 4;
            if ok {
                out.width = w as u32;
                out.height = h as u32;
                out.rgba.resize(w * h * 4, 0);
                let src = core::slice::from_raw_parts(data, len as usize);
                for y in 0..h {
                    let sy = if self.stride < 0 { h - 1 - y } else { y };
                    let row = &src[sy * pitch..sy * pitch + w * 4];
                    for (d, s) in out.rgba[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                        d.copy_from_slice(&[s[2], s[1], s[0], 255]); // BGRX -> RGBA
                    }
                }
            }
            com_call!(b.as_ptr(), buf::UNLOCK, fn() -> HRESULT);
            ok
        }
    }
}

impl VideoSource for MediaFoundationVideo {
    fn info(&self) -> VideoInfo { self.info }

    fn decode(&mut self, index: u32, out: &mut VideoFrame) -> bool {
        let Some(api) = mf_api() else { return false };
        enter_mta(api);
        let r = self.reader.as_ptr();
        if !self.started || index != self.next_index {
            // Reposition just before the target: the reader goes to the key frame before it.
            let mut at = PROPVARIANT { vt: VT_I8, ..Default::default() };
            at.u[0] = self.time_of(index).max(0) as u64;
            // SAFETY: SetCurrentPosition(REFGUID, REFPROPVARIANT).
            let hr = unsafe { com_call!(r, rd::SET_CURRENT_POSITION, fn(*const GUID, *const PROPVARIANT) -> HRESULT, &GUID_NULL, &at) };
            if failed(hr) {
                return false;
            }
            self.started = true;
        }
        for _ in 0..100_000 {
            let (mut stream, mut flags, mut time) = (0u32, 0u32, 0i64);
            let mut s: VoidPtr = core::ptr::null_mut();
            // SAFETY: synchronous ReadSample; `s` receives a new IMFSample reference or null.
            let hr = unsafe {
                com_call!(r, rd::READ_SAMPLE, fn(u32, u32, *mut u32, *mut u32, *mut i64, *mut VoidPtr) -> HRESULT,
                          MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &mut stream, &mut flags, &mut time, &mut s)
            };
            // SAFETY: `s` is null or a new reference.
            let sample = unsafe { ComPtr::from_raw(s) };
            if failed(hr) || flags & (MF_SOURCE_READERF_ERROR | MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                self.started = false; // the next call repositions
                return false;
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED != 0 && self.read_format().is_err() {
                return false;
            }
            let Some(sample) = sample else { continue }; // a stream tick
            let got = self.index_of(time);
            if got < index {
                continue; // decoding forward from the key frame
            }
            if !self.copy_sample(&sample, out) {
                return false;
            }
            self.next_index = got + 1;
            return true;
        }
        false
    }

    fn audio(&mut self) -> AudioClip {
        let Some(api) = mf_api() else { return AudioClip::default() };
        enter_mta(api);
        let Ok(reader) = open_reader(api, &self.path) else { return AudioClip::default() };
        let r = reader.as_ptr();
        let Ok(float) = media_type(api, &MFMediaType_Audio, &MFAudioFormat_Float) else { return AudioClip::default() };
        let (mut channels, mut rate) = (0u32, 0u32);
        // SAFETY: IMFSourceReader calls with live interfaces and valid out-pointers.
        unsafe {
            com_call!(r, rd::SET_STREAM_SELECTION, fn(u32, i32) -> HRESULT, MF_SOURCE_READER_ALL_STREAMS, 0);
            if failed(com_call!(r, rd::SET_STREAM_SELECTION, fn(u32, i32) -> HRESULT, MF_SOURCE_READER_FIRST_AUDIO_STREAM, 1))
                || failed(com_call!(r, rd::SET_CURRENT_MEDIA_TYPE, fn(u32, *mut u32, VoidPtr) -> HRESULT,
                                    MF_SOURCE_READER_FIRST_AUDIO_STREAM, core::ptr::null_mut(), float.as_ptr()))
            {
                return AudioClip::default();
            }
            let mut t: VoidPtr = core::ptr::null_mut();
            if !failed(com_call!(r, rd::GET_CURRENT_MEDIA_TYPE, fn(u32, *mut VoidPtr) -> HRESULT, MF_SOURCE_READER_FIRST_AUDIO_STREAM, &mut t)) {
                if let Some(t) = ComPtr::from_raw(t) {
                    channels = get_u32(&t, &MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
                    rate = get_u32(&t, &MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0);
                }
            }
        }
        if channels == 0 || channels > 64 || rate == 0 {
            return AudioClip::default();
        }
        let mut pcm: Vec<f32> = Vec::new();
        let cap = vangui::audio::AUDIO_MAX_SAMPLES as usize;
        loop {
            let (mut stream, mut flags, mut time) = (0u32, 0u32, 0i64);
            let mut s: VoidPtr = core::ptr::null_mut();
            // SAFETY: as in `decode`.
            let hr = unsafe {
                com_call!(r, rd::READ_SAMPLE, fn(u32, u32, *mut u32, *mut u32, *mut i64, *mut VoidPtr) -> HRESULT,
                          MF_SOURCE_READER_FIRST_AUDIO_STREAM, 0, &mut stream, &mut flags, &mut time, &mut s)
            };
            // SAFETY: `s` is null or a new reference.
            let sample = unsafe { ComPtr::from_raw(s) };
            if failed(hr) || flags & (MF_SOURCE_READERF_ERROR | MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let mut b: VoidPtr = core::ptr::null_mut();
            // SAFETY: ConvertToContiguousBuffer / Lock / Unlock on live objects; the
            // floats are read inside the `len` bytes Lock reports.
            unsafe {
                if failed(com_call!(sample.as_ptr(), smp::CONVERT_TO_CONTIGUOUS_BUFFER, fn(*mut VoidPtr) -> HRESULT, &mut b)) {
                    continue;
                }
                let Some(b) = ComPtr::from_raw(b) else { continue };
                let mut data: *mut u8 = core::ptr::null_mut();
                let mut len = 0u32;
                if !failed(com_call!(b.as_ptr(), buf::LOCK, fn(*mut *mut u8, *mut u32, *mut u32) -> HRESULT, &mut data, core::ptr::null_mut(), &mut len)) {
                    let bytes = core::slice::from_raw_parts(data, len as usize);
                    pcm.extend(bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                    com_call!(b.as_ptr(), buf::UNLOCK, fn() -> HRESULT);
                }
            }
            if pcm.len() > cap {
                pcm.truncate(cap);
                break;
            }
        }
        audio_make_clip(pcm, channels, rate)
    }
}

impl Drop for MediaFoundationVideo {
    fn drop(&mut self) {
        // SAFETY: the reader is released once, here, before the MFShutdown that
        // balances the MFStartup of `open` (Media Foundation objects must go first).
        unsafe {
            ManuallyDrop::drop(&mut self.reader);
            if let Some(api) = mf_api() {
                (api.plat.MFShutdown)();
            }
        }
    }
}
