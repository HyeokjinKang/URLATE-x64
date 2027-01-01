//! Hit sounds shipped with the game.

use crate::audio::Clip;
use crate::settings::HIT_SOUNDS;
use std::sync::Arc;

macro_rules! sounds {
    ($folder:literal: $($name:literal),*) => {
        [$(include_bytes!(concat!("../assets/sounds/", $folder, "/", $name, ".wav")) as &[u8]),*]
    };
}

const HITS: [&[u8]; 6] = sounds!("hitsounds": "default", "tick", "metal", "hihat", "clap", "blip");
const METRONOME: &[u8] = include_bytes!("../assets/sounds/metronome.ogg");
const HOLD_TICKS: [&[u8]; 6] = sounds!("holdticks": "default", "tick", "metal", "hihat", "clap", "blip");

pub struct Sounds {
    hits: Vec<Arc<Clip>>,
    hold_ticks: Vec<Arc<Clip>>,
    pub metronome: Arc<Clip>,
}

fn decode(files: &[&[u8]]) -> Vec<Arc<Clip>> {
    let silence = || Clip { rate: 48_000, frames: Vec::new() };
    files.iter().map(|bytes| Arc::new(Clip::decode(bytes.to_vec()).unwrap_or_else(|_| silence()))).collect()
}

impl Sounds {
    pub fn new() -> Self {
        Self { hits: decode(&HITS), hold_ticks: decode(&HOLD_TICKS), metronome: decode(&[METRONOME]).remove(0) }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_decodes() {
        let sounds = Sounds::new();
        assert!(sounds.hits.iter().chain(&sounds.hold_ticks).all(|clip| clip.duration_ms() > 5.0));
    }
}
