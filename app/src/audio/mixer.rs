//! Mixes voices sample by sample, independent of the output device.

use super::clip::Clip;
use std::f64::consts::PI;
use std::sync::Arc;

const PHASES: usize = 256;
/// Taps on each side of the sample at a playback step of 1 or less.
const HALF_TAPS: usize = 8;
const KAISER_BETA: f64 = 7.0;
/// Length of the ramp that hides clicks when a voice pauses or stops, in ms.
const DECLICK_MS: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Song,
    Hit,
    Effect,
}

const GROUPS: usize = 3;

pub type VoiceId = u64;

pub struct Start {
    pub id: VoiceId,
    pub clip: Arc<Clip>,
    pub group: Group,
    pub gain: f32,
    /// Playback speed; the pitch follows it
    pub rate: f64,
    pub is_looped: bool,
    pub from_ms: f64,
    pub fade_in_ms: f32,
    /// Output frame to start on, or as soon as possible
    pub at_frame: Option<u64>,
}

pub enum Command {
    Start(Start),
    Stop {
        id: VoiceId,
        fade_ms: f32,
    },
    Pause(VoiceId),
    Resume(VoiceId),
    Gain {
        id: VoiceId,
        gain: f32,
        fade_ms: f32,
    },
    /// Meant for short glides: the resampling filter stays that of the first rate.
    Rate {
        id: VoiceId,
        rate: f64,
    },
    GroupGain(Group, f32),
    MasterGain(f32),
}

pub enum Event {
    /// From `frame` on the voice plays from `source_ms`.
    Moving {
        id: VoiceId,
        frame: u64,
        source_ms: f64,
        rate: f64,
    },
    Halted {
        id: VoiceId,
        source_ms: f64,
    },
    /// The clip comes back so that it is freed outside the audio thread.
    Ended {
        id: VoiceId,
        clip: Arc<Clip>,
    },
}

/* ---- Resampling ------------------------------------------------------------- */

struct Kernel {
    step: f64,
    half: usize,
    /// (PHASES + 1) rows of 2·half taps
    taps: Vec<f32>,
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..32 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

impl Kernel {
    fn new(step: f64) -> Self {
        let stretch = step.max(1.0);
        let half = (HALF_TAPS as f64 * stretch).ceil() as usize;
        let cutoff = 0.95 / stretch;
        let norm = bessel_i0(KAISER_BETA);
        let mut taps = Vec::with_capacity((PHASES + 1) * half * 2);
        for phase in 0..=PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let row = taps.len();
            for tap in 0..half * 2 {
                let x = tap as f64 - (half as f64 - 1.0) - fraction;
                let edge = (x / half as f64).clamp(-1.0, 1.0);
                let window = bessel_i0(KAISER_BETA * (1.0 - edge * edge).sqrt()) / norm;
                let sinc = if x == 0.0 { 1.0 } else { (PI * x * cutoff).sin() / (PI * x * cutoff) };
                taps.push((sinc * cutoff * window) as f32);
            }
            let sum: f32 = taps[row..].iter().sum();
            taps[row..].iter_mut().for_each(|tap| *tap /= sum);
        }
        Self { step, half, taps }
    }

    fn sample(&self, frames: &[[f32; 2]], position: f64) -> [f32; 2] {
        let whole = position.floor();
        let phase = (position - whole) * PHASES as f64;
        let row = phase as usize;
        let blend = (phase - row as f64) as f32;
        let width = self.half * 2;
        let first = whole as i64 - (self.half as i64 - 1);
        let skip = (-first).clamp(0, width as i64) as usize;
        let start = (first + skip as i64).max(0) as usize;
        let count = (width - skip).min(frames.len().saturating_sub(start));
        let near = &self.taps[row * width + skip..][..count];
        let far = &self.taps[(row + 1).min(PHASES) * width + skip..][..count];
        let mut out = [0.0; 2];
        for ((frame, near), far) in frames[start.min(frames.len())..][..count].iter().zip(near).zip(far) {
            let tap = near + (far - near) * blend;
            out[0] += frame[0] * tap;
            out[1] += frame[1] * tap;
        }
        out
    }
}

/* ---- Voices ------------------------------------------------------------------- */

#[derive(Debug, Clone, Copy)]
struct Ramp {
    value: f32,
    target: f32,
    step: f32,
}

impl Ramp {
    fn new(value: f32) -> Self {
        Self { value, target: value, step: 0.0 }
    }

