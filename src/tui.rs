use std::{
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{Extent, FrameStats, RenderSettings, SDF_COUNT, scaled_resolution};

const UPDATE_INTERVAL: Duration = Duration::from_millis(100);
const LIGHTING: &str = "Directional";
const SCENE: &str = "Crate";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Scale,
    MaxSteps,
    MaxDistance,
    Lighting,
    Scene,
}

const CONTROLS: [Control; 5] = [
    Control::Scale,
    Control::MaxSteps,
    Control::MaxDistance,
    Control::Lighting,
    Control::Scene,
];

#[derive(Default)]
struct LimitEdit {
    text: String,
    invalid: bool,
}

#[derive(Default)]
struct Metrics {
    frame: Option<f64>,
    cpu: Option<f64>,
    gpu: Option<f64>,
    sdf_steps: Option<u32>,
}

pub(crate) struct Dashboard {
    terminal: DefaultTerminal,
    next_update: Instant,
    metrics: Metrics,
    focus: Control,
    menu_open: bool,
    limit_edit: Option<LimitEdit>,
}

impl Dashboard {
    pub(crate) fn new() -> io::Result<Option<Self>> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Ok(None);
        }

        let terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
        Ok(Some(Self {
            terminal,
            next_update: Instant::now(),
            metrics: Metrics::default(),
            focus: Control::Scale,
            menu_open: false,
            limit_edit: None,
        }))
    }

    pub(crate) fn log_frame(&mut self, stats: FrameStats) {
        let ms = |value: Duration| value.as_secs_f64() * 1000.0;
        update_average(&mut self.metrics.frame, stats.interval.map(ms));
        update_average(&mut self.metrics.cpu, Some(ms(stats.timing.cpu)));
        update_average(&mut self.metrics.gpu, stats.timing.gpu.map(ms));
        self.metrics.sdf_steps = stats.sdf_steps;
    }

    pub(crate) fn next_update(&self) -> Instant {
        self.next_update
    }

    pub(crate) fn tick(
        &mut self,
        settings: &mut RenderSettings,
        window_size: Option<Extent>,
        rendering: bool,
    ) -> io::Result<bool> {
        if Instant::now() < self.next_update {
            return Ok(false);
        }

        while event::poll(Duration::ZERO)? {
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }

            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(true);
            }
            if self.limit_edit.is_some() {
                self.edit_limit(key.code, key.modifiers, settings);
                continue;
            }

            match (key.code, self.focus) {
                (KeyCode::Char('q'), _) => return Ok(true),
                (KeyCode::Esc, _) => self.menu_open = false,
                (KeyCode::Left | KeyCode::BackTab, _) => self.move_focus(-1),
                (KeyCode::Right | KeyCode::Tab, _) => self.move_focus(1),
                (KeyCode::Enter, Control::Lighting | Control::Scene) => {
                    self.menu_open = !self.menu_open;
                }
                (KeyCode::Enter, Control::MaxSteps | Control::MaxDistance) => {
                    self.limit_edit = Some(LimitEdit::default());
                }
                (KeyCode::Up, control) => control.adjust(settings, 1),
                (KeyCode::Down, control) => control.adjust(settings, -1),
                _ => {}
            }
        }

        if !rendering {
            self.metrics = Metrics::default();
        }
        self.draw(settings, window_size)?;
        self.next_update = Instant::now() + UPDATE_INTERVAL;
        Ok(false)
    }

    fn move_focus(&mut self, delta: isize) {
        let next = (self.focus as isize + delta).rem_euclid(CONTROLS.len() as isize);
        self.focus = CONTROLS[next as usize];
        self.menu_open = false;
    }

    fn edit_limit(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        settings: &mut RenderSettings,
    ) {
        let Some(edit) = &mut self.limit_edit else {
            return;
        };

        match code {
            KeyCode::Esc => self.limit_edit = None,
            KeyCode::Enter => {
                if self.focus.set_limit(settings, &edit.text) {
                    self.limit_edit = None;
                } else {
                    edit.invalid = true;
                }
            }
            KeyCode::Backspace => {
                edit.text.pop();
                edit.invalid = false;
            }
            KeyCode::Char(ch)
                if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                edit.text.push(ch);
                edit.invalid = false;
            }
            _ => {}
        }
    }

    fn control_span(&self, control: Control, label: String) -> Span<'static> {
        let text = Span::raw(label);
        if control == self.focus {
            text.style(Modifier::REVERSED)
        } else {
            text
        }
    }

    fn limit_label(&self, control: Control, name: &str, value: impl std::fmt::Display) -> String {
        if let Some(edit) = self.limit_edit.as_ref().filter(|_| self.focus == control) {
            return format!(" {name} [{}] ", edit.text);
        }
        format!(" {name} {value} ")
    }

    fn draw(&mut self, settings: &RenderSettings, window_size: Option<Extent>) -> io::Result<()> {
        let stats = &self.metrics;
        let fps = stats.frame.filter(|&ms| ms > 0.0).map(|ms| 1000.0 / ms);
        let timings = format!(
            "{} FPS  │  Frame {} ms  │  CPU {} ms  │  GPU {} ms",
            display(fps, 1),
            display(stats.frame, 2),
            display(stats.cpu, 2),
            display(stats.gpu, 2),
        );
        let sdf_count = if window_size.is_some() { SDF_COUNT } else { 0 };
        let steps = stats
            .sdf_steps
            .map_or_else(|| "—".into(), |steps| steps.to_string());
        let workload = format!("SDFs {sdf_count}  │  Center ray {steps} steps");

        let scale = settings.scale;
        let resolution = window_size
            .filter(|size| !size.contains(&0))
            .map(|size| scaled_resolution(size, scale));
        let scale_label = match resolution {
            Some([w, h]) => format!(" Scale {scale:.1}% ({w}×{h}) "),
            None => format!(" Scale {scale:.1}% "),
        };
        let distance = settings.max_distance;
        let distance_label = if (0.001..1e7).contains(&distance) {
            distance.to_string()
        } else {
            format!("{distance:e}")
        };
        let max_steps = self.limit_label(Control::MaxSteps, "Max steps", settings.max_steps);
        let max_distance = self.limit_label(Control::MaxDistance, "Max distance", distance_label);
        let lighting = format!(" Lighting ▾ {LIGHTING} ");
        let lighting_width = lighting.chars().count();

        let mut lines = vec![
            Line::from(timings),
            Line::from(workload),
            Line::from(vec![
                self.control_span(Control::Scale, scale_label),
                self.control_span(Control::MaxSteps, max_steps),
                self.control_span(Control::MaxDistance, max_distance),
            ]),
            Line::from(vec![
                self.control_span(Control::Lighting, lighting),
                self.control_span(Control::Scene, format!(" Scene ▾ {SCENE} ")),
            ]),
        ];

        if self.menu_open {
            let (padding, choice) = if self.focus == Control::Scene {
                (lighting_width, SCENE)
            } else {
                (0, LIGHTING)
            };
            lines.push(Line::from(format!("{} ✓ {choice}", " ".repeat(padding))));
        }
        let help = match &self.limit_edit {
            Some(edit) if edit.invalid && self.focus == Control::MaxSteps => {
                "Enter a positive whole number"
            }
            Some(edit) if edit.invalid => "Enter a positive finite distance",
            Some(_) => "Enter Save   Esc Cancel",
            None => "←/→ Focus   ↑/↓ Adjust   Enter Edit/open   q Quit",
        };
        lines.push(Line::from(help));

        self.terminal
            .draw(|frame| frame.render_widget(Paragraph::new(lines), frame.area()))?;
        Ok(())
    }
}

