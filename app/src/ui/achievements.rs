//! Achievements at the bottom of the screen, one box for each reward.

use super::ease::Ease;
use super::pictures::Picture;
use super::text;
use crate::app::Game;
use crate::gfx::{BLACK, Rect, WHITE};
use crate::lang::Lang;
use serde_json::Value;

const LIFE_MS: f64 = 4000.0;
const MOVE_MS: f64 = 800.0;
const STEP_VH: f32 = 7.0;
const APPEAR: Ease = Ease(0.75, 0.0, 0.25, 1.0);
const MOVE: Ease = Ease(0.65, 0.0, 0.35, 1.0);

#[derive(Debug, Clone, PartialEq)]
enum Reward {
    Alias(String),
    Banner(String),
    Other,
}

struct Notice {
    title: String,
    detail: String,
    reward: Reward,
    shown_ms: f64,
    /// Places above the bottom, before and after the last move
    from: f32,
    to: f32,
    moved_ms: f64,
}

#[derive(Default)]
pub struct Achievements {
    notices: Vec<Notice>,
}

fn rewards(achievement: &Value, lang: &Lang) -> Vec<Reward> {
    let list = &achievement["rewards"];
    let parsed = list.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let list = parsed.as_ref().unwrap_or(list).as_array().cloned().unwrap_or_default();
    let read = |reward: &Value| match (reward[0].as_str(), &reward[1]) {
        (Some("alias"), id) => {
            let id = id.as_u64().or_else(|| id.as_str()?.parse().ok()).unwrap_or(u64::MAX);
            let name = lang.get("alias").split(',').nth(usize::try_from(id).unwrap_or(usize::MAX));
            Reward::Alias(name.unwrap_or_default().trim().to_owned())
        }
        (Some("banner"), Value::String(name)) => Reward::Banner(name.clone()),
        _ => Reward::Other,
    };
    list.iter().map(read).collect()
}

impl Achievements {
    /// Show what the game server sent.
    pub fn show(&mut self, now: f64, lang: &Lang, achievements: &Value) {
        let code = lang.language.code();
        for achievement in achievements.as_array().into_iter().flatten() {
            let field = |name: &str| achievement[format!("{name}_{code}")].as_str().unwrap_or_default().to_owned();
            for reward in rewards(achievement, lang) {
                for (i, notice) in self.notices.iter_mut().enumerate() {
                    notice.from = notice.place(now);
                    notice.to = (i + 1) as f32;
                    notice.moved_ms = now;
                }
                self.notices.push(Notice {
                    title: field("title"),
                    detail: field("detail"),
                    reward,
                    shown_ms: now,
                    from: 0.0,
                    to: 0.0,
                    moved_ms: now,
                });
            }
        }
    }

    pub fn draw(game: &mut Game) {
        let now = game.now;
        let mut notices = std::mem::take(&mut game.achievements.notices);
        notices.retain(|notice| now - notice.shown_ms < LIFE_MS);
        for notice in &notices {
            notice.draw(game);
        }
        game.achievements.notices = notices;
    }
}

impl Notice {
    fn place(&self, now: f64) -> f32 {
        self.from + (self.to - self.from) * MOVE.since(now, self.moved_ms, MOVE_MS)
    }

