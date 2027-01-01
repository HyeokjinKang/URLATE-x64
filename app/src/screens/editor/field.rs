//! The play field of the editor.

use super::{Area, Editor, Held, Layout, Mode, Place, RED, Scene, YELLOW, painted};
use crate::app::Game;
use crate::audio::Group;
use crate::game::effects;
use crate::game::renderer::{
    Change, DOWN, Stage, UP, Watched, bullet_shape, cursor_shape, flick_note, hold_note, release, tap_note,
    trigger_text,
};
use crate::game::skin::Skin;
use crate::gfx::{Align, BLACK, Baseline, Canvas, Color, Family, Fonts, Rect, Style, WHITE};
use crate::platform::window::Pointer;
use crate::ui::pointer::id;
use std::collections::BTreeSet;
use std::f32::consts::PI;
use urlate_core::autoplay::PreviewAutoPlay;
use urlate_core::editor::{Id, Kind, ShownBullet, Spot, new_bullet, new_note, new_trigger};
use urlate_core::effects::{ClickKind, Effects};
use urlate_core::motion::{Point, bullet_angle, note_progress};
use urlate_core::pattern::{
    Note, Pattern, TRIGGER_CLEAR_BULLETS, TRIGGER_END, TRIGGER_REMOVE_BULLET, TRIGGER_TEXT, lower_bound, upper_bound,
};
use urlate_core::play::BULLET_LIFE_BEATS;
use urlate_core::rules::{Judge, NOTE_RADIUS_RATIO, to_fixed, to_precision};

const ERROR: Color = Color::rgb(0xFF5555);
const HIT_BULLET: Color = Color::rgb(0xFB4934);
/// Beyond this distance from the center, a click adds a bullet
const NOTE_AREA: f64 = 80.0;
/// Notes closer than this can't be told apart.
const CLOSE_BEATS: f64 = 0.01;
/// Opacity of the last notes that passed, newest first
const GHOSTS: [f32; 3] = [0.3, 0.2, 0.1];

pub struct FieldView {
    effects: Effects,
    /// Bullets that were removed by triggers so far
    gone: BTreeSet<usize>,
    /// Bullets that were in flight in the last frame
    flying: BTreeSet<usize>,
    /// Bullets the pointer touched while the song played
    touched: BTreeSet<usize>,
    gone_beat: f64,
    preview: PreviewAutoPlay,
    clicked_ms: f64,
    last_beat: f64,
    beep_ms: f64,
    is_beep_flipped: bool,
    speed: Watched,
    bpm: Watched,
    told: BTreeSet<u64>,
}

impl FieldView {
    pub fn new(seed: u64) -> Self {
        Self {
            effects: Effects::new(seed),
            gone: BTreeSet::new(),
            flying: BTreeSet::new(),
            touched: BTreeSet::new(),
            gone_beat: 0.0,
            preview: PreviewAutoPlay::default(),
            clicked_ms: f64::MIN,
            last_beat: 0.0,
            beep_ms: f64::MIN,
            is_beep_flipped: false,
            speed: Watched::default(),
            bpm: Watched::default(),
            told: BTreeSet::new(),
        }
    }

    pub fn tell_once(&mut self, key: &str) -> bool {
        self.told.insert(id(key))
    }

    pub fn start_playing(&mut self) {
        self.touched.clear();
    }

    pub fn restart_preview(&mut self) {
        self.preview.reset();
    }

    /// Swing of the metronome: its size and side.
    pub fn beep(&self, now: f64) -> (f32, bool) {
        let left = (1.0 - (now - self.beep_ms) / 200.0).clamp(0.0, 1.0) as f32;
        (1.0 + 0.2 * left, self.is_beep_flipped)
    }
}

/// Bullets that the triggers before `end` remove.
fn gone_bullets(pattern: &Pattern, end: usize) -> BTreeSet<usize> {
    let mut gone = BTreeSet::new();
    for trigger in &pattern.triggers[..end] {
        match trigger.kind {
            TRIGGER_REMOVE_BULLET if trigger.num >= 0.0 => {
                gone.insert(trigger.num as usize);
            }
            TRIGGER_CLEAR_BULLETS => gone.extend(0..upper_bound(&pattern.bullets, trigger.beat)),
            _ => {}
        }
    }
    gone
}

