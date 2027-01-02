//! Settings.

use super::sync::{Kind as SyncKind, Sync};
use super::{Go, View, page};
use crate::app::Game;
use crate::audio::{self, Group, Mode, Output, State};
use crate::gfx::{Color, Rect, WHITE};
use crate::keys;
use crate::lang::Language;
use crate::platform::display::{Screen, ScreenMode, Size};
use crate::screens::play::Setup;
use crate::settings::HIT_SOUNDS;
use crate::sounds::Cue;
use crate::ui::controls::{
    At, DARK, INK, Kind, Range, button, button_width, chip, icon_button, quiet_select, range, select, select_rect,
    still_select, toggle, wide_select_rect,
};
use crate::ui::ease::EASE;
use crate::ui::keycap::{self, say_with_shift};
use crate::ui::pointer::PRESSED;
use crate::ui::scroll::{Look, Scroll};
use crate::ui::text;

const TABS: [&str; 6] = ["general", "screen", "sound", "input", "ingame", "editor_title"];
const LANGUAGES: [(&str, Language); 2] = [("한국어", Language::Korean), ("English", Language::English)];
const DETAIL_LANGUAGES: [&str; 2] = ["original", "english"];
const SCREEN_MODES: [(&str, ScreenMode); 3] =
    [("fullscreen", ScreenMode::Fullscreen), ("borderless", ScreenMode::Borderless), ("window", ScreenMode::Window)];
/// Names and hints of the ways to the speakers
/// The modes carry the names of their APIs in every language
const SOUND_MODES: [(&str, &str, Mode); 4] = [
    ("WASAPI Shared", "sound_shared_hint", Mode::Shared),
    ("WASAPI Shared (RAW)", "sound_raw_hint", Mode::Raw),
    ("WASAPI Exclusive", "sound_exclusive_hint", Mode::Exclusive),
    ("ASIO®", "sound_asio_hint", Mode::Asio),
];
const ALBUM_SIZES: [u32; 3] = [100, 75, 50];
const BIT_RATES: [&str; 3] = ["96kbps", "128kbps", "192kbps"];
const HIT_SOUND_NAMES: [&str; 6] =
    ["hitsound_punch", "hitsound_tick", "hitsound_metal", "hitsound_hihat", "hitsound_clap", "hitsound_blip"];
const COMBO_COUNTS: [u32; 5] = [10, 25, 50, 100, 200];
/// When the hold sounds follow the hit in a preview
const HOLD_TICKS_MS: [f64; 3] = [300.0, 600.0, 900.0];
const JUDGES: [(&str, Color); 5] = [
    ("Perfect", Color::rgb(0x57BEEB)),
    ("Great", Color::rgb(0x73DFD2)),
    ("Good", Color::rgb(0xCCE97C)),
    ("Bad", Color::rgb(0xEDC77D)),
    ("Miss", Color::rgb(0xF96C5A)),
];

const PERCENT: Range = Range { min: 0.0, max: 100.0, step: 1.0, notch: 5.0, unit: "%" };
const SENSITIVITY: Range = Range { min: 0.25, max: 3.0, step: 0.05, notch: 0.05, unit: "x" };
const CURSOR_SIZE: Range = Range { min: 0.5, max: 2.0, step: 0.1, notch: 0.1, unit: "x" };

const LINE: Color = Color::rgb(0xEFEFEF);
const GRAY: Color = Color::rgb(0x9B9B9B);
const LABEL: Color = Color::rgb(0x606060);
const HINT: Color = Color::rgb(0xAAAAAA);
const LOOK: Look =
    Look { track: Color::rgb(0xEEEEEE), thumb: Color::rgb(0xBBBBBB), thumb_hover: Color::rgb(0x888888), width: 3.0 };

pub const ROW_VH: f32 = 7.33;
const HEAD_VH: f32 = 4.28;

pub struct Options {
    tab: usize,
    scrolls: [Scroll; TABS.len()],
    heights: [f32; TABS.len()],
    /// When the preview of the hit sound began, and how many hold sounds followed
    preview: Option<(f64, usize)>,
    /// Names of the installed ASIO drivers
    drivers: Vec<String>,
}

/* ---- Layout ------------------------------------------------------------------------ */

