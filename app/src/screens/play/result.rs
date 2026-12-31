//! Score page after a play.

use super::Setup;
use super::loading::{Album, Credits};
use crate::app::Game;
use crate::game::renderer::with_commas;
use crate::gfx::{BLACK, Color, Paint, Rect, WHITE};
use crate::ui::ease::{EASE, EASE_OUT, LINEAR};
use crate::ui::text;
use urlate_core::play::Play;
use urlate_core::rules::{Counts, Rank};

const RANK_RATIO: f32 = 295.0 / 344.0;
const FRAME: Color = Color::rgb(0xF3F3F3);

pub struct Outcome {
    pub at_ms: f64,
    /// The song went on after the end of the chart
    pub has_music: bool,
    pub counts: Counts,
    pub score: i64,
    pub max_combo: u32,
    pub accuracy: String,
    pub rank: Rank,
    /// Where notes were missed, as shares of the song
    misses: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Retry,
    Next,
}

impl Outcome {
    pub fn new(play: &Play, at_ms: f64, has_music: bool, song_ms: f64) -> Self {
        Self {
            at_ms,
            has_music,
            counts: play.counts,
            score: play.score,
            max_combo: play.max_combo,
            accuracy: format!("{:.1}", play.counts.accuracy()),
            rank: play.counts.rank(),
            misses: play.miss_points.iter().map(|at| (at / song_ms.max(1.0)) as f32).collect(),
        }
    }

    /// Opacity of the play field while the page takes over.
    pub fn field_opacity(&self, now: f64) -> f32 {
        1.0 - EASE.since(now, self.at_ms + if self.has_music { 0.0 } else { 500.0 }, 700.0)
    }

    pub fn is_open(&self, now: f64) -> bool {
        now >= self.at_ms + if self.has_music { 1000.0 } else { 2000.0 }
    }

    pub fn draw(&self, game: &mut Game, setup: &Setup, credits: &Credits, album: Option<&Album>) -> Option<Choice> {
        let start = self.at_ms + if self.has_music { 0.0 } else { 1000.0 };
        let page = EASE.since(game.now, start + 1000.0, 1000.0);
        if page < 1.0 {
            self.draw_opening(game, start);
        }
        if page <= 0.0 {
            return None;
        }
        game.canvas.save();
        game.canvas.fade(page);
        self.draw_head(game, setup, credits, album);
        self.draw_scores(game);
        let choice = draw_buttons(game);
        game.canvas.restore();
        choice
    }

    fn draw_opening(&self, game: &mut Game, start: f64) {
        let arrow = EASE_OUT.since(game.now, start, 1000.0);
        let size = game.u.vh(5.0);
        let icon = game.art.icon("nav-arrow-down-solid", size);
        let y = game.u.vh(5.0 + 10.0 * arrow);
        game.canvas.image_with(
            &icon,
            Rect::new((game.w - size) / 2.0, y, size, size),
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            WHITE.alpha(arrow),
        );
        let title = EASE_OUT.since(game.now, start + 300.0, 1000.0);
        let style = text(600, size, WHITE.alpha(title)).center();
        game.fonts.draw(&mut game.canvas, "RESULT", game.w / 2.0, game.u.vh(10.0 * title + 3.0), &style);
    }

