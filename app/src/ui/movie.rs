//! Short videos shipped with the game: an animated WebP and its sound.

use crate::audio::{Audio, Clip, Group, Playback, VoiceId};
use crate::gfx::Texture;
use image::AnimationDecoder;
use image::codecs::webp::WebPDecoder;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

/// Frames decoded before they are needed
const AHEAD: usize = 4;

pub struct Movie {
    clip: Option<Arc<Clip>>,
    voice: Option<VoiceId>,
    started_ms: Option<f64>,
    frames: Receiver<Frame>,
    current: Option<Frame>,
    is_over: bool,
}

struct Frame {
    texture: Arc<Texture>,
    until_ms: f64,
}

impl Movie {
    pub fn new(video: &'static [u8], sound: &'static [u8]) -> Self {
        let (sender, frames) = sync_channel(AHEAD);
        std::thread::spawn(move || decode(video, &sender));
        let clip = Clip::decode(sound.to_vec()).ok().map(Arc::new);
        Self { clip, voice: None, started_ms: None, frames, current: None, is_over: false }
    }

    /// Whether the first frame has arrived, or never will.
    pub fn is_ready(&mut self) -> bool {
        if self.current.is_none() {
            self.advance();
        }
        self.current.is_some() || self.is_over
    }

    pub fn play(&mut self, audio: &mut Audio, now: f64) {
        self.started_ms = Some(now);
        self.voice = self.clip.as_ref().map(|clip| audio.play(clip, Playback::new(Group::Song)));
    }

    /// Stay at the current frame without a sound.
    pub fn stop(&mut self, audio: &Audio) {
        self.is_over = true;
        if let Some(voice) = self.voice.take() {
            audio.stop(voice, 0.0);
        }
    }

    pub fn is_over(&self) -> bool {
        self.is_over
    }

    pub fn frame(&mut self, now: f64) -> Option<Arc<Texture>> {
        let elapsed = self.started_ms.map_or(0.0, |at| now - at);
        while !self.is_over && self.current.as_ref().is_none_or(|frame| elapsed >= frame.until_ms) {
            if !self.advance() {
                break;
            }
        }
        Some(self.current.as_ref()?.texture.clone())
    }

    /// Take the next frame if it is there.
    fn advance(&mut self) -> bool {
        match self.frames.try_recv() {
            Ok(frame) => {
                self.current = Some(frame);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.is_over = true;
                false
            }
        }
    }
}

fn decode(video: &[u8], frames: &SyncSender<Frame>) {
    let Ok(decoder) = WebPDecoder::new(Cursor::new(video)) else { return };
    let mut until_ms = 0.0;
    for frame in decoder.into_frames().map_while(Result::ok) {
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        until_ms += f64::from(numerator) / f64::from(denominator);
        let texture = Arc::new(Texture::from_straight(frame.into_buffer()));
        if frames.send(Frame { texture, until_ms }).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_every_frame_in_its_time() {
        let video = include_bytes!("../../assets/videos/coupyworks.webp");
        let mut movie = Movie::new(video, include_bytes!("../../assets/videos/coupyworks.ogg"));
        assert!((movie.clip.as_ref().unwrap().duration_ms() - 2583.0).abs() < 60.0);
        while !movie.is_ready() {
            std::thread::yield_now();
        }
        movie.started_ms = Some(0.0);
        let first = movie.frame(0.0).unwrap();
        assert_eq!((first.width(), first.height()), (1920, 1080));
        let mut now = 0.0;
        while !movie.is_over() {
            let shown = movie.current.as_ref().unwrap().until_ms;
            now = f64::max(now, shown);
            movie.frame(now);
            std::thread::yield_now();
        }
        assert!((now - 2583.0).abs() < 60.0, "{now}");
        assert_ne!(movie.frame(now).unwrap().id, first.id);
    }
}
