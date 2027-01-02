//! Question in the middle of the screen.

use super::ease::{EASE, SWIFT};
use super::pointer::{PRESSED, Ui, id};
use super::text;
use crate::app::Units;
use crate::gfx::{Canvas, Color, Fonts, Rect, WHITE};
use crate::keys;
use crate::sounds::Cue;
use std::hash::Hash;

const INK: Color = Color::rgb(0x333333);
const SOFT: Color = Color::rgb(0x6B7079);
const FILL: Color = Color::rgb(0xF0F1F3);
const ACCENT: Color = Color::rgb(0x1788DE);
const FADE_MS: f64 = 250.0;

#[derive(Debug, Clone, Default)]
pub struct Question {
    pub title: String,
    pub message: String,
    /// The first one is what Enter does
    pub buttons: Vec<String>,
    /// Things to choose from, with the index of the current one
    pub choices: Vec<String>,
    pub chosen: usize,
    /// Closing does not answer the question
    pub is_waiting: bool,
    /// Only a button closes it
    pub is_required: bool,
    /// Share of the work that is done, for a bar above the buttons
    pub progress: Option<f32>,
    /// The buttons are heard
    pub has_sound: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// None: closed without a button
    pub button: Option<usize>,
    pub choice: usize,
}

struct Open {
    key: u64,
    question: Question,
    opened_ms: f64,
    closed_ms: Option<f64>,
}

#[derive(Default)]
pub struct Dialog {
    open: Option<Open>,
    answer: Option<(u64, Answer)>,
}

