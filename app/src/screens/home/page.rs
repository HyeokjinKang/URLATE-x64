//! What the pages over the menu have in common.

use crate::app::Game;
use crate::gfx::{Align, BLACK, Color, Rect, Style, WHITE};
use crate::keys;
use crate::ui::ease::EASE;
use crate::ui::keycap::{self, key, key_width};
use crate::ui::pointer::PRESSED;
use crate::ui::scroll::{Look, Scroll};
use crate::ui::text;
use std::f32::consts::FRAC_PI_2;

pub const LINK: Color = Color::rgb(0x2196F3);
pub const INK: Color = Color::rgb(0x333333);
/// Between something and the outline that shows that the keys are on it, in CSS px
pub const FOCUS_GAP: f32 = 4.0;
/// Letters of the keys below the buttons at the top
const KEY_VH: f32 = 1.1;

pub const DARK_SCROLL: Look =
    Look { track: Color::rgb(0x8F8F8F), thumb: Color::rgb(0xDDDDDD), thumb_hover: WHITE, width: 3.0 };
pub const LIGHT_SCROLL: Look =
    Look { track: Color::rgb(0xDDDDDD), thumb: Color::rgb(0x8F8F8F), thumb_hover: Color::rgb(0x666666), width: 3.0 };

pub fn full(game: &Game) -> Rect {
    Rect::new(0.0, 0.0, game.w, game.h)
}

/// White page, with drawings in the background.
pub fn paper(game: &mut Game, drawings: Option<&str>) {
    let full = full(game);
    game.canvas.rect(full, WHITE);
    if let Some(name) = drawings {
        let image = game.art.image(name);
        game.canvas.image_cover(&image, full, 0.0, WHITE);
    }
}

pub fn title(game: &mut Game, key: &str) {
    title_at(game, key, 0.0);
}

/// Title that scrolls with the page.
pub fn title_at(game: &mut Game, key: &str, top: f32) {
    let style = text(800, game.u.vh(5.0), INK);
    game.say(key, game.u.vw(5.0), top + game.u.vh(8.0), &style);
}

/// Place of a button at the top with its key below, from its right edge.
pub fn shortcut_rect(game: &Game, right: f32) -> Rect {
    let u = game.u;
    let size = (u.vh(4.0), u.vh(3.0 + 0.8) + keycap::Look::gray(u.vh(KEY_VH)).height());
    Rect::new(right - size.0, u.vh(6.0), size.0, size.1)
}

/// Right edge of the buttons at the top.
pub fn shortcut_edge(game: &Game) -> f32 {
    game.w - game.u.vw(5.0) + game.u.vh(0.5)
}

/// Button with its key below. `draw` gets the place of its icon and how far the pointer is on it.
pub fn shortcut(
    game: &mut Game,
    id: &str,
    name: &str,
    area: Rect,
    is_dark: bool,
    draw: impl FnOnce(&mut Game, Rect, f32),
) -> bool {
    let u = game.u;
    let is_hot = game.ui.is_hot(area);
    let hover = game.ui.fade(("shortcut", id), is_hot, 300.0, EASE);
    game.press(("shortcut", id), area, PRESSED);
    draw(game, Rect::new(area.cx() - u.vh(1.5), area.y, u.vh(3.0), u.vh(3.0)), hover);
    let size = u.vh(KEY_VH);
    let look = if is_dark { keycap::Look::light(size) } else { keycap::Look::gray(size) };
    let width = key_width(game, name, look);
    key(game, name, area.cx() - width / 2.0, area.bottom() - look.height() / 2.0, look);
    game.canvas.restore();
    game.ui.is_clicked(area)
}

/// Gear that turns with the pointer on it.
pub fn gear(game: &mut Game, area: Rect, hover: f32, ink: Color) {
    game.canvas.save();
    game.canvas.translate(area.cx(), area.cy());
    game.canvas.rotate(FRAC_PI_2 * hover);
    game.icon("settings", 0.0, 0.0, area.h, ink);
    game.canvas.restore();
}

/// Close button of a page. Returns whether the page is to be closed.
pub fn close(game: &mut Game, is_dark: bool) -> bool {
    let area = shortcut_rect(game, shortcut_edge(game));
    close_at(game, "close", area, is_dark) || game.ui.is_key(keys::ESCAPE)
}

/// Cross with its key below. Returns whether it was clicked.
pub fn close_at(game: &mut Game, id: &str, area: Rect, is_dark: bool) -> bool {
    let ink = if is_dark { WHITE } else { BLACK };
    shortcut(game, id, "ESC", area, is_dark, |game, icon, _| {
        game.icon("xmark-circle-000000", icon.cx(), icon.cy(), icon.h, ink);
    })
}

/// Scroll the whole page. The offset is subtracted from the positions of its content.
pub fn scroll(game: &mut Game, scroll: &mut Scroll, key: &str, height: f32) -> f32 {
    let full = full(game);
    let top = scroll.begin(&mut game.canvas, &mut game.ui, full, height);
    let look = Look { width: LIGHT_SCROLL.width * game.u.px(1.0).max(1.0), ..LIGHT_SCROLL };
    scroll.end(&mut game.canvas, &mut game.ui, key, full, height, game.u.px(1.0), look);
    top
}

/// Text that opens an address when it is clicked. Returns its width.
pub fn link(game: &mut Game, label: &str, x: f32, y: f32, style: &Style, url: &str) -> f32 {
    let width = game.fonts.measure(label, style);
    let left = match style.align {
        Align::Left => x,
        Align::Center => x - width / 2.0,
        Align::Right => x - width,
    };
    let rect = Rect::new(left, y - style.size * 0.7, width, style.size * 1.4);
    if game.ui.is_clicked(rect) {
        crate::platform::storage::open_in_browser(url);
    }
    game.write(label, x, y, style)
}
