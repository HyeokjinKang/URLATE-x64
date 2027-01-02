//! Song select.

use super::morph::Morph;
use super::options::Options;
use super::page::{self, DARK_SCROLL};
use super::profile::Profile;
use super::ranking::draw_player;
use super::{Go, View};
use crate::app::Game;
use crate::gfx::{BLACK, Color, Paint, Rect, WHITE};
use crate::keys;
use crate::net::api::DIFFICULTY_NAMES;
use crate::numbers::{grouped, with_commas};
use crate::screens::play::Setup;
use crate::sounds::Cue;
use crate::ui::backdrop::Look;
use crate::ui::ease::{EASE, SWIFT};
use crate::ui::keycap;
use crate::ui::pictures::Picture;
use crate::ui::pointer::{PRESSED, Typing};
use crate::ui::rank::{Part, Shape};
use crate::ui::scroll::Scroll;
use crate::ui::visualizer::{Visualizer, WINDOW};
use crate::ui::{heading, scroll};
use std::f32::consts::TAU;
use urlate_core::rules::Rank;

const LEAVE_MS: f64 = 2000.0;
const CROSS_FADE_MS: f64 = 100.0;
const IDLE_LOOK: Look = Look { blur: 30.0, saturation: 1.1, brightness: 1.0 };
const LEAVE_LOOK: Look = Look { blur: 10.0, saturation: 1.0, brightness: 1.0 };
const IDLE_SCALE: f32 = 1.3;
const LEAVE_SCALE: f32 = 1.05;
const IDLE_LIGHT: f32 = 0.5;
const LEAVE_LIGHT: f32 = 0.3;

const SHADE: Color = Color::rgb(0).alpha(0.314);
const SORTS: [&str; 4] = ["sort_as_name", "sort_as_producer", "sort_as_difficulty", "sort_as_bpm"];
/// Highest value of the bars for bullets, notes, BPM and speed
const STATS: [(&str, f64); 4] = [("bullet_density", 100.0), ("note_density", 100.0), ("BPM", 300.0), ("speed", 5.0)];
const MEDALS: [(&str, u32); 3] = [("ap", 4), ("fc", 2), ("clear", 1)];
const RATE_STEP: f64 = 0.1;
/// A row is wide, so it gives way less
const ROW_PRESSED: f32 = 0.97;

pub struct Select {
    list: Scroll,
    board: Scroll,
    is_board_open: bool,
    /// Album behind the page and when it appeared, with the one before it
    backdrops: Vec<(Picture, f64)>,
    leaving: Option<(f64, Box<Setup>)>,
    visualizer: Visualizer,
    samples: Vec<f32>,
    /// The selected song is yet to be scrolled into view
    is_reveal_due: bool,
    morph: Option<Morph>,
}

impl Select {
    pub fn new(_game: &Game) -> Self {
        Self {
            list: Scroll::default(),
            board: Scroll::default(),
            is_board_open: false,
            backdrops: Vec::new(),
            leaving: None,
            visualizer: Visualizer::default(),
            samples: vec![0.0; WINDOW],
            is_reveal_due: true,
            morph: None,
        }
    }

    fn selected(game: &Game) -> Option<usize> {
        game.library.index_of(&game.select.song_name)
    }

    fn album(game: &Game) -> Picture {
        Picture::Album { file: game.select.song_name.clone(), resolution: game.settings.display.album_res }
    }

    fn choose(&mut self, game: &mut Game, index: usize) {
        let Some(track) = game.library.tracks.get(index) else { return };
        game.select.song_name = track.file_name.clone();
        game.music.play_preview(&game.audio, &game.client, game.now, &game.select.song_name);
        game.library.forget_board();
        game.save_soon();
        self.is_reveal_due = true;
    }

    /// Keep the song of the last time, or take any that can be played.
    pub fn settle(game: &mut Game) {
        if game.library.tracks.is_empty() || Self::selected(game).is_some() {
            return;
        }
        let playable: Vec<_> =
            game.library.tracks.iter().filter(|track| track.difficulty.iter().any(|level| *level > 0)).collect();
        if let Some(track) = playable.get(game.now.to_bits() as usize % playable.len().max(1)) {
            game.select.song_name = track.file_name.clone();
        }
    }

    /// Have the picture behind the page ready before it opens.
    pub fn prepare(game: &mut Game) {
        let album = Self::album(game);
        if !album_is_empty(&album) {
            game.pictures.blurred(&game.client, &album, IDLE_LOOK);
        }
    }

    fn choose_first(&mut self, game: &mut Game) {
        Self::settle(game);
        if let Some(index) = Self::selected(game) {
            self.choose(game, index);
        }
    }

