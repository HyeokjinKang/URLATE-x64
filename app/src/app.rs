//! State shared by the screens and the loop that runs them.

use crate::account::{Account, News};
use crate::args::Args;
use crate::audio::{Audio, Group, Output};
use crate::gfx::device::{Device, Driver};
use crate::gfx::{Canvas, Color, Fonts, Rect, Style};
use crate::keys;
use crate::lang::{Lang, Language};
use crate::library::Library;
use crate::music::Music;
use crate::net::client::{Client, Task};
use crate::online::Online;
use crate::platform::display::{self, Screen as ScreenOption};
use crate::platform::files::{self, Picking};
use crate::platform::storage::Storage;
use crate::platform::window::{Capture, Cover, Input, Pointer, Remote, Stamped};
use crate::platform::{clipboard, clock};
use crate::screens::intro::IntroScreen;
use crate::script::{Command, Script};
use crate::settings::{self, Settings};
use crate::sounds::{Cue, Sounds};
use crate::ui::achievements::Achievements;
use crate::ui::art::Art;
use crate::ui::dialog::Dialog;
use crate::ui::pictures::Pictures;
use crate::ui::pointer::Ui;
use crate::ui::popup::Popup;
use crate::ui::toast::Toasts;
use crate::ui::tooltip::Tooltip;
use crate::ui::volume::VolumePill;
use crate::updates::Updates;
use std::hash::Hash;
use std::path::PathBuf;
use std::time::Duration;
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
/// Line around what the keys are on
const FOCUS_WIDTH: f32 = 2.0;
/// Longest wait for the graphics driver to take another frame
const FRAME_WAIT_MS: u32 = 1000;
/// Without a finished frame for this long, none is left in the queue
const QUEUE_WAIT_MS: u32 = 50;
/// Longest wait for unsent data after the window was closed
const QUIT_WAIT: Duration = Duration::from_secs(5);

pub trait Screen {
    /// Input as soon as it arrives. Menus read it from `Game::ui` instead.
    fn on_input(&mut self, _game: &mut Game, _input: &Stamped) {}

    /// Draw a frame, and return the screen that follows when this one is over.
    fn frame(&mut self, game: &mut Game) -> Option<Box<dyn Screen>>;

    /// Whether the window may close now.
    fn can_close(&mut self, _game: &mut Game) -> bool {
        true
    }

    /// What a script prints about the screen.
    fn report(&self) -> String {
        "menu".to_owned()
    }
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
    pub pictures: Pictures,
    pub audio: Audio,
    pub sounds: Sounds,
    pub music: Music,
    pub ui: Ui,
    pub lang: Lang,
    pub client: Client,
    pub account: Account,
    pub online: Online,
    pub updates: Updates,
    pub library: Library,
    pub settings: Settings,
    pub device: settings::Device,
    pub select: settings::Select,
    pub toasts: Toasts,
    pub achievements: Achievements,
    pub popup: Popup,
    pub dialog: Dialog,
    pub volume: VolumePill,
    tooltip: Tooltip,
    pub capture: Capture,
    pub pointer: Pointer,
    pub fps: u32,
    pub is_quitting: bool,
    /// Windows is set to show no animations
    pub is_still: bool,
    save_at: Option<f64>,
    remote: Remote,
}

impl Game {
    pub fn storage(&self) -> &Storage {
        &self.client.link().storage
    }

    pub fn screen(&self) -> ScreenOption {
        self.remote.screen()
    }

    pub fn use_screen(&mut self, screen: ScreenOption) {
        self.remote.set_screen(screen);
        self.save_soon();
    }

    pub fn use_output(&mut self, output: Output) {
        self.audio.use_output(output.clone());
        self.device.sound_output = output;
        self.save_soon();
    }

    pub fn cover(&self) -> Cover {
        self.remote.cover()
    }

    /// Bring the window to the front.
    pub fn raise(&self) {
        self.remote.raise();
    }

    pub fn write_clipboard(&self, text: &str) -> bool {
        clipboard::write(self.remote.hwnd(), text)
    }

    pub fn read_clipboard(&self) -> Option<String> {
        clipboard::read(self.remote.hwnd())
    }

    /// Ask for a file to open, or for the place of a new one when a name is given.
    pub fn pick_file(&self, name: Option<String>) -> Picking {
        files::pick(self.remote.hwnd(), name)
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
        let screen = self.remote.screen();
        (self.device.screen_mode, self.device.screen_size) = (screen.mode, screen.size);
        let storage = self.storage();
        storage.save(SETTINGS_FILE, &self.settings);
        storage.save(DEVICE_FILE, &self.device);
        storage.save(SELECT_FILE, &self.select);
        self.account.send_settings(&self.client, &self.settings);
    }

    /// Keep the state of the song select, here and with the account.
    pub fn save_select(&mut self) {
        self.storage().save(SELECT_FILE, &self.select);
        self.account.send_select(&self.client, &self.select);
    }

    /// Notches turned over `rect`, in the direction chosen in the settings.
    pub fn take_turn(&mut self, rect: Rect) -> f32 {
        let turned = self.ui.take_wheel(rect);
        if self.settings.input.wheel_reverse != 0 { -turned } else { turned }
    }

