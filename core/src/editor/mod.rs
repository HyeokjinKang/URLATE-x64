//! The chart being edited: selection, history and edits. Mirrors public/js/editor.js.

mod lanes;
mod tween;

pub use lanes::{LaneItem, Lanes, assign_lanes, duration_of};
pub use tween::{Shown, ShownBullet, Tween};

use crate::pattern::{
    Bullet, Information, Note, Pattern, TRIGGER_BPM, TRIGGER_NONE, TRIGGER_OPACITY, TRIGGER_REMOVE_BULLET,
    TRIGGER_SPEED, TRIGGER_TEXT, Timing, Trigger,
};
use crate::rules::to_precision;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub const PATTERN_VERSION: &str = "1.1";
const HISTORY_LIMIT: usize = 50;
const DEFAULT_DURATION: f64 = 4.0;

/// Identifies an element while it moves through the chart.
pub type Id = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Note,
    Bullet,
    Trigger,
}

pub const KINDS: [Kind; 3] = [Kind::Note, Kind::Bullet, Kind::Trigger];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub kind: Kind,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Element {
    Note(Note),
    Bullet(Bullet),
    Trigger(Trigger),
}

impl Element {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Note(_) => Kind::Note,
            Self::Bullet(_) => Kind::Bullet,
            Self::Trigger(_) => Kind::Trigger,
        }
    }

    pub fn beat(&self) -> f64 {
        match self {
            Self::Note(n) => n.beat,
            Self::Bullet(b) => b.beat,
            Self::Trigger(t) => t.beat,
        }
    }

    fn beat_mut(&mut self) -> &mut f64 {
        match self {
            Self::Note(n) => &mut n.beat,
            Self::Bullet(b) => &mut b.beat,
            Self::Trigger(t) => &mut t.beat,
        }
    }
}

pub fn new_note(beat: f64, kind: i32, x: f64, y: f64) -> Element {
    Element::Note(Note { beat, x, y, kind, direction: 1, duration: DEFAULT_DURATION })
}

pub fn new_bullet(beat: f64, from_left: bool, location: f64) -> Element {
    Element::Bullet(Bullet { beat, from_left, location, angle: 0.0, speed: 2.0 })
}

pub fn new_trigger(beat: f64, information: &Information) -> Element {
    Element::Trigger(Trigger {
        beat,
        kind: TRIGGER_NONE,
        num: 0.0,
        bpm: information.bpm,
        opacity: 1.0,
        speed: information.speed,
        duration: DEFAULT_DURATION,
        x: 0.0,
        y: 0.0,
        align: "center".into(),
        valign: "middle".into(),
        weight: "400".into(),
        size: "3vh".into(),
        text: String::new(),
    })
}

/* ---- Clipboard ---------------------------------------------------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    element: Element,
    /// Copied bullet a destroy trigger points at.
    #[serde(default)]
    target: Option<usize>,
    /// Bullet of the chart it points at when that bullet wasn't copied.
    #[serde(skip)]
    bullet: Option<Id>,
}

impl Entry {
    fn is_unlinked(&self) -> bool {
        self.target.is_none() && matches!(&self.element, Element::Trigger(t) if t.kind == TRIGGER_REMOVE_BULLET)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clipboard {
    track: String,
    beat: f64,
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pasted {
    pub count: usize,
    /// Destroy triggers that lost their bullet on the way to another track.
    pub unlinked: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorError {
    NothingSelected,
    OnlyTriggers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/* ---- Document ----------------------------------------------------------- */

#[derive(Debug, Clone)]
struct State {
    pattern: Pattern,
    ids: [Vec<Id>; 3],
}

#[derive(Debug, Clone)]
struct Drag {
    anchor: Element,
    members: Vec<(Id, Element)>,
}

/// A value that is being typed. All of its changes are one step of the history.
#[derive(Debug, Clone, Copy)]
struct Typing {
    field: u64,
    is_recorded: bool,
}

#[derive(Debug)]
pub struct Document {
    state: State,
    next_id: Id,
    primary: Option<Id>,
    selection: BTreeSet<Id>,
    history: Vec<Rc<State>>,
    seek: usize,
    drag: Option<Drag>,
    clipboard: Option<Clipboard>,
    timing: Timing,
    revision: u64,
    saved: String,
    typing: Option<Typing>,
    pub tween: Tween,
}

