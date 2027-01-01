//! Output through Windows, shared with other programs or not.

use super::encoding::{Encoding, sample_for};
use super::{Apartment, Control, Engine, EventHandle, Mode, State};
use crate::platform::clock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::*};
use windows::Win32::Foundation::{PROPERTYKEY, S_OK, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::Storage::EnhancedStorage::PKEY_Devices_AudioDevice_RawProcessingSupported;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoTaskMemFree, STGM_READ, StructuredStorage::PROPVARIANT,
};
use windows::Win32::System::Threading::{ResetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::{VT_BLOB, VT_BOOL};
use windows::core::{Error, Interface, PCWSTR, Result, implement};

/// 100 ns units in a second
const SECOND: i64 = 10_000_000;
const REQUESTED_BUFFER: i64 = SECOND / 50;
const WAIT_MS: u32 = 500;
/// Time after which a device has to have asked for most of what it played
const TRIAL_MS: f64 = 500.0;
const TRIAL_SHARE: f64 = 0.8;
/// Tried after the rate that Windows uses for the device
const RATES: [u32; 2] = [48000, 44100];

/* ---- Formats ----------------------------------------------------------------------- */

#[derive(Clone, Copy)]
struct Format {
    wave: WAVEFORMATEXTENSIBLE,
    encoding: Encoding,
}

impl Format {
    /// # Safety
    /// `wave` must point to a whole format, which is an extensible one when its tag says so.
    unsafe fn read(wave: *const WAVEFORMATEX) -> Option<Self> {
        // SAFETY: as promised by the caller. The structures are packed.
        let (wave, subtype) = unsafe {
            let plain = wave.read_unaligned();
            match u32::from(plain.wFormatTag) {
                WAVE_FORMAT_EXTENSIBLE => {
                    let wave = wave.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned();
                    (wave, wave.SubFormat)
                }
                tag => {
                    let wave = WAVEFORMATEXTENSIBLE { Format: plain, ..Default::default() };
                    let subtype = match tag {
                        WAVE_FORMAT_PCM => KSDATAFORMAT_SUBTYPE_PCM,
                        WAVE_FORMAT_IEEE_FLOAT => KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
                        _ => return None,
                    };
                    (wave, subtype)
                }
            }
        };
        let encoding = match (subtype, wave.Format.wBitsPerSample) {
            (KSDATAFORMAT_SUBTYPE_PCM, 16) => Encoding::I16,
            (KSDATAFORMAT_SUBTYPE_PCM, 24) => Encoding::I24,
            (KSDATAFORMAT_SUBTYPE_PCM, 32) => Encoding::I32,
            (KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, 32) => Encoding::F32,
            _ => return None,
        };
        (wave.Format.nChannels > 0 && wave.Format.nSamplesPerSec > 0).then_some(Self { wave, encoding })
    }

    /// The same channels with other samples.
    fn with(&self, rate: u32, encoding: Encoding, valid_bits: u16) -> Self {
        let mut wave = self.wave;
        let block = self.channels() * encoding.size();
        wave.Format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: wave.Format.nChannels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * block as u32,
            nBlockAlign: block as u16,
            wBitsPerSample: encoding.size() as u16 * 8,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        };
        wave.Samples.wValidBitsPerSample = valid_bits;
        wave.SubFormat =
            if encoding == Encoding::F32 { KSDATAFORMAT_SUBTYPE_IEEE_FLOAT } else { KSDATAFORMAT_SUBTYPE_PCM };
        Self { wave, encoding }
    }

    fn rate(&self) -> u32 {
        self.wave.Format.nSamplesPerSec
    }

    fn channels(&self) -> usize {
        usize::from(self.wave.Format.nChannels)
    }

    fn as_ptr(&self) -> *const WAVEFORMATEX {
        (&raw const self.wave).cast()
    }
}

fn property(device: &IMMDevice, key: &PROPERTYKEY) -> Result<PROPVARIANT> {
    // SAFETY: COM calls on live objects.
    unsafe { device.OpenPropertyStore(STGM_READ)?.GetValue(key) }
}