fn has_passed(note: &Note, beats: f64, speed: f64) -> bool {
    let progress = note_progress(note, beats, speed);
    if note.is_hold() { progress.end >= 100.0 } else { progress.head >= 101.0 }
}

/// Whether the note can still be grabbed on the field.
fn is_touchable(note: &Note, beats: f64, speed: f64) -> bool {
    let progress = note_progress(note, beats, speed);
    progress.head >= 0.0 && if note.is_hold() { progress.tail <= 100.0 } else { progress.head <= 100.0 }
}

impl Editor {
    /// Beat shown on the field.
    fn field_beats(&self, game: &Game, scene: &Scene) -> f64 {
        let lag = if self.song.is_playing() { self.lag_ms(game) } else { 0.0 };
        to_precision(scene.timing.beat_at(self.song.at_ms() - lag), 10)
    }

    /// Elements on the field with their place in px of the window, in the order the pointer finds them.
    fn on_field(&self, game: &Game, layout: &Layout) -> Vec<(Spot, f32, f32)> {
        let shown = self.doc.shown();
        let scene = Scene::new(&self.doc, shown.as_ref());
        let beats = self.field_beats(game, &scene);
        let speed = scene.pattern.information.speed;
        let field = layout.field;
        let at = |p: Point| {
            (field.x + field.w / 200.0 * (p.x as f32 + 100.0), field.y + field.h / 200.0 * (p.y as f32 + 100.0))
        };
        let mut found = Vec::new();
        for (i, note) in
            scene.pattern.notes[..upper_bound(&scene.pattern.notes, beats + 5.0 / speed)].iter().enumerate()
        {
            if is_touchable(note, beats, speed) {
                let (x, y) = at(Point::new(note.x, note.y));
                found.push((Spot { kind: Kind::Note, index: scene.index(Kind::Note, i) }, x, y));
            }
        }
        let bullets = &scene.pattern.bullets;
        let first = lower_bound(bullets, beats - BULLET_LIFE_BEATS);
        for (i, bullet) in bullets.iter().enumerate().take(upper_bound(bullets, beats)).skip(first) {
            let index = scene.index(Kind::Bullet, i);
            if !self.field.gone.contains(&index) {
                let (x, y) = at(ShownBullet::new(bullet, scene.side(i), beats, scene.timing).at);
                found.push((Spot { kind: Kind::Bullet, index }, x, y));
            }
        }
        found
    }

    /// The element under the pointer.
    pub(super) fn find_pointed(&mut self, game: &Game, layout: &Layout, place: Place) -> Option<Spot> {
        let (px, py) = game.ui.pointer.filter(|_| self.mode != Mode::Add)?;
        match place {
            Place::Field(..) => {
                let is_playing = self.song.is_playing();
                let (note, bullet) = (layout.field.w / 40.0, layout.field.w / if is_playing { 80.0 } else { 50.0 });
                let found = self
                    .on_field(game, layout)
                    .into_iter()
                    .find(|(spot, x, y)| (px - x).hypot(py - y) <= if spot.kind == Kind::Note { note } else { bullet });
                let (spot, ..) = found?;
                if is_playing && spot.kind == Kind::Bullet {
                    self.field.touched.insert(spot.index);
                }
                Some(spot)
            }
            Place::Timeline => self.find_in_time(game, layout, px, py),
            _ => None,
        }
    }

    pub(super) fn ids_within(&self, game: &Game, layout: &Layout, area: Area, frame: Rect) -> Vec<Id> {
        let found = if area == Area::Field { self.on_field(game, layout) } else { self.on_timeline(game, layout) };
        found
            .into_iter()
            .filter(|(_, x, y)| *x >= frame.x && *x <= frame.right() && *y >= frame.y && *y <= frame.bottom())
            .filter_map(|(spot, ..)| self.doc.id_at(spot))
            .collect()
    }

    /* ---- Adding --------------------------------------------------------------------- */

    fn snap(&self, value: f64) -> f64 {
        if self.has_magnet { value - value % 5.0 } else { value }
    }

    /// Note whose rings new notes snap to.
    fn circled(&self) -> Option<&Note> {
        let spot = self.doc.primary().filter(|spot| self.has_circle && spot.kind == Kind::Note)?;
        self.doc.pattern().notes.get(spot.index)
    }

