//! Port of `tests/test_win32_runtime.vg`: the Windows backends at run time
//! (Win32 platform + Direct3D 9 / 10 / 11 / 12).
//!
//! Opens a real window through [`PlatformWin32`], drives it with real window
//! messages (mouse, keyboard, text) and checks that VanGUI saw them, then
//! renders the same frame with each Direct3D renderer, reads the render target
//! back and compares it with the software renderer:
//!
//! * Direct3D 11, renderer-owned device + swap chain (GPU, else WARP)
//! * Direct3D 11, application-owned device, offscreen target, state restored
//! * Direct3D 10, application-owned device, offscreen target
//! * Direct3D 9, application-owned device, window back buffer, device reset
//! * Direct3D 12, offscreen target (default adapter, else WARP), textures
//!   created before a command list exists
//!
//! Beyond the C++ test: a backdrop-blur panel is drawn with each Direct3D
//! renderer and compared with the software blur (same pipeline, `vg_blur.h`);
//! Direct3D 12 also draws more frames (both frames in flight, the atlas
//! replaced in place, deferred releases draining) and runs the application
//! descriptor-heap model with an application texture; and when the D3D12 debug
//! layer is installed (Windows "Graphics Tools"), it is on and any error it
//! reports fails the test. An overlay platform attached to the window must
//! keep the messages forwarded to it before `new_frame()` (the C++ lost them:
//! see the backend's module notes). A renderer whose device cannot be created on this
//! machine is reported as skipped; a device that exists but draws wrongly
//! fails the test. Without a window station the whole test is skipped, as the
//! C++ one exits 77.
//!
//! As in C++, a failed check is recorded and the test goes on (so resources are
//! still released); the test fails at the end listing every failed check.
//! Run with `--nocapture` to see the per-renderer match percentages.

#![cfg(windows)]

mod common;

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::OnceLock;

use common::check_pending_input;
use vangui::platform::{Platform, Renderer};
use vangui::{Color, Cond, Context, Key, MouseCursor, TextureId, Vec2};
use vangui::backends::dx10::RendererDx10;
use vangui::backends::dx11::RendererDx11;
use vangui::backends::dx12::RendererDx12;
use vangui::backends::dx9::RendererDx9;
use vangui::backends::sys::d3d::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
use vangui::backends::sys::d3d12::{
    command_allocator_reset, debug_enable_debug_layer, fence_completed_value, fence_set_event_on_completion, heap_cpu_start, heap_gpu_start,
    info_queue_take_messages, resource_map, resource_unmap, CommandQueue, D3D12CreateDevice, D3D12GetDebugInterface, GraphicsCommandList,
    D3D12_CLEAR_VALUE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_DESCRIPTOR_HEAP_DESC,
    D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_TYPE_RTV, D3D12_FENCE_FLAG_NONE,
    D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK,
    D3D12_MESSAGE_SEVERITY_ERROR, D3D12_MESSAGE_SEVERITY_WARNING, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_RANGE, D3D12_RESOURCE_BARRIER,
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_TEXTURE_COPY_LOCATION,
    D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
};
use vangui::backends::sys::dxgi::CreateDXGIFactory1;
use vangui::backends::sys::win32::{CloseHandle, CreateEventW, WaitForSingleObject, HANDLE, INFINITE};
use vangui::backends::sys::{failed, ComPtr, GUID, HRESULT};
use vangui::backends::sys::d3d10::{
    texture2d_map, texture2d_unmap, D3D10CreateDevice, D3D10_BIND_RENDER_TARGET, D3D10_CPU_ACCESS_READ, D3D10_DRIVER_TYPE_HARDWARE,
    D3D10_DRIVER_TYPE_WARP, D3D10_MAPPED_TEXTURE2D, D3D10_MAP_READ, D3D10_PRIMITIVE_TOPOLOGY_LINELIST, D3D10_SDK_VERSION,
    D3D10_TEXTURE2D_DESC, D3D10_USAGE_DEFAULT, D3D10_USAGE_STAGING,
};
use vangui::backends::sys::d3d11::{
    texture2d_get_desc, D3D11CreateDevice, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
    D3D11_PRIMITIVE_TOPOLOGY_LINELIST, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT,
};
use vangui::backends::sys::d3d9::{
    surface_lock_rect, surface_unlock_rect, Direct3D9, Direct3DCreate9, D3DADAPTER_DEFAULT, D3DBACKBUFFER_TYPE_MONO, D3DCLEAR_TARGET,
    D3DCREATE_HARDWARE_VERTEXPROCESSING, D3DCREATE_SOFTWARE_VERTEXPROCESSING, D3DDEVTYPE_HAL, D3DFILL_SOLID, D3DFILL_WIREFRAME,
    D3DFMT_X8R8G8B8, D3DLOCKED_RECT, D3DLOCK_READONLY, D3DPOOL_SYSTEMMEM, D3DPRESENT_INTERVAL_IMMEDIATE, D3DPRESENT_PARAMETERS,
    D3DRS_FILLMODE, D3DRS_ZENABLE, D3DSWAPEFFECT_COPY, D3D_SDK_VERSION,
};
use vangui::backends::sys::dxgi::{swap_chain_get_buffer, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use vangui::backends::sys::{d3d10, d3d11, d3d12, d3d9};
use vangui::backends::sys::win32::{HWND, RECT, VK_BACK, WHEEL_DELTA, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
                                  WM_MOUSEMOVE, WM_MOUSEWHEEL};
use vangui::backends::sys::{release, succeeded, vtbl, VoidPtr};
use vangui::backends::win32::PlatformWin32;
use vangui::software::SoftwareRenderer;

#[link(name = "user32", kind = "raw-dylib")]
extern "system" {
    fn PostMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> i32;
}

const MK_LBUTTON: usize = 0x0001;

fn make_lparam(lo: i32, hi: i32) -> isize { (((hi as u16 as u32) << 16) | (lo as u16 as u32)) as isize }

/// `CHECK(cond)`: records the failure and goes on.
macro_rules! check {
    ($t:expr, $cond:expr) => {{
        let ok: bool = $cond;
        if !ok {
            let msg = format!("FAIL {}:{}: {}", file!(), line!(), stringify!($cond));
            println!("{msg}");
            $t.failures.push(msg);
        }
    }};
}

/// What the scene keeps between frames (the C++ globals and `static bool flag`).
struct Scene {
    clicks: i32,
    typed: String,
    flag: bool,
}

/// The run's state: the window size the pictures are compared at, the scene,
/// and the failed checks / skipped renderers.
struct T {
    w: u32,
    h: u32,
    scene: Scene,
    failures: Vec<String>,
    skipped: i32,
}

fn build_scene(ctx: &mut Context, s: &mut Scene) {
    ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
    ctx.set_next_window_size(Vec2::new(300.0, 260.0));
    if ctx.begin("Win32 runtime") {
        ctx.text("Direct3D vs software");
        let _ = ctx.checkbox("Checkbox", &mut s.flag);
        let mut v = 0.25f32;
        let _ = ctx.slider_float("Slider", &mut v, 0.0, 1.0);
        if ctx.button_with("Click me", Vec2::new(120.0, 28.0)) {
            s.clicks += 1;
        }
        ctx.progress_bar(0.6);
        let _ = ctx.input_text("Name", &mut s.typed);
        for i in 0..8 {
            ctx.text(format!("Line {i} of clipped content"));
        }
    }
    ctx.end();
    ctx.foreground_draw_list().add_rect_filled(Vec2::new(300.0, 280.0), Vec2::new(390.0, 310.0), Color::rgba(200, 60, 60, 255));
}

/// The software renderer's picture of the frame (`Reference`).
struct Reference {
    sw: SoftwareRenderer,
    sw_atlas: TextureId,
    pixels: Vec<u8>,
}

impl Reference {
    fn new(ctx: &mut Context, w: u32, h: u32) -> Reference {
        let mut sw = SoftwareRenderer::new();
        let _ = sw.init();
        sw.resize(w, h);
        sw.set_clear_color(Color::rgba(20, 22, 28, 255));
        sw.upload_font_atlas(ctx.font_atlas_mut());
        let sw_atlas = ctx.font_atlas().tex_id();
        Reference { sw, sw_atlas, pixels: Vec::new() }
    }

    fn render(&mut self, ctx: &mut Context, s: &mut Scene) {
        ctx.font_atlas_mut().set_tex_id(self.sw_atlas);
        ctx.new_frame();
        build_scene(ctx, s);
        ctx.render();
        self.sw.new_frame();
        self.sw.render_draw_data(&ctx.draw_data());
        self.pixels = self.sw.pixels().to_vec();
    }
}

/// Share of pixels within 24 levels per channel of the reference. `pixels` is
/// top-down RGBA (or BGRA with `bgra`), `pitch` bytes per row.
///
/// # Safety
/// `pixels` points to `h` rows of `pitch` bytes, each holding `w` 4-byte pixels.
unsafe fn compare(t: &T, reference: &Reference, pixels: *const c_void, pitch: usize, bgra: bool) -> f64 {
    let (w, h) = (t.w as usize, t.h as usize);
    // SAFETY: per the contract above.
    let src = unsafe { std::slice::from_raw_parts(pixels as *const u8, pitch * (h - 1) + w * 4) };
    let (mut close, mut total) = (0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            let a = &reference.pixels[(y * w + x) * 4..];
            let b = &src[y * pitch + x * 4..];
            let dr = (a[0] as i32 - b[if bgra { 2 } else { 0 }] as i32).abs();
            let dg = (a[1] as i32 - b[1] as i32).abs();
            let db = (a[2] as i32 - b[if bgra { 0 } else { 2 }] as i32).abs();
            if dr.max(dg).max(db) <= 24 {
                close += 1;
            }
            total += 1;
        }
    }
    close as f64 / total as f64
}

