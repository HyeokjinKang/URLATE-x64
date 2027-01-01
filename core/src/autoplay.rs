//! Auto play: moves the cursor between notes around the bullets. Mirrors public/modules/autoplay.js.

use crate::motion::{Point, bullet_pos};
use crate::pattern::{Pattern, Timing, lower_bound, upper_bound};
use crate::play::{BULLET_LIFE_BEATS, Key, Moment, Play};
use crate::rules::{ease_out_cubic, hold_tick_count};
use std::collections::BTreeMap;
use std::f64::consts::PI;

const SAMPLE_MS: f64 = 8.0;
const HORIZON_MS: f64 = 3000.0;
const REPLAN_MS: f64 = 400.0;
const LEAD_MS: f64 = 35.0;
const REACTION_MS: f64 = 150.0;
const DIRECTIONS: usize = 16;
const RINGS: usize = 12;
const BENDS: [f64; 7] = [0.0, 0.2, -0.2, 0.45, -0.45, 0.8, -0.8];
const WAYPOINT_RADII: [f64; 3] = [3.0, 5.0, 8.0];
const WAYPOINT_ANGLES: usize = 8;

/// Hit radii in x units.
const BULLET_RADIUS: f64 = 200.0 / 80.0;
const NOTE_RADIUS: f64 = 200.0 / 40.0;

/// What the planner sees of the chart.
struct Scene<'a> {
    pattern: &'a Pattern,
    timing: &'a Timing,
    rate: f64,
    cursor: Point,
    is_gone: &'a dyn Fn(usize) -> bool,
}

