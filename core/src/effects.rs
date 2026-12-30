//! Short-lived effect data drawn by the renderer. Mirrors public/modules/factory.js.

use crate::motion::Point;
use crate::rules::Judge;
use std::f64::consts::PI;

pub const EXPLOSION_COUNT: usize = 3;
pub const EXPLOSION_SPEED: f64 = 30.0;
pub const EXPLOSION_MS: f64 = 1000.0;
pub const CLICK_MS: f64 = 500.0;
pub const MISS_CLICK_MS: f64 = 800.0;
pub const HIT_MS: f64 = 990.0;
pub const HOLD_PRESS_MS: f64 = 300.0;
pub const HOLD_TICK_MS: f64 = 320.0;
pub const JUDGE_MS: f64 = 700.0;
pub const MOTE_MS: f64 = 420.0;
const MOTE_INTERVAL_MS: f64 = 70.0;
const DUST_COUNT: usize = 12;
const FLICK_DUST_COUNT: usize = 6;
const FLICK_DUST_CONE: f64 = 0.7;
const DUST_RISE: f64 = 0.7;
const SPARK_COUNT: usize = 10;

/// xorshift64*, enough for scattering particles.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn range(&mut self, min: f64, max: f64) -> f64 {
        min + self.unit() * (max - min)
    }
}

#[derive(Debug, Clone)]
pub struct Explosion {
    pub from: Point,
    pub delta: Point,
    pub created_ms: f64,
}

#[derive(Debug, Clone)]
pub struct Dust {
    pub delay: f64,
    pub life_ms: f64,
    pub angle: f64,
    pub speed: f64,
    pub size: f64,
    pub phase: f64,
    /// 0: first skin color, 1: last skin color, 2: white
    pub color: u8,
}

#[derive(Debug, Clone)]
pub struct Spark {
    pub angle: f64,
    pub speed: f64,
    pub length: f64,
    pub delay: f64,
    pub life_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickKind {
    Empty,
    Tap,
    Flick { up: bool },
    HoldPress,
    HoldTick,
    HoldRelease,
}

#[derive(Debug, Clone)]
pub struct ClickEffect {
    pub kind: ClickKind,
    pub at: Point,
    pub judge: Judge,
    pub created_ms: f64,
    pub life_ms: f64,
    pub dust: Vec<Dust>,
    pub dust_rise: f64,
    pub sparks: Vec<Spark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Fast,
    Late,
}

#[derive(Debug, Clone)]
pub struct JudgeText {
    pub at: Point,
    pub judge: Judge,
    pub side: Option<Side>,
    pub created_ms: f64,
}

#[derive(Debug, Clone)]
pub struct Mote {
    pub created_ms: f64,
    pub angle: f64,
}

#[derive(Debug)]
pub struct Effects {
    pub explosions: Vec<Explosion>,
    pub clicks: Vec<ClickEffect>,
    pub judges: Vec<JudgeText>,
    rng: Rng,
}

impl Effects {
    pub fn new(seed: u64) -> Self {
        Self { explosions: Vec::new(), clicks: Vec::new(), judges: Vec::new(), rng: Rng::new(seed) }
    }

    pub fn clear(&mut self) {
        self.explosions.clear();
        self.clicks.clear();
        self.judges.clear();
    }

    pub fn expire(&mut self, now: f64) {
        self.explosions.retain(|p| now - p.created_ms < EXPLOSION_MS);
        self.clicks.retain(|p| now - p.created_ms < p.life_ms);
        self.judges.retain(|p| now - p.created_ms < JUDGE_MS);
    }

    pub fn explode(&mut self, at: Point, now: f64) {
        for _ in 0..EXPLOSION_COUNT {
            let angle = self.rng.range(0.0, PI * 2.0);
            let distance = EXPLOSION_SPEED * self.rng.range(0.8, 1.2);
            self.explosions.push(Explosion {
                from: at,
                delta: Point::new(angle.cos() * distance, angle.sin() * distance),
                created_ms: now,
            });
        }
    }

    pub fn judge(&mut self, at: Point, judge: Judge, side: Option<Side>, now: f64) {
        self.judges.push(JudgeText { at, judge, side, created_ms: now });
    }

    pub fn click(&mut self, kind: ClickKind, at: Point, judge: Judge, now: f64) {
        let mut effect = ClickEffect {
            kind,
            at,
            judge,
            created_ms: now,
            life_ms: HIT_MS,
            dust: Vec::new(),
            dust_rise: DUST_RISE,
            sparks: Vec::new(),
        };
        match kind {
            ClickKind::Empty => effect.life_ms = CLICK_MS,
            ClickKind::HoldTick => effect.life_ms = HOLD_TICK_MS,
            _ if judge == Judge::Miss => effect.life_ms = MISS_CLICK_MS,
            ClickKind::HoldPress => effect.life_ms = HOLD_PRESS_MS,
            ClickKind::Tap => effect.dust = self.dust(DUST_COUNT, 0.0, PI),
            ClickKind::Flick { up } => {
                effect.dust_rise = 0.0;
                effect.dust = self.dust(FLICK_DUST_COUNT, if up { -PI / 2.0 } else { PI / 2.0 }, FLICK_DUST_CONE);
            }
            ClickKind::HoldRelease => {
                effect.dust = self.dust(DUST_COUNT, 0.0, PI);
                effect.sparks = (0..SPARK_COUNT)
                    .map(|i| Spark {
                        angle: (i as f64 / SPARK_COUNT as f64) * PI * 2.0 + self.rng.range(-0.2, 0.2),
                        speed: self.rng.range(6.0, 10.0),
                        length: self.rng.range(0.5, 0.9),
                        delay: self.rng.range(0.0, 25.0),
                        life_ms: self.rng.range(300.0, 420.0),
                    })
                    .collect();
            }
        }
        self.clicks.push(effect);
    }

    fn dust(&mut self, count: usize, angle: f64, cone: f64) -> Vec<Dust> {
        (0..count)
            .map(|_| Dust {
                delay: self.rng.range(0.0, 40.0),
                life_ms: self.rng.range(600.0, 950.0),
                angle: angle + self.rng.range(-cone, cone),
                speed: self.rng.range(3.0, 7.5),
                size: self.rng.range(0.05, 0.1),
                phase: self.rng.range(0.0, PI * 2.0),
                color: (self.rng.unit() * 3.0) as u8,
            })
            .collect()
    }

    /// Spawn and expire the particles that gather into a held note.
    pub fn motes(&mut self, motes: &mut Vec<Mote>, next_ms: &mut f64, now: f64) {
        motes.retain(|m| now - m.created_ms < MOTE_MS);
        if now >= *next_ms {
            *next_ms = now + MOTE_INTERVAL_MS;
            motes.push(Mote { created_ms: now, angle: self.rng.range(0.0, PI * 2.0) });
        }
    }
}
