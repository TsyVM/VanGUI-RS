//! DXGI declarations (dxgi.h, dxgi1_2.h, dxgi1_4.h, dxgiformat.h, dxgitype.h).

use super::win32::{BOOL, HWND};
use super::{VoidPtr, GUID, HRESULT};

pub type DXGI_FORMAT = u32;
pub const DXGI_FORMAT_UNKNOWN: DXGI_FORMAT = 0;
pub const DXGI_FORMAT_R32G32B32A32_TYPELESS: DXGI_FORMAT = 1;
pub const DXGI_FORMAT_R16G16B16A16_TYPELESS: DXGI_FORMAT = 9;
pub const DXGI_FORMAT_R10G10B10A2_TYPELESS: DXGI_FORMAT = 23;
pub const DXGI_FORMAT_R8G8B8A8_TYPELESS: DXGI_FORMAT = 27;
pub const DXGI_FORMAT_B8G8R8A8_TYPELESS: DXGI_FORMAT = 90;
pub const DXGI_FORMAT_B8G8R8X8_TYPELESS: DXGI_FORMAT = 92;
pub const DXGI_FORMAT_R32G32B32A32_FLOAT: DXGI_FORMAT = 2;
pub const DXGI_FORMAT_R16G16B16A16_FLOAT: DXGI_FORMAT = 10;
pub const DXGI_FORMAT_R32G32_FLOAT: DXGI_FORMAT = 16;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: DXGI_FORMAT = 28;
pub const DXGI_FORMAT_R32_UINT: DXGI_FORMAT = 42;
pub const DXGI_FORMAT_R16_UINT: DXGI_FORMAT = 57;
pub const DXGI_FORMAT_B8G8R8A8_UNORM: DXGI_FORMAT = 87;

pub const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
pub const DXGI_SWAP_EFFECT_DISCARD: u32 = 0;
pub const DXGI_SWAP_EFFECT_SEQUENTIAL: u32 = 1;
pub const DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL: u32 = 3;
pub const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
pub const DXGI_MWA_NO_ALT_ENTER: u32 = 2;
pub const DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT: u32 = 64;
pub const DXGI_SCALING_STRETCH: u32 = 0;
pub const DXGI_ALPHA_MODE_UNSPECIFIED: u32 = 0;
pub const DXGI_STATUS_OCCLUDED: HRESULT = 0x087A_0001;
pub const DXGI_ERROR_DEVICE_REMOVED: HRESULT = 0x887A_0005u32 as i32;
pub const DXGI_ERROR_DEVICE_RESET: HRESULT = 0x887A_0007u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DXGI_RATIONAL {
    pub Numerator: u32,
    pub Denominator: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DXGI_MODE_DESC {
    pub Width: u32,
    pub Height: u32,
    pub RefreshRate: DXGI_RATIONAL,
    pub Format: DXGI_FORMAT,
    pub ScanlineOrdering: u32,
    pub Scaling: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DXGI_SAMPLE_DESC {
    pub Count: u32,
    pub Quality: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DXGI_SWAP_CHAIN_DESC {
    pub BufferDesc: DXGI_MODE_DESC,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub BufferUsage: u32,
    pub BufferCount: u32,
    pub OutputWindow: HWND,
    pub Windowed: BOOL,
    pub SwapEffect: u32,
    pub Flags: u32,
}

impl Default for DXGI_SWAP_CHAIN_DESC {
    fn default() -> Self {
        DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC::default(),
            SampleDesc: DXGI_SAMPLE_DESC::default(),
            BufferUsage: 0,
            BufferCount: 0,
            OutputWindow: core::ptr::null_mut(),
            Windowed: 0,
            SwapEffect: 0,
            Flags: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DXGI_SWAP_CHAIN_DESC1 {
    pub Width: u32,
    pub Height: u32,
    pub Format: DXGI_FORMAT,
    pub Stereo: BOOL,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub BufferUsage: u32,
    pub BufferCount: u32,
    pub Scaling: u32,
    pub SwapEffect: u32,
    pub AlphaMode: u32,
    pub Flags: u32,
}

#[link(name = "dxgi", kind = "raw-dylib")]
extern "system" {
    pub fn CreateDXGIFactory(riid: *const GUID, factory: *mut VoidPtr) -> HRESULT;
    pub fn CreateDXGIFactory1(riid: *const GUID, factory: *mut VoidPtr) -> HRESULT;
}

/// `IDXGISwapChain::Present`.
///
/// # Safety
/// `swap_chain` is a live `IDXGISwapChain*`.
pub unsafe fn swap_chain_present(swap_chain: VoidPtr, sync_interval: u32, flags: u32) -> HRESULT {
    unsafe { crate::com_call!(swap_chain, super::vtbl::idxgiswapchain::PRESENT, fn(u32, u32) -> HRESULT, sync_interval, flags) }
}

/// `IDXGISwapChain::ResizeBuffers` (release every reference to the buffers first).
///
/// # Safety
/// `swap_chain` is a live `IDXGISwapChain*`.
pub unsafe fn swap_chain_resize_buffers(swap_chain: VoidPtr, count: u32, width: u32, height: u32, format: DXGI_FORMAT, flags: u32) -> HRESULT {
    unsafe {
        crate::com_call!(swap_chain, super::vtbl::idxgiswapchain::RESIZE_BUFFERS, fn(u32, u32, u32, DXGI_FORMAT, u32) -> HRESULT, count, width, height,
                         format, flags)
    }
}

/// `IDXGISwapChain::GetBuffer` (new reference to buffer `index` as `iid`).
///
/// # Safety
/// `swap_chain` is a live `IDXGISwapChain*`; `out` is writable.
pub unsafe fn swap_chain_get_buffer(swap_chain: VoidPtr, index: u32, iid: &GUID, out: *mut VoidPtr) -> HRESULT {
    unsafe {
        crate::com_call!(swap_chain, super::vtbl::idxgiswapchain::GET_BUFFER, fn(u32, *const GUID, *mut VoidPtr) -> HRESULT, index, iid, out)
    }
}
