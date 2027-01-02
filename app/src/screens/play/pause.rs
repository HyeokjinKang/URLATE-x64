//! Menu over a paused play.

use crate::app::Game;
use crate::gfx::{Color, Rect, WHITE};
use crate::ui::ease::EASE;
use crate::ui::keycap::{self, Look};
use crate::ui::pointer::PRESSED_LARGE;
use crate::ui::text;

/// Must match MAX_PAUSES in URLATE-v3l-backend src/replay-check.ts.
pub const MAX_PAUSES: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Resume,
    Retry,
    Leave,
}

/// `pauses` is given when their number is limited.
pub fn draw(game: &mut Game, pauses: Option<u32>) -> Option<Choice> {
    game.ui.focus.use_default();
    let (w, h) = (game.w, game.h);
    let px = game.u.px(1.0);
    game.canvas.frost(Rect::new(0.0, 0.0, w, h), 0.0, 10.0 * px, Color::rgb(0x111111).alpha(0.533));

    let left = game.u.vw(10.0);
    let title_height = game.u.vh(4.8);
    let row = game.u.vh(3.6) + 10.0 * px;
    let box_height = (row + 4.0 * px) * 3.0;
    let note = game.u.vh(2.4);
    let notes = if pauses.is_some() { note * 2.0 } else { note };
    let gap = (game.u.vh(60.0) - title_height - box_height - notes) / 6.0;

    let mut y = game.u.vh(20.0) + gap;
    game.fonts.draw(&mut game.canvas, "Paused", left, y + title_height / 2.0, &text(800, game.u.vh(4.0), WHITE));
    y += title_height + gap * 2.0;

    let is_blocked = pauses.is_some_and(|count| count > MAX_PAUSES);
    let style = text(400, game.u.vh(3.0), WHITE);
    let small = style.size(game.u.vh(2.25));
    let count = pauses.map(|count| format!(" ({}/{MAX_PAUSES})", (MAX_PAUSES + 1).saturating_sub(count)));
    let names = ["Resume", "Retry", "Back to home"];
    let mut widths = names.map(|name| game.fonts.measure(name, &style));
    let name_width = widths[0];
    let count_width = count.as_ref().map_or(0.0, |count| game.fonts.measure(count, &small));
    let escape = Look::light(game.u.vh(1.5));
    widths[0] += count_width + game.u.vw(0.8) + keycap::key_width(game, "ESC", escape);
    let width = widths.into_iter().fold(0.0, f32::max) + 30.0 * px;

    let mut choice = None;
    for (i, name) in names.into_iter().enumerate() {
        y += 2.0 * px;
        let rect = Rect::new(left, y, width, row);
        let is_disabled = i == 0 && is_blocked;
        let is_hot = !is_disabled && (game.ui.is_hot(rect) || game.ui.is_focused(("pause", i)));
        let is_entered = !is_disabled && game.ui.item(("pause", i), rect);
        let hover = game.ui.fade(("pause", i), is_hot, 200.0, EASE);
        let scale = if is_disabled { 1.0 } else { game.ui.press(("pause", i), rect, PRESSED_LARGE) };
        if !is_disabled {
            game.ui.touch(("pause", i), rect);
        }
        game.canvas.save();
        game.canvas.scale_about(rect.x, rect.cy(), scale);
        game.canvas.rect(rect, WHITE.alpha(0.133 * hover));
        let color = WHITE.alpha(if is_disabled { 0.267 } else { 1.0 });
        game.fonts.draw(&mut game.canvas, name, left + 15.0 * px, rect.cy(), &style.color(color));
        if i == 0
            && let Some(count) = &count
        {
            game.fonts.draw(
                &mut game.canvas,
                count,
                left + 15.0 * px + name_width,
                rect.cy() + game.u.vh(0.26),
                &small.color(color),
            );
        }
        if i == 0 {
            let x = left + 15.0 * px + name_width + count_width + game.u.vw(0.8);
            keycap::key(game, "ESC", x, rect.cy(), escape);
        }
        game.canvas.restore();
        if is_entered || !is_disabled && game.ui.is_clicked(rect) {
            choice = Some([Choice::Resume, Choice::Retry, Choice::Leave][i]);
        }
        y += row + 2.0 * px;
    }

    y += gap * 2.0;
    let style = text(600, game.u.vh(2.0), WHITE.alpha(0.467));
    for key in ["menu_volume", "menu_pause_limit"].into_iter().take(1 + usize::from(pauses.is_some())) {
        keycap::say_with_shift(game, key, left, y + note / 2.0, &style, Look::light(game.u.vh(1.4)));
        y += note;
    }
    choice
}
