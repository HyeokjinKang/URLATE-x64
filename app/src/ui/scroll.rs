//! Area that scrolls with the wheel and its bar.

use super::pointer::Ui;
use crate::gfx::{Canvas, Color, Rect};
use std::hash::Hash;

const NOTCH_PX: f32 = 100.0;
const EASE_MS: f64 = 60.0;
/// Around what the keys move to, for its outline
const FOCUS_ROOM: f32 = 8.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct Scroll {
    offset: f32,
    target: f32,
    last_ms: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub track: Color,
    pub thumb: Color,
    pub thumb_hover: Color,
    pub width: f32,
}

impl Scroll {
    /// Clip to the area and return the top of its content. Ends with `end`.
    pub fn begin(&mut self, canvas: &mut Canvas, ui: &mut Ui, area: Rect, content: f32) -> f32 {
        let limit = (content - area.h).max(0.0);
        if !ui.is_covered()
            && let Some(rect) = ui.focus.take_moved()
        {
            let top = (area.y - self.offset).round();
            self.reveal(rect.y - top - FOCUS_ROOM, rect.bottom() - top + FOCUS_ROOM, area.h);
        }
        self.target = self.target.clamp(0.0, limit);
        let elapsed = (ui.now - self.last_ms).clamp(0.0, 100.0);
        self.last_ms = ui.now;
        self.offset += (self.target - self.offset) * (1.0 - (-elapsed / EASE_MS).exp()) as f32;
        if (self.target - self.offset).abs() < 0.25 {
            self.offset = self.target;
        }
        self.offset = self.offset.clamp(0.0, limit);
        canvas.save();
        canvas.clip(area);
        ui.region = Some(area);
        (area.y - self.offset).round()
    }

    /// `unit` is the size of a CSS px.
    pub fn end(
        &mut self,
        canvas: &mut Canvas,
        ui: &mut Ui,
        key: impl Hash + Copy,
        area: Rect,
        content: f32,
        unit: f32,
        look: Look,
    ) {
        canvas.restore();
        ui.region = None;
        self.target -= ui.take_wheel(area) * NOTCH_PX * unit;
        let limit = content - area.h;
        if limit <= 0.0 {
            return;
        }
        let track = Rect::new(area.right() - look.width, area.y, look.width, area.h);
        let height = (area.h * area.h / content).max(24.0 * unit).min(area.h);
        let room = (area.h - height).max(1.0);
        let grip = Rect::new(track.x - 6.0 * unit, track.y, look.width + 8.0 * unit, track.h);
        if let Some((_, y)) = ui.drag(key, grip) {
            self.target = (y - area.y - height / 2.0) / room * limit;
            self.offset = self.target.clamp(0.0, limit);
        }
        let is_hot = ui.is_over(grip) || ui.is_dragging(key);
        let thumb = Rect { y: area.y + self.offset / limit * room, h: height, ..track };
        canvas.rect(track, look.track);
        canvas.rect(thumb, if is_hot { look.thumb_hover } else { look.thumb });
    }

    /// Move as little as needed to show a part of the content.
    pub fn reveal(&mut self, top: f32, bottom: f32, height: f32) {
        if top < self.target {
            self.target = top;
        } else if bottom > self.target + height {
            self.target = bottom - height;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveals_with_the_smallest_move() {
        let mut scroll = Scroll::default();
        scroll.reveal(150.0, 200.0, 100.0);
        assert_eq!(scroll.target, 100.0);
        scroll.reveal(120.0, 180.0, 100.0);
        assert_eq!(scroll.target, 100.0);
        scroll.reveal(40.0, 90.0, 100.0);
        assert_eq!(scroll.target, 40.0);
    }
}