    /// Draw what the play card does not have, which comes last and goes first.
    fn begin_part(&self, game: &mut Game) {
        game.canvas.save();
        game.canvas.fade(self.morph.map_or(1.0, |morph| morph.parts));
    }

    fn toggle_board(&mut self, game: &mut Game) {
        self.is_board_open = !self.is_board_open;
        game.ui.play(if self.is_board_open { Cue::Select } else { Cue::Back });
    }

    fn move_to(&mut self, game: &mut Game, index: usize) {
        game.ui.play(Cue::Move);
        self.choose(game, index);
    }

    fn set_difficulty(&mut self, game: &mut Game, difficulty: usize) {
        game.ui.play(Cue::Move);
        game.select.difficulty_selection = difficulty;
        game.library.forget_board();
        if game.select.sort == 2 {
            game.library.sort(2, difficulty);
            self.is_reveal_due = true;
        }
        game.save_select();
    }

    fn set_sort(&mut self, game: &mut Game, sort: usize) {
        game.ui.play(Cue::Move);
        game.select.sort = sort;
        game.library.sort(sort, game.select.difficulty_selection);
        self.is_reveal_due = true;
        game.save_select();
    }

    fn play(&mut self, game: &mut Game) {
        let Some(track) = game.library.find(&game.select.song_name).cloned() else { return };
        let difficulty = game.select.difficulty_selection;
        if !track.has_pattern(difficulty) {
            game.ui.play(Cue::Deny);
            let is_original = game.settings.general.detail_lang == "original";
            let message = game.lang.get("not_available").to_owned();
            game.dialog.tell(game.now, track.title(is_original), &message);
            return;
        }
        let best = game.library.record(&track.file_name, difficulty).map(|record| record.record as i64);
        let setup = Setup {
            track,
            difficulty: Some(difficulty),
            rate: game.select.rate,
            is_auto: game.select.auto_play,
            hides_text: game.select.disable_text,
            best_score: best,
            test: None,
        };
        game.ui.play(Cue::Start);
        game.music.stop(&game.audio, LEAVE_MS as f32);
        game.save_select();
        self.leaving = Some((game.now, Box::new(setup)));
    }

    /* ---- Background -------------------------------------------------------------- */

    fn draw_backdrop(&mut self, game: &mut Game, leaving: f32) {
        let full = page::full(game);
        game.canvas.rect(full, BLACK);
        let album = Self::album(game);
        let is_new = self.backdrops.last().is_none_or(|(shown, _)| *shown != album);
        if is_new && !album_is_empty(&album) && game.pictures.blurred(&game.client, &album, IDLE_LOOK).is_some() {
            // Growing out of the card, the page has its picture from the start.
            let is_first = self.backdrops.is_empty() && self.morph.is_some();
            self.backdrops.push((album.clone(), if is_first { f64::MIN } else { game.now }));
        }
        if self.backdrops.len() > 1 && self.backdrops.last().is_some_and(|(_, at)| game.now - at >= CROSS_FADE_MS) {
            self.backdrops.drain(..self.backdrops.len() - 1);
        }
        let scale = IDLE_SCALE + (LEAVE_SCALE - IDLE_SCALE) * leaving;
        game.canvas.save();
        game.canvas.scale_about(full.cx(), full.cy(), scale);
        for (album, since) in &self.backdrops {
            let shown = ((game.now - since) / CROSS_FADE_MS).min(1.0) as f32;
            if let Some(image) = game.pictures.blurred(&game.client, album, IDLE_LOOK) {
                game.canvas.image_cover(&image, full, 0.0, Color::gray((IDLE_LIGHT * 255.0) as u8).alpha(shown));
            }
        }
        if let Some(image) = game.pictures.blurred(&game.client, &album, LEAVE_LOOK)
            && leaving > 0.0
        {
            game.canvas.image_cover(&image, full, 0.0, Color::gray((LEAVE_LIGHT * 255.0) as u8).alpha(leaving));
        }
        game.canvas.restore();
        let heard = game.music.heard(&game.audio, game.now, &mut self.samples);
        self.visualizer.update(game.now, heard.map(|rate| (&self.samples[..], rate)));
        self.visualizer.draw(&mut game.canvas, game.u, 1.0 - leaving);
    }

    /* ---- Song -------------------------------------------------------------------- */

