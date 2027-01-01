//! Choice between a new chart and a saved one.

use super::{DRAFT_FILE, Draft, Editor, TOAST_MS};
use crate::app::Game;
use crate::gfx::{Color, Rect, WHITE};
use crate::keys;
use crate::net::api::Track;
use crate::platform::files::{Picked, Picking};
use crate::ui::dialog::Question;
use crate::ui::scroll::{Look, Scroll};
use crate::ui::toast::Kind as ToastKind;
use crate::ui::{heading, text};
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
    chosen: usize,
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
        Self { is_choosing: false, chosen: 0, scroll: Scroll::default(), picking: None, draft, opening: None }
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

    fn draw_back(game: &mut Game, label: &str, x: f32, y: f32) -> bool {
        let vh = game.u.vh(1.0);
        game.icon("nav-arrow-left", x + vh, y, vh * 2.0, INK);
        let width = game.say(label, x + vh * 2.0, y, &heading(500, vh * 1.8, INK));
        game.ui.is_clicked(Rect::new(x - vh, y - vh * 2.0, width + vh * 4.0, vh * 4.0))
    }

    fn draw_choice(&mut self, game: &mut Game) -> Option<Go> {
        let (vw, vh, px) = (game.u.vw(1.0), game.u.vh(1.0), game.u.px(1.0).max(1.0));
        let (cx, cy) = (game.w / 2.0, game.h / 2.0);
        game.write("Editor", cx, vh * 8.0, &heading(700, vh * 3.4, INK).center());
        let is_left = Self::draw_back(game, "goto_game", vw * 3.0, vh * 4.5);
        let mut clicked = None;
        for (i, (icon, name)) in [("design-pencil", "New"), ("arrow-down-right-circle", "Load")].into_iter().enumerate()
        {
            let rect = Rect::centered(cx + vw * 7.0 * if i == 0 { -1.0 } else { 1.0 }, cy, vw * 10.0, vw * 10.0);
            let is_hot = game.ui.is_hot(rect);
            game.canvas.rect(rect, if is_hot { Color::rgb(0xF6F6F6) } else { WHITE });
            game.canvas.border(rect, 0.0, px, LINE);
            game.icon(icon, rect.cx(), rect.cy() - vh * 2.5, vw * 4.0, Color::rgb(0));
            game.write(name, rect.cx(), rect.cy() + vw * 2.0 + vh * 1.5, &heading(500, vh * 3.0, INK).center());
            if game.ui.is_clicked(rect) {
                clicked = Some(i);
            }
        }
        match clicked {
            Some(0) => self.is_choosing = true,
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
        game.write("Select Song", rect.cx(), rect.y + vh * 6.0, &heading(700, vh * 2.8, INK).center());

        let tracks = std::mem::take(&mut game.library.tracks);
        let count = tracks.len();
        let row = vh * 4.6;
        let area = Rect::new(rect.x + vw * 2.0, rect.y + vh * 10.0, rect.w - vw * 4.0, vh * 40.0);
        let content = row * count as f32;
        for (vk, is_down) in [(keys::UP, false), (keys::DOWN, true)] {
            if game.ui.is_key_or_repeat(vk) && count > 0 {
                self.chosen = if is_down { (self.chosen + 1).min(count - 1) } else { self.chosen.saturating_sub(1) };
                self.scroll.reveal(self.chosen as f32 * row, (self.chosen + 1) as f32 * row, area.h);
            }
        }
        let top = self.scroll.begin(&mut game.canvas, &mut game.ui, area, content);
        for (i, track) in tracks.iter().enumerate() {
            let line = Rect::new(area.x, top + row * i as f32, area.w - vw, row);
            if line.bottom() < area.y || line.y > area.bottom() {
                continue;
            }
            let is_chosen = i == self.chosen;
            if is_chosen || game.ui.is_hot(line) {
                game.canvas.round_rect(line, 5.0 * px, Color::rgb(if is_chosen { 0xE8E8E8 } else { 0xF6F6F6 }));
            }
            if game.ui.is_clicked(line) {
                self.chosen = i;
            }
            draw_track(game, track, line);
        }
        let look = Look {
            track: Color::rgb(0xF0F0F0),
            thumb: Color::rgb(0xCCCCCC),
            thumb_hover: Color::rgb(0x999999),
            width: 4.0 * px,
        };
        self.scroll.end(&mut game.canvas, &mut game.ui, "editor songs", area, content, px, look);
        game.library.tracks = tracks;

        let button = Rect::centered(rect.cx(), rect.bottom() - vh * 5.0, vw * 8.0, vh * 4.0);
        game.canvas.rect(button, if game.ui.is_hot(button) { Color::rgb(0xF0F0F0) } else { WHITE });
        game.canvas.border(button, 0.0, px, LINE);
        game.write("Select", button.cx(), button.cy(), &text(500, vh * 1.7, INK).center());
        let is_back = Self::draw_back(game, "cancel", vw * 3.0, vh * 4.5) || game.ui.is_key(keys::ESCAPE);
        if is_back {
            self.is_choosing = false;
        } else if (game.ui.is_clicked(button) || game.ui.is_key(keys::ENTER))
            && let Some(track) = game.library.tracks.get(self.chosen)
        {
            let author = game.account.nickname().unwrap_or("Guest");
            let pattern = Document::blank(&track.name, &track.producer, author, track.bpm);
            self.opening = Some(Opening { pattern, path: None, is_draft: false });
        }
        None
    }
}

fn draw_track(game: &mut Game, track: &Track, line: Rect) {
    let (vw, vh) = (game.u.vw(1.0), game.u.vh(1.0));
    let (name, producer) = (heading(600, vh * 1.7, INK), heading(400, vh * 1.5, Color::rgb(0x999999)).right());
    let title = game.fonts.ellipsize(&track.name, &name, line.w * 0.55);
    game.write(&title, line.x + vw * 0.8, line.cy(), &name);
    let maker = game.fonts.ellipsize(&track.producer, &producer, line.w * 0.35);
    game.write(&maker, line.right() - vw * 0.8, line.cy(), &producer);
}
