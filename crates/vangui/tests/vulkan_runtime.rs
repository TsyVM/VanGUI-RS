//! Port of `tests/test_vulkan_headless.vg`: the Vulkan renderer at run time,
//! offscreen (no window, no swapchain).
//!
//! Creates a Vulkan device (any driver; Mesa lavapipe works headless), renders a
//! busy VanGUI frame into an offscreen colour attachment with
//! [`RendererVulkan`] and compares it with the software renderer. The Khronos
//! validation layer is enabled when installed and any validation error fails
//! the test. Also exercises texture churn (slot reuse, deferred destruction),
//! draw callbacks, buffer growth and shutdown. Skipped (passes with a SKIP
//! line) when no Vulkan driver is available. The Vulkan loader is opened at
//! run time, as the renderer does.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, Ordering};

use vangui::platform::Renderer;
use vangui::{Color, Cond, Context, DrawCmd, DrawFlags, TextureId, Vec2};
use vangui::backends::sys::vulkan::*;
use vangui::backends::vulkan::RendererVulkan;
use vangui::software::SoftwareRenderer;

const W: u32 = 400;
const H: u32 = 320;

static VALIDATION_ERRORS: AtomicI32 = AtomicI32::new(0);
static CALLBACK_HITS: AtomicI32 = AtomicI32::new(0);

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

