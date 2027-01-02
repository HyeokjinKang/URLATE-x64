//! A play from its loading screen to its result.

pub mod loading;
mod pause;
mod result;
mod reveal;
mod timing;

use crate::app::{Game, Pending, Screen};
use crate::audio::{Clip, Group, Playback, VoiceId};
use crate::game::renderer::{Renderer, View};
use crate::gfx::{BLACK, Rect, WHITE};
use crate::keys;
use crate::net::api::{DIFFICULTY_NAMES, Record, Track};
use crate::net::client::Freshness;
use crate::net::http::NetError;
use crate::net::session::PlaySession;
use crate::platform::window::{Button, Capture, Input, Pointer, Stamped};
use crate::screens::home::{Entry, HomeScreen};
use crate::sounds::Cue;
use crate::ui::dialog::Question;
use crate::ui::ease::{EASE, EASE_IN_OUT};
use crate::ui::text;
use loading::{Chart, Credits, Loading};
use pause::{Choice, MAX_PAUSES};
use result::Outcome;
use serde_json::{Value, json};
use std::sync::Arc;
use urlate_core::autoplay::AutoPlay;
use urlate_core::motion::Point;
use urlate_core::pattern::Pattern;
use urlate_core::play::{Key, Moment, Options, Play};
use urlate_core::replay::ReplaySettings;

/// From the click to the moment the menu can be opened, and to the first sound
const MENU_DELAY_MS: f64 = 1000.0;
const SONG_DELAY_MS: f64 = 2000.0;
const RETRY_DARK_MS: f64 = 100.0;
const RETRY_CLEAR_MS: f64 = 1000.0;
/// One wheel turn counts once, however many messages it sends
const WHEEL_INTERVAL_MS: f64 = 50.0;
const LEAVE_FADE_MS: f32 = 300.0;
/// The result page waits this long for its sounds to fade
const RESULT_FADE_MS: f64 = 250.0;
const CLIENT: &str = concat!("windows-", env!("CARGO_PKG_VERSION"));
const RESULT_SOUND: &str = "/tracks/result.mp3";

#[derive(Debug, Clone)]
pub struct Setup {
    pub track: Track,
    /// None: tutorial
    pub difficulty: Option<usize>,
    pub rate: f64,
    pub is_auto: bool,
    pub hides_text: bool,
    /// Best score so far, to announce a new record
    pub best_score: Option<i64>,
    /// Chart of the editor to try out instead of a published one
    pub test: Option<Arc<Pattern>>,
}

impl Setup {
    pub fn tutorial() -> Self {
        let name = "Tutorial".to_owned();
        Self {
            track: Track {
                file_name: "tutorial".into(),
                name: name.clone(),
                original_name: name,
                ..Default::default()
            },
            difficulty: None,
            rate: 1.0,
            is_auto: false,
            hides_text: false,
            best_score: None,
            test: None,
        }
    }

    fn is_tutorial(&self) -> bool {
        self.difficulty.is_none() && self.test.is_none()
    }

    fn is_recorded(&self) -> bool {
        self.difficulty.is_some() && !self.is_auto
    }

    /// Name and level as shown next to each other.
    fn difficulty_text(&self) -> (&'static str, String) {
        match self.difficulty {
            Some(i) => (DIFFICULTY_NAMES[i.min(2)], self.track.difficulty[i.min(2)].to_string()),
            None if self.test.is_some() => ("Test", "Mode".into()),
            None => ("Tutorial", "Mode".into()),
        }
    }
}

pub struct PlayScreen {
    setup: Setup,
    since: f64,
    loading: Loading,
    credits: Credits,
    result_sound: Pending<Arc<Clip>>,
    result_voice: Option<VoiceId>,
    /// What was chosen on the result page, and when
    chosen: Option<(result::Choice, f64)>,
    run: Option<Run>,
    /// The screen that started a test play
    from: Option<Box<dyn Screen>>,
}

