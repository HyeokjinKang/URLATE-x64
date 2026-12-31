//! The audio thread: feeds the mixer to WASAPI and keeps track of what is being heard.

use super::mixer::{Command, Event, Mixer};
use crate::platform::clock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent, WaitForSingleObject,
};
use windows::core::{Error, Interface, PCWSTR, Result, implement, w};

const REQUESTED_BUFFER: i64 = 200_000; //100 ns units
const WAIT_MS: u32 = 500;
const SILENT_RATE: u32 = 48000;
const SILENT_PERIOD_MS: u64 = 5;
const RETRY_MS: f64 = 1000.0;
/// Clock errors above this are followed at once instead of smoothed.
const JUMP_MS: f64 = 20.0;
const SMOOTHING: f64 = 0.02;

/// Where the device is in the mixed frames: frame = offset + rate · time.
#[derive(Default)]
pub struct Playhead {
    offset: AtomicU64,
    rate: AtomicU32,
    latency_us: AtomicU32,
    is_silent: AtomicBool,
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

    pub fn is_silent(&self) -> bool {
        self.is_silent.load(Relaxed)
    }

    fn reset(&self, rate: u32, frame: f64, wall_ms: f64) {
        self.rate.store(rate, Release);
        self.offset.store((frame - f64::from(rate) * wall_ms / 1000.0).to_bits(), Release);
    }

    fn follow(&self, frame: f64, wall_ms: f64) {
        let rate = self.rate();
        let offset = f64::from_bits(self.offset.load(Relaxed));
        let measured = frame - rate * wall_ms / 1000.0;
        let error = measured - offset;
        let next = if error.abs() > JUMP_MS * rate / 1000.0 { measured } else { offset + error * SMOOTHING };
        self.offset.store(next.to_bits(), Release);
    }
}

pub struct Links {
    pub commands: Receiver<Command>,
    pub events: Sender<Event>,
    pub playhead: Arc<Playhead>,
    pub is_quitting: Arc<AtomicBool>,
}

/* ---- Device --------------------------------------------------------------------- */

