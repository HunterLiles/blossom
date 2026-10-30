#include "engine.hpp"
#include "vulkan/backend.hpp"

#include <stdexcept>

namespace engine {

Engine::Engine(const Config &config)
    : backend(std::make_unique<Vulkan>(config)) {}

Engine::~Engine() = default;

Engine::Kernel Engine::load_compute(const std::filesystem::path &path,
                                    const std::string &entry) {
  return backend->load_compute(path, entry);
}

bool Engine::begin_frame() { return backend->begin_frame(); }

void Engine::upload_bytes(std::uint32_t binding,
                          std::span<const std::byte> bytes,
                          std::size_t offset) {
  backend->upload(binding, bytes, offset);
}

void Engine::dispatch(Kernel kernel, std::array<std::uint32_t, 3> groups) {
  backend->dispatch(kernel, groups);
}

void Engine::dispatch_image(Kernel kernel, Extent local_size) {
  const auto size = render_size();

  if (!local_size.width || !local_size.height)
    throw std::invalid_argument("Workgroup dimensions must be nonzero");

  dispatch(kernel, {1 + (size.width - 1) / local_size.width,
                    1 + (size.height - 1) / local_size.height, 1});
}

void Engine::end_frame() { backend->end_frame(); }

void Engine::set_render_size(Extent size) { backend->set_render_size(size); }

Extent Engine::render_size() const { return backend->render_size(); }

GLFWwindow *Engine::window() const { return backend->window(); }

std::string Engine::device_name() const { return backend->device_name(); }

} // namespace engine
