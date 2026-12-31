//! Hit effects, judgement texts and explosions.

use super::renderer::Stage;
use super::skin::Fill;
use crate::gfx::{Baseline, Canvas, Color, Family, Fonts, Paint, Rect, Style, WHITE};
use crate::settings::HiddenJudges;
use std::f64::consts::PI;
use urlate_core::effects::{ClickEffect, ClickKind, Explosion, JUDGE_MS, JudgeText, MOTE_MS, Side};
use urlate_core::motion::Point;
use urlate_core::play::Hold;
use urlate_core::rules::{Judge, ease_in_quad, ease_out_cubic, ease_out_expo, ease_out_quad, ease_out_quart};

const FAST: Color = Color::rgb(0x6FB7FF);
const LATE: Color = Color::rgb(0xFF8A6F);
const EXPLOSION_SIZE: f32 = 6.0;
const TAU: f32 = std::f32::consts::TAU;

/// Colors and size of a hit effect.
struct HitStyle<'a> {
    judge: Judge,
    fill: &'a Fill,
    first: Color,
    last: Color,
    scale: f64,
}

fn hit_style<'a>(stage: &'a Stage, judge: Judge) -> HitStyle<'a> {
    let fill = stage.skin.judge(judge);
    let size = match judge {
        Judge::Perfect => 1.0,
        Judge::Great => 0.78,
        Judge::Good => 0.58,
        Judge::Bad => 0.4,
        Judge::Miss => 1.0,
    };
    HitStyle { judge, fill, first: fill.first(), last: fill.last(), scale: 0.7 + 0.3 * size }
}

/* ---- Explosions -------------------------------------------------------------- */

pub fn explosions(canvas: &mut Canvas, stage: &Stage, particles: &[Explosion]) {
    let full = (stage.unit * EXPLOSION_SIZE).round();
    for p in particles.iter().rev() {
        let eased = ease_out_quart(((stage.now - p.created_ms) / 1000.0).clamp(0.0, 1.0));
        let at = Point::new(p.from.x + p.delta.x * eased, p.from.y + p.delta.y * eased);
        let size = full * (1.0 - eased as f32);
        if at.is_offscreen() || size < 0.5 {
            continue;
        }
        let (x, y) = stage.at(at);
        canvas.save();
        canvas.translate(x, y);
        canvas.circle(0.0, 0.0, size, stage.skin.bullet.fill.paint(size));
        canvas.restore();
    }
}

/* ---- Clicks -------------------------------------------------------------------- */

pub fn clicks(canvas: &mut Canvas, stage: &Stage, particles: &[ClickEffect]) {
    for p in particles.iter().rev() {
        let elapsed = stage.now - p.created_ms;
        if elapsed < 0.0 {
            continue;
        }
        canvas.save();
        if p.kind == ClickKind::Empty || p.judge == Judge::Miss {
            missed_click(canvas, stage, p, elapsed);
        } else {
            canvas.set_additive(true);
            match p.kind {
                ClickKind::HoldTick => hold_tick(canvas, stage, p, elapsed),
                ClickKind::HoldPress => hold_press(canvas, stage, p, elapsed),
                ClickKind::Flick { up } => flick_hit(canvas, stage, p, up, elapsed),
                ClickKind::HoldRelease => note_hit(canvas, stage, p, elapsed, 1.25),
                _ => note_hit(canvas, stage, p, elapsed, 1.0),
            }
        }
        canvas.restore();
    }
}

fn missed_click(canvas: &mut Canvas, stage: &Stage, p: &ClickEffect, elapsed: f64) {
    let progress = elapsed / p.life_ms;
    let out = ease_out_quad(progress) as f32;
    let (fill, opacity) = if p.kind == ClickKind::Empty {
        let cursor = &stage.skin.cursor;
        (cursor.outline.as_ref().map_or(&cursor.fill, |outline| &outline.fill), 0.2)
    } else {
        let note = match p.kind {
            ClickKind::Flick { .. } => 1,
            ClickKind::HoldPress | ClickKind::HoldTick | ClickKind::HoldRelease => 2,
            _ => 0,
        };
        (&stage.skin.notes[note].fill, 1.0)
    };
    let radius = stage.cursor + stage.unit * (2.5 + 40.0 * out);
    let width = (1.0 - out) * stage.unit * 15.0;
    let (x, y) = stage.at(p.at);
    canvas.translate(x, y);
    canvas.fade((opacity * (1.0 - ease_in_quad(progress))) as f32);
    canvas.ring(0.0, 0.0, radius, width, fill.paint(radius));
}