    fn go(&mut self, target: f32, frames: f32) {
        self.target = target;
        if frames < 1.0 {
            self.value = target;
        }
        self.step = (target - self.value) / frames.max(1.0);
    }

    fn next(&mut self) -> f32 {
        if self.value != self.target {
            self.value += self.step;
            if (self.target - self.value) * self.step <= 0.0 {
                self.value = self.target;
            }
        }
        self.value
    }

    fn is_done(&self) -> bool {
        self.value == self.target
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Playing,
    Pausing,
    Paused,
    Stopping,
}

struct Voice {
    id: VoiceId,
    clip: Arc<Clip>,
    group: Group,
    rate: f64,
    is_looped: bool,
    at_frame: Option<u64>,
    state: State,
    position: f64,
    halted_at: f64,
    gain: Ramp,
    gate: Ramp,
    kernel: Arc<Kernel>,
    /// Source frames per output frame
    step: f64,
}

impl Voice {
    fn source_ms(&self) -> f64 {
        self.position * 1000.0 / f64::from(self.clip.rate)
    }

    fn moving(&self, frame: u64) -> Event {
        Event::Moving { id: self.id, frame, source_ms: self.source_ms(), rate: self.rate }
    }
}

pub struct Mixer {
    rate: u32,
    frame: u64,
    voices: Vec<Voice>,
    kernels: Vec<Arc<Kernel>>,
    master: Ramp,
    groups: [Ramp; GROUPS],
}

impl Mixer {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            frame: 0,
            voices: Vec::with_capacity(64),
            kernels: Vec::new(),
            master: Ramp::new(1.0),
            groups: [Ramp::new(1.0); GROUPS],
        }
    }

    /// Frames mixed so far.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Continue on a device that runs at another rate.
    pub fn set_rate(&mut self, rate: u32, events: &mut Vec<Event>) {
        if self.rate != rate {
            for i in 0..self.voices.len() {
                let step = self.step(self.voices[i].clip.rate, self.voices[i].rate, rate);
                self.voices[i].kernel = self.kernel(step);
                self.voices[i].step = step;
                if let Some(at) = &mut self.voices[i].at_frame {
                    let wait = at.saturating_sub(self.frame) as f64 * f64::from(rate) / f64::from(self.rate);
                    *at = self.frame + wait as u64;
                }
            }
            self.rate = rate;
        }
        for voice in self.voices.iter().filter(|v| v.state == State::Playing) {
            events.push(voice.moving(self.frame));
        }
    }

    fn step(&self, clip_rate: u32, rate: f64, out_rate: u32) -> f64 {
        f64::from(clip_rate) * rate / f64::from(out_rate)
    }

    fn kernel(&mut self, step: f64) -> Arc<Kernel> {
        if let Some(kernel) = self.kernels.iter().find(|k| k.step == step) {
            return kernel.clone();
        }
        if self.kernels.len() >= 16 {
            self.kernels.retain(|k| Arc::strong_count(k) > 1);
        }
        let kernel = Arc::new(Kernel::new(step));
        self.kernels.push(kernel.clone());
        kernel
    }

    fn frames_of(&self, ms: f32) -> f32 {
        ms * self.rate as f32 / 1000.0
    }

    pub fn apply(&mut self, command: Command, events: &mut Vec<Event>) {
        let declick = self.frames_of(DECLICK_MS);
        match command {
            Command::Start(start) => {
                let step = self.step(start.clip.rate, start.rate, self.rate);
                let mut gain = Ramp::new(if start.fade_in_ms > 0.0 { 0.0 } else { start.gain });
                gain.go(start.gain, self.frames_of(start.fade_in_ms));
                let voice = Voice {
                    id: start.id,
                    group: start.group,
                    rate: start.rate,
                    is_looped: start.is_looped,
                    at_frame: start.at_frame,
                    state: State::Waiting,
                    position: start.from_ms * f64::from(start.clip.rate) / 1000.0,
                    halted_at: start.from_ms * f64::from(start.clip.rate) / 1000.0,
                    gain,
                    gate: Ramp::new(1.0),
                    kernel: self.kernel(step),
                    step,
                    clip: start.clip,
                };
                self.voices.push(voice);
            }
            Command::Stop { id, fade_ms } => {
                let frames = self.frames_of(fade_ms.max(DECLICK_MS));
                if let Some(i) = self.voices.iter().position(|v| v.id == id) {
                    if matches!(self.voices[i].state, State::Waiting | State::Paused) {
                        let voice = self.voices.swap_remove(i);
                        events.push(Event::Ended { id, clip: voice.clip });
                    } else {
                        self.voices[i].state = State::Stopping;
                        self.voices[i].gate.go(0.0, frames);
                    }
                }
            }
            Command::Pause(id) => {
                if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
                    voice.halted_at = voice.position;
                    match voice.state {
                        State::Playing => {
                            voice.state = State::Pausing;
                            voice.gate.go(0.0, declick);
                            events.push(Event::Halted { id, source_ms: voice.source_ms() });
                        }
                        State::Waiting => {
                            voice.state = State::Paused;
                            events.push(Event::Halted { id, source_ms: voice.source_ms() });
                        }
                        _ => {}
                    }
                }
            }
            Command::Resume(id) => {
                let frame = self.frame;
                if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id)
                    && matches!(voice.state, State::Paused | State::Pausing)
                {
                    voice.state = State::Playing;
                    voice.position = voice.halted_at;
                    voice.gate.go(1.0, declick);
                    events.push(voice.moving(frame));
                }
            }
            Command::Gain { id, gain, fade_ms } => {
                let frames = self.frames_of(fade_ms.max(DECLICK_MS));
                if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
                    voice.gain.go(gain, frames);
                }
            }
            Command::Rate { id, rate } => {
                let (frame, out_rate) = (self.frame, f64::from(self.rate));
                if let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) {
                    voice.rate = rate;
                    voice.step = f64::from(voice.clip.rate) * rate / out_rate;
                    if voice.state == State::Playing {
                        events.push(voice.moving(frame));
                    }
                }
            }
            Command::GroupGain(group, gain) => {
                self.groups[group as usize].go(gain, declick);
            }
            Command::MasterGain(gain) => self.master.go(gain, declick),
        }
    }

    /// Fill `out` with the next stereo frames.
    pub fn mix(&mut self, out: &mut [[f32; 2]], events: &mut Vec<Event>) {
        out.fill([0.0; 2]);
        let mut levels = [[0.0; GROUPS]; 2];
        for (group, level) in self.groups.iter_mut().enumerate() {
            levels[0][group] = level.value;
            for _ in 0..out.len() {
                level.next();
            }
            levels[1][group] = level.value;
        }
        let master = self.master.value;
        for _ in 0..out.len() {
            self.master.next();
        }
        let master_step = (self.master.value - master) / out.len().max(1) as f32;

        for voice in &mut self.voices {
            let mut begin = 0;
            if voice.state == State::Waiting {
                let at = voice.at_frame.map_or(self.frame, |at| at.max(self.frame));
                if at >= self.frame + out.len() as u64 {
                    continue;
                }
                begin = (at - self.frame) as usize;
                voice.state = State::Playing;
                events.push(voice.moving(at));
            }
            if voice.state == State::Paused {
                continue;
            }
            let group = voice.group as usize;
            let level_step = (levels[1][group] - levels[0][group]) / out.len().max(1) as f32;
            let length = voice.clip.frames.len() as f64;
            for (i, out) in out.iter_mut().enumerate().skip(begin) {
                if voice.position >= length {
                    if !voice.is_looped || length == 0.0 {
                        break;
                    }
                    voice.position -= length;
                }
                let sample = if voice.step == 1.0 && voice.position.fract() == 0.0 {
                    voice.clip.frames[voice.position as usize]
                } else {
                    voice.kernel.sample(&voice.clip.frames, voice.position)
                };
                let gain = voice.gain.next() * voice.gate.next() * (levels[0][group] + level_step * i as f32);
                out[0] += sample[0] * gain;
                out[1] += sample[1] * gain;
                voice.position += voice.step;
                if voice.state != State::Playing && voice.gate.is_done() {
                    break;
                }
            }
            if voice.state == State::Pausing && voice.gate.is_done() {
                voice.state = State::Paused;
            }
        }
        for (i, out) in out.iter_mut().enumerate() {
            let gain = master + master_step * i as f32;
            out[0] *= gain;
            out[1] *= gain;
        }
        self.frame += out.len() as u64;

        let mut i = 0;
        while i < self.voices.len() {
            let voice = &self.voices[i];
            let is_over = !voice.is_looped && voice.position >= voice.clip.frames.len() as f64;
            if is_over || (voice.state == State::Stopping && voice.gate.is_done()) {
                let voice = self.voices.swap_remove(i);
                events.push(Event::Ended { id: voice.id, clip: voice.clip });
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64) -> Arc<Clip> {
        let frames = (0..(f64::from(rate) * seconds) as usize)
            .map(|i| [(2.0 * PI * hz * i as f64 / f64::from(rate)).sin() as f32; 2])
            .collect();
        Arc::new(Clip { rate, frames })
    }

    fn start(clip: &Arc<Clip>, rate: f64, at_frame: Option<u64>) -> Command {
        Command::Start(Start {
            id: 1,
            clip: clip.clone(),
            group: Group::Song,
            gain: 1.0,
            rate,
            is_looped: false,
            from_ms: 0.0,
            fade_in_ms: 0.0,
            at_frame,
        })
    }

    /// Noise relative to a pure tone, in dB.
    fn error_db(clip_rate: u32, out_rate: u32, rate: f64, hz: f64) -> f64 {
        let clip = tone(clip_rate, hz, 1.0);
        let mut mixer = Mixer::new(out_rate);
        let mut events = Vec::new();
        mixer.apply(start(&clip, rate, None), &mut events);
        let mut out = vec![[0.0; 2]; 4096];
        mixer.mix(&mut out, &mut events);
        let (mut error, mut signal) = (0.0, 0.0);
        for (i, sample) in out.iter().enumerate().skip(64) {
            let wanted = (2.0 * PI * hz * rate * i as f64 / f64::from(out_rate)).sin();
            error += (f64::from(sample[0]) - wanted).powi(2);
            signal += wanted.powi(2);
        }
        10.0 * (error / signal).log10()
    }

    #[test]
    fn resamples_cleanly() {
        for (clip_rate, out_rate, rate) in
            [(44100, 48000, 1.0), (48000, 44100, 1.0), (44100, 48000, 1.5), (44100, 48000, 0.5)]
        {
            for hz in [220.0, 1000.0, 5000.0] {
                let db = error_db(clip_rate, out_rate, rate, hz);
                assert!(db < -60.0, "{clip_rate}→{out_rate} ×{rate} at {hz} Hz: {db:.1} dB");
            }
        }
    }

    #[test]
    fn starts_on_the_frame() {
        let clip = Arc::new(Clip { rate: 48000, frames: vec![[1.0; 2]; 100] });
        let mut mixer = Mixer::new(48000);
        let mut events = Vec::new();
        mixer.apply(start(&clip, 1.0, Some(300)), &mut events);
        let mut out = vec![[0.0; 2]; 512];
        mixer.mix(&mut out[..256], &mut events);
        mixer.mix(&mut out[256..], &mut events);
        assert_eq!(out.iter().position(|f| f[0] != 0.0), Some(300));
        assert_eq!(out.iter().rposition(|f| f[0] != 0.0), Some(399));
        assert!(matches!(events[0], Event::Moving { frame: 300, source_ms: 0.0, .. }));
        assert!(matches!(events[1], Event::Ended { .. }));
    }

    #[test]
    fn resumes_where_it_paused() {
        let clip = tone(48000, 440.0, 1.0);
        let mut mixer = Mixer::new(48000);
        let mut events = Vec::new();
        mixer.apply(start(&clip, 1.0, None), &mut events);
        let mut out = vec![[0.0; 2]; 480];
        mixer.mix(&mut out, &mut events);
        mixer.apply(Command::Pause(1), &mut events);
        for _ in 0..4 {
            mixer.mix(&mut out, &mut events);
        }
        assert!(out.iter().all(|f| f[0] == 0.0));
        mixer.apply(Command::Resume(1), &mut events);
        let Some(Event::Moving { frame, source_ms, .. }) = events.last() else { panic!("no event") };
        assert_eq!(*frame, 480 * 5);
        assert!((source_ms - 10.0).abs() < 0.001, "{source_ms}");
    }

    #[test]
    fn changes_speed_on_the_way() {
        let clip = tone(48000, 440.0, 1.0);
        let mut mixer = Mixer::new(48000);
        let mut events = Vec::new();
        mixer.apply(start(&clip, 1.0, None), &mut events);
        let mut out = vec![[0.0; 2]; 480];
        mixer.mix(&mut out, &mut events);
        mixer.apply(Command::Rate { id: 1, rate: 2.0 }, &mut events);
        mixer.mix(&mut out, &mut events);
        mixer.apply(Command::Rate { id: 1, rate: 1.0 }, &mut events);
        let Some(Event::Moving { frame: 960, source_ms, .. }) = events.last() else { panic!("no event") };
        assert!((source_ms - 30.0).abs() < 0.001, "{source_ms}");
    }
}