fn takes_raw(device: &IMMDevice) -> bool {
    property(device, &PKEY_Devices_AudioDevice_RawProcessingSupported).is_ok_and(|value| {
        // SAFETY: the tag tells which field is set.
        value.vt() == VT_BOOL && unsafe { value.Anonymous.Anonymous.Anonymous.boolVal }.as_bool()
    })
}

/// What Windows sends to the device, in shared mode after mixing.
fn device_format(device: &IMMDevice) -> Option<Format> {
    let value = property(device, &PKEY_AudioEngine_DeviceFormat).ok()?;
    if value.vt() != VT_BLOB {
        return None;
    }
    // SAFETY: the tag tells which field is set, and the size is checked before reading.
    unsafe {
        let blob = value.Anonymous.Anonymous.Anonymous.blob;
        let is_whole = blob.cbSize as usize >= size_of::<WAVEFORMATEXTENSIBLE>();
        if is_whole { Format::read(blob.pBlobData.cast()) } else { None }
    }
}

/// Formats to offer a device that takes no help from Windows, the best guess first.
fn candidates(own: Format) -> Vec<Format> {
    let mut formats = vec![own];
    for rate in [own.rate()].into_iter().chain(RATES.into_iter().filter(|rate| *rate != own.rate())) {
        for (encoding, bits) in
            [(Encoding::I32, 32), (Encoding::I32, 24), (Encoding::I24, 24), (Encoding::I16, 16), (Encoding::F32, 32)]
        {
            formats.push(own.with(rate, encoding, bits));
        }
    }
    formats
}

/* ---- Watchers ---------------------------------------------------------------------- */

/// Wakes the audio thread when the default device changes.
#[implement(IMMNotificationClient)]
struct DeviceWatcher(Arc<Control>);

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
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
            self.0.reopen();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatcher(Arc<AtomicBool>);

impl IAudioEndpointVolumeCallback_Impl for VolumeWatcher_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.0.store(true, Release);
        Ok(())
    }
}

/// Volume of Windows for a device without a volume of its own. Windows applies it while mixing, which an exclusive
/// stream goes around, so that it would be played at full volume.
struct Volume {
    endpoint: IAudioEndpointVolume,
    watcher: IAudioEndpointVolumeCallback,
    is_changed: Arc<AtomicBool>,
    gain: f32,
}

impl Volume {
    fn open(device: &IMMDevice) -> Result<Option<Self>> {
        // SAFETY: COM calls on live objects. The watcher is unregistered before it is dropped.
        unsafe {
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            if endpoint.QueryHardwareSupport()? & ENDPOINT_HARDWARE_SUPPORT_VOLUME != 0 {
                return Ok(None);
            }
            let is_changed = Arc::new(AtomicBool::new(false));
            let watcher: IAudioEndpointVolumeCallback = VolumeWatcher(is_changed.clone()).into();
            endpoint.RegisterControlChangeNotify(&watcher)?;
            let mut volume = Self { endpoint, watcher, is_changed, gain: 0.0 };
            volume.gain = volume.read()?;
            Ok(Some(volume))
        }
    }

    fn read(&self) -> Result<f32> {
        // SAFETY: COM calls on a live object.
        unsafe {
            let is_muted = self.endpoint.GetMute()?.as_bool();
            let level = self.endpoint.GetMasterVolumeLevel()?;
            Ok(if is_muted { 0.0 } else { 10f32.powf(level / 20.0) })
        }
    }

    fn apply(&mut self, frames: &mut [[f32; 2]]) {
        let from = self.gain;
        if self.is_changed.swap(false, Acquire) {
            self.gain = self.read().unwrap_or(from);
        }
        let step = (self.gain - from) / frames.len().max(1) as f32;
        for (i, frame) in frames.iter_mut().enumerate() {
            let gain = from + step * (i + 1) as f32;
            *frame = frame.map(|sample| sample * gain);
        }
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        // SAFETY: COM call on live objects.
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.watcher);
        }
    }
}

/* ---- Stream ------------------------------------------------------------------------ */

/// Ways to open a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    Shared,
    Raw,
    Exclusive {
        /// With the shortest period that the device claims to take
        is_short: bool,
    },
}

