//! What the player does with the pointer and keys on a screen, and the animations that follow.

use super::ease::{Ease, POP};
use super::field::Fields;
use super::focus::{Act, Focus};
use crate::gfx::Rect;
use crate::keys;
use crate::platform::window::{Button, Input};
use crate::sounds::Cue;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

const PRESS_MS: f64 = 50.0;
const RELEASE_MS: f64 = 250.0;
/// Size of something while it is pressed
pub const PRESSED: f32 = 0.93;
/// The same for larger things
pub const PRESSED_LARGE: f32 = 0.95;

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

struct Typed {
    key: u64,
    text: String,
    /// The first letter replaces the old number
    is_fresh: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Typing {
    Idle,
    /// What to show instead of the value
    Open(String),
    Done(f32),
}

#[derive(Default)]
pub struct Ui {
    pub now: f64,
    pub pointer: Option<(f32, f32)>,
    pub is_shift_down: bool,
    pub is_ctrl_down: bool,
    pub is_alt_down: bool,
    /// The box that takes letters
    pub fields: Fields,
    /// What the arrow keys are on
    pub focus: Focus,
    pub keys: Vec<KeyPress>,
    /// Notches turned since the last frame
    pub wheel: f32,
    /// Part of the screen that takes the pointer, when it is limited
    pub region: Option<Rect>,
    /// Something above the screens takes all input
    pub is_blocked: bool,
    /// Number that is being typed
    typed: Option<Typed>,
    pressed: Option<(f32, f32)>,
    released: bool,
    just_pressed: bool,
    is_covered: bool,
    held: Option<u64>,
    wants_hand: bool,
    /// Where the pointer was in the last frame
    last_pointer: Option<(f32, f32)>,
    /// What the pointer is on and was on in the last frame, of the things with a sound
    touched: Option<u64>,
    last_touched: Option<u64>,
    cues: Vec<Cue>,
    /// Name of what the pointer is on
    tip: Option<(u64, String)>,
    glides: HashMap<u64, Glide>,
}

pub fn id(key: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

impl Ui {
    pub fn on_input(&mut self, input: &Input) {
        self.fields.on_input(input, self.is_ctrl_down, self.is_shift_down);
        match *input {
            Input::Pointer { x, y } => self.pointer = Some((x, y)),
            Input::PointerLeft if self.pressed.is_none() => self.pointer = None,
            Input::Button { button: Button::Left, is_down: true } => {
                self.pressed = self.pointer;
                self.just_pressed = true;
            }
            Input::Button { button: Button::Left, is_down: false } => self.released = true,
            Input::Wheel { notches } => self.wheel += notches,
            Input::Key { vk: keys::CONTROL, is_down, .. } => self.is_ctrl_down = is_down,
            Input::Key { vk: keys::ALT, is_down, .. } => self.is_alt_down = is_down,
            Input::Key { vk, is_down: true, is_repeat } => self.keys.push(KeyPress { vk, is_repeat }),
            Input::Focus(false) => {
                self.is_ctrl_down = false;
                self.is_alt_down = false;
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
        self.region = None;
    }

    pub fn end(&mut self) {
        let has_moved = self.pointer.is_some() && self.pointer != self.last_pointer;
        self.move_focus(has_moved);
        self.fields.end();
        self.keys.clear();
        self.wheel = 0.0;
        self.just_pressed = false;
        if has_moved && self.touched.is_some() && self.touched != self.last_touched {
            self.play(Cue::Hover);
        }
        self.last_touched = self.touched.take();
        self.last_pointer = self.pointer;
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

    /// The button went down in this frame.
    pub fn is_pressed(&self) -> bool {
        self.is_listening() && self.just_pressed
    }

    pub fn is_held(&self) -> bool {
        self.pressed.is_some() && !self.released
    }

    fn is_listening(&self) -> bool {
        !self.is_covered && !self.is_blocked
    }

    pub fn is_over(&self, rect: Rect) -> bool {
        self.is_listening()
            && self
                .pointer
                .is_some_and(|(x, y)| rect.contains(x, y) && self.region.is_none_or(|region| region.contains(x, y)))
    }

    /// Hover of something that can be clicked.
    pub fn is_hot(&mut self, rect: Rect) -> bool {
        let is_over = self.is_over(rect);
        self.wants_hand |= is_over;
        is_over
    }

    pub fn is_clicked(&mut self, rect: Rect) -> bool {
        self.is_hot(rect) && self.is_released_in(rect)
    }

    /// Clicked, for an area that does not look like it can be.
    pub fn is_released_in(&self, rect: Rect) -> bool {
        self.is_over(rect) && self.released && self.pressed.is_some_and(|(x, y)| rect.contains(x, y))
    }

    pub fn is_pressed_outside(&self, rect: Rect) -> bool {
        self.is_listening() && self.just_pressed && !self.is_over(rect)
    }

    /// Pressed and released outside of `rect`.
    pub fn is_clicked_outside(&self, rect: Rect) -> bool {
        self.is_listening()
            && self.released
            && !self.is_over(rect)
            && self.pressed.is_some_and(|(x, y)| !rect.contains(x, y))
    }

    /* ---- Feedback ------------------------------------------------------------------ */

    /// Ask for a sound, which starts at the end of the frame.
    pub fn play(&mut self, cue: Cue) {
        self.cues.push(cue);
    }

    pub fn take_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.cues)
    }

    /// Make a sound when the pointer moves onto this.
    pub fn touch(&mut self, key: impl Hash, rect: Rect) {
        if self.is_over(rect) {
            self.touched = Some(id(key));
        }
    }

    /// Clicked, for something that sounds when the pointer comes and when it is clicked.
    pub fn is_picked(&mut self, key: impl Hash, rect: Rect, cue: Cue) -> bool {
        self.touch(key, rect);
        let is_clicked = self.is_clicked(rect);
        if is_clicked {
            self.play(cue);
        }
        is_clicked
    }

    /// Show a name while the pointer rests on this.
    pub fn tip(&mut self, key: impl Hash, rect: Rect, label: &str) {
        if self.is_over(rect) {
            self.tip = Some((id(key), label.to_owned()));
        }
    }

    pub fn take_tip(&mut self) -> Option<(u64, String)> {
        self.tip.take()
    }

    /// The button went down inside `rect` and is still held.
    pub fn is_down(&self, rect: Rect) -> bool {
        let is_inside =
            |(x, y): (f32, f32)| rect.contains(x, y) && self.region.is_none_or(|region| region.contains(x, y));
        self.is_listening() && !self.released && self.pressed.is_some_and(is_inside)
    }

    /// Scale of something that gives way while it is pressed.
    pub fn press(&mut self, key: impl Hash, rect: Rect, depth: f32) -> f32 {
        let (target, duration) = if self.is_down(rect) { (depth, PRESS_MS) } else { (1.0, RELEASE_MS) };
        self.glide(("press", id(key)), target, duration, POP)
    }

    /// Show something as pressed that was chosen with a key.
    pub fn tap(&mut self, key: impl Hash) {
        self.glides.insert(id(("press", id(key))), Glide { from: PRESSED_LARGE, to: 1.0, start: self.now });
    }

    /// Notches turned over `rect`, which nothing else gets then.
    pub fn take_wheel(&mut self, rect: Rect) -> f32 {
        if self.wheel != 0.0 && self.is_over(rect) { std::mem::take(&mut self.wheel) } else { 0.0 }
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

    /// Whether keys are shortcuts right now, and not letters of a text.
    pub fn takes_keys(&self) -> bool {
        self.is_listening() && self.typed.is_none() && !self.fields.is_open()
    }

    pub fn is_key(&self, vk: u16) -> bool {
        self.takes_keys() && self.keys.iter().any(|key| key.vk == vk && !key.is_repeat)
    }

    pub fn is_key_or_repeat(&self, vk: u16) -> bool {
        self.takes_keys() && self.keys.iter().any(|key| key.vk == vk)
    }

    /* ---- Focus --------------------------------------------------------------------- */

    /// Something the arrow keys move to. Returns whether Enter pressed it.
    pub fn item(&mut self, key: impl Hash, rect: Rect) -> bool {
        self.is_listening() && self.focus.add(id(key), rect, false) == Act::Press
    }

    /// The same for a control on a page that has them in rows.
    pub fn control(&mut self, key: impl Hash, rect: Rect, has_steps: bool) -> Act {
        if self.is_listening() && self.focus.has_rows() { self.focus.add(id(key), rect, has_steps) } else { Act::None }
    }

    /// Clicked or chosen with the keys, for something that sounds.
    pub fn is_chosen(&mut self, key: impl Hash + Copy, rect: Rect, cue: Cue) -> bool {
        let is_entered = self.item(key, rect);
        if is_entered {
            self.play(cue);
        }
        self.is_picked(key, rect, cue) || is_entered
    }

    /// Whether the keys have moved here.
    pub fn is_focused(&self, key: impl Hash) -> bool {
        self.focus.is_on(id(key))
    }

    fn move_focus(&mut self, has_moved: bool) {
        self.focus.forget();
        if let Some(pointer) = self.pointer.filter(|_| has_moved || self.just_pressed) {
            self.focus.on_pointer(pointer, self.just_pressed);
        }
        let is_typing = self.typed.is_some() || self.fields.is_open();
        if !is_typing && !self.is_ctrl_down && !self.is_alt_down {
            for press in std::mem::take(&mut self.keys) {
                if self.focus.on_key(press.vk, press.is_repeat) {
                    self.play(Cue::Move);
                }
            }
        }
        self.focus.end();
    }

    /* ---- Typing ------------------------------------------------------------------- */

    /// Edit a number in a box after it was clicked. Enter or a click elsewhere takes it over.
    pub fn type_number(&mut self, key: impl Hash, rect: Rect, value: f32) -> Typing {
        let key = id(key);
        if self.typed.as_ref().is_none_or(|typed| typed.key != key) {
            if self.is_clicked(rect) {
                self.typed = Some(Typed { key, text: format!("{value}"), is_fresh: true });
            }
            return Typing::Idle;
        }
        let Some(typed) = &mut self.typed else { return Typing::Idle };
        let mut is_done = false;
        let mut is_dropped = false;
        for press in std::mem::take(&mut self.keys) {
            let letter = match press.vk {
                vk @ 0x30..=0x39 => char::from(b'0' + (vk - 0x30) as u8),
                vk @ 0x60..=0x69 => char::from(b'0' + (vk - 0x60) as u8),
                keys::PERIOD | keys::DECIMAL => '.',
                keys::BACKSPACE => {
                    if typed.is_fresh {
                        typed.text.clear();
                    }
                    typed.text.pop();
                    typed.is_fresh = false;
                    continue;
                }
                keys::ENTER | keys::TAB => {
                    is_done = true;
                    continue;
                }
                keys::ESCAPE => {
                    is_dropped = true;
                    continue;
                }
                _ => continue,
            };
            if std::mem::take(&mut typed.is_fresh) {
                typed.text.clear();
            }
            if typed.text.len() < 6 {
                typed.text.push(letter);
            }
        }
        let text = typed.text.clone();
        let is_left = self.just_pressed && self.pointer.is_some_and(|(x, y)| !rect.contains(x, y));
        if is_dropped {
            self.typed = None;
            return Typing::Idle;
        }
        if is_done || is_left {
            self.typed = None;
            return text.parse().map_or(Typing::Idle, Typing::Done);
        }
        Typing::Open(text)
    }

    /// The box with the number is no longer shown.
    pub fn stop_typing(&mut self) {
        self.typed = None;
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
    fn sounds_when_the_pointer_moves_onto_something() {
        let mut ui = Ui::default();
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        let mut frame = |x: Option<f32>, key: u32| {
            if let Some(x) = x {
                ui.on_input(&Input::Pointer { x, y: 5.0 });
            }
            ui.touch(key, rect);
            ui.end();
            ui.take_cues()
        };
        assert_eq!(frame(Some(20.0), 0), []);
        assert_eq!(frame(Some(5.0), 0), [Cue::Hover]);
        assert_eq!(frame(Some(6.0), 0), []);
        assert_eq!(frame(None, 1), []);
        assert_eq!(frame(Some(5.0), 2), [Cue::Hover]);
    }

    #[test]
    fn gives_way_while_it_is_pressed() {
        let mut ui = Ui::default();
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        ui.begin(1000.0);
        assert_eq!(ui.press("a", rect, 0.9), 1.0);
        ui.on_input(&Input::Pointer { x: 5.0, y: 5.0 });
        ui.on_input(&Input::Button { button: Button::Left, is_down: true });
        ui.press("a", rect, 0.9);
        ui.begin(1100.0);
        assert_eq!(ui.press("a", rect, 0.9), 0.9);
        ui.on_input(&Input::Button { button: Button::Left, is_down: false });
        ui.press("a", rect, 0.9);
        ui.begin(1400.0);
        assert_eq!(ui.press("a", rect, 0.9), 1.0);
        ui.tap("a");
        assert_eq!(ui.press("a", rect, 0.9), PRESSED_LARGE);
    }

    #[test]
    fn types_a_number() {
        let mut ui = Ui::default();
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        ui.on_input(&Input::Pointer { x: 5.0, y: 5.0 });
        ui.on_input(&Input::Button { button: Button::Left, is_down: true });
        ui.on_input(&Input::Button { button: Button::Left, is_down: false });
        assert_eq!(ui.type_number("n", rect, 100.0), Typing::Idle);
        ui.end();
        for vk in [0x31, 0x65, keys::PERIOD, 0x35] {
            ui.on_input(&Input::Key { vk, is_down: true, is_repeat: false });
        }
        assert_eq!(ui.type_number("n", rect, 100.0), Typing::Open("15.5".into()));
        ui.on_input(&Input::Key { vk: keys::ENTER, is_down: true, is_repeat: false });
        assert!(!ui.is_key(keys::ENTER));
        assert_eq!(ui.type_number("n", rect, 100.0), Typing::Done(15.5));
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
