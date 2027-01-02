//! Windows specifics: the window, input and time.

pub mod clipboard;
pub mod clock;
pub mod display;
pub mod files;
pub mod storage;
pub mod window;

use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, w};

/// Whether Windows is set to animate what is in windows.
pub fn has_animations() -> bool {
    let mut is_on = BOOL(1);
    // SAFETY: the setting is written to a BOOL that outlives the call.
    let result = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut is_on).cast()), Default::default())
    };
    result.is_err() || is_on.as_bool()
}

/// Show an error that keeps the game from running.
pub fn alert(message: &str) {
    // SAFETY: the strings outlive the call.
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), w!("URLATE"), MB_OK | MB_ICONERROR);
    }
}
