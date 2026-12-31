//! Pages that measure the delay of the sound and set the one of the picture.

use super::options::{ROW_VH, draw_card, draw_row};
use super::{Go, View, page};
use crate::app::Game;
use crate::gfx::{Color, Rect, WHITE};
use crate::keys;
use crate::music::Side;
use crate::platform::window::{Button, Input, Stamped};
use crate::ui::controls::{At, DARK, INK, Kind as ButtonKind, button_in, icon_button};
use crate::ui::{heading, text};
use std::f32::consts::{PI, TAU};

const BEAT_MS: f64 = 60_000.0 / 110.0;
/// Taps that are averaged
const TAPS: usize = 10;
/// Taps this far apart are not of the same try
const TAP_SPREAD_MS: f64 = 50.0;
const NEAR_MS: f64 = 25.0;
const TIMINGS_MS: [i32; 3] = [-50, 0, 50];
const RATE_STEP: f64 = 0.1;
const MAX_RATE: f64 = 2.0;
const PAPER: Color = Color::rgb(0xF5F5F5);
const LABEL: Color = Color::rgb(0x606060);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Offset,
    Visual,
}

pub struct Sync {
    kind: Kind,
    rate: f64,
    taps: Vec<f64>,
    is_pressed: bool,
    tap_area: Rect,
}

/// Distance to the nearest beat, counted as late for the first two thirds after it.
fn beat_offset(song_ms: f64, rate: f64) -> f64 {
    let since = song_ms.rem_euclid(BEAT_MS);
    let offset = if since <= BEAT_MS / 1.5 { since } else { since - BEAT_MS };
    offset / rate
}

/// Average after another tap, in whole ms.
fn tap(taps: &mut Vec<f64>, offset: f64) -> f64 {
    if taps.last().is_some_and(|last| last - offset >= TAP_SPREAD_MS || last + offset <= -TAP_SPREAD_MS) {
        taps.clear();
    }
    taps.push(offset.trunc());
    let recent = &taps[taps.len().saturating_sub(TAPS)..];
    (recent.iter().sum::<f64>() / recent.len() as f64).trunc() + 0.0
}

impl Sync {
    pub fn new(_game: &Game, kind: Kind) -> Self {
        Self { kind, rate: 1.0, taps: Vec::new(), is_pressed: false, tap_area: Rect::default() }
    }

    fn value(&self, game: &mut Game) -> f64 {
        *self.value_of(game)
    }

