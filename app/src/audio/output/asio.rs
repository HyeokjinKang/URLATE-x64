//! Output through an ASIO driver, which reaches the device without Windows.
//!
//! The interface is that of the ASIO SDK 2.3.4, (c) 2025 Steinberg Media Technologies GmbH, used under the GPLv3.
//! ASIO is a registered trademark of Steinberg Media Technologies GmbH.

use super::encoding::{Encoding, sample_for};
use super::{Apartment, Engine, Mode, State};
use crate::platform::clock;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::{E_FAIL, ERROR_SUCCESS};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSIDFromString, COINIT_APARTMENTTHREADED, CoGetClassObject, IClassFactory,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage,
};
use windows::core::{Error, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result, interface, w};

const DRIVERS: PCWSTR = w!("SOFTWARE\\ASIO");
const DEFAULT_RATE: f64 = 48000.0;
/// Pause between looks at what the driver asks for
const PERIOD_MS: u32 = 50;
/// Without a call for this long, the device is gone
const LOST_MS: f64 = 2000.0;
const VERSION: i32 = 2;

/* ---- Interface --------------------------------------------------------------------- */

const OK: i32 = 0;
const TRUE: i32 = 1;

/// Drivers take their class for the id of the interface, so the one here is never asked for.
#[interface("00000000-0000-0000-0000-000000000000")]
unsafe trait IAsio: IUnknown {
    fn init(&self, window: *mut c_void) -> i32;
    fn get_driver_name(&self, name: *mut u8);
    fn get_driver_version(&self) -> i32;
    fn get_error_message(&self, message: *mut u8);
    fn start(&self) -> i32;
    fn stop(&self) -> i32;
    fn get_channels(&self, inputs: *mut i32, outputs: *mut i32) -> i32;
    fn get_latencies(&self, input: *mut i32, output: *mut i32) -> i32;
    fn get_buffer_size(&self, min: *mut i32, max: *mut i32, preferred: *mut i32, granularity: *mut i32) -> i32;
    fn can_sample_rate(&self, rate: f64) -> i32;
    fn get_sample_rate(&self, rate: *mut f64) -> i32;
    fn set_sample_rate(&self, rate: f64) -> i32;
    fn get_clock_sources(&self, sources: *mut c_void, count: *mut i32) -> i32;
    fn set_clock_source(&self, index: i32) -> i32;
    fn get_sample_position(&self, position: *mut c_void, time: *mut c_void) -> i32;
    fn get_channel_info(&self, info: *mut ChannelInfo) -> i32;
    fn create_buffers(&self, infos: *mut BufferInfo, count: i32, frames: i32, callbacks: *const Callbacks) -> i32;
    fn dispose_buffers(&self) -> i32;
    fn control_panel(&self) -> i32;
    fn future(&self, selector: i32, parameters: *mut c_void) -> i32;
    fn output_ready(&self) -> i32;
}

