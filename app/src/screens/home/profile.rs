//! Profile of a player.

use super::page;
use super::ranking::draw_player;
use super::{Go, View};
use crate::app::{Game, Pending};
use crate::gfx::{BLACK, Color, Paint, Rect, WHITE};
use crate::music::Side;
use crate::net::api::{DIFFICULTY_NAMES, Played, Profile as Person};
use crate::numbers::with_commas;
use crate::ui::backdrop::Look;
use crate::ui::dialog::Question;
use crate::ui::ease::{EASE, EASE_IN_OUT};
use crate::ui::pictures::Picture;
use crate::ui::scroll::Scroll;
use crate::ui::{heading, text};
use serde_json::json;

const SOFT_LOOK: Look = Look { blur: 10.0, saturation: 1.0, brightness: 1.0 };
const EXPLICIT_LOOK: Look = Look { blur: 50.0, saturation: 1.0, brightness: 0.6 };
const HIDDEN: &str = "(-)";
const HIDDEN_TINT: [f32; 2] = [0.7, 0.6];
const MEDALS: [&str; 3] = ["ap", "fc", "clear"];

pub struct Profile {
    person: Pending<Person>,
    best: Pending<Vec<Played>>,
    recent: Pending<Vec<Played>>,
    is_mine: bool,
    is_background_shown: bool,
    scroll: Scroll,
    /// Changed since the profile was read
    alias: Option<usize>,
    banner: Option<Vec<String>>,
    /// Aliases in the list of the question
    offered: Vec<usize>,
}

impl Profile {
    pub fn new(game: &Game, nickname: &str, is_mine: bool) -> Self {
        let names = [(); 3].map(|()| nickname.to_owned());
        let [a, b, c] = names;
        Self {
            person: game.client.run(move |link| link.profile(&a)),
            best: game.client.run(move |link| link.best_plays(&b)),
            recent: game.client.run(move |link| link.recent_plays(&c)),
            is_mine,
            is_background_shown: false,
            scroll: Scroll::default(),
            alias: None,
            banner: None,
            offered: Vec::new(),
        }
    }

    fn draw_background(&self, game: &mut Game, person: Option<&Person>) {
        let full = page::full(game);
        game.canvas.rect(full, BLACK);
        let Some(address) = person.and_then(|person| person.background.clone()) else { return };
        let is_explicit = person.is_some_and(|person| person.explicit >= 2.0);
        let look = if is_explicit { EXPLICIT_LOOK } else { SOFT_LOOK };
        let picture = Picture::Address(address);
        let shown = game.ui.fade("profile background", self.is_background_shown && !is_explicit, 500.0, EASE);
        if shown < 1.0
            && let Some(image) = game.pictures.blurred(&game.client, &picture, look)
        {
            game.canvas.save();
            game.canvas.scale_about(full.cx(), full.cy(), 1.05 - 0.05 * shown);
            game.canvas.image_cover(&image, full, 0.0, WHITE.alpha(0.5 + 0.5 * shown));
            game.canvas.restore();
        }
        if shown > 0.0
            && let Some(image) = game.pictures.get(&game.client, &picture)
        {
            game.canvas.save();
            game.canvas.scale_about(full.cx(), full.cy(), 1.05 - 0.05 * shown);
            game.canvas.image_cover(&image, full, 0.0, WHITE.alpha(shown));
            game.canvas.restore();
        }
    }

