//! Eases edited elements from their previous values to the new ones. Mirrors public/modules/patternTween.js.

use super::{Id, KINDS, Kind};
use crate::motion::{Point, bullet_pos};
use crate::pattern::{Bullet, Note, Pattern, Timing, Trigger};
use crate::rules::{ease_in_quad, ease_out_cubic, ease_out_quart};
use std::collections::HashMap;

const SIDE_MS: f64 = 400.0;
const OUTSIDE_X: f64 = 110.0;
const KEYS: usize = 9;
/// Place of the side in the values of a bullet.
const SIDE: usize = 1;

/// Numbers that can move. NaN: this key stands still.
type Values = [f64; KEYS];

const NONE: Values = [f64::NAN; KEYS];

#[derive(Debug, Clone)]
struct Motion {
    from: Values,
    started_at: f64,
    length: f64,
}

#[derive(Debug, Default)]
pub struct Tween {
    now: f64,
    motions: HashMap<Id, Motion>,
}

/// The chart as it should be drawn while something moves.
#[derive(Debug)]
pub struct Shown {
    pub pattern: Pattern,
    pub timing: Timing,
    /// Index in the edited chart of each drawn element.
    pub indexes: [Vec<usize>; 3],
    /// How far each bullet is on the way to the right side, while it changes sides.
    pub sides: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownBullet {
    pub at: Point,
    pub from_left: bool,
}

fn split_unit(text: &str) -> Option<(f64, &str)> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(text.len());
    Some((text[..end].parse().ok()?, &text[end..]))
}

trait Tweened: Clone {
    fn values(&self) -> Values;
    fn with(&self, values: &Values) -> Self;
    /// Elements of different types don't turn into each other.
    fn is_same_type(&self, other: &Self) -> bool;
    fn beat(&self) -> f64;
}

fn pick(value: f64, fallback: f64) -> f64 {
    if value.is_nan() { fallback } else { value }
}

impl Tweened for Note {
    fn values(&self) -> Values {
        let mut v = NONE;
        v[..4].copy_from_slice(&[self.beat, self.x, self.y, self.duration]);
        v
    }

    fn with(&self, v: &Values) -> Self {
        Self {
            beat: pick(v[0], self.beat),
            x: pick(v[1], self.x),
            y: pick(v[2], self.y),
            duration: pick(v[3], self.duration),
            ..*self
        }
    }

    fn is_same_type(&self, other: &Self) -> bool {
        self.kind == other.kind
    }

    fn beat(&self) -> f64 {
        self.beat
    }
}

impl Tweened for Bullet {
    fn values(&self) -> Values {
        let mut v = NONE;
        let side = if self.from_left { 0.0 } else { 1.0 };
        v[..5].copy_from_slice(&[self.beat, side, self.location, self.angle, self.speed]);
        v
    }

    fn with(&self, v: &Values) -> Self {
        Self {
            beat: pick(v[0], self.beat),
            from_left: self.from_left,
            location: pick(v[2], self.location),
            angle: pick(v[3], self.angle),
            speed: pick(v[4], self.speed),
        }
    }

    fn is_same_type(&self, _: &Self) -> bool {
        true
    }

    fn beat(&self) -> f64 {
        self.beat
    }
}

impl Tweened for Trigger {
    fn values(&self) -> Values {
        let size = split_unit(&self.size).map_or(f64::NAN, |(n, _)| n);
        let weight = self.weight.parse().unwrap_or(f64::NAN);
        [self.beat, self.x, self.y, self.duration, self.bpm, self.opacity, self.speed, size, weight]
    }

    fn with(&self, v: &Values) -> Self {
        let size = match split_unit(&self.size) {
            Some((_, unit)) if !v[7].is_nan() => format!("{}{unit}", v[7]),
            _ => self.size.clone(),
        };
        Self {
            beat: pick(v[0], self.beat),
            x: pick(v[1], self.x),
            y: pick(v[2], self.y),
            duration: pick(v[3], self.duration),
            bpm: pick(v[4], self.bpm),
            opacity: pick(v[5], self.opacity),
            speed: pick(v[6], self.speed),
            size,
            weight: if v[8].is_nan() { self.weight.clone() } else { format!("{}", v[8].round()) },
            ..self.clone()
        }
    }

    fn is_same_type(&self, other: &Self) -> bool {
        let unit = |t: &Self| split_unit(&t.size).map(|(_, unit)| unit.to_owned());
        self.kind == other.kind && unit(self) == unit(other)
    }

    fn beat(&self) -> f64 {
        self.beat
    }
}

fn motion_of(kind: Kind) -> (f64, fn(f64) -> f64) {
    match kind {
        Kind::Note | Kind::Trigger => (300.0, ease_out_quart),
        Kind::Bullet => (200.0, ease_out_cubic),
    }
}

impl Tween {
    /// Set the time of the frame. Finished motions are dropped.
    pub fn update(&mut self, now: f64) {
        self.now = now;
        self.motions.retain(|_, motion| now - motion.started_at < motion.length);
    }

    pub fn is_moving(&self) -> bool {
        !self.motions.is_empty()
    }

