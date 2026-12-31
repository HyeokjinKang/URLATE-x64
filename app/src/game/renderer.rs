//! The play field and its overlays. Mirrors public/modules/renderer.js.

use super::effects;
use super::layers::Layers;
use super::skin::{DIFFICULTIES, Skin, TUTORIAL};
use crate::gfx::{Align, Baseline, Canvas, Color, Family, Fonts, Paint, Rect, Style, Texture, WHITE};
use crate::settings::HiddenJudges;
use crate::ui::art::Art;
use crate::ui::ease::EASE;
use std::f32::consts::PI;
use std::sync::Arc;
use urlate_core::motion::{Point, bullet_angle, bullet_pos};
use urlate_core::pattern::{TRIGGER_TEXT, Trigger, lower_bound, upper_bound};
use urlate_core::play::{FinalEffect, KeyResult, Play};
use urlate_core::rules::{Judge, NOTE_RADIUS_RATIO, ease_out_quad, ease_out_quart, ease_out_sine, to_fixed};

const UP: Color = Color::rgb(0xFF8A5C);
const DOWN: Color = Color::rgb(0x5CC8FF);
const NEW_RECORD: Color = Color::rgb(0x35C692);
const FLASH: Color = Color::rgb(0xFF6464);
const RELEASE_MS: f64 = 100.0;
const FINAL_EFFECT_MS: f64 = 2000.0;
const FLASH_MS: f64 = 500.0;
const MEDAL_MS: f64 = 1000.0;

/// Measures shared by everything drawn on the play field.
pub struct Stage<'a> {
    pub now: f64,
    pub width: f32,
    pub height: f32,
    /// A thousandth of the screen width
    pub unit: f32,
    pub note: f32,
    pub cursor: f32,
    pub skin: &'a Skin,
}

impl Stage<'_> {
    pub fn at(&self, point: Point) -> (f32, f32) {
        (self.width / 200.0 * (point.x as f32 + 100.0), self.height / 200.0 * (point.y as f32 + 100.0))
    }
}

/// What the renderer needs to know besides the play itself.
pub struct View<'a> {
    pub now: f64,
    /// Beat shown on screen
    pub beats: f64,
    /// Share of the song that has passed
    pub progress: f64,
    /// 0: EZ, 1: MID, 2: HARD, None: tutorial
    pub difficulty: Option<usize>,
    pub album: Option<&'a Arc<Texture>>,
    pub fps: Option<u32>,
    pub resume_point: Option<Point>,
    pub hidden_judges: &'a HiddenJudges,
    pub hides_text: bool,
    pub cursor_scale: f64,
}

/// A value that jumps when it changes.
#[derive(Default)]
struct Watched {
    value: Option<f64>,
    direction: f64,
    changed_ms: f64,
}

#[derive(Clone, Copy, Default)]
struct Change {
    highlight: f32,
    is_up: bool,
}

impl Watched {
    fn update(&mut self, value: f64, now: f64) -> Change {
        if let Some(before) = self.value
            && before != value
        {
            self.direction = value - before;
            self.changed_ms = now;
        }
        self.value = Some(value);
        let is_changed = self.changed_ms != 0.0;
        let highlight = if is_changed { (1.0 - (now - self.changed_ms) / 800.0).max(0.0) } else { 0.0 };
        Change { highlight: highlight as f32, is_up: self.direction > 0.0 }
    }
}

#[derive(Default)]
struct Meters {
    shown_score: f64,
    from_score: f64,
    score: i64,
    score_ms: f64,
    combo: u32,
    combo_ms: f64,
    speed: Watched,
    bpm: Watched,
    flash_ms: f64,
    /// When the all perfect and the full combo medal dropped
    medals_lost_ms: [Option<f64>; 2],
}

pub struct Renderer {
    pub skin: Skin,
    layers: Layers,
    meters: Meters,
}

impl Renderer {
    pub fn new(skin: Skin) -> Self {
        Self { skin, layers: Layers::default(), meters: Meters::default() }
    }

    /// Forget what was shown before a retry.
    pub fn reset(&mut self) {
        self.meters = Meters::default();
    }

