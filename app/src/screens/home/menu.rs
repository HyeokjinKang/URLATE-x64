//! Main menu.

use super::about::About;
use super::credits::Credits;
use super::options::Options;
use super::page::{LINK, link};
use super::profile::Profile;
use super::ranking::{Ranking, draw_player};
use super::select::Select;
use super::{Entry, Go};
use crate::app::{Game, Pending};
use crate::gfx::{BLACK, Color, Rect, WHITE};
use crate::keys;
use crate::net::api::Notice;
use crate::platform::clock;
use crate::platform::storage::open_in_browser;
use crate::screens::play::Setup;
use crate::ui::dialog::Question;
use crate::ui::ease::{EASE, Ease};
use crate::ui::{heading, text};

/// From the opening of the menu until its entries appear
pub const APPEAR_DELAY_MS: f64 = 500.0;
const SETTLE_MS: f64 = 1000.0;
const NAME_EASE: Ease = Ease(0.25, 1.0, 0.5, 1.0);
const GRAY: Color = Color::rgb(0xBBBBBB);

/// Image, title and subtitle of the entries
const ENTRIES: [(&str, &str, &str, &str); 4] = [
    ("nav/play", "nav/play-active", "play_title", "play_subtitle"),
    ("nav/editor", "nav/editor-active", "editor_title", "editor_subtitle"),
    ("nav/rank", "nav/rank-active", "rank_title", "rank_subtitle"),
    ("nav/info", "nav/info-active", "about_title", "about_subtitle"),
];

pub struct Menu {
    since: f64,
    entry: Entry,
    notice: Pending<Notice>,
}

impl Menu {
    pub fn new(game: &mut Game, entry: Entry) -> Self {
        let language = game.lang.language.code();
        let notice = game.client.run(move |link| link.notice(language));
        if entry != Entry::Select {
            let resolution = game.settings.sound.res.clone();
            game.music.prepare_theme(&game.client, &resolution);
            game.music.play_theme(game.now);
        }
        Self { since: game.now, entry, notice }
    }

    pub fn entry(&self) -> Entry {
        self.entry
    }

    pub fn frame(&mut self, game: &mut Game) -> Option<Go> {
        let full = super::page::full(game);
        game.canvas.rect(full, WHITE);
        let background = game.art.image("backgrounds/main");
        game.canvas.image_cover(&background, full, 0.0, WHITE);

        let appears_ms = self.since + APPEAR_DELAY_MS;
        let shown = if self.entry == Entry::Start { EASE.since(game.now, appears_ms, SETTLE_MS) } else { 1.0 };
        let mut go = self.entries(game, shown);
        game.canvas.save();
        game.canvas.fade(shown);
        go = self.header(game).or(go);
        self.footer(game);
        game.canvas.restore();
        if game.ui.is_key(keys::ESCAPE) {
            ask_to_quit(game);
        }
        if game.dialog.take("quit").is_some_and(|answer| answer.button == Some(0)) {
            game.is_quitting = true;
        }
        self.ask_tutorial(game).or(go)
    }

    fn entries(&self, game: &mut Game, shown: f32) -> Option<Go> {
        let (width, gap) = (game.u.vw(13.0), game.u.vw(2.0));
        let size = game.u.vh(18.0);
        let top = game.u.vh(37.85);
        let left = game.u.vw(21.0);
        let mut picked = None;
        game.canvas.save();
        game.canvas.fade(shown);
        game.canvas.scale_about(game.w / 2.0, game.h / 2.0, 0.9 + 0.1 * shown);
        for (i, (image, active, title, subtitle)) in ENTRIES.into_iter().enumerate() {
            let area = Rect::new(left + (width + gap) * i as f32, top, width, game.u.vh(24.3));
            let icon = Rect::new(area.cx() - size / 2.0, top, size, size);
            let hover = game.ui.is_hot(icon);
            let hover = game.ui.fade(("menu", i), hover, 200.0, EASE);
            game.canvas.shadow(icon.inset(size * 0.09, size * 0.09), size * 0.05, 20.0 * game.u.px(1.0), SHADOW);
            for (name, opacity) in [(image, 1.0), (active, hover)] {
                if opacity > 0.0 {
                    let image = game.art.image(name);
                    game.canvas.image_with(&image, icon, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE.alpha(opacity));
                }
            }
            game.say(title, area.cx(), top + game.u.vh(20.3), &text(700, game.u.vh(3.0), BLACK).center());
            game.say(subtitle, area.cx(), top + game.u.vh(23.1), &text(300, game.u.vh(2.0), BLACK).center());
            if game.ui.is_clicked(area) {
                picked = Some(i);
            }
        }
        game.canvas.restore();
        match picked? {
            0 => Some(Go::Open(Box::new(Select::new(game)))),
            1 => {
                open_in_browser(&format!("{}/editor", game.client.addresses().site));
                None
            }
            2 => Some(Go::Open(Box::new(Ranking::new(game)))),
            _ => Some(Go::Open(Box::new(About::default()))),
        }
    }

