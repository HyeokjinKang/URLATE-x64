//! Graph of how early or late each note was hit, with the missed parts marked.

use crate::gfx::{BLACK, Canvas, Color, Rect, WHITE};
use urlate_core::play::{HitTiming, Miss, Play};
use urlate_core::rules::Judge;

const MISS: Color = Color::rgb(0xED4E32);
const BULLET: Color = Color::rgb(0xD4D4D4);
const PERFECT_MS: f64 = 50.0;
const RANGES_MS: [f64; 4] = [75.0, 125.0, 200.0, 300.0];
/// Share of the hits that has to fit
const COVERAGE: f64 = 0.95;
/// Misses closer than this are one part.
const GAP_MS: f64 = 2000.0;

pub struct Graph {
    hits: Vec<HitTiming>,
    misses: Vec<Miss>,
    /// From the first to the last miss of each part
    parts: Vec<[f64; 2]>,
    range_ms: f64,
    song_ms: f64,
}

fn missed_parts(misses: &[Miss]) -> Vec<[f64; 2]> {
    let mut times: Vec<f64> = misses.iter().map(|miss| miss.ms).collect();
    times.sort_by(f64::total_cmp);
    let mut parts: Vec<[f64; 2]> = Vec::new();
    for ms in times {
        match parts.last_mut() {
            Some(last) if ms - last[1] <= GAP_MS => last[1] = ms,
            _ => parts.push([ms, ms]),
        }
    }
    parts
}

/// Smallest range that holds most hits. The rest sit on its edge.
fn range(hits: &[HitTiming]) -> f64 {
    let holds_most = |range: &f64| {
        let held = hits.iter().filter(|hit| hit.delta_ms.abs() <= *range).count();
        held as f64 >= hits.len() as f64 * COVERAGE
    };
    RANGES_MS.into_iter().find(holds_most).unwrap_or(RANGES_MS[3])
}

fn color(judge: Judge) -> Color {
    match judge {
        Judge::Perfect => Color::rgb(0x4DBC94),
        Judge::Great => Color::rgb(0x57D147),
        Judge::Good => Color::rgb(0x43A7E0),
        Judge::Bad => Color::rgb(0xB0675A),
        Judge::Miss => MISS,
    }
}

impl Graph {
    pub fn new(play: &Play, song_ms: f64) -> Self {
        Self {
            hits: play.timings.clone(),
            misses: play.misses.clone(),
            parts: missed_parts(&play.misses),
            range_ms: range(&play.timings),
            song_ms: song_ms.max(1.0),
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, area: Rect) {
        let unit = area.h / 50.0;
        let pad = unit * 2.0;
        let tick = unit * 7.0;
        let scale = (area.h / 2.0 - tick - unit * 2.0) / self.range_ms as f32;
        let x_at = |ms: f64| area.x + pad + (area.w - pad * 2.0) * (ms / self.song_ms).clamp(0.0, 1.0) as f32;
        let y_at = |delta: f64| area.cy() + delta.clamp(-self.range_ms, self.range_ms) as f32 * scale;

        canvas.rect(area, BLACK.alpha(0.3));
        let perfect = PERFECT_MS as f32 * 2.0 * scale;
        canvas.rect(Rect::new(area.x, y_at(-PERFECT_MS), area.w, perfect), WHITE.alpha(0.08));
        canvas.rect(Rect::new(area.x, area.cy() - unit / 2.0, area.w, unit), WHITE.alpha(0.4));

        for [from, to] in &self.parts {
            let (left, right) = (x_at(*from) - unit * 2.0, x_at(*to) + unit * 2.0);
            canvas.rect(Rect::new(left, area.y, right - left, area.h), MISS.alpha(0.35));
        }
        for miss in &self.misses {
            let (y, ink) = if miss.is_bullet { (area.bottom() - tick, BULLET) } else { (area.y, MISS) };
            canvas.rect(Rect::new(x_at(miss.ms) - unit, y, unit * 2.0, tick), ink);
        }
        for hit in &self.hits {
            canvas.circle(x_at(hit.ms), y_at(hit.delta_ms), unit * 1.4, color(hit.judge).alpha(0.9));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_misses_that_are_close() {
        let misses = [9000.0, 1000.0, 2500.0, 4500.0].map(|ms| Miss { ms, is_bullet: false });
        assert_eq!(missed_parts(&misses), [[1000.0, 4500.0], [9000.0, 9000.0]]);
        assert!(missed_parts(&[]).is_empty());
    }

    #[test]
    fn takes_the_smallest_range_for_most_hits() {
        let hits = |far: usize| -> Vec<HitTiming> {
            let delta = |i| if i < far { -150.0 } else { 20.0 };
            (0..100).map(|i| HitTiming { ms: 0.0, delta_ms: delta(i), judge: Judge::Great }).collect()
        };
        assert_eq!(range(&[]), 75.0);
        assert_eq!(range(&hits(5)), 75.0);
        assert_eq!(range(&hits(6)), 200.0);
    }
}
