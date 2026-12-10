use std::{
    mem::size_of,
    time::{Duration, Instant},
};

use bytemuck::{Pod, Zeroable};
use vulkano_compute::{
    BufferBinding, BufferType, Config, Engine, FrameTiming, Kernel, Result, TextureArray,
    assets::RgbaImage,
};
use winit::{event_loop::ActiveEventLoop, window::Window};

use crate::{camera::Camera, settings::Settings};

include!(concat!(env!("OUT_DIR"), "/shader_layout.rs"));

const SHADER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/main.spv"));
const NORMAL_BAKE_SCALE: f32 = 1.0 / 32.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameData {
    camera_rotation: [f32; 4],
    camera_position: [f32; 3],
    resolution: [u32; 2],
    cube_size: f32,
    relief_depth: f32,
    max_steps: u32,
    max_distance: f32,
    pixel_size: u32,
    normal_bake_scale: f32,
}

pub(crate) struct FrameStats {
    pub interval: Option<Duration>,
    pub timing: FrameTiming,
    pub shader: Option<[u32; 2]>,
}

pub(crate) struct Demo {
    engine: Engine,
    kernel: Kernel,
    normal_bake_scale: f32,
    last_presented: Option<Instant>,
}

impl Demo {
    pub fn new(event_loop: &ActiveEventLoop, paths: &[String], profile: bool) -> Result<Self> {
        let mut images = paths
            .iter()
            .map(|path| RgbaImage::load_asset(path))
            .collect::<Result<Vec<_>>>()?;
        let normal_bake_scale = if let Some(depth) = images.get_mut(1) {
            *depth = depth.bake_depth(NORMAL_BAKE_SCALE);
            NORMAL_BAKE_SCALE
        } else {
            0.0
        };
        let textures: Vec<_> = images
            .iter()
            .enumerate()
            .map(|(slot, image)| (image, slot != 1))
            .collect();

        let mut engine = Engine::with_texture_array(
            event_loop,
            Config {
                title: "Compute cube demo".into(),
                output_binding: OUTPUT_BINDING,
                buffers: vec![
                    BufferBinding {
                        binding: FRAME_BINDING,
                        bytes: size_of::<FrameData>() as u64,
                        kind: BufferType::Uniform,
                    },
                    BufferBinding {
                        binding: STATS_BINDING,
                        bytes: size_of::<[u32; 2]>() as u64,
                        kind: BufferType::Storage,
                    },
                ],
                ..Config::default()
            },
            TextureArray {
                binding: TEXTURE_BINDING,
                sampler_binding: SAMPLER_BINDING,
                capacity: TEXTURE_CAPACITY,
                images: &textures,
            },
        )?;
        let kernel = unsafe { engine.load_compute(SHADER, "main") }?;
        if profile {
            engine.enable_gpu_timing()?;
        } else {
            println!("Vulkan device: {}", engine.device_name());
        }

        Ok(Self {
            engine,
            kernel,
            normal_bake_scale,
            last_presented: None,
        })
    }

    pub fn window(&self) -> &Window {
        self.engine.window()
    }

    pub fn pause(&mut self) {
        self.last_presented = None;
    }

    pub fn render(&mut self, camera: &Camera, settings: &Settings) -> Result<Option<FrameStats>> {
        let mut shader = None;
        let timing = self.engine.render_measured(|frame| {
            if self.last_presented.is_some() {
                shader = Some(frame.read::<[u32; 2]>(STATS_BINDING)?);
            }
            let data = FrameData {
                camera_rotation: camera.rotation.to_array(),
                camera_position: camera.position.to_array(),
                resolution: frame.extent(),
                cube_size: settings.shader.cube_size,
                relief_depth: settings.shader.relief_depth,
                max_steps: settings.engine.max_steps,
                max_distance: settings.engine.max_distance,
                pixel_size: settings.shader.pixel_size,
                normal_bake_scale: self.normal_bake_scale,
            };
            frame.upload(FRAME_BINDING, bytemuck::bytes_of(&data), 0)?;
            let [x, y] = std::array::from_fn(|axis| {
                data.resolution[axis]
                    .div_ceil(data.pixel_size)
                    .div_ceil(WORKGROUP[axis])
            });
            unsafe { frame.dispatch(&self.kernel, [x, y, 1]) }
        })?;

        Ok(timing.map(|timing| {
            let now = Instant::now();
            let interval = self.last_presented.replace(now).map(|last| now - last);
            FrameStats {
                interval,
                timing,
                shader,
            }
        }))
    }
}