impl Dialog {
    pub fn is_open(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.closed_ms.is_none())
    }

    /// Whether this question is the open one.
    pub fn is_asking(&self, key: impl Hash) -> bool {
        let key = id(key);
        self.open.as_ref().is_some_and(|open| open.key == key && open.closed_ms.is_none())
    }

    pub fn ask(&mut self, now: f64, key: impl Hash, question: Question) {
        self.open = Some(Open { key: id(key), question, opened_ms: now, closed_ms: None });
        self.answer = None;
    }

    /// Something to read, with one button.
    pub fn tell(&mut self, now: f64, title: &str, message: &str) {
        let question = Question {
            title: title.to_owned(),
            message: message.to_owned(),
            buttons: vec!["OK".into()],
            ..Default::default()
        };
        self.ask(now, "tell", question);
    }

    pub fn close(&mut self, now: f64, key: impl Hash) {
        let key = id(key);
        if let Some(open) = self.open.as_mut().filter(|open| open.key == key) {
            open.closed_ms.get_or_insert(now);
        }
    }

    /// Move the bar of a question.
    pub fn set_progress(&mut self, key: impl Hash, share: f32) {
        let key = id(key);
        if let Some(open) = self.open.as_mut().filter(|open| open.key == key) {
            open.question.progress = Some(share);
        }
    }

    pub fn take(&mut self, key: impl Hash) -> Option<Answer> {
        let key = id(key);
        Some(self.answer.take_if(|(from, _)| *from == key)?.1)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, ui: &mut Ui, u: Units) {
        self.open.take_if(|open| open.closed_ms.is_some_and(|at| ui.now - at >= FADE_MS));
        let Some(open) = &mut self.open else { return };
        let is_closing = open.closed_ms.is_some();
        let shown = EASE.since(ui.now, open.opened_ms, FADE_MS)
            * (1.0 - open.closed_ms.map_or(0.0, |at| EASE.since(ui.now, at, FADE_MS)));
        let px = u.px(1.0).max(0.8);
        let question = &mut open.question;

        let title = text(700, 16.0 * px, INK);
        let message = text(500, 13.0 * px, SOFT);
        let label = text(700, 13.0 * px, INK).center();
        let pad = 22.0 * px;
        let widest = 420.0 * px - pad * 2.0;
        let titles = fonts.wrap(&question.title, &title, widest);
        let lines =
            if question.message.is_empty() { Vec::new() } else { fonts.wrap(&question.message, &message, widest) };
        let mut inner = titles.iter().map(|line| fonts.measure(line, &title)).fold(256.0 * px, f32::max);
        inner = lines.iter().map(|line| fonts.measure(line, &message)).fold(inner, f32::max);

        let (title_line, message_line) = (22.4 * px, 19.5 * px);
        let columns = if question.choices.is_empty() { 1 } else { question.choices.len().div_ceil(8).max(1) };
        let rows = question.choices.len().div_ceil(columns);
        let choice_height = 32.0 * px;
        let gap = 14.0 * px;
        let button_height = 36.0 * px;
        let space = if titles.is_empty() || lines.is_empty() { 0.0 } else { 4.0 * px };
        let mut height =
            pad * 2.0 - 4.0 * px + title_line * titles.len() as f32 + space + message_line * lines.len() as f32;
        if rows > 0 {
            height += gap + choice_height * rows as f32;
        }
        let bar_height = 6.0 * px;
        if question.progress.is_some() {
            height += gap + bar_height;
        }
        if !question.buttons.is_empty() {
            height += gap + button_height;
        }
        let rect = Rect::centered(u.w / 2.0, u.h / 2.0, inner + pad * 2.0, height);

        ui.cover(is_closing);
        canvas.save();
        canvas.fade(shown);
        canvas.frost(Rect::new(0.0, 0.0, u.w, u.h), 0.0, 3.0 * px, Color::rgb(0x141820).alpha(0.45));
        let grow = 0.96 + 0.04 * SWIFT.since(ui.now, open.opened_ms, 400.0);
        canvas.scale_about(rect.cx(), rect.cy(), grow);
        canvas.shadow(rect, pad, 40.0 * px, Color::rgb(0x141820).alpha(0.25));
        canvas.round_rect(rect, pad, WHITE);

        let mut y = rect.y + pad - 2.0 * px;
        for line in &titles {
            fonts.draw(canvas, line, rect.x + pad, y + title_line / 2.0, &title);
            y += title_line;
        }
        y += space;
        for line in &lines {
            fonts.draw(canvas, line, rect.x + pad, y + message_line / 2.0, &message);
            y += message_line;
        }
        if rows > 0 {
            y += gap;
            let width = inner / columns as f32;
            for (i, choice) in question.choices.iter().enumerate() {
                let (column, row) = (i / rows, i % rows);
                let area = Rect::new(
                    rect.x + pad + width * column as f32,
                    y + choice_height * row as f32,
                    width - 4.0 * px,
                    choice_height - 4.0 * px,
                );
                let is_chosen = i == question.chosen;
                let is_hot = ui.is_hot(area);
                if is_chosen || is_hot {
                    canvas.round_rect(area, 8.0 * px, if is_chosen { ACCENT.alpha(0.12) } else { FILL });
                }
                let style =
                    message.weight(if is_chosen { 700 } else { 500 }).color(if is_chosen { ACCENT } else { INK });
                let shown = fonts.ellipsize(choice, &style, area.w - 20.0 * px);
                fonts.draw(canvas, &shown, area.x + 10.0 * px, area.cy(), &style);
                if ui.is_clicked(area) {
                    question.chosen = i;
                }
            }
            y += choice_height * rows as f32;
        }
        if let Some(share) = question.progress {
            y += gap;
            let bar = Rect::new(rect.x + pad, y, inner, bar_height);
            canvas.round_rect(bar, bar_height / 2.0, FILL);
            let width = (inner * share.clamp(0.0, 1.0)).max(bar_height);
            canvas.round_rect(Rect::new(bar.x, bar.y, width, bar_height), bar_height / 2.0, ACCENT);
            y += bar_height;
        }
        let mut button = None;
        if !question.buttons.is_empty() {
            y += gap;
            let count = question.buttons.len() as f32;
            let space = 8.0 * px;
            let width = (inner - space * (count - 1.0)) / count;
            for (i, name) in question.buttons.iter().enumerate() {
                let area = Rect::new(rect.x + pad + (width + space) * i as f32, y, width, button_height);
                let key = ("dialog", open.key, i);
                let hover = ui.is_hot(area);
                let hover = ui.fade(key, hover, 150.0, EASE);
                let depth = if question.has_sound { PRESSED } else { 1.0 };
                let scale = ui.press(key, area, depth);
                if question.has_sound {
                    ui.touch(key, area);
                }
                canvas.save();
                canvas.scale_about(area.cx(), area.cy(), scale);
                let (paper, ink) = if i == 0 { (ACCENT, WHITE) } else { (FILL, INK) };
                canvas.round_rect(area, button_height / 2.0, paper.mix(Color::rgb(0), 0.08 * hover));
                fonts.draw(canvas, name, area.cx(), area.cy(), &label.color(ink));
                canvas.restore();
                if ui.is_clicked(area) {
                    button = Some(Some(i));
                }
            }
        }
        canvas.restore();

        let is_new = ui.now <= open.opened_ms;
        if !is_closing && !is_new {
            if ui.is_key(keys::ENTER) && !question.buttons.is_empty() && !question.is_waiting {
                button = Some(Some(0));
            } else if !question.is_required
                && (ui.is_key(keys::ESCAPE) || (ui.is_clicked_outside(rect) && !question.is_waiting))
            {
                button = Some(None);
            }
            if let Some(button) = button {
                self.answer = Some((open.key, Answer { button, choice: question.chosen }));
                open.closed_ms = Some(ui.now);
                if question.has_sound && button.is_some() {
                    ui.play(Cue::Select);
                }
                ui.swallow();
            }
        }
        ui.cover(false);
    }
}
