# vulkano-compute

A compute-only rendering engine in Rust: an SDF raymarcher running entirely
on a Vulkan compute pipeline, with a live terminal dashboard for metrics and
renderer controls.

![screenshot](docs/screenshot.png)

## Features

- **Compute-only pipeline** — a Slang raymarch shader writes directly to an
  image at swapchain resolution
- **Relief / parallax mapping** — the optional depth texture is baked to
  normals at load time
- **Pixel art** — the shader fills native-resolution pixel blocks and can
  draw a black silhouette outline
- **Real metrics** — FPS, frame time, CPU time, and GPU time (Vulkan
  timestamp queries), plus the center ray's step count and the scene's SDF count
- **Settings** — edit engine and shader values in `settings.toml` or the TUI.
  The cube reads texture paths from `scene.textures` at startup. Paths are
  relative to `assets/`, with albedo in the first slot and optional depth
  in the second.

## Requirements

- Rust (edition 2024 toolchain)
- [slangc](https://github.com/shader-slang/slang) on `PATH`, or set `SLANGC`
  to its location (falls back to `$VULKAN_SDK/bin/slangc`)
- A Vulkan 1.3 driver with `scalarBlockLayout` support

## Build & run

Cargo compiles the Slang shader to SPIR-V before building the executable.

    cargo run --release

Set `SLANGC=/path/to/slangc` if it isn't on your `PATH`.