pub fn draw_card(game: &mut Game, area: Rect) {
    let radius = 10.0 * game.u.px(1.0);
    game.canvas.shadow(area, radius, game.u.vh(2.0), Color::rgb(0x464646).alpha(0.1));
    game.canvas.round_rect(area, radius, WHITE.alpha(0.92));
}

pub fn draw_row(game: &mut Game, left: f32, right: f32, y: f32, label: &str) -> At {
    let line = game.u.px(1.0).max(1.0);
    game.canvas.rect(Rect::new(left, y, right - left, line), LINE);
    let cy = y + game.u.vh(ROW_VH) / 2.0;
    game.say(label, left, cy, &text(500, game.u.vh(2.0), LABEL));
    At { right, cy }
}

/// Cards below each other.
struct Panel {
    left: f32,
    right: f32,
    y: f32,
    row_y: f32,
}

impl Panel {
    fn card(&mut self, game: &mut Game, title: &str, note: &str, rows: f32) {
        let u = game.u;
        let height = u.vh(2.6 + HEAD_VH + ROW_VH * rows + 1.0);
        draw_card(game, Rect::new(self.left, self.y, self.right - self.left, height));
        let x = self.left + u.vw(2.2);
        let cy = self.y + u.vh(2.6 + 1.44);
        let width = game.say(title, x, cy, &text(700, u.vh(2.4), INK));
        if !note.is_empty() {
            let key = keycap::Look::gray(u.vh(1.1));
            say_with_shift(game, note, x + width + u.vw(1.0), cy + u.vh(0.28), &text(500, u.vh(1.6), GRAY), key);
        }
        self.row_y = self.y + u.vh(2.6 + HEAD_VH);
        self.y += height + u.vh(2.4);
    }

    fn row(&mut self, game: &mut Game, label: &str) -> At {
        game.ui.focus.next_row();
        let pad = game.u.vw(2.2);
        let at = draw_row(game, self.left + pad, self.right - pad, self.row_y, label);
        self.row_y += game.u.vh(ROW_VH);
        at
    }

    fn row_with_hint(&mut self, game: &mut Game, label: &str, hint: &str) -> At {
        game.ui.focus.next_row();
        let u = game.u;
        let x = self.left + u.vw(2.2);
        let line = u.px(1.0).max(1.0);
        game.canvas.rect(Rect::new(x, self.row_y, self.right - self.left - u.vw(4.4), line), LINE);
        let cy = self.row_y + u.vh(ROW_VH) / 2.0;
        self.row_y += u.vh(ROW_VH);
        game.say(label, x, cy - u.vh(1.1), &text(500, u.vh(2.0), LABEL));
        game.say(hint, x, cy + u.vh(1.4), &text(500, u.vh(1.5), HINT));
        At { right: self.right - u.vw(2.2), cy }
    }

    fn switch(&mut self, game: &mut Game, label: &'static str, field: fn(&mut Game) -> &mut bool) {
        let at = self.row(game, label);
        let is_on = *field(game);
        if toggle(game, label, at, is_on) {
            *field(game) = !is_on;
        }
    }
}

fn texts(game: &Game, keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| game.lang.get(key).to_owned()).collect()
}

fn position<T: PartialEq>(options: &[T], value: &T) -> usize {
    options.iter().position(|option| option == value).unwrap_or(0)
}

impl Options {
    pub fn new(_game: &Game) -> Self {
        Self {
            tab: 0,
            scrolls: Default::default(),
            heights: Default::default(),
            preview: None,
            drivers: audio::drivers(),
        }
    }