fn report(t: &mut T, name: &str, matched: f64) {
    println!("{name} vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(t, matched > 0.97);
}

fn skip(t: &mut T, what: &str) {
    println!("SKIPPED: {what}");
    t.skipped += 1;
}

fn add_ref_release(p: VoidPtr) -> u32 {
    // SAFETY: live COM object; AddRef / Release are slots 1 / 2 of every interface.
    unsafe {
        vangui::com_call!(p, vtbl::iunknown::ADD_REF, fn() -> u32);
        vangui::com_call!(p, vtbl::iunknown::RELEASE, fn() -> u32)
    }
}

fn release_count(p: VoidPtr) -> u32 {
    // SAFETY: live COM object whose reference the caller hands back.
    unsafe { vangui::com_call!(p, vtbl::iunknown::RELEASE, fn() -> u32) }
}

// ---------------------------------------------------------------------------
// Win32 platform: real window messages
// ---------------------------------------------------------------------------

fn frame(t: &mut T, ctx: &mut Context, platform: &mut PlatformWin32) {
    platform.new_frame();
    let events = platform.poll_events().to_vec();
    platform.sync_context(ctx);
    ctx.feed_events(&events);
    ctx.set_display_size(platform.display_size());
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();
}

fn post(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) {
    // SAFETY: posting to our own live window.
    unsafe { PostMessageW(hwnd, msg, wparam, lparam) };
}

fn mouse(hwnd: HWND, msg: u32, x: f32, y: f32) {
    post(hwnd, msg, if msg == WM_LBUTTONDOWN { MK_LBUTTON } else { 0 }, make_lparam(x as i32, y as i32));
}

fn test_platform_input(t: &mut T, ctx: &mut Context, platform: &mut PlatformWin32) {
    let hwnd = platform.hwnd();
    for _ in 0..3 {
        frame(t, ctx, platform);
    }
    check!(t, platform.time_seconds() >= 0.0);
    check!(t, platform.dpi_scale() > 0.0);

    // Click the button: probe down the left column until a press/release pair lands on it.
    let mut button_y = 0.0f32;
    let mut y = 60.0f32;
    while y < 200.0 && button_y == 0.0 {
        let before = t.scene.clicks;
        mouse(hwnd, WM_MOUSEMOVE, 60.0, y);
        frame(t, ctx, platform);
        mouse(hwnd, WM_LBUTTONDOWN, 60.0, y);
        frame(t, ctx, platform);
        mouse(hwnd, WM_LBUTTONUP, 60.0, y);
        frame(t, ctx, platform);
        frame(t, ctx, platform);
        if t.scene.clicks > before {
            button_y = y;
        }
        y += 6.0;
    }
    check!(t, button_y > 0.0);

    // Focus the text field below the button, then type through WM_CHAR
    // (including a surrogate pair) and edit with a real WM_KEYDOWN.
    let mut focused = false;
    let mut y = button_y + 20.0;
    while y < 220.0 && !focused {
        mouse(hwnd, WM_MOUSEMOVE, 60.0, y);
        frame(t, ctx, platform);
        mouse(hwnd, WM_LBUTTONDOWN, 60.0, y);
        frame(t, ctx, platform);
        mouse(hwnd, WM_LBUTTONUP, 60.0, y);
        frame(t, ctx, platform);
        focused = ctx.want_text_input();
        y += 6.0;
    }
    check!(t, focused);
    for c in [b'H' as u16, b'i' as u16, 0x00E9, 0xD83D, 0xDE00] {
        post(hwnd, WM_CHAR, c as usize, 0);
    }
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    check!(t, t.scene.typed == "Hi\u{e9}\u{1F600}"); // "Hié" + U+1F600
    post(hwnd, WM_KEYDOWN, VK_BACK as usize, 0);
    frame(t, ctx, platform);
    post(hwnd, WM_KEYUP, VK_BACK as usize, 0);
    frame(t, ctx, platform);
    check!(t, t.scene.typed == "Hi\u{e9}");
    if t.scene.typed != "Hi\u{e9}" {
        // Seen once in 16 runs (2026-12-18): a real WM_KILLFOCUS from desktop
        // activity in the same frame resets the held Backspace before it is read.
        println!("  typed {:?}, app focused {}", t.scene.typed, ctx.is_app_focused());
    }
    // Letters, digits and modifiers all map (the 1.x-era backend only knew 32 keys).
    post(hwnd, WM_KEYDOWN, b'S' as usize, 0);
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    check!(t, ctx.is_key_down(Key::S));
    post(hwnd, WM_KEYUP, b'S' as usize, 0);
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    check!(t, !ctx.is_key_down(Key::S));
    post(hwnd, WM_KEYDOWN, b'7' as usize, 0);
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    check!(t, ctx.is_key_down(Key::Num7));
    post(hwnd, WM_KEYUP, b'7' as usize, 0);
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    post(hwnd, WM_MOUSEWHEEL, ((WHEEL_DELTA as u32) << 16) as usize, make_lparam(100, 100));
    frame(t, ctx, platform);

    // Leave the field so the caret does not blink into the pictures.
    let right = t.w as f32 - 10.0;
    mouse(hwnd, WM_MOUSEMOVE, right, 8.0);
    frame(t, ctx, platform);
    mouse(hwnd, WM_LBUTTONDOWN, right, 8.0);
    frame(t, ctx, platform);
    mouse(hwnd, WM_LBUTTONUP, right, 8.0);
    frame(t, ctx, platform);
    frame(t, ctx, platform);
    check!(t, !ctx.want_text_input());

    platform.set_clipboard_text("vangui clipboard \u{e9}");
    let clip = platform.clipboard_text();
    if !clip.is_empty() {
        check!(t, clip == "vangui clipboard \u{e9}"); // empty = no clipboard service (headless)
    }
    for c in [
        MouseCursor::None,
        MouseCursor::Arrow,
        MouseCursor::TextInput,
        MouseCursor::ResizeNS,
        MouseCursor::ResizeEW,
        MouseCursor::ResizeNESW,
        MouseCursor::ResizeNWSE,
        MouseCursor::Move,
        MouseCursor::Hand,
        MouseCursor::NotAllowed,
        MouseCursor::Wait,
        MouseCursor::Progress,
    ] {
        platform.set_cursor(c);
    }
}

/// Fix over C++: in `attach()` mode the host's window procedure forwards
/// messages to `feed_message()` whenever its own message loop runs; those that
/// arrive before `new_frame()` are not lost. A second platform attaches to the
/// test's window as an overlay would (and leaves it alone on shutdown).
fn test_attach_pending_input(t: &mut T, platform: &PlatformWin32) {
    let hwnd = platform.hwnd();
    let mut overlay = PlatformWin32::new();
    check!(t, overlay.attach(hwnd));
    check!(t, !overlay.attach(hwnd)); // already attached
    t.failures.extend(check_pending_input(&mut overlay, |p, x, y| {
        p.feed_message(hwnd, WM_MOUSEMOVE, 0, make_lparam(x as i32, y as i32));
    }));
    overlay.shutdown();
    check!(t, overlay.hwnd().is_null());
    check!(t, !platform.hwnd().is_null() && platform.display_size().x > 0.0); // the host window survives
}

/// The font atlas as an RGBA texture of `r`.
fn upload_atlas(ctx: &Context, r: &mut impl Renderer) -> TextureId {
    let a = ctx.font_atlas();
    r.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
}

/// Texture churn and bad ids (shared by the Direct3D cases).
fn texture_churn<R: Renderer>(t: &mut T, r: &mut R, count: impl Fn(&R) -> usize) {
    let rgba = vec![128u8; 32 * 32 * 4];
    let before = count(r);
    for _ in 0..64 {
        let tex = r.create_texture(32, 32, &rgba);
        check!(t, tex != TextureId::NONE);
        r.destroy_texture(tex);
    }
    check!(t, count(r) == before);
    r.destroy_texture(TextureId(999_999));
    check!(t, r.create_texture(0, 0, &rgba) == TextureId::NONE);
}

// ---------------------------------------------------------------------------
// Direct3D 11, renderer-owned device
// ---------------------------------------------------------------------------

fn test_dx11_owned(t: &mut T, ctx: &mut Context, platform: &PlatformWin32, reference: &mut Reference) {
    let mut r = RendererDx11::new();
    check!(t, !r.init()); // no window, no device: refuses
    r.set_hwnd(platform.hwnd());
    if !r.init() {
        skip(t, "Direct3D 11 (renderer-owned): no device");
        return;
    }
    check!(t, r.owns_device()
        && !r.device().is_null()
        && !r.device_context().is_null()
        && !r.swap_chain().is_null()
        && !r.render_target_view().is_null());
    println!("Direct3D 11 device: {}", if r.is_software_device() { "WARP" } else { "hardware" });
    r.set_clear_color(20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0);
    r.set_vsync(false);
    let atlas = upload_atlas(ctx, &mut r);
    check!(t, atlas != TextureId::NONE);

    reference.render(ctx, &mut t.scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();
    r.new_frame();
    let rtv = r.render_target_view();
    r.render_to(rtv, &ctx.draw_data());

    let device = d3d11::Device(r.device());
    let dc = d3d11::DeviceContext(r.device_context());
    let mut back: VoidPtr = std::ptr::null_mut();
    // SAFETY: live swap chain; GetBuffer returns a new reference.
    unsafe { swap_chain_get_buffer(r.swap_chain(), 0, &vtbl::id3d11texture2d::IID, &mut back) };
    check!(t, !back.is_null());
    if !back.is_null() {
        // SAFETY: live texture, device and context; every reference taken is released.
        unsafe {
            let mut desc = texture2d_get_desc(back);
            check!(t, desc.Width == t.w && desc.Height == t.h);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
            desc.MiscFlags = 0;
            let mut staging: VoidPtr = std::ptr::null_mut();
            if succeeded(device.create_texture_2d(&desc, None, &mut staging)) && !staging.is_null() {
                dc.copy_resource(staging, back);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                if succeeded(dc.map(staging, 0, D3D11_MAP_READ, 0, &mut map)) && !map.pData.is_null() {
                    let m = compare(t, reference, map.pData, map.RowPitch as usize, false);
                    report(t, "Direct3D 11 (renderer-owned)", m);
                    dc.unmap(staging, 0);
                } else {
                    check!(t, false); // Map(staging)
                }
                release(&mut staging);
            } else {
                check!(t, false); // CreateTexture2D(staging)
            }
            release(&mut back);
        }
    }

    // The presenting path, a resize, texture churn and bad ids.
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();
    r.new_frame();
    r.render_draw_data(&ctx.draw_data());
    r.handle_resize(t.w, t.h);
    check!(t, !r.render_target_view().is_null());
    r.handle_resize(0, 0); // minimised: ignored
    texture_churn(t, &mut r, RendererDx11::texture_count);
    check!(t, r.create_texture(8, 8, &[]) == TextureId::NONE);
    r.shutdown();
    r.shutdown(); // idempotent
    check!(t, r.device().is_null());
}

// ---------------------------------------------------------------------------
// Direct3D 11, application-owned device (offscreen target, state restored)
// ---------------------------------------------------------------------------

fn test_dx11_app_device(t: &mut T, ctx: &mut Context, reference: &mut Reference) {
    let mut device: VoidPtr = std::ptr::null_mut();
    let mut context: VoidPtr = std::ptr::null_mut();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        // SAFETY: plain device creation; out-pointers are valid.
        let hr = unsafe {
            D3D11CreateDevice(std::ptr::null_mut(), driver, std::ptr::null_mut(), 0, std::ptr::null(), 0, D3D11_SDK_VERSION, &mut device,
                              std::ptr::null_mut(), &mut context)
        };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
        context = std::ptr::null_mut();
    }
    if device.is_null() || context.is_null() {
        skip(t, "Direct3D 11 (application device): no device");
        return;
    }
    let (dev, dc) = (d3d11::Device(device), d3d11::DeviceContext(context));

    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: t.w,
        Height: t.h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET,
        ..Default::default()
    };
    let mut target: VoidPtr = std::ptr::null_mut();
    let mut rtv: VoidPtr = std::ptr::null_mut();
    // SAFETY: live device; out-pointers valid.
    unsafe {
        check!(t, succeeded(dev.create_texture_2d(&desc, None, &mut target)) && !target.is_null());
        if !target.is_null() {
            check!(t, succeeded(dev.create_render_target_view(target, &mut rtv)) && !rtv.is_null());
        }
    }

    let device_refs = add_ref_release(device);
    {
        let mut r = RendererDx11::new();
        r.set_device(device, context);
        check!(t, r.init());
        check!(t, !r.owns_device() && r.swap_chain().is_null());
        let atlas = upload_atlas(ctx, &mut r);
        check!(t, atlas != TextureId::NONE);

        reference.render(ctx, &mut t.scene);
        ctx.font_atlas_mut().set_tex_id(atlas);
        ctx.new_frame();
        build_scene(ctx, &mut t.scene);
        ctx.render();

        // SAFETY: live device / context / views throughout; references taken are released.
        unsafe {
            // The application's own state: it must survive the VanGUI pass.
            let clear = [20.0f32 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0];
            if !rtv.is_null() {
                dc.clear_render_target_view(rtv, &clear);
                dc.om_set_render_targets(&[rtv], std::ptr::null_mut());
            }
            let app_scissor = RECT { left: 3, top: 5, right: 7, bottom: 11 };
            dc.rs_set_scissor_rects(&[app_scissor]);
            dc.ia_set_primitive_topology(D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            let app_vp = D3D11_VIEWPORT { Width: 17.0, Height: 19.0, MaxDepth: 1.0, ..Default::default() };
            dc.rs_set_viewports(&[app_vp]);

            r.new_frame(); // must not clear an application target
            r.render_draw_data(&ctx.draw_data());

            let mut got_scissor = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut n = 1u32;
            dc.rs_get_scissor_rects(&mut n, &mut got_scissor);
            check!(t, n == 1 && got_scissor.left == 3 && got_scissor.top == 5 && got_scissor.right == 7 && got_scissor.bottom == 11);
            let mut topo = 0u32;
            dc.ia_get_primitive_topology(&mut topo);
            check!(t, topo == D3D11_PRIMITIVE_TOPOLOGY_LINELIST);
            let mut got_vp = D3D11_VIEWPORT::default();
            n = 1;
            dc.rs_get_viewports(&mut n, &mut got_vp);
            check!(t, n == 1 && got_vp.Width == 17.0 && got_vp.Height == 19.0);
            let mut bound: VoidPtr = std::ptr::null_mut();
            let mut dsv: VoidPtr = std::ptr::null_mut();
            dc.om_get_render_targets(&mut bound, &mut dsv);
            check!(t, bound == rtv);
            release(&mut bound);
            release(&mut dsv);
            let mut ps: VoidPtr = std::ptr::null_mut();
            dc.ps_get_shader(&mut ps);
            check!(t, ps.is_null()); // the application had none bound
            release(&mut ps);

            if !target.is_null() {
                desc.Usage = D3D11_USAGE_STAGING;
                desc.BindFlags = 0;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
                let mut staging: VoidPtr = std::ptr::null_mut();
                if succeeded(dev.create_texture_2d(&desc, None, &mut staging)) && !staging.is_null() {
                    dc.copy_resource(staging, target);
                    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                    if succeeded(dc.map(staging, 0, D3D11_MAP_READ, 0, &mut map)) && !map.pData.is_null() {
                        let m = compare(t, reference, map.pData, map.RowPitch as usize, false);
                        report(t, "Direct3D 11 (application device)", m);
                        dc.unmap(staging, 0);
                    } else {
                        check!(t, false); // Map(staging)
                    }
                    release(&mut staging);
                } else {
                    check!(t, false); // CreateTexture2D(staging)
                }
            }
            // With nothing bound there is nowhere to draw: a no-op, not a crash.
            dc.om_set_render_targets(&[], std::ptr::null_mut());
        }
        r.render_draw_data(&ctx.draw_data());
        r.shutdown();
    }
    // SAFETY: our own references.
    unsafe {
        dc.clear_state();
        dc.flush();
        check!(t, add_ref_release(device) == device_refs); // the renderer gave back every reference
        release(&mut rtv);
        release(&mut target);
        release(&mut context);
        release(&mut device);
    }
}

// ---------------------------------------------------------------------------
// Direct3D 10, application-owned device
// ---------------------------------------------------------------------------

fn test_dx10(t: &mut T, ctx: &mut Context, reference: &mut Reference) {
    let mut device: VoidPtr = std::ptr::null_mut();
    for driver in [D3D10_DRIVER_TYPE_HARDWARE, D3D10_DRIVER_TYPE_WARP] {
        // SAFETY: plain device creation.
        let hr = unsafe { D3D10CreateDevice(std::ptr::null_mut(), driver, std::ptr::null_mut(), 0, D3D10_SDK_VERSION, &mut device) };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
    }
    if device.is_null() {
        skip(t, "Direct3D 10: no device");
        return;
    }
    let dev = d3d10::Device(device);

    let mut desc = D3D10_TEXTURE2D_DESC {
        Width: t.w,
        Height: t.h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D10_USAGE_DEFAULT,
        BindFlags: D3D10_BIND_RENDER_TARGET,
        ..Default::default()
    };
    let mut target: VoidPtr = std::ptr::null_mut();
    let mut rtv: VoidPtr = std::ptr::null_mut();
    // SAFETY: live device.
    unsafe {
        check!(t, succeeded(dev.create_texture_2d(&desc, None, &mut target)) && !target.is_null());
        if !target.is_null() {
            check!(t, succeeded(dev.create_render_target_view(target, &mut rtv)) && !rtv.is_null());
        }
    }
    {
        let mut r = RendererDx10::default();
        check!(t, !r.init()); // no device yet
        r.set_device(device);
        check!(t, r.init());
        let atlas = upload_atlas(ctx, &mut r);
        check!(t, atlas != TextureId::NONE);
        reference.render(ctx, &mut t.scene);
        ctx.font_atlas_mut().set_tex_id(atlas);
        ctx.new_frame();
        build_scene(ctx, &mut t.scene);
        ctx.render();
        // SAFETY: live device and views.
        unsafe {
            let clear = [20.0f32 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0];
            if !rtv.is_null() {
                dev.clear_render_target_view(rtv, &clear);
                dev.om_set_render_targets(&[rtv], std::ptr::null_mut());
            }
            dev.ia_set_primitive_topology(D3D10_PRIMITIVE_TOPOLOGY_LINELIST);
            r.new_frame();
            r.render_draw_data(&ctx.draw_data());
            let mut topo = 0u32;
            dev.ia_get_primitive_topology(&mut topo);
            check!(t, topo == D3D10_PRIMITIVE_TOPOLOGY_LINELIST); // state restored
            if !target.is_null() {
                desc.Usage = D3D10_USAGE_STAGING;
                desc.BindFlags = 0;
                desc.CPUAccessFlags = D3D10_CPU_ACCESS_READ;
                let mut staging: VoidPtr = std::ptr::null_mut();
                if succeeded(dev.create_texture_2d(&desc, None, &mut staging)) && !staging.is_null() {
                    dev.copy_resource(staging, target);
                    let mut map = D3D10_MAPPED_TEXTURE2D::default();
                    if succeeded(texture2d_map(staging, 0, D3D10_MAP_READ, 0, &mut map)) && !map.pData.is_null() {
                        let m = compare(t, reference, map.pData, map.RowPitch as usize, false);
                        report(t, "Direct3D 10", m);
                        texture2d_unmap(staging, 0);
                    } else {
                        check!(t, false); // Map(staging)
                    }
                    release(&mut staging);
                } else {
                    check!(t, false); // CreateTexture2D(staging)
                }
            }
        }
        texture_churn(t, &mut r, RendererDx10::texture_count);
        // Device objects can be dropped and rebuilt (as around a device change).
        r.invalidate_device_objects();
        check!(t, r.create_device_objects());
        r.shutdown();
        r.shutdown();
    }
    // SAFETY: our own references.
    unsafe {
        dev.clear_state();
        release(&mut rtv);
        release(&mut target);
        release(&mut device);
    }
}

// ---------------------------------------------------------------------------
// Direct3D 9, application-owned device, including a device reset
// ---------------------------------------------------------------------------

fn d3d9_draw_and_compare(t: &mut T, ctx: &mut Context, reference: &mut Reference, r: &mut RendererDx9, dev: d3d9::Device,
                         atlas: TextureId, name: &str) {
    reference.render(ctx, &mut t.scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();
    // SAFETY: live device; surfaces taken are released.
    unsafe {
        dev.set_render_state(D3DRS_ZENABLE, 0);
        dev.set_render_state(D3DRS_FILLMODE, D3DFILL_WIREFRAME); // application state to restore
        dev.clear(D3DCLEAR_TARGET, 0xFF00_0000 | (20 << 16) | (22 << 8) | 28, 1.0, 0);
        r.new_frame();
        if succeeded(dev.begin_scene()) {
            r.render_draw_data(&ctx.draw_data());
            dev.end_scene();
        }
        let mut fill = 0u32;
        dev.get_render_state(D3DRS_FILLMODE, &mut fill);
        check!(t, fill == D3DFILL_WIREFRAME);
        dev.set_render_state(D3DRS_FILLMODE, D3DFILL_SOLID);
        let mut back: VoidPtr = std::ptr::null_mut();
        let mut sys: VoidPtr = std::ptr::null_mut();
        if succeeded(dev.get_back_buffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &mut back))
            && !back.is_null()
            && succeeded(dev.create_offscreen_plain_surface(t.w, t.h, D3DFMT_X8R8G8B8, D3DPOOL_SYSTEMMEM, &mut sys))
            && !sys.is_null()
            && succeeded(dev.get_render_target_data(back, sys))
        {
            let mut lr = D3DLOCKED_RECT::default();
            if succeeded(surface_lock_rect(sys, &mut lr, std::ptr::null(), D3DLOCK_READONLY)) && !lr.pBits.is_null() {
                let m = compare(t, reference, lr.pBits, lr.Pitch as usize, true);
                report(t, name, m);
                surface_unlock_rect(sys);
            } else {
                check!(t, false); // LockRect
            }
        } else {
            check!(t, false); // GetRenderTargetData
        }
        release(&mut sys);
        release(&mut back);
        dev.present();
    }
}

fn test_dx9(t: &mut T, ctx: &mut Context, platform: &PlatformWin32, reference: &mut Reference) {
    // SAFETY: plain creation call.
    let d3d = unsafe { Direct3DCreate9(D3D_SDK_VERSION) };
    if d3d.is_null() {
        skip(t, "Direct3D 9: Direct3DCreate9 failed");
        return;
    }
    let mut pp = D3DPRESENT_PARAMETERS {
        Windowed: 1,
        SwapEffect: D3DSWAPEFFECT_COPY,
        BackBufferFormat: D3DFMT_X8R8G8B8,
        BackBufferWidth: t.w,
        BackBufferHeight: t.h,
        hDeviceWindow: platform.hwnd(),
        PresentationInterval: D3DPRESENT_INTERVAL_IMMEDIATE,
        ..Default::default()
    };
    let mut device: VoidPtr = std::ptr::null_mut();
    for vp in [D3DCREATE_HARDWARE_VERTEXPROCESSING, D3DCREATE_SOFTWARE_VERTEXPROCESSING] {
        // SAFETY: live IDirect3D9 and window.
        let hr = unsafe { Direct3D9(d3d).create_device(D3DADAPTER_DEFAULT, D3DDEVTYPE_HAL, platform.hwnd(), vp, &mut pp, &mut device) };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
    }
    if device.is_null() {
        skip(t, "Direct3D 9: no device");
        let mut d3d = d3d;
        // SAFETY: our reference.
        unsafe { release(&mut d3d) };
        return;
    }
    let dev = d3d9::Device(device);
    {
        let mut r = RendererDx9::default();
        check!(t, !r.init()); // no device yet
        r.set_device(device);
        check!(t, r.init());
        println!("Direct3D 9: {} indices, blur {}", if r.uses_32bit_indices() { "32-bit" } else { "16-bit" },
                 if r.blur_supported() { "available" } else { "tint only" });
        let atlas = upload_atlas(ctx, &mut r);
        check!(t, atlas != TextureId::NONE);

        d3d9_draw_and_compare(t, ctx, reference, &mut r, dev, atlas, "Direct3D 9");

        // Device reset (resize, lock screen): everything in the default pool
        // must be released first or Reset() fails; textures must survive it.
        r.invalidate_device_objects();
        // SAFETY: live device.
        let hr = unsafe { dev.reset(&mut pp) };
        check!(t, succeeded(hr));
        if succeeded(hr) {
            check!(t, r.create_device_objects());
            d3d9_draw_and_compare(t, ctx, reference, &mut r, dev, atlas, "Direct3D 9 after Reset");
        }

        texture_churn(t, &mut r, RendererDx9::texture_count);
        r.shutdown();
        r.shutdown();
    }
    let left = release_count(device);
    check!(t, left == 0); // nothing of ours still holds the device
    let mut d3d = d3d;
    // SAFETY: our reference.
    unsafe { release(&mut d3d) };
}

// ---------------------------------------------------------------------------
// Direct3D 12 (default adapter, else WARP), offscreen target
// ---------------------------------------------------------------------------

/// The D3D12 setup of the C++ test: a device (default adapter, else WARP), a
/// direct queue, one allocator and command list, an offscreen render target of
/// the window's size with its RTV, a readback buffer and a fence. When the
/// debug layer is installed it is enabled before the first device is created.
struct Dx12 {
    device: ComPtr,
    queue: ComPtr,
    alloc: ComPtr,
    cmd: ComPtr,
    _rtv_heap: ComPtr,
    rtv: D3D12_CPU_DESCRIPTOR_HANDLE,
    rt: ComPtr,
    readback: ComPtr,
    readback_fp: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    readback_size: u64,
    fence: ComPtr,
    fence_event: HANDLE,
    info_queue: Option<ComPtr>,
}

enum Dx12Setup {
    /// No D3D12 device on this machine: skipped.
    NoDevice,
    /// A device, but the setup failed (recorded as a failed check).
    Failed,
}

/// Enables the D3D12 debug layer once, before any device exists (enabling it
/// later removes the devices already created). True when it is installed.
fn dx12_debug_layer() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let mut debug: VoidPtr = std::ptr::null_mut();
        // SAFETY: plain query; the interface reference is released.
        unsafe {
            if failed(D3D12GetDebugInterface(&vtbl::id3d12debug::IID, &mut debug)) || debug.is_null() {
                return false;
            }
            debug_enable_debug_layer(debug);
            release(&mut debug);
        }
        true
    })
}

