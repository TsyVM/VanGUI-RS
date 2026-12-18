//! Vulkan renderer backend (port of `backends/vulkan/vg_renderer_vulkan.vg`).
//!
//! The application owns the instance, device, queue, render pass and the
//! command buffer being recorded; set them before `init()`. Each frame:
//!
//! ```ignore
//! renderer.command_buffer = cmd;      // inside vkCmdBeginRenderPass
//! renderer.new_frame();
//! renderer.render_draw_data(&ctx.draw_data());
//! ```
//!
//! Resource safety: textures are uploaded synchronously on `queue` through a
//! one-shot command buffer, so no staging memory outlives `create_texture()`;
//! destroyed textures and grown vertex / index buffers are released only after
//! `image_count` further frames, when the GPU can no longer be using them;
//! texture slots are reused; every Vulkan result is checked.
//!
//! C++ → Rust: the C++ backend links the Vulkan loader; this one opens it at
//! run time in `init()` (or uses the application's `vkGetInstanceProcAddr`,
//! [`RendererVulkan::get_instance_proc_addr`]) and resolves the entry points
//! for the application's instance and device, so `instance` must be set too.
//! Blur commands run the application's blur handler through
//! [`RendererVulkan::render_draw_data_with_blur`] (C++ `run_blur_handler`).
//! Also unlike C++: a draw command whose indices run past its list is skipped,
//! `create_texture` refuses a pixel buffer shorter than `width * height * 4`,
//! and nothing is called through entry points that were never loaded.

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::{null, null_mut};

use vangui::draw::draw_list::DrawCallback;
use vangui::effects::draw::BlurHandler;
use vangui::platform::Renderer;
use vangui::{DrawData, DrawIdx, DrawVert, TextureId};

use crate::backends::sys::vulkan::*;

/// Texture slots (descriptor sets) the renderer can hold (`k_max_textures`).
pub const MAX_TEXTURES: u32 = 4096;

// ---------------------------------------------------------------------------
// SPIR-V shaders (precompiled with glslangValidator -V; the binaries are the
// ones VanGUI 1.x shipped, the fragment shader rewritten to the single
// combined-image-sampler binding this backend's descriptor layout uses)
// ---------------------------------------------------------------------------

// #version 450 core
// layout(location = 0) in vec2 aPos;
// layout(location = 1) in vec2 aUV;
// layout(location = 2) in vec4 aColor;
// layout(push_constant) uniform uPushConstant { vec2 uScale; vec2 uTranslate; } pc;
// out gl_PerVertex { vec4 gl_Position; };
// layout(location = 0) out struct { vec4 Color; vec2 UV; } Out;
// void main() {
//     Out.Color = aColor; Out.UV = aUV;
//     gl_Position = vec4(aPos * pc.uScale + pc.uTranslate, 0, 1);
// }
const VS_SPV: &[u32] = &[
    0x07230203, 0x00010000, 0x0008000b, 0x0000002e, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x000a000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000b, 0x0000000f, 0x00000015,
    0x0000001b, 0x0000001c, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d,
    0x00000000, 0x00030005, 0x00000009, 0x00000000, 0x00050006, 0x00000009, 0x00000000, 0x6f6c6f43,
    0x00000072, 0x00040006, 0x00000009, 0x00000001, 0x00005655, 0x00030005, 0x0000000b, 0x0074754f,
    0x00040005, 0x0000000f, 0x6c6f4361, 0x0000726f, 0x00030005, 0x00000015, 0x00565561, 0x00060005,
    0x00000019, 0x505f6c67, 0x65567265, 0x78657472, 0x00000000, 0x00060006, 0x00000019, 0x00000000,
    0x505f6c67, 0x7469736f, 0x006e6f69, 0x00030005, 0x0000001b, 0x00000000, 0x00040005, 0x0000001c,
    0x736f5061, 0x00000000, 0x00060005, 0x0000001e, 0x73755075, 0x6e6f4368, 0x6e617473, 0x00000074,
    0x00050006, 0x0000001e, 0x00000000, 0x61635375, 0x0000656c, 0x00060006, 0x0000001e, 0x00000001,
    0x61725475, 0x616c736e, 0x00006574, 0x00030005, 0x00000020, 0x00006370, 0x00040047, 0x0000000b,
    0x0000001e, 0x00000000, 0x00040047, 0x0000000f, 0x0000001e, 0x00000002, 0x00040047, 0x00000015,
    0x0000001e, 0x00000001, 0x00030047, 0x00000019, 0x00000002, 0x00050048, 0x00000019, 0x00000000,
    0x0000000b, 0x00000000, 0x00040047, 0x0000001c, 0x0000001e, 0x00000000, 0x00030047, 0x0000001e,
    0x00000002, 0x00050048, 0x0000001e, 0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x0000001e,
    0x00000001, 0x00000023, 0x00000008, 0x00020013, 0x00000002, 0x00030021, 0x00000003, 0x00000002,
    0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00040017,
    0x00000008, 0x00000006, 0x00000002, 0x0004001e, 0x00000009, 0x00000007, 0x00000008, 0x00040020,
    0x0000000a, 0x00000003, 0x00000009, 0x0004003b, 0x0000000a, 0x0000000b, 0x00000003, 0x00040015,
    0x0000000c, 0x00000020, 0x00000001, 0x0004002b, 0x0000000c, 0x0000000d, 0x00000000, 0x00040020,
    0x0000000e, 0x00000001, 0x00000007, 0x0004003b, 0x0000000e, 0x0000000f, 0x00000001, 0x00040020,
    0x00000011, 0x00000003, 0x00000007, 0x0004002b, 0x0000000c, 0x00000013, 0x00000001, 0x00040020,
    0x00000014, 0x00000001, 0x00000008, 0x0004003b, 0x00000014, 0x00000015, 0x00000001, 0x00040020,
    0x00000017, 0x00000003, 0x00000008, 0x0003001e, 0x00000019, 0x00000007, 0x00040020, 0x0000001a,
    0x00000003, 0x00000019, 0x0004003b, 0x0000001a, 0x0000001b, 0x00000003, 0x0004003b, 0x00000014,
    0x0000001c, 0x00000001, 0x0004001e, 0x0000001e, 0x00000008, 0x00000008, 0x00040020, 0x0000001f,
    0x00000009, 0x0000001e, 0x0004003b, 0x0000001f, 0x00000020, 0x00000009, 0x00040020, 0x00000021,
    0x00000009, 0x00000008, 0x0004002b, 0x00000006, 0x00000028, 0x00000000, 0x0004002b, 0x00000006,
    0x00000029, 0x3f800000, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8,
    0x00000005, 0x0004003d, 0x00000007, 0x00000010, 0x0000000f, 0x00050041, 0x00000011, 0x00000012,
    0x0000000b, 0x0000000d, 0x0003003e, 0x00000012, 0x00000010, 0x0004003d, 0x00000008, 0x00000016,
    0x00000015, 0x00050041, 0x00000017, 0x00000018, 0x0000000b, 0x00000013, 0x0003003e, 0x00000018,
    0x00000016, 0x0004003d, 0x00000008, 0x0000001d, 0x0000001c, 0x00050041, 0x00000021, 0x00000022,
    0x00000020, 0x0000000d, 0x0004003d, 0x00000008, 0x00000023, 0x00000022, 0x00050085, 0x00000008,
    0x00000024, 0x0000001d, 0x00000023, 0x00050041, 0x00000021, 0x00000025, 0x00000020, 0x00000013,
    0x0004003d, 0x00000008, 0x00000026, 0x00000025, 0x00050081, 0x00000008, 0x00000027, 0x00000024,
    0x00000026, 0x00050051, 0x00000006, 0x0000002a, 0x00000027, 0x00000000, 0x00050051, 0x00000006,
    0x0000002b, 0x00000027, 0x00000001, 0x00070050, 0x00000007, 0x0000002c, 0x0000002a, 0x0000002b,
    0x00000028, 0x00000029, 0x00050041, 0x00000011, 0x0000002d, 0x0000001b, 0x0000000d, 0x0003003e,
    0x0000002d, 0x0000002c, 0x000100fd, 0x00010038,
];

