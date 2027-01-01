//! The timeline of the editor.

use super::field::draw_marquee;
use super::{Area, BULLET_INK, Editor, Held, Layout, Mode, Place, RED, Scene, YELLOW};
use crate::app::Game;
use crate::game::skin::Skin;
use crate::gfx::{Baseline, Canvas, Color, Family, Rect, Style, WHITE};
use crate::platform::window::Pointer;
use crate::ui::toast::Kind as ToastKind;
use urlate_core::editor::{
    Id, KINDS, Kind, LaneItem, Lanes, Spot, assign_lanes, duration_of, new_bullet, new_note, new_trigger, next_line,
};
use urlate_core::pattern::{OnBeat, TRIGGER_REMOVE_BULLET};
use urlate_core::rules::to_precision;

const ROWS: f32 = 11.0;
/// Empty rows below the last one
const SPARE_ROWS: usize = 2;
const COPIED_MS: f64 = 1000.0;
/// Shortest distance between lines of the beat grid in px
const BEAT_GAP: f32 = 6.0;
const SPLIT_GAP: f32 = 8.0;

const INK: Color = Color::rgb(0x555555);
const BLUE: Color = Color::rgb(0x2F91ED);
const WARNING: Color = Color::rgb(0xFF5555);
const SELECTED: Color = Color::rgb(0x222222);
pub const TRIGGER_INK: Color = Color::rgb(0x16A085);

/// Letters and color of a type of trigger.
pub fn trigger_look(kind: i32) -> (&'static str, Color) {
    let (letters, ink) = match kind {
        0 => ("D", 0xE8604C),
        1 => ("DA", 0xB8433A),
        2 => ("B", 0x8E5CD9),
        3 => ("O", 0x7F8C8D),
        4 => ("S", 0x16A085),
        5 => ("T", 0xD4A017),
        6 => ("E", 0x34495E),
        _ => ("?", 0xB0B0B0),
    };
    (letters, Color::rgb(ink))
}

/// From a trigger to the bullet it destroys
type Link = ((f32, f32), (f32, f32));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    /// Along the song
    Time,
    Rows,
}

#[derive(Debug, Clone, Copy)]
struct ScrollBar {
    track: Rect,
    thumb: Rect,
    /// Position at the end of the track
    max: f64,
}

#[derive(Debug, Default)]
pub struct TimelineView {
    /// First row that is visible
    row: usize,
    copied_ms: Option<f64>,
}

/// Places of everything on the timeline in this frame, in px of the window.
struct Plan {
    area: Rect,
    /// Height of a row
    row: f32,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    from: f64,
    to: f64,
    /// Px per beat
    scale: f32,
    lanes: [Lanes; 3],
    first_rows: [usize; 3],
    row_counts: [usize; 3],
    scrolled: usize,
}

impl Plan {
    fn rows(&self) -> usize {
        self.row_counts.iter().sum()
    }

    fn visible_rows(&self) -> usize {
        ((self.bottom - self.top) / self.row).floor() as usize
    }

    fn max_scroll(&self) -> usize {
        (self.rows() + SPARE_ROWS).saturating_sub(self.visible_rows())
    }

    fn x(&self, beat: f64) -> f32 {
        self.left + (beat - self.from) as f32 * self.scale
    }

    fn row_top(&self, row: usize) -> f32 {
        self.top + self.row * (row as f32 - self.scrolled as f32)
    }

    fn y(&self, kind: Kind, lane: usize) -> f32 {
        self.row_top(self.first_rows[kind as usize] + lane) + self.row / 2.0
    }

    fn kind_at(&self, y: f32) -> Option<Kind> {
        let row = ((y - self.top) / self.row).floor() + self.scrolled as f32;
        KINDS.into_iter().find(|kind| {
            let first = self.first_rows[*kind as usize] as f32;
            row >= first && row < first + self.row_counts[*kind as usize] as f32
        })
    }

    fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    /// Index and place of every element of a kind that may be visible.
    fn spots<'a, T: OnBeat>(&'a self, kind: Kind, items: &'a [T]) -> impl Iterator<Item = (usize, f32, f32)> + 'a {
        let lanes = &self.lanes[kind as usize];
        let count = if self.row_counts[kind as usize] == 0 { 0 } else { lanes.lanes.len() };
        (0..count).map(move |i| {
            let index = lanes.start + i;
            (index, self.x(items[index].beat()), self.y(kind, lanes.lanes[i]))
        })
    }
}

impl Editor {
    /// Beats that fit on the timeline.
    fn span(&self, layout: &Layout) -> f64 {
        let w = f64::from(layout.nav.w);
        17.0 * self.zoom * (f64::from(layout.right) / 1.01 - w / 10.0) / (w / 1.01 - w / 10.0)
    }

    fn plan(&self, layout: &Layout, scene: &Scene) -> Plan {
        let area = Rect::new(0.0, layout.timeline.y, layout.right, layout.timeline.h * 26.0 / 27.0);
        let h = area.h;
        let (left, right) = (layout.nav.w / 10.0, layout.right / 1.01);
        let beats = scene.timing.beat_at(self.song.at_ms());
        let from = to_precision(beats - self.zoom, 10);
        let to = to_precision(beats - self.zoom + self.span(layout), 10);
        let scale = (right - left) / (to - from) as f32;
        let row = h / ROWS;
        let threshold = f64::from(2.0 * row / (3.0 * scale));
        let lanes = [
            assign_lanes(&scene.pattern.notes, from, to, threshold),
            assign_lanes(&scene.pattern.bullets, from, to, threshold),
            assign_lanes(&scene.pattern.triggers, from, to, threshold * 1.5),
        ];
        let row_counts = KINDS.map(|kind| if self.is_shown(kind) { lanes[kind as usize].count } else { 0 });
        let first_rows = [0, row_counts[0], row_counts[0] + row_counts[1]];
        let (top, bottom) = (area.y + h / 6.0, area.y + h / 1.1);
        let mut plan =
            Plan { area, row, left, right, top, bottom, from, to, scale, lanes, first_rows, row_counts, scrolled: 0 };
        plan.scrolled = self.timeline.row.min(plan.max_scroll());
        plan
    }

    /// The plan of the chart as it is now.
    fn plan_now(&self, layout: &Layout) -> Plan {
        self.plan(layout, &Scene::new(&self.doc, None))
    }

    fn bars(&self, plan: &Plan) -> [Option<ScrollBar>; 2] {
        let size = plan.area.h / 45.0;
        let songs = self.doc.timing().beat_at(self.song.duration_ms()).max(0.0);
        let time = (songs > 0.0).then(|| {
            let track = Rect::new(plan.left, plan.bottom - size * 1.5, plan.right - plan.left, size);
            let span = plan.to - plan.from;
            let length = (track.w * (span / (songs + span)).min(1.0) as f32).max(size * 2.0);
            let share = (self.doc.timing().beat_at(self.song.at_ms()) / songs).clamp(0.0, 1.0) as f32;
            let thumb = Rect::new(track.x + (track.w - length) * share, track.y, length, size);
            ScrollBar { track, thumb, max: songs }
        });
        let rows = (plan.max_scroll() > 0).then(|| {
            let x = (plan.right + plan.area.right()) / 2.0 - size / 2.0;
            let track = Rect::new(x, plan.top, size, plan.bottom - plan.top);
            let visible = plan.visible_rows() as f32;
            let length = (track.h * visible / (visible + plan.max_scroll() as f32)).max(size * 2.0);
            let share = plan.scrolled as f32 / plan.max_scroll() as f32;
            let thumb = Rect::new(x, track.y + (track.h - length) * share, size, length);
            ScrollBar { track, thumb, max: plan.max_scroll() as f64 }
        });
        [time, rows]
    }

    /* ---- Pointer ------------------------------------------------------------------ */