/// The play itself, from the click on the loading screen on.
struct Run {
    chart: Chart,
    song: Arc<Clip>,
    renderer: Renderer,
    play: Play,
    auto: Option<AutoPlay>,
    voice: Option<VoiceId>,
    /// The play as the game server follows it
    session: Option<PlaySession>,
    shown_ms: f64,
    is_paused: bool,
    is_menu_open: bool,
    resume_point: Point,
    wheel_ms: f64,
    retry_ms: Option<f64>,
    /// When the black over a retry begins to clear
    cleared_ms: Option<f64>,
    outcome: Option<Outcome>,
}

impl PlayScreen {
    pub fn new(game: &Game, setup: Setup) -> Self {
        let loading = Loading::start(game, &setup);
        let credits = loading.credits(game, &setup);
        let result_sound = game.client.run(|link| {
            let bytes = link.file(RESULT_SOUND, Freshness::Days(30))?;
            Clip::decode(bytes).map(Arc::new).map_err(|_| NetError::BadBody)
        });
        Self {
            setup,
            since: game.now,
            loading,
            credits,
            result_sound,
            result_voice: None,
            chosen: None,
            run: None,
            from: None,
        }
    }

    /// Try out a chart, and go back to the screen it came from.
    pub fn test(game: &Game, setup: Setup, from: Box<dyn Screen>) -> Self {
        Self { from: Some(from), ..Self::new(game, setup) }
    }

    fn leave(&mut self, game: &mut Game) -> Box<dyn Screen> {
        for voice in self.run.as_ref().and_then(|run| run.voice).into_iter().chain(self.result_voice) {
            game.audio.stop(voice, LEAVE_FADE_MS);
        }
        if let Some(from) = self.from.take() {
            return from;
        }
        let entry = if self.setup.difficulty.is_some() { Entry::Select } else { Entry::Menu };
        Box::new(HomeScreen::new(game, entry))
    }
}

impl Screen for PlayScreen {
    fn on_input(&mut self, game: &mut Game, stamped: &Stamped) {
        if let Some(run) = &mut self.run {
            run.on_input(game, &self.setup, stamped);
        }
    }

    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>> {
        let full = Rect::new(0.0, 0.0, game.w, game.h);
        self.loading.update(game);
        if self.run.is_none() {
            self.credits = self.loading.credits(game, &self.setup);
        }
        game.canvas.rect(full, BLACK);
        if let Some(album) = self.loading.album() {
            let shown = game.ui.fade(("play backdrop", self.since.to_bits()), true, 1000.0, EASE);
            game.canvas.save();
            game.canvas.scale_about(full.cx(), full.cy(), 1.05);
            game.canvas.image_cover(&album.backdrop, full, 0.0, crate::gfx::Color::gray(77).alpha(shown));
            game.canvas.restore();
        }

        let loading_opacity =
            self.run.as_ref().map_or(1.0, |run| 1.0 - EASE.since(game.now, run.shown_ms, MENU_DELAY_MS));
        if let Some(run) = &mut self.run {
            let had_outcome = run.outcome.is_some();
            let choice = run.frame(game, &self.setup, self.loading.album());
            if let Some(outcome) = &mut run.outcome {
                if !had_outcome
                    && !outcome.has_music
                    && let Some(Ok(sound)) = self.result_sound.poll()
                {
                    self.result_voice = Some(game.audio.play(sound, Playback::new(Group::Effect)));
                }
                let choice = outcome.draw(game, &self.setup, &self.credits, self.loading.album());
                match self.chosen {
                    None => {
                        if let Some(choice) = choice {
                            game.ui.play(Cue::Select);
                            self.chosen = Some((choice, game.now));
                            for voice in run.voice.into_iter().chain(self.result_voice) {
                                game.audio.set_gain(voice, 0.0, RESULT_FADE_MS as f32);
                            }
                        }
                    }
                    Some((_, at)) if game.now - at < RESULT_FADE_MS => {}
                    Some((result::Choice::Next, _)) => return Some(self.leave(game)),
                    Some((result::Choice::Retry, _)) => {
                        self.setup.best_score = self.setup.best_score.max(Some(outcome.score));
                        self.chosen = None;
                        if let Some(voice) = self.result_voice.take() {
                            game.audio.stop(voice, 5.0);
                        }
                        run.restart(game, &self.setup);
                    }
                }
            } else if choice == Some(Choice::Leave) && self.setup.is_tutorial() {
                ask_to_skip(game);
            } else if choice == Some(Choice::Leave) {
                return Some(self.leave(game));
            }
            if game.dialog.take("skip tutorial").is_some_and(|answer| answer.button == Some(0)) {
                game.finish_tutorial();
                return Some(self.leave(game));
            }
            run.draw_curtain(game);
        }
        if loading_opacity > 0.0 {
            game.canvas.save();
            game.canvas.fade(loading_opacity);
            self.loading.draw(game, &self.setup, &self.credits, self.since);
            game.canvas.restore();
        }

        if self.run.is_none() {
            if game.ui.is_key(keys::ESCAPE) {
                return Some(self.leave(game));
            }
            let is_ready = self.loading.is_ready();
            if is_ready
                && (game.ui.is_clicked(full) || game.ui.is_key(keys::ENTER))
                && let Some(loaded) = self.loading.take()
            {
                game.ui.play(Cue::Select);
                self.run = Some(Run::new(game, &self.setup, loaded));
            }
        }
        None
    }