unsafe extern "system" fn debug_cb(severity: u32, _types: u32, data: *const VkDebugUtilsMessengerCallbackDataEXT, _user: *mut c_void) -> VkBool32 {
    if severity & (VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT | VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT) != 0 {
        // SAFETY: the layer passes valid callback data (or null).
        let msg = unsafe {
            if data.is_null() || (*data).pMessage.is_null() { "?".to_string() } else { CStr::from_ptr((*data).pMessage).to_string_lossy().into_owned() }
        };
        println!("VALIDATION: {msg}");
        if severity & VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT != 0 {
            VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
    }
    VK_FALSE
}

fn count_callback(_cmd: &DrawCmd, _user: usize) { CALLBACK_HITS.fetch_add(1, Ordering::Relaxed); }

struct Vk {
    loader: VulkanLoader,
    inst: Option<VkInstanceFns>,
    dev: Option<VkDeviceFns>,
    instance: VkInstance,
    messenger: VkDebugUtilsMessengerEXT,
    phys: VkPhysicalDevice,
    device: VkDevice,
    queue: VkQueue,
    family: u32,
    pool: VkCommandPool,
    cmd: VkCommandBuffer,
    pass: VkRenderPass,
    image: VkImage,
    image_mem: VkDeviceMemory,
    view: VkImageView,
    fb: VkFramebuffer,
    readback: VkBuffer,
    readback_mem: VkDeviceMemory,
    fence: VkFence,
    validation: bool,
}

fn memory_type(v: &Vk, bits: u32, flags: u32) -> u32 {
    let mut props = VkPhysicalDeviceMemoryProperties::default();
    // SAFETY: live physical device.
    unsafe { (v.inst.as_ref().unwrap().vkGetPhysicalDeviceMemoryProperties)(v.phys, &mut props) };
    (0..props.memoryTypeCount).find(|&i| (bits & (1 << i)) != 0 && (props.memoryTypes[i as usize].propertyFlags & flags) == flags).unwrap_or(0)
}

fn create_vulkan(v: &mut Vk) -> bool {
    let Ok(global) = v.loader.global_fns() else { return false };
    // SAFETY (block): Vulkan calls with valid create infos; every object made is
    // recorded in `v` and destroyed by destroy_vulkan().
    unsafe {
        let mut layer_count = 0u32;
        (global.vkEnumerateInstanceLayerProperties)(&mut layer_count, null_mut());
        let mut layers = vec![VkLayerProperties::default(); layer_count as usize];
        if layer_count != 0 {
            (global.vkEnumerateInstanceLayerProperties)(&mut layer_count, layers.as_mut_ptr());
        }
        v.validation = layers.iter().any(|l| c_name(&l.layerName) == "VK_LAYER_KHRONOS_validation");

        let app = VkApplicationInfo {
            sType: VK_STRUCTURE_TYPE_APPLICATION_INFO,
            pApplicationName: c"vangui_test_vulkan".as_ptr(),
            apiVersion: VK_API_VERSION_1_0,
            ..Default::default()
        };
        let layer_names: [*const c_char; 1] = [c"VK_LAYER_KHRONOS_validation".as_ptr()];
        let ext_names: [*const c_char; 1] = [c"VK_EXT_debug_utils".as_ptr()];
        let mut ici = VkInstanceCreateInfo { sType: VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, pApplicationInfo: &app, ..Default::default() };
        if v.validation {
            ici.enabledLayerCount = 1;
            ici.ppEnabledLayerNames = layer_names.as_ptr();
            ici.enabledExtensionCount = 1;
            ici.ppEnabledExtensionNames = ext_names.as_ptr();
        }
        if (global.vkCreateInstance)(&ici, null(), &mut v.instance) != VK_SUCCESS {
            return false;
        }
        let Ok(inst) = v.loader.instance_fns(v.instance) else { return false };
        v.inst = Some(inst);
        if v.validation {
            let p = v.loader.proc(v.instance, "vkCreateDebugUtilsMessengerEXT");
            if !p.is_null() {
                let create: unsafe extern "system" fn(VkInstance, *const VkDebugUtilsMessengerCreateInfoEXT, *const c_void,
                                                      *mut VkDebugUtilsMessengerEXT) -> VkResult = std::mem::transmute(p);
                let mci = VkDebugUtilsMessengerCreateInfoEXT {
                    sType: VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT,
                    messageSeverity: VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT | VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT,
                    messageType: VK_DEBUG_UTILS_MESSAGE_TYPE_GENERAL_BIT_EXT | VK_DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT,
                    pfnUserCallback: Some(debug_cb),
                    ..Default::default()
                };
                create(v.instance, &mci, null(), &mut v.messenger);
            }
        }

        let mut count = 0u32;
        (inst.vkEnumeratePhysicalDevices)(v.instance, &mut count, null_mut());
        if count == 0 {
            return false;
        }
        let mut devices = vec![null_mut(); count as usize];
        (inst.vkEnumeratePhysicalDevices)(v.instance, &mut count, devices.as_mut_ptr());
        v.phys = devices[0];

        let mut qcount = 0u32;
        (inst.vkGetPhysicalDeviceQueueFamilyProperties)(v.phys, &mut qcount, null_mut());
        let mut families = vec![VkQueueFamilyProperties::default(); qcount as usize];
        (inst.vkGetPhysicalDeviceQueueFamilyProperties)(v.phys, &mut qcount, families.as_mut_ptr());
        let Some(family) = families.iter().position(|f| f.queueFlags & VK_QUEUE_GRAPHICS_BIT != 0) else { return false };
        v.family = family as u32;

        let priority = 1.0f32;
        let qci = VkDeviceQueueCreateInfo {
            sType: VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
            queueFamilyIndex: v.family,
            queueCount: 1,
            pQueuePriorities: &priority,
            ..Default::default()
        };
        let dci = VkDeviceCreateInfo { sType: VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, queueCreateInfoCount: 1, pQueueCreateInfos: &qci, ..Default::default() };
        if (inst.vkCreateDevice)(v.phys, &dci, null(), &mut v.device) != VK_SUCCESS {
            return false;
        }
        let Ok(dev) = v.loader.device_fns(&inst, v.device) else { return false };
        v.dev = Some(dev);
        (dev.vkGetDeviceQueue)(v.device, v.family, 0, &mut v.queue);

        let pci = VkCommandPoolCreateInfo {
            sType: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
            flags: VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
            queueFamilyIndex: v.family,
            ..Default::default()
        };
        if (dev.vkCreateCommandPool)(v.device, &pci, null(), &mut v.pool) != VK_SUCCESS {
            return false;
        }
        let cai = VkCommandBufferAllocateInfo {
            sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            commandPool: v.pool,
            level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
            commandBufferCount: 1,
            ..Default::default()
        };
        if (dev.vkAllocateCommandBuffers)(v.device, &cai, &mut v.cmd) != VK_SUCCESS {
            return false;
        }

        // Offscreen colour target.
        let ii = VkImageCreateInfo {
            sType: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            imageType: VK_IMAGE_TYPE_2D,
            format: VK_FORMAT_R8G8B8A8_UNORM,
            extent: VkExtent3D { width: W, height: H, depth: 1 },
            mipLevels: 1,
            arrayLayers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage: VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT,
            ..Default::default()
        };
        if (dev.vkCreateImage)(v.device, &ii, null(), &mut v.image) != VK_SUCCESS {
            return false;
        }
        let mut req = VkMemoryRequirements::default();
        (dev.vkGetImageMemoryRequirements)(v.device, v.image, &mut req);
        let mut mai = VkMemoryAllocateInfo {
            sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
            allocationSize: req.size,
            memoryTypeIndex: memory_type(v, req.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT),
            ..Default::default()
        };
        if (dev.vkAllocateMemory)(v.device, &mai, null(), &mut v.image_mem) != VK_SUCCESS {
            return false;
        }
        (dev.vkBindImageMemory)(v.device, v.image, v.image_mem, 0);
        let vi = VkImageViewCreateInfo {
            sType: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
            image: v.image,
            viewType: VK_IMAGE_VIEW_TYPE_2D,
            format: VK_FORMAT_R8G8B8A8_UNORM,
            subresourceRange: VkImageSubresourceRange { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, baseMipLevel: 0, levelCount: 1, baseArrayLayer: 0,
                                                        layerCount: 1 },
            ..Default::default()
        };
        if (dev.vkCreateImageView)(v.device, &vi, null(), &mut v.view) != VK_SUCCESS {
            return false;
        }

        let att = VkAttachmentDescription {
            format: VK_FORMAT_R8G8B8A8_UNORM,
            samples: VK_SAMPLE_COUNT_1_BIT,
            loadOp: VK_ATTACHMENT_LOAD_OP_CLEAR,
            storeOp: VK_ATTACHMENT_STORE_OP_STORE,
            stencilLoadOp: VK_ATTACHMENT_LOAD_OP_DONT_CARE,
            stencilStoreOp: VK_ATTACHMENT_STORE_OP_DONT_CARE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            finalLayout: VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            ..Default::default()
        };
        let reference = VkAttachmentReference { attachment: 0, layout: VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
        let sub = VkSubpassDescription {
            pipelineBindPoint: VK_PIPELINE_BIND_POINT_GRAPHICS,
            colorAttachmentCount: 1,
            pColorAttachments: &reference,
            ..Default::default()
        };
        let rpi = VkRenderPassCreateInfo {
            sType: VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO,
            attachmentCount: 1,
            pAttachments: &att,
            subpassCount: 1,
            pSubpasses: &sub,
            ..Default::default()
        };
        if (dev.vkCreateRenderPass)(v.device, &rpi, null(), &mut v.pass) != VK_SUCCESS {
            return false;
        }
        let fi = VkFramebufferCreateInfo {
            sType: VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO,
            renderPass: v.pass,
            attachmentCount: 1,
            pAttachments: &v.view,
            width: W,
            height: H,
            layers: 1,
            ..Default::default()
        };
        if (dev.vkCreateFramebuffer)(v.device, &fi, null(), &mut v.fb) != VK_SUCCESS {
            return false;
        }

        let bi = VkBufferCreateInfo {
            sType: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            size: u64::from(W) * u64::from(H) * 4,
            usage: VK_BUFFER_USAGE_TRANSFER_DST_BIT,
            ..Default::default()
        };
        if (dev.vkCreateBuffer)(v.device, &bi, null(), &mut v.readback) != VK_SUCCESS {
            return false;
        }
        (dev.vkGetBufferMemoryRequirements)(v.device, v.readback, &mut req);
        mai.allocationSize = req.size;
        mai.memoryTypeIndex = memory_type(v, req.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
        if (dev.vkAllocateMemory)(v.device, &mai, null(), &mut v.readback_mem) != VK_SUCCESS {
            return false;
        }
        (dev.vkBindBufferMemory)(v.device, v.readback, v.readback_mem, 0);

        let fci = VkFenceCreateInfo { sType: VK_STRUCTURE_TYPE_FENCE_CREATE_INFO, ..Default::default() };
        (dev.vkCreateFence)(v.device, &fci, null(), &mut v.fence) == VK_SUCCESS
    }
}

fn destroy_vulkan(v: &mut Vk) {
    // SAFETY (block): our own objects, after the device went idle.
    unsafe {
        if let (false, Some(dev)) = (v.device.is_null(), v.dev) {
            (dev.vkDeviceWaitIdle)(v.device);
            if v.fence != 0 {
                (dev.vkDestroyFence)(v.device, v.fence, null());
            }
            if v.readback != 0 {
                (dev.vkDestroyBuffer)(v.device, v.readback, null());
            }
            if v.readback_mem != 0 {
                (dev.vkFreeMemory)(v.device, v.readback_mem, null());
            }
            if v.fb != 0 {
                (dev.vkDestroyFramebuffer)(v.device, v.fb, null());
            }
            if v.pass != 0 {
                (dev.vkDestroyRenderPass)(v.device, v.pass, null());
            }
            if v.view != 0 {
                (dev.vkDestroyImageView)(v.device, v.view, null());
            }
            if v.image != 0 {
                (dev.vkDestroyImage)(v.device, v.image, null());
            }
            if v.image_mem != 0 {
                (dev.vkFreeMemory)(v.device, v.image_mem, null());
            }
            if v.pool != 0 {
                (dev.vkDestroyCommandPool)(v.device, v.pool, null());
            }
            (dev.vkDestroyDevice)(v.device, null());
        }
        if v.messenger != 0 {
            let p = v.loader.proc(v.instance, "vkDestroyDebugUtilsMessengerEXT");
            if !p.is_null() {
                let destroy: unsafe extern "system" fn(VkInstance, VkDebugUtilsMessengerEXT, *const c_void) = std::mem::transmute(p);
                destroy(v.instance, v.messenger, null());
            }
        }
        if let (false, Some(inst)) = (v.instance.is_null(), v.inst) {
            (inst.vkDestroyInstance)(v.instance, null());
        }
    }
}

/// Records one frame: begin the pass, let `draw` issue commands, end the
/// pass, copy the attachment to the read-back buffer, submit and wait.
fn render_frame(v: &Vk, r: &mut RendererVulkan, draw: impl FnOnce(&mut RendererVulkan), out: Option<&mut Vec<u8>>) -> bool {
    let dev = v.dev.unwrap();
    // SAFETY (block): our command buffer / queue / fence; the mapped range is the read-back buffer's.
    unsafe {
        (dev.vkResetCommandBuffer)(v.cmd, 0);
        let bi = VkCommandBufferBeginInfo {
            sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
            flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
            ..Default::default()
        };
        if (dev.vkBeginCommandBuffer)(v.cmd, &bi) != VK_SUCCESS {
            return false;
        }
        let clear = VkClearValue { color: [20.0 / 255.0, 22.0 / 255.0, 28.0 / 255.0, 1.0] };
        let rbi = VkRenderPassBeginInfo {
            sType: VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO,
            renderPass: v.pass,
            framebuffer: v.fb,
            renderArea: VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: W, height: H } },
            clearValueCount: 1,
            pClearValues: &clear,
            ..Default::default()
        };
        (dev.vkCmdBeginRenderPass)(v.cmd, &rbi, VK_SUBPASS_CONTENTS_INLINE);
        r.command_buffer = v.cmd;
        r.new_frame();
        draw(r);
        (dev.vkCmdEndRenderPass)(v.cmd);
        let region = VkBufferImageCopy {
            imageSubresource: VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, mipLevel: 0, baseArrayLayer: 0, layerCount: 1 },
            imageExtent: VkExtent3D { width: W, height: H, depth: 1 },
            ..Default::default()
        };
        (dev.vkCmdCopyImageToBuffer)(v.cmd, v.image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, v.readback, 1, &region);
        if (dev.vkEndCommandBuffer)(v.cmd) != VK_SUCCESS {
            return false;
        }
        let si = VkSubmitInfo { sType: VK_STRUCTURE_TYPE_SUBMIT_INFO, commandBufferCount: 1, pCommandBuffers: &v.cmd, ..Default::default() };
        (dev.vkResetFences)(v.device, 1, &v.fence);
        if (dev.vkQueueSubmit)(v.queue, 1, &si, v.fence) != VK_SUCCESS {
            return false;
        }
        if (dev.vkWaitForFences)(v.device, 1, &v.fence, VK_TRUE, 10_000_000_000) != VK_SUCCESS {
            return false;
        }
        if let Some(out) = out {
            out.resize((W * H * 4) as usize, 0);
            let mut mapped: *mut c_void = null_mut();
            if (dev.vkMapMemory)(v.device, v.readback_mem, 0, VK_WHOLE_SIZE, 0, &mut mapped) != VK_SUCCESS {
                return false;
            }
            std::ptr::copy_nonoverlapping(mapped as *const u8, out.as_mut_ptr(), out.len());
            (dev.vkUnmapMemory)(v.device, v.readback_mem);
        }
    }
    true
}

