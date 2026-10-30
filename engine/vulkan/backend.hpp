#pragma once

#include "../engine.hpp"

#include <vulkan/vulkan_raii.hpp>

namespace engine {

class Vulkan {
public:
  explicit Vulkan(const Config &config);
  ~Vulkan();

  Engine::Kernel load_compute(const std::filesystem::path &,
                              const std::string &);

  bool begin_frame();
  void upload(std::uint32_t, std::span<const std::byte>, std::size_t);
  void dispatch(Engine::Kernel, std::array<std::uint32_t, 3>);
  void end_frame();

  void set_render_size(Extent);
  Extent render_size() const;
  GLFWwindow *window() const;
  std::string device_name() const;

private:
  struct Window {
    explicit Window(const Config &);
    ~Window();

    GLFWwindow *handle = nullptr;
    inline static unsigned users = 0;
  } owner;

  struct Buffer {
    BufferBinding info;
    vk::raii::DeviceMemory memory{nullptr};
    vk::raii::Buffer handle{nullptr};
    void *mapped = nullptr;
  };

  Config config;
  vk::raii::Context context;
  vk::raii::Instance instance{nullptr};
  vk::raii::DebugUtilsMessengerEXT debug{nullptr};
  vk::raii::SurfaceKHR surface{nullptr};
  vk::raii::PhysicalDevice physical{nullptr};
  vk::raii::Device device{nullptr};
  vk::raii::Queue queue{nullptr};

  std::uint32_t family = 0;
  vk::PhysicalDeviceLimits limits{};

  vk::raii::SwapchainKHR swapchain{nullptr};
  std::vector<vk::Image> swap_images;
  std::vector<vk::raii::Semaphore> finished;
  vk::Extent2D swap_extent{};

  Extent framebuffer_size{}, active_render_size{};
  vk::Format image_format{};

  bool swap_dirty = false, image_ready = false, recording = false,
       dispatched = false;
  std::uint32_t image_index = 0;

  std::vector<Buffer> buffers;
  vk::raii::DeviceMemory image_memory{nullptr};
  vk::raii::Image image{nullptr};
  vk::raii::ImageView view{nullptr};
  vk::raii::DescriptorSetLayout descriptor_layout{nullptr};
  vk::raii::DescriptorPool descriptor_pool{nullptr};
  vk::raii::DescriptorSet descriptor{nullptr};
  vk::raii::PipelineLayout pipeline_layout{nullptr};
  std::vector<vk::raii::Pipeline> kernels;
  vk::raii::CommandPool command_pool{nullptr};
  vk::raii::CommandBuffer command{nullptr};
  vk::raii::Semaphore acquired{nullptr};
  vk::raii::Fence fence{nullptr};

  void create_device();
  void create_bindings();
  void recreate_swapchain(Extent framebuffer);
  void recreate_image();

  void barrier(vk::Image target, vk::ImageLayout before, vk::ImageLayout after,
               vk::PipelineStageFlags source_stage,
               vk::AccessFlags source_access,
               vk::PipelineStageFlags target_stage,
               vk::AccessFlags target_access);

  void check_render_size(Extent) const;

  std::uint32_t memory_type(std::uint32_t bits,
                            vk::MemoryPropertyFlags flags) const;
};

} // namespace engine