    fn draw(&self, game: &mut Game) {
        let u = game.u;
        let entering = APPEAR.since(game.now, self.shown_ms, LIFE_MS * 0.2);
        let leaving = APPEAR.since(game.now, self.shown_ms + LIFE_MS * 0.8, LIFE_MS * 0.2);
        let middle = u.h - u.vh(5.0) - u.vh(STEP_VH) * self.place(game.now) + u.vh(10.0) * (1.0 - entering);

        let title = text(600, u.vh(1.4), WHITE).spacing(0.0);
        let detail = text(400, u.vh(1.1), WHITE).spacing(0.0);
        let label = text(400, u.vh(1.0), WHITE).spacing(0.0).center();
        let gain = text(500, u.vh(1.1), WHITE).spacing(0.0).center();
        let (kind, name) = match &self.reward {
            Reward::Alias(name) => ("socket_achievement_alias", name.as_str()),
            Reward::Banner(_) => ("socket_achievement_banner", ""),
            Reward::Other => ("socket_achievement_reward", "-"),
        };
        let kind = game.lang.get(kind).to_owned();
        let banner_height = u.vh(2.0);
        let banner_width = banner_height * 10.0 / 2.3;
        let icon = u.vh(1.5);
        let medal = icon + u.vw(0.8) + 2.0;
        let words = game.fonts.measure(&self.title, &title).max(game.fonts.measure(&self.detail, &detail));
        let is_banner = matches!(self.reward, Reward::Banner(_));
        let right = game.fonts.measure(&kind, &label).max(if is_banner {
            banner_width
        } else {
            game.fonts.measure(name, &gain)
        });
        let width = u.vw(1.3 * 2.0 + 0.7 + 2.0 + 0.7) + medal + words + 1.0 + right;
        let area = Rect::centered(u.w / 2.0, middle, width, u.vh(6.0));

        game.canvas.save();
        game.canvas.fade(entering * (1.0 - leaving));
        let cast = Rect { y: area.y + u.vh(0.5), ..area }.inset(-u.vh(1.0), -u.vh(1.0));
        game.canvas.shadow(cast, u.vh(0.7), u.vh(2.0), BLACK.alpha(0.3));
        game.canvas.round_rect(area, u.vh(0.7), BLACK.alpha(0.7));

        let mut x = area.x + u.vw(1.3);
        let pill = Rect::new(x, middle - icon / 2.0 - 3.0, medal, icon + 6.0);
        game.canvas.border(pill, pill.h / 2.0, 1.0, WHITE);
        game.icon("medal-solid", pill.cx(), pill.cy(), icon, WHITE);
        x += medal + u.vw(0.7);
        let lines = u.vh((1.4 + 1.1) * 1.2 + 0.2);
        game.write(&self.title, x, middle - lines / 2.0 + u.vh(0.84), &title);
        game.write(&self.detail, x, middle + lines / 2.0 - u.vh(0.66), &detail);
        x += words + u.vw(2.0);
        game.canvas.rect(Rect::new(x, middle - u.vh(1.0), 1.0, u.vh(2.0)), WHITE);
        let x = x + 1.0 + u.vw(0.7) + right / 2.0;
        let below = if is_banner { banner_height } else { u.vh(1.32) };
        let height = u.vh(1.2 + 0.4) + below;
        game.write(&kind, x, middle - height / 2.0 + u.vh(0.6), &label);
        let y = middle + height / 2.0 - below / 2.0;
        match &self.reward {
            Reward::Banner(name) => {
                let picture = game.pictures.get(&game.client, &Picture::Banner(name.clone()));
                if let Some(picture) = picture {
                    let area = Rect::centered(x, y, banner_width, banner_height);
                    game.canvas.image_cover(&picture, area, u.vh(0.3), WHITE);
                }
            }
            _ => {
                game.write(name, x, y, &gain);
            }
        }
        game.canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;
    use serde_json::json;

    #[test]
    fn reads_rewards_as_the_server_sends_them() {
        let lang = Lang::new(Language::English);
        let names: Vec<_> = lang.get("alias").split(',').map(|name| name.trim().to_owned()).collect();
        let achievement = json!({ "rewards": "[[\"alias\",2],[\"banner\",\"first\"],[\"none\",0]]" });
        assert_eq!(
            rewards(&achievement, &lang),
            [Reward::Alias(names[2].clone()), Reward::Banner("first".into()), Reward::Other]
        );
        let mut shown = Achievements::default();
        shown.show(0.0, &lang, &json!([achievement, { "rewards": "[[\"alias\",0]]" }]));
        assert_eq!(shown.notices.iter().map(|notice| notice.to).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 0.0]);
    }
}