// #version 450 core
// layout(location = 0) out vec4 fColor;
// layout(set = 0, binding = 0) uniform sampler2D sTexture;
// layout(location = 0) in struct { vec4 Color; vec2 UV; } In;
// void main() { fColor = In.Color * texture(sTexture, In.UV.st); }
const FS_SPV: &[u32] = &[
    0x07230203, 0x00010000, 0x0008000b, 0x00000023, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0007000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000, 0x00000009, 0x0000000d, 0x00030010,
    0x00000004, 0x00000007, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d,
    0x00000000, 0x00040005, 0x00000009, 0x6c6f4366, 0x0000726f, 0x00030005, 0x0000000b, 0x00000000,
    0x00050006, 0x0000000b, 0x00000000, 0x6f6c6f43, 0x00000072, 0x00040006, 0x0000000b, 0x00000001,
    0x00005655, 0x00030005, 0x0000000d, 0x00006e49, 0x00050005, 0x00000015, 0x78655473, 0x65727574,
    0x00000000, 0x00040047, 0x00000009, 0x0000001e, 0x00000000, 0x00040047, 0x0000000d, 0x0000001e,
    0x00000000, 0x00040047, 0x00000015, 0x00000021, 0x00000000, 0x00040047, 0x00000015, 0x00000022,
    0x00000000, 0x00020013, 0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006,
    0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00040020, 0x00000008, 0x00000003,
    0x00000007, 0x0004003b, 0x00000008, 0x00000009, 0x00000003, 0x00040017, 0x0000000a, 0x00000006,
    0x00000002, 0x0004001e, 0x0000000b, 0x00000007, 0x0000000a, 0x00040020, 0x0000000c, 0x00000001,
    0x0000000b, 0x0004003b, 0x0000000c, 0x0000000d, 0x00000001, 0x00040015, 0x0000000e, 0x00000020,
    0x00000001, 0x0004002b, 0x0000000e, 0x0000000f, 0x00000000, 0x00040020, 0x00000010, 0x00000001,
    0x00000007, 0x00090019, 0x00000013, 0x00000006, 0x00000001, 0x00000000, 0x00000000, 0x00000000,
    0x00000001, 0x00000000, 0x0003001b, 0x0000001b, 0x00000013, 0x00040020, 0x00000014, 0x00000000,
    0x0000001b, 0x0004003b, 0x00000014, 0x00000015, 0x00000000, 0x0004002b, 0x0000000e, 0x0000001d,
    0x00000001, 0x00040020, 0x0000001e, 0x00000001, 0x0000000a, 0x00050036, 0x00000002, 0x00000004,
    0x00000000, 0x00000003, 0x000200f8, 0x00000005, 0x00050041, 0x00000010, 0x00000011, 0x0000000d,
    0x0000000f, 0x0004003d, 0x00000007, 0x00000012, 0x00000011, 0x0004003d, 0x0000001b, 0x00000016,
    0x00000015, 0x00050041, 0x0000001e, 0x0000001f, 0x0000000d, 0x0000001d, 0x0004003d, 0x0000000a,
    0x00000020, 0x0000001f, 0x00050057, 0x00000007, 0x00000021, 0x00000016, 0x00000020, 0x00050085,
    0x00000007, 0x00000022, 0x00000012, 0x00000021, 0x0003003e, 0x00000009, 0x00000022, 0x000100fd,
    0x00010038,
];

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// The vertex / index buffers of one frame in flight (`VgVkFrameResources`).
#[derive(Clone, Copy, Default)]
struct FrameResources {
    vtx_buffer: VkBuffer,
    vtx_memory: VkDeviceMemory,
    vtx_buffer_size: VkDeviceSize,
    idx_buffer: VkBuffer,
    idx_memory: VkDeviceMemory,
    idx_buffer_size: VkDeviceSize,
}

/// `VgVkTexture`.
#[derive(Clone, Copy, Default)]
struct Texture {
    image: VkImage,
    memory: VkDeviceMemory,
    view: VkImageView,
    desc_set: VkDescriptorSet,
    in_use: bool,
}

/// Something the GPU may still read; destroyed once `frame` is old enough (`VgVkGarbage`).
#[derive(Clone, Copy, Default)]
struct Garbage {
    frame: u64,
    buffer: VkBuffer,
    memory: VkDeviceMemory,
    image: VkImage,
    view: VkImageView,
    desc_set: VkDescriptorSet,
}

/// The entry points `init()` resolved (and the loader they came from).
struct Fns {
    _loader: VulkanLoader,
    inst: VkInstanceFns,
    dev: VkDeviceFns,
}