impl Scene<'_> {
    fn bullets_at(&self, beats: f64) -> Vec<Point> {
        let bullets = &self.pattern.bullets;
        let start = lower_bound(bullets, beats - BULLET_LIFE_BEATS);
        (start..upper_bound(bullets, beats))
            .filter(|i| !(self.is_gone)(*i))
            .map(|i| bullet_pos(&bullets[i], beats, self.timing))
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
struct Target {
    index: usize,
    at: Point,
    beat: f64,
}

#[derive(Debug, Clone, Copy)]
struct Leg {
    from: Point,
    to: Point,
    start: f64,
    end: f64,
    bend: f64,
}

#[derive(Debug, Clone)]
struct Route {
    origin: Point,
    legs: Vec<Leg>,
    aspect: f64,
}

impl Route {
    fn at(&self, t: f64) -> Point {
        let mut p = self.origin;
        for leg in &self.legs {
            if t < leg.start {
                return p;
            }
            if t < leg.end {
                let px = leg.to.x - leg.from.x;
                let py = (leg.to.y - leg.from.y) * self.aspect;
                let length = px.hypot(py);
                let length = if length == 0.0 { 1.0 } else { length };
                let e = ease_out_cubic((t - leg.start) / (leg.end - leg.start));
                let off = leg.bend * (PI * e).sin();
                return Point {
                    x: leg.from.x + (leg.to.x - leg.from.x) * e - (py / length) * off,
                    y: leg.from.y + (leg.to.y - leg.from.y) * e + ((px / length) * off) / self.aspect,
                }
                .clamped();
            }
            p = leg.to;
        }
        p
    }
}

struct Candidate {
    route: Route,
    cost: f64,
    fail_at: Option<f64>,
}

struct Plan {
    target: Option<usize>,
    route: Route,
    check_at: f64,
}

struct Planner {
    plan: Option<Plan>,
    last: Option<Point>,
    aspect: f64,
}

impl Planner {
    fn distance_sq(&self, a: Point, b: Point) -> f64 {
        let dx = a.x - b.x;
        let dy = (a.y - b.y) * self.aspect;
        dx * dx + dy * dy
    }

    fn nearest_sq(&self, point: Point, list: &[Point]) -> f64 {
        list.iter().map(|b| self.distance_sq(point, *b)).fold(f64::INFINITY, f64::min)
    }

    fn in_note(&self, point: Point, note: Point) -> bool {
        self.distance_sq(point, note) <= (NOTE_RADIUS * 0.9).powi(2)
    }

    fn next(&mut self, scene: &Scene, beats: f64, target: Option<Target>, due: bool) -> Point {
        let now = scene.timing.ms_at(beats);
        let cursor = scene.cursor;
        let moved = self.last.is_none_or(|last| self.distance_sq(last, cursor) > 0.01);
        let index = target.map(|t| t.index);
        let stale = self.plan.as_ref().is_none_or(|p| p.target != index || now >= p.check_at);
        if stale || moved {
            self.plan = Some(self.make_plan(scene, now, cursor, target));
        }

        let mut point = self.plan.as_ref().map_or(cursor, |p| p.route.at(now));
        let anchor = target.filter(|_| due).map(|t| t.at);
        if let Some(at) = anchor
            && !self.in_note(point, at)
        {
            point = at;
        }
        point = self.escape(point, &scene.bullets_at(beats), anchor);
        self.last = Some(point);
        point
    }

    /* ---- Planning ---------------------------------------------------------- */

    fn make_plan(&self, scene: &Scene, now: f64, start: Point, target: Option<Target>) -> Plan {
        let Scene { rate, timing, .. } = *scene;
        let goal = target.map_or(start, |t| t.at);
        let end = target.map_or(now + HORIZON_MS * rate, |t| timing.ms_at(t.beat).max(now));
        let horizon = end.min(now + HORIZON_MS * rate);

        let mut times = Vec::new();
        let mut t = now;
        while t < horizon {
            times.push(t);
            t += SAMPLE_MS * rate;
        }
        times.push(horizon);

        let margin = (self.distance_sq(start, goal).sqrt() * 0.8).max(BULLET_RADIUS * 8.0) + BULLET_RADIUS * 4.0;
        let margin_y = margin / self.aspect;
        let near = |b: &Point| {
            b.x >= start.x.min(goal.x) - margin
                && b.x <= start.x.max(goal.x) + margin
                && b.y >= start.y.min(goal.y) - margin_y
                && b.y <= start.y.max(goal.y) + margin_y
        };
        let bullets: Vec<Vec<Point>> = times
            .iter()
            .map(|t| {
                let mut list = scene.bullets_at(timing.beat_at(*t));
                list.retain(near);
                list
            })
            .collect();

        let mut best: Option<Candidate> = None;
        for (route, penalty) in self.candidates(start, goal, now, end, rate) {
            let Some(result) = self.evaluate(route, penalty, &times, &bullets, best.as_ref()) else { continue };
            if best.as_ref().is_none_or(|b| is_better(&result, b)) {
                best = Some(result);
            }
        }
        let best = best.unwrap_or(Candidate { route: self.route(start, vec![]), cost: 0.0, fail_at: Some(now) });
        let check_at = match best.fail_at {
            Some(fail_at) => (fail_at - REPLAN_MS * rate).max(now + (REPLAN_MS / 2.0) * rate),
            None if horizon < end || target.is_none() => horizon - REPLAN_MS * rate,
            None => f64::INFINITY,
        };
        Plan { target: target.map(|t| t.index), route: best.route, check_at }
    }

    fn route(&self, origin: Point, legs: Vec<Leg>) -> Route {
        Route { origin, legs, aspect: self.aspect }
    }

    fn candidates(&self, start: Point, goal: Point, now: f64, end: f64, rate: f64) -> Vec<(Route, f64)> {
        let mut list = Vec::new();
        let span = end - now;
        let arrive = end - (LEAD_MS * rate).min(span * 0.3);
        let length = self.distance_sq(start, goal).sqrt();
        let reach = length.max(BULLET_RADIUS * 4.0);
        let base = self.duration(start, goal, rate);

        let react = (REACTION_MS * rate).min(span * 0.2);
        let room = (arrive - now - react).max(0.0);
        let durations = [(room, 0.0), ((base * 1.5).min(room), 0.05), (base.min(room), 0.1)];
        for delay in [0.0, 0.25, 0.5, 1.0] {
            for (duration, pace) in durations {
                let from = now + react + (room - duration) * delay;
                for bend in BENDS {
                    let leg = Leg { from: start, to: goal, start: from, end: from + duration, bend: bend * reach };
                    list.push((self.route(start, vec![leg]), bend.abs() * 0.6 + delay * 0.4 + pace));
                }
            }
        }

        for center in [goal, start] {
            for radius in WAYPOINT_RADII {
                for a in 0..WAYPOINT_ANGLES {
                    let angle = (a as f64 / WAYPOINT_ANGLES as f64) * PI * 2.0;
                    let way = Point {
                        x: center.x + angle.cos() * radius * BULLET_RADIUS,
                        y: center.y + (angle.sin() * radius * BULLET_RADIUS) / self.aspect,
                    }
                    .clamped();
                    self.detours(start, way, goal, now, arrive, rate, length, &mut list);
                }
            }
        }
        list
    }

    #[allow(clippy::too_many_arguments)]
    fn detours(
        &self,
        start: Point,
        way: Point,
        goal: Point,
        now: f64,
        arrive: f64,
        rate: f64,
        length: f64,
        list: &mut Vec<(Route, f64)>,
    ) {
        let d1 = self.duration(start, way, rate);
        let d2 = self.duration(way, goal, rate);
        let path = self.distance_sq(start, way).sqrt() + self.distance_sq(way, goal).sqrt();
        let detour = (path - length) / (BULLET_RADIUS * 80.0);
        let room = arrive - now;
        let k = if d1 + d2 > room { room / (d1 + d2) } else { 1.0 };
        let second = arrive - d2 * k;
        for leave_late in [false, true] {
            let first =
                if leave_late { now.max(second - d1 * k) } else { (now + REACTION_MS * rate).min(second - d1 * k) };
            let legs = vec![
                Leg { from: start, to: way, start: first, end: first + d1 * k, bend: 0.0 },
                Leg { from: way, to: goal, start: second, end: arrive, bend: 0.0 },
            ];
            list.push((self.route(start, legs), 0.8 + detour + if leave_late { 0.0 } else { 0.05 }));
        }
    }

    fn evaluate(
        &self,
        route: Route,
        penalty: f64,
        times: &[f64],
        bullets: &[Vec<Point>],
        best: Option<&Candidate>,
    ) -> Option<Candidate> {
        let hard_sq = (BULLET_RADIUS * 1.3).powi(2);
        let safe = BULLET_RADIUS * 3.5;
        let limit = best.filter(|b| b.fail_at.is_none()).map_or(f64::INFINITY, |b| b.cost);
        let mut cost = penalty;
        for (t, list) in times.iter().zip(bullets) {
            let d2 = self.nearest_sq(route.at(*t), list);
            if d2 <= hard_sq {
                return Some(Candidate { route, cost, fail_at: Some(*t) });
            }
            if d2 < safe * safe {
                cost += ((safe - d2.sqrt()) / safe).powi(2) * 0.05;
            }
            if cost >= limit {
                return None;
            }
        }
        Some(Candidate { route, cost, fail_at: None })
    }

    fn duration(&self, from: Point, to: Point, rate: f64) -> f64 {
        let d = self.distance_sq(from, to).sqrt() / (BULLET_RADIUS * 80.0);
        if d < 0.002 { 0.0 } else { (120.0 + 380.0 * d.sqrt()) * rate }
    }

    /* ---- Fallback ---------------------------------------------------------- */

    fn escape(&self, point: Point, bullets: &[Point], note: Option<Point>) -> Point {
        let hard_sq = (BULLET_RADIUS * 1.15).powi(2);
        if self.nearest_sq(point, bullets) > hard_sq {
            return point;
        }
        let limit = if note.is_some() { NOTE_RADIUS * 0.9 } else { f64::INFINITY };
        let center = note.unwrap_or(point);
        let step = BULLET_RADIUS * 0.6;
        for ring in 1..=RINGS {
            let radius = ring as f64 * step;
            if radius > limit {
                break;
            }
            for d in 0..DIRECTIONS {
                let angle = (d as f64 / DIRECTIONS as f64) * PI * 2.0;
                let p =
                    Point { x: center.x + angle.cos() * radius, y: center.y + (angle.sin() * radius) / self.aspect }
                        .clamped();
                if self.nearest_sq(p, bullets) > hard_sq {
                    return p;
                }
            }
        }
        point
    }
}

fn is_better(a: &Candidate, b: &Candidate) -> bool {
    match (a.fail_at, b.fail_at) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(x), Some(y)) if x != y => x > y,
        _ => a.cost < b.cost,
    }
}

