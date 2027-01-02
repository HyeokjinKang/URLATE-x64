//! Main menu.

use super::about::About;
use super::credits::Credits;
use super::morph::Places;
use super::options::Options;
use super::page::{FOCUS_GAP, LINK, gear, link};
use super::profile::Profile;
use super::ranking::{Ranking, draw_player};
use super::select::Select;
use super::{CARD_RADIUS_VH, Entry, Go};
use crate::app::{Game, Pending};
use crate::gfx::{BLACK, Color, Paint, Rect, WHITE};
use crate::keys;
use crate::net::api::Notice;
use crate::platform::clock;
use crate::screens::play::Setup;
use crate::sounds::Cue;
use crate::ui::backdrop::Look;
use crate::ui::controls::DARK;
use crate::ui::dialog::Question;
use crate::ui::ease::{EASE, EASE_IN_OUT, Ease, POP, SWIFT};
use crate::ui::pictures::Picture;
use crate::ui::pointer::PRESSED;
use crate::ui::{heading, text};

/// From the opening of the menu until its entries appear
pub const APPEAR_DELAY_MS: f64 = 500.0;
const SETTLE_MS: f64 = 1000.0;
const NAME_EASE: Ease = Ease(0.25, 1.0, 0.5, 1.0);
const GRAY: Color = Color::rgb(0xBBBBBB);
/// The play card is large, so it gives way less
const CARD_PRESSED: f32 = 0.97;
/// Icons at the top with their names, from the right
const HEADER: [(&str, &str); 4] =
    [("power", "quit"), ("settings", "settings"), ("info-circle", "credits"), ("help-circle", "about_title")];

/// Image, title and subtitle of the entries next to the play card
const SIDE: [(&str, &str, &str, &str); 2] = [
    ("nav/editor", "nav/editor-active", "editor_title", "editor_subtitle"),
    ("nav/rank", "nav/rank-active", "rank_title", "rank_subtitle"),
];
const ICON_VH: f32 = 12.0;
/// From an icon to its text
const TEXT_GAP_VH: f32 = 2.5;
const CARD_PAD_VH: f32 = 5.0;

/// Time the entries take to come in, and how far they come
const COME_MS: f64 = 800.0;
const COME_VW: f32 = 8.0;
const COME_FADE_MS: f64 = 500.0;

const TILT_DEGREES: f32 = 5.0;
const TILT_FOLLOW_MS: f64 = 90.0;
const MAX_STEP_MS: f64 = 50.0;
/// The album behind the card, which drifts from one of these to the other and back
const DRIFT_MS: f64 = 12_000.0;
const DRIFT_SCALE: [f32; 2] = [1.4, 1.9];
const DRIFT_DEGREES: [f32; 2] = [-8.0, 8.0];
const CARD_LOOK: Look = Look { blur: 70.0, saturation: 1.1, brightness: 1.0 };

/// Motion of the play card.
#[derive(Default)]
struct Scene {
    last_ms: f64,
    drift_ms: f64,
    /// Where the pointer is on the card, from -1 to 1
    tilt: [f32; 2],
}

impl Scene {
    fn step(&mut self, now: f64, card: Rect, pointer: Option<(f32, f32)>) {
        let elapsed = (now - self.last_ms).clamp(0.0, MAX_STEP_MS);
        self.drift_ms += elapsed;
        let target = pointer.map_or([0.0; 2], |(x, y)| {
            [(x - card.x) / card.w * 2.0 - 1.0, (y - card.y) / card.h * 2.0 - 1.0].map(|at| at.clamp(-1.0, 1.0))
        });
        let follow = 1.0 - (-elapsed / TILT_FOLLOW_MS).exp() as f32;
        for (tilt, target) in self.tilt.iter_mut().zip(target) {
            *tilt += (target - *tilt) * follow;
        }
    }

    /// Scale and angle of the album behind the card.
    fn drift(&self) -> (f32, f32) {
        let turn = (self.drift_ms / DRIFT_MS) % 2.0;
        let at = EASE_IN_OUT.at(if turn > 1.0 { 2.0 - turn } else { turn } as f32);
        let between = |[from, to]: [f32; 2]| from + (to - from) * at;
        (between(DRIFT_SCALE), between(DRIFT_DEGREES).to_radians())
    }
}

