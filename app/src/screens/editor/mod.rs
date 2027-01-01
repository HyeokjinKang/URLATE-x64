//! The chart editor. Mirrors views/editor.ejs and public/js/editor.js.

mod chrome;
mod commands;
mod field;
mod panel;
mod song;
mod start;
mod timeline;

use super::home::{Entry, HomeScreen};
use super::play::loading::{load_skin, load_song};
use super::play::{PlayScreen, Setup};
use crate::app::{Game, Pending, Screen};
use crate::game::skin::{Fill, Skin, Stroke};
use crate::gfx::{BLACK, Color, Rect};
use crate::net::api::Track;
use crate::platform::files::{Picked, Picking};
use crate::ui::dialog::Question;
use crate::ui::ease::EASE_IN_OUT;
use crate::ui::pictures::Picture;
use crate::ui::toast::Kind as ToastKind;
use field::FieldView;
use serde::{Deserialize, Serialize};
use song::Song;
use start::Start;
use std::path::PathBuf;
use std::sync::Arc;
use timeline::TimelineView;
use urlate_core::editor::{Clipboard, Document, Id, Kind, Shown, Spot};
use urlate_core::pattern::{Pattern, Timing};
use urlate_core::rules::to_precision;

const DRAFT_FILE: &str = "editor-draft.json";
const CLIPBOARD_FILE: &str = "editor-clipboard.json";
const DRAFT_DELAY_MS: f64 = 1500.0;
const TOAST_MS: f64 = 5000.0;
const FADE_MS: f64 = 300.0;

const YELLOW: Color = Color::rgb(0xEBD534);
const RED: Color = Color::rgb(0xED5B45);
const BULLET_INK: Color = Color::rgb(0x4297D4);
/// Share of the window that stays beside the open settings
const PANEL_SHARE: f32 = 0.8;

/// A chart that was not saved yet, kept in case the game ends.
#[derive(Debug, Serialize, Deserialize)]
struct Draft {
    pattern: Pattern,
    path: Option<PathBuf>,
}

/* ---- Screen --------------------------------------------------------------------- */

enum Phase {
    Start(Box<Start>),
    Editing(Box<Editor>),
    /// Handed over to a test play
    Gone,
}

/// Where the editor goes from here.
enum Leave {
    /// To the choice between a new chart and a saved one
    Main,
    Test(Box<Setup>),
}

pub struct EditorScreen {
    phase: Phase,
    since: f64,
}

impl EditorScreen {
    pub fn new(game: &mut Game) -> Self {
        Self { phase: Phase::Start(Box::new(Start::new(game))), since: game.now }
    }
}

impl Screen for EditorScreen {
    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>> {
        draw_backdrop(game);
        match &mut self.phase {
            Phase::Start(start) => match start.frame(game) {
                Some(start::Go::Game) => return Some(Box::new(HomeScreen::new(game, Entry::Menu))),
                Some(start::Go::Edit(editor)) => self.phase = Phase::Editing(editor),
                None => {}
            },
            Phase::Editing(editor) => match editor.frame(game) {
                Some(Leave::Main) => self.phase = Phase::Start(Box::new(Start::new(game))),
                Some(Leave::Test(setup)) => {
                    let phase = std::mem::replace(&mut self.phase, Phase::Gone);
                    let editor = Box::new(Self { phase, since: f64::MIN });
                    return Some(Box::new(PlayScreen::test(game, *setup, editor)));
                }
                None => {}
            },
            Phase::Gone => {}
        }
        let veil = 1.0 - EASE_IN_OUT.since(game.now, self.since, FADE_MS);
        if veil > 0.0 {
            game.canvas.rect(Rect::new(0.0, 0.0, game.w, game.h), BLACK.alpha(veil));
        }
        None
    }

    fn can_close(&mut self, game: &mut Game) -> bool {
        let Phase::Editing(editor) = &mut self.phase else { return true };
        if !editor.is_unsaved() {
            return true;
        }
        editor.save_draft(game);
        ask_to_leave(game, "editor close");
        false
    }

    fn report(&self) -> String {
        match &self.phase {
            Phase::Start(_) => "editor".to_owned(),
            Phase::Editing(editor) => editor.report(),
            Phase::Gone => String::new(),
        }
    }
}