#[repr(C, packed(4))]
#[derive(Clone, Copy, Default)]
struct ChannelInfo {
    channel: i32,
    is_input: i32,
    is_active: i32,
    group: i32,
    sample_type: i32,
    name: [u8; 32],
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct BufferInfo {
    is_input: i32,
    channel: i32,
    halves: [*mut u8; 2],
}

#[repr(C)]
struct Callbacks {
    switch: unsafe extern "C" fn(i32, i32),
    rate_changed: unsafe extern "C" fn(f64),
    message: unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32,
    switch_with_time: unsafe extern "C" fn(*mut c_void, i32, i32) -> *mut c_void,
}

static CALLBACKS: Callbacks = Callbacks { switch, rate_changed, message, switch_with_time };

fn encoding_of(sample_type: i32) -> Option<Encoding> {
    Some(match sample_type {
        16 => Encoding::I16,
        17 => Encoding::I24,
        18 => Encoding::I32,
        19 => Encoding::F32,
        20 => Encoding::F64,
        24 => Encoding::Low(16),
        25 => Encoding::Low(18),
        26 => Encoding::Low(20),
        27 => Encoding::Low(24),
        _ => return None,
    })
}

fn check(result: i32) -> Result<()> {
    if result == OK { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
}

/* ---- Drivers ----------------------------------------------------------------------- */

struct Key(HKEY);

impl Key {
    fn open() -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the out pointer is valid.
        let result = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, DRIVERS, None, KEY_READ, &mut key) };
        (result == ERROR_SUCCESS).then_some(Self(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key is owned and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn read_wide(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|unit| *unit == 0).next().unwrap_or_default())
}

/// Names of the installed drivers.
pub fn drivers() -> Vec<String> {
    let Some(key) = Key::open() else { return Vec::new() };
    let mut names = Vec::new();
    let mut name = [0; 256];
    // SAFETY: the key is open and the length of the buffer is passed along.
    while unsafe { RegEnumKeyW(key.0, names.len() as u32, Some(&mut name)) } == ERROR_SUCCESS {
        names.push(read_wide(&name));
    }
    names
}

fn load(name: &str) -> Result<IAsio> {
    let key = Key::open().ok_or(Error::from_hresult(E_FAIL))?;
    let mut text = [0u16; 64];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the size of the buffer is passed along, and the text ends with a 0. The driver follows the interface.
    unsafe {
        let out = Some(text.as_mut_ptr().cast());
        RegGetValueW(key.0, &HSTRING::from(name), w!("CLSID"), RRF_RT_REG_SZ, None, out, Some(&mut size)).ok()?;
        let class = CLSIDFromString(PCWSTR(text.as_ptr()))?;
        let factory: IClassFactory = CoGetClassObject(&class, CLSCTX_INPROC_SERVER, None)?;
        let mut driver = null_mut();
        (factory.vtable().CreateInstance)(factory.as_raw(), null_mut(), &class, &mut driver).ok()?;
        if driver.is_null() { Err(Error::from_hresult(E_FAIL)) } else { Ok(IAsio::from_raw(driver)) }
    }
}

/* ---- Callbacks --------------------------------------------------------------------- */

// The callbacks carry no pointer of the caller, so what they work on is kept here.
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static NEEDS_RESET: AtomicBool = AtomicBool::new(false);
static HAS_OTHER_LATENCY: AtomicBool = AtomicBool::new(false);
/// Time of the last call for frames, in the bits of a double
static CALLED_MS: AtomicU64 = AtomicU64::new(0);

struct Session {
    engine: Engine,
    driver: IAsio,
    /// Both halves of the buffer of each channel
    channels: Vec<([*mut u8; 2], Encoding)>,
    frames: usize,
    rate: u32,
    latency: f64,
    is_started: bool,
    /// The driver wants to know when a half is filled
    wants_ready: bool,
}

// SAFETY: the buffers belong to the session until the driver has stopped, and drivers take calls from their own thread.
unsafe impl Send for Session {}

impl Session {
    fn fill(&mut self, half: usize) {
        let now = clock::now_ms();
        let heard = self.engine.mixer.frame() as f64 - self.latency;
        if self.is_started {
            self.engine.playhead.follow(heard, now);
        } else {
            self.engine.playhead.reset(self.rate, heard, now);
            self.is_started = true;
        }
        let count = self.channels.len();
        let frames = self.engine.render(self.frames);
        for (i, (halves, encoding)) in self.channels.iter().enumerate() {
            let size = encoding.size();
            // SAFETY: each half has room for the frames of the buffer.
            let out = unsafe { std::slice::from_raw_parts_mut(halves[half], frames.len() * size) };
            for (out, frame) in out.chunks_exact_mut(size).zip(frames.iter()) {
                encoding.write(sample_for(*frame, i, count), out);
            }
        }
    }
}

fn note_call() {
    CALLED_MS.store(clock::now_ms().to_bits(), Release);
}

unsafe extern "C" fn switch(half: i32, _: i32) {
    note_call();
    // A driver may call again from within a call, which must not wait for itself
    let Ok(mut guard) = SESSION.try_lock() else { return };
    let Some(session) = guard.as_mut() else { return };
    session.fill((half & 1) as usize);
    let ready = session.wants_ready.then(|| session.driver.clone());
    drop(guard);
    // SAFETY: the driver is alive while it calls.
    let is_refused = ready.is_some_and(|driver| unsafe { driver.output_ready() } != OK);
    if let Ok(mut guard) = SESSION.try_lock()
        && let Some(session) = guard.as_mut()
    {
        session.wants_ready &= !is_refused;
        session.engine.report();
    }
}

unsafe extern "C" fn switch_with_time(time: *mut c_void, half: i32, is_direct: i32) -> *mut c_void {
    // SAFETY: as called by the driver.
    unsafe { switch(half, is_direct) };
    time
}

unsafe extern "C" fn rate_changed(rate: f64) {
    let is_same = SESSION.try_lock().is_ok_and(|guard| guard.as_ref().is_none_or(|s| f64::from(s.rate) == rate));
    if !is_same && rate > 0.0 {
        NEEDS_RESET.store(true, Release);
    }
}

unsafe extern "C" fn message(selector: i32, value: i32, _: *mut c_void, _: *mut f64) -> i32 {
    const IS_SUPPORTED: i32 = 1;
    const ENGINE_VERSION: i32 = 2;
    const RESET: i32 = 3;
    const RESYNC: i32 = 5;
    const LATENCIES_CHANGED: i32 = 6;
    match selector {
        IS_SUPPORTED => i32::from(matches!(value, IS_SUPPORTED | ENGINE_VERSION | RESET | RESYNC | LATENCIES_CHANGED)),
        ENGINE_VERSION => VERSION,
        RESET => {
            NEEDS_RESET.store(true, Release);
            TRUE
        }
        RESYNC => TRUE,
        LATENCIES_CHANGED => {
            HAS_OTHER_LATENCY.store(true, Release);
            TRUE
        }
        _ => 0,
    }
}

/* ---- Stream ------------------------------------------------------------------------ */

pub struct Stream {
    driver: IAsio,
    channels: Vec<([*mut u8; 2], Encoding)>,
    frames: usize,
    rate: u32,
    /// Left after the driver is gone
    _apartment: Apartment,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: COM call on a live object. Nothing uses the buffers after the session is over.
        unsafe { self.driver.dispose_buffers() };
    }
}