    fn header(&mut self, game: &mut Game) -> Option<Go> {
        let mut go = self.player(game);
        let cy = game.u.vh(7.5);
        let size = game.u.vh(3.0);
        let px = game.u.px(1.0);
        let mut right = game.w - game.u.vw(5.0);
        for (i, name) in ["power", "settings", "info-circle"].into_iter().enumerate() {
            let rect = Rect::new(right - size, cy - size / 2.0, size, size);
            game.icon(name, rect.cx(), rect.cy(), size, BLACK);
            if game.ui.is_clicked(rect) {
                match i {
                    0 => ask_to_quit(game),
                    1 => go = Some(Go::Open(Box::new(Options::new(game)))),
                    _ => go = Some(Go::Open(Box::new(Credits::default()))),
                }
            }
            right -= size + 7.0 * px;
            if i < 2 {
                game.canvas.rect(Rect::new(right - px, cy - 8.0 * px, 2.0 * px, 16.0 * px), GRAY);
                right -= 6.0 * px;
            }
        }
        if let Some(Ok(notice)) = self.notice.poll() {
            game.canvas.rect(Rect::new(right - px, cy - 8.0 * px, 2.0 * px, 16.0 * px), GRAY);
            right -= 6.0 * px;
            let style = text(400, game.u.vh(1.8), BLACK).right();
            let label = format!("{} | {}", game.lang.date(&notice.date), notice.title);
            let label = game.fonts.ellipsize(&label, &style, game.u.vw(30.0));
            link(game, &label, right, cy, &style, &notice.url);
        }
        go
    }

    fn player(&self, game: &mut Game) -> Option<Go> {
        let size = game.u.vh(5.0);
        let cy = game.u.vh(7.5);
        let picture = Rect::new(game.u.vw(5.0), cy - size / 2.0, size, size);
        let border = 2.0 * game.u.px(1.0);
        game.canvas.shadow(picture, size / 2.0, game.u.vw(2.0), Color::rgb(0x141414).alpha(0.1));
        let user = game.account.user.as_ref();
        let address = user.and_then(|user| user.picture.clone());
        let is_explicit = user.is_some_and(|user| user.explicit as u32 % 2 == 1);
        draw_player(game, picture, address.as_deref(), is_explicit);
        game.canvas.border(picture, size / 2.0, border, BLACK);

        let is_hot = game.ui.is_hot(picture);
        let name = game.account.nickname().map(str::to_owned);
        let style = heading(600, game.u.vh(2.5), BLACK);
        let label = name.clone().unwrap_or_else(|| game.lang.get("login").to_owned());
        let shown = if name.is_some() { game.ui.fade("name", is_hot, 500.0, NAME_EASE) } else { 1.0 };
        let x = picture.right() + game.u.vw(1.0) * shown;
        let width = game.fonts.measure(&label, &style);
        let is_clicked =
            game.ui.is_clicked(picture) || (name.is_none() && game.ui.is_clicked(Rect::new(x, picture.y, width, size)));
        game.write(&label, x, cy, &style.color(BLACK.alpha(shown)));
        if !is_clicked {
            return None;
        }
        match name {
            Some(name) => Some(Go::Open(Box::new(Profile::new(game, &name, true)))),
            None => {
                game.sign_in();
                None
            }
        }
    }