    fn draw_name(&mut self, game: &mut Game, person: &Person, top: f32) {
        let u = game.u;
        let size = u.vh(5.0);
        let picture = Rect::new(u.vw(5.0), top + u.vh(5.0), size, size);
        let border = 2.0 * u.px(1.0);
        draw_player(game, picture, person.picture.as_deref(), person.explicit as u32 % 2 == 1);
        game.canvas.border(picture, size / 2.0, border, WHITE.alpha(0.667));
        let cy = picture.cy();
        let style = heading(600, u.vh(2.5), WHITE);
        let mut x = picture.right() + u.vw(1.0);
        x += game.write(&person.nickname, x, cy, &style) + u.vw(0.5);
        let names = aliases(game);
        let alias = self.alias.unwrap_or(person.alias as usize);
        let label = format!("| {}", names.get(alias).map_or("", String::as_str));
        let style = heading(400, u.vh(1.7), WHITE);
        let width = game.fonts.measure(&label, &style);
        let area = Rect::new(x, cy - u.vh(1.8), width, u.vh(3.6));
        let is_hot = self.is_mine && game.ui.is_hot(area);
        let hover = game.ui.fade("alias", is_hot, 300.0, EASE);
        game.write(&label, x, cy, &style.color(WHITE.alpha(1.0 - 0.3 * hover)));
        if self.is_mine && game.ui.is_clicked(area) {
            self.offered = person.owned_alias.iter().copied().filter(|i| *i < names.len()).collect();
            let question = Question {
                title: game.lang.get("alias_select").to_owned(),
                buttons: vec!["OK".into(), game.lang.get("cancel").to_owned()],
                choices: self.offered.iter().map(|i| names[*i].clone()).collect(),
                chosen: self.offered.iter().position(|i| *i == alias).unwrap_or(0),
                ..Default::default()
            };
            game.dialog.ask(game.now, "alias", question);
        }
        if let Some(answer) = game.dialog.take("alias")
            && answer.button == Some(0)
            && let Some(alias) = self.offered.get(answer.choice).copied()
        {
            self.alias = Some(alias);
            game.client.send(move |link| {
                let _ = link.put_json("/profile/alias", &json!({ "value": alias.to_string() }));
            });
        }
    }

    /* ---- Cards -------------------------------------------------------------------- */

    fn draw_rating(&self, game: &mut Game, person: &Person, area: Rect) {
        let u = game.u;
        let px = u.px(1.0);
        let (left, right) = (area.x + u.vw(3.0), area.right() - u.vw(3.0));
        let y = area.y + u.vh(2.0 + 2.15) + 8.0 * px;
        let rank = format!("#{}", with_commas(person.rank as i64));
        game.write(&rank, left, y + u.vh(1.8), &heading(700, u.vh(3.0), WHITE));

        let top = y + u.vh(3.6);
        let row = u.vh(1.8) + 6.0 * px;
        let height = row * 6.0;
        let width = right - left;
        let chart = Rect::new(left, top, width * 0.85 - u.vw(1.0), height);
        let mut ranks = person.rank_history.clone();
        ranks.push(person.rank);
        if ranks.len() == 1 {
            ranks.push(person.rank);
        }
        draw_chart(game, chart, &ranks);

        let recent = self.recent.get().and_then(|plays| plays.as_ref().ok()).and_then(|plays| plays.first());
        let last = recent.map_or("-".into(), |play| game.lang.date(&play.date));
        let stats = [
            ("rating", format!("{:.2}", person.rating / 100.0)),
            ("score_sum", with_commas(person.score_sum as i64)),
            ("average_accuracy", format!("{:.2}%", person.accuracy)),
            ("play_count", person.playtime.to_string()),
            ("first_place_count", person.firsts.to_string()),
            ("last_played", last),
        ];
        for (i, (name, value)) in stats.iter().enumerate() {
            let y = top + row * (i as f32 + 0.5);
            let style = heading(if i == 0 { 600 } else { 300 }, u.vh(1.5), WHITE);
            game.say(name, left + width * 0.85, y, &style);
            game.write(value, right, y, &style.spacing(0.0).right());
        }

        let mut x = left;
        let cy = chart.bottom() - u.vh(1.5);
        for (name, count) in MEDALS.into_iter().zip([person.ap, person.fc, person.clear]) {
            let height = u.vh(2.0);
            let icon = game.art.colored(name, height);
            let width = height * icon.ratio();
            game.canvas.image(&icon, Rect::new(x, cy - height / 2.0, width, height));
            x += width + u.vw(0.2);
            x += game.write(&count.to_string(), x, cy, &heading(500, u.vh(1.5), WHITE)) + u.vw(0.5);
        }
    }

