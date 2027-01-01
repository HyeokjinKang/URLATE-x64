//! The game window. It lives on the main thread and passes input on to the game thread.

use super::clock;
use super::display::{self, MIN_SIZE, Mode, Monitor, Name, Screen, ScreenMode, Size};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH, ScreenToClient};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, GetCurrentProcessId, SetEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::Ime::{
    CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, GCS_COMPSTR, GCS_RESULTSTR, IACE_DEFAULT, IME_COMPOSITION_STRING,
    ImmAssociateContext, ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME,
    ImmReleaseContext, ImmSetCompositionWindow, NI_COMPOSITIONSTR,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_F4, VK_F11, VK_LWIN, VK_RETURN, VK_RWIN,
};
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

const WM_APPLY: u32 = WM_APP + 1;
const WM_PLACE: u32 = WM_APP + 2;
/// Bit of lParam in WM_IME_SETCONTEXT for the composition window of the system
const SHOW_COMPOSITION_WINDOW: isize = 1 << 31;
/// No text is being typed.
const NO_CARET: u64 = u64::MAX;
const ICON_ID: usize = 1;
const LEAVE_TIMER: usize = 1;
/// Time for Windows to settle which window is in front
const LEAVE_DELAY_MS: u32 = 100;
const SETTLE_TIMER: usize = 2;
/// Time in which Windows moves the windows on a monitor that changed its resolution
const SETTLE_DELAY_MS: u32 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key {
        vk: u16,
        is_down: bool,
        is_repeat: bool,
    },
    /// A button inside the window, for menus
    Button {
        button: Button,
        is_down: bool,
    },
    /// A button of the captured mouse, for playing
    RawButton {
        button: Button,
        is_down: bool,
    },
    Pointer {
        x: f32,
        y: f32,
    },
    PointerLeft,
    /// Movement of the captured mouse
    Move {
        x: f64,
        y: f64,
    },
    Wheel {
        notches: f32,
    },
    /// A letter for the text being typed
    Char(char),
    /// Letters the input method is still putting together
    Composing(String),
    Resize {
        width: u32,
        height: u32,
    },
    Focus(bool),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stamped {
    pub at_ms: f64,
    pub input: Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Capture {
    None,
    /// Counts of the sensor
    Raw,
    /// Movement as Windows would apply it to its pointer
    Accelerated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Pointer {
    Arrow,
    Hand,
    Text,
    Hidden,
}

/// How the game lies on the monitor it covers.
#[derive(Debug, Clone, Default)]
pub struct Cover {
    /// Resolution it is drawn in. None in a window, which is drawn px by px.
    pub size: Option<Size>,
    /// Resolutions to choose from
    pub sizes: Vec<Size>,
}

#[derive(Debug)]
struct Wanted {
    capture: AtomicU8,
    pointer: AtomicU8,
    /// Position of the caret in px of the window, x in the low half
    caret: AtomicU64,
    screen: Mutex<Screen>,
    /// Set by the window thread
    cover: Mutex<Cover>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy)]
struct Handle(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above
unsafe impl Sync for Handle {}

/// The window as seen by the game thread.
pub struct Remote {
    window: isize,
    wanted: Arc<Wanted>,
    inputs: Receiver<Stamped>,
    wake: Handle,
}

impl Drop for Remote {
    fn drop(&mut self) {
        // SAFETY: the window still exists or the message is dropped; the handle is closed once.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(1), LPARAM(0));
            let _ = CloseHandle(self.wake.0);
        }
    }
}

impl Remote {
    pub fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    /// Signaled when there is input.
    pub fn wake_handle(&self) -> HANDLE {
        self.wake.0
    }

    pub fn inputs(&self) -> impl Iterator<Item = Stamped> + '_ {
        self.inputs.try_iter()
    }

    fn post(&self, message: u32) {
        // SAFETY: posting to a window of this process.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd()), message, WPARAM(0), LPARAM(0));
        }
    }

    pub fn set_capture(&self, capture: Capture) {
        if self.wanted.capture.swap(capture as u8, AcqRel) != capture as u8 {
            self.post(WM_APPLY);
        }
    }

    pub fn set_pointer(&self, pointer: Pointer) {
        if self.wanted.pointer.swap(pointer as u8, AcqRel) != pointer as u8 {
            self.post(WM_APPLY);
        }
    }

    /// Turn the input method on at the caret of a text, or off without one.
    pub fn set_caret(&self, caret: Option<(f32, f32)>) {
        let packed = caret.map_or(NO_CARET, |(x, y)| u64::from(x.max(0.0) as u32) | u64::from(y.max(0.0) as u32) << 32);
        if self.wanted.caret.swap(packed, AcqRel) != packed {
            self.post(WM_APPLY);
        }
    }

    pub fn screen(&self) -> Screen {
        *lock(&self.wanted.screen)
    }

    pub fn set_screen(&self, screen: Screen) {
        *lock(&self.wanted.screen) = screen;
        self.post(WM_PLACE);
    }

    pub fn cover(&self) -> Cover {
        lock(&self.wanted.cover).clone()
    }

    /// Resolution to draw in, where that is not the size of the window.
    pub fn picture_size(&self) -> Option<Size> {
        lock(&self.wanted.cover).size
    }

    pub fn client_size(&self) -> (u32, u32) {
        let mut rect = RECT::default();
        // SAFETY: the out pointer is valid.
        let _ = unsafe { GetClientRect(self.hwnd(), &mut rect) };
        ((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32)
    }

    pub fn is_minimized(&self) -> bool {
        // SAFETY: plain query.
        unsafe { IsIconic(self.hwnd()).as_bool() }
    }

    pub fn show(&self) {
        // SAFETY: plain call; the window belongs to a thread that pumps messages.
        unsafe {
            let _ = ShowWindowAsync(self.hwnd(), SW_SHOW);
        }
    }

    /// Bring the window to the front, or have its button flash where that is not allowed.
    pub fn raise(&self) {
        // SAFETY: plain calls.
        unsafe {
            if self.is_minimized() {
                let _ = ShowWindowAsync(self.hwnd(), SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd());
        }
    }

    pub fn hide(&self) {
        // SAFETY: as above
        unsafe {
            let _ = ShowWindowAsync(self.hwnd(), SW_HIDE);
        }
    }
}

/* ---- Window thread ------------------------------------------------------------- */

struct State {
    sender: Sender<Stamped>,
    wake: Handle,
    wanted: Arc<Wanted>,
    capture: u8,
    /// The window as it was before it covered the monitor
    restore: Option<(WINDOWPLACEMENT, WINDOW_STYLE)>,
    /// Where the window belongs once the monitor is back in the mode of the desktop
    home: Option<WINDOWPLACEMENT>,
    last_cover: ScreenMode,
    /// The monitor that is not in the mode of the desktop
    switched: Option<(Name, Mode)>,
    held: Vec<u16>,
    is_tracking: bool,
    is_typing: bool,
    /// First half of a letter outside the basic plane
    surrogate: Option<u16>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

static CURSORS: OnceLock<[isize; 3]> = OnceLock::new();

impl State {
    fn send_at(&self, at_ms: f64, input: Input) {
        let _ = self.sender.send(Stamped { at_ms, input });
        // SAFETY: the handle lives until the game thread is gone, after which this fails harmlessly.
        unsafe {
            let _ = SetEvent(self.wake.0);
        }
    }

    fn send(&self, input: Input) {
        self.send_at(clock::now_ms(), input);
    }
}

fn with_state<R>(run: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|state| state.try_borrow_mut().ok()?.as_mut().map(run))
}

fn center_of(window: HWND) -> POINT {
    let mut rect = RECT::default();
    // SAFETY: out pointers are valid.
    unsafe {
        let _ = GetClientRect(window, &mut rect);
        let mut center = POINT { x: rect.right / 2, y: rect.bottom / 2 };
        let _ = ClientToScreen(window, &mut center);
        center
    }
}

fn apply_capture(window: HWND) {
    let capture = with_state(|state| {
        // SAFETY: plain query.
        let is_foreground = unsafe { GetForegroundWindow() } == window;
        let capture = if is_foreground { state.wanted.capture.load(Acquire) } else { Capture::None as u8 };
        state.capture = capture;
        capture
    });
    // SAFETY: plain calls on the thread that owns the window.
    unsafe {
        if capture.is_some_and(|c| c != Capture::None as u8) {
            let center = center_of(window);
            let mut rect = RECT::default();
            let _ = GetClientRect(window, &mut rect);
            let clip = RECT {
                left: center.x - rect.right / 2,
                top: center.y - rect.bottom / 2,
                right: center.x + rect.right / 2,
                bottom: center.y + rect.bottom / 2,
            };
            let _ = ClipCursor(Some(&clip));
            let _ = SetCursorPos(center.x, center.y);
        } else {
            let _ = ClipCursor(None);
        }
    }
}

fn apply_pointer() {
    let pointer = with_state(|state| state.wanted.pointer.load(Acquire)).unwrap_or(0);
    let cursors = CURSORS.get().copied().unwrap_or_default();
    let cursor = match pointer {
        p if p == Pointer::Hidden as u8 => None,
        p if p == Pointer::Hand as u8 => Some(HCURSOR(cursors[1] as *mut _)),
        p if p == Pointer::Text as u8 => Some(HCURSOR(cursors[2] as *mut _)),
        _ => Some(HCURSOR(cursors[0] as *mut _)),
    };
    // SAFETY: the cursors are shared system cursors.
    unsafe { SetCursor(cursor) };
}

/* ---- Text input ------------------------------------------------------------------ */

fn apply_caret(window: HWND) {
    let Some((caret, was_typing)) = with_state(|state| {
        let caret = state.wanted.caret.load(Acquire);
        (caret, std::mem::replace(&mut state.is_typing, caret != NO_CARET))
    }) else {
        return;
    };
    // SAFETY: plain calls on the thread that owns the window. The context is released after use.
    unsafe {
        if caret == NO_CARET {
            if was_typing {
                let context = ImmGetContext(window);
                let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
                let _ = ImmReleaseContext(window, context);
                ImmAssociateContext(window, Default::default());
            }
            return;
        }
        if !was_typing {
            let _ = ImmAssociateContextEx(window, Default::default(), IACE_DEFAULT);
        }
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x: caret as u32 as i32, y: (caret >> 32) as i32 },
            ..Default::default()
        };
        let context = ImmGetContext(window);
        let _ = ImmSetCompositionWindow(context, &form);
        let _ = ImmReleaseContext(window, context);
    }
}