fn latency_of(driver: &IAsio, frames: usize) -> f64 {
    let (mut input, mut output) = (0, 0);
    // SAFETY: the out pointers are valid.
    let result = unsafe { driver.get_latencies(&mut input, &mut output) };
    if result == OK && output > 0 { f64::from(output) } else { frames as f64 * 2.0 }
}

impl Stream {
    /// Load a driver and prepare its first two outputs.
    pub fn open(name: Option<&str>, window: isize) -> Result<Self> {
        let installed = drivers();
        let name = name.filter(|name| installed.iter().any(|other| other == name));
        let name = name.or(installed.first().map(String::as_str)).ok_or(Error::from_hresult(E_FAIL))?;
        // Most drivers are made for the thread of a window
        let apartment = Apartment::enter(COINIT_APARTMENTTHREADED)?;
        NEEDS_RESET.store(false, Release);
        HAS_OTHER_LATENCY.store(false, Release);
        // SAFETY: calls on a live object in the order that the SDK asks for. The out pointers are valid, and the
        // callbacks live as long as the program.
        unsafe {
            let driver = load(name)?;
            if driver.init(window as *mut c_void) != TRUE {
                return Err(Error::from_hresult(E_FAIL));
            }
            let (mut inputs, mut outputs) = (0, 0);
            check(driver.get_channels(&mut inputs, &mut outputs))?;
            let mut rate = 0.0;
            if driver.get_sample_rate(&mut rate) != OK || rate < 1.0 {
                check(driver.set_sample_rate(DEFAULT_RATE))?;
                rate = DEFAULT_RATE;
            }
            let (mut min, mut max, mut frames, mut granularity) = (0, 0, 0, 0);
            check(driver.get_buffer_size(&mut min, &mut max, &mut frames, &mut granularity))?;
            let mut encodings = Vec::new();
            for channel in 0..outputs.min(2) {
                let mut info = ChannelInfo { channel, ..Default::default() };
                check(driver.get_channel_info(&mut info))?;
                encodings.push(encoding_of(info.sample_type).ok_or(Error::from_hresult(E_FAIL))?);
            }
            if encodings.is_empty() || frames <= 0 {
                return Err(Error::from_hresult(E_FAIL));
            }
            let mut infos: Vec<BufferInfo> = (0..encodings.len() as i32)
                .map(|channel| BufferInfo { is_input: 0, channel, halves: [null_mut(); 2] })
                .collect();
            check(driver.create_buffers(infos.as_mut_ptr(), infos.len() as i32, frames, &CALLBACKS))?;
            let frames = frames as usize;
            let channels = infos.iter().map(|info| info.halves).zip(encodings).collect();
            let stream = Self { driver, channels, frames, rate: rate.round() as u32, _apartment: apartment };
            for (halves, encoding) in &stream.channels {
                for half in halves {
                    if half.is_null() {
                        return Err(Error::from_hresult(E_FAIL));
                    }
                    half.write_bytes(0, frames * encoding.size());
                }
            }
            Ok(stream)
        }
    }

