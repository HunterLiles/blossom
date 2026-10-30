#include "backend.hpp"
#include <GLFW/glfw3.h>
#include <algorithm>
#include <cstring>
#include <fstream>
#include <iostream>
#include <limits>
#include <set>
#include <stdexcept>
#include <utility>

namespace engine {
namespace {

void require(bool condition, const char *message) {
  if (!condition)
    throw std::runtime_error(message);
}

constexpr vk::ImageSubresourceRange color_range{
    .aspectMask = vk::ImageAspectFlagBits::eColor,
    .levelCount = 1,
    .layerCount = 1};

vk::DescriptorType descriptor_type(BufferType type) {
  return type == BufferType::uniform ? vk::DescriptorType::eUniformBuffer
                                     : vk::DescriptorType::eStorageBuffer;
}

VKAPI_ATTR VkBool32 VKAPI_CALL validation_message(
    vk::DebugUtilsMessageSeverityFlagBitsEXT, vk::DebugUtilsMessageTypeFlagsEXT,
    const vk::DebugUtilsMessengerCallbackDataEXT *data, void *) {
  std::cerr << "Vulkan: " << data->pMessage << '\n';
  return VK_FALSE;
}

} // namespace

Vulkan::Window::Window(const Config &config) {
  require(config.window_size.width && config.window_size.height &&
              config.window_size.width <= std::numeric_limits<int>::max() &&
              config.window_size.height <= std::numeric_limits<int>::max(),
          "Invalid window dimensions");

  if (!users)
    require(glfwInit() == GLFW_TRUE, "GLFW initialization failed");

  glfwWindowHint(GLFW_CLIENT_API, GLFW_NO_API);
  handle = glfwCreateWindow(static_cast<int>(config.window_size.width),
                            static_cast<int>(config.window_size.height),
                            config.title.c_str(), nullptr, nullptr);

  if (!handle) {
    if (!users)
      glfwTerminate();
    throw std::runtime_error("GLFW window creation failed");
  }

  ++users;
}

Vulkan::Window::~Window() {
  glfwDestroyWindow(handle);

  if (!--users)
    glfwTerminate();
}

Vulkan::Vulkan(const Config &settings) : owner(settings), config(settings) {
  std::uint32_t count = 0;
  auto required_extensions = glfwGetRequiredInstanceExtensions(&count);

  require(required_extensions && count, "GLFW could not find a Vulkan loader");

  std::vector<const char *> extensions(required_extensions,
                                       required_extensions + count);
  std::vector<const char *> layers;

  if (config.validation) {
    auto available = context.enumerateInstanceLayerProperties();

    require(std::ranges::any_of(
                available,
                [](const auto &layer) {
                  return std::strcmp(layer.layerName,
                                     "VK_LAYER_KHRONOS_validation") == 0;
                }),
            "Install the Vulkan validation layers, or disable validation");

    layers.push_back("VK_LAYER_KHRONOS_validation");
    extensions.push_back(VK_EXT_DEBUG_UTILS_EXTENSION_NAME);
  }

  vk::ApplicationInfo application{.pApplicationName = config.title.c_str(),
                                  .apiVersion = VK_API_VERSION_1_3};

  vk::DebugUtilsMessengerCreateInfoEXT debug_info{
      .messageSeverity = vk::DebugUtilsMessageSeverityFlagBitsEXT::eWarning |
                         vk::DebugUtilsMessageSeverityFlagBitsEXT::eError,
      .messageType = vk::DebugUtilsMessageTypeFlagBitsEXT::eGeneral |
                     vk::DebugUtilsMessageTypeFlagBitsEXT::eValidation |
                     vk::DebugUtilsMessageTypeFlagBitsEXT::ePerformance,
      .pfnUserCallback = validation_message};

  instance = vk::raii::Instance(
      context,
      vk::InstanceCreateInfo{.pNext = config.validation ? &debug_info : nullptr,
                             .pApplicationInfo = &application,
                             .enabledLayerCount =
                                 static_cast<std::uint32_t>(layers.size()),
                             .ppEnabledLayerNames = layers.data(),
                             .enabledExtensionCount =
                                 static_cast<std::uint32_t>(extensions.size()),
                             .ppEnabledExtensionNames = extensions.data()});

  if (config.validation)
    debug = vk::raii::DebugUtilsMessengerEXT(instance, debug_info);

  VkSurfaceKHR raw_surface;

  require(glfwCreateWindowSurface(static_cast<VkInstance>(*instance),
                                  owner.handle, nullptr,
                                  &raw_surface) == VK_SUCCESS,
          "Vulkan surface creation failed");

  surface = vk::raii::SurfaceKHR(instance, raw_surface);

  create_device();
  check_render_size(config.render_size);
  create_bindings();
  recreate_image();

  command_pool = vk::raii::CommandPool(
      device, vk::CommandPoolCreateInfo{
                  .flags = vk::CommandPoolCreateFlagBits::eResetCommandBuffer,
                  .queueFamilyIndex = family});

  auto commands = device.allocateCommandBuffers(
      vk::CommandBufferAllocateInfo{.commandPool = *command_pool,
                                    .level = vk::CommandBufferLevel::ePrimary,
                                    .commandBufferCount = 1});

  command = std::move(commands.front());
  acquired = vk::raii::Semaphore(device, vk::SemaphoreCreateInfo{});

  fence = vk::raii::Fence(
      device, vk::FenceCreateInfo{.flags = vk::FenceCreateFlagBits::eSignaled});
}

Vulkan::~Vulkan() {
  try {
    device.waitIdle();
  } catch (...) {
    // Device loss must not throw from destruction.
  }
}

void Vulkan::create_device() {
  auto devices = instance.enumeratePhysicalDevices();

  require(config.device_index < devices.size(),
          "Vulkan device_index is out of range");

  physical = std::move(devices[config.device_index]);

  auto properties = physical.getProperties();
  limits = properties.limits;

  require(properties.apiVersion >= VK_API_VERSION_1_3,
          "Vulkan 1.3 is required");

  auto features = physical.getFeatures2<vk::PhysicalDeviceFeatures2,
                                        vk::PhysicalDeviceVulkan12Features>();

  require(features.get<vk::PhysicalDeviceVulkan12Features>().scalarBlockLayout,
          "The Vulkan device must support scalarBlockLayout");

  auto extensions = physical.enumerateDeviceExtensionProperties();

  require(std::ranges::any_of(
              extensions,
              [](const auto &extension) {
                return std::strcmp(extension.extensionName,
                                   VK_KHR_SWAPCHAIN_EXTENSION_NAME) == 0;
              }),
          "The Vulkan device does not support swapchains");

  auto families = physical.getQueueFamilyProperties();

  // Vulkan blits require graphics capability; rendering uses compute pipelines.
  const auto needed =
      vk::QueueFlagBits::eGraphics | vk::QueueFlagBits::eCompute;

  family = static_cast<std::uint32_t>(families.size());

  for (std::uint32_t i = 0; i < families.size(); ++i) {
    if ((families[i].queueFlags & needed) == needed &&
        physical.getSurfaceSupportKHR(i, *surface)) {
      family = i;
      break;
    }
  }

  require(family < families.size(),
          "A queue supporting compute, blits and presentation is required");

  float priority = 1.0f;

  vk::DeviceQueueCreateInfo queue_info{.queueFamilyIndex = family,
                                       .queueCount = 1,
                                       .pQueuePriorities = &priority};

  const char *swapchain_extension = VK_KHR_SWAPCHAIN_EXTENSION_NAME;
  vk::PhysicalDeviceVulkan12Features enabled{.scalarBlockLayout = true};

  device = vk::raii::Device(
      physical,
      vk::DeviceCreateInfo{.pNext = &enabled,
                           .queueCreateInfoCount = 1,
                           .pQueueCreateInfos = &queue_info,
                           .enabledExtensionCount = 1,
                           .ppEnabledExtensionNames = &swapchain_extension});

  queue = vk::raii::Queue(device, family, 0);

  switch (config.output_format) {
  case ImageFormat::rgba8:
    image_format = vk::Format::eR8G8B8A8Unorm;
    break;
  case ImageFormat::rgba16f:
    image_format = vk::Format::eR16G16B16A16Sfloat;
    break;
  case ImageFormat::rgba32f:
    image_format = vk::Format::eR32G32B32A32Sfloat;
    break;
  }

  auto format_features =
      physical.getFormatProperties(image_format).optimalTilingFeatures;

  auto needed_features = vk::FormatFeatureFlagBits::eStorageImage |
                         vk::FormatFeatureFlagBits::eBlitSrc |
                         vk::FormatFeatureFlagBits::eTransferDst;

  require(
      (format_features & needed_features) == needed_features,
      "The output format must support storage images, clearing and blitting");
}

std::uint32_t Vulkan::memory_type(std::uint32_t bits,
                                  vk::MemoryPropertyFlags flags) const {
  auto properties = physical.getMemoryProperties();

  for (std::uint32_t i = 0; i < properties.memoryTypeCount; ++i)
    if ((bits & (1u << i)) &&
        (properties.memoryTypes[i].propertyFlags & flags) == flags)
      return i;

  throw std::runtime_error("No compatible Vulkan memory type");
}

void Vulkan::create_bindings() {
  std::set<std::uint32_t> used{config.output_binding};

  std::vector<vk::DescriptorSetLayoutBinding> bindings{
      {.binding = config.output_binding,
       .descriptorType = vk::DescriptorType::eStorageImage,
       .descriptorCount = 1,
       .stageFlags = vk::ShaderStageFlagBits::eCompute}};

  std::array<vk::DescriptorPoolSize, 3> counts{
      {{vk::DescriptorType::eStorageImage, 1},
       {vk::DescriptorType::eUniformBuffer, 0},
       {vk::DescriptorType::eStorageBuffer, 0}}};

  for (const auto &binding : config.buffers) {
    require(used.insert(binding.binding).second,
            "Descriptor bindings must be unique");

    auto max_bytes = binding.type == BufferType::uniform
                         ? limits.maxUniformBufferRange
                         : limits.maxStorageBufferRange;

    require(binding.bytes && binding.bytes <= max_bytes,
            "Buffer size exceeds the device's range limit");

    auto type = descriptor_type(binding.type);

    bindings.push_back({.binding = binding.binding,
                        .descriptorType = type,
                        .descriptorCount = 1,
                        .stageFlags = vk::ShaderStageFlagBits::eCompute});

    ++counts[binding.type == BufferType::uniform ? 1 : 2].descriptorCount;
  }

  require(counts[1].descriptorCount <=
                  limits.maxPerStageDescriptorUniformBuffers &&
              counts[2].descriptorCount <=
                  limits.maxPerStageDescriptorStorageBuffers &&
              bindings.size() <= limits.maxPerStageResources,
          "Descriptor counts exceed the device's compute-stage limits");

  descriptor_layout = vk::raii::DescriptorSetLayout(
      device, vk::DescriptorSetLayoutCreateInfo{
                  .bindingCount = static_cast<std::uint32_t>(bindings.size()),
                  .pBindings = bindings.data()});

  std::vector<vk::DescriptorPoolSize> pool_sizes;

  for (const auto &count : counts)
    if (count.descriptorCount)
      pool_sizes.push_back(count);

  descriptor_pool = vk::raii::DescriptorPool(
      device,
      vk::DescriptorPoolCreateInfo{
          .flags = vk::DescriptorPoolCreateFlagBits::eFreeDescriptorSet,
          .maxSets = 1,
          .poolSizeCount = static_cast<std::uint32_t>(pool_sizes.size()),
          .pPoolSizes = pool_sizes.data()});

  vk::DescriptorSetLayout layout = *descriptor_layout;

  auto sets = device.allocateDescriptorSets(
      vk::DescriptorSetAllocateInfo{.descriptorPool = *descriptor_pool,
                                    .descriptorSetCount = 1,
                                    .pSetLayouts = &layout});

  descriptor = std::move(sets.front());

  pipeline_layout = vk::raii::PipelineLayout(
      device, vk::PipelineLayoutCreateInfo{.setLayoutCount = 1,
                                           .pSetLayouts = &layout});

  for (const auto &binding : config.buffers) {
    Buffer buffer{.info = binding};

    buffer.handle = vk::raii::Buffer(
        device, vk::BufferCreateInfo{
                    .size = binding.bytes,
                    .usage = binding.type == BufferType::uniform
                                 ? vk::BufferUsageFlagBits::eUniformBuffer
                                 : vk::BufferUsageFlagBits::eStorageBuffer});

    auto requirements = buffer.handle.getMemoryRequirements();

    buffer.memory = vk::raii::DeviceMemory(
        device, vk::MemoryAllocateInfo{
                    .allocationSize = requirements.size,
                    .memoryTypeIndex = memory_type(
                        requirements.memoryTypeBits,
                        vk::MemoryPropertyFlagBits::eHostVisible |
                            vk::MemoryPropertyFlagBits::eHostCoherent)});

    buffer.handle.bindMemory(*buffer.memory, 0);
    buffer.mapped = buffer.memory.mapMemory(0, binding.bytes);
    std::memset(buffer.mapped, 0, binding.bytes);

    vk::DescriptorBufferInfo info{.buffer = *buffer.handle,
                                  .range = binding.bytes};

    device.updateDescriptorSets(
        vk::WriteDescriptorSet{.dstSet = *descriptor,
                               .dstBinding = binding.binding,
                               .descriptorCount = 1,
                               .descriptorType = descriptor_type(binding.type),
                               .pBufferInfo = &info},
        {});

    buffers.push_back(std::move(buffer));
  }
}

void Vulkan::check_render_size(Extent size) const {
  require(size.width && size.height &&
              size.width <= limits.maxImageDimension2D &&
              size.height <= limits.maxImageDimension2D,
          "Internal render dimensions must be nonzero and fit the device's "
          "image limits");
}

void Vulkan::recreate_image() {
  device.waitIdle();

  view.clear();
  image.clear();
  image_memory.clear();

  active_render_size = config.render_size;

  image = vk::raii::Image(
      device,
      vk::ImageCreateInfo{
          .imageType = vk::ImageType::e2D,
          .format = image_format,
          .extent = {active_render_size.width, active_render_size.height, 1},
          .mipLevels = 1,
          .arrayLayers = 1,
          .samples = vk::SampleCountFlagBits::e1,
          .tiling = vk::ImageTiling::eOptimal,
          .usage = vk::ImageUsageFlagBits::eStorage |
                   vk::ImageUsageFlagBits::eTransferSrc |
                   vk::ImageUsageFlagBits::eTransferDst});

  auto requirements = image.getMemoryRequirements();

  image_memory = vk::raii::DeviceMemory(
      device,
      vk::MemoryAllocateInfo{.allocationSize = requirements.size,
                             .memoryTypeIndex = memory_type(
                                 requirements.memoryTypeBits,
                                 vk::MemoryPropertyFlagBits::eDeviceLocal)});

  image.bindMemory(*image_memory, 0);

  view = vk::raii::ImageView(
      device, vk::ImageViewCreateInfo{.image = *image,
                                      .viewType = vk::ImageViewType::e2D,
                                      .format = image_format,
                                      .subresourceRange = color_range});

  vk::DescriptorImageInfo info{.imageView = *view,
                               .imageLayout = vk::ImageLayout::eGeneral};

  device.updateDescriptorSets(
      vk::WriteDescriptorSet{.dstSet = *descriptor,
                             .dstBinding = config.output_binding,
                             .descriptorCount = 1,
                             .descriptorType =
                                 vk::DescriptorType::eStorageImage,
                             .pImageInfo = &info},
      {});

  image_ready = false;
}

void Vulkan::recreate_swapchain(Extent framebuffer) {
  device.waitIdle();

  auto caps = physical.getSurfaceCapabilitiesKHR(*surface);

  require(bool(caps.supportedUsageFlags & vk::ImageUsageFlagBits::eTransferDst),
          "The window surface does not support receiving a blitted image");

  auto formats = physical.getSurfaceFormatsKHR(*surface);

  require(!formats.empty(), "The window surface has no formats");

  auto chosen = formats.front();

  if (chosen.format == vk::Format::eUndefined)
    chosen.format = vk::Format::eB8G8R8A8Srgb;

  for (const auto &format : formats)
    if (format.format == vk::Format::eB8G8R8A8Srgb &&
        format.colorSpace == vk::ColorSpaceKHR::eSrgbNonlinear)
      chosen = format;

  require(
      bool(physical.getFormatProperties(chosen.format).optimalTilingFeatures &
           vk::FormatFeatureFlagBits::eBlitDst),
      "The swapchain format cannot receive blits");

  auto present_mode = vk::PresentModeKHR::eFifo;

  if (config.present_mode == PresentMode::mailbox)
    present_mode = vk::PresentModeKHR::eMailbox;

  if (config.present_mode == PresentMode::immediate)
    present_mode = vk::PresentModeKHR::eImmediate;

  auto modes = physical.getSurfacePresentModesKHR(*surface);

  require(std::ranges::find(modes, present_mode) != modes.end(),
          "The requested present mode is unsupported");

  swap_extent = caps.currentExtent;

  if (swap_extent.width == std::numeric_limits<std::uint32_t>::max())
    swap_extent =
        vk::Extent2D{std::clamp(framebuffer.width, caps.minImageExtent.width,
                                caps.maxImageExtent.width),
                     std::clamp(framebuffer.height, caps.minImageExtent.height,
                                caps.maxImageExtent.height)};

  auto count = caps.minImageCount + 1;

  if (caps.maxImageCount)
    count = std::min(count, caps.maxImageCount);

  vk::CompositeAlphaFlagBitsKHR alpha = vk::CompositeAlphaFlagBitsKHR::eOpaque;

  for (auto candidate : {vk::CompositeAlphaFlagBitsKHR::eOpaque,
                         vk::CompositeAlphaFlagBitsKHR::ePreMultiplied,
                         vk::CompositeAlphaFlagBitsKHR::ePostMultiplied,
                         vk::CompositeAlphaFlagBitsKHR::eInherit})
    if (caps.supportedCompositeAlpha & candidate) {
      alpha = candidate;
      break;
    }

  auto next = vk::raii::SwapchainKHR(
      device, vk::SwapchainCreateInfoKHR{
                  .surface = *surface,
                  .minImageCount = count,
                  .imageFormat = chosen.format,
                  .imageColorSpace = chosen.colorSpace,
                  .imageExtent = swap_extent,
                  .imageArrayLayers = 1,
                  .imageUsage = vk::ImageUsageFlagBits::eTransferDst,
                  .preTransform = caps.currentTransform,
                  .compositeAlpha = alpha,
                  .presentMode = present_mode,
                  .clipped = true,
                  .oldSwapchain = *swapchain});

  finished.clear();
  swap_images.clear();

  swapchain = std::move(next);
  swap_images = swapchain.getImages();

  // One presentation semaphore per swapchain image.
  for (std::size_t i = 0; i < swap_images.size(); ++i)
    finished.emplace_back(device, vk::SemaphoreCreateInfo{});

  framebuffer_size = framebuffer;
  swap_dirty = false;
}

void Vulkan::barrier(vk::Image target, vk::ImageLayout before,
                     vk::ImageLayout after, vk::PipelineStageFlags source_stage,
                     vk::AccessFlags source_access,
                     vk::PipelineStageFlags target_stage,
                     vk::AccessFlags target_access) {
  vk::ImageMemoryBarrier change{.srcAccessMask = source_access,
                                .dstAccessMask = target_access,
                                .oldLayout = before,
                                .newLayout = after,
                                .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
                                .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
                                .image = target,
                                .subresourceRange = color_range};

  command.pipelineBarrier(source_stage, target_stage, {}, {}, {}, change);
}

Engine::Kernel Vulkan::load_compute(const std::filesystem::path &path,
                                    const std::string &entry) {
  std::ifstream file(path, std::ios::binary | std::ios::ate);

  if (!file)
    throw std::runtime_error("Cannot open SPIR-V file: " + path.string());

  const auto bytes = static_cast<std::size_t>(file.tellg());

  require(bytes >= 5 * sizeof(std::uint32_t) &&
              bytes % sizeof(std::uint32_t) == 0,
          "Invalid SPIR-V file size");

  std::vector<std::uint32_t> words(bytes / sizeof(std::uint32_t));

  file.seekg(0);

  require(bool(file.read(reinterpret_cast<char *>(words.data()), bytes)) &&
              words.front() == 0x07230203 && !entry.empty(),
          "Invalid SPIR-V file or entry point");

  vk::raii::ShaderModule module(
      device,
      vk::ShaderModuleCreateInfo{.codeSize = bytes, .pCode = words.data()});

  kernels.emplace_back(device, nullptr,
                       vk::ComputePipelineCreateInfo{
                           .stage = {.stage = vk::ShaderStageFlagBits::eCompute,
                                     .module = *module,
                                     .pName = entry.c_str()},
                           .layout = *pipeline_layout});

  return static_cast<Engine::Kernel>(kernels.size() - 1);
}

bool Vulkan::begin_frame() {
  require(!recording, "end_frame() must precede another begin_frame()");

  glfwPollEvents();

  for (;;) {
    if (glfwWindowShouldClose(owner.handle))
      return false;

    int width, height;
    glfwGetFramebufferSize(owner.handle, &width, &height);

    if (!width || !height) {
      glfwWaitEvents();
      continue;
    }

    (void)device.waitForFences(*fence, true,
                               std::numeric_limits<std::uint64_t>::max());

    Extent framebuffer{static_cast<std::uint32_t>(width),
                       static_cast<std::uint32_t>(height)};

    if (!*swapchain || swap_dirty || framebuffer != framebuffer_size)
      recreate_swapchain(framebuffer);

    if (config.render_size != active_render_size)
      recreate_image();

    try {
      auto [result, index] = swapchain.acquireNextImage(
          std::numeric_limits<std::uint64_t>::max(), *acquired);

      image_index = index;
      swap_dirty = result == vk::Result::eSuboptimalKHR;
      break;
    } catch (const vk::OutOfDateKHRError &) {
      swap_dirty = true;
    }
  }

  command.reset();

  command.begin(vk::CommandBufferBeginInfo{
      .flags = vk::CommandBufferUsageFlagBits::eOneTimeSubmit});

  if (image_ready) {
    barrier(*image, vk::ImageLayout::eTransferSrcOptimal,
            vk::ImageLayout::eGeneral, vk::PipelineStageFlagBits::eTransfer,
            vk::AccessFlagBits::eTransferRead,
            vk::PipelineStageFlagBits::eComputeShader,
            vk::AccessFlagBits::eShaderRead | vk::AccessFlagBits::eShaderWrite);
  } else {
    barrier(*image, vk::ImageLayout::eUndefined,
            vk::ImageLayout::eTransferDstOptimal,
            vk::PipelineStageFlagBits::eTopOfPipe, {},
            vk::PipelineStageFlagBits::eTransfer,
            vk::AccessFlagBits::eTransferWrite);

    command.clearColorImage(
        *image, vk::ImageLayout::eTransferDstOptimal,
        vk::ClearColorValue(std::array<float, 4>{0, 0, 0, 1}), color_range);

    barrier(*image, vk::ImageLayout::eTransferDstOptimal,
            vk::ImageLayout::eGeneral, vk::PipelineStageFlagBits::eTransfer,
            vk::AccessFlagBits::eTransferWrite,
            vk::PipelineStageFlagBits::eComputeShader,
            vk::AccessFlagBits::eShaderRead | vk::AccessFlagBits::eShaderWrite);
  }

  vk::MemoryBarrier available{.srcAccessMask = vk::AccessFlagBits::eHostWrite |
                                               vk::AccessFlagBits::eShaderWrite,
                              .dstAccessMask =
                                  vk::AccessFlagBits::eShaderRead |
                                  vk::AccessFlagBits::eShaderWrite};

  command.pipelineBarrier(vk::PipelineStageFlagBits::eHost |
                              vk::PipelineStageFlagBits::eComputeShader,
                          vk::PipelineStageFlagBits::eComputeShader, {},
                          available, {}, {});

  command.bindDescriptorSets(vk::PipelineBindPoint::eCompute, *pipeline_layout,
                             0, *descriptor, {});

  recording = true;
  dispatched = false;

  return true;
}

void Vulkan::upload(std::uint32_t binding, std::span<const std::byte> bytes,
                    std::size_t offset) {
  require(recording && !dispatched,
          "Upload between begin_frame() and the first dispatch()");

  auto buffer = std::ranges::find_if(buffers, [binding](const auto &item) {
    return item.info.binding == binding;
  });

  require(buffer != buffers.end(),
          "The upload binding is not a configured buffer");

  require(offset <= buffer->info.bytes &&
              bytes.size() <= buffer->info.bytes - offset,
          "Upload exceeds the configured buffer size");

  if (!bytes.empty())
    std::memcpy(static_cast<std::byte *>(buffer->mapped) + offset, bytes.data(),
                bytes.size());
}

void Vulkan::dispatch(Engine::Kernel kernel,
                      std::array<std::uint32_t, 3> groups) {
  require(recording && kernel < kernels.size(),
          "dispatch() requires an active frame and a valid kernel");

  for (unsigned axis = 0; axis < 3; ++axis)
    require(groups[axis] &&
                groups[axis] <= limits.maxComputeWorkGroupCount[axis],
            "Dispatch group counts exceed device limits or are zero");

  if (dispatched) {
    vk::MemoryBarrier available{
        .srcAccessMask = vk::AccessFlagBits::eShaderWrite,
        .dstAccessMask =
            vk::AccessFlagBits::eShaderRead | vk::AccessFlagBits::eShaderWrite};

    command.pipelineBarrier(vk::PipelineStageFlagBits::eComputeShader,
                            vk::PipelineStageFlagBits::eComputeShader, {},
                            available, {}, {});
  }

  command.bindPipeline(vk::PipelineBindPoint::eCompute, *kernels[kernel]);
  command.dispatch(groups[0], groups[1], groups[2]);

  dispatched = true;
}

void Vulkan::end_frame() {
  require(recording, "end_frame() requires an active frame");

  barrier(
      *image, vk::ImageLayout::eGeneral, vk::ImageLayout::eTransferSrcOptimal,
      vk::PipelineStageFlagBits::eComputeShader |
          vk::PipelineStageFlagBits::eTransfer,
      vk::AccessFlagBits::eShaderWrite | vk::AccessFlagBits::eTransferWrite,
      vk::PipelineStageFlagBits::eTransfer, vk::AccessFlagBits::eTransferRead);

  // Match the acquisition wait stage before changing the image layout.
  barrier(swap_images[image_index], vk::ImageLayout::eUndefined,
          vk::ImageLayout::eTransferDstOptimal,
          vk::PipelineStageFlagBits::eTransfer, {},
          vk::PipelineStageFlagBits::eTransfer,
          vk::AccessFlagBits::eTransferWrite);

  vk::ImageBlit blit{};

  blit.srcSubresource = vk::ImageSubresourceLayers{
      .aspectMask = vk::ImageAspectFlagBits::eColor, .layerCount = 1};

  blit.dstSubresource = blit.srcSubresource;

  blit.srcOffsets[1] =
      vk::Offset3D{static_cast<int>(active_render_size.width),
                   static_cast<int>(active_render_size.height), 1};

  blit.dstOffsets[1] = vk::Offset3D{static_cast<int>(swap_extent.width),
                                    static_cast<int>(swap_extent.height), 1};

  command.blitImage(
      *image, vk::ImageLayout::eTransferSrcOptimal, swap_images[image_index],
      vk::ImageLayout::eTransferDstOptimal, blit, vk::Filter::eNearest);

  barrier(swap_images[image_index], vk::ImageLayout::eTransferDstOptimal,
          vk::ImageLayout::ePresentSrcKHR, vk::PipelineStageFlagBits::eTransfer,
          vk::AccessFlagBits::eTransferWrite,
          vk::PipelineStageFlagBits::eBottomOfPipe, {});

  command.end();

  auto wait_stage =
      vk::PipelineStageFlags(vk::PipelineStageFlagBits::eTransfer);

  vk::Semaphore ready = *acquired, done = *finished[image_index];
  vk::CommandBuffer recorded = *command;

  device.resetFences(*fence);

  queue.submit(vk::SubmitInfo{.waitSemaphoreCount = 1,
                              .pWaitSemaphores = &ready,
                              .pWaitDstStageMask = &wait_stage,
                              .commandBufferCount = 1,
                              .pCommandBuffers = &recorded,
                              .signalSemaphoreCount = 1,
                              .pSignalSemaphores = &done},
               *fence);

  image_ready = true;
  recording = false;

  vk::SwapchainKHR swap = *swapchain;

  try {
    auto result =
        queue.presentKHR(vk::PresentInfoKHR{.waitSemaphoreCount = 1,
                                            .pWaitSemaphores = &done,
                                            .swapchainCount = 1,
                                            .pSwapchains = &swap,
                                            .pImageIndices = &image_index});

    swap_dirty = swap_dirty || result == vk::Result::eSuboptimalKHR;
  } catch (const vk::OutOfDateKHRError &) {
    swap_dirty = true;
  }
}

void Vulkan::set_render_size(Extent size) {
  check_render_size(size);
  config.render_size = size;
}

Extent Vulkan::render_size() const { return active_render_size; }

GLFWwindow *Vulkan::window() const { return owner.handle; }

std::string Vulkan::device_name() const {
  return physical.getProperties().deviceName;
}

} // namespace engine
