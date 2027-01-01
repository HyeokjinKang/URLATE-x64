//! Buttons around the field and the timeline of the editor.

use super::{BULLET_INK, Editor, Layout, Leave, Mode};
use crate::app::Game;
use crate::game::skin::Skin;
use crate::gfx::{Align, Color, Family, Rect, Style, WHITE};
use crate::ui::ease::EASE;
use crate::ui::{heading, text};
use urlate_core::editor::{KINDS, Kind};

const ICON: Color = Color::rgb(0xB3B3B3);
const ICON_ON: Color = Color::rgb(0x404040);
const CONTROL: Color = Color::rgb(0x4C4C4C);
const INK: Color = Color::rgb(0x555555);

/// Columns of the shortcuts: the keys and what they do. `[` and `]` enclose a key.
const HELP: [&[(&str, &str)]; 2] = [
    &[
        ("[1] / [2] / [3]", "Tool Selection"),
        ("[Ctrl] ( + [Shift] ) + [P]", "Test Play (Auto)"),
        ("[Ctrl] ( + [Shift] ) + [S]", "Save (As)"),
        ("[T]", "Toggle Magnet"),
        ("[G]", "Toggle Grid"),
        ("[B]", "Toggle Metronome"),
        ("[A]", "Toggle Auto Preview"),
        ("[C]", "Toggle Circle Grid"),
        ("[Esc]", "Stop"),
        ("[Space] or [K]", "Play/Pause"),
        ("[<] [>]", "Playback Speed"),
        ("[Alt] + [←] [→]", "Move Selected by Division"),
        ("( [Shift] + ) [/]", "Cycle Beat Division"),
        ("( [Shift] + ) [Tab]", "Cycle Timeline Filter"),
    ],
    &[
        ("[Ctrl] / [Shift] + Click / Drag", "Multi Select"),
        ("[Ctrl] + [C] [X] [V]", "Copy / Cut / Paste"),
        ("[Ctrl] + [A] [D]", "Select All / Duplicate"),
        ("[Del]", "Delete"),
        ("[Alt]", "Change Element"),
        ("[J] [L]", "Seek by Beat"),
        ("[←] [→] or Scroll", "Seek Horizontally"),
        ("[↑] [↓] or [Shift] + Scroll", "Seek Vertically"),
        ("[R]", "Origin Reflection"),
        ("[H]", "Horizontal Reflection"),
        ("[V]", "Vertical Reflection"),
        ("[−] [+]", "Timeline Zoom"),
        ("[Ctrl] ( + [Shift] ) + [Z]", "Undo (Redo)"),
    ],
];

/// Places of the buttons that lie over the field and the timeline.
struct Controls {
    auto: Rect,
    play: Rect,
    stop: Rect,
    rate: Rect,
    split: Rect,
    filters: [Rect; 4],
    zooms: [Rect; 2],
}

impl Controls {
    fn new(game: &Game, layout: &Layout) -> Self {
        let (vw, vh) = (game.u.vw(1.0), game.u.vh(1.0));
        let cy = game.h - vh * 24.5;
        let square = |x: f32, cy: f32, size: f32| Rect::new(x, cy - size / 2.0, size, size);
        let chip = |i: usize| {
            let x = vw + if i == 0 { 0.0 } else { vh * (2.8 + 2.5 * (i as f32 - 1.0)) };
            Rect::new(x, game.h - vh * 3.1, vh * if i == 0 { 2.5 } else { 2.2 }, vh * 1.9)
        };
        Self {
            auto: Rect::new(layout.field.right() - vh * 9.0, layout.field.y + vh, vh * 8.0, vh * 2.7),
            play: square(vw, cy, vh * 1.6),
            stop: square(vw + vh * 1.6, cy, vh * 2.0),
            rate: Rect::new(vw + vh * 3.8, cy - vh * 1.1, vh * 4.0, vh * 2.2),
            split: Rect::new(vw * 11.0, game.h - vh * 6.2, vh * 4.0, vh * 2.2),
            filters: std::array::from_fn(chip),
            zooms: [4.2, 2.0].map(|from| square(layout.right - vw * 1.5 - vh * from, game.h - vh * 5.0, vh * 2.0)),
        }
    }
}

pub(super) fn covered(game: &Game, layout: &Layout) -> Vec<Rect> {
    let controls = Controls::new(game, layout);
    let mut rects = vec![controls.auto, controls.play, controls.stop, controls.rate, controls.split];
    rects.extend(controls.filters);
    rects.extend(controls.zooms);
    rects
}