    fn report(&self) -> String {
        match &self.run {
            None if self.loading.is_ready() => "ready".to_owned(),
            None => "loading".to_owned(),
            Some(Run { outcome: Some(outcome), .. }) => format!("score {} rank {}", outcome.score, outcome.rank.name()),
            Some(run) if run.is_paused => "paused".to_owned(),
            Some(run) => format!("playing with {} misses", run.play.counts.miss),
        }
    }
}

impl Run {
    fn new(game: &Game, setup: &Setup, loaded: loading::Loaded) -> Self {
        let play = new_play(game, setup, &loaded.chart);
        Self {
            renderer: Renderer::new(loaded.skin.with_judges(game.settings.game.judge_skin)),
            chart: loaded.chart,
            song: loaded.song,
            play,
            auto: setup.is_auto.then(AutoPlay::default),
            voice: None,
            session: None,
            shown_ms: game.now,
            is_paused: false,
            is_menu_open: false,
            resume_point: Point::default(),
            wheel_ms: 0.0,
            retry_ms: None,
            cleared_ms: None,
            outcome: None,
        }
    }

    /// Forget the play and start over with the same chart.
    fn reset(&mut self, game: &Game, setup: &Setup) {
        if let Some(voice) = self.voice.take() {
            game.audio.stop(voice, 5.0);
        }
        self.play = new_play(game, setup, &self.chart);
        self.session = None;
        self.auto = setup.is_auto.then(AutoPlay::default);
        self.renderer.reset();
        self.is_paused = false;
        self.is_menu_open = false;
        self.outcome = None;
    }

    /// Play again from the result page.
    fn restart(&mut self, game: &Game, setup: &Setup) {
        self.reset(game, setup);
        self.shown_ms = game.now;
    }

    /* ---- Song ------------------------------------------------------------------ */

    fn moment(&self, game: &Game, wall_ms: f64) -> Moment {
        let song_ms =
            self.voice.map_or(0.0, |voice| game.audio.position(voice, wall_ms).unwrap_or(self.song.duration_ms()));
        Moment { wall_ms, song_ms }
    }

    fn is_playing(&self, game: &Game) -> bool {
        !self.is_paused && self.voice.is_some_and(|voice| game.audio.is_alive(voice))
    }