impl Dx12 {
    fn new(t: &mut T) -> Result<Dx12, Dx12Setup> {
        let debug_layer = dx12_debug_layer();
        // SAFETY (block): creation calls with valid descriptions; every new reference is owned by a ComPtr.
        unsafe {
            // ---- Device + queue ----
            let mut device: VoidPtr = std::ptr::null_mut();
            if failed(D3D12CreateDevice(std::ptr::null_mut(), D3D_FEATURE_LEVEL_11_0, &vtbl::id3d12device::IID, &mut device)) {
                device = std::ptr::null_mut();
                // Fallback: enumerate adapters to find WARP.
                let (mut factory, mut warp_adapter): (VoidPtr, VoidPtr) = (std::ptr::null_mut(), std::ptr::null_mut());
                if !failed(CreateDXGIFactory1(&vtbl::idxgifactory4::IID, &mut factory)) && !factory.is_null() {
                    vangui::com_call!(factory, vtbl::idxgifactory4::ENUM_WARP_ADAPTER, fn(*const GUID, *mut VoidPtr) -> HRESULT,
                                               &vtbl::idxgiadapter::IID, &mut warp_adapter);
                }
                if warp_adapter.is_null() || failed(D3D12CreateDevice(warp_adapter, D3D_FEATURE_LEVEL_11_0, &vtbl::id3d12device::IID, &mut device))
                {
                    device = std::ptr::null_mut();
                }
                release(&mut warp_adapter);
                release(&mut factory);
            }
            let device = ComPtr::from_raw(device).ok_or(Dx12Setup::NoDevice)?;
            let dev = d3d12::Device(device.as_ptr());
            let take = |t: &mut T, hr: HRESULT, p: VoidPtr, what: &str| -> Result<ComPtr, Dx12Setup> {
                let c = ComPtr::from_raw(p);
                if failed(hr) || c.is_none() {
                    let msg = format!("FAIL {}: Direct3D 12 setup: {what} (0x{hr:08X})", file!());
                    println!("{msg}");
                    t.failures.push(msg);
                    return Err(Dx12Setup::Failed);
                }
                Ok(c.unwrap())
            };

            let qd = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
            let mut p: VoidPtr = std::ptr::null_mut();
            let hr = dev.create_command_queue(&qd, &mut p);
            let queue = take(t, hr, p, "CreateCommandQueue")?;

            let hr = dev.create_command_allocator(D3D12_COMMAND_LIST_TYPE_DIRECT, &mut p);
            let alloc = take(t, hr, p, "CreateCommandAllocator")?;

            let hr = dev.create_command_list(0, D3D12_COMMAND_LIST_TYPE_DIRECT, alloc.as_ptr(), std::ptr::null_mut(), &mut p);
            let cmd = take(t, hr, p, "CreateCommandList")?;

            // ---- RTV descriptor heap ----
            let rtvhd = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
            let hr = dev.create_descriptor_heap(&rtvhd, &mut p);
            let rtv_heap = take(t, hr, p, "CreateDescriptorHeap(RTV)")?;
            let rtv = heap_cpu_start(rtv_heap.as_ptr());

            // ---- Offscreen render target ----
            let default_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let rt_desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(t.w),
                Height: t.h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let clear_val = D3D12_CLEAR_VALUE { Format: DXGI_FORMAT_R8G8B8A8_UNORM, Color: CLEAR };
            let hr = dev.create_committed_resource(&default_heap, D3D12_HEAP_FLAG_NONE, &rt_desc, D3D12_RESOURCE_STATE_RENDER_TARGET,
                                                   Some(&clear_val), &mut p);
            let rt = take(t, hr, p, "CreateCommittedResource(render target)")?;
            dev.create_render_target_view(rt.as_ptr(), rtv);

            // ---- Readback buffer ----
            let readback_heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let mut readback_fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let mut readback_size = 0u64;
            dev.get_copyable_footprints(&rt_desc, 0, 1, 0, &mut readback_fp, std::ptr::null_mut(), std::ptr::null_mut(), &mut readback_size);
            let rb_desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: readback_size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let hr = dev.create_committed_resource(&readback_heap, D3D12_HEAP_FLAG_NONE, &rb_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut p);
            let readback = take(t, hr, p, "CreateCommittedResource(readback)")?;

            // ---- Fence for GPU sync ----
            let hr = dev.create_fence(0, D3D12_FENCE_FLAG_NONE, &mut p);
            let fence = take(t, hr, p, "CreateFence")?;
            let fence_event = CreateEventW(std::ptr::null_mut(), 0, 0, std::ptr::null());
            check!(t, !fence_event.is_null());

            let info_queue = if debug_layer { device.cast(&vtbl::id3d12infoqueue::IID) } else { None };
            Ok(Dx12 { device, queue, alloc, cmd, _rtv_heap: rtv_heap, rtv, rt, readback, readback_fp, readback_size, fence, fence_event,
                      info_queue })
        }
    }

