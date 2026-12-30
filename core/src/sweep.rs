//! Bullet hits along the cursor's path between two moments, independent of the frame rate.
//! Mirrors public/modules/sweep.js.

use crate::motion::Point;

/// A still mouse sends no events, so a move after a longer silence is taken to start this long before it arrived.
const MAX_MOVE_MS: f64 = 16.0;
/// After a longer stall the path is dropped instead of judged.
const MAX_SWEEP_MS: f64 = 100.0;

#[derive(Debug, Clone, Copy)]
struct Move {
    t: f64,
    at: Point,
}

#[derive(Debug, Clone, Copy)]
struct Start {
    t: f64,
    song_ms: f64,
    at: Point,
}

/// A corner of the path. `u` runs from 0 at its start to 1 at its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    pub u: f64,
    pub at: Point,
}

#[derive(Debug, Clone)]
pub struct Path {
    /// Song position in ms where the path starts.
    pub from_ms: f64,
    pub points: Vec<PathPoint>,
}

#[derive(Debug, Default)]
pub struct CursorSweep {
    from: Option<Start>,
    moves: Vec<Move>,
}

impl CursorSweep {
    pub fn reset(&mut self) {
        self.from = None;
        self.moves.clear();
    }

    pub fn record_move(&mut self, t: f64, at: Point) {
        if self.from.is_some() {
            self.moves.push(Move { t, at });
        }
    }

    /// Consume the path up to `t`, a time in ms on the same clock as `record_move`.
    pub fn advance(&mut self, t: f64, song_ms: f64, cursor: Point) -> Option<Path> {
        let from = match self.from {
            Some(from) if t - from.t <= MAX_SWEEP_MS => from,
            _ => {
                self.from = Some(Start { t, song_ms, at: cursor });
                self.moves.clear();
                return None;
            }
        };
        if t <= from.t {
            return None;
        }

        let mut points = vec![Move { t: from.t, at: from.at }];
        let used = self.moves.iter().take_while(|m| m.t <= t).count();
        for step in self.moves.drain(..used) {
            let last = points[points.len() - 1];
            let at = step.t.max(last.t);
            if at - last.t > MAX_MOVE_MS {
                points.push(Move { t: at - MAX_MOVE_MS, at: last.at });
            }
            points.push(Move { t: at, at: step.at });
        }
        let end = if self.moves.is_empty() { cursor } else { points[points.len() - 1].at };
        points.push(Move { t, at: end });

        self.from = Some(Start { t, song_ms, at: end });
        let span = t - from.t;
        Some(Path {
            from_ms: from.song_ms,
            points: points.iter().map(|p| PathPoint { u: (p.t - from.t) / span, at: p.at }).collect(),
        })
    }
}

/// Smallest s in [0, 1] where the point moving from `a` to `b` is within `radius` of the origin.
fn enter_circle(a: Point, b: Point, radius: f64) -> Option<f64> {
    let c = a.x * a.x + a.y * a.y - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let qa = dx * dx + dy * dy;
    let qb = a.x * dx + a.y * dy;
    let disc = qb * qb - qa * c;
    if qb >= 0.0 || disc < 0.0 {
        return None;
    }
    let s = (-qb - disc.sqrt()) / qa;
    (s <= 1.0).then_some(s)
}

/// The part of a path during which a bullet exists, with its position at both ends.
#[derive(Debug, Clone, Copy)]
pub struct BulletSpan {
    pub u0: f64,
    pub u1: f64,
    pub from: Point,
    pub to: Point,
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub u: f64,
    pub cursor: Point,
    pub bullet: Point,
}

fn lerp(a: Point, b: Point, k: f64) -> Point {
    Point { x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k }
}

/// First moment the cursor path touches a bullet that moves in a straight line.
/// `aspect` is the height of a y unit in x units.
pub fn first_hit(points: &[PathPoint], span: BulletSpan, radius: f64, aspect: f64) -> Option<Hit> {
    let bullet_at = |u: f64| {
        let k = if span.u1 > span.u0 { (u - span.u0) / (span.u1 - span.u0) } else { 0.0 };
        lerp(span.from, span.to, k)
    };
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let start = a.u.max(span.u0);
        let end = b.u.min(span.u1);
        if start > end {
            continue;
        }
        let cursor_at = |u: f64| {
            let k = if b.u > a.u { (u - a.u) / (b.u - a.u) } else { 1.0 };
            lerp(a.at, b.at, k)
        };
        let gap = |u: f64| {
            let (c, b) = (cursor_at(u), bullet_at(u));
            Point { x: c.x - b.x, y: (c.y - b.y) * aspect }
        };
        if let Some(s) = enter_circle(gap(start), gap(end), radius) {
            let u = start + (end - start) * s;
            return Some(Hit { u, cursor: cursor_at(u), bullet: bullet_at(u) });
        }
    }
    None
}