    fn play_song(&mut self, game: &mut Game, setup: &Setup) {
        self.play.start(game.now);
        match self.voice {
            Some(voice) => game.audio.resume(voice),
            None => {
                let playback = Playback { rate: setup.rate, ..Playback::new(Group::Song) };
                self.voice = Some(game.audio.play(&self.song, playback));
                if let Some(difficulty) = setup.difficulty.filter(|_| setup.is_recorded()) {
                    self.session = game.start_session(&setup.track.file_name, difficulty, setup.rate);
                }
            }
        }
    }

    fn sound(&mut self, game: &mut Game) -> bool {
        let cues = self.play.take_cues();
        let name = game.settings.sound.hit_sound.as_str();
        let (hit, tick) = (game.sounds.hit(name).clone(), game.sounds.hold_tick(name).clone());
        for _ in 0..cues.hits {
            game.audio.strike(&hit, Group::Hit, 1.0);
        }
        for _ in 0..cues.hold_ticks {
            game.audio.strike(&tick, Group::Hit, 1.0);
        }
        if cues.flash {
            self.renderer.flash(game.now);
        }
        cues.finished
    }

    /* ---- Pause ----------------------------------------------------------------- */

    fn is_menu_allowed(&self, now: f64) -> bool {
        self.outcome.is_none() && self.retry_ms.is_none() && now >= self.shown_ms + MENU_DELAY_MS
    }

    fn is_resume_blocked(&self, setup: &Setup) -> bool {
        setup.is_recorded() && self.play.pause_count > MAX_PAUSES
    }

    fn open_menu(&mut self, game: &mut Game, now: Moment) {
        game.ui.focus.clear();
        if !self.is_paused {
            self.resume_point = self.play.cursor;
        }
        if self.is_playing(game) {
            self.play.pause(now);
            if let Some(session) = &mut self.session {
                session.pause();
            }
        }
        if let Some(voice) = self.voice {
            game.audio.pause(voice);
        }
        self.is_paused = true;
        self.is_menu_open = true;
    }

    fn close_menu(&mut self, game: &mut Game, setup: &Setup) {
        if !self.is_resume_blocked(setup) {
            game.save_soon();
            game.ui.play(Cue::Select);
            self.is_menu_open = false;
        }
    }

    fn unpause(&mut self, game: &mut Game, setup: &Setup) {
        if self.is_resume_blocked(setup) {
            return;
        }
        let now = self.moment(game, game.now);
        self.play.resume(now);
        if let Some(session) = &mut self.session {
            session.resume();
        }
        self.is_paused = false;
        self.play_song(game, setup);
    }

    fn is_on_resume_point(&self, game: &Game) -> bool {
        let dx = (self.play.cursor.x - self.resume_point.x) as f32 * game.w / 200.0;
        let dy = (self.play.cursor.y - self.resume_point.y) as f32 * game.h / 200.0;
        dx.hypot(dy) <= game.w / 70.0 * game.settings.game.size as f32
    }

    /* ---- Input ----------------------------------------------------------------- */

