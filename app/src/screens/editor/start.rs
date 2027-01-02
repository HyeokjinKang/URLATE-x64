//! Choice between a new chart and a saved one.

use super::{DRAFT_FILE, Draft, Editor, TOAST_MS};
use crate::app::Game;
use crate::gfx::{BLACK, Color, Rect, WHITE};
use crate::keys;
use crate::net::api::Track;
use crate::platform::files::{Picked, Picking};
use crate::ui::dialog::Question;
use crate::ui::scroll::{Look, Scroll};
use crate::ui::toast::Kind as ToastKind;
use crate::ui::{heading, keycap};
use std::fs;
use std::path::PathBuf;
use urlate_core::editor::{Document, PATTERN_VERSION};
use urlate_core::pattern::Pattern;

const INK: Color = Color::rgb(0x555555);
const LINE: Color = Color::rgb(0xBBBBBB);
const QUESTION: &str = "editor restore";

pub enum Go {
    /// Back to the menu of the game
    Game,
    Edit(Box<Editor>),
}

/// A chart that waits for the list of tracks.
struct Opening {
    pattern: Pattern,
    path: Option<PathBuf>,
    is_draft: bool,
}

pub struct Start {
    is_choosing: bool,
    /// Song marked with the arrow keys
    cursor: Option<usize>,
    pointer: Option<(f32, f32)>,
    scroll: Scroll,
    picking: Option<Picking>,
    draft: Option<Draft>,
    opening: Option<Opening>,
}

impl Start {
    pub fn new(game: &mut Game) -> Self {
        let draft = game.storage().load::<Draft>(DRAFT_FILE);
        if let Some(draft) = &draft {
            let text = |key: &str| game.lang.get(key).to_owned();
            let question = Question {
                title: text("editor_restore_title"),
                message: text("editor_restore").replace("{name}", &draft.pattern.information.track),
                buttons: vec![text("editor_restore_yes"), text("editor_restore_no")],
                is_waiting: true,
                ..Default::default()
            };
            game.dialog.ask(game.now, QUESTION, question);
        }
        Self {
            is_choosing: false,
            cursor: None,
            pointer: None,
            scroll: Scroll::default(),
            picking: None,
            draft,
            opening: None,
        }
    }

    pub fn frame(&mut self, game: &mut Game) -> Option<Go> {
        if game.library.tracks.is_empty() && game.library.has_failed() {
            game.library.load(&game.client);
        }
        if self.take_answers(game) {
            return Some(Go::Game);
        }
        if let Some(editor) = self.open(game) {
            return Some(Go::Edit(editor));
        }
        let px = game.u.px(1.0).max(1.0);
        game.write("Editor", game.w / 2.0, px * 72.7, &heading(700, px * 24.0, BLACK).center());
        if self.is_choosing { self.draw_songs(game) } else { self.draw_choice(game) }
    }

    /// Returns whether the question about the draft was closed without an answer.
    fn take_answers(&mut self, game: &mut Game) -> bool {
        if let Some(answer) = game.dialog.take(QUESTION) {
            let draft = self.draft.take();
            match answer.button {
                Some(0) => {
                    self.opening = draft.map(|Draft { pattern, path }| Opening { pattern, path, is_draft: true });
                }
                Some(_) => game.storage().remove(DRAFT_FILE),
                None => return true,
            }
        }
        match self.picking.as_ref().map_or(Picked::NotYet, Picking::take) {
            Picked::NotYet => {}
            Picked::Canceled => self.picking = None,
            Picked::File(path) => {
                self.picking = None;
                let loaded = fs::read_to_string(&path)
                    .map_err(|error| error.to_string())
                    .and_then(|text| Pattern::parse(&text).map_err(|error| error.to_string()));
                match loaded {
                    Ok(mut pattern) => {
                        pattern.information.version = PATTERN_VERSION.into();
                        self.opening = Some(Opening { pattern, path: Some(path), is_draft: false });
                    }
                    Err(error) => {
                        let title = game.lang.get("editor_toast_open_failed");
                        game.toasts.show(game.now, ToastKind::Error, title, &error, Some(TOAST_MS));
                    }
                }
            }
        }
        false
    }

