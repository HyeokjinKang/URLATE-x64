//! State shared by the screens and the loop that runs them.

use crate::args::Args;
use crate::audio::{Audio, Group};
use crate::gfx::device::{Device, Driver};
use crate::gfx::{Canvas, Fonts};
use crate::lang::{Lang, Language};
use crate::net::client::{Client, Task};
use crate::platform::clock;
use crate::platform::storage::Storage;
use crate::platform::window::{Capture, Input, Pointer, Remote, Stamped};
use crate::script::{Command, Script};
use crate::settings::{self, Settings};
use crate::sounds::Sounds;
use crate::ui::art::Art;
use crate::ui::pointer::Ui;
use crate::ui::toast::Toasts;
use crate::ui::volume::VolumePill;
use std::path::PathBuf;
use crate::{keys, screens};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::WaitForMultipleObjects;

const SETTINGS_FILE: &str = "settings.json";
const DEVICE_FILE: &str = "device.json";
const SELECT_FILE: &str = "select.json";
const SAVE_DELAY_MS: f64 = 1000.0;
/// Shortest time between frames without vertical sync
const FRAME_LIMIT_MS: f64 = 1.0;
const FPS_INTERVAL_MS: f64 = 500.0;

pub trait Screen {
    /// Input as soon as it arrives. Menus read it from `Game::ui` instead.
    fn on_input(&mut self, _game: &mut Game, _input: &Stamped) {}

    /// Draw a frame, and return the screen that follows when this one is over.
    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>>;
}

/// Lengths of the style sheets in px of the window.
#[derive(Debug, Clone, Copy, Default)]
pub struct Units {
    pub w: f32,
    pub h: f32,
}

impl Units {
    pub fn vw(self, value: f32) -> f32 {
        self.w / 100.0 * value
    }

    pub fn vh(self, value: f32) -> f32 {
        self.h / 100.0 * value
    }

    /// CSS px on a screen 1080 px high
    pub fn px(self, value: f32) -> f32 {
        self.h / 1080.0 * value
    }
}

pub struct Game {
    pub now: f64,
    pub w: f32,
    pub h: f32,
    pub u: Units,
    pub canvas: Canvas,
    pub fonts: Fonts,
    pub art: Art,
    pub audio: Audio,
    pub sounds: Sounds,
    pub ui: Ui,
    pub lang: Lang,
    pub client: Client,
    pub settings: Settings,
    pub device: settings::Device,
    pub select: settings::Select,
    pub toasts: Toasts,
    pub volume: VolumePill,
    pub capture: Capture,
    pub pointer: Pointer,
    pub fps: u32,
    pub is_quitting: bool,
    save_at: Option<f64>,
    remote: Remote,
}

impl Game {
    pub fn storage(&self) -> &Storage {
        &self.client.link().storage
    }

    pub fn is_fullscreen(&self) -> bool {
        self.remote.is_fullscreen()
    }

    pub fn toggle_fullscreen(&mut self) {
        self.remote.toggle_fullscreen();
    }

    pub fn use_language(&mut self, language: Language) {
        self.lang = Lang::new(language);
        self.device.language = Some(language.code().to_owned());
        self.save_soon();
    }

    /// Give the volumes of the settings to the mixer.
    pub fn apply_volume(&self) {
        let volume = &self.settings.sound.volume;
        self.audio.set_master_gain(volume.master as f32);
        self.audio.set_group_gain(Group::Song, volume.music as f32);
        self.audio.set_group_gain(Group::Hit, volume.hit_sound as f32);
        self.audio.set_group_gain(Group::Effect, volume.effect as f32);
    }

    pub fn save_soon(&mut self) {
        self.save_at = Some(self.now + SAVE_DELAY_MS);
    }

    pub fn save(&mut self) {
        self.save_at = None;
        self.device.is_fullscreen = self.remote.is_fullscreen();
        let storage = self.storage();
        storage.save(SETTINGS_FILE, &self.settings);
        storage.save(DEVICE_FILE, &self.device);
        storage.save(SELECT_FILE, &self.select);
    }

    /// Turn the master volume by one notch and show it.
    pub fn step_volume(&mut self, is_up: bool) {
        let volume = &mut self.settings.sound.volume.master;
        *volume = self.volume.step(self.now, *volume, is_up);
        self.apply_volume();
        self.save_soon();
    }