/// Where everything on the menu lies.
struct Layout {
    places: Places,
    title: Vec<String>,
    artist: String,
    album: Picture,
    side: [Rect; 2],
}

pub struct Menu {
    since: f64,
    entry: Entry,
    notice: Pending<Notice>,
    scene: Scene,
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
        Self { since: game.now, entry, notice, scene: Scene::default() }
    }

    pub fn entry(&self) -> Entry {
        self.entry
    }

    pub fn frame(&mut self, game: &mut Game) -> Option<Go> {
        Select::settle(game);
        Select::prepare(game);
        game.ui.focus.use_default();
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

    /// Where the song select grows from.
    pub fn places(&self, game: &mut Game) -> Places {
        layout(game).places
    }

    fn entries(&mut self, game: &mut Game, shown: f32) -> Option<Go> {
        let layout = layout(game);
        let (now, u) = (game.now, game.u);
        if !game.ui.is_covered() && !game.is_still {
            self.scene.step(now, layout.places.card, game.ui.pointer);
        }
        self.scene.last_ms = now;
        // The entries come in one after the other
        let appears_ms = if self.entry == Entry::Start { self.since + APPEAR_DELAY_MS } else { f64::MIN };
        let comes = |i: usize| {
            let start = appears_ms + 100.0 * i as f64;
            let side = if i == 0 { -1.0 } else { 1.0 };
            let way = if game.is_still { 0.0 } else { 1.0 - SWIFT.since(now, start, COME_MS) };
            (EASE.since(now, start, COME_FADE_MS), u.vw(COME_VW) * side * way)
        };
        let comes = [comes(0), comes(1), comes(2)];
        let mut go = None;
        game.canvas.save();
        game.canvas.fade(shown);
        game.canvas.scale_about(game.w / 2.0, game.h / 2.0, 0.9 + 0.1 * shown);

        let card = layout.places.card;
        if game.ui.is_chosen("play card", card, Cue::Select) {
            go = Some(Go::Open(Box::new(Select::new(game))));
        }
        game.canvas.save();
        game.canvas.fade(comes[0].0);
        game.canvas.translate(comes[0].1, 0.0);
        self.play_card(game, &layout);
        game.canvas.restore();

        for (i, area) in layout.side.into_iter().enumerate() {
            if game.ui.is_chosen(("menu", i), area, Cue::Select) {
                go = Some(if i == 0 { Go::Edit } else { Go::Open(Box::new(Ranking::new(game))) });
            }
            game.canvas.save();
            game.canvas.fade(comes[i + 1].0);
            game.canvas.translate(comes[i + 1].1, 0.0);
            draw_side(game, i, area);
            game.canvas.restore();
        }
        game.canvas.restore();
        go
    }

    fn play_card(&self, game: &mut Game, layout: &Layout) {
        let u = game.u;
        let Places { card, album, song } = layout.places;
        let radius = u.vh(CARD_RADIUS_VH);
        let is_hot = game.ui.is_over(card) || game.ui.is_focused("play card");
        let hover = game.ui.fade("play hover", is_hot, 200.0, EASE);
        let light = game.ui.fade("play light", is_hot, 300.0, EASE);
        let [tilt_x, tilt_y] = self.scene.tilt;
        let degrees = TILT_DEGREES.to_radians();
        game.canvas.save();
        game.canvas.tilt(card.cx(), card.cy(), -tilt_y * degrees, tilt_x * degrees);
        game.press("play card", card, CARD_PRESSED);
        game.canvas.shadow(card, radius, u.vh(2.0), Color::rgb(0x464646).alpha(0.1));
        game.canvas.round_rect(card, radius, BLACK);

        game.canvas.save();
        game.canvas.mask(card, radius);
        if let Some(image) = game.pictures.blurred(&game.client, &layout.album, CARD_LOOK) {
            let (scale, angle) = self.scene.drift();
            let size = card.w.max(card.h) * 1.2;
            game.canvas.save();
            game.canvas.translate(card.cx(), card.cy());
            game.canvas.scale(scale, scale);
            game.canvas.rotate(angle);
            game.canvas.image_cover(&image, Rect::centered(0.0, 0.0, size, size), 0.0, WHITE.alpha(0.5));
            game.canvas.restore();
        }
        let title = heading(400, u.vh(4.0), WHITE);
        let mut y = song.y;
        for line in &layout.title {
            game.write(line, song.x, y + u.vh(2.4), &title);
            y += u.vh(4.8);
        }
        game.write(&layout.artist, song.x, y + u.vh(1.2), &title.size(u.vh(2.0)));

        let size = u.vh(ICON_VH);
        let icon = Rect::new(song.x, card.bottom() - u.vh(CARD_PAD_VH) - size, size, size);
        draw_icon(game, icon, "nav/play", "nav/play-active", hover);
        let x = icon.right() + u.vh(TEXT_GAP_VH);
        draw_label(game, x, icon.cy(), 5.0, ["play_title", "play_subtitle"], WHITE);

        if let Some(image) = game.pictures.get(&game.client, &layout.album) {
            let (x, y) = (album.x + u.vh(0.8) * tilt_x, album.y + u.vh(0.8) * tilt_y);
            game.canvas.image(&image, Rect { x, y, ..album });
        }
        game.canvas.restore();
        if light > 0.0 {
            let x = card.cx() + card.w / 2.0 * tilt_x;
            let y = card.cy() + card.h / 2.0 * tilt_y;
            let reach = (card.w / 2.0 * (1.0 + tilt_x.abs())).hypot(card.h / 2.0 * (1.0 + tilt_y.abs())) * 0.6;
            let stops = vec![(0.0, WHITE.alpha(0.3 * light)), (1.0, WHITE.alpha(0.0))];
            game.canvas.round_rect(card, radius, Paint::Radial([x, y, reach], stops));
        }
        game.canvas.restore();
        game.canvas.restore();
    }

    fn header(&mut self, game: &mut Game) -> Option<Go> {
        let mut go = self.player(game);
        let cy = game.u.vh(7.5);
        let size = game.u.vh(3.0);
        let px = game.u.px(1.0);
        let mut right = game.w - game.u.vw(5.0);
        for (i, (name, label)) in HEADER.into_iter().enumerate() {
            let rect = Rect::new(right - size, cy - size / 2.0, size, size);
            let label = game.lang.get(label).to_owned();
            game.ui.tip(("header", i), rect, &label);
            let is_hot = game.ui.is_over(rect);
            game.press(("header", i), rect, PRESSED);
            if name == "settings" {
                let turn = game.ui.fade("menu gear", is_hot, 300.0, EASE);
                gear(game, rect, turn, BLACK);
            } else {
                game.icon(name, rect.cx(), rect.cy(), size, BLACK);
            }
            game.canvas.restore();
            game.focus_ring(("header", i), rect, size / 2.0, FOCUS_GAP, DARK);
            let is_entered = game.ui.item(("header", i), rect);
            if game.ui.is_clicked(rect) || is_entered {
                match i {
                    0 => ask_to_quit(game),
                    1 => go = Some(Go::Open(Box::new(Options::new(game)))),
                    2 => go = Some(Go::Open(Box::new(Credits::default()))),
                    _ => go = Some(Go::Open(Box::new(About::default()))),
                }
            }
            right -= size + 7.0 * px;
            if i + 1 < HEADER.len() {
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
        game.focus_ring("player", picture, size / 2.0, FOCUS_GAP, DARK);
        let is_entered = game.ui.item("player", picture);
        let is_clicked = is_entered
            || game.ui.is_clicked(picture)
            || (name.is_none() && game.ui.is_clicked(Rect::new(x, picture.y, width, size)));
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
                is_required: true,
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

fn layout(game: &mut Game) -> Layout {
    let u = game.u;
    let style = text(700, u.vh(3.0), BLACK);
    let small = text(300, u.vh(2.0), BLACK);
    let mut label = 0.0_f32;
    for (_, _, title, subtitle) in SIDE {
        label = label.max(game.fonts.measure(game.lang.get(title), &style));
        label = label.max(game.fonts.measure(game.lang.get(subtitle), &small));
    }
    let side_width = u.vh(ICON_VH + TEXT_GAP_VH) + label;
    let size = (u.vh(80.0).min(u.vw(58.0)), u.vh(44.0));
    let left = (game.w - size.0 - u.vw(4.0) - side_width) / 2.0;
    let card = Rect::new(left, (game.h - size.1) / 2.0, size.0, size.1);
    let side = [-9.0, 9.0].map(|y| {
        let height = u.vh(ICON_VH);
        Rect::new(card.right() + u.vw(4.0), card.cy() + u.vh(y) - height / 2.0, side_width, height)
    });

    let pad = u.vh(CARD_PAD_VH);
    let inner = card.inset(pad, pad);
    let play = game.fonts.measure(game.lang.get("play_title"), &style.size(u.vh(5.0)));
    let rest = inner.w - u.vh(ICON_VH + TEXT_GAP_VH + 3.0) - play;
    let album = (inner.w / 2.0).min(inner.h).min(rest).max(1.0);
    let album = Rect::new(inner.right() - album, inner.cy() - album / 2.0, album, album);
    let room = (album.x - u.vh(3.0) - inner.x).max(1.0);
    let is_original = game.settings.general.detail_lang == "original";
    let track = game.library.find(&game.select.song_name);
    let (title, artist) =
        track.map_or_else(Default::default, |track| (track.title(is_original).to_owned(), track.producer.clone()));
    let style = heading(400, u.vh(4.0), WHITE);
    let mut title = game.fonts.wrap(&title, &style, room);
    if title.len() > 2 {
        let rest = title.split_off(1).join(" ");
        title.push(rest);
    }
    let title: Vec<String> = title.iter().map(|line| game.fonts.ellipsize(line, &style, room)).collect();
    let artist = game.fonts.ellipsize(&artist, &style.size(u.vh(2.0)), room);
    let height = u.vh(4.8 * title.len() as f32 + 2.4);
    let song = Rect::new(inner.x, inner.y, room, height);
    let picture = Picture::Album { file: game.select.song_name.clone(), resolution: game.settings.display.album_res };
    Layout { places: Places { card, album, song }, title, artist, album: picture, side }
}

fn draw_side(game: &mut Game, i: usize, area: Rect) {
    let (image, active, title, subtitle) = SIDE[i];
    let u = game.u;
    let is_hot = game.ui.is_over(area) || game.ui.is_focused(("menu", i));
    let is_down = game.ui.is_down(area);
    let hover = game.ui.fade(("side", i), is_hot, 200.0, EASE);
    let pop = game.ui.fade(("side pop", i), is_hot, 250.0, POP);
    let scale = if is_hot { 1.08 } else { 1.0 };
    let (scale, duration) = if is_down { (PRESSED, 50.0) } else { (scale, 250.0) };
    let scale = game.ui.glide(("side scale", i), scale, duration, POP);
    let icon = Rect::new(area.x, area.y, area.h, area.h);
    game.canvas.save();
    game.canvas.translate(icon.cx(), icon.cy());
    game.canvas.rotate((-6.0 * pop).to_radians());
    game.canvas.scale(scale, scale);
    draw_icon(game, Rect::centered(0.0, 0.0, icon.w, icon.h), image, active, hover);
    game.canvas.restore();
    draw_label(game, icon.right() + u.vh(TEXT_GAP_VH + pop), area.cy(), 3.0, [title, subtitle], BLACK);
}

fn draw_icon(game: &mut Game, area: Rect, image: &str, active: &str, hover: f32) {
    let px = game.u.px(1.0);
    game.canvas.shadow(area.inset(area.w * 0.09, area.h * 0.09), area.w * 0.05, 20.0 * px, SHADOW);
    for (name, opacity) in [(image, 1.0), (active, hover)] {
        if opacity > 0.0 {
            let image = game.art.image(name);
            game.canvas.image_with(&image, area, [0.0, 0.0, 1.0, 1.0], 0.0, WHITE.alpha(opacity));
        }
    }
}

/// Title and subtitle of an entry, in the middle of its icon.
fn draw_label(game: &mut Game, x: f32, cy: f32, size: f32, keys: [&str; 2], ink: Color) {
    let u = game.u;
    let px = u.px(5.0);
    let line = size * 1.2;
    let top = cy - (u.vh(line + 1.0 + 2.4) - px) / 2.0;
    game.say(keys[0], x, top + u.vh(0.5 + line / 2.0), &text(700, u.vh(size), ink));
    game.say(keys[1], x, top + u.vh(line + 1.0 + 1.2) - px, &text(300, u.vh(2.0), ink));
}
