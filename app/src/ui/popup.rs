//! List that opens from a select box.

use super::ease::SWIFT;
use super::pointer::{Ui, id};
use super::scroll::{Look, Scroll};
use super::text;
use crate::app::Units;
use crate::gfx::{Canvas, Color, Fonts, Rect, WHITE};
use crate::keys;
use std::hash::Hash;

/// Longer lists scroll
const MAX_ROWS: usize = 8;
const LOOK: Look =
    Look { track: Color::rgb(0xEEEEEE), thumb: Color::rgb(0xBBBBBB), thumb_hover: Color::rgb(0x888888), width: 3.0 };

struct List {
    key: u64,
    anchor: Rect,
    options: Vec<String>,
    selected: usize,
    opened_ms: f64,
    scroll: Scroll,
    /// Row the list was last scrolled to
    revealed: Option<usize>,
}

#[derive(Default)]
pub struct Popup {
    list: Option<List>,
    picked: Option<(u64, usize)>,
}

impl Popup {
    pub fn is_open(&self) -> bool {
        self.list.is_some()
    }

    pub fn open(&mut self, now: f64, key: impl Hash, anchor: Rect, options: Vec<String>, selected: usize) {
        let (scroll, revealed) = (Scroll::default(), None);
        self.list = Some(List { key: id(key), anchor, options, selected, opened_ms: now, scroll, revealed });
    }

    /// What was picked for the select box since the last call.
    pub fn take(&mut self, key: impl Hash) -> Option<usize> {
        let key = id(key);
        let (_, picked) = self.picked.take_if(|(from, _)| *from == key)?;
        Some(picked)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, ui: &mut Ui, u: Units) {
        let Some(list) = &mut self.list else { return };
        let open = SWIFT.since(ui.now, list.opened_ms, 200.0);
        let row = u.vh(4.6);
        let pad = u.vh(0.6);
        let is_long = list.options.len() > MAX_ROWS;
        let content = row * list.options.len() as f32;
        let height = content.min(row * MAX_ROWS as f32) + pad * 2.0;
        let below = list.anchor.bottom() + u.vh(0.6);
        let y = if below + height > u.h - u.vh(1.0) { list.anchor.y - u.vh(0.6) - height } else { below };
        let rect = Rect::new(list.anchor.x, y.max(u.vh(1.0)), list.anchor.w, height);

        if ui.is_key(keys::UP) {
            list.selected = list.selected.saturating_sub(1);
        }
        if ui.is_key(keys::DOWN) {
            list.selected = (list.selected + 1).min(list.options.len().saturating_sub(1));
        }
        let mut picked = ui.is_key(keys::ENTER).then_some(list.selected);

        canvas.save();
        canvas.fade(open);
        canvas.translate(0.0, (open - 1.0) * u.vh(0.8));
        canvas.shadow(rect, 10.0 * u.px(1.0), u.vh(2.0), Color::rgb(0x323232).alpha(0.22));
        canvas.round_rect(rect, 10.0 * u.px(1.0), WHITE);
        let inner = rect.inset(pad, pad);
        if list.revealed.replace(list.selected) != Some(list.selected) {
            let top = row * list.selected as f32;
            list.scroll.reveal(top, top + row, inner.h);
        }
        let top = if is_long { list.scroll.begin(canvas, ui, inner, content) } else { inner.y };
        let width = if is_long { inner.w - 12.0 * u.px(1.0) } else { inner.w };
        for (i, option) in list.options.iter().enumerate() {
            let area = Rect::new(inner.x, top + row * i as f32, width, row);
            let is_selected = i == list.selected;
            let is_hot = ui.is_hot(area);
            let paper = if is_selected { 0xEBEBEB } else { 0xF4F4F4 };
            if is_selected || is_hot {
                canvas.round_rect(area, 7.0 * u.px(1.0), Color::rgb(paper));
            }
            let weight = if is_selected { 700 } else { 500 };
            let style = text(weight, u.vh(1.8), Color::rgb(0x404040));
            let shown = fonts.ellipsize(option, &style, area.w - u.vw(1.0));
            fonts.draw(canvas, &shown, area.x + u.vw(0.5), area.cy(), &style);
            if ui.is_clicked(area) {
                picked = Some(i);
            }
        }
        if is_long {
            let look = Look { width: LOOK.width * u.px(1.0).max(1.0), ..LOOK };
            list.scroll.end(canvas, ui, ("popup", list.key), inner, content, u.px(1.0), look);
        }
        canvas.restore();

        let is_left = ui.is_pressed_outside(rect) || ui.is_key(keys::ESCAPE) || ui.wheel != 0.0;
        if let Some(picked) = picked {
            self.picked = Some((list.key, picked));
            self.list = None;
            ui.swallow();
        } else if is_left {
            self.list = None;
            ui.swallow();
        }
    }
}
