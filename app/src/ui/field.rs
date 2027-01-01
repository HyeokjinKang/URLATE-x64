//! Text that is being typed into a box.

use super::heading;
use super::pointer::{Ui, id};
use crate::app::Game;
use crate::gfx::{Color, Rect, Style, WHITE};
use crate::keys;
use crate::platform::window::{Input, Pointer};
use std::hash::Hash;

const INK: Color = Color::rgb(0x555555);
const FAINT: Color = Color::rgb(0xAAAAAA);
const LINE: Color = Color::rgb(0xBBBBBB);
const FOCUS: Color = Color::rgb(0x404040);
const SELECTION: Color = Color::rgb(0xB4D5FE);

#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Key { vk: u16, is_ctrl: bool, is_shift: bool },
    Char(char),
}

#[derive(Debug, Default)]
struct Field {
    key: u64,
    letters: Vec<char>,
    caret: usize,
    /// Other end of the selection
    anchor: usize,
    composing: String,
    edits: Vec<Edit>,
    /// The text before it was edited
    before: String,
    /// The text that was last passed on
    told: String,
    /// Left edge of the visible part in px
    scroll: f32,
    was_shown: bool,
    is_dragging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Open,
    Done { is_next: bool },
    Dropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Typing,
    Done,
    /// Given up, so the text is the one from before
    Dropped,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typed {
    pub text: String,
    pub stage: Stage,
}

/// The one box that takes letters.
#[derive(Debug, Default)]
pub struct Fields {
    open: Option<Field>,
    /// Tab was pressed, so the next box opens
    wants_next: bool,
    /// Where the input method should show its candidates
    pub caret: Option<(f32, f32)>,
}

impl Field {
    fn new(key: u64, value: &str) -> Self {
        let letters: Vec<char> = value.chars().collect();
        let caret = letters.len();
        Self {
            key,
            letters,
            caret,
            before: value.to_owned(),
            told: value.to_owned(),
            was_shown: true,
            ..Self::default()
        }
    }

    fn selection(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn selected(&self) -> String {
        let (from, to) = self.selection();
        self.letters[from..to].iter().collect()
    }

    fn replace(&mut self, text: &str) {
        let (from, to) = self.selection();
        let letters: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        self.caret = from + letters.len();
        self.anchor = self.caret;
        self.letters.splice(from..to, letters);
    }

    fn move_to(&mut self, caret: usize, is_selecting: bool) {
        self.caret = caret.min(self.letters.len());
        if !is_selecting {
            self.anchor = self.caret;
        }
    }

    fn erase(&mut self, towards: usize) {
        if self.caret == self.anchor {
            self.anchor = towards.min(self.letters.len());
        }
        self.replace("");
    }

    fn apply(&mut self, paste: &dyn Fn() -> Option<String>, copy: &dyn Fn(&str)) -> Outcome {
        let mut outcome = Outcome::Open;
        for edit in std::mem::take(&mut self.edits) {
            let Edit::Key { vk, is_ctrl, is_shift } = edit else {
                if let Edit::Char(letter) = edit {
                    self.replace(letter.encode_utf8(&mut [0; 4]));
                }
                continue;
            };
            let (from, to) = self.selection();
            let has_selection = from != to;
            match vk {
                keys::BACKSPACE => self.erase(self.caret.saturating_sub(1)),
                keys::DELETE => self.erase(self.caret + 1),
                keys::LEFT if has_selection && !is_shift => self.move_to(from, false),
                keys::RIGHT if has_selection && !is_shift => self.move_to(to, false),
                keys::LEFT => self.move_to(self.caret.saturating_sub(1), is_shift),
                keys::RIGHT => self.move_to(self.caret + 1, is_shift),
                keys::HOME | keys::UP => self.move_to(0, is_shift),
                keys::END | keys::DOWN => self.move_to(self.letters.len(), is_shift),
                keys::A if is_ctrl => (self.anchor, self.caret) = (0, self.letters.len()),
                keys::C | keys::X if is_ctrl && has_selection => {
                    copy(&self.selected());
                    if vk == keys::X {
                        self.replace("");
                    }
                }
                keys::V if is_ctrl => {
                    if let Some(text) = paste() {
                        self.replace(&text);
                    }
                }
                keys::Z if is_ctrl => {
                    self.letters = self.before.chars().collect();
                    self.move_to(self.letters.len(), false);
                }
                keys::ENTER => outcome = Outcome::Done { is_next: false },
                keys::TAB => outcome = Outcome::Done { is_next: true },
                keys::ESCAPE => outcome = Outcome::Dropped,
                _ => {}
            }
        }
        outcome
    }

    /// The text with what the input method holds, and where that begins and ends.
    fn shown(&self) -> (String, usize, usize) {
        let (from, to) = if self.composing.is_empty() { (self.caret, self.caret) } else { self.selection() };
        let mut letters = self.letters.clone();
        let composing: Vec<char> = self.composing.chars().collect();
        let end = from + composing.len();
        letters.splice(from..to, composing);
        (letters.into_iter().collect(), from, end)
    }
}

impl Fields {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The box that is open.
    pub fn key(&self) -> Option<u64> {
        self.open.as_ref().map(|field| field.key)
    }