    fn draw_song(&mut self, game: &mut Game) {
        let u = game.u;
        let Some(track) = game.library.find(&game.select.song_name).cloned() else { return };
        let difficulty = game.select.difficulty_selection;
        let record = game.library.record(&track.file_name, difficulty).cloned();
        let info_height = u.vh(12.0) + u.vw(3.36);
        let top = u.vh(12.0) + (u.vh(80.0 - 58.4) - info_height) / 2.0;
        let left = u.vw(6.0);
        let right = u.vw(54.0);

        // Title
        let cy = top + u.vh(8.0);
        let is_original = game.settings.general.detail_lang == "original";
        let title = track.title(is_original).to_owned();
        let mut size = 5.0;
        while size > 1.0 && game.fonts.measure(&title, &heading(200, u.vh(size), WHITE)) > u.vw(25.0) {
            size -= 0.5;
        }
        let height = u.vh(size * 1.2 + 3.6);
        game.canvas.save();
        if let Some(morph) = &self.morph {
            morph.carry_song(&mut game.canvas, Rect::new(left, cy - height / 2.0, u.vw(28.8), height));
        }
        game.write(&title, left, cy - height / 2.0 + u.vh(size * 0.6), &heading(200, u.vh(size), WHITE));
        let artist = heading(500, u.vh(3.0), WHITE);
        let name = game.fonts.ellipsize(&track.producer, &artist, u.vw(28.0));
        game.write(&name, left, cy + height / 2.0 - u.vh(1.8), &artist);
        game.canvas.restore();
        self.begin_part(game);
        game.write("SCORE", right, cy - u.vh(3.0), &heading(600, u.vh(3.0), WHITE).right());
        let score = record.as_ref().map_or(0, |record| record.record as u64);
        let score = grouped(&format!("{score:09}"));
        game.write(&score, right, cy + u.vh(1.8), &heading(700, u.vh(5.0), WHITE).right());
        game.canvas.restore();

        // Album
        let cy = top + u.vh(16.0 + 21.2);
        let size = u.vh(42.0).min(u.vw(28.8) - 4.0 * u.px(1.0));
        let album = Rect::centered(u.vw(20.4), cy, size, size);
        let border = 2.0 * u.px(1.0);
        let image = game.pictures.get(&game.client, &Self::album(game));
        game.canvas.save();
        if let Some(morph) = &self.morph {
            morph.carry_album(&mut game.canvas, album.inset(-border, -border));
        }
        game.canvas.rect(album, SHADE);
        if let Some(image) = image {
            game.canvas.image(&image, album);
        }
        self.begin_part(game);
        let stars_area = Rect::new(album.x, album.bottom() - u.vh(5.0), album.w, u.vh(5.0));
        game.canvas.frost(stars_area, 0.0, 5.0 * u.px(1.0), SHADE);
        let level = track.difficulty[difficulty].min(10) as usize;
        let stars = "★".repeat(level) + &"☆".repeat(10 - level);
        game.write(&stars, album.cx(), stars_area.cy(), &heading(300, u.vh(2.5), WHITE).center());
        game.canvas.restore();
        game.canvas.border(album.inset(-border, -border), 0.0, border, WHITE);
        game.canvas.restore();

        self.begin_part(game);

        self.draw_figures(game, &track.file_name, track.bpm, cy - u.vh(19.7));

        // Difficulty, rank and medals
        let y = top + u.vh(16.0 + 42.4) + u.vw(3.36);
        let mut x = left;
        let start = x;
        x = title_with_key(game, x, y, "DIFFICULTY", "TAB");
        for i in 0..3 {
            let width = if i == 2 { u.vw(5.5) } else { u.vw(3.5) };
            let area = Rect::new(start + u.vw(3.5) * i as f32, y + u.vh(4.6), width, u.vh(6.6));
            let is_selected = i == difficulty;
            let is_hot = game.ui.is_hot(area);
            let opacity = if is_selected {
                1.0
            } else if is_hot {
                0.5
            } else {
                0.3
            };
            let opacity = game.ui.glide(("difficulty", i), opacity, 300.0, EASE);
            let ink = WHITE.alpha(opacity);
            game.press(("difficulty", i), area, PRESSED);
            let weight = if is_selected { 800 } else { 300 };
            game.write(&track.difficulty[i].to_string(), area.x, area.y + u.vh(2.1), &heading(weight, u.vh(3.5), ink));
            game.write(DIFFICULTY_NAMES[i], area.x, area.y + u.vh(5.4), &heading(800, u.vh(2.0), ink));
            game.canvas.restore();
            if !is_selected {
                game.ui.touch(("difficulty", i), area);
                if game.ui.is_clicked(area) {
                    self.set_difficulty(game, i);
                }
            }
        }
        x += u.vw(3.0);
        let start = x;
        let area = Rect::new(start, y, title_width(game, "RANK", "F2"), u.vh(12.0));
        game.press("rank", area, PRESSED);
        x = title_with_key(game, x, y, "RANK", "F2");
        let rank = self.rank(game);
        game.write(&rank, start, y + u.vh(8.2), &heading(300, u.vh(6.0), WHITE));
        game.canvas.restore();
        game.ui.touch("rank", area);
        if game.ui.is_clicked(area) {
            self.toggle_board(game);
        }
        x += u.vw(3.0);
        let start = x;
        let area = Rect::new(start, y, title_width(game, "MEDAL", "?"), u.vh(12.0));
        game.press("medal", area, PRESSED);
        title_with_key(game, x, y, "MEDAL", "?");
        let medal = record.map_or(0, |record| record.medal as u32);
        for (i, (name, bit)) in MEDALS.into_iter().enumerate() {
            let width = u.vw(1.6);
            let height = width * 1.48;
            let icon = game.art.colored(name, height);
            let area = Rect::new(start + u.vw(2.4) * i as f32, y + u.vh(4.6), width, height);
            let opacity = if medal & bit != 0 { 1.0 } else { 0.1 };
            game.canvas.image_with(&icon, area, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE.alpha(opacity));
        }
        game.canvas.restore();
        game.ui.touch("medal", area);
        if game.ui.is_clicked(area) {
            explain_medals(game);
        }
        game.canvas.restore();
    }

