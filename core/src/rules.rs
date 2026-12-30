//! Judgement windows, scoring and easing. Mirrors public/modules/utils.js.

use serde::{Deserialize, Serialize};

pub const PRESS_WINDOW_FRAMES: f64 = 18.0;
pub const RELEASE_LATE_FRAMES: f64 = 16.0;

/// Hit radii, in screen widths.
pub const NOTE_RADIUS_RATIO: f64 = 1.0 / 40.0;
pub const BULLET_RADIUS_RATIO: f64 = 1.0 / 80.0;

const SCORE_BASE: f64 = 100_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Judge {
    Perfect,
    Great,
    Good,
    Bad,
    Miss,
}

impl Judge {
    pub fn name(self) -> &'static str {
        match self {
            Self::Perfect => "Perfect",
            Self::Great => "Great",
            Self::Good => "Good",
            Self::Bad => "Bad",
            Self::Miss => "Miss",
        }
    }
}

pub fn ms_to_frames(ms: f64) -> f64 {
    (ms * 60.0) / 1000.0
}

pub fn judge_press(frames: f64) -> Judge {
    match frames.abs() {
        f if f <= 3.0 => Judge::Perfect,
        f if f <= 7.0 => Judge::Great,
        f if f <= 12.0 => Judge::Good,
        f if f <= PRESS_WINDOW_FRAMES => Judge::Bad,
        _ => Judge::Miss,
    }
}

pub fn judge_wheel(frames: f64) -> Judge {
    match frames.abs() {
        f if f <= 5.0 => Judge::Perfect,
        f if f <= 12.0 => Judge::Great,
        f if f <= PRESS_WINDOW_FRAMES => Judge::Good,
        _ => Judge::Miss,
    }
}

pub fn judge_release(frames: f64) -> Judge {
    match frames {
        f if (-3.0..=5.0).contains(&f) => Judge::Perfect,
        f if (-8.0..=10.0).contains(&f) => Judge::Great,
        f if (-14.0..=RELEASE_LATE_FRAMES).contains(&f) => Judge::Good,
        f if f > RELEASE_LATE_FRAMES => Judge::Bad,
        _ => Judge::Miss,
    }
}

pub fn hold_tick_count(duration: f64) -> i32 {
    ((duration.ceil() as i32) - 1).max(0) + 2
}

pub fn rate_factor(rate: f64) -> f64 {
    if rate >= 1.0 { rate * 0.5 + 0.5 } else { rate * rate * 1.3 - 0.3 }
}

/// Points of one judged note, before they are added to the score. `combo` already counts the note.
pub fn note_points(judge: Judge, notes: usize, weight: f64, combo: u32, rate: f64) -> i64 {
    let base = (SCORE_BASE / notes as f64) * weight;
    let combo = f64::from(combo);
    let points = match judge {
        Judge::Perfect => base + combo * 5.0,
        Judge::Great => base * 0.8 + combo * 5.0,
        Judge::Good => base * 0.4 + combo * 3.0,
        Judge::Bad => base * 0.1,
        Judge::Miss => 0.0,
    };
    js_round(points * rate_factor(rate)) as i64
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub bad: u32,
    pub miss: u32,
    pub bullet: u32,
}

impl Counts {
    pub fn add(&mut self, judge: Judge) {
        *match judge {
            Judge::Perfect => &mut self.perfect,
            Judge::Great => &mut self.great,
            Judge::Good => &mut self.good,
            Judge::Bad => &mut self.bad,
            Judge::Miss => &mut self.miss,
        } += 1;
    }

    pub fn total(&self) -> u32 {
        self.perfect + self.great + self.good + self.bad + self.miss + self.bullet
    }

    /// Accuracy in percent with one decimal, as the server recalculates it.
    pub fn accuracy(&self) -> f64 {
        let hit = f64::from(self.perfect)
            + (f64::from(self.great) / 10.0) * 8.0
            + (f64::from(self.good) / 10.0) * 4.0
            + f64::from(self.bad) / 10.0;
        if self.total() == 0 {
            return 0.0;
        }
        to_fixed((hit / f64::from(self.total())) * 100.0, 1)
    }