    pub fn on_input(&mut self, input: &Input, is_ctrl: bool, is_shift: bool) {
        let Some(field) = &mut self.open else { return };
        match input {
            Input::Key { vk, is_down: true, .. } if field.composing.is_empty() => {
                field.edits.push(Edit::Key { vk: *vk, is_ctrl, is_shift });
            }
            Input::Char(letter) => field.edits.push(Edit::Char(*letter)),
            Input::Composing(letters) => field.composing.clone_from(letters),
            _ => {}
        }
    }

    /// Forget a box that was not drawn in this frame.
    pub fn end(&mut self) {
        self.wants_next = false;
        if self.open.as_mut().is_some_and(|field| !std::mem::take(&mut field.was_shown)) {
            self.open = None;
        }
        if self.open.is_none() {
            self.caret = None;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub weight: u16,
    pub size: f32,
    pub padding: f32,
    pub radius: f32,
}

/// Left edge of each letter of a text, and of its end.
fn edges(game: &mut Game, shown: &str, style: &Style) -> Vec<f32> {
    let ends = shown.char_indices().map(|(at, _)| at).chain([shown.len()]);
    ends.map(|end| game.fonts.measure(&shown[..end], style)).collect()
}

fn nearest(edges: &[f32], x: f32) -> usize {
    (0..edges.len()).min_by(|a, b| (edges[*a] - x).abs().total_cmp(&(edges[*b] - x).abs())).unwrap_or(0)
}

/// Box for a line of text. Returns the text whenever it changes, and once more when the box is left.
pub fn text_box(
    game: &mut Game,
    key: impl Hash,
    rect: Rect,
    value: &str,
    placeholder: &str,
    look: Look,
) -> Option<Typed> {
    let key = id(key);
    let px = game.u.px(1.0);
    let style = Style { spacing: 0.0, ..heading(look.weight, look.size, INK) };
    let is_open = |ui: &Ui| ui.fields.open.as_ref().is_some_and(|field| field.key == key);
    let is_over = game.ui.is_over(rect);
    if is_over {
        game.pointer = Pointer::Text;
    }

    let mut changed = None;
    let was_open = is_open(&game.ui);
    if was_open && let Some(mut field) = game.ui.fields.open.take() {
        let paste = || game.read_clipboard();
        let copy = |text: &str| {
            game.write_clipboard(text);
        };
        let mut outcome = field.apply(&paste, &copy);
        if outcome == Outcome::Open && game.ui.is_pressed() && !is_over {
            outcome = Outcome::Done { is_next: false };
        }
        if outcome != Outcome::Open {
            game.ui.keys.clear();
        }
        match outcome {
            Outcome::Open => {
                let text = field.shown().0;
                if text != field.told {
                    field.told.clone_from(&text);
                    changed = Some(Typed { text, stage: Stage::Typing });
                }
                game.ui.fields.open = Some(field);
            }
            Outcome::Done { is_next } => {
                game.ui.fields.wants_next = is_next;
                let text = field.shown().0;
                if text != field.before || field.told != field.before {
                    changed = Some(Typed { text, stage: Stage::Done });
                }
            }
            Outcome::Dropped => changed = Some(Typed { text: field.before, stage: Stage::Dropped }),
        }
    }
    let is_pressed = is_over && game.ui.is_pressed();
    if !was_open && (is_pressed || std::mem::take(&mut game.ui.fields.wants_next)) {
        game.ui.fields.open = Some(Field::new(key, value));
    }

    game.canvas.round_rect(rect, look.radius, WHITE);
    let is_open = is_open(&game.ui);
    game.canvas.border(rect, look.radius, px, if is_open { FOCUS } else { LINE });
    let area = Rect::new(rect.x + look.padding, rect.y, rect.w - look.padding * 2.0, rect.h);
    let Some(mut field) = game.ui.fields.open.take_if(|_| is_open) else {
        let value = changed.as_ref().map_or(value, |typed| &typed.text);
        let (shown, ink) = if value.is_empty() { (placeholder, FAINT) } else { (value, INK) };
        let shown = game.fonts.ellipsize(shown, &style, area.w);
        game.write(&shown, area.x, rect.cy(), &style.color(ink));
        return changed;
    };

    /* ---- Open box ---------------------------------------------------------------- */

    let (shown, from, to) = field.shown();
    let edges = edges(game, &shown, &style);
    let pointer_x = game.ui.pointer.map(|(x, _)| x - area.x + field.scroll);
    if let Some(x) = pointer_x
        && field.composing.is_empty()
    {
        if is_pressed {
            field.is_dragging = true;
            if was_open {
                let is_selecting = game.ui.is_shift_down;
                field.move_to(nearest(&edges, x), is_selecting);
            }
        } else if field.is_dragging && was_open && game.ui.is_held() {
            field.move_to(nearest(&edges, x), true);
        }
    }
    field.is_dragging &= game.ui.is_held();

    let (caret, end) = if field.composing.is_empty() { (field.caret, field.caret) } else { (from, to) };
    let caret_x = edges[end];
    let widest = (edges[edges.len() - 1] - area.w + px * 2.0).max(0.0);
    field.scroll = field.scroll.clamp((caret_x - area.w + px * 2.0).max(0.0), caret_x).min(widest);
    let left = area.x - field.scroll;

    game.canvas.save();
    game.canvas.clip(area);
    let half = look.size * 0.7;
    let (first, last) = field.selection();
    if field.composing.is_empty() && first != last {
        let marked = Rect::new(left + edges[first], rect.cy() - half, edges[last] - edges[first], half * 2.0);
        game.canvas.rect(marked, SELECTION);
    }
    game.write(&shown, left, rect.cy(), &style);
    if caret != end {
        let line = Rect::new(left + edges[caret], rect.cy() + half, edges[end] - edges[caret], px);
        game.canvas.rect(line, INK);
    }
    if (game.now / 500.0) as u64 % 2 == 0 {
        game.canvas.rect(Rect::new(left + caret_x, rect.cy() - half, px * 1.5, half * 2.0), FOCUS);
    }
    game.canvas.restore();
    field.was_shown = true;
    game.ui.fields.caret = Some((left + edges[caret], rect.cy() - half));
    game.ui.fields.open = Some(field);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(field: &mut Field, vk: u16, is_ctrl: bool, is_shift: bool) -> Outcome {
        field.edits.push(Edit::Key { vk, is_ctrl, is_shift });
        field.apply(&|| Some("붙\n여".into()), &|text| assert_eq!(text, "한글"))
    }

    #[test]
    fn edits_around_the_caret() {
        let mut field = Field::new(0, "");
        field.edits.extend("한글ab".chars().map(Edit::Char));
        assert_eq!(press(&mut field, keys::BACKSPACE, false, false), Outcome::Open);
        press(&mut field, keys::LEFT, false, false);
        assert_eq!((field.shown().0.as_str(), field.caret), ("한글a", 2));
        press(&mut field, keys::HOME, false, true);
        press(&mut field, keys::X, true, false);
        assert_eq!(field.shown().0, "a");
        press(&mut field, keys::V, true, false);
        assert_eq!(field.shown().0, "붙여a");
        press(&mut field, keys::A, true, false);
        press(&mut field, keys::DELETE, false, false);
        assert_eq!(field.shown().0, "");
        assert_eq!(press(&mut field, keys::TAB, false, false), Outcome::Done { is_next: true });
    }

    #[test]
    fn composes_in_place() {
        let mut field = Field::new(0, "ab");
        field.move_to(1, false);
        field.composing = "하".into();
        assert_eq!(field.shown(), ("a하b".into(), 1, 2));
    }
}
