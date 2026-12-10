use std::{collections::HashSet, time::Instant};

use glam::Vec3;
use vulkano_compute::Result;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, WindowId},
};

use crate::{camera::Camera, demo::Demo, settings::Settings, tui::Dashboard};

pub(crate) fn run(settings: Settings, dashboard: Option<Dashboard>) -> Result<()> {
    let mut app = App {
        settings,
        dashboard,
        demo: None,
        camera: Camera::new(),
        held_keys: HashSet::new(),
        mouse_captured: false,
        occluded: false,
        last_redraw: Instant::now(),
        error: Ok(()),
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error
}

struct App {
    settings: Settings,
    dashboard: Option<Dashboard>,
    demo: Option<Demo>,
    camera: Camera,
    held_keys: HashSet<KeyCode>,
    mouse_captured: bool,
    occluded: bool,
    last_redraw: Instant,
    error: Result<()>,
}

impl App {
    fn capture_mouse(&mut self, capture: bool) {
        let Some(demo) = &self.demo else { return };
        let window = demo.window();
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

    fn key_event(&mut self, event: KeyEvent) {
        let PhysicalKey::Code(key) = event.physical_key else {
            return;
        };
        if event.state == ElementState::Released {
            self.held_keys.remove(&key);
            return;
        }
        self.held_keys.insert(key);
        if !event.repeat {
            match key {
                KeyCode::Escape => {
                    if let Some(dashboard) = &mut self.dashboard {
                        dashboard.request_close();
                        self.held_keys.clear();
                        self.capture_mouse(false);
                    }
                }
                KeyCode::Tab => self.capture_mouse(!self.mouse_captured),
                _ => {}
            }
        }
    }

    fn redraw(&mut self) -> Result<()> {
        let Some(demo) = &mut self.demo else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = now.duration_since(self.last_redraw).as_secs_f32().min(0.1);
        self.last_redraw = now;
        let held = |key| u8::from(self.held_keys.contains(&key)) as f32;
        self.camera.advance(
            Vec3::new(
                held(KeyCode::KeyD) - held(KeyCode::KeyA),
                held(KeyCode::Space) - held(KeyCode::ControlLeft),
                held(KeyCode::KeyS) - held(KeyCode::KeyW),
            ),
            dt,
        );
        let stats = demo.render(&self.camera, &self.settings)?;
        if let (Some(dashboard), Some(stats)) = (&mut self.dashboard, stats) {
            dashboard.log_frame(stats);
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.demo.is_none() {
            match Demo::new(
                event_loop,
                &self.settings.scene.textures,
                self.dashboard.is_some(),
            ) {
                Ok(demo) => self.demo = Some(demo),
                Err(error) => {
                    self.error = Err(error);
                    event_loop.exit();
                }
            }
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.mouse_captured
        {
            self.camera.rotate(delta);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(demo) = self.demo.as_mut().filter(|demo| demo.window().id() == id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                self.last_redraw = Instant::now();
                demo.pause();
            }
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => demo.pause(),
            WindowEvent::Focused(false) => {
                self.held_keys.clear();
                self.capture_mouse(false);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } if !self.mouse_captured => self.capture_mouse(true),
            WindowEvent::RedrawRequested if !self.occluded => {
                if let Err(error) = self.redraw() {
                    self.error = Err(error);
                    event_loop.exit();
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key_event(event),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        let window = self.demo.as_ref().map(Demo::window).filter(|window| {
            let size = window.inner_size();
            !self.occluded && size.width != 0 && size.height != 0
        });
        if let Some(dashboard) = &mut self.dashboard {
            match dashboard.tick(&mut self.settings, window.is_some()) {
                Ok(false) => {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(dashboard.next_update()))
                }
                Ok(true) => {
                    event_loop.exit();
                    return;
                }
                Err(error) => {
                    self.error = Err(error.into());
                    event_loop.exit();
                    return;
                }
            }
        }
        if let Some(window) = window {
            window.request_redraw();
        }
    }
}
