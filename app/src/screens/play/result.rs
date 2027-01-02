//! Score page after a play.

use super::Setup;
use super::loading::{Album, Credits};
use super::reveal::{self, CUT, RANK, Reveal, SHOW};
use super::timing::Graph;
use crate::app::Game;
use crate::gfx::{BLACK, Color, Paint, Rect, WHITE};
use crate::numbers::with_commas;
use crate::sounds::Cue;
use crate::ui::ease::{EASE, EASE_OUT, Ease, LINEAR};
use crate::ui::pointer::PRESSED_LARGE;
use crate::ui::rank::{Part, Shape, color};
use crate::ui::text;
use urlate_core::play::Play;
use urlate_core::rules::{Counts, Rank};

const FRAME: Color = Color::rgb(0xF3F3F3);
const GRAY: Color = Color::rgb(0xBEBEBE);
const FIELD_FADE_MS: f64 = 700.0;

const EASE_IN: Ease = Ease(0.42, 0.0, 1.0, 1.0);
/// The halves of the rank come together.
const SLAM: Ease = Ease(0.7, 0.0, 1.0, 1.0);
const SETTLE: Ease = Ease(0.16, 1.0, 0.3, 1.0);
const SLICE: Ease = Ease(0.5, 0.0, 0.2, 1.0);
/// When the halves of the rank and the line between them set off, and how long they take
const SLAM_STEP: f64 = 14.5;
const SLAM_STEPS: f64 = 1.5;
/// Width of the lines along the cuts, in units of the letter
const TRAIL: f32 = 9.0;
/// How far such a line grows
const TRAIL_LENGTH: f32 = 8000.0;
const SS_COLORS: [Color; 3] = [Color::rgb(0xEB65F7), Color::rgb(0x77B5F4), Color::rgb(0x30FFCD)];
const RAINBOW_MS: f64 = 6000.0;

pub struct Outcome {
    pub at_ms: f64,
    /// The song went on after the end of the chart
    pub has_music: bool,
    pub counts: Counts,
    pub score: i64,
    pub max_combo: u32,
    pub accuracy: String,
    pub rank: Rank,
    graph: Graph,
    reveal: Reveal,
    is_ranked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Retry,
    Next,
}

impl Outcome {
    /// `beats` is where the song is, if it goes on.
    pub fn new(play: &Play, at_ms: f64, beats: Option<f64>, song_ms: f64) -> Self {
        let song = beats.map(|beats| (beats, play.timing().bpm_at(beats) * play.options.rate));
        Self {
            at_ms,
            has_music: beats.is_some(),
            counts: play.counts,
            score: play.score,
            max_combo: play.max_combo,
            accuracy: format!("{:.1}", play.counts.accuracy()),
            rank: play.counts.rank(),
            graph: Graph::new(play, song_ms),
            reveal: Reveal::new(at_ms, song),
            is_ranked: false,
        }
    }

    /// Show everything that is still to come.
    pub fn finish(&mut self, now: f64) {
        self.reveal.finish(now);
    }

    /// Opacity of the play field while the page takes over.
    pub fn field_opacity(&self, now: f64) -> f32 {
        1.0 - EASE.since(now, self.at_ms, FIELD_FADE_MS)
    }