fn note_hit(canvas: &mut Canvas, stage: &Stage, p: &ClickEffect, elapsed: f64, boost: f64) {
    let style = hit_style(stage, p.judge);
    let (x, y) = stage.at(p.at);
    scanline(canvas, stage, &style, x, y, elapsed);
    canvas.translate(x, y);
    glow(canvas, stage, &style, elapsed, 1.5 * boost);
    ring(canvas, stage, &style, elapsed, Ring { life_ms: 500.0, start: 0.9, spread: 1.3 * boost, width: 5.0, alpha: 1.0 });
    dust(canvas, stage, &style, p, elapsed);
    sparks(canvas, stage, &style, p, elapsed);
}

fn flick_hit(canvas: &mut Canvas, stage: &Stage, p: &ClickEffect, up: bool, elapsed: f64) {
    let style = hit_style(stage, p.judge);
    let w = f64::from(stage.note);
    let (x, y) = stage.at(p.at);
    scanline(canvas, stage, &style, x, y, elapsed);
    canvas.translate(x, y);
    glow(canvas, stage, &style, elapsed, 1.15);

    let side = if up { -1.0 } else { 1.0 };
    let t = elapsed / 300.0;
    if t < 1.0 {
        let head = (w * (1.0 + 2.6 * style.scale * ease_out_expo(t))) as f32;
        let tail = (w * (0.4 + 2.6 * style.scale * ease_out_quad(t))) as f32;
        if head - tail >= 1.0 {
            let axis = [0.0, side * tail, 0.0, side * head];
            let paint = Paint::Linear(axis, vec![(0.0, style.last.alpha(0.0)), (1.0, style.first.alpha(0.9))]);
            canvas.save();
            canvas.fade(1.0 - ease_in_quad(t) as f32);
            let width = 3.5 * stage.unit * (1.0 - 0.4 * t as f32);
            canvas.line((0.0, axis[1]), (0.0, axis[3]), width, true, paint);
            canvas.restore();
        }
    }

    let count = match p.judge {
        Judge::Perfect => 4,
        Judge::Great => 3,
        Judge::Good => 2,
        _ => 1,
    };
    for i in 0..count {
        let step = f64::from(i);
        let t = (elapsed - step * 45.0) / 460.0;
        if t <= 0.0 || t >= 1.0 {
            continue;
        }
        let eased = ease_out_cubic(t);
        let distance = (w * (0.6 + (2.0 + step * 0.35) * style.scale * eased)) as f32;
        let half = (w * (0.55 + 0.35 * eased) * (1.0 - step * 0.06)) as f32;
        let alpha = (1.0 - ease_in_quad(t)) * if i == 0 { 1.0 } else { 0.8 - step * 0.1 };
        let paint = if i == 0 { Paint::Solid(WHITE) } else { style.fill.paint(stage.note) };
        canvas.save();
        canvas.scale(1.0, -side);
        canvas.translate(0.0, -distance);
        canvas.fade(alpha as f32);
        canvas.chevron(half, half * 0.6, 5.0 * stage.unit * (1.0 - 0.4 * t as f32), paint);
        canvas.restore();
    }
    dust(canvas, stage, &style, p, elapsed);
}