impl Editor {
    pub(super) fn draw_chrome(&mut self, game: &mut Game, layout: &Layout, skin: &Skin) -> Option<Leave> {
        let controls = Controls::new(game, layout);
        self.draw_auto(game, controls.auto);
        self.draw_controls(game, &controls, skin);
        let leave = self.draw_menu(game, layout.menu);
        let shows_help = layout.panel.is_none() && self.draw_tools(game, layout.tools);
        let leave = self.draw_nav(game, layout.nav).or(leave);
        if shows_help {
            draw_help(game);
        }
        leave
    }

    /// Behind the buttons at both sides of the field.
    pub(super) fn draw_bars(&self, game: &mut Game, layout: &Layout) {
        let px = game.u.px(1.0).max(1.0);
        let tools = layout.panel.is_none().then_some(layout.tools);
        for rect in [Some(layout.menu), tools].into_iter().flatten() {
            game.canvas.shadow(rect, 0.0, 5.0 * px, Color::rgb(0x414141).alpha(0.1));
            game.canvas.rect(rect, WHITE);
        }
    }

    fn draw_nav(&mut self, game: &mut Game, rect: Rect) -> Option<Leave> {
        let (vw, vh, px) = (game.u.vw(1.0), game.u.vh(1.0), game.u.px(1.0).max(1.0));
        game.canvas.shadow(rect, 0.0, 5.0 * px, Color::rgb(0x414141).alpha(0.1));
        game.canvas.rect(rect, WHITE);
        game.canvas.rect(Rect::new(0.0, rect.bottom() - px, rect.w, px), Color::rgb(0xDDDDDD));

        let style = text(600, vh * 1.8, INK);
        game.icon("nav-arrow-left", vw * 2.0 + vh, rect.cy(), vh * 2.0, INK);
        let width = game.say("editor_main", vw * 2.0 + vh * 2.0, rect.cy(), &style);
        let back = Rect::new(vw * 1.5, rect.y, width + vh * 2.0 + vw, rect.h);

        let mark = if self.is_unsaved() { "*" } else { "" };
        let title = format!("{}{mark}", self.track.name);
        let style = heading(400, vh * 2.3, INK);
        let title = game.fonts.ellipsize(&title, &style, rect.w * 0.5);
        game.write(&title, rect.cx(), rect.cy(), &style.center());

        let icon = if self.is_panel_open { "sidebar-collapse" } else { "sidebar-expand" };
        let size = vw * 1.2;
        let area = Rect::centered(rect.w - vw * 1.9 - size / 2.0, rect.cy(), size * 1.8, size * 1.8);
        game.icon(icon, area.cx(), area.cy(), size, INK);
        if game.ui.is_clicked(area) {
            self.is_panel_open = !self.is_panel_open;
        }
        if game.ui.is_clicked(back) { self.leave(game) } else { None }
    }

    fn draw_menu(&mut self, game: &mut Game, rect: Rect) -> Option<Leave> {
        const ICONS: [&str; 10] = [
            "resize",
            "edit-pencil-solid",
            "plus-circle-solid",
            "play-auto",
            "play-solid",
            "floppy-disk-solid",
            "magnet-solid",
            "orthogonal-view",
            "metronome",
            "one-point-circle",
        ];
        let (vh, size) = (game.u.vh(1.0), game.u.vw(1.3));
        let px = game.u.px(1.0).max(1.0);
        let is_on = [
            self.mode == Mode::Move,
            self.mode == Mode::Select,
            self.mode == Mode::Add,
            false,
            false,
            false,
            self.has_magnet,
            self.has_grid,
            self.has_metronome,
            self.has_circle,
        ];
        let mut y = rect.y;
        let mut clicked = None;
        for (i, icon) in ICONS.iter().enumerate() {
            if i == 3 || i == 6 {
                y += vh * 3.0;
                let line = Rect::new(rect.cx() - game.u.vw(1.0), y, game.u.vw(2.0), px * 2.0);
                game.canvas.rect(line, Color::rgb(0xD4D4D4));
                y += px * 2.0;
            }
            y += vh * 3.0;
            let area = Rect::centered(rect.cx(), y + size / 2.0, size, size);
            let reach = area.inset(-size * 0.5, -(vh * 1.4));
            let ink = ICON.mix(ICON_ON, game.ui.fade(("editor menu", i), is_on[i], 200.0, EASE));
            if *icon == "metronome" {
                let (scale, is_flipped) = self.field.beep(game.now);
                game.canvas.save();
                game.canvas.translate(area.cx(), area.cy());
                game.canvas.scale(if is_flipped { -scale } else { scale }, scale);
                game.icon(icon, 0.0, 0.0, size, ink);
                game.canvas.restore();
            } else {
                game.icon(icon, area.cx(), area.cy(), size, ink);
            }
            if game.ui.is_clicked(reach) {
                clicked = Some(i);
            }
            y += size;
        }
        match clicked? {
            0 => self.mode = Mode::Move,
            1 => self.mode = Mode::Select,
            2 => self.mode = Mode::Add,
            3 => return Some(self.test(game, true)),
            4 => return Some(self.test(game, false)),
            5 => self.save(game, game.ui.is_shift_down),
            6 => self.has_magnet = !self.has_magnet,
            7 => self.has_grid = !self.has_grid,
            8 => self.has_metronome = !self.has_metronome,
            _ => self.has_circle = !self.has_circle,
        }
        None
    }

