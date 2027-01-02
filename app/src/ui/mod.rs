//! Shared pieces of the screens.

pub mod achievements;
pub mod art;
pub mod backdrop;
pub mod controls;
pub mod dialog;
pub mod ease;
pub mod field;
pub mod focus;
pub mod keycap;
pub mod movie;
pub mod pictures;
pub mod pointer;
pub mod popup;
pub mod rank;
pub mod scroll;
pub mod toast;
pub mod tooltip;
pub mod visualizer;
pub mod volume;
pub mod widgets;

use crate::gfx::{Color, Family, Style};

/// Body text of the pages.
pub const fn text(weight: u16, size: f32, color: Color) -> Style {
    Style::new(Family::Montserrat, weight, size, color).spacing(-0.3)
}

/// Text of the song select, profiles and other pages with the `metropolis` class.
pub const fn heading(weight: u16, size: f32, color: Color) -> Style {
    Style::new(Family::Metropolis, weight, size, color).spacing(-0.3)
}