/// Ways to try for a mode, one after the other.
fn plans(mode: Mode) -> &'static [Plan] {
    match mode {
        Mode::Exclusive => &[Plan::Exclusive { is_short: true }, Plan::Exclusive { is_short: false }, Plan::Shared],
        Mode::Raw => &[Plan::Raw, Plan::Shared],
        Mode::Shared | Mode::Asio => &[Plan::Shared],
    }
}

enum End {
    Over,
    /// The device plays more than it asks for
    Starved,
}

struct Stream {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    clock_frequency: f64,
    mode: Mode,
    format: Format,
    buffer: u32,
    /// Frames kept queued in the device buffer
    target: u32,
    volume: Option<Volume>,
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

fn activate(device: &IMMDevice) -> Result<IAudioClient> {
    // SAFETY: COM call on a live object.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

fn mix_format(client: &IAudioClient) -> Result<Format> {
    // SAFETY: GetMixFormat returns a whole format, which is freed after it was copied.
    unsafe {
        let wave = client.GetMixFormat()?;
        let format = Format::read(wave);
        CoTaskMemFree(Some(wave.cast()));
        format.ok_or(Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT))
    }
}

/// Say what the stream is for. The device only takes it before it is asked for its format.
fn introduce(client: &IAudioClient, is_raw: bool) -> Result<()> {
    let properties = AudioClientProperties {
        cbSize: size_of::<AudioClientProperties>() as u32,
        bIsOffload: false.into(),
        eCategory: AudioCategory_GameMedia,
        Options: if is_raw { AUDCLNT_STREAMOPTIONS_RAW } else { AUDCLNT_STREAMOPTIONS_NONE },
    };
    // SAFETY: the structure lives through the call.
    unsafe { client.cast::<IAudioClient2>()?.SetClientProperties(&properties) }
}

/// Ask for the shortest period the driver offers and return it in frames.
fn start_low_latency(client: &IAudioClient, format: &Format) -> Result<u32> {
    let client: IAudioClient3 = client.cast()?;
    let (mut default, mut fundamental, mut min, mut max) = (0, 0, 0, 0);
    // SAFETY: the format and the out pointers live through the calls.
    unsafe {
        client.GetSharedModeEnginePeriod(format.as_ptr(), &mut default, &mut fundamental, &mut min, &mut max)?;
        client.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, format.as_ptr(), None)?;
    }
    Ok(min)
}

/// Take the device for the game alone. Returns the length of its two buffers in frames as well.
fn take_device(device: &IMMDevice, is_short: bool) -> Result<(IAudioClient, Format, u32)> {
    let own = device_format(device).map_or_else(|| mix_format(&activate(device)?), Ok)?;
    let mut refusal = Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT);
    for format in candidates(own) {
        let client = activate(device)?;
        let (mut default, mut min) = (0, 0);
        // SAFETY: COM calls on a live object. The format and the out pointers live through them.
        unsafe {
            if client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, format.as_ptr(), None) != S_OK {
                continue;
            }
            client.GetDevicePeriod(Some(&mut default), Some(&mut min))?;
        }
        match start_exclusive(device, &format, if is_short { min } else { default }) {
            Ok((client, buffer)) => return Ok((client, format, buffer)),
            Err(error) => refusal = error,
        }
    }
    Err(refusal)
}

fn start_exclusive(device: &IMMDevice, format: &Format, period: i64) -> Result<(IAudioClient, u32)> {
    // SAFETY: COM calls on live objects. The format lives through them.
    unsafe {
        let start = |period| {
            let client = activate(device)?;
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            let result = client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, flags, period, period, format.as_ptr(), None);
            Ok::<_, Error>((client, result))
        };
        let (mut client, mut result) = start(period)?;
        if result.as_ref().is_err_and(|error| error.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {
            // The size is the next one that the device takes
            let rate = i64::from(format.rate());
            let period = (i64::from(client.GetBufferSize()?) * SECOND + rate / 2) / rate;
            drop(client);
            (client, result) = start(period)?;
        }
        result?;
        let buffer = client.GetBufferSize()?;
        Ok((client, buffer))
    }
}

