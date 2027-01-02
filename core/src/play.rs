//! One play of a chart: judging, scoring and the state the renderer draws. Mirrors public/js/player.js.

use crate::effects::{ClickKind, Effects, Mote, Side};
use crate::motion::{NoteProgress, Point, bullet_pos, note_progress};
use crate::pattern::{
    Note, Pattern, TRIGGER_CLEAR_BULLETS, TRIGGER_END, TRIGGER_REMOVE_BULLET, Timing, lower_bound, upper_bound,
};
use crate::replay::{Event, EventKind, Replay};
use crate::rules::{
    BULLET_RADIUS_RATIO, Counts, Judge, NOTE_RADIUS_RATIO, PRESS_WINDOW_FRAMES, RELEASE_LATE_FRAMES, hold_tick_count,
    judge_press, judge_release, judge_wheel, ms_to_frames, note_points, to_precision,
};
use crate::sweep::{BulletSpan, CursorSweep, first_hit};
use std::ops::Range;
use std::sync::Arc;

/// Beats a bullet stays alive after it appears.
pub const BULLET_LIFE_BEATS: f64 = 32.0;
/// Faster bullets are teleporting, in screen percent per second of song time, and hit nothing on the way.
const TELEPORT_SPEED: f64 = 1000.0;
const KEY_LOG_LENGTH: usize = 12;
/// Bullets removed further out than this explode out of sight.
const EXPLODE_LIMIT: f64 = 140.0;

/// The same instant on the machine clock and in the song.
#[derive(Debug, Clone, Copy, Default)]
pub struct Moment {
    pub wall_ms: f64,
    pub song_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Keyboard(u32),
    Mouse(u8),
    WheelUp,
    WheelDown,
    Auto(usize),
}