struct EventHandle(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for EventHandle {}
// SAFETY: as above
unsafe impl Sync for EventHandle {}

impl EventHandle {
    fn new() -> Result<Self> {
        // SAFETY: creates an unnamed auto-reset event.
        unsafe { Ok(Self(CreateEventW(None, false, false, None)?)) }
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

/// Wakes the audio thread when the default device changes.
#[implement(IMMNotificationClient)]
struct Watcher {
    changed: Arc<AtomicBool>,
    wake: Arc<EventHandle>,
}

impl IMMNotificationClient_Impl for Watcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            self.changed.store(true, Release);
            // SAFETY: the event outlives the watcher.
            unsafe { SetEvent(self.wake.0)? };
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    clock_frequency: f64,
    rate: u32,
    channels: usize,
    buffer: u32,
    /// Frames kept queued in the device buffer
    target: u32,
    first_frame: u64,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: plain COM call on a live object.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

fn is_float(format: *const WAVEFORMATEX) -> bool {
    // SAFETY: GetMixFormat returns a valid structure, and an extensible one when its tag says so.
    unsafe {
        let tag = u32::from((*format).wFormatTag);
        let bits = (*format).wBitsPerSample;
        bits == 32
            && (tag == WAVE_FORMAT_IEEE_FLOAT
                || (tag == WAVE_FORMAT_EXTENSIBLE
                    && (&raw const (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat).read_unaligned()
                        == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT))
    }
}

impl Stream {
    fn open(enumerator: &IMMDeviceEnumerator, wake: &EventHandle, first_frame: u64) -> Result<Self> {
        // SAFETY: COM calls on live objects; the format is freed after its last use.
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let result = Self::start(&device, client, format, wake, first_frame);
            CoTaskMemFree(Some(format.cast()));
            result
        }
    }

    /// # Safety
    /// `format` must come from GetMixFormat.
    unsafe fn start(
        device: &IMMDevice,
        client: IAudioClient,
        format: *const WAVEFORMATEX,
        wake: &EventHandle,
        first_frame: u64,
    ) -> Result<Self> {
        if !is_float(format) {
            return Err(Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT));
        }
        // SAFETY: the format is valid as promised by the caller.
        unsafe {
            let rate = (*format).nSamplesPerSec;
            let channels = usize::from((*format).nChannels);
            let mut client = client;
            let mut period = Self::start_low_latency(&client, format).ok();
            if period.is_none() {
                client = device.Activate(CLSCTX_ALL, None)?;
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    REQUESTED_BUFFER,
                    0,
                    format,
                    None,
                )?;
                let mut default_period = 0;
                client.GetDevicePeriod(Some(&mut default_period), None)?;
                period = Some((default_period * i64::from(rate) / 10_000_000) as u32);
            }
            client.SetEventHandle(wake.0)?;
            let buffer = client.GetBufferSize()?;
            let clock: IAudioClock = client.GetService()?;
            let stream = Self {
                render: client.GetService()?,
                clock_frequency: clock.GetFrequency()? as f64,
                clock,
                rate,
                channels,
                buffer,
                target: (period.unwrap_or(buffer).max(1) * 2).min(buffer),
                first_frame,
                client,
            };
            Ok(stream)
        }
    }

    /// Ask for the shortest period the driver offers and return it in frames.
    ///
    /// # Safety
    /// `format` must come from GetMixFormat.
    unsafe fn start_low_latency(client: &IAudioClient, format: *const WAVEFORMATEX) -> Result<u32> {
        let client: IAudioClient3 = client.cast()?;
        // SAFETY: the out pointers are valid and the format is as promised by the caller.
        unsafe {
            let properties = AudioClientProperties {
                cbSize: size_of::<AudioClientProperties>() as u32,
                bIsOffload: false.into(),
                eCategory: AudioCategory_GameMedia,
                Options: AUDCLNT_STREAMOPTIONS_NONE,
            };
            let _ = client.SetClientProperties(&properties);
            let (mut default, mut fundamental, mut min, mut max) = (0, 0, 0, 0);
            client.GetSharedModeEnginePeriod(format, &mut default, &mut fundamental, &mut min, &mut max)?;
            client.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, format, None)?;
            Ok(min)
        }
    }

    fn fill(&self, mixer: &mut Mixer, scratch: &mut Vec<[f32; 2]>, events: &mut Vec<Event>) -> Result<()> {
        // SAFETY: GetBuffer returns room for `free` frames of `channels` floats.
        unsafe {
            let queued = self.client.GetCurrentPadding()?;
            let free = self.target.saturating_sub(queued).min(self.buffer - queued);
            if free == 0 {
                return Ok(());
            }
            let data = self.render.GetBuffer(free)?;
            let out = std::slice::from_raw_parts_mut(data.cast::<f32>(), free as usize * self.channels);
            scratch.resize(free as usize, [0.0; 2]);
            mixer.mix(scratch, events);
            for (out, frame) in out.chunks_exact_mut(self.channels).zip(scratch.iter()) {
                if let [mono] = out {
                    *mono = (frame[0] + frame[1]) * 0.5;
                } else {
                    out.fill(0.0);
                    out[..2].copy_from_slice(frame);
                }
            }
            self.render.ReleaseBuffer(free, 0)
        }
    }

    fn follow(&self, playhead: &Playhead) -> Result<()> {
        let (mut position, mut counter) = (0, 0);
        // SAFETY: the out pointers are valid.
        unsafe { self.clock.GetPosition(&mut position, Some(&mut counter))? };
        if position > 0 {
            let played = position as f64 / self.clock_frequency * f64::from(self.rate);
            playhead.follow(self.first_frame as f64 + played, counter as f64 / 10_000.0 - clock::origin_ms());
        }
        Ok(())
    }
}

/* ---- Thread ------------------------------------------------------------------------ */

fn drain(links: &Links, mixer: &mut Mixer, events: &mut Vec<Event>) {
    for command in links.commands.try_iter() {
        mixer.apply(command, events);
    }
}