impl Document {
    pub fn new(mut pattern: Pattern) -> Self {
        pattern.information.version = PATTERN_VERSION.into();
        let mut next_id = 0;
        let mut take = |count: usize| -> Vec<Id> {
            (0..count)
                .map(|_| {
                    next_id += 1;
                    next_id
                })
                .collect()
        };
        let ids = [take(pattern.notes.len()), take(pattern.bullets.len()), take(pattern.triggers.len())];
        let mut document = Self {
            timing: Timing::new(&pattern),
            saved: pattern.to_json(),
            state: State { pattern, ids },
            next_id,
            primary: None,
            selection: BTreeSet::new(),
            history: Vec::new(),
            seek: 0,
            drag: None,
            clipboard: None,
            revision: 0,
            typing: None,
            tween: Tween::default(),
        };
        document.sort();
        document.refresh();
        document.history.push(Rc::new(document.state.clone()));
        document
    }

    pub fn blank(track: &str, producer: &str, author: &str, bpm: f64) -> Pattern {
        Pattern {
            information: Information {
                version: PATTERN_VERSION.into(),
                track: track.into(),
                producer: producer.into(),
                author: author.into(),
                comment: format!("Hello. This is {author}."),
                bpm,
                speed: 2.0,
                offset: 0.0,
                extra: Default::default(),
            },
            notes: Vec::new(),
            bullets: Vec::new(),
            triggers: Vec::new(),
            extra: Default::default(),
        }
    }

    pub fn pattern(&self) -> &Pattern {
        &self.state.pattern
    }

    pub fn timing(&self) -> &Timing {
        &self.timing
    }

    /// The chart as it should be drawn, while an edit is still moving.
    pub fn shown(&self) -> Option<Shown> {
        self.tween.shown(&self.state.pattern, &self.state.ids)
    }