    pub(super) fn on_timeline(&self, _game: &Game, layout: &Layout) -> Vec<(Spot, f32, f32)> {
        let plan = self.plan_now(layout);
        let pattern = self.doc.pattern();
        let notes = plan.spots(Kind::Note, &pattern.notes).map(|(index, x, y)| (Kind::Note, index, x, y));
        let bullets = plan.spots(Kind::Bullet, &pattern.bullets).map(|(index, x, y)| (Kind::Bullet, index, x, y));
        let triggers = plan.spots(Kind::Trigger, &pattern.triggers).map(|(index, x, y)| (Kind::Trigger, index, x, y));
        notes
            .chain(bullets)
            .chain(triggers)
            .filter(|(.., x, y)| plan.holds(*x, *y))
            .map(|(kind, index, x, y)| (Spot { kind, index }, x, y))
            .collect()
    }

    pub(super) fn find_in_time(&self, game: &Game, layout: &Layout, px: f32, py: f32) -> Option<Spot> {
        let radius = layout.timeline.h * 26.0 / 27.0 / ROWS / 3.0;
        let found = self.on_timeline(game, layout).into_iter().find(|(_, x, y)| (px - x).hypot(py - y) <= radius);
        found.map(|(spot, ..)| spot)
    }

    pub(super) fn is_in_rows(&self, game: &Game, layout: &Layout) -> bool {
        let plan = self.plan_now(layout);
        game.ui.pointer.is_some_and(|(x, y)| x > plan.left && y > plan.top)
    }

    /// Beat under the pointer, on a line of the grid when the magnet is on.
    pub(super) fn pointed_beat(&self, game: &Game, layout: &Layout) -> Option<f64> {
        let plan = self.plan_now(layout);
        let (x, y) = game.ui.pointer?;
        if x <= plan.left || x >= plan.right || !layout.timeline.contains(x, y) {
            return None;
        }
        let beat = to_precision((plan.from + f64::from((x - plan.left) / plan.scale)).max(0.0), 10);
        let split = f64::from(self.split);
        Some(if self.has_magnet { (beat * split).round() / split } else { beat })
    }

    pub(super) fn add_in_time(&mut self, game: &Game, layout: &Layout) {
        let plan = self.plan_now(layout);
        let Some((_, y)) = game.ui.pointer.filter(|(x, y)| plan.holds(*x, *y)) else { return };
        let (Some(beat), Some(kind)) = (self.pointed_beat(game, layout), plan.kind_at(y)) else { return };
        self.add(match kind {
            Kind::Note => new_note(beat, self.note_kind, 0.0, 0.0),
            Kind::Bullet => new_bullet(beat, true, 0.0),
            Kind::Trigger => new_trigger(beat, &self.doc.pattern().information),
        });
    }

    fn time_text_area(layout: &Layout) -> Rect {
        let h = layout.timeline.h * 26.0 / 27.0;
        Rect::new(layout.nav.w / 20.0, layout.timeline.y, layout.nav.w / 20.0, h / 6.0)
    }

    /// Scrollbars and the clock. Returns whether the press is used up.
    pub(super) fn press_timeline(&mut self, game: &mut Game, layout: &Layout) -> bool {
        let Some((x, y)) = game.ui.pointer else { return true };
        let plan = self.plan_now(layout);
        for (bar, place) in [Bar::Time, Bar::Rows].into_iter().zip(self.bars(&plan)) {
            let Some(place) = place.filter(|place| reach(bar, place.track).contains(x, y)) else { continue };
            let (at, thumb, length) = match bar {
                Bar::Time => (x, place.thumb.x, place.thumb.w),
                Bar::Rows => (y, place.thumb.y, place.thumb.h),
            };
            let is_on_thumb = at >= thumb && at <= thumb + length;
            self.held = Some(Held::Bar { bar, grab: if is_on_thumb { at - thumb } else { length / 2.0 } });
            return true;
        }
        if x < layout.nav.w / 10.0 && y < plan.top {
            let beats = self.beats().to_string();
            if game.write_clipboard(&beats) {
                self.timeline.copied_ms = Some(game.now);
            } else {
                self.toast(game, ToastKind::Error, "editor_toast_copy_failed", "editor_toast_error");
            }
            return true;
        }
        false
    }

