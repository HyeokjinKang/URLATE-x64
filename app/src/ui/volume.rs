//! Pill that shows the master volume while it is turned with the wheel.

use super::ease::SWIFT;
use super::pointer::Ui;
use super::widgets::slider;
use crate::gfx::{Canvas, Color, Family, Fonts, Rect, Style, WHITE};

const OPEN_MS: f64 = 1500.0;
const STEP: f64 = 0.05;

#[derive(Default)]
pub struct VolumePill {
    touched_ms: Option<f64>,
}

impl VolumePill {
    pub fn is_open(&self) -> bool {
        self.touched_ms.is_some()
    }

    /// Volume after one notch of the wheel.
    pub fn step(&mut self, now: f64, volume: f64, is_up: bool) -> f64 {
        self.touched_ms = Some(now);
        ((volume + if is_up { STEP } else { -STEP }) * 100.0).round().clamp(0.0, 100.0) / 100.0
    }

    /// Returns the volume when it was dragged.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        ui: &mut Ui,
        label: &str,
        volume: f64,
        size: (f32, f32),
    ) -> Option<f64> {
        let (vw, vh) = (size.0 / 100.0, size.1 / 100.0);
        let open = ui.fade("volume pill", self.touched_ms.is_some(), 500.0, SWIFT);
        if open <= 0.0 {
            return None;
        }
        let text = Style::new(Family::Montserrat, 500, 2.0 * vh, Color::rgb(0x606060)).spacing(-0.3);
        let label_width = fonts.measure(label, &text);
        let (gap, slider_width) = (1.2 * vw, 14.0 * vw);
        let value_width = 4.0 * vw + 1.2 * vw;
        let width = 4.0 * vw + label_width + gap * 2.0 + slider_width + value_width;
        let height = 7.2 * vh;
        let y = size.1 - 3.0 * vh - height + (1.0 - open) * (height + 4.0 * vh);
        let rect = Rect::new((size.0 - width) / 2.0, y, width, height);
        canvas.shadow(rect, 10.0, 2.0 * vh, Color::rgb(0x323232).alpha(0.25));
        canvas.round_rect(rect, 10.0, WHITE);
        let x = rect.x + 2.0 * vw;
        fonts.draw(canvas, label, x, rect.cy(), &text);

        let track = Rect::new(x + label_width + gap, rect.cy() - 1.1 * vh, slider_width, 2.2 * vh);
        let changed = slider(canvas, ui, "volume pill slider", track, volume as f32);
        let value = Rect::new(track.right() + gap, rect.cy() - 1.7 * vh, value_width, 3.4 * vh);
        canvas.round_rect(value, 6.0, Color::rgb(0xF2F2F2));
        let style = Style::new(Family::Montserrat, 600, 1.8 * vh, Color::rgb(0x404040)).center().tabular();
        fonts.draw(canvas, &format!("{}%", (volume * 100.0).round()), value.cx(), value.cy(), &style);

        if ui.is_over(rect) || ui.is_dragging("volume pill slider") {
            self.touched_ms = self.touched_ms.map(|_| ui.now);
        }
        if self.touched_ms.is_some_and(|at| ui.now - at >= OPEN_MS) {
            self.touched_ms = None;
        }
        changed.map(|value| (f64::from(value) * 100.0).round() / 100.0)
    }
}