    /// Grows with every change, so that what is derived from the chart can be cached.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn ids(&self, kind: Kind) -> &[Id] {
        &self.state.ids[kind as usize]
    }

    pub fn id_at(&self, spot: Spot) -> Option<Id> {
        self.ids(spot.kind).get(spot.index).copied()
    }

    pub fn spot_of(&self, id: Id) -> Option<Spot> {
        KINDS
            .into_iter()
            .find_map(|kind| self.ids(kind).iter().position(|i| *i == id).map(|index| Spot { kind, index }))
    }

    pub fn beat_of(&self, spot: Spot) -> f64 {
        match spot.kind {
            Kind::Note => self.state.pattern.notes[spot.index].beat,
            Kind::Bullet => self.state.pattern.bullets[spot.index].beat,
            Kind::Trigger => self.state.pattern.triggers[spot.index].beat,
        }
    }

    pub fn element(&self, spot: Spot) -> Element {
        match spot.kind {
            Kind::Note => Element::Note(self.state.pattern.notes[spot.index].clone()),
            Kind::Bullet => Element::Bullet(self.state.pattern.bullets[spot.index].clone()),
            Kind::Trigger => Element::Trigger(self.state.pattern.triggers[spot.index].clone()),
        }
    }

    fn put(&mut self, spot: Spot, element: Element) {
        let pattern = &mut self.state.pattern;
        match element {
            Element::Note(n) => pattern.notes[spot.index] = n,
            Element::Bullet(b) => pattern.bullets[spot.index] = b,
            Element::Trigger(t) => pattern.triggers[spot.index] = t,
        }
    }

    fn push(&mut self, element: Element) -> Id {
        self.next_id += 1;
        self.state.ids[element.kind() as usize].push(self.next_id);
        let pattern = &mut self.state.pattern;
        match element {
            Element::Note(n) => pattern.notes.push(n),
            Element::Bullet(b) => pattern.bullets.push(b),
            Element::Trigger(t) => pattern.triggers.push(t),
        }
        self.next_id
    }

    fn refresh(&mut self) {
        self.timing = Timing::new(&self.state.pattern);
        self.revision += 1;
    }

    /* ---- Destroy trigger links ---------------------------------------------- */

    fn links(&self) -> BTreeMap<Id, Id> {
        let triggers = self.state.pattern.triggers.iter().zip(self.ids(Kind::Trigger));
        triggers
            .filter(|(trigger, _)| trigger.kind == TRIGGER_REMOVE_BULLET && trigger.num >= 0.0)
            .filter_map(|(trigger, id)| Some((*id, *self.ids(Kind::Bullet).get(trigger.num as usize)?)))
            .collect()
    }

    fn relink(&mut self, links: &BTreeMap<Id, Id>) {
        let State { pattern, ids } = &mut self.state;
        for (trigger, id) in pattern.triggers.iter_mut().zip(&ids[Kind::Trigger as usize]) {
            let Some(bullet) = links.get(id) else { continue };
            if let Some(num) = ids[Kind::Bullet as usize].iter().position(|i| i == bullet) {
                trigger.num = num as f64;
            }
        }
    }

    /// Order the elements by beat. Destroy triggers keep their bullet.
    fn sort(&mut self) {
        fn order<T>(items: &mut Vec<T>, ids: &mut Vec<Id>, beat: fn(&T) -> f64) {
            if items.is_sorted_by(|a, b| beat(a) <= beat(b)) {
                return;
            }
            let mut pairs: Vec<(T, Id)> = items.drain(..).zip(ids.drain(..)).collect();
            pairs.sort_by(|a, b| beat(&a.0).total_cmp(&beat(&b.0)));
            (*items, *ids) = pairs.into_iter().unzip();
        }
        let links = self.links();
        let State { pattern, ids: [notes, bullets, triggers] } = &mut self.state;
        order(&mut pattern.notes, notes, |n| n.beat);
        order(&mut pattern.bullets, bullets, |b| b.beat);
        order(&mut pattern.triggers, triggers, |t| t.beat);
        self.relink(&links);
    }

    /* ---- Selection ---------------------------------------------------------- */

    pub fn primary(&self) -> Option<Spot> {
        self.primary.and_then(|id| self.spot_of(id))
    }

    pub fn is_primary(&self, id: Id) -> bool {
        self.primary == Some(id)
    }

    pub fn is_selected(&self, id: Id) -> bool {
        self.is_primary(id) || self.selection.contains(&id)
    }

    pub fn has_group(&self) -> bool {
        !self.selection.is_empty()
    }

    pub fn selected_count(&self) -> usize {
        self.selection.len() + usize::from(self.primary.is_some_and(|id| !self.selection.contains(&id)))
    }

    /// Selected elements in chart order, notes first.
    pub fn selected(&self) -> Vec<Spot> {
        if self.selected_count() == 0 {
            return Vec::new();
        }
        KINDS
            .into_iter()
            .flat_map(|kind| {
                let ids = self.ids(kind).iter().enumerate();
                ids.filter(|(_, id)| self.is_selected(**id)).map(move |(index, _)| Spot { kind, index })
            })
            .collect()
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.primary = None;
    }

    pub fn set_primary(&mut self, spot: Option<Spot>) {
        self.primary = spot.and_then(|spot| self.id_at(spot));
    }

    fn ensure_primary(&mut self) {
        if self.primary().is_none() {
            let first = self.selected().into_iter().min_by(|a, b| self.beat_of(*a).total_cmp(&self.beat_of(*b)));
            self.set_primary(first);
        }
    }

    /// Select only this element, or nothing when it is already the only one.
    pub fn select(&mut self, spot: Option<Spot>) {
        let is_same = self.selection.is_empty() && spot.is_some() && self.primary() == spot;
        self.selection.clear();
        self.set_primary(spot.filter(|_| !is_same));
    }

    pub fn toggle(&mut self, spot: Spot) {
        let Some(id) = self.id_at(spot) else { return };
        self.selection.extend(self.primary);
        if self.selection.remove(&id) {
            self.primary = None;
            self.ensure_primary();
        } else {
            self.selection.insert(id);
            self.primary = Some(id);
        }
    }

    /// Select everything between the primary element and this one, of the kinds of both.
    pub fn select_range(&mut self, spot: Spot) {
        let anchor = self.primary().unwrap_or(spot);
        let (a, b) = (self.beat_of(anchor), self.beat_of(spot));
        for kind in BTreeSet::from([anchor.kind, spot.kind]) {
            for index in 0..self.ids(kind).len() {
                let beat = self.beat_of(Spot { kind, index });
                if beat >= a.min(b) && beat <= a.max(b) {
                    self.selection.insert(self.ids(kind)[index]);
                }
            }
        }
        self.set_primary(Some(spot));
    }

    pub fn add_to_selection(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.selection.extend(ids);
        self.ensure_primary();
    }

    pub fn select_all(&mut self, is_shown: impl Fn(Kind) -> bool) {
        self.selection =
            KINDS.into_iter().filter(|kind| is_shown(*kind)).flat_map(|kind| self.ids(kind).iter().copied()).collect();
        self.ensure_primary();
    }

    /// Keep only what is shown, after the timeline filter changed.
    pub fn deselect_hidden(&mut self, is_shown: impl Fn(Kind) -> bool) {
        let hidden: Vec<Id> =
            KINDS.into_iter().filter(|kind| !is_shown(*kind)).flat_map(|kind| self.ids(kind).iter().copied()).collect();
        self.selection.retain(|id| !hidden.contains(id));
        if self.primary.is_some_and(|id| hidden.contains(&id)) {
            self.primary = None;
        }
        self.ensure_primary();
    }

    /* ---- History ------------------------------------------------------------ */

    fn commit(&mut self) {
        self.refresh();
        self.drag = None;
        if let Some(previous) = self.history.get(self.seek) {
            let previous = Rc::clone(previous);
            self.tween.start(&previous.pattern, &previous.ids, &self.state.pattern, &self.state.ids);
        }
        self.record();
    }

    fn record(&mut self) {
        self.history.truncate(self.seek + 1);
        if let Some(typing) = &mut self.typing
            && std::mem::replace(&mut typing.is_recorded, true)
        {
            self.history.pop();
        }
        self.history.push(Rc::new(self.state.clone()));
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.seek = self.history.len() - 1;
    }

    fn restore(&mut self, seek: Option<usize>) {
        self.drag = None;
        if let Some((seek, state)) = seek.and_then(|i| Some((i, Rc::clone(self.history.get(i)?)))) {
            self.seek = seek;
            let Information { author, comment, .. } = self.state.pattern.information.clone();
            let before = std::mem::replace(&mut self.state, (*state).clone());
            self.state.pattern.information.author = author;
            self.state.pattern.information.comment = comment;
            self.tween.start(&before.pattern, &before.ids, &self.state.pattern, &self.state.ids);
            self.refresh();
        }
        self.clear_selection();
    }

    /// Tell which field letters go to, in every frame.
    pub fn set_typing(&mut self, field: Option<u64>) {
        if self.typing.map(|typing| typing.field) != field {
            self.typing = field.map(|field| Typing { field, is_recorded: false });
        }
    }

    /// Take back what was typed into the field.
    pub fn cancel_typing(&mut self) {
        if self.typing.take().is_some_and(|typing| typing.is_recorded) {
            let (selection, primary) = (self.selection.clone(), self.primary);
            self.undo();
            self.history.truncate(self.seek + 1);
            (self.selection, self.primary) = (selection, primary);
        }
    }

    pub fn undo(&mut self) {
        self.restore(self.seek.checked_sub(1));
    }

    pub fn redo(&mut self) {
        self.restore(Some(self.seek + 1));
    }

    /// Whether the chart differs from the file it was last written to.
    pub fn is_unsaved(&self) -> bool {
        self.state.pattern.to_json() != self.saved
    }

    pub fn mark_saved(&mut self, json: String) {
        self.saved = json;
    }

    /// Treat the chart as never written, such as one recovered after a crash.
    pub fn mark_unsaved(&mut self) {
        self.saved.clear();
    }

    /* ---- Elements ----------------------------------------------------------- */

    /// The new element becomes the only selected one.
    pub fn add(&mut self, element: Element) {
        let id = self.push(element);
        self.sort();
        self.commit();
        self.selection.clear();
        self.primary = Some(id);
    }

    /// Delete what is selected. Destroy triggers go with their bullet, and their indexes are returned.
    pub fn delete_selected(&mut self) -> Vec<usize> {
        let mut removed: BTreeSet<Id> = self.selected().into_iter().filter_map(|spot| self.id_at(spot)).collect();
        if removed.is_empty() {
            return Vec::new();
        }
        let links = self.links();
        let mut orphans = Vec::new();
        for (index, id) in self.state.ids[Kind::Trigger as usize].iter().enumerate() {
            if !removed.contains(id) && links.get(id).is_some_and(|bullet| removed.contains(bullet)) {
                orphans.push((index, *id));
            }
        }
        removed.extend(orphans.iter().map(|(_, id)| *id));

        fn sweep<T>(items: &mut Vec<T>, ids: &mut Vec<Id>, removed: &BTreeSet<Id>) {
            let mut keep = ids.iter().map(|id| !removed.contains(id));
            items.retain(|_| keep.next().unwrap_or(true));
            ids.retain(|id| !removed.contains(id));
        }
        let State { pattern, ids: [notes, bullets, triggers] } = &mut self.state;
        sweep(&mut pattern.notes, notes, &removed);
        sweep(&mut pattern.bullets, bullets, &removed);
        sweep(&mut pattern.triggers, triggers, &removed);
        self.relink(&links);
        self.clear_selection();
        self.commit();
        orphans.into_iter().map(|(index, _)| index).collect()
    }

    fn selected_elements(&self) -> Vec<(Spot, Element)> {
        self.selected().into_iter().map(|spot| (spot, self.element(spot))).collect()
    }

    fn earliest_selected(&self) -> Option<f64> {
        self.selected().into_iter().map(|spot| self.beat_of(spot)).min_by(f64::total_cmp)
    }

    fn entries(&self) -> Vec<Entry> {
        let selected = self.selected_elements();
        let links = self.links();
        selected
            .iter()
            .map(|(spot, element)| {
                let bullet = self.id_at(*spot).and_then(|id| links.get(&id)).copied();
                let target = bullet.and_then(|id| selected.iter().position(|(s, _)| self.id_at(*s) == Some(id)));
                Entry { element: element.clone(), target, bullet: bullet.filter(|_| target.is_none()) }
            })
            .collect()
    }

    fn insert(&mut self, entries: &[Entry], offset: f64) -> usize {
        let links: BTreeMap<Id, Id> = {
            let ids: Vec<Id> = entries
                .iter()
                .map(|entry| {
                    let mut element = entry.element.clone();
                    let beat = element.beat_mut();
                    *beat = to_precision(*beat + offset, 10);
                    self.push(element)
                })
                .collect();
            self.selection = ids.iter().copied().collect();
            let bullet_of = |entry: &Entry| entry.target.and_then(|i| ids.get(i).copied()).or(entry.bullet);
            entries.iter().zip(&ids).filter_map(|(entry, id)| Some((*id, bullet_of(entry)?))).collect()
        };
        self.relink(&links);
        self.sort();
        self.primary = None;
        self.ensure_primary();
        self.commit();
        entries.len()
    }

    /// Returns how many elements were copied.
    pub fn copy(&mut self) -> usize {
        let Some(beat) = self.earliest_selected() else { return 0 };
        let entries = self.entries();
        let count = entries.len();
        self.clipboard = Some(Clipboard { track: self.state.pattern.information.track.clone(), beat, entries });
        count
    }

    pub fn clipboard(&self) -> Option<&Clipboard> {
        self.clipboard.as_ref()
    }

    pub fn set_clipboard(&mut self, clipboard: Option<Clipboard>) {
        self.clipboard = clipboard;
    }

    pub fn paste(&mut self, beat: f64) -> Option<Pasted> {
        let clipboard = self.clipboard.take()?;
        let count = self.insert(&clipboard.entries, to_precision(beat - clipboard.beat, 10));
        let is_foreign = clipboard.track != self.state.pattern.information.track;
        let unlinked = if is_foreign { clipboard.entries.iter().filter(|e| e.is_unlinked()).count() } else { 0 };
        self.clipboard = Some(clipboard);
        Some(Pasted { count, unlinked })
    }

    /// Copy the selection right behind itself. Returns how many elements were added.
    pub fn duplicate(&mut self, split: f64) -> usize {
        let beats: Vec<f64> = self.selected().into_iter().map(|spot| self.beat_of(spot)).collect();
        if beats.is_empty() {
            return 0;
        }
        let first = beats.iter().copied().fold(f64::INFINITY, f64::min);
        let last = beats.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let entries = self.entries();
        self.insert(&entries, to_precision(last - first + 1.0 / split, 10))
    }

    /* ---- Moving ------------------------------------------------------------- */

    /// Move the selection so that its first element lands on `beat`.
    pub fn set_timing(&mut self, beat: f64) {
        let Some(earliest) = self.earliest_selected().filter(|earliest| *earliest != beat) else { return };
        for (spot, mut element) in self.selected_elements() {
            let at = element.beat_mut();
            *at = to_precision(*at + beat - earliest, 10);
            self.put(spot, element);
        }
        self.sort();
        self.commit();
    }

    /// Move the selection to the next or previous line of the beat grid.
    pub fn nudge(&mut self, is_forward: bool, split: f64) {
        let Some(earliest) = self.earliest_selected() else { return };
        let target = next_line(earliest, split, is_forward, 1e-6);
        if target >= 0.0 {
            self.set_timing(target);
        }
    }

    pub fn mirror(&mut self, axes: &[Axis]) -> Result<(), MirrorError> {
        let selected = self.selected_elements();
        if selected.is_empty() {
            return Err(MirrorError::NothingSelected);
        }
        if selected.iter().all(|(spot, _)| spot.kind == Kind::Trigger) {
            return Err(MirrorError::OnlyTriggers);
        }
        for (spot, mut element) in selected {
            for axis in axes {
                match (&mut element, axis) {
                    (Element::Note(n), Axis::X) => n.x = flip(n.x),
                    (Element::Note(n), Axis::Y) => {
                        n.y = flip(n.y);
                        if n.is_wheel() {
                            n.direction *= -1;
                        }
                    }
                    (Element::Bullet(b), axis) => {
                        match axis {
                            Axis::X => b.from_left = !b.from_left,
                            Axis::Y => b.location = flip(b.location),
                        }
                        b.angle = flip(b.angle);
                    }
                    (Element::Trigger(_), _) => {}
                }
            }
            self.put(spot, element);
        }
        self.commit();
        Ok(())
    }

    /// Hold an element. The rest of the selection follows when it is part of it.
    pub fn start_drag(&mut self, spot: Spot) {
        let Some(id) = self.id_at(spot) else { return };
        let spots = if self.is_selected(id) { self.selected() } else { vec![spot] };
        let members = spots.into_iter().filter_map(|s| Some((self.id_at(s)?, self.element(s)))).collect();
        self.drag = Some(Drag { anchor: self.element(spot), members });
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Move the held elements on the field by a distance from where they were picked up.
    /// Nothing moves when one of them would leave the field.
    pub fn drag_on_field(&mut self, dx: f64, dy: f64, snap: impl Fn(f64) -> f64) {
        let Some(drag) = self.drag.take() else { return };
        let (x, y) = match &drag.anchor {
            Element::Note(n) => (n.x, n.y),
            Element::Bullet(b) => (0.0, b.location),
            Element::Trigger(_) => (0.0, 0.0),
        };
        let (dx, dy) = (snap(x + dx) - x, snap(y + dy) - y);
        let in_range = |value: f64| (-100.0..=100.0).contains(&value);
        let mut moved = Vec::new();
        for (id, origin) in &drag.members {
            let mut element = origin.clone();
            let fits = match &mut element {
                Element::Note(n) => {
                    (n.x, n.y) = (n.x + dx, n.y + dy);
                    in_range(n.x) && in_range(n.y)
                }
                Element::Bullet(b) => {
                    b.location += dy;
                    in_range(b.location)
                }
                Element::Trigger(_) => continue,
            };
            if !fits {
                moved.clear();
                break;
            }
            moved.push((*id, element));
        }
        self.put_moved(moved);
        self.drag = Some(drag);
    }

    /// Move the held elements in time, so that the one under the cursor lands on `beat`.
    pub fn drag_in_time(&mut self, beat: f64) {
        let Some(drag) = self.drag.take() else { return };
        let earliest = drag.members.iter().map(|(_, e)| e.beat()).fold(f64::INFINITY, f64::min);
        let delta = (beat - drag.anchor.beat()).max(-earliest);
        let mut moved = Vec::new();
        for (id, origin) in &drag.members {
            let mut element = origin.clone();
            *element.beat_mut() = to_precision(origin.beat() + delta, 10);
            moved.push((*id, element));
        }
        self.put_moved(moved);
        self.sort();
        self.refresh();
        self.drag = Some(drag);
    }

    fn put_moved(&mut self, moved: Vec<(Id, Element)>) {
        let spots: BTreeMap<Id, Spot> = self.spots(moved.iter().map(|(id, _)| *id));
        let mut is_changed = false;
        for (id, element) in moved {
            let Some(spot) = spots.get(&id) else { continue };
            if self.element(*spot) != element {
                self.put(*spot, element);
                is_changed = true;
            }
        }
        if is_changed {
            self.revision += 1;
        }
    }

    fn spots(&self, ids: impl Iterator<Item = Id>) -> BTreeMap<Id, Spot> {
        let wanted: BTreeSet<Id> = ids.collect();
        let mut spots = BTreeMap::new();
        for kind in KINDS {
            for (index, id) in self.ids(kind).iter().enumerate() {
                if wanted.contains(id) {
                    spots.insert(*id, Spot { kind, index });
                }
            }
        }
        spots
    }

    pub fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        let spots = self.spots(drag.members.iter().map(|(id, _)| *id));
        let is_changed =
            drag.members.iter().any(|(id, origin)| spots.get(id).is_some_and(|spot| self.element(*spot) != *origin));
        if is_changed {
            self.refresh();
            self.record();
        }
    }

    /* ---- Properties --------------------------------------------------------- */

    /// What an edit in the settings panel applies to: the selected elements of the primary's kind,
    /// and of its type too for triggers or when asked.
    pub fn targets(&self, is_same_type: bool) -> Vec<Spot> {
        let Some(primary) = self.primary() else { return Vec::new() };
        let type_of = |spot: Spot| match spot.kind {
            Kind::Note => self.state.pattern.notes[spot.index].kind,
            Kind::Bullet => 0,
            Kind::Trigger => self.state.pattern.triggers[spot.index].kind,
        };
        let needs_type = is_same_type || primary.kind == Kind::Trigger;
        self.selected()
            .into_iter()
            .filter(|spot| spot.kind == primary.kind && (!needs_type || type_of(*spot) == type_of(primary)))
            .collect()
    }

    pub fn edit_notes(&mut self, is_same_type: bool, edit: impl Fn(&mut Note)) {
        for spot in self.targets(is_same_type).into_iter().filter(|s| s.kind == Kind::Note) {
            edit(&mut self.state.pattern.notes[spot.index]);
        }
        self.commit_if_changed();
    }

    pub fn edit_bullets(&mut self, edit: impl Fn(&mut Bullet)) {
        for spot in self.targets(false).into_iter().filter(|s| s.kind == Kind::Bullet) {
            edit(&mut self.state.pattern.bullets[spot.index]);
        }
        self.commit_if_changed();
    }

    pub fn edit_triggers(&mut self, edit: impl Fn(&mut Trigger)) {
        for spot in self.targets(true).into_iter().filter(|s| s.kind == Kind::Trigger) {
            edit(&mut self.state.pattern.triggers[spot.index]);
        }
        self.commit_if_changed();
    }

    pub fn edit_information(&mut self, edit: impl Fn(&mut Information)) {
        edit(&mut self.state.pattern.information);
        self.commit_if_changed();
    }

    /// Author and comment stay out of the history.
    pub fn set_credits(&mut self, author: &str, comment: &str) {
        self.state.pattern.information.author = author.into();
        self.state.pattern.information.comment = comment.into();
        self.revision += 1;
    }

    fn commit_if_changed(&mut self) {
        if self.history.get(self.seek).is_none_or(|last| last.pattern != self.state.pattern) {
            self.commit();
        }
    }

    /// Turn the notes into the next type: tap, flick, hold.
    pub fn cycle_note_type(&mut self) {
        let Some(Spot { kind: Kind::Note, index }) = self.primary() else { return };
        let kind = (self.state.pattern.notes[index].kind + 1) % 3;
        self.edit_notes(false, |note| {
            note.kind = kind;
            note.direction = 1;
        });
    }

    pub fn set_trigger_type(&mut self, kind: i32) {
        for spot in self.selected().into_iter().filter(|s| s.kind == Kind::Trigger) {
            let trigger = &mut self.state.pattern.triggers[spot.index];
            if trigger.kind != kind {
                match kind {
                    TRIGGER_BPM | TRIGGER_OPACITY | TRIGGER_SPEED => trigger.duration = 0.0,
                    TRIGGER_TEXT => trigger.duration = DEFAULT_DURATION,
                    _ => {}
                }
            }
            trigger.kind = kind;
        }
        self.commit_if_changed();
    }
}

/// -0 would be written to the file.
fn flip(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { -value }
}

/// Next or previous line of a grid with `split` lines per beat.
pub fn next_line(beat: f64, split: f64, is_forward: bool, slack: f64) -> f64 {
    let step = beat * split;
    if is_forward { ((step + slack).floor() + 1.0) / split } else { ((step - slack).ceil() - 1.0) / split }
}

#[cfg(test)]
mod tests;
