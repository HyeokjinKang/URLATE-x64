//! The audio thread: feeds the mixer to the chosen output and keeps track of what is being heard.

mod asio;
mod encoding;
mod wasapi;

pub use asio::drivers;

use super::mixer::{Command, Event, Mixer};
use crate::platform::clock;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::{COINIT, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent};
use windows::core::{Result, w};

const SILENT_RATE: u32 = 48000;
const SILENT_PERIOD_MS: u64 = 5;
const RETRY_MS: f64 = 1000.0;
/// Clock errors above this are followed at once instead of smoothed.
const JUMP_MS: f64 = 20.0;
/// Weight of a measurement once there are enough for an average
const SMOOTHING: f64 = 0.02;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Together with the sound of other programs
    #[default]
    Shared,
    /// As above, without the effects of the driver
    Raw,
    /// The device belongs to the game
    Exclusive,
    Asio,
}

/// Way to the speakers that the player chose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub mode: Mode,
    /// Name of the ASIO driver, the first one when it is missing
    pub driver: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Opening,
    /// No device takes the sound
    Silent,
    /// The mode in use, which is `Shared` when the chosen one does not work
    On(Mode),
}

/* ---- Clock ------------------------------------------------------------------------- */

/// Where the device is in the mixed frames: frame = offset + rate · time.
#[derive(Default)]
pub struct Playhead {
    offset: AtomicU64,
    rate: AtomicU32,
    /// Measurements since the last jump
    count: AtomicU32,
    latency_us: AtomicU32,
}

impl Playhead {
    pub fn frame_at(&self, wall_ms: f64) -> f64 {
        f64::from_bits(self.offset.load(Acquire)) + f64::from(self.rate.load(Acquire)) * wall_ms / 1000.0
    }

    pub fn rate(&self) -> f64 {
        f64::from(self.rate.load(Acquire))
    }

    pub fn latency_ms(&self) -> f64 {
        f64::from(self.latency_us.load(Relaxed)) / 1000.0
    }

    fn set_latency(&self, frames: f64, rate: u32) {
        self.latency_us.store((frames * 1_000_000.0 / f64::from(rate)) as u32, Relaxed);
    }

    fn follow_latency(&self, frames: f64, rate: u32) {
        let latency = self.latency_ms() * f64::from(rate) / 1000.0;
        self.set_latency(latency + (frames - latency) * SMOOTHING, rate);
    }

    fn reset(&self, rate: u32, frame: f64, wall_ms: f64) {
        self.rate.store(rate, Release);
        self.offset.store((frame - f64::from(rate) * wall_ms / 1000.0).to_bits(), Release);
        self.count.store(0, Relaxed);
    }

    fn follow(&self, frame: f64, wall_ms: f64) {
        let rate = self.rate();
        let offset = f64::from_bits(self.offset.load(Relaxed));
        let measured = frame - rate * wall_ms / 1000.0;
        let error = measured - offset;
        let count = if error.abs() > JUMP_MS * rate / 1000.0 { 0 } else { self.count.load(Relaxed) };
        let weight = (1.0 / (f64::from(count) + 1.0)).max(SMOOTHING);
        self.offset.store((offset + error * weight).to_bits(), Release);
        self.count.store(count.saturating_add(1), Relaxed);
    }
}

/* ---- Control ----------------------------------------------------------------------- */