fn hold_press(canvas: &mut Canvas, stage: &Stage, p: &ClickEffect, elapsed: f64) {
    let style = hit_style(stage, p.judge);
    let (x, y) = stage.at(p.at);
    canvas.translate(x, y);
    glow(canvas, stage, &style, elapsed, 1.2);
    let t = elapsed / 260.0;
    if t < 1.0 {
        let radius = f64::from(stage.note) * (2.3 - 1.25 * ease_out_cubic(t));
        canvas.fade(((t * 4.0).min(1.0) * (1.0 - ease_in_quad(t))) as f32);
        let width = (1.5 + 3.0 * t as f32) * stage.unit;
        canvas.ring(0.0, 0.0, radius as f32, width, style.fill.paint(stage.note * 3.0));
    }
}

fn hold_tick(canvas: &mut Canvas, stage: &Stage, p: &ClickEffect, elapsed: f64) {
    let style = hit_style(stage, p.judge);
    let (x, y) = stage.at(p.at);
    canvas.translate(x, y);
    ring(canvas, stage, &style, elapsed, Ring { life_ms: 320.0, start: 1.0, spread: 0.7, width: 3.0, alpha: 0.8 });
}

/* ---- Parts ----------------------------------------------------------------------- */

fn scanline(canvas: &mut Canvas, stage: &Stage, style: &HitStyle, cx: f32, cy: f32, elapsed: f64) {
    if style.judge != Judge::Perfect || elapsed >= 240.0 {
        return;
    }
    let t = elapsed / 240.0;
    let height = (1.5 * stage.unit + 0.6) * (1.0 - 0.5 * t as f32);
    let half = stage.width * 0.6 * (0.6 + 0.4 * ease_out_cubic(t) as f32);
    let (x0, x1) = ((cx - half).max(0.0), (cx + half).min(stage.width));
    if x1 - x0 <= 1.0 {
        return;
    }
    canvas.save();
    canvas.fade(0.28 * (1.0 - ease_in_quad(t) as f32));
    let middle = cx.clamp(x0, x1);
    let left = Rect::new(x0, cy - height / 2.0, middle - x0, height);
    let right = Rect::new(middle, left.y, x1 - middle, height);
    canvas.rect(left, Paint::horizontal(left, style.last.alpha(0.0), WHITE));
    canvas.rect(right, Paint::horizontal(right, WHITE, style.first.alpha(0.0)));
    canvas.restore();
}

fn glow(canvas: &mut Canvas, stage: &Stage, style: &HitStyle, elapsed: f64, scale: f64) {
    let t = elapsed / 300.0;
    if t >= 1.0 {
        return;
    }
    let radius = stage.note * (scale * style.scale * (0.85 + 0.15 * ease_out_quad(t))) as f32;
    let stops = vec![(0.0, WHITE), (0.45, style.first.alpha(0.5)), (1.0, style.last.alpha(0.0))];
    canvas.save();
    canvas.fade(0.65 * (1.0 - t as f32).powf(1.5));
    canvas.circle(0.0, 0.0, radius, Paint::Radial([0.0, 0.0, radius], stops));
    canvas.restore();
}

struct Ring {
    life_ms: f64,
    start: f64,
    spread: f64,
    width: f32,
    alpha: f64,
}

fn ring(canvas: &mut Canvas, stage: &Stage, style: &HitStyle, elapsed: f64, ring: Ring) {
    const SWELL: f64 = 0.35;
    let t = elapsed / ring.life_ms;
    if t >= 1.0 {
        return;
    }
    let swell =
        if t < SWELL { ease_out_quad(t / SWELL) } else { 1.0 - ease_in_quad((t - SWELL) / (1.0 - SWELL)) };
    let width = ring.width * stage.unit * swell as f32;
    if width <= 0.3 {
        return;
    }
    let radius = stage.note * (ring.start + ring.spread * style.scale * ease_out_cubic(t)) as f32;
    canvas.save();
    canvas.fade((ring.alpha * (1.0 - t.powi(3))) as f32);
    canvas.ring(0.0, 0.0, radius, width, style.fill.paint(stage.note * 3.0));
    canvas.restore();
}