    fn note_place(&self, field: Rect, x: f64, y: f64) -> Point {
        let Some(center) = self.circled() else { return Point::new(self.snap(x), self.snap(y)) };
        let (w, h) = (f64::from(field.w) / 200.0, f64::from(field.h) / 200.0);
        let radius = f64::from(field.w) / 15.0;
        let (dx, dy) = ((x - center.x) * w, (y - center.y) * h);
        let distance = ((dx.hypot(dy) + radius / 2.0) / radius).floor() * radius;
        let angle = dy.atan2(dx);
        Point::new((center.x + distance * angle.cos() / w).round(), (center.y + distance * angle.sin() / h).round())
    }

    pub(super) fn add_at(&mut self, game: &Game, layout: &Layout, place: Place) {
        let beats = self.beats();
        match place {
            Place::Field(x, y) if x.abs() > NOTE_AREA => self.add(new_bullet(beats, x < 0.0, self.snap(y))),
            Place::Field(x, y) => {
                let at = self.note_place(layout.field, x, y);
                self.add(new_note(beats, self.note_kind, at.x, at.y));
            }
            Place::Outside => self.add(new_trigger(beats, &self.doc.pattern().information)),
            Place::Timeline => self.add_in_time(game, layout),
            Place::Elsewhere => {}
        }
    }

    /* ---- Time ------------------------------------------------------------------------ */

    /// Sounds and triggers that come with the time of this frame.
    fn run_time(&mut self, game: &mut Game, beats: f64) {
        let is_playing = self.song.is_playing();
        let offset = self.doc.pattern().information.offset;
        let beat = self.doc.timing().beat_at(self.song.at_ms() - offset).floor();
        if is_playing && self.has_metronome && beat != self.field.last_beat {
            let beep = game.sounds.metronome.clone();
            game.audio.strike(&beep, Group::Effect, 1.0);
            self.field.beep_ms = game.now;
            self.field.is_beep_flipped = !self.field.is_beep_flipped;
        }
        self.field.last_beat = beat;

        let pattern = self.doc.pattern();
        let end = upper_bound(&pattern.triggers, beats);
        if pattern.triggers[..end].iter().any(|trigger| trigger.kind == TRIGGER_END) && is_playing {
            self.song.stop(game);
        }
    }

    fn run_preview(&mut self, game: &mut Game, field: Rect, beats: f64) -> Point {
        let view = &mut self.field;
        view.preview.set_aspect(f64::from(field.h / field.w));
        let gone = &view.gone;
        let (pattern, timing) = (self.doc.pattern(), self.doc.timing());
        let step = view.preview.step(pattern, timing, beats, self.song.rate(), &|i| gone.contains(&i));
        let name = game.settings.sound.hit_sound.as_str();
        let (hit, tick) = (game.sounds.hit(name).clone(), game.sounds.hold_tick(name).clone());
        for _ in 0..step.hits.len() + step.releases.len() {
            game.audio.strike(&hit, Group::Hit, 1.0);
        }
        for _ in &step.ticks {
            game.audio.strike(&tick, Group::Hit, 1.0);
        }
        for i in &step.hits {
            let note = &pattern.notes[*i];
            let kind = match note.kind {
                1 => ClickKind::Flick { up: note.direction > 0 },
                2 => ClickKind::HoldPress,
                _ => ClickKind::Tap,
            };
            view.effects.click(kind, Point::new(note.x, note.y), Judge::Perfect, game.now);
            view.clicked_ms = game.now;
        }
        view.preview.cursor().unwrap_or_default()
    }

    /* ---- Drawing ----------------------------------------------------------------------- */

