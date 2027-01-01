//! Sound: decoding, mixing and output, controlled from the game thread.

mod clip;
mod mixer;
mod output;

pub use clip::Clip;
pub use mixer::{Group, VoiceId};
pub use output::{Mode, Output, State, drivers};

use mixer::{Command, Event, Start};
use output::{Control, Engine, Playhead};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Longest wait for a driver to let go of the device at the end
const QUIT_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
pub struct Playback {
    pub group: Group,
    pub gain: f32,
    pub rate: f64,
    pub is_looped: bool,
    pub from_ms: f64,
    pub fade_in_ms: f32,
    /// Machine time at which the sound should be heard, or as soon as possible
    pub at_ms: Option<f64>,
}

impl Playback {
    pub fn new(group: Group) -> Self {
        Self { group, gain: 1.0, rate: 1.0, is_looped: false, from_ms: 0.0, fade_in_ms: 0.0, at_ms: None }
    }
}

struct Voice {
    clip: Arc<Clip>,
    rate: f64,
    is_looped: bool,
    /// Frame and song position from which the voice moves; None while halted
    moving: Option<u64>,
    source_ms: f64,
}

pub struct Audio {
    commands: Sender<Command>,
    events: Receiver<Event>,
    playhead: Arc<Playhead>,
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
    voices: HashMap<VoiceId, Voice>,
    next_id: VoiceId,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.control.quit();
        let Some(thread) = self.thread.take() else { return };
        let started = Instant::now();
        while !thread.is_finished() && started.elapsed() < QUIT_WAIT {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Audio {
    /// `window` is that of the game.
    pub fn new(window: isize, output: Output) -> Self {
        let (commands, command_receiver) = channel();
        let (event_sender, events) = channel();
        let playhead = Arc::new(Playhead::default());
        let control = Arc::new(Control::new(window, output));
        let engine = Engine::new(command_receiver, event_sender, playhead.clone(), control.clone());
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || output::run(engine)).ok();
        Self { commands, events, playhead, control, thread, voices: HashMap::new(), next_id: 1 }
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Take in what happened on the audio thread.
    pub fn update(&mut self) {
        for event in self.events.try_iter() {
            match event {
                Event::Moving { id, frame, source_ms, rate } => {
                    if let Some(voice) = self.voices.get_mut(&id) {
                        voice.rate = rate;
                        voice.moving = Some(frame);
                        voice.source_ms = source_ms;
                    }
                }
                Event::Halted { id, source_ms } => {
                    if let Some(voice) = self.voices.get_mut(&id) {
                        voice.moving = None;
                        voice.source_ms = source_ms;
                    }
                }
                Event::Ended { id, clip } => {
                    self.voices.remove(&id);
                    drop(clip);
                }
            }
        }
    }

    pub fn play(&mut self, clip: &Arc<Clip>, playback: Playback) -> VoiceId {
        let id = self.next_id;
        self.next_id += 1;
        let at_frame = playback.at_ms.map(|at| self.playhead.frame_at(at).max(0.0) as u64);
        self.voices.insert(
            id,
            Voice {
                clip: clip.clone(),
                rate: playback.rate,
                is_looped: playback.is_looped,
                moving: None,
                source_ms: playback.from_ms,
            },
        );
        self.send(Command::Start(Start {
            id,
            clip: clip.clone(),
            group: playback.group,
            gain: playback.gain,
            rate: playback.rate,
            is_looped: playback.is_looped,
            from_ms: playback.from_ms,
            fade_in_ms: playback.fade_in_ms,
            at_frame,
        }));
        id
    }

    /// Play a short sound that needs no further control.
    pub fn strike(&mut self, clip: &Arc<Clip>, group: Group, gain: f32) {
        self.play(clip, Playback { gain, ..Playback::new(group) });
    }

    pub fn stop(&self, id: VoiceId, fade_ms: f32) {
        self.send(Command::Stop { id, fade_ms });
    }

    pub fn pause(&self, id: VoiceId) {
        self.send(Command::Pause(id));
    }

    pub fn resume(&self, id: VoiceId) {
        self.send(Command::Resume(id));
    }

    pub fn set_gain(&self, id: VoiceId, gain: f32, fade_ms: f32) {
        self.send(Command::Gain { id, gain, fade_ms });
    }

    pub fn set_rate(&self, id: VoiceId, rate: f64) {
        self.send(Command::Rate { id, rate });
    }

    pub fn set_group_gain(&self, group: Group, gain: f32) {
        self.send(Command::GroupGain(group, gain));
    }

    pub fn set_master_gain(&self, gain: f32) {
        self.send(Command::MasterGain(gain));
    }

    pub fn is_alive(&self, id: VoiceId) -> bool {
        self.voices.contains_key(&id)
    }

    /// Position in the clip that is heard at `wall_ms`, or None once the voice has ended.
    pub fn position(&self, id: VoiceId, wall_ms: f64) -> Option<f64> {
        let voice = self.voices.get(&id)?;
        let Some(frame) = voice.moving else { return Some(voice.source_ms) };
        let heard = (self.playhead.frame_at(wall_ms) - frame as f64).max(0.0);
        let position = voice.source_ms + heard * 1000.0 / self.playhead.rate() * voice.rate;
        let length = voice.clip.duration_ms();
        Some(if voice.is_looped { position % length } else { position.min(length) })
    }

    /// Samples being heard, for the visualizer.
    pub fn heard(&self, id: VoiceId, wall_ms: f64, out: &mut [f32]) -> bool {
        let (Some(position), Some(voice)) = (self.position(id, wall_ms), self.voices.get(&id)) else {
            return false;
        };
        let end = (position * f64::from(voice.clip.rate) / 1000.0) as usize;
        let count = out.len();
        for (i, out) in out.iter_mut().enumerate() {
            let frame = (end + i).checked_sub(count).and_then(|at| voice.clip.frames.get(at));
            *out = frame.map_or(0.0, |f| (f[0] + f[1]) * 0.5);
        }
        voice.moving.is_some()
    }

    pub fn latency_ms(&self) -> f64 {
        self.playhead.latency_ms()
    }

    /// How the sound reaches the speakers now.
    pub fn state(&self) -> State {
        self.control.state()
    }

    pub fn use_output(&self, output: Output) {
        self.control.choose(output);
    }

    pub fn open_driver_panel(&self) {
        self.control.open_panel();
    }
}
