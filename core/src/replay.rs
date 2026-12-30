//! Replay log sent with a record. The server re-judges it, so the format must match
//! `logEvent` and `encodeCursorTrack` in public/js/player.js.

use crate::motion::Point;
use crate::rules::to_fixed;
use serde_json::{Value, json};

pub const REPLAY_VERSION: u32 = 2;
const CURSOR_HZ: f64 = 30.0;
const CURSOR_INTERVAL_MS: f64 = 1000.0 / CURSOR_HZ;
const CURSOR_SCALE: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Press,
    Release,
    Miss,
    Bullet,
    Empty,
    Up,
    Pause,
    Resume,
}

impl EventKind {
    fn name(self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Release => "release",
            Self::Miss => "miss",
            Self::Bullet => "bullet",
            Self::Empty => "empty",
            Self::Up => "up",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Event {
    pub song_ms: f64,
    pub wall_ms: f64,
    pub kind: EventKind,
    /// Note or bullet index
    pub index: Option<usize>,
    pub cursor: Point,
    pub judge: &'static str,
    pub key: String,
}

#[derive(Debug, Clone, Default)]
pub struct ReplaySettings {
    pub sound_offset: f64,
    pub display_offset: f64,
    pub sens: f64,
    pub input_keys: i64,
    pub mouse: bool,
    pub raw_input: bool,
    pub canvas_width: f64,
    pub canvas_height: f64,
    pub pixel_ratio: f64,
    pub canvas_res: f64,
    pub song_ms: f64,
    pub pattern_hash: String,
}

#[derive(Debug, Default)]
pub struct Replay {
    pub events: Vec<Event>,
    cursor: Vec<[i64; 4]>,
    next_cursor_ms: f64,
}

impl Replay {
    pub fn clear(&mut self) {
        self.events.clear();
        self.cursor.clear();
        self.next_cursor_ms = 0.0;
    }

    /// Keep a cursor position, at most once per 1/30 second. Times are in ms since the play started.
    pub fn sample_cursor(&mut self, wall_ms: f64, song_ms: f64, cursor: Point) {
        if wall_ms < self.next_cursor_ms {
            return;
        }
        self.next_cursor_ms = ((wall_ms / CURSOR_INTERVAL_MS).floor() + 1.0) * CURSOR_INTERVAL_MS;
        self.cursor.push([
            wall_ms.round() as i64,
            song_ms.round() as i64,
            (cursor.x * CURSOR_SCALE).round() as i64,
            (cursor.y * CURSOR_SCALE).round() as i64,
        ]);
    }

    pub fn to_json(&self, client: &str, settings: &ReplaySettings) -> Value {
        let events: Vec<Value> = self
            .events
            .iter()
            .map(|e| {
                json!([
                    to_fixed(e.song_ms, 2),
                    to_fixed(e.wall_ms, 1),
                    e.kind.name(),
                    e.index.map_or(-1, |i| i as i64),
                    to_fixed(e.cursor.x, 2),
                    to_fixed(e.cursor.y, 2),
                    e.judge,
                    e.key,
                ])
            })
            .collect();
        let mut previous = [0; 4];
        let mut track = Vec::with_capacity(self.cursor.len() * 4);
        for sample in &self.cursor {
            track.extend(sample.iter().zip(previous).map(|(now, before)| now - before));
            previous = *sample;
        }
        json!({
            "v": REPLAY_VERSION,
            "client": client,
            "settings": {
                "soundOffset": settings.sound_offset,
                "displayOffset": settings.display_offset,
                "sens": settings.sens,
                "inputKeys": settings.input_keys,
                "mouse": settings.mouse,
                "rawInput": settings.raw_input,
                "canvasWidth": settings.canvas_width,
                "canvasHeight": settings.canvas_height,
                "pixelRatio": settings.pixel_ratio,
                "canvasRes": settings.canvas_res,
                "songMs": settings.song_ms.round(),
                "patternHash": settings.pattern_hash,
            },
            "events": events,
            "cursor": { "hz": CURSOR_HZ, "scale": CURSOR_SCALE, "data": track },
        })
    }
}
