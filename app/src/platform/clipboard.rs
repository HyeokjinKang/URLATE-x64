//! Text on the clipboard of Windows.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

const CF_UNICODETEXT: u32 = 13;

/// Returns whether the clipboard took the text.
pub fn write(window: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as large as what is copied and belongs to the clipboard once it was taken.
    unsafe {
        if OpenClipboard(Some(window)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let is_taken = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice())).is_ok_and(|memory| {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                target.copy_from_nonoverlapping(units.as_ptr(), units.len());
                let _ = GlobalUnlock(memory);
            }
            let is_taken = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).is_ok();
            if !is_taken {
                let _ = GlobalFree(Some(memory));
            }
            is_taken
        });
        let _ = CloseClipboard();
        is_taken
    }
}

pub fn read(window: HWND) -> Option<String> {
    // SAFETY: the memory is read within its size while it is locked and the clipboard is open.
    unsafe {
        OpenClipboard(Some(window)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let memory = HGLOBAL(handle.0);
            let source = GlobalLock(memory).cast::<u16>();
            if source.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(source, GlobalSize(memory) / 2);
            let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end]);
            let _ = GlobalUnlock(memory);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}