    fn on_input(&mut self, game: &mut Game, setup: &Setup, stamped: &Stamped) {
        if let Some(outcome) = &mut self.outcome {
            if matches!(
                stamped.input,
                Input::Key { is_down: true, is_repeat: false, .. } | Input::Button { is_down: true, .. }
            ) {
                outcome.finish(stamped.at_ms);
            }
            return;
        }
        let now = self.moment(game, stamped.at_ms);
        let playing = self.is_playing(game);
        match stamped.input {
            Input::Focus(false) => {
                self.play.release_all(now, playing);
                if self.is_menu_allowed(game.now) && !self.is_menu_open {
                    self.open_menu(game, now);
                }
            }
            Input::Key { vk: keys::ESCAPE, is_down: true, is_repeat: false } if self.is_menu_allowed(game.now) => {
                if self.is_menu_open {
                    self.close_menu(game, setup);
                } else {
                    game.ui.play(Cue::Select);
                    self.open_menu(game, now);
                }
            }
            Input::Key { vk: keys::ESCAPE, .. } => {}
            Input::Key { vk, is_down: true, is_repeat: false } => {
                let is_used = match game.settings.input.keys {
                    1 => keys::is_letter(vk),
                    2 => vk == keys::Z || vk == keys::X,
                    _ => true,
                };
                if is_used {
                    let label = keys::label(vk, game.ui.is_shift_down);
                    self.press(game, setup, Key::Keyboard(u32::from(vk)), &label, now);
                }
            }
            Input::Key { vk, is_down: false, .. } => self.play.release(Key::Keyboard(u32::from(vk)), now, playing),
            Input::RawButton { button, is_down } => {
                let number = match button {
                    Button::Left => 0,
                    Button::Middle => 1,
                    Button::Right => 2,
                    Button::Back => 3,
                    Button::Forward => 4,
                };
                if is_down {
                    self.press(game, setup, Key::Mouse(number), &format!("{number}mouse"), now);
                } else {
                    self.play.release(Key::Mouse(number), now, playing);
                }
            }
            Input::Move { x, y } if self.auto.is_none() || !playing => {
                let sens = game.device.sens;
                let to = Point::new(
                    (self.play.cursor.x + x / f64::from(game.w) * 200.0 * sens).clamp(-100.0, 100.0),
                    (self.play.cursor.y + y / f64::from(game.h) * 200.0 * sens).clamp(-100.0, 100.0),
                );
                self.play.move_cursor(to, stamped.at_ms);
            }
            Input::Wheel { notches } if notches != 0.0 => {
                if stamped.at_ms - self.wheel_ms < WHEEL_INTERVAL_MS {
                    return;
                }
                self.wheel_ms = stamped.at_ms;
                let is_up = (notches > 0.0) != (game.settings.input.wheel_reverse != 0);
                if game.ui.is_shift_down {
                    game.step_volume(is_up);
                } else {
                    let (key, label) = if is_up { (Key::WheelUp, "↑") } else { (Key::WheelDown, "↓") };
                    self.press(game, setup, key, label, now);
                }
            }
            _ => {}
        }
        self.sound(game);
    }

    fn press(&mut self, game: &mut Game, setup: &Setup, key: Key, label: &str, now: Moment) {
        if self.is_menu_open || !self.is_menu_allowed(game.now) {
            return;
        }
        if self.is_paused {
            if !matches!(key, Key::WheelUp | Key::WheelDown) && self.is_on_resume_point(game) {
                self.unpause(game, setup);
            }
            return;
        }
        if self.auto.is_some() || (matches!(key, Key::Mouse(_)) && !game.settings.input.mouse) {
            return;
        }
        let playing = self.is_playing(game);
        self.play.press(key, label, now, playing);
    }

    /* ---- Frame ----------------------------------------------------------------- */

