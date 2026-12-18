//! Win32 audio output through waveOut (port of `backends/win32/vg_audio_win32.h`).
//!
//! Plays the VanGUI software mixer through the default Windows audio device. A
//! dedicated thread refills a small ring of 16-bit PCM buffers through an
//! [`AudioMixer`] handle, so it never touches UI-thread state. Available on
//! every Windows version (winmm), no COM.
//!
//! ```ignore
//! let mut audio = AudioDeviceWin32::default();
//! audio.open(ctx.audio_mixer(), 48000, 2, 1024);
//! // ...
//! audio.close();          // or let Drop do it
//! ```

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use vangui::audio::{audio_mix_mixer, AudioMixer};

use crate::backends::sys::win32::*;

/// Number of buffers in the ring.
pub const BUFFER_COUNT: usize = 4;

/// What the mixing thread owns (moved there by `open`).
struct Ring {
    device: HWAVEOUT,
    event: HANDLE,
    headers: Box<[WAVEHDR; BUFFER_COUNT]>,
    pcm: Vec<Vec<i16>>,
    mix: Vec<f32>,
    mixer: AudioMixer,
    frames: u32,
    channels: u32,
    sample_rate: u32,
}

// The waveOut handle, event and buffers are only used by one thread at a time
// (the mixing thread while it runs, the owner after it joined).
unsafe impl Send for Ring {}

/// The default output device fed by the mixer (`VgAudioDeviceWin32`).
pub struct AudioDeviceWin32 {
    ring: Option<Box<Ring>>,
    thread: Option<JoinHandle<Box<Ring>>>,
    running: Arc<AtomicBool>,
    underruns: Arc<AtomicU64>,
    /// The device and event, kept to stop and close after the thread joined.
    device: HWAVEOUT,
    event: HANDLE,
    sample_rate: u32,
}

impl Default for AudioDeviceWin32 {
    fn default() -> Self {
        AudioDeviceWin32 {
            ring: None,
            thread: None,
            running: Arc::new(AtomicBool::new(false)),
            underruns: Arc::new(AtomicU64::new(0)),
            device: core::ptr::null_mut(),
            event: core::ptr::null_mut(),
            sample_rate: 48000,
        }
    }
}

