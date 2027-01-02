//! Timeline of the result page, counted in 16th notes.

use crate::ui::ease::Ease;

/// From here on the buttons work and the rest can be skipped.
pub const SHOW: f64 = 7.0;
/// The rank hits.
pub const RANK: f64 = 16.0;
/// The first cut goes through it. Each of the others comes a step later.
pub const CUT: f64 = 18.0;

/// Of the sound that plays when the song is over
const SOUND_LEAD_MS: f64 = 25.0;
const SOUND_STEP_MS: f64 = 125.0;

#[derive(Debug, Clone, Copy)]
pub struct Reveal {
    start_ms: f64,
    step_ms: f64,
    is_finished: bool,
}

impl Reveal {
    /// `song` has the beat and the beats per minute of a song that goes on.
    pub fn new(now: f64, song: Option<(f64, f64)>) -> Self {
        let sound = Self { start_ms: now + SOUND_LEAD_MS, step_ms: SOUND_STEP_MS, is_finished: false };
        let Some((beats, bpm)) = song else { return sound };
        let beat_ms = 60_000.0 / bpm;
        if !(beat_ms > 0.0 && beat_ms.is_finite() && beats.is_finite()) {
            return sound;
        }
        let quarter = beat_ms / 4.0;
        let octave = (SOUND_STEP_MS / quarter).log2().round();
        let lead = ((beats - 0.1).ceil() - beats) * beat_ms;
        Self { start_ms: now + lead, step_ms: quarter * octave.exp2(), is_finished: false }
    }

    /// Steps since the start, without end once it is skipped.
    pub fn at(&self, now: f64) -> f64 {
        if self.is_finished { f64::INFINITY } else { (now - self.start_ms) / self.step_ms }
    }

    /// Time since a step, which skipping does not change.
    pub fn since(&self, now: f64, step: f64) -> f64 {
        now - self.start_ms - step * self.step_ms
    }

    /// Show everything at once, if it has come far enough.
    pub fn finish(&mut self, now: f64) {
        self.is_finished |= self.at(now) >= SHOW;
    }
}

/// Eased progress of something that starts at a step and takes some.
pub fn ease(at: f64, from: f64, steps: f64, ease: Ease) -> f32 {
    ease.at(((at - from) / steps) as f32)
}

/// A number on its way to its value.
pub fn count(at: f64, [from, to]: [f64; 2], value: f64) -> f64 {
    let progress = ((at - from) / (to - from)).clamp(0.0, 1.0);
    if progress == 1.0 { value } else { value * (1.0 - (1.0 - progress).powi(3)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_beat_of_a_song_that_goes_on() {
        // 120 BPM has 16th notes of 125 ms, and the next beat is half a beat away.
        let reveal = Reveal::new(1000.0, Some((7.5, 120.0)));
        assert_eq!(reveal.at(1250.0), 0.0);
        assert_eq!(reveal.at(1375.0), 1.0);
        // Far faster and slower songs take the nearest power of two.
        assert_eq!(Reveal::new(0.0, Some((0.0, 240.0))).step_ms, 125.0);
        assert_eq!(Reveal::new(0.0, Some((0.0, 60.0))).step_ms, 125.0);
        // A beat that has just passed still counts.
        assert!(Reveal::new(0.0, Some((8.05, 120.0))).start_ms < 0.0);
    }

    #[test]
    fn follows_its_own_sound_otherwise() {
        for song in [None, Some((0.0, 0.0)), Some((f64::NAN, 120.0))] {
            let reveal = Reveal::new(0.0, song);
            assert_eq!((reveal.start_ms, reveal.step_ms), (SOUND_LEAD_MS, SOUND_STEP_MS));
        }
    }

    #[test]
    fn can_be_skipped_once_it_shows() {
        let mut reveal = Reveal::new(0.0, None);
        reveal.finish(SOUND_LEAD_MS + SOUND_STEP_MS * 6.9);
        assert_eq!(reveal.at(SOUND_LEAD_MS), 0.0);
        reveal.finish(SOUND_LEAD_MS + SOUND_STEP_MS * 7.0);
        assert_eq!(reveal.at(SOUND_LEAD_MS), f64::INFINITY);
    }

    #[test]
    fn counts_up_to_the_value() {
        assert_eq!(count(6.0, [7.0, 16.0], 900.0), 0.0);
        assert_eq!(count(11.5, [7.0, 16.0], 800.0), 700.0);
        assert_eq!(count(f64::INFINITY, [7.0, 16.0], 900.0), 900.0);
    }
}
