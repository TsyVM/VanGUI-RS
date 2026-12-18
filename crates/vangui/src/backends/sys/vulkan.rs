//! Vulkan declarations (vulkan_core.h): the handles, enums, structures and
//! entry points the Vulkan renderer and its tests use. The Vulkan loader
//! (vulkan-1.dll / libvulkan.so.1 / libvulkan.1.dylib) is opened at run time,
//! so a machine without Vulkan makes `init()` fail instead of the build; the
//! entry points are resolved through `vkGetInstanceProcAddr` /
//! `vkGetDeviceProcAddr` into `proc_table!` structs.
//!
//! Every structure follows vulkan_core.h field for field. The Vulkan SDK is
//! not on the build machine, so `tools/check_ffi_layout.py` cannot compile
//! them; the tests at the end pin each size and field offset to the values the
//! C layout rules give on 64-bit targets (worked out by hand from the header).

use core::ffi::{c_char, c_void};

use super::{proc_table, Library};

pub type VkFlags = u32;
pub type VkBool32 = u32;
pub type VkDeviceSize = u64;
pub type VkResult = i32;

// Dispatchable handles are pointers; non-dispatchable ones are 64-bit values.
pub type VkInstance = *mut c_void;
pub type VkPhysicalDevice = *mut c_void;
pub type VkDevice = *mut c_void;
pub type VkQueue = *mut c_void;
pub type VkCommandBuffer = *mut c_void;
pub type VkBuffer = u64;
pub type VkDeviceMemory = u64;
pub type VkImage = u64;
pub type VkImageView = u64;
pub type VkDescriptorSet = u64;
pub type VkShaderModule = u64;
pub type VkPipelineLayout = u64;
pub type VkPipeline = u64;
pub type VkPipelineCache = u64;
pub type VkDescriptorSetLayout = u64;
pub type VkDescriptorPool = u64;
pub type VkSampler = u64;
pub type VkCommandPool = u64;
pub type VkRenderPass = u64;
pub type VkFramebuffer = u64;
pub type VkFence = u64;
pub type VkSemaphore = u64;
pub type VkDebugUtilsMessengerEXT = u64;

pub const VK_NULL_HANDLE: u64 = 0;
pub const VK_SUCCESS: VkResult = 0;
pub const VK_TRUE: VkBool32 = 1;
pub const VK_FALSE: VkBool32 = 0;
pub const VK_QUEUE_FAMILY_IGNORED: u32 = !0;
pub const VK_WHOLE_SIZE: u64 = !0;
/// `VK_MAKE_API_VERSION(0, 1, 0, 0)`.
pub const VK_API_VERSION_1_0: u32 = 1 << 22;
pub const VK_MAX_PHYSICAL_DEVICE_NAME_SIZE: usize = 256;
pub const VK_MAX_EXTENSION_NAME_SIZE: usize = 256;
pub const VK_MAX_DESCRIPTION_SIZE: usize = 256;
pub const VK_MAX_MEMORY_TYPES: usize = 32;
pub const VK_MAX_MEMORY_HEAPS: usize = 16;
pub const VK_UUID_SIZE: usize = 16;
pub const VK_EXT_DEBUG_UTILS_EXTENSION_NAME: &str = "VK_EXT_debug_utils";

// VkStructureType
pub const VK_STRUCTURE_TYPE_APPLICATION_INFO: u32 = 0;
pub const VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO: u32 = 1;
pub const VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
pub const VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO: u32 = 3;
pub const VK_STRUCTURE_TYPE_SUBMIT_INFO: u32 = 4;
pub const VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO: u32 = 5;
pub const VK_STRUCTURE_TYPE_FENCE_CREATE_INFO: u32 = 8;
pub const VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO: u32 = 12;
pub const VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: u32 = 14;
pub const VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO: u32 = 15;
pub const VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO: u32 = 16;
pub const VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO: u32 = 18;
pub const VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO: u32 = 19;
pub const VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO: u32 = 20;
pub const VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO: u32 = 22;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO: u32 = 23;
pub const VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO: u32 = 24;
pub const VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO: u32 = 25;
pub const VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO: u32 = 26;
pub const VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO: u32 = 27;
pub const VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO: u32 = 28;
pub const VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO: u32 = 30;
pub const VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO: u32 = 31;
pub const VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: u32 = 32;
pub const VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO: u32 = 33;
pub const VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO: u32 = 34;
pub const VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET: u32 = 35;
pub const VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO: u32 = 37;
pub const VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO: u32 = 38;
pub const VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO: u32 = 39;
pub const VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
pub const VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
pub const VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO: u32 = 43;
pub const VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER: u32 = 45;
pub const VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CALLBACK_DATA_EXT: u32 = 1_000_128_003;
pub const VK_STRUCTURE_TYPE_DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT: u32 = 1_000_128_004;

// VkFormat
pub const VK_FORMAT_UNDEFINED: u32 = 0;
pub const VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
pub const VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
pub const VK_FORMAT_R32G32_SFLOAT: u32 = 103;

pub const VK_IMAGE_TYPE_2D: u32 = 1;
pub const VK_IMAGE_TILING_OPTIMAL: u32 = 0;
pub const VK_IMAGE_VIEW_TYPE_2D: u32 = 1;
pub const VK_SAMPLE_COUNT_1_BIT: u32 = 1;
pub const VK_SHARING_MODE_EXCLUSIVE: u32 = 0;
pub const VK_COMPONENT_SWIZZLE_IDENTITY: u32 = 0;

pub const VK_IMAGE_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
pub const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
pub const VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 0x4;
pub const VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT: u32 = 0x10;

pub const VK_IMAGE_LAYOUT_UNDEFINED: u32 = 0;
pub const VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
pub const VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL: u32 = 2;
pub const VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL: u32 = 5;
pub const VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL: u32 = 6;
pub const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: u32 = 7;

pub const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 0x1;

pub const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 0x1;
pub const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x2;
pub const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x4;

pub const VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 0x1;
pub const VK_BUFFER_USAGE_TRANSFER_DST_BIT: u32 = 0x2;
pub const VK_BUFFER_USAGE_INDEX_BUFFER_BIT: u32 = 0x40;
pub const VK_BUFFER_USAGE_VERTEX_BUFFER_BIT: u32 = 0x80;