fn play_on(
    stream: &Stream,
    links: &Links,
    mixer: &mut Mixer,
    wake: &EventHandle,
    is_changed: &AtomicBool,
) -> Result<()> {
    let mut events = Vec::with_capacity(64);
    let mut scratch = Vec::new();
    mixer.set_rate(stream.rate, &mut events);
    let latency = f64::from(stream.target) * 1000.0 / f64::from(stream.rate);
    links.playhead.latency_us.store((latency * 1000.0) as u32, Relaxed);
    stream.fill(mixer, &mut scratch, &mut events)?;
    links.playhead.reset(stream.rate, stream.first_frame as f64, clock::now_ms());
    // SAFETY: plain COM call on a live object.
    unsafe { stream.client.Start()? };
    while !links.is_quitting.load(Relaxed) && !is_changed.load(Acquire) {
        for event in events.drain(..) {
            let _ = links.events.send(event);
        }
        // SAFETY: the event handle lives as long as the thread.
        if unsafe { WaitForSingleObject(wake.0, WAIT_MS) } != WAIT_OBJECT_0 {
            return Err(Error::empty());
        }
        drain(links, mixer, &mut events);
        stream.fill(mixer, &mut scratch, &mut events)?;
        stream.follow(&links.playhead)?;
    }
    Ok(())
}

/// Keep time without a device until one may be available again.
fn play_silently(links: &Links, mixer: &mut Mixer, is_changed: &AtomicBool) {
    let mut events = Vec::new();
    let mut scratch = Vec::new();
    mixer.set_rate(SILENT_RATE, &mut events);
    let started = clock::now_ms();
    let first = mixer.frame();
    links.playhead.reset(SILENT_RATE, first as f64, started);
    links.playhead.latency_us.store(0, Relaxed);
    loop {
        let elapsed = clock::now_ms() - started;
        if links.is_quitting.load(Relaxed) || is_changed.load(Acquire) || elapsed > RETRY_MS {
            break;
        }
        drain(links, mixer, &mut events);
        let due = first + (elapsed * f64::from(SILENT_RATE) / 1000.0) as u64;
        scratch.resize(due.saturating_sub(mixer.frame()) as usize, [0.0; 2]);
        mixer.mix(&mut scratch, &mut events);
        for event in events.drain(..) {
            let _ = links.events.send(event);
        }
        std::thread::sleep(Duration::from_millis(SILENT_PERIOD_MS));
    }
}

fn run_with_com(links: &Links) -> Result<()> {
    let wake = Arc::new(EventHandle::new()?);
    let is_changed = Arc::new(AtomicBool::new(false));
    // SAFETY: COM is initialized on this thread, and the watcher is unregistered before it is dropped.
    unsafe {
        let mut task = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task);
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let watcher: IMMNotificationClient = Watcher { changed: is_changed.clone(), wake: wake.clone() }.into();
        let _ = enumerator.RegisterEndpointNotificationCallback(&watcher);
        let mut mixer = Mixer::new(SILENT_RATE);
        while !links.is_quitting.load(Relaxed) {
            is_changed.store(false, Release);
            let is_playing = match Stream::open(&enumerator, &wake, mixer.frame()) {
                Ok(stream) => {
                    links.playhead.is_silent.store(false, Relaxed);
                    play_on(&stream, links, &mut mixer, &wake, &is_changed).is_ok()
                }
                Err(_) => false,
            };
            if !is_playing {
                links.playhead.is_silent.store(true, Relaxed);
                play_silently(links, &mut mixer, &is_changed);
            }
        }
        let _ = enumerator.UnregisterEndpointNotificationCallback(&watcher);
    }
    Ok(())
}

pub fn run(links: Links) {
    // SAFETY: balanced with CoUninitialize on the same thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    if run_with_com(&links).is_err() {
        let is_changed = AtomicBool::new(false);
        let mut mixer = Mixer::new(SILENT_RATE);
        links.playhead.is_silent.store(true, Relaxed);
        while !links.is_quitting.load(Relaxed) {
            play_silently(&links, &mut mixer, &is_changed);
        }
    }
    // SAFETY: as above
    unsafe { CoUninitialize() };
}