    /// What lies above every screen.
    fn draw_overlays(&mut self) {
        let size = (self.w, self.h);
        let label = self.lang.get("volume").to_owned();
        let volume = self.settings.sound.volume.master;
        let changed = self.volume.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, &label, volume, size);
        if let Some(volume) = changed {
            self.settings.sound.volume.master = volume;
            self.apply_volume();
            self.save_soon();
        }
        self.toasts.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, size);
    }
}

/* ---- Loop --------------------------------------------------------------------- */

struct App {
    game: Game,
    screen: Box<dyn Screen>,
    device: Device,
    device_id: u64,
    driver: Driver,
    script: Script,
    size: (u32, u32),
    last_frame_ms: f64,
    frames: u32,
    frames_since: f64,
    has_shown: bool,
    /// File for a picture of the next frame
    shot: Option<PathBuf>,
}

/// What is read before the window opens.
pub struct Start {
    pub args: Args,
    pub storage: Storage,
    pub device: settings::Device,
}

impl Start {
    pub fn new(mut args: Args) -> Self {
        let storage = Storage::open(args.data.take());
        let device = storage.load(DEVICE_FILE).unwrap_or_default();
        Self { args, storage, device }
    }
}

pub fn run(remote: Remote, start: Start) {
    // SAFETY: paired with timeEndPeriod below.
    unsafe { timeBeginPeriod(1) };
    match App::new(remote, start) {
        Ok(mut app) => app.run(),
        Err(message) => crate::platform::alert(&message),
    }
    // SAFETY: as above
    unsafe { timeEndPeriod(1) };
}

impl App {
    fn new(remote: Remote, start: Start) -> Result<Self, String> {
        let Start { args, storage, device: local } = start;
        let driver = if args.is_warp { Driver::Warp } else { Driver::Hardware };
        let size = remote.client_size();
        let device = Device::new(Some(remote.hwnd()), size.0, size.1, driver, 1)
            .map_err(|error| format!("Direct3D 11 is not available.\n{error}"))?;

        let settings = storage.load(SETTINGS_FILE).unwrap_or_default();
        let select = storage.load(SELECT_FILE).unwrap_or_default();
        let language = args
            .language
            .or_else(|| local.language.as_deref().and_then(Language::from_code))
            .unwrap_or_else(Language::of_system);
        let client = Client::new(args.addresses, storage).map_err(|error| error.to_string())?;
        client.send(|link| link.storage.trim_cache());

        let game = Game {
            now: clock::now_ms(),
            w: size.0 as f32,
            h: size.1 as f32,
            u: Units { w: size.0 as f32, h: size.1 as f32 },
            canvas: Canvas::default(),
            fonts: Fonts::new(),
            art: Art::new(),
            audio: Audio::new(),
            sounds: Sounds::new(),
            ui: Ui::default(),
            lang: Lang::new(language),
            client,
            settings,
            device: local,
            select,
            toasts: Toasts::default(),
            volume: VolumePill::default(),
            capture: Capture::None,
            pointer: Pointer::Arrow,
            fps: 0,
            is_quitting: false,
            save_at: None,
            remote,
        };
        game.apply_volume();
        Ok(Self {
            screen: screens::first(&game),
            game,
            device,
            device_id: 1,
            driver,
            script: args.script.and_then(|path| Script::read(&path)).unwrap_or_default(),
            size,
            last_frame_ms: 0.0,
            frames: 0,
            frames_since: 0.0,
            has_shown: false,
            shot: None,
        })
    }

    fn run(&mut self) {
        while !self.game.is_quitting {
            let is_frame_due = self.wait();
            self.game.now = clock::now_ms();
            self.take_input();
            self.game.audio.update();
            if is_frame_due {
                self.frame();
            }
        }
        self.game.save();
    }

    /// Sleep until there is input or room for a frame. Returns whether it is the latter.
    fn wait(&mut self) -> bool {
        let wake = self.game.remote.wake_handle();
        if self.has_shown && self.game.remote.is_minimized() {
            wait_for(&[wake], 50);
            return false;
        }
        let since = clock::now_ms() - self.last_frame_ms;
        if !self.game.device.vsync && since < FRAME_LIMIT_MS {
            wait_for(&[wake], 1);
            return false;
        }
        match self.device.frame_handle() {
            Some(frame) => wait_for(&[frame, wake], 100) != Some(1),
            None => true,
        }
    }