    fn frame(&mut self, game: &mut Game, setup: &Setup, album: Option<&loading::Album>) -> Option<Choice> {
        if self.retry_ms.is_some_and(|at| game.now - at >= RETRY_DARK_MS) {
            self.retry_ms = None;
            self.cleared_ms = Some(game.now);
            self.reset(game, setup);
            self.shown_ms = game.now - SONG_DELAY_MS;
        }
        if self.voice.is_none()
            && !self.is_paused
            && self.outcome.is_none()
            && self.retry_ms.is_none()
            && game.now >= self.shown_ms + SONG_DELAY_MS
        {
            self.play_song(game, setup);
        }

        let size = (game.w, game.h);
        self.play.set_screen(f64::from(size.0), f64::from(size.1));
        self.renderer.prepare(&mut game.fonts, size.0, size.1);
        let now = self.moment(game, game.now);
        let playing = self.is_playing(game);
        let field = self.outcome.as_ref().map_or(1.0, |outcome| outcome.field_opacity(game.now));
        if field > 0.0 {
            if playing && let Some(auto) = &mut self.auto {
                auto.step(&mut self.play, now);
            }
            self.play.frame(now, playing);
            let is_finished = self.sound(game);
            let has_ended = self.voice.is_some_and(|voice| !game.audio.is_alive(voice));
            if self.outcome.is_none() && (is_finished || has_ended) {
                self.finish(game, setup, playing);
            }
        }
        if game.dialog.is_open() && !self.is_menu_open && self.is_menu_allowed(game.now) {
            self.play.release_all(now, playing);
            self.open_menu(game, now);
        }
        if self.outcome.is_none() {
            let raw = if game.device.raw_input { Capture::Raw } else { Capture::Accelerated };
            game.capture = if self.is_menu_open { Capture::None } else { raw };
            game.pointer = if self.is_menu_open { Pointer::Arrow } else { Pointer::Hidden };
        }

        let shown = EASE.since(game.now, self.shown_ms, MENU_DELAY_MS) * field;
        if shown > 0.0 {
            let beats = self.play.screen_beats(now.song_ms);
            let song_ms = now.song_ms + self.play.options.display_offset;
            let view = View {
                now: game.now,
                beats,
                progress: match self.play.end_beat() {
                    Some(end) => (beats / end).min(1.0),
                    None => song_ms / self.song.duration_ms().max(1.0),
                },
                difficulty: setup.difficulty,
                album: album.map(|album| &album.picture),
                fps: game.settings.game.counter.then_some(game.fps),
                resume_point: (self.is_paused && !self.is_menu_open && self.outcome.is_none())
                    .then_some(self.resume_point),
                hidden_judges: &game.settings.game.apply_judge,
                hides_text: setup.hides_text,
                cursor_scale: game.settings.game.size,
            };
            game.canvas.save();
            game.canvas.fade(shown);
            self.renderer.draw(&mut game.canvas, &mut game.fonts, &mut game.art, size, &self.play, &view);
            game.canvas.restore();
        }

        let is_prompted = self.is_paused && !self.is_menu_open;
        let prompt = game.ui.fade("resume prompt", is_prompted, if is_prompted { 0.0 } else { 300.0 }, EASE);
        if prompt > 0.0 && !self.is_menu_open {
            draw_prompt(game, prompt);
        }
        if !self.is_menu_open || self.retry_ms.is_some() {
            return None;
        }
        let pauses = setup.is_recorded().then_some(self.play.pause_count);
        let choice = pause::draw(game, pauses);
        match choice {
            Some(Choice::Resume) => self.close_menu(game, setup),
            Some(Choice::Retry) => {
                game.ui.play(Cue::Select);
                self.retry_ms = Some(game.now);
            }
            Some(Choice::Leave) => game.ui.play(Cue::Back),
            None => {}
        }
        choice
    }

    fn finish(&mut self, game: &mut Game, setup: &Setup, has_music: bool) {
        let beats = has_music.then(|| self.play.beats(self.moment(game, game.now).song_ms));
        let outcome = Outcome::new(&self.play, game.now, beats, self.song.duration_ms());
        match setup.difficulty {
            Some(difficulty) if !setup.is_auto => {
                let record = Record {
                    rank: outcome.rank.name().to_owned(),
                    record: outcome.score as f64,
                    medal: f64::from(outcome.counts.medal()),
                    maxcombo: f64::from(outcome.max_combo),
                };
                game.library.add_record(&setup.track.file_name, difficulty, &record);
                if game.account.is_guest() {
                    game.library.save_local_records(game.storage());
                } else {
                    let record = self.record(game, setup, difficulty, &outcome);
                    game.submit(self.session.take(), record);
                }
            }
            Some(_) => {}
            None if setup.is_tutorial() => game.finish_tutorial(),
            None => {}
        }
        game.ui.focus.clear();
        self.outcome = Some(outcome);
    }

