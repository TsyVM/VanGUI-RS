//! [`RendererWebGpu`] at run time on wgpu-native (headless: no window or
//! surface). The C++ tree has no WebGPU runtime test; this one follows
//! `tests/test_backends_runtime.vg`: the backend scene is rendered into an
//! offscreen RGBA texture, copied to a buffer, mapped and compared with the
//! software renderer, under WebGPU validation (any uncaptured error fails the
//! test). Then a frame with a nearest-filter command, an application callback
//! and an unknown texture id, the texture churn (slots reused) and bad input.
//! Runs once per available backend (the default, Vulkan, Direct3D 12).
//! Skipped (passes with a SKIP line) when wgpu-native is not installed (see
//! third_party/README.md) or no adapter is found. With `VG_DUMP_DIR` set, the
//! WebGPU and software pictures are written there as PPM files and the
//! mismatching pixels are summarised.

mod common;

use std::cell::{RefCell, UnsafeCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{build_backend_scene, compare_backend, use_third_party_dlls, BackendReference, BackendScene, H, W};
use vangui::draw::draw_list::{DrawCmd, SamplerFilter};
use vangui::platform::Renderer;
use vangui::{Color, Context, TextureId, Vec2};
use vangui::backends::sys::webgpu::*;
use vangui::backends::webgpu::{RendererWebGpu, WebGpu};

/// `CHECK(cond)`: records the failure and goes on.
macro_rules! check {
    ($f:expr, $cond:expr) => {{
        let ok: bool = $cond;
        if !ok {
            let msg = format!("FAIL {}:{}: {}", file!(), line!(), stringify!($cond));
            println!("{msg}");
            $f.push(msg);
        }
    }};
}

/// Where the async callbacks leave their results (userdata1 points at one).
#[derive(Default)]
struct Slot {
    done: bool,
    status: u32,
    object: usize,
    message: String,
}

unsafe extern "C" fn on_adapter(status: u32, adapter: WGPUAdapter, message: WGPUStringView, u1: *mut c_void, _u2: *mut c_void) {
    // SAFETY: `u1` is the caller's live Slot; the message view is valid during the call.
    unsafe {
        let s = &mut *(u1 as *mut Slot);
        *s = Slot { done: true, status, object: adapter as usize, message: message.to_string_lossy() };
    }
}

unsafe extern "C" fn on_device(status: u32, device: WGPUDevice, message: WGPUStringView, u1: *mut c_void, _u2: *mut c_void) {
    // SAFETY: as above.
    unsafe {
        let s = &mut *(u1 as *mut Slot);
        *s = Slot { done: true, status, object: device as usize, message: message.to_string_lossy() };
    }
}

unsafe extern "C" fn on_map(status: u32, message: WGPUStringView, u1: *mut c_void, _u2: *mut c_void) {
    // SAFETY: as above.
    unsafe {
        let s = &mut *(u1 as *mut Slot);
        *s = Slot { done: true, status, object: 0, message: message.to_string_lossy() };
    }
}

thread_local! {
    /// Uncaptured (validation) errors of the current device.
    static ERRORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn on_error(_device: *const WGPUDevice, kind: u32, message: WGPUStringView, _u1: *mut c_void, _u2: *mut c_void) {
    // SAFETY: the message view is valid during the call.
    let text = unsafe { message.to_string_lossy() };
    println!("wgpu error (type {kind}): {text}");
    ERRORS.with(|e| e.borrow_mut().push(text));
}

static CALLBACKS: AtomicUsize = AtomicUsize::new(0);
fn count_callback(_cmd: &DrawCmd, user: usize) { CALLBACKS.fetch_add(user, Ordering::Relaxed); }

/// A [`Slot`] an async callback fills through its userdata pointer while the
/// test waits (interior mutability: the write happens behind the test's back).
#[derive(Default)]
struct Pending(UnsafeCell<Slot>);

impl Pending {
    fn userdata(&self) -> *mut c_void { self.0.get() as *mut c_void }
    fn get(&self) -> &Slot {
        // SAFETY: read only between callbacks (the callbacks run inside the
        // ProcessEvents / poll calls made by wait(), on this thread).
        unsafe { &*self.0.get() }
    }
}

/// Pumps the instance until `slot` is filled (at most ~2 s).
fn wait(wgpu: &WebGpu, instance: WGPUInstance, device: WGPUDevice, slot: &Pending) -> bool {
    for _ in 0..2000 {
        if slot.get().done {
            return true;
        }
        // SAFETY: our instance / device.
        unsafe {
            (wgpu.api.wgpuInstanceProcessEvents)(instance);
            if let (Some(poll), false) = (wgpu.device_poll, device.is_null()) {
                poll(device, 0, core::ptr::null());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    slot.get().done
}

const ROW_BYTES: u32 = (W * 4).div_ceil(256) * 256; // copies need 256-byte rows

/// Records a pass that clears the target and lets `draw` encode into it, copies
/// the target into `readback`, submits, maps and returns tightly packed RGBA.
#[allow(clippy::too_many_arguments)]
fn render_and_read(wgpu: &WebGpu, instance: WGPUInstance, device: WGPUDevice, queue: WGPUQueue, target: WGPUTexture, view: WGPUTextureView,
                   readback: WGPUBuffer, draw: impl FnOnce(WGPURenderPassEncoder)) -> Option<Vec<u8>> {
    let api = &wgpu.api;
    // SAFETY (block): WebGPU calls on our objects; descriptors point at live
    // locals; the mapped range is read within its ROW_BYTES * H bytes.
    unsafe {
        let enc = (api.wgpuDeviceCreateCommandEncoder)(device, &WGPUCommandEncoderDescriptor::default());
        let color = WGPURenderPassColorAttachment {
            view,
            depthSlice: WGPU_DEPTH_SLICE_UNDEFINED,
            loadOp: WGPULoadOp_Clear,
            storeOp: WGPUStoreOp_Store,
            clearValue: WGPUColor { r: 20.0 / 255.0, g: 22.0 / 255.0, b: 28.0 / 255.0, a: 1.0 },
            ..Default::default()
        };
        let rp = WGPURenderPassDescriptor { colorAttachmentCount: 1, colorAttachments: &color, ..Default::default() };
        let pass = (api.wgpuCommandEncoderBeginRenderPass)(enc, &rp);
        draw(pass);
        (api.wgpuRenderPassEncoderEnd)(pass);
        (api.wgpuRenderPassEncoderRelease)(pass);
        let src = WGPUTexelCopyTextureInfo { texture: target, aspect: WGPUTextureAspect_All, ..Default::default() };
        let dst = WGPUTexelCopyBufferInfo { layout: WGPUTexelCopyBufferLayout { offset: 0, bytesPerRow: ROW_BYTES, rowsPerImage: H }, buffer: readback };
        (api.wgpuCommandEncoderCopyTextureToBuffer)(enc, &src, &dst, &WGPUExtent3D { width: W, height: H, depthOrArrayLayers: 1 });
        let cmd = (api.wgpuCommandEncoderFinish)(enc, &WGPUCommandEncoderDescriptor::default());
        (api.wgpuQueueSubmit)(queue, 1, &cmd);
        (api.wgpuCommandBufferRelease)(cmd);
        (api.wgpuCommandEncoderRelease)(enc);

        let slot = Pending::default();
        let info = WGPUBufferMapCallbackInfo {
            mode: WGPUCallbackMode_AllowProcessEvents,
            callback: Some(on_map),
            userdata1: slot.userdata(),
            ..Default::default()
        };
        (api.wgpuBufferMapAsync)(readback, WGPUMapMode_Read, 0, (ROW_BYTES * H) as usize, info);
        if !wait(wgpu, instance, device, &slot) || slot.get().status != WGPUMapAsyncStatus_Success {
            println!("map failed: done {} status {} {}", slot.get().done, slot.get().status, slot.get().message);
            return None;
        }
        let p = (api.wgpuBufferGetConstMappedRange)(readback, 0, (ROW_BYTES * H) as usize) as *const u8;
        if p.is_null() {
            (api.wgpuBufferUnmap)(readback);
            return None;
        }
        let mut out = vec![0u8; (W * H * 4) as usize];
        for y in 0..H as usize {
            core::ptr::copy_nonoverlapping(p.add(y * ROW_BYTES as usize), out.as_mut_ptr().add(y * W as usize * 4), W as usize * 4);
        }
        (api.wgpuBufferUnmap)(readback);
        Some(out)
    }
}

/// One backend: true when it ran (false = skipped: no such adapter).
fn run_backend(wgpu: &std::rc::Rc<WebGpu>, backend: u32, name: &str, failures: &mut Vec<String>) -> bool {
    let api = &wgpu.api;
    ERRORS.with(|e| e.borrow_mut().clear());
    // SAFETY (block): WebGPU setup; every object made here is released at the end.
    let (instance, adapter, device, queue) = unsafe {
        let instance = (api.wgpuCreateInstance)(core::ptr::null());
        if instance.is_null() {
            println!("SKIP {name}: wgpuCreateInstance failed");
            return false;
        }
        let opts = WGPURequestAdapterOptions { backendType: backend, featureLevel: WGPUFeatureLevel_Core, ..Default::default() };
        let slot = Pending::default();
        let info = WGPURequestAdapterCallbackInfo {
            mode: WGPUCallbackMode_AllowProcessEvents,
            callback: Some(on_adapter),
            userdata1: slot.userdata(),
            ..Default::default()
        };
        (api.wgpuInstanceRequestAdapter)(instance, &opts, info);
        if !wait(wgpu, instance, core::ptr::null_mut(), &slot) || slot.get().status != WGPURequestAdapterStatus_Success || slot.get().object == 0 {
            println!("SKIP {name}: no adapter ({})", slot.get().message);
            (api.wgpuInstanceRelease)(instance);
            return false;
        }
        let adapter = slot.get().object as WGPUAdapter;
        let mut ai = WGPUAdapterInfo::default();
        (api.wgpuAdapterGetInfo)(adapter, &mut ai);
        println!("WebGPU {name}: {} (backend {})", ai.device.to_string_lossy(), ai.backendType);
        (api.wgpuAdapterInfoFreeMembers)(ai);

        let mut dd = WGPUDeviceDescriptor::default();
        dd.uncapturedErrorCallbackInfo.callback = Some(on_error);
        let slot = Pending::default();
        let info = WGPURequestDeviceCallbackInfo {
            mode: WGPUCallbackMode_AllowProcessEvents,
            callback: Some(on_device),
            userdata1: slot.userdata(),
            ..Default::default()
        };
        (api.wgpuAdapterRequestDevice)(adapter, &dd, info);
        if !wait(wgpu, instance, core::ptr::null_mut(), &slot) || slot.get().status != WGPURequestDeviceStatus_Success || slot.get().object == 0 {
            println!("SKIP {name}: no device ({})", slot.get().message);
            (api.wgpuAdapterRelease)(adapter);
            (api.wgpuInstanceRelease)(instance);
            return false;
        }
        let device = slot.get().object as WGPUDevice;
        (instance, adapter, device, (api.wgpuDeviceGetQueue)(device))
    };

    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    ctx.set_fixed_delta_time(1.0 / 60.0);
    let mut scene = BackendScene::default();
    let mut reference = BackendReference::new(&mut ctx);

    let mut r = RendererWebGpu::new(wgpu.clone());
    check!(failures, !r.init()); // no device yet
    r.device = device;
    r.queue = queue;
    r.color_format = WGPUTextureFormat_RGBA8Unorm;
    check!(failures, r.init());
    check!(failures, r.init()); // a second init() keeps the objects
    check!(failures, r.ready());
    let atlas = {
        let a = ctx.font_atlas();
        r.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, atlas == TextureId(1)); // slot 0 -> id 1

    // SAFETY (block): the offscreen target and readback buffer.
    let (target, view, readback) = unsafe {
        let td = WGPUTextureDescriptor {
            size: WGPUExtent3D { width: W, height: H, depthOrArrayLayers: 1 },
            mipLevelCount: 1,
            sampleCount: 1,
            dimension: WGPUTextureDimension_2D,
            format: WGPUTextureFormat_RGBA8Unorm,
            usage: WGPUTextureUsage_RenderAttachment | WGPUTextureUsage_CopySrc,
            ..Default::default()
        };
        let target = (api.wgpuDeviceCreateTexture)(device, &td);
        let view = (api.wgpuTextureCreateView)(target, core::ptr::null());
        let bd = WGPUBufferDescriptor { size: u64::from(ROW_BYTES * H), usage: WGPUBufferUsage_MapRead | WGPUBufferUsage_CopyDst, ..Default::default() };
        (target, view, (api.wgpuDeviceCreateBuffer)(device, &bd))
    };

    // The picture (after a few frames, as the other runtime tests: the first
    // frame has no content size yet, so no scrollbar).
    for _ in 0..3 {
        ctx.new_frame();
        build_backend_scene(&mut ctx, &mut scene);
        ctx.render();
    }
    let reference_px = reference.render(&mut ctx, &mut scene);
    ctx.font_atlas_mut().set_tex_id(atlas);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    ctx.render();
    let pixels = render_and_read(wgpu, instance, device, queue, target, view, readback, |pass| {
        r.pass_encoder = pass;
        r.new_frame();
        r.render_draw_data(&ctx.draw_data());
        r.pass_encoder = core::ptr::null_mut();
    });
    check!(failures, pixels.is_some());
    if let (Some(p), Ok(dir)) = (&pixels, std::env::var("VG_DUMP_DIR")) {
        let ppm = |name: &str, px: &[u8]| {
            let mut out = format!("P6\n{W} {H}\n255\n").into_bytes();
            for c in px.chunks(4) { out.extend_from_slice(&c[..3]); }
            std::fs::write(std::path::Path::new(&dir).join(name), out).unwrap();
        };
        ppm(&format!("wgpu_{name}.ppm"), p);
        ppm("sw.ppm", &reference_px);
        let (mut x0, mut y0, mut x1, mut y1, mut n) = (W, H, 0, 0, 0);
        let mut worst = [0i32; 3];
        for y in 0..H { for x in 0..W {
            let i = ((y * W + x) * 4) as usize;
            let d: Vec<i32> = (0..3).map(|c| (p[i + c] as i32 - reference_px[i + c] as i32).abs()).collect();
            if d.iter().any(|&v| v > 24) { n += 1; x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y);
                if n < 6 { println!("  diff at ({x},{y}): wgpu {:?} sw {:?}", &p[i..i+4], &reference_px[i..i+4]); } }
            for c in 0..3 { worst[c] = worst[c].max(d[c]); }
        }}
        println!("  {n} bad pixels in ({x0},{y0})-({x1},{y1}); worst {worst:?}");
    }
    let matched = pixels.map_or(0.0, |p| compare_backend(&reference_px, &p, false));
    println!("WebGPU ({name}) vs software: {:.2}% pixels within tolerance", matched * 100.0);
    check!(failures, matched > 0.97);

    // Nearest filter, an application callback, an unknown texture id: all
    // encoded without a validation error, the callback run once.
    CALLBACKS.store(0, Ordering::Relaxed);
    ctx.new_frame();
    build_backend_scene(&mut ctx, &mut scene);
    {
        let fg = ctx.foreground_draw_list();
        fg.add_sampler_filter(SamplerFilter::Nearest);
        fg.add_image(atlas, Vec2::new(10.0, 280.0), Vec2::new(50.0, 310.0));
        fg.add_callback(count_callback, 1);
        fg.add_image_with(TextureId(999), Vec2::new(60.0, 280.0), Vec2::new(90.0, 310.0), Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0),
                     Color::rgba(255, 0, 0, 255));
        fg.add_sampler_filter(SamplerFilter::Linear);
    }
    ctx.render();
    let second = render_and_read(wgpu, instance, device, queue, target, view, readback, |pass| {
        r.pass_encoder = pass;
        r.new_frame();
        r.render_draw_data(&ctx.draw_data());
        r.pass_encoder = core::ptr::null_mut();
    });
    check!(failures, second.is_some());
    check!(failures, CALLBACKS.load(Ordering::Relaxed) == 1);
    if let Some(p) = &second {
        // The unknown texture drew nothing: the clear colour shows through.
        let at = ((295 * W + 75) * 4) as usize;
        check!(failures, p[at] == 20 && p[at + 1] == 22 && p[at + 2] == 28);
    }

    // Texture churn: slots are reused; bad ids and input are refused.
    let rgba = vec![128u8; 32 * 32 * 4];
    for _ in 0..64 {
        let t = r.create_texture(32, 32, &rgba);
        check!(failures, t == TextureId(2));
        r.destroy_texture(t);
    }
    r.destroy_texture(TextureId(2)); // twice
    r.destroy_texture(TextureId(0xDEAD_BEEF));
    r.destroy_texture(TextureId::NONE);
    check!(failures, r.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(failures, r.create_texture(64, 64, &rgba) == TextureId::NONE); // short buffer
    check!(failures, r.create_texture(9000, 1, &vec![0u8; 9000 * 4]) == TextureId::NONE); // past 8192
    check!(failures, r.texture_count() == 1);
    for l in r.take_log() {
        println!("webgpu: {l}");
    }
    r.shutdown();
    check!(failures, r.texture_count() == 0 && !r.ready());
    r.shutdown(); // twice is harmless

    // SAFETY: make sure all work has finished, then release what we made.
    unsafe {
        if let Some(poll) = wgpu.device_poll {
            poll(device, 1, core::ptr::null());
        }
        (api.wgpuBufferRelease)(readback);
        (api.wgpuTextureViewRelease)(view);
        (api.wgpuTextureRelease)(target);
        (api.wgpuQueueRelease)(queue);
        (api.wgpuDeviceRelease)(device);
        (api.wgpuAdapterRelease)(adapter);
        (api.wgpuInstanceRelease)(instance);
    }
    let errors = ERRORS.with(|e| e.borrow().len());
    check!(failures, errors == 0);
    true
}

#[test]
fn webgpu_offscreen() {
    use_third_party_dlls();
    let Some(wgpu) = WebGpu::open() else {
        println!("SKIP: no WebGPU implementation (wgpu_native.dll / libwgpu_native.so)");
        return;
    };
    let mut failures: Vec<String> = Vec::new();
    let mut ran = 0;
    for (backend, name) in [(WGPUBackendType_Undefined, "default"), (WGPUBackendType_Vulkan, "Vulkan"), (WGPUBackendType_D3D12, "Direct3D 12")] {
        if run_backend(&wgpu, backend, name, &mut failures) {
            ran += 1;
        }
    }
    if ran == 0 {
        println!("SKIP: no WebGPU adapter");
    }
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("webgpu runtime test passed ({ran} backend(s))");
}