    pub(super) fn drag_bar(&mut self, game: &mut Game, layout: &Layout, bar: Bar, grab: f32) {
        let plan = self.plan_now(layout);
        let [time, rows] = self.bars(&plan);
        let Some(place) = (if bar == Bar::Time { time } else { rows }) else { return };
        let Some((x, y)) = game.ui.pointer else { return };
        let (at, start, length) = match bar {
            Bar::Time => (x, place.track.x, place.track.w - place.thumb.w),
            Bar::Rows => (y, place.track.y, place.track.h - place.thumb.h),
        };
        let position = f64::from(((at - grab - start) / length.max(1.0)).clamp(0.0, 1.0)) * place.max;
        match bar {
            Bar::Time => {
                let split = f64::from(self.split);
                self.seek_to(game, ((position * split).round() / split).min(place.max));
            }
            Bar::Rows => self.timeline.row = position.round() as usize,
        }
    }

    /* ---- Moving around -------------------------------------------------------------- */

    pub(super) fn seek_to(&mut self, game: &mut Game, beat: f64) {
        let ms = self.doc.timing().ms_at(beat);
        self.song.seek(game, ms);
    }

    pub(super) fn step_time(&mut self, game: &mut Game, is_forward: bool, split: u32) {
        let beats = self.doc.timing().beat_at(self.song.at_ms());
        let beat = next_line(beats, f64::from(split), is_forward, 1e-9);
        self.seek_to(game, to_precision(beat, 15));
    }

    pub(super) fn step_rows(&mut self, layout: &Layout, is_down: bool) {
        let plan = self.plan_now(layout);
        let row = if is_down { plan.scrolled + 1 } else { plan.scrolled.saturating_sub(1) };
        self.timeline.row = row.min(plan.max_scroll());
    }

    pub(super) fn show_first_row(&mut self) {
        self.timeline.row = 0;
    }

    /// The wheel moves through the song, with Shift through the rows, and with Ctrl it zooms.
    pub(super) fn turn_wheel(&mut self, game: &mut Game, layout: &Layout) {
        let notches = game.take_turn(layout.timeline);
        if notches != 0.0 {
            let is_up = notches > 0.0;
            if game.ui.is_shift_down {
                self.step_rows(layout, !is_up);
            } else if game.ui.is_ctrl_down {
                self.step_zoom(is_up);
            } else {
                self.step_time(game, is_up, self.split);
            }
        } else if game.ui.is_shift_down && game.ui.wheel != 0.0 && !game.dialog.is_open() {
            let is_up = (game.ui.wheel > 0.0) != (game.settings.input.wheel_reverse != 0);
            game.ui.wheel = 0.0;
            game.step_volume(is_up);
        }
    }

    pub(super) fn step_zoom(&mut self, is_in: bool) {
        self.zoom = to_precision(if is_in { self.zoom * 0.9 } else { self.zoom / 0.9 }, 3);
    }

    /* ---- Drawing ------------------------------------------------------------------------ */

