//! Moves between the things on a screen with the arrow keys.

use crate::gfx::Rect;
use crate::keys;

/// How much more it counts to lie aside than to lie further ahead
const ASIDE: f32 = 2.0;
/// Room for rounding where things touch
const SLACK: f32 = 0.5;

/// What the keys ask of a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Act {
    #[default]
    None,
    Press,
    /// Change its value, down or up
    Step(i8),
}

#[derive(Debug, Clone, Copy)]
struct Item {
    key: u64,
    rect: Rect,
    row: usize,
    has_steps: bool,
}

#[derive(Default)]
pub struct Focus {
    /// Things that can be used in this frame, the main one first
    items: Vec<Item>,
    focused: Option<u64>,
    /// The keys moved here, and not the pointer
    is_shown: bool,
    /// Row that is being drawn, on a page with controls in rows
    row: Option<usize>,
    /// Enter presses the main thing when none has the focus
    has_default: bool,
    act: Option<(u64, Act)>,
    /// Place of what the keys have just moved to
    moved: Option<Rect>,
}

impl Focus {
    /// What is drawn from here on lies in rows: up and down go through them, left and right change values.
    pub fn use_rows(&mut self) {
        self.row = Some(0);
    }

    pub fn next_row(&mut self) {
        if let Some(row) = &mut self.row {
            *row += 1;
        }
    }

    pub fn has_rows(&self) -> bool {
        self.row.is_some()
    }

    pub fn use_default(&mut self) {
        self.has_default = true;
    }

    pub fn add(&mut self, key: u64, rect: Rect, has_steps: bool) -> Act {
        self.items.push(Item { key, rect, row: self.row.unwrap_or(0), has_steps });
        self.act.filter(|(to, _)| *to == key).map_or(Act::None, |(_, act)| act)
    }

    pub fn is_on(&self, key: u64) -> bool {
        self.is_shown && self.focused == Some(key)
    }

    pub fn clear(&mut self) {
        self.focused = None;
        self.is_shown = false;
    }

    pub fn take_moved(&mut self) -> Option<Rect> {
        self.moved.take()
    }

    /// The pointer took over.
    pub fn on_pointer(&mut self, (x, y): (f32, f32), is_press: bool) {
        let under = self.items.iter().find(|item| item.rect.contains(x, y)).map(|item| item.key);
        if is_press {
            self.focused = under.filter(|_| self.has_rows());
            self.is_shown = false;
        } else if self.is_shown && under.is_some() && under != self.focused && self.current().is_some() {
            self.clear();
        }
    }

    /// Returns whether the focus moved.
    pub fn on_key(&mut self, vk: u16, is_repeat: bool) -> bool {
        let current = self.current();
        let target = match vk {
            keys::ENTER => {
                let item = current.or_else(|| self.items.first().copied().filter(|_| self.has_default));
                if let Some(item) = item.filter(|_| !is_repeat) {
                    self.act = Some((item.key, Act::Press));
                }
                return false;
            }
            keys::UP | keys::DOWN if self.has_rows() => self.in_rows(current, vk == keys::DOWN),
            keys::LEFT | keys::RIGHT if self.has_rows() => {
                let Some(item) = current else { return false };
                if item.has_steps {
                    self.act = Some((item.key, Act::Step(if vk == keys::RIGHT { 1 } else { -1 })));
                    return false;
                }
                let row = self.row(item.row);
                let at = row.iter().position(|other| other.key == item.key).unwrap_or(0);
                if vk == keys::RIGHT { row.get(at + 1).copied() } else { at.checked_sub(1).map(|at| row[at]) }
            }
            keys::UP | keys::DOWN | keys::LEFT | keys::RIGHT => match current {
                Some(item) => self.nearest(item, vk),
                None => self.items.first().copied(),
            },
            _ => None,
        };
        let Some(target) = target else { return false };
        self.focused = Some(target.key);
        self.is_shown = true;
        self.moved = Some(target.rect);
        true
    }

    /// Get ready for the next frame. What the keys did in this one is used there.
    pub fn end(&mut self) {
        self.items.clear();
        self.row = None;
        self.has_default = false;
    }

    /// What was not used in this frame is gone.
    pub fn forget(&mut self) {
        self.act = None;
        self.moved = None;
    }

    fn current(&self) -> Option<Item> {
        self.items.iter().find(|item| Some(item.key) == self.focused).copied()
    }

    /// Controls of a row from the left.
    fn row(&self, row: usize) -> Vec<Item> {
        let mut items: Vec<Item> = self.items.iter().filter(|item| item.row == row).copied().collect();
        items.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        items
    }

    fn in_rows(&self, current: Option<Item>, is_down: bool) -> Option<Item> {
        let rows = self.items.iter().map(|item| item.row);
        let row = match current {
            None => rows.min(),
            Some(item) if is_down => rows.filter(|row| *row > item.row).min(),
            Some(item) => rows.filter(|row| *row < item.row).max(),
        };
        self.row(row?).first().copied()
    }