    pub fn draw(&mut self, game: &mut Game, setup: &Setup, credits: &Credits, album: Option<&Album>) -> Option<Choice> {
        let at = self.reveal.at(game.now);
        // The key that skips the rest does not press a button as well.
        let takes_keys = self.is_ranked;
        if at >= RANK && !self.is_ranked {
            self.is_ranked = true;
            if self.has_music {
                game.ui.play(Cue::Rank);
            }
        }
        let page = reveal::ease(at, 3.0, 4.0, EASE);
        if page < 1.0 {
            draw_opening(game, reveal::ease(at, 0.0, 4.0, EASE_OUT));
        }
        if page <= 0.0 {
            return None;
        }
        game.canvas.save();
        game.canvas.fade(page);
        self.draw_head(game, setup, credits, album);
        self.draw_rank(game, at);
        self.draw_scores(game, at);
        let choice = draw_buttons(game, at >= SHOW, takes_keys);
        game.canvas.restore();
        choice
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

        let u = game.u;
        let frame = Rect::new(u.vh(3.0), u.vh(3.0), u.vh(15.0), u.vh(15.0));
        game.canvas.rect(frame, WHITE);
        if let Some(album) = album {
            game.canvas.image_cover(&album.picture, frame.inset(u.vh(0.6), u.vh(0.6)), 0.0, WHITE);
        }

        let x = frame.right() + u.vh(1.5);
        let width = w - u.vh(3.0) - x;
        let title = text(600, u.vh(3.0), WHITE);
        let shown = game.fonts.ellipsize(&credits.title, &title, width);
        game.write(&shown, x, u.vh(4.8), &title);
        let artist = text(600, u.vh(1.8), FRAME);
        let shown = game.fonts.ellipsize(&credits.artist, &artist, width);
        game.write(&shown, x, u.vh(8.18), &artist);
        let level = text(700, u.vh(1.8), GRAY);
        let y = u.vh(10.66);
        let (label, number) = setup.difficulty_text();
        let mut end = x + game.write(&number, x, y, &level);
        let label = format!(" {label}{}", if setup.is_auto { " · AUTO" } else { "" });
        end += game.write(&label, end, y, &level.weight(400));
        if setup.rate != 1.0 {
            game.write(&format!(" · x{:.1}", setup.rate), end, y, &level.weight(400));
        }

        let graph = Rect::new(x, frame.bottom() - u.vh(5.4), u.vh(42.0).min(u.vw(24.0)), u.vh(5.4));
        self.graph.draw(&mut game.canvas, graph);
        let style = text(500, u.vh(1.3), GRAY);
        game.write("FAST", graph.right() + u.vh(0.8), graph.y + u.vh(0.65), &style);
        game.write("LATE", graph.right() + u.vh(0.8), graph.bottom() - u.vh(0.65), &style);

        let style = text(600, game.u.vh(5.0), FRAME).center();
        game.fonts.draw(&mut game.canvas, "RESULT", w / 2.0, game.u.vh(12.5), &style);
        let size = game.u.vh(5.0);
        let icon = game.art.icon("nav-arrow-down-solid", size);
        game.canvas.image(&icon, Rect::new((w - size) / 2.0, game.u.vh(15.0), size, size));
        let name = text(200, game.u.vh(3.0), WHITE.alpha(0.35)).center();
        game.fonts.draw(&mut game.canvas, "URLATE", w / 2.0, h - game.u.vh(4.5), &name);
    }

    /// The rank comes together from two halves, and is cut once for every step below S.
    fn draw_rank(&self, game: &mut Game, at: f64) {
        let u = game.u;
        let rank = self.rank;
        let shape = Shape::of(rank);
        let (cx, cy) = (game.w / 2.0, u.vh(52.5));
        let height = u.vh(if rank == Rank::SS { 27.0 } else { 32.0 });
        let unit = height / shape.h;
        let moves = !game.is_still;
        if moves && rank != Rank::F {
            draw_slash(game, at, rank, cx, cy);
        }

        let arrival = reveal::ease(at, SLAM_STEP, SLAM_STEPS, SLAM);
        if at < RANK {
            let from = if rank == Rank::SS { (721.0, -207.0) } else { (636.0, -397.0) };
            let way = if moves { (1.0 - arrival) * unit } else { 0.0 };
            let opacity = reveal::ease(at, SLAM_STEP, SLAM_STEPS * 0.6, SLAM);
            for (part, side) in [(Part::Upper, 1.0), (Part::Lower, -1.0)] {
                let half = game.art.letter(rank, part, height);
                let area =
                    Rect::centered(cx + from.0 * way * side, cy + from.1 * way * side, height * shape.ratio(), height);
                game.canvas.image_with(&half, area, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE.alpha(opacity));
            }
            return;
        }

        // The hit, and a nudge with every cut
        let scale = if moves { 1.14 - 0.14 * reveal::ease(at, RANK, 4.0, SETTLE) } else { 1.0 };
        let cuts = shape.trails.len();
        let step = at - CUT;
        let nudge = if moves && step >= 0.0 && step < cuts as f64 { 1.0 - SETTLE.at(step.fract() as f32) } else { 0.0 };
        let (unit, height) = (unit * scale, height * scale);
        let (cx, cy) = (cx + u.vh(0.8) * nudge, cy - u.vh(0.5) * nudge);
        let area = Rect::centered(cx, cy, height * shape.ratio(), height);
        let place = |x: f32, y: f32| (area.x + (x - shape.x) * unit, area.y + (y - shape.y) * unit);

        if moves {
            for (i, [x1, y1, x2, y2]) in shape.trails.iter().enumerate() {
                let start = CUT + i as f64;
                let opacity = 0.9 * (1.0 - reveal::ease(at, start, 2.5, EASE_IN));
                if at < start || opacity <= 0.0 {
                    continue;
                }
                let length = (x2 - x1).hypot(y2 - y1);
                let drawn = (reveal::ease(at, start, 0.8, EASE_OUT) * TRAIL_LENGTH / length).min(1.0);
                let end = place(x1 + (x2 - x1) * drawn, y1 + (y2 - y1) * drawn);
                game.canvas.line(place(*x1, *y1), end, TRAIL * unit, false, color(rank).alpha(opacity));
            }
        }

        let size = u.vh(if rank == Rank::SS { 27.0 } else { 32.0 });
        let begun = (step.floor() + 1.0).clamp(0.0, cuts as f64) as usize;
        let hue = if rank == Rank::SS && moves { rainbow(self.reveal.since(game.now, RANK)) } else { 0.0 };
        let growth = match begun {
            0 => 1.0,
            _ if !moves => 1.0,
            _ => reveal::ease(at, CUT + (begun - 1) as f64, 0.6, SLICE),
        };
        let letter = game.art.letter(rank, Part::Cut(begun), size);
        if growth >= 1.0 {
            game.canvas.image_turned(&letter, area, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE, hue);
            return;
        }
        // The cut has come this far from the left.
        let front = (area.x + area.w * growth).round();
        let before = game.art.letter(rank, Part::Cut(begun - 1), size);
        let sides = [(letter, area.x - 1.0, front), (before, front, area.right() + 1.0)];
        for (image, left, right) in sides {
            game.canvas.save();
            game.canvas.clip(Rect::new(left, area.y, right - left, area.h));
            game.canvas.image(&image, area);
            game.canvas.restore();
        }
    }