    /// The editor for the chart that was opened, once the tracks are there.
    fn open(&mut self, game: &mut Game) -> Option<Box<Editor>> {
        let first = game.library.tracks.first()?;
        let Opening { pattern, path, is_draft } = self.opening.take()?;
        let name = &pattern.information.track;
        let track = game.library.tracks.iter().find(|track| track.name == *name).unwrap_or(first).clone();
        let mut editor = Editor::new(game, pattern, track, path);
        if is_draft {
            editor.doc.mark_unsaved();
        }
        Some(Box::new(editor))
    }

    fn draw_back(game: &mut Game, label: &str, key: Option<&str>, x: f32, y: f32) -> bool {
        let vh = game.u.vh(1.0);
        game.icon("nav-arrow-left", x + vh, y, vh * 2.0, BLACK);
        let mut width = game.say(label, x + vh * 2.0, y, &heading(400, vh * 1.8, BLACK));
        if let Some(key) = key {
            width += game.u.vw(0.6);
            width += keycap::key(game, key, x + vh * 2.0 + width, y, keycap::Look::gray(vh * 1.1));
        }
        game.ui.is_clicked(Rect::new(x - vh, y - vh * 2.0, width + vh * 4.0, vh * 4.0))
    }

    fn draw_choice(&mut self, game: &mut Game) -> Option<Go> {
        let (vw, vh, px) = (game.u.vw(1.0), game.u.vh(1.0), game.u.px(1.0).max(1.0));
        let (cx, cy) = (game.w / 2.0, game.h / 2.0);
        let is_left = Self::draw_back(game, "goto_game", None, vw * 3.0, vh * 5.6);
        let mut clicked = None;
        for (i, (icon, name)) in [("design-pencil", "New"), ("arrow-down-right-circle", "Load")].into_iter().enumerate()
        {
            let rect = Rect::centered(cx + vw * 7.0 * if i == 0 { -1.0 } else { 1.0 }, cy, vw * 10.0, vw * 10.0);
            let is_hot = game.ui.is_hot(rect);
            game.canvas.rect(rect, if is_hot { Color::rgb(0xF6F6F6) } else { WHITE });
            game.canvas.border(rect, 0.0, px, LINE);
            game.icon(icon, rect.cx(), rect.cy() - vh * 2.9, vw * 4.0, BLACK);
            game.write(name, rect.cx(), rect.cy() + vw * 2.0 + vh, &heading(500, vh * 3.0, BLACK).center());
            if game.ui.is_clicked(rect) {
                clicked = Some(i);
            }
        }
        match clicked {
            Some(0) => {
                self.is_choosing = true;
                self.cursor = None;
                self.scroll = Scroll::default();
            }
            Some(_) if self.picking.is_none() => self.picking = Some(game.pick_file(None)),
            _ => {}
        }
        (is_left || game.ui.is_key(keys::ESCAPE)).then_some(Go::Game)
    }