fn draw_backdrop(game: &mut Game) {
    let full = Rect::new(0.0, 0.0, game.w, game.h);
    game.canvas.rect(full, Color::rgb(0xEEEEEE));
    let image = game.art.image("backgrounds/editor");
    let width = game.u.vw(130.0);
    let height = width / image.ratio().max(0.1);
    let mut y = 0.0;
    while y < game.h {
        game.canvas.image(&image, Rect::new(0.0, y, width, height));
        y += height;
    }
}

fn ask_to_leave(game: &mut Game, key: &str) {
    let text = |key: &str| game.lang.get(key).to_owned();
    let question = Question {
        title: text("editor_leave"),
        buttons: vec![text("goto_game"), text("cancel")],
        ..Default::default()
    };
    game.dialog.ask(game.now, key, question);
}

/* ---- Editor --------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Move,
    Select,
    Add,
}

/// Where the pointer is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    /// On the play field, in its coordinates
    Field(f64, f64),
    /// Beside the play field
    Outside,
    Timeline,
    Elsewhere,
}

/// What the held button does.
#[derive(Debug, Clone, PartialEq)]
enum Held {
    OnField { from: (f64, f64) },
    InTime,
    Marquee { area: Area, from: (f32, f32), to: (f32, f32), hits: Vec<Id> },
    Bar { bar: timeline::Bar, grab: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Area {
    Field,
    Timeline,
}

pub struct Editor {
    doc: Document,
    track: Track,
    path: Option<PathBuf>,
    song: Song,
    album: Picture,
    skin: Pending<Skin>,
    mode: Mode,
    zoom: f64,
    split: u32,
    /// Type of the notes that are added
    note_kind: i32,
    filter: Option<Kind>,
    has_grid: bool,
    has_magnet: bool,
    has_metronome: bool,
    has_circle: bool,
    is_auto: bool,
    is_panel_open: bool,
    pointed: Option<Spot>,
    held: Option<Held>,
    field: FieldView,
    timeline: TimelineView,
    picking: Option<Picking>,
    draft_at: Option<f64>,
    /// Revision of the chart the draft was last planned for
    drafted: u64,
    /// State of the chart that the title shows
    seen: Seen,
    /// Parts of the window that lie over the field and the timeline
    covered: Vec<Rect>,
}

#[derive(Debug, Default)]
struct Seen {
    revision: u64,
    is_unsaved: bool,
}

/// The chart as it is drawn in this frame, while edits may still be moving.
#[derive(Clone, Copy)]
struct Scene<'a> {
    pattern: &'a Pattern,
    timing: &'a Timing,
    shown: Option<&'a Shown>,
    doc: &'a Document,
}

impl<'a> Scene<'a> {
    fn new(doc: &'a Document, shown: Option<&'a Shown>) -> Self {
        match shown {
            Some(moving) => Self { pattern: &moving.pattern, timing: &moving.timing, shown, doc },
            None => Self { pattern: doc.pattern(), timing: doc.timing(), shown, doc },
        }
    }

    /// Place in the edited chart of an element that is drawn.
    fn index(&self, kind: Kind, index: usize) -> usize {
        self.shown.map_or(index, |shown| shown.indexes[kind as usize][index])
    }

    fn id(&self, kind: Kind, index: usize) -> Id {
        self.doc.ids(kind)[self.index(kind, index)]
    }

    fn side(&self, index: usize) -> Option<f64> {
        self.shown.and_then(|shown| shown.sides[index])
    }
}

/// Places of the parts of the editor.
#[derive(Debug, Clone, Copy)]
struct Layout {
    nav: Rect,
    menu: Rect,
    tools: Rect,
    /// Room for the play field
    work: Rect,
    field: Rect,
    timeline: Rect,
    panel: Option<Rect>,
    /// Right end of what the settings leave
    right: f32,
}

impl Layout {
    fn new(game: &Game, is_panel_open: bool) -> Self {
        let (vw, vh) = (game.u.vw(1.0), game.u.vh(1.0));
        let right = if is_panel_open { game.w * PANEL_SHARE } else { game.w };
        let (top, height) = (vh * 8.0, vh * 65.0);
        let work = Rect::new(vw * 5.0, top, right - vw * 10.0, height);
        Self {
            nav: Rect::new(0.0, 0.0, game.w, top),
            menu: Rect::new(0.0, top, vw * 5.0, height),
            tools: Rect::new(game.w - vw * 5.0, top, vw * 5.0, height),
            work,
            field: Rect::new(work.cx() - vw * 30.0, top, vw * 60.0, height),
            timeline: Rect::new(0.0, vh * 73.0, right, vh * 27.0),
            panel: is_panel_open.then(|| Rect::new(right, top, game.w - right, game.h - top)),
            right,
        }
    }
}

impl Editor {
    fn new(game: &mut Game, pattern: Pattern, track: Track, path: Option<PathBuf>) -> Self {
        let mut doc = Document::new(pattern);
        doc.set_clipboard(game.storage().load::<Clipboard>(CLIPBOARD_FILE));
        let skin = if game.settings.editor.deny_skin { "Default".to_owned() } else { game.settings.game.skin.clone() };
        Self {
            song: Song::new(load_song(game, &track.file_name, &game.settings.sound.res)),
            album: Picture::Album { file: track.file_name.clone(), resolution: game.settings.display.album_res },
            skin: load_skin(game, &skin),
            doc,
            track,
            path,
            mode: Mode::Move,
            zoom: 1.0,
            split: 2,
            note_kind: 0,
            filter: None,
            has_grid: true,
            has_magnet: true,
            has_metronome: false,
            has_circle: false,
            is_auto: false,
            is_panel_open: false,
            pointed: None,
            held: None,
            field: FieldView::new(game.now.to_bits()),
            timeline: TimelineView::default(),
            picking: None,
            draft_at: None,
            drafted: 0,
            seen: Seen::default(),
            covered: Vec::new(),
        }
    }

    fn is_unsaved(&mut self) -> bool {
        if self.seen.revision != self.doc.revision() {
            self.seen = Seen { revision: self.doc.revision(), is_unsaved: self.doc.is_unsaved() };
        }
        self.seen.is_unsaved
    }

    fn report(&self) -> String {
        let pattern = self.doc.pattern();
        format!(
            "{} with {} notes, {} bullets, {} triggers, {} selected, at {:.2} beats{}{}",
            if self.song.is_loaded() { "editing" } else { "opening" },
            pattern.notes.len(),
            pattern.bullets.len(),
            pattern.triggers.len(),
            self.doc.selected_count(),
            self.beats(),
            if self.song.is_playing() { ", playing" } else { "" },
            if self.seen.is_unsaved { ", unsaved" } else { "" },
        )
    }

    /// Beat at the red line of the timeline, where elements are added.
    fn beats(&self) -> f64 {
        to_precision(self.doc.timing().beat_at(self.song.at_ms()), 10)
    }

    fn skin(&self) -> Skin {
        match self.skin.get() {
            Some(Ok(skin)) => skin.clone(),
            _ => Skin::default(),
        }
    }

    fn is_shown(&self, kind: Kind) -> bool {
        self.filter.is_none_or(|filter| filter == kind)
    }

    /// From the song to what is heard and seen: (time of the song, time on the screen).
    fn offsets(&self, game: &Game) -> (f64, f64) {
        if game.settings.editor.deny_sync { (0.0, 0.0) } else { (game.device.sound_offset, game.device.display_offset) }
    }

    /// How far the field runs behind the song while it plays.
    fn lag_ms(&self, game: &Game) -> f64 {
        let (sound, display) = self.offsets(game);
        self.doc.pattern().information.offset + sound - display
    }

    /* ---- Frame ------------------------------------------------------------------ */

    fn frame(&mut self, game: &mut Game) -> Option<Leave> {
        self.skin.poll();
        self.song.update(game);
        if self.song.has_failed() {
            self.toast_once(game, "editor song", "editor_toast_open_failed", "editor_toast_song_not_loaded");
        }
        self.doc.tween.update(game.now);
        if let Some(leave) = self.take_answers(game) {
            return Some(leave);
        }

        let layout = Layout::new(game, self.is_panel_open);
        self.covered = chrome::covered(game, &layout);
        if let Some(rect) = layout.panel {
            self.draw_panel(game, rect);
        }
        self.doc.set_typing(layout.panel.and(game.ui.fields.key()));
        let mut leave = self.run_shortcuts(game, &layout);
        self.turn_wheel(game, &layout);

        let skin = self.skin();
        self.touch(game, &layout);
        self.draw_field(game, &layout, &skin);
        self.draw_bars(game, &layout);
        self.draw_timeline(game, &layout, &skin);
        leave = leave.or(self.draw_chrome(game, &layout, &skin));

        self.keep_draft(game);
        if leave.is_some() {
            self.song.pause(game);
        }
        leave
    }

    fn place(&self, game: &Game, layout: &Layout) -> Place {
        let Some((x, y)) = game.ui.pointer else { return Place::Elsewhere };
        let free = |rect: Rect| game.ui.is_over(rect) && !self.covered.iter().any(|rect| rect.contains(x, y));
        if free(layout.field) {
            let field = layout.field;
            let share = |at: f32, from: f32, length: f32| f64::from((at - from) / length * 200.0 - 100.0).round();
            Place::Field(share(x, field.x, field.w), share(y, field.y, field.h))
        } else if free(layout.work) {
            Place::Outside
        } else if free(layout.timeline) {
            Place::Timeline
        } else {
            Place::Elsewhere
        }
    }

    /* ---- Selection --------------------------------------------------------------- */

    /// Open or close the settings after the selection changed.
    fn follow_selection(&mut self) {
        self.is_panel_open = self.doc.primary().is_some();
    }

    fn add(&mut self, element: urlate_core::editor::Element) {
        self.doc.add(element);
        self.is_panel_open = true;
    }

    fn select_pointed(&mut self, game: &Game, pointed: Option<Spot>) {
        let (is_ctrl, is_shift) = (game.ui.is_ctrl_down, game.ui.is_shift_down);
        match pointed {
            None if is_ctrl || is_shift => return,
            None => self.doc.select(None),
            Some(spot) if is_ctrl => self.doc.toggle(spot),
            Some(spot) if is_shift => self.doc.select_range(spot),
            Some(spot) => self.doc.select(Some(spot)),
        }
        self.follow_selection();
    }

    /* ---- Pointer ------------------------------------------------------------------ */

    /// What the pointer does on the field and the timeline.
    fn touch(&mut self, game: &mut Game, layout: &Layout) {
        let place = self.place(game, layout);
        let pointed = self.find_pointed(game, layout, place);
        if pointed.is_some() && (place == Place::Timeline || game.settings.editor.deny_cursor) {
            game.pointer = crate::platform::window::Pointer::Hand;
        }
        self.pointed = pointed;
        if game.ui.is_pressed() {
            self.press(game, layout, place, pointed);
        }
        if let Some(held) = self.held.take() {
            self.hold(game, layout, place, held);
        }
    }

    fn press(&mut self, game: &mut Game, layout: &Layout, place: Place, pointed: Option<Spot>) {
        if matches!(place, Place::Elsewhere) {
            return;
        }
        if !self.song.is_loaded() {
            self.toast(game, ToastKind::Error, "editor_toast_wait", "editor_toast_song_not_loaded");
            return;
        }
        if place == Place::Timeline && self.press_timeline(game, layout) {
            return;
        }
        let area = match place {
            Place::Field(..) => Some(Area::Field),
            Place::Timeline if self.is_in_rows(game, layout) => Some(Area::Timeline),
            _ => None,
        };
        match (self.mode, pointed) {
            (Mode::Move, Some(spot)) => {
                self.doc.start_drag(spot);
                self.held = Some(match place {
                    Place::Field(x, y) => Held::OnField { from: (x, y) },
                    _ => Held::InTime,
                });
            }
            (Mode::Move, None) => {}
            (Mode::Select, _) => {
                self.select_pointed(game, pointed);
                if let (None, Some(area), Some(at)) = (pointed, area, game.ui.pointer) {
                    self.held = Some(Held::Marquee { area, from: at, to: at, hits: Vec::new() });
                }
            }
            (Mode::Add, _) => self.add_at(game, layout, place),
        }
    }

    fn hold(&mut self, game: &mut Game, layout: &Layout, place: Place, held: Held) {
        let is_held = game.ui.is_held();
        match held {
            Held::OnField { from } => {
                if let (Place::Field(x, y), true) = (place, is_held) {
                    let has_magnet = self.has_magnet;
                    self.doc.drag_on_field(x - from.0, y - from.1, |v| if has_magnet { v - v % 5.0 } else { v });
                }
            }
            Held::InTime => {
                if let (Some(beat), true) = (self.pointed_beat(game, layout), is_held) {
                    self.doc.drag_in_time(beat);
                }
            }
            Held::Marquee { area, from, to, .. } => {
                let bounds = if area == Area::Field { layout.field } else { layout.timeline };
                let to = game.ui.pointer.filter(|(x, y)| bounds.contains(*x, *y)).unwrap_or(to);
                let frame = Rect::new(from.0.min(to.0), from.1.min(to.1), (to.0 - from.0).abs(), (to.1 - from.1).abs());
                let hits = self.ids_within(game, layout, area, frame);
                if is_held {
                    self.held = Some(Held::Marquee { area, from, to, hits });
                } else {
                    self.doc.add_to_selection(hits);
                    self.follow_selection();
                }
                return;
            }
            Held::Bar { bar, grab } => self.drag_bar(game, layout, bar, grab),
        }
        if is_held {
            self.held = Some(held);
        } else {
            self.doc.end_drag();
        }
    }

    /// Whether the element stands out: chosen, or inside the frame being drawn.
    fn is_marked(&self, id: Id) -> bool {
        self.doc.is_selected(id) || matches!(&self.held, Some(Held::Marquee { hits, .. }) if hits.contains(&id))
    }

    /* ---- Messages ------------------------------------------------------------------ */

    fn toast(&self, game: &mut Game, kind: ToastKind, title: &str, message: &str) {
        let (title, message) = (game.lang.get(title), game.lang.get(message));
        game.toasts.show(game.now, kind, title, message, Some(TOAST_MS));
    }

    fn toast_once(&mut self, game: &mut Game, key: &'static str, title: &str, message: &str) {
        if self.field.tell_once(key) {
            self.toast(game, ToastKind::Error, title, message);
        }
    }
}

