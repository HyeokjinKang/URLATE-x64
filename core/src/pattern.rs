//! Chart files and their timing. Mirrors public/modules/pattern.js.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub const NOTE_TAP: u8 = 0;
pub const NOTE_WHEEL: u8 = 1;
pub const NOTE_HOLD: u8 = 2;

pub const TRIGGER_REMOVE_BULLET: i32 = 0;
pub const TRIGGER_CLEAR_BULLETS: i32 = 1;
pub const TRIGGER_BPM: i32 = 2;
pub const TRIGGER_OPACITY: i32 = 3;
pub const TRIGGER_SPEED: i32 = 4;
pub const TRIGGER_TEXT: i32 = 5;
pub const TRIGGER_END: i32 = 6;
/// A trigger whose type isn't chosen yet.
pub const TRIGGER_NONE: i32 = -1;

fn as_number(value: &Value) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => 0.0,
    }
}

fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(as_number(&Value::deserialize(d)?))
}

fn integer<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    Ok(as_number(&Value::deserialize(d)?) as i32)
}

fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn is_left<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_str() == Some("L"))
}

/// Whole numbers are written without a fraction, like JavaScript does.
fn write_number<S: Serializer>(value: &f64, s: S) -> Result<S::Ok, S::Error> {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    if value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER {
        return s.serialize_i64(*value as i64);
    }
    s.serialize_f64(*value)
}

fn write_side<S: Serializer>(is_left: &bool, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(if *is_left { "L" } else { "R" })
}

fn write_weight<S: Serializer>(weight: &str, s: S) -> Result<S::Ok, S::Error> {
    match weight.parse::<i64>() {
        Ok(number) => s.serialize_i64(number),
        Err(_) => s.serialize_str(weight),
    }
}

fn one() -> f64 {
    1.0
}

fn up() -> i32 {
    1
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Information {
    #[serde(default, deserialize_with = "text")]
    pub version: String,
    #[serde(default, deserialize_with = "text")]
    pub track: String,
    #[serde(default, deserialize_with = "text")]
    pub producer: String,
    #[serde(default, deserialize_with = "text")]
    pub author: String,
    #[serde(default, deserialize_with = "text")]
    pub comment: String,
    #[serde(deserialize_with = "number", serialize_with = "write_number")]
    pub bpm: f64,
    #[serde(deserialize_with = "number", serialize_with = "write_number")]
    pub speed: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub offset: f64,
    /// Keys this version doesn't know.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(deserialize_with = "number", serialize_with = "write_number")]
    pub beat: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub x: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub y: f64,
    #[serde(default, rename = "value", deserialize_with = "integer")]
    pub kind: i32,
    /// Wheel direction. 1: up, -1: down
    #[serde(default = "up", deserialize_with = "integer")]
    pub direction: i32,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub duration: f64,
}

impl Note {
    pub fn is_wheel(&self) -> bool {
        self.kind == i32::from(NOTE_WHEEL)
    }

    pub fn is_hold(&self) -> bool {
        self.kind == i32::from(NOTE_HOLD)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bullet {
    #[serde(deserialize_with = "number", serialize_with = "write_number")]
    pub beat: f64,
    #[serde(rename = "direction", deserialize_with = "is_left", serialize_with = "write_side")]
    pub from_left: bool,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub location: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub angle: f64,
    #[serde(default = "one", deserialize_with = "number", serialize_with = "write_number")]
    pub speed: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(deserialize_with = "number", serialize_with = "write_number")]
    pub beat: f64,
    #[serde(rename = "value", deserialize_with = "integer")]
    pub kind: i32,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub num: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub bpm: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub opacity: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub speed: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub duration: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub x: f64,
    #[serde(default, deserialize_with = "number", serialize_with = "write_number")]
    pub y: f64,
    #[serde(default, deserialize_with = "text")]
    pub align: String,
    #[serde(default, deserialize_with = "text")]
    pub valign: String,
    #[serde(default, deserialize_with = "text", serialize_with = "write_weight")]
    pub weight: String,
    #[serde(default, deserialize_with = "text")]
    pub size: String,
    #[serde(default, deserialize_with = "text")]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub information: Information,
    #[serde(rename = "patterns")]
    pub notes: Vec<Note>,
    pub bullets: Vec<Bullet>,
    pub triggers: Vec<Trigger>,
    /// Keys this version doesn't know.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug)]
pub enum PatternError {
    Json(serde_json::Error),
    Version(String),
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "Broken pattern file: {e}"),
            Self::Version(v) => write!(f, "Unsupported pattern version: {v}"),
        }
    }
}