    /// Flash red after a miss.
    pub fn flash(&mut self, now: f64) {
        self.meters.flash_ms = now;
    }

    pub fn prepare(&mut self, fonts: &mut Fonts, width: f32, height: f32) {
        self.layers.prepare(fonts, width, height);
    }

    pub fn draw(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, art: &mut Art, size: (f32, f32), play: &Play, view: &View) {
        let unit = size.0 / 1000.0;
        let skin = self.skin.clone();
        let stage = Stage {
            now: view.now,
            width: size.0,
            height: size.1,
            unit,
            note: size.0 * NOTE_RADIUS_RATIO as f32,
            cursor: unit * 100.0 / 7.0 * view.cursor_scale as f32,
            skin: &skin,
        };

        if let Some((count, at)) = play.combo_alert {
            combo_alert(canvas, fonts, &stage, count, at);
        }

        let opacity = play.timing().opacity_at(view.beats) as f32;
        canvas.save();
        canvas.fade(opacity);
        if !view.hides_text {
            texts(canvas, fonts, &stage, &play.pattern().triggers, view.beats);
        }
        notes(canvas, &stage, play, view.beats);
        canvas.restore();
        canvas.save();
        canvas.fade(opacity);
        bullets(canvas, &stage, play, view.beats);
        canvas.restore();

        effects::explosions(canvas, &stage, &play.effects.explosions);
        for hold in &play.holds {
            let note = &play.pattern().notes[hold.note];
            effects::hold(canvas, &stage, hold, Point::new(note.x, note.y), view.beats - note.beat);
        }
        effects::clicks(canvas, &stage, &play.effects.clicks);
        effects::judges(canvas, fonts, &stage, &play.effects.judges, view.hidden_judges);

        key_log(canvas, fonts, &stage, play);
        self.score_panel(canvas, fonts, &stage, play, view);
        self.medals(canvas, art, &stage, play);
        self.system_info(canvas, fonts, &stage, play, view);
        progress_bar(canvas, &stage, view.progress as f32, beat_pulse(view.beats));

        if let Some(point) = view.resume_point {
            resume_point(canvas, &stage, point);
        }
        cursor(canvas, &stage, play);

        if let Some((effect, at)) = play.final_effect
            && view.now - at < FINAL_EFFECT_MS
        {
            self.layers.draw(canvas, fonts, &stage, effect == FinalEffect::AllPerfect, view.now - at);
        }
        if let Some(at) = play.new_record_ms {
            new_record(canvas, fonts, &stage, view.now - at);
        }

        let flash = 1.0 - EASE.since(view.now, self.meters.flash_ms, FLASH_MS);
        if flash > 0.0 && self.meters.flash_ms > 0.0 {
            canvas.rect(Rect::new(0.0, 0.0, stage.width, stage.height), FLASH.alpha(0.2 * flash));
        }
    }

    /* ---- Score ------------------------------------------------------------------ */

    fn score_panel(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, play: &Play, view: &View) {
        let meters = &mut self.meters;
        if play.score != meters.score {
            meters.from_score = meters.shown_score;
            meters.score = play.score;
            meters.score_ms = stage.now;
        }
        let progress = ease_out_quart(((stage.now - meters.score_ms) / 500.0).clamp(0.0, 1.0));
        meters.shown_score = meters.from_score + (play.score as f64 - meters.from_score) * progress;
        if play.combo > meters.combo {
            meters.combo_ms = stage.now;
        }
        meters.combo = play.combo;
        let pop = (1.0 - ease_out_quart(((stage.now - meters.combo_ms) / 500.0).clamp(0.0, 1.0))) as f32;

        let (unit, tall) = (stage.unit, stage.height / 1000.0);
        let (x, y) = ((unit * 920.0).round(), (tall * 50.0).round());
        let size = (tall * 200.0 / 3.0).round();
        let (padding, border) = ((unit * 4.0).round(), (unit * 2.0).round());
        let color = view.difficulty.map_or(TUTORIAL, |i| DIFFICULTIES[i.min(2)]);
        canvas.rect(Rect::new(x, y, size + padding, size + padding), color);
        canvas.rect(Rect::new(x - border, y - border, size + padding, size + padding), WHITE);
        if let Some(album) = view.album {
            canvas.image_cover(album, Rect::new(x, y, size, size), 0.0, WHITE);
        }

        let right = x - (unit * 10.0).round();
        let style = Style::new(Family::Montserrat, 700, (tall * 40.0).round(), WHITE).right().baseline(Baseline::Top);
        fonts.draw(canvas, &with_commas(meters.shown_score.round() as i64), right, y, &style);
        canvas.save();
        canvas.translate(right, y + (tall * 40.0).round());
        canvas.scale(1.0 + pop, 1.0 + pop);
        let weight = [400, 500, 600][(pop * 2.0).round() as usize];
        let style = style.weight(weight).size((tall * 30.0).round());
        fonts.draw(canvas, &format!("{}x", play.combo), 0.0, 0.0, &style);
        canvas.restore();
    }

