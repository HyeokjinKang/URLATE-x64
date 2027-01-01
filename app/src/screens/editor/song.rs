//! The song of the chart: it can be started anywhere and at any speed.

use crate::app::{Game, Pending};
use crate::audio::{Clip, Group, Playback, VoiceId};
use std::sync::Arc;

/// Short enough not to be heard, long enough not to click
const FADE_MS: f32 = 5.0;

pub struct Song {
    clip: Pending<Arc<Clip>>,
    voice: Option<VoiceId>,
    /// Place in the song while it stands still
    at_ms: f64,
    rate: f64,
}

impl Song {
    pub fn new(clip: Pending<Arc<Clip>>) -> Self {
        Self { clip, voice: None, at_ms: 0.0, rate: 1.0 }
    }

    /// Call it once per frame. Returns whether the song just ended.
    pub fn update(&mut self, game: &Game) -> bool {
        self.clip.poll();
        let Some(voice) = self.voice else { return false };
        match game.audio.position(voice, game.now) {
            Some(at) if game.audio.is_alive(voice) => {
                self.at_ms = at.clamp(0.0, self.duration_ms());
                false
            }
            _ => {
                self.voice = None;
                self.at_ms = 0.0;
                true
            }
        }
    }

    pub fn is_loaded(&self) -> bool {
        matches!(self.clip.get(), Some(Ok(_)))
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.clip.get(), Some(Err(_)))
    }

    pub fn duration_ms(&self) -> f64 {
        self.clip.get().and_then(|clip| clip.as_ref().ok()).map_or(0.0, |clip| clip.duration_ms())
    }

    pub fn is_playing(&self) -> bool {
        self.voice.is_some()
    }

    pub fn at_ms(&self) -> f64 {
        self.at_ms
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn set_rate(&mut self, game: &Game, rate: f64) {
        self.rate = rate;
        if let Some(voice) = self.voice {
            game.audio.set_rate(voice, rate);
        }
    }

    pub fn play(&mut self, game: &mut Game) {
        let Some(Ok(clip)) = self.clip.get() else { return };
        if self.voice.is_none() && self.at_ms < clip.duration_ms() {
            let playback = Playback { from_ms: self.at_ms, rate: self.rate, ..Playback::new(Group::Song) };
            self.voice = Some(game.audio.play(clip, playback));
        }
    }

    pub fn pause(&mut self, game: &Game) {
        if let Some(voice) = self.voice.take() {
            game.audio.stop(voice, FADE_MS);
        }
    }

    pub fn seek(&mut self, game: &mut Game, ms: f64) {
        let was_playing = self.is_playing();
        self.pause(game);
        self.at_ms = ms.clamp(0.0, self.duration_ms());
        if was_playing {
            self.play(game);
        }
    }

    pub fn stop(&mut self, game: &Game) {
        self.pause(game);
        self.at_ms = 0.0;
    }
}