    fn nearest(&self, from: Item, vk: u16) -> Option<Item> {
        let is_vertical = matches!(vk, keys::UP | keys::DOWN);
        let a = from.rect;
        let distance = |b: Rect| {
            let ahead = match vk {
                keys::UP => a.y - b.bottom(),
                keys::DOWN => b.y - a.bottom(),
                keys::LEFT => a.x - b.right(),
                _ => b.x - a.right(),
            };
            let aside = if is_vertical {
                (b.x - a.right()).max(a.x - b.right()).max(0.0)
            } else {
                (b.y - a.bottom()).max(a.y - b.bottom()).max(0.0)
            };
            (ahead >= -SLACK && (is_vertical || aside == 0.0)).then_some(ahead + aside * ASIDE)
        };
        let others = self.items.iter().filter(|item| item.key != from.key);
        let reachable = others.filter_map(|item| Some((distance(item.rect)?, *item)));
        reachable.min_by(|(a, _), (b, _)| a.total_cmp(b)).map(|(_, item)| item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(focus: &mut Focus, vk: u16) -> Option<u64> {
        focus.on_key(vk, false);
        focus.focused
    }

    #[test]
    fn goes_to_the_nearest_thing_in_a_direction() {
        let mut focus = Focus::default();
        focus.add(1, Rect::new(0.0, 100.0, 300.0, 200.0), false);
        focus.add(2, Rect::new(350.0, 110.0, 100.0, 50.0), false);
        focus.add(3, Rect::new(350.0, 200.0, 100.0, 50.0), false);
        focus.add(4, Rect::new(430.0, 0.0, 20.0, 20.0), false);
        assert_eq!(press(&mut focus, keys::DOWN), Some(1));
        assert_eq!(press(&mut focus, keys::RIGHT), Some(2));
        assert_eq!(press(&mut focus, keys::DOWN), Some(3));
        assert_eq!(press(&mut focus, keys::DOWN), Some(3));
        assert_eq!(press(&mut focus, keys::LEFT), Some(1));
        assert_eq!(press(&mut focus, keys::UP), Some(4));
        // Sideways only to what lies beside
        assert_eq!(press(&mut focus, keys::LEFT), Some(4));
    }

    #[test]
    fn goes_through_rows_and_changes_values() {
        let mut focus = Focus::default();
        focus.use_rows();
        focus.next_row();
        focus.add(2, Rect::new(200.0, 0.0, 20.0, 20.0), false);
        focus.add(1, Rect::new(100.0, 0.0, 90.0, 20.0), true);
        focus.next_row();
        focus.next_row();
        focus.add(3, Rect::new(200.0, 40.0, 20.0, 20.0), false);
        focus.add(4, Rect::new(230.0, 40.0, 20.0, 20.0), false);
        assert_eq!(press(&mut focus, keys::RIGHT), None);
        assert_eq!(press(&mut focus, keys::UP), Some(1));
        assert_eq!(press(&mut focus, keys::LEFT), Some(1));
        assert_eq!(focus.act, Some((1, Act::Step(-1))));
        assert_eq!(press(&mut focus, keys::DOWN), Some(3));
        assert_eq!(press(&mut focus, keys::RIGHT), Some(4));
        assert_eq!(press(&mut focus, keys::RIGHT), Some(4));
        assert_eq!(press(&mut focus, keys::UP), Some(1));
    }

    #[test]
    fn enter_presses_the_main_thing_only_where_asked() {
        let mut focus = Focus::default();
        let rect = Rect::new(0.0, 0.0, 10.0, 10.0);
        focus.add(1, rect, false);
        focus.on_key(keys::ENTER, false);
        assert_eq!(focus.act, None);
        focus.use_default();
        focus.on_key(keys::ENTER, true);
        assert_eq!(focus.act, None);
        focus.on_key(keys::ENTER, false);
        focus.end();
        assert_eq!(focus.add(1, rect, false), Act::Press);
        focus.forget();
        assert_eq!(focus.add(1, rect, false), Act::None);
    }

    #[test]
    fn the_pointer_takes_over_on_something_else() {
        let mut focus = Focus::default();
        focus.add(1, Rect::new(0.0, 0.0, 10.0, 10.0), false);
        focus.add(2, Rect::new(20.0, 0.0, 10.0, 10.0), false);
        press(&mut focus, keys::DOWN);
        focus.on_pointer((15.0, 5.0), false);
        focus.on_pointer((5.0, 5.0), false);
        assert!(focus.is_on(1));
        focus.on_pointer((25.0, 5.0), false);
        assert!(!focus.is_on(1));
        assert_eq!(press(&mut focus, keys::DOWN), Some(1));
    }
}
