//! Songs behind the menus: the theme or a preview, and what the profile and sync pages play over it.

use crate::app::Pending;
use crate::audio::{Audio, Clip, Group, Playback, VoiceId};
use crate::net::client::{Client, Freshness};
use crate::net::http::NetError;
use std::sync::Arc;

/// Pause between selecting a song and hearing it
const SETTLE_MS: f64 = 200.0;
const THEME_FADE_MS: f32 = 500.0;
const PROFILE_FADE_MS: f32 = 300.0;
const SYNC_FADE_MS: f32 = 500.0;
/// The menu songs run at 174 BPM and the profile song at 110
const SLOW: f64 = 110.0 / 174.0;
const FAST: f64 = 174.0 / 110.0;
const PROFILE_LEAD_MS: f64 = 1400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Profile,
    Sync,
}

struct Glide {
    from: f64,
    to: f64,
    start: f64,
}

struct Tune {
    path: String,
    clip: Option<Pending<Arc<Clip>>>,
    voice: Option<VoiceId>,
    /// Not heard before this time
    due_ms: f64,
    gain: f32,
    fade_ms: f32,
    rate: f64,
    from_ms: f64,
    glide: Option<Glide>,
}

impl Tune {
    fn new(path: String, due_ms: f64) -> Self {
        Self { path, clip: None, voice: None, due_ms, gain: 1.0, fade_ms: 0.0, rate: 1.0, from_ms: 0.0, glide: None }
    }

    fn load(&mut self, client: &Client) {
        let path = self.path.clone();
        self.clip.get_or_insert_with(|| {
            client.run(move |link| {
                let bytes = link.file(&path, Freshness::Days(30))?;
                Clip::decode(bytes).map(Arc::new).map_err(|_| NetError::BadBody)
            })
        });
    }

    fn update(&mut self, audio: &mut Audio, client: &Client, now: f64) {
        if now >= self.due_ms {
            self.load(client);
            if self.voice.is_none()
                && let Some(Ok(clip)) = self.clip.as_mut().and_then(Pending::poll)
            {
                let playback = Playback {
                    gain: self.gain,
                    is_looped: true,
                    rate: self.rate,
                    from_ms: self.from_ms % clip.duration_ms().max(1.0),
                    fade_in_ms: self.fade_ms,
                    ..Playback::new(Group::Song)
                };
                self.voice = Some(audio.play(clip, playback));
            }
        }
        if let Some(glide) = &self.glide {
            let share = ((now - glide.start) / f64::from(PROFILE_FADE_MS)).clamp(0.0, 1.0);
            self.rate = glide.from + (glide.to - glide.from) * share;
            if let Some(voice) = self.voice {
                audio.set_rate(voice, self.rate);
            }
            if share >= 1.0 {
                self.glide = None;
            }
        }
    }

    fn set_gain(&mut self, audio: &Audio, gain: f32, fade_ms: f32) {
        self.gain = gain;
        self.fade_ms = fade_ms;
        if let Some(voice) = self.voice {
            audio.set_gain(voice, gain, fade_ms);
        }
    }

    fn glide(&mut self, now: f64, from: f64, to: f64) {
        self.glide = Some(Glide { from, to, start: now });
    }

    fn stop(self, audio: &Audio, fade_ms: f32) {
        if let Some(voice) = self.voice {
            audio.stop(voice, fade_ms);
        }
    }

    fn position(&self, audio: &Audio, now: f64) -> Option<f64> {
        audio.position(self.voice?, now)
    }
}

#[derive(Default)]
pub struct Music {
    main: Option<Tune>,
    is_theme: bool,
    side: Option<(Side, Tune)>,
    selected_ms: f64,
}

impl Music {
    pub fn update(&mut self, audio: &mut Audio, client: &Client, now: f64) {
        if let Some(main) = &mut self.main {
            main.update(audio, client, now);
        }
        if let Some((_, side)) = &mut self.side {
            side.update(audio, client, now);
        }
    }