    fn draw_banners(&mut self, game: &mut Game, banners: &[(usize, String)], area: Rect) {
        let u = game.u;
        let size = (u.vw(10.0), u.vw(2.3));
        let start = (area.x + u.vw(3.0), area.y + u.vh(2.0 + 2.15 + 1.0));
        if banners.is_empty() {
            let style = heading(400, u.vh(1.5), WHITE.alpha(0.5));
            game.say("nothing_here", start.0, start.1 + u.vh(1.0), &style);
            return;
        }
        let per_row = banners_per_row(game);
        let mut flipped = None;
        for (n, (index, name)) in banners.iter().enumerate() {
            let (column, row) = (n % per_row, n / per_row);
            let rect = Rect::new(
                start.0 + (size.0 + u.vw(0.15)) * column as f32,
                start.1 + (size.1 + u.vw(0.15)) * row as f32,
                size.0,
                size.1,
            );
            let is_hidden = name.contains(HIDDEN);
            let radius = 3.0 * u.px(1.0);
            let picture = Picture::Banner(name.replace(HIDDEN, ""));
            if let Some(image) = game.pictures.get(&game.client, &picture) {
                game.canvas.image_cover(&image, rect, radius, WHITE);
            }
            if !self.is_mine {
                continue;
            }
            let is_hot = game.ui.is_hot(rect);
            let hover = game.ui.fade(("banner", *index), is_hot, 300.0, EASE);
            let shade = if is_hidden { 0.8 + 0.2 * hover } else { hover };
            if shade > 0.0 {
                draw_stripes(game, rect, shade);
                let icon = if is_hidden { "eye-closed" } else { "eye" };
                game.icon(icon, rect.cx(), rect.cy(), u.vw(1.5), WHITE.alpha(hover));
            }
            if game.ui.is_clicked(rect) {
                flipped = Some(*index);
            }
        }
        if let (Some(index), Some(names)) = (flipped, &mut self.banner) {
            let name = &mut names[index];
            *name = if name.contains(HIDDEN) { name.replace(HIDDEN, "") } else { format!("{name}{HIDDEN}") };
            let value = serde_json::to_string(names).unwrap_or_default();
            game.client.send(move |link| {
                let _ = link.put_json("/profile/banner", &json!({ "value": value }));
            });
        }
    }
}

fn aliases(game: &Game) -> Vec<String> {
    game.lang.get("alias").split(',').map(|name| name.trim().to_owned()).collect()
}

fn banners_per_row(game: &Game) -> usize {
    (game.u.vw(84.0) / game.u.vw(10.15)) as usize
}

fn draw_chart(game: &mut Game, area: Rect, ranks: &[f64]) {
    let low = ranks.iter().copied().fold(f64::MAX, f64::min);
    let high = ranks.iter().copied().fold(f64::MIN, f64::max);
    let is_flat = high - low < f64::EPSILON;
    let y = |rank: f64| {
        let share = if is_flat { 0.5 } else { (rank - low) / (high - low) };
        area.y + area.h * (0.06 + 0.88 * share as f32)
    };
    let step = area.w / (ranks.len() - 1) as f32;
    let width = 2.0 * game.u.px(1.0);
    // Slices, since the canvas has no polygons
    let slices = (area.w / 2.0).max(1.0) as usize;
    for i in 0..slices {
        let at = (i as f32 + 0.5) / slices as f32 * (ranks.len() - 1) as f32;
        let from = (at as usize).min(ranks.len() - 2);
        let (a, b) = (y(ranks[from]), y(ranks[from + 1]));
        let top = a + (b - a) * at.fract();
        let slice =
            Rect::new(area.x + area.w * i as f32 / slices as f32, top, area.w / slices as f32, area.bottom() - top);
        let light = 0.5 * (1.0 - (top - area.y) / area.h);
        game.canvas.rect(slice, Paint::vertical(slice, WHITE.alpha(light), WHITE.alpha(0.0)));
    }
    for (i, pair) in ranks.windows(2).enumerate() {
        let from = (area.x + step * i as f32, y(pair[0]));
        let to = (area.x + step * (i + 1) as f32, y(pair[1]));
        game.canvas.line(from, to, width, true, WHITE);
    }
}

/// Diagonal stripes over a banner that is not shown to others.
fn draw_stripes(game: &mut Game, rect: Rect, opacity: f32) {
    game.canvas.save();
    game.canvas.clip(rect);
    game.canvas.fade(opacity);
    game.canvas.rect(rect, BLACK.alpha(HIDDEN_TINT[1]));
    let length = rect.w + rect.h;
    let width = length * 0.05;
    let extra = 1.0 - (1.0 - HIDDEN_TINT[0]) / (1.0 - HIDDEN_TINT[1]);
    let mut x = rect.x + width / 2.0;
    while x < rect.right() + rect.h {
        let line = width / 2_f32.sqrt();
        game.canvas.line(
            (x - rect.h * 1.5, rect.y - rect.h * 0.5),
            (x + rect.h * 0.5, rect.bottom() + rect.h * 0.5),
            line,
            false,
            BLACK.alpha(extra),
        );
        x += width * 2.0;
    }
    game.canvas.restore();
}