    pub(super) fn draw_timeline(&mut self, game: &mut Game, layout: &Layout, skin: &Skin) {
        let px = game.u.px(1.0).max(1.0);
        let shown = self.doc.shown();
        let scene = Scene::new(&self.doc, shown.as_ref());
        let plan = self.plan(layout, &scene);
        let Plan { area, left, right, top, bottom, .. } = plan;
        let (wide, tall) = (right - left, bottom - top);
        let h = area.h;

        game.canvas.shadow(layout.timeline, 0.0, 5.0 * px, Color::rgb(0x414141).alpha(0.1));
        game.canvas.rect(layout.timeline, WHITE);
        let rows = Rect::new(left, top, wide, tall);
        game.canvas.save();
        game.canvas.clip(rows);
        self.draw_grid(&mut game.canvas, &plan, px);
        let links = self.draw_elements(game, &plan, &scene, skin);
        draw_links(&mut game.canvas, &links, plan.row / 3.0, px);
        game.canvas.restore();

        if self.mode == Mode::Add && self.place(game, layout) == Place::Timeline {
            self.draw_time_addition(game, layout);
        }

        /* ---- Labels ------------------------------------------------------------------ */

        let x = layout.nav.w / 80.0;
        game.canvas.save();
        game.canvas.clip(Rect::new(0.0, top, left, tall));
        let size = plan.row * 0.64;
        let style = Style::new(Family::Montserrat, 400, size, Color::rgb(0x111111)).baseline(Baseline::Middle);
        for (kind, name) in KINDS.into_iter().zip(["Note", "Bullet", "Trigger"]) {
            if plan.row_counts[kind as usize] == 0 {
                continue;
            }
            let (y, icon) = (plan.y(kind, 0), plan.row / 3.0);
            if plan.first_rows[kind as usize] > 0 {
                let line = Rect::new(x / 2.0, y - plan.row / 2.0, left - x / 2.0, px);
                game.canvas.rect(line, Color::rgb(0xD4D4D4));
            }
            match kind {
                Kind::Note => game.canvas.circle(x, y, icon / 2.0, skin.notes[0].fill.first()),
                Kind::Bullet => diamond(&mut game.canvas, x, y, icon * 0.6, BULLET_INK),
                Kind::Trigger => {
                    game.canvas.round_rect(Rect::centered(x, y, icon, icon), icon * 0.22, TRIGGER_INK);
                }
            }
            game.fonts.draw(&mut game.canvas, name, x * 1.2 + plan.row / 6.0, y + plan.row / 18.0, &style);
        }
        game.canvas.restore();

        self.draw_ruler(game, &plan, px);
        self.draw_clock(game, layout, &plan);

        /* ---- Lines and bars --------------------------------------------------------------- */

        let line = |canvas: &mut Canvas, x: f32, ink: Color| {
            if x >= left && x <= right {
                canvas.rect(Rect::new(x - px, top, px * 2.0, tall), ink);
            }
        };
        line(&mut game.canvas, left + plan.scale * self.zoom as f32, RED);
        if self.song.is_playing() {
            let ms = self.song.at_ms() - self.lag_ms(game);
            line(&mut game.canvas, plan.x(scene.timing.beat_at(ms)), BLUE);
        }
        for (bar, place) in [Bar::Time, Bar::Rows].into_iter().zip(self.bars(&plan)) {
            let Some(place) = place else { continue };
            let is_active = matches!(&self.held, Some(Held::Bar { bar: held, .. }) if *held == bar)
                || self.held.is_none() && game.ui.is_over(reach(bar, place.track));
            let radius = place.track.w.min(place.track.h) / 2.0;
            game.canvas.round_rect(place.track, radius, Color::rgb(0).alpha(0.05));
            let ink = Color::rgb(if is_active { 0x999999 } else { 0xCCCCCC });
            game.canvas.round_rect(place.thumb, radius, ink);
        }
        if let Some(Held::Marquee { area: Area::Timeline, from, to, .. }) = &self.held {
            draw_marquee(game, *from, *to, 0.1);
        }
        self.draw_hints(game, &plan, layout, h);
    }