    fn cl(&self) -> GraphicsCommandList { GraphicsCommandList(self.cmd.as_ptr()) }

    fn gpu_wait(&self) {
        // SAFETY: live fence, queue and event.
        unsafe {
            let val = fence_completed_value(self.fence.as_ptr()).wrapping_add(1);
            CommandQueue(self.queue.as_ptr()).signal(self.fence.as_ptr(), val);
            if fence_completed_value(self.fence.as_ptr()) < val {
                fence_set_event_on_completion(self.fence.as_ptr(), val, self.fence_event);
                WaitForSingleObject(self.fence_event, INFINITE);
            }
        }
    }

    /// Closes the command list, runs it and waits for the GPU.
    fn submit_and_wait(&self) -> bool {
        // SAFETY: the list was open; live queue.
        unsafe {
            if failed(self.cl().close()) {
                return false;
            }
            CommandQueue(self.queue.as_ptr()).execute_command_lists(&[self.cmd.as_ptr()]);
        }
        self.gpu_wait();
        true
    }

    /// Opens the command list again (the GPU has finished with it).
    fn reopen(&self) -> bool {
        // SAFETY: the list is closed and idle.
        unsafe { !failed(command_allocator_reset(self.alloc.as_ptr())) && !failed(self.cl().reset(self.alloc.as_ptr(), std::ptr::null_mut())) }
    }

