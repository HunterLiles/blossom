#include "engine/engine.hpp"
#include "engine/engine_math.hpp"

#include <GLFW/glfw3.h>
#include <exception>
#include <iostream>

struct Frame {
  vec3<float> camera_position;
  float time;
  vec4<float> camera_rotation;
  vec2<std::uint32_t> resolution;
};

static_assert(sizeof(Frame) == 40);
static_assert(offsetof(Frame, time) == 12 && offsetof(Frame, resolution) == 32);

int main() {
  try {
    engine::Engine app(
        {.title = "Compute raymarcher - 1/2/3: render resolution, Esc: close",
         .window_size = {1280, 720},
         .render_size = {480, 270},
         .output_binding = 0,
         .buffers = {{1, sizeof(Frame)}}});

    auto shader =
        app.load_compute(std::filesystem::path(RAYMARCHER_SHADER_DIRECTORY) /
                         "raymarcher.comp.slang.spv");

    std::cout << "Vulkan device: " << app.device_name() << '\n';

    while (app.begin_frame()) {
      if (glfwGetKey(app.window(), GLFW_KEY_ESCAPE) == GLFW_PRESS)
        glfwSetWindowShouldClose(app.window(), GLFW_TRUE);

      if (glfwGetKey(app.window(), GLFW_KEY_1) == GLFW_PRESS)
        app.set_render_size({320, 180});

      if (glfwGetKey(app.window(), GLFW_KEY_2) == GLFW_PRESS)
        app.set_render_size({480, 270});

      if (glfwGetKey(app.window(), GLFW_KEY_3) == GLFW_PRESS)
        app.set_render_size({960, 540});

      auto size = app.render_size();

      Frame frame{{0, 0, -3},
                  static_cast<float>(glfwGetTime()),
                  {0, 0, 0, 1},
                  {size.width, size.height}};

      app.upload(1, frame);
      app.dispatch_image(shader, {8, 8});
      app.end_frame();
    }
  } catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return 1;
  }
}
