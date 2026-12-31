//! Virtual key codes and the names browsers give to keys.

use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};

pub const BACKSPACE: u16 = 0x08;
pub const TAB: u16 = 0x09;
pub const ENTER: u16 = 0x0D;
pub const SHIFT: u16 = 0x10;
pub const ESCAPE: u16 = 0x1B;
pub const LEFT: u16 = 0x25;
pub const UP: u16 = 0x26;
pub const RIGHT: u16 = 0x27;
pub const DOWN: u16 = 0x28;
pub const DELETE: u16 = 0x2E;
pub const X: u16 = 0x58;
pub const Z: u16 = 0x5A;
pub const DECIMAL: u16 = 0x6E;
pub const F1: u16 = 0x70;
pub const F2: u16 = 0x71;
pub const F11: u16 = 0x7A;
pub const PERIOD: u16 = 0xBE;
pub const SLASH: u16 = 0xBF;

pub fn is_letter(vk: u16) -> bool {
    (0x41..=0x5A).contains(&vk)
}

/// What `KeyboardEvent.key` holds.
pub fn label(vk: u16, is_shift_down: bool) -> String {
    let named = match vk {
        BACKSPACE => "Backspace",
        TAB => "Tab",
        ENTER => "Enter",
        SHIFT | 0xA0 | 0xA1 => "Shift",
        0x11 | 0xA2 | 0xA3 => "Control",
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x14 => "CapsLock",
        0x15 => "HangulMode",
        0x19 => "HanjaMode",
        ESCAPE => "Escape",
        0x20 => " ",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        LEFT => "ArrowLeft",
        UP => "ArrowUp",
        RIGHT => "ArrowRight",
        DOWN => "ArrowDown",
        0x2D => "Insert",
        DELETE => "Delete",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    if (F1..F1 + 24).contains(&vk) {
        return format!("F{}", vk - F1 + 1);
    }
    // SAFETY: plain query. The high bit marks dead keys.
    let code = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    match char::from_u32(code) {
        Some(ch) if code != 0 => {
            if is_shift_down {
                ch.to_uppercase().to_string()
            } else {
                ch.to_lowercase().to_string()
            }
        }
        _ => "Unidentified".to_owned(),
    }
}