    /* ---- Drawing ---------------------------------------------------------------- */

    /// Draw a line of text and return its width.
    pub fn write(&mut self, text: &str, x: f32, y: f32, style: &Style) -> f32 {
        self.fonts.draw(&mut self.canvas, text, x, y, style)
    }

    /// Draw a text of the interface and return its width.
    pub fn say(&mut self, key: &str, x: f32, y: f32, style: &Style) -> f32 {
        self.fonts.draw(&mut self.canvas, self.lang.get(key), x, y, style)
    }

    pub fn icon(&mut self, name: &'static str, cx: f32, cy: f32, height: f32, ink: Color) {
        let icon = self.art.icon(name, height);
        let rect = Rect::centered(cx, cy, height * icon.ratio(), height);
        self.canvas.image_with(&icon, rect, [0.0, 0.0, 1.0, 1.0], 0.0, ink);
    }

    /// Draw what follows smaller while `rect` is pressed, until the canvas is restored.
    pub fn press(&mut self, key: impl Hash, rect: Rect, depth: f32) {
        let scale = self.ui.press(key, rect, depth);
        self.canvas.save();
        self.canvas.scale_about(rect.cx(), rect.cy(), scale);
    }

    /// Outline around something while the keys are on it.
    pub fn focus_ring(&mut self, key: impl Hash, rect: Rect, radius: f32, gap: f32, color: Color) {
        if self.ui.is_focused(key) {
            let px = self.u.px(1.0);
            let width = (FOCUS_WIDTH * px).max(1.0);
            let space = gap * px + width;
            self.canvas.border(rect.inset(-space, -space), radius + space, width, color);
        }
    }

    /* ---- Account ----------------------------------------------------------------- */

    /// Take in what arrived since the last frame.
    fn update(&mut self) {
        self.music.update(&mut self.audio, &self.client, self.now);
        if self.library.update() {
            self.library.sort(self.select.sort, self.select.difficulty_selection);
        }
        self.update_online();
        match self.account.update(&self.client) {
            Some(News::Arrived | News::Failed) => {
                self.use_account();
                self.connect();
            }
            Some(News::Expired) => {
                self.library.open_local_records(&self.client.link().storage);
                let (title, message) = (self.lang.get("session_expired_title"), self.lang.get("session_expired"));
                self.dialog.tell(self.now, title, message);
            }
            None => {}
        }
    }

    fn use_account(&mut self) {
        if let Some(settings) = self.account.settings() {
            if !self.device.is_adopted {
                self.device.is_adopted = true;
                self.device.sens = settings.input.sens;
                self.device.raw_input = settings.input.raw_input;
            }
            self.settings = settings;
            self.apply_volume();
            self.save_soon();
        }
        if let Some(nickname) = self.account.nickname() {
            self.library.records.clear();
            self.library.fetch_records(&self.client, nickname);
        }
        self.library.forget_board();
    }