    fn draw_scores(&self, game: &mut Game, at: f64) {
        let u = game.u;
        let px = u.px(1.0);
        let middle = u.vh(52.5);
        let count = |steps, value: f64| reveal::count(at, steps, value);
        // Rows slide in from the side of the rank's text they are on.
        let shift = if game.is_still { 0.0 } else { u.vw(1.5) };
        let row = |step| reveal::ease(at, step, 1.5, EASE_OUT);

        let label = text(400, u.vh(3.0), WHITE).right();
        let value = text(600, u.vh(5.0), WHITE).right();
        let x = game.w / 2.0 - u.vh(20.0) - u.vw(2.0);
        let mut y = middle - (u.vh(24.0) + 32.0 * px) / 2.0;
        let accuracy = count([10.0, 16.0], self.accuracy.parse().unwrap_or(0.0));
        let values = [
            ("Total Score", 7.0, with_commas(count([7.0, 16.0], self.score as f64) as i64)),
            ("Max Combo", 8.0, format!("{}x", count([8.0, 15.0], f64::from(self.max_combo)) as u32)),
            ("Accuracy", 10.0, format!("{accuracy:.1}%")),
        ];
        for (name, step, number) in values {
            let shown = row(step);
            let x = x - shift * (1.0 - shown);
            game.write(name, x, y + u.vh(1.5), &label.color(WHITE.alpha(shown)));
            game.write(&number, x, y + u.vh(5.5), &value.color(WHITE.alpha(shown)));
            y += u.vh(8.0) + 16.0 * px;
        }

        let style = text(600, u.vh(4.0), WHITE);
        let x = game.w / 2.0 + u.vh(20.0) + u.vw(2.0);
        let counts = &self.counts;
        let rows = [
            ("Perfect", 0x57D147, counts.perfect, [10.0, 12.0]),
            ("Great", 0x57D147, counts.great, [11.0, 13.0]),
            ("Good", 0x43A7E0, counts.good, [12.0, 14.0]),
            ("Bad", 0xB0675A, counts.bad, [13.0, 15.0]),
            ("Miss", 0xED4E32, counts.miss, [14.0, 16.0]),
            ("Bullet", 0xD4D4D4, counts.bullet, [15.0, 16.0]),
        ];
        let widths = rows.map(|(name, ..)| game.fonts.measure(name, &style));
        let width = widths.into_iter().fold(0.0, f32::max);
        for (i, (name, color, number, steps)) in rows.into_iter().enumerate() {
            let shown = row(steps[0]);
            let x = x + shift * (1.0 - shown);
            let y = middle + u.vh(4.8) * (i as f32 - 2.5);
            let paint = if i == 0 {
                Paint::horizontal(Rect::new(x, y, width, 1.0), Color::rgb(color), Color::rgb(0x43A7E0))
            } else {
                Paint::Solid(Color::rgb(color))
            };
            game.canvas.save();
            game.canvas.fade(shown);
            game.fonts.draw_painted(&mut game.canvas, name, x, y, &style, &paint);
            let number = count(steps, f64::from(number)) as u32;
            game.write(&number.to_string(), x + width + u.vw(7.0), y, &style.right());
            game.canvas.restore();
        }
    }
}