    fn rank(&self, game: &mut Game) -> String {
        let board = game.library.board(
            &game.client,
            &game.select.song_name,
            game.select.difficulty_selection,
            game.account.nickname(),
        );
        match board.get() {
            Some(Ok(board)) if board.rank > 0.0 => format!("#{}", board.rank),
            _ => "-".into(),
        }
    }

    fn draw_figures(&mut self, game: &mut Game, file_name: &str, bpm: f64, top: f32) {
        let u = game.u;
        let px = u.px(1.0);
        let difficulty = game.select.difficulty_selection;
        let info = game.library.info(&game.client, file_name).cloned().unwrap_or_default();
        let cx = u.vw(44.4);
        let wide = Rect::new(cx - u.vw(8.64), top, u.vw(17.28), u.vh(3.0) + 4.0 * px);
        let row = Rect::new(cx - u.vw(6.72), 0.0, u.vw(13.44), 0.0);
        let label = heading(500, u.vh(2.0), WHITE);
        let bold = heading(700, u.vh(2.0), WHITE).center();

        game.canvas.rect(wide, WHITE);
        game.write("TRACK STATISTICS", cx, wide.cy(), &bold.color(BLACK));
        let mut y = wide.bottom();
        let values = [
            info.bullet_density[difficulty],
            info.note_density[difficulty],
            if info.bpm > 0.0 { info.bpm } else { bpm },
            info.speed[difficulty],
        ];
        for (i, ((name, limit), value)) in STATS.into_iter().zip(values).enumerate() {
            y += u.vh(1.5);
            game.say(name, row.x, y + u.vh(1.2), &label);
            game.write(&value.to_string(), row.right(), y + u.vh(1.2), &label.right());
            y += u.vh(2.4 + 0.5);
            let share = game.ui.glide(("figure", i), (value / limit).min(1.0) as f32, 300.0, EASE);
            let bar = Rect::new(row.x, y, row.w, 5.0 * px);
            game.canvas.rect(bar, SHADE);
            game.canvas.rect(Rect { w: bar.w * share, ..bar }, WHITE);
            y = bar.bottom();
        }

        // Mods
        y += u.vh(1.5);
        let cy = y + u.vh(1.3);
        game.write("MODS", cx, cy, &bold);
        for x in [wide.x, wide.right() - wide.w * 0.33] {
            game.canvas.rect(Rect::new(x, cy - px, wide.w * 0.33, 2.0 * px), WHITE);
        }
        y += u.vh(2.6 + 1.5);
        let pill = Rect::new(row.right() - row.w * 0.3 - 4.0 * px, 0.0, row.w * 0.3 + 4.0 * px, u.vh(3.0) + 3.0 * px);
        for (i, name) in ["playback_rate", "disable_text", "auto_play"].into_iter().enumerate() {
            let area = Rect { y, ..pill };
            game.say(name, row.x, area.cy(), &label);
            if i == 0 {
                self.draw_rate(game, area);
            } else {
                let is_on = if i == 1 { game.select.disable_text } else { game.select.auto_play };
                let on = game.ui.fade(("mod", i), is_on, 300.0, EASE);
                game.press(("mod", i), area, PRESSED);
                game.canvas.round_rect(area, area.h / 2.0, WHITE.alpha(0.1 + 0.9 * on));
                game.canvas.border(area, area.h / 2.0, 2.0 * px, WHITE);
                game.write(if is_on { "Yes" } else { "No" }, area.cx(), area.cy(), &bold.color(WHITE.mix(BLACK, on)));
                game.canvas.restore();
                if game.ui.is_picked(("mod", i), area, Cue::switch(!is_on)) {
                    let slot = if i == 1 { &mut game.select.disable_text } else { &mut game.select.auto_play };
                    *slot = !is_on;
                    game.save_select();
                }
            }
            y = area.bottom() + u.vh(1.5);
        }
    }

