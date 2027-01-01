//! Self test: a text file with one command per line that drives the game without a player.
//!
//! `wait <ms>`, `await <screen> <ms>`, `key <vk>`, `down <vk>`, `up <vk>`, `at <x> <y>` and `click <x> <y>` in shares of the
//! window, `press` and `release` for the left button, `move <x> <y>` for the captured mouse, `wheel <notches>`, `type <text>`,
//! `shot <file>`, `stats`, `quit`

use crate::platform::window::{Button, Input};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Wait(f64),
    /// What the report of the screen starts with, and the longest time until then
    Await(String, f64),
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
    limit: Option<f64>,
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
                "await" => commands.extend(rest.first().map(|word| Command::Await(word.to_string(), number(1)))),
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
                "type" => {
                    let text = line.trim_start().strip_prefix("type ").unwrap_or_default();
                    commands.extend(text.chars().map(|letter| Command::Input(Input::Char(letter))));
                }
                "shot" => commands.extend(rest.first().map(|path| Command::Shot(PathBuf::from(path)))),
                "stats" => commands.push_back(Command::Stats),
                "quit" => commands.push_back(Command::Quit),
                _ => {}
            }
        }
        Self { commands, ..Self::default() }
    }

    /// Next command that is due. Gives up when the screen it waits for does not come.
    pub fn next(&mut self, now: f64, report: impl FnOnce() -> String) -> Option<Command> {
        if now < self.until {
            return None;
        }
        if let Some(Command::Await(screen, ms)) = self.commands.front() {
            let limit = *self.limit.get_or_insert(now + ms);
            if report().starts_with(screen) {
                self.commands.pop_front();
                self.limit = None;
            } else if now >= limit {
                println!("no {screen}");
                self.commands.clear();
                return Some(Command::Quit);
            }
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
        let mut next = |now| script.next(now, String::new);
        assert_eq!(next(0.0), Some(Command::At(0.5, 0.25)));
        assert_eq!(next(0.0), None);
        assert_eq!(next(99.0), None);
        let down = Command::Input(Input::Key { vk: 13, is_down: true, is_repeat: false });
        assert_eq!(next(100.0), Some(down));
    }

    #[test]
    fn waits_for_a_screen() {
        let mut script = Script::parse("await ready 50\nstats\nawait score 50\nstats");
        assert_eq!(script.next(0.0, || "loading".into()), None);
        assert_eq!(script.next(40.0, || "ready".into()), None);
        assert_eq!(script.next(40.0, || "ready".into()), Some(Command::Stats));
        assert_eq!(script.next(100.0, || "playing".into()), None);
        assert_eq!(script.next(150.0, || "playing".into()), Some(Command::Quit));
        assert_eq!(script.next(150.0, || "playing".into()), None);
    }
}
