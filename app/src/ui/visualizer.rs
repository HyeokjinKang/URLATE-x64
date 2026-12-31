//! Bars that follow the song on the song select.

use crate::app::Units;
use crate::gfx::{Canvas, WHITE};
use std::f32::consts::{PI, TAU};

pub const WINDOW: usize = 2048;
const BARS: usize = 178;
const MIN_HZ: f32 = 20.0;
const MAX_HZ: f32 = 4186.0;
const FLOOR_DB: f32 = -75.0;
const CEIL_DB: f32 = -30.0;
const RELEASE_MS: f64 = 120.0;
const HEIGHT: f32 = 0.25;
const OPACITY: f32 = 0.1236;

pub struct Visualizer {
    levels: [f32; BARS],
    last_ms: f64,
    window: Vec<f32>,
}

impl Default for Visualizer {
    fn default() -> Self {
        let blackman = |i: usize| {
            let x = i as f32 / WINDOW as f32;
            0.42 - 0.5 * (TAU * x).cos() + 0.08 * (2.0 * TAU * x).cos()
        };
        Self { levels: [0.0; BARS], last_ms: 0.0, window: (0..WINDOW).map(blackman).collect() }
    }
}

/// Fourier transform in place; the length is a power of two.
fn transform(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        for k in 0..half {
            let (sin, cos) = (-PI * k as f32 / half as f32).sin_cos();
            for start in (k..n).step_by(size) {
                let other = start + half;
                let (r, i) = (re[other] * cos - im[other] * sin, re[other] * sin + im[other] * cos);
                (re[other], im[other]) = (re[start] - r, im[start] - i);
                re[start] += r;
                im[start] += i;
            }
        }
        size *= 2;
    }
}

impl Visualizer {
    /// Take in the samples being heard, or silence.
    pub fn update(&mut self, now: f64, heard: Option<(&[f32], u32)>) {
        let decay = (-(now - self.last_ms).clamp(0.0, 1000.0) / RELEASE_MS).exp() as f32;
        self.last_ms = now;
        let mut fresh = [0.0; BARS];
        if let Some((samples, rate)) = heard {
            let mut re: Vec<f32> = samples.iter().zip(&self.window).map(|(sample, window)| sample * window).collect();
            re.resize(WINDOW, 0.0);
            let mut im = vec![0.0; WINDOW];
            transform(&mut re, &mut im);
            let level = |bin: usize| {
                let size = re[bin].hypot(im[bin]) / WINDOW as f32;
                ((20.0 * size.max(1e-9).log10() - FLOOR_DB) / (CEIL_DB - FLOOR_DB)).clamp(0.0, 1.0)
            };
            let bin_hz = rate as f32 / WINDOW as f32;
            for (i, fresh) in fresh.iter_mut().enumerate() {
                let hz = MIN_HZ + (MAX_HZ - MIN_HZ) / BARS as f32 * (i as f32 + 0.5);
                let bin = (hz / bin_hz).min((WINDOW / 2 - 2) as f32);
                let low = bin as usize;
                let value = level(low) + (level(low + 1) - level(low)) * bin.fract();
                *fresh = value * value;
            }
        }
        for (level, fresh) in self.levels.iter_mut().zip(fresh) {
            *level = fresh.max(*level * decay);
        }
    }

    pub fn draw(&self, canvas: &mut Canvas, u: Units, opacity: f32) {
        let width = u.w / BARS as f32;
        let paint = WHITE.alpha(OPACITY * opacity);
        for (i, level) in self.levels.iter().enumerate() {
            let height = level * u.h * HEIGHT;
            if height < 0.5 {
                continue;
            }
            let x = width * (i as f32 + 0.5);
            canvas.line((x, 0.0), (x, height), width / 2.0, true, paint);
            canvas.line((u.w - x, u.h), (u.w - x, u.h - height), width / 2.0, true, paint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lifts_its_bar() {
        let hz = 1000.0;
        let samples: Vec<f32> = (0..WINDOW).map(|i| (TAU * hz * i as f32 / 48000.0).sin() * 0.1).collect();
        let mut visualizer = Visualizer::default();
        visualizer.update(0.0, Some((&samples, 48000)));
        let top = (0..BARS).max_by(|a, b| visualizer.levels[*a].total_cmp(&visualizer.levels[*b])).unwrap();
        let wanted = (hz - MIN_HZ) / (MAX_HZ - MIN_HZ) * BARS as f32;
        assert!((top as f32 + 0.5 - wanted).abs() < 1.0, "{top} {wanted}");
        assert!(visualizer.levels[BARS - 1] < 0.01);
    }
}