fn composition(window: HWND, part: IME_COMPOSITION_STRING) -> String {
    // SAFETY: the buffer has the size the first call asked for.
    unsafe {
        let context = ImmGetContext(window);
        let size = ImmGetCompositionStringW(context, part, None, 0).max(0) as u32;
        let mut units = vec![0u16; size as usize / 2];
        ImmGetCompositionStringW(context, part, Some(units.as_mut_ptr().cast()), size);
        let _ = ImmReleaseContext(window, context);
        String::from_utf16_lossy(&units)
    }
}

fn on_char(unit: u16) {
    with_state(|state| {
        let units = [state.surrogate.take().unwrap_or(unit), unit];
        if (0xD800..0xDC00).contains(&unit) {
            state.surrogate = Some(unit);
            return;
        }
        let start = usize::from(units[0] == unit);
        for letter in char::decode_utf16(units[start..].iter().copied()).flatten().filter(|c| !c.is_control()) {
            state.send(Input::Char(letter));
        }
    });
}

/* ---- Screen ------------------------------------------------------------------------ */

/// Change the mode back and forth between a window and the last one that covered the monitor.
fn toggle_window(window: HWND) {
    with_state(|state| {
        let mut screen = lock(&state.wanted.screen);
        screen.mode = if screen.mode == ScreenMode::Window { state.last_cover } else { ScreenMode::Window };
    });
    place(window);
}

