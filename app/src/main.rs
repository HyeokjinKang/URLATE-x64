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
mod platform;
mod screens;
mod script;
mod settings;
mod sounds;
mod ui;

use app::Start;
use args::Args;

fn main() {
    let start = Start::new(Args::parse(std::env::args().skip(1)));
    let window = start.args.window;
    let is_fullscreen = window.is_none() && start.device.is_fullscreen;
    if let Err(error) = platform::window::run("URLATE", window, is_fullscreen, move |remote| app::run(remote, start)) {
        platform::alert(&error.to_string());
    }
}