    fn draw_head(&self, game: &mut Game, setup: &Setup, credits: &Credits, album: Option<&Album>) {
        let (w, h) = (game.w, game.h);
        let full = Rect::new(0.0, 0.0, w, h);
        game.canvas.rect(full, Color::rgb(0x222222));
        if let Some(album) = album {
            game.canvas.image_cover(&album.backdrop, full, 0.0, WHITE.alpha(0.15));
        }
        let decorations = game.art.image("backgrounds/decorations");
        game.canvas.save();
        game.canvas.set_additive(true);
        game.canvas.image_cover(&decorations, full, 0.0, WHITE.alpha(0.5));
        game.canvas.restore();

        let frame = Rect::new(game.u.vh(3.0), game.u.vh(3.0), game.u.vh(24.0), game.u.vh(24.0));
        game.canvas.rect(frame, WHITE);
        if let Some(album) = album {
            game.canvas.image_cover(&album.picture, frame.inset(game.u.vh(1.0), game.u.vh(1.0)), 0.0, WHITE);
        }

        let x = game.u.vh(29.0);
        let width = game.u.vw(35.0) - x;
        let title = text(600, game.u.vh(5.0), WHITE);
        let shown = game.fonts.ellipsize(&credits.title, &title, width.max(game.u.vw(18.0)));
        game.fonts.draw(&mut game.canvas, &shown, x, game.u.vh(6.5), &title);
        let artist = text(600, game.u.vh(3.0), FRAME);
        let shown = game.fonts.ellipsize(&credits.artist, &artist, width.max(game.u.vw(18.0)));
        game.fonts.draw(&mut game.canvas, &shown, x, game.u.vh(10.5), &artist);
        let level = text(700, game.u.vh(2.5), Color::rgb(0xBEBEBE));
        let (label, number) = setup.difficulty_text();
        let mut end = x + game.fonts.draw(&mut game.canvas, &number, x, game.u.vh(13.25), &level);
        let label = format!(" {label}{}", if setup.is_auto { " · AUTO" } else { "" });
        end += game.fonts.draw(&mut game.canvas, &label, end, game.u.vh(13.25), &level.weight(400));
        if setup.rate != 1.0 {
            let rate = format!(" · x{:.1}", setup.rate);
            game.fonts.draw(&mut game.canvas, &rate, end, game.u.vh(13.25), &level.weight(400));
        }

        let graph = Rect::new(x, game.u.vh(16.0), game.u.vw(20.0), game.u.vh(5.0));
        let y = graph.y + graph.h * 0.8;
        let px = game.u.px(1.0);
        let line = 5.0 * graph.h / 150.0;
        game.canvas.line((graph.x, y), (graph.right(), y), line.max(2.0 * px), false, WHITE);
        for miss in &self.misses {
            let at = graph.x + graph.w * miss;
            game.canvas.circle(at, y, graph.h * 0.1 + px * 0.5, WHITE);
            game.canvas.circle(at, y, graph.h * 0.1 - px * 0.5, Color::rgb(0xFF0000));
        }
        if self.misses.is_empty() {
            let style = text(500, game.u.vh(1.8), WHITE).right();
            game.fonts.draw(&mut game.canvas, "Perfect!", graph.right() - 3.0 * px, y - game.u.vh(1.8), &style);
        }
        game.fonts.draw(&mut game.canvas, "Miss Point", x, game.u.vh(22.4), &text(300, game.u.vh(2.0), WHITE));

        let style = text(600, game.u.vh(5.0), FRAME).center();
        game.fonts.draw(&mut game.canvas, "RESULT", w / 2.0, game.u.vh(12.5), &style);
        let size = game.u.vh(5.0);
        let icon = game.art.icon("nav-arrow-down-solid", size);
        game.canvas.image(&icon, Rect::new((w - size) / 2.0, game.u.vh(15.0), size, size));
        let name = text(200, game.u.vh(3.0), WHITE.alpha(0.35)).center();
        game.fonts.draw(&mut game.canvas, "URLATE", w / 2.0, h - game.u.vh(4.5), &name);
    }