    fn draw_tabs(&mut self, game: &mut Game) {
        let u = game.u;
        if game.ui.is_key_or_repeat(keys::TAB) && !game.ui.is_alt_down {
            let step = if game.ui.is_shift_down { TABS.len() - 1 } else { 1 };
            self.show_tab(game, (self.tab + step) % TABS.len());
            game.ui.play(Cue::Select);
        }
        for (i, name) in TABS.into_iter().enumerate() {
            let area = Rect::new(u.vw(5.0), u.vh(16.0) + u.vh(7.315) * i as f32, u.vw(14.0), u.vh(6.515));
            let is_selected = i == self.tab;
            let is_hot = game.ui.is_hot(area);
            let hover = game.ui.fade(("tab hover", i), is_hot && !is_selected, 200.0, EASE);
            let on = game.ui.fade(("tab", i), is_selected, 200.0, EASE);
            game.press(("tab", i), area, if is_selected { 1.0 } else { PRESSED });
            let radius = 10.0 * u.px(1.0);
            if on > 0.0 {
                game.canvas.shadow(area, radius, u.vh(1.0), Color::rgb(0x323232).alpha(0.25 * on));
            }
            let paper = Color::rgb(0xF2F2F2).alpha(hover).mix(DARK, on);
            game.canvas.round_rect(area, radius, paper);
            let ink = GRAY.mix(WHITE, on);
            let x = area.x + u.vw(1.2);
            let cy = area.cy();
            let width = game.write(&format!("0{}", i + 1), x, cy + u.vh(0.45), &text(700, u.vh(1.5), ink));
            let weight = if is_selected { 800 } else { 600 };
            game.say(name, x + width + u.vw(0.95), cy, &text(weight, u.vh(2.6), ink));
            game.canvas.restore();
            if is_selected {
                game.ui.is_hot(area);
            } else if game.ui.is_picked(("tab", i), area, Cue::Select) {
                self.show_tab(game, i);
            }
        }
        let look = keycap::Look::gray(u.vh(1.1));
        let top = u.vh(16.0 + 7.315 * TABS.len() as f32 + 1.2);
        keycap::key(game, "TAB", u.vw(5.0 + 1.2), top + look.height() / 2.0, look);
    }

    fn show_tab(&mut self, game: &mut Game, tab: usize) {
        self.tab = tab;
        game.ui.stop_typing();
        game.ui.focus.clear();
    }

    /* ---- Panels ---------------------------------------------------------------------- */

    fn draw_general(&mut self, game: &mut Game, panel: &mut Panel) -> Option<Go> {
        let mut go = None;
        panel.card(game, "my_info", "", 1.0);
        let at = panel.row(game, "name_placeholder");
        let name = game.account.nickname().map(str::to_owned);
        let key = if name.is_some() { "logout" } else { "login" };
        let label = game.lang.get(key).to_owned();
        let kind = if name.is_some() { Kind::Danger } else { Kind::Arrow };
        let is_clicked = button(game, "session", at, &label, kind);
        let x = at.right - button_width(game, &label, kind) - u_gap(game);
        let style = text(700, game.u.vh(2.0), INK).right();
        match &name {
            Some(name) => game.write(name, x, at.cy, &style),
            None => game.say("guest", x, at.cy, &style),
        };
        if is_clicked {
            if name.is_some() {
                game.sign_out();
            } else {
                game.sign_in();
            }
        }

        panel.card(game, "language", "", 2.0);
        let at = panel.row(game, "language_general");
        let names = LANGUAGES.map(|(name, _)| name.to_owned());
        let current = LANGUAGES.iter().position(|(_, language)| *language == game.lang.language).unwrap_or(0);
        if let Some(i) = select(game, "language", at, &names, current) {
            game.use_language(LANGUAGES[i].1);
        }
        let at = panel.row(game, "music_artist");
        let names = texts(game, &["show_original", "show_english"]);
        let current = position(&DETAIL_LANGUAGES, &game.settings.general.detail_lang.as_str());
        if let Some(i) = select(game, "detail language", at, &names, current) {
            game.settings.general.detail_lang = DETAIL_LANGUAGES[i].to_owned();
        }

        panel.card(game, "tutorial", "", 1.0);
        let at = panel.row(game, "tutorial_restart");
        let label = game.lang.get("tutorial_move").to_owned();
        if button(game, "tutorial", at, &label, Kind::Arrow) {
            go = Some(Go::Play(Box::new(Setup::tutorial())));
        }
        go
    }