    pub(super) fn start(&mut self, before: &Pattern, before_ids: &[Vec<Id>; 3], after: &Pattern, ids: &[Vec<Id>; 3]) {
        let [notes, bullets, triggers] = KINDS.map(|k| (&before_ids[k as usize], &ids[k as usize]));
        self.start_kind(Kind::Note, (&before.notes, notes.0), (&after.notes, notes.1));
        self.start_kind(Kind::Bullet, (&before.bullets, bullets.0), (&after.bullets, bullets.1));
        self.start_kind(Kind::Trigger, (&before.triggers, triggers.0), (&after.triggers, triggers.1));
    }

    fn start_kind<T: Tweened>(&mut self, kind: Kind, before: (&[T], &Vec<Id>), after: (&[T], &Vec<Id>)) {
        let previous: HashMap<Id, &T> = before.1.iter().copied().zip(before.0).collect();
        for (element, id) in after.0.iter().zip(after.1) {
            let Some(old) = previous.get(id) else { continue };
            if !old.is_same_type(element) {
                self.motions.remove(id);
                continue;
            }
            let to = element.values();
            let is_still = old.values().iter().zip(&to).all(|(a, b)| a == b || a.is_nan() && b.is_nan());
            if is_still {
                continue;
            }
            let mut from = self.values_at(kind, *id, *old);
            for (from, to) in from.iter_mut().zip(&to) {
                if *from == *to || to.is_nan() {
                    *from = f64::NAN;
                }
            }
            let is_switching = kind == Kind::Bullet && !from[SIDE].is_nan();
            let length = if is_switching { SIDE_MS } else { motion_of(kind).0 };
            self.motions.insert(*id, Motion { from, started_at: self.now, length });
        }
    }

    fn values_at<T: Tweened>(&self, kind: Kind, id: Id, element: &T) -> Values {
        let mut values = element.values();
        let Some(motion) = self.motions.get(&id) else { return values };
        let elapsed = (self.now - motion.started_at).max(0.0);
        let (length, ease) = motion_of(kind);
        let eased = ease((elapsed / length).min(1.0));
        for (key, (value, from)) in values.iter_mut().zip(&motion.from).enumerate() {
            if from.is_nan() {
                continue;
            }
            let is_side = kind == Kind::Bullet && key == SIDE;
            let ratio = if is_side { (elapsed / SIDE_MS).min(1.0) } else { eased };
            *value = from + (*value - from) * ratio;
        }
        values
    }

    fn shown_kind<T: Tweened>(&self, kind: Kind, items: &[T], ids: &[Id]) -> (Vec<T>, Vec<usize>) {
        let mut pairs: Vec<(T, usize)> = items
            .iter()
            .zip(ids)
            .enumerate()
            .map(|(index, (element, id))| {
                let is_moving = self.motions.contains_key(id);
                (if is_moving { element.with(&self.values_at(kind, *id, element)) } else { element.clone() }, index)
            })
            .collect();
        pairs.sort_by(|a, b| a.0.beat().total_cmp(&b.0.beat()));
        pairs.into_iter().unzip()
    }

    pub(super) fn shown(&self, pattern: &Pattern, ids: &[Vec<Id>; 3]) -> Option<Shown> {
        if !self.is_moving() {
            return None;
        }
        let (notes, note_indexes) = self.shown_kind(Kind::Note, &pattern.notes, &ids[0]);
        let (bullets, bullet_indexes) = self.shown_kind(Kind::Bullet, &pattern.bullets, &ids[1]);
        let (triggers, trigger_indexes) = self.shown_kind(Kind::Trigger, &pattern.triggers, &ids[2]);
        let sides = bullet_indexes
            .iter()
            .map(|i| {
                let id = ids[Kind::Bullet as usize][*i];
                let is_switching = self.motions.get(&id).is_some_and(|m| !m.from[SIDE].is_nan());
                is_switching.then(|| self.values_at(Kind::Bullet, id, &pattern.bullets[*i])[SIDE])
            })
            .collect();
        let pattern =
            Pattern { information: pattern.information.clone(), notes, bullets, triggers, extra: Default::default() };
        let timing = Timing::new(&pattern);
        Some(Shown { pattern, timing, indexes: [note_indexes, bullet_indexes, trigger_indexes], sides })
    }
}

impl ShownBullet {
    /// While its side changes, a bullet leaves through the edge of the old side
    /// and then enters from the edge of the new one.
    pub fn new(bullet: &Bullet, side: Option<f64>, beat: f64, timing: &Timing) -> Self {
        let Some(side) = side else {
            return Self { at: bullet_pos(bullet, beat, timing), from_left: bullet.from_left };
        };
        let from_left = side < 0.5;
        let at = bullet_pos(&Bullet { from_left, ..bullet.clone() }, beat, timing);
        if at.is_offscreen() {
            return Self { at, from_left };
        }
        let hidden = 1.0 - (side - 0.5).abs() * 2.0;
        let is_leaving = from_left != bullet.from_left;
        let ratio = if is_leaving { ease_in_quad(hidden) } else { 1.0 - ease_out_cubic(1.0 - hidden) };
        let edge = if from_left { -OUTSIDE_X } else { OUTSIDE_X };
        Self { at: Point { x: at.x + (edge - at.x) * ratio, ..at }, from_left }
    }
}
