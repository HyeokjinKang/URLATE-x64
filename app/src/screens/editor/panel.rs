//! Settings of the selected elements and the chart.

use super::timeline::trigger_look;
use super::{BULLET_INK, Editor};
use crate::app::Game;
use crate::gfx::{Color, Rect, WHITE};
use crate::ui::field::{Look, Stage, Typed, text_box};
use crate::ui::toast::Kind as ToastKind;
use crate::ui::{heading, text};
use std::hash::Hash;
use urlate_core::editor::{KINDS, Kind, Spot};
use urlate_core::pattern::{
    Bullet, Note, TRIGGER_BPM, TRIGGER_NONE, TRIGGER_OPACITY, TRIGGER_REMOVE_BULLET, TRIGGER_SPEED, TRIGGER_TEXT,
    Trigger,
};
use urlate_core::rules::to_precision;

const INK: Color = Color::rgb(0x555555);
const SOFT: Color = Color::rgb(0x777777);
const PURPLE: Color = Color::rgb(0x9D4EC2);
const TYPES: [&str; 7] = ["Destroy", "Destroy All", "BPM", "Opacity", "Speed", "Text", "End"];

/* ---- Input ------------------------------------------------------------------------ */

/// Message about a value that can't be used, and what stands for {max}.
type Refusal = (&'static str, f64);

/// Range of a number, with the messages for values outside of it.
#[derive(Debug, Clone, Copy)]
struct Limits {
    min: f64,
    max: f64,
    low: &'static str,
    high: &'static str,
}

const ANY: Limits = Limits { min: f64::MIN, max: f64::MAX, low: "", high: "" };
const PLACE: Limits = Limits { min: -100.0, max: 100.0, low: "editor_toast_too_low", high: "editor_toast_too_high" };
const TIMING: Limits = Limits { min: 0.0, low: "editor_toast_too_low", ..ANY };
const LENGTH: Limits = Limits { min: 0.0, low: "editor_toast_min_zero", ..ANY };
const OPACITY: Limits = Limits { min: 0.0, max: 1.0, low: "editor_toast_min_zero", high: "editor_toast_max_one" };
/// Time stands still at 0 beats per minute
const BPM: Limits = Limits { min: 0.001, low: "editor_toast_too_low", ..ANY };
/// The same goes for notes that take forever to arrive
const SPEED: Limits = Limits { min: 0.001, max: 5.0, low: "editor_toast_too_low", high: "editor_toast_too_high" };

fn number(typed: &str, limits: Limits) -> Result<f64, Refusal> {
    let value: f64 =
        typed.trim().parse().ok().filter(|v: &f64| v.is_finite()).ok_or(("editor_toast_not_number", 0.0))?;
    if value < limits.min {
        Err((limits.low, limits.max))
    } else if value > limits.max {
        Err((limits.high, limits.max))
    } else {
        Ok(value + 0.0)
    }
}

fn direction(typed: &str) -> Result<f64, Refusal> {
    let value = number(typed, ANY)?;
    if value.abs() == 1.0 { Ok(value) } else { Err(("editor_toast_one_or_minus_one", 0.0)) }
}

/// Side of a bullet: whether it is the left one, or None to switch sides.
fn side(typed: &str) -> Result<Option<bool>, Refusal> {
    match typed.trim().to_uppercase().as_str() {
        "L" | "LEFT" => Ok(Some(true)),
        "R" | "RIGHT" => Ok(Some(false)),
        "" => Ok(None),
        _ => Err(("editor_toast_left_or_right", 0.0)),
    }
}

fn one_of(typed: &str, words: &[&str], message: &'static str) -> Result<String, Refusal> {
    if words.contains(&typed) { Ok(typed.to_owned()) } else { Err((message, 0.0)) }
}

/// The value all of them have, or None when they differ.
fn common(values: impl Iterator<Item = String>) -> Option<String> {
    let mut values = values;
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/* ---- Rows --------------------------------------------------------------------------- */

/// Lines of the panel, from top to bottom.
struct Sheet {
    x: f32,
    width: f32,
    y: f32,
    refusal: Option<Refusal>,
    /// Whether a field was left with Esc
    is_dropped: bool,
}

impl Sheet {
    fn section(&mut self, game: &mut Game, name: &str) {
        let vh = game.u.vh(1.0);
        self.y += vh * 3.0;
        game.write(name, self.x, self.y + vh * 1.1, &heading(600, vh * 1.8, SOFT).spacing(game.u.px(1.0)));
        self.y += vh * 2.2;
    }

    /// Place for the value of a new row, `share` of its width.
    fn row(&mut self, game: &mut Game, label: &str, share: f32, height: f32) -> Rect {
        let vh = game.u.vh(1.0);
        self.y += vh;
        let indent = game.u.vw(1.5);
        let (x, width) = (self.x + indent, self.width * 0.95 - indent);
        game.write(label, x, self.y + height / 2.0, &heading(500, vh * 1.5, SOFT));
        let rect = Rect::new(x + width * (1.0 - share), self.y, width * share, height);
        self.y += height;
        rect
    }

    fn field(&mut self, game: &mut Game, label: &str, value: Option<String>) -> Option<Typed> {
        let rect = self.row(game, label, 0.5, game.u.vh(2.9));
        self.input(game, label, rect, value)
    }

    fn input(&mut self, game: &mut Game, key: &str, rect: Rect, value: Option<String>) -> Option<Typed> {
        let look = Look { weight: 500, size: game.u.vh(1.5), padding: game.u.px(6.0), radius: game.u.px(2.0) };
        let hint = if value.is_none() { "Mixed" } else { "" };
        let typed = text_box(game, ("editor field", key), rect, value.as_deref().unwrap_or(""), hint, look)?;
        self.is_dropped |= typed.stage == Stage::Dropped;
        Some(typed)
    }

    /// The same for a value that has to fit. Values that don't are refused once the field is left.
    fn checked<T>(
        &mut self,
        game: &mut Game,
        label: &str,
        value: Option<String>,
        check: impl Fn(&str) -> Result<T, Refusal>,
    ) -> Option<T> {
        let Typed { text, stage } = self.field(game, label, value)?;
        match check(&text) {
            _ if stage == Stage::Dropped || stage == Stage::Typing && text.trim().is_empty() => None,
            Ok(value) => Some(value),
            Err(refusal) => {
                self.refusal = (stage == Stage::Done).then_some(refusal).or(self.refusal);
                None
            }
        }
    }

    fn shown(&mut self, game: &mut Game, label: &str, value: &str) {
        let rect = self.row(game, label, 0.5, game.u.vh(2.9));
        let style = heading(500, game.u.vh(1.5), Color::rgb(0x999999));
        game.canvas.round_rect(rect, game.u.px(2.0), Color::rgb(0xF6F6F6));
        game.canvas.border(rect, game.u.px(2.0), game.u.px(1.0).max(1.0), Color::rgb(0xDDDDDD));
        let value = game.fonts.ellipsize(value, &style, rect.w - game.u.px(12.0));
        game.write(&value, rect.x + game.u.px(6.0), rect.cy(), &style);
    }

    fn button(&mut self, game: &mut Game, label: &str) -> bool {
        let rect = self.row(game, label, 0.25, game.u.vh(2.5));
        let paper = if game.ui.is_hot(rect) { Color::rgb(0xF0F0F0) } else { WHITE };
        game.canvas.round_rect(rect, game.u.px(2.0), paper);
        game.canvas.border(rect, game.u.px(2.0), game.u.px(1.0).max(1.0), Color::rgb(0xAAAAAA));
        let half = game.u.vh(0.5);
        let (x, y) = (rect.cx(), rect.cy());
        game.canvas.triangle((x - half, y - half), (x - half, y + half), (x + half, y), SOFT);
        game.ui.is_clicked(rect)
    }

    fn select(&mut self, game: &mut Game, key: impl Hash + Copy, label: &str, shown: &str, at: usize) -> Option<usize> {
        let rect = self.row(game, label, 0.5, game.u.vh(2.9));
        let px = game.u.px(1.0).max(1.0);
        let paper = if game.ui.is_hot(rect) { Color::rgb(0xF6F6F6) } else { WHITE };
        game.canvas.round_rect(rect, 2.0 * px, paper);
        game.canvas.border(rect, 2.0 * px, px, Color::rgb(0xBBBBBB));
        let style = heading(500, game.u.vh(1.5), INK);
        game.write(shown, rect.x + game.u.px(6.0), rect.cy(), &style);
        let size = game.u.vh(1.6);
        game.icon("nav-arrow-down", rect.right() - size, rect.cy(), size, SOFT);
        if game.ui.is_clicked(rect) {
            let width = rect.w.max(game.u.vh(17.0));
            let anchor = Rect::new(rect.right() - width, rect.y, width, rect.h);
            game.popup.open(game.now, key, anchor, TYPES.iter().map(|name| (*name).to_owned()).collect(), at);
        }
        game.popup.take(key)
    }
}

/* ---- Panel ------------------------------------------------------------------------------ */

impl Editor {
    pub(super) fn draw_panel(&mut self, game: &mut Game, rect: Rect) {
        let (vh, px) = (game.u.vh(1.0), game.u.px(1.0).max(1.0));
        game.canvas.shadow(rect, 0.0, 5.0 * px, Color::rgb(0x414141).alpha(0.1));
        game.canvas.rect(rect, WHITE);
        let (title, ink) = self.title();
        let head = rect.h * 0.08;
        let (x, width) = (rect.x + rect.w * 0.1, rect.w * 0.8);
        let style = text(500, vh * 2.3, INK);
        let shown = game.fonts.ellipsize(&title, &style, width - vh * 4.0);
        let length = game.fonts.measure(&shown, &style);
        let left = rect.cx() - length / 2.0;
        game.canvas.circle(left - vh * 1.5, rect.y + head / 2.0, vh * 0.55, ink);
        game.write(&shown, left, rect.y + head / 2.0, &style);
        game.canvas.rect(Rect::new(x, rect.y + head, width, px), Color::rgb(0xDEDEDE));

        let mut sheet = Sheet { x, width, y: rect.y + head, refusal: None, is_dropped: false };
        match self.doc.primary() {
            None => self.track_rows(game, &mut sheet),
            Some(_) if self.is_mixed() => self.mixed_rows(game, &mut sheet),
            Some(Spot { kind: Kind::Note, index }) => self.note_rows(game, &mut sheet, index),
            Some(Spot { kind: Kind::Bullet, .. }) => self.bullet_rows(game, &mut sheet),
            Some(Spot { kind: Kind::Trigger, index }) => self.trigger_rows(game, &mut sheet, index),
        }
        if sheet.is_dropped || sheet.refusal.is_some() {
            self.doc.cancel_typing();
        }
        if let Some((message, max)) = sheet.refusal {
            let message = game.lang.get(message).replace("{max}", &max.to_string());
            let title = game.lang.get("editor_toast_input_error");
            game.toasts.show(game.now, ToastKind::Error, title, &message, Some(super::TOAST_MS));
        }
    }

    /// Whether different kinds of elements are selected.
    fn is_mixed(&self) -> bool {
        let spots = self.doc.selected();
        spots.iter().any(|spot| spot.kind != spots[0].kind)
    }

    fn title(&self) -> (String, Color) {
        let Some(primary) = self.doc.primary() else { return ("Settings".into(), PURPLE) };
        let count = self.doc.selected_count();
        if self.is_mixed() {
            return (format!("Mixed ({count})"), Color::rgb(0x999999));
        }
        let pattern = self.doc.pattern();
        let (name, ink) = match primary.kind {
            Kind::Note => (
                "Note",
                Color::rgb([0xF59B42, 0xF54E42, 0x573FA6][pattern.notes[primary.index].kind.clamp(0, 2) as usize]),
            ),
            Kind::Bullet => ("Bullet", BULLET_INK),
            Kind::Trigger => ("Trigger", trigger_look(pattern.triggers[primary.index].kind).1),
        };
        (if count > 1 { format!("{name}s ({count})") } else { format!("{name}_{}", primary.index) }, ink)
    }

    fn common_note(&self, is_same_type: bool, value: impl Fn(&Note) -> f64) -> Option<String> {
        let notes = &self.doc.pattern().notes;
        common(self.doc.targets(is_same_type).iter().map(|spot| value(&notes[spot.index]).to_string()))
    }

    fn common_bullet(&self, value: impl Fn(&Bullet) -> String) -> Option<String> {
        let bullets = &self.doc.pattern().bullets;
        common(self.doc.targets(false).iter().map(|spot| value(&bullets[spot.index])))
    }

    fn common_trigger(&self, value: impl Fn(&Trigger) -> String) -> Option<String> {
        let triggers = &self.doc.pattern().triggers;
        common(self.doc.targets(true).iter().map(|spot| value(&triggers[spot.index])))
    }

    fn timing_row(&mut self, game: &mut Game, sheet: &mut Sheet) {
        let value = common(self.doc.targets(false).iter().map(|spot| self.doc.beat_of(*spot).to_string()));
        if let Some(beat) = sheet.checked(game, "TIMING", value, |typed| number(typed, TIMING)) {
            self.doc.set_timing(to_precision(beat, 10));
        }
    }

    fn delete_row(&mut self, game: &mut Game, sheet: &mut Sheet) {
        if sheet.button(game, "DELETE") {
            self.doc.set_typing(None);
            self.delete(game);
        }
    }

    fn mixed_rows(&mut self, game: &mut Game, sheet: &mut Sheet) {
        let spots = self.doc.selected();
        let counts: Vec<String> = KINDS
            .into_iter()
            .zip(["note", "bullet", "trigger"])
            .map(|(kind, name)| (spots.iter().filter(|spot| spot.kind == kind).count(), name))
            .filter(|(count, _)| *count > 0)
            .map(|(count, name)| format!("{count} {name}{}", if count > 1 { "s" } else { "" }))
            .collect();
        sheet.section(game, "MIXED SELECTION");
        let message = format!(
            "Different kinds of elements are selected ({}). Select only one kind to edit properties together.",
            counts.join(", ")
        );
        let style = heading(500, game.u.vh(1.5), SOFT);
        for line in game.fonts.wrap(&message, &style, sheet.width * 0.9) {
            sheet.y += game.u.vh(2.2);
            game.write(&line, sheet.x + game.u.vw(0.5), sheet.y, &style);
        }
        sheet.y += game.u.vh(1.0);
        sheet.section(game, "ACTION");
        self.delete_row(game, sheet);
    }

    fn note_rows(&mut self, game: &mut Game, sheet: &mut Sheet, index: usize) {
        let note = self.doc.pattern().notes[index].clone();
        sheet.section(game, "POSITION");
        let x = self.common_note(false, |note| note.x);
        if let Some(x) = sheet.checked(game, "X", x, |typed| number(typed, PLACE)) {
            self.doc.edit_notes(false, |note| note.x = x);
        }
        let y = self.common_note(false, |note| note.y);
        if let Some(y) = sheet.checked(game, "Y", y, |typed| number(typed, PLACE)) {
            self.doc.edit_notes(false, |note| note.y = y);
        }
        sheet.section(game, "PROPERTY");
        self.timing_row(game, sheet);
        if note.is_wheel() {
            let value = self.common_note(true, |note| f64::from(note.direction));
            if let Some(value) = sheet.checked(game, "DIRECTION", value, direction) {
                self.doc.edit_notes(true, |note| note.direction = value as i32);
            }
        }
        if note.is_hold() {
            let value = self.common_note(true, |note| note.duration);
            if let Some(value) = sheet.checked(game, "DURATION", value, |typed| number(typed, LENGTH)) {
                self.doc.edit_notes(true, |note| note.duration = value);
            }
        }
        sheet.section(game, "ACTION");
        if sheet.button(game, "CHANGE") {
            self.doc.set_typing(None);
            self.doc.cycle_note_type();
        }
        self.delete_row(game, sheet);
    }

    fn bullet_rows(&mut self, game: &mut Game, sheet: &mut Sheet) {
        sheet.section(game, "POSITION");
        let value = self.common_bullet(|bullet| if bullet.from_left { "L" } else { "R" }.to_owned());
        if let Some(side) = sheet.checked(game, "SIDE", value, side) {
            self.doc.edit_bullets(|bullet| bullet.from_left = side.unwrap_or(!bullet.from_left));
        }
        let value = self.common_bullet(|bullet| bullet.location.to_string());
        if let Some(value) = sheet.checked(game, "LOCATION", value, |typed| number(typed, PLACE)) {
            self.doc.edit_bullets(|bullet| bullet.location = value);
        }
        let value = self.common_bullet(|bullet| bullet.angle.to_string());
        if let Some(value) = sheet.checked(game, "ANGLE", value, |typed| number(typed, ANY)) {
            self.doc.edit_bullets(|bullet| bullet.angle = value);
        }
        sheet.section(game, "PROPERTY");
        self.timing_row(game, sheet);
        let value = self.common_bullet(|bullet| bullet.speed.to_string());
        if let Some(value) = sheet.checked(game, "SPEED", value, |typed| number(typed, ANY)) {
            self.doc.edit_bullets(|bullet| bullet.speed = value);
        }
        sheet.section(game, "ACTION");
        self.delete_row(game, sheet);
    }

    fn trigger_rows(&mut self, game: &mut Game, sheet: &mut Sheet, index: usize) {
        let triggers = &self.doc.pattern().triggers;
        let kind = triggers[index].kind;
        let is_same = self.doc.selected().iter().all(|spot| triggers[spot.index].kind == kind);
        sheet.section(game, "GENERAL");
        let shown = match usize::try_from(kind) {
            _ if !is_same => "Mixed",
            Ok(i) => TYPES.get(i).copied().unwrap_or(""),
            Err(_) => "",
        };
        let at = usize::try_from(kind).unwrap_or(usize::MAX);
        if let Some(kind) = sheet.select(game, "editor trigger type", "TYPE", shown, at) {
            self.doc.set_trigger_type(kind as i32);
            return;
        }
        if kind != TRIGGER_NONE && is_same {
            sheet.section(game, "PROPERTY");
            self.timing_row(game, sheet);
            self.trigger_values(game, sheet, kind);
        }
        sheet.section(game, "ACTION");
        self.delete_row(game, sheet);
    }

    fn trigger_number(
        &mut self,
        game: &mut Game,
        sheet: &mut Sheet,
        label: &str,
        limits: Limits,
        of: impl Fn(&mut Trigger) -> &mut f64,
    ) {
        let value = self.common_trigger(|trigger| of(&mut trigger.clone()).to_string());
        if let Some(value) = sheet.checked(game, label, value, |typed| number(typed, limits)) {
            self.doc.edit_triggers(|trigger| *of(trigger) = value);
        }
    }

    fn trigger_values(&mut self, game: &mut Game, sheet: &mut Sheet, kind: i32) {
        match kind {
            TRIGGER_REMOVE_BULLET => {
                let max = self.doc.pattern().bullets.len().saturating_sub(1) as f64;
                let range = "editor_toast_bullet_range";
                let limits = Limits { min: 0.0, max, low: range, high: range };
                self.trigger_number(game, sheet, "TARGET NUM", limits, |trigger| &mut trigger.num);
            }
            TRIGGER_BPM => self.trigger_number(game, sheet, "BPM", BPM, |trigger| &mut trigger.bpm),
            TRIGGER_OPACITY => self.trigger_number(game, sheet, "OPACITY", OPACITY, |trigger| &mut trigger.opacity),
            TRIGGER_SPEED => self.trigger_number(game, sheet, "SPEED", ANY, |trigger| &mut trigger.speed),
            TRIGGER_TEXT => {
                let value = self.common_trigger(|trigger| trigger.valign.clone());
                let valigns = ["top", "bottom", "middle", "alphabetic", "hanging"];
                let check = |typed: &str| one_of(typed, &valigns, "editor_toast_text_baseline");
                if let Some(value) = sheet.checked(game, "V-ALIGN", value, check) {
                    self.doc.edit_triggers(|trigger| trigger.valign.clone_from(&value));
                }
                let value = self.common_trigger(|trigger| trigger.align.clone());
                let check = |typed: &str| one_of(typed, &["left", "center", "right"], "editor_toast_text_align");
                if let Some(value) = sheet.checked(game, "ALIGN", value, check) {
                    self.doc.edit_triggers(|trigger| trigger.align.clone_from(&value));
                }
                let value = self.common_trigger(|trigger| trigger.weight.clone());
                if let Some(typed) = sheet.field(game, "WEIGHT", value) {
                    self.doc.edit_triggers(|trigger| trigger.weight.clone_from(&typed.text));
                }
                let value = self.common_trigger(|trigger| trigger.size.clone());
                if let Some(typed) = sheet.field(game, "SIZE", value) {
                    self.doc.edit_triggers(|trigger| trigger.size.clone_from(&typed.text));
                }
            }
            _ => return,
        }
        if kind != TRIGGER_REMOVE_BULLET {
            self.trigger_number(game, sheet, "DURATION", LENGTH, |trigger| &mut trigger.duration);
        }
        if kind == TRIGGER_TEXT {
            self.trigger_number(game, sheet, "X", PLACE, |trigger| &mut trigger.x);
            self.trigger_number(game, sheet, "Y", PLACE, |trigger| &mut trigger.y);
            sheet.section(game, "VALUE");
            let value = self.common_trigger(|trigger| trigger.text.clone());
            let height = game.u.vh(2.9);
            sheet.row(game, "TEXT", 0.0, game.u.vh(1.5));
            sheet.y += game.u.vh(1.0);
            let indent = game.u.vw(1.5);
            let rect = Rect::new(sheet.x + indent, sheet.y, sheet.width * 0.95 - indent, height);
            sheet.y += height;
            if let Some(typed) = sheet.input(game, "TEXT", rect, value) {
                self.doc.edit_triggers(|trigger| trigger.text.clone_from(&typed.text));
            }
        }
    }

    fn track_rows(&mut self, game: &mut Game, sheet: &mut Sheet) {
        let information = self.doc.pattern().information.clone();
        sheet.section(game, "INFORMATION");
        sheet.shown(game, "TRACK", &information.track);
        sheet.shown(game, "PRODUCER", &information.producer);
        if let Some(author) = sheet.field(game, "AUTHOR", Some(information.author.clone())) {
            self.doc.set_credits(&author.text, &information.comment);
        }
        if let Some(comment) = sheet.field(game, "COMMENT", Some(information.comment.clone())) {
            let author = self.doc.pattern().information.author.clone();
            self.doc.set_credits(&author, &comment.text);
        }
        sheet.section(game, "PROPERTY");
        let value = Some(information.bpm.to_string());
        if let Some(bpm) = sheet.checked(game, "BPM", value, |typed| number(typed, BPM)) {
            self.doc.edit_information(|information| information.bpm = bpm);
        }
        let value = Some(information.speed.to_string());
        if let Some(speed) = sheet.checked(game, "SPEED", value, |typed| number(typed, SPEED)) {
            self.doc.edit_information(|information| information.speed = speed);
        }
        let value = Some(information.offset.to_string());
        if let Some(offset) = sheet.checked(game, "SYNC", value, |typed| number(typed, ANY)) {
            self.doc.edit_information(|information| information.offset = offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_stay_in_their_range() {
        assert_eq!(number(" 12.5 ", PLACE), Ok(12.5));
        assert_eq!(number("100.1", PLACE), Err(("editor_toast_too_high", 100.0)));
        assert_eq!(number("-101", PLACE).unwrap_err().0, "editor_toast_too_low");
        assert_eq!(number("-1", LENGTH).unwrap_err().0, "editor_toast_min_zero");
        for text in ["", "abc", "inf", "NaN"] {
            assert_eq!(number(text, ANY).unwrap_err().0, "editor_toast_not_number");
        }
        assert!(number("0", BPM).is_err());
    }

    #[test]
    fn a_side_can_be_written_out_or_left_empty_to_switch() {
        assert_eq!(side("left"), Ok(Some(true)));
        assert_eq!(side("r"), Ok(Some(false)));
        assert_eq!(side(""), Ok(None));
        assert!(side("up").is_err());
    }

    #[test]
    fn different_values_have_nothing_in_common() {
        let all = |values: &[&str]| common(values.iter().map(|value| (*value).to_owned()));
        assert_eq!(all(&["1", "1"]), Some("1".into()));
        assert_eq!(all(&["1", "2"]), None);
    }
}