/// Dark card with a light border.
fn draw_card(game: &mut Game, area: Rect, top: Color, bottom: Color, edge: [f32; 2]) {
    let px = game.u.px(1.0).max(1.0);
    let radius = 5.0 * game.u.px(1.0);
    game.canvas.round_rect(area, radius, Paint::vertical(area, top, bottom));
    let line = [area.x, area.bottom(), area.right(), area.y];
    let [bright, dim] = edge.map(|alpha| WHITE.alpha(alpha));
    let stops = vec![(0.0, bright), (0.1, dim), (0.9, dim), (1.0, bright)];
    game.canvas.border(area, radius, px, Paint::Linear(line, stops));
}

fn draw_title(game: &mut Game, area: Rect, icon: &'static str, title: &str) {
    let size = game.u.vh(2.0);
    let x = area.x + game.u.vw(3.0);
    let cy = area.y + game.u.vh(2.0) + size / 2.0;
    game.icon(icon, x + size / 2.0, cy, size, WHITE);
    game.say(title, x + size + 4.0 * game.u.px(1.0), cy, &heading(400, game.u.vh(1.8), WHITE));
}

/// Height of a card with plays.
fn plays_height(game: &Game, plays: &Pending<Vec<Played>>) -> f32 {
    let count = plays.get().and_then(|plays| plays.as_ref().ok()).map_or(0, Vec::len);
    let content = if count == 0 { 2.8 } else { 8.0 * count as f32 };
    game.u.vh(2.0 + 2.15 + content + 2.0 + 1.0)
}

fn draw_plays(game: &mut Game, plays: &Pending<Vec<Played>>, area: Rect, is_best: bool) {
    let u = game.u;
    let px = u.px(1.0);
    let Some(Ok(plays)) = plays.get() else { return };
    let x = area.x + u.vw(3.0);
    let mut y = area.y + u.vh(2.0 + 2.15 + 1.0);
    if plays.is_empty() {
        let style = heading(400, u.vh(1.5), WHITE.alpha(0.5));
        game.say("nothing_here", x, y + u.vh(1.0), &style);
        return;
    }
    let is_original = game.settings.general.detail_lang == "original";
    let resolution = game.settings.display.album_res;
    let plain = heading(400, u.vh(1.8), WHITE).spacing(0.0);
    for play in plays {
        y += u.vh(1.0);
        let row = Rect::new(x, y, area.w - u.vw(6.0), u.vh(7.0));
        y = row.bottom();
        if row.bottom() < 0.0 || row.y > game.h {
            continue;
        }
        draw_card(game, row, Color::rgb(0x1C1C1C), Color::rgb(0x0A0A0A), [0.6, 0.2]);
        let track = game.library.find(&play.filename).cloned();
        let index = (play.difficulty as usize).clamp(1, 3) - 1;
        let level = track.as_ref().map_or(0, |track| track.difficulty[index]);
        let left = row.x + u.vw(2.0);
        let cy = row.cy();
        game.write(&format!("{} {level}", DIFFICULTY_NAMES[index]), left, cy, &plain.weight(600));
        let size = u.vh(5.0);
        let album = Rect::new(left + u.vh(9.0), cy - size / 2.0, size, size);
        let picture = Picture::Album { file: play.filename.clone(), resolution };
        if let Some(image) = game.pictures.get(&game.client, &picture) {
            game.canvas.image(&image, album);
        }
        let names = album.right() + 10.0 * px;
        let (title, producer) = track.map_or((play.filename.clone(), String::new()), |track| {
            (track.title(is_original).to_owned(), track.producer.clone())
        });
        game.write(&title, names, cy - u.vh(0.9) - px, &plain.weight(600).size(u.vh(2.0)));
        game.write(&producer, names, cy + u.vh(1.2) + px, &plain.size(u.vh(1.5)));

        let mut right = row.right() - u.vw(2.0);
        let gain = if is_best && play.rating == 0.0 { "-".into() } else { format!("+{:.2}", play.rating / 100.0) };
        let gain = format!("{} {gain}", game.lang.get("rating"));
        right -= game.write(&gain, right, cy, &plain.weight(600).spacing(-0.5).right()) + u.vw(1.0);
        let details = [format!("{:.2}%", play.accuracy), with_commas(play.record as i64), play.judge.clone()];
        for detail in details {
            right -= game.write(&detail, right, cy, &plain.right()) + u.vw(1.0);
        }
    }
}