/// Everything in one color, for elements that are selected.
fn painted(skin: &Skin, color: Color) -> Skin {
    let mut skin = skin.clone();
    let fill = Fill::Solid(color);
    for note in &mut skin.notes {
        note.fill = fill.clone();
        note.indicator.fill = fill.clone();
        if let Some(Stroke { fill: outline, .. }) = &mut note.outline {
            *outline = fill.clone();
        }
    }
    skin.bullet.fill = fill.clone();
    if let Some(outline) = &mut skin.bullet.outline {
        outline.fill = fill;
    }
    skin
}

/// Files that were picked and answers to questions.
impl Editor {
    fn take_answers(&mut self, game: &mut Game) -> Option<Leave> {
        if let Some(picking) = &self.picking {
            match picking.take() {
                Picked::NotYet => {}
                Picked::Canceled => self.picking = None,
                Picked::File(path) => {
                    self.picking = None;
                    self.path = Some(path);
                    self.write(game);
                }
            }
        }
        if game.dialog.take("editor close").is_some_and(|answer| answer.button == Some(0)) {
            self.forget_draft(game);
            game.is_quitting = true;
        }
        if game.dialog.take("editor main").is_some_and(|answer| answer.button == Some(0)) {
            self.forget_draft(game);
            self.song.pause(game);
            return Some(Leave::Main);
        }
        None
    }

    /// A play of the chart as it is now.
    fn test(&mut self, game: &Game, is_auto: bool) -> Leave {
        if self.is_unsaved() {
            self.save_draft(game);
        }
        Leave::Test(Box::new(Setup {
            track: self.track.clone(),
            difficulty: None,
            rate: self.song.rate(),
            is_auto,
            hides_text: false,
            best_score: None,
            test: Some(Arc::new(self.doc.pattern().clone())),
        }))
    }

    fn keep_draft(&mut self, game: &Game) {
        let revision = self.doc.revision();
        if self.drafted != revision {
            self.drafted = revision;
            self.draft_at = if self.is_unsaved() { self.draft_at.or(Some(game.now + DRAFT_DELAY_MS)) } else { None };
        }
        if self.draft_at.is_some_and(|at| game.now >= at) {
            self.save_draft(game);
        }
    }

    fn save_draft(&mut self, game: &Game) {
        self.draft_at = None;
        let draft = Draft { pattern: self.doc.pattern().clone(), path: self.path.clone() };
        game.storage().save(DRAFT_FILE, &draft);
    }

    fn forget_draft(&mut self, game: &Game) {
        self.draft_at = None;
        game.storage().remove(DRAFT_FILE);
    }
}