    fn draw_display(&mut self, game: &mut Game, panel: &mut Panel) -> Option<Go> {
        panel.card(game, "resolution", "", 1.0);
        let at = panel.row(game, "album_art");
        let names = ALBUM_SIZES.map(|size| format!("{size}%"));
        let current = position(&ALBUM_SIZES, &game.settings.display.album_res);
        if let Some(i) = select(game, "album size", at, &names, current) {
            game.settings.display.album_res = ALBUM_SIZES[i];
        }

        panel.card(game, "details", "", 4.0);
        let screen = game.screen();
        let at = panel.row(game, "screen_mode");
        let names = texts(game, &SCREEN_MODES.map(|(name, _)| name));
        let current = position(&SCREEN_MODES.map(|(_, mode)| mode), &screen.mode);
        if let Some(i) = still_select(game, "screen mode", select_rect(game, at), &names, current, true) {
            game.use_screen(Screen { mode: SCREEN_MODES[i].1, ..screen });
        }
        let at = panel.row(game, "resolution");
        let is_window = screen.mode == ScreenMode::Window;
        let cover = game.cover();
        let size = cover.size.filter(|_| !is_window).unwrap_or((game.w as u32, game.h as u32));
        let sizes: Vec<Size> = if is_window { vec![size] } else { cover.sizes };
        let names: Vec<String> = sizes.iter().map(|(width, height)| format!("{width} × {height}")).collect();
        if let Some(i) =
            still_select(game, "screen size", select_rect(game, at), &names, position(&sizes, &size), !is_window)
        {
            game.use_screen(Screen { size: Some(sizes[i]), ..screen });
        }
        panel.switch(game, "vsync", |game| &mut game.device.vsync);
        let at = panel.row(game, "sync");
        let label = format!("{}ms", game.device.display_offset);
        button(game, "sync", at, &label, Kind::Arrow).then(|| Go::Open(Box::new(Sync::new(game, SyncKind::Visual))))
    }

    fn draw_sound(&mut self, game: &mut Game, panel: &mut Panel) -> Option<Go> {
        panel.card(game, "volume", "sound_volume_tip", 4.0);
        let fields: [(&str, fn(&mut Game) -> &mut f64); 4] = [
            ("volume_all", |game| &mut game.settings.sound.volume.master),
            ("volume_song", |game| &mut game.settings.sound.volume.music),
            ("volume_hitsound", |game| &mut game.settings.sound.volume.hit_sound),
            ("volume_effect", |game| &mut game.settings.sound.volume.effect),
        ];
        for (name, field) in fields {
            let at = panel.row(game, name);
            let value = (*field(game) * 100.0).round() as f32;
            if let Some(value) = range(game, name, at, value, PERCENT) {
                *field(game) = f64::from(value) / 100.0;
                game.apply_volume();
            }
        }

        panel.card(game, "customize", "", 1.0);
        let at = panel.row(game, "hitsound");
        if icon_button(game, "hit sound preview", at, "play-solid", true) {
            self.preview = Some((game.now, 0));
        }
        let at = At { right: at.right - game.u.vh(4.8) - u_gap(game), cy: at.cy };
        let names = texts(game, &HIT_SOUND_NAMES);
        let current = position(&HIT_SOUNDS, &game.settings.sound.hit_sound.as_str());
        if let Some(i) = quiet_select(game, "hit sound", at, &names, current) {
            game.settings.sound.hit_sound = HIT_SOUNDS[i].to_owned();
            self.preview = Some((game.now, 0));
        }

        panel.card(game, "details", "", 2.0);
        let at = panel.row(game, "resolution");
        let current = position(&BIT_RATES, &game.settings.sound.res.as_str());
        if let Some(i) = select(game, "bit rate", at, &BIT_RATES.map(str::to_owned), current) {
            game.settings.sound.res = BIT_RATES[i].to_owned();
        }
        let at = panel.row(game, "offset");
        let label = format!("{}ms", game.device.sound_offset);
        let is_clicked = button(game, "offset", at, &label, Kind::Arrow);
        self.draw_output(game, panel);
        is_clicked.then(|| Go::Open(Box::new(Sync::new(game, SyncKind::Offset))))
    }

