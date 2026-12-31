//! Controls used by more than one screen.

use super::ease::Ease;
use super::pointer::Ui;
use crate::gfx::{Canvas, Color, Rect, WHITE};
use std::hash::Hash;

const TRACK: Color = Color::rgb(0xE2E2E2);
const INK: Color = Color::rgb(0x373737);
const POP: Ease = Ease(0.34, 1.56, 0.64, 1.0);

/// Horizontal slider from 0 to 1. Returns the new value while it is dragged.
pub fn slider(canvas: &mut Canvas, ui: &mut Ui, key: impl Hash + Copy, rect: Rect, value: f32) -> Option<f32> {
    let thumb = rect.h;
    let hit = Rect::new(rect.x - thumb / 2.0, rect.y - thumb / 2.0, rect.w + thumb, rect.h * 2.0);
    let changed = ui.drag(key, hit).map(|(x, _)| {
        ((x - rect.x - thumb / 2.0) / (rect.w - thumb)).clamp(0.0, 1.0)
    });
    let value = changed.unwrap_or(value).clamp(0.0, 1.0);
    let line = (rect.h * 0.25).max(3.0);
    let track = Rect::new(rect.x, rect.cy() - line / 2.0, rect.w, line);
    canvas.round_rect(track, line / 2.0, TRACK);
    let x = rect.x + thumb / 2.0 + (rect.w - thumb) * value;
    if value > 0.0 {
        canvas.round_rect(Rect { w: x - rect.x, ..track }, line / 2.0, INK);
    }
    let is_shown = ui.is_hot(hit) || ui.is_dragging(key);
    let size = ui.fade(("thumb", super::pointer::id(key)), is_shown, 250.0, POP);
    if size > 0.01 {
        let radius = thumb / 2.0 * size;
        canvas.shadow(Rect::centered(x, rect.cy() + 1.0, radius * 2.0, radius * 2.0), radius, 4.0, INK.alpha(0.2));
        canvas.circle(x, rect.cy(), radius, INK);
        canvas.circle(x, rect.cy(), (radius - (thumb * 0.125).max(1.5)).max(0.0), WHITE);
    }
    changed
}
