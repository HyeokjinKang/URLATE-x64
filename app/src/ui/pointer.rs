//! What the player does with the pointer and keys on a screen, and the animations that follow.

use super::ease::Ease;
use crate::gfx::Rect;
use crate::platform::window::{Button, Input};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A value on its way to another.
struct Glide {
    from: f32,
    to: f32,
    start: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub vk: u16,
    pub is_repeat: bool,
}

#[derive(Default)]
pub struct Ui {
    pub now: f64,
    pub pointer: Option<(f32, f32)>,
    pub is_shift_down: bool,
    pub keys: Vec<KeyPress>,
    /// Notches turned since the last frame
    pub wheel: f32,
    pressed: Option<(f32, f32)>,
    released: bool,
    just_pressed: bool,
    is_covered: bool,
    held: Option<u64>,
    wants_hand: bool,
    glides: HashMap<u64, Glide>,
}

pub fn id(key: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

impl Ui {
    pub fn on_input(&mut self, input: &Input) {
        match *input {
            Input::Pointer { x, y } => self.pointer = Some((x, y)),
            Input::PointerLeft if self.pressed.is_none() => self.pointer = None,
            Input::Button { button: Button::Left, is_down: true } => {
                self.pressed = self.pointer;
                self.just_pressed = true;
            }
            Input::Button { button: Button::Left, is_down: false } => self.released = true,
            Input::Wheel { notches } => self.wheel += notches,
            Input::Key { vk, is_down: true, is_repeat } => self.keys.push(KeyPress { vk, is_repeat }),
            Input::Focus(false) => {
                self.released = false;
                self.pressed = None;
                self.held = None;
            }
            _ => {}
        }
    }

    pub fn begin(&mut self, now: f64) {
        self.now = now;
        self.is_covered = false;
        self.wants_hand = false;
    }

    pub fn end(&mut self) {
        self.keys.clear();
        self.wheel = 0.0;
        self.just_pressed = false;
        if std::mem::take(&mut self.released) {
            self.pressed = None;
            self.held = None;
        }
    }

    /// Whether what is drawn from here on lies under something else.
    pub fn cover(&mut self, is_covered: bool) {
        self.is_covered = is_covered;
    }

    pub fn is_covered(&self) -> bool {
        self.is_covered
    }

    pub fn wants_hand(&self) -> bool {
        self.wants_hand
    }

    /// Take every click, key and turn of the wheel of this frame.
    pub fn swallow(&mut self) {
        self.keys.clear();
        self.wheel = 0.0;
        self.released = false;
        self.pressed = None;
        self.just_pressed = false;
    }

    pub fn is_over(&self, rect: Rect) -> bool {
        !self.is_covered && self.pointer.is_some_and(|(x, y)| rect.contains(x, y))
    }

    /// Hover of something that can be clicked.
    pub fn is_hot(&mut self, rect: Rect) -> bool {
        let is_over = self.is_over(rect);
        self.wants_hand |= is_over;
        is_over
    }

    pub fn is_clicked(&mut self, rect: Rect) -> bool {
        self.is_hot(rect) && self.released && self.pressed.is_some_and(|(x, y)| rect.contains(x, y))
    }

    /// Position of the pointer while it drags what was pressed inside `rect`.
    pub fn drag(&mut self, key: impl Hash, rect: Rect) -> Option<(f32, f32)> {
        let key = id(key);
        if self.just_pressed && self.is_hot(rect) {
            self.held = Some(key);
        }
        (self.held == Some(key)).then_some(self.pointer).flatten()
    }

    pub fn is_dragging(&self, key: impl Hash) -> bool {
        self.held == Some(id(key))
    }

    pub fn is_down(&self) -> bool {
        self.pressed.is_some()
    }

    pub fn is_key(&self, vk: u16) -> bool {
        !self.is_covered && self.keys.iter().any(|key| key.vk == vk && !key.is_repeat)
    }

    pub fn is_key_or_repeat(&self, vk: u16) -> bool {
        !self.is_covered && self.keys.iter().any(|key| key.vk == vk)
    }

    /* ---- Animation --------------------------------------------------------------- */

    /// Follow `target` the way a CSS transition does.
    pub fn glide(&mut self, key: impl Hash, target: f32, duration: f64, ease: Ease) -> f32 {
        let now = self.now;
        let glide = self.glides.entry(id(key)).or_insert(Glide { from: target, to: target, start: f64::MIN });
        let value = |glide: &Glide| glide.from + (glide.to - glide.from) * ease.since(now, glide.start, duration);
        if glide.to != target {
            *glide = Glide { from: value(glide), to: target, start: now };
        }
        value(glide)
    }

    pub fn fade(&mut self, key: impl Hash, is_on: bool, duration: f64, ease: Ease) -> f32 {
        self.glide(key, f32::from(u8::from(is_on)), duration, ease)
    }

    /// Start a glide from another value than the one it had.
    pub fn jump(&mut self, key: impl Hash, value: f32) {
        self.glides.insert(id(key), Glide { from: value, to: value, start: f64::MIN });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ease::LINEAR;

    #[test]
    fn clicks_need_press_and_release_on_the_same_thing() {
        let mut ui = Ui::default();
        let (a, b) = (Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(20.0, 0.0, 10.0, 10.0));
        ui.on_input(&Input::Pointer { x: 5.0, y: 5.0 });
        ui.on_input(&Input::Button { button: Button::Left, is_down: true });
        assert!(!ui.is_clicked(a));
        ui.end();
        ui.on_input(&Input::Button { button: Button::Left, is_down: false });
        assert!(ui.is_clicked(a));
        ui.end();
        assert!(!ui.is_clicked(a));
        ui.on_input(&Input::Button { button: Button::Left, is_down: true });
        ui.end();
        ui.on_input(&Input::Pointer { x: 25.0, y: 5.0 });
        ui.on_input(&Input::Button { button: Button::Left, is_down: false });
        assert!(!ui.is_clicked(a) && !ui.is_clicked(b));
    }

    #[test]
    fn glides_turn_around_where_they_are() {
        let mut ui = Ui::default();
        assert_eq!(ui.fade("x", false, 100.0, LINEAR), 0.0);
        ui.begin(1000.0);
        ui.fade("x", true, 100.0, LINEAR);
        ui.begin(1050.0);
        assert!((ui.fade("x", true, 100.0, LINEAR) - 0.5).abs() < 1e-3);
        ui.fade("x", false, 100.0, LINEAR);
        ui.begin(1100.0);
        assert!((ui.fade("x", false, 100.0, LINEAR) - 0.25).abs() < 1e-3);
    }
}