fn dust(canvas: &mut Canvas, stage: &Stage, style: &HitStyle, p: &ClickEffect, elapsed: f64) {
    const DRAG: f64 = 5.0;
    let w = f64::from(stage.note);
    for grain in &p.dust {
        let age = elapsed - grain.delay;
        if age <= 0.0 || age >= grain.life_ms {
            continue;
        }
        let (t, sec) = (age / grain.life_ms, age / 1000.0);
        let grow = if t < 0.15 { ease_out_quad(t / 0.15) } else { 1.0 - 0.4 * t };
        let radius = w * grain.size * grow;
        if radius <= 0.3 {
            continue;
        }
        let distance = w * grain.speed * style.scale * (1.0 - (-DRAG * sec).exp()) / DRAG;
        let twinkle = 0.6 + 0.4 * (sec * 30.0 + grain.phase).sin();
        let color = [style.first, style.last, WHITE][usize::from(grain.color.min(2))];
        canvas.circle(
            (grain.angle.cos() * distance) as f32,
            (grain.angle.sin() * distance - w * p.dust_rise * sec) as f32,
            radius as f32,
            color.fade(((1.0 - t) * twinkle) as f32),
        );
    }
}

fn sparks(canvas: &mut Canvas, stage: &Stage, style: &HitStyle, p: &ClickEffect, elapsed: f64) {
    const DRAG: f64 = 7.0;
    let w = f64::from(stage.note);
    for spark in &p.sparks {
        let age = elapsed - spark.delay;
        if age <= 0.0 || age >= spark.life_ms {
            continue;
        }
        let (t, sec) = (age / spark.life_ms, age / 1000.0);
        let head = w * (0.8 + spark.speed * style.scale * (1.0 - (-DRAG * sec).exp()) / DRAG);
        let tail = (w * 0.8).max(head - w * spark.length * (1.0 - t));
        let (ux, uy) = (spark.angle.cos(), spark.angle.sin());
        let from = ((ux * tail) as f32, (uy * tail) as f32);
        let to = ((ux * head) as f32, (uy * head) as f32);
        let paint =
            Paint::Linear([from.0, from.1, to.0, to.1], vec![(0.0, style.last.alpha(0.0)), (1.0, WHITE)]);
        canvas.save();
        canvas.fade(1.0 - ease_in_quad(t) as f32);
        canvas.line(from, to, (1.8 * stage.unit + 0.4) * (1.0 - t as f32), true, paint);
        canvas.restore();
    }
}

/* ---- Held notes -------------------------------------------------------------------- */

pub fn hold(canvas: &mut Canvas, stage: &Stage, hold: &Hold, at: Point, held_beats: f64) {
    let style = hit_style(stage, hold.judge);
    let w = stage.note;
    let (x, y) = stage.at(at);
    canvas.save();
    canvas.set_additive(true);
    canvas.translate(x, y);

    for mote in &hold.motes {
        let t = (stage.now - mote.created_ms) / MOTE_MS;
        if t <= 0.0 || t >= 1.0 {
            continue;
        }
        let radius = w * (2.3 - 1.2 * ease_in_quad(t)) as f32;
        let color = if t > 0.5 { WHITE } else { style.first };
        let (sin, cos) = (mote.angle as f32).sin_cos();
        canvas.circle(cos * radius, sin * radius, w * 0.065, color.alpha((PI * t).sin() as f32 * 0.9));
    }

    let flash = hold.last_tick_ms.map_or(0.0, |at| (-(stage.now - at) / 160.0).exp()) as f32;
    let radius = w * 1.32;
    let width = 2.6 * stage.unit + 0.4;
    let trail = match hold.judge {
        Judge::Perfect => 150.0_f32,
        Judge::Good => 75.0,
        Judge::Bad => 37.5,
        _ => 112.5,
    }
    .to_radians();
    let angle = (held_beats / 2.0 * PI * 2.0 - PI / 2.0) as f32;
    for i in 0..2 {
        let head = angle + i as f32 * TAU / 2.0;
        canvas.save();
        canvas.fade(0.6 + 0.4 * flash);
        canvas.trail(0.0, 0.0, radius, width, (head - trail).rem_euclid(TAU), trail, [style.first, style.last]);
        canvas.restore();
        let (sin, cos) = head.sin_cos();
        canvas.circle(cos * radius, sin * radius, w * (0.09 + 0.05 * flash), WHITE);
    }
    canvas.restore();
}