/// Bring the window and the monitor into the wanted mode. Does nothing when they are.
fn place(window: HWND) {
    let Some(screen) = with_state(|state| {
        let screen = *lock(&state.wanted.screen);
        if screen.mode != ScreenMode::Window {
            state.last_cover = screen.mode;
        }
        screen
    }) else {
        return;
    };
    if screen.mode == ScreenMode::Window {
        uncover(window);
    } else {
        cover(window, screen);
    }
    apply_capture(window);
}

fn uncover(window: HWND) {
    let was_switched = release_monitor();
    let Some((placement, style)) = with_state(|state| {
        *lock(&state.wanted.cover) = Cover::default();
        state.restore.take()
    })
    .flatten() else {
        return;
    };
    // SAFETY: plain window calls on the thread that owns the window.
    unsafe {
        SetWindowLongPtrW(window, GWL_STYLE, style.0 as isize);
        let _ = SetWindowPlacement(window, &placement);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags);
        if was_switched {
            with_state(|state| state.home = Some(placement));
            SetTimer(Some(window), SETTLE_TIMER, SETTLE_DELAY_MS, None);
        }
    }
}

/// Undo what Windows did to the window because of the resolution.
fn settle(window: HWND) {
    let (home, is_covering) = with_state(|state| (state.home.take(), state.restore.is_some())).unwrap_or_default();
    if let Some(placement) = home.filter(|_| !is_covering) {
        // SAFETY: plain window call on the thread that owns the window.
        unsafe {
            let _ = SetWindowPlacement(window, &placement);
        }
    }
}

