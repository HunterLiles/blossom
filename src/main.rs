mod camera;
mod tui;

use std::{
    collections::HashSet,
    mem::{offset_of, size_of},
    time::{Duration, Instant},
};

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use vulkano_compute::{
    BufferBinding, BufferType, Config, Engine, Extent, FrameTiming, Kernel, Result, TextureBinding,
    assets::MaterialTextures,
};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, WindowId},
};

use camera::Camera;
use tui::Dashboard;

const CUBE_SIZE: f32 = 1.5;
const RELIEF_DEPTH: f32 = 0.075;
const SDF_COUNT: usize = 1;
const SDF_STEPS_BINDING: u32 = 4;
const DEFAULT_SCALE: f32 = 37.5;

struct RenderSettings {
    scale: f32,
    max_steps: u32,
    max_distance: f32,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            scale: DEFAULT_SCALE,
            max_steps: 80,
            max_distance: 80.0,
        }
    }
}

fn scaled_resolution(window_size: Extent, scale: f32) -> Extent {
    window_size.map(|axis| ((axis as f32 * scale / 100.0).round() as u32).max(1))
}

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
    relief_bounds: [f32; 2],
}

const _: () = {
    assert!(size_of::<FrameData>() == 60);
    assert!(offset_of!(FrameData, camera_position) == 16);
    assert!(offset_of!(FrameData, resolution) == 28);
    assert!(offset_of!(FrameData, cube_size) == 36);
    assert!(offset_of!(FrameData, relief_depth) == 40);
    assert!(offset_of!(FrameData, max_steps) == 44);
    assert!(offset_of!(FrameData, max_distance) == 48);
    assert!(offset_of!(FrameData, relief_bounds) == 52);
};

struct FrameStats {
    interval: Option<Duration>,
    timing: FrameTiming,
    sdf_steps: Option<u32>,
}

struct Demo {
    engine: Engine,
    kernel: Kernel,
    camera: Camera,
    relief_bounds: [f32; 2],
    held_keys: HashSet<KeyCode>,
    mouse_captured: bool,
    last_redraw: Instant,
    last_presented: Option<Instant>,
    steps_ready: bool,
    occluded: bool,
}

impl Demo {
    fn new(event_loop: &ActiveEventLoop, profile: bool) -> Result<Self> {
        let material = MaterialTextures::load(
            "assets/crate.png",
            "assets/crate-depth.png",
            [CUBE_SIZE; 2],
            RELIEF_DEPTH,
        )?;

        let textures = [
            TextureBinding {
                binding: 2,
                image: &material.albedo,
                srgb: true,
                linear_filter: false,
            },
            TextureBinding {
                binding: 3,
                image: &material.relief,
                srgb: false,
                linear_filter: true,
            },
        ];

        let mut engine = Engine::with_texture_bindings(
            event_loop,
            Config {
                title: "Compute cube demo".into(),
                buffers: vec![
                    BufferBinding {
                        binding: 1,
                        bytes: size_of::<FrameData>() as u64,
                        kind: BufferType::Uniform,
                    },
                    BufferBinding {
                        binding: SDF_STEPS_BINDING,
                        bytes: size_of::<u32>() as u64,
                        kind: BufferType::Storage,
                    },
                ],
                ..Config::default()
            },
            &textures,
        )?;

        let spirv = include_bytes!(concat!(env!("OUT_DIR"), "/raymarcher.spv"));
        let kernel = unsafe { engine.load_compute(spirv, "main") }?;
        if profile {
            engine.enable_gpu_timing()?;
        } else {
            println!("Vulkan device: {}", engine.device_name());
        }

        Ok(Self {
            engine,
            kernel,
            camera: Camera::new(),
            relief_bounds: material.relief_bounds,
            held_keys: HashSet::new(),
            mouse_captured: false,
            last_redraw: Instant::now(),
            last_presented: None,
            steps_ready: false,
            occluded: false,
        })
    }

    fn capture_mouse(&mut self, capture: bool) {
        let window = self.engine.window();
        self.mouse_captured = if capture {
            window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok()
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            false
        };
        window.set_cursor_visible(!self.mouse_captured);
    }

    fn key_event(&mut self, event_loop: &ActiveEventLoop, event: KeyEvent, scale: &mut f32) {
        let PhysicalKey::Code(key) = event.physical_key else {
            return;
        };

        if event.state == ElementState::Released {
            self.held_keys.remove(&key);
            return;
        }
        self.held_keys.insert(key);
        if event.repeat {
            return;
        }

        match key {
            KeyCode::Escape => event_loop.exit(),
            KeyCode::Tab => self.capture_mouse(!self.mouse_captured),
            KeyCode::Digit1 => *scale = 25.0,
            KeyCode::Digit2 => *scale = DEFAULT_SCALE,
            KeyCode::Digit3 => *scale = 75.0,
            _ => {}
        }
    }