    fn draw_rate(&mut self, game: &mut Game, area: Rect) {
        let px = game.u.px(1.0);
        let style = heading(700, game.u.vh(2.0), WHITE).center();
        let rate = game.select.rate;
        game.canvas.round_rect(area, area.h / 2.0, WHITE.alpha(0.1));
        game.canvas.border(area, area.h / 2.0, 2.0 * px, WHITE);
        let mut next = rate;
        let shown = match game.ui.type_number("rate", area, rate as f32) {
            Typing::Open(typed) => {
                if (game.now / 500.0) as u64 % 2 == 0 {
                    let x = area.cx() + game.fonts.measure(&typed, &style) / 2.0 + 2.0 * px;
                    game.canvas.rect(Rect::new(x, area.cy() - game.u.vh(0.9), 1.5 * px, game.u.vh(1.8)), WHITE);
                }
                typed
            }
            Typing::Done(typed) => {
                next = f64::from(typed);
                format!("{rate:.1}")
            }
            Typing::Idle => format!("{rate:.1}"),
        };
        game.write(&shown, area.cx(), area.cy(), &style);
        let turned = game.take_turn(area);
        if turned != 0.0 {
            next = rate + f64::from(turned.signum()) * RATE_STEP;
        }
        let next = ((next * 10.0).round() / 10.0).clamp(0.5, 2.0);
        if next != rate {
            game.select.rate = next;
            game.save_select();
        }
    }

    /* ---- List -------------------------------------------------------------------- */

    fn draw_list(&mut self, game: &mut Game) {
        let u = game.u;
        let px = u.px(1.0);
        let top = u.vh(18.9) - u.vw(0.4);
        let cy = top + u.vh(2.1);
        let light = heading(200, u.vh(3.5), WHITE).right();
        let mut x = u.vw(94.0) - 10.0 * px;
        x -= game.write("LIST", x, cy, &light.weight(400));
        x -= game.write("TRACK ", x, cy, &light);
        x -= 12.0 * px;
        game.canvas.rect(Rect::new(x - 1.5 * px, cy - u.vh(0.9), 1.5 * px, u.vh(1.8)), WHITE);
        x -= 13.5 * px;
        for (i, key) in SORTS.into_iter().enumerate().rev() {
            let is_selected = game.select.sort == i;
            let (weight, ink) = if is_selected { (800, WHITE) } else { (500, Color::rgb(0xCCCCCC)) };
            let style = heading(weight, u.vh(2.0), ink).right();
            let width = game.fonts.measure(game.lang.get(key), &style);
            let area = Rect::new(x - width - 4.0 * px, cy - u.vh(2.0), width + 8.0 * px, u.vh(4.0));
            game.press(("sort", i), area, if is_selected { 1.0 } else { PRESSED });
            game.say(key, x, cy, &style);
            game.canvas.restore();
            if !is_selected {
                game.ui.touch(("sort", i), area);
                if game.ui.is_clicked(area) {
                    self.set_sort(game, i);
                }
            }
            x -= width + 8.0 * px;
        }

        let area = Rect::new(u.vw(54.0), top + u.vh(4.2) + u.vw(0.8), u.vw(40.0), u.vh(68.0));
        if game.library.tracks.is_empty() {
            self.draw_empty(game, area);
            return;
        }
        let selected = Self::selected(game);
        let row = u.vh(10.0);
        let count = game.library.tracks.len();
        let content = row * count as f32 + u.vh(1.0);
        if let Some(selected) = selected.filter(|_| std::mem::take(&mut self.is_reveal_due)) {
            self.list.reveal(row * selected as f32, row * (selected + 1) as f32, area.h);
        }
        let start = self.list.begin(&mut game.canvas, &mut game.ui, area, content);
        let is_original = game.settings.general.detail_lang == "original";
        let difficulty = game.select.difficulty_selection;
        let mut y = start;
        let mut picked = None;
        for i in 0..count {
            let is_near = y < area.bottom() + row && y + row > area.y - row;
            let mut rect = Rect::new(area.x, y, area.w, row);
            let is_hot = is_near && game.ui.is_hot(rect);
            let hover = game.ui.fade(("song", i), is_hot, 200.0, EASE);
            rect.h += u.vh(1.0) * hover;
            y = rect.bottom();
            let is_selected = selected == Some(i);
            let track = &game.library.tracks[i];
            let opacity = match (track.has_pattern(difficulty), is_selected) {
                (true, _) => 1.0,
                (false, true) => 0.5,
                (false, false) => 0.35,
            };
            let ink = WHITE.alpha(game.ui.glide(("song ink", &track.file_name), opacity, 200.0, EASE));
            if !is_near {
                continue;
            }
            let scale = game.ui.press(("row", i), rect, ROW_PRESSED);
            game.canvas.save();
            game.canvas.scale_about(rect.right(), rect.cy(), scale);
            let glow = if is_selected { 0.5 } else { 0.1 * hover };
            if glow > 0.0 {
                let line = [rect.x + rect.w * 0.3, 0.0, rect.right(), 0.0];
                game.canvas.rect(rect, Paint::Linear(line, vec![(0.0, WHITE.alpha(0.0)), (1.0, WHITE.alpha(glow))]));
            }
            let (title, artist) = (track.title(is_original).to_owned(), track.producer.clone());
            let record = game.library.record(&track.file_name, difficulty);
            let rank = record.and_then(|record| Rank::from_name(&record.rank));
            draw_rank(game, rank, rect.right() - u.vw(2.5), rect.cy(), is_selected);
            let right = rect.right() - u.vw(5.0);
            let room = rect.w - u.vw(6.0);
            let style = heading(if is_selected { 800 } else { 300 }, u.vh(3.5), ink).right();
            let title = game.fonts.ellipsize(&title, &style, room);
            if is_selected {
                game.write(&title, right, rect.cy(), &style);
            } else {
                game.write(&title, right, rect.cy() - u.vh(1.5), &style);
                let style = heading(600, u.vh(2.5), ink).right();
                let artist = game.fonts.ellipsize(&artist, &style, room);
                game.write(&artist, right, rect.cy() + u.vh(2.1), &style);
            }
            game.canvas.restore();
            game.ui.touch(("row", i), rect);
            if game.ui.is_clicked(rect) {
                picked = Some(i);
            }
        }
        let look = scroll::Look { width: 3.0 * px.max(1.0), ..DARK_SCROLL };
        self.list.end(&mut game.canvas, &mut game.ui, "songs", area, content, px, look);
        match picked {
            Some(i) if selected == Some(i) => self.play(game),
            Some(i) => self.move_to(game, i),
            None => {}
        }
    }

