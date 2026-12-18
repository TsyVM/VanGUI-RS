//! Media Foundation: the part the MP4 / H.264 video source uses (mfapi.h,
//! mfidl.h, mfreadwrite.h, propidl.h). Loaded at run time: Windows N editions
//! have no Media Foundation unless the Media Feature Pack is installed, and
//! an application that never plays MP4 should not depend on it. Method slots
//! of the interfaces are in `vtbl.rs` (`imfsourcereader` and friends); the
//! GUIDs below are the SDK's; `PROPVARIANT` is checked by `layout_tests.rs`.

#![allow(non_upper_case_globals, non_snake_case)]

use super::{Library, VoidPtr, GUID, HRESULT};

/// `MF_VERSION` (MF_SDK_VERSION 2, MF_API_VERSION 0x70).
pub const MF_VERSION: u32 = 0x0002_0070;
pub const MFSTARTUP_FULL: u32 = 0;
pub const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
pub const MF_SOURCE_READER_FIRST_AUDIO_STREAM: u32 = 0xFFFF_FFFD;
pub const MF_SOURCE_READER_ALL_STREAMS: u32 = 0xFFFF_FFFE;
pub const MF_SOURCE_READER_MEDIASOURCE: u32 = 0xFFFF_FFFF;
pub const MF_SOURCE_READERF_ERROR: u32 = 0x1;
pub const MF_SOURCE_READERF_ENDOFSTREAM: u32 = 0x2;
pub const MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED: u32 = 0x20;
pub const COINIT_MULTITHREADED: u32 = 0;
pub const VT_I8: u16 = 20;
pub const VT_UI8: u16 = 21;

const fn g(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> GUID { GUID::new(d1, d2, d3, d4) }
pub const GUID_NULL: GUID = g(0, 0, 0, [0; 8]);
pub const MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING: GUID = g(0xfb394f3d, 0xccf1, 0x42ee, [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d]);
pub const MF_MT_MAJOR_TYPE: GUID = g(0x48eba18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
pub const MF_MT_SUBTYPE: GUID = g(0xf7e34c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
pub const MF_MT_FRAME_SIZE: GUID = g(0x1652c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
pub const MF_MT_FRAME_RATE: GUID = g(0xc459a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
pub const MF_MT_DEFAULT_STRIDE: GUID = g(0x644b4e48, 0x1e02, 0x4516, [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6]);
pub const MF_MT_AUDIO_NUM_CHANNELS: GUID = g(0x37e48bf5, 0x645e, 0x4c5b, [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a]);
pub const MF_MT_AUDIO_SAMPLES_PER_SECOND: GUID = g(0x5faeeae7, 0x0290, 0x4c31, [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba]);
pub const MF_PD_DURATION: GUID = g(0x6c990d33, 0xbb8e, 0x477a, [0x85, 0x98, 0x0d, 0x5d, 0x96, 0xfc, 0xd8, 0x8a]);
pub const MFMediaType_Video: GUID = g(0x73646976, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
pub const MFMediaType_Audio: GUID = g(0x73647561, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
/// `MFVideoFormat_RGB32`: D3DFMT_X8R8G8B8 (22) in the base video GUID.
pub const MFVideoFormat_RGB32: GUID = g(0x0000_0016, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
/// `MFAudioFormat_Float`: WAVE_FORMAT_IEEE_FLOAT (3) in the base audio GUID.
pub const MFAudioFormat_Float: GUID = g(0x0000_0003, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);

/// `PROPVARIANT`: the type tag and the union as raw words (`u`): the
/// position given to `SetCurrentPosition` (VT_I8) and the duration read
/// back (VT_UI8) are the first word.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PROPVARIANT {
    pub vt: u16,
    pub wReserved1: u16,
    pub wReserved2: u16,
    pub wReserved3: u16,
    pub u: [u64; 2],
}

crate::dyn_api! {
    /// mfplat.dll
    pub struct MfPlat: "system" {
        MFStartup: fn(u32, u32) -> HRESULT,
        MFShutdown: fn() -> HRESULT,
        MFCreateAttributes: fn(*mut VoidPtr, u32) -> HRESULT,
        MFCreateMediaType: fn(*mut VoidPtr) -> HRESULT,
    }
}

crate::dyn_api! {
    /// mfreadwrite.dll
    pub struct MfReadWrite: "system" {
        MFCreateSourceReaderFromURL: fn(*const u16, VoidPtr, *mut VoidPtr) -> HRESULT,
    }
}

crate::dyn_api! {
    /// ole32.dll
    pub struct Ole32: "system" {
        CoInitializeEx: fn(VoidPtr, u32) -> HRESULT,
        PropVariantClear: fn(*mut PROPVARIANT) -> HRESULT,
    }
}

/// The three libraries, loaded once for the process and never unloaded
/// (Media Foundation's own threads may outlive any one player).
pub struct MfApi {
    pub plat: MfPlat,
    pub rw: MfReadWrite,
    pub ole: Ole32,
    _libs: [Library; 3],
}

/// Media Foundation, or None when this Windows has none.
pub fn mf_api() -> Option<&'static MfApi> {
    static API: std::sync::OnceLock<Option<MfApi>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        let mut libs = [Library::open("mfplat.dll")?, Library::open("mfreadwrite.dll")?, Library::open("ole32.dll")?];
        for l in libs.iter_mut() {
            l.keep_loaded();
        }
        let (plat, rw, ole) = (MfPlat::load(&libs[0])?, MfReadWrite::load(&libs[1])?, Ole32::load(&libs[2])?);
        Some(MfApi { plat, rw, ole, _libs: libs })
    })
    .as_ref()
}