    /// Remember that the tutorial was played or declined.
    pub fn finish_tutorial(&mut self) {
        self.device.has_seen_tutorial = true;
        self.account.finish_tutorial(&self.client);
        self.save_soon();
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
        self.ui.region = None;
        self.ui.cover(false);
        self.ui.is_blocked = self.dialog.is_open();
        self.popup.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, self.u);
        self.ui.is_blocked = false;
        self.dialog.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, self.u, self.is_still);
        let label = self.lang.get("volume").to_owned();
        let volume = self.settings.sound.volume.master;
        let changed = self.volume.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, &label, volume, size);
        if let Some(volume) = changed {
            self.settings.sound.volume.master = volume;
            self.apply_volume();
            self.save_soon();
            if self.volume.has_sound {
                self.ui.play(Cue::Move);
            }
        }
        self.tooltip.draw(&mut self.canvas, &mut self.fonts, &mut self.ui, self.u);
        Achievements::draw(self);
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
    /// Where the picture lies in the window
    area: Rect,
    last_frame_ms: f64,
    frames: u32,
    frames_since: f64,
    /// Longest time between frames since the last report
    longest_ms: f64,
    /// A frame was drawn before the driver was ready for it
    is_queue_deep: bool,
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

        let mut game = Game {
            now: clock::now_ms(),
            w: size.0 as f32,
            h: size.1 as f32,
            u: Units { w: size.0 as f32, h: size.1 as f32 },
            canvas: Canvas::default(),
            fonts: Fonts::new(),
            art: Art::new(),
            pictures: Pictures::default(),
            audio: Audio::new(remote.hwnd().0 as isize, local.sound_output.clone()),
            sounds: Sounds::new(),
            music: Music::default(),
            ui: Ui::default(),
            lang: Lang::new(language),
            updates: Updates::search(&client),
            client,
            account: Account::default(),
            online: Online::default(),
            library: Library::default(),
            settings,
            device: local,
            select,
            toasts: Toasts::default(),
            achievements: Achievements::default(),
            popup: Popup::default(),
            dialog: Dialog::default(),
            volume: VolumePill::default(),
            tooltip: Tooltip::default(),
            is_still: !crate::platform::has_animations(),
            capture: Capture::None,
            pointer: Pointer::Arrow,
            fps: 0,
            is_quitting: false,
            save_at: None,
            remote,
        };
        game.apply_volume();
        game.account.load(&game.client);
        if !game.account.is_loading() {
            game.library.open_local_records(&game.client.link().storage);
        }
        game.library.load(&game.client);
        Ok(Self {
            screen: Box::new(IntroScreen::new(&mut game)),
            game,
            device,
            device_id: 1,
            driver,
            script: args.script.and_then(|path| Script::read(&path)).unwrap_or_default(),
            size,
            area: display::fit(size, size),
            last_frame_ms: 0.0,
            frames: 0,
            frames_since: 0.0,
            longest_ms: 0.0,
            is_queue_deep: false,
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
        self.game.remote.hide();
        self.game.save();
        self.game.client.finish(QUIT_WAIT);
    }

    /// Sleep until there is input or room for a frame. Returns whether it is the latter.
    fn wait(&mut self) -> bool {
        let wake = self.game.remote.wake_handle();
        if self.has_shown && self.game.remote.is_minimized() {
            wait_for(&[wake], 50);
            self.game.update_login();
            return false;
        }
        let since = clock::now_ms() - self.last_frame_ms;
        if !self.game.device.vsync && since < FRAME_LIMIT_MS {
            wait_for(&[wake], 1);
            return false;
        }
        let Some(frame) = self.device.frame_handle() else { return true };
        match wait_for(&[frame, wake], FRAME_WAIT_MS) {
            Some(0) => {
                if std::mem::take(&mut self.is_queue_deep) {
                    while wait_for(&[frame], QUEUE_WAIT_MS).is_some() {}
                }
                true
            }
            Some(_) => false,
            None => {
                self.is_queue_deep = true;
                true
            }
        }
    }

    fn take_input(&mut self) {
        let inputs: Vec<Stamped> = self.game.remote.inputs().collect();
        for mut stamped in inputs {
            let scale = self.scale();
            match &mut stamped.input {
                Input::Pointer { x, y } => (*x, *y) = ((*x - self.area.x) / scale, (*y - self.area.y) / scale),
                Input::Move { x, y } => (*x, *y) = (*x / f64::from(scale), *y / f64::from(scale)),
                _ => {}
            }
            self.on_input(&stamped);
        }
        while self.shot.is_none()
            && let Some(command) = self.script.next(self.game.now, || self.screen.report())
        {
            let at_ms = self.game.now;
            match command {
                Command::Input(input) => self.on_input(&Stamped { at_ms, input }),
                Command::At(x, y) => {
                    let input = Input::Pointer { x: x * self.game.w, y: y * self.game.h };
                    self.on_input(&Stamped { at_ms, input });
                }
                Command::Shot(path) => self.shot = Some(path),
                Command::Stats => println!(
                    "{}, {} fps with up to {:.0} ms between frames on {}, audio {:?} at {:.1} ms",
                    self.screen.report(),
                    self.game.fps,
                    std::mem::take(&mut self.longest_ms),
                    self.device.adapter,
                    self.game.audio.state(),
                    self.game.audio.latency_ms(),
                ),
                Command::Quit => self.game.is_quitting = true,
                Command::Wait(_) | Command::Await(..) => {}
            }
        }
    }

    /// Px of the window for one of the picture
    fn scale(&self) -> f32 {
        self.area.w / self.game.w
    }

    fn on_input(&mut self, stamped: &Stamped) {
        match stamped.input {
            Input::Close => self.game.is_quitting = self.screen.can_close(&mut self.game),
            Input::Resize { width, height } => self.size = (width, height),
            Input::Key { vk: keys::SHIFT, is_down, .. } => self.game.ui.is_shift_down = is_down,
            Input::Focus(false) => self.game.ui.is_shift_down = false,
            _ => {}
        }
        self.game.ui.on_input(&stamped.input);
        self.screen.on_input(&mut self.game, stamped);
    }

    fn frame(&mut self) {
        let picture = self.game.remote.picture_size().unwrap_or(self.size);
        if self.device.resize(self.size, picture).is_err() {
            return self.recreate_device();
        }
        self.area = display::fit(picture, self.size);
        (self.game.w, self.game.h) = (picture.0 as f32, picture.1 as f32);
        let scale = self.scale();
        let game = &mut self.game;
        game.u = Units { w: game.w, h: game.h };
        game.now = clock::now_ms();
        self.longest_ms = self.longest_ms.max(game.now - self.last_frame_ms);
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

        game.update();
        game.canvas.begin();
        game.fonts.begin();
        game.ui.begin(game.now);
        game.ui.is_blocked = game.popup.is_open() || game.dialog.is_open();
        game.pointer = Pointer::Arrow;
        game.capture = Capture::None;
        game.volume.has_sound = false;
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
        for cue in game.ui.take_cues() {
            game.sounds.play(&mut game.audio, cue, game.now);
        }
        game.remote.set_caret(game.ui.fields.caret.map(|(x, y)| (self.area.x + x * scale, self.area.y + y * scale)));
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