pub const VK_FILTER_NEAREST: u32 = 0;
pub const VK_FILTER_LINEAR: u32 = 1;
pub const VK_SAMPLER_MIPMAP_MODE_LINEAR: u32 = 1;
pub const VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE: u32 = 2;

pub const VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER: u32 = 1;
pub const VK_DESCRIPTOR_POOL_CREATE_FREE_DESCRIPTOR_SET_BIT: u32 = 0x1;
pub const VK_SHADER_STAGE_VERTEX_BIT: u32 = 0x1;
pub const VK_SHADER_STAGE_FRAGMENT_BIT: u32 = 0x10;

pub const VK_COMMAND_POOL_CREATE_TRANSIENT_BIT: u32 = 0x1;
pub const VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT: u32 = 0x2;
pub const VK_COMMAND_BUFFER_LEVEL_PRIMARY: u32 = 0;
pub const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 0x1;

pub const VK_VERTEX_INPUT_RATE_VERTEX: u32 = 0;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST: u32 = 3;
pub const VK_POLYGON_MODE_FILL: u32 = 0;
pub const VK_CULL_MODE_NONE: u32 = 0;
pub const VK_FRONT_FACE_COUNTER_CLOCKWISE: u32 = 0;
pub const VK_BLEND_FACTOR_ONE: u32 = 1;
pub const VK_BLEND_FACTOR_SRC_ALPHA: u32 = 6;
pub const VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA: u32 = 7;
pub const VK_BLEND_OP_ADD: u32 = 0;
pub const VK_COLOR_COMPONENT_R_BIT: u32 = 0x1;
pub const VK_COLOR_COMPONENT_G_BIT: u32 = 0x2;
pub const VK_COLOR_COMPONENT_B_BIT: u32 = 0x4;
pub const VK_COLOR_COMPONENT_A_BIT: u32 = 0x8;
pub const VK_DYNAMIC_STATE_VIEWPORT: u32 = 0;
pub const VK_DYNAMIC_STATE_SCISSOR: u32 = 1;
pub const VK_PIPELINE_BIND_POINT_GRAPHICS: u32 = 0;
pub const VK_INDEX_TYPE_UINT16: u32 = 0;
pub const VK_INDEX_TYPE_UINT32: u32 = 1;

pub const VK_ACCESS_SHADER_READ_BIT: u32 = 0x20;
pub const VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT: u32 = 0x100;
pub const VK_ACCESS_TRANSFER_READ_BIT: u32 = 0x800;
pub const VK_ACCESS_TRANSFER_WRITE_BIT: u32 = 0x1000;
pub const VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT: u32 = 0x1;
pub const VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT: u32 = 0x80;
pub const VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT: u32 = 0x400;
pub const VK_PIPELINE_STAGE_TRANSFER_BIT: u32 = 0x1000;

pub const VK_QUEUE_GRAPHICS_BIT: u32 = 0x1;
pub const VK_ATTACHMENT_LOAD_OP_LOAD: u32 = 0;
pub const VK_ATTACHMENT_LOAD_OP_CLEAR: u32 = 1;
pub const VK_ATTACHMENT_LOAD_OP_DONT_CARE: u32 = 2;
pub const VK_ATTACHMENT_STORE_OP_STORE: u32 = 0;
pub const VK_ATTACHMENT_STORE_OP_DONT_CARE: u32 = 1;
pub const VK_SUBPASS_CONTENTS_INLINE: u32 = 0;

pub const VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT: u32 = 0x100;
pub const VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT: u32 = 0x1000;
pub const VK_DEBUG_UTILS_MESSAGE_TYPE_GENERAL_BIT_EXT: u32 = 0x1;
pub const VK_DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT: u32 = 0x2;