    fn clear(&self) {
        // SAFETY: open command list; the target is in RENDER_TARGET.
        unsafe { self.cl().clear_render_target_view(self.rtv, &CLEAR, &[]) };
    }

    /// Copies the target to the readback buffer, runs the list, waits and maps
    /// it: `f(t, pixels, row_pitch)`.
    fn read_back(&self, t: &mut T, f: impl FnOnce(&mut T, *const c_void, usize)) {
        let cl = self.cl();
        // SAFETY: open command list; live resources; the mapped range is the buffer's.
        unsafe {
            // Transition RT to COPY_SOURCE, copy to readback.
            cl.resource_barrier(&[D3D12_RESOURCE_BARRIER::transition(self.rt.as_ptr(), D3D12_RESOURCE_STATE_RENDER_TARGET,
                                                                     D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let src_loc = D3D12_TEXTURE_COPY_LOCATION::subresource(self.rt.as_ptr(), 0);
            let dst_loc = D3D12_TEXTURE_COPY_LOCATION::placed(self.readback.as_ptr(), self.readback_fp);
            cl.copy_texture_region(&dst_loc, 0, 0, 0, &src_loc, None);
            // Rust: back to RENDER_TARGET for the frames drawn after this one.
            cl.resource_barrier(&[D3D12_RESOURCE_BARRIER::transition(self.rt.as_ptr(), D3D12_RESOURCE_STATE_COPY_SOURCE,
                                                                     D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            check!(t, self.submit_and_wait());

            // Map readback and compare.
            let rb_range = D3D12_RANGE { Begin: 0, End: self.readback_size as usize };
            let mut mapped: *mut c_void = std::ptr::null_mut();
            if !failed(resource_map(self.readback.as_ptr(), 0, Some(&rb_range), &mut mapped)) && !mapped.is_null() {
                f(t, mapped, self.readback_fp.Footprint.RowPitch as usize);
                let empty = D3D12_RANGE { Begin: 0, End: 0 };
                resource_unmap(self.readback.as_ptr(), 0, Some(&empty));
            } else {
                check!(t, false); // readback Map
            }
        }
    }

    /// Fails the test on every error the debug layer reported since the last
    /// call, and prints its warnings.
    fn check_debug_layer(&self, t: &mut T, what: &str) {
        let Some(q) = &self.info_queue else { return };
        // SAFETY: live info queue.
        for (severity, id, text) in unsafe { info_queue_take_messages(q.as_ptr()) } {
            if severity <= D3D12_MESSAGE_SEVERITY_ERROR {
                let msg = format!("FAIL {what}: D3D12 debug layer error #{id}: {text}");
                println!("{msg}");
                t.failures.push(msg);
            } else if severity == D3D12_MESSAGE_SEVERITY_WARNING {
                println!("{what}: D3D12 debug layer warning #{id}: {text}");
            }
        }
    }
}

impl Drop for Dx12 {
    fn drop(&mut self) {
        self.gpu_wait();
        // SAFETY: our event.
        unsafe { CloseHandle(self.fence_event) };
    }
}

fn test_dx12_warp(t: &mut T, ctx: &mut Context, reference: &mut Reference) {
    let g = match Dx12::new(t) {
        Ok(g) => g,
        Err(Dx12Setup::NoDevice) => {
            skip(t, "Direct3D 12 (WARP): no D3D12 device");
            return;
        }
        Err(Dx12Setup::Failed) => return,
    };
    println!("Direct3D 12 debug layer: {}", if g.info_queue.is_some() { "on" } else { "not installed" });
    if let Some(q) = &g.info_queue {
        // The debug layer is live, so its silence below means something: clearing
        // with another colour than the target's optimized clear value is reported.
        // SAFETY: open command list; live info queue.
        let seen = unsafe {
            g.cl().clear_render_target_view(g.rtv, &[0.0, 0.0, 0.0, 1.0], &[]);
            info_queue_take_messages(q.as_ptr())
        };
        check!(t, seen.iter().any(|m| m.0 == D3D12_MESSAGE_SEVERITY_WARNING));
    }

    // ---- RendererDx12 ----
    let mut r = RendererDx12::new();
    r.device = g.device.as_ptr();
    r.cmd_list = std::ptr::null_mut(); // intentionally null at init time
    r.rtv_format = DXGI_FORMAT_R8G8B8A8_UNORM;
    r.num_frames_in_flight = 2;
    check!(t, r.init());
    println!("Direct3D 12: blur {}", if r.blur_supported() { "available" } else { "tint only" });

    // Font atlas created with no cmd_list: queued as a pending upload.
    let atlas = upload_atlas(ctx, &mut r);
    check!(t, atlas != TextureId::NONE);
    check!(t, r.pending_upload_count() == 1);

    // Render frame — this will also flush the pending atlas upload.
    reference.render(ctx, &mut t.scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();

    g.clear();
    r.set_render_target(g.rt.as_ptr(), g.rtv, None);
    r.cmd_list = g.cmd.as_ptr();
    r.new_frame();
    r.render_draw_data(&ctx.draw_data());
    check!(t, r.pending_upload_count() == 0);
    g.read_back(t, |t, px, pitch| {
        // SAFETY: the mapped readback buffer holds h rows of `pitch` bytes.
        let m = unsafe { compare(t, reference, px, pitch, false) };
        report(t, "Direct3D 12 (WARP)", m);
    });

    // Texture churn (slot reuse and proper deferred release). Rust: the C++ test
    // records these uploads into the command list it has just closed; it is
    // reopened first. 32 textures, not texture_churn's 64: destroyed slots wait
    // in the deferred-release ring, and the renderer's heap has 63.
    check!(t, g.reopen());
    let rgba = vec![128u8; 32 * 32 * 4];
    let before = r.texture_count();
    for _ in 0..32 {
        let tex = r.create_texture(32, 32, &rgba);
        check!(t, tex != TextureId::NONE);
        r.destroy_texture(tex);
    }
    check!(t, r.texture_count() == before);
    r.destroy_texture(TextureId(999_999));
    check!(t, r.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(t, r.create_texture(8, 8, &[]) == TextureId::NONE);
    // Test sync_font_atlas path: atlas is in OK state, should be a no-op.
    r.sync_font_atlas(ctx.font_atlas_mut());
    check!(t, ctx.font_atlas().tex_id() == atlas);
    check!(t, g.submit_and_wait());

    // Beyond C++: four more frames through both frames in flight, the atlas
    // replaced in place (recorded directly, then queued with no command list),
    // and the deferred releases draining.
    let (aw, ah, apx) = {
        let a = ctx.font_atlas();
        (a.tex_width(), a.tex_height(), a.pixel_data().to_vec())
    };
    let mut worst = 1.0f64;
    for frame in 0..4 {
        check!(t, g.reopen());
        if frame == 1 {
            r.update_texture(atlas, aw, ah, &apx);
        }
        if frame == 2 {
            r.cmd_list = std::ptr::null_mut();
            r.update_texture(atlas, aw, ah, &apx);
            check!(t, r.pending_upload_count() == 1);
            r.update_texture(atlas, aw + 1, ah, &apx); // larger than the texture: refused
            check!(t, r.pending_upload_count() == 1);
            r.cmd_list = g.cmd.as_ptr();
        }
        reference.render(ctx, &mut t.scene);
        ctx.font_atlas_mut().set_tex_id(atlas);
        ctx.new_frame();
        build_scene(ctx, &mut t.scene);
        ctx.render();
        g.clear();
        r.set_render_target(g.rt.as_ptr(), g.rtv, None);
        r.new_frame();
        r.render_draw_data(&ctx.draw_data());
        g.read_back(t, |t, px, pitch| {
            // SAFETY: as above.
            worst = worst.min(unsafe { compare(t, reference, px, pitch, false) });
        });
    }
    report(t, "Direct3D 12, 4 more frames (atlas updated in place)", worst);
    // Kept num_frames_in_flight + 1 frames: what is left are the two atlas updates.
    check!(t, r.deferred_release_count() == 2);

    r.shutdown();
    r.shutdown(); // idempotent
    check!(t, r.texture_count() == 0 && r.deferred_release_count() == 0);
    g.check_debug_layer(t, "Direct3D 12");
}

/// Beyond C++: the application's descriptor heap (the 1.x model, found by
/// SFL2.0): the renderer's textures take descriptors from the application's
/// heap, and an application texture is drawn through `external_texture`.
fn test_dx12_app_heap(t: &mut T, ctx: &mut Context, reference: &mut Reference) {
    let Ok(g) = Dx12::new(t) else { return }; // no device: already reported by test_dx12_warp
    let dev = d3d12::Device(g.device.as_ptr());
    const SLOTS: u32 = 8;
    let hd = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        NumDescriptors: SLOTS,
        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        NodeMask: 0,
    };
    let mut p: VoidPtr = std::ptr::null_mut();
    // SAFETY: live device; the new reference is owned below.
    let heap = unsafe {
        let hr = dev.create_descriptor_heap(&hd, &mut p);
        check!(t, succeeded(hr));
        ComPtr::from_raw(p)
    };
    let Some(heap) = heap else { return };
    // SAFETY: live device and heap.
    let (inc, cpu0, gpu0) = unsafe {
        (dev.get_descriptor_handle_increment_size(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV), heap_cpu_start(heap.as_ptr()),
         heap_gpu_start(heap.as_ptr()))
    };
    // The application hands out slot k as (cpu0 + k * inc, gpu0 + k * inc), keeping slot 0 for itself.
    let free: Rc<RefCell<Vec<u32>>> = Rc::new(RefCell::new((1..SLOTS).rev().collect()));
    let given: Rc<RefCell<Vec<u64>>> = Rc::default();

    let mut r = RendererDx12::new();
    r.device = g.device.as_ptr();
    r.cmd_list = g.cmd.as_ptr(); // open from the start: uploads are recorded at once
    r.app_srv_heap = heap.as_ptr();
    let (f, gv) = (free.clone(), given.clone());
    r.app_alloc = Some(Box::new(move |cpu, gpu| {
        let Some(k) = f.borrow_mut().pop() else { return false };
        cpu.ptr = cpu0.ptr + (k * inc) as usize;
        gpu.ptr = gpu0.ptr + u64::from(k * inc);
        gv.borrow_mut().push(gpu.ptr);
        true
    }));
    let f = free.clone();
    r.app_free = Some(Box::new(move |cpu, _gpu| f.borrow_mut().push(((cpu.ptr - cpu0.ptr) / inc as usize) as u32)));
    check!(t, r.init());
    check!(t, !r.blur_supported()); // backdrop blur is off in this model

    let atlas = upload_atlas(ctx, &mut r);
    check!(t, atlas != TextureId::NONE && r.pending_upload_count() == 0);
    // A solid green texture made through the renderer: its descriptor is the application's.
    let green = r.create_texture(4, 4, &[0, 255, 0, 255].repeat(16));
    check!(t, green != TextureId::NONE);
    let green_gpu = given.borrow().last().copied().unwrap_or(0);
    check!(t, given.borrow().len() == 2 && free.borrow().len() == SLOTS as usize - 3);

    // The usual frame.
    reference.render(ctx, &mut t.scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_scene(ctx, &mut t.scene);
    ctx.render();
    g.clear();
    r.set_render_target(g.rt.as_ptr(), g.rtv, None);
    r.new_frame();
    r.render_draw_data(&ctx.draw_data());
    g.read_back(t, |t, px, pitch| {
        // SAFETY: the mapped readback buffer holds h rows of `pitch` bytes.
        let m = unsafe { compare(t, reference, px, pitch, false) };
        report(t, "Direct3D 12 (application heap)", m);
    });

    // An application texture through external_texture(): a green square on the cleared target.
    check!(t, g.reopen());
    ctx.new_frame();
    let ext = RendererDx12::external_texture(D3D12_GPU_DESCRIPTOR_HANDLE { ptr: green_gpu });
    ctx.foreground_draw_list().add_image(ext, Vec2::new(40.0, 40.0), Vec2::new(80.0, 80.0));
    ctx.render();
    g.clear();
    r.new_frame();
    r.render_draw_data(&ctx.draw_data());
    g.read_back(t, |t, px, pitch| {
        let at = |x: usize, y: usize| -> [u8; 3] {
            // SAFETY: (x, y) is inside the target; rows are `pitch` bytes.
            unsafe {
                let p = (px as *const u8).add(y * pitch + x * 4);
                [*p, *p.add(1), *p.add(2)]
            }
        };
        check!(t, at(60, 60) == [0, 255, 0]);
        check!(t, at(20, 20) == [20, 22, 28]);
    });

    r.destroy_texture(green);
    r.shutdown();
    // Every descriptor went back to the application (the atlas's at shutdown).
    check!(t, free.borrow().len() == SLOTS as usize - 1);
    g.check_debug_layer(t, "Direct3D 12 (application heap)");
}

// ---------------------------------------------------------------------------
// Extension over C++: backdrop blur on each Direct3D renderer vs software
// (the software renderer runs the same pipeline as the GPU ones, vg_blur.h)
// ---------------------------------------------------------------------------

const BLUR_PANEL: [f32; 4] = [60.0, 40.0, 300.0, 200.0];

/// Stripes and a disc behind a rounded blur panel. Saturation 1 because the
/// Direct3D 9 blur (StretchRect pyramid) does not apply saturation.
fn build_blur_scene(ctx: &mut Context, w: f32, h: f32) {
    let dl = ctx.background_draw_list();
    let mut i = 0;
    while (i as f32) * 16.0 < w {
        let x = i as f32 * 16.0;
        let c = if i % 2 == 0 { Color::rgba(230, 70, 40, 255) } else { Color::rgba(30, 120, 230, 255) };
        dl.add_rect_filled(Vec2::new(x, 0.0), Vec2::new(x + 8.0, h), c);
        i += 1;
    }
    dl.add_circle_filled(Vec2::new(180.0, 120.0), 50.0, Color::rgba(250, 220, 40, 255));
    let [x0, y0, x1, y1] = BLUR_PANEL;
    ctx.foreground_draw_list().add_backdrop_blur_with(Vec2::new(x0, y0), Vec2::new(x1, y1), 16.0, 12.0, Color::rgba(255, 255, 255, 30), 1.0);
}

/// Share of the panel's pixels within 24 levels per channel (tight RGBA rows).
fn panel_match(t: &T, a: &[u8], b: &[u8]) -> f64 {
    let w = t.w as usize;
    let [x0, y0, x1, y1] = BLUR_PANEL.map(|v| v as usize);
    let (mut close, mut total) = (0usize, 0usize);
    for y in y0..y1.min(t.h as usize) {
        for x in x0..x1.min(w) {
            let i = (y * w + x) * 4;
            let d = (0..3).map(|c| (a[i + c] as i32 - b[i + c] as i32).abs()).max().unwrap_or(0);
            if d <= 24 {
                close += 1;
            }
            total += 1;
        }
    }
    close as f64 / total.max(1) as f64
}

/// Tight top-down RGBA rows from mapped memory (`bgra` swaps red and blue).
///
/// # Safety
/// As [`compare`].
unsafe fn tight_rgba(t: &T, pixels: *const c_void, pitch: usize, bgra: bool) -> Vec<u8> {
    let (w, h) = (t.w as usize, t.h as usize);
    // SAFETY: per the contract.
    let src = unsafe { std::slice::from_raw_parts(pixels as *const u8, pitch * (h - 1) + w * 4) };
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (s, d) = (&src[y * pitch + x * 4..y * pitch + x * 4 + 4], &mut out[(y * w + x) * 4..(y * w + x) * 4 + 4]);
            d.copy_from_slice(s);
            if bgra {
                d.swap(0, 2);
            }
        }
    }
    out
}

const CLEAR: [f32; 4] = [20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0];

/// One frame of `frame` through Direct3D 11 on an application device, read back.
fn dx11_frame(t: &mut T, ctx: &mut Context, frame: &mut dyn FnMut(&mut Context)) -> Option<Vec<u8>> {
    let mut device: VoidPtr = std::ptr::null_mut();
    let mut context: VoidPtr = std::ptr::null_mut();
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        // SAFETY: plain device creation.
        let hr = unsafe {
            D3D11CreateDevice(std::ptr::null_mut(), driver, std::ptr::null_mut(), 0, std::ptr::null(), 0, D3D11_SDK_VERSION, &mut device,
                              std::ptr::null_mut(), &mut context)
        };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
        context = std::ptr::null_mut();
    }
    if device.is_null() || context.is_null() {
        return None;
    }
    let (dev, dc) = (d3d11::Device(device), d3d11::DeviceContext(context));
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: t.w,
        Height: t.h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET,
        ..Default::default()
    };
    let (mut target, mut rtv, mut staging): (VoidPtr, VoidPtr, VoidPtr) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    let mut out = None;
    // SAFETY: live device / context; every reference taken is released below.
    unsafe {
        if succeeded(dev.create_texture_2d(&desc, None, &mut target)) && succeeded(dev.create_render_target_view(target, &mut rtv)) {
            let mut r = RendererDx11::new();
            r.set_device(device, context);
            check!(t, r.init());
            check!(t, r.blur_supported());
            let atlas = upload_atlas(ctx, &mut r);
            ctx.font_atlas_mut().set_tex_id(atlas);
            frame(ctx);
            dc.clear_render_target_view(rtv, &CLEAR);
            dc.om_set_render_targets(&[rtv], std::ptr::null_mut());
            r.new_frame();
            r.render_draw_data(&ctx.draw_data());
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
            if succeeded(dev.create_texture_2d(&desc, None, &mut staging)) {
                dc.copy_resource(staging, target);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                if succeeded(dc.map(staging, 0, D3D11_MAP_READ, 0, &mut map)) && !map.pData.is_null() {
                    out = Some(tight_rgba(t, map.pData, map.RowPitch as usize, false));
                    dc.unmap(staging, 0);
                }
            }
            r.shutdown();
        }
        check!(t, out.is_some());
        dc.clear_state();
        release(&mut staging);
        release(&mut rtv);
        release(&mut target);
        release(&mut context);
        release(&mut device);
    }
    out
}

/// One frame through Direct3D 10, read back; also returns the blur count.
fn dx10_frame(t: &mut T, ctx: &mut Context, frame: &mut dyn FnMut(&mut Context)) -> Option<(Vec<u8>, u64)> {
    let mut device: VoidPtr = std::ptr::null_mut();
    for driver in [D3D10_DRIVER_TYPE_HARDWARE, D3D10_DRIVER_TYPE_WARP] {
        // SAFETY: plain device creation.
        let hr = unsafe { D3D10CreateDevice(std::ptr::null_mut(), driver, std::ptr::null_mut(), 0, D3D10_SDK_VERSION, &mut device) };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
    }
    if device.is_null() {
        return None;
    }
    let dev = d3d10::Device(device);
    let mut desc = D3D10_TEXTURE2D_DESC {
        Width: t.w,
        Height: t.h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D10_USAGE_DEFAULT,
        BindFlags: D3D10_BIND_RENDER_TARGET,
        ..Default::default()
    };
    let (mut target, mut rtv, mut staging): (VoidPtr, VoidPtr, VoidPtr) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
    let mut out = None;
    // SAFETY: live device; every reference taken is released below.
    unsafe {
        if succeeded(dev.create_texture_2d(&desc, None, &mut target)) && succeeded(dev.create_render_target_view(target, &mut rtv)) {
            let mut r = RendererDx10::default();
            r.set_device(device);
            check!(t, r.init());
            check!(t, r.blur_supported());
            let atlas = upload_atlas(ctx, &mut r);
            ctx.font_atlas_mut().set_tex_id(atlas);
            frame(ctx);
            dev.clear_render_target_view(rtv, &CLEAR);
            dev.om_set_render_targets(&[rtv], std::ptr::null_mut());
            r.new_frame();
            r.render_draw_data(&ctx.draw_data());
            let blurs = r.blurs_drawn();
            desc.Usage = D3D10_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D10_CPU_ACCESS_READ;
            if succeeded(dev.create_texture_2d(&desc, None, &mut staging)) {
                dev.copy_resource(staging, target);
                let mut map = D3D10_MAPPED_TEXTURE2D::default();
                if succeeded(texture2d_map(staging, 0, D3D10_MAP_READ, 0, &mut map)) && !map.pData.is_null() {
                    out = Some((tight_rgba(t, map.pData, map.RowPitch as usize, false), blurs));
                    texture2d_unmap(staging, 0);
                }
            }
            r.shutdown();
        }
        check!(t, out.is_some());
        dev.clear_state();
        release(&mut staging);
        release(&mut rtv);
        release(&mut target);
        release(&mut device);
    }
    out
}

/// One frame through Direct3D 9 into the window's back buffer, read back;
/// also returns the blur count. None when no device or no blur support.
fn dx9_frame(t: &mut T, ctx: &mut Context, hwnd: HWND, frame: &mut dyn FnMut(&mut Context)) -> Option<(Vec<u8>, u64)> {
    // SAFETY: plain creation call.
    let mut d3d = unsafe { Direct3DCreate9(D3D_SDK_VERSION) };
    if d3d.is_null() {
        return None;
    }
    let mut pp = D3DPRESENT_PARAMETERS {
        Windowed: 1,
        SwapEffect: D3DSWAPEFFECT_COPY,
        BackBufferFormat: D3DFMT_X8R8G8B8,
        BackBufferWidth: t.w,
        BackBufferHeight: t.h,
        hDeviceWindow: hwnd,
        PresentationInterval: D3DPRESENT_INTERVAL_IMMEDIATE,
        ..Default::default()
    };
    let mut device: VoidPtr = std::ptr::null_mut();
    for vp in [D3DCREATE_HARDWARE_VERTEXPROCESSING, D3DCREATE_SOFTWARE_VERTEXPROCESSING] {
        // SAFETY: live IDirect3D9 and window.
        let hr = unsafe { Direct3D9(d3d).create_device(D3DADAPTER_DEFAULT, D3DDEVTYPE_HAL, hwnd, vp, &mut pp, &mut device) };
        if succeeded(hr) && !device.is_null() {
            break;
        }
        device = std::ptr::null_mut();
    }
    let mut out = None;
    if !device.is_null() {
        let dev = d3d9::Device(device);
        let mut r = RendererDx9::default();
        r.set_device(device);
        check!(t, r.init());
        if r.blur_supported() {
            let atlas = upload_atlas(ctx, &mut r);
            ctx.font_atlas_mut().set_tex_id(atlas);
            frame(ctx);
            // SAFETY: live device; surfaces taken are released.
            unsafe {
                dev.clear(D3DCLEAR_TARGET, 0xFF00_0000 | (20 << 16) | (22 << 8) | 28, 1.0, 0);
                r.new_frame();
                if succeeded(dev.begin_scene()) {
                    r.render_draw_data(&ctx.draw_data());
                    dev.end_scene();
                }
                let blurs = r.blurs_drawn();
                let (mut back, mut sys): (VoidPtr, VoidPtr) = (std::ptr::null_mut(), std::ptr::null_mut());
                if succeeded(dev.get_back_buffer(0, 0, D3DBACKBUFFER_TYPE_MONO, &mut back))
                    && succeeded(dev.create_offscreen_plain_surface(t.w, t.h, D3DFMT_X8R8G8B8, D3DPOOL_SYSTEMMEM, &mut sys))
                    && succeeded(dev.get_render_target_data(back, sys))
                {
                    let mut lr = D3DLOCKED_RECT::default();
                    if succeeded(surface_lock_rect(sys, &mut lr, std::ptr::null(), D3DLOCK_READONLY)) && !lr.pBits.is_null() {
                        out = Some((tight_rgba(t, lr.pBits, lr.Pitch as usize, true), blurs));
                        surface_unlock_rect(sys);
                    }
                }
                release(&mut sys);
                release(&mut back);
            }
            check!(t, out.is_some());
        } else {
            skip(t, "Direct3D 9 blur: StretchRect from textures not supported");
        }
        r.shutdown();
        // SAFETY: our reference.
        unsafe { release(&mut device) };
    }
    // SAFETY: our reference.
    unsafe { release(&mut d3d) };
    out
}

/// One frame through Direct3D 12 into an offscreen target, read back (the
/// command list is open from the start, so the atlas upload is recorded at once).
fn dx12_frame(t: &mut T, ctx: &mut Context, frame: &mut dyn FnMut(&mut Context)) -> Option<Vec<u8>> {
    let g = Dx12::new(t).ok()?;
    let mut r = RendererDx12::new();
    r.device = g.device.as_ptr();
    r.cmd_list = g.cmd.as_ptr();
    check!(t, r.init());
    check!(t, r.blur_supported());
    let atlas = upload_atlas(ctx, &mut r);
    check!(t, atlas != TextureId::NONE && r.pending_upload_count() == 0);
    ctx.font_atlas_mut().set_tex_id(atlas);
    frame(ctx);
    g.clear();
    r.set_render_target(g.rt.as_ptr(), g.rtv, None);
    r.new_frame();
    r.render_draw_data(&ctx.draw_data());
    let mut out = None;
    // SAFETY: the mapped readback buffer holds h rows of `pitch` bytes.
    g.read_back(t, |t, px, pitch| out = Some(unsafe { tight_rgba(t, px, pitch, false) }));
    r.shutdown();
    g.check_debug_layer(t, "Direct3D 12 blur");
    check!(t, out.is_some());
    out
}

fn test_blur(t: &mut T, ctx: &mut Context, platform: &PlatformWin32, reference: &mut Reference) {
    let (w, h) = (t.w as f32, t.h as f32);
    let mut frame = move |c: &mut Context| {
        c.new_frame();
        build_blur_scene(c, w, h);
        c.render();
    };
    // The software picture, with the blur and (to show the blur matters) without.
    ctx.font_atlas_mut().set_tex_id(reference.sw_atlas);
    frame(ctx);
    reference.sw.new_frame();
    reference.sw.render_draw_data(&ctx.draw_data());
    check!(t, reference.sw.blurs_drawn() == 1);
    let with_blur = reference.sw.pixels().to_vec();
    reference.sw.set_blur_enabled(false);
    reference.sw.new_frame();
    reference.sw.render_draw_data(&ctx.draw_data());
    let without_blur = reference.sw.pixels().to_vec();
    reference.sw.set_blur_enabled(true);
    let baseline = panel_match(t, &with_blur, &without_blur);
    println!("blur: an unblurred panel matches the blurred one on {:.2}% of its pixels", baseline * 100.0);
    check!(t, baseline < 0.8); // the blur visibly changes the panel

    let blur_report = |t: &mut T, name: &str, pixels: &[u8]| {
        let m = panel_match(t, &with_blur, pixels);
        println!("{name} blur vs software: {:.2}% of the panel's pixels within tolerance", m * 100.0);
        check!(t, m > 0.97);
    };
    match dx11_frame(t, ctx, &mut frame) {
        Some(p) => blur_report(t, "Direct3D 11", &p),
        None => skip(t, "Direct3D 11 blur: no device"),
    }
    match dx10_frame(t, ctx, &mut frame) {
        Some((p, blurs)) => {
            check!(t, blurs == 1);
            blur_report(t, "Direct3D 10", &p);
        }
        None => skip(t, "Direct3D 10 blur: no device"),
    }
    if let Some((p, blurs)) = dx9_frame(t, ctx, platform.hwnd(), &mut frame) {
        check!(t, blurs == 1);
        blur_report(t, "Direct3D 9", &p);
    }
    match dx12_frame(t, ctx, &mut frame) {
        Some(p) => blur_report(t, "Direct3D 12", &p),
        None => skip(t, "Direct3D 12 blur: no device"),
    }
}

// ---------------------------------------------------------------------------

#[test]
fn win32_runtime() {
    let mut t = T { w: 400, h: 320, scene: Scene { clicks: 0, typed: String::new(), flag: true }, failures: Vec::new(), skipped: 0 };
    let mut platform = PlatformWin32::new();
    platform.initial_width = t.w as i32;
    platform.initial_height = t.h as i32;
    platform.enable_gamepad = true; // XInput is optional: must not fail without it
    if !platform.init() {
        println!("SKIP: no window station / display");
        return;
    }

    let mut ctx = Context::new();
    ctx.set_fixed_delta_time(1.0 / 60.0);
    {
        platform.new_frame();
        let _ = platform.poll_events();
        let ds = platform.display_size();
        check!(t, ds.x > 0.0 && ds.y > 0.0);
        t.w = ds.x as u32;
        t.h = ds.y as u32;
        ctx.set_display_size(ds);
        println!("Win32 window client area: {}x{}, DPI scale {:.2}, XInput {}", t.w, t.h, platform.dpi_scale(),
                 if platform.gamepad_available() { "loaded" } else { "not present" });
    }
    let mut reference = Reference::new(&mut ctx, t.w, t.h);

    test_platform_input(&mut t, &mut ctx, &mut platform);
    test_attach_pending_input(&mut t, &platform);
    test_dx11_owned(&mut t, &mut ctx, &platform, &mut reference);
    test_dx11_app_device(&mut t, &mut ctx, &mut reference);
    test_dx10(&mut t, &mut ctx, &mut reference);
    test_dx9(&mut t, &mut ctx, &platform, &mut reference);
    test_dx12_warp(&mut t, &mut ctx, &mut reference);
    test_dx12_app_heap(&mut t, &mut ctx, &mut reference);
    test_blur(&mut t, &mut ctx, &platform, &mut reference);

    ctx.font_atlas_mut().set_tex_id(reference.sw_atlas);
    drop(ctx);
    platform.shutdown();
    platform.shutdown(); // idempotent
    println!("{} ({} renderer(s) skipped)", if t.failures.is_empty() { "win32 runtime test passed" } else { "win32 runtime test FAILED" },
             t.skipped);
    assert!(t.failures.is_empty(), "{} check(s) failed:\n{}", t.failures.len(), t.failures.join("\n"));
}