    fn draw_grid(&self, canvas: &mut Canvas, plan: &Plan, px: f32) {
        let Plan { left, right, top, bottom, .. } = *plan;
        let (wide, tall) = (right - left, bottom - top);
        canvas.rect(Rect::new(left, top, wide, tall), Color::rgb(0xF3F3F3));
        for row in 0..plan.rows() {
            let y = plan.row_top(row);
            if row % 2 == 1 {
                canvas.rect(Rect::new(left, y, wide, plan.row), Color::rgb(0).alpha(0.025));
            }
            if row > 0 && plan.first_rows.contains(&row) {
                canvas.rect(Rect::new(left, y, wide, px), Color::rgb(0xD4D4D4));
            }
        }
        for beat in plan.from.floor().max(0.0) as i64..=plan.to.max(0.0) as i64 {
            for part in 0..self.split {
                let is_beat = part == 0;
                let gap = if is_beat { plan.scale } else { plan.scale / self.split as f32 };
                if gap < px * if is_beat { BEAT_GAP } else { SPLIT_GAP } {
                    continue;
                }
                let x = plan.x(beat as f64 + f64::from(part) / f64::from(self.split));
                canvas.rect(Rect::new(x, top, px, tall), Color::rgb(0).alpha(if is_beat { 0.12 } else { 0.05 }));
            }
        }
        let outside = Color::rgb(0).alpha(0.06);
        if plan.from < 0.0 {
            canvas.rect(Rect::new(left, top, plan.x(0.0).min(right) - left, tall), outside);
        }
        let end = self.doc.timing().beat_at(self.song.duration_ms());
        if self.song.is_loaded() && end < plan.to {
            let x = plan.x(end).max(left);
            canvas.rect(Rect::new(x, top, right - x, tall), outside);
            canvas.rect(Rect::new(x, top, px, tall), Color::rgb(0xAAAAAA));
        }
    }

    /// Returns the lines from destroy triggers to their bullets.
    fn draw_elements(&self, game: &mut Game, plan: &Plan, scene: &Scene, skin: &Skin) -> Vec<Link> {
        let radius = plan.row / 3.0;
        let px = game.u.px(1.0).max(1.0);
        let (canvas, fonts) = (&mut game.canvas, &mut game.fonts);
        let pattern = scene.pattern;
        let mark = |kind: Kind, i: usize| {
            let id: Id = scene.id(kind, i);
            let index = scene.index(kind, i);
            if self.is_marked(id) {
                Some(SELECTED)
            } else if self.pointed == Some(Spot { kind, index }) {
                Some(Color::rgb(0).alpha(0.35))
            } else {
                None
            }
        };
        let outline = (radius / 5.0).max(1.5 * px);
        let is_visible = |x: f32, length: f32| x + length + radius * 2.0 >= plan.left && x - radius * 2.0 <= plan.right;
        let bar = |canvas: &mut Canvas, x: f32, y: f32, beats: f64, ink: Color| {
            let length = beats as f32 * plan.scale;
            if length > 0.0 {
                let rect = Rect::new(x, y - radius * 0.45, length, radius * 0.9);
                canvas.round_rect(rect, radius * 0.45, ink.alpha(0.35));
            }
            length
        };

        for (i, x, y) in plan.spots(Kind::Note, &pattern.notes) {
            let note = &pattern.notes[i];
            let fill = &skin.notes[note.kind.clamp(0, 2) as usize].fill;
            let length = bar(canvas, x, y, note.span(), fill.first());
            if !is_visible(x, length) {
                continue;
            }
            canvas.save();
            canvas.translate(x, y);
            canvas.circle(0.0, 0.0, radius, fill.paint(radius));
            if let Some(ink) = mark(Kind::Note, i) {
                canvas.ring(0.0, 0.0, radius, outline, ink);
            }
            canvas.restore();
        }
        for (i, x, y) in plan.spots(Kind::Bullet, &pattern.bullets).filter(|(_, x, _)| is_visible(*x, 0.0)) {
            diamond(canvas, x, y, radius, BULLET_INK);
            if let Some(ink) = mark(Kind::Bullet, i) {
                let corners = [(x, y - radius), (x + radius, y), (x, y + radius), (x - radius, y)];
                for (i, from) in corners.iter().enumerate() {
                    canvas.line(*from, corners[(i + 1) % 4], outline, true, ink);
                }
            }
        }
        for (i, x, y) in plan.spots(Kind::Trigger, &pattern.triggers) {
            let trigger = &pattern.triggers[i];
            let (letters, ink) = trigger_look(trigger.kind);
            let length = bar(canvas, x, y, if duration_of(trigger.kind) { trigger.duration } else { 0.0 }, ink);
            if !is_visible(x, length) {
                continue;
            }
            let rect = Rect::centered(x, y, radius * if letters.len() > 1 { 3.0 } else { 2.2 }, radius * 2.2);
            canvas.round_rect(rect, radius * 0.5, ink);
            let style = Style::new(Family::Montserrat, 700, radius * 1.35, WHITE).center().baseline(Baseline::Middle);
            fonts.draw(canvas, letters, x, y + radius * 0.05, &style);
            if let Some(ink) = mark(Kind::Trigger, i) {
                canvas.stroke_round_rect(rect, radius * 0.5, outline, ink);
            }
        }
        self.links(plan, scene, &|kind, i| mark(kind, i).is_some())
    }