impl Stream {
    fn open(device: &IMMDevice, plan: Plan, wake: &EventHandle, first_frame: u64) -> Result<Self> {
        match plan {
            Plan::Shared => Self::open_shared(device, wake, first_frame),
            Plan::Raw if takes_raw(device) => Self::open_raw(device, wake, first_frame),
            Plan::Raw => Err(Error::from_hresult(AUDCLNT_E_RAW_MODE_UNSUPPORTED)),
            Plan::Exclusive { is_short } => Self::open_exclusive(device, is_short, wake, first_frame),
        }
    }

    fn open_exclusive(device: &IMMDevice, is_short: bool, wake: &EventHandle, first_frame: u64) -> Result<Self> {
        let volume = Volume::open(device)?;
        let (client, format, buffer) = take_device(device, is_short)?;
        let mut stream = Self::new(client, Mode::Exclusive, format, buffer, wake, first_frame)?;
        stream.volume = volume;
        Ok(stream)
    }

    fn open_raw(device: &IMMDevice, wake: &EventHandle, first_frame: u64) -> Result<Self> {
        let client = activate(device)?;
        introduce(&client, true)?;
        let format = mix_format(&client)?;
        let period = start_low_latency(&client, &format)?;
        Self::new(client, Mode::Raw, format, period, wake, first_frame)
    }

    fn open_shared(device: &IMMDevice, wake: &EventHandle, first_frame: u64) -> Result<Self> {
        let client = activate(device)?;
        let _ = introduce(&client, false);
        let format = mix_format(&client)?;
        if let Ok(period) = start_low_latency(&client, &format) {
            return Self::new(client, Mode::Shared, format, period, wake, first_frame);
        }
        let client = activate(device)?;
        let mut period = 0;
        // SAFETY: COM calls on a live object. The format and the out pointer live through them.
        unsafe {
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, REQUESTED_BUFFER, 0, format.as_ptr(), None)?;
            client.GetDevicePeriod(Some(&mut period), None)?;
        }
        let period = (period * i64::from(format.rate()) / SECOND) as u32;
        Self::new(client, Mode::Shared, format, period, wake, first_frame)
    }

    fn new(
        client: IAudioClient,
        mode: Mode,
        format: Format,
        period: u32,
        wake: &EventHandle,
        first_frame: u64,
    ) -> Result<Self> {
        // SAFETY: COM calls on an initialized client. The event outlives the stream.
        unsafe {
            // A wake-up from before would count as an empty buffer
            ResetEvent(wake.0)?;
            client.SetEventHandle(wake.0)?;
            let buffer = client.GetBufferSize()?;
            let clock: IAudioClock = client.GetService()?;
            Ok(Self {
                render: client.GetService()?,
                clock_frequency: clock.GetFrequency()? as f64,
                clock,
                mode,
                format,
                buffer,
                target: (period.max(1) * 2).min(buffer),
                volume: None,
                first_frame,
                client,
            })
        }
    }

    fn fill(&mut self, engine: &mut Engine) -> Result<()> {
        let (channels, size) = (self.format.channels(), self.format.encoding.size());
        // SAFETY: GetBuffer returns room for `free` frames in the format of the stream.
        unsafe {
            let free = if self.mode == Mode::Exclusive {
                self.buffer
            } else {
                let queued = self.client.GetCurrentPadding()?;
                self.target.saturating_sub(queued).min(self.buffer - queued)
            };
            if free == 0 {
                return Ok(());
            }
            let data = self.render.GetBuffer(free)?;
            let out = std::slice::from_raw_parts_mut(data, free as usize * channels * size);
            let frames = engine.render(free as usize);
            if let Some(volume) = &mut self.volume {
                volume.apply(frames);
            }
            for (out, frame) in out.chunks_exact_mut(channels * size).zip(frames) {
                for (i, out) in out.chunks_exact_mut(size).enumerate() {
                    self.format.encoding.write(sample_for(*frame, i, channels), out);
                }
            }
            self.render.ReleaseBuffer(free, 0)
        }
    }

    fn follow(&self, engine: &Engine) -> Result<()> {
        let (mut position, mut counter) = (0, 0);
        // SAFETY: the out pointers are valid.
        unsafe { self.clock.GetPosition(&mut position, Some(&mut counter))? };
        if position > 0 {
            let played = position as f64 / self.clock_frequency * f64::from(self.format.rate());
            let wall_ms = counter as f64 / 10_000.0 - clock::origin_ms();
            engine.playhead.follow(self.first_frame as f64 + played, wall_ms);
            let latency = engine.mixer.frame() as f64 - engine.playhead.frame_at(clock::now_ms());
            engine.playhead.follow_latency(latency, self.format.rate());
        }
        Ok(())
    }

    fn play(&mut self, engine: &mut Engine) -> Result<End> {
        let control = engine.control.clone();
        let rate = self.format.rate();
        // An exclusive stream has a second buffer, which is played meanwhile
        let queued = if self.mode == Mode::Exclusive { self.buffer * 2 } else { self.target };
        engine.begin(State::On(self.mode), rate, f64::from(queued));
        self.fill(engine)?;
        let started = clock::now_ms();
        engine.playhead.reset(rate, self.first_frame as f64, started);
        // SAFETY: plain COM call on a live object.
        unsafe { self.client.Start()? };
        let mut is_trial = self.mode == Mode::Exclusive;
        loop {
            engine.report();
            // SAFETY: the event handle lives as long as the control.
            let woken = unsafe { WaitForSingleObject(control.wake.0, WAIT_MS) };
            if control.is_over() {
                return Ok(End::Over);
            }
            if woken != WAIT_OBJECT_0 {
                return Err(Error::empty());
            }
            self.fill(engine)?;
            self.follow(engine)?;
            let elapsed = clock::now_ms() - started;
            if is_trial && elapsed >= TRIAL_MS {
                is_trial = false;
                let mixed = (engine.mixer.frame() - self.first_frame) as f64;
                if mixed < elapsed * f64::from(rate) / 1000.0 * TRIAL_SHARE {
                    return Ok(End::Starved);
                }
            }
        }
    }
}