    /// The way to the speakers, and how long it takes.
    fn draw_output(&mut self, game: &mut Game, panel: &mut Panel) {
        let output = game.device.sound_output.clone();
        let count = if self.drivers.is_empty() { SOUND_MODES.len() - 1 } else { SOUND_MODES.len() };
        let modes = &SOUND_MODES[..count];
        let current = modes.iter().position(|(_, _, mode)| *mode == output.mode).unwrap_or(0);
        let (_, hint, mode) = modes[current];
        let is_asio = mode == Mode::Asio;
        panel.card(game, "sound_output", "", if is_asio { 4.0 } else { 2.0 });
        let at = panel.row_with_hint(game, "sound_mode", hint);
        let names: Vec<String> = modes.iter().map(|(name, _, _)| (*name).to_owned()).collect();
        let area = wide_select_rect(game, at, &names);
        if let Some(i) = still_select(game, "sound mode", area, &names, current, true) {
            game.use_output(Output { mode: modes[i].2, ..output.clone() });
        }
        if is_asio {
            // Steinberg asks for its logo wherever ASIO is turned on
            let logo = game.art.image("brand/asio-compatible");
            let width = area.h * logo.ratio();
            game.canvas.image(&logo, Rect::new(area.x - u_gap(game) - width, area.y, width, area.h));
            let at = panel.row(game, "sound_driver");
            let current = self.drivers.iter().position(|name| Some(name) == output.driver.as_ref()).unwrap_or(0);
            if let Some(i) = still_select(game, "sound driver", select_rect(game, at), &self.drivers, current, true) {
                game.use_output(Output { mode, driver: Some(self.drivers[i].clone()) });
            }
            let at = panel.row(game, "sound_panel");
            let label = game.lang.get("sound_panel_open").to_owned();
            if button(game, "sound panel", at, &label, Kind::Arrow) {
                game.audio.open_driver_panel();
            }
        }
        let state = game.audio.state();
        let at = match state {
            State::Silent => panel.row_with_hint(game, "sound_latency", "sound_silent"),
            State::On(used) if used != mode => panel.row_with_hint(game, "sound_latency", "sound_refused"),
            _ => panel.row(game, "sound_latency"),
        };
        let latency = match state {
            State::On(_) => format!("{:.1}ms", game.audio.latency_ms()),
            _ => "-".to_owned(),
        };
        game.write(&latency, at.right, at.cy, &text(700, game.u.vh(2.0), INK).right().tabular());
    }

    fn draw_input(&mut self, game: &mut Game, panel: &mut Panel) {
        panel.card(game, "mouse", "", 3.0);
        let at = panel.row_with_hint(game, "sensitivity", "sensitivity_warning");
        let value = game.device.sens as f32;
        if let Some(value) = range(game, "sensitivity", at, value, SENSITIVITY) {
            game.device.sens = f64::from((value * 100.0).round()) / 100.0;
        }
        panel.switch(game, "raw_input", |game| &mut game.device.raw_input);
        let at = panel.row(game, "wheel");
        let names = texts(game, &["wheel_forward", "wheel_reverse"]);
        let current = usize::from(game.settings.input.wheel_reverse != 0);
        if let Some(i) = select(game, "wheel", at, &names, current) {
            game.settings.input.wheel_reverse = i as i64;
        }

        panel.card(game, "keyboard", "", 2.0);
        let at = panel.row(game, "input_key");
        let names = texts(game, &["all_key", "alphabet_key", "zx_key"]);
        let current = game.settings.input.keys.clamp(0, 2) as usize;
        if let Some(i) = select(game, "keys", at, &names, current) {
            game.settings.input.keys = i as i64;
        }
        panel.switch(game, "click_with_mouse", |game| &mut game.settings.input.mouse);
    }