    fn links(&self, plan: &Plan, scene: &Scene, is_marked: &dyn Fn(Kind, usize) -> bool) -> Vec<Link> {
        if !self.is_shown(Kind::Bullet) || !self.is_shown(Kind::Trigger) {
            return Vec::new();
        }
        let bullets: Vec<_> = plan.spots(Kind::Bullet, &scene.pattern.bullets).collect();
        let triggers = plan.spots(Kind::Trigger, &scene.pattern.triggers);
        triggers
            .filter(|(i, ..)| scene.pattern.triggers[*i].kind == TRIGGER_REMOVE_BULLET)
            .filter_map(|(i, x, y)| {
                let num = scene.pattern.triggers[i].num;
                let (bullet, bx, by) =
                    bullets.iter().find(|(b, ..)| scene.index(Kind::Bullet, *b) as f64 == num).copied()?;
                (is_marked(Kind::Trigger, i) || is_marked(Kind::Bullet, bullet)).then_some(((x, y), (bx, by)))
            })
            .collect()
    }

    fn draw_ruler(&self, game: &mut Game, plan: &Plan, px: f32) {
        let h = plan.area.h;
        let style =
            Style::new(Family::Montserrat, 400, h / 16.0, Color::rgb(0x777777)).center().baseline(Baseline::Bottom);
        let y = plan.area.y + h / 6.0 / 1.3;
        let widest = game.fonts.measure(&format!("{:.0}", plan.to), &style) + style.size;
        let every = (widest / plan.scale).ceil().max(1.0) as i64;
        for beat in plan.from.floor().max(0.0) as i64..=plan.to.max(0.0) as i64 {
            let x = plan.x(beat as f64);
            if x >= plan.left && x <= plan.right && beat % every == 0 {
                game.fonts.draw(&mut game.canvas, &beat.to_string(), x, y, &style);
            }
            for part in 0..self.split {
                let is_beat = part == 0;
                let gap = if is_beat { plan.scale } else { plan.scale / self.split as f32 };
                let x = plan.x(beat as f64 + f64::from(part) / f64::from(self.split));
                if x < plan.left || x > plan.right || gap < px * 3.0 {
                    continue;
                }
                let (length, ink) = if is_beat { (10.0, INK) } else { (5.0, Color::rgb(0x999999)) };
                game.canvas.rect(Rect::new(x, plan.top - length * px, px, length * px), ink);
            }
        }
    }

    fn draw_clock(&self, game: &mut Game, layout: &Layout, plan: &Plan) {
        let seconds = self.song.at_ms() / 1000.0;
        let text = format!("{}:{:05.2}", (seconds / 60.0).floor(), seconds % 60.0);
        let h = plan.area.h;
        let style = Style::new(Family::Montserrat, 400, h / 14.0, BLUE).baseline(Baseline::Middle);
        let ratio = layout.timeline.h / layout.nav.w;
        let size = match ratio {
            0.17..=0.18 => h / 19.0,
            0.155..0.17 => h / 16.5,
            _ => style.size,
        };
        let (x, style) = if ratio <= 0.18 { (plan.left, style.right()) } else { (layout.nav.w / 80.0, style) };
        game.fonts.draw(&mut game.canvas, &text, x, plan.area.y + h / 6.0 / 1.7, &style.size(size));
        if game.ui.is_over(Self::time_text_area(layout)) {
            game.pointer = Pointer::Hand;
        }
    }