    /// Returns whether the shortcuts are asked for.
    fn draw_tools(&mut self, game: &mut Game, rect: Rect) -> bool {
        let (vh, size) = (game.u.vh(1.0), game.u.vw(1.3));
        let label = text(500, game.u.vw(0.8), Color::rgb(0x999999)).center();
        let mut y = rect.y;
        let mut hovered = None;
        let mut clicked = None;
        for (i, (icon, name)) in
            [("copy", "Copy"), ("paste-clipboard", "Paste"), ("question-mark", "Shortcuts")].into_iter().enumerate()
        {
            if i == 2 {
                y += vh * 3.0;
                let line = Rect::new(rect.cx() - game.u.vw(1.0), y, game.u.vw(2.0), game.u.px(2.0).max(1.0));
                game.canvas.rect(line, Color::rgb(0xD4D4D4));
            }
            y += vh * 3.0;
            let area = Rect::new(rect.x, y, rect.w, size + game.u.vw(1.2));
            let is_hot = game.ui.is_hot(area);
            let ink = ICON.mix(ICON_ON, game.ui.fade(("editor tool", i), is_hot, 200.0, EASE));
            game.icon(icon, rect.cx(), y + size / 2.0, size, ink);
            game.write(name, rect.cx(), y + size + game.u.vw(0.7), &label);
            if is_hot {
                hovered = Some(i);
            }
            if game.ui.is_clicked(area) {
                clicked = Some(i);
            }
            y += size + game.u.vw(1.2);
        }
        match clicked {
            Some(0) => self.copy(game),
            Some(1) => self.paste(game),
            _ => {}
        }
        hovered == Some(2)
    }

    fn draw_auto(&mut self, game: &mut Game, rect: Rect) {
        let (vh, px) = (game.u.vh(1.0), game.u.px(1.0).max(1.0));
        let (paper, line, ink) = if self.is_auto {
            (WHITE.alpha(0.16), WHITE.alpha(0.55), WHITE)
        } else {
            (Color::rgb(0).alpha(0.25), WHITE.alpha(0.25), WHITE.alpha(0.55))
        };
        game.canvas.round_rect(rect, rect.h / 2.0, paper);
        game.canvas.border(rect, rect.h / 2.0, px, line);
        game.icon("auto", rect.x + vh * 1.85, rect.cy(), vh * 1.8, ink);
        let style = Style::new(Family::Montserrat, 600, vh * 1.25, ink).spacing(vh * 0.1);
        game.write("AUTO", rect.x + vh * 3.25, rect.cy(), &style);
        if game.ui.is_clicked(rect) {
            self.toggle_auto();
        }
    }

    fn draw_controls(&mut self, game: &mut Game, controls: &Controls, skin: &Skin) {
        let vh = game.u.vh(1.0);
        let icon = if self.song.is_playing() { "pause-solid" } else { "play-solid" };
        game.icon(icon, controls.play.cx(), controls.play.cy(), vh * 1.6, CONTROL);
        game.icon("stop-solid", controls.stop.cx(), controls.stop.cy(), vh * 2.0, CONTROL);
        let style = text(400, vh * 1.7, CONTROL);
        let rate = format!("{}%", self.song.rate() * 100.0);
        game.write(&rate, controls.rate.x, controls.rate.cy(), &style);
        game.write(&format!("1/{}", self.split), controls.split.x, controls.split.cy(), &style);
        for (rect, icon) in controls.zooms.into_iter().zip(["zoom-in", "zoom-out"]) {
            game.icon(icon, rect.cx(), rect.cy(), vh * 2.0, INK);
        }

        if game.ui.is_clicked(controls.play) {
            self.play_or_pause(game);
        }
        if game.ui.is_clicked(controls.stop) {
            self.song.stop(game);
        }
        if game.ui.is_clicked(controls.rate) {
            self.step_rate(game, 0.25);
        }
        if game.ui.is_clicked(controls.split) {
            self.click_split(game.ui.is_shift_down);
        }
        if game.ui.is_clicked(controls.zooms[0]) {
            self.step_zoom(true);
        }
        if game.ui.is_clicked(controls.zooms[1]) {
            self.step_zoom(false);
        }

        for (i, rect) in controls.filters.into_iter().enumerate() {
            let kind = i.checked_sub(1).map(|i| KINDS[i]);
            let is_on = self.filter == kind;
            let is_hot = game.ui.is_hot(rect);
            if is_on || is_hot {
                game.canvas.round_rect(rect, vh * 0.4, Color::rgb(if is_on { 0xE4E4E4 } else { 0xF0F0F0 }));
            }
            let size = vh * 0.9;
            let (x, y) = (rect.cx(), rect.cy());
            match kind {
                None => {
                    let ink = Color::rgb(if is_on { 0x333333 } else { 0x888888 });
                    game.write("All", x, y, &text(600, vh * 1.1, ink).center());
                }
                Some(Kind::Note) => game.canvas.circle(x, y, size / 2.0, skin.notes[0].fill.first()),
                Some(Kind::Bullet) => {
                    game.canvas.save();
                    game.canvas.translate(x, y);
                    game.canvas.rotate(std::f32::consts::FRAC_PI_4);
                    game.canvas.rect(Rect::centered(0.0, 0.0, size * 0.85, size * 0.85), BULLET_INK);
                    game.canvas.restore();
                }
                Some(Kind::Trigger) => {
                    game.canvas.round_rect(Rect::centered(x, y, size, size), vh * 0.2, super::timeline::TRIGGER_INK);
                }
            }
            if game.ui.is_clicked(rect) {
                self.set_filter(kind);
            }
        }
    }
}