fn cover(window: HWND, screen: Screen) {
    // SAFETY: plain queries.
    let (is_minimized, is_visible) = unsafe { (IsIconic(window).as_bool(), IsWindowVisible(window).as_bool()) };
    if is_minimized {
        release_monitor();
        return;
    }
    let Some(monitor) = Monitor::of(window) else { return };
    let Some(desktop) = monitor.desktop() else { return };
    let modes = monitor.modes();
    let is_switching = screen.mode == ScreenMode::Fullscreen;
    let sizes = display::sizes(&modes, desktop.size, is_switching);
    let size = screen.size.filter(|size| sizes.contains(size)).unwrap_or(desktop.size);

    let is_new = with_state(|state| state.restore.is_none()).unwrap_or(false);
    if is_new {
        // SAFETY: plain window calls on the thread that owns the window, with valid out pointers.
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
            let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(window, &mut placement).is_err() {
                return;
            }
            with_state(|state| state.restore = Some((placement, style)));
            SetWindowLongPtrW(window, GWL_STYLE, (style.0 & !WS_OVERLAPPEDWINDOW.0) as isize);
        }
    }
    with_state(|state| *lock(&state.wanted.cover) = Cover { size: Some(size), sizes });

    if is_switching && is_visible {
        switch_monitor(&monitor, display::mode_for(&modes, size, desktop).unwrap_or(desktop));
    } else {
        release_monitor();
    }
    let Some(Monitor { area, .. }) = Monitor::of(window) else { return };
    // SAFETY: plain window calls on the thread that owns the window, with a valid out pointer.
    unsafe {
        let mut current = RECT::default();
        let _ = GetWindowRect(window, &mut current);
        if is_new || current != area {
            let order = if is_new { SWP_FRAMECHANGED } else { SWP_NOZORDER | SWP_NOACTIVATE };
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let flags = SWP_NOOWNERZORDER | order;
            let _ = SetWindowPos(window, Some(HWND_TOP), area.left, area.top, width, height, flags);
        }
    }
}

fn switch_monitor(monitor: &Monitor, mode: Mode) {
    let switched = with_state(|state| state.switched).flatten();
    if switched.is_some_and(|(name, _)| name != monitor.name) {
        release_monitor();
    }
    // Some drivers report another rate than the one they were asked for
    let is_same = monitor.current().is_some_and(|current| {
        current.size == mode.size && (current.hz == mode.hz || switched == Some((monitor.name, mode)))
    });
    if !is_same && monitor.switch(mode) {
        with_state(|state| state.switched = Some((monitor.name, mode)));
    }
}

/// Returns whether the monitor was switched.
fn release_monitor() -> bool {
    let switched = with_state(|state| state.switched.take()).flatten();
    if let Some((name, _)) = &switched {
        display::release(name);
    }
    switched.is_some()
}

/// Make room for another program that came to the front of a switched monitor.
fn leave_fullscreen(window: HWND) {
    let mode = with_state(|state| lock(&state.wanted.screen).mode);
    let mut process = 0;
    // SAFETY: plain calls on the thread that owns the window, with a valid out pointer.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        let is_ours = process == GetCurrentProcessId();
        if mode == Some(ScreenMode::Fullscreen) && !is_ours && IsWindowVisible(window).as_bool() {
            let _ = ShowWindow(window, SW_MINIMIZE);
        }
    }
}