    fn draw_empty(&self, game: &mut Game, area: Rect) {
        let style = heading(500, game.u.vh(2.0), WHITE.alpha(0.7)).center();
        if game.library.has_failed() {
            game.say("tracks_failed", area.cx(), area.cy(), &style);
            if game.ui.is_clicked(area) {
                game.library.load(&game.client);
            }
        } else {
            game.say("loading", area.cx(), area.cy(), &style);
        }
    }

    /* ---- Ranking of the song ------------------------------------------------------- */

    fn draw_board(&mut self, game: &mut Game) {
        let shown = game.ui.fade("board", self.is_board_open, 300.0, EASE);
        if shown <= 0.0 {
            return;
        }
        let u = game.u;
        let px = u.px(1.0);
        let panel = Rect::new(u.vw(6.0), u.vh(12.0), u.vw(48.0), u.vh(64.0));
        game.canvas.save();
        game.canvas.fade(shown);
        game.canvas.frost(panel, 5.0 * px, 20.0 * px, Color::rgb(0x323232).alpha(0.5));
        let left = panel.x + u.vw(2.0);
        let cy = panel.y + panel.h * 0.075;
        let title = heading(400, u.vh(3.0), WHITE).spacing(u.vh(0.9));
        let width = game.write("R", left, cy, &title.weight(700));
        game.write("ANKING", left + width, cy, &title);
        let cross = page::shortcut_rect(game, panel.right() - u.vw(2.0));
        let cross = Rect { y: cy - cross.h / 2.0, ..cross };
        let is_covered = game.ui.is_covered();
        game.ui.cover(is_covered || !self.is_board_open);
        if page::close_at(game, "close board", cross, true) {
            self.is_board_open = false;
        }
        game.ui.cover(is_covered);
        let columns = [left, left + u.vw(3.0), left + u.vw(20.0)];
        let y = panel.y + panel.h * 0.15 + u.vh(2.0);
        for (x, name) in columns.into_iter().zip(["#", "NAME", "SCORE"]) {
            game.write(name, x, y, &heading(700, u.vh(2.5), WHITE.alpha(0.7)));
        }
        let area = Rect::new(left, y + u.vh(2.0), panel.right() - u.vw(1.0) - left, panel.h * 0.75);
        let board = game.library.board(
            &game.client,
            &game.select.song_name,
            game.select.difficulty_selection,
            game.account.nickname(),
        );
        let scores = match board.get() {
            Some(Ok(board)) => board.results.clone(),
            _ => Vec::new(),
        };
        let pitch = u.vh(6.0);
        let content = pitch * scores.len() as f32 + u.vh(2.0);
        let start = self.board.begin(&mut game.canvas, &mut game.ui, area, content);
        let mut place = 0;
        for (i, score) in scores.iter().enumerate() {
            if i == 0 || scores[i - 1].record != score.record {
                place = i + 1;
            }
            let y = start + pitch * (i as f32 + 0.5) + u.vh(1.0);
            if y < area.y - pitch || y > area.bottom() + pitch {
                continue;
            }
            let size = u.vh(2.7);
            game.write(&place.to_string(), columns[0], y, &heading(700, size, WHITE));
            let name = game.fonts.ellipsize(&score.nickname, &heading(600, size, WHITE), u.vw(16.0));
            game.write(&name, columns[1], y, &heading(600, size, WHITE));
            game.write(&with_commas(score.record as i64), columns[2], y, &heading(500, size, WHITE));
        }
        let look = scroll::Look { width: 3.0 * px.max(1.0), ..DARK_SCROLL };
        self.board.end(&mut game.canvas, &mut game.ui, "board scroll", area, content, px, look);
        game.canvas.restore();
    }