/// Play on the default device until the output is to be opened again, shared when it does not take the mode.
pub fn play(engine: &mut Engine, mode: Mode) -> Result<()> {
    let _apartment = Apartment::enter(COINIT_MULTITHREADED)?;
    let control = engine.control.clone();
    // SAFETY: COM is initialized on this thread, and the watcher is unregistered before it is dropped.
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let watcher: IMMNotificationClient = DeviceWatcher(control.clone()).into();
        let _ = enumerator.RegisterEndpointNotificationCallback(&watcher);
        let result = play_on_default(&enumerator, engine, mode);
        let _ = enumerator.UnregisterEndpointNotificationCallback(&watcher);
        result
    }
}

fn play_on_default(enumerator: &IMMDeviceEnumerator, engine: &mut Engine, mode: Mode) -> Result<()> {
    // SAFETY: COM call on a live object.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole)? };
    let control = engine.control.clone();
    let mut refusal = Error::empty();
    for plan in plans(mode) {
        match Stream::open(&device, *plan, &control.wake, engine.mixer.frame()) {
            Ok(mut stream) => {
                if let End::Over = stream.play(engine)? {
                    return Ok(());
                }
            }
            Err(error) => refusal = error,
        }
    }
    Err(refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Format {
        let mut wave = WAVEFORMATEXTENSIBLE::default();
        wave.Format.nChannels = 2;
        wave.Format.nSamplesPerSec = 96000;
        Format { wave, encoding: Encoding::I16 }.with(96000, Encoding::I16, 16)
    }

    #[test]
    fn reads_what_it_writes() {
        for format in candidates(own()) {
            // SAFETY: the format is whole.
            let read = unsafe { Format::read(format.as_ptr()) }.unwrap();
            assert_eq!(read.encoding, format.encoding);
            assert_eq!((read.rate(), read.channels()), (format.rate(), 2));
            let (block, bytes) = (read.wave.Format.nBlockAlign, read.wave.Format.nAvgBytesPerSec);
            assert_eq!(usize::from(block), 2 * format.encoding.size());
            assert_eq!(bytes, format.rate() * u32::from(block));
        }
    }

    #[test]
    fn offers_the_rate_of_the_device_first() {
        let rates: Vec<u32> = candidates(own()).iter().map(Format::rate).collect();
        assert_eq!(rates.len(), 16);
        assert!(rates[..6].iter().all(|rate| *rate == 96000));
        assert_eq!((rates[6], rates[11]), (48000, 44100));
    }
}
