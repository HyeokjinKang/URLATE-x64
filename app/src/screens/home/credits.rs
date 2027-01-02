//! Licence and the people behind the game.

use super::page::{self, INK, LINK, link};
use super::{Go, View};
use crate::app::{Game, Pending};
use crate::gfx::{Color, Rect, Texture, WHITE};
use crate::net::api::TeamEntry;
use crate::net::client::Task;
use crate::platform::storage::open_in_browser;
use crate::sounds::Cue;
use crate::ui::art;
use crate::ui::ease::EASE;
use crate::ui::heading;
use crate::ui::pointer::PRESSED;
use crate::ui::scroll::Scroll;
use std::sync::Arc;

const GRAY: Color = Color::rgb(0xAAAAAA);

/// Title, subtitle and the members as key, picture and name
type Group = (&'static str, &'static str, &'static [(&'static str, &'static str, &'static str)]);

const GROUPS: [Group; 4] = [
    ("Producer", "Game directed, developed, operated by", &[("coupy", "credits/coupy", "Coupy")]),
    ("Designer", "Game designed by", &[("altari", "credits/altari", "Altari")]),
    (
        "Contributors",
        "(ex- Team Croissant)",
        &[
            ("sihyeon", "credits/sihyeon", "Sihyeon"),
            ("greenstar", "credits/greenstar", "Greenstar"),
            ("ranolp", "credits/ranol", "RanolP"),
            ("kiwiyou", "credits/kiwiyou", "kiwiyou"),
        ],
    ),
    (
        "Thanks to",
        "",
        &[
            ("hanu", "credits/hanukoon", "Hanu"),
            ("geoplex", "credits/geoplex", "Geoplex"),
            ("alkmerlin", "credits/alkmerlin", "ALK"),
            ("", "", "..and You"),
        ],
    ),
];

/// Icon of a link and the start of its address
const LINKS: [(&str, &str); 8] = [
    ("soundcloud", "https://soundcloud.com/"),
    ("youtube", "https://youtube.com/@"),
    ("web", "https://"),
    ("github", "https://github.com/"),
    ("x", "https://x.com/"),
    ("telegram-circle", "https://t.me/"),
    ("instagram", "https://www.instagram.com/"),
    ("at-sign", "mailto:"),
];

#[derive(Default)]
pub struct Credits {
    scroll: Scroll,
    height: f32,
    /// List of those who funded the first version, with the height it was drawn for
    supporters: Option<(u32, Task<Option<Arc<Texture>>>)>,
}

impl Credits {
    fn draw_supporters(&mut self, game: &mut Game, top: f32) -> f32 {
        let area = Rect::new(game.u.vw(15.0), top + game.u.vh(4.5), game.u.vw(70.0), game.u.vw(70.0) * 1155.0 / 1030.0);
        let height = area.h.round() as u32;
        if self.supporters.as_ref().is_none_or(|(drawn, _)| *drawn != height) {
            self.supporters =
                Some((height, game.client.run(move |_| art::draw_large("supporters", height).map(Arc::new))));
        }
        if let Some((_, Some(Some(image)))) = self.supporters.as_mut().map(|(height, task)| (height, task.poll())) {
            game.canvas.image(image, area);
        }
        area.bottom() + game.u.vh(4.5)
    }
}

fn draw_line(game: &mut Game, cy: f32) {
    let width = game.u.vw(4.0);
    let line = Rect::centered(game.w / 2.0, cy, width, 2.0 * game.u.px(1.0));
    game.canvas.rect(line, Color::rgb(0x272727));
}

