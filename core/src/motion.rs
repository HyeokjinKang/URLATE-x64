//! Positions of notes and bullets. Mirrors public/modules/updater.js.
//!
//! Coordinates run from -100 to 100 on both axes and cover the whole screen.

use crate::pattern::{Bullet, Note, Timing};

/// The screen edges are at -100 and 100.
const OFFSCREEN_LIMIT: f64 = 120.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn clamped(self) -> Self {
        Self { x: self.x.clamp(-100.0, 100.0), y: self.y.clamp(-100.0, 100.0) }
    }

    pub fn is_offscreen(self) -> bool {
        self.x.abs() > OFFSCREEN_LIMIT || self.y.abs() > OFFSCREEN_LIMIT
    }
}

/// Flight angle of a bullet in degrees.
pub fn bullet_angle(bullet: &Bullet) -> f64 {
    if bullet.from_left { bullet.angle } else { bullet.angle + 180.0 }
}

pub fn bullet_pos(bullet: &Bullet, beat: f64, timing: &Timing) -> Point {
    let p = (timing.distance(bullet.beat, beat) * bullet.speed) / 0.15;
    let angle = bullet_angle(bullet).to_radians();
    Point {
        x: (if bullet.from_left { -100.0 } else { 100.0 }) + angle.cos() * p,
        y: bullet.location + angle.sin() * p,
    }
}

/// Progress in percent: 100 is the judged moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoteProgress {
    pub head: f64,
    pub tail: f64,
    pub end: f64,
}

pub fn note_progress(note: &Note, beat: f64, speed: f64) -> NoteProgress {
    let visible = 5.0 / speed;
    NoteProgress {
        head: (1.0 - (note.beat - beat) / visible) * 100.0,
        tail: ((beat - note.beat) / note.duration) * 100.0,
        end: (1.0 - (note.beat + note.duration - beat) / visible) * 100.0,
    }
}