    pub(super) fn draw_field(&mut self, game: &mut Game, layout: &Layout, skin: &Skin) {
        let field = layout.field;
        let place = self.place(game, layout);
        let pattern_beats = {
            let scene = Scene::new(&self.doc, None);
            self.field_beats(game, &scene)
        };
        self.run_time(game, pattern_beats);
        let is_previewing = self.is_auto && self.song.is_playing();
        let auto_cursor = is_previewing.then(|| self.run_preview(game, field, pattern_beats));
        self.update_gone(pattern_beats);
        self.field.effects.expire(game.now);

        game.canvas.rect(field, BLACK);
        if let Some(album) = game.pictures.get(&game.client, &self.album) {
            game.canvas.save();
            game.canvas.clip(field);
            game.canvas.image_cover(&album, field, 0.0, Color::gray(77));
            game.canvas.restore();
        }
        let yellow = painted(skin, YELLOW);
        let stage = |skin| Stage {
            now: game.now,
            width: field.w,
            height: field.h,
            unit: field.w / 1000.0,
            note: field.w * NOTE_RADIUS_RATIO as f32,
            cursor: field.w / 70.0 * game.settings.game.size as f32,
            skin,
        };
        let (stage, marked) = (stage(skin), stage(&yellow));

        let canvas = &mut game.canvas;
        canvas.save();
        canvas.clip(field);
        canvas.translate(field.x, field.y);
        if self.has_grid {
            draw_grid(canvas, &stage);
        }
        if let Some(center) = self.circled() {
            let (x, y) = stage.at(Point::new(center.x, center.y));
            for i in 1..=10 {
                canvas.ring(x, y, field.w / 15.0 * i as f32, 2.0, Color::rgb(0x888888).alpha(0.31));
            }
        }
        draw_axis(canvas, &stage);

        let exploded = {
            let shown = self.doc.shown();
            let scene = Scene::new(&self.doc, shown.as_ref());
            let beats = if shown.is_some() { self.field_beats(game, &scene) } else { pattern_beats };
            let canvas = &mut game.canvas;
            canvas.save();
            canvas.fade(scene.timing.opacity_at(beats) as f32);
            for trigger in scene.pattern.triggers.iter().filter(|trigger| trigger.kind == TRIGGER_TEXT) {
                if trigger.beat <= beats && beats <= trigger.beat + trigger.duration {
                    trigger_text(canvas, &mut game.fonts, &stage, trigger);
                }
            }
            self.draw_notes(canvas, &mut game.fonts, (&stage, &marked), &scene, beats);
            let exploded = self.draw_bullets(canvas, &mut game.fonts, (&stage, &marked), &scene, beats);
            canvas.restore();
            exploded
        };
        self.field.flying = exploded.1;
        for at in exploded.0 {
            self.field.effects.explode(at, game.now);
        }

        self.draw_song_info(game, &stage, pattern_beats);
        self.draw_addition(game, &marked, field, place);
        let canvas = &mut game.canvas;
        effects::explosions(canvas, &stage, &self.field.effects.explosions);
        effects::clicks(canvas, &stage, &self.field.effects.clicks);
        if self.mode == Mode::Add && place == Place::Outside {
            draw_trigger_overlay(canvas, &mut game.fonts, &stage);
        }
        if !self.doc.pattern().notes.is_empty() {
            self.draw_errors(game, &stage, pattern_beats);
        }
        match (auto_cursor, place) {
            (Some(at), _) => {
                let pressed = release(game.now, self.field.clicked_ms);
                cursor_shape(&mut game.canvas, &stage, at, pressed);
            }
            (None, Place::Field(..)) if !game.settings.editor.deny_cursor => {
                if let Some((x, y)) = game.ui.pointer {
                    let share = |at: f32, length: f32| f64::from(at / length * 200.0 - 100.0);
                    let at = Point::new(share(x - field.x, field.w), share(y - field.y, field.h));
                    cursor_shape(&mut game.canvas, &stage, at, 0.0);
                    game.pointer = Pointer::Hidden;
                }
            }
            _ => {}
        }
        game.canvas.restore();

        if let Some(Held::Marquee { area: Area::Field, from, to, .. }) = &self.held {
            draw_marquee(game, *from, *to, 0.15);
        }
    }

    fn update_gone(&mut self, beats: f64) {
        let pattern = self.doc.pattern();
        let gone = gone_bullets(pattern, upper_bound(&pattern.triggers, beats));
        if beats < self.field.gone_beat {
            self.field.preview.reset();
        }
        self.field.gone_beat = beats;
        self.field.gone = gone;
    }