impl View for Credits {
    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, Some("backgrounds/decorations-option"));
        let u = game.u;
        let cx = game.w / 2.0;
        let top = page::scroll(game, &mut self.scroll, "credits", self.height);
        let logo = game.art.image("brand/logo-lite-mark");
        let height = u.vh(13.5);
        game.canvas.image(&logo, Rect::centered(cx, top + u.vh(2.0) + height / 2.0, height * 1000.0 / 612.0, height));
        let title = heading(700, u.vh(3.0), INK).center();
        let body = heading(400, u.vh(2.5), INK);
        game.write("URLATE is under the AGPLv3 License.", cx, top + u.vh(20.0), &title);
        let line = "Copyright notices for resources included in the game are located at ";
        let site = format!("{}/info", game.client.addresses().origin);
        let label = site.trim_start_matches("https://").to_owned();
        let widths = [line, &label, "."].map(|part| game.fonts.measure(part, &body));
        let mut x = cx - widths.iter().sum::<f32>() / 2.0;
        let y = top + u.vh(27.5);
        x += game.write(line, x, y, &body);
        x += link(game, &label, x, y, &body.color(LINK), &site);
        game.write(".", x, y, &body);
        let line = "Excluding some music and images, URLATE resources are copyrighted by Coupy.";
        game.write(line, cx, y + u.vh(3.75), &body.center());
        draw_line(game, top + u.vh(39.4));

        let mut picked = None;
        let size = u.vw(8.0);
        let mut y = top + u.vh(44.0);
        for (name, note, members) in GROUPS {
            game.write(name, cx, y + u.vh(3.2), &title);
            y += u.vh(5.0);
            if !note.is_empty() {
                game.write(note, cx, y + u.vh(1.5), &heading(500, u.vh(2.0), GRAY).center());
                y += u.vh(2.8);
            }
            y += u.vh(2.0);
            let width = u.vw(10.0);
            let left = cx - width * members.len() as f32 / 2.0;
            for (i, (key, image, name)) in members.iter().enumerate() {
                let area = Rect::new(left + width * i as f32 + u.vw(1.0), y, size, size);
                let radius = 10.0 * u.px(1.0);
                game.canvas.shadow(area, radius, u.vh(4.0), Color::rgb(0x464646).alpha(0.1));
                game.canvas.round_rect(area, radius, WHITE);
                let mut shown = 1.0;
                if !key.is_empty() {
                    let image = game.art.image(image);
                    game.canvas.image_cover(&image, area, radius, WHITE);
                    let is_hot = game.ui.is_hot(area) || game.ui.is_focused(("member", *key));
                    shown = game.ui.fade(("member", *key), is_hot, 300.0, EASE);
                }
                // The name gives way, with the white behind it
                game.press(("member", *key, i), area, if key.is_empty() { 1.0 } else { PRESSED });
                if !key.is_empty() {
                    game.canvas.round_rect(area, radius, WHITE.alpha(0.7 * shown));
                    if game.ui.is_chosen(("member", *key), area, Cue::Select) {
                        picked = Some(*key);
                    }
                }
                let style = heading(600, u.vh(2.0), INK.alpha(shown)).center();
                game.write(name, area.cx(), area.cy(), &style);
                game.canvas.restore();
            }
            y += u.vw(10.0) + u.vh(3.0);
        }
        draw_line(game, y + u.vh(5.8));
        y += u.vh(12.2);
        game.write("Tumblbug Supporters", cx, y + u.vh(1.8), &title);
        self.height = self.draw_supporters(game, y + u.vh(3.6)) - top;

        if page::close(game, false) {
            return Some(Go::Back);
        }
        picked.map(|name| Go::Open(Box::new(Member::new(game, name))))
    }
}

/* ---- Member ---------------------------------------------------------------------- */

struct Member {
    entries: Pending<Vec<TeamEntry>>,
    image: &'static str,
}

impl Member {
    fn new(game: &Game, key: &'static str) -> Self {
        let mut members = GROUPS.iter().flat_map(|(_, _, members)| members.iter());
        let image = members.find(|member| member.0 == key).map_or("", |member| member.1);
        Self { entries: game.client.run(move |link| link.team_profile(key)), image }
    }
}

impl View for Member {
    fn frame(&mut self, game: &mut Game) -> Option<Go> {
        page::paper(game, None);
        let u = game.u;
        let size = u.vw(10.0);
        let picture = Rect::new(u.vw(4.0), u.vh(6.0), size, size);
        let image = game.art.image(self.image);
        game.canvas.shadow(picture, size / 2.0, 20.0 * u.px(1.0), INK.alpha(0.2));
        game.canvas.image_cover(&image, picture, size / 2.0, WHITE);
        let entries = match self.entries.poll() {
            Some(Ok(entries)) => entries.clone(),
            Some(Err(_)) => {
                let style = heading(500, u.vh(2.0), INK);
                game.say("profile_failed", u.vw(18.0), picture.cy(), &style);
                Vec::new()
            }
            None => Vec::new(),
        };
        let left = u.vw(18.0);
        let icon = u.vh(4.0);
        let mut y = picture.bottom() + u.vh(2.0) + icon / 2.0;
        for (i, entry) in entries.iter().enumerate() {
            let x = left + icon + u.vw(0.5);
            if i == 0 {
                game.write(&entry.name, left, picture.cy() - u.vh(2.6), &heading(700, u.vh(6.0), INK));
                let style = heading(300, u.vh(3.0), Color::rgb(0x666666));
                game.write(&entry.position, left, picture.cy() + u.vh(4.5), &style);
                game.icon("quote", left + icon / 2.0, y, icon, INK);
                game.write(&entry.quote, x, y, &heading(700, u.vh(3.5), INK));
            } else {
                let name = if entry.icon == "safari" { "web" } else { entry.icon.as_str() };
                let known = LINKS.iter().find(|(icon, _)| *icon == name);
                let style = heading(500, u.vh(3.0), INK);
                if let Some((name, start)) = known {
                    game.icon(name, left + icon / 2.0, y, icon, INK);
                    let width = game.write(&entry.content, x, y, &style);
                    if game.ui.is_clicked(Rect::new(left, y - icon / 2.0, x + width - left, icon)) {
                        open_in_browser(&format!("{start}{}", entry.content));
                    }
                } else {
                    game.write(&entry.content, x, y, &style);
                }
            }
            y += icon + u.vh(2.0);
        }
        page::close(game, false).then_some(Go::Back)
    }
}
