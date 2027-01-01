//! What the game is about.

use super::page::{self, LINK, link};
use super::{Go, View};
use crate::app::Game;
use crate::gfx::{BLACK, Rect};
use crate::ui::heading;
use crate::ui::scroll::Scroll;

const SECTIONS: [(&str, &[&str]); 5] = [
    ("info_game_title", &["info_game_p1", "info_game_p2", "info_game_p3"]),
    ("info_lite_title", &["info_lite_p1", "info_lite_p2", "info_lite_p3", "info_lite_p4", "info_lite_p5"]),
    ("info_source_title", &["", "info_source_p1", "asio_trademark"]),
    ("info_news_title", &[""]),
    ("info_upkeep_title", &["info_upkeep_p1", "info_upkeep_p2", "info_upkeep_p3"]),
];
const FRONT: &str = "https://github.com/HyeokjinKang/URLATE";
const BACK: &str = "https://github.com/HyeokjinKang/URLATE-v3l-backend";
const NEWS: &str = "https://x.com/coupyworks";

#[derive(Default)]
pub struct About {
    scroll: Scroll,
    height: f32,
}

impl View for About {
    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, Some("backgrounds/decorations-advanced"));
        let u = game.u;
        let top = page::scroll(game, &mut self.scroll, "about", self.height);
        let (left, width) = (u.vw(25.0), u.vw(50.0));
        let logo = game.art.image("brand/logo-transparent");
        let height = width * 280.0 / 1380.0;
        let mut y = top + u.vh(6.0);
        game.canvas.image(&logo, Rect::new(left, y, width, height));
        y += height;
        let title = heading(700, u.vh(3.0), BLACK);
        let body = heading(500, u.vh(2.0), BLACK);
        let line_height = u.vh(4.0);
        for (name, parts) in SECTIONS {
            y += u.vh(3.0 + 1.8);
            game.say(name, left, y, &title);
            y += u.vh(1.8 + 1.0);
            for part in parts {
                if part.is_empty() {
                    let cy = y + line_height / 2.0;
                    if name == "info_source_title" {
                        draw_sources(game, left, cy);
                    } else {
                        draw_news(game, left, cy);
                    }
                    y += line_height;
                    continue;
                }
                for line in game.fonts.wrap(game.lang.get(part), &body, width) {
                    game.write(&line, left, y + line_height / 2.0, &body);
                    y += line_height;
                }
            }
        }
        self.height = y - top + u.vh(6.0);
        page::close(game, false).then_some(Go::Back)
    }
}

fn draw_sources(game: &mut Game, x: f32, y: f32) {
    let style = heading(500, game.u.vh(2.0), BLACK);
    let names = ["info_source_front", "info_source_back"].map(|key| game.lang.get(key).to_owned());
    let mut x = x;
    x += link(game, &names[0], x, y, &style.color(LINK), FRONT);
    x += game.write(",  ", x, y, &style);
    link(game, &names[1], x, y, &style.color(LINK), BACK);
}

fn draw_news(game: &mut Game, x: f32, y: f32) {
    let style = heading(500, game.u.vh(2.0), BLACK);
    let mirai = game.client.addresses().mirai.clone();
    let mut x = x;
    for (key, url) in [
        ("info_news_p1", ""),
        ("info_news_twitter", NEWS),
        ("info_news_or", ""),
        ("info_news_mirai", mirai.as_str()),
        ("info_news_p2", ""),
    ] {
        let label = game.lang.get(key).trim().to_owned();
        x += if url.is_empty() {
            game.write(&label, x, y, &style)
        } else {
            link(game, &label, x, y, &style.color(LINK), url)
        };
        x += game.u.vh(0.5);
    }
}
