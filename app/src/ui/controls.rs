//! Controls of the settings pages.

use super::ease::{EASE, SWIFT};
use super::focus::Act;
use super::pointer::{PRESSED, Typing};
use super::text;
use super::widgets::slider;
use crate::app::Game;
use crate::gfx::{Color, Rect, WHITE};
use crate::sounds::Cue;
use std::hash::Hash;

pub const INK: Color = Color::rgb(0x404040);
pub const DARK: Color = Color::rgb(0x373737);
const PAPER: Color = Color::rgb(0xF2F2F2);
const PAPER_HOVER: Color = Color::rgb(0xEBEBEB);
const LINE: Color = Color::rgb(0xE4E4E4);
const DANGER: Color = Color::rgb(0xE56464);
const DANGER_HOVER: Color = Color::rgb(0xD65151);

const HEIGHT_VH: f32 = 4.8;
const WIDTH_VW: f32 = 12.0;
/// Width of a select box that is not for its text
const SELECT_SPACE_VW: f32 = 4.1;
/// Between a control and the outline that shows that the keys are on it
const RING_GAP: f32 = 4.0;
/// The same for switches
const SWITCH_GAP: f32 = 2.0;
/// Opacity of a control that is off
const OFF_ALPHA: f32 = 0.4;

/// Controls are laid out from the right edge of their row.
#[derive(Debug, Clone, Copy)]
pub struct At {
    pub right: f32,
    pub cy: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// With an arrow, for buttons that open a page
    Arrow,
    Danger,
}

fn box_at(game: &Game, at: At, width: f32) -> Rect {
    let height = game.u.vh(HEIGHT_VH);
    Rect::new(at.right - width, at.cy - height / 2.0, width, height)
}

pub fn select_rect(game: &Game, at: At) -> Rect {
    box_at(game, at, game.u.vw(WIDTH_VW))
}

/// Place of a select box that is wide enough for all of its options.
pub fn wide_select_rect(game: &mut Game, at: At, options: &[String]) -> Rect {
    let style = text(600, game.u.vh(1.8), INK);
    let longest = options.iter().map(|option| game.fonts.measure(option, &style)).fold(0.0, f32::max);
    let width = (longest + game.u.vw(SELECT_SPACE_VW)).ceil();
    box_at(game, at, width.max(game.u.vw(WIDTH_VW)))
}

pub fn select(game: &mut Game, key: impl Hash + Copy, at: At, options: &[String], selected: usize) -> Option<usize> {
    let picked = quiet_select(game, key, at, options, selected);
    if picked.is_some() {
        game.ui.play(Cue::Move);
    }
    picked
}

/// Select box for what is heard once it is chosen.
pub fn quiet_select(
    game: &mut Game,
    key: impl Hash + Copy,
    at: At,
    options: &[String],
    selected: usize,
) -> Option<usize> {
    let rect = select_rect(game, at);
    let step = select_box(game, key, rect, options, selected, true);
    let turned = game.take_turn(rect);
    let picked = if turned == 0.0 && step == 0 {
        game.popup.take(key)?
    } else if turned > 0.0 || step < 0 {
        selected.saturating_sub(1)
    } else {
        (selected + 1).min(options.len().saturating_sub(1))
    };
    (picked != selected).then_some(picked)
}

/// Select box that leaves the wheel alone, for what is not to change with every notch. It can be off.
pub fn still_select(
    game: &mut Game,
    key: impl Hash + Copy,
    rect: Rect,
    options: &[String],
    selected: usize,
    is_on: bool,
) -> Option<usize> {
    let on = game.ui.fade(("select on", super::pointer::id(key)), is_on, 200.0, EASE);
    game.canvas.save();
    game.canvas.fade(OFF_ALPHA + (1.0 - OFF_ALPHA) * on);
    if select_box(game, key, rect, options, selected, is_on) != 0 {
        game.popup.open(game.now, key, rect, options.to_vec(), selected);
    }
    game.canvas.restore();
    let picked = game.popup.take(key).filter(|picked| is_on && *picked != selected);
    if picked.is_some() {
        game.ui.play(Cue::Move);
    }
    picked
}