struct EventHandle(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for EventHandle {}
// SAFETY: as above
unsafe impl Sync for EventHandle {}

impl EventHandle {
    fn new() -> Self {
        // SAFETY: creates an unnamed auto-reset event. Waiting for a missing one fails.
        unsafe { Self(CreateEventW(None, false, false, None).unwrap_or_default()) }
    }

    fn set(&self) {
        // SAFETY: the handle is open as long as it is owned.
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// What the game thread wants from the audio thread.
pub struct Control {
    wanted: Mutex<Output>,
    state: Mutex<State>,
    /// The output has to be opened again
    is_changed: AtomicBool,
    is_quitting: AtomicBool,
    wants_panel: AtomicBool,
    wake: EventHandle,
    /// Window of the game, for the dialogs of a driver
    window: isize,
}

impl Control {
    pub fn new(window: isize, output: Output) -> Self {
        Self {
            wanted: Mutex::new(output),
            state: Mutex::new(State::Opening),
            is_changed: AtomicBool::new(false),
            is_quitting: AtomicBool::new(false),
            wants_panel: AtomicBool::new(false),
            wake: EventHandle::new(),
            window,
        }
    }

    pub fn choose(&self, output: Output) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = output;
        self.set_state(State::Opening);
        self.reopen();
    }

    /// Show the settings of the ASIO driver.
    pub fn open_panel(&self) {
        self.wants_panel.store(true, Release);
        self.wake.set();
    }

    pub fn quit(&self) {
        self.is_quitting.store(true, Release);
        self.wake.set();
    }

    pub fn state(&self) -> State {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_state(&self, state: State) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    fn wanted(&self) -> Output {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn reopen(&self) {
        self.is_changed.store(true, Release);
        self.wake.set();
    }

    /// Whether the open output is to be left.
    fn is_over(&self) -> bool {
        self.is_quitting.load(Acquire) || self.is_changed.load(Acquire)
    }
}

/* ---- Engine ------------------------------------------------------------------------ */

/// The mixer with its links to the game, owned by whichever thread feeds the device.
pub struct Engine {
    commands: Receiver<Command>,
    events: Sender<Event>,
    playhead: Arc<Playhead>,
    control: Arc<Control>,
    mixer: Mixer,
    news: Vec<Event>,
    frames: Vec<[f32; 2]>,
}

impl Engine {
    pub fn new(
        commands: Receiver<Command>,
        events: Sender<Event>,
        playhead: Arc<Playhead>,
        control: Arc<Control>,
    ) -> Self {
        let mixer = Mixer::new(SILENT_RATE);
        Self { commands, events, playhead, control, mixer, news: Vec::with_capacity(64), frames: Vec::new() }
    }

    /// Go on with an output that plays what it is given after `latency` frames.
    fn begin(&mut self, state: State, rate: u32, latency: f64) {
        self.mixer.set_rate(rate, &mut self.news);
        self.playhead.set_latency(latency, rate);
        self.control.set_state(state);
    }

    /// Mix the next frames.
    fn render(&mut self, count: usize) -> &mut [[f32; 2]] {
        for command in self.commands.try_iter() {
            self.mixer.apply(command, &mut self.news);
        }
        self.frames.resize(count, [0.0; 2]);
        self.mixer.mix(&mut self.frames, &mut self.news);
        &mut self.frames
    }

    /// Tell the game what happened, once the device has its frames.
    fn report(&mut self) {
        for event in self.news.drain(..) {
            let _ = self.events.send(event);
        }
    }

    /// Keep time without a device until one may be available again.
    fn play_silently(&mut self) {
        self.begin(State::Silent, SILENT_RATE, 0.0);
        let started = clock::now_ms();
        let first = self.mixer.frame();
        self.playhead.reset(SILENT_RATE, first as f64, started);
        loop {
            let elapsed = clock::now_ms() - started;
            if self.control.is_over() || elapsed > RETRY_MS {
                break;
            }
            let due = first + (elapsed * f64::from(SILENT_RATE) / 1000.0) as u64;
            self.render(due.saturating_sub(self.mixer.frame()) as usize);
            self.report();
            std::thread::sleep(Duration::from_millis(SILENT_PERIOD_MS));
        }
    }
}

/* ---- Thread ------------------------------------------------------------------------ */

/// COM on this thread for as long as it lives.
struct Apartment;

impl Apartment {
    fn enter(kind: COINIT) -> Result<Self> {
        // SAFETY: balanced when the apartment is dropped, which happens on the same thread.
        unsafe { CoInitializeEx(None, kind).ok()? };
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: as above
        unsafe { CoUninitialize() };
    }
}

pub fn run(mut engine: Engine) {
    // SAFETY: applies to this thread, which ends with the audio.
    unsafe {
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut 0);
    }
    let control = engine.control.clone();
    while !control.is_quitting.load(Acquire) {
        control.is_changed.store(false, Release);
        let wanted = control.wanted();
        if wanted.mode == Mode::Asio
            && let Ok(stream) = asio::Stream::open(wanted.driver.as_deref(), control.window)
        {
            let is_lost;
            (engine, is_lost) = stream.play(engine);
            if !is_lost {
                continue;
            }
        }
        if wasapi::play(&mut engine, wanted.mode).is_err() {
            engine.play_silently();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_device() {
        let playhead = Playhead::default();
        playhead.reset(48000, 480.0, 10.0);
        assert_eq!(playhead.frame_at(20.0), 960.0);
        for (frame, average) in [(980.0, 980.0), (960.0, 970.0), (1000.0, 980.0)] {
            playhead.follow(frame, 20.0);
            assert!((playhead.frame_at(20.0) - average).abs() < 1e-6);
        }
        for _ in 0..100 {
            playhead.follow(980.0, 20.0);
        }
        playhead.follow(1080.0, 20.0);
        assert!((playhead.frame_at(20.0) - 982.0).abs() < 1e-6);
        playhead.follow(4800.0, 20.0);
        assert!((playhead.frame_at(20.0) - 4800.0).abs() < 1e-6);
        playhead.set_latency(144.0, 48000);
        assert_eq!(playhead.latency_ms(), 3.0);
    }
}
