//! Warning shown at the start, the videos after it and the logo that leads to the menu.

use super::home::{Entry, HomeScreen};
use crate::app::{Game, Screen};
use crate::gfx::{BLACK, Color, Rect, WHITE};
use crate::ui::ease::EASE;
use crate::ui::movie::Movie;
use crate::ui::text;

/// The warning can be read for this long at least
const READING_MS: f64 = 3000.0;
const BODY_DELAY_MS: f64 = 1000.0;
const FADE_MS: f64 = 500.0;
const LOGO_MS: f64 = 1000.0;
/// The menu opens without the theme or an answer about the account after this time
const PATIENCE_MS: f64 = 10_000.0;

macro_rules! movie {
    ($name:literal) => {
        Movie::new(
            include_bytes!(concat!("../../assets/videos/", $name, ".webp")),
            include_bytes!(concat!("../../assets/videos/", $name, ".ogg")),
        )
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Warning,
    /// Index of the video
    Movie(usize),
    Logo,
}

pub struct IntroScreen {
    stage: Stage,
    since: f64,
    /// When the stage began to fade out
    left_ms: Option<f64>,
    movies: [Movie; 2],
}

impl IntroScreen {
    pub fn new(game: &mut Game) -> Self {
        let resolution = game.settings.sound.res.clone();
        game.music.prepare_theme(&game.client, &resolution);
        let movies = [movie!("croissant"), movie!("coupyworks")];
        Self { stage: Stage::Warning, since: game.now, left_ms: None, movies }
    }

    fn is_loaded(&mut self, game: &mut Game) -> bool {
        let is_settled = game.music.is_theme_settled() && !game.account.is_loading();
        let are_movies_ready = self.movies.iter_mut().all(Movie::is_ready);
        game.art.is_ready() && are_movies_ready && (is_settled || game.now - self.since > PATIENCE_MS)
    }

    fn next(&self) -> Stage {
        match self.stage {
            Stage::Warning => Stage::Movie(0),
            Stage::Movie(i) if i + 1 < self.movies.len() => Stage::Movie(i + 1),
            _ => Stage::Logo,
        }
    }

    fn draw(&mut self, game: &mut Game, stage: Stage, is_ready: bool) {
        let full = Rect::new(0.0, 0.0, game.w, game.h);
        match stage {
            Stage::Warning => {
                game.canvas.rect(full, BLACK);
                self.draw_warning(game, is_ready);
            }
            Stage::Movie(i) => {
                game.canvas.rect(full, BLACK);
                if let Some(frame) = self.movies[i].frame(game.now) {
                    game.canvas.image_cover(&frame, full, 0.0, WHITE);
                }
            }
            Stage::Logo => draw_logo(game),
        }
    }

    fn draw_warning(&self, game: &mut Game, is_ready: bool) {
        let u = game.u;
        let cx = game.w / 2.0;
        let style = text(400, u.vh(2.5), WHITE).center();
        let body = game.lang.get("warning_body").to_owned();
        let lines = game.fonts.wrap(&body, &style, u.vw(90.0));
        let pitch = u.vh(3.75);
        let pad = u.vh(5.0);
        let height = pitch * lines.len() as f32 + pad * 2.0;
        let top = game.h / 2.0 - (height + u.vh(5.8 + 5.0 + 2.4)) / 2.0;
        game.say("warning", cx, top + u.vh(2.4), &text(700, u.vh(4.0), Color::rgb(0xF1D94D)).center());

        let elapsed = game.now - self.since;
        let shown = EASE.since(elapsed, BODY_DELAY_MS, FADE_MS);
        let top = top + u.vh(5.8);
        for (i, line) in lines.iter().enumerate() {
            let y = top + pad + pitch * (i as f32 + 0.5);
            game.write(line, cx, y, &style.color(WHITE.alpha(shown)));
        }
        let widest = lines.iter().map(|line| game.fonts.measure(line, &style)).fold(0.0, f32::max);
        let shown = EASE.since(elapsed, READING_MS, FADE_MS);
        let line = Rect::centered(cx, top + height, widest + u.vw(10.0), u.vh(0.1).max(1.0));
        game.canvas.rect(line, Color::rgb(0x555555).alpha(shown));
        let key = if is_ready { "press_any" } else { "loading" };
        let style = text(400, u.vh(2.0), Color::rgb(0xAAAAAA).alpha(shown)).center();
        game.say(key, cx, top + height + u.vh(6.2), &style);
    }
}

pub(super) fn draw_logo(game: &mut Game) {
    let full = Rect::new(0.0, 0.0, game.w, game.h);
    let background = game.art.image("backgrounds/loading");
    game.canvas.image_cover(&background, full, 0.0, WHITE);
    let logo = game.art.image("brand/logo-lite-mark");
    let width = game.u.vw(25.0);
    game.canvas.image(&logo, Rect::centered(full.cx(), full.cy(), width, width * 612.0 / 1000.0));
}

impl Screen for IntroScreen {
    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>> {
        let full = Rect::new(0.0, 0.0, game.w, game.h);
        let elapsed = game.now - self.since;
        let is_ready = self.stage != Stage::Warning || self.is_loaded(game) && elapsed >= READING_MS;
        if self.stage == Stage::Logo && elapsed >= LOGO_MS {
            draw_logo(game);
            return Some(Box::new(HomeScreen::new(game, Entry::Start)));
        }
        let is_skipped = is_ready && (game.ui.is_clicked(full) || !game.ui.keys.is_empty());
        let is_over = matches!(self.stage, Stage::Movie(i) if self.movies[i].is_over());
        if self.stage != Stage::Logo && self.left_ms.is_none() && (is_skipped || is_over) {
            self.left_ms = Some(game.now);
            if let Stage::Movie(i) = self.stage {
                self.movies[i].stop(&game.audio);
            }
        }
        if self.left_ms.is_some_and(|at| game.now - at >= FADE_MS) {
            self.stage = self.next();
            self.since = game.now;
            self.left_ms = None;
            if let Stage::Movie(i) = self.stage {
                self.movies[i].play(&mut game.audio, game.now);
            }
        }

        let leaving = self.left_ms.map_or(0.0, |at| EASE.since(game.now, at, FADE_MS));
        if leaving > 0.0 {
            self.draw(game, self.next(), is_ready);
        }
        game.canvas.save();
        game.canvas.fade(1.0 - leaving);
        self.draw(game, self.stage, is_ready);
        game.canvas.restore();
        None
    }
}