    fn draw_ingame(&mut self, game: &mut Game, panel: &mut Panel) {
        panel.card(game, "visual", "", 3.0);
        let at = panel.row(game, "skin");
        let mut skins = game.account.user.as_ref().map(|user| user.skins.clone()).unwrap_or_default();
        if skins.is_empty() {
            skins.push("Default".into());
        }
        let current = position(&skins, &game.settings.game.skin);
        if let Some(i) = select(game, "skin", at, &skins, current) {
            game.settings.game.skin = skins[i].clone();
        }
        let at = panel.row_with_hint(game, "cursor_size", "cursor_size_warning");
        let value = game.settings.game.size as f32;
        if let Some(value) = range(game, "cursor size", at, value, CURSOR_SIZE) {
            game.settings.game.size = f64::from((value * 10.0).round()) / 10.0;
        }
        panel.switch(game, "apply_to_judge", |game| &mut game.settings.game.judge_skin);

        panel.card(game, "hide_judge", "", 10.54 / ROW_VH);
        game.ui.focus.next_row();
        let mut x = panel.left + game.u.vw(2.2);
        let cy = panel.row_y + game.u.vh(10.54) / 2.0;
        let line = game.u.px(1.0).max(1.0);
        game.canvas.rect(Rect::new(x, panel.row_y, panel.right - x - game.u.vw(2.2), line), LINE);
        for (i, (name, dot)) in JUDGES.into_iter().enumerate() {
            let hidden = &mut game.settings.game.apply_judge;
            let field = [&mut hidden.perfect, &mut hidden.great, &mut hidden.good, &mut hidden.bad, &mut hidden.miss];
            let is_on = *field[i];
            let (width, is_flipped) = chip(game, name, x, cy, name, dot, is_on);
            if is_flipped {
                let hidden = &mut game.settings.game.apply_judge;
                let field =
                    [&mut hidden.perfect, &mut hidden.great, &mut hidden.good, &mut hidden.bad, &mut hidden.miss];
                *field.into_iter().nth(i).unwrap() = !is_on;
            }
            x += width + game.u.vw(0.6);
        }

        panel.card(game, "ingame_info", "", 3.0);
        panel.switch(game, "frame_counter", |game| &mut game.settings.game.counter);
        panel.switch(game, "combo_alert", |game| &mut game.settings.game.combo_alert);
        let at = panel.row(game, "alert_interval");
        let names = COMBO_COUNTS.map(|count| format!("{count}x"));
        let current = position(&COMBO_COUNTS, &game.settings.game.combo_count);
        if let Some(i) = select(game, "combo count", at, &names, current) {
            game.settings.game.combo_count = COMBO_COUNTS[i];
        }
    }

    fn draw_editor(&mut self, game: &mut Game, panel: &mut Panel) {
        panel.card(game, "personalize", "", 3.0);
        panel.switch(game, "ignore_cursor_at_editor", |game| &mut game.settings.editor.deny_cursor);
        panel.switch(game, "ignore_at_editor", |game| &mut game.settings.editor.deny_skin);
        panel.switch(game, "ignore_sync_at_editor", |game| &mut game.settings.editor.deny_sync);
    }

    fn play_preview(&mut self, game: &mut Game) {
        let Some((since, played)) = &mut self.preview else { return };
        let name = game.settings.sound.hit_sound.as_str();
        if *played == 0 {
            let hit = game.sounds.hit(name).clone();
            game.audio.strike(&hit, Group::Hit, 1.0);
            *played = 1;
        } else if game.now - *since >= HOLD_TICKS_MS[*played - 1] {
            let tick = game.sounds.hold_tick(name).clone();
            game.audio.strike(&tick, Group::Hit, 1.0);
            *played += 1;
            if *played > HOLD_TICKS_MS.len() {
                self.preview = None;
            }
        }
    }
}

/// Space between the controls of a row.
fn u_gap(game: &Game) -> f32 {
    game.u.vw(1.2)
}

impl View for Options {
    fn close(&mut self, game: &mut Game) {
        game.save();
    }

    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, Some("backgrounds/decorations-option"));
        page::title(game, "settings");
        self.draw_tabs(game);
        self.play_preview(game);
        game.ui.focus.use_rows();

        let u = game.u;
        let tab = self.tab;
        let area = Rect::new(u.vw(22.0), u.vh(16.0), u.vw(78.0), u.vh(84.0));
        let height = self.heights[tab];
        let top = self.scrolls[tab].begin(&mut game.canvas, &mut game.ui, area, height);
        let left = u.vw(24.0);
        let width = u.vw(71.0).min(960.0 * u.px(1.0).max(1.0));
        let mut panel = Panel { left, right: left + width, y: top + u.vh(7.92), row_y: 0.0 };
        game.say(TABS[tab], left, top + u.vh(3.36), &text(800, u.vh(3.6), page::INK));
        let go = match tab {
            0 => self.draw_general(game, &mut panel),
            1 => self.draw_display(game, &mut panel),
            2 => self.draw_sound(game, &mut panel),
            3 => {
                self.draw_input(game, &mut panel);
                None
            }
            4 => {
                self.draw_ingame(game, &mut panel);
                None
            }
            _ => {
                self.draw_editor(game, &mut panel);
                None
            }
        };
        self.heights[tab] = panel.y - top + u.vh(4.0);
        let look = Look { width: LOOK.width * u.px(1.0).max(1.0), ..LOOK };
        self.scrolls[tab].end(&mut game.canvas, &mut game.ui, ("options", tab), area, height, u.px(1.0), look);
        if page::close(game, false) { Some(Go::Back) } else { go }
    }
}