    /// Buttons at the top right. Returns whether to close the page, and the page to open over it.
    fn shortcuts(&self, game: &mut Game) -> (bool, Option<Go>) {
        let u = game.u;
        let px = u.px(1.0);
        let close = page::shortcut_rect(game, page::shortcut_edge(game));
        let step = close.w + u.vh(1.0) + 2.0 * px;
        let gear = Rect { x: close.x - step, ..close };
        let person = Rect { x: gear.x - step, ..close };
        for button in [gear, person] {
            let line = Rect::new(button.right() + u.vh(0.5), close.y + u.vh(0.7), 2.0 * px, u.vh(1.6));
            game.canvas.rect(line, WHITE.alpha(0.6));
        }
        let keys = [(keys::F3, "profile key"), (keys::F4, "settings key")];
        let [is_person_key, is_gear_key] = keys.map(|(vk, id)| {
            let is_used = !self.is_board_open && !game.ui.is_alt_down && game.ui.is_key(vk);
            if is_used {
                game.ui.tap(("shortcut", id));
            }
            is_used
        });
        for (area, id, label) in [(person, "profile key", "profile"), (gear, "settings key", "settings")] {
            let label = game.lang.get(label).to_owned();
            game.ui.tip(id, area, &label);
        }
        let is_person = page::shortcut(game, "profile key", "F3", person, true, |game, area, _| {
            let user = game.account.user.as_ref();
            let address = user.and_then(|user| user.picture.clone());
            let is_explicit = user.is_some_and(|user| user.explicit as u32 % 2 == 1);
            draw_player(game, area, address.as_deref(), is_explicit);
            game.canvas.border(area, area.h / 2.0, 2.0 * game.u.px(1.0), WHITE);
        });
        let is_gear = page::shortcut(game, "settings key", "F4", gear, true, |game, area, hover| {
            page::gear(game, area, hover, WHITE);
        });
        let mut opened = None;
        if is_person || is_person_key {
            match game.account.nickname().map(str::to_owned) {
                Some(name) => opened = Some(Go::Open(Box::new(Profile::new(game, &name, true)))),
                None => game.sign_in(),
            }
        } else if is_gear || is_gear_key {
            opened = Some(Go::Open(Box::new(Options::new(game))));
        }
        (page::close(game, true), opened)
    }

    fn use_keys(&mut self, game: &mut Game) {
        let Some(selected) = Self::selected(game) else { return };
        if game.ui.is_key_or_repeat(keys::UP) && selected > 0 {
            self.move_to(game, selected - 1);
        } else if game.ui.is_key_or_repeat(keys::DOWN) && selected + 1 < game.library.tracks.len() {
            self.move_to(game, selected + 1);
        } else if game.ui.is_key(keys::TAB) {
            self.set_difficulty(game, (game.select.difficulty_selection + 1) % 3);
            game.ui.tap(("difficulty", game.select.difficulty_selection));
        } else if game.ui.is_key(keys::ENTER) {
            game.ui.tap(("row", selected));
            self.play(game);
        } else if game.ui.is_key(keys::F2) {
            self.toggle_board(game);
        } else if game.ui.is_key(keys::SLASH) {
            explain_medals(game);
        }
    }
}

fn album_is_empty(album: &Picture) -> bool {
    matches!(album, Picture::Album { file, .. } if file.is_empty())
}