impl Key {
    fn wheel_direction(self) -> Option<i32> {
        match self {
            Self::WheelUp => Some(1),
            Self::WheelDown => Some(-1),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub rate: f64,
    /// Added to the offset of the chart, in ms
    pub sound_offset: f64,
    pub display_offset: f64,
    /// 0: never
    pub combo_alert_every: u32,
    /// Best score so far, to announce a new record. None when the play is not recorded.
    pub best_score: Option<i64>,
    pub auto: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { rate: 1.0, sound_offset: 0.0, display_offset: 0.0, combo_alert_every: 50, best_score: None, auto: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyResult {
    Judge(Judge),
    Bullet,
    Empty,
}

#[derive(Debug, Clone)]
pub struct KeyLogEntry {
    pub result: KeyResult,
    pub label: String,
    pub at_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalEffect {
    AllPerfect,
    FullCombo,
}

/// A hold note being held.
#[derive(Debug, Clone)]
pub struct Hold {
    pub note: usize,
    pub judge: Judge,
    pub last_tick_ms: Option<f64>,
    pub motes: Vec<Mote>,
    total: i32,
    next: i32,
    next_mote_ms: f64,
    label: String,
}

/// A missed note or a bullet that hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Miss {
    /// In the song
    pub ms: f64,
    pub is_bullet: bool,
}

/// How early or late a note was hit or let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitTiming {
    /// In the song
    pub ms: f64,
    /// Negative when it was early
    pub delta_ms: f64,
    pub judge: Judge,
}

/// Sounds and flashes caused since the last `take_cues`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cues {
    pub hits: u32,
    pub hold_ticks: u32,
    pub flash: bool,
    pub finished: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct NoteState {
    destroyed: bool,
    missed: bool,
    held: bool,
    released: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct BulletState {
    created: bool,
    destroyed: bool,
}

pub struct Play {
    pub options: Options,
    pub effects: Effects,
    pub replay: Replay,
    pub counts: Counts,
    pub score: i64,
    pub combo: u32,
    pub max_combo: u32,
    pub cursor: Point,
    pub cursor_down: Option<Key>,
    pub cursor_changed_ms: Option<f64>,
    pub misses: Vec<Miss>,
    pub timings: Vec<HitTiming>,
    pub key_log: Vec<KeyLogEntry>,
    pub key_log_ms: f64,
    pub combo_alert: Option<(u32, f64)>,
    pub final_effect: Option<(FinalEffect, f64)>,
    pub new_record_ms: Option<f64>,
    pub pause_count: u32,
    pub holds: Vec<Hold>,
    pattern: Pattern,
    timing: Timing,
    notes: Vec<NoteState>,
    bullets: Vec<BulletState>,
    note_max_duration: f64,
    end_beat: Option<f64>,
    next_trigger: usize,
    key_holds: Vec<(Key, usize)>,
    pressed: Vec<(Key, String)>,
    sweep: CursorSweep,
    cues: Cues,
    started_ms: Option<f64>,
    /// Height of a y unit in x units.
    aspect: f64,
}

impl Play {
    pub fn new(pattern: &Arc<Pattern>, options: Options, seed: u64) -> Self {
        let pattern = Pattern::clone(pattern);
        let timing = Timing::new(&pattern);
        let longest = pattern.notes.iter().fold(0.0_f64, |longest, note| longest.max(note.duration));
        Self {
            options,
            effects: Effects::new(seed),
            replay: Replay::default(),
            counts: Counts::default(),
            score: 0,
            combo: 0,
            max_combo: 0,
            cursor: Point::default(),
            cursor_down: None,
            cursor_changed_ms: None,
            misses: Vec::new(),
            timings: Vec::new(),
            key_log: Vec::new(),
            key_log_ms: 0.0,
            combo_alert: None,
            final_effect: None,
            new_record_ms: None,
            pause_count: 0,
            holds: Vec::new(),
            notes: vec![NoteState::default(); pattern.notes.len()],
            bullets: vec![BulletState::default(); pattern.bullets.len()],
            note_max_duration: longest + 4.0,
            end_beat: pattern.end_beat(),
            timing,
            pattern,
            next_trigger: 0,
            key_holds: Vec::new(),
            pressed: Vec::new(),
            sweep: CursorSweep::default(),
            cues: Cues::default(),
            started_ms: None,
            aspect: 9.0 / 16.0,
        }
    }

    pub fn set_screen(&mut self, width: f64, height: f64) {
        self.aspect = height / width;
    }

    pub fn aspect(&self) -> f64 {
        self.aspect
    }

    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    pub fn timing(&self) -> &Timing {
        &self.timing
    }

    pub fn end_beat(&self) -> Option<f64> {
        self.end_beat
    }

    pub fn take_cues(&mut self) -> Cues {
        std::mem::take(&mut self.cues)
    }

    /* ---- Time --------------------------------------------------------------- */

    pub fn beats(&self, song_ms: f64) -> f64 {
        let offset = self.pattern.information.offset + self.options.sound_offset;
        to_precision(self.timing.beat_at(song_ms - offset), 10)
    }

    /// Beat shown on screen, which adds the display offset.
    pub fn screen_beats(&self, song_ms: f64) -> f64 {
        self.beats(song_ms + self.options.display_offset)
    }

    pub fn frames_from(&self, target: f64, beats: f64) -> f64 {
        ms_to_frames((self.timing.ms_at(beats) - self.timing.ms_at(target)) / self.options.rate)
    }

    /* ---- What to draw -------------------------------------------------------- */

    pub fn visible_notes(&self, beats: f64) -> Range<usize> {
        let ahead = 5.0 / self.pattern.information.speed;
        lower_bound(&self.pattern.notes, beats - self.note_max_duration)
            ..upper_bound(&self.pattern.notes, beats + ahead)
    }

    pub fn is_held(&self, note: usize) -> bool {
        self.notes[note].held
    }

    pub fn note_progress(&self, i: usize, beats: f64) -> NoteProgress {
        let note = &self.pattern.notes[i];
        let state = self.notes[i];
        let mut progress = note_progress(note, beats, self.pattern.information.speed);
        if (!state.destroyed || state.missed) && progress.head > 100.0 {
            progress.head = 100.0 + (self.frames_from(note.beat, beats) / PRESS_WINDOW_FRAMES) * 30.0;
        }
        if state.held && progress.end > 100.0 {
            let end = note.beat + note.duration;
            progress.end = 100.0 + (self.frames_from(end, beats) / RELEASE_LATE_FRAMES) * 30.0;
        }
        progress
    }

    pub fn is_bullet_gone(&self, index: usize) -> bool {
        self.bullets[index].destroyed
    }

    /// Indexes of the bullets in flight.
    pub fn live_bullets(&self, beats: f64) -> impl Iterator<Item = usize> + '_ {
        let start = lower_bound(&self.pattern.bullets, beats - BULLET_LIFE_BEATS);
        let end = upper_bound(&self.pattern.bullets, beats);
        (start..end).filter(|i| !self.bullets[*i].destroyed)
    }

    /// First note that is neither judged nor missed.
    pub fn next_note(&self, beats: f64) -> Option<usize> {
        let start = lower_bound(&self.pattern.notes, beats - self.note_max_duration);
        (start..self.notes.len()).find(|i| !self.notes[*i].destroyed)
    }

    /* ---- Input -------------------------------------------------------------- */

    pub fn move_cursor(&mut self, to: Point, wall_ms: f64) {
        self.cursor = to.clamped();
        self.sweep.record_move(wall_ms, self.cursor);
    }

    fn is_on_note(&self, note: &Note) -> bool {
        let dx = self.cursor.x - note.x;
        let dy = (self.cursor.y - note.y) * self.aspect;
        let radius = 200.0 * NOTE_RADIUS_RATIO;
        dx * dx + dy * dy <= radius * radius
    }

    fn note_under_cursor(&self, beats: f64, is_wheel: bool) -> Option<usize> {
        let end = upper_bound(&self.pattern.notes, beats + 2.5 / self.pattern.information.speed);
        let start = lower_bound(&self.pattern.notes, beats - self.note_max_duration);
        (start..end).find(|&i| {
            let note = &self.pattern.notes[i];
            !self.notes[i].destroyed
                && note.is_wheel() == is_wheel
                && self.frames_from(note.beat, beats).abs() <= PRESS_WINDOW_FRAMES
                && self.is_on_note(note)
        })
    }

    pub fn press(&mut self, key: Key, label: &str, now: Moment, playing: bool) {
        if self.options.auto || self.cursor_down == Some(key) {
            return;
        }
        let wheel = key.wheel_direction();
        if wheel.is_none() {
            self.cursor_down = Some(key);
            self.pressed.retain(|(k, _)| *k != key);
            self.pressed.push((key, label.to_owned()));
        }
        self.cursor_changed_ms = Some(now.wall_ms);
        self.sweep_bullets(now, playing);
        let beats = self.beats(now.song_ms);
        let target = if playing { self.note_under_cursor(beats, wheel.is_some()) } else { None };
        match target {
            Some(i) => {
                if wheel.is_none_or(|direction| direction == self.pattern.notes[i].direction) {
                    self.hit_note(i, key, label, beats, now);
                }
            }
            None => {
                self.log_key(KeyResult::Empty, label, now.wall_ms);
                if playing {
                    self.log(EventKind::Empty, None, "", label, now);
                }
                self.effects.click(ClickKind::Empty, self.cursor, Judge::Miss, now.wall_ms);
            }
        }
    }

    pub fn release(&mut self, key: Key, now: Moment, playing: bool) {
        if !self.options.auto {
            self.sweep_bullets(now, playing);
        }
        let label = match self.pressed.iter().position(|(k, _)| *k == key) {
            Some(i) => self.pressed.remove(i).1,
            None => String::new(),
        };
        if playing {
            self.log(EventKind::Up, None, "", &label, now);
        }
        self.cursor_down = None;
        self.cursor_changed_ms = Some(now.wall_ms);
        let Some(i) = self.key_holds.iter().position(|(k, _)| *k == key) else { return };
        let note = self.key_holds.remove(i).1;
        if !self.notes[note].held {
            return;
        }
        let beats = self.beats(now.song_ms);
        let end = self.pattern.notes[note].beat + self.pattern.notes[note].duration;
        self.release_hold(note, judge_release(self.frames_from(end, beats)), beats, now);
    }

    /// Let go of every key, for when the window loses focus.
    pub fn release_all(&mut self, now: Moment, playing: bool) {
        let mut keys: Vec<Key> = self.pressed.iter().map(|(k, _)| *k).collect();
        keys.extend(self.key_holds.iter().map(|(k, _)| *k));
        keys.dedup();
        for key in keys {
            self.release(key, now, playing);
        }
    }

    /// Judge a note the auto play reached.
    pub(crate) fn auto_press(&mut self, i: usize, beats: f64, now: Moment) {
        let note = &self.pattern.notes[i];
        let (is_wheel, is_hold, direction) = (note.is_wheel(), note.is_hold(), note.direction);
        self.cursor_changed_ms = Some(now.wall_ms);
        if is_wheel {
            let (key, label) = if direction == 1 { (Key::WheelUp, "↑") } else { (Key::WheelDown, "↓") };
            self.hit_note(i, key, label, beats, now);
            return;
        }
        if is_hold {
            self.cursor_down = Some(Key::Auto(i));
        }
        self.hit_note(i, Key::Auto(i), "•", beats, now);
    }

    /* ---- Judging ------------------------------------------------------------ */

    fn hit_note(&mut self, i: usize, key: Key, label: &str, beats: f64, now: Moment) {
        self.advance_holds(now);
        let note = self.pattern.notes[i].clone();
        let at = Point::new(note.x, note.y);
        let frames = self.frames_from(note.beat, beats);
        let judge = if note.is_wheel() { judge_wheel(frames) } else { judge_press(frames) };
        let side = if beats < note.beat { Side::Fast } else { Side::Late };
        self.time_hit(note.beat, beats, judge);
        self.count(judge);
        let kind = if note.is_hold() {
            self.notes[i].held = true;
            self.key_holds.retain(|(k, _)| *k != key);
            self.key_holds.push((key, i));
            self.press_hold(judge, i, beats, label, now);
            ClickKind::HoldPress
        } else {
            self.notes[i].destroyed = true;
            self.pattern.notes[i].beat = beats;
            self.add_score(judge, 1.0, false, now);
            self.check_last_note(i, now);
            if note.is_wheel() { ClickKind::Flick { up: note.direction > 0 } } else { ClickKind::Tap }
        };
        self.effects.click(kind, at, judge, now.wall_ms);
        self.effects.judge(at, judge, Some(side), now.wall_ms);
        self.log(EventKind::Press, Some(i), judge.name(), label, now);
        self.log_key(KeyResult::Judge(judge), label, now.wall_ms);
    }

    fn time_hit(&mut self, target: f64, beats: f64, judge: Judge) {
        let at = self.timing.ms_at(beats);
        let ms = at + self.pattern.information.offset + self.options.sound_offset;
        let delta_ms = (at - self.timing.ms_at(target)) / self.options.rate;
        self.timings.push(HitTiming { ms, delta_ms, judge });
    }

    fn count(&mut self, judge: Judge) {
        self.counts.add(judge);
        if judge == Judge::Miss {
            self.cues.flash = true;
        }
    }

    fn add_score(&mut self, judge: Judge, weight: f64, silent: bool, now: Moment) {
        if judge == Judge::Miss {
            self.combo = 0;
            return;
        }
        if !silent {
            self.cues.hits += 1;
        }
        self.combo += 1;
        self.max_combo = self.max_combo.max(self.combo);
        self.score += note_points(judge, self.notes.len(), weight, self.combo, self.options.rate);
        if judge == Judge::Bad {
            self.combo = 0;
        }
        let every = self.options.combo_alert_every;
        if every != 0 && self.combo != 0 && self.combo.is_multiple_of(every) {
            self.combo_alert = Some((self.combo, now.wall_ms));
        }
    }

    fn check_last_note(&mut self, i: usize, now: Moment) {
        if i + 1 != self.notes.len() {
            return;
        }
        if self.options.best_score.is_some_and(|best| best < self.score) {
            self.new_record_ms = Some(now.wall_ms);
        }
        if let Some(last) = self.pattern.bullets.last() {
            self.clear_bullets(last.beat, self.screen_beats(now.song_ms), now);
        }
        self.final_effect = if self.counts.is_all_perfect() {
            Some((FinalEffect::AllPerfect, now.wall_ms))
        } else if self.counts.is_full_combo() {
            Some((FinalEffect::FullCombo, now.wall_ms))
        } else {
            None
        };
    }

    /* ---- Hold notes ---------------------------------------------------------- */

    fn press_hold(&mut self, judge: Judge, i: usize, beats: f64, label: &str, now: Moment) {
        let note = &self.pattern.notes[i];
        let mut hold = Hold {
            note: i,
            judge,
            last_tick_ms: None,
            motes: Vec::new(),
            total: hold_tick_count(note.duration),
            next: 1,
            next_mote_ms: 0.0,
            label: label.to_owned(),
        };
        while hold.next < hold.total - 1 && note.beat + f64::from(hold.next) <= beats {
            hold.next += 1;
        }
        let weight = 2.0 / f64::from(hold.total);
        self.holds.push(hold);
        self.notes[i].destroyed = true;
        self.add_score(judge, weight, false, now);
    }

    /// Give every hold the ticks due by `now`. The server does this before each logged event.
    fn advance_holds(&mut self, now: Moment) {
        let beats = self.screen_beats(now.song_ms);
        let held: Vec<usize> = self.holds.iter().map(|h| h.note).collect();
        for i in held {
            self.advance_hold(i, beats, now);
        }
    }

    fn advance_hold(&mut self, i: usize, beats: f64, now: Moment) {
        let Some(at) = self.holds.iter().position(|h| h.note == i) else { return };
        let note = &self.pattern.notes[i];
        let (beat, position) = (note.beat, Point::new(note.x, note.y));
        let mut ticks = 0;
        let hold = &mut self.holds[at];
        while hold.next < hold.total - 1 && beat + f64::from(hold.next) <= beats {
            hold.next += 1;
            ticks += 1;
        }
        if ticks == 0 {
            return;
        }
        hold.last_tick_ms = Some(now.wall_ms);
        let (weight, judge) = (2.0 / f64::from(hold.total), hold.judge);
        for _ in 0..ticks {
            self.add_score(Judge::Perfect, weight, true, now);
        }
        self.cues.hold_ticks += 1;
        self.effects.click(ClickKind::HoldTick, position, judge, now.wall_ms);
    }

    fn release_hold(&mut self, i: usize, judge: Judge, beats: f64, now: Moment) {
        self.advance_holds(now);
        self.advance_hold(i, beats, now);
        let Some(at) = self.holds.iter().position(|h| h.note == i) else { return };
        let hold = self.holds.remove(at);
        self.notes[i].held = false;
        self.notes[i].released = true;
        self.count(judge);
        let note = &mut self.pattern.notes[i];
        let position = Point::new(note.x, note.y);
        let side = if beats < note.beat + note.duration { Side::Fast } else { Side::Late };
        let end = note.beat + note.duration;
        note.beat = beats - note.duration;
        if judge == Judge::Miss {
            self.misses.push(Miss { ms: now.song_ms, is_bullet: false });
        } else {
            self.time_hit(end, beats, judge);
            self.effects.click(ClickKind::HoldRelease, position, judge, now.wall_ms);
        }
        self.add_score(judge, 2.0 / f64::from(hold.total), false, now);
        self.effects.judge(position, judge, Some(side), now.wall_ms);
        self.log(EventKind::Release, Some(i), judge.name(), &hold.label, now);
        self.log_key(KeyResult::Judge(judge), &hold.label, now.wall_ms);
        self.check_last_note(i, now);
    }

    /* ---- Bullets -------------------------------------------------------------- */

    fn destroy_bullet(&mut self, i: usize, beats: f64, now: Moment) {
        if self.bullets[i].destroyed {
            return;
        }
        self.bullets[i].destroyed = true;
        let bullet = &self.pattern.bullets[i];
        if bullet.beat > beats || bullet.beat < beats - BULLET_LIFE_BEATS {
            return;
        }
        let at = bullet_pos(bullet, beats, &self.timing);
        if at.x.abs() <= EXPLODE_LIMIT && at.y.abs() <= EXPLODE_LIMIT {
            self.effects.explode(at, now.wall_ms);
        }
    }

    /// Remove every bullet that appeared by `until`.
    fn clear_bullets(&mut self, until: f64, beats: f64, now: Moment) {
        for i in 0..upper_bound(&self.pattern.bullets, until) {
            self.destroy_bullet(i, beats, now);
        }
    }

    /// Beat at which each trigger that has not run yet removes bullets. None stands for all of them.
    fn pending_removals(&self, beats: f64) -> Vec<(Option<f64>, f64)> {
        self.pattern.triggers[self.next_trigger..]
            .iter()
            .take_while(|t| t.beat <= beats)
            .filter_map(|t| match t.kind {
                TRIGGER_REMOVE_BULLET => Some((Some(t.num), t.beat)),
                TRIGGER_CLEAR_BULLETS => Some((None, t.beat)),
                _ => None,
            })
            .collect()
    }

    /// Judge the bullets the cursor touched since the last call.
    fn sweep_bullets(&mut self, now: Moment, playing: bool) {
        if !playing {
            self.sweep.reset();
            return;
        }
        let Some(path) = self.sweep.advance(now.wall_ms, now.song_ms, self.cursor) else { return };
        let points = &path.points;
        let from_beats = self.screen_beats(path.from_ms);
        let to_beats = self.screen_beats(now.song_ms);
        let span = to_beats - from_beats;
        let mut cuts = vec![from_beats];
        cuts.extend(self.timing.speed_changes(from_beats, to_beats));
        cuts.push(to_beats);
        let removals = self.pending_removals(to_beats);
        let radius = 200.0 * BULLET_RADIUS_RATIO;
        let bound = |pick: fn(&Point) -> f64, start: f64, fold: fn(f64, f64) -> f64| {
            points.iter().map(|p| pick(&p.at)).fold(start, fold)
        };
        let min_x = bound(|p| p.x, f64::INFINITY, f64::min) - radius;
        let max_x = bound(|p| p.x, f64::NEG_INFINITY, f64::max) + radius;
        let min_y = bound(|p| p.y, f64::INFINITY, f64::min) - radius / self.aspect;
        let max_y = bound(|p| p.y, f64::NEG_INFINITY, f64::max) + radius / self.aspect;

        let mut hits = Vec::new();
        let start = lower_bound(&self.pattern.bullets, to_beats - BULLET_LIFE_BEATS);
        let end = upper_bound(&self.pattern.bullets, to_beats);
        for i in start..end {
            if self.bullets[i].destroyed {
                continue;
            }
            let bullet = &self.pattern.bullets[i];
            let removed = removals
                .iter()
                .filter(|(num, beat)| num.map_or(bullet.beat <= *beat, |num| num == i as f64))
                .fold(f64::INFINITY, |min, (_, beat)| min.min(*beat));
            for pair in cuts.windows(2) {
                let start_beat = pair[0].max(bullet.beat);
                let end_beat = pair[1].min(removed);
                if span > 0.0 && start_beat > end_beat {
                    continue;
                }
                let from = bullet_pos(bullet, start_beat, &self.timing);
                let to = bullet_pos(bullet, end_beat, &self.timing);
                if from.x.max(to.x) < min_x || from.x.min(to.x) > max_x {
                    continue;
                }
                if from.y.max(to.y) < min_y || from.y.min(to.y) > max_y {
                    continue;
                }
                let (u0, u1) = if span > 0.0 {
                    ((start_beat - from_beats) / span, (end_beat - from_beats) / span)
                } else {
                    (0.0, 1.0)
                };
                let seconds = ((now.song_ms - path.from_ms) * (u1 - u0)).abs() / 1000.0;
                if (to.x - from.x).hypot(to.y - from.y) > TELEPORT_SPEED * seconds {
                    continue;
                }
                if let Some(hit) = first_hit(points, BulletSpan { u0, u1, from, to }, radius, self.aspect) {
                    hits.push((i, hit));
                    break;
                }
            }
        }
        hits.sort_by(|a, b| a.1.u.total_cmp(&b.1.u));
        for (i, hit) in hits {
            let song_ms = path.from_ms + (now.song_ms - path.from_ms) * hit.u;
            self.hit_bullet(i, hit.bullet, hit.cursor, Moment { wall_ms: now.wall_ms, song_ms });
        }
    }

    fn hit_bullet(&mut self, i: usize, at: Point, cursor: Point, now: Moment) {
        self.advance_holds(now);
        self.counts.bullet += 1;
        self.misses.push(Miss { ms: now.song_ms + self.options.display_offset, is_bullet: true });
        self.combo = 0;
        self.effects.explode(at, now.wall_ms);
        self.bullets[i].destroyed = true;
        self.cues.flash = true;
        self.log_at(EventKind::Bullet, Some(i), "", "", now, cursor);
        self.log_key(KeyResult::Bullet, "-", now.wall_ms);
    }

    /* ---- Frame --------------------------------------------------------------- */

    /// Advance everything that happens without input up to `now`.
    pub fn frame(&mut self, now: Moment, playing: bool) {
        let screen_ms = now.song_ms + self.options.display_offset;
        let beats = self.beats(screen_ms);
        if playing && let Some(started) = self.started_ms {
            self.replay.sample_cursor(now.wall_ms - started, now.song_ms, self.cursor);
        }
        self.sweep_bullets(now, playing);
        self.run_triggers(beats, now);

        for i in self.visible_notes(beats).rev() {
            let note = &self.pattern.notes[i];
            let state = self.notes[i];
            if state.destroyed || state.held || state.released {
                continue;
            }
            if self.frames_from(note.beat, beats) > PRESS_WINDOW_FRAMES {
                self.miss_note(i, screen_ms, now);
            }
        }

        let held: Vec<usize> = self.holds.iter().map(|h| h.note).collect();
        for i in held {
            let end = self.pattern.notes[i].beat + self.pattern.notes[i].duration;
            if self.frames_from(end, beats) > RELEASE_LATE_FRAMES {
                self.release_hold(i, Judge::Bad, beats, now);
            } else {
                self.advance_hold(i, beats, now);
            }
        }

        let start = lower_bound(&self.pattern.bullets, beats - BULLET_LIFE_BEATS);
        for i in start..upper_bound(&self.pattern.bullets, beats) {
            if !self.bullets[i].created {
                self.bullets[i].created = true;
                if !self.bullets[i].destroyed {
                    let at = bullet_pos(&self.pattern.bullets[i], beats, &self.timing);
                    self.effects.explode(at, now.wall_ms);
                }
            }
        }

        self.effects.expire(now.wall_ms);
        for hold in &mut self.holds {
            self.effects.motes(&mut hold.motes, &mut hold.next_mote_ms, now.wall_ms);
        }
    }

    fn run_triggers(&mut self, beats: f64, now: Moment) {
        while let Some(trigger) = self.pattern.triggers.get(self.next_trigger) {
            let (kind, beat, num) = (trigger.kind, trigger.beat, trigger.num);
            if beat > beats {
                break;
            }
            match kind {
                TRIGGER_REMOVE_BULLET => {
                    if num >= 0.0 && num.fract() == 0.0 && (num as usize) < self.bullets.len() {
                        self.destroy_bullet(num as usize, beats, now);
                    }
                }
                TRIGGER_CLEAR_BULLETS => self.clear_bullets(beat, beats, now),
                TRIGGER_END => self.cues.finished = true,
                _ => {}
            }
            self.next_trigger += 1;
        }
    }

    fn miss_note(&mut self, i: usize, screen_ms: f64, now: Moment) {
        self.advance_holds(now);
        let note = &self.pattern.notes[i];
        let (at, is_hold) = (Point::new(note.x, note.y), note.is_hold());
        self.notes[i].missed = true;
        self.notes[i].destroyed = true;
        self.combo = 0;
        self.counts.miss += if is_hold { 2 } else { 1 };
        self.check_last_note(i, now);
        self.effects.judge(at, Judge::Miss, None, now.wall_ms);
        self.cues.flash = true;
        self.misses.push(Miss { ms: screen_ms, is_bullet: false });
        self.log(EventKind::Miss, Some(i), Judge::Miss.name(), "", now);
        self.log_key(KeyResult::Judge(Judge::Miss), "-", now.wall_ms);
    }

    /* ---- Pause and log --------------------------------------------------------- */

    /// Mark the first moment the song runs. Replay times count from here.
    pub fn start(&mut self, wall_ms: f64) {
        if self.started_ms.is_none() {
            self.started_ms = Some(wall_ms);
        }
    }

    pub fn is_started(&self) -> bool {
        self.started_ms.is_some()
    }

    pub fn pause(&mut self, now: Moment) {
        self.pause_count += 1;
        self.log(EventKind::Pause, None, "", "", now);
        self.sweep.reset();
    }

    pub fn resume(&mut self, now: Moment) {
        if self.is_started() {
            self.log(EventKind::Resume, None, "", "", now);
        }
    }

    fn log(&mut self, kind: EventKind, index: Option<usize>, judge: &'static str, key: &str, now: Moment) {
        self.log_at(kind, index, judge, key, now, self.cursor);
    }

    fn log_at(
        &mut self,
        kind: EventKind,
        index: Option<usize>,
        judge: &'static str,
        key: &str,
        now: Moment,
        cursor: Point,
    ) {
        self.replay.events.push(Event {
            song_ms: now.song_ms,
            wall_ms: now.wall_ms - self.started_ms.unwrap_or(now.wall_ms),
            kind,
            index,
            cursor,
            judge,
            key: key.to_owned(),
        });
    }

    fn log_key(&mut self, result: KeyResult, label: &str, at_ms: f64) {
        self.key_log.push(KeyLogEntry { result, label: label.to_owned(), at_ms });
        if self.key_log.len() > KEY_LOG_LENGTH {
            self.key_log.drain(..self.key_log.len() - KEY_LOG_LENGTH);
        }
        self.key_log_ms = at_ms;
    }
}