/// The Vulkan implementation of [`Renderer`] (`VgRendererVulkan`).
pub struct RendererVulkan {
    // Must be set before init()
    pub instance: VkInstance,
    pub physical_device: VkPhysicalDevice,
    pub device: VkDevice,
    pub queue: VkQueue,
    pub queue_family: u32,
    pub render_pass: VkRenderPass,
    /// Recording, inside the render pass.
    pub command_buffer: VkCommandBuffer,
    /// Frames in flight.
    pub image_count: u32,
    /// `VkSampleCountFlagBits` of the render pass.
    pub msaa_samples: u32,
    /// Framebuffer size in pixels; 0 = display_size * framebuffer_scale.
    pub framebuffer_width: u32,
    pub framebuffer_height: u32,
    /// The application's `vkGetInstanceProcAddr`; None opens the system's
    /// Vulkan loader in `init()`.
    pub get_instance_proc_addr: Option<PFN_vkGetInstanceProcAddr>,

    fns: Option<Fns>,
    vert_module: VkShaderModule,
    frag_module: VkShaderModule,
    pipeline_layout: VkPipelineLayout,
    pipeline: VkPipeline,
    desc_set_layout: VkDescriptorSetLayout,
    desc_pool: VkDescriptorPool,
    sampler: VkSampler,
    upload_pool: VkCommandPool,

    frame_resources: Vec<FrameResources>,
    frame_index: u64,

    textures: Vec<Texture>,
    free_slots: Vec<u32>,
    garbage: Vec<Garbage>,

    vtx_scratch: Vec<DrawVert>,
    idx_scratch: Vec<DrawIdx>,
    log: Vec<String>,
}

impl Default for RendererVulkan {
    fn default() -> Self {
        RendererVulkan {
            instance: null_mut(),
            physical_device: null_mut(),
            device: null_mut(),
            queue: null_mut(),
            queue_family: 0,
            render_pass: VK_NULL_HANDLE,
            command_buffer: null_mut(),
            image_count: 2,
            msaa_samples: VK_SAMPLE_COUNT_1_BIT,
            framebuffer_width: 0,
            framebuffer_height: 0,
            get_instance_proc_addr: None,
            fns: None,
            vert_module: VK_NULL_HANDLE,
            frag_module: VK_NULL_HANDLE,
            pipeline_layout: VK_NULL_HANDLE,
            pipeline: VK_NULL_HANDLE,
            desc_set_layout: VK_NULL_HANDLE,
            desc_pool: VK_NULL_HANDLE,
            sampler: VK_NULL_HANDLE,
            upload_pool: VK_NULL_HANDLE,
            frame_resources: Vec::new(),
            frame_index: 0,
            textures: Vec::new(),
            free_slots: Vec::new(),
            garbage: Vec::new(),
            vtx_scratch: Vec::new(),
            idx_scratch: Vec::new(),
            log: Vec::new(),
        }
    }
}

impl RendererVulkan {
    pub fn new() -> RendererVulkan { RendererVulkan::default() }

    /// Texture slots in use.
    pub fn texture_count(&self) -> usize { self.textures.iter().filter(|t| t.in_use).count() }

