//! What a play needs from the network, and the screen shown until the player starts it.

use super::Setup;
use crate::app::{Game, Pending};
use crate::audio::Clip;
use crate::game::skin::Skin;
use crate::gfx::{BLACK, Color, Rect, Texture, WHITE};
use crate::net::client::{Freshness, Task};
use crate::net::http::NetError;
use crate::ui::backdrop::{Look, blurred};
use crate::ui::ease::{EASE, EASE_IN_OUT};
use crate::ui::text;
use std::f32::consts::TAU;
use std::sync::Arc;
use urlate_core::pattern::{Pattern, pattern_hash};

pub struct Chart {
    pub pattern: Arc<Pattern>,
    pub hash: String,
}

pub struct Album {
    pub picture: Arc<Texture>,
    pub backdrop: Arc<Texture>,
}

pub struct Loading {
    chart: Pending<Chart>,
    song: Pending<Arc<Clip>>,
    album: Pending<Album>,
    author: Option<Pending<Arc<Texture>>>,
    skin: Pending<Skin>,
}

/// Everything that is ready. The pictures may be missing.
pub struct Loaded {
    pub chart: Chart,
    pub song: Arc<Clip>,
    pub skin: Skin,
}

pub fn load_song(game: &Game, file: &str, resolution: &str) -> Pending<Arc<Clip>> {
    let path = format!("/tracks/{resolution}/{file}.ogg");
    game.client.run(move |link| {
        let bytes = link.file(&path, Freshness::Days(30))?;
        Clip::decode(bytes).map(Arc::new).map_err(|_| NetError::BadBody)
    })
}

pub fn load_skin(game: &Game, name: &str) -> Pending<Skin> {
    if name == "Default" {
        return Task::ready(Ok(Skin::default()));
    }
    let path = format!("/skins/{name}.json");
    game.client.run(move |link| {
        let bytes = link.file(&path, Freshness::Days(1))?;
        let value = serde_json::from_slice(&bytes).map_err(|_| NetError::BadBody)?;
        Skin::parse(&value).ok_or(NetError::BadBody)
    })
}

impl Loading {
    pub fn start(game: &Game, setup: &Setup) -> Self {
        let file = setup.track.file_name.clone();
        let chart_path = match setup.difficulty {
            Some(difficulty) => format!("/URLATE-patterns/{file}/{difficulty}.json"),
            None => format!("/URLATE-patterns/tutorial/0_{}.json", if game.lang.is_korean() { "ko" } else { "en" }),
        };
        let resolution = if setup.difficulty.is_some() || setup.test.is_some() {
            game.settings.sound.res.as_str()
        } else {
            "192kbps"
        };
        let album_res = game.settings.display.album_res;
        let song = load_song(game, &file, resolution);
        let chart = match &setup.test {
            Some(pattern) => Task::ready(Ok(Chart { pattern: pattern.clone(), hash: String::new() })),
            None => game.client.run(move |link| {
                let bytes = link.file(&chart_path, Freshness::Checked)?;
                let text = std::str::from_utf8(&bytes).map_err(|_| NetError::BadBody)?;
                let pattern = Pattern::parse(text).map_err(|_| NetError::BadBody)?;
                Ok(Chart { pattern: Arc::new(pattern), hash: pattern_hash(&bytes) })
            }),
        };
        Self {
            chart,
            song,
            album: game.client.run(move |link| {
                let image = link.album(&file, album_res)?;
                let backdrop = blurred(&image, Look { blur: 10.0, saturation: 1.0, brightness: 1.0 });
                Ok(Album { picture: Arc::new(Texture::from_straight(image)), backdrop: Arc::new(backdrop) })
            }),
            author: None,
            skin: load_skin(game, &game.settings.game.skin),
        }
    }

    pub fn update(&mut self, game: &Game) {
        self.song.poll();
        self.album.poll();
        self.skin.poll();
        if let Some(author) = &mut self.author {
            author.poll();
        } else if let Some(Ok(chart)) = self.chart.poll() {
            let name = chart.pattern.information.author.clone();
            self.author =
                Some(game.client.run(move |link| link.picture_of(&name).map(|p| Arc::new(Texture::from_straight(p)))));
        }
    }

