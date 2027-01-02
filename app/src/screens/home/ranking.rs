//! Ranking of the players.

use super::page;
use super::profile::Profile;
use super::{Go, View};
use crate::app::{Game, Pending};
use crate::gfx::{BLACK, Color, Rect, WHITE};
use crate::net::api::Ranked;
use crate::numbers::with_commas;
use crate::sounds::Cue;
use crate::ui::controls::DARK;
use crate::ui::pictures::Picture;
use crate::ui::scroll::Scroll;
use crate::ui::text;

const LINE: Color = Color::rgb(0xDDDDDD);
const COLUMNS: [&str; 3] = ["average_accuracy", "score_sum", "rating"];

pub struct Ranking {
    rows: Pending<Vec<Ranked>>,
    scroll: Scroll,
}

impl Ranking {
    pub fn new(game: &Game) -> Self {
        Self { rows: game.client.run(|link| link.ranking()), scroll: Scroll::default() }
    }
}

impl View for Ranking {
    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, None);
        let u = game.u;
        let px = u.px(1.0).max(1.0);
        let rows = match self.rows.poll() {
            Some(Ok(rows)) => rows.clone(),
            Some(Err(_)) => {
                let style = text(500, u.vh(2.0), page::INK).center();
                game.say("ranking_failed", game.w / 2.0, game.h / 2.0, &style);
                Vec::new()
            }
            None => Vec::new(),
        };
        let row_height = u.vh(6.4);
        let height = u.vh(16.0 + 6.0 + 6.0) + row_height * rows.len() as f32;
        let top = page::scroll(game, &mut self.scroll, "ranking", height);

        let (left, right) = (u.vw(10.0), u.vw(90.0));
        let head = text(600, u.vh(2.0), BLACK);
        let cells: Vec<[String; 3]> = rows
            .iter()
            .map(|row| {
                [
                    format!("{:.2}%", row.accuracy),
                    with_commas(row.score_sum as i64),
                    format!("{:.2}", row.rating / 100.0),
                ]
            })
            .collect();
        let mut edges = [0.0; 3];
        let mut edge = right - u.vw(2.0);
        for (i, name) in COLUMNS.into_iter().enumerate().rev() {
            edges[i] = edge;
            let mut width = game.fonts.measure(game.lang.get(name), &head);
            for cell in &cells {
                width = width.max(game.fonts.measure(&cell[i], &head.weight(700)));
            }
            edge -= width + u.vw(2.0);
        }
        let number_width = game.fonts.measure("50", &head.weight(700)).max(u.vw(1.6));
        let names = left + u.vw(4.0) + number_width;

        let cy = top + u.vh(19.0);
        game.write("#", left + u.vw(2.0), cy, &head.weight(700));
        game.say("profile", names, cy, &head);
        for (i, name) in COLUMNS.into_iter().enumerate() {
            game.say(name, edges[i], cy, &head.right());
        }
        game.canvas.rect(Rect::new(left, top + u.vh(22.0) - px, right - left, px), BLACK);

        let mut picked = None;
        let style = text(400, u.vh(2.0), BLACK);
        let mut y = top + u.vh(22.0);
        for (i, (row, cells)) in rows.iter().zip(&cells).enumerate() {
            let area = Rect::new(left, y, right - left, row_height);
            y = area.bottom();
            let size = u.vh(4.0);
            let name_x = names + size + u.vh(1.0);
            let width = game.fonts.measure(&row.nickname, &style);
            let player = Rect::new(names, area.y, name_x + width - names, area.h);
            if game.ui.is_chosen(("player", i), player, Cue::Select) {
                picked = Some(row.nickname.clone());
            }
            if area.bottom() < 0.0 || area.y > game.h {
                continue;
            }
            let cy = area.cy();
            game.write(&(i + 1).to_string(), left + u.vw(2.0), cy, &style.weight(700));
            let picture = Rect::new(names, cy - size / 2.0, size, size);
            draw_player(game, picture, row.picture.as_deref(), row.explicit as u32 % 2 == 1);
            game.canvas.border(picture, size / 2.0, px, BLACK.alpha(0.314));
            game.write(&row.nickname, name_x, cy, &style);
            for (column, cell) in cells.iter().enumerate() {
                let weight = if column == 2 { 700 } else { 400 };
                game.write(cell, edges[column], cy, &style.weight(weight).right());
            }
            game.canvas.rect(Rect::new(left, area.bottom() - px, area.w, px), LINE);
            let radius = 4.0 * u.px(1.0);
            game.focus_ring(("player", i), player, radius, page::FOCUS_GAP, DARK);
        }
        page::title_at(game, "rank_title", top);
        if page::close(game, false) {
            return Some(Go::Back);
        }
        picked.map(|name| Go::Open(Box::new(Profile::new(game, &name, false))))
    }
}

/// Round picture of a player, or the default one.
pub fn draw_player(game: &mut Game, rect: Rect, address: Option<&str>, is_blurred: bool) {
    let radius = rect.w / 2.0;
    let image = match address.filter(|address| address.starts_with("http")) {
        Some(address) => {
            let picture = Picture::Address(address.to_owned());
            if is_blurred {
                game.pictures.blurred(&game.client, &picture, EXPLICIT_LOOK)
            } else {
                game.pictures.get(&game.client, &picture)
            }
        }
        None => Some(game.art.image("profile/user")),
    };
    match image {
        Some(image) => game.canvas.image_cover(&image, rect, radius, WHITE),
        None => game.canvas.circle(rect.cx(), rect.cy(), radius, Color::rgb(0xEEEEEE)),
    }
}

const EXPLICIT_LOOK: crate::ui::backdrop::Look =
    crate::ui::backdrop::Look { blur: 240.0, saturation: 1.0, brightness: 1.0 };