    fn medals(&mut self, canvas: &mut Canvas, art: &mut Art, stage: &Stage, play: &Play) {
        let counts = &play.counts;
        let is_perfect = counts.great == 0 && counts.good == 0 && counts.is_full_combo();
        let lost = &mut self.meters.medals_lost_ms;
        for (at, is_kept) in lost.iter_mut().zip([is_perfect, counts.is_full_combo()]) {
            if !is_kept {
                at.get_or_insert(stage.now);
            }
        }
        let (vw, vh) = (stage.width / 100.0, stage.height / 100.0);
        let height = 2.5 * vh;
        let top = 5.0 * vh - 0.4 * vw;
        let right = stage.width - (8.0 * vw - 6.5 * vh);
        for (icon, lost) in [("fc", self.meters.medals_lost_ms[1]), ("ap", self.meters.medals_lost_ms[0])] {
            let t = lost.map_or(0.0, |at| EASE.since(stage.now, at, MEDAL_MS));
            if t >= 1.0 {
                continue;
            }
            let texture = art.colored(icon, height);
            let width = height * texture.ratio();
            canvas.save();
            canvas.translate(right - width / 2.0 + vw * t, top + height / 2.0 + 2.0 * vh * t);
            canvas.rotate(50f32.to_radians() * t);
            canvas.fade(1.0 - t);
            canvas.image(&texture, Rect::centered(0.0, 0.0, width, height));
            canvas.restore();
        }
    }

    /* ---- System info -------------------------------------------------------------- */