    pub fn album(&self) -> Option<&Album> {
        self.album.get()?.as_ref().ok()
    }

    pub fn is_ready(&self) -> bool {
        matches!((self.chart.get(), self.song.get()), (Some(Ok(_)), Some(Ok(_)))) && self.skin.get().is_some()
    }

    /// Why the play cannot start.
    pub fn error(&self) -> Option<&NetError> {
        let chart = self.chart.get().and_then(|chart| chart.as_ref().err());
        chart.or_else(|| self.song.get().and_then(|song| song.as_ref().err()))
    }

    pub fn take(&mut self) -> Option<Loaded> {
        if !self.is_ready() {
            return None;
        }
        Some(Loaded {
            chart: self.chart.take()?.ok()?,
            song: self.song.take()?.ok()?,
            skin: self.skin.take()?.unwrap_or_default(),
        })
    }

    /* ---- Screen ------------------------------------------------------------------ */

    /// `since` is when the screen was opened.
    pub fn draw(&self, game: &mut Game, setup: &Setup, credits: &Credits, since: f64) {
        let (w, h) = (game.w, game.h);
        let px = game.u.px(1.0);
        game.canvas.rect(Rect::new(0.0, 0.0, w, h), Color::rgb(0x333333).alpha(0.2));

        let side = game.u.vw(28.0) + 6.0 * px;
        let below = game.u.vh(3.0 + 6.0 + 3.6 + 4.0 + 2.64) + 2.0 * px;
        let mut y = (h - side - below) / 2.0;
        let frame = Rect::new((w - side) / 2.0, y, side, side);
        game.canvas.shadow(frame, 0.0, 20.0 * px, Color::rgb(0x141414).alpha(0.5));
        game.canvas.rect(frame, WHITE);
        let picture = frame.inset(3.0 * px, 3.0 * px);
        match self.album() {
            Some(album) => game.canvas.image_cover(&album.picture, picture, 0.0, WHITE),
            None => game.canvas.rect(picture, Color::rgb(0x222222)),
        }

        let small = text(400, game.u.vh(1.8), BLACK);
        let info_height = game.u.vh(2.16) + 9.0 * px;
        let info = Rect::new(picture.x, picture.bottom() - info_height, picture.w, info_height);
        game.canvas.rect(info, WHITE);
        let middle = info.y + 6.0 * px + game.u.vh(1.08);
        let left = info.x + 10.0 * px;
        if !credits.author.is_empty() {
            let width = game.fonts.draw(&mut game.canvas, "Pattern by - ", left, middle, &small);
            game.fonts.draw(&mut game.canvas, &credits.author, left + width, middle, &small.weight(800));
        }
        let (label, level) = setup.difficulty_text();
        let right = info.right() - 10.0 * px;
        let width = game.fonts.draw(&mut game.canvas, &level, right, middle, &small.weight(800).right());
        let gap = game.fonts.measure(" ", &small);
        game.fonts.draw(&mut game.canvas, label, right - width - gap, middle, &small.right());

        y = frame.bottom() + game.u.vh(3.0);
        let title = text(800, game.u.vh(5.0), WHITE).center();
        let shown = game.fonts.ellipsize(&credits.title, &title, game.u.vw(90.0));
        game.fonts.draw(&mut game.canvas, &shown, w / 2.0, y + game.u.vh(3.0), &title);
        y += game.u.vh(6.0) + 2.0 * px;
        let artist = text(600, game.u.vh(3.0), WHITE.alpha(0.7)).center();
        let shown = game.fonts.ellipsize(&credits.artist, &artist, game.u.vw(90.0));
        game.fonts.draw(&mut game.canvas, &shown, w / 2.0, y + game.u.vh(1.8), &artist);
        y += game.u.vh(3.6 + 4.0 + 1.32);

        self.draw_state(game, y, since);
        let name = text(800, 16.0 * px, WHITE).right();
        game.fonts.draw(&mut game.canvas, "URLATE", game.u.vw(98.0), h - game.u.vh(2.0) - 9.6 * px, &name);
        if (setup.difficulty.is_some() || setup.test.is_some()) && !credits.comment.is_empty() {
            self.draw_author(game, &credits.comment);
        }
    }