/* ---- Judgements --------------------------------------------------------------------- */

fn is_hidden(judge: Judge, hidden: &HiddenJudges) -> bool {
    match judge {
        Judge::Perfect => hidden.perfect,
        Judge::Great => hidden.great,
        Judge::Good => hidden.good,
        Judge::Bad => hidden.bad,
        Judge::Miss => hidden.miss,
    }
}

pub fn judges(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage, texts: &[JudgeText], hidden: &HiddenJudges) {
    const STAGGER: f64 = 22.0;
    const EXIT_START: f64 = JUDGE_MS * 0.62;
    const EXIT_MS: f64 = JUDGE_MS * 0.3;
    let size = (stage.height / 30.0).floor();
    let unit = f64::from(stage.height) / 1000.0;
    let style = Style::new(Family::Montserrat, 600, size, WHITE).center().baseline(Baseline::Middle);

    for p in texts.iter().rev().filter(|p| !is_hidden(p.judge, hidden)) {
        let is_miss = p.judge == Judge::Miss;
        let elapsed = stage.now - p.created_ms;
        let letters: Vec<String> = p.judge.name().chars().map(String::from).collect();
        let widths: Vec<f32> = letters.iter().map(|letter| fonts.measure(letter, &style)).collect();
        let spacing = if is_miss {
            size * 0.12
        } else {
            size * 0.06 * (1.0 - ease_out_cubic((elapsed / 360.0).min(1.0)) as f32)
        };
        let gaps = (letters.len() - 1) as f32;
        let last_delay = f64::from(gaps) * STAGGER;
        let mut x = -(widths.iter().sum::<f32>() + spacing * gaps) / 2.0;
        let paint = stage.skin.judge(p.judge).paint(50.0);

        let (cx, cy) = stage.at(p.at);
        canvas.save();
        canvas.translate(cx, cy);
        for (i, (letter, width)) in letters.iter().zip(&widths).enumerate() {
            let letter_x = x + width / 2.0;
            x += width + spacing;
            let local = elapsed - i as f64 * STAGGER;
            if local <= 0.0 {
                continue;
            }
            let (letter_y, alpha, whiten);
            if is_miss {
                let t = ease_in_quad((local / (JUDGE_MS - last_delay)).min(1.0));
                letter_y = unit * 55.0 * t;
                alpha = 1.0 - t;
                whiten = 0.0;
            } else {
                let exit = ease_in_quad(((local - EXIT_START) / EXIT_MS).clamp(0.0, 1.0));
                letter_y = unit * (10.0 * (1.0 - ease_out_cubic((local / 220.0).min(1.0))) - 14.0 * exit);
                alpha = (local / 50.0).min(1.0) * (1.0 - exit);
                whiten = 0.6 * (1.0 - (local / 160.0).min(1.0));
            }
            if alpha <= 0.0 {
                continue;
            }
            canvas.save();
            canvas.fade(alpha as f32);
            fonts.draw_painted(canvas, letter, letter_x, letter_y as f32, &style, &paint);
            if whiten > 0.0 {
                fonts.draw(canvas, letter, letter_x, letter_y as f32, &style.color(WHITE.alpha(whiten as f32)));
            }
            canvas.restore();
        }

        if let (Some(side), false) = (p.side, is_miss || p.judge == Judge::Perfect) {
            let exit = ease_in_quad(((elapsed - EXIT_START) / EXIT_MS).clamp(0.0, 1.0));
            let alpha = ((elapsed - last_delay - 80.0) / 100.0).clamp(0.0, 1.0) * (1.0 - exit);
            let (text, color) = match side {
                Side::Fast => ("FAST", FAST),
                Side::Late => ("LATE", LATE),
            };
            let small = (size * 0.4).round().max(8.0);
            let style = style.weight(700).size(small).spacing(small * 0.14).color(color.alpha(alpha as f32));
            fonts.draw(canvas, text, 0.0, size * 0.8, &style);
        }
        canvas.restore();
    }
}