/// Title and arrow that come down before the page.
fn draw_opening(game: &mut Game, shown: f32) {
    let size = game.u.vh(5.0);
    let y = game.u.vh(5.0 + 10.0 * shown) + size / 2.0;
    game.icon("nav-arrow-down-solid", game.w / 2.0, y, size, WHITE.alpha(shown));
    let style = text(600, size, WHITE.alpha(shown)).center();
    game.write("RESULT", game.w / 2.0, game.u.vh(10.0 * shown + 2.5), &style);
}

/// Line that runs between the halves of the rank before they meet.
fn draw_slash(game: &mut Game, at: f64, rank: Rank, cx: f32, cy: f32) {
    let u = game.u;
    let drawn = reveal::ease(at, SLAM_STEP, SLAM_STEPS, EASE_IN);
    let gone = reveal::ease(at, RANK, 5.0, EASE_OUT);
    if drawn <= 0.0 || gone >= 1.0 {
        return;
    }
    let (width, height) = (u.vw(240.0), u.vh(0.5) * (1.0 - gone));
    let degrees: f32 = if rank == Rank::SS { -16.0 } else { -32.0 };
    let paint = if rank == Rank::SS {
        let stops = [0.0, 0.5, 1.0].into_iter().zip(SS_COLORS).collect();
        Paint::Linear([-width / 2.0, 0.0, width / 2.0, 0.0], stops)
    } else {
        Paint::Solid(color(rank))
    };
    game.canvas.save();
    game.canvas.fade(1.0 - gone);
    game.canvas.translate(cx, cy);
    game.canvas.rotate(degrees.to_radians());
    game.canvas.rect(Rect::new(-width / 2.0, -height / 2.0, width * drawn, height), paint);
    game.canvas.restore();
}

/// Hue of the SS image, in radians.
fn rainbow(since: f64) -> f32 {
    let t = (since.max(0.0) / RAINBOW_MS).fract() as f32;
    let degrees = if t < 0.4 {
        LINEAR.at(t / 0.4) * 130.0
    } else if t < 0.6 {
        130.0 + (t - 0.4) / 0.2 * 130.0
    } else {
        260.0 + (t - 0.6) / 0.4 * 100.0
    };
    degrees.to_radians()
}

fn draw_buttons(game: &mut Game, is_usable: bool, takes_keys: bool) -> Option<Choice> {
    let px = game.u.px(1.0);
    let height = game.u.vh(5.0);
    let next = Rect::new(game.w - game.u.vw(9.0), game.h - game.u.vh(3.0) - height, game.u.vw(7.0), height);
    let size = height + 2.0 * px;
    let retry = Rect::new(next.x - game.u.vw(0.5) - size, next.cy() - size / 2.0, size, size);

    let is_covered = game.ui.is_covered();
    game.ui.cover(is_covered || !is_usable);
    let hover = game.ui.is_hot(retry);
    game.ui.touch("result retry", retry);
    game.press("result retry", retry, PRESSED_LARGE);
    let hover = game.ui.fade("result retry", hover, 200.0, EASE);
    game.canvas.round_rect(retry, size / 2.0, WHITE.alpha(0.15 * hover));
    game.canvas.border(retry, size / 2.0, 2.0 * px, WHITE);
    let icon_size = game.u.vh(3.5);
    let icon = game.art.icon("retry", icon_size);
    game.canvas.image(&icon, Rect::centered(retry.cx(), retry.cy(), icon_size, icon_size));

    game.canvas.restore();

    let hover = game.ui.is_hot(next);
    game.ui.touch("result next", next);
    game.press("result next", next, PRESSED_LARGE);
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
    game.canvas.restore();

    let gap = 4.0;
    game.focus_ring("result next", next, height / 2.0, gap, WHITE);
    game.focus_ring("result retry", retry, size / 2.0, gap, WHITE);
    game.ui.focus.use_default();
    let is_next = game.ui.is_clicked(next) || takes_keys && game.ui.item("result next", next);
    let is_retry = game.ui.is_clicked(retry) || takes_keys && game.ui.item("result retry", retry);
    game.ui.cover(is_covered);
    if is_retry { Some(Choice::Retry) } else { is_next.then_some(Choice::Next) }
}