    /// Resources waiting until the GPU can no longer read them.
    pub fn deferred_release_count(&self) -> usize { self.garbage.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    // ---- Helpers ----

    fn find_memory_type(&self, f: &Fns, type_bits: u32, flags: VkFlags) -> u32 {
        let mut props = VkPhysicalDeviceMemoryProperties::default();
        // SAFETY: live physical device; `props` is a local of the C size.
        unsafe { (f.inst.vkGetPhysicalDeviceMemoryProperties)(self.physical_device, &mut props) };
        for i in 0..props.memoryTypeCount.min(VK_MAX_MEMORY_TYPES as u32) {
            if (type_bits & (1u32 << i)) != 0 && (props.memoryTypes[i as usize].propertyFlags & flags) == flags {
                return i;
            }
        }
        0xFFFF_FFFF
    }

    /// A buffer with bound memory; None (nothing left behind) on failure.
    fn create_buffer(&self, f: &Fns, size: VkDeviceSize, usage: VkFlags, props: VkFlags) -> Option<(VkBuffer, VkDeviceMemory)> {
        let d = &f.dev;
        let ci = VkBufferCreateInfo {
            sType: VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,
            size,
            usage,
            sharingMode: VK_SHARING_MODE_EXCLUSIVE,
            ..Default::default()
        };
        let mut buffer: VkBuffer = VK_NULL_HANDLE;
        let mut memory: VkDeviceMemory = VK_NULL_HANDLE;
        // SAFETY (block): live device; out pointers are locals; every object made is destroyed on failure.
        unsafe {
            if (d.vkCreateBuffer)(self.device, &ci, null(), &mut buffer) != VK_SUCCESS {
                return None;
            }
            let mut req = VkMemoryRequirements::default();
            (d.vkGetBufferMemoryRequirements)(self.device, buffer, &mut req);
            let ai = VkMemoryAllocateInfo {
                sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                allocationSize: req.size,
                memoryTypeIndex: self.find_memory_type(f, req.memoryTypeBits, props),
                ..Default::default()
            };
            if ai.memoryTypeIndex == 0xFFFF_FFFF
                || (d.vkAllocateMemory)(self.device, &ai, null(), &mut memory) != VK_SUCCESS
                || (d.vkBindBufferMemory)(self.device, buffer, memory, 0) != VK_SUCCESS
            {
                if memory != VK_NULL_HANDLE {
                    (d.vkFreeMemory)(self.device, memory, null());
                }
                (d.vkDestroyBuffer)(self.device, buffer, null());
                return None;
            }
        }
        Some((buffer, memory))
    }

    fn collect_garbage(&mut self, everything: bool) {
        let Some(f) = &self.fns else { return };
        let keep_frames = u64::from(self.image_count.max(1)) + 1;
        let frame_index = self.frame_index;
        let expired = |g: &Garbage| everything || frame_index >= g.frame + keep_frames;
        let d = &f.dev;
        for g in self.garbage.iter().filter(|g| expired(g)) {
            // SAFETY: our objects, no longer used by the GPU.
            unsafe {
                if g.desc_set != VK_NULL_HANDLE {
                    (d.vkFreeDescriptorSets)(self.device, self.desc_pool, 1, &g.desc_set);
                }
                if g.view != VK_NULL_HANDLE {
                    (d.vkDestroyImageView)(self.device, g.view, null());
                }
                if g.image != VK_NULL_HANDLE {
                    (d.vkDestroyImage)(self.device, g.image, null());
                }
                if g.buffer != VK_NULL_HANDLE {
                    (d.vkDestroyBuffer)(self.device, g.buffer, null());
                }
                if g.memory != VK_NULL_HANDLE {
                    (d.vkFreeMemory)(self.device, g.memory, null());
                }
            }
        }
        self.garbage.retain(|g| !expired(g));
    }

    fn load_functions(&mut self) -> bool {
        let loader = match self.get_instance_proc_addr {
            Some(p) => VulkanLoader::from_proc_addr(p),
            None => match VulkanLoader::open() {
                Some(l) => l,
                None => {
                    self.log.push("vulkan: no Vulkan loader (vulkan-1 / libvulkan) on this system".into());
                    return false;
                }
            },
        };
        // SAFETY: the application's instance; a null one is defined (the loader returns no
        // instance functions and init() fails with the message below).
        let inst = match unsafe { loader.instance_fns(self.instance) } {
            Ok(i) => i,
            Err(missing) => {
                self.log.push(format!("vulkan: {missing} instance entry points missing (set instance before init())"));
                return false;
            }
        };
        // SAFETY: the application's live device of that instance (init() refuses a null one).
        let dev = match unsafe { loader.device_fns(&inst, self.device) } {
            Ok(d) => d,
            Err(missing) => {
                self.log.push(format!("vulkan: {missing} device entry points missing"));
                return false;
            }
        };
        self.fns = Some(Fns { _loader: loader, inst, dev });
        true
    }

    // ---- Device objects ----

    fn create_device_objects(&mut self) -> bool {
        let Some(f) = self.fns.take() else { return false };
        let ok = self.create_device_objects_with(&f);
        self.fns = Some(f);
        ok
    }

    fn create_device_objects_with(&mut self, f: &Fns) -> bool {
        let d = &f.dev;
        let dev = self.device;
        // SAFETY (block): creation calls on the live device; every description
        // points at locals that outlive the call; out pointers are our fields.
        unsafe {
            let sci = VkSamplerCreateInfo {
                sType: VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO,
                magFilter: VK_FILTER_LINEAR,
                minFilter: VK_FILTER_LINEAR,
                mipmapMode: VK_SAMPLER_MIPMAP_MODE_LINEAR,
                addressModeU: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeV: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                addressModeW: VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
                minLod: -1000.0,
                maxLod: 1000.0,
                maxAnisotropy: 1.0,
                ..Default::default()
            };
            if (d.vkCreateSampler)(dev, &sci, null(), &mut self.sampler) != VK_SUCCESS {
                return false;
            }

            let binding = VkDescriptorSetLayoutBinding {
                descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
                descriptorCount: 1,
                stageFlags: VK_SHADER_STAGE_FRAGMENT_BIT,
                pImmutableSamplers: &self.sampler,
                ..Default::default()
            };
            let dsl_ci = VkDescriptorSetLayoutCreateInfo {
                sType: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
                bindingCount: 1,
                pBindings: &binding,
                ..Default::default()
            };
            if (d.vkCreateDescriptorSetLayout)(dev, &dsl_ci, null(), &mut self.desc_set_layout) != VK_SUCCESS {
                return false;
            }

            let pool_size = VkDescriptorPoolSize { type_: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, descriptorCount: MAX_TEXTURES };
            let dp_ci = VkDescriptorPoolCreateInfo {
                sType: VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,
                flags: VK_DESCRIPTOR_POOL_CREATE_FREE_DESCRIPTOR_SET_BIT,
                maxSets: MAX_TEXTURES,
                poolSizeCount: 1,
                pPoolSizes: &pool_size,
                ..Default::default()
            };
            if (d.vkCreateDescriptorPool)(dev, &dp_ci, null(), &mut self.desc_pool) != VK_SUCCESS {
                return false;
            }

            let cp_ci = VkCommandPoolCreateInfo {
                sType: VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,
                flags: VK_COMMAND_POOL_CREATE_TRANSIENT_BIT,
                queueFamilyIndex: self.queue_family,
                ..Default::default()
            };
            if (d.vkCreateCommandPool)(dev, &cp_ci, null(), &mut self.upload_pool) != VK_SUCCESS {
                return false;
            }

            let push_range = VkPushConstantRange { stageFlags: VK_SHADER_STAGE_VERTEX_BIT, offset: 0, size: (size_of::<f32>() * 4) as u32 }; // scale + translate
            let pl_ci = VkPipelineLayoutCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,
                setLayoutCount: 1,
                pSetLayouts: &self.desc_set_layout,
                pushConstantRangeCount: 1,
                pPushConstantRanges: &push_range,
                ..Default::default()
            };
            if (d.vkCreatePipelineLayout)(dev, &pl_ci, null(), &mut self.pipeline_layout) != VK_SUCCESS {
                return false;
            }

            let vs_ci = VkShaderModuleCreateInfo {
                sType: VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
                codeSize: core::mem::size_of_val(VS_SPV),
                pCode: VS_SPV.as_ptr(),
                ..Default::default()
            };
            if (d.vkCreateShaderModule)(dev, &vs_ci, null(), &mut self.vert_module) != VK_SUCCESS {
                return false;
            }
            let fs_ci = VkShaderModuleCreateInfo {
                sType: VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
                codeSize: core::mem::size_of_val(FS_SPV),
                pCode: FS_SPV.as_ptr(),
                ..Default::default()
            };
            if (d.vkCreateShaderModule)(dev, &fs_ci, null(), &mut self.frag_module) != VK_SUCCESS {
                return false;
            }

            // Pipeline
            let main = c"main";
            let stages = [
                VkPipelineShaderStageCreateInfo {
                    sType: VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                    stage: VK_SHADER_STAGE_VERTEX_BIT,
                    module: self.vert_module,
                    pName: main.as_ptr(),
                    ..Default::default()
                },
                VkPipelineShaderStageCreateInfo {
                    sType: VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                    stage: VK_SHADER_STAGE_FRAGMENT_BIT,
                    module: self.frag_module,
                    pName: main.as_ptr(),
                    ..Default::default()
                },
            ];

            let bind_desc = VkVertexInputBindingDescription { binding: 0, stride: size_of::<DrawVert>() as u32, inputRate: VK_VERTEX_INPUT_RATE_VERTEX };
            let attr_descs = [
                VkVertexInputAttributeDescription { location: 0, binding: 0, format: VK_FORMAT_R32G32_SFLOAT, offset: 0 },  // pos
                VkVertexInputAttributeDescription { location: 1, binding: 0, format: VK_FORMAT_R32G32_SFLOAT, offset: 8 },  // uv
                VkVertexInputAttributeDescription { location: 2, binding: 0, format: VK_FORMAT_R8G8B8A8_UNORM, offset: 16 }, // col
            ];
            let vi_ci = VkPipelineVertexInputStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
                vertexBindingDescriptionCount: 1,
                pVertexBindingDescriptions: &bind_desc,
                vertexAttributeDescriptionCount: 3,
                pVertexAttributeDescriptions: attr_descs.as_ptr(),
                ..Default::default()
            };
            let ia_ci = VkPipelineInputAssemblyStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO,
                topology: VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
                ..Default::default()
            };
            let vp_ci = VkPipelineViewportStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO,
                viewportCount: 1,
                scissorCount: 1,
                ..Default::default()
            };
            let rs_ci = VkPipelineRasterizationStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO,
                polygonMode: VK_POLYGON_MODE_FILL,
                cullMode: VK_CULL_MODE_NONE,
                frontFace: VK_FRONT_FACE_COUNTER_CLOCKWISE,
                lineWidth: 1.0,
                ..Default::default()
            };
            let ms_ci = VkPipelineMultisampleStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO,
                rasterizationSamples: self.msaa_samples,
                ..Default::default()
            };
            let cb_att = VkPipelineColorBlendAttachmentState {
                blendEnable: VK_TRUE,
                srcColorBlendFactor: VK_BLEND_FACTOR_SRC_ALPHA,
                dstColorBlendFactor: VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA,
                colorBlendOp: VK_BLEND_OP_ADD,
                srcAlphaBlendFactor: VK_BLEND_FACTOR_ONE,
                dstAlphaBlendFactor: VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA,
                alphaBlendOp: VK_BLEND_OP_ADD,
                colorWriteMask: VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT,
            };
            let cb_ci = VkPipelineColorBlendStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO,
                attachmentCount: 1,
                pAttachments: &cb_att,
                ..Default::default()
            };
            let ds_ci = VkPipelineDepthStencilStateCreateInfo { sType: VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, ..Default::default() };
            let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
            let dyn_ci = VkPipelineDynamicStateCreateInfo {
                sType: VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO,
                dynamicStateCount: 2,
                pDynamicStates: dynamic_states.as_ptr(),
                ..Default::default()
            };
            let gp_ci = VkGraphicsPipelineCreateInfo {
                sType: VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO,
                stageCount: 2,
                pStages: stages.as_ptr(),
                pVertexInputState: &vi_ci,
                pInputAssemblyState: &ia_ci,
                pViewportState: &vp_ci,
                pRasterizationState: &rs_ci,
                pMultisampleState: &ms_ci,
                pDepthStencilState: &ds_ci,
                pColorBlendState: &cb_ci,
                pDynamicState: &dyn_ci,
                layout: self.pipeline_layout,
                renderPass: self.render_pass,
                ..Default::default()
            };
            if (d.vkCreateGraphicsPipelines)(dev, VK_NULL_HANDLE, 1, &gp_ci, null(), &mut self.pipeline) != VK_SUCCESS {
                self.pipeline = VK_NULL_HANDLE;
                return false;
            }
        }
        true
    }

    fn destroy_device_objects(&mut self) {
        if self.device.is_null() {
            return;
        }
        let Some(f) = &self.fns else { return };
        let (d, dev) = (&f.dev, self.device);
        // SAFETY: our objects on the live device (the caller waited for it to go idle).
        unsafe {
            if self.pipeline != VK_NULL_HANDLE {
                (d.vkDestroyPipeline)(dev, self.pipeline, null());
            }
            if self.pipeline_layout != VK_NULL_HANDLE {
                (d.vkDestroyPipelineLayout)(dev, self.pipeline_layout, null());
            }
            if self.vert_module != VK_NULL_HANDLE {
                (d.vkDestroyShaderModule)(dev, self.vert_module, null());
            }
            if self.frag_module != VK_NULL_HANDLE {
                (d.vkDestroyShaderModule)(dev, self.frag_module, null());
            }
            if self.upload_pool != VK_NULL_HANDLE {
                (d.vkDestroyCommandPool)(dev, self.upload_pool, null());
            }
            if self.desc_pool != VK_NULL_HANDLE {
                (d.vkDestroyDescriptorPool)(dev, self.desc_pool, null());
            }
            if self.desc_set_layout != VK_NULL_HANDLE {
                (d.vkDestroyDescriptorSetLayout)(dev, self.desc_set_layout, null());
            }
            if self.sampler != VK_NULL_HANDLE {
                (d.vkDestroySampler)(dev, self.sampler, null());
            }
        }
        self.pipeline = VK_NULL_HANDLE;
        self.pipeline_layout = VK_NULL_HANDLE;
        self.vert_module = VK_NULL_HANDLE;
        self.frag_module = VK_NULL_HANDLE;
        self.upload_pool = VK_NULL_HANDLE;
        self.desc_pool = VK_NULL_HANDLE;
        self.desc_set_layout = VK_NULL_HANDLE;
        self.sampler = VK_NULL_HANDLE;
    }

    // ---- Textures ----

    /// Copies `pixels` into `image` through a staging buffer and a one-shot
    /// command buffer on `queue`, waiting for it, and leaves the image in
    /// SHADER_READ_ONLY_OPTIMAL.
    fn upload_image(&self, f: &Fns, image: VkImage, width: u32, height: u32, pixels: &[u8]) -> bool {
        let d = &f.dev;
        let upload_size = u64::from(width) * u64::from(height) * 4;
        let Some((staging, staging_mem)) =
            self.create_buffer(f, upload_size, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)
        else {
            return false;
        };

        let mut ok = false;
        // SAFETY (block): calls on the live device / queue with our objects; the
        // mapped range is the staging buffer's `upload_size` bytes, and `pixels`
        // holds at least that many (checked by create_texture).
        unsafe {
            let mut mapped: *mut c_void = null_mut();
            if (d.vkMapMemory)(self.device, staging_mem, 0, upload_size, 0, &mut mapped) == VK_SUCCESS {
                core::ptr::copy_nonoverlapping(pixels.as_ptr(), mapped as *mut u8, upload_size as usize);
                (d.vkUnmapMemory)(self.device, staging_mem);

                let cb_ai = VkCommandBufferAllocateInfo {
                    sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                    commandPool: self.upload_pool,
                    level: VK_COMMAND_BUFFER_LEVEL_PRIMARY,
                    commandBufferCount: 1,
                    ..Default::default()
                };
                let mut cmd: VkCommandBuffer = null_mut();
                if (d.vkAllocateCommandBuffers)(self.device, &cb_ai, &mut cmd) == VK_SUCCESS {
                    let begin = VkCommandBufferBeginInfo {
                        sType: VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                        flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT,
                        ..Default::default()
                    };
                    if (d.vkBeginCommandBuffer)(cmd, &begin) == VK_SUCCESS {
                        let mut barrier = VkImageMemoryBarrier {
                            sType: VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER,
                            srcAccessMask: 0,
                            dstAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
                            oldLayout: VK_IMAGE_LAYOUT_UNDEFINED,
                            newLayout: VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                            srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                            dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                            image,
                            subresourceRange: VkImageSubresourceRange { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, levelCount: 1, layerCount: 1,
                                                                        ..Default::default() },
                            ..Default::default()
                        };
                        (d.vkCmdPipelineBarrier)(cmd, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, null(), 0, null(), 1,
                                                 &barrier);

                        let region = VkBufferImageCopy {
                            imageSubresource: VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, layerCount: 1, ..Default::default() },
                            imageExtent: VkExtent3D { width, height, depth: 1 },
                            ..Default::default()
                        };
                        (d.vkCmdCopyBufferToImage)(cmd, staging, image, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &region);

                        barrier.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
                        barrier.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
                        barrier.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
                        barrier.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
                        (d.vkCmdPipelineBarrier)(cmd, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, 0, null(), 0, null(),
                                                 1, &barrier);

                        if (d.vkEndCommandBuffer)(cmd) == VK_SUCCESS {
                            let submit = VkSubmitInfo {
                                sType: VK_STRUCTURE_TYPE_SUBMIT_INFO,
                                commandBufferCount: 1,
                                pCommandBuffers: &cmd,
                                ..Default::default()
                            };
                            ok = (d.vkQueueSubmit)(self.queue, 1, &submit, VK_NULL_HANDLE) == VK_SUCCESS
                                && (d.vkQueueWaitIdle)(self.queue) == VK_SUCCESS;
                        }
                    }
                    (d.vkFreeCommandBuffers)(self.device, self.upload_pool, 1, &cmd);
                }
            }
            // The upload has completed (or failed), so staging memory is freed
            // now: nothing leaks per texture.
            (d.vkDestroyBuffer)(self.device, staging, null());
            (d.vkFreeMemory)(self.device, staging_mem, null());
        }
        ok
    }

    fn release_texture(&self, f: &Fns, tex: &mut Texture) {
        let d = &f.dev;
        // SAFETY: our objects (the device is idle or they were never used).
        unsafe {
            if tex.desc_set != VK_NULL_HANDLE {
                (d.vkFreeDescriptorSets)(self.device, self.desc_pool, 1, &tex.desc_set);
            }
            if tex.view != VK_NULL_HANDLE {
                (d.vkDestroyImageView)(self.device, tex.view, null());
            }
            if tex.image != VK_NULL_HANDLE {
                (d.vkDestroyImage)(self.device, tex.image, null());
            }
            if tex.memory != VK_NULL_HANDLE {
                (d.vkFreeMemory)(self.device, tex.memory, null());
            }
        }
        *tex = Texture::default();
    }

    // ---- Render ----

    /// Grows a frame's vertex (`index == false`) or index buffer to `needed`
    /// bytes; the old buffer goes to the garbage ring (the previous frame may
    /// still read it).
    fn grow(&mut self, f: &Fns, frame: usize, index: bool, needed: VkDeviceSize, usage: VkFlags) -> bool {
        let fr = self.frame_resources[frame];
        let (buffer, memory, capacity) =
            if index { (fr.idx_buffer, fr.idx_memory, fr.idx_buffer_size) } else { (fr.vtx_buffer, fr.vtx_memory, fr.vtx_buffer_size) };
        if buffer != VK_NULL_HANDLE && capacity >= needed {
            return true;
        }
        if buffer != VK_NULL_HANDLE {
            self.garbage.push(Garbage { frame: self.frame_index, buffer, memory, ..Default::default() });
        }
        let capacity = needed + needed / 2;
        let made = self.create_buffer(f, capacity, usage, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
        let (b, m, c) = made.map_or((VK_NULL_HANDLE, VK_NULL_HANDLE, 0), |(b, m)| (b, m, capacity));
        let fr = &mut self.frame_resources[frame];
        if index {
            (fr.idx_buffer, fr.idx_memory, fr.idx_buffer_size) = (b, m, c);
        } else {
            (fr.vtx_buffer, fr.vtx_memory, fr.vtx_buffer_size) = (b, m, c);
        }
        made.is_some()
    }

    fn setup_state(&self, f: &Fns, frame: usize, dd: &DrawData<'_>, fb_w: u32, fb_h: u32) {
        let d = &f.dev;
        let fr = &self.frame_resources[frame];
        let cmd = self.command_buffer;
        // SAFETY: the application's command buffer is recording inside the render pass; our objects are live.
        unsafe {
            (d.vkCmdBindPipeline)(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, self.pipeline);
            let offset: VkDeviceSize = 0;
            (d.vkCmdBindVertexBuffers)(cmd, 0, 1, &fr.vtx_buffer, &offset);
            (d.vkCmdBindIndexBuffer)(cmd, fr.idx_buffer, 0, if size_of::<DrawIdx>() == 2 { VK_INDEX_TYPE_UINT16 } else { VK_INDEX_TYPE_UINT32 });
            let viewport = VkViewport { width: fb_w as f32, height: fb_h as f32, minDepth: 0.0, maxDepth: 1.0, ..Default::default() };
            (d.vkCmdSetViewport)(cmd, 0, 1, &viewport);
            let pc: [f32; 4] = [
                2.0 / dd.display_size.x,
                2.0 / dd.display_size.y,
                -1.0 - dd.display_pos.x * (2.0 / dd.display_size.x),
                -1.0 - dd.display_pos.y * (2.0 / dd.display_size.y),
            ];
            (d.vkCmdPushConstants)(cmd, self.pipeline_layout, VK_SHADER_STAGE_VERTEX_BIT, 0, size_of::<[f32; 4]>() as u32,
                                   pc.as_ptr() as *const c_void);
        }
    }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, blur: Option<&mut BlurHandler>) {
        if self.command_buffer.is_null() || self.pipeline == VK_NULL_HANDLE || self.frame_resources.is_empty() {
            return;
        }
        let Some(f) = self.fns.take() else { return };
        self.render_with(&f, dd, blur);
        self.fns = Some(f);
    }

    fn render_with(&mut self, f: &Fns, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        let fb_w_f = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h_f = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w_f >= 1.0 && fb_h_f >= 1.0 && fb_w_f.is_finite() && fb_h_f.is_finite()) {
            return;
        }
        let fb_w = if self.framebuffer_width != 0 { self.framebuffer_width } else { fb_w_f as u32 };
        let fb_h = if self.framebuffer_height != 0 { self.framebuffer_height } else { fb_h_f as u32 };

        self.vtx_scratch.clear();
        self.idx_scratch.clear();
        let mut base: DrawIdx = 0;
        for list in &dd.draw_lists {
            let v = list.vertices();
            self.vtx_scratch.extend_from_slice(v);
            self.idx_scratch.extend(list.indices().iter().map(|&i| i.wrapping_add(base)));
            base = base.wrapping_add(v.len() as DrawIdx);
        }
        if self.vtx_scratch.is_empty() || self.idx_scratch.is_empty() {
            return;
        }

        let frame = (self.frame_index % self.frame_resources.len() as u64) as usize;
        let vtx_size = (self.vtx_scratch.len() * size_of::<DrawVert>()) as VkDeviceSize;
        let idx_size = (self.idx_scratch.len() * size_of::<DrawIdx>()) as VkDeviceSize;
        if !self.grow(f, frame, false, vtx_size, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT) || !self.grow(f, frame, true, idx_size, VK_BUFFER_USAGE_INDEX_BUFFER_BIT) {
            return;
        }

        let d = &f.dev;
        let fr = self.frame_resources[frame];
        // SAFETY: host-visible coherent buffers of at least vtx_size / idx_size bytes.
        unsafe {
            let mut mapped: *mut c_void = null_mut();
            if (d.vkMapMemory)(self.device, fr.vtx_memory, 0, vtx_size, 0, &mut mapped) != VK_SUCCESS {
                return;
            }
            core::ptr::copy_nonoverlapping(self.vtx_scratch.as_ptr() as *const u8, mapped as *mut u8, vtx_size as usize);
            (d.vkUnmapMemory)(self.device, fr.vtx_memory);
            if (d.vkMapMemory)(self.device, fr.idx_memory, 0, idx_size, 0, &mut mapped) != VK_SUCCESS {
                return;
            }
            core::ptr::copy_nonoverlapping(self.idx_scratch.as_ptr() as *const u8, mapped as *mut u8, idx_size as usize);
            (d.vkUnmapMemory)(self.device, fr.idx_memory);
        }

        self.setup_state(f, frame, dd, fb_w, fb_h);

        let clip_off = dd.display_pos;
        let clip_scale = dd.framebuffer_scale;
        let cmdbuf = self.command_buffer;
        let mut idx_base = 0u32;
        let mut bound: VkDescriptorSet = VK_NULL_HANDLE;
        for list in &dd.draw_lists {
            let list_indices = list.indices().len();
            for cmd in list.commands() {
                if let Some(cb) = cmd.callback {
                    match cb {
                        // Tint only, or the application's set_blur_handler().
                        DrawCallback::Blur(_) => {
                            if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                                h(list, cmd, req);
                            }
                        }
                        DrawCallback::Sampler(_) => {} // the marker does nothing when called
                        DrawCallback::User(u) => (u.func)(cmd, u.user_data),
                    }
                    self.setup_state(f, frame, dd, fb_w, fb_h); // the callback may have changed any state
                    bound = VK_NULL_HANDLE;
                    continue;
                }
                if cmd.elem_count == 0 {
                    continue;
                }
                if cmd.idx_offset as usize + cmd.elem_count as usize > list_indices {
                    continue; // Rust: a command past its list's indices is skipped (C++ draws it)
                }
                // Clip in framebuffer pixels, clamped: Vulkan rejects negative
                // offsets and scissors outside the framebuffer.
                let x0 = ((cmd.clip_rect.min.x - clip_off.x) * clip_scale.x).clamp(0.0, fb_w as f32);
                let y0 = ((cmd.clip_rect.min.y - clip_off.y) * clip_scale.y).clamp(0.0, fb_h as f32);
                let x1 = ((cmd.clip_rect.max.x - clip_off.x) * clip_scale.x).clamp(0.0, fb_w as f32);
                let y1 = ((cmd.clip_rect.max.y - clip_off.y) * clip_scale.y).clamp(0.0, fb_h as f32);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let scissor = VkRect2D {
                    offset: VkOffset2D { x: x0 as i32, y: y0 as i32 },
                    extent: VkExtent2D { width: (x1 - x0) as u32, height: (y1 - y0) as u32 },
                };
                // SAFETY (block): recording command buffer; the descriptor set is a live texture's.
                unsafe {
                    (d.vkCmdSetScissor)(cmdbuf, 0, 1, &scissor);
                    let tex = cmd.texture_id.0;
                    if tex == 0 || tex > self.textures.len() as u64 || !self.textures[(tex - 1) as usize].in_use {
                        continue; // unknown texture: skip, never bind garbage
                    }
                    let set = self.textures[(tex - 1) as usize].desc_set;
                    if set != bound {
                        (d.vkCmdBindDescriptorSets)(cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, self.pipeline_layout, 0, 1, &set, 0, null());
                        bound = set;
                    }
                    (d.vkCmdDrawIndexed)(cmdbuf, cmd.elem_count, 1, cmd.idx_offset + idx_base, cmd.vtx_offset as i32, 0);
                }
            }
            idx_base += list_indices as u32;
        }
        self.frame_index += 1;
    }
}

