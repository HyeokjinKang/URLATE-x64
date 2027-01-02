//! The menu and the pages that open over it.

mod about;
mod credits;
mod menu;
mod morph;
mod options;
mod page;
mod profile;
mod ranking;
mod select;
mod sync;

use super::editor::EditorScreen;
use super::intro::draw_logo;
use super::play::{PlayScreen, Setup};
use crate::app::{Game, Screen};
use crate::gfx::BLACK;
use crate::platform::window::Stamped;
use crate::sounds::Cue;
use crate::ui::ease::EASE_IN_OUT;
use menu::{APPEAR_DELAY_MS, Menu};
use morph::{Morph, Places};

const FADE_MS: f64 = 300.0;
const EDITOR_FADE_MS: f32 = 300.0;
/// Corners of the play card
const CARD_RADIUS_VH: f32 = 2.0;

pub enum Go {
    Back,
    Open(Box<dyn View>),
    Play(Box<Setup>),
    Edit,
}

pub trait View {
    /// Input as soon as it arrives, for what cannot wait for the next frame.
    fn on_input(&mut self, _game: &mut Game, _input: &Stamped) {}

    fn open(&mut self, _game: &mut Game) {}

    fn frame(&mut self, game: &mut Game) -> Option<Go>;

    fn close(&mut self, _game: &mut Game) {}

    /// Whether it grows out of the play card of the menu instead of fading in.
    fn is_card(&self) -> bool {
        false
    }

    /// How far it has grown, while it does.
    fn set_morph(&mut self, _morph: Option<Morph>) {}
}

struct Layer {
    view: Box<dyn View>,
    opened_ms: f64,
    closed_ms: Option<f64>,
    is_card: bool,
}

impl Layer {
    /// How long it takes to open and to close.
    fn times(&self) -> [f64; 2] {
        if self.is_card { [morph::OPEN_MS, morph::CLOSE_MS] } else { [FADE_MS; 2] }
    }

    fn morph(&self, now: f64, places: Places) -> Option<Morph> {
        if !self.is_card || self.is_solid(now) {
            return None;
        }
        Some(match self.closed_ms {
            Some(at) => Morph::close(places, now - at),
            None => Morph::open(places, now - self.opened_ms),
        })
    }

    fn opacity(&self, now: f64) -> f32 {
        let closing = self.closed_ms.map_or(0.0, |at| EASE_IN_OUT.since(now, at, FADE_MS));
        EASE_IN_OUT.since(now, self.opened_ms, FADE_MS) * (1.0 - closing)
    }

    fn is_gone(&self, now: f64) -> bool {
        self.closed_ms.is_some_and(|at| now - at >= self.times()[1])
    }

    /// Whether nothing below can be seen.
    fn is_solid(&self, now: f64) -> bool {
        self.closed_ms.is_none() && now - self.opened_ms >= self.times()[0]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// From the loading screen
    Start,
    Menu,
    /// Back to the songs after a play
    Select,
}

pub struct HomeScreen {
    menu: Menu,
    layers: Vec<Layer>,
    since: f64,
}

impl HomeScreen {
    pub fn new(game: &mut Game, entry: Entry) -> Self {
        let mut home = Self { menu: Menu::new(game, entry), layers: Vec::new(), since: game.now };
        if entry == Entry::Select {
            home.push(game, Box::new(select::Select::new(game)));
            for layer in &mut home.layers {
                layer.opened_ms = f64::MIN;
            }
        }
        home
    }

    fn push(&mut self, game: &mut Game, mut view: Box<dyn View>) {
        view.open(game);
        let is_card = view.is_card() && !game.is_still;
        self.layers.push(Layer { view, opened_ms: game.now, closed_ms: None, is_card });
    }
}

impl Screen for HomeScreen {
    fn on_input(&mut self, game: &mut Game, input: &Stamped) {
        if game.dialog.is_open() || game.popup.is_open() {
            return;
        }
        if let Some(layer) = self.layers.iter_mut().rfind(|layer| layer.closed_ms.is_none()) {
            layer.view.on_input(game, input);
        }
    }

    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>> {
        let now = game.now;
        game.volume.has_sound = true;
        if game.ui.is_shift_down && game.ui.wheel != 0.0 && !game.dialog.is_open() {
            let is_up = (game.ui.wheel > 0.0) != (game.settings.input.wheel_reverse != 0);
            game.ui.wheel = 0.0;
            game.step_volume(is_up);
            game.ui.play(Cue::Move);
        }
        let is_opening = self.menu.entry() == Entry::Start && now - self.since < APPEAR_DELAY_MS;
        if !is_opening {
            game.require_update();
        }
        self.layers.retain(|layer| !layer.is_gone(now));
        let top = self.layers.iter().rposition(|layer| layer.closed_ms.is_none());
        let bottom = self.layers.iter().rposition(|layer| layer.is_solid(now));
        let mut go = None;
        if bottom.is_none() {
            game.ui.cover(top.is_some() || is_opening);
            go = self.menu.frame(game);
        }
        let is_morphing = self.layers.iter().any(|layer| layer.is_card && !layer.is_solid(now));
        let places = if is_morphing { self.menu.places(game) } else { Places::default() };
        for (i, layer) in self.layers.iter_mut().enumerate().skip(bottom.unwrap_or(0)) {
            game.ui.cover(top != Some(i));
            game.canvas.save();
            let morph = layer.morph(now, places);
            layer.view.set_morph(morph);
            if let Some(morph) = morph {
                game.canvas.fade(morph.opacity);
                let radius = game.u.vh(CARD_RADIUS_VH);
                let full = page::full(game);
                morph.cut(&mut game.canvas, full, radius);
            } else {
                game.canvas.fade(layer.opacity(now));
            }
            let next = layer.view.frame(game);
            game.canvas.restore();
            if top == Some(i) {
                go = next;
            }
        }
        game.ui.cover(false);

        let veil = 1.0 - EASE_IN_OUT.since(now, self.since, FADE_MS);
        if veil > 0.0 {
            game.canvas.save();
            game.canvas.fade(veil);
            match self.menu.entry() {
                Entry::Start => draw_logo(game),
                Entry::Menu | Entry::Select => game.canvas.rect(page::full(game), BLACK),
            }
            game.canvas.restore();
        }
        match go? {
            Go::Back => {
                let layer = &mut self.layers[top?];
                layer.view.close(game);
                layer.closed_ms = Some(now);
                game.ui.stop_typing();
                None
            }
            Go::Open(view) => {
                self.push(game, view);
                None
            }
            Go::Play(setup) => {
                game.music.stop(&game.audio, 0.0);
                Some(Box::new(PlayScreen::new(game, *setup)))
            }
            Go::Edit => {
                game.music.stop(&game.audio, EDITOR_FADE_MS);
                Some(Box::new(EditorScreen::new(game)))
            }
        }
    }
}