/* ---- Shortcuts ----------------------------------------------------------------------- */

/// Draw a line of keys and words and return its width.
fn draw_keys(game: &mut Game, keys: &str, x: f32, cy: f32, size: f32) -> f32 {
    let word = text(600, size, Color::rgb(0x444444));
    let key = heading(600, size, Color::rgb(0x444444));
    let px = game.u.px(1.0).max(1.0);
    let mut at = x;
    for part in keys.split_inclusive(']') {
        let (before, name) = part.split_once('[').map_or((part, None), |(before, name)| (before, Some(name)));
        let gap = size * 0.28;
        let words = before.trim();
        if !before.is_empty() && at > x {
            at += gap;
        }
        if !words.is_empty() {
            at += game.write(words, at, cy, &word) + gap;
        }
        let Some(name) = name.and_then(|name| name.strip_suffix(']')) else { continue };
        let arrow = match name {
            "←" => Some((-1.0, 0.0)),
            "→" => Some((1.0, 0.0)),
            "↑" => Some((0.0, -1.0)),
            "↓" => Some((0.0, 1.0)),
            _ => None,
        };
        let width = if arrow.is_some() { size * 0.7 } else { game.fonts.measure(name, &key) };
        let rect = Rect::new(at, cy - size * 0.7, width + size * 0.7, size * 1.4);
        game.canvas.border(rect, 5.0 * px, 1.5 * px, INK);
        if let Some((dx, dy)) = arrow {
            let (cx, half) = (rect.cx(), size * 0.32);
            let tip = (cx + dx * half, cy + dy * half);
            game.canvas.line((cx - dx * half, cy - dy * half), tip, 1.5 * px, true, INK);
            for side in [-1.0, 1.0] {
                let wing = (tip.0 - (dx + dy * side) * half * 0.6, tip.1 - (dy + dx * side) * half * 0.6);
                game.canvas.line(tip, wing, 1.5 * px, true, INK);
            }
        } else {
            game.write(name, rect.cx(), cy, &key.align(Align::Center));
        }
        at = rect.right();
    }
    at - x
}

fn draw_help(game: &mut Game) {
    let (vw, vh, px) = (game.u.vw(1.0), game.u.vh(1.0), game.u.px(1.0));
    let rect = Rect::centered(game.w / 2.0, game.h / 2.0, vw * 80.0, vh * 80.0);
    game.canvas.shadow(rect, 10.0 * px, 14.0 * px, Color::rgb(0).alpha(0.15));
    game.canvas.round_rect(rect, 10.0 * px, Color::rgb(0xFDFDFD));
    game.write("Shortcuts", rect.cx(), rect.y + vh * 5.5, &text(600, vh * 4.0, INK).center());
    let size = vh * 2.0;
    for (column, rows) in HELP.iter().enumerate() {
        let x = rect.x + vw * 4.0 + column as f32 * vw * 38.0;
        let step = vh * 67.0 / rows.len() as f32;
        for (i, (keys, name)) in rows.iter().enumerate() {
            let cy = rect.y + vh * 10.0 + step * (i as f32 + 0.5);
            draw_keys(game, keys, x, cy, size);
            game.write(name, x + vw * 19.0, cy, &text(400, size, Color::rgb(0x444444)));
        }
    }
}