impl Renderer for RendererVulkan {
    fn init(&mut self) -> bool {
        debug_assert!(!self.device.is_null(), "Vulkan device must be set before init");
        if self.device.is_null() || self.physical_device.is_null() || self.queue.is_null() || self.render_pass == VK_NULL_HANDLE {
            return false;
        }
        self.image_count = self.image_count.clamp(1, 8);
        if self.fns.is_none() && !self.load_functions() {
            return false;
        }
        self.frame_resources = vec![FrameResources::default(); self.image_count as usize];
        if !self.create_device_objects() {
            self.shutdown();
            return false;
        }
        true
    }

    fn shutdown(&mut self) {
        if self.device.is_null() {
            return;
        }
        let Some(f) = self.fns.take() else { return };
        let d = &f.dev;
        // SAFETY (block): the live device, idle after vkDeviceWaitIdle; our objects.
        unsafe {
            (d.vkDeviceWaitIdle)(self.device);
            let mut textures = core::mem::take(&mut self.textures);
            for tex in textures.iter_mut().filter(|t| t.in_use) {
                self.release_texture(&f, tex);
            }
            self.free_slots.clear();
            for fr in &self.frame_resources {
                if fr.vtx_buffer != VK_NULL_HANDLE {
                    (d.vkDestroyBuffer)(self.device, fr.vtx_buffer, null());
                }
                if fr.vtx_memory != VK_NULL_HANDLE {
                    (d.vkFreeMemory)(self.device, fr.vtx_memory, null());
                }
                if fr.idx_buffer != VK_NULL_HANDLE {
                    (d.vkDestroyBuffer)(self.device, fr.idx_buffer, null());
                }
                if fr.idx_memory != VK_NULL_HANDLE {
                    (d.vkFreeMemory)(self.device, fr.idx_memory, null());
                }
            }
        }
        self.frame_resources.clear();
        self.fns = Some(f);
        self.collect_garbage(true);
        self.destroy_device_objects();
    }