    fn draw_scores(&self, game: &mut Game) {
        let middle = game.u.vh(52.5);
        let rank_width = game.u.vh(40.0) * RANK_RATIO;
        let left = (game.w - rank_width) / 2.0;

        let px = game.u.px(1.0);
        let label = text(400, game.u.vh(3.0), WHITE).right();
        let value = text(600, game.u.vh(5.0), WHITE).right();
        let x = left - game.u.vw(2.0);
        let mut y = middle - (game.u.vh(24.0) + 32.0 * px) / 2.0;
        let values = [
            ("Total Score", with_commas(self.score)),
            ("Max Combo", format!("{}x", self.max_combo)),
            ("Accuracy", format!("{}%", self.accuracy)),
        ];
        for (name, number) in values {
            game.fonts.draw(&mut game.canvas, name, x, y + game.u.vh(1.5), &label);
            game.fonts.draw(&mut game.canvas, &number, x, y + game.u.vh(5.5), &value);
            y += game.u.vh(8.0) + 16.0 * px;
        }

        let name = self.rank.name().to_lowercase();
        let back = game.art.image(&format!("ranks/{name}-back"));
        let area = Rect::new(left, game.u.vh(30.0), game.u.vh(45.0) * 0.77, game.u.vh(45.0));
        game.canvas.image_cover(&back, area, 0.0, Color::gray(0x45));
        let picture = game.art.image(&format!("ranks/{name}"));
        let hue = if self.rank == Rank::SS { rainbow(game.now) } else { 0.0 };
        let area = Rect::new(left, game.u.vh(30.0), rank_width, game.u.vh(40.0));
        game.canvas.image_turned(&picture, area, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE, hue);

        let style = text(600, game.u.vh(4.0), WHITE);
        let x = left + rank_width + game.u.vw(2.0);
        let counts = &self.counts;
        let rows = [
            ("Perfect", 0x57D147, counts.perfect),
            ("Great", 0x57D147, counts.great),
            ("Good", 0x43A7E0, counts.good),
            ("Bad", 0xB0675A, counts.bad),
            ("Miss", 0xED4E32, counts.miss),
            ("Bullet", 0xD4D4D4, counts.bullet),
        ];
        let widths = rows.map(|(name, ..)| game.fonts.measure(name, &style));
        let end = x + widths.into_iter().fold(0.0, f32::max) + game.u.vw(7.0);
        for (i, (name, color, count)) in rows.into_iter().enumerate() {
            let y = middle + game.u.vh(4.8) * (i as f32 - 2.5);
            let area = Rect::new(x, y, end - game.u.vw(7.0) - x, 1.0);
            let paint = if i == 0 {
                Paint::horizontal(area, Color::rgb(color), Color::rgb(0x43A7E0))
            } else {
                Paint::Solid(Color::rgb(color))
            };
            game.fonts.draw_painted(&mut game.canvas, name, x, y, &style, &paint);
            game.fonts.draw(&mut game.canvas, &count.to_string(), end, y, &style.right());
        }
    }
}

/// Hue of the SS image, in radians.
fn rainbow(now: f64) -> f32 {
    let t = (now / 2000.0).fract() as f32;
    let degrees = if t < 0.4 {
        LINEAR.at(t / 0.4) * 130.0
    } else if t < 0.6 {
        130.0 + (t - 0.4) / 0.2 * 130.0
    } else {
        260.0 + (t - 0.6) / 0.4 * 100.0
    };
    degrees.to_radians()
}

fn draw_buttons(game: &mut Game) -> Option<Choice> {
    let px = game.u.px(1.0);
    let height = game.u.vh(5.0);
    let next = Rect::new(game.w - game.u.vw(9.0), game.h - game.u.vh(3.0) - height, game.u.vw(7.0), height);
    let size = height + 2.0 * px;
    let retry = Rect::new(next.x - game.u.vw(0.5) - size, next.cy() - size / 2.0, size, size);

    let hover = game.ui.is_hot(retry);
    let hover = game.ui.fade("result retry", hover, 200.0, EASE);
    game.canvas.round_rect(retry, size / 2.0, WHITE.alpha(0.15 * hover));
    game.canvas.border(retry, size / 2.0, 2.0 * px, WHITE);
    let icon_size = game.u.vh(3.5);
    let icon = game.art.icon("retry", icon_size);
    game.canvas.image(&icon, Rect::centered(retry.cx(), retry.cy(), icon_size, icon_size));

    let hover = game.ui.is_hot(next);
    let hover = game.ui.fade("result next", hover, 200.0, EASE);
    game.canvas.round_rect(next, height / 2.0, WHITE.mix(Color::rgb(0xD8D8D8), hover));
    let style = text(800, game.u.vh(2.5), BLACK);
    let label_width = game.fonts.measure("Next", &style);
    let icon_width = game.u.vw(1.5);
    let x = next.cx() - (label_width + game.u.vw(0.5) + icon_width) / 2.0;
    game.fonts.draw(&mut game.canvas, "Next", x, next.cy(), &style);
    let icon_height = icon_width * 13.59 / 28.341;
    let icon = game.art.icon("next", icon_height);
    let area = Rect::new(x + label_width + game.u.vw(0.5), next.cy() - icon_height / 2.0, icon_width, icon_height);
    game.canvas.image_with(&icon, area, [0.0, 0.0, 1.0, 1.0], 0.0, BLACK);

    let is_retry = game.ui.is_clicked(retry);
    let is_next = game.ui.is_clicked(next);
    if is_retry { Some(Choice::Retry) } else { is_next.then_some(Choice::Next) }
}