    fn draw_notes(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        (stage, marked): (&Stage, &Stage),
        scene: &Scene,
        beats: f64,
    ) {
        let speed = scene.pattern.information.speed;
        let notes = &scene.pattern.notes[..upper_bound(&scene.pattern.notes, beats + 5.0 / speed)];
        let mut passed: Vec<(usize, f64)> = Vec::new();
        for (i, note) in notes.iter().enumerate().filter(|(_, note)| has_passed(note, beats, speed)) {
            let end = note.beat + if note.is_hold() { note.duration } else { 0.0 };
            let place = passed.iter().position(|(_, other)| *other <= end).unwrap_or(passed.len());
            passed.insert(place, (i, end));
            passed.truncate(GHOSTS.len());
        }
        let ghost = |i: usize| passed.iter().position(|(at, _)| *at == i).map_or(0.0, |rank| GHOSTS[rank]);
        let alpha = |i: usize| if has_passed(&notes[i], beats, speed) { ghost(i) } else { 0.4 };
        let point = |note: &Note| stage.at(Point::new(note.x, note.y));

        for (i, note) in notes.iter().enumerate().rev() {
            if i > 0 {
                let alpha = alpha(i - 1).max(alpha(i));
                if alpha > 0.0 {
                    canvas.line(point(&notes[i - 1]), point(note), 3.0, false, WHITE.alpha(alpha));
                }
            }
            let (x, y) = point(note);
            canvas.save();
            canvas.translate(x, y);
            if has_passed(note, beats, speed) {
                if ghost(i) > 0.0 {
                    draw_ghost(canvas, stage, note, WHITE.alpha(ghost(i)));
                }
                canvas.restore();
                continue;
            }
            let index = scene.index(Kind::Note, i);
            let is_marked =
                self.pointed == Some(Spot { kind: Kind::Note, index }) || self.is_marked(scene.id(Kind::Note, i));
            let progress = note_progress(note, beats, speed);
            draw_note(canvas, if is_marked { marked } else { stage }, note, progress.head, progress.tail);
            if is_marked {
                let gap = stage.note * 1.2;
                let style = label(stage).center();
                outlined(canvas, fonts, &format!("Note_{index}"), 0.0, -gap, &style.baseline(Baseline::Bottom));
                let position = format!("(X: {:.2}, Y: {:.2})", note.x, note.y);
                outlined(canvas, fonts, &position, 0.0, gap, &style.baseline(Baseline::Top));
            }
            canvas.restore();
        }
    }

    /// Returns where bullets appeared or were destroyed, and which ones are in flight.
    fn draw_bullets(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        (stage, marked): (&Stage, &Stage),
        scene: &Scene,
        beats: f64,
    ) -> (Vec<Point>, BTreeSet<usize>) {
        let bullets = &scene.pattern.bullets;
        let (mut exploded, mut flying) = (Vec::new(), BTreeSet::new());
        let first = lower_bound(bullets, beats - BULLET_LIFE_BEATS);
        for (i, bullet) in bullets.iter().enumerate().take(upper_bound(bullets, beats)).skip(first) {
            let index = scene.index(Kind::Bullet, i);
            let shown = ShownBullet::new(bullet, scene.side(i), beats, scene.timing);
            let was_flying = self.field.flying.contains(&index);
            if self.field.gone.contains(&index) {
                if was_flying && !shown.at.is_offscreen() {
                    exploded.push(shown.at);
                }
                continue;
            }
            flying.insert(index);
            if shown.at.is_offscreen() {
                continue;
            }
            if !was_flying {
                exploded.push(shown.at);
            }
            let angle = bullet_angle(&urlate_core::pattern::Bullet { from_left: shown.from_left, ..bullet.clone() });
            let is_marked =
                self.pointed == Some(Spot { kind: Kind::Bullet, index }) || self.is_marked(scene.id(Kind::Bullet, i));
            let ink = self.field.touched.contains(&index).then_some(HIT_BULLET);
            bullet_shape(canvas, if is_marked { marked } else { stage }, shown.at, angle, ink);
            if is_marked {
                let (x, y) = stage.at(shown.at);
                let gap = stage.width / 80.0 * 1.5;
                let align = if shown.from_left { Align::Left } else { Align::Right };
                let style = label(stage).align(align);
                outlined(canvas, fonts, &format!("Bullet_{index}"), x, y - gap, &style.baseline(Baseline::Bottom));
                let below = style.baseline(Baseline::Top);
                outlined(canvas, fonts, &format!("(Angle: {})", to_fixed(bullet.angle, 2)), x, y + gap, &below);
                let location = format!("(Loc: {})", to_fixed(bullet.location, 2));
                outlined(canvas, fonts, &location, x, y + gap + style.size, &below);
            }
        }
        (exploded, flying)
    }

