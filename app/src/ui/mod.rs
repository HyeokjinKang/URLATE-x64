//! Shared pieces of the screens.

pub mod art;
pub mod backdrop;
pub mod ease;
pub mod pointer;
pub mod toast;
pub mod volume;
pub mod widgets;

use crate::gfx::{Color, Family, Style};

/// Body text of the pages.
pub const fn text(weight: u16, size: f32, color: Color) -> Style {
    Style::new(Family::Montserrat, weight, size, color).spacing(-0.3)
}