/* ---- Driver ------------------------------------------------------------- */

pub struct AutoPlay {
    planner: Planner,
    holds: Vec<usize>,
}

impl Default for AutoPlay {
    fn default() -> Self {
        Self { planner: Planner { plan: None, last: None, aspect: 9.0 / 16.0 }, holds: Vec::new() }
    }
}

impl AutoPlay {
    /// Move the cursor and press what is due. Call it before `Play::frame` while the song runs.
    pub fn step(&mut self, play: &mut Play, now: Moment) {
        if self.planner.aspect != play.aspect() {
            self.planner.aspect = play.aspect();
            self.planner.plan = None;
        }
        let beats = play.beats(now.song_ms);
        let screen_beats = play.screen_beats(now.song_ms);
        let is_due = |play: &Play, beat: f64| play.frames_from(beat, beats) >= -0.5;

        let ended: Vec<usize> = self
            .holds
            .iter()
            .copied()
            .filter(|&i| {
                let note = &play.pattern().notes[i];
                is_due(play, note.beat + note.duration)
            })
            .collect();
        for i in ended {
            self.holds.retain(|h| *h != i);
            play.release(Key::Auto(i), now, true);
        }

        let target_at = |play: &Play| {
            play.next_note(screen_beats).map(|index| {
                let note = &play.pattern().notes[index];
                Target { index, at: Point::new(note.x, note.y), beat: note.beat }
            })
        };
        let mut target = target_at(play);
        let due = target.is_some_and(|t| is_due(play, t.beat));
        let scene = Scene {
            pattern: play.pattern(),
            timing: play.timing(),
            rate: play.options.rate,
            cursor: play.cursor,
            is_gone: &|i| play.is_bullet_gone(i),
        };
        let position = self.planner.next(&scene, screen_beats, target, due);
        play.move_cursor(position, now.wall_ms);

        while let Some(note) = target {
            if !is_due(play, note.beat) || !self.planner.in_note(position, note.at) {
                break;
            }
            self.planner.plan = None;
            if play.pattern().notes[note.index].is_hold() {
                self.holds.push(note.index);
            }
            play.auto_press(note.index, beats, now);
            target = target_at(play);
        }
    }
}

