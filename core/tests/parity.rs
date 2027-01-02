//! Compares the rules with values the web game's modules gave (see fixtures/generate.mjs).

use serde_json::Value;
use std::sync::Arc;
use urlate_core::autoplay::AutoPlay;
use urlate_core::motion::{Point, bullet_angle, bullet_pos, note_progress};
use urlate_core::pattern::{Pattern, Timing, pattern_hash};
use urlate_core::play::{Key, Moment, Options, Play};
use urlate_core::rules::{Judge, js_round, judge_press, judge_release, judge_wheel, to_fixed, to_precision};
use urlate_core::sweep::{BulletSpan, CursorSweep, first_hit};

const CHART: &str = include_str!("fixtures/chart.json");

fn expected() -> Value {
    serde_json::from_str(include_str!("fixtures/expected.json")).unwrap()
}

fn chart() -> (Pattern, Timing) {
    let pattern = Pattern::parse(CHART).unwrap();
    let timing = Timing::new(&pattern);
    (pattern, timing)
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().unwrap().iter()
}

fn point(value: &Value) -> Point {
    Point::new(value["x"].as_f64().unwrap(), value["y"].as_f64().unwrap())
}

#[track_caller]
fn close(actual: f64, expected: &Value) {
    let expected = expected.as_f64().unwrap();
    let slack = 1e-9 * expected.abs().max(1.0);
    assert!((actual - expected).abs() <= slack, "{actual} is not {expected}");
}

#[test]
fn chart_hash() {
    assert_eq!(pattern_hash(CHART.as_bytes()), expected()["hash"]);
}

#[test]
fn timing() {
    let (_, timing) = chart();
    for row in rows(&expected()["timings"]) {
        let beat = row[0].as_f64().unwrap();
        close(timing.bpm_at(beat), &row[1]);
        close(timing.opacity_at(beat), &row[2]);
        close(timing.speed_at(beat), &row[3]);
        close(timing.ms_at(beat), &row[4]);
        close(timing.beat_at(beat * 400.0), &row[5]);
    }
    let expected = expected();
    let beats: Vec<f64> = rows(&expected["timings"]).map(|row| row[0].as_f64().unwrap()).collect();
    for (pair, row) in beats.windows(2).zip(rows(&expected["changes"])) {
        let changes = timing.speed_changes(pair[0], pair[1]);
        assert_eq!(changes.len(), row.as_array().unwrap().len());
        changes.iter().zip(rows(row)).for_each(|(change, beat)| close(*change, beat));
    }
}

#[test]
fn positions() {
    let (pattern, timing) = chart();
    for (bullet, row) in pattern.bullets.iter().zip(rows(&expected()["positions"])) {
        let at = bullet_pos(bullet, row[0].as_f64().unwrap(), &timing);
        close(at.x, &row[1]);
        close(at.y, &row[2]);
        close(bullet_angle(bullet), &row[3]);
    }
    for (note, row) in pattern.notes.iter().zip(rows(&expected()["progress"])) {
        let progress = note_progress(note, row[0].as_f64().unwrap(), 2.0);
        close(progress.head, &row[1]);
        close(progress.end, &row[2]);
    }
}

#[test]
fn judgement() {
    for row in rows(&expected()["judges"]) {
        let frames = row[0].as_f64().unwrap();
        assert_eq!(judge_press(frames).name(), row[1], "press {frames}");
        assert_eq!(judge_wheel(frames).name(), row[2], "wheel {frames}");
        assert_eq!(judge_release(frames).name(), row[3], "release {frames}");
    }
}

#[test]
fn numbers() {
    for row in rows(&expected()["numbers"]) {
        let value = row[0].as_f64().unwrap();
        assert_eq!(to_fixed(value, 1), row[1].as_f64().unwrap(), "{value}");
        assert_eq!(to_fixed(value, 2), row[2].as_f64().unwrap(), "{value}");
        assert_eq!(to_precision(value, 3), row[3].as_f64().unwrap(), "{value}");
        assert_eq!(js_round(value), row[4].as_f64().unwrap(), "{value}");
    }
}

#[test]
fn sweep() {
    let mut sweep = CursorSweep::default();
    for step in rows(&expected()["steps"]) {
        for m in rows(&step["moves"]) {
            sweep.record_move(m[0].as_f64().unwrap(), Point::new(m[1].as_f64().unwrap(), m[2].as_f64().unwrap()));
        }
        let t = step["t"].as_f64().unwrap();
        let Some(path) = sweep.advance(t, t * 1.2, point(&step["cursor"])) else {
            assert!(step["path"].is_null());
            continue;
        };
        close(path.from_ms, &step["path"]["fromMs"]);
        assert_eq!(path.points.len(), step["path"]["points"].as_array().unwrap().len());
        for (p, row) in path.points.iter().zip(rows(&step["path"]["points"])) {
            close(p.u, &row["u"]);
            close(p.at.x, &row["x"]);
            close(p.at.y, &row["y"]);
        }
        let span = BulletSpan {
            u0: step["span"]["u0"].as_f64().unwrap(),
            u1: step["span"]["u1"].as_f64().unwrap(),
            from: point(&step["span"]["from"]),
            to: point(&step["span"]["to"]),
        };
        match first_hit(&path.points, span, 2.5, 0.5625) {
            None => assert!(step["hit"].is_null()),
            Some(hit) => {
                close(hit.u, &step["hit"]["u"]);
                close(hit.cursor.x, &step["hit"]["cursor"]["x"]);
                close(hit.bullet.y, &step["hit"]["bullet"]["y"]);
            }
        }
    }
}

#[test]
fn auto_play_route() {
    let pattern = Arc::new(Pattern::parse(CHART).unwrap());
    let mut play = Play::new(&pattern, Options { auto: true, ..Options::default() }, 1);
    play.set_screen(1920.0, 1080.0);
    let mut pilot = AutoPlay::default();
    let expected = expected();
    let mut track = rows(&expected["track"]);
    for frame in 0..900 {
        let ms = f64::from(frame) * (1000.0 / 60.0);
        let now = Moment { wall_ms: ms, song_ms: ms };
        pilot.step(&mut play, now);
        if frame % 5 == 0 {
            let row = track.next().unwrap();
            assert!((play.cursor.x - row[0].as_f64().unwrap()).abs() < 1e-6, "x at frame {frame}");
            assert!((play.cursor.y - row[1].as_f64().unwrap()).abs() < 1e-6, "y at frame {frame}");
        }
        play.frame(now, true);
    }
}

#[test]
fn hit_timings() {
    let pattern = Arc::new(Pattern::parse(CHART).unwrap());
    let options = Options { rate: 2.0, sound_offset: 30.0, ..Options::default() };
    let mut play = Play::new(&pattern, options, 1);
    play.set_screen(1920.0, 1080.0);
    let i = pattern.notes.iter().position(|note| !note.is_wheel() && !note.is_hold()).unwrap();
    let note = &pattern.notes[i];
    play.move_cursor(Point::new(note.x, note.y), 0.0);
    let due = play.timing().ms_at(note.beat) + pattern.information.offset + 30.0;
    let now = Moment { wall_ms: 0.0, song_ms: due - 40.0 };
    play.press(Key::Keyboard(90), "z", now, true);
    let [hit] = play.timings[..] else { panic!("{:?}", play.timings) };
    assert!((hit.ms - now.song_ms).abs() < 1e-3);
    assert!((hit.delta_ms + 20.0).abs() < 1e-3);
    assert_eq!(hit.judge, Judge::Perfect);
}
