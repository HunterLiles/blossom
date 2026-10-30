#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <memory>
#include <span>
#include <string>
#include <type_traits>
#include <vector>

struct GLFWwindow;

namespace engine {

struct Extent {
  std::uint32_t width, height;
  bool operator==(const Extent &) const = default;
};

enum class BufferType { uniform, storage };
enum class ImageFormat { rgba8, rgba16f, rgba32f };
enum class PresentMode { fifo, mailbox, immediate };

struct BufferBinding {
  // Buffers persist across frames and use coherent, host-visible memory.
  std::uint32_t binding;
  std::size_t bytes;
  BufferType type = BufferType::uniform;
};

struct Config {
  std::string title = "Compute renderer";
  Extent window_size{1280, 720};
  Extent render_size{480, 270};
  std::uint32_t output_binding = 0;
  ImageFormat output_format = ImageFormat::rgba8;
  PresentMode present_mode = PresentMode::fifo;
  std::uint32_t device_index = 0;
  bool validation = false;
  std::vector<BufferBinding> buffers;
};

template <typename T>
concept Uploadable = std::is_trivially_copyable_v<T> &&
                     std::is_standard_layout_v<T> && !std::is_pointer_v<T>;

class Vulkan;

class Engine {
public:
  using Kernel = std::uint32_t;

  explicit Engine(const Config &config);
  ~Engine();
  Engine(const Engine &) = delete;
  Engine &operator=(const Engine &) = delete;

  Kernel load_compute(const std::filesystem::path &spirv,
                      const std::string &entry = "main");

  bool begin_frame();

  template <Uploadable T>
  void upload(std::uint32_t binding, const T &value, std::size_t offset = 0) {
    upload_bytes(binding, std::as_bytes(std::span<const T>(&value, 1)), offset);
  }

  template <typename T, std::size_t N>
  void upload(std::uint32_t binding, std::span<T, N> values,
              std::size_t offset = 0) {
    static_assert(Uploadable<T>,
                  "Span elements must be shader-compatible values");
    upload_bytes(binding, std::as_bytes(values), offset);
  }

  void dispatch(Kernel kernel, std::array<std::uint32_t, 3> groups);

  void dispatch_image(Kernel kernel, Extent local_size);
  void end_frame();

  void set_render_size(Extent size);
  Extent render_size() const;
  GLFWwindow *window() const;
  std::string device_name() const;

private:
  void upload_bytes(std::uint32_t binding, std::span<const std::byte> bytes,
                    std::size_t offset);

  std::unique_ptr<Vulkan> backend;
};

} // namespace engine