impl std::error::Error for PatternError {}

fn version_of(version: &str) -> (u32, u32) {
    let mut parts = version.split('.');
    let part = |p: Option<&str>, missing| match p {
        None => missing,
        Some(p) => {
            let digits: String = p.trim().chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or(missing)
        }
    };
    if version.is_empty() {
        return (1, 0);
    }
    (part(parts.next(), 1), part(parts.next(), 0))
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let mut pattern: Pattern = serde_json::from_str(text).map_err(PatternError::Json)?;
        let (major, minor) = version_of(&pattern.information.version);
        if major != 1 {
            return Err(PatternError::Version(pattern.information.version));
        }
        for trigger in &mut pattern.triggers {
            if matches!(trigger.kind, TRIGGER_BPM | TRIGGER_OPACITY | TRIGGER_SPEED) {
                trigger.duration = if minor >= 1 { trigger.duration.max(0.0) } else { 0.0 };
            }
        }
        Ok(pattern)
    }

    /// The chart as the web editor writes it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Beat of the end trigger, if the chart has one.
    pub fn end_beat(&self) -> Option<f64> {
        self.triggers.iter().find(|t| t.kind == TRIGGER_END).map(|t| t.beat)
    }
}

/// SHA-256 of the chart file, as the server compares it.
pub fn pattern_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/* ---- Beat search -------------------------------------------------------- */

pub trait OnBeat {
    fn beat(&self) -> f64;
}

macro_rules! on_beat {
    ($($t:ty),*) => {$(impl OnBeat for $t {
        fn beat(&self) -> f64 {
            self.beat
        }
    })*};
}
on_beat!(Note, Bullet, Trigger);

pub fn lower_bound<T: OnBeat>(items: &[T], beat: f64) -> usize {
    let beat = beat.max(0.0);
    items.partition_point(|item| item.beat() < beat)
}

pub fn upper_bound<T: OnBeat>(items: &[T], beat: f64) -> usize {
    items.partition_point(|item| item.beat() <= beat)
}

/* ---- Timing ------------------------------------------------------------- */

#[derive(Debug, Clone)]
struct Segment {
    beat: f64,
    from: f64,
    to: f64,
    duration: f64,
    /// Song time in ms (BPM) or travelled area (speed) at `beat`.
    base: f64,
}

impl Segment {
    fn value(&self, beat: f64) -> f64 {
        if self.duration <= 0.0 || beat >= self.beat + self.duration {
            return self.to;
        }
        self.from + ((self.to - self.from) * (beat - self.beat)) / self.duration
    }

    fn area(&self, beat: f64) -> f64 {
        let span = beat - self.beat;
        if self.duration <= 0.0 {
            return span * self.to;
        }
        if span <= self.duration {
            return (span * (self.from + self.value(beat))) / 2.0;
        }
        (self.duration * (self.from + self.to)) / 2.0 + (span - self.duration) * self.to
    }

    fn ms(&self, beat: f64) -> f64 {
        let span = beat - self.beat;
        if self.duration <= 0.0 {
            return (span * 60000.0) / self.to;
        }
        let ramp_span = span.min(self.duration);
        let slope = (self.to - self.from) / self.duration;
        let ramp_ms = if slope == 0.0 {
            (ramp_span * 60000.0) / self.from
        } else {
            (60000.0 / slope) * (self.value(self.beat + ramp_span) / self.from).ln()
        };
        ramp_ms + ((span - self.duration).max(0.0) * 60000.0) / self.to
    }

    fn beat_at(&self, ms: f64) -> f64 {
        let elapsed = ms - self.base;
        if self.duration > 0.0 {
            let ramp_ms = self.ms(self.beat + self.duration);
            if elapsed < ramp_ms {
                let slope = (self.to - self.from) / self.duration;
                if slope == 0.0 {
                    return self.beat + (elapsed * self.from) / 60000.0;
                }
                return self.beat + (self.from * ((elapsed * slope) / 60000.0).exp_m1()) / slope;
            }
            return self.beat + self.duration + ((elapsed - ramp_ms) * self.to) / 60000.0;
        }
        self.beat + (elapsed * self.to) / 60000.0
    }
}

