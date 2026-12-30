//! Plays a chart without a screen and prints the record a client would send, for checking against the server.
//!
//! cargo run --release --example simulate -- <chart.json> <auto|human> <fps> <rate> <seed> [pauses]

use serde_json::json;
use std::sync::Arc;
use urlate_core::autoplay::AutoPlay;
use urlate_core::effects::Rng;
use urlate_core::motion::Point;
use urlate_core::pattern::{Pattern, pattern_hash};
use urlate_core::play::{Key, Moment, Options, Play};
use urlate_core::replay::ReplaySettings;

const LEAD_IN_MS: f64 = 2000.0;
const POLL_MS: f64 = 1.0;
const PAUSE_MS: f64 = 1500.0;

enum Action {
    Move(Point),
    Press(Key, &'static str),
    Release(Key),
}

fn human_script(play: &Play, rate: f64, rng: &mut Rng) -> Vec<(f64, Action)> {
    let offset = play.pattern().information.offset + play.options.sound_offset;
    let mut script = Vec::new();
    for (i, note) in play.pattern().notes.iter().enumerate() {
        if rng.unit() < 0.03 {
            continue;
        }
        let spread = if rng.unit() < 0.8 { 40.0 } else { 280.0 };
        let hit = play.timing().ms_at(note.beat) / rate + rng.range(-spread, spread);
        let aim = Point::new(note.x + rng.range(-3.0, 3.0), note.y + rng.range(-5.0, 5.0));
        script.push((hit - 4.0, Action::Move(aim)));
        if note.is_wheel() {
            let key = if note.direction == 1 { (Key::WheelUp, "↑") } else { (Key::WheelDown, "↓") };
            script.push((hit, Action::Press(key.0, key.1)));
            continue;
        }
        let key = Key::Keyboard(i as u32 % 12);
        script.push((hit, Action::Press(key, "X")));
        let up = if note.is_hold() {
            play.timing().ms_at(note.beat + note.duration) / rate + rng.range(-300.0, 330.0)
        } else {
            hit + rng.range(20.0, 90.0)
        };
        script.push((up.max(hit + 5.0), Action::Release(key)));
        if rng.unit() < 0.05 {
            let empty = Key::Mouse(9);
            script.push((up + 30.0, Action::Press(empty, "M9")));
            script.push((up + 60.0, Action::Release(empty)));
        }
    }
    for step in &mut script {
        step.0 += LEAD_IN_MS + offset / rate;
    }
    script.sort_by(|a, b| a.0.total_cmp(&b.0));
    script
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).expect("chart file");
    let pattern = Arc::new(Pattern::parse(std::str::from_utf8(&bytes).unwrap()).expect("chart"));
    let auto = args[2] == "auto";
    let fps: f64 = args[3].parse().unwrap();
    let rate: f64 = args[4].parse().unwrap();
    let seed: u64 = args[5].parse().unwrap();
    let pauses: u32 = args.get(6).map_or(0, |p| p.parse().unwrap());

    let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let options = Options { rate, auto, sound_offset: 12.0, display_offset: 8.0, ..Options::default() };
    let mut play = Play::new(&pattern, options.clone(), seed);
    play.set_screen(1920.0, 1080.0);
    let script = if auto { Vec::new() } else { human_script(&play, rate, &mut rng) };
    let mut script = script.into_iter().peekable();
    let last = pattern.notes.iter().map(|n| n.beat + n.duration).fold(0.0, f64::max);
    let end = pattern.end_beat().unwrap_or(last + 4.0).max(last);
    let length = play.timing().ms_at(end) / rate + LEAD_IN_MS + 3000.0;

    let mut pilot = AutoPlay::default();
    let mut paused_ms = 0.0;
    let mut pause_at: Vec<f64> = (1..=pauses).map(|i| length * f64::from(i) / f64::from(pauses + 1)).collect();
    let mut next_frame = 0.0;
    let mut wall = 0.0;
    let mut end_ms = length;
    while wall < length {
        let clock = wall + paused_ms;
        let at = Moment { wall_ms: clock, song_ms: ((wall - LEAD_IN_MS) * rate).max(0.0) };
        let playing = wall >= LEAD_IN_MS;
        if playing && !play.is_started() {
            play.start(clock);
        }
        if playing && pause_at.first().is_some_and(|p| wall >= *p) {
            pause_at.remove(0);
            play.pause(at);
            paused_ms += PAUSE_MS;
            play.resume(Moment { wall_ms: wall + paused_ms, song_ms: at.song_ms });
            continue;
        }
        while script.peek().is_some_and(|(t, _)| *t <= wall) {
            match script.next().unwrap().1 {
                Action::Move(to) => play.move_cursor(to, clock),
                Action::Press(key, label) => play.press(key, label, at, playing),
                Action::Release(key) => play.release(key, at, playing),
            }
        }
        if wall >= next_frame {
            next_frame += 1000.0 / fps;
            if auto && playing {
                pilot.step(&mut play, at);
            }
            play.frame(at, playing);
            if play.take_cues().finished {
                end_ms = wall;
                break;
            }
        }
        wall += POLL_MS;
    }

    let settings = ReplaySettings {
        sound_offset: options.sound_offset,
        display_offset: options.display_offset,
        sens: 1.0,
        canvas_width: 1920.0,
        canvas_height: 1080.0,
        pixel_ratio: 1.0,
        canvas_res: 100.0,
        song_ms: play.timing().ms_at(end) + 5000.0,
        pattern_hash: pattern_hash(&bytes),
        ..ReplaySettings::default()
    };
    let counts = play.counts;
    println!(
        "{}",
        json!({
            "score": play.score,
            "maxCombo": play.max_combo,
            "rate": rate,
            "counts": counts,
            "accuracy": counts.accuracy(),
            "rank": counts.rank().name(),
            "medal": counts.medal(),
            "serverMs": end_ms - LEAD_IN_MS + paused_ms,
            "pausedMs": paused_ms,
            "pauses": pauses,
            "record": play.replay.to_json("native-test", &settings),
        })
    );
}