impl Control {
    fn adjust(self, settings: &mut RenderSettings, delta: i32) {
        match self {
            Self::Scale => settings.scale = (settings.scale + delta as f32).clamp(1.0, 100.0),
            Self::MaxSteps => {
                settings.max_steps = settings.max_steps.saturating_add_signed(delta).max(1)
            }
            Self::MaxDistance => {
                let distance = settings.max_distance + delta as f32;
                if distance > 0.0 && distance.is_finite() {
                    settings.max_distance = distance;
                }
            }
            Self::Lighting | Self::Scene => {}
        }
    }

    fn set_limit(self, settings: &mut RenderSettings, input: &str) -> bool {
        match self {
            Self::MaxSteps => {
                let Some(steps) = input.parse::<u32>().ok().filter(|&steps| steps > 0) else {
                    return false;
                };
                settings.max_steps = steps;
            }
            Self::MaxDistance => {
                let Some(distance) = input
                    .parse::<f32>()
                    .ok()
                    .filter(|&distance| distance > 0.0 && distance.is_finite())
                else {
                    return false;
                };
                settings.max_distance = distance;
            }
            _ => return false,
        }
        true
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn update_average(average: &mut Option<f64>, sample: Option<f64>) {
    if let Some(value) = sample {
        *average = Some(average.map_or(value, |old| old * 0.9 + value * 0.1));
    }
}

fn display(value: Option<f64>, precision: usize) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{value:.precision$}"))
}
