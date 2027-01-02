//! Sounds shipped with the game.

use crate::audio::{Audio, Clip, Group, Playback};
use crate::settings::HIT_SOUNDS;
use std::sync::Arc;

macro_rules! sounds {
    ($folder:literal: $($name:literal),*) => {
        [$(include_bytes!(concat!("../assets/sounds/", $folder, "/", $name, ".ogg")) as &[u8]),*]
    };
}

const HITS: [&[u8]; 6] = sounds!("hitsounds": "default", "tick", "metal", "hihat", "clap", "blip");
const METRONOME: &[u8] = include_bytes!("../assets/sounds/metronome.ogg");
const HOLD_TICKS: [&[u8]; 6] = sounds!("holdticks": "default", "tick", "metal", "hihat", "clap", "blip");
/// In the order of `Cue`
const CUES: [&[u8]; 9] = sounds!("ui": "hover", "move", "select", "back", "on", "off", "start", "deny", "rank");

/// The same sound is not repeated sooner.
const REPEAT_GAP_MS: f64 = 40.0;
/// How far the speed of a sound that is heard often strays
const VARIATION: f64 = 0.025;

/// Sound of the menus
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Hover,
    Move,
    Select,
    Back,
    On,
    Off,
    Start,
    Deny,
    Rank,
}

impl Cue {
    pub fn switch(is_on: bool) -> Self {
        if is_on { Self::On } else { Self::Off }
    }
}

pub struct Sounds {
    hits: Vec<Arc<Clip>>,
    hold_ticks: Vec<Arc<Clip>>,
    cues: Vec<Arc<Clip>>,
    /// When each cue was last heard
    heard_ms: [f64; CUES.len()],
    pub metronome: Arc<Clip>,
}

fn decode(files: &[&[u8]]) -> Vec<Arc<Clip>> {
    let silence = || Clip { rate: 48_000, frames: Vec::new() };
    files.iter().map(|bytes| Arc::new(Clip::decode(bytes.to_vec()).unwrap_or_else(|_| silence()))).collect()
}

impl Sounds {
    pub fn new() -> Self {
        Self {
            hits: decode(&HITS),
            hold_ticks: decode(&HOLD_TICKS),
            cues: decode(&CUES),
            heard_ms: [f64::MIN; CUES.len()],
            metronome: decode(&[METRONOME]).remove(0),
        }
    }

    fn index(name: &str) -> usize {
        HIT_SOUNDS.iter().position(|sound| *sound == name).unwrap_or(0)
    }

    pub fn hit(&self, name: &str) -> &Arc<Clip> {
        &self.hits[Self::index(name)]
    }

    pub fn hold_tick(&self, name: &str) -> &Arc<Clip> {
        &self.hold_ticks[Self::index(name)]
    }

    pub fn play(&mut self, audio: &mut Audio, cue: Cue, now: f64) {
        let index = cue as usize;
        if now - self.heard_ms[index] < REPEAT_GAP_MS {
            return;
        }
        self.heard_ms[index] = now;
        // The low digits of the time are as good as random here.
        let stray = if matches!(cue, Cue::Hover | Cue::Move) { (now * 977.0).fract() * 2.0 - 1.0 } else { 0.0 };
        audio.play(&self.cues[index], Playback { rate: 1.0 + stray * VARIATION, ..Playback::new(Group::Effect) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_decodes() {
        let sounds = Sounds::new();
        let mut clips = sounds.hits.iter().chain(&sounds.hold_ticks).chain(&sounds.cues).chain([&sounds.metronome]);
        assert!(clips.all(|clip| clip.duration_ms() > 5.0));
    }
}