    fn take_input(&mut self) {
        let inputs: Vec<Stamped> = self.game.remote.inputs().collect();
        for input in inputs {
            self.on_input(&input);
        }
        while let Some(command) = self.script.next(self.game.now) {
            let at_ms = self.game.now;
            match command {
                Command::Input(input) => self.on_input(&Stamped { at_ms, input }),
                Command::At(x, y) => {
                    let input = Input::Pointer { x: x * self.game.w, y: y * self.game.h };
                    self.on_input(&Stamped { at_ms, input });
                }
                Command::Shot(path) => {
                    self.shot = Some(path);
                    self.frame();
                }
                Command::Stats => println!(
                    "{} fps on {}, audio {} at {:.1} ms",
                    self.game.fps,
                    self.device.adapter,
                    if self.game.audio.is_silent() { "off" } else { "on" },
                    self.game.audio.latency_ms(),
                ),
                Command::Quit => self.game.is_quitting = true,
                Command::Wait(_) => {}
            }
        }
    }

    fn on_input(&mut self, stamped: &Stamped) {
        match stamped.input {
            Input::Close => self.game.is_quitting = true,
            Input::Resize { width, height } => self.size = (width, height),
            Input::Key { vk: keys::SHIFT, is_down, .. } => self.game.ui.is_shift_down = is_down,
            Input::Focus(false) => self.game.ui.is_shift_down = false,
            _ => {}
        }
        self.game.ui.on_input(&stamped.input);
        self.screen.on_input(&mut self.game, stamped);
    }

    fn frame(&mut self) {
        let game = &mut self.game;
        if self.size != self.device.size() && self.device.resize(self.size.0, self.size.1).is_err() {
            return self.recreate_device();
        }
        (game.w, game.h) = (self.size.0 as f32, self.size.1 as f32);
        game.u = Units { w: game.w, h: game.h };
        game.now = clock::now_ms();
        self.last_frame_ms = game.now;
        self.frames += 1;
        let elapsed = game.now - self.frames_since;
        if elapsed >= FPS_INTERVAL_MS {
            if elapsed < FPS_INTERVAL_MS * 4.0 {
                game.fps = (f64::from(self.frames) * 1000.0 / elapsed).round() as u32;
            }
            self.frames = 0;
            self.frames_since = game.now;
        }

        game.canvas.begin();
        game.fonts.begin();
        game.ui.begin(game.now);
        game.pointer = Pointer::Arrow;
        game.capture = Capture::None;
        let next = self.screen.frame(game);
        game.draw_overlays();
        if game.pointer == Pointer::Arrow && game.ui.wants_hand() {
            game.pointer = Pointer::Hand;
        }
        if game.capture != Capture::None {
            game.ui.pointer = None;
        }
        game.remote.set_capture(game.capture);
        game.remote.set_pointer(game.pointer);
        game.ui.end();
        if game.save_at.is_some_and(|at| game.now >= at) {
            game.save();
        }

        let is_drawn = self.device.draw(&mut game.canvas, &mut game.fonts, [0.0, 0.0, 0.0, 1.0]).is_ok();
        if let Some(path) = self.shot.take()
            && let Ok(image) = self.device.read_back()
        {
            let _ = image.save(path);
        }
        if !is_drawn || self.device.present(game.device.vsync).is_err() {
            self.recreate_device();
        } else if !self.has_shown {
            self.has_shown = true;
            self.game.remote.show();
        }
        if let Some(next) = next {
            self.screen = next;
        }
    }

    /// The graphics driver was reset or replaced.
    fn recreate_device(&mut self) {
        self.device_id += 1;
        let window = self.game.remote.hwnd();
        match Device::new(Some(window), self.size.0, self.size.1, self.driver, self.device_id) {
            Ok(device) => self.device = device,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

/// Index of the handle that was signaled.
fn wait_for(handles: &[HANDLE], timeout_ms: u32) -> Option<usize> {
    // SAFETY: the handles are open.
    let result = unsafe { WaitForMultipleObjects(handles, false, timeout_ms) };
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    (index < handles.len()).then_some(index)
}

/// A request whose result a screen waits for.
pub type Pending<T> = Task<Result<T, crate::net::http::NetError>>;