    fn draw_state(&self, game: &mut Game, y: f32, since: f64) {
        let style = text(600, game.u.vh(2.2), WHITE).center();
        let ready = game.ui.fade("play ready", self.is_ready(), 500.0, EASE);
        let x = game.w / 2.0;
        if let Some(error) = self.error() {
            let message = format!("{} ({error})", game.lang.get("play_load_failed"));
            game.fonts.draw(&mut game.canvas, &message, x, y, &style);
            return;
        }
        if ready < 1.0 {
            let turn = ((game.now - since) / 800.0).fract() as f32 * TAU;
            let radius = game.u.vh(1.2);
            game.canvas.ring(x, y, radius, radius * 0.3, WHITE.alpha(0.2 * (1.0 - ready)));
            game.canvas.arc(x, y, radius, radius * 0.3, turn, TAU * 0.3, WHITE.alpha(0.9 * (1.0 - ready)));
        }
        if ready > 0.0 {
            let phase = ((game.now - since) / 1200.0) % 2.0;
            let swing = EASE_IN_OUT.at(if phase > 1.0 { 2.0 - phase } else { phase } as f32);
            let style = style.color(WHITE.alpha(ready * (1.0 - 0.6 * swing)));
            let prompt = game.lang.get("click_to_start").to_owned();
            game.fonts.draw(&mut game.canvas, &prompt, x, y, &style);
        }
    }

    fn draw_author(&self, game: &mut Game, comment: &str) {
        let px = game.u.px(1.0);
        let size = game.u.vh(5.0);
        let (x, y) = (game.u.vw(2.0), game.h - game.u.vh(2.0) - size);
        let icon = Rect::new(x, y, size, size);
        if let Some(Some(Ok(picture))) = self.author.as_ref().map(Task::get) {
            game.canvas.image_cover(picture, icon, size / 2.0, WHITE);
            game.canvas.border(icon, size / 2.0, px, WHITE);
        }
        let style = text(500, 14.4 * px, BLACK);
        let lines = game.fonts.wrap(comment, &style, game.u.vw(60.0));
        let width = lines.iter().map(|line| game.fonts.measure(line, &style)).fold(0.0, f32::max);
        let line_height = 14.4 * 1.2 * px;
        let height = lines.len() as f32 * line_height + game.u.vh(1.6);
        let bubble = Rect::new(icon.right() + game.u.vw(1.0), icon.cy() - height / 2.0, width + game.u.vw(1.0), height);
        game.canvas.round_rect(bubble, 0.4 * 14.4 * px, WHITE.alpha(0.8));
        let tip = (bubble.x - game.u.vw(0.4), bubble.cy());
        let edge = bubble.x;
        game.canvas.triangle(
            tip,
            (edge, bubble.cy() - game.u.vw(0.4)),
            (edge, bubble.cy() + game.u.vw(0.4)),
            WHITE.alpha(0.8),
        );
        for (i, line) in lines.iter().enumerate() {
            let y = bubble.y + game.u.vh(0.8) + line_height * (i as f32 + 0.5);
            game.fonts.draw(&mut game.canvas, line, bubble.x + game.u.vw(0.5), y, &style);
        }
    }

    /// Names shown before and after the play, which come from the chart once it is there.
    pub fn credits(&self, game: &Game, setup: &Setup) -> Credits {
        let chart = self.chart.get().and_then(|chart| chart.as_ref().ok());
        credits(game, setup, chart)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Credits {
    pub title: String,
    pub artist: String,
    pub author: String,
    pub comment: String,
}

pub fn credits(game: &Game, setup: &Setup, chart: Option<&Chart>) -> Credits {
    let title = setup.track.title(game.settings.general.detail_lang == "original").to_owned();
    match chart {
        Some(chart) => {
            let information = &chart.pattern.information;
            Credits {
                title,
                artist: information.producer.clone(),
                author: information.author.clone(),
                comment: information.comment.clone(),
            }
        }
        None => Credits { title, artist: setup.track.producer.clone(), ..Default::default() },
    }
}