fn build_scene(ctx: &mut Context, value: f32, flag: &mut bool) {
    ctx.set_next_window_pos(Vec2::new(20.0, 20.0), Cond::Always);
    ctx.set_next_window_size(Vec2::new(300.0, 260.0));
    if ctx.begin("VK parity") {
        ctx.text("Vulkan vs software");
        let _ = ctx.checkbox("Checkbox", flag);
        let mut v = value;
        let _ = ctx.slider_float("Slider", &mut v, 0.0, 1.0);
        let _ = ctx.button("Button");
        ctx.progress_bar(0.6);
        ctx.separator();
        for i in 0..12 {
            ctx.text(format!("Line {i} of clipped content"));
        }
    }
    ctx.end();
}

fn red_marker(ctx: &mut Context) {
    ctx.foreground_draw_list().add_rect_filled(Vec2::new(300.0, 280.0), Vec2::new(390.0, 310.0), Color::rgba(200, 60, 60, 255));
}

#[test]
fn vulkan_runtime() {
    let Some(loader) = VulkanLoader::open() else {
        println!("SKIP: no Vulkan loader available");
        return;
    };
    let mut v = Vk {
        loader,
        inst: None,
        dev: None,
        instance: null_mut(),
        messenger: 0,
        phys: null_mut(),
        device: null_mut(),
        queue: null_mut(),
        family: 0,
        pool: 0,
        cmd: null_mut(),
        pass: 0,
        image: 0,
        image_mem: 0,
        view: 0,
        fb: 0,
        readback: 0,
        readback_mem: 0,
        fence: 0,
        validation: false,
    };
    if !create_vulkan(&mut v) {
        println!("SKIP: no Vulkan device available");
        destroy_vulkan(&mut v);
        return;
    }
    let mut failures: Vec<String> = Vec::new();
    {
        let mut props: VkPhysicalDeviceProperties = Default::default();
        // SAFETY: live physical device; `props` is at least the C size.
        unsafe { (v.inst.unwrap().vkGetPhysicalDeviceProperties)(v.phys, &mut props) };
        println!("Vulkan: {} (validation layer {})", c_name(&props.deviceName), if v.validation { "on" } else { "not installed" });
    }

    let mut ctx = Context::new();
    ctx.set_display_size(Vec2::new(W as f32, H as f32));
    ctx.set_fixed_delta_time(1.0 / 60.0);
    let mut flag = true;

    let mut vk = RendererVulkan::new();
    vk.instance = v.instance;
    vk.physical_device = v.phys;
    vk.device = v.device;
    vk.queue = v.queue;
    vk.queue_family = v.family;
    vk.render_pass = v.pass;
    vk.image_count = 2;
    vk.framebuffer_width = W;
    vk.framebuffer_height = H;
    let inited = vk.init();
    check!(failures, inited);
    if !inited {
        println!("{:?}", vk.take_log());
    }

    let mut sw = SoftwareRenderer::new();
    let _ = sw.init();
    sw.resize(W, H);
    sw.set_clear_color(Color::rgba(20, 22, 28, 255));
    sw.upload_font_atlas(ctx.font_atlas_mut());
    let sw_atlas = ctx.font_atlas().tex_id();
    let vk_atlas = {
        let a = ctx.font_atlas();
        vk.create_texture(a.tex_width(), a.tex_height(), a.pixel_data())
    };
    check!(failures, vk_atlas != TextureId::NONE);

    for _ in 0..3 {
        ctx.new_frame();
        build_scene(&mut ctx, 0.25, &mut flag);
        ctx.render();
    }

    // Software reference.
    ctx.font_atlas_mut().set_tex_id(sw_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    red_marker(&mut ctx);
    ctx.render();
    sw.new_frame();
    sw.render_draw_data(&ctx.draw_data());
    let reference = sw.pixels().to_vec();

    // Vulkan.
    ctx.font_atlas_mut().set_tex_id(vk_atlas);
    ctx.new_frame();
    build_scene(&mut ctx, 0.25, &mut flag);
    ctx.foreground_draw_list().add_callback(count_callback, 0);
    red_marker(&mut ctx);
    ctx.render();
    let mut vk_pixels: Vec<u8> = Vec::new();
    check!(failures, render_frame(&v, &mut vk, |r| r.render_draw_data(&ctx.draw_data()), Some(&mut vk_pixels)));
    check!(failures, CALLBACK_HITS.load(Ordering::Relaxed) == 1);

    if vk_pixels.len() == (W * H * 4) as usize {
        let (mut close, mut total, mut sum_diff) = (0usize, 0usize, 0f64);
        for i in 0..(W * H) as usize {
            let worst = (0..3).map(|c| (reference[i * 4 + c] as i32 - vk_pixels[i * 4 + c] as i32).abs()).max().unwrap_or(0);
            sum_diff += worst as f64;
            if worst <= 24 {
                close += 1;
            }
            total += 1;
        }
        let matched = close as f64 / total as f64;
        println!("Vulkan vs software: {:.2}% pixels within tolerance, mean max-channel diff {:.2}", matched * 100.0, sum_diff / total as f64);
        check!(failures, matched > 0.97);
        let m = (295 * W as usize + 345) * 4;
        check!(failures, vk_pixels[m] > 180 && vk_pixels[m + 1] < 90); // red marker present
        let bg = ((H as usize - 2) * W as usize + 2) * 4;
        check!(failures, vk_pixels[bg] < 40); // clear colour outside the window
    }

    // Texture churn: slots are reused and destruction is deferred, so many
    // frames of create/draw/destroy must neither leak nor trip validation.
    let rgba = vec![200u8; 64 * 64 * 4];
    for _ in 0..40 {
        let t = vk.create_texture(64, 64, &rgba);
        check!(failures, t != TextureId::NONE);
        ctx.new_frame();
        build_scene(&mut ctx, 0.5, &mut flag);
        ctx.foreground_draw_list().add_image(t, Vec2::new(10.0, 270.0), Vec2::new(74.0, 318.0));
        ctx.render();
        check!(failures, render_frame(&v, &mut vk, |r| r.render_draw_data(&ctx.draw_data()), None));
        vk.destroy_texture(t);
    }
    vk.destroy_texture(TextureId(999_999)); // unknown id: ignored
    check!(failures, vk.create_texture(0, 0, &rgba) == TextureId::NONE);
    check!(failures, vk.create_texture(8, 8, &[]) == TextureId::NONE);
    check!(failures, vk.texture_count() == 1); // Rust: only the atlas is live (slots reused)
    println!("deferred releases after the churn: {}", vk.deferred_release_count());
    // Rust: a release waits image_count + 1 frames (collected in new_frame), so the
    // last three frames' textures and the one just destroyed are still queued.
    check!(failures, vk.deferred_release_count() == 4);

    // Buffer growth: a much heavier frame than any before it.
    ctx.new_frame();
    build_scene(&mut ctx, 0.75, &mut flag);
    for i in 0..3000 {
        let (x, y) = ((i % 100) as f32 * 4.0, (i / 100) as f32 * 10.0);
        ctx.foreground_draw_list().add_rect_filled_with(Vec2::new(x, y), Vec2::new(x + 3.0, y + 8.0), Color::rgba(40, 160, 90, 255), 2.0, DrawFlags::NONE);
    }
    ctx.render();
    check!(failures, render_frame(&v, &mut vk, |r| r.render_draw_data(&ctx.draw_data()), Some(&mut vk_pixels)));
    // An empty frame and a zero-sized display must be harmless.
    ctx.new_frame();
    ctx.render();
    check!(failures, render_frame(&v, &mut vk, |r| r.render_draw_data(&ctx.draw_data()), None));

    vk.shutdown();
    vk.shutdown(); // idempotent
    check!(failures, vk.texture_count() == 0 && vk.deferred_release_count() == 0);
    drop(ctx);
    destroy_vulkan(&mut v);

    check!(failures, VALIDATION_ERRORS.load(Ordering::Relaxed) == 0);
    assert!(failures.is_empty(), "{} check(s) failed:\n{}", failures.len(), failures.join("\n"));
    println!("vulkan headless test passed");
}
