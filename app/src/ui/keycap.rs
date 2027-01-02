//! Keys as they are shown next to what they do.

use crate::app::Game;
use crate::gfx::{Color, Family, Rect, Style, WHITE};

/// In heights of the letters
const HEIGHT: f32 = 1.8;
const MIN_WIDTH: f32 = 2.7;
const PAD: f32 = 0.55;
const RADIUS: f32 = 10.0;
/// Key in the texts of the interface
const SHIFT: &str = "Shift";

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub size: f32,
    pub ink: Color,
    pub line: Color,
}

impl Look {
    pub fn gray(size: f32) -> Self {
        Self { size, ink: Color::rgb(0x9B9B9B), line: Color::rgb(0xCCCCCC) }
    }

    /// For dark backgrounds
    pub fn light(size: f32) -> Self {
        Self { size, ink: WHITE.alpha(0.8), line: WHITE.alpha(0.6) }
    }

    pub fn height(&self) -> f32 {
        self.size * HEIGHT
    }

    fn style(&self) -> Style {
        Style::new(Family::Montserrat, 600, self.size, self.ink).center()
    }
}

pub fn key_width(game: &mut Game, name: &str, look: Look) -> f32 {
    let width = game.fonts.measure(name, &look.style()) + look.size * PAD * 2.0;
    width.max(look.size * MIN_WIDTH)
}

/// Draw a key with its left edge at `x` and return its width.
pub fn key(game: &mut Game, name: &str, x: f32, cy: f32, look: Look) -> f32 {
    let width = key_width(game, name, look);
    let area = Rect::new(x, cy - look.height() / 2.0, width, look.height());
    let px = game.u.px(1.0);
    game.canvas.border(area, (RADIUS * px).min(area.h / 2.0), px.max(1.0), look.line);
    game.write(name, area.cx(), cy, &look.style());
    width
}

/// Write a text of the interface with its Shift as a key, and return its width.
pub fn say_with_shift(game: &mut Game, name: &str, x: f32, cy: f32, style: &Style, look: Look) -> f32 {
    let line = game.lang.get(name).to_owned();
    let Some((before, after)) = line.split_once(SHIFT) else { return game.write(&line, x, cy, style) };
    let mut end = x;
    for (i, part) in [before, after].into_iter().enumerate() {
        if i == 1 {
            end += key(game, "SHIFT", end, cy, look);
        }
        // Spaces at the ends count, which the width of a line leaves out.
        let space = style.size * 0.26;
        let trimmed = part.trim_start();
        end += space * (part.len() - trimmed.len()) as f32;
        end += game.write(trimmed.trim_end(), end, cy, style);
        end += space * (trimmed.len() - trimmed.trim_end().len()) as f32;
    }
    end - x
}