fn on_raw_input(window: HWND, handle: LPARAM) {
    let at_ms = clock::now_ms();
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the buffer holds `size` bytes, enough for mouse reports.
    let mouse = unsafe {
        let read = GetRawInputData(
            HRAWINPUT(handle.0 as *mut _),
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if read == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
            return;
        }
        raw.data.mouse
    };
    let capture = with_state(|state| state.capture).unwrap_or(0);
    if capture == Capture::None as u8 {
        return;
    }

    let is_absolute = mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0;
    let movement = if capture == Capture::Raw as u8 && !is_absolute {
        (f64::from(mouse.lLastX), f64::from(mouse.lLastY))
    } else {
        let center = center_of(window);
        let mut at = POINT::default();
        // SAFETY: the out pointer is valid.
        unsafe {
            let _ = GetCursorPos(&mut at);
            if at.x != center.x || at.y != center.y {
                let _ = SetCursorPos(center.x, center.y);
            }
        }
        (f64::from(at.x - center.x), f64::from(at.y - center.y))
    };
    // SAFETY: the union always carries the button flags for mouse reports.
    let (flags, _) =
        unsafe { (u32::from(mouse.Anonymous.Anonymous.usButtonFlags), mouse.Anonymous.Anonymous.usButtonData) };
    // SAFETY: plain query.
    let is_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (first, second) = if is_swapped { (Button::Right, Button::Left) } else { (Button::Left, Button::Right) };
    with_state(|state| {
        if movement != (0.0, 0.0) {
            state.send_at(at_ms, Input::Move { x: movement.0, y: movement.1 });
        }
        for (flag, button, is_down) in [
            (RI_MOUSE_LEFT_BUTTON_DOWN, first, true),
            (RI_MOUSE_LEFT_BUTTON_UP, first, false),
            (RI_MOUSE_RIGHT_BUTTON_DOWN, second, true),
            (RI_MOUSE_RIGHT_BUTTON_UP, second, false),
            (RI_MOUSE_MIDDLE_BUTTON_DOWN, Button::Middle, true),
            (RI_MOUSE_MIDDLE_BUTTON_UP, Button::Middle, false),
            (RI_MOUSE_BUTTON_4_DOWN, Button::Back, true),
            (RI_MOUSE_BUTTON_4_UP, Button::Back, false),
            (RI_MOUSE_BUTTON_5_DOWN, Button::Forward, true),
            (RI_MOUSE_BUTTON_5_UP, Button::Forward, false),
        ] {
            if flags & flag != 0 {
                state.send_at(at_ms, Input::RawButton { button, is_down });
            }
        }
    });
}

fn button_of(message: u32, wparam: WPARAM) -> Option<(Button, bool)> {
    let extra = if (wparam.0 >> 16) & 0xFFFF == 1 { Button::Back } else { Button::Forward };
    Some(match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => (Button::Left, true),
        WM_LBUTTONUP => (Button::Left, false),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => (Button::Right, true),
        WM_RBUTTONUP => (Button::Right, false),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => (Button::Middle, true),
        WM_MBUTTONUP => (Button::Middle, false),
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => (extra, true),
        WM_XBUTTONUP => (extra, false),
        _ => return None,
    })
}

fn point_of(lparam: LPARAM) -> (i32, i32) {
    (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16))
}

fn on_key(vk: u16, is_down: bool) {
    with_state(|state| {
        let is_repeat = is_down && state.held.contains(&vk);
        state.held.retain(|held| *held != vk);
        if is_down {
            state.held.push(vk);
        }
        state.send(Input::Key { vk, is_down, is_repeat });
    });
}

extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_INPUT => on_raw_input(window, lparam),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = VIRTUAL_KEY(wparam.0 as u16);
            let is_alt = message == WM_SYSKEYDOWN && lparam.0 & (1 << 29) != 0;
            if is_alt && vk == VK_RETURN || !is_alt && vk == VK_F11 {
                if lparam.0 & (1 << 30) == 0 {
                    toggle_window(window);
                }
                return LRESULT(0);
            }
            if !(is_alt && vk == VK_F4) && vk != VK_LWIN && vk != VK_RWIN {
                on_key(vk.0, true);
                return LRESULT(0);
            }
        }
        WM_KEYUP | WM_SYSKEYUP => {
            on_key(wparam.0 as u16, false);
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_RBUTTONUP
        | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP => {
            if let Some((button, is_down)) = button_of(message, wparam) {
                // SAFETY: plain calls on the thread that owns the window.
                unsafe {
                    if is_down {
                        SetCapture(window);
                    } else {
                        let _ = ReleaseCapture();
                    }
                }
                let (x, y) = point_of(lparam);
                with_state(|state| {
                    state.send(Input::Pointer { x: x as f32, y: y as f32 });
                    state.send(Input::Button { button, is_down });
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = point_of(lparam);
            let is_tracking = with_state(|state| {
                if state.capture == Capture::None as u8 {
                    state.send(Input::Pointer { x: x as f32, y: y as f32 });
                }
                std::mem::replace(&mut state.is_tracking, true)
            });
            if is_tracking == Some(false) {
                track_leave(window);
            }
        }
        WM_MOUSELEAVE => {
            with_state(|state| {
                state.is_tracking = false;
                state.send(Input::PointerLeft);
            });
        }
        WM_MOUSEWHEEL => {
            let notches = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
            let (x, y) = point_of(lparam);
            let mut at = POINT { x, y };
            // SAFETY: the out pointer is valid.
            unsafe {
                let _ = ScreenToClient(window, &mut at);
            }
            with_state(|state| {
                if state.capture == Capture::None as u8 {
                    state.send(Input::Pointer { x: at.x as f32, y: at.y as f32 });
                }
                state.send(Input::Wheel { notches });
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            on_char(wparam.0 as u16);
            return LRESULT(0);
        }
        WM_IME_SETCONTEXT => {
            let lparam = LPARAM(lparam.0 & !SHOW_COMPOSITION_WINDOW);
            // SAFETY: the default procedure shows the rest of the input method.
            return unsafe { DefWindowProcW(window, message, wparam, lparam) };
        }
        WM_IME_STARTCOMPOSITION => return LRESULT(0),
        WM_IME_COMPOSITION => {
            let parts = lparam.0 as u32;
            if parts & GCS_RESULTSTR.0 != 0 {
                let result = composition(window, GCS_RESULTSTR);
                with_state(|state| result.chars().for_each(|letter| state.send(Input::Char(letter))));
            }
            let letters = if parts & GCS_COMPSTR.0 != 0 { composition(window, GCS_COMPSTR) } else { String::new() };
            with_state(|state| state.send(Input::Composing(letters)));
            return LRESULT(0);
        }
        WM_IME_ENDCOMPOSITION => {
            with_state(|state| state.send(Input::Composing(String::new())));
            return LRESULT(0);
        }
        WM_SETCURSOR if (lparam.0 as u32 & 0xFFFF) == HTCLIENT => {
            apply_pointer();
            return LRESULT(1);
        }
        WM_APPLY => {
            apply_capture(window);
            apply_pointer();
            apply_caret(window);
            return LRESULT(0);
        }
        WM_PLACE => {
            place(window);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE | WM_SHOWWINDOW => place_later(window),
        WM_TIMER if wparam.0 == LEAVE_TIMER => {
            // SAFETY: the timer belongs to this window.
            unsafe {
                let _ = KillTimer(Some(window), LEAVE_TIMER);
            }
            leave_fullscreen(window);
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == SETTLE_TIMER => {
            // SAFETY: the timer belongs to this window.
            unsafe {
                let _ = KillTimer(Some(window), SETTLE_TIMER);
            }
            settle(window);
            return LRESULT(0);
        }
        WM_SIZE => {
            if wparam.0 as u32 != SIZE_MINIMIZED {
                let (width, height) = (lparam.0 as u32 & 0xFFFF, (lparam.0 as u32) >> 16);
                with_state(|state| state.send(Input::Resize { width: width.max(1), height: height.max(1) }));
            }
            apply_capture(window);
            place_later(window);
        }
        WM_MOVE => apply_capture(window),
        WM_ACTIVATE => {
            let is_active = wparam.0 & 0xFFFF != 0;
            with_state(|state| {
                if !is_active {
                    for vk in std::mem::take(&mut state.held) {
                        state.send(Input::Key { vk, is_down: false, is_repeat: false });
                    }
                }
                state.send(Input::Focus(is_active));
            });
            if !is_active {
                // SAFETY: the window belongs to this thread.
                unsafe { SetTimer(Some(window), LEAVE_TIMER, LEAVE_DELAY_MS, None) };
            }
            apply_capture(window);
        }
        WM_GETMINMAXINFO => {
            // SAFETY: the system passes a valid MINMAXINFO.
            unsafe {
                (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: MIN_SIZE.0 as i32, y: MIN_SIZE.1 as i32 };
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let is_covering = with_state(|state| state.restore.is_some()).unwrap_or(false);
            if !is_covering {
                // SAFETY: the system passes the suggested rectangle.
                unsafe {
                    let area = *(lparam.0 as *const RECT);
                    let (width, height) = (area.right - area.left, area.bottom - area.top);
                    let _ =
                        SetWindowPos(window, None, area.left, area.top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            return LRESULT(0);
        }
        WM_MENUCHAR => return LRESULT((MNC_CLOSE as isize) << 16),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => {
            if wparam.0 == 1 {
                // SAFETY: the window belongs to this thread.
                unsafe {
                    let _ = DestroyWindow(window);
                }
            } else {
                with_state(|state| state.send(Input::Close));
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            release_monitor();
            // SAFETY: plain call.
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: unhandled messages go to the default procedure unchanged.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Look at the monitor again once the message at hand is done, if the window covers it.
fn place_later(window: HWND) {
    if with_state(|state| state.restore.is_some()) != Some(false) {
        // SAFETY: posting to a window of this thread.
        unsafe {
            let _ = PostMessageW(Some(window), WM_PLACE, WPARAM(0), LPARAM(0));
        }
    }
}

fn track_leave(window: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
    let mut event = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    // SAFETY: the structure is valid for the call.
    unsafe {
        let _ = TrackMouseEvent(&mut event);
    }
}

/// Bring the window of a game that already runs to the front. False when there is none.
pub fn raise_other() -> bool {
    // SAFETY: plain calls; the mutex is meant to stay open until the process ends.
    unsafe {
        let _ = CreateMutexW(None, false, w!("Local\\URLATE"));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if let Ok(window) = FindWindowW(w!("URLATE"), None) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindowAsync(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
        true
    }
}

/// Open the window and run `game` on its own thread until either ends.
pub fn run(
    title: &str,
    size: Option<(i32, i32)>,
    screen: Screen,
    game: impl FnOnce(Remote) + Send + 'static,
) -> Result<()> {
    // SAFETY: window creation on the thread that will pump its messages.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?;
        let _ = CURSORS.set([
            LoadCursorW(None, IDC_ARROW)?.0 as isize,
            LoadCursorW(None, IDC_HAND)?.0 as isize,
            LoadCursorW(None, IDC_IBEAM)?.0 as isize,
        ]);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(ICON_ID as *const u16)).unwrap_or_default(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: w!("URLATE"),
            ..Default::default()
        };
        RegisterClassW(&class);

        let (sender, inputs) = channel();
        let wake = Handle(CreateEventW(None, false, false, None)?);
        let wanted = Arc::new(Wanted {
            capture: AtomicU8::new(Capture::None as u8),
            pointer: AtomicU8::new(Pointer::Arrow as u8),
            caret: AtomicU64::new(NO_CARET),
            screen: Mutex::new(screen),
            cover: Mutex::default(),
        });
        STATE.set(Some(State {
            sender,
            wake,
            wanted: wanted.clone(),
            capture: Capture::None as u8,
            restore: None,
            home: None,
            last_cover: ScreenMode::Borderless,
            switched: None,
            held: Vec::new(),
            is_tracking: false,
            is_typing: false,
            surrogate: None,
        }));

        let mut frame = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        if let Some((width, height)) = size {
            (frame.right, frame.bottom) = (width, height);
        }
        AdjustWindowRect(&mut frame, WS_OVERLAPPEDWINDOW, false)?;
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("URLATE"),
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            frame.right - frame.left,
            frame.bottom - frame.top,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        ImmAssociateContext(window, Default::default());
        RegisterRawInputDevices(
            &[RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RAWINPUTDEVICE_FLAGS(0), hwndTarget: window }],
            size_of::<RAWINPUTDEVICE>() as u32,
        )?;
        place(window);

        let remote = Remote { window: window.0 as isize, wanted, inputs, wake };
        let thread = std::thread::Builder::new()
            .name("game".into())
            .stack_size(8 << 20)
            .spawn(move || game(remote))
            .map_err(|_| windows::core::Error::empty())?;
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let _ = thread.join();
        let _ = ClipCursor(None);
    }
    Ok(())
}
