//! Self test: a text file with one command per line that drives the game without a player.
//!
//! `wait <ms>`, `key <vk>`, `down <vk>`, `up <vk>`, `at <x> <y>` and `click <x> <y>` in shares of the
//! window, `press` and `release` for the left button, `move <x> <y>` for the captured mouse, `wheel <notches>`,
//! `shot <file>`, `stats`, `quit`

use crate::platform::window::{Button, Input};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Wait(f64),
    Input(Input),
    /// Pointer position in shares of the window
    At(f32, f32),
    Shot(PathBuf),
    Stats,
    Quit,
}

#[derive(Debug, Default)]
pub struct Script {
    commands: VecDeque<Command>,
    until: f64,
}

impl Script {
    pub fn read(path: &Path) -> Option<Self> {
        Some(Self::parse(&std::fs::read_to_string(path).ok()?))
    }

    fn parse(text: &str) -> Self {
        let mut commands = VecDeque::new();
        for line in text.lines() {
            let mut words = line.split_whitespace();
            let Some(name) = words.next() else { continue };
            let rest: Vec<&str> = words.collect();
            let number = |i: usize| rest.get(i).and_then(|word| word.parse::<f64>().ok()).unwrap_or(0.0);
            let vk = rest.first().and_then(|word| {
                word.strip_prefix("0x").map_or_else(|| word.parse().ok(), |hex| u16::from_str_radix(hex, 16).ok())
            });
            let vk = vk.unwrap_or(0);
            let key = |is_down| Command::Input(Input::Key { vk, is_down, is_repeat: false });
            let button = |is_down| Command::Input(Input::Button { button: Button::Left, is_down });
            match name {
                "wait" => commands.push_back(Command::Wait(number(0))),
                "key" => commands.extend([key(true), Command::Wait(30.0), key(false)]),
                "down" => commands.push_back(key(true)),
                "up" => commands.push_back(key(false)),
                "at" => commands.push_back(Command::At(number(0) as f32, number(1) as f32)),
                "click" => commands.extend([
                    Command::At(number(0) as f32, number(1) as f32),
                    Command::Wait(30.0),
                    button(true),
                    Command::Wait(30.0),
                    button(false),
                ]),
                "press" => commands.push_back(button(true)),
                "release" => commands.push_back(button(false)),
                "move" => commands.push_back(Command::Input(Input::Move { x: number(0), y: number(1) })),
                "wheel" => commands.push_back(Command::Input(Input::Wheel { notches: number(0) as f32 })),
                "shot" => commands.extend(rest.first().map(|path| Command::Shot(PathBuf::from(path)))),
                "stats" => commands.push_back(Command::Stats),
                "quit" => commands.push_back(Command::Quit),
                _ => {}
            }
        }
        Self { commands, until: 0.0 }
    }

    /// Next command that is due.
    pub fn next(&mut self, now: f64) -> Option<Command> {
        if now < self.until {
            return None;
        }
        match self.commands.pop_front()? {
            Command::Wait(ms) => {
                self.until = now + ms;
                None
            }
            command => Some(command),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_in_order() {
        let mut script = Script::parse("at 0.5 0.25\nwait 100\n\nkey 0x0D\nquit");
        assert_eq!(script.next(0.0), Some(Command::At(0.5, 0.25)));
        assert_eq!(script.next(0.0), None);
        assert_eq!(script.next(99.0), None);
        let down = Command::Input(Input::Key { vk: 13, is_down: true, is_repeat: false });
        assert_eq!(script.next(100.0), Some(down));
    }
}