fn explain_medals(game: &mut Game) {
    game.ui.play(Cue::Select);
    let message = game.lang.get("medal_description").to_owned();
    game.dialog.tell(game.now, "MEDAL", &message);
}

/// Draw a title with the key that belongs to it. Returns the right edge.
fn title_with_key(game: &mut Game, x: f32, y: f32, title: &str, key: &str) -> f32 {
    let cy = y + game.u.vh(1.8);
    let width = game.write(title, x, cy, &heading(600, game.u.vh(3.0), WHITE));
    let x = x + width + game.u.vw(0.5);
    x + keycap::key(game, key, x, cy, keycap::Look::light(game.u.vh(1.3)))
}

fn title_width(game: &mut Game, title: &str, key: &str) -> f32 {
    let width = game.fonts.measure(title, &heading(600, game.u.vh(3.0), WHITE));
    width + game.u.vw(0.5) + keycap::key_width(game, key, keycap::Look::light(game.u.vh(1.3)))
}

/// The best rank on a song, or a question mark.
fn draw_rank(game: &mut Game, rank: Option<Rank>, cx: f32, cy: f32, has_shadow: bool) {
    let u = game.u;
    let Some(rank) = rank else {
        game.write("?", cx, cy, &heading(800, u.vh(5.0), WHITE.alpha(0.2)).center());
        return;
    };
    let ratio = Shape::of(rank).ratio();
    let height = u.vh(3.6).min(u.vh(6.0) / ratio);
    let letter = game.art.letter(rank, Part::Cut(0), height);
    let area = Rect::centered(cx, cy, height * ratio, height);
    if has_shadow {
        // Like `drop-shadow`, from copies around the letter
        for (i, reach) in (0..16).map(|i| (i, u.vh(if i % 2 == 0 { 0.2 } else { 0.4 }))) {
            let (sin, cos) = (i as f32 * TAU / 16.0).sin_cos();
            let copy = Rect { x: area.x + cos * reach, y: area.y + sin * reach, ..area };
            game.canvas.image_with(&letter, copy, [0.0, 0.0, 1.0, 1.0], 0.0, BLACK.alpha(0.03));
        }
    }
    game.canvas.image(&letter, area);
}

impl View for Select {
    fn open(&mut self, game: &mut Game) {
        if !game.music.has_preview() && !game.library.tracks.is_empty() {
            self.choose_first(game);
        }
    }

    fn close(&mut self, game: &mut Game) {
        game.save_soon();
    }

    fn is_card(&self) -> bool {
        true
    }

    fn set_morph(&mut self, morph: Option<Morph>) {
        self.morph = morph;
    }

    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        if !game.library.tracks.is_empty() && !game.music.has_preview() && self.leaving.is_none() {
            self.choose_first(game);
        }
        let leaving = self.leaving.as_ref().map_or(0.0, |(at, _)| SWIFT.since(game.now, *at, LEAVE_MS));
        self.draw_backdrop(game, leaving);
        let is_covered = game.ui.is_covered();
        game.ui.cover(is_covered || self.leaving.is_some());

        let u = game.u;
        let px = u.px(1.0);
        game.canvas.save();
        game.canvas.fade(1.0 - leaving);
        game.canvas.scale_about(game.w / 2.0, game.h / 2.0, 1.0 + 0.1 * leaving);
        self.begin_part(game);
        let tracks = game.art.image("ui/tracks");
        let mark = Rect::new(u.vw(5.0), u.vh(4.5), u.vh(5.0) * 4.2, u.vh(5.0));
        game.canvas.image(&tracks, mark);
        let line = Rect::new(mark.right() + 10.0 * px, mark.bottom() - 4.0 * px - u.vh(2.0), 2.0 * px, u.vh(2.0));
        game.canvas.rect(line, WHITE);
        let style = heading(400, u.vh(2.0), WHITE);
        let y = mark.bottom() - 3.0 * px - u.vh(1.2);
        let width = game.write("Official", line.right() + 10.0 * px, y, &style.weight(700));
        game.write(" Pattern", line.right() + 10.0 * px + width, y, &style);
        game.canvas.restore();

        self.draw_song(game);
        self.begin_part(game);
        self.draw_list(game);
        self.draw_board(game);
        let (is_closing, opened) = self.shortcuts(game);
        game.canvas.restore();
        self.use_keys(game);
        game.canvas.restore();
        game.ui.cover(is_covered);

        if let Some((_, setup)) = self.leaving.take_if(|(at, _)| game.now - *at >= LEAVE_MS) {
            return Some(Go::Play(setup));
        }
        if !is_closing {
            return opened;
        }
        if self.is_board_open {
            self.is_board_open = false;
            return None;
        }
        Some(Go::Back)
    }
}
