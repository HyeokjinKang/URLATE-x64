//! What the pages over the menu have in common.

use crate::app::Game;
use crate::gfx::{Align, BLACK, Color, Family, Rect, Style, WHITE};
use crate::keys;
use crate::ui::scroll::{Look, Scroll};
use crate::ui::text;

pub const LINK: Color = Color::rgb(0x2196F3);
pub const INK: Color = Color::rgb(0x333333);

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

/// Close button of a page. Returns whether the page is to be closed.
pub fn close(game: &mut Game, is_dark: bool) -> bool {
    let size = game.u.vh(3.0);
    let cross = Rect::new(game.w - game.u.vw(5.0) - size, game.u.vh(6.0), size, size);
    let width = game.u.vh(5.6);
    let label = Rect::new(cross.x - game.u.vw(0.8) - width, cross.y, width, size);
    let (ink, line) =
        if is_dark { (WHITE.alpha(0.8), WHITE.alpha(0.6)) } else { (Color::rgb(0x9B9B9B), Color::rgb(0xCCCCCC)) };
    key_box(game, "ESC", label, ink, line);
    game.icon("xmark-circle-000000", cross.cx(), cross.cy(), size, if is_dark { WHITE } else { BLACK });
    game.ui.is_clicked(cross) || game.ui.is_key(keys::ESCAPE)
}

pub fn key_box(game: &mut Game, name: &str, rect: Rect, ink: Color, line: Color) {
    let px = game.u.px(1.0);
    game.canvas.border(rect, 10.0 * px, 2.0 * px, line);
    let style = Style::new(Family::Montserrat, 600, game.u.vh(1.4), ink).center();
    game.write(name, rect.cx(), rect.cy(), &style);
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