    /// Load the theme without playing it yet.
    pub fn prepare_theme(&mut self, client: &Client, resolution: &str) {
        if self.main.is_none() {
            let mut theme = Tune::new(format!("/tracks/{resolution}/urlate.ogg"), f64::INFINITY);
            theme.load(client);
            self.main = Some(theme);
            self.is_theme = true;
        }
    }

    pub fn is_theme_settled(&mut self) -> bool {
        let clip = self.main.as_mut().and_then(|main| main.clip.as_mut());
        clip.is_none_or(|clip| {
            clip.poll();
            !clip.is_running()
        })
    }

    pub fn play_theme(&mut self, now: f64) {
        if let Some(main) = &mut self.main
            && self.is_theme
        {
            main.due_ms = main.due_ms.min(now);
        }
    }

    /// Whether a preview is on, rather than the theme.
    pub fn has_preview(&self) -> bool {
        self.main.is_some() && !self.is_theme
    }

    pub fn play_preview(&mut self, audio: &Audio, client: &Client, now: f64, file_name: &str) {
        let is_settled = now - self.selected_ms > SETTLE_MS;
        self.selected_ms = now;
        if let Some(main) = self.main.take() {
            main.stop(audio, if self.is_theme { THEME_FADE_MS } else { 0.0 });
        }
        let mut preview = Tune::new(format!("/tracks/preview/{file_name}.ogg"), now + SETTLE_MS);
        if is_settled {
            preview.load(client);
        }
        self.main = Some(preview);
        self.is_theme = false;
    }

    /// Fade everything out for good.
    pub fn stop(&mut self, audio: &Audio, fade_ms: f32) {
        for tune in self.main.take().into_iter().chain(self.side.take().map(|(_, tune)| tune)) {
            tune.stop(audio, fade_ms);
        }
    }

    /// Lay the song of a page over the current one.
    pub fn open_side(&mut self, audio: &Audio, now: f64, side: Side) {
        self.close_side(audio, now);
        let mut tune = match side {
            Side::Profile => Tune::new("/tracks/128kbps/store.ogg".into(), now),
            Side::Sync => Tune::new("/tracks/offset.ogg".into(), now),
        };
        let fade_ms = if side == Side::Profile { PROFILE_FADE_MS } else { SYNC_FADE_MS };
        tune.fade_ms = fade_ms;
        if let Some(main) = &mut self.main {
            main.set_gain(audio, 0.0, fade_ms);
            if side == Side::Profile {
                main.glide(now, 1.0, SLOW);
                tune.glide(now, FAST, 1.0);
                tune.rate = FAST;
                if self.is_theme {
                    let at = main.position(audio, now).unwrap_or(0.0);
                    tune.from_ms = (at - PROFILE_LEAD_MS).max(0.0) * FAST;
                }
            }
        }
        self.side = Some((side, tune));
    }

    pub fn close_side(&mut self, audio: &Audio, now: f64) {
        let Some((side, tune)) = self.side.take() else { return };
        let fade_ms = if side == Side::Profile { PROFILE_FADE_MS } else { SYNC_FADE_MS };
        tune.stop(audio, fade_ms);
        if let Some(main) = &mut self.main {
            main.set_gain(audio, 1.0, fade_ms);
            if side == Side::Profile {
                main.glide(now, SLOW, 1.0);
            }
        }
    }

    pub fn set_side_rate(&mut self, audio: &Audio, rate: f64) {
        if let Some((_, tune)) = &mut self.side {
            tune.rate = rate;
            if let Some(voice) = tune.voice {
                audio.set_rate(voice, rate);
            }
        }
    }

    pub fn side_position(&self, audio: &Audio, now: f64) -> Option<f64> {
        self.side.as_ref()?.1.position(audio, now)
    }

    /// Samples of the menu song being heard.
    pub fn heard(&self, audio: &Audio, now: f64, out: &mut [f32]) -> Option<u32> {
        let main = self.main.as_ref()?;
        let voice = main.voice?;
        let rate = match main.clip.as_ref()?.get()? {
            Ok(clip) => clip.rate,
            Err(_) => return None,
        };
        audio.heard(voice, now, out).then_some(rate)
    }
}