/// Returns the step that the keys ask for.
fn select_box(
    game: &mut Game,
    key: impl Hash + Copy,
    rect: Rect,
    options: &[String],
    selected: usize,
    is_on: bool,
) -> i8 {
    let is_hot = is_on && game.ui.is_hot(rect);
    let hover = game.ui.fade(("select", super::pointer::id(key)), is_hot, 200.0, EASE);
    let radius = 10.0 * game.u.px(1.0);
    game.canvas.round_rect(rect, radius, PAPER.mix(PAPER_HOVER, hover));
    game.canvas.border(rect, radius, game.u.px(1.0), LINE);
    let icon_size = game.u.vh(2.2);
    let icon = game.art.icon("nav-arrow-down", icon_size);
    let area = Rect::new(rect.right() - game.u.vw(0.8) - icon_size, rect.cy() - icon_size / 2.0, icon_size, icon_size);
    game.canvas.image_with(&icon, area, [0.0, 0.0, 1.0, 1.0], 0.0, INK);
    let style = text(600, game.u.vh(1.8), INK);
    let current = options.get(selected).map_or("", String::as_str);
    let shown = game.fonts.ellipsize(current, &style, rect.w - game.u.vw(SELECT_SPACE_VW));
    game.fonts.draw(&mut game.canvas, &shown, rect.x + game.u.vw(1.1), rect.cy(), &style);

    let id = ("select", super::pointer::id(key));
    game.focus_ring(id, rect, radius, RING_GAP, DARK);
    let act = if is_on { game.ui.control(id, rect, true) } else { Act::None };
    if is_on && game.ui.is_clicked(rect) || act == Act::Press {
        game.popup.open(game.now, key, rect, options.to_vec(), selected);
    }
    if let Act::Step(step) = act { step } else { 0 }
}

pub fn button_width(game: &mut Game, label: &str, kind: Kind) -> f32 {
    let style = text(600, game.u.vh(1.8), WHITE);
    let width = game.fonts.measure(label, &style) + game.u.vw(2.2);
    if kind == Kind::Danger { width } else { width.max(game.u.vw(WIDTH_VW)) }
}

pub fn button(game: &mut Game, key: impl Hash, at: At, label: &str, kind: Kind) -> bool {
    let width = button_width(game, label, kind);
    let rect = box_at(game, at, width);
    let key = ("button", super::pointer::id(key));
    game.ui.touch(key, rect);
    let is_entered = game.ui.control(key, rect, false) == Act::Press;
    let is_clicked = button_in(game, key, rect, label, kind) || is_entered;
    game.focus_ring(key, rect, 10.0 * game.u.px(1.0), RING_GAP, DARK);
    if is_clicked {
        game.ui.play(Cue::Select);
    }
    is_clicked
}

/// Button without a sound.
pub fn button_in(game: &mut Game, key: impl Hash, rect: Rect, label: &str, kind: Kind) -> bool {
    let key = ("button", super::pointer::id(key));
    let is_hot = game.ui.is_hot(rect);
    let hover = game.ui.fade(key, is_hot, 200.0, EASE);
    game.press(key, rect, PRESSED);
    let px = game.u.px(1.0);
    let paper = match kind {
        Kind::Danger => DANGER.mix(DANGER_HOVER, hover),
        _ => DARK.mix(Color::rgb(0x222222), hover),
    };
    let radius = 10.0 * px;
    game.canvas.shadow(rect, radius, game.u.vh(1.0), Color::rgb(0x323232).alpha(0.25));
    game.canvas.round_rect(rect, radius, paper);
    let style = text(600, game.u.vh(1.8), WHITE);
    if kind == Kind::Danger {
        game.fonts.draw(&mut game.canvas, label, rect.cx(), rect.cy(), &style.center());
    } else {
        game.fonts.draw(&mut game.canvas, label, rect.x + game.u.vw(1.1), rect.cy(), &style);
    }
    if kind == Kind::Arrow {
        let half = game.u.vh(0.5);
        let tip = (rect.right() - game.u.vw(1.1), rect.cy());
        for side in [-1.0, 1.0] {
            game.canvas.line((tip.0 - half, tip.1 + half * side), tip, 2.0 * px, true, WHITE);
        }
    }
    game.canvas.restore();
    game.ui.is_clicked(rect)
}