    fn value_of<'a>(&self, game: &'a mut Game) -> &'a mut f64 {
        match self.kind {
            Kind::Offset => &mut game.device.sound_offset,
            Kind::Visual => &mut game.device.display_offset,
        }
    }

    fn step(&self, game: &mut Game, by: f64) {
        *self.value_of(game) += by;
        game.save_soon();
    }

    fn set_rate(&mut self, game: &mut Game, rate: f64) {
        self.rate = ((rate * 10.0).round() / 10.0).clamp(RATE_STEP, MAX_RATE);
        game.music.set_side_rate(&game.audio, self.rate);
    }

    /* ---- Preview ------------------------------------------------------------------- */

    fn draw_preview(&self, game: &mut Game, song_ms: Option<f64>) {
        let u = game.u;
        let area = Rect::new(u.vw(5.0), u.vh(16.0), u.vw(52.8), u.vh(43.95));
        draw_card(game, area);
        let left = area.x + u.vw(2.2);
        let width = area.w - u.vw(4.4);
        let plain = text(500, u.vh(2.4), INK);
        let (parts, note) = match self.kind {
            Kind::Offset => (
                ["offset_description_before", "offset_description_strong", "offset_description_after"].as_slice(),
                "offset_sub_description",
            ),
            Kind::Visual => (
                ["", "visual_sync_description_strong", "visual_sync_description_after"].as_slice(),
                "visual_sync_sub_description",
            ),
        };
        let mut x = left;
        let y = area.y + u.vh(4.04);
        for (i, part) in parts.iter().enumerate().filter(|(_, part)| !part.is_empty()) {
            let label = game.lang.get(part).to_owned();
            x += game.write(&label, x, y, &plain.weight(if i == 1 { 700 } else { 500 }));
        }
        game.say(note, left, area.y + u.vh(7.24), &text(500, u.vh(1.6), Color::rgb(0x9B9B9B)));
        let line = u.px(1.0).max(1.0);
        game.canvas.rect(Rect::new(left, area.y + u.vh(9.6), width, line), Color::rgb(0xEFEFEF));
        let canvas = Rect::new(left, area.y + u.vh(12.33), width, width / 3.0);
        game.canvas.round_rect(canvas, 10.0 * u.px(1.0), PAPER);
        match self.kind {
            Kind::Offset => self.draw_circles(game, canvas, song_ms),
            Kind::Visual => self.draw_note(game, canvas, song_ms.unwrap_or(0.0)),
        }
    }

    fn draw_circles(&self, game: &mut Game, area: Rect, song_ms: Option<f64>) {
        let remain = song_ms.map(|at| beat_offset(at, self.rate));
        let is_near = |ms: f64| remain.is_some_and(|remain| (remain - ms).abs() <= NEAR_MS);
        let y = area.y + area.h * 0.42;
        let radius = area.h * 0.26;
        let offset = self.value(game);
        let names = ["input", "offset"].map(|key| game.lang.get(key).to_owned());
        let left = area.x + area.w * 0.28;
        draw_circle(game, area, left - radius * 1.2, y, radius, self.is_pressed, &names[0]);
        draw_circle(game, area, left + radius * 1.2, y, radius, is_near(offset), &names[1]);
        let radius = area.h * 0.09;
        for (i, ms) in TIMINGS_MS.into_iter().enumerate() {
            let x = area.x + area.w * 0.72 + (i as f32 - 1.0) * radius * 3.6;
            draw_circle(game, area, x, y, radius, is_near(f64::from(ms)), &format!("{ms}ms"));
        }
    }

    /// One note every two beats, ahead of the song by the chosen time.
    fn draw_note(&self, game: &mut Game, area: Rect, song_ms: f64) {
        let shown_ms = song_ms + self.value(game) * self.rate;
        let progress = (shown_ms.rem_euclid(BEAT_MS * 2.0) / (BEAT_MS * 2.0)) as f32;
        let (x, y) = (area.cx(), area.cy());
        let radius = area.h * 0.2;
        let width = (radius * 0.12).max(2.0);
        game.canvas.arc(x, y, radius, width, -PI / 2.0, TAU * progress, DARK);
        game.canvas.circle(x, y, radius * progress, DARK);
        game.canvas.circle(x, y, radius, DARK.alpha(0.2 * (progress * 2.0).min(1.0)));
    }

    /* ---- Controls -------------------------------------------------------------------- */

    fn draw_controls(&mut self, game: &mut Game) {
        let u = game.u;
        let area = Rect::new(u.vw(59.8), u.vh(16.0), u.vw(35.2), u.vh(41.4));
        draw_card(game, area);
        let left = area.x + u.vw(2.2);
        let right = area.right() - u.vw(2.2);
        let radius = 10.0 * u.px(1.0);

        let value = self.value(game);
        self.tap_area = Rect::new(left, area.y + u.vh(3.9), right - left, u.vh(13.0));
        game.canvas.shadow(self.tap_area, radius, u.vh(1.0), Color::rgb(0x323232).alpha(0.25));
        game.canvas.round_rect(self.tap_area, radius, DARK);
        let label = if self.kind == Kind::Offset && value == 0.0 { "TAP".into() } else { format!("{value}ms") };
        let style = heading(700, u.vh(5.0), WHITE).center();
        game.write(&label, self.tap_area.cx(), self.tap_area.cy(), &style);
        if self.kind == Kind::Offset {
            game.ui.is_hot(self.tap_area);
        }

        let size = u.vh(4.8);
        let gap = u.vw(0.6);
        let y = area.y + u.vh(17.9);
        let (name, step) = if self.kind == Kind::Offset { ("offset", 5.0) } else { ("sync", 10.0) };
        let at = draw_row(game, left, right, y, name);
        if icon_button(game, "sync plus", at, "plus", false) {
            self.step(game, step);
        }
        if icon_button(game, "sync minus", At { right: at.right - size - gap, ..at }, "minus", false) {
            self.step(game, -step);
        }
        let at = draw_row(game, left, right, y + u.vh(ROW_VH), "speed");
        if icon_button(game, "rate plus", at, "plus", false) {
            self.set_rate(game, self.rate + RATE_STEP);
        }
        let middle = at.right - size - gap - u.vw(2.0);
        game.write(&format!("{}x", self.rate), middle, at.cy, &text(700, u.vh(1.8), INK).center());
        let minus = At { right: at.right - size - gap * 2.0 - u.vw(4.0), ..at };
        if icon_button(game, "rate minus", minus, "minus", false) {
            self.set_rate(game, self.rate - RATE_STEP);
        }
        let reset = Rect::new(left, y + u.vh(ROW_VH * 2.0 + 1.6), right - left, size);
        let label = game.lang.get("reset").to_owned();
        if button_in(game, "sync reset", reset, &label, ButtonKind::Danger) {
            *self.value_of(game) = 0.0;
            self.taps.clear();
            game.save_soon();
        }
    }
}