    fn new_frame(&mut self) { self.collect_garbage(false); }

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if self.device.is_null() || width == 0 || height == 0 || width > 16384 || height > 16384
            || pixels.len() < width as usize * height as usize * 4
        // C++: a null pointer; Rust also refuses a short buffer
        {
            return TextureId::NONE;
        }
        if self.free_slots.is_empty() && self.textures.len() >= MAX_TEXTURES as usize {
            return TextureId::NONE;
        }
        let Some(f) = self.fns.take() else { return TextureId::NONE };
        let id = self.create_texture_with(&f, width, height, pixels);
        self.fns = Some(f);
        id
    }

    fn destroy_texture(&mut self, tex_id: TextureId) {
        let raw = tex_id.0;
        if raw == 0 || raw > self.textures.len() as u64 {
            return;
        }
        let tex = &mut self.textures[(raw - 1) as usize];
        if !tex.in_use {
            return;
        }
        // The GPU may still sample it this frame: defer the destruction.
        let g = Garbage { frame: self.frame_index, image: tex.image, view: tex.view, memory: tex.memory, desc_set: tex.desc_set, ..Default::default() };
        *tex = Texture::default();
        self.garbage.push(g);
        self.free_slots.push((raw - 1) as u32);
    }
}

impl RendererVulkan {
    fn create_texture_with(&mut self, f: &Fns, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        let d = &f.dev;
        let dev = self.device;
        let mut tex = Texture::default();
        let img_ci = VkImageCreateInfo {
            sType: VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO,
            imageType: VK_IMAGE_TYPE_2D,
            format: VK_FORMAT_R8G8B8A8_UNORM,
            extent: VkExtent3D { width, height, depth: 1 },
            mipLevels: 1,
            arrayLayers: 1,
            samples: VK_SAMPLE_COUNT_1_BIT,
            tiling: VK_IMAGE_TILING_OPTIMAL,
            usage: VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT,
            sharingMode: VK_SHARING_MODE_EXCLUSIVE,
            initialLayout: VK_IMAGE_LAYOUT_UNDEFINED,
            ..Default::default()
        };
        // SAFETY (block): creation calls on the live device; out pointers are `tex`'s fields.
        let ok = unsafe {
            let mut ok = (d.vkCreateImage)(dev, &img_ci, null(), &mut tex.image) == VK_SUCCESS;
            if ok {
                let mut req = VkMemoryRequirements::default();
                (d.vkGetImageMemoryRequirements)(dev, tex.image, &mut req);
                let alloc = VkMemoryAllocateInfo {
                    sType: VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                    allocationSize: req.size,
                    memoryTypeIndex: self.find_memory_type(f, req.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT),
                    ..Default::default()
                };
                ok = alloc.memoryTypeIndex != 0xFFFF_FFFF
                    && (d.vkAllocateMemory)(dev, &alloc, null(), &mut tex.memory) == VK_SUCCESS
                    && (d.vkBindImageMemory)(dev, tex.image, tex.memory, 0) == VK_SUCCESS;
            }
            if ok {
                let view_ci = VkImageViewCreateInfo {
                    sType: VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO,
                    image: tex.image,
                    viewType: VK_IMAGE_VIEW_TYPE_2D,
                    format: VK_FORMAT_R8G8B8A8_UNORM,
                    subresourceRange: VkImageSubresourceRange { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, levelCount: 1, layerCount: 1, ..Default::default() },
                    ..Default::default()
                };
                ok = (d.vkCreateImageView)(dev, &view_ci, null(), &mut tex.view) == VK_SUCCESS;
            }
            if ok {
                let ds_ai = VkDescriptorSetAllocateInfo {
                    sType: VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
                    descriptorPool: self.desc_pool,
                    descriptorSetCount: 1,
                    pSetLayouts: &self.desc_set_layout,
                    ..Default::default()
                };
                ok = (d.vkAllocateDescriptorSets)(dev, &ds_ai, &mut tex.desc_set) == VK_SUCCESS;
            }
            if ok {
                let desc_img = VkDescriptorImageInfo { sampler: self.sampler, imageView: tex.view, imageLayout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
                let write = VkWriteDescriptorSet {
                    sType: VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,
                    dstSet: tex.desc_set,
                    descriptorCount: 1,
                    descriptorType: VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
                    pImageInfo: &desc_img,
                    ..Default::default()
                };
                (d.vkUpdateDescriptorSets)(dev, 1, &write, 0, null());
                ok = self.upload_image(f, tex.image, width, height, pixels);
            }
            ok
        };
        if !ok {
            self.release_texture(f, &mut tex);
            return TextureId::NONE;
        }

        tex.in_use = true;
        let slot = if let Some(s) = self.free_slots.pop() {
            self.textures[s as usize] = tex;
            s
        } else {
            self.textures.push(tex);
            (self.textures.len() - 1) as u32
        };
        TextureId(u64::from(slot) + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spirv_modules_are_whole() {
        assert_eq!(VS_SPV[0], 0x0723_0203); // SPIR-V magic
        assert_eq!(FS_SPV[0], 0x0723_0203);
        assert_eq!(*VS_SPV.last().unwrap(), 0x0001_0038); // OpFunctionEnd
        assert_eq!(*FS_SPV.last().unwrap(), 0x0001_0038);
        assert_eq!(VS_SPV.len(), 324);
        assert_eq!(FS_SPV.len(), 193);
    }

    #[test]
    fn without_a_device_nothing_is_created() {
        let mut r = RendererVulkan::new();
        assert_eq!(r.create_texture(4, 4, &[0; 64]), TextureId::NONE);
        r.destroy_texture(TextureId(1));
        r.new_frame();
        r.render_draw_data(&DrawData::default());
        r.shutdown();
        assert_eq!(r.texture_count(), 0);
        r.device = 0x10 as VkDevice; // set, but the rest missing: refused before any call
        assert!(!r.init());
    }
}