/// Square button with an icon. What it does is heard, if anything.
pub fn icon_button(game: &mut Game, key: impl Hash, at: At, icon: &'static str, is_dark: bool) -> bool {
    let size = game.u.vh(HEIGHT_VH);
    let rect = Rect::new(at.right - size, at.cy - size / 2.0, size, size);
    let is_hot = game.ui.is_hot(rect);
    let key = ("icon button", super::pointer::id(key));
    let hover = game.ui.fade(key, is_hot, 200.0, EASE);
    if is_dark {
        game.ui.touch(key, rect);
    }
    game.press(key, rect, PRESSED);
    let radius = 10.0 * game.u.px(1.0);
    let (paper, ink) = if is_dark {
        (DARK.mix(Color::rgb(0x222222), hover), WHITE)
    } else {
        (PAPER.mix(Color::rgb(0xE6E6E6), hover), INK)
    };
    game.canvas.round_rect(rect, radius, paper);
    if !is_dark {
        game.canvas.border(rect, radius, game.u.px(1.0), LINE);
    }
    let height = game.u.vh(if is_dark { 1.8 } else { 2.4 });
    let icon = game.art.icon(icon, height);
    let area = Rect::centered(rect.cx(), rect.cy(), height * icon.ratio(), height);
    game.canvas.image_with(&icon, area, [0.0, 0.0, 1.0, 1.0], 0.0, ink);
    game.canvas.restore();
    game.focus_ring(key, rect, radius, RING_GAP, DARK);
    let is_entered = game.ui.control(key, rect, false) == Act::Press;
    game.ui.is_clicked(rect) || is_entered
}

/// Returns whether it was flipped.
pub fn toggle(game: &mut Game, key: impl Hash, at: At, is_on: bool) -> bool {
    let (width, height) = (game.u.vh(5.4), game.u.vh(3.0));
    let rect = Rect::new(at.right - width, at.cy - height / 2.0, width, height);
    let key = ("toggle", super::pointer::id(key));
    let on = game.ui.fade(key, is_on, 250.0, SWIFT);
    game.canvas.round_rect(rect, height / 2.0, Color::rgb(0xDCDCDC).mix(DARK, on));
    let radius = game.u.vh(1.15);
    let x = rect.x + game.u.vh(0.35) + radius + (width - game.u.vh(3.0)) * on;
    let knob = Rect::centered(x, rect.cy() + game.u.px(1.0), radius * 2.0, radius * 2.0);
    game.canvas.shadow(knob, radius, 3.0 * game.u.px(1.0), Color::rgb(0).alpha(0.25));
    game.canvas.circle(x, rect.cy(), radius, WHITE);
    is_flipped(game, key, rect, height / 2.0, is_on)
}

fn is_flipped(game: &mut Game, key: impl Hash + Copy, rect: Rect, radius: f32, is_on: bool) -> bool {
    game.focus_ring(key, rect, radius, SWITCH_GAP, DARK);
    let is_entered = game.ui.control(key, rect, false) == Act::Press;
    let is_flipped = game.ui.is_clicked(rect) || is_entered;
    if is_flipped {
        game.ui.play(Cue::switch(!is_on));
    }
    is_flipped
}

#[derive(Debug, Clone, Copy)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    /// Step of the wheel
    pub notch: f32,
    pub unit: &'static str,
}