fn draw_circle(game: &mut Game, area: Rect, x: f32, y: f32, radius: f32, is_filled: bool, label: &str) {
    game.canvas.circle(x, y, radius, if is_filled { DARK } else { WHITE });
    game.canvas.ring(x, y, radius, (area.h * 0.01).max(1.5), DARK);
    let style = text(600, area.h * 0.06, LABEL).center();
    game.write(label, x, y + radius + area.h * 0.1, &style);
}

impl View for Sync {
    fn open(&mut self, game: &mut Game) {
        game.music.open_side(&game.audio, game.now, Side::Sync);
    }

    fn close(&mut self, game: &mut Game) {
        game.music.close_side(&game.audio, game.now);
        game.save_soon();
    }

    fn on_input(&mut self, game: &mut Game, stamped: &Stamped) {
        let is_down = match stamped.input {
            Input::Key { vk: keys::ESCAPE, .. } | Input::Key { is_repeat: true, .. } => return,
            Input::Key { is_down, .. } => is_down,
            Input::Button { button: Button::Left, is_down: true } => {
                let is_over = game.ui.pointer.is_some_and(|(x, y)| self.tap_area.contains(x, y));
                if !is_over {
                    return;
                }
                true
            }
            Input::Button { is_down: false, .. } | Input::Focus(false) => false,
            _ => return,
        };
        if self.kind == Kind::Visual {
            return;
        }
        self.is_pressed = is_down;
        if is_down && let Some(song_ms) = game.music.side_position(&game.audio, stamped.at_ms) {
            game.device.sound_offset = tap(&mut self.taps, beat_offset(song_ms, self.rate));
        }
    }

    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, Some("backgrounds/decorations-option"));
        page::title(game, if self.kind == Kind::Offset { "offset_setting" } else { "visual_sync_setting" });
        if self.kind == Kind::Visual {
            for (vk, step) in [(keys::UP, 1.0), (keys::DOWN, -1.0)] {
                if game.ui.is_key_or_repeat(vk) {
                    self.step(game, step);
                }
            }
        }
        let song_ms = game.music.side_position(&game.audio, game.now);
        self.draw_preview(game, song_ms);
        self.draw_controls(game);
        page::close(game, false).then_some(Go::Back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_from_the_nearest_beat() {
        assert!((beat_offset(BEAT_MS * 3.0 + 20.0, 1.0) - 20.0).abs() < 1e-6);
        assert!((beat_offset(BEAT_MS * 3.0 - 20.0, 1.0) + 20.0).abs() < 1e-6);
        assert!((beat_offset(BEAT_MS + 20.0, 0.5) - 40.0).abs() < 1e-6);
    }

    #[test]
    fn averages_the_last_taps() {
        let mut taps = Vec::new();
        assert_eq!(tap(&mut taps, 30.9), 30.0);
        assert_eq!(tap(&mut taps, 41.0), 35.0);
        assert_eq!(tap(&mut taps, -20.0), -20.0);
        for _ in 0..12 {
            tap(&mut taps, 10.0);
        }
        assert_eq!(tap(&mut taps, 10.0), 10.0);
    }
}