    fn draw_songs(&mut self, game: &mut Game) -> Option<Go> {
        let (vw, vh, px) = (game.u.vw(1.0), game.u.vh(1.0), game.u.px(1.0).max(1.0));
        let rect = Rect::centered(game.w / 2.0, game.h / 2.0, vw * 30.0, vh * 60.0);
        game.canvas.rect(rect, WHITE);
        game.canvas.border(rect, 0.0, px, LINE);
        let title = rect.y + vh * 4.3 + px * 14.4;
        game.write("Select Song", rect.cx(), title, &heading(700, px * 24.0, BLACK).center());

        let tracks = std::mem::take(&mut game.library.tracks);
        let row = vh * 4.6;
        let area = Rect::new(rect.x + vw * 2.0, title + px * 14.4 + vh * 2.3, rect.w - vw * 4.0, row * 10.0);
        let content = row * tracks.len() as f32;
        let has_moved = std::mem::replace(&mut self.pointer, game.ui.pointer) != game.ui.pointer;
        if has_moved && game.ui.is_over(area) {
            self.cursor = None;
        }
        let (mut hovered, mut opened) = (None, None);
        let top = self.scroll.begin(&mut game.canvas, &mut game.ui, area, content);
        for (i, track) in tracks.iter().enumerate() {
            let line = Rect::new(area.x, top + row * i as f32, area.w - vw, row);
            if line.bottom() < area.y || line.y > area.bottom() {
                continue;
            }
            if game.ui.is_hot(line) {
                hovered = Some(i);
            }
            if game.ui.is_clicked(line) {
                opened = Some(i);
            }
            let is_marked = self.cursor == Some(i);
            if is_marked || self.cursor.is_none() && hovered == Some(i) {
                game.canvas.round_rect(line, vh * 0.4, Color::rgb(if is_marked { 0xE4E4E4 } else { 0xF0F0F0 }));
            }
            draw_track(game, track, line, if is_marked { Color::rgb(0x333333) } else { INK });
        }
        let look = Look {
            track: Color::rgb(0xEEEEEE),
            thumb: Color::rgb(0x999999),
            thumb_hover: Color::rgb(0x777777),
            width: vh * 0.5,
        };
        self.scroll.end(&mut game.canvas, &mut game.ui, "editor songs", area, content, px, look);

        for (vk, step) in [(keys::UP, -1), (keys::DOWN, 1)] {
            if game.ui.is_key_or_repeat(vk)
                && let Some(next) = next_song(self.cursor.or(hovered), step, tracks.len())
            {
                self.cursor = Some(next);
                self.scroll.reveal(next as f32 * row, (next + 1) as f32 * row, area.h);
            }
        }
        if game.ui.is_key(keys::ENTER) {
            opened = opened.or(self.cursor);
        }
        if let Some(track) = opened.and_then(|i| tracks.get(i)) {
            let author = game.account.nickname().unwrap_or("Guest");
            let pattern = Document::blank(&track.name, &track.producer, author, track.bpm);
            self.opening = Some(Opening { pattern, path: None, is_draft: false });
        }
        game.library.tracks = tracks;

        if Self::draw_back(game, "cancel", Some("ESC"), vw * 3.0, vh * 5.6) || game.ui.is_key(keys::ESCAPE) {
            self.is_choosing = false;
        }
        None
    }
}

/// The song that an arrow key goes to, the first one when none is marked.
fn next_song(from: Option<usize>, step: isize, count: usize) -> Option<usize> {
    from.map_or(Some(0), |from| from.checked_add_signed(step)).filter(|next| *next < count)
}

fn draw_track(game: &mut Game, track: &Track, line: Rect, ink: Color) {
    let (vw, vh) = (game.u.vw(1.0), game.u.vh(1.0));
    let (name, producer) = (heading(600, vh * 1.7, ink), heading(400, vh * 1.5, Color::rgb(0x999999)).right());
    let title = game.fonts.ellipsize(&track.name, &name, line.w * 0.55);
    game.write(&title, line.x + vw * 0.8, line.cy(), &name);
    let maker = game.fonts.ellipsize(&track.producer, &producer, line.w * 0.35);
    game.write(&maker, line.right() - vw * 0.8, line.cy(), &producer);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_keys_stay_in_the_list() {
        assert_eq!(next_song(None, -1, 3), Some(0));
        assert_eq!(next_song(Some(1), 1, 3), Some(2));
        assert_eq!(next_song(Some(2), 1, 3), None);
        assert_eq!(next_song(Some(0), -1, 3), None);
        assert_eq!(next_song(None, 1, 0), None);
    }
}