impl View for Profile {
    fn open(&mut self, game: &mut Game) {
        game.music.open_side(&game.audio, game.now, Side::Profile);
    }

    fn close(&mut self, game: &mut Game) {
        game.music.close_side(&game.audio, game.now);
    }

    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        self.best.poll();
        self.recent.poll();
        let person = match self.person.poll() {
            Some(Ok(person)) => Some(person.clone()),
            _ => None,
        };
        self.draw_background(game, person.as_ref());
        let is_closing = page::close(game, true);
        let Some(person) = person else {
            let key = if self.person.is_running() { "loading" } else { "profile_failed" };
            let style = text(500, game.u.vh(2.0), WHITE.alpha(0.7)).center();
            game.say(key, game.w / 2.0, game.h / 2.0, &style);
            return is_closing.then_some(Go::Back);
        };
        if self.is_mine {
            self.banner.get_or_insert_with(|| person.banner.clone());
        }
        let banners: Vec<(usize, String)> = self
            .banner
            .as_ref()
            .unwrap_or(&person.banner)
            .iter()
            .cloned()
            .enumerate()
            .filter(|(_, name)| self.is_mine || !name.contains(HIDDEN))
            .collect();

        let u = game.u;
        let rows = banners.len().div_ceil(banners_per_row(game));
        let banner_height =
            u.vh(2.0 + 2.15 + 1.0 + 2.0) + if rows == 0 { u.vh(2.0) } else { u.vw(2.3 + 2.45 * (rows as f32 - 1.0)) };
        let heights = [
            u.vh(2.0 + 2.15 + 3.6 + 6.0 * 1.8 + 1.6) + 44.0 * u.px(1.0),
            banner_height,
            plays_height(game, &self.best),
            plays_height(game, &self.recent),
        ];
        let gap = u.vh(2.0);
        let height = u.vh(15.55) + heights.iter().map(|height| height + gap).sum::<f32>() + u.vh(3.0);
        let top = page::scroll(game, &mut self.scroll, "profile", height);

        let shown = 1.0 - game.ui.fade("profile cards", self.is_background_shown, 300.0, EASE_IN_OUT);
        self.draw_name(game, &person, top);
        if self.is_mine {
            let style = text(400, u.vh(1.6), WHITE.alpha(0.667 * shown)).right();
            let right = game.w - u.vw(5.0 + 0.8 + 1.0) - u.vh(3.0 + 5.6);
            game.say("profile_description", right, u.vh(7.5), &style);
        }
        let mut is_on_card = false;
        let mut y = top + u.vh(15.55);
        let titles = [("rate", "rating"), ("medal", "showcase"), ("star", "best_play"), ("recent", "recent_play")];
        let is_covered = game.ui.is_covered();
        game.ui.cover(is_covered || self.is_background_shown);
        game.canvas.save();
        game.canvas.fade(shown);
        for (i, ((icon, title), height)) in titles.into_iter().zip(heights).enumerate() {
            y += gap;
            let area = Rect::new(u.vw(5.0), y, u.vw(90.0), height);
            y = area.bottom();
            is_on_card |= game.ui.is_over(area);
            if shown <= 0.0 || area.bottom() < 0.0 || area.y > game.h {
                continue;
            }
            draw_card(game, area, Color::rgb(0x222222).alpha(0.92), Color::rgb(0x111111).alpha(0.92), [0.8, 0.4]);
            draw_title(game, area, icon, title);
            match i {
                0 => self.draw_rating(game, &person, area),
                1 => self.draw_banners(game, &banners, area),
                2 => draw_plays(game, &self.best, area, true),
                _ => draw_plays(game, &self.recent, area, false),
            }
        }
        game.canvas.restore();
        game.ui.cover(is_covered);

        let page_area = Rect::new(0.0, u.vh(11.0), game.w, game.h);
        if !is_on_card && !game.ui.wants_hand() && game.ui.is_released_in(page_area) {
            self.is_background_shown = !self.is_background_shown;
        }
        is_closing.then_some(Go::Back)
    }
}