    pub fn is_full_combo(&self) -> bool {
        self.bad == 0 && self.miss == 0 && self.bullet == 0
    }

    pub fn is_all_perfect(&self) -> bool {
        self.perfect != 0 && self.great == 0 && self.good == 0 && self.is_full_combo()
    }

    pub fn rank(&self) -> Rank {
        let accuracy = self.accuracy();
        match accuracy {
            a if a >= 98.0 && self.is_full_combo() => Rank::SS,
            a if a >= 95.0 => Rank::S,
            a if a >= 90.0 => Rank::A,
            a if a >= 80.0 => Rank::B,
            a if a >= 70.0 => Rank::C,
            _ => Rank::F,
        }
    }

    /// Medal bits. 1: clear, 2: full combo, 4: all perfect
    pub fn medal(&self) -> u8 {
        let mut medal = u8::from(self.rank() != Rank::F);
        if self.is_full_combo() {
            medal |= 2;
        }
        if self.is_all_perfect() {
            medal = 7;
        }
        medal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rank {
    SS,
    S,
    A,
    B,
    C,
    F,
}

impl Rank {
    pub fn name(self) -> &'static str {
        match self {
            Self::SS => "SS",
            Self::S => "S",
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::F => "F",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "SS" => Self::SS,
            "S" => Self::S,
            "A" => Self::A,
            "B" => Self::B,
            "C" => Self::C,
            "F" => Self::F,
            _ => return None,
        })
    }
}

/* ---- JavaScript number semantics ---------------------------------------- */

/// `Math.round`
pub fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// `Number(value.toFixed(digits))`, which rounds exact ties up.
pub fn to_fixed(value: f64, digits: usize) -> f64 {
    let exact = format!("{:.*}", digits + 30, value.abs());
    let rounded: f64 = format!("{:.digits$}", to_fixed_text(&exact, digits)).parse().unwrap_or(0.0);
    if value < 0.0 { -rounded } else { rounded }
}

/// `Number(value.toPrecision(digits))`, which rounds exact ties up.
pub fn to_precision(value: f64, digits: usize) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let exact = format!("{:.*e}", digits + 29, value.abs());
    let (mantissa, exponent) = exact.split_once('e').unwrap_or((&exact, "0"));
    let rounded: f64 = format!("{:.*}e{exponent}", digits - 1, to_fixed_text(mantissa, digits - 1))
        .parse()
        .unwrap_or(value);
    rounded.copysign(value)
}

/// Round a positive decimal number to `digits` decimals, exact ties up.
fn to_fixed_text(exact: &str, digits: usize) -> f64 {
    let point = exact.find('.').unwrap_or(exact.len());
    let cut = (point + 1 + digits).min(exact.len());
    let (kept, rest) = exact.split_at(cut);
    let kept: f64 = kept.parse().unwrap_or(0.0);
    let is_up = rest.as_bytes().first().is_some_and(|b| *b >= b'5');
    if is_up { kept + 10f64.powi(-(digits as i32)) } else { kept }
}

/* ---- Easing ------------------------------------------------------------- */

pub fn ease_in_quad(x: f64) -> f64 {
    x * x
}

pub fn ease_out_quad(x: f64) -> f64 {
    1.0 - (1.0 - x) * (1.0 - x)
}

pub fn ease_out_cubic(x: f64) -> f64 {
    1.0 - (1.0 - x).powi(3)
}

pub fn ease_out_quart(x: f64) -> f64 {
    1.0 - (1.0 - x).powi(4)
}

pub fn ease_out_expo(x: f64) -> f64 {
    if x >= 1.0 { 1.0 } else { 1.0 - 2f64.powf(-10.0 * x) }
}

pub fn ease_out_sine(x: f64) -> f64 {
    ((x * std::f64::consts::PI) / 2.0).sin()
}
