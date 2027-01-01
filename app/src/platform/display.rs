//! Monitors: the resolutions they take, and how the picture of the game lies on them.

use crate::gfx::Rect;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CDS_FULLSCREEN, CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY,
    DM_INTERLACED, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
    ENUM_REGISTRY_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
    MonitorFromWindow,
};
use windows::core::PCWSTR;

/// Smallest size the pages of the game are laid out for
pub const MIN_SIZE: Size = (960, 540);

/// Width and height in px
pub type Size = (u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScreenMode {
    /// Covers the monitor, which is switched to the resolution
    Fullscreen,
    /// Covers the monitor, which stays as it is
    Borderless,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub mode: ScreenMode,
    /// Resolution outside of a window. That of the desktop when there is none or the monitor does not take it.
    pub size: Option<Size>,
}

/// Mode of a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    pub size: Size,
    pub hz: u32,
}

impl From<&DEVMODEW> for Mode {
    fn from(mode: &DEVMODEW) -> Self {
        Self { size: (mode.dmPelsWidth, mode.dmPelsHeight), hz: mode.dmDisplayFrequency }
    }
}

/// Name of a monitor for the functions of Windows
pub type Name = [u16; 32];

#[derive(Debug, Clone, Copy)]
pub struct Monitor {
    pub name: Name,
    pub area: RECT,
}

impl Monitor {
    /// The one that shows most of the window.
    pub fn of(window: HWND) -> Option<Self> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: cbSize tells the function that the larger structure is there.
        let is_found = unsafe {
            GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), (&raw mut info).cast()).as_bool()
        };
        is_found.then_some(Self { name: info.szDevice, area: info.monitorInfo.rcMonitor })
    }

    fn read(&self, index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY: the name ends with a zero and the out pointer is valid.
        unsafe { EnumDisplaySettingsW(PCWSTR(self.name.as_ptr()), index, &mut mode).as_bool() }.then_some(mode)
    }

    pub fn modes(&self) -> Vec<Mode> {
        (0..)
            .map_while(|i| self.read(ENUM_DISPLAY_SETTINGS_MODE(i)))
            // SAFETY: display modes carry the flags in this union.
            .filter(|mode| unsafe { mode.Anonymous2.dmDisplayFlags } & DM_INTERLACED.0 == 0)
            .map(|mode| Mode::from(&mode))
            .collect()
    }

    pub fn current(&self) -> Option<Mode> {
        self.read(ENUM_CURRENT_SETTINGS).map(|mode| Mode::from(&mode))
    }

    /// The mode the player chose in Windows.
    pub fn desktop(&self) -> Option<Mode> {
        self.read(ENUM_REGISTRY_SETTINGS)
            .map(|mode| Mode::from(&mode))
            .filter(|mode| mode.size.0 > 0)
            .or_else(|| self.current())
    }

    /// Switch until `release` or the end of the process. Returns whether the monitor took the mode.
    pub fn switch(&self, mode: Mode) -> bool {
        let wanted = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY,
            dmPelsWidth: mode.size.0,
            dmPelsHeight: mode.size.1,
            dmDisplayFrequency: mode.hz,
            ..Default::default()
        };
        // SAFETY: the name ends with a zero and the mode outlives the call.
        let result =
            unsafe { ChangeDisplaySettingsExW(PCWSTR(self.name.as_ptr()), Some(&wanted), None, CDS_FULLSCREEN, None) };
        result == DISP_CHANGE_SUCCESSFUL
    }
}

/// Give a monitor its desktop mode back.
pub fn release(name: &Name) {
    // SAFETY: the name ends with a zero.
    unsafe {
        ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), None, None, CDS_TYPE(0), None);
    }
}

/// Resolutions to choose from, largest first. Without switching the monitor, none above the desktop is of use.
pub fn sizes(modes: &[Mode], desktop: Size, can_switch: bool) -> Vec<Size> {
    let mut sizes: Vec<Size> = modes
        .iter()
        .map(|mode| mode.size)
        .filter(|size| size.0 >= MIN_SIZE.0 && size.1 >= MIN_SIZE.1)
        .filter(|size| can_switch || size.0 <= desktop.0 && size.1 <= desktop.1)
        .chain([desktop])
        .collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes.dedup();
    sizes
}

/// Mode for a resolution, as fast as the desktop or else as fast as it gets.
pub fn mode_for(modes: &[Mode], size: Size, desktop: Mode) -> Option<Mode> {
    modes.iter().copied().filter(|mode| mode.size == size).max_by_key(|mode| (mode.hz == desktop.hz, mode.hz))
}

/// Where a picture lies in a window of another size, with bars where the shapes differ.
pub fn fit(picture: Size, window: Size) -> Rect {
    let [pw, ph, w, h] = [picture.0, picture.1, window.0, window.1].map(|length| length as f32);
    let scale = (w / pw).min(h / ph);
    // Shapes such as 1366 x 768 are only almost the same, which would leave a line at the edge
    let fill = |length: f32, limit: f32| if length > limit * 0.995 { limit } else { length.round() };
    let (width, height) = (fill(pw * scale, w), fill(ph * scale, h));
    Rect::new(((w - width) / 2.0).floor(), ((h - height) / 2.0).floor(), width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: Mode = Mode { size: (1920, 1080), hz: 144 };

    fn modes() -> Vec<Mode> {
        [(800, 600, 60), (1280, 720, 60), (1280, 720, 240), (1920, 1080, 60), (1920, 1080, 144), (2560, 1440, 60)]
            .map(|(w, h, hz)| Mode { size: (w, h), hz })
            .to_vec()
    }

    #[test]
    fn lists_what_the_monitor_takes() {
        assert_eq!(sizes(&modes(), DESKTOP.size, true), [(2560, 1440), (1920, 1080), (1280, 720)]);
        assert_eq!(sizes(&modes(), DESKTOP.size, false), [(1920, 1080), (1280, 720)]);
        assert_eq!(sizes(&[], (800, 600), true), [(800, 600)]);
    }

    #[test]
    fn keeps_the_rate_of_the_desktop() {
        assert_eq!(mode_for(&modes(), (1920, 1080), DESKTOP), Some(DESKTOP));
        assert_eq!(mode_for(&modes(), (1280, 720), DESKTOP).unwrap().hz, 240);
        assert_eq!(mode_for(&modes(), (1000, 1000), DESKTOP), None);
    }

    #[test]
    fn keeps_the_shape_of_the_picture() {
        assert_eq!(fit((1280, 720), (1920, 1080)), Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(fit((1280, 960), (1920, 1080)), Rect::new(240.0, 0.0, 1440.0, 1080.0));
        assert_eq!(fit((1366, 768), (1920, 1080)), Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(fit((1280, 720), (1920, 1200)), Rect::new(0.0, 60.0, 1920.0, 1080.0));
    }
}