fn build_curve(triggers: &[Trigger], kind: i32, base: f64, value: fn(&Trigger) -> f64) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for trigger in triggers.iter().filter(|t| t.kind == kind) {
        let from = segments.last().map_or(base, |s| s.value(trigger.beat));
        segments.push(Segment {
            beat: trigger.beat,
            from,
            to: value(trigger),
            duration: trigger.duration.max(0.0),
            base: 0.0,
        });
    }
    segments
}

fn segment_at(segments: &[Segment], beat: f64) -> Option<&Segment> {
    segments.partition_point(|s| s.beat <= beat).checked_sub(1).map(|i| &segments[i])
}

#[derive(Debug, Clone)]
pub struct Timing {
    base_bpm: f64,
    base_speed: f64,
    bpms: Vec<Segment>,
    opacities: Vec<Segment>,
    speeds: Vec<Segment>,
}

impl Timing {
    pub fn new(pattern: &Pattern) -> Self {
        let base_bpm = pattern.information.bpm;
        let base_speed = pattern.information.speed;
        let triggers = &pattern.triggers;
        let mut bpms = build_curve(triggers, TRIGGER_BPM, base_bpm, |t| t.bpm);
        let opacities = build_curve(triggers, TRIGGER_OPACITY, 1.0, |t| t.opacity);
        let mut speeds = build_curve(triggers, TRIGGER_SPEED, base_speed, |t| t.speed);

        let mut ms = 0.0;
        for i in 0..bpms.len() {
            let beat = bpms[i].beat;
            ms += if i == 0 { (beat * 60000.0) / base_bpm } else { bpms[i - 1].ms(beat) };
            bpms[i].base = ms;
        }
        let mut area = 0.0;
        for i in 0..speeds.len() {
            let beat = speeds[i].beat;
            area += if i == 0 { beat * base_speed } else { speeds[i - 1].area(beat) };
            speeds[i].base = area;
        }

        Self { base_bpm, base_speed, bpms, opacities, speeds }
    }

    pub fn bpm_at(&self, beat: f64) -> f64 {
        segment_at(&self.bpms, beat).map_or(self.base_bpm, |s| s.value(beat))
    }

    pub fn opacity_at(&self, beat: f64) -> f64 {
        segment_at(&self.opacities, beat).map_or(1.0, |s| s.value(beat))
    }

    pub fn speed_at(&self, beat: f64) -> f64 {
        segment_at(&self.speeds, beat).map_or(self.base_speed, |s| s.value(beat))
    }

    pub fn ms_at(&self, beat: f64) -> f64 {
        segment_at(&self.bpms, beat).map_or((beat * 60000.0) / self.base_bpm, |s| s.base + s.ms(beat))
    }

    pub fn beat_at(&self, ms: f64) -> f64 {
        match self.bpms.partition_point(|s| s.base <= ms).checked_sub(1) {
            None => (ms * self.base_bpm) / 60000.0,
            Some(i) => self.bpms[i].beat_at(ms),
        }
    }

    fn area_at(&self, beat: f64) -> f64 {
        segment_at(&self.speeds, beat).map_or(beat * self.base_speed, |s| s.base + s.area(beat))
    }

    /// Distance a bullet of speed 1 travels between two beats, before scaling.
    pub fn distance(&self, from_beat: f64, to_beat: f64) -> f64 {
        self.area_at(to_beat) - self.area_at(from_beat)
    }

    /// Beats strictly between two beats where the bullet speed jumps or a gradual change starts or ends.
    pub fn speed_changes(&self, from_beat: f64, to_beat: f64) -> Vec<f64> {
        let mut beats = Vec::new();
        let first = self.speeds.partition_point(|s| s.beat <= from_beat).saturating_sub(1);
        for i in first..self.speeds.len() {
            let Segment { beat, duration, .. } = self.speeds[i];
            if beat >= to_beat {
                break;
            }
            if beat > from_beat {
                beats.push(beat);
            }
            let end = beat + duration;
            let next = self.speeds.get(i + 1).map_or(f64::INFINITY, |s| s.beat);
            if duration > 0.0 && end > from_beat && end < to_beat.min(next) {
                beats.push(end);
            }
        }
        beats
    }
}
