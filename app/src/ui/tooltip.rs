//! Name of a button without a label, next to the pointer that rests on it.

use super::pointer::Ui;
use super::text;
use crate::app::Units;
use crate::gfx::{Canvas, Color, Fonts, Rect, WHITE};

const DELAY_MS: f64 = 500.0;
const PAPER: Color = Color::rgb(0x222222).alpha(0.9);

#[derive(Default)]
pub struct Tooltip {
    /// What the pointer is on, since when
    rests: Option<(u64, f64)>,
}

impl Tooltip {
    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, ui: &mut Ui, u: Units) {
        let Some((key, label)) = ui.take_tip() else {
            self.rests = None;
            return;
        };
        let (_, since) = *self.rests.insert(self.rests.filter(|(rested, _)| *rested == key).unwrap_or((key, ui.now)));
        let Some((x, y)) = ui.pointer.filter(|_| ui.now - since >= DELAY_MS && !ui.is_held()) else { return };
        let style = text(500, u.vh(1.5), WHITE).center();
        let width = fonts.measure(&label, &style) + u.vh(1.8);
        let height = u.vh(2.9);
        let left = (x - width / 2.0).clamp(u.vh(0.5), (u.w - width - u.vh(0.5)).max(u.vh(0.5)));
        let area = Rect::new(left, y + u.vh(2.6), width, height);
        canvas.round_rect(area, 5.0 * u.px(1.0), PAPER);
        fonts.draw(canvas, &label, area.cx(), area.cy(), &style);
    }
}