    fn footer(&self, game: &mut Game) {
        let cy = game.u.vh(95.0);
        let icon = game.u.vh(3.0);
        let left = game.u.vw(5.0);
        game.icon("cursor-pointer", left + icon / 2.0, cy, icon, BLACK);
        let style = text(400, game.u.vh(2.0), BLACK);
        let mut x = left + icon + game.u.vh(1.2);
        x += game.write("Click to ", x, cy, &style);
        game.write("Select", x, cy, &style.weight(700));

        let style = text(700, game.u.vh(3.0), BLACK);
        let is_original = game.settings.general.detail_lang == "original";
        let song = if game.music.has_preview() {
            game.library.find(&game.select.song_name).map(|track| track.title(is_original).to_owned())
        } else {
            None
        };
        let song = song.unwrap_or_else(|| "URLATE Theme".into());
        let note = game.art.image("icons/note");
        let note_height = game.u.vh(2.4);
        let space = game.u.vh(0.9);
        let width = game.fonts.measure(&song, &style) + note_height * note.ratio() + space;
        let x = (game.w - width) / 2.0;
        let y = game.u.vh(93.85);
        game.canvas.image(&note, Rect::new(x, y - note_height / 2.0, note_height * note.ratio(), note_height));
        game.write(&song, x + note_height * note.ratio() + space, y, &style);
        game.write("URLATE", game.w / 2.0, game.u.vh(97.05), &text(700, game.u.vh(1.5), BLACK).center());

        let style = text(400, game.u.vh(1.6), BLACK);
        let right = game.w - game.u.vw(5.0);
        let parts = ["more_info_before", "more_info_link", "more_info_after"].map(|key| game.lang.get(key).to_owned());
        let y = game.u.vh(94.0);
        let widths = [0, 1, 2].map(|i| game.fonts.measure(&parts[i], &style));
        let mut x = right - widths.iter().sum::<f32>();
        x += game.write(&parts[0], x, y, &style);
        let url = format!("{}/info", game.client.addresses().site);
        x += link(game, &parts[1], x, y, &style.color(LINK), &url);
        game.write(&parts[2], x, y, &style);
        let y = game.u.vh(95.9);
        let tail = ", All contents cannot be copied without permission.";
        let mut x = right - game.fonts.measure(tail, &style);
        game.write(tail, x, y, &style);
        x -= game.fonts.measure("URLATE", &style.weight(700));
        game.write("URLATE", x, y, &style.weight(700));
        game.write(&format!("© {} ", clock::year()), x, y, &style.right());
    }

    /// Offer the tutorial to those who have not played it.
    fn ask_tutorial(&self, game: &mut Game) -> Option<Go> {
        if let Some(answer) = game.dialog.take("tutorial") {
            match answer.button {
                Some(0) => return Some(Go::Play(Box::new(Setup::tutorial()))),
                Some(_) => game.finish_tutorial(),
                None => {}
            }
        }
        let is_new = !game.device.has_seen_tutorial
            && match &game.account.user {
                Some(user) => user.tutorial >= 3.0,
                None => !game.client.has_session(),
            };
        let is_asked = game.now - self.since > APPEAR_DELAY_MS + SETTLE_MS && !game.ui.is_covered();
        if is_new && is_asked && !game.dialog.is_open() {
            let question = Question {
                title: game.lang.get("welcome_title").to_owned(),
                message: game.lang.get("tutorial_prompt").to_owned(),
                buttons: ["tutorial_accept", "tutorial_skip"].map(|key| game.lang.get(key).to_owned()).to_vec(),
                is_waiting: true,
                ..Default::default()
            };
            game.dialog.ask(game.now, "tutorial", question);
        }
        None
    }
}

fn ask_to_quit(game: &mut Game) {
    let question = Question {
        title: game.lang.get("quit_title").to_owned(),
        buttons: ["quit", "cancel"].map(|key| game.lang.get(key).to_owned()).to_vec(),
        ..Default::default()
    };
    game.dialog.ask(game.now, "quit", question);
}

const SHADOW: Color = Color::rgb(0x323232).alpha(0.2);