    /// The play as the server expects it.
    fn record(&self, game: &Game, setup: &Setup, difficulty: usize, outcome: &Outcome) -> Value {
        let settings = ReplaySettings {
            sound_offset: self.play.options.sound_offset,
            display_offset: self.play.options.display_offset,
            sens: game.device.sens,
            input_keys: game.settings.input.keys,
            mouse: game.settings.input.mouse,
            raw_input: game.device.raw_input,
            canvas_width: f64::from(game.w),
            canvas_height: f64::from(game.h),
            pixel_ratio: 1.0,
            canvas_res: 100.0,
            song_ms: self.song.duration_ms(),
            pattern_hash: self.chart.hash.clone(),
        };
        let counts = &outcome.counts;
        json!({
            "difficultySelection": difficulty + 1,
            "fileName": setup.track.file_name,
            "rank": outcome.rank.name(),
            "score": outcome.score,
            "maxCombo": outcome.max_combo,
            "rate": setup.rate,
            "perfect": counts.perfect,
            "great": counts.great,
            "good": counts.good,
            "bad": counts.bad,
            "miss": counts.miss,
            "bullet": counts.bullet,
            "accuracy": outcome.accuracy,
            "record": self.play.replay.to_json(CLIENT, &settings),
        })
    }

    /// Black between the end of a play and its retry.
    fn draw_curtain(&self, game: &mut Game) {
        let dark = match (self.retry_ms, self.cleared_ms) {
            (Some(at), _) => EASE.since(game.now, at, RETRY_DARK_MS),
            (None, Some(at)) => 1.0 - EASE.since(game.now, at, RETRY_CLEAR_MS),
            (None, None) => 0.0,
        };
        if dark > 0.0 {
            game.canvas.rect(Rect::new(0.0, 0.0, game.w, game.h), BLACK.alpha(dark));
        }
    }
}

fn new_play(game: &Game, setup: &Setup, chart: &Chart) -> Play {
    let options = Options {
        rate: setup.rate,
        sound_offset: game.device.sound_offset,
        display_offset: game.device.display_offset,
        combo_alert_every: if game.settings.game.combo_alert { game.settings.game.combo_count } else { 0 },
        best_score: setup.best_score.filter(|_| setup.is_recorded()),
        auto: setup.is_auto,
    };
    let mut play = Play::new(&chart.pattern, options, game.now.to_bits());
    play.set_screen(f64::from(game.w), f64::from(game.h));
    play
}

fn ask_to_skip(game: &mut Game) {
    let text = |key: &str| game.lang.get(key).to_owned();
    let question = Question {
        title: text("tutorial_skip_confirm"),
        buttons: vec![text("tutorial_skip"), text("cancel")],
        ..Default::default()
    };
    game.dialog.ask(game.now, "skip tutorial", question);
}

fn draw_prompt(game: &mut Game, opacity: f32) {
    let phase = (game.now / 1000.0) % 2.0;
    let swing = EASE_IN_OUT.at(if phase > 1.0 { 2.0 - phase } else { phase } as f32);
    let size = game.u.vh(3.0);
    let label = game.lang.get("resume_prompt").to_owned();
    let style = text(600, size, BLACK).center();
    let width = game.fonts.measure(&label, &style) + size;
    let y = game.h / 2.0 + game.u.vh(4.0) * (swing - 0.5);
    let rect = Rect::centered(game.w / 2.0, y, width, size * 2.2);
    game.canvas.save();
    game.canvas.fade(opacity);
    game.canvas.frost(rect, 5.0 * game.u.px(1.0), 5.0 * game.u.px(1.0), WHITE.alpha(0.8));
    game.fonts.draw(&mut game.canvas, &label, rect.cx(), rect.cy(), &style);
    game.canvas.restore();
}
