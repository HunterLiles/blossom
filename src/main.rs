mod camera;
mod demo;
mod settings;
mod tui;
mod window;

use settings::Settings;
use tui::Dashboard;
use vulkano_compute::Result;

fn main() -> Result<()> {
    window::run(Settings::load()?, Dashboard::new()?)
}