/// All-zero bytes are a valid value of every field (null pointers, zero
/// numbers, VK_NULL_HANDLE), as `Vk...{}` in C.
macro_rules! zeroed_default {
    ($($t:ty),* $(,)?) => {$(
        impl Default for $t {
            // SAFETY: plain C data; all-zero bytes are a valid value of every field.
            fn default() -> Self { unsafe { core::mem::zeroed() } }
        }
    )*};
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VkExtent2D {
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VkExtent3D {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VkOffset2D {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VkOffset3D {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VkRect2D {
    pub offset: VkOffset2D,
    pub extent: VkExtent2D,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkViewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub minDepth: f32,
    pub maxDepth: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkApplicationInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub pApplicationName: *const c_char,
    pub applicationVersion: u32,
    pub pEngineName: *const c_char,
    pub engineVersion: u32,
    pub apiVersion: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkInstanceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub pApplicationInfo: *const VkApplicationInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerProperties {
    pub layerName: [c_char; VK_MAX_EXTENSION_NAME_SIZE],
    pub specVersion: u32,
    pub implementationVersion: u32,
    pub description: [c_char; VK_MAX_DESCRIPTION_SIZE],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkQueueFamilyProperties {
    pub queueFlags: VkFlags,
    pub queueCount: u32,
    pub timestampValidBits: u32,
    pub minImageTransferGranularity: VkExtent3D,
}

/// `VkPhysicalDeviceProperties`. Only the fields before `limits` are named;
/// `_limits_and_sparse` is at least as large as the C structure's remainder
/// (VkPhysicalDeviceLimits, 504 bytes, then VkPhysicalDeviceSparseProperties,
/// 20) so the driver's write stays inside this structure.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProperties {
    pub apiVersion: u32,
    pub driverVersion: u32,
    pub vendorID: u32,
    pub deviceID: u32,
    pub deviceType: u32,
    pub deviceName: [c_char; VK_MAX_PHYSICAL_DEVICE_NAME_SIZE],
    pub pipelineCacheUUID: [u8; VK_UUID_SIZE],
    pub _limits_and_sparse: [u64; 72],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkMemoryType {
    pub propertyFlags: VkFlags,
    pub heapIndex: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkMemoryHeap {
    pub size: VkDeviceSize,
    pub flags: VkFlags,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPhysicalDeviceMemoryProperties {
    pub memoryTypeCount: u32,
    pub memoryTypes: [VkMemoryType; VK_MAX_MEMORY_TYPES],
    pub memoryHeapCount: u32,
    pub memoryHeaps: [VkMemoryHeap; VK_MAX_MEMORY_HEAPS],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDeviceQueueCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub queueFamilyIndex: u32,
    pub queueCount: u32,
    pub pQueuePriorities: *const f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDeviceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub queueCreateInfoCount: u32,
    pub pQueueCreateInfos: *const VkDeviceQueueCreateInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
    pub pEnabledFeatures: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkMemoryRequirements {
    pub size: VkDeviceSize,
    pub alignment: VkDeviceSize,
    pub memoryTypeBits: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkMemoryAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub allocationSize: VkDeviceSize,
    pub memoryTypeIndex: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkBufferCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub size: VkDeviceSize,
    pub usage: VkFlags,
    pub sharingMode: u32,
    pub queueFamilyIndexCount: u32,
    pub pQueueFamilyIndices: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkImageCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub imageType: u32,
    pub format: u32,
    pub extent: VkExtent3D,
    pub mipLevels: u32,
    pub arrayLayers: u32,
    pub samples: u32,
    pub tiling: u32,
    pub usage: VkFlags,
    pub sharingMode: u32,
    pub queueFamilyIndexCount: u32,
    pub pQueueFamilyIndices: *const u32,
    pub initialLayout: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkImageSubresourceRange {
    pub aspectMask: VkFlags,
    pub baseMipLevel: u32,
    pub levelCount: u32,
    pub baseArrayLayer: u32,
    pub layerCount: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkImageSubresourceLayers {
    pub aspectMask: VkFlags,
    pub mipLevel: u32,
    pub baseArrayLayer: u32,
    pub layerCount: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkComponentMapping {
    pub r: u32,
    pub g: u32,
    pub b: u32,
    pub a: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkImageViewCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub image: VkImage,
    pub viewType: u32,
    pub format: u32,
    pub components: VkComponentMapping,
    pub subresourceRange: VkImageSubresourceRange,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkSamplerCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub magFilter: u32,
    pub minFilter: u32,
    pub mipmapMode: u32,
    pub addressModeU: u32,
    pub addressModeV: u32,
    pub addressModeW: u32,
    pub mipLodBias: f32,
    pub anisotropyEnable: VkBool32,
    pub maxAnisotropy: f32,
    pub compareEnable: VkBool32,
    pub compareOp: u32,
    pub minLod: f32,
    pub maxLod: f32,
    pub borderColor: u32,
    pub unnormalizedCoordinates: VkBool32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDescriptorSetLayoutBinding {
    pub binding: u32,
    pub descriptorType: u32,
    pub descriptorCount: u32,
    pub stageFlags: VkFlags,
    pub pImmutableSamplers: *const VkSampler,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDescriptorSetLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub bindingCount: u32,
    pub pBindings: *const VkDescriptorSetLayoutBinding,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkDescriptorPoolSize {
    pub type_: u32,
    pub descriptorCount: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDescriptorPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub maxSets: u32,
    pub poolSizeCount: u32,
    pub pPoolSizes: *const VkDescriptorPoolSize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkCommandPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub queueFamilyIndex: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkPushConstantRange {
    pub stageFlags: VkFlags,
    pub offset: u32,
    pub size: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub setLayoutCount: u32,
    pub pSetLayouts: *const VkDescriptorSetLayout,
    pub pushConstantRangeCount: u32,
    pub pPushConstantRanges: *const VkPushConstantRange,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkShaderModuleCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub codeSize: usize,
    pub pCode: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineShaderStageCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub stage: u32,
    pub module: VkShaderModule,
    pub pName: *const c_char,
    pub pSpecializationInfo: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkVertexInputBindingDescription {
    pub binding: u32,
    pub stride: u32,
    pub inputRate: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkVertexInputAttributeDescription {
    pub location: u32,
    pub binding: u32,
    pub format: u32,
    pub offset: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineVertexInputStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub vertexBindingDescriptionCount: u32,
    pub pVertexBindingDescriptions: *const VkVertexInputBindingDescription,
    pub vertexAttributeDescriptionCount: u32,
    pub pVertexAttributeDescriptions: *const VkVertexInputAttributeDescription,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineInputAssemblyStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub topology: u32,
    pub primitiveRestartEnable: VkBool32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineViewportStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub viewportCount: u32,
    pub pViewports: *const VkViewport,
    pub scissorCount: u32,
    pub pScissors: *const VkRect2D,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineRasterizationStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub depthClampEnable: VkBool32,
    pub rasterizerDiscardEnable: VkBool32,
    pub polygonMode: u32,
    pub cullMode: VkFlags,
    pub frontFace: u32,
    pub depthBiasEnable: VkBool32,
    pub depthBiasConstantFactor: f32,
    pub depthBiasClamp: f32,
    pub depthBiasSlopeFactor: f32,
    pub lineWidth: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineMultisampleStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub rasterizationSamples: u32,
    pub sampleShadingEnable: VkBool32,
    pub minSampleShading: f32,
    pub pSampleMask: *const u32,
    pub alphaToCoverageEnable: VkBool32,
    pub alphaToOneEnable: VkBool32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkPipelineColorBlendAttachmentState {
    pub blendEnable: VkBool32,
    pub srcColorBlendFactor: u32,
    pub dstColorBlendFactor: u32,
    pub colorBlendOp: u32,
    pub srcAlphaBlendFactor: u32,
    pub dstAlphaBlendFactor: u32,
    pub alphaBlendOp: u32,
    pub colorWriteMask: VkFlags,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineColorBlendStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub logicOpEnable: VkBool32,
    pub logicOp: u32,
    pub attachmentCount: u32,
    pub pAttachments: *const VkPipelineColorBlendAttachmentState,
    pub blendConstants: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkStencilOpState {
    pub failOp: u32,
    pub passOp: u32,
    pub depthFailOp: u32,
    pub compareOp: u32,
    pub compareMask: u32,
    pub writeMask: u32,
    pub reference: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineDepthStencilStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub depthTestEnable: VkBool32,
    pub depthWriteEnable: VkBool32,
    pub depthCompareOp: u32,
    pub depthBoundsTestEnable: VkBool32,
    pub stencilTestEnable: VkBool32,
    pub front: VkStencilOpState,
    pub back: VkStencilOpState,
    pub minDepthBounds: f32,
    pub maxDepthBounds: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkPipelineDynamicStateCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub dynamicStateCount: u32,
    pub pDynamicStates: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkGraphicsPipelineCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub stageCount: u32,
    pub pStages: *const VkPipelineShaderStageCreateInfo,
    pub pVertexInputState: *const VkPipelineVertexInputStateCreateInfo,
    pub pInputAssemblyState: *const VkPipelineInputAssemblyStateCreateInfo,
    pub pTessellationState: *const c_void,
    pub pViewportState: *const VkPipelineViewportStateCreateInfo,
    pub pRasterizationState: *const VkPipelineRasterizationStateCreateInfo,
    pub pMultisampleState: *const VkPipelineMultisampleStateCreateInfo,
    pub pDepthStencilState: *const VkPipelineDepthStencilStateCreateInfo,
    pub pColorBlendState: *const VkPipelineColorBlendStateCreateInfo,
    pub pDynamicState: *const VkPipelineDynamicStateCreateInfo,
    pub layout: VkPipelineLayout,
    pub renderPass: VkRenderPass,
    pub subpass: u32,
    pub basePipelineHandle: VkPipeline,
    pub basePipelineIndex: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkDescriptorSetAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub descriptorPool: VkDescriptorPool,
    pub descriptorSetCount: u32,
    pub pSetLayouts: *const VkDescriptorSetLayout,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkDescriptorImageInfo {
    pub sampler: VkSampler,
    pub imageView: VkImageView,
    pub imageLayout: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkWriteDescriptorSet {
    pub sType: u32,
    pub pNext: *const c_void,
    pub dstSet: VkDescriptorSet,
    pub dstBinding: u32,
    pub dstArrayElement: u32,
    pub descriptorCount: u32,
    pub descriptorType: u32,
    pub pImageInfo: *const VkDescriptorImageInfo,
    pub pBufferInfo: *const c_void,
    pub pTexelBufferView: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkCommandBufferAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub commandPool: VkCommandPool,
    pub level: u32,
    pub commandBufferCount: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkCommandBufferBeginInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub pInheritanceInfo: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkImageMemoryBarrier {
    pub sType: u32,
    pub pNext: *const c_void,
    pub srcAccessMask: VkFlags,
    pub dstAccessMask: VkFlags,
    pub oldLayout: u32,
    pub newLayout: u32,
    pub srcQueueFamilyIndex: u32,
    pub dstQueueFamilyIndex: u32,
    pub image: VkImage,
    pub subresourceRange: VkImageSubresourceRange,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkBufferImageCopy {
    pub bufferOffset: VkDeviceSize,
    pub bufferRowLength: u32,
    pub bufferImageHeight: u32,
    pub imageSubresource: VkImageSubresourceLayers,
    pub imageOffset: VkOffset3D,
    pub imageExtent: VkExtent3D,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkSubmitInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub waitSemaphoreCount: u32,
    pub pWaitSemaphores: *const VkSemaphore,
    pub pWaitDstStageMask: *const VkFlags,
    pub commandBufferCount: u32,
    pub pCommandBuffers: *const VkCommandBuffer,
    pub signalSemaphoreCount: u32,
    pub pSignalSemaphores: *const VkSemaphore,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkAttachmentDescription {
    pub flags: VkFlags,
    pub format: u32,
    pub samples: u32,
    pub loadOp: u32,
    pub storeOp: u32,
    pub stencilLoadOp: u32,
    pub stencilStoreOp: u32,
    pub initialLayout: u32,
    pub finalLayout: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkAttachmentReference {
    pub attachment: u32,
    pub layout: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkSubpassDescription {
    pub flags: VkFlags,
    pub pipelineBindPoint: u32,
    pub inputAttachmentCount: u32,
    pub pInputAttachments: *const VkAttachmentReference,
    pub colorAttachmentCount: u32,
    pub pColorAttachments: *const VkAttachmentReference,
    pub pResolveAttachments: *const VkAttachmentReference,
    pub pDepthStencilAttachment: *const VkAttachmentReference,
    pub preserveAttachmentCount: u32,
    pub pPreserveAttachments: *const u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkRenderPassCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub attachmentCount: u32,
    pub pAttachments: *const VkAttachmentDescription,
    pub subpassCount: u32,
    pub pSubpasses: *const VkSubpassDescription,
    pub dependencyCount: u32,
    pub pDependencies: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkFramebufferCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub renderPass: VkRenderPass,
    pub attachmentCount: u32,
    pub pAttachments: *const VkImageView,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}

/// `VkClearValue`; the union is read as its colour member (`float32[4]`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct VkClearValue {
    pub color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkRenderPassBeginInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub renderPass: VkRenderPass,
    pub framebuffer: VkFramebuffer,
    pub renderArea: VkRect2D,
    pub clearValueCount: u32,
    pub pClearValues: *const VkClearValue,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VkFenceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
}

/// `PFN_vkDebugUtilsMessengerCallbackEXT`.
pub type PFN_vkDebugUtilsMessengerCallbackEXT =
    Option<unsafe extern "system" fn(u32, u32, *const VkDebugUtilsMessengerCallbackDataEXT, *mut c_void) -> VkBool32>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDebugUtilsMessengerCreateInfoEXT {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub messageSeverity: VkFlags,
    pub messageType: VkFlags,
    pub pfnUserCallback: PFN_vkDebugUtilsMessengerCallbackEXT,
    pub pUserData: *mut c_void,
}

/// `VkDebugUtilsMessengerCallbackDataEXT`, up to `pMessage` (only ever read
/// through the pointer the layer passes; the later fields are not declared).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDebugUtilsMessengerCallbackDataEXT {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: VkFlags,
    pub pMessageIdName: *const c_char,
    pub messageIdNumber: i32,
    pub pMessage: *const c_char,
}

zeroed_default!(
    VkApplicationInfo,
    VkInstanceCreateInfo,
    VkLayerProperties,
    VkPhysicalDeviceProperties,
    VkPhysicalDeviceMemoryProperties,
    VkDeviceQueueCreateInfo,
    VkDeviceCreateInfo,
    VkMemoryAllocateInfo,
    VkBufferCreateInfo,
    VkImageCreateInfo,
    VkImageViewCreateInfo,
    VkSamplerCreateInfo,
    VkDescriptorSetLayoutBinding,
    VkDescriptorSetLayoutCreateInfo,
    VkDescriptorPoolCreateInfo,
    VkCommandPoolCreateInfo,
    VkPipelineLayoutCreateInfo,
    VkShaderModuleCreateInfo,
    VkPipelineShaderStageCreateInfo,
    VkPipelineVertexInputStateCreateInfo,
    VkPipelineInputAssemblyStateCreateInfo,
    VkPipelineViewportStateCreateInfo,
    VkPipelineRasterizationStateCreateInfo,
    VkPipelineMultisampleStateCreateInfo,
    VkPipelineColorBlendStateCreateInfo,
    VkPipelineDepthStencilStateCreateInfo,
    VkPipelineDynamicStateCreateInfo,
    VkGraphicsPipelineCreateInfo,
    VkDescriptorSetAllocateInfo,
    VkWriteDescriptorSet,
    VkCommandBufferAllocateInfo,
    VkCommandBufferBeginInfo,
    VkImageMemoryBarrier,
    VkSubmitInfo,
    VkSubpassDescription,
    VkRenderPassCreateInfo,
    VkFramebufferCreateInfo,
    VkRenderPassBeginInfo,
    VkFenceCreateInfo,
    VkDebugUtilsMessengerCreateInfoEXT,
);

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// `PFN_vkGetInstanceProcAddr` (the result is `PFN_vkVoidFunction`).
pub type PFN_vkGetInstanceProcAddr = unsafe extern "system" fn(VkInstance, *const c_char) -> *const c_void;
/// `PFN_vkGetDeviceProcAddr`.
pub type PFN_vkGetDeviceProcAddr = unsafe extern "system" fn(VkDevice, *const c_char) -> *const c_void;

type A = *const c_void; // `const VkAllocationCallbacks*` (always null here)

proc_table! {
    /// Global entry points (`vkGetInstanceProcAddr(NULL, ..)`).
    pub struct VkGlobalFns {
        vkCreateInstance: fn(*const VkInstanceCreateInfo, A, *mut VkInstance) -> VkResult,
        vkEnumerateInstanceLayerProperties: fn(*mut u32, *mut VkLayerProperties) -> VkResult,
    }
}

proc_table! {
    /// Instance entry points.
    pub struct VkInstanceFns {
        vkDestroyInstance: fn(VkInstance, A),
        vkEnumeratePhysicalDevices: fn(VkInstance, *mut u32, *mut VkPhysicalDevice) -> VkResult,
        vkGetPhysicalDeviceQueueFamilyProperties: fn(VkPhysicalDevice, *mut u32, *mut VkQueueFamilyProperties),
        vkGetPhysicalDeviceProperties: fn(VkPhysicalDevice, *mut VkPhysicalDeviceProperties),
        vkGetPhysicalDeviceMemoryProperties: fn(VkPhysicalDevice, *mut VkPhysicalDeviceMemoryProperties),
        vkCreateDevice: fn(VkPhysicalDevice, *const VkDeviceCreateInfo, A, *mut VkDevice) -> VkResult,
        vkGetDeviceProcAddr: fn(VkDevice, *const c_char) -> *const c_void,
    }
}

proc_table! {
    /// Device entry points (resolved through `vkGetDeviceProcAddr`).
    pub struct VkDeviceFns {
        vkDestroyDevice: fn(VkDevice, A),
        vkGetDeviceQueue: fn(VkDevice, u32, u32, *mut VkQueue),
        vkDeviceWaitIdle: fn(VkDevice) -> VkResult,
        vkQueueSubmit: fn(VkQueue, u32, *const VkSubmitInfo, VkFence) -> VkResult,
        vkQueueWaitIdle: fn(VkQueue) -> VkResult,
        vkCreateBuffer: fn(VkDevice, *const VkBufferCreateInfo, A, *mut VkBuffer) -> VkResult,
        vkDestroyBuffer: fn(VkDevice, VkBuffer, A),
        vkGetBufferMemoryRequirements: fn(VkDevice, VkBuffer, *mut VkMemoryRequirements),
        vkBindBufferMemory: fn(VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize) -> VkResult,
        vkAllocateMemory: fn(VkDevice, *const VkMemoryAllocateInfo, A, *mut VkDeviceMemory) -> VkResult,
        vkFreeMemory: fn(VkDevice, VkDeviceMemory, A),
        vkMapMemory: fn(VkDevice, VkDeviceMemory, VkDeviceSize, VkDeviceSize, VkFlags, *mut *mut c_void) -> VkResult,
        vkUnmapMemory: fn(VkDevice, VkDeviceMemory),
        vkCreateImage: fn(VkDevice, *const VkImageCreateInfo, A, *mut VkImage) -> VkResult,
        vkDestroyImage: fn(VkDevice, VkImage, A),
        vkGetImageMemoryRequirements: fn(VkDevice, VkImage, *mut VkMemoryRequirements),
        vkBindImageMemory: fn(VkDevice, VkImage, VkDeviceMemory, VkDeviceSize) -> VkResult,
        vkCreateImageView: fn(VkDevice, *const VkImageViewCreateInfo, A, *mut VkImageView) -> VkResult,
        vkDestroyImageView: fn(VkDevice, VkImageView, A),
        vkCreateSampler: fn(VkDevice, *const VkSamplerCreateInfo, A, *mut VkSampler) -> VkResult,
        vkDestroySampler: fn(VkDevice, VkSampler, A),
        vkCreateDescriptorSetLayout: fn(VkDevice, *const VkDescriptorSetLayoutCreateInfo, A, *mut VkDescriptorSetLayout) -> VkResult,
        vkDestroyDescriptorSetLayout: fn(VkDevice, VkDescriptorSetLayout, A),
        vkCreateDescriptorPool: fn(VkDevice, *const VkDescriptorPoolCreateInfo, A, *mut VkDescriptorPool) -> VkResult,
        vkDestroyDescriptorPool: fn(VkDevice, VkDescriptorPool, A),
        vkAllocateDescriptorSets: fn(VkDevice, *const VkDescriptorSetAllocateInfo, *mut VkDescriptorSet) -> VkResult,
        vkFreeDescriptorSets: fn(VkDevice, VkDescriptorPool, u32, *const VkDescriptorSet) -> VkResult,
        vkUpdateDescriptorSets: fn(VkDevice, u32, *const VkWriteDescriptorSet, u32, *const c_void),
        vkCreatePipelineLayout: fn(VkDevice, *const VkPipelineLayoutCreateInfo, A, *mut VkPipelineLayout) -> VkResult,
        vkDestroyPipelineLayout: fn(VkDevice, VkPipelineLayout, A),
        vkCreateShaderModule: fn(VkDevice, *const VkShaderModuleCreateInfo, A, *mut VkShaderModule) -> VkResult,
        vkDestroyShaderModule: fn(VkDevice, VkShaderModule, A),
        vkCreateGraphicsPipelines: fn(VkDevice, VkPipelineCache, u32, *const VkGraphicsPipelineCreateInfo, A, *mut VkPipeline) -> VkResult,
        vkDestroyPipeline: fn(VkDevice, VkPipeline, A),
        vkCreateRenderPass: fn(VkDevice, *const VkRenderPassCreateInfo, A, *mut VkRenderPass) -> VkResult,
        vkDestroyRenderPass: fn(VkDevice, VkRenderPass, A),
        vkCreateFramebuffer: fn(VkDevice, *const VkFramebufferCreateInfo, A, *mut VkFramebuffer) -> VkResult,
        vkDestroyFramebuffer: fn(VkDevice, VkFramebuffer, A),
        vkCreateCommandPool: fn(VkDevice, *const VkCommandPoolCreateInfo, A, *mut VkCommandPool) -> VkResult,
        vkDestroyCommandPool: fn(VkDevice, VkCommandPool, A),
        vkAllocateCommandBuffers: fn(VkDevice, *const VkCommandBufferAllocateInfo, *mut VkCommandBuffer) -> VkResult,
        vkFreeCommandBuffers: fn(VkDevice, VkCommandPool, u32, *const VkCommandBuffer),
        vkResetCommandBuffer: fn(VkCommandBuffer, VkFlags) -> VkResult,
        vkBeginCommandBuffer: fn(VkCommandBuffer, *const VkCommandBufferBeginInfo) -> VkResult,
        vkEndCommandBuffer: fn(VkCommandBuffer) -> VkResult,
        vkCreateFence: fn(VkDevice, *const VkFenceCreateInfo, A, *mut VkFence) -> VkResult,
        vkDestroyFence: fn(VkDevice, VkFence, A),
        vkResetFences: fn(VkDevice, u32, *const VkFence) -> VkResult,
        vkWaitForFences: fn(VkDevice, u32, *const VkFence, VkBool32, u64) -> VkResult,
        vkCmdPipelineBarrier: fn(VkCommandBuffer, VkFlags, VkFlags, VkFlags, u32, *const c_void, u32, *const c_void, u32,
                                 *const VkImageMemoryBarrier),
        vkCmdCopyBufferToImage: fn(VkCommandBuffer, VkBuffer, VkImage, u32, u32, *const VkBufferImageCopy),
        vkCmdCopyImageToBuffer: fn(VkCommandBuffer, VkImage, u32, VkBuffer, u32, *const VkBufferImageCopy),
        vkCmdBeginRenderPass: fn(VkCommandBuffer, *const VkRenderPassBeginInfo, u32),
        vkCmdEndRenderPass: fn(VkCommandBuffer),
        vkCmdBindPipeline: fn(VkCommandBuffer, u32, VkPipeline),
        vkCmdBindVertexBuffers: fn(VkCommandBuffer, u32, u32, *const VkBuffer, *const VkDeviceSize),
        vkCmdBindIndexBuffer: fn(VkCommandBuffer, VkBuffer, VkDeviceSize, u32),
        vkCmdSetViewport: fn(VkCommandBuffer, u32, u32, *const VkViewport),
        vkCmdSetScissor: fn(VkCommandBuffer, u32, u32, *const VkRect2D),
        vkCmdPushConstants: fn(VkCommandBuffer, VkPipelineLayout, VkFlags, u32, u32, *const c_void),
        vkCmdBindDescriptorSets: fn(VkCommandBuffer, u32, VkPipelineLayout, u32, u32, *const VkDescriptorSet, u32, *const u32),
        vkCmdDrawIndexed: fn(VkCommandBuffer, u32, u32, u32, i32, u32),
    }
}

/// The Vulkan loader: the library (when this process opened it) and its
/// `vkGetInstanceProcAddr`.
pub struct VulkanLoader {
    _lib: Option<Library>,
    pub get_instance_proc_addr: PFN_vkGetInstanceProcAddr,
}

impl VulkanLoader {
    /// Opens the system's Vulkan loader; None when Vulkan is not installed.
    pub fn open() -> Option<VulkanLoader> {
        let names: &[&str] = if cfg!(windows) {
            &["vulkan-1.dll"]
        } else if cfg!(target_os = "macos") {
            &["libvulkan.1.dylib", "libvulkan.dylib", "libMoltenVK.dylib"]
        } else {
            &["libvulkan.so.1", "libvulkan.so"]
        };
        let lib = Library::open_any(names)?;
        // SAFETY: vkGetInstanceProcAddr has this signature.
        let gipa = unsafe { lib.get::<PFN_vkGetInstanceProcAddr>("vkGetInstanceProcAddr")? };
        Some(VulkanLoader { _lib: Some(lib), get_instance_proc_addr: gipa })
    }

    /// The application's own `vkGetInstanceProcAddr` (a loader it linked or opened).
    pub fn from_proc_addr(get_instance_proc_addr: PFN_vkGetInstanceProcAddr) -> VulkanLoader {
        VulkanLoader { _lib: None, get_instance_proc_addr }
    }

    /// `vkGetInstanceProcAddr(instance, name)` (null instance: global functions).
    ///
    /// # Safety
    /// `instance` is null or a live instance created through this loader.
    pub unsafe fn proc(&self, instance: VkInstance, name: &str) -> *const c_void {
        let Ok(c) = std::ffi::CString::new(name) else { return core::ptr::null() };
        // SAFETY: valid NUL-terminated name; the caller vouches for the instance.
        unsafe { (self.get_instance_proc_addr)(instance, c.as_ptr()) }
    }

    /// The global entry points (`vkCreateInstance`, enumeration).
    pub fn global_fns(&self) -> Result<VkGlobalFns, i32> {
        // SAFETY: a null instance asks for the global functions.
        VkGlobalFns::load(&mut |n| unsafe { self.proc(core::ptr::null_mut(), n) })
    }

    /// The instance-level entry points of `instance`.
    ///
    /// # Safety
    /// `instance` is a live instance created through this loader.
    pub unsafe fn instance_fns(&self, instance: VkInstance) -> Result<VkInstanceFns, i32> {
        // SAFETY: the caller vouches for the instance.
        VkInstanceFns::load(&mut |n| unsafe { self.proc(instance, n) })
    }

    /// Device entry points through `vkGetDeviceProcAddr` (direct driver calls).
    ///
    /// # Safety
    /// `device` is a live device of the instance `instance_fns` was loaded for.
    pub unsafe fn device_fns(&self, instance_fns: &VkInstanceFns, device: VkDevice) -> Result<VkDeviceFns, i32> {
        let gdpa = instance_fns.vkGetDeviceProcAddr;
        VkDeviceFns::load(&mut |n| {
            let Ok(c) = std::ffi::CString::new(n) else { return core::ptr::null() };
            // SAFETY: the caller vouches for the device; NUL-terminated name.
            unsafe { gdpa(device, c.as_ptr()) }
        })
    }
}

/// A fixed-size C string field as a Rust string.
#[allow(clippy::unnecessary_cast)] // c_char is i8 on most targets, u8 on ARM Linux / Android
pub fn c_name(bytes: &[c_char]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end].iter().map(|&b| b as u8).collect::<Vec<u8>>()).into_owned()
}

#[cfg(all(test, target_pointer_width = "64"))]
mod layout_tests {
    //! Sizes and field offsets of vulkan_core.h on 64-bit targets, worked out
    //! by hand from the C layout rules (no Vulkan SDK on the build machine to
    //! compile the header against).
    use core::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn vulkan_layouts_match_vulkan_core_h() {
        assert_eq!(size_of::<VkApplicationInfo>(), 48);
        assert_eq!(offset_of!(VkApplicationInfo, apiVersion), 44);
        assert_eq!(size_of::<VkInstanceCreateInfo>(), 64);
        assert_eq!(offset_of!(VkInstanceCreateInfo, ppEnabledExtensionNames), 56);
        assert_eq!(size_of::<VkLayerProperties>(), 520);
        assert_eq!(size_of::<VkQueueFamilyProperties>(), 24);
        assert_eq!(offset_of!(VkPhysicalDeviceProperties, deviceName), 20);
        assert!(size_of::<VkPhysicalDeviceProperties>() >= 824);
        assert_eq!(size_of::<VkPhysicalDeviceMemoryProperties>(), 520);
        assert_eq!(offset_of!(VkPhysicalDeviceMemoryProperties, memoryHeapCount), 260);
        assert_eq!(offset_of!(VkPhysicalDeviceMemoryProperties, memoryHeaps), 264);
        assert_eq!(size_of::<VkDeviceQueueCreateInfo>(), 40);
        assert_eq!(offset_of!(VkDeviceQueueCreateInfo, pQueuePriorities), 32);
        assert_eq!(size_of::<VkDeviceCreateInfo>(), 72);
        assert_eq!(offset_of!(VkDeviceCreateInfo, pEnabledFeatures), 64);
        assert_eq!(size_of::<VkMemoryRequirements>(), 24);
        assert_eq!(size_of::<VkMemoryAllocateInfo>(), 32);
        assert_eq!(size_of::<VkBufferCreateInfo>(), 56);
        assert_eq!(offset_of!(VkBufferCreateInfo, size), 24);
        assert_eq!(offset_of!(VkBufferCreateInfo, pQueueFamilyIndices), 48);
        assert_eq!(size_of::<VkImageCreateInfo>(), 88);
        assert_eq!(offset_of!(VkImageCreateInfo, extent), 28);
        assert_eq!(offset_of!(VkImageCreateInfo, pQueueFamilyIndices), 72);
        assert_eq!(offset_of!(VkImageCreateInfo, initialLayout), 80);
        assert_eq!(size_of::<VkImageViewCreateInfo>(), 80);
        assert_eq!(offset_of!(VkImageViewCreateInfo, image), 24);
        assert_eq!(offset_of!(VkImageViewCreateInfo, components), 40);
        assert_eq!(offset_of!(VkImageViewCreateInfo, subresourceRange), 56);
        assert_eq!(size_of::<VkSamplerCreateInfo>(), 80);
        assert_eq!(offset_of!(VkSamplerCreateInfo, borderColor), 72);
        assert_eq!(offset_of!(VkSamplerCreateInfo, unnormalizedCoordinates), 76);
        assert_eq!(size_of::<VkDescriptorSetLayoutBinding>(), 24);
        assert_eq!(size_of::<VkDescriptorSetLayoutCreateInfo>(), 32);
        assert_eq!(size_of::<VkDescriptorPoolCreateInfo>(), 40);
        assert_eq!(size_of::<VkCommandPoolCreateInfo>(), 24);
        assert_eq!(size_of::<VkPushConstantRange>(), 12);
        assert_eq!(size_of::<VkPipelineLayoutCreateInfo>(), 48);
        assert_eq!(offset_of!(VkPipelineLayoutCreateInfo, pPushConstantRanges), 40);
        assert_eq!(size_of::<VkShaderModuleCreateInfo>(), 40);
        assert_eq!(offset_of!(VkShaderModuleCreateInfo, codeSize), 24);
        assert_eq!(size_of::<VkPipelineShaderStageCreateInfo>(), 48);
        assert_eq!(offset_of!(VkPipelineShaderStageCreateInfo, module), 24);
        assert_eq!(size_of::<VkVertexInputBindingDescription>(), 12);
        assert_eq!(size_of::<VkVertexInputAttributeDescription>(), 16);
        assert_eq!(size_of::<VkPipelineVertexInputStateCreateInfo>(), 48);
        assert_eq!(size_of::<VkPipelineInputAssemblyStateCreateInfo>(), 32);
        assert_eq!(size_of::<VkPipelineViewportStateCreateInfo>(), 48);
        assert_eq!(size_of::<VkPipelineRasterizationStateCreateInfo>(), 64);
        assert_eq!(offset_of!(VkPipelineRasterizationStateCreateInfo, depthBiasEnable), 40);
        assert_eq!(offset_of!(VkPipelineRasterizationStateCreateInfo, lineWidth), 56);
        assert_eq!(size_of::<VkPipelineMultisampleStateCreateInfo>(), 48);
        assert_eq!(offset_of!(VkPipelineMultisampleStateCreateInfo, pSampleMask), 32);
        assert_eq!(size_of::<VkPipelineColorBlendAttachmentState>(), 32);
        assert_eq!(size_of::<VkPipelineColorBlendStateCreateInfo>(), 56);
        assert_eq!(offset_of!(VkPipelineColorBlendStateCreateInfo, blendConstants), 40);
        assert_eq!(size_of::<VkStencilOpState>(), 28);
        assert_eq!(size_of::<VkPipelineDepthStencilStateCreateInfo>(), 104);
        assert_eq!(offset_of!(VkPipelineDepthStencilStateCreateInfo, front), 40);
        assert_eq!(offset_of!(VkPipelineDepthStencilStateCreateInfo, minDepthBounds), 96);
        assert_eq!(size_of::<VkPipelineDynamicStateCreateInfo>(), 32);
        assert_eq!(size_of::<VkGraphicsPipelineCreateInfo>(), 144);
        assert_eq!(offset_of!(VkGraphicsPipelineCreateInfo, layout), 104);
        assert_eq!(offset_of!(VkGraphicsPipelineCreateInfo, subpass), 120);
        assert_eq!(offset_of!(VkGraphicsPipelineCreateInfo, basePipelineHandle), 128);
        assert_eq!(offset_of!(VkGraphicsPipelineCreateInfo, basePipelineIndex), 136);
        assert_eq!(size_of::<VkDescriptorSetAllocateInfo>(), 40);
        assert_eq!(size_of::<VkDescriptorImageInfo>(), 24);
        assert_eq!(size_of::<VkWriteDescriptorSet>(), 64);
        assert_eq!(offset_of!(VkWriteDescriptorSet, pImageInfo), 40);
        assert_eq!(size_of::<VkCommandBufferAllocateInfo>(), 32);
        assert_eq!(size_of::<VkCommandBufferBeginInfo>(), 32);
        assert_eq!(size_of::<VkImageMemoryBarrier>(), 72);
        assert_eq!(offset_of!(VkImageMemoryBarrier, image), 40);
        assert_eq!(offset_of!(VkImageMemoryBarrier, subresourceRange), 48);
        assert_eq!(size_of::<VkBufferImageCopy>(), 56);
        assert_eq!(offset_of!(VkBufferImageCopy, imageSubresource), 16);
        assert_eq!(offset_of!(VkBufferImageCopy, imageOffset), 32);
        assert_eq!(offset_of!(VkBufferImageCopy, imageExtent), 44);
        assert_eq!(size_of::<VkSubmitInfo>(), 72);
        assert_eq!(offset_of!(VkSubmitInfo, pCommandBuffers), 48);
        assert_eq!(offset_of!(VkSubmitInfo, pSignalSemaphores), 64);
        assert_eq!(size_of::<VkViewport>(), 24);
        assert_eq!(size_of::<VkRect2D>(), 16);
        assert_eq!(size_of::<VkAttachmentDescription>(), 36);
        assert_eq!(size_of::<VkSubpassDescription>(), 72);
        assert_eq!(offset_of!(VkSubpassDescription, pColorAttachments), 32);
        assert_eq!(offset_of!(VkSubpassDescription, pPreserveAttachments), 64);
        assert_eq!(size_of::<VkRenderPassCreateInfo>(), 64);
        assert_eq!(size_of::<VkFramebufferCreateInfo>(), 64);
        assert_eq!(offset_of!(VkFramebufferCreateInfo, renderPass), 24);
        assert_eq!(offset_of!(VkFramebufferCreateInfo, width), 48);
        assert_eq!(size_of::<VkClearValue>(), 16);
        assert_eq!(size_of::<VkRenderPassBeginInfo>(), 64);
        assert_eq!(offset_of!(VkRenderPassBeginInfo, renderArea), 32);
        assert_eq!(offset_of!(VkRenderPassBeginInfo, pClearValues), 56);
        assert_eq!(size_of::<VkFenceCreateInfo>(), 24);
        assert_eq!(size_of::<VkDebugUtilsMessengerCreateInfoEXT>(), 48);
        assert_eq!(offset_of!(VkDebugUtilsMessengerCreateInfoEXT, pfnUserCallback), 32);
        assert_eq!(offset_of!(VkDebugUtilsMessengerCallbackDataEXT, pMessage), 40);
    }

    #[test]
    fn c_names_stop_at_the_nul() {
        let mut name = [0 as c_char; 8];
        for (d, s) in name.iter_mut().zip(b"abc") {
            *d = *s as c_char;
        }
        assert_eq!(c_name(&name), "abc");
    }
}