/// Slider with a box that also takes a typed number.
pub fn range(game: &mut Game, key: impl Hash + Copy, at: At, value: f32, range: Range) -> Option<f32> {
    let key = super::pointer::id(key);
    let snap = |value: f32| ((value / range.step).round() * range.step).clamp(range.min, range.max);
    let tidy = |value: f32| (value * 1000.0).round() / 1000.0;
    let width = game.u.vw(5.2);
    let height = game.u.vh(3.6);
    let field = Rect::new(at.right - width, at.cy - height / 2.0, width, height);
    let radius = 6.0 * game.u.px(1.0);

    let typing = game.ui.type_number(("number", key), field, tidy(value));
    let is_open = matches!(typing, Typing::Open(_));
    let is_hot = game.ui.is_over(field);
    let paper = if is_open {
        WHITE
    } else if is_hot {
        PAPER_HOVER
    } else {
        PAPER
    };
    game.canvas.round_rect(field, radius, paper);
    let mut changed = None;
    let shown = match typing {
        Typing::Idle => format!("{}{}", tidy(value), range.unit),
        Typing::Open(typed) => {
            game.canvas.border(field, radius, game.u.px(1.0), DARK);
            typed
        }
        Typing::Done(typed) => {
            changed = Some(snap(typed));
            format!("{}{}", tidy(snap(typed)), range.unit)
        }
    };
    let style = text(600, game.u.vh(1.8), INK).center().tabular();
    let drawn = game.fonts.draw(&mut game.canvas, &shown, field.cx(), field.cy(), &style);
    if is_open && (game.now / 500.0) as u64 % 2 == 0 {
        let x = field.cx() + drawn / 2.0 + game.u.px(2.0);
        game.canvas.rect(Rect::new(x, field.cy() - game.u.vh(1.0), game.u.px(1.5), game.u.vh(2.0)), DARK);
    }

    let length = game.u.vw(18.0);
    let thumb = game.u.vh(2.2);
    let track = Rect::new(field.x - game.u.vw(1.2) - length, at.cy - thumb / 2.0, length, thumb);
    let share = (value - range.min) / (range.max - range.min);
    if let Some(share) = slider(&mut game.canvas, &mut game.ui, ("range", key), track, share) {
        changed = Some(snap(range.min + (range.max - range.min) * share));
    }
    let hit = Rect::new(track.x, at.cy - game.u.vh(2.4), at.right - track.x, game.u.vh(4.8));
    let turned = game.take_turn(hit);
    if turned != 0.0 {
        changed = Some(snap(value + turned.signum() * range.notch));
    }
    if let Act::Step(step) = game.ui.control(("range", key), track, true) {
        changed = Some(snap(value + f32::from(step) * range.notch));
    }
    let changed = changed.map(tidy).filter(|changed| *changed != value);
    if changed.is_some() {
        game.ui.play(Cue::Move);
    }
    changed
}

/// Label that is struck through when it is on. Returns its width and whether it was flipped.
pub fn chip(game: &mut Game, key: impl Hash, x: f32, cy: f32, label: &str, dot: Color, is_on: bool) -> (f32, bool) {
    let px = game.u.px(1.0);
    let style = text(700, game.u.vh(1.7), INK);
    let label_width = game.fonts.measure(label, &style);
    let dot_size = game.u.vh(1.0);
    let width = game.u.vw(2.5) + dot_size + label_width;
    let height = game.u.vh(4.2);
    let rect = Rect::new(x, cy - height / 2.0, width, height);
    let key = ("chip", super::pointer::id(key));
    let on = game.ui.fade(key, is_on, 200.0, EASE);
    game.canvas.round_rect(rect, 10.0 * px, PAPER.mix(DARK, on));
    game.canvas.border(rect, 10.0 * px, px, LINE.mix(DARK, on));
    game.canvas.circle(x + game.u.vw(1.0) + dot_size / 2.0, cy, dot_size / 2.0, dot);
    let left = x + game.u.vw(1.5) + dot_size;
    game.fonts.draw(&mut game.canvas, label, left, cy, &style.color(INK.mix(WHITE, on)));
    if is_on {
        game.canvas.rect(Rect::new(left, cy - px, label_width, 1.5 * px), WHITE);
    }
    (width, is_flipped(game, key, rect, 10.0 * px, is_on))
}