impl AudioDeviceWin32 {
    /// Opens the default output and starts pulling `mixer`. `buffer_frames` is
    /// the size of each of the [`BUFFER_COUNT`] buffers (latency trade-off;
    /// C++ defaults: 48000 Hz, 2 channels, 1024 frames).
    pub fn open(&mut self, mixer: AudioMixer, sample_rate: u32, channels: u32, buffer_frames: u32) -> bool {
        self.close();
        if channels == 0 || channels > 2 || !(8000..=192000).contains(&sample_rate) {
            return false;
        }
        let frames = buffer_frames.clamp(64, 16384);
        // SAFETY: plain Win32 / waveOut calls; every handle is checked and closed on failure.
        unsafe {
            let event = CreateEventW(core::ptr::null_mut(), FALSE, FALSE, core::ptr::null());
            if event.is_null() {
                return false;
            }
            let block = (channels * 2) as WORD;
            let fmt = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM,
                nChannels: channels as WORD,
                nSamplesPerSec: sample_rate,
                wBitsPerSample: 16,
                nBlockAlign: block,
                nAvgBytesPerSec: sample_rate * block as DWORD,
                cbSize: 0,
            };
            let mut device: HWAVEOUT = core::ptr::null_mut();
            if waveOutOpen(&mut device, WAVE_MAPPER, &fmt, event as usize, 0, CALLBACK_EVENT) != MMSYSERR_NOERROR {
                CloseHandle(event);
                return false;
            }
            let samples = frames as usize * channels as usize;
            let mut ring = Box::new(Ring {
                device,
                event,
                headers: Box::new([WAVEHDR::default(); BUFFER_COUNT]),
                pcm: (0..BUFFER_COUNT).map(|_| vec![0i16; samples]).collect(),
                mix: vec![0.0; samples],
                mixer,
                frames,
                channels,
                sample_rate,
            });
            self.device = device;
            self.event = event;
            for i in 0..BUFFER_COUNT {
                let data = ring.pcm[i].as_mut_ptr() as *mut core::ffi::c_char;
                let h = &mut ring.headers[i];
                *h = WAVEHDR::default();
                h.lpData = data;
                h.dwBufferLength = (samples * 2) as DWORD;
                if waveOutPrepareHeader(device, h, core::mem::size_of::<WAVEHDR>() as UINT) != MMSYSERR_NOERROR {
                    self.ring = Some(ring);
                    self.close();
                    return false;
                }
                h.dwFlags |= WHDR_DONE; // "free": the thread fills it first
            }
            self.sample_rate = sample_rate;
            self.running.store(true, Ordering::SeqCst);
            let (running, underruns) = (self.running.clone(), self.underruns.clone());
            self.thread = Some(std::thread::spawn(move || {
                let mut ring = ring;
                run(&mut ring, &running, &underruns);
                ring
            }));
        }
        true
    }

    pub fn close(&mut self) {
        if let Some(t) = self.thread.take() {
            self.running.store(false, Ordering::SeqCst);
            if !self.event.is_null() {
                // SAFETY: our event.
                unsafe { SetEvent(self.event) };
            }
            if let Ok(ring) = t.join() {
                self.ring = Some(ring);
            }
        }
        // SAFETY: the thread has joined: the buffers and handles are ours again.
        unsafe {
            if !self.device.is_null() {
                waveOutReset(self.device); // returns every queued buffer
                if let Some(ring) = self.ring.as_mut() {
                    for h in ring.headers.iter_mut() {
                        if h.dwFlags & WHDR_PREPARED != 0 {
                            waveOutUnprepareHeader(self.device, h, core::mem::size_of::<WAVEHDR>() as UINT);
                        }
                    }
                }
                waveOutClose(self.device);
                self.device = core::ptr::null_mut();
            }
            if !self.event.is_null() {
                CloseHandle(self.event);
                self.event = core::ptr::null_mut();
            }
        }
        self.ring = None;
    }

    pub fn is_open(&self) -> bool { !self.device.is_null() }
    pub fn sample_rate(&self) -> u32 { self.sample_rate }
    /// Times every buffer had run dry before the thread refilled it.
    pub fn underruns(&self) -> u64 { self.underruns.load(Ordering::SeqCst) }
}

fn run(ring: &mut Ring, running: &AtomicBool, underruns: &AtomicU64) {
    while running.load(Ordering::SeqCst) {
        let mut queued_any = false;
        let mut free_buffers = 0;
        for i in 0..BUFFER_COUNT {
            if !running.load(Ordering::SeqCst) {
                break;
            }
            if ring.headers[i].dwFlags & WHDR_DONE == 0 {
                continue; // still playing
            }
            free_buffers += 1;
            audio_mix_mixer(Some(&ring.mixer), &mut ring.mix, ring.frames, ring.channels, ring.sample_rate);
            for (o, &m) in ring.pcm[i].iter_mut().zip(ring.mix.iter()) {
                *o = (m.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            }
            let h = &mut ring.headers[i];
            h.dwFlags &= !WHDR_DONE;
            // SAFETY: prepared header whose buffer stays alive in `ring`.
            if unsafe { waveOutWrite(ring.device, h, core::mem::size_of::<WAVEHDR>() as UINT) } != MMSYSERR_NOERROR {
                h.dwFlags |= WHDR_DONE;
                running.store(false, Ordering::SeqCst); // device lost: stop quietly
                break;
            }
            queued_any = true;
        }
        if free_buffers == BUFFER_COUNT && queued_any {
            underruns.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: our event handle.
        unsafe { WaitForSingleObject(ring.event, 100) };
    }
}

impl Drop for AudioDeviceWin32 {
    fn drop(&mut self) { self.close(); }
}