    fn draw_hints(&self, game: &mut Game, plan: &Plan, layout: &Layout, h: f32) {
        let y = plan.bottom + game.u.px(5.0);
        let style = Style::new(Family::Montserrat, 400, h / 15.0, INK).baseline(Baseline::Top);
        let is_wide = layout.nav.w / h >= 4.9;
        let is_copied = self.timeline.copied_ms.is_some_and(|at| game.now - at < COPIED_MS);
        let keys = match (game.ui.is_shift_down, game.ui.is_ctrl_down) {
            (true, true) => Some("Shift : ON, Ctrl : ON"),
            (true, false) => Some("Shift : ON"),
            (false, true) => Some("Ctrl : ON"),
            (false, false) => None,
        };
        let (left, ink) = match keys {
            _ if is_copied => (game.lang.get("copied"), WARNING),
            Some(keys) => (keys, WARNING),
            None => (game.lang.get("time_alert"), INK),
        };
        let left = left.to_owned();
        game.fonts.draw(&mut game.canvas, &left, plan.left, y, &style.color(ink));

        let count = self.doc.selected_count();
        let right = if self.song.is_playing() && is_wide && !self.is_panel_open {
            game.lang.get("sync_alert").to_owned()
        } else if count > 0 {
            format!("{count} selected")
        } else {
            return;
        };
        game.fonts.draw(&mut game.canvas, &right, plan.right, y, &style.right());
    }

    /// Where a click would add an element.
    fn draw_time_addition(&self, game: &mut Game, layout: &Layout) {
        let plan = self.plan_now(layout);
        let Some((_, y)) = game.ui.pointer.filter(|(x, y)| plan.holds(*x, *y)) else { return };
        let (Some(beat), Some(kind)) = (self.pointed_beat(game, layout), plan.kind_at(y)) else { return };
        let radius = plan.row / 3.0;
        let row = ((y - plan.top) / plan.row).floor();
        let (x, y) = (plan.x(beat), plan.top + plan.row * (row + 0.5));
        if x < plan.left {
            return;
        }
        match kind {
            Kind::Note => game.canvas.circle(x, y, radius, YELLOW),
            Kind::Bullet => diamond(&mut game.canvas, x, y, radius, YELLOW),
            Kind::Trigger => {
                game.canvas.round_rect(Rect::centered(x, y, radius * 2.2, radius * 2.2), radius * 0.5, YELLOW);
            }
        }
    }
}

/// A bar is easier to hit than it looks.
fn reach(bar: Bar, track: Rect) -> Rect {
    match bar {
        Bar::Time => track.inset(0.0, -track.h),
        Bar::Rows => track.inset(-track.w, 0.0),
    }
}

fn diamond(canvas: &mut Canvas, x: f32, y: f32, radius: f32, ink: Color) {
    let side = radius * std::f32::consts::SQRT_2;
    canvas.save();
    canvas.translate(x, y);
    canvas.rotate(std::f32::consts::FRAC_PI_4);
    canvas.rect(Rect::centered(0.0, 0.0, side, side), ink);
    canvas.restore();
}

fn draw_links(canvas: &mut Canvas, links: &[Link], radius: f32, px: f32) {
    let ink = Color::rgb(0xE8604C).alpha(0.85);
    for (from, to) in links {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy).max(1.0);
        let mut at = 0.0;
        while at < length {
            let end = (at + 4.0 * px).min(length);
            let point = |t: f32| (from.0 + dx / length * t, from.1 + dy / length * t);
            canvas.line(point(at), point(end), 1.5 * px, false, ink);
            at += 7.0 * px;
        }
        canvas.ring(to.0, to.1, radius * 1.45, 1.5 * px, ink);
    }
}