    fn render(&mut self, settings: &RenderSettings) -> Result<Option<FrameStats>> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_redraw).as_secs_f32().min(0.1);
        self.last_redraw = now;

        let held = |key| u8::from(self.held_keys.contains(&key)) as f32;
        let axes = Vec3::new(
            held(KeyCode::KeyD) - held(KeyCode::KeyA),
            held(KeyCode::Space) - held(KeyCode::ControlLeft),
            held(KeyCode::KeyS) - held(KeyCode::KeyW),
        );
        self.camera.advance(axes, dt);

        let resolution =
            scaled_resolution(self.engine.window().inner_size().into(), settings.scale);
        self.engine.set_render_size(resolution)?;

        let mut sdf_steps = None;
        let timing = self.engine.render_measured(|frame| {
            if self.steps_ready {
                sdf_steps = Some(frame.read::<u32>(SDF_STEPS_BINDING)?);
            }

            let data = FrameData {
                camera_rotation: self.camera.rotation.to_array(),
                camera_position: self.camera.position.to_array(),
                resolution: frame.render_size(),
                cube_size: CUBE_SIZE,
                relief_depth: RELIEF_DEPTH,
                max_steps: settings.max_steps,
                max_distance: settings.max_distance,
                relief_bounds: self.relief_bounds,
            };

            frame.upload(1, bytemuck::bytes_of(&data), 0)?;
            // The Slang kernel uses 8x8 groups and bounds-checks each pixel.
            unsafe { frame.dispatch_image(&self.kernel, [8, 8]) }
        })?;

        self.steps_ready = timing.is_some();
        Ok(timing.map(|timing| {
            let now = Instant::now();
            let interval = self.last_presented.replace(now).map(|last| now - last);
            FrameStats {
                interval,
                timing,
                sdf_steps,
            }
        }))
    }
}

struct App {
    demo: Option<Demo>,
    dashboard: Option<Dashboard>,
    settings: RenderSettings,
    error: Result<()>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.demo.is_none() {
            match Demo::new(event_loop, self.dashboard.is_some()) {
                Ok(demo) => self.demo = Some(demo),
                Err(error) => {
                    self.error = Err(error);
                    event_loop.exit();
                }
            }
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let DeviceEvent::MouseMotion { delta } = event else {
            return;
        };
        if let Some(demo) = self.demo.as_mut().filter(|demo| demo.mouse_captured) {
            demo.camera.rotate(delta);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(demo) = self
            .demo
            .as_mut()
            .filter(|demo| demo.engine.window().id() == id)
        else {
            return;
        };

        let result = match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                Ok(())
            }
            WindowEvent::Occluded(occluded) => {
                demo.occluded = occluded;
                demo.last_redraw = Instant::now();
                demo.last_presented = None;
                Ok(())
            }
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                demo.last_presented = None;
                Ok(())
            }
            WindowEvent::Focused(false) => {
                demo.held_keys.clear();
                demo.capture_mouse(false);
                Ok(())
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } if !demo.mouse_captured => {
                demo.capture_mouse(true);
                Ok(())
            }
            WindowEvent::RedrawRequested if !demo.occluded => {
                demo.render(&self.settings).map(|stats| {
                    if let (Some(dashboard), Some(stats)) = (&mut self.dashboard, stats) {
                        dashboard.log_frame(stats);
                    }
                })
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                demo.key_event(event_loop, event, &mut self.settings.scale);
                Ok(())
            }
            _ => Ok(()),
        };

        if let Err(error) = result {
            self.error = Err(error);
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }

        let window = self.demo.as_ref().map(|demo| demo.engine.window());
        let size = window.map(|window| Extent::from(window.inner_size()));
        let drawable = size.is_some_and(|size| !size.contains(&0));
        let rendering = drawable && self.demo.as_ref().is_some_and(|demo| !demo.occluded);
        if let Some(dashboard) = &mut self.dashboard {
            match dashboard.tick(&mut self.settings, size, rendering) {
                Ok(true) => {
                    event_loop.exit();
                    return;
                }
                Ok(false) => {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(dashboard.next_update()))
                }
                Err(error) => {
                    self.error = Err(error.into());
                    event_loop.exit();
                    return;
                }
            }
        }

        if let Some(window) = window.filter(|_| rendering) {
            window.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    let mut app = App {
        demo: None,
        dashboard: Dashboard::new()?,
        settings: RenderSettings::default(),
        error: Ok(()),
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error
}