    /// Play until the output is to be opened again. Returns the engine and whether the device was lost.
    pub fn play(self, mut engine: Engine) -> (Engine, bool) {
        let control = engine.control.clone();
        let latency = latency_of(&self.driver, self.frames);
        engine.begin(State::On(Mode::Asio), self.rate, latency);
        engine.playhead.reset(self.rate, engine.mixer.frame() as f64 - latency, clock::now_ms());
        *SESSION.lock().unwrap_or_else(PoisonError::into_inner) = Some(Session {
            engine,
            driver: self.driver.clone(),
            channels: self.channels.clone(),
            frames: self.frames,
            rate: self.rate,
            latency,
            is_started: false,
            wants_ready: true,
        });
        // SAFETY: calls on a live object, whose buffers were created.
        let mut is_lost = unsafe { self.driver.start() } != OK;
        note_call();
        while !is_lost && !control.is_over() && !NEEDS_RESET.load(Acquire) {
            // SAFETY: the event handle lives as long as the control.
            unsafe { MsgWaitForMultipleObjects(Some(&[control.wake.0]), false, PERIOD_MS, QS_ALLINPUT) };
            dispatch_messages();
            if control.wants_panel.swap(false, Acquire) {
                // SAFETY: call on a live object.
                unsafe { self.driver.control_panel() };
                note_call();
            }
            if HAS_OTHER_LATENCY.swap(false, Acquire) {
                let latency = latency_of(&self.driver, self.frames);
                if let Some(session) = SESSION.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
                    session.latency = latency;
                    session.engine.playhead.set_latency(latency, self.rate);
                }
            }
            is_lost = clock::now_ms() - f64::from_bits(CALLED_MS.load(Acquire)) > LOST_MS;
        }
        // SAFETY: as above
        unsafe { self.driver.stop() };
        let session = SESSION.lock().unwrap_or_else(PoisonError::into_inner).take();
        let is_lost = is_lost && !NEEDS_RESET.load(Acquire);
        (session.expect("the session stays until here").engine, is_lost)
    }
}

/// Drivers and their dialogs may use windows of this thread.
fn dispatch_messages() {
    let mut message = MSG::default();
    // SAFETY: the structure lives through the calls.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_are_laid_out_like_those_of_the_sdk() {
        assert_eq!(size_of::<ChannelInfo>(), 52);
        assert_eq!(size_of::<BufferInfo>(), 24);
        assert_eq!(size_of::<Callbacks>(), 32);
    }

    #[test]
    fn answers_the_driver() {
        // SAFETY: the selectors used here take no pointers.
        let ask = |selector, value| unsafe { message(selector, value, null_mut(), null_mut()) };
        assert_eq!(ask(2, 0), VERSION);
        assert_eq!((ask(1, 3), ask(1, 7)), (1, 0));
        assert_eq!(ask(7, 0), 0);
    }

    #[test]
    fn reads_names() {
        assert_eq!(read_wide(&[70, 76, 0, 88]), "FL");
    }
}
