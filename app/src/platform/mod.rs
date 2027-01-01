//! Windows specifics: the window, input and time.

pub mod clipboard;
pub mod clock;
pub mod display;
pub mod files;
pub mod storage;
pub mod window;

use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, w};

/// Show an error that keeps the game from running.
pub fn alert(message: &str) {
    // SAFETY: the strings outlive the call.
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), w!("URLATE"), MB_OK | MB_ICONERROR);
    }
}
