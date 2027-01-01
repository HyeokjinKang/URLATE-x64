//! URLATE for Windows.

#![windows_subsystem = "windows"]

mod account;
mod app;
mod args;
mod audio;
mod game;
mod gfx;
mod keys;
mod lang;
mod library;
mod music;
mod net;
mod numbers;
mod online;
mod platform;
mod screens;
mod script;
mod settings;
mod sounds;
mod ui;
mod updates;

use app::Start;
use args::Args;
use platform::display::ScreenMode;

fn main() {
    std::panic::set_hook(Box::new(|panic| platform::alert(&format!("URLATE has stopped.\n\n{panic}"))));
    let args = Args::parse(std::env::args().skip(1));
    if args.data.is_none() && platform::window::raise_other() {
        return;
    }
    let start = Start::new(args);
    let window = start.args.window;
    let mut screen = start.device.screen();
    if window.is_some() {
        screen.mode = ScreenMode::Window;
    }
    if let Err(error) = platform::window::run("URLATE", window, screen, move |remote| app::run(remote, start)) {
        platform::alert(&error.to_string());
    }
}