/* ---- Editor preview ------------------------------------------------------ */

const PREVIEW_JUMP_MS: f64 = 250.0;

/// Notes the preview touched since the last step, as indexes.
#[derive(Debug, Default, PartialEq)]
pub struct PreviewStep {
    pub hits: Vec<usize>,
    pub ticks: Vec<usize>,
    pub releases: Vec<usize>,
}

/// Plays the chart being edited without judging it.
pub struct PreviewAutoPlay {
    planner: Planner,
    cursor: Option<Point>,
    next: usize,
    last_ms: f64,
    /// Next tick of each hold being pressed.
    holds: BTreeMap<usize, i32>,
}

impl Default for PreviewAutoPlay {
    fn default() -> Self {
        Self {
            planner: Planner { plan: None, last: None, aspect: 9.0 / 16.0 },
            cursor: None,
            next: 0,
            last_ms: 0.0,
            holds: BTreeMap::new(),
        }
    }
}

impl PreviewAutoPlay {
    pub fn set_aspect(&mut self, aspect: f64) {
        if self.planner.aspect != aspect {
            self.planner.aspect = aspect;
            self.planner.plan = None;
        }
    }

    pub fn reset(&mut self) {
        self.planner.plan = None;
        self.planner.last = None;
        self.cursor = None;
        self.holds.clear();
    }

    pub fn cursor(&self) -> Option<Point> {
        self.cursor
    }

    pub fn step(
        &mut self,
        pattern: &Pattern,
        timing: &Timing,
        beats: f64,
        rate: f64,
        is_gone: &dyn Fn(usize) -> bool,
    ) -> PreviewStep {
        let notes = &pattern.notes;
        let target = upper_bound(notes, beats);
        let ms = timing.ms_at(beats);
        let mut step = PreviewStep::default();
        let is_jump = ms < self.last_ms || ms - self.last_ms > PREVIEW_JUMP_MS * rate || target < self.next;
        let cursor = match self.cursor.filter(|_| !is_jump) {
            Some(cursor) => {
                self.advance(pattern, target, beats, &mut step);
                cursor
            }
            None => {
                self.reset();
                target.checked_sub(1).map_or(Point::default(), |i| Point::new(notes[i].x, notes[i].y))
            }
        };
        self.next = target;
        self.last_ms = ms;

        let scene = Scene { pattern, timing, rate, cursor, is_gone };
        let goal =
            notes.get(target).map(|note| Target { index: target, at: Point::new(note.x, note.y), beat: note.beat });
        self.cursor = Some(self.planner.next(&scene, beats, goal, false));
        step
    }

    fn advance(&mut self, pattern: &Pattern, target: usize, beats: f64, step: &mut PreviewStep) {
        let notes = &pattern.notes;
        for (i, note) in notes.iter().enumerate().take(target).skip(self.next) {
            step.hits.push(i);
            if note.is_hold() {
                self.holds.insert(i, 1);
            }
        }
        if !step.hits.is_empty() {
            self.planner.plan = None;
        }
        self.holds.retain(|i, tick| {
            let Some(note) = notes.get(*i).filter(|note| note.is_hold()) else { return false };
            let last = hold_tick_count(note.duration) - 1;
            let before = *tick;
            while *tick < last && note.beat + f64::from(*tick) <= beats {
                *tick += 1;
            }
            if *tick > before {
                step.ticks.push(*i);
            }
            let is_over = note.beat + note.duration <= beats;
            if is_over {
                step.releases.push(*i);
            }
            !is_over
        });
    }
}