    fn system_info(&mut self, canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, play: &Play, view: &View) {
        let h = stage.height;
        let margin = (h / 45.0).round();
        let value_size = (h / 45.0).round();
        let speed = to_fixed(play.timing().speed_at(view.beats), 2);
        let bpm = to_fixed(play.timing().bpm_at(view.beats), 2);

        let bar = Rect::new(margin, h - margin - value_size * 1.5, (h / 400.0).round().max(2.0), value_size * 1.5);
        canvas.rect(bar, WHITE.alpha(0.35 + 0.6 * beat_pulse(view.beats)));

        let speed_text = if speed.fract() == 0.0 { format!("{speed:.1}") } else { speed.to_string() };
        let change = self.meters.speed.update(speed, view.now);
        let x = margin + bar.w + value_size * 0.45;
        stat(canvas, fonts, stage, x, "speed", &speed_text, change, Align::Left);
        let change = self.meters.bpm.update(bpm, view.now);
        stat(canvas, fonts, stage, x + value_size * 3.4, "bpm", &bpm.to_string(), change, Align::Left);
        if let Some(fps) = view.fps {
            let x = stage.width - margin;
            stat(canvas, fonts, stage, x, "fps", &fps.to_string(), Change::default(), Align::Right);
        }
        if play.options.auto {
            let style = Style::new(Family::Montserrat, 600, (h / 60.0).floor(), WHITE.alpha(0.5)).center();
            let y = h * 0.05 + stage.width / 200.0;
            fonts.draw(canvas, "AUTO PLAY", stage.width / 2.0, y, &style.baseline(Baseline::Middle));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stat(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    stage: &Stage,
    x: f32,
    label: &str,
    value: &str,
    change: Change,
    align: Align,
) {
    let h = stage.height;
    let value_size = (h / 45.0).round();
    let label_size = (h / 90.0).round().max(9.0);
    let value_y = h - (h / 45.0).round();
    let label_y = value_y - value_size * 0.95;
    let style = Style::new(Family::Montserrat, 500, label_size, WHITE.alpha(0.6))
        .align(align)
        .baseline(Baseline::Alphabetic);
    let label_width = fonts.draw(canvas, label, x, label_y, &style);
    if change.highlight > 0.0 {
        let half = label_size * 0.36;
        let (cx, cy) = (x + label_width + label_size * 0.85, label_y - label_size * 0.32);
        let (rise, color) = if change.is_up { (half * 0.7, UP) } else { (-half * 0.7, DOWN) };
        canvas.triangle(
            (cx - half, cy + rise),
            (cx + half, cy + rise),
            (cx, cy - rise),
            color.alpha(change.highlight),
        );
    }
    let style = style.weight(700).size(value_size).color(WHITE.alpha(0.85 + 0.15 * change.highlight));
    fonts.draw(canvas, value, x, value_y, &style);
}

/* ---- Notes ------------------------------------------------------------------------ */

fn notes(canvas: &mut Canvas, stage: &Stage, play: &Play, beats: f64) {
    for i in play.visible_notes(beats).rev() {
        let note = &play.pattern().notes[i];
        let progress = play.note_progress(i, beats);
        let is_held = play.is_held(i);
        if (if note.is_hold() { progress.end } else { progress.head }) >= 130.0 {
            continue;
        }
        let head = progress.head.max(0.0);
        let faded = |progress: f64| ((130.0 - progress).max(0.0) / 30.0).min(1.0) as f32;
        let alpha = if head < 100.0 {
            1.0
        } else if !note.is_hold() || !is_held {
            faded(head)
        } else if progress.tail >= 100.0 {
            faded(progress.end)
        } else {
            1.0
        };
        if alpha <= 0.0 {
            continue;
        }

        let (x, y) = stage.at(Point::new(note.x, note.y));
        let ghost = 0.2 * (head * 2.0).min(100.0) as f32 / 100.0;
        let grown = head as f32 / 100.0;
        canvas.save();
        canvas.translate(x, y);
        canvas.fade(alpha);
        if note.is_hold() {
            hold_note(canvas, stage, grown, progress.tail as f32 / 100.0, is_held, ghost);
        } else if note.is_wheel() {
            if note.direction < 0 {
                canvas.rotate(PI);
            }
            flick_note(canvas, stage, grown, ghost);
        } else {
            tap_note(canvas, stage, grown, ghost);
        }
        canvas.restore();
    }
}

fn tap_note(canvas: &mut Canvas, stage: &Stage, grown: f32, ghost: f32) {
    let w = stage.note;
    let skin = &stage.skin.notes[0];
    let indicator = skin.indicator.fill.paint(w);
    canvas.arc(0.0, 0.0, w, skin.indicator.width * stage.unit, 1.5 * PI, (grown * 2.0).min(2.0) * PI, indicator);
    canvas.circle(0.0, 0.0, w * grown, skin.fill.paint(w));
    if let Some(outline) = &skin.outline {
        canvas.ring(0.0, 0.0, w * grown, outline.width * stage.unit, outline.fill.paint(w));
    }
    ghosted(canvas, ghost, |canvas| {
        canvas.circle(0.0, 0.0, w, skin.outline.as_ref().unwrap_or(&skin.indicator).fill.paint(w));
    });
}

fn flick_note(canvas: &mut Canvas, stage: &Stage, grown: f32, ghost: f32) {
    let w = stage.note * 0.9;
    let skin = &stage.skin.notes[1];
    let stages = [
        (grown * 5.0).clamp(0.0, 1.0),
        ((grown - 0.2) * 1.66).clamp(0.0, 1.0),
        ((grown - 0.8) * 5.0).clamp(0.0, 1.0),
    ];
    canvas.flick_outline(w, skin.indicator.width * stage.unit, stages, skin.indicator.fill.paint(stage.note));
    canvas.flick(w * grown, 0.0, skin.fill.paint(stage.note));
    if let Some(outline) = &skin.outline {
        canvas.flick(w * grown, outline.width * stage.unit, outline.fill.paint(stage.note));
    }
    ghosted(canvas, ghost, |canvas| {
        canvas.flick(w, 0.0, skin.outline.as_ref().unwrap_or(&skin.indicator).fill.paint(stage.note));
    });
}

fn hold_note(canvas: &mut Canvas, stage: &Stage, grown: f32, tail: f32, is_held: bool, ghost: f32) {
    let w = stage.note;
    let skin = &stage.skin.notes[2];
    let width = skin.indicator.width * stage.unit;
    let (fill, line) = (skin.fill.paint(w), skin.indicator.fill.paint(w));
    if grown <= 1.0 {
        canvas.pie(0.0, 0.0, w, 1.5 * PI, grown * 2.0 * PI, fill);
        canvas.arc(0.0, 0.0, w, width, 1.5 * PI, grown * 2.0 * PI, line.clone());
    } else if !is_held {
        canvas.circle(0.0, 0.0, w, fill);
        canvas.ring(0.0, 0.0, w, width, line.clone());
    } else {
        if tail <= 1.0 {
            let tail = tail.max(0.0);
            canvas.pie(0.0, 0.0, w, 1.5 * PI + tail * 2.0 * PI, (1.0 - tail) * 2.0 * PI, fill);
        }
        canvas.ring(0.0, 0.0, w, width, line.clone());
    }
    ghosted(canvas, ghost, |canvas| canvas.circle(0.0, 0.0, w, line));
}

fn ghosted(canvas: &mut Canvas, alpha: f32, draw: impl FnOnce(&mut Canvas)) {
    canvas.save();
    canvas.fade(alpha);
    draw(canvas);
    canvas.restore();
}

/* ---- Bullets and texts --------------------------------------------------------------- */

fn bullets(canvas: &mut Canvas, stage: &Stage, play: &Play, beats: f64) {
    let w = stage.width / 80.0;
    let skin = &stage.skin.bullet;
    let fill = skin.fill.paint(w);
    for i in play.live_bullets(beats) {
        let bullet = &play.pattern().bullets[i];
        let at = bullet_pos(bullet, beats, play.timing());
        if at.is_offscreen() {
            continue;
        }
        let (sin, cos) = bullet_angle(bullet).to_radians().sin_cos();
        let (x, y) = stage.at(at);
        canvas.save();
        canvas.translate(x, y);
        canvas.rotate((sin as f32 * stage.height).atan2(cos as f32 * stage.width));
        canvas.bullet(w, 0.0, fill.clone());
        if let Some(outline) = &skin.outline {
            canvas.bullet(w, outline.width * stage.unit, outline.fill.paint(w));
        }
        canvas.restore();
    }
}

fn texts(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, triggers: &[Trigger], beats: f64) {
    let shown = lower_bound(triggers, beats - 32.0)..upper_bound(triggers, beats);
    for trigger in &triggers[shown] {
        if trigger.kind != TRIGGER_TEXT || beats > trigger.beat + trigger.duration {
            continue;
        }
        let size = match trigger.size.split_once("vh") {
            Some((vh, _)) => stage.height / 100.0 * vh.trim().parse::<f32>().unwrap_or(0.0),
            None => trigger.size.trim_end_matches("px").trim().parse().unwrap_or(0.0),
        };
        let weight = match trigger.weight.as_str() {
            "bold" => 700,
            weight => weight.parse().unwrap_or(400),
        };
        let align = match trigger.align.as_str() {
            "center" => Align::Center,
            "right" | "end" => Align::Right,
            _ => Align::Left,
        };
        let baseline = match trigger.valign.as_str() {
            "top" | "hanging" => Baseline::Top,
            "middle" => Baseline::Middle,
            "bottom" => Baseline::Bottom,
            _ => Baseline::Alphabetic,
        };
        let style = Style::new(Family::Montserrat, weight, size, WHITE).align(align).baseline(baseline);
        let (x, y) = stage.at(Point::new(trigger.x, trigger.y));
        fonts.draw(canvas, &trigger.text, x, y, &style);
    }
}

/* ---- Cursor ---------------------------------------------------------------------------- */

fn cursor(canvas: &mut Canvas, stage: &Stage, play: &Play) {
    let mut w = stage.cursor;
    let adder = stage.unit * 2.5;
    if play.cursor_down.is_some() {
        w += adder;
    } else if let Some(at) = play.cursor_changed_ms {
        w += adder * (1.0 - (stage.now - at) / RELEASE_MS).clamp(0.0, 1.0) as f32;
    }
    let (x, y) = stage.at(play.cursor);
    let skin = &stage.skin.cursor;
    canvas.save();
    canvas.translate(x, y);
    canvas.circle(0.0, 0.0, w, skin.fill.paint(w));
    if let Some(outline) = &skin.outline {
        let width = outline.width * stage.unit;
        canvas.glow_ring(w, width, stage.width / 100.0, outline.fill.first());
        canvas.ring(0.0, 0.0, w, width, outline.fill.paint(w));
    }
    canvas.restore();
}

fn resume_point(canvas: &mut Canvas, stage: &Stage, point: Point) {
    let (x, y) = stage.at(point);
    let width = stage.width / 400.0;
    let pulse = ((stage.now / 200.0).sin() as f32 + 1.0) / 2.0;
    canvas.save();
    canvas.translate(x, y);
    canvas.glow_ring(stage.cursor, width, stage.width / 200.0, Color::gray(0).alpha(0.5));
    canvas.ring(0.0, 0.0, stage.cursor, width, WHITE);
    canvas.ring(0.0, 0.0, stage.cursor * (1.0 + pulse * 0.4), width, WHITE.alpha(0.6 * (1.0 - pulse)));
    canvas.restore();
}

/* ---- Overlays ----------------------------------------------------------------------------- */

fn combo_alert(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, count: u32, at: f64) {
    let elapsed = stage.now - at;
    if !(0.0..1000.0).contains(&elapsed) {
        return;
    }
    let alpha = match elapsed {
        e if e < 400.0 => e / 1200.0,
        e if e < 600.0 => 0.33,
        e => (1000.0 - e) / 1200.0,
    };
    let scale = ease_out_sine(elapsed / 1000.0) as f32;
    canvas.save();
    canvas.translate(stage.width / 2.0, stage.height / 2.0);
    canvas.scale(scale, scale);
    let color = Color::gray(200).alpha(alpha as f32);
    let style = Style::new(Family::Montserrat, 700, stage.height / 5.0, color).center().baseline(Baseline::Middle);
    fonts.draw(canvas, &count.to_string(), 0.0, 0.0, &style);
    canvas.restore();
}

fn key_color(result: KeyResult) -> Option<Color> {
    Some(Color::rgb(match result {
        KeyResult::Judge(Judge::Perfect) => 0x57BEEB,
        KeyResult::Judge(Judge::Great) => 0x73DFD2,
        KeyResult::Judge(Judge::Good) => 0xCCE97C,
        KeyResult::Judge(Judge::Bad) => 0xEDC77D,
        KeyResult::Judge(Judge::Miss) => 0xF96C5A,
        KeyResult::Bullet => 0xE8A0A0,
        KeyResult::Empty => return None,
    }))
}

fn key_log(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, play: &Play) {
    let Some(last) = play.key_log.last() else { return };
    let alpha = (1.0 - (stage.now - last.at_ms - 3000.0) / 1000.0).clamp(0.0, 1.0) as f32;
    if alpha <= 0.0 {
        return;
    }
    let (w, h) = (stage.width, stage.height);
    let entering = 1.0 - ease_out_quart(((stage.now - play.key_log_ms) / 100.0).clamp(0.0, 1.0)) as f32;
    let pitch = w / 100.0 + w / 200.0;
    let size = w / 100.0;
    let style = Style::new(Family::Montserrat, 600, (h * 0.03).round(), WHITE).center().baseline(Baseline::Top);
    for (age, entry) in play.key_log.iter().rev().enumerate() {
        let place = 12.0 - age as f32;
        let alpha = if place < 8.0 { alpha * (place + entering) / 8.0 } else { alpha };
        let x = w * 0.08 - h / 15.0 + age as f32 * pitch - entering * pitch;
        let rect = Rect::new(x, h * 0.05, size, size);
        canvas.save();
        canvas.fade(alpha);
        if let Some(color) = key_color(entry.result) {
            canvas.round_rect(rect, w / 700.0, color);
        }
        canvas.stroke_round_rect(rect, w / 700.0, w / 800.0, WHITE);
        let label: String = entry.label.chars().take(1).collect();
        fonts.draw(canvas, &label, rect.cx(), rect.bottom() + h / 200.0, &style);
        canvas.restore();
    }
}

fn beat_pulse(beats: f64) -> f32 {
    ((1.0 - (beats - beats.floor())) as f32).powi(2)
}

fn progress_bar(canvas: &mut Canvas, stage: &Stage, progress: f32, pulse: f32) {
    let (w, h) = (stage.width, stage.height);
    let unit = h / 1080.0;
    let height = (4.0 * unit).round().max(2.0);
    let head = w * progress.clamp(0.0, 1.0);
    canvas.rect(Rect::new(0.0, h - height, w, height), WHITE.alpha(0.16));
    let filled = Rect::new(0.0, h - height, head, height);
    canvas.rect(filled, Paint::horizontal(Rect { w: head.max(1.0), ..filled }, WHITE.alpha(0.35), WHITE));

    let radius = 54.0 * unit;
    let stops = vec![(0.0, WHITE), (0.35, WHITE.alpha(0.28)), (1.0, WHITE.alpha(0.0))];
    canvas.save();
    canvas.fade(0.22 + 0.4 * pulse);
    let around = Rect::new(head - radius, h - radius, radius * 2.0, radius);
    canvas.rect(around, Paint::Radial([head, h, radius], stops));
    canvas.restore();
    let (width, height) = ((3.0 * unit).max(2.0), (9.0 + 5.0 * pulse) * unit);
    canvas.rect(Rect::new(head - width / 2.0, h - height, width, height), WHITE);
}

fn new_record(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, elapsed: f64) {
    if elapsed >= 10_000.0 {
        return;
    }
    let (w, h) = (stage.width, stage.height);
    let slide = ease_out_quad((elapsed / 500.0).clamp(0.0, 1.0)) as f32;
    let open = ease_out_quad(((elapsed - 300.0) / 500.0).clamp(0.0, 1.0)) as f32;
    let (left, top, tall) = (w * 0.85, h * 0.2, h * 0.06);
    let edge = w * 0.15 - w * 0.145 * open;
    canvas.save();
    canvas.fade((1.0 - (elapsed - 5000.0) / 5000.0).clamp(0.0, 1.0) as f32);
    canvas.save();
    canvas.clip(Rect::new(left + edge, top, w * 0.15 - edge, tall));
    canvas.rect(Rect::new(left, top, w * 0.15, tall), WHITE);
    let style = Style::new(Family::Montserrat, 600, h / 40.0, crate::gfx::BLACK).baseline(Baseline::Middle);
    fonts.draw(canvas, "NEW RECORD!", w * 0.87, h * 0.23, &style);
    canvas.restore();
    canvas.rect(Rect::new(w - w * 0.15 * slide, top, w * 0.15 * slide - w * 0.145 * open, tall), NEW_RECORD);
    canvas.restore();
}

pub fn with_commas(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value < 0 {
        out.push('-');
    }
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits() {
        assert_eq!(with_commas(0), "0");
        assert_eq!(with_commas(999), "999");
        assert_eq!(with_commas(100_000_000), "100,000,000");
        assert_eq!(with_commas(-1234), "-1,234");
    }
}
