use std::{
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

use ratatui::{
    DefaultTerminal,
    crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    layout::Constraint,
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};

use crate::{demo::FrameStats, settings::Settings};

const UPDATE_INTERVAL: Duration = Duration::from_millis(100);
const FIELDS: [(&str, &str, &str); 5] = [
    ("engine", "max_steps", "Max steps"),
    ("engine", "max_distance", "Max distance"),
    ("shader", "cube_size", "Cube size"),
    ("shader", "relief_depth", "Relief"),
    ("shader", "pixel_size", "Pixel size"),
];

pub(crate) struct Dashboard {
    terminal: DefaultTerminal,
    next_update: Instant,
    time: [Option<f64>; 3],
    shader: Option<[u32; 2]>,
    focus: usize,
    edit: Option<String>,
    error: Option<String>,
    confirming_close: bool,
}

impl Dashboard {
    pub fn new() -> io::Result<Option<Self>> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Ok(None);
        }
        let terminal = ratatui::try_init().inspect_err(|_| ratatui::restore())?;
        Ok(Some(Self {
            terminal,
            next_update: Instant::now(),
            time: [None; 3],
            shader: None,
            focus: 0,
            edit: None,
            error: None,
            confirming_close: false,
        }))
    }

    pub fn log_frame(&mut self, stats: FrameStats) {
        let values = [stats.interval, Some(stats.timing.cpu), stats.timing.gpu];
        for (average, sample) in self.time.iter_mut().zip(values) {
            if let Some(sample) = sample {
                let ms = sample.as_secs_f64() * 1000.0;
                *average = Some(average.map_or(ms, |old| old * 0.9 + ms * 0.1));
            }
        }
        self.shader = stats.shader;
    }

    pub fn next_update(&self) -> Instant {
        self.next_update
    }

    pub fn request_close(&mut self) {
        self.confirming_close = true;
    }

    pub fn tick(&mut self, settings: &mut Settings, rendering: bool) -> io::Result<bool> {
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

            if self.confirming_close {
                if key.kind == KeyEventKind::Press {
                    match key.code {
                        KeyCode::Enter | KeyCode::Char('y' | 'Y') => return Ok(true),
                        KeyCode::Esc | KeyCode::Char('n' | 'N') => self.confirming_close = false,
                        _ => {}
                    }
                }
                continue;
            }

            self.error = None;
            if let Some(input) = &mut self.edit {
                match key.code {
                    KeyCode::Esc => self.edit = None,
                    KeyCode::Enter => {
                        let (section, field, _) = FIELDS[self.focus];
                        match settings.edit(section, field, input) {
                            Ok(()) => self.edit = None,
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    }
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    KeyCode::Char(ch)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        input.push(ch)
                    }
                    _ => {}
                }
                continue;
            }

            match key.code {
                KeyCode::Char('q') => return Ok(true),
                KeyCode::Esc if key.kind == KeyEventKind::Press => self.request_close(),
                KeyCode::Left | KeyCode::BackTab => {
                    self.focus = (self.focus + FIELDS.len() - 1) % FIELDS.len()
                }
                KeyCode::Right | KeyCode::Tab => self.focus = (self.focus + 1) % FIELDS.len(),
                KeyCode::Enter => self.edit = Some(String::new()),
                KeyCode::Char('r') => {
                    self.error = settings.reload().err().map(|error| error.to_string())
                }
                _ => {}
            }
        }

        if !rendering {
            self.time = [None; 3];
            self.shader = None;
        }
        self.draw(settings)?;
        self.next_update = Instant::now() + UPDATE_INTERVAL;
        Ok(false)
    }

    fn draw(&mut self, settings: &Settings) -> io::Result<()> {
        let [frame, cpu, gpu] = self.time;
        let fps = frame.filter(|&ms| ms > 0.0).map(|ms| 1000.0 / ms);
        let display = |value: Option<f64>| value.map_or_else(|| "—".into(), |n| format!("{n:.2}"));
        let [steps, sdfs] = self.shader.map_or(["—".into(), "—".into()], |stats| {
            stats.map(|n| n.to_string())
        });
        let stats = format!(
            "{} FPS  │  Frame {} ms  │  CPU {} ms  │  GPU {} ms  │  Center {steps} steps  │  {sdfs} SDFs",
            display(fps),
            display(frame),
            display(cpu),
            display(gpu)
        );
        let field = |index| {
            let (section, key, label) = FIELDS[index];
            let value = if self.focus == index
                && let Some(input) = &self.edit
            {
                format!("[{input}]")
            } else {
                settings.value(section, key)
            };
            let span = Span::raw(format!(" {label} {value} "));
            if self.focus == index {
                span.style(Modifier::REVERSED)
            } else {
                span
            }
        };
        let mut engine = vec![Span::raw("Engine  ")];
        engine.extend((0..2).map(field));
        let mut shader = vec![Span::raw("Shader  ")];
        shader.extend((2..FIELDS.len()).map(field));
        let help = self.error.as_deref().unwrap_or(if self.edit.is_some() {
            "Enter Save  Esc Cancel"
        } else {
            "←/→ Select  Enter Edit  r Reload  q Quit"
        });
        let lines = vec![
            Line::from(stats),
            Line::from(engine),
            Line::from(shader),
            Line::from(help),
        ];
        self.terminal.draw(|frame| {
            frame.render_widget(Paragraph::new(lines), frame.area());
            if self.confirming_close {
                let area = frame
                    .area()
                    .centered(Constraint::Length(32), Constraint::Length(4));
                frame.render_widget(Clear, area);
                frame.render_widget(
                    Paragraph::new("Close the engine?\nEnter Yes  Esc No")
                        .centered()
                        .block(Block::bordered()),
                    area,
                );
            }
        })?;
        Ok(())
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}