    fn draw_song_info(&mut self, game: &mut Game, stage: &Stage, beats: f64) {
        let speed = to_fixed(self.doc.timing().speed_at(beats), 2);
        let bpm = to_fixed(self.doc.timing().bpm_at(beats), 2);
        let (mut faster, mut quicker) =
            (self.field.speed.update(speed, game.now), self.field.bpm.update(bpm, game.now));
        if !self.song.is_playing() {
            (faster, quicker) = Default::default();
            (self.field.speed, self.field.bpm) = Default::default();
            self.field.speed.update(speed, game.now);
            self.field.bpm.update(bpm, game.now);
        }
        let speed = if speed.fract() == 0.0 { format!("{speed:.1}") } else { speed.to_string() };
        let gap = stage.width / 80.0;
        draw_info(game, stage, -gap, &speed, "speed", faster);
        draw_info(game, stage, gap, &bpm.to_string(), "bpm", quicker);
    }

    /// What a click would add here.
    fn draw_addition(&self, game: &mut Game, marked: &Stage, field: Rect, place: Place) {
        let Place::Field(x, y) = place else { return };
        if self.mode != Mode::Add {
            return;
        }
        if x.abs() > NOTE_AREA {
            let (edge, angle) = if x < 0.0 { (-100.0, 0.0) } else { (100.0, 180.0) };
            bullet_shape(&mut game.canvas, marked, Point::new(edge, self.snap(y)), angle, None);
            return;
        }
        let at = self.note_place(field, x, y);
        let note = Note { beat: 0.0, x: at.x, y: at.y, kind: self.note_kind, direction: 1, duration: 1.0 };
        let (cx, cy) = marked.at(at);
        game.canvas.save();
        game.canvas.translate(cx, cy);
        draw_note(&mut game.canvas, marked, &note, 100.0, 0.0);
        game.canvas.restore();
    }

    fn draw_errors(&self, game: &mut Game, stage: &Stage, beats: f64) {
        let pattern = self.doc.pattern();
        let end = upper_bound(&pattern.notes, beats + 5.0 / pattern.information.speed);
        let style = Style::new(Family::Montserrat, 600, stage.height / 50.0, ERROR).baseline(Baseline::Top);
        let pairs = pattern.notes[..end].windows(2).enumerate();
        let close = pairs.filter(|(_, pair)| (pair[1].beat - pair[0].beat).abs() <= CLOSE_BEATS);
        for (row, (i, pair)) in close.enumerate().take(20) {
            let text = format!(
                "[URLATE] validationError: Note_{} of the beat {} is too close to Note_{i}.",
                i + 1,
                pair[1].beat
            );
            let y = stage.height / 100.0 + stage.height / 40.0 * row as f32;
            game.fonts.draw(&mut game.canvas, &text, stage.height / 100.0, y, &style);
        }
    }
}

/* ---- Shapes ------------------------------------------------------------------------------ */

fn draw_note(canvas: &mut Canvas, stage: &Stage, note: &Note, head: f64, tail: f64) {
    let head = head.max(0.0);
    let ghost = 0.2 * (head * 2.0).min(100.0) as f32 / 100.0;
    let grown = head as f32 / 100.0;
    canvas.save();
    if note.is_hold() {
        hold_note(canvas, stage, grown, tail as f32 / 100.0, head >= 100.0, ghost);
    } else if note.is_wheel() {
        if note.direction < 0 {
            canvas.rotate(PI);
        }
        flick_note(canvas, stage, grown.min(1.0), ghost);
    } else {
        tap_note(canvas, stage, grown.min(1.0), ghost);
    }
    canvas.restore();
}

fn draw_ghost(canvas: &mut Canvas, stage: &Stage, note: &Note, ink: Color) {
    if note.is_wheel() {
        if note.direction < 0 {
            canvas.rotate(PI);
        }
        canvas.flick(stage.note * 0.9, 0.0, ink);
    } else {
        canvas.circle(0.0, 0.0, stage.note, ink);
    }
}

fn label(stage: &Stage) -> Style {
    Style::new(Family::Montserrat, 600, stage.height * 0.03, BLACK)
}

/// Black text with a white outline.
fn outlined(canvas: &mut Canvas, fonts: &mut Fonts, text: &str, x: f32, y: f32, style: &Style) {
    let width = style.size / 12.0;
    for step in 0..8 {
        let (sin, cos) = (step as f32 * PI / 4.0).sin_cos();
        fonts.draw(canvas, text, x + cos * width, y + sin * width, &style.color(WHITE));
    }
    fonts.draw(canvas, text, x, y, style);
}

fn draw_grid(canvas: &mut Canvas, stage: &Stage) {
    let ink = Color::rgb(0xBBBBBB).alpha(0.125);
    for i in 1..40 {
        let x = stage.width / 40.0 * i as f32;
        canvas.rect(Rect::new(x - 1.0, 0.0, 2.0, stage.height), ink);
    }
    for i in 1..20 {
        let y = stage.height / 20.0 * i as f32;
        canvas.rect(Rect::new(0.0, y - 1.0, stage.width, 2.0), ink);
    }
}

fn draw_axis(canvas: &mut Canvas, stage: &Stage) {
    let ink = Color::rgb(0xED3A26).alpha(0.5);
    canvas.rect(Rect::new(stage.width / 2.0 - 1.0, 0.0, 2.0, stage.height), ink);
    canvas.rect(Rect::new(0.0, stage.height / 2.0 - 1.0, stage.width, 2.0), ink);
}

fn draw_trigger_overlay(canvas: &mut Canvas, fonts: &mut Fonts, stage: &Stage) {
    let (w, h) = (stage.width, stage.height);
    canvas.rect(Rect::new(0.0, 0.0, w, h), BLACK.alpha(0.5));
    let (half, y) = (w / 40.0, h / 2.0 - w / 80.0);
    canvas.rect(Rect::new(w / 2.0 - half, y - 1.0, half * 2.0, 2.0), WHITE);
    canvas.rect(Rect::new(w / 2.0 - 1.0, y - half, 2.0, half * 2.0), WHITE);
    let style = Style::new(Family::Montserrat, 500, h / 30.0, WHITE).center().baseline(Baseline::Top);
    fonts.draw(canvas, "Add trigger", w / 2.0, y + half * 1.4, &style);
}

/// A number beside the middle of the top edge, with its unit further out.
fn draw_info(game: &mut Game, stage: &Stage, gap: f32, value: &str, unit: &str, change: Change) {
    let size = (stage.height / 54.0).round();
    let (x, y) = (stage.width / 2.0 + gap, stage.height / 34.0 + size * 0.04);
    let side = gap.signum();
    let align = if side < 0.0 { Align::Right } else { Align::Left };
    let style = Style::new(Family::Montserrat, 700, size, WHITE).align(align).baseline(Baseline::Middle);
    let (fonts, canvas) = (&mut game.fonts, &mut game.canvas);
    let strong = style.color(WHITE.alpha(0.75 + 0.25 * change.highlight));
    let width = fonts.draw(canvas, value, x, y, &strong);
    let weak = style.weight(400).color(WHITE.alpha(0.5 + 0.3 * change.highlight));
    let x = x + side * (width + size * 0.32);
    let width = fonts.draw(canvas, unit, x, y, &weak);
    if change.highlight > 0.0 {
        let half = size * 0.24;
        let cx = x + side * (width + size * 0.32 + half);
        let (rise, ink) = if change.is_up { (half * 0.7, UP) } else { (-half * 0.7, DOWN) };
        canvas.triangle((cx - half, y + rise), (cx + half, y + rise), (cx, y - rise), ink.alpha(change.highlight));
    }
}

pub(super) fn draw_marquee(game: &mut Game, from: (f32, f32), to: (f32, f32), alpha: f32) {
    let rect = Rect::new(from.0.min(to.0), from.1.min(to.1), (to.0 - from.0).abs(), (to.1 - from.1).abs());
    game.canvas.rect(rect, RED.alpha(alpha));
    game.canvas.border(rect, 0.0, 1.0, RED);
}
